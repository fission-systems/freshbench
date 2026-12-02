#!/usr/bin/env python3
"""Validate the M1 target population and result completeness before publication."""
import argparse
from collections import Counter
import gzip
import hashlib
import json
from pathlib import Path

REVISION = "15b6f2c52c379cf9361f22edaa75886602e5e1ff"
QUALIFY_RUN = "45460924446"
EXPECTED_TARGETS = 285875
KEY_FIELDS = ("project", "arch", "compiler", "config", "binary", "function")


def require(condition, message):
    if not condition:
        raise ValueError(message)


BINARY_FIELDS = KEY_FIELDS[:5]
# Every tag crates/freshbench/src/dataset.rs puts on a row it does not score,
# by whose failure it is (ci/test_leaderboard_gate.py parses dataset.rs and
# requires exactly these):
# - FreshBench's own: refused, never published as the tool's;
OUR_FAILURES = {"no_instruction_index": "without an instruction index",
                "scorer_panic": "where the scorer panicked"}
# - a truth gap that is the same for every tool: the row has no source graph,
#   so it is out of every tool's distance and coverage;
TRUTH_GAPS = {"source_missing"}
# - the tool's: the output cannot be scored.
TOOL_FAILURES = {"no_line_mappings", "output_unparsable", "output_has_no_function"}
VARIANTS = ("as-built", "no-unwind")


def sha256_text(text):
    return hashlib.sha256(text.encode()).hexdigest()


def truth_facts(unit, record):
    """What a reuse key of this binary must say about it: the stripped file and
    the functions requested (`crates/freshbench/src/reuse.rs`: the address with
    the Thumb bit, then the name, in address order)."""
    funcs = {f["address"] | int(bool(f.get("thumb"))): f["name"] for f in record["functions"]}
    return {"stripped_sha256": record.get("stripped_sha256"),
            "requests_sha256": sha256_text("".join(f"{a:#x} {funcs[a]}\n" for a in sorted(funcs)))}


def load_population(root, manifest):
    """(every M1 target, every M1 binary, reuse facts of each binary by
    (build, project, binary)) from the pinned truth files."""
    expected = set()
    binaries = set()
    facts = {}
    with gzip.open(manifest, "rt") as source:
        entries = [json.loads(line) for line in source if line.strip()]
    truth = {entry["path"]: entry for entry in entries
             if entry["path"].startswith("truth/") and entry["path"].endswith("/targets.json")}
    require(len(truth) == 960, f"expected 960 M1 truth files, got {len(truth)}")
    actual = {p.relative_to(root).as_posix() for p in (root / "truth").rglob("targets.json")}
    require(actual == set(truth), "downloaded truth file set differs from pinned manifest")
    for rel, entry in sorted(truth.items()):
        data = (root / rel).read_bytes()
        require(len(data) == entry["size"] and hashlib.sha256(data).hexdigest() == entry["sha256"],
                f"truth digest mismatch: {rel}")
        unit = json.loads(data)
        for binary, record in unit["binaries"].items():
            binaries.add((unit["project"], unit["arch"], unit["compiler"], unit["config"], binary))
            facts[(rel.split("/")[1], unit["project"], binary)] = truth_facts(unit, record)
            for function in record["functions"]:
                key = (unit["project"], unit["arch"], unit["compiler"], unit["config"],
                       binary, function["name"])
                require(key not in expected, f"duplicate target: {key}")
                expected.add(key)
    require(len(expected) == EXPECTED_TARGETS, f"unexpected M1 row count: {len(expected)}")
    return expected, binaries, facts


