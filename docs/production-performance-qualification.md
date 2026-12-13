# Production performance qualification

This is an internal, read-only qualification path built on
[performance qualification](performance-qualification.md). It never changes an
official corpus, a leaderboard, or the score definition. No benchmark target
is executed. A synthetic fixture, a single build/project, a complete
single-tool corpus and a completed full sweep are different evidence scopes.

## 1. Manifest-pinned production workload

Stage either one or more complete build/project units or every file in a
registered corpus. The pinned manifest establishes the population; no targets
are selected by tool success. Files are checked against the frozen parent's
size and SHA-256, the derived manifest contains unchanged parent records, and
an independent replay checks the scope before scoring. For a full corpus the
original manifest is preserved. The byte cap accounts for pinned payloads,
not caches, outputs or disk space. Use a fresh output directory. For large
corpora prefer an existing local copy to per-file HTTP downloads.

```bash
python -m ci.production_qualify stage --corpus m1 \
  --unit gcc-O0/i-rinat__apulse --fetch --max-bytes 200000000 \
  --out /tmp/production-m1

# Alternative: full corpus, with a pre-existing pinned local data tree.
python -m ci.production_qualify stage --corpus m1 --all \
  --source-dir /path/to/m1/data --max-bytes "$REVIEWED_BYTE_CAP" \
  --out /tmp/production-m1-full
```

Run a pinned registered adapter once, at the ordinary tool timeouts and
against the stripped binaries; use the resulting records for *both* scorer
revisions. Record and verify the tool pin independently. This separates
scoring speed from decompiler speed. Example with the Kuna release in
`ci/pins.env` (set KUNA_BIN to its verified executable):

```bash
"$CANDIDATE" decompile /tmp/production-m1/data --tool kuna --jobs 1 \
  --adapter "$PWD/adapters/kuna/run"
"$CANDIDATE" truth build /tmp/production-m1/data /tmp/production-m1-pack \
  --manifest /tmp/production-m1/manifest.jsonl.gz --jobs 4
python -m ci.production_qualify run --corpus m1 \
  --staged /tmp/production-m1 --baseline "$BASELINE" --candidate "$CANDIDATE" \
  --base-commit "$BASE_SHA" --head-commit "$HEAD_SHA" --tool kuna \
  --truth /tmp/production-m1-pack --truth-digest "$PACK_DIGEST" \
  --jobs 1 4 --repeats 3 --budget 200000 --out /tmp/production-m1-ab
```

Use release executables built from the stated revisions, with telemetry
disabled. The existing comparison checks every truth row, including failed
and missing output, exact GED fields, metric values, deterministic raw rows
within a scorer, cache hits and the immutable inputs. It captures CPU, wall
time and peak RSS. The truth-pack digest in this example is a local diagnostic
pin, not a new official corpus. Repeat the protocol per tool and per
registered corpus; never combine the languages' denominators. A subset
report is explicitly marked `production_subset`, even when all its rows
pass. A full single-tool run does not qualify the full sweep.

## 2. Full-sweep evidence

Archive the sweep manifest and its evaluate workflow runs (all IDs listed in
the manifest). `runs.json` is an array of GitHub workflow-run objects
including `id`, `display_title`, `head_sha`, `status`, `conclusion`
and `run_attempt`. For each run archive the full jobs API response in
`jobs/<run-id>.json`, combining all pages with the original total_count.
Archive `ci/tools.json` at that sweep's exact commit as `tools.json`.
The audit replays the registered default plan, including all architectures,
both tracks and sharding. Non-default splits need separate review; equal
partial plans do not qualify. Missing jobs, cancelled/failed jobs, retry
history, duplicates and changed populations fail closed. A successful job
status does not imply a tool succeeded on every function.

```bash
python -m ci.production_sweep audit --corpus m1 --evidence /tmp/base-sweep \
  --out /tmp/base-audit.json
python -m ci.production_sweep compare --corpus m1 \
  --baseline /tmp/base-sweep --candidate /tmp/head-sweep \
  --baseline-environment /tmp/base-sweep/environment.json \
  --candidate-environment /tmp/head-sweep/environment.json \
  --out /tmp/sweep-comparison.json
```

