#!/usr/bin/env python3
"""Build every binary target of one Rust project at one configuration, inside the image.

usage: build_rust <src_dir> <config> <out_dir>
config: O0 | O2 | Os      rustc opt-level 0 | 2 | s
FB_RUST_TARGET may select aarch64-unknown-linux-gnu instead of the default x86-64.
FB_STEP_TIMEOUT is the seconds after which one command is cut (rc -999; recorded as
step_timeout_s); without it, 3000.

Fixed (docs/rfc-multilang-corpus.md 6.2, D13): `cargo build --release --bins --workspace
--offline --locked --target x86_64-unknown-linux-gnu`, so only the vendored tree in `vendor/`
(see .cargo/config.toml written by the vendoring step) and Cargo.lock are used. The profile is
pinned through CARGO_PROFILE_RELEASE_* environment variables, which override whatever the
project's Cargo.toml says:
  opt-level=<cfg> codegen-units=1 lto=off debug=2 strip=none incremental=false panic=unwind
  debug-assertions=false overflow-checks=false
RUSTFLAGS replaces every project/config rustflags and adds the relocation-truth link flag
(-Wl,--emit-relocs; docs/rfc-re-tool-tracks.md 7.3) and the image's GCC 16.2.0 as the linker.
Because --target is given, RUSTFLAGS does not apply to build scripts and proc-macros. rustc's DWARF
producer carries no opt-level, so the effective flags are recorded here (build.json).
Build scripts and proc-macros run at build time (inside `--network none`); no built target
binary is ever run.
"""
import hashlib, json, os, shutil, struct, subprocess, sys, time, traceback
from pathlib import Path
from rust_mir_capture import pinned, sha


def crashed(kind, value, trace):
    """A defect of this builder is not the project's failed build: its own exit status says so
    (m2_qualify.BUILDER_CRASH, docs/rfc-m2-corpus.md M2-D31)."""
    traceback.print_exception(kind, value, trace)
    sys.stderr.flush()
    os._exit(70)


sys.excepthook = crashed

src, cfg, out = sys.argv[1:4]
STEP_TIMEOUT = int(os.environ.get("FB_STEP_TIMEOUT", "3000"))
if STEP_TIMEOUT < 1:
    sys.exit("FB_STEP_TIMEOUT must be a positive number of seconds")
OPT = {"O0": "0", "O2": "2", "Os": "s"}[cfg]
TRIPLE = os.environ.get("FB_RUST_TARGET", "x86_64-unknown-linux-gnu")
ARCH, MACHINE, DEFAULT_LINKER = {
    "x86_64-unknown-linux-gnu": ("x86_64", 0x3E, "/usr/local/bin/gcc"),
    "aarch64-unknown-linux-gnu": ("aarch64", 0xB7, "/opt/gcc-cross/bin/aarch64-linux-gnu-gcc"),
}[TRIPLE]
work_root = os.environ.get("FB_RUST_WORK_ROOT", "/tmp/fbwork")
work = f"{work_root}/rustc-{cfg}" if ARCH == "x86_64" else f"{work_root}/{ARCH}-rustc-{cfg}"
shutil.rmtree(work, ignore_errors=True)
shutil.copytree(src, work, symlinks=True)
os.makedirs(out, exist_ok=True)
bindir = os.path.join(out, "bin"); os.makedirs(bindir, exist_ok=True)
linker = os.environ.get("FB_RUST_DIAGNOSTIC_LINKER", DEFAULT_LINKER)
if not Path(linker).is_absolute() or any(c.isspace() for c in linker):
    sys.exit("invalid linker path")
RUSTFLAGS = f"-C linker={linker} -C link-arg=-Wl,--emit-relocs"
# C and C++ that a dependency's build script compiles for the target (cc-rs, and whatever configure or
# CMake it runs with that compiler). The native build finds GCC 16.2.0 as `cc`/`c++`, binutils' `ar`
# and the system pkg-config on PATH; a cross target takes the same releases of each. The names carry
# the target triple, so host build scripts and proc-macros keep the native tools.
TARGET_TOOLS = {"aarch64": {"CC": "/opt/gcc-cross/bin/aarch64-linux-gnu-gcc",
                            "CXX": "/opt/gcc-cross/bin/aarch64-linux-gnu-g++",
                            "AR": "/usr/bin/aarch64-linux-gnu-ar",
                            "RANLIB": "/usr/bin/aarch64-linux-gnu-ranlib",
                            "PKG_CONFIG": "/usr/bin/aarch64-linux-gnu-pkg-config"}}
target_tools = {f"{k}_{TRIPLE.replace('-', '_')}": v for k, v in TARGET_TOOLS.get(ARCH, {}).items()}
prof = {"OPT_LEVEL": OPT, "CODEGEN_UNITS": "1", "LTO": "off", "DEBUG": "2", "STRIP": "none",
        "INCREMENTAL": "false", "PANIC": "unwind", "DEBUG_ASSERTIONS": "false",
        "OVERFLOW_CHECKS": "false"}
env = dict(os.environ, RUSTFLAGS=RUSTFLAGS, CARGO_TARGET_DIR=work_root + "/rust-target-" + ARCH + "-" + cfg,
           CARGO_NET_OFFLINE="true", CARGO_BUILD_JOBS="4", CARGO_INCREMENTAL="0", LC_ALL="C",
           CARGO_HOME=work_root + "/cargo-home", RUSTUP_TOOLCHAIN="")
for k in ("CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTDOCFLAGS", "RUSTC_BOOTSTRAP"):
    env.pop(k, None)
for k, v in prof.items():
    env[f"CARGO_PROFILE_RELEASE_{k}"] = v
