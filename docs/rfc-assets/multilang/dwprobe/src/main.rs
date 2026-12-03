//! Feasibility probes for the multi-language RFC. Scratch code, not part of FreshBench.
//! Subcommands print JSON on stdout; scripts/04_report.py joins and summarises them.
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection};
use serde_json::{json, Value};
use tree_sitter::{Node, Parser};

type R<'a> = EndianSlice<'a, RunTimeEndian>;

fn die(msg: &str) -> ! {
    eprintln!("{msg}");
    std::process::exit(2)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = match a.get(1).map(|s| s.as_str()) {
        Some("dw") => dw(&a[2]),
        Some("src-cpp") => src_cpp(&a[2]),
        Some("src-rust") => src_rust(&a[2..]),
        Some("c-on-cpp") => c_on_cpp(&a[2]),
        Some("joern") => joern(&a[2], &a[3]),
        Some("micro") => micro(),
        Some("src-go-ts") => src_go_ts(&a[2]),
        Some("sigs") => sigs(&a[2]),
        Some("ged") => ged_cmd(&a[2], &a[3]),
        Some("score") => score_cmd(&a[2], &a[3], &a[4]),
        _ => die("usage: dwprobe dw|src-cpp|src-rust|c-on-cpp|joern|micro|score ..."),
    };
    println!("{}", serde_json::to_string(&out).unwrap());
}

// ---------------------------------------------------------------- DWARF

#[derive(Default, Clone)]
struct D {
    tag: u16,
    name: Option<String>,
    linkage: Option<String>,
    parent: Option<usize>,
    refto: Option<usize>,
    decl: Option<(String, u64)>,
    tparams: u32,
    lang: u16,
    cu: usize,
    is_decl: bool,
    inl: bool,
}

