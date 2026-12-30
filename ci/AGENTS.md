# AGENTS.md — `ci/`

Root `AGENTS.md` applies. These scripts install pinned tools and build corpus inputs; a version
change is a benchmark change.

## Pins and registry

- `ci/pins.env` is the version contract for the corpus, compilers, build images, decompilers and
  DecBench/rust-joern. Do not bump a pin to make a build pass. Change it only with a stated reason,
  the affected milestone/run, and a plan to regenerate invalidated results.
- `ci/angr-constraints.txt` pins every package angr installs; `setup_tool.sh` refuses one not
  listed. Regenerate it (`pip install angr==$ANGR_VERSION; pip freeze --all`) when ANGR_VERSION
  changes: a floating dependency changes angr's reuse key in every job.
- **Ghidra's JVM** is `JAVA_VERSION` (setup-java's `JAVA_HOME`), and only that: Ghidra's launcher silently
  falls back to any JDK it finds when it rejects `JAVA_HOME` (with 21 pinned, Ghidra 12.2 ran on the runner
  image's JDK 25 until 2026-12-09). `ci/ghidra_jdk_check.sh` (called by `setup_tool.sh`) stops the job unless
  Ghidra's LaunchSupport picks `JAVA_HOME`. A Ghidra pin that needs a newer Java changes `JAVA_VERSION` with it.
- `ci/tools.json` is the publishable-tool registry. A new tool needs a maintained upstream
  repository, a working adapter, an evaluation path and a registration entry. LLM-based
  decompilers are not added to the public ranking.
- Each non-Fission tool's `version` in `ci/tools.json` names the version provenance records, with
  `{KEY}` for a pin of `ci/pins.env`. It lives in the registry, not in Rust, so registering a tool
  does not change the scorer identity. `provenance::tests` checks every rule against the pins.
- `tracks` of a `ci/tools.json` entry (callgraph, jumptables, xrefs, disasm) is the tool's
  pre-registered declaration of the analysis exports it prints (`docs/rfc-re-tool-tracks.md`, D6):
  it changes only by a reviewed PR, only together with an adapter that prints the track, and a
  track left out is `not_applicable` for the tool, never a failure. R5 (robustness and cost) needs no
  declaration: `freshbench report --tracks` (`r5.rs`) gives every tool that runs a status per binary and
  mode; while a run is an `infrastructure_error` (the job's deadline, unreadable output, a kill, timeout or
  crash-after-kill beside other binaries never rerun alone) it writes no tracks pages and warns, and the
  other pages and its exit status are unchanged (owner decision 2026-12-04). `pages.yml` does not pass
  `--tracks` yet, so publishing R5 is a reviewed one-line change there (a corpus's nav gets the tab once its
  `<site_path>tracks/` exists; `tracks` is a reserved root name). `engine` of an entry names the registered
  tool whose engine its list mode runs (r2dec: radare2): R5 counts that analysis once, under the engine's
  own entry, never with the other's runs (D12, owner decision 2026-12-04). `languages` (default `["c"]`)
  is the same for corpora (`docs/rfc-multilang-corpus.md`). radare2 core is the one entry of its
  engine: r2dec and r2sleigh declare nothing, and its entry has `"boundaries": false` (its boundary rows repeat r2dec's analysis; the job still runs to export the tracks, the row is not in the boundary table). Fission declares nothing until D15 has a mechanism.
- Never replace a pinned commit with a branch, tag or "latest".
- **Corpora** (RFC M2, CPP-9): a frozen corpus is `corpus/<id>/` with its pinned `manifest.jsonl.gz`
  and `corpus.json` (`ci/corpora.py` lists and checks the fields: language, dataset revision,
  qualify-arch run, manifest sha256, arches, compilers, configs, projects, truth files, targets,
  `recompile`, `site_path`, `split`, `dedup`). M1 is `m1`. The gate, `sweep_plan.py`, `sweep.yml`,
  `sweep-collect.yml`, `collect_runs.sh` and `pages.yml` read a corpus from there and never from
  constants, so a corpus is added by committing its files, never by a code edit; never branch on a
  corpus id. A record written before corpora (a bare run list, a provenance or sweep manifest
  without `corpus`) is M1's. No corpus may have the id of a top-level entry of the site
  (`corpora.reserved_ids`, derived from `ci/site_i18n.py`: the language mirrors, `dedup`, `sample`,
  the landing and speed files): a corpus publishes at `/<id>/`.
- **Retired corpora** (`corpus/retired.json`, `corpora.retired`; M1 since 2026-12-21, owner decision): a
  retired corpus stays a corpus (loaded, listed, checked against old records, its files and data pinned) but
  publishes nothing. `load_run_list` refuses runs of it, `corpus_pages.py plan` refuses a dispatch of it and
  drops it from the last deploy's record, `sample_publish.py` refuses its sample section, the landing page
  (`assemble_landing.py`) shows a notice for it, `sweep-collect.yml` never dispatches pages.yml for a sweep
  of it, and `rotating-sample.yml` does not draw it. Retire a corpus
  by a reviewed change of that file, never by editing its `corpus.json`, and never by deleting its data.
- `ci/leaderboard_runs.json` lists, per corpus id, the `evaluate` run IDs its public ranking is
  built from (`{"m1": [...], "m2-cpp": [...]}`): each list is one table, so a table cannot mix
  corpora, and a run is in one list. A push to `main` that changes it publishes the rankings, so
  change it only with a reviewed PR.
- **Never pooled**: every evaluate job records `corpus` and `corpus_manifest_sha256` in its
  `provenance.json` (`evaluate.yml` input `corpus`, default `m1`). The gate (`--corpus-id`) reads
  the population from that corpus's files, requires every row to be one of its targets, and
  refuses a table whose jobs name two corpora, another corpus, another manifest or another
  qualify-arch run (`validate_corpus_provenance`); `provenance meta` refuses two corpora too. A
  corpus with `"recompile": false` (owner decision M2-D20: a non-C corpus at first publication)
  has no recompile column: the gate refuses its recompile side files and `report --no-recompile`
  leaves the column out.
- A full sweep of one corpus is `sweep.yml` (manual dispatch on `main`, input `corpus`, default
  `m1`; its arches, default split and qualify run from `corpus.json`). Only one sweep runs at a
  time, of one corpus or two: the start refuses while another sweep's evaluate runs are not done,
  and reuse and job times come from earlier sweeps of the same corpus. It tags the commit `sweep/<id>`,
  dispatches every `evaluate` run from that tag as `ci/sweep_plan.py` splits them, and records the
  run IDs in the artifact `sweep-<id>`. Each run asks `sweep-collect.yml` to check the sweep when
  it ends (an hourly schedule does too); once all are done it runs the publication gate
  (`ci/collect_runs.sh`, shared with `pages.yml`), and publishes when it passes (dispatches
  `pages.yml` with `deploy=true`) and records the run list in an issue, otherwise it opens an issue
  with the refusal. The issue says "published" only once the pages deploy succeeded. A tool whose
  registry entry has `"decompile": false` (no evidence to score) runs in the boundary track only; one with `"sweep": false` is left out of sweeps. Manifold has
  it: rustc needs ~14 GB for its crate, and on a 16 GB runner the build is killed (with 16 GB of
  swap, the runner was lost after 50 minutes). rev.ng has it too (owner, 2026-12-08): it took 82% of the
  finished job-hours of sweep `a66f087e1` (972 of 1,182) and kept that sweep running for days; it stays
  registered, with its shards, for a run dispatched by hand. One with `"sample": false` is left out of
  `sample.yml`'s default list (`ci/sample_tools.py`) and runs there only when named; rev.ng has it
  (owner, 2026-12-16): its sample job did not finish within the 350-minute job limit, and an unfinished
  job leaves no sample page (`docs/sample-set.md`).
- **r2sleigh's environment** is the inputs of its build (`ci/r2sleigh_build_info.sh`: pinned commit, Cargo.lock,
  rustc, cargo, C++ compiler), not the bytes of `r2s`: that build is not bit-reproducible and its output does not
  depend on the bits (identical on 3 builds). A toolchain or lock change is a new environment.
- **Internal runs** (`sweep.yml` input `tools`, e.g. `["fission"]`): a run of those tools alone, tagged
  `internal/<id>`, never collected or published. `ci/internal_carry.py` sets its results beside another sweep's
  other tools (marker `INTERNAL.json`, `"internal": true` in every provenance) and `freshbench internal compare`
  prints the comparison for maintainers. That mixes sweeps, so the publication gate, the official `report`,
  `provenance meta` and `speed` refuse any such run (`freshbench::internal`). Never put it on the site. Every evaluate job records its `sweep` and `internal` in its provenance, and the gate
  requires all runs of a table to be one non-internal sweep (`require_one_sweep`), so an internal run listed
  beside an older sweep's runs is refused without any marker; a manual evaluate run (no sweep) cannot be published. `sweep` and `internal` are free inputs of evaluate.yml, so the gate
  also checks (`verify_sweep_runs`) that each job's evaluate run is listed in the `runs` of its sweep's `sweep-<id>` manifest
  (fetched by `ci/collect_runs.sh`); a missing or unreadable manifest refuses.
- **Recompile side files** (`validate_recompile`): every `*.recompile.jsonl` line beside the rows must carry the
  table's one recompile id (made by the rows' scorer) and the build image's toolchain, one per build. A line without
  a score is read by its typed `not_measured_class`, never by its text (owner decisions 2026-12-03): a `coverage`
  line (the run had no toolchain for the build: an unsupported compiler or architecture, a local `--toolchain`
  run) is refused, fail-closed, so a partial recompile column is never published; a `truth_gap` line (the target
  has no `high_pc`, a property of the target and the same for every tool) is published as not measured, and no
  tool may have a score for that target. Do not relax the coverage refusal, and do not classify by reason text.
  An entirely absent recompile track is unmeasured (evaluate does not currently run it); once any side
  file is present, every non-clone row with a nonempty output hash must have a matching side line.
  The gate refuses missing lines, orphan lines and mismatched hashes. Reuse entries for one tool must
  agree on their recorded execution environment hash as well as version, adapter and harness.
