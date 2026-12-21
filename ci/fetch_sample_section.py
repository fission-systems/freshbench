#!/usr/bin/env python3
"""Fetch the published sample section (`sample-site`, written by sample.yml).

    fetch_sample_section.py OUTDIR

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

Pages: a section built since the dashboards have an about page and a summary to
copy also holds about.html, summary.html and summary.md, in every language
(<lang>/about.html, ...). They go where the section's index.html of their
language goes. A section has all of them or none (an older one).

Trust: any run of the repository, a fork's pull request included, can upload an
artifact named `sample-site`, so artifacts are not searched by name. Instead the
successful runs of sample.yml on main are listed (the workflow file, the branch,
the event and the head repository are all checked), and the artifact is taken
from the newest such run that has one. The artifact must be exactly the section's
files and its `results.json` must pass the sample publication gate
(`ci/sample_publish.py`): the complete default tool set and every sample row
covered, and of a corpus that still publishes (`corpus_problems`: a section of a
retired corpus, such as M1's since 2026-12-21, is refused). If that artifact does
not download or is not publishable, nothing is published: an older section is
never substituted for a newer one that failed.

Only runs of the workflow that runs every registered tool on the sample are
accepted (run id FIRST_RUN or later). An earlier run ran Fission alone and
rescored the others from sweep outputs; its `sample-site` artifact (run
47010081488) has not expired, and must never come back when no newer section
exists (docs/sample-set.md#on-the-site).
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import corpora  # noqa: E402
from ci.sample_publish import corpus_problems, problems  # noqa: E402

WORKFLOW = ".github/workflows/sample.yml"
ARTIFACT = "sample-site"
FILES = {"SAMPLE.json", "index.html", "results.json"}
REGISTRY = Path(__file__).resolve().parent / "tools.json"
# the section's translations, in the artifact as <lang>/index.html
TRANSLATIONS = {"ko/index.html", "zh/index.html"}
# the section's about page and summary to copy, beside index.html in every language
PAGES = {"about.html", "summary.html", "summary.md"}
PAGE_TRANSLATIONS = {f"{t.split('/')[0]}/{p}" for t in TRANSLATIONS for p in PAGES}
# the layouts a section may have: the oldest first
LAYOUTS = (FILES, FILES | TRANSLATIONS, FILES | TRANSLATIONS | PAGES | PAGE_TRANSLATIONS)
# the first run of sample.yml with every registered tool on the sample (#222)
FIRST_RUN = 49567125672


def accept_run(run, repo, first=FIRST_RUN):
    """Is this a successful sample.yml run of this repository, dispatched on main,
    of the all-tools workflow (run id `first` or later)?"""
    path = re.sub(r"@.*$", "", run.get("path") or "")
    head = (run.get("head_repository") or {}).get("full_name")
    rid = run.get("id")
    return (path == WORKFLOW and run.get("head_branch") == "main" and head == repo
            and run.get("event") == "workflow_dispatch" and run.get("conclusion") == "success"
            and isinstance(rid, int) and rid >= first)


def valid_files(root):
    """Exactly the files of one of the section's layouts, as plain files: the
    three files alone, with exactly ko/index.html and zh/index.html besides, or
    with those and the about and summary pages in every language."""
    root = Path(root)
    entries = list(root.rglob("*"))
    if any(e.is_symlink() or not (e.is_file() or e.is_dir()) for e in entries):
        return False
    files = {e.relative_to(root).as_posix() for e in entries if e.is_file()}
    dirs = {e.relative_to(root).as_posix() for e in entries if e.is_dir()}
    return any(files == layout and dirs == {f.split("/")[0] for f in layout if "/" in f}
               for layout in LAYOUTS)


def section_problems(root, registry, corpora_dir=corpora.CORPORA):
    """Every reason the section at `root` is not published: not exactly its files,
    or a results.json that is unreadable, not publishable, or of a corpus that
    publishes no sample section (a retired one). Empty means it is published."""
    if not valid_files(root):
        return ["the artifact is not exactly the section's files"]
    try:
        results = json.loads((Path(root) / "results.json").read_text())
    except (OSError, ValueError):
        return ["results.json cannot be read"]
    return problems(results, registry) + corpus_problems(results, corpora_dir)


def valid_section(root, registry, corpora_dir=corpora.CORPORA):
    """The section's exact files and a publishable results.json of a corpus that publishes."""
    return not section_problems(root, registry, corpora_dir)


def load_registry():
    return json.loads(REGISTRY.read_text())


def place(tmp, out):
    """Move a checked section from `tmp` to `out` and its translations to
    `out`/../<lang>/<name of out>/; translations of an earlier section there go."""
    out = Path(out)
    for t in sorted(TRANSLATIONS):
        lang = t.split("/")[0]
        dest = out.parent / lang / out.name
        shutil.rmtree(dest, ignore_errors=True)
        src = Path(tmp) / lang
        if src.is_dir():
            dest.mkdir(parents=True)
            for f in sorted(src.iterdir()):
                shutil.move(str(f), dest / f.name)
            src.rmdir()
    shutil.rmtree(out, ignore_errors=True)
    out.parent.mkdir(parents=True, exist_ok=True)
    shutil.move(tmp, out)


def has_artifact(artifacts):
    return any(a.get("name") == ARTIFACT and not a.get("expired") for a in artifacts)


def fetch(repo, out, get, download, first=FIRST_RUN, registry=None, corpora_dir=corpora.CORPORA):
    """Copy the section to `out`; the run id it came from, or None."""
    registry = load_registry() if registry is None else registry
    listing = get([f"repos/{repo}/actions/workflows/sample.yml/runs?branch=main&event=workflow_dispatch&status=success&per_page=30"])
    for run in sorted(listing.get("workflow_runs", []), key=lambda r: r["created_at"], reverse=True):
        if not accept_run(run, repo, first):
            continue
        arts = get([f"repos/{repo}/actions/runs/{run['id']}/artifacts?name={ARTIFACT}"]).get("artifacts", [])
        if not has_artifact(arts):
            continue  # a run without `publish`: look at the next one
        tmp = tempfile.mkdtemp()
        try:
            if not download(run["id"], repo, tmp):
                print(f"the sample section of run {run['id']} did not download")
                return None
            why = section_problems(tmp, registry, corpora_dir)
            if why:
                print(f"the sample section of run {run['id']} is not published: " + "; ".join(why))
                return None
            place(tmp, out)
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
    except (subprocess.CalledProcessError, ValueError, OSError) as e:
        print(f"could not look for a sample section: {e}")
        run = None
    print(f"sample section of run {run} copied to {argv[1]}" if run else "no sample section to publish")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
