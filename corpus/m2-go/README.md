# FreshBench corpus `m2-go`

**Not yet qualified.** The candidate snapshot is committed and the qualification pipeline exists, but
the rule is a proposal (`"status": "proposed"`): `qualify-m2-go.yml` refuses to plan a window until
the owner decides it, because a verdict fixes the rule it was made under. It also refuses while the
pinned language image is the one whose `build_go` cannot build for arm64. No candidate has a verdict,
no build of the corpus, manifest, truth or sample exists, and nothing is on Hugging Face. M1 is
untouched.

| | |
|---|---|
| corpus id | `m2-go` (a rebuild is `m2-go-r2`, never an edit) |
| rule | [`selection/m2-go/rule.json`](../../selection/m2-go/rule.json), proposed; its `open_decisions` name the RFC decision behind each undecided item |
| candidates | [`selection/m2-go/candidates.json`](../../selection/m2-go/candidates.json): 1,834, ordered and pinned |
| qualification | `.github/workflows/qualify-m2-go.yml`, `build/m2_qualify_go.py` (reuses `build/m2_qualify.py` and `build/m2_license.py` unchanged), `freshbench pilot count-go` |
| build image | `BUILD_IMAGE_LANG` in `ci/pins.env` (Go 1.27.4, pinned by sha256 in `build/Dockerfile.lang`); it must be rebuilt first, see below |
| dataset | one dataset repository for this corpus (M2-D19), at a revision this README will pin |

## Candidates

`selection/enumerate_created.py`, snapshot 2026-12-21T10:43:18Z. Ten queries, one per permissive
licence, each `language:"Go" stars:50..3000 created:>=2026-01-01 fork:false archived:false
template:false size:<=204800 license:<id>`; the larger ones are split by star range to fit the search
API's 1,000-result window (`selection/m2-go/queries.json` has every request and its `total_count`).

| stage | candidates | dropped |
|---|---:|---|
| search results (union of the ten) | 1,845 | |
| the rule re-checked on each result | 1,844 | 1 `size` |
| `selection/exclude.py` | 1,834 | 10 `name` |
| M1's 20 repositories | 1,834 | 0 |
| pinned to the default branch's head | 1,834 | 0 without a default branch |

The `total_count`s (measured 2026-12-21): MIT 1,216, Apache-2.0 596, BSD-3-Clause 22, BSD-2-Clause 6,
0BSD 3, Unlicense 2, ISC 0, Zlib 0, BSL-1.0 0, MIT-0 0; 1,845 in all. The RFC measured 1,718 at this
cutoff on 2026-12-03 with the 50 MB size cap (section 10); this rule's cap is 200 MB (CPP-4's).

The candidates by GitHub licence: MIT 1,206, Apache-2.0 595, BSD-3-Clause 22, BSD-2-Clause 6, 0BSD 3,
Unlicense 2. Every pin is a SHA-1 commit.

## Qualification

A candidate qualifies when, in this order (the first failure is its verdict):

1. its GitHub licence is one of the rule's and its repository was created on or after 2026-01-01
   (re-checked); its pin is a SHA-1 commit (`unsupported_object_format` otherwise: the shared fetch and
   clone and the corpus manifest are SHA-1 only; a final verdict, not a retry);
2. every root commit reachable from the pin was committed on or after 2026-01-01T00:00:00Z
   (`root_commit_before_cutoff`), with `m2-cpp`'s commit-only fetch;
