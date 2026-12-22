#!/usr/bin/env python3
"""Offline compiler-backed Rust diagnostic preparation; never run a target.

This is not qualification of the published pilot or a decompiler benchmark.
The caller supplies the pinned rustc/cargo on PATH and a built FreshBench CLI.
Use the same work directory for repeated builds to preserve DWARF paths.

Every M2 Rust target is built (x86-64 and AArch64, three configurations each)
unless --targets narrows it. Inside the pinned language image pass the image's
own linkers (`--linker /usr/local/bin/gcc`; the AArch64 default is the image's
cross GCC), so no build is diagnostic.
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
# build_rust.py's triples; the build name is rows::build_name (no prefix for x86-64).
TARGETS = {"x86_64": "x86_64-unknown-linux-gnu", "aarch64": "aarch64-unknown-linux-gnu"}


# build_rust.py's own default per target; any other linker makes a diagnostic build.
DEFAULT_LINKERS = {"x86_64": "/usr/local/bin/gcc",
                   "aarch64": "/opt/gcc-cross/bin/aarch64-linux-gnu-gcc"}


def build_name(arch, cfg):
    return f"rustc-{cfg}" if arch == "x86_64" else f"{arch}-rustc-{cfg}"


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


def smoke(cli, directory, linkers, strip, require_pinned=False):
    start = time.monotonic()
    fixture = directory / "project"
    shutil.copytree(FIXTURE, fixture)
    raw = directory / "raw"
    project = "smoke"
    license_dir = raw / "projects" / project
    license_dir.mkdir(parents=True)
    shutil.copyfile(fixture / "LICENSE", license_dir / "LICENSE")
    # the screen's osi-v1 records of this tree (`license_record`, `dependency_license_record`), which
    # rust-prepare checks against the tree: the fixture's Apache-2.0 text and no vendored crate
    (license_dir / "dependencies.json").write_text(json.dumps(dict(
        commit="0" * 40, lang="rust", repo="fission-systems/freshbench", license_gate="osi-v1",
        license_record=dict(expressions={"LICENSE": ["Apache-2.0"]}, ids=["Apache-2.0"], copyleft=[]),
        dependency_license_record=dict(dependencies={}, copyleft=[], copyleft_dependencies=[]))))
    archive(fixture, raw / "sources/smoke.tar.zst")
    builds = [(arch, cfg) for arch in linkers for cfg in ("O0", "O2", "Os")]
    diagnostic = []
    for arch, cfg in builds:
        env = dict(os.environ, FB_RUST_WORK_ROOT=str(directory / "work"),
                   FB_RUST_TARGET=TARGETS[arch], FB_RUST_DIAGNOSTIC_LINKER=linkers[arch])
        build = build_name(arch, cfg)
        built = directory / "built" / build
        run("python3", ROOT / "build/build_rust.py", fixture, cfg, built, env=env)
        b = json.loads((built / "build.json").read_text())
        assert b["success"], b
        assert (b["arch"], b["target"]) == (arch, TARGETS[arch]), b
        # what build_rust.py itself recorded, not a guess from the command line
        if b["diagnostic_linker"]:
            diagnostic.append(build)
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
            run(strip, "--strip-all", "-R", ".comment", "-R", ".note.gnu.build-id",
                "-o", stripped_dir / p.name, p)
    pin = manifest(raw)
    prepared = directory / "prepared"
    run(cli, "pilot", "rust-prepare", raw, "--pin", pin, "--out", prepared)
    run(cli, "pilot", "rust-verify", raw, "--pin", pin, "--corpus", prepared)
    summary = json.loads((prepared / "qualification.json").read_text())
    # Every build is a unit with rows: no architecture silently drops out.
    expected = {f"{build_name(arch, cfg)}/smoke" for arch, cfg in builds}
    assert set(summary["units"]) == expected, (sorted(summary["units"]), sorted(expected))
    for build, stats in summary["units"].items():
        assert stats.get("rows", 0) > 0, (build, stats)
        assert stats.get("abi_applicable", 0) > 0, (build, stats)
        unit = prepared / "truth" / build / "targets.json"
        functions = [f for b in json.loads(unit.read_text())["binaries"].values() for f in b["functions"]]
        assert not any("generated_fn" in f["name"] or "{closure" in f["name"] for f in functions)
        assert sum(f["qualified_name"].startswith("generic<") for f in functions) <= 1
        if build.startswith(("rustc-O0/", "aarch64-rustc-O0/")):
            assert sum(f["qualified_name"] == "read" for f in functions) == 2, functions
            assert any(f["qualified_name"].startswith("generic<") for f in functions), functions
    # The qualification count (build/m2_qualify_rust.py) runs the selection prepare runs, on the
    # raw build directory and the tree it was built from: it must see the same population.
    for arch, cfg in builds:
        build = build_name(arch, cfg)
        got = json.loads(subprocess.run([str(cli), "pilot", "count-rust", str(directory / "built" / build),
                                         "--tree", str(fixture)], check=True, capture_output=True,
                                        text=True).stdout)
        want = summary["units"][f"{build}/smoke"]
        assert got["build"] == build, got
        assert got["eligible_source_functions"] == want["eligible_source_functions"], (build, got, want)
        assert got["rows"] == want["rows"], (build, got, want)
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
                      "builds": sorted(build_name(a, c) for a, c in builds),
                      "diagnostic_linker_builds": sorted(diagnostic)}, sort_keys=True))
    if require_pinned and diagnostic:
        raise SystemExit(f"builds with a diagnostic (not the pinned) linker: {sorted(diagnostic)}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--freshbench", type=Path, required=True)
    parser.add_argument("--linker", default="/usr/bin/gcc", help="x86-64 linker")
    parser.add_argument("--aarch64-linker", default=DEFAULT_LINKERS["aarch64"])
    parser.add_argument("--targets", default="x86_64,aarch64",
                        help="comma-separated subset of " + ",".join(TARGETS))
    parser.add_argument("--strip", default=shutil.which("llvm-strip") or "strip",
                        help="a strip that reads every target's ELF (default: llvm-strip if found)")
    parser.add_argument("--directory", type=Path, help="new directory to preserve diagnostic artifacts")
    parser.add_argument("--require-pinned-linkers", action="store_true",
                        help="fail when any build records a diagnostic linker (build.json diagnostic_linker)")
    args = parser.parse_args()
    chosen = args.targets.split(",")
    if not chosen or len(set(chosen)) != len(chosen) or not set(chosen) <= set(TARGETS):
        parser.error("--targets must name distinct targets of " + ",".join(TARGETS))
    given = {"x86_64": args.linker, "aarch64": args.aarch64_linker}
    linkers = {a: given[a] for a in TARGETS if a in chosen}
    if args.directory:
        args.directory.mkdir()
        smoke(args.freshbench.resolve(), args.directory.resolve(), linkers, args.strip, args.require_pinned_linkers)
        raise SystemExit(0)
    with tempfile.TemporaryDirectory(prefix="rust-corpus-smoke-") as tmp:
        smoke(args.freshbench.resolve(), Path(tmp), linkers, args.strip, args.require_pinned_linkers)
