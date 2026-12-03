# FreshBench pilot corpus: Go

**Pilot, unpublished, not a milestone.** Raw build for sizing (docs/rfc-multilang-corpus.md, D9 c). No function selection, truth or scoring exists for it yet. M1 is untouched.

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-v2`](https://huggingface.co/datasets/sjkim1127/freshbench-v2), under `pilot-go/` |
| revision | `ea736de06a503ff71b77e60aa81ba85c82b85009` |
| manifest | `manifest.jsonl.gz`: 102 files, 981,547,139 bytes; paths relative to `pilot-go/` (uncompressed sha256 `0bc6b67efd008beb1437ee9cb59a6e29aff3634dec21ff04d73d403b1e1b5205`) |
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

## Fetch and verify

```bash
hf download sjkim1127/freshbench-v2 --repo-type dataset --revision ea736de06a503ff71b77e60aa81ba85c82b85009 \
  --include "pilot-go/**" --local-dir data
```
then check every file of `data/pilot-go` against `manifest.jsonl.gz` (size and sha256; no file may be unlisted). `freshbench manifest verify` was not run on it: that command expects M1's layout.
