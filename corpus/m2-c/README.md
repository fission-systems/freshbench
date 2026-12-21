# FreshBench corpus `m2-c`

**Not yet qualified. The rule is proposed, not decided.** `selection/m2-c/rule.json` is
`"status": "proposed"`: it carries a recommendation for every open item below, and
`build/m2_qualify.py plan` refuses to open a qualification window while it is proposed. No build
image has been built for it, no candidate has a verdict, no manifest or truth exists, and nothing is
on Hugging Face. M1 is untouched.

| | |
|---|---|
| corpus id | `m2-c` (a rebuild is `m2-c-r2`, never an edit) |
| rule | [`selection/m2-c/rule.json`](../../selection/m2-c/rule.json) (proposed) |
| candidates | [`selection/m2-c/candidates.json`](../../selection/m2-c/candidates.json): 1,474, ordered and pinned, at the proposed cutoff 2025-10-03 |
| supply | [`selection/m2-c/supply.json`](../../selection/m2-c/supply.json): search counts per licence at four cutoffs (`selection/m2_supply.py`) |
| qualification | `.github/workflows/qualify-m2-c.yml`, `build/m2_qualify.py`, `build/m2_license_osi.py` (`osi-v1`) |
| build image | not built: `build/Dockerfile.c`, built by `.github/workflows/image-c.yml` and pinned as `BUILD_IMAGE_M2C` in `ci/pins.env`; `qualify-m2-c.yml` refuses to run without that digest |
| dataset | `sjkim1127/freshbench-m2-c` (one dataset repository per corpus, M2-D19), at a revision this README will pin |

## What m2-c takes from M1 and from m2-cpp

`docs/rfc-m2-corpus.md` 6.1 gives C **M1's rule and M1's gates** with M2's freshness, relocations
and per-corpus machinery. The qualification is `m2-cpp`'s driver (`build/m2_qualify.py`) with these
rule keys, each absent from `m2-cpp`'s rule so its behaviour is unchanged:

| rule key | m2-c | from |
|---|---|---|
| `candidates.licenses` | M1's OSI ids (27: `selection/enumerate.py`'s set without CDDL-1.0, which GitHub has no `license:` key for) | M1, RFC 6.1 |
| `license_gate: osi-v1` | every licence file of the tree is whole OSI texts of the pinned SPDX list, fail closed (`build/m2_license_osi.py`); copyleft passes and is recorded (`license_record`) | RFC 6.1 ("GPL and LGPL binaries ship with their preprocessed sources") |
| `require_main: false` | no `main` gate; a library's shared objects are binaries | M1 (`ci/qualify_arch.sh` has none) |
| `count: prepare` | the O0 count is `freshbench prepare --count-only`, M1's precheck, with the candidate's submodules and `exclude_fingerprints` left out | M1 |
| `exclude_fingerprints` | `overlap/decbench_token_fingerprints.json` | M1's precheck |
| `relocation_sections` | `.rela.text` on x86_64 and AArch64, `.rel.text` on i686 and ARMv7 (ELF32 relocates with REL) | M2-D9 (a) |
| `status: proposed` | `plan` refuses to open a window | this rule |

The build image is the pinned M1 cross image (`BUILD_IMAGE_CROSS`: the same GCC 16.2.0, Clang
23.1.6, sysroots and `build_project` that built M1) with two of this repository's scripts:
`build/fbcc.py`, whose `FB_C_RELOC_TRUTH=1` (set by the image) gives C the
`-ffunction-sections -Wl,--emit-relocs` C++ always gets and adds `c_reloc_truth=1` to
`--fb-version` (so every `build.json` records it), and `build/fb_postbuild.py`, which now reads the
ELF32 binaries of i686 and ARMv7. Unset, as in every other image, the C path of `fbcc.py` is M1's
(`ci/test_m2_c.py` checks the exact command), and an ELF64 binary's `postbuild.json` is what it
was. A new image, not the M2 language image, because that image's pinned `fbcc` has no switch, a
rebuild of `build/Dockerfile.lang` is the Zig workstream's and would tie m2-c to Go, Rust and Zig
toolchains it does not use, and the switch belongs in the image digest, not in a `docker run` flag.

## Candidates

`selection/enumerate_created.py`, snapshot 2026-12-21T10:09:12Z, at the proposed cutoff. 27 queries,
one per licence, each `language:"C" stars:50..3000 created:>=2025-10-03 fork:false archived:false
template:false size:<=204800 license:<key>` (`selection/m2-c/queries.json` has every query and page;
no response had `incomplete_results`).

| stage | candidates | dropped |
|---|---:|---|
| search results (union of the 27 licences) | 1,496 | |
| the rule re-checked on each result | 1,496 | 0 |
| `selection/exclude.py` | 1,475 | 20 `name`, 1 `owner` |
| M1's 20 repositories | 1,474 | 1 (`HANCORE-linux/OmaQ`, created after the cutoff) |
| pinned to the default branch's head | 1,474 | 0 without a default branch |

