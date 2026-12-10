#!/usr/bin/env python3
"""Internal, static-only A/B scorer qualification on identical prepared inputs.

Never runs a corpus binary, a decompiler, a sweep or the publication gate.
See docs/performance-qualification.md for the evidence and scope contract.
"""
import argparse
import gzip
import hashlib
import itertools
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import time

KEY = ("project", "arch", "compiler", "config", "binary", "function")
LANGUAGES = ("c", "cpp", "go", "rust")
CACHE = re.compile(r"^score cache: (\d+) hits, (\d+) scored;", re.MULTILINE)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path, *, compressed=False):
    h = hashlib.sha256()
    with (gzip.open if compressed else open)(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def snapshot(root):
    """Hash paths and bytes, not mtimes; never follow links outside the tree."""
    entries = []
    for p in sorted(root.rglob("*")):
        require(not p.is_symlink(), f"materialize symlink before qualification: {p}")
        if p.is_file():
            entries.append([p.relative_to(root).as_posix(), sha(p)])
        else:
            require(p.is_dir(), f"unsupported input file: {p}")
    require(entries, f"no input files in {root}")
    return hashlib.sha256(json.dumps(entries, separators=(",", ":")).encode()).hexdigest()


def verify_manifest(root, manifest, digest):
    """Verify all pinned corpus files; results/ is separately snapshot-hashed."""
    require(sha(manifest, compressed=True) == digest, "manifest pin mismatch")
    listed = set()
    with gzip.open(manifest, "rt") as f:
        for line in f:
            entry = strict_json(line)
            rel = entry["path"]
            p = Path(rel)
            require(not p.is_absolute() and p.as_posix() == rel and ".." not in p.parts
                    and p.parts and p.parts[0] != "results" and rel not in listed,
                    f"invalid/duplicate manifest path: {rel}")
            listed.add(rel)
            full = root / p
            require(full.is_file() and full.stat().st_size == entry["size"]
                    and sha(full) == entry["sha256"], f"manifest content mismatch: {rel}")
    require(listed, "empty manifest")
    for p in root.rglob("*"):
        if p.is_file():
            rel = p.relative_to(root).as_posix()
            require(rel in listed or rel in ("README.md", ".gitattributes")
                    or rel.startswith("results/"), f"unlisted corpus file: {rel}")


def targets(root, language):
    """Derive the denominator from truth, independently of tool output."""
    assembled = (root / "truth").is_dir()
    paths = (root / "truth").glob("*/*/targets.json") if assembled else root.glob("*/manifest.json")
    keys = set()
    for path in sorted(paths):
        pb = json.loads(path.read_text())
        require(pb.get("language", "c") == language, f"wrong language: {path}")
        build = f"{pb['compiler']}-{pb['config']}"
        if pb["arch"] != "x86_64":
            build = f"{pb['arch']}-{build}"
        if assembled:
            require((path.parent.parent.name, path.parent.name) == (build, pb["project"]),
                    f"truth path mismatch: {path}")
        for binary, b in pb["binaries"].items():
            for fn in b["functions"]:
                k = tuple(pb[name] for name in KEY[:4]) + (binary, fn["name"])
                require(k not in keys, f"duplicate truth target: {k}")
                keys.add(k)
    require(keys, "empty truth population")
    return keys


def unique_object(pairs):
    out = {}
    for k, v in pairs:
        require(k not in out, f"duplicate JSON key: {k}")
        out[k] = v
    return out


def strict_json(line):
    def invalid(value):
        raise ValueError(f"non-finite JSON number: {value}")
    return json.loads(line, object_pairs_hook=unique_object, parse_constant=invalid)


def rows(path, expected, language, tool, budget):
    """Validate complete population and retain every score field except scorer ID."""
    seen = set()
    scorer = None
    h = hashlib.sha256()
    scored = 0
    with path.open() as f:
        for line in f:
            row = strict_json(line)
            k = tuple(row[name] for name in KEY)
            require(k in expected and k not in seen, f"{path}: unknown/duplicate row {k}")
            seen.add(k)
            require(row.get("tool") == tool and row.get("language", "c") == language,
                    f"{path}: wrong tool/language on {k}")
            current = row.pop("scorer")
            require(isinstance(current, str) and current.endswith(f" ged-budget={budget}"),
                    f"{path}: wrong scorer budget on {k}")
            scorer = scorer or current
            require(current == scorer, f"{path}: mixed scorer ids")
            require(row.get("row_schema") == 2 and isinstance(row.get("status"), dict)
                    and row.get("outcome") in ("scored", "unscored", "abstain", "no_output"),
                    f"{path}: invalid native row schema/status on {k}")
            scored += row["outcome"] == "scored"
            # Order of rows and all nested arrays retained; only JSON object
            # key order and the explicitly accounted-for scorer field differ.
            h.update(json.dumps(row, sort_keys=True, separators=(",", ":"), allow_nan=False).encode() + b"\n")
    require(seen == expected, f"{path}: missing {len(expected - seen)} truth rows")
    require(scored > 0, f"{path}: no scored rows; not a throughput workload")
    return {"rows": len(seen), "scored_rows": scored, "scorer": scorer,
            "row_sha256": sha(path), "semantic_sha256": h.hexdigest()}


def profile(path, commit, revision, budget, jobs):
    with path.open() as f:
        records = [strict_json(line) for line in f]
    require(records and records[0].get("kind") == "meta", f"missing profile metadata: {path}")
    require(sum(r.get("kind") == "meta" for r in records) == 1, f"not a single profile: {path}")
    meta = records[0]
    for key in ("rustc", "cpu_model", "os", "arch", "os_version", "cargo_lock_sha256"):
        require(isinstance(meta.get(key), str) and meta[key], f"{path}: missing {key}")
    for key, value in {"command": "rescore", "commit": commit, "corpus_revision": revision,
                       "ged_budget": budget, "jobs": jobs, "build_profile": "release"}.items():
        require(meta.get(key) == value, f"{path}: profile {key} mismatch ({meta.get(key)!r})")
    for key in ("total_wall_ns", "cpu_s", "peak_rss_kib"):
        v = meta.get(key)
        require(type(v) in (int, float) and math.isfinite(v) and v > 0, f"{path}: invalid {key}")
    return meta


def execute(cmd, timeout, *, env=None, log=None):
    result = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=timeout, check=False)
    if log is not None:
        log.write_text(result.stdout + "\n--- stderr ---\n" + result.stderr)
    require(result.returncode == 0, f"command failed ({result.returncode}): {cmd[0]} {cmd[1]}; see {log}")
    return result


