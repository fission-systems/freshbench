#!/usr/bin/env bash
# Fetch the files the pinned sample set needs from the pinned M1 dataset
# revision and check every one against the pinned manifest. Used by the
# tool-CI action (.github/actions/tool-ci); the same checks as sample.yml's
# "the sample's corpus files" step.
#
#   ci/fetch_sample_corpus.sh <freshbench> <data-dir> [<sample-file>]
#
# <sample-file> is corpus/m1/sample.jsonl unless given; the micro tier
# (corpus/m1/sample-micro.jsonl) carries the same pins in its header, so every
# check below applies to it unchanged.
#
# <data-dir> gets the corpus layout (truth/, binaries/, stripped/, sources/).
# A file already there is not downloaded again but is checked again, so a
# second call in one job re-verifies the tree instead of trusting it.
# Pins, all from this checkout:
#   * the dataset revision is corpus/m1/corpus.json's (`ci/corpora.py field m1 revision`), and the sample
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
SAMPLE=${3:-"$ROOT/corpus/m1/sample.jsonl"}
[ -f "$SAMPLE" ] || { echo "no sample file $SAMPLE" >&2; exit 1; }
MANIFEST="$ROOT/corpus/m1/manifest.jsonl.gz"

# M1's pinned dataset revision (corpus/m1/corpus.json, ci/corpora.py)
REV=$(python3 "$ROOT/ci/corpora.py" field m1 revision)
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
# check a batch before anything reads it: in the pinned manifest, with its sha256
verify() {
  LC_ALL=C sort -u "$1" > "$1.sorted"
  LC_ALL=C join "$1.sorted" "$work/manifest.txt" > "$1.checked"
  [ "$(wc -l < "$1.checked")" = "$(wc -l < "$1.sorted")" ] \
    || { echo "a fetched file is not in the pinned manifest" >&2; exit 1; }
  awk '{print $2"  "$1}' "$1.checked" | (cd "$DATA" && sha256sum -c --quiet -)
}
mkdir -p "$DATA"
gzip -dc "$MANIFEST" | jq -r '"\(.path) \(.sha256)"' | LC_ALL=C sort > "$work/manifest.txt"
# truth and binaries; the source list is derived from the truth, so the truth is checked first
"$FB" sample files "$SAMPLE" | fetch > "$work/first.txt"
verify "$work/first.txt"
"$FB" sample files "$SAMPLE" --corpus "$DATA" | fetch > "$work/second.txt"
verify "$work/second.txt"
n=$(cat "$work/first.txt" "$work/second.txt" | LC_ALL=C sort -u | wc -l)
echo "sample corpus: $n files checked against the pinned manifest (revision $REV)"
