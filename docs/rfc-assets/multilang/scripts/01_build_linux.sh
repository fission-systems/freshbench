#!/bin/sh
# Runs INSIDE a debian:trixie-slim container (aarch64 Linux on Apple silicon):
#   docker run --rm -v $WORK:/work -v $SCRIPTS:/scripts:ro debian:trixie-slim sh /scripts/01_build_linux.sh
# Builds the C++ (tinyxml2) and Rust (semver) probes as unstripped ELF executables.
# Toolchains are Debian's (g++ 14, rustc 1.85), NOT M1's pinned GCC 16.2.0 / Clang 23.1.6:
# the probes measure language shape, not the pinned toolchain.
set -eu
apt-get update -qq >/dev/null
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
  g++ rustc cargo git ca-certificates binutils >/dev/null 2>&1
g++ --version | head -1; rustc --version; cargo --version
cd /work
# ---- C++: leethomason/tinyxml2 (zlib) ----
[ -d tinyxml2 ] || git clone -q --depth 1 https://github.com/leethomason/tinyxml2 tinyxml2
git -C tinyxml2 rev-parse HEAD > tinyxml2.commit
cat > cpp-driver.cpp <<'CPP'
#include "tinyxml2/tinyxml2.h"
int main(int argc, char** argv) {
  tinyxml2::XMLDocument d;
  d.Parse(argc > 1 ? argv[1] : "<a b='1'><c/></a>");
  tinyxml2::XMLPrinter p; d.Print(&p);
  return d.ErrorID() + (int)p.CStrSize();
}
CPP
for O in O0 O2; do
  g++ -std=gnu++17 -g -fno-builtin -$O -c tinyxml2/tinyxml2.cpp -o tx2-$O.o
  g++ -std=gnu++17 -g -fno-builtin -$O -E tinyxml2/tinyxml2.cpp -o tx2-$O.ii
  g++ -std=gnu++17 -g -fno-builtin -$O -I. cpp-driver.cpp tx2-$O.o -o cpp-$O
  strip -o cpp-$O.stripped cpp-$O
done
# ---- Rust: dtolnay/semver (MIT OR Apache-2.0) + a 10-line driver ----
[ -d semver ] || git clone -q --depth 1 https://github.com/dtolnay/semver semver
git -C semver rev-parse HEAD > semver.commit
mkdir -p rsdriver/src
cat > rsdriver/Cargo.toml <<'T'
[package]
name = "rsdriver"
version = "0.0.0"
edition = "2021"
[dependencies]
semver = { path = "../semver" }
[profile.dev]
debug = 2
[profile.release]
debug = 2
strip = "none"
T
cat > rsdriver/src/main.rs <<'R'
use semver::{Version, VersionReq};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let v = Version::parse(a.get(1).map(|s| s.as_str()).unwrap_or("1.2.3-rc.1+b")).unwrap();
    let r = VersionReq::parse(a.get(2).map(|s| s.as_str()).unwrap_or(">=1.0, <2")).unwrap();
    println!("{} {} {:?}", v, r.matches(&v), v.cmp(&Version::new(1, 0, 0)));
}
R
cd rsdriver
export CARGO_TARGET_DIR=/work/rs-target
cargo build -q 2>&1 | tail -3;  cp rs-target/debug/rsdriver /work/rs-O0 2>/dev/null || cp /work/rs-target/debug/rsdriver /work/rs-O0
cargo build -q --release 2>&1 | tail -3; cp /work/rs-target/release/rsdriver /work/rs-O3
strip -o /work/rs-O0.stripped /work/rs-O0; strip -o /work/rs-O3.stripped /work/rs-O3
# MIR of the library (stable: --emit=mir), debug and release
cd ../semver
cargo rustc -q --lib --target-dir /work/rs-mir-dbg -- --emit=mir 2>&1 | tail -2
cargo rustc -q --lib --release --target-dir /work/rs-mir-rel -- --emit=mir 2>&1 | tail -2
cp $(ls /work/rs-mir-dbg/debug/deps/semver-*.mir | head -1) /work/semver-O0.mir
cp $(ls /work/rs-mir-rel/release/deps/semver-*.mir | head -1) /work/semver-O3.mir
rm -rf /work/rs-target/debug/incremental /work/rs-mir-dbg /work/rs-mir-rel /work/rs-target
ls -la /work | head -40
