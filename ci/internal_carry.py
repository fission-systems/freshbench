#!/usr/bin/env python3
"""Assemble an internal comparison run: one tool re-measured, the others carried.

    ci/internal_carry.py --fresh DIR --carry DIR --tool fission --out RUN

DIR holds downloaded artifacts as the publication collection leaves them
(`<run id>/<artifact>/{rows,results,provenance.json,...}`). `--fresh` is the
new run of `--tool` alone (a `sweep.yml` run with `tools=["fission"]`);
`--carry` is an earlier sweep's. RUN gets

    INTERNAL.json    the marker: what was re-measured, what was carried from where
    dl/              the fresh artifacts, and every other tool's artifacts carried
                     over; each provenance.json says `"internal": true`
    baseline/        the re-measured tool's own artifacts from the earlier sweep

and `freshbench internal compare RUN` prints the comparison. Such a run mixes
sweeps, so it is never published: the marker and the flag make
`ci/leaderboard_gate.py` and the official `report` refuse it
(freshbench::internal). Rows from two scorers are refused here as well: scores
of different scorers are not comparable. Nothing is written to a site.
"""
import argparse
import json
import shutil
import sys
from pathlib import Path

MARKER = "INTERNAL.json"


def artifacts(root):
    """[(run id, artifact dir)] of a collection."""
    root = Path(root)
    return [(run.name, art) for run in sorted(root.iterdir()) if run.is_dir()
            for art in sorted(run.iterdir()) if art.is_dir()]


def tool_of(art):
    prov = art / "provenance.json"
    if not prov.is_file():
        raise ValueError(f"{art}: no provenance.json, so its tool is not known")
    return json.loads(prov.read_text())["tool"]


def scorers_of(art):
    found = set()
    for f in sorted(art.glob("rows/*.jsonl")):
        if f.name.endswith(".recompile.jsonl"):
            continue
        for line in f.read_text().splitlines():
            if line.strip():
                found.add(json.loads(line)["scorer"])
    return found


def put(art, dest, **flags):
    shutil.copytree(art, dest)
    prov = dest / "provenance.json"
    doc = json.loads(prov.read_text())
    doc.update(internal=True, **flags)
    prov.write_text(json.dumps(doc, indent=2) + "\n")


def assemble(fresh, carry, tool, out):
    out = Path(out)
    if out.exists() and any(out.iterdir()):
        raise ValueError(f"{out} is not empty: an internal run is assembled once")
    fresh_arts, carry_arts = artifacts(fresh), artifacts(carry)
    if not fresh_arts:
        raise ValueError(f"no artifacts under {fresh}")
    for run, art in fresh_arts:
        if tool_of(art) != tool:
            raise ValueError(f"{art}: the fresh run is for {tool} alone, this is {tool_of(art)}")
    carried = [(run, art) for run, art in carry_arts if tool_of(art) != tool]
    baseline = [(run, art) for run, art in carry_arts if tool_of(art) == tool]
    if not carried:
        raise ValueError(f"nothing to carry: {carry} has no tool other than {tool}")
    fresh_scorers = set().union(*(scorers_of(a) for _, a in fresh_arts))
    carried_scorers = set().union(*(scorers_of(a) for _, a in carried))
    if len(fresh_scorers | carried_scorers) > 1:
        raise ValueError("the fresh and the carried rows come from different scorers "
                         f"{sorted(fresh_scorers | carried_scorers)}: run a full sweep instead")
    out.mkdir(parents=True, exist_ok=True)
    for run, art in fresh_arts:
        put(art, out / "dl" / run / art.name, fresh_run=run)
    for run, art in carried:
        put(art, out / "dl" / run / art.name, carried_from=run)
    for run, art in baseline:
        put(art, out / "baseline" / run / art.name, carried_from=run)
    marker = {
        "internal": True,
        "fresh_tool": tool,
        "fresh_runs": sorted({r for r, _ in fresh_arts}),
        "carried_from": sorted({r for r, _ in carried}),
        "scorer": sorted(fresh_scorers | carried_scorers),
        "note": "an internal comparison: it mixes sweeps and is never published",
    }
    (out / MARKER).write_text(json.dumps(marker, indent=2) + "\n")
    return marker


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--fresh", required=True)
    ap.add_argument("--carry", required=True)
    ap.add_argument("--tool", required=True)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    try:
        marker = assemble(args.fresh, args.carry, args.tool, args.out)
    except ValueError as e:
        sys.exit(f"internal_carry: {e}")
    print(f"{args.out}: {args.tool} from {marker['fresh_runs']}, the others carried from {marker['carried_from']}")


if __name__ == "__main__":
    main()
