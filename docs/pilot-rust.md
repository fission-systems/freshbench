# Rust diagnostic corpus and independent truth (issue #162)

This implements a **new, unpublished Rust diagnostic corpus**. The immutable
raw pilot at `corpus/pilot-rust/` has no MIR inputs; it must be rebuilt, never
edited. Neither the diagnostic corpus nor a fixture is `m2-rust` qualification.
No corpus executable is run. Production Rust scoring/leaderboard support
remains disabled (`lang::rust::SUPPORTED = false`).

## Selection rule and qualification

`selection/m2-rust/rule.json` is the proposed rule of `m2-rust` (status `proposed`; each undecided
item is listed under `open_decisions` with its RFC decision, docs/rfc-m2-corpus.md 6.3 and 12). It
replaces the earlier proposal (first 20 qualifiers of the first 200 candidates, 30-400 eligible
functions at O0, `decide.py`): the candidates are `selection/m2-rust/candidates.json`, qualified
in hash order by `.github/workflows/qualify-m2-rust.yml` and `build/m2_qualify_rust.py`, which
refuses to plan a window until the rule is decided. See `corpus/m2-rust/README.md`. Its O0 gate
counts with `freshbench pilot count-rust`, the selection `pilot rust-prepare` runs (the same code,
`select_binary`), so the minimum is a minimum on what preparation selects from; the smoke below
checks that the two agree on every build. The row cap (`max_rows_per_project_build`, 150) is the
lowest source selection keys; counts before the cap are distinct source sites, not DIE instances.

## Rebuilding the raw pilot

Build with the exact rustc/cargo release (1.100.1, commit
`20ddd01716a87c0fcf06ae4752d85a4abc15bcdf`) in the new language image.
The image adds a hash-pinned AArch64 standard library. The Rust compiler
and cross linker are selected by `FB_RUST_TARGET` (default x86-64;
`aarch64-unknown-linux-gnu` selects the cross target and /opt/gcc-cross
linker). Keep network disabled during build. Use the existing acquisition
and licence gates; the vendoring step must succeed with the committed lock.
Use `build/build_rust.py` once per target/profile and archive each result
under the corresponding arch-qualified build name (e.g. `aarch64-rustc-O0`).
`build/lang_assemble.py` assembles the source and MIR archives into a new
raw revision with a manifest. The image and raw manifest digest are
external pins; the old image and old pilot pins are not changed.

Schema 2 records the target, exact compiler, Cargo version, effective
profile, linker version/digest, Cargo.lock, Cargo config and canonical
vendor file inventory digest, metadata, binary bytes and exact per-crate
rustc invocations including features/externs. The wrapper captures the
ordinary O0 MIR and a second replay with compiler span diagnostics
(`-Zmir-include-spans=yes` under bootstrap **only** in this second reference
process). The original binary compilation never receives that flag.
The parser checks that both MIRs have the same line content other than
added span comments. The build record also pins the project input files
listed by rustc dep-info. Clean rebuilds must reproduce binary and capture
bytes; elapsed build-log timings are not expected to reproduce.

## Preparation and verification

```sh
freshbench pilot rust-prepare rebuilt-raw --pin RAW_MANIFEST_SHA256 --out diagnostic-corpus
freshbench pilot rust-verify rebuilt-raw --pin RAW_MANIFEST_SHA256 --corpus diagnostic-corpus
```

The external manifest digest is checked before any input is opened. The
source archive and every capture record are checked against their hashes.
Preparation keeps no licence list of its own: `projects/<project>/dependencies.json`
must carry the qualification screen's github-osi records of the very tree it prepares
(`license_gate`, `license_files`, `dependency_license_record`; `licence_evidence`),
the project's licence must be one the rule names and GitHub identified (not `NOASSERTION`), and
every directory under `vendor/` must be a recorded crate with licence files in it. No licence text
and no crate's declared Cargo.toml `license` is read, and a crate without a licence file is refused.
The old raw pilot's `dependencies.json` (declared expressions) is not such a record.
Only exact compiler-recorded project files are considered. The direct
Rust ELF DWARF declaration is joined by CU crate root, project-relative
file, declaration line and name; the compiler's O0 MIR return-place
span must fall inside a corresponding syntactic source signature.
An unqualified printed name is never sufficient. A direct same-CU
`DW_AT_specification` for an impl method is supported, but abstract origins,
cross-unit declarations, ambiguous crate/source/body matches and
unsupported MIR/CFG are not guessed. Anonymous closures and macro/derive
generated functions lacking an ordinary source declaration are excluded.
An `async fn` is refused as `coroutine_function`: its MIR body only builds
the coroutine, so its graph would not reflect its source body.
Inline DIEs are counted, not separate targets. Generic instances may
share one source body and one representative. Library instances emitted
in another crate's CU are refused when the matching input cannot be
established. Multiline declarations lacking a matching DWARF line or
return span are refused.