def fresh_run(args, variant, binary, commit, root, out, expected, jobs, repeat, mode, cache):
    directory = out / f"r{repeat}-j{jobs}-{variant}-{mode}"
    directory.mkdir()
    row_path, profile_path = directory / "rows.jsonl", directory / "profile.jsonl"
    cmd = [str(binary), "rescore", str(root), "--tool", args.tool, "--out", str(row_path),
           "--budget", str(args.budget)]
    if cache is not None:
        cmd += ["--cache", str(cache)]
    if mode in ("truth", "truth_cold", "truth_warm"):
        cmd += ["--truth", str(args.truth), "--truth-digest", args.truth_digest]
    env = dict(os.environ, FRESHBENCH_PROFILE="1", FRESHBENCH_PROFILE_OUT=str(profile_path),
               FRESHBENCH_COMMIT=commit, FRESHBENCH_CORPUS_REVISION=args.revision,
               RAYON_NUM_THREADS=str(jobs))
    started = time.perf_counter()
    result = execute(cmd, args.timeout_seconds, env=env, log=directory / "command.log")
    external_wall_s = time.perf_counter() - started
    rec = rows(row_path, expected, args.language, args.tool, args.budget)
    meta = profile(profile_path, commit, args.revision, args.budget, jobs)
    core = meta.get("scorer")
    require(isinstance(core, str) and core, f"{directory}: missing profile scorer")
    row_id = rec["scorer"].removesuffix(f" ged-budget={args.budget}")
    require(row_id == core if args.language == "c" else row_id.startswith(f"{core}.{args.language}+"),
            f"{directory}: profile and row scorer identities differ")
    matches = CACHE.findall(result.stderr)
    require(len(matches) == 1, f"{directory}: missing/ambiguous cache counters")
    hits, misses = map(int, matches[0])
    require(hits + misses > 0, f"{directory}: no score-cache lookups")
    if mode in ("warm", "truth_warm"):
        require(misses == 0 and hits > 0, f"{directory}: persisted cache did not fully hit")
    cache_bytes = None
    if cache:
        cache_bytes = sum(p.stat().st_size for p in (cache, Path(str(cache) + ".ged.jsonl")) if p.exists())
    return dict(rec, variant=variant, mode=mode, jobs=jobs, repeat=repeat, profile=meta,
                hits=hits, misses=misses, hit_rate=hits / (hits + misses), cache_bytes=cache_bytes,
                wall_s=meta["total_wall_ns"] / 1e9, external_wall_s=external_wall_s,
                cpu_s=meta["cpu_s"], peak_rss_kib=meta["peak_rss_kib"],
                rows_per_s=rec["rows"] / (meta["total_wall_ns"] / 1e9))


