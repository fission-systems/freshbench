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
| candidates | [`selection/m2-rust/candidates.json`](../../selection/m2-rust/candidates.json) (header) and `candidates.jsonl.gz`: 22,266 in three star bands, ordered; a prefix of each band pinned |
| qualification | `.github/workflows/qualify-m2-rust.yml`, `build/m2_qualify_rust.py` (reuses `build/m2_qualify.py` and `build/m2_license.py` unchanged), `freshbench pilot count-rust` |
| build image | `BUILD_IMAGE_LANG` in `ci/pins.env` (the image `m2-cpp` uses: rustc and cargo 1.100.1 with the AArch64 std, pinned by sha256 in `build/Dockerfile.lang`) |
| dataset | one dataset repository for this corpus (M2-D19), at a revision this README will pin |

## Candidate scope (owner, 2026-12-21)

The owner's second set of decisions of 2026-12-21 (`docs/rfc-m2-corpus.md` revision 4: status,
section 8.0, M2-D22 to M2-D24) applies to this rule:

* **No freshness cutoff and no star cap.** No creation-date or root-commit cutoff; 50 or more stars.
  Creation and root-commit dates are still recorded as metadata; no selection rule and no score
  reads them. The proposed cutoff 2026-01-01 (M2-D10) and the 3,000-star cap are gone. M2-D21 is
  superseded: `license:other` is enumerated and `osi-v1` decides on the licence files, not on the
  root `Cargo.toml`'s declared expression.
* **Every OSI-approved licence, copyleft included, and `other`.** The repository's GitHub licence
  key only narrows the population (`candidates.licenses_from` in the rule names the sources); the
  licence gate `osi-v1`, built in its own change, decides on the licence files. A repository with no
  licence is not a candidate.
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
2026-12-21T12:31:56Z. The search has no licence qualifier: each result's licence is checked against
the rule, so the counts below also give the candidates under any licence. Star ranges and, where
needed, creation-date ranges keep every query inside the search API's 1,000 results
(`selection/m2-rust/queries.jsonl.gz` has every query and page; no slice fell short of its
`total_count`; no response had `incomplete_results`). 25,194 distinct repositories were found.

Per band (measured; "any licence" is every search result that passes every rule check except the
licence; "over 200 MB" counts candidates above the old cap):

| band (stars) | share | any licence | OSI or `other` | after `exclude.py` and M1 | of which `other` | over 200 MB | pinned prefix | pinned |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 50-499 | 10 | 20,776 | 18,361 | 18,124 | 2,600 | 495 | 1,000 | 1,000 |
| 500-4999 | 10 | 3,824 | 3,647 | 3,576 | 312 | 221 | 1,000 | 1,000 |
| >=5000 | 10 | 591 | 577 | 566 | 59 | 119 | 1,000 | 566 |
| all | 30 | 25,191 | 22,585 | 22,266 | 2,971 | 835 | | 2,566 |

The licence check dropped 2,477 repositories without a licence, and 75 CC0-1.0, 35 WTFPL, 9
CC-BY-4.0, 9 CC-BY-SA-4.0, 2 BSD-4-Clause (not OSI-approved); the other rule checks dropped 2 (2
with no or another primary language); `selection/exclude.py` dropped 319 by name or owner.
Candidates by licence: MIT 8,620, Apache-2.0 6,531, `other` 2,971, GPL-3.0 2,012, AGPL-3.0 762,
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

