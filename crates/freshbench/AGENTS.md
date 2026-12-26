# AGENTS.md — `crates/freshbench/`

Root `AGENTS.md` applies. This crate is the v2 scorer and CLI; its output is the benchmark.

## Module boundaries

| Module | Responsibility |
|---|---|
| `csyntax.rs`, `cfg.rs` | Parse C and build the one CFG used for both source and output |
| `ged.rs` | Deterministic graph edit distance, exactness, lower bounds, isomorphism |
| `joern.rs` | Second CFG family from vendored `rust-joern`, scored by `ged.rs` |
| `evidence.rs`, `types.rs`, `dwarf.rs` | Line mappings/variables and DWARF type classes per data model |
| `recovery.rs` | Constants, strings, imported calls and member accesses: source vs output text counts |
| `recompile.rs` | Compile output as printed; relocation-aware instruction comparison |
| `score.rs`, `dataset.rs`, `rows.rs` | Row contract, score cache, scorer identity, table loading |
| `prepare.rs`, `corpus.rs`, `manifest.rs`, `provenance.rs` | Ground truth, corpus layout, hashes, run provenance |
| `c_rows.rs` | Which eligible functions of a C corpus are rows under its rule (`prepare --rule`): M1's renamed fingerprints left out, then the cap by function band. NON_SCORING, because a change of `prepare.rs` moves every language's id |
| `truth.rs` | The pinned ground-truth artifact (`truth build/verify`, `rescore --truth`, `report --truth`); built by the scorer's own `dataset::tu_truth`, never a second implementation |
| `adapters.rs`, `boundaries.rs`, `callsites.rs`, `speed.rs`, `sweep.rs` | Tool execution and secondary tracks |
| `export.rs` | The typed analysis export a tool prints beside its function list (RE tracks: call graph, jump tables, xrefs, disasm), its reader and `standing`; not a scorer, not a harness file |
| `retruth.rs`, `retruth_image.rs` | RE-track truth packs (`re-truth build`, `docs/re-truth.md`): R1-R3 truth from relocations and DWARF of an `--emit-relocs` relocation copy, the objdump audit (never adds an edge), the identity rule (the copy is the plain link's load image); NON_SCORING, not harness files, own `track_truth_id` |
| `report.rs`, `bands.rs`, `headroom.rs`, `taxonomy.rs`, `policy.rs` | Aggregation and publication policy |
| `r5.rs` | RE track R5, robustness and cost (`report --tracks`): a status per (tool, binary, mode) from the final rows, `timing.jsonl` and boundary rows, the R5 table and the capability matrix; its own `track_scorer_id` (the language's scorer id plus a hash of the non-SCORING code it depends on), in NON_SCORING and not in `reuse::HARNESS`; also `clip_error`, the boundary row's error text with its kill/timeout marks kept |
| `language.rs`, `lang/` | The source language of a corpus (`Language`: `c`, `cpp`, `go`, `rust`) and each language's own source reference. C is the built-in path (`csyntax.rs`, `cfg.rs`); `lang/<language>.rs` is that language's builder and is outside the C scorer id |
| `profile.rs` | `FRESHBENCH_PROFILE` span log (own file, never rows); see `docs/performance-baseline.md` |
| `sample_diff.rs`, `sample_tier.rs`, `sample_rotation.rs`, `metric_delta.rs`, `comparison_evidence.rs`, `diff_view.rs`, `dev_dashboard.rs`, `inspector.rs`, `cfg_breakdown.rs`, `cells.rs`, `build_heatmap.rs`, `quality_log.rs`, `quality_view.rs`, `diagnostics_delta.rs`, `diagnostics_view.rs`, `re_track_delta.rs`, `re_track_view.rs`, `history.rs`, `viewkit.rs` | Developer loop (NON_SCORING, rows and provenance only): the micro tier derived from the pinned sample, the per-row gate with GED bounds, the per-metric / per-function vector, whether base and head were different builds, and the self-contained HTML views (the `dev report` dashboard only lays out what the diff computed) |
| `main.rs` | CLI surface; keep commands, flags and help text consistent with behaviour |

## Local rules

- Do not change `cfg.rs` and `joern.rs` as if they were the same definition. They are two
  reported graph families; keep both and keep their scores separate.
- Types come only from `evidence.rs` data checked against DWARF. Never parse a type out of the
  output's C text. An output without valid line mappings is not scored.
- No fixups anywhere: no prelude, no injected declarations, no keyword rewriting, no repair loop,
  no per-tool special case in parsing, scoring or recompilation.
- `report --corpus <corpus-root>` is the complete-denominator path. Do not replace it with a
  denominator derived from result files. Do not add a way around `load_table`'s rejection of
  mixed scorers, conflicting rows or stale recompile side files.
- `build.rs` hashes the SCORING files of `src/`, all of `crates/rust-joern/src`, the manifest
  lines of the scoring crates and their (and their dependencies') Cargo.lock entries into
  `score::SCORER`. The lists are in `scoring_files.rs`; every `src/*.rs` is in exactly one of
  SCORING, RECOMPILE and NON_SCORING, and `build.rs` and `tests/scorer_identity.rs` fail on a
  file in none. If a change affects CFG, GED, Joern, type or source-ground-truth scores, the
  module must be in SCORING. A change to a NON_SCORING file (report, CLI, telemetry, policy,
  sweep) keeps the id, so failed shards of a sweep can be rerun and joined.
- Recompile side files carry `recompile::recompile_id` (`SCORER` plus a hash of the RECOMPILE
  files, `recompile.rs`), the output's `code_sha256` and the toolchain that measured them
  (`recompile::identify`). `load_table` refuses a line without the id, lines of two ids, an id
  of another scorer than the rows, two toolchains for one build (arch, compiler) and a stale
  `code_sha256`; `ci/leaderboard_gate.py` also refuses a line not measured by the build image.
  Regenerate them after changing `recompile.rs` or any SCORING file. A toolchain that cannot
  rebuild a row's build (`ToolchainSource::for_build`) writes a `not_measured` line; it never
  compiles the row with another compiler or target. The permissive C flags are each
  compiler's spelling of one rule (`recompile::permissive_flags`), never a text edit.
- Languages (`language.rs`, `docs/rfc-multilang-corpus.md`): a corpus, its truth artifact and its
  rows have one language; C is the default and is never written, so a C row, a C `targets.json`
  and a C truth header carry no `language` key and are written back byte for byte.
  `score::scorer_of(lang)` is the core id for C and `<core>.<lang>+<hash of that language's files
  and crates>` for another. A file of `src/lang/` is in exactly one language's list in
  `LANG_SCORING` (`scoring_files.rs`), never in SCORING or NON_SCORING, so a language's code
  cannot move the C id; `tests/scorer_identity.rs` fails if it does. Do not add a `match` on
  `Language` in a shared file for a new language: `Language` already lists them all and the
  dispatch calls `lang::<language>::...`. `load_table` refuses a table of two languages, and
  `dataset::targets` refuses a corpus whose language this build has no source reference for
  (`Language::supported`), so a language is never scored by guessing.
- C++ (`lang/cpp*.rs`, RFC D1a/D3-D6): the source side of a row is the preprocessed TU (`.ii`) the
  compiler read, a function is found in it by (file, `DW_AT_decl_line`) through the preprocessor's
  line markers and never by name (`cpp_syntax`), and its graph is `cpp_cfg`'s: the C builder's
  blocks adapted to the C++ grammar, with `try` as its body (handlers are not in the reference),
  `throw` as a path to EXIT, a range-for as a loop, a lambda as opaque and anything without a
  rule (coroutine, SEH, `if constexpr`, statement expression) refused, so the function is not a
  row. `cpp_select` decides which functions are rows (one instance per source function by the
  hash of its own key, project headers admitted). `cpp_cfg::finish` is a copy of `cfg.rs`'s: a
  test requires the same graph on C snippets. Joern's C++ graph is joined by start line and
  name; the recovery metric and recompilation are not defined for C++ and its rows have none.
- `tests/golden/c_rows.jsonl` pins C rows: `dataset::tests::c_rows_are_byte_identical_to_the_golden_ones`
  scores a fixed corpus and compares the serialized rows with the scorer id masked. It was written
  by the commit before the language seam (`FRESHBENCH_WRITE_GOLDEN=<path>`); regenerate it only on
  a change that is meant to change C rows, and say so.
- Keep output deterministic: sorted keys, fixed float formatting, no timestamps. Behaviour must
  not depend on `--jobs` or Rayon scheduling.
- Keep v1 rows readable, but never mix v1 and v2 numbers in one table. Preserve the row JSON
  fields unless a migration is part of the task.
- Preserve public CLI compatibility where possible. A new required flag or renamed JSON field
  needs a reason and updated usage/docs.
- Return errors with context; do not add `unwrap`/`expect` to production paths. A scorer panic
  must cost one row, not the run.

## Telemetry (`sentry` feature)

- `src/telemetry.rs` is compiled into the binary only, never into the library. It is off unless
  the feature is on and `FRESHBENCH_SENTRY=1` and `SENTRY_DSN` are set.
- Its `scrub` function is the last line of defence before an event leaves the process. It
  rebuilds the event from an allowlist (exception type, `location` tag, fingerprint
  `[type, location]`, clean frames, release, environment); every other field is dropped.
  Message, log entry and exception value are templates, never the original text.
- Paths survive only as `crates/...`, `library/...` or `deps/<crate>-<ver>/...`
  (`clean_source_path`); frame function names only for the crates in `FRAME_CRATES`.
- Only panics are reported today, with the panic message never read. Expected validation
  failures must not be reported; infrastructure failure categories are a separate change.

## Tests

- Put unit tests in the module under `#[cfg(test)]`; integration regressions go in
  `tests/decbench_regressions.rs` or a focused file there. Fixtures belong in `tests/fixtures/`.
- Every scoring defect gets a test that fails before the fix. Use `decbench_NNN_*` for defects
  listed in `docs/decbench-compatibility-audit.md`.
- Prefer a small in-memory or temporary-file fixture over a downloaded corpus. Tests must not
  require network access.
- Run from the repository root:

```bash
cargo fmt -p freshbench --check
cargo clippy --locked -p freshbench --all-targets -- -D warnings
cargo test --locked -p freshbench
```

- CI also enforces the Linux-only ELF test:

```bash
cargo test --locked -p freshbench elf_end_to_end -- --nocapture 2>&1 | tee e2e.log
grep -q "cc is gcc = true" e2e.log
```

On macOS `elf_end_to_end` is compiled out; report that gate as not executed, never passed.
There is no Python test suite for this crate. The vendored crate has its own tests; see
`../rust-joern/AGENTS.md`.

## Known traps

- A Cargo warning says the non-root `rust-joern` profile is ignored. It is expected; do not
  "fix" profiles as unrelated cleanup.
- `SCORER` changes when a hashed scoring source changes, so old cached scores must not be reused.
  Rescore instead of forcing a cache hit.
- A missing line mapping, missing variable evidence or missing source definition must remain a
  distinct non-perfect outcome, not a zero-distance score.
- `report` and `gaps` only mean what they say when all tools share the same rows and scorer.
