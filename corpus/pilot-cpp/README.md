# FreshBench pilot corpus: C++

**Pilot, unpublished, not a milestone.** Raw build for sizing (docs/rfc-multilang-corpus.md, D9 c). No function selection, truth or scoring exists for it yet. M1 is untouched.

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-v2`](https://huggingface.co/datasets/sjkim1127/freshbench-v2), under `pilot-cpp/` |
| revision | `b295c8dae8b8ccf5c680dba0e06808257f1efa62` (the data files are those first uploaded at `384aa7255921608fcfa44ac1e391d1da92ae2b4c`; the later commit only updated `README.md` and `manifest.jsonl.gz`) |
| manifest | `manifest.jsonl.gz`: 138 files, 288,892,699 bytes; paths relative to `pilot-cpp/` (uncompressed sha256 `092c99a35c35a5e2dfae53911ff93870a65572aef72fbea4ab5bddeb3c89e718`) |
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

## Selection, and what it is not

These pilots were **stopped by hand** and are **not a milestone rule**. A milestone needs a rule fixed in advance (stop condition, minimum and maximum, candidate window); none of these was.

* Candidates are taken strictly in the hash order of `selection/candidates.json.gz`.
* Gates: a clone; a source file defining `main`; no copyleft or non-permissive dependency licence; an offline O0 build; at least 50 distinct project-owned source functions at O0 (in every O0 build); no maximum; a 50 MB repository size cap.
* The C++ run was made before any maximum existed.
* Stop: the loop was killed by hand at index 13, after the second qualified project (318 distinct project-owned functions at gcc-O0 against a target of about 170 per build). The loop's own `want` count was not the stop.
* Verdicts: every verdict that was produced is in `selection/qualification.jsonl`, including candidates tried after the stop point (they are not in the corpus). The candidate in flight when the loop was killed, index 14 (`qicosmos/iguana`), has **no recorded verdict**. Candidates beyond it were never tried.
* Qualification counts for C++ were taken with an earlier analyzer that counted lambdas; the table above uses the final one.
* The licence scan of C++ trees accepted unclassifiable licence texts when this corpus was qualified; the pinned projects pass the stricter, fail-closed scan added afterwards.

## Scope of the build image

M1 is protected by its pinned image digest. `build/Dockerfile.lang` overwrites `/usr/local/bin/fbcc`, and `fbcxx-*` are links to it; if the M1 image were ever rebuilt from this repository's `build/fbcc.py`, an M1 project built with `CXX=fbcxx-*` would pick up the C++ flags added for these pilots (`-std=gnu++17`, `-ffunction-sections`, `-Wl,--emit-relocs`). The C path is unchanged. The sha256 of the scripts baked into the image are in `build/image-scripts.sha256`.

## Fetch and verify

```bash
hf download sjkim1127/freshbench-v2 --repo-type dataset --revision b295c8dae8b8ccf5c680dba0e06808257f1efa62 \
  --include "pilot-cpp/**" --local-dir data
```
then check every file of `data/pilot-cpp` against `manifest.jsonl.gz` (size and sha256; no file may be unlisted). `freshbench manifest verify` was not run on it: that command expects M1's layout.
