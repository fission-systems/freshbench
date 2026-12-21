#!/bin/sh
# L0 debugger-track probe driver. Static only: nothing built is executed.
# Builds inside the pinned M1 cross image (GCC 16.2.0, Clang 23.1.6, GNU ld 2.44) with the corpus
# wrappers fbcc-gcc/fbcc-clang, then extracts truth on the host (pyelftools 0.33, Homebrew LLVM 22.1.8 tools).
set -eu; cd "$(dirname "$0")"
IMG=ghcr.io/fission-systems/freshbench-build-cross@sha256:83f041f7a522f4012b7fe756a22c26000a424791a29ebac9dcf0af3df3ec3407
docker run --rm --platform linux/amd64 --network none -v "$PWD":/w $IMG bash /w/build_in_image.sh
docker run --rm --platform linux/amd64 --network none -v "$PWD":/w $IMG bash /w/build_unwind_variant.sh
mkdir -p truth
: > crosscheck_cfi.txt; : > t2_cfa.jsonl
for d in out/*-O?; do n=$(basename $d)
  python3 analyze.py $d/dbg.exe --json truth/$n.exe.json > truth/$n.exe.txt
  python3 analyze.py $d/libdbg.so --json truth/$n.so.json > truth/$n.so.txt; done
python3 summarize.py truth exe > summary_exe.md; python3 summarize.py truth so > summary_so.md
for d in out/*-O0 out/*-O2; do case $d in *armv7*) s=debug_frame;; *) s=eh_frame;; esac
  python3 epilogue_check.py truth/$(basename $d).exe.json $d/dbg.exe
  python3 crosscheck_cfi.py $d/dbg.exe $s >> crosscheck_cfi.txt
  python3 t2_cfa.py $d/dbg.exe $s >> t2_cfa.jsonl; done > epilogue_check.txt