fn dw(path: &str) -> Value {
    let data = std::fs::read(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    let sha = {
        use sha2::{Digest, Sha256};
        let h = Sha256::digest(&data);
        h.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let all_subs = freshbench::dwarf::subprograms(&data).unwrap_or_else(|e| die(&format!("dwarf: {e}")));
    let file = object::File::parse(&*data).unwrap();
    // prepare.rs drops a function whose low_pc is not in an executable section (gc-sections tombstone)
    let text_ranges: Vec<(u64, u64)> = file.sections().filter(|s| s.kind() == object::SectionKind::Text).map(|s| (s.address(), s.address() + s.size())).collect();
    let tomb = all_subs.iter().filter(|s| !text_ranges.iter().any(|(a, b)| *a <= s.entry && s.entry < *b)).count();
    let subs: Vec<_> = all_subs.iter().filter(|s| text_ranges.iter().any(|(a, b)| *a <= s.entry && s.entry < *b)).cloned().collect();
    let endian = if file.is_little_endian() { RunTimeEndian::Little } else { RunTimeEndian::Big };
    let load = |id: gimli::SectionId| -> Result<Cow<[u8]>, object::Error> {
        match file.section_by_name(id.name()) {
            Some(s) => s.uncompressed_data(),
            None => Ok(Cow::Borrowed(&[][..])),
        }
    };
    let owned = gimli::DwarfSections::load(load).unwrap();
    let dwarf = owned.borrow(|s| EndianSlice::new(s, endian));
    let mut units = Vec::new();
    let mut hs = dwarf.units();
    while let Some(h) = hs.next().unwrap() {
        units.push(dwarf.unit(h).unwrap());
    }
    let mut dies: HashMap<usize, D> = HashMap::new();
    for (ui, unit) in units.iter().enumerate() {
        let u = unit.unit_ref(&dwarf);
        let mut files: HashMap<u64, String> = HashMap::new();
        let mut lang = 0u16;
        let mut stack: Vec<usize> = Vec::new();
        let mut cur = unit.entries();
        let mut first = true;
        while cur.next_entry().unwrap() {
            let depth = cur.depth();
            let Some(e) = cur.current() else { continue };
            let g = e.offset().to_debug_info_offset(&unit.header).unwrap().0;
            if first {
                first = false;
                if let Some(AttributeValue::Language(l)) = e.attr_value(gimli::DW_AT_language) {
                    lang = l.0;
                }
            }
            stack.truncate(depth.max(0) as usize);
            let parent = stack.last().copied();
            let sattr = |at| -> Option<String> {
                let v = e.attr_value(at)?;
                u.attr_string(v).ok().map(|s| s.to_string_lossy().into_owned())
            };
            let rf = |at| -> Option<usize> {
                match e.attr_value(at)? {
                    AttributeValue::UnitRef(o) => o.to_debug_info_offset(&unit.header).map(|x| x.0),
                    AttributeValue::DebugInfoRef(o) => Some(o.0),
                    _ => None,
                }
            };
            let spec = rf(gimli::DW_AT_specification);
            let orig = rf(gimli::DW_AT_abstract_origin);
            let mut d = D {
                tag: e.tag().0,
                name: sattr(gimli::DW_AT_name),
                linkage: sattr(gimli::DW_AT_linkage_name).or_else(|| sattr(gimli::DW_AT_MIPS_linkage_name)),
                parent,
                refto: spec.or(orig),
                lang,
                cu: ui,
                is_decl: e.attr_value(gimli::DW_AT_declaration).is_some(),
                inl: orig.is_some(),
                ..Default::default()
            };
            if let Some(AttributeValue::FileIndex(fi)) = e.attr_value(gimli::DW_AT_decl_file) {
                let line = match e.attr_value(gimli::DW_AT_decl_line) {
                    Some(AttributeValue::Udata(n)) => n,
                    Some(AttributeValue::Data1(n)) => n as u64,
                    Some(AttributeValue::Data2(n)) => n as u64,
                    Some(AttributeValue::Data4(n)) => n as u64,
                    _ => 0,
                };
                let p = files.entry(fi).or_insert_with(|| {
                    let Some(lp) = u.line_program.as_ref() else { return String::new() };
                    let h = lp.header();
                    let Some(f) = h.file(fi) else { return String::new() };
                    let name = u.attr_string(f.path_name()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let dir = f.directory(h).and_then(|d| u.attr_string(d).ok()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    if name.starts_with('/') || dir.is_empty() { name } else { format!("{dir}/{name}") }
                });
                d.decl = Some((p.clone(), line));
            }
            if matches!(e.tag(), gimli::DW_TAG_template_type_parameter | gimli::DW_TAG_template_value_parameter) {
                if let Some(p) = parent {
                    if let Some(pd) = dies.get_mut(&p) {
                        pd.tparams += 1;
                    }
                }
            }
            dies.insert(g, d);
            stack.push(g);
        }
    }
    let scope_tags = [
        gimli::DW_TAG_namespace.0,
        gimli::DW_TAG_class_type.0,
        gimli::DW_TAG_structure_type.0,
        gimli::DW_TAG_union_type.0,
        gimli::DW_TAG_enumeration_type.0,
    ];
    let qual_of = |off: usize| -> String {
        // follow specification/abstract_origin to the declaring DIE, then its scope chain
        let mut o = off;
        for _ in 0..5 {
            match dies.get(&o).and_then(|d| d.refto) {
                Some(n) if dies.contains_key(&n) => o = n,
                _ => break,
            }
        }
        let mut parts = vec![dies.get(&o).and_then(|d| d.name.clone()).unwrap_or_default()];
        let mut p = dies.get(&o).and_then(|d| d.parent);
        while let Some(pp) = p {
            let Some(pd) = dies.get(&pp) else { break };
            if scope_tags.contains(&pd.tag) {
                parts.push(pd.name.clone().unwrap_or_else(|| "{anon}".into()));
            }
            p = pd.parent;
        }
        parts.reverse();
        parts.join("::")
    };
    let decl_of = |off: usize| -> Option<(String, u64)> {
        let mut o = off;
        for _ in 0..5 {
            if let Some(d) = dies.get(&o) {
                if d.decl.is_some() { return d.decl.clone(); }
                match d.refto { Some(n) => o = n, None => break }
            } else { break }
        }
        None
    };
    let tparams_of = |off: usize| -> u32 {
        let mut o = off;
        let mut t = 0;
        for _ in 0..5 {
            if let Some(d) = dies.get(&o) {
                t = t.max(d.tparams);
                match d.refto { Some(n) => o = n, None => break }
            } else { break }
        }
        t
    };
    let mut rows = Vec::new();
    for s in &subs {
        let off = s.die_offset as usize;
        let d = dies.get(&off).cloned().unwrap_or_default();
        let (df, dl) = decl_of(off).unwrap_or_default();
        rows.push(json!({
            "die": s.die_offset, "entry": s.entry, "size": s.ranges.iter().map(|(a,b)| b-a).sum::<u64>(),
            "name": s.name, "linkage": s.linkage_name, "qual": qual_of(off), "cu": s.cu_name,
            "decl_file": df, "decl_line": dl, "tparams": tparams_of(off), "lang": d.lang,
            "inl_instance": d.inl, "nranges": s.ranges.len(),
        }));
    }
    // identity statistics with FreshBench's own code
    let ids: Vec<_> = subs.iter().map(|s| freshbench::identity::FunctionIdentity::of(&sha, s)).collect();
    let keys: BTreeSet<_> = ids.iter().filter_map(|i| i.key()).collect();
    let mut by_entry: BTreeMap<u64, u32> = BTreeMap::new();
    for s in &subs { *by_entry.entry(s.entry).or_default() += 1; }
    let entry_shared: u32 = by_entry.values().filter(|&&n| n > 1).map(|&n| n).sum();
    let mut by_name: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for s in &subs { if let Some(n) = &s.name { by_name.entry(n.clone()).or_default().insert(s.entry); } }
    let mut by_qual: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for r in &rows { by_qual.entry(r["qual"].as_str().unwrap().to_string()).or_default().insert(r["entry"].as_u64().unwrap()); }
    let mut by_link: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for s in &subs { if let Some(n) = &s.linkage_name { by_link.entry(n.clone()).or_default().insert(s.entry); } }
    let multi = |m: &BTreeMap<String, BTreeSet<u64>>| -> (usize, usize) {
        (m.values().filter(|v| v.len() > 1).count(), m.iter().filter(|(_, v)| v.len() > 1).map(|(_, v)| v.len()).sum())
    };
    // what M1's name-key resolution would say for each DIE addressed by its plain name
    let mut outcomes: BTreeMap<String, u32> = BTreeMap::new();
    for s in &subs {
        let key = s.name.clone().unwrap_or_default();
        let (r, _) = freshbench::identity::resolve(&subs, &key, s.entry, None);
        *outcomes.entry(format!("{r:?}")).or_default() += 1;
    }
    let mut mangling: BTreeMap<&str, u32> = BTreeMap::new();
    for s in &subs {
        let k = match s.linkage_name.as_deref() {
            None => "none",
            Some(l) if l.starts_with("_R") => "rust-v0",
            Some(l) if l.starts_with("_ZN") && l.contains("17h") && l.ends_with('E') => "rust-legacy-or-itanium-with-hash",
            Some(l) if l.starts_with("_Z") => "itanium",
            Some(_) => "other",
        };
        *mangling.entry(k).or_default() += 1;
    }
    // copies per declaration site
    let mut sites: BTreeMap<(String, u64), Vec<usize>> = BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        let f = r["decl_file"].as_str().unwrap().to_string();
        if !f.is_empty() { sites.entry((f, r["decl_line"].as_u64().unwrap())).or_default().push(i); }
    }
    let nsites = sites.len();
    let multi_sites = sites.values().filter(|v| v.len() > 1).count();
    let rows_in_multi: usize = sites.values().filter(|v| v.len() > 1).map(|v| v.len()).sum();
    let mut top: Vec<_> = sites.iter().map(|(k, v)| (v.len(), k.clone())).collect();
    top.sort_by(|a, b| b.cmp(a));
    let top5: Vec<Value> = top.iter().take(5).map(|(n, (f, l))| {
        let i = sites[&(f.clone(), *l)][0];
        json!({"copies": n, "site": format!("{f}:{l}"), "qual": rows[i]["qual"]})
    }).collect();
    let nodecl = rows.iter().filter(|r| r["decl_file"].as_str().unwrap().is_empty()).count();
    let tinst = rows.iter().filter(|r| r["tparams"].as_u64().unwrap() > 0).count();
    let mut langs: BTreeMap<String, u32> = BTreeMap::new();
    for r in &rows { *langs.entry(format!("{:#x}", r["lang"].as_u64().unwrap())).or_default() += 1; }
    let no_name = subs.iter().filter(|s| s.name.is_none()).count();
    let with_link = subs.iter().filter(|s| s.linkage_name.is_some()).count();
    let abstract_inst = rows.iter().filter(|r| r["inl_instance"].as_bool().unwrap()).count();
    let anon = rows.iter().filter(|r| r["name"].as_str().is_some_and(|n| n.contains("closure") || n.starts_with("{") || n.starts_with("func"))).count();
    let summary = json!({
        "file": path, "sha256": sha, "subprogram_dies_with_ranges_total": all_subs.len(), "dropped_not_in_text_section_gc_tombstones": tomb, "units": units.len(), "subprograms_with_code": subs.len(),
        "unique_identity_keys": keys.len(), "dies_sharing_an_entry": entry_shared,
        "no_name": no_name, "with_linkage_name": with_link, "mangling": mangling,
        "lang_codes": langs, "out_of_line_instances_of_an_abstract_die": abstract_inst,
        "with_template_or_generic_params": tinst, "closure_like_names": anon,
        "decl_sites": nsites, "decl_sites_with_2plus_dies": multi_sites, "dies_at_such_sites": rows_in_multi,
        "no_decl_site": nodecl,
        "plain_names_with_2plus_addresses": multi(&by_name), "qualified_names_with_2plus_addresses": multi(&by_qual),
        "linkage_names_with_2plus_addresses": multi(&by_link),
        "distinct_plain_names": by_name.len(), "distinct_qualified_names": by_qual.len(),
        "m1_style_name_resolution": outcomes, "top_sites_by_copies": top5,
    });
    json!({"summary": summary, "rows": rows})
}

// ---------------------------------------------------------------- sources

fn parse_with(lang: tree_sitter::Language, text: &str) -> tree_sitter::Tree {
    let mut p = Parser::new();
    p.set_language(&lang).unwrap();
    p.parse(text, None).unwrap()
}

fn walk<'t>(n: Node<'t>, f: &mut dyn FnMut(Node<'t>) -> bool) {
    if f(n) {
        let mut c = n.walk();
        for ch in n.children(&mut c) {
            walk(ch, f);
        }
    }
}

fn count_errors(n: Node) -> (u32, u32) {
    let (mut e, mut m) = (0, 0);
    walk(n, &mut |x| { if x.is_error() { e += 1 } if x.is_missing() { m += 1 } true });
    (e, m)
}

/// kinds a C++ function body can hold that cfg.rs has no arm for
const CPP_UNHANDLED: &[&str] = &[
    "try_statement", "throw_statement", "throw_expression", "for_range_loop", "lambda_expression",
    "co_return_statement", "co_yield_statement", "co_await_expression", "condition_clause",
    "new_expression", "delete_expression", "catch_clause", "seh_try_statement",
];

fn src_cpp(path: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| die(&format!("{path}: {e}")));
    let tree = parse_with(tree_sitter_cpp::LANGUAGE.into(), &text);
    let (errs, missing) = count_errors(tree.root_node());
    let mut fns = Vec::new();
    walk(tree.root_node(), &mut |n| {
        if n.kind() == "function_definition" {
            let decl = n.child_by_field_name("declarator").map(|d| text[d.byte_range()].to_string()).unwrap_or_default();
            let (e, m) = count_errors(n);
            let mut kinds: BTreeMap<String, u32> = BTreeMap::new();
            walk(n, &mut |x| { if CPP_UNHANDLED.contains(&x.kind()) { *kinds.entry(x.kind().into()).or_default() += 1 } true });
            let g = std::panic::catch_unwind(|| freshbench::cfg::build(n, &text));
            let (nodes, edges) = match &g { Ok(g) => (g.nodes() as i64, g.edges.len() as i64), Err(_) => (-1, -1) };
            let graph = match &g { Ok(g) => json!({"labels": g.labels.iter().map(|l| format!("{l:?}")).collect::<Vec<_>>(), "edges": g.edges}), Err(_) => Value::Null };
            fns.push(json!({
                "start": n.start_position().row + 1, "end": n.end_position().row + 1,
                "body_start": n.child_by_field_name("body").map(|b| b.start_position().row + 1),
                "decl": decl.split('\n').next().unwrap_or("").chars().take(90).collect::<String>(),
                "err": e + m, "unhandled": kinds, "nodes": nodes, "edges": edges, "graph": graph,
            }));
            false // nested lambdas/local classes are not top-level definitions
        } else { true }
    });
    json!({"file": path, "bytes": text.len(), "root_has_error": tree.root_node().has_error(), "error_nodes": errs, "missing_nodes": missing, "functions": fns})
}

/// FreshBench's own C parser pointed at a C++ translation unit (what prepare.rs would see today).
fn c_on_cpp(path: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap();
    let tree = freshbench::csyntax::parse(&text).unwrap();
    let defs = freshbench::csyntax::definitions(&tree, &text);
    let (e, m) = count_errors(tree.root_node());
    let found = defs.values().filter(|v| v.is_some()).count();
    let dup = defs.values().filter(|v| v.is_none()).count();
    // every function_definition node anywhere, with the C grammar
    let mut total_nodes = 0; let mut qualified = 0;
    walk(tree.root_node(), &mut |n| { if n.kind() == "function_definition" { total_nodes += 1 } if n.kind() == "ERROR" && false { qualified += 1 } true });
    json!({"file": path, "root_has_error": tree.root_node().has_error(), "error_nodes": e, "missing_nodes": m,
           "definitions_found_by_csyntax": found, "names_defined_twice": dup, "function_definition_nodes_in_tree": total_nodes,
           "sample_names": defs.keys().take(12).collect::<Vec<_>>(), "qualified": qualified})
}

fn joern(path: &str, lang: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap();
    let opts = rust_joern::graph::Options { language: Some(lang.into()), preprocessed: path.ends_with(".i") || path.ends_with(".ii"), ..Default::default() };
    match rust_joern::analyze(&text, path, &opts) {
        Err(e) => json!({"error": format!("{e}")}),
        Ok(a) => {
            let fs: Vec<Value> = a.functions.iter().map(|f| json!({"name": f.name, "fullname": f.fullname, "start": f.start_line, "end": f.end_line, "nodes": f.cfg.nodes.len(), "edges": f.cfg.edges.len()})).collect();
            let names: BTreeSet<_> = a.functions.iter().map(|f| f.name.clone()).collect();
            json!({"functions": fs, "n": a.functions.len(), "distinct_names": names.len()})
        }
    }
}

/// One text, two grammars: does cfg.rs read C++ trees as it reads C trees?
fn micro() -> Value {
    let cases = [
        ("control_plain_if", "int f(int a){ if (a) return 1; return 0; }"),
        ("short_circuit_if", "int f(int a,int b){ if (a && b) return 1; return 0; }"),
        ("if_with_init_decl", "int g(); int f(){ if (int x = g()) return x; return 0; }"),
        ("range_for", "int f(int* v,int n){ int s=0; for (int x : {1,2,3}) s+=x; return s; }"),
        ("try_catch", "int g(); int f(){ try { return g(); } catch (...) { return -1; } }"),
        ("throw", "int f(int a){ if (a) throw 1; return 0; }"),
        ("lambda_with_branch", "int f(int a){ auto l=[&](int b){ if (b) return 1; return 2; }; return l(a); }"),
        ("while_cond_decl", "int g(); int f(){ while (int x = g()) { if (x>3) break; } return 0; }"),
    ];
    let mut out = Vec::new();
    for (name, src) in cases {
        let shape = |lang: tree_sitter::Language| -> Value {
            let t = parse_with(lang, src);
            let mut r = Value::Null;
            walk(t.root_node(), &mut |n| {
                if n.kind() == "function_definition" && r.is_null() {
                    let nm = n.child_by_field_name("declarator").map(|d| src[d.byte_range()].to_string()).unwrap_or_default();
                    if nm.starts_with("f(") {
                        let g = freshbench::cfg::build(n, src);
                        r = json!([g.nodes(), g.edges.len()]);
                    }
                    return false;
                }
                true
            });
            r
        };
        out.push(json!({"case": name, "c_grammar_nodes_edges": shape(tree_sitter_c::LANGUAGE.into()), "cpp_grammar_nodes_edges": shape(tree_sitter_cpp::LANGUAGE.into())}));
    }
    json!(out)
}

fn src_rust(args: &[String]) -> Value {
    let mut out = Vec::new();
    let (mut files, mut errs_total) = (0, 0);
    for p in args {
        let text = std::fs::read_to_string(p).unwrap_or_else(|e| die(&format!("{p}: {e}")));
        let tree = parse_with(tree_sitter_rust::LANGUAGE.into(), &text);
        files += 1;
        errs_total += count_errors(tree.root_node()).0;
        fn rec(n: Node, text: &str, p: &str, impl_line: Option<usize>, out: &mut Vec<Value>) {
            let mut c = n.walk();
            for ch in n.children(&mut c) {
                match ch.kind() {
                    "function_item" => {
                        let name = ch.child_by_field_name("name").map(|x| text[x.byte_range()].to_string()).unwrap_or_default();
                        let (mut ifs, mut arms, mut loops, mut tries, mut andor, mut clos, mut ret, mut mac) = (0,0,0,0,0,0,0,0);
                        let mut panics = 0;
                        walk(ch, &mut |x| {
                            match x.kind() {
                                "if_expression" => ifs += 1,
                                "match_arm" => arms += 1,
                                "while_expression" | "for_expression" | "loop_expression" => loops += 1,
                                "try_expression" => tries += 1,
                                "closure_expression" => clos += 1,
                                "return_expression" => ret += 1,
                                "macro_invocation" => { mac += 1; let t = &text[x.byte_range()]; if t.starts_with("panic!") || t.starts_with("unreachable!") || t.starts_with("assert") || t.starts_with("unwrap") { panics += 1 } }
                                "binary_expression" => { if let Some(o) = x.child_by_field_name("operator") { if matches!(&text[o.byte_range()], "&&" | "||") { andor += 1 } } }
                                _ => {}
                            }
                            true
                        });
                        out.push(json!({"file": p, "name": name, "impl_line": impl_line, "start": ch.start_position().row + 1, "end": ch.end_position().row + 1,
                            "has_body": ch.child_by_field_name("body").is_some(), "err": count_errors(ch).0,
                            "if": ifs, "match_arms": arms, "loops": loops, "try_op": tries, "and_or": andor, "closures": clos, "returns": ret, "macros": mac, "panic_like_macros": panics}));
                        rec(ch, text, p, impl_line, out); // nested fn items
                    }
                    "impl_item" | "trait_item" => rec(ch, text, p, Some(ch.start_position().row + 1), out),
                    _ => rec(ch, text, p, impl_line, out),
                }
            }
        }
        rec(tree.root_node(), &text, p, None, &mut out);
    }
    json!({"files": files, "error_nodes": errs_total, "functions": out})
}

/// freshbench::score on a C++ TU with a given decompiler output (JSON from fission_cli): as far as the C-only scorer gets.
fn score_cmd(tu: &str, out: &str, name: &str) -> Value {
    let tu = std::fs::read_to_string(tu).unwrap();
    let out = std::fs::read_to_string(out).unwrap();
    match freshbench::score::score(&tu, &out, name) {
        Ok(s) => json!({"scored": true, "ged": s.ged.value, "src_nodes": s.ged.source_nodes, "out_nodes": s.ged.output_nodes, "exact": s.ged.exact}),
        Err(e) => json!({"scored": false, "why": format!("{e:?}")}),
    }
}

/// graphs.json: [{"entry": addr, "name": s, "labels": ["Entry","Block",..,"Exit"], "edges": [[a,b],..]}]
/// raw.json: {"<addr>": {"code": "..."}}  (the .raw file 05_fission.py writes). GED of source graph vs the
/// printed function's graph, both from FreshBench's own code (cfg::build on the output, ged::distance).
fn ged_cmd(graphs: &str, raw: &str) -> Value {
    use freshbench::cfg::{Graph, Label};
    let gs: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(graphs).unwrap()).unwrap();
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(raw).unwrap()).unwrap();
    let mut out = Vec::new();
    for g in gs {
        let entry = g["entry"].as_u64().unwrap();
        let labels: Vec<Label> = g["labels"].as_array().unwrap().iter().map(|l| match l.as_str().unwrap() { "Entry" => Label::Entry, "Exit" => Label::Exit, _ => Label::Block }).collect();
        let mut edges: Vec<(u32, u32)> = g["edges"].as_array().unwrap().iter().map(|e| (e[0].as_u64().unwrap() as u32, e[1].as_u64().unwrap() as u32)).collect();
        edges.sort_unstable(); edges.dedup();
        let sg = Graph { labels, edges };
        let code = raw.get(entry.to_string()).and_then(|c| c["code"].as_str()).unwrap_or("");
        let name = g["name"].as_str().unwrap_or("");
        let row = (|| {
            if code.is_empty() { return json!({"entry": entry, "name": name, "status": "no_output"}); }
            let Ok(t) = freshbench::csyntax::parse(code) else { return json!({"entry": entry, "name": name, "status": "output_unparsed"}) };
            let Some(def) = freshbench::csyntax::output_function(&t, code, "\u{0}") else { return json!({"entry": entry, "name": name, "status": "output_has_no_single_function"}) };
            let og = freshbench::cfg::build(def, code);
            let d = freshbench::ged::distance(&sg, &og);
            json!({"entry": entry, "name": name, "status": "scored", "ged": d.value, "exact": d.exact,
                   "src_nodes": sg.nodes(), "src_edges": sg.edges.len(), "out_nodes": og.nodes(), "out_edges": og.edges.len()})
        })();
        out.push(row);
    }
    json!(out)
}

