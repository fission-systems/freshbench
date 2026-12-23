//! Source-side Rust MIR lowering, RFC D2/D4. No binary or decompiler input.
//! Only a uniquely associated source function is eligible; corpus association
//! and qualification are deliberately left to the Rust truth builder.
use std::collections::{BTreeMap, BTreeSet};

use crate::cfg::{Graph, Label};
use crate::lang::rust_mir::{Block, Body, BodyKind, TerminatorKind, Unwind};

/// The caller must establish an exact crate/source declaration association,
/// not simply look up a printed MIR name. In particular, macro/derive output
/// without a corresponding source item must never be passed as Unique.
#[derive(Debug, Clone, Copy)]
pub enum SourceAssociation<'a> {
    Unique(&'a Body),
    Missing,
    Ambiguous,
    Generated,
    UnsupportedMir,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ineligible {
    MissingSource,
    AmbiguousSource,
    GeneratedBody,
    UnsupportedMir,
    NonFunction,
    Closure,
    /// An `async fn` (or `gen`/`async gen fn`): its MIR body only builds the
    /// coroutine, and the source body is the separate coroutine closure body.
    CoroutineFunction,
    InvalidGraph,
    UnsupportedTerminator {
        block: u32,
        kind: TerminatorKind,
    },
}

/// Lower one independently associated, validated reference MIR body.
/// The result is a shared structural graph, not evidence of semantic
/// equivalence. An ineligible body never produces an empty fallback graph.
pub fn build(source: SourceAssociation<'_>) -> Result<Graph, Ineligible> {
    let body = match source {
        SourceAssociation::Unique(b) => b,
        SourceAssociation::Missing => return Err(Ineligible::MissingSource),
        SourceAssociation::Ambiguous => return Err(Ineligible::AmbiguousSource),
        SourceAssociation::Generated => return Err(Ineligible::GeneratedBody),
        SourceAssociation::UnsupportedMir => return Err(Ineligible::UnsupportedMir),
    };
    if body.kind != BodyKind::Function {
        return Err(Ineligible::NonFunction);
    }
    // Closure bodies are independent MIR bodies, never inlined into the
    // caller. RFC selection excludes them as separate source rows.
    if body.name.contains("::{closure#") {
        return Err(Ineligible::Closure);
    }
    if coroutine_function(&body.signature) {
        return Err(Ineligible::CoroutineFunction);
    }
    if !body.blocks.get(&0).is_some_and(|b| !b.cleanup) {
        return Err(Ineligible::InvalidGraph);
    }
    // Defensive checks for the public parsed representation. Do not discard
    // a malformed edge merely because it leads to a cleanup or dead block.
    for block in body.blocks.values() {
        for (_, target) in &block.terminator.normal {
            if !body
                .blocks
                .get(target)
                .is_some_and(|b| b.cleanup == block.cleanup)
            {
                return Err(Ineligible::InvalidGraph);
            }
        }
        if let Some(Unwind::Block(target)) = block.terminator.unwind {
            if !body.blocks.get(&target).is_some_and(|b| b.cleanup) {
                return Err(Ineligible::InvalidGraph);
            }
        }
    }

    // Use dense indices, independent of the magnitude or consecutiveness of bb
    // identifiers. bb0 is ENTRY; EXIT is a distinct, permanent synthetic node.
    let ids: BTreeMap<u32, usize> = body
        .blocks
        .iter()
        .filter(|(_, b)| !b.cleanup)
        .enumerate()
        .map(|(i, (&id, _))| (id, i))
        .collect();
    let exit = ids.len();
    let n = exit.checked_add(1).ok_or(Ineligible::InvalidGraph)?;
    if u32::try_from(n).is_err() {
        return Err(Ineligible::InvalidGraph);
    }
    let mut succ = vec![BTreeSet::new(); n];
    let mut full = vec![false; n];
    let mut reachable = vec![false; n];
    let mut todo = vec![0];
    while let Some(id) = todo.pop() {
        let i = ids[&id];
        if reachable[i] {
            continue;
        }
        reachable[i] = true;
        let block = &body.blocks[&id];
        let term = &block.terminator;
        let unsupported = || Ineligible::UnsupportedTerminator {
            block: id,
            kind: term.kind,
        };
        let valid = match term.kind {
            TerminatorKind::Goto => term.normal.len() == 1 && term.normal[0].0 == "goto",
            TerminatorKind::SwitchInt => {
                let labels: BTreeSet<_> = term
                    .normal
                    .iter()
                    .map(|(label, _)| label.as_str())
                    .collect();
                labels.len() == term.normal.len()
                    && labels.contains("otherwise")
                    && labels
                        .iter()
                        .all(|l| *l == "otherwise" || l.parse::<u128>().is_ok())
            }
            TerminatorKind::Call => {
                term.normal.is_empty() || (term.normal.len() == 1 && term.normal[0].0 == "return")
            }
            TerminatorKind::Drop => term.normal.len() == 1 && term.normal[0].0 == "return",
            TerminatorKind::Assert => term.normal.len() == 1 && term.normal[0].0 == "success",
            TerminatorKind::Return
            | TerminatorKind::Unreachable
            | TerminatorKind::Resume
            | TerminatorKind::UnwindTerminate => term.normal.is_empty(),
            TerminatorKind::InlineAsm => return Err(unsupported()),
        };
        let requires_unwind = matches!(
            term.kind,
            TerminatorKind::Call | TerminatorKind::Drop | TerminatorKind::Assert
        );
        if !valid || requires_unwind != term.unwind.is_some() {
            return Err(Ineligible::InvalidGraph);
        }
        full[i] = block.statements.iter().any(|s| !bookkeeping(s));
        match term.kind {
            TerminatorKind::Goto | TerminatorKind::Drop | TerminatorKind::Assert => (),
            TerminatorKind::SwitchInt => full[i] = true,
            TerminatorKind::Call => {
                full[i] = true;
                if term.normal.is_empty() {
                    // A diverging call has no normal continuation. No callee
                    // name list or guessed panic edge is needed.
                    succ[i].insert(exit);
                }
            }
            TerminatorKind::Return => {
                succ[i].insert(exit);
            }
            TerminatorKind::UnwindTerminate if term.text == "abort" => {
                full[i] = true;
                succ[i].insert(exit);
            }
            // An exhaustive switch's impossible default is handled at
            // the edge below. Other reached unreachable/resume/terminate
            // constructs have no qualified source rule.
            TerminatorKind::Unreachable
            | TerminatorKind::Resume
            | TerminatorKind::UnwindTerminate
            | TerminatorKind::InlineAsm => {
                return Err(unsupported());
            }
        }
        for (label, target) in &term.normal {
            if term.kind == TerminatorKind::SwitchInt
                && label == "otherwise"
                && empty_unreachable(&body.blocks[target])
            {
                // rustc's exhaustive enum match / ? includes an impossible
                // discriminant arm. Keep real numeric arms and all other
                // otherwise arms; do not map impossible edges to EXIT.
                continue;
            }
            succ[i].insert(ids[target]);
            todo.push(*target);
        }
        if succ[i].is_empty() {
            return Err(unsupported());
        }
    }
    full[0] = true;
    full[exit] = true;
    reachable[exit] = true;
    normalize(full, reachable, succ, exit)
}

/// rustc prints the return type of a function whose body became a coroutine
/// as `{async fn body of PATH}` (also `gen fn`, `async gen fn`). An `async`
/// block returned by an ordinary function prints as `{async block@...}`: that
/// function's own body is the source body, and the block is opaque in it like
/// a closure, so it stays eligible.
fn coroutine_function(signature: &str) -> bool {
    signature
        .strip_suffix(" {")
        .and_then(|s| s.rsplit_once(") -> {"))
        .is_some_and(|(_, ret)| {
            ret.strip_suffix('}').is_some_and(|ret| {
                [
                    "async fn body of ",
                    "gen fn body of ",
                    "async gen fn body of ",
                ]
                .iter()
                .any(|p| ret.starts_with(p))
            })
        })
}

fn bookkeeping(s: &str) -> bool {
    s == "nop"
        || [
            "StorageLive(",
            "StorageDead(",
            "FakeRead(",
            "PlaceMention(",
            "AscribeUserType(",
            "Retag(",
        ]
        .iter()
        .any(|p| s.starts_with(p))
}

fn empty_unreachable(block: &Block) -> bool {
    block.statements.is_empty()
        && block.terminator.kind == TerminatorKind::Unreachable
        && block.terminator.normal.is_empty()
        && block.terminator.unwind.is_none()
}

/// MIR has only one-successor empty glue nodes; switch/call blocks are
/// substantive. Resolve empty chains iteratively, retaining empty cycle nodes.
/// Then merge maximal straight chains using the same endpoint
/// constraints as cfg.rs (never merge EXIT or into ENTRY). No shared scorer
/// files change, nor is any recursion proportional to the input.
fn normalize(
    mut full: Vec<bool>,
    reachable: Vec<bool>,
    mut succ: Vec<BTreeSet<usize>>,
    exit: usize,
) -> Result<Graph, Ineligible> {
    let n = full.len();
    let mut redirect = vec![None; n];
    let mut position = vec![usize::MAX; n];
    for i in 0..n {
        if full[i] {
            redirect[i] = Some(i);
        }
    }
    for start in 0..n {
        if !reachable[start] || redirect[start].is_some() {
            continue;
        }
        let mut path = Vec::new();
        let mut i = start;
        let dest = loop {
            if let Some(dest) = redirect[i] {
                break dest;
            }
            if position[i] != usize::MAX {
                // Preserve every empty cycle node here: multiple external
                // entries must not be collapsed into an invented self-loop.
                for &cycle_node in &path[position[i]..] {
                    full[cycle_node] = true;
                    redirect[cycle_node] = Some(cycle_node);
                }
                break i;
            }
            position[i] = path.len();
            path.push(i);
            // By construction every reachable empty block has exactly one
            // successor. Entry, exit, branches and calls are full.
            if succ[i].len() != 1 {
                return Err(Ineligible::InvalidGraph);
            }
            i = *succ[i].iter().next().ok_or(Ineligible::InvalidGraph)?;
        };
        for i in path {
            if redirect[i].is_none() {
                redirect[i] = Some(dest);
            }
        }
    }
    let mut alive: Vec<bool> = (0..n).map(|i| reachable[i] && full[i]).collect();
    let mut preds = vec![0usize; n];
    for i in 0..n {
        if alive[i] {
            succ[i] = succ[i]
                .iter()
                .map(|&t| redirect[t].ok_or(Ineligible::InvalidGraph))
                .collect::<Result<_, _>>()?;
            for &t in &succ[i] {
                preds[t] += 1;
            }
        } else {
            succ[i].clear();
        }
    }
    for u in 0..n {
        while alive[u] && u != exit && succ[u].len() == 1 {
            let v = *succ[u].iter().next().ok_or(Ineligible::InvalidGraph)?;
            if v == u || v == exit || v == 0 || preds[v] != 1 {
                break;
            }
            succ[u] = std::mem::take(&mut succ[v]);
            alive[v] = false;
        }
    }
    // Stable DFS preorder, sorted successor visitation; EXIT last even when
    // unreachable (e.g. an infinite loop).
    let mut order = Vec::new();
    let mut seen = vec![false; n];
    let mut todo = vec![0];
    while let Some(i) = todo.pop() {
        if i == exit || seen[i] || !alive[i] {
            continue;
        }
        seen[i] = true;
        order.push(i);
        todo.extend(succ[i].iter().rev());
    }
    order.push(exit);
    let mut remap = vec![None; n];
    for (i, &old) in order.iter().enumerate() {
        remap[old] = Some(i as u32);
    }
    let labels = order
        .iter()
        .map(|&i| {
            if i == 0 {
                Label::Entry
            } else if i == exit {
                Label::Exit
            } else {
                Label::Block
            }
        })
        .collect();
    let mut edges = Vec::new();
    for (i, &old) in order.iter().enumerate() {
        for &t in &succ[old] {
            edges.push((i as u32, remap[t].ok_or(Ineligible::InvalidGraph)?));
        }
    }
    edges.sort_unstable();
    edges.dedup();
    Ok(Graph { labels, edges })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cfg, csyntax, ged, lang::rust_mir};
    const NO: &str = include_str!("../../tests/fixtures/rust/cfg_no.mir");
    const YES: &str = include_str!("../../tests/fixtures/rust/cfg_yes.mir");

    fn parsed(text: &str) -> Vec<Body> {
        rust_mir::parse(
            text,
            &format!(
                "release: {}\ncommit-hash: {}",
                rust_mir::RELEASE,
                rust_mir::COMMIT
            ),
        )
        .unwrap()
    }

    fn body<'a>(bodies: &'a [Body], name: &str) -> &'a Body {
        bodies
            .iter()
            .find(|b| b.name == name && b.kind == BodyKind::Function)
            .unwrap()
    }

    fn graph(bodies: &[Body], name: &str) -> Graph {
        build(SourceAssociation::Unique(body(bodies, name))).unwrap()
    }

    // `asm!` has no source-level edge rule. Its function is refused; the other
    // functions of the artifact keep their graphs.
    #[test]
    fn inline_asm_refuses_only_its_own_function() {
        let bodies = parsed(include_str!(
            "../../tests/fixtures/rust/constructs_inputs.mir"
        ));
        for name in [
            "has_asm",
            "asm_lines",
            "asm_noreturn",
            "asm_goto",
            "asm_goto_two",
        ] {
            assert_eq!(
                build(SourceAssociation::Unique(body(&bodies, name))).unwrap_err(),
                Ineligible::UnsupportedTerminator {
                    block: 0,
                    kind: TerminatorKind::InlineAsm
                },
                "{name}"
            );
        }
        assert_invariants(&graph(&bodies, "control"));
    }

    fn assert_invariants(g: &Graph) {
        let exit = (g.nodes() - 1) as u32;
        assert_eq!(g.labels[0], Label::Entry);
        assert_eq!(g.labels[exit as usize], Label::Exit);
        assert!(g.labels[1..exit as usize]
            .iter()
            .all(|l| *l == Label::Block));
        assert!(g.edges.windows(2).all(|w| w[0] < w[1]));
        assert!(g.edges.iter().all(|&(a, b)| a < exit && b <= exit));
        let mut seen = BTreeSet::new();
        let mut todo = vec![0];
        while let Some(x) = todo.pop() {
            if seen.insert(x) {
                todo.extend(g.edges.iter().filter_map(|&(a, b)| (a == x).then_some(b)));
            }
        }
        assert!((0..exit).all(|i| seen.contains(&i)));
    }

    #[test]
    fn pinned_rustc_golden_graphs_and_checks() {
        let no = parsed(NO);
        let yes = parsed(YES);
        for (name, nodes, edges) in [
            ("straight", 2, vec![(0, 1)]),
            ("bounds", 2, vec![(0, 1)]),
            ("explicit_assert", 3, vec![(0, 1), (0, 2), (1, 2)]),
            ("explicit_assert_eq", 3, vec![(0, 1), (0, 2), (1, 2)]),
            ("debug_check", 2, vec![(0, 1)]),
            ("counter", 5, vec![(0, 1), (1, 2), (1, 3), (2, 1), (3, 4)]),
            ("forever", 3, vec![(0, 1), (1, 1)]),
            ("branching_closure", 2, vec![(0, 1)]),
            ("match_enum", 4, vec![(0, 1), (0, 2), (1, 3), (2, 3)]),
            (
                "match_three",
                5,
                vec![(0, 1), (0, 2), (0, 3), (1, 4), (2, 4), (3, 4)],
            ),
            ("fallthrough", 3, vec![(0, 1), (0, 2), (1, 2)]),
            ("result", 4, vec![(0, 1), (0, 2), (1, 3), (2, 3)]),
            ("drop_and_call", 2, vec![(0, 1)]),
        ] {
            let g = graph(&no, name);
            assert_invariants(&g);
            assert_eq!((g.nodes(), &g.edges), (nodes, &edges), "{name}: {g:?}");
            assert_eq!(g, graph(&no, name), "deterministic {name}");
            let checked = graph(&yes, name);
            assert_invariants(&checked);
            if name == "debug_check" {
                assert_eq!(checked, graph(&yes, "explicit_assert"));
            } else {
                assert_eq!(g, checked, "implicit checks changed {name}");
            }
        }
    }

    #[test]
    fn differential_c_microcases_and_deterministic_ged() {
        let bodies = parsed(NO);
        for (name, c) in [
            ("straight", "unsigned f(unsigned x) { return x+1; }"),
            ("bounds", "int f(int *a,int i) { return a[i]; }"),
            ("explicit_assert", "void f(int x) { if(!x) abort(); }"),
            ("explicit_assert_eq", "void f(int x,int y) { if(x!=y) abort(); }"),
            ("counter", "unsigned f(unsigned n) { unsigned total=0; while(n>0){total+=n; n-=1;} return total; }"),
            ("forever", "void f(void) { for(;;) {} }"),
            ("branching_closure", "int f(int x) { return opaque(x); }"),
            ("match_enum", "int f(int x,int v) { if (x) return v; else return 0; }"),
            ("match_three", "int f(int x) { switch(x){ case 0:return 1; case 1:return 2; default:return 3;} }"),
            ("result", "int f(int x) { if (x) return residual(x); else return value(x); }"),
            ("fallthrough", "void f(int x) { if (x) abort(); }"),
        ] {
            let tree = csyntax::parse(c).unwrap();
            let def = csyntax::output_function(&tree,c,"f").unwrap();
            let cg = cfg::build(def,c);
            let rg = graph(&bodies,name);
            let d = ged::distance(&rg,&cg);
            assert_eq!((d.value,d.exact,d.lower_bound),(0,true,0), "{name}: {rg:?} vs {cg:?}");
        }
        // Non-isomorphic equal-size graphs require a real search; neither
        // zero budget nor a relabelled traversal may invent a perfect score.
        let a = graph(&bodies, "counter");
        let b = graph(&bodies, "match_three");
        let exact = ged::distance(&a, &b);
        assert!(exact.exact && exact.value > 0);
        let bounded = ged::distance_with_budget(&a, &b, 0);
        assert_eq!(bounded, ged::distance_with_budget(&a, &b, 0));
        assert!(bounded.lower_bound <= exact.value && exact.value <= bounded.value);
        assert!(bounded.value > 0);
        assert!(
            !bounded.exact,
            "microcase must exercise the approximate search"
        );
        assert!(bounded.lower_bound < bounded.value);
    }

    #[test]
    fn unmatched_and_invalid_bodies_never_produce_graphs() {
        let no = parsed(NO);
        for (source, reason) in [
            (SourceAssociation::Missing, Ineligible::MissingSource),
            (SourceAssociation::Ambiguous, Ineligible::AmbiguousSource),
            (SourceAssociation::Generated, Ineligible::GeneratedBody),
            (
                SourceAssociation::UnsupportedMir,
                Ineligible::UnsupportedMir,
            ),
            (
                SourceAssociation::Unique(body(&no, "branching_closure::{closure#0}")),
                Ineligible::Closure,
            ),
        ] {
            assert_eq!(build(source), Err(reason));
        }
        let mut bad = body(&no, "match_enum").clone();
        bad.kind = BodyKind::Ctfe;
        assert_eq!(
            build(SourceAssociation::Unique(&bad)),
            Err(Ineligible::NonFunction)
        );
        bad.kind = BodyKind::Function;
        bad.blocks.get_mut(&0).unwrap().terminator.normal[0].1 = 99;
        assert_eq!(
            build(SourceAssociation::Unique(&bad)),
            Err(Ineligible::InvalidGraph)
        );
        let mut bad = body(&no, "match_enum").clone();
        // The impossible otherwise block is also targeted by a real arm:
        // do not guess that the real arm is unreachable.
        bad.blocks.get_mut(&0).unwrap().terminator.normal[0].1 = 1;
        assert_eq!(
            build(SourceAssociation::Unique(&bad)),
            Err(Ineligible::UnsupportedTerminator {
                block: 1,
                kind: TerminatorKind::Unreachable
            })
        );
        let mut bad = body(&no, "drop_and_call").clone();
        bad.blocks.get_mut(&0).unwrap().terminator.normal[0].1 = 4;
        assert_eq!(
            build(SourceAssociation::Unique(&bad)),
            Err(Ineligible::InvalidGraph)
        );
    }

    const FORMS: &str = include_str!("../../tests/fixtures/rust/forms_inputs.mir");

    // #196: a call that can only unwind diverges to EXIT; its cleanup edge
    // is dropped like every other unwind edge.
    #[test]
    fn unwind_only_call_diverges_to_exit() {
        let forms = parsed(FORMS);
        let g = graph(&forms, "unwind_only");
        assert_invariants(&g);
        assert_eq!(
            (g.nodes(), &g.edges),
            (4, &vec![(0, 1), (0, 2), (1, 3), (2, 3)])
        );
        let c = "int f(int x) { if (x) abort(); return len(); }";
        let tree = csyntax::parse(c).unwrap();
        let cg = cfg::build(csyntax::output_function(&tree, c, "f").unwrap(), c);
        let d = ged::distance(&g, &cg);
        assert_eq!((d.value, d.exact, d.lower_bound), (0, true, 0), "{cg:?}");
        for name in ["read_static", "read_static_mut"] {
            assert_eq!(graph(&forms, name).edges, vec![(0, 1)], "{name}");
        }
    }

    // #198: an async fn's own body only builds the coroutine, so it gets no
    // (trivial) reference graph; the coroutine body is a closure.
    #[test]
    fn async_fn_is_refused_not_given_a_trivial_graph() {
        let forms = parsed(FORMS);
        for (name, reason) in [
            ("leaf", Ineligible::CoroutineFunction),
            ("awaits", Ineligible::CoroutineFunction),
            ("leaf::{closure#0}", Ineligible::Closure),
            ("awaits::{closure#0}", Ineligible::Closure),
            ("async_block::{closure#0}", Ineligible::Closure),
            ("async_closure::{closure#0}", Ineligible::Closure),
            (
                "async_closure::{closure#0}::{synthetic#0}",
                Ineligible::Closure,
            ),
        ] {
            assert_eq!(
                build(SourceAssociation::Unique(body(&forms, name))),
                Err(reason),
                "{name}"
            );
        }
        // A function that returns an async block or closure: its own body is
        // the source body, the block is opaque in it like a closure.
        for name in ["async_block", "async_closure"] {
            assert_eq!(graph(&forms, name).edges, vec![(0, 1)], "{name}");
        }
        assert_eq!(
            graph(&forms, "ordinary").edges,
            vec![(0, 1), (0, 2), (1, 3), (2, 3)]
        );
        for sig in [
            "fn g(_1: u32) -> {gen fn body of g()} {",
            "fn g(_1: u32) -> {async gen fn body of g()} {",
        ] {
            assert!(coroutine_function(sig), "{sig}");
        }
        for sig in [
            "fn g(_1: u32) -> {async block@a.rs:1:1: 1:9} {",
            "fn g(_1: u32) -> u32 {",
            "fn g(_1: fn() -> {async fn body of h()}) -> u32 {",
        ] {
            assert!(!coroutine_function(sig), "{sig}");
        }
    }

    #[test]
    fn sparse_empty_cycles_and_unreachable_blocks() {
        // Two external entries to a cycle of empty blocks are both real.
        let full = vec![true, false, false, true];
        let reachable = vec![true, true, true, true];
        let sets = |v: &[usize]| v.iter().copied().collect();
        let g = normalize(
            full,
            reachable,
            vec![sets(&[1, 2]), sets(&[2]), sets(&[1]), sets(&[])],
            3,
        )
        .unwrap();
        assert_eq!(g.edges, vec![(0, 1), (0, 2), (1, 2), (2, 1)]);
        assert_invariants(&g);

        let mut b = body(&parsed(NO), "forever").clone();
        let loop_block = b.blocks.remove(&1).unwrap();
        let mut sparse = loop_block.clone();
        sparse.terminator.normal[0].1 = u32::MAX;
        b.blocks.insert(u32::MAX, sparse);
        b.blocks.get_mut(&0).unwrap().terminator.normal[0].1 = u32::MAX;
        b.blocks.insert(1234567, loop_block);
        b.blocks.get_mut(&1234567).unwrap().terminator.normal[0].1 = 1234567;
        let g = build(SourceAssociation::Unique(&b)).unwrap();
        assert_eq!(g.edges, vec![(0, 1), (1, 1)]);
        assert_invariants(&g);
    }
}
