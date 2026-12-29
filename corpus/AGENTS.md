# AGENTS.md — `corpus/`

Root `AGENTS.md` applies. This directory pins corpus identity; it does not hold corpus bytes.

## What is committed

`corpus/m1/` contains the M1 manifest (`manifest.jsonl.gz`), its uncompressed digest, duplicate
audits, toolchain/package lists, `README.md` and `corpus.json`.

`corpus/retired.json` lists the retired corpora with the date and the decision (M1 since 2026-12-21).
It is a publication status, not corpus data: a retired corpus keeps every file here and on Hugging
Face, pinned for provenance, and publishes nothing (`ci/corpora.py` `retired`). Retiring a corpus is
a reviewed change of that file; its `corpus.json`, manifest and README are not edited for it.

A frozen corpus is a directory `corpus/<id>/` with a `corpus.json` (M1 is `m1`; `ci/corpora.py`
lists its fields). The gate, the sweep and the pages read the corpus's population, builds, revision,
qualify-arch run, page path and recompile column from it and from the manifest whose uncompressed
sha256 it pins, so a new corpus (for example `m2-cpp`) is added by committing its files, with no
code edit. `corpus.json` restates what the README and the manifest already pin; it is written with
the corpus and, like them, never edited afterwards. The pilots have none: they are not corpora. Binaries, stripped inputs, sources, truth files
and licenses live on Hugging Face at the revision pinned in `corpus/m1/README.md`.

- Do not commit corpus data, result trees, caches or downloads here.
- Do not use Git LFS. Storage is a pinned Hugging Face revision.
- Every manifest entry carries path, size, sha256, kind and provenance (repo, commit and license
  where applicable). Binary entries also record compiler version, target and flags.

## Pilot corpora

`corpus/pilot-cpp/`, `pilot-go/`, `pilot-rust/` pin raw build-only pilots (docs/rfc-multilang-corpus.md, D9 c):
sources, binaries, stripped binaries, build records, licences and a manifest, under `pilot-<lang>/` of the same
Hugging Face dataset at the revision each README names. They are not milestones: no function selection, truth or
score exists for them, nothing is published from them, and they are rebuilt rather than edited. The same
rules apply: never hand-edit a manifest or digest, never add a project by hand, and a rebuild is a new directory
revision with its own README.

## M2 corpora

`corpus/m2-cpp/` is the first M2 corpus (docs/rfc-m2-corpus.md, CPP-9). Until it is built, its README states
what exists and what does not; no manifest, digest or sample is committed before the data they describe.
Each M2 corpus is immutable once published like M1, and a rebuild is a new id (`m2-cpp-r2`).
`corpus/m2-go/` is published (2026-12-25): its `corpus.json`, manifest, clone audits and sample are
immutable. Its `qualification/` certificates (which tools may sweep it) are pinned by sha256 in
`ci/tools.json`; never edit one.
`corpus/m2-c/` is published (2026-12-29): its `corpus.json`, manifest, clone audits and sample are
immutable, and its evaluate jobs take their inputs from the dataset.
`corpus/m2-swift/` is a proposed corpus (docs/rfc-m2-swift.md): its README says what exists; it gets
no `corpus.json` before FreshBench has a Swift source reference (`ci/corpora.py` `LANGUAGES` has no
`swift` until then).
`corpus/m2-zig/` is not yet qualified: its README lists what its rule measures and the scorer work
needed before it can have truth.
`corpus/m2-rust/` likewise states that it is not yet qualified.

**Binaries ship with their source (binding).** The licence gate `github-osi` (`"license_gate"` in the
rule; docs/rfc-m2-corpus.md M2-D25) reads no licence text, so any binary of such a corpus may contain
copyleft code. Before a binary is uploaded to Hugging Face, the corresponding source of its project
must be in the same dataset revision, whatever the project's licence:
the exact screened tree (`src.tar.gz` of the screen, whose sha256 is `tree_sha256`, submodules and
vendored or fetched dependencies included), not a re-fetch at the pin, listed in the manifest with
its sha256 beside the binaries built from it, together with the licence files. A corpus whose
binaries lack it is not published. No packing code implements this yet: the first M2
packing step must, with a test, before an upload. The corpus page also states the gate's limit: a
non-OSI licence on vendored code or on a dependency is not detected.

## Immutability

- A milestone is immutable once published. Changing the revision, build image, selection rule,
  project list, compiler set or function count creates a new milestone; it does not update M1.
- Never edit a manifest, digest, hash table or README table by hand to make a check pass.
- To change a manifest, rebuild it from the verified tree with
  `freshbench manifest build` and its provenance input, then update the digest, README figures
  and any dependent duplicate audits in the same change.
- Never add a project by hand. Corpus membership comes from `selection/` and qualification.

## Duplicate audits

The `duplicates-<arch>.json` files are generated with
`freshbench duplicates <corpus> --arch <arch> --top 1000000` for all four architectures. Do not
hand-edit them.

Any M1-wide score must also be reported with duplicates removed: `report --dedup` with all four
files and `--dedup-level renamed`. A row whose architecture no file covers is an error, not a
silent omission.

## Verification

Download the pinned revision as described in `corpus/m1/README.md`, then:

```bash
cargo build --release --locked -p freshbench
target/release/freshbench manifest verify data/m1 corpus/m1/manifest.jsonl.gz
```

`verify` reports missing files, size or sha256 mismatches, and unlisted files. If the data is not
present, report the check as **Not executed** or **Blocked**; never infer success from the
manifest alone.
