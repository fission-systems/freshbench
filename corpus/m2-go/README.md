# FreshBench corpus `m2-go`

**Published 2026-12-25; first full sweep published** (tag `sweep/826f9c992-51738669407`, commit
`826f9c9929b84efa1b2cd28048ac1b35e563bc0d`, 24 `evaluate.yml` runs `51738762155`–`51738935689`,
pages run `51796682489`, issue #339; 9 qualified tools × 14,708 rows, 0 missing; listed in
[`ci/leaderboard_runs.json`](../../ci/leaderboard_runs.json) and published at
[bench.fission-systems.dev/m2-go](https://bench.fission-systems.dev/m2-go/)). The owner decided
the rule on 2026-12-24 (`"status": "decided"`). Two qualification windows (`qualify-m2-go.yml` runs
51611812206 and 51625235289, 152 candidates) gave 151 verdicts
([`selection/m2-go/qualification.jsonl`](../../selection/m2-go/qualification.jsonl)); each of the
three star bands has its 10 qualifiers. One of the 151 is `infrastructure_failed_twice`.
`prepare-m2-go.yml` run 51637082632 built the corpus. M1 is untouched. A verdict fixes the rule it
was made under: a change after the first one is a new corpus id.

## The published corpus

| | |
|---|---|
| dataset | [`sjkim1127/freshbench-m2-go`](https://huggingface.co/datasets/sjkim1127/freshbench-m2-go), subtree `m2-go`, revision `956c136f1b27880e5e7372cc23c43a19476391ba` |
| manifest | [`manifest.jsonl.gz`](manifest.jsonl.gz), sha256 of the uncompressed manifest `2cfe7ab8a57a946cb940b0558743354bb3e92ac5791f523334363896d38eb5b4` |
| population | 30 projects; `gc` `Nl` and `default` on x86-64 and AArch64; 120 truth files; 14,708 targets |
| files | 10,046 manifest entries, 44.9 GB (binaries 16.1 GB, stripped 11.9 GB twice: with and without `.gopclntab`, provenance 4.7 GB) |
| licences | the project licences GitHub detected: MIT 16, Apache-2.0 10, AGPL-3.0 3, BSD-3-Clause 1; every project's built source tree is in `corresponding-source/`, its licence files and build scripts in `projects/` (M2-D24) |
| sample | [`sample.jsonl`](sample.jsonl), rule `m2-go-sample-v2`: 208 rows, 129 distinct functions, 12 binaries of 6 projects. No project is in the `small` size band, so its two cells are listed as short and not filled |
| clone audit | [`duplicates-x86_64.json`](duplicates-x86_64.json), [`duplicates-aarch64.json`](duplicates-aarch64.json), regenerated on 2026-12-31 with the Go fingerprinting of #374 from the same pinned revision: no function is `unreadable`; the deduplicated view (`renamed`, 172 clone groups on each architecture) sets every member but the first aside |
| sweep split | `openimsdk__open-im-server` and `anchore__grype` get one job per build (the two largest) |

Checked before publication (2026-12-25): `manifest verify` and `truth verify` on the preparation
run's files, 0 problems; after the upload, every manifest entry at the pinned revision has the
manifest's size and hash. The source archives, licence files and build scripts were committed before
any binary.

## Tool qualification

`qualify-language.yml` run 51728786801 ([`docs/language-qualification.md`](../../docs/language-qualification.md):
100 targets of each architecture and build, 400 in all; a tool qualifies when at least half have a
valid line mapping), from the internal `evaluate.yml` runs 51662521128 to 51662563769 of commit
`a18083626071eb5aabe489a6191e4713bde24fec`. A certificate is in [`qualification/`](qualification/)
for every tool that was measured, and `ci/tools.json` pins each by its sha256.

| tool | rows with a valid line mapping (of 400) | verdict |
|---|---:|---|
| `ghidra-rs` | 400 | qualified |
| `kuna` | 400 | qualified |
| `unlace` | 400 | qualified |
| `zword` | 400 | qualified |
| `fission` | 399 | qualified |
| `angr` | 396 | qualified |
| `ghidra` | 384 | qualified |
| `r2dec` | 381 | qualified |
| `borer` | 374 | qualified |
| `r2sleigh` | 0 | below the threshold |

`revng` is not in the sweep set (`ci/tools.json`) and was not measured. This is coverage of line
mappings, not an accuracy score, and no number above is a ranking.

`r2sleigh` recorded a tool error on all 400 rows. Reproduced on one binary with the build CI made,
its function survey listed 1,549 functions, none of them at the 150 requested addresses.

A certificate names the tool version it measured, and a sweep is refused while a qualified tool's
pinned version differs: moving a pin (`ci/pins.env`, `ci/tools.json`) needs a new qualification of
that tool.

## The rule

| | |
|---|---|
| corpus id | `m2-go` (a rebuild is `m2-go-r2`, never an edit) |
| rule | [`selection/m2-go/rule.json`](../../selection/m2-go/rule.json), decided 2026-12-24; its `decisions` name the RFC decision behind each item |
| candidates | [`selection/m2-go/candidates.json`](../../selection/m2-go/candidates.json) (header) and `candidates.jsonl.gz`: 27,207 in three star bands, ordered; a prefix of each band pinned |
| qualification | `.github/workflows/qualify-m2-go.yml`, `build/m2_qualify_go.py` (reuses `build/m2_qualify.py` unchanged: the rule and snapshot checks, the band walk of `plan` and `decide`, the licence gates), `freshbench pilot count-go` |
| build image | `BUILD_IMAGE_GO` in `ci/pins.env` (Go 1.27.4, pinned by sha256 in `build/Dockerfile.lang`), built by `image-lang.yml` run 51348768308 on 2026-12-23; its own pin, so `m2-cpp`'s `BUILD_IMAGE_LANG` does not move; toolchain record in [`toolchains.txt`](toolchains.txt) |
| dataset | one dataset repository for this corpus (M2-D19), [above](#the-published-corpus) |

## Candidate scope (owner, 2026-12-21)

The owner's second set of decisions of 2026-12-21 (`docs/rfc-m2-corpus.md` revision 4: status,
section 8.0, M2-D22 to M2-D24) applies to this rule:

* **No freshness cutoff and no star cap.** No creation-date or root-commit cutoff; 50 or more stars.
  Creation and root-commit dates are still recorded as metadata; no selection rule and no score
  reads them. The proposed cutoff 2026-01-01 (M2-D10) and the 3,000-star cap are gone.
* **Every OSI-approved licence, copyleft included.** The licence is the one GitHub detected for the
  repository, pinned in the snapshot row (gate `github-osi`, owner, 2026-12-22). It must be one of
  the rule's `candidates.licenses`; `other` (NOASSERTION) is in the snapshot but fails before the
  clone (`license_not_osi`), and a repository with no licence is not a candidate. No licence text is
  read, so a non-OSI licence on vendored code or a dependency is not detected
  (`docs/rfc-m2-corpus.md`, M2-D25).
* **Repositories up to 2 GiB** (`max_size_kb` 2,097,152). Budgets and output caps for large
  repositories (`large_repository_budgets`, M2-D23) are set from measured builds.
* **Popularity strata (M2-D22, decided).** Bands of 50-499, 500-4,999 and 5,000 or more stars,
  recorded at enumeration and pinned in the snapshot. Each band gets an equal share of the 30
  projects (10 each), filled in hash order within the band. A short band is reported and never
  filled from another band.
* **Size strata** (`strata`, `docs/rfc-stratification.md`, decided 2026-12-24): bands of project
  code bytes at 64, 128 and 256 KiB, the quartiles of the five `pilot-go` projects (section 5). That
  sample is small and leans small, so the corpus may sit mostly in the top band. No corpus-level
  reserve: size plays no part in which candidate qualifies.

**No claim of freshness.** This population includes code that predates the training data of
LLM-based decompilers and code tool developers may have tuned against. Contamination is a
hypothesis, never a measured claim: no report may call these rows fresh, unseen or uncontaminated,
and a difference between popularity bands is not evidence of contamination, because popular projects
also differ in size, style and age. #111's revisit condition (rows newer than every registered
release) is not met by this corpus.

## Before preparation

The rule names two things that had no code when it was decided:

* the stratified row cap (`row_cap_by_function_band`): implemented in `prepare-go --rule`, which
  records each (project, build)'s rows per function band. It changed the Go scorer id (approved by
  the owner, 2026-12-24); no `m2-go` row existed before it;
* the sample rule `m2-go-sample-v2`: implemented in `sample generate --rule` (`docs/sample-set.md`); no
  sample exists until the corpus is published.

`prepare-go` also writes the project code bytes of every binary (`provenance/code-bytes.json`, the
input of the size bands) and each project's built source tree (`corresponding-source/`, M2-D24).
The build scripts that go with that tree come from the corpus assembly (below).

## Candidates

`selection/enumerate_created.py` (`build_open`, the open-rule path) on the proposed rule; snapshot
2026-12-21T14:19:18Z. The search has no licence qualifier: each result's licence is checked against
the rule, so the counts below also give the candidates under any licence. Star ranges and, where
needed, creation-date ranges keep every query inside the search API's 1,000 results
(`selection/m2-go/queries.jsonl.gz` has every query and page; no slice fell short of its
`total_count`; no response had `incomplete_results`). 31,617 distinct repositories were found.

Per band (measured; "any licence" is every search result that passes every rule check except the
licence; "over 200 MB" counts candidates above the old cap):

| band (stars) | share | any licence | OSI or `other` | after `exclude.py` and M1 | of which `other` | over 200 MB | pinned prefix | pinned |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 50-499 | 10 | 25,273 | 21,638 | 21,337 | 1,347 | 366 | 1,000 | 1,000 |
| 500-4999 | 10 | 5,393 | 5,058 | 4,975 | 371 | 196 | 1,000 | 1,000 |
| >=5000 | 10 | 933 | 910 | 895 | 81 | 119 | 1,000 | 895 |
| all | 30 | 31,599 | 27,606 | 27,207 | 1,799 | 681 | | 2,895 |

The licence check dropped 3,891 repositories without a licence, and 48 CC0-1.0, 42 WTFPL, 9
CC-BY-SA-4.0, 6 BSD-3-Clause-Clear, 5 CC-BY-4.0, 1 ODbL-1.0 (not OSI-approved); the other rule
checks dropped 9 (9 with no or another primary language); `selection/exclude.py` dropped 399 by name
or owner. Candidates by licence: MIT 12,949, Apache-2.0 7,548, `other` 1,799, GPL-3.0 1,517,
BSD-3-Clause 1,034, AGPL-3.0 824, MPL-2.0 505, BSD-2-Clause 374, GPL-2.0 166, Unlicense 133,
LGPL-3.0 133, ISC 120, and 14 other licences.

**Pinning** (proposed, `popularity_strata.pin_prefix`). The first 100 x share candidates of each
band, in hash order within the band, are pinned to their default branch's head at enumeration; a
band shorter than its prefix is pinned whole. A later candidate of a band is reached only by
`enumerate_created.py extend <dir> <band> <to>`, which pins the next ones and records the extension
in the snapshot; nobody chooses which. The files' sha256 are in the rule (`snapshot`) and in the
header (`candidates.json`); `enumerate_created.py verify selection/m2-go selection/m2-go/rule.json`
checks the files and every row against the rule.

## Qualification

A candidate qualifies when, in this order (the first failure is its verdict):

1. its GitHub licence is one of the rule's OSI ids or `other` (re-checked, `license_not_osi`); its
   pin is a SHA-1 commit (`unsupported_object_format` otherwise: the shared fetch and
   clone and the corpus manifest are SHA-1 only; a final verdict, not a retry);
2. the root commits reachable from the pin are fetched with `m2-cpp`'s commit-only fetch and their
   dates recorded; no cutoff applies under the open rule (a rule that names
   `candidates.created_on_or_after` or `root_commit_on_or_after` still gets `created_before_cutoff` and
   `root_commit_before_cutoff`, as in `build/m2_qualify.py`);
3. it clones at the pin with submodules (`m2-cpp`'s confined clone);
4. the module gates: a root `go.mod` (`no_root_go_mod`) with at most one `go` line that parses
   (`go_mod_invalid`) and names a release no newer than the pinned 1.27.4 (`go_version_unsupported`; a
   pre-release sorts before its release); a `package main` clause in a regular, non-test `.go` file
   outside `vendor/`, `testdata/` and the directories the go command ignores (`no_main`);
5. a committed `vendor/` is removed (recorded as `committed_vendor_replaced`; `go mod vendor` writes it
   anew), then the project's own licence files (everything `build/m2_license.py` calls a licence file)
   are collected and recorded in `license_files`; there must be one (`no_license_text`); they ship with
   the corpus in `license-<index>`. The project's licence itself was decided before the clone, from the
   snapshot row (`license_not_osi`);
6. the only step with a network, in the pinned image: `go mod vendor` and `go mod verify` with
   `GOFLAGS=-mod=mod`, `GOPROXY=https://proxy.golang.org`, `GOTOOLCHAIN=local`, `GOWORK=off` and
   `CGO_ENABLED=0` (the Go pilot's vendoring; "no dependencies to vendor" is a module without
   dependencies, not a failure). The container has the network but otherwise `m2-cpp`'s confinement
   (no capabilities, no privilege gain, the runner's non-root user, memory and process limits); the go
   command runs no code of the candidate's here (`go generate` is never run). A failure is retried up
   to `vendor_attempts` (3) with backoff; a final failure whose output names a transfer error (the go
   command's own words: `dial tcp`, `i/o timeout`, `no such host`, a 5xx or 429, ...) is
   `vendor_fetch_failed` (infrastructure), any other is the candidate's `vendor_failed` (a module the
   proxy does not have, a checksum mismatch, a `go.mod` that needs `go mod tidy`), with the output's
   tail in `why`;
7. the dependency gates on `vendor/modules.txt`, for every module a package of the build comes from: a
   `replace` must name a module at a version or a directory inside the repository (M2-D30;
   `dependency_replaced` otherwise, a path outside the repository included), and the record keeps it
   (`replacement`);
   then `build/m2_qualify.py` `dependency_licenses` with `within="vendor"` (#289): each module
   `<path>@<version>` owns `vendor/<path>` (a licence file is the deepest module's, so a nested
   module's licence is never its parent's) and needs a licence file (`dependency_license_missing`).
   For a replaced module that directory holds the replacement's files. A repository directory without a
   licence file of its own is covered by the nearest one above it in the repository, inside the same
   submodule (`repository_files`).
   The file is not read. The record (`dependency_license_record`: each module's files, and the licence
   files under `vendor/` that are no such module's) is kept in the committed verdict, and the files
   ship in `license-<index>` too;
8. on each of x86-64 and AArch64, on the screened tree (the build jobs do not fetch again), both builds
   (`build_go` at `Nl`, `-gcflags=all=-N -l`, and `default`; `FB_GO_ARCH=amd64` with `GOAMD64=v1` or
   `FB_GO_ARCH=arm64` with `GOARM64=v8.0`) succeed in the pinned image, offline and confined like
   `m2-cpp`'s (`build_failed`, `build_timeout`, `bad_binary_record`, `no_binaries`,
   `output_too_large`); the build record and every binary are for the architecture (otherwise
   `image_mismatch`, infrastructure: the image or the runner, never the candidate); the `Nl` build has
   at least 50 distinct eligible source functions, counted by `freshbench pilot count-go` on the
   runner's no-follow snapshot and the screened tree (`too_few_functions`); the pinned `llvm-strip`
   output, as built and without `.gopclntab` (`fb_postbuild --go`), is verified (`strip_failed`).

Go's internal linker writes no relocation section, so `.rela.text` is not required and R1-R3 are
`not_measured` for Go (RFC 6.2). `pilot count-go` runs the selection `pilot prepare-go` runs on one
build (`select_binary` in `lang/go_prepare.rs`, shared by both) on the same validated build record,
so the minimum is a minimum on what preparation selects from (distinct source functions before the
150-row cap). The `default` builds have no minimum, as in `m2-cpp`.

Builds are named as `rows::build_name` names them: `gc-Nl`, `gc-default` (x86-64), `aarch64-gc-Nl`,
`aarch64-gc-default`. Every limit is in `rule.json` (`budget_s`, `container`,
`max_build_output_bytes`); every step applies `large_repository_budgets` in their place
(`build/m2_qualify.py` `effective_rule`, M2-D23). The build job's worst case under them (two builds
of 92 min, one count, two strips, pack and setup: 284 min) fits its 290-minute timeout, and the
screen's (90 min, three image pulls, checkout and upload: 130.5 min) its 135 minutes. A fetch, clone
or vendoring that uses up the screen budget is the candidate's `budget_exceeded` with the stage
(M2-D23), never a silent drop.

**The budgets are measured** (run 51102774809, 2026-12-22, GitHub-hosted runners): of the 200 pinned
candidates with the largest repositories, 45 passed the screen and 23 qualified on both architectures.
The longest build took 3,416 s (`terraform-provider-azurerm`) and the longest count 1,535 s
(`terraform-provider-google`), which the earlier 900 s would have cut as a `count_failed`. Every other
build took at most 458 s. Each budget is at least 1.5 times the measured maximum. The measurement is
partial: repository size is not build time, so a candidate outside those 200 may need more.
`build_go.py` in the image of that run also stopped any single `go` command after 1,800 s; no build
reached that. The pinned image takes the build budget as that limit (M2-D29).

**Infrastructure failures** are `m2-cpp`'s: a fetch that fails after retries, docker itself (a failed
image pull too), `vendor_fetch_failed`, `image_mismatch`, the count, a missing screened tree, a crash
or a job that did not finish. Each is retried in a later window; after `max_infrastructure_attempts`
(2) the final verdict is `infrastructure_failed_twice`. Every attempt is recorded with its run id.
`plan` and `decide` are `build/m2_qualify.py`'s (#289): they read the snapshot through
`load_candidates` (refused unless `audit_open` finds it to be the rule's), walk each popularity band
in hash order inside its pinned prefix and take the band's first 10 qualifiers; a band that runs out
is every qualifier of the band with its shortfall stated here, never filled from another band.
`decide` reads only the fixed paths of the window's candidates. The workflow takes the one
`qualify-m2` lock of every `qualify-m2-*` workflow, and `plan` refuses while any of them is in
progress.

## Measured on a sample: the licence gate decided the yield

**History: this sample ran the first licence gate, which the rule no longer has.**

This sample is of the superseded snapshot (created on or after 2026-01-01, 50-3,000 stars, the ten
permissive licences); its candidates and indexes are not the open snapshot's. On 2026-12-21 the
screen's own functions ran on every 61st candidate (indexes 0, 61, ..., 1830; 31 candidates), with
one substitution: vendoring used a local Go 1.27.4 instead of the pinned image. Nothing was built.
**None of the 31 passed the screen**:

| verdict | candidates |
|---|---:|
| `license_scan_failed` (the project's own licence files) | 10 |
| `dependency_license_failed` | 9 |
| `dependency_license_missing` | 5 |
| `no_root_go_mod` | 4 |
| `root_commit_before_cutoff` | 2 |
| `go_version_unsupported` | 1 |

Fourteen candidates reached the dependency gates, and in **every one of the fourteen**
`build/m2_license.py` refused at least one vendored licence file: ordinary MIT, BSD-2-Clause,
BSD-3-Clause and Apache-2.0 texts classed `extra_text-*` (53 of the refused files are the BSD-3-Clause
text of a `golang.org/x` module), and some texts `UNCLASSIFIED`. Five of the fourteen also vendor
a module with no licence file at all (four of them the same module); that verdict is correct and
stays. Of the ten project-level refusals, some name a root `LICENSE` alone (`LICENSE:extra_text-MIT`),
which suggests the same false positives; others are real (a CC-BY-SA or GPL text, a NOTICE with
terms). The Go pilot's classifier (`lang_pilot.go_licenses`, the scan RFC 6.2 names) would have
admitted the vendored modules of 8 of the 14.

So with that gate (CPP-7's `build/m2_license.py`, the one this sample ran) the Go yield was close to
zero (0 of 31, Wilson 95 % upper bound 11 %), against the Go pilot's 5 of 24 tried (RFC section 10;
382 qualifiers on the superseded snapshot's 1,834 candidates as a paper estimate, 170 at its Wilson
lower bound). The text gate that followed (`osi-v1`, #286, #289) still refused 16 of 24 Go candidates
in its measurement, over the yaml module's non-canonical licence text (owner decision D-L1). Both are
gone: since 2026-12-22 no licence text is read (`docs/rfc-m2-corpus.md` M2-D25), which closes D-L1.
The five `dependency_license_missing` verdicts name modules without a licence file, which still fail.
The sample was not re-run under the present gate.

## Before the first window

### The open rule

Since #289 the qualification reads the open rule: no cutoff (the dates recorded), the repository's
licence against the rule's OSI ids, a licence file for the project and for every vendored module, the
audited snapshot and the band walk, and the large-repository budgets. Still open: the size-strata
reserve (not applied by the shared driver either), and the owner decisions of the rule.

### Then

1. The owner decides the rule (each item of `open_decisions`; the PR that added this README lists
   them with options), and sets
   `"status": "decided"`.
2. The image: done on 2026-12-23 (`BUILD_IMAGE_GO`; the run smoked `build/m2_smoke_go` through every
   Go configuration on both architectures). `BUILD_IMAGE_LANG` predates `build_go`'s `FB_GO_ARCH`
   and builds amd64 only; `plan` refuses it while the rule has `aarch64`.
3. Dispatch `qualify-m2-go.yml` one window at a time and commit each window's `qualification.jsonl`
   to `selection/m2-go/` before the next. Not while a sweep runs (both sides refuse).

## Assembly, preparation and publication

`prepare-m2-go.yml`, dispatched once the qualification is finished and within 7 days of the oldest
qualifying window (the retention of the screened trees): `build/m2_assemble_go.py qualifiers` reads
the committed `qualification.jsonl` and takes each band's first share of qualifiers (refused while a
window is still needed); their artifacts are assembled into the raw layout `prepare-go` reads, with
the built source tree, the licence files, the build scripts and, in
`projects/<project>/dependencies.json`, the screen's `license`, `license_gate`, `license_files`,
`dependency_license_record`, `lang` and `commit`; then `pilot prepare-go --rule`, `manifest verify`,
`truth build`/`verify` and `duplicates` per architecture. The workflow uploads the corpus as an
artifact and publishes nothing; publication to the dataset repository and the files in this
directory were added afterwards.

## Known limits

* Preparation refused 1,668 function instances as `unsupported_cfg:unresolved panic binding`, a limit
  of the Go CFG and not of any tool; they cannot become targets (run 51637082632 had 130,241 eligible
  instances and 14,708 rows).
* The published sweep (`sweep/826f9c992-51738669407`, issue #339) evaluates all 9 qualified tools on
  the 14,708 targets without deduplication (below).
* The audit published on 2026-12-25 parsed C only, so it found every Go function `unreadable` and set
  no duplicate aside (#374). It was regenerated on 2026-12-31 (`freshbench duplicates --top 1000000`
  per architecture). The corpus files, truth and targets are unchanged; the deduplicated view built
  from then on differs from the one published before, which equalled the full table. The sample set
  was drawn with the earlier audit and is not redrawn.
* A qualification measures line-mapping coverage only; it says nothing about accuracy.
