# FreshBench pilot corpus: C++

**Pilot, unpublished, not a milestone.** Raw build for sizing (docs/rfc-multilang-corpus.md, D9 c). No function selection, truth or scoring exists for it yet. M1 is untouched.

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-v2`](https://huggingface.co/datasets/sjkim1127/freshbench-v2), under `pilot-cpp/` |
| revision | `384aa7255921608fcfa44ac1e391d1da92ae2b4c` |
| manifest | `manifest.jsonl.gz`: 138 files, 288,890,768 bytes; paths relative to `pilot-cpp/` (uncompressed sha256 `0d62d7168f3f53630cacb313b40c9d7fa05e710a82d558dd4ee00ffb8dd0e519`) |
| build image | the pinned M1 cross image (`ghcr.io/fission-systems/freshbench-build-cross@sha256:83f041f7a522f4012b7fe756a22c26000a424791a29ebac9dcf0af3df3ec3407`) plus `build/Dockerfile.lang`; record in `toolchains.txt` |
| tooling | `build/lang_pilot.py`, `build/lang_assemble.py`, `build/qualify_loop.py`, `build/fb_postbuild.py`, `build/fb_analyze.py`, `selection/enumerate_lang.py` |

## Contents

| kind | files | bytes |
|---|---:|---:|
| analysis | 13 | 222,731 |
| binary | 24 | 261,721,672 |
| build_record | 48 | 905,276 |
| dependency_licenses | 2 | 909 |
| doc | 3 | 9,268 |
| license | 6 | 17,832 |
| preprocessed_archive | 12 | 8,871,312 |
| selection | 4 | 2,561,354 |
| source_archive | 2 | 286,246 |
| stripped | 24 | 14,294,168 |

## Projects

| project | SPDX | commit | candidate index (hash order) |
|---|---|---|---:|
| `DeanoC/tiny_imageformat` | MIT | `f6ed631d1d4f` | 4 |
| `RichieSams/FiberTaskingLib` | Apache-2.0 | `98493f159280` | 8 |

Every candidate tried, in order, with its verdict, is `qualification.jsonl` (also under `selection/` on Hugging Face). Verdict counts: build_failed 6, no_main 4, qualifies 2, too_few_functions 1, bundled_copyleft 1.

## Counts (DWARF of the unstripped binaries; report only, not truth, not selection)

| build | binaries | distinct source functions per binary (sum) | distinct across binaries | duplicates across binaries | sites with several instances (instances) |
|---|---:|---:|---:|---:|---:|
| `clang-O0` | 4 | 367 | 249 | 118 | 29 (88) |
| `clang-O2` | 4 | 253 | 163 | 90 | 3 (6) |
| `clang-Os` | 4 | 263 | 169 | 94 | 1 (2) |
| `gcc-O0` | 4 | 313 | 195 | 118 | 23 (67) |
| `gcc-O2` | 4 | 232 | 148 | 84 | 7 (19) |
| `gcc-Os` | 4 | 258 | 162 | 96 | 5 (15) |

`dedup.json` has the per-project split and every other counter; the Hugging Face README explains each column.

## Fetch and verify

```bash
hf download sjkim1127/freshbench-v2 --repo-type dataset --revision 384aa7255921608fcfa44ac1e391d1da92ae2b4c \
  --include "pilot-cpp/**" --local-dir data
```
then check every file of `data/pilot-cpp` against `manifest.jsonl.gz` (size and sha256; no file may be unlisted). `freshbench manifest verify` was not run on it: that command expects M1's layout.
