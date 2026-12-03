# FreshBench corpus `m2-cpp`

**Not built.** The rule, the candidate list and the qualification pipeline exist; no candidate has a
verdict, nothing was built and nothing is on Hugging Face. Every decision is in
[`docs/rfc-m2-corpus.md`](../../docs/rfc-m2-corpus.md), section 5 (CPP-1 to CPP-9, decided by the owner
on 2026-12-04, as recommended). M1 is untouched.

| | |
|---|---|
| corpus id | `m2-cpp` (a rebuild is `m2-cpp-r2`, never an edit) |
| rule | [`selection/m2-cpp/rule.json`](../../selection/m2-cpp/rule.json) |
| candidates | [`selection/m2-cpp/candidates.json`](../../selection/m2-cpp/candidates.json): 1,152, ordered and pinned |
| qualification | `.github/workflows/qualify-m2-cpp.yml`, `build/m2_qualify.py`, `build/m2_license.py` |
| build image | `build/Dockerfile.lang` on the pinned M1 cross image, checked by `build/m2_smoke/` and pushed by `image-lang.yml`, pinned as `BUILD_IMAGE_LANG` in `ci/pins.env` (**not yet built**) |
| dataset | `sjkim1127/freshbench-m2-cpp` (M2-D19, decided: free plan, one dataset repository for this corpus), at a revision this README will pin |

## Candidates

`selection/enumerate_created.py`, snapshot 2026-12-03T15:33:15Z. Ten queries, one per permissive
licence, each `language:"C++" stars:50..3000 created:>=2026-01-01 fork:false archived:false
template:false size:<=204800 license:<id>` (`selection/m2-cpp/queries.json` has every query and page).

