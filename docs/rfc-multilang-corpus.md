# RFC: C++, Rust and Go corpora for FreshBench

Status: **owner-approved 2026-12-03, all recommendations except D4 (decided differently, section 9); not implemented.** Nothing in this change touches scoring code,
the scorer id, a corpus manifest or a published number. The README's M2 and M3 rows remain the
plan of record until the implementation PRs land. Reconciled with the accepted RE-tool-tracks RFC
([`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md), PR #95) in section 10; where they differ,
#95 wins unless section 10 flags it.

Request: *"add C++, Rust and Go corpora instead of only C; figure out how FreshBench should do it
first."*

Everything numeric below was measured by the probes in
[`docs/rfc-assets/multilang/`](rfc-assets/multilang/README.md) on **one tiny project per
language**. That is feasibility evidence, not a benchmark: n is small, the toolchains are not M1's
pinned ones, and the three graph definitions probed are not comparable with each other or with M1.
What was not probed is listed in [section 11](#11-what-was-not-probed).

## Contents

1. [Summary](#1-summary)
2. [What is C-specific today](#2-what-is-c-specific-today)
3. [Source CFG and ground truth](#3-source-cfg-and-ground-truth)
4. [Function identity and truth](#4-function-identity-and-truth)
5. [Types metric](#5-types-metric)
6. [Corpus selection and build matrix](#6-corpus-selection-and-build-matrix)
7. [Leaderboard policy and tool support](#7-leaderboard-policy-and-tool-support)
8. [Scorer impact and keeping M1 byte-identical](#8-scorer-impact-and-keeping-m1-byte-identical)
9. [Decisions](#9-decisions)
10. [Relationship to the RE tool tracks RFC (#95)](#10-relationship-to-the-re-tool-tracks-rfc-95)
11. [What was not probed](#11-what-was-not-probed)
12. [Appendix: probe results and commands](#12-appendix-probe-results-and-commands)

## 1. Summary

* **It is feasible, in the order C++, Go, Rust.** All three produce DWARF that FreshBench's own
  reader (`dwarf::subprograms`, `identity.rs`) handles without modification: the identity key was
  unique for every function in all six probe binaries (395, 269, 867, 575, 3,488 and 2,297 of
  as many DIEs).
* **The C-only parts are the source side.** FreshBench's tree-sitter-C builder does not read C++
  (1,361 error nodes on a 200 KB preprocessed translation unit, 87 of 375 function definitions
  addressable by name). Rust and Go have no preprocessed translation unit. The output side stays
  unchanged: decompilers print C, `csyntax` parses the output for every language.
* **A C-printed output compared with a non-C source CFG is meaningful only as "distance to a
  reference built from the source".** The reference contains what the source spells out (explicit
  `panic`, `assert!`, `assert_eq!`, `debug_assert!` where compiled in, any check the source
  writes) and **not** what the compiler inserts (Go's `morestack` prologue, Go nil and bounds
  checks, Rust bounds and overflow checks), and no unwinder-only edges. This is the owner's
  decision D4. The cost, measured: a trivial non-leaf Go function costs GED 11 for any tool that
  prints the prologue, and a tool that recognises and omits it is rewarded for that.
* **Do not publish one combined number.** The graph definitions differ per language. Keep the C
  ranking as the headline and give each language its own table (decision 7).
* **Land the language seam before the first publication.** `ci/leaderboard_runs.json` is `[]`, so
  nothing public carries a scorer id yet. A one-time id change now costs no rescore; after the
  first publication it costs a rescore of every table. Language modules then live in new files
  outside the C hash domain, so later Rust or Go changes never change a C row (section 8).

Recommended answers to the owner's questions are in [section 9](#9-decisions).

## 2. What is C-specific today

| where | what is C-bound | notes |
|---|---|---|
| `prepare.rs` | `C_LANGS` DWARF filter (`0x1 0x2 0xC 0x1D 0x2C 0x2D 0x3E`), `producer_ok` (GCC/Clang producer strings read for the optimization), `decl == primary source` rule, `csyntax::definitions` lookup **by name**, `.c`-named `VENDORED_BASENAMES`, `EXCLUDED_DIRS` | the eligibility rule |
| `csyntax.rs` | tree-sitter-c for source and output; `function_name` accepts only an `identifier` declarator | C++ methods are `qualified_identifier` |
| `cfg.rs` | one builder for source and output, keyed on tree-sitter-c node kinds; unknown kinds fall through as plain statements | silent for C++ (3.1) |
| `joern.rs` | `language: Some("c")` | rust-joern has a `cpp` mode, not Rust or Go |
| `dwarf.rs` | `class_of_type` already maps references, `class_type` and pointer-to-member; `collect` counts every direct `formal_parameter` as a parameter | Go breaks this (section 5) |
| `types.rs` | `DataModel` per arch (LP64/ILP32), C type names | |
| `identity.rs` | DIE offset, entry, CU offset; no language assumption | works unchanged |
| `build/fbcc.py`, `build/build_project.py` | CC/CXX wrappers pin `-g -fno-builtin` plus `FB_FLAGS`; `fbcxx-*` exist, but preprocessed TUs are written only for C (`if rc != 0 or cxx: sys.exit`) | C++ is half-wired |
| `ci/qualify_arch.sh` | builds with `--network none` | Rust and Go need vendored dependencies |
| `selection/enumerate.py` | `language:C` | one word |

Not C-bound, reusable as they are: `ged.rs`, `bands.rs`, `report.rs`, `identity.rs`, `truth.rs`
layout, `reuse.rs`, the boundary track (`boundaries.rs` reads ELF and DWARF), the sweep scheduler.

## 3. Source CFG and ground truth

### 3.1 C++

**FreshBench's tree-sitter-C builder does not parse C++.** Probe on a real file
(tinyxml2, zlib licence, `g++ -E` output of `tinyxml2.cpp`, 201,503 bytes):

| parser on the preprocessed TU | result |
|---|---|
| `csyntax::parse` (tree-sitter-c) | root has error; **1,361 ERROR and 149 MISSING nodes**; 375 `function_definition` nodes in the tree, but `csyntax::definitions` yields 87 usable names (28 names are "defined twice" because methods of different classes share an unqualified name) |
| tree-sitter-cpp 0.23.4 | 439 function definitions, 44 ERROR + 20 MISSING nodes, 7 functions (1.6 %) contain one; raw `tinyxml2.cpp`: 204 functions, 0 with an error |
| FreshBench C-only scorer, today's `score::score(tu, output, name)`, Fission output for the 208 functions defined in `tinyxml2.cpp` | 72 scored (34.6 %), **136 `SourceMissing`**; all 72 are class members matched by their unqualified name, and nothing says the C parser recovered their bodies correctly |

Reusing `cfg::build` on a tree-sitter-cpp tree "works" mechanically (no panic on 204 of 204
functions) but is **silently wrong in ways the score cannot show**. One text, two grammars, same
`cfg::build` (`micro.json`):

| case | C grammar (nodes, edges) | C++ grammar (nodes, edges) |
|---|---|---|
| `if (a) return 1; return 0;` (control) | 4, 4 | 4, 4 |
| `if (a && b) return 1; return 0;` | 5, 6 | **6, 7** (`condition_clause` hides the `&&`) |
| `for (int x : v) {...}` | 2, 1 | 2, 1 (no loop) |
| `try { return g(); } catch (...) { return -1; }` | 2, 1 | 2, 1 (no handler) |
| lambda with a branch | 2, 1 | 2, 1 (body ignored: correct, it is another function) |

`condition_clause` occurs in 99 of the 204 functions of `tinyxml2.cpp` (48.5 %), `new_expression`
in 5, `delete_expression` in 3. An unknown kind must be an explicit `unsupported_construct`
ineligibility, never a fall-through: that is the same rule the README applies to a missing line
mapping.

**rust-joern covers C and C++ only** (`Options::language` accepts `c|cpp`, anything else is an
error). In `cpp` mode on the same TU it returns 869 functions (363 in `c` mode). `name` is
unqualified (632 distinct), but `fullname` carries class and signature
(`tinyxml2.XMLNode.ParseDeep:char*(char*,tinyxml2.StrPair*,int*)`): 848 distinct, 21 repeated.
Joining by unqualified name finds a unique match for only 107 of the 208 DWARF functions. It can
be used for a Joern-family C++ column if the join is by `fullname`/line, not name. Joern's
`c2cpg`, `gosrc2cpg` and `rust` frontends were not available and were not probed.

**Recommendation.** A new `cfg_cpp` builder on tree-sitter-cpp that produces the existing `Graph`
type (so `ged.rs` is untouched), with each construct decided on purpose (3.4), and ineligibility
for what it does not model (coroutines, `goto` into scopes, SEH). Join a DWARF function to its
source definition by **(file, declaration line)**, not by name: in the probe all 208 DIEs matched
exactly one tree-sitter-cpp definition by line and none were ambiguous.

### 3.2 Rust

Options, with what the probe found (`semver` by dtolnay, MIT OR Apache-2.0, 8 files, rustc
1.85.1):

| option | verdict |
|---|---|
| **MIR text from stable `rustc --emit=mir`** | Works on stable. 92 source `fn` items; 132 MIR bodies (8 are closures). **80 of 80** items that are compiled (12 are feature-gated `serde` code) matched a MIR body by (impl line, name); 44 MIR bodies have no source item (derive and macro output). The file says its format is "subject to change without notice", so the parser is pinned to the pinned toolchain. |
| tree-sitter-rust custom extractor | The grammar is ready: 8 files, **0 error nodes**, 92 `fn` items. No CFG builder was written in the probe; it would be a new lowering of `?`, `match` with guards, `loop`/`while let`, closures, `unsafe`, labelled breaks and macros (which stay unexpanded in source text, so a macro-generated function has no body to read: 7 of 75 project DIEs). |
| LLVM IR (`--emit=llvm-ir`) | Not probed. It is after monomorphization and after LLVM's own work, contains landing pads, and its block structure follows the codegen unit, not the source function. Rejected on grounds of design, not measured. |
| a non-GED metric only (the README's current M3 plan: "binary-grounded signals only") | Always available as a fallback, but gives up the one metric every other row has. |

How far raw MIR is from a C-style CFG (probe, 80 matched functions): median **3.0 MIR blocks per
(source decisions + 1)** at `opt-level=0` (p90 5.5), because every call is a block terminator and
every call has an unwind edge. After dropping cleanup blocks and unwind edges and merging
straight chains (what `cfg.rs`'s `finish` does for C) the median is **1.37** (p90 2.33), and 38
of 80 functions are within one block of the crude estimate. 35 of the 80 functions have no
source decision at all, and 31 of those still have more than one MIR block. So MIR needs a
lowering to FreshBench's graph shape, not a direct import. MIR `Assert` terminators (the
compiler's implicit bounds and overflow checks) are 35 in the debug MIR and 0 in the optimized MIR.
They are **not** in the reference (decision D4): explicit `panic!`, `assert!` and `debug_assert!`
are already ordinary branches ending in a diverging call, which the lowering sends to EXIT.

Joined to the 75 project DIEs of the debug binary: **68 (90.7 %) got a graph**; the 7 without are
macro or derive output. Under the accepted rule the reference has no panic arm for `Assert`, so
the micro cases `bounds` and `overflow` keep GED 6 each at `-O0` (the output prints the check, the
reference does not). Adding the arm would give 3; that variant is kept in `results/` as a
sensitivity check only and is not the definition.

**Recommendation.** MIR via `--emit=mir`, from a **reference compile at `opt-level=0`** (same
overflow-checks, debug-assertions and panic strategy as the benchmark build), lowered to the
shared `Graph` with `Assert` terminators treated as plain edges (no panic arm), diverging calls
(explicit `panic!` and friends) ending at EXIT, and cleanup blocks and unwind edges dropped.
Reason for a fixed reference: at `opt-level=3` the emitted MIR already has MIR-level inlining
(1,115 blocks vs 1,074 here), so the "source" would move with the optimization level. MIR is data the compiler writes at build time, exactly as the preprocessed
`.i` file is for C; the scorer only parses text.

### 3.3 Go

Probe: `tidwall/gjson` v1.20.7 (MIT) with a 10-line driver, go 1.25.5, `linux/arm64`.

| option | verdict |
|---|---|
| **tree-sitter-go builder in Rust** | The grammar is ready: `gjson.go` has **0 error nodes**, 88 `function_declaration` + 23 `method_declaration` + 22 `func_literal`, **exactly the 111 + 22 that `go/parser` finds**. No builder was written in the probe. |
| `go/ast` + `golang.org/x/tools/go/cfg` | Built a graph for 133 of 133 functions, with `panic` as no-return. This is the reference to differentially test a Rust builder against, not a runtime dependency (below). |
| `go/ssa` | Not probed. SSA is after lowering of `range`, `select` and closures into runtime calls; same objection as LLVM IR. |
| `gosrc2cpg` (Joern) | Not available, not probed. |

Why not make `go/cfg` the production builder: `truth.rs` says ground truth is "built by the
scorer's own `dataset::tu_truth`, never a second implementation". A Go helper emitting graphs
would be a second implementation outside the Rust scorer, and it would need a Go toolchain in
every truth build. The MIR argument above is different: MIR is *input data* a compiler writes;
the CFG logic stays in Rust.

Join of DWARF to source: 101 of 106 project DIEs (95 %) matched a source function by qualified
name (`pkg.Type.Method`); the 5 left are `init` and compiler-generated wrappers
(`<autogenerated>`). Closures are `Get.func1`, joinable as nested literals. Go has no
preprocessor, so the "TU" is the `.go` file; build tags and `cgo` are decided by the build, so
the source graph must come from the files the compiler actually saw (the build's `-x` file list
or `go list -json`), not from a directory glob.

### 3.4 Fairness: do these comparisons mean anything?

A decompiler prints C. Comparing it with a Go, Rust or C++ reference graph is meaningful only as
"distance to FreshBench's reference CFG for that language". It is a fair comparison between tools
on the same rows of one language, and **not** a comparison between languages. For it to be fair
between tools the reference must be built from the source and the language rules alone, never
from any tool's output, and must model what the compiler guarantees to put in the machine
control flow **that the source itself spells out** (owner decision D4):

* include a check the source writes (Rust `panic!`, `assert!`, `assert_eq!`, `debug_assert!`
  where it is compiled in; Go `panic(...)`; C++ `throw`) as a branch to EXIT like a call to
  `abort`;
* exclude what the compiler inserts, because it is not in the source: Go's `morestack` stack-growth
  prologue and implicit nil and bounds checks, Rust implicit bounds and overflow checks. A tool
  that recognises and removes runtime prologue code should be credited for it; under the
  alternative (prologue in the reference) it would lose points and printing the prologue would be
  rewarded. Tool output is never stripped to compensate: fixups stay forbidden, and the reference
  is built from source only, with no binary-derived fact (no `NOSPLIT`, no prologue detection) in
  the truth;
* exclude what only the unwinder reaches (C++ `catch` handlers and cleanups, Rust cleanup
  blocks, Go `recover` closures): they are not reachable from the entry in machine code, and no
  decompiler prints them.

Measured on micro functions, one construct each (`micro/`, Fission 0.5.0 on stripped
`linux/aarch64`, `-O0`/`-N -l`; reference graphs as in section 3.1-3.3; GED against the printed C):

| language | construct | source nodes/edges | output nodes/edges | GED | what it shows |
|---|---|---|---|---|---|
| C++ | control `if` | 4/4 | 5/6 | 4 | baseline offset, no construct |
| C++ | `try`/`catch` | 2/1 | 2/1 | 0 | handler is in neither graph: **0 only because `cfg.rs` ignores `try`**, which is the right answer for the wrong reason |
| C++ | local `std::string` with a throwing call (cleanup) | 2/1 | 2/1 | 0 | landing pad not printed |
| C++ | range-`for` | 2/1 | 8/10 | **16** | construct not modelled in the reference: the tool is charged for it |
| C++ | `new`/`delete` | 2/1 | 4/4 | 6 | |
| C++ | `tmax<int>` vs `tmax<double>`, one source function | 5/5 | 5/6 and 9/12 | 3 and **14** | instances of one template differ per instance |
| Rust | control `if` | 5/5 | 5/6 | 3 | baseline |
| Rust | slice index (implicit bounds check) | 2/1 | 4/4 | **6** (3 if the arm were in the reference) | implicit check: printed by the tool, absent from the reference by D4 |
| Rust | `a + b` (implicit overflow check, debug) | 2/1 | 4/4 | **6** (3 with the arm) | same |
| Rust | explicit `panic!` (`explicit_panic`) | 4/4 | 4/4 | 2 | a written check is a branch in the reference |
| Rust | `generic_max<i32>` vs `<f64>` | 5/5 | 5/6 and 9/12 | 3 and **14** | monomorphized instances |
| Rust | `string_len` at `opt-level=3` (`chars().filter().count()`) | 2/1 | 14/19 | **31** | std inlined at O2+; the reference has a call chain |
| Go | control `if`, leaf | 4/4 | 5/6 | 4 | baseline |
| Go | leaf, no calls (`cleanup`, `worker`) | 2/1 | 2/1 | **0** | no prologue |
| Go | any non-leaf: `withGo`, `main`, `multiRet`, `withIface`, `withPanic` | 2/1 to 4/4 | 6/7 to 8/10 | **11** each | the **stack-growth prologue** (`morestack` branch): +4 nodes, +6 edges, constant; absent from the reference by D4, so every tool that prints it pays it |
| Go | `defer` | 4/4 | 9/12 | 14 | open-coded defer path |
| Go | `select` | 6/7 | 8/10 | 8 | |
| Go | `for _, c := range s` (UTF-8 decode) | 6/7 | 14/20 (33/48 with inlining) | 24 (72) | |

On the 100 scored Go project functions of `gjson` (`-N -l`), the mean output has **45.8 nodes
against 16.6** in the reference; 90 outputs contain a `morestack` call and 57 a bounds or slice
panic call. Five of 100 are perfect. **This is the cost of D4 today**: about 11 GED per non-leaf
Go function for Fission, and the same for any tool that prints the runtime prologue (it is not
specific to Fission; Fission was the only tool run). It is a deliberate property of the metric,
not a defect to repair in the tool's output: a tool that recognises runtime prologue code and
leaves it out scores better, which is the behaviour the benchmark wants to reward. Read the Go
numbers in this section as such, and compare tools only on the same language rows. The Rust
numbers with and without the arm are in `results/ged-rs-*.json` (mean 18.34 and 18.13 at `-O0`).

The same-optimizer caveat that already exists for C applies: LLVM and `gc` delete checks they
can prove (at `opt-level=3` the Rust `bounds` check is gone from the binary). Under D4 the
reference carries no implicit check, so this particular mismatch cannot arise from them. Nothing in
this RFC tries to hide the remaining ones.

## 4. Function identity and truth

**The DIE-based identity covers all three.** `function_id` is `<binary sha256>:<entry>:<DIE
offset>`; in every probe binary the key was unique per function after one prerequisite the C
path already has (`prepare.rs`: drop a function whose `low_pc` is not in an executable section).

| binary (`-O0` / `-N -l`) | DIEs with ranges | dropped (gc tombstone) | kept | unique identity keys | project-owned |
|---|---:|---:|---:|---:|---:|
| C++ tinyxml2 | 396 | 1 | 395 | 395 | 208 in the `.cpp`, 184 in the project header, 3 system |
| Rust semver + std | 3,044 | **2,177 (71.5 %)** | 867 | 867 | 75 (`src/`), 792 std and dependencies |
| Go gjson + runtime | 3,488 | 0 | 3,488 | 3,488 | 106 (3 %), 3,382 runtime and std |

**What breaks is the name, not the identity.** M1's old key is `(binary, function name)`:

| | functions whose plain `DW_AT_name` has another address in the binary |
|---|---|
| C++ `-O0` | 56 names covering 225 of 395 DIEs (57 %); by qualified name 46 names / 124 DIEs; by Itanium linkage name 0 |
| Rust `-O0` | 66 names covering 263 of 867 DIEs (30 %); **in the project, 11 names cover 35 of 75 DIEs (47 %)** (`fmt`, `clone`, `eq`, `cmp`) |
| Go | 24 names covering 48 DIEs, all in the runtime and standard library; none in the project |

So rows for the new languages are keyed by `function_id`, with the qualified name and the linkage
name as attributes. In the C++ binary 13 entry addresses carry two DIEs each (26 of 395: same
linkage name, e.g. destructor variants), the case `identity.rs` already documents for C
(`Resolved::Ambiguous` under the name key); the DIE offset still tells them apart.

**Mangling.** Itanium: 392 of 395 C++ DIEs carry `DW_AT_linkage_name`. Rust: 847 of 867 carry a
legacy `_ZN…17h<hash>E` name (rustc 1.85 default; v0 is selected with `-C
symbol-mangling-version=v0` and was not probed); 12 have none. Go: no linkage name; the
`DW_AT_name` is `import/path.Type.Method` and generic instances read
`pkg.F[go.shape.float64]`. FreshBench should not demangle: it keeps the DIE's name and linkage
string verbatim and joins by line.

**Templates, generics and monomorphization.** One source function becomes N binary functions:
in the C++ `-O0` binary 34 declaration sites hold 119 DIEs (up to 9 for one template destructor
across instances and destructor variants); in the Rust binary 71 sites hold 395 DIEs (46 % of
all), all in std and dependencies, none in the project (semver's own API is not generic);
in Go, 31 sites hold 251 DIEs (`pkg.Type[go.shape.X]` shapes).

**Rules this implies** (the first one is the one that changes M1's definition):

1. **A row is one source function.** The source function's key is (project, source file,
   declaration line, qualified name). If a build has several instances of it, **select one
   instance**, the one with the smallest sha256 of the instance's own key (linkage name, or the
   shape-stenciled Go name), so the choice is deterministic and does not depend on any tool.
   Reason: all instances share one reference graph, and the probe shows their GED differs
   (`tmax<int>` 3, `tmax<double>` 14), so counting each makes a popular template a weight.
2. **"Honest dedup" is by source function first.** `clones.rs` fingerprints a definition's tokens
   (exact, renamed, shape); that already groups copies *between* source functions. Monomorphized
   copies of one source function are not clones at all: they are one row under rule 1.
   `clones.rs` needs per-language node-kind sets (`is_identifier`, `is_literal` are C kinds;
   C++ adds `namespace_identifier`, Rust `raw_string_literal` and `integer_literal`).
3. **Header-defined functions need a decision.** Today `decl == primary source` drops them. In the
   C++ binary that is 184 of 395 DIEs at `-O0` (47 %) and 59 of 269 at `-O2` (22 %), including
   every template; a C++ corpus that excludes them leaves out much of idiomatic C++. Recommend
   admitting a function declared in a project header if it is inside the project tree and out of
   the excluded directories, with the key above.
4. **Lambdas, closures and generated functions are not rows in the first cut.** A lambda
   (`{lambda(int)#1}::operator()`), a Rust closure (`{closure#0}`) and a Go literal (`Get.func1`)
   are separate machine functions whose source lies inside another function. They stay out of
   the enclosing function's reference graph (all three builders must treat them as opaque
   expressions, as `cfg.rs` does for lambdas) and are counted as an explicit ineligibility
   category. Inlining already makes the set differ per optimization level, as in M1 (higher
   levels lose 37-124 per build).
5. **Go runtime stubs and wrappers never qualify**: `runtime.*`, `<autogenerated>` method-value
   and pointer-receiver wrappers, and the 154 `io.init`-style stubs have no declaration in a
   project file (5 of the 106 project-package DIEs here are `init` or wrappers). The `morestack` trampoline is in the runtime,
   not in the project; the prologue *inside* each function is not in the reference (section 3.4).
6. **A DIE with no declaration site is not a row.** 7 of 75 project Rust DIEs (macro or derive
   output) and 5 of 106 Go project-package DIEs. They must be counted, not dropped silently.

## 5. Types metric

DWARF exists for all three and the identity machinery reads it. The current classes
(`int<N>`, `float<N>`, `bool`, `ptr`, `array`, `struct`, `void`) map as follows (probe, project
functions, `dwarf::signatures`, `-O0`):

| | C++ (208 fns, 443 params) | Rust (68 fns, 95 params) | Go (101 fns, 296 params; 100 with tool output) |
|---|---|---|---|
| params classed `struct` | 1 (0.2 %) | 20 (21 %) | **182 (61 %)** |
| functions with no aggregate parameter | 207 (99.5 %) | 49 (72 %) | **6 (5.9 %)** |
| functions with at least one stack-slot local | 126 | 35 | 70 |
| DWARF parameter count equals the tool's argument count | 190 (91 %) | 46 (68 %) | **29 (29 %)** |
| mean DWARF parameters vs tool arguments | 2.13 vs 2.17 | 1.40 vs 1.69 | **2.96 vs 5.30** |

What does not map:

* **C++.** References and rvalue references are `ptr` (correct, `dwarf.rs` already does it);
  `this` is an artificial first parameter and is counted (the 2.13 and 2.17 agree). Class and
  struct by value is rare in the probe. Classes with non-trivial copy or destructor are passed by
  invisible reference, which the SysV and AAPCS64 rules decide, per ISA: that belongs in the
  per-ISA ABI tables, not in a rule copied per language.
* **Rust.** The Rust ABI is unspecified. Fat pointers (`&str`, `&[T]`) are `struct` in DWARF and
  two registers in the machine (21 % of project parameters here); enums are
  `DW_TAG_structure_type` with a `DW_TAG_variant_part`, and niche layouts put a discriminant in a
  payload, so "class" is the best DWARF gives. 39 of 68 project functions return a `struct`
  (`Option`, `Result`, `&str`).
* **Go.** Two defects of definition, not of data:
  1. **Results are emitted as parameters.** `Result.Bool` has `t` and a second
     `DW_TAG_formal_parameter` named `~r0` with `DW_AT_variable_parameter(1)`. `dwarf::collect`
     counts both as parameters, so every one of the 101 functions reports a `void` return and a
     parameter list that includes its results.
  2. **ABIInternal flattens aggregates.** A `string` is two machine words, a slice three, an
     interface two, a struct its fields; DWARF has one parameter. The tool reports 5.30
     arguments against 2.96 in DWARF, and only 6 % of functions have a parameter list without an
     aggregate. Matching "by ABI position" is meaningless until the flattening is modelled, and
     modelling it is per-ISA register assignment (Go's `regabi` rules).

  Go multiple returns (`(int, error)`) are the same: several `variable_parameter` DIEs.

**Recommendation.** Apply the README's own rule: *applicability is defined by DWARF alone,
independently of a tool's output.* For Rust and Go define the type metric only for functions
whose DWARF parameters are all scalar classes (`int<N>`, `float<N>`, `bool`, `ptr`); the others
are `type_not_applicable`, reported as such, never perfect. For C++ keep the current definition.
For Go read `variable_parameter` as the return type (a change to `dwarf.rs`, section 8). Modelling
the flattened ABI is a later milestone, per ISA. Stack-slot locals exist for all three at
`-O0` (the counts in the table); the optimized builds were not probed for types.

Probe numbers for the metric against a tool (Fission, positions by `arg_index`) are in
`results/types.json`; the class comparison there is crude (the tool reports pointers as 64-bit
integers) and is not quoted as a result.

## 6. Corpus selection and build matrix

### 6.1 Selection criteria

Reuse `selection/AGENTS.md` unchanged in structure: a fixed rule written before any build, a
sha256 order, exclusions applied before builds, projects pinned to a full commit, a project
qualifies only after both reference builds yield enough eligible functions. Per language:

* **Primary language** on GitHub as `enumerate.py` already does, one word changed. Same window
  (stars 50-3000, pushed within two years, not a fork, archive or template, at most 200 MB).
  Counts under that rule on 2026-12-03, repositories (upper bound, not yet filtered for "builds
  a binary", "no network" or "OSI-approved"): **C 13,155; C++ 18,115; Rust 16,748; Go 16,930**,
  of which with one of the MIT/Apache-2.0/BSD/ISC/Zlib/Unlicense licences: 4,859; 8,102; 11,256;
  12,755. Candidates are not scarce.
* **Permissive licences only for the new corpora** (the owner's wording). M1 admits GPL because it
  ships sources; Rust and Go **link every dependency statically**, so each binary also carries the
  licences of its dependency tree. Require a vendored, lock-pinned tree (`Cargo.lock` +
  `cargo vendor`; `go.sum` + `go mod vendor`) and a dependency-licence check at qualification.
* **Builds a binary** (`[[bin]]`, `package main`, or a C++ target with `main`). A library crate
  or a library with a driver is not representative: in the Rust probe 71.5 % of the DIEs were
  gc-sections tombstones, because only code reachable from `main` survives linking. In the Go
  probe the driver kept 106 of gjson's functions. Rust and Go corpora must therefore select
  from real binaries, and the per-build function count is much lower than C's 300; **150** is
  realistic and the qualification gate should be set by the same "at least N eligible at O0"
  rule with N chosen per language (Decision 9).
* **Unseen by tools**: the DecBench fingerprint exclusion and the well-known-project exclusions
  stay; for Rust and Go add the standard library, `golang.org/x/*`, and the top crates as
  vendored-library names to `VENDORED_BASENAMES`'s equivalent (a path rule, not a function list).
* **Static only**: nothing is executed. `build.rs` scripts and `go generate` run at build time in
  the offline image; a project that needs the network to build does not qualify.

### 6.2 Build matrix

M1 is architecture x compiler x opt-level = 4 x 2 x 6 = 48 builds. Proposed:

| language | compilers | optimization | architectures first | builds per project | notes |
|---|---|---|---|---:|---|
| C++ | g++ and clang++ (the pinned 16.2.0 / 23.1.6) | `O0 O2 Os` (later `O1 O3 O2-noinline`) | x86-64, AArch64 | 12 | `fbcxx-*` already pin flags; add `-std=gnu++17` and `-fexceptions` default |
| Rust | rustc (pinned release, LLVM) | `opt-level` 0, 2, s | x86-64, AArch64 | 6 | `RUSTC_WRAPPER` plays `fbcc`'s role; fix `-C codegen-units=1 -C lto=off -C incremental=no -C debuginfo=2 -C strip=none`; `panic=unwind` (default) |
| Go | gc (pinned), `-N -l` and default | | x86-64, AArch64 | 4 | `CGO_ENABLED=0 -trimpath -buildmode=exe`, `-mod=vendor`; **no gccgo** (not in the pinned image, and too far behind gc's language level to build current projects) |

i686 and ARMv7 follow in a later milestone (all three toolchains support them; they were not
probed). The optimization of a binary is verified from the DWARF producer for C, C++ and Go
(`GNU C++17 14.2.0 ... -O2`; `Go cmd/compile go1.25.5; -N -l regabi`); **the Rust producer string
carries no opt-level** (`clang LLVM (rustc version 1.85.1 ...)`), so `producer_ok` cannot check
it and the wrapper must record the effective flags, as `FB_LOG` does for C. For Go the `-N`
flag shows per compilation unit (41 units `-N -l`, 33 `-l` only: the runtime ignores `-N`), so the
check applies to the project's units.

### 6.3 Strip policy

M1 strips with the pinned `llvm-strip` and reports function boundaries `as-built` and
`no-unwind` (`.eh_frame`, `.eh_frame_hdr`, `.ARM.exidx`, `.ARM.extab` zeroed).

* **C++ and Rust**: unchanged. Both keep `.eh_frame`, `.eh_frame_hdr` and `.gcc_except_table` after
  stripping (probe), so both variants apply as for C.
* **Go has no `.eh_frame`. Its analogue is `.gopclntab`, and it is far more revealing.** A Go
  binary stripped with `-ldflags=-s -w` has no `.symtab` and no `.debug_info`, but `debug/gosym`
  reads **3,490 function entries with names** from `.gopclntab` against 3,488 DWARF subprograms
  (default build: 2,299 against 2,297). Fission used those names (the output function is called
  `fission_symbol_github_x2E_com_x2F_tidwall_x2F_gjson_x2E_Result_x2E_IsObject`). A static
  benchmark can zero the function table as it zeroes `.eh_frame`, since nothing runs; the Go
  runtime would crash, which does not matter here, but a Go-aware tool will lose its type and
  name recovery with it. Recommend **two variants**: `as-built` (what a reverse engineer has;
  names are visible to every tool, and no metric except boundary start F1 and recall of names
  rewards them) and `no-pclntab` for the boundary track. The decompile track uses `as-built`.

### 6.4 Size

M1: 285,875 rows, ~20 h cold at 40 concurrent jobs, rev.ng dominating. Rows are
projects x functions per build x builds. Proposal (upper bounds):

| language | projects | functions per build | builds | rows | share of M1 |
|---|---:|---:|---:|---:|---:|
| C++ | 8 | <= 150 | 12 | <= 14,400 | 5.0 % |
| Go | 8 | <= 150 | 4 | <= 4,800 | 1.7 % |
| Rust | 8 | <= 150 | 6 | <= 7,200 | 2.5 % |
| **all three** | | | | **<= 26,400** | **9.2 %** |

If the cost per row were equal to M1's, that is roughly 1.8 h on top of 20 h. **That assumption
is unmeasured and probably optimistic**: Go and Rust functions are larger (the mean output graph is 45.8 nodes for Go and 10.1-33.5 for
Rust in the probes, 5.7-11.4 for C++) and rev.ng's cost per binary is dominated by startup
(~12 min on average in the last M1 sweep, per the README). Measure on one project per language before fixing the
numbers.

Transfer is small: the stripped binaries the decompilers read are 134 KB (C++), 395-461 KB
(Rust) and 1.3-2.2 MB (Go) in the probes, against 2.68 GB of stripped binaries for M1. The large
files are the unstripped ones (12 MB per Rust binary, because std's debug info is linked in), and
they are needed to **build and verify the truth artifact** (`docs/truth-artifact.md`), not to
score from it. With the truth artifact, a sweep's downloads for a new language are the stripped
binaries and the artifact, which keeps clear of the "HTTP 503 Egress is over the account limit"
failure that M1's multi-gigabyte artifact fetches hit. Publish each language as its own
dataset subtree (`m2/`, `m3/`) at its own pinned revision, never into `m1/`.

## 7. Leaderboard policy and tool support

**Recommendation: one table per language, the C ranking stays the headline, no combined number.**
Reasons: the reference graph is defined per language (3.4), so a cross-language mean or perfect
rate is an average over different units; a tool that does not support a language would be
penalized by a combined table for being absent; and `load_table` already refuses mixed scorers,
which is the right default (section 8). A page may list the languages side by side, but each
column carries its own scorer id, row count, coverage and corpus revision. Language-agnostic
tracks (function boundaries, speed) may be shown with a language filter.

A tool that has no support for a language is **not run, not scored 0 %**: the existing rule is
"a missing result, crash, timeout, parse failure or unsupported target must stay distinguishable
and must not silently disappear", and that stays. The language table lists it as `not run`, and a
tool that is run and fails is `unsupported` or `failed` with its category as today.

What can be said about tool support:

| tool | observed here | otherwise |
|---|---|---|
| Fission 0.5.0 (a pre-built `quick-release`, not rebuilt) | loaded and decompiled all three: 208 of 208 C++ project functions, 860 Rust functions (including std), 103 Go functions; all returned code | |
| every other tool in `ci/tools.json` | **not run** (none is installed; no heavy tool was installed for this RFC) | from the adapters: `r2sleigh` renders C only for x86-64 and AArch64 (adapter text); `revng` takes `x86`, `x86_64`, `aarch64`, `arm` models (adapter source); `reko`, `manifold` and `b2r2` do not decompile for scoring (registry flags / adapter text). Whether Ghidra's, angr's, Kuna's or the others' Go and Rust handling is good enough to be worth a table is **unverified** and needs a qualification run per tool and language. |

Proposal for the gate: a tool enters a language's table when a qualification run of the sample
set for that language returns code with valid line mappings for at least a minimum share of
rows (owner-confirmed 50%, Decision 8), the same shape as `qualify_arch.sh` for C.
See [language qualification and publication](language-qualification.md) for the fixed sample,
evidence certificate and fail-closed publication gate.

## 8. Scorer impact and keeping M1 byte-identical

### 8.1 Which SCORING files would change

Classification is by `crates/freshbench/scoring_files.rs`. "New" means a new file, which is the
default for everything language-specific.

| file | change | in SCORING today |
|---|---|---|
| `prepare.rs` | split the eligibility rule per language (DWARF language set, producer check, declaration rule, source lookup by line); C keeps its current code path | yes |
| `csyntax.rs` | none for C; output parsing stays C for every language | yes (untouched) |
| `cfg.rs` | **untouched**; its `finish` normalization needs to be reusable by the new builders (currently private); a copy is cheaper than an edit | yes (untouched) |
| `joern.rs` | none for C; the C++ column calls rust-joern with `cpp` from a new file | yes (untouched) |
| `dwarf.rs` | Go: read `DW_AT_variable_parameter` as a result; Rust/C++: nothing | yes |
| `types.rs` | `type_not_applicable` for aggregates (Rust, Go) | yes |
| `rows.rs`, `dataset.rs`, `score.rs`, `corpus.rs` | a `Language` value on the corpus unit and a dispatch on it; row field `language` **omitted when `c`** | yes |
| `truth.rs` | a language field and per-language graph source in a record; format version bump only for the new corpora | yes |
| **new** `lang/cpp.rs`, `lang/rust_mir.rs`, `lang/go.rs`, `lang/normalize.rs` | the builders, the MIR parser, the shared graph normalizer | listed under a new `LANG_SCORING` |
| `clones.rs`, `bands.rs`, `report.rs`, `taxonomy.rs`, `policy.rs` | per-language node-kind sets, per-language tables, new ineligibility categories | NON_SCORING except `taxonomy.rs` |
| `adapters.rs`, `boundaries.rs`, `evidence.rs`, `reuse.rs` | **must not change** | see 8.3 |
| `Cargo.toml` | `tree-sitter-cpp`, `tree-sitter-go` (both parse the probes with 0 function-level errors; `tree-sitter-rust` only if source-side Rust items are needed) | the entries named in `SCORING_CRATES` hash into the id |
| `ci/leaderboard_gate.py`, `ci/sweep_plan.py`, `ci/qualify_arch.sh`, `selection/enumerate.py`, `build/*` | per-language parameters | n/a |

### 8.2 The scorer id and a rescore

`score::SCORER` is `freshbench-<version>+<16 hex>`, the hash of the SCORING files, all of
`crates/rust-joern/src`, and the manifest and Cargo.lock entries of `SCORING_CRATES`' closure.
Any edit to a hashed file gives every row a new id, and `load_table` then refuses to mix old and
new rows. A rescore re-reads stored tool outputs, so **it does not run a tool again** as long as
the reuse key holds (8.3).

Edits to shared files (`rows.rs`, `dataset.rs`, `prepare.rs`, `dwarf.rs`, `types.rs`, `truth.rs`,
`score.rs`) are unavoidable, so **the C id changes once**, in the PR that introduces the language
seam. The proposal makes that the *only* time:

1. `build.rs` computes the id from two lists: `SCORING` (the shared and C files, today's list
   plus the seam edits) and `LANG_SCORING[lang]` (that language's new files and crates). A C
   row's id hashes only `SCORING`. A Rust row's id hashes `SCORING` plus the Rust files and carries
   a visible suffix, `freshbench-2.0.0-dev+<core>.rust+<lang hash>`.
2. A new module under `lang/` can be in `LANG_SCORING` only; `scorer_identity.rs` fails a file in
   neither list (already true) **and** a `lang/*` file in the C domain.
3. New dependencies (`tree-sitter-cpp`, `tree-sitter-go`) are added to a per-language crate list
   (`LANG_SCORING_CRATES`), so they do not enter the C hash through `Cargo.lock`.

After the seam PR, a change to the Go builder moves only the Go id; a change to a shared file
still moves all ids, which is today's rule and stays the rule.

**Timing.** `ci/leaderboard_runs.json` is `[]` and the README says tool results on M1 are "in
progress": no table carries a published id. Landing the seam now costs nothing; after the first
publication the same one-time id change requires rescoring the published runs.

### 8.3 What must not be touched

`reuse.rs` keys a tool output on the hash of four files (`HARNESS`: `adapters.rs`,
`boundaries.rs`, `evidence.rs`, `reuse.rs`). **Editing any of them invalidates every cached tool
output for all languages** and forces a full re-run of every tool (the 20 h sweep). Language
support must therefore not edit them, except inside the batch window that #95 (D5, its 8.4)
already opens for the same files (section 10.3): the evidence format already carries parameters and
stack-slot locals by position, and Rust/Go applicability lives in `types.rs`. If a language
cannot avoid one of those files, that is a Decision, not a side effect.

### 8.4 Pinning that C rows are unchanged

1. **Golden rows.** A test runs a fixed set of C fixtures (the existing `tests/fixtures`, the
   inputs of `score.rs`'s unit tests, and the sample set's first N targets when
   `FRESHBENCH_M1_ROOT` is set) through the same row-writing path as `rescore`, and compares the
   serialized rows byte for byte with a checked-in `tests/golden/c_rows.jsonl`, **with the scorer
   field masked**. The golden file is generated from `origin/main` *before* the seam PR and its
   commit hash is recorded in the file header; the seam PR must pass it unmodified.
2. **Schema.** A test round-trips M1 rows (`load_table` then write) and asserts the output equals
   the input: the `language` field is `skip_serializing_if = "is_c"`, so a C row has no new key.
3. **Id domain.** `scorer_identity.rs` asserts that the file list `build.rs` hashes for a C row
   contains no `lang/*` file and no `tree-sitter-cpp`/`tree-sitter-go` lock entry, so adding a
   language cannot change the C id after the seam PR. A second test asserts the C id string is
   unchanged by adding a file under `lang/` (the test creates a throwaway file in a temp copy of
   the tree and recomputes, as `lock_closure`'s tests already do for locks).
4. **Gate.** `ci/leaderboard_gate.py` checks, per language, that rows share one scorer and one
   corpus revision, and that a C table is not built from rows of another language.
5. **Manual, once.** Rescore the 910-row sample set from stored outputs on the seam commit and on
   its parent and diff with the id masked. The commands are in the PR that introduces the seam.

## 9. Decisions

Accepted 2026-12-03 (owner): all recommendations except D4, decided as above. D8's
threshold stays "suggested 50 %, owner to confirm". Each question: options, then a
**recommendation**.

**1. Source of truth for the new languages.**
(a) per-language source CFG builders producing the shared `Graph` (this RFC); (b) keep the
README's M3 plan, "binary-grounded signals only", with no GED for Rust and Go.
**(a).** (b) stays available for any language whose builder fails qualification.

**2. Rust source CFG method.**
(a) MIR from stable `--emit=mir`; (b) a tree-sitter-rust extractor; (c) LLVM IR; (d) no CFG.
**(a), from a fixed `opt-level=0` reference compile**, lowered with cleanup/unwind edges dropped,
`Assert` terminators (implicit bounds/overflow checks) as plain edges, and explicit `panic!`,
`assert!`, `assert_eq!`, `debug_assert!` (where compiled in) as branches to EXIT. 80 of 80 compiled functions matched and 68 of 75 project DIEs
got a graph. (b) is the fallback for functions MIR cannot supply (macro output is the same
problem for both).

**3. Go source CFG method.** (The builder models only what the source writes, per D4: no
prologue, no implicit nil or bounds branches; explicit `panic` ends at EXIT.)
(a) a tree-sitter-go builder in Rust, differentially tested against `go/cfg` in CI as an oracle;
(b) `go/cfg` through a Go helper at truth-build time; (c) `gosrc2cpg`.
**(a).** `truth.rs` forbids a second implementation of the truth builder, and the parse is
already exact (133 of 133 functions agree with `go/parser`).

**4. How Go's stack-growth prologue and compiler-inserted checks enter the reference.**
*Owner decided differently from the original recommendation.* Options were: (a) model them in the
reference (derived per function from the unstripped binary); (b) leave them out; (c) score the
output with the prologue removed (a fixup; forbidden).
**Decided: (b), as follows.**
* Go's `morestack` prologue and implicit nil and bounds checks are **not** in the reference: they
  are not in the source.
* Rust `assert!`, `assert_eq!`, `debug_assert!` (where compiled in), explicit `panic!` and any
  check the source spells out **are** in the reference as a branch to EXIT. Implicit compiler
  checks (Rust bounds and overflow checks not written in the source; Go nil and bounds checks)
  are not.
* Rationale: a tool that recognises and removes runtime prologue code should get credit. Under
  the original recommendation such a tool would lose points and printing the prologue would be
  rewarded.
* Fixups stay forbidden: tool output is never stripped. The reference is built from source only;
  no binary-derived fact such as `NOSPLIT` or prologue presence enters the truth.
* Cost today, measured (3.4): about 11 GED per non-leaf Go function for Fission, and the same for
  any tool that prints the prologue; Rust `bounds` and `overflow` micro cases are GED 6 each at
  `-O0` (3 under the rejected rule).

**5. C++ exceptions.**
(a) handlers and cleanups are not part of the reference graph, tested explicitly; `throw` ends at
EXIT; (b) model handlers (not reachable in machine code, so a tool cannot match them).
**(a).** Today the match at GED 0 is an accident of `cfg.rs` ignoring `try`.

**6. Header-defined functions and one row per source function.**
(a) admit project-header functions and select one instance per source function by hash
(section 4); (b) keep `decl == primary` and one row per instance; (c) primary-source only, one
instance.
**(a).** (b) weights popular templates; (c) removes 47 % of the C++ DIEs at `-O0`.

**7. Leaderboard shape.**
(a) a combined table with a language column; (b) per-language tables, C the headline;
(c) per-language tables and an overall rank.
**(b).** No cross-language number: the reference graph differs per language.

**8. Which tools take part per language.**
(a) every registered tool is run on every language and shows `unsupported` where it fails;
(b) a tool joins a language's table only after a qualification run passes a minimum share of
valid-line-mapping outputs.
**(b)**, with the share set by the owner (50 % of the language's fixed sample set, confirmed
2026-12-09 in #163; see [qualification policy](language-qualification.md)); a tool
that is not run is `not run`, never 0 %.

**9. Corpus sizes.**
(a) as section 6.4: 8 projects, <= 150 functions per build, C++ 12 builds, Rust 6, Go 4 (<= 26,400
rows, 9 % of M1); (b) match C: 20 projects, 300 per build, all 4 architectures (rows several
times M1); (c) a sample-set-sized pilot first (about 1,000 rows per language).
**(c) then (a).** Measure the cost per row on a pilot before committing the sweep budget.

**10. Go strip policy.**
(a) `-s -w` only (pclntab intact, names visible); (b) also zero `.gopclntab`'s function table;
(c) both variants as for `.eh_frame`.
**(c)**, decompile track on `as-built`, boundary track on both.

**11. Milestone order.**
(a) C++ then Go then Rust; (b) Go first (cleanest DWARF, no preprocessor, one parameter oddity);
(c) the README's M2 (C++ plus PE/PDB, MSVC) then M3 (Rust, Go).
**(a) C++, Go, Rust, with the language seam PR first**, and PE/PDB/MSVC kept as a separate axis
after them (a different format reader and no DWARF, not a language). C++ has the shortest
distance to C (the output is C-like, a preprocessed TU exists, DWARF is the same). Go's reference
is well defined from the source alone (decision 4). Rust's reference needs the most new work (MIR
lowering, the unspecified ABI, monomorphization at scale).

**12. Permissive licences only.**
(a) permissive only for the new corpora; (b) any OSI licence as in M1.
**(a).** Rust and Go binaries carry the dependency tree; qualify the vendored tree too.

**13. Build wrappers and offline builds.**
(a) `RUSTC_WRAPPER` and `go build -toolexec` / `GOFLAGS` playing `fbcc`'s role, dependencies
vendored before the offline build; (b) allow network at build time.
**(a).** `qualify_arch.sh` builds with `--network none`; keep it.

**14. When to land the language seam.**
(a) before the first publication of M1; (b) after.
**(a).** Same code, no rescore (section 8.2).

**15. Type metric for aggregates.**
(a) `type_not_applicable` when any DWARF parameter is aggregate (Rust, Go), flattened ABI later;
(b) model the flattened ABI now, per ISA.
**(a).** (b) is a per-ISA ABI table for Go's `regabi` and an unspecified Rust ABI.

## 10. Relationship to the RE tool tracks RFC (#95)

[`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) was accepted on 2026-12-03 (all recommendations,
D1-D15). It defines R1 call graph, R2 jump tables, R3 xrefs, R4 disassembly pilot and R5
robustness and cost, a `tracks` list in `ci/tools.json` (its D6), `not_applicable` for a track a
tool does not export (D9), per-track `track_scorer_id` with new modules in `NON_SCORING` (D14), and
one batched change window with the cold sweep (D5, its 8.4). Its section 11 already says the truth
sources (relocations, symtab, DWARF) are language independent, that the truth pack has a `lang`
field and that tracks never mix languages in one aggregate. This section applies that per
language. Nothing here was run on the tracks; the facts below are from the probes of this RFC
(Fission was the only tool run) and from reading #95.

### 10.1 How each track applies per language, and where its truth breaks

| track | C++ | Go | Rust |
|---|---|---|---|
| **R1 call graph** (relocations in the caller's code, plus DWARF call sites) | Same truth as C. Virtual calls are indirect sites; the address-taken set must include vtable entries (data relocations to functions in `.data.rel.ro`). Constructor/destructor variants and COMDAT folding make aliases: key on `function_id`, not names (13 entries carry two DIEs in the probe). Calls into `__cxa_*` are import edges. Needs `--emit-relocs` like C. | **Relocations are the weak point (from knowledge of the Go toolchain, not probed).** `go build` links with its own linker, which does not keep static relocations in an executable (`-ldflags` has no `--emit-relocs` equivalent; external linking needs cgo, which `CGO_ENABLED=0` excludes). Not probed; treat as unavailable until a probe shows otherwise. Fallbacks: `DW_TAG_call_site` (whether Go emits them was not probed) or the compiler's own `-S` assembly output at build time. Until one is chosen, R1 for Go is `not_measured`, never a guess. Go also calls via closures and interface tables everywhere, so the indirect-site share is high. | The linker is the system one (`cc`/`lld`), so `-C link-arg=-Wl,--emit-relocs` should work; not probed. Monomorphization makes one source function N callees; edges are scored per binary function, and the dedup rule of section 4 (one instance per source function) applies to the caller. `drop_in_place` and std generics produce many edges that no source line states; the truth is binary-grounded and stays correct, but edges into std are excluded by the same project-owned-function rule as in section 4. Panic and unwind landing pads are reachable only by the unwinder: calls inside cleanup blocks are real calls in the binary, so they are truth edges that the source-level decompiler output may omit. |
| **R2 jump tables** | Same truth as C on x86 (relocations in read-only data). `switch` and `std::variant`/virtual dispatch both occur; only table-based `switch` is in the track. | Go compiles dense `switch` to jump tables (Go 1.19+; not probed); the table sits in rodata with no relocation in a statically linked executable, so the target set has no metadata truth: `not_measured`, as for AArch64 in #95. | LLVM emits tables for `match` on integers; same status as C under clang, subject to `--emit-relocs` working. |
| **R3 xrefs** | Same truth as C (code relocations against data objects and strings). | Same relocation problem as R1; also Go strings are (pointer, length) pairs in rodata with no NUL and no symbol, so "strings in merged sections match by exact start address" does not give boundaries. `not_measured` until a source exists. | Strings are (ptr, len) in `.rodata` without NUL, packed by LLVM into one blob; start addresses are not per-string. Relocations give the start of the blob plus addend; matching by exact address (#95 5.5) can work; not probed. |
| **R4 disassembly pilot** | Unchanged. | Go binaries contain data in `.text` islands and assembly stubs with unusual frames; the pilot will say. | Same pilot. |
| **R5 robustness and cost** | No truth; applies as is. Size bands by caller must use the language's own reference graph. | Applies. Go binaries are 1.3-2.2 MB stripped in the probe (C++ 134 KB), a 10-20x larger code base per binary, so cost per binary rises; a separate cost table per language, never one pooled median. | Applies; stripped binaries are 0.4-0.5 MB. |

**Function boundaries (the existing track, which `boundaries.rs` shares with R1's `functions`
list).** In Go the analogue of `.eh_frame` is `.gopclntab`: stripped binaries still expose all
function starts and names (3,490 vs 3,488 DWARF subprograms). The existing `as-built` boundary
variant is therefore saturated for Go, and `no-unwind` does nothing; this RFC's `no-pclntab`
variant (section 6.3) is the meaningful one, and R1's `functions` list inherits that variant.
For C++ and Rust, `.eh_frame` is kept after stripping, so `as-built` and `no-unwind` both apply.

**Source CFG and R1-R3 are separate truths.** R1-R3 are binary-grounded and need no reference
graph. The D4 rule (reference built from source only) concerns GED, not them: R1 truth for Go or
Rust may legitimately include edges to `runtime.morestack` or `core::panicking` that exist in the
binary, since that truth is explicitly binary-grounded and a tool is asked what the binary calls.

### 10.2 One capability matrix: (tool, track, language)

#95 D6 pre-registers `tracks` per tool. This RFC's D8 (a tool joins a language table only after a
qualification run) is folded into it, not added beside it:

* **Declaration.** `ci/tools.json` keeps `tracks` as in #95 and gains an optional `languages`
  list per tool, and optionally a per-track override, e.g. `"tracks": ["callgraph"],
  "languages": ["c", "cpp"], "track_languages": {"callgraph": ["c", "cpp", "rust"]}`. Absent means
  `["c"]` only, so every existing entry keeps today's meaning and M1 is unaffected. The capability
  unit becomes (tool, track, language), with the decompilation table as the track `decompile`.
* **Qualification.** The D8 qualification run is the evidence for a *declaration PR*, in the same
  owner-approved PR that #95 D6 requires. Declared and no valid output: `fail`. Not declared:
  `not_applicable` for that (track, language), shown as "no export" in the matrix, never in that
  table's denominator. This replaces the separate `not run` label of D8 with #95's
  `not_applicable` where the tool never declared the language; `not run` remains only for a
  declared pair whose run has not happened yet, which publication refuses (partial evaluations are
  reported as partial).
* **Threshold.** D8's minimum share of valid line-mapped outputs stays "suggested 50 %, owner to
  confirm". It gates the declaration PR, not a score.
* **Pre-registration.** Declaring a language after results exist is a new labelled revision, as in
  #95 6.2.
* **No composite.** #95 D7 and D8 (one table per track, no composite, headline metrics fixed in
  advance) are unchanged; each (track, language) is its own table, with its own scorer id.

### 10.3 Conflicts with accepted #95 decisions, and how to resolve them

#95 wins unless flagged. Three points differ; none changes #95's decisions.

1. **#95 D14 vs this RFC's seam (decision 14).** #95 D14(a) keeps `SCORER` and every M1 row
   byte-identical by putting the new track modules in `NON_SCORING`. This RFC's language seam
   edits shared SCORING files (`rows.rs`, `dataset.rs`, `prepare.rs`, `dwarf.rs`, `types.rs`,
   `truth.rs`, `score.rs`) and so changes the C scorer id once. Resolution: no change to D14. The
   seam is a *separate* change from the tracks, lands before the first publication (when no
   table carries an id), and is verified by the golden-row test of 8.4 (rows equal except the
   scorer field). The track modules stay `NON_SCORING` and are unaffected. If the owner prefers
   not to move the C id at all, the alternative is to land the seam after M1's first publication
   and rescore from stored outputs; flagged, not recommended.
2. **#95 D5 / 8.4 batch window vs this RFC's 8.3 "must not touch the harness files".** #95
   deliberately edits `boundaries.rs` (in `SCORING` and `HARNESS`) and the shared reader in the
   batched cold-sweep window, which invalidates every cached tool output. This RFC's rule
   was a rule against *incidental* edits. Resolution: the accepted window wins; language support
   must not make a *second* harness edit, so any harness change the languages need (for example a
   `language` field in the envelope, `no-pclntab` boundary variant, `oom`) goes into the same
   window. The 8.3 sentence reads accordingly: language work may edit the harness files only inside
   #95's batch window.
3. **#95 D2 and 7.2 (truth-only rebuild of M1 with `--emit-relocs`) vs the new corpora's build
   flags.** #95 gives the flags for C. For C++ they are the same. Rust and Go builds must
   *choose* their flags at corpus-design time (section 6.2: `-C link-arg=-Wl,--emit-relocs` for
   Rust, to be probed; no equivalent for Go, so Go R1-R3 start as `not_measured`). That is a
   consequence, not a conflict: the new corpora are built once with the final flags, so
   #95's Option B (flags in the corpus revision) is the natural fit for them, while #95's
   Option A stays for M1.

Also consistent without change: #95 D9 (`not_applicable`, never 0), D11 (analysis-only tools in
the same track tables, never in the decompilation ranking, per language), D12 (radare2 counted
once, so a language declaration is made on the radare2 core entry), D15 (Fission track adapters
authored or reviewed by someone other than the maintainer: the same applies to any adapter or
declaration this RFC adds for Fission).

## 11. What was not probed

* **Joern** (`c2cpg`, `gosrc2cpg`, the Rust frontend): not installed. Only the vendored
  rust-joern was run, in its `c` and `cpp` modes.
* **tree-sitter-rust and tree-sitter-go CFG builders**: only their parse coverage was measured
  (0 function-level errors; 111 + 22 Go functions equal to `go/parser`'s). No Rust-side builder
  exists, so the Rust and Go graphs in the GED probes come from MIR text and from
  `golang.org/x/tools/go/cfg`, normalized in a Python script
  (`scripts/06_graphs.py`) to the same shape as `cfg.rs`. They approximate what a Rust-side
  builder would produce and are not that builder.
* **The pinned toolchains.** The probes ran on aarch64 Linux (Docker on Apple silicon) with
  Debian's g++ 14.2.0 and rustc 1.85.1, and Go 1.25.5 cross-compiled on the Mac, not M1's GCC
  16.2.0 / Clang 23.1.6 x86-64/AArch64/i686/ARMv7 cross image. Clang++, gccgo, `-C
  symbol-mangling-version=v0`, `panic=abort`, LTO, i686 and ARMv7 were not built.
* **One tiny project per language**, so no statement about distributions over a corpus. The Rust
  project has almost no generics of its own; the monomorphization numbers for Rust come from std
  and dependency code in the same binary.
* **Tools.** Only Fission 0.5.0 (an existing `quick-release` binary dated 2026-12-01 and
  reporting "not a release build") was run. Nothing was run on any other tool. The GED numbers
  are not comparable with M1's and are not results.
* **Types vs a tool**: only argument counts and the DWARF class mix are quoted (5); the class
  comparison with the tool's evidence was too crude to quote.
* **Cost per row** on the new languages and the rev.ng time per binary.
* **No Rust or Go source was excluded or filtered** against the DecBench fingerprints.

## 12. Appendix: probe results and commands

All paths are under [`rfc-assets/multilang/`](rfc-assets/multilang/README.md). The README there
has the exact commands in run order and the pinned inputs.

**Projects.** C++: `leethomason/tinyxml2` @ `280ebcb6edac3aa4cdc545dbff8a26c5ac4861fe` (zlib),
`g++ 14.2.0 -std=gnu++17 -g -fno-builtin -O0|-O2`. Rust: `dtolnay/semver` @
`8224e427b655b83dae5e2298f1e6919523a78737` (MIT OR Apache-2.0) with `rsdriver`, `rustc 1.85.1`,
`debug=2 strip=none`, dev and release. Go: `github.com/tidwall/gjson v1.20.7` (MIT) with
`godriver`, `go1.25.5`, `GOOS=linux GOARCH=arm64 CGO_ENABLED=0`, `-gcflags=all=-N -l` and
default, and `-ldflags=-s -w` copies as the stripped input.

**DWARF identity** (`dwprobe dw`, `results/dwarf/`):

| binary | DIEs with ranges | kept | unique keys | project | project decl sites with 2+ DIEs | Itanium / legacy-hash linkage names |
|---|---:|---:|---:|---:|---:|---|
| C++ `-O0` | 396 | 395 | 395 | 208 cpp + 184 header | 6 | 392 |
| C++ `-O2` | 271 | 269 | 269 | 209 cpp + 59 header | 9 | 268 |
| Rust `-O0` | 3,044 | 867 | 867 | 75 | 0 | 847 |
| Rust `-O3` | 2,725 | 575 | 575 | 27 | 0 | 555 |
| Go `-N -l` | 3,488 | 3,488 | 3,488 | 106 | 0 | none (no linkage name) |
| Go default | 2,297 | 2,297 | 2,297 | 77 | 0 | none |

**GED against the printed C** (Fission 0.5.0, stripped input, source graphs as in 3.1-3.3;
`results/ged-*.json`; **not comparable between rows of this table**):

| probe | rows scored | mean | median | perfect | mean nodes source / output |
|---|---:|---:|---:|---:|---|
| C++ `-O0` | 208 of 208 | 3.70 | 0 | 135 | 5.3 / 5.7 |
| C++ `-O2` | 209 of 209 | 20.39 | 8 | 65 | 5.5 / 11.4 |
| Rust `-O0` (accepted definition: unwind dropped, no `Assert` arm) | 68 of 68 | 18.34 | 6 | 21 | 10.1 / 10.1 |
| Rust `-O0` (rejected variant: `Assert` arm to EXIT) | 68 of 68 | 18.13 | 6 | 20 | sensitivity only |
| Rust `-O3` | 24 of 24 | 68.12 | 47 | 3 | 18.3 / 33.5 |
| Go `-N -l` | 100 of 101 (1 no output) | 96.87 | 46 | 5 | 16.6 / 45.8 |
| Go default | 69 of 72 (2 no output, 1 no single function) | 111.83 | 78 | 1 | 19.6 / 53.3 |

Reproduce, from the repository root, after the inputs below exist (`scratch=/tmp/fbwork/langprobe`
in the scripts; change it with `sed`):

```bash
# 1. Linux builds (Docker, debian:trixie-slim, apt installs g++ rustc cargo git; ~25 s)
docker run --rm -v $scratch/work:/work -v $PWD/docs/rfc-assets/multilang/scripts:/scripts:ro \
  debian:trixie-slim sh /scripts/01_build_linux.sh
sh docs/rfc-assets/multilang/scripts/02_build_go.sh $scratch              # Go, on the host
# 2. probe tools
(cd docs/rfc-assets/multilang/dwprobe && cargo build)                     # needs crates.io
(cd docs/rfc-assets/multilang/goprobe && go build -o $scratch/goprobe-bin .)
# 3. measurements: see scripts/04 to 12 and results/ (each script's header says what it prints)
```

`results/` holds the JSON the numbers above were read from; `scripts/09_report.py` regenerates
`results/report.json` from the raw outputs.
