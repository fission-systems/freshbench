#!/bin/sh
# Rebuild the R7 fixture (tests/varloc.rs). Static only: nothing built here is ever executed.
# GCC puts DW_AT_frame_base = DW_OP_call_frame_cfa on every architecture, so -O0 locals are
# `DW_OP_fbreg` slots (CFA + k) and -O1 locals are registers and location lists.
#   sh build.sh      # writes gcc-x86_64-O0.elf and gcc-x86_64-O1.elf here
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$HERE"
for o in O0 O1; do
  gcc -$o -g -fno-pic -fno-pie -ffreestanding -fno-stack-protector -fno-asynchronous-unwind-tables \
      -ffile-prefix-map="$HERE"=. -nostdlib -static -no-pie -Wl,--build-id=none -Wl,-e,_start \
      -o gcc-x86_64-$o.elf vars.c ext.c
done
