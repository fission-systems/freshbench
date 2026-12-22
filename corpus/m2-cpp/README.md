# FreshBench corpus `m2-cpp`

**Build image pinned; corpus not yet qualified.** The M2 language build image was built from
`build/Dockerfile.lang` on the pinned cross image. Its confined O0 smoke passed for GCC and Clang
on x86_64 and AArch64. No candidate has a qualification verdict, no M2 corpus manifest or truth
has been built, and nothing is on Hugging Face. The image and toolchain provenance are recorded in
[`toolchains.txt`](toolchains.txt); the immutable image digest is pinned in `ci/pins.env`. The
candidate order and qualification gates are unchanged. M1 is untouched.

| | |
|---|---|
| corpus id | `m2-cpp` (a rebuild is `m2-cpp-r2`, never an edit) |
| rule | [`selection/m2-cpp/rule.json`](../../selection/m2-cpp/rule.json) |
| candidates | [`selection/m2-cpp/candidates.json`](../../selection/m2-cpp/candidates.json): 1,152, ordered and pinned |
| qualification | `.github/workflows/qualify-m2-cpp.yml`, `build/m2_qualify.py`, `build/m2_license.py` |
| build image | `ghcr.io/fission-systems/freshbench-build-lang@sha256:a6329a7bd3fa2eb82c9851108b0656fb111c24c46adb458214a15fcfcbecc155` (image-lang.yml run 48517710081 at `04d6e313f8a034ade44877b6b843f98ab6854845`; GCC 16.2.0, Clang/LLVM 23.1.6; confined O0 smoke passed; see [`toolchains.txt`](toolchains.txt)) |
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
5. the licence gate (`build/m2_license.py`), fail closed (`license_scan_failed`). Every file is first
   cleared of Unicode format characters (zero-width spaces, soft hyphens, bidi controls), and any word
   that mixes Latin, Cyrillic and Greek letters (a Cyrillic `е` in `License`) fails the file
   (`confusable_text`); Han, Hiragana and Katakana mixed with each other or with Latin
   (`株式会社フィックスターズ`, `Acme株式会社`) are names, and the micro sign (`µSoft`) is read as `u`:
   * **which files.** A name whose stem is `LICENSE`, `LICENCE`, `COPYING`, `UNLICENSE`, `NOTICE`,
     `COPYRIGHT`, `LEGAL` or `EULA`, in any case, followed by a non-letter, `v<digit>` or the end
     (`COPYING3`, `COPYINGv2`, `LICENSE_GPL.txt`, `LICENSE-MIT`, `LICENSE.html`, `COPYING.in`,
     `EULA.txt`); a name whose stem is a licence id (`gpl-3.0.txt`, `LGPL.txt`, `MPL-2.0.txt`, `CC0`,
     `GPL.texi`); every file under a `LICENSES/`, `LICENCES/`, `license/` or `licence/` directory of any
     case. Never a programming-language source file: **source files are not scanned, so a GPL header
     inside a vendored `.cpp` passes.** `PATENTS` and `TERMS*` files are not read. On a review fixture
     the gate rejects everything the C++ pilot's scan rejects (`ci/test_m2_license.py`); it does not read
     `LicenseManager.cpp`, which the pilot's prefix match did;
   * **what each file must be.** Exactly one of the ten permitted licences, by a positive match of the
     whole file against that licence's canonical text (`build/m2_licenses/`). Before matching, case,
     whitespace, curly quotes, dashes, bullets, numbering, comment and Markdown decoration and URL
     schemes are normalised. What may vary is what the SPDX matching guidelines let vary here, and each
     by an allow-list:
     * before the text, copyright lines, the holder lines that continue one, and the licence's title
       and SPDX line. A copyright line is `Copyright (c) <years> <holder>` (or `(c) <holder>`), at most
       160 characters, with an optional `All rights reserved` and "see AUTHORS"; several statements on
       a line each start with their year (`2019 Jane Doe, 2021 John Roe`). The holder must look like a
       name: letters of any script, digits and `.&'-+/_@`, an e-mail address in `<>` or `()`, a URL in
       `()`, a corporate suffix after a comma (`, Inc.`); no other comma, no other parenthesis, no spaced
       dash, no sentence break, no word of `FUNCTION_WORDS`. A holder line continues a copyright line
       only when that line visibly goes on (ends with `,`, `and` or `&`) or when it starts with its own
       year;
     * the name slots of the text (the holder in "IN NO EVENT SHALL ... BE LIABLE", "Neither the name
       of ..."): one of a fixed set of holder phrases taken from the canonical texts and their usual
       variants (`HOLDER_PHRASES`: "the authors or copyright holders", "the copyright holders and
       contributors", "the regents of the university of california", ...), or a holder named on a
       copyright line of the same file, alone or as "<holder> or contributors";
     * Apache-2.0's appendix notice, with one or more copyright lines, or its own placeholders.

     Anything else in the file fails: a second licence, an added restriction, a rider in a name, unknown
     prose. Apache-2.0 is also accepted as its own boilerplate notice. MIT-0, 0BSD and BSD-2-Clause are
     positive matches, never what is left over;
   * **markers.** Any file naming a non-permissive family by its name, SPDX id or operative phrase
     (GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL, OSL, SSPL, CC-BY-SA, CC-NC, BUSL, Commons Clause, Elastic,
     PolyForm; a bare "GPL", "LGPL" or "AGPL" too) fails with the family named;
   * **attribution files.** A NOTICE or COPYRIGHT file (`NOTICE*`, `COPYRIGHT`, `COPYRIGHT.*`,
     `COPYRIGHT-*`) may hold only (an allow-list): copyright lines and the holder lines that continue
     them, `All rights reserved`, `This product includes software developed (at|by) <name> (<url>).`, an
     SPDX line naming one of the ten, and a first line naming the product when a copyright line follows
     it and shares a word with it ("Apache Foo" over "Copyright 2026 The Apache Software Foundation"),
     besides blank and decoration lines. Any other line fails (`attribution_with_terms`). One that
     holds a recognisable full licence text (a canonical text of the ten, or Creative Commons / CC0
     operative text) is a licence text instead and must be one of the ten, so the rule never depends on
     a file's name: CC0 in a COPYRIGHT file fails as it does in a LICENSE file;
   * at least one licence text: a file other than NOTICE and COPYRIGHT, or one of those holding a full
     licence text (`no_license_text`). Every licence file (regular files only, never a symlink) ships
     with the corpus, in its own `license-<index>` artifact.

   On 3,037 licence files of a local crates.io cache, 2,690 pass and 347 fail. Against the gate of
   `ff3aadc`, 1 file goes from fail to pass (a `2022-*` year) and 45 from pass to fail, all of them for
   the holder rules: 22 copyright lines listing holders with commas (`Alice Maz, Marshall Pierce`), 15
   with a parenthesised name or handle (`Myrrlyn (Alexander Payne)`, `(comex)`), and the rest are
   Apache notices whose holder wraps without an open line or carries a handle. The others that fail
   are licences outside the ten, Apache-2.0 WITH LLVM-exception, Rust `COPYRIGHT` summaries made of
   sentences, and licence texts with extra prose;
6. on each of x86-64 and AArch64, on the screened tree (the build jobs do not clone again), the six builds
   (`fbcxx-gcc`, `fbcxx-clang` x `O0`, `O2`, `Os`) succeed in the pinned image, offline and confined
   (`--network none`, all capabilities dropped, no privilege gain, the runner's non-root user, 12 GB and
   4,096 processes; `build_failed`, `no_binaries`, `bad_binary_record`, `build_timeout`); both O0 builds
   have at least 50 eligible project-owned source functions, counted by `freshbench pilot count`, the
   selection `prepare` runs (`too_few_functions`); every unstripped binary has `.rela.text`
   (`no_rela_text`); the pinned `llvm-strip` output is verified (`strip_failed`).

   **Everything a build writes is the candidate's.** Each build gets a fresh directory of its own as
   `/out`, so no build can reach another's; build logs are written outside every mount; the runner never
   writes into a build's `/out` and never follows a link in it. What the runner needs (`build.json`, the
   listed binaries, `tu_log.jsonl`, the regular files of `i/`) is copied into a runner-only snapshot
   with `O_NOFOLLOW` on every path component, at most 2 GiB and 100,000 entries of `i/` per build
   (`output_too_large`), within the build's own time budget (`build_timeout`). The count, `.rela.text`
   and the `tree-<index>-<arch>` artifact read the snapshot, which holds no link. `llvm-strip` reads
   hostile ELFs, so it runs on a fresh copy of the snapshot's binaries, and only regular files come back
   (`stripped/<binary>`, `postbuild.json`). `freshbench` and the other runner tools must live outside
   every mount, or the job stops.

Builds are named as in M1: `gcc-O0` ... `clang-Os` (x86-64), `aarch64-gcc-O0` ... `aarch64-clang-Os`.
Every limit is in `rule.json` (`budget_s`, `container`); the build job's worst case fits its timeout.

**Infrastructure failures.** A fetch that fails after retries with backoff, the count, docker itself, a
missing screened tree, a crash or a job that did not finish is an infrastructure failure, not the
candidate's verdict. It is retried in a later window. After `max_infrastructure_attempts` (2, fixed in
`rule.json` before any run) the final verdict is `infrastructure_failed_twice`, so one candidate that
always crashes cannot hold the corpus back, and none is decided by hand. Every attempt is recorded with
its run id.

