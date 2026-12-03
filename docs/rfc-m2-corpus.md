# RFC: M2, a multi-language corpus milestone (C, C++, Rust, Go, Zig)

Status: **proposal, not decided, not implemented.** Nothing in this change touches scoring code,
a scorer id, a corpus manifest, a workflow or a published number. Nothing is dispatched (no
build, no sweep, no Azure VM, no Hugging Face upload) before the owner answers
[section 9](#9-decisions). Date of every fact quoted here: 2026-12-03.

Request (owner, 2026-12-03): *"M2 로 진행하자 M1 보다 더 많은 소스로 예를 들면 c c++ rust go zig
프로젝트 별로 진행하자"*: go ahead with M2, with more sources than M1, for example C, C++, Rust, Go
and Zig, run per language as separate workstreams.

This RFC **carries** decisions already taken; it does not reopen them:

* [`rfc-multilang-corpus.md`](rfc-multilang-corpus.md) (#96), accepted except D4, which the owner
  decided differently;
* [`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) (#95), accepted;
* [`rfc-ai-track.md`](rfc-ai-track.md) (#111), deferred, with a revisit condition that M2 can make
  measurable;
* the scorer-batch decisions of 2026-12-03 (PRs #113, #116, #117, open at the time of writing).

Marks used below: **(measured)** = read or counted on 2026-12-03 by the command given;
**(from the pilot)** = read from `corpus/pilot-*/`; **(paper estimate)** = arithmetic on
measured inputs with a stated assumption; **(from memory; verify)** = not checked. Nothing was
cloned, built or downloaded for this RFC: the candidate counts are GitHub search *counts* only
(section 7), and the Zig facts are from ziglang.org pages (read through a summarising web fetch,
so a "measured" Zig fact is a short quoted fragment of the page, not a full reading), the GitHub
API and crates.io metadata.

## Contents

1. [Summary](#1-summary)
2. [What M2 carries over](#2-what-m2-carries-over)
3. [Goals and non-goals](#3-goals-and-non-goals)
4. [Per-language workstreams](#4-per-language-workstreams)
5. [Size](#5-size)
6. [Freshness and contamination](#6-freshness-and-contamination)
7. [Candidate supply](#7-candidate-supply)
8. [Cost and schedule](#8-cost-and-schedule)
9. [Decisions](#9-decisions)
10. [Implementation order](#10-implementation-order)
11. [What was not verified](#11-what-was-not-verified)
12. [Appendix: exact queries and raw counts](#12-appendix-exact-queries-and-raw-counts)

## 1. Summary

* **M2 is five per-language corpora under one milestone name, not one corpus.** Each language has
  its own selection rule, build matrix, truth, scorer id (`language.rs`, `LANG_SCORING`), table and
  Hugging Face subtree at its own pinned revision. There is no cross-language number (#96 D7). M1
  stays frozen and keeps being swept and published as its own table.
* **"More sources than M1" is read as more projects and more distinct source functions, not more
  rows.** M1 is 20 projects and 7,885 distinct functions spread over 285,875 rows (48 builds each).
  The recommended M2 has about 150 projects (C 40, C++ 30, Rust 30, Go 30, Zig 20 after a pilot)
  and about 25,000-29,000 distinct source functions without Zig (M1: 7,885), while the C table
  keeps M1's row count by dropping from 48 builds to 24 (D3). Every figure is a paper estimate until
  qualification runs.
* **Freshness changes from "pushed recently" to "created recently".** M1 selected on `pushed_at`
  only (`selection/enumerate.py`, `CUTOFF = 2024-11-22`). M2 selects on repository creation **and**
  root-commit date after a cutoff (recommended 2026-01-01, D8), and records a per-row
  first-appearance date. A cutoff after 2025-10-02 makes every M2 row post-release for every
  LLM4Decompile release (#111 section 7.2), which is #111's revisit condition.
* **Candidates are not scarce, except for Zig** (measured, section 7). With the recommended cutoff
  and permissive licences: C++ 1,162, Go 1,718, Rust 2,767 repositories; C 635 permissive (more under
  M1's OSI rule, at least 1,138); Zig only 84 at 50+ stars (286 at 10+). The pilots' yields (2 of 14,
  5 of 24 and 2 of 88 candidates tried for C++, Go and Rust) still leave at least twice the needed
  projects for every language except Zig.
* **Zig is new and should be a pilot first** (D1). A source-only reference is plausible from a
  tree-sitter-zig builder, but the only maintained grammar's last release (v1.1.2) is from
  2024-12-22, before Zig 0.14-0.17 changed the syntax, and comptime control flow needs an explicit
  ineligibility rule. Section 4.5 lists which constructs are source-written (in the reference) and
  which are compiler-inserted (out, as #96 D4).
* **Cost.** Build cost is small for C (M1's whole 48-build matrix took 434 runner-minutes,
  measured from the M1 build run) and unknown for the other languages (the pilots did not record
  durations). The about 24 VM-hours of Azure budget cannot build M2; it can pay for the Rust and Zig
  build-time probes. Sweep cost is dominated, for Go and Rust, by **binary size** (pilot stripped
  binaries: Rust 28x and Go 77x M1's mean), not rows: a cold sweep of one new-language table is
  between about 0.3 h and about 23 h, and M2-C's about M1's 18 h (paper estimate, section 8).
  Hugging Face storage grows from 13.8 GB to roughly 125 GB, of which Rust's unstripped binaries are
  about 77 GB.
* **Order** (D9): C and C++ first (their source truth exists), then Go, then Rust, with the Zig
  pilot alongside Go as a build-only probe. Each language is its own PR chain, qualification run,
  upload and sweep.

## 2. What M2 carries over

| source | decision | how M2 applies it |
|---|---|---|
| `corpus/m1/README.md` | changing revision, image, selection rule, project list, compiler set or function count makes a new milestone | M1 is untouched. M2's C table is a new corpus with a new rule; nothing in M1 is re-selected. |
| #96 D7 | per-language tables, C stays the headline, no cross-language number | one table per language, each with its own scorer id, row count, coverage and corpus revision. Which C corpus is the headline is D10. |
| #96 D2 | Rust CFG from MIR (`--emit=mir`, fixed `opt-level=0` reference compile), unwind/cleanup dropped | carried; status "new" (section 4.3). |
| #96 D3 | Go CFG from a tree-sitter-go builder in Rust, `go/cfg` only as a CI oracle | carried; status "new" (section 4.4). |
| #96 D4 (owner's version) | Go `morestack` prologue and compiler-inserted implicit checks are **not** in the reference; source-written `assert!`/`panic!` are, as branches to EXIT; reference from source only, no binary-derived fact, no fixups | carried and extended to Zig (section 4.5). |
| #96 D8 | a tool joins a language table after a qualification run passes a minimum share of valid-line-mapping outputs; **the threshold (50 % suggested) was not set** | asked again as D5. `freshbench qualify-language` reports `threshold_unset` until then (`docs/pilot-cpp.md`). |
| #96 D6, D12, D13, D15 | one row per source function (one instance by hash), project-header functions admitted; permissive licences only for new languages, dependency tree included; offline vendored builds; `type_not_applicable` for aggregates | carried for C++, Rust, Go and Zig. |
| #95 D2 / #96 10.3 | M1 gets a truth-only rebuild with `--emit-relocs` (Option A); a corpus whose build changes anyway takes the flags in the build (Option B) | M2 is built with relocations from the start (D7). |
| #111 (deferred) | revisit when a registrable model's declared domain contains post-release rows | M2 records creation date, root-commit date and a per-row first-appearance date (section 6). |
| #117, owner 2026-12-03 | hot/cold (ranges-only) functions admitted in corpora prepared from now on; M1 unchanged | M2 admits them in every language; `prepare` counts them as `ranges_only`. |
| #117, owner 2026-12-03 | compiler clones (`.constprop`, `.isra`, `.part`) in no metric, by the symbol-table rule `identity::compiler_clone` | applies to C and C++ only (`clone_rule_applies`): Go, and Zig (section 4.5), have dotted symbols. |
| #113, owner 2026-12-03 | width-only type placeholders credited by one criterion | language-independent; nothing to add. |
| #116, owner 2026-12-03 | straight-line rows get a "Union with control flow" column; recompile bound to an id and a toolchain | every M2 table has the column. `recompile.rs` has no language dimension today; whether recompile is reported for a non-C table is not decided here (not checked beyond a search of `recompile.rs`). |
| PRs #106-#112 | language seam, C++ source truth on tree-sitter-cpp, C++ selection and qualification wired; Go and Rust stubs (`lang/go.rs`, `lang/rust.rs`: `SUPPORTED` false outside tests) | reused: no second seam. Zig needs a `Language::Zig` variant and `lang/zig.rs` in `LANG_SCORING`. |
| DecBench lessons already in FreshBench | foreign-arch binaries stripped with the target's tools and the strip verified; DWARF TU ownership; multiple `.text` sections; ARM/Thumb (`address \| 1`) | unchanged; they apply to every language (Zig's Thumb target, section 4.5). |

## 3. Goals and non-goals

**Goals.**

1. More, fresher sources than M1: more projects and more distinct source functions, each language
   from repositories created after one cutoff.
2. One table per language, each with a reference built from source only and published with its
   own provenance.
3. Contamination made measurable: creation date, root-commit date and per-row first-appearance
   date recorded at selection, never inferred later.
4. RE-track truth from the start: relocations in the unstripped binaries wherever the linker can
   keep them (#95 Option B).
5. Every rule fixed before any build: candidate rule, gates, stop condition, minimum and maximum,
   in a committed rule file per language (the pilots had none: their READMEs say they were stopped
   by hand).

**Non-goals.**

* No change to M1: its manifest, targets, `EXPECTED_TARGETS` (285,875), sample set and next sweep's
  request list stay as they are.
* No cross-language aggregate, no pooled C table across M1 and M2 (D10).
* No PE/PDB/MSVC axis (it stays a separate milestone, #96 D11).
* No i686 or ARMv7 for the new languages in M2 (D4), and no new architecture.
* No AI track (#111 stays deferred); M2 only records the dates that would let it be revisited.
* No new metric, and no decision on recompile for the non-C tables.

## 4. Per-language workstreams

Common to all five: candidates from `selection/enumerate_lang.py`'s rule with the cutoff changed to
creation and root-commit date (section 6), ordered by `sha256("freshbench-v1/" + name)`; exclusions
(`selection/exclude.py`) before any build; qualification on the pinned image with
`--network none` after vendoring; row identity `function_id`; selection order sha256 of the source
function key so the same functions are chosen across builds; hot/cold admitted; one instance per
source function; duplicate audits per architecture and `report --dedup` beside the all-row view.

Summary (each row is a recommendation; the decision is in section 9):

| | C | C++ | Rust | Go | Zig |
|---|---|---|---|---|---|
| source truth | **done** (`cfg.rs`, M1) | **pilot**: tree-sitter-cpp builder wired (#107-#112) | **new**: MIR lowering (#96 D2); stub today | **new**: tree-sitter-go builder (#96 D3); stub today | **new, unprobed**: tree-sitter-zig builder; no grammar coverage measured |
| toolchain | M1's GCC 16.2.0 / Clang 23.1.6 cross image (digest-pinned) | same | rustc 1.100.1 (sha-pinned in `build/Dockerfile.lang`) | go 1.27.4 (sha-pinned there) | one Zig release tarball, sha256 from `ziglang.org/download/index.json` (0.17.1: `3581863e...b17a` for x86_64-linux, measured) |
| arches | x86-64, i686, AArch64, ARMv7 | x86-64, AArch64 | x86-64, AArch64 | x86-64, AArch64 | x86-64, AArch64 |
| builds per arch | gcc, clang x O0 O2 Os (6) | gcc, clang x O0 O2 Os (6) | opt-level 0, 2, s (3) | `-N -l`, default (2) | debug, safe, fast, small (4) |
| builds | 24 | 12 | 6 | 4 | 8 |
| projects | 40 | 30 | 30 | 30 | 20 (pilot 5 first) |
| cap per (project, build) | 300 | 150 | 150 | 150 | 150 |
| min eligible at O0 | 300 (M1's rule) | 50 | 50 | 50 | 50 |
| licences | M1's OSI rule | permissive, dependencies too | permissive, dependencies too | permissive, dependencies too | permissive, dependencies too |
| clone rule (#117) | yes | yes | **no** (#117 applies it to C and C++ only) | **no** (dotted symbols) | **no** (dotted symbols) |
| relocations (D7) | `-ffunction-sections -Wl,--emit-relocs` | same (the C++ pilot already does) | `-C link-arg=-Wl,--emit-relocs` (the Rust pilot already does) | not available with the internal linker: R1-R3 `not_measured` | to be probed (section 4.5) |

### 4.1 C

* **Source truth: done.** `cfg.rs`, `csyntax.rs`, `prepare.rs` as for M1, from the preprocessed TU.
* **Build.** M1's pinned cross image. Matrix: 4 arches x 2 compilers x {O0, O2, Os} = 24 builds
  (D3 has the 48-build option). `-ffunction-sections -Wl,--emit-relocs` at the link step (#95 7.3).
  The code differs from what M1's flags would give; that is acceptable for a new milestone and is
  why #95 reserved Option B for it.
* **Selection.** M1's rule (OSI licence, 50-3000 stars, not fork/archive/template, <= 200 MB) with
  the creation and root-commit cutoff (D8) in place of `pushed_at`. No project of M1 is admitted
  (repository name match), and no function whose renamed-level fingerprint equals an M1 or
  DecBench function (section 6.3). Hot/cold admitted; compiler clones excluded from every metric.
* **Dedup.** `freshbench duplicates` per architecture, `--against` M1's and DecBench's sources.
* **Qualification.** M1's: both O0 builds have at least 300 eligible functions, every build
  succeeds on all four arches, preparation selects the same functions on every arch. The first 40
  qualifiers in hash order, all verdicts kept.

### 4.2 C++

* **Source truth: pilot.** tree-sitter-cpp reference graphs, selection by source function and the
  truth artifact are merged (#107); `freshbench pilot prepare` and `qualify-language` exist (#109,
  `docs/pilot-cpp.md`); the Joern join gives every missing graph a reason (#112). What is missing
  for a milestone: a fixed selection rule, two arches, and qualification of tools.
* **Build.** `fbcxx-*` with `-std=gnu++17 -ffunction-sections -Wl,--emit-relocs` (already in
  `build/Dockerfile.lang`, from the pilot). gcc and clang x {O0, O2, Os} (#96 6.2) on x86-64 and
  AArch64: 12 builds. The pilot built x86-64 only.
* **Selection.** Permissive licences, dependency licences checked fail-closed (the pilot's later
  scan), a `main`, offline O0 build, at least 50 eligible project-owned functions at O0 in every O0
  build. Project-header functions admitted (#96 D6). Hot/cold admitted; clones excluded (Itanium
  names carry the clone suffix after a `.`, the case `compiler_clone` already handles).
* **Dedup.** One row per source function (instances collapsed by hash, #96 rule 1), then
  `duplicates` with C++ node kinds.
* **Qualification.** The pilot gate with a rule fixed in advance: the first 30 qualifiers in hash
  order, no maximum (the per-build cap of 150 bounds rows).

### 4.3 Rust

* **Source truth: new.** MIR from a fixed `opt-level=0` reference compile with the benchmark build's
  overflow-checks, debug-assertions and panic strategy (#96 D2). Lowering: cleanup and unwind edges
  dropped, `Assert` terminators as plain edges (D4), explicit `panic!`/`assert!`/`assert_eq!` and
  compiled-in `debug_assert!` to EXIT, straight chains merged. `lang/rust.rs` is a stub
  (`SUPPORTED = false`).
* **Build.** `build/build_rust.py` as in the pilot: `cargo build --release --bins --workspace
  --offline --locked`, `RUSTFLAGS="-C linker=/usr/local/bin/gcc -C link-arg=-Wl,--emit-relocs"`.
  Two arches need the AArch64 std component added to the image (only the x86-64 std is installed
  today, `build/Dockerfile.lang`), pinned by the hash in `channel-rust-1.100.1.toml` as the x86-64
  one is. opt-level {0, 2, s}: 6 builds. **Storage note:** the pilot's unstripped binaries average
  200 MB each (2,395,642,400 bytes for 12, from the pilot), almost all dependency and std debug
  info. A profile override giving dependencies `debug = 0` would shrink them, but whether it leaves
  the project's code byte-identical was not checked (from memory: rustc aims for codegen not to
  depend on debuginfo level; verify).
* **Selection.** Permissive licences for the project and every linked dependency, a committed
  `Cargo.lock` (D13), a `[[bin]]`, offline O0 build, at least 50 project-owned functions at O0.
  The clone rule is not applied: rustc's LLVM can produce `.llvm.N`-suffixed local symbols under
  ThinLTO (from memory; verify), and the rule's proof is only for C and Itanium names.
* **Dedup.** One instance per source function; macro and derive output (no declaration site) is
  counted as ineligible, never dropped silently (#96 rule 6).
* **Qualification.** First 30 qualifiers in hash order. The pilot's yield was 2 of 88 candidates with a
  verdict: 35 `fails_fetch` (31 have no committed `Cargo.lock`), 22 `dependency_license`.

### 4.4 Go

* **Source truth: new.** tree-sitter-go builder in Rust; `go/ast` + `x/tools/go/cfg` only as a
  differential oracle in CI (#96 D3). No `morestack` prologue, no implicit nil or bounds branch;
  explicit `panic(...)` to EXIT (D4). Source files are the ones the build compiled (`go list
  -json`), not a directory glob. `lang/go.rs` is a stub.
* **Build.** `build/build_go.py`: `CGO_ENABLED=0 -trimpath -buildmode=exe -mod=vendor`,
  `GOPROXY=off`, `GOTOOLCHAIN=local`; `-gcflags=all=-N -l` and default: 2 builds per arch, x86-64
  and AArch64 (`GOARCH=arm64`, no extra component). Stripped `as-built` and `no-pclntab` variants
  (#96 D10). No `--emit-relocs` equivalent with Go's internal linker (#96 10.1, not probed), so R1-R3
  are `not_measured` for Go; external linking needs cgo, which `CGO_ENABLED=0` excludes.
* **Selection.** Permissive licences for the module and every vendored module, `package main`,
  root `go.mod`, offline O0 build, at least 50 project-owned functions. **The clone rule does not
  apply** (`clone_rule_applies`: Go symbols are dotted). Runtime stubs, `<autogenerated>` wrappers,
  `init` and closures (`F.func1`) are counted ineligible (#96 rules 4-5). Generated files (first
  line matching Go's `^// Code generated .* DO NOT EDIT\.$` convention) are not project-owned
  (D6).
* **Dedup.** One instance per source function (`[go.shape.*]` stencils collapse), then
  `duplicates` with Go node kinds.
* **Qualification.** First 30 qualifiers. The pilot's yield was 5 of 24 candidates with a verdict; it
  needed a maximum of 600 functions that the M2 rule replaces by the per-build cap.

### 4.5 Zig (new)

Nothing below was built or run. Facts read on 2026-12-03 are marked with their source; the rest is
marked "from memory; verify".

**Toolchain and pinning.** Zig ships as one archive per host with a published sha256:
`ziglang.org/download/index.json` lists 0.17.1 (2026-11-02) with
`zig-x86_64-linux-0.17.1.tar.xz`, 57,411,036 bytes, sha256
`3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a` (measured, WebFetch of the
index). Releases: 0.14.0 2025-03-05, 0.15.1 2025-08-19, 0.16.0 2026-04-13, 0.17.0 2026-10-01,
0.17.1 2026-11-02 (same source). It fits `build/Dockerfile.lang`'s pattern exactly (download, check
the sha, unpack). **Version churn is the selection problem**: projects pin a Zig release (in
`build.zig.zon`, `minimum_zig_version`; from memory; verify) and source written for 0.14 does not
build on 0.17 (0.17.0 notes: `std.lang.OptimizeMode` renamed, `errdefer |err|` capture removed;
measured from the 0.17.0 release notes). D12 chooses one pinned release with whatever yield that
gives, or an allowlist of sha-pinned releases.

**Build modes and cross-compilation.** Four modes; the 0.17.1 language reference names them
`debug` (optimizations off, safety on), `safe` (on, on), `fast` (on, off) and `small` (size, off)
(measured, langref 0.17.1); 0.17.0 dropped the `Release` prefix from the mode tags (release
notes). The exact CLI spelling in 0.17.1 (`-O ReleaseFast` vs `-Ofast`) was not confirmed
(the notes mention `-Osafe` and `-Ofast` in passing). Cross-compilation is built in (`-target
x86_64-linux`, `aarch64-linux`; Zig bundles libc headers and can link musl or glibc; from memory;
verify). Support tiers in the 0.17.0 notes: x86_64-linux Tier 1; x86-linux, aarch64-linux,
arm-linux and thumb-linux Tier 2, with "some work still remains" on Thumb-only stack traces
(measured). M2 uses x86-64 and AArch64 (D4); ARMv7 Thumb-2 would be `thumb-linux-gnueabihf` later.

**Backend and DWARF quality.** Since 0.15.1, Debug builds on x86_64 use Zig's self-hosted x86
backend by default, not LLVM (0.15.1 release notes as quoted in a web-search result; the page
itself was not opened; the 0.17.0 notes say the aarch64
self-hosted backend is not yet the Debug default, so AArch64 Debug is LLVM). Two consequences:
the x86-64 `debug` build and every other build come from **different code generators**, and the
self-hosted backend's DWARF (variable locations, ranges, inlined subroutines) is unmeasured. The
0.17.0 notes list "DWARF debug information" as an enhancement of the ELF linker without a version
or quality statement. Recommendation inside D12: force LLVM for every mode and arch (`-fllvm`;
from memory that the flag exists; verify) in the first cut, so a table compares tools on one code
generator family, and add a self-hosted variant later if wanted. Further unknowns (all from
memory; verify): which `DW_AT_language` Zig writes (if it reported `DW_LANG_C99`, a C filter
would accept Zig DIEs, so the Zig path must select by language of the corpus, not by the DIE's
language code); whether `DW_AT_producer` carries the mode (#96 found rustc's does not, so the
wrapper must record the effective flags); and whether the self-hosted ELF linker keeps
`--emit-relocs` (if not, `-fllvm` with LLD would be needed for R1-R3 truth, or R1-R3 are
`not_measured` as for Go).

**Source CFG: options.**

| option | verdict (nothing probed) |
|---|---|
| **tree-sitter-zig builder in Rust** | The only maintained grammar is `tree-sitter-grammars/tree-sitter-zig` (MIT; 44 stars; last push 2026-09-13; last tag and crates.io release v1.1.2 on 2024-12-22; measured via the GitHub API and crates.io). `maxxnino/tree-sitter-zig` is archived (measured). v1.1.2 predates 0.14-0.17; whether it parses current syntax (labeled `switch` with `continue :label`, from memory; verify; the 0.17 removals) is **unmeasured**. The pilot must measure error nodes as #96 did for Go (0 errors on `gjson.go`). Same structure as the Go builder: the CFG logic stays in Rust, under `LANG_SCORING`. |
| Zig's own `std.zig.Ast` (a Zig helper emitting graphs) | Exact parse by construction, but a second implementation of the truth builder outside the Rust scorer, which `truth.rs` forbids and #96 D3 rejected for Go. Use it as a CI oracle only (parse and function-count agreement), like `go/cfg`. |
| ZIR (`zig ast-check -t`, from memory; verify that release builds print it) | Untyped, per-file, **before** comptime evaluation, so generic and comptime branches are still there; format internal and versioned. Same standing as MIR text (compiler-written data) but it is a lowering, not a CFG, and was not probed. |
| AIR (post-semantic-analysis IR, per instance) | After comptime and with safety checks inserted by the compiler (from memory; verify); dump flags exist only in debug builds of the compiler (from memory; verify). Rejected on design: it contains what D4 keeps out. |
| a grammar written from `grammar.peg` | The 0.17.1 langref's appendix has a PEG grammar (measured). Writing a parser from it is new code with no oracle; not recommended. |

**Constructs: in the reference or not** (by #96 D4's rule: what the source spells out is in,
what the compiler inserts is out; "in" means a branch in the reference graph):

| construct | what the language says | reference |
|---|---|---|
| `if`, `while`, `for`, `switch`, labeled `break`/`continue`, labeled `switch` with `continue :label` | source control flow | **in** |
| `try e` | "equivalent to `e catch \|err\| return err`" (langref 0.17.1, measured) | **in**: a two-way branch, error arm to the function exit, like Rust `?` in MIR |
| `e catch v`, `e catch \|err\| { ... }` | branch on the error union | **in** |
| `e orelse v` | branch on null (langref) | **in** |
| `e.?` | "equivalent to `e orelse unreachable`" (langref) | as `orelse unreachable`, below |
| `unreachable` (and `catch unreachable`, `orelse unreachable`) | debug and safe: a call to panic "reached unreachable code"; fast and small: the optimizer assumes it is never reached (langref) | **in for debug and safe builds** as a branch to EXIT; **out for fast and small**: the path ending in `unreachable` is removed from the reference. The reference is per build mode, as #96 already accepts for `debug_assert!` "where compiled in". A literal `@setRuntimeSafety(true/false)` in the scope overrides the mode (langref: it "sets whether runtime safety checks are enabled for the scope"); a non-literal argument makes the function ineligible. |
| `@panic(...)`, a call to a `noreturn` function | diverges | **in**, to EXIT |
| `std.debug.assert(ok)` | a function whose body is `if (!ok) unreachable;` (langref) | **a call, no branch**: the branch is in the callee. When a release build inlines it, the tool is charged for the inlined branch, the same as any inlining in C. |
| `defer e` | "executes an expression unconditionally at scope exit", in reverse order (langref) | **in as written semantics**: `e` is copied onto every exit edge of its scope. A `defer` without control flow adds no branch. |
| `errdefer e` | runs "if and only if the function returned with an error from the block" (langref) | copied onto error exits. Where the exit's error-ness is not syntactic (`return x` with `x` an error union), the language requires a runtime test: **in**, as the test the semantics define. Flagged for the pilot: if this case is common and contentious, the alternative is to make such functions ineligible. |
| compiler safety checks: integer overflow, index out of bounds, `@intCast` truncation, division by zero, wrong union field, alignment, invalid enum, null pointer cast (the langref's "Illegal Behavior" list, measured) | inserted by the compiler in debug and safe, absent in fast and small | **out**, like Rust's bounds and overflow checks and Go's nil checks (D4). |
| error return traces | on by default in Debug only (langref) | **out**: compiler-inserted bookkeeping. |
| stack probing of large frames (from memory; verify) | compiler-inserted | **out**. |
| `comptime` blocks, `inline for`/`inline while` ("causes the loop to be unrolled", langref), `inline else` switch prongs, `if`/`switch` on a comptime parameter or on `@import("builtin")` | evaluated at compile time; the machine code has one specialised path | **ineligible** (`comptime_control_flow`), counted: the source graph would contain branches no instance has, and resolving them needs semantic analysis. Detection is syntactic and errs toward ineligibility. Measure the share in the pilot; if it is large, revisit with a per-instance rule. |
| generic functions (`comptime T: type`, `anytype` parameters) | one machine function per instance | eligible when no comptime control flow remains in the body; one instance per source function by hash (#96 rule 1). |
| `async`/`await`, `usingnamespace` | removed from the language in recent releases (from memory; verify) | not modelled; a parse error makes the file ineligible. |

**Function identity, names and types.** DIE-based identity applies unchanged (from memory that
Zig emits one `DW_TAG_subprogram` per function with ranges; verify). Zig symbol names are dotted,
fully qualified (`main.foo`, `std.fmt...`), and generic instances carry suffixes (from memory;
verify), so **the C/C++ clone rule does not apply**, as for Go. Zig's default calling convention
is unspecified (from memory; verify); slices are (pointer, length) pairs, error unions and
optionals are aggregates. So the types metric uses #96 D15's rule: defined only when every DWARF
parameter is a scalar class, otherwise `type_not_applicable`; `export fn` / `callconv(.c)` functions
have the C ABI.

**Project-owned functions.** Exclude the standard library (`lib/std` of the toolchain), the package
cache (`build.zig.zon` dependencies; offline after a fetch step, from memory; verify `zig build
--fetch`), vendored C, and generated files. Pure Zig programs on Linux need no libc (from memory;
verify), so the binary contains std and compiler-rt code that is never a row.

**Licensing.** The Zig compiler and standard library are MIT (GitHub API on `ziglang/zig`,
measured; the repository's last GitHub push is 2025-11-27 and the 0.17.0 notes link issues on
`codeberg.org/ziglang/zig`, so development moved to Codeberg). Linked compiler-rt is LLVM's
Apache-2.0 with LLVM exception and musl is MIT (from memory; verify). Projects: permissive only,
dependency tree included, as #96 D12.

**How decompilers are likely to cope** (from memory; verify; nothing was run). Release builds go
through LLVM and look like C or Rust code from the same backend; no Go-style runtime prologue.
Error unions returned in registers as (code, payload) and slices as two registers resemble Rust's
fat pointers, so the arity part of the types metric will be noisy, which is why aggregates are
`type_not_applicable`. Debug builds from the self-hosted x86 backend spill aggressively and use
idioms no C compiler emits; tools tuned on GCC/Clang output may do worse there, which is a
property worth measuring but not if it is confounded with a backend switch inside one table
(D12). No tool in `ci/tools.json` declares Zig support; every tool needs the #96 D8 qualification.

**Status: new.** Recommended as a build-only pilot first (D1): 5 projects, x86-64 only, four modes,
recording build time, parse coverage of the grammar, DWARF join rate, comptime-ineligible share and
binary size, before a selection rule for M2-Zig is fixed.

## 5. Size

Rows are projects x selected functions per (project, build) x builds. "More sources" is reached by
more projects; rows are held near M1's for C and kept small elsewhere, because a row costs sweep
time and a distinct source function is what adds information (M1 already shows 285,875 rows are
7,885 functions).

| table | projects | builds | cap | rows, upper bound | rows, from pilot yields (paper estimate) | distinct source functions (paper estimate) |
|---|---:|---:|---:|---:|---:|---:|
| M1 (frozen, for comparison) | 20 | 48 | 300 | 288,000 | 285,875 (actual) | 7,885 (actual) |
| M2-C | 40 | 24 | 300 | 288,000 | about 285,000 (M1's survival rate) | about 12,000-15,000 (cap x projects; M1 added 31 % in replacements for inlined functions) |
| M2-C++ | 30 | 12 | 150 | 54,000 | about 33,000 | about 3,500-4,500 |
| M2-Rust | 30 | 6 | 150 | 27,000 | about 16,600 | about 5,000 |
| M2-Go | 30 | 4 | 150 | 18,000 | about 13,700 | about 4,000 |
| M2-Zig | 20 (after a 5-project pilot) | 8 | 150 | 24,000 | not estimable (no pilot) | unknown |
| **M2, all tables** | **150** | | | **411,000** | **about 350,000 without Zig** | **about 25,000-29,000 without Zig** |

Pilot inputs for the estimates (from the pilots' `dedup.json`-derived README tables, x86-64 only):
C++ about 98 (gcc) to 125 (clang) distinct project-owned functions per project at O0 and 74-85 at
O2/Os (195, 249, 148, 163, 162, 169 distinct over 2 projects); Rust about 180 at O0, 59 at O2,
68 at Os (360, 118, 137 over 2
projects); Go about 131 at `-N -l` and 98 at default (655, 489 over 5 projects). Rows assume the
same per-project counts on AArch64. These are 9 projects in all: the distributions over 30 projects
are unknown.

Why these counts: C 40 doubles M1's projects at M1's row count; C++, Rust and Go 30 is 1.5x M1's
project count each while their whole tables stay at 5-19 % of M1's rows; Zig 20 is bounded by
supply (section 7). D2 offers smaller and larger options.

**Per-language sweeps run separately.** Each table is its own `sweep` dispatch with its own corpus
manifest, request list and scorer id; tables never share a run, and no two run at the same time,
because all sweeps share the 40-job concurrency cap. `ci/sweep_plan.py` reads the M1 manifest and a
fixed `ARCHES` tuple today; it needs a corpus parameter (section 10).

## 6. Freshness and contamination

### 6.1 Repository-level cutoff

M1's rule is `pushed:>=CUTOFF` (2 years before the snapshot), which admits a 2012 repository that
was pushed in 2025 (#111 7.1: the sample's in-domain projects were created 2012-2018). M2 replaces
it with two facts, both after the cutoff:

1. `created_at` of the GitHub repository (a search qualifier, `created:>=`);
2. the committer date of the repository's root commit(s) on the pinned commit's history, read at
   qualification from the clone (not a search qualifier). This removes repositories created
   recently with imported old history. It does not catch code pasted without history (6.3 is
   the guard for known corpora) and dates can be forged; both stay limitations.

Recommended cutoff: **2026-01-01** for C, C++, Rust and Go (D8). It is after 2025-10-02, the last
LLM4Decompile release #111 lists, so every M2 row is post-release for every release #111 records,
and M2-C's x86-64 gcc O0/O2 rows fall in LLM4Decompile's declared domain (x86-64, GCC O0-O3). That
is #111's second revisit condition, met by construction. Supply at that cutoff is sufficient for all
four (section 7). Zig's supply at that cutoff is 84 permissive repositories at 50+ stars (286 at
10+); the Zig cutoff is decided after the pilot (D8).

### 6.2 Per-row first-appearance date

For each selected row, record (in the corpus manifest, not in a score):

* `repo_created_at`, `root_commit_at`, and the pinned commit's date;
* `first_seen_at`: the committer date of the earliest commit of the pinned history in which the
  function's renamed-level fingerprint (`clones.rs`) appears in a file of the project. For C the
  fingerprint must be computed on raw, unpreprocessed text (#111 7.3: preprocessed text differs per
  arch; a tree-sitter pass on raw files, imperfect under macros and `#ifdef`); for C++, Rust, Go
  and Zig the source is the raw file anyway.

It is metadata for stratifying (for example "rows first seen after a model's weights"), never a
selection criterion beyond 6.1, and never used to choose rows after any tool has run. Cost: the
full-history clone exists at qualification time anyway; the walk is text-only and executes nothing.
#111 7.3's caveats stay: an exact match overstates freshness after a one-token edit, and a body
copied from elsewhere is older than its first commit here.

### 6.3 Fingerprint exclusion

Before any build: drop a function whose renamed-level fingerprint equals one in

* M1's selected sources (all four arches' preprocessed TUs; C only),
* DecBench's 5,404 preprocessed sources (C only; M1 already does this for exact copies),
* any other decompiler training or evaluation corpus the owner lists **whose sources are pinned
  locally** (D16). None is downloaded by this RFC; for C++, Rust, Go and Zig there is no such list
  today. General LLM pretraining corpora (GitHub-wide crawls) cannot be excluded by fingerprint at
  this scale; the cutoff of 6.1 is the guard for them.

M1 projects are excluded by name as well (two of them, `kakahuote1/TinyPKI` and
`HANCORE-linux/OmaQ`, were created in 2025-12 and 2026-08 per #111 7.1 and would otherwise pass
a 2025 cutoff).

### 6.4 Unseen-by-tools path rules (open owner item for Go and Rust; D6)

A function is project-owned only if its DWARF declaration file is inside the project tree and not
under a path the rule excludes. Proposed, per language, as path rules (never a function list):

* **C, C++:** M1's `VENDORED_BASENAMES` and `EXCLUDED_DIRS` unchanged; C++ adds `third_party/`,
  `external/`, `extern/`, `deps/`, `vendor/` directories (the C++ pilot's fail-closed licence scan
  already walks them).
* **Rust:** exclude rustc's `library/` (declaration files under `/rustc/<hash>/library/`), the
  cargo registry and git checkouts (`$CARGO_HOME/registry`, `.../git/checkouts`), `vendor/`, and
  anything under the build's `OUT_DIR` (build-script output). Macro and derive output has no
  declaration site and is already ineligible.
* **Go:** exclude `GOROOT` (`runtime`, std), the module cache, `vendor/`, `golang.org/x/*`, and any
  file whose first line follows Go's generated-code convention (`^// Code generated .* DO NOT
  EDIT\.$`). Only files of the main module's tree are project-owned.
* **Zig:** exclude the toolchain's `lib/` (std, compiler-rt), the package cache, `vendor/` and
  translated C (`@cImport` output).

## 7. Candidate supply

Method: GitHub search API `search/repositories` with `per_page=1`, reading `total_count` only. No
repository was cloned and no dataset was downloaded. Queries ran 2026-12-03 14:40-14:54 UTC; no
response had `incomplete_results`. Common qualifiers: `stars:50..3000 fork:false archived:false
template:false size:<=204800` (M1's window and size cap). "Permissive" is the sum over the ten
licence qualifiers of `enumerate_lang.py` (`mit apache-2.0 bsd-2-clause bsd-3-clause isc zlib
unlicense 0bsd bsl-1.0 mit-0`), one query each (GitHub cannot OR them; a repository has one
detected licence, so the sum does not double count). These are upper bounds before exclusions,
"builds a binary", root-commit date and dependency licences.

| language | created >= 2025-01-01, all / permissive | created >= 2025-07-01, all / permissive | created >= 2026-01-01, all / permissive | M1-style `pushed:>=2024-12-03`, all |
|---|---:|---:|---:|---:|
| C | 2,904 / 1,115 (OSI at least 1,817) | 2,312 / 881 (OSI at least 1,481) | 1,762 / 635 (OSI at least 1,138) | 13,105 |
| C++ | 4,193 / 1,903 | 3,332 / 1,509 | 2,589 / 1,162 | 17,964 |
| Rust | 6,808 / 4,282 | 5,798 / 3,586 | 4,625 / 2,767 | 16,710 |
| Go | 4,477 / 3,022 | 3,596 / 2,403 | 2,579 / 1,718 | 16,847 |
| Zig, `stars:50..3000` | 215 / 153 | 171 / 121 | 119 / 84 | 534 |
| Zig, `stars:10..3000` | 866 / 582 | 659 / 443 | 432 / 286 | not queried |

"OSI" for C adds M1's copyleft licences to the permissive sum (`gpl-2.0 gpl-3.0 lgpl-2.1 lgpl-3.0
agpl-3.0 mpl-2.0 epl-2.0`, one query each); other OSI licences of `enumerate.py` were not queried,
hence "at least". Licence mix at 2026-01-01: MIT is 79 % of C's permissive count, 74 % of C++'s,
63 % of Rust's, 66 % of Go's and 77 % of Zig's; Apache-2.0 is most of the rest.

Expected qualifiers at the recommended cutoff, using the pilots' yields (decided candidates that
qualified: C++ 2 of 13, Go 5 of 23, Rust 2 of 87; C from M1's qualification, 20 of 40 on all four
arches; paper estimate, small samples):

| language | candidates at 2026-01-01 (licence rule of section 4) | pilot yield | expected qualifiers | needed (D2) |
|---|---:|---:|---:|---:|
| C | at least 1,138 | 20 of 40 (M1) | about 570 | 40 |
| C++ | 1,162 | 2 of 14 | about 165 | 30 |
| Rust | 2,767 | 2 of 88 | about 63 | 30 |
| Go | 1,718 | 5 of 24 | about 360 | 30 |
| Zig | 84 (286 at 10+ stars) | no pilot | unknown: at C++'s yield, about 12 (41) | 20 |

Rust has about twice what it needs even at the pilot's poor yield (most losses were missing
lockfiles and copyleft dependencies, both decided before a build). Zig does not have 20 at the
recommended cutoff and 50 stars unless its yield is far above C++'s: its pilot must decide between
an earlier cutoff (2025-01-01: 153 at 50+ stars), a lower star floor, or fewer projects (D1, D8).

The #96 counts (pushed-only window, 2026-12-03: C 13,155, C++ 18,115, Rust 16,748, Go 16,930)
are close to this run's pushed-only column; the difference is the size cap added here and a few
hours of change.

## 8. Cost and schedule

### 8.1 Builds and Azure

Measured: M1's build run (`qualify-arch` run 45460924446) had 82 jobs; the 80 build jobs (20
projects x 4 arches, 12 builds each) took **434 runner-minutes** in all, median 4.3 min per job,
longest 15.2 min, wall clock 33 min, on GitHub's `ubuntu-24.04` runners (job times from the GitHub
API). That is about 27 s per (project, build) for C. M1's qualification run (45438761002, 40
candidates x 4 arches) took 94 minutes of wall clock; its per-job times were no longer listed. The
pilots recorded no build durations.

Azure budget: about 24 VM-hours of D4as_v4 (4 vCPU, 16 GiB; from memory; verify). Paper estimate
of what M2's builds would need on one such VM (C from the measured rate; other languages by
**assumed** minutes per build, to be replaced by the pilot measurements):

| table | builds of qualified projects | qualification O0 builds (candidates x O0 builds) | assumed min per build | VM-hours |
|---|---:|---:|---|---:|
| M2-C | 960 | about 80 x 8 = 640 | 0.45 (measured M1 rate) | about 12 |
| M2-C++ | 360 | about 210 x 2 = 420 | 1-3 (assumption) | 13-39 |
| M2-Rust | 180 | about 400-1,300 x 1 (yield 2.3-7 %) | 3-10 (assumption; dependency trees) | 31-247 |
| M2-Go | 120 | about 145 x 1 | 1-3 (assumption) | 4-13 |
| Zig pilot | 40 | about 5-20 x 4 | 1-3 (assumption) | 1-6 |
| **all** | | | | **about 60-320** |

So the Azure budget cannot build M2. Recommendation (D14): run qualification and builds on GitHub
Actions as M1 was built (the repository is public, `qualify-arch` already pins the image and runs
`--network none`), at a time no sweep runs, and spend the Azure hours only on the Rust and Zig
build-time probes (the two unknowns that dominate the table), each VM deleted with `fission-vm down
linux` after use. Qualification can run candidates in parallel and still select in hash order: the
selected projects are the first N qualifiers in hash order, whatever finished first, and every
verdict is recorded, including those after the Nth.

### 8.2 Sweeps

Measured inputs: one M1 sweep is **3,038 jobs** (`python3 ci/sweep_plan.py --manifest
corpus/m1/manifest.jsonl.gz --registry ci/tools.json`, today's registry: 10 decompile and 13
boundary-track tools per arch, rev.ng sharded on ARMv7); 8,594 binaries; mean stripped binary
311,906 bytes (2,680,521,136 / 8,594); cold about 18 h or more, warm about 4.5-7 h at 40
concurrent jobs (owner's figures for this week). Cold job-hours are at most 18 x 40 = 720, so about
**5.0 job-minutes per binary** or **9.1 job-seconds per row**, all tools together.

Pilot binary sizes (stripped, from the pilot manifests): C++ 595,590 bytes mean (1.9x M1), Rust
8,824,228 (28x), Go 24,049,992 (77x). Whole-binary analysis (Ghidra auto-analysis, angr's CFG,
rev.ng lifting) grows with size; per-function decompilation does not. The estimate therefore gives a
range: the low end from rows or binaries, the high end scaling the per-binary cost by the size ratio.

| table | jobs per sweep (23 tool-tracks x projects x arches) | binaries (paper estimate) | cold job-hours, low (rows / binaries) | cold job-hours, high (size-scaled) | cold wall-clock at 40 |
|---|---:|---:|---:|---:|---|
| M1 (measured) | 3,038 | 8,594 | 720 | 720 | about 18 h |
| M2-C | about 6,000 (jobs scale with projects, not builds) | about 8,600 (M1's 8.95 per project-build) | about 720 | about 720 | about 18 h, plus per-job setup for twice the jobs (unmeasured) |
| M2-C++ | 1,380 | about 720 (2 per project-build, pilot) | 60-83 | about 114 | about 1.5-3 h |
| M2-Rust | 1,380 | about 360 | 30-42 | about 850 | about 0.75-21 h |
| M2-Go | 1,380 | about 144 (1.2 per project-build, pilot) | 12-35 | about 925 | about 0.3-23 h |
| M2-Zig | 920 | unknown | | | unknown |

These are paper estimates: the job count assumes every registered tool runs every language (in
practice only tools that pass D5's qualification run a language), and the high end assumes cost
proportional to size, which overstates per-function tools. **Measure before fixing sizes**: one
pilot binary per language through every registered tool, as #96 D9 (c) asked and no one has done
yet. A Go binary that exceeds the 290-minute job deadline for one tool needs sharding by binary
(`"shards"` in `ci/tools.json`, as rev.ng on ARMv7 already does).

Warm sweeps of M2 tables reuse outputs per binary as M1's do (`reuse.rs`), so after the first cold
sweep a table costs only the tools whose key changed.

### 8.3 Hugging Face storage and uploads

Measured: the dataset `sjkim1127/freshbench-v2` uses 13,843,892,450 bytes at revision
`b295c8dae8b8ccf5c680dba0e06808257f1efa62` (Hugging Face API `usedStorage`). Paper estimate from
bytes per (project, build) in M1 and the pilots:

| table | bytes per (project, build) | units | estimate |
|---|---:|---:|---:|
| M2-C | 14.1 MB (M1: 13,558,883,354 / 960) | 960 | about 13.6 GB (relocation sections add an unmeasured amount) |
| M2-C++ | 24.1 MB (pilot: 288,892,699 / 12) | 360 | about 8.7 GB |
| M2-Rust | 426.7 MB (pilot: 2,560,115,953 / 6) | 180 | about 77 GB |
| M2-Go | 98.2 MB (pilot: 981,548,900 / 10) | 120 | about 11.8 GB |
| M2-Zig | unknown | 160 | unknown, probably small |
| **total** | | | **about 111 GB, to about 125 GB with today's 13.8 GB** |

Rust's unstripped binaries are 94 % of the Rust pilot's bytes; the profile override of 4.3 is the
lever, if it proves code-neutral. The free-tier storage limits for public datasets were not checked
(from memory: public storage is "best effort" and large repositories should contact Hugging Face;
verify).

**What the owner must upload** (credentials are the owner's; nothing is uploaded by this RFC), per
language, after its qualification and build: one subtree `m2-<lang>/` (binaries, stripped
variants, sources or source archives, `targets.json`, licences, build records, manifest) at a new
revision recorded in `corpus/m2-<lang>/README.md`; then the truth artifact (`freshbench truth
build`) and the RE-truth pack for that language, each pinned by digest. Five corpus uploads, five
truth artifacts and up to four RE-truth packs (none for Go), in the order of D9.

### 8.4 Schedule

No dates are promised; the sequence is section 10. The longest external item is the first cold
sweep of M2-C (about 18 h, like M1's) and the Rust build and qualification (unmeasured).

## 9. Decisions

Each: options, then a **Recommend** line. Nothing is dispatched before these are answered.

**D1. Zig in M2 or as a pilot first.**
(a) A full M2 workstream now; (b) a raw build-only pilot of 5 projects (x86-64, four modes) that
measures grammar coverage, DWARF join, comptime-ineligible share, build time and binary size, and
joins M2 when its source reference passes the same probes #96 ran; (c) leave Zig to a later
milestone.
*Recommend (b).* Nothing about Zig has been probed, the grammar predates the current syntax, and
the 50-star supply is a few hundred repositories.

**D2. Projects per language.**
(a) C 40, C++ 30, Rust 30, Go 30, Zig 20 after its pilot (section 5); (b) 20 each like M1; (c) C 60,
others 40.
*Recommend (a)*, with the C++/Rust/Go numbers confirmed only after the per-binary cost
measurement of 8.2.

**D3. C build matrix.**
(a) M1's 48 builds (4 arches x gcc/clang x O0 O1 O2 O3 Os O2-noinline), about 2x M1's sweep cost
at 40 projects; (b) 24 builds (O0 O2 Os), M1's rows and cost with 2x the projects; (c) 32 builds
(O0 O2 O3 Os).
*Recommend (b).* M1 keeps measuring O1, O3 and O2-noinline; O0/O2/Os line up with the C++, Rust and
Zig tables.

**D4. Architectures of the new languages.**
(a) x86-64 and AArch64 (#96 6.2), i686/ARMv7 later; (b) all four now.
*Recommend (a).*

**D5. The #96 D8 qualification threshold.**
(a) 50 % of the language's sample of rows with valid line mappings, same for every language;
(b) 25 %; (c) a number per language.
*Recommend (a)*, fixed before any tool result, so `qualify-language` stops reporting
`threshold_unset`.

**D6. Unseen-by-tools path rules for Go, Rust (and Zig).**
(a) The path rules of 6.4; (b) (a) plus a fixed list of top crates/modules by name; (c) none
beyond "inside the project tree".
*Recommend (a).* Path rules are facts of the build; a popularity list is a judgement.

**D7. Relocations from the start.**
(a) `-Wl,--emit-relocs` in every M2 build whose linker supports it, with `-ffunction-sections` for
C and C++ (#95 Option B; complete static-call truth); (b) `--emit-relocs` without
`-ffunction-sections`; (c) no flags, a truth-only rebuild later (#95 Option A).
*Recommend (a).* M2's code is new anyway; Go's R1-R3 are `not_measured`; Zig as its pilot shows.

**D8. Freshness cutoff.**
(a) created and root-committed on or after 2025-01-01; (b) 2025-07-01; (c) 2026-01-01; Zig's cutoff
decided after its pilot in each case.
*Recommend (c).* It is after every LLM4Decompile release (#111) and supply is sufficient (section 7).

**D9. Order of the language workstreams.**
(a) C, C++ (truth exists), then Go, then Rust, with the Zig pilot beside Go; (b) #96 D11's C++, Go,
Rust and C last; (c) all in parallel.
*Recommend (a).* C and C++ need only a rule, builds and qualification; Go's reference is the
simpler of the two new builders; Rust needs MIR lowering and the most build capacity.

**D10. C in M2 and the headline.**
(a) M2-C becomes the C headline once published; M1 stays published, frozen, as its own table;
never pooled; (b) M1 stays the headline and M2-C is a second C table; (c) pool M1 and M2-C rows.
*Recommend (a).* M2-C is fresher, has relocation truth, admits hot/cold functions and has 2x the
projects. (c) mixes two selection rules in one denominator.

**D11. Selection gates for C++, Rust, Go and Zig.**
(a) At least 50 eligible project-owned functions at O0 in every O0 build, no maximum, 150 per
(project, build), size cap 200 MB, first N qualifiers in hash order; (b) the pilots' per-language
minimums and maximums (C++ 50, Go 40-600, Rust 30-400) and 50 MB.
*Recommend (a).* The per-build cap already bounds rows; a maximum only excluded large projects.

**D12. Zig toolchain and backend.**
(a) one pinned release (the newest at freeze, 0.17.1 today) for every project, `-fllvm` in every
mode; (b) an allowlist of sha-pinned releases matching each project's declared version; (c) one
release with default backends.
*Recommend (a).* One code generator family per table; yield is measured in the pilot.

**D13. Rust projects without a committed `Cargo.lock`.**
(a) not qualified (pilot behaviour); (b) generate a lock at fetch time and record it.
*Recommend (a).* The project's own pins; supply allows it.

**D14. Where builds and qualification run.**
(a) GitHub Actions (`qualify-arch` style), outside sweep windows; Azure only for the Rust and Zig
build-time probes, within about 24 VM-hours; (b) Azure for all builds.
*Recommend (a).* Section 8.1: M2's builds need about 60-320 VM-hours.

**D15. Per-row first-appearance date.**
(a) record `repo_created_at`, `root_commit_at` and `first_seen_at` for every row (6.2); (b)
repository-level dates only.
*Recommend (a)*, as manifest metadata that no selection or score reads.

**D16. Fingerprint exclusion lists.**
(a) M1 and DecBench sources for C now; other corpora only when the owner names them and their
sources are pinned locally; (b) also attempt general pretraining corpora.
*Recommend (a).* (b) is not feasible by fingerprint; the cutoff covers it.

## 10. Implementation order

Nothing starts before section 9 is answered. Each step is its own PR (or PR chain) per language;
the language seam (#106) is reused, not reopened.

1. **Seam reuse and rule files.** A `Language::Zig` variant and a `lang/zig.rs` stub in
   `LANG_SCORING` (no C id move: `scoring_files.rs` keeps `lang/*` outside the C domain; checked
   by `tests/scorer_identity.rs`). `selection/enumerate_lang.py` gains `created:` and Zig; a
   committed rule file per language (cutoff, gates, N, stop rule). `ci/sweep_plan.py` and
   `sweep.yml` take a corpus manifest and its arch list instead of M1's.
2. **Per-language PRs**, in D9's order: C (rule, `-ffunction-sections -Wl,--emit-relocs`, raw-text
   fingerprint for `first_seen_at`); C++ (AArch64, rule); Go (tree-sitter-go builder, `go/cfg`
   oracle in CI, `variable_parameter` results, path rules); Rust (MIR lowering, AArch64 std,
   path rules); Zig pilot (Dockerfile pin, build-only). Every scoring change carries the tests the
   root `AGENTS.md` requires.
3. **Probes before qualification.** One pilot binary per language through every registered tool
   (per-binary cost, 8.2); Rust and Zig build times on Azure (8.1). Sizes in D2 are confirmed or
   cut here.
4. **Qualify.** Candidate qualification on GitHub Actions in hash order, all verdicts kept; tool
   qualification per language with D5's threshold.
5. **Hugging Face upload** by the owner, per language: corpus subtree, then the truth artifact and
   RE-truth pack; `corpus/m2-<lang>/README.md` pins revision and digests; `manifest verify` run on
   the downloaded tree.
6. **First M2 sweep**, one language at a time, never beside another sweep; publication through the
   existing gate with that language's scorer id.

## 11. What was not verified

* **Nothing was built or run.** No clone, no build, no decompiler, no scorer change. Every row,
  function, cost and storage figure for M2 is a paper estimate from M1's and the pilots' recorded
  numbers.
* **Pilot numbers are small samples**: 2 C++, 2 Rust and 5 Go projects, x86-64 only. Yields and
  per-project counts may not hold over 30 projects or on AArch64.
* **Build times** for C++, Rust, Go and Zig are assumptions; only M1's C build time is measured.
* **Sweep cost per binary** for Go and Rust: the size-scaled upper bound is an assumption about how
  whole-binary analysers scale.
* **Root-commit dates**, "builds a binary", dependency licences and exclusions were not applied to the
  candidate counts; they are upper bounds.
* **Zig**: grammar coverage of current syntax; DWARF quality of either backend; `DW_AT_language`
  and producer contents; `-fllvm` and `--emit-relocs` behaviour; the 0.17.1 CLI spelling of the
  optimization flags; `build.zig.zon` version pinning and offline fetch; symbol naming; calling
  convention; how any decompiler handles Zig binaries. All marked in 4.5.
* **D4as_v4 size** and Hugging Face storage limits (from memory).
* **The scorer-batch PRs (#113, #116, #117)** were open when this was written; their owner
  decisions are cited from their descriptions.

## 12. Appendix: exact queries and raw counts

Run with `gh api -X GET search/repositories -f q=<query> -f per_page=1`, reading `total_count`,
2.2 s apart. `<T>` is `fork:false archived:false template:false size:<=204800`.

```text
 13105  language:"C" stars:50..3000 pushed:>=2024-12-03 <T>
  2904  language:"C" stars:50..3000 created:>=2025-01-01 <T>
   827  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:mit
   192  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
    17  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    41  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     6  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:isc
    12  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:zlib
    14  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     4  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     2  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  2312  language:"C" stars:50..3000 created:>=2025-07-01 <T>
   661  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:mit
   151  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
    10  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    31  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     5  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:isc
     8  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:zlib
    12  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     2  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     1  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  1762  language:"C" stars:50..3000 created:>=2026-01-01 <T>
   499  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:mit
   102  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     7  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    17  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     3  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     4  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     2  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     1  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
 17964  language:"C++" stars:50..3000 pushed:>=2024-12-03 <T>
  4193  language:"C++" stars:50..3000 created:>=2025-01-01 <T>
  1356  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:mit
   406  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
    13  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
   100  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     3  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:isc
     1  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:zlib
    15  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     0  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     9  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  3332  language:"C++" stars:50..3000 created:>=2025-07-01 <T>
  1093  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:mit
   314  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     7  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    74  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     3  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:isc
     0  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:zlib
    12  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     0  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     6  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  2589  language:"C++" stars:50..3000 created:>=2026-01-01 <T>
   863  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:mit
   230  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     6  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    46  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     3  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     9  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     0  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     5  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
 16710  language:"Rust" stars:50..3000 pushed:>=2024-12-03 <T>
  6808  language:"Rust" stars:50..3000 created:>=2025-01-01 <T>
  2678  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:mit
  1528  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
     9  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    35  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
    12  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:isc
     1  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:zlib
    14  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     5  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     0  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  5798  language:"Rust" stars:50..3000 created:>=2025-07-01 <T>
  2238  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:mit
  1288  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     7  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    25  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
    11  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:isc
     1  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:zlib
    11  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     5  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  4625  language:"Rust" stars:50..3000 created:>=2026-01-01 <T>
  1738  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:mit
   985  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     4  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    17  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
    10  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:isc
     1  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     7  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     5  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
 16847  language:"Go" stars:50..3000 pushed:>=2024-12-03 <T>
  4477  language:"Go" stars:50..3000 created:>=2025-01-01 <T>
  1990  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:mit
   960  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
    12  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    43  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     5  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:isc
     0  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:zlib
     8  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     3  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     1  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  3596  language:"Go" stars:50..3000 created:>=2025-07-01 <T>
  1596  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:mit
   754  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     6  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    35  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     5  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:isc
     0  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:zlib
     4  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     3  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  2579  language:"Go" stars:50..3000 created:>=2026-01-01 <T>
  1138  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:mit
   549  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     6  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    19  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     1  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     2  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     3  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
   534  language:"Zig" stars:50..3000 pushed:>=2024-12-03 <T>
   215  language:"Zig" stars:50..3000 created:>=2025-01-01 <T>
   125  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:mit
    24  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
     3  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:isc
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:zlib
     1  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
   866  language:"Zig" stars:10..3000 created:>=2025-01-01 <T>
   484  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:mit
    82  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    10  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     1  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:isc
     1  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:zlib
     4  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:unlicense
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:0bsd
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:mit-0
   171  language:"Zig" stars:50..3000 created:>=2025-07-01 <T>
    96  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:mit
    23  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
     2  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:isc
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:zlib
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
   659  language:"Zig" stars:10..3000 created:>=2025-07-01 <T>
   363  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:mit
    72  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:apache-2.0
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:bsd-2-clause
     7  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:isc
     1  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:zlib
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:unlicense
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:mit-0
   119  language:"Zig" stars:50..3000 created:>=2026-01-01 <T>
    65  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:mit
    17  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
     2  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
   432  language:"Zig" stars:10..3000 created:>=2026-01-01 <T>
   229  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:mit
    53  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:bsd-2-clause
     4  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:isc
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:zlib
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:unlicense
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:mit-0
   121  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:gpl-2.0
   484  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:gpl-3.0
    17  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:lgpl-2.1
     8  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:lgpl-3.0
    61  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:agpl-3.0
    11  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:mpl-2.0
     0  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:epl-2.0
   107  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:gpl-2.0
   411  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:gpl-3.0
    11  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:lgpl-2.1
     5  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:lgpl-3.0
    55  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:agpl-3.0
    11  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:mpl-2.0
     0  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:epl-2.0
    82  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:gpl-2.0
   357  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:gpl-3.0
     9  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:lgpl-2.1
     2  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:lgpl-3.0
    43  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:agpl-3.0
    10  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:mpl-2.0
     0  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:epl-2.0
```
