#!/usr/bin/env python3
"""Offline compiler-backed Rust diagnostic preparation; never run a target.

This is not qualification of the published pilot or a decompiler benchmark.
The caller supplies the pinned rustc/cargo on PATH and a built FreshBench CLI.
Use the same work directory for repeated builds to preserve DWARF paths.
"""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
FIXTURE = ROOT / "crates/freshbench/tests/fixtures/rust/corpus_smoke"


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(*args, **kwargs):
    subprocess.run([str(v) for v in args], check=True, **kwargs)


def manifest(raw):
    rows = []
    for p in sorted(raw.rglob("*")):
        if not p.is_file():
            continue
        rel = p.relative_to(raw).as_posix()
        if rel == "manifest.jsonl.gz":
            continue
        kind = ("source_archive" if rel.startswith("sources/") else
                "license" if rel.endswith("/LICENSE") else "other")
        rows.append(dict(path=rel, size=p.stat().st_size, sha256=sha(p), kind=kind,
                         source_commit="0" * 40, source_repo="https://github.com/fission-systems/freshbench",
                         license="Apache-2.0"))
    data = "".join(json.dumps(r, sort_keys=True) + "\n" for r in rows).encode()
    (raw / "manifest.jsonl.gz").write_bytes(gzip.compress(data, mtime=0))
    return hashlib.sha256(data).hexdigest()


def archive(source, dest):
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryFile() as tar:
        run("tar", "--sort=name", "--mtime=@0", "--owner=0", "--group=0", "--numeric-owner",
            "-C", source, "-cf", "-", ".", stdout=tar)
        tar.seek(0)
        run("zstd", "-q", "-o", dest, stdin=tar)


def smoke(cli, directory, linker):
    start = time.monotonic()
    fixture = directory / "project"
    shutil.copytree(FIXTURE, fixture)
    raw = directory / "raw"
    project = "smoke"
    license_dir = raw / "projects" / project
    license_dir.mkdir(parents=True)
    shutil.copyfile(fixture / "LICENSE", license_dir / "LICENSE")
    (license_dir / "dependencies.json").write_text(json.dumps(dict(
        commit="0" * 40, lang="rust", repo="fission-systems/freshbench",
        dependency_licenses=[], dependency_license_bad=[])))
    archive(fixture, raw / "sources/smoke.tar.zst")
    env = dict(os.environ, FB_RUST_WORK_ROOT=str(directory / "work"),
               FB_RUST_DIAGNOSTIC_LINKER=linker)
    for cfg in ("O0", "O2", "Os"):
        build = "rustc-" + cfg
        built = directory / "built" / build
        run("python3", ROOT / "build/build_rust.py", fixture, cfg, built, env=env)
        b = json.loads((built / "build.json").read_text())
        assert b["success"], b
        # Verify clean rebuild reproduces production binary and every capture
        # (not wall-clock timings embedded in the build record).
        expected = {p.relative_to(built): sha(p) for p in built.rglob("*")
                    if p.is_file() and p.name != "build.json"}
        run("python3", ROOT / "build/build_rust.py", fixture, cfg, built, env=env)
        actual = {p.relative_to(built): sha(p) for p in built.rglob("*")
                  if p.is_file() and p.name != "build.json"}
        assert actual == expected, (build, "rebuild mismatch")
        build_dir = raw / "builds" / build / project
        build_dir.mkdir(parents=True)
        shutil.copyfile(built / "build.json", build_dir / "build.json")
        archive(built / "mir", raw / "mir" / build / "smoke.tar.zst")
        bin_dir = raw / "binaries" / build / project
        stripped_dir = raw / "stripped" / build / project
        shutil.copytree(built / "bin", bin_dir)
        stripped_dir.mkdir(parents=True)
        for p in bin_dir.iterdir():
            run("strip", "--strip-all", "-R", ".comment", "-R", ".note.gnu.build-id",
                "-o", stripped_dir / p.name, p)
    pin = manifest(raw)
    prepared = directory / "prepared"
    run(cli, "pilot", "rust-prepare", raw, "--pin", pin, "--out", prepared)
    run(cli, "pilot", "rust-verify", raw, "--pin", pin, "--corpus", prepared)
    summary = json.loads((prepared / "qualification.json").read_text())
    for build, stats in summary["units"].items():
        assert stats.get("rows", 0) > 0, (build, stats)
        assert stats.get("abi_applicable", 0) > 0, (build, stats)
        unit = prepared / "truth" / build / "targets.json"
        functions = [f for b in json.loads(unit.read_text())["binaries"].values() for f in b["functions"]]
        assert not any("generated_fn" in f["name"] or "{closure" in f["name"] for f in functions)
        assert sum(f["qualified_name"].startswith("generic<") for f in functions) <= 1
        if build.startswith("rustc-O0/"):
            assert sum(f["qualified_name"] == "read" for f in functions) == 2, functions
            assert any(f["qualified_name"].startswith("generic<") for f in functions), functions
    # Ordinary scoring must remain blocked until a qualified full pilot exists.
    gate = subprocess.run([str(cli), "truth", "build", str(prepared), str(directory / "ranked")],
                          capture_output=True, text=True)
    assert gate.returncode != 0 and "no source reference for language rust" in gate.stderr, gate.stderr
    # Verify that a changed prepared artifact cannot pass verification.
    f = prepared / "qualification.json"
    original = f.read_bytes()
    f.write_bytes(original + b" ")
    check = subprocess.run([str(cli), "pilot", "rust-verify", str(raw), "--pin", pin,
                            "--corpus", str(prepared)], capture_output=True, text=True)
    assert check.returncode != 0, "tampered artifact verified"
    f.write_bytes(original)
    print(json.dumps({"status": "diagnostic_prepare_verify_passed", "elapsed_seconds": round(time.monotonic()-start, 2),
                      "summary": summary["units"], "decompile_rescore_report": "not_executed",
                      "aarch64": "not_qualified"}, sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--freshbench", type=Path, required=True)
    parser.add_argument("--linker", default="/usr/bin/gcc")
    parser.add_argument("--directory", type=Path, help="new directory to preserve diagnostic artifacts")
    args = parser.parse_args()
    if args.directory:
        args.directory.mkdir()
        smoke(args.freshbench.resolve(), args.directory.resolve(), args.linker)
        raise SystemExit(0)
    with tempfile.TemporaryDirectory(prefix="rust-corpus-smoke-") as tmp:
        smoke(args.freshbench.resolve(), Path(tmp), args.linker)