The environment JSON must be reviewed against actual run provenance, with
`tool_identities` (all registered sweep tool names mapped to verified
versions/digests), `runner_image`, `timeout_policy`, and `ged_budget`.
Equality of user-provided evidence is not independent authentication.
Compare only completed sweeps over the same pinned corpus, exact full
matrix, distinct commits, same tool/runner/budget policy and no reused prior
outputs. The report hashes its evidence. It reports summed matrix job and
all-job elapsed minutes (not a billing estimate), and job span from the
earliest actual start to latest completion (not dispatch-to-publication
latency). Ratios are observations, not causal speedup or score equivalence.
Run independent row-parity and publication integrity gates as well; no
timing result waives them.

## 3. Observed production readiness (2026-12-10)

At this stacked PR's base, only M1 (C) is a registered frozen corpus. The
C++ pilot lacks an assembled registered corpus; Go and Rust lack registered
production corpora and enabled production scorers on both compared
revisions. Pilot manifests are not full production truth. Do not relabel
them or enable experimental scoring merely to pass qualification.

The latest available M1 sweep manifest
`a66f087e1-47254699726` (artifact 15801929082, commit
`a66f087e1d4f5c3885b32eeb2166a83a13a44c79`) specifies a full registered
matrix: its historical 13 tools, both tracks, all four architectures,
32 evaluate runs and 3,596 matrix jobs. All 32 evaluate run metadata records
were retrieved, and the original registry reproduces the full matrix.
25 runs succeeded and 7 were cancelled; job-level evidence was not archived
in this audit. This is **blocked**, not a usable completed baseline. No
candidate full sweep was dispatched: the optimization stack is still
open. No runner-minutes or full-sweep speedup can be inferred.

The input M1 snapshot is dataset `sjkim1127/freshbench-v2`, revision
`15b6f2c52c379cf9361f22edaa75886602e5e1ff`, manifest
`d64f8af35369769b0fe0b49a3b15f7165bf800c2f1997d2f1e0eca7671318318`.
The actual C subset is `gcc-O0/i-rinat__apulse`: 300 targets out of
285,875, 3 binaries, 18 source files, 26 pinned files (14,351,182 bytes).
Derived manifest SHA-256:
`4d1227a5433016b67520748269b8bda2ba7b4242b6861784e04fadb44bda5bb8`.
Kuna 1.1003 release archive SHA-256:
`b30098c91780ecbc7a839e41ca4e2129e26557075741a387925771a25d06ba3d`.
The real adapter produced 300 outputs, zero without output. The local
Truth Pack digest is
`f1bf5e4a83ff06c176eb3bf6ae3c496fcd706a1dc11aeecae320f99ce0cf2370`.

### Real C scorer A/B result

Baseline `57988b46570b16643585d3eaf61a4386357abe66`; candidate tree
`be696d7b97b7a258ed3432b3618be5328ff62f9c` (local
`e6eb9449287071fc18d60aeae1ea2e9a1541e435`, identical to remote
`53a3dbb3d6d2bd5d455bb1de07dc7776f0816e13`). Both release builds
used the same Cargo.lock and rustc 1.100.1, Linux x86-64, AMD EPYC 9V74,
9 available cores, ~10 GB memory. Load average at completion ranged from
0.62 to 9.46; wall-time measurements are not isolated-run guarantees.

All **42** scorer invocations passed; each produced 300 scored rows with
the same normalized digest
`516962046ee42e2bde0cfc71d1520fe75ea3c08c7a8e043dd75c5f9d99e77133`.
Raw row bytes were identical within each revision over repeats, jobs and
cache modes. All warm caches hit 300/300, no misses.
Input snapshot (including adapter records):
`48103cca74671103ad1a28b70e6f2d44a547488dde10e63c3718e67a47127ee7`.
Scorer executable SHA-256: baseline
`dde490257e0d3777df5e35ff577fabccb3a4c20971e8c6f4160d0c85374a2db1`;
candidate `93bcd932e324bd8fb6a8740d85b8e07ae634d96dc52d0959b0b009bf7dbf0246`.

