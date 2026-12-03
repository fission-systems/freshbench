#!/usr/bin/env python3
"""Type metric feasibility: DWARF classes (freshbench dwarf::signatures) vs the arguments Fission reports, by ABI position.
Only functions that have a source graph (the rows a corpus would hold)."""
import json, collections, statistics as st
O = "/tmp/fbwork/langprobe/out/"
def cls(ts):
    if not ts: return "unknown"
    k = ts.get("kind"); b = ts.get("bits", 0)
    if k == "int": return f"int{b//8}"
    if k == "float": return f"float{b//8}"
    return {"ptr": "ptr", "pointer": "ptr", "bool": "bool", "array": "array", "struct": "struct"}.get(k, k or "unknown")
res = {}
for tag in ("cpp-O0", "rs-O0", "go-O0"):
    sig = json.load(open(O + f"sigs-{tag}.json")); raw = json.load(open(O + f"fission-{tag}.json.raw"))
    rows = json.load(open(O + f"graphs-{tag}.json"))
    n = ar = full = chk = 0; dparams = []; fargs = []; dc = collections.Counter(); mism = collections.Counter()
    for r in rows:
        s = sig.get(str(r["entry"])); f = raw.get(str(r["entry"]))
        if not s or not f: continue
        n += 1
        args = sorted([v for v in f["vars"] if v[0] == "arg"], key=lambda v: v[1] if v[1] is not None else 99)
        dp = s["params"]; dparams.append(len(dp)); fargs.append(len(args))
        for c in dp: dc[c] += 1
        if s["checkable"]: chk += 1
        if len(dp) == len(args):
            ar += 1
            fc = [cls(v[2]) for v in args]
            if fc == dp: full += 1
            else:
                for a, b in zip(dp, fc):
                    if a != b: mism[f"{a}->{b}"] += 1
    res[tag] = dict(functions=n, type_checkable=chk, arity_equal=ar, arity_and_classes_equal=full,
        mean_dwarf_params=round(st.mean(dparams), 2), mean_fission_args=round(st.mean(fargs), 2),
        dwarf_param_classes=dict(dc.most_common(8)), top_class_mismatches=dict(mism.most_common(6)))
print(json.dumps(res, indent=1)); json.dump(res, open(O + "types.json", "w"), indent=1)
