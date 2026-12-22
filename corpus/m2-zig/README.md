# FreshBench corpus `m2-zig`

**Not yet qualified. The rule is proposed, not decided.** No candidate has a qualification verdict,
no image with Zig is built or pinned, no manifest, truth or sample exists, and nothing is on Hugging
Face. FreshBench has no Zig scorer yet (see [Before truth](#before-truth-scorer-prerequisites)).
`qualify-m2-zig.yml` refuses to start until the rule says `"status": "decided"` and `ci/pins.env` pins
`BUILD_IMAGE_ZIG` by digest. M1 and `m2-cpp` are untouched.

| | |
|---|---|
| corpus id | `m2-zig` (a rebuild is `m2-zig-r2`, never an edit) |
| rule | [`selection/m2-zig/rule.json`](../../selection/m2-zig/rule.json), `"status": "proposed"`; its `open_decisions` are the owner's |
| candidates | [`selection/m2-zig/candidates.json`](../../selection/m2-zig/candidates.json) (header) and `candidates.jsonl.gz`: 600 in three star bands, ordered, every one pinned (each band is shorter than its pinned prefix), no verdict |
| qualification | `.github/workflows/qualify-m2-zig.yml`, `build/m2_zig_qualify.py` (calls `build/m2_qualify.py`, the shared driver of #289, and `build/m2_license_osi.py`), `build/m2_zig_measure.py` |
| toolchain | Zig 0.17.1, the newest stable release on 2026-12-21: `zig-x86_64-linux-0.17.1.tar.xz`, 57,411,036 bytes, sha256 `3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a` (`ziglang.org/download/index.json`; its minisign signature verified against ziglang.org's key on 2026-12-21), in `build/Dockerfile.lang` at `/opt/zig` |
| build image | not built. `image-lang.yml` builds `build/Dockerfile.lang` and, before the push, the Zig smoke (`build/m2_zig_smoke/`); the digest is then committed as `BUILD_IMAGE_ZIG` (its own pin, so `BUILD_IMAGE_LANG` of the other corpora does not move) |
| dataset | not chosen (one dataset repository per corpus, as M2-D19 decided for `m2-cpp`) |

## Candidate scope (owner, 2026-12-21)

The owner's second set of decisions of 2026-12-21 (`docs/rfc-m2-corpus.md` revision 4: status,
section 8.0, M2-D22 to M2-D24) applies to this rule:

* **No freshness cutoff and no star cap.** No creation-date or root-commit cutoff; stars 50 or more
  (the proposed floor of 10 of ZIG-1 is superseded by the decided 50). Creation and root-commit
  dates are still recorded as metadata; no selection rule and no score reads them.
* **Every OSI-approved licence, copyleft included, and `other`.** The repository's GitHub licence
  key only narrows the population (`candidates.licenses_from` in the rule names the sources); the
  licence gate `osi-v1` (#286, `build/m2_license_osi.py`) decides on the licence files.
* **Repositories up to 2 GiB** (`max_size_kb` 2,097,152). Budgets for large repositories are a paper
  estimate (`large_repository_budgets`, M2-D23).
* **Popularity strata (M2-D22, decided).** Bands of 50-499, 500-4,999 and 5,000 or more stars,
  pinned at enumeration. Each band gets an equal share of the 20 projects (7, 7 and 6: how the
  remainder is placed is proposed, `open_decisions`), filled in hash order within the band. A short
  band is reported and never filled from another band.
* **Size strata** (`strata`, `docs/rfc-stratification.md` section 8, PR #281): proposed; S1-S7 are
  not decided and the size bands are placeholders, since no Zig project code bytes are measured.

**No claim of freshness.** This population includes code that predates the training data of
LLM-based decompilers and code tool developers may have tuned against. Contamination is a
hypothesis, never a measured claim: no report may call these rows fresh, unseen or uncontaminated,
and a difference between popularity bands is not evidence of contamination. #111's revisit condition
(rows newer than every registered release) is not met by this corpus.

## Candidates

`selection/enumerate_created.py` (`build_open`, the open-rule path) on the proposed rule; snapshot
2026-12-21T14:19:18Z. The search has no licence qualifier: each result's licence is checked against
the rule, so the counts below also give the candidates under any licence. Star ranges and, where
needed, creation-date ranges keep every query inside the search API's 1,000 results
(`selection/m2-zig/queries.jsonl.gz` has every query and page; no slice fell short of its
`total_count`; no response had `incomplete_results`). 705 distinct repositories were found.

Per band (measured; "any licence" is every search result that passes every rule check except the
licence; "over 200 MB" counts candidates above the old cap):

| band (stars) | share | any licence | OSI or `other` | after `exclude.py` and M1 | of which `other` | over 200 MB | pinned prefix | pinned |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 50-499 | 7 | 603 | 521 | 506 | 42 | 11 | 700 | 506 |
| 500-4999 | 7 | 92 | 86 | 85 | 7 | 5 | 700 | 85 |
| >=5000 | 6 | 10 | 9 | 9 | 0 | 2 | 600 | 9 |
| all | 20 | 705 | 616 | 600 | 49 | 18 | | 600 |

The licence check dropped 86 repositories without a licence, and 2 WTFPL, 1 CC0-1.0 (not
OSI-approved); `selection/exclude.py` dropped 16 by name or owner. Candidates by licence: MIT 408,
`other` 49, Apache-2.0 46, GPL-3.0 38, 0BSD 11, Unlicense 10, AGPL-3.0 7, MPL-2.0 7, BSD-3-Clause 7,
GPL-2.0 4, EUPL-1.2 3, UPL-1.0 2, and 7 other licences. The band of 5,000 or more stars holds 9
candidates for a share of 6, so it is likely to be short; it is reported, never filled from another
band. Every Zig band is shorter than its pinned prefix, so every candidate is pinned.

**Pinning** (proposed, `popularity_strata.pin_prefix`). The first 100 x share candidates of each
band, in hash order within the band, are pinned to their default branch's head at enumeration; a
band shorter than its prefix is pinned whole. A later candidate of a band is reached only by
`enumerate_created.py extend <dir> <band> <to>`, which pins the next ones and records the extension
in the snapshot; nobody chooses which. The files' sha256 are in the rule (`snapshot`) and in the
header (`candidates.json`); `enumerate_created.py verify selection/m2-zig
selection/m2-zig/rule.json` checks the files and every row against the rule.

### Superseded evidence (measured 2026-12-21, `selection/m2-zig/supply.json`)

Search counts at four creation cutoffs and two star floors, the evidence for ZIG-1, which the scope
decision superseded. Kept as measured; no script reads it.

| created on or after | stars 50..3000: all / permissive / `other` | stars 10..3000: all / permissive / `other` |
|---|---:|---:|
| 2025-01-01 | 225 / 160 / 20 | 901 / 607 / 60 |
| 2025-07-01 | 181 / 128 / 18 | 694 / 468 / 51 |
| 2025-10-03 | 164 / 117 / 16 | 606 / 414 / 47 |
| 2026-01-01 | 127 / 90 / 16 | 465 / 311 / 39 |

No Zig yield is measured: no Zig candidate has ever been built by FreshBench.

### Zig versions the candidates declare (measured 2026-12-21, `selection/m2-zig/zon-census.json`)

`build.zig` and `build.zig.zon` of each of the 306 candidates of the superseded snapshot (created
on or after 2026-01-01, 10-3,000 stars, permissive licences) at its pin, read from
raw.githubusercontent.com (nothing cloned, built or run). This is evidence for the toolchain
decision, not a verdict and not read by any script; the screen decides each candidate from its own
clone. The open snapshot holds older projects too, so its share of manifests that predate 0.17 is
likely larger (not measured).

| | candidates |
|---|---:|
| no `build.zig` at the root | 17 |
| `build.zig`, no `build.zig.zon` | 23 |
| `minimum_zig_version` 0.17.x (6 of them 0.17.0-dev) | 125 |
| 0.16.x (3 of them -dev) | 69 |
| 0.15.x | 40 |
| 0.13.x, 0.14.x | 5 |
| 0.18.0-dev (newer than 0.17.1: `zig_version_mismatch`) | 8 |
| no `minimum_zig_version` | 19 |

125 manifests name a URL dependency, which the screen fetches.

## Qualification

The screen (no image) and the build (the pinned image) of `build/m2_zig_qualify.py`. The first
failure is the verdict.

1. As the shared open-rule screen of `build/m2_qualify.py` (#289): the candidate comes from the
   snapshot directory, read with `load_candidates` and audited against the rule (fail closed), and
   only from inside its band's pinned prefix; the repository's licence must be one of the rule's
   OSI ids or `other` (`license_not_osi`); the root commits reachable from the pin are fetched and
   their dates recorded, as is the creation date (no cutoff applies); it clones at the pin with
   submodules (one protocol, symlinks as plain files, no LFS). A fetch or clone that runs out of the
   screen budget is `budget_exceeded` (M2-D23), a verdict; one that fails inside it stays an
   infrastructure failure. The budgets are the rule's effective ones (`large_repository_budgets`).
2. A `build.zig` at the root (`no_build_zig`).
3. `build.zig.zon`'s `minimum_zig_version`, compared as a semantic version with the pinned 0.17.1: a
   newer one is `zig_version_mismatch`. An older or missing one is recorded (`zon.fit`) and the build
   decides. No candidate is ever given another Zig.
4. A Zig source outside vendored and generated directories (`vendor`, `third_party`, `thirdparty`,
   `external`, `deps`, `zig-pkg`, `.zig-cache`, `zig-cache`, `zig-out`) defines `main` (`pub fn main(`
   or `export fn main(`; `no_main`). Test directories are not skipped.
5. With a `build.zig.zon`, its packages, lazy ones included, are fetched with the pinned Zig
   (`zig build --fetch=all`). Zig 0.17.1 fetches the package tree and exits before it compiles the
   build script (`lib/compiler/Maker.zig`), so nothing of the candidate runs on the runner. The
   packages land in `zig-pkg/<hash>/`, where Zig 0.17 looks for them, and travel with the tree to the
   offline builds. A failure Zig reports at a `build.zig.zon` location (an HTTP 404, a hash mismatch,
   an invalid manifest) is `dependency_unavailable`; a network failure (connection, timeout, HTTP 408,
   429 or 5xx) is tried three times, then `dependency_fetch_failed`, an infrastructure result; a
   fetch that runs out of the screen budget is `budget_exceeded`.
6. The licence gate `osi-v1` (`build/m2_license_osi.py`, fail closed), in two parts. The project's
   own licence files (every one outside `zig-pkg/`) must be whole OSI texts or standard headers
   (`license_scan_failed`) and include at least one licence text (`no_license_text`); their SPDX
   expressions and copyleft ids are recorded (`license_record`). Then every fetched package goes
   through the shared dependency gate, `dependency_licenses` of `build/m2_qualify.py`, with each
   package's directory `zig-pkg/<hash>` and `within="zig-pkg"`, the directory `zig build --fetch`
   fills: each package's licence files are held to `osi-v1` (`dependency_license_failed`), each
   package needs a licence text (`dependency_license_missing`: Zig keeps only the files a package
   lists in its `paths`, so a package can arrive without one), and a licence file in `zig-pkg/` that
   is no package's fails too. Copyleft passes; the packages that carry it are recorded
   (`dependency_license_record`, the source to ship under M2-D24).
7. Per architecture (x86_64, aarch64), per mode (`debug` first, then `safe`, `fast`), offline and
   confined (no network, no capabilities, non-root, memory and process limits; the tree read-only, the
   caches and the install prefix in a fresh directory of the build's own):
   `zig build install -Dtarget=<arch>-linux-gnu -Doptimize=<mode> --prefix /out/prefix --seed=0 --verbose`.
   * a `zig build` error `invalid option: "target"` or `"optimize"`: `flags_not_applicable`;
   * an error in a `build.zig` or a failed configure step: `build_script_failed` (an older build API
     shows up here); any other error: `build_failed`; over budget: `build_timeout`;
   * no ELF executable installed in `bin/`: `no_exe_artifact`;
   * every installed executable must come from the build's cache and from compiler commands that all
     carry `-O<mode>` and `-target <arch>-linux-gnu` (a module without `-O` counts as `debug`), and be
     an ELF of the architecture; else `flags_not_applicable`;
   * every executable carries DWARF (`no_dwarf`);
   * the `debug` build has at least 50 distinct project-owned Zig functions with code
     (`too_few_functions`), counted by `build/m2_zig_measure.py` in the image;
   * the pinned `llvm-strip` and its verification (`strip_failed`).
8. The corpus would be, in each popularity band, the first qualifiers of the band in hash order up to
   its share (7, 7, 6), or all of the band's qualifiers when its candidates run out; a short band is
   reported and never filled from another band. `plan` and `decide` are `build/m2_qualify.py`'s
   (#289): a window takes one candidate from each band that needs more in turn, so the first window
   of 30 holds 11, 10 and 9 candidates (the 5,000-or-more band has only 9); a band that reaches the
   end of its pinned prefix stops the corpus until a committed `extend` record pins more.

What each build records (`qualification.jsonl` through the build records): the mode and target every
installed executable was compiled with, its machine, type, `.interp`, `.rela.text`, `.comment`, the
DWARF compile units with their `DW_AT_language` and producer, the backend of the project's code
(`self_hosted`, `llvm`), the project-owned Zig and other functions, the build's seconds; the
screen records `build.zig.zon` (minimum version, URL, path and lazy dependencies), the packages, and
the licence records of the project and of every package.

## Before qualification

The code reads the open rule (#289: the audited snapshot, the bands, no cutoff, `osi-v1` on the
project and on every package, the large-repository budgets in the workflow's timeouts). What is still
open before the first window is the owner's: the rule's `open_decisions` (among them the share
remainder, 7/7/6, and ZIG-8), the size strata (S1-S7), a measured large build to replace the paper
budgets, then `"status": "decided"`, the image and its `BUILD_IMAGE_ZIG` digest. Until then
`qualify-m2-zig.yml` refuses to start (the rule is proposed).

## Zig 0.17.1 facts this rule rests on (measured 2026-12-21)

Measured with the official 0.17.1 tarballs (aarch64-macos, and aarch64-linux in a container) on a
`zig init` project and the `build/m2_zig_smoke/` project; the Zig source files read are named
below and in `build/m2_zig_qualify.py`'s module comment.

* `zig build -Doptimize` takes `debug`, `safe`, `fast`, `small` (0.17's names); without
  `standardOptimizeOption`/`standardTargetOptions` in build.zig the build stops with `error: invalid
  option: "optimize"`. An explicit `-Dtarget` makes the compiler use `-mcpu baseline`; the host
  target would use the runner's own CPU.
* The build runner spawns the compiler by its own path: a `zig` wrapper first on `PATH` saw only the
  `zig build` call, never a `build-exe` (macOS and Linux). It adds `-fllvm`, `--emit-relocs` and
  `-ffunction-sections` only when build.zig sets them (`lib/compiler/Maker/Step/Compile.zig`). So
  M2-D13 (a), a wrapper, cannot impose them, and (b), editing build.zig, is a fixup: the rule
  proposes (c).
* `small` binaries carry no DWARF compile unit on either architecture (Zig strips them by default),
  so `small` is not in the proposed modes.
* x86_64 `debug` is compiled by the self-hosted backend and linked by Zig's own linker (`.comment`
  `zig 0.17.1`); its compile units say `DW_LANG_Zig` (0x27) and its subprograms carry no
  `DW_AT_decl_file` (they carry `DW_AT_ZIG_parent`, 0x2ccd), one compile unit per module. aarch64
  `debug` and every release mode on both architectures go through LLVM and LLD (`.comment`
  `Linker: LLD 22.1.8`), whose compile units say `DW_LANG_C99` (0x0c) with the producer `zig 0.17.1`.
* No build had `.rela.text`: nothing asks for `--emit-relocs`, so R1-R3 would be `not_measured`
  unless a project's build.zig sets `link_emit_relocs`, as for Go.
* Without a libc the executables are static (`ET_EXEC`, no `.interp`).
* Packages are fetched into `<build root>/zig-pkg/<hash>/` (the global cache's `p/` before 0.17).

## Before truth: scorer prerequisites

Out of scope here; each is needed before `m2-zig` can have truth, a sample set or a table:

* **Language and source reference.** `Language::Zig` and `lang/zig.rs`. A source CFG from
  tree-sitter-zig (`tree-sitter-grammars/tree-sitter-zig`, last tag v1.1.2 of 2024-12-22) or another
  parser; its coverage of 0.15-0.17 syntax is unmeasured. The `std.zig.Ast` of the pinned Zig is a
  possible oracle, not a second truth implementation.
* **Comptime ineligibility.** `comptime` blocks, `inline for`/`while`, `inline else` and branches on
  comptime parameters or `builtin` need the rule the RFC sketches (`comptime_control_flow`,
  counted). The function count above is an upper bound until it exists.
* **What the compiler inserts.** Safety checks in `debug` and `safe`, error-return traces, `unreachable`
  per mode, `defer`/`errdefer` copies (RFC 6.5's table).
* **Symbol naming and the DWARF join.** Linkage names are dotted module paths (`main.main`,
  `root.printAnotherMessage`, `debug.panicExtra__func_2`; generated instances carry suffixes), so the
  C/C++ clone rule does not apply. The join must accept `DW_LANG_C99` from the LLVM backend without
  admitting C compile units (a project's own C sources say `DW_LANG_C*` with a clang producer) and must
  find the file of a self-hosted subprogram through its module compile unit.
* **Types.** Slices, error unions and optionals are `type_not_applicable` (RFC 6.5).
* **Tool qualification.** No registered tool declares Zig; the 50 % threshold of M2-D7 on
  `m2-zig-sample-v1` applies.
