#!/usr/bin/env python3
"""Join tree-sitter-rust function items (dwprobe src-rust) with rustc MIR text (--emit=mir).
usage: 04_rust_mir.py out/src-rust.json work/semver-O0.mir"""
import json, re, sys, statistics, collections
src = json.load(open(sys.argv[1]))["functions"]
text = open(sys.argv[2]).read()
# split MIR into fn bodies
bodies = {}
for m in re.finditer(r"^fn (.+?)\((.*?)\)(?: -> .*?)? \{\n(.*?)^\}\n", text, re.S | re.M):
    bodies[m.group(1)] = m.group(3)
def cfg(body):
    blocks = re.findall(r"^\s+(bb\d+)( \(cleanup\))?: \{\n(.*?)^\s+\}\n", body, re.S | re.M)
    n = len(blocks); cleanup = sum(1 for b in blocks if b[1])
    edges = set()
    kinds = collections.Counter()
    for name, _, bb in blocks:
        last = bb.strip().splitlines()[-1] if bb.strip() else ""
        for t in re.findall(r"bb\d+", last): edges.add((name, t))
        if "assert(" in last: kinds["assert"] += 1
        if "switchInt" in last: kinds["switchInt"] += 1
        if "drop(" in last: kinds["drop"] += 1
        if "unwind: bb" in last or "unwind continue" in last: kinds["call_w_unwind"] += 1
        if "unreachable" in last: kinds["unreachable"] += 1
    return n, cleanup, len(edges), kinds
def normalised_blocks(body):
    """Drop cleanup blocks and unwind edges, contract straight-line chains: what a C-style CFG would see."""
    blocks = re.findall(r"^\s+(bb\d+)( \(cleanup\))?: \{\n(.*?)^\s+\}\n", body, re.S | re.M)
    succ, live = {}, {b[0] for b in blocks if not b[1]}
    for name, cl, bb in blocks:
        if cl: continue
        last = bb.strip().splitlines()[-1] if bb.strip() else ""
        last = re.sub(r"unwind: bb\d+", "", last)
        succ[name] = [t for t in dict.fromkeys(re.findall(r"bb\d+", last)) if t in live]
    preds = collections.Counter(t for v in succ.values() for t in v)
    # a block is merged into its predecessor when that predecessor has one successor and it has one predecessor
    merged = sum(1 for a, v in succ.items() if len(v) == 1 and preds[v[0]] == 1 and v[0] != a)
    return len(succ) - merged
def parse_name(p):
    closure = bool(re.search(r"::\{closure#\d+\}", p))
    m = re.match(r"^(?:(.*?)::)?<impl at (src/[^:]+):(\d+):\d+: \d+:\d+>::(.+)$", p)
    if m:
        return dict(mod=m.group(1), impl=(m.group(2), int(m.group(3))), name=m.group(4).split("::")[0], closure=closure)
    parts = p.split("::")
    return dict(mod="::".join(parts[:-1]), impl=None, name=parts[-1], closure=closure)
mir = []
for p, b in bodies.items():
    nm = parse_name(p)
    n, c, e, k = cfg(b)
    mir.append(dict(path=p, **nm, norm=normalised_blocks(b), blocks=n, cleanup=c, edges=e, kinds=dict(k)))
tops = [m for m in mir if not m["closure"]]
# source side
fns = [f for f in src if f["has_body"]]
def key_src(f):
    stem = f["file"].split("/")[-1][:-3]
    # MIR prints trimmed def paths (`pad`, not `display::pad`), so a free fn joins on its name
    return ("", ("src/" + f["file"].split("src/")[-1], f["impl_line"]) if f["impl_line"] else None, f["name"])
idx = collections.defaultdict(list)
for m in tops:
    idx[("", m["impl"], m["name"])].append(m)
hit = miss = 0; pairs = []
for f in fns:
    k = key_src(f)
    # trait impl methods: impl lines in MIR point at the `impl` token, same as tree-sitter start row
    c = idx.get(k)
    if c:
        hit += 1; pairs.append((f, c[0]))
    else:
        miss += 1
dec = lambda f: f["if"] + f["match_arms"] + f["loops"] + f["and_or"] + f["try_op"]
rat = [m["blocks"] / (1 + dec(f)) for f, m in pairs]
nrat = [m["norm"] / (1 + dec(f)) for f, m in pairs]
within1 = sum(1 for f, m in pairs if abs(m["norm"] - (1 + dec(f))) <= 1)
tot_blocks = sum(m["blocks"] for _, m in pairs); cleanup = sum(m["cleanup"] for _, m in pairs)
asserts = sum(m["kinds"].get("assert", 0) for _, m in pairs)
mir_only = [m for m in tops if not any(m is p[1] for p in pairs)]
out = dict(mir_file=sys.argv[2], source_fn_items_with_body=len(fns), matched_to_mir_body=hit, unmatched=miss,
           mir_bodies_total=len(mir), mir_closure_bodies=len(mir) - len(tops), mir_toplevel_not_matched_to_source=len(mir_only),
           mir_only_examples=[m["path"][:90] for m in mir_only[:4]],
           matched_blocks_total=tot_blocks, matched_cleanup_blocks=cleanup, matched_assert_terminators=asserts,
           normalised_median_blocks_per_decision_plus1=round(statistics.median(nrat), 2), normalised_p90=round(sorted(nrat)[int(len(nrat) * .9)], 2), normalised_within_1_of_decisions_plus1=within1,
           median_blocks_per_source_decision_plus1=round(statistics.median(rat), 2) if rat else None,
           p90=round(sorted(rat)[int(len(rat) * .9)], 2) if rat else None,
           fns_with_zero_source_decisions=sum(1 for f, _ in pairs if dec(f) == 0),
           of_those_mir_blocks_gt1=sum(1 for f, m in pairs if dec(f) == 0 and m["blocks"] > 1),
           unmatched_examples=[(f["file"].split("/")[-1], f["name"], f["impl_line"]) for f in fns if key_src(f) not in idx][:6])
print(json.dumps(out, indent=1))
