# FreshBench corpus `m2-rust`

**Not yet qualified.** The candidate snapshot is committed and the qualification pipeline exists, but
the rule is a proposal (`"status": "proposed"`): `qualify-m2-rust.yml` refuses to plan a window until
the owner decides it, because a verdict fixes the rule it was made under. No candidate has a verdict,
no build of the corpus, manifest, truth or sample exists, and nothing is on Hugging Face. M1 is
untouched.

| | |
|---|---|
| corpus id | `m2-rust` (a rebuild is `m2-rust-r2`, never an edit) |
| rule | [`selection/m2-rust/rule.json`](../../selection/m2-rust/rule.json), proposed; its `open_decisions` name the RFC decision behind each undecided item |
| candidates | [`selection/m2-rust/candidates.json`](../../selection/m2-rust/candidates.json) (header) and `candidates.jsonl.gz`: 22,271 in three star bands, ordered; a prefix of each band pinned |
| qualification | `.github/workflows/qualify-m2-rust.yml`, `build/m2_qualify_rust.py` (reuses `build/m2_qualify.py` unchanged: the rule check, the snapshot audit, the per-band plan and decide, the screen's cutoffs and budget verdict, and the licence gate for the project and its crates), `freshbench pilot count-rust` |
| build image | `BUILD_IMAGE_RUST` in `ci/pins.env` (rustc and cargo 1.100.1 with the AArch64 std, pinned by sha256 in `build/Dockerfile.lang`), built by `image-lang.yml` run 51348768308 on 2026-12-23; its own pin, so `m2-cpp`'s `BUILD_IMAGE_LANG` does not move; toolchain record in [`toolchains.txt`](toolchains.txt) |
| dataset | one dataset repository for this corpus (M2-D19), at a revision this README will pin |

## Candidate scope (owner, 2026-12-21)

The owner's second set of decisions of 2026-12-21 (`docs/rfc-m2-corpus.md` revision 4: status,
section 8.0, M2-D22 to M2-D24) applies to this rule:

* **No freshness cutoff and no star cap.** No creation-date or root-commit cutoff; 50 or more stars.
  Creation and root-commit dates are still recorded as metadata; no selection rule and no score
  reads them. The proposed cutoff 2026-01-01 (M2-D10) and the 3,000-star cap are gone. M2-D21 is
  superseded: `license:other` is not admitted, and the root `Cargo.toml`'s declared expression is not
  read.
* **Every OSI-approved licence, copyleft included.** The licence is the one GitHub detected for the
  repository, pinned in the snapshot row (gate `github-osi`, owner, 2026-12-22). It must be one of
  the rule's `candidates.licenses`; `other` (NOASSERTION) is in the snapshot but fails before the
  clone (`license_not_osi`), and a repository with no licence is not a candidate. No licence text is
  read, so a non-OSI licence on vendored code or a dependency is not detected
  (`docs/rfc-m2-corpus.md`, M2-D25).
* **Repositories up to 2 GiB** (`max_size_kb` 2,097,152). Budgets and output caps for large
  repositories are a paper estimate (`large_repository_budgets`, M2-D23), replaced by one measured
  build before the rule is fixed.
* **Popularity strata (M2-D22, decided).** Bands of 50-499, 500-4,999 and 5,000 or more stars,
  recorded at enumeration and pinned in the snapshot. Each band gets an equal share of the 30
  projects (10 each), filled in hash order within the band. A short band is reported and never
  filled from another band.
* **Size strata** (`strata`, `docs/rfc-stratification.md` section 8, PR #281): proposed; S1-S7 are
  not decided, and the size bands are placeholders: no Rust project code bytes are measured.

**No claim of freshness.** This population includes code that predates the training data of
LLM-based decompilers and code tool developers may have tuned against. Contamination is a
hypothesis, never a measured claim: no report may call these rows fresh, unseen or uncontaminated,
and a difference between popularity bands is not evidence of contamination, because popular projects
also differ in size, style and age. #111's revisit condition (rows newer than every registered
release) is not met by this corpus.

## Candidates

`selection/enumerate_created.py` (`build_open`, the open-rule path) on the proposed rule; snapshot
2026-12-21T14:19:18Z. The search has no licence qualifier: each result's licence is checked against
the rule, so the counts below also give the candidates under any licence. Star ranges and, where
needed, creation-date ranges keep every query inside the search API's 1,000 results
(`selection/m2-rust/queries.jsonl.gz` has every query and page; no slice fell short of its
`total_count`; no response had `incomplete_results`). 25,199 distinct repositories were found.