By licence: MIT 643, GPL-3.0 438, Apache-2.0 141, GPL-2.0 108, AGPL-3.0 58, BSD-3-Clause 27,
MPL-2.0 12, LGPL-2.1 10, BSD-2-Clause 9, Zlib 8, Unlicense 7, 0BSD 3, ISC 3, LGPL-3.0 3,
BSD-3-Clause-Clear 2, MIT-0 1, BSL-1.0 1. 629 (43 %) are copyleft, so the licence rule decides
much of the supply. One pin is a SHA-256 commit (64 hex digits); `m2_qualify` fetches such a
repository in its own object format.

## Supply at each candidate cutoff (measured 2026-12-21)

`selection/m2_supply.py`, 2026-12-21T10:02:55Z to 10:09:11Z: the enumeration's exact query per
licence with `per_page=1`. No response had `incomplete_results`. `other` (NOASSERTION) is never a
candidate.

| created on or after | M1's OSI ids | of which permissive (the ten of `m2-cpp`) | `license:other` | any licence |
|---|---:|---:|---:|---:|
| 2025-01-01 | 2,011 | 1,208 | 419 | 3,172 |
| 2025-07-01 | 1,668 | 972 | 378 | 2,577 |
| 2025-10-03 | 1,496 | 856 | 358 | 2,297 |
| 2026-01-01 | 1,318 | 720 | 330 | 2,020 |

Per licence (2025-01-01 / 2025-07-01 / 2025-10-03 / 2026-01-01): MIT 897/729/652/564, GPL-3.0
552/477/444/425, Apache-2.0 207/165/145/114, GPL-2.0 137/123/110/97, AGPL-3.0 68/62/58/50,
BSD-3-Clause 45/35/27/21, BSD-2-Clause 18/11/9/8, LGPL-2.1 18/12/10/10, Unlicense 14/12/7/4,
MPL-2.0 13/13/12/12, Zlib 12/9/8/1, LGPL-3.0 8/5/4/2, 0BSD 6/4/3/3, ISC 6/5/3/3,
BSD-3-Clause-Clear 4/2/2/2, BSL-1.0 2/1/1/1, EUPL-1.2 2/2/0/0, MIT-0 1/1/1/1, MulanPSL-2.0 1/0/0/0;
EPL-2.0, EPL-1.0, Artistic-2.0, NCSA, UPL-1.0, OSL-3.0, ECL-2.0 and MS-PL 0 at every cutoff. The
RFC's counts of 2026-12-03 (17 OSI ids, a lower bound) were 1,817, 1,317 and 1,138 at 2025-01-01,
2025-10-03 and 2026-01-01.

**Expected qualifiers (paper estimates).** Two rates, neither measured on m2-c:

* **M1's** (the primary estimate): M1's 20th project is at rank 741 of its candidate list, so 20 in
  742 tried in order, 2.7 % (Wilson 95 %: 1.8-4.1 %). It is the same gates and image, but M1's
  candidates were selected by push date, not creation date, and young repositories may differ.
* **`m2-cpp`'s observed** (a pessimistic cross-check): 9 qualifiers in 907 final verdicts, 1.0 %
  (0.5-1.9 %). Its failures are dominated by gates m2-c does not have (the permissive licence scan,
  320; `no_main`, 235) and by `build_failed` (207), which the `m2-cpp` audit is characterising and
  which uses the same `build_project`; its minimum is 50 functions, m2-c's 300.

| cutoff | supply | at M1's rate | at `m2-cpp`'s rate |
|---|---:|---:|---:|
| 2025-01-01 | 2,011 | 54 (35-83) | 20 (11-38) |
| 2025-07-01 | 1,668 | 45 (29-69) | 17 (9-31) |
| 2025-10-03 | 1,496 | 40 (26-62) | 15 (8-28) |
| 2026-01-01 | 1,318 | 36 (23-54) | 13 (7-25) |

GitHub's `size` does not predict a qualifier: M1's 20 projects have a median of 3,641 KB, the 742
candidates M1 tried 3,640 KB. The m2-c candidates' median is 7,368 KB.

## Decisions for the owner

Each item is proposed, with the recommendation the rule carries. Nothing is dispatched before they
are decided; deciding them sets `"status"` and, for an item that changes the window, a new snapshot.

