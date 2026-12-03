#!/usr/bin/env bash
# ci/r2sleigh_build.sh SRC_DIR OUT_DIR : build r2sleigh's `r2s` in SRC_DIR (a
# checkout of the pinned commit), copy it to OUT_DIR and write
# OUT_DIR/build-info.txt (ci/r2sleigh_build_info.sh). The command that is run
# and the command the build-info records are the same array, so a change to
# its features or flags is a change to r2sleigh's reuse key, and cannot be made
# without it.
set -euo pipefail
src="$1"; out="$2"
build=(cargo build --release --locked -p r2s --features sleigh)
(cd "$src" && "${build[@]}")
mkdir -p "$out" && cp "$src/target/release/r2s" "$out/"
"$(dirname "$0")/r2sleigh_build_info.sh" "$src" "$out/build-info.txt" "${build[*]}"
