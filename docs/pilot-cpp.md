# Scoring the C++ pilot

Internal, unpublished. The pilot (`pilot-cpp/` of `sjkim1127/freshbench-v2`, revision
`b295c8dae8b8ccf5c680dba0e06808257f1efa62`) is a raw build; `freshbench pilot prepare` makes it a corpus.
The manifest pin (uncompressed sha256 of `manifest.jsonl.gz`) is
`092c99a35c35a5e2dfae53911ff93870a65572aef72fbea4ab5bddeb3c89e718` (also `corpus/pilot-cpp/digest.txt` of #108 at 74e04bb6). Revision 384aa725 had manifest 0d62d716...; b295c8da changed only the README entry, every data entry is identical, so rows prepared from either are the same..

```bash
freshbench pilot prepare data/pilot-cpp --pin 092c99a3... --out data/cpp-corpus --summary summary.json
freshbench truth build data/cpp-corpus --out data/cpp-truth
freshbench decompile data/cpp-corpus --tool <t> ...        # as for C
freshbench rescore data/cpp-corpus --tool <t> --out rows/<t>.jsonl
freshbench qualify-language data/cpp-corpus --rows rows --tool <t> --language cpp [--min-share F]
freshbench report rows --out site --corpus data/cpp-corpus     # a table of one language
```

`qualify-language` measures the share of the corpus a tool returns code with valid line mappings for (RFC D8).
No threshold is set by the owner, so without `--min-share` it reports `threshold_unset`, and no tool is declared
for `cpp` in `ci/tools.json` (a test fails if one is, until its qualification run is cited).

## Reproducible diagnostic E2E

After downloading the pinned raw pilot and installing a registered tool at its
version in `ci/pins.env`, run (Kuna is an example):

```bash
python3 ci/cpp_pilot_e2e.py --freshbench target/release/freshbench \
  --pilot data/pilot-cpp --out work/cpp-pilot-kuna --tool kuna \
  --build gcc-O0 --adapter adapters/kuna/run
```

Fission has no adapter: `freshbench decompile` runs it through its built-in path, as
`evaluate.yml` does. Build `fission_cli` at `FISSION_SHA` from `ci/pins.env` (`cargo build -p
fission-cli --release --locked`) and pass it and its `utils` directory instead of `--adapter`:

```bash
python3 ci/cpp_pilot_e2e.py --freshbench target/release/freshbench \
  --pilot data/pilot-cpp --out work/cpp-pilot-fission --tool fission \
  --build gcc-O0 --fission-cli fission-bin/fission_cli --resource-root fission-bin/utils
```

The runner refuses Fission with an adapter, and any other tool without one or with Fission's
options (`ci/pilot_tool.py`, shared with the Go runner). Set the adapter's environment as documented by `ci/setup_tool.sh`. The output
directory must not exist. The script verifies the raw pilot pin during prepare,
verifies the resulting truth by rebuilding it, compares live and artifact
rescoring byte for byte, checks the entire selected population and requires at
least one scored row. The qualification has no threshold; the report is a local
diagnostic, not a ranking or a declaration of C++ support. Preserve the logs,
prepare summary, qualification JSON, timing and exact tool version for review.

Once a frozen M2 corpus has its committed metadata and manifest, the manual
`truth.yml` workflow accepts `corpus=m2-cpp` and reads that corpus's dataset,
subtree and revision. A supplied revision is an assertion, not an override.
The build must contain the complete population named in metadata; the workflow
does not publish it. This does not bypass image or candidate qualification.
