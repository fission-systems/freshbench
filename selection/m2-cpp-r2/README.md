# `m2-cpp-r2` (decided)

`rule.json` here is **decided** (`"status": "decided"`, 2027-01-01): it adopts the recommendations
below (D2, D4 a, D5) following `m2-c`'s decision pattern (no corpus-level size reserve, M2-D23
`large_repository_budgets`, M2-D24 corresponding source). A verdict fixes this rule: a change after
the first one is a new corpus id. It follows the owner's decision of 2026-12-21 (docs/rfc-m2-corpus.md, revision 4): audit
`m2-cpp` first, then fix a new rule, a new corpus id, before any r2 verdict exists. The audit is
[`../m2-cpp/audit-2026-12-21.md`](../m2-cpp/audit-2026-12-21.md); section numbers below (§)
refer to it. `m2-cpp`'s rule and verdicts are not edited. The owner's second set of decisions of
2026-12-21, the candidate scope, applies to this rule as to every open M2 rule: it replaces the
window, the licence policy and the candidate pool of the audit's proposal (below).

Numbers marked *measured* were counted during the audit; *paper* numbers are estimates.

## Differences from `m2-cpp`, each traced to a finding

| # | difference | finding | effect on r1's pool |
|---|---|---|---|
| 1 | `is_license_file` excludes more source and image extensions | §3.3 (1): `legal-debug.ll`, `copyright.png` and others were scanned as licence texts | 9 false failing files removed from 3 candidates (measured) |
| 2 | a comma-separated list of holder names is a holder; a slot may name a list item | §3.3 (2): genuine MIT, BSD and Apache-2.0 texts rejected | 6 candidates no longer `license_scan_failed` (measured) |
| 3 | `Licence` titles are titles | §3.3 (3) | none in r1 (measured) |
| 4 | the screen's git runs without automatic maintenance | §4: a detached `git maintenance` repacked a submodule during `pack_tree` | 2 candidates no longer `infrastructure_error` (measured cause) |
| 5 | the licence artifact keeps files under dot-directories | §3.1: the evidence lacked files the gate had scanned | evidence only; verdicts unchanged |
| 6 | `repository_unavailable`, a candidate verdict, when the API says the repository does not exist (D2) | §4: 88 of 96 `infrastructure_failed_twice` are deleted repositories | 88 verdicts named by their cause instead of an infrastructure failure; none qualifies either way |
| 7 | a second infrastructure attempt at least 24 h after the first (D2) | §4: cuRF's two attempts were about 6 h apart, and it is available now | 1 candidate (measured cause) |
| 8 | `submodule_unavailable`, a candidate verdict, for submodule failures fixed by the pinned tree (D2) | §4: 5 clone failures are deterministic | 5 verdicts named by their cause, after one attempt |
| 9 | GitHub `git@` / `ssh://` submodule URLs fetched over https (D2) | §4: 2 of the 5 fail only on `transport 'ssh' not allowed`; the submodule commit is pinned by the tree, so the transport cannot change the bytes | 2 candidates reach the licence scan (measured cause) |
| 10 | a failed build keeps `build.json` (bounded step tails) in its artifact and a `failure_class` in its verdict (D5) | §5.1: r1 kept no reason for any of 207 build failures | evidence only |
| 11 | ~~added licence templates and concatenated canonical texts (D3)~~ superseded: the licence gate is `github-osi`, which reads no licence text | §3.2, §3.4: permissive texts outside the ten templates | paper: about 7 candidates sole-caused, about 0.3 qualifiers |
| 12 | ~~if the pool runs out before 30 qualifiers, the corpus is every qualifier (D6)~~ superseded: each popularity band is its first 10 qualifiers or, short, every qualifier of the band with its count | §6: the pool is projected to give about 12 (paper) | stop rule only |
| 13 | an ELF file of the candidate's own source tree is not build output (`exclude_prebuilt`, M2-D28) | budget run 51060180970: `build_project` collects every ELF left in the tree, so one committed library without `.rela.text` rejected the project | not measured on r1's pool |
| 14 | C gets the relocation-truth flags too (`c_relocations`, M2-D28), from `BUILD_IMAGE_CPP_R2` | the same run: a C test or a bundled C library linked by `fbcc-<cc>` had no `.rela.text` | not measured on r1's pool |
| 15 | a tree with nothing in its root that `build_project` builds from is `no_build_system` in the screen (`require_build_system`, M2-D29) | the same run: 20 of 64 projects took a job per architecture to say so | verdicts named by their cause; none qualifies either way |
| 16 | a build command is cut by the build budget, as `build_timeout`, not after 1,500 s as `build_failed` (M2-D29) | the same run: `grpc` | not measured on r1's pool |