- **Memory-cap kills and reuse**: decided per binary in `reuse.rs` (`reusable`, `listing_reusable`), not per job.
  A failed call's text ends with how the process ended (`[signal: 9 (SIGKILL)]`, `[exit status: 137]`); a kill
  is the tool's result only for a binary that ran alone (J=1, rev.ng on armv7); beside other binaries it is never
  reused. A wrapper that hides its child's death shows nothing in the text, so a job that ran several binaries at
  once and was killed at the cap also marks every binary that ended in a crash or a kill as not reusable
  (`freshbench reuse-mark-kills`, from `oom-kills`). A binary on which every function hit the tool's own time
  limit is a finished result and is reused; the job deadline's cut and unreadable output never are. A boundary
  listing's failure or empty list is reused with its text.
- **Solo rerun** (decompile track; owner decision 2026-12-03): a binary that ran beside others (J>1) is
  decompiled again **alone** under the same limits, after all others ended, when it ran into one of FreshBench's
  own time limits, was killed at the cap, or crashed once the cap killed anything (`adapters::needs_solo_rerun`,
  `adapters::solo_rerun`, called by `freshbench decompile`). The rule is the same for every tool and reads no
  tool's wording:
  - **Timeouts are FreshBench's limits, read structurally**: a call the harness stopped at its per-call limit, or
    the binary's budget spent (counted from the harness's clock, `CallStats::timeouts`), **and** a function an
    adapter marks `"timed_out": true` because it stopped at the per-function limit that adapter sets for
    FreshBench, taken from the tool's own state (adapters/README.md). Never the error's wording. Each tool:
    | tool | limit inside the tool | set by | structured signal | marked |
    |---|---|---|---|---|
    | ghidra | `GHIDRA_FUNCTION_TIMEOUT` (300 s) | the adapter | `DecompileResults.isTimedOut()` | yes |
    | ghidra-rs | `GHIDRA_RS_FUNCTION_TIMEOUT` (300 s) | the adapter | its own `recv_timeout` | yes |
    | fission | `--timeout-ms` = `--function-timeout-s` | the harness | none: fission_cli's per-function JSON has only text (`nir_timeout: … timed out after`, an assembly fallback) | no: charged to the tool until fission_cli reports it structurally. Note for whoever adds that marker: a Fission timeout row arrives today with `code` set to its **assembly fallback** (`fell_back`, `fallback: assembly`), and `adapters.rs` (the `Tool::Fission` branch of `call`) takes `code` and never reads `error`, so the row is scored as an assembly blob, not recorded as a timeout; the marker must turn such a function into a timeout record too |
    | ghidra (analysis) | `-analysisTimeoutPerFile` 1800 s | the adapter | none per function (analysis stops, the script still runs) | no |
    | manifold | `MANIFOLD_TIMEOUT` | unset by FreshBench; list mode only | — | no |
    | angr, kuna, unlace, borer, zword, revng, r2dec, r2sleigh, radare2, reko, b2r2 | none | — | — | the harness's limits apply |
    A tool-side timeout FreshBench did not configure stays the tool's failure.
  - **Kills** are read in the one documented form: SIGKILL as `run_measured` saw it, or as an adapter reports
    its child's death (`adapters/common/exitnote.py`; `is_oom_kill`).
  - Only the solo result is the tool's: it replaces the first, is recorded and reused like a J=1 result (D1),
    and its `timing.jsonl` line has `jobs: 1` and `solo_rerun` (the first run's outcome by failure kind, its
    cost, the job's kill count); `speed` counts both runs' cost. A solo rerun the job's deadline leaves no time
    for or cuts makes every function of the binary the deadline's (`job_deadline`, infrastructure_error), and
    any such row makes the gate refuse the whole leaderboard (`ci/leaderboard_gate.py`): it is never the tool's
    failure. `reuse-mark-kills` leaves a binary that ran alone (`jobs` 1 in its timing) reusable. Never raise
    the limits or change J for this. The boundary track does not rerun alone yet.
- **Shards**: a tool entry with `"shards": {"<arch>": N}` (revng, out of sweeps since 2026-12-08: 4 on every arch; armv7 since 2d643fb on 2026-12-03,
  x86_64/i686/aarch64 by the owner on 2026-12-03 with the solo rerun; earlier sweeps, `a3615ac00` and
  `6c8f06a2f` included, ran it unsharded) runs that arch in N jobs per (project, build) job
  (`freshbench decompile|boundaries|rescore --shard KofN`). It is for a tool whose work does not fit the
  290-minute job deadline; reuse keys are per binary and do not mention the shard. Artifacts are named
  `...-sKofN`. **Which shard holds a binary is balanced by pinned cost** (owner decision 2026-12-03): the
  job's binaries, most expensive first by `ci/shard_costs.json` (ties by project/binary/build, so one binary's
  copies in several builds take turns over the shards), each go to the
  shard with the least cost so far (`shard::balance`, `shard::assign`); a binary with no recorded cost counts as
  the median of its tool on its arch, else the median of all its tool's costs (an arch with none yet), else 1.
  A binary or shard count the job's plan does not hold stops the command (`Plan::holds`); only a process that
  never called `balance` (no command) falls back to a hash. The table is embedded in `freshbench` at build time and written by
  `ci/shard_costs.py` from a sweep's `timing.jsonl` (wall time, a solo rerun's first run included), with its
  source; never live timing. Regenerate it from a finished sweep's collected artifacts in a reviewed PR: a
  binary that moves to another shard is not found by the next job's reuse (its artifact name is per shard),
  so the change costs one cold run of the moved binaries. The boundary track is balanced by the same
  (decompile) costs.
