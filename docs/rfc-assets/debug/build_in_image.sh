#!/bin/bash
# Runs INSIDE the pinned M1 cross image. Compiles and links only; nothing built is executed.
# /w is the scratch dir mounted read-write. Uses the corpus wrappers fbcc-gcc / fbcc-clang
# (FB_ARCH selects target, FB_FLAGS the optimisation; -g -fno-builtin are always added).
set -u
cd /w
out=/w/out; mkdir -p "$out"
: > "$out/build.log"
{
  echo "== toolchain versions"
  for a in x86_64 i686 aarch64 armv7; do
    FB_ARCH=$a fbcc-gcc --fb-version; FB_ARCH=$a fbcc-clang --fb-version
  done
  ld --version | head -1
  for t in i686-linux-gnu aarch64-linux-gnu arm-linux-gnueabihf; do /usr/bin/$t-ld --version | head -1; done
} >> "$out/build.log" 2>&1
for cc in gcc clang; do
  for a in x86_64 i686 aarch64 armv7; do
    for o in O0 O1 O2 O3 Os; do
      d=$out/$cc-$a-$o; mkdir -p "$d"
      export FB_ARCH=$a FB_FLAGS="-$o"
      fbcc-$cc -c src/dbg.c -o "$d/dbg.o" >> "$out/build.log" 2>&1 || echo "FAIL compile $cc $a $o" >> "$out/build.log"
      fbcc-$cc -S src/dbg.c -o "$d/dbg.s" >> "$out/build.log" 2>&1
      fbcc-$cc "$d/dbg.o" -Wl,--emit-relocs -o "$d/dbg.exe" >> "$out/build.log" 2>&1 || echo "FAIL link exe $cc $a $o" >> "$out/build.log"
      fbcc-$cc -fPIC -c src/dbg.c -o "$d/dbg.pic.o" >> "$out/build.log" 2>&1
      fbcc-$cc -shared "$d/dbg.pic.o" -o "$d/libdbg.so" >> "$out/build.log" 2>&1 || echo "FAIL link so $cc $a $o" >> "$out/build.log"
    done
  done
done
# compiler defaults that decide which unwind tables exist
{
  echo "== gcc unwind defaults (-Q --help=common, -O2)"
  for a in x86_64 i686 aarch64 armv7; do
    echo "-- $a"; FB_ARCH=$a FB_FLAGS=-O2 fbcc-gcc -Q --help=common 2>/dev/null | grep -E 'unwind-tables|omit-frame-pointer|fasynchronous'
  done
  echo "== gcc built-in specs mentioning unwind"
  for t in i686-linux-gnu aarch64-linux-gnu arm-linux-gnueabihf; do echo "-- $t"; /opt/gcc-cross/bin/$t-gcc -v 2>&1 | tail -3; done
  /usr/local/bin/gcc -v 2>&1 | tail -3
  echo "== clang -### cc1 flags (unwind, frame pointer) -O2"
  for a in x86_64 i686 aarch64 armv7; do
    echo "-- $a"; FB_ARCH=$a FB_FLAGS=-O2 fbcc-clang -### -c src/dbg.c -o /dev/null 2>&1 | tr ' ' '\n' | grep -E 'unwind|frame-pointer|debugger|dwarf-version|debug-info-kind' | sort -u | tr '\n' ' '; echo
    echo "-- $a O0"; FB_ARCH=$a FB_FLAGS=-O0 fbcc-clang -### -c src/dbg.c -o /dev/null 2>&1 | tr ' ' '\n' | grep -E 'unwind|frame-pointer' | sort -u | tr '\n' ' '; echo
  done
} > "$out/defaults.log" 2>&1
echo done >> "$out/build.log"