Per band (measured; "any licence" is every search result that passes every rule check except the
licence; "over 200 MB" counts candidates above the old cap):

| band (stars) | share | any licence | OSI or `other` | after `exclude.py` and M1 | of which `other` | over 200 MB | pinned prefix | pinned |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 50-499 | 10 | 20,779 | 18,364 | 18,127 | 2,600 | 495 | 1,000 | 1,000 |
| 500-4999 | 10 | 3,826 | 3,649 | 3,578 | 312 | 221 | 1,000 | 1,000 |
| >=5000 | 10 | 591 | 577 | 566 | 59 | 119 | 1,000 | 566 |
| all | 30 | 25,196 | 22,590 | 22,271 | 2,971 | 835 | | 2,566 |

The licence check dropped 2,477 repositories without a licence, and 75 CC0-1.0, 35 WTFPL, 9
CC-BY-4.0, 9 CC-BY-SA-4.0, 2 BSD-4-Clause (not OSI-approved); the other rule checks dropped 2 (2
with no or another primary language); `selection/exclude.py` dropped 319 by name or owner.
Candidates by licence: MIT 8,622, Apache-2.0 6,532, `other` 2,971, GPL-3.0 2,013, AGPL-3.0 763,
MPL-2.0 410, BSD-3-Clause 272, GPL-2.0 157, Unlicense 128, BSD-2-Clause 90, LGPL-3.0 80, ISC 77, and
17 other licences. 1 pinned candidate is a SHA-256 repository (a 64-digit pin).

**Pinning** (proposed, `popularity_strata.pin_prefix`). The first 100 x share candidates of each
band, in hash order within the band, are pinned to their default branch's head at enumeration; a
band shorter than its prefix is pinned whole. A later candidate of a band is reached only by
`enumerate_created.py extend <dir> <band> <to>`, which pins the next ones and records the extension
in the snapshot; nobody chooses which. The files' sha256 are in the rule (`snapshot`) and in the
header (`candidates.json`); `enumerate_created.py verify selection/m2-rust
selection/m2-rust/rule.json` checks the files and every row against the rule.

## Qualification

A candidate qualifies when, in this order (the first failure is its verdict):

1. its GitHub licence is one of the rule's OSI ids or `other` (re-checked, `license_not_osi`); its
   pin is a SHA-1 commit (`unsupported_object_format` otherwise: the shared fetch and
   clone and the corpus manifest are SHA-1 only; a final verdict, not a retry);
2. the root commits reachable from the pin are fetched with `m2-cpp`'s commit-only fetch and their
   dates recorded; no cutoff applies under the open rule;
3. it clones at the pin with submodules (`m2-cpp`'s confined clone). A fetch or clone that uses up
   the screen budget is the candidate's `budget_exceeded` (M2-D23, a final verdict); one that fails
   inside it is an infrastructure failure;
4. the Cargo gates: a root `Cargo.toml` (`no_root_cargo_toml`) that parses (`cargo_toml_invalid`); a
   committed `Cargo.lock` (`no_cargo_lock`, M2-D14 (a)); a `rust-version` (or the workspace's) no newer
   than the pinned 1.100.1 (`rust_version_unsupported`); a `fn main(` in a `.rs` file outside `vendor`, `target`, test,
   bench and example directories (`no_main`);
5. the project's own licence files (everything `build/m2_license.py` calls a licence file, outside
   `vendor/`) are collected and recorded in `license_files`; there must be one (`no_license_text`).
   They ship with the corpus in `license-<index>`. The project's licence itself was decided before the
   clone, from the snapshot row (`license_not_osi`). No gate reads the root `Cargo.toml`'s declared
   licence (M2-D21 is superseded; `build/m2_qualify.py` refuses a rule with `manifest_license` under
   github-osi);
6. the only step with a network, in the pinned image: the project's `.cargo/config*` is removed (it
   could name a rustc or a wrapper; recorded as `cargo_config_replaced`), a committed `vendor/` is
   replaced, `cargo vendor --locked vendor` writes the vendored tree and its source configuration
   (`.cargo/config.toml`), and `cargo metadata --offline --locked` resolves each target. The container
   has the network but otherwise `m2-cpp`'s confinement (no capabilities, no privilege gain, the
   runner's non-root user, memory and process limits); `cargo vendor` and `cargo metadata` run no build
   script. A failure is retried up to `vendor_attempts` (3) with backoff; a final failure whose output
   names a transfer error (cargo's and curl's own words: `spurious network error`, `Timeout was
   reached`, `Couldn't resolve host`, a 5xx or 429, ...) is `vendor_fetch_failed` (infrastructure), any
   other is the candidate's `vendor_failed` (a stale lock under `--locked`, a missing crate), with the
   output's tail in `why`;
