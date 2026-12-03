#!/usr/bin/env python3
"""One ranking per corpus on the site (pages.yml): which tables to build, the
reports, and the navigation between them.

Every corpus that has runs gets its own ranking at its own stable path, the
`site_path` of its `corpus.json` (ci/corpora.py): M1 at the root, another
corpus at `/<id>/`. Each is gated, reported and deduplicated on its own; no
number of one corpus is on another's page, and a table never pools two.

    corpus_pages.py plan --run-list FILE [--dispatch-runs JSON --dispatch-corpus ID] [--live BASE_URL]
        the tables to build, as JSON [{corpus, label, site_path, runs}], root first.
        A push builds every non-empty list of the run list. A dispatch builds its
        runs as its corpus's table (none: nothing to build) and every other list
        of the run list. A Pages deploy replaces the whole site, so with --live
        (a deploy) a corpus that is published now and has no runs here is built
        again from the runs its page records (`runs.json`); one whose runs cannot
        be found stops the deploy instead of being dropped from the site.
    corpus_pages.py report SITE TABLES --freshbench FB --work DIR --policy ARGS
        `freshbench report` of each table (all rows and the renamed-clone-
        deduplicated view) into SITE/<site_path>, from DIR/<id>/ (what
        ci/collect_runs.sh left there), its speed tables and its runs.json.
    corpus_pages.py nav SITE TABLES
        the population nav of every report page and, with more than one corpus,
        the corpus switcher above it, in place of `<!-- publication-nav -->`.
"""
import argparse
import json
import shlex
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

try:
    from ci import corpora
except ImportError:  # run as a script: ci/ is the script's directory
    import corpora

MARKER = "<!-- publication-nav -->"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fetch(url):
    """(HTTP status, body) of a GET; a network failure is status 0."""
    try:
        with urllib.request.urlopen(url, timeout=30) as r:
            return r.status, r.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, ""
    except (urllib.error.URLError, OSError):
        return 0, ""


def plan(run_list, dispatch_runs=None, dispatch_corpus=None, live=None, corpora_dir=corpora.CORPORA,
         get=fetch):
    """The tables to build. `run_list` is the run list's text; a dispatch gives
    `dispatch_runs` (JSON text) for `dispatch_corpus`; `live` is the published
    site's base URL when this build deploys."""
    lists = corpora.load_run_list(run_list, corpora_dir)
    tables = {c: r for c, r in lists.items() if r}
    if dispatch_runs is not None:
        runs = corpora.parse_runs(json.loads(dispatch_runs or "[]"), "dispatched runs")
        if not runs:
            return []
        corpora.directory(dispatch_corpus, corpora_dir)
        require(dispatch_corpus in corpora.available(corpora_dir), f"no corpus {dispatch_corpus}")
        tables[dispatch_corpus] = runs
    owner = {}
    for c, runs in sorted(tables.items()):
        for r in runs:
            require(owner.setdefault(r, c) == c, f"run {r} is listed for {owner[r]} and {c}: a run is of one corpus")
    if live is not None and tables:
        base = live.rstrip("/") + "/"
        for c in corpora.available(corpora_dir):
            if c in tables:
                continue
            path = corpora.load(c, corpora_dir, check_manifest=False)["site_path"]
            status, _ = get(f"{base}{path}summary.json")
            if status == 404:
                continue
            require(status == 200, f"cannot tell whether {c} is published at /{path} (HTTP {status})")
            status, body = get(f"{base}{path}runs.json")
            require(status == 200, f"{c} is published at /{path} but its runs are not recorded there "
                                   f"(HTTP {status}): a deploy would remove it. List them under "
                                   f'"{c}" in ci/leaderboard_runs.json')
            doc = json.loads(body)
            require(isinstance(doc, dict) and doc.get("corpus") == c,
                    f"/{path}runs.json is not the run list of {c}")
            tables[c] = corpora.parse_runs(doc.get("runs"), f"/{path}runs.json")
    corpora.site_paths(tables, corpora_dir)
    out = []
    for c, runs in tables.items():
        meta = corpora.load(c, corpora_dir, check_manifest=False)
        out.append({"corpus": c, "label": meta["label"], "site_path": meta["site_path"], "runs": runs})
    return sorted(out, key=lambda t: (t["site_path"] != "", t["site_path"]))


