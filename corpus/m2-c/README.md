# FreshBench corpus `m2-c`

**Not yet qualified. The rule is proposed, not decided.** `selection/m2-c/rule.json` is
`"status": "proposed"`: it carries a recommendation for every open item below, and
`build/m2_qualify.py plan` refuses to open a qualification window while it is proposed. Its build
image is built and pinned (2026-12-22); no candidate has a verdict, no manifest or truth exists, and nothing is
on Hugging Face. M1 is untouched.

| | |
|---|---|
| corpus id | `m2-c` (a rebuild is `m2-c-r2`, never an edit) |
| rule | [`selection/m2-c/rule.json`](../../selection/m2-c/rule.json) (proposed) |
| candidates | [`selection/m2-c/candidates.json`](../../selection/m2-c/candidates.json) (header) and `candidates.jsonl.gz`: 20,563 in three star bands, ordered; a prefix of each band pinned |
| qualification | `.github/workflows/qualify-m2-c.yml`, `build/m2_qualify.py` |
| build image | `build/Dockerfile.c`, built by `.github/workflows/image-c.yml` (run 50988942660, 2026-12-22) and pinned as `BUILD_IMAGE_M2C` in `ci/pins.env`; toolchain record in [`toolchains.txt`](toolchains.txt) |
| dataset | `sjkim1127/freshbench-m2-c` (one dataset repository per corpus, M2-D19), at a revision this README will pin |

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
| `status: proposed` | `plan` refuses to open a window | this rule |

The build image is the pinned M1 cross image (`BUILD_IMAGE_CROSS`: the same GCC 16.2.0, Clang
23.1.6 and sysroots that built M1) with three of this repository's scripts (`build_project.py`, M1's
builder with `FB_STEP_TIMEOUT` (M2-D29), is in the Dockerfile and in the next image, not in the pinned one):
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
* **Repositories up to 2 GiB** (`max_size_kb` 2,097,152). Budgets and output caps for large
  repositories are a paper estimate (`large_repository_budgets`, M2-D23), replaced by one measured
  build before the rule is fixed.
* **Popularity strata (M2-D22, decided).** Bands of 50-499, 500-4,999 and 5,000 or more stars,
  recorded at enumeration and pinned in the snapshot. Each band gets an equal share of the 30
  projects (10 each), filled in hash order within the band. A short band is reported and never
  filled from another band.
* **Size strata** (`strata`, `docs/rfc-stratification.md` section 8, PR #281): proposed; S1-S7 are
  not decided, and the size bands are a paper estimate from M1 (`docs/rfc-stratification.md` 5 and
  6.3), to be replaced by the reference build's project code bytes.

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

**Expected qualifiers (paper estimates).** Two rates, neither measured on m2-c: M1's,
20 in 742 tried in order (2.7 %, Wilson 95 %: 1.8-4.1 %), and `m2-cpp`'s observed 9 in 907 (1.0 %,
0.5-1.9 %), whose failures are dominated by gates m2-c does not have. At those rates a pinned prefix
of 1,000 candidates holds about 27 or about 10 qualifiers, against a share of 10 per band. No yield
is measured for any band, and larger repositories may build less often; a band that runs short of
its prefix is extended by a recorded `extend`, never by choice.

## Decisions for the owner

Each item is proposed, with the recommendation the rule carries. Nothing is dispatched before they
are decided; deciding them sets `"status"` and, for an item that changes the window, a new snapshot.

1. **M2-D4, supply.** The cutoff part is superseded (no cutoff, 2026-12-21). What remains: (a) 30
   projects, 10 per popularity band, and a minimum of 300 eligible functions per O0 build; each band is
   its first 10 qualifiers in hash order, or every qualifier and the shortfall if the band runs out.
   (b) The minimum lowered to 150 (the yield at 150 is unmeasured). (c) Measure first: screen about 300
   candidates, recording the counts, and fix N and the minimum before any full build. **Recommend
   (a)**: it keeps M1's minimum, and every count is recorded in the verdicts, so (c)'s evidence exists
   either way. A shortfall is reported, never filled by hand.
2. **M2-D10, cutoff.** Superseded on 2026-12-21: no cutoff.
3. **M2-D5, builds.** (a) M1's 48. (b) 24: GCC and Clang at O0, O2 and Os on four architectures.
   (c) 32 with O3. **Recommend (b).** No published table then measures O1, O3 or O2-noinline.
4. **Architectures.** All four of M1's (x86_64, i686, aarch64, armv7), as RFC 6's table gives C, or
   x86_64 and AArch64 as for the other languages. **Recommend all four**: the C corpus is the one
   where i686 and ARMv7 are measured, and M1's gates covered them.