Three repeats, medians (seconds; process peak RSS in KiB).
Truth Pack rows compare the candidate with the uncached baseline,
excluding the one-time pack build/verification:

| Jobs | Mode | Base CPU | Head CPU | CPU speedup | Base wall | Head wall | Base RSS | Head RSS |
|---:|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | uncached | 5.909 | 5.354 | 1.10x | 6.107 | 5.953 | 87128 | 87388 |
| 1 | cold | 5.590 | 5.355 | 1.04x | 5.606 | 5.389 | 87168 | 87516 |
| 1 | warm | 4.129 | 4.227 | 0.98x | 4.131 | 4.237 | 81360 | 81708 |
| 1 | truth | 5.909 | 1.524 | 3.88x | 6.107 | 1.523 | 87128 | 18152 |
| 4 | uncached | 5.744 | 5.839 | 0.98x | 1.858 | 1.771 | 249804 | 249380 |
| 4 | cold | 6.190 | 5.566 | 1.11x | 1.816 | 2.130 | 249804 | 250932 |
| 4 | warm | 4.002 | 4.261 | 0.94x | 1.124 | 1.139 | 249832 | 251112 |
| 4 | truth | 5.744 | 1.496 | 3.84x | 1.858 | 0.780 | 249804 | 26596 |

The synthetic ~5.9x cold CPU speedup does not reproduce on this workload.
Uncached/cold improvement is modest at best; warm CPU regresses slightly
(1.02x and 1.07x more CPU at one and four threads), and four-thread cold
wall time regresses. No general speedup or regression threshold is asserted
from three repeats. The Truth Pack path reduces CPU by ~74% and peak RSS
by ~79% (one thread) or ~89% (four threads), versus the uncached baseline.
This excludes pack preparation, tool execution, artifact fetching and full
sweep scheduling. The production subset passed score-preservation gates,
not a full production performance claim.

Remaining gates: register and qualify each new language corpus and scorer
on both compared revisions; repeat at larger build/project and architecture
scales; collect complete paired sweep/job evidence and independent
row-parity evidence. No official publication or sweep was initiated.

## 5. Warm cache investigation and verified combined path

The 300-target M1 apulse scope was repeated using the same release scorer
as #184, with the already populated ordinary row cache. The four-thread
warm profile had 300 hits, zero misses and 5.216 s CPU, of which 2.083 s
was source parsing and 2.795 s was Joern source CFG construction (93.5%
combined). Cache I/O and cache-key computation consumed only about 0.005 s
combined. Changing the cache hash/lock alone cannot address this.

Use the existing authenticated source-truth path together with the row
cache instead (never skip evidence validation or trust an unpinned pack):

```bash
freshbench rescore "$ROOT" --tool kuna --cache "$CACHE" \
  --truth "$PACK" --truth-digest "$REVIEWED_DIGEST" --out "$ROWS"
```

Add `--truth-cache` to the qualification runner to measure independent
cold Pack+cache and reuse the ordinary warm cache with the Pack. The
latter must have no misses and produce byte-identical rows.

Actual 3-repeat medians with the same local release executable and fixed
M1 source, ELF and Kuna records as above:

| jobs | ordinary warm CPU s | Pack + warm CPU s | ordinary wall s | Pack + warm wall s | ordinary RSS KiB | Pack + warm RSS KiB |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 4.055 | 0.054 | 4.074 | 0.055 | 81148 | 15780 |
| 4 | 4.114 | 0.057 | 1.145 | 0.037 | 249816 | 20044 |

All 12 measured runs had 300/300 warm hits, zero misses, and identical
raw row SHA-256 `4a4191da3bbea6ae2f818aba0c2b733369496f9e9bca99af87c028225f1b88e8`.
The local Pack digest was `f1bf5e4a83ff06c176eb3bf6ae3c496fcd706a1dc11aeecae320f99ce0cf2370`;
the Pack verified with zero problems. This compares two modes of the same
scorer, not a new scorer algorithm. The 71–76x CPU improvement excludes the
one-time Pack build and cache population, and cannot be extrapolated to an
entire sweep. Ordinary warm rescoring without a Pack still parses source.