def validate_rows(rows, expected, registry, count_files=False):
    seen = {}
    scorers = set()
    files = 0
    for file in sorted(rows.glob("*.jsonl")):
        if file.name.endswith(".recompile.jsonl"):
            continue
        files += 1
        with file.open() as source:
            for line in source:
                if not line.strip():
                    continue
                row = json.loads(line)
                key = tuple(row[field] for field in KEY_FIELDS)
                tool = row["tool"]
                require(tool in registry, f"unknown tool: {tool}")
                require(not registry[tool].get("llm", False), f"LLM tool in M1 ranking: {tool}")
                require(key in expected, f"unexpected target: {key}")
                require(bool(row["scorer"]), "empty scorer ID")
                scorers.add(row["scorer"])
                # a failure of FreshBench, not the tool: no instruction index
                # for the target (infrastructure or truth), or a panic of the
                # scorer itself. Either would be charged to the tool as an
                # unscored row, so it is never published.
                for tag, what in OUR_FAILURES.items():
                    require(tag not in row.get("tags", []), f"row {what}: {tool} {key}")
                # rows from schema 1 say it per metric (`row_schema`, `status`);
                # the tag check above stays for rows from before it
                broken = sorted(m for m, v in (row.get("status") or {}).items()
                                if v == "infrastructure_error")
                require(not broken,
                        f"row with an infrastructure error on {', '.join(broken)}: {tool} {key}")
                seen.setdefault(tool, set()).add(key)
    require(len(scorers) == 1, f"expected one scorer ID, got {scorers}")
    require(len(seen) >= 2, "at least two tools with results are required for a leaderboard")
    incomplete = []
    for tool, keys in sorted(seen.items()):
        missing = len(expected - keys)
        print(f"{tool}: {len(keys)}/{len(expected)} rows ({missing} missing)")
        if missing:
            incomplete.append(tool)
    require(not incomplete, f"incomplete result sets: {', '.join(incomplete)}")
    return files if count_files else set(seen)


SAMPLE_MARKER = "SAMPLE.json"


def refuse_sample(*dirs):
    """A sample-set run (`freshbench sample run`) is never published: refuse any
    result directory that is, holds or sits in a run directory marked
    `SAMPLE.json`, or whose provenance says `"sample": true`. (Its rows are
    also a small part of M1, so `validate_rows` refuses them as incomplete;
    this names the reason.)"""
    for d in dirs:
        d = Path(d)
        marks = [d / SAMPLE_MARKER, d.parent / SAMPLE_MARKER, d.parent.parent / SAMPLE_MARKER]
        if d.is_dir():
            marks += list(d.rglob(SAMPLE_MARKER))
            for prov in d.rglob("provenance.json"):
                if json.loads(prov.read_text()).get("sample"):
                    marks.append(prov)
        found = [m for m in marks if m.is_file()]
        require(not found, f"sample-set results are never published: {found[0] if found else ''}")


def validate_boundaries(dirs, binaries, registry):
    """Every tool with boundary rows has one for every M1 binary in both
    variants. A binary without a row is not counted as found or missed by
    the summary, so a tool whose job was cancelled would be scored on fewer
    binaries than the others; an explicit failure (`error`) is a row."""
    seen = {}
    for d in dirs:
        for file in sorted(Path(d).rglob("*.jsonl")):
            if file.parent.name != "boundaries":
                continue
            with file.open() as source:
                for n, line in enumerate(source, 1):
                    if not line.strip():
                        continue
                    row = json.loads(line)
                    tool, variant = row["tool"], row["variant"]
                    require(tool in registry, f"unknown tool in boundary rows: {tool}")
                    require(not registry[tool].get("llm", False), f"LLM tool in M1 boundaries: {tool}")
                    require(variant in VARIANTS, f"{file}:{n}: unknown variant {variant}")
                    key = tuple(row[field] for field in BINARY_FIELDS)
                    require(key in binaries, f"{file}:{n}: unexpected binary {key}")
                    mine = seen.setdefault((tool, variant), {})
                    require(key not in mine or mine[key] == row,
                            f"boundary rows disagree: {tool} {variant} {key}")
                    mine[key] = row
    incomplete = []
    for tool in sorted({t for t, _ in seen}):
        for variant in VARIANTS:
            have = seen.get((tool, variant), {})
            missing = len(binaries - set(have))
            print(f"{tool} {variant}: {len(have)}/{len(binaries)} binaries ({missing} missing)")
            if missing:
                incomplete.append(f"{tool} {variant}")
    require(not incomplete, f"incomplete boundary results: {', '.join(incomplete)}")
    return {t for t, _ in seen}


