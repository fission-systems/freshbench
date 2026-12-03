#!/usr/bin/env python3
"""Run fission_cli (an already-built quick-release binary) on a stripped probe binary for a list of
DWARF functions, then score the printed C with FreshBench's C-only scorer where a source TU exists.
usage: 05_fission.py <fission_cli> <stripped-binary> <dw.json> <file-substr> <out.json> [tu.ii]"""
import json, subprocess, sys, tempfile, os, collections
cli, binary, dw, substr, out = sys.argv[1:6]
tu = sys.argv[6] if len(sys.argv) > 6 else None
rows = [r for r in json.load(open(dw))["rows"] if substr in r["decl_file"]]
addrs = sorted({r["entry"] for r in rows})
with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False) as f:
    f.write("\n".join(hex(a) for a in addrs) + "\n")
cmd = [cli, "--no-db", "decomp", binary, "--json", "--no-header", "--no-warnings", "--addresses-file", f.name, "--timeout-ms", "20000"]
env = dict(os.environ, FISSION_BENCHMARK_NO_CACHE="1")
p = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=900)
res = {"returncode": p.returncode, "stderr_tail": p.stderr[-300:], "requested": len(addrs)}
try:
    v = json.loads(p.stdout)
    items = v if isinstance(v, list) else v.get("functions") or v.get("results") or []
except Exception as e:
    items = []; res["json_error"] = str(e); res["stdout_head"] = p.stdout[:300]
got = {}; varsbyaddr = {}
for it in items:
    a = it.get("address")
    if isinstance(a, str): a = int(a, 16)
    code = it.get("code") or it.get("decompiled") or ""
    got[a] = (code, it.get("error"), it); varsbyaddr[a] = [(v.get("kind"), v.get("arg_index"), v.get("type_shape"), v.get("stack_offset")) for v in it.get("variables", [])]
res["returned"] = len(items); res["with_code"] = sum(1 for c, e, _ in got.values() if c)
res["keys_of_first_item"] = sorted(items[0].keys()) if items else []
json.dump({a: {"code": c, "error": e, "vars": varsbyaddr.get(a, [])} for a, (c, e, _) in got.items()}, open(out + ".raw", "w"))
if tu:
    # score through dwprobe (freshbench::score::score), per function, by the DWARF plain name
    outcomes = collections.Counter(); scored = []; scored_quals = []
    for r in rows:
        c = got.get(r["entry"], ("", None, None))[0]
        if not c: outcomes["no_output"] += 1; continue
        t = tempfile.NamedTemporaryFile("w", suffix=".c", delete=False); t.write(c); t.close()
        q = subprocess.run([os.environ.get("DWPROBE", "/tmp/fbwork/langprobe/target/debug/dwprobe"), "score", tu, t.name, r["name"]], capture_output=True, text=True)
        os.unlink(t.name)
        s = json.loads(q.stdout)
        outcomes["scored" if s["scored"] else s["why"]] += 1
        if s["scored"]: scored.append(s); scored_quals.append(r["qual"])
    res["scoring_outcomes"] = dict(outcomes)
    res["scored_qualified_names_sample"] = scored_quals[:40]
    res["scored_that_are_class_members"] = sum(1 for q in scored_quals if q.count("::") >= 2 or (q.count("::") == 1 and not q.startswith("tinyxml2::") ))
    if scored:
        res["scored_mean_ged"] = round(sum(s["ged"] for s in scored) / len(scored), 2)
        res["scored_perfect"] = sum(1 for s in scored if s["ged"] == 0)
json.dump(res, open(out, "w"), indent=1)
print(json.dumps(res, indent=1))
