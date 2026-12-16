#!/bin/bash
# Runs inside the pinned image: ARMv7 builds with -funwind-tables (NOT the M1 configuration) to show what .ARM.exidx can express.
set -u; cd /w; mkdir -p out/uw
for cc in gcc clang; do export FB_ARCH=armv7 FB_FLAGS="-O2 -funwind-tables"
  fbcc-$cc -c src/dbg.c -o out/uw/$cc-armv7-O2-uw.o && fbcc-$cc out/uw/$cc-armv7-O2-uw.o -o out/uw/$cc-armv7-O2-uw.exe; done