def result_dirs(d):
    """Every `rows/` or `boundaries/` directory under `d` that holds a result
    file at any depth, the way ci/collect_runs.sh finds row files
    (`*/rows/*.jsonl`, nested ones included), with those files."""
    found = {}
    for f in sorted(Path(d).rglob("*.jsonl")):
        parts = f.relative_to(d).parts[:-1]
        for i in range(len(parts) - 1, -1, -1):
            if parts[i] in ("rows", "boundaries"):
                found.setdefault(Path(d).joinpath(*parts[:i + 1]), []).append(f)
                break
    return found


def validate_provenance_present(dirs, row_files=None):
    """Every job that contributed rows or boundary rows left a
    `provenance.json` beside them that describes it. Reuse is checked from that
    file only, so a job without one, or with one that lists none of its
    outputs, would publish outputs whose reuse nobody checked.

    - at least one job: a missing or empty directory is a refusal, not a pass;
    - `row_files`, the number of row files the gate scored, matches the row
      files found here, so no row came from outside a job;
    - the provenance's tool is the tool of every row beside it;
    - a job of a reusable tool (not fission) lists its outputs; an empty list
      is accepted only from a decompile job the memory cap hit (before #77
      those jobs deleted their list) that has its timing, and never when that
      timing says it took a binary from an earlier run.
    Returns the number of jobs."""
    jobs, problems, rows_seen = 0, [], 0
    for d in dirs:
        for res, files in result_dirs(d).items():
            jobs += 1
            if res.name == "rows":
                rows_seen += sum(1 for f in files if not f.name.endswith(".recompile.jsonl"))
            prov_file = res.parent / "provenance.json"
            if not prov_file.is_file():
                problems.append(f"no provenance.json beside {res}")
                continue
            prov = json.loads(prov_file.read_text())
            tool = prov.get("tool")
            tools = set()
            for f in files:
                if f.name.endswith(".recompile.jsonl"):
                    continue
                with f.open() as source:
                    tools.update(json.loads(line)["tool"] for line in source if line.strip())
            if tools - {tool}:
                problems.append(f"{prov_file}: says {tool}, rows beside it are {sorted(tools)}")
            entries = prov.get("reuse") or []
            timings = sorted(res.parent.rglob("timing.jsonl"))
            # a decompile job's timing says per binary whether it was taken
            # from an earlier run, so an empty list can be checked against
            # it; a boundary job records reuse nowhere else, so its empty
            # list cannot be, and is refused
            legacy_oom = ((res.parent / "oom-kills.txt").is_file()
                          and prov.get("track") == "decompile" and bool(timings))
            if tool != "fission" and not entries and not legacy_oom:
                problems.append(f"{prov_file}: a {tool} job that lists no outputs")
            took = Counter()
            for t in timings:
                for line in t.read_text().splitlines():
                    if line.strip() and json.loads(line).get("reused_from") is not None:
                        took[json.loads(line)["binary"]] += 1
            listed = Counter(e["parts"]["binary"] for e in entries if e.get("reused_from") is not None)
            if took - listed:
                problems.append(f"{prov_file}: timing took {sorted((took - listed).elements())} "
                                "from earlier runs, the provenance does not list them")
    for p in problems:
        print(p)
    require(jobs > 0, "no job with results")
    require(not problems, f"{len(problems)} problems in the provenance of {jobs} jobs")
    if row_files is not None:
        require(row_files == rows_seen,
                f"{row_files} row files scored, {rows_seen} found in jobs with provenance")
    return jobs


