#!/bin/bash
cd /tmp/fbwork/langprobe; FC=${FC:-/Users/sjkim1127/Fission/target-review/quick-release/fission_cli}; P=target/debug/dwprobe
for x in "cpp-O2 cpp-O2.stripped tinyxml2.cpp" "rs-O3 rs-O3.stripped src/" "go-def go-def.sw gjson.go"; do
  set -- $x
  python3 scripts/05_fission.py $FC work/$2 out/dw-$1.json $3 out/fission-$1.json >/dev/null 2>&1
  $P ged out/graphs-$1.json out/fission-$1.json.raw > out/ged-$1.json
done
