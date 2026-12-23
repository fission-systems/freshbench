# Rust MIR reference capture (RFC D2, issue #159)

This documents the input layer and CFG lowering for the Rust source reference,
not a new benchmark metric. `Language::Rust` remains unsupported for scoring.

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
for the separate RFC D2 lowering, not discarded by the parser. Constants/statics and CTFE
copies are classified separately; allocation dumps are non-code. The parser
also accepts three forms that ordinary crates produce:

| Form | Example | Parsed as |
|---|---|---|
| A call that can only unwind (a diverging call while a value needing drop is live) | `_3 = std::rt::panic_fmt(move _4) -> bb6;` | No normal successor; unwind to `bb6`, which must be a cleanup block (#196) |
| The allocation behind a `static` | `alloc1 (static: G, size: 4, align: 4) {` | An allocation dump like any other; a repeated ID must still repeat byte for byte (#197) |
| A coroutine body's layout (`async fn`, `async` block, async closure) | `coroutine layout { ... }`, `coroutine debug v => _s0;` | Metadata. Its shape is checked: the layout opens a closure body, its fields are numbered in order, and each `coroutine debug` names one of them (#198) |

The pinned rustc also prints these, and each of them once made the parser
refuse a whole crate:

| Form | Example | Parsed as |
|---|---|---|
| An impl span inside an item path | `const <impl at src/a.rs:2:1: 2:9>::B: u32 = const 2_u32;` | The path ends at the first `: ` outside angle brackets |
| One path for two items (statics in sibling blocks, the impls one macro writes) | `static f::V: u32 = {` twice | Both bodies are kept. A consumer that looks a path up refuses it when more than one body answers |
| An anonymous constant (inline const, array length) | `f::{constant#0}: u32 = {` | A constant; only a path holding `::{constant#` may omit the keyword |
| `->` in a type | `_0 = id as fn(u32) -> u32 (...)` | Part of the statement: a terminator's arrow is followed by a block, an unwind action or a list of them |
| The character literal `'"'` | `String::push(copy _1, const '"')` | Opens no string |
| Allocations with no bytes | `alloc1 (fn: id)`, `(vtable: impl T for A)`, `(typeid for T)`, `(extern static: E)`, `(static: S)` in a constant's body, `(size: 0, align: 4) {}` | Non-code, one line |
| `ConstEvalCounter;` | | A statement |
| `asm!`, over one or more lines (the template is not escaped) | `asm!("nop\nnop", options()) -> [return: bb1, unwind unreachable]` | An `InlineAsm` terminator, with one successor for each `label` block; `rust_cfg` refuses its function |

rustc prints a lone successor without brackets, so a bare `-> bbN` is only
accepted on a call or `asm!`; on any other terminator it is still refused. The parser
rejects an unknown header/compiler, unknown statement or terminator shape,
duplicate block identifiers and missing or malformed successors. It
does not attempt expression semantics or support every rustc MIR construct:
unsupported shapes fail closed for the artifact. Coverage on the entire
pilot remains a qualification task. No score is enabled by successful parsing or lowering.

## Reproduction

From `crates/freshbench/tests/fixtures/rust`, with the pinned rustc on PATH:

```sh
rustc --crate-name mir_inputs --crate-type lib --edition 2021 \
  -C opt-level=0 -C panic=unwind -C overflow-checks=no -C debug-assertions=no \
  --emit=mir mir_inputs.rs
rustc --crate-name forms_inputs --crate-type lib --edition 2021 \
  -C opt-level=0 -C panic=unwind -C overflow-checks=no -C debug-assertions=no \
  --emit=mir forms_inputs.rs
```

`constructs_inputs.mir` holds the forms of the second table; its command is at
the top of `constructs_inputs.rs` and needs an x86-64 target (`asm!`).

`forms_inputs.mir` holds the three forms of the first table: an unwind-only call,
statics (one whose path is `<Unit as Get>::get::X`), `async fn`s, an `async`
block and an async closure.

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

## Reference CFG lowering (RFC D2/D4, issue #160)

`lang::rust_cfg::build` accepts an explicitly associated source function
(`SourceAssociation::Unique`) and returns the shared `cfg::Graph`.
Missing, ambiguous, compiler-generated, unsupported MIR, non-function/CTFE
and closure bodies return typed ineligibility, never a substitute graph.
The future Rust truth builder must establish the unique association from
the pinned source/build/declaration evidence; this API does not infer it
from the printed MIR name. Nested closure bodies stay independent and are
not expanded into the parent graph, and the RFC's closure-row exclusion
remains in force.

Lowering rules:

| MIR | Reference |
|---|---|
| `goto` | Single normal edge |
| `switchInt` | One edge per distinct normal target |
| Exhaustive switch's empty `otherwise: unreachable` | Impossible compiler discriminant arm, omitted; other reached `unreachable` forms are unsupported |
| Returning call or normal drop | Single continuation, no unwind edge |
| Diverging call (no normal continuation) / direct abort | Edge to EXIT; no callee-name guess |
| `Assert` terminator | Success edge only (implicit Rust bounds/overflow check) |
| Explicit panic/assert/debug_assert (when compiled) | Ordinary source switch/call structure retained, including diverging EXIT |
| Return | Edge to EXIT |
| Cleanup or unwinder-only path | Excluded; reached unsupported non-cleanup resume/terminate is ineligible |
| `asm!` | Ineligible (`UnsupportedTerminator`): it has no source-level edge rule |
| `async fn` (also `gen fn`, `async gen fn`): return type `{async fn body of ...}` | Ineligible (`CoroutineFunction`). Its MIR body only builds the coroutine; the source body is the coroutine's closure body, which is a closure and also ineligible |
| A function returning an `async` block or closure | Eligible. Its own body is the source body, and the block is opaque in it like a closure |

Empty one-successor glue (including empty return blocks and storage/debug
bookkeeping) is eliminated; real empty cycles are retained, unreachable
ordinary blocks are removed, parallel edges are deduplicated and straight
chains are merged only when the predecessor has one successor and the
successor has one predecessor, never merging EXIT or into ENTRY. MIR
block IDs are mapped densely; deterministic DFS renumbering puts ENTRY
first and EXIT last even if the function never exits. Statement semantics,
data flow and type fidelity are not inferred by this graph.

`cfg_inputs.rs` and the two compiler-emitted fixtures `cfg_no.mir` and
`cfg_yes.mir` exercise linear calls, cleanup, loops (including infinite
loops), exhaustive and nonexhaustive-value matches, `?`, closure
boundaries, explicit panic/assert/assert_eq and debug_assert, as well as
implicit overflow/bounds checks. Only the `debug_assert!` graph changes
between the two builds. The pinned compiler can repeat non-code allocation
dumps for distinct bodies; identical dumps are accepted, conflicting
duplicate IDs are rejected. A duplicate block ID remains an error.

Reproduce both artifacts in `crates/freshbench/tests/fixtures/rust`:

```sh
for checks in no yes; do
  rustc --crate-name cfg_inputs --crate-type lib --edition 2021 \
    -C opt-level=0 -C panic=unwind -C overflow-checks=$checks \
    -C debug-assertions=$checks --emit=mir=cfg_$checks.mir cfg_inputs.rs
done
```

Run `cargo test --locked -p freshbench rust_cfg` for golden adjacency,
graph invariants, differential C microcases, budgeted/exact GED checks
and ineligibility regressions. The pinned Python integration also checks
both fixture hashes. GED is a structural distance, not semantic
equivalence. No corpus-wide truth is built by this PR and production Rust
scoring remains gated until corpus preparation and truth validation.

The subsequent #162 schema-2 rebuild records project input hashes and a
compiler-span replay. See [Rust diagnostic corpus](pilot-rust.md) for the
source association, selection, verification and diagnostic evaluation path.
