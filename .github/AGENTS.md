# AGENTS.md — `.github/`

Root `AGENTS.md` applies. Workflows build the corpus, run tools and publish pages; changes here
can invalidate published numbers.

## Required gate

`workflows/test.yml` is the test gate on pushes to `main` and pull requests. Keep all of these
steps:

- `cargo fmt -p freshbench --check`
- `cargo clippy --locked -p freshbench --all-targets -- -D warnings`
- `cargo test --locked -p freshbench`
- `cargo test --locked --release -p rust-joern`
- the Linux `elf_end_to_end` run followed by `grep -q "cc is gcc = true"`

Do not delete, skip, continue-on-error or weaken a step to get a PR green. If a step cannot run,
say so and fix the cause.

## Workflow roles

- `qualify-arch.yml`, `evaluate.yml`, `image-cross.yml` and `pages.yml` are the v2 path.
- `sample.yml` runs every registered, non-LLM decompiler on the pinned sample (by default all but those with
  `"sample": false` in `ci/tools.json`, only rev.ng; see `docs/sample-set.md`): manual dispatch on `main` only,
  ranked on the sample only, never as M1. One job per tool and track (decompile with recompilation in the pinned build image;
  boundaries in job `bound` with evaluate.yml's deadline and memory cap), each built as `evaluate.yml` builds it (same steps and cache keys, held
  equal by `ci/test_leaderboard_gate.py`) and started with the same `sample run` command; the page job needs
  every tool job. Never give one tool a path the others do not have. It uploads `sample-preview`, and with
  `publish` also `sample-site` only when the sample publication gate (`ci/sample_publish.py`) passes: the
  complete default tool set from `ci/tools.json`, every sample row covered and `results.json`'s `tool_set`
  record (required/evaluated/missing tools and exclusion reasons) matching the registry. A `tools` subset is
  preview-only; a partial evaluation never becomes `sample-site`. Every `pages.yml` deploy copies the newest
  publishable `sample-site` into `site/sample/` after the gate (`ci/fetch_sample_section.py`, which accepts
  only all-tools runs, `FIRST_RUN`, and applies the same publication gate). It has no Pages permission and
  never dispatches pages.yml. Keep it out of `ci/leaderboard_runs.json` and out of `dl/` and `site-src/`.
  A sample of a retired corpus (`corpus/retired.json`) never passes the gate, and `publish` is refused in
  the build job's first step, before any tool runs: M1 is retired since 2026-12-21, so its sample is
  preview-only and no sample section is on the site.
- `tool-ci.yml` is the dogfood of the reusable action `actions/tool-ci` (`docs/tool-ci.md`), which a decompiler's
  own repository runs on its pull requests: base and head of one tool on the pinned sample, compared row by row,
  failing on any regressed row by default. It runs on pull requests that touch the action or what it runs
  (`paths`), Fission at the pin on both sides; it is a test of the action, never a benchmark result. The action's
  artifact is a sample result (`SAMPLE.json` and `"sample": true` provenance beside every rows directory), which
  the gate refuses (`refuse_sample`); keep both marks.
- `truth.yml` builds and verifies the ground-truth artifact of the pinned corpus (`docs/truth-artifact.md`);
  manual, read-only on the dataset, and it publishes nothing.
- `re-truth.yml` rebuilds M1 linking every binary twice (plain, and with `--emit-relocs`) and writes
  the RE-track truth packs (`docs/re-truth.md`); manual, read-only on the dataset, at most 40 jobs,
  publishes nothing, confines its build containers as `qualify-arch` does. A binary whose plain
  link does not strip to M1's sha256, or whose relocation copy is not its load image, is refused,
  never substituted.
- `qualify-d1.yml` qualifies the dynamic track's corpus `d1` under `selection/d1/rule.json`
  (`ci/dynamic/README.md`): one job per (host, arch, compiler) on `ubuntu-24.04` and
  `ubuntu-24.04-arm` runs M1 programs in the dynamic sandbox (the only workflow that executes corpus
  binaries, and only there), and `decide` gives every candidate of the rule a verdict. Manual,
  read-only on the dataset, publishes and commits nothing; the image is built from the pinned inputs
  on each host and never pushed. Its results never enter a static table.
- `prepare-m2-go.yml` assembles `m2-go` from the artifacts of the windows that qualified its projects
  (`build/m2_assemble_go.py`, the committed `selection/m2-go/qualification.jsonl`), runs `pilot prepare-go`,
  `manifest verify`, `truth build`/`verify` and the duplicate audits, and uploads the corpus for review.
  Manual, `contents: read`, the `qualify-m2` lock; it publishes and commits nothing.
- `image-swift.yml` builds `build/Dockerfile.swift` natively on an x86_64 and an AArch64 runner and smokes
  each image with `build/m2_swift.py smoke` before pushing it; `qualify-m2-swift.yml` qualifies the
  proposed `m2-swift` candidates (`docs/rfc-m2-swift.md`), each build job on a runner of its own
  architecture with that architecture's image digest from `ci/pins.env`. Both are manual; neither is
  dispatched before the owner decides the rule, and `sweep.yml` refuses to start while a qualification
  runs.
- `measure-m2-budgets.yml` measures the large-repository budgets of the M2 rules (M2-D23) on GitHub-hosted
  runners: the `tries` largest candidates of each language's pinned snapshot go through that language's own
  screen, and the first `top` of them that pass through its build driver (`build/m2_measure.py`), every budget raised to a hosted job's 6 hours, timed per step. It is not a
  qualification: no window, no decide, no `qualification` artifact; it takes the `qualify-m2` lock and the
  qualify-m2-* plan guard, uploads `budget-measurement-<lang>` (JSON) and edits no rule. Manual only.