7. the dependency gates: a package `cargo metadata` resolves for either target whose manifest is
   outside the tree (a path dependency pointing out of it) is `dependency_outside_tree`; a crate
   the builds compile nothing of (cargo vendors every platform's; what only dev-dependencies reach is
   not compiled by `cargo build --bins`) is left out of the tree and named in `excluded_crates`
   (M2-D26, M2-D33): a stub of FreshBench's own replaces it, with the name, version, features
   and dependencies cargo resolves the lock file with, a `compile_error!` for source and FreshBench's
   licence, and a second, offline `cargo metadata` must resolve the same packages (`crate_stub_failed`,
   infrastructure, otherwise); then every crate directory under `vendor/` needs a licence file
   (`build/m2_qualify.py` `dependency_licenses`, `within="vendor"`; `dependency_license_missing`: a
   crate's Cargo.toml `license` field is not one; decided by the owner on 2026-12-22: a candidate with
   such a crate fails, with no path that accepts the declared expression instead). Since 2026-12-24
   (M2-D33) a registry crate without one is first given the licence files its GitHub repository holds at
   the commit recorded at publish, under `freshbench-upstream-license/`, with their origin in the record
   (`upstream`); a repository that cannot be fetched is `upstream_fetch_failed` (infrastructure). The
   file is not read. Each crate's files are recorded in `dependency_license_record`. The vendored crates' licence
   files ship in `license-<index>` too. Preparation follows this decision and keeps no list of its
   own (owner, 2026-12-22): `rust_prepare` `licence_evidence` checks that the raw layout's
   `projects/<project>/dependencies.json` carries these records of the very tree it prepares, and it
   reads no crate's declared `license` (`open_decisions.dependency_licenses`);
8. on each of x86-64 and AArch64, on the screened tree (the build jobs do not fetch again), the three
   builds (`build_rust` at `O0`, `O2`, `Os`, `FB_RUST_TARGET` per architecture) succeed in the pinned
   image, offline and confined like `m2-cpp`'s (`build_failed`, `build_timeout`, `bad_binary_record`,
   `no_binaries`, `output_too_large`); every unstripped binary has `.rela.text` (`no_rela_text`); the
   build record and every binary are for the architecture, with the image's own linker (otherwise
   `image_mismatch`, infrastructure: the image or the runner, never the candidate); the O0 build has at
   least 50 distinct eligible source functions, counted by `freshbench pilot count-rust` on the runner's
   no-follow snapshot (`build.json`, `bin/`, `mir/`) and the screened tree (`too_few_functions`); the
   pinned `llvm-strip` output is verified (`strip_failed`).

`pilot count-rust` runs the selection `pilot rust-prepare` runs (`select_binary` in
`lang/rust_prepare.rs`, shared by both), on the same validated build record, MIR references and
dependency checks, so the minimum is a minimum on what preparation selects from (distinct source
functions before the 150-row cap). The Rust smoke (`rust-smoke.yml`) checks on every fixture build that
the count equals `rust-prepare`'s `eligible_source_functions` and `rows`. The O2 and Os builds have no
minimum, as in `m2-cpp`.

Builds are named as `rows::build_name` names them: `rustc-O0`, `rustc-O2`, `rustc-Os` (x86-64),
`aarch64-rustc-O0` ... Every limit is in `rule.json` (`budget_s`, `container`,
`max_build_output_bytes`). Every step runs under the effective budgets (`build/m2_qualify.py`
`effective_rule`: `large_repository_budgets`, M2-D23, in place of `budget_s`): the build job's worst
case (three builds of 88 min plus 2 min each, one count, three strips, pack and setup: 359 min) fits
its 360-minute timeout, and the screen job's (90 min, three image pulls, checkout and uploads: 131 min)
its 135 minutes. The large build budget was 6,000 s, whose job came to 391 min, past a hosted job's 6
hours; it is 5,300 s now. Both are paper estimates (RFC 11.1 assumes 3-10 min per Rust build); nothing
has measured them on these candidates.

