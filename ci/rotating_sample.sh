#!/usr/bin/env bash
# Draw the rotating sample (L3) of one period from the pinned M1 corpus, check it, and
# write it with a summary. Used by .github/workflows/rotating-sample.yml.
#
#   ci/rotating_sample.sh <freshbench> <period> <out-dir>
#
# <period> is a week (2026-W51) or a month (2026-12); empty means the current ISO week
# (UTC). The draw is `freshbench sample rotate`: the pinned rule again with the period in
# both hashes. A new period is kept apart from the pinned sample and from every draw
# committed under corpus/m1/rotating/. A period whose draw is already committed is drawn
# again with the exclusions recorded in that file's header (each named file must be in
# this checkout with the recorded sha256), and must give the committed bytes: a later draw
# never changes an earlier one. It reads no tool's output and no score.
#
# The draw needs the truth files and the source files of the corpus (about 3.4 GB; the
# binaries are not read). Pins, all from this checkout:
#   * the dataset revision is corpus/m1/corpus.json's (`ci/corpora.py field m1 revision`),
#     and the pinned sample's header must name the same revision and manifest;
#   * every file fetched is checked against corpus/m1/manifest.jsonl.gz (sha256), and a
#     file already in $ROTATING_DATA is checked again, not trusted; the draw walks every
#     directory under truth/, so a truth file the manifest does not list is refused.
# Checks on the result, each of which fails the script:
#   * the draw twice gives the same bytes (the rule is a function of the pins and the period),
#     and, for a committed period, the committed bytes;
#   * `sample overlap` finds nothing in common with any sample it was kept apart from.
#
# Writes <out-dir>/rotating-<period>.jsonl and <out-dir>/summary.md. The draw is a sample
# file: marked, never published, and `sample site` refuses it.
#
# $ROTATING_DATA is the corpus directory (default: a fresh directory under $RUNNER_TEMP).
set -euo pipefail

