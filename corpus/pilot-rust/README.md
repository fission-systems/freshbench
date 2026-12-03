# FreshBench pilot corpus: Rust

**Pilot, unpublished, not a milestone.** Raw build for sizing (docs/rfc-multilang-corpus.md, D9 c). No function selection, truth or scoring exists for it yet. M1 is untouched.

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-v2`](https://huggingface.co/datasets/sjkim1127/freshbench-v2), under `pilot-rust/` |
| revision | `d11426bd0b0bac73bd218a96ac8f92df28ea28fc` |
| manifest | `manifest.jsonl.gz`: 62 files, 2,560,113,961 bytes; paths relative to `pilot-rust/` (uncompressed sha256 `aa6f4daca3097ba70f012b05705b5852ba475af82392f3c90e5b740792f4bc1f`) |
| build image | the pinned M1 cross image (`ghcr.io/fission-systems/freshbench-build-cross@sha256:83f041f7a522f4012b7fe756a22c26000a424791a29ebac9dcf0af3df3ec3407`) plus `build/Dockerfile.lang`; record in `toolchains.txt` |
| tooling | `build/lang_pilot.py`, `build/lang_assemble.py`, `build/qualify_loop.py`, `build/fb_postbuild.py`, `build/fb_analyze.py`, `selection/enumerate_lang.py` |

## Contents

| kind | files | bytes |
|---|---:|---:|
| analysis | 7 | 86,000 |
| binary | 12 | 2,395,642,400 |
| build_record | 18 | 43,414 |
| dependency_licenses | 2 | 41,235 |
| doc | 3 | 9,139 |
| license | 2 | 2,143 |
| selection | 4 | 3,308,412 |
| source_archive | 2 | 55,090,482 |
| stripped | 12 | 105,890,736 |

## Projects

| project | SPDX | commit | candidate index (hash order) |
|---|---|---|---:|
| `tweag/genealogos` | MIT | `9b14cfc1711b` | 24 |
| `linyinfeng/angrr` | MIT | `c5b99175d725` | 77 |

Every candidate tried, in order, with its verdict, is `qualification.jsonl` (also under `selection/` on Hugging Face). Verdict counts: fails_fetch 35, dependency_license 22, skipped_size 13, build_failed 4, no_main 4, bundled_copyleft 3, too_few_functions 3, too_many_functions 2, qualifies 2.

## Counts (DWARF of the unstripped binaries; report only, not truth, not selection)

| build | binaries | distinct source functions per binary (sum) | distinct across binaries | duplicates across binaries | sites with several instances (instances) |
|---|---:|---:|---:|---:|---:|
| `rustc-O0` | 4 | 407 | 360 | 47 | 2 (4) |
| `rustc-O2` | 4 | 138 | 118 | 20 | 2 (4) |
| `rustc-Os` | 4 | 160 | 137 | 23 | 2 (4) |

`dedup.json` has the per-project split and every other counter; the Hugging Face README explains each column.

## Fetch and verify

```bash
hf download sjkim1127/freshbench-v2 --repo-type dataset --revision d11426bd0b0bac73bd218a96ac8f92df28ea28fc \
  --include "pilot-rust/**" --local-dir data
```
then check every file of `data/pilot-rust` against `manifest.jsonl.gz` (size and sha256; no file may be unlisted). `freshbench manifest verify` was not run on it: that command expects M1's layout.
