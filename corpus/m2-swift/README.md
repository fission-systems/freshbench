# FreshBench corpus `m2-swift`

**Not yet qualified.** The rule is proposed, not decided
([`docs/rfc-m2-swift.md`](../../docs/rfc-m2-swift.md)). The build images are built and pinned
(2026-12-22); no candidate has a qualification verdict, no manifest or truth exists and nothing is on Hugging Face.
FreshBench cannot score Swift yet: there is no Swift source reference, CFG or eligibility rule (RFC
section 8), so even a frozen `m2-swift` would have no table until that work lands. M1 is untouched.

| | |
|---|---|
| corpus id | `m2-swift` (a rebuild is `m2-swift-r2`, never an edit) |
| rule | [`selection/m2-swift/rule.json`](../../selection/m2-swift/rule.json), `"status": "proposed"` |
| candidates | [`selection/m2-swift/candidates.json`](../../selection/m2-swift/candidates.json) (header) and `candidates.jsonl.gz`: 10,912 in three star bands, ordered; a prefix of each band pinned; no verdicts |
| qualification | `.github/workflows/qualify-m2-swift.yml`, `build/m2_swift.py` (on the shared `build/m2_qualify.py`, #289) |
| build image | `build/Dockerfile.swift` on `swift:6.4.4-noble@sha256:bebbd782deedca01bba833c13bc9c59fdedfe021d6ef297d257e2ea316998a64`, built per architecture by `.github/workflows/image-swift.yml` (run 50988947389, 2026-12-22) and pinned as `BUILD_IMAGE_SWIFT_X86_64` and `BUILD_IMAGE_SWIFT_AARCH64` in `ci/pins.env`; toolchain records in [`toolchains-x86_64.txt`](toolchains-x86_64.txt) and [`toolchains-aarch64.txt`](toolchains-aarch64.txt) |
| dataset | none yet (one dataset repository per corpus, M2-D19) |

## Candidate scope (owner, 2026-12-21)

The owner's second set of decisions of 2026-12-21 (`docs/rfc-m2-corpus.md` revision 4: status,
section 8.0, M2-D22 to M2-D24) applies to this rule:

* **No freshness cutoff and no star cap.** No creation-date or root-commit cutoff; 50 or more stars.
  Creation and root-commit dates are still recorded as metadata; no selection rule and no score
  reads them. The window of SW-D1 (created on or after 2026-01-01, 50-3,000 stars) is superseded.
* **Every OSI-approved licence, copyleft included.** The licence is the one GitHub detected for the
  repository, pinned in the snapshot row (gate `github-osi`, owner, 2026-12-22). It must be one of
  the rule's `candidates.licenses`; `other` (NOASSERTION) is in the snapshot but fails before the
  clone (`license_not_osi`), and a repository with no licence is not a candidate. No licence text is
  read, so a non-OSI licence on vendored code or a dependency is not detected
  (`docs/rfc-m2-corpus.md`, M2-D25).
* **Repositories up to 2 GiB** (`max_size_kb` 2,097,152). Budgets and output caps for large
  repositories are a paper estimate (`large_repository_budgets`, M2-D23), replaced by one measured
  build before the rule is fixed. Its build budget is 4,800 s (5,400 s until 2026-12-22): with the
  manifest, analyses, strips, pack and setup counted, a build job's worst case is then 21,540 s,
  inside a hosted job's 6 hours (21,600 s); at 5,400 s it was 23,340 s, and a long build would have
  been cut by the job's timeout as an unfinished attempt instead of getting `build_timeout`.
* **Popularity strata (M2-D22, decided).** Bands of 50-499, 500-4,999 and 5,000 or more stars,
  recorded at enumeration and pinned in the snapshot. Each band gets an equal share of the 30
  projects (10 each), filled in hash order within the band. A short band is reported and never
  filled from another band.
