# FreshBench corpus `m2-swift`

**Not yet qualified.** The rule is proposed, not decided
([`docs/rfc-m2-swift.md`](../../docs/rfc-m2-swift.md)). No build image has been built or pushed, no
candidate has a qualification verdict, no manifest or truth exists and nothing is on Hugging Face.
FreshBench cannot score Swift yet: there is no Swift source reference, CFG or eligibility rule (RFC
section 8), so even a frozen `m2-swift` would have no table until that work lands. M1 is untouched.

| | |
|---|---|
| corpus id | `m2-swift` (a rebuild is `m2-swift-r2`, never an edit) |
| rule | [`selection/m2-swift/rule.json`](../../selection/m2-swift/rule.json), `"status": "proposed"` |
| candidates | [`selection/m2-swift/candidates.json`](../../selection/m2-swift/candidates.json): 1,067, ordered and pinned, no verdicts |
| qualification | `.github/workflows/qualify-m2-swift.yml`, `build/m2_swift.py` (on `build/m2_qualify.py` and `build/m2_license.py`) |
| build image | `build/Dockerfile.swift` on `swift:6.4.4-noble@sha256:bebbd782deedca01bba833c13bc9c59fdedfe021d6ef297d257e2ea316998a64`, built per architecture by `.github/workflows/image-swift.yml`; **not built yet**, so `BUILD_IMAGE_SWIFT_X86_64` and `BUILD_IMAGE_SWIFT_AARCH64` are not in `ci/pins.env` and `qualify-m2-swift.yml` refuses to start |
| dataset | none yet (one dataset repository per corpus, M2-D19) |

## Candidates

`selection/enumerate_created.py`, snapshot 2026-12-21T10:19:22Z. Ten queries, one per permissive
licence, each `language:"Swift" stars:50..3000 created:>=2026-01-01 fork:false archived:false
template:false size:<=204800 license:<id>` (`selection/m2-swift/queries.json` has every query and page).

| stage | candidates | dropped |
|---|---:|---|
| search results (union of the ten licences) | 1,069 | |
| the rule re-checked on each result | 1,069 | 0 |
| `selection/exclude.py` | 1,067 | 2 `name` (`shadow`, `screen`) |
| M1's 20 repositories | 1,067 | 0 |
| pinned to the default branch's head | 1,067 | 0 without a default branch |

The ten `total_count`s: MIT 899, Apache-2.0 153, BSD-3-Clause 8, BSD-2-Clause 4, Unlicense 3, 0BSD 2,
ISC 0, Zlib 0, BSL-1.0 0, MIT-0 0 (1,069). The snapshot is taken under a proposed rule: if the owner
changes the window, the snapshot is taken again before any verdict exists.

**Supply is the open question** (RFC section 9.3, measured locally on AArch64): of a 1-in-5 sample
of these candidates (214), 2 qualify and 1 of them passes the licence gate; of a 1-in-20 sample of
the 10-49-star population (136), none qualifies. The paper estimate for this snapshot is about 5
qualifying projects, not 30 (SW-D1, SW-D2).

## Qualification (proposed)

A candidate qualifies when, in this order (the first failure is its verdict; `build/m2_swift.py`):

1. the licence, creation date and pin re-checked (`license_not_permissive`, `created_before_cutoff`,
   `no_head`), and every root commit on or after 2026-01-01T00:00:00Z (`root_commit_before_cutoff`),
   as `m2-cpp`;
2. a clone at the pin with submodules (one protocol, no symlinks, no LFS), as `m2-cpp`;
3. a `Package.swift` at the root (`no_package_swift`), and the swift-tools-version of the manifest
   SwiftPM would read within [4.0, 6.4.4], what the pinned SwiftPM accepts
   (`swift_tools_version_unsupported`);
4. `Package.resolved`, when present, a pin list (`bad_package_resolved`) of at most 64 pins
   (`too_many_dependencies`), none from a registry (`unsupported_dependency_kind`), each fetchable over
   https (`unsupported_dependency_url`); every pin fetched at its pinned revision (a failed fetch is
   `clone_failed`, infrastructure), and none with submodules (`unsupported_dependency_submodules`);
5. the licence gate of `m2-cpp` (`build/m2_license.py`, fail closed) on the package and on every
   dependency (`license_scan_failed`, `no_license_text`);
6. on each architecture, natively, offline and confined in the pinned image: SwiftPM evaluates the
   manifest (`manifest_failed`), the root package has an executable product or target
   (`no_executable_product`), and a package with remote dependencies has a `Package.resolved`
   (`no_package_resolved`);
7. the three builds, `-Onone` first: `swift build -c release --only-use-versions-from-resolved-file`
   with the rule's flags (`-g`, `-Onone`/`-O`/`-Osize`, `-use-ld=lld`, `-function-sections`,
   `--emit-relocs`); a pin `Package.resolved` lacks on Linux is `package_resolved_out_of_date`, a
   binary target SwiftPM would download `binary_target`, a failure on an
   Apple-only module `apple_only_framework`, any other `build_failed` (the binary targets, missing
   modules and C headers are recorded);
8. every binary has `.rela.text` (`no_rela_text`) and DWARF (`no_dwarf`, `analysis_failed`); the
   `-Onone` build has at least 50 project functions with code (`too_few_functions`);
9. the strip and its verification (`strip_failed`).

Every verdict records what the gate measured: the manifest file and tools version, the sources by
kind, imports of Apple-only modules (guarded or not), the dependencies, the executables, and per
build the DWARF versions, project functions by kind (closure, witness, thunk, specialisation, async
partial function), `.rela.text` entries and the Swift runtime's linkage.

## Before truth exists

Scorer work that must land before `m2-swift` can be prepared (RFC section 8): a Swift
`Language` and source reference (tree-sitter-swift or another parser, pinned), a Swift CFG, the
eligibility of compiler-generated functions (closures, thunks, protocol witnesses, generic
specialisations, async partial functions), and symbol naming through `swift demangle` from the
pinned toolchain. Until then no truth, sample or table exists for this corpus.