def reuse_key(parts):
    """`reuse::key`: SHA-256 of the compact JSON with sorted names."""
    return sha256_text(json.dumps(parts, sort_keys=True, separators=(",", ":"), ensure_ascii=False))


def validate_reuse(dirs, facts, registry):
    """Check what every job's `provenance.json` says about reused outputs: each
    key is the hash of its parts, the parts describe this job's tool, version
    and track and this corpus's binary and requests, an output taken from an
    earlier run was recorded there under exactly the same key, fission is
    never reused, and one tool has one version, adapter and harness in the
    whole table. Returns (entries, reused entries)."""
    seen = {}
    total = reused = 0
    for d in dirs:
        for file in sorted(Path(d).rglob("provenance.json")):
            job = json.loads(file.read_text())
            for e in job.get("reuse", []):
                total += 1
                parts = e["parts"]
                tool = job["tool"]
                where = f"{file}: {tool} {parts.get('project')} {parts.get('binary')}"
                require(e["key"] == reuse_key(parts), f"{where}: key is not the hash of its parts")
                require(parts["tool"] == tool and tool in registry, f"{where}: key of another tool")
                require(parts["tool_version"] == job["tool_version"],
                        f"{where}: key of another tool version")
                require(parts["track"] == job["track"], f"{where}: key of another track")
                require(parts["project"] == job["project"], f"{where}: key of another project")
                truth = facts.get((parts["build"], parts["project"], parts["binary"]))
                require(truth is not None, f"{where}: not an M1 binary")
                require(parts["stripped_sha256"] == truth["stripped_sha256"],
                        f"{where}: key of another binary file")
                if parts["track"] == "decompile":
                    require(parts["requests_sha256"] == truth["requests_sha256"],
                            f"{where}: key of other requested functions")
                elif parts["variant"] == "as-built":
                    require(parts["input_sha256"] == truth["stripped_sha256"],
                            f"{where}: key of another input")
                if e.get("reused_from") is not None:
                    reused += 1
                    require(tool != "fission", f"{where}: a fission output was reused")
                    require(str(e["reused_from"]).isdigit(), f"{where}: reused from no run")
                    require(e.get("source_key") == e["key"],
                            f"{where}: reused output's key does not match")
                    require(e.get("reusable") is True, f"{where}: reused an output marked unusable")
                one = (parts["tool_version"], parts["adapter_sha256"], parts["harness_sha256"])
                require(seen.setdefault(tool, one) == one,
                        f"{tool}: outputs of two versions, adapters or harnesses in one table")
    print(f"reuse: {reused} of {total} recorded outputs taken from earlier runs")
    return total, reused


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--rows", type=Path, required=True)
    parser.add_argument("--meta", type=Path, required=True)
    parser.add_argument("--registry", type=Path, required=True)
    parser.add_argument("--boundaries", type=Path, nargs="*", default=[],
                        help="directories holding the boundary track's boundaries/*.jsonl")
    parser.add_argument("--provenance", type=Path, nargs="*", default=[],
                        help="directories holding the jobs' provenance.json")
    args = parser.parse_args()
    meta = json.loads(args.meta.read_text())
    require(meta["pins"]["corpus build (qualify-arch run)"] == QUALIFY_RUN,
            "result provenance does not match M1 qualification run")
    registry = json.loads(args.registry.read_text())
    refuse_sample(args.rows, *args.boundaries, *args.provenance)
    targets, binaries, facts = load_population(args.corpus, args.manifest)
    row_files = validate_rows(args.rows, targets, registry, count_files=True)
    validate_boundaries(args.boundaries, binaries, registry)
    validate_provenance_present(args.provenance, row_files)
    validate_reuse(args.provenance, facts, registry)
    print(f"M1 publication gate passed: {REVISION}")


if __name__ == "__main__":
    main()