/// DWARF signatures as FreshBench's own reader sees them (dwarf::signatures): entry -> params/ret/slots.
fn sigs(path: &str) -> Value {
    let data = std::fs::read(path).unwrap();
    let m = freshbench::dwarf::signatures(&data).unwrap();
    let mut o = serde_json::Map::new();
    for (k, s) in m {
        o.insert(k.to_string(), json!({"params": s.params.iter().map(|c| c.to_string()).collect::<Vec<_>>(), "ret": s.ret.as_ref().map(|c| c.to_string()),
            "locals": s.locals.len(), "slots": s.local_slots.len(), "checkable": s.type_checkable()}));
    }
    Value::Object(o)
}

/// tree-sitter-go: does a Rust-side Go builder have a parse to stand on? Counts what go/ast counts.
fn src_go_ts(path: &str) -> Value {
    let text = std::fs::read_to_string(path).unwrap();
    let tree = parse_with(tree_sitter_go::LANGUAGE.into(), &text);
    let (errs, missing) = count_errors(tree.root_node());
    let (mut decl, mut method, mut lit, mut with_err, mut defer, mut go, mut select) = (0, 0, 0, 0, 0, 0, 0);
    walk(tree.root_node(), &mut |n| {
        match n.kind() {
            "function_declaration" => { decl += 1; if count_errors(n).0 > 0 { with_err += 1 } }
            "method_declaration" => { method += 1; if count_errors(n).0 > 0 { with_err += 1 } }
            "func_literal" => lit += 1,
            "defer_statement" => defer += 1,
            "go_statement" => go += 1,
            "select_statement" => select += 1,
            _ => {}
        }
        true
    });
    json!({"file": path, "error_nodes": errs, "missing_nodes": missing, "function_declaration": decl, "method_declaration": method, "func_literal": lit, "decls_with_error": with_err, "defer": defer, "go": go, "select": select})
}
