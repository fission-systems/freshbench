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