- **Sample publication**: `ci/sample_publish.py` checks the `tool_set` record in a sample section's
  `results.json` against `ci/tools.json` (the default sample tool set from `ci/sample_tools.py`, the
  evaluated tools and exclusion reasons), `left_out_rows == 0` and the listed tools. A `tools` subset of
  `sample.yml` is preview-only; `sample-site` is uploaded and fetched only after this gate passes, and
  the Rust record (`sample::tool_set`, same registry rules and reason strings) must agree with it.
  It also requires the section's corpus (told by the sample header's manifest sha256 and revision) to be
  a corpus here that is not retired (`corpus_problems`).
  Never weaken the gate to publish a partial or subset sample.
- **Collection volume**: `ci/collect_runs.sh` (gate and pages) fetches artifacts with `ci/fetch_artifacts.py`,
  which leaves out `records.jsonl.gz` (83% of an evaluate artifact; only the sample section reads it).
  Do not go back to `gh run download` there: a sweep's whole collection then runs into the account's
  egress limit (HTTP 503).
  A sweep also has more artifacts than one hour's API limit allows downloads, so the fetcher waits for
  the reset GitHub names (`rate_limit_wait`) instead of failing; keep that wait when changing it.
- **Concurrency**: one setting, sweep.yml's `total_parallel` (default `TOTAL_PARALLEL` = 40 in
  `ci/sweep_plan.py`), caps the evaluate jobs of a whole sweep, so other repositories of the
  organization keep ~20 of its 60 job slots.
