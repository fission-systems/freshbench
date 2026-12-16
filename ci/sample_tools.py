#!/usr/bin/env python3
"""Which tools sample.yml runs on the sample, and what its page says about them.

    sample_tools.py matrix --registry R --want JSON
    sample_tools.py info --registry R --pins P --tools JSON --work DIR
                         --run-id ID --run-date DATE --commit SHA --out FILE

`matrix` prints the JSON list of tools to run, one job each. WANT `[]` is every
registered decompiler that is not LLM-based (`language_qualification.candidate`,
the rule language qualification uses), in registry order, except one whose
registry entry says `"sample": false`. A non-empty WANT is a subset of the
candidates, each named once, and may name a `"sample": false` tool; anything
else is refused, so a tool is left out only by the registry or by naming the
others, never by failing.

`info` checks that every tool of the run left rows and outputs under DIR, and
nothing else did, then writes the site info `freshbench sample site --info`
reads, naming every candidate the run did not start (`not_run`). Every tool is a re-run tool (`rerun`), its version the one provenance
records for its pins; no output of a sweep is imported, so `others` is left
unstated and the page imports nothing.
"""
import argparse
import json
import sys
from pathlib import Path

# Run as `python3 ci/sample_tools.py` (how the workflows call every ci script),
# sys.path[0] is ci/, not the repository root, so `ci.` imports need the root.
if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci.language_qualification import candidate, pinned_version  # noqa: E402
from ci.sample_publish import tool_policy  # noqa: E402


def runnable(registry):
    return [t for t, info in registry.items() if candidate(info)]


def default(registry):
    """The tools `[]` runs: the candidates whose entry does not say `"sample": false`.

    rev.ng has it: its job did not finish within the 350-minute job limit on the
    sample, and a job that does not finish leaves no page (owner, 2026-12-16).
    It stays a candidate, so a run that names it still runs it.
    """
    required, _ = tool_policy(registry)
    wanted = set(required)
    return [t for t in runnable(registry) if t in wanted]


def listers(registry):
    """The tools the boundary track runs: every non-LLM tool that runs on the
    standard runners (not `"sweep": false`), analysis-only ones included, as a
    sweep's boundary track has them."""
    return [t for t, info in registry.items()
            if not info.get("llm", False) and info.get("sweep", True) is not False]


def _named(registry, want):
    if not isinstance(want, list) or not all(isinstance(t, str) for t in want):
        raise ValueError("tools must be a JSON list of tool names")
    if len(set(want)) != len(want):
        raise ValueError(f"a tool is named twice: {want}")
    every = runnable(registry) + [t for t in listers(registry) if t not in runnable(registry)]
    bad = [t for t in want if t not in every]
    if bad:
        raise ValueError(f"not a registered, non-LLM tool the sample runs: {bad} (choose from {every})")


def matrix(registry, want):
    """The decompile jobs: `[]` is `default`, a list its decompilers."""
    _named(registry, want)
    if not want:
        return default(registry)
    tools = [t for t in runnable(registry) if t in want]
    if not tools:
        raise ValueError(f"no decompiler among {want}: the page needs decompile rows")
    return tools


def bound_matrix(registry, want):
    """The boundary jobs: `[]` is every lister without `"sample": false`, a
    list the listers it names."""
    _named(registry, want)
    if not want:
        return [t for t in listers(registry) if registry[t].get("sample", True) is not False]
    return [t for t in listers(registry) if t in want]


def info(registry, pins, tools, work, run_id, run_date, commit, bound=()):
    work = Path(work)
    bdir = work / "bound"
    present = {p.name for p in bdir.iterdir() if p.is_dir()} if bdir.is_dir() else set()
    for t in bound:
        for v in ("as-built", "no-unwind"):
            f = bdir / t / "boundaries" / f"{t}-{v}.jsonl"
            if not f.is_file() or f.stat().st_size == 0:
                raise ValueError(f"{t}: no {v} boundary rows (its boundary job did not finish)")
    if present - set(bound):
        raise ValueError(f"boundary rows of a tool this run did not start: {sorted(present - set(bound))}")
    # rows/<tool>.jsonl and the run job's rows/<tool>.recompile.jsonl
    owner = {p.name: p.name.removesuffix(".jsonl").removesuffix(".recompile")
             for p in (work / "rows").glob("*.jsonl")}
    rows = set(owner.values())
    odd = sorted(n for n, t in owner.items() if "." in t)
    if odd:
        raise ValueError(f"not a tool's rows: {odd}")
    results = {p.name for p in (work / "root" / "results").iterdir() if p.is_dir()} \
        if (work / "root" / "results").is_dir() else set()
    for t in tools:
        rows_file = work / "rows" / f"{t}.jsonl"
        if not rows_file.is_file() or rows_file.stat().st_size == 0:
            raise ValueError(f"{t}: no rows (its job did not finish)")
        if t not in results:
            raise ValueError(f"{t}: no outputs under root/results")
    extra = (rows | results) - set(tools)
    if extra:
        raise ValueError(f"rows or outputs of a tool this run did not start: {sorted(extra)}")
    return {
        "run_id": run_id,
        "run_date": run_date,
        "freshbench_commit": commit,
        "sweep": None,
        "rerun": {t: {"version": pinned_version(t, registry, pins)}
                  for t in sorted(set(tools) | set(bound))},
        "evaluate_run_dates": {},
        "others": {"status": "", "reason": "", "missing": [], "skipped": []},
        "not_run": not_run(registry, set(tools) | set(bound)),
    }


def not_run(registry, tools):
    """Every candidate the run did not start, with why, so the page names it.

    `sample_false`: the registry leaves it out of the default list; `not_named`:
    the run named a list without it. The reasons are `sample.rs`'s constants.
    """
    every = runnable(registry) + [t for t in listers(registry) if t not in runnable(registry)]
    return {t: "sample_false" if registry[t].get("sample", True) is False else "not_named"
            for t in every if t not in tools}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("matrix")
    m.add_argument("--registry", required=True)
    m.add_argument("--want", required=True)
    m.add_argument("--track", choices=("decompile", "boundaries"), default="decompile")
    i = sub.add_parser("info")
    i.add_argument("--registry", required=True)
    i.add_argument("--pins", required=True)
    i.add_argument("--tools", required=True)
    i.add_argument("--bound-tools", default="[]")
    i.add_argument("--work", required=True)
    i.add_argument("--run-id", required=True)
    i.add_argument("--run-date", required=True)
    i.add_argument("--commit", required=True)
    i.add_argument("--out", required=True)
    a = ap.parse_args(argv)
    registry = json.loads(Path(a.registry).read_text())
    try:
        if a.cmd == "matrix":
            pick = matrix if a.track == "decompile" else bound_matrix
            print(json.dumps(pick(registry, json.loads(a.want)), separators=(",", ":")))
        else:
            bound = json.loads(a.bound_tools)
            if bound:
                _named(registry, bound)
            doc = info(registry, a.pins, matrix(registry, json.loads(a.tools)), a.work,
                       a.run_id, a.run_date, a.commit, bound=[t for t in listers(registry) if t in bound])
            Path(a.out).write_text(json.dumps(doc, indent=1, sort_keys=True) + "\n")
    except (ValueError, json.JSONDecodeError) as e:
        print(f"sample_tools.py: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
