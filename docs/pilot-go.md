# Go corpus preparation (diagnostic, RFC D3/D6/D10/D15)

This is the next stage of #158, using the Go source graph and DWARF signature
work in #156/#157. A prepared Go corpus can use the ordinary truth builder,
decompile, rescore and report commands. This is **not** `m2-go` qualification or
permission to put a Go tool on the leaderboard.

## Raw inputs

The published `corpus/pilot-go/` is a raw sizing pilot, **not** an evaluation
population. Its Go 1.27.4 build records predate the input schema; it cannot be
prepared by pretending that all files under a module were compiled. Its
`dependencies.json` is also not the record preparation reads now: that is the
`github-osi` record of `build/m2_qualify_go.py` (`docs/rfc-m2-corpus.md`,
M2-D25 and M2-D30), with `license`, `license_gate`, `license_files` and
`dependency_license_record`. A raw corpus for preparation is therefore built
from screened candidates with the new `build/build_go.py`. Do not edit the
old manifest or the old image-script hashes.

The new builder records per executable the dependency closure and
`go list -deps -compiled -json` compiler-selected Go files, import paths,
module versions/replacements and SHA-256 for the file bytes. Listing and
building use the same configuration, explicit no build tags, vendor-only
modules, CGO disabled, Linux amd64/v1, no network proxy/checksum database,
local toolchain and `-trimpath`. The build does not execute a corpus binary.
The compiler version and flags are recorded; a release qualification still
requires a pinned image digest and a new immutable data revision. The existing
`build/lang_assemble.py` already copies `build.json` and both stripped variants.
An unmodified old pilot is rejected with a compiler-input-schema error.

## Diagnostic preparation and truth

Given a verified raw Go revision with the new schema, an external pin for its
uncompressed manifest, zstd, and tar:

```sh
freshbench pilot prepare-go data/new-pilot-go --pin "$RAW_MANIFEST_SHA256" \
  --out run/prepared --builds gc-Nl,gc-default
freshbench manifest verify run/prepared/corpus run/prepared/manifest.jsonl.gz
freshbench truth build run/prepared/corpus run/truth \
  --manifest run/prepared/manifest.jsonl.gz
freshbench truth verify run/truth --corpus run/prepared/corpus \
  --manifest run/prepared/manifest.jsonl.gz --digest "$TRUTH_DIGEST"
```

The output directory must be new; preparation stages it atomically. Its
manifest pins all the inputs to truth, including the raw manifest provenance,
source/commit/license information, build records, refusal audit and both
stripped variants. The raw files are verified before being read. A candidate
must have a project-owned, compiler-selected file with matching hash, exact
DWARF declaration file and line, exact package/receiver/function name and
unique DIE / entry / symbol identity. Vendored inputs are checked against the
source archive, and their module versions and replacements against the
qualification record, which must name a license file for each. Do not join on
basename, short name or nearby lines. The same source function in two
binaries is represented by the smallest SHA-256 of its binary/entry/DIE identity,
independent of tool output. The audit records every refused code DIE and the
reason; unsupported source forms never become zero-distance rows.

Closures, wrappers, generic instances, generated/line-remapped files, ambiguous
sites and concrete instances without direct declarations are conservatively
refused rather than guessed. This currently includes some inlined functions.
The same Go source builder is called during preparation and live/pinned truth;
ambiguous `panic` bindings remain unsupported. Joern, Go recovery text counts,
aggregate ABI and recompilation are not measured; applicable scalar type
scores follow #157. Source feature counts are diagnostic shape tags only.
The normal decompiler input is the as-built stripped file, with the original
pclntab preserved; the separately pinned `stripped-no-pclntab/` file differs
only by D10's zeroed table and SHT_NULL section type. No unstripped data is
sent to an adapter. The no-pclntab boundary-track mode itself is not enabled
by this PR.

Run the end-to-end diagnostic (the caller installs a registered tool at its
pin, supplying the usual adapter):

```sh
python3 ci/go_pilot_e2e.py --freshbench target/release/freshbench \
  --pilot data/new-pilot-go --pin "$RAW_MANIFEST_SHA256" --out run/e2e \
  --tool kuna --build gc-Nl --adapter python3 adapters/kuna/run
```

Fission has no adapter: `freshbench decompile` runs it through its built-in
path, as `evaluate.yml` does. Build `fission_cli` at `FISSION_SHA` from
`ci/pins.env` (`cargo build -p fission-cli --release --locked`) and pass it and
its `utils` directory instead of `--adapter`:

```sh
python3 ci/go_pilot_e2e.py --freshbench target/release/freshbench \
  --pilot data/new-pilot-go --pin "$RAW_MANIFEST_SHA256" --out run/e2e-fission \
  --tool fission --build gc-Nl --fission-cli fission-bin/fission_cli \
  --resource-root fission-bin/utils
```

The runner refuses Fission with an adapter, and any other tool without one or
with Fission's options, before it creates the output directory. The C++ runner
applies the same rule (`ci/pilot_tool.py`).

It verifies the prepared manifest and deep truth, compares artifact and live
rows byte-for-byte, insists on the selected denominator (including missing
and error rows), and produces a local diagnostic report with no recompile
column. No threshold, registry, publication or M1 changes are made here.
The shared build-name and manifest-kind readers gain Go support; the core
scorer identity changes, so regenerate affected unfrozen truth/cache artifacts
instead of mixing them with old results. M1's files are untouched.

## Types: what the DWARF signature can say (RFC D15)

