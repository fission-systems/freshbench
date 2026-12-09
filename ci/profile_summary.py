#!/usr/bin/env python3
"""Summarise FRESHBENCH_PROFILE logs: per-stage time and share, peak RSS, and
an Amdahl comparison against tool execution time from timing.jsonl.

    ci/profile_summary.py profile.jsonl [more.jsonl ...] [--timing timing.jsonl ...]
                          [--json]

A log may hold several runs (each starts with a `meta` line). Runs are
reported separately; medians require matching run metadata and stage sets.

Stage kinds (see crates/freshbench/src/profile.rs):
  phase  serial section, wall time (also summed per stage)
  agg    per-function/file work over all threads: busy_ns is thread time

Shares: phases are shares of the run's wall time. Per-function stages are
shares of the total busy thread time of the per-function stages, and
`score_parallel` is the wall time they were spread over, so
busy / (wall * jobs) is the parallel efficiency of scoring.

Amdahl illustration: tool time T is the sum of per-binary wall_s, not
elapsed makespan when tool jobs overlap. Scoring time S is run wall time.
T + S/f is a serial-work illustration, not an end-to-end sweep forecast.
"""
import argparse
import json
import os
import re
import statistics
import sys

# stages whose busy time is per-function work spread over threads
PER_FUNCTION = [
    "dwarf_ranges", "dwarf_signatures", "source_parse", "source_cfg",
    "joern_source_cfg", "evidence", "cache_key", "output_parse",
    "output_cfg", "joern_output_cfg", "ged", "joern_ged", "types",
]
# serial phases, in run order
PHASES = [
    "corpus_load", "truth_load", "instruction_index", "binary_imports",
    "identities", "cache_io", "score_parallel", "rows_write", "truth_build", "report",
]


# Identical labels alone are not a provenance or workload identity. Preserve
# these values, including explicit nulls for older logs.
COMPARABILITY = (
    "command", "jobs", "commit", "rustc", "cargo_lock_sha256", "build_profile",
    "corpus_revision", "scorer", "ged_budget", "cpu_model", "cores",
    "memory_bytes", "os", "arch", "os_version",
)


def read_runs(paths):
    runs = []
    for p in paths:
        cur = None
        # `name-rN.jsonl` is repetition N of `name`
        group = re.sub(r"-r\d+(\.jsonl)?$", "", os.path.basename(p).removesuffix(".jsonl"))
        with open(p) as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                r = json.loads(line)
                if r.get("kind") == "meta":
                    # records of a run follow its meta only if written by
                    # finish(), which writes meta first
                    cur = {"meta": r, "phase": {}, "agg": {}, "rss": {}, "group": group}
                    runs.append(cur)
                elif cur is None:
                    raise SystemExit(f"{p}: record before any meta line")
                elif r["kind"] == "phase":
                    s = r["stage"]
                    cur["phase"][s] = cur["phase"].get(s, 0) + r["wall_ns"]
                    if r.get("rss_hwm_kib"):
                        cur["rss"][s] = max(cur["rss"].get(s, 0), r["rss_hwm_kib"])
                elif r["kind"] == "agg":
                    cur["agg"][r["stage"]] = r
    return runs


def tool_seconds(paths):
    wall = cpu = 0.0
    rss = 0.0
    n = 0
    for p in paths:
        with open(p) as f:
            for line in f:
                if line.strip():
                    t = json.loads(line)
                    wall += t.get("wall_s", 0.0)
                    cpu += t.get("cpu_s", 0.0)
                    rss = max(rss, t.get("max_rss_mb", 0.0))
                    n += 1
    return {"binaries": n, "wall_s": wall, "cpu_s": cpu, "max_rss_mb": rss}


