#!/usr/bin/env python3
"""The pinned per-binary costs a sharded tool's binaries are balanced by.

`freshbench` gives each shard of a job the binaries that balance their past
cost (crates/freshbench/src/shard.rs, `balance`): this script writes the table
it embeds, `ci/shard_costs.json`, from the `timing.jsonl` files of a sweep's
collected evaluate artifacts (`results/<tool>/<build>/<project>/timing.jsonl`).

A binary's cost is the wall time it occupied its job: its run, plus the first
run beside other binaries when it was run again alone (`solo_rerun`). Only the
decompile track, and only tools and architectures the registry shards. The same
artifacts always give the same table: keys sorted, a binary seen twice keeps
its highest cost. Never feed it live timing at dispatch: the table is checked
in with the run it came from (`--source`), and a change to it is a reviewed PR.

  python3 ci/shard_costs.py --source "sweep <id> (evaluate runs ...)" DIR... > ci/shard_costs.json
"""
import argparse
import json
from pathlib import Path


def sharded(registry, tool, arch):
    n = (registry.get(tool, {}).get("shards") or {}).get(arch, 1)
    return isinstance(n, int) and n > 1


def costs(registry, roots):
    """{tool: {arch: {"build/project/binary": seconds}}}"""
    out = {}
    for root in roots:
        for f in sorted(Path(root).rglob("timing.jsonl")):
            parts = f.parts
            if "results" not in parts or len(parts) - parts.index("results") != 5:
                continue
            _, tool, build, project, _ = parts[parts.index("results"):]
            for line in f.read_text().splitlines():
                if not line.strip():
                    continue
                t = json.loads(line)
                if t.get("track") != "decompile" or t.get("tool") != tool:
                    continue
                if not sharded(registry, tool, t["arch"]):
                    continue
                first = ((t.get("solo_rerun") or {}).get("first_usage") or {}).get("wall_s", 0.0)
                cost = round(float(t["wall_s"]) + float(first), 1)
                table = out.setdefault(tool, {}).setdefault(t["arch"], {})
                key = f"{build}/{project}/{t['binary']}"
                table[key] = max(cost, table.get(key, 0.0))
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--registry", type=Path, default=Path("ci/tools.json"))
    ap.add_argument("--source", required=True, help="the sweep and runs the artifacts come from")
    ap.add_argument("roots", nargs="+", type=Path, help="collected evaluate artifacts")
    a = ap.parse_args()
    registry = json.loads(a.registry.read_text())
    print(json.dumps({"source": a.source, "costs": costs(registry, a.roots)}, indent=1, sort_keys=True))


if __name__ == "__main__":
    main()
