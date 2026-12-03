//! The second CFG family: Joern-compatible CFGs from the vendored rust-joern
//! (Apache-2.0, `crates/rust-joern`), scored with FreshBench's own GED engine.
//!
//! rust-joern builds Joern's basic-block CFG (the graph DecBench-style GED is
//! defined on) for source translation units and decompiler output. The GED
//! itself is FreshBench's (`ged.rs`): same costs, same deterministic search.
//! So this family answers "how close is the output to the source in Joern's
//! CFG shape", next to FreshBench's own CFG definition (`cfg.rs`).

use std::collections::BTreeMap;

use rust_joern::graph::{Cfg, Options};

use crate::cfg::{Graph, Label};
use crate::csyntax;

/// Joern CFG -> FreshBench graph: entry and exit blocks labelled, ids renumbered
/// in node order, edges sorted and deduplicated. Joern's CFG has no separate
/// exit node (return blocks are leaves); `is_exitpoint` marks a block that is
/// both entry and exit of a straight-line function.
pub fn to_graph(cfg: &Cfg) -> Graph {
    let mut idx = BTreeMap::new();
    let mut labels = Vec::with_capacity(cfg.nodes.len());
    for (i, b) in cfg.nodes.iter().enumerate() {
        idx.insert(b.id, i as u32);
        labels.push(if b.is_entrypoint {
            Label::Entry
        } else if b.is_exitpoint {
            Label::Exit
        } else {
            Label::Block
        });
    }
    let mut edges: Vec<(u32, u32)> = cfg
        .edges
        .iter()
        .filter_map(|[a, b]| Some((*idx.get(a)?, *idx.get(b)?)))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    Graph { labels, edges }
}

fn options(preprocessed: bool) -> Options {
    Options {
        language: Some("c".into()),
        preprocessed,
        ..Default::default()
    }
}

/// Joern CFG of every function in a preprocessed translation unit, by name.
/// A name defined more than once maps to None.
pub fn source_cfgs(tu: &str) -> BTreeMap<String, Option<Graph>> {
    let mut out: BTreeMap<String, Option<Graph>> = BTreeMap::new();
    let Ok(a) = rust_joern::analyze(tu, "source.i", &options(true)) else {
        return out;
    };
    for f in &a.functions {
        out.entry(f.name.clone())
            .and_modify(|e| *e = None)
            .or_insert_with(|| Some(to_graph(&f.cfg)));
    }
    out
}

/// The Joern CFG of the function a decompiler printed, and how it was parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputCfg {
    pub graph: Graph,
    /// rust-joern reported an error inside the function (a syntax error it
    /// recovered from, or a construct it could not lower) and built the graph
    /// all the same: the graph may be of a partly misread body. The Joern
    /// counterpart of tree-sitter's recovery (`dataset::PARSE_RECOVERED`).
    pub recovered: bool,
}

