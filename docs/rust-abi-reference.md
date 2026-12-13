# Rust ABI and physical type layout (issue #161)

This is the experimental Rust reference layer for RFC D15 and physical type
layout research, not a new leaderboard metric. Rust remains unsupported for
production scoring; issue #162 must bind the reference to qualified corpus
builds and truth. C/M1, C++ and Go scoring rules are unchanged.

## Qualification boundary

`lang::rust_abi::recover` requires an independent build record containing
the exact rustc 1.100.1 release and commit
`20ddd01716a87c0fcf06ae4752d85a4abc15bcdf` (the MIR capture pin), target,
and the unstripped ELF bytes for the requested entry. It checks machine,
endianness, CU address size, language, exact DWARF producer and unique
concrete subprogram DIE. Nonlocal type references, missing attributes,
unsupported DWARF expressions and bounded recursive structures remain
unresolved rather than being reconstructed from type names.

The first D15 ABI subset qualifies on x86_64-unknown-linux-gnu and
aarch64-unknown-linux-gnu, the two M2 Rust build architectures:
- Integer scalars of 1/2/4/8 bytes, bool of one byte, f32/f64 and
  single-address-width pointers/references; unit returns (no return type
  attribute in the pinned compiler's concrete subprogram DIE).
- Both arguments and return must qualify. Aggregates, wide scalars, zero-size
  arguments, unresolved types, artificial/variadic parameters and unqualified
  targets are excluded. A non-applicable signature receives no argument ABI
  indices. A qualified position is a logical argument index, not a register
  number, stack offset, or reconstruction of an optimized location list.
- The rule is the same on both targets. With the pinned rustc each scalar
  above is passed directly as one argument (one GPR or FPR under SysV x86-64
  and AAPCS64), in source order, and returned in one register; a zero-size
  argument is not passed at all and is excluded. The physical layouts are
  each target's own DWARF, never copied from the other.
- i686-unknown-linux-gnu is a physical-layout cross-check only; no D15
  qualification. Other machines are not supported by this reader.
- `Target::qualified` maps a build record's architecture (`x86_64`,
  `aarch64`) to its target. Any other architecture gets no ABI recovery
  (`abi_unavailable`), never the x86-64 reading.
- Existing `Language::types_applicable` is a coarse class-only gate. It
  cannot qualify a signature on its own; the future truth builder must also
  require detailed recovery and independently verified build/binary identity.
  Neither the binary's producer text nor the caller's pin proves provenance
  on its own.

## DWARF physical evidence

The structured reference carries binary digest, entry, CU/DIE identity and
ranges, parameter order, raw location expressions (or absence/unhandled
lists), byte widths, explicit alignment, byte member offsets, nested pointer
pointees, variant members and discriminant location/value/list presence.
Names are diagnostic labels; they do not classify fat pointers, infer field
order, establish repr annotations, compute padding, or invent discriminants.
An absent explicit variant value/list is a default variant, not zero.
The discriminant may overlap payload bytes (niche layout); the reader does
not reconstruct niche semantics or assume a tag-plus-payload model.
Arrays and scalar enumeration types retain their basic kind and width; full
array dimensions and enum value semantics are not qualified.

Compiler-generated fixtures exercise thin references, &str, slices, trait
objects, tagged enums, Option<&u32>, Result, repr(C) and repr(Rust) and
aggregate returns, compiled for x86-64, AArch64 and i686. The x86-64 and
AArch64 builds are checked by the same assertions. In particular, the two
record fixtures have the same source field order but different physical
layouts with the pinned compiler (24 vs 16 bytes on both LP64 targets). DWARF supplies the observed layout, not a
language-wide guarantee about Rust's default representation.

## Optional auxiliary comparison

`compare` is a standalone experimental report: only an ABI-qualified
thin pointer to a record of disjoint, byte-located integer fields with
explicit sizes and alignments can supply a `Shape`. It compares total
size, alignment, and exact physical field tuples (offset, width, alignment,
signedness), not field names. It does not implement aggregate ABI lowering,
fat-pointer/vtable layouts, or variant/niche equivalence scoring.

A JSON claim binds the binary digest, exact decompiled output digest,
function entry and logical argument index to a physical shape and normal
FreshBench address/line/argument evidence. The reader re-derives truth and
validates instruction boundaries and the argument's reported pointer width.
Missing, malformed, stale, ambiguous, or invalid evidence gives unknown
with null measurements; unavailable instruction coverage is not measured;
unsupported truth is not applicable. A valid but incorrect shape is measured
as mismatch, never corrected from the truth. The report has its own version
identity (Rust scorer and module content digest), output and claim digests.
It is not included in ranked rows, M1, or existing layout research tracks.

## Reproduction

The source-only fixture is compiled and linked, never executed. It is
linked by the pinned toolchain's own `rust-lld`, so any host with the
pinned compiler and its three Linux targets can run the tests:

```sh
rustup toolchain install 1.100.1
rustup target add --toolchain 1.100.1 x86_64-unknown-linux-gnu \
  i686-unknown-linux-gnu aarch64-unknown-linux-gnu
FRESHBENCH_RUSTC_ABI="$(rustup which --toolchain 1.100.1 rustc)" \
  cargo test --locked -p freshbench rust_abi -- --nocapture
```

Unqualified default compilers skip compiler-backed tests with a diagnostic;
an explicitly configured compiler must match the pin and compile both
targets or the tests fail. Pure applicability and malformed-shape tests
run regardless of compiler availability. The published raw Rust pilot
remains immutable; a newly qualified corpus revision is a separate task.

Issue #162's diagnostic corpus preparation and independent verification
use this module; see [Rust diagnostic corpus](pilot-rust.md). The production
scoring gate remains disabled.
