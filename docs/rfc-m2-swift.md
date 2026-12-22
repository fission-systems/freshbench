# RFC: `m2-swift`, a Swift corpus for M2

Status:

* **Decided by the owner on 2026-12-21** (recorded in [`rfc-m2-corpus.md`](rfc-m2-corpus.md),
  revision 4): Swift is one of the six M2 languages; it goes straight to a corpus, without a pilot
  ("바로 코퍼스로"), so its qualification gate measures what a pilot would have; and every M2
  language is worked on in parallel, one selection and qualification change each.
* **Candidate scope, decided by the owner on 2026-12-21** (second set, `rfc-m2-corpus.md` section
  8.0 and M2-D22): no creation or root-commit cutoff, no star cap (50 or more stars), every
  OSI-approved licence as GitHub detected it (gate `github-osi`, 2026-12-22, `rfc-m2-corpus.md`
  M2-D25, which removed the text gate `osi-v1`), repositories up to 2 GiB, and
  popularity strata (50-499, 500-4,999 and 5,000 or more stars, an equal share each). This
  supersedes SW-D1, and SW-D8 no longer arises (no licence text is read). The supply numbers of
  sections 9 and 10 describe the superseded window; `corpus/m2-swift/README.md` has the open snapshot's.
* **Everything else in this RFC is proposed, not decided.** The rule
  (`selection/m2-swift/rule.json`) carries `"status": "proposed"`, and the decisions of
  [section 12](#12-decisions) carry a recommendation each, not an answer.
* **Code on the shared driver (2026-12-22).** `build/m2_swift.py` now runs on #289's
  `build/m2_qualify.py`: the open rule and snapshot (no cutoff, popularity bands, pinned prefixes),
  the effective large-repository budgets, the one `qualify-m2` workflow lock, the licence GitHub
  detected, and a licence file for every fetched dependency (`dependency_licenses` over the screened
  tree's `deps/`).
  Where this RFC describes the code with the superseded window or `build/m2_license.py`,
  `corpus/m2-swift/README.md` ("The open rule in the code") describes it as it is.
* **Dispatched: nothing.** No image was built or pushed, no workflow was dispatched, no candidate
  has a qualification verdict, nothing was uploaded. The measurements below were made on a
  developer machine (Apple silicon, Docker Desktop, `linux/arm64` only), with a locally built copy
  of the proposed image that is not pinned anywhere.

Facts are as of 2026-12-21, `origin/main` at `ad55c5f`.

Marks used in this RFC, as in `rfc-m2-corpus.md`:

* **measured**: read, counted or run by the command or file given.
* **paper estimate**: arithmetic on measured inputs, with the assumption stated.
* **from memory; verify**: not checked.

Decision numbers: this RFC's own are `SW-Dn`. Borrowed ones keep their prefix: `CPP-n` and
`M2-Dn` are `rfc-m2-corpus.md`'s, `#96-Dn` are [`rfc-multilang-corpus.md`](rfc-multilang-corpus.md)'s.

## Contents

1. [Summary](#1-summary)
2. [What carries over from M2](#2-what-carries-over-from-m2)
3. [Toolchain](#3-toolchain)
4. [Building a package: SwiftPM, configurations and flags](#4-building-a-package-swiftpm-configurations-and-flags)
5. [Relocations and DWARF](#5-relocations-and-dwarf)
6. [The Swift runtime: dynamic, not static](#6-the-swift-runtime-dynamic-not-static)
7. [Symbol names](#7-symbol-names)
8. [Scorer work before truth exists](#8-scorer-work-before-truth-exists)
9. [Candidate supply](#9-candidate-supply)
10. [Size and cost](#10-size-and-cost)
11. [Risks](#11-risks)
12. [Decisions](#12-decisions)
13. [What was not verified](#13-what-was-not-verified)
14. [Appendix: queries and raw counts](#14-appendix-queries-and-raw-counts)

## 1. Summary

* **What is scored.** ELF executables built on Linux by the swift.org toolchain from SwiftPM
  packages: no Xcode project, no UIKit, AppKit or SwiftUI program. A package whose build needs an
  Apple-only module fails on Linux and gets its own verdict, `apple_only_framework`.
* **Toolchain.** Swift 6.4.4 (2026-12-14), the newest stable release in swift.org's release list,
  from the official image `swift:6.4.4-noble`, pinned by index digest and verified per platform.
* **Builds.** x86-64 and AArch64, each on a native runner. Three configurations, `-Onone`, `-O`
  and `-Osize`, all with `-g`; `-g` is not a configuration of its own (4.2). Every flag is given on
  SwiftPM's command line; no manifest, source or build setting of the package is edited.
* **Relocations.** `--emit-relocs` through `-Xlinker`, with `lld`: GNU gold, the image's default
  linker, fails with an internal error on AArch64 under `--emit-relocs` (measured, 4.4).
* **Runtime.** Linked dynamically (SwiftPM's default). The binaries carry the project's code
  only; the runtime's functions stay in `libswiftCore.so` (6).
* **Candidates** (measured, 2026-12-21): 1,067 under M2's window (created on or after
  2026-01-01, 50-3,000 stars, ten permissive licences). Only 546 have a `Package.swift` at the
  root. In a local 1-in-5 sample (214 candidates, AArch64), **2 qualify** and 1 of them passes the
  licence gate; the rest are Xcode projects, macOS applications (Apple-only modules, prebuilt
  binary frameworks) or libraries. A 1-in-20 sample of the 10-49-star population (136) has **no**
  qualifier (9.3). Paper estimate: about 5 qualifying projects, not 30, and no window measured
  here reaches 30. SW-D2 recommends qualifying the whole snapshot once and keeping what
  qualifies, with 30 as a cap.
* **Scorer.** FreshBench cannot score Swift today: there is no `Language::Swift`, no source
  reference, no CFG and no eligibility rule for compiler-generated functions (closures, thunks,
  witnesses, specialisations, async partial functions). Qualification can run before that work;
  truth, sample and table cannot (8, SW-D14).
* **Implemented in this change** (proposed rule, nothing dispatched): the candidate snapshot, the
  image definition `build/Dockerfile.swift` and its workflow `image-swift.yml`, the qualification
  workflow `qualify-m2-swift.yml` with `build/m2_swift.py`, the in-image scripts
  `swift_build.py` and `swift_analyze.py`, and the tests `ci/test_m2_swift.py`.

## 2. What carries over from M2

The Swift row of M2. "Carried" means unchanged from `rfc-m2-corpus.md` section 3 and the
decided C++ rule (CPP-n); a **departure** takes effect only if the owner accepts the decision
named.

| item | M2 / `m2-cpp` | `m2-swift` |
|---|---|---|
| corpus id, dataset | one key and one Hugging Face dataset repository per corpus (M2-D19) | `m2-swift`; a rebuild is `m2-swift-r2` |
| candidate window | created on or after 2026-01-01, root commits on or after it (CPP-2) | carried (SW-D1) |
| stars, size, qualifiers | `stars:50..3000`, `size:<=204800`, no fork, archive or template | carried (SW-D1) |
| licences | ten permissive licences, the repository's and every dependency's, checked fail closed by `build/m2_license.py` | carried; Apple's Swift packages fail it today (9.4, SW-D8) |
| order | `sha256("freshbench-v1/" + full_name.lower())`, no hand-picking | carried |
| exclusions | `selection/exclude.py`, M1's 20 repositories | carried |
| projects | 30 (CPP-1) | at most 30, all that qualify in one pass; about 5 expected (9.3, SW-D2) |
| architectures | x86-64 and AArch64, native runners (CPP-3) | carried (SW-D3) |
| builds | 2 compilers x 3 levels x 2 arches = 12 | 1 compiler x 3 levels x 2 arches = **6** (SW-D4) |
| row cap | 150 per (project, build) (CPP-4) | carried (SW-D11) |
| relocations | `.rela.text` required | carried (`require_rela_text`) |
| lockfile, offline build | vendored, lock-pinned trees (#96-D13, M2-D14) | `Package.resolved` pins, fetched by the screen, mirrored into an offline build (4.5, SW-D7) |
| reference | from source only, no binary-derived fact; compiler-inserted checks out (#96-D4) | carried; Swift's constructs in 8.2 |
| tables | per language, no cross-language number (#96-D7); no recompile column at first publication (M2-D20); tool qualification at 50 % (M2-D7) | carried |
| freshness | dates recorded (8.1 of `rfc-m2-corpus.md`) | carried |

What is new for Swift: the gate must decide whether a package builds on Linux at all, which no
other M2 language needed (9.2), and the scorer has no Swift support (8).

## 3. Toolchain

**Version** (measured, `https://www.swift.org/api/v1/install/releases.json`, read 2026-12-21):
84 releases; the newest is **6.4.4, dated 2026-12-14**, tag `swift-6.4.4-RELEASE`; the GitHub
release `swiftlang/swift` `swift-6.4.4-RELEASE` is dated 2026-12-16. A copy of the list read has
sha256 `e5ef99c4d485a5c9fb621edc6cac7527de25215efec175bbd35906f732329d04` (kept with the measurement notes, not committed).

**Image** (measured, registry-1.docker.io, 2026-12-21):

| | value |
|---|---|
| tag | `swift:6.4.4-noble` (Ubuntu 24.04) |
| index digest | `sha256:bebbd782deedca01bba833c13bc9c59fdedfe021d6ef297d257e2ea316998a64` |
| linux/amd64 | `sha256:3fbe72cab3c132f3e441b6298f8626d11ff13eb363dcb23dea40871f9c5a4407` |
| linux/arm64 | `sha256:90723937539c8b5df0bf8ce6b38b39b9e5225718d402715e4085974135365c32` |
| provenance | `docker-library/official-images` `library/swift`: tag `6.4.4-noble`, GitCommit `0a868d6d7fe17a6d7b4fcd64c1f2425fee3edc98`, Directory `6.4/ubuntu/24.04` of `swiftlang/swift-docker` |

That Dockerfile downloads the swift.org tarball and verifies its signature with the Swift release
key `52BB7E3DE28A71BE22EC05FFEF80A866B47A981F` before unpacking (measured, read at that commit).
So the pin is a digest of an image built by swift.org's own verified recipe (SW-D15). The
alternative, `build/Dockerfile.lang`'s pattern of downloading the tarball and checking a sha256
ourselves, would duplicate that recipe; it stays open as SW-D15 (b).

**What the base image holds** (measured, `docker run` on linux/arm64): `swift`, `swiftc`,
`swift-demangle`, clang 21, `ld.lld`, `llvm-objcopy`, `llvm-objdump`, `llvm-nm`, `lldb`; GNU
`ld.gold` is the default linker; there is **no** `llvm-strip`, `llvm-dwarfdump` or `python3`.

**`build/Dockerfile.swift`** (new; `build/Dockerfile.lang` is untouched):

* `FROM` the index digest above; the rule's `toolchain.base_image` must equal it (tested).
* Python and pyelftools from Ubuntu, each pinned by version: `python3-minimal`, `python3`,
  `libpython3-stdlib` 3.12.3-0ubuntu2.1; `python3.12*` and `libpython3.12*` 3.12.3-1ubuntu0.19;
  `python3-pyelftools` 0.30-1. The same versions exist on both architectures (measured).
  `snapshot.ubuntu.com` was the first choice for a fixed archive, but it does not serve
  `ubuntu-ports`, which AArch64 needs (HTTP 401, measured), so the pin is by package version,
  not by archive date. A version that leaves the archive makes the image build fail; it never
  silently changes.
* `llvm-strip` is `llvm-objcopy` under that name (`/opt/llvm/bin/llvm-strip`, the path
  `build/fb_postbuild.py` uses); LLVM's `llvm-strip` is the same program (from memory; verify).
* The in-image scripts: `swift_build` (manifest and build), `swift_analyze` (per-binary
  measurements, 5) and the shared `fb_postbuild` (strip and its verification).

`image-swift.yml` builds the image on each architecture's own runner, runs
`build/m2_swift.py smoke` on `build/m2_smoke_swift` (a package with a C target, a protocol, a
generic function and closures) through every configuration, and pushes only if that passes. The
two digests then go to `ci/pins.env` as `BUILD_IMAGE_SWIFT_X86_64` and
`BUILD_IMAGE_SWIFT_AARCH64`; until they exist, `qualify-m2-swift.yml` refuses to start.

## 4. Building a package: SwiftPM, configurations and flags

### 4.1 Only SwiftPM packages

A candidate must have a regular `Package.swift` at its root (`no_package_swift` otherwise).
Xcode projects are not built: `xcodebuild` does not exist on Linux, and converting a project
would be a fixup. SwiftPM reads `Package@swift-X[.Y[.Z]].swift` instead when one matches the
toolchain; the gate picks the manifest the same way and reads its `swift-tools-version`.

SwiftPM 6.4.4 accepts tools versions **4.0 to 6.4.4** (measured: 3.1 is "no longer supported",
6.5 is rejected), so the rule's range is exactly that (SW-D12).

### 4.2 Configurations

| build | Swift | C targets (`-Xcc`) |
|---|---|---|
| `swiftc-Onone` | `-Onone` | `-O0` |
| `swiftc-O` | `-O` | `-O2` |
| `swiftc-Osize` | `-Osize` | `-Os` |

All three add `-g` to Swift and to C. The request listed `-g` next to the optimisation levels;
here it is in every build, as in every other FreshBench corpus, because truth comes from DWARF.
A separate `-g` build would differ from `-Onone` only in debug information.

`-Ounchecked` is not built: it removes the overflow and bounds checks the source does not write,
which #96-D4 already keeps out of the reference, and it is rare in practice (from memory;
verify).

### 4.3 `swift build -c release` with the level overridden

Every build is `swift build -c release` with the level appended (SW-D4):

```
swift build --package-path /work/pkg -c release --only-use-versions-from-resolved-file \
  -Xswiftc -use-ld=lld -Xswiftc -g \
  -Xswiftc -Xfrontend -Xswiftc -function-sections \
  -Xcc -g -Xcc -ffunction-sections -Xlinker --emit-relocs \
  -Xswiftc -<level> -Xcc -<C level>
```

Measured with SwiftPM 6.4.4 (`swift build -v`): the release configuration passes
`-O -whole-module-optimization` to `swiftc`, and the rule's `-Onone` comes later on the same
command line, so `-Onone` wins (the `-Onone` binaries need `libswiftSwiftOnoneSupport.so`, which
only unoptimised code links). The release configuration also fixes whole-module compilation for
all three builds, so the levels differ only in optimisation. `-c debug` would change more than
the level (incremental compilation, `DEBUG`, testability; from memory; verify).

Also measured in the verbose log: the build system passes `-DSWIFT_PACKAGE`, `-DXcode` and
`-enable-experimental-feature DebugDescriptionMacro` to `swiftc`, and prelinks each module with
`clang -r ... -Os`. `-DXcode` defines the compilation condition `Xcode` in every package; why the
default build system does that was not looked up (13).

**Build system.** SwiftPM 6.4.4's default is `swiftbuild` (measured; products under
`.build/out/Products/Release-linux-<arch>`). The rule records it and passes nothing; the
qualification reads the path from `swift build --show-bin-path`.

**No fixups.** Every flag above is a command-line option SwiftPM documents. Packages that set
`unsafeFlags` in their own manifest keep them (SwiftPM allows them in a root package); 122 of the
546 root manifests mention `unsafeFlags` (measured, textual). Those flags are the project's own
build, as a C project's `CFLAGS` are.

### 4.4 The linker

GNU gold with `--emit-relocs` and SwiftPM's `--gc-sections` stops with
`ld.gold: internal error in do_layout` on AArch64 (measured, the smoke package). `lld`, which
the toolchain ships, links the same objects on both architectures. The rule passes
`-use-ld=lld` everywhere (SW-D5), so both architectures use one linker.

### 4.5 Dependencies, offline

* The screen (`build/m2_swift.py screen`, on the runner, with network) reads `Package.resolved`
  (formats 1, 2 and 3), refuses registry pins (`unsupported_dependency_kind`), locations that
  are not `https` (`unsupported_dependency_url`), more than 64 pins (`too_many_dependencies`) and
  any pin without a 40-hex revision (`bad_package_resolved`), and fetches each pin at its
  revision with depth 1, verifying `HEAD`. A failed fetch is `clone_failed`, infrastructure.
* Each dependency is licence-checked like the package (9.4).
* In the build container (`--network none`), `swift package config set-mirror` points each pin's
  location at its checkout, and `--only-use-versions-from-resolved-file` stops SwiftPM from
  resolving anything new (measured: offline builds of the smoke package and of sampled
  candidates). SwiftPM names a mirrored package after the last component of the mirror's path, so
  a checkout's directory must spell the pin's identity; otherwise SwiftPM reports the resolved
  file out of date. It also resolves a by-name target dependency (`dependencies: ["Yams"]`)
  against that component as written, so the directory keeps the URL's own spelling (`Yams`, not
  `yams`) when it lowercases to the identity (both measured; found by the local samples, fixed,
  regression tests in `ci/test_m2_swift.py`). An identity that is not a plain directory name is
  `bad_package_resolved`. SwiftPM also matches a mirror by the exact URL string, and a
  dependency's own manifest may spell a pinned repository differently (`.git` or not, letter
  case), so every such spelling of a pin's location is mirrored to the same checkout (measured:
  without it, one sampled candidate failed with "dependencies were added").
* A dependency with submodules is `unsupported_dependency_submodules`: SwiftPM updates them from
  their own URLs, which the offline build cannot reach (measured: "Couldn't update repository
  submodules", 5 of the sample's 214). Fetching them too, and pointing git at them inside the
  container, is possible but not built (SW-D7 (c)).
* A graph that needs a pin `Package.resolved` does not have is `package_resolved_out_of_date`:
  typically a dependency the manifest adds only under `#if os(Linux)`, which a resolved file made
  on macOS never pinned (measured, one sampled candidate). Resolving it would build an unpinned version.
* A package with remote dependencies and no `Package.resolved` is `no_package_resolved`: there
  is nothing pinned to build. The alternative, resolving at screen time and recording the result,
  would build versions the project never tested; it is SW-D7 (b).
* A **binary target** (`.binaryTarget(url:)`, a prebuilt artifact SwiftPM downloads during the
  build) fails offline. It is never built from source, so it is its own verdict, `binary_target`
  (measured: Sparkle in the sample, 9.3).

### 4.6 What runs where

The runner never executes anything the candidate wrote. SwiftPM evaluates the manifest (a Swift
program) and runs build-tool plugins and macros (also the candidate's code) inside the build
container: no network, no capabilities, a non-root user, 12 GiB of memory, 4,096 processes, a
30-minute budget per build. This is the static benchmark's build step, as for C++; no corpus
binary is executed (root `AGENTS.md`).

## 5. Relocations and DWARF

Measured on the smoke package (aarch64) and on the sample's binaries:

* `--emit-relocs` keeps `.rela.text`: 265 entries in the smoke package's `-Onone` binary, 132 at
  `-O`. `.fini` has none, as in C binaries; `swift_analyze` records each code section without
  relocations.
* `-function-sections` is a frontend flag: the `swiftc` driver does not know it, warns ("save
  unknown driver flag -function-sections as additional swift-frontend flag") and forwards it
  (measured). The rule passes it explicitly as `-Xswiftc -Xfrontend -Xswiftc -function-sections`.
* Swift compile units are **DWARF 4** (`DW_LANG_Swift`, 0x1e); C targets compiled by clang 21 are
  DWARF 5. Both versions occur in one binary.
* The binaries keep `.rela.debug_*` sections. pyelftools applies them by default and stops at
  `R_AARCH64_NONE` ("Unsupported relocation type: 0", measured), so `swift_analyze` reads linked
  binaries' DWARF without applying relocations, which are already resolved in a linked file.
  `build/fb_analyze.py`, the C/C++ counterpart, does the same
  (`get_dwarf_info(relocate_dwarf_sections=False)`).
* Swift sections (`swift5_protocols`, `swift5_typeref`, `swift5_fieldmd` and so on, 16 in the
  smoke binary) are counted, not scored.

The gate records per binary: ELF class and type, `.rela.text` count, code sections without
relocations, Swift sections, `DT_NEEDED` and whether the runtime is linked dynamically or
statically, DWARF versions, CU languages and producers, subprograms with code, tombstoned
subprograms, and **project functions**: distinct (declaration file, line, linkage name) with
code, declared under the package's own sources and not under `.build/` or a dependency. Project
functions are split by kind with the pinned `swift-demangle --compact`: closure, protocol
witness, generic specialisation, thunk, async partial function, other Swift, not Swift (C).
The `-Onone` build needs at least 50 (`too_few_functions`, SW-D10), the C++ rule's role for this
number. It is a DWARF proxy, not the eligible-row count, which needs the scorer (8).

## 6. The Swift runtime: dynamic, not static

SwiftPM links the runtime dynamically by default (`--no-static-swift-stdlib`, measured); the
smoke binary needs `libswiftCore.so`, `libswift_Concurrency.so`, `libswift_StringProcessing.so`,
`libswift_RegexParser.so` and, at `-Onone`, `libswiftSwiftOnoneSupport.so` (measured).

Recommendation (SW-D6): dynamic.

* The rows are the project's functions. Statically linked, every binary would also carry the
  runtime and standard library (from memory: several MB; not measured), whose functions are not
  rows but which every tool must still analyse.
* The library functions would come from a prebuilt archive without project DWARF, and a tool's
  quality on them would be measured on code no candidate wrote.
* Dynamic linkage is what a Swift program on Linux usually ships with (from memory; verify).

The cost: a tool sees calls into `libswiftCore.so` through the PLT, as a C tool sees calls into
`libc.so.6`. `swift_analyze` records the linkage of every binary, so a static binary (a project
can ask for one in its manifest) is visible in the verdicts.

## 7. Symbol names

Swift symbols are mangled with the `$s` prefix (measured: `llvm-nm` on a 6.4.4 binary shows
`$s1b1fSiyF`, which the image's `swift-demangle` prints as `b.f() -> Swift.Int`), and the DWARF
`DW_AT_linkage_name` of a Swift function is the mangled name (measured on the smoke package,
whose project functions the demangler classifies). Proposed:

* A row's identity is the mangled linkage name from DWARF, as C++'s is.
* The display name is the demangled name from the pinned toolchain's `swift-demangle`, run
  inside the pinned image, never a host demangler. A different demangler version may print a
  different string for the same symbol.
* A tool's function name is compared to the mangled name and to that demangled name, never to a
  tool-specific normalisation.
* The clone rule (`identity::clone_rule_applies`) is C and C++ only; Swift's specialisations
  have their own mangling and are a kind (8.3), not clones.

## 8. Scorer work before truth exists

### 8.1 What is missing

* `Language::Swift` in `crates/freshbench/src/language.rs`, `lang/swift*.rs` and `swift` in
  `ci/corpora.py` `LANGUAGES`. This change adds none of them; `ci/corpora.py` is untouched, and
  `corpus/m2-swift/` has no `corpus.json` until a Swift reference exists (`corpus/AGENTS.md`).
* A source parser. `tree-sitter-swift` 0.7.4 (crates.io, 2026-10-04,
  `alex-pinkus/tree-sitter-swift`, MIT; measured) would fit the existing tree-sitter seam
  (`tree-sitter` 0.26 in `crates/freshbench/Cargo.toml`). Its coverage of Swift 6.x syntax
  (typed throws, `~Copyable`, parameter packs, macros) and its error-node rate on the corpus are
  unmeasured; the scorer RFC measures them first.
* A Swift CFG, an eligibility rule, and types.

### 8.2 Constructs and the reference

#96-D4's rule: what the source spells out is in the reference, what the compiler inserts is out.
A first classification (proposed, for the scorer RFC; nothing here is implemented):

| construct | reference |
|---|---|
| `if`, `guard`, `switch` (with `where`, `fallthrough`), `for in`, `while`, `repeat while`, labelled `break`/`continue` | **in** |
| `if let` / `guard let` / `if case` | **in**: a branch on the optional or pattern |
| `defer` | copied onto every exit edge, as Zig's |
| `throw`, `try`, `do`/`catch` | **in**: `try` has an error edge to the enclosing `catch` or the exit |
| `try?`, `try!` | `try?` a branch; `try!` a trap on error, to EXIT |
| `x!`, `as!` | a trap on failure, to EXIT (source-written) |
| `?.` optional chaining, `??` | **in**: a branch; the right side of `??`, `&&` and `||` is an autoclosure (from memory; verify), and is part of the caller's CFG |
| `precondition`, `fatalError`, `assert` | source-written calls; `fatalError` to EXIT; `assert` is removed at `-O` (from memory; verify), so per configuration like Zig's `unreachable` |
| integer overflow traps, array bounds checks, exclusivity checks | compiler-inserted: **out** |
| retain/release, ARC, copy-on-write checks | compiler-inserted: **out** |
| `async`/`await` | **in** in the source function; the compiler splits it into partial functions (8.3) |

### 8.3 Compiler-generated functions

Swift emits many functions the source does not spell as functions. The gate already counts them
per kind; the scorer decides which are rows. Proposed:

| kind | source | proposed |
|---|---|---|
| closure | a closure literal | a row of its own, with its own source range, as a C++ lambda |
| generic specialisation | one generic function, a copy per type | one instance per source function, as Zig's generics; which instance is decided by a rule fixed before truth, never by a tool's output |
| protocol witness, reabstraction and other thunks | none | **not rows** (no source of their own) |
| async partial functions | one `async` function, split at each `await` | not rows; the source function's row covers the entry part; how a tool's output for the parts is matched is open |
| implicit getters, setters, `init`s, `deinit`, property-wrapper and `Codable` code | none, or a declaration | not rows unless the source writes a body |

### 8.4 Types

Swift's `Int`, `Bool`, `String`, `Optional` and collections are structs or enums in DWARF (from
memory; verify), so most would be `type_not_applicable` under #96-D15. The scorer RFC states which
Swift types are scalar, from DWARF and the data model, and C targets keep C's rules.

## 9. Candidate supply

### 9.1 Search counts

`language:"Swift" stars:50..3000 fork:false archived:false template:false size:<=204800`, one
query per licence, `search/repositories` with `per_page=1`, read on 2026-12-21 at 10:18 UTC; no
response had `incomplete_results` (measured, 14).

| created on or after | MIT | Apache-2.0 | BSD-3 | BSD-2 | Unlicense | 0BSD | BSL-1.0 | ISC, Zlib, MIT-0 | permissive | all licences |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2026-01-01 | 899 | 153 | 8 | 4 | 3 | 2 | 0 | 0 | **1,069** | 1,752 |
| 2025-10-01 | 1,009 | 172 | 8 | 4 | 3 | 2 | 0 | 0 | 1,198 | 1,948 |
| 2025-07-01 | 1,084 | 188 | 10 | 4 | 4 | 2 | 1 | 0 | 1,293 | 2,096 |
| 2025-01-01 | 1,249 | 212 | 11 | 6 | 5 | 2 | 1 | 0 | 1,486 | 2,387 |

At other star floors (created on or after 2026-01-01, read at 11:12 UTC the same day, measured):
**10-3,000 stars: 3,801** permissive (MIT 3,255, Apache-2.0 502, BSD-3 19, BSD-2 7, Unlicense 7,
0BSD 5, ISC 4, MIT-0 2); 1-3,000 stars: 31,694.

Two snapshots were taken with `selection/enumerate_created.py`, both on 2026-12-21:

* **The committed snapshot, 50+ stars** (10:19:22Z), the rule's window: **1,067** candidates
  (1,069 results, minus 2 removed by `selection/exclude.py` by name). Sections 9.2 and 9.3
  measure this one.
* **A 10+-star snapshot** (11:14:07Z), taken only to sample the 10-49-star population (9.3) and
  not committed: 3,785 candidates (3,801 results; 2 without a language and 1 at 9 stars dropped
  by the rule re-check; 13 by `selection/exclude.py`), 2,718 of them under 50 stars. 1,066 of the
  1,067 50+-star candidates are in it; the search no longer returned the other one an hour later,
  though its metadata still matches the rule (search drift, measured).

### 9.2 What the snapshot holds (measured over all 1,067)

Read through the GitHub GraphQL API at each candidate's pinned commit (the root tree, the root
`Package.swift` and whether `Package.resolved` exists); nothing was cloned for this table.

| | candidates | share |
|---|---:|---:|
| a `Package.swift` at the root | 546 | 51 % |
| an `.xcodeproj` or `.xcworkspace` at the root | 281 | 26 % (48 have both) |
| a root manifest that declares an executable (textual `.executable(` / `.executableTarget(`) | 460 | 43 % |
| ... and a `Package.resolved`, or no `.package(` dependency | 418 | 39 % |
| a root manifest with no `.package(` dependency | 262 | 25 % |
| ... that declares an executable | 208 | 19 % |
| a root manifest that names `platforms:` | 542 | 99 % of manifests |
| a root manifest that mentions Linux | 27 | 5 % of manifests |
| a root manifest that depends on an `apple/swift-*` or `swiftlang/swift-*` package (textual) | 117 | 21 % of manifests |
| a root manifest with a `.binaryTarget(` | 27 | 5 % of manifests |

Tools versions of the 546 manifests: 6.0 194, 5.9 139, 6.2 115, 5.10 31, 6.1 24, 6.3 19,
6.4 16, 5.4 2, 5.7 2, none 4. All but the 4 without a version line are in the accepted range.

These candidates are mostly macOS and iOS software: 99 % of the manifests name platforms and 5 %
mention Linux. Declaring `platforms:` does not stop a Linux build (it sets minimum Apple OS
versions), so the build itself is the only test.

### 9.3 Linux-buildable share: a local sample (measured)

**Method.** Every fifth candidate of the 50+-star snapshot in hash order (its indices 0, 5, ..., 1065: 214
candidates, fixed before any result) went through `build/m2_swift.py`'s screen and its AArch64
build on the developer machine, with the locally built image (Docker Desktop with 14 CPUs and 12 GB,
3 candidates at a time, the container capped at 5 GiB instead of 12 GiB). To measure the build
share separately from the licence gate, the gate's findings were **recorded but not applied**:
a candidate with findings went on to the build. Nothing else differs from the proposed gate.
The sample ran on 2026-12-21, 10:41-11:03 UTC; seven candidates were run again after the fixes
below. No x86-64 build was made.

**Results** (measured; the verdict a candidate would get, licence aside):

| verdict | candidates | of 214 |
|---|---:|---:|
| `no_package_swift` | 111 | 52 % |
| `apple_only_framework` (AppKit 14, SwiftUI 5, Darwin 5, CryptoKit 3, CoreGraphics, ApplicationServices, Security 2 each, others 1) | 34 | 16 % |
| `binary_target` (Sparkle's prebuilt framework in 24) | 26 | 12 % |
| `no_executable_product` | 13 | 6 % |
| `build_failed` (Darwin-only C APIs, `FoundationNetworking` not imported, local path dependencies outside the repository, a macOS `strip` in a build step, a dependency using unsafe flags, a malformed test target) | 12 | 6 % |
| `unsupported_dependency_submodules` | 5 | 2 % |
| `no_package_resolved` | 4 | 2 % |
| `license_scan_failed` (fails even with findings recorded only: a dependency with no licence text) | 2 | 1 % |
| `package_resolved_out_of_date`, `swift_tools_version_unsupported`, `unsupported_dependency_url`, `root_commit_before_cutoff`, `clone_failed` (infrastructure) | 1 each | 2 % |
| **`qualifies`** | **2** | **0.9 %** |

The two that qualify built all three configurations on AArch64, with dynamic runtime linkage,
DWARF 4 and `.rela.text` in every binary:

| | `-Onone` project functions | `-O` | `-Osize` | kinds at `-Onone` | `.rela.text` at `-Onone` | build seconds `-Onone` / `-O` / `-Osize` |
|---|---:|---:|---:|---|---:|---|
| A | 1,245 | 486 | 607 | 987 other Swift, 257 closures, 1 not Swift | 51,956 | 13.8 / 54.4 / 37.3 |
| B | 1,228 | 412 | 457 | 727 other Swift, 252 closures, 248 async partial, 1 not Swift | 60,298 | 12.2 / 43.6 / 30.7 |

Specialisations appear only in the optimised builds (117 and 184 at `-O`), as expected. No
witness or thunk counted as a project function in either: the gate counts a function only by its
declaration in the package's sources, and those carry none (measured as an absence; the reason is
from memory).

**With the licence gate applied**, one of the two remains: B has a `NOTICE` with
terms and an unclassified `assets/brand/LICENSE` (`attribution_with_terms`, `UNCLASSIFIED`).
Across the sample, 55 of the 103 candidates with a `Package.swift` have at least one licence
finding: 26 involve a `NOTICE`, 12 an Apple Swift-exception text (9.4), 4 only that.

**Two pipeline defects this sample found, both fixed in this change before the numbers above:**
a dependency checkout must sit in a directory that spells the pin's identity (4.5), and a mirror
must be set for every spelling of the URL (`.git` or not, case), because a dependency's manifest
may spell the same repository differently from `Package.resolved` (measured: the candidate that
failed on it then built as far as its Apple-only module). A third, pyelftools applying `.rela.debug_*` (5), was
found by the first, aborted, run. Each has a regression test. The candidates affected were run
again; no verdict above was chosen by hand.

**The 10-49-star population** (measured the same way). To test whether a lower star floor
helps, a second snapshot was taken at 10+ stars (9.1) and every 20th of its 2,718 candidates
with fewer than 50 stars, in hash order, went through the same screen and build (136 candidates,
2026-12-21, 11:28-11:34 UTC):

| verdict | candidates |
|---|---:|
| `no_package_swift` | 65 |
| `apple_only_framework` | 22 |
| `no_executable_product` | 16 |
| `build_failed` (Darwin C APIs and headers, `FoundationNetworking`, `SQLite3`, `Compression` and `System` modules, Swift 6 strict concurrency, a macro whose implementation was not found) | 14 |
| `no_package_resolved` | 7 |
| `unsupported_dependency_submodules` | 6 |
| `license_scan_failed` (a dependency with no licence text) | 2 |
| `too_few_functions` (18 project functions at `-Onone`) | 1 |
| `binary_target`, `package_resolved_out_of_date`, `root_commit_before_cutoff` | 1 each |
| **`qualifies`** | **0** |

This run found a fourth pipeline defect, fixed before the table: a by-name target dependency
(`dependencies: ["Yams"]`) resolves against the mirror directory's name as written, so a checkout
named `yams` for `.../jpsim/Yams` failed with "requires explicit declaration" (reproduced on a
two-package example: `yams` fails, `Yams` builds). Checkouts now keep the URL's own spelling
(`mirror_name`, with a regression test); the one candidate affected was run again and now fails
on its own code (`URLSession` without `FoundationNetworking`).

**The estimate** (paper estimate: each stratum's rate applied to its population, Wilson 95 %
interval):

| population | candidates | rate | Linux-buildable, >= 50 functions | ... and no licence finding |
|---|---:|---|---:|---:|
| 2026-01-01, 50+ stars (the committed snapshot) | 1,067 | 2/214 (0.26-3.3 %); 1/214 with the gate (0.08-2.6 %) | about 10 (3-36) | about 5 (1-28) |
| 2026-01-01, 10-49 stars | 2,718 | 0/136 (0-2.7 %) | 0 (at most about 75) | 0 (at most about 75) |
| 2025-01-01, 50+ stars | 1,486 | as the first row | about 14 (4-50) | about 7 (1-39) |

Assumptions: the rate is the same on x86-64 (Linux builds rarely depend on the architecture, but
this is unmeasured) and, for the last row, in repositories created in 2025. Two qualifiers is a
very small sample: the intervals are wide.

**What it says.** Under any window measured here, `m2-swift` does not reach 30 projects; the
central estimate at the M2 window is about 5 with the licence gate, about 10 without it. A lower
star floor does not help (0 of 136) and would multiply the qualification cost by about 3.5; an
earlier cutoff adds a few projects and costs freshness. The reason is the population, not the
pipeline: nearly half of the candidates are Xcode projects, and most packages are macOS
applications (Apple-only modules, prebuilt frameworks). SW-D1 and SW-D2 are therefore the
decisions that matter most (12).

### 9.4 Licences: Apple's Swift packages

*Superseded 2026-12-22: `m2-swift`'s gate reads no licence text (`rfc-m2-corpus.md` M2-D25), so
these files pass and SW-D8 needs no answer. Below is the analysis under the earlier gate.*

Apple's and swiftlang's packages (`swift-argument-parser`, `swift-collections`, `swift-log`,
`swift-nio` and others) are licensed Apache-2.0 **with the Swift Runtime Library Exception**:
their `LICENSE.txt` is the Apache-2.0 text followed by the exception (SPDX
`Apache-2.0 WITH Swift-exception`). `build/m2_license.py` accepts a licence file only when it is
one permissive text with nothing added, so these files fail as `extra_text-Apache-2.0`, and the
package depending on them is `license_scan_failed` (measured, 9.3). 21 % of root manifests name
such a dependency (9.2).

The exception only widens what a user may do with the runtime parts; it is an additional
permission, not a restriction (from memory; verify with the text). Options (SW-D8):

* (a) keep the gate as it is: fail closed, and lose most packages with Apple dependencies;
* (b) accept exactly the Apache-2.0 text followed by exactly the Swift exception's text, matched
  whole like the other licence texts, in `build/m2_license.py`;
* (c) accept any Apache-2.0 text followed by text the gate cannot classify.

Recommended: (b), in its own change, coordinated with the `m2-cpp` licence-gate audit
(`rfc-m2-corpus.md`, owner decisions of 2026-12-21), because `build/m2_license.py` is shared, and
before any `m2-swift` verdict exists. (c) is not fail-closed and is not recommended. This change
does not touch the gate.

The audit (open PR #280, read 2026-12-21) proposes exactly this mechanism for
`Apache-2.0 WITH LLVM-exception`: an exact-text template per exception. `Swift-exception` would be
one more template there. The same audit recommends that Apache-2.0 `NOTICE` prose keep failing;
in the Swift sample a `NOTICE` is in 26 of the 55 candidates with findings (9.3), so that policy
weighs on Swift's supply as much as the exception does, and both are the owner's to decide for
every M2 corpus at once.

## 10. Size and cost

**Rows** (paper estimate): 30 projects x 6 builds x at most 150 rows = 27,000 rows at most; at
the estimated 5 projects, 4,500 at most. How many rows a project reaches is unknown before the
scorer exists; the gate's project-function counts are the first measurement: the two sampled
qualifiers have 412-1,245 per build (9.3), so the cap of 150 binds unless most of them are
ineligible.

**Qualification** (paper estimate on the sample's timings, 9.3). Measured locally, the 214
candidates took 22 minutes of wall time with 3 at a time, and the 136 of the 10-49-star sample 6
minutes: most fail within seconds (no `Package.swift`) or at the `-Onone` build. A qualifying project's three
builds took 1.4-1.8 minutes of compilation on one architecture, plus analysis and strip. On
GitHub-hosted runners each screened candidate (about half, 9.2) costs one build job per
architecture, and each job pulls the image (5.6 GB uncompressed, measured) before it builds.
Assuming 4 runner-minutes per build job (an assumption, not measured on GitHub): about
1,067 x 0.5 x 2 x 4 min = **about 70 runner-hours** for the snapshot (the 10+-star population of
SW-D1 (c) would be about 3.5 times that). Screens are cheap (a clone per candidate, as `m2-cpp`).

**Corpus build**: the qualified projects (at most 30) x 6 builds, at the qualification's
per-build cost.

**Hugging Face**: one dataset repository, `m2-swift` (M2-D19); the free plan is enough (from
memory for the plan's limit; verify before the upload).

## 11. Risks

* **Supply.** The yield (0.9 % at 50+ stars, 0 of 136 at 10-49 stars, 9.3) is the main risk: at
  the M2 window the corpus would have about 5 projects. A lower star floor was measured not to
  help; an earlier cutoff helps a little on paper. SW-D2 decides what a corpus of that size is
  for, before any verdict.
* **The scorer.** No Swift reference exists. The corpus can be qualified, but nothing can be
  scored until 8 lands; a qualified corpus that waits long ages (its freshness is its point).
* **Toolchain drift.** A project written for a newer Swift than 6.4.4 fails at the manifest; the
  pin is the newest stable release, and a later release is a new rule, never an in-place bump.
* **Apple-only code paths.** A package that compiles on Linux only because `#if canImport(...)`
  removes most of its code has few project functions; the `-Onone` minimum (SW-D10) and the
  guarded-import counts in every verdict make that visible.
* **Licences** (9.4): in the sample the gate removes one of the two Linux-buildable candidates
  (a `NOTICE`), and Apple's exception text is in 12 of the 55 finding sets. Both policies are the
  owner's (SW-D8), for every M2 corpus at once.
* **Build-time code.** Macros and build-tool plugins run candidate code during the build, inside
  the confined container (4.6). A package whose macros need `swift-syntax` builds it from source
  offline, which is slow (from memory; measured on no candidate here).
* **Decompiler support.** Few registered tools declare Swift support (from memory; verify in
  `ci/tools.json` when the table is built). The qualification is the same for every tool
  (M2-D7); this RFC changes nothing about any tool.

## 12. Decisions

Each is proposed. The rule holds the recommendation; nothing is decided until the owner says so.

| id | question | options | recommended |
|---|---|---|---|
| SW-D1 | candidate window (**superseded 2026-12-21** by the candidate scope; see the status) | (a) created and root commits on or after 2026-01-01, 50-3,000 stars, as `m2-cpp`; (b) 2025-01-01 cutoff, 50+ stars; (c) 2026-01-01 with 10+ stars | (a): (c) was measured to add nothing (0 of 136 in the 10-49-star population) at about 3.5 times the candidates; (b) adds about 2 projects with the licence gate (paper estimate) for a year less freshness (9.3) |
| SW-D2 | projects | (a) 30, as `m2-cpp`: not reachable under any window measured (9.3); (b) qualify the whole snapshot once in hash order and keep what qualifies, at most 30, published as that many (paper estimate: about 5); (c) defer `m2-swift`: dispatch nothing now and measure the supply again later; (d) another candidate source, such as packages a registry reports as building on Linux: a new selection input with its own provenance, unmeasured | (b): about 70 runner-hours (10) turn the estimate into a measured count; then the owner decides whether that many projects justify the scorer work of section 8, or falls back to (c). Never filled by hand |
| SW-D3 | architectures | (a) x86-64 and AArch64, native runners; (b) x86-64 only | (a) |
| SW-D4 | configurations | (a) `-Onone`, `-O`, `-Osize` under `-c release`, `-g` in all; (b) add `-Ounchecked`; (c) `-c debug` for `-Onone` | (a): one compile mode (whole-module), the level the only difference (4.3) |
| SW-D5 | linker | (a) `lld` on both; (b) gold on x86-64, `lld` on AArch64; (c) no `--emit-relocs` | (a): gold fails on AArch64 (4.4); one linker for both |
| SW-D6 | runtime linkage | (a) dynamic (SwiftPM's default); (b) `--static-swift-stdlib` | (a) (6) |
| SW-D7 | dependencies | (a) `Package.resolved` required when there are remote dependencies, pins fetched and mirrored, at most 64, no dependency submodules; (b) resolve at screen time and record the result; (c) (a) plus dependency submodules, fetched by the screen and redirected inside the container | (a): builds what the project pinned; (c) would let about 2 % more candidates reach the build (9.3), for more code |
| SW-D8 | Apple's Apache-2.0 with the Swift Runtime Library Exception | (a) keep failing it; (b) accept exactly that text, in a separate shared-gate change; (c) accept Apache-2.0 plus anything | none needed: superseded 2026-12-22, no licence text is read (9.4) |
| SW-D9 | what counts as a program | (a) the root package declares an executable product or target; all its executables are built and kept; (b) also libraries, through a test or a generated driver | (a): no generated code |
| SW-D10 | minimum size | (a) 50 project functions with code in the `-Onone` DWARF; (b) none; (c) 50 eligible rows, once the scorer exists | (a) now, (c) when the scorer lands, in a new rule |
| SW-D11 | rows per (project, build) | 150, as CPP-4 | 150 |
| SW-D12 | tools versions | (a) 4.0-6.4.4, what SwiftPM 6.4.4 accepts; (b) 5.5 and later only | (a): the gate refuses only what the toolchain refuses |
| SW-D13 | Apple-only modules | (a) a build that fails on a module in the rule's list is `apple_only_framework`, any other failure `build_failed`; no patching either way; (b) one verdict for both | (a): the split is the measurement 9.3 needed |
| SW-D14 | order of work | (a) qualify now, freeze only after the scorer RFC is accepted; (b) wait for the scorer before qualifying | (a): qualification is independent of scoring and tells the scorer RFC what code it must handle |
| SW-D15 | toolchain source | (a) the official image by digest (built by swift.org's GPG-verifying Dockerfile); (b) our own Dockerfile from the tarball, sha256 and signature checked | (a) |

## 13. What was not verified

* The sample's verdicts with the licence gate applied as it would be: the gate's findings were
  recorded and the build went on (9.3), so "passing the licence gate" there means "no finding".
* Everything about x86-64: all builds here ran on linux/arm64. The image and the smoke test run
  on both architectures only when `image-swift.yml` is dispatched.
* GitHub's hosted runners: memory, disk and time per build were measured only locally (Docker
  Desktop, the container limited to 5 GiB instead of the rule's 12 GiB).
* Why `swiftbuild` passes `-DXcode` (4.3).
* The one `build_failed` on a macro ("external macro implementation type ... could not be found"
  in the 10-49-star sample): whether the package or the offline, confined build is at fault was
  not investigated. Until it is, a macro package's `build_failed` may be the pipeline's.
* `tree-sitter-swift`'s coverage (8.1) and every "from memory" item above.
* The Swift Runtime Library Exception's legal effect (9.4) has not been reviewed by anyone with
  legal standing; the recommendation is about the gate's mechanics.

## 14. Appendix: queries and raw counts

Every query is
`language:"Swift" stars:50..3000 created:>=<cutoff> fork:false archived:false template:false size:<=204800 license:<id>`,
with `<id>` one of `mit apache-2.0 bsd-2-clause bsd-3-clause isc zlib unlicense 0bsd bsl-1.0 mit-0`;
"all licences" omits `license:`. Raw `total_count`s:

| cutoff | mit | apache-2.0 | bsd-2-clause | bsd-3-clause | isc | zlib | unlicense | 0bsd | bsl-1.0 | mit-0 | all |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 2026-01-01 | 899 | 153 | 4 | 8 | 0 | 0 | 3 | 2 | 0 | 0 | 1,752 |
| 2025-10-01 | 1,009 | 172 | 4 | 8 | 0 | 0 | 3 | 2 | 0 | 0 | 1,948 |
| 2025-07-01 | 1,084 | 188 | 4 | 10 | 0 | 0 | 4 | 2 | 1 | 0 | 2,096 |
| 2025-01-01 | 1,249 | 212 | 6 | 11 | 0 | 0 | 5 | 2 | 1 | 0 | 2,387 |

With `stars:10..3000` and `stars:1..3000` (cutoff 2026-01-01 only, read at 11:12 UTC):

| stars | mit | apache-2.0 | bsd-2-clause | bsd-3-clause | isc | zlib | unlicense | 0bsd | bsl-1.0 | mit-0 | permissive |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 10..3000 | 3,255 | 502 | 7 | 19 | 4 | 0 | 7 | 5 | 0 | 2 | 3,801 |
| 1..3000 | 28,363 | 2,971 | 50 | 130 | 19 | 5 | 115 | 26 | 5 | 10 | 31,694 |

The committed snapshot's own queries and pages are in `selection/m2-swift/queries.json`.
