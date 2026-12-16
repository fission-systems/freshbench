# Sample set: details

The README's [Sample set](../README.md#sample-set) section says what the sample is, how it is
chosen, what it is [biased towards](../README.md#sample-biases) and how to run one tool on it.
This page holds the rest, moved from the README: the measured cost of one run, the rescoring
of other tools, the `/sample/` section of the site and the optional regression gate.

**It is never a ranking.** Nothing on this page changes that.

## Rules per corpus

The rule is chosen by the language of the corpus truth (`sample::Rule::for_language`), never by a
flag. A language without a rule has no sample set, and `sample generate` refuses a corpus whose
builds are of more than one language.

| rule | corpus | language | size bands from |
|---|---|---|---|
| `m1-sample-v1` | `M1` | C | the C source CFG (`csyntax`, `cfg`) |
| `m2-cpp-sample-v1` | `m2-cpp` | C++ | the C++ source CFG (`lang::cpp`): the function at its declaration line, checked by its qualified name, the graph the C++ scorer builds |

`m2-cpp-sample-v1` is `m1-sample-v1` with its name as the prefix of both hashes (RFC M2, CPP-8): one
binary per build, at most three binaries per project, at least 60 selected functions in a binary, and
the same band quotas (20 rows per binary at most). A C++ function with no declaration line, or one
`lang::cpp` cannot build a graph for, is unbanded and never sampled; it is never looked up by name
alone. A sample file whose header names a rule with another rule's corpus is refused, and
`sample check` refuses to compare a baseline with rows of another rule.

No `m2-cpp` sample exists yet: it is generated from the corpus truth once the corpus is qualified and
built (`corpus/m2-cpp/README.md`). `sample report` labels a report with its rule's corpus and
language. The sample page (`sample site`) is written for M1's sample and refuses another rule's
sample until it has its own text.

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

## Every tool on the sample

The manually dispatched [sample](../../../actions/workflows/sample.yml) workflow (no schedule, no
pull-request trigger) runs every registered decompiler that is not LLM-based on the sample, one job
per tool, and writes one page from all of them. Each tool is asked for the same addresses (about 20
per binary), with the same `freshbench sample run` command, and its rows are scored by the same
scorer (`load_table` refuses rows of two scorers). Each tool is built and installed exactly as
`evaluate.yml` builds it, from `ci/pins.env` and with the same cache keys; a test
(`ci/test_leaderboard_gate.py`) holds the build steps equal. Fission is no exception: it differs
only in being started through its built-in path instead of an adapter.

* **Which tools.** The `tools` input: `[]` (the default) is every tool in `ci/tools.json` without
  `"llm": true` and without `"decompile": false`, the rule language qualification uses
  (`ci/sample_tools.py`), except a tool whose entry says `"sample": false`. A list names a subset
  and may name such a tool; a name outside that set is refused. A subset is **preview-only**:
  only a run of the complete default tool set can be published. `results.json` records `tool_set`
  (the required tools, the tools actually evaluated, the missing ones and why other registered
  tools are excluded), and `ci/sample_publish.py` checks it against `ci/tools.json` together with
  `left_out_rows == 0` before `sample-site` is uploaded or fetched for a deploy. A partial tool
  set, an extra tool outside the default set, missing sample rows or a missing record stays in
  `sample-preview`; `publish` then fails rather than uploading a public section.
* **rev.ng is not in the default list** (`"sample": false`, owner decision 2026-12-16). In run
  49590212445 its job was cancelled at the 350-minute job limit (17:42 to 23:32 UTC) while every
  other tool had finished, the longest (angr) in about 2 h 15 min; in run 49577895159 it was still
  running after 2 hours. A job that does not finish leaves no page, so with rev.ng in the default
  list no page could be written. This is a limit of the runner, not a result: rev.ng has no
  rows on the page, no score and no failure count; the page names it as left out by the registry,
  and it stays registered. A
  run that names it in `tools` still runs it, and the page then needs its job like any other.
* **Fail closed.** A tool's failures inside its run (crash, timeout, unsupported target) are rows
  and count against it. A job that does not finish leaves no page at all, not a page without that
  tool: the page job needs every tool job, and `ci/sample_tools.py info` refuses a tool without rows
  or outputs.
* **Same rows for every tool.** As before, rows of a binary some tool has no output for are left
  out for every tool, and the page says how many (PARTIAL).
* **What it shows.** Tools in alphabetical order, each with its pinned version, the run and date,
  the scorer id, scored/rows and the perfect rate and mean GED with their 95% intervals over unique
  functions (#84). Every tool is listed under "run on the sample"; nothing is imported from a sweep.
  The leaderboard's publication policy decides which tools are shown (registered, maintained, not
  LLM-based) and the page notes the ones it leaves out.
* **Every metric.** Below that table, every other metric the rows carry, rendered by the
  leaderboard's own code (`report::aux_table`, `render_recovery`, `dim_table`), so definitions and
  denominators are the leaderboard's: perfect rates on the FreshBench and Joern CFGs, types
  perfect, locals coverage, Union, Intersection, strict, normalized GED and the failure counts;
  recovery (constants, strings, imported calls, call arguments, member accesses, arity, parameter
  types, return type); and the perfect rate by function size, architecture, compiler and
  optimization. Tools are alphabetical, with no rank, no "Δ to next" column and no gap pages.
  Recompilation is not measured on the sample yet (its cells read `-`); boundaries, cost and the
  RE tracks are not run on it yet. `results.json` has the same counts per tool under `metrics`.
* **Tools not on the page.** `ci/sample_tools.py info` writes `not_run`: every registered, non-LLM
  decompiler the run did not start, with why (`sample_false`: the registry keeps it off the
  default list; `not_named`: the run named a list without it). The page names each with that
  reason, so no tool is silently absent.

The result is the `sample-preview` artifact (the page, every tool's rows, the report and each tool's
environment); with `publish` and a passing publication gate, also the page as `sample-site` (see
below). Locally: `freshbench sample site sample-run --info info.json --out DIR`.

## On the site

The page is published at `/sample/` (linked from the site's navigation as "Sample set (not a
ranking)"). It is never part of the leaderboard: no row of it is in the official table, its
ranking, its Pareto chart or the dedup view, and `freshbench report` refuses sample data (a
`SAMPLE.json` marker or `"sample": true` provenance), as does the publication gate
(`refuse_sample`, unchanged).

* **How it gets there.** A `sample.yml` run dispatched with `publish` uploads `sample-site` only
  after the sample publication gate (`ci/sample_publish.py`) passes: the complete default
  decompilation tool set, every sample row covered and `results.json`'s `tool_set` record matching
  `ci/tools.json`. Every `pages.yml` deploy (the landing-page bootstrap and the official build,
  after the gate) copies the `sample-site` of the newest successful `sample.yml` run on main into
  `site/sample/` (`ci/fetch_sample_section.py`: workflow file, branch, event and head repository
  are checked, the artifact must be exactly `index.html`, `results.json`, `SAMPLE.json` and their
  two translations, and its `results.json` must pass the same publication gate), because a Pages
  deploy replaces the whole site. `sample.yml` itself never deploys and never dispatches
  `pages.yml`: the section appears with the next deploy. While no official leaderboard has been
  deployed, that is a landing-page-only dispatch of `pages.yml` (`evaluate_runs=[]`, `deploy=true`).
* **Never the earlier section.** Only runs of the all-tools workflow are accepted (run id
  49567125672 or later, `FIRST_RUN`). From 2026-12-03 to 2026-12-15 the site showed a section in
  which only Fission was run on the sample's addresses and every other tool was rescored from sweep
  outputs that asked for every selected function of the binary (up to 300); it was taken off for
  that reason (#221), and its artifact can never be picked again, even when no newer section exists.
* **Never an older one either.** If the newest publishing run's artifact does not download or is
  not exactly those files or its `results.json` fails the publication gate, nothing is published;
  an older section is never substituted. A section older than its artifact's 90 days drops out of
  the next deploy.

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
