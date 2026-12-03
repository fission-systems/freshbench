#!/usr/bin/env python3
"""Summarise the probe outputs in out/ into the numbers the RFC quotes."""
import json, collections, statistics as st
O = "/tmp/fbwork/langprobe/out/"
L = lambda n: json.load(open(O + n))
res = {}
def cls(r, kind):
    f = r["decl_file"]
    if kind == "cpp":
        return "project_cpp" if f.endswith("tinyxml2.cpp") else "project_header" if "tinyxml2" in f else "system_header"
    if kind == "rs":
        return "project_src" if f.startswith("src/") else "std_or_dependency"
    return "project_pkg" if r["name"].startswith("github.com/tidwall/gjson.") else "go_std_or_runtime"
for tag, kind in [("cpp-O0", "cpp"), ("cpp-O2", "cpp"), ("rs-O0", "rs"), ("rs-O3", "rs"), ("go-O0", "go"), ("go-def", "go")]:
    d = L(f"dw-{tag}.json"); rows = d["rows"]; s = d["summary"]
    c = collections.Counter(cls(r, kind) for r in rows)
    proj = [r for r in rows if cls(r, kind).startswith("project") and cls(r, kind) != "project_header"] if kind == "cpp" else [r for r in rows if cls(r, kind).startswith("project")]
    sites = collections.Counter((r["decl_file"], r["decl_line"]) for r in proj if r["decl_file"])
    pn = collections.defaultdict(set)
    for r in proj: pn[r["name"]].add(r["entry"])
    res[tag] = dict(dies_with_code=s["subprograms_with_code"], by_origin=dict(c),
        tombstoned_dropped=s["dropped_not_in_text_section_gc_tombstones"],
        project_dies=len(proj), project_decl_sites=len(sites), project_sites_with_2plus_dies=sum(1 for v in sites.values() if v > 1),
        project_dies_at_multi_sites=sum(v for v in sites.values() if v > 1),
        project_generic_dies=sum(1 for r in proj if r["tparams"] > 0),
        project_plain_names_with_2plus_addresses=sum(1 for v in pn.values() if len(v) > 1),
        project_dies_sharing_plain_name_with_other_addr=sum(len(v) for v in pn.values() if len(v) > 1),
        with_linkage=sum(1 for r in proj if r["linkage"]), mangling_all=s["mangling"])
# C++: how the C-only machinery fares on a C++ TU
res["cpp_c_parser_on_tu"] = L("c-on-cpp.json")
j = L("joern-cpp.json"); jn = collections.Counter(f["name"] for f in j["functions"])
d = L("dw-cpp-O0.json")["rows"]; prim = [r for r in d if r["decl_file"].endswith("tinyxml2.cpp")]
uniq = sum(1 for r in prim if jn.get(r["name"], 0) == 1); none = sum(1 for r in prim if jn.get(r["name"], 0) == 0); amb = sum(1 for r in prim if jn.get(r["name"], 0) > 1)
fn_ = collections.Counter(f["fullname"] for f in j["functions"])
res["cpp_rust_joern_cpp_mode"] = dict(functions=j["n"], distinct_names=j["distinct_names"], distinct_fullnames=len(fn_), fullnames_defined_twice=sum(1 for v in fn_.values() if v > 1), c_mode_functions=L("joern-c-on-cpp.json")["n"],
    dwarf_primary=len(prim), joern_name_unique=uniq, joern_name_ambiguous=amb, joern_name_absent=none)
sc = L("src-cpp.json"); f = sc["functions"]
res["cpp_tree_sitter_cpp"] = dict(function_definitions=len(f), with_error_nodes=sum(1 for x in f if x["err"]),
    functions_containing=dict(collections.Counter(k for x in f for k in x["unhandled"])), file_error_nodes=sc["error_nodes"])
res["micro_grammar_divergence"] = L("micro.json")
fo = L("fission-cpp-O0.json"); res["cpp_c_only_scorer_outcomes_O0"] = fo.get("scoring_outcomes")
for tag in ("cpp-O0", "cpp-O2", "rs-O0", "rs-O3", "go-O0", "go-def"):
    g = L(f"ged-{tag}.json"); sc = [r for r in g if r["status"] == "scored"]; v = [r["ged"] for r in sc]
    gr = L(f"graphs-{tag}.json")
    res["ged_" + tag] = dict(rows=len(g), status=dict(collections.Counter(r["status"] for r in g)), scored=len(sc),
        mean=round(st.mean(v), 2), median=st.median(v), perfect=sum(1 for x in v if x == 0), exact=sum(r["exact"] for r in sc),
        mean_src_nodes=round(st.mean(r["src_nodes"] for r in sc), 1), mean_out_nodes=round(st.mean(r["out_nodes"] for r in sc), 1),
        mean_normalised=round(st.mean(r["ged"] / (r["src_nodes"] + r["src_edges"]) for r in sc), 3))
for t, p in [("go-O0.sw", "pcln-go-O0.sw.json"), ("go-def.sw", "pcln-go-def.sw.json")]:
    q = L(p); res["gostrip_" + t] = {k: q[k] for k in q if k != "names"}
res["mir_O0"] = {k: v for k, v in L("mir-O0.json").items() if k not in ("mir_only_examples", "unmatched_examples")}
res["mir_O3"] = {k: v for k, v in L("mir-O3.json").items() if k not in ("mir_only_examples", "unmatched_examples")}
sg = L("src-go.json"); fs = sg["functions"]
res["go_source"] = dict(files=sg["files"], parse_errors=sg["parse_errors"], funcs=len(fs), decl=sum(1 for x in fs if x["Kind"] == "decl"), funclit=sum(1 for x in fs if x["Kind"] == "funclit"),
    defer=sum(1 for x in fs if x["Defer"]), go_stmt=sum(1 for x in fs if x["Go"]), select=sum(1 for x in fs if x["Select"]), panic=sum(1 for x in fs if x["Panic"]), recover=sum(1 for x in fs if x["Recover"]), goto=sum(1 for x in fs if x["Goto"]), range_loops=sum(1 for x in fs if x["Rng"]))
sr = L("src-rust.json")["functions"]
res["rust_source"] = dict(fn_items=len(sr), with_body=sum(1 for x in sr if x["has_body"]), with_try_op=sum(1 for x in sr if x["try_op"]), with_closures=sum(1 for x in sr if x["closures"]), with_panic_macros=sum(1 for x in sr if x["panic_like_macros"]), with_match=sum(1 for x in sr if x["match_arms"]))
json.dump(res, open(O + "report.json", "w"), indent=1)
print(json.dumps(res, indent=1))
