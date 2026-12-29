<p align="center">
  <img src="assets/logo.svg" width="112" height="112" alt="FreshBench logo: a sprout between curly braces, growing from a ruler whose ticks read as binary digits">
</p>

<h1 align="center">FreshBench</h1>

<p align="center"><b>English</b> | <a href="README.ko.md">한국어</a> | <a href="README.zh-CN.md">简体中文</a></p>

<p align="center"><b>A static, multi-language decompiler benchmark with one frozen corpus per language (M2).</b><br>
First published M2 corpus: <code>m2-go</code> (14,708 targets · 30 Go projects · x86-64, AArch64 · gc)</p>

<p align="center">
  <a href="https://github.com/fission-systems/freshbench/actions/workflows/test.yml"><img src="https://github.com/fission-systems/freshbench/actions/workflows/test.yml/badge.svg" alt="test"></a>
  <a href="https://bench.fission-systems.dev"><img src="https://img.shields.io/badge/leaderboard-bench.fission--systems.dev-1f9d55" alt="Leaderboard: bench.fission-systems.dev"></a>
  <a href="https://huggingface.co/datasets/sjkim1127/freshbench-m2-go"><img src="https://img.shields.io/badge/dataset-Hugging_Face-0f766e" alt="Dataset on Hugging Face"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="License: Apache-2.0"></a>
</p>

<p align="center"><b><a href="https://bench.fission-systems.dev">Leaderboard</a></b> · <b><a href="#how-it-works">How it works</a></b> · <b><a href="corpus/m2-go/README.md">Corpus M2 Go</a></b> · <b><a href="https://huggingface.co/datasets/sjkim1127/freshbench-m2-go">Dataset</a></b> · <b><a href="https://github.com/fission-systems/freshbench/issues">Issues</a></b></p>

FreshBench is a static decompiler benchmark. It measures how close a decompiler's
output is to the original function, and it shows each decompiler where it can
improve. It does not measure whether the output is correct.

