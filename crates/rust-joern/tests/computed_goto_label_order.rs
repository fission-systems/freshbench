use rust_joern::{analyze, graph::Options};

/// A computed goto (`goto *p`) gets a CFG edge to every label of its function.
/// Those edges, and with them the order of the normalized CFG's blocks, must not
/// depend on hash iteration order: the same input must give the same graph on
/// every call, and the edges follow the labels' order in the source.
#[test]
fn computed_goto_edges_follow_label_order_on_every_call() {
    let labels: Vec<String> = (0..16).map(|i| format!("l{i}")).collect();
    let body: String = labels
        .iter()
        .enumerate()
        .map(|(i, l)| format!("{l}: x = x + {i};\n"))
        .collect();
    let source = format!("int f(void *p, int x) {{\n goto *p;\n{body} return x;\n}}\n");
    let run = || {
        let result = analyze(&source, "goto.c", &Options::default()).unwrap();
        let f = result
            .functions
            .iter()
            .find(|f| f.name == "f")
            .unwrap()
            .clone();
        let cfg_edges: Vec<(u32, u32)> = f
            .cpg
            .edges
            .iter()
            .filter(|e| e.kind == "CFG")
            .map(|e| (e.source, e.target))
            .collect();
        let blocks: Vec<u32> = f.cfg.nodes.iter().map(|b| b.id).collect();
        (f, cfg_edges, blocks)
    };
    let (f, edges, blocks) = run();
    for _ in 0..32 {
        let (_, e, b) = run();
        assert_eq!(e, edges, "CFG edge order changed between calls");
        assert_eq!(b, blocks, "normalized block order changed between calls");
    }

    // the goto's edges go to the labels in the order they appear in the source
    let label_ids: Vec<u32> = labels
        .iter()
        .map(|l| {
            f.cpg
                .nodes
                .iter()
                .find(|n| n.kind == "JUMP_TARGET" && n.name.as_deref() == Some(l.as_str()))
                .unwrap_or_else(|| panic!("no JUMP_TARGET {l}"))
                .id
        })
        .collect();
    let goto = f
        .cpg
        .nodes
        .iter()
        .find(|n| n.kind == "CONTROL_STRUCTURE" && n.code.starts_with("goto"))
        .expect("no goto node")
        .id;
    let targets: Vec<u32> = edges
        .iter()
        .filter(|(s, t)| *s == goto && label_ids.contains(t))
        .map(|&(_, t)| t)
        .collect();
    assert_eq!(targets, label_ids);
}
