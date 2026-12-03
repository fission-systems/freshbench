# FreshBench corpus `m2-cpp`

**Not built.** The rule, the candidate list and the qualification pipeline exist; no candidate has a
verdict, nothing was built and nothing is on Hugging Face. Every decision is in
[`docs/rfc-m2-corpus.md`](../../docs/rfc-m2-corpus.md), section 5 (CPP-1 to CPP-9, decided by the owner
on 2026-12-04, as recommended). M1 is untouched.

| | |
|---|---|
| corpus id | `m2-cpp` (a rebuild is `m2-cpp-r2`, never an edit) |
| rule | [`selection/m2-cpp/rule.json`](../../selection/m2-cpp/rule.json) |
| candidates | [`selection/m2-cpp/candidates.json`](../../selection/m2-cpp/candidates.json): 1,153, ordered and pinned |
| qualification | `.github/workflows/qualify-m2-cpp.yml`, `build/m2_qualify.py` |
| build image | `build/Dockerfile.lang` on the pinned M1 cross image, pushed by `image-lang.yml`, pinned as `BUILD_IMAGE_LANG` in `ci/pins.env` (**not yet built**) |
| dataset | to be decided (M2-D19): the `m2-cpp/` subtree of a dataset repository, at a revision this README will pin |

## Candidates

`selection/enumerate_created.py`, snapshot 2026-12-03T15:33:15Z. Ten queries, one per permissive
licence, each `language:"C++" stars:50..3000 created:>=2026-01-01 fork:false archived:false
template:false size:<=204800 license:<id>` (`selection/m2-cpp/queries.json` has every query and page).

| stage | candidates | dropped |
|---|---:|---|
| search results (union of the ten licences) | 1,162 | |
| the rule re-checked on each result | 1,160 | 2 `size` (GitHub's `size:` qualifier let them through) |
| `selection/exclude.py` | 1,153 | 6 `name`, 1 `owner` |
| M1's 20 repositories | 1,153 | 0 |
| pinned to the default branch's head | 1,153 | 0 without a default branch |

The ten `total_count`s (MIT 863, Apache-2.0 230, BSD-3-Clause 46, Unlicense 9, BSD-2-Clause 6, BSL-1.0 5,
ISC 3, Zlib 0, 0BSD 0, MIT-0 0) sum to 1,162, the RFC's measured count of 2026-12-03.

## Qualification

A candidate qualifies when, in this order (the first failure is its verdict):

1. its licence is one of the ten and its repository was created on or after 2026-01-01 (re-checked);
2. every root commit reachable from the pin was committed on or after 2026-01-01T00:00:00Z
   (`root_commit_before_cutoff`; fetched with `--filter=tree:0`, commits only; `blob:none` is the
   fallback). The verdict records `repo_created_at`, `root_commits`, `root_commit_dates` and
   `root_commit_at`;
3. it clones at the pin with submodules (`clone_failed`);
4. a C++ source outside vendored and test directories defines `main` (`no_main`);
5. every licence file of the tree, submodules and vendored directories included, is named as one of
   the ten permitted SPDX ids from its text, fail closed (`license_scan_failed`; a copyleft text, a
   permissive one outside the ten such as CC0-1.0, and an unnamed one all fail). `m2_qualify.classify`
   is the pilot's classifier extended to name Zlib, 0BSD and MIT-0 (which the pilot's cannot), to tell
   MIT-0 from MIT and 0BSD from ISC, to name BSD-4-Clause and BSD-3-Clause-Clear rather than read them
   as BSD-3-Clause, and to read BSL-1.0 before MIT's grant, which it opens with. The whole of every
   licence file is also searched for the operative phrases of the GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL
   and OSL families (their text or standard notice, never a bare "GPL"); any one fails the file whatever
   its first match named it. The pilot's own classifier is unchanged. There must be at least one licence file besides a NOTICE
   (`no_license_text`). A licence file is `LICENSE`, `LICENCE`, `COPYING`,
   `UNLICENSE` or `NOTICE` in any case, alone or with a `-`/`.` suffix (`LICENSE-MIT`, `LICENSE.APACHE`,
   `LICENSE.txt`), or any file under a REUSE `LICENSES/` directory; a file with a source extension never
   is. A NOTICE is an attribution and fails only when it names a copyleft licence. The pilot's scan read
   every file whose name merely starts with `LICENSE`/`COPYING` (`LicenseManager.cpp`) and failed the
   candidate on it; that rejection depended on file naming, not licensing, so it is not reused. Every
   licence file is kept for the corpus;