* **Size strata** (`strata`, `docs/rfc-stratification.md` section 8, PR #281): proposed; S1-S7 are
  not decided, and the size bands are placeholders: no Swift project code bytes are measured.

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
(`selection/m2-swift/queries.jsonl.gz` has every query and page; no slice fell short of its
`total_count`; no response had `incomplete_results`). 13,185 distinct repositories were found.

Per band (measured; "any licence" is every search result that passes every rule check except the
licence; "over 200 MB" counts candidates above the old cap):

| band (stars) | share | any licence | OSI or `other` | after `exclude.py` and M1 | of which `other` | over 200 MB | pinned prefix | pinned |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 50-499 | 10 | 10,690 | 8,631 | 8,595 | 548 | 214 | 1,000 | 1,000 |
| 500-4999 | 10 | 2,263 | 2,111 | 2,102 | 164 | 95 | 1,000 | 1,000 |
| >=5000 | 10 | 226 | 216 | 215 | 17 | 23 | 1,000 | 215 |
| all | 30 | 13,179 | 10,958 | 10,912 | 729 | 332 | | 2,215 |

The licence check dropped 2,185 repositories without a licence, and 27 CC0-1.0, 4 WTFPL, 3
CC-BY-4.0, 2 BSD-4-Clause, 1 CC-BY-SA-4.0, 1 ODbL-1.0 (not OSI-approved); the other rule checks
dropped 4 (4 with no or another primary language); `selection/exclude.py` dropped 46 by name or
owner. Candidates by licence: MIT 7,807, Apache-2.0 1,036, `other` 729, GPL-3.0 710, AGPL-3.0 170,
BSD-3-Clause 145, BSD-2-Clause 88, MPL-2.0 72, Unlicense 50, GPL-2.0 45, ISC 19, LGPL-3.0 17, and 9
other licences.

**Pinning** (proposed, `popularity_strata.pin_prefix`). The first 100 x share candidates of each
band, in hash order within the band, are pinned to their default branch's head at enumeration; a
band shorter than its prefix is pinned whole. A later candidate of a band is reached only by
`enumerate_created.py extend <dir> <band> <to>`, which pins the next ones and records the extension
in the snapshot; nobody chooses which. The files' sha256 are in the rule (`snapshot`) and in the
header (`candidates.json`); `enumerate_created.py verify selection/m2-swift
selection/m2-swift/rule.json` checks the files and every row against the rule.

**Supply is the open question** (RFC section 9.3, measured locally on AArch64 on the superseded
snapshot): of a 1-in-5 sample of its 1,067 candidates (214), 2 qualified and 1 of them passed the
licence gate of the time. That is a yield near 1 % (paper), so a pinned prefix of 1,000 per band
would hold about 10 qualifiers, the band's share; older and more popular packages may build on Linux
more or less often than the sample did (not measured).

## Qualification (proposed)

A candidate qualifies when, in this order (the first failure is its verdict; `build/m2_swift.py`):

1. the repository's licence re-checked against the rule's OSI ids and `other` (`license_not_osi`) and
   its pin (`no_head`), and the root commits fetched with their dates recorded, as the shared screen
   does; no cutoff applies under the open rule (`created_before_cutoff` and
   `root_commit_before_cutoff` only under a rule that has cutoffs);
2. a clone at the pin with submodules (one protocol, no symlinks, no LFS), as `m2-cpp`; a root fetch,
   clone or dependency fetch that runs out of the screen budget is the candidate's `budget_exceeded`
   (M2-D23), one that fails inside it is infrastructure;
3. a `Package.swift` at the root (`no_package_swift`), and the swift-tools-version of the manifest
   SwiftPM would read within [4.0, 6.4.4], what the pinned SwiftPM accepts
   (`swift_tools_version_unsupported`);
4. `Package.resolved`, when present, a pin list (`bad_package_resolved`) of at most 64 pins
   (`too_many_dependencies`), none from a registry (`unsupported_dependency_kind`), each fetchable over
   https (`unsupported_dependency_url`), no identity pinned twice (`bad_package_resolved`); every pin
   fetched at its pinned revision into the screened tree's `deps/` (a failed fetch is `clone_failed`,
   infrastructure), and none with submodules (`unsupported_dependency_submodules`);
