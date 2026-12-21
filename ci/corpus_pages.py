#!/usr/bin/env python3
"""One ranking per corpus on the site (pages.yml): which tables to build, the
reports, and the navigation between them.

Every corpus that has runs gets its own ranking at its own stable path, the
`site_path` of its `corpus.json` (ci/corpora.py): M1 at the root, another
corpus at `/<id>/`. Each is gated, reported and deduplicated on its own; no
number of one corpus is on another's page, and a table never pools two.

    corpus_pages.py plan --run-list FILE [--dispatch-runs JSON --dispatch-corpus ID]
                         [--published STATE_FILE [--declared JSON]] [--corpora DIR]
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
        A retired corpus (corpus/retired.json, ci/corpora.py `retired`) is never
        built: the run list may hold no run of it, a dispatch of it is refused, and
        a deploy does not carry it from the last deploy's record (nor require it
        after a legacy deploy, nor rebuild it when declared): its ranking goes.
    corpus_pages.py report SITE TABLES --freshbench FB --work DIR --policy ARGS
        `freshbench report` of each table (all rows and the renamed-clone-
        deduplicated view) into SITE/<site_path>, from DIR/<id>/ (what
        ci/collect_runs.sh left there), and its speed tables. Every report is
        written with `--site-root SITE`: its Korean and Chinese pages are at
        SITE/ko/<site_path> and SITE/zh/<site_path> (crates/freshbench/src/i18n.rs).

The navigation of the pages (population nav and, with more than one corpus, the
corpus switcher, in every language) is ci/publication_nav.py SITE TABLES.
"""
import argparse
from html import escape
import os
import json
import shlex
import subprocess
import sys
from pathlib import Path

try:
    from ci import assemble_landing, corpora, site_i18n as i18n
except ImportError:  # run as a script: ci/ is the script's directory
    import assemble_landing
    import corpora
    import site_i18n as i18n

ROOT = Path(__file__).resolve().parent.parent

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
    lists = corpora.load_run_list(run_list, corpora_dir)  # refuses runs of a retired corpus
    gone = corpora.retired(corpora_dir)
    tables = {c: r for c, r in lists.items() if r}
    if dispatch_runs is not None:
        runs = corpora.parse_runs(json.loads(dispatch_runs or "[]"), "dispatched runs")
        if not runs:
            return []
        corpora.directory(dispatch_corpus, corpora_dir)
        require(dispatch_corpus in corpora.available(corpora_dir), f"no corpus {dispatch_corpus}")
        require(dispatch_corpus not in gone,
                f"{dispatch_corpus} is retired since {gone.get(dispatch_corpus, {}).get('since')} "
                f"(corpus/{corpora.RETIRED}): a retired corpus publishes no ranking")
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
                if c in gone:
                    continue  # retired since: this deploy removes its ranking
                if c not in tables:
                    tables[c] = corpora.parse_runs(t.get("runs"), f"the last deploy's runs of {c}")
        elif state == "legacy":
            require(corpora.LEGACY in tables or corpora.LEGACY in gone,
                    f"the last deploy predates the record of its tables and published {corpora.LEGACY}: "
                    f"a deploy without it would remove it. List its runs under \"{corpora.LEGACY}\" in "
                    "ci/leaderboard_runs.json (or dispatch them)")
        elif state == "unknown":
            require(declared is not None,
                    f"what is published cannot be told ({published.get('why')}): a deploy could remove a "
                    "ranking. Dispatch pages.yml with `published` listing the corpora live now")
            for c in corpora.parse_ids(declared, "declared corpora", corpora_dir):
                if c in gone:
                    continue  # live now, retired since: this deploy removes it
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


# Qualification is not a leaderboard: the sample is only an entry gate.
# Keep the same data and links in all three site languages.
QUAL_LABELS = {
    "en": ("Tool qualification (not a ranking)", "Fixed sample", "Minimum mapped rows",
           "Tool", "Status", "Mapped / sample", "Evidence run", "Full-run failures",
           "C-only text recovery and recompilation: N/A. Joern CFG is N/A for Go and Rust. "
           "Boundary metrics are not measured until independently qualified. Unranked tools have no score."),
    "ko": ("도구 자격 검증 (순위 아님)", "고정 샘플", "유효 매핑 최소 비율",
           "도구", "상태", "매핑 / 샘플", "증거 실행", "전체 실행 실패 내역",
           "C 전용 텍스트 복원과 재컴파일: 해당 없음. Go와 Rust의 Joern CFG는 해당 없음. "
           "함수 경계 지표는 별도 검증 전까지 미측정. 순위에 없는 도구에는 점수를 부여하지 않습니다."),
    "zh": ("工具资格验证（非排名）", "固定样本", "有效映射最低比例",
           "工具", "状态", "映射 / 样本", "证据运行", "完整运行失败明细",
           "仅适用于 C 的文本恢复与重编译：不适用。Go 和 Rust 的 Joern CFG 不适用。"
           "函数边界指标在独立验证前不测量。未排名工具没有分数。"),
}


