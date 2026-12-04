# RFC: rev.ng on ARMv7 in M1 sweeps

Status:

* **Accepted in part (2026-12-04); D4–D6, D9 pending collection of a66f087e1.** The owner
  approved the recommendations on D1, D2, D3, D7, D8, D10 and D11 ("추천대로 승인", "approve as
  recommended"; see the decision log at the top of [section 9](#9-decisions-requested)).
* **Nothing is implemented, and nothing may be until sweep `a66f087e1-47254699726` is
  collected** (policy P1, agreed 2026-12-04, [section 8](#8-timing-p1-pre-registration-and-earlier-decisions)).
  This change is one Markdown file plus a one-line factual correction in `ci/AGENTS.md` (section
  3.4). It touches no code, no `ci/tools.json`, no `ci/shard_costs.json`, no workflow, no gate, no
  corpus file and no published number. Nothing was dispatched for it and
  no corpus binary was executed.

Facts are as of 2026-12-04, 03:30 UTC. At that time `origin/main` is at `4bd15d7` (#131 merged), and the cold
sweep `a66f087e1-47254699726` (sweep.yml run 47254699726, started 2026-12-04 02:50 UTC) has all 32
of its evaluate runs queued or running. Its result is not known.

Marks used in this RFC:

* **measured**: read or counted by the command or file given (appendix A).
* **from a commit message**: quoted from the commit named; not recomputed here.
* **estimate**: arithmetic on measured inputs, with the assumption stated.
* **not known yet**: depends on sweep `a66f087e1`.

Job times in this RFC are GitHub's `started_at` to `completed_at` of each job, attempt 1. They
include the job's setup (about 1.5 minutes, section 3.4) and exclude queueing. A job that reached
the 290-minute deadline is a **lower bound** of the work it was given.

## Contents

1. [Summary](#1-summary)
2. [Standing rules this RFC respects](#2-standing-rules-this-rfc-respects)
3. [Facts](#3-facts)
4. [Reading the running sweep](#4-reading-the-running-sweep)
5. [Options](#5-options)
6. [Reporting a declared absence fairly (option B)](#6-reporting-a-declared-absence-fairly-option-b)
7. [Other findings that bear on the decision](#7-other-findings-that-bear-on-the-decision)
8. [Timing, P1, pre-registration and earlier decisions](#8-timing-p1-pre-registration-and-earlier-decisions)
9. [Decisions requested](#9-decisions-requested)
10. [What this does not change](#10-what-this-does-not-change)
11. [What was not verified](#11-what-was-not-verified)
12. [Appendix A: commands and sources](#appendix-a-commands-and-sources)

## 1. Summary

The question: should rev.ng stop running on ARMv7 in M1 sweeps, and if so, how do we declare
and report that fairly?

**Recommendation: not yet, and probably not at all.** Decide after the running cold sweep
`a66f087e1` is collected, by a rule fixed now (section 4). Try option A first (keep rev.ng on
ARMv7, measure its ARMv7 cost, add shards if needed; more than 4 would reverse the owner's
4-shard decision, D3). Use option B (a pre-registered, declared
absence) only if A cannot fit with at most 13 shards. Reject C (drop rev.ng) and D (do nothing).

Why:

* **The four refused sweeps do not show that rev.ng on ARMv7 cannot fit.** Their failed jobs were
  all ARMv7 rev.ng jobs, but the failures had infrastructure causes that are now fixed: a lost
  runner (no memory cap yet), the harness itself killed at the memory cap (#76, fixed by #83), and
  the `revng-dist` artifact expiring before late jobs started (fixed by #75). The cost problem
  shows up differently. Jobs that reach the 290-minute deadline end in `success`. 28 ARMv7 rev.ng
  jobs in sweep `a3615ac00` and 29 in `6c8f06a2f` lasted 289.5 minutes or more, out of 62 such jobs
  per sweep (measured by job duration only, a proxy: no artifact rows were read; 2d643fb's commit
  message independently gives 29 for `6c8f06a2f`). All of these are **unsharded** numbers: both
  sweeps ran ARMv7 rev.ng as one job per project or CDP8 build.
* **The sharding that was built for this (2d643fb, #114) has never run in a full sweep.**
  `a66f087e1` is the first. A replay in 2d643fb's commit message predicted that 4 shards fit, with
  the slowest shard at 92-183 minutes (from a commit message).
* **The ARMv7 cost is large but bounded.** ARMv7 rev.ng took at least 162-168 job-hours per sweep,
  about 26-29 % of all job-hours of the sweep and 1.3-2.0 times all other tools' ARMv7 jobs
  together (2.0× in `a3615ac00`, 1.3× in `6c8f06a2f`; measured, lower bounds, unsharded runs).
  Adding shards costs little: at least about 1.6 runner-hours per extra shard (estimate, a
  floor). The real cost is the ARMv7 work itself, which only option B or C removes.
* **Excluding a tool from a quarter of the corpus cannot be reported fairly in today's report.**
  Today a missing row counts as a miss in coverage and as 0 % in the per-architecture table. That
  charges FreshBench's compute choice to rev.ng. Ranking rev.ng's 3-architecture numbers next to
  everyone else's 4-architecture numbers breaks "all tools are compared on the same rows". Option
  B needs a typed class in the gate, a registry field, and a report form (section 6). That is a
  real change to the gate, the report and the README, so it should only happen if it is needed.
* **rev.ng supports ARM.** Its model has `Code_arm` and `Code_arm_thumb`, the adapter uses them
  (`adapters/revng/run`), and 62,400 of 71,460 rev.ng ARMv7 rows were present even in refused
  sweep `a3615ac00`, including rows from deadline-cut jobs (measured: #74's 9,060 missing rows are
  all ARMv7, section 3.1). Any exclusion would
  be for FreshBench's compute cost, never for tool capability, and must say so.

Two findings outside the question also bear on it (section 7). First, angr and borer ARMv7
boundary jobs also ran to the deadline in both recent sweeps, so excluding rev.ng alone would not
make a sweep publishable. Second, the gate checks only tools that have rows, so a tool with no
rows at all passes silently.

## 2. Standing rules this RFC respects

| rule (source) | how the RFC honours it |
|---|---|
| All tools are compared on the same rows; partial evaluations are reported as partial (`AGENTS.md`, Evaluation population) | No option ranks a 3-architecture aggregate beside 4-architecture aggregates (section 6). |
| A missing result must stay distinguishable and not silently disappear (`AGENTS.md`) | B introduces a typed, declared class. It is not `missing`, not `coverage`, not `truth_gap` and not `infrastructure_error`. |
| FreshBench's own limits are never charged to a tool (owner decisions 2026-12-03; `ci/AGENTS.md`, Solo rerun: a deadline cut "is never the tool's failure") | A cost exclusion must not appear as rev.ng failing on ARMv7 (section 6.2, B-iii rejected). |
| A job-deadline cut is `infrastructure_error`, gate-refused, never the tool's (#99, `ci/leaderboard_gate.py`) | Kept. Every option is judged on whether it removes the cuts, not on relabelling them. |
| Per-binary limits and J are not changed for this ("Never raise the limits or change J for this", `ci/AGENTS.md`, Solo rerun, owner decision 2026-12-03) | No option changes the 1,800 s binary timeout, the 3,600 s binary budget, the 300 s function limit, J=1 on ARMv7, or the 14 GB cap. |
| Publication needs every tool from one non-internal sweep (sweep-speed decision D4, "every tool from one non-internal sweep", approved narrowed 2026-12-03; recorded in PR #102 and `ci/AGENTS.md`, Internal runs; enforced by `require_one_sweep`, `verify_sweep_runs`) | Kept. No option carries rev.ng's ARMv7 rows from another sweep. |
| Pre-registration: rules before results (`docs/rfc-re-tool-tracks.md` 6.5, D8) | The reading rule for `a66f087e1` is fixed here, before its result exists, and it reads cost only, never scores (section 8.2). |
| Corpora are frozen; never branch on a corpus id (`ci/AGENTS.md`, Corpora) | M1 keeps four architectures. No option edits `corpus/m1/corpus.json`. |
| No tool-specific scoring or exceptions (`AGENTS.md`, Independence) | B is written as a tool-neutral rule that names rev.ng only in the registry entry (section 5.2). |

## 3. Facts

### 3.1 The refused sweeps

Measured from `gh issue view` (#62, #66, #74, #124) and `gh api .../actions/runs/<sweep run>`.

| sweep | sweep.yml started (UTC) | issue | gate result | rev.ng rows missing | other tools incomplete | runs ending `failure` |
|---|---|---|---|---:|---|---|
| `2acaabc6f-45747676239` | 2026-11-26 03:14 | #62 | incomplete result sets | 57,060 | ghidra 3,600; ghidra-rs 600 | all 4 ARMv7 runs, x86_64 boundaries 1 of 2, i686 decompile 1 of 2 |
| `c3a671250-45916742352` | 2026-11-27 00:26 | #66 | incomplete result sets | 15,660 | fission 3,600; ghidra 212,639 | all 16 runs |
| `a3615ac00-46268527993` | 2026-11-29 13:38 | #74 | incomplete result sets | 9,060 | none | the 4 ARMv7 runs only |
| `6c8f06a2f-46607731870` | 2026-12-01 08:31 | #124 (open) | runs not of one sweep: provenance without a sweep id | not reached | not reached | the 4 ARMv7 runs only |

* #74's 9,060 missing rows are exactly the decompile rows of the jobs that still failed after the
  rerun: `syoyo__tinydng` (3,060 rows), `troglobit__mg` (3,600) and 8 CDP8 builds (8 × 300)
  (measured: per-project ARMv7 row counts from the truth files, section 3.6).
* #124 never reached the row check. Its ARMv7 rev.ng jobs failed, as shown below.
* A fifth sweep, `d24137096-47223745492` (started 2026-12-03 23:03), was abandoned. 16 of its 32
  runs ended `failure` and 16 `cancelled`; there is no issue for it (#131 explains why it never
  closed). Per 52893fa (#128), every
  rev.ng job of that sweep failed to download rev.ng because the pinned S3 URL answered 404 (from a
  commit message). It says nothing about cost.

### 3.2 What actually failed

Measured with `gh api .../actions/runs/<run>/jobs?filter=all` (every attempt) for the 32 evaluate
runs of `a3615ac00` and `6c8f06a2f`, and the job logs named below.

* In both sweeps, **every** job that ended `failure` at attempt 2 was an ARMv7 rev.ng job: 23 in
  `a3615ac00` (10 decompile, 13 boundaries) and 20 in `6c8f06a2f` (5 decompile, 15 boundaries).
  The one other attempt-1 failure (ghidra-rs, x86_64 boundaries, `a3615ac00`) passed on rerun.
  The failed jobs include the CDP8, `bstansell__conserver`,
  `Mikachu__openbox` and `bmc0__dsp` rev.ng jobs.
* **Their causes are infrastructure, not cost.** None of them ran to the deadline (the longest
  lasted 288.3 minutes). The attempt-1 failures split cleanly by when the job started relative to
  its run's `build` job, which uploads `revng-dist` (then kept for 1 day):

  | sweep, attempt 1 | started ≥ 24.8 h after `build`, lasted ≤ 1.5 min | started ≤ 23.0 h after `build`, lasted 3.5-288 min |
  |---|---:|---:|
  | `a3615ac00` | 13 | 10 |
  | `6c8f06a2f` | 18 | 2 |

  * The late, short ones match the download failure. In two sampled logs (`6c8f06a2f`: CDP8
    clang-O0 boundaries, `monkey__monkey` boundaries) the job ends in `Unable to download
    artifact(s): Artifact not found for name: revng-dist`. #75 fixed it by keeping the artifact for 7
    days. The comment above that upload in `evaluate.yml` also records that every ARMv7 rev.ng rerun
    of `a3615ac00` (attempt 2, all ending within 2 minutes) failed at this download.
  * The early, long ones match the harness kill. In four sampled logs (`a3615ac00`:
    `Mikachu__openbox` and `bmc0__dsp` boundaries; `6c8f06a2f`: CDP8 clang-O2-noinline decompile
    after 219 minutes, `bstansell__conserver` decompile after 66 minutes) the job ends with
    `capped.sh: ... Killed "$@"`, "N process(es) killed at the 14G memory cap" and exit 137. The
    harness was killed after the tool. That is #76, closed by #83 ("the harness is never the OOM
    victim"). Both sweeps started before #75 and #83 merged.
  * Cost still played a part in the download failures. ARMv7 rev.ng jobs are the longest, so they
    are the last to start, which is why only they outlived a 1-day artifact.
  * `2acaabc6f`: `ci/capped.sh`'s header records that the runner ran out of memory and was lost,
    so most ARMv7 rev.ng jobs uploaded no row (14,400 of 71,460 ARMv7 rev.ng rows were present:
    71,460 − 57,060). There was no memory cap yet.
* **The cost problem appears as `success`.** A job that reaches the deadline records the rest of
  its functions as cut by the job and ends normally. Jobs that lasted 289.5 minutes or more (a
  duration proxy for a cut: no artifact rows were read for this RFC), all from **unsharded** runs
  (62 ARMv7 rev.ng jobs per sweep, 31 per track):

  | sweep | rev.ng ARMv7 (decompile + boundaries) | rev.ng, other arches | angr ARMv7 boundaries | borer boundaries |
  |---|---:|---:|---:|---:|
  | `a3615ac00` | 28 of 62 (16 + 12) | 15 (x86_64 10, i686 4, aarch64 1) | 3 | 0 |
  | `6c8f06a2f` | 29 of 62 (18 + 11) | 5 (x86_64 3, i686 2) | 4 | 3 (ARMv7 2, i686 1) |

  (measured, by duration). 2d643fb's commit message independently gives the same 29 for
  `6c8f06a2f` (18 decompile, 11 boundary). Until
  #99 (merged 2026-12-03) these cut rows were charged to the tool, so the gate did not refuse
  them. Under #99 every such row is `infrastructure_error`, and **any one** of them refuses the
  whole leaderboard. `sweep-collect.yml` reruns only jobs that ended `failure` (`gh run rerun
  --failed`), so a cut job is never retried within its sweep.

### 3.3 What ARMv7 rev.ng costs

Measured, attempt 1, job wall time; lower bounds because of the cuts above.

| | `a3615ac00` | `6c8f06a2f` |
|---|---:|---:|
| evaluate jobs in the sweep | 2,480 | 2,728 |
| job-hours, whole sweep | 586.6 | 628.1 |
| job-hours, ARMv7 (all tools) | 252.4 | 284.1 |
| job-hours, rev.ng on ARMv7 | 167.9 (28.6 % of the sweep) | 162.2 (25.8 %) |
| job-hours, every other tool on ARMv7 | 84.5 | 121.9 |
| job-hours, rev.ng on all arches | 349.8 (59.6 %) | 290.5 (46.3 %) |
| sweep start to gate issue | 36.8 h | 58.0 h |

* In `6c8f06a2f`, 18 ARMv7 rev.ng jobs failed within 1.5 minutes (the 12 CDP8 boundary jobs plus
  6 others, section 3.2), so they did almost none of their work. That sweep's 162.2 h is
  therefore a looser lower bound than `a3615ac00`'s; for comparison, `a3615ac00`'s 12 CDP8
  boundary jobs alone took 15.7 h.
* Both columns are **unsharded** runs. They do not predict the sharded `a66f087e1`.
* These numbers cover attempt 1 only. They do not include the reruns, the `build` jobs or
  `sweep-collect`.

### 3.4 What landed since, and what it means

None of the following has completed a full sweep. `a66f087e1` contains all of them (measured:
`git merge-base --is-ancestor`).

| change | what it does | status |
|---|---|---|
| 2d643fb (PR #101, merged 2026-12-03) | rev.ng on ARMv7 in 4 shards of binaries per (project, build) job | first full test: `a66f087e1` |
| aa6c039, 41d010a, b18a2ca (PR #114, merged 2026-12-03) | solo J=1 rerun of a binary killed or timed out beside others; 4 shards on x86_64, i686 and aarch64 too; cost-balanced LPT assignment from `ci/shard_costs.json` | first full test: `a66f087e1` |
| 842dfb6 (PR #99, merged 2026-12-03) | a function the job deadline cut is `infrastructure_error`, gate-refused | in force: every cut now refuses |
| #75 (merged 2026-12-01) | `revng-dist` kept 7 days, so reruns can download it | in force |
| #83 (closes #76, merged 2026-12-01) | the harness is never the OOM victim at the cap | in force |
| 52893fa (PR #128, merged 2026-12-04 02:44, six minutes before the sweep) | rev.ng archive served from rev.ng's Git LFS store; same `REVNG_COMMIT` and `REVNG_SHA256` | in force; `a66f087e1` is the first sweep with a working download since `6c8f06a2f` |

Per-job fixed overhead: 1.1 to 1.9 minutes from job start to the tool step, and under 0.2 minutes
after it (measured on 6 ARMv7 rev.ng jobs' step timings).

`ci/AGENTS.md` said rev.ng has 4 shards on ARMv7 "since a3615ac00". That was wrong:
`ci/tools.json` at `a3615ac00` and at `6c8f06a2f` has no `shards` key for rev.ng (measured), so
both sweeps ran ARMv7 rev.ng unsharded. The ARMv7 shards came with 2d643fb (2026-12-03),
motivated by `6c8f06a2f`; `a3615ac00` is only the cost table's source. This change corrects that
line in `ci/AGENTS.md`.

### 3.5 The cost table and how ARMv7 is sharded today

Measured from `ci/shard_costs.json` and `crates/freshbench/src/shard.rs`.

* `costs.revng` has one architecture, `x86_64`: 168 binaries (5 projects × 12 builds:
  `faragon__libsrt`, `i-rinat__apulse`, `mbuesch__razer`, `milgra__sov`, `monkey__monkey`), summing
  to 124,259 s (34.5 h), with a median of 103.2 s, a mean of 739.6 s and 19 binaries at 3,600 s or
  more (maximum 3,600.1 s). Its `source` is sweep `a3615ac00`, evaluate run 46268552721 (x86_64
  decompile).
* A binary without a recorded cost counts as the median of its tool on its architecture. If that
  architecture has none, it counts as the median of all of the tool's costs (`shard::balance`).
  **Every ARMv7 binary therefore weighs the same** (the x86_64 median). The LPT then degenerates to
  dealing the binaries out in (project, binary, build) order. ARMv7 shards are balanced by count,
  not by cost.
* The reuse key does not mention the shard, but the artifact name does (`...-sKofN`). Changing N,
  or a cost that moves a binary to another shard, makes that binary miss reuse once (`ci/AGENTS.md`,
  Shards). Going from 4 to 8 shards, or from count balancing to measured ARMv7 costs, moves most
  ARMv7 binaries (estimate), so the next sweep runs ARMv7 rev.ng mostly cold.

### 3.6 Population, registry and plan

Measured.

* **Rows and binaries per architecture** come from the 960 truth files. Their sha256 was checked
  against `corpus/m1/manifest.jsonl.gz`, with 0 mismatches. They match `corpus/m1/README.md`.

  | | x86_64 | i686 | aarch64 | armv7 | all |
  |---|---:|---:|---:|---:|---:|
  | rows (targets) | 71,472 | 71,497 | 71,446 | 71,460 | 285,875 |
  | binaries with targets | 2,149 | 2,150 | 2,148 | 2,147 | 8,594 |

  ARMv7 is 25.0 % of the rows. 19 of the 20 projects have 3,600 ARMv7 rows; `syoyo__tinydng` has
  3,060. CDP8 has 1,511 ARMv7 binaries.
* `ci/tools.json` has no per-tool architecture field. rev.ng has `"shards": {"x86_64": 4, "i686": 4,
  "aarch64": 4, "armv7": 4}`. The decompile track has 10 sweep tools and the boundary track 13
  (`ci/sweep_plan.py`, `tools_for`).
* **Plan** (`ci/sweep_plan.plan` on the current registry): 32 runs and 3,596 jobs per sweep. rev.ng
  has 992 of them (27.6 %). ARMv7 rev.ng has 248 (6.9 %): per track, 19 ordinary projects × 4 shards
  = 76, plus 12 CDP8 builds × 4 = 48.
* **Shard ceiling:** GitHub runs at most 256 jobs from one matrix (`plan` raises above that). The
  ordinary-project run holds 19 × N jobs, so **N ≤ 13** without changing how `sweep_plan.py` splits
  runs (N = 14 gives 266). Job counts for ARMv7 rev.ng (both tracks):

  | N | ARMv7 rev.ng jobs | added vs N=4 | added runner-hours (estimate, floor: 1.5 min fixed cost per job) |
  |---:|---:|---:|---:|
  | 4 | 248 | 0 | 0 |
  | 6 | 372 | +124 | +3.1 |
  | 8 | 496 | +248 | +6.2 |
  | 12 | 744 | +496 | +12.4 |
  | 13 | 806 | +558 | +13.9 |

  Sharding adds no tool work: the same binaries run either way. Its cost is fixed per-job overhead
  plus a cold ARMv7 rev.ng run the first time N changes (section 3.5). The added runner-hours are
  **floors**: the 1.5 minutes come from 6 jobs and leave out the per-shard download of earlier
  outputs for reuse and of the job's artifacts, which every added shard repeats.

### 3.7 What the gate requires

Read from `ci/leaderboard_gate.py`.

* `load_population` requires the truth to cover the full grid: arches × compilers × configs
  (4 × 2 × 6 = 48 builds), 960 truth files and 285,875 targets.
* `validate_rows`: **every tool that has rows** must have all 285,875 (otherwise "incomplete result
  sets"). No row may carry a FreshBench-failure tag or a metric status `infrastructure_error`.
  There must be one scorer id and at least two tools.
* `validate_boundaries`: every tool with boundary rows (other than `"boundaries": false`) needs a
  row for each of the 8,594 binaries in both variants. A row whose error says the job's time budget
  was spent is refused.
* The not_measured split (owner decisions 2026-12-03) applies **only to recompile side files**
  (`validate_recompile`, `not_measured_class`). A `coverage` line, meaning the run had no toolchain
  for the build (an unsupported compiler or architecture), is refused, fail-closed. A `truth_gap`
  line, meaning the target has no `high_pc`, is published as not measured, and no tool may score
  it. These two classes do not cover a decompile row or a boundary row that is absent. **There is
  no class today for "this tool was deliberately not run on this architecture".** An absent row is
  simply missing.
* The gate has no check that every registered sweep tool has rows (section 7.2).
* `require_one_sweep` and `verify_sweep_runs`: all runs of a table come from one non-internal sweep
  and are listed in its manifest. A manual dispatch under a sweep's id is refused.

### 3.8 What the report does with missing rows

Read from `crates/freshbench/src/report.rs` and `r5.rs`.

* The table is completed with every corpus target (`add_corpus_targets`). A row a tool has no
  result for counts in that tool's `missing`. Its denominators are not shrunk ("a run that failed on
  a hard project does not shrink that tool's denominator").
* **Headline ranks** (`render_main`): rank by mean GED over the rows the tool scored
  (`distance_ranks`), and rank by coverage = scored / all rows (`coverage_ranks`). There is also a
  column "on common rows": the mean over rows that every tool scored.
* **By architecture** (`dim_table(s, "arch", ...)`): a perfect-rate breakdown per tool and
  architecture. It is **not ranked**. A tool's missing rows count in that cell's rows with 0
  perfect, so a tool that never ran on ARMv7 would show 0.0 % there.
* **`--matched`** (`report::matched`) keeps the functions present in every build of the table, so
  that a compiler, level or architecture difference is not a difference in which functions were
  measured. It is a function filter, not a tool filter. **It does not restrict anything to
  architectures that every tool ran.** Without a code change, it gives no "shared architectures"
  view.
* **Boundaries** (`render_boundaries`): tools are ranked by no-unwind start F1, micro-averaged over
  every binary. A failed binary keeps its truth in the denominator.
* **R5** (`r5.rs`): one status per (tool, binary, mode), with rates per tool overall and
  `by_arch`. The headline order is failure rate, then median CPU time (D8 of
  `rfc-re-tool-tracks.md`). While any run is `infrastructure_error`, no tracks pages are written.
* Every one of these mixes a tool's populations if rev.ng has no ARMv7 runs: rev.ng's coverage
  falls by a quarter, its mean GED and failure rate come from 3 arches while everyone else's come
  from 4, and its ARMv7 cells read 0.0 %.

## 4. Reading the running sweep

Sweep `a66f087e1-47254699726` is the deciding evidence. Its numbers are **not known yet**. This
section fixes, before any of them exist, what will be read and how. The rule reads only cost,
cut and failure fields. It never reads a score (section 8.2).

### 4.1 Evidence to collect

All of it comes from the sweep's own artifacts and job records, collected by `sweep-collect`. No
dispatch is needed.

| id | what | from |
|---|---|---|
| E1 | for each of the 248 ARMv7 rev.ng jobs: conclusion, wall time, time from start to the tool step, and the tool step's own time | `actions/runs/<run>/jobs`, job `steps` |
| E2 | for each of those jobs: rows with failure `job_deadline` or status `infrastructure_error`, and boundary rows whose error says the job's time budget was spent | the job's `rows/*.jsonl`, `boundaries/*.jsonl` |
| E3 | the wall time of each ARMv7 binary at J=1, decompile (`timing.jsonl`) and boundaries (usage in boundary rows), and whether it ended at its budget, at the memory cap, or was never reached | `timing.jsonl`, boundary rows |
| E4 | E1 and E2 for the rev.ng jobs on x86_64, i686 and aarch64 (4 shards each, with solo reruns now) | as E1, E2 |
| E5 | E1 and E2 for every other (tool, arch, track) job that ran 289.5 minutes or more, especially angr and borer on ARMv7 boundaries (section 7.1) | as E1, E2 |
| E6 | the gate's output and the issue `sweep-collect` opens | the issue |

### 4.2 How it is read

Definitions:

* A job is **cut** if E2 finds at least one deadline row. Job wall time ≥ 289.5 minutes is only a
  proxy (the one used in section 3.2).
* The **shard target** is 240 minutes of tool time for one shard. That is the 290-minute deadline,
  minus about 2 minutes of setup (section 3.4), minus about 48 minutes (17 %) of margin for
  run-to-run variance. The margin is a choice, not a measurement. The owner may set another one in
  D2; it must be fixed before E3 is read.
* **Conservative cost of a binary** (from E3): its measured J=1 wall time. A binary cut by the
  deadline, or never reached, counts as its per-binary ceiling of 3,600 s. That ceiling is the
  decompile binary budget (`BINARY_BUDGET_FACTOR` 2 × the 1,800 s binary timeout) and two
  list-mode calls of 1,800 s each in boundaries. A J=1 binary cannot take longer under FreshBench's
  limits, so the estimate is an upper bound.
* **N\*** is the smallest N in 4..13 for which LPT (`shard::assign`, most expensive first), fed the
  conservative costs, keeps the largest shard of every ARMv7 rev.ng job (one ordinary project with
  its 12 builds, or one CDP8 build) at or below 240 minutes, in both tracks. A cheaper sufficient
  check: LPT never exceeds T/N + c_max, where T is the job's total conservative cost and c_max ≤ 60
  minutes, so N ≥ T / 180 minutes always suffices. Conversely, N\* > 13 implies some job holds
  more than 13 × 180 minutes = 39 hours of conservative work.

Outcomes, in order:

| case | condition (all from E1-E3) | reading |
|---|---|---|
| **R0: inconclusive** | an ARMv7 rev.ng job failed for a cause that is neither cost nor rev.ng, for example a download or runner loss, and E3 has no timing for its binaries | no cost conclusion. Fix the infrastructure cause; the next full sweep is read the same way. No exclusion on missing evidence. |
| **R1: A0, fits as is** | 0 cut ARMv7 rev.ng jobs, and every ARMv7 rev.ng tool step ≤ 240 min | keep N = 4. Add ARMv7 (and the other arches) to `ci/shard_costs.json` from `a66f087e1`, but only together with the next change that makes rev.ng's reuse cold anyway (a harness batch or a rev.ng pin), because the new costs move binaries between shards (section 3.5). |
| **R2: A, more shards** | some job cut or over 240 min, and N\* ≤ 13 | regenerate the cost table from `a66f087e1` and set rev.ng's ARMv7 shards to N\*, in one reviewed PR after P1. N\* may be 4: then the cost table alone is the fix. **N\* > 4 reverses an owner decision** (see below). |
| **R3: A does not fit** | N\* > 13 | the decision moves to D4 (option B, or a larger planner change). |

**R2 with N\* > 4 reverses the owner's 4-shard decision.** On 2026-12-03 the owner chose 4
shards on every arch ("예, 4-shard", aa6c039, PR #114) and then cost-balanced assignment over
raising the shard count (`ci/AGENTS.md`, Shards; `shard.rs`). Raising ARMv7 to N\* needs the
owner's explicit approval of that reversal (D3). `ci/AGENTS.md`'s "revng: 4 on every arch" would
change in the same PR.

Two side readings use the same data:

* E4: if rev.ng still has cut jobs on x86_64, i686 or aarch64, the same rule applies there with
  that arch's E3. Option B is never justified for ARMv7 alone if the other arches are also cut.
* E5: if any other (tool, arch, track) is cut, the same rule applies to it (section 7.1). An
  exclusion is never decided for rev.ng while an equally cut tool is handled differently.

What would make R1 likely: 2d643fb's replay of `6c8f06a2f` (hash sharding, cut jobs valued at 1×,
1.5× and 2× the 290 minutes) put the slowest of 4 shards at 92, 138 and 183 minutes (from a commit
message). All three are under the 240-minute target. It is a replay with assumed costs for cut
jobs, so it is evidence for trying A, not a result.

## 5. Options

Each option below covers cost, effect on fairness, implementation surface, and how it is
measured.

### 5.1 A: keep rev.ng on ARMv7, with as many shards as it needs

* **What:** regenerate `ci/shard_costs.json` with `ci/shard_costs.py` from `a66f087e1`'s collected
  `timing.jsonl` (ARMv7 and every other arch), and, if R2, raise `revng.shards.armv7` to N\*.
* **Cost:** the ARMv7 rev.ng work stays, at least 162-168 job-hours per cold sweep (measured lower
  bound from unsharded runs, section 3.3), about a quarter of a sweep's job-hours. Shards add at
  least about 1.6 runner-hours per extra shard (estimate, a floor, section 3.6). Changing N, or
  giving ARMv7 its first recorded costs, moves binaries between shards, so the next sweep runs
  most ARMv7 rev.ng binaries without reuse once (estimate). In later sweeps with unchanged keys, reuse takes most of the work, including
  J=1 memory-cap kills and binaries that used their whole budget (`ci/AGENTS.md`, Memory-cap kills
  and reuse).
* **Fairness:** no change. rev.ng is measured on all 285,875 rows like every other tool. Its
  ARMv7 slowness and memory-cap kills stay its own results under the same per-binary limits as
  everyone. (#41, angr past the job timeout on two ARMv7 projects, is the nearest case. It is
  still open and is itself a job-timeout case, so it is a parallel, not a settled precedent.)
* **Surface:** `ci/tools.json` (one number), `ci/shard_costs.json` (regenerated), and the
  `ci/AGENTS.md` Shards paragraph. No gate, report, provenance or corpus change. Note that
  `ci/shard_costs.json` is embedded in `freshbench` at build time, but neither it nor `shard.rs` is
  in the harness hash (`reuse::HARNESS`) or the scorer id (`shard.rs` is `NON_SCORING`).
* **Measured by:** section 4. Afterwards, every sweep's E1/E2 shows whether ARMv7 rev.ng still fits.
* **When A is enough:** R1 or R2, meaning N\* ≤ 13.

### 5.2 B: declared exclusion, "revng: armv7 not run (cost)"

* **What:** a pre-registered, typed absence. rev.ng is not run on ARMv7 in either track, and every
  page says so.
* **Cost saved:** 248 jobs per sweep (6.9 % of jobs) and the ARMv7 rev.ng work: at least 162-168
  job-hours per cold sweep in the two unsharded sweeps (measured lower bound). That figure does not
  predict the sharded `a66f087e1`; its E3 gives the real number.
* **Fairness:** see section 6. In short: done right, nobody is charged for or gains from it. But
  every headline view loses either rev.ng or ARMv7, and a reader can no longer see one ranking
  that covers all tools and all four architectures.
* **Surface** (all after P1):
  * `ci/tools.json`: a registry field. It must be tool-neutral, for example `"not_run": {"armv7":
    {"reason": "cost", "decided": "<date>", "rfc": "docs/rfc-revng-armv7.md D4"}}`, with the reason
    an enum whose only value is `cost`. It changes only by a reviewed PR, like `tracks` (D6 of
    `rfc-re-tool-tracks.md`). `crates/freshbench/src/policy.rs` (`ToolInfo`) parses it.
  * `ci/sweep_plan.py`: `tools_for` and the sharded groups skip a declared (tool, arch). Tests in
    `ci/test_sweep_plan.py`.
  * `ci/leaderboard_gate.py`, a new typed class `declared_not_run`:
    * for a declared (tool, arch), the expected rows and binaries are the population minus that
      arch;
    * **any** row or boundary row of that pair is refused, so declared work cannot be
      half-published;
    * the declaration is read from `ci/tools.json` **at the sweep's tag**, not from `main`, so it
      cannot be added after results are seen;
    * it is never `coverage` (still refused) and never `truth_gap`.

    Tests go in `ci/test_leaderboard_gate.py`. This is a P1-frozen file.
  * `crates/freshbench/src/report.rs` and `r5.rs`, both `NON_SCORING`: the reporting form of
    section 6. The boundary summary must not be changed in `boundaries.rs`. That file is in both
    the scorer id (`SCORING`) and the harness hash (`reuse::HARNESS`), so editing it would make
    every sweep cold. `i18n.rs` gets the label in three languages.
  * README, `README.ko.md` and `README.zh-CN.md`: what is measured. The README is normative, and a
    README change goes into all three.
  * `ci/AGENTS.md`: the field and its rule.
* **Boundary track:** the same declaration removes rev.ng's ARMv7 boundary jobs (124). Its boundary
  F1 rank is then over 3 arches, handled as in section 6.
* **R5:** rev.ng's ARMv7 cell reads "not run (cost)", not a rate and not `not_measured`. rev.ng is
  not placed in the all-architecture R5 order (section 6.3). This matters most here, because ARMv7
  is where rev.ng is known to hit the memory cap (`adapters/revng/run`, 2d643fb). Leaving ARMv7
  out of a 4-arch order would flatter rev.ng's failure rate.
* **Measured by:** the gate (the declared pair has zero rows, and every other pair is complete),
  plus the report's own label. The decision behind B is still section 4's R3.

### 5.3 C: remove rev.ng from M1 sweeps entirely

* **What:** `"sweep": false` on rev.ng (as Manifold has), or removing its entry.
* **Cost saved:** 992 jobs per sweep (27.6 %), and rev.ng's 290-350 job-hours per cold sweep on all
  arches (measured lower bounds, section 3.3).
* **Fairness and credibility:** M1 loses the one registered decompiler built on LLVM and QEMU
  (rev.ng's own description). Its download was repaired today (#128), so it is maintained and
  wanted. Dropping the tool that is hardest to run looks like choosing the field. `AGENTS.md`
  ranks evaluation coverage above performance. On x86_64, i686 and aarch64 there is no cost case
  yet: rev.ng's jobs there have just gained 4 shards and solo reruns, and are untested.
* **Surface:** `ci/tools.json` only. One caveat: the gate checks only tools that have rows (section
  7.2), so today rev.ng would vanish from the tables **silently**, without any declared reason. C
  would need the same declaration discipline as B: a dated note on every page.
* **Measured by:** nothing. That is its weakness.
* **When:** only if rev.ng also cannot fit on the other three arches after #114 (E4 shows R3 there),
  and the owner judges that unsustainable.

### 5.4 D: do nothing and accept refusals

* Since #99, one cut row anywhere refuses the whole leaderboard. Cut jobs end in `success`, so
  `sweep-collect`'s single rerun never retries them. Each refusal costs a whole sweep:
  2,480 and 2,728 jobs, 587 and 628 job-hours (measured, attempt 1, the last two sweeps; the
  current plan has 3,596 jobs) and 37 and 58 hours from start to verdict (measured).
* Reuse could converge over several sweeps, because finished binaries in a cut job are reusable
  per binary, and J=1 kills now are too. But any change to the harness files resets it. 20 commits
  touched them between `6c8f06a2f` and `a66f087e1` (measured: `git log 6c8f06a2f..a66f087e1` over
  the four `reuse::HARNESS` files). Nothing is published until it converges.
* M1 has published nothing: `ci/leaderboard_runs.json` lists no `m1` run (measured). D keeps it
  that way for an unknown number of sweeps. Untenable unless `a66f087e1` already passes, in which
  case D and A0 are the same thing.

## 6. Reporting a declared absence fairly (option B)

### 6.1 The principle

Two existing rules decide this. All tools are compared on the same rows (`AGENTS.md`). And no
tool may gain or lose from something that is not its own result: the same principle as "doesn't
export is not failed" (PR #86, D9 of `rfc-re-tool-tracks.md`) and "FreshBench's own limits are
never charged to a tool" (2026-12-03). A cost exclusion is FreshBench's choice. It must cost rev.ng
nothing and earn it nothing.

**B-i extends `rfc-re-tool-tracks.md` D9; it is not D9.** D9(a) makes a track a tool cannot export
`not_applicable`: out of that track's denominator and shown in the capability matrix, while the
tool stays ranked among the tools that do export it. That fits a **capability** gap, which is a
fact about the tool. `not_applicable` does not fit here, because the reason is **cost**: rev.ng
can decompile ARMv7, and FreshBench chose not to pay for it. Labelling it `not_applicable` would
publish a false statement about rev.ng. Keeping rev.ng ranked with ARMv7 out of only its own
denominator would also rank two populations together, which D9 never had to face, since a track's
truth population is the same for every tool that exports it. So B-i adds a new class,
`declared_not_run` (reason `cost`), and keeps rev.ng out of the 4-arch headline rank.

The direction of the effect is unknown. Nobody has published per-architecture results for M1, and
this RFC computes no scores (section 8.2). If ARMv7 is harder than average for every tool, rev.ng's
3-arch mean would look better than its 4-arch mean would have been. If ARMv7 is easier, it would
look worse. Not knowing the sign is itself the reason not to mix the populations.

### 6.2 The forms considered

| form | what the headline shows | verdict |
|---|---|---|
| B-i | 4-arch headline ranks every fully-run tool; rev.ng is listed below the table, **unranked**: "not run on armv7 (FreshBench compute cost, decided <date>); see the 3-architecture view". A **shared-architecture view** (x86_64, i686, aarch64) ranks every tool, rev.ng included, on the same rows. Per-arch cells for rev.ng's ARMv7 read "not run (cost)". | **recommended** |
| B-ii | the headline itself becomes the 3-arch view for every tool | rejected: it drops a quarter of M1 from every tool's headline because of one tool's cost, and it changes what M1's headline means. A tool that is strong on ARM loses. |
| B-iii | today's behaviour: rev.ng ranked on 4 arches with ARMv7 rows `missing` | rejected: charges FreshBench's cost choice to rev.ng as 25 percentage points of coverage and 0.0 % ARMv7 cells |
| B-iv | rev.ng ranked in the 4-arch headline on its 3-arch numbers | rejected: two populations in one ranking; rev.ng could gain or lose from ARMv7's difficulty (6.1) |
| B-v | rev.ng appears only in the per-architecture breakdown | rejected as the only form: that breakdown is a perfect-rate table, not a ranking (section 3.8), so rev.ng would have no rank anywhere |

### 6.3 What B-i needs per page

* **Decompilation headline:** `distance_ranks` and `coverage_ranks` exclude tools with a declared
  absence. The "on common rows" column is computed over tools without one, so rev.ng's absence
  does not shrink everyone else's common population by a quarter. rev.ng's line is under the
  table, with its numbers labelled "3 architectures, partial by declaration".
* **Shared-architecture view:** a filter on architecture applied to the whole table, the same way
  `--matched` and `--dedup` filter today, and published as a sibling page. In it every tool,
  rev.ng included, is ranked on the rows of the three architectures every tool ran. This is new
  code (a `report` flag and a `pages.yml` step). It is **not** the existing `--matched` view
  (section 3.8).
* **By architecture, compiler, level, band:** a declared (tool, arch) contributes no rows to any
  cell. Its ARMv7 cell says "not run (cost)". Its compiler/level/band cells say they cover 3
  architectures.
* **Boundaries:** the same pattern. Rank over 4 arches without rev.ng, show rev.ng below the table,
  and rank everyone in the 3-arch boundary view.
* **R5:** the same pattern. ARMv7 reads "not run (cost)", and rev.ng is not in the 4-arch order. The
  page notes that rev.ng's memory-cap kills on ARMv7 are not measured.
* **Speed:** the speed table must not compare rev.ng's 3-arch total time with 4-arch totals. Show
  it per architecture, or in the 3-arch view.
* **Every page:** one line in the provenance block with the declaration, its date and the reason
  "FreshBench compute cost; rev.ng supports ARM".

## 7. Other findings that bear on the decision

### 7.1 rev.ng is not the only tool at the ARMv7 deadline

In both recent sweeps, some of angr's CDP8 ARMv7 **boundary** jobs ran to the deadline: 3 builds
in `a3615ac00` and 4 in `6c8f06a2f`, each 290.1 minutes. So did 3 of borer's CDP8 boundary jobs in
`6c8f06a2f` (2 ARMv7, 1 i686). These are all the non-rev.ng jobs of 289.5 minutes or more across
both sweeps' 32 runs. All measured from job times; whether their rows were cut was not read from artifacts.
The gate never got to say so, because it checks rows before boundaries and stopped at rev.ng's rows
in #62, #66 and #74, and at the sweep check in #124.

If these are cuts, then under #99 they refuse the leaderboard on their own, and **excluding rev.ng
would not make an M1 sweep publishable**. They have the same remedy: `shards` is per tool and per
arch and already covers the boundary track. Section 4's E5 reads them by the same rule.

### 7.2 The gate passes a tool with no rows

`validate_rows` and `validate_boundaries` check completeness only for tools that have rows. No
check compares the tools in a table with the registry's sweep tools. Since #131 (merged
2026-12-04), `ci/collect_runs.sh` refuses a finished run that left no artifact at all, which
covers a sharded tool whose own runs all uploaded nothing. A tool that shares its runs with other
tools, and whose every job uploaded nothing while theirs did, would still vanish from the table,
and the gate would pass. B needs that check anyway,
to tell "declared not run" from "silently absent". It is a P1-frozen file, so the check is proposed
for after P1 (D9). Read from code; not demonstrated by running the gate.

## 8. Timing, P1, pre-registration and earlier decisions

### 8.1 P1

P1 (agreed 2026-12-04): until `a66f087e1-47254699726` is collected, no change to
`ci/leaderboard_gate.py`, provenance, `ci/collect_runs.sh` gate rules or `corpus/m1/corpus.json`
may be queued.

* This RFC is docs only, so it may merge under P1.
* B's gate class, the no-rows check (7.2) and any provenance field are under P1. They wait.
* For the same reason, **D4, D5, D6 and D9 are to be decided after `a66f087e1` is collected**, not
  now. They would approve a declaration, a report form, a gate class and a new gate rule, and
  approving those now would queue P1-frozen work in effect. The decisions requested now are D1, D2,
  D3 (including the 4-shard reversal it may imply), D7, D8, D10 (as a proposal only: its internal
  run needs an owner-approved dispatch) and D11.
* A's changes (`ci/tools.json` shard count, `ci/shard_costs.json`) are not on P1's list, but they
  need `a66f087e1`'s timings as input, so they wait for it anyway.
* Nothing here edits `corpus/m1/corpus.json`. M1 keeps four architectures under every option.

### 8.2 Pre-registration

* **What is fixed now, before results:** E1-E6, the 240-minute shard target (or the owner's
  alternative in D2), the conservative cost rule, N ≤ 13, and the order R0 → R1 → R2 → R3. All of it
  reads timing, cut and failure fields. **No score enters the decision.** Not rev.ng's ARMv7 GED,
  types, recovery, boundaries F1 or R5 rate, and not anyone else's. Whoever runs section 4 does not
  compute or look at rev.ng's ARMv7 scores from `a66f087e1` for this decision.
* **If B is chosen:** the declaration is committed before the tag of the first sweep it applies to,
  and the gate reads it from that tag (5.2). It cannot be added, removed or narrowed for a sweep
  whose results exist. Lifting it later is allowed only after a fresh cost measurement (D10), never
  after seeing scores.
* **Tool neutrality:** the rule is "a (tool, arch) whose conservative N\* exceeds 13 may be declared
  not run, for cost". It is not "rev.ng on ARMv7". If another tool meets it, it gets the same
  treatment.

### 8.3 Earlier decisions this builds on

| decision | effect here |
|---|---|
| J=1 memory-cap kills are reusable (owner, 2026-12-03; `ci/AGENTS.md`, Memory-cap kills and reuse) | lowers A's cost in warm sweeps; ARMv7 kills stay rev.ng's results |
| Publication needs every tool from one sweep; internal runs are never published (owner, 2026-12-03; `ci/AGENTS.md`, Internal runs) | no option borrows rev.ng's ARMv7 rows from another sweep. An internal rev.ng-only run may measure cost (D10), never publish. |
| Job-deadline rows are `infrastructure_error` (#99) and the gate refuses them | makes every cut fatal; the reason D is untenable |
| Solo rerun (#114), 4 shards on every arch, cost-balanced assignment (owner decisions 2026-12-03; `ci/AGENTS.md`, Solo rerun and Shards). The owner chose cost balancing over raising the shard count. | A first uses measured costs (the owner's preferred lever) and only then raises N |
| Per-binary limits not to be changed (2026-12-03) | kept; the 3,600 s ceiling is what makes the conservative N\* an upper bound |
| `not_measured` split: `coverage` refused, `truth_gap` published (2026-12-03) | B's class is a third, separate class; `coverage` stays refused |
| `rfc-re-tool-tracks.md` D6/D9 (declared capability; not exporting is `not_applicable`, not failing) and D8 (orders fixed before results) | the model for B's registry field. B-i **extends** D9 with a separate class, `declared_not_run`, because the reason is cost, not capability (section 6.1). |

## 9. Decisions requested

### Decision log

**2026-12-04.** The owner answered this RFC with "추천대로 승인" ("approve as recommended"). The
review session relayed the answer. It covers the items requested now (section 8.1):

* **D1, decided (a):** decide after `a66f087e1` is collected.
* **D2, decided (a):** the reading rule of section 4 as written: the 240-minute shard target, the
  3,600 s conservative ceiling for cut or unreached binaries, and N ≤ 13. It is now
  pre-registered; it reads cost, cut and failure fields only, never scores (section 8.2).
* **D3, decided (a):** option A under R1 or R2. This explicitly approves reversing the earlier
  "예, 4-shard" decision (aa6c039, #114) for ARMv7 if N\* > 4.
* **D7, decided:** option C (removing rev.ng) is rejected.
* **D8, decided:** option D (accepting refusals) is rejected.
* **D10, decided (a), as a proposal:** a declaration, if one is ever made, is re-measured at each
  rev.ng pin, adapter or harness change. The internal rev.ng-only run that does this needs its
  own owner-approved dispatch.
* **D11, decided (a):** section 4's rule applies to every (tool, arch, track) that `a66f087e1`
  cuts, **angr and borer boundaries included** (section 7.1: their CDP8 boundary jobs also ran to
  the deadline in both recent sweeps, so excluding rev.ng alone would not make a sweep
  publishable).
* **Still deferred until `a66f087e1` is collected (P1): D4, D5, D6 and D9.**

Nothing is implemented by this decision. Every implementation it leads to still waits for
`a66f087e1` (section 8.1).

### Items

Each item has options and a recommendation. Numbers are for reference in review.

| item | subject | status |
|---|---|---|
| D1 | when to decide | decided 2026-12-04: (a) |
| D2 | the reading rule of section 4 | decided 2026-12-04: (a), pre-registered |
| D3 | option A if R1/R2 (may reverse the 4-shard decision) | decided 2026-12-04: (a), reversal approved if N\* > 4 |
| D4 | what to do if R3 | after `a66f087e1` is collected |
| D5 | B's report form | after `a66f087e1` is collected |
| D6 | B's mechanism (registry field, gate class) | after `a66f087e1` is collected |
| D7 | option C | decided 2026-12-04: rejected |
| D8 | option D | decided 2026-12-04: rejected |
| D9 | gate check that every sweep tool has rows | after `a66f087e1` is collected |
| D10 | revisiting a declaration | decided 2026-12-04: (a), as a proposal (its internal run needs an approved dispatch) |
| D11 | the same rule for every tool | decided 2026-12-04: (a) |

**D1. When to decide.** *Decided (a), 2026-12-04.*
(a) After `a66f087e1` is collected, by section 4. (b) Now, from the refused sweeps.
*Recommend (a).* The refused sweeps failed for fixed infrastructure reasons (3.2), and the fixes
for cost have not run yet (3.4).

**D2. The reading rule.** *Decided (a), 2026-12-04; pre-registered.*
(a) Accept section 4 as written: 240-minute shard target, conservative 3,600 s for cut or unreached
binaries, N ≤ 13. (b) The same with another target or margin, set now. (c) Decide the rule after
seeing the timings.
*Recommend (a), or (b) if the owner prefers another margin.* (c) is rejected: choosing the rule
after the numbers is the fitting risk D8 of `rfc-re-tool-tracks.md` rules out.

**D3. If R1 or R2: option A.** *Decided (a), 2026-12-04, including the 4-shard reversal if N\* > 4.*
(a) Keep rev.ng on ARMv7. Under R1, keep 4 shards and add the measured costs with the next change
that makes rev.ng's reuse cold anyway. Under R2, regenerate `ci/shard_costs.json` from `a66f087e1`
for every arch and set ARMv7 shards to N\*, in one reviewed PR after P1. **If N\* > 4, this
reverses the owner's 4-shard decision of 2026-12-03 (aa6c039, #114) for ARMv7, and `ci/AGENTS.md`'s
"revng: 4 on every arch" changes with it; approving (a) includes approving that reversal.** (b)
Option B anyway, to save the job-hours.
*Recommend (a).* B's saving is real, but its size is not yet known: the 162-168 job-hours of
section 3.3 come from unsharded runs and do not predict `a66f087e1`. A cost exclusion when the
work fits trades benchmark coverage for compute, and `AGENTS.md` ranks coverage above performance.

**D4. If R3 (N\* > 13).** *To be decided after `a66f087e1` is collected (section 8.1).*
(a) Option B, form B-i (section 6). (b) A+: change `sweep_plan.py` to split the ordinary ARMv7
rev.ng run so that N > 13 fits under the 256-job matrix limit. (c) Option C.
*Recommend (a).* At N\* > 13, one ARMv7 rev.ng job alone holds more than 39 hours of
conservative rev.ng work (a figure from `a66f087e1`'s own timings, unlike section 3.3's unsharded
lower bounds), so the cost question is real, and B-i reports it without charging or
crediting rev.ng. (b) is possible but buys a very large compute bill. (c) see D7.

**D5. B's report form.** *To be decided after `a66f087e1` is collected (section 8.1).*
(a) B-i: unranked in the 4-arch headline with a visible note; ranked in a shared-architecture view;
"not run (cost)" cells. (b) B-ii. (c) B-iii. (d) B-iv.
*Recommend (a).* See section 6.2 for why each other form is unfair to rev.ng or to the other tools.

**D6. B's mechanism.** *To be decided after `a66f087e1` is collected (section 8.1).*
(a) A tool-neutral registry field with an enum reason, pre-registered, read by the gate from the
sweep's tag; a typed gate class `declared_not_run` that refuses any row of a declared pair. (b) A
`--skip` input to `sweep.yml` per run. (c) Let the rows be missing and annotate the page by hand.
*Recommend (a).* (b) is not pre-registered and not reviewable. (c) is the silent absence that
`AGENTS.md` forbids.

**D7. Option C.** *Decided 2026-12-04: rejected.*
*Recommend rejecting it now.* Revisit only if E4 shows rev.ng cannot fit on x86_64, i686 or
aarch64 either. Even then, B per architecture is preferable to removing the tool.

**D8. Option D.** *Decided 2026-12-04: rejected.*
*Recommend rejecting it* (section 5.4), unless `a66f087e1` passes the gate, in which case D3 (a)
already holds.

**D9. The gate's no-rows hole (7.2).** *To be decided after `a66f087e1` is collected (section 8.1).*
(a) After P1, the gate requires every registered sweep tool (`sweep` not false, not LLM) to have
rows and boundary rows, unless a declaration covers the pair. (b) Leave it.
*Recommend (a).* It is needed for B and is a fairness check on its own.

**D10. Revisiting a declaration (only if B).** *Decided (a), 2026-12-04, as a proposal: its
internal run needs its own owner-approved dispatch.*
(a) A declaration is re-measured whenever rev.ng's pin, adapter or the harness changes, by an
internal rev.ng-only run (`sweep.yml` input `tools: ["revng"]`), read for cost only and never
published. It is lifted if section 4 then gives N\* ≤ 13. (b) It stays until M2.
*Recommend (a).* It keeps the exclusion tied to a measured cost, not to a past decision.

**D11. The same rule for every tool (7.1).** *Decided (a), 2026-12-04.*
(a) Section 4 applies to every (tool, arch, track) that `a66f087e1` cuts, angr and borer boundaries
included. The remedy order is the same: costs, then shards, then a declaration. (b) Treat rev.ng
alone.
*Recommend (a).* A rule that only ever names rev.ng is not a rule.

## 10. What this does not change

* M1's population: 4 architectures, 48 builds, 285,875 rows, `corpus/m1/corpus.json`, the manifest
  and the truth. Under B, ARMv7 stays in M1, and every other tool is measured on it.
* Per-binary and per-function limits (1,800 s binary timeout, 3,600 s budget, 300 s function), J=1
  for rev.ng on ARMv7, the 14 GB memory cap, the 290-minute deadline and the 350-minute job limit.
* The `infrastructure_error` refusal, the job-deadline rule (#99), the solo rerun (#114), the
  `coverage` refusal and `truth_gap` publication for recompile lines, and the one-sweep rule.
* The scorer id and the harness hash: nothing proposed edits a `SCORING` file or `reuse::HARNESS`.
  B must avoid `boundaries.rs` (5.2).
* Every other tool's runs, shards and limits. Under D11 the rule may extend to angr or borer, but
  only by the same evidence.
* Fission's treatment. It is one of the measured tools, built by the organisation FreshBench
  belongs to. Nothing here concerns it.
* Sample-set, M2 corpora and the RE tracks' definitions (R5's status rules are unchanged; only its
  page gains a "not run (cost)" label under B).
* The README, and `ci/AGENTS.md` beyond the one-line correction of section 3.4. They change only
  with an implementation PR.

## 11. What was not verified

* Whether the angr and borer jobs that lasted about 290 minutes left cut rows (7.1). Job times
  only; no artifact was downloaded.
* The cause of every failed job. Six logs were read (section 3.2). The rest are attributed by
  the start-time and duration pattern of section 3.2, which all six logs fit, and by the commit
  and workflow comments cited.
* #66 (`c3a671250`) was not analysed job by job. It failed on every arch and several tools.
* rev.ng's ARM support is read from its model names in the adapter and from rows produced in
  earlier sweeps, not from rev.ng's documentation.
* The 1.5-minute per-job overhead is from 6 jobs. The 17 % margin is a choice.
* No score of any tool was computed or read for this RFC.

## Appendix A: commands and sources

Read-only. All `gh` calls were against `fission-systems/freshbench`.

```bash
# refused sweeps and their gate output
gh issue view 62|66|74|124 -R fission-systems/freshbench
gh api repos/fission-systems/freshbench/actions/runs/<sweep run>      # start time, head sha
gh run list -R fission-systems/freshbench -w sweep.yml                # the five sweeps
# every job of the 32 evaluate runs of a3615ac00 and 6c8f06a2f, all attempts (paged, 40 per page)
gh api "repos/fission-systems/freshbench/actions/runs/<run>/jobs?filter=all&per_page=40&page=<p>"
gh api repos/fission-systems/freshbench/actions/jobs/<job>            # step timings
gh api repos/fission-systems/freshbench/actions/jobs/<job>/logs       # 6 logs: 141367058751,
#   141367064015, 142512470729, 142514082314, 142512533912, 142512427822
```

* Job-hours: the sum of (`completed_at` − `started_at`) of `run (...)` jobs, attempt 1. "Cut" in
  sections 3.2 and 3.3 means a duration of at least 289.5 minutes.
* Rows and binaries per architecture: the 960 `truth/<build>/<project>/targets.json` of a local
  copy of M1, each checked against its sha256 in `corpus/m1/manifest.jsonl.gz` (0 mismatches),
  counting `binaries` and their `functions`.
* Plan and job counts: `ci/sweep_plan.plan(population(manifest), registry, corpus["split"])`, run on
  the registry as is and with `revng.shards.armv7` set to 6, 8, 12, 13 and 16 (16 raises the
  256-job error).
* Cost table: `ci/shard_costs.json`, `costs.revng.x86_64` (count, sum, median, mean, count ≥ 3,600).
* Code read: `ci/leaderboard_gate.py` (`load_population`, `validate_rows`, `validate_recompile`,
  `validate_boundaries`, `main`), `ci/sweep_plan.py`, `ci/capped.sh`,
  `.github/workflows/evaluate.yml`, `.github/workflows/sweep-collect.yml`,
  `crates/freshbench/src/{shard.rs, report.rs, r5.rs, adapters.rs, reuse.rs, main.rs}`,
  `crates/freshbench/scoring_files.rs`, `adapters/revng/run`.
