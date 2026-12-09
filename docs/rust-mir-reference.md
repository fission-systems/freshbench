# Rust MIR reference capture (RFC D2, issue #159)

This is the input layer for the Rust source reference, not a CFG builder or a
new benchmark metric. `Language::Rust` remains unsupported for scoring.

## Compiler and configuration

The raw pilot's exact compiler is rustc **1.100.1** (commit
`20ddd01716a87c0fcf06ae4752d85a4abc15bcdf`, x86_64-unknown-linux-gnu).
Both the capture wrapper and the parser refuse an unqualified compiler. MIR
text is explicitly unstable; upgrading this pin requires fresh fixtures and
parser qualification, not a version-range change.

In a newly built language image, `build_rust.py` runs the same offline,
locked, vendored Cargo binary build as before. `rust_mir_capture.py` wraps
rustc, including workspace libraries and local dependencies, but not vendored
dependencies, host build scripts or proc-macro targets. It first runs the
original invocation unchanged. On a successful project target invocation it
replays the compiler with the original target, crate type, feature cfgs,
extern paths, environment (including build-script output) and panic strategy.
It replaces emission/output options and fixes optimization to zero. The
builder pins overflow checks and debug assertions off, including at O0:
explicit flags are carried over, and omitted flags are made explicit in the
reference. This avoids rustc's differing O0 defaults.

The reference is generated separately for each production configuration,
since build scripts, cfgs and dependencies may differ. No target binary is
executed. Cargo's build scripts and procedural macros are build-time programs
inside the existing offline build sandbox. The reference never consumes
decompiler output.

## Artifacts and identity

A rebuilt raw pilot has `mir/<build>/<project>.tar.zst` containing:

- `cargo-metadata.json`: offline locked dependency resolution (diagnostic
  snapshot, not a replacement for per-invocation cfgs and externs).
- `<invocation-sha256>/body.mir`: compiler-emitted MIR.
- `<invocation-sha256>/inputs.d`: compiler dep-info (source and generated inputs).
- `<invocation-sha256>/record.json`: package/version, manifest and crate
  root relative to the source archive, crate name/type, binary target if any,
  exact rustc version, target, production and reference args, feature cfgs,
  hashes of crate root, manifest, Cargo.lock, extern artifacts, dep-info and
  MIR, and generated input file hashes.
- `<invocation-sha256>/generated/`: build-script output, when present.

The invocation key includes the original args and input identity; paths are
recorded verbatim for replay in the pinned build layout. Dependency binaries
are identified by SHA-256, not included as additional benchmark binaries;
rebuild them from the archived vendored sources and lockfile. The manifest
covers the entire source archive and MIR archive, while `build.json` records
the MIR index and its content digests per build. The build record marks
capture failure, including a binary without a corresponding crate capture.
The already published raw pilot has no MIR archive: it is immutable and must
be rebuilt under a new revision before a Rust truth corpus can be qualified.

A later truth builder must match a binary to its exact project/build and
binary-target crate, then associate DWARF source declaration sites with MIR
functions by source identity and declaration site, not short names alone.
MIR's printed function name (including impl/closure path) is scoped to the
crate invocation, not a global symbol ID. Generic instantiations may share
one source body, while closures, compiler-generated code and CTFE copies do
not automatically imply source functions. Missing or ambiguous association
must be reported; there is no fallback to a guessed body.

## Parser boundary

`lang::rust_mir::parse` accepts the exact compiler version from the build
record and the MIR text. It preserves function signatures, block identifiers,
statement text in order, terminator class and text, labelled normal
successors and unwind action. Cleanup blocks and unwind targets are retained
for the later RFC D2 lowering, not discarded here. Constants/statics and CTFE
copies are classified separately; allocation dumps are non-code. The parser
rejects an unknown header/compiler, unknown statement or terminator shape,
duplicate body/block identifiers and missing or malformed successors. It
does not attempt expression semantics or support every rustc MIR construct:
unsupported shapes fail closed for the artifact. Coverage on the entire
pilot remains a qualification task. No score is enabled by successful parsing.

## Reproduction

From `crates/freshbench/tests/fixtures/rust`, with the pinned rustc on PATH:

```sh
rustc --crate-name mir_inputs --crate-type lib --edition 2021 \
  -C opt-level=0 -C panic=unwind -C overflow-checks=no -C debug-assertions=no \
  --emit=mir mir_inputs.rs
```

`mir_inputs.mir` is the actual compiler output, not a hand-written CFG.
The fixture includes generics, closures, match, question-mark propagation,
explicit panic, implicit bounds assert, cleanup/unwind, constants/promotions
and CTFE constructors. `cargo test --locked -p freshbench rust_mir` tests
the grammar and rejection cases. Run the capture integration test with rustc
1.100.1 and Cargo 1.100.1 on PATH:

```sh
python3 -m unittest discover -s ci -p test_rust_mir_capture.py -v
```

It compiles a local offline Cargo project with a feature, dependency and
generated input, verifies hashes/flags, repeats the capture byte for byte,
compares the produced binary with the unwrapped build, and regenerates the
fixture byte for byte; no target executable is run. With another compiler, the integration
test explicitly skips, while the parser tests still use the pinned fixture.
