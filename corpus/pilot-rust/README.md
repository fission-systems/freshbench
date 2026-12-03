# FreshBench pilot corpus: Rust

**Pilot, unpublished, not a milestone.** Raw build for sizing (docs/rfc-multilang-corpus.md, D9 c). No function selection, truth or scoring exists for it yet. M1 is untouched.

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-v2`](https://huggingface.co/datasets/sjkim1127/freshbench-v2), under `pilot-rust/` |
| revision | `b295c8dae8b8ccf5c680dba0e06808257f1efa62` (the data files are those first uploaded at `d11426bd0b0bac73bd218a96ac8f92df28ea28fc`; the later commit only updated `README.md` and `manifest.jsonl.gz`) |
| manifest | `manifest.jsonl.gz`: 62 files, 2,560,115,953 bytes; paths relative to `pilot-rust/` (uncompressed sha256 `88023845ddd6f3169a4e4722838fc68c9ed41bfc0544f456c018ac1af1101a05`) |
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

## Selection, and what it is not

These pilots were **stopped by hand** and are **not a milestone rule**. A milestone needs a rule fixed in advance (stop condition, minimum and maximum, candidate window); none of these was.

* Candidates are taken strictly in the hash order of `selection/candidates.json.gz`.
* Gates: a clone; a source file defining `main`; no copyleft or non-permissive dependency licence; an offline O0 build; at least 30 distinct project-owned source functions at O0 (in every O0 build); at most 400; a 50 MB repository size cap.
* The maximum was in place from the first candidate.
* Stop: the loop was killed by hand at index 87, after the second qualified project (407 distinct functions at rustc-O0 against a target of about 330). The loop's own `want` count was not the stop.
* Verdicts: every verdict that was produced is in `selection/qualification.jsonl`, including candidates tried after the stop point (they are not in the corpus). The candidate in flight when the loop was killed, index 88 (`Cadiac/sanuli`), has **no recorded verdict**. Candidates beyond it were never tried.
* 35 candidates are `fails_fetch`; the verdict kept only the exit status. 31 of them have no committed `Cargo.lock` (checked later on GitHub), which is a project problem (D13). The other 4 (`neiii/bridle`, `GrayJack/janetrs`, `krtab/agnos`, `codersauce/red`) do have one and the cause was **not recorded**: they may be tooling failures. Later runs keep a stderr tail in the verdict.

## Scope of the build image

M1 is protected by its pinned image digest. `build/Dockerfile.lang` overwrites `/usr/local/bin/fbcc`, and `fbcxx-*` are links to it; if the M1 image were ever rebuilt from this repository's `build/fbcc.py`, an M1 project built with `CXX=fbcxx-*` would pick up the C++ flags added for these pilots (`-std=gnu++17`, `-ffunction-sections`, `-Wl,--emit-relocs`). The C path is unchanged. The sha256 of the scripts baked into the image are in `build/image-scripts.sha256`.

## Fetch and verify

```bash
hf download sjkim1127/freshbench-v2 --repo-type dataset --revision b295c8dae8b8ccf5c680dba0e06808257f1efa62 \
  --include "pilot-rust/**" --local-dir data
```
then check every file of `data/pilot-rust` against `manifest.jsonl.gz` (size and sha256; no file may be unlisted). `freshbench manifest verify` was not run on it: that command expects M1's layout.
