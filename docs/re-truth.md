# RE-track truth packs (`freshbench re-truth`)

Phase 2 of [`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) (8.5): the ground truth of the call
graph (R1), jump tables (R2) and cross-references (R3), built from compiler and linker metadata of
M1 rebuilt with every binary linked twice: as M1 linked it, and again with `-Wl,--emit-relocs`
(Option A, 7.2, D2(a), with the owner's identity rule (b) of 2026-12-04 below). No tool is scored
here; the scorers are phase 3. Like [`truth-artifact.md`](truth-artifact.md), the packs are built by
a manual workflow, uploaded as workflow artifacts, and published to the dataset only as an owner
step.

## Commands

```bash
# one (project, architecture): the 12 builds' packs, from the rebuild and the M1 files
freshbench re-truth build --manifest corpus/m1/manifest.jsonl.gz --project <owner__repo> \
  --arch <x86_64|i686|aarch64|armv7> --builds <dir>/builds --m1 data/m1 --out <dir>/packs \
  [--strip-tool /opt/llvm/bin/llvm-strip] [--objdump /opt/llvm/bin/llvm-objdump]
# what the manifest implies: jobs, packs, binaries (M1: 80, 960, 8,594)
freshbench re-truth plan --manifest corpus/m1/manifest.jsonl.gz
# completeness of packs, per build; with --manifest a pack nobody wrote counts as missing
freshbench re-truth report <dir>... [--manifest corpus/m1/manifest.jsonl.gz [--matrix <json>]] [--markdown]
# a relocation copy against its plain link (the load-image rule); exit 1 when they differ
freshbench re-truth compare <plain link> <relocation copy>
# one ELF's truth, for a fixture or a check by hand
freshbench re-truth binary <elf> [--objdump-text <llvm-objdump -d --no-show-raw-insn output>]
# the ids of this build: track_truth_id, C and C++ scorer ids, harness_sha256
freshbench re-truth ids
```

The rebuild is [`.github/workflows/re-truth.yml`](../.github/workflows/re-truth.yml)
(`workflow_dispatch` only, `permissions: contents: read`, at most 40 jobs at once, hosted
runners, no package installed). It needs an owner's go-ahead per D2; dispatch it with

```bash
gh workflow run re-truth.yml --repo fission-systems/freshbench --ref main \
  -f revision=15b6f2c52c379cf9361f22edaa75886602e5e1ff
```

(the revision must be the one `corpus/m1/corpus.json` pins: `python3 ci/corpora.py field m1
revision`; `projects` and `arches` narrow it; by default it is 20 projects x 4 architectures = 80
rebuild jobs, plus a plan, a build of `freshbench` and a report job).

Each job fetches its M1 `binaries/` and `stripped/` files from the dataset at the pinned revision
(only `<top>/<build>/<project>/<binary>` paths of its own project: no `..`, no absolute path) and
checks every one against the manifest ([`ci/re_truth_fetch.py`](../ci/re_truth_fetch.py),
standard library only), then runs [`ci/re_truth_rebuild.sh`](../ci/re_truth_rebuild.sh): the clone,
image and `build_project` calls of `ci/qualify_arch.sh`, so the compile commands and the plain
links are M1's. [`ci/re_truth_fbcc.py`](../ci/re_truth_fbcc.py) is mounted over the image's compiler
wrapper, runs the image's own wrapper unchanged under the name it was called by (`fbcc-*`,
`fbcxx-*` and the `<triplet>-gcc/-cc/-clang/-g++/-c++/-clang++` names `build_project` creates),
and after a link runs the same command once more with `-Wl,--emit-relocs`, its output redirected to
`<config>/relocs/<absolute output path, / as __>` and without `FB_LOG`/`FB_IDIR`. Nothing is written
beside the build's own files. `freshbench re-truth build` runs inside the image (its `llvm-strip`
and `llvm-objdump` are the pinned 23.1.6). The report job writes `re-truth-report` (`report.json`,
`report.md`, `ids.json`) and counts a job that failed or left no pack in the denominator.

**Confinement.** The project's build system is untrusted code. As `ci/qualify_arch.sh` does since
#127, each build container gets `--network none --cap-drop ALL --security-opt no-new-privileges
--pids-limit 4096 --memory 12g` and mounts only its own `builds/<cfg>/` (the wrapper mounts are
read-only); the script writes logs to `logs/`, provenance and the summary to `meta/`, which no
container mounts, copies the packs out with `find -type f` into `upload/` (the one directory
uploaded), and the workflow's `chown` is `-hR`. The containers still run as root: M1 was built as
root, and a build that embeds the user or `$HOME` would not reproduce under another user; this was
not measured, and the stripped-sha256 gate would refuse such a binary, not accept it
(`ci/test_re_truth.py` pins all of this).

## Identity: rule (b), refused, never substituted

Owner decision 2026-12-04, replacing 7.2's premise that the `--emit-relocs` link strips to M1's
bytes (it does not: see "Why two links"). For every binary the M1 manifest lists under the project,
architecture and build:

1. **The plain link is M1.** It is stripped as `freshbench prepare` stripped M1 (`--strip-all -R
   .comment -R .note.gnu.build-id`, in place on a copy) and its sha256 must be the manifest's
   `stripped/` sha256, the file every tool saw: else `stripped_sha256_mismatch` (with the sections
   that differ from M1's stripped file).
2. **The relocation copy is the plain link's load image** (`retruth_image::load_image_differences`,
   one function, so the reference can become M1's own file, the owner's option (c), without a
   rule changing):
   * the ELF header equal except `e_shoff`, `e_shnum` and `e_shstrndx`;
   * the program header table byte for byte;
   * every byte of every PT_LOAD, PT_DYNAMIC, PT_NOTE, PT_TLS and PT_GNU_RELRO range, gaps
     included, after two normalizations: the descriptor of `.note.gnu.build-id` is zeroed (the note
     header is compared, and only a GNU build-id note, name `GNU\0`, type NT_GNU_BUILD_ID, whose
     descriptor lies inside its own section, is normalized at all, so a crafted size cannot blank
     code), and `.dynsym` is compared entry by entry with `st_shndx` in
     [1, SHN_LORESERVE) mapped to the name of its section on each side, special indices (UNDEF,
     ABS, COMMON, XINDEX) as they are;
   * every non-empty SHF_ALLOC section on both sides by name, with equal type, flags, address,
     size, alignment and entry size, `sh_link` and a section-index `sh_info` by the name of the
     section they name; two sections of one name are paired in index order; an empty allocated
     section may exist on one side only (crtbegin's `.tm_clone_table`, which `--emit-relocs`
     keeps);
   * the copy's `.symtab` against M1's unstripped `.symtab` by name, value, size, type, bind and
     definedness: every M1 symbol in the copy as often, and the copy adding only what names nothing
     a tool is scored on: section symbols; local NOTYPE/OBJECT symbols of size 0 in a section that
     is empty or that M1's file does not have (crtbegin's `__TMC_LIST__` in the kept empty
     `.tm_clone_table`); local NOTYPE/OBJECT `.L...` labels (clang's `.L.str`); undefined WEAK
     symbols (crtbegin's `_ITM_registerTMCloneTable`). A function, a global or an undefined
     non-weak symbol only in the copy is refused.

   Any difference: `relocs_copy_differs`, naming the header field, program header, segment offset,
   section, `.dynsym` entry or symbol. A missing copy: `relocs_copy_missing`.
3. The copy's identity DWARF (`IDENTITY_DWARF`: `.debug_info`, `.debug_abbrev`, `.debug_addr`,
   `.debug_rnglists`, `.debug_ranges`, `.debug_line`, `.debug_loclists`, `.debug_loc`) must be
   M1's unstripped file's: else `dwarf_mismatch`. `.debug_str` may differ (clang's
   `-grecord-command-line` records the link flag of a compile-and-link command; no DIE moves).
4. The truth is read from the relocation copy only. **Its relocations are compared with nothing**:
   the plain link and M1's file have none. Rule (b) proves the copy's load image, symbol table and
   identity DWARF are M1's, so the truth is about the binary every tool saw; it does not prove the
   relocations are the ones the toolchain would write. A build system that edits a relocation
   section after the link (the project's own code runs in the build) can falsify the truth without
   any check noticing. The images are pinned and the build is offline and confined, which bounds
   who could, but this is a trust in the corpus projects' build systems, not a verified property. A rebuild that is missing is `not_rebuilt`; a
   copy with no code relocations is `no_relocations`; any other failure of one binary (a strip,
   the disassembler, a missing M1 file) is `unreadable` for that binary and the pack is written.

`--m1` is required. A refused binary has no truth: R1-R3 are `not_measured` for it, for every tool.
The pack records `plain_sha256`, `plain_stripped_sha256`, `relocs_sha256` and `compared` (what
was compared) per binary, and the rule's tag in `inputs.identity_rule`.

### Why two links

`--emit-relocs` makes GNU ld 2.44 insert a `.rela.<section>` header after each relocated section,
so every later section's index moves. Stripping rewrites the section headers but not `.dynsym`,
whose defined symbols keep the old index (`st_shndx`): the AArch64 PIE fixture's copy strips to one
byte more than its plain link (a section symbol GNU ld writes to `.dynsym`), and a host test with
GCC's `crtbegin.o` also kept an empty `.tm_clone_table` and moved a shared object's exported data
symbols. Code, data and addresses were identical in every case. The copy is therefore compared
with the plain link under the rules above, and the plain link alone is compared with M1.

### Measured on a real rebuild (2026-12-04)

`i-rinat/apulse` on x86_64, builds `gcc-O0` and `clang-O2`, rebuilt locally in the pinned image
(`linux/amd64` under emulation) with `ci/re_truth_rebuild.sh`'s `build()` (confined, as root) and
the two-link wrapper: all 6 binaries' plain links strip to M1's stripped sha256 with the image's
`llvm-strip` (their unstripped files equal M1's too), and all 6 relocation copies pass the
load-image rule. The first run refused all 6 for one `.symtab` extra, crtbegin's local
`__TMC_LIST__`, which the rule now allows (size 0, local); with it all 6 are `measured`
(`gcc-O0`: 484 functions, 536 edges, 189 audited callers of which 22 `truth_incomplete`, 26 xrefs
and 314 `pc_bias`-ambiguous; `clang-O2`: 470 functions, 546 edges (62 tail), 4 x86 jump tables,
235 xrefs, 21 ambiguous). One project and two builds on one architecture: it shows the mechanics
hold on M1's toolchain, not a completeness figure for M1.

## Format `freshbench-re-truth/1`

`<out>/<build>/<project>.json.gz`: gzip without a timestamp or file name, JSON with every object's
keys sorted and every list sorted, no timestamps. Top level: `format`, `track_truth_id`, `scorer_c`
(`score::SCORER` of the build that wrote it), `lang` (`c`), `build`, `project`, `arch`, `inputs`
(`manifest_sha256` of the uncompressed manifest, the version lines of `strip_tool` and
`audit_tool`, `identity_rule`) and `binaries`. Per binary: `binary`, `status` (`measured` /
`refused`), `refused` (`reason`, `detail`), `binary_sha256` (M1 **stripped**), `unstripped_sha256`
(M1 unstripped: the `FunctionIdentity` binary), the hashes and `compared` above, and `truth`:

| field | |
|---|---|
| `functions` | every function of `boundaries::truth` (symbols and DWARF; a split function's cold part is a part, not a function): `entry` (Thumb bit cleared), `parts`, `names`, `project`, `identity` (`FunctionIdentity::key`, when one DIE has the entry), `dies`, `indirect_call_sites` (absent when the unit has no call-site DIEs: O0, not zero), `truth_incomplete` (`callgraph`, `xrefs`) |
| `callgraph.edges` | function-level edges `{from, to \| import, kind, also_call, evidence}` |
| `callgraph.address_taken` | functions whose address is stored in data or computed by code (a non-call relocation) |
| `callgraph.unresolved` | relocations and call sites naming a callee the rules could not place, by reason; none is an edge |
| `callgraph.incomplete` | callers the metadata itself cannot give every edge of (`ifunc`, `got_reference_to_import`, `opcode_unknown`); they are `truth_incomplete` for `callgraph`, as the audit's are |
| `jumptables` | x86 family: `measured`, tables `{table, functions, entries, targets, evidence}`; AArch64 and ARMv7: `not_measured` (RFC 5.4) |
| `xrefs.refs` | `{from, to, kind, name, evidence}` per (function, target): `object`, `label` (a local data symbol without size: string literals, constants), `address`, `function`, `jump_table` |
| `xrefs.ambiguous` | references the metadata cannot place exactly (`pc_bias`, `pc_bias_unknown`, `section_anchor`, `movw_movt_unpaired`, `opcode_unknown`); not in `refs`, and the function is `truth_incomplete` for `xrefs` |
| `audit` | `status` (`done` / `not_run`), `callers`, `truth_incomplete` (`function`, `missing` callees, `unmapped` sites), `jt_sizes_mismatches` |

Evidence labels: `reloc` (a static relocation), `dwarf_call_site`, `plt_jump_slot` (the import is a
`.rela.plt`/`.rel.plt` JUMP_SLOT, the name a tool sees), `llvm_jt_sizes` (clang's
`.llvm_jump_table_sizes` agrees: a cross-check, never a second truth). **The cross-check is
inactive on M1**: the section is written only with `-mllvm -emit-jump-table-sizes-section`, which
M1's builds never pass (and the rebuild may not add: it would change the compile command). It is
exercised by the fixture only.

`track_truth_id` (RFC 8.3) is `re-truth-1+<16 hex>` of every source a pack's contents depend on
(`retruth.rs`, `retruth_image.rs`, `boundaries.rs`, `dwarf.rs`, `identity.rs`, `manifest.rs`) and
the Cargo.lock entries of `object` and `gimli`.

## Rules

* **R1.** An edge is a relocation of a call type in the caller's code (x86-64 `PLT32`, i386
  `PC32`/`PLT32`, AArch64 `CALL26`/`JUMP26`, ARM `THM_CALL`/`THM_JUMP24`/`THM_JUMP19`/`CALL`/
  `JUMP24`) against a function symbol, an undefined symbol (an import, by name, version
  stripped), or a section symbol whose target is a function entry (i386 and ARM `SHT_REL`: the
  place's value, an ARM branch's offset decoded from its instruction field, which is that
  relocation's addend). **On x86-64 a `PC32` is an edge too when the instruction is a call or a
  jump**: GNU as writes `R_X86_64_PC32` against a section symbol for a call to a local function in
  another section (`main` in `.text.startup` calling a `static` function in `.text`), so RFC
  5.3's "a PC32 to a function is an address" is false for local callees. The two bytes before
  the relocated field say what the instruction is (`e8` call, `e9`/`0f 8x` jump, `ff /2`/`ff /4`
  an indirect call/jump through memory, a ModRM with a 32-bit displacement a memory operand); an
  x86 edge's kind comes from them; a `PC32` behind `ff 15`/`ff 25` (`call *fp(%rip)`) reads the
  pointer `fp`: a reference to `fp`, no edge (the callee is unknown); anything else is
  `opcode_unknown`: ambiguous, and the caller is `truth_incomplete`. A jump into the caller's own body (its cold part) is a branch, not an
  edge. A call through the GOT (`-fno-plt`) is an edge to the import on x86 (`ff /2`, `ff /4`); on
  AArch64/ARM a GOT load of an import may be a call and flags the caller. A call to an IFUNC
  symbol reaches its resolver, not the function run: no edge, the caller is flagged (`ifunc`).
  An edge is also a `DW_TAG_call_site` (or `DW_TAG_GNU_call_site`) whose callee DIE has code, or is
  a declaration whose name is one global function or an import (a callee that is only an abstract
  origin, such as a GCC clone's, is left to the relocation); `DW_AT_call_tail_call` counts by its
  value (a flag of 0 is not a tail call). The caller is the function holding the call site's
  address (`DW_AT_call_pc`, else the return address minus one). **Kind:** `tail` when any
  evidence shows a jump to the callee in place of a call, else `call` when any shows a call, else
  `unknown`; a caller that does both keeps `tail` and `also_call: true`.
* **R2 (x86).** A table starts at a read-only address the code refers to; its entries are the
  relocations from there on in read-only data (`S + A` absolute, `S + A - P + T` relative to
  the table, i386 `GOTOFF` + GOT), stopping at a gap, at an entry outside the referring function
  or at another reference's start; at least two entries.
* **R3.** A code relocation that is not a call: a named symbol is the target as it is (an object,
  a label, a function); a section symbol plus addend reaches the object holding the address. On
  x86-64 a RIP-relative reference is `S + A + 4 + k`, with `k` (0, 1, 2 or 4) the size of an
  immediate operand after the displacement: the reference is placed only when **every**
  candidate is inside the same object; a candidate in no object (padding, one past the end), a
  label (no extent) or a second object leaves it `ambiguous` (`pc_bias`). An ARM PC-relative
  literal through a section symbol has an unknown bias (`pc_bias_unknown`). **Section anchors:**
  GCC (not clang) addresses a block of statics on AArch64 and ARM through an anchor
  (`.LANCHOR0`, or the section symbol) and reaches the object by a displacement in a later
  instruction, so a reference through a section symbol or an anchor label from a unit whose
  `DW_AT_producer` does not say `clang version` (or from a function without DWARF) is
  `section_anchor`. ARM
  MOVW/MOVT through a section symbol are paired by the register they write. Labels are local
  symbols only: a global symbol without a size (`__bss_start`, `_edata`) names nothing. Unwind and
  exception sections (`.eh_frame`, `.ARM.exidx`, ...) and data-to-data relocations are not
  references.
* **Audit (5.2, D3(a)).** `llvm-objdump -d --no-show-raw-insn` of the relocation copy: per
  function, the direct calls and the jumps to another function's entry. A caller with a decoded
  callee the metadata does not have, or a decoded call to no entry or PLT stub, is
  `truth_incomplete` for `callgraph` (out of precision, still in recall). The audit never adds an
  edge; a test checks exactly that (`tests/re_truth.rs`, `the_audit_never_adds_an_edge`). A call
  into a PLT stub objdump does not name (ARM's Thumb stubs) cannot show the metadata short, since a
  call to an import always has a relocation, and is not counted.
* **Identity of the builder.** `retruth.rs` and `retruth_image.rs` are in `NON_SCORING` and not in
  `reuse::HARNESS`: `score::SCORER`, the C++ id and `harness_sha256` do not move (D14).

## Golden fixture

`crates/freshbench/tests/fixtures/re_truth/` (`build.sh`): per architecture a dynamically linked
executable linked twice with GNU ld 2.44 (`<arch>.plain.elf`, `<arch>.elf` with `--emit-relocs`):

* clang 22, x86-64 PIE, i686, AArch64 PIE, ARMv7 Thumb-2, from `o2.c` (-O2: tail calls, an x86
  jump table, a function-pointer table, a static callee restored by DWARF, PLT imports) and `o0.c`
  (-O0: a static call in the same section with no relocation and no call-site DIE, which only the
  audit sees);
* GCC 14 and GNU as 2.44 (`gcc-<arch>`: x86-64, AArch64, ARMv7), from `gcc.c`: `main` in
  `.text.startup` calling a static function through a `PC32` against `.text`, section anchors on
  AArch64 (`.bss+0`) and ARM (`.LANCHOR0` MOVW/MOVT), and statics laid out by GCC.

`<name>.truth.json` is the expected truth; `tests/re_truth.rs` fails when an extraction rule
changes, and its corpus tests strip with a real `llvm-strip`. A GCC cold part (`.cold`) could not
be produced with the cross toolchain at hand (no hot/cold partition without profile data); the
jump-into-own-cold-part rule is tested on hand-made metadata (`retruth.rs`).

## Known limits

* x86-64 references through a section symbol to small adjacent objects, or to the last object
  before a gap, are `ambiguous` (`pc_bias`): in the clang fixture `s_hits` next to `g_total` and
  `s_count` at the end of `.bss`; GCC statics in the GCC fixture. So is a `lea` of a local
  function through a section symbol. The completeness report counts them per reason.
* AArch64/ARM references from GCC units through section symbols are `section_anchor` whether or
  not an anchor was used (a string literal through `.rodata+off` too): the metadata cannot tell.
* Thumb at -O2: DWARF has few call sites (4 in the clang fixture) and none for a static call in
  the same section; the audit marks such callers.
