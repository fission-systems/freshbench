#!/usr/bin/env bash
# Build one corpus project for ONE architecture at all 12 (compiler, opt)
# configurations with the cross image, and prepare its rows.
# usage: qualify_arch.sh <owner/repo@sha> <out_dir> <arch>
#   arch: x86_64 | i686 | aarch64 | armv7
# Both O0 builds need >= 300 eligible
# functions, then `freshbench prepare` (Rust, no DecBench; FRESHBENCH_BIN = a
# Linux build of it) selects 300 per build in the same sha256 order,
# which is architecture-independent - the same source functions are chosen on
# every architecture where they are eligible.
set -uo pipefail
# FRESHBENCH_BIN: a Linux build of freshbench, run in the image; on the runner
# itself the same binary records the status file
FRESHBENCH_BIN_HOST="${FRESHBENCH_BIN_HOST:-$FRESHBENCH_BIN}"
here="$(cd "$(dirname "$0")/.." && pwd)"
source "$here/ci/pins.env"
spec="$1"; out="$2"; arch="$3"
repo="${spec%@*}"; pin="${spec#*@}"
[ "$pin" = "$spec" ] && { echo "pinned commit required: owner/repo@sha" >&2; exit 2; }
slug="${repo//\//__}"
img="$BUILD_IMAGE_CROSS"
# builds/ is written by the build containers (untrusted: the project's own build
# system runs there); logs/ is written only by this script and mounted nowhere.
mkdir -p "$out/builds" "$out/prep" "$out/logs"
status() { "$FRESHBENCH_BIN_HOST" status "$out/status.json" "$@"; }
status repo="$repo" arch="$arch" image="$img" stage=clone
src="$RUNNER_TEMP/src/$slug"
git init -q "$src" && git -C "$src" fetch -q --depth 1 "https://github.com/$repo" "$pin" \
  && git -C "$src" checkout -q FETCH_HEAD \
  && git -C "$src" submodule update -q --init --recursive --depth 1 \
  || { status stage=clone result=clone_failed; exit 0; }
sha=$(git -C "$src" rev-parse HEAD)
subs=$(git -C "$src" config --file .gitmodules --get-regexp path 2>/dev/null | awk '{print $2}' | paste -sd, -)
status sha="$sha" submodules="$subs"
# Licence texts: regular files only. `find -type f` neither follows nor matches a
# symbolic link, so a link named LICENSE in the project cannot copy a runner file
# (such as the registry login) into the uploaded artifact.
mkdir -p "$out/license"
find "$src" -mindepth 1 -maxdepth 1 -type f \
  \( -name 'LICENSE*' -o -name 'COPYING*' -o -name 'LICENCE*' -o -name 'NOTICE*' \) \
  -exec cp -- {} "$out/license/" \; 2>/dev/null || true
# One configuration's build. It runs untrusted code, so it gets no network, no
# capabilities, no privilege gain, memory and process limits, and only its own
# output directory (docker creates it, root-owned, on first mount). It cannot
# see or plant files where another configuration or this script writes. Its log
# goes to logs/, which no container mounts: a build that plants a link cannot
# turn a write of this script into a write to a runner file.
build() {  # compiler config
  docker run --rm --network none --cap-drop ALL --security-opt no-new-privileges \
    --pids-limit 4096 --memory 12g --memory-swap 12g \
    -v "$src:/src:ro" -v "$out/builds/$1-$2:/out/$1-$2" "$img" \
    timeout 1800 build_project /src "$1" "$2" "/out/$1-$2" "$arch" > "$out/logs/$1-$2.log" 2>&1
}
# freshbench (Rust) runs inside the image: its llvm-strip is the pinned 23.1.6
fb() {
  docker run --rm --network none -v "$out:/w" -v "$FRESHBENCH_BIN:/usr/local/bin/freshbench:ro" \
    -v "$here/overlap:/overlap:ro" "$img" freshbench "$@"
}
quick() {
  fb quickcount "/w/builds/$1" 2>/dev/null | tail -1
}
for c in gcc clang; do
  status stage="build_$c-O0"; build "$c" O0
  n=$(quick "$c-O0"); status "quick_$c-O0=${n:-0}"
  if [ "${n:-0}" -lt 300 ]; then status stage=quick result="fails_quick_$c-O0"; exit 0; fi
done
status stage=precheck
fb prepare --project "$slug" --builds /w/builds --out /w/precheck --submodules "$subs" \
  --exclude /overlap/decbench_token_fingerprints.json --only gcc-O0,clang-O0 --count-only \
  > "$out/precheck.txt" 2>&1
if ! grep -q "^QUALIFIES" "$out/precheck.txt"; then
  status stage=precheck result=fails_O0_eligible; exit 0
fi
for c in gcc clang; do for o in O1 O2 O3 Os O2-noinline; do
  status stage="build_$c-$o"; build "$c" "$o"
done; done
status stage=prepare
fb prepare --project "$slug" --builds /w/builds --out /w/prep --submodules "$subs" \
  --exclude /overlap/decbench_token_fingerprints.json > "$out/prepare.txt" 2>&1
if grep -q "^QUALIFIES" "$out/prepare.txt"; then status stage=done result=qualifies
else status stage=done result=fails_prepare; fi