[ $# -eq 3 ] || { echo "usage: $0 <freshbench> <period> <out-dir>" >&2; exit 2; }
FB=$1
PERIOD=$2
OUT=$3
ROOT=$(cd "$(dirname "$0")/.." && pwd)
fail() { echo "::error::$1" >&2; exit 1; }

[ -n "$PERIOD" ] || PERIOD=$(date -u +%G-W%V)
[[ "$PERIOD" =~ ^[0-9]{4}-(W[0-9]{2}|[0-9]{2})$ ]] \
  || fail "period is a week like 2026-W51 or a month like 2026-12, not $PERIOD"
[ -x "$FB" ] || fail "no freshbench binary at $FB"

SAMPLE="$ROOT/corpus/m1/sample.jsonl"
MANIFEST="$ROOT/corpus/m1/manifest.jsonl.gz"
REV=$(python3 "$ROOT/ci/corpora.py" field m1 revision)
[[ "$REV" =~ ^[0-9a-f]{40}$ ]] || fail "bad pinned revision: $REV"
head -1 "$SAMPLE" | jq -e --arg rev "$REV" '.sample_set.corpus_revision == $rev' >/dev/null \
  || fail "the pinned sample names another corpus revision than $REV"
want=$(head -1 "$SAMPLE" | jq -r .sample_set.manifest_sha256)
have=$(gzip -dc "$MANIFEST" | sha256sum | cut -d' ' -f1)
[ "$want" = "$have" ] || fail "manifest sha256 $have is not the sample's pin $want"

DATA=${ROTATING_DATA:-$(mktemp -d "${RUNNER_TEMP:-/tmp}/rotating-data.XXXXXX")}
mkdir -p "$OUT" "$DATA"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
LIST=$TMP/list

# the files the draw reads: every truth file, and the sources the truth names
gzip -dc "$MANIFEST" | jq -r 'select(.path | startswith("truth/") or startswith("sources/")) | .path' > "$LIST"
[ -s "$LIST" ] || fail "the manifest lists no truth or source files"

fetch_one() {
  local p=$1
  [ -f "$DATA/$p" ] && return 0
  "$ROOT/ci/retry.sh" curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors --create-dirs \
    -o "$DATA/$p" "https://huggingface.co/datasets/sjkim1127/freshbench-v2/resolve/$REV/m1/$p"
}
export -f fetch_one
export DATA ROOT REV
xargs -a "$LIST" -P 8 -n 1 bash -c 'fetch_one "$0"' || fail "a corpus file could not be fetched"

gzip -dc "$MANIFEST" | jq -r 'select(.path | startswith("truth/") or startswith("sources/")) | "\(.sha256)  \(.path)"' > "$TMP/sums"
(cd "$DATA" && sha256sum -c --quiet "$TMP/sums") || fail "a fetched file differs from the pinned manifest"
# the draw finds builds by walking truth/: nothing there may be outside the manifest
grep '^truth/' "$LIST" | LC_ALL=C sort > "$TMP/truth.want"
(cd "$DATA" && find truth -type f | LC_ALL=C sort) > "$TMP/truth.have"
cmp -s "$TMP/truth.want" "$TMP/truth.have" \
  || fail "the data directory holds truth files the manifest does not list: $(LC_ALL=C comm -13 "$TMP/truth.want" "$TMP/truth.have" | head -3 | tr '\n' ' ')"
echo "corpus files checked: $(wc -l < "$LIST")"

# the samples this draw is kept apart from
SAMPLE_NAME=$(basename "$SAMPLE")
OWN="$ROOT/corpus/m1/rotating/$PERIOD.jsonl"
APART=()
if [ -f "$OWN" ]; then
  # a committed period: the exclusions its header records, in its order, each as it was
  head -1 "$OWN" | jq -e --arg p "$PERIOD" '.sample_set.derivation | .kind == "rotating" and .period == $p' >/dev/null \
    || fail "$OWN is not the rotating draw of $PERIOD"
  while read -r name sum; do
    [[ "$name" =~ ^[A-Za-z0-9._-]+$ ]] || fail "the committed draw of $PERIOD names a sample oddly: $name"
    if [ "$name" = "$SAMPLE_NAME" ]; then f=$SAMPLE; else f="$ROOT/corpus/m1/rotating/$name"; fi
    { [ -f "$f" ] && [ "$(sha256sum "$f" | cut -d' ' -f1)" = "$sum" ]; } \
      || fail "the committed draw of $PERIOD was kept apart from $name, which is not in this checkout as it was then"
    APART+=("$f")
  done < <(head -1 "$OWN" | jq -r '.sample_set.derivation.disjoint_from[] | "\(.name) \(.sha256)"')
  [ ${#APART[@]} -gt 0 ] || fail "the committed draw of $PERIOD records no sample it was kept apart from"
else
  # a new period: the pinned sample and every committed draw
  APART=("$SAMPLE")
  shopt -s nullglob
  APART+=("$ROOT"/corpus/m1/rotating/*.jsonl)
  shopt -u nullglob
fi

DRAW="$OUT/rotating-$PERIOD.jsonl"
again=$TMP/again
draw() {
  "$FB" sample rotate "$DATA" --manifest "$MANIFEST" --revision "$REV" \
    --duplicates "$ROOT"/corpus/m1/duplicates-*.json --period "$PERIOD" \
    --disjoint-from "${APART[@]}" --out "$1"
}
draw "$DRAW"
draw "$again"
cmp -s "$DRAW" "$again" || fail "the draw of $PERIOD is not the same bytes twice"
if [ -f "$OWN" ]; then
  cmp -s "$DRAW" "$OWN" || fail "the draw of $PERIOD is not the committed bytes of corpus/m1/rotating/$PERIOD.jsonl"
fi

for f in "${APART[@]}"; do
  "$FB" sample overlap "$f" "$DRAW" || fail "the draw of $PERIOD shares binaries or functions with $(basename "$f")"
done

head=$(head -1 "$DRAW")
n() { jq -r "$1" <<<"$head"; }
{
  echo "### Rotating sample (L3) of $PERIOD"
  echo
  echo "| | |"
  echo "|---|---:|"
  echo "| rows | $(n .sample_set.rows) |"
  echo "| binaries | $(n .sample_set.binaries) |"
  echo "| distinct functions | $(n .sample_set.distinct_functions) |"
  echo "| builds left out (every eligible binary taken) | $(n '.sample_set.derivation.builds_left_out | length') |"
  echo "| kept apart from | ${#APART[@]} sample file(s) |"
  [ ! -f "$OWN" ] || echo "| committed draw | reproduced byte for byte |"
  echo "| sha256 | \`$(sha256sum "$DRAW" | cut -d' ' -f1)\` |"
  echo
  echo "Corpus revision \`${REV:0:12}\`; the same period gives the same bytes (drawn twice and compared), and"
  echo "no binary or function of the files it was kept apart from is in it (\`sample overlap\`)."
  echo "Run it next to the pinned sample with the same scorer:"
  echo "\`freshbench sample run <corpus> --sample rotating-$PERIOD.jsonl --work rot-run --tool <tool> ...\`."
  echo "A gain on the pinned sample that this draw does not show is fitting. A sample result: never published."
} > "$OUT/summary.md"
cat "$OUT/summary.md"
