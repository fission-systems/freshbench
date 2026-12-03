#!/usr/bin/env python3
"""RFC probe: score a tool's call-graph / xref output against probe_truth.py's truth (function-level, address keyed).
usage: probe_score.py <truth.json> <elf-unstripped> <tool: fission|r2> <tool-output-json> [<tool-xref-json>]
Both tools see only the STRIPPED binary; the unstripped ELF is used only to map addresses to true functions."""
import sys, json, bisect
from elftools.elf.elffile import ELFFile
t = json.load(open(sys.argv[1])); elf = ELFFile(open(sys.argv[2], "rb")); tool = sys.argv[3]
arm = elf["e_machine"] == "EM_ARM"; clr = (lambda a: a & ~1) if arm else (lambda a: a)
fn = sorted((clr(s["st_value"]), clr(s["st_value"]) + s["st_size"]) for s in elf.get_section_by_name(".symtab").iter_symbols()
            if s["st_info"]["type"] == "STT_FUNC" and s["st_size"] > 0)
starts = [a for a, _ in fn]
def contain(a):
    i = bisect.bisect_right(starts, clr(a)) - 1
    return starts[i] if i >= 0 and clr(a) < fn[i][1] else None
truth = {(a, b) for a, b in t["call_edge_addrs"]}
d = json.load(open(sys.argv[4]))
edges = set(); unmapped = 0
if tool == "fission":
    for e in d["edges"]:
        c = contain(e["caller_addr"])
        if c is None: unmapped += 1; continue
        edges.add((c, clr(e["callee_addr"])))
elif tool == "r2":   # {"aflj": [...], "agCj": [...]}
    n2a = {f["name"]: f["addr"] for f in d["aflj"]}
    for f in d["agCj"]:
        a = n2a.get(f["name"])
        if a is None: unmapped += 1; continue
        c = contain(a)
        if c is None: unmapped += 1; continue
        for i in f["imports"]:
            ia = n2a.get(i)
            edges.add((c, clr(ia)) if ia is not None else (c, -1))
tp = len(edges & truth)
print(f"{tool} call edges: truth {len(truth)}  tool {len(edges)}  matched {tp}  recall {tp/len(truth):.3f}  precision {tp/max(1,len(edges)):.3f}  (caller not in a true function: {unmapped})")