1. its GitHub licence is one of the rule's (re-checked; the code still applies the superseded
   permissive list and creation cutoff, see [Before the first window](#before-the-first-window)); its
   pin is a SHA-1 commit (`unsupported_object_format` otherwise: the shared fetch and
   clone and the corpus manifest are SHA-1 only; a final verdict, not a retry);
2. the root commits reachable from the pin are fetched with `m2-cpp`'s commit-only fetch and their
   dates recorded; no cutoff applies under the open rule (the code still has the superseded
   `root_commit_before_cutoff`);
3. it clones at the pin with submodules (`m2-cpp`'s confined clone);
4. the Cargo gates: a root `Cargo.toml` (`no_root_cargo_toml`) that parses (`cargo_toml_invalid`); a
   committed `Cargo.lock` (`no_cargo_lock`, M2-D14 (a)); a `rust-version` (or the workspace's) no newer
   than the pinned 1.100.1 (`rust_version_unsupported`); a `fn main(` in a `.rs` file outside `vendor`, `target`, test,
   bench and example directories (`no_main`);
5. the project's own licence files (everything `build/m2_license.py` calls a licence file, outside
   `vendor/`) pass the fail-closed licence gate (`osi-v1` under the open rule; `m2-cpp`'s permissive
   gate in the code today) (`license_scan_failed`, `no_license_text`); they ship with the corpus in
   `license-<index>`. The code also still holds a `NOASSERTION` candidate's root `Cargo.toml` licence
   to the ten permissive ids (M2-D21 (b), superseded);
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
7. the dependency gate, the one `rust-prepare` itself applies: every package `cargo metadata` resolves
   for either target whose manifest is under `vendor/` declares a `license` that names only the rule's
   `dependency_licenses` (`rust_prepare::permissive`'s seventeen ids; `WITH` only as `Apache-2.0 WITH
   LLVM-exception`), whatever its operators, so the gate never depends on which alternative a licensee
   picks (`dependency_license_failed`; a crate with only `license-file` fails too). A project package
   that declares a licence is held to the same list. A package outside the tree (a path dependency
   pointing out of it) is `dependency_outside_tree`. The vendored crates' licence files ship in
   `license-<index>` too;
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
`max_build_output_bytes`); the build job's worst case (three builds of 75 min, one count, three strips,
pack and setup: 316 min) fits its 330-minute timeout. The 75-minute build budget is a paper estimate
(RFC 11.1 assumes 3-10 min per Rust build); nothing has measured it on these candidates.

**Infrastructure failures** are `m2-cpp`'s: a fetch that fails after retries, docker itself (a failed
image pull too), `vendor_fetch_failed`, `image_mismatch`, the count, a missing screened tree, a crash
or a job that did not finish. Each is retried in a later window; after `max_infrastructure_attempts`
(2) the final verdict is `infrastructure_failed_twice`. Every attempt is recorded with its run id.
`decide` is `build/m2_qualify.py`'s: it reads only the fixed paths of the window's candidates. Under
the open rule it must walk each popularity band in hash order and take the band's first 10
qualifiers; a band that runs out is every qualifier of the band with its shortfall stated here, never
filled from another band (today's code walks one hash order; see below).

**Expected yield (paper estimate).** The Rust pilot qualified 2 of 88 tried (2.3 %, Wilson 95 % lower
bound 0.6 %; RFC section 10) under weaker, x86-64-only gates. At that rate a pinned prefix of 1,000
candidates holds about 23 qualifiers, about 6 at the lower bound, against a share of 10 per band; a
band that runs short is extended by a recorded `extend`. The pilot lost 35 of 88 candidates at fetch;
the gates above name those causes separately. No band's yield is measured, and larger repositories
may build less often.

## Before the first window

### The open rule

The qualification code predates the scope decision and does not read the open rule yet. Before the
first window, and after `osi-v1` lands (branch `selection/m2-license-audit`):

* the screen (`build/m2_qualify_rust.py`, and `build/m2_qualify.py` where shared) must read a rule
  without `created_on_or_after` and `root_commit_on_or_after` as having no cutoff, still recording
  `root_commit_at`, and check the repository's licence against the rule's OSI list and `other`;
* the licence gate must be `osi-v1` for the project's licence files; whether the dependency list
  (`dependency_licenses`, which `rust_prepare::permissive` mirrors) follows `osi-v1` is an open
  decision, and the root-manifest check for `other` (M2-D21 (b)) is removed;
* `plan` and `decide` must read the compressed snapshot (`enumerate_created.load_open`) and walk the
  popularity bands: each band in hash order up to its share, only within its pinned prefix, with a
  short band reported and never filled from another band;
* the size-strata reserve and the large-repository budgets apply once decided.

### Then

1. The owner decides the rule (each item of `open_decisions`; the PR that added this README lists
   them with options) and sets `"status": "decided"`. `lang/rust_prepare.rs` embeds the rule
   (`include_bytes!`), so that edit moves the Rust scorer id once; no Rust row exists.
2. Dispatch `qualify-m2-rust.yml` one window at a time and commit each window's
   `qualification.jsonl` to `selection/m2-rust/` before the next. Not while a sweep runs (both sides
   refuse).

## Before truth and publication

* Production Rust scoring is disabled (`lang::rust::SUPPORTED = false`); the diagnostic corpus path
  (`pilot rust-prepare`, `rust-verify`, docs/pilot-rust.md) is the only preparation today.
* Assembly of the qualifying builds (`tree-<index>-<arch>`: the runner's snapshots with `mir/`) and the
  vendored source tree into the raw layout `rust-prepare` reads, then preparation with the 150-row cap,
  truth, `m2-rust-sample-v1`, duplicate audits and the corpus files of CPP-9's list.
* Storage (M2-D19, revisit before the Rust upload): the pilot's unstripped binaries averaged about
  200 MB.
* The artifacts expire 90 days after the run that made them (`src-<index>` after 7 days).
