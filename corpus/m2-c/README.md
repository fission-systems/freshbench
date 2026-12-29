# FreshBench corpus `m2-c`

**Published 2026-12-29.** The owner decided the rule on 2026-12-26 (`selection/m2-c/rule.json`,
`"status": "decided"`) and amended the band shares on 2026-12-28 (below). 31 qualification windows
(`qualify-m2-c.yml`) gave 1,903 verdicts
([`selection/m2-c/qualification.jsonl`](../../selection/m2-c/qualification.jsonl)).
`prepare-m2-c.yml` run 52445120120 built the corpus. M1 is untouched. A verdict fixes the rule it was
made under: a change after the first one is a new corpus id (the share amendment is the one owner
exception).

| | |
|---|---|
| corpus id | `m2-c` (a rebuild is `m2-c-r2`, never an edit) |
| rule | [`selection/m2-c/rule.json`](../../selection/m2-c/rule.json) (decided) |
| candidates | [`selection/m2-c/candidates.json`](../../selection/m2-c/candidates.json) (header) and `candidates.jsonl.gz`: 20,563 in three star bands, ordered; a prefix of each band pinned |
| qualification | `.github/workflows/qualify-m2-c.yml`, `build/m2_qualify.py` |
| build image | `build/Dockerfile.c`, built by `.github/workflows/image-c.yml` (run 51348774460, 2026-12-23) and pinned as `BUILD_IMAGE_M2C` in `ci/pins.env`; toolchain record in [`toolchains.txt`](toolchains.txt) |
| dataset | one dataset repository for this corpus (M2-D19), [below](#the-published-corpus) |

## The published corpus

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-m2-c`](https://huggingface.co/datasets/sjkim1127/freshbench-m2-c), subtree `m2-c`, revision `ac3d81a820c11bbe03a36c87bfb3a363e3b445ee` |
| manifest | [`manifest.jsonl.gz`](manifest.jsonl.gz), sha256 of the uncompressed manifest `494353d990aea55fec24597901ba27b86c6e10856577ef0141dbc3b6b611b8c4` |
| population | 30 projects; GCC and Clang at O0, O2 and Os on x86-64, i686, AArch64 and ARMv7; 720 truth files; 214,465 targets |
| files | 29,418 manifest entries, 24.3 GB (sources 11.4 GB, binaries 10.6 GB, stripped 1.9 GB) |
| projects by band | 50-499: 4, 500-4999: 13, 5,000 or more: 13 |
| licences | the project licences GitHub detected: MIT 10, GPL-2.0 7, GPL-3.0 5, BSD-3-Clause 3, AGPL-3.0 1, Apache-2.0 1, BSD-2-Clause 1, LGPL-3.0 1, Zlib 1; every project's built source tree is in `corresponding-source/`, its licence files and build scripts in `projects/` (M2-D24) |
| sample | [`sample.jsonl`](sample.jsonl), rule `m2-c-sample-v2`: 1,448 rows, 532 distinct functions, 81 binaries of 20 projects |
| clone audit | [`duplicates-x86_64.json`](duplicates-x86_64.json), [`i686`](duplicates-i686.json), [`aarch64`](duplicates-aarch64.json), [`armv7`](duplicates-armv7.json): no function is `unreadable` |
| sweep split | `unicorn-engine__unicorn` and `sergiomanzur__issd-native` get one job per build (the two largest binaries) |
| sweep inputs | evaluate jobs download the pinned subset from the dataset (`"inputs": "dataset"` in [`corpus.json`](corpus.json)) |

Checked before publication (2026-12-29): `manifest verify` and `truth verify` on the preparation
run's files, 0 problems; after the upload, every manifest entry at the pinned revision has the
manifest's size and content. Two earlier preparation runs gave the same bytes for every file but
`provenance/code-bytes.json`, which they left empty (fixed before this build). The source archives,
licence files and build scripts were committed before any binary.

The dataset is immutable for this id: a rebuild is `m2-c-r2`.

## What m2-c takes from M1 and from m2-cpp

`docs/rfc-m2-corpus.md` 6.1 gives C **M1's rule and M1's gates** with M2's relocations and
per-corpus machinery (M2's freshness cutoff was dropped on 2026-12-21, below). The qualification
is `m2-cpp`'s driver (`build/m2_qualify.py`) with these rule keys, each absent from `m2-cpp`'s rule
so its behaviour is unchanged:

| rule key | m2-c | from |
|---|---|---|
| `candidates.licenses` | every GitHub licence key whose SPDX id is OSI-approved (38) and `other`: decided 2026-12-21; it replaces M1's 27 ids (BSD-3-Clause-Clear, in M1's set, is not OSI-approved) | owner, 2026-12-21 |
| `license_gate: github-osi` | the licence GitHub detected must be one of `candidates.licenses`; `other` (NOASSERTION) fails before the clone; no licence text is read, the licence files are recorded and ship | owner, 2026-12-21 and 2026-12-22 (M2-D25) |
| `require_main: false` | no `main` gate; a library's shared objects are binaries | M1 (`ci/qualify_arch.sh` has none) |
| `count: prepare` | the O0 count is `freshbench prepare --count-only`, M1's precheck, with the candidate's submodules and `exclude_fingerprints` left out | M1 |
| `exclude_fingerprints` | `overlap/decbench_token_fingerprints.json` | M1's precheck |
| `relocation_sections` | `.rela.text` on x86_64 and AArch64, `.rel.text` on i686 and ARMv7 (ELF32 relocates with REL) | M2-D9 (a) |
| `exclude_prebuilt` | an ELF file of the candidate's own source tree is not build output | M2-D28 |
| `require_build_system` | a tree with nothing in its root that `build_project` builds from is `no_build_system` in the screen | M2-D29 |

The build image is the pinned M1 cross image (`BUILD_IMAGE_CROSS`: the same GCC 16.2.0, Clang
23.1.6 and sysroots that built M1) with three of this repository's scripts: `build_project.py`, M1's
builder with `FB_STEP_TIMEOUT` (M2-D29);
`build/fbcc.py`, whose `FB_C_RELOC_TRUTH=1` (set by the image) gives C the
`-ffunction-sections -Wl,--emit-relocs` C++ always gets and adds `c_reloc_truth=1` to
`--fb-version` (so every `build.json` records it), and `build/fb_postbuild.py`, which now reads the
ELF32 binaries of i686 and ARMv7. Unset, as in every other image, the C path of `fbcc.py` is M1's
(`ci/test_m2_c.py` checks the exact command), and an ELF64 binary's `postbuild.json` is what it
was. A new image, not the M2 language image, because that image's pinned `fbcc` has no switch, a
rebuild of `build/Dockerfile.lang` is the Zig workstream's and would tie m2-c to Go, Rust and Zig
toolchains it does not use, and the switch belongs in the image digest, not in a `docker run` flag.

## Candidate scope (owner, 2026-12-21)

The owner's second set of decisions of 2026-12-21 (`docs/rfc-m2-corpus.md` revision 4: status,
section 8.0, M2-D22 to M2-D24) applies to this rule:

* **No freshness cutoff and no star cap.** No creation-date or root-commit cutoff; 50 or more stars.
  Creation and root-commit dates are still recorded as metadata; no selection rule and no score
  reads them. The proposed cutoff 2025-10-03 (M2-D10) and the 3,000-star cap are gone.
* **Every OSI-approved licence, copyleft included.** The licence is the one GitHub detected for the
  repository, pinned in the snapshot row (gate `github-osi`, owner, 2026-12-22). It must be one of
  the rule's `candidates.licenses`; `other` (NOASSERTION) is in the snapshot but fails before the
  clone (`license_not_osi`), and a repository with no licence is not a candidate. No licence text is
  read, so a non-OSI licence on vendored code or a dependency is not detected
  (`docs/rfc-m2-corpus.md`, M2-D25).
* **Repositories up to 2 GiB** (`max_size_kb` 2,097,152). The budgets and output caps of
  `large_repository_budgets` (M2-D23) apply.
* **Popularity strata (M2-D22, decided).** Bands of 50-499, 500-4,999 and 5,000 or more stars,
  recorded at enumeration and pinned in the snapshot. Each band was to get an equal share of the 30
  projects (10 each), filled in hash order within the band, and a short band was never to be filled
  from another band; the share amendment of 2026-12-28 (below) changed this to 4, 13 and 13.
* **Size strata** (`strata`, `docs/rfc-stratification.md`): boundaries of 64, 128 and 512 KiB of
  project code bytes, measured on M1. **No place is reserved for a size band**, so size plays no
  part in which candidate qualifies; the bands only split the results.

**No claim of freshness.** This population includes code that predates the training data of
LLM-based decompilers and code tool developers may have tuned against. Contamination is a
hypothesis, never a measured claim: no report may call these rows fresh, unseen or uncontaminated,
and a difference between popularity bands is not evidence of contamination, because popular projects
also differ in size, style and age. #111's revisit condition (rows newer than every registered
release) is not met by this corpus.

## Candidates

`selection/enumerate_created.py` (`build_open`, the open-rule path) on the proposed rule; snapshot
2026-12-21T14:19:18Z. The search has no licence qualifier: each result's licence is checked against
the rule, so the counts below also give the candidates under any licence. Star ranges and, where
needed, creation-date ranges keep every query inside the search API's 1,000 results
(`selection/m2-c/queries.jsonl.gz` has every query and page; no slice fell short of its
`total_count`; no response had `incomplete_results`). 31,046 distinct repositories were found.

Per band (measured; "any licence" is every search result that passes every rule check except the
licence; "over 200 MB" counts candidates above the old cap):

| band (stars) | share | any licence | OSI or `other` | after `exclude.py` and M1 | of which `other` | over 200 MB | pinned prefix | pinned |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 50-499 | 10 | 26,361 | 17,937 | 16,996 | 3,550 | 843 | 1,000 | 1,000 |
| 500-4999 | 10 | 4,215 | 3,464 | 3,241 | 819 | 285 | 1,000 | 1,000 |
| >=5000 | 10 | 422 | 390 | 326 | 90 | 48 | 1,000 | 326 |
| all | 30 | 30,998 | 21,791 | 20,563 | 4,459 | 1,176 | | 2,326 |

The licence check dropped 8,975 repositories without a licence, and 142 CC0-1.0, 57 WTFPL, 25
CC-BY-SA-4.0, 15 BSD-3-Clause-Clear, 15 CC-BY-4.0, 5 BSD-4-Clause, 1 GFDL-1.3, 1 ODbL-1.0 (not
OSI-approved); the other rule checks dropped 19 (19 with no or another primary language);
`selection/exclude.py` dropped 1,209 by name or owner and M1's list 19. Candidates by licence: MIT
6,007, `other` 4,459, GPL-3.0 3,293, GPL-2.0 2,082, Apache-2.0 1,701, BSD-3-Clause 799, BSD-2-Clause
475, LGPL-2.1 365, AGPL-3.0 298, Unlicense 289, LGPL-3.0 264, ISC 160, and 21 other licences.

**Pinning** (proposed, `popularity_strata.pin_prefix`). The first 100 x share candidates of each
band, in hash order within the band, are pinned to their default branch's head at enumeration; a
band shorter than its prefix is pinned whole. A later candidate of a band is reached only by
`enumerate_created.py extend <dir> <band> <to>`, which pins the next ones and records the extension
in the snapshot; nobody chooses which. The files' sha256 are in the rule (`snapshot`) and in the
header (`candidates.json`); `enumerate_created.py verify selection/m2-c selection/m2-c/rule.json`
checks the files and every row against the rule.

**Measured yield** (run 51357864778, `measure-m2-budgets.yml`, 2026-12-23): of the first 200
candidates in selection order, 89 passed the screen; of the first 64 of those, built on all four
architectures, 7 qualified on all four. Extrapolated, 30 projects need about 600 screened
candidates, well inside the pinned prefixes. This is a paper estimate from one partial measurement,
and no yield is measured per band.

## Decisions (owner, 2026-12-26)

The values are in the rule's `decisions`. A verdict fixes the rule: a change after the first one is
a new corpus id.

| item | decided |
|---|---|
| supply (M2-D4) | 30 projects; 4 from 50-499, 13 from 500-4999, 13 from 5,000 or more (amended 2026-12-28, below; first decided as 10 per band); at least 300 eligible functions in every O0 build |
| architectures | M1's four: x86_64, i686, aarch64, armv7 |
| builds (M2-D5) | GCC and Clang at O0, O2 and Os (24); no table measures O1, O3 or O2-noinline |
| relocations (M2-D9) | `-ffunction-sections -Wl,--emit-relocs`, so these binaries are not M1's builds of the same source |
| licence gate (M2-D25) | `github-osi` |
| `main` gate | none, as M1 |
| row cap | 300 rows per (project, build) |
| M1 overlap | M1's repositories excluded by name, DecBench's token fingerprints from the count |
| infrastructure failures | at most 2 attempts |
| pinned prefix | 100 x the band's share; a shortfall is met by a recorded `extend` |
| size strata | 64 / 128 / 512 KiB, no reserved places, stratified row cap and sample rule v2 |
| budgets (M2-D23) | screen 5,400 s, build 1,800 s, 8 GiB and 400,000 files of output; each at least 1.5 x the measured maximum |
| corresponding source (M2-D24) | every project's source tree, build scripts and licence files, before its binaries |

**Share amendment (owner, 2026-12-28; `share_amendment` in the rule).** After 29 windows the 50-499
band had 4 qualifiers from its whole pinned prefix of 1,000, and the other two bands had their 10
each. The owner judged the hurdle too high and welcomed well-known projects. The 6 places 50-499 had
not filled go to 500-4999 and to 5,000 or more, 3 each, by the same walk in hash order: nobody
chooses a project, no gate changes and every verdict stands. This was decided after verdicts existed,
and the corpus keeps the id `m2-c`, an owner exception to the rule that such a change is a new corpus
id. No tool had been run on any candidate. The popularity bands of this corpus are therefore not
equal, and a report must show each band's project count.

**Required before preparation** (`strata.required_before_preparation`; the rule's own text is from
the day it was decided and is not edited):

* **The stratified row cap for C:** `freshbench prepare --rule selection/m2-c/rule.json`
  (`c_rows.rs`). In each (project, build), each of the six function bands first takes 50 rows (300 / 6)
  in selection-key order, and the places left go to all other rows in that order. The summary
  records the rows per band, and `code-bytes.json` the project code bytes of every binary kept (the
  input of the size bands). It moves no scorer id: the code is outside `prepare.rs`, whose hash is part
  of every language's id, `m2-go`'s included.
* **M1's renamed fingerprints (RFC 8.3):** `--exclude-renamed overlap/m1_renamed_fingerprints.json`,
  applied before the cap; `prepare --rule` refuses this rule without a list
  ([`overlap/README.md`](../../overlap/README.md)). A project qualified with 300 eligible functions may
  keep fewer rows: the qualification's count leaves out DecBench's functions only.
* **Sample rule `m2-c-sample-v2`:** `sample generate --rule` (`docs/sample-set.md`), drawn from the
  prepared corpus.

## Qualification

The order of `m2-cpp`'s qualification (`corpus/m2-cpp/README.md`), with the rule keys above: the
licence re-checked (`license_not_osi`), the root commits fetched and their dates recorded (no cutoff
under the open rule; the code still applies the superseded `created_before_cutoff` and
`root_commit_before_cutoff`, see below), the clone at the pin with submodules, a licence file in the
tree (`no_license_text`), then on each of the four architectures the six builds
in the pinned image, offline and confined; both O0 builds with at least 300 eligible functions by
M1's count (`too_few_functions`); every unstripped binary with its relocation section
(`no_rela_text`); the strip verified. One architecture failing a gate decides the candidate. Builds
are named as in M1: `gcc-O0` ... `clang-Os` (x86-64), `<arch>-gcc-O0` ... `<arch>-clang-Os`.

Not a gate, as in `m2-cpp`: M1's check at `prepare` that the same sha256-ordered functions are selected
on every architecture.

## Preparation

1. **Qualification**, one `qualify-m2-c.yml` window at a time (at most 64 candidates: four
   architectures, 256 build jobs), band by band within each band's pinned prefix, each window's
   `qualification.jsonl` committed to `selection/m2-c/` before the next. Done: 4, 13 and 13
   qualifiers.
2. The three preparation requirements above, with
   [`overlap/m1_renamed_fingerprints.json`](../../overlap/m1_renamed_fingerprints.json) as the list of
   M1's renamed fingerprints.
3. Assembly, `prepare`, truth and the clone audits (`prepare-m2-c.yml`), then the upload, the sample
   set and this directory's files. C keeps its recompile column (M2-D20 applies to non-C corpora);
   `evaluate.yml` does not run recompilation, so a sweep leaves it unmeasured.

No tool qualification applies: language qualification is for languages other than C.