- **Output reuse** (`crates/freshbench/src/reuse.rs`): a non-Fission job takes a binary's output
  from an earlier run when the key matches exactly (tool, pinned version, adapter files, the
  environment `ci/setup_tool.sh` records, harness sources, binary, requests, limits), instead of
  running the tool; every score is recomputed. Each job's `provenance.json` lists every binary's
  key and the run an output came from, and the publication gate refuses a reused output whose key
  differs, a reused Fission output, and a table mixing a tool's versions, adapters or harnesses.
  Outputs live in the runs' artifacts (90 days); a reused output is uploaded again, so a sweep
  within 90 days of the last keeps them. A new adapter, pin, harness or environment change is a miss.

## Current v2 path

- `ci/qualify_arch.sh` requires `owner/repo@full-sha`; it builds in the pinned cross image with
  no network, applies both O0 gates (at least 300 eligible functions each), then runs
  `freshbench prepare`. `FRESHBENCH_BIN` must be a Linux build used inside the image; do not
  substitute a host binary. Each build container is confined (`--cap-drop ALL`,
  `no-new-privileges`, memory and process limits) and mounts only its own `builds/<cfg>/`; the
  script writes its logs to `logs/`, which no container mounts, and copies licence texts as
  regular files only (`ci/test_qualify_sandbox.py`). Keep any host write out of a mounted dir.
