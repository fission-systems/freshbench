# AGENTS.md — `selection/`

Root `AGENTS.md` applies. Selection is fixed before tools run; changing it after seeing results
invalidates the benchmark.

## Policy

- `enumerate.py` defines the candidate rule: GitHub primary language C, 50–3000 stars, pushed
  after the snapshot cutoff, not a fork/archive/template, OSI license, at most 200 MB. Results are
  ordered by `sha256("freshbench-v1/" + full_name.lower())`, not by preference.
- `exclude.py` applies the fixed DecBench and well-known-project name exclusions, including the
  documented substrings. Do not remove an exclusion because a project looks useful or because a
  tool scores well on it.
- `candidates.json` is generated output. Do not hand-edit it; `candidates_raw.json` is ignored by
  Git.
- `m1/m1.json` is the published 20-project list for M1. `m1/qualification.json` records the
  qualification evidence. `corpus100.json` is the candidate order M1 was drawn from; keep it.
- A project enters a corpus only after qualification: both O0 builds have at least 300 eligible
  functions, all builds succeed, and preparation selects the same sha256-ordered functions on
  every architecture. Never hand-pick functions or projects.
- Changing the snapshot, rule, exclusions or project list creates a new milestone. It does not
  silently revise M1.

## New-language pilots

`enumerate_lang.py <C++|Go|Rust>` is `enumerate.py` with the language as a parameter and only permissive
licences (MIT, Apache-2.0, BSD-2/3-Clause, ISC, Zlib, Unlicense, 0BSD, BSL-1.0, MIT-0; RFC D12), snapshot
2026-12-03. The ordering hash is unchanged. `exclude.py` is applied as is. The pilot corpora
(`corpus/pilot-*`) take candidates strictly in that order through `build/qualify_loop.py`; the gates
(clone, a `main`, no copyleft or non-permissive dependency licence, an offline O0 build, at least N and at most
M distinct project-owned functions, a 50 MB size cap) are pilot gates, not the rule of a published milestone, and
every verdict is kept in `selection/qualification.jsonl` of the pilot. The maximum M was added during the Go run
(the third candidate, 1,963 functions, alone was twice the pilot) and the Go run was restarted from the first
candidate; the C++ run had no maximum. Tooling bugs that crashed a verdict (not a project) were fixed and the
affected candidates re-tried in order.

## M2 corpora (`m2-<lang>`)

`selection/m2-cpp/` holds the rule and candidates of `m2-cpp` (docs/rfc-m2-corpus.md, CPP-1 to
CPP-8, decided 2026-12-04):

- `rule.json` is the rule, fixed before any build: the window, the gates, N = 30 and the stop rule.
  The scripts read it; do not change it after a verdict exists (a change is a new corpus id).
- `enumerate_created.py <rule.json> <out-dir>` writes `candidates.json` (ordered, each pinned to its
  default branch's head commit through the GraphQL API; nothing is cloned), `excluded.json` (every
  drop with its stage: `rule`, `exclude.py`, `m1`) and `queries.json` (each exact query and its
  `total_count`). It is `enumerate_lang.py` with `created:>=<cutoff>` instead of `pushed:`, the RFC
  appendix's qualifiers verbatim, and the rule re-checked on every result, fail closed (licence, size,
  creation date, fork/archive/template, stars, primary language). `enumerate_created.py recheck` applies
  a rule check added later to the snapshot's own rows, without an API call, and records it under
  `rechecks`; it is allowed only while no candidate has a verdict.