**Infrastructure failures** are `m2-cpp`'s: a fetch that fails after retries, docker itself (a failed
image pull too), `vendor_fetch_failed`, `image_mismatch`, `crate_stub_failed`, the count, a missing screened tree, a crash
or a job that did not finish. Each is retried in a later window; after `max_infrastructure_attempts`
(2) the final verdict is `infrastructure_failed_twice`. Every attempt is recorded with its run id.
`plan` and `decide` are `build/m2_qualify.py`'s: `decide` reads only the fixed paths of the window's
candidates, and both walk each popularity band in hash order inside its pinned prefix and take the
band's first 10 qualifiers; a band that runs out is every qualifier of the band with its shortfall
stated here, never filled from another band, and a band that reaches the end of its prefix stops the
corpus until a committed `enumerate_created.py extend` record pins more.

**Expected yield (paper estimate).** The Rust pilot qualified 2 of 88 tried (2.3 %, Wilson 95 % lower
bound 0.6 %; RFC section 10) under weaker, x86-64-only gates. At that rate a pinned prefix of 1,000
candidates holds about 23 qualifiers, about 6 at the lower bound, against a share of 10 per band; a
band that runs short is extended by a recorded `extend`. The pilot lost 35 of 88 candidates at fetch;
the gates above name those causes separately. No band's yield is measured, and larger repositories
may build less often.

## Before the first window

### The open rule

Done with #289's shared driver (2026-12-22): the screen reads the open rule (no cutoff, dates
recorded, `license_not_osi`, `budget_exceeded`), the project and its vendored crates go through the
`github-osi` gate, M2-D21's manifest check is gone, and `plan` and `decide` read the compressed snapshot
and walk the popularity bands. Still open before the first window:

* the size-strata reserve (S1-S7) is not applied by any code yet; the large-repository budgets are
  applied and are a paper estimate;
* crates without a licence file. Measured on 2026-12-22 on one lock file that is not a candidate
  (FreshBench's own `Cargo.lock`: all 257 crates.io packages, each run alone through
  `dependency_licenses` as `cargo vendor` lays it out, under the text gate that was then in place): 24
  were `dependency_license_missing` (no licence file, only Cargo.toml's `license`: `objc2-*`, `r-efi`,
  `valuable`, the `winapi-*-gnu` shims ...). The 33 (6 after #290) that failed on their texts no
  longer do, since no text is read. Since M2-D26 and M2-D33 only compiled crates count, and a registry
  crate may take its file from its repository; what the candidates lose to this gate is in M2-D33.

### Then

1. The owner decides the rule (each item of `open_decisions`; the PR that added this README lists
   them with options) and sets `"status": "decided"`. `lang/rust_prepare.rs` embeds the rule
   (`include_bytes!`) and records its sha256. The Rust scorer id hashes only the listed `src/` files
   (`scoring_files.rs` `lang_hash`), so a rule edit alone does not move it; the two edits of
   preparation's licence check on 2026-12-22 did; no Rust row exists.
2. Dispatch `qualify-m2-rust.yml` one window at a time and commit each window's
   `qualification.jsonl` to `selection/m2-rust/` before the next. Not while a sweep runs (both sides
   refuse).

## Before truth and publication

* Production Rust scoring is disabled (`lang::rust::SUPPORTED = false`); the diagnostic corpus path
  (`pilot rust-prepare`, `rust-verify`, docs/pilot-rust.md) is the only preparation today.
* Assembly of the qualifying builds (`tree-<index>-<arch>`: the runner's snapshots with `mir/`) and the
  vendored source tree into the raw layout `rust-prepare` reads, with the screen's `license_gate`,
  `license_files` and `dependency_license_record` in `projects/<project>/dependencies.json` (what
  `licence_evidence` checks against the tree), then preparation with the 150-row cap,
  truth, `m2-rust-sample-v1`, duplicate audits and the corpus files of CPP-9's list.
* Storage (M2-D19, revisit before the Rust upload): the pilot's unstripped binaries averaged about
  200 MB.
* The artifacts expire 90 days after the run that made them (`src-<index>` after 7 days).
