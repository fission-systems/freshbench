# Sample set: details

The README's [Sample set](../README.md#sample-set) section says what the sample is, how it is
chosen, what it is [biased towards](../README.md#sample-biases) and how to run one tool on it.
This page holds the rest, moved from the README: the measured cost of one run, the rescoring
of other tools, the `/sample/` section of the site, a run of every tool in Docker and the optional
regression gate.

**It is never a ranking.** Nothing on this page changes that.

## Cost of one run

Measured once, Fission (quick-release build, `--jobs 2`) on the whole sample: 910
rows, 48 binaries, 26.5 minutes of wall time on a Mac that was running other
builds at a load average of ~150, 9.5 minutes of CPU (decompile 24 min, scoring 2.4
min). On an idle machine expect about the CPU time divided by `--jobs`.

## Next to other tools

Download the `eval-*` artifacts of the last sweep
(`gh run download <run> -p 'eval-*' -D sweep/`) and add `--others sweep/`: their
outputs for the sample's binaries are rescored by the same scorer (so every tool is
scored by one scorer id; rows are not copied) and shown beside yours with the
95% interval and sample size. The report names each imported tool's version,
evaluate run and artifact date (from the artifacts' `provenance.json`; the date is
the file's, so the download time) and says that their outputs came from full
address lists and yours from the sample's. Two versions of one tool in the
artifacts are refused. Outputs left in `sample-run/root/results` by an earlier
run are deleted when `run` starts. If the artifacts lack some binaries, the report is
restricted to the rows every tool has and says PARTIAL.

## On the site

The sample has a section of its own, `/sample/` (linked from the leaderboard's
navigation as "Sample set (not a ranking)"), headed "Sample set (m1-sample-v1: 910 rows, 786
distinct functions, 48 builds) — not a ranking". It is never part of the leaderboard: no row of it is in the
official table, its ranking, its Pareto chart or the dedup view, tools are listed alphabetically, and
`freshbench report` refuses sample data (a `SAMPLE.json` marker or `"sample": true` provenance), as
does the publication gate (`refuse_sample`, unchanged). The page shows, for each tool, its version, the
run and date its output is from, the scorer id, scored/rows and the perfect rate and mean GED with
their 95% intervals over unique functions (#84), and it separates two kinds of tool:

1. *run on the sample*: Fission, started by the workflow on the sample's addresses (about 20 per binary);
2. *rescored from sweep outputs*: the other tools, taken from the newest fully successful sweep's `eval-*`
   artifacts with `--others` and rescored by the same scorer. Their sweep jobs asked for every selected
   function of the binary (up to 300), so the two kinds are not like for like (see the README).

It is produced by the manually dispatched [sample](../../../actions/workflows/sample.yml) workflow
(`sample run` and `sample site`; no schedule, no pull-request trigger), which uploads the
`sample-preview` artifact and, with `publish`, `sample-site`; it never dispatches `pages.yml`. The section
reaches the site in one of two ways:

1. *With any official deploy.* Every `pages.yml` build (and its landing-page bootstrap), after the gate,
   copies the `sample-site` of the newest successful `sample.yml` run on main into `site/sample/`
   (`ci/fetch_sample_section.py`; workflow file, branch, event and head repository are checked and the
   artifact must be exactly `index.html`, `results.json` and `SAMPLE.json`), because a Pages deploy replaces the whole site.
2. *Before any official deploy.* While no official leaderboard has ever been deployed, a publishing run
   also deploys the landing page plus `/sample/` itself (`sample-deploy.yml`, called by `sample.yml`).
   It refuses, and does nothing, when the live `summary.json` exists, when any `pages.yml` run has ever
   had a successful `deploy` job, or when any `pages.yml` or `sweep-collect.yml` run is queued, in
   progress, waiting, requested or pending (`ci/sample_only_guard.py`, checked in `build` and again immediately
   before the deploy step; fails closed). It uses its own concurrency group, so it cannot cancel a queued
   official run, and it deploys exactly its own run's section, never an older one. After the first sweep is
   published it refuses permanently and the section rides with official deploys. The residual window is the
   few seconds between its last check and the Pages call.

The other tools' outputs (`ci/sample_sweep.py`): `sweep=latest` takes the newest sweep whose evaluate runs
all succeeded. If there is none, or the artifacts cannot be downloaded (e.g. HTTP 503 egress limit), Fission
runs alone and the page says plainly why. `sweep=<id>` uses only that sweep's successful runs and is
labelled PARTIAL with the missing arch/track runs; there is never a silent fallback to another sweep.
A section older than its artifact's 90 days drops out of the next official deploy.
Locally: `freshbench sample site sample-run --info info.json --out DIR`.

## Every tool, in Docker

`ci/sample_docker/run.sh` runs the decompile tools a sweep runs (every `ci/tools.json` entry
without `"decompile": false` or `"sweep": false`) on the sample, one after another, in one sample
work directory, in a `linux/amd64` Ubuntu 24.04 container. rev.ng (`"sweep": false`) runs only when
named; a registered decompile tool that was not run is listed as **NOT RUN** on the report and in
`STATUS.md`, never left out silently. Tools run one at a time on purpose: the time limits are wall
time, so tools sharing the CPU or memory would hit them more often, and those timeouts and kills
would count as the tool's failures. In CI each tool has a runner of its own. It needs only Docker; on Apple
Silicon the container runs under emulation and is several times slower.

```bash
ci/sample_docker/run.sh
```

```bash
ci/sample_docker/run.sh ghidra angr
```

`FB_RESUME=1` keeps the last work directory and runs only the tools named again (a failed tool, or
rev.ng added later); with no tool named it only writes the report again.

```bash
FB_RESUME=1 ci/sample_docker/run.sh revng
```

The image (`ci/sample_docker/Dockerfile`) stands in for `evaluate.yml`'s `ubuntu-24.04` runner:
`ubuntu:24.04` pinned by digest, Python at `PYTHON_VERSION` and the Temurin JVM of `JAVA_VERSION`
from `ci/pins.env`, and Rust for the source builds. It also carries the JDK 25 the runner image
keeps under `/usr/lib/jvm`: Ghidra 12.2 needs Java 25, rejects the pinned `JAVA_HOME` (21) and falls
back to that JDK, so on CI Ghidra runs on the runner image's Java 25, not on the pinned 21. Inside, `inside.sh` does for each tool what
the workflow does:

1. *build*: the build job's own commands for the tools built from source (Fission, Unlace,
   ghidra-rs, r2sleigh, r2dec) and rev.ng's download, at the pins;
