# Sample set: details

The README's [Sample set](../README.md#sample-set) section says what the sample is, how it is
chosen, what it is [biased towards](../README.md#sample-biases) and how to run one tool on it.
This page holds the rest, moved from the README: the measured cost of one run, the rescoring
of other tools, the `/sample/` section of the site, a run of every tool in Docker and the optional
regression gate.

**Its ranking is the sample's, never M1's.** The page ranks the tools run on the sample as the
leaderboard does; nothing of it enters the leaderboard.

**M1 is retired (owner decision, 2026-12-21).** Its sample section (`m1-sample-v1`) is no longer on
the site, and the weekly draw of its rotating sample has stopped; see [On the site](#on-the-site) and
[The weekly draw in CI](#the-weekly-draw-in-ci). The sample file, its rule and every local command on
this page still work, and M1's data stays at its pinned Hugging Face revision for provenance. A corpus
is retired by listing it in `corpus/retired.json` (`ci/corpora.py` `retired`); its `corpus.json` is
never edited.

## Rules per corpus

The rule is chosen by the language of the corpus truth (`sample::Rule::for_language`), never by a
flag. C has two corpora with a rule: the corpus rule given with `--rule` says which, and without one it
is M1's. A C corpus that has project code bytes is refused without its corpus rule. A language without a
rule has no sample set, and `sample generate` refuses a corpus whose
builds are of more than one language.

| rule | corpus | language | size bands from |
|---|---|---|---|
| `m1-sample-v1` | `M1` | C | the C source CFG (`csyntax`, `cfg`) |
| `m2-cpp-sample-v1` | `m2-cpp` | C++ | the C++ source CFG (`lang::cpp`): the function at its declaration line, checked by its qualified name, the graph the C++ scorer builds |
| `m2-go-sample-v2` | `m2-go` | Go | the Go source CFG (`lang::go`): the function at its declaration line, checked by its name, the graph the Go scorer builds |
| `m2-c-sample-v2` | `m2-c` | C | the C source CFG (`csyntax`, `cfg`), as M1's |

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

### `m2-go-sample-v2`

The first stratified rule (`docs/rfc-stratification.md` 6.6). It needs the corpus rule
(`sample generate --rule selection/m2-go/rule.json`) for the size bands, the reference build and the
configurations, and reads each binary's project code bytes from `provenance/code-bytes.json`, which
`prepare-go` writes and the manifest pins.

* A unit is an (arch, compiler, project, binary) whose binary is banded in the reference build
  (`gc-Nl`, x86-64) and has at least 60 selected functions in the reference configuration of its arch.
* There is one slot per (size band, arch, compiler), filled in the rule's order, with candidates
  ordered by sha256(`m2-go-sample-v2/unit/<arch>-<compiler>/<project>/<binary>`). A project already
  taken in the band is skipped while another is left, and no project takes more than three slots.
* The binary is used at every configuration. The quotas are v1's, and the function hash
  `m2-go-sample-v2/function/<project>/<source>/<name>` names no build, so the configurations draw the
  same functions where they exist.
* A slot without a candidate, or a configuration in which the binary has no row, is listed under
  `stratified.short_cells` in the header and never filled from another.

With 4 size bands, 2 architectures and 2 configurations the rule gives at most 16 (binary, build)
pairs of 20 rows each. Rotating samples and holdouts are not defined for it.

**Limit.** The `m2-go` sample was drawn before the clone audit (`duplicates`) could read Go, so no
renamed clone was set aside from it; it is not redrawn. The `m2-go` sample is
`corpus/m2-go/sample.jsonl`; `sample.yml` runs M1's sample only.

### `m2-c-sample-v2`

`m2-go-sample-v2` with its own name in both hashes, for `m2-c`
(`sample generate --rule selection/m2-c/rule.json`). The reference build is `gcc-O0` on x86-64, and the
project code bytes come from the `code-bytes.json` that `prepare --rule` writes per project, joined in the
corpus as `provenance/code-bytes.json`.

* The clone audit reads C, so renamed clones are set aside as in M1's sample. The rule is refused without
  the audit of every architecture of the corpus rule.
* With 4 size bands, 4 architectures, 2 compilers and 3 configurations it has 32 slots and gives at most
  96 (binary, build) pairs of 20 rows each: at most 1,920 rows, about twice M1's 910. A run costs
  accordingly more; it is not measured.
* A size band has eight slots, and a project takes at most three slots of the whole sample. A band with
  few projects therefore repeats a project or is listed short.

`m2-c`'s sample is [`corpus/m2-c/sample.jsonl`](../corpus/m2-c/sample.jsonl): 1,448 rows,
532 distinct functions, 81 binaries of 20 projects.
`sample baseline` and `sample check` name a rule by language alone, so for `m2-c` rows they would write
`m1-sample-v1`; do not use them for `m2-c` before that is changed.

## Sample tiers

One sample is too slow for the inner loop (26 minutes for a tool of Fission's speed, [above](#cost-of-one-run))
and too small to be trusted alone. Tiers say which measurement answers which question. L1 and L2 are
committed files. L3 and L4 are drawn on demand by [the commands below](#the-rotating-sample-and-the-holdout):
no draw is committed, and the holdout is its owner's, so a tier whose file you cannot see is not claimed
anywhere.

| tier | what | size (M1) | answers | exists |
|------|------|-----------|---------|--------|
| L0 | unit tests and fixtures | seconds | does it build, does it still parse | yes (`cargo test`) |
| L1 | **micro** `corpus/m1/sample-micro.jsonl` | 78 rows, 8 builds | did my last change break something visible | yes |
| L2 | the pinned sample `corpus/m1/sample.jsonl` | 910 rows, 48 builds | may this go into a pull request | yes |
| L3 | **rotating** `sample rotate --period …` | as L2, apart from it | am I fitting L2 | the command (a draw per period) |
| L4 | **holdout** `sample holdout` | as L2, kept private | release check, never tuned against | the command (the owner's draw) |
| L5 | the full corpus | the leaderboard | publication | yes (the official run) |

The micro tier is **derived from L2 by rule `micro-v1`**, never chosen by hand and never from a tool's
score: eight builds picked for balance (each architecture twice, each compiler four times, every
optimisation level, eight projects), and in each a handful of rows per size band, by sha256 of the row's
key ([`sample_tier.rs`](../crates/freshbench/src/sample_tier.rs) has the rule). Its header names the
sample file it came from by hash. It is a sample file like the other, so every `sample` command takes it:

```bash
# run one tool on it, with the same scorer and the same row format (about a twelfth of the rows; the time was not measured)
ci/fetch_sample_corpus.sh target/debug/freshbench data/m1 corpus/m1/sample-micro.jsonl
freshbench sample run data/m1 --sample corpus/m1/sample-micro.jsonl --work micro-run --tool mytool ...

# the committed file must be the derivation of the committed sample (CI checks this too)
freshbench sample subset --check corpus/m1/sample-micro.jsonl
# regenerate after a new sample rule version
freshbench sample subset --out corpus/m1/sample-micro.jsonl
```

What a micro run is and is not:

* It is **a smoke signal**: with 78 rows a difference in one band, one architecture or one compiler is
  mostly noise, and a tool can improve on the micro rows and regress on the others. Use `sample diff`
  on two micro runs to see which rows moved; do not read the ranking.
* It is **never published**: it carries the sample marker like any sample run, and `sample site`
  refuses a tier file. The tool-CI gate runs on L2; a gate that must hold is not run on L1.
* A tool must not be tuned to L1, nor to L2 alone. Overfitting to a public sample is the risk the
  rotating (L3) and holdout (L4) tiers are for: treat an L2 gain that the period's rotating sample does
  not show as unproven.

## The rotating sample and the holdout

L2 is public and fixed, so a tool can be fitted to it without anyone meaning to. Two more draws from the
same corpus ask whether it was. Neither reads a tool's output or score: both are the pinned rule
(`m1-sample-v1`: one binary per build, the size-band quotas, sha256 order) with something added to the hash,
so they are as tool-blind as L2, use the same scorer and truth, and every `sample` command takes them.
Both are sample results: marked, never published, and `sample site` and `sample subset` refuse them.

**Rotating (L3).** The period is part of both hashes, so each period is a new draw and the same period is
the same bytes. It is kept apart from the samples it names: no binary of theirs is chosen and no function
(project, source file, name) of theirs is kept in any build, so a function the pinned sample tuned on is not
in it even compiled another way. A build whose eligible binaries are all taken is left out and named in the
header; a draw with nothing left is an error, not an empty file.

```bash
freshbench sample rotate data/m1 --manifest corpus/m1/manifest.jsonl.gz --revision <dataset revision> \
  --duplicates corpus/m1/duplicates-*.json --period 2026-W51 \
  --disjoint-from corpus/m1/sample.jsonl --out rotating-2026-W51.jsonl
freshbench sample overlap corpus/m1/sample.jsonl rotating-2026-W51.jsonl   # fails if they share anything
freshbench sample run data/m1 --sample rotating-2026-W51.jsonl --work rot-run --tool mytool ...
```

Run the period's draw next to L2 and compare the two the same way: a gain on L2 that is not on the draw is
fitting. Name every earlier rotating sample you want avoided too (`--disjoint-from a b c`).

**Holdout (L4).** The same draw with a secret salt where the period is, so nobody without the salt can say
what it holds, and it is kept out of every tuning loop. The holdout file stays with its owner. What is
published is a *commitment*: a domain-separated hash of the salt and the hash of the file, which says
afterwards that the set a release was checked against was fixed beforehand and not edited to fit a result,
and says nothing of what is in it.

```bash
freshbench sample holdout data/m1 --manifest corpus/m1/manifest.jsonl.gz --revision <dataset revision> \
  --duplicates corpus/m1/duplicates-*.json --salt-file salt.txt \
  --disjoint-from corpus/m1/sample.jsonl rotating-*.jsonl \
  --out holdout.jsonl --commitment holdout-commitment.json     # holdout.jsonl stays private
freshbench sample holdout-check holdout.jsonl --commitment holdout-commitment.json [--salt-file salt.txt]
freshbench sample run data/m1 --sample holdout.jsonl --release-check --work hold-run --tool mytool ...
```

The salt is at least 32 bytes (`openssl rand -hex 32`), is read from a file and never from the command line,
and is not in the holdout file. Policy, which the commands enforce where they can:

* **A holdout run is a release check by its owner.** `sample run` refuses the file without
  `--release-check`, and marks the run directory (`SAMPLE.json` with `"holdout": true`) before it writes
  anything else.
* **No per-function view of a holdout run.** `sample diff`, `dev log add` and `dev report` read their rows
  through one reader that refuses a rows file under a marked run directory: what moved, function by function,
  is the list of what to tune. `sample baseline` and `sample check` (a distance for every function) refuse
  it too. Read the holdout's aggregate (`sample report`) and nothing finer: the report of a holdout run
  leaves out the per-tool `gaps-*` pages and files, which name the functions a tool is worst at, and a
  report keeps the run's mark whichever sample file it is made with.
* **The guard is for accidents, not for a determined copy.** A marker is a file; the protection of the
  holdout is that its list is not shared. Do not hand the file, a per-function result or the salt to the
  people who tune the tool.
* **It rotates by being redrawn, not by being reused.** A holdout whose functions have been looked at is a
  tuning set. Draw a new one (new salt, naming every sample so far) and commit to it before the next release.
* **Not in this tooling:** a holdout workflow. The corpus's own owner decides where the file and the salt are
  kept.

### The weekly draw in CI

`.github/workflows/rotating-sample.yml` draws the rotating sample of a period without anyone running the
commands above: every Monday for the ISO week (`2026-W51`), or on manual dispatch for a week or a month you
name (`2026-12`), **while M1 is not retired**. Its first job reads `corpus/retired.json`
(`ci/corpora.py retired m1`); M1 is retired since 2026-12-21, so the schedule and a dispatch now end
there and draw nothing, and the draws committed under `corpus/m1/rotating/` stay as they are. While the
corpus is not retired, it runs `ci/rotating_sample.sh`, which

1. fetches the corpus's truth files and source files (about 3.4 GB; no binary) at the pinned dataset revision
   and checks every one against `corpus/m1/manifest.jsonl.gz`, a file already on disk included;
2. draws the period **twice** and fails unless the two files are the same bytes, which is what "the same period
   is the same draw" means;
3. runs `sample overlap` against every sample it was kept apart from and fails on any shared binary or function.

A new period is kept apart from the pinned sample and from every file under `corpus/m1/rotating/`. A period
whose draw is **already committed** there is drawn again with the exclusions its own header records (each named
file must be in the checkout with the recorded sha256) and must give the committed bytes, so a later draw never
changes an earlier one. The data directory must hold no truth file the manifest does not list: the draw walks
every directory under `truth/`. **To make a draw count for later periods, commit it there** (`corpus/m1/rotating/2026-W51.jsonl`,
taken from the `rotating-sample` artifact; the file's sha256 is in the run summary): nothing is committed
automatically. The artifact is `rotating-<period>.jsonl` and `summary.md` (rows, binaries, builds left out,
sha256), kept 90 days. No tool is run and no score is read, so a draw costs a download and under a minute of
CPU. Run a tool on it as above (`sample run … --sample rotating-<period>.jsonl`) and compare it with the
pinned sample. It is a sample file: never published, refused by `sample site`.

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
  `sample-preview`; `publish` then fails rather than uploading a public section. So does a sample
  of a retired corpus (`corpus/retired.json`; the gate tells the corpus by the sample header's
  manifest sha256 and revision): M1 is retired since 2026-12-21, so a run of this workflow on the
  M1 sample is a preview only, and a dispatch with `publish` fails in its first step, before any
  tool runs.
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
  tool: the page job needs every decompile and boundary job, and `ci/sample_tools.py info` refuses a
  tool without rows or outputs, a lister without both boundary variants, and any file in `rows/`
  other than `<tool>.jsonl` and `<tool>.recompile.jsonl`. A run that names no lister (only rev.ng)
  has no boundary job; that job is skipped, not failed, and the page is still made.
* **Same rows for every tool.** As before, rows of a binary some tool has no output for are left
  out for every tool, and the page says how many (PARTIAL).
* **What it shows.** Tools ranked as on the leaderboard (`report::distance_ranks`: mean GED over the
  rows each tool scored, lower first, `≈` where a neighbour's bound range overlaps). Each row shows
  its rank, the official tool logo mark ([sources](https://github.com/fission-systems/freshbench/tree/main/assets/tools)) and untranslated tool name, the concise pinned version (digest
  hashes omitted, long commits shortened), scored/rows and the perfect rate and mean GED with their
  95% intervals over unique functions (#84). The shared run and date are in the page chips and
  provenance table once, not repeated in every row; full pinned versions, manifest, run, commit
  and scorer stay in the page's provenance table and `results.json`. Every tool is listed under
  "run on the sample"; nothing is imported from a sweep.
  A tool rescored from sweep outputs would be listed apart and unranked: its outputs answered
  other requests, so it is not like for like. `results.json` gives each tool's `rank` (`null` for
  a rescored one) and says what the ranking covers under `ranking`.
  A toggle at the top of the page and above the table switches to a second view, ranked by mean
  GED over the rows every tool scored (`RankBasis::Common`, the same overlap rule): the same
  functions for every tool, but only those every tool could score, so they lean towards easier
  functions and change when a tool is added or removed. The leaderboard's view stays the default,
  and the only one without the page's script. That view reorders the table and swaps the
  mean-GED chart for the one over the common rows. Every chart lists its tools best first on its
  own metric (higher or lower first, as its arrow says), a tool without a value last. `results.json` gives each tool's
  `rank_common` and `rank_common_overlaps`, and `ranking.common.rows` the number of those rows.
  The official report has the same toggle.
* **Charts.** Below the glance block, a three-metric view puts every ranked tool on one row at its
  mean GED, coverage and perfect rate (`report::metric_facets_block`): one shared track per metric
  with the tools' value range and the better direction marked, and no combined score. It is plain
  HTML/CSS, no script. Above the every-metric table, its other columns are charts
  too (`report::aux_panels`): the same values and denominators, each best first, n/a where a column
  does not apply to a tool. The official report shows the three values in its ranking chart and the
  other columns as the same charts, in its quality tab (`crate::dashboard`).
* **About and summary pages.** Text that defines a table or explains its method is on the
  section's `about.html`, under the heading of the table it explains, and the dashboard links to
  it there (`about::split_about`). Every caveat that changes how a number is read stays on the
  dashboard: that the numbers are not M1's, that n/a is not zero, what the sample leaves out, what
  is not comparable with the leaderboard, and how to read the cells. `summary.md` is the ranking as
  plain Markdown to copy, and `summary.html` shows it with a copy button: both ranks of every tool
  run on the sample with the numbers the tables print, what the sample is not, the rescored tools
  and the rows left out, and the run's provenance. Both pages exist in every language. The official
  report has both too.
  The leaderboard's publication policy decides which tools are shown (registered, maintained, not
  LLM-based), once over the tools of every track, and the page notes the ones it leaves out: a tool
  it leaves out is in none of the tables, boundaries, cost and R5 included. The provenance table
  gives the pinned version of every tool the run started, the boundary-only ones included.
* **Every metric.** Below that table, every other metric the rows carry, rendered by the
  leaderboard's own code (`report::aux_table`, `render_recovery`, `dim_table`), so definitions and
  denominators are the leaderboard's: perfect rates on the FreshBench and Joern CFGs, types
  perfect, locals coverage, Union, Intersection, strict, normalized GED and the failure counts;
  recovery (constants, strings, imported calls, call arguments, member accesses, arity, parameter
  types, return type); and the perfect rate by function size, architecture, compiler and
  optimization. Tools are in the leaderboard's order for these tables, with no "Δ to next" column
  and no gap pages.
  `results.json` has the same counts per tool under `metrics`, with the failure counts by kind.
* **Recompilation.** Each decompile job recompiles its tool's outputs with `freshbench recompile`
  in the pinned build image (`BUILD_IMAGE_CROSS`, `--network none`, `--cap-drop ALL`, the corpus
  mounted read-only): every output compiled exactly as printed by its build's own compiler and
  flags, compared instruction by instruction with the original (`recompile.rs`). The side file
  `rows/<tool>.recompile.jsonl` is attached to the rows by `load_table`, which refuses a stale or
  mixed one. No official sweep measures recompilation yet; the sample is the first place it runs
  in CI.
* **Function boundaries.** Job `bound` runs the boundary track of every tool a sweep runs it with
  (`ci/sample_tools.py matrix --track boundaries`, the rule of `ci/sweep_plan.py`: analysis-only
  tools such as reko, radare2 and b2r2 included, tools with `"sweep": false` or `"sample": false`
  not), with evaluate.yml's step, deadline (290 minutes, the rest recorded as timeouts and charged
  to the tool) and memory cap. Each tool lists every function of the 48 stripped binaries, as
  built and without unwind tables. The page shows the leaderboard's boundaries table, ranked by
  start F1 without unwind tables; an engine another entry already counts is left out of the table
  as on the leaderboard. The page says that a tool with `"sweep": false` is not run in this track even
  when a run names it (rev.ng runs only the decompile track).
* **Cost and R5.** Each run's own measurements (`timing.jsonl`, the boundary rows' usage) give the
  cost per track, alphabetically (cost is not ranked, on the leaderboard either). The sample asks for about 20 functions per binary, a sweep up to
  300, so cost per function is not comparable with the leaderboard's. R5 (status and cost per run,
  `r5.rs`) and the capability matrix come from the same inputs; memory-cap kills are read from
  `oom-kills.txt` above each job's results. R5 reads every decompile row of the run, not only the
  units every tool has an output for, so a run's status never depends on another tool's output.
  While a run is an `infrastructure_error`, the R5 table is replaced by the reason, and
  `results.json` has `"r5": {"refused": <reason>}` (`null` only when the run measured no track). The analysis tracks R1 to R3 (call graph, jump tables, xrefs) have
  no truth packs or scorers yet, so the matrix shows only what each tool declares.
* **Tools not on the page.** `ci/sample_tools.py info` writes `not_run`: every registered, non-LLM
  tool the run did not start in any track, with why (`sample_false`: the registry keeps it off the
  default list; `not_named`: the run named a list without it). The page names each with that
  reason, so no tool is silently absent.

The result is the `sample-preview` artifact (the page, every tool's rows, the report and each tool's
environment); with `publish` and a passing publication gate, also the page as `sample-site` (see
below). Locally: `freshbench sample site sample-run --info info.json --out DIR`.

## On the site

**Since 2026-12-21 no sample section is published.** The only sample section was M1's, and M1 is
retired (`corpus/retired.json`): the publication gate refuses a section of a retired corpus, so
`ci/fetch_sample_section.py` copies nothing and every `pages.yml` deploy, the landing-page bootstrap
included, leaves `/sample/` out. The landing page shows a notice in its place (`ci/assemble_landing.py`,
string `retired_notice` in `site-bootstrap/i18n.json`, every site language): M1 is retired, its data
stays at its pinned Hugging Face revision for provenance, and the M2 tables appear when their corpora
are frozen and qualified. The live site changes at the next `pages.yml` deploy. What follows is how a
section of a corpus that is not retired gets there.

The page is published at `/sample/` (linked from the site's navigation as "Sample set"). It is
never part of the leaderboard: no row of it is in the official table, its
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
  two translations, with or without `about.html`, `summary.html` and `summary.md` in every
  language, and its `results.json` must pass the same publication gate, the corpus check included), because a Pages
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
from `ci/pins.env`, and Rust for the source builds. The pinned JDK is the image's only one, so
Ghidra runs on it as in CI (`ci/ghidra_jdk_check.sh` refuses any other). Inside, `inside.sh` does
for each tool what the workflow does:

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

It is not a CI run, and its numbers are sample numbers, never the published sample ranking: no output is reused from
earlier runs, there is no 14 GB cgroup cap per tool (`ci/capped.sh` needs systemd; the container's
`--memory` limit applies to everything in it), and there is no job deadline unless
`FB_TOOL_DEADLINE_MIN` sets one per tool (CI's is 290 minutes). rev.ng alone can take many hours. `ci/test_sample_docker.py`
checks that the Docker run keeps following the workflow (OS, pins, build commands, `--jobs` table).

## Developer views: the diff page and the version history

Two pages for the development loop, both **sample results** (they carry the sample marker, so the
publication gate and the official `report` refuse them; nothing of them enters the leaderboard). Both
are one self-contained HTML file with no script and no request, light and dark by the viewer's setting;
direction is always in words and glyphs, never in colour alone.

* **`diff.html`**, written next to `diff.md` by `sample diff` ([tool CI](tool-ci.md)): did the gate
  pass, mean GED and its p95 tail, the rows split into regressed / unproven / improved / unchanged, the
  GED distribution of base against head, and the regressed rows worst first. A GED is compared by its
  bounds (proven worse, proven better, or unproven), never as a bare number.
  `--gate-metrics name[=N],...` additionally fails the check when a named metric of `metric-delta.json`
  (for example `recovery.calls`) regressed on more rows than its own limit; each metric is judged alone, so
  no improvement elsewhere offsets it, and a metric with no row it could judge fails ([tool CI](tool-ci.md#gating-a-metric)).
* **Rank by version**, from `sample site` results:

  ```bash
  freshbench history add history.json sample-site/results.json --label v0.11 --date 2026-12-01
  freshbench history render history.json --out history-view
  ```

  `history add` appends the ranked tools of one `results.json` (a tool the page did not rank, a
  rescored one, is not there) and refuses a file that is not a sample result and a label used twice.
  `history render` draws one rank line per tool across the snapshots (an overtaking is a crossing; a
  hollow dot is an order inside the 95% interval), mean GED by version on one axis, the latest change
  and a table of every snapshot. It computes no rank and compares no value across two scorers: ranks are
  those each snapshot published, and the mean-GED lines break where the scorer changed. FreshBench never
  reads a clock, so a date is whatever `--date` says.

* **The developer dashboard**, one static site over the files `sample diff` writes (`diff.json`,
  `metric-delta.json`) and, when there is one, a version history:

  ```bash
  freshbench sample diff base-rows.jsonl head-rows.jsonl --out diff
  freshbench dev report diff --history history.json --out dev   # --history is optional
  ```

  | page | answers |
  |------|---------|
  | `index.html` | did the gate pass; one bar per metric with the rows that got worse on the left and better on the right, on one scale; what needs a look (a determinism alarm, rows that lost their GED, unproven rows, mixed functions) |
  | `metrics.html` | by how much: both GEDs (mean, p95, bound width), where the GED comes from (below), the base-to-head matrix of every row status, types by component, recovery, recompile, coverage and output churn |
  | `functions.html` | every function that moved, worst first, with a chip per metric and a `mixed` mark where one metric regressed and another improved; a link to its inspector page when rows were given |
  | `builds.html` | where the change landed: two maps (architecture and compiler down, optimisation level across), one of the functions proven worse or better, one of the mean GED, and the table behind them |
  | `diff.html` | the gate page above |
  | `diagnostics.html` | the data-flow (D1), declared-type-layout (D2), static-equivalence (D5) and readability diagnostics, base against head (with `--diagnostics`) |
  | `commits.html` | each metric of one tool commit by commit, and what each commit made worse and better (with `--commits`) |
  | `history.html` | rank and mean GED by version (with `--history`) |

  With the two rows files `sample diff` was given, every function that moved (worst first, up to
  `--inspect`, 200 by default) also gets a page of its own, linked from the lists:

  ```bash
  freshbench dev report diff --base-rows base-rows.jsonl --head-rows head-rows.jsonl --out dev
  ```

  The **function inspector** (`fn/<id>.html`) puts the two rows side by side in scorer order: outcome,
  both GEDs (value, exact or an interval), the five row statuses, types by component, what recovery
  kept of the source's constants, strings, calls and members, recompilation and line mappings, each
  line with the verdict `metric-delta.json` gave it, and the graph sizes of the source and of each
  side's output. A row holds the hash of the decompiled text, not the text, so the page says whether
  the output changed and leaves the text to the run that produced it. Rows files that are not the ones
  the diff was made from (another row count, another tool or scorer) are refused.

  **Where the GED comes from.** `metrics.html` and each function page split a reported GED in two,
  from the graph sizes a row already carries. FreshBench's GED has unit costs, so a graph with a block or
  an edge more or fewer than the source needs at least one edit for each: that is the **size gap**
  (`|output nodes - source nodes| + |output edges - source edges|`, the engine's own lower bound). The
  rest of the GED is **beyond the size gap**: a relabelled block or a rewired edge, a graph of the right
  size and the wrong shape. The page draws base and head as two bars on one scale, counts the rows whose
  output has more, fewer or as many nodes as the source (a block split or duplicated against merged or
  dropped), and gives the mean GED by size of the source graph. It is a split of the number, not the edit
  path: the path is not in a row, and recording it would change the scorer. Where a GED is not exact the
  part beyond the gap is an upper bound; the gaps are exact. A row whose GED is below its size gap, which
  a valid GED never is, is counted as left out, not silently dropped. `metric-delta.json` carries the
  split (`breakdown`); a file written before it simply has no such card.

  **Where the change landed.** A sample has several builds of the same sources, and a change rarely moves
  them alike: a rule that helps `gcc -O2` code can hurt `clang -Os` code, which a total over all builds
  averages away. `builds.html` counts the verdicts once per build. The first map shows the functions with a
  metric proven worse (`✕`), proven better (`✓`) or unproven (`?`), each function counted once by its worst
  metric as on the Overview, so a build's numbers add up to the summary's. A build in which something
  regressed is shaded as regressed even when other functions of it improved: gains elsewhere do not offset
  a regression. The second map is the mean GED, head minus base, on the functions scored on both sides
  (`▲` higher, which is worse); it is a mean of reported values, upper bounds where a GED is not exact, and
  proves nothing, which the page says. Every number is in its cell and in the table below, and direction is a
  glyph and a word beside the colour. `metric-delta.json` carries the counts (`cells`); a file written
  before it gets a page that says so.

  **Quality by commit.** A quality that erodes by a hair per commit never fails a base-against-head gate
  and nobody sees it until the total is large. `freshbench dev log add` keeps one record per commit, from the
  rows file of that commit, in a log of one tool:

  ```bash
  freshbench dev log add quality-log.json rows.jsonl --commit "$(git rev-parse HEAD)" --label v0.9.3 --date 2026-12-18
  freshbench dev log render quality-log.json --out commits           # a page of its own
  freshbench dev report diff --commits quality-log.json --out dev    # or the dashboard's Commits page
  ```

  A record is a vector, never a score: coverage, the rate of rows that pass each status (CFG, Joern graph,
  types, recompile, strict), the GED mean and p95 on the rows scored, and the recall of each kind of
  recovered text. The page has one small chart per metric (each on its own scale: they have different
  units), the drift of each metric since the start of the comparable run, and a table of what each commit made
  worse and better than the one before, newest first. A commit that helped one metric and hurt another is both,
  never a net. **Only comparable steps are judged:** a change of scorer or of the set of rows is a dashed break
  in the line and nothing is compared across it (the drift is measured from after it), and when the *scored*
  rows differ the GED means are not judged either, because a function that stops being scored would otherwise
  look like an improvement; the point is drawn hollow. The rates are over all rows, so they stay comparable.
  FreshBench reads no clock: the order is the order of `add`, and a date is text you give. A commit is added
  once, a log holds one tool, and a refused input leaves the log as it was. The log is marked as a sample
  result and never enters a leaderboard.

  **Data flow, type layout and static equivalence, base against head.** The D1 ([docs/d1-data-flow-pilot.md](d1-data-flow-pilot.md))
  , D2 ([docs/d2-type-layout-pilot.md](d2-type-layout-pilot.md)) and D5
  ([docs/d5-semantic-equivalence-pilot.md](d5-semantic-equivalence-pilot.md)) pilots compare one explicitly supplied pair. The
  dev loop wants the same question over many functions, base against head, so `freshbench dev diagnostics`
  runs the pilots' own `compare` on the base output and on the head output of every pair a manifest lists:

  ```json
  {"format": "freshbench-diagnostics-pairs/1", "tool": "fission",
   "pairs": [
     {"id": "openbox/client_manage",
      "data_flow":   {"source": "client_manage.c", "base": "base/client_manage.c", "head": "head/client_manage.c"},
      "type_layout": {"binary": "openbox.elf", "entry": 4096,
                      "base": {"output": "base/c.c", "evidence": "base/c.json"},
                      "head": {"output": "head/c.c", "evidence": "head/c.json"}},
      "semantic":    {"binary": "openbox.elf", "function": "client_manage_hash",
                      "base": "base/hash.c", "head": "head/hash.c"},
      "readability": {"source": "client_manage.c", "function": "client_manage",
                      "base": "base/client_manage.c", "head": "head/client_manage.c"}}]}
  ```

  ```bash
  freshbench dev diagnostics pairs.json --out diag                # diagnostics-delta.json and diagnostics.html
  freshbench dev report diff --diagnostics diag/diagnostics-delta.json --out dev   # or the dashboard's page
  ```

  Paths are relative to the manifest; a null output means the tool produced none. Nothing is re-implemented:
  the facts, their eligibility and their `unknown` / `not_applicable` states are the pilots', and the pilots'
  definition (with the hash of its source) is recorded in the delta. Per pair it says whether the head found
  more or fewer of the facts the source (or the DWARF) has: recall by facts found, precision as an exact integer
  fraction (no float), and for D2 whether the total size still agrees, each metric on its own. **Unknown is
  never a pass:** a pair measured on the base and unknown on the head (the output no longer parses, the
  evidence is gone) is a regression of evidence, and unknown to measured is an improvement. A pair outside the
  pilot's closed fragment is counted apart and is in no verdict, a metric with nothing observed to take a
  precision of is not claimed either way, and a binary the pilot cannot read is an error of the pair, not a
  result of the tool. This adds no score to a pilot, no ranking and no row format, and it is never combined
  with a CFG, type or recovery metric. The delta is marked as a sample result. `--diagnostics` refuses a delta
  whose manifest named another tool.

  **Static equivalence (D5).** A `semantic` entry names an unstripped ELF, a function of it and the output of
  the base and of the head; the verifier compiles each output exactly as printed and compares it with the
  original machine code (`--gcc` is the manifest's `gcc`, default `/usr/bin/gcc`; nothing is executed). Its
  answer is `equivalent`, `different` (a counterexample, with the inputs and both return values, replayed by a
  second interpreter) or `unknown`; a function outside its closed fragment is `not_applicable` and in no
  verdict. One metric, `equivalence`, per pair: a function that gains a counterexample **regressed** whatever
  it was before; one that loses a proof without gaining a counterexample is **unproven** (a lost proof is not
  a fault found); a counterexample that goes away with no proof in its place claims nothing; a proof or a
  counterexample that was not there before is an improvement or a regression the other way. The track also
  keeps what the verifier decided on each side as counts: equivalent, different and unknown, the
  **counterexample rate** (different of all eligible pairs) and the share decided at all. Unknown stays in
  every denominator and is never counted as either answer, so a tool does not look better by producing code
  the verifier cannot read. These are diagnostics: not a score, not a ranking, and never summed with a
  structural metric (a decompilation can be structurally far from the source and right, or close and wrong).

  **Readability of the printed C.** A `readability` entry names a source file, the function in it and the base
  and head output of that function. The source function and both outputs go through the same parser
  (tree-sitter-c) and the same counting, and eight counts are compared per pair: goto density (gotos per
  statement), nesting depth (an else-if is not a level), cyclomatic complexity of the output minus the
  source's, syntax-tree size and token count against the source's, single-use temporaries (locals written once
  and read once, per local), casts per statement and casts of casts per statement. Densities and ratios are
  integer fractions compared by cross-multiplication, never floats; a fraction with nothing to divide by is
  undefined and counted apart. **These are not quality scores and nothing in them is good or bad:** a `goto`,
  a deeper nesting or a longer function is not a wrong decompilation, and a tidy one is not a right one. The
  page says only which way the head went against the base (▼ less, = same, ▲ more) with a neutral colour, the
  pairs that went each way are counted apart and never netted (a function that got less nested does not make
  up for one that got more), and the track has no verdict, no gate and no ranking, and is never combined with
  a structural or a semantic metric. A pair is in the counts only when the source function and both outputs
  were found: a tool is not made to look tidier by printing nothing, and the pairs left out are counted. There
  is no type information, so casts are counted and not called redundant. The counting's definition carries the
  hash of its source.

  **RE tracks, base against head.** What a tool does under the decompiler (`docs/rfc-re-tool-tracks.md`) is
  shown for one run on the leaderboard; a developer asks whether a change made it crash on a binary it used to
  read, lose function starts, or get much slower. `freshbench dev tracks` compares two `sample run` work
  directories (`bound/`, `root/results/`, `rows/`: the files the tracks page reads) tool by tool, run by run:

  ```bash
  freshbench dev tracks base-work head-work --tool fission --out tracks   # re-tracks-delta.json and tracks.html
  freshbench dev report diff --tracks tracks/re-tracks-delta.json --out dev
  ```

  A run's status is R5's own (`r5::entries`: `ok`, `crash`, `timeout`, `oom`, `no_output`, `malformed`,
  `infrastructure_error`, `not_measured`): a run that passed and now fails regressed, the reverse improved, and
  failing both times is unchanged (what it failed with is shown). **A run that was not the tool's** (a deadline
  that cut the job, output nobody could read, a run with no timing line) **on either side is no claim**, never a
  regression. For the function-list runs the boundary row's own counts are compared per binary: starts found
  right as integers, the share of listed starts that are right as an exact fraction (no float), and starts with
  the right end, each on its own; a binary whose stripped hash or truth differs between the sides is no verdict.
  **Cost is shown and never judged:** wall time and peak memory are compared only between two successful runs
  under the same number of jobs, and a move of 1.5 times and at least 2 s (128 MB) is marked *unproven* in either
  direction, with the direction in words; it is never a regression or an improvement. Nothing is averaged over
  binaries and nothing is combined. The tracks the registry lists for the tool (R1-R3, ...) are named and
  **not compared**: their scores need the truth packs (`re-truth`), which a sample run does not hold, and the
  page never fills in a number for them. Runs only one side has are counted apart. The delta is marked as a
  sample result, adds no scorer and changes no row format, and `--tracks` refuses a delta of another tool.

  The dashboard computes nothing: counts and verdicts are read from the two files, and files of
  another tool or scorer, or a directory without the sample marker, are refused and nothing is
  written. There is no composite score anywhere on it. The pages are self-contained (no script, no
  request), follow the viewer's light or dark setting, and stack into one column on a phone; the
  output is the same bytes for the same input.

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
