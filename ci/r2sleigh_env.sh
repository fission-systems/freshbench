#!/usr/bin/env bash
# ci/r2sleigh_env.sh BIN_DIR : the lines of r2sleigh's environment record
# (ci/setup_tool.sh): the build's inputs from BIN_DIR/build-info.txt
# (ci/r2sleigh_build_info.sh), never the bytes of the binary. Refuses a
# build-info that is not for the pinned commit, so a stale cached build cannot
# pass for the pinned one.
set -euo pipefail
bin="$1"
source "$(dirname "$0")/pins.env"
info="$bin/build-info.txt"
[ -s "$info" ] || { echo "r2sleigh_env: no $info (rebuild r2sleigh)" >&2; exit 1; }
grep -qxF "r2sleigh source $R2SLEIGH_REPO@$R2SLEIGH_SHA" "$info" \
  || { echo "r2sleigh_env: $info is not for $R2SLEIGH_SHA" >&2; exit 1; }
cat "$info"
