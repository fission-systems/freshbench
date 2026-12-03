#!/usr/bin/env python3
"""What each evaluate job of an earlier sweep took, as weights for the next.

Reads the jobs of the given evaluate runs (their latest attempt) through the
GitHub API and prints {"<arch> <track> <project> <tool>": minutes}, summed
over builds. ci/sweep_plan.py uses it to give each run a share of the sweep's
concurrent jobs in proportion to the work it is expected to have, and to
start the longest projects and tools first, so the sweep does not end with a
few long runs on a few slots while the rest of the cap stays idle.

The weights steer scheduling only: which jobs run, and what they score, does
not depend on them.
"""
import argparse
import json
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime

TITLE = re.compile(r"^evaluate (\S+) (\S+) \[sweep ")
# `run (project, tool[, build[, shard]])`: the build and the shard are matrix
# values that may be empty; every job of a (project, tool) counts for it
JOB = re.compile(r"^run \(([^,]+), ([^,)]+)(?:, [^,)]*)*\)$")


def minutes(job):
    if job.get("status") != "completed" or not job.get("started_at") or not job.get("completed_at"):
        return None
    t = lambda s: datetime.fromisoformat(s.replace("Z", "+00:00"))
    return max(0.0, (t(job["completed_at"]) - t(job["started_at"])).total_seconds() / 60)


def weights(runs):
    """runs: [(display_title, [job, ...])] -> {"arch track project tool": minutes}."""
    out = {}
    for title, jobs in runs:
        m = TITLE.match(title)
        if not m:
            continue
        arch, track = m.groups()
        for job in jobs:
            j = JOB.match(job.get("name", ""))
            d = minutes(job)
            if not j or d is None:
                continue
            # a job that failed before it did any work (a download of an
            # expired artifact took 36 s) says nothing about its cost; the
            # plan gives it its tool's median
            if job.get("conclusion") in ("failure", "cancelled") and d < FAILED_EARLY_MIN:
                continue
            key = f"{arch} {track} {j.group(1).strip()} {j.group(2).strip()}"
            out[key] = round(out.get(key, 0.0) + d, 1)
    return dict(sorted(out.items()))


# a failed job shorter than this did not get to its work
FAILED_EARLY_MIN = 5.0
PAGE = 10
# seconds to wait after the 1st, 2nd, ... failed try of one page; the last
# entry repeats. A big run's jobs listing answers 502 or times out for minutes
# at a time (sweep 6c8f06a2f lost its weights that way and ran with equal
# shares: 65 h instead of the 27 h the same job times give weighted).
BACKOFF = (5, 15, 30, 60)
TRIES = 8


class Budget:
    """Stops the retries once `seconds` have passed, so that reading job times
    can never hold up the start of a sweep for long."""

    def __init__(self, seconds, clock=time.monotonic):
        self.clock, self.end = clock, clock() + seconds

    def spent(self):
        return self.clock() >= self.end


def gh_page(path, tries=TRIES, run=subprocess.run, sleep=time.sleep, budget=None):
    """One page of the API as parsed JSON, retried with a growing wait."""
    err = ""
    for n in range(tries):
        if budget is not None and budget.spent():
            raise RuntimeError(f"gh api {path}: time budget spent ({err or 'not tried'})")
        p = run(["gh", "api", path], capture_output=True, text=True)
        if p.returncode == 0:
            try:
                return json.loads(p.stdout)
            except ValueError as e:
                err = f"not JSON: {e}"
        else:
            err = p.stderr.strip()[-300:]
        if n + 1 < tries:
            sleep(BACKOFF[min(n, len(BACKOFF) - 1)])
    raise RuntimeError(f"gh api {path}: {err}")


def run_jobs(repo, rid, page=gh_page):
    """Every job of the latest attempt of a run, in pages of PAGE (a page of
    100 is what the API drops on a big run)."""
    jobs, n = [], 1
    while True:
        doc = page(f"repos/{repo}/actions/runs/{rid}/jobs?per_page={PAGE}&page={n}")
        got = doc.get("jobs", [])
        jobs += got
        if not got or len(got) < PAGE or len(jobs) >= doc.get("total_count", len(jobs)):
            return jobs
        n += 1


def run_title(repo, rid, page=gh_page):
    return page(f"repos/{repo}/actions/runs/{rid}")["display_title"]


def read_runs(repo, rids, page=gh_page, workers=4):
    """[(title, jobs)] for the runs that could be read, and the ids of those
    that could not (an unreadable run gets its tools' median in the plan, which
    is better than no weights at all)."""
    def one(rid):
        try:
            return rid, (run_title(repo, rid, page), run_jobs(repo, rid, page)), None
        except RuntimeError as e:
            return rid, None, str(e)

    with ThreadPoolExecutor(workers) as ex:
        results = list(ex.map(one, rids))
    runs = [r for _, r, _ in results if r is not None]
    failed = [(rid, e) for rid, r, e in results if r is None]
    return runs, failed


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--repo", required=True)
    ap.add_argument("--runs", required=True, help="JSON list of evaluate run ids")
    ap.add_argument("--budget-s", type=int, default=600,
                    help="stop retrying after this many seconds (default 600)")
    args = ap.parse_args()
    budget = Budget(args.budget_s)
    runs, failed = read_runs(args.repo, json.loads(args.runs),
                             lambda path: gh_page(path, budget=budget))
    for rid, e in failed:
        print(f"::warning::job times of run {rid} not read: {e}", file=sys.stderr)
    w = weights(runs)
    if not w:
        sys.exit("no completed evaluate jobs in those runs")
    print(json.dumps(w))


if __name__ == "__main__":
    main()