def add_language_audit(site, out, audit, summary):
    """Show evidence-only statuses even for tools absent from the ranking.
    The gate emits this audit only after a complete frozen-corpus evaluation;
    separate corpus pages and their dedup mirrors share the same sample.
    """
    ranking = set(summary["tools"])
    for code, mirror, _, _ in i18n.LANGS:
        title, sample, threshold, tool_h, status_h, mapped_h, run_h, failures_h, note = QUAL_LABELS[code]
        page = site / mirror / out.relative_to(site) / "index.html"
        html = page.read_text()
        marker = "<!-- publication-nav -->"
        require(html.count(marker) == 1, f"{page}: missing report navigation marker")
        link = os.path.relpath(site / audit["site_path"] / "qualification.json", page.parent)
        rows = []
        for tool, entry in sorted(audit["tools"].items()):
            status = entry["verdict"]
            if tool in ranking:
                require(status == "meets_threshold", f"{tool}: ranking without qualification")
                status = "ranked"
            elif status == "meets_threshold":
                status = "qualified_not_ranked"
            mapped = (f"{entry['with_valid_line_mappings']}/{entry['rows']}"
                      if "rows" in entry else "—")
            run = entry.get("qualification_run")
            evidence = f'<a href="https://github.com/fission-systems/freshbench/actions/runs/{run}">{run}</a>' if run else "—"
            rows.append(f"<tr><td>{escape(tool)}</td><td>{escape(status)}</td><td>{mapped}</td><td>{evidence}</td></tr>")
        failures = []
        for tool in sorted(ranking):
            data = summary.get("overall", {}).get(tool, {})
            detail = dict(data.get("failures", {}))
            for k in ("no_output", "unscored", "abstain", "missing"):
                detail[k] = data.get(k, 0)
            failures.append(f"<tr><td>{escape(tool)}</td><td>{escape(json.dumps(detail, sort_keys=True))}</td></tr>")
        section = (
            f'<h2 id="tool-qualification">{title}</h2>'
            f'<p class="mute">{sample}: {audit["sample_rows"]} · {threshold}: {audit["minimum_percent"]}% · '
            f'<a href="{escape(link, quote=True)}">JSON</a></p><p>{note}</p>'
            f'<div class="table-scroll"><table><tr><th>{tool_h}</th><th>{status_h}</th>'
            f'<th>{mapped_h}</th><th>{run_h}</th></tr>{"".join(rows)}</table></div>'
            f'<h3>{failures_h}</h3><div class="table-scroll"><table>{"".join(failures)}</table></div>'
        )
        page.write_text(html.replace(marker, marker + section))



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
        run([*base[:3], "--out", str(out), "--site-root", str(site), *base[3:], *extra], check=True)
        # DecBench's maintainer asked us to be honest about duplication: every
        # published score also appears with clones removed
        run([*base[:3], "--out", str(out / i18n.DEDUP), "--site-root", str(site), *base[3:], *extra,
             "--dedup-level", "renamed",
             "--dedup", *(str(pins / d) for d in meta["dedup"])], check=True)
        # policy filtering must not leave an empty or single-tool ranking, and
        # the all-row view is the whole corpus
        for view, rows in ((out, meta["targets"]), (out / i18n.DEDUP, None)):
            s = json.loads((view / "summary.json").read_text())["summary"]
            require(rows is None or s["rows"] == rows,
                    f"{view}: {s['rows']} rows, corpus {t['corpus']} has {rows}")
            require(len(s["tools"]) >= 2 and len(s["distance"]) >= 2, f"{view}: fewer than two tools")
        if meta["language"] != "c":
            audit = json.loads((w / "language-qualification.json").read_text())
            require(audit["corpus"] == meta["id"] and audit["language"] == meta["language"]
                    and audit["manifest_sha256"] == meta["manifest_sha256"], "wrong language qualification audit")
            audit["site_path"] = meta["site_path"]
            (out / "qualification.json").write_text(json.dumps(audit, sort_keys=True, indent=2) + "\n")
            for view in (out, out / i18n.DEDUP):
                add_language_audit(site, view, audit, json.loads((view / "summary.json").read_text())["summary"])
        # what each tool cost: CPU and wall time and memory per binary and per function
        md, js = i18n.SPEED_FILES
        with open(out / md, "w") as f:
            run([freshbench, "speed", str(w / "dl")], check=True, stdout=f)
        with open(out / js, "w") as f:
            run([freshbench, "speed", str(w / "dl"), "--json"], check=True, stdout=f)
    # A Pages deploy replaces the whole site. When no table owns the root (M1 is retired, and an M2
    # corpus has its own path), the landing page and its retirement notices are written here, in
    # every language, or /, /ko/ and /zh/ would disappear with this deploy (ci/AGENTS.md).
    if all(t["site_path"] for t in tables):
        assemble_landing.assemble(ROOT, site, corpora_dir)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("plan")
    p.add_argument("--run-list", type=Path, required=True)
    p.add_argument("--dispatch-runs")
    p.add_argument("--dispatch-corpus", default=corpora.LEGACY)
    p.add_argument("--published", type=Path, help="the deploy history's state (this build deploys)")
    p.add_argument("--declared", help="JSON list of the corpora live now, when the history is unknown")
    p.add_argument("--corpora", type=Path, default=corpora.CORPORA, help="the corpus directory (default: corpus/)")
    r = sub.add_parser("report")
    r.add_argument("site")
    r.add_argument("tables", type=Path)
    r.add_argument("--freshbench", required=True)
    r.add_argument("--work", type=Path, required=True)
    r.add_argument("--policy", default="", help="the report's policy arguments (--tools ... --now ...)")
    args = ap.parse_args(argv)
    if args.cmd == "plan":
        published = json.loads(args.published.read_text()) if args.published else None
        print(json.dumps(plan(args.run_list.read_text(), args.dispatch_runs, args.dispatch_corpus, published,
                              args.declared or None, corpora_dir=args.corpora), separators=(",", ":")))
    else:
        report(args.site, json.loads(args.tables.read_text()), args.freshbench, args.work, shlex.split(args.policy))


if __name__ == "__main__":
    try:
        main()
    except ValueError as e:
        print(f"error: {e}", file=sys.stderr)
        sys.exit(1)
