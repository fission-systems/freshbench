# Probe record for `docs/rfc-multilang-corpus.md`

Scratch code and results behind the numbers in the RFC. **Not part of the scorer**: nothing here
is built by the workspace (`dwprobe` has its own `[workspace]` table), hashed into
`score::SCORER`, or run by CI. It exists so the numbers can be reproduced and challenged.

## Layout

| path | what |
|---|---|
| `scripts/` | the probe steps, numbered in run order; each file's header says what it does |
| `dwprobe/` | Rust probe tool (path-depends on `crates/freshbench` and `crates/rust-joern`, so it runs FreshBench's own `dwarf`, `identity`, `cfg`, `ged`, `csyntax` and `score` code) |
| `goprobe/` | Go probe: `go/parser` + `golang.org/x/tools/go/cfg` source graphs, and `debug/gosym` on a stripped ELF |
| `micro/` | one-construct-per-function sources for C++, Rust and Go (RFC section 3.4) |
| `results/` | the JSON the RFC quotes: `report.json` (all headline numbers), `types.json`, `mir-*.json`, `ged-*.json` (per function), `dwarf/` (DWARF identity summaries), `micro/` (per construct), `candidate-counts.txt` |

## Inputs (pinned)

| language | project | commit / version | licence |
|---|---|---|---|
| C++ | `leethomason/tinyxml2` | `280ebcb6edac3aa4cdc545dbff8a26c5ac4861fe` | Zlib |
| Rust | `dtolnay/semver` | `8224e427b655b83dae5e2298f1e6919523a78737` | MIT OR Apache-2.0 |
| Go | `github.com/tidwall/gjson` | `v1.20.7` | MIT |

Toolchains: Debian trixie `g++ 14.2.0` and `rustc 1.85.1` in `debian:trixie-slim` (aarch64 Linux
under Docker on Apple silicon), `go 1.25.5` cross-compiling `linux/arm64` on the host.
**These are not M1's pinned GCC 16.2.0 / Clang 23.1.6 image.** Decompiler: an existing
`fission_cli 0.5.0 (not a release build)` binary (`quick-release`, 2026-12-01), run as
`adapters.rs` runs it (`--no-db decomp <bin> --json --no-header --no-warnings --addresses-file ...
--timeout-ms 20000`, `FISSION_BENCHMARK_NO_CACHE=1`), on **stripped** copies.

The scripts use `/tmp/fbwork/langprobe` as the scratch directory (`work/` for binaries, `out/` for
results). Replace it with `sed` to run elsewhere. Total footprint of a run was about 1.3 GB, of
which 640 MB is Go's automatic download of the `go1.26.0` toolchain that `x/tools` requires (only
the `goprobe` build needs it).

## Run order

