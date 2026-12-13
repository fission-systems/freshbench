# Developer tasks

`cargo xtask` is a developer-only Rust CLI, not a new benchmark engine. It
delegates to the existing Cargo packages and Python modules without changing
scoring definitions, tool pins, corpus manifests, or publication policy.
The workspace uses the existing locked dependencies; the xtask crate is not
published to crates.io. Run from a FreshBench checkout with Rust 1.90 or later,
Python 3, and PyYAML. Relative data paths are resolved from the repository root,
even if invoked from a subdirectory.

## Development and CI

```sh
cargo xtask --help
cargo xtask doctor
cargo xtask check
cargo xtask test
cargo xtask ci --jobs 2
```

- `doctor`: checks core command availability, Python and PyYAML; optional
  tooling (GitHub CLI, clang, lld, llvm-strip, radare2, actionlint) is reported
  without installing it. This is not a version/pin or corpus qualification.
- `check`: formatting and clippy for FreshBench (default and Sentry) and xtask.
- `test`: Cargo tests for FreshBench and xtask, plus Python unittest discovery
  in `ci/`.
- `ci`: checks and tests, plus Sentry tests, release tests for vendored
  rust-joern, ghidra-rs adapter tests and the GCC ELF E2E marker on Linux.
  The Linux E2E gate is omitted on other platforms. This is a local subset,
  not a substitute for GitHub's pinned runner, setup steps, MSRV, or other
  workflow gates. Existing CI checks remain authoritative.

Local Cargo builds and test threads are capped at four by default; adjust
`--jobs` from 1 to 4. Commands are sequential and failures stop the task.
The Cargo alias itself can compile the xtask crate (also at most four jobs).

## Plans for humans and agents

```sh
cargo xtask --dry-run check
cargo xtask --dry-run --json truth build data/m1 pack --manifest corpus/m1/manifest.jsonl.gz
cargo xtask --dry-run --json bench sweep --corpus m1
```

Dry runs do not start the planned subprocesses, download corpus data, build
truth, or create results. Cargo may compile xtask itself. A dry-run is an
argv plan, not validation of the underlying inputs. The machine-readable
plan schema v1 contains `schema_version`, `cwd`, `jobs`, and a `steps` array
(`program`, `args`, `optional`, `required_output`, `new_output`). Each argument is a
separate literal string; no shell is used. Normal executions retain the
delegated command's native output on stdout, with diagnostic messages on
stderr, and exit nonzero on a required command failure. `--json` is plan-only
and requires `--dry-run`.

## Corpus and Ground Truth Pack

```sh
cargo xtask corpus verify data/m1 corpus/m1/manifest.jsonl.gz
cargo xtask truth build data/m1 pack --manifest corpus/m1/manifest.jsonl.gz --jobs 4
cargo xtask truth verify pack --manifest corpus/m1/manifest.jsonl.gz --corpus data/m1
```

These delegate to the release scorer's manifest and truth commands. The
build requires a manifest and a new output location. Optional `--builds`
selects a partial artifact; it is not a corpus-wide qualification.
For published pinned truth, pass the independently reviewed `--digest`
to `truth verify`. The scorer retains all verification and identity rules.

## Static benchmark and performance

```sh
# Prepared local M1 sample inputs and installed tool/adapter required.
cargo xtask bench smoke data/m1 --tool kuna --work sample-run --jobs 2 -- python3 adapters/kuna/run
# Show available arguments before executing, especially for external tools.
cargo xtask bench smoke --help

# Full matrix planning (read-only; never dispatches GitHub Actions).
cargo xtask bench sweep --corpus m1
cargo xtask bench sweep --corpus m1 --tools kuna,angr --total-parallel 40

# Compare already archived, reviewed full internal off/auto sweep evidence.
cargo xtask perf ab --corpus m1 --baseline off.json --candidate auto.json \
  --baseline-environment off-env.json --candidate-environment auto-env.json \
  --out comparison.json

cargo xtask perf profile cold.log warm.log --median
cargo xtask perf measure --help
```

`bench smoke` uses the scorer's existing pinned sample run, not a full corpus
and not a ranking. A new `--work` directory is required (existing output is refused). Adapter argv is passed after `--`; use the actual command
and installed dependencies for the selected registered tool (e.g. `KUNA_BIN` for Kuna). Fission's
existing `--fission-cli` and `--resource-root` options are also supported.
No corpus binary is executed.

`bench sweep` runs `ci.sweep_plan` locally. Its native output is the computed
JSON matrix, not scores. `--total-parallel` caps the proposed remote jobs
at 40; a limit below the number of dispatch slices may be refused by the
planner. The explicit internal-only remote interface is described below;
publication and output reuse are never enabled by xtask.