| stage | candidates | dropped |
|---|---:|---|
| search results (union of the ten licences) | 1,162 | |
| the rule re-checked on each result | 1,159 | 2 `size` (GitHub's `size:` qualifier let them through), 1 `language` (null; added after review, see below) |
| `selection/exclude.py` | 1,152 | 6 `name`, 1 `owner` |
| M1's 20 repositories | 1,152 | 0 |
| pinned to the default branch's head | 1,152 | 0 without a default branch |

The ten `total_count`s (MIT 863, Apache-2.0 230, BSD-3-Clause 46, Unlicense 9, BSD-2-Clause 6, BSL-1.0 5,
ISC 3, Zlib 0, 0BSD 0, MIT-0 0) sum to 1,162, the RFC's measured count of 2026-12-03.

The language re-check was added after the snapshot (review of #121): GitHub's `language:` qualifier
returned one repository whose primary language is now null. `enumerate_created.py recheck` applied the
rule to the snapshot's own rows (no API call), dropped it and renumbered; `candidates.json` and
`excluded.json` record it under `rechecks`. No candidate had a verdict.

## Qualification

A candidate qualifies when, in this order (the first failure is its verdict):

1. its licence is one of the ten and its repository was created on or after 2026-01-01 (re-checked);
2. every root commit reachable from the pin was committed on or after 2026-01-01T00:00:00Z
   (`root_commit_before_cutoff`; fetched with `--filter=tree:0`, commits only; `blob:none` is the
   fallback). The verdict records `repo_created_at`, `root_commits`, `root_commit_dates` and
   `root_commit_at`;
3. it clones at the pin with submodules. git may use https only, symlinks are checked out as plain
   files, LFS objects are not fetched;
4. a C++ source outside vendored and test directories defines `main` (`no_main`);
5. the licence gate (`build/m2_license.py`), fail closed (`license_scan_failed`):
   * **which files.** A name whose stem is `LICENSE`, `LICENCE`, `COPYING`, `UNLICENSE`, `NOTICE` or
     `COPYRIGHT`, in any case, followed by a non-letter, `v<digit>` or the end (`COPYING3`, `COPYINGv2`,
     `LICENSE_GPL.txt`, `LICENSE-MIT`, `LICENSE.html`, `COPYING.in`); a name whose stem is a licence id
     (`gpl-3.0.txt`, `LGPL.txt`, `MPL-2.0.txt`, `CC0`); every file under a `LICENSES/` directory of any
     case. Never a programming-language source file: **source files are not scanned, so a GPL header
     inside a vendored `.cpp` passes.** On a review fixture the gate rejects everything the C++ pilot's
     scan rejects (`ci/test_m2_license.py`); it does not read `LicenseManager.cpp`, which the pilot's
     prefix match did;
   * **what each file must be.** Exactly one of the ten permitted licences, by a positive match of the
     whole file against that licence's canonical text (`build/m2_licenses/`). Before matching, case,
     whitespace, curly quotes, dashes, bullets, numbering, comment and Markdown decoration and URL
     schemes are normalised. What may vary is what the SPDX matching guidelines let vary here: copyright
     lines, `All rights reserved`, the licence's title or SPDX line before the text, and bounded name
     slots (the holder in "IN NO EVENT SHALL ... BE LIABLE", at most 100 characters and no operative
     word). Anything else in the file fails: a second licence, an added restriction, unknown prose.
     Apache-2.0 is also accepted as its own boilerplate notice (from its appendix). MIT-0, 0BSD and
     BSD-2-Clause are positive matches, never what is left over;
   * **markers.** Any file naming a non-permissive family by its name, SPDX id or operative phrase
     (GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL, OSL, SSPL, CC-BY-SA, CC-NC, BUSL, Commons Clause, "GNU GPL")
     fails with the family named. A NOTICE or COPYRIGHT file (`NOTICE*`, `COPYRIGHT`, `COPYRIGHT.*`,
     `COPYRIGHT-*`) is attribution, a list of holders or a summary, not licence terms: it fails only on
     a marker, unless it holds a recognisable full licence text (a canonical text of the ten, or Creative
     Commons / CC0 operative text). Then it is a licence text and must be one of the ten, so the rule
     never depends on a file's name: CC0 in a COPYRIGHT file fails as it does in a LICENSE file;
   * at least one licence text: a file other than NOTICE and COPYRIGHT, or one of those holding a full
     licence text (`no_license_text`). Every licence file (regular files only, never a symlink) ships
     with the corpus.

   On 3,037 licence files of a local crates.io cache, 2,792 pass: 2,735 named as one of the ten (1,465
   MIT, 1,147 Apache-2.0) and 57 NOTICE and COPYRIGHT files without a marker (treating COPYRIGHT as
   attribution turned 56 files from fail to pass, all of them COPYRIGHT, and none the other way; reading
   a full licence text in an attribution file as a licence text changed none of the 3,037). The 245
   that fail are licences outside the ten, Apache-2.0 WITH LLVM-exception and licence texts with extra
   prose;
6. on each of x86-64 and AArch64, on the screened tree (the build jobs do not clone again), the six builds
   (`fbcxx-gcc`, `fbcxx-clang` x `O0`, `O2`, `Os`) succeed in the pinned image, offline and confined
   (`--network none`, all capabilities dropped, no privilege gain, the runner's non-root user, 12 GB and
   4,096 processes; `build_failed`, `no_binaries`, `bad_binary_record`, `build_timeout`); both O0 builds
   have at least 50 eligible project-owned source functions, counted by `freshbench pilot count`, the
   selection `prepare` runs (`too_few_functions`); every unstripped binary has `.rela.text`
   (`no_rela_text`); the pinned `llvm-strip` output is verified (`strip_failed`).

Builds are named as in M1: `gcc-O0` ... `clang-Os` (x86-64), `aarch64-gcc-O0` ... `aarch64-clang-Os`.
Every limit is in `rule.json` (`budget_s`, `container`); the build job's worst case fits its timeout.

**Infrastructure failures.** A fetch that fails after retries with backoff, the count, docker itself, a
missing screened tree, a crash or a job that did not finish is an infrastructure failure, not the
candidate's verdict. It is retried in a later window. After `max_infrastructure_attempts` (2, fixed in
`rule.json` before any run) the final verdict is `infrastructure_failed_twice`, so one candidate that
always crashes cannot hold the corpus back, and none is decided by hand. Every attempt is recorded with
its run id.

`decide` walks the candidates in hash order; the corpus is the first 30 qualifiers. If the list runs out
first, the corpus is every qualifier and the shortfall is stated here. Every verdict is kept, including
those after the 30th qualifier. A committed verdict whose index, repository or commit is not the
candidate's is refused, and `plan` refuses a new window while a finished run's results are not committed.

## What is not done

In order; each is its own change, and nothing is dispatched before the owner has been told.

1. **Image.** Run `image-lang.yml` (it builds `build/m2_smoke/` with the qualification's own confined
   `docker run` before pushing), commit its digest as `BUILD_IMAGE_LANG` and its `toolchains.txt` here.
2. **Qualification.** One `qualify-m2-cpp.yml` window at a time; commit each window's
   `qualification.jsonl` to `selection/m2-cpp/` before the next.
3. **Assembly and `prepare`, after the multi-range index (M2-D18, #123) lands.** Assemble the qualifying
   builds (`tree-<index>-<arch>` artifacts) and the licence texts (`screen-<index>`) into the pilot layout
   (`builds/`, `binaries/`, `stripped/`, `preprocessed/`, `projects/`, `sources/` re-fetched at the pin,
   `manifest.jsonl.gz`), then
   `freshbench pilot prepare <m2-cpp> --pin <manifest sha256> --out <corpus> --rule selection/m2-cpp/rule.json`.
   `--rule` (#123) applies `max_rows_per_project_build` (150, CPP-4); without it there is no cap. #123 also
   brings the C++ `ranges_only` counter, so the C++ scorer id moves once.
4. **Truth.** `freshbench truth build <corpus> truth-m2-cpp --manifest corpus/m2-cpp/manifest.jsonl.gz`;
   `truth.yml` reads `m1/` only and needs the corpus parameter. The RE-truth pack (#95) is built from the
   unstripped binaries; no builder for it exists in this repository yet.
5. **Sample set** `m2-cpp-sample-v1` (CPP-8): `sample.rs` hard-codes `m1-sample-v1`; it needs the prefix and
   the one-binary-per-build shape as parameters.
6. **This directory** then holds what CPP-9 lists, in M1's format: `README.md`, `manifest.jsonl.gz`,
   `digest.txt`, `toolchains.txt`, `qualification.jsonl`, `duplicates-x86_64.json`,
   `duplicates-aarch64.json`, `sample.jsonl`. The corpus key (`corpus: m2-cpp` in
   `ci/leaderboard_runs.json`, the gate's population from this manifest, a page per corpus,
   `sweep_plan --corpus`) is separate work (#122); publication also waits for M2-D20 (recompile).
7. **Upload** (the owner), to `sjkim1127/freshbench-m2-cpp`: the `m2-cpp/` subtree, about 8.7 GB and about
   4,100 files (RFC 11.3), with the truth artifact and the RE-truth pack. A repository stays under 100k
   files and a folder under 10k entries. The free plan's storage beyond the first few gigabytes is
   best effort.

**Deadline.** The builds exist only as workflow artifacts: `tree-<index>-<arch>` and `screen-<index>`
expire **90 days after the run that made them** (`src-<index>`, the screened tree, after 7 days; only that
run's build jobs read it). Assembly (step 3) must download every selected project's trees before the
earliest of those runs is 90 days old, and the upload (step 7) must follow; a tree that expired first
means rebuilding that project, which is a new build of the corpus.
