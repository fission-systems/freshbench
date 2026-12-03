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
            key = f"{arch} {track} {j.group(1).strip()} {j.group(2).strip()}"
            out[key] = round(out.get(key, 0.0) + d, 1)
    return dict(sorted(out.items()))


def gh(path, attempts=4):
    # the API answers 502 now and then: four tries, as ci/retry.sh does
    for n in range(attempts):
        p = subprocess.run(["gh", "api", "--paginate", path], capture_output=True, text=True)
        if p.returncode == 0:
            break
        if n + 1 == attempts:
            sys.exit(f"gh api {path}: {p.stderr.strip()[-300:]}")
        time.sleep(20 * (n + 1))
    # --paginate concatenates one JSON document per page
    dec, text, docs, i = json.JSONDecoder(), p.stdout, [], 0
    while i < len(text):
        while i < len(text) and text[i].isspace():
            i += 1
        if i >= len(text):
            break
        doc, i = dec.raw_decode(text, i)
        docs.append(doc)
    return docs


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--repo", required=True)
    ap.add_argument("--runs", required=True, help="JSON list of evaluate run ids")
    args = ap.parse_args()
    runs = []
    for rid in json.loads(args.runs):
        title = gh(f"repos/{args.repo}/actions/runs/{rid}")[0]["display_title"]
        jobs = [j for page in gh(f"repos/{args.repo}/actions/runs/{rid}/jobs?per_page=100") for j in page["jobs"]]
        runs.append((title, jobs))
    w = weights(runs)
    if not w:
        sys.exit("no completed evaluate jobs in those runs")
    print(json.dumps(w))


if __name__ == "__main__":
    main()
