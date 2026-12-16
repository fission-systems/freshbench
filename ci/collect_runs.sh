#!/usr/bin/env bash
# Gather the results of completed evaluate runs of one corpus and run its
# publication gate over them. Shared by pages.yml (before it builds the
# corpus's ranking) and sweep-collect.yml (before it publishes a sweep), so
# both apply the same checks to the same inputs.
#
#   ci/collect_runs.sh RUNS_JSON FRESHBENCH_BIN [CORPUS]
#
# CORPUS is a corpus id (corpus/<id>/corpus.json, ci/corpora.py), m1 by
# default. Everything the gate expects of the population comes from that
# corpus's pinned files. In the current directory it leaves:
#   dl/<run>/...              every eval-* and bound-* artifact of the runs
#   site-src/rows/            every rows/<tool>.jsonl, named uniquely
#   corpus-data/<subtree>/    the corpus's pinned truth (no binaries or source files)
#   meta.json                 page metadata from the runs' own provenance
# It exits 3 when the runs' provenance or the gate refuses them, or when a run is over (failure,
# cancelled, timed_out, skipped) and left no artifact: it never will, so that is an answer, and
# the reason names the runs. With another non-zero status it could not get that far (a download
# failed, or a run's state could not be read): try again later. Needs GH_TOKEN and
# GITHUB_REPOSITORY. It may run from any directory: its scripts and pins are
# taken from the checkout it is in.
set -euo pipefail
runs="$1"; fb="$2"; corpus="${3:-m1}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
jq -e 'type == "array" and length > 0 and all(.[]; tostring | test("^[0-9]+$"))' <<< "$runs" >/dev/null
field() { python "$here/ci/corpora.py" field "$corpus" "$1"; }
# checks the corpus's metadata and that its committed manifest is the pinned one
label=$(field label); subtree=$(field subtree); dataset=$(field dataset); REVISION=$(field revision)

mkdir -p site-src/rows
# Everything the gate, the speed tables and the report read, but not the
# decompiled text (results/**/records.jsonl.gz): 83% of an evaluate artifact's
# bytes, read by nothing here. Collecting a whole sweep this way moves about a sixth of the bytes
# that `gh run download` did, which is what ran into the account's egress limit.
dead=""
for id in $(jq -r '.[]' <<< "$runs"); do
  rc=0
  python "$here/ci/fetch_artifacts.py" --repo "$GITHUB_REPOSITORY" --run "$id" --out "dl/$id" \
    --pattern 'eval-*' --pattern 'bound-*' --skip '*records.jsonl.gz' || rc=$?
  case "$rc" in
    0) ;;
    3) dead="$dead $id" ;;   # over without a result: the gate cannot be satisfied by waiting
    *) exit "$rc" ;;
  esac
done
if [ -n "$dead" ]; then
  echo "error: publication refused: evaluate run(s)$dead completed as failure, cancelled, timed_out or skipped and uploaded no eval-*/bound-* artifact"
  exit 3
fi
find dl -path '*/rows/*.jsonl' | sort | while read -r f; do
  cp "$f" "site-src/rows/$(echo "$f" | tr '/' '_')"
done
find site-src/rows -name "*.jsonl" | wc -l

python -m pip install -q 'huggingface_hub==0.36.0'
DATASET="$dataset" SUBTREE="$subtree" REVISION="$REVISION" python - <<'PY'
import os
from huggingface_hub import snapshot_download
snapshot_download(repo_id=os.environ["DATASET"], repo_type="dataset",
                  revision=os.environ["REVISION"], allow_patterns=[f"{os.environ['SUBTREE']}/truth/*"],
                  local_dir="corpus-data")
PY

# refuses runs that measured one tool at two versions or came from two corpus builds or corpora
"$fb" provenance meta dl --corpus "$label · dataset $REVISION" \
  --note "evaluate runs: $runs" --out meta.json || exit 3
jq --arg t "FreshBench $label Leaderboard" '.title = $t' meta.json > meta.tmp
mv meta.tmp meta.json

# The manifest of each sweep the runs say they belong to (artifact `sweep-<id>` of
# the sweep.yml run, whose id ends the sweep id): the gate lists each job's
# evaluate run in it, so a run started by hand under a sweep's id does not
# pass for one of its runs. A manifest that cannot be fetched is not an error
# here: the gate refuses the jobs that name it.
mkdir -p sweep-manifests
for sweep in $(find dl -name provenance.json -print0 | xargs -0 jq -r '.sweep // empty' | sort -u); do
  [[ "$sweep" =~ ^[0-9a-f]{9}-[0-9]+$ ]] || continue
  python "$here/ci/fetch_artifacts.py" --repo "$GITHUB_REPOSITORY" --run "${sweep#*-}" \
    --out sweep-manifests --pattern "sweep-$sweep" || echo "no manifest for sweep $sweep" >&2
done

python "$here/ci/leaderboard_gate.py" --corpus-id "$corpus" --corpus "corpus-data/$subtree" \
  --manifest "$here/corpus/$corpus/manifest.jsonl.gz" --rows site-src/rows \
  --meta meta.json --registry "$here/ci/tools.json" --boundaries dl --provenance dl \
  --sweep-manifests sweep-manifests --qualification-out language-qualification.json || exit 3