Each M2 milestone builds one frozen, OSI-licensed corpus per language
([`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md)), starting with Go (`m2-go`),
with no freshness cutoff (so M2 makes no claim that its code is unseen or
uncontaminated). FreshBench has its own ground truth and metrics, written in
Rust in [`crates/freshbench`](crates/freshbench/).

> **Status (2026-12-29):** The scorer, CFG builders, GED, type and recompile
> metrics, `gaps` and manifests are implemented and tested. M2 is the active
> line: `m2-go` is published ([`corpus/m2-go`](corpus/m2-go/README.md)), nine
> tools are qualified, and its leaderboard is live from 24 `evaluate` runs
> ([`ci/leaderboard_runs.json`](ci/leaderboard_runs.json)). `m2-c`
> ([`corpus/m2-c`](corpus/m2-c/README.md)) is published and has no leaderboard
> yet. `m2-cpp`
> ([`corpus/m2-cpp`](corpus/m2-cpp/README.md)) has a decided rule and a pinned
> build image (not yet qualified); `m2-rust`
> ([`corpus/m2-rust`](corpus/m2-rust/README.md)), `m2-swift`
> ([`corpus/m2-swift`](corpus/m2-swift/README.md)) and `m2-zig`
> ([`corpus/m2-zig`](corpus/m2-zig/README.md)) are proposed. The earlier C
> corpus M1 ([`corpus/m1`](corpus/m1/README.md)) was retired on 2026-12-21
> ([`corpus/retired.json`](corpus/retired.json)); its data stays at its pinned
> Hugging Face revision (`sjkim1127/freshbench-v2`) for provenance.

## Contents

- [How it works](#how-it-works)
- [FreshBench and DecBench](#freshbench-and-decbench)
- [Quick start](#quick-start)
- [What is measured, and what is not](#what-is-measured-and-what-is-not)
- [Policies](#policies)
- [How GED is computed](#how-ged-is-computed)
- [Corpora (M2 and retired M1)](#corpora-m2-and-retired-m1)
- [Publication](#publication)
- [Sample set](#sample-set)
- [Truth artifact](#truth-artifact)
- [Improvement targets](#improvement-targets-freshbench-gaps)
- [Sweep and speed](#sweep-and-speed)
- [Layout](#layout)
- [Prior work and license](#prior-work-and-license)

## How it works

```mermaid
flowchart LR
  corpus["Corpus<br/>stripped and unstripped binaries,<br/>sources · manifest verify"]
  truth["Truth<br/>truth build / verify:<br/>source graphs, DWARF"]
  decompile["decompile<br/>one adapter per tool,<br/>output as printed"]
  score["Score<br/>rescore: GED · Joern GED · types<br/>recompile: byte match"]
  rows["Rows<br/>one per function,<br/>tool and build"]
  boundaries["boundaries<br/>its own track: functions<br/>found without addresses"]
  report["report · gaps · speed"]
  corpus --> truth --> score
  corpus --> decompile --> score --> rows --> report
  corpus --> boundaries --> report
```

* Each decompiler sees only stripped binaries. Its adapter returns the output exactly
  as the tool printed it, with the tool's own line mappings.
* Ground truth comes from the source and the unstripped binary, for grading only.
  `truth build` writes it once as an artifact that `rescore --truth` reads; without one,
  `rescore` builds it itself. No corpus binary is executed.
* `rescore` scores the outputs and `recompile` adds the byte-match metric. Function
  boundaries are a separate track: `boundaries` gives the tool no addresses, and its
  results are kept apart from the per-function rows and shown next to them in the report.
* The corpus manifest and truth define the denominator. Every row is kept: a missing,
  crashed or unparsable output is a row that is not perfect, not a row that disappears.
* Publication requires at least two registered, non-LLM tools, each with a row for
  every target ([Publication](#publication)).

## FreshBench and DecBench

FreshBench's metric families follow [DecBench](https://github.com/Noelo-Lab/decbench):
control-flow graph edit distance against the source, type recovery against DWARF,
recompilation byte match, and a Union of perfect scores. The rest is its own:

| | FreshBench |
|---|---|
| code | an independent implementation in Rust; no DecBench code. Its Joern-style CFG comes from vendored [rust-joern](https://github.com/Noelo-Lab/rust-joern), scored with FreshBench's GED, so its scores are not DecBench scores |
| corpus | M2 per-language, OSI-licensed corpora with no freshness cutoff, starting with Go (`m2-go`: 30 projects, 14,708 targets, x86-64 and AArch64); the retired M1 C corpus excluded most DecBench functions by token fingerprint ([how many functions M1 really is](corpus/m1/README.md#how-many-functions-this-really-is)) ([Corpora](#corpora-m2-and-retired-m1)) |
| ranking | GED distance, coverage and function boundaries are ranked; perfect rates and the other metrics are shown but not ranked |
| evidence | every function needs the tool's own line mappings; types are matched through that evidence, never by reading the C text |
| known defects | DecBench's scoring defects are tracked against this implementation, each with its status and a regression test, in [`docs/decbench-compatibility-audit.md`](docs/decbench-compatibility-audit.md) |

The details of the attribution are in [Prior work and license](#prior-work-and-license).

## Quick start

```bash
cargo build --release --locked -p freshbench
target/release/freshbench --help

# Check the corpus you downloaded against the pinned manifest
target/release/freshbench manifest verify data/m2-go corpus/m2-go/manifest.jsonl.gz
```

To try one decompiler in minutes, start with the [Sample set](#sample-set). A full
evaluation of one tool on a downloaded corpus decompiles, scores and reports; each
adapter's environment is described in [`adapters/README.md`](adapters/README.md):

```bash
target/release/freshbench decompile data/m2-go --tool ghidra --adapter "$PWD/adapters/ghidra/run"
target/release/freshbench rescore data/m2-go --tool ghidra --out rows/ghidra.jsonl
target/release/freshbench report rows --out site --corpus data/m2-go
```

Tests and lints (run from the repository root; see [`AGENTS.md`](AGENTS.md)):

```bash
cargo fmt -p freshbench --check
cargo clippy --locked -p freshbench --all-targets -- -D warnings
cargo test --locked -p freshbench
```

Developers can use `cargo xtask doctor`, `cargo xtask check`, and `cargo xtask test` to
run the existing tools through a single CLI. See [Developer tasks](docs/xtask.md) for
local benchmarks, qualification, and machine-readable dry-run plans.

The minimum supported Rust version is 1.90 (`rust-version` in `Cargo.toml`).

**Optional error reporting.** A build with `--features sentry` can report panics to
Sentry, and only when both `FRESHBENCH_SENTRY=1` and `SENTRY_DSN` are set at run time.
Measurements run with it off: `decompile`, `boundaries` and `sweep run` refuse to start
while `FRESHBENCH_SENTRY`, `FISSION_SENTRY` or `SENTRY_DSN` is set. What a report may
contain, and what it never contains: [`docs/telemetry.md`](docs/telemetry.md).

## What is measured, and what is not

**Measured:** how close the output is to the source, and a static agreement
signal against the binary.

### Ranked and auxiliary

| | metric | what is reported |
|---|---|---|
| ranked | GED distance from the source | mean, median and rows at 0, over the rows the tool scored |
| ranked | coverage | the share of rows the tool scored, ranked on its own |
| ranked | function boundaries | start F1 and exact ends of the functions a tool finds by itself, with and without unwind tables |
| reported | speed | CPU time, wall time and peak memory, next to the ranked metrics |
| auxiliary | perfect rates, Joern GED, types, recompilation (byte match), recovery (constants, strings, imported calls, member accesses) | shown, not ranked |

A row without a score is not charged into the distance. Charging it the source
graph (nodes plus edges, its distance to an empty output) made failing score
better than any output farther from the source than that: in sweep a3615ac00, on
5 x86_64 projects, 8-15% of each tool's scored rows were (#78). So the distance
is always shown next to coverage, and also over the rows every tool scored, the
same functions for every tool: a tool that emits only easy functions ranks well
on distance, but shows it in coverage and on common rows.

### Metric definitions

| metric | compares | perfect |
|---|---|---|
| GED | the output's CFG vs the source function's CFG, both built by FreshBench's one CFG builder (`cfg.rs`) | 0 |
| Joern GED | the same comparison on Joern's basic-block CFG (vendored rust-joern, `joern.rs`), scored with the same GED engine. The output is parsed leniently; a row whose function rust-joern reported an error in carries `joern_parse_recovered`, counted in the report like `parse_recovered` and changing no status | 0 |
| types | parameter type classes by ABI position and stack-slot local classes (`int<N>`, `float<N>`, bool, ptr, array, struct, void) vs DWARF (`types.rs`, `dwarf.rs`); register locals as coverage only (no slot to match). A DWARF parameter of `unknown` class can never be right, so its function is never perfect; stack slots of `unknown` class are left out. The return class is a signature part, not part of perfect: most tools export no machine-readable return type | arity, every parameter class and every stack-slot local right |
| recompile | the output exactly as printed, built by the binary's own compiler and flags plus one fixed permissive flag set (GCC's `-fpermissive`, and its equivalent `-Wno-error=` list for Clang); its instructions vs the original's, with every constant, displacement and register kept (`recompile.rs`). Each result records the metric's definition id and the toolchain that measured it | instruction-identical |
| Union | any of GED, Joern GED, types or recompile perfect | |
| Intersection, strict | every applicable metric perfect; GED 0 on both graph families; GED 0 from output that parsed without error recovery | |
| with control flow | perfect rate over rows whose source has a branch or loop. A source without control flow matches any output without control flow, so those perfects are also reported as their own `straight-line` band. "Union with control flow" is Union over the same rows; the headline Union counts every row | |
| size bands | every table split by source CFG nodes: straight-line (≤2), 3–5, 6–20, 21–50, 51–100, >100 | |
| normalized GED | GED / (source nodes + edges) | 0 |
| recovery | what the source function prints vs what the output prints, counted by the same parser (`recovery.rs`): integer and character constants other than -1, 0 and 1; string contents with escapes decoded; calls to functions the binary imports, by callee and by (callee, argument count), assembler names (`__asm__("__isoc23_sscanf")`) read from the TU; member accesses, counted. Recall over every row whose source exists (rows without a score keep nothing), precision over scored outputs | recall and precision 1 |
| signature parts | of rows with DWARF types: parameter count (arity), every parameter class, the return class where DWARF gives one | |
| call sites | direct call instructions in the unstripped binary vs calls printed (`freshbench callsites`; a CLI check, not in rows) | nothing missing, nothing extra |
| shape tags | over/under-noded, extra goto/return/ternary/calls, lost `&&`/`||`, lost switch (`taxonomy.rs`) | |
| function boundaries | the tool gets no addresses and lists the functions it finds in the stripped binary; starts and ends are compared with the unstripped binary's `STT_FUNC` symbols and DWARF ranges (`boundaries.rs`). Variants: `as-built` and `no-unwind` (`.eh_frame`, `.eh_frame_hdr`, `.ARM.exidx`, `.ARM.extab` zeroed, since they reveal exact function ranges) | start precision/recall/F1; exact and padded ends |

### Statuses

Every row records, for each of the metrics `ged`, `joern_ged`, `types`, `recompile` and
`strict`, what happened to it (`MetricStatus` in `crates/freshbench/src/rows.rs`).
Aggregates are defined over these and nothing else:

| status | meaning |
|---|---|
| `pass` | measured and perfect. The only status that counts as perfect |
| `fail` | measured, not perfect. Includes the tool's own failure to produce something scorable, and a GED whose lower bound proves it above 0 |
| `not_applicable` | the ground truth gives nothing to measure here, for every tool alike |
| `not_measured` | the ground truth or the evaluation has no value for it (a truth gap, or a step that was not run), for every tool alike |
| `unknown` | a GED that is not exact and whose lower bound is 0: perfect or not is undecided, and never counted as perfect |
| `infrastructure_error` | FreshBench failed, not the tool. Refused by the publication gate |

A metric with `not_measured` or `infrastructure_error` rows is never counted as passing
on them, and the report marks it as partial.

### Not measured: correctness

GED sees only graph shape. A function that prints
the wrong constant, the wrong argument or an invented call can score perfect, and
recovering missing code can make the score worse. Call-site agreement checks that
each call is printed once, not that its arguments are right. A better score is
not evidence that a change is correct, and a worse one is not evidence that it
is wrong.

**Proposed, not implemented:** tracks that measure what a reverse engineer's tool recovers
beneath the decompiler (call graph, jump tables, cross-references, robustness), with truth from
compiler and linker metadata and no composite score, are described in
[`docs/rfc-re-tool-tracks.md`](docs/rfc-re-tool-tracks.md). Nothing in it changes today's metrics.

## Policies

* **No fixups.** Every metric reads the output exactly as printed. FreshBench does
  not rewrite keywords, define pseudo-types, inject declarations or repair code
  before compiling or parsing it. Output that needs a declaration it did not print
  fails to compile, and that counts against the decompiler that printed it. The
  only uniform inputs are the compiler flags (`-w -fpermissive -std=gnu17
  -fno-builtin` plus the build's own) and the rule for choosing the scored function:
  the function with the source's name, else the only function defined in the output.
* **Line mappings are required.** Every decompiled function must come with the
  tool's own line mappings (which instructions each output line came from) and,
  for types, its variables with ABI argument positions and stack slots. Addresses
  are checked against the function's instructions. An output with no valid line
  mapping is not scored. Types are matched to DWARF through this evidence only,
  never by reading the C text. GED still reads the output's C, since structure is
  what it measures.
* **No favouritism.** No tool gets its own scoring, parsing, compilation or repair
  path. FreshBench belongs to the fission-systems organisation, which also develops
  the Fission decompiler; that gives Fission no special treatment.
* **Static only.** The benchmark executes no corpus binary. The one exception is the pilot dynamic track
  (`docs/rfc-dynamic-analysis.md`): it runs only the workloads pinned in the `d1` corpus
  (`"execution": "sandboxed"`), under a pinned emulator in a sandbox, and its results never enter a static table.
* **Every row counts.** The pinned manifest and truth define the rows. A missing
  result, crash, timeout or parse failure stays visible as its own outcome and is never
  a perfect score; all tools are compared on the same rows.
* **One scorer id per table.** Every row carries the id of the scorer that produced it:
  the package version, a hash of the scoring sources (for a language other than C, also
  the language and a hash of its own files) and the GED budget, so any change to how a score is computed gives a new id (`score.rs`). A table, a
  sweep diff or a publication that mixes ids is refused.
* **Honest dedup.** Projects copy code between files, so rows overstate distinct
  functions. Clone groups are measured (`freshbench duplicates`), and a deduplicated
  view (one function per renamed-clone group) is published next to the all-row view.
* **LLM-based tools are not ranked**, and only registered, maintained tools are
  published: see the rules under [Publication](#publication).

## How GED is computed

* **One CFG builder for both sides.** Source and output are parsed with
  tree-sitter-c and built by the same code, so two texts with the same control
  flow get the same graph.
  * `&&`, `||` and `?:` are control flow, as in machine code.
  * Literal conditions are folded (`while (1)`, `do {} while (0)`).
  * `goto`, `break`, `continue` and `return;` are edges, not blocks.
  * Calls to no-return functions end at EXIT.
  * Empty blocks are removed, chains are merged, and unreachable code is dropped.
* **Edit costs.** Inserting or deleting a node or an edge costs 1. Substituting a
  node costs 0 for the same label (ENTRY, EXIT, block) and 1 otherwise.
* **Search.** The lower bound is the size difference. The upper bound comes from a
  Hungarian node assignment plus deterministic local search. A branch-and-bound
  search then tightens it within a fixed work count, never a time limit. Each row
  records `exact` and `lower_bound`. A value of 0 is always exact.
* **Deterministic.** Identical inputs give byte-identical rows on any machine.
  `freshbench determinism` checks that no (function, output hash) pair has two
  scores.
* **Score cache.** A score is keyed by scorer, metrics revision, budget, function,
  source definition fingerprint and DWARF signature, and output hash. The metrics
  revision changes whenever a CFG builder or the vendored rust-joern changes, so a
  cache never returns a score from an older definition. `rescore --cache FILE`
  keeps the cache between runs.

## Corpora (M2 and retired M1)

| milestone | languages | architectures | compilers | optimization | status |
|---|---|---|---|---|---|
| **M2** | Go, C, C++, Rust, Zig, Swift: one corpus per language | x86-64, AArch64 (C: all four) | per language | per language | `m2-go`: published ([`corpus/m2-go`](corpus/m2-go/README.md)), 9 tools qualified, leaderboard live ([`ci/leaderboard_runs.json`](ci/leaderboard_runs.json)). `m2-c`: published ([`corpus/m2-c`](corpus/m2-c/README.md)), no leaderboard yet. `m2-cpp` (decided 2026-12-04): build image pinned, not yet qualified. `m2-rust`, `m2-swift`, `m2-zig`: proposed, not yet qualified ([`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md)) |
| M1 (retired) | C | x86-64, i686, AArch64, ARMv7 (Thumb-2, hard float) | GCC 16.2.0, Clang 23.1.6 | O0 O1 O2 O3 Os O2-noinline | published ([`corpus/m1`](corpus/m1/README.md)); frozen 2026-12-09 (no longer swept, no leaderboard); retired 2026-12-21, no sample section either |
| later | C, C++ | + PE/PDB | + MSVC, MinGW-w64 | | planned as a separate axis after the language corpora |

