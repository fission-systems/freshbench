#!/usr/bin/env bash
# Rebuild one M1 project on ONE architecture at all 12 (compiler, opt) configurations with
# -Wl,--emit-relocs added at link time only, and write its RE-truth packs
# (docs/re-truth.md; docs/rfc-re-tool-tracks.md 7.2, Option A).
# usage: re_truth_rebuild.sh <owner/repo@sha> <arch> <m1_dir> <out_dir>
#   m1_dir: the M1 tree with binaries/ and stripped/ of this project and arch (read only)
#   FRESHBENCH_BIN: a Linux build of freshbench, run inside the image
#
# The build is qualify_arch.sh's: the same pinned image, clone, docker arguments and
# build_project calls, so the compile commands are M1's. The only change is the compiler
# wrapper: ci/re_truth_fbcc.py is mounted over the image's fbcc and hands every invocation to
# the image's own copy, appending -Wl,--emit-relocs when it links. Identity is checked by
# `freshbench re-truth build`: a binary that does not strip to the M1 manifest's stripped
# sha256 is refused, never substituted. Nothing built is ever run.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
source "$here/ci/pins.env"
spec="$1"; arch="$2"; m1="$3"; out="$4"
repo="${spec%@*}"; pin="${spec#*@}"
[ "$pin" = "$spec" ] && { echo "pinned commit required: owner/repo@sha" >&2; exit 2; }
case "$arch" in x86_64|i686|aarch64|armv7) ;; *) echo "unknown arch $arch" >&2; exit 2;; esac
: "${FRESHBENCH_BIN:?a Linux build of freshbench}"
slug="${repo//\//__}"
img="$BUILD_IMAGE_CROSS"
mkdir -p "$out/builds" "$out/packs" "$out/wrap/lib"

src="$RUNNER_TEMP/src/$slug"
git init -q "$src"
git -C "$src" fetch -q --depth 1 "https://github.com/$repo" "$pin"
git -C "$src" checkout -q FETCH_HEAD
git -C "$src" submodule update -q --init --recursive --depth 1
[ "$(git -C "$src" rev-parse HEAD)" = "$pin" ] || { echo "fetched commit is not $pin" >&2; exit 1; }

# the image's wrapper, unchanged, beside the names it is called by
docker run --rm --network none --entrypoint cat "$img" /usr/local/bin/fbcc > "$out/wrap/lib/fbcc"
for n in fbcc-gcc fbcc-clang fbcxx-gcc fbcxx-clang; do ln -sf fbcc "$out/wrap/lib/$n"; done
cp "$here/ci/re_truth_fbcc.py" "$out/wrap/fbcc"
chmod 0755 "$out/wrap/fbcc" "$out/wrap/lib/fbcc"
{
  echo "{\"repo\": \"$repo\", \"commit\": \"$pin\", \"arch\": \"$arch\", \"image\": \"$img\","
  echo " \"image_fbcc_sha256\": \"$(sha256sum "$out/wrap/lib/fbcc" | cut -d' ' -f1)\","
  echo " \"wrapper_sha256\": \"$(sha256sum "$out/wrap/fbcc" | cut -d' ' -f1)\"}"
} > "$out/packs/rebuild.json"

build() {  # compiler config
  docker run --rm --network none -v "$src:/src:ro" -v "$out/builds:/out" \
    -v "$out/wrap/fbcc:/usr/local/bin/fbcc:ro" -v "$out/wrap/lib:/usr/local/lib/fbretruth:ro" \
    "$img" timeout 1800 build_project /src "$1" "$2" "/out/$1-$2" "$arch" > "$out/builds/$1-$2.log" 2>&1 || true
}
for c in gcc clang; do for o in O0 O1 O2 O3 Os O2-noinline; do
  build "$c" "$o"
done; done

# freshbench runs inside the image: its llvm-strip and llvm-objdump are the pinned 23.1.6
docker run --rm --network none -v "$out:/w" -v "$m1:/m1:ro" \
  -v "$FRESHBENCH_BIN:/usr/local/bin/freshbench:ro" \
  -v "$here/corpus/m1/manifest.jsonl.gz:/manifest.jsonl.gz:ro" \
  "$img" freshbench re-truth build --manifest /manifest.jsonl.gz --project "$slug" \
  --arch "$arch" --builds /w/builds --m1 /m1 --out /w/packs/packs \
  --strip-tool /opt/llvm/bin/llvm-strip --objdump /opt/llvm/bin/llvm-objdump \
  | tee "$out/packs/summary.json"