1. **M2-D4, supply.** (a) 30 projects, a minimum of 300 eligible functions per O0 build, cutoff
   2025-10-03 (about 40 expected at M1's rate, 26 at its lower bound, 15 at `m2-cpp`'s rate); the
   corpus is the first 30 qualifiers in hash order, or every qualifier and the shortfall if the list
   runs out. (b) 40 projects at 2025-01-01 (54 expected; the corpus would not postdate the
   LLM4Decompile releases of 2025). (c) 40 at 2025-10-03 with the minimum lowered to 150 (the yield
   at 150 is unmeasured). (d) Measure first: screen about 300 candidates at 2025-10-03, recording the
   counts, and fix N and the minimum before any full build. **Recommend (a)**, as the RFC does: it
   keeps M1's minimum and the LLM4Decompile cutoff, and every count is recorded in the verdicts, so
   (d)'s evidence exists either way. A shortfall is reported, never filled by hand.
2. **M2-D10, cutoff.** 2025-01-01, 2025-07-01, 2025-10-03 or 2026-01-01 (counts above).
   **Recommend 2025-10-03**, the day after the last LLM4Decompile release #111 lists; the snapshot is
   taken there. Another cutoff needs a new snapshot.
3. **M2-D5, builds.** (a) M1's 48. (b) 24: GCC and Clang at O0, O2 and Os on four architectures.
   (c) 32 with O3. **Recommend (b).** No published table then measures O1, O3 or O2-noinline.
4. **Architectures.** All four of M1's (x86_64, i686, aarch64, armv7), as RFC 6's table gives C, or
   x86_64 and AArch64 as for the other languages. **Recommend all four**: the C corpus is the one
   where i686 and ARMv7 are measured, and M1's gates covered them.
5. **M2-D9, relocations.** (a) `-ffunction-sections -Wl,--emit-relocs` for C, through the image's
   `FB_C_RELOC_TRUTH`. (b) Without `-ffunction-sections`. (c) A truth-only rebuild later.
   **Recommend (a)**, as for C++. It changes code bytes against M1's flags, so m2-c's binaries are not
   M1's builds of the same source.
6. **Licence gate.** (a) M1's rule exactly: the repository's GitHub licence only, no tree scan.
   (b) The OSI gate `osi-v1` (build/m2_license_osi.py, the rule's current value): every licence
   file of the tree, submodules and vendored directories, fail closed; a file passes when it is whole
   texts of OSI licences, headers and exceptions of the SPDX License List pinned in `ci/pins.env`,
   with only copyright lines, titles, licence statements and attribution lines around them; a family
   that is not OSI (SSPL, CC-BY-SA, non-commercial Creative Commons, BUSL, Commons Clause, Elastic,
   PolyForm), an added restriction or an unknown text fails. It replaced the first OSI gate
   (`scan_osi`, which passed a file that named an open family, a GPL text with an added restriction
   included). (c) `m2-cpp`'s permissive gate (843 of the 1,474 candidates).
   **Recommend (b)**: M1 shipped whatever its trees held without reading it, and the corpus
   redistributes sources and binaries; copyleft binaries ship with their source (corpus/AGENTS.md).
   `BSD-3-Clause-Clear` of `candidates.licenses` is not OSI-approved in the pinned SPDX list: its
   text fails the gate.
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

## Qualification

The order of `m2-cpp`'s qualification (`corpus/m2-cpp/README.md`), with the rule keys above: the
licence and creation date re-checked (`license_not_osi`, `created_before_cutoff`), every root commit
on or after the cutoff (`root_commit_before_cutoff`), the clone at the pin with submodules, the
licence gate (`license_scan_failed`, `no_license_text`), then on each of the four architectures the
six builds in the pinned image, offline and confined; both O0 builds with at least 300 eligible
functions by M1's count (`too_few_functions`); every unstripped binary with its relocation section
(`no_rela_text`); the strip verified. One architecture failing a gate decides the candidate. Builds
are named as in M1: `gcc-O0` ... `clang-Os` (x86-64), `<arch>-gcc-O0` ... `<arch>-clang-Os`.

Not a gate, as in `m2-cpp`: M1's check at `prepare` that the same sha256-ordered functions are selected
on every architecture.

## Remaining steps

1. The owner decides the items above; the rule's `status` changes in a reviewed commit.
2. **Image.** Dispatch `image-c.yml` (its smoke builds `build/m2_smoke_c/` at O0 with both compilers
   on all four architectures, checks the relocation section and the strip, before the push); commit
   its digest as `BUILD_IMAGE_M2C` in `ci/pins.env` and its toolchain record here.
3. **Qualification**, one `qualify-m2-c.yml` window at a time (at most 64 candidates: four
   architectures, 256 build jobs); commit each window's `qualification.jsonl` to `selection/m2-c/`
   before the next. It refuses to run beside a sweep, an evaluation or an `m2-cpp` qualification.
4. Assembly, `prepare` (with the M1 fingerprint list), truth, the sample set `m2-c-sample-v1`, this
   directory's files and the upload, as `m2-cpp`'s steps 2-6. C keeps its recompile column (M2-D20
   applies to non-C corpora).