`perf measure` delegates local scorer A/B measurements to
`ci.performance_qualify` with job counts 1 and the selected local cap
(or 1 alone), with explicit scorer binaries, commits, dataset revision,
tool, language, and new output directory. Pass both `--manifest` and
`--manifest-digest` for pinned measurements; `--diagnostic` is a separate,
non-qualification mode. Optional `--truth` and `--truth-digest` must go
together; `--truth-cache` requires them. See the command's help for
repeats, budget, timeout and evidence parameters. The script verifies
parity and provenance; xtask does not reinterpret the result.

`perf ab` delegates to `ci.production_sweep compare --mode-comparison`;
it compares existing archives, never schedules jobs, and does not turn a
blocked or incomplete result into a qualified measurement.
`perf profile` delegates to `ci.profile_summary`.

## Language readiness and leaderboard gate

```sh
cargo xtask qualify --out language-readiness.json
cargo xtask leaderboard verify -- --help
```

`qualify` runs the registered corpus/language readiness inventory using
`ci.production_languages`; it does not qualify a new language, fetch raw
pilots, or change the registry. Unsupported languages remain unsupported.
`leaderboard verify` forwards the existing gate's required population,
manifest, metadata, rows, provenance and sweep evidence options after
`--`. It only evaluates the gate. Neither command publishes a leaderboard.

Large or officially ranked evaluations still require pinned inputs,
independent evidence and the existing GitHub workflows. See
[AGENTS.md](../AGENTS.md) for the benchmark invariants.

## Remote internal evaluation operations

The existing authenticated GitHub CLI is required for live requests. The
repository is fixed to `fission-systems/freshbench`. No command dispatches a
publishable sweep, enables output reuse, or invokes Pages. The command after
the first `--` is the remote subcommand; outer `--dry-run --json` only prints argv.

```sh
# Preview one internal project/tool/build job.
cargo xtask remote -- smoke --corpus m1 --project i-rinat__apulse \
  --arch x86_64 --build gcc-O0 --tool kuna --truth-mode auto

# Preview an internal full-matrix qualification sweep without dispatching.
cargo xtask remote -- dispatch --corpus m1 --truth-mode auto
cargo xtask remote -- estimate --corpus m1 --truth-mode off
# Selected tools are also internal (not qualification).
cargo xtask remote -- dispatch --corpus m1 --tools kuna angr

# Live read-only status.
cargo xtask remote -- status --run 48480560393
cargo xtask remote -- sweep-status --sweep SHA9-DISPATCH_RUN_ID
```

Preview returns workflow argv, pinned corpus revision and job counts.
Review scope, selected tools, parallel limit, mode and cost with the owner.
To execute a confirmed preview, add `--execute --expected-sha FULL_MAIN_SHA`;
for a sweep also add `--accept-jobs EXACT_MATRIX_JOB_COUNT`. Clean local HEAD,
remote main and expected SHA must agree. No active evaluate or sweep run may
exist. Since main and activity can change between check and dispatch, verify
the returned run's SHA; this preflight is not a distributed lock. Never
automatically retry an ambiguous dispatch response.

Runner-minute estimates include the dispatcher, build, truth preparation
(auto decompile only) and matrix jobs. Without history, only counts are
known. Pass `--history ARCHIVE_DIR` to estimate or dispatch for a complete
internal qualification with the same corpus and mode, no reuse, and
first-attempt success. The canonical audit checks the history; matrix jobs
and whole slices are matched to observed durations. Missing jobs are unknown;
the total is emitted only with complete coverage. This is a historical
proxy, not guaranteed current performance, billable minutes, cost or wall time.

### Resume and collect

```sh
cargo xtask remote -- resume --sweep SHA9-DISPATCH_RUN_ID
cargo xtask remote -- resume --sweep SHA9-DISPATCH_RUN_ID --run FAILED_RUN_ID
# Append --execute only after approval of the selected retry.

cargo xtask remote -- collect --sweep SHA9-DISPATCH_RUN_ID \
  --out archive --metadata-only
cargo xtask remote -- collect --sweep SHA9-DISPATCH_RUN_ID \
  --out archive-with-results --max-bytes 100000000
```

The canonical manifest is fetched from its main dispatch and verified by
`ci.fetch_artifacts`. Evaluate runs must belong to its internal tag and SHA.
A retry is limited to one failed/cancelled first-attempt run after all
listed runs finish; it uses GitHub's failed-job rerun, preserving successful
jobs. Qualification sweeps cannot be retried because they require first-attempt
evidence. Expired dependencies or known immutable artifact name collisions
block retry. If the dispatcher failed without a verifiable complete manifest,
do not redispatch blindly; this interface cannot resume it.

Collection requires completed runs and a new directory. `ci.archive_sweep`
records metadata for current attempts; one supported retry additionally stores
both attempt listings under `attempts/` and overlays jobs by name for
artifact checks. Result collection checks artifact
identity and full compressed-size ceiling before downloading; the existing
range reader skips decompiled text (`*records.jsonl.gz`) while preserving
rows and provenance. Partial/failed runs remain partial. A failed download
leaves the collection marker partial; use a new output location when retrying.
No result file is published.

See [production performance qualification](production-performance-qualification.md)
for reviewed full A/B procedures.
