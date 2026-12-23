# RFC: more architectures for the M2 language corpora

Status: **proposed**. The scope is decided (§1); the design below is not implemented and no
selection rule has been amended.

## 1. Decision

*Decided 2026-12-23 (owner).* M2-D32:

* Add i686, ARMv7, RISC-V 64, MIPS and PowerPC to the C++, Rust, Go, Zig and Swift corpora, for all
  five languages at once rather than one language first.
* Accept a project **per architecture**. The x86-64 and AArch64 gates stay as they are. A new
  architecture adds builds of projects that pass on it; a failure there removes nothing.
* M2 C keeps its own rule (x86-64, i686, AArch64, ARMv7, all required).

This amends CPP-3 and M2-D6 of `rfc-m2-corpus.md` for the new architectures only.

## 2. What the toolchains can produce

Surveyed 2026-12-23 against the pinned versions. Re-check each cell when its image is built.

| | C++ (GCC, Clang) | Rust 1.100.1 std | Go 1.27.4 | Zig | Swift |
|---|---|---|---|---|---|
| i686 | yes | yes | yes | yes | no |
| ARMv7 | yes | yes | yes | yes | no official glibc Linux |
| riscv64 | toolchain to build | yes | yes | yes | no |
| ppc64le | toolchain to build | yes | yes | yes | no |
| mipsel, mips64el | no Debian trixie release arch | **not shipped (Tier 3)** | yes | yes | no |
| mips (big-endian) | same | **not shipped** | yes | yes | no |
| ppc (32-bit) | cross libc only | yes | **no GOARCH** | **no glibc in 0.17** | no |
| ppc64 (big-endian) | cross libc only | yes | yes | **no glibc in 0.17** | no |

A cell with no toolchain is recorded as *not available*. It is not a failed build, and no project
or tool is charged for it. So Swift stays at x86-64 and AArch64, and "all languages" holds only
where a toolchain exists.

## 3. Rules

* **Population.** A table is one (language, architecture) pair. Projects differ between
  architectures, so no number pools them, and a partial architecture is reported as partial.
* **Tools.** A tool that cannot load an architecture gets `unsupported` rows: never omitted, never a
  perfect score. Which tools support which architecture is read from a run, not from their
  documentation.
* **Builds.** Names follow CPP-3: `<arch>-gcc-O0`, `<arch>-gc-Nl`, `<arch>-rustc-O0`,
  `<arch>-zig-debug`.
* **Qualification.** A new architecture is qualified with the same O0 gates as AArch64, on its own.

## 4. What has to change

| Layer | Today | Needed |
|---|---|---|
| Selection rules `selection/m2-{cpp-r2,go,rust,zig}/rule.json` | two arches | `arches`, targets, relocation sections; `.rel.text` for ELF32 (CPP-6) |
| Drivers `build/m2_qualify*.py`, `m2_zig_qualify.py` | one failing arch can decide the candidate | per-arch result; the C behaviour is pinned by `ci/test_m2_c.py` and must not move |
| Builders `build/build_{go,rust}.py`, images | amd64/arm64 targets; Rust std for two | targets and std libraries; GCC cross toolchains for riscv64 and beyond; new image pins |
| Workflows `qualify-m2-*.yml` | job limits assume two arches | split the matrix below GitHub's 256-job limit |
| Scorer, i686 and ARMv7 | core supports both | Go and Rust language files only |
| Scorer, riscv64, ppc, MIPS | not supported | core files (`rows.rs`, `evidence.rs`, `dwarf.rs`, `types.rs`), `retruth.rs`, `unwind.rs` |

A core change moves every scorer id, C included (`scoring_files.rs`). No M2 static score is
published yet, so doing all core changes in one step, before first publication, costs one rescore
of nothing public.

## 5. Correctness blockers

No number is published for an architecture until its blockers are fixed, each with a test.

1. **No instruction starts** (`evidence.rs`, `Starts::with_regions`) outside x86, ARMv7 and AArch64:
   every line mapping would be invalid, and the tool would be charged for it.
2. **Recompile false matches** (`recompile.rs`, `mask`): a number after `$` is treated as an
   immediate and a bare number as an address. llvm-objdump writes MIPS registers as `$4` and PowerPC
   registers as bare numbers, so registers could be blanked. The recompile column stays off for the
   new architectures (M2-D20 already defers it) until this is fixed.
3. **Data model** (`types.rs`): defaults to LP64; MIPS o32 and ppc32 are ILP32.
4. **Go ABI** (`dwarf.rs`): accepted on x86-64 and AArch64 only; riscv64 and ppc64le also use the
   register ABI.
5. **Big-endian** input is refused by the RE truth, boundary and language-prepare code.
6. **Unchecked:** RISC-V linker relaxation under `--emit-relocs`; ppc64le local and global entry
   points; ppc64 function descriptors; code state in ARMv7 binaries without mapping symbols.

## 6. Order

Each stage covers every language that has a toolchain for it.

1. i686 and ARMv7. No core scorer change.
2. riscv64 and ppc64le: little-endian, 64-bit. All core scorer changes land here, once.
3. mipsel and mips64el (C++, Go, Zig).
4. Big-endian MIPS, PowerPC 32 and 64.

## 7. Open decisions

* **Stage 4.** Big-endian targets need endianness work in the scorer, have the weakest libraries and
  have uneven language support. Keep them, or stop after stage 3?
* **C++ on MIPS and PowerPC.** Without a Debian release architecture there are no `-dev` packages
  for project dependencies, so few projects would build. Accept that, or leave C++ out there?
* **Cost.** Builds, sample size, storage and runner time grow with each architecture. A ceiling per
  stage is to be set from stage 1's measurement.
