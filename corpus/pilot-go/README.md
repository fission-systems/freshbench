# FreshBench pilot corpus: Go

**Pilot, unpublished, not a milestone.** Raw build for sizing (docs/rfc-multilang-corpus.md, D9 c). No function selection, truth or scoring exists for it yet. M1 is untouched.

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-v2`](https://huggingface.co/datasets/sjkim1127/freshbench-v2), under `pilot-go/` |
| revision | `b295c8dae8b8ccf5c680dba0e06808257f1efa62` (the data files are those first uploaded at `ea736de06a503ff71b77e60aa81ba85c82b85009`; the later commit only updated `README.md` and `manifest.jsonl.gz`) |
| manifest | `manifest.jsonl.gz`: 102 files, 981,548,900 bytes; paths relative to `pilot-go/` (uncompressed sha256 `a295ece6778ebccb14e230c0eca9a9dea0bd4666bb6a34b9732662c4921e7a77`) |
| build image | the pinned M1 cross image (`ghcr.io/fission-systems/freshbench-build-cross@sha256:83f041f7a522f4012b7fe756a22c26000a424791a29ebac9dcf0af3df3ec3407`) plus `build/Dockerfile.lang`; record in `toolchains.txt` |
| tooling | `build/lang_pilot.py`, `build/lang_assemble.py`, `build/qualify_loop.py`, `build/fb_postbuild.py`, `build/fb_analyze.py`, `selection/enumerate_lang.py` |

## Contents

| kind | files | bytes |
|---|---:|---:|
| analysis | 11 | 175,034 |
| binary | 12 | 390,979,614 |
| build_record | 30 | 18,225 |
| dependency_licenses | 5 | 22,714 |
| doc | 3 | 9,077 |
| license | 8 | 19,064 |
| selection | 4 | 3,742,555 |
| source_archive | 5 | 9,381,048 |
| stripped | 12 | 288,599,904 |
| stripped_no_pclntab | 12 | 288,599,904 |

## Projects

| project | SPDX | commit | candidate index (hash order) |
|---|---|---|---:|
| `jacobbednarz/go-csp-collector` | MIT | `d2b7158775a4` | 4 |
| `xiegeo/modbusone` | BSD-3-Clause | `5085f019fa64` | 5 |
| `imrenagicom/adsctl` | MIT | `c244f0da6536` | 14 |
| `johnmanjiro13/gh-bump` | MIT | `942ef0bab9f4` | 19 |
| `polyaxon/mloperator` | Apache-2.0 | `dec02f6afb13` | 22 |

Every candidate tried, in order, with its verdict, is `qualification.jsonl` (also under `selection/` on Hugging Face). Verdict counts: build_failed 6, qualifies 5, dependency_license 4, too_many_functions 3, too_few_functions 2, no_root_go_mod 2, skipped_size 2.

## Counts (DWARF of the unstripped binaries; report only, not truth, not selection)

| build | binaries | distinct source functions per binary (sum) | distinct across binaries | duplicates across binaries | sites with several instances (instances) |
|---|---:|---:|---:|---:|---:|
| `gc-Nl` | 6 | 748 | 655 | 93 | 5 (26) |
| `gc-default` | 6 | 556 | 489 | 67 | 5 (26) |

`dedup.json` has the per-project split and every other counter; the Hugging Face README explains each column.

## Selection, and what it is not

These pilots were **stopped by hand** and are **not a milestone rule**. A milestone needs a rule fixed in advance (stop condition, minimum and maximum, candidate window); none of these was.

* Candidates are taken strictly in the hash order of `selection/candidates.json.gz`.
* Gates: a clone; a source file defining `main`; no copyleft or non-permissive dependency licence; an offline O0 build; at least 40 distinct project-owned source functions at O0 (in every O0 build); at most 600; a 50 MB repository size cap.
* The maximum was added during this run: the third candidate (`mitaku/andon`) had 1,963 functions, twice the pilot, so a cap was introduced and the run restarted from candidate 0. No earlier verdict was kept.
* Stop: the loop was killed by hand at index 23, once the qualified projects summed to at least 500 distinct functions at gc-Nl (they reached 769). The loop's own `want` count was not the stop.
* Verdicts: every verdict that was produced is in `selection/qualification.jsonl`, including candidates tried after the stop point (they are not in the corpus). The candidate in flight when the loop was killed, index 24 (`google/googet`), has **no recorded verdict**. Candidates beyond it were never tried.

## Scope of the build image

M1 is protected by its pinned image digest. `build/Dockerfile.lang` overwrites `/usr/local/bin/fbcc`, and `fbcxx-*` are links to it; if the M1 image were ever rebuilt from this repository's `build/fbcc.py`, an M1 project built with `CXX=fbcxx-*` would pick up the C++ flags added for these pilots (`-std=gnu++17`, `-ffunction-sections`, `-Wl,--emit-relocs`). The C path is unchanged. The sha256 of the scripts baked into the image are in `build/image-scripts.sha256`.

## Fetch and verify

```bash
hf download sjkim1127/freshbench-v2 --repo-type dataset --revision b295c8dae8b8ccf5c680dba0e06808257f1efa62 \
  --include "pilot-go/**" --local-dir data
```
then check every file of `data/pilot-go` against `manifest.jsonl.gz` (size and sha256; no file may be unlisted). `freshbench manifest verify` was not run on it: that command expects M1's layout.
