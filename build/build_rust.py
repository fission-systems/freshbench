#!/usr/bin/env python3
"""Build every binary target of one Rust project at one configuration, inside the image.

usage: build_rust <src_dir> <config> <out_dir>
config: O0 | O2 | Os      rustc opt-level 0 | 2 | s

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
import json, os, shutil, struct, subprocess, sys, time

src, cfg, out = sys.argv[1:4]
OPT = {"O0": "0", "O2": "2", "Os": "s"}[cfg]
TRIPLE = "x86_64-unknown-linux-gnu"
work = f"/tmp/fbwork/rustc-{cfg}"
shutil.rmtree(work, ignore_errors=True)
shutil.copytree(src, work, symlinks=True)
os.makedirs(out, exist_ok=True)
bindir = os.path.join(out, "bin"); os.makedirs(bindir, exist_ok=True)
RUSTFLAGS = "-C linker=/usr/local/bin/gcc -C link-arg=-Wl,--emit-relocs"
prof = {"OPT_LEVEL": OPT, "CODEGEN_UNITS": "1", "LTO": "off", "DEBUG": "2", "STRIP": "none",
        "INCREMENTAL": "false", "PANIC": "unwind", "DEBUG_ASSERTIONS": "false",
        "OVERFLOW_CHECKS": "false"}
env = dict(os.environ, RUSTFLAGS=RUSTFLAGS, CARGO_TARGET_DIR="/tmp/fbwork/rust-target-" + cfg,
           CARGO_NET_OFFLINE="true", CARGO_BUILD_JOBS="4", CARGO_INCREMENTAL="0", LC_ALL="C",
           CARGO_HOME="/tmp/fbwork/cargo-home", RUSTUP_TOOLCHAIN="")
for k in ("CARGO_ENCODED_RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTDOCFLAGS"):
    env.pop(k, None)
for k, v in prof.items():
    env[f"CARGO_PROFILE_RELEASE_{k}"] = v
shutil.rmtree(env["CARGO_TARGET_DIR"], ignore_errors=True)
steps, ok = [], True


def run(cmd, timeout=3000):
    global ok
    t = time.time()
    try:
        p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, text=True, timeout=timeout)
        rc, o, e = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        rc, o, e = -999, "", "timeout"
    steps.append({"cmd": " ".join(cmd), "rc": rc, "secs": round(time.time() - t, 1),
                  "tail": o[-3000:] + "\n--stderr--\n" + e[-6000:]})
    if rc != 0:
        ok = False
    return rc, o


rc, _ = run(["cargo", "build", "--release", "--bins", "--workspace", "--offline", "--locked",
             "--target", TRIPLE])
bins = []
rel = os.path.join(env["CARGO_TARGET_DIR"], TRIPLE, "release")
if rc == 0:
    for fn in sorted(os.listdir(rel)):
        p = os.path.join(rel, fn)
        if os.path.isfile(p) and not os.path.islink(p) and not fn.endswith((".d", ".so", ".rlib")):
            with open(p, "rb") as f:
                h = f.read(20)
            if h[:4] == b"\x7fELF" and struct.unpack("<H", h[18:20])[0] == 0x3E and \
                    struct.unpack("<H", h[16:18])[0] in (2, 3):
                shutil.copy2(p, os.path.join(bindir, fn))
                bins.append({"rel": fn, "file": fn, "size": os.path.getsize(p)})
ver = lambda c: subprocess.run(c, capture_output=True, text=True).stdout.strip()
json.dump({"language": "rust", "compiler": "rustc", "config": cfg,
           "flags": f"opt-level={OPT} " + " ".join(f"{k.lower().replace('_','-')}={v}"
                                                   for k, v in prof.items() if k != "OPT_LEVEL"),
           "rustflags": RUSTFLAGS, "rustc_version": ver(["rustc", "--version", "--verbose"]),
           "cargo_version": ver(["cargo", "--version"]), "target": TRIPLE,
           "fixed_args": "cargo build --release --bins --workspace --offline --locked --target " + TRIPLE,
           "arch": "x86_64", "success": ok and bool(bins), "steps": steps, "binaries": bins,
           "work_dir": work},
          open(os.path.join(out, "build.json"), "w"), indent=1)
print(json.dumps({"config": f"rustc-{cfg}", "ok": ok, "bins": len(bins)}))