5. **M2-D9, relocations.** (a) `-ffunction-sections -Wl,--emit-relocs` for C, through the image's
   `FB_C_RELOC_TRUTH`. (b) Without `-ffunction-sections`. (c) A truth-only rebuild later.
   **Recommend (a)**, as for C++. It changes code bytes against M1's flags, so m2-c's binaries are not
   M1's builds of the same source.
6. **Licence gate.** Decided: every OSI-approved licence, copyleft included (2026-12-21), as GitHub
   detected it (`github-osi`, 2026-12-22, `docs/rfc-m2-corpus.md` M2-D25). It replaced two text gates,
   `scan_osi` and `osi-v1` (#286), before any verdict was made under either. `BSD-3-Clause-Clear` is
   not OSI-approved in the SPDX list the rule names, so its GitHub key `bsd-3-clause-clear` is not in
   `candidates.licenses`. Code vendored in a repository under a non-OSI licence is not detected.
7. **`main` gate.** (a) None, as M1. (b) A C source defining `main` (`require_main`,
   `main_extensions`). **Recommend (a)**: M1 had none, and its projects include libraries (`faragon/libsrt`, `amazon-ion/ion-c`).
8. **Row cap.** 300 rows per (project, build), M1's selection. **Recommend 300.**
9. **Functions M1 already holds.** RFC 6.1 also excludes functions whose renamed fingerprint matches
   M1 or DecBench (8.3). DecBench's token fingerprints are excluded from the count, as in M1; no M1
   fingerprint list exists in the repository, and the token fingerprint is not the renamed one.
   **Recommend** excluding M1's 20 repositories by name now (done) and building an M1 fingerprint list
   at `prepare`, before the corpus's rows are fixed; a project the exclusion drops below 300 then
   fails at `prepare`, as M1's `fails_prepare` did.
10. **Infrastructure failures.** `max_infrastructure_attempts` 2, as `m2-cpp`. **Recommend** taking
    whatever the `m2-cpp` audit's r2 proposal decides, before the first window.
11. **Pinned prefix** (`popularity_strata.pin_prefix`). (a) 100 x the band's share (1,000 per band),
    recommended: at `m2-cpp`'s observed yield that holds about one share of qualifiers, and a shortfall
    is met by a recorded `extend`. (b) 30 x. (c) Pin every candidate (one GraphQL request per 50).
12. **Size strata** (`strata`): S1-S7 of `docs/rfc-stratification.md` (PR #281), and how the size
    reserve meets the popularity bands (recommended: within each band, 20 % of its share).
13. **Large-repository budgets** (M2-D23): the paper estimate in `large_repository_budgets` (screen
    5,400 s, build 1,800 s, 8 GiB and 400,000 files of output), replaced by one measured build of a
    candidate in the top size band before the rule is fixed. Build was 3,000 s in the first proposal;
    with every step of the build job counted that came to 26,520 s, past a hosted job's 6 hours, so
    it was lowered on 2026-12-22 to fit the workflow's 330-minute build timeout (19,320 s). The
    screen job's timeout is 100 minutes for the 5,400 s screen budget.
14. **Corresponding source** (M2-D24, proposed): for every project, whatever its licence, the built
    source tree with its dependencies, the build scripts and every licence file are archived on
    Hugging Face with the corpus; no binary is uploaded before its project's archive.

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

## Before qualification: the open rule

The qualification code predates the scope decision and does not read the open rule yet. Before the
first window:

* the screen (`build/m2_qualify.py`, shared) must read a rule without `created_on_or_after` and
  `root_commit_on_or_after` as having no cutoff, still recording `root_commit_at`, and check the
  repository's licence against the rule's OSI list and `other`;
* `plan` and `decide` must read the compressed snapshot (`enumerate_created.load_open`) and walk the
  popularity bands: each band in hash order up to its share, only within its pinned prefix, with a
  short band reported and never filled from another band;
* the size-strata reserve and the large-repository budgets apply once decided.

Until then nothing is dispatched: the rule is proposed, and the workflow refuses it.

## Remaining steps

1. The owner decides the items above and the qualification code reads the open rule (above); the
   rule's `status` changes in a reviewed commit.
2. **Image.** Done on 2026-12-22: `image-c.yml` run 50988942660 (its smoke built `build/m2_smoke_c/`
   at O0 with both compilers on all four architectures and checked the relocation section and the
   strip before the push); digest in `ci/pins.env`, toolchain record in `toolchains.txt`.
3. **Qualification**, one `qualify-m2-c.yml` window at a time (at most 64 candidates: four
   architectures, 256 build jobs), band by band within each band's pinned prefix; commit each
   window's `qualification.jsonl` to `selection/m2-c/` before the next. It refuses to run beside a sweep, an evaluation or an `m2-cpp` qualification.
4. Assembly, `prepare` (with the M1 fingerprint list), truth, the sample set `m2-c-sample-v1`, this
   directory's files and the upload, as `m2-cpp`'s steps 2-6. C keeps its recompile column (M2-D20
   applies to non-C corpora).