- `ci/setup_tool.sh` installs one decompiler from the pins and exports `FB_ADAPTER`.
  Adapters must not download or update a tool while a benchmark run is in progress.
- The `qualify-arch` and `evaluate` workflows are the v2 entry points. Their artifacts are inputs
  to results, so preserve the run's `provenance.json` and do not edit artifacts by hand.

`ci/setup_systemd_user.sh` gives `evaluate.yml` the user systemd that `ci/capped.sh` needs: every
tool runs under a 14 GB memory cap without swap, so running out of memory costs the killed call,
not the runner and with it every row of the job. The script sets its own and the harness's
`oom_score_adj` to -1000 (passwordless sudo), so the kernel can only kill tool processes, which
raise themselves to 1000; a killed tool's memory is uncharged only after it leaves the cgroup's
task list, and in that moment the harness was the next victim (#76). A job with such a kill uploads
`oom-kills.txt` and offers nothing for reuse. Review the script before adding another caller.

## Rules

- Never print, commit or pass secrets through script arguments. CI uses the workflow token only.
- Do not weaken a gate (minimum function count, offline build, SHA check, stripped-input check) to
  make a candidate qualify. Report the failure instead.
- A qualification run that fails is evidence. Preserve its `status.json` and logs; do not rewrite
  the status to a success.
- Changing a script must keep the workflow inputs and exported environment variables consistent
  with the calling workflow.

## Verification

There is no shell unit-test suite. For a script change, run `bash -n` on every changed shell
file, then exercise the relevant workflow on one project with the pinned image. If that cannot be
done, report the check as **Blocked**. Do not claim a qualification or evaluation passed from a
local syntax check alone.

## New-language qualification (#163)

The owner approved 50% valid line-mapping coverage of a fixed, manifest-ranked
sample (100 targets per build stratum, or all if smaller).
`qualify-language.yml` and `ci/language_qualification.py` generate evidence only;
a passing certificate and maintenance record are pinned by digest in
`tools.json` per immutable corpus before a language declaration. Missing rows,
infrastructure errors, and unqualified tools cannot enter a non-C sweep.
`ci/language_inputs.py` verifies the exact pinned input subset before any
evaluation that takes its inputs from the dataset: every non-C one, and a C
corpus whose `corpus.json` says `"inputs": "dataset"` (`corpora.inputs`). Another
C corpus (M1) takes them from its qualify run's artifacts. The gate replays the
certificate and checks current version, scorer, budget, context and full
row/timing coverage; a C corpus needs no certificate. See `docs/language-qualification.md`. Never commit raw results or
declare support from a pilot. `python -m unittest ci.test_language_qualification`
exercises synthetic evidence and rejection, not actual qualification.

## Research coverage
`research_coverage.py` is local, unranked coverage for D1/D2/D5 reports.
The independently prepared population, not reports, determines denominators.
Never feed it to pages, sweep, or leaderboard publication.
