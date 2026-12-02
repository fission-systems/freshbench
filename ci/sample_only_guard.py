#!/usr/bin/env python3
"""May the sample section be deployed on its own?

    sample_only_guard.py BASE_URL

Exit 0 when it may, 3 (with the reasons on stdout) when it may not. Fails
closed: any question that cannot be answered is a refusal.

The sample-only deploy exists for the time before any official leaderboard has
ever been deployed (the live site is the landing page). It must never replace
an official site, so it refuses when any of these holds:
  * the live site has `summary.json` (an official leaderboard is up);
  * any pages.yml run has a successful `deploy` job (one was up once);
  * any pages.yml or sweep-collect.yml run is queued, in progress, waiting,
    requested or pending (an official deploy is on its way).
The deploy job runs this once to decide to build and again immediately before
the deploy step, so the window left is the few seconds between that check and
the Pages API call.
"""
import json
import subprocess
import sys
import urllib.error
import urllib.request

ACTIVE = ("queued", "in_progress", "waiting", "requested", "pending")
WATCHED = ("pages.yml", "sweep-collect.yml")


def summary_status(base_url):
    """HTTP status of the live summary.json (404 is the only answer that allows a deploy)."""
    req = urllib.request.Request(base_url.rstrip("/") + "/summary.json", method="GET")
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status
    except urllib.error.HTTPError as e:
        return e.code


def runs_of(repo, workflow, get, **query):
    """Every run of a workflow, all pages."""
    out, page = [], 1
    while True:
        q = "&".join(f"{k}={v}" for k, v in {**query, "per_page": 100, "page": page}.items())
        batch = get([f"repos/{repo}/actions/workflows/{workflow}/runs?{q}"]).get("workflow_runs", [])
        out += batch
        if len(batch) < 100:
            return out
        page += 1


def refusals(repo, base_url, get, status=summary_status):
    """The reasons not to deploy (empty: allowed)."""
    why = []
    try:
        code = status(base_url)
    except Exception as e:  # noqa: BLE001 - fail closed on anything
        code = f"error {type(e).__name__}"
    if code == 200:
        why.append("the live site has summary.json: an official leaderboard is deployed")
    elif code != 404:
        why.append(f"the live summary.json cannot be checked (answer {code})")
    try:
        for run in runs_of(repo, "pages.yml", get):
            jobs = get([f"repos/{repo}/actions/runs/{run['id']}/jobs?per_page=100&filter=all"]).get("jobs", [])
            if any(j.get("name") == "deploy" and j.get("conclusion") == "success" for j in jobs):
                why.append(f"pages.yml run {run['id']} deployed an official leaderboard")
                break
        for wf in WATCHED:
            for st in ACTIVE:
                busy = runs_of(repo, wf, get, status=st)
                if busy:
                    why.append(f"{wf} has {len(busy)} run(s) {st} (e.g. {busy[0]['id']}): an official deploy may be on its way")
    except Exception as e:  # noqa: BLE001
        why.append(f"the run history cannot be read ({type(e).__name__}: {str(e)[:120]})")
    return why


def gh_get(args):
    return json.loads(subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True).stdout)


def main(argv):
    import os
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    why = refusals(os.environ["GITHUB_REPOSITORY"], argv[1], gh_get)
    if why:
        print("sample-only deploy refused:")
        for w in why:
            print(f"- {w}")
        return 3
    print("sample-only deploy allowed: no official leaderboard was ever deployed and none is on its way")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
