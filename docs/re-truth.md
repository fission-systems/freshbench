# RE-track truth packs (`freshbench re-truth`)

Phase 2 of [`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) (8.5): the ground truth of the call
graph (R1), jump tables (R2) and cross-references (R3), built from compiler and linker metadata of
M1 rebuilt with `-Wl,--emit-relocs` (Option A, 7.2, D2(a)). No tool is scored here; the scorers are
phase 3. Like [`truth-artifact.md`](truth-artifact.md), the packs are built by a manual workflow,
uploaded as workflow artifacts, and published to the dataset only as an owner step.

## Commands

```bash
# one (project, architecture): the 12 builds' packs, from a qualify-arch style rebuild
freshbench re-truth build --manifest corpus/m1/manifest.jsonl.gz --project <owner__repo> \
  --arch <x86_64|i686|aarch64|armv7> --builds <dir>/builds --out <dir>/packs \
  [--m1 data/m1] [--strip-tool /opt/llvm/bin/llvm-strip] [--objdump /opt/llvm/bin/llvm-objdump]
# completeness of packs, per build (JSON, or a Markdown table)
freshbench re-truth report <dir>... [--markdown]
# one ELF's truth, for a fixture or a check by hand
freshbench re-truth binary <elf> [--objdump-text <llvm-objdump -d --no-show-raw-insn output>]
# the ids of this build: track_truth_id, C and C++ scorer ids, harness_sha256
freshbench re-truth ids
```

The rebuild is [`.github/workflows/re-truth.yml`](../.github/workflows/re-truth.yml)
(`workflow_dispatch` only, `permissions: contents: read`, at most 40 jobs at once, hosted
runners). It needs an owner's go-ahead per D2; dispatch it with

```bash
gh workflow run re-truth.yml --repo fission-systems/freshbench --ref main \
  -f revision=15b6f2c52c379cf9361f22edaa75886602e5e1ff
```

(the revision must be the one `corpus/m1/corpus.json` pins: `python3 ci/corpora.py field m1 revision`)

(`projects` and `arches` narrow it; by default it is 20 projects x 4 architectures = 80 rebuild
jobs, plus a plan, a build of `freshbench` and a report job.) Each job runs
[`ci/re_truth_rebuild.sh`](../ci/re_truth_rebuild.sh): the clone, image, docker arguments and
`build_project` calls of `ci/qualify_arch.sh`, with one change. [`ci/re_truth_fbcc.py`](../ci/re_truth_fbcc.py)
is mounted over the image's compiler wrapper and hands every invocation to the image's own wrapper
(extracted from the pinned image, its sha256 recorded in `rebuild.json`); an invocation that links
gets `-Wl,--emit-relocs`, every compile is passed through unchanged. `freshbench re-truth build`
then runs inside the image (its `llvm-strip` and `llvm-objdump` are the pinned 23.1.6). The report
job writes `re-truth-report` (`report.json`, `report.md`, `ids.json`).

## Identity: refused, never substituted

For every binary the M1 manifest lists under the project, architecture and build:

1. The rebuilt file is stripped as `freshbench prepare` stripped M1 (`--strip-all -R .comment -R
   .note.gnu.build-id`, in place on a copy). Its sha256 must be the manifest's `stripped/` sha256,
   the file every tool saw. Otherwise the binary is `refused` with `stripped_sha256_mismatch`
   (and, with `--m1`, the sections that differ from M1's stripped file).
2. With `--m1`, the M1 unstripped file (checked against the manifest) and the rebuild must have the
   same bytes in every section a `FunctionIdentity` reads (`IDENTITY_DWARF`: `.debug_info`,
   `.debug_abbrev`, `.debug_addr`, `.debug_rnglists`, `.debug_ranges`, `.debug_line`,
   `.debug_loclists`, `.debug_loc`); otherwise `dwarf_mismatch`. `.debug_str` may differ: clang's
   `-grecord-command-line` records the link flag of a compile-and-link command, which moves no DIE.
3. A rebuild that is missing is `not_rebuilt`; one with no code relocations is `no_relocations`.

A refused binary has no truth: R1-R3 are `not_measured` for it, for every tool.

## Format `freshbench-re-truth/1`

`<out>/<build>/<project>.json.gz`: gzip without a timestamp or file name, JSON with every object's
keys sorted and every list sorted, no timestamps. Top level: `format`, `track_truth_id`
(`re-truth-1+<16 hex of retruth.rs>`, RFC 8.3), `lang` (`c`), `build`, `project`, `arch`,
`inputs` (`manifest_sha256` of the uncompressed manifest, `strip_tool`, `audit_tool`,
`m1_compared`) and `binaries`. Per binary: `binary`, `status` (`measured` / `refused`),
`refused` (`reason`, `detail`), `binary_sha256` (M1 **stripped**), `unstripped_sha256` (M1
unstripped: the `FunctionIdentity` binary), `rebuilt_sha256`, `rebuilt_stripped_sha256` and
`truth`:

| field | |
|---|---|
| `functions` | every function of `boundaries::truth` (symbols and DWARF; a split function's cold part is a part, not a function): `entry` (Thumb bit cleared), `parts`, `names`, `project`, `identity` (`FunctionIdentity::key`, when one DIE has the entry), `dies`, `indirect_call_sites` (absent when the unit has no call-site DIEs: O0, not zero), `truth_incomplete` (`callgraph`, `xrefs`) |
| `callgraph.edges` | function-level edges `{from, to \| import, kind, evidence}`; `kind` is `tail` (`DW_AT_call_tail_call`, `R_AARCH64_JUMP26`, `R_ARM_THM_JUMP24`/`JUMP24`/`THM_JUMP19`), `call` (a call-site DIE without it, `CALL26`, `THM_CALL`, `CALL`) or `unknown` (an x86 relocation alone: `PLT32`/`PC32` do not tell `call` from `jmp`) |
| `callgraph.address_taken` | functions whose address is stored in data or computed by code (a non-call relocation) |
| `callgraph.unresolved` | relocations and call sites naming a callee the rules could not place, by reason; none is an edge |
| `jumptables` | x86 family: `measured`, tables `{table, functions, entries, targets, evidence}`; AArch64 and ARMv7: `not_measured` (RFC 5.4) |
| `xrefs.refs` | `{from, to, kind, name, evidence}` per (function, target): `object`, `label` (a data symbol without size: string literals, constants), `address`, `function`, `jump_table` |
| `xrefs.ambiguous` | references the metadata cannot place exactly; not in `refs`, and the function is `truth_incomplete` for `xrefs` |
| `audit` | `status` (`done` / `not_run`), `callers`, `truth_incomplete` (`function`, `missing` callees, `unmapped` sites), `jt_sizes_mismatches` |

Evidence labels: `reloc` (a static relocation), `dwarf_call_site`, `plt_jump_slot` (the import is a
`.rela.plt`/`.rel.plt` JUMP_SLOT, the name a tool sees), `llvm_jt_sizes` (clang's
`.llvm_jump_table_sizes` agrees: a cross-check, never a second truth).

## Rules

* **R1.** An edge is a relocation of a call type in the caller's code (x86-64 `PLT32`, i386
  `PC32`/`PLT32`, AArch64 `CALL26`/`JUMP26`, ARM `THM_CALL`/`THM_JUMP24`/`THM_JUMP19`/`CALL`/
  `JUMP24`) against a function symbol, an undefined symbol (an import, by name, version
  stripped), or a section symbol whose target is a function entry (i386 and ARM `SHT_REL`: the
  place's value, an ARM branch's offset decoded from its instruction field, which is that
  relocation's addend). It is also a `DW_TAG_call_site` (or `DW_TAG_GNU_call_site`) whose
  callee DIE has code, or is a declaration whose name is one global function or an import (a
  callee that is only an abstract origin, such as a GCC clone's, is left to the relocation). The caller is the function holding the call site's address
  (`DW_AT_call_pc`, else the return address minus one).
* **R2 (x86).** A table starts at a read-only address the code refers to; its entries are the
  relocations from there on in read-only data (`S + A` absolute, `S + A - P + T` relative to
  the table, i386 `GOTOFF` + GOT), stopping at a gap, at an entry outside the referring function
  or at another reference's start; at least two entries.
* **R3.** A code relocation that is not a call: a named symbol is the target as it is (an object,
  a label, a function); a section symbol plus addend reaches the object holding the address. On
  x86-64 a RIP-relative reference is `S + A + 4 + k`, with `k` (0, 1, 2 or 4) the size of an
  immediate operand after the displacement, which only a decoder knows: the reference is placed
  only when every candidate reaches one object, else it is `ambiguous` (`pc_bias`). An ARM
  PC-relative literal through a section symbol has an unknown bias (`pc_bias_unknown`); ARM
  MOVW/MOVT through a section symbol are paired in the function. Unwind and exception sections
  (`.eh_frame`, `.ARM.exidx`, ...) and data-to-data relocations are not references.
* **Audit (5.2, D3(a)).** `llvm-objdump -d --no-show-raw-insn` of the rebuilt file: per function,
  the direct calls and the jumps to another function's entry. A caller with a decoded callee the
  metadata does not have, or a decoded call to no entry or PLT stub, is `truth_incomplete` for
  `callgraph` (out of precision, still in recall). The audit never adds an edge; a test checks
  exactly that (`tests/re_truth.rs`, `the_audit_never_adds_an_edge`). A call into a PLT stub
  objdump does not name (ARM's Thumb stubs) cannot show the metadata short, since a call to an
  import always has a relocation, and is not counted.
* **Identity of the builder.** `retruth.rs` is in `NON_SCORING` and not in `reuse::HARNESS`:
  `score::SCORER`, the C++ id and `harness_sha256` do not move (D14). Its own id is
  `track_truth_id`.

## Golden fixture

`crates/freshbench/tests/fixtures/re_truth/`: one dynamically linked `--emit-relocs` executable per
architecture (x86-64 PIE, i686, AArch64 PIE, ARMv7 Thumb-2), from `o2.c` (-O2: tail calls, an x86
jump table, a function-pointer table, a static callee restored by DWARF, PLT imports) and `o0.c`
(-O0: a static call in the same section with no relocation and no call-site DIE, which only the
audit sees), linked with GNU ld 2.44 against a stub shared library (`build.sh`). `<arch>.truth.json`
is the expected truth; `tests/re_truth.rs` fails when an extraction rule changes.

## Known limits, measured on the fixture

* **The identity premise of Option A does not hold everywhere with GNU ld 2.44.** `--emit-relocs`
  inserts a `.rela.<section>` header after each relocated section, so every later section's index
  moves. Stripping rewrites the section headers but not `.dynsym`, so a dynamic symbol defined in
  such a section keeps the old index (`st_shndx`): the AArch64 PIE fixture strips to one byte
  more than its plain link, a section symbol GNU ld writes to `.dynsym`. On a host test with
  GNU ld 2.44 and GCC's `crtbegin.o`, a dynamic executable also kept an empty `.tm_clone_table`
  (relocations refer to it) and a shared object's exported data symbols moved index. Every M1
  binary is dynamically linked, so the rebuild may refuse many or most of them; the report says
  how many. Code, data and addresses were identical in every case seen. Relaxing the identity
  rule is an owner decision (for example: link twice, check the plain link's stripped sha256 and
  require the relocation copy to have the same bytes in every allocated section).
* x86 edges seen only in relocations have `kind: unknown`.
* x86-64 references through a section symbol to adjacent small objects are `ambiguous`
  (`pc_bias`); in the fixture, `.bss` `s_hits` next to `g_total`.
* Thumb at -O2: DWARF has few call sites (4 in the fixture) and none for a static call in the same
  section; the audit marks such callers.