Preparation uses shared `PreparedBuild`, `SelectedFunction`,
`GraphRec`, and the source graph builder. The assembled tree has
`binaries/`, `stripped/`, `truth/<build>/<project>/targets.json`,
`truth/<build>/<project>/rust-reference.json` (graph, ABI evidence or
explicit unavailable reason), reference JSON under `sources/`,
and `qualification.json` with counts and refusals. The original inputs
and capture evidence are retained under `provenance/`. Binaries and
stripped copies are checked for equal allocated sections, with the
known removable build-id and unchanged Rust GDB-script stub exception.
The manifest is generated from the prepared tree; verification checks
every file, re-prepares from the same externally pinned raw input and
requires byte-identical manifest bytes. The diagnostic corpus may have zero
rows for an unsupported crate; it is not a qualification pass.

The ABI applicability sidecar uses the exact #161 gate, on x86-64 and
AArch64 builds alike. Method signatures requiring specification-following
are explicitly unavailable for ABI scoring until independently qualified. Rust CFG
truth is available where source association and MIR lowering succeed.

## Static diagnostic decompile, rescore and report

```sh
freshbench pilot rust-evaluate rebuilt-raw --pin RAW_MANIFEST_SHA256 \
  --corpus diagnostic-corpus --out diagnostic-run \
  --adapter /path/to/adapter/run --tool TOOL --tool-version VERSION \
  --executable /path/to/tool
```

The corpus is independently rebuilt and verified before invoking any
adapter. Only stripped binaries and requested addresses reach the shared
adapter harness. The same language truth seam re-creates each graph, and
the shared evidence validator and CFG scorer score each output with valid
instruction mappings. Only independently qualified scalar signatures
enter the type comparison; local-variable type recovery is not enabled.
No source-text or Joern metric is invented. Every selected target remains
in the report, including missing output, parser failures and invalid
evidence. The raw records, scorer, budget, manifest hashes, provided tool
version, executable and adapter hashes, coverage and per-binary timings
are recorded in an explicitly **unpublished diagnostic** report, not
normal leaderboard rows. The provided executable identity is diagnostic
metadata, not a substitute for the later tool qualification gate.

## Local reproducibility fixture

The source-only `corpus_smoke` fixture exercises two monomorphizations,
same-named methods in different impls, a closure, generated macro output,
features, and optimized builds. The smoke builds it for both M2 Rust
targets, x86-64 and AArch64, at O0, O2 and Os (six builds; `--targets`
narrows it), and requires every build to be a prepared unit with rows and
at least one ABI-applicable signature.

`.github/workflows/rust-smoke.yml` runs it in the pinned language image
(`BUILD_IMAGE_RUST`) with the image's own linkers, so no build is
diagnostic. It runs on pull requests that touch the Rust preparation path,
and by hand; it is a test, never a benchmark result. Outside the image, with
the pinned compiler and its AArch64 target on PATH, an AArch64 cross GCC,
llvm-strip (or a strip that reads both targets) and zstd:

```sh
cargo build --locked -p freshbench
PATH="$(dirname "$(rustup which --toolchain 1.100.1 rustc)"):$PATH" \
  python3 ci/rust_pilot_prepare_smoke.py --freshbench target/debug/freshbench \
    --linker /usr/bin/gcc --aarch64-linker /usr/bin/aarch64-linux-gnu-gcc
```

A linker other than the image's makes that build diagnostic. `build.json`
records it as `diagnostic_linker`, and the smoke reports those builds as
`diagnostic_linker_builds`. In CI the smoke runs with
`--require-pinned-linkers` and fails on any such build. The smoke tests clean build
reproducibility, prepare, the qualification count against prepare, independent verify, tampered artifacts,
ineligible generated/closure bodies, and the production gate. A separately installed adapter can run the static diagnostic command
above against preserved smoke artifacts (`--directory`). No binary is
executed.

The old raw pilot is not downloaded or rebuilt here. The candidate snapshot
exists (`selection/m2-rust/candidates.json`). The owner's decision on the
selection rule (`selection/m2-rust/rule.json` is still a proposal), qualification
and independent tool qualification are required before publishing `m2-rust` or
enabling Rust in the production scorer. M1 remains immutable.