How C++, Rust and Go corpora are added was decided in
[`docs/rfc-multilang-corpus.md`](docs/rfc-multilang-corpus.md) (accepted 2026-12-03, except its D4).
The M2 corpora are defined in [`docs/rfc-m2-corpus.md`](docs/rfc-m2-corpus.md): one frozen corpus per
language. `m2-go` is the first published M2 corpus: 30 Go projects, 14,708 targets (`gc` `Nl` and
`default` on x86-64 and AArch64), 120 truth files, and a sample set
([`corpus/m2-go/sample.jsonl`](corpus/m2-go/sample.jsonl), rule `m2-go-sample-v2`: 208 rows, 129
distinct functions, 12 binaries). `m2-c` is the second: 30 C projects, 214,465 targets (GCC and Clang
at O0, O2 and Os on x86-64, i686, AArch64 and ARMv7), 720 truth files, and a sample set
([`corpus/m2-c/sample.jsonl`](corpus/m2-c/sample.jsonl), rule `m2-c-sample-v2`: 1,448 rows,
532 distinct functions, 81 binaries). M1 stays retired: its data is preserved at its pinned Hugging Face
revision (`sjkim1127/freshbench-v2`, 20 projects, 285,875 rows, 7,885 distinct source functions; see
[how many functions M1 really is](corpus/m1/README.md#how-many-functions-this-really-is)) for
provenance, and neither its leaderboard nor its sample set is published. The raw pilot builds
([`corpus/pilot-cpp`](corpus/pilot-cpp/README.md), [`corpus/pilot-rust`](corpus/pilot-rust/README.md),
[`corpus/pilot-go`](corpus/pilot-go/README.md)) are unpublished and are not milestones.

Rules:

* **OSI-licensed sources.** Only GitHub projects with an OSI license. Each
  project's license file, SPDX id and commit ship with the dataset. GPL binaries
  ship with their preprocessed sources and upstream commit. No malware. M2 uses
  no freshness cutoff and makes no claim that its code is unseen or uncontaminated.
* **One exact toolchain per binary.** The build image is pinned by digest. Each
  manifest entry records the compiler version line, target and flags.
* **Stripped input only.** Decompilers see stripped copies. Names, addresses and
  types come from the unstripped original, for grading only.
* **Static only.** The benchmark executes no corpus binary. The one exception is the pilot dynamic track
  (`docs/rfc-dynamic-analysis.md`): it runs only the workloads pinned in the `d1` corpus
  (`"execution": "sandboxed"`), under a pinned emulator in a sandbox, and its results never enter a static table.
* **Same functions across the matrix.** Selection order is
  sha256(`project/source/name`), independent of architecture and compiler.

Corpus files and results are on Hugging Face at pinned revisions (one dataset per
M2 corpus, e.g. `sjkim1127/freshbench-m2-go`; retired M1 stays at
`sjkim1127/freshbench-v2`). This repository holds only the manifests, hashes and
documentation. Git LFS is not used.

## Publication

The GitHub Pages workflow ([pages](../../actions/workflows/pages.yml)) builds one
public leaderboard per frozen corpus from the completed `evaluate` runs listed for
that corpus in [`ci/leaderboard_runs.json`](ci/leaderboard_runs.json), which holds
one list per corpus id (`{"m1": [], "m2-go": [...]}`). M1 (`m1`) has the
site's root and another corpus is at `/<id>/`, with a switcher between them. A corpus
listed in [`corpus/retired.json`](corpus/retired.json) publishes nothing: its list must
stay empty, a deploy drops its ranking, and its sample section is not published. M1 is
retired since 2026-12-21; `m2-go` is published at `/m2-go/`.
Corpora are never pooled: each has its own table, gate, deduplicated view and row
count. A push to `main` that changes that file rebuilds and deploys the
leaderboards. A manual dispatch can supply other run IDs for one corpus. For each
corpus the workflow downloads only its pinned target manifests, verifies their
SHA-256 digests, and checks that at least two registered non-LLM tools have a row
for every target of that corpus. Explicit failed or unsupported rows count;
absent rows do not pass the gate. A run list that fails the gate deploys nothing,
so the currently published rankings stay as they are.

A corpus is the directory `corpus/<id>/`: its pinned manifest and `corpus.json`,
which states its language, dataset revision, qualify-arch run, architectures,
compilers and levels, population size, page path and whether it has a recompile
column ([`ci/corpora.py`](ci/corpora.py)). The gate, the sweep and the pages read
everything from there, so a corpus is added by committing those files, never by
editing a script. Every `evaluate` job records the corpus it ran on and that
corpus's manifest digest in its `provenance.json`, and the gate refuses a table
whose jobs name two corpora or another corpus than the run list does. A corpus
without a recompile column (owner decision M2-D20: a non-C corpus at its first
publication) publishes none, and the gate refuses recompile side files for it.

Publication rules:

* Only tools in [`ci/tools.json`](ci/tools.json) whose upstream repository had a
  commit within the last 365 days when the page is built. An unmaintained tool's
  numbers stay in the raw results but are not published.
* LLM-based decompilers are not ranked. The corpus is public, so a model may have
  seen it.
  A separate, unranked track for them was considered and deferred (owner decision,
  2026-12-03): [`docs/rfc-ai-track.md`](docs/rfc-ai-track.md).
* Results on the whole corpus use `report --corpus`, so the denominator is the
  corpus and not the union of result files.
* A target whose entry holds a compiler clone of its function (`.constprop`,
  `.isra`, `.part`: every symbol there is a derived name, see
  `identity::compiler_clone`) is in no metric, for every tool (owner decision
  2026-12-03). Its rows are written with the tag `compiler_clone` and are what the
  gate checks for completeness, but they leave every denominator (distance,
  coverage, perfect, union and intersection rates), take no recompile score, and the
  report counts them in a note.
* Deduplicated views (one function per renamed-clone group) are published next to
  the all-row view.

A full rerun of a corpus is one dispatch of the [sweep](../../actions/workflows/sweep.yml) workflow
on `main` with that corpus (`corpus`, default `m1`). It tags the commit, starts every `evaluate`
run from that tag, and [sweep-collect](../../actions/workflows/sweep-collect.yml) checks the runs
with the same gate once they are done. When the gate passes it publishes them through the pages
workflow and records the run list in an issue; when it refuses, nothing is published and the issue
says why. One sweep runs at a time: a sweep does not start while another sweep's runs are not done.

Pinned tools are not run again on unchanged input: a sweep takes a binary's output from an earlier
run when the tool, its version and adapter, its environment, the harness, the binary, the requested
functions and the limits are all the same, and scores it again. Each job's `provenance.json` names
the run every reused output came from, the speed numbers of a reused binary are those measured
then, and Fission always runs. The key and its checks are in
[`reuse.rs`](crates/freshbench/src/reuse.rs) and the publication gate.

A manual dispatch with `deploy` false only produces the `leaderboard-preview`
artifact for inspection. A ranking deploy draws each published ranking as a chart
on the landing page. The landing page alone is deployed from `site-bootstrap/` when
that directory changes on `main` and no ranking has been published yet; it then
contains corpus statistics, a notice for each retired corpus, and no rankings.

## Sample set

A full M1 sweep takes about 20 hours. The sample set is a fixed, small part of M1
for checking one tool (typically a local build of a decompiler) in minutes first.
**Its ranking is the sample's, never M1's**: the tools run on the sample are ranked
as on the leaderboard (mean GED over the rows each scored), the page is labelled
"sample set, N rows, M distinct functions — ranked on the sample, not M1's ranking",
tools rescored from sweep outputs are listed unranked (not like for like), the
leaderboard's publication gate refuses sample results (`ci/leaderboard_gate.py`), and
a tool's number on the sample says little about its number on M1. Its cost, the rescoring of other tools, its section of the site and an
optional regression gate are described in [`docs/sample-set.md`](docs/sample-set.md).
M1 is retired (2026-12-21): its sample section is no longer published (the sample
publication gate refuses the sample of a retired corpus), and `rotating-sample.yml` no
longer draws its rotating sample. The sample file and the commands below still work.

* **What it is.** [`corpus/m1/sample.jsonl`](corpus/m1/sample.jsonl): 910 rows
  (786 distinct functions, 784 after dropping renamed-clone copies) in 48 binaries,
  one binary for each of M1's 48 builds (4 architectures x 2 compilers x 6 levels),
  from 18 projects. Rule `m1-sample-v1` (full text in `crates/freshbench/src/sample.rs`):
  1. a binary is eligible with at least 60 selected functions;
  2. each build takes one binary: (build, project) pairs are ordered by
     sha256(`m1-sample-v1/unit/<build>/<project>`) and taken while the build is
     unfilled and the project is used under 3 times; the project's binary with the
     most selected functions is the one;
  3. in it, functions that are copies in a renamed-clone group are set aside, the
     rest are put in the source CFG size bands (`bands.rs`) and each band keeps its
     quota (straight-line 2, 3-5 4, 6-20 6, 21-50 4, 51-100 2, >100 2) with the smallest
     sha256(`m1-sample-v1/function/<build>/<project>/<source>/<name>`).

  No tool's output or score is read, so the sample cannot be tuned to a tool.
  The sizes are a trade-off: tools start once per binary (Ghidra ~25 s, angr ~35 s,
  rev.ng ~12 min on average in the last sweep; Fission ~2.5 s), so 48 binaries
  cost minutes for fast tools, tens of minutes for Ghidra or angr and hours for
  rev.ng, while 20 rows per binary is as few as still fills every size band.
  Project CDP8 has no binary with 60 selected functions and is not in the sample.
* <a id="sample-biases"></a>**Biases to know before reading a number.**
  * *Size bands.* The fixed quotas over-weight large functions and under-weight
    straight-line ones relative to M1. Shares of rows by source CFG nodes, M1 against
    the sample (M1's from the 17,990 x86-64 rows of five projects in sweep a3615ac00,
    the only rows with source graphs at hand; all of M1 was not measured):

    | band | M1 (5 projects, x86-64) | sample |
    |---|---:|---:|
    | straight-line (<=2) | 43.5% | 10.5% |
    | 3-5 | 19.8% | 21.1% |
    | 6-20 | 29.7% | 31.6% |
    | 21-50 | 5.9% | 21.1% |
    | 51-100 | 0.9% | 9.7% |
    | >100 | 0.2% | 5.9% |

    So the sample's perfect rate and mean distance are not M1's: it is dominated by
    harder functions. Compare tools, or one tool against its own baseline, on it; never
    read it as an estimate of M1.
  * *Large programs.* Taking each build's binary with the most selected functions and
    requiring at least 60 favours big programs (a project's main binary or library)
    over small tools, in every build.
  * *Absent projects.* CDP8 has no binary with 60 selected functions.
    Matroska-Org__foundation-source is eligible in all 48 builds and is absent only
    because the hash order never reached it before the per-project cap of 3 filled other
    builds; 18 of 20 projects are in, and which ones is a consequence of the hash, not a
    judgement.
  * *Few rows per binary* (at most 20): per-binary and per-project differences are noisy.
* **Pinned and reproducible.** The file records the corpus revision and the
  manifest hash. `freshbench sample generate` rebuilds it from an M1 download; the
  test `checked_in_sample_regenerates_byte_for_byte` does so when
  `FRESHBENCH_M1_ROOT` points at one (the sources of the chosen binaries are
  enough), and always checks the file against its own header and the manifest.
* **Fetch only what it needs** (about 100 MB instead of 13 GB):

  ```bash
  S=corpus/m1/sample.jsonl; REV=15b6f2c52c379cf9361f22edaa75886602e5e1ff
  fetch() { while read -r p; do [ -f "data/m1/$p" ] || curl -fL --create-dirs -o "data/m1/$p" \
      "https://huggingface.co/datasets/sjkim1127/freshbench-v2/resolve/$REV/m1/$p"; done; }
  target/release/freshbench sample files $S | fetch                       # truth, binaries
  target/release/freshbench sample files $S --corpus data/m1 | fetch      # and sources
  ```
* **Run one tool.** The command builds a corpus-shaped root with only the sample's
  targets, runs the normal `decompile` command on it (the same adapters, nothing
  new) and scores with the normal scorer (`rescore`). For the same decompiled
  output a row equals the row a full run gives (checked on real rows). The output
  itself can differ from a full run's, because the tool is asked only for the
  sample's functions (about 20 per binary), not all selected ones (up to 300):

  ```bash
  target/release/freshbench sample run data/m1 --tool fission \
      --fission-cli ../Fission/target/quick-release/fission_cli --resource-root ../Fission/utils
  target/release/freshbench sample run data/m1 --tool ghidra --jobs 3 --adapter "$PWD/adapters/ghidra/run"   # the FB_ADAPTER ci/setup_tool.sh gives
  ```

  Results go to `sample-run/`: `rows/<tool>.jsonl` and `report/index.html`
  (with `SAMPLE.json` marking the directory as a sample). Add `--others sweep/` with
  the `eval-*` artifacts of the last sweep to see other tools beside yours, rescored
  by the same scorer ([details](docs/sample-set.md#next-to-other-tools)).

## Truth artifact

`freshbench truth build` writes the ground truth of the corpus (source graphs, DWARF signature,
identity, instruction-index digest) once, as a content-addressed artifact that is verified
against the corpus manifest. `rescore --truth` reads it instead of rebuilding it per tool (rows
are byte-identical), and `report --corpus --truth` gives a function no tool attempted its source
graph instead of leaving it unmeasured. Format, rules, measurements and how to publish and pin
it: [docs/truth-artifact.md](docs/truth-artifact.md).

## Improvement targets: `freshbench gaps`

```bash
target/release/freshbench rescore <dataset> --tool <tool> --out rows/<tool>.jsonl
target/release/freshbench gaps <dir-with-rows> --tool <tool> --json gaps.json
```

For every function, the tool is compared with every other tool on the same row:

* **reachable:** another decompiler scored GED 0 from the same stripped binary and
  this one did not. This shows the source's shape is recoverable.
* **gap:** this tool's GED minus the best other tool's GED.
* **no score:** this tool has nothing scorable where another tool scored.

Results are grouped by size band, outcome and shape tag, with example rows, worst
first. These are similarity gaps, not correctness defects. Inspect the output
before acting on one.

## Sweep and speed

A quality loop for one decompiler under development:

```bash
target/release/freshbench sweep run data/m1 --cli <decompiler-cli> --repo <repo> --label main
target/release/freshbench sweep report runs/main
target/release/freshbench sweep diff runs/main runs/fix
```

* `run` writes `runs/<label>/` with `meta.json` (CLI sha256, commit, scorer id,
  function-set id, timings), one checkpoint per binary, and `rows.jsonl`. An
  interrupted run resumes from its checkpoints; a resume with another CLI or
  function set is refused.
* A call that crashes or times out is bisected until the failing function is
  alone; the other functions of the binary keep their output.
* `diff` compares output hashes first. Identical outputs are not compared on score.
  It refuses runs scored by different scorers.

Every tool run is timed in Rust: wall time, CPU time of the process tree, and peak
resident memory. CPU time is the figure to compare between tools.

```bash
target/release/freshbench speed results/ boundaries/
```

Decompiling costs far more than scoring. A warm score cache makes a before/after
comparison rescore only the rows whose output changed.

## Layout

| path | what |
|---|---|
| [`crates/freshbench/`](crates/freshbench/) | the scorer and CLI (Rust) |
| [`crates/rust-joern/`](crates/rust-joern/) | vendored rust-joern (Apache-2.0); see its `VENDORED.md` |
| [`adapters/`](adapters/) | decompiler adapters and their contract |
| [`corpus/`](corpus/) | pinned corpus manifests and digests |
| [`selection/`](selection/) | candidate enumeration and project lists |
| [`ci/`](ci/) | tool pins, tool registry, qualification and gate scripts |
| [`docs/`](docs/) | DecBench compatibility audit; [proposed RE tool-completeness tracks](docs/rfc-re-tool-tracks.md) (RFC, not implemented); [AI decompiler track](docs/rfc-ai-track.md) (RFC, deferred); [M2 corpora](docs/rfc-m2-corpus.md) (`m2-go` and `m2-c` published, `m2-cpp` decided, the rest proposed); [global RE tool catalog](docs/re-tool-catalog.md) (discovery inventory, nothing measured) |
| [`.github/workflows/`](.github/workflows/) | tests, qualification, evaluation, Pages |
| [`assets/`](assets/) | the logo (`logo.svg`) |

This README is also in [Korean](README.ko.md) and [Simplified Chinese](README.zh-CN.md).
English is authoritative: a change to this file is made in all three in the same pull
request, and `ci/test_readme_i18n.py` checks that their structure, commands and links match.

## Prior work and license

FreshBench's metric families follow [DecBench](https://github.com/Noelo-Lab/decbench)
(Noelo-Lab): control-flow graph edit distance against the source, type recovery
against DWARF, recompilation byte match, and a Union of perfect scores. The
implementation is independent: it uses no DecBench code. For the second CFG family
it vendors [rust-joern](https://github.com/Noelo-Lab/rust-joern) (Apache-2.0),
but scores its graphs with FreshBench's GED, so its scores are not DecBench scores.
DecBench's maintainer agreed to this reuse of its metric design on 2026-11-25, with
one request we keep: be honest about duplication. The scoring defects DecBench
found are tracked against this implementation, each with its status and a
regression test, in
[`docs/decbench-compatibility-audit.md`](docs/decbench-compatibility-audit.md).

See [`NOTICE`](NOTICE) for attribution.

Harness: Apache-2.0 ([`LICENSE`](LICENSE)). Corpus files keep their projects' licenses.
