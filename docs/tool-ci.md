# Tool CI: a sample diff on your decompiler's pull requests

A reusable GitHub composite action, [`.github/actions/tool-ci`](../.github/actions/tool-ci/action.yml),
for a decompiler's own repository. On a pull request it runs the tool's base build and its head build
on FreshBench's pinned [sample set](sample-set.md), scores both with the normal scorer and compares
them **row by row**: every row whose GED status (perfect > scored > not scored), types-perfect flag or
GED *value* is proven worse is a regression, and the job fails when more rows regressed than allowed
(none, by default).
Rows that improved elsewhere do not offset a regression, so ten rows worse and ten rows better fail.
That is the difference from `sample check`, which compares counts only.

**It is never a ranking and never published.** The action's outputs are sample results: every rows
directory it uploads has the sample marker `SAMPLE.json` and a `provenance.json` that says
`"sample": true` beside it, and `diff/` has its own marker, so the publication gate
(`ci/leaderboard_gate.py`, `refuse_sample`) and the official `report` refuse them as they refuse any
sample run (`ci/test_leaderboard_gate.py`, `ToolCiResultsAreNeverPublishedTest`). The comment it posts
says so.

## Use it

Two calls in one job: `side: base` with the base build, then `side: head` with the head build. The
head call compares, writes the diff to the job summary, comments on the pull request and fails the job
on regressions. One tool per job (the work directory is not per tool).

**Build the two sides apart.** Each side needs its own build output: a separate `CARGO_TARGET_DIR` per
side, and the binary copied out (`bin-base/`, `bin-head/`). With one shared target directory and both
trees checked out before either build, every head source is older than the base build's outputs, cargo
(which decides freshness by modification time) finds nothing to do, and the head side runs the base
binary: no row can regress and every pull request passes. The action records each side's tool binary
(`fission-cli`, or `tool-binary` for an adapter) and what the tool reads besides it, and `sample diff`
judges from those records whether the two sides were different builds:

| relation | meaning | comparison |
|---|---|---|
| `distinct` | the binary, or a fingerprinted input (resources, plugins, config), differs | conclusive |
| `identical_source_changed` | one binary, same inputs, but the sides' `version`s differ: the change is not in what ran | **inconclusive** |
| `identical_same_version` | one binary, same inputs, same version: a build compared with itself | **inconclusive** |
| `unrecorded` | a side has no binary hash, or only one side has an input fingerprint | **inconclusive** |

An inconclusive comparison is **not a pass**: `sample diff` exits 3, the comment and `diff.html` say
INCONCLUSIVE, and the job fails (a regression, exit 1, outranks it). It used to be a warning on a green
job, which is a check that cannot fail reporting that it did not. Accept one on purpose with
`allow-identical: true` (the two `identical_*` relations; the dogfood does) or `on-inconclusive: warn`
(any); an accepted comparison is compared normally and marked "Accepted although not evidence" in the
comment, the summary and `diff.json` (`evidence`). `fingerprint` lists the files and directories the tool
reads (one per line, relative to the workspace, the same on both sides); the `resource-root` is always
included. They are hashed by relative path and content, so the same resources under another path match,
and a changed resource makes one binary a different build. Hashing a large resource tree costs time on
each side.

```yaml
permissions: {}
jobs:
  freshbench:
    runs-on: ubuntu-24.04
    timeout-minutes: 150
    # contents: read for the checkouts; pull-requests: write for the comment, nothing else
    permissions: { contents: read, pull-requests: write }
    steps:
      # ... check out and build the base of the pull request ...
      - uses: fission-systems/freshbench/.github/actions/tool-ci@<full commit sha>
        with:
          side: base
          tool: mytool
          adapter: python3 {freshbench}/adapters/mytool/run   # or a path in your repository
          tool-binary: bin-base/mytool   # recorded; the head call warns when both are one binary
          version: ${{ github.event.pull_request.base.sha }}
        env: { MYTOOL_BIN: "${{ github.workspace }}/bin-base/mytool" }
      # ... build the head ...
      - uses: fission-systems/freshbench/.github/actions/tool-ci@<the same sha>
        with:
          side: head
          tool: mytool
          adapter: python3 {freshbench}/adapters/mytool/run
          tool-binary: bin-head/mytool
          version: ${{ github.sha }}
        env: { MYTOOL_BIN: "${{ github.workspace }}/bin-head/mytool" }
```