- A rule with `popularity_strata` (the open M2 rules after the owner's candidate-scope decisions of
  2026-12-21: no creation cutoff, no star cap; docs/rfc-m2-corpus.md 8.0 and M2-D22) is enumerated
  without a licence qualifier, sliced by stars and creation date past the 1,000-result window, the
  licence re-checked on each result. Each candidate carries its star band and its index within the
  band in hash order; only a fixed prefix of each band (`pin_prefix`) is pinned, and `extend` pins
  further candidates of a band with the extension recorded in the snapshot. The snapshot is
  `candidates.json` (a header with per-band counts and each file's sha256) beside gzipped JSON lines;
  `verify <dir> <rule.json>` checks them against the header and the rule: every row, every exclusion
  re-applied (the rule on the fields each rule exclusion records, `exclude.py`, M1), every extension
  against the prefix before it, and every published count recomputed from the files. Writes are
  staged and committed by replacing the header last; `recover` finishes or undoes an interrupted one.
- Qualification of such a rule (`build/m2_qualify.py`, M2-D22): `plan`, `screen`, `build` and `decide`
  take the snapshot directory and refuse it unless `verify`'s audit passes against the rule. Each
  band is walked on its own in hash order, only inside its pinned prefix (the rule's plus the checked
  `extend` records), and takes its share; a short band is reported and never filled from another
  band. When a band's prefix runs out first, `plan` stops (`prefix_exhausted`) until a committed
  `extend` record pins more: the prefix is never extended by the qualification itself. Every
  qualification record carries the candidate's `band` and `band_index`. A rule without
  `popularity_strata` (`m2-cpp` r1) plans and decides exactly as before.
- `qualification.jsonl` is every attempt at every candidate tried (with its run id) and the final
  verdict when there is one, written by the `decide` job of `qualify-m2-cpp.yml` and committed between
  windows; `plan` refuses a new window while a finished run's file is not committed, and `decide`
  refuses a verdict whose index, repository or commit is not the candidate's. An infrastructure failure
  is retried; after `max_infrastructure_attempts` the verdict is `infrastructure_failed_twice`. The corpus is the first 30 qualifiers in hash
  order, whichever job finished first; candidates are never skipped (a job that did not finish has
  no verdict and is in the next window) and never added by hand.
- `audit-2026-12-21.md` is the audit of the r1 verdicts that stopped `m2-cpp` (revision 4 of the
  RFC). `selection/m2-cpp-r2/` holds the rule proposed from it (`"status": "proposed"`); it is not
  a rule until the owner decides it, and no r2 candidate, verdict or corpus file exists before then.

`selection/m2-c/` holds the rule and candidates of `m2-c` (docs/rfc-m2-corpus.md 6.1), the same way.
Its `rule.json` is `"status": "proposed"` until the owner decides its open items
(`corpus/m2-c/README.md`); `build/m2_qualify.py plan` refuses to open a window while it is. Deciding
the rule changes only its `status` and the items decided; a decision that changes the window needs a
new snapshot. The candidate scope of 2026-12-21 (no cutoff, OSI licences and `other`, popularity strata)
did: the snapshot is the open-rule snapshot of `enumerate_created.py`, and the per-cutoff supply counts
of the superseded window were removed with the cutoff.

`m2-c` has one recorded exception (owner, 2026-12-28): after 29 windows its rule gained
`share_amendment`, which gives the 6 places the 50-499 band had not filled to the two other bands
(4, 13, 13). No gate changed, so every verdict stands. It is not a precedent for editing another rule.

`selection/m2-go/` is `m2-go`'s, the same way: `rule.json` (status `proposed` until the owner decides;
`build/m2_qualify_go.py plan` refuses a window under any other status, so no verdict is made under an
undecided rule), the snapshot from `enumerate_created.py`, and the windowed `qualify-m2-go.yml`, which
reuses `build/m2_qualify.py`'s rule and snapshot checks, band walk, fold and infrastructure cap, and
its `dependency_licenses` (a licence file each) for the vendored modules.

`selection/m2-swift/` (docs/rfc-m2-swift.md) is the same machinery for Swift, under a rule that is
still `"status": "proposed"`: its snapshot was enumerated by `enumerate_created.py` from that rule (the
open rule of 2026-12-21: no cutoff, popularity strata) and has no verdict. `build/m2_swift.py` (`qualify-m2-swift.yml`) is `build/m2_qualify.py` with Swift's
screen and build; the rule check, snapshot audit, windows, attempts, retries, band decision and
dependency licence gate (`dependency_licenses`) are m2_qualify's own. Do not dispatch it
before the owner decides the rule; a changed window is a new snapshot, taken before any verdict.

