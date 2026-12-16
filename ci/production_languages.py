#!/usr/bin/env python3
"""Inventory production language prerequisites and verify bounded raw-pilot probes.

A raw-pilot probe is not a function-selection, scorer or leaderboard qualification.
"""
import argparse
from collections import Counter
import gzip
import json
from pathlib import Path
import re
import sys
import subprocess

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from ci import corpora, performance_qualify as q, production_qualify as pq

LANGS = ("c", "cpp", "go", "rust")


def pilot_entries(folder):
    manifest = folder / "manifest.jsonl.gz"
    digest = (folder / "digest.txt").read_text().strip()
    q.require(re.fullmatch(r"[0-9a-f]{64}", digest) and q.sha(manifest, compressed=True) == digest,
              "raw-pilot manifest digest mismatch")
    entries = {}
    with gzip.open(manifest, "rt") as f:
        for r in map(q.strict_json, f):
            path = Path(r["path"])
            q.require(path.parts and not path.is_absolute() and ".." not in path.parts
                      and path.as_posix() == r["path"] and r["path"] not in entries
                      and re.fullmatch(r"[0-9a-f]{64}", r["sha256"])
                      and type(r["size"]) is int and r["size"] >= 0, "bad pilot manifest entry")
            entries[r["path"]] = r
    q.require(entries, "empty raw pilot")
    return digest, entries


def probe_paths(entries):
    """Deterministic smallest stripped asset, its exact debug peer and its source."""
    candidates = [e for e in entries.values() if e["kind"] == "stripped"]
    q.require(candidates, "no stripped pilot binaries")
    stripped = min(candidates, key=lambda e: (e["size"], e["path"]))
    peer = "binaries/" + stripped["path"].split("/", 1)[1]
    q.require(peer in entries and entries[peer]["kind"] == "binary"
              and entries[peer]["project"] == stripped["project"]
              and entries[peer]["build"] == stripped["build"]
              and entries[peer]["source_commit"] == stripped["source_commit"], "no matching debug peer")
    sources = [e["path"] for e in entries.values() if e["kind"] == "source_archive"
               and e["project"] == stripped["project"] and e["source_commit"] == stripped["source_commit"]]
    q.require(len(sources) == 1, "missing or duplicate matching source archive")
    return sorted([stripped["path"], peer, *sources])


def inventory(corpora_dir, registry, out=None, revision=None, dataset=None, max_bytes=0):
    registered = {lang: [] for lang in LANGS}
    for cid in corpora.available(corpora_dir):
        meta = corpora.load(cid, corpora_dir)
        registered[meta["language"]].append(dict(corpus=cid, revision=meta["revision"],
                                                  manifest_sha256=meta["manifest_sha256"],
                                                  targets=meta["targets"]))
    report = {"internal": True, "publishable": False, "languages": {}}
    total = 0
    probes = []
    for lang in LANGS:
        tools = sorted(t for t, info in registry.items() if lang in info.get("languages", ["c"])
                       and info.get("decompile", True) and info.get("sweep", True) and not info.get("llm", False))
        row = {"registered_corpora": registered[lang], "registered_decompile_tools": tools,
               "status": "registered_unqualified" if registered[lang] and tools else "blocked",
               "issues": []}
        if not registered[lang]:
            row["issues"].append("no registered frozen corpus")
        if not tools:
            row["issues"].append("no registered language-specific decompile tools")
        folder = Path(corpora_dir) / f"pilot-{lang}"
        if folder.is_dir():
            digest, entries = pilot_entries(folder)
            paths = probe_paths(entries)
            size = sum(entries[p]["size"] for p in paths)
            row["raw_pilot"] = {"manifest_sha256": digest, "files": len(entries),
                                "bytes": sum(e["size"] for e in entries.values()),
                                "kinds": dict(Counter(e["kind"] for e in entries.values())),
                                "probe_paths": paths, "probe_bytes": size, "probe_verified": False}
            if out is not None:
                # Use the explicit immutable dataset revision only if it is
                # the revision recorded by this reviewed raw-pilot README.
                readme = (folder / "README.md").read_text()
                q.require(f"| revision | `{revision}`" in readme and f"datasets/{dataset}" in readme,
                          "probe dataset or revision differs from reviewed pilot")
                total += size
                probes.append((folder.name, paths, entries, row))
        report["languages"][lang] = row
    if out is not None:
        q.require(total <= max_bytes and not out.exists(), "probe byte cap/new directory required")
        out.mkdir(parents=True)
        for name, paths, entries, row in probes:
            url = f"https://huggingface.co/datasets/{dataset}/resolve/{revision}/{name}"
            root = out / name
            for p in paths:
                pq.checked_file(root, p, entries, url=url)
            row["raw_pilot"].update(probe_verified=True, probe_revision=revision)
    return report


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--corpora", type=Path, default=corpora.CORPORA)
    p.add_argument("--registry", type=Path, default=Path("ci/tools.json"))
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--probe-dir", type=Path)
    p.add_argument("--probe-revision")
    p.add_argument("--probe-dataset")
    p.add_argument("--max-bytes", type=int, default=0)
    args = p.parse_args()
    try:
        q.require(not args.out.exists(), "new output report required")
        if args.probe_dir:
            q.require(re.fullmatch("[0-9a-f]{40}", args.probe_revision or "")
                      and re.fullmatch("[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", args.probe_dataset or ""),
                      "probe requires immutable dataset and revision")
        report = inventory(args.corpora, q.strict_json(args.registry.read_text()), args.probe_dir,
                           args.probe_revision, args.probe_dataset, args.max_bytes)
        with args.out.open("x") as f:
            json.dump(report, f, indent=2)
            f.write("\n")
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as e:
        print(f"language inventory failed: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
