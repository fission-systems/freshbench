#!/usr/bin/env python3
"""The evaluate runs the live leaderboard was built from.

A Pages deploy replaces the whole site, so putting the sample section on the
site means redeploying the leaderboard that is live. `ci/leaderboard_runs.json`
is not that list (sweeps publish themselves, through sweep-collect.yml, and do
not change it), so pages.yml records what it deployed in `published-runs.json`
inside its `leaderboard-preview` artifact, and this script reads the record
of the newest pages.yml run that deployed:

    published_runs.py OWNER/REPO [--out runs.json]

Prints the run list as JSON to --out (or stdout) and exits 0; prints nothing and
exits 0 when no valid record exists (no sweep has been published yet). A record
counts only when it comes from a pages.yml run of this repository on main whose
`deploy` job succeeded, and names that same run.
"""
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

WORKFLOW = ".github/workflows/pages.yml"
RECORD = "published-runs.json"
ARTIFACT = "leaderboard-preview"


def accept(run, jobs, repo):
    """Is this pages.yml run one whose deploy is live and whose record we may trust?"""
    path = re.sub(r"@.*$", "", run.get("path") or "")
    head = (run.get("head_repository") or {}).get("full_name")
    deployed = any(j.get("name") == "deploy" and j.get("conclusion") == "success" for j in jobs)
    return (path == WORKFLOW and run.get("head_branch") == "main" and head == repo
            and run.get("event") in ("workflow_dispatch", "push") and deployed)


def read_record(text, run_id):
    """The evaluate runs of a record, or None when it is not a usable record of `run_id`."""
    try:
        data = json.loads(text)
    except ValueError:
        return None
    runs = data.get("evaluate_runs") if isinstance(data, dict) else None
    if (not isinstance(runs, list) or not runs
            or not all(re.fullmatch(r"[0-9]+", str(r)) for r in runs)
            or str(data.get("pages_run")) != str(run_id)):
        return None
    return [str(r) for r in runs]


def gh_json(args):
    return json.loads(subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True).stdout)


def gh_record(run_id, repo):
    with tempfile.TemporaryDirectory() as tmp:
        done = subprocess.run(["gh", "run", "download", str(run_id), "-R", repo, "-n", ARTIFACT, "-D", tmp],
                              capture_output=True, text=True)
        f = Path(tmp) / RECORD
        return f.read_text() if done.returncode == 0 and f.is_file() else None


def latest(repo, get=gh_json, record=gh_record):
    """Newest accepted pages.yml run's evaluate runs (a list of strings), or None."""
    listing = get([f"repos/{repo}/actions/workflows/pages.yml/runs?status=success&branch=main&per_page=30"])
    for run in sorted(listing.get("workflow_runs", []), key=lambda r: r["created_at"], reverse=True):
        jobs = get([f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100"]).get("jobs", [])
        if not accept(run, jobs, repo):
            continue
        text = record(run["id"], repo)
        runs = read_record(text, run["id"]) if text else None
        if runs:
            return runs
    return None


def main(argv):
    if len(argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    runs = latest(argv[1])
    text = json.dumps(runs) + "\n" if runs else ""
    if "--out" in argv:
        Path(argv[argv.index("--out") + 1]).write_text(text)
    else:
        print(text, end="")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