def summaries(runs):
    groups = {}
    for r in runs:
        groups.setdefault((r["variant"], r["mode"], r["jobs"]), []).append(r)
    result = []
    for (variant, mode, jobs), group in sorted(groups.items()):
        m = {k: statistics.median(r[k] for r in group)
             for k in ("wall_s", "external_wall_s", "cpu_s", "peak_rss_kib", "rows_per_s", "hit_rate")}
        result.append(dict(m, variant=variant, mode=mode, jobs=jobs, repeats=len(group)))
    by = {(r["variant"], r["mode"], r["jobs"]): r for r in result}
    for r in result:
        if r["variant"] == "head":
            base_mode = {"truth": "uncached", "truth_cold": "cold", "truth_warm": "warm"}.get(
                r["mode"], r["mode"])
            base = by["base", base_mode, r["jobs"]]
            r["wall_speedup"] = base["wall_s"] / r["wall_s"]
            r["cpu_speedup"] = base["cpu_s"] / r["cpu_s"]
            r["rss_ratio"] = r["peak_rss_kib"] / base["peak_rss_kib"]
    return result


def qualify(args):
    root, out = args.root.resolve(), args.out.resolve()
    require(root.is_dir(), "prepared root does not exist")
    require(root != out and root not in out.parents and out not in root.parents,
            "use a new output directory outside the input tree")
    require(not out.exists(), "output directory must not exist (no cache reuse across experiments)")
    require(args.repeats > 0 and len(set(args.jobs)) == len(args.jobs) and min(args.jobs) > 0,
            "positive repeats and distinct positive job counts required")
    require(args.budget > 0 and args.timeout_seconds > 0, "positive budget and timeout required")
    for digest in (args.manifest_digest, args.truth_digest):
        require(digest is None or re.fullmatch(r"[0-9a-f]{64}", digest), "SHA-256 digest required")
    require(bool(args.manifest) == bool(args.manifest_digest), "manifest and external digest go together")
    require(args.diagnostic != bool(args.manifest), "choose pinned manifest or --diagnostic")
    require(bool(args.truth) == bool(args.truth_digest), "truth and external digest go together")
    require(not getattr(args, "truth_cache", False) or args.truth,
            "--truth-cache requires a verified truth pack")
    require(all(not os.environ.get(k) for k in ("FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN")),
            "disable telemetry before qualification")
    require(re.fullmatch(r"[A-Za-z0-9_.-]+", args.tool) and args.tool not in (".", ".."), "invalid tool")
    binaries = {"base": (args.baseline.resolve(), args.base_commit),
                "head": (args.candidate.resolve(), args.head_commit)}
    for binary, commit in binaries.values():
        require(binary.is_file() and os.access(binary, os.X_OK), f"missing scorer executable: {binary}")
        require(re.fullmatch(r"[0-9a-f]{40}", commit), "full commit SHA required")
        require(root not in binary.parents, "scorer executable must be outside corpus")
    require(args.base_commit != args.head_commit, "base and head commits must differ")
    before = snapshot(root)
    expected = targets(root, args.language)
    out.mkdir(parents=True)
    report = {"schema": 1, "internal": True, "publishable": False, "status": "failed",
              "scope": "diagnostic" if args.diagnostic else "manifest_verified",
              "language": args.language, "revision": args.revision, "tool": args.tool,
              "budget": args.budget, "jobs": args.jobs, "expected_rows": len(expected),
              "input_sha256": before, "manifest_sha256": args.manifest_digest,
              "truth_digest": args.truth_digest,
              "executables": {k: {"commit": c, "sha256": sha(b)} for k, (b, c) in binaries.items()},
              "runs": []}
    truth_snapshot = None
    try:
        if args.manifest:
            verify_manifest(root, args.manifest, args.manifest_digest)
        if args.truth:
            args.truth = args.truth.resolve()
            require(root not in args.truth.parents and args.truth != root, "truth pack must be outside input root")
            require(out != args.truth and out not in args.truth.parents and args.truth not in out.parents,
                    "keep truth pack separate from output")
            truth_snapshot = snapshot(args.truth)
            cmd = [str(binaries["head"][0]), "truth", "verify", str(args.truth), "--digest", args.truth_digest]
            if args.manifest:
                cmd += ["--manifest", str(args.manifest.resolve())]
            execute(cmd, args.timeout_seconds, log=out / "truth-verify.log")
        ref = {}
        common = None
        for repeat, jobs in itertools.product(range(1, args.repeats + 1), args.jobs):
            variants = list(binaries)
            if repeat % 2 == 0:
                variants.reverse()
            for variant in variants:
                binary, commit = binaries[variant]
                cache = out / f"r{repeat}-j{jobs}-{variant}-cache.jsonl"
                modes = [("uncached", None), ("cold", cache), ("warm", cache)]
                if args.truth and variant == "head":
                    modes.append(("truth", None))
                    if getattr(args, "truth_cache", False):
                        # Reuse the ordinary warm row cache: the verified Pack
                        # must yield the very same cache keys. The independent
                        # cold Pack cache starts empty on each repeat.
                        modes.extend([("truth_cold", out / f"r{repeat}-j{jobs}-head-truth-cache.jsonl"),
                                      ("truth_warm", cache)])
                for mode, path in modes:
                    r = fresh_run(args, variant, binary, commit, root, out, expected, jobs, repeat, mode, path)
                    report["runs"].append(r)
                    if common is None:
                        common = r
                    # All fields, except explicitly versioned scorer ID, must
                    # match across builds; within a build require literal bytes.
                    require(r["semantic_sha256"] == common["semantic_sha256"],
                            f"score/coverage mismatch: {variant} {mode} r{repeat} j{jobs}")
                    same = ref.setdefault(variant, r)
                    require(r["row_sha256"] == same["row_sha256"], f"non-deterministic row bytes: {variant} {mode}")
                    for key in ("rustc", "cpu_model", "cores", "memory_bytes", "os", "arch", "os_version"):
                        require(r["profile"].get(key) == common["profile"].get(key), f"environment changed: {key}")
        require(snapshot(root) == before, "input tree changed during qualification")
        if args.truth:
            require(snapshot(args.truth) == truth_snapshot, "truth pack changed during qualification")
        if args.manifest:
            require(sha(args.manifest, compressed=True) == args.manifest_digest,
                    "manifest changed during qualification")
        require(all(sha(b) == report["executables"][k]["sha256"] for k, (b, _) in binaries.items()),
                "scorer executable changed during qualification")
        report["summaries"] = summaries(report["runs"])
        report["status"] = "passed"
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as e:
        report["error"] = str(e)
        raise
    finally:
        (out / "qualification.json").write_text(json.dumps(report, indent=2, allow_nan=False) + "\n")
    return report


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("root", "out", "baseline", "candidate"):
        p.add_argument("--" + name, type=Path, required=True)
    for name in ("base-commit", "head-commit", "revision", "tool"):
        p.add_argument("--" + name, required=True)
    p.add_argument("--language", choices=LANGUAGES, required=True)
    p.add_argument("--manifest", type=Path)
    p.add_argument("--manifest-digest")
    p.add_argument("--diagnostic", action="store_true")
    p.add_argument("--truth", type=Path)
    p.add_argument("--truth-digest")
    p.add_argument("--truth-cache", action="store_true", help="measure verified Truth Pack with cold/warm row caches")
    p.add_argument("--jobs", type=int, nargs="+", default=[1, 4])
    p.add_argument("--budget", type=int, default=200_000)
    p.add_argument("--repeats", type=int, default=3)
    p.add_argument("--timeout-seconds", type=int, default=3600)
    args = p.parse_args(argv)
    try:
        report = qualify(args)
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as e:
        print(f"qualification failed: {e}", file=sys.stderr)
        return 1
    print(json.dumps({"status": report["status"], "summaries": report["summaries"]}, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