2. *setup*: `ci/setup_tool.sh <tool>`, unchanged, with the runner's variables given as files:
   `RUNNER_TEMP` a fresh directory holding `bins/` (and `revng-dist/`), `GITHUB_ENV` a file read
   back afterwards, and `python` a fresh virtual environment of the pinned Python;
3. *decompile*: `freshbench decompile` with the run job's `--jobs` table (at most the CPU count;
   `FB_JOBS` overrides it);
4. *rescore*: `freshbench rescore` into `rows/<tool>.jsonl`.

Then `freshbench sample report` writes `report/index.html` over every tool that finished.
A tool that fails at any stage is not left out: `STATUS.md` and `status.json` list it as
**failed** with the stage, exit status, time and log (`logs/<tool>.<stage>.log`), and the report
carries a `FAILED:` note for it. Its rows, if any, are not shown beside the complete tools'.
The exit status is 0 only when every tool ran.

Results go to `sample-docker/` (`FB_SAMPLE_OUT`); built tools, cargo targets and the corpus files
stay in the Docker volume `freshbench-sample-cache` (`FB_SAMPLE_CACHE`), so a second run builds and
downloads nothing again. The corpus files are checked against the pinned manifest on every run
(`ci/fetch_sample_corpus.sh`). `FB_DOCKER_BUILD_ARGS` and `FB_DOCKER_RUN_ARGS` pass extra arguments
to `docker build` and `docker run`, e.g. `--memory 14g` for a per-container memory limit.

It is not a CI run, and its numbers are sample numbers, never a ranking: no output is reused from
earlier runs, there is no 14 GB cgroup cap per tool (`ci/capped.sh` needs systemd; the container's
`--memory` limit applies to everything in it), and there is no job deadline unless
`FB_TOOL_DEADLINE_MIN` sets one per tool (CI's is 290 minutes). rev.ng alone can take many hours. `ci/test_sample_docker.py`
checks that the Docker run keeps following the workflow (OS, pins, build commands, `--jobs` table).

## A regression gate for your tool

Optional, and no baseline is checked in, since one would pin a tool version:
`sample baseline sample-run/rows/<tool>.jsonl --out base.json` on a good build, then
`sample check <rows> --baseline base.json` fails when the perfect count or the number of scored
rows drops, and prints the total distance on the rows both scored next to the perfect count.

For a decompiler's own pull requests there is a per-row version of this check:
[`docs/tool-ci.md`](tool-ci.md), a reusable GitHub action that runs the tool's base and head builds on
the sample in one job and fails when any row regressed (`freshbench sample diff`), even when as many
rows improved. Its results are sample results, refused by the gate like these.

`freshbench sweep run sample-run/root ...` also works on the sample root for the
Fission loop (resume, `sweep diff`).
