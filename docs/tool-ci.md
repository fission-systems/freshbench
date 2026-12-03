# Tool CI: a sample diff on your decompiler's pull requests

A reusable GitHub composite action, [`.github/actions/tool-ci`](../.github/actions/tool-ci/action.yml),
for a decompiler's own repository. On a pull request it runs the tool's base build and its head build
on FreshBench's pinned [sample set](sample-set.md), scores both with the normal scorer and compares
them **row by row**: every row whose GED status (perfect > scored > not scored) or types-perfect flag
got worse is a regression, and the job fails when more rows regressed than allowed (none, by default).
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
on regressions.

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
          version: ${{ github.event.pull_request.base.sha }}
        env: { MYTOOL_BIN: "${{ github.workspace }}/base-bin/mytool" }
      # ... build the head ...
      - uses: fission-systems/freshbench/.github/actions/tool-ci@<the same sha>
        with:
          side: head
          tool: mytool
          adapter: python3 {freshbench}/adapters/mytool/run
          version: ${{ github.sha }}
        env: { MYTOOL_BIN: "${{ github.workspace }}/head-bin/mytool" }
```

| input | |
|---|---|
| `side` | `base` or `head`; base first, in the same job |
| `tool` | the name the rows carry (`[A-Za-z0-9._-]`); the same on both sides |
| `adapter` | the adapter command of [`adapters/README.md`](../adapters/README.md), split on whitespace, no shell. Relative paths are your workspace; `{freshbench}` is this FreshBench checkout, so a registered adapter is `{freshbench}/adapters/<name>/run`. The environment it reads goes in the step's `env:` |
| `fission-cli`, `resource-root` | instead of `adapter`: the harness's built-in `fission_cli` runner, which `freshbench decompile` selects for the tool name `fission` |
| `version` | what the side's build is (a commit); shown in the comment and recorded |
| `jobs` (2), `binary-timeout-s` (1800), `function-timeout-s` (300) | as for `sample run`; refused when the two sides differ |
| `max-regressions` (0) | head only: the job fails when more rows than this regressed |
| `comment` (true), `github-token` (`github.token`) | head only: post or update one comment on the pull request |

Outputs of the head call: `passed`, `regressed`, `improved`, `diff-json`. The artifact
`freshbench-sample-diff-<tool>` (14 days) holds both sides' rows and provenance and `diff/`
(`diff.json` with every changed row, `diff.md`).

**Permissions.** Exactly `contents: read` (your own checkouts) and `pull-requests: write` (the comment;
the action reads the pull request's comments to update its own). No secret is read, nothing is pushed,
no workflow is dispatched. Without `pull-requests: write` the comment step warns and the job still
reports through its summary and exit code.

**A fork's pull request** gets a read-only token: the action posts no comment, writes the diff to the
job summary and says why there, and the job's exit code is the check. It never needs
`pull_request_target`; do not use it to run a fork's build with a write token.

**Linux only** (`ubuntu-24.04`), like the harness's adapters. The runner needs `cargo` (preinstalled on
GitHub's images), `jq`, `curl` and `python3`.

## What it does, and why that way

1. **FreshBench binary.** FreshBench has no binary releases, so the action builds `freshbench` from its
   own checkout, the commit your `uses:` pins (`cargo build --release --locked`). The cache key is the
   sha256 of every file that goes into the build (`Cargo.toml`, `Cargo.lock`, `crates/`), so a cache
   can only hold a build of those sources; the binary's sha256 and that key are recorded in each side's
   `provenance.json`. A release workflow would add a publishing surface and a second thing to pin for
   no gain: the commit pin already fixes the scorer, the sample file, the manifest and the action.
2. **Corpus and truth.** `ci/fetch_sample_corpus.sh` fetches the sample's files (about 100 MB: truth
   files, binaries, sources) from the dataset revision the publication gate pins (`REVISION`), checks
   that the sample file names that revision, that `corpus/m1/manifest.jsonl.gz` hashes to the sample's
   `manifest_sha256`, and every file against the manifest's sha256. Truth comes from the corpus's own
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
   `diff.json`, `diff.md` and the sample marker, prints the Markdown and exits 1 when more rows
   regressed than `--max-regressions`, 2 when it refuses. The totals show the perfect count next to the
   total distance on the rows scored on both sides.

A row moving although nothing changed (a timeout that fires on one side only, or a tool that is not
deterministic) is a regression too; the comment names its failure text, so it can be told apart.

## In Fission's repository

What a workflow there would be (not added by this repository; `quick-release` is Fission's fast
profile, and one target directory serves both builds, so the head build only recompiles what the
pull request changed):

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
    timeout-minutes: 150
    permissions: { contents: read, pull-requests: write }
    env:
      CARGO_TARGET_DIR: ${{ github.workspace }}/target-shared
    steps:
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with: { path: head, persist-credentials: false }
      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4.4.0
        with: { ref: "${{ github.event.pull_request.base.sha }}", path: base, persist-credentials: false }
      - name: build the base
        working-directory: base
        run: cargo build --profile quick-release --locked -p fission-cli
      - uses: fission-systems/freshbench/.github/actions/tool-ci@<freshbench commit sha>
        with:
          side: base
          tool: fission
          fission-cli: target-shared/quick-release/fission_cli
          resource-root: base/utils
          version: ${{ github.event.pull_request.base.sha }}
      - name: build the head
        working-directory: head
        run: cargo build --profile quick-release --locked -p fission-cli
      - uses: fission-systems/freshbench/.github/actions/tool-ci@<the same sha>
        with:
          side: head
          tool: fission
          fission-cli: target-shared/quick-release/fission_cli
          resource-root: head/utils
          version: ${{ github.sha }}
```

The base side runs before the head build overwrites `fission_cli`, so one target directory is safe.
`github.sha` of a `pull_request` run is the merge of the head into the base, so the diff is the pull
request's own change. Pin the action by full commit and move the pin by a reviewed pull request: a
FreshBench commit that changes the scorer changes every number, on both sides at once.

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
