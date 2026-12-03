# Scoring the C++ pilot

Internal, unpublished. The pilot (`pilot-cpp/` of `sjkim1127/freshbench-v2`, revision
`384aa7255921608fcfa44ac1e391d1da92ae2b4c`) is a raw build; `freshbench pilot prepare` makes it a corpus.
The manifest pin (uncompressed sha256 of `manifest.jsonl.gz`) is
`0d62d7168f3f53630cacb313b40c9d7fa05e710a82d558dd4ee00ffb8dd0e519` (also `corpus/pilot-cpp/digest.txt` of #108).

```bash
freshbench pilot prepare data/pilot-cpp --pin 0d62d716... --out data/cpp-corpus --summary summary.json
freshbench truth build data/cpp-corpus --out data/cpp-truth
freshbench decompile data/cpp-corpus --tool <t> ...        # as for C
freshbench rescore data/cpp-corpus --tool <t> --out rows/<t>.jsonl
freshbench qualify-language data/cpp-corpus --rows rows --tool <t> --language cpp [--min-share F]
freshbench report rows --out site --corpus data/cpp-corpus     # a table of one language
```

`qualify-language` measures the share of the corpus a tool returns code with valid line mappings for (RFC D8).
No threshold is set by the owner, so without `--min-share` it reports `threshold_unset`, and no tool is declared
for `cpp` in `ci/tools.json` (a test fails if one is, until its qualification run is cited).
