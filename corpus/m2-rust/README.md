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
| candidates | [`selection/m2-rust/candidates.json`](../../selection/m2-rust/candidates.json): 4,755, ordered and pinned |
| qualification | `.github/workflows/qualify-m2-rust.yml`, `build/m2_qualify_rust.py` (reuses `build/m2_qualify.py` and `build/m2_license.py` unchanged), `freshbench pilot count-rust` |
| build image | `BUILD_IMAGE_LANG` in `ci/pins.env` (the image `m2-cpp` uses: rustc and cargo 1.100.1 with the AArch64 std, pinned by sha256 in `build/Dockerfile.lang`) |
| dataset | one dataset repository for this corpus (M2-D19), at a revision this README will pin |

## Candidates

`selection/enumerate_created.py`, snapshot 2026-12-21T10:05:38Z. Eleven queries, one per permissive
licence plus `license:other` (M2-D21 (b), proposed), each `language:"Rust" stars:50..3000
created:>=2026-01-01 fork:false archived:false template:false size:<=204800 license:<id>`; the larger
ones are split by star range to fit the search API's 1,000-result window
(`selection/m2-rust/queries.json` has all 73 requests and every `total_count`).

| stage | candidates | dropped |
|---|---:|---|
| search results (union of the eleven) | 4,786 | |
| the rule re-checked on each result | 4,785 | 1 `language` (null) |
| `selection/exclude.py` | 4,755 | 30 `name` |
| M1's 20 repositories | 4,755 | 0 |
| pinned to the default branch's head | 4,755 | 0 without a default branch |

The `total_count`s (measured 2026-12-21): MIT 1,969, `other` 1,686, Apache-2.0 1,082, BSD-3-Clause 22,
ISC 10, Unlicense 6, 0BSD 5, BSD-2-Clause 4, Zlib 2, BSL-1.0 0, MIT-0 0; 4,786 in all. The RFC measured
2,767 permissive and 749 `other` at this cutoff on 2026-12-03 (section 10); the permissive count grew
by 333 in 18 days, and `other` is 937 higher. Why `other` more than doubled was not investigated.

The candidates by GitHub licence: MIT 1,950, `NOASSERTION` (`other`) 1,678, Apache-2.0 1,078,
BSD-3-Clause 22, ISC 10, Unlicense 6, 0BSD 5, BSD-2-Clause 4, Zlib 2. Two candidates
(indexes 2 and 3717) are SHA-256 repositories: their pin is 64 hex digits.

If the owner chooses M2-D21 (a), `enumerate_created.py recheck` with the rule's `other` licence
removed drops the 1,678 `NOASSERTION` rows and renumbers (allowed while no candidate has a verdict);
the order of the rest does not change.

## Qualification

A candidate qualifies when, in this order (the first failure is its verdict):

1. its GitHub licence is one of the rule's and its repository was created on or after 2026-01-01
   (re-checked); its pin is a SHA-1 commit (`unsupported_object_format` otherwise: the shared fetch and
   clone and the corpus manifest are SHA-1 only; a final verdict, not a retry);
2. every root commit reachable from the pin was committed on or after 2026-01-01T00:00:00Z
   (`root_commit_before_cutoff`), with `m2-cpp`'s commit-only fetch;
3. it clones at the pin with submodules (`m2-cpp`'s confined clone);
4. the Cargo gates: a root `Cargo.toml` (`no_root_cargo_toml`) that parses (`cargo_toml_invalid`); a
   committed `Cargo.lock` (`no_cargo_lock`, M2-D14 (a)); a `rust-version` (or the workspace's) no newer
   than the pinned 1.100.1 (`rust_version_unsupported`); for a `NOASSERTION` candidate, the root
   manifest's `license` (or `workspace.package.license`) names only the ten permissive ids, whatever its
   operators (`license_not_permissive`); a `fn main(` in a `.rs` file outside `vendor`, `target`, test,
   bench and example directories (`no_main`);
5. the project's own licence files (everything `build/m2_license.py` calls a licence file, outside
   `vendor/`) pass `m2-cpp`'s fail-closed gate (`license_scan_failed`, `no_license_text`); they ship with
   the corpus in `license-<index>`;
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
`decide` is `build/m2_qualify.py`'s: it reads only the fixed paths of the window's candidates, walks
the candidates in hash order and takes the first 30 qualifiers; if the list runs out first, the corpus
is every qualifier and the shortfall is stated here.

**Expected yield (paper estimate).** The Rust pilot qualified 2 of 88 tried (2.3 %, Wilson 95 % lower
bound 0.6 %; RFC section 10) under weaker, x86-64-only gates. On 4,755 candidates that is about 109
qualifiers, about 29 at the lower bound; without the 1,678 `NOASSERTION` rows (M2-D21 (a)) about 71 and
about 18. The pilot lost 35 of 88 candidates at fetch; the gates above name those causes separately.

## Before the first window

1. The owner decides the rule (each item of `open_decisions`; the PR that added this README lists
   them with options) and sets `"status": "decided"`. `lang/rust_prepare.rs` embeds the rule
   (`include_bytes!`), so that edit moves the Rust scorer id once; no Rust row exists.
2. Dispatch `qualify-m2-rust.yml` one window at a time and commit each window's `qualification.jsonl`
   to `selection/m2-rust/` before the next. Not while a sweep runs (both sides refuse).

## Before truth and publication

* Production Rust scoring is disabled (`lang::rust::SUPPORTED = false`); the diagnostic corpus path
  (`pilot rust-prepare`, `rust-verify`, docs/pilot-rust.md) is the only preparation today.
* Assembly of the qualifying builds (`tree-<index>-<arch>`: the runner's snapshots with `mir/`) and the
  vendored source tree into the raw layout `rust-prepare` reads, then preparation with the 150-row cap,
  truth, `m2-rust-sample-v1`, duplicate audits and the corpus files of CPP-9's list.
* Storage (M2-D19, revisit before the Rust upload): the pilot's unstripped binaries averaged about
  200 MB.
* The artifacts expire 90 days after the run that made them (`src-<index>` after 7 days).