From the owner's candidate scope (not from the audit): the window (no cutoff, no star cap, every
OSI licence and `other`, 2 GiB), the licence gate `github-osi`, the popularity strata, the size strata
(proposed) and the large-repository budgets (paper estimate). Every other field (gates, `projects`,
arches, compilers, configs, thresholds, budgets, container limits) is r1's; the image has r1's
compilers and packages and a newer wrapper (item 14). Nothing is changed to raise the yield alone: items 6 to 9
rename or correctly retry failures, and the licence-policy items (11) are proposals for the owner,
not fixes.

Items 1 to 5 and 13 to 16 are implemented. Items 6 to 12 need code after the decisions.

## Candidate scope (owner, 2026-12-21)

The owner's second set of decisions of 2026-12-21 (`docs/rfc-m2-corpus.md` revision 4: status,
section 8.0, M2-D22 to M2-D24) applies to this rule:

* **No freshness cutoff and no star cap.** No creation-date or root-commit cutoff; 50 or more stars.
  Creation and root-commit dates are still recorded as metadata; no selection rule and no score
  reads them. r1's cutoff 2026-01-01 (CPP-2), its 3,000-star cap and the re-qualification of r1's
  1,152 candidates (D1) are gone.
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
  not decided, and the size bands are placeholders: no C++ project code bytes are measured.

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
(`selection/m2-cpp-r2/queries.jsonl.gz` has every query and page; no slice fell short of its
`total_count`; no response had `incomplete_results`). 43,181 distinct repositories were found.

Per band (measured; "any licence" is every search result that passes every rule check except the
licence; "over 200 MB" counts candidates above the old cap):

| band (stars) | share | any licence | OSI or `other` | after `exclude.py` and M1 | of which `other` | over 200 MB | pinned prefix | pinned |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 50-499 | 10 | 36,925 | 26,253 | 25,826 | 4,263 | 1,584 | 1,000 | 1,000 |
| 500-4999 | 10 | 5,615 | 4,847 | 4,770 | 961 | 572 | 1,000 | 1,000 |
| >=5000 | 10 | 576 | 547 | 528 | 143 | 134 | 1,000 | 528 |
| all | 30 | 43,116 | 31,647 | 31,124 | 5,367 | 2,290 | | 2,528 |

The licence check dropped 11,272 repositories without a licence, and 138 CC0-1.0, 33 WTFPL, 20
CC-BY-4.0, 20 CC-BY-SA-4.0, 10 BSD-3-Clause-Clear, 4 BSD-4-Clause (not OSI-approved); the other rule
checks dropped 37 (36 with no or another primary language, 1 over the size cap);
`selection/exclude.py` dropped 523 by name or owner. Candidates by licence: MIT 10,780, GPL-3.0
5,387, `other` 5,367, Apache-2.0 3,269, BSD-3-Clause 1,732, GPL-2.0 1,601, AGPL-3.0 512, LGPL-3.0
507, BSD-2-Clause 477, LGPL-2.1 368, BSL-1.0 325, MPL-2.0 267, and 21 other licences.

**Pinning** (proposed, `popularity_strata.pin_prefix`). The first 100 x share candidates of each
band, in hash order within the band, are pinned to their default branch's head at enumeration; a
band shorter than its prefix is pinned whole. A later candidate of a band is reached only by
`enumerate_created.py extend <dir> <band> <to>`, which pins the next ones and records the extension
in the snapshot; nobody chooses which. The files' sha256 are in the rule (`snapshot`) and in the
header (`candidates.json`); `enumerate_created.py verify selection/m2-cpp-r2
selection/m2-cpp-r2/rule.json` checks the files and every row against the rule.

**Expected qualifiers (paper).** The audit projects about 1 % for r1's pool with r2's
code (§6: about 12 of 1,152). At that rate a pinned prefix of 1,000 holds about 10 qualifiers per
band, its share; the build stage, not the licence gate, limits the yield (§5), and larger
repositories may build less often. A band that runs short is extended by a recorded `extend`, never
by choice.