`decide` reads only `screen-<index>/screen.json` and `build-<index>-<arch>/verdict.json` of the
window's candidates, at those fixed paths. A record there that cannot be read or is not the one its
path promises (another candidate, commit, run or architecture) is an `infrastructure_error` attempt, not
a crash. It walks the candidates in hash order; the corpus is the first 30 qualifiers. If the list runs out
first, the corpus is every qualifier and the shortfall is stated here. Every verdict is kept, including
those after the 30th qualifier. A committed verdict whose index, repository or commit is not the
candidate's is refused, and `plan` refuses a new window while a finished run's results are not committed.

## Reproducing r1's verdicts

r1's verdicts reproduce at commit `60c4a1d` (`60c4a1d13020856d1a89d9ab6c0f6add07017a4d`), the first
parent of the merge of #278 (`c640e45`). There, `build/m2_qualify.py` and `build/m2_license.py` are
the code every r1 window ran: both were last changed on 2026-12-04, and the thirteen windows ran
from 2026-12-11 to 2026-12-15. Since then the screen and `m2_license.scan` were changed in place:
#278 added the m2-c keys to the screen, #280 fixed the false rejections the audit found
(`selection/m2-cpp/audit-2026-12-21.md`) and #286 added a licence gate beside CPP-7's (replaced by `github-osi` on 2026-12-22). On a
later commit, a screen of an r1 candidate can therefore give a different verdict than the one
committed in `selection/m2-cpp/qualification.jsonl`. The committed verdicts stay final; to re-run an
r1 screen, check out `60c4a1d`.

