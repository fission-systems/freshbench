#!/usr/bin/env python3
"""Prepare exact whole build/project units from a frozen corpus and qualify them.

A scoped result is internal evidence, never a full-corpus or sweep result.
No benchmark binaries are executed. Decompiler outputs must already exist.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import gzip
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
from urllib.parse import quote

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import corpora, performance_qualify as q, sweep_plan


def load_parent(corpus, directory):
    meta = corpora.load(corpus, directory)
    path = corpora.directory(corpus, directory) / "manifest.jsonl.gz"
    entries = {}
    with gzip.open(path, "rt") as f:
        for line in f:
            e = q.strict_json(line)
            p = Path(e["path"])
            q.require(p.parts and not p.is_absolute() and p.as_posix() == e["path"]
                      and ".." not in p.parts and p.parts[0] != "results"
                      and e["path"] not in entries, f"bad parent manifest path: {p}")
            q.require(type(e["size"]) is int and e["size"] >= 0
                      and re.fullmatch(r"[0-9a-f]{64}", e["sha256"]), f"bad manifest entry: {p}")
            entries[e["path"]] = e
    truth = {p.removeprefix("truth/").removesuffix("/targets.json"): p
             for p in entries if p.startswith("truth/") and p.endswith("/targets.json")}
    q.require(len(truth) == meta["truth_files"], "parent truth-file denominator mismatch")
    return meta, entries, truth


def choose_units(truth, units, full):
    q.require(full != bool(units), "choose --all or at least one --unit")
    chosen = sorted(truth if full else units)
    q.require(chosen and len(set(chosen)) == len(chosen) and set(chosen) <= set(truth),
              "unknown or duplicate build/project unit")
    return chosen


def select_units(meta, truth, units, full, projects, arches):
    """Resolve whole frozen project/architecture groups; no tool-output sampling."""
    if not projects and not arches:
        return choose_units(truth, units, full)
    q.require(not full and not units, "project/arch selectors cannot mix with --all or --unit")
    q.require(len(set(projects)) == len(projects) and len(set(arches)) == len(arches),
              "duplicate project or architecture selector")
    known_projects = {u.split("/", 1)[1] for u in truth}
    q.require(set(projects) <= known_projects and set(arches) <= set(meta["arches"]),
              "unknown project or architecture selector")
    chosen = sorted(u for u in truth
                    if (not projects or u.split("/", 1)[1] in projects)
                    and (not arches or sweep_plan.arch_of(u.split("/", 1)[0]) in arches))
    q.require(chosen, "selectors match no frozen units")
    # Refuse silently empty combinations (e.g. a project absent on one arch).
    if projects and arches:
        q.require({(u.split("/", 1)[1], sweep_plan.arch_of(u.split("/", 1)[0])) for u in chosen}
                  == {(p, a) for p in projects for a in arches}, "selector combination missing")
    return chosen


def checked_files(data, paths, entries, source, url, workers):
    """Every distinct path is already budgeted; workers never expand scope."""
    with ThreadPoolExecutor(max_workers=workers) as pool:
        list(pool.map(lambda p: checked_file(data, p, entries, source, url), sorted(paths)))


def expected_paths(data, meta, entries, truth, units, full):
    """Exact parent files referenced by the complete chosen truth units."""
    paths = set(entries) if full else {truth[u] for u in units}
    projects = set()
    for u in units:
        pb = q.strict_json((data / truth[u]).read_text())
        build = f"{pb['compiler']}-{pb['config']}"
        if pb["arch"] != "x86_64":
            build = f"{pb['arch']}-{build}"
        q.require(u == f"{build}/{pb['project']}" and pb.get("language", "c") == meta["language"],
                  f"wrong unit identity: {u}")
        for name, b in pb["binaries"].items():
            for folder, key in (("binaries", "sha256"), ("stripped", "stripped_sha256")):
                p = f"{folder}/{u}/{name}"
                q.require(p in entries and entries[p]["sha256"] == b[key],
                          f"binary digest/path not pinned: {p}")
                paths.add(p)
            for f in b["functions"]:
                p = f["source_path"]
                # tu_sha256 records the original compiler TU, while the
                # manifest hashes the materialized/prepared source bytes.
                q.require(p in entries and entries[p]["kind"] == "source"
                          and p.startswith(f"sources/{pb['arch']}/{pb['project']}/"),
                          f"source path not pinned: {p}")
                paths.add(p)
        projects.add(pb["project"])
    if not full:
        paths.update(p for p in entries if p.startswith("projects/")
                     and p.split("/", 2)[1] in projects)
    return paths


def checked_file(data, path, entries, source=None, url=None):
    p, e = data / path, entries[path]
    if not p.exists():
        p.parent.mkdir(parents=True, exist_ok=True)
        if source is not None:
            shutil.copyfile(source / path, p)
        else:
            subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location",
                            "--retry", "3", "--max-time", "180",
                            "--max-filesize", str(max(1, e["size"])), "--output", str(p),
                            url + "/" + quote(path, safe="/")], check=True)
    q.require(p.is_file() and not p.is_symlink() and p.stat().st_size == e["size"]
              and q.sha(p) == e["sha256"], f"parent hash/size mismatch: {path}")


def stage(args):
    meta, entries, truth = load_parent(args.corpus, args.corpora)
    units = select_units(meta, truth, args.unit, args.all, getattr(args, "project", []), getattr(args, "arch", []))
    workers = getattr(args, "fetch_workers", 1)
    q.require(1 <= workers <= 8, "fetch-workers must be between 1 and 8")
    q.require(args.max_bytes > 0 and not args.out.exists(), "new output and positive byte cap required")
    q.require(bool(args.source_dir) != args.fetch, "choose --source-dir or --fetch")
    if args.source_dir:
        q.require(args.source_dir.is_dir(), "source-dir must exist")
    url = None
    if args.fetch:
        q.require(re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", meta["dataset"])
                  and re.fullmatch(r"[0-9a-f]{40}", meta["revision"])
                  and re.fullmatch(r"[A-Za-z0-9_.-]+", meta["subtree"]), "invalid frozen dataset pin")
        url = f"https://huggingface.co/datasets/{meta['dataset']}/resolve/{meta['revision']}/{meta['subtree']}"
    if args.all:
        q.require(sum(e["size"] for e in entries.values()) <= args.max_bytes,
                  "full corpus exceeds explicit byte cap")
    data = args.out / "data"
    data.mkdir(parents=True)
    first = {truth[u] for u in units}
    q.require(sum(entries[p]["size"] for p in first) <= args.max_bytes, "truth files exceed byte cap")
    checked_files(data, first, entries, args.source_dir, url, workers)
    paths = expected_paths(data, meta, entries, truth, units, args.all)
    total = sum(entries[p]["size"] for p in paths)
    q.require(total <= args.max_bytes, f"scope needs {total} bytes; exceeds explicit byte cap")
    checked_files(data, paths - first, entries, args.source_dir, url, workers)
    manifest = args.out / "manifest.jsonl.gz"
    # Keep the original manifest bytes for the full corpus. A subset manifest
    # contains only unchanged parent entries and is never a new official pin.
    if args.all:
        shutil.copyfile(corpora.directory(args.corpus, args.corpora) / manifest.name, manifest)
    else:
        with gzip.open(manifest, "wt") as f:
            for p in sorted(paths):
                f.write(json.dumps(entries[p], sort_keys=True, separators=(",", ":")) + "\n")
    scope = dict(corpus=args.corpus, revision=meta["revision"], language=meta["language"],
                 parent_manifest_sha256=meta["manifest_sha256"], units=units, full_corpus=args.all,
                 manifest_sha256=q.sha(manifest, compressed=True), targets=len(q.targets(data, meta["language"])),
                 files=len(paths), bytes=total, internal=True, publishable=False)
    q.require(scope["targets"] <= meta["targets"] and
              (not args.all or scope["targets"] == meta["targets"]), "target denominator mismatch")
    (args.out / "scope.json").write_text(json.dumps(scope, indent=2) + "\n")
    return scope


def verify_scope(directory, corpus, corpora_dir):
    meta, entries, truth = load_parent(corpus, corpora_dir)
    scope = q.strict_json((directory / "scope.json").read_text())
    q.require(scope["corpus"] == corpus and scope["revision"] == meta["revision"]
              and scope["language"] == meta["language"]
              and scope["parent_manifest_sha256"] == meta["manifest_sha256"]
              and scope["internal"] is True and scope["publishable"] is False,
              "scope does not match registered parent")
    q.require(type(scope["full_corpus"]) is bool, "invalid scope mode")
    units = choose_units(truth, [] if scope["full_corpus"] else scope["units"], scope["full_corpus"])
    q.require(units == scope["units"], "scope unit list changed")
    manifest, data = directory / "manifest.jsonl.gz", directory / "data"
    # Validate files against the derived manifest *and* independently replay
    # the selection against the reviewed parent; a self-consistent forgery fails.
    q.snapshot(data)
    q.verify_manifest(data, manifest, scope["manifest_sha256"])
    paths = expected_paths(data, meta, entries, truth, units, scope["full_corpus"])
    with gzip.open(manifest, "rt") as f:
        actual = {x["path"]: x for x in map(q.strict_json, f)}
    q.require(actual == {p: entries[p] for p in paths}, "derived manifest differs from parent")
    q.require(scope["targets"] == len(q.targets(data, meta["language"]))
              and scope["files"] == len(paths) and scope["bytes"] == sum(entries[p]["size"] for p in paths)
              and scope["targets"] <= meta["targets"]
              and (not scope["full_corpus"] or scope["targets"] == meta["targets"]),
              "scope counts changed")
    return scope


def run(args):
    q.require(not args.out.exists(), "use a new qualification output directory")
    scope = verify_scope(args.staged, args.corpus, args.corpora)
    args.root = args.staged / "data"
    args.manifest = args.staged / "manifest.jsonl.gz"
    args.manifest_digest = scope["manifest_sha256"]
    args.language = scope["language"]
    args.revision = scope["revision"]
    args.diagnostic = False
    try:
        return q.qualify(args)
    finally:
        path = args.out / "qualification.json"
        if path.is_file():
            report = q.strict_json(path.read_text())
            report["scope"] = "production_full_corpus_single_tool" if scope["full_corpus"] else "production_subset"
            report["production_scope"] = scope
            path.write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("stage")
    p.add_argument("--unit", action="append", default=[])
    p.add_argument("--all", action="store_true")
    p.add_argument("--project", action="append", default=[], help="all pinned builds of this project")
    p.add_argument("--arch", action="append", default=[], help="restrict groups to this architecture")
    p.add_argument("--fetch-workers", type=int, default=1, help="bounded parallel file verification/fetch (1–8)")
    p.add_argument("--source-dir", type=Path)
    p.add_argument("--fetch", action="store_true")
    p.add_argument("--max-bytes", type=int, required=True)
    p = sub.add_parser("run")
    p.add_argument("--staged", type=Path, required=True)
    for name in ("baseline", "candidate"):
        p.add_argument("--" + name, type=Path, required=True)
    for name in ("base-commit", "head-commit", "tool"):
        p.add_argument("--" + name, required=True)
    p.add_argument("--truth", type=Path)
    p.add_argument("--truth-digest")
    p.add_argument("--truth-cache", action="store_true")
    p.add_argument("--jobs", nargs="+", type=int, default=[1, 4])
    p.add_argument("--budget", type=int, default=200_000)
    p.add_argument("--repeats", type=int, default=3)
    p.add_argument("--timeout-seconds", type=int, default=3600)
    for p in sub.choices.values():
        p.add_argument("--corpus", required=True)
        p.add_argument("--corpora", type=Path, default=corpora.CORPORA)
        p.add_argument("--out", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        result = stage(args) if args.command == "stage" else run(args)
        print(json.dumps(result if args.command == "stage" else result["summaries"], indent=2))
        return 0
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError) as e:
        print(f"production qualification failed: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
