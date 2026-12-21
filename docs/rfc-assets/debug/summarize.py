#!/usr/bin/env python3
"""Aggregate truth/*.json (from analyze.py) into the T1/T2/T3 tables. usage: summarize.py <truth dir> [exe|so]"""
import sys, json, glob, os, collections, statistics

d = sys.argv[1]; kind = sys.argv[2] if len(sys.argv) > 2 else "exe"
opts = sys.argv[3].split(",") if len(sys.argv) > 3 else ["O0", "O1", "O2", "O3", "Os"]
rows = []
for cc in ("gcc", "clang"):
    for a in ("x86_64", "i686", "aarch64", "armv7"):
        for o in opts:
            p = f"{d}/{cc}-{a}-{o}.{kind}.json"
            if os.path.exists(p): rows.append((cc, a, o, json.load(open(p))))


def pct(n, t): return f"{100 * n / t:.0f}%" if t else "-"


print(f"### T1 ({kind}) CFI per configuration: user (dbg.c) functions only")
print("| cc | arch | opt | CFI used | fns | fully covered | entry CFA=SP | call sites (RA-1) | CFA=FP at call sites | bytes CFA=FP | fns using FP-CFA | dwarf call sites |")
print("|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|")
for cc, a, o, r in rows:
    T = r["T1"]; fns = [f for f in r["functions"] if f["has_dwarf"] and f["size"]]
    src = T["cfi_source_used"]
    full = sum(1 for f in fns if f[src.replace("eh_frame", "eh_frame_bytes").replace("debug_frame", "debug_frame_bytes")] == f["size"])
    e = T["entry_pcs"]; c = T["call_site_ra_minus_1"]; nc = sum(c.values())
    b = T["bytes_by_cfa_reg"]; tb = sum(b.values())
    print(f"| {cc} | {a} | {o} | {src} | {len(fns)} | {full} | {e.get('SP', 0)}/{sum(e.values())} | {nc} | {c.get('FP', 0)} ({pct(c.get('FP', 0), nc)}) | {pct(b.get('FP', 0), tb)} | {T['functions_with_fp_cfa']} | {T['dwarf_call_sites']} |")

print(f"\n### T1 ({kind}) RA / callee-saved rules at call sites (CFA-relative), distinct rule strings")
for cc, a, o, r in rows:
    if o not in ("O0", "O2"): continue
    print(f"- {cc} {a} {o}: {r['T1']['reg_rules_at_call_sites']}")

print(f"\n### T2 ({kind}) variables in dbg.c subprograms (out-of-line; inlined copies listed separately)")
print("| cc | arch | opt | frame_base | params | locals | inl vars | any location | single expr | loc list | no location | const_value | mean list coverage | reg | fbreg | breg | entry_value | implicit/stack_value | piece | addr |")
print("|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
for cc, a, o, r in rows:
    T = r["T2"]; v = T["variables"]
    own = [x for x in v if not x["kind"].startswith("inl_")]; inl = [x for x in v if x["kind"].startswith("inl_")]
    anyloc = [x for x in own if x.get("loc") in ("single", "list")]
    single = sum(1 for x in own if x.get("loc") == "single"); lst = [x for x in own if x.get("loc") == "list"]
    noloc = sum(1 for x in own if x.get("loc") == "none"); cv = sum(1 for x in own if x.get("loc") == "const_value")
    cov = statistics.mean(x["coverage"] for x in lst) if lst else None
    cls = collections.Counter()
    for x in own:
        if x.get("loc") == "single":
            from analyze import loc_class
            cls[loc_class(x["ops"])] += 1
        elif x.get("loc") == "list":
            for c in x["classes"]: cls[c] += 1
    fb = ",".join(f"{k.replace('DW_OP_', '')}x{n}" for k, n in sorted(T["frame_base"].items()))
    np_ = sum(1 for x in own if x["kind"] == "param"); nl = len(own) - np_
    print(f"| {cc} | {a} | {o} | {fb} | {np_} | {nl} | {len(inl)} | {len(anyloc)}/{len(own)} | {single} | {len(lst)} | {noloc} | {cv} | {'-' if cov is None else f'{cov:.2f}'} | {cls['reg']} | {cls['fbreg']} | {cls['breg']} | {cls['entry_value']} | {cls['implicit']} | {cls['piece']} | {cls['addr']} |")

print(f"\n### T3 ({kind}) prologue_end per user function")
print("| cc | arch | opt | fns | 0 PE | 1 PE | >1 PE | PE at low_pc | PE == first other-line addr | PE offsets (bytes) |")
print("|---|---|---|---:|---:|---:|---:|---:|---:|---|")
for cc, a, o, r in rows:
    t = r["T3"]; n = len(t)
    z = sum(1 for x in t if x["n_prologue_end"] == 0); one = sum(1 for x in t if x["n_prologue_end"] == 1); many = n - z - one
    at = sum(1 for x in t if x["pe_at_entry"]); eq = sum(1 for x in t if x["first_pe_off"] is not None and x["first_pe_off"] == x["second_line_off"])
    offs = sorted(x["first_pe_off"] for x in t if x["first_pe_off"] is not None)
    print(f"| {cc} | {a} | {o} | {n} | {z} | {one} | {many} | {at} | {eq} | {offs} |")