Type truth is read from DWARF (`dwarf::signatures`). The types metric is applicable only when
`lang::go::types_applicable` holds: every input and the single result are scalar (`Int` of 1, 2,
4 or 8 bytes, `Float` of 4 or 8, `Bool`, `Ptr`), and the unit is a `Go cmd/compile ... regabi`
unit on x86-64 or AArch64. A row that is not applicable has no types score. That is never a
perfect score. `tests/go_dwarf.rs` builds the fixtures under `tests/fixtures/go/` with Go 1.25.5
for linux/amd64 and linux/arm64: `abi.go` in both corpus configurations (`gc-Nl`, `gc-default`),
`signatures.go` in `gc-Nl` only. The fixtures are compiled only, never executed. `test.yml` runs these tests and fails when they are skipped.

| case | DWARF signature | applicable |
|---|---|---|
| `bool`, `byte`, `int16`, `int32`, `int64`, `uint`, `uintptr`, `float32`, `float64` | their widths | yes |
| pointer, `unsafe.Pointer`, map, channel | `Ptr` | yes |
| func value | `Unknown`: its DWARF type is a subroutine type that the reader does not classify | no |
| string, slice, interface, struct, struct receiver | `Struct`: ABIInternal splits these across registers, and that split is not modelled | no |
| `complex64`, `complex128` | `Unknown` | no |
| one result, named or not | the return type. Results never count as inputs (`DW_AT_variable_parameter`) | if scalar |
| two or more results | return `Unknown` | no |
| generic shape instantiation (`f[go.shape.int]`) in `gc-Nl` | `.dict` (`Ptr`) is the first input, as in the ABI | if scalar |
| generic shape instantiation in `gc-default` | return `Unknown`. The dictionary is still the first ABI argument (amd64: `AX`), but the DWARF does not list `.dict`, even when the body reads it. The listed inputs are then off by one position, and no dictionary parameter is invented in its place | no |

The `gc-default` dictionary rule is a change to the shared reader (`dwarf.rs`). It therefore moves
every scorer id, the C id included, as any change to a `SCORING` file does (`scoring_files.rs`).
C and C++ signatures are unchanged. No current Go row can reach the rule: `lang::go` refuses
generic declarations and generic receivers, and a `[go.shape.` symbol never equals a row's expected
name. It is a guard for when shape instances are admitted (`docs/rfc-multilang-corpus.md`). The name
test (`[go.shape.` in the subprogram name) also matches closures inside a shape function
(`f[go.shape.int].func1`), which take no dictionary. Their signatures become not applicable in both
configurations. That fails closed, and closures are not rows.

## Selection rule and qualification

`selection/m2-go/rule.json` is the rule of `m2-go` (status `decided`, 2026-12-24; its `decisions` name
the RFC decision behind each item, docs/rfc-m2-corpus.md 6.2 and 12). It
replaces the earlier proposal (first 20 qualifiers of the first 200 candidates, 40-600 eligible Nl
functions, x86-64 only, `decide.py`): the candidates are `selection/m2-go/candidates.json`,
qualified in hash order within each popularity band by `.github/workflows/qualify-m2-go.yml` and `build/m2_qualify_go.py`,
which refuses to plan a window until the rule is decided. The corpus is published; see
`corpus/m2-go/README.md`. Its Nl gate
counts with `freshbench pilot count-go`, the selection `prepare-go` runs on one build (the same
code, `go_prepare::select_binary`), so the minimum is a minimum on what preparation selects from.
`build_go` builds for arm64 with `FB_GO_ARCH=arm64` (`GOARM64=v8.0`); its default, amd64 with
`GOAMD64=v1`, writes the same record as before. A qualification, frozen corpus assembly and
language tool qualification are separate work; a completed qualification alone publishes nothing.

## Source CFG differential test

`lang::go_cfg` builds the Go reference CFG (RFC D3, D4). It is tested against an independent
oracle, `crates/freshbench/tests/go-cfg-oracle`. The oracle uses `go/parser`, `go/types` and
`golang.org/x/tools/go/cfg` v0.34.0 and is built with Go 1.25.5. `test.yml` builds it and runs
`tests/go_cfg_oracle.rs` on every pull request. The test fails when it is skipped. The oracle is a
test dependency only. Nothing it computes enters a score or the truth.

How the comparison works:

* For each function and literal of `testdata/agree.go`, the oracle writes go/cfg's raw block graph.
  It also writes the `panic` calls that `go/types` resolves to the builtin.
* The raw graph is normalised with `go_cfg::normalize`, the basic-block rule `go_cfg::build` ends
  with. The builder takes the panic sites as its resolved set.
* The two graphs must be **isomorphic** (`ged::isomorphic`). Equal node and edge counts are not
  enough. Three injected builder bugs (`continue` to the loop header instead of the post statement,
  `fallthrough` to the end of the switch, `panic` not ending the path) each fail the test. Two of
  them keep the node and edge counts unchanged.
* A `panic` that a local binding shadows is not resolved by `go/types`, and the builder refuses
  the function (`unresolved panic binding`).

Where the two policies differ, the construct is left out of `agree.go` and covered by golden tests
in `go_cfg.rs`:

| construct | FreshBench reference | go/cfg |
|---|---|---|
| `&&`, `\|\|`, `!` | short-circuit evaluation lowered to branches | one node per condition |
| `range` | a per-iteration advance block on the back edge, like a `for` clause's post statement | none |
| type switch, `select` | one multiway dispatch node | a chain of two-way tests |
| `select {}` | no successor: it blocks forever | the path ends |
| an implicit return at the end of the body | no node: the path goes straight to the exit, as in the C and C++ references | a synthetic `ReturnStmt` block. The oracle does not count that synthetic statement as a node. Every `return` the source writes is counted. |
