#!/usr/bin/env python3
"""Fetch the published sample section (`sample-site`, written by sample.yml).

    fetch_sample_section.py OUTDIR

pages.yml calls this so every official deploy carries the section (a Pages
deploy replaces the whole site). Leaves OUTDIR (index.html, results.json,
SAMPLE.json) when a trustworthy section exists, and nothing otherwise; a
missing section never fails the caller. Needs GH_TOKEN and GITHUB_REPOSITORY.

Trust: any run of the repository, a fork's pull request included, can upload an
artifact named `sample-site`, so artifacts are not searched by name. Instead the
successful runs of sample.yml on main are listed (the workflow file, the branch,
the event and the head repository are all checked), and the artifact is taken
from the newest such run that has one. If that artifact does not download or is
not exactly the three plain files, nothing is published: an older section is
never substituted for a newer one that failed.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

WORKFLOW = ".github/workflows/sample.yml"
ARTIFACT = "sample-site"
FILES = {"SAMPLE.json", "index.html", "results.json"}


def accept_run(run, repo):
    """Is this a successful sample.yml run of this repository, dispatched on main?"""
    path = re.sub(r"@.*$", "", run.get("path") or "")
    head = (run.get("head_repository") or {}).get("full_name")
    return (path == WORKFLOW and run.get("head_branch") == "main" and head == repo
            and run.get("event") == "workflow_dispatch" and run.get("conclusion") == "success")


def valid_files(root):
    """Exactly the section's three files, as plain files in one directory."""
    root = Path(root)
    entries = list(root.rglob("*"))
    return ({e.name for e in entries} == FILES and len(entries) == len(FILES)
            and all(e.is_file() and not e.is_symlink() and e.parent == root for e in entries))


def has_artifact(artifacts):
    return any(a.get("name") == ARTIFACT and not a.get("expired") for a in artifacts)


def fetch(repo, out, get, download):
    """Copy the section to `out`; the run id it came from, or None."""
    listing = get([f"repos/{repo}/actions/workflows/sample.yml/runs?branch=main&event=workflow_dispatch&status=success&per_page=30"])
    for run in sorted(listing.get("workflow_runs", []), key=lambda r: r["created_at"], reverse=True):
        if not accept_run(run, repo):
            continue
        arts = get([f"repos/{repo}/actions/runs/{run['id']}/artifacts?name={ARTIFACT}"]).get("artifacts", [])
        if not has_artifact(arts):
            continue  # a run without `publish`: look at the next one
        tmp = tempfile.mkdtemp()
        try:
            if download(run["id"], repo, tmp) and valid_files(tmp):
                shutil.rmtree(out, ignore_errors=True)
                Path(out).parent.mkdir(parents=True, exist_ok=True)
                shutil.move(tmp, out)
                return run["id"]
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        return None
    return None


def gh_get(args):
    return json.loads(subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True).stdout)


def gh_download(run_id, repo, dest):
    return subprocess.run(["gh", "run", "download", str(run_id), "-R", repo, "-n", ARTIFACT, "-D", dest],
                          capture_output=True).returncode == 0


def main(argv):
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    repo = os.environ["GITHUB_REPOSITORY"]
    try:
        run = fetch(repo, argv[1], gh_get, gh_download)
    except (subprocess.CalledProcessError, ValueError) as e:
        print(f"could not look for a sample section: {e}")
        run = None
    print(f"sample section of run {run} copied to {argv[1]}" if run else "no sample section to publish")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
