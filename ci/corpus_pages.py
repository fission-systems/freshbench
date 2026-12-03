#!/usr/bin/env python3
"""One ranking per corpus on the site (pages.yml): which tables to build, the
reports, and the navigation between them.

Every corpus that has runs gets its own ranking at its own stable path, the
`site_path` of its `corpus.json` (ci/corpora.py): M1 at the root, another
corpus at `/<id>/`. Each is gated, reported and deduplicated on its own; no
number of one corpus is on another's page, and a table never pools two.

    corpus_pages.py plan --run-list FILE [--dispatch-runs JSON --dispatch-corpus ID]
                         [--published STATE_FILE [--declared JSON]]
        the tables to build, as JSON [{corpus, label, site_path, runs}], root first.
        A push builds every non-empty list of the run list. A dispatch builds its
        runs as its corpus's table (none: nothing to build) and every other list
        of the run list. A Pages deploy replaces the whole site, so a deploy
        (--published) also rebuilds every corpus the LAST DEPLOY published and
        this build does not name, from that deploy's own record of its tables
        (artifact `pages-tables` of the pages run whose `deploy` succeeded,
        found by pages.yml). What is published is read from that history, never
        from the live site (a CDN 404 or a stale page must not drop or roll back
        a ranking). STATE_FILE is one of
          {"state": "never"}                  no ranking was ever deployed;
          {"state": "record", "tables": [..]} the last deploy's tables;
          {"state": "legacy"}                 the last deploy predates records: it
                                              published M1 alone, whose runs must be built;
          {"state": "unknown", "why": ".."}   its record expired or is unreadable: the
                                              deploy stops unless --declared (a dispatch
                                              input) lists the corpora live now, all built.
    corpus_pages.py report SITE TABLES --freshbench FB --work DIR --policy ARGS
        `freshbench report` of each table (all rows and the renamed-clone-
        deduplicated view) into SITE/<site_path>, from DIR/<id>/ (what
        ci/collect_runs.sh left there), and its speed tables.
    corpus_pages.py nav SITE TABLES
        the population nav of every report page and, with more than one corpus,
        the corpus switcher above it, in place of `<!-- publication-nav -->`.
"""
import argparse
import json
import shlex
import subprocess
import sys
from pathlib import Path

try:
    from ci import corpora
except ImportError:  # run as a script: ci/ is the script's directory
    import corpora

MARKER = "<!-- publication-nav -->"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def plan(run_list, dispatch_runs=None, dispatch_corpus=None, published=None, declared=None,
         corpora_dir=corpora.CORPORA):
    """The tables to build. `run_list` is the run list's text; a dispatch gives
    `dispatch_runs` (JSON text) for `dispatch_corpus`; `published` is the
    deploy history's state (see the module doc) when this build deploys, and
    `declared` the corpora an operator says are live when that state is
    unknown."""
    lists = corpora.load_run_list(run_list, corpora_dir)
    tables = {c: r for c, r in lists.items() if r}
    if dispatch_runs is not None:
        runs = corpora.parse_runs(json.loads(dispatch_runs or "[]"), "dispatched runs")
        if not runs:
            return []
        corpora.directory(dispatch_corpus, corpora_dir)
        require(dispatch_corpus in corpora.available(corpora_dir), f"no corpus {dispatch_corpus}")
        tables[dispatch_corpus] = runs
    if published is not None and tables:
        state = published.get("state") if isinstance(published, dict) else None
        if state == "record":
            last = published.get("tables")
            require(isinstance(last, list), "the last deploy's record holds no list of tables")
            for t in last:
                c = t.get("corpus") if isinstance(t, dict) else None
                require(c in corpora.available(corpora_dir),
                        f"the last deploy published {c!r}, which is not a corpus here")
                if c not in tables:
                    tables[c] = corpora.parse_runs(t.get("runs"), f"the last deploy's runs of {c}")
        elif state == "legacy":
            require(corpora.LEGACY in tables,
                    f"the last deploy predates the record of its tables and published {corpora.LEGACY}: "
                    f"a deploy without it would remove it. List its runs under \"{corpora.LEGACY}\" in "
                    "ci/leaderboard_runs.json (or dispatch them)")
        elif state == "unknown":
            require(declared is not None,
                    f"what is published cannot be told ({published.get('why')}): a deploy could remove a "
                    "ranking. Dispatch pages.yml with `published` listing the corpora live now")
            for c in corpora.parse_ids(declared, "declared corpora", corpora_dir):
                require(c in tables, f"{c} is declared published but has no runs in this build")
        else:
            require(state == "never", f"unknown deploy history state {state!r}")
    # one run, one corpus: also across the corpora carried from the last deploy
    owner = {}
    for c, runs in sorted(tables.items()):
        for r in runs:
            require(owner.setdefault(r, c) == c, f"run {r} is listed for {owner[r]} and {c}: a run is of one corpus")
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
    p.add_argument("--published", type=Path, help="the deploy history's state (this build deploys)")
    p.add_argument("--declared", help="JSON list of the corpora live now, when the history is unknown")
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
        published = json.loads(args.published.read_text()) if args.published else None
        print(json.dumps(plan(args.run_list.read_text(), args.dispatch_runs, args.dispatch_corpus, published,
                              args.declared or None), separators=(",", ":")))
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