## 6. Multi-language production prerequisites

`python -m ci.production_languages --out /tmp/languages.json` inventories the
registered frozen corpora and language-specific decompile tools, and verifies
all committed raw-pilot manifest digests. An optional bounded probe fetches
the smallest stripped binary, exact paired debug binary, and that project's
source archive at the reviewed immutable pilot revision:

```bash
python -m ci.production_languages --out /tmp/probes.json \
  --probe-dir /tmp/raw-pilot-probes --probe-dataset sjkim1127/freshbench-v2 \
  --probe-revision b295c8dae8b8ccf5c680dba0e06808257f1efa62 \
  --max-bytes 150000000
```

The actual probe on 2026-12-10 verified the exact size and SHA-256 of all
nine fetched files, with no execution or source transformation:

| Raw pilot | Manifest files | Manifest bytes | Probe bytes | Production status |
|---|---:|---:|---:|---|
| C++ | 138 | 288892699 | 1031300 | blocked |
| Go | 102 | 981548900 | 5894724 | blocked |
| Rust | 62 | 2560115953 | 100394902 | blocked |

No pilot is a registered frozen corpus or has a registered language-specific
decompile tool in this stack. The C++ scorer exists, Go is test-only, and
Rust is disabled here. Prerequisites are the unmerged #165 (C++), #168
(Go), #173 (Rust) and #174 (language-specific tool qualification), including
their prerequisite stacks. In particular the owner-reviewed 50% valid line
mapping threshold is not changed. The probe is acquisition evidence only:
no function selection, production score or ranking is inferred. C also
remains production-unqualified at full sweep scope despite #184's successful
subset. The report can never return a qualified status by itself.

## 7. Expanded real M1 scope (2026-12-10)

The staging command accepts repeated `--project` / `--arch` filters (all
pinned build/project units matching them) or explicit `--unit` arguments.
`--fetch-workers 1..8` parallelizes only already enumerated, byte-budgeted
paths, independently checking every hash. The scope is replayed against
the parent before scoring; no target can be selected for tool success.

Actual expanded experiment: fixed M1 revision, same apulse project,
`gcc-O0`, `gcc-O2`, `clang-O0`, `aarch64-gcc-O0`. 1,200 targets across
12 binaries, 100 pinned files, 57,445,552 bytes. The four-worker local
staging reproduced the original scope byte-for-byte; derived manifest
`a9731ae50aed47d5c9ca34c555d2509566d3acab4643d96fe1399a8512010cdb`.
Kuna 1.1003 decompiled every target. The local Pack verified against the
derived manifest with zero problems, digest
`0f6c5abc0e12949da9d8b50a53bd55ecb62adaab00ccdfdc0ac2c127e1a792c4`.

All 18 scorer runs (once each uncached/cold/Pack-only and three repeats
each ordinary-warm/Pack-warm at 1 and 4 threads) contained 1,200 rows and
the same raw row SHA-256
`e0de038f2296e7414bfa119aad1d0edb9973586d75cb5cf361e1a07bbfead996`.
Warm caches had 1,200 hits, zero misses. Ordinary-warm vs verified
Pack-warm medians:

| jobs | ordinary CPU s | Pack + warm CPU s | ordinary wall s | Pack + warm wall s | ordinary RSS KiB | Pack + warm RSS KiB |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 16.081 | 0.151 | 16.175 | 0.152 | 95384 | 27484 |
| 4 | 15.196 | 0.171 | 4.019 | 0.080 | 291296 | 31940 |

Pack-only (one repeat), CPU 20.554 -> 3.856 s at 1 thread and 18.598 ->
4.610 s at 4 threads, compared to uncached. These are same-release mode
comparisons, not cross-commit or decompiler speedups. Pack build, tool
execution, artifact transfer and orchestration are excluded. The experiment
is four times the original 300-target scope but only 0.42% of M1; it does
not establish scaling across the full 285,875 targets or other projects.

