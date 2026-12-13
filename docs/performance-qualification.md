# Internal performance qualification (issue #94)

The comparison is a **diagnostic, never a leaderboard**. It does not run corpus
binaries, invoke a decompiler, change a corpus, dispatch a sweep, or publish
results. Performance is secondary to exact preservation of the scored rows.

## Repeatable scorer qualification

Build the two pinned commits in separate checkouts with identical Rust/compiler
versions and Cargo release settings. Copy the two scorer executables to separate
paths before rebuilding. Record their full commit SHAs; the driver hashes the
executables, but the operator is responsible for building each from that commit.
Use one quiet machine, the same fixed GED budget and the same inputs for both.

The existing synthetic profile workload (see [baseline](performance-baseline.md))
can be created once in the candidate checkout:

```bash
FRESHBENCH_WORKLOAD_DIR=/tmp/fb-small FB_WL_BUILDS=1 FB_WL_PROJECTS=1 \
  FB_WL_FUNCS=60 FB_WL_PER_TU=10 \
  cargo test --locked --release -p freshbench generate_profile_workload -- --ignored

python -m ci.performance_qualify \
  --root /tmp/fb-small --out /tmp/fb-small-qualification \
  --baseline /tmp/freshbench-base --candidate /tmp/freshbench-head \
  --base-commit "$BASE_SHA" --head-commit "$HEAD_SHA" \
  --revision synthetic-profile-small --language c --tool t --diagnostic \
  --jobs 1 4 --repeats 3
```

The manual `performance-qualify.yml` workflow builds both revisions on one
runner and runs this experiment with small, medium or large synthetic C inputs.
It is not part of automatic heavy benchmarking and does not use a decompiler.
The cheap driver tests run in the existing PR test gate.

For real prepared corpus qualification, replace `--diagnostic` with
`--manifest corpus/<id>/manifest.jsonl.gz --manifest-digest <reviewed pin>`;
set the actual corpus revision and registered tool. Materialize the exact
frozen corpus, including its recorded decompiler outputs under `results/`,
before running. The driver verifies all manifest file hashes/sizes against the
external uncompressed manifest digest; the separate results tree is included
in the input-tree snapshot. Unlisted corpus files are rejected. The manifest
must describe the whole supplied corpus, not a subset of another corpus.
The population is independently derived from the prepared truth manifests.
If using a synthetic or otherwise unpinned workload, `--diagnostic` is required.
No corpus is executed.

For a candidate truth-pack comparison, also provide
`--truth /path/to/pack --truth-digest <reviewed header digest>`. The candidate
runs its own `truth verify` before measurement and then an extra uncached
scoring pass against that artifact. Do not reuse a pack made by another
scorer or an incompatible pack schema. The input/pack fingerprints are
checked again at the end.

Each language (C, C++, Go, Rust) and tool gets a separate report; do not pool
them. A language that the chosen scorer cannot score, a missing corpus, or
an unavailable independently pinned truth pack is **blocked**, not qualified.
Go/Rust diagnostic pilot commands are not the ordinary `rescore` path; use
this driver for them only after the ordinary production scorer is supported
on both revisions with a common frozen workload.

## What is checked and measured

For each requested Rayon thread count and repetition:

* Alternate baseline/candidate ordering; each gets uncached, empty persisted
  cache, and warm persisted cache runs. Warm must have zero new whole-row
  cache misses. Repetitions never reuse each other's caches.
* Every expected truth key must occur exactly once, with one tool, language
  and scorer/budget. Compare all serialized fields (including failure
  classifications, statuses, evidence, types, tags, GED method/exactness/
  bounds, and future added fields). Only the top-level scorer ID is
  accounted for across revisions; require literal byte equality within
  each revision across cache, truth, repetition and thread count.
* Reject mixed/duplicate/missing rows, changes in input or executable hashes,
  non-release builds, missing profile metadata, mismatched CPU/toolchain
  environment, and workloads with no successful scored row. Do not change
  the normal publication gate to permit mixed scorers.
* Record process wall/CPU time, external wall time, process peak RSS, rows/s,
  whole-row cache hits/misses/rate, cache file size (including the GED
  sidecar), and the original phase/aggregate profile for each run. The
  summary gives medians and baseline/candidate ratios grouped by mode and
  thread count. GED-specific hit rate is not exposed by the scorer yet.
* Save `qualification.json` (including failure status on a mismatch), raw rows,
  profile JSONL and command logs in a new output directory outside the inputs.
  The report is marked internal and non-publishable; keep it out of official
  evaluate artifacts and the leaderboard run list.

A passing qualification is a correctness/parity gate, **not** a claim of
speedup. Report regressions, noise and cache I/O honestly. The operating
system page cache is not flushed: "cold" refers to scorer cache state.
CPU and RSS are the profiler's process totals, not adapter/job totals.
Inspect load average and per-stage CPU with `ci/profile_summary.py`.
Synthetic fixtures do not establish real-corpus performance.