What later commits keep for r1: its rule has no `license_gate`, so the screen still takes CPP-7's
gate (`cpp7`), and it has no `popularity_strata`, so `plan` and `decide` give byte for byte the
window, decision and `qualification.jsonl` they gave before the candidate scope of 2026-12-21
(`ci/test_m2_qualify_open.py` checks both on the committed files).

## Remaining steps

The image is built and pinned. The remaining steps are in order; each is its own change. Commit and review each qualification window's evidence before starting the next.

1. **Qualification.** One `qualify-m2-cpp.yml` window at a time; commit each window's
   `qualification.jsonl` to `selection/m2-cpp/` before the next.
2. **Assembly and `prepare`** (the multi-range index, M2-D18, is on main since #123). Assemble the qualifying
   builds (`tree-<index>-<arch>`: `snap.tar.zst`, the runner's snapshots) and the licence texts
   (`license-<index>`) into the pilot layout. The archives hold no link, and assembly must still extract
   them refusing any link member and any path outside the destination (Python's `tarfile` `data`
   filter, plus an explicit check that no member is a link). The layout is `builds/`, `binaries/`,
   `stripped/`, `preprocessed/`, `projects/`, `sources/` re-fetched at the pin, and `manifest.jsonl.gz`;
   then
   `freshbench pilot prepare <m2-cpp> --pin <manifest sha256> --out <corpus> --rule selection/m2-cpp/rule.json`.
   `prepare --rule` and the 150-row cap are available on main since #123: `--rule` applies
   `max_rows_per_project_build` (150, CPP-4); without it there is no cap. #123 also brought the C++
   `ranges_only` counter, so the C++ scorer id moved once.
3. **Truth.** `freshbench truth build <corpus> truth-m2-cpp --manifest corpus/m2-cpp/manifest.jsonl.gz`;
   `truth.yml` reads `m1/` only and needs the corpus parameter. The RE-truth pack (#95) is built from the
   unstripped binaries; no builder for it exists in this repository yet.
4. **Sample set** `m2-cpp-sample-v1` (CPP-8): `freshbench sample generate` picks the rule from the truth's
   language, so a C++ corpus gets `m2-cpp-sample-v1` (its prefix, C++ source CFG size bands; see
   [`docs/sample-set.md`](../../docs/sample-set.md#rules-per-corpus)). Run it on the built corpus with its
   manifest and the two `duplicates-<arch>.json`, and pin the output as `corpus/m2-cpp/sample.jsonl`.
5. **This directory** then holds what CPP-9 lists, in M1's format: `README.md`, `manifest.jsonl.gz`,
   `digest.txt`, `toolchains.txt`, `qualification.jsonl`, `duplicates-x86_64.json`,
   `duplicates-aarch64.json`, `sample.jsonl`. The corpus key (`corpus: m2-cpp` in
   `ci/leaderboard_runs.json`, the gate's population from this manifest, a page per corpus,
   `sweep_plan --corpus`) is separate work (#122); publication also waits for M2-D20 (recompile).
6. **Upload** (the owner), to `sjkim1127/freshbench-m2-cpp`: the `m2-cpp/` subtree, about 8.7 GB and about
   4,100 files (RFC 11.3), with the truth artifact and the RE-truth pack. A repository stays under 100k
   files and a folder under 10k entries. The free plan's storage beyond the first few gigabytes is
   best effort.

**Deadline.** The builds exist only as workflow artifacts: `tree-<index>-<arch>`, `screen-<index>` and
`license-<index>` expire **90 days after the run that made them** (`src-<index>`, the screened tree, after 7 days; only that
run's build jobs read it). Assembly (step 3) must download every selected project's trees before the
earliest of those runs is 90 days old, and the upload (step 7) must follow; a tree that expired first
means rebuilding that project, which is a new build of the corpus.
