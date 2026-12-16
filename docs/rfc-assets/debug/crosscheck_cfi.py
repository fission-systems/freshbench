#!/usr/bin/env python3
"""Cross-check pyelftools' decoded CFA rows against llvm-dwarfdump's unwind rows (two independent decoders).
usage: crosscheck_cfi.py <elf> eh_frame|debug_frame"""
import os, sys, re, subprocess
from elftools.elf.elffile import ELFFile
from elftools.dwarf.callframe import FDE
elf, src = sys.argv[1], sys.argv[2]
f = ELFFile(open(elf, "rb")); arm = f["e_machine"] == "EM_ARM"
dw = f.get_dwarf_info(relocate_dwarf_sections=False)
ents = dw.EH_CFI_entries() if src == "eh_frame" else dw.CFI_entries()
py = {}
for e in ents:
    if not isinstance(e, FDE): continue
    for r in e.get_decoded().table:
        c = r["cfa"]
        if c.expr is None: py[r["pc"] & (~1 if arm else ~0)] = (c.reg, c.offset)
txt = subprocess.run([os.path.join(os.environ.get("LLVM_BIN", ""), "llvm-dwarfdump"), "--" + src.replace("_", "-"), elf], capture_output=True, text=True).stdout
REG = {"RSP": 7, "RBP": 6, "ESP": 4, "EBP": 5, "ECX": 1, "WSP": 31, "W29": 29, "SP": None}
ll = {}
for m in re.finditer(r"^\s+0x([0-9a-f]+): CFA=([A-Z0-9]+)([+-]\d+)?", txt, re.M):
    pc = int(m.group(1), 16); reg = m.group(2); off = int(m.group(3) or 0)
    if reg in REG and REG[reg] is not None: r = REG[reg]
    elif reg.startswith(("R", "W", "X")) and reg[1:].isdigit(): r = int(reg[1:])
    elif reg == "SP": r = 13 if arm else 31
    else: r = reg
    ll[pc] = (r, off)
common = set(py) & set(ll)
diff = [hex(p) for p in sorted(common) if py[p] != ll[p]]
print(elf.split("/")[-2], src, "rows py", len(py), "llvm", len(ll), "common", len(common), "differ", len(diff), diff[:5],
      "only_py", len(set(py) - set(ll)), "only_llvm", len(set(ll) - set(py)))
