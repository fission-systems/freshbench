#!/bin/sh
# RFC probe driver. Static only: nothing built here is ever executed.
# Needs: Homebrew llvm (clang 22.x, llvm-objdump/-strip/-readelf) + lld, python3 + pyelftools,
#        optional: radare2 (r2), a fission_cli build. Output goes to $W (default /tmp/fbwork/reprobe/run).
set -eu
HERE=$(cd "$(dirname "$0")" && pwd); W=${W:-/tmp/fbwork/reprobe/run}
LLVM=${LLVM:-/opt/homebrew/opt/llvm/bin}; LLD=${LLD:-/opt/homebrew/opt/lld/bin/ld.lld}
FISSION=${FISSION:-}   # path to fission_cli, or empty to skip
mkdir -p "$W/src"; cp "$HERE/probe-mini.c" "$W/src/mini.c"
# "static" variant: helper functions get internal linkage (calls inside one section need no relocation)
sed 's/^__attribute__((noinline)) \(int\|usz\) \(add\|sub\|mul\|dvd\|str_len\|check\|name_len\|tail_add\)/static __attribute__((noinline)) \1 \2/; s/^__attribute__((noreturn, noinline)) void die/static __attribute__((noreturn, noinline)) void die/' "$W/src/mini.c" > "$W/src/mini_static.c"
build() { # arch variant src extra-cflags picflag link-flags...
  arch=$1; var=$2; src=$3; cf=$4; pic=$5; shift 5; out=$W/$arch-O2-$var; mkdir -p "$out"
  case $arch in
    x86_64) T="--target=x86_64-linux-gnu";; i686) T="--target=i686-linux-gnu";;
    aarch64) T="--target=aarch64-linux-gnu";;
    armv7) T="--target=armv7a-linux-gnueabihf -mthumb -mcpu=cortex-a15 -mfpu=vfpv3-d16 -mfloat-abi=hard";;
  esac
  # -g -fno-builtin -O2 mirror build/fbcc.py's BASE and an M1 optimisation level; the rest makes it freestanding
  $LLVM/clang $T -O2 -g -fno-builtin -ffreestanding $pic -fno-stack-protector -fno-asynchronous-unwind-tables -std=gnu17 $cf -c "$src" -o "$out/mini.o"
  $LLD -static -nostdlib -e _start "$@" "$out/mini.o" -o "$out/mini.elf"
}
for a in x86_64 i686 aarch64 armv7; do
  build $a plain  "$W/src/mini.c" "" -fno-pic
  build $a reloc  "$W/src/mini.c" "" -fno-pic --emit-relocs
  build $a static "$W/src/mini_static.c" "" -fno-pic --emit-relocs
  build $a pie    "$W/src/mini.c" "" -fPIE --emit-relocs -pie
  build $a fsec   "$W/src/mini_static.c" "-ffunction-sections" -fno-pic --emit-relocs
  build $a jts    "$W/src/mini.c" "-mllvm -emit-jump-table-sizes-section" -fno-pic --emit-relocs
done
echo "== .text identical with and without --emit-relocs (bytes of .text):"
for a in x86_64 i686 aarch64 armv7; do
  $LLVM/llvm-objcopy -O binary --only-section=.text "$W/$a-O2-plain/mini.elf" "$W/t1"; $LLVM/llvm-objcopy -O binary --only-section=.text "$W/$a-O2-reloc/mini.elf" "$W/t2"
  cmp -s "$W/t1" "$W/t2" && echo "$a identical $(wc -c < "$W/t1")" || echo "$a DIFFERS"
done; rm -f "$W/t1" "$W/t2"
echo "== truth vs objdump audit"
for v in reloc static pie fsec; do for a in x86_64 i686 aarch64 armv7; do e=$W/$a-O2-$v
  echo "-- $a $v: objdump-audit edges $(python3 "$HERE/probe_audit_objdump.py" "$e/mini.elf")"
  python3 "$HERE/probe_truth.py" "$e/mini.elf" --json "$e/truth.json" | sed -n 2,6p; done; done
echo "== tools (stripped input)"
for a in x86_64 i686 aarch64 armv7; do e=$W/$a-O2-reloc; $LLVM/llvm-strip --strip-all -o "$e/mini.stripped" "$e/mini.elf"
  echo "-- $a"
  if [ -n "$FISSION" ]; then
    "$FISSION" callgraph "$e/mini.stripped" --json > "$e/fis_cg.json" 2>/dev/null
    "$FISSION" xrefs "$e/mini.stripped" --json > "$e/fis_xr.json" 2>/dev/null
    python3 "$HERE/probe_score.py" "$e/truth.json" "$e/mini.elf" fission "$e/fis_cg.json"
    python3 "$HERE/probe_xref_score.py" "$e/truth.json" "$e/mini.elf" fission "$e/fis_xr.json"
  fi
  if command -v r2 >/dev/null; then
    python3 - "$e" <<'PY'
import subprocess, json, sys
e = sys.argv[1]
def r2(cmd): return json.loads(subprocess.run(["r2", "-q", "-e", "scr.color=0", "-c", cmd, f"{e}/mini.stripped"], capture_output=True, text=True).stdout or "null")
json.dump({"aflj": r2("aaa;aflj"), "agCj": r2("aaa;agCj")}, open(f"{e}/r2_cg.json", "w"))
PY
    r2 -q -e scr.color=0 -c 'aaa;axfj@@F' "$e/mini.stripped" 2>/dev/null > "$e/r2_xr.json"
    python3 "$HERE/probe_score.py" "$e/truth.json" "$e/mini.elf" r2 "$e/r2_cg.json"
    python3 "$HERE/probe_xref_score.py" "$e/truth.json" "$e/mini.elf" r2 "$e/r2_xr.json"
  fi
done
echo "== jump tables: r2 case flags per switch vs truth"
for a in x86_64 i686; do e=$W/$a-O2-reloc
  r2 -q -e scr.color=0 -c 'aaa;fj' "$e/mini.stripped" 2>/dev/null | python3 -c "
import sys,json,re,collections
g=collections.defaultdict(set)
for f in json.load(sys.stdin):
    m=re.match(r'case\.(0x[0-9a-f]+)\.',f['name'])
    if m: g[m.group(1)].add(f.get('addr',f.get('offset')))
print('$a r2 case flags per jump:',{k:len(v) for k,v in sorted(g.items())})"
done
