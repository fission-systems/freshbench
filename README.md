# FreshBench

[![test](https://github.com/fission-systems/freshbench/actions/workflows/test.yml/badge.svg)](https://github.com/fission-systems/freshbench/actions/workflows/test.yml)

FreshBench is a static decompiler benchmark. It measures how close a decompiler's
output is to the original C function, and it shows each decompiler where it can
improve. It does not measure whether the output is correct.

It uses recent, license-clean C programs chosen to lie outside the corpora
decompilers are usually tuned on. DecBench's functions are excluded by
fingerprint, which lowers the chance that a tool has seen a function; it does not
prove it. FreshBench has its own ground truth and metrics, written in Rust in
[`crates/freshbench`](crates/freshbench/).

> **Status (2026-11-25):** The scorer, CFG builders, GED, type and recompile
> metrics, `gaps` and manifests are implemented and tested. The M1 corpus is
> published ([`corpus/m1`](corpus/m1/README.md)). Tool results on M1 are in progress.

![FreshBench pipeline](assets/pipeline.svg)

## Contents

- [Quick start](#quick-start)
- [What is measured, and what is not](#what-is-measured-and-what-is-not)
- [How GED is computed](#how-ged-is-computed)
- [Corpus M1](#corpus-m1)
- [Publication](#publication)
- [Sample set](#sample-set)
- [Truth artifact](#truth-artifact)
- [Improvement targets](#improvement-targets-freshbench-gaps)
- [Sweep and speed](#sweep-and-speed)
- [Layout](#layout)
- [Prior work and license](#prior-work-and-license)

## Quick start

```bash
cargo build --release --locked -p freshbench
target/release/freshbench --help

# Check the corpus you downloaded against the pinned manifest
target/release/freshbench manifest verify data/m1 corpus/m1/manifest.jsonl.gz
```

Tests and lints (run from the repository root; see [`AGENTS.md`](AGENTS.md)):

```bash
cargo fmt -p freshbench --check
cargo clippy --locked -p freshbench --all-targets -- -D warnings
cargo test --locked -p freshbench
```

The minimum supported Rust version is 1.90 (`rust-version` in `Cargo.toml`).

### Optional error reporting (Sentry)

Build with `--features sentry` to report panics to Sentry. Nothing is sent unless
both variables are set at run time:

```bash
FRESHBENCH_SENTRY=1 SENTRY_DSN=<project DSN> target/release/freshbench <command>
```

Without the feature, no Sentry code is compiled. With it, reporting stays off
until both variables are set, and only panics are reported (errors a command
returns are not).

What a report contains is an allowlist in `crates/freshbench/src/telemetry.rs`:
the exception type (`panic`), the panic location as `file:line` when the file is
FreshBench's own source, the Rust standard library or a crates.io dependency,
stack frames reduced to function names in FreshBench, the standard library or
Rayon (others read `<other>`) with the same file rule, and release, environment,
level, timestamp and SDK version. The panic message is never sent, because it can
hold whatever the code was looking at; it is replaced by `panic at <location>`.
Paths outside those three forms, other tags, extra data, contexts, breadcrumbs,
loaded modules, host and user details are dropped. Binaries, corpus source,
decompiled output and memory are never read into a report, and no environment
variable is besides the opt-in pair, `SENTRY_RELEASE`/`FRESHBENCH_RELEASE` (kept only
as `freshbench@<version>`) and `SENTRY_ENVIRONMENT` (kept only from a fixed list).
The scrub is tested, not proven: a value shaped exactly like a FreshBench source
path or function name in a stack frame is kept, since those come from the
binary's own debug information.

Measurements run with telemetry off. `decompile`, `boundaries` and `sweep run`
refuse to start while `FRESHBENCH_SENTRY`, `FISSION_SENTRY` or `SENTRY_DSN` is
set, because the measured tool inherits the environment and its timings and
output must not depend on error reporting. Debug a crash in a separate,
instrumented run of another command (for example `score` or `rescore`), and never
publish numbers from it.

The repository secrets `SENTRY_ORG`, `SENTRY_PROJECT` and `SENTRY_AUTH_TOKEN` are
reserved for uploading releases and debug files; no workflow uses them yet.
`SENTRY_ORG` is the Sentry organization slug (`fission-systems`). It is a Sentry
setting, not the GitHub organization; the two names happen to be the same here.

## What is measured, and what is not

**Measured:** how close the output is to the source, and a static agreement
signal against the binary.

![What each metric compares](assets/metrics.svg)

**Ranked.** The main metrics are GED distance from the source (mean, median and
rows at 0, over the rows the tool scored), coverage (the share of rows it
scored, ranked on its own) and function boundaries (start F1 and exact ends of
the functions a tool finds by itself, with and without unwind tables). Speed is
reported next to them.

A row without a score is not charged into the distance. Charging it the source
graph (nodes plus edges, its distance to an empty output) made failing score
better than any output farther from the source than that: in sweep a3615ac00, on
5 x86_64 projects, 8-15% of each tool's scored rows were (#78). So the distance
is always shown next to coverage, and also over the rows every tool scored, the
same functions for every tool: a tool that emits only easy functions ranks well
on distance, but shows it in coverage and on common rows.

**Auxiliary.** Perfect rates, Joern GED, types, recompilation (byte match) and
recovery (constants, strings, imported calls, member accesses) are shown but not
ranked.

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

**Line mappings are required.** Every decompiled function must come with the
tool's own line mappings (which instructions each output line came from) and,
for types, its variables with ABI argument positions and stack slots. Addresses
are checked against the function's instructions. An output with no valid line
mapping is not scored. Types are matched to DWARF through this evidence only,
never by reading the C text. GED still reads the output's C, since structure is
what it measures.

**No fixups.** Every metric reads the output exactly as printed. FreshBench does
not rewrite keywords, define pseudo-types, inject declarations or repair code
before compiling or parsing it. Output that needs a declaration it did not print
fails to compile, and that counts against the decompiler that printed it. The
only uniform inputs are the compiler flags (`-w -fpermissive -std=gnu17
-fno-builtin` plus the build's own) and the rule for choosing the scored function:
the function with the source's name, else the only function defined in the output.

**Not measured: correctness.** GED sees only graph shape. A function that prints
the wrong constant, the wrong argument or an invented call can score perfect, and
recovering missing code can make the score worse. Call-site agreement checks that
each call is printed once, not that its arguments are right. A better score is
not evidence that a change is correct, and a worse one is not evidence that it
is wrong.

**Proposed, not implemented:** tracks that measure what a reverse engineer's tool recovers
beneath the decompiler (call graph, jump tables, cross-references, robustness), with truth from
compiler and linker metadata and no composite score, are described in
[`docs/rfc-re-tool-tracks.md`](docs/rfc-re-tool-tracks.md). Nothing in it changes today's metrics.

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

## Corpus M1

| milestone | languages | architectures | compilers | optimization | status |
|---|---|---|---|---|---|
| **M1** | C | x86-64, i686, AArch64, ARMv7 (Thumb-2, hard float) | GCC 16.2.0, Clang 23.1.6 | O0 O1 O2 O3 Os O2-noinline | published ([`corpus/m1`](corpus/m1/README.md)); tool results in progress |
| M2 | C++, C | + PE/PDB | + MSVC, MinGW-w64 | | planned |
| M3 | Rust, Go | | rustc, gc | | planned; no C source CFG, so binary-grounded signals only |

How C++, Rust and Go corpora could be added, with feasibility probes and the decisions the
owner has to take, is proposed in [`docs/rfc-multilang-corpus.md`](docs/rfc-multilang-corpus.md);
the M2 and M3 rows above remain the plan until it is decided.

M1 has 20 projects, 285,875 rows (functions per build), and 7,885 distinct source
functions. Rows overstate distinct functions because projects copy code between
files; see [how many functions M1 really is](corpus/m1/README.md#how-many-functions-this-really-is).

Rules:

* **Fresh, licensed sources.** Only GitHub projects with an OSI license. Each
  project's license file, SPDX id and commit ship with the dataset. GPL binaries
  ship with their preprocessed sources and upstream commit. No malware.
* **One exact toolchain per binary.** The build image is pinned by digest. Each
  manifest entry records the compiler version line, target and flags.
* **Stripped input only.** Decompilers see stripped copies. Names, addresses and
  types come from the unstripped original, for grading only.
* **Static only.** No corpus binary is executed.
* **Same functions across the matrix.** Selection order is
  sha256(`project/source/name`), independent of architecture and compiler.

Corpus files and results are on Hugging Face at a pinned revision
(`sjkim1127/freshbench-v2`, from M1 on). This repository holds only the manifests,
hashes and documentation. Git LFS is not used.

## Publication

The GitHub Pages workflow ([pages](../../actions/workflows/pages.yml)) builds the
public leaderboard from the completed `evaluate` runs listed in
[`ci/leaderboard_runs.json`](ci/leaderboard_runs.json). A push to `main` that
changes that file rebuilds and deploys the leaderboard. A manual dispatch can
supply other run IDs. The workflow downloads only the pinned M1 target manifests,
verifies their SHA-256 digests, and checks that at least two registered non-LLM
tools have a row for every M1 target. Explicit failed or unsupported rows count;
absent rows do not pass the gate. A run list that fails the gate deploys nothing,
so the currently published ranking stays as it is.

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
* Deduplicated views (one function per renamed-clone group) are published next to
  the all-row view.

A full rerun of M1 is one dispatch of the [sweep](../../actions/workflows/sweep.yml) workflow on
`main`. It tags the commit, starts every `evaluate` run from that tag, and
[sweep-collect](../../actions/workflows/sweep-collect.yml) checks the runs with the same gate once
they are done. When the gate passes it publishes them through the pages workflow and records the
run list in an issue; when it refuses, nothing is published and the issue says why.

Pinned tools are not run again on unchanged input: a sweep takes a binary's output from an earlier
run when the tool, its version and adapter, its environment, the harness, the binary, the requested
functions and the limits are all the same, and scores it again. Each job's `provenance.json` names
the run every reused output came from, the speed numbers of a reused binary are those measured
then, and Fission always runs. The key and its checks are in
[`reuse.rs`](crates/freshbench/src/reuse.rs) and the publication gate.

A manual dispatch with `deploy` false only produces the `leaderboard-preview`
artifact for inspection. The landing page is deployed from `site-bootstrap/` when
that directory changes on `main`; it contains corpus statistics and no rankings.

## Sample set

A full M1 sweep takes about 20 hours. The sample set is a fixed, small part of M1
for checking one tool (typically a local build of a decompiler) in minutes first.
**It is never a ranking**: a sample result is labelled "sample set, N rows, M
distinct functions — not the leaderboard", the publication gate refuses it
(`ci/leaderboard_gate.py`), and a tool's number on it says little about its
number on M1.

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
  (with `SAMPLE.json` marking the directory as a sample).
  Measured once, Fission (quick-release build, `--jobs 2`) on the whole sample: 910
  rows, 48 binaries, 26.5 minutes of wall time on a Mac that was running other
  builds at a load average of ~150, 9.5 minutes of CPU (decompile 24 min, scoring 2.4
  min). On an idle machine expect about the CPU time divided by `--jobs`.
* **Next to other tools.** Download the `eval-*` artifacts of the last sweep
  (`gh run download <run> -p 'eval-*' -D sweep/`) and add `--others sweep/`: their
  outputs for the sample's binaries are rescored by the same scorer (so every tool is
  scored by one scorer id; rows are not copied) and shown beside yours with the
  95% interval and sample size. The report names each imported tool's version,
  evaluate run and artifact date (from the artifacts' `provenance.json`; the date is
  the file's, so the download time) and says that their outputs came from full
  address lists and yours from the sample's. Two versions of one tool in the
  artifacts are refused. Outputs left in `sample-run/root/results` by an earlier
  run are deleted when `run` starts. If the artifacts lack some binaries, the report is
  restricted to the rows every tool has and says PARTIAL.
* **On the site.** The sample has a section of its own, `/sample/` (linked from the leaderboard's
  navigation as "Sample set (not a ranking)"), headed "Sample set (m1-sample-v1: 910 rows, 786
  distinct functions, 48 builds) — not a ranking". It is never part of the leaderboard: no row of it is in the
  official table, its ranking, its Pareto chart or the dedup view, tools are listed alphabetically, and
  `freshbench report` refuses sample data (a `SAMPLE.json` marker or `"sample": true` provenance), as
  does the publication gate (`refuse_sample`, unchanged). The page shows, for each tool, its version, the
  run and date its output is from, the scorer id, scored/rows and the perfect rate and mean GED with
  their 95% intervals over unique functions (#84), and it separates two kinds of tool:
  1. *run on the sample*: Fission, started by the workflow on the sample's addresses (about 20 per binary);
  2. *rescored from sweep outputs*: the other tools, taken from the newest fully successful sweep's `eval-*`
     artifacts with `--others` and rescored by the same scorer. Their sweep jobs asked for every selected
     function of the binary (up to 300), so the two kinds are not like for like (see above).

  It is produced by the manually dispatched [sample](../../actions/workflows/sample.yml) workflow
  (`sample run` and `sample site`; no schedule, no pull-request trigger), which uploads the
  `sample-preview` artifact and, with `publish`, `sample-site`; it never dispatches `pages.yml`. The section
  reaches the site in one of two ways:
  1. *With any official deploy.* Every `pages.yml` build (and its landing-page bootstrap), after the gate,
     copies the `sample-site` of the newest successful `sample.yml` run on main into `site/sample/`
     (`ci/fetch_sample_section.py`; workflow file, branch, event and head repository are checked and the
     artifact must be exactly `index.html`, `results.json` and `SAMPLE.json`), because a Pages deploy replaces the whole site.
  2. *Before any official deploy.* While no official leaderboard has ever been deployed, a publishing run
     also deploys the landing page plus `/sample/` itself (`sample-deploy.yml`, called by `sample.yml`).
     It refuses, and does nothing, when the live `summary.json` exists, when any `pages.yml` run has ever
     had a successful `deploy` job, or when any `pages.yml` or `sweep-collect.yml` run is queued, in
     progress, waiting, requested or pending (`ci/sample_only_guard.py`, checked in `build` and again immediately
     before the deploy step; fails closed). It uses its own concurrency group, so it cannot cancel a queued
     official run, and it deploys exactly its own run's section, never an older one. After the first sweep is
     published it refuses permanently and the section rides with official deploys. The residual window is the
     few seconds between its last check and the Pages call.

  The other tools' outputs (`ci/sample_sweep.py`): `sweep=latest` takes the newest sweep whose evaluate runs
  all succeeded. If there is none, or the artifacts cannot be downloaded (e.g. HTTP 503 egress limit), Fission
  runs alone and the page says plainly why. `sweep=<id>` uses only that sweep's successful runs and is
  labelled PARTIAL with the missing arch/track runs; there is never a silent fallback to another sweep.
  A section older than its artifact's 90 days drops out of the next official deploy.
  Locally: `freshbench sample site sample-run --info info.json --out DIR`.
* **A regression gate for your tool** (optional, no baseline is checked in, since one
  would pin a tool version): `sample baseline sample-run/rows/<tool>.jsonl --out base.json`
  on a good build, then `sample check <rows> --baseline base.json` fails when
  the perfect count or the number of scored rows drops, and prints the total
  distance on the rows both scored next to the perfect count.
* `freshbench sweep run sample-run/root ...` also works on the sample root for the
  Fission loop (resume, `sweep diff`).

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
| [`docs/`](docs/) | DecBench compatibility audit; [proposed RE tool-completeness tracks](docs/rfc-re-tool-tracks.md) (RFC, not implemented); [AI decompiler track](docs/rfc-ai-track.md) (RFC, deferred) |
| [`.github/workflows/`](.github/workflows/) | tests, qualification, evaluation, Pages |
| [`assets/`](assets/) | diagrams used in this README |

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
