#!/usr/bin/env bash
# The entrypoint of the ci/sample_docker image: every registered decompile tool
# on the sample set, one after another, in one sample work directory.
#
#   inside.sh [TOOL...]     (default: the tools a sweep runs, every ci/tools.json entry
#                            without "decompile": false or "sweep": false; rev.ng only by name)
#
# Mounts (ci/sample_docker/run.sh sets them up):
#   /fb     this checkout, read-only
#   /cache  kept between runs: cargo targets, source checkouts, built tools,
#           the sample's corpus files (checked against the pinned manifest on every run)
#   /out    the sample work directory: root/ (sample prepare), rows/, report/,
#           logs/, status.json, STATUS.md
#
# Per tool, as evaluate.yml does it on a runner:
#   build      the build job's source build of the tool (fission, unlace, ghidra-rs,
#              r2sleigh, r2dec) or download (revng), from ci/pins.env, the same
#              commands; kept in /cache/bins keyed like the build job's cache
#   setup      ci/setup_tool.sh TOOL, unchanged: RUNNER_TEMP is a fresh directory,
#              GITHUB_ENV a file read back afterwards, `python` a fresh venv of
#              PYTHON_VERSION (setup-python's interpreter)
#   decompile  freshbench decompile with the run job's --jobs table (at most nproc)
#   rescore    freshbench rescore into /out/rows/TOOL.jsonl
# then `freshbench sample report /out`. A tool that fails at any stage is never
# dropped: status.json, STATUS.md and a note on the report say "failed", at which
# stage, with its exit status and log. Its rows are not shown (no partial rows
# beside complete ones).
#
# Not like a CI job: no reuse of earlier outputs, no 14 GB cgroup cap per tool
# (ci/capped.sh needs systemd; limit the container with `docker run --memory`),
# no job deadline unless FB_TOOL_DEADLINE_MIN is set. Sample results are never a
# ranking and are refused by the publication gate.
#
# Environment:
#   FB_JOBS                binaries at once for every tool (default: the run job's table, at most nproc)
#   FB_TOOL_DEADLINE_MIN   minutes per tool's decompile; what is left is recorded as a timeout
#   FB_RESUME=1            keep /out: run only the tools named again, in the same sample root,
#                          and report over all of them (the others' rows and status stay)
#   FB_HOST_UID/FB_HOST_GID  owner given to /out at the end
set -uo pipefail
# The whole script is read before it runs (main, called on the last line): an
# edit of this file during a run, which takes hours, cannot change the run.
main() {
export PYTHONDONTWRITEBYTECODE=1
SRC=/fb CACHE=/cache OUT=/out
cd "$SRC"
# shellcheck source=../pins.env
source ci/pins.env

ncpu=$(nproc)
logs="$OUT/logs"
if [ "${FB_RESUME:-}" = 1 ] && [ -f "$OUT/root/SAMPLE.json" ]; then
  # only the tools named are run again; the others' rows, logs and status stay
  rm -rf "$OUT/report" "$OUT/status.json" "$OUT/STATUS.md"
else
  FB_RESUME=""
  rm -rf "$logs" "$OUT/rows" "$OUT/report" "$OUT/status.jsonl" "$OUT/status.json" "$OUT/STATUS.md"
fi
mkdir -p "$logs" "$OUT/rows" "$CACHE"/{bins,src,target,rt}
# the checkout is another user's: git refuses it without this
git config --global --add safe.directory '*'

say() { printf '[%s] %s\n' "$(date -u +%H:%M:%S)" "$*"; }

# ---- the tools ---------------------------------------------------------------
if [ $# -gt 0 ]; then tools=("$@")
# a resumed run with no tool named runs none: it reports over what is there
elif [ -n "$FB_RESUME" ]; then tools=()
# what a sweep runs (sweep.yml): rev.ng ("sweep": false) takes hours, as in sweeps
else mapfile -t tools < <(jq -r 'to_entries[] | select(.value.decompile != false and .value.sweep != false) | .key' ci/tools.json); fi
for t in "${tools[@]}"; do
  jq -e --arg t "$t" '.[$t] and .[$t].decompile != false' ci/tools.json >/dev/null \
    || { echo "not a registered decompile tool: $t" >&2; exit 2; }
done
say "tools: ${tools[*]:-none (report only)}"

# status.jsonl: one line per tool, written as soon as the tool ends
record() {  # tool status stage exit seconds [note]
  jq -cn --arg tool "$1" --arg status "$2" --arg stage "$3" --argjson exit "$4" \
    --argjson seconds "$5" --arg note "${6:-}" --arg log "logs/$1.$3.log" \
    '{tool:$tool,status:$status,stage:$stage,exit:$exit,seconds:$seconds,log:$log}
     + (if $note == "" then {} else {note:$note} end)' >> "$OUT/status.jsonl"
}

# run STAGE-LOG COMMAND...: output to the log only; the exit status is returned
run_logged() { local log=$1; shift; { echo "+ $*"; "$@"; } >> "$log" 2>&1; }

# ---- freshbench and the sample's corpus files --------------------------------
export CARGO_TARGET_DIR="$CACHE/target/freshbench"
say "building freshbench"
if ! run_logged "$logs/freshbench.build.log" cargo build --release --locked -p freshbench; then
  echo "freshbench did not build; see logs/freshbench.build.log" >&2; exit 1
fi
FB="$CARGO_TARGET_DIR/release/freshbench"
unset CARGO_TARGET_DIR
say "fetching and checking the sample's corpus files"
if ! run_logged "$logs/corpus.log" ci/fetch_sample_corpus.sh "$FB" "$CACHE/data/m1"; then
  echo "the sample's corpus files could not be fetched or checked; see logs/corpus.log" >&2; exit 1
fi
tail -1 "$logs/corpus.log"
# a resumed run keeps the root and the other tools' outputs in it
if [ -z "$FB_RESUME" ]; then
  "$FB" sample prepare "$CACHE/data/m1" --sample corpus/m1/sample.jsonl --out "$OUT/root" || exit 1
fi
R="$OUT/root"

# ---- build: evaluate.yml's build job, per tool --------------------------------
# A built tool is kept under /cache/bins/<dir> with the key of the build job's
# cache (a hash of ci/pins.env, plus the adapter's sources for ghidra-rs).
B="$CACHE/bins"
key_of() { cat "$@" | sha256sum | cut -d' ' -f1; }
fresh() { [ -f "$B/$1/.fb-key" ] && [ "$(cat "$B/$1/.fb-key")" = "$2" ]; }
stamp() { echo "$2" > "$B/$1/.fb-key"; }
checkout() {  # DIR REPO SHA: a clean checkout of one commit, kept between runs
  if [ "$(git -C "$1" rev-parse HEAD 2>/dev/null)" != "$3" ]; then
    rm -rf "$1"; git init -q "$1" && ci/retry.sh git -C "$1" fetch -q --depth 1 "$2" "$3" \
      && git -C "$1" checkout -q FETCH_HEAD
  fi
}

build_fission() {
  local k; k=$(echo "$FISSION_SHA" | sha256sum | cut -d' ' -f1)
  fresh fission-bin "$k" && return 0
  local s="$CACHE/src/fission"
  checkout "$s" "$FISSION_REPO" "$FISSION_SHA" || return 1
  (cd "$s" && cargo build -p fission-cli --release --locked) || return 1
  rm -rf "$B/fission-bin"; mkdir -p "$B/fission-bin"
  cp "$s/target/release/fission_cli" "$B/fission-bin/" && cp -r "$s/utils" "$B/fission-bin/utils" \
    && stamp fission-bin "$k"
}
build_unlace() {
  local k; k=$(key_of ci/pins.env)
  fresh unlace-bin "$k" && return 0
  local s="$CACHE/src/unlace"
  checkout "$s" "$UNLACE_REPO" "$UNLACE_SHA" || return 1
  (cd "$s" && cargo build --release --locked -p unlace-cli) || return 1
  rm -rf "$B/unlace-bin"; mkdir -p "$B/unlace-bin"
  cp "$s/target/release/unlace" "$B/unlace-bin/" && cp -r "$s/specs" "$B/unlace-bin/specs" \
    && stamp unlace-bin "$k"
}
build_ghidra_rs() {
  local k; k=$(key_of ci/pins.env adapters/ghidra-rs/Cargo.toml adapters/ghidra-rs/Cargo.lock \
    $(find adapters/ghidra-rs/src -type f | LC_ALL=C sort))
  fresh ghidra-rs-bin "$k" && return 0
  # the lock file must carry exactly the pinned crate
  local lock=adapters/ghidra-rs/Cargo.lock
  grep -A3 '^name = "ghidra-decompiler"$' "$lock" | grep -qx "version = \"$GHIDRA_RS_VERSION\"" || return 1
  grep -A3 '^name = "ghidra-decompiler"$' "$lock" | grep -qx "checksum = \"$GHIDRA_RS_CRATE_SHA256\"" || return 1
  # the checkout is read-only: the target directory is in the cache
  CARGO_TARGET_DIR="$CACHE/target/ghidra-rs" \
    cargo build --release --locked --manifest-path adapters/ghidra-rs/Cargo.toml || return 1
  rm -rf "$B/ghidra-rs-bin"; mkdir -p "$B/ghidra-rs-bin"
  cp "$CACHE/target/ghidra-rs/release/freshbench-ghidra-rs" "$B/ghidra-rs-bin/" && stamp ghidra-rs-bin "$k"
}
build_r2sleigh() {
  local k; k=$(key_of ci/pins.env)
  fresh r2sleigh-bin "$k" && return 0
  local s="$CACHE/src/r2sleigh"
  checkout "$s" "$R2SLEIGH_REPO" "$R2SLEIGH_SHA" || return 1
  # the toolchain r2sleigh pins in its rust-toolchain.toml
  (cd "$s" && { rustup show active-toolchain || "$SRC/ci/retry.sh" rustup toolchain install; }) || return 1
  rm -rf "$B/r2sleigh-bin"
  ci/r2sleigh_build.sh "$s" "$B/r2sleigh-bin" && stamp r2sleigh-bin "$k"
}
build_r2dec() {
  local k; k=$(key_of ci/pins.env)
  fresh r2dec-bin "$k" && return 0
  local w="$CACHE/src/r2dec"; rm -rf "$w"; mkdir -p "$w"
  (
    set -e; cd "$w"
    curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o radare2.deb "$RADARE2_DEB_URL" && echo "$RADARE2_DEB_SHA256  radare2.deb" | sha256sum -c -
    curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o radare2-dev.deb "$RADARE2_DEV_DEB_URL" && echo "$RADARE2_DEV_DEB_SHA256  radare2-dev.deb" | sha256sum -c -
    curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o r2dec-src.zip "$R2DEC_SRC_URL" && echo "$R2DEC_SRC_SHA256  r2dec-src.zip" | sha256sum -c -
    sudo apt-get install -y -q ./radare2.deb ./radare2-dev.deb meson ninja-build pkg-config
    mkdir r2dsrc && unzip -q r2dec-src.zip -d r2dsrc
    # QuickJS is vendored in the zip: no download during the build
    (cd r2dsrc && meson setup build --buildtype=release --wrap-mode=nodownload && ninja -C build)
  ) || return 1
  rm -rf "$B/r2dec-bin"; mkdir -p "$B/r2dec-bin"
  cp "$w/r2dsrc/build/libcore_pdd.so" "$B/r2dec-bin/" && stamp r2dec-bin "$k" && rm -rf "$w"
}
build_revng() {
  local k; k=$(key_of ci/pins.env)
  fresh revng-dist "$k" && return 0
  rm -rf "$B/revng-dist"; mkdir -p "$B/revng-dist"
  curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o "$B/revng-dist/revng.tar.xz" "$REVNG_URL" || return 1
  echo "$REVNG_SHA256  $B/revng-dist/revng.tar.xz" | sha256sum -c - && stamp revng-dist "$k"
}
build() {
  case "$1" in
    fission) build_fission;; unlace) build_unlace;; ghidra-rs) build_ghidra_rs;;
    r2sleigh) build_r2sleigh;; r2dec) build_r2dec;; revng) build_revng;;
    *) echo "no build step: $1 is installed by ci/setup_tool.sh";;
  esac
}