## Beyond scorer throughput

* Artifact download (#176): in that PR's checkout, compare the two fetcher
  scripts using `python -m ci.bench_fetch_artifacts --baseline /tmp/fetch_artifacts_before.py --layout dense`
  and repeat with `--layout sparse`. The local ZIP fixture checks independent
  selected-file hashes, byte counts, HTTP requests, CPU and wall time. It is
  not a Hugging Face or GitHub network measurement.
* Runner scheduling (#182): the tests compare predicted matrix makespan
  against exhaustive feasible allocations and confirm identical job
  population. Historical weights are estimates. Actual full-sweep
  makespan and runner-minutes need completed, comparable runs on the same
  corpus and tool pins; predicted savings are not measured savings. No new
  official sweep is started here.
* Manifest-pinned cold/warm/Truth Pack tests must be performed separately on
  actual C, C++, Go and Rust corpora when available. Tool execution and
  publication throughput, cache corruption and cross-machine reproducibility
  need separate evidence; do not infer them from this diagnostic report.

## Local diagnostic evidence (2026-12-10)

Not a corpus or sweep qualification. AMD EPYC 9V74, Linux x86-64, nine
available cores, 10 GB memory, rustc 1.100.1, identical Cargo.lock for both
release binaries. Load average was 11.8–16.6 (above the available core count);
treat wall times as observations, not quiet-run throughput estimates.
CPU time is the more useful comparison.

Baseline: `57988b46570b16643585d3eaf61a4386357abe66`.
Candidate: tree `be696d7b97b7a258ed3432b3618be5328ff62f9c` (local commit
`e6eb9449287071fc18d60aeae1ea2e9a1541e435`, identical tree of remote commit
`53a3dbb3d6d2bd5d455bb1de07dc7776f0816e13`).
Small C fixture, 60 scored targets; input snapshot
`c369878d1e9e653f9d8ed2f6aa3dd264bbef8271e2b3a550ac2bf961ce456e34`.
All 36 rescore executions passed; the same normalized row digest
`ddf1ce30a817c2c1944e566e70266dff064c88bde34973c6a1d7a2ab1aa856d9`
was produced on both revisions. Within each revision the raw rows were
byte-identical across modes, repeats and threads.

Three repetitions, medians (seconds and process peak RSS in KiB):

| Jobs | Cache mode | Base CPU | Head CPU | CPU speedup | Base wall | Head wall | Base RSS | Head RSS |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | uncached | 2.664 | 0.485 | 5.49x | 2.836 | 0.486 | 15872 | 16216 |
| 1 | cold persisted | 2.888 | 0.489 | 5.91x | 2.915 | 0.488 | 15980 | 16208 |
| 1 | warm persisted | 0.062 | 0.047 | 1.33x | 0.062 | 0.047 | 16148 | 16136 |
| 4 | uncached | 2.590 | 0.490 | 5.28x | 0.853 | 0.267 | 25460 | 25504 |
| 4 | cold persisted | 2.957 | 0.502 | 5.89x | 0.972 | 0.269 | 25652 | 25440 |
| 4 | warm persisted | 0.058 | 0.058 | 1.00x | 0.023 | 0.020 | 24412 | 24556 |

Warm row-cache hits: 60/60, zero misses, on both versions. Persisted cache
size increased from 41,025 to 45,060 bytes including the GED sidecar.
The synthetic shape repeats graph pairs and therefore may favor the GED
cache; the observed CPU reduction does not establish a real-corpus speedup.
No meaningful RSS reduction or 4-thread warm CPU speedup was observed.

A second experiment (one repetition at one and four threads, 14 complete
rescore runs) built a diagnostic Truth Pack, verified it against the input
corpus and passed the same row parity gate with the pack enabled. The pack
digest was `cb6675798be727a7868caf720c08a336e36daed9708cdb9066a4b3b1cd8f7254`
(only the generated synthetic fixture; **not** an official pin). Incorrect
digest and malformed GED sidecar were rejected. Reusing the 200,000-budget
cache at budget 1 produced zero row-cache hits and the same bytes as an
uncached budget-1 run.

Separate local artifact test (#176), three repetitions, fixed 5 ms per
HTTP blob request, independent selected-file hashes exact in both versions:

| Layout | Base requests | Head requests | Base fetched bytes | Head fetched bytes | Base wall s | Head wall s |
|---|---:|---:|---:|---:|---:|---:|
| dense | 258 | 4 | 1455780 | 1079462 | 1.6228 | 0.0353 |
| sparse | 258 | 240 | 1454226 | 1248544 | 1.5933 | 1.4748 |

Real frozen C/C++ inputs, production Go/Rust scorer support on both sides,
medium/large workload repetitions, and real sweep/runner-minute comparisons
are still outstanding. No official benchmark run or publication was initiated.