6. on each of x86-64 and AArch64, the six builds (`fbcxx-gcc`, `fbcxx-clang` x `O0`, `O2`, `Os`) succeed
   offline in the pinned image (`build_failed`, `no_binaries`); both O0 builds of each architecture
   have at least 50 eligible project-owned source functions, counted by `freshbench pilot count`, the
   selection `prepare` runs (`too_few_functions`); every unstripped binary has `.rela.text`
   (`no_rela_text`); the pinned `llvm-strip` output is verified (`strip_failed`).

Builds are named as in M1: `gcc-O0` ... `clang-Os` (x86-64), `aarch64-gcc-O0` ... `aarch64-clang-Os`.
`decide` walks the candidates in hash order; the corpus is the first 30 qualifiers. If the list runs out
first, the corpus is every qualifier and the shortfall is stated here. Every verdict is kept, including
those after the 30th qualifier.

## What is not done

In order; each is its own change, and nothing is dispatched before the owner has been told.

1. **Image.** Run `image-lang.yml`, commit its digest as `BUILD_IMAGE_LANG` and its `toolchains.txt` here.
2. **Qualification.** One `qualify-m2-cpp.yml` window at a time; commit each window's
   `qualification.jsonl` to `selection/m2-cpp/` before the next.
3. **`prepare`, after the multi-range index (M2-D18) lands.** Assemble the qualifying builds
   (`tree-<index>-<arch>` artifacts, 90 days) and the licence texts (`screen-<index>`) into the pilot
   layout (`builds/`, `binaries/`, `stripped/`, `preprocessed/`, `projects/`, `sources/` re-fetched at the
   pin, `manifest.jsonl.gz`), then `freshbench pilot prepare` with the manifest's sha256 pinned. CPP-4's
   150 rows per (project, build) and C++'s `ranges_only` counter (RFC 8.5) come with the M2-D18 change, so
   the C++ scorer id moves once.
4. **Truth.** `freshbench truth build <corpus> truth-m2-cpp --manifest corpus/m2-cpp/manifest.jsonl.gz`;
   `truth.yml` reads `m1/` only and needs the corpus parameter. The RE-truth pack (#95) is built from the
   unstripped binaries; no builder for it exists in this repository yet.
5. **Sample set** `m2-cpp-sample-v1` (CPP-8): `sample.rs` hard-codes `m1-sample-v1`; it needs the prefix and
   the one-binary-per-build shape as parameters.
6. **This directory** then holds what CPP-9 lists, in M1's format: `README.md`, `manifest.jsonl.gz`,
   `digest.txt`, `toolchains.txt`, `qualification.jsonl`, `duplicates-x86_64.json`,
   `duplicates-aarch64.json`, `sample.jsonl`. The corpus key (`corpus: m2-cpp` in
   `ci/leaderboard_runs.json`, the gate's population from this manifest, a page per corpus,
   `sweep_plan --corpus`) is separate work; publication also waits for M2-D20 (recompile).
7. **Upload** (the owner). The `m2-cpp/` subtree, about 8.7 GB and about 4,100 files (RFC 11.3), with the
   truth artifact and the RE-truth pack. A repository stays under 100k files and a folder under 10k
   entries. Free accounts get best-effort storage beyond the first few gigabytes; M2-D19 (a PRO or Team
   plan, one repository per corpus) is not decided.
