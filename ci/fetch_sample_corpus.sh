#!/usr/bin/env bash
# Fetch the files the pinned sample set needs from the pinned M1 dataset
# revision and check every one against the pinned manifest. Used by the
# tool-CI action (.github/actions/tool-ci); the same checks as sample.yml's
# "the sample's corpus files" step.
#
#   ci/fetch_sample_corpus.sh <freshbench> <data-dir>
#
# <data-dir> gets the corpus layout (truth/, binaries/, stripped/, sources/).
# A file already there is not downloaded again but is checked again, so a
# second call in one job re-verifies the tree instead of trusting it.
# Pins, all from this checkout:
#   * the dataset revision is ci/leaderboard_gate.py's REVISION, and the sample
#     file's header must name the same revision;
#   * corpus/m1/manifest.jsonl.gz must hash (uncompressed) to the sample
#     header's manifest_sha256;
#   * every fetched path must be in that manifest with the sha256 it lists.
# Nothing fetched is executed: binaries are only read by the decompiler under
# test and by the scorer.
set -euo pipefail

FB=$1
DATA=$2
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SAMPLE="$ROOT/corpus/m1/sample.jsonl"
MANIFEST="$ROOT/corpus/m1/manifest.jsonl.gz"

REV=$(cd "$ROOT" && python3 -c 'from ci.leaderboard_gate import REVISION; print(REVISION)')
[[ "$REV" =~ ^[0-9a-f]{40}$ ]] || { echo "bad pinned revision: $REV" >&2; exit 1; }
head -1 "$SAMPLE" | jq -e --arg rev "$REV" '.sample_set.corpus_revision == $rev' >/dev/null \
  || { echo "the sample file names another corpus revision than $REV" >&2; exit 1; }
want=$(head -1 "$SAMPLE" | jq -r .sample_set.manifest_sha256)
have=$(gzip -dc "$MANIFEST" | sha256sum | cut -d' ' -f1)
[ "$want" = "$have" ] || { echo "manifest sha256 $have is not the sample's pin $want" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fetch() {
  while read -r p; do
    case "$p" in /*|*..*) echo "refusing path $p" >&2; exit 1;; esac
    [ -f "$DATA/$p" ] || "$ROOT/ci/retry.sh" curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors \
      --create-dirs -o "$DATA/$p" "https://huggingface.co/datasets/sjkim1127/freshbench-v2/resolve/$REV/m1/$p"
    echo "$p"
  done
}
mkdir -p "$DATA"
"$FB" sample files "$SAMPLE" | fetch > "$work/fetched.txt"
"$FB" sample files "$SAMPLE" --corpus "$DATA" | fetch >> "$work/fetched.txt"
LC_ALL=C sort -u "$work/fetched.txt" > "$work/fetched.sorted"
gzip -dc "$MANIFEST" | jq -r '"\(.path) \(.sha256)"' | LC_ALL=C sort > "$work/manifest.txt"
LC_ALL=C join "$work/fetched.sorted" "$work/manifest.txt" > "$work/checked.txt"
[ "$(wc -l < "$work/checked.txt")" = "$(wc -l < "$work/fetched.sorted")" ] \
  || { echo "a fetched file is not in the pinned manifest" >&2; exit 1; }
awk '{print $2"  "$1}' "$work/checked.txt" | (cd "$DATA" && sha256sum -c --quiet -)
echo "sample corpus: $(wc -l < "$work/checked.txt") files checked against the pinned manifest (revision $REV)"
