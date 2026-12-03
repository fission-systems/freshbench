#!/bin/bash
# Micro probes: one construct per function. Source graph (per-language definition, see 06_graphs.py) vs Fission output graph.
cd /tmp/fbwork/langprobe; FC=${FC:-/Users/sjkim1127/Fission/target-review/quick-release/fission_cli}; P=target/debug/dwprobe; mkdir -p out/micro
$P src-cpp work/micro/cpp/micro.cpp > out/micro/src-cpp.json
$P src-rust work/micro/rs/src/main.rs > out/micro/src-rust.json
./goprobe-bin src micro/go > out/micro/src-go.json
for t in "cmicro-O0 cmicro-O0.stripped cpp micro.cpp" "cmicro-O2 cmicro-O2.stripped cpp micro.cpp" "rsmicro-O0 rsmicro-O0.stripped rust src/ rsmicro-O0.mir" "rsmicro-O3 rsmicro-O3.stripped rust src/ rsmicro-O3.mir" "gomicro-O0 gomicro-O0.sw go main. -" "gomicro-def gomicro-def.sw go main. -"; do
  set -- $t; tag=$1; strip=$2; lang=$3; key=$4; mir=$5
  $P dw work/$tag > out/micro/dw-$tag.json 2>/dev/null
  case $lang in
    cpp)  python3 scripts/06_graphs.py cpp out/micro/dw-$tag.json out/micro/graphs-$tag.json out/micro/src-cpp.json $key >/dev/null;;
    rust) python3 scripts/06_graphs.py rust out/micro/dw-$tag.json out/micro/graphs-$tag.json out/micro/src-rust.json work/$mir >/dev/null;;
    go)   python3 scripts/06_graphs.py go out/micro/dw-$tag.json out/micro/graphs-$tag.json out/micro/src-go.json $key >/dev/null;;
  esac
  python3 scripts/05_fission.py $FC work/$strip out/micro/dw-$tag.json "" out/micro/fission-$tag.json >/dev/null 2>&1
  $P ged out/micro/graphs-$tag.json out/micro/fission-$tag.json.raw > out/micro/ged-$tag.json
done