| input | |
|---|---|
| `side` | `base` or `head`; base first, in the same job |
| `tool` | the name the rows carry (`[A-Za-z0-9._-]`); the same on both sides |
| `adapter` | the adapter command of [`adapters/README.md`](../adapters/README.md), one line split on whitespace, no shell. Relative paths are your workspace; `{freshbench}` is this FreshBench checkout, so a registered adapter is `{freshbench}/adapters/<name>/run`. The environment it reads goes in the step's `env:` |
| `tool-binary` | with `adapter`: the tool binary this side runs; its sha256 is recorded |
| `fission-cli`, `resource-root` | instead of `adapter`: the harness's built-in `fission_cli` runner, which `freshbench decompile` selects for the tool name `fission`; its sha256 is recorded |
| `version` | what the side's build is (a commit); shown in the comment and recorded |
| `jobs` (2), `binary-timeout-s` (1800), `function-timeout-s` (300) | as for `sample run`; refused when the two sides differ |
| `max-regressions` (0) | head only: the job fails when more rows than this regressed |
| `fingerprint` | files and directories the tool reads besides its binary, one per line; with `resource-root`, hashed and recorded (`inputs_sha256`) |
| `on-inconclusive` (`fail`) | head only: `warn` accepts a comparison that is not evidence (marked as such) instead of failing the job |
| `ged-tolerance` (0) | head only: a GED worsening proven by the bounds that is at most this large is *changed*, not a regression |
| `gate-metrics` (empty) | head only: metrics of `metric-delta.json` to gate one by one, comma-separated `name` or `name=N` (at most N rows may regress on it; none by default), e.g. `recovery.calls,types=2`; see [Gating a metric](#gating-a-metric) |
| `allow-identical` (false) | head only: base and head run one binary on purpose (a test of the action, as the dogfood is): a note instead of the warning |
| `comment` (true), `github-token` (`github.token`) | head only: post or update one comment on the pull request |

Outputs of the head call: `passed`, `regressed`, `improved`, `gates-failed`, `identical`, `inconclusive`, `diff-json`. The artifact
`freshbench-sample-diff-<tool>` (14 days) holds both sides' rows and provenance and `diff/`
(`diff.json` with every changed row, `diff.md`, `diff.html`, and `comment.md`, what was posted).

**Permissions.** Exactly `contents: read` (your own checkouts) and `pull-requests: write` (the comment;
the action reads the pull request's comments to update its own). No secret is read, nothing is pushed,
no workflow is dispatched. Without `pull-requests: write`, or when the comments cannot be listed, the
comment step warns and the job still reports through its summary and exit code. The action updates the
comment a bot posted earlier (`github.token` posts as `github-actions[bot]`); a personal access token
posts as a user, so with one a new comment is posted on every run.

**A fork's pull request** gets a read-only token: the action posts no comment, writes the diff to the
job summary and says why there, and the job's exit code is the check. The action refuses
`pull_request_target` and `workflow_run`, which hand a pull request's code a write token.

**Not an integrity boundary.** The check guards against honest mistakes, not against a malicious pull
request: the head build runs in the same job, as the job's user, and can overwrite the `freshbench`
binary or the base side's rows under `$RUNNER_TEMP` (setup trusts a binary whose `source-key` file
matches, and the head call only checks that `bin/freshbench` still has the sha256 the base side
recorded). What the action does keep from the tool: it runs without `GH_TOKEN`/`GITHUB_TOKEN` and
without `GITHUB_ENV`, `GITHUB_PATH`, `GITHUB_OUTPUT`, `GITHUB_STATE` and `GITHUB_STEP_SUMMARY`, so it
cannot set the environment or `PATH` of the comment step, the one step that holds the token.

**Linux only** (`ubuntu-24.04`), like the harness's adapters. The runner needs `cargo` (preinstalled on
GitHub's images), `jq`, `curl` and `python3`.

## What it does, and why that way

1. **FreshBench binary.** FreshBench has no binary releases, so the action builds `freshbench` from its
   own checkout, the commit your `uses:` pins (`cargo build --release --locked`). The cache key is the
   runner's OS and architecture plus the sha256 of every file that goes into the build (`Cargo.toml`,
   `Cargo.lock`, `crates/`) and of the toolchain (`rustc -vV`, `RUSTFLAGS`, `RUSTC_WRAPPER`, ...), so a
   cache can only hold a build of those sources by that toolchain; the binary's sha256 and that key are
   recorded in each side's `provenance.json`. A cache saved by a pull request's run is visible to that
   pull request only, so while the action runs on pull requests alone every pull request builds
   `freshbench` once (about 1.5 minutes); a run on `push` to your default branch would make its cache
   visible to all of them. A release workflow would add a publishing surface and a second thing to pin for
   no gain: the commit pin already fixes the scorer, the sample file, the manifest and the action.
