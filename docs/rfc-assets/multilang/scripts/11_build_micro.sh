#!/bin/sh
# INSIDE debian:trixie-slim (see 01_build_linux.sh): micro-benchmarks, one construct per function
set -eu
apt-get update -qq >/dev/null
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends g++ rustc cargo binutils >/dev/null 2>&1
cd /work/micro
for O in O0 O2; do
  g++ -std=gnu++17 -g -fno-builtin -$O cpp/micro.cpp -o ../cmicro-$O && strip -o ../cmicro-$O.stripped ../cmicro-$O
done
export CARGO_TARGET_DIR=/work/rsm-target
(cd rs && cargo build -q 2>&1 | tail -2 && cp /work/rsm-target/debug/rsmicro ../../rsmicro-O0 \
  && cargo build -q --release 2>&1 | tail -2 && cp /work/rsm-target/release/rsmicro ../../rsmicro-O3 \
  && cargo rustc -q --target-dir /work/rsm-mir-dbg -- --emit=mir 2>&1 | tail -2 \
  && cargo rustc -q --release --target-dir /work/rsm-mir-rel -- --emit=mir 2>&1 | tail -2)
cp $(ls /work/rsm-mir-dbg/debug/deps/rsmicro-*.mir | head -1) ../rsmicro-O0.mir
cp $(ls /work/rsm-mir-rel/release/deps/rsmicro-*.mir | head -1) ../rsmicro-O3.mir
strip -o ../rsmicro-O0.stripped ../rsmicro-O0; strip -o ../rsmicro-O3.stripped ../rsmicro-O3
rm -rf /work/rsm-target /work/rsm-mir-dbg /work/rsm-mir-rel