## 8. Full-matrix internal A/B and runner-minute accounting

After review and integration on main, use the manual `sweep.yml` workflow
twice, **sequentially**, with `qualification=true`, the same corpus and
`total_parallel`, empty `split` and `tools`, and `reuse=none`.
Use `truth_mode=off` for the baseline and `truth_mode=auto` for the
candidate. This compares two modes of the same immutable revision; a
cross-revision comparison instead needs two distinct commits. Qualification
always tags `internal/<id>`, marks evaluate provenance internal, and does
not trigger sweep collection/publication. The workflow remains manual and
main-only. No new official leaderboard run is necessary.

Download each sweep's `sweep.json` artifact and archive every run and job
using an authenticated read-only GitHub CLI:

```bash
python -m ci.archive_sweep --repo fission-systems/freshbench \
  --manifest /path/to/base/sweep.json --out /tmp/base-archive
python -m ci.archive_sweep --repo fission-systems/freshbench \
  --manifest /path/to/head/sweep.json --out /tmp/head-archive
python -m ci.production_sweep compare --corpus m1 --mode-comparison \
  --baseline /tmp/base-archive --candidate /tmp/head-archive \
  --baseline-environment /path/to/reviewed-base-environment.json \
  --candidate-environment /path/to/reviewed-head-environment.json \
  --out /tmp/full-comparison.json
```

The archive includes the dispatch run, the registry at the exact commit,
and all pages of every evaluate job listing. It never dispatches or
retries. The audit rejects missing matrix work, missing/extra truth
preparation, mismatched exact default schedule, attempted collection,
failed/cancelled jobs and retries without full attempt history. Expected
conditional auxiliary skips do not count as work. For qualification, it
also includes the start/dispatch job in `total_runner_minutes` and
`full_job_span_seconds`, separately from evaluate matrix/job-only
measurements. These are elapsed runner minutes, not GitHub billing or
dispatch-to-publication latency. Review tool/runner/timeout/budget
provenance and independently compare all row evidence before accepting
any speed claim.

At the current candidate registry and default 40-slot cap the actual
plan contains **16 evaluate dispatches, 2,604 matrix jobs, 12 registered
sweep tools, and 80 additional Truth Pack preparation jobs in auto mode**.
These are planned counts, not executed jobs. The historic 32-run plan in
section 3 was not fully successful and used a different tool registry.
The #185–#188 candidate commits have no workflow-dispatch runs. No
matched completed pair exists; the qualification stack is open and the
production workflow runs only on main. No sweep was started and no
runner-minute speedup was inferred.

### Actual shared-pack producer/consumer smoke test

The pinned qualification run `45460924446` supplied its
`qual-i-rinat__apulse-x86_64` artifact (ID `14954680928`; archive SHA-256
`30e0bbe1613d97ab9d13b2c8a8cb3504d2c447185da1acaf73c6713d40b81372`).
Using the same release scorer as #185, the real producer assembled the
archive, verified all 12 builds against the frozen parent, built and
verified the partial project Pack, and the consumer independently checked
it. Pack digest:
`b7bca771c5128644a33c5323c90faa656e600373b2ce01aeb0ff176b69bd49bc`.
Kuna produced all 3,600 outputs. Ordinary and Pack-only rescore at four
threads produced 3,600 byte-identical rows (one unscored, preserved), digest
`d10b552e7c87032e7213e049fa4af33fc9bae90c684e0b0309912242326d00b4`.

| 4 threads, one run each | CPU s | wall s | peak RSS KiB |
|---|---:|---:|---:|
| ordinary | 39.095 | 9.929 | 320636 |
| verified Pack | 10.561 | 3.196 | 78136 |

This locally exercises the producer/consumer logic on the exact Actions
input, not the remote multi-job workflow itself. It excludes Pack
preparation, downloads and decompilation, and is 1.26% of the M1 function
population, not a full-sweep timing.
