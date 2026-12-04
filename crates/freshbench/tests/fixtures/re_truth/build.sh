#!/bin/sh
# Rebuild the RE-truth golden fixture (tests/re_truth.rs). Static only: nothing built here is
# ever executed. Needs clang (with every target below) and GNU ld 2.44 for x86-64/i386,
# AArch64 and ARM (the checked-in files were built with Homebrew clang 22.1.8 and the
# binutils 2.44 of the musl cross toolchains: x86_64-linux-musl-ld, aarch64-linux-musl-ld,
# arm-linux-musleabihf-ld; no musl file is linked in), and llvm-objdump/llvm-strip.
#
#   sh build.sh            # writes <arch>.elf, <arch>.plain.elf, <arch>.objdump.txt here,
#                          # and gcc-<arch>.* from gcc.c (GCC + GNU as: x86_64, aarch64, armv7)
#   FRESHBENCH_WRITE_RE_TRUTH_GOLDEN=1 cargo test -p freshbench --test re_truth
#                          # then rewrites <arch>.truth.json from them (review the diff)
#
# Per architecture one dynamically linked executable from two translation units (o2.c at
# -O2, o0.c at -O0) and a stub shared library (stub.c, for PLT imports), linked with
# --emit-relocs. The base flags mirror build/fbcc.py (-g -fno-builtin -std=gnu17); the rest
# makes it freestanding. x86-64 and AArch64 are PIE, i686 and ARMv7 (Thumb-2) are not.
# The script also links each one without --emit-relocs and reports whether the two strip to
# the same bytes (llvm-strip as `freshbench prepare` runs it), the premise of the M1 rebuild.
# With GNU ld 2.44 they do on x86-64 and i686 and do not on AArch64 PIE: the .rela.* section
# headers --emit-relocs adds shift the section index (st_shndx) of a section symbol GNU ld
# writes into .dynsym, which stripping does not rewrite (docs/re-truth.md).
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$HERE"
CLANG=${CLANG:-clang}
LLVM=${LLVM:-$(dirname "$(command -v llvm-objdump)")}
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
for arch in x86_64 i686 aarch64 armv7; do
  case $arch in
    x86_64) T="--target=x86_64-linux-gnu"; LD="x86_64-linux-musl-ld"; PIC="-fPIE"; PIE="-pie"
            JTS="-mllvm -emit-jump-table-sizes-section";;
    i686) T="--target=i686-linux-gnu"; LD="x86_64-linux-musl-ld -m elf_i386"; PIC="-fno-pic"; PIE=""
          JTS="-mllvm -emit-jump-table-sizes-section";;
    aarch64) T="--target=aarch64-linux-gnu"; LD="aarch64-linux-musl-ld -z max-page-size=0x1000"; PIC="-fPIE"; PIE="-pie"; JTS="";;
    armv7) T="--target=armv7a-linux-gnueabihf -mthumb -mfpu=vfpv3-d16 -mfloat-abi=hard"
           LD="arm-linux-musleabihf-ld"; PIC="-fno-pic"; PIE=""; JTS="";;
  esac
  # the DWARF names the sources relative to this directory, not to where it is checked out
  CF="-g -fno-builtin -std=gnu17 -ffreestanding -fno-stack-protector -ffile-prefix-map=$HERE=."
  # shellcheck disable=SC2086
  $CLANG $T $CF -O2 $PIC $JTS -c "$HERE/o2.c" -o "$W/o2.o"
  # shellcheck disable=SC2086
  $CLANG $T $CF -O0 $PIC -c "$HERE/o0.c" -o "$W/o0.o"
  # shellcheck disable=SC2086
  $CLANG $T $CF -O2 -fPIC -c "$HERE/stub.c" -o "$W/stub.o"
  # shellcheck disable=SC2086
  $LD -shared -soname libstub.so --build-id=none "$W/stub.o" -o "$W/libstub.so"
  for v in plain reloc; do
    extra=""; [ $v = reloc ] && extra="--emit-relocs"
    # shellcheck disable=SC2086
    $LD $PIE $extra --build-id=sha1 -nostdlib -e _start -dynamic-linker /lib/ld-fixture.so.1 \
      "$W/o2.o" "$W/o0.o" "$W/libstub.so" -o "$W/$v.elf"
    "$LLVM/llvm-strip" --strip-all -R .comment -R .note.gnu.build-id -o "$W/$v.stripped" "$W/$v.elf"
  done
  if cmp -s "$W/plain.stripped" "$W/reloc.stripped"; then
    echo "$arch: stripped with and without --emit-relocs: identical"
  else
    echo "$arch: stripped with and without --emit-relocs: DIFFERENT"
  fi
  cp "$W/reloc.elf" "$HERE/$arch.elf"
  cp "$W/plain.elf" "$HERE/$arch.plain.elf"
  # the paths in the header line are made relative so the text does not name this machine
  "$LLVM/llvm-objdump" -d --no-show-raw-insn "$HERE/$arch.elf" | sed "s|$HERE/||" > "$HERE/$arch.objdump.txt"
done
# GCC and GNU as (the musl cross toolchains' GCC 14 and binutils 2.44; no musl file is linked)
for arch in x86_64 aarch64 armv7; do
  case $arch in
    x86_64) CC=x86_64-linux-musl-gcc; LD="x86_64-linux-musl-ld"; GF="-fno-pie"; PIE="";;
    aarch64) CC=aarch64-linux-musl-gcc; LD="aarch64-linux-musl-ld -z max-page-size=0x1000"; GF="-fno-pie"; PIE="";;
    armv7) CC=arm-linux-musleabihf-gcc; LD="arm-linux-musleabihf-ld"
           GF="-fno-pie -march=armv7-a -mthumb -mfpu=vfpv3-d16 -mfloat-abi=hard";;
  esac
  CF="-g -fno-builtin -std=gnu17 -ffreestanding -fno-stack-protector -ffile-prefix-map=$HERE=."
  # shellcheck disable=SC2086
  $CC $CF -O2 $GF -c gcc.c -o "$W/gcc.o"
  # shellcheck disable=SC2086
  $CC $CF -O2 -fPIC -c stub.c -o "$W/gstub.o"
  # shellcheck disable=SC2086
  $LD -shared -soname libstub.so --build-id=none "$W/gstub.o" -o "$W/libgstub.so"
  for v in plain reloc; do
    extra=""; [ $v = reloc ] && extra="--emit-relocs"
    # shellcheck disable=SC2086
    # with GCC's crtbegin.o/crtend.o, as M1's links: --emit-relocs keeps their empty
    # .tm_clone_table and its local __TMC_LIST__ (measured on a real M1 rebuild)
    $LD $extra --build-id=sha1 -nostdlib -e _start -dynamic-linker /lib/ld-fixture.so.1 \
      "$($CC -print-file-name=crtbegin.o)" "$W/gcc.o" "$W/libgstub.so" \
      "$($CC -print-file-name=crtend.o)" -o "$W/g$v.elf"
  done
  cp "$W/greloc.elf" "$HERE/gcc-$arch.elf"
  cp "$W/gplain.elf" "$HERE/gcc-$arch.plain.elf"
  "$LLVM/llvm-objdump" -d --no-show-raw-insn "$HERE/gcc-$arch.elf" | sed "s|$HERE/||" > "$HERE/gcc-$arch.objdump.txt"
done
