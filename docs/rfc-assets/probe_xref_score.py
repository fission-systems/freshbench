#!/usr/bin/env python3
"""RFC probe: function -> data-object cross-reference agreement. usage: probe_xref_score.py <truth.json> <unstripped elf> <fission|r2> <tool json>"""
import sys, json, bisect
from elftools.elf.elffile import ELFFile
t = json.load(open(sys.argv[1])); elf = ELFFile(open(sys.argv[2], "rb")); tool = sys.argv[3]; txt = open(sys.argv[4]).read()
d = json.loads(txt) if tool == "fission" else [r for l in txt.splitlines() if l.startswith("[") for r in json.loads(l)]   # r2: axfj@@F prints one array per function
arm = elf["e_machine"] == "EM_ARM"; clr = (lambda a: a & ~1) if arm else (lambda a: a)
syms = list(elf.get_section_by_name(".symtab").iter_symbols())
fn = sorted((clr(s["st_value"]), clr(s["st_value"]) + s["st_size"]) for s in syms if s["st_info"]["type"] == "STT_FUNC" and s["st_size"] > 0)
objs = sorted((s["st_value"], s["st_value"] + s["st_size"]) for s in syms if s["st_info"]["type"] == "STT_OBJECT" and s["st_size"] > 0)
def find(tab, a):
    i = bisect.bisect_right([x for x, _ in tab], a) - 1
    return tab[i][0] if i >= 0 and a < tab[i][1] else None
raw = [(r["source"]["address"], r["target"]["address"]) for r in d["refs"] if "address" in r["source"] and r["target"].get("address")] if tool == "fission" \
      else [(r["from"], r["to"]) for r in d]
got = set()
for s, g in raw:
    f, o = find(fn, clr(s)), find(objs, g)
    if f is not None and o is not None: got.add((f, o))
truth = {tuple(x) for x in t["xref_addrs"]}
tp = len(got & truth)
print(f"{tool} function->data-object xrefs: truth {len(truth)}  tool(pairs landing in true function and object) {len(got)}  matched {tp}  recall {tp/len(truth):.3f}  precision {tp/max(1,len(got)):.3f}")
