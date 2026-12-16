# RFC: reverse-engineering tool-completeness tracks

Status: **proposal, not implemented.** No scoring code, adapter or workflow changes with this RFC.
Owner approval of the Decisions section (below) is required before any track is built.
Date of the measurements quoted here: 2026-12-03.

Implementation status: accepted 2026-12-03 (all of D1-D15). Phase 1 (the analysis export
envelope, `tracks` declarations) is in `export.rs` (PR #104). Phase 2 (truth) is `freshbench
re-truth` and the manual `re-truth.yml` rebuild, documented in [`re-truth.md`](re-truth.md); the
rebuild has not been dispatched. Corrections found while building it:

* **7.2's identity premise is replaced** (owner decision (b), 2026-12-04): with GNU ld 2.44 an
  `--emit-relocs` link does not strip to the plain link's bytes (inserted `.rela.*` headers move
  the section indices `.dynsym`'s `st_shndx` keeps; an empty `.tm_clone_table` is kept). Every
  binary is linked twice; the plain link must strip to M1's stripped sha256, and the relocation
  copy must be the plain link's load image after naming those differences (`re-truth.md`).
* **5.3's "a PC32 to a function is an address" is false for local callees on x86-64**: GNU as
  writes `R_X86_64_PC32` against a section symbol for a call to a static function in another
  section (`.text.startup`, `.text.unlikely`); the call or jump opcode before the field decides.
* **5.5's `S + A` is not the target of an x86-64 RIP-relative reference through a section
  symbol** (`S + A + 4 + k`, `k` the size of a trailing immediate): placed only when every
  candidate lies in one object, else `ambiguous`. GCC's section anchors on AArch64/ARM hide the
  object behind a later displacement: such references are `ambiguous` too.

Related: [`docs/rfc-multilang-corpus.md`](rfc-multilang-corpus.md) (separate, concurrent RFC on
languages beyond C). Tracks here are specified for C first. Where the two interact it is noted
under "Interaction with the multi-language RFC".

## 1. Summary

FreshBench today measures decompilation (how close printed C is to source) plus two secondary
checks: function boundaries and call-site agreement. A reverse engineer also relies on what sits
under the decompiler: the call graph, jump-table resolution, cross-references, the disassembly,
and a tool that does not crash. This RFC proposes extending FreshBench into a measure of
**tool completeness** with a small set of independent *tracks*, each with:

* ground truth from compiler and linker metadata only (relocations, DWARF, symbols, ARM mapping
  symbols), never from another tool;
* a machine-readable export contract every tool may implement or decline;
* its own per-track table, never summed into a composite;
* a per-metric status (`pass` / `fail` / `not_applicable` / `not_measured` / `unknown` /
  `infrastructure_error`), so "the tool does not export this" is never scored as "the tool
  failed".

Recommended first wave (cleanest truth, cheapest adapters): **R1 call graph**, **R2 jump tables
(x86 family first)**, **R3 cross-references (function to data object)**, **R5 robustness and
cost**. Second wave: **R4 disassembly (pilot)**. Dropped or merged: standalone noreturn and
tail-call tracks (merged into R1 as edge attributes), calling convention/arity (already in the
types metric), stack-frame size, library identification (no clean truth on M1).

Probe result in one paragraph (section 9). On a 4-architecture freestanding C project built with
clang 22 and `--emit-relocs`, relocation plus DWARF truth reproduced the 26 call edges that
`llvm-objdump` decodes (used as an audit, never as truth) on x86-64, i686, AArch64 and ARMv7, and
recovered the two switch tables with their exact entry counts (9 and 7) on x86-64 and i686. Adding
`--emit-relocs` left `.text` byte-identical on all four architectures in that probe. Two real
traps showed up as numbers: calls to `static` functions in the same section carry **no**
relocation (23 of 26 edges survive), and ARMv7/AArch64 switch tables are not recoverable from
relocations. Fission and radare2 were scored against that truth to show the mechanics; those
numbers are on a toy binary and are not a comparison of tools.

## 2. Standing rules this RFC respects

These come from `AGENTS.md`, the README and the owner's earlier decisions. Every design choice
below is checked against them.

| rule | how the RFC honours it |
|---|---|
| Static only; never run outputs or corpus binaries | No track executes anything. The probes build ELF files and read them; nothing built is run. Differential execution is not proposed. |
| Truth is tool-independent: compiler/linker metadata | Truth = relocations (`--emit-relocs`), DWARF (`DW_TAG_call_site`, `DW_AT_call_tail_call`, `DW_AT_noreturn`, line tables), symbols, ARM mapping symbols, `.llvm_jump_table_sizes`. A disassembler is used only as an **audit** that can remove a row from scoring, never as truth (section 5.2). |
| No composite score | One table per track. A capability matrix shows which tracks a tool declares, without ordering tools. |
| "Doesn't export" is not "failed" | Capability is declared per tool before results exist (section 6.2); undeclared means `not_applicable` for that track. PR #86 (requiring a return type would have scored 5 of 9 tools 0%) is the model. |
| Pre-registration | Definitions, truth rules and metrics are fixed here and frozen by a golden truth fixture before any tool result exists (section 6.5). The author also builds Fission, which is one of the measured tools. |
| Harness hash and the ~23 h cold sweep | Section 8: all contract changes that must touch `adapters.rs`, `boundaries.rs`, `evidence.rs` or `reuse.rs` are batched into one window with the already deferred changes. Everything after lives outside the hashed files. |
| M1 rows and scorer id change only when a track is added; existing metrics stay byte-identical | Each track is a new module listed in `NON_SCORING`, with its own `track_scorer_id`. Section 8.3 shows why `score::SCORER` does not move. |
| No fixups, no tool-specific parsing | Export schemas are fixed per track; an adapter translates, as today (`adapters/AGENTS.md`). |

## 3. What exists today (facts, with code references)

* **Metrics and rows.** `rows.rs` defines `MetricStatus` (`pass`, `fail`, `not_applicable`,
  `not_measured`, `unknown`, `infrastructure_error`) and `Statuses` with exactly five fields
  (`ged`, `joern_ged`, `types`, `recompile`, `strict`). `rows.rs` is in `SCORING`
  (`crates/freshbench/scoring_files.rs`), so a new field there would change `score::SCORER` and
  every row id. The RFC therefore does not extend `Statuses`.
* **Boundaries.** `boundaries.rs` ("list mode") gives tools no addresses; truth is `STT_FUNC`
  symbols plus DWARF ranges; PLT stubs are not scored; ARM Thumb bit cleared. It has the
  with/without-unwind variants (`UNWIND_SECTIONS`). It is in both `SCORING` and the reuse
  `HARNESS` list.
* **Call sites.** `callsites.rs` (`NON_SCORING`) takes truth from `llvm-objdump -d` of the
  unstripped binary (direct `call`/`bl`/`blx` plus tail `jmp`/`b` to function starts), not from
  metadata. It is a CLI check, not in rows. R1 would replace it with metadata truth and keep it
  as the audit.
* **Evidence contract.** `evidence.rs` and `adapters/README.md`: every decompile output must
  carry `line_mappings`, `variables`, `return_type`.
* **Speed.** `speed.rs` and `timing.jsonl` give wall time, CPU time of the process tree and
  peak RSS per binary; the boundary rows carry the same `Usage`.
* **Identity.** `identity.rs` (#89): a function is `(binary sha256, entry, DIE offset)`; the name
  is an attribute. Track truth keys on the same identity.
* **Reuse.** `reuse.rs` keys a reused output on tool, version, `adapter_sha256`, `env_sha256`,
  `harness_sha256`, binary sha256, request and limits (section 8).
* **Tools** (`ci/tools.json`): fission, ghidra, angr, kuna, borer, unlace, ghidra-rs, revng,
  r2sleigh, reko (`decompile: false`), r2dec, manifold (`decompile: false`, `sweep: false`),
  b2r2 (`decompile: false`). Three already take part only in the boundary track, which is the
  precedent for analysis-only tools.

### 3.1 What M1's pinned builds provide

From `build/fbcc.py`, `build/build_project.py` and local M1 binaries (1,067 unstripped binaries
of six builds under a local `corpus-data/m1/binaries`, read only):

| property | finding | consequence |
|---|---|---|
| Debug info | every local binary has `.debug_info` (DWARF 5) and `.eh_frame` (1,067 of 1,067 listed; 6 builds) | line tables and DWARF call sites are available without rebuild |
| Relocations in code | **0** binaries have `.rela.text` / `.rel.text`; the wrapper's base flags are `-g -fno-builtin` and it drops `-Wl,-s` etc. but adds no `--emit-relocs` | relocation truth needs a rebuild (section 7) |
| Link type | gcc x86-64/i686/AArch64 builds are mostly `ET_EXEC` (160 of 174, 161 of 175, 160 of 174), clang builds are all `ET_DYN` (PIE or shared objects) | both absolute and PC-relative jump tables occur; dynamic relocations (`.rela.dyn`, `.rela.plt`) already exist |
| DWARF call sites | `DW_TAG_call_site` present at O2 (128 in one gcc `.so`, 122 in one clang `.so`), absent at O0 | at O0 relocations are the only metadata source for edges |
| `DW_AT_noreturn` | 1 in a 57-function gcc O2 object, 0 in a clang O2 object, 1 in a gcc O0 object | sparse (declared noreturn only); not a track (section 4) |
| Optimization/flags | O0..O3, Os, O2-noinline; clang adds `-grecord-command-line` | no `-ffunction-sections`, no `-fdata-sections` |

## 4. Candidate tracks: keep, merge or drop

| # | candidate | verdict | reason |
|---|---|---|---|
| R1 | Call graph (direct, tail, indirect resolution rate, imports) | **KEEP, first wave.** Absorbs candidate 4 (tail-call) | Truth = code relocations to function symbols plus `DW_TAG_call_site`; probe: exact on 3 of 4 arches before the `static` caveat. Tail-call is an edge attribute (`DW_AT_call_tail_call`, a `JUMP26`/`THM_JUMP24` relocation), not a separate metric. |
| R2 | Switch / jump-table resolution | **KEEP, first wave, x86 family only at first** | Truth = relocations in read-only data (x86-64, i686, both compilers) and clang's `.llvm_jump_table_sizes`. Probe: 9 and 7 entries recovered exactly. AArch64/ARMv7 tables are assembler-resolved offsets with no relocation: `not_measured` there. |
| R3 | Cross-references: code to data, strings, globals | **KEEP, first wave** | Truth = relocations in code to object symbols and read-only data. Level of comparison is (function, data object), not instruction address, so no decoder is needed. |
| R4 | Instruction boundaries / disassembly | **KEEP as a pilot, second wave** | Positive truth is incomplete (line-table rows are a subset of instruction starts). Negative truth exists only where metadata gives it: ARM `$d` mapping-symbol ranges (data inside `.text`). So: recall of known starts on all arches, over-disassembly precision on ARM only. |
| 4 | noreturn and tail-call | **MERGE tail-call into R1; DROP noreturn as a track** | `DW_AT_noreturn` marks only functions *declared* noreturn (1 per binary in the sample above). The compiler's inferred noreturn (infinite loop, tail call to abort) is not in DWARF. Report a count under R1 only when a binary has at least one truth case; otherwise `not_applicable`. |
| R5 | Robustness and cost | **KEEP, first wave** | No truth needed; `timing.jsonl` exists. New: per-mode status (ok / crash / timeout / oom / no_output / malformed output). |
| 7a | Calling convention / arity | **DROP** | Arity and parameter classes are already in the types metric against DWARF. |
| 7b | Stack-frame size | **DROP** | A CFI-derived push depth is clean, but tools use different frame conventions; the types metric already needs a per-function shift calibration. A track whose scale is a calibration fit invites fitting. |
| 7c | Library / FLIRT-style identification | **DROP for M1** | M1 binaries link libc dynamically, so there is no statically linked library code whose name the symtab could certify. Revisit with a static-linking corpus. |
| 7d | PLT stub to import name | **FOLD into R1** | `.rela.plt` JUMP_SLOT relocations name the import; they exist in M1 today. Edges to imports are R1 edges whose callee is an import name. |
| 7e | Data-in-code (ARM) | **FOLD into R4** | Mapping symbols `$a`/`$t`/`$d`. |
| 7f | Function naming | **DROP for M1** | Same reason as 7c. |

No kept track needs a reference tool for truth. Tracks 7a-7c and 7f would, or would duplicate an
existing metric.

## 5. Specification of kept tracks

### 5.1 Common conventions

* **Unit and denominator.** The pinned corpus manifest and the truth pack define what is
  expected; tool output never defines the denominator (AGENTS.md "Evaluation population").
* **Function identity.** Edges and references are keyed by entry address and resolved to
  `FunctionIdentity` (#89). Thumb bit cleared on both sides, as `boundaries.rs` does.
* **Scope of tool output.** A tool exports for the *stripped* binary only. The unstripped binary
  is used only by the scorer to map addresses to true functions.
* **Reporting bins.** Every track table is reported per architecture, per optimization level and
  per compiler (as the leaderboard already does) and per size band of the *caller* function
  (`bands.rs`, source CFG nodes) for R1 and R3, per switch size for R2. Rows are clustered by
  project for the 95% interval (`intervals.rs`).
* **Dedup.** The unit of replication is the binary. Renamed-clone copies
  (`corpus/m1/duplicates-<arch>.json`) are handled as the existing dedup view does: a caller
  function that is a non-first member of a renamed-clone group contributes its edges to the
  all-row view and not to the dedup view. Distinct (project, source function) triples are the
  denominator of the dedup view, so a project that copies one helper eight times does not count
  eight times.
* **Truth pack.** One gzip JSON per (build, project) holding, per binary: `binary_sha256` (of
  the M1 *stripped* file, the thing the tool saw), per-function entries, edges, tables and
  references with an `evidence` label (`reloc`, `dwarf_call_site`, `llvm_jt_sizes`,
  `mapping_symbol`), plus `audit` results. Deterministic: sorted keys, no timestamps. Same
  provenance rules as `docs/truth-artifact.md`.

### 5.2 Truth completeness audit (applies to R1, R2, R3)

Relocation truth can be incomplete: the probe shows that a call to a `static` function in the
same section is resolved by the assembler and carries no relocation. DWARF call sites repair
that at O1 and above on x86 and AArch64 but not on Thumb, and not at O0 (no call sites).

Rule: at truth-build time, an independent decode of the unstripped binary (`llvm-objdump -d`,
the same tool `callsites.rs` already uses) is compared with the metadata truth, **per caller
function**. A caller whose decoded direct-call set is not a subset of the metadata truth is
marked `truth_incomplete`. Such a caller's edges are scored for recall (an edge the metadata
proves is still an edge) but excluded from precision, and its status for precision is
`not_measured`. The disassembler never adds an edge to the truth. This is the only place a
disassembler appears, and it can only remove rows from a metric, never add expected answers.
(Owner question D6 asks whether even that is acceptable.)

### 5.3 R1: call graph

**Truth.**

* Direct edge (caller entry, callee entry): relocation in the caller's code of a call type
  against a function symbol, or against a section symbol plus addend (static callee): x86-64
  `R_X86_64_PLT32`, i686 `R_386_PLT32`/`R_386_PC32`, AArch64 `R_AARCH64_CALL26`/`JUMP26`, ARM
  `R_ARM_THM_CALL`/`THM_JUMP24`/`THM_JUMP19`/`R_ARM_CALL`/`JUMP24`; union with
  `DW_TAG_call_site` + `DW_AT_call_origin` (callee DIE).
* Edge kind: `tail` if `DW_AT_call_tail_call` or the relocation is a jump type, else `call`.
* Imports: relocation against an undefined symbol or a `.rela.plt` entry gives an edge to an
  import name; the scorer matches it by name (the imports are named by the dynamic symbol table
  the tool sees too).
* Indirect call sites: `DW_TAG_call_site` without `DW_AT_call_origin` (count per function).
  Truth does **not** give per-site targets. It gives the *address-taken set*: functions whose
  address is stored in data (data relocations to functions) or materialised by code
  (non-call relocations against functions). Any real target of an indirect call in a statically
  linked image must be in that set or be exported.
* Build flags: `-Wl,--emit-relocs` (lld/GNU ld) or `-q` (Gold). Already has `-g`. M1 does not
  have it (section 3.1); rebuild needed (section 7).

**Tool contract.** Per binary, one JSON document (section 8.2 gives the shared envelope):

```json
{"track": "callgraph", "functions": [{"start": "0x...", "end": "0x..."|null}],
 "edges": [{"from": "0x<caller entry>", "to": "0x<callee entry>"|null, "import": "puts"|null,
            "kind": "call"|"tail"|"unknown", "site": "0x<call instruction>"|null}],
 "indirect_sites": [{"site": "0x...", "from": "0x...", "targets": ["0x..."]}]}
```

`kind` and `site` are optional; tools that omit them are scored on the edge set only.

**Metrics.**

* edge recall, edge precision, F1 over function-level edges (multiplicity ignored);
* *conditional* recall: over edges whose caller and callee the tool also listed as functions
  (isolates "found the edge" from "found the function", since an edge needs both endpoints);
* tail-edge recall (only where truth has tail edges);
* indirect: **soundness violations** (reported targets outside the address-taken set and not
  exported symbols: definite false positives) reported next to **site resolution rate** (sites
  with at least one reported target). Resolution rate alone rewards guessing, so it is never
  shown without the violation count and is not a ranking metric.

**Status mapping.**

| situation | status |
|---|---|
| tool declared R1, edge set parsed, caller has complete truth | measured values (per-binary pass is "edge F1 = 1.0 and no violations"; values carry the detail) |
| tool did not declare R1 | `not_applicable` |
| declared, but crashed / timed out / output unreadable | `fail` (the tool's) |
| harness or truth-build failure (rebuild hash mismatch, scorer panic) | `infrastructure_error` |
| caller marked `truth_incomplete` (precision only) | `not_measured` |
| O0 indirect sites (no call-site DIEs) | `not_measured` for the resolution rate; address-taken set still measured |
| binary with zero truth edges | `not_applicable` (never a perfect) |

**Known traps.**

* Calls to `static` functions inside one section have no relocation (probe: 23 of 26 edges
  remain; DWARF restores them on x86/AArch64 at O2 but not on Thumb: 23 of 26 even with DWARF).
  `-ffunction-sections` restores all 26 on x86-64, i686 (with the corrected PC-relative handling)
  and AArch64, but **changes `.text` bytes** on x86-64, i686 and ARMv7 in the probe, so it
  cannot be used on M1's pinned binaries (section 7).
* x86-64 `R_X86_64_PC32` against a function is a `lea`, not a call; only `PLT32` is a call. On
  i686 it is the reverse (`R_386_PC32` is the call). The probe's first extractor got this wrong
  (2 spurious edges in the PIE build) until the type table was made per-architecture.
* `SHT_REL` architectures (i686, ARMv7): in a **linked** file the in-place value is the final
  `S + A`, not the original addend, so the addend must be reconstructed (`A = V - S`, for PC
  relative `A = V - S + P`). Reading it raw produced wrong i686 jump and xref truth in the probe
  (7 instead of 10 xrefs, 0 instead of 2 tables) until fixed. ARM call relocations encode the
  addend in instruction bits; calls through a section symbol on ARM are not decoded by the
  probe and are exactly the case the audit exists for.
* PLT/veneer stubs: found starts inside PLT sections are not scored (existing rule). Linker
  veneers (ARM/AArch64 long branches) and thunks are not in the symbol table of these
  freestanding probes; real M1 links need a check in the pilot.
* LTO: `fbcc.py` removes `-flto*` and fat-LTO options; a corpus with LTO changes edge truth
  (inlined, IPA-cloned `.constprop`/`.isra` functions). `FunctionIdentity` handles clones as
  distinct functions; the edge truth then follows the clone symbols.
* Dynamic binaries: a call through a PLT stub is an import edge. Tools that follow the PLT into
  `libc` must not add edges into libraries: edges whose callee is outside the binary are
  matched only by import name.
* Mid-function entry points (`case.0x...` fragments, cold `.part`/`.cold` blocks): a callee
  address inside a true function that is not its entry is a miss, not a partial credit.

### 5.4 R2: jump-table (switch) resolution

**Truth.**

* x86-64 and i686, both compilers, absolute or PC-relative tables: relocations in read-only data
  whose resolved target lies **inside** a function but not at its entry. Entry target =
  `S + A` for absolute entries and `S + A - (P - T)` for table-relative entries, where `T` is
  the table start, taken from the code relocation that references the table. Probe: exact.
* Clang: `-mllvm -emit-jump-table-sizes-section` writes `.llvm_jump_table_sizes` (table address
  plus entry count). Probe: 2 sections, entries 9 and 7 on x86-64 and i686, equal to the
  relocation truth. Not emitted on AArch64 or ARMv7 in the probe (the AArch64 switch compiled
  to compare-and-branch and the ARMv7 one to an inline `tbb` table, which sits in `.text`
  behind a `$d` mapping symbol with no relocation). It is an optional cross-check on x86, not
  a second truth.
* AArch64/ARMv7 (both compilers) and GCC tables: offsets are resolved by the assembler. No
  metadata gives the target set. Status `not_measured` until a metadata source exists. An ARM
  `$d` range proves a data island exists but not its targets.
* Table-per-switch keyed by the function that contains the jump; multiple tables per function
  matched one-to-one by maximum Jaccard overlap of target sets, ties by lowest table address.

**Tool contract.**

```json
{"track": "jumptables",
 "tables": [{"jump": "0x<indirect jump>", "function": "0x...", "targets": ["0x..."], "table": "0x..."|null}]}
```

**Metrics.** Per truth table: *exact* (target sets equal, status `pass`), *partial*, *missed*.
Entry recall and precision over matched tables. **Spurious tables per binary**: reported
multi-target jumps with no truth table (complete on x86 because every compiler table has
relocations; hand-written assembly is the exception and is listed in the audit).

Probe on the toy: radare2 (flags `case.<jump>.<n>`) found both true tables with exactly 9 and 7
cases on x86-64 and i686, and one extra 4-case table at an indirect call through a function
pointer array on x86-64 (a false positive the spurious-table metric would count). Fission's
`callgraph`/`xrefs` JSON has no switch-table export that was inspected, so it is `unknown`,
not scored.

**Status mapping.** Truth source absent for the arch/compiler: `not_measured` (the same for
every tool). Tool did not declare R2: `not_applicable`. Declared and exported zero tables where
truth has some: `fail`. Table sets equal: `pass`. Partial: `fail` with the overlap in the value.

**Known traps.** PIE vs non-PIE encodings (both handled in the probe); `-fno-jump-tables`;
bounds-checked ranges that compile to bit tests or compare chains (the AArch64 probe): no table
means no truth, not a miss; tables shared between two switches; indirect jumps that are
tail calls through a function-pointer array (an R1 indirect site, not an R2 table); jump
tables in `.data.rel.ro` for PIE with dynamic relative relocations (the `.rela.dyn` entries are
still present without `--emit-relocs`).

### 5.5 R3: cross-references (code to data)

**Truth.** Relocations located in code whose target is a data object: object symbol plus addend
(`R_X86_64_PC32`, `R_386_32`, `AArch64 ADR_PREL_PG_HI21` + `ADD_ABS_LO12_NC`/`LDST*_LO12_NC`,
`THM_MOVW_ABS_NC` + `MOVT_ABS`), or read-only section plus addend for string literals. The
comparison unit is (function entry, data object start) so no instruction decoder is required
and an ADRP/ADD pair or a MOVW/MOVT pair counts once. Strings in merged sections have no symbol;
they match by exact start address.

**Tool contract.**

```json
{"track": "xrefs", "refs": [{"from": "0x<instruction>", "to": "0x<target>", "kind": "data"|"string"|"code"}]}
```

The scorer maps `from` to the containing true function and `to` to the containing data object.

**Metrics.** recall and precision of (function, data object) pairs, split into globals,
strings, and function-pointer references (the latter shared with R1's address-taken set). Rows
whose tool listed a different function boundary at `from` are mapped by containment, not
penalised twice.

**Status mapping.** As R1. A binary with no data references: `not_applicable`.

**Known traps.** GOT-relative and GOTOFF accesses in PIC code (i686 PIE: the probe's extractor
found 8 of 10 pairs, ARMv7 PIE 9 of 10, because `R_386_GOTOFF`/`GOTPC` and `R_ARM_GOT_PREL`
are not handled yet: truth extraction work, not tool failure); data-to-data references
(excluded); local `static` objects present as local symbols in the unstripped symtab (kept);
anchor symbols with `-fdata-sections` or `-fsection-anchors`; compiler-merged string tails;
LTO-removed objects; literal pools (ARM `$d` in `.text`) are data inside code, listed by their
mapping symbols and therefore excluded from "instruction" counts.

### 5.6 R4: disassembly / instruction boundaries (pilot)

**Truth.** Two metadata sources, deliberately narrow:

* *Known instruction starts*: addresses of DWARF line-table rows (`is_stmt` and not). They are a
  strict subset of the instruction starts, so they support **recall of known starts** only.
  A tool that decodes nothing wrong still cannot be proven wrong between rows.
* *Code/data islands on ARM*: `$a`/`$t` ranges are code, `$d` ranges are data (the probe's
  ARMv7 binary has `$d` inside `.text` for the `tbb` table and literal pools). An instruction a
  tool reports inside a `$d` range is a **definite over-disassembly**. On x86 no equivalent
  metadata marks data in `.text`, so over-disassembly is not measured there (`not_measured`).

**Tool contract.** `{"track": "disasm", "instructions": ["0x..."], "data_ranges": [{"start","end"}]}`
per executable section; `data_ranges` optional.

**Metrics.** recall of known starts; ARM: over-disassembly count and precision against `$a/$t`
ranges; Thumb bit handling as `boundaries.rs`.

**Why a pilot.** Truth cannot say a tool decoded *every* instruction right, and a linear-sweep
baseline (objdump) would score recall 1.0 on known starts. The track only has teeth with the
ARM negatives. The RFC recommends running it as a pilot and publishing it only if the ARM
over-disassembly rate separates tools meaningfully (decision D4).

### 5.7 R5: robustness and cost

No truth. For every (tool, binary, mode) record: `ok`, `crash`, `timeout`, `oom`, `no_output`,
`malformed`, plus wall time, CPU time of the process tree and peak RSS, using the `Usage`
already in `timing.jsonl` and boundary rows. Rates per tool per architecture; times
reported as medians with max, per binary-size band. `failure_kind` (`adapters.rs`) does not
have an `oom` category today; adding it is on the deferred list (section 8.4).

Status: crash and timeout under the per-call and per-binary limits are `fail` (the tool's);
a job-deadline cut or an unreadable adapter result is `infrastructure_error`
(`reuse.rs` already treats the job's own deadline specially).

## 6. Tool contracts, capabilities and reporting

### 6.1 Per-tool export today (`ci/tools.json`)

Legend: **T** exports today (verified locally by running it), **W** can with adapter work
(judged from `adapters/README.md` and the tool's published interface; **not run**), **?** not
inspected, **N** cannot. Only Fission (and, outside `tools.json`, radare2) were run for this RFC.

| tool | R1 call graph | R2 jump tables | R3 xrefs | R4 disasm | R5 | notes |
|---|---|---|---|---|---|---|
| fission | **T** (`callgraph --json`, `xrefs --json`; probe) | ? (no switch export seen) | **T** (probe) | W (`disasm`) | T | built from `target-review`, `fission_cli 0.5.0 (not a release build)` |
| ghidra | W (FunctionManager and ReferenceManager in the existing headless script; list mode already exists) | W (computed-jump references) | W | W | T | adapter already runs `FreshBenchFunctions.java` |
| angr | W (`CFGFast` call graph) | W (`cfg.jump_tables`) | W (xrefs manager) | W | T | |
| kuna | ? | ? | ? | ? | T | not inspected |
| unlace | ? | ? | ? | ? | T | not inspected; shares `common/kuna_family.py` |
| borer | ? (`functions`, `function` per entry exist) | ? | ? | ? | T | not inspected |
| ghidra-rs | W (flow in `discover_functions()`) | ? | ? | ? | T | library port of the Ghidra decompiler; no listing/reference manager known |
| revng | W (model plus `emit-cfg`) | W (indirect edges in CFG) | ? | W | T | slow (about 12 min per binary in the last sweep) |
| r2sleigh | N (its engine is radare2; see 6.4) | | | | T | counted through radare2 core |
| r2dec | N (same) | | | | T | counted through radare2 core |
| reko | W (`.dis`/`proc` data) | ? | ? | W | T | boundary-only today |
| manifold | ? (`.asm` headers only) | ? | ? | ? | T | boundary-only today; `sweep: false` |
| b2r2 | W (BinExplore/CFG) | W | ? | W | T | boundary-only today |

Where the contract cannot be met a tool is `not_applicable` for that track. Where it is **W**
the adapter work is the tool owner's or ours but must obey `adapters/AGENTS.md` (translation
only, no analysis in the adapter).

### 6.2 Capability declaration (pre-registered)

`ci/tools.json` gains an optional `tracks` list per tool, e.g. `"tracks": ["callgraph", "xrefs"]`,
**committed before the first result of that track exists** and changed only by an owner-approved
PR. Rules:

* declared and no valid output: `fail`;
* not declared: `not_applicable` for that track (never in that track's denominator), and shown as
  "no export" in the capability matrix;
* adding a track to a tool after results exist is allowed only as a new, labelled revision; the
  earlier rows remain published.

This defines applicability independently of the tool's output (AGENTS.md, Types section), the
same principle PR #86 applied to return types.

### 6.3 Presentation

* One table per track: R1, R2, R3, R4 (if published), R5. Within a table tools are ordered by the
  track's headline metric only after the owner approves which metric that is (D8); until then
  alphabetically.
* A capability matrix (tool x track: declared, not declared) with no ordering and no counts of
  tracks won.
* No composite. A weighted sum would let anyone pick the ranking; this is the same reason there
  is no single-number Union ranking beyond what the README already labels.
* Analysis-only tools (section 10) appear in the track tables, separately marked
  "analysis only", and **never** in the decompilation ranking.
* Partial coverage is reported as partial, as everywhere else (`report --corpus`).

### 6.4 Correlated engines

r2dec and r2sleigh sit on radare2's analysis; reporting three entries for one engine would triple
count it. Recommendation: radare2 core is the single entry for that engine on R1-R4; the two
decompiler adapters declare no tracks. The same disclosure applies to a rizin entry (a fork) and
to ghidra / ghidra-rs (shared lineage).

### 6.5 Pre-registration mechanics

1. This RFC is merged first (owner approval).
2. Track definitions land with a golden truth fixture (a few hundred bytes of ELF built from
   `docs/rfc-assets/probe-mini.c` plus its expected truth JSON) and a unit test that fails when
   the extraction rules change.
3. Truth packs are built and their digest recorded before any tool is run on the track.
4. Any change after the first result: new track revision `Rn.v2`, both reported.
5. Fission's adapter for each track is written by the same rules as any other tool and is
   reviewed by someone other than the Fission maintainers, since the author builds Fission.

## 7. Corpus and rebuild needs

### 7.1 What M1 lacks

M1 binaries have no code relocations (section 3.1). Tools see only stripped binaries, which do
not change; **only the truth** needs the relocations.

### 7.2 Option A (recommended): a truth-only rebuild of M1 in the pinned image

Rebuild the 48 builds with one extra link flag and publish only a compact RE truth pack, not the
binaries:

* flag: `-Wl,--emit-relocs` added next to the existing base flags in `build/fbcc.py` for the
  **link** step (the wrapper already passes its base flags to every driver invocation);
  GNU ld, lld and Gold accept it. The M1 build image is pinned by digest; use the same image.
* validity check built in: strip the rebuilt binary exactly as M1 did and require its sha256 to
  equal the M1 stripped binary's. A match proves the tool-visible input is unchanged and the
  truth applies. A mismatch (nondeterminism such as a build id or embedded path) marks that
  binary `not_measured` for R1-R3; it is never silently re-keyed.
* evidence it is plausible: in the probe, adding `--emit-relocs` left the `.text` bytes
  identical on x86-64, i686, AArch64 and ARMv7 (1,250 / 1,394 / 1,260 / 768 bytes). That is a
  toy and a different linker setup from M1's GNU ld, so it must be re-checked on the real
  image; it is not a claim about M1.
* cost: the `qualify-arch` workflow builds one (repo, arch) pair per job with a 330-minute
  timeout (`.github/workflows/qualify-arch.yml`); 20 projects x 4 architectures is 80 such jobs.
  The actual M1 build duration was not measured for this RFC. The output is small: a few hundred
  MB of relocation-bearing binaries are transient inputs to `freshbench re-truth build`, and the
  pinned artifact is the pack (order of tens of MB, to be measured).
* a new Hugging Face dataset revision holding `re-truth/` next to `m1/`; `corpus/m1/README.md`
  records the revision and digest. M1's own files and manifest are untouched.

### 7.3 Option B: a new corpus revision (M1.1) with RE-friendly flags

Rebuild with `-ffunction-sections -Wl,--emit-relocs` and, if wanted, `-fdata-sections`. This
makes relocation truth complete for static calls (probe: 26 of 26 on x86-64, i686, AArch64),
and finishes R1 without the audit. Cost: the code bytes change (probe: `.text` differs on
x86-64, i686 and ARMv7), so every existing M1 result is invalid for the new revision, the tool
runs, truth artifact and leaderboard would all restart, and the README rule "changing anything
(revision, image, selection rule) makes a new milestone" applies. Only worthwhile if bundled
with another corpus change (for example the multi-language RFC's builds).

### 7.4 Option C: new projects only

Start the RE tracks on a **new corpus** (for example M2) and leave M1 alone. No cross-milestone
comparability problem, longest delay.

### 7.5 Recommendation

Option A for M1, with the audit of section 5.2 as the safety net, and Option B reserved for the
next milestone whose build changes anyway. This keeps M1's pinned rows and ranking valid and
adds tracks beside them.

## 8. Harness hash, reuse, and rollout

### 8.1 How the hash works (code references)

`reuse.rs` builds each output's key from `base()` (lines around 143-160):
`tool`, `tool_version`, `adapter_sha256`, `env_sha256`, `harness_sha256()`, `build`, `project`,
`binary`, `stripped_sha256`, limits.

* `harness_sha256()` hashes the four files listed in `HARNESS`: `adapters.rs`, `boundaries.rs`,
  `evidence.rs`, `reuse.rs` (`include_str!`). It is **global**: it is part of every tool's key.
  Editing any of the four changes every tool's key, so every output is re-run: the ~23 h cold
  sweep.
* `adapter_sha256` is `reuse::files_sha256(&adapter_dir)` over the directories passed as
  `--adapter-dir` (`main.rs` around line 1377). The evaluate workflow passes
  `--adapter-dir "adapters/$MATRIX_TOOL" --adapter-dir adapters/common` for **every** tool
  (`.github/workflows/evaluate.yml`, line 258).

### 8.2 Answers to the specific questions

* **Does a NEW tool's adapter under `adapters/<tool>/` change existing tools' keys?** No. Only
  that tool's `adapter_sha256` (and its own `tool`, `tool_version`, `env_sha256`) enter its own
  key. Existing tools' keys are unchanged. Adding `adapters/radare2/` costs no cold sweep.
* **But `adapters/common/` is hashed into every tool's key** (it is in every tool's
  `--adapter-dir` list). Any edit to `adapters/common/` forces every tool to re-run. New shared
  helper code for tracks must **not** go into `adapters/common/`. Put it in a new directory that
  only the new analysis-only tools pass (or inside each tool's own directory), or add it to the
  deferred batch.
* **A change to a new tool's registry entry** (`ci/tools.json`, `ci/pins.env`,
  `ci/setup_tool.sh`, workflow matrix) is not hashed for other tools.
* **A new track implemented in a new module** (for example `tracks.rs`, listed in
  `NON_SCORING` and **not** in `HARNESS`) changes neither `harness_sha256()` nor `SCORER`. It
  may reuse `reuse::key`/`Parts` as long as `reuse.rs` itself is untouched; `track` is already a
  free-form string in `base()`.
* **A track that needs to change `adapters.rs`, `boundaries.rs`, `evidence.rs` or `reuse.rs`**
  (a new run mode in the shared runner, a new field in a record) changes the hash: cold sweep.

### 8.3 Scorer id and M1 rows

`build.rs` hashes only the contents of the `SCORING` files, `rust-joern`, the scoring crates'
manifest lines and the Cargo.lock closure. The `NON_SCORING` list itself is not hashed
(`scoring_files.rs` is `rerun-if-changed` only). So adding `tracks.rs` and per-track modules to
`NON_SCORING` leaves `score::SCORER`, every M1 row and every cached score unchanged. Each track
carries its own `track_scorer_id` (hash of that track's own source and truth-pack digest) in its
output files and in the leaderboard footnote. An existing M1 row is therefore byte-identical
before and after a track is added; only new track files appear.

Caution: `boundaries.rs` is in `SCORING` and `HARNESS`. Reworking it for R1's `functions` list
(for example to share boundary kinds) would move both hashes. Do that only in the batch below.

### 8.4 One batched change window (the cold sweep that happens anyway)

The deferred adapter changes already require a cold sweep: moving `failure_kind` into
`taxonomy.rs` (comment in `scoring_files.rs` says to do it together with a change that
invalidates reuse anyway) and boundary kinds. This RFC proposes to put **only** the following into
that same window, because they must touch the hashed files:

1. a single **analysis export envelope** (superset of today's list mode) so that one tool
   process per binary emits every track it declares, instead of one startup per track. Startup
   dominates the cost of the slow tools (Ghidra about 25 s, angr about 35 s, rev.ng about
   12 min per binary in the last sweep), so per-track runs would multiply the tool-hours;
2. `oom` in `failure_kind` / R5 status, together with the move into `taxonomy.rs`;
3. boundary `kind` and `noreturn` fields in list mode (optional, ignored when absent);
4. the shared reader of the envelope in a new non-hashed module.

Everything else (R1-R5 scorers, truth builder, report tables, capability matrix, dashboard) is
outside the hashed files and ships in later PRs with no cold sweep. After the window, adding a
track or a tool does not invalidate existing tools' outputs.

### 8.5 Order of work

| phase | content | invalidates reuse? |
|---|---|---|
| 0. approve RFC | owner answers Decisions | no |
| 1. window | items 1-4 of 8.4 plus the deferred changes; one cold sweep | **yes, once** |
| 2. truth | `re-truth build`, rebuild M1 (Option A), golden fixture, audit report | no |
| 3. R1, R3 scorers + tables | `tracks.rs`, Fission and radare2 adapters first | no |
| 4. R2 (x86 family) | | no |
| 5. R5 | uses existing `Usage` | no |
| 6. other tools' adapters | per tool, owner PRs | no (each tool's own key only) |
| 7. R4 pilot | | no |

### 8.6 Cost of running the tracks on M1

New tool-hours come only from tools not already run in the boundary list mode and from analysis-only
tools (section 10). With the envelope of item 1, a tool that already runs list mode twice per
binary (as-built and no-unwind) pays marginal export time, not a new startup. A single track
export from a new tool costs its full per-binary time over the rows of M1's 8,594 binaries
(grading side). The sample set (`corpus/m1/sample.jsonl`, 48 binaries) can pilot every track in
minutes for fast tools before any full run, and stays "not a ranking".

## 9. Feasibility probes

All commands and scripts are in `docs/rfc-assets/` (`probe-run.sh` runs everything;
`probe-run.log` is its captured output). Nothing built is executed. Environment: macOS arm64,
Homebrew clang 22.1.8 and lld, `llvm-objdump`/`llvm-strip`/`llvm-objcopy` from the same
Homebrew LLVM, pyelftools, radare2 6.2.6 (already installed), a pre-built `fission_cli 0.5.0
(not a release build)` from a local review build (commit not recorded; Fission was not
rebuilt for this RFC). Footprint of the probe tree: about 1.1 MB.

### 9.1 The probe project

`probe-mini.c`: 18 functions, freestanding (no libc; own `_start`), noinline, containing a
function-pointer table (`ops[4]`), two switches (9 and 7 cases) that become jump tables, direct
calls, tail calls (direct and indirect), a noreturn function, globals and string literals. The
build mirrors `build/fbcc.py` base flags (`-g -fno-builtin`, `-O2`, `-std=gnu17`). Variants per
architecture (x86-64, i686, AArch64, ARMv7 Thumb-2 hard float):

```
clang --target=<t> -O2 -g -fno-builtin -ffreestanding -fno-pic -fno-stack-protector \
      -fno-asynchronous-unwind-tables -std=gnu17 -c mini.c ; ld.lld -static -nostdlib -e _start [--emit-relocs]
variants: plain | reloc (--emit-relocs) | static (helpers made static) | pie (-fPIE -pie)
          | fsec (static + -ffunction-sections) | jts (-mllvm -emit-jump-table-sizes-section)
```

### 9.2 Truth is extractable and exact

Counts from `probe-run.log` (function-level call edges; the objdump column is the audit, not
truth):

| arch | variant | objdump audit | relocation | DWARF call_site | union (truth) |
|---|---|---:|---:|---:|---:|
| x86-64 | reloc | 26 | 26 | 26 | 26 |
| i686 | reloc | 26 | 26 | 26 | 26 |
| AArch64 | reloc | 26 | 26 | 26 | 26 |
| ARMv7 | reloc | 26 | 26 | 11 | 26 |
| x86-64 | pie | 26 | 26 | 26 | 26 |
| i686 | pie | 26 | 26 | 26 | 26 |
| AArch64 | pie | 26 | 26 | 26 | 26 |
| ARMv7 | pie | 26 | 26 | 11 | 26 |
| x86-64 | static | 26 | **23** | 26 | 26 |
| i686 | static | 26 | **23** | 26 | 26 |
| AArch64 | static | 26 | **23** | 26 | 26 |
| ARMv7 | static | 26 | **23** | 11 | **23** (3 edges unrecoverable from metadata) |
| x86-64 / i686 / AArch64 | `-ffunction-sections` | 26 | 26 | 26 | 26 |
| ARMv7 | `-ffunction-sections` | 26 | 26 | 11 | 26 |

Other truth facts from the same runs:

* DWARF call sites on x86-64: 43 direct (13 with `DW_AT_call_tail_call`), 2 indirect;
  AArch64: 43 direct, 3 indirect (13 tail); i686: 41 direct, 2 indirect, 0 tail; ARMv7: 13
  direct, 3 indirect, 16 tail.
* Address-taken set: `add`, `sub`, `mul`, `dvd` on all four architectures (the `ops[]` table).
* Jump tables: x86-64 and i686 (reloc build): `classify` 9 entries / 9 distinct targets,
  `classify2` 7 entries / 7 distinct targets, equal to the source's case counts and to
  `.llvm_jump_table_sizes` (9 and 7). AArch64 and ARMv7: no relocation-derived table. The AArch64
  switch compiled to compare-and-branch; the ARMv7 one to `tbb` with an inline table behind a
  `$d` mapping symbol (observed: `$t` and `$d` symbols alternate in `.text`).
* Code to data xrefs: 10 (function, object) pairs on x86-64, AArch64 and ARMv7 and i686 (reloc);
  8 (i686 PIE) and 9 (ARMv7 PIE) in the PIE builds, an extractor limitation (GOTOFF/GOT
  relocations) not yet handled, recorded here as a known gap.
* `--emit-relocs` effect on bytes: `.text` of `plain` and `reloc` compare **identical** on all
  four architectures (1,250 / 1,394 / 1,260 / 768 bytes). `-ffunction-sections` with the static
  source: `.text` differs on x86-64, i686 and ARMv7, identical on AArch64.

Honest limits of the probe: a freestanding toy linked by lld, not M1's GNU ld and glibc; no
PLT, no veneers, no LTO; one source file; one optimization level (O2); a single compiler
(clang). It shows the extraction rules are implementable and where they break; it does not
estimate M1's truth completeness.

### 9.3 One tool scored against it (mechanics only)

Both tools got the **stripped** binary. Fission: `fission_cli callgraph|xrefs <bin> --json`.
radare2: `r2 -q -e scr.color=0 -c 'aaa;agCj'` plus `aflj` for names, `aaa;axfj@@F` for refs,
`aaa;fj` for switch flags. Edges scored at function level by address (caller by containment
in a true function, callee by exact entry).

| arch | tool | R1 edges matched / truth / tool | R1 recall | R1 precision | R3 pairs matched / truth | R3 recall |
|---|---|---|---:|---:|---|---:|
| x86-64 | fission | 12 / 26 / 14 | 0.462 | 0.857 | 8 / 10 | 0.800 |
| x86-64 | radare2 | 14 / 26 / 17 | 0.538 | 0.824 | 2 / 10 | 0.200 |
| i686 | fission | 26 / 26 / 26 | 1.000 | 1.000 | 8 / 10 | 0.800 |
| i686 | radare2 | 23 / 26 / 26 | 0.885 | 0.885 | 1 / 10 | 0.100 |
| AArch64 | fission | 14 / 26 / 16 | 0.538 | 0.875 | 4 / 10 | 0.400 |
| AArch64 | radare2 | 15 / 26 / 18 | 0.577 | 0.833 | 0 / 10 | 0.000 |
| ARMv7 | fission | 11 / 26 / 13 | 0.423 | 0.846 | 0 / 10 | 0.000 |
| ARMv7 | radare2 | 12 / 26 / 15 | 0.462 | 0.800 | 0 / 10 | 0.000 |

R2 on the toy: radare2 found 9 and 7 cases at the two true switch jumps on x86-64 and i686 and
one extra 4-case table at an indirect call on x86-64 (2 of 3 reported tables true).

**Do not read these as a comparison of the two tools.** The binaries have 18 functions, no
symbols (stripped, statically linked, no PLT), and several functions are reachable only through
a function-pointer table, so function discovery, not edge analysis, dominates. The point is that
the contract, the truth, and the scoring compose and produce checkable numbers (and that the
conditional-recall metric of 5.3 is needed). The Fission binary is an unreleased local build.

### 9.4 What the probes could not show

* Rizin, ddisasm, BAP and the others (section 10) were not installed or run.
* Real M1 binaries were not rebuilt; completeness of relocation plus DWARF truth on M1 is
  unmeasured. The pilot in rollout phase 2 should publish that completeness figure first.
* GCC-built truth: the probes used clang only. GCC's jump-table and call relocations on x86
  should match (same ABI relocation types) but this was not verified here.

## 10. Tool roster: analysis-only tools

Rule: public rankings contain only tools registered in `ci/tools.json` that are maintained at
publication time (a commit in the last 365 days), non-LLM. Analysis-only tools follow the
precedent of reko, manifold and b2r2 (`"decompile": false`): they run the boundary and track
modes only, and appear in track tables only.

| tool | license | CI-legal and pinnable | tracks it can export | install cost | probe |
|---|---|---|---|---|---|
| radare2 core (6.2.6 installed locally) | LGPL-3.0-only (Homebrew metadata) | Yes. Already pinned for r2dec as a release .deb (`RADARE2_TAG`, `RADARE2_DEB_SHA256`); reuse that pin | R1 (`agCj`, `axfj`), R2 (`case.*` flags, `afbj` blocks), R3 (`axfj`), R4 (`pd*j`), function list (`aflj`, includes a `noreturn` field), R5 | none beyond the existing pin | **run**, section 9.3: `aaa` took about 0.1 s on the toy |
| rizin | LGPL-3.0-only (Homebrew metadata; 0.9.1; 12 dependencies) | Yes if a release package or source build is pinned | same families as radare2, command spelling differs (a fork) | not measured; Homebrew lists 12 dependencies, not installed here | **not run** |
| B2R2 | MIT (from memory; verify) | Already pinned (`b2r2/packages.lock.json`, .NET 10) | R1 and R2 from its CFG recovery, R4, R5; boundary today | already in CI | not run |
| ddisasm (GrammaTech) | AGPL-3.0 (from memory; verify) | Linux only; needs a pinned package or a container; AGPL affects redistribution of modified versions, not use as a measured subject, but needs owner review | R1/R3 strongest (symbolization is cross-reference recovery), R2 (indirect-jump tables in GTIRB), R4; x86-64, i686, AArch64, ARM | likely hundreds of MB (Souffle, GTIRB, capstone): not measured | not run |
| BAP | MIT (from memory; verify) | OCaml/opam toolchain; heavy | R1 (callgraph), R2 partial, R4; x86/ARM | multiple GB for an opam build (not measured); maintenance status must be checked against the 365-day rule | not run |
| Dyninst (ParseAPI) | LGPL-2.1 (from memory; verify) | Needs a pinned build or spack | R1, R2 (native jump-table analysis), R4; x86-64, AArch64 | heavy build; not measured | not run |
| Miasm | GPL-2.0 (from memory; verify) | Python | no automatic function discovery: an adapter would have to implement the recovery loop, which `adapters/AGENTS.md` forbids | small | **not recommended** |
| GNU objdump / llvm-objdump | GPL-3.0 / Apache-2.0 with LLVM exception | Yes; LLVM is already in the pinned build image | R4 only, as a linear-sweep **floor**, no function discovery on stripped input | none | partially (llvm-objdump is the audit tool) |
| Nucleus-style function detectors | research code; license not checked | usually unmaintained: fails the 365-day rule | function boundaries only | n/a | **not recommended** |
| Ghidra headless / angr CFGFast | Apache-2.0 / BSD-2-Clause (from memory) | already pinned | see 6.1; no new install | none | not run |

Notes:

* Using llvm-objdump as the R4 floor is circular: the same decoder also runs the truth audit
  (5.2), so it would agree with the audit by construction. If a floor is wanted use GNU
  objdump (a different decoder), or omit it.
* "Run" in the last column means executed in this RFC; all other rows are paper evaluation.
  Licenses marked "from memory" were not checked against the upstream text for this RFC and must
  be verified before a tool is registered.

### 10.1 Commercial tools

| tool | what is known | status |
|---|---|---|
| IDA Pro (Hex-Rays) | The public EULA (read at `hex-rays.com/eula` on 2026-12-03 through a web fetch; re-verify against the live text) lists "benchmarking, collecting and publishing data or analysis relating to the performance of the Software" among restricted uses (section 2.1(5)), and requires an IDA Pro Headless licence where the software is integrated into a pipeline or workflow (section 1.5(3)). | Not registrable without written permission from the vendor and a CI headless licence with a key stored as a CI secret. Recommend: no. |
| Binary Ninja | `binary.ninja/license/` and `binary.ninja/eula/` both returned HTTP 404 when fetched; the actual terms on publishing benchmark results and on headless CI use were not read. | **Unknown.** Do not assume either way; ask the vendor. |

Both also conflict, as a class, with FreshBench's reproducibility rule (anyone should be able
to rerun the pinned tools): a licence-gated tool cannot be rerun by a third party. If vendors
grant permission, they should be listed as "vendor-supplied, not independently reproducible"
and kept out of any ranking.

### 10.2 Effect on the hash of adding these tools

As in 8.2: a new `adapters/<tool>/` leaves existing tools' keys unchanged, so radare2, rizin,
ddisasm and the rest can be added **without** a cold sweep as long as (a) they do not touch
`adapters/common/`, (b) they need no change to the four `HARNESS` files, and (c) the new run
modes already exist (which is why the envelope of 8.4 item 1 is in the window).

## 11. Interaction with the multi-language RFC

(Based on the title and scope of `docs/rfc-multilang-corpus.md`, which another author is writing
concurrently; this section does not depend on its content and should be reconciled when both
land.)

* The truth sources used here (ELF relocations, symtab, DWARF) are language-independent, so R1-R3
  extend to C++ (mangled names, vtables: virtual calls are indirect sites; COMDAT folding makes
  aliases) and, with care, Rust. They are the "binary-grounded signals only" that the README's M3
  row (Rust, Go: no C source CFG) says are all that will exist there. Go has its own `pclntab`
  and runtime; its truth rules need their own section.
* If the multi-language RFC changes the build image or flags, it is the natural place to adopt
  Option B of section 7.3.
* The truth pack has a `lang` field; tracks never mix languages in one aggregate.
* Tracks must work for C first, and nothing here depends on the other RFC being accepted.

## 12. Risks

* **Fitting to Fission.** Mitigated by section 6.5 and the rule that the Fission adapter is
  reviewed by someone else. Fission already exports call graph and xrefs, so it is the
  tool most ready for R1/R3: the capability matrix must make that visible instead of hiding it.
* **Truth incompleteness** presented as tool failure: the audit (5.2) and the `truth_incomplete`
  status exist for this; the first publication must include the measured completeness.
* **Resolution rate rewarding guessing**: never ranked alone (5.3).
* **A track whose metric prefers over-reporting**: every track pairs recall with a precision or
  a violation count.
* **Cost**: the envelope design avoids a startup per track; analysis-only tools are the main
  new cost.
* **Maintenance**: adapters for 13+ tools across 5 tracks is the dominant long-term load; the
  capability declaration lets tools join track by track.

## 13. Decisions requested

Accepted 2026-12-03 (owner): all recommendations.

Each item: options, recommendation. Numbered for reference in review.

**D1. Which tracks first.**
(a) R1, R2 (x86 family), R3, R5 now; R4 later. (b) R1 and R5 only. (c) All five at once.
*Recommend (a).* R1-R3 have clean, probed truth; R5 needs no truth; R4's truth is the weakest.

**D2. Truth rebuild: M1 with `--emit-relocs`, M1.1 with `-ffunction-sections`, or a new corpus.**
(a) Truth-only rebuild of M1 in the pinned image (Option A, 7.2). (b) M1.1 with
`-ffunction-sections -Wl,--emit-relocs` (7.3). (c) Start on a new corpus, leave M1 alone (7.4).
*Recommend (a)*, with identity verified by stripped-binary sha256, and (b) kept for the next
milestone that changes builds anyway. Needs the owner's go-ahead for roughly 80 CI jobs.

**D3. Include the audit disassembler in truth building?**
(a) Allow `llvm-objdump` only to flag `truth_incomplete` callers (5.2). (b) Forbid it; accept
recall-only scoring and no precision at O0. (c) Use `-ffunction-sections` (needs D2(b)).
*Recommend (a).* It cannot add an expected answer, and the toy probe shows 3 of 26 edges would
otherwise be unverifiable on ARMv7 even with DWARF. Alternatively (c) if D2(b) is chosen.

**D4. R4 publish or pilot.**
(a) Pilot and publish only if ARM over-disassembly separates tools. (b) Publish from the start.
(c) Drop. *Recommend (a).*

**D5. Batch window for the cold sweep.**
(a) Add the analysis envelope, `oom`, boundary kinds and the shared reader to the already
deferred cold sweep (8.4). (b) Do tracks in separate per-track runs and avoid the cold sweep
(more tool-hours, repeated startups). (c) Postpone tracks until the deferred changes happen.
*Recommend (a).*

**D6. Capability declaration.**
(a) `ci/tools.json` `tracks` list, pre-registered, owner-approved to change (6.2). (b) Infer
from whether output appears. *Recommend (a); (b) is how a tool that "does not export" becomes
"failed".*

**D7. Dashboard shape.**
(a) One table per track plus a non-ordered capability matrix, no composite. (b) Tabs per track
on the existing leaderboard. (c) A separate site section like `/sample/`. *Recommend (a) with (b)
as layout*: tracks are siblings of the decompilation tables, never merged into them.

**D8. Headline metric per track and ordering.**
Propose R1 edge F1 with precision shown, R2 exact-table rate with spurious tables shown, R3 pair
F1, R5 failure rate then CPU time. Options: (a) accept these before any result; (b) alphabetical
until results exist then decide (rejected: decide after seeing numbers is the fitting risk).
*Recommend (a), fixed now.*

**D9. Tools that cannot export a track.**
(a) `not_applicable`, excluded from that track's denominator, shown in the matrix. (b) scored
0 (rejected: the PR #86 failure). (c) hidden. *Recommend (a).* Tools whose capability is **W**
become participants by adapter PR, not by scorer change.

**D10. Roster: which tools first.**
(a) radare2 core first (same pin as r2dec, no new install, probed), then B2R2 and ddisasm, then
rizin and Dyninst; do not add Miasm or Nucleus; IDA and Binary Ninja out. (b) all candidates
at once. (c) none until the decompiler tracks finish. *Recommend (a).* ddisasm needs the AGPL
and install review first.

**D11. Analysis-only tools in the same tables or separate.**
(a) Same track tables, rows marked "analysis only", never in the decompilation ranking. (b)
Separate tables per track for analysis-only tools. (c) Separate site section.
*Recommend (a).* The tracks compare what a tool recovers, not whether it decompiles; a
separate table would hide that a decompiler is outperformed by an analysis tool on R1.

**D12. radare2 engine counted once.**
(a) radare2 core is the only entry; r2dec and r2sleigh declare no tracks (6.4). (b) all three.
*Recommend (a).*

**D13. Commercial tools.**
(a) Exclude; reconsider only with written vendor permission and a reproducibility caveat.
(b) Request permission now. *Recommend (a).* Binary Ninja's terms are unknown and should be
asked, not assumed.

**D14. Scorer id and module scope.**
(a) New modules in `NON_SCORING` with a `track_scorer_id`, leaving `SCORER` and M1 rows
byte-identical (8.3). (b) Put them in `SCORING` (every row id changes). *Recommend (a).*

**D15. Fission adapter review.**
Require that the Fission track adapters are authored or reviewed by a person other than the
Fission maintainer(s) (6.5). *Recommend yes.*
Accepted recommendation: the Fission track adapters are authored or reviewed by someone other than
the maintainer. (No mechanism has been chosen by the owner.)

## Appendix A: files

| file | purpose |
|---|---|
| `docs/rfc-assets/probe-mini.c` | the probe project (freestanding C) |
| `docs/rfc-assets/probe-run.sh` | builds all variants, extracts truth, scores tools, prints the tables |
| `docs/rfc-assets/probe_truth.py` | metadata-only truth extractor (symtab, relocations, DWARF) |
| `docs/rfc-assets/probe_audit_objdump.py` | audit only: direct-call edges decoded by `llvm-objdump` |
| `docs/rfc-assets/probe_score.py` | R1 scoring of Fission and radare2 output |
| `docs/rfc-assets/probe_xref_score.py` | R3 scoring of Fission and radare2 output |
| `docs/rfc-assets/probe-run.log` | captured output of the run used in section 9 |

Reproduce (needs Homebrew LLVM and lld, `pip install pyelftools`, optional radare2 and a
`fission_cli`):

```
W=/tmp/re-probe FISSION=/path/to/fission_cli sh docs/rfc-assets/probe-run.sh
```

The probe scripts are RFC evidence, not production code: they are not wired into any crate,
test or workflow, and they are the reference for a later Rust implementation, not a substitute
for one.

## Appendix B: commands used for facts quoted in section 3.1

```
# types and sections of the local M1 binaries (read only)
python3 - <<'EOF'   # iterate corpus-data/m1/binaries/*/**, pyelftools: e_type, .rela.text/.rel.text, .eh_frame, .debug_info
EOF
llvm-dwarfdump --debug-info <binary> | grep -c 'DW_TAG_call_site\b'      # also DW_TAG_GNU_call_site, DW_AT_call_tail_call, DW_AT_noreturn
```
