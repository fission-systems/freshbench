# `m2-cpp-r2` (proposed)

`rule.json` here is a **proposal** (`"status": "proposed"`). Nothing in it is decided, no
qualification runs from it, and `qualify-m2-cpp.yml` still reads `selection/m2-cpp/rule.json`.
It follows the owner's decision of 2026-12-21 (docs/rfc-m2-corpus.md, revision 4): audit
`m2-cpp` first, then fix a new rule, a new corpus id, before any r2 verdict exists. The audit is
[`../m2-cpp/audit-2026-12-21.md`](../m2-cpp/audit-2026-12-21.md); section numbers below (§)
refer to it. `m2-cpp`'s rule and verdicts are not edited.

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
| 11 | added licence templates and concatenated canonical texts (D3) | §3.2, §3.4: permissive texts outside the ten templates | paper: about 7 candidates sole-caused, about 0.3 qualifiers |
| 12 | if the pool runs out before 30 qualifiers, the corpus is every qualifier, published with its count (D6) | §6: the pool is projected to give about 12 (paper) | stop rule only |

Every other field (window, gates, `projects`, arches, compilers, configs, thresholds, budgets,
container limits, image) is r1's. Nothing is changed to raise the yield alone: items 6 to 9
rename or correctly retry failures, and the licence-policy items (11) are proposals for the owner,
not fixes.

Items 1 to 5 are implemented in this change. Items 6 to 12 need code after the decisions; the
workflow also needs the rule path as an input instead of the fixed `selection/m2-cpp/rule.json`.

## Recommended candidate pool

**Re-qualify all 1,152 candidates of `selection/m2-cpp/candidates.json`, at their pins, with the
r2 code** (the rule as written). Every r2 verdict then comes from r2 code; no r1 verdict is
carried over, so the 915 tried candidates are screened again (about thirteen windows of CI time).
Freshness and contamination are r1's: created on or after 2026-01-01, pinned 2026-12-03.

Projection (paper, §6): about 12 of 30 qualifiers; about 17 even if every licence policy option
in D3 were taken. The build stage, not the licence gate, limits the yield. Widening is therefore
decision D1, not part of the recommended rule.

## Owner decisions

**D1. Candidate pool.**
* (a) The 1,152 r1 candidates at their pins (recommended; the rule as written). Cost: about 12
  qualifiers (paper), so D6 applies.
* (b) A new snapshot, same creation cutoff, star floor 20 instead of 50. Search counts on
  2026-12-21 (measured, before `exclude.py` and the rule re-check): `stars:50..3000` MIT 873,
  Apache-2.0 254; `stars:20..49` MIT 1,132, Apache-2.0 243. Roughly doubles the pool at r1's
  freshness (paper: about 14 more qualifiers at r1's 1.0 %). Costs: every candidate is re-pinned
  to a newer commit; a lower-star population (more personal and short-lived projects; the 88
  deleted repositories of §4 were created in 2026-11 and 2026-12 and had 50+ stars, so the
  spam-wave risk grows); a new enumeration.
* (c) An earlier creation cutoff, e.g. 2025-07-01. `created:2025-07-01..2025-12-31 stars:50..3000`:
  MIT 233, Apache-2.0 86 (measured). Small, and older code is more likely to be in model
  training data and decompiler developers' test sets: a contamination cost (b) does not have.
* Recommendation: (a). If 30 projects is a hard requirement, (b), not (c).

**D2. Infrastructure handling.** `repository_unavailable` and `submodule_unavailable` as candidate
verdicts (with the API answer and git's message class recorded), a 24 h retry interval, and the
GitHub ssh→https submodule rewrite. Options for the rewrite: allow it (recommended: the bytes are
fixed by the submodule commit in the pinned tree), or treat ssh URLs as `submodule_unavailable`.
Dumb-HTTP submodule servers without shallow fetch: recommended `submodule_unavailable`, not a deep
clone fallback (unbounded size and time).

**D3. Licence policy** (RFC CPP-7: every licence text in the tree must be classified as permissive;
fail closed stays in every option). Candidate counts are from the heuristic triage (§3.2), each
with its sole-cause count.
* Add exact-text templates for `Apache-2.0 WITH LLVM-exception` (23 candidates; the exception
  text names GPLv2 and now trips the copyleft marker; `build/lang_pilot.py` already treats
  `LLVM-exception` as permissive), CC0-1.0 (30; 3 sole), NCSA, curl, libpng-2.0,
  BSD-3-Clause-Clear, Unicode-3.0 (18 together). Recommended: yes; each is a fixed text with its
  own template, so classification stays exact.
* Concatenated canonical texts in one file (59; 4 sole): recommended yes, only when every segment
  is a whole canonical text and nothing else is in the file.
* Not recommended, keep failing: Apache-2.0 `NOTICE` prose (70; 17 sole), dual or choice
  statements (permissive-only 50, 6 sole; with a copyleft alternative 84), title lines (97; 9
  sole), parenthetical holders (42; 10 sole; deliberately rejected in #121), DEP-5 (6; 3 sole),
  RTF and HTML (13; 4 sole), public-domain prose (33), SIL OFL-1.1 fonts, Khronos summaries.
  Each is prose or a format the gate cannot classify exactly; accepting it means trusting text
  the gate has not matched.
* Paper effect of the recommended additions: about 7 candidates, about 0.3 qualifiers.

**D4. Build image.** (a) Keep r1's image (recommended); (b) add a fixed set of C++ development
packages from the same Debian snapshot (Eigen, Boost, fmt, nlohmann-json, OpenCV, …), a new
image digest; (c) allow network fetches during the build (FetchContent, CPM): not recommended,
the fetched code is not pinned by the candidate's commit. In the 26-candidate sample only 3 show
a missing library as the only static signal (§5.1), so (b) would recover little and would favour
projects that use those libraries. Revisit with r2's `failure_class` evidence.

**D5. Build failure evidence.** Keep `build.json` of a failed build in its artifact and a
`failure_class` in the verdict. Recommended: yes. Step tails stay out of `qualification.jsonl`
(untrusted text).

**D6. Pool exhausted before 30.** (a) The corpus is every qualifier, published with its count
as fewer than 30 (recommended; nothing added by hand); (b) no corpus until a widened pool (D1 b or
c) reaches 30, which is a new rule.

## Not in this directory

No `candidates.json`, `qualification.jsonl` or `corpus/m2-cpp-r2/`: they come only after the rule
is decided.