def summarise(run):
    m = run["meta"]
    total = m["total_wall_ns"] / 1e9
    jobs = m.get("jobs") or 1
    out = {
        "command": m.get("command"), "jobs": jobs, "total_wall_s": total,
        "metadata": {k: m.get(k) for k in COMPARABILITY},
        "peak_rss_mib": (m.get("peak_rss_kib") or 0) / 1024,
        "cpu_s": m.get("cpu_s"), "load_avg_1m": m.get("load_avg_1m_at_end"),
        "phases": [], "per_function": [],
    }
    for s in PHASES:
        if s in run["phase"]:
            w = run["phase"][s] / 1e9
            out["phases"].append({
                "stage": s, "wall_s": w, "share": w / total if total else 0,
                "rss_hwm_mib": run["rss"].get(s, 0) / 1024,
            })
    # thread CPU time when the log has it: wall time per thread inflates when
    # the machine is shared
    key = "cpu_ns" if all("cpu_ns" in a for a in run["agg"].values()) else "busy_ns"
    out["time_basis"] = "thread CPU" if key == "cpu_ns" else "thread wall"
    busy = sum(run["agg"][s][key] for s in PER_FUNCTION if s in run["agg"])
    for s in PER_FUNCTION:
        a = run["agg"].get(s)
        if a:
            out["per_function"].append({
                "stage": s, "count": a["count"], "busy_s": a[key] / 1e9,
                "share": a[key] / busy if busy else 0,
                "mean_ms": a[key] / a["count"] / 1e6,
                "max_ms": (a["max_cpu_ns"] if key == "cpu_ns" and "max_cpu_ns" in a
                           else a["max_ns"]) / 1e6,
            })
    par = run["phase"].get("score_parallel", 0) / 1e9
    out["busy_s"] = busy / 1e9
    out["wall_busy_s"] = sum(run["agg"][s]["busy_ns"] for s in PER_FUNCTION if s in run["agg"]) / 1e9
    # DWARF range indexing precedes score_parallel; exclude it from
    # the numerator. Signature spans in rescore are inside score_parallel.
    scoring_busy = busy - run["agg"].get("dwarf_ranges", {}).get(key, 0)
    out["parallel_efficiency"] = (scoring_busy / 1e9) / (par * jobs) if par and jobs else None
    return out


def amdahl(scoring_s, tool):
    if not tool or not tool["wall_s"]:
        return None
    t = tool["wall_s"]
    rows = []
    for f in (1, 2, 4, 10, None):
        serial = t + (scoring_s / f if f is not None else 0)
        rows.append({"scoring_speedup": f,
                     "end_to_end_s": serial, "gain": (t + scoring_s) / serial})
    return {"basis": "summed_binary_wall_serial_illustration", "tool_s": t, "scoring_s": scoring_s,
            "scoring_share": scoring_s / (t + scoring_s), "table": rows}


def render(sums, tool):
    o = []
    for s in sums:
        o.append(f"## {s['command']} jobs={s['jobs']}: {s['total_wall_s']:.2f} s wall, "
                 f"peak RSS {s['peak_rss_mib']:.0f} MiB"
                 + (f", CPU {s['cpu_s']:.2f} s" if s.get("cpu_s") is not None else "")
                 + (f", load {s['load_avg_1m']:.1f}" if s.get("load_avg_1m") is not None else ""))
        o.append("")
        o.append("| phase | wall s | share | peak RSS MiB at end |")
        o.append("|---|---:|---:|---:|")
        for p in s["phases"]:
            o.append(f"| {p['stage']} | {p['wall_s']:.3f} | {p['share']*100:.1f}% | {p['rss_hwm_mib']:.0f} |")
        o.append("")
        o.append("| per-function stage | calls | busy s | share of busy | mean ms | max ms |")
        o.append("|---|---:|---:|---:|---:|---:|")
        for p in s["per_function"]:
            o.append(f"| {p['stage']} | {p['count']} | {p['busy_s']:.3f} | {p['share']*100:.1f}% | "
                     f"{p['mean_ms']:.3f} | {p['max_ms']:.1f} |")
        if s["parallel_efficiency"] is not None:
            o.append("")
            o.append(f"busy {s['busy_s']:.2f} s ({s.get('time_basis', 'thread wall')}); "
                     f"parallel efficiency "
                     f"{s['parallel_efficiency']*100:.0f}% (busy / (score_parallel wall x jobs))")
        a = amdahl(s["total_wall_s"], tool)
        if a:
            o.append("")
            o.append(f"Amdahl illustration vs summed binary wall time {a['tool_s']:.0f} s (timing.jsonl): scoring is "
                     f"{a['scoring_share']*100:.1f}% of serial-equivalent tool+scoring")
            o.append("")
            o.append("| scoring speed-up | serial-equivalent s | illustrative gain |")
            o.append("|---:|---:|---:|")
            for r in a["table"]:
                f = "inf" if r["scoring_speedup"] is None else f"{r['scoring_speedup']:g}x"
                o.append(f"| {f} | {r['end_to_end_s']:.1f} | {r['gain']:.2f}x |")
        o.append("")
    return "\n".join(o)