- `probe.yml` is a diagnostic. It is not a benchmark result.
- `audit.yml` checks Cargo.lock against the RustSec advisory database (cargo-deny) weekly and when the
  lockfile changes. It is not in `test.yml`, so a new advisory cannot turn unrelated pull requests red.
  An advisory in a scoring crate's closure is fixed by a reviewed update that changes the scorer id,
  never by an ignore entry added only to make the run green.
- `rotating-sample.yml` draws the rotating sample (L3) of a period (`docs/sample-set.md`): a weekly schedule
  and manual dispatch on `main`, read-only token, no secret. It builds `freshbench` and runs
  `ci/rotating_sample.sh`, which fetches the corpus's truth and source files at the pinned revision, checks every
  one against `corpus/m1/manifest.jsonl.gz`, draws the period twice (the bytes must be the same) and checks the
  draw against each sample it was kept apart from (`sample overlap`). No decompiler runs, no score is read, and
  nothing is published or committed: the draw is the `rotating-sample` artifact. It is the only scheduled workflow
  that reads corpus files, which is why it only draws; never add a tool run to it. Its job `live` ends the run
  before any build or download while the corpus is retired (`ci/corpora.py retired m1`); M1 is retired since
  2026-12-21, so it draws nothing now. The holdout (L4) has no
  workflow: its salt is secret and its file stays with its owner.
- `free-model-draft.yml` runs when an issue is labelled `agent:free`. An OpenCode Zen free model drafts
  a documentation-only fix as a draft PR (`agent:free-draft`). `ci/free_model_draft.py` refuses any
  edit outside Markdown or under `crates/`, `ci/`, `corpus/`, `adapters/` and the other data
  directories. The draft gets no CI until a reviewer marks it ready (`test.yml` runs on
  `ready_for_review`).
- Benchmark build/evaluation workflows are manual `workflow_dispatch` because they are expensive
  and need pinned inputs. Do not make them run automatically on every push or PR.

## Publication

- Pages are built from `evaluate`/`boundaries` artifacts and each run's own `provenance.json`.
  Use the run's pins, not the current `ci/pins.env`, for page metadata.
- The rankings deploy automatically on a push to `main` that changes `ci/leaderboard_runs.json`.
  That file is the publication input, one list of runs per corpus id (`{"m1": [...]}`; a bare list
  is M1's): review its diff like a publication decision, and make sure each listed run is a
  completed `evaluate` run of the corpus it is listed under. Each corpus is its own ranking at its
  `corpus.json`'s `site_path` (M1 at the root); corpora are never pooled (`ci/corpus_pages.py`).
  A deploy replaces the whole site, so every corpus the last deploy published is rebuilt from that
  deploy's own record (artifact `pages-tables` of the newest pages run whose `deploy` succeeded),
  never from what the live site serves (a CDN 404 or a stale page). A deploy whose history cannot
  be read stops instead of dropping a ranking; a dispatch's `published` input names the live
  corpora then. Every corpus's report is written with `--site-root site` (its Korean and Chinese
  pages at `ko/<site_path>`, `zh/<site_path>`), and `ci/publication_nav.py SITE TABLES` puts the
  population nav and, with more than one corpus, the corpus switcher on every page in every
  language (strings in `site-bootstrap/i18n.json`; a corpus label is never translated).
- A corpus listed in `corpus/retired.json` publishes nothing (owner decision 2026-12-21 for M1): the
  plan refuses its runs, a deploy does not carry it from the last deploy's record (its ranking goes),
  no sample section of it is fetched, `sweep-collect.yml` gates a sweep of it but never dispatches
  pages.yml, and the landing page shows a notice in its place in every language. Retiring a corpus is a reviewed change of that file, never an edit of its `corpus.json`;
  its files and Hugging Face data stay pinned for provenance.
- The `plan` job decides what runs. `build` and `deploy` run only when the gate has a run list
  and `deploy` is set. Do not add a path that deploys without the gate in `build`.
- Keep the publication policy: registered, maintained, non-LLM tools only, with the deduplicated
  view and the boundary/speed data. Do not hand-write a number.
- Do not publish a table that mixes scorers, omits rows silently, or claims a complete evaluation
  from an incomplete artifact set. Preserve the full denominator and the failure categories.
- Keep `permissions` least-privilege and do not add write access where read access suffices.

## Review

`workflows/workflow-lint.yml` runs actionlint and zizmor (high severity fails) on every PR. It is
advisory, not a required check. Run it locally before pushing a workflow change:

```bash
actionlint -shellcheck= -pyflakes=
pipx run zizmor==1.32.0 --offline --min-severity high --config .github/zizmor.yml .github/workflows .github/actions
```

`.github/zizmor.yml` has no suppressions. Fix a finding in the workflow instead of ignoring it:
pin actions to a full commit SHA with a version comment, and pass `inputs.*`, `matrix.*` and
`github.*` values to `run:` through `env:`. A linter pass does not replace review: when possible, run the workflow on one small project/build before merging. Do not raise
`max-parallel` or remove the concurrency comments without checking the organisation's CI capacity.

## Labels

- `labels.json` is the managed label catalog. Labels are additive: never delete, rename or
  recolor an existing label from automation. `ci/sync_github_labels.py` (or the
  `sync-managed-labels` workflow, `apply=false` to preview) creates the missing ones only.
- `area:*` labels are added to PRs from changed paths (`labeler.yml`, `label-areas.yml`); add an
  area the paths miss by hand. Fork and Dependabot PRs are not auto-labeled.
  `python -m unittest ci.test_labeler` checks every glob matches a tracked file.
- `priority:P0`-`P3`, `status:*`, `type:*` and `risk:*` are manual. Use `risk:semantic` for any
  change that moves `score::SCORER`, a pin or a metric definition, and `risk:fairness` for anything
  that can favour one tool.