2. **Corpus and truth.** `ci/fetch_sample_corpus.sh` fetches the sample's files (about 100 MB: truth
   files, binaries, sources) from the dataset revision the publication gate pins (`REVISION`), checks
   that the sample file names that revision, that `corpus/m1/manifest.jsonl.gz` hashes to the sample's
   `manifest_sha256`, and every file against the manifest's sha256, the truth files before the source
   list is read from them. Truth comes from the corpus's own
   truth files, checked the same way. The ground-truth artifact (`docs/truth-artifact.md`) is not used:
   none is published yet, and `sample run` scores without it (byte-identical rows either way).
3. **Your tool** runs through the harness's own `sample run`, with the same adapter contract as a sweep.
   Only the decompiler under test runs; no corpus binary is executed. The action never looks at the
   tool's name, except to refuse one `ci/tools.json` marks `"llm": true` (the gate's rule); an
   unregistered tool is run like a registered one.
4. **Baseline.** The base side of the same job, run by the same `freshbench` binary on the same runner:
   the head call refuses to compare without it, with another FreshBench build or with other limits, and
   `sample diff` refuses rows of two scorers, two tools or two row sets. A baseline downloaded from an
   earlier run could be stale without anything showing it; this one cannot. It costs a second run of
   the tool.
5. **The diff** is `freshbench sample diff <base rows> <head rows> --out DIR` (Rust,
   `crates/freshbench/src/sample_diff.rs`, NON_SCORING: it reads rows and computes no score). It writes
   `diff.json`, `diff.md`, `diff.html`, `metric-delta.json` and the sample marker, prints the Markdown and exits 1 when more rows
   regressed than `--max-regressions`, 3 when the comparison is inconclusive (`--base-provenance`,
   `--head-provenance`), 2 when it refuses. The totals show the perfect count next to the
   total distance on the rows scored on both sides.

A row moving although nothing changed (a timeout that fires on one side only, or a tool that is not
deterministic) is a regression too; the comment names its failure text, so it can be told apart.
Failure texts and names in the comment are always inside code spans, so adapter output cannot mention a
user, reference an issue or carry a link.

**GED values are compared by their bounds.** A GED is exact or an approximation with a lower bound, so
two values are never compared as bare numbers. The true distance of a side lies between its lower bound
and its reported value (the value itself when exact; 0 when an approximation reports no bound). Head is
*proven worse* when its lower bound is above base's reported value, *proven better* when its reported
value is below base's lower bound, and *uncertain* when the values differ but the intervals overlap.
A proven worsening is a regression whatever the row's level (2 to 80 fails; 80 to 2 is an improvement),
an uncertain row is listed for a look and counts for nothing, and a perfect score lost counts only when
head's lower bound is above zero (an approximation that merely missed the isomorphism is not a proven
loss). `ged-tolerance` (0 by default) lets a small proven worsening through as *changed*; a lost perfect
score is never tolerated. Before this definition a rise within "scored" (1 to 1000) passed the job: that
was the gap this closes, and it makes a gate that used to pass fail on exact worsenings, so a workflow
that wants the old leniency sets `ged-tolerance` high, never silently.

**`metric-delta.json`** (in the artifact, `freshbench-metric-delta/1`) is the vector behind the gate: for
each metric (the CFG and Joern GED by their bounds, the five row statuses and how rows moved between them,
types by component, constants / strings / calls / call arguments / members recovery, recompilation) the rows
that regressed, improved, are uncertain, are not measured, or stayed; the GED mean, p95 and bound width on
both sides; coverage transitions (`scored->no_output`, and why a row left "scored"); and every function whose
metrics moved, worst first, with the metrics that moved and whether its output text changed. It never nets a
gain against a loss (a function worse on one metric and better on another is counted on both and flagged
`mixed`) and has no composite score. *Output churn* is the share of functions whose output changed;
`moved_without_output_change` counts rows where a metric moved on a byte-identical output, which one scorer
cannot do, so it points at a flaky tool or a timeout on one side. The gate itself is unchanged: it still
reads GED status, types-perfect and the GED bounds, unless a metric is gated (below).

### Gating a metric

By default only the row gate can fail the job, so a tool that loses constants, calls or members while its
GED holds still passes. `gate-metrics` (`freshbench sample diff --gate-metrics`) names the metrics of
`metric-delta.json` that must not get worse either:

```yaml
          gate-metrics: recovery.calls,recovery.members,types=2
```

* `name` allows no row to regress on that metric; `name=N` allows N. The value must be a number, and a name can be given once: the action refuses a
  malformed list in its setup step, before anything is built. The names are the ones the diff's
  "Metric by metric" table prints (`ged`, `joern_ged`, `types`, `recovery.constants`, `recovery.strings`,
  `recovery.calls`, `recovery.call_args`, `recovery.members`, `recompile.exact`, `status.recompile`,
  `status.strict`). A regression is counted as the table counts it, by the same verdicts.