## Owner decisions

**D1. Candidate pool.** *Superseded 2026-12-21 by the candidate scope:* r2 has its own open-rule
snapshot (above), not r1's 1,152 candidates. The search counts the audit measured for options (b)
and (c) are kept in its history.

**D2. Infrastructure handling.** `repository_unavailable` and `submodule_unavailable` as candidate
verdicts (with the API answer and git's message class recorded), a 24 h retry interval, and the
GitHub ssh→https submodule rewrite. Options for the rewrite: allow it (recommended: the bytes are
fixed by the submodule commit in the pinned tree), or treat ssh URLs as `submodule_unavailable`.
Dumb-HTTP submodule servers without shallow fetch: recommended `submodule_unavailable`, not a deep
clone fallback (unbounded size and time).

**D3. Licence policy.** *Superseded 2026-12-21 by the candidate scope:* every OSI-approved licence,
copyleft included. Since 2026-12-22 the licence is the one GitHub detected (`github-osi`,
`docs/rfc-m2-corpus.md` M2-D25); no licence text is read, so the audit's findings for the permissive
gate (§3.2, §3.4) have no gate to act on in r2. They stay as r1's record.

**D4. Build image.** (a) Keep r1's compilers and packages (recommended; since M2-D28 the pin is
`BUILD_IMAGE_CPP_R2`, which differs from r1's image in the wrapper, `fb_postbuild.py`, the builders and the Zig
releases, of which C++ uses the wrapper, `fb_postbuild.py` and `build_project`; its record is `toolchains.txt` here); (b) add a fixed set of C++ development
packages from the same Debian snapshot (Eigen, Boost, fmt, nlohmann-json, OpenCV, …), a new
image digest; (c) allow network fetches during the build (FetchContent, CPM): not recommended,
the fetched code is not pinned by the candidate's commit. In the 26-candidate sample only 3 show
a missing library as the only static signal (§5.1), so (b) would recover little and would favour
projects that use those libraries. Revisit with r2's `failure_class` evidence.

**D5. Build failure evidence.** Keep `build.json` of a failed build in its artifact and a
`failure_class` in the verdict. Recommended: yes. Step tails stay out of `qualification.jsonl`
(untrusted text).

**D6. Pool exhausted before 30.** *Superseded 2026-12-21:* M2-D22's popularity strata decide it.
Each band's share is 10; a band whose candidates run out is every qualifier of the band, published
with its count, and is never filled from another band or by hand.

**Open with the scope** (the rule's `open_decisions`): the pinned prefix (recommended 100 x the
band's share), the size strata S1-S7 of `docs/rfc-stratification.md` and how the size reserve meets
the popularity bands, the large-repository budgets (M2-D23, a paper estimate), and corresponding
source for every project (M2-D24).

## Status before qualification

`qualify-m2-cpp-r2.yml` runs the shared driver on this rule. The driver reads the open rule and the
compressed snapshot and walks the popularity bands (`build/m2_qualify.py`).

Decided 2027-01-01 (following `m2-c`):
* **D2**: `repository_unavailable` (confirmed HTTP 404/451 on two attempts at least
  `infrastructure_retry_after_s: 86400` apart), `submodule_unavailable` (closed `failure_class`),
  24 h retry deferral, and GitHub SSH-to-HTTPS submodule rewrite (`submodule_url_rewrite`) are
  implemented in `build/m2_qualify.py`.
* **D4**: `(a)` keep `BUILD_IMAGE_CPP_R2` pinned in `ci/pins.env`; revisit with r2's `failure_class`
  evidence.
* **D5**: sanitized `build.json` (bounded step tails) is saved to `failed/<build>-build.json` in
  `logs.tgz`, with closed-set `failure_class` in `verdict.json` / `qualification.jsonl` (no step tails).
* **Strata / budgets / corresponding source**: no corpus-level size reserve, M2-D23
  `large_repository_budgets` adopted, M2-D24 corresponding source adopted, `pin_prefix` 100 x share.

## Not in this directory

No `qualification.jsonl` and no `corpus/m2-cpp-r2/`: they come from running `qualify-m2-cpp-r2.yml`.
The candidate snapshot (`candidates.json` and its gzipped JSON lines) is here because the scope
decision asks for it before any verdict.
