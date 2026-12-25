# Language-specific tool qualification and publication (#163)

This is the admission policy for **new-language** tables, not a new metric
and not an additional ranking. The owner approved a minimum of **50% of the
fixed sample rows with valid line mappings** on 2026-12-09 (RFC D8).
`ci/language_qualification.json` pins the decision and sampling revision.
M1 is frozen; existing C ranks, metrics and run lists are not revised. C's
separate future M2 publication is governed by #141.

## Prerequisites and scope

Only immutable corpora with a reviewed `corpus/<id>/corpus.json`, manifest,
revision, truth, and dedup audits are inputs. Raw pilots, fixture measurements,
and research tracks are not public results. C++ needs #155's real qualified
corpus; Go and Rust need #158 and #162 plus production truth qualification.
`m2-go` is the first of these corpora to be published and to have qualified
tools ([`corpus/m2-go`](../corpus/m2-go/README.md)); C++ and Rust have none.

## Fixed sample and diagnostics

1. Run `qualify-language.yml` with `corpus=<id>` and `evaluate_runs=[]`.
   It downloads pinned truth and verifies its complete population. From
   **each** architecture × compiler × configuration stratum, take the first
   100 targets by SHA-256 of canonical JSON
   `[format, uncompressed-manifest-sha256, target-name-key]`, using the key
   as a tie-breaker. If there are fewer, take all. The same sample is used
   by every tool and is pinned to the manifest. No output influences it.
2. The `language-qualification/sample.json` artifact gives the independent
   target list/hash and the evaluate job groups covering it. Dispatch
   `evaluate.yml` on the same pinned checkout for those groups, with
   `corpus`, its `qualify_run`, `arch`, `projects`, `builds`,
   `track=decompile`, `internal=true`, `reuse_runs=[]`, and tools from
   the registry. Use the default pinned Fission ref. Run exactly one result
   per tool/target (no picking the best of retries). The groups process
   whole binaries/projects; the sample is the independently selected
   subset of those rows. Internal artifacts can never publish.
3. Run `qualify-language.yml` again with those completed evaluate run IDs.
   It verifies the workflow/repository/run metadata, tool version, checked
   source identities, corpus and manifest pins, the exact downloaded input
   subset, and rejects reuse or mixed scorer/budget/commit. Upstream
   maintenance evidence uses the same 365-day rule as Pages. The resulting
   `<tool>.json` is a deterministic certificate of **evidence metadata**:
   sample digest, row identities, checked mapping counts, failure/status,
   source-row/file/provenance digests, run IDs, and outcome counts. It does
   not contain the decompiler's text or GED ranks. Replaying the same
   artifact bytes, rule, and recorded run/maintenance metadata reproduces
   the certificate. An expired artifact is not permission to invent evidence.

A row counts only if the scorer validated at least one nonblank output line
against an instruction start of the requested function, and the output has
a SHA-256. This is a coverage admission rule, not an accuracy score.
All selected rows stay in the denominator. Unsupported (`abstain`), tool
failure, and no valid mapping count separately; `not_run` and infrastructure
failure are distinct and prevent qualification even if the nominal share
passes. A row without a record is not a successful attempt. The 50% comparison
uses integer arithmetic, inclusive at the boundary. A tool that has not
been measured is not assigned a score. Analysis-only and LLM tools are out
of the decompilation qualification.

## Reviewed registration (never automatic)

Review the certificate, workflow runs and maintenance evidence. For each
qualifying tool, place its **compact certificate**, not the raw result tree,
under `corpus/<id>/qualification/<tool>.json`; add its language to the
tool's existing `languages` list in `ci/tools.json` (retain C) and add
`"qualification": {"<id>": "<sha256-of-certificate-bytes>"}`. A declaration
on another immutable corpus revision cannot admit a tool here. Non-passing
certificates may be pinned for the qualification status matrix without adding
the language. The registry must not be edited before actual evidence exists.
The existing registry guard test in `policy.rs` should be updated in the
declaration PR, citing the qualification run. `ci/test_committed_qualification.py`
checks that the registry, the pins and the committed certificates agree.

## Publication

- New-language evaluate jobs fetch the manifest-listed binaries, stripped
  inputs, source and truth at the exact dataset commit, verify all file
  digests and cross-check the truth's binary/source references. The
  provenance binds the manifest subset, language and tracked adapter/harness
  context. No binary is executed. The C artifact path is unchanged.
- `sweep_plan.py` admits only tools declared and pinned for this corpus,
  with passing coverage, maintained upstream evidence and the current
  registered version; at least two decompilers are required. Only the
  decompilation track is swept for non-C initially. Boundary/analysis track
  qualification is separate; no unsupported boundary score is invented.
- `leaderboard_gate.py` replays certificates over the independently
  reconstructed sample, requires the full same target population for every
  qualified sweep tool, one language/scorer/GED budget, correct version and
  adapter/harness context, original copied artifact bytes and complete
  per-binary timing coverage. It refuses infrastructure errors, fabricated
  perfect metrics, inconsistent source graphs/applicability, missing rows or
  tools, mixed runs and C-only recompilation/text recovery. #140 and #144
  strengthen the shared C gates independently; reconcile those changes on
  integration rather than loosening either gate.
- `collect_runs.sh` emits a qualification audit only after the gate passes.
  Pages use the existing per-corpus navigation, all-row and deduplicated
  views, coverage/common rows and architecture/compiler/config/size/cost
  breakdowns; the new audit adds the fixed sample, evidence run, statuses
  of unranked tools and full-run failure breakdown in English, Korean and
  Chinese. No cross-language rank. Joern is unavailable for Go/Rust;
  C-only text/recompile is N/A, boundary scores are not measured. The
  existing maintained-upstream publication policy remains in effect.
- Publish incrementally when each upstream corpus and at least two eligible
  full runs are independently qualified. Never publish pilot numbers.

## Current evidence and limitations

Synthetic pinned-replay/regression fixtures cover C++/Go/Rust and the
independent sample, threshold, metadata, coverage and publication rejection
paths. They are not real tool qualification. Actual tool qualification,
corpus download and full E2E/publication are blocked until the upstream
corpora are frozen and production scoring is enabled. Do not modify
`ci/leaderboard_runs.json` or deploy Pages as part of this implementation.