* **Each metric is judged alone.** It never reads another metric: ten functions that improved on
  `recovery.constants` do not offset two that regressed on `recovery.calls`, and nothing is summed into a
  score. A row regressing on a gated metric is a regression of that gate, and the row gate (`max-regressions`)
  is still applied beside it.
* **A gate that cannot judge does not pass.** A metric on which no row could be judged (a tool that records no
  text score, or a status that no side measured: `not_measured` on both sides is no comparison) fails its gate
  with that reason, and a name that is not a metric of the comparison is a refusal
  (exit 2), never a silent pass. An *unproven* or *not measured* row counts for neither side, as in the row gate.
* The comment, `diff.md` and `diff.html` show a "Metric gates" table (regressed of the rows judged, the limit, the
  result as a glyph and a word) and, for a failed gate, the functions that regressed on it (`diff.json` has
  `metric_gates`, absent when none is gated). The exit code is 1 and the job message names the metrics
  (`gates-failed`).

It is a way to hold a line you chose, not a ranking: the limits are yours and nothing is published.

`diff.html` (in the artifact, next to `diff.md`) is the same facts as one page: the gate, mean GED and its
p95 tail, rows split into regressed / unproven / improved / unchanged, the GED distribution of base against
head, and the regressed rows worst first.

## In Fission's repository

What a workflow there would be (not added by this repository). `quick-release` is Fission's fast
profile. Each side has its own target directory and its binary is copied out, so the head side can only
run the head build; the log names each binary's sha256 next to its commit.

```yaml
name: freshbench
on:
  pull_request:
    paths: ["crates/**", "utils/**", "Cargo.toml", "Cargo.lock"]
permissions: {}
concurrency:
  group: freshbench-${{ github.event.pull_request.number }}
  cancel-in-progress: true
jobs:
  sample-diff:
    runs-on: ubuntu-24.04
    timeout-minutes: 180
    permissions: { contents: read, pull-requests: write }
    steps:
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with: { path: head, persist-credentials: false }
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with: { ref: "${{ github.event.pull_request.base.sha }}", path: base, persist-credentials: false }
      # one target directory per side: never let the head side find the base's build up to date
      - name: build both sides
        env:
          BASE_SHA: ${{ github.event.pull_request.base.sha }}
          HEAD_SHA: ${{ github.sha }}
        run: |
          set -euo pipefail
          for side in base head; do
            (cd "$side" && CARGO_TARGET_DIR="$GITHUB_WORKSPACE/target-$side" cargo build --profile quick-release --locked -p fission-cli)
            mkdir -p "bin-$side"
            cp "target-$side/quick-release/fission_cli" "bin-$side/"
          done
          echo "base $BASE_SHA $(sha256sum bin-base/fission_cli)"
          echo "head $HEAD_SHA $(sha256sum bin-head/fission_cli)"
      - uses: fission-systems/freshbench/.github/actions/tool-ci@<freshbench commit sha>
        with:
          side: base
          tool: fission
          fission-cli: bin-base/fission_cli
          resource-root: base/utils
          version: ${{ github.event.pull_request.base.sha }}
      - uses: fission-systems/freshbench/.github/actions/tool-ci@<the same sha>
        with:
          side: head
          tool: fission
          fission-cli: bin-head/fission_cli
          resource-root: head/utils
          version: ${{ github.sha }}
```

Two full `quick-release` builds (dependencies included; they are not shared between the two target
directories) are the main cost; a cargo cache per side (`actions/cache` pinned by commit, keyed by the
side's `Cargo.lock`) shortens them. `git -C head ls-files -z | xargs -0 touch` before a head build in a
shared directory would also make cargo rebuild the head, but separate directories do not depend on file
times at all. `github.sha` of a `pull_request` run is the merge of the head into the base, so the diff
is the pull request's own change. Pin the action by full commit and move the pin by a reviewed pull
request: a FreshBench commit that changes the scorer changes every number, on both sides at once.

## Cost

Measured on the dogfood ([`tool-ci.yml`](../.github/workflows/tool-ci.yml), run 47134785731: Fission at
the pin on both sides, the whole sample, `jobs: 2`, `ubuntu-24.04`): **8 min 11 s** for the job.

| part | time |
|---|---:|
| build `freshbench` (cold; a cache hit skips it) | 1 min 28 s |
| fetch and check the sample's 661 corpus files (first call; the second re-checks them in about a second) | 1 min 53 s |
| one side: `sample run` (decompile 102 s, scoring 27 s) | 2 min 10 s |
| `sample diff`, summary, comment, artifact | 5 s |

Your tool's own builds come on top, and its decompile time is its own: Fission's is about 2 s per
binary of the sample's 48. A slower tool pays its per-binary start-up twice (see the
[sample's cost](sample-set.md#cost-of-one-run) and the README's per-tool start-up times).
