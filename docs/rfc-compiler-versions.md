# RFC: compiler versions as a measured axis

Status:

* **Proposed, nothing decided.** Section 10 lists the decisions requested.
* Nothing was built, run or dispatched for this RFC. It changes no scoring code, scorer id,
  corpus, manifest, workflow or published number.
* Facts are as of 2026-12-21, `origin/main` at `d0a1149`.

Marks used in this RFC:

* **measured**: read or counted by the command or file given.
* **paper estimate**: arithmetic on measured inputs, with the assumption stated.
* **from memory; verify**: not checked.

## Contents

1. [Summary](#1-summary)
2. [The problem](#2-the-problem)
3. [What exists today](#3-what-exists-today)
4. [Evidence so far](#4-evidence-so-far)
5. [Design](#5-design)
6. [Probe before any build](#6-probe-before-any-build)
7. [Scope and cost](#7-scope-and-cost)
8. [Proposed `AGENTS.md` changes](#8-proposed-agentsmd-changes)
9. [Risks](#9-risks)
10. [Decisions requested](#10-decisions-requested)
11. [Implementation order](#11-implementation-order)

## 1. Summary

Every FreshBench number is a measurement of a tool on binaries one compiler version produced.
M1 was built with GCC 16.2.0 and Clang 23.1.6 only (`corpus/m1/toolchains.txt`, measured). A
different version changes the code generated from the same source (inlining, block layout,
switch lowering, tail calls, idioms), the DWARF the truth is read from, which functions survive
to be selected, and, through the compiler's predefined macros, even the preprocessed source the
GED truth is built from. A tool's score, and possibly its rank, can move with the version, and
nothing today measures how far.

This RFC proposes to measure it, not to average it away:

* A **version variant** of a corpus is the same projects, commits, flags, build scripts, sysroot
  and selection rule, built with another pinned compiler version. Only the compiler changes. A
  variant is its own corpus id, with its own manifest, truth and qualification; nothing is
  reused from the primary build.
* The versions are chosen by a rule fixed before any build and before any tool runs (section
  5.2), never by looking at scores.
* The comparison is on the **matched population**: functions selected in every version whose
  preprocessed source is byte-identical across versions (section 5.3). Rows outside it are
  counted and reported, never dropped silently.
* The output is a **sensitivity report** per tool and metric: paired differences with
  confidence intervals, rows that flip, and rank stability across versions (section 5.5). It
  is published on its own page; the headline ranking stays on the primary toolchain (section
  5.6).
* A probe (section 6) measures the matched population's size before anything is built at
  corpus scale.
* What the report shows is bounded by what was measured: the versions in the set, the matched
  rows, one tool version. It is not evidence about other compilers, versions, flags or binaries
  (section 5.9).

## 2. The problem

**What a compiler version changes** (from memory; verify per case in the probe):

| layer | what can change between versions | metrics affected |
|---|---|---|
| code generation | inlining and outlining decisions, loop rotation and unrolling, switch lowering (jump table, bit test, binary search), tail calls, if-conversion, block order, cold splitting (`.cold` parts), vectorization, idiom choice (e.g. `cmov` vs branches) | GED, Joern GED, CFG agreement, branching, boundaries, recompile, RE tracks |
| function population | a function inlined everywhere in one version and kept in another; identical-code folding | the population itself: which rows exist |
| DWARF | location lists, `DW_TAG_call_site` coverage, inlined-subroutine trees, DWARF 5 forms, type DIEs | types (scored against DWARF), boundaries truth, dynamic static audit |
| preprocessing | `__GNUC__`, `__clang_major__`, `__has_builtin` and feature macros select different source in headers and project code | the GED truth (built from the preprocessed source, `build/fbcc.py` re-runs the same compiler with `-E`) |
| relocations | which relocations the assembler keeps, section layout | RE-track truth |

**Why it matters.**

* *Measurement correctness.* A claim "tool A is better than tool B" holds for GCC 16.2.0 and
  Clang 23.1.6 binaries. Users decompile binaries from many compilers: distribution defaults
  lag the newest release (from memory; verify: Ubuntu 24.04 ships GCC 13, Debian 13 GCC 14,
  RHEL 9 GCC 11). A ranking that holds only on the newest compiler is narrower than it looks.
* *Fairness.* A tool tuned to one version's idioms gains on that version only. With one version
  pinned, that gain is indistinguishable from general quality.
* *Reproducibility* is not at stake: the version is pinned and recorded (section 3). The gap is
  generality, not determinism.

## 3. What exists today

Measured in the repository:

* **The version is pinned.** M1's build image is pinned by digest (`corpus/m1/README.md`,
  `ci/pins.env` `BUILD_IMAGE_CROSS`), GCC 16.2.0 and Clang 23.1.6 are built into it, and every
  manifest entry carries `compiler_version` and `flags` (`corpus/m1/manifest.jsonl.gz`).
* **One version per family.** `build/fbcc.py` hardcodes `GCC_VER = "16.2.0"`; cross Clang uses
  the cross GCC's crt files and libgcc (`--gcc-install-dir=.../16.2.0`). A Clang variant
  therefore shares GCC 16's runtime objects, which keeps everything but the compiler fixed.
* **The producer is checked, its version is not.** `prepare::producer_ok` checks the family and
  the optimization flags in `DW_AT_producer`; the version is held by the image digest, not read
  back from the binary.
* **Recompile toolchain identity.** Each recompile line records the toolchain that measured it
  (`recompile::identify`), and `load_table` and `ci/leaderboard_gate.py` refuse two toolchains
  for one build (`docs/decbench-compatibility-audit.md`, #127).
* **Milestones are immutable.** Changing the compiler set makes a new milestone
  (`corpus/AGENTS.md`); M1 is frozen (`docs/rfc-m2-corpus.md`, decided 2026-12-09).
* **Compiler family is already an axis**, GCC and Clang, but no report compares the two on the
  same functions.

## 4. Evidence so far

There is no measurement across versions. The nearest evidence is the family split in an
existing sample run (measured: the row files of sample run 50107850847, scorer
`26c1ce78aa6e79f2`, 10 tools, 910 rows, 452 GCC and 458 Clang):

| tool | GED perfect, GCC rows | GED perfect, Clang rows | types perfect, GCC | types perfect, Clang |
|---|---:|---:|---:|---:|
| angr | 28.3 % | 26.4 % | 34.7 % | 29.0 % |
| borer | 23.7 % | 21.2 % | 24.6 % | 24.0 % |
| fission | 18.4 % | 18.8 % | 24.3 % | 30.1 % |
| ghidra | 28.5 % | 25.3 % | 15.5 % | 20.5 % |
| ghidra-rs | 24.1 % | 22.1 % | 13.5 % | 15.9 % |
| kuna | 29.2 % | 24.9 % | 36.9 % | 33.4 % |
| r2dec | 17.0 % | 18.6 % | 2.0 % | 2.4 % |
| r2sleigh | 10.6 % | 10.5 % | 18.1 % | 17.2 % |
| unlace | 32.5 % | 25.8 % | 39.4 % | 33.6 % |
| zword | 24.3 % | 22.7 % | 11.9 % | 12.7 % |

* Ordered by GED-perfect rate, 41 of the 45 tool pairs keep their order between the two
  subsets and 4 swap; the first place differs (unlace on the GCC rows, angr on the Clang rows).
* The type metric moves by up to 6 points in either direction, and not in the same direction
  for every tool.

**This is not a paired comparison.** The sample is drawn so that a function rarely appears in
two builds: only 3 of its 907 distinct (project, arch, config, source, function) keys are
selected under both compilers. The two subsets are different functions, so the table mixes the
compiler effect with the functions' difficulty. It shows that the axis can move rankings; it
does not measure by how much. Section 5 is designed to remove that confound.

## 5. Design

### 5.1 Terms

* **Primary toolchain**: the compiler versions a corpus is built and ranked with (M1: GCC
  16.2.0, Clang 23.1.6).
* **Version variant**: the corpus rebuilt with one other pinned version of one family, all else
  equal. Named `<corpus>+<family><major>` (for example `m2-c+gcc14`).
* **Version set**: the primary plus the variants of one corpus.

### 5.2 Which versions (rule, fixed before any build)

The version set is chosen by a rule written into `selection/<corpus>/versions.json` before any
variant is built and before any tool runs on one. Options (CV-D1):

* **(a) Previous majors.** For each family, the newest patch release of each of the two majors
  before the primary at the corpus's snapshot date (for M1's primary: GCC 14 and 15, Clang 21
  and 22; from memory; verify the releases). Simple, version-distance is the variable.
* **(b) Distribution defaults.** The default compiler of named long-term distributions at the
  snapshot date (for example Ubuntu LTS, Debian stable, RHEL). Closer to binaries in the wild,
  but the set mixes old majors with distribution patches, and building a distribution's
  patched compiler from source is a different pinning problem.
* **(c) Both**, deduplicated by version.

Recommended: **(a)**. It isolates one variable (compiler version, upstream source, same build
recipe as the primary) and its rule needs no judgment. (b) can follow as a separate rule once
(a) shows how large the effect is.

Every variant compiler is built from its release tarball, pinned by SHA-256, in a pinned image,
the way the primary is (`build/Dockerfile.cross`). Sysroot, glibc headers, binutils, crt files
and libgcc stay the primary's. A variant compiler that cannot build a project with them is a
qualification failure of that (project, variant), recorded, not a reason to change the sysroot.

### 5.3 Population: the matched rows

Function selection already orders by `sha256(project/source/name)` and keeps the same functions
on every build where they survive (`corpus/m1/README.md`). A variant applies the same rule to
its own build. Then, per (project, arch, family, config):

* **matched**: selected in the primary and in every variant of that family, and the function's
  preprocessed source is byte-identical in all of them;
* **unmatched, absent**: not selected in at least one version (inlined, folded, or failed to
  build);
* **unmatched, source differs**: selected everywhere but its preprocessed source differs (a
  version macro selected other code), so the GED truth is a different graph.

The sensitivity metrics (5.5) are computed on matched rows only. The other two counts are
reported per version, because a version that removes functions changes what a decompiler is
asked to do; that is part of the finding, not noise.

Cross-family pairs (a GCC row with a Clang row of the same function) are matched the same way,
which gives the family comparison of section 4 without its confound.

### 5.4 Truth per variant

Every truth is regenerated from the variant's own build: the preprocessed sources, the selected
functions and their source graphs, DWARF types, boundaries truth, RE-track packs, and for the
dynamic track any workload's static truth. Nothing from the primary is reused, even for matched
rows (their binary side differs). Each variant has its own `corpus.json`, manifest and
qualification record. `prepare` checks the variant's compiler version in `DW_AT_producer`
against the manifest, which `producer_ok` does not do today (new check).

### 5.5 Sensitivity metrics

For each tool and each existing metric (GED perfect, Joern GED, branching, types, recompile,
boundaries, RE tracks where the corpus has them), on matched rows:

* **Paired difference**: variant minus primary, per row, aggregated with the same deterministic
  bootstrap the reports already use (fixed seed), giving an estimate and a 95 % interval.
* **Flips**: rows whose status changes (pass to fail, fail to pass), with their tags, so a
  regression can be traced to a code-generation pattern.
* **Rank stability**: the ranking per version on the matched rows, Kendall's tau between each
  variant and the primary, and which rank-overlap groups change.
* **Binary drift (tool-independent)**: for matched rows, how the binary side changed between
  versions: instruction count, basic blocks, edges of the binary CFG, whether the function was
  split into parts. A tool that loses ground on rows whose binary did not change is a different
  finding from one that loses ground where the code changed.

Identity rules: one tool version and one scorer id across the whole version set (a run that
mixes them is refused, as `load_table` refuses mixed scorers today); rows of different corpus
ids never enter one table; a missing variant makes the report partial and says so.

### 5.6 Publication

* The headline ranking stays on the primary toolchain. No ranking averages versions.
* A separate **compiler-version page** per corpus shows the sensitivity report: per tool and
  metric the paired differences, the flips, rank per version and tau, the matched, absent and
  source-differs counts. It is unranked, like the dynamic track's page
  (`docs/rfc-dynamic-analysis.md`, D10).
* Every number carries the provenance of the runs that produced it; the page names the
  version set's rule.
* The page states its scope next to the numbers, in fixed wording (section 5.9), and never
  calls a tool "robust to compiler versions" or "version-sensitive" without the versions,
  matched rows and tool version the statement is about.

### 5.7 Recompilation

The recompile metric must compile a tool's output with the compiler of the row's build; for a
variant row that is the variant compiler. Today's code does not guarantee that for a variant:

* `ToolchainSource::for_build` (`crates/freshbench/src/recompile.rs`) selects a toolchain by
  (arch, compiler) only. It takes no compiler version, so an image with several GCC versions
  would still hand every GCC build the same `fbcc-gcc`.
* `identify` records the toolchain's version line in every recompile line (#127), and
  `load_table` (`crates/freshbench/src/rows.rs`) refuses a table whose recompile lines name two
  toolchains for one (arch, compiler) build. Nothing compares that version with the build's
  pinned `compiler_version` in the manifest. A variant consistently recompiled with the
  primary's compiler passes both checks.

Variants therefore need two changes before any recompile number of a variant is published:

1. **Version-aware selection.** The toolchain for a build is chosen by (arch, compiler,
   compiler version), the version read from the corpus manifest; a source without that version
   cannot rebuild the row, which is then not measured with its reason, as an unsupported
   architecture is today.
2. **A version check.** A recompile line whose toolchain's version is not the build's pinned
   `compiler_version` is refused, in the recompile run and again in `load_table`, so a stale
   or mismatched side file cannot enter a table.

For the primary toolchain this check is also missing today; it holds only because the build
image carries one version per family. Adding it is a correctness gain independent of variants.

### 5.8 The dynamic track

`d1` workloads are M1 binaries (`docs/rfc-dynamic-analysis.md`, D2). A variant's binaries are
new workloads and go through the d1 gate like any other; out of scope until a corpus has
variants.

### 5.9 What the report does not claim

A sensitivity report is a measurement on a finite set of builds, not a property of a tool. It
supports one form of statement:

> On the matched rows of corpus X, between compiler versions V1 ... Vk of one family, tool A
> (version T, scorer S) changed by Δ on metric M (95 % interval), and its rank among the tools
> measured agreed with the primary's at Kendall's tau τ.

It does not support any of the following, and the page, the RFC follow-ups and any summary of
them must not state them:

1. **Versions outside the set.** Compiler versions are not points on a continuous scale: one
   changed pass or heuristic can reverse a result between two adjacent releases. No result is
   interpolated between measured versions or extrapolated beyond them, and nothing is said
   about other compilers (MSVC, ICC, vendor forks) or other families. A tool that agreed across
   GCC 14, 15 and 16 has no measured behaviour on GCC 11 or GCC 17.
2. **Rows outside the matched population.** The matched rows are the functions whose
   preprocessed source is the same in every version. Code that version macros, builtins or
   header changes reach, where version effects are plausibly largest, is excluded by
   construction. Stability on matched rows is therefore not stability on the corpus; the
   absent and source-differs counts (5.3) are published so the size of what was left out is
   visible, but they do not remove the bias.
3. **The tool alone.** A version changes the binary and the truth together (DWARF quality,
   call-site coverage, selection). A score difference is a property of (tool, binary, truth),
   not of the tool. Binary drift (5.5) helps separate the two; it does not prove the cause.
4. **Other build axes and other binaries.** Flags, optimisation levels, LTO, PIE, linker,
   libc headers and the corpus's projects are held fixed. Nothing is said about other
   settings of them, or about binaries unlike the corpus (firmware, vendor builds, obfuscated
   or packed code, other languages).
5. **Other tool versions.** A result holds for the tool version measured. A later version may
   be tuned to one compiler's idioms; a new tool version is a new measurement.
6. **Absence of an effect.** An interval that includes zero means the effect was not resolved
   at this population size, not that the tool is insensitive. The page says "not resolved"
   and shows the interval; it never says "no effect" or "robust".

Agreement across a version set is evidence that a ranking is not an artefact of one compiler
release. It is weaker than a proof, and the page presents it as such: the scope sentence above
is printed with every table, filled in with the measured values.

## 6. Probe before any build

Before any decision about corpus-scale builds, a probe measures what the design depends on.
No tool runs.

* Scope: the projects of the pinned sample set, x86_64 only, all six configs, GCC 14, 15, 16
  and Clang 21, 22, 23 (or the set CV-D1 chooses).
* Measure per (project, family, config): build success per version; functions selected per
  version; the matched share; the source-differs share and the macros that caused it; binary
  drift on matched functions (instruction and block counts).
* Output: a table and a recommendation for whether the matched population is large enough for
  intervals that can separate tools (paper estimate: with a matched population the size of the
  sample set, about 450 rows per family, a difference of 5 points in a rate near 25 % is about
  1.7 standard errors if the paired outcomes were uncorrelated, and about 2.4 if they correlate
  at 0.5, as rows of the same function plausibly do; resolving 5 points at 2 standard errors
  without correlation takes about 600 matched rows).

## 7. Scope and cost

* **M1 gets no variants**: it is frozen. Variants are for the next C corpus (`m2-c` in
  `docs/rfc-m2-corpus.md`) or a corpus decided later.
* **Builds** (paper estimate): each variant is one more build of the corpus for one family,
  the size of one family's share of `qualify-arch`. With (a), four variants per corpus: two
  per family.
* **Tool runs** (paper estimate): each variant adds one sweep of every tool over its rows. A
  sample-sized version set (the sample's functions under five extra toolchains) adds five
  sample runs per tool; at corpus scale, four extra sweeps.
* **Storage**: binaries, stripped binaries, sources and truth per variant on Hugging Face,
  roughly one family's share of the primary's 13.6 GB each for M1-sized corpora (paper
  estimate from `corpus/m1/README.md`).

## 8. Proposed `AGENTS.md` changes

Under "Evaluation population and failures":

> A score is conditional on the corpus's toolchain. Rows built by different compiler versions
> belong to different corpus ids and never enter one table. A comparison across versions is
> made only on the matched population (same function, selected in every version, identical
> preprocessed source), reports the rows outside it, and never changes the headline ranking.
> Version sets are chosen by a rule fixed before any build. A cross-version result is stated
> only for the versions, matched rows and tool version measured; it is never extrapolated to
> other versions, compilers, build settings or binaries, and an unresolved difference is not
> reported as robustness.

## 9. Risks

* **Choosing versions after seeing scores** would let the axis favour a tool. Mitigation: the
  rule is committed before any variant build (5.2), and the version set is never edited after
  a verdict exists; a change is a new rule.
* **Small matched population.** Aggressive inlining at O2/O3 can leave few matched rows.
  Mitigation: the probe (section 6) measures it first; reports carry intervals and counts.
* **Old compilers and new headers.** GCC 14 with the primary's glibc headers may fail on some
  projects. Mitigation: recorded as qualification failures per (project, variant); the
  population difference is reported.
* **Cost.** Each variant multiplies builds and sweeps. Mitigation: start at sample scale.
* **Overreading the report.** A stable rank across three releases invites the claim "robust
  to compiler versions". Mitigation: the fixed scope sentence and the prohibited claims of
  5.9, printed with every table; "not resolved" instead of "no effect".
* **Confusing family with version.** GCC and Clang differ far more than two GCC majors.
  Mitigation: family and version are reported separately; a version comparison never crosses
  families.

## 10. Decisions requested

| id | question | options | recommendation |
|---|---|---|---|
| CV-D1 | which versions | (a) previous two majors per family; (b) distribution defaults; (c) both | (a) |
| CV-D2 | where first | the probe (section 6) on the sample's projects, then decide; or variants of the next C corpus directly | probe first |
| CV-D3 | matched population | require identical preprocessed source (strict); or match by (project, source, name) only | strict |
| CV-D4 | publication | a separate unranked page, headline unchanged; or a version-averaged ranking | separate page |
| CV-D5 | primary toolchain of future corpora | newest release at the snapshot date (as M1); or a distribution default | newest release |
| CV-D6 | `AGENTS.md` | add the text of section 8 (including the claim scope of 5.9) | add it |

## 11. Implementation order

After the decisions, each step its own pull request:

1. `selection/<corpus>/versions.json` (the rule) and the variant compilers in a pinned image.
2. The probe (section 6) as a manual workflow; its table committed to this RFC.
3. `prepare`: the version check in `DW_AT_producer`; variant corpus ids in `ci/corpora.py`.
   Recompile: version-aware toolchain selection and the version check of 5.7, with
   regression tests (a recompile line of the wrong version is refused).
4. The matched-population index and `freshbench report --versions` (paired differences, flips,
   tau, binary drift, the scope sentence of 5.9 filled in), deterministic and tested on
   fixtures.
5. Variant builds of the chosen corpus, then sweeps, then the page.