/// Joern CFG of the function a decompiler printed: the one named `name`, else the only one.
/// rust-joern parses leniently (not `strict`, as the source side does) and its
/// error diagnostics within the function's lines set `recovered`. rust-joern
/// gives a function's extent in lines only, so an error on a line the function
/// shares with another (`} int g(void) {` on one line) is counted for both: a
/// false flag, never a missed one, and decompilers print one function per
/// several lines.
pub fn output_cfg(text: &str, name: &str) -> Option<OutputCfg> {
    // parsed exactly as printed: no keyword rewriting or other dialect fixups
    // (the FreshBench CFG does none either)
    let a = rust_joern::analyze(text, "output.c", &options(false)).ok()?;
    // rust-joern also lists prototypes (`extern T free();`) as functions; the
    // output's functions are its definitions, the same set the FreshBench CFG
    // chooses from (`csyntax::output_function`), so a decompiler that prints
    // `sub_4108a4` next to its callees' prototypes is scored on both families
    let defined: std::collections::BTreeSet<String> = csyntax::parse(text)
        .map(|t| {
            csyntax::definitions(&t, text)
                .into_iter()
                .filter_map(|(n, d)| d.map(|_| n))
                .collect()
        })
        .unwrap_or_default();
    let defs: Vec<_> = a
        .functions
        .iter()
        .filter(|f| defined.contains(&f.name))
        .collect();
    let named: Vec<_> = defs.iter().filter(|f| f.name == name).collect();
    let f = match (named.as_slice(), defs.as_slice()) {
        ([f], _) => **f,
        ([], [only]) => *only,
        _ => return None,
    };
    let recovered = a
        .diagnostics
        .iter()
        .any(|d| d.severity == "error" && (f.start_line..=f.end_line).contains(&(d.line as i64)));
    Some(OutputCfg {
        graph: to_graph(&f.cfg),
        recovered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_function_beside_prototypes() {
        // a decompiler's own name, callee prototypes in both preprocessor arms
        let out = "#if defined(X)\nextern unsigned long long free(...);\n#else\nextern unsigned long long free();\n#endif\n\
                   void sub_4108a4(long *p)\n{\n    if (!p) {\n        return;\n    }\n    free(p);\n}\n";
        let g = output_cfg(out, "align_effect_destroy").expect("the only definition");
        assert_eq!(g, output_cfg(out, "sub_4108a4").unwrap());
        assert!(g.graph.nodes() > 2);
        assert!(!g.recovered);
    }

    #[test]
    fn source_cfgs_read_through_line_markers() {
        let tu = "# 1 \"a.c\"\nint f(int a)\n{\n int k[\n# 3 \"a.c\" 3\n 4\n# 3 \"a.c\"\n ];\n if (a) return 1;\n return 0;\n}\n";
        let plain = "int f(int a)\n{\n int k[\n 4\n ];\n if (a) return 1;\n return 0;\n}\n";
        let (m, p) = (source_cfgs(tu), source_cfgs(plain));
        let (m, p) = (m["f"].clone().expect("f"), p["f"].clone().expect("f"));
        assert_eq!(crate::ged::distance(&m, &p).value, 0);
    }

    #[test]
    fn source_and_output_cfgs() {
        let tu =
            "int g(int);\nint f(int a, int b)\n{\n  if (a && b) return g(a);\n  return 0;\n}\n";
        let s = source_cfgs(tu);
        let sg = s["f"].clone().expect("f");
        // Joern's shape: an entry block, return blocks as leaves, no separate exit
        // node, and `a && b` inside one condition block
        assert_eq!(sg.labels.iter().filter(|l| **l == Label::Entry).count(), 1);
        assert_eq!((sg.nodes(), sg.edges.len()), (3, 2));
        // the same shape printed with other names: 0
        let same = output_cfg("int FUN_00401000(int param_1, int param_2)\n{\n  if (param_1 && param_2) return g(param_1);\n  return 0;\n}\n", "f")
            .expect("output")
            .graph;
        assert_eq!(crate::ged::distance(&sg, &same).value, 0);
        // Joern's CFG depends on how the condition is written: `x != 0 && y != 0`
        // is split into two condition blocks, `a && b` is not
        let split = output_cfg("int FUN_00401000(int param_1, int param_2)\n{\n  if (param_1 != 0 && param_2 != 0) {\n    return g(param_1);\n  }\n  return 0;\n}\n", "f")
            .expect("output")
            .graph;
        assert!(crate::ged::distance(&sg, &split).value > 0);
        assert!(output_cfg("garbage ;;", "f").is_none());
    }

    /// DecBench #99 (rust-joern's `strict` parse moved GED a lot): the output
    /// is parsed leniently and rust-joern's error diagnostics were dropped, so
    /// a graph built around a construct it cannot lower (here a computed goto
    /// through an expression) was scored like any other. An error inside the
    /// function is now recorded; one in another function of the output is not
    /// this function's.
    #[test]
    fn errors_inside_the_function_are_reported_and_elsewhere_not() {
        let clean = "int f(int a)\n{\n  if (a) return 1;\n  return 0;\n}\n";
        let goto = "int f(int a)\n{\n  if (a) goto *(a + 8);\n  return 0;\n}\n";
        let c = output_cfg(clean, "f").expect("clean");
        assert!(!c.recovered);
        let g = output_cfg(goto, "f").expect("rust-joern builds a graph all the same");
        assert!(g.recovered, "{g:?}");
        let elsewhere = format!("{}{clean}", goto.replace("int f(", "int g("));
        let e = output_cfg(&elsewhere, "f").expect("f beside g");
        assert!(!e.recovered, "an error in g is not f's");
        assert_eq!(e.graph, c.graph);
        // what rust-joern recovers from without a diagnostic (Joern's own
        // CDT-style problem statements) is part of the Joern graph's
        // definition and is not flagged: nothing reports it
        // the function's last line is its own (the range is inclusive)
        let last = "int f(int a)\n{\n  if (a) goto *(a + 8); return 0; }\n";
        let l = output_cfg(last, "f").unwrap();
        assert!(l.recovered, "{l:?}");
        let silent = "int f(int a)\n{\n  if (a) return 1;\n  x = = 3;\n  return 0;\n}\n";
        assert!(!output_cfg(silent, "f").unwrap().recovered);
    }
}
