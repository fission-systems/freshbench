#!/usr/bin/env python3
"""Fetch the published sample section (`sample-site`, written by sample.yml).

    fetch_sample_section.py [--current] OUTDIR

pages.yml calls this so every official deploy carries the section (a Pages
deploy replaces the whole site). Leaves OUTDIR (index.html, results.json,
SAMPLE.json) when a trustworthy section exists, and nothing otherwise; a
missing section never fails the caller. Needs GH_TOKEN and GITHUB_REPOSITORY.

Translations: a section built since the site has languages also holds
ko/index.html and zh/index.html (`freshbench sample site`). They are rendered
for /ko/sample/ and /zh/sample/ (ci/site_i18n.py: Korean and Chinese mirror the
English site), so they are moved to OUTDIR/../ko/<name of OUTDIR>/index.html and
.../zh/...; OUTDIR must therefore be <site>/sample. An older section without them
is still accepted: the translated pages then link to the English section.

Trust: any run of the repository, a fork's pull request included, can upload an
artifact named `sample-site`, so artifacts are not searched by name. Instead the
successful runs of sample.yml on main are listed (the workflow file, the branch,
the event and the head repository are all checked), and the artifact is taken
from the newest such run that has one. If that artifact does not download or is
not exactly the three plain files, nothing is published: an older section is
never substituted for a newer one that failed.

`--current` (the sample-only deploy in sample.yml's own run): the section this
run uploaded, found by the run id, checked the same way; exit 1 without one.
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
# the section's translations, in the artifact as <lang>/index.html
TRANSLATIONS = {"ko/index.html", "zh/index.html"}


def accept_run(run, repo):
    """Is this a successful sample.yml run of this repository, dispatched on main?"""
    path = re.sub(r"@.*$", "", run.get("path") or "")
    head = (run.get("head_repository") or {}).get("full_name")
    return (path == WORKFLOW and run.get("head_branch") == "main" and head == repo
            and run.get("event") == "workflow_dispatch" and run.get("conclusion") == "success")


def valid_files(root):
    """Exactly the section's three files, as plain files in one directory, and
    either no translation or exactly ko/index.html and zh/index.html besides."""
    root = Path(root)
    entries = list(root.rglob("*"))
    if any(e.is_symlink() or not (e.is_file() or e.is_dir()) for e in entries):
        return False
    files = {e.relative_to(root).as_posix() for e in entries if e.is_file()}
    dirs = {e.relative_to(root).as_posix() for e in entries if e.is_dir()}
    if files == FILES and not dirs:
        return True
    return files == FILES | TRANSLATIONS and dirs == {f.split("/")[0] for f in TRANSLATIONS}


def place(tmp, out):
    """Move a checked section from `tmp` to `out` and its translations to
    `out`/../<lang>/<name of out>/; translations of an earlier section there go."""
    out = Path(out)
    for t in sorted(TRANSLATIONS):
        lang = t.split("/")[0]
        dest = out.parent / lang / out.name
        shutil.rmtree(dest, ignore_errors=True)
        if (Path(tmp) / t).is_file():
            dest.mkdir(parents=True)
            shutil.move(str(Path(tmp) / t), dest / "index.html")
            (Path(tmp) / lang).rmdir()
    shutil.rmtree(out, ignore_errors=True)
    out.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(tmp, out)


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
                place(tmp, out)
                return run["id"]
        finally:
            shutil.rmtree(tmp, ignore_errors=True)
        return None
    return None


def fetch_current(repo, run_id, out, get, download):
    """The section of the run in progress (the publishing job of sample.yml itself):
    exactly what this run produced, never an older section. The run is checked like
    any other, except that it has not concluded yet."""
    run = get([f"repos/{repo}/actions/runs/{run_id}"])
    if not accept_run({**run, "conclusion": "success"}, repo) or run.get("status") != "in_progress":
        return None
    if not has_artifact(get([f"repos/{repo}/actions/runs/{run_id}/artifacts?name={ARTIFACT}"]).get("artifacts", [])):
        return None
    tmp = tempfile.mkdtemp()
    try:
        if download(run_id, repo, tmp) and valid_files(tmp):
            place(tmp, out)
            return run_id
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return None


def gh_get(args):
    return json.loads(subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True).stdout)


def gh_download(run_id, repo, dest):
    return subprocess.run(["gh", "run", "download", str(run_id), "-R", repo, "-n", ARTIFACT, "-D", dest],
                          capture_output=True).returncode == 0


def main(argv):
    current = "--current" in argv
    argv = [a for a in argv if a != "--current"]
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    repo = os.environ["GITHUB_REPOSITORY"]
    try:
        if current:  # the sample-only deploy: this run's own section
            run = fetch_current(repo, os.environ["GITHUB_RUN_ID"], argv[1], gh_get, gh_download)
            if not run:
                print("no sample section of this run to deploy")
                return 1
        else:
            run = fetch(repo, argv[1], gh_get, gh_download)
    except (subprocess.CalledProcessError, ValueError) as e:
        print(f"could not look for a sample section: {e}")
        run = None
    print(f"sample section of run {run} copied to {argv[1]}" if run else "no sample section to publish")
    return 0 if run or not current else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