```bash
S=docs/rfc-assets/multilang; W=/tmp/fbwork/langprobe; mkdir -p $W/work $W/out
# 1  Linux builds of the C++ and Rust probes + rustc MIR (Docker; installs g++ rustc cargo git inside the container)
docker run --rm -v $W/work:/work -v $PWD/$S/scripts:/scripts:ro debian:trixie-slim sh /scripts/01_build_linux.sh
# 2  Go builds: -N -l and default, and -s -w stripped copies
sh $S/scripts/02_build_go.sh $W
# 3  the probe tools
(cd $S/dwprobe && CARGO_TARGET_DIR=$W/target cargo build)
(cd $S/goprobe && GOMODCACHE=$W/go-mod GOCACHE=$W/go-cache go build -o $W/goprobe-bin .)
P=$W/target/debug/dwprobe
# 4  DWARF identity and source parses
for b in cpp-O0 cpp-O2 rs-O0 rs-O3 go-O0 go-def; do $P dw $W/work/$b > $W/out/dw-$b.json; done
$P src-cpp  $W/work/tinyxml2/tinyxml2.cpp > $W/out/src-cpp.json
$P c-on-cpp $W/work/tx2-O0.ii             > $W/out/c-on-cpp.json
$P joern    $W/work/tx2-O0.ii cpp         > $W/out/joern-cpp.json
$P joern    $W/work/tx2-O0.ii c           > $W/out/joern-c-on-cpp.json
$P micro                                  > $W/out/micro.json
$P src-rust $W/work/semver/src/*.rs       > $W/out/src-rust.json
$W/goprobe-bin src $(ls -d $W/go-mod/github.com/tidwall/gjson@*) > $W/out/src-go.json
$P src-go-ts $(ls -d $W/go-mod/github.com/tidwall/gjson@*)/gjson.go > $W/out/src-go-ts.json
$W/goprobe-bin pclntab $W/work/go-O0.sw > $W/out/pcln-go-O0.sw.json
python3 $S/scripts/04_rust_mir.py $W/out/src-rust.json $W/work/semver-O0.mir > $W/out/mir-O0.json
python3 $S/scripts/04_rust_mir.py $W/out/src-rust.json $W/work/semver-O3.mir > $W/out/mir-O3.json
# 5  source graphs joined to DWARF, a decompiler, GED (shown for -O0; 07_run_o2.sh does the rest)
python3 $S/scripts/06_graphs.py cpp  $W/out/dw-cpp-O0.json $W/out/graphs-cpp-O0.json $W/out/src-cpp.json tinyxml2.cpp
python3 $S/scripts/06_graphs.py rust $W/out/dw-rs-O0.json  $W/out/graphs-rs-O0.json  $W/out/src-rust.json $W/work/semver-O0.mir
python3 $S/scripts/06_graphs.py go   $W/out/dw-go-O0.json  $W/out/graphs-go-O0.json  $W/out/src-go.json github.com/tidwall/gjson.
DWPROBE=$P python3 $S/scripts/05_fission.py $FISSION_CLI $W/work/cpp-O0.stripped $W/out/dw-cpp-O0.json tinyxml2.cpp $W/out/fission-cpp-O0.json $W/work/tx2-O0.ii
DWPROBE=$P python3 $S/scripts/05_fission.py $FISSION_CLI $W/work/rs-O0.stripped  $W/out/dw-rs-O0.json  src/        $W/out/fission-rs-O0.json
DWPROBE=$P python3 $S/scripts/05_fission.py $FISSION_CLI $W/work/go-O0.sw        $W/out/dw-go-O0.json  gjson.go   $W/out/fission-go-O0.json
for b in cpp-O0 rs-O0 go-O0; do $P ged $W/out/graphs-$b.json $W/out/fission-$b.json.raw > $W/out/ged-$b.json; $P sigs $W/work/$b > $W/out/sigs-$b.json; done
bash $S/scripts/07_run_o2.sh                     # -O2 / -O3 / default builds
MIR_PANIC_ARMS=1 python3 $S/scripts/06_graphs.py rust ...   # variant with the assert arm to EXIT
# 6  micro probes (RFC 3.4): 11_build_micro.sh in Docker, Go micro on the host, then
bash $S/scripts/12_micro.sh
# 7  types, candidate counts, the summary
python3 $S/scripts/10_types.py
bash $S/scripts/08_candidate_counts.sh           # GitHub search API, counts only
python3 $S/scripts/09_report.py
```

## Known limits of the probe code

* `06_graphs.py` is a normalizer written for the probe (drop empty and unreachable blocks, merge
  straight chains, one EXIT, calls to diverging code and `assert` terminators end at EXIT). It
  approximates `cfg.rs`'s `finish`; it is not a candidate production implementation.
* Source text for C++ graphs is the raw `.cpp`, not the preprocessed TU, to keep line numbers
  equal to DWARF's.
* `05_fission.py` joins functions by entry address and reports what the tool returned; the
  scorer's `score()` path is used only for the C-only outcome on the C++ TU (`dwprobe score`).
