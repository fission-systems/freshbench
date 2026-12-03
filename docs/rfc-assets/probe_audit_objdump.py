#!/usr/bin/env python3
"""Audit only (NOT truth): count direct call/tail-jump edges decoded by llvm-objdump, to measure how complete relocation/DWARF truth is."""
import re, subprocess, sys
elf = sys.argv[1]
txt = subprocess.run(["/opt/homebrew/opt/llvm/bin/llvm-objdump", "-d", "--no-show-raw-insn", elf], capture_output=True, text=True).stdout
cur = None; edges = set()
for l in txt.splitlines():
    l = l.split("@")[0].rstrip()
    m = re.match(r"^[0-9a-f]+ <(.+)>:$", l)
    if m: cur = m.group(1); continue
    m = re.match(r"^\s+[0-9a-f]+:\s+(call\w*|bl|blx|jmp\w*|b|b\.w)\s+0x[0-9a-f]+ <([^+>]+)>$", l)
    if m and cur and m.group(2) != cur: edges.add((cur, m.group(2)))
fn = {c for c, _ in edges} | {t for _, t in edges}
print(len(edges))