# ---- setup: ci/setup_tool.sh with a runner's variables ------------------------
# RUNNER_TEMP is a fresh directory per tool, as on a runner, holding bins/ and
# revng-dist/ as the run job downloads them (hard links: setup_tool.sh deletes
# rev.ng's archive once unpacked). GITHUB_ENV is a file, read back line by line
# (FB_ADAPTER holds spaces).
setup() {
  local t=$1 rt="$CACHE/rt/$1"
  rm -rf "$rt"; mkdir -p "$rt/bins"
  local d; for d in "$B"/*-bin; do [ -d "$d" ] && ln -s "$d" "$rt/bins/"; done
  if [ "$t" = revng ]; then mkdir -p "$rt/revng-dist" && ln "$B/revng-dist/revng.tar.xz" "$rt/revng-dist/" || return 1; fi
  # setup-python's interpreter, fresh for each job: a venv of the pinned Python
  uv venv -q --seed --python /usr/local/bin/python-pinned "$rt/venv" || return 1
  : > "$rt/github_env"
  ( export RUNNER_TEMP="$rt" GITHUB_ENV="$rt/github_env" PATH="$rt/venv/bin:$PATH" PIP_CACHE_DIR="$CACHE/pip"
    ci/setup_tool.sh "$t" ) || return 1
  # setup_tool.sh records no environment for fission (built in)
  [ "$t" = fission ] && return 0
  [ -s "$rt/tool-env.txt" ] || { echo "setup_tool.sh wrote no tool-env.txt"; return 1; }
  cat "$rt/tool-env.txt"
}
load_env() {  # the GITHUB_ENV file of setup into this shell
  local line
  while IFS= read -r line || [ -n "$line" ]; do
    [[ "$line" =~ ^([A-Za-z_][A-Za-z0-9_]*)=(.*)$ ]] || { echo "unreadable GITHUB_ENV line: $line" >&2; return 1; }
    export "${BASH_REMATCH[1]}=${BASH_REMATCH[2]}"
  done < "$1"
}

# ---- decompile and rescore ---------------------------------------------------
jobs_for() {
  local j
  if [ -n "${FB_JOBS:-}" ]; then j=$FB_JOBS
  else case "$1" in manifold) j=1;; ghidra|angr|revng) j=3;; fission|unlace) j=2;; *) j=4;; esac; fi
  [ "$j" -gt "$ncpu" ] && j=$ncpu
  echo "$j"
}
decompile() {
  local t=$1 j; j=$(jobs_for "$t")
  local deadline=()
  if [ -n "${FB_TOOL_DEADLINE_MIN:-}" ]; then deadline=(--deadline "$(( $(date +%s) + FB_TOOL_DEADLINE_MIN * 60 ))"); fi
  if [ "$t" = fission ]; then
    "$FB" decompile "$R" --jobs "$j" "${deadline[@]}" --tool fission \
      --fission-cli "$B/fission-bin/fission_cli" --resource-root "$B/fission-bin/utils"
  else
    # word-split like the run job's `--adapter $FB_ADAPTER`
    # shellcheck disable=SC2086
    "$FB" decompile "$R" --jobs "$j" "${deadline[@]}" --tool "$t" --adapter $FB_ADAPTER
  fi
}

# ---- every tool ---------------------------------------------------------------
apt_ready=""
for t in "${tools[@]}"; do
  t0=$(date +%s); stage=""; rc=0
  # a tool run again replaces everything of its earlier run
  rm -rf "$OUT/root/results/$t" "$OUT/rows/$t.jsonl" "$logs/$t".*.log
  if [ -f "$OUT/status.jsonl" ]; then
    jq -c --arg t "$t" 'select(.tool != $t)' "$OUT/status.jsonl" > "$OUT/status.tmp" && mv "$OUT/status.tmp" "$OUT/status.jsonl"
  fi
  # a runner has package lists; the image does not keep them (setup_tool.sh and r2dec's build use apt)
  if [ -z "$apt_ready" ] && [[ "$t" =~ ^(r2dec)$ ]]; then apt-get update -q >> "$logs/apt.log" 2>&1; apt_ready=1; fi
  for stage in build setup decompile rescore; do
    say "$t: $stage"
    log="$logs/$t.$stage.log"
    case "$stage" in
      build) run_logged "$log" build "$t"; rc=$?;;
      setup) run_logged "$log" setup "$t"; rc=$?
             # every tool but fission (built in) must have its adapter command
             if [ $rc = 0 ] && [ "$t" != fission ]; then
               ( unset FB_ADAPTER; load_env "$CACHE/rt/$t/github_env" && env | grep -E '^FB_ADAPTER=.' ) >> "$log" 2>&1 || rc=1
             fi;;
      decompile) ( load_env "$CACHE/rt/$t/github_env" && export PATH="$CACHE/rt/$t/venv/bin:$PATH" \
                   && run_logged "$log" decompile "$t" ); rc=$?;;
      rescore) run_logged "$log" "$FB" rescore "$R" --tool "$t" --out "$OUT/rows/$t.jsonl"; rc=$?;;
    esac
    [ $rc = 0 ] || break
  done
  # a tool that produced output for no function at all did not run (Ghidra
  # without a JVM it accepts failed every call): failed, not a row of zeros
  if [ $rc = 0 ] && [ "$(jq -s 'map(select(.code_sha256 != null)) | length' "$OUT/rows/$t.jsonl")" = 0 ]; then
    stage=decompile rc=3 log="$logs/$t.decompile.log"
    { echo "no function of the sample has an output; the first errors:"
      find "$R/results/$t" -name records.jsonl.gz -exec zcat {} + 2>/dev/null \
        | jq -r 'select(.error != null) | .error' | head -c 2000; echo; } >> "$log"
  fi
  secs=$(( $(date +%s) - t0 ))
  if [ $rc = 0 ]; then
    record "$t" ok done 0 "$secs"; say "$t: ok ($((secs / 60)) min)"
  else
    # no rows beside the complete tools' from a tool that did not finish
    rm -f "$OUT/rows/$t.jsonl"
    record "$t" failed "$stage" "$rc" "$secs"; say "$t: FAILED at $stage (exit $rc; logs/$t.$stage.log)"
    tail -5 "$log" | sed 's/^/    /'
  fi
  # rev.ng unpacks 4 GB, Ghidra 1 GB: a runner's temp goes with its job
  rm -rf "$CACHE/rt/$t"
done

# ---- report -------------------------------------------------------------------
jq -s . "$OUT/status.jsonl" > "$OUT/status.json"
notes=(--note "Decompile tools run on the sample in one Docker container (ci/sample_docker), one after another, on the same sample root: not a CI run, no outputs reused from earlier runs, and no 14 GB memory cap per tool.")
# registered decompile tools this work directory has no run of, and why
while IFS=$'\t' read -r t sweep; do
  why="not named for this run"; [ "$sweep" = false ] && why='"sweep": false in ci/tools.json, left out as in sweeps'
  notes+=(--note "NOT RUN: $t ($why). It has no rows on this page.")
done < <(jq -r --slurpfile st "$OUT/status.json" 'to_entries[] | select(.value.decompile != false)
  | select(.key as $k | $st[0] | map(.tool) | index($k) | not) | [.key, (.value.sweep != false | tostring)] | @tsv' ci/tools.json)
while IFS=$'\t' read -r t stage rc secs; do
  notes+=(--note "FAILED: $t, at $stage (exit $rc after $((secs / 60)) min; logs/$t.$stage.log). It has no rows on this page.")
done < <(jq -r '.[] | select(.status == "failed") | [.tool, .stage, .exit, .seconds] | @tsv' "$OUT/status.json")
say "sample report"
"$FB" sample report "$OUT" --sample corpus/m1/sample.jsonl "${notes[@]}" 2>&1 | tee "$logs/report.log"
report_rc=${PIPESTATUS[0]}

{
  echo "# Sample set, decompile tools in Docker"
  echo
  echo "Sample numbers of a local run, not the published sample ranking. $(head -1 corpus/m1/sample.jsonl | jq -r '.sample_set | "\(.rule): \(.rows) rows, \(.binaries) binaries"')."
  echo
  echo "| tool | status | stage | exit | minutes | rows | log |"
  echo "|---|---|---|---|---|---|---|"
  # fields split on \x1f: `read` would merge the empty stage of a tool that ran with a tab
  jq -r '.[] | [.tool, (if .status == "ok" then "ok" else "**failed**" end),
        (if .status == "ok" then "" else .stage end), (.exit|tostring), ((.seconds / 60 | floor)|tostring), .log] | join("\u001f")' \
    "$OUT/status.json" | while IFS=$'\x1f' read -r t s st e m l; do
      n=""; [ -f "$OUT/rows/$t.jsonl" ] && n=$(wc -l < "$OUT/rows/$t.jsonl")
      [ "$s" = ok ] && l=""
      echo "| $t | $s | $st | $e | $m | $n | $l |"
    done
  echo
  for n in "${notes[@]}"; do case "$n" in "NOT RUN: "*) echo "- $n";; esac; done
  echo
  if [ "$report_rc" = 0 ]; then echo "Report: report/index.html (summary in logs/report.log)."
  else echo "No report: \`freshbench sample report\` failed (exit $report_rc; logs/report.log)."; fi
} > "$OUT/STATUS.md"
cat "$OUT/STATUS.md"

if [ -n "${FB_HOST_UID:-}" ]; then chown -R "$FB_HOST_UID:${FB_HOST_GID:-$FB_HOST_UID}" "$OUT"; fi
# exit 0 only when every tool ran and the report was written
[ "$report_rc" = 0 ] && ! jq -e 'any(.[]; .status != "ok")' "$OUT/status.json" >/dev/null
}
main "$@"; exit
