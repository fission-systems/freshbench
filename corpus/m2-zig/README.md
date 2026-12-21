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
| candidates | [`selection/m2-zig/candidates.json`](../../selection/m2-zig/candidates.json): 306, ordered and pinned, no verdict |
| qualification | `.github/workflows/qualify-m2-zig.yml`, `build/m2_zig_qualify.py` (calls `build/m2_qualify.py` and `build/m2_license.py`), `build/m2_zig_measure.py` |
| toolchain | Zig 0.17.1, the newest stable release on 2026-12-21: `zig-x86_64-linux-0.17.1.tar.xz`, 57,411,036 bytes, sha256 `3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a` (`ziglang.org/download/index.json`; its minisign signature verified against ziglang.org's key on 2026-12-21), in `build/Dockerfile.lang` at `/opt/zig` |
| build image | not built. `image-lang.yml` builds `build/Dockerfile.lang` and, before the push, the Zig smoke (`build/m2_zig_smoke/`); the digest is then committed as `BUILD_IMAGE_ZIG` (its own pin, so `BUILD_IMAGE_LANG` of the other corpora does not move) |
| dataset | not chosen (one dataset repository per corpus, as M2-D19 decided for `m2-cpp`) |

## Candidates

`selection/enumerate_created.py`, unchanged, on the proposed rule; snapshot 2026-12-21T10:27:52Z. Ten
queries, one per permissive licence, each `language:"Zig" stars:10..3000 created:>=2026-01-01
fork:false archived:false template:false size:<=204800 license:<id>`
(`selection/m2-zig/queries.json` has every query and page).

| stage | candidates | dropped |
|---|---:|---|
| search results (union of the ten licences) | 311 | |
| the rule re-checked on each result | 311 | 0 |
| `selection/exclude.py` | 306 | 5 `name` (`git` twice, `sqlite`, `zstd`, `lua`) |
| M1's 20 repositories | 306 | 0 |
| pinned to the default branch's head | 306 | 0 without a default branch |

The ten `total_count`s are MIT 238, Apache-2.0 69, BSD-3-Clause 4 and 0 for the other seven. One
candidate (`bybrooklyn/Zinc`, index 302) is a SHA-256 repository: its pin has 64 hex digits.
`build/m2_qualify.py` on main initialises every fetch as SHA-1, which cannot fetch such a pin, so it
would end as `infrastructure_failed_twice`. The fix (initialise the pin's object format) is in the
open m2-c pull request (#278) and must be merged before `m2-zig` is qualified; measured here with the
same change, a SHA-256 repository is fetched and cloned at its pin.

### Supply (measured 2026-12-21, `selection/m2-zig/supply.json`)

`language:"Zig"`, the same qualifiers, `total_count` per query. "Permissive" is the sum of the ten
licences; `other` is GitHub's `license:other`, which the rule does not take.

| created on or after | stars 50..3000: all / permissive / `other` | stars 10..3000: all / permissive / `other` |
|---|---:|---:|
| 2025-01-01 | 225 / 160 / 20 | 901 / 607 / 60 |
| 2025-07-01 | 181 / 128 / 18 | 694 / 468 / 51 |
| 2025-10-03 | 164 / 117 / 16 | 606 / 414 / 47 |
| 2026-01-01 | 127 / 90 / 16 | 465 / 311 / 39 |

The RFC's counts of 2026-12-03 (`docs/rfc-m2-corpus.md` section 10: 119 / 84 and 432 / 286 at
2026-01-01) have grown as repositories gained stars. No Zig yield is measured: no Zig candidate has
ever been built by FreshBench.

### Zig versions the candidates declare (measured 2026-12-21, `selection/m2-zig/zon-census.json`)

`build.zig` and `build.zig.zon` of each candidate at its pin, read from raw.githubusercontent.com
(nothing cloned, built or run). This is evidence for the toolchain decision, not a verdict and not
read by any script; the screen decides each candidate from its own clone.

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

1. As `m2-cpp`: the licence is one of the ten and the repository was created on or after 2026-01-01
   (re-checked); every root commit reachable from the pin is on or after 2026-01-01T00:00:00Z
   (`root_commit_before_cutoff`); it clones at the pin with submodules (one protocol, symlinks as
   plain files, no LFS).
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
   429 or 5xx) is tried three times, then `dependency_fetch_failed`, an infrastructure result.
6. The licence gate of `m2-cpp` (`build/m2_license.py`, fail closed) over the tree and every package
   (`license_scan_failed`), the project's own licence text (`no_license_text`), and a licence text in
   every fetched package (`dependency_license_missing`): Zig keeps only the files a package lists in
   its `paths`, so a package can arrive without one.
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
8. The corpus would be the first 20 qualifiers in hash order, or all qualifiers when the candidates run
   out (`decide` of `build/m2_qualify.py`).

What each build records (`qualification.jsonl` through the build records): the mode and target every
installed executable was compiled with, its machine, type, `.interp`, `.rela.text`, `.comment`, the
DWARF compile units with their `DW_AT_language` and producer, the backend of the project's code
(`self_hosted`, `llvm`), the project-owned Zig and other functions, the build's seconds; the
screen records `build.zig.zon` (minimum version, URL, path and lazy dependencies) and the packages
with their licence files.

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
