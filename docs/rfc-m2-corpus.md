# RFC: M2, multi-language corpora (C++, C, Go, Rust, Zig, Swift)

Status:

* **Workstream model: decided by the owner on 2026-12-04.** Each language is a separate
  workstream, and C++ goes first.
* **C++ workstream: decided on 2026-12-04.** The owner accepted every recommendation in
  [section 5](#5-c-first-decided-2026-12-04).
* **M2-D7, M2-D18 and M2-D20: decided on 2026-12-04.** The owner accepted the recommendation
  for each ("권고대로"): a 50 % tool qualification threshold for non-C corpora, every part of a
  hot/cold function indexed before `m2-cpp` is prepared, and no recompile column for non-C
  corpora at their first publication.
* **M2-D19: decided on 2026-12-04.** The owner said "당분간 무료로 유지" ("stay free for now"):
  Hugging Face stays on the free plan for now, with one dataset repository per corpus. The
  decision is revisited before the Rust and Go uploads.
* **M1: frozen and no longer swept, decided on 2026-12-09.** The owner said "M2로 진행하자. M1은
  버리고" ("let's proceed with M2; drop M1") and, asked how far, chose "동결·중단" ("freeze and
  stop"). M1's data stays exactly as published: `corpus/m1/`, its manifest, truth, sample set and
  the Hugging Face revision are not edited or deleted. M1 is not swept again and no M1
  leaderboard is published; the sweeps the gate refused (#124, #133, #138) are not rerun. No M1
  leaderboard was ever published (`ci/leaderboard_runs.json` lists no M1 run). The C table waits
  for `m2-c` (M2-D12, [section 2](#2-the-request-and-what-m2-is)).
* **Owner decisions of 2026-12-21** (asked with four options each; the owner's choices quoted):
  * **M1 fully retired** ("M1 은 완전폐지", then "대시보드까지 내리기"). In addition to the
    2026-12-09 freeze, the M1 sample-set dashboard and ranking (`m1-sample-v1`) come down from
    the site, and no new work uses M1. Until an M2 corpus is published the site carries no
    ranking. M1's data stays for provenance: `corpus/m1/`, its manifest, truth, sample set and the
    Hugging Face revision are still not edited or deleted. The dynamic corpus `d1`
    ([`rfc-dynamic-analysis.md`](rfc-dynamic-analysis.md)), whose workloads were M1 programs, moves
    to an M2 corpus once one is frozen.
  * **Six languages: C, C++, Go, Rust, Zig and Swift** ("M2에다가 C, C++, Rust, Go, zig, Swift").
    Swift is new in this revision; its design is a separate RFC, `docs/rfc-m2-swift.md`, and the
    owner chose to go to a corpus without a pilot ("바로 코퍼스로"), so its qualification gate
    measures what a pilot would have.
  * **All workstreams in parallel** ("전 언어 병렬"): one selection and qualification change per
    language, opened together. This decides M2-D11 and supersedes the order of section 13, step 6.
    For Zig it replaces the pilot of M2-D1 (b): `m2-zig` is a corpus workstream whose qualification
    gate records the pilot's measurements per candidate (6.5).
  * **`m2-cpp` shortfall** ("원인 조사 후 규칙 개정"). After thirteen qualification windows, 9 of
    915 candidates tried qualify against the 30 of CPP-1 (measured,
    `selection/m2-cpp/qualification.jsonl`: `license_scan_failed` 320, `no_main` 235,
    `build_failed` 207, `infrastructure_failed_twice` 96, `root_commit_before_cutoff` 30,
    `qualifies` 9, other 18). The licence-scan and infrastructure failures are audited first; a
    new rule `m2-cpp-r2`, a new corpus id, is fixed from the audit's findings before any r2
    verdict exists. `m2-cpp`'s verdicts are not edited.
* **Owner decisions of 2026-12-21, second set: the candidate scope** (asked with three options
  each; the owner's choices quoted). They apply to every M2 rule that is not yet fixed: `m2-c`,
  `m2-cpp-r2`, `m2-go`, `m2-rust`, `m2-zig` and `m2-swift`. The fixed rule `m2-cpp` (r1) and its
  verdicts are unchanged. Section 8.0 gives the consequences.
  * **Well-known open source is in scope, and the freshness cutoff is dropped** ("신선도 cutoff
    폐지": no creation-date cutoff and no star upper bound, one population). The owner chose this
    over a separate "established" stratum, knowing that it gives up the fresh premise and the
    contamination measurement. This supersedes M2-D10 and, for the rules above, CPP-2 and the
    `stars:50..3000` window. The owner also asked for large projects ("큰 오픈소스도 있으면
    더욱더 좋습니다"). Projects are still never hand-picked. A well-known project enters only
    through a mechanical rule (M2-D22).
  * **Every OSI-approved licence, copyleft included** ("OSI 승인 전체"). GPL, LGPL, AGPL, MPL,
    EPL and the rest of the OSI list are admitted. Licences that are not OSI-approved
    stay excluded: SSPL, BUSL, Commons Clause, Elastic, PolyForm, CC-NC and field-of-use riders.
    This supersedes CPP-7's ten ids and M2-D21 for the rules above. What the licence of a project
    is, is the licence GitHub detected (M2-D25, 2026-12-22, which dropped the `osi-v1` text gate of
    #286). The corresponding source archive ships with every project (M2-D24).
  * **Larger projects, balanced by stratification** ("상한 상향 + 크기 층화"). The repository size
    cap rises from 200 MB to about 2 GB, and the build budgets rise with it (M2-D23). Size
    stratification ([`rfc-stratification.md`](rfc-stratification.md), proposed in #281) keeps
    large projects from taking over the rows.
* **`m2-go`'s rule: decided on 2026-12-24.** M2-D3 (a), 30 projects; M2-D6 (a), x86-64 and
  AArch64; the M2-D23 budgets from the measured builds; the M2-D24 archive for every project from the
  first upload; and the size strata of [`rfc-stratification.md`](rfc-stratification.md), section 10.
  These are decisions for `m2-go` only.
* **`m2-c`'s rule: decided on 2026-12-26.** M2-D4 (a) without the superseded cutoff, M2-D5 (b),
  M2-D9 (a), M1's four architectures, the M2-D23 budgets, the M2-D24 archive for every project and
  the size strata of [`rfc-stratification.md`](rfc-stratification.md), section 10. These are
  decisions for `m2-c` only.
* **Everything else is proposed, not decided.** That covers the per-language rules of Rust,
  Zig and Swift and the remaining shared items in
  [section 12](#12-decisions-shared-and-for-the-other-languages).
* **Implemented since revision 2, each in its own PR:** the `m2-cpp` enumeration, rule and
  qualification pipeline (#121), the corpus dimension of [section 9](#9-publication-path-for-a-corpus-other-than-m1)
  (#122), the multi-range hot/cold index and the C++ row cap (#123, M2-D18, CPP-4) and the RE-truth
  builder (#126). [Section 13](#13-implementation-order) marks what is done.
* **Dispatched for M2 so far** (revision 4, measured): the language build image (`image-lang.yml`,
  pinned in `ci/pins.env`) and thirteen `m2-cpp` qualification windows. No build of a corpus, no
  sweep, no Azure VM and no Hugging Face upload. This change touches no scoring code, scorer id,
  corpus manifest, workflow or published number.

This is revision 5. Revision 2 followed the review of revision 1 (`fdd6da0`), and every review
point was checked against the repository or the data before the text changed. Revision 3 records
the owner's M1 decision of 2026-12-09 and what landed on `main` since revision 2. Revision 4
records the owner's decisions of 2026-12-21. The first set covers M1's retirement, Swift, parallel
workstreams, and the `m2-cpp` audit leading to `m2-cpp-r2`. The second set covers the candidate
scope: no freshness cutoff, OSI licences and larger projects. Revision 5 records the owner's decision
of 2026-12-22 to drop the licence text gate (M2-D25) and to pin several Zig releases (M2-D27).
[Section 14](#14-changes-after-review) lists the changes. Facts are as of 2026-12-04 unless a
paragraph says otherwise; at that date `origin/main` is at `11e2e73`, and #113, #116 and #117 are
merged. Revision 3's facts are as of 2026-12-09, `origin/main` at `8d8d1aa`. Revision 4's are
as of 2026-12-21, `origin/main` at `d0a1149`.

Marks used in this RFC:

* **measured**: read or counted by the command given.
* **from the pilot**: read from `corpus/pilot-*/`.
* **paper estimate**: arithmetic on measured inputs, with the assumption stated.
* **from memory; verify**: not checked.

Nothing was cloned, built or downloaded for this RFC. Candidate numbers are GitHub search counts
([section 10](#10-candidate-supply)). Zig facts come from ziglang.org pages, read through a
summarising web fetch, so a "measured" Zig fact is a short quoted fragment, not a full reading of
the page. Other Zig facts come from the GitHub API and crates.io metadata.

Decision numbers borrowed from other RFCs keep a prefix. `#96-D4` is decision D4 of
[`rfc-multilang-corpus.md`](rfc-multilang-corpus.md), and `#95-D2` is decision D2 of
[`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md). This RFC's own decisions are `CPP-n` (C++,
decided) and `M2-Dn` (not decided unless the item says so).

## Contents

1. [Summary](#1-summary)
2. [The request and what "M2" is](#2-the-request-and-what-m2-is)
3. [What M2 carries over, and where it departs from #96](#3-what-m2-carries-over-and-where-it-departs-from-96)
4. [Goals and non-goals](#4-goals-and-non-goals)
5. [C++ first: decided 2026-12-04](#5-c-first-decided-2026-12-04)
6. [The other workstreams](#6-the-other-workstreams)
7. [Size](#7-size)
8. [Freshness and contamination](#8-freshness-and-contamination)
9. [Publication path for a corpus other than M1](#9-publication-path-for-a-corpus-other-than-m1)
10. [Candidate supply](#10-candidate-supply)
11. [Cost and schedule](#11-cost-and-schedule)
12. [Decisions: shared and for the other languages](#12-decisions-shared-and-for-the-other-languages)
13. [Implementation order](#13-implementation-order)
14. [Changes after review](#14-changes-after-review)
15. [What was not verified](#15-what-was-not-verified)
16. [Appendix: exact queries and raw counts](#16-appendix-exact-queries-and-raw-counts)

## 1. Summary

* **What M2 is.** "M2" is an umbrella name for one frozen corpus per language: `m2-cpp` first,
  then `m2-c`, `m2-go`, `m2-rust`, `m2-zig` and `m2-swift`. Each corpus is selected under this RFC's shared
  rules and has its own:
  * selection rule, build matrix, truth and scorer id;
  * table and corpus key;
  * Hugging Face dataset repository (`sjkim1127/freshbench-m2-<lang>`) and revision.

  "M2" is never frozen as a single artifact and never carries a number of its own. There is no
  cross-language number (#96-D7). M1 stays frozen as data, but it is no longer swept and no
  M1 leaderboard is published (owner, 2026-12-09).
* **C++ goes first and is decided** (section 5):
  * 30 projects;
  * repositories created, and root-committed, on or after 2026-01-01;
  * x86-64 and AArch64 builds: gcc and clang at O0, O2 and Os, 12 builds in all;
  * at least 50 eligible functions at O0, and at most 150 rows per (project, build);
  * builds on GitHub Actions;
  * `-ffunction-sections -Wl,--emit-relocs`;
  * permissive licences, checked fail-closed;
  * sample set `m2-cpp-sample-v1`;
  * corpus key `m2-cpp`.

  The supply of candidates clears 30 with margin. There are 1,162 permissive candidates. The
  pilot's yield predicts about 166 qualifiers, and its 95 % lower bound about 47. The extra gates
  (AArch64, root-commit date) cost an unmeasured share of that.
* **C's supply is the open problem.** Revision 1 used the wrong yield (section 14).
  * M1's real rate is about 20 qualifiers in 742 candidates tried in order (2.7 %).
  * That gives about 31 qualifiers at the 2026-01-01 cutoff, about 35 at 2025-10-03 and about 49
    at 2025-01-01.
  * Revision 1's 40 C projects is out of reach at a cutoff after the last LLM4Decompile release.
  * M2-D4 offers 30 projects, an earlier cutoff or a lower minimum.
* **"More sources than M1" means more projects and more distinct functions, not more rows.**
  * M1 is 20 projects and 7,885 distinct functions in 285,875 rows.
  * The proposed M2, with C at 30 projects, is about 140 projects and about 22,000-26,000
    distinct functions without Zig.
* **Freshness.**
  * Projects are selected by repository creation date and root-commit date, not by M1's
    `pushed_at` window.
  * Each row records a first-appearance date as metadata.
  * The root-commit date needs a new fetch step, because today's clones are `--depth 1`.
  * The first-appearance date needs full history, which costs more (section 8).
* **Zig should be a pilot first** (M2-D1; superseded on 2026-12-21: Zig is a corpus workstream whose
  qualification gate records the pilot's measurements, see the status). A source reference built with tree-sitter-zig is
  plausible, but three things are unmeasured:
  * The grammar's last release predates Zig 0.14-0.17.
  * Comptime control flow needs an ineligibility rule.
  * `zig build` exposes no global flag for the backend, relocations or optimization. Imposing
    them needs a wrapper or `build.zig` edits, which raises the question of whether that counts
    as a fixup.
* **Publishing a corpus other than M1** (section 9). At revision 2 the gate hard-coded M1
  (`EXPECTED_TARGETS = 285875`, exactly 960 truth files). Publishing another corpus needs:
  * a corpus key in the gate, the run list and the Pages workflow: **done in #122**, read from
    `corpus/<id>/corpus.json`;
  * a per-corpus sample set: not done (`sample.rs` hard-codes `m1-sample-v1`);
  * a recompile policy. That policy is decided (M2-D20) and implemented in #122: a corpus whose
    `corpus.json` says `"recompile": false` publishes with no recompile column.
* **Cost** (section 11).
  * Builds: about 160-420 runner-hours (paper estimate; C is measured from M1). They run on
    GitHub Actions.
  * Azure is kept for build-time probes. Its one-time credit of about $134 has an unknown
    remaining balance, and the quota allows one D4as_v4 per region at a time.
  * A cold sweep of a new-language table takes about 0.3-23 h, depending on binary size.
  * Hugging Face storage grows by about 108 GB. That exceeds the "first few gigabytes" of
    best-effort public storage on a free account. The owner chose to stay on the free plan for
    now, with one repository per corpus, and to revisit before the Rust and Go uploads (M2-D19,
    decided).

## 2. The request and what "M2" is

The owner's words, quoted literally:

1. 2026-12-03: *"M2 로 진행하자 M1 보다 더 많은 소스로 예를 들면 c c++ rust go zig 프로젝트 별로
   진행하자"*. Literally: "let's proceed with M2, with more sources than M1, for example c c++
   rust go zig, let's proceed per project".
2. 2026-12-04, asked what "per project" meant: *"언어별 작업 흐름으로 진행, C++부터"*:
   "proceed as per-language workstreams, starting with C++".
3. 2026-12-04, on section 5: *"C++ 결정 항목은 권고대로 진행 응 진행"*: "go with the
   recommendations on the C++ decision items; yes, go ahead".
4. 2026-12-09: *"M2로 진행하자. M1은 버리고"*: "let's proceed with M2; drop M1". Asked how far
   "drop" goes (freeze and stop; also take M1 off the public pages; or delete it from the
   repository), the owner chose *"동결·중단"* ("freeze and stop"), and chose to settle this RFC
   before `m2-cpp`'s next step.

**M1 after message 4.** M1 is frozen and is not swept again:

* Its data is not edited or deleted. `corpus/m1/`, `selection/m1/`, the truth artifact, the
  sample set `m1-sample-v1` and the Hugging Face revision stay as they are, so every number already
  computed on M1 keeps its provenance. A published milestone is immutable (`corpus/AGENTS.md`),
  and that is what this choice keeps.
* No M1 sweep is dispatched and no M1 leaderboard is published. None was ever published: every M1
  sweep so far was refused by the gate (#124, #133, #138), and those are not rerun.
* Code and workflows that read M1 stay. The sweep, evaluate and pages workflows keep `m1` as their
  default corpus until another corpus has a `corpus.json`; the sample set, tool CI and RE-truth
  rebuild still use M1's data. Moving those defaults is part of each corpus's own publication work.
* The C table has no corpus until `m2-c` is published (M2-D12, settled by this message).

**The owner decided the interpretation (message 2): each language is a separate workstream.**
Each workstream has its own rule, builds, qualification, upload, sweep and table, on its own
schedule.

Two alternatives were analysed and **not chosen**:

* *Report by source project*: a per-project breakdown inside each table. It remains possible as a
  report view, but it is not the organising unit.
* *Each language as its own numbered milestone* (M2 = C++, M3 = Rust and so on). It freezes the
  same things and differs only in naming. The owner called the whole effort "M2", so it was not
  chosen.

**What gets frozen** (recommended as M2-D2; already decided for C++ by CPP-9):

* The frozen artifact is the **per-language corpus**, with id `m2-<lang>`.
* A corpus is immutable once published, as M1 is.
* Any change creates a new id, for example `m2-cpp-r2`. That covers the revision, image, rule,
  project list, compiler set and function count. A corpus is never edited.
* "M2" is the umbrella name for the corpora selected under this RFC's shared rules:
  * freshness by creation date;
  * freshness metadata;
  * relocations built in;
  * hot/cold functions admitted;
  * clones excluded.
* A page may list the M2 corpora side by side. Each column carries its own corpus key, scorer id,
  revision and row count.
* Freezing one "M2" once all five languages exist cannot work, because the corpora publish at
  different times.

## 3. What M2 carries over, and where it departs from #96

Departures from accepted decisions are marked **departs**. Each takes effect only if the owner
accepts the decision in this RFC that causes it.

| source | earlier decision | in M2 |
|---|---|---|
| `corpus/m1/README.md` | a change makes a new milestone | M1's data untouched, but M1 is no longer swept or published (owner, 2026-12-09); each `m2-<lang>` is a new corpus |
| #96-D7 | per-language tables, C the headline, no cross-language number | carried; which C corpus heads the C table is M2-D12 |
| #96-D2 | Rust CFG from MIR, fixed `opt-level=0` reference compile | carried (6.3) |
| #96-D3 | Go CFG from a tree-sitter-go builder, `go/cfg` as CI oracle | carried (6.2) |
| #96-D4 (owner's version) | no Go `morestack` prologue and no compiler-inserted implicit checks in the reference; source-written `assert!`/`panic!` to EXIT; reference from source only, no binary-derived fact, no fixups | carried, extended to Zig (6.5) |
| #96-D8 | tool qualification per language; threshold (50 % suggested) **not set** | **set by M2-D7, decided 2026-12-04**: 50 % for non-C corpora, measured on `m2-<lang>-sample-v1`; C keeps today's rule |
| #96-D9 | *(c) then (a)*: a scored pilot of about 1,000 rows per language, then 8 projects at <= 150 per build | **departs**: CPP-1 (30 C++ projects) and M2-D3 replace (a). The scored pilot (c), which measures cost per row, is still not done for any language; section 11.2 asks for its per-binary half before sizes are final |
| #96 6.2 | C++, Rust, Go on x86-64 and AArch64 first, i686/ARMv7 later | carried, not re-decided; CPP-3 and M2-D6 restate it |
| #96 6.1 | candidates by `pushed:` within two years | **departs**: creation and root-commit date after a cutoff (CPP-2, M2-D10) |
| #96 6.1 | a top-crates list added to the vendored-library exclusions | **departs**: M2-D8 recommends path rules only |
| #96 6.1 | vendored, lock-pinned tree (`Cargo.lock` + `cargo vendor`; `go.sum` + `go mod vendor`) | carried; M2-D14 only settles the missing-lockfile case and overlaps it |
| #96-D6, D12, D13, D15 | one row per source function, project headers admitted; permissive licences including dependencies; offline vendored builds; `type_not_applicable` for aggregates | carried for C++, Rust, Go, Zig |
| #95-D2, #96 10.3 | M1 truth-only rebuild (Option A); a corpus whose build changes anyway takes the flags (Option B) | Option B for M2 (CPP-6, M2-D9) |
| #111 (deferred) | revisit when a registrable model's declared domain contains post-release rows | M2 records the dates; what that does and does not give is in 8.1 |
| #117 (merged), owner 2026-12-03 | hot/cold functions admitted in corpora prepared from now on | carried; the scoring gap of 8.5 is closed first: **M2-D18, decided 2026-12-04**, indexes every part of a split function before `m2-cpp` is prepared |
| #117 (merged), owner 2026-12-03 | compiler clones in no metric, `identity::compiler_clone` | C and C++ only (`clone_rule_applies`) |
| #113, #116 (merged), owner 2026-12-03 | width-only placeholders credited by one rule; straight-line rows get "Union with control flow"; recompile bound to an id and toolchain | first two unchanged; for non-C corpora, **M2-D20, decided 2026-12-04**: no recompile column at their first publication (section 9) |
| PRs #106-#112 | language seam; C++ truth on tree-sitter-cpp; `pilot prepare`, `qualify-language`; Go and Rust stubs | reused; Zig needs `Language::Zig` and `lang/zig.rs` |
| DecBench lessons in FreshBench | foreign-arch strip verified with the target's tools; DWARF TU ownership; multiple `.text` sections; ARM/Thumb | unchanged for every corpus |

## 4. Goals and non-goals

**Goals.**

1. More and fresher sources than M1: more projects and more distinct functions, from
   repositories created after a cutoff.
2. One frozen corpus and one table per language, each with a reference built from source only.
3. Contamination made measurable, by recording dates at selection time.
4. RE-track truth (relocations) built in from the start, wherever the linker keeps it.
5. Every rule fixed before any build, in a committed rule file: the window, the gates, N and the
   stop rule. The pilots were stopped by hand; M2 is not.

**Non-goals.**

* No change to M1's data: not its targets, its truth or its sample set. (Revision 2 also kept
  M1's next sweep; since 2026-12-09 M1 has none.)
* No cross-language aggregate and no pooled C table.
* No PE/PDB/MSVC; that is a separate, later axis (#96-D11).
* No i686 or ARMv7 for the new languages.
* No AI track and no new metric.

## 5. C++ first: decided 2026-12-04

Owner, 2026-12-04: *"C++ 결정 항목은 권고대로 진행 응 진행"*. Each item below is **Decided
2026-12-04 (owner): as recommended**, and states the option that was recommended. These items are
binding for `m2-cpp`.

Three shared decisions that `m2-cpp` depends on were taken the same day, also as recommended
(section 12):

* **M2-D7:** the C++ tool qualification threshold is 50 % of `m2-cpp-sample-v1`'s rows with
  valid line mappings.
* **M2-D18:** every part of a hot/cold function is indexed. The multi-range index lands before
  `m2-cpp` is prepared.
* **M2-D20:** `m2-cpp` publishes with no recompile column at its first publication.

M2-D19 was decided the same day: `m2-cpp` goes on the free plan, in its own dataset
repository, `sjkim1127/freshbench-m2-cpp`. **`m2-cpp` therefore has no open owner decision.** The
owner still creates that repository and does the upload with their own credentials; neither is
done by an agent. At about 8.7 GB and about 4,100 files, `m2-cpp` is within the free plan's
file limits. Its storage is past "the first few gigabytes", so the best-effort risk of 11.3
applies.

The remaining prerequisites are implementation work:

* the multi-range index (M2-D18);
* the root-commit fetch step (CPP-2);
* the corpus dimension in gate, run list, Pages and sweep plan;
* the gate accepting a non-C corpus with no recompile files (section 9).

**CPP-1. Project count.** *Decided 2026-12-04 (owner): as recommended.*

* `m2-cpp` has **30 projects**: the first 30 candidates in hash order that pass every gate in
  CPP-4.
* If the candidate list is exhausted first, the corpus is frozen with every qualifier, and the
  shortfall is stated in `corpus/m2-cpp/README.md`. No project is added by hand, and the window
  and gates are not changed afterwards.
* Every verdict is kept, including the verdicts after the 30th qualifier.

**CPP-2. Freshness cutoff.** *Decided 2026-12-04 (owner): as recommended.* Two conditions must
both hold:

* The GitHub repository's `created_at` is on or after `2026-01-01T00:00:00Z` (query qualifier
  `created:>=2026-01-01`).
* **Every** root commit reachable from the pinned commit has a committer date on or after
  `2026-01-01T00:00:00Z`.

The root-commit check needs a new fetch step, run before any build. `ci/qualify_arch.sh` and
`build/lang_pilot.py` clone with `--depth 1`, which cannot see the roots. The step is:

```bash
git init -q meta && git -C meta fetch -q --filter=tree:0 https://github.com/<repo> <pin>
git -C meta rev-list --max-parents=0 FETCH_HEAD          # the root commits
git -C meta log -1 --format=%cI <root>                   # each root's committer date
```

* It fetches commits only: no trees, no blobs. `<pin>` is the full commit recorded in the
  verdict.
* The verdict records `repo_created_at`, `root_commits` and `root_commit_at` (the earliest root).
* A candidate that fails gets the verdict `root_commit_before_cutoff`.
* GitHub's support for `--filter=tree:0` is from memory; verify. The fallback is
  `--filter=blob:none`, which is larger.

The candidate window is otherwise `enumerate_lang.py`'s:

* `language:"C++"`, with one of the ten permissive `license:` qualifiers;
* `stars:50..3000 fork:false archived:false template:false`;
* size at most 204,800 KB;
* `selection/exclude.py`, plus M1's 20 repositories by name;
* order: `sha256("freshbench-v1/" + full_name.lower())`.

The snapshot date of the enumeration is recorded in the committed candidate file.

**CPP-3. Architectures and builds.** *Decided 2026-12-04 (owner): as recommended.*

* Architectures: `x86_64` and `aarch64`.
* Compilers: `fbcxx-gcc` and `fbcxx-clang` (GCC 16.2.0 and Clang 23.1.6 of the pinned cross
  image).
* Optimization levels: `O0`, `O2` and `Os`. That makes 12 builds.
* Build names follow M1: `gcc-O0` ... `clang-Os` for x86-64, and `aarch64-gcc-O0` ...
  `aarch64-clang-Os` for AArch64.

**CPP-4. Selection gates.** *Decided 2026-12-04 (owner): as recommended.* A candidate qualifies
only if all of the following hold:

1. it clones at the pinned commit, with submodules;
2. a source file defines `main`;
3. CPP-7's licence check passes;
4. all 12 builds succeed offline (`--network none`);
5. every O0 build (`gcc-O0`, `clang-O0`, `aarch64-gcc-O0`, `aarch64-clang-O0`) has **at least 50**
   distinct eligible project-owned source functions;
6. CPP-2's root-commit check passes.

Selection rules once a candidate qualifies:

* There is no maximum on a project's size in functions.
* Selection takes **at most 150 rows per (project, build)**, ordered by sha256 of the source
  function key (project, file, declaration line, qualified name).
* One instance per source function (#96-D6). Project-header functions are admitted.
* Lambdas are ineligible and are counted.
* Hot/cold functions are admitted and scored over every part of their range (M2-D18, decided).
* Compiler clones are refused by `compiler_clone`.

Compared with the C++ pilot, these gates add AArch64 and the root-commit date, raise the size cap
from 50 MB to 200 MB, and fix N in advance.

**CPP-5. Where builds run.** *Decided 2026-12-04 (owner): as recommended.*

* Qualification and builds run on GitHub Actions `ubuntu-24.04` runners.
* The workflow is `qualify-arch`-style: one job per (candidate, arch).
* `max-parallel` stays below the organisation's 40-job cap, and the workflow never runs while a
  sweep runs.
* The image is `build/Dockerfile.lang` on the pinned M1 cross image. It is pushed to GHCR and
  **pinned by digest**; the pilot recorded only a local image id.
* Candidates may run in parallel. The corpus is still the first 30 qualifiers **in hash order**,
  whichever finished first.
* No Azure.

**CPP-6. Relocations.** *Decided 2026-12-04 (owner): as recommended.*

* Every build links with `-ffunction-sections -Wl,--emit-relocs`. The C++ pilot already does
  this, through `build/fbcc.py` and `fbcxx-*`.
* Qualification checks that every unstripped binary has `.rela.text`.
* Stripped inputs are made with the target's `llvm-strip`, as M1's are, and verified.
* The RE-truth pack for `m2-cpp` is built from the unstripped binaries (#95).

**CPP-7. Licence policy.** *Decided 2026-12-04 (owner): as recommended.*

* The repository's GitHub licence is one of the ten permissive SPDX ids of `enumerate_lang.py`.
  `license:other` (NOASSERTION) is not a candidate, as in M1.
* The C++ pilot's fail-closed licence scan must classify, as permissive, every licence text in
  the tree, in its submodules and in its vendored directories (`third_party/`, `external/`,
  `extern/`, `deps/`, `vendor/`). A copyleft or unclassified text fails the candidate.
* Licence files ship with the corpus.

**CPP-8. Sample set.** *Decided 2026-12-04 (owner): as recommended.*

* Rule `m2-cpp-sample-v1`. It is the rule shape of `m1-sample-v1`
  (`crates/freshbench/src/sample.rs`) with the prefix changed.
* One binary per build (12 in all), picked by sha256(`m2-cpp-sample-v1/unit/<build>/<project>`).
* Up to 20 rows per binary, by smallest
  sha256(`m2-cpp-sample-v1/function/<build>/<project>/<source>/<name>`).
* It is chosen from the truth only, before any tool runs, and is pinned as
  `corpus/m2-cpp/sample.jsonl`.
* It is the population on which C++ tool qualification (#96-D8) is measured. A tool joins the
  `m2-cpp` table when at least 50 % of its rows return code with valid line mappings (M2-D7,
  decided 2026-12-04).
* It is never a ranking.

**CPP-9. Frozen artifact and corpus key.** *Decided 2026-12-04 (owner): as recommended.*

* The corpus id is `m2-cpp`.
* The directory `corpus/m2-cpp/` holds `README.md`, `manifest.jsonl.gz`, `digest.txt`,
  `toolchains.txt`, `qualification.jsonl`, `duplicates-x86_64.json`, `duplicates-aarch64.json`
  and `sample.jsonl`.
* The data is the Hugging Face dataset repository `sjkim1127/freshbench-m2-cpp` (one repository
  per corpus, M2-D19, decided), at a revision recorded in that README. The owner creates the
  repository and uploads.
* The corpus is immutable once published. A rebuild is `m2-cpp-r2`.

`m2-cpp` needs these changes to gate, Pages and run list (section 9, items 1-5):

* a `corpus` key in the entries of `ci/leaderboard_runs.json`;
* a gate that reads its population from the `m2-cpp` manifest, not from
  `EXPECTED_TARGETS = 285875` and 960 truth files;
* one Pages ranking per corpus id;
* `sweep_plan.py` and `sweep.yml` that read the corpus manifest and its two architectures.

**Is "as recommended" achievable? Supply, with the corrected yield method.** At CPP-2's cutoff,
`language:"C++"` with the permissive licences has **1,162** candidates (measured 2026-12-03). The
C++ pilot tried 14 candidates in hash order and recorded every verdict. Two qualified, at indexes
4 and 8.

| yield basis | rate | expected qualifiers of 1,162 |
|---|---:|---:|
| every candidate tried (2 of 14) | 14 % | about 166 |
| up to the 2nd qualifier, the reviewer's M1 method (2 of 9) | 22 % | about 258 |
| Wilson 95 % lower bound of 2 of 14 | 4.0 % | about 47 |

Even the lower bound clears 30. Two caveats are unmeasured:

* The pilot's gates were weaker: x86-64 only, no root-commit check, a 50 MB cap. If AArch64
  failures and imported histories remove more than about a third of the lower-bound qualifiers,
  fewer than 30 qualify. CPP-1's exhaust rule then applies, and the shortfall is reported.
* The pilot's candidates came from a pushed-date window, not a creation-date one, and young
  repositories may build differently.

So "as recommended" stands, with the risk stated. The expected screening is about 210 candidates
(30 at 14 %); a run of bad luck could need about 750 (30 at 4 %).

**Size and cost of `m2-cpp`** (paper estimates, from the pilot):

* **Rows:** at most 54,000; about 32,700 at the pilot's per-project counts. Those counts are
  98 (gcc) to 125 (clang) distinct functions at O0, and 74-85 at O2/Os, on both architectures.
* **Distinct functions:** about 3,500-4,500.
* **Binaries:** about 720.
* **Sweep:** 1,740 jobs (29 per project and arch with today's registry), about 1.5-3 h cold at 40
  concurrent jobs.
* **Builds:** about 20-60 runner-hours.
* **Hugging Face:** about 8.7 GB.

## 6. The other workstreams

Status: proposed, not decided. Shared with C++:

* enumeration by creation and root-commit date, with exclusions before any build;
* `--network none` after vendoring;
* `function_id` rows, selected in source-function hash order;
* hot/cold functions admitted;
* one instance per source function;
* duplicate audits and `report --dedup`.

| | C | Go | Rust | Zig |
|---|---|---|---|---|
| source truth | **done** (`cfg.rs`, M1) | **new**: tree-sitter-go builder; `lang/go.rs` is a stub | **new**: MIR lowering; `lang/rust.rs` is a stub | **new, unprobed** |
| toolchain | M1 cross image | go 1.27.4, sha-pinned in `build/Dockerfile.lang` | rustc 1.100.1, sha-pinned there | one release tarball, sha256 from `ziglang.org/download/index.json` |
| arches | all four (M1's) | x86-64, AArch64 | x86-64, AArch64 | x86-64, AArch64 |
| builds per arch | gcc, clang x O0 O2 Os | `-N -l`, default | opt-level 0, 2, s | debug, safe, fast, small |
| builds | 24 | 4 | 6 | 8 |
| projects (M2-D3) | 30 (M2-D4) | 30 | 30 | up to 20 after a 5-project pilot |
| cap / min at O0 | 300 / 300 (M2-D4) | 150 / 50 | 150 / 50 | 150 / 50 |
| licences | M1's OSI rule; GPL binaries ship their sources | permissive; module tree classified | permissive; `Cargo.toml` SPDX of every linked crate | permissive; files classified |
| clone rule (#117) | yes | no (dotted symbols) | no (#117: C and C++ only) | no (dotted symbols) |
| relocations | `-ffunction-sections -Wl,--emit-relocs` | none possible: R1-R3 `not_measured` | `-C link-arg=-Wl,--emit-relocs` (the pilot already does) | needs a wrapper or `build.zig` edits (6.5) |

### 6.1 C

* **Source truth:** done.
* **Builds:** 24 (M2-D5). The link step adds `-ffunction-sections -Wl,--emit-relocs`, which is
  #95-D2's Option B.
* **Selection:**
  * M1's rule (an OSI licence, 50-3000 stars, not a fork, archive or template, at most 200 MB),
    with the creation and root-commit cutoff of M2-D10;
  * no M1 project;
  * no function whose renamed fingerprint matches M1 or DecBench (8.3);
  * GPL and LGPL binaries ship with their preprocessed sources and upstream commit, as M1's do.
* **Qualification:** M1's gates. The supply question is M2-D4. How M1 was selected:
  * It first screened candidates in hash order for an x86-64 build with at least 300 eligible
    functions. `selection/corpus100.json` records `tried_in_order` 1,859 to find 100.
  * It then qualified the first 40 of those on all four arches. 21 passed, and the first 20
    became M1.
  * The 20th M1 project sits at rank 741 of `selection/candidates.json`. The unconditional rate
    is therefore about 20 in 742.

### 6.2 Go

* **Source truth:** a tree-sitter-go builder, with `go/cfg` as a CI oracle (#96-D3).
  * No `morestack` prologue and no implicit nil or bounds branch; `panic(...)` goes to EXIT
    (#96-D4).
  * The source files are those the build compiled (`go list -json`).
* **Builds:** `build/build_go.py`.
  * `CGO_ENABLED=0 -trimpath -buildmode=exe -mod=vendor`, `GOPROXY=off`, `GOTOOLCHAIN=local`.
  * `GOARCH=amd64` and `arm64`.
  * Stripped in two variants: `as-built` and `no-pclntab`.
  * The internal linker emits no relocations, so R1-R3 are `not_measured`.
* **Selection:**
  * `go.mod` has no licence metadata, so the module and every vendored module are classified
    from their licence files, with the pilot's scan. The pilot's `dependency_license` verdicts
    (4 of 24) came from this check.
  * Generated files (`^// Code generated .* DO NOT EDIT\.$`) are not project-owned.
  * The clone rule does not apply.
  * Wrappers, `init` functions and closures are counted as ineligible.

### 6.3 Rust

* **Source truth:** MIR from a fixed `opt-level=0` reference compile, lowered as #96-D2 says.
* **Builds:** `build/build_rust.py`.
  * `cargo build --release --bins --workspace --offline --locked` with `opt-level=<cfg>
    codegen-units=1 lto=off debug=2`.
  * RUSTFLAGS: `-C linker=/usr/local/bin/gcc -C link-arg=-Wl,--emit-relocs`.
  * AArch64 needs its std component in the image, pinned by the channel file's hash.
* **Storage:** the pilot's unstripped binaries average 200 MB (2,395,642,400 bytes for 12). A
  `debug = 0` override for dependencies would shrink them. Whether it leaves project code
  unchanged is unverified.
* **Selection:**
  * Every linked crate's `Cargo.toml` `license` expression must be satisfiable with permissive
    licences (the pilot's check).
  * A committed `Cargo.lock` is required (M2-D14).
* **GitHub licence detection undercounts Rust.** GitHub detects one licence per repository. A
  dual-licensed repository may be read as one of its two licences (`dtolnay/semver` reads
  `Apache-2.0`, measured) or as `NOASSERTION`, which the search lists as `license:other`. There
  are 749 `license:other` Rust repositories at the 2026-01-01 cutoff (measured), so the permissive
  count is conservative. M2-D21 has the option of admitting `other` repositories whose own
  `Cargo.toml` states a permissive expression.
* **Clones:**
  * ThinLTO's `.llvm.N` symbols cannot occur, because `lto=off` and `codegen-units=1` are pinned.
  * LLVM's function specialisation may still create derived functions (from memory; verify; low
    impact).
  * The #117 rule is not applied. The pilot should count dotted symbols.

### 6.4 C++

See section 5.

### 6.5 Zig (new; pilot first, M2-D1; superseded 2026-12-21, see M2-D1)

Nothing was built or run.

**Toolchain** (`ziglang.org/download/index.json`, measured).

* The latest release is 0.17.1 (2026-11-02): `zig-x86_64-linux-0.17.1.tar.xz`, 57,411,036
  bytes, sha256 `3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a`.
* Releases since 0.14: 0.14.0 2025-03-05, 0.14.1 2025-05-21, 0.15.1 2025-08-19, 0.15.2
  2025-10-11, 0.16.0 2026-04-13, 0.17.0 2026-10-01, 0.17.1 2026-11-02.
* A release fits `build/Dockerfile.lang`'s pattern: download, check the sha, unpack.
* **Version churn decides yield.** The 0.17.0 notes (measured) rename the optimize-mode type and
  remove the `errdefer |err|` capture. Projects state their version in `build.zig.zon` (from
  memory; verify).

**Build modes and targets.**

* The 0.17.1 langref (measured) names four modes:

  | mode | optimizations | safety checks |
  |---|---|---|
  | `debug` | off | on |
  | `safe` | on | on |
  | `fast` | on | off |
  | `small` | size | off |

* The `zig build` help on the build-system page (measured) offers `--release[=mode]` and the build
  script's own `-D` options (`-Doptimize=`, `-Dtarget=`, defined by `standardOptimizeOption` and
  `standardTargetOptions`).
* The 0.17.0 notes (measured) list x86_64-linux as Tier 1. aarch64-linux, x86-linux, arm-linux
  and thumb-linux are Tier 2.

**Build control is a question about fixups.** `zig build` runs the project's own `build.zig`. It
has no global flag to force LLVM, add `--emit-relocs` or `-ffunction-sections`, or override the
optimization of every step. None appears in the help output (measured), which confirms the
reviewer's finding. The options:

* (a) A `zig` wrapper on `PATH`, like `fbcc`, that adds flags to every `zig build-exe` or
  `build-obj` the build runner spawns. Whether the runner spawns them through a path a wrapper
  can intercept is unverified.
* (b) Patch `build.zig`.
* (c) Keep each project's defaults and select only through `--release=` or `-Doptimize=`.

(b) edits the source, which conflicts with "built from source only". It would need an explicit
rule that it touches build configuration and never code. (c) gives up a uniform backend and the
relocations. This goes on the pilot's probe list and is M2-D13.

**Backend and DWARF.**

* Since 0.15.1, x86_64 Debug builds use the self-hosted backend by default. This comes from the
  release notes as quoted in a search result; the page itself was not opened.
* The 0.17.0 notes say the aarch64 self-hosted backend is not yet the Debug default.
* So x86-64 `debug` comes from a different code generator than every other build, and the
  self-hosted backend's DWARF quality is unmeasured.
* Also unmeasured:
  * `DW_AT_language`: if Zig emits `DW_LANG_C99`, a C filter would accept Zig DIEs;
  * the producer string;
  * `--emit-relocs` support in the self-hosted ELF linker.

**Source CFG options.** None was probed.

| option | verdict |
|---|---|
| tree-sitter-zig builder in Rust | Recommended; the pilot measures error nodes. `tree-sitter-grammars/tree-sitter-zig` (MIT, 44 stars, last push 2026-09-13, last tag and crates.io release v1.1.2 on 2024-12-22); `maxxnino/tree-sitter-zig` is archived (all measured: GitHub API, crates.io). Coverage of 0.14-0.17 syntax is unmeasured. |
| `std.zig.Ast` helper | a second truth implementation, #96-D3's objection; usable as an oracle only |
| ZIR (`zig ast-check -t`, from memory) | produced before comptime evaluation; internal format; not probed |
| AIR | produced after comptime, and contains the safety checks (from memory); rejected on design |
| a parser written from the langref's `grammar.peg` (measured to exist) | new code with no oracle |

**Constructs.** #96-D4's rule: what the source spells out is in the reference; what the compiler
inserts is out.

| construct | the language (langref 0.17.1, measured unless marked) | reference |
|---|---|---|
| `if`, `while`, `for`, `switch`, labeled `break`/`continue`; labeled `switch` with `continue :label` (from memory) | source control flow | **in** |
| `try e` | "equivalent to `e catch \|err\| return err`" | **in**: the error arm goes to the exit |
| `catch`, `orelse` | branch on error or null | **in** |
| `e.?` | `e orelse unreachable` | as `unreachable` |
| `unreachable` | debug/safe: panic; fast/small: assumed never reached | **in for debug and safe** (to EXIT); **out for fast and small**. A literal `@setRuntimeSafety` in scope overrides the mode; a non-literal argument makes the function ineligible. |
| `@panic`, calls to `noreturn` functions | diverge | **in**, to EXIT |
| `std.debug.assert` | a function: `if (!ok) unreachable;` | a call, no branch |
| `defer` | runs at scope exit, in reverse order | copied onto every exit edge |
| `errdefer` | runs on an error exit from the block | copied onto error exits. Where it is not syntactic whether an exit is an error, the test the language defines is **in**. Flagged for the pilot. |
| safety checks (overflow, bounds, `@intCast`, division by zero, union field, alignment, enum, null cast) | inserted in debug and safe | **out** |
| error return traces (Debug); stack probes (from memory) | compiler bookkeeping | **out** |
| `comptime` blocks, `inline for`/`while`, `inline else`, branches on comptime parameters or `builtin` | resolved at compile time | **ineligible** (`comptime_control_flow`), counted |
| generic functions | one machine function per instance | eligible when free of comptime control flow; one instance per source function |

**Names, types and licences.**

* Symbols are dotted, so the clone rule does not apply (from memory; verify).
* Aggregates (slices, error unions, optionals) are `type_not_applicable`.
* The compiler and std are MIT (GitHub API, measured). The GitHub repository was last pushed on
  2025-11-27, and the 0.17.0 notes link to `codeberg.org/ziglang/zig`.
* `build.zig.zon` has no licence field (from memory; verify). Dependencies are hash-pinned
  tarballs, so licences come from classifying files.

**How decompilers are likely to cope** (all from memory; verify; nothing was run):

* Release builds go through LLVM and resemble C and Rust code.
* There is no runtime prologue.
* Self-hosted Debug output may look unlike any C compiler's.
* No registered tool declares support for Zig.

### 6.6 Swift (new in revision 4)

Added by the owner on 2026-12-21 and taken straight to a corpus, without a pilot. Its design is a
separate RFC, `docs/rfc-m2-swift.md`, so this RFC's numbers and decisions are not reopened for it.
What carries over from this RFC: the shared rules of section 3 (creation and root-commit window,
permissive licences checked fail-closed, the hash order, no hand-picking), one corpus key and one
dataset repository (`m2-swift`), no cross-language number (#96-D7), no recompile column at first
publication (M2-D20) and tool qualification at the 50 % threshold (M2-D7). What is specific to
Swift: FreshBench scores ELF binaries, so only projects that build on Linux with the swift.org
toolchain can enter, and a FreshBench source reference, CFG and eligibility rules for Swift do not
exist yet; both are in the Swift RFC.

## 7. Size

| corpus | projects | builds | cap | rows, upper bound | rows, from pilots (paper estimate) | distinct functions (paper estimate) |
|---|---:|---:|---:|---:|---:|---:|
| M1 (frozen) | 20 | 48 | 300 | 288,000 | 285,875 (actual) | 7,885 (actual) |
| `m2-cpp` (decided) | 30 | 12 | 150 | 54,000 | about 32,700 | about 3,500-4,500 |
| `m2-c` | 30 (M2-D4) | 24 | 300 | 216,000 | about 214,000 | about 9,000-11,800 |
| `m2-go` | 30 | 4 | 150 | 18,000 | about 13,700 | about 4,000 |
| `m2-rust` | 30 | 6 | 150 | 27,000 | about 16,600 | about 5,000 |
| `m2-zig` | up to 20 | 8 | 150 | 24,000 | no pilot | unknown |
| **all M2** | **about 140** | | | **339,000** | **about 277,000 without Zig** | **about 22,000-26,000 without Zig** |

Inputs, x86-64 only, assumed the same on AArch64:

* C++ pilot: 98 (gcc) to 125 (clang) distinct project-owned functions per project at O0, and
  74-85 at O2/Os.
* Rust pilot: about 180 at O0, 59 at O2 and 68 at Os.
* Go pilot: about 131 at `-N -l` and 98 at default.
* C: M1's survival rate.

The pilots are 9 projects in all.

## 8. Freshness and contamination

### 8.0 Superseded for the open rules (owner, 2026-12-21)

The second set of decisions of 2026-12-21 drops the freshness cutoff. Sections 8.1 and 8.2 now
describe only the fixed rule `m2-cpp` (r1). For `m2-c`, `m2-cpp-r2`, `m2-go`, `m2-rust`, `m2-zig`
and `m2-swift`:

* **No claim of freshness.** Their populations include code that predates the training data of
  LLM-based decompilers, and code that decompiler developers may have tuned against. No report
  may describe them as fresh, unseen or uncontaminated.
* **#111 is not met.** #111's revisit condition, rows newer than every registered release, is
  not met by these corpora. This is recorded here and in each corpus README so that the condition
  is not assumed later. The decision trades that guarantee for coverage of the code people
  actually decompile.
* **Dates are still recorded.** `repo_created_at`, `root_commit_at` and, for selected projects,
  `first_seen_at` (8.2) are still recorded as metadata, at the same cost. No selection rule and no
  score reads them. They keep a split by date possible as a diagnostic.
* **Contamination is a hypothesis, not a measurement.** Nobody, FreshBench included, can show
  which code a model was trained on or which projects a tool was tuned against. Well-known projects
  are only the *likeliest* to have been seen. The popularity strata of M2-D22 make any difference
  between bands visible instead of averaging it away. A difference between bands is not evidence of
  contamination, because popular projects also differ in size, style and age. The report shows each
  band's rows next to the headline and claims no cause.
* **Fingerprint exclusion (8.3) still applies.** M1's and DecBench's sources remain excluded for
  C, and `selection/exclude.py` and M1's project list still apply. Being well known is not a
  reason to exclude a project; being in an earlier benchmark is.
* **The name stays.** FreshBench keeps its name. "Fresh" now refers to the measurement (its own
  truth, its own metrics), not to the age of the code.

### 8.1 Repository-level cutoff and #111

C++ uses 2026-01-01 (CPP-2), which revision 1 recommended for every language. The cutoff for the
other languages (M2-D10) is one of 2025-01-01, 2025-10-03 or 2026-01-01. 2025-10-03 is the day
after 2025-10-02, the last LLM4Decompile release that #111 lists. With either of the two later
dates, every M2 repository postdates every release #111 records.

This is weaker for #111 than revision 1's "met by construction" claimed:

* The revisit condition needs **rows**. Nothing holds until a corpus is published.
* A repository's creation and root-commit dates do not prove when its code was first published.
  Code can be pasted in without history, and dates can be forged.
* "Registrable" is decided by #111's D14, which is not decided. Under the 365-day rule,
  LLM4Decompile lapses around 2027-02-12 (#111).
* Its declared domain is x86-64 GCC O0-O3. In `m2-c`, that is 2 of the 24 builds (`gcc-O0`,
  `gcc-O2`). `m2-cpp` is outside a C model's domain.

### 8.2 Recorded dates and their cost

| field | when | fetch | cost |
|---|---|---|---|
| `repo_created_at` | enumeration | search API | none |
| `root_commits`, `root_commit_at` | qualification, every candidate | `--filter=tree:0` (commits only) | small (unmeasured). A new step, because today's clones are `--depth 1` (`ci/qualify_arch.sh`, `build/lang_pilot.py`). |
| `first_seen_at` per row | after selection, selected projects only | full history with blobs of the project's files (`--filter=blob:none`, then blobs on demand) | proportional to history (unmeasured); C also needs a raw-source fingerprint (#111 7.3) |

`first_seen_at` is metadata. No selection and no score reads it (M2-D16).

### 8.3 Fingerprint exclusion

* M1's and DecBench's sources are fingerprints for C. No such list exists for C++, Rust, Go or
  Zig (M2-D17).
* General pretraining corpora cannot be excluded by fingerprint.
* **AI-generated code is likely among 2026 repositories with 50+ stars.** It cannot be detected
  reliably, and filtering on a guess would be a judgement. Without filtering, the corpus can
  record whether the tree contains agent configuration files (`AGENTS.md`, `CLAUDE.md`,
  `.cursorrules`). That is a fact of the source, not proof either way.

### 8.4 Path rules for code tools may already know (M2-D8)

| language | path rule |
|---|---|
| C, C++ | `VENDORED_BASENAMES` and `EXCLUDED_DIRS`; C++ adds `third_party/`, `external/`, `extern/`, `deps/`, `vendor/` |
| Rust | exclude `/rustc/<hash>/library/`, `$CARGO_HOME/registry`, git checkouts, `vendor/`, `OUT_DIR` |
| Go | exclude GOROOT, the module cache, `vendor/`, `golang.org/x/*`, generated-code files |
| Zig | exclude the toolchain's `lib/`, the package cache, `vendor/`, `@cImport` output |

### 8.5 Hot/cold functions in M2 (M2-D18)

* `dwarf::ranges` indexes a split function only up to the end of the part that holds its entry.
  The code comment says: "Its other parts are not indexed: evidence there is not accepted, the
  same for every tool" (`crates/freshbench/src/dwarf.rs`).
* Admitting hot/cold rows into a headline table therefore admits rows with a known scoring gap.
* The `ranges_only` counter exists only in C's `prepare.rs`. The C++, Go, Rust and Zig
  preparation must count these rows the same way.
* Splitting is mostly GCC behaviour at -O2 and above. Clang and other LLVM compilers rarely or
  never split without profile data (from memory; verify). Go does not split.
* **Decided 2026-12-04 (owner), M2-D18 (a):** every part of a split function is indexed
  (`dwarf::ranges` and the evidence and boundary paths that read it) before `m2-cpp` is prepared.
  This is a SCORING change. It moves the scorer ids once, before any M2 publication, and the
  multi-range index must land before CPP-4's preparation runs.

## 9. Publication path for a corpus other than M1

**Revision 3 (2026-12-09): items 1-4 and the gate half of item 6 landed in #122.** The run list
is keyed by corpus id (`{"m1": [...]}`), the gate, the sweep plan and Pages read the population,
truth-file count, arches, page path and recompile column from `corpus/<id>/corpus.json` and the
manifest it pins (`ci/corpora.py`), and a corpus with `"recompile": false` publishes with no
recompile column. Item 5, a sample set per corpus, is not done. M1 is no longer published
(section 2), so the note in item 3 about M1's page no longer applies.

At revision 2, nothing but M1 could be published:

* `ci/leaderboard_gate.py` has `EXPECTED_TARGETS = 285875` and requires exactly 960 truth files.
* `ci/leaderboard_runs.json` has no corpus key.
* `pages.yml` builds one ranking from `corpus/m1`.
* C rows carry no corpus or language key, and M1 and `m2-c` would share a scorer id.

What is needed, in order:

1. **Corpus key.** Each `ci/leaderboard_runs.json` entry gains `corpus`; if it is absent, the
   corpus is `m1`. A run list may not mix corpora.
2. **Gate.** `leaderboard_gate.py` takes the corpus id and reads the expected target set and the
   truth-file count from that corpus's pinned manifest, not from constants. Every row must be a
   target of that corpus. That is what makes "never pooled" hold, because rows of M1 and `m2-c`
   cannot be told apart by scorer or language.
3. **Pages.** One ranking per corpus id, and M1's page stays where it is. A corpus page shows its
   key, revision, scorer id and row count.
4. **Sweep.** `ci/sweep_plan.py` and `sweep.yml` take a corpus manifest and its arch list. The
   population and `ARCHES` come from the corpus, not from M1.
5. **Sample set.** One per corpus (`m2-cpp-sample-v1`, ...), used for tool qualification
   (#96-D8, M2-D7).
6. **Recompile policy (M2-D20, decided 2026-12-04: as recommended).** The gate refuses any
   recompile line whose `not_measured_class` is `coverage`. So a non-C corpus publishes with
   **no recompile column at its first publication**, and its page states why: recompile is not
   defined for that language yet. The gate must accept a non-C corpus that has no
   `*.recompile.jsonl` files. That is implementation work in the same change as item 2. A
   per-language recompile definition (for example C++ with `fbcxx`) would be a later, separate
   decision.

## 10. Candidate supply

**Method.**

* Queries use GitHub's `search/repositories` with `per_page=1` and read `total_count`. Nothing
  was cloned.
* Common qualifiers: `stars:50..3000 fork:false archived:false template:false size:<=204800`.
* **Permissive** is the sum over the ten `license:` qualifiers of `enumerate_lang.py`.
* **OSI** (C only) adds `gpl-2.0 gpl-3.0 lgpl-2.1 lgpl-3.0 agpl-3.0 mpl-2.0 epl-2.0`. Other OSI
  ids were not queried, so the figure is a lower bound.
* **`other`** is `license:other`: GitHub's NOASSERTION and unlisted licences, which includes some
  dual-licensed repositories.
* The queries ran in two rounds, both on 2026-12-03 UTC: 14:40-14:54, then 15:14-15:19 for the
  2025-10-03 cutoff and `other`. No response had `incomplete_results`.
* A review re-ran 19 queries later. 16 were identical and 3 were higher by 1, so counts drift
  slowly.

| language | created >= 2025-01-01, all / permissive | >= 2025-07-01 | >= 2025-10-03 | >= 2026-01-01 | `other` at 2025-01-01 / 2025-10-03 / 2026-01-01 | `pushed:>=2024-12-03`, all |
|---|---:|---:|---:|---:|---:|---:|
| C | 2,904 / 1,115 (OSI >= 1,817) | 2,312 / 881 (OSI >= 1,481) | 2,040 / 771 (OSI >= 1,317) | 1,762 / 635 (OSI >= 1,138) | 364 / 306 / 278 | 13,105 |
| C++ | 4,193 / 1,903 | 3,332 / 1,509 | 2,964 / 1,333 | 2,589 / 1,162 | 464 / 363 / 324 | 17,964 |
| Go | 4,477 / 3,022 | 3,596 / 2,403 | 3,163 / 2,106 | 2,579 / 1,718 | 299 / 230 / 187 | 16,847 |
| Rust | 6,808 / 4,282 | 5,798 / 3,586 | 5,289 / 3,226 | 4,625 / 2,767 | 861 / 784 / 749 | 16,710 |
| Zig, `stars:50..3000` | 215 / 153 | 171 / 121 | 154 / 110 | 119 / 84 | 18 / 14 / 14 | 534 |
| Zig, `stars:10..3000` | 866 / 582 | 659 / 443 | 572 / 389 | 432 / 286 | not queried | not queried |

**Expected qualifiers.**

* **C** uses M1's unconditional rate. The 20th M1 project is at candidate rank 741, so the rate
  is 20 in 742 (2.7 %).
* **The others** use their pilots' all-tried yields: C++ 2 of 14, Go 5 of 24, Rust 2 of 88.
  Counted only up to the last qualifier, they would be 2 of 9, 5 of 23 and 2 of 78.
* Wilson 95 % lower bounds are in parentheses. All the samples are small.

| corpus | rate | 2025-01-01 | 2025-10-03 | 2026-01-01 | needed |
|---|---:|---:|---:|---:|---:|
| `m2-c` (OSI) | 2.7 % (1.8 %) | 49 (32) | 35 (23) | 31 (20) | 30 (M2-D4 a) |
| `m2-c` (permissive only, for comparison) | 2.7 % | 30 | 21 | 17 | |
| `m2-cpp` | 14 % (4.0 %) | 272 (76) | 190 (53) | **166 (47)** at the decided cutoff | 30 (CPP-1) |
| `m2-go` | 21 % (9.2 %) | 630 (279) | 439 (195) | 358 (159) | 30 |
| `m2-rust` | 2.3 % (0.6 %) | 97 (27) | 73 (20) | 63 (17) | 30 |
| `m2-zig`, 50+ / 10+ stars | unknown; at C++'s rate | 22 / 83 | 16 / 56 | 12 / 41 | up to 20 |

What the table says:

* C at 30 projects is feasible only on the expected rate, not at the lower bound. M2-D4 states
  the options.
* Rust's lower bound is under 30 at every cutoff. M2-D21 (b), counting `license:other` with a
  permissive `Cargo.toml`, adds up to 749 candidates at 2026-01-01.
* Zig needs a lower star floor or an earlier cutoff to reach 20, unless its yield is far above
  C++'s.

## 11. Cost and schedule

### 11.1 Builds

Measured from GitHub API job times:

* M1's build run 45460924446: 80 build jobs, 434 runner-minutes. Median job 4.3 min, longest
  15.2 min, wall clock 33 min. That is about 27 s per (project, build).
* M1's qualification run 45438761002: 162 jobs, 862.5 runner-minutes. Median job 3.9 min, wall
  clock 94 min, for 40 candidates on four arches. That is about 21.6 runner-minutes per
  candidate.
* The pilots recorded no build durations.

| corpus | screening (candidates x O0 builds) | qualified builds | min per build | runner-hours (paper estimate) |
|---|---|---:|---|---:|
| `m2-cpp` | about 210 x 4 | 360 | 1-3 (assumption) | 20-60 |
| `m2-c` | about 1,110 x 2 (x86-64 screen), then about 57 x 21.6 min (4-arch qualification, measured rate) | 720 | 0.45 (measured) | about 43 |
| `m2-go` | about 145 x 2 | 120 | 1-3 (assumption) | 7-20 |
| `m2-rust` | about 1,320 tried, about 800 built (35 of 88 failed at fetch), x 2 | 180 | 3-10 (assumption) | 90-295 |
| Zig pilot | 5-20 x 4 | 40 | 1-3 (assumption) | 1-6 |
| **all** | | | | **about 160-420** |

**Azure** (owner's notes, 2026-11-23):

* The subscription is Azure for Students. It has a **one-time credit of about $134, expiring
  2027-11-22**. How much remains is **unknown**.
* D4as_v4 costs $0.264 per hour in eastasia. A deallocated VM still pays for disk and IP.
* The DASv4 quota is 4 vCPU per region. That is **one D4as_v4 per region at a time**, in five
  allowed regions.
* Revision 1's "about 24 VM-hours" has no recorded source and is withdrawn.
* Even an untouched credit buys at most about 500 VM-hours, before disk and IP.

So builds run on GitHub Actions (CPP-5, M2-D15). Azure pays only for the Rust and Zig build-time
probes, and each VM is deleted afterwards with `fission-vm down linux`.

### 11.2 Sweeps

* Since 2026-12-09 M1 is not swept (section 2). Its row below is kept as the measured reference
  the M2 estimates scale from, and the sweep slot it took (about 18 h per sweep, one sweep at a
  time) is free for the M2 corpora. The count was measured at revision 2, before rev.ng left the
  sweeps (#137), and was not measured again.
* One M1 sweep was **3,596 jobs** (measured: `ci/sweep_plan.py` at `origin/main`,
  `--manifest corpus/m1/manifest.jsonl.gz --registry ci/tools.json`). The count rose because
  rev.ng is sharded four ways on every arch.
* That is 29 jobs per (project, arch) for an ordinary project. M1 also has one large project,
  whose builds are separate jobs.
* Cold job-hours are at most 18 h x 40 = 720. That is about 5.0 job-minutes per binary, or 9.1
  job-seconds per row.
* Pilot stripped binaries are larger than M1's mean of 311,906 bytes: C++ 1.9x, Rust 28x, Go 77x.

| corpus | jobs (29 x projects x arches, plus large-project splits) | binaries | cold job-hours, low / size-scaled high | cold wall clock at 40 |
|---|---:|---:|---|---|
| M1 (no longer swept) | 3,596 | 8,594 | 720 | about 18 h |
| `m2-cpp` | 1,740 | about 720 | 60-83 / 114 | about 1.5-3 h |
| `m2-c` | about 3,500, plus 1,392 per large project | about 6,500 | about 540 | about 13.5 h |
| `m2-go` | 1,740 | about 144 | 12-35 / 925 | about 0.3-23 h |
| `m2-rust` | 1,740 | about 360 | 30-42 / 850 | about 0.75-21 h |
| `m2-zig` | 1,160 | unknown | | unknown |

Rules for these sweeps:

* Each corpus is swept on its own, never beside another sweep.
* Before the Go and Rust sizes are final, one pilot binary per language goes through every
  registered tool. That measures the per-binary cost the size-scaled bound only guesses at; it
  is the still-open half of #96-D9 (c).

### 11.3 Hugging Face

* Measured: `sjkim1127/freshbench-v2` uses 13,843,892,450 bytes (API `usedStorage`).
* Documented limits (`huggingface.co/docs/hub/storage-limits`, read 2026-12-04):
  * A free user or organisation gets "Best-effort" public storage, with "Beyond the first few
    gigabytes … If you need substantial storage space, you will need to upgrade to PRO, Team or
    Enterprise".
  * PRO gets up to 10 TB of public storage.
  * A repository should stay under 100k files, and a folder must stay under 10k entries.

| corpus | bytes per (project, build) | units | storage (paper estimate) | files (paper estimate) |
|---|---:|---:|---:|---:|
| `m2-cpp` | 24.1 MB (pilot) | 360 | about 8.7 GB | about 4,100 |
| `m2-c` | 14.1 MB (M1) | 720 | about 10.2 GB | about 22,000 |
| `m2-go` | 98.2 MB (pilot) | 120 | about 11.8 GB | about 1,200 |
| `m2-rust` | 426.7 MB (pilot) | 180 | about 77 GB | about 1,900 |
| `m2-zig` | unknown | 160 | unknown | unknown |
| **total** | | | **about 108 GB** (about 122 GB with today's) | **about 29,000** (about 59,000 with M1 and pilots) |

* About 122 GB on a free account risks the best-effort limit. The owner decided (M2-D19,
  2026-12-04) to stay on the free plan for now, with one dataset repository per corpus
  (`sjkim1127/freshbench-m2-<lang>`), and to revisit before the Rust and Go uploads.
* Known risks of the free plan (Hugging Face storage-limits page):
  * public storage is best-effort beyond the first few gigabytes;
  * a repository should stay under 100k files;
  * a folder must stay under 10k entries.
* One repository per corpus keeps every M2 corpus far under the file limits: the largest
  estimate is `m2-c` at about 22,000 files. The size risk is Rust (about 77 GB) and Go (about
  11.8 GB).
* **Future work: making Rust and Go fit the free plan.** Each option needs its own measurement.
  * Drop dependency-crate debuginfo with `[profile.*.package."*"] debug = false`, which keeps
    full debuginfo only for workspace crates. The Rust pilot's unstripped binaries are
    2,395,642,400 bytes against 105,890,736 stripped, so about 95 % of the bytes are DWARF and
    symbols. Measure the size, and check that project code and its DWARF are unchanged.
  * `--compress-debug-sections`. Check that FreshBench's readers handle it: `dwarf.rs` reads
    sections through `object`'s `uncompressed_data()` (seen at three call sites), but neither the
    full read path nor the tools' readers were tested on compressed sections.
  * Exclude build-helper binaries such as `xtask` from the binaries built, by a rule fixed in
    advance.
  * Go: the pilot averages 98 MB per (project, build); its DWARF share was not measured.
* `m2-cpp` alone adds about 8.7 GB.
* The owner creates each corpus's repository and uploads it with the owner's own credentials:
  the corpus files, the truth artifact and the RE-truth pack (none for Go).

## 12. Decisions: shared and for the other languages

Each item gives options and a *Recommend* line. M2-D7, M2-D18 and M2-D20 were decided on
2026-12-04 (owner: "권고대로", as recommended), and M2-D19 on the same day (owner: "당분간 무료로
유지", stay free for now). Each says so. Every other item here is not decided.
CPP-1 to CPP-9 are in section 5.

**M2-D1. Zig.**
* (a) A full workstream.
* (b) A 5-project, build-only pilot on x86-64 with all four modes. It measures grammar coverage,
  DWARF join, the comptime-ineligible share, build control (6.5), build time and binary size.
* (c) Later.

*Recommend (b).*

*Superseded 2026-12-21 by the owner's order "전 언어 병렬" (all languages in parallel; status).*
Zig is a corpus workstream, (a). Because the pilot does not run, the `m2-zig` qualification gate
records per candidate what (b) would have measured: whether the build mode and flags could be
imposed, the backend, DWARF, relocations and the binaries found. Grammar coverage and the
comptime-ineligible share are measured before truth is built, not before qualification.

**M2-D2. What M2 is as an artifact.**
* (a) One frozen corpus per language (`m2-<lang>`), with "M2" as the umbrella name.
* (b) One M2, frozen once all languages exist.

*Recommend (a).* It is already decided for C++ (CPP-9). (b) cannot freeze while corpora publish
at different times.

**M2-D3. Projects for Go, Rust and Zig.**
* (a) Go 30, Rust 30, Zig up to 20 after its pilot.
* (b) 20 each.
* (c) #96-D9's 8 each, after a scored pilot.

*Recommend (a)*, confirmed after the per-binary cost probe (11.2). **Departs** from #96-D9.

**M2-D4. C supply.**
* (a) 30 projects, M1's minimum of 300, cutoff 2025-10-03. About 35 qualifiers are expected (23
  at the lower bound). The corpus is the first 30 in hash order, or all qualifiers if fewer.
* (b) 40 projects at cutoff 2025-01-01. About 49 are expected, but the corpus would not postdate
  the later LLM4Decompile releases.
* (c) 40 projects at 2025-10-03, with the minimum lowered to 150. The yield at 150 is unmeasured.
* (d) Measure first: screen about 300 candidates at 2025-10-03, recording eligible counts, then
  fix N and the minimum before any full-matrix build. This stays tool-blind.

*Recommend (a)*, keeping (d)'s recording as evidence. Screening covers about 1,110 candidates.

**M2-D5. C build matrix.**
* (a) M1's 48 builds.
* (b) 24 builds: gcc and clang at O0, O2 and Os.
* (c) 32 builds: O0, O2, O3 and Os.

*Recommend (b).*
* It costs per project what M1 costs, with 1.5x M1's projects.
* Revision 2 added "M1 keeps measuring O1, O3 and O2-noinline". Since M1 is no longer swept
  (2026-12-09), that is no longer true: under (b), no published table measures O1, O3 or
  O2-noinline. (c) keeps O3 at 32 builds. The recommendation stays (b) on cost, but this loss is
  now part of the choice.
* O0/O2/Os lines up with the C++ and Rust levels. Go (`-N -l`/default) and Zig (four modes) have
  their own levels, and no table is compared with another.

**M2-D6. Architectures for Go, Rust and Zig.**
* (a) x86-64 and AArch64.
* (b) All four.

*Recommend (a)*, which restates #96 6.2 (already decided).

**M2-D7. Tool qualification threshold (#96-D8).**
* (a) 50 % of the corpus's sample-set rows with valid line mappings, the same for every non-C
  corpus.
* (b) 25 %.
* (c) A number per language.

*Recommend (a).*
* It applies to `m2-cpp`, `m2-go`, `m2-rust` and `m2-zig`, and is measured on the corpus's
  `m2-<lang>-sample-v1` (CPP-8's rule).
* C corpora (M1, `m2-c`) keep today's rule: every registered tool is declared for C, because a
  missing `languages` means `["c"]` (#96 10.2).

*Decided 2026-12-04 (owner): as recommended.* Option (a): a tool joins a non-C corpus's table when at least 50 % of that corpus's
`m2-<lang>-sample-v1` rows return code with valid line mappings. The same number applies to every
non-C corpus. C keeps today's rule. `freshbench qualify-language --min-share 0.5` replaces
`threshold_unset`.

**M2-D8. Path rules for code tools may already know** (8.4).
* (a) Path rules only.
* (b) Path rules plus #96 6.1's list of top crates and modules.

*Recommend (a).* **Departs** from #96 6.1's list: a path is a fact of the build, while a
popularity list is a judgement.

**M2-D9. Relocations for C, Rust and Zig.**
* (a) `-Wl,--emit-relocs` wherever the linker supports it, with `-ffunction-sections` for C. Go is
  `not_measured`; Zig follows M2-D13.
* (b) The same without `-ffunction-sections`.
* (c) A truth-only rebuild later.

*Recommend (a).*

**M2-D10. Cutoff for C, Go, Rust and Zig.**
* (a) 2026-01-01, as for C++.
* (b) 2025-10-03.
* (c) 2025-01-01.

*Superseded 2026-12-21 (owner: "신선도 cutoff 폐지"; status, section 8.0).* No rule that is not
yet fixed has a creation or root-commit cutoff.

*Recommendation before the decision:* (b) for C, because of supply (M2-D4), and (a) for Go and
Rust. Decide Zig after its pilot; it has 84 candidates at 2026-01-01 with 50+ stars. **Departs**
from #96 6.1's pushed window.

**M2-D11. Order after C++.**
* (a) C++ (decided), then C once M2-D4 is answered, since C needs no new code; then Go, then
  Rust; the Zig pilot beside Go.
* (b) C++, Go, Rust, and C last.

*Decided 2026-12-21: neither; all workstreams in parallel* (owner: "전 언어 병렬"; status). Each
language's selection and qualification change is opened at the same time and proceeds at its own
pace; no language waits for another.

*Recommendation before the decision: (a).* If M2-D4 stays open, Go moves ahead of C. Since 2026-12-09 this matters more:
M1 is no longer published, so until `m2-c` exists FreshBench has no C table, and C is the
language every registered tool supports.

**M2-D12. The C headline.**
* (a) M1 stays the headline until `m2-c` is published. The owner then chooses which C corpus
  heads the C page. Each is a separate ranking under its own corpus key, never pooled.
* (b) `m2-c` replaces M1 as the headline on publication.
* (c) Pool the two.

*Recommend (a).* It needs section 9, items 1-3. (c) mixes two selection rules in one denominator.

*Settled 2026-12-09 by the owner's M1 decision (section 2, message 4).* M1 is not published, so
(a) and (c) no longer apply: `m2-c` is the C table when it is published, and until then there is
none. M1's frozen data stays available; publishing an M1 table later would be a new owner
decision.

**M2-D13. Zig build control.**
* (a) A `zig` wrapper that adds `-fllvm`, the relocation and section flags, and the mode, if the
  pilot shows the build runner can be intercepted.
* (b) `build.zig` edits, under an explicit "build configuration only" rule.
* (c) Project defaults only.

*Recommend*: decide after the pilot's probe, leaning towards (a) because it mirrors `fbcc`.

**M2-D14. Rust projects without `Cargo.lock`.**
* (a) Not qualified.
* (b) Generate a lockfile at fetch time and record it.

*Recommend (a).* This overlaps #96 6.1's lock-pinned tree.

**M2-D15. Where builds run.**
* (a) GitHub Actions; Azure for probes only.
* (b) Azure.

*Recommend (a).* (b) is limited to one VM per region and an unknown remaining credit.

**M2-D16. Freshness metadata.**
* (a) `root_commit_at` for every candidate and `first_seen_at` for selected rows.
* (b) Repository dates only.

*Recommend (a).* The root-commit date is already required by CPP-2.

**M2-D17. Fingerprint lists.**
* (a) M1 and DecBench for C. Other corpora only when named and pinned locally.
* (b) Attempt general corpora.

*Recommend (a).*

**M2-D18. Hot/cold rows.**
* (a) Index every part of a split function in `dwarf::ranges` before `m2-cpp` is prepared. This is
  a SCORING change and moves the scorer ids once, before any publication.
* (b) Admit them and report them as a stratum, outside the headline.
* (c) Exclude them from M2 too.

*Recommend (a).* It must be settled before CPP-4's preparation runs.

*Decided 2026-12-04 (owner): as recommended.* Option (a): every part of a split (hot/cold) function is indexed
first. The multi-range index lands before `m2-cpp` is prepared (8.5).

**M2-D19. Hugging Face storage.**
* (a) A PRO plan (up to 10 TB public) or a Team organisation.
* (b) Stay on the free tier and rely on best-effort for about 122 GB.
* (c) One dataset repository per corpus, on top of (a).

*Recommend (a) with (c).*

*Decided 2026-12-04 (owner): free plan for now, one repo per corpus; revisit before the Rust/Go uploads (Rust pilot: 2,396 MB unstripped vs 106 MB stripped, ~95% DWARF).*
The free plan's known risks and the future work for Rust and Go are in 11.3.

**M2-D20. Recompile for non-C corpora.**
* (a) No recompile column for non-C corpora, stated on the page, and the gate accepts the absence
  for them.
* (b) Define recompile per language (C++ with `fbcxx`).

*Recommend (a)* for the first publication.

*Decided 2026-12-04 (owner): as recommended.* Option (a): non-C corpora publish with no recompile column at their
first publication, the page states why, and the gate accepts the absence for them (section 9,
item 6).

**M2-D21. Rust repositories with `license:other`.**
* (a) Exclude them, as M1 excludes NOASSERTION.
* (b) Admit them when the repository's `Cargo.toml` states a permissive SPDX expression.

*Superseded 2026-12-21 (owner: "OSI 승인 전체"; status).* Every rule that is not yet fixed
enumerated `license:other` and left the decision to the licence text gate `osi-v1`. Since M2-D25
(2026-12-22) that gate is gone and `other` (NOASSERTION) is not admitted: option (a), for every
language. A declared `Cargo.toml` expression is still not read.

*Recommendation before the decision: (b)*, for Rust only: the manifest's licence is the crate's
declared fact.

**M2-D22. Well-known projects without hand-picking: popularity strata.** *Decided 2026-12-21
(owner: "M2-D22 인기 층 권고대로 진행해"): (b), with the bands below fixed in every open rule.*
The owner added that contamination is only ever an estimate ("어차피 오염은 우리가 추정일뿐"),
which section 8.0 now states. With no
cutoff and no star cap, a single hash order over every candidate with 50 or more stars would
mostly draw small projects. Measured on 2026-12-21: C has 769 repositories with more than 3,000
stars, C++ 1,095, Go 1,533, Rust 980, Zig 20 and Swift 441. Each is a small share of its
language's 50+ star pool, so a project of the target 30 would rarely be well known.
* (a) One hash order over all candidates with 50+ stars.
* (b) Popularity strata. The candidates are split by stars into bands fixed in the rule: 50-499,
  500-4,999 and 5,000 or more (the bands the owner accepted). Each band gets an equal share of the project target,
  filled in hash order within the band. Short bands are reported and never filled from another
  band. This is the same mechanism as the size strata of `rfc-stratification.md`, and it stays
  one population with one headline.
* (c) A list of well-known projects. **Not admissible**: it is hand-picking (`selection/AGENTS.md`).

*Recommendation before the decision: (b).* Stars are recorded at enumeration time and pinned in the candidate snapshot, so
the band of a candidate never changes afterwards. Stars measure popularity, not quality or
difficulty. The report says that, and shows each band's rows next to the headline.
*Exception, `m2-c` (owner, 2026-12-28):* after 29 windows the 50-499 band had 4 qualifiers from its
whole pinned prefix of 1,000. The owner judged the hurdle too high and moved its 6 unfilled places to
the other two bands (4, 13, 13; `share_amendment` in `selection/m2-c/rule.json`). The walk and the
gates are unchanged, verdicts existed when it was decided, and the corpus keeps its id. The other
corpora keep equal shares.

**M2-D23. Repository size cap and build budgets.** *Decided in direction 2026-12-21 (owner:
"상한 상향 + 크기 층화"); numbers proposed.* `max_size_kb` rises from 204,800 to 2,097,152 (2 GiB).
Measured on 2026-12-21, repositories with more than 3,000 stars and over 200 MB are C 126, C++ 273,
Go 169, Rust 171, Zig 3 and Swift 46. The build budget and the build output caps
(`max_build_output_bytes`, `max_build_output_files`) are set per language from one measured build
of a candidate in the top size band, before the rule is fixed. Budgets bound runner time only and never
enter a score. A project that exceeds a budget gets a verdict, never
a silent drop. The row cap per (project, build) is unchanged, so a large project does not get more
rows than a small one.
*Go is measured (2026-12-22, run 51102774809):* `selection/m2-go/rule.json` holds the maxima, and each
of its budgets is at least 1.5 times them. The same workflow gave no usable build budget for C or C++:
almost no large project built (runs 51084901757 and 51060180970), and `build_project` stopped any single
command after 1,500 s whatever the budget was (M2-D29). Those numbers stay paper estimates.
*The Rust image pull is measured (2026-12-24):* `selection/m2-rust/rule.json` `budget_s.pull` is
600 s (was 480 s) in both budget sets. A screen pull took 302 s in one measurement and 269 s in the
next (run 51478759122), and 1.5 times either rounds up to 600 s; in the second run one build job's
image step was also cut at 480 s three times. The build job's image step uses the same limit, so
`build_job_overhead` is 1,980 s. The other Rust budgets are unchanged.
An earlier measurement (run 51259100754) had one screen pull of 706 s among its 106, the next
longest taking 343 s; 1.5 times it would round up to 1,200 s. The limit is not raised to that: the
recorded time covers every attempt of the pull, so it may include a failed one, and the same
candidate took 258 s and 269 s in the two later measurements. A pull cut at 600 s is run again.

**M2-D24. Corresponding source for every project.** *Proposed; required by the "OSI 승인
전체" decision.* The gate reads no licence text (M2-D25), so it does not know which trees hold
copyleft code. For every project, whatever its licence, the corpus on Hugging Face therefore also
holds:
* an archive of the exact source tree that was built, at the pinned commit, with the vendored or
  fetched dependencies the build used;
* the build scripts, meaning the rule, the image digest and the build command;
* every licence file of the project and of its dependencies, as the screen collected them.

The archive is recorded in the manifest with its sha256, like every other corpus file. No binary is
uploaded before its project's archive. The archive is corpus data on Hugging Face, never in git.

**M2-D25. The licence gate reads GitHub's detected licence, not licence texts.** *Decided 2026-12-22
(owner: "라이선스 검사기는 좀 버리자"; the reading below is this change's, stated in its PR).* The
`osi-v1` gate of #286 required every licence file of a tree to be whole canonical OSI texts. On
large projects it refused correct ones over a short heading or a pointer line: `godot` (MIT) and
`kubernetes` (Apache-2.0) failed. It is removed, before any verdict was made under it. The gate
`github-osi` (`build/m2_qualify.py`) of the six open rules replaces it:
* **Project.** The licence GitHub detected for the repository, pinned in the snapshot row, must be
  one of the rule's `candidates.licenses`. NOASSERTION, or any other id, is `license_not_osi` before
  the clone. The snapshots were taken with `other` included and are unchanged; those rows fail here.
  The tree must have a licence file (`no_license_text`).
* **Dependencies.** Every fetched dependency must have a licence file ("라이센스가 없는거는 그냥
  버려", 2026-12-22); one without is `dependency_license_missing`. A manifest's licence field is not
  accepted in its place. The file is not read.
* **Records.** The licence files of the project and of each dependency are collected and recorded,
  and ship with the corpus.

*Limitation.* GitHub's detection reads only the repository's own licence file. A non-OSI licence on
code vendored inside a repository, or on a dependency, is **not detected**, so a published binary
may contain such code. The recorded licence files and the source archive (M2-D24) let a reader
check. The pages of these corpora must say this. `m2-cpp` r1 keeps its own gate (`cpp7`,
`build/m2_license.py`), and its verdicts stay as recorded.

**M2-D26. Rust: only the crates of the Linux builds are held to the licence-file gate.** *Decided
2026-12-22 (owner, on the recommendation to narrow it).* `cargo vendor` writes the crates of every
platform. A Windows-only or macOS-only crate without a licence file therefore failed a project whose
binaries never contain it. Now:
* **Used** is what `cargo metadata --filter-platform` resolves for the rule's targets, build and
  dev-dependencies included. Each of those crates still needs a licence file (M2-D25).
  *Changed 2026-12-24 by M2-D33: dev-dependencies are no longer used crates.*
* **Every other crate is left out of the tree.** Its files are removed, so nothing of it ships. cargo
  resolves the lock file over every locked package, so a stub written by FreshBench takes its place:
  the name, version, features and dependency tables, a `compile_error!` for source, and FreshBench's
  own licence. A build that did use such a crate fails; it cannot pass unnoticed.
* **Records.** `excluded_crates` lists the stubs. The source archive (M2-D24) is the tree with them.

*What it does not do.* Measured 2026-12-22 on the five of the ten largest candidates that had failed
this gate (`difftastic`, `microsandbox`, `fframes`, `ardia`, `noir`): 14 to 204 crates were left out of
each, and all five still fail, on crates the Linux builds do use (`tree-sitter-*`, `accesskit`, `phf`).

**M2-D33. Rust: compiled crates only, and a licence file may come from the upstream repository.**
*Decided 2026-12-24 (owner, "A+B 둘 다 적용해서 PR 올려", on the measurement below).* In the budget
measurement of 2026-12-23 (run 51389940127) 10 of 200 screened candidates passed the screen and 84
failed `dependency_license_missing`. Two changes to `build/m2_qualify_rust.py`; neither accepts a
declared licence:
* **Compiled crates.** A crate is held to the gate when the builds compile it: what the workspace
  members reach over normal and build dependencies in the resolve graph, for the rule's targets.
  `cargo build --release --bins --workspace` compiles no dev-dependency, so a crate only those reach is
  left out of the tree with a stub, as M2-D26 does for other platforms' crates.
* **The upstream repository's licence file.** Many crates are published from a repository that has a
  licence file their package lacks. For a registry crate without one, the files are taken at the commit
  cargo recorded at publish (`.cargo_vcs_info.json`, pinned by the crate's checksum), from the crate's
  directory in the GitHub repository its `Cargo.toml` names or the nearest directory above it. They are
  added under `vendor/<crate>/freshbench-upstream-license/`, ship with the corpus and are recorded with
  their origin (`upstream`: repository, commit, directory, files). A repository or commit that is not
  there leaves the crate without a file; one that cannot be fetched is `upstream_fetch_failed`
  (infrastructure). Preparation is unchanged: the files are inside the crate's directory, where
  `licence_evidence` looks, so no scorer id moves.

*What it does not do.* The crate's link to that repository and commit is the publisher's own statement,
and the files there are not compared with the crate. The file is not read (M2-D24), so a parent
directory's file may state another crate's licence. Git dependencies and repositories outside GitHub get
nothing from upstream.

*Measured 2026-12-24.* The screen of this change on the 84 candidates that had failed the gate, with
local `cargo` in place of the pinned image (vendoring and metadata only): 25 pass and 59 still have a
compiled crate without a file (most often `fxhash`, `hexf-parse`, `zune-inflate`). 18 of the 25 use upstream
files, 82 crates in all. With the 10 that passed before, 35 of 200 screened candidates pass the screen;
the builds and the function floor still follow.

**M2-D27. Zig: several pinned releases, one per candidate.** *Decided 2026-12-22 (owner, on the
recommendation to support more than one); the choice rule and the oldest series are proposed in
`selection/m2-zig/rule.json`.* 6.5 and the first rule pinned 0.17.1 alone. In the budget measurement of
2026-12-22 (run 51038574125) four of the five Zig projects built stopped in a `build.zig` written for
another Zig. Now:
* **Pinned:** 0.15.2, 0.16.0 and 0.17.1, the last release of each series from 0.15 on. Earlier ones
  cannot fetch a lazy package without running the candidate's build script on the runner.
* **Choice:** the oldest pinned release not below the manifest's `minimum_zig_version`; without one,
  the newest pinned series released by the pinned commit's date. It is made before anything is fetched
  or built. No outcome changes it and no second release is tried, so it is not a repair loop.
* **Records:** each candidate's release and what chose it. A result over `m2-zig` covers binaries of
  up to three compilers and says so; a difference between them is not a difference between projects.

*What it does not do.* A project written for a series before 0.15 or for 0.18-dev still fails, and so
does one whose manifest states a minimum older than what its code needs.

**M2-D28. C and C++: what counts as a build's binaries.** *Decided 2026-12-23 (owner, on the
recommendation to fix both).* The budget measurement of 2026-12-22 (run 51060180970) rejected nine
C++ builds from seven projects as `no_rela_text` after a successful GCC `-O0` build. Two of the
causes were the gate's own:
* **Committed binaries.** `build_project` collects every ELF file of the target left in the tree,
  including those the repository commits (`openvr`, `MxEngine`, `chrono`, `Ray`, `WickedEngine`). With
  `exclude_prebuilt` a collected file whose sha256 is that of an ELF file in the screened tree is
  dropped before any gate, the count, the strip and the artifact, and is recorded as `prebuilt`. The
  comparison is by bytes, so a copy the build installed elsewhere is dropped too.
* **C in a C++ project.** The wrapper gave the relocation-truth flags to C++ only, so a C test
  (`llama.cpp`) or a bundled C library (`MxEngine`) had no `.rela.text`. With `c_relocations` the driver
  sets `FB_C_RELOC_TRUTH=1`; `build.json` records it (`cc_fb_version`), and an image whose wrapper lacks
  the switch is refused. It is a rule key and not an `ENV` of the image, because Go, Rust and Zig share
  that image. `m2-cpp-r2` therefore has a pin of its own, `BUILD_IMAGE_CPP_R2`.

`m2-cpp-r2` sets both keys and `m2-c` the first (its image already sets the switch). A rule without
them, `m2-cpp` r1, behaves as before, and its verdicts stay as recorded.

*What it does not do.* A prebuilt file the build changes (strips, patches) or unpacks from an archive
is still taken for build output. A program built without the wrapper (`ultimatepp`'s `umk`) still
fails, as it should. Of the seven projects only `MxEngine` got past the GCC `-O0` build on both
architectures with binaries of its own, so this adds few qualifiers among large projects.

**M2-D29. A build is cut by its budget only, and what cannot be built is refused first.** *Decided
2026-12-23 (owner, on the recommendation).* From the C and C++ measurements of 2026-12-22 (runs
51084901757 and 51060180970):
* **One limit.** The builders stopped a single command after 1,500 s (C and C++), 1,800 s (Go) or
  3,000 s (Rust), whatever the rule's build budget was, and the cut became `build_failed`. The drivers
  of the open rules now pass the budget as `FB_STEP_TIMEOUT`, so the budget is the only limit, and a cut
  is `build_timeout`. An image whose builder cut a command at its own limit is refused, and the image
  workflows check for the switch before they push.
* **`no_build_system`.** 37 of the 64 C and 20 of the 64 C++ projects have no file in their root that
  `build_project` builds from, and each took a job per architecture to say so. With
  `require_build_system` (`m2-c`, `m2-cpp-r2`) the screen says it. The files are `build_project`'s own
  list, so no project that could have been built is refused; only the name of the verdict changes.
* **Measuring in selection order.** `measure-m2-budgets.yml` can take the first candidates of the rule's
  first qualification window instead of the largest repositories. It shows what a qualification will
  meet. Its maxima can raise a budget and never lower one.

`m2-cpp` r1 and the pilots pass no limit, so their builders and verdicts are what they were.

*What it does not do.* A project whose build file is in a subdirectory, or that needs a library the
image does not have, still fails.

**M2-D30. Go: a replaced module is admitted when what replaces it is fixed.** *Decided 2026-12-23
(owner, together with the Go scorer id change it causes).* The gate refused every `replace` that
reached the build (`dependency_replaced`), which dropped 42 of the 200 candidates of the budget
measurement (run 51102774809). None of the 42 pointed outside its repository. Now:
* a replacement by a module at a version is admitted (go.sum fixes its content), and so is one by a
  directory inside the repository (the pinned commit fixes it). A path that leaves the repository, by
  its text or through a link, and anything else is still `dependency_replaced`;
* the licence-file gate (M2-D25) looks at the code that is compiled: `vendor/<module>` holds the
  replacement's files. A directory of the repository without a licence file of its own is covered by
  the nearest one above it in the repository, never across a submodule's root, and the record names
  these files (`repository_files`);
* `prepare-go` admits a replaced module only with the same replacement in the build record and in the
  qualification record. It also stops reading the SPDX records of the licence text gate, which M2-D25
  dropped: with them no `m2-go` project could have been prepared. It checks the `github-osi` record
  instead: the project's detected licence, and a licence file in the tree for every compiled module.

*What it does not do.* Code from a replaced module, a directory of the repository included, is a
dependency and not project-owned, so it gives no rows. `prepare-go` sees the source archive, which has
no submodule marks, so the submodule boundary is checked in qualification only. How many of the 42 now
qualify is not measured: the other gates still apply to them.

**M2-D31. Three defects of our builders.** *Decided 2026-12-23 (owner,
on the recommendation to fix them).* Found in the C measurement in selection order (run 51235449885)
and reproduced on projects of our own in the image.
* **Compiler names in a cross build.** `<triplet>-gcc`, `-cc`, `-clang`, `-g++`, `-c++` and `-clang++`
  were links to the wrapper, which reads the compiler and the language from the name it runs under. 9
  of the 12 pairs of name and configuration ran another compiler or the other language: in a clang
  build `-gcc` ran GCC, in a gcc build `-clang` ran Clang, and every `-g++`, `-c++` and `-clang++`
  compiled with GCC's C driver. Code of the other compiler is not counted (the producer check), so its
  functions were dropped, counted only as `x_producer`, and a configure test that failed under the
  wrong compiler could change what a clang build contains. `OpenDUNE` failed its three cross clang builds. The names are now
  scripts that run the wrapper. M1 is not affected: all 195,455 project compile units of its 8,594
  unstripped binaries name their configuration's compiler family, version and `-O` level and carry
  the wrapper's `-g -fno-builtin` (read from the published files by range requests, so their hashes
  were not checked).
* **Bytes that are not UTF-8.** Build output, a compiler argument, a file name or an ELF section name
  that is not UTF-8 crashed the builder, the wrapper or `fb_postbuild`. A crashed builder leaves no
  record, which was `build_failed`, so a build that succeeds but prints such a byte was lost. In the
  measurement it happened on `cc65` (aarch64), while reading the error of a build that was already
  failing: the record of the failing step was lost, not the build. Build output is now read as U+FFFD
  by all three builders and the drivers, and so are compiler arguments and file names in C and C++
  builds (a section name gets escapes). A collected binary whose flattened path is longer than a file
  name holds, which crashed too, is cut and ends in a hash. A builder that crashes for any other
  reason exits 70, which is `infrastructure_error`.
* **`autogen.sh`.** A script that runs `./configure` itself ran it without `--host`, and a target
  program does not run on the build host (`aircrack-ng`, aarch64 and armv7). In a cross build only, a
  failed `autogen.sh` runs once more from a clean copy, with a `CONFIG_SITE` file that names the target
  to a configure that was given none. The `./configure --host` that follows is unchanged. This relies
  on autoconf taking `host_alias` from a site file, which its manual does not promise, so the image
  smoke test fails if an image's autoconf stops doing it.

An image has the fix once it is rebuilt and repinned. `m2-cpp` r1 and M1 keep their pinned images.
Before a push, `build/builder_smoke.py` builds the three cases with the image's own compilers and
autoconf.

*What it does not do.* A name that is not UTF-8 among a Go build's source files or a Rust build's
vendored files still crashes that builder, now as `infrastructure_error`. Other failures seen in the
same measurement are open:
`$CC -v` fails because the wrapper adds a linker flag, a hand-written configure that words its rejection of `--host`
differently gets no fallback, the added `-fno-builtin` breaks a link that leaves out `-lm`, and a
compile that names `gcc` itself in a native build bypasses the wrapper.

**M2-D32. More architectures for the language corpora.** *Decided 2026-12-23 (owner).* i686,
ARMv7, RISC-V 64, MIPS and PowerPC are added to C++, Rust, Go, Zig and Swift where a toolchain
exists, with a project accepted per architecture. Amends M2-D6 and CPP-3 for the new architectures.
Design and blockers: `rfc-m2-architectures.md`. No rule is amended yet.

## 13. Implementation order

Each step is its own PR. Nothing is dispatched before its decisions are taken.

State at revision 3 (2026-12-09), checked on `main` at `8d8d1aa`:

| step | state |
|---|---|
| 1. Corpus dimension | **done**: #122 (run list, gate, Pages, sweep plan per `corpus.json`; no recompile column when `"recompile": false`), #123 (multi-range hot/cold index, M2-D18) |
| 2. `m2-cpp` | **partly done**: #121 (`enumerate_created.py`, `selection/m2-cpp/` candidates and `rule.json`, the root-commit fetch, `qualify-m2-cpp.yml` with x86-64 and AArch64 builds and the `.rela.text` check); `prepare --rule` and the 150-row cap in #123. **Not done:** the image (`BUILD_IMAGE_LANG` in `ci/pins.env` is empty), any qualification window, assembly and `prepare`, truth, the per-corpus sample set; RE truth for `m2-cpp` (`re-truth build` landed in #126 for M1; its use on `m2-cpp` is not checked here). The order is in `corpus/m2-cpp/README.md` |
| 3-6 | not started |

Since M1 is no longer swept (section 2), no M1 work stands in the way of these steps.

State at revision 4 (2026-12-21), checked on `main` at `d0a1149`:

| step | state |
|---|---|
| 2. `m2-cpp` | image built and pinned (`ci/pins.env`, `corpus/m2-cpp/toolchains.txt`); thirteen qualification windows run: 915 of 1,152 candidates tried, 9 qualify. Stopped for the audit and `m2-cpp-r2` (status) |
| 3. Probes | Zig's build-only pilot is replaced by the per-candidate measurements of its qualification gate (M2-D1, superseded). Still pending: one pilot binary per language through every registered tool (11.2), the Rust and Zig build-time probes, and the Zig grammar probe |
| 6. Other workstreams | C, Go, Rust, Zig and Swift started in parallel (M2-D11, decided), each in its own change |
| Candidate scope (second set of 2026-12-21) | every open rule drops its cutoff and star cap, takes the licence GitHub detected (`github-osi`, M2-D25; the `osi-v1` text gate of #286 was removed), M2-D22's popularity strata, M2-D23's size cap and the `strata` of `rfc-stratification.md`, and regenerates its candidate snapshot before any verdict. Packing of corresponding source (M2-D24) lands before the first upload |

M1 retirement on the site (the `m1-sample-v1` dashboard and ranking) is its own change.

1. **Corpus dimension** (section 9, items 1-4):
   * `corpus` in the run list;
   * the gate's population read from the corpus manifest;
   * one Pages ranking per corpus;
   * a corpus parameter for `sweep_plan.py` and `sweep.yml`.

   `m2-cpp` also needs two things first: the multi-range hot/cold index (M2-D18, decided) and the
   root-commit fetch step. The gate must also accept a non-C corpus without recompile files
   (M2-D20, decided).
2. **`m2-cpp`** (decided):
   * `enumerate_lang.py` with `created:`, and the committed candidate file;
   * a rule file with CPP-1 to CPP-8;
   * the image pinned by digest;
   * AArch64 in `lang_pilot.py`'s matrix (or a successor), and the `.rela.text` check;
   * qualification on GitHub Actions, then the 12 builds, then `pilot prepare` into a corpus;
   * the truth artifact, the RE-truth pack, and `sample.jsonl` (`m2-cpp-sample-v1`).
3. **Probes:**
   * one pilot binary per language through every registered tool (11.2);
   * the Rust and Zig build-time probes on Azure;
   * the Zig build-control and grammar probes (M2-D1, M2-D13).
4. **Upload `m2-cpp`.** The owner creates `sjkim1127/freshbench-m2-cpp` (free plan, M2-D19) and
   uploads to it. `corpus/m2-cpp/README.md` pins the revision, and the manifest is verified on the
   downloaded tree.
5. **Qualify tools, sweep, publish.** Tool qualification on `m2-cpp-sample-v1` at the 50 %
   threshold (M2-D7), then the first `m2-cpp` sweep. Publication follows with no recompile
   column (M2-D20).
6. **The next workstreams**, in parallel (M2-D11, decided 2026-12-21). Each repeats steps 2, 4 and 5 with its own
   decisions.

## 14. Changes after review

Each point of the review of `fdd6da0` was verified before the text changed.

* **C yield.** Confirmed in `selection/corpus100.json` and `candidates.json`: the unconditional
  rate is 2.7 %, not 50 %.
  * C supply is now M2-D4, and C goes from 40 projects to 30.
  * C's screening is about 1,110 candidates, not 80.
  * The 4-arch step passed 21 of 40.
* **Pilot yields** in the prose are now 2/14, 5/24 and 2/88, by index count.
* **Qualification run 45438761002:** 162 jobs, 862.5 runner-minutes.
* **Clone depth.** `--depth 1` is confirmed in `ci/qualify_arch.sh` and `build/lang_pilot.py`.
  A root-commit fetch step was added, and `first_seen_at` is costed higher.
* **Sweep jobs:** 3,596 at `origin/main`, with rev.ng sharded on every arch.
* **Zig.** `zig build` exposes only `--release` and `-D` (build-system page), so build control is
  now M2-D13 and a pilot probe. 0.14.1 and 0.15.2 were added to the release list.
* **Rust.** `.llvm.N` is moot under `lto=off codegen-units=1` (`build/build_rust.py`).
* **Azure.** The credit, price and quota come from the owner's notes; "24 VM-hours" is withdrawn.
* **Hugging Face.** The limits are quoted from the documentation, and M2-D19 is added.
* **Consistency:**
  * departures from #96 are marked in section 3, and borrowed decision numbers are prefixed;
  * M2-D7 is scoped, with its sample set;
  * #111's caveats are listed (8.1);
  * M2-D12 now depends on the corpus dimension (section 9);
  * M2-D5's rationale is corrected;
  * the owner's words are quoted literally, with the interpretation the owner decided.
* **Missing items added:**
  * the publication path (section 9);
  * hot/cold handling (8.5, M2-D18);
  * licence policy per ecosystem (6.x, CPP-7, M2-D21);
  * non-C contamination (8.3);
  * LLVM specialisation clones (6.3).
* **README.** The milestone table had two different M2s, and the sentence saying the M2 and M3
  rows "remain the plan" had been stale since #96. Both are fixed in all three languages.
* **Owner decisions of 2026-12-04:** the workstream model, C++ first, CPP-1 to CPP-9, then
  M2-D7, M2-D18 and M2-D20 ("권고대로", as recommended), and M2-D19 ("당분간 무료로 유지": free
  plan for now, one repository per corpus).

**Revision 5 (2026-12-22).**

* **Rust holds only compiled crates to the licence-file gate, and may take a crate's licence file
  from its upstream repository** (M2-D33, new; changes M2-D26; 2026-12-24).
* **Go admits a replaced module when a version or the repository fixes it** (M2-D30, new;
  2026-12-23).
* **A build is cut by its budget only, and a tree without a build system is refused in the screen**
  (M2-D29, new; 2026-12-23).
* **Committed binaries are not build output, and C in a C++ project gets the relocation flags**
  (M2-D28, new; 2026-12-23).
* **Zig gets several pinned releases, one per candidate** (M2-D27, new).
* **Rust's licence-file gate covers the crates of the Linux builds only** (M2-D26, new).
* **The licence text gate is dropped** (owner: "라이선스 검사기는 좀 버리자"). M2-D25 (new) and its
  limitation; M2-D24 now covers every project. Changed to match: the status, M2-D21 and section 13.

**Revision 4 (2026-12-21).**

* **Second set of owner decisions of 2026-12-21: the candidate scope.** There is no freshness
  cutoff and no star cap, every OSI-approved licence is admitted, and the size cap rises to about
  2 GB with stratification. M2-D22, the popularity strata, was decided the same day as
  recommended. Changed to match: the status, section 8.0 (new), M2-D10 and M2-D21 (superseded),
  M2-D22 to M2-D24 (new) and section 13. The measured counts in M2-D22 and M2-D23
  are GitHub search totals of 2026-12-21 (`language:<L> stars:>3000 fork:false archived:false`,
  with and without `size:>204800`).

* **Owner decisions of 2026-12-21** (status): M1 retired on the site as well; Swift added as a
  sixth workstream with its own RFC; all workstreams in parallel (M2-D11 decided, M2-D1
  superseded); the `m2-cpp` audit and `m2-cpp-r2`. Changed to match: the title, the status,
  section 1, section 6.6 (new), M2-D1, M2-D11 and section 13.
* **Status bullet "nothing has been dispatched"** was stale: the language image and thirteen
  `m2-cpp` qualification windows ran after revision 3. It now says what ran.

**Revision 3 (2026-12-09).**

* **Owner decision on M1** (section 2, message 4): frozen as data, no longer swept or published.
  Changed to match: the status, section 1, section 2, the section 3 row for `corpus/m1/README.md`,
  the non-goals, the M2-D5 rationale (which relied on M1 measuring O1, O3 and O2-noinline), M2-D11's
  note, M2-D12 (settled) and section 11.2.
* **What landed on `main` since revision 2** is recorded in the status, section 1, section 9 and a
  state table in section 13: #121, #122, #123, #126. The text of those PRs was checked against the
  files on `main` (`ci/corpora.py`, `ci/leaderboard_gate.py`, `ci/pins.env`,
  `crates/freshbench/src/sample.rs`, `selection/m2-cpp/`).
* **README**, in all three languages: the status line and the M1 milestone row say M1 is frozen
  and no longer swept.

## 15. What was not verified

* Nothing was built or run. Every M2 size, cost and storage figure is a paper estimate from M1 and
  from pilots of 2 C++, 2 Rust and 5 Go projects, all x86-64 only.
* Build times for C++, Go, Rust and Zig, and the per-binary sweep cost for Go and Rust.
* How much of the C++ supply survives the AArch64 and root-commit gates.
* GitHub's `--filter=tree:0` support (from memory).
* Every Zig item marked "from memory" in 6.5, and whether the `zig build` runner can be wrapped.
* Clang's hot/cold splitting behaviour.
* The remaining Azure credit.

## 16. Appendix: exact queries and raw counts

Each query ran as `gh api -X GET search/repositories -f q=<query> -f per_page=1`, reading
`total_count`, 2.2 s apart. `<T>` is `fork:false archived:false template:false size:<=204800`.
Round 1 ran 2026-12-03 14:40-14:54 UTC; round 2, after the `# round 2` line, ran 15:14-15:19
UTC.

```text
 13105  language:"C" stars:50..3000 pushed:>=2024-12-03 <T>
  2904  language:"C" stars:50..3000 created:>=2025-01-01 <T>
   827  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:mit
   192  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
    17  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    41  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     6  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:isc
    12  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:zlib
    14  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     4  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     2  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  2312  language:"C" stars:50..3000 created:>=2025-07-01 <T>
   661  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:mit
   151  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
    10  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    31  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     5  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:isc
     8  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:zlib
    12  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     2  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     1  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  1762  language:"C" stars:50..3000 created:>=2026-01-01 <T>
   499  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:mit
   102  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     7  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    17  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     3  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     4  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     2  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     1  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
 17964  language:"C++" stars:50..3000 pushed:>=2024-12-03 <T>
  4193  language:"C++" stars:50..3000 created:>=2025-01-01 <T>
  1356  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:mit
   406  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
    13  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
   100  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     3  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:isc
     1  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:zlib
    15  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     0  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     9  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  3332  language:"C++" stars:50..3000 created:>=2025-07-01 <T>
  1093  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:mit
   314  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     7  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    74  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     3  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:isc
     0  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:zlib
    12  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     0  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     6  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"C++" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  2589  language:"C++" stars:50..3000 created:>=2026-01-01 <T>
   863  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:mit
   230  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     6  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    46  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     3  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     9  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     0  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     5  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
 16710  language:"Rust" stars:50..3000 pushed:>=2024-12-03 <T>
  6808  language:"Rust" stars:50..3000 created:>=2025-01-01 <T>
  2678  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:mit
  1528  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
     9  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    35  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
    12  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:isc
     1  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:zlib
    14  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     5  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     0  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  5798  language:"Rust" stars:50..3000 created:>=2025-07-01 <T>
  2238  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:mit
  1288  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     7  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    25  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
    11  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:isc
     1  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:zlib
    11  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     5  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Rust" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  4625  language:"Rust" stars:50..3000 created:>=2026-01-01 <T>
  1738  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:mit
   985  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     4  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    17  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
    10  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:isc
     1  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     7  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     5  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
 16847  language:"Go" stars:50..3000 pushed:>=2024-12-03 <T>
  4477  language:"Go" stars:50..3000 created:>=2025-01-01 <T>
  1990  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:mit
   960  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
    12  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    43  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     5  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:isc
     0  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:zlib
     8  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     3  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     1  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
  3596  language:"Go" stars:50..3000 created:>=2025-07-01 <T>
  1596  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:mit
   754  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     6  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
    35  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     5  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:isc
     0  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:zlib
     4  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     3  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Go" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
  2579  language:"Go" stars:50..3000 created:>=2026-01-01 <T>
  1138  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:mit
   549  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     6  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
    19  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     1  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     2  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     3  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
   534  language:"Zig" stars:50..3000 pushed:>=2024-12-03 <T>
   215  language:"Zig" stars:50..3000 created:>=2025-01-01 <T>
   125  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:mit
    24  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:bsd-2-clause
     3  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:isc
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:zlib
     1  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:unlicense
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:0bsd
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:mit-0
   866  language:"Zig" stars:10..3000 created:>=2025-01-01 <T>
   484  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:mit
    82  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:bsd-2-clause
    10  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:bsd-3-clause
     1  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:isc
     1  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:zlib
     4  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:unlicense
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:0bsd
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:10..3000 created:>=2025-01-01 <T> license:mit-0
   171  language:"Zig" stars:50..3000 created:>=2025-07-01 <T>
    96  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:mit
    23  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:apache-2.0
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:bsd-2-clause
     2  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:isc
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:zlib
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:unlicense
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Zig" stars:50..3000 created:>=2025-07-01 <T> license:mit-0
   659  language:"Zig" stars:10..3000 created:>=2025-07-01 <T>
   363  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:mit
    72  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:apache-2.0
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:bsd-2-clause
     7  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:isc
     1  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:zlib
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:unlicense
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:0bsd
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:bsl-1.0
     0  language:"Zig" stars:10..3000 created:>=2025-07-01 <T> license:mit-0
   119  language:"Zig" stars:50..3000 created:>=2026-01-01 <T>
    65  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:mit
    17  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:bsd-2-clause
     2  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:isc
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:zlib
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:unlicense
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:mit-0
   432  language:"Zig" stars:10..3000 created:>=2026-01-01 <T>
   229  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:mit
    53  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:apache-2.0
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:bsd-2-clause
     4  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:bsd-3-clause
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:isc
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:zlib
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:unlicense
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:0bsd
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:bsl-1.0
     0  language:"Zig" stars:10..3000 created:>=2026-01-01 <T> license:mit-0
   121  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:gpl-2.0
   484  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:gpl-3.0
    17  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:lgpl-2.1
     8  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:lgpl-3.0
    61  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:agpl-3.0
    11  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:mpl-2.0
     0  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:epl-2.0
   107  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:gpl-2.0
   411  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:gpl-3.0
    11  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:lgpl-2.1
     5  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:lgpl-3.0
    55  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:agpl-3.0
    11  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:mpl-2.0
     0  language:"C" stars:50..3000 created:>=2025-07-01 <T> license:epl-2.0
    82  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:gpl-2.0
   357  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:gpl-3.0
     9  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:lgpl-2.1
     2  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:lgpl-3.0
    43  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:agpl-3.0
    10  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:mpl-2.0
     0  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:epl-2.0
# round 2
  2040  language:"C" stars:50..3000 created:>=2025-10-03 <T>
   587  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:mit
   133  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:apache-2.0
     8  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:bsd-2-clause
    23  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:bsd-3-clause
     3  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:isc
     7  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:zlib
     7  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:unlicense
     2  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:0bsd
     1  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:bsl-1.0
     0  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:mit-0
    94  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:gpl-2.0
   378  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:gpl-3.0
     9  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:lgpl-2.1
     4  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:lgpl-3.0
    51  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:agpl-3.0
    10  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:mpl-2.0
     0  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:epl-2.0
   364  language:"C" stars:50..3000 created:>=2025-01-01 <T> license:other
   306  language:"C" stars:50..3000 created:>=2025-10-03 <T> license:other
   278  language:"C" stars:50..3000 created:>=2026-01-01 <T> license:other
  2964  language:"C++" stars:50..3000 created:>=2025-10-03 <T>
   978  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:mit
   267  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:apache-2.0
     7  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:bsd-2-clause
    63  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:bsd-3-clause
     3  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:isc
     0  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:zlib
    10  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:unlicense
     0  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:0bsd
     5  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:bsl-1.0
     0  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:mit-0
   464  language:"C++" stars:50..3000 created:>=2025-01-01 <T> license:other
   363  language:"C++" stars:50..3000 created:>=2025-10-03 <T> license:other
   324  language:"C++" stars:50..3000 created:>=2026-01-01 <T> license:other
  5289  language:"Rust" stars:50..3000 created:>=2025-10-03 <T>
  2022  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:mit
  1152  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:apache-2.0
     4  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:bsd-2-clause
    23  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:bsd-3-clause
    10  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:isc
     1  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:zlib
     9  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:unlicense
     5  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:0bsd
     0  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:bsl-1.0
     0  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:mit-0
   861  language:"Rust" stars:50..3000 created:>=2025-01-01 <T> license:other
   784  language:"Rust" stars:50..3000 created:>=2025-10-03 <T> license:other
   749  language:"Rust" stars:50..3000 created:>=2026-01-01 <T> license:other
  3163  language:"Go" stars:50..3000 created:>=2025-10-03 <T>
  1398  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:mit
   663  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:apache-2.0
     6  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:bsd-2-clause
    28  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:bsd-3-clause
     5  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:isc
     0  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:zlib
     3  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:unlicense
     3  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:0bsd
     0  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:bsl-1.0
     0  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:mit-0
   299  language:"Go" stars:50..3000 created:>=2025-01-01 <T> license:other
   230  language:"Go" stars:50..3000 created:>=2025-10-03 <T> license:other
   187  language:"Go" stars:50..3000 created:>=2026-01-01 <T> license:other
   154  language:"Zig" stars:50..3000 created:>=2025-10-03 <T>
    88  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:mit
    20  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:apache-2.0
     0  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:bsd-2-clause
     2  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:bsd-3-clause
     0  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:isc
     0  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:zlib
     0  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:unlicense
     0  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:0bsd
     0  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:bsl-1.0
     0  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:mit-0
   572  language:"Zig" stars:10..3000 created:>=2025-10-03 <T>
   319  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:mit
    63  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:apache-2.0
     0  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:bsd-2-clause
     6  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:bsd-3-clause
     0  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:isc
     1  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:zlib
     0  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:unlicense
     0  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:0bsd
     0  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:bsl-1.0
     0  language:"Zig" stars:10..3000 created:>=2025-10-03 <T> license:mit-0
    18  language:"Zig" stars:50..3000 created:>=2025-01-01 <T> license:other
    14  language:"Zig" stars:50..3000 created:>=2025-10-03 <T> license:other
    14  language:"Zig" stars:50..3000 created:>=2026-01-01 <T> license:other
```
