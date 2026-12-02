#!/usr/bin/env bash
# Fetch the published sample section (`sample-site`, written by sample.yml) for
# pages.yml, so every official deploy carries it along: a Pages deploy replaces
# the whole site, and without this the next leaderboard deploy would drop it.
#
#   ci/fetch_sample_section.sh OUTDIR
#
# Leaves OUTDIR (index.html, results.json, SAMPLE.json) when a valid section
# exists, and nothing otherwise (there is then simply no sample section).
# Never fails the caller for a missing or expired artifact. Needs GH_TOKEN and
# GITHUB_REPOSITORY.
#
# The section is data of its own, kept apart from the official inputs: it is
# never downloaded to dl/ or site-src/, which the publication gate reads, and
# the gate refuses SAMPLE.json wherever it finds one (ci/leaderboard_gate.py).
set -euo pipefail
out="$1"; R="$GITHUB_REPOSITORY"
rm -rf "$out"
# Only an artifact of this repository's own sample.yml, dispatched on main:
# any run of the repository can upload an artifact with any name.
ids=$(gh api "repos/$R/actions/artifacts?name=sample-site&per_page=30" \
  --jq '[.artifacts[] | select(.expired | not)] | sort_by(.created_at) | reverse | .[].workflow_run.id' || true)
for run in $ids; do
  meta=$(gh api "repos/$R/actions/runs/$run" \
    --jq '[(.path | sub("@.*$"; "")), .event, .head_branch, .head_repository.full_name] | join(" ")' || true)
  if [ "$meta" != ".github/workflows/sample.yml workflow_dispatch main $R" ]; then
    echo "sample-site of run $run is not from sample.yml on main ($meta): skipped"
    continue
  fi
  tmp=$(mktemp -d)
  if ! gh run download "$run" -R "$R" -n sample-site -D "$tmp"; then rm -rf "$tmp"; continue; fi
  # exactly the files the section is made of, as plain files
  names=$(cd "$tmp" && find . -mindepth 1 | LC_ALL=C sort | tr '\n' ' ')
  if [ "$names" = "./SAMPLE.json ./index.html ./results.json " ] && [ -z "$(find "$tmp" -type l)" ]; then
    mv "$tmp" "$out"
    echo "sample section of run $run copied to $out"
    exit 0
  fi
  echo "sample-site of run $run holds unexpected files ($names): skipped"
  rm -rf "$tmp"
done
echo "no sample section to publish"
