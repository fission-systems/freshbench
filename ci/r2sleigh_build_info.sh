#!/usr/bin/env bash
# ci/r2sleigh_build_info.sh SRC_DIR OUT_FILE BUILD_COMMAND : what r2s was built
# from, for its reuse key. ci/r2sleigh_build.sh runs it after the build, with
# the very command it ran.
#
# The key used to hold the SHA-256 of the built `r2s`. That build is not
# bit-reproducible: ten different binaries from one commit in one sweep
# (6c8f06a2f), so no r2sleigh output was ever reused (about 20 job-hours per
# sweep). Its outputs do not depend on those bits: three builds (sweeps
# c3a671250, a3615ac00, 6c8f06a2f) printed identical text and evidence for all
# 3,086 functions of syoyo__tinydng on x86_64. The key now names the build's
# inputs instead: the pinned source commit, Cargo.lock, the build command, and
# the Rust and C++ toolchains the build used.
set -euo pipefail
src="$1"; out="$2"; build="${3:?the build command that was run}"
source "$(dirname "$0")/pins.env"
{
  echo "r2sleigh source $R2SLEIGH_REPO@$R2SLEIGH_SHA"
  echo "build $build"
  echo "lock sha256:$(sha256sum "$src/Cargo.lock" | cut -d' ' -f1)"
  (cd "$src" && echo "rustc $(rustc -V)" && echo "cargo $(cargo -V)")
  echo "c++ $(c++ --version | head -1)"
} > "$out"
