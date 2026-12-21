#!/usr/bin/env python3
"""Evidence only (not truth): is the CFI asynchronous-precise at returns? Uses llvm-objdump to find
return instructions inside dbg.c functions, then checks the CFI row there: CFA must be SP + (entry
CFA offset) for ret/bx lr, and SP + 4*n for ARM pop {..., pc} with n registers.
usage: epilogue_check.py <truth.json> <elf>"""
import os, sys, json, re, subprocess, collections
sys.path.insert(0, __import__("os").path.dirname(__file__))
from elftools.elf.elffile import ELFFile
from elftools.dwarf.callframe import FDE

tj = json.load(open(sys.argv[1])); elf = sys.argv[2]
arch = tj["arch"]; arm = arch == "armv7"
clr = (lambda a: a & ~1) if arm else (lambda a: a)
SP = {"x86_64": 7, "i686": 4, "aarch64": 31, "armv7": 13}[arch]
ENTRY = {"x86_64": 8, "i686": 4, "aarch64": 0, "armv7": 0}[arch]
f = ELFFile(open(elf, "rb")); dw = f.get_dwarf_info(relocate_dwarf_sections=False)
src = tj["T1"]["cfi_source_used"]
ents = dw.EH_CFI_entries() if src == "eh_frame" else dw.CFI_entries()
fdes = [(clr(e.header["initial_location"]), clr(e.header["initial_location"]) + e.header["address_range"], e.get_decoded().table)
        for e in ents if isinstance(e, FDE)]
fns = [(int(x["addr"], 16), int(x["addr"], 16) + x["size"], x["name"]) for x in tj["functions"] if x["has_dwarf"] and x["size"]]
dis = subprocess.run([os.path.join(os.environ.get("LLVM_BIN", ""), "llvm-objdump"), "-d", "--no-show-raw-insn", elf], capture_output=True, text=True).stdout
res = collections.Counter(); bad = []
for line in dis.splitlines():
    m = re.match(r"\s*([0-9a-f]+):\s+(\S+)\s*(.*)", line)
    if not m: continue
    a = int(m.group(1), 16); mn = m.group(2); ops = m.group(3)
    fn = next((n for lo, hi, n in fns if lo <= a < hi), None)
    if fn is None: continue
    want = None
    if mn in ("ret", "retq", "retl"): want = ENTRY
    elif arm and mn == "bx" and ops.startswith("lr"): want = 0
    elif arm and mn.startswith("pop") and "pc" in ops: want = 4 * len(ops.split("{")[1].split("}")[0].split(","))
    elif arm and mn.startswith("ldm") and "pc" in ops and "sp!" in ops: want = 4 * len(ops.split("{")[1].split("}")[0].split(","))
    if want is None: continue
    fd = next((t for lo, hi, t in fdes if lo <= a < hi), None)
    if fd is None: res["no_fde"] += 1; continue
    row = None
    for r in fd:
        if clr(r["pc"]) <= a: row = r
    c = row["cfa"]
    ok = c.expr is None and c.reg == SP and c.offset == want
    res["ok" if ok else "mismatch"] += 1
    if not ok: bad.append(f"{fn}@{a:#x} {mn} {ops[:30]} cfa=r{c.reg}+{c.offset} want SP+{want}")
print(sys.argv[2].split("/")[-2], src, dict(res), bad[:4])