`selection/m2-zig/` holds the proposed rule (`"status": "proposed"`; its `open_decisions` are the
owner's) and the candidate snapshot of `m2-zig`, made by the same `enumerate_created.py` under the open
rule of 2026-12-21 (no cutoff, popularity strata). `supply.json` and `zon-census.json` are measured
evidence of the superseded window and snapshot, `zon-census-open.json` of the open one; no script reads
them and none is a verdict. The rule pins several Zig releases (M2-D27): a candidate gets exactly one,
chosen before it is fetched or built, never a second one after a failure. `qualify-m2-zig.yml` refuses to start until the rule is decided.

`selection/m2-rust/` is `m2-rust`'s, the same way: `rule.json` (status `proposed` until the owner
decides; `build/m2_qualify_rust.py plan` refuses a window under any other status, so no verdict is made
under an undecided rule), the snapshot from `enumerate_created.py` (the open rule of 2026-12-21: no
cutoff, OSI licences and `license:other`, popularity strata; M2-D21 is superseded), and the windowed `qualify-m2-rust.yml`, which reuses
`build/m2_qualify.py`'s rule check, snapshot audit, per-band plan and decide, infrastructure cap and
licence gate (the crates its Linux builds compile through `dependency_licenses`, a stub in place of the
others, and a missing file taken from the crate's repository at its publish commit: M2-D26, M2-D33),
under the `qualify-m2` lock.

### The licence gate of an M2 rule

`"license_gate"` in `rule.json` names the screen's licence gate (build/m2_qualify.py, `license_gate`):
absent or `"cpp7"` is CPP-7's gate (`m2_license.scan`, the ten permissive ids), which `m2-cpp` r1 ran
and keeps; `"github-osi"` is the six open rules' (docs/rfc-m2-corpus.md M2-D25, owner 2026-12-22). Any
other value stops the screen. The gate is part of the rule: it is fixed before the first verdict,
and a verdict made under a gate is final under it.
Under `github-osi` the licence GitHub detected, pinned in the snapshot row, must be one of the rule's
`candidates.licenses` and of `m2_qualify.GITHUB_OSI_LICENSES`; `NOASSERTION` (`other`, which the
snapshots include) and any other id is `license_not_osi` before the clone. The project and every
fetched dependency need a licence file (`no_license_text`, `dependency_license_missing`); a manifest's
licence field is not one (for where else a Rust crate's file may come from, see M2-D33). The files are recorded (`license_files`, `dependency_license_record`) and
shipped, never read: a non-OSI licence on vendored code or on a dependency is not detected. Do not add
a licence text classifier back without an owner decision.

## Dynamic corpus `d1`

`selection/d1/rule.json` is the rule of the dynamic track's corpus (docs/rfc-dynamic-analysis.md 4.1,
4.4): every M1 stripped binary that is a program, as built, with the rule's argv and inputs, budget and
N, in the order `sha256("freshbench-d1/" + stripped sha256)`. It is fixed before any run; a change is a
new rule and a new qualification, never an edit after a verdict exists. `ci/dynamic/qualify.py`
(`qualify-d1.yml`) tries every candidate and gives each a verdict; a workload qualifies only when both
hosts of the rule measured it and agree on its normalised truth. Never add, drop or reorder a workload
by hand, and never choose argv or inputs per program after seeing a run: a workload that needs them
comes from a rule that fixes them for every candidate it covers.

## Commands

Regenerating candidates requires the GitHub API (`gh`) and network access; do it only when
intentionally refreshing the snapshot:

```bash
python3 selection/enumerate.py selection/candidates_raw.json
python3 selection/exclude.py selection/candidates_raw.json selection/candidates.json selection/excluded.json
```

Qualification runs through the `qualify-arch` workflow with the pinned cross image, not on a
developer machine. Do not replace the pinned commit with a branch or the latest revision.

## Review

When reviewing a selection change, verify that the order is hash-derived, exclusions are applied
before builds, every included project is pinned to a full commit, and any count in
`corpus/m1/README.md` was regenerated rather than adjusted by hand.
