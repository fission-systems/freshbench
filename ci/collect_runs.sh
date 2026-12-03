#!/usr/bin/env bash
# Gather the results of completed evaluate runs and run the M1 publication
# gate over them. Shared by pages.yml (before it builds the leaderboard) and
# sweep-collect.yml (before it proposes a run list), so both apply the same
# checks to the same inputs.
#
#   ci/collect_runs.sh RUNS_JSON FRESHBENCH_BIN
#
# In the current directory it leaves:
#   dl/<run>/...        every eval-* and bound-* artifact of the runs
#   site-src/rows/      every rows/<tool>.jsonl, named uniquely
#   corpus-data/m1/     the pinned M1 truth (no binaries or source files)
#   meta.json           page metadata from the runs' own provenance
# It exits 3 when the runs' provenance or the gate refuses them, and with another non-zero status
# when it could not get that far (a download failed). Needs GH_TOKEN and
# GITHUB_REPOSITORY.
set -euo pipefail
runs="$1"; fb="$2"
jq -e 'type == "array" and length > 0 and all(.[]; tostring | test("^[0-9]+$"))' <<< "$runs" >/dev/null

mkdir -p site-src/rows
# Everything the gate, the speed tables and the report read, but not the
# decompiled text (results/**/records.jsonl.gz): 83% of an evaluate artifact's
# bytes, read by nothing here. Collecting a whole sweep this way moves about a sixth of the bytes
# that `gh run download` did, which is what ran into the account's egress limit.
for id in $(jq -r '.[]' <<< "$runs"); do
  python ci/fetch_artifacts.py --repo "$GITHUB_REPOSITORY" --run "$id" --out "dl/$id" \
    --pattern 'eval-*' --pattern 'bound-*' --skip '*records.jsonl.gz'
done
find dl -path '*/rows/*.jsonl' | sort | while read -r f; do
  cp "$f" "site-src/rows/$(echo "$f" | tr '/' '_')"
done
find site-src/rows -name "*.jsonl" | wc -l

python -m pip install -q 'huggingface_hub==0.36.0'
python - <<'PY'
from huggingface_hub import snapshot_download
from ci.leaderboard_gate import REVISION
snapshot_download(repo_id="sjkim1127/freshbench-v2", repo_type="dataset",
                  revision=REVISION, allow_patterns=["m1/truth/*"],
                  local_dir="corpus-data")
PY

REVISION=$(python -c 'from ci.leaderboard_gate import REVISION; print(REVISION)')
# refuses runs that measured one tool at two versions or came from two corpus builds
"$fb" provenance meta dl --corpus "M1 · dataset $REVISION" \
  --note "evaluate runs: $runs" --out meta.json || exit 3
jq '.title = "FreshBench M1 Leaderboard"' meta.json > meta.tmp
mv meta.tmp meta.json

# The manifest of each sweep the runs say they belong to (artifact `sweep-<id>` of
# the sweep.yml run, whose id ends the sweep id): the gate lists each job's
# evaluate run in it, so a run started by hand under a sweep's id does not
# pass for one of its runs. A manifest that cannot be fetched is not an error
# here: the gate refuses the jobs that name it.
mkdir -p sweep-manifests
for sweep in $(find dl -name provenance.json -print0 | xargs -0 jq -r '.sweep // empty' | sort -u); do
  [[ "$sweep" =~ ^[0-9a-f]{9}-[0-9]+$ ]] || continue
  python ci/fetch_artifacts.py --repo "$GITHUB_REPOSITORY" --run "${sweep#*-}" \
    --out sweep-manifests --pattern "sweep-$sweep" || echo "no manifest for sweep $sweep" >&2
done

python ci/leaderboard_gate.py --corpus corpus-data/m1 \
  --manifest corpus/m1/manifest.jsonl.gz --rows site-src/rows \
  --meta meta.json --registry ci/tools.json --boundaries dl --provenance dl \
  --sweep-manifests sweep-manifests || exit 3