def report(site, tables, freshbench, work, policy, corpora_dir=corpora.CORPORA, run=subprocess.run):
    """`freshbench report` of each table into its own directory of the site."""
    site, work = Path(site), Path(work)
    for t in tables:
        meta = corpora.load(t["corpus"], corpora_dir)
        w = work / t["corpus"]
        out = site / t["site_path"]
        pins = corpora.directory(t["corpus"], corpora_dir)
        extra = ["--corpus", str(w / "corpus-data" / meta["subtree"]), "--boundaries", str(w / "dl"),
                 "--speed", str(w / "dl"), *policy]
        if not meta["recompile"]:
            extra.append("--no-recompile")
        base = [freshbench, "report", str(w / "site-src"), "--meta", str(w / "meta.json")]
        run([*base[:3], "--out", str(out), *base[3:], *extra], check=True)
        # DecBench's maintainer asked us to be honest about duplication: every
        # published score also appears with clones removed
        run([*base[:3], "--out", str(out / "dedup"), *base[3:], *extra, "--dedup-level", "renamed",
             "--dedup", *(str(pins / d) for d in meta["dedup"])], check=True)
        # policy filtering must not leave an empty or single-tool ranking, and
        # the all-row view is the whole corpus
        for view, rows in ((out, meta["targets"]), (out / "dedup", None)):
            s = json.loads((view / "summary.json").read_text())["summary"]
            require(rows is None or s["rows"] == rows,
                    f"{view}: {s['rows']} rows, corpus {t['corpus']} has {rows}")
            require(len(s["tools"]) >= 2 and len(s["distance"]) >= 2, f"{view}: fewer than two tools")
        # what each tool cost: CPU and wall time and memory per binary and per function
        with open(out / "speed.md", "w") as f:
            run([freshbench, "speed", str(w / "dl")], check=True, stdout=f)
        with open(out / "speed.json", "w") as f:
            run([freshbench, "speed", str(w / "dl"), "--json"], check=True, stdout=f)
        # what the next deploy rebuilds this ranking from (`plan --live`)
        (out / "runs.json").write_text(json.dumps({"corpus": t["corpus"], "runs": t["runs"]}) + "\n")


def nav(tables, current, section, sample):
    """The nav of one report page: `section` is "" (all rows) or "dedup";
    `sample` is the sample section's path from the site root, or None."""
    t = next(x for x in tables if x["corpus"] == current)
    up = "../" * (t["site_path"].count("/") + (section == "dedup"))
    if section == "":
        pop = (f'<nav><b>All {t["label"]} rows</b> · <a href="dedup/index.html">Renamed-clone-deduplicated</a>'
               ' · <a href="summary.json">JSON</a> · <a href="speed.md">Speed</a></nav>')
    else:
        pop = (f'<nav><a href="../index.html">All {t["label"]} rows</a> · <b>Renamed-clone-deduplicated</b>'
               ' · <a href="summary.json">JSON</a></nav>')
    # a link only: the sample set has its own page and no number of it is on these
    if sample:
        pop = pop.replace("</nav>", f' · <a href="{up}{sample}">Sample set (not a ranking)</a></nav>')
    pop = pop.replace("<nav>", '<nav class="section-nav" aria-label="Population">')
    if len(tables) < 2:
        return pop
    sub = "dedup/" if section else ""
    links = [f"<b>{x['label']}</b>" if x["corpus"] == current
             else f'<a href="{up}{x["site_path"]}{sub}index.html">{x["label"]}</a>' for x in tables]
    return '<nav class="section-nav" aria-label="Corpus">' + " · ".join(links) + "</nav>" + pop


def inject(site, tables, corpora_dir=corpora.CORPORA):
    site = Path(site)
    for t in tables:
        meta = corpora.load(t["corpus"], corpora_dir, check_manifest=False)
        sample = "sample/index.html" if meta.get("sample_section") and (site / "sample/index.html").is_file() else None
        for section in ("", "dedup"):
            p = site / t["site_path"] / section / "index.html"
            html = p.read_text()
            require(MARKER in html, f"{p} has no {MARKER}")
            p.write_text(html.replace(MARKER, nav(tables, t["corpus"], section, sample), 1))


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("plan")
    p.add_argument("--run-list", type=Path, required=True)
    p.add_argument("--dispatch-runs")
    p.add_argument("--dispatch-corpus", default=corpora.LEGACY)
    p.add_argument("--live", help="the published site's base URL: this build deploys")
    r = sub.add_parser("report")
    r.add_argument("site")
    r.add_argument("tables", type=Path)
    r.add_argument("--freshbench", required=True)
    r.add_argument("--work", type=Path, required=True)
    r.add_argument("--policy", default="", help="the report's policy arguments (--tools ... --now ...)")
    n = sub.add_parser("nav")
    n.add_argument("site")
    n.add_argument("tables", type=Path)
    args = ap.parse_args(argv)
    if args.cmd == "plan":
        print(json.dumps(plan(args.run_list.read_text(), args.dispatch_runs, args.dispatch_corpus, args.live),
                         separators=(",", ":")))
    elif args.cmd == "report":
        report(args.site, json.loads(args.tables.read_text()), args.freshbench, args.work, shlex.split(args.policy))
    else:
        inject(args.site, json.loads(args.tables.read_text()))


if __name__ == "__main__":
    try:
        main()
    except ValueError as e:
        print(f"error: {e}", file=sys.stderr)
        sys.exit(1)