3. it clones at the pin with submodules (`m2-cpp`'s confined clone);
4. the module gates: a root `go.mod` (`no_root_go_mod`) with at most one `go` line that parses
   (`go_mod_invalid`) and names a release no newer than the pinned 1.27.4 (`go_version_unsupported`; a
   pre-release sorts before its release); a `package main` clause in a regular, non-test `.go` file
   outside `vendor/`, `testdata/` and the directories the go command ignores (`no_main`);
5. a committed `vendor/` is removed (recorded as `committed_vendor_replaced`; `go mod vendor` writes it
   anew), then the project's own licence files (everything `build/m2_license.py` calls a licence file)
   pass `m2-cpp`'s fail-closed gate (`license_scan_failed`, `no_license_text`); they ship with the corpus
   in `license-<index>`;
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
7. the dependency gates on `vendor/modules.txt`, for every module a package of the build comes from: no
   module is replaced (`dependency_replaced`; `prepare-go` refuses a replaced compiled dependency); each
   has a licence text in its own vendor directory (`dependency_license_missing`); and every licence
   file under `vendor/` passes the same `build/m2_license.py` gate as the project's own
   (`dependency_license_failed`). The vendored licence files ship in `license-<index>` too;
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
`max_build_output_bytes`); the build job's worst case (two builds of 27 min, one count, two strips,
pack and setup: 129 min) fits its 150-minute timeout. The 25-minute build budget is a paper estimate
(RFC 11.1 assumes 1-3 min per Go build); nothing has measured it on these candidates.

**Infrastructure failures** are `m2-cpp`'s: a fetch that fails after retries, docker itself (a failed
image pull too), `vendor_fetch_failed`, `image_mismatch`, the count, a missing screened tree, a crash
or a job that did not finish. Each is retried in a later window; after `max_infrastructure_attempts`
(2) the final verdict is `infrastructure_failed_twice`. Every attempt is recorded with its run id.
`decide` is `build/m2_qualify.py`'s: it reads only the fixed paths of the window's candidates, walks
the candidates in hash order and takes the first 30 qualifiers; if the list runs out first, the corpus
is every qualifier and the shortfall is stated here.

## Measured on a sample: the licence gate decides the yield

On 2026-12-21 the screen's own functions ran on every 61st candidate (indexes 0, 61, ..., 1830; 31
candidates), with one substitution: vendoring used a local Go 1.27.4 instead of the pinned image.
Nothing was built. **None of the 31 passed the screen**:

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

So with today's shared gate the Go yield is close to zero (0 of 31, Wilson 95 % upper bound 11 %),
against the Go pilot's 5 of 24 tried (RFC section 10; 382 qualifiers on 1,834 candidates as a paper
estimate, 170 at its Wilson lower bound). `build/m2_license.py` is shared with `m2-cpp` and is not
changed here; its audit is separate work. Dispatching the first Go window before that audit would
spend the window on verdicts that are final under the rule they were made under.

## Before the first window

1. The owner decides the rule (each item of `open_decisions`; the PR that added this README lists
   them with options), including the dependency licence gate above, and sets `"status": "decided"`.
2. Rebuild the language image (`image-lang.yml`, which now smokes `build/m2_smoke_go` through every
   Go configuration on both architectures) and pin its digest in `ci/pins.env`. The image pinned today
   predates `build_go`'s `FB_GO_ARCH` and builds amd64 only; `plan` refuses it while the rule has
   `aarch64`.
3. Dispatch `qualify-m2-go.yml` one window at a time and commit each window's `qualification.jsonl`
   to `selection/m2-go/` before the next. Not while a sweep runs (both sides refuse).

## Before truth and publication

* Assembly of the qualifying builds (`tree-<index>-<arch>`: the runner's snapshots) and the vendored
  source tree into the raw layout `prepare-go` reads, then preparation, truth, `m2-go-sample-v1`,
  duplicate audits and the corpus files of CPP-9's list.
* `prepare-go` keeps every eligible source function: the 150-row cap of the rule
  (`max_rows_per_project_build`) is not implemented there yet.
* The AArch64 builds have no prepared or scored row yet: `prepare-go` now accepts an arm64 build
  record, but the Go truth and CFG path have only been exercised on x86-64.
* Storage (M2-D19, revisit before the Go upload): the Go pilot averaged about 98 MB per (project,
  build); 30 projects in four builds is about 12 GB unstripped (paper estimate).
* The artifacts expire 90 days after the run that made them (`src-<index>` after 7 days).