def median_of(sums):
    """One summary whose numbers are the medians of the repetitions."""
    def med(f):
        return statistics.median(f(s) for s in sums)
    base = dict(sums[0])
    for s in sums[1:]:
        if s["metadata"] != base["metadata"] or s["time_basis"] != base["time_basis"]:
            raise ValueError("repetitions have different run metadata or time basis")
        for key in ("phases", "per_function"):
            if [r["stage"] for r in s[key]] != [r["stage"] for r in base[key]]:
                raise ValueError("repetitions have different stage sets")
    base["repetitions"] = len(sums)
    base["total_wall_s"] = med(lambda s: s["total_wall_s"])
    base["peak_rss_mib"] = med(lambda s: s["peak_rss_mib"])
    base["busy_s"] = med(lambda s: s["busy_s"])
    base["wall_busy_s"] = med(lambda s: s["wall_busy_s"])
    for k in ("cpu_s", "load_avg_1m"):
        vals = [s[k] for s in sums if s.get(k) is not None]
        base[k] = statistics.median(vals) if vals else None
    eff = [s["parallel_efficiency"] for s in sums if s["parallel_efficiency"] is not None]
    base["parallel_efficiency"] = statistics.median(eff) if eff else None
    for key, fields in (("phases", ("wall_s", "share", "rss_hwm_mib")),
                        ("per_function", ("count", "busy_s", "share", "mean_ms", "max_ms"))):
        rows = []
        for i, row in enumerate(sums[0][key]):
            row = dict(row)
            for fld in fields:
                vals = [s[key][i][fld] for s in sums
                        if i < len(s[key]) and s[key][i]["stage"] == row["stage"]]
                row[fld] = statistics.median(vals)
            rows.append(row)
        base[key] = rows
    return base


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("logs", nargs="+")
    ap.add_argument("--timing", nargs="*", default=[])
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--median", action="store_true",
                    help="group `name-rN.jsonl` repetitions and report their medians")
    a = ap.parse_args(argv)
    runs = read_runs(a.logs)
    if not runs:
        raise SystemExit("no runs in the logs")
    sums = [summarise(r) for r in runs]
    if a.median:
        groups = {}
        for r, s in zip(runs, sums):
            groups.setdefault((r["group"], s["jobs"]), []).append(s)
        sums = []
        for (name, jobs), g in groups.items():
            try:
                m = median_of(g)
            except ValueError as e:
                raise SystemExit(f"{name}, jobs={jobs}: {e}") from e
            m["command"] = f"{name} (median of {len(g)})"
            sums.append(m)
    tool = tool_seconds(a.timing) if a.timing else None
    if a.json:
        json.dump({"runs": sums, "tool": tool,
                   "amdahl": [amdahl(s["total_wall_s"], tool) for s in sums]},
                  sys.stdout, indent=1, allow_nan=False)
        print()
    else:
        print(render(sums, tool))


if __name__ == "__main__":
    main()
