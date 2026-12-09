#!/usr/bin/env bash
# Run the decompile tools a sweep runs on the sample set in Docker
# (docs/sample-set.md, "Every tool, in Docker"); rev.ng only when named:
#
#   ci/sample_docker/run.sh [TOOL...]
#
# Builds the image (ci/sample_docker/Dockerfile, linux/amd64), then runs
# inside.sh with this checkout read-only at /fb. Results go to
# $FB_SAMPLE_OUT (default sample-docker/: report/index.html, STATUS.md,
# status.json, rows/, logs/); built tools and the corpus files to the
# Docker volume $FB_SAMPLE_CACHE (default freshbench-sample-cache), so a second
# run builds nothing again. Exit status 0 only when every tool ran.
#
#   FB_DOCKER_BUILD_ARGS  extra `docker build` arguments (e.g. a proxy)
#   FB_DOCKER_RUN_ARGS    extra `docker run` arguments (e.g. --memory 14g --cpus 4)
#   FB_JOBS, FB_TOOL_DEADLINE_MIN, FB_RESUME  passed to inside.sh (FB_RESUME=1 runs the tools
#                         named again in the last run's work directory and keeps the others)
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
out=${FB_SAMPLE_OUT:-$repo/sample-docker}
cache=${FB_SAMPLE_CACHE:-freshbench-sample-cache}
image=${FB_SAMPLE_IMAGE:-freshbench-sample}
mkdir -p "$out"; out=$(cd "$out" && pwd)

# shellcheck disable=SC2086
docker build --platform linux/amd64 --build-context ci="$repo/ci" ${FB_DOCKER_BUILD_ARGS:-} \
  -t "$image" "$repo/ci/sample_docker"

env_args=(-e "FB_HOST_UID=$(id -u)" -e "FB_HOST_GID=$(id -g)")
for v in FB_JOBS FB_TOOL_DEADLINE_MIN FB_RESUME; do
  if [ -n "${!v:-}" ]; then env_args+=(-e "$v=${!v}"); fi
done
# shellcheck disable=SC2086
exec docker run --rm --init --platform linux/amd64 \
  -v "$repo:/fb:ro" -v "$cache:/cache" -v "$out:/out" \
  "${env_args[@]}" ${FB_DOCKER_RUN_ARGS:-} "$image" "$@"
