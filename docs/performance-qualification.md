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
