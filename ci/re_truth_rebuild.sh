#!/usr/bin/env bash
# Rebuild one M1 project on ONE architecture at all 12 (compiler, opt) configurations, linking
# every binary twice, and write its RE-truth packs (docs/re-truth.md; owner rule (b),
# 2026-12-04, replacing the premise of docs/rfc-re-tool-tracks.md 7.2).
# usage: re_truth_rebuild.sh <owner/repo@sha> <arch> <m1_dir> <out_dir>
#   m1_dir: the M1 tree with binaries/ and stripped/ of this project and arch (read only;
#           ci/re_truth_fetch.py)
#   FRESHBENCH_BIN: a Linux build of freshbench, run inside the image
#
# The build is qualify_arch.sh's: the same pinned image, clone and build_project calls, so the
# compile commands and the plain links are M1's. The only change is the compiler wrapper:
# ci/re_truth_fbcc.py is mounted over the image's fbcc, runs the image's own copy unchanged and,
# after a link, links once more with -Wl,--emit-relocs into <config>/relocs/ (never into the
# build tree). `freshbench re-truth build` refuses a binary whose plain link does not strip to the
# M1 manifest's stripped sha256, or whose relocation copy has another load image; it reads truth
# from the relocation copy only. Nothing built is ever run.
#
# The project's build system is untrusted code. Each build container gets no network, no
# capabilities, no privilege gain, memory and process limits, and only its own output directory
# (builds/<cfg>, created by docker), as ci/qualify_arch.sh does since #127; it runs as root, as M1
# was built. This script never writes into a directory a container mounts: logs go to $out/logs,
# provenance and the summary to $out/meta, and the packs are copied out as regular files only
# (`find -type f`) into $out/upload, the one directory the workflow uploads
# (ci/test_re_truth.py checks this script).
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
src="$out/src"
wrap="$out/wrap"
logs="$out/logs"
meta="$out/meta"
mkdir -p "$out/builds" "$wrap/lib" "$logs" "$meta" "$out/upload"

git init -q "$src"
git -C "$src" fetch -q --depth 1 "https://github.com/$repo" "$pin"
git -C "$src" checkout -q FETCH_HEAD
git -C "$src" submodule update -q --init --recursive --depth 1
[ "$(git -C "$src" rev-parse HEAD)" = "$pin" ] || { echo "fetched commit is not $pin" >&2; exit 1; }

limits=(--network none --cap-drop ALL --security-opt no-new-privileges
        --pids-limit 4096 --memory 12g --memory-swap 12g)

# the image's wrapper, unchanged, beside every name it is called by
docker run --rm "${limits[@]}" --entrypoint cat "$img" /usr/local/bin/fbcc > "$wrap/lib/fbcc"
python3 "$here/ci/re_truth_fbcc.py" --names | while read -r n; do
  [ "$n" = fbcc ] || ln -sf fbcc "$wrap/lib/$n"
done
cp "$here/ci/re_truth_fbcc.py" "$wrap/fbcc"
chmod 0755 "$wrap/fbcc" "$wrap/lib/fbcc"
{
  echo "{\"repo\": \"$repo\", \"commit\": \"$pin\", \"arch\": \"$arch\", \"image\": \"$img\","
  echo " \"image_fbcc_sha256\": \"$(sha256sum "$wrap/lib/fbcc" | cut -d' ' -f1)\","
  echo " \"wrapper_sha256\": \"$(sha256sum "$wrap/fbcc" | cut -d' ' -f1)\"}"
} > "$meta/rebuild.json"

build() {  # compiler config
  docker run --rm "${limits[@]}" -v "$src:/src:ro" -v "$out/builds/$1-$2:/out/$1-$2" \
    -v "$wrap/fbcc:/usr/local/bin/fbcc:ro" -v "$wrap/lib:/usr/local/lib/fbretruth:ro" \
    "$img" timeout 1800 build_project /src "$1" "$2" "/out/$1-$2" "$arch" > "$logs/$1-$2.log" 2>&1 || true
}
for c in gcc clang; do for o in O0 O1 O2 O3 Os O2-noinline; do
  build "$c" "$o"
done; done

# freshbench runs inside the image: its llvm-strip and llvm-objdump are the pinned 23.1.6
docker run --rm "${limits[@]}" -v "$out/builds:/builds:ro" -v "$m1:/m1:ro" -v "$out/packs:/packs" \
  -v "$FRESHBENCH_BIN:/usr/local/bin/freshbench:ro" \
  -v "$here/corpus/m1/manifest.jsonl.gz:/manifest.jsonl.gz:ro" \
  "$img" freshbench re-truth build --manifest /manifest.jsonl.gz --project "$slug" \
  --arch "$arch" --builds /builds --m1 /m1 --out /packs \
  --strip-tool /opt/llvm/bin/llvm-strip --objdump /opt/llvm/bin/llvm-objdump \
  > "$meta/summary.json" || status=$?
cat "$meta/summary.json"
# the packs as regular files only: a link in packs/ is never followed into the upload
mkdir -p "$out/upload/packs"
(cd "$out/packs" && find . -type f -name '*.json.gz' -exec cp --parents -- {} "$out/upload/packs/" \;)
cp -- "$meta/rebuild.json" "$meta/summary.json" "$out/upload/"
exit "${status:-0}"
