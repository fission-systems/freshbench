# RFC: stratifying M2 by optimization level and binary size

Status:

* **Proposed; decided for `m2-go` only** (2026-12-24, section 10). Section 10 lists the decisions
  requested.
* The owner chose the direction on 2026-12-21: stratify the M2 corpora and their sample sets by
  optimization level and binary size. Binary size is measured at two levels: the binary's code
  size picks the cell, and the existing source-CFG function bands are spread inside each cell.
  Both measures are tool-independent.
* Nothing was built, run or dispatched for this RFC. It changes no scoring code, scorer id,
  corpus, manifest, workflow or published number.
* Facts are as of 2026-12-21, `origin/main` at `60c4a1d`.

Marks used in this RFC:

* **measured**: read or counted by the command or file given.
* **paper estimate**: arithmetic on measured inputs, with the assumption stated.
* **from memory; verify**: not checked.

## Contents

1. [Summary](#1-summary)
2. [The problem](#2-the-problem)
3. [What exists today](#3-what-exists-today)
4. [What DecBench does](#4-what-decbench-does)
5. [Evidence so far](#5-evidence-so-far)
6. [Design](#6-design)
7. [What the report does not claim](#7-what-the-report-does-not-claim)
8. [Changes to the M2 rules](#8-changes-to-the-m2-rules)
9. [Risks](#9-risks)
10. [Decisions requested](#10-decisions-requested)
11. [Implementation order](#11-implementation-order)

## 1. Summary

A FreshBench population is drawn in hash order, so its composition follows whatever the selected
projects happen to contain. The configurations are balanced by construction, because every
project is built at every configuration. Size is not balanced. Small functions dominate the rows,
one project's binaries can dominate the binaries, and nothing guarantees that a large binary is
present at all. The headline averages over that accidental mix.

This RFC fixes the mix by rule, before any build or score:

* **Cell**: (configuration, binary size band). The size band of a binary is its *project code
  bytes*, measured once from the DWARF of one reference build and kept for that binary in every
  build. Its boundaries are fixed in the corpus rule.
* **Inside a cell**: the rows are spread across the existing source-CFG bands of `bands.rs`.
* **Row cap** (`max_rows_per_project_build`): it is filled band by band instead of in pure hash
  order. The rank stays `row_key`, which does not depend on the build, so the same source
  functions are kept across configurations.
* **Sample set**: a new rule version gives every cell a quota of binaries and gives every binary
  the existing band quotas. A short cell stays short and is reported; it never borrows from
  another cell.
* **Report**: configuration × size band and configuration × function band tables, with every
  cell's row count. A cell with too few rows is marked `insufficient`. The headline states that
  its population is the stratified design.

## 2. The problem

The owner wants scores split by optimization level and by binary size. The reason is that
decompiler quality depends on both, and a single mean hides that.

Splitting a report by a dimension is cheap, and FreshBench already does it for one dimension at a
time (section 3). The harder problem is that a split is only as informative as the population
behind each cell:

* **Empty or thin cells.** If no selected project yields a binary above 1 MiB of code, the
  "large" cell is empty. If one project yields 121 binaries (section 5), the binary-level view is
  that project.
* **Confounded cells.** A binary is larger at `O0` than at `O2`. If the size band were measured
  per build, the same binary would sit in different size bands at different configurations. The
  config × size table would then compare different binaries, and the size effect would be mixed
  into the configuration effect.
* **Unstated weights.** The headline is a mean over rows. Its weights are the population's
  composition, which nobody chose.

Stratification makes the composition a rule. Like every selection rule it is fixed before any
build and before any tool runs, and it never reads a tool's output.

## 3. What exists today

All of this is measured on `origin/main` `60c4a1d`:

* **Configurations.** Every project of a corpus is built at every (architecture, compiler,
  configuration) of its rule. M1 used `O0 O1 O2 O3 Os O2-noinline`; `m2-cpp` uses `O0 O2 Os`
  (`selection/m2-cpp/rule.json`).
* **Function size bands.** `bands.rs` bands a row by its source CFG node count: straight-line
  0–2, 3–5, 6–20, 21–50, 51–100, >100. Every table is also reported per band.
* **Report dimensions.** `report.rs` `dim_table` gives one-dimensional tables by band,
  architecture, compiler and configuration. There is no table that crosses two dimensions, and
  no binary-size dimension. Binary size appears only in the cost (speed) section.
* **Row cap.** `lang::cpp_select::cap_rows` keeps the `max_rows_per_project_build` rows with the
  smallest `row_key`, where `row_key = sha256("freshbench-cpp/{project}/{file}/{line}/{qualified}")`.
  The key does not depend on the build, so the cap tends to keep the same source functions in
  every build. The band mix of the kept rows is whatever the population's mix is.
* **Sample sets.** `m1-sample-v1` and `m2-cpp-sample-v1` (`sample.rs`) take one binary per build,
  at most three binaries per project, binaries with at least 60 selected functions, and per-band
  quotas inside a binary (at most 20 rows per binary), all in sha256 order. Builds, and with them
  configurations, are therefore balanced. Binary size is not considered.

## 4. What DecBench does

DecBench (`decbench/scoring/datasets.py`) splits its evaluation into presets:

* **unoptimized**: `O0`.
* **optimized**: `O2` without inlining.
* **inlined**: `O2`.
* **large**: `O2` without inlining, restricted to functions whose *decompiled* line count is above
  the mean plus one standard deviation.
* **sample set**: about 250 functions, spread evenly over five categories (the four above plus
  ARM `O0`). It takes projects round-robin, at most one function per binary while that is
  possible, and draws with a seeded random generator (seed 1337). A function counts only if some
  decompiler produced a value for it (`_scoreable`).

DecBench has no binary-size axis.

FreshBench adopts:

* the configuration split;
* round-robin over projects;
* one draw per binary before a second.

FreshBench rejects four parts of it, each for a stated reason:

| DecBench | Why it is rejected | FreshBench instead |
|---|---|---|
| Size measured from decompiled output | It is tool-dependent: a tool that emits more lines moves functions into "large" (AGENTS.md: applicability is defined independently of a tool's output) | Source CFG nodes and DWARF code bytes |
| Threshold at mean + 1σ | It depends on the distribution, so the boundary moves whenever the population changes | Fixed boundaries in the rule |
| `_scoreable` filter | The population then depends on which tools ran | The pinned truth defines the population |
| Random seed | A seed is reproducible, but the order cannot be audited per item | sha256 order of a named key |

## 5. Evidence so far

**Measured.** This covers the whole M1 `gcc-O2` x86_64 build: the `binaries/gcc-O2/` entries of
`corpus/m1/manifest.jsonl.gz`, 20 projects and 174 binaries, as downloaded from the pinned M1
revision. The `.text` sizes come from `llvm-size -A`, and all binaries are unstripped with DWARF.
M1 is retired; it is used here only as prior data that involves no tool.

| statistic | `.text` bytes |
|---|---|
| min | 628 |
| p25 | 112,398 |
| median | 247,742 |
| p75 | 256,510 |
| p90 | 281,278 |
| max | 854,433 |

One project, `ComposersDesktop__CDP8`, has 121 of the 174 binaries, and they are similar in size.

Counts under three candidate boundary sets:

| boundaries | counts per band |
|---|---|
| <16 KiB, 16–128 KiB, 128 KiB–1 MiB, ≥1 MiB | 14, 33, 127, 0 |
| <64 KiB, 64 KiB–1 MiB, 1–16 MiB, ≥16 MiB | 28, 146, 0, 0 |
| <32 KiB, 32–128 KiB, 128–512 KiB, ≥512 KiB | 21, 26, 126, 1 |

Counted per project instead, using each project's median binary `.text` so that every project
weighs the same, the quartiles are 32,116, 121,090 and 251,582 bytes. The per-project medians
range from 3,802 bytes (`buserror__simavr`) to 854,433 bytes (`libretro__libretro-fceumm`).

What follows from this:

1. Binary counts are not project counts. Any binary-level quota needs a per-project cap, and the
   existing cap of 3 binaries per project stays.
2. Boundaries copied from another language or a guess leave bands empty. In M1, no binary
   reaches 1 MiB. Boundaries must be set from data the rule is allowed to read (section 6.3).
3. In this C build, whole `.text` and project code are close: the binaries are dynamically
   linked, so libc is outside `.text`. This is **from memory; verify** for Go, Rust and Swift,
   whose binaries carry a static runtime of hundreds of KiB to several MiB. There, whole `.text`
   measures the runtime more than the project.

**Measured for Go (2026-12-24).** Project code bytes (6.1) of the six `gc-Nl` x86-64 binaries
of the five `pilot-go` projects (revision `b295c8dae8b8ccf5c680dba0e06808257f1efa62`, files checked
against `corpus/pilot-go/manifest.jsonl.gz`), read by `freshbench pilot code-bytes-go`:

```bash
freshbench pilot code-bytes-go builds/gc-Nl/<project>/build.json \
    --bin binaries/gc-Nl/<project> --module <module path>
```

| project | module path | project code bytes | whole `.text` |
|---|---|---:|---:|
| `johnmanjiro13__gh-bump` | `github.com/johnmanjiro13/gh-bump` | 28,397 | 3,678,257 |
| `xiegeo__modbusone` | `github.com/xiegeo/modbusone` | 77,742 | 1,152,017 |
| `jacobbednarz__go-csp-collector` | `github.com/jacobbednarz/go-csp-collector` | 126,065 | 7,578,097 |
| `polyaxon__mloperator` (two binaries) | `github.com/polyaxon/mloperator` | 317,208 and 74,699 | 47,004,785 and 29,078,321 |
| `imrenagicom__adsctl` | `adsctl` | 750,491 | 6,962,129 |

The per-project medians have the quartiles 77,742, 126,065 and 195,954 (rounded), which give the
boundaries **64 KiB, 128 KiB and 256 KiB**. "Nearest power of two" is read on a logarithmic scale,
as the boundaries are geometric (6.3): by difference in bytes, 195,954 would round to 128 KiB
(1,310 bytes nearer than 256 KiB) and leave three bands. Every binary resolves all but at most
4.4 % of its function bytes, so none is unbanded.

* Whole `.text` is 9 to 390 times the project's code, so section 5's caveat holds for Go: `.text`
  measures the runtime and the dependencies.
* These build records predate the recording of compiler inputs, so the project's files are the
  module's outside `vendor/` (`--module`).
* **The sample is small and leans small.** It is five projects, chosen under a 50 MB repository
  cap and at most 600 functions, while the open rules admit repositories up to 2 GiB. The corpus's
  projects may sit mostly in the top band.

## 6. Design

### 6.1 Terms

* **configuration**: the optimization configuration of a build (`O0`, `O2`, `Os`, ...), as named
  in the rule.
* **project code bytes** of a binary: the sum of the decoded address-range lengths of every
  `DW_TAG_subprogram` with code whose *declaration file* resolves inside the project's source
  tree under the build's `work_dir`.
  * **Lengths.** They come from `gimli`'s range reader. It handles `DW_AT_high_pc` both as an
    address and as an offset from `DW_AT_low_pc`, as well as `DW_AT_ranges`. Raw attributes are
    never subtracted.
  * **Declaration file.** It is found by following `DW_AT_specification` and
    `DW_AT_abstract_origin` to the declaring entry. The compile unit's `DW_AT_name` is not enough:
    at `O0` a project's C++ file emits standard-library templates and inline functions into its
    own compile unit, and those belong to the library.
  * **What is left out.** Language runtimes, standard libraries and system headers are outside the
    tree (GOROOT, the Rust sysroot, the Swift toolchain, `/usr/include`).
  * **What is counted.** Code in the project's own vendored directories, because the corpus
    already treats it as project code.
  * **Unbanded binaries.** A subprogram whose declaration file cannot be resolved is not counted.
    If such subprograms make up more than a fixed share of the binary's ranges (proposed 10 %),
    the binary is unbanded rather than banded on a partial count.
* **size band**: a band of project code bytes, with boundaries fixed in the corpus rule.
* **function band**: the existing source-CFG band of `bands.rs`.
* **cell**: (configuration, size band).

The whole `.text` size is recorded next to project code bytes as information. It never selects
anything.

### 6.2 One size band per binary, from a reference build

A binary's size band is measured once, in the rule's **reference build**, and kept for that
binary in every build:

* the reference configuration is `O0` (every M2 rule has it, and without inlining or dead-code
  elimination it is the closest to source size);
* the reference architecture and compiler are the first entries of the rule's `arches` and
  `compilers` lists.

This keeps the configuration and size axes independent. The (`O2`, large) cell and the (`O0`,
large) cell hold the same binaries, so the difference between them is the configuration and not
a different set of binaries.

A binary with no reference build is **unbanded**. It stays in the corpus and in the 1-D tables,
is listed as unbanded in the cell table, and is never placed in a band by guess.

A binary is identified across builds by (project, binary file name), which is how the corpus
already names binaries.

### 6.3 Boundaries, fixed before the build

Each M2 rule carries four size bands with geometric boundaries. They are fixed in the rule before
the corpus build, and never after a tool has run.

The boundaries may be read from data that precedes the corpus and involves no tool: the
language's pilot build, or M1 for C. Section 5 shows why: boundaries taken from another language,
or guessed, leave bands empty.

Proposed method (decision S3):

1. Take the reference-build project code bytes of the pilot or prior corpus.
2. Take each project's median binary, so that every project weighs the same.
3. Round the quartiles of those per-project medians to the nearest power of two, and fix them as
   the boundaries.
4. If two boundaries round to the same power of two, merge those bands. The rule then has fewer
   bands; it never invents a boundary.

The method and the resulting numbers are written into the rule together.

Quartiles over binaries would not work. In section 5, binary quartiles round to 128 KiB, 256 KiB
and 256 KiB, because one project supplies 121 of the 174 binaries.

For C, the per-project M1 numbers in section 5 give <32 KiB, 32–128 KiB, 128–256 KiB, ≥256 KiB,
with 5, 5, 6 and 4 of the 20 projects. This is a **paper estimate**: it uses `gcc-O2` `.text` as
a stand-in, and the real boundaries need the reference build's project code bytes.

### 6.4 Corpus level: a reserve for short bands

Every rule already accepts qualifying projects in hash order until it has its `projects` count. A
binary's size band is known only after the qualification build, which builds the project anyway.

Proposed rule (decision S4):

* Walk the candidates in hash order, as today.
* The first `projects − reserve` qualifying projects are accepted whatever their sizes.
* The last `reserve` places go only to qualifying projects that have at least one binary in a
  size band held by fewer than `min_projects_per_band` accepted projects.
* When the candidate list is exhausted, a band that is still short stays short, and the rule's
  qualification record says so.

This is mechanical: it reads no score, and nobody chooses a project.

It does not promise full bands. Yield is the real limit: the `m2-cpp` audit
(`selection/m2-cpp/audit-2026-12-21.md`, PR #280) estimates about 12 of 30 projects on
re-qualification. The reserve only gives the rarest band the first claim on scarce places. Most of
the balancing happens at the row and sample levels below.

### 6.5 Row level: a stratified row cap

The row cap stays `max_rows_per_project_build`, but it is filled by function band:

1. Each function band gets `floor(cap / 6)` places (25 when the cap is 150).
2. Inside a band, rows are taken in `row_key` order.
3. Places a band cannot fill (it has fewer rows), plus the remainder of the division, are filled
   from all remaining rows in `row_key` order.
4. A row with no source CFG (unbanded) is taken only in step 3.

The band of a row comes from the source CFG (`Selected::nodes` in `cpp_select`), so it does not
depend on the build. `row_key` does not depend on the build either. Together they keep the
property the current cap has: the same source functions tend to be kept at every configuration.
That is what makes a per-configuration comparison a comparison of the same functions.

`cap_rows` already records `eligible_rows`, `x_over_cap` and `rows`. The stratified cap adds a
count per band before and after the cap.

This changes which rows a corpus contains, so it is a new corpus rule. It may enter a rule that is
not yet fixed (`m2-c`, `m2-cpp-r2`, Go, Rust, Zig, Swift) and never a frozen one.

### 6.6 Sample level: `<corpus>-sample-v2`

A new sample rule version, defined for every M2 corpus:

The sample is **matched across configurations**: a binary is chosen once and then used at every
configuration. A configuration comparison inside the sample therefore compares the same binaries,
and a difference between configurations is not a difference between projects.

1. **Units**: (architecture, compiler, project, binary) of a banded binary. In its reference
   configuration it must have at least 60 selected functions, the existing per-binary minimum.
2. **Slots**: one binary for every (size band, architecture, compiler) of the rule. Each chosen
   binary is used at every configuration. With 4 size bands, 2 architectures, 2 compilers and 3
   configurations, that is 16 binaries and 48 (binary, build) pairs, the same as M1's sample
   (48 builds × 1).
3. **Order**: the candidates of a slot are taken in
   `sha256("<rule>/unit/<arch>-<compiler>/<project>/<binary>")` order. The key has no
   configuration in it, so the order is the same for every configuration. Slots are filled in a
   fixed order: size band, then architecture, then compiler, as listed in the rule.
4. **Projects**: within a size band, a project already used by another slot is skipped while an
   unused project is available (the round-robin DecBench uses). No project contributes more than 3
   binaries in total (the existing cap).
5. **Inside a binary**: the existing function-band quotas and the `m1-sample-v1` function hash,
   with this rule's name as the prefix and without the build in the key. The same source
   functions are then drawn at every configuration where they exist.
6. **A short cell** stays empty. That is a slot with no eligible binary, or a configuration in
   which the chosen binary was not built. It is listed in the sample file's header and never
   filled from another slot.

The sample stays at most 20 rows per (binary, build), so at most about 960 rows, close to the 910
rows of run 50107850847. A function inlined away at `O2` has no row there, so the configurations
match on binaries exactly and on functions only where the function still exists. The cost of a sample run does not change materially (**paper estimate**: same
binary count; larger binaries cost more per binary for some tools).

### 6.7 Report

* **Full corpus report.**
  * New cross tables: configuration × size band, and configuration × function band.
  * Every cell shows its row count and its failure counts. A missing result, crash, timeout or
    parse failure stays distinguishable exactly as in the 1-D tables.
  * A cell with fewer than `min_cell_rows` rows (proposed 30, decision S6) shows its numbers greyed
    and labelled `insufficient`, with no rank.
  * Unbanded binaries are a column of their own.
* **Headline.** It is unchanged in definition: the mean over the evaluated rows. The report now
  states that the population is stratified and gives the rows per cell next to it. The headline
  is not reweighted to the cell design (decision S7).
* **Sample report.** It shows the same tables with the sample's cells, and lists short cells.
* **Ranking.** There is still one ranking, the headline. Cell tables are diagnostic. They show
  where a tool is strong or weak and are not separate rankings.

## 7. What the report does not claim

* A cell score describes the selected projects in that cell, not all programs of that size or
  configuration.
* A difference between cells is a measured difference on these rows, not a cause. Larger binaries
  also differ in domain, coding style and project age.
* Size bands of different languages are not comparable. Their boundaries come from different data
  and their project code bytes mean different things.
* An `insufficient` cell is not evidence that a tool is good or bad there.
* A stratified headline is not a random sample of open-source code. It is a design, and the report
  says so.

## 8. Changes to the M2 rules

Each M2 rule gains a `strata` section before it is fixed:

```json
"strata": {
  "size_measure": "project_code_bytes",
  "reference_build": {"config": "O0", "arch": "<first of arches>", "compiler": "<first of compilers>"},
  "size_bands": [["small", 0, 32767], ["medium", 32768, 131071], ["large", 131072, 262143], ["huge", 262144, null]],
  "size_bands_from": "<the pilot or prior corpus and the method of section 6.3>",
  "reserve": 6,
  "min_projects_per_band": 3,
  "row_cap_by_function_band": true,
  "sample_rule": "<corpus>-sample-v2",
  "min_cell_rows": 30
}
```

The numbers above are placeholders until decisions S3–S6. Rules affected:

| rule | state | change |
|---|---|---|
| `m2-c` | proposed (PR #278) | add `strata` |
| `m2-cpp` | fixed, r1 | unchanged. It is superseded by r2. |
| `m2-cpp-r2` | proposed (PR #280) | add `strata` |
| Go, Rust | readiness work running | add `strata` when the rule is proposed |
| Zig, Swift | rule work running | add `strata` when the rule is proposed |

`d1` (dynamic) is out of scope. Its workloads are not binaries drawn by size.

## 9. Risks

* **Yield.** The corpus-level reserve may fill nothing when yield is low. The row and sample
  levels still work on what exists. Short bands are reported and never hidden.
* **Measurement of project code bytes.** Inline functions, LTO and split DWARF can move code
  between compile units. A binary whose DWARF lacks ranges for its code is unbanded, never
  estimated.
* **More tables, more noise.** Cross tables have small cells. `min_cell_rows` and the
  `insufficient` label keep thin cells from being read as findings.
* **Rows shift toward large functions.** The stratified cap keeps more 51–100 and >100 rows, and
  GED dominates scoring CPU on large graphs (#45). The paper estimate is unknown until a corpus is
  built. The prepare summary will report it.
* **Comparability with earlier rules.** `m2-cpp` r1 numbers and stratified numbers are different
  populations. They are never put in one table.

## 10. Decisions requested

| id | question | recommendation |
|---|---|---|
| S1 | Size measure: project code bytes from DWARF, or whole `.text` | Project code bytes. Whole `.text` measures the Go, Rust and Swift runtimes. |
| S2 | Size band per binary from one reference build (`O0`, first arch, first compiler), or per build | Per binary from the reference build, so configuration and size stay independent |
| S3 | Boundaries: up to 4 bands per language, from the quartiles of per-project medians in the pilot or prior corpus, rounded to powers of two; or one set for all languages | Per language, per project. Section 5 shows that a shared set, or quartiles over binaries, leaves bands empty. |
| S4 | Corpus-level reserve: `reserve` and `min_projects_per_band` | reserve = 20% of `projects`, min 3 projects per band |
| S5 | Stratified row cap (equal share per function band, rest in `row_key` order) | Yes, in every rule not yet fixed |
| S6 | Sample rule v2 (one binary per size band × arch × compiler, matched across configurations); `min_cell_rows` | Yes; 30 |
| S7 | Headline: unweighted mean over the stratified rows (stated), or reweighted to equal cells | Unweighted and stated. Reweighting gives a thin cell the weight of a full one. |

**Decided for `m2-go` (owner, 2026-12-24).**

* S1, S2, S6, S7: as recommended.
* S3: as recommended, from `pilot-go` (section 5): 64, 128 and 256 KiB.
* S4: **no corpus-level reserve**. Step 3 of section 11 does not apply to `m2-go`, so size plays no
  part in which candidate qualifies, and qualification can start before the other steps.
* S5: yes. Steps 4 and 5 land before `m2-go` is prepared. Step 4 is in `prepare-go` for Go, its
  scorer-id change approved on 2026-12-24.

**Decided for `m2-c` (owner, 2026-12-26).**

* S1, S2, S5, S6, S7: as recommended. Steps 4 and 5 of section 11 land before `m2-c` is prepared.
  Step 5 is `m2-c-sample-v2` in `sample.rs`. Step 4 is in `prepare --rule` for C (`c_rows.rs`).
  Unlike Go's it is in no scorer id: C's id is part of every language's, so a change of
  `prepare.rs` would move `m2-go`'s too.
* S3: as recommended, from M1: the per-project medians of its 180 `gcc-O0` x86-64 binaries give
  quartiles that round to 64, 128 and 512 KiB (`freshbench pilot code-bytes-tree`; all 180 took a
  band). Under them M1's 20 projects fall 4, 4, 10 and 2. The estimate of section 6.3 (32, 128 and
  256 KiB, from `gcc-O2` `.text`) is replaced.
* S4: **no corpus-level reserve**, as for `m2-go`.

Nothing is decided here for any other corpus.

## 11. Implementation order

Each step is its own PR with regression tests.

**Scorer id.** `sample.rs`, `report.rs` and `bands.rs` are in `NON_SCORING`
(`crates/freshbench/scoring_files.rs`), so steps 5 and 6 leave the scorer id alone. Step 4 does
not: `lang/cpp_select.rs`, where `cap_rows` lives, is in `LANG_SCORING` for C++, and each other
language's selection file is in its own list. Step 4 therefore changes the scorer id of every
language whose cap changes, and needs the separate owner approval that every scorer-id change
needs. It must land before any M2 corpus is prepared. Then no published score is invalidated,
and every row of a new corpus is scored once under the new id. Step 1 adds a reader; if it lands
in a scoring file, it changes the id too, so it goes in a `NON_SCORING` module.

1. **Measure.** Add a project-code-bytes reader (DWARF, `gimli`) and record it per binary in the
   prepare summary, with no selection effect. Run it over the existing pilots to set boundaries
   (S3).
2. **Rules.** Add `strata` to the proposed rules (#278, #280, and the Go, Rust, Zig and Swift
   rules).
3. **Qualification.** Implement the corpus-level reserve in `m2_qualify.py`.
4. **Row cap.** Implement the stratified `cap_rows`, with per-band counts in the summary.
5. **Sample rule v2.** Implement it in `sample.rs`, with its `docs/sample-set.md` section. Done for
   Go (`m2-go-sample-v2`) and C (`m2-c-sample-v2`).
6. **Report.** Add cross tables, `insufficient` and the unbanded column, in `report.rs` and the
   site, in all three READMEs where the report is described.