5. a licence file in the package (`no_license_text`; its licence files are recorded in
   `license_files`) and in every fetched dependency, through the shared
   `build/m2_qualify.py dependency_licenses` over `deps/`, the checkouts the offline build mirrors
   SwiftPM to (`dependency_license_missing`; each dependency's files, and the licence files under
   `deps/` that are no dependency's, in `dependency_license_record`). No licence file is read; the
   package's licence was decided before the clone, from the snapshot row (`license_not_osi`);
6. on each architecture, natively, offline and confined in the pinned image: SwiftPM evaluates the
   manifest (`manifest_failed`), the root package has an executable product or target
   (`no_executable_product`), and a package with remote dependencies has a `Package.resolved`
   (`no_package_resolved`);
7. the three builds, `-Onone` first: `swift build -c release --only-use-versions-from-resolved-file`
   with the rule's flags (`-g`, `-Onone`/`-O`/`-Osize`, `-use-ld=lld`, `-function-sections`,
   `--emit-relocs`); a pin `Package.resolved` lacks on Linux is `package_resolved_out_of_date`, a
   binary target SwiftPM would download `binary_target`, a failure on an
   Apple-only module `apple_only_framework`, any other `build_failed` (the binary targets, missing
   modules and C headers are recorded);
8. every binary has `.rela.text` (`no_rela_text`) and DWARF (`no_dwarf`, `analysis_failed`); the
   `-Onone` build has at least 50 project functions with code (`too_few_functions`);
9. the strip and its verification (`strip_failed`).

Every verdict records what the gate measured: the manifest file and tools version, the sources by
kind, imports of Apple-only modules (guarded or not), the dependencies, the executables, and per
build the DWARF versions, project functions by kind (closure, witness, thunk, specialisation, async
partial function), `.rela.text` entries and the Swift runtime's linkage.

## The open rule in the code (#289)

`build/m2_swift.py` runs on the shared driver of #289 (`build/m2_qualify.py`):

* every step loads the rule and the snapshot with `rule_and_candidates`: the rule checked
  (`check_rule`: the `github-osi` gate, the strata, the 2 GiB cap) and with its effective budgets
  (`effective_rule`: `large_repository_budgets` in place of `budget_s` and the output caps), the
  open snapshot audited against the rule (`audit_open`, fail closed), and a candidate past its
  band's pinned prefix refused;
* `plan` and `decide` walk the popularity bands (`decide_bands`, `window`): each band in hash order
  up to its share, only within its pinned prefix, a short band reported and never filled from
  another band; Swift's `decide` is the shared `decide_run` with the Swift measurements added;
* the screen has no cutoff under the open rule and records the dates; the package's licence is the one
  GitHub detected, and every fetched dependency needs a licence file. No licence text is read, so
  Apple's `Apache-2.0 WITH Swift-exception` `LICENSE.txt` passes and SW-D8 no longer arises;
* the workflow takes the one `qualify-m2` lock and its `plan` refuses while any qualify-m2-* run is
  in progress; its job timeouts hold the effective budgets (`ci/test_m2_swift.py`).

Not in the code: the size-strata reserve (S1-S7 of `docs/rfc-stratification.md`, not decided).
Nothing is dispatched: the rule is proposed, and `plan` refuses it.

## Before truth exists

Scorer work that must land before `m2-swift` can be prepared (RFC section 8): a Swift
`Language` and source reference (tree-sitter-swift or another parser, pinned), a Swift CFG, the
eligibility of compiler-generated functions (closures, thunks, protocol witnesses, generic
specialisations, async partial functions), and symbol naming through `swift demangle` from the
pinned toolchain. Until then no truth, sample or table exists for this corpus.
