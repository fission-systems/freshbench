# RFC: debugger-support tracks (static)

Status: **proposal, not implemented.** This RFC changes no scoring code, adapter, registry
entry or workflow. Owner approval of the Decisions section is required before any track is
built. Repository facts are as of `origin/main` at `da222e6` (2026-12-16). Probe measurements
are from 2026-12-16 (section 9).

Related: [`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) (accepted 2026-12-03; R1-R5 and the
analysis export envelope). This RFC adds two tracks to that framework, R6 and R7, and reuses
its rules, statuses, export envelope and pre-registration. It reopens one of its decisions:
row 7b (stack-frame size, dropped), for the reason given in section 4.
[`rfc-dynamic-analysis.md`](rfc-dynamic-analysis.md) is the companion RFC, proposed in a
separate pull request, for debuggers that run binaries; this RFC executes nothing.

## Contents

1. [Summary](#1-summary)
2. [Standing rules this RFC respects](#2-standing-rules-this-rfc-respects)
3. [What exists today](#3-what-exists-today)
4. [Candidate tracks: keep, pilot or drop](#4-candidate-tracks-keep-pilot-or-drop)
5. [Specification](#5-specification)
6. [Tool contracts, participation and correlated engines](#6-tool-contracts-participation-and-correlated-engines)
7. [Truth and corpus needs](#7-truth-and-corpus-needs)
8. [Scorer identity, harness hash and rollout](#8-scorer-identity-harness-hash-and-rollout)
9. [Feasibility probe](#9-feasibility-probe)
10. [Risks](#10-risks)
11. [Decisions requested](#11-decisions-requested)
12. [Appendix: files](#appendix-files)

## 1. Summary

A debugger on a stripped binary depends on analysis that sits under any decompiler: how to
unwind a frame (so a backtrace can be drawn), where a variable lives at a given instruction (so
its value can be shown), and where a function's body starts (so a breakpoint stops after the
prologue). This RFC measures those analyses statically, with truth from the unstripped build's
compiler metadata only.

* **R6 unwind at call sites: pilot, then first-wave track.** Truth is the unstripped build's
  CFI row at each direct call instruction (`.eh_frame` on x86-64, i686 and AArch64;
  `.debug_frame` on ARMv7). Tools get the existing no-unwind stripped variant. The headline is
  the stack depth at the call, `CFA - SP`, graded only where the truth's CFA rule is SP-based;
  the comparable rate is published beside it. Callee-saved slots and the return-address slot
  are pre-registered secondary metrics, published once three independent engines export them.
* **R7 variable location by PC: pilot only.** Truth is DWARF `DW_AT_location` expressions and
  location lists, restricted to registers and CFA-relative stack slots, scored for both recall
  and precision. Only one engine family (Ghidra's) can export per-PC live ranges today, so
  nothing is published until three independent engines can.
* **Breakpoint address (`prologue_end`): drop.** GCC 16.2 (the M1 compiler) emits no
  `prologue_end` flag in any function of the probe on any architecture or optimisation level,
  and no tool in the survey exports a prologue end.

The probe (section 9) built a 16-function C file in the pinned M1 cross image for both
compilers, four architectures and five optimisation levels (40 configurations; M1 also has
`O2-noinline`, which the probe did not build), and extracted truth with pyelftools,
cross-checked by `llvm-dwarfdump`. No built binary was executed.

## 2. Standing rules this RFC respects

| rule | how the RFC honours it |
|---|---|
| Static only; no corpus binary is executed | Nothing runs. Truth is read from ELF and DWARF; tools analyse the stripped file. Dynamic evaluation is the separate RFC [`rfc-dynamic-analysis.md`](rfc-dynamic-analysis.md). |
| Truth is tool-independent | CFI (`.eh_frame`, `.debug_frame`) and DWARF (`DW_AT_location`, location lists, `DW_AT_frame_base`, `DW_AT_call_return_pc`) of the unstripped build, plus call relocations of the re-truth link. No disassembler or debugger is truth. |
| No composite score | One table per track, as in the RE tracks RFC section 6.3. |
| "Doesn't export" is not "failed" | Capability is declared in `ci/tools.json` (`"tracks"`) before any result exists; undeclared is `not_applicable`. |
| Missing evidence is never a perfect score | A site or variable the tool does not report is a miss; R7 also charges what a tool claims beyond the truth (precision). |
| No calibration that invites fitting | Every scored quantity is relative to the CFA, which the ABI fixes. No per-function shift is fitted (section 4 explains why this differs from the dropped row 7b). |
| Pre-registration | Definitions, truth rules and metrics are fixed here and frozen by a golden fixture with expected truth (section 8, step 2) before any tool result exists. `docs/rfc-assets/debug/` is the probe, not that fixture. |
| Existing rows and scorer id unchanged | R6 and R7 are new `NON_SCORING` modules with their own track scorer id. Keeping no-unwind exports needs a change to `reuse.rs`, which is in the harness hash (section 8). |
| No tool-specific parsing | One export schema per track; an adapter translates the tool's own analysis and adds none. |
| Independence | Fission is one of the measured tools and the author builds it. Its R6/R7 export, if any, is written to the same contract and authored or reviewed by someone other than its maintainers (RE tracks D15; the review mechanism is not chosen yet). |

## 3. What exists today

* **No-unwind variant.** `boundaries.rs` (`UNWIND_SECTIONS`, line 136) builds a stripped
  variant with `.eh_frame`, `.eh_frame_hdr`, `.ARM.exidx` and `.ARM.extab` zeroed and their
  headers set to `SHT_NULL`. The boundary track lists functions on it.
* **Track lines on that variant are discarded.** `reuse::recorded` (`reuse.rs`, around line 325)
  keeps track lines for the `as-built` input only: what a tool says about the no-unwind copy "is
  not one" of its statements. R6 needs that to change (section 8).
* **Types metric.** `adapters/README.md`: `variables` carry `kind` (`arg`/`stack`/`register`),
  `arg_index`, `stack_offset` and `addresses`. Locals are matched by `stack_offset` with one
  shift calibrated per function. Every adapter that fills `addresses` today exports reference
  sites (tokens, lines or def/use instructions), not live ranges (section 6).
* **Call truth.** The re-truth pack (`docs/re-truth.md`) records call-graph edges per function
  (`from`, `to` or `import`, `kind`) with no call-site address, and indirect calls only as a
  per-function count. R6 needs per-site truth, which is new (section 7).
* **Row 7b.** The RE tracks RFC dropped stack-frame size: "tools use different frame
  conventions; the types metric already needs a per-function shift calibration. A track whose
  scale is a calibration fit invites fitting."

## 4. Candidate tracks: keep, pilot or drop

| # | candidate | verdict | reason |
|---|---|---|---|
| R6 | Unwind information at direct call sites | **PILOT, then first wave** | Truth exact at return sites on every lane checked (section 9.1). The quantity tools compute, SP depth from the entry SP, converts to `CFA - SP` by one constant per ABI, so no fit is involved. Three independent engines can translate depth (section 6), subject to D6. |
| R6 (async) | Unwind information at every PC | **DROP for now** | Needed only for the innermost frame (breakpoint, signal, sampling). Clang's ARMv7 `.debug_frame` does not describe epilogues (0 of 16 return sites correct at -O0, 10 of 16 at -O2), so per-PC truth is not exact on every lane. |
| R7 | Variable location by PC | **PILOT, unpublished** | Truth is exact for register and CFA-relative locations. Only the Ghidra lineage can export per-PC live ranges today. |
| R8 | Breakpoint address after the prologue | **DROP** | No truth for GCC (no `prologue_end` in any of 20 GCC configurations), and no tool exports it. A "first address on another line" heuristic matches Clang's flag in only 6 to 12 of 16 functions, so it cannot stand in as truth. |

**Why R6 is not row 7b again.** Row 7b would have compared frame sizes in each tool's own frame
convention and needed a fitted shift per function. R6 compares `CFA - SP` at a call. The CFA is
defined by the ABI (the SP value before the call instruction that entered the function), and
every engine found by the survey reports depth relative to the entry SP. The conversion is a
per-architecture constant `C`: 8 on x86-64, 4 on i686, 0 on AArch64 and ARMv7. Nothing is
fitted per function or per tool. Where the truth's CFA rule names the frame pointer,
`CFA - SP` is not derivable from CFI alone, and the site is `not_measured` instead of guessed.

## 5. Specification

### 5.1 Common conventions

These follow RE tracks section 5.1:

* Addresses are ELF virtual addresses written `"0x..."`; ARM Thumb bit 0 is cleared before
  scoring (the probe found pyelftools CFI rows keep it set).
* **Sign convention.** `sp_depth` is the number of bytes the SP is below its value at function
  entry (`entry SP - SP`, non-negative in a normal frame). A stack slot is given as `sp_offset`,
  its signed byte offset from the entry SP (negative below it). The scorer computes
  `CFA - SP = sp_depth + C` and `cfa_offset = sp_offset - C`. Example, x86-64: after
  `push rbp`, `sp_depth` is 8, `CFA - SP` is 16, and rbp's slot has `sp_offset` -8 and
  `cfa_offset` -16.
* **Statuses** per (tool, binary, track): `pass`, `fail`, `not_applicable`, `not_measured`,
  `unknown`, `infrastructure_error`, as in the RE tracks. A declared track with no line is
  `fail`. A binary with no comparable unit (for example every Clang AArch64 build for R6 depth,
  whose call sites all have an FP-based CFA) is `not_measured`, never `pass`. Otherwise the
  binary is measured and its rates are reported.
* Truth comes only from project compile units. Subprograms from other units (the probe found
  libgcc's `__divsi3`, `__aeabi_idivmod`, `__aeabi_ldiv0` and `__aeabi_idiv0` on ARMv7) are
  excluded.
* Code without CFI is `not_applicable`: PLT stubs on AArch64 and ARMv7, `call_weak_fn`,
  `__x86.get_pc_thunk.*`, libgcc helpers. GCC's split `.cold` parts are their own FDE and start
  from the parent's frame state; they are scored like any other CFI-covered code.
* Project flags decide what truth exists (`fbcc` does not filter `-funwind-tables`,
  `-fno-omit-frame-pointer` or `-fno-asynchronous-unwind-tables`). A function with no CFI is
  `not_applicable` for R6, never a tool failure.

### 5.2 R6: unwind at call sites

**Tool input.** The no-unwind stripped variant from `boundaries.rs`, on all four arches. On
x86-64, i686 and AArch64 the ordinary stripped file still carries `.eh_frame`, so scoring it
would measure CFI parsing, not unwind analysis. On ARMv7 the stripped file has no usable
unwind data for project code either way (section 9.1).

**Scored unit.** (caller function, direct call instruction): a call whose target is given by a
relocation in the re-truth relocation copy (section 7). Excluded from the pilot:

* tail calls (a jump, so there is no return address; the jump follows the epilogue, whose CFI is
  wrong on Clang ARMv7). A later revision may add them on lanes where a tail-site check like
  `epilogue_check.py` passes;
* indirect calls (`DW_TAG_call_site` gives them only where present, and it is absent at -O0 and
  on Clang ARMv7 at every level);
* callers that re-truth marks `truth_incomplete`: `not_measured`.

**Truth.** The CFI row in force at the call instruction's address in the unstripped build
(`.eh_frame` on x86-64, i686 and AArch64; `.debug_frame` on ARMv7). From the row:

* `cfa_rule`: (register, offset), or `expression` (for example GCC i686 `main`, CFA in ECX).
* `depth = CFA - SP`, defined only when `cfa_rule` names SP; otherwise the site is
  `not_measured` for the depth metric.
* `saved`: the set of (callee-saved register, CFA offset) with an `offset(N)` rule, excluding
  the return-address column.
* `ra`: the return-address column's CFA offset. On AArch64 and ARMv7 a non-leaf function saves
  x30 or lr before its calls; a site where the column is still a register rule is reported as
  such.

**Export** (one track line in list mode, in the envelope of `adapters/README.md`):

```json
{"track": "unwind",
 "sites": [{"site": "0x401020", "sp_depth": 16,
            "saved": [{"reg": "rbx", "sp_offset": -16}],
            "ra": {"sp_offset": 0}}]}
```

* `site` is the call instruction's address.
* `sp_depth`, `sp_offset`: section 5.1. Adapters translate units and signs only; the scorer
  applies `C`.
* `saved` and `ra` are optional. Register names are the ABI names; the scorer maps them to DWARF
  register numbers with one fixed table per architecture.

**Metrics** (per binary, aggregated per arch, compiler and optimisation level):

* **Depth exactness (headline):** sites where the tool's `CFA - SP` equals the truth, over sites
  where the truth's CFA is SP-based. Published with the comparable rate (comparable sites over
  all scored sites), because that rate moves a lot. In the probe the share of call sites with an
  FP-based CFA was 96 to 100 % at -O0 except GCC AArch64 (12 %); 12 to 16 % at -O1 and above,
  except GCC i686 `-Os` (96 %, it keeps the frame pointer) and Clang AArch64 (100 % at every
  level).
* **Saved slots (secondary):** precision and recall over (site, register, CFA offset).
  Pre-registered now; published once three independent engines export it (D4).
* **Return-address slot (secondary):** exactness on AArch64 and ARMv7 only. On x86 it is always
  CFA-8 or CFA-4 and carries no information.
* A scored site the tool did not list is a miss. A listed site that is not a scored site is
  reported separately as `extra`; it does not change depth exactness.

### 5.3 R7: variable location by PC (pilot)

**Tool input.** The ordinary stripped file.

**Truth.** For each variable DIE of an out-of-line subprogram in a project compile unit:
`DW_AT_location` (a single expression) or its location list, as (address range, location).
Scorable locations:

* a register (`DW_OP_regN`), or
* a stack slot as `CFA + k`. This covers `DW_OP_fbreg` when `DW_AT_frame_base` is
  `DW_OP_call_frame_cfa` (GCC on all four arches) or `DW_OP_call_frame_cfa; DW_OP_consts N;
  DW_OP_plus` (Clang i686 at -O1 and above: `CFA + N + k`), and `DW_OP_bregN` or `fbreg` over a
  register frame base (Clang otherwise) when the CFI row in force uses the same register.
  Anything else is `not_measured`.

`not_applicable`: `DW_OP_entry_value`, `DW_OP_stack_value` and implicit values,
`DW_AT_const_value`, no location, dereferenced pointers (VLAs), and empty address ranges
(location views). `DW_OP_piece` composites are excluded from the pilot.

**Export:**

```json
{"track": "varloc",
 "vars": [{"function": "0x401000", "name": "i",
           "ranges": [{"start": "0x401010", "end": "0x401040",
                       "loc": {"reg": "ebx"}},
                      {"start": "0x401040", "end": "0x401060",
                       "loc": {"sp_offset": -20}}]}]}
```

`end` is exclusive. `sp_offset` follows section 5.1; the scorer converts it to a CFA offset.

**Matching.** Within a function, tool variables are matched one-to-one to scorable DWARF
variables by maximum-weight bipartite matching, where the weight of a pair is the number of PC
bytes on which both give the same location. Ties between matchings of equal total weight are
broken by preferring, in order, the lower DWARF DIE offset and then the tool's earlier listing
position. Names are never used.

**Metrics:**

* **Recall:** matched bytes with equal locations, over truth bytes with a scorable location.
* **Precision:** matched bytes with equal locations, over all bytes the tool claims inside
  scorable truth ranges, including the bytes of unmatched tool variables.

A tool that exports nothing has recall 0 for that function, never a perfect score. Exporting
every register and slot over the whole function raises recall but lowers precision.

**Relation to the types metric.** R7 does not change the types metric or its calibration. It
measures where a value is, not what type it has.

### 5.4 Not specified

R8 (breakpoint address), asynchronous per-PC unwinding, tail and indirect call sites in R6, and
inlined variables in R7 (the probe file had none, so their truth has not been checked).

## 6. Tool contracts, participation and correlated engines

The survey read the source of each registered tool at its pinned revision, and of three
candidates not in `ci/tools.json` (ddisasm, RetDec, Rizin); no tool was run. "Can translate"
means the tool computes and exposes it and the adapter only converts format. No adapter exports
any of this today.

| tool | R6 depth | R6 saved slots / RA | R7 per-PC ranges |
|---|---|---|---|
| Ghidra | can translate: `CallDepthChangeInfo.getSPDepth` | can translate: `UnwindAnalysis.computeUnwindInfo` (Debugger module; headless loading unverified) | partial: per-instance storage, no cover in Java |
| ghidra-rs | call sites only: `FuncCallSpecs::get_spacebase_offset` | no | can translate: `HighVariable::getCover` (mapping p-code ops to addresses: D6) |
| angr | `StackPointerTracker` (runs angr's own analysis: D6) | only registers it is asked to track | partial: access sites |
| B2R2 | can translate: `StackPointerPropagation` | no | no |
| Rizin (candidate) | can translate: `sp_delta` in project JSON | no | partial: accesses |
| radare2, r2dec | weak: per-instruction deltas or a text column | no | partial: `afvxj` sites |
| Kuna, Unlace, Borer, Fission, Manifold, r2sleigh | internal only | Borer, Fission internal | partial or no |
| Reko, rev.ng, ddisasm (candidate), RetDec (candidate) | no | no | no |

No tool synthesises unwind tables from its own analysis. ddisasm copies `.eh_frame` CFI 1:1, so
it has nothing on the no-unwind variant.

**Correlated engines.** The survey found lineage the RE tracks RFC section 6.4 did not list:

* Kuna's README says it was "originally ported from Ghidra"; Unlace's root commit is shared with
  Kuna and its README says its engine comes from Kuna. Ghidra, ghidra-rs, Kuna and Unlace are
  one engine family for R6 and R7.
* r2sleigh's README says it runs with "no radare2 in the process": it has its own loader,
  lifter and analysis. RE tracks section 6.4 groups it with radare2; that grouping should be
  re-checked for R1-R4 too (D8).
* Rizin forked from radare2 and rewrote its stack tracking; whether it counts separately is D8.

With those families counted once, R6 depth has three independent engines that can translate it
(Ghidra family, B2R2, and angr if D6 accepts it), four with Rizin. R6 saved slots have one
(Ghidra). R7 per-PC ranges have one (Ghidra family). That is why R6 depth is the headline and
the rest wait (D4, D5).

## 7. Truth and corpus needs

* **Per-site call truth (new).** For each direct call relocation in the re-truth relocation
  copy, the call instruction's address: the relocation offset minus the opcode length before the
  field (x86 `e8`: offset - 1), or the relocation offset itself where the relocation covers the
  instruction (AArch64 `CALL26`, ARM `CALL`/`THM_CALL`). The opcode before the field decides call
  versus jump, as re-truth already does for x86-64. This is a new field of the truth pack and
  bumps its `track_truth_id`. The re-truth rebuild has not been dispatched; R6 waits for it.
* **CFI** is in every unstripped M1 build already: `.eh_frame` on x86-64, i686 and AArch64 (both
  compilers emit asynchronous tables by default), `.debug_frame` on ARMv7 for both compilers.
  `.ARM.exidx` carries nothing usable under M1 flags: GCC emits no `.fnstart` for C, and Clang
  marks functions `.cantunwind`, which GNU ld merges. Even with `-funwind-tables` (not an M1
  flag) it holds one opcode program per function, valid only in the body, so it gives no per-PC
  CFA (`docs/rfc-assets/debug/out/*-unwind.txt`).
* **Shared objects:** the probe linked them without `--emit-relocs`, so call sites in `.so`
  files were not checked. The re-truth link covers shared objects; its R6 use is unverified.

## 8. Scorer identity, harness hash and rollout

* R6 and R7 are new modules (`unwind.rs`, `varloc.rs`) in `NON_SCORING`
  (`crates/freshbench/scoring_files.rs`) with their own track scorer ids. `score::SCORER`, the
  language ids and every existing row stay byte-identical.
* `export.rs` gains two `Track` variants (`unwind`, `varloc`). An unknown track line is already
  that track's failure there, so tools that do not declare them are unaffected.
* **`reuse.rs` must change.** `reuse::recorded` drops track lines for the no-unwind input. R6
  needs the `unwind` track kept for that input (and only that track). `reuse.rs` is in the reuse
  `HARNESS` list, so the change gives every reuse key a new value and forces a cold sweep. It
  belongs in a batched change window like RE tracks section 8.4.
* Order: (1) this RFC; (2) a golden fixture (a small ELF and its expected truth, like
  `crates/freshbench/tests/fixtures/re_truth`) with a test that fails when the extraction rules change; (3) truth
  packs built and their digest recorded; (4) the `reuse.rs` change in a batched window;
  (5) adapters declare the track; (6) R6 pilot report on the sample set, including a check of
  CFI rows at call sites against an independent decoder; (7) publication decision.

## 9. Feasibility probe

Built in the pinned M1 cross image
(`ghcr.io/fission-systems/freshbench-build-cross@sha256:83f041f7…`, GCC 16.2.0, Clang 23.1.6,
GNU ld 2.44, `--network none`) with the corpus wrappers `fbcc-gcc` and `fbcc-clang`. One
16-function C file (locals, loops, alloca, a VLA, a variadic, a leaf, a tail call, a `cold`
path, recursion, a struct by value, 64-bit values on 32-bit targets, floating point), 2
compilers × 4 arches × 5 levels, each as an executable linked with `--emit-relocs` and as a
shared object. Truth read on the host with pyelftools 0.33, cross-checked with LLVM 22.1.8
`llvm-dwarfdump`/`llvm-readelf`; `llvm-objdump` only for evidence checks. No built binary was
executed. Scripts and tables: [`docs/rfc-assets/debug/`](rfc-assets/debug/).

### 9.1 R6

* `.eh_frame` covers every byte of every function in all 30 x86-64, i686 and AArch64
  configurations. At return instructions, checked in the 12 -O0 and -O2 builds of those arches,
  every row is exact.
* ARMv7 `.debug_frame` covers 16 of 16 functions for both compilers. GCC's is exact at returns;
  Clang's is not (0 of 16 at -O0, 10 of 16 at -O2) because epilogues are undescribed. Rows at
  call sites were not checked separately; the pilot adds that check (section 8, step 6).
* pyelftools and `llvm-dwarfdump` agree on every row both render as register plus offset in the
  16 -O0 and -O2 builds. `llvm-dwarfdump` lists 1 or 2 extra rows on i686 and both decoders 3
  unmatched rows each on ARMv7 (`crosscheck_cfi.txt`).
* Call sites with an FP-based CFA (so depth is `not_measured`):

  | arch | gcc O0 | clang O0 | gcc O2 | clang O2 |
  |---|---|---|---|---|
  | x86-64 | 25/25 | 25/25 | 3/22 | 3/22 |
  | i686 | 24/25 | 25/25 | 3/23 | 3/24 |
  | aarch64 | 3/25 | 25/25 | 3/22 | 22/22 |
  | armv7 | 26/26 | 26/26 | 3/23 | 3/23 |

  GCC i686 `-Os` keeps the frame pointer (22 of 23). The three remaining FP sites at -O2 are the
  alloca/VLA functions.
* Callee-saved and return-address rules at call sites vary per function on every arch (for
  example GCC AArch64 -O2 saves x30 at CFA-8, -56, -72 and -168), so the secondary metrics
  discriminate.

### 9.2 R7

* -O0: every GCC variable has a single location, `DW_OP_fbreg` on a `DW_OP_call_frame_cfa`
  frame base (58 of 59). Clang has 59 single locations and one location list per build, over a
  register frame base; on ARMv7 53 of 60 variables are SP-based (`DW_OP_breg13`).
* -O2: 54 to 59 of 60 variables have a location, 36 to 51 through location lists. Mean list
  coverage of the function range is 0.64 to 0.80 (GCC) and 0.48 to 0.76 (Clang).
  `DW_OP_entry_value` appears for 14 to 19 variables (0 on i686), implicit or stack values for 10
  to 20, `DW_OP_piece` for 1 to 5.
* By PC bytes at -O2 (`t2_cfa.jsonl`): register locations 21 to 56 %, `not_applicable` 7 to
  37 %, memory 4 to 70 %. 97 to 98 % of GCC's memory bytes are CFA-relative directly. For Clang,
  conversion through the CFI row is exact for 95 % (x86-64), 96 % (i686), 63 % (AArch64) and
  17 % (ARMv7, -O0) of memory bytes; the rest is `not_measured`. The probe script treated Clang
  i686's composite frame base as CFA-direct and ignored its constant, so the Clang i686 figure is
  unverified.

### 9.3 Breakpoint address

| compiler | functions with `prologue_end` |
|---|---|
| GCC 16.2, all arches and levels | 0 |
| Clang 23.1, all arches and levels | 1 per function; from -O1, 6 to 9 of 16 at `low_pc` (0 on i686) |

### 9.4 What the probe could not show

Real M1 projects (one synthetic file only), `O2-noinline`, inlined variables, C++, call sites
in shared objects, CFI rows at call and tail-call sites checked independently, and whether any
tool's export matches the truth (no tool was run).

## 10. Risks

* **Low comparable rate at -O0.** Depth is `not_measured` at nearly every -O0 call site except
  GCC AArch64. The comparable rate is published so the table is not read as covering them.
* **Engine concentration.** R6 secondary metrics and R7 rest on the Ghidra family today.
  Publishing them early would give one lineage several rows; D4 and D5 hold them back.
* **Adapter boundary.** angr's `StackPointerTracker` and ghidra-rs's cover mapping are the
  tools' own analyses, but calling them may go beyond what the decompile adapter calls today
  (D6).
* **Cold sweep.** The `reuse.rs` change moves every reuse key (section 8).
* **Project flags.** A project that disables unwind tables removes R6 truth for its functions;
  those are `not_applicable` and counted.

## 11. Decisions requested

**D1. Tracks.** Recommended: R6 pilot then first wave, R7 pilot unpublished, R8 and async
unwinding dropped.

**D2. R6 input variant.** Recommended: the no-unwind variant on all four arches. Alternative:
also report the as-built stripped file as a separate column (it measures CFI parsing).

**D3. R6 headline.** Recommended: depth exactness on SP-based direct call sites, with the
comparable rate always shown beside it.

**D4. R6 secondary metrics.** Recommended: saved slots and return-address slot are
pre-registered now and published only when three independent engines export them.

**D5. R7 publication.** Recommended: no publication until three independent engines export
per-PC ranges; the pilot runs on the sample set only.

**D6. What counts as translation.** Recommended: calling a tool's own analysis API that its
default pipeline runs (angr `StackPointerTracker`, Ghidra `CallDepthChangeInfo`) is
translation; turning instances or access sites into live ranges in the adapter is not.

**D7. Fission's export.** Recommended: same contract, authored or reviewed by someone other than
its maintainers (as RE tracks D15).

**D8. Engine families.** Recommended: Ghidra, ghidra-rs, Kuna and Unlace count as one engine for
R6 and R7. Re-check r2sleigh's grouping with radare2 for R1-R4, and decide whether Rizin counts
apart from radare2.

**D9. Harness change window.** Recommended: make the `reuse.rs` change together with other
deferred harness changes, in one cold sweep.

## Appendix: files

| file | purpose |
|---|---|
| `docs/rfc-assets/debug/src/dbg.c` | probe source |
| `docs/rfc-assets/debug/run.sh`, `build_in_image.sh`, `build_unwind_variant.sh` | build in the pinned image (`--network none`) and truth extraction; `LLVM_BIN` may name the LLVM tools' directory |
| `docs/rfc-assets/debug/analyze.py` | truth extraction (symbols, relocations, CFI, DWARF locations, line table) |
| `docs/rfc-assets/debug/summarize.py`, `t2_cfa.py`, `epilogue_check.py`, `crosscheck_cfi.py` | tables and cross-checks |
| `docs/rfc-assets/debug/summary_exe.md`, `summary_so.md` | per-configuration tables quoted in section 9 |
| `docs/rfc-assets/debug/epilogue_check.txt`, `crosscheck_cfi.txt`, `t2_cfa.jsonl` | CFI exactness at returns; decoder agreement; R7 byte shares |
| `docs/rfc-assets/debug/out/gcc-unwind.txt`, `clang-unwind.txt` | `.ARM.exidx` contents with `-funwind-tables` (ARMv7, -O2) |
