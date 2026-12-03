#!/usr/bin/env python3
"""Which `eval-*` artifacts of a sweep the sample section needs.

`freshbench sample run --others` rescores other tools' outputs for the
sample's binaries. Those outputs sit in the sweep's `eval-<project>-<arch>-<tool>`
artifacts (`eval-<project>-<arch>-<tool>-<build>` for a project the sweep
splits by build). The sample touches 18 projects in 4 architectures, so only
those artifacts of registered tools are downloaded, not the whole sweep's.

    sample_others.py SAMPLE.jsonl REGISTRY.json < artifacts.json

`artifacts.json` is a list of {"run": <evaluate run id>, "name": <artifact name>};
the wanted ones are printed as `<run>\\t<name>`, sorted, one per line. The tool
under test (`fission`) is never wanted: its outputs are produced by the run.
"""
import json
import re
import sys


def wanted_pairs(sample_lines):
    """(project, arch) pairs of the sample's rows; the first line is its header."""
    pairs = set()
    for number, line in enumerate(sample_lines):
        if not line.strip():
            continue
        row = json.loads(line)
        if number == 0:
            if "sample_set" not in row:
                raise ValueError("not a sample file: the first line is no header")
            continue
        pairs.add((row["project"], row["arch"]))
    if not pairs:
        raise ValueError("the sample has no rows")
    return pairs


def registered_tools(registry, skip=("fission",)):
    """Registered tools whose outputs a sweep has: not the tool under test, not
    one the sweep leaves out (`"sweep": false`) or does not decompile."""
    return {t for t, info in registry.items()
            if t not in skip and info.get("sweep", True) and info.get("decompile", True)}


def select(artifacts, pairs, tools):
    """The (run, name) of every artifact of a wanted (project, arch, tool).
    The name is matched exactly up to an optional `-<build>` and `-s<K>of<N>` (shard) suffix, so a tool
    whose name starts with another's (ghidra, ghidra-rs) never pulls in the
    other's artifacts through the shorter name."""
    out = set()
    for a in artifacts:
        name = a["name"]
        for project, arch in pairs:
            prefix = f"eval-{project}-{arch}-"
            if not name.startswith(prefix):
                continue
            rest = name[len(prefix):]
            # the longest registered name that `rest` is, or starts with before "-<build>"
            owner = max((t for t in tools if rest == t or rest.startswith(t + "-")),
                        key=len, default=None)
            if owner is None:
                continue
            tail = rest[len(owner):]
            # `-<build>` and/or `-s<K>of<N>` (a tool run in shards of binaries, ci/tools.json)
            if re.fullmatch(r"(?:-(?:[a-z0-9_]+-)?[a-z]+-O[0-9s](?:-noinline)?)?(?:-s\d+of\d+)?", tail):
                out.add((str(a["run"]), name))
    return sorted(out)


def main(argv):
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    with open(argv[1]) as f:
        pairs = wanted_pairs(f.read().splitlines())
    with open(argv[2]) as f:
        tools = registered_tools(json.load(f))
    for run, name in select(json.load(sys.stdin), pairs, tools):
        print(f"{run}\t{name}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
