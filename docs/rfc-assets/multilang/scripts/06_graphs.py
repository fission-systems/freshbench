#!/usr/bin/env python3
"""Build source-side graphs.json (FreshBench Graph shape) per language, joined to DWARF functions.
  cpp : tree-sitter-cpp + freshbench cfg::build (dwprobe src-cpp), joined by decl_line in [start, body_start]
  rust: rustc MIR (--emit=mir), unwind/cleanup edges dropped, chains merged, diverging calls -> EXIT; DWARF -> tree-sitter-rust fn item -> MIR by (impl line, name)
  go  : go/ast + x/tools/go/cfg (goprobe src), joined by qualified name
usage: 06_graphs.py cpp|rust|go <dw.json> <out graphs.json> [more args]"""
import json, os, re, sys, collections
PANIC_ARMS = os.environ.get("MIR_PANIC_ARMS") == "1"   # add the implicit panic arm of `assert` terminators as an edge to EXIT
lang, dw, out = sys.argv[1:4]
rows = json.load(open(dw))["rows"]
graphs = []; stats = collections.Counter()

def finish(adj, entry, exits_extra=()):
    exits = set(exits_extra)
    """adj: {node: set(succ)} -> FreshBench-shaped graph: reachable, chains merged, one EXIT."""
    reach = {entry}; st = [entry]
    while st:
        a = st.pop()
        for t in adj.get(a, ()):
            if t in adj and t not in reach: reach.add(t); st.append(t)
    adj = {a: {t for t in adj[a] if t in reach} for a in reach}
    changed = True
    while changed:
        changed = False
        preds = collections.Counter(t for a in adj for t in adj[a])
        for a in list(adj):
            if a in adj and len(adj[a]) == 1 and a not in exits:
                (b,) = adj[a]
                if b != a and b != entry and preds[b] == 1 and b in adj:
                    adj[a] = adj[b]; del adj[b]; changed = True
                    if b in exits: exits.add(a)
                    break
    order = sorted(adj, key=lambda x: (x != entry, str(x)))
    idx = {a: i for i, a in enumerate(order)}; ex = len(order)
    labels = ["Entry"] + ["Block"] * (len(order) - 1) + ["Exit"]
    edges = set()
    for a in order:
        if not adj[a] or a in exits: edges.add((idx[a], ex))
        for t in adj[a]: edges.add((idx[a], idx[t]))
    return labels, sorted(edges)

if lang == "cpp":
    src = json.load(open(sys.argv[4]))["functions"]
    for r in rows:
        if not r["decl_file"].endswith(sys.argv[5]): continue
        stats["dwarf_primary"] += 1
        c = [f for f in src if f["start"] <= r["decl_line"] <= (f["body_start"] or f["end"]) and f["graph"]]
        if len(c) != 1: stats["no_source_match" if not c else "ambiguous"] += 1; continue
        g = c[0]["graph"]; stats["source_graph"] += 1
        graphs.append(dict(entry=r["entry"], name=r["qual"], labels=g["labels"], edges=g["edges"]))
elif lang == "go":
    src = json.load(open(sys.argv[4]))["functions"]
    prefix = sys.argv[5]
    byname = collections.defaultdict(list)
    for f in src: byname[f["Name"].replace("(*", "").replace(")", "")].append(f)
    for r in rows:
        if not r["name"].startswith(prefix): continue
        stats["dwarf_pkg"] += 1
        n = r["name"][len(prefix):]
        c = byname.get(n)
        if not c: stats["no_source_match(init/wrapper/autogen/inlined-closure)"] += 1; continue
        f = c[0]; stats["source_graph"] += 1
        graphs.append(dict(entry=r["entry"], name=n, labels=f["Graph"]["Labels"], edges=f["Graph"]["Edges"]))
elif lang == "rust":
    srcj = json.load(open(sys.argv[4]))["functions"]; mir = open(sys.argv[5]).read()
    bodies = {m.group(1): m.group(3) for m in re.finditer(r"^fn (.+?)\((.*?)\)(?: -> .*?)? \{\n(.*?)^\}\n", mir, re.S | re.M)}
    def mir_graph(body):
        blocks = re.findall(r"^\s+(bb\d+)( \(cleanup\))?: \{\n(.*?)^\s+\}\n", body, re.S | re.M)
        live = {b[0] for b in blocks if not b[1]}; adj = {}; panics = set()
        for name, cl, bb in blocks:
            if cl: continue
            last = bb.strip().splitlines()[-1] if bb.strip() else ""
            last = re.sub(r"unwind: bb\d+", "", last)
            adj[name] = {t for t in re.findall(r"bb\d+", last) if t in live}
            if PANIC_ARMS and "assert(" in last: panics.add(name)
        return finish(adj, "bb0", panics)
    idx = {}
    for p, b in bodies.items():
        if re.search(r"::\{closure#\d+\}", p): continue
        m = re.match(r"^(?:(.*?)::)?<impl at (src/[^:]+):(\d+):\d+: \d+:\d+>::(.+)$", p)
        key = (("", (m.group(2), int(m.group(3))), m.group(4).split("::")[0]) if m else ("", None, p.split("::")[-1]))
        idx.setdefault(key, p)
    for r in rows:
        if not r["decl_file"].startswith("src/"): continue
        stats["dwarf_project_src"] += 1
        c = [f for f in srcj if f["file"].endswith(r["decl_file"]) and f["start"] <= r["decl_line"] <= f["end"] and f["has_body"]]
        c.sort(key=lambda f: f["end"] - f["start"])
        if not c: stats["no_source_fn_item(macro/derive-generated)"] += 1; continue
        f = c[0]; stats["source_fn_item"] += 1
        key = ("", (r["decl_file"], f["impl_line"]) if f["impl_line"] else None, f["name"])
        p = idx.get(key)
        if not p: stats["no_mir_body"] += 1; continue
        labels, edges = mir_graph(bodies[p]); stats["source_graph"] += 1
        graphs.append(dict(entry=r["entry"], name=r["qual"], labels=labels, edges=edges, mir=p[:80]))
dedup = {}
for g in graphs: dedup.setdefault(g["entry"], g)
json.dump(list(dedup.values()), open(out, "w"))
print(json.dumps(dict(lang=lang, stats=dict(stats), graphs=len(dedup))))