env.update(target_tools)
shutil.rmtree(env["CARGO_TARGET_DIR"], ignore_errors=True)
mir_dir = os.path.abspath(os.path.join(out, "mir"))
shutil.rmtree(mir_dir, ignore_errors=True)
os.makedirs(mir_dir)
version = subprocess.check_output(["rustc", "-Vv"], cwd=work, env=env, text=True)
if not pinned(version):
    sys.exit("unsupported compiler for MIR capture: " + version)
env.update(RUSTC_WRAPPER=str(Path(__file__).with_name("rust_mir_capture.py").resolve()),
           FB_MIR_ROOT=work, FB_MIR_TARGET=TRIPLE, FB_MIR_DIR=mir_dir)
steps, ok = [], True


def tree_digest(path):
    # A canonical inventory of relative path + file SHA-256. Reject symlinks
    # because the archived vendor tree must be self contained.
    rows = []
    for p in sorted(Path(path).rglob("*")):
        if p.is_symlink():
            raise ValueError("symlink in vendor tree")
        if p.is_file():
            rows.append(f"{p.relative_to(path).as_posix()} {sha(p)}\n")
    return hashlib.sha256("".join(sorted(rows)).encode()).hexdigest()


def run(cmd):
    global ok
    t = time.time()
    try:
        p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, encoding="utf-8", errors="replace",
                           timeout=STEP_TIMEOUT)
        rc, o, e = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        rc, o, e = -999, "", "timeout"
    steps.append({"cmd": " ".join(cmd), "rc": rc, "secs": round(time.time() - t, 1),
                  "tail": o[-3000:] + "\n--stderr--\n" + e[-6000:]})
    if rc != 0:
        ok = False
    return rc, o


# Record the resolved (offline, locked) dependency graph alongside exact rustc
# invocations. Resolver metadata is informative; per-crate cfg/externs are authoritative.
meta_rc, metadata = run(["cargo", "metadata", "--format-version", "1", "--offline", "--locked",
                        "--filter-platform", TRIPLE])
meta_digest = None
if meta_rc == 0:
    meta_path = Path(mir_dir) / "cargo-metadata.json"
    meta_path.write_text(json.dumps(json.loads(metadata), sort_keys=True, indent=2) + "\n")
    meta_digest = sha(meta_path)
rc, _ = run(["cargo", "build", "--release", "--bins", "--workspace", "--offline", "--locked",
             "--target", TRIPLE])
mir_records, mir_bins = [], set()
for record in sorted(Path(mir_dir).glob("*/record.json")):
    item = json.loads(record.read_text())
    mir_records.append({"path": os.path.relpath(record, out), "sha256": sha(record),
                        "mir_sha256": item["mir_sha256"]})
    if "bin" in item["crate_types"] and item["binary_target"]:
        mir_bins.add(item["binary_target"])
if rc == 0 and not mir_records:
    ok = False
bins = []
rel = os.path.join(env["CARGO_TARGET_DIR"], TRIPLE, "release")
if rc == 0:
    for fn in sorted(os.listdir(rel)):
        p = os.path.join(rel, fn)
        if os.path.isfile(p) and not os.path.islink(p) and not fn.endswith((".d", ".so", ".rlib")):
            with open(p, "rb") as f:
                h = f.read(20)
            if h[:4] == b"\x7fELF" and struct.unpack("<H", h[18:20])[0] == MACHINE and \
                    struct.unpack("<H", h[16:18])[0] in (2, 3):
                shutil.copy2(p, os.path.join(bindir, fn))
                bins.append({"rel": fn, "file": fn, "size": os.path.getsize(p), "sha256": sha(p)})
missing_mir_bins = sorted({b["file"] for b in bins} - mir_bins)
if missing_mir_bins:
    ok = False
ver = lambda c: subprocess.run(c, capture_output=True, text=True).stdout.strip()
json.dump({"input_schema": 2, "cargo_lock_sha256": sha(Path(work) / "Cargo.lock"),
           "vendor_sha256": tree_digest(Path(work) / "vendor"),
           "cargo_config_sha256": sha(Path(work) / ".cargo/config.toml"),
           "profile": prof, "linker": linker, "linker_sha256": sha(linker),
           "linker_version": ver([linker, "--version"]), "diagnostic_linker": linker != DEFAULT_LINKER,
           "language": "rust", "compiler": "rustc", "config": cfg,
           "flags": f"opt-level={OPT} " + " ".join(f"{k.lower().replace('_','-')}={v}"
                                                   for k, v in prof.items() if k != "OPT_LEVEL"),
           "rustflags": RUSTFLAGS, "rustc_version": ver(["rustc", "--version", "--verbose"]),
           "cargo_version": ver(["cargo", "--version"]), "target": TRIPLE,
           "fixed_args": "cargo build --release --bins --workspace --offline --locked --target " + TRIPLE,
           "arch": ARCH, "success": ok and bool(bins), "steps": steps, "binaries": bins,
           "work_dir": work, "mir_reference": {"opt_level": "0", "cargo_metadata_sha256": meta_digest,
                                                "status": "complete" if ok and bins else "failed",
                                                "missing_binary_targets": missing_mir_bins,
                                                "records": mir_records},
           **({"target_tools": target_tools} if target_tools else {}),
           **({"step_timeout_s": STEP_TIMEOUT} if "FB_STEP_TIMEOUT" in os.environ else {})},
          open(os.path.join(out, "build.json"), "w"), indent=1)
print(json.dumps({"config": f"rustc-{cfg}" if ARCH == "x86_64" else f"{ARCH}-rustc-{cfg}", "ok": ok, "bins": len(bins)}))
