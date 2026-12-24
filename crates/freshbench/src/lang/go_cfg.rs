//! Go source CFG pilot (RFC D3/D4), independent of binary/tool output.
//!
//! The input is a compiler-selected, type-checked Go file. Function literals
//! have their own bodies. Runtime-inserted checks, stack growth and unwinder
//! paths are deliberately absent. A plain `panic` is a possible shadowed
//! identifier: only a call site independently resolved to the builtin may
//! terminate the path. Until corpus preparation supplies those bindings the
//! production Go language gate remains closed.

use std::collections::{BTreeMap, BTreeSet};

use crate::cfg::{Graph, Label};
use tree_sitter::{Node, Parser, Tree};

const ENTRY: u32 = 0;
const EXIT: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsupported(pub String);

type Result<T> = std::result::Result<T, Unsupported>;

pub fn parse(source: &str) -> Result<Tree> {
    let mut p = Parser::new();
    p.set_language(&tree_sitter_go::LANGUAGE.into())
        .map_err(|e| Unsupported(e.to_string()))?;
    p.parse(source, None)
        .ok_or_else(|| Unsupported("parse cancelled".into()))
}

/// Named children without comments. tree-sitter-go 0.25 wraps the statements of
/// a block or case clause in a `statement_list`; the graph rules see through it.
fn children(n: Node<'_>) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    for c in n.named_children(&mut n.walk()) {
        match c.kind() {
            "comment" => {}
            "statement_list" => out.extend(children(c)),
            _ => out.push(c),
        }
    }
    out
}

fn field<'a>(n: Node<'a>, name: &str) -> Result<Node<'a>> {
    n.child_by_field_name(name)
        .ok_or_else(|| Unsupported(format!("missing {}.{name}", n.kind())))
}

fn op(n: Node<'_>) -> Option<&str> {
    n.child_by_field_name("operator").map(|c| c.kind())
}

fn text<'a>(n: Node<'_>, src: &'a str) -> Result<&'a str> {
    src.get(n.byte_range())
        .ok_or_else(|| Unsupported("invalid source range".into()))
}

/// Named definitions and literals, in source order; their byte ranges are
/// identity candidates, not a name-only DWARF join.
pub fn definitions(tree: &Tree) -> Vec<Node<'_>> {
    let mut out = Vec::new();
    let mut todo = vec![tree.root_node()];
    while let Some(n) = todo.pop() {
        if matches!(
            n.kind(),
            "function_declaration" | "method_declaration" | "func_literal"
        ) {
            out.push(n);
        }
        todo.extend(children(n).into_iter().rev());
    }
    out
}

#[derive(Clone)]
struct Scope {
    label: Option<String>,
    break_to: u32,
    continue_to: Option<u32>,
}

struct Builder<'a> {
    source: &'a str,
    panic_calls: &'a BTreeSet<usize>,
    full: Vec<bool>,
    succ: Vec<BTreeSet<u32>>,
    labels: BTreeMap<String, u32>,
    scopes: Vec<Scope>,
}

impl Builder<'_> {
    fn node(&mut self, full: bool, edges: &[u32]) -> u32 {
        let id = self.full.len() as u32;
        self.full.push(full);
        self.succ.push(edges.iter().copied().collect());
        id
    }

    fn edge(&mut self, a: u32, b: u32) {
        self.succ[a as usize].insert(b);
    }

    fn label_name(&self, n: Node<'_>) -> Result<String> {
        Ok(text(n, self.source)?.to_owned())
    }

    fn labels(&mut self, body: Node<'_>) -> Result<()> {
        let mut todo = vec![(body, 0)];
        while let Some((n, depth)) = todo.pop() {
            if depth > 256 {
                return Err(Unsupported("source nesting exceeds 256".into()));
            }
            if n.kind() == "func_literal" {
                continue;
            }
            if n.kind() == "labeled_statement" {
                let name = self.label_name(field(n, "label")?)?;
                let target = self.node(false, &[]);
                if self.labels.insert(name, target).is_some() {
                    return Err(Unsupported("duplicate label".into()));
                }
            }
            todo.extend(children(n).into_iter().map(|c| (c, depth + 1)));
        }
        Ok(())
    }

    fn seq(&mut self, ns: &[Node<'_>], mut next: u32) -> Result<u32> {
        for &n in ns.iter().rev() {
            next = self.stmt(n, next, None)?;
        }
        Ok(next)
    }

    // Values can contain short-circuit expressions even outside conditions.
    // Evaluate subexpressions in source order, with opaque closure bodies.
    fn value(&mut self, n: Node<'_>, next: u32) -> Result<u32> {
        if n.kind() == "func_literal" {
            return Ok(next);
        }
        if n.kind() == "binary_expression" && matches!(op(n), Some("&&" | "||")) {
            let rhs_end = self.node(true, &[next]);
            let rhs = self.value(field(n, "right")?, rhs_end)?;
            let left = field(n, "left")?;
            return if op(n) == Some("&&") {
                self.condition(left, rhs, next)
            } else {
                self.condition(left, next, rhs)
            };
        }
        let mut next = next;
        for c in children(n).into_iter().rev() {
            next = self.value(c, next)?;
        }
        Ok(next)
    }

    fn ordinary(&mut self, n: Node<'_>, next: u32) -> Result<u32> {
        let block = self.node(true, &[next]);
        self.value(n, block)
    }

    fn condition(&mut self, n: Node<'_>, yes: u32, no: u32) -> Result<u32> {
        match n.kind() {
            "parenthesized_expression" => {
                let inner = n
                    .named_child(0)
                    .ok_or_else(|| Unsupported("empty parens".into()))?;
                self.condition(inner, yes, no)
            }
            "binary_expression" if op(n) == Some("&&") => {
                let rhs = self.condition(field(n, "right")?, yes, no)?;
                self.condition(field(n, "left")?, rhs, no)
            }
            "binary_expression" if op(n) == Some("||") => {
                let rhs = self.condition(field(n, "right")?, yes, no)?;
                self.condition(field(n, "left")?, yes, rhs)
            }
            "unary_expression" if op(n) == Some("!") => {
                self.condition(field(n, "operand")?, no, yes)
            }
            // true/false are predeclared identifiers and may be shadowed:
            // without independently resolved constant bindings do not fold.
            _ => {
                let decision = self.node(true, &[yes, no]);
                self.value(n, decision)
            }
        }
    }

    fn stmt(&mut self, n: Node<'_>, next: u32, label: Option<String>) -> Result<u32> {
        match n.kind() {
            "block" => self.seq(&children(n), next),
            "empty_statement" | "type_declaration" | "const_declaration" => Ok(next),
            "return_statement" => self.ordinary(n, EXIT),
            "if_statement" => {
                let yes = self.stmt(field(n, "consequence")?, next, None)?;
                let no = match n.child_by_field_name("alternative") {
                    Some(a) => self.stmt(a, next, None)?,
                    None => next,
                };
                let test = self.condition(field(n, "condition")?, yes, no)?;
                match n.child_by_field_name("initializer") {
                    Some(i) => self.stmt(i, test, None),
                    None => Ok(test),
                }
            }
            "for_statement" => self.loop_stmt(n, next, label),
            "expression_switch_statement" | "type_switch_statement" | "select_statement" => {
                self.switch(n, next, label)
            }
            "labeled_statement" => {
                let name = self.label_name(field(n, "label")?)?;
                let target = *self
                    .labels
                    .get(&name)
                    .ok_or_else(|| Unsupported("unregistered label".into()))?;
                let body = children(n).into_iter().find(|c| c.kind() != "label_name");
                let dest = match body {
                    Some(b) => self.stmt(b, next, Some(name))?,
                    None => next,
                };
                self.edge(target, dest);
                Ok(target)
            }
            "goto_statement" => {
                let name = self.label_name(
                    n.named_child(0)
                        .ok_or_else(|| Unsupported("goto without label".into()))?,
                )?;
                self.labels
                    .get(&name)
                    .copied()
                    .ok_or_else(|| Unsupported("unknown goto label".into()))
            }
            "break_statement" | "continue_statement" => {
                let name = n.named_child(0).map(|c| self.label_name(c)).transpose()?;
                let continuing = n.kind() == "continue_statement";
                let scope = self
                    .scopes
                    .iter()
                    .rev()
                    .find(|s| {
                        (name.is_none() || s.label == name)
                            && (!continuing || s.continue_to.is_some())
                    })
                    .ok_or_else(|| Unsupported(format!("unbound {}", n.kind())))?;
                Ok(if continuing {
                    scope.continue_to.unwrap_or(scope.break_to)
                } else {
                    scope.break_to
                })
            }
            "fallthrough_statement" => Err(Unsupported(
                "fallthrough outside final expression case statement".into(),
            )),
            "expression_statement" => {
                let expr = n
                    .named_child(0)
                    .ok_or_else(|| Unsupported("missing expression".into()))?;
                if expr.kind() == "call_expression" {
                    let mut fun = field(expr, "function")?;
                    while fun.kind() == "parenthesized_expression" {
                        fun = fun
                            .named_child(0)
                            .ok_or_else(|| Unsupported("empty parenthesized callee".into()))?;
                    }
                    if fun.kind() == "identifier" && text(fun, self.source)? == "panic" {
                        if !self.panic_calls.contains(&expr.start_byte()) {
                            return Err(Unsupported("unresolved panic binding".into()));
                        }
                        return self.ordinary(n, EXIT);
                    }
                }
                self.ordinary(n, next)
            }
            // Deferred calls register a cleanup, not an immediate call to its
            // body. Their arguments are evaluated now. Goroutines likewise
            // have no synchronous edge into the called function.
            "defer_statement"
            | "go_statement"
            | "assignment_statement"
            | "short_var_declaration"
            | "var_declaration"
            | "inc_statement"
            | "dec_statement"
            | "send_statement"
            | "receive_statement" => self.ordinary(n, next),
            _ => Err(Unsupported(n.kind().into())),
        }
    }

    fn loop_stmt(&mut self, n: Node<'_>, next: u32, label: Option<String>) -> Result<u32> {
        let header = self.node(false, &[]);
        let body = field(n, "body")?;
        let clause = children(n).into_iter().find(|c| *c != body);
        let mut init = None;
        let mut cond = None;
        let mut range = None;
        let mut post = header;
        if let Some(c) = clause {
            match c.kind() {
                "for_clause" => {
                    init = c.child_by_field_name("initializer");
                    cond = c.child_by_field_name("condition");
                    if let Some(update) = c.child_by_field_name("update") {
                        post = self.stmt(update, header, None)?;
                    }
                }
                "range_clause" => {
                    range = Some(field(c, "right")?);
                    // Source-level iteration (not runtime protocol lowering).
                    post = self.node(true, &[header]);
                    if let Some(left) = c.child_by_field_name("left") {
                        // Assignment targets may themselves contain conditional
                        // evaluation. Do not silently lose that behavior.
                        if children(left).iter().any(|c| c.kind() != "identifier") {
                            return Err(Unsupported("complex range assignment".into()));
                        }
                    }
                }
                _ => cond = Some(c),
            }
        }
        self.scopes.push(Scope {
            label,
            break_to: next,
            continue_to: Some(post),
        });
        let enter = self.stmt(body, post, None)?;
        self.scopes.pop();
        let test = if range.is_some() {
            self.node(true, &[enter, next])
        } else if let Some(c) = cond {
            self.condition(c, enter, next)?
        } else {
            enter
        };
        self.edge(header, test);
        if let Some(r) = range {
            self.ordinary(r, header)
        } else if let Some(i) = init {
            self.stmt(i, header, None)
        } else {
            Ok(header)
        }
    }

    fn switch(&mut self, n: Node<'_>, next: u32, label: Option<String>) -> Result<u32> {
        let cases: Vec<_> = children(n)
            .into_iter()
            .filter(|c| {
                matches!(
                    c.kind(),
                    "expression_case" | "type_case" | "communication_case" | "default_case"
                )
            })
            .collect();
        let expression = n.kind() == "expression_switch_statement";
        let select = n.kind() == "select_statement";
        let tag = n.child_by_field_name("value");
        let mut targets = vec![next; cases.len()];
        let mut default = None;
        self.scopes.push(Scope {
            label,
            break_to: next,
            continue_to: None,
        });
        for (i, &case) in cases.iter().enumerate().rev() {
            let colon = case
                .children(&mut case.walk())
                .find(|x| x.kind() == ":")
                .ok_or_else(|| Unsupported("case without colon".into()))?;
            let mut body: Vec<_> = children(case)
                .into_iter()
                .filter(|c| c.start_byte() >= colon.end_byte())
                .collect();
            let mut dest = next;
            if body
                .last()
                .is_some_and(|c| c.kind() == "fallthrough_statement")
            {
                if !expression || i + 1 == cases.len() {
                    return Err(Unsupported("invalid fallthrough".into()));
                }
                body.pop();
                dest = targets[i + 1];
            }
            targets[i] = self.seq(&body, dest)?;
            if case.kind() == "default_case" && default.replace(targets[i]).is_some() {
                return Err(Unsupported("duplicate default".into()));
            }
        }
        self.scopes.pop();
        let mut enter = default.unwrap_or(next);
        if expression {
            // Go evaluates case expressions in source order; default is only
            // reached if every comparison fails, wherever it is written.
            for (i, &case) in cases.iter().enumerate().rev() {
                if case.kind() == "expression_case" {
                    for value in children(field(case, "value")?).into_iter().rev() {
                        enter = if tag.is_some() {
                            let test = self.node(true, &[targets[i], enter]);
                            self.value(value, test)?
                        } else {
                            self.condition(value, targets[i], enter)?
                        };
                    }
                }
            }
        } else {
            let mut edges = targets;
            if !select && default.is_none() {
                edges.push(next);
            }
            // select{} has no successor; blocked waiting is not a return.
            enter = self.node(true, &edges);
            if select {
                // Communication operands are evaluated before selection.
                // Receive assignments with complex LHS need their own
                // post-selection lowering, not this pilot's simple rule.
                for case in cases
                    .iter()
                    .rev()
                    .filter(|c| c.kind() == "communication_case")
                {
                    let comm = field(*case, "communication")?;
                    if let Some(left) = comm.child_by_field_name("left") {
                        if children(left).iter().any(|c| c.kind() != "identifier") {
                            return Err(Unsupported("complex select receive target".into()));
                        }
                    }
                    enter = self.value(comm, enter)?;
                }
            }
        }
        if let Some(t) = tag {
            enter = self.ordinary(t, enter)?;
        }
        if let Some(i) = n.child_by_field_name("initializer") {
            enter = self.stmt(i, enter, None)?;
        }
        Ok(enter)
    }
}

/// Build one definition, given byte offsets of independently resolved
/// predeclared panic calls. Until a type-checked corpus supplies these, pass
/// an empty set and refuse ambiguous panic calls. This is not yet a DWARF join.
pub fn build(def: Node<'_>, source: &str, panic_calls: &BTreeSet<usize>) -> Result<Graph> {
    if !matches!(
        def.kind(),
        "function_declaration" | "method_declaration" | "func_literal"
    ) || def.has_error()
    {
        return Err(Unsupported("not a parsed Go definition".into()));
    }
    let body = field(def, "body")?;
    let mut b = Builder {
        source,
        panic_calls,
        full: vec![true, true],
        succ: vec![BTreeSet::new(), BTreeSet::new()],
        labels: BTreeMap::new(),
        scopes: Vec::new(),
    };
    b.labels(body)?;
    let root = b.stmt(body, EXIT, None)?;
    b.edge(ENTRY, root);
    Ok(finish(b.full, b.succ))
}

/// The basic-block rule `build` ends with, applied to any raw graph: node 0
/// is the entry, node 1 the exit, `full[i]` says node `i` holds code or a
/// decision (an empty node with one successor is a pass-through), `succ[i]`
/// its successors. Exposed so the test oracle (`tests/go_cfg_oracle.rs`)
/// compares go/cfg's lowering with this module's under one shape rule.
pub fn normalize(full: Vec<bool>, succ: Vec<BTreeSet<u32>>) -> Graph {
    assert!(
        full.len() >= 2 && full.len() == succ.len(),
        "a raw graph needs an entry, an exit and one successor set per node"
    );
    assert!(
        succ.iter().flatten().all(|&s| (s as usize) < full.len()),
        "a successor outside the graph"
    );
    finish(full, succ)
}

/// Remove empty pass-through nodes, drop unreachable nodes, merge chains, renumber.
/// Linear in nodes + edges.
fn finish(full: Vec<bool>, succ: Vec<BTreeSet<u32>>) -> Graph {
    let n = full.len();
    let mut full = full;
    full[ENTRY as usize] = true;
    full[EXIT as usize] = true;
    // 1) empty nodes on a cycle of empty nodes (`for(;;){}`) are kept: that loop is real
    for c in empty_cycles(&full, &succ) {
        full[c] = true;
    }
    // 2) every edge into an empty node goes to the non-empty nodes it reaches (memoized; acyclic now)
    let mut resolved: Vec<Option<BTreeSet<u32>>> = vec![None; n];
    fn resolve(
        e: usize,
        full: &[bool],
        succ: &[BTreeSet<u32>],
        memo: &mut [Option<BTreeSet<u32>>],
    ) -> BTreeSet<u32> {
        if let Some(r) = &memo[e] {
            return r.clone();
        }
        // iterative post-order over empty nodes
        let mut stack = vec![(e, false)];
        while let Some((x, done)) = stack.pop() {
            if memo[x].is_some() {
                continue;
            }
            if done {
                let mut out = BTreeSet::new();
                for &s in &succ[x] {
                    if full[s as usize] {
                        out.insert(s);
                    } else if let Some(r) = &memo[s as usize] {
                        out.extend(r.iter().copied());
                    }
                }
                memo[x] = Some(out);
            } else {
                stack.push((x, true));
                for &s in &succ[x] {
                    if !full[s as usize] && memo[s as usize].is_none() {
                        stack.push((s as usize, false));
                    }
                }
            }
        }
        memo[e].clone().unwrap()
    }
    let mut out: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); n];
    for a in 0..n {
        if !full[a] {
            continue;
        }
        for &s in &succ[a] {
            if full[s as usize] {
                out[a].insert(s);
            } else {
                out[a].extend(resolve(s as usize, &full, &succ, &mut resolved));
            }
        }
    }
    let mut succ = out;
    // 3) reachability from ENTRY; EXIT always stays
    let mut alive = vec![false; n];
    let mut stack = vec![ENTRY];
    while let Some(x) = stack.pop() {
        if alive[x as usize] {
            continue;
        }
        alive[x as usize] = true;
        stack.extend(succ[x as usize].iter().copied());
    }
    alive[EXIT as usize] = true;
    for a in 0..n {
        if !alive[a] {
            succ[a].clear();
        }
    }
    // 4) merge chains: u -> v, u's only successor, v's only predecessor (never EXIT, never into ENTRY)
    let mut preds = vec![0u32; n];
    for a in 0..n {
        for &s in &succ[a] {
            preds[s as usize] += 1;
        }
    }
    for u in 0..n {
        while alive[u] && u != EXIT as usize && succ[u].len() == 1 {
            let v = *succ[u].iter().next().unwrap() as usize;
            if v == u || v == EXIT as usize || v == ENTRY as usize || preds[v] != 1 {
                break;
            }
            let mut moved = std::mem::take(&mut succ[v]);
            if moved.remove(&(v as u32)) {
                moved.insert(u as u32); // v's self-loop becomes u's
            }
            succ[u] = moved;
            alive[v] = false;
        }
    }
    // 5) renumber: ENTRY, then DFS preorder visiting successors in id order, EXIT last
    let mut order: Vec<usize> = Vec::new();
    let mut seen = vec![false; n];
    let mut st = vec![ENTRY as usize];
    while let Some(x) = st.pop() {
        if seen[x] || !alive[x] || x == EXIT as usize {
            continue;
        }
        seen[x] = true;
        order.push(x);
        for &s in succ[x].iter().rev() {
            st.push(s as usize);
        }
    }
    order.push(EXIT as usize);
    let mut id = vec![u32::MAX; n];
    for (i, &x) in order.iter().enumerate() {
        id[x] = i as u32;
    }
    let labels = order
        .iter()
        .map(|&x| match x as u32 {
            ENTRY => Label::Entry,
            EXIT => Label::Exit,
            _ => Label::Block,
        })
        .collect();
    let mut edges: Vec<(u32, u32)> = Vec::new();
    for &x in &order {
        for &s in &succ[x] {
            if id[s as usize] != u32::MAX {
                edges.push((id[x], id[s as usize]));
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    Graph { labels, edges }
}

/// Empty nodes that lie on a cycle made only of empty nodes (Tarjan SCC, iterative).
fn empty_cycles(full: &[bool], succ: &[BTreeSet<u32>]) -> Vec<usize> {
    let n = full.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on = vec![false; n];
    let mut st: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    let mut next = 0usize;
    for root in 0..n {
        if full[root] || index[root] != usize::MAX {
            continue;
        }
        let mut call: Vec<(usize, Vec<usize>, usize)> = Vec::new();
        let kids = |v: usize| -> Vec<usize> {
            succ[v]
                .iter()
                .map(|&s| s as usize)
                .filter(|&s| !full[s])
                .collect()
        };
        index[root] = next;
        low[root] = next;
        next += 1;
        st.push(root);
        on[root] = true;
        call.push((root, kids(root), 0));
        while let Some((v, ks, i)) = call.last_mut() {
            let v = *v;
            if *i < ks.len() {
                let w = ks[*i];
                *i += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    st.push(w);
                    on[w] = true;
                    let kw = kids(w);
                    call.push((w, kw, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                call.pop();
                if let Some((p, _, _)) = call.last() {
                    let p = *p;
                    low[p] = low[p].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut comp = Vec::new();
                    loop {
                        let w = st.pop().unwrap();
                        on[w] = false;
                        comp.push(w);
                        if w == v {
                            break;
                        }
                    }
                    let cyclic = comp.len() > 1 || succ[v].contains(&(v as u32));
                    if cyclic {
                        out.extend(comp);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(body: &str) -> Graph {
        let source = format!("package p\nfunc f(a,b bool) int {{ {body} }}\n");
        let t = parse(&source).unwrap();
        let defs = definitions(&t);
        assert!(!t.root_node().has_error(), "{}", t.root_node().to_sexp());
        build(defs[0], &source, &BTreeSet::new()).unwrap()
    }

    #[test]
    fn control_and_short_circuit() {
        let plain = graph("if a { return 1 }; return 0");
        assert_eq!((plain.nodes(), plain.edges.len()), (4, 4));
        let and = graph("if a && b { return 1 }; return 0");
        assert_eq!((and.nodes(), and.edges.len()), (5, 6));
        assert_eq!(and, graph("if a { if b { return 1 } }; return 0"));
        assert!(graph("x := a && b; _ = x; return 0").nodes() > 2);
    }

    #[test]
    fn loops_and_labelled_jumps() {
        let loop_graph = graph("for { if a { break }; if b { continue } }; return 1");
        assert!(loop_graph.edges.iter().any(|(a, b)| b <= a));
        let label = graph(
            "outer: for i:=0; i<3; i++ { for { if a { continue outer }; break outer } }; return 0",
        );
        assert!(label.edges.iter().any(|(a, b)| b <= a));
        let ranges = graph("for _,v := range []int{1,2} { if v>1 { break } }; return 0");
        assert!(ranges.edges.iter().any(|(a, b)| b <= a));
        let jump = graph("if a { goto done }; b = false; done: return 0");
        assert!(jump.nodes() >= 3);
        let forever = graph("for {}");
        assert!(forever.edges.iter().any(|(a, b)| b <= a));
        assert!(!forever
            .edges
            .iter()
            .any(|(_, b)| *b == forever.nodes() as u32 - 1));
    }

    #[test]
    fn switches_select_and_default() {
        let branch = graph("switch { case a: return 1; case b: return 2; default: return 3 }");
        assert_eq!((branch.nodes(), branch.edges.len()), (6, 7));
        let fallthrough =
            graph("switch 1 { case 1: a=false; fallthrough; case 2: return 2 }; return 0");
        assert!(fallthrough.nodes() > 2);
        let type_switch = graph(
            "var x any; switch x.(type) { case int: return 1; case bool: return 2; default: return 0 }",
        );
        assert_eq!(type_switch.edges.iter().filter(|(a, _)| *a == 0).count(), 3);
        let select = graph("var ch chan int; select { case <-ch: return 1; default: return 0 }");
        assert_eq!(select.edges.iter().filter(|(a, _)| *a == 0).count(), 2);
        assert!(graph("select {}").edges.is_empty());
    }

    #[test]
    fn closure_and_defer_are_not_parent_control_flow() {
        let source = "package p\nfunc f(a bool) { defer func(){ if a { println(1) } }(); go func(){ if a { println(2) } }() }";
        let t = parse(source).unwrap();
        let defs = definitions(&t);
        assert_eq!(defs.len(), 3);
        assert_eq!(build(defs[0], source, &BTreeSet::new()).unwrap().nodes(), 2);
        assert!(build(defs[1], source, &BTreeSet::new()).unwrap().nodes() > 2);
    }

    #[test]
    fn panic_requires_resolution_and_only_immediate_call_exits() {
        let source = "package p\nfunc f(a bool) { if a { panic(1) }; println(2) }";
        let t = parse(source).unwrap();
        let d = definitions(&t)[0];
        assert_eq!(
            build(d, source, &BTreeSet::new()),
            Err(Unsupported("unresolved panic binding".into()))
        );
        let resolved = BTreeSet::from([source.find("panic(1)").unwrap()]);
        let g = build(d, source, &resolved).unwrap();
        assert!(g.nodes() >= 3);
        let source = "package p\nfunc f(){ (panic)(1); println(2) }";
        let t = parse(source).unwrap();
        let d = definitions(&t)[0];
        assert_eq!(
            build(d, source, &BTreeSet::new()),
            Err(Unsupported("unresolved panic binding".into()))
        );
        let resolved = BTreeSet::from([source.find("(panic)").unwrap()]);
        assert_eq!(build(d, source, &resolved).unwrap().nodes(), 2);
        let source = "package p\nfunc f(){ defer panic(0); println(1) }";
        let t = parse(source).unwrap();
        assert_eq!(
            build(definitions(&t)[0], source, &BTreeSet::new())
                .unwrap()
                .nodes(),
            2
        );
    }

    #[test]
    fn normalize_is_the_rule_build_ends_with() {
        // entry -> decision -> (then -> join, join); join -> exit, with an
        // empty pass-through on the else edge
        let full = vec![true, true, true, true, false, true];
        let succ = vec![
            BTreeSet::from([2]),
            BTreeSet::new(),
            BTreeSet::from([3, 4]),
            BTreeSet::from([5]),
            BTreeSet::from([5]),
            BTreeSet::from([1]),
        ];
        let g = normalize(full, succ);
        let built = graph("if a { b = false }; return 0");
        // numbering follows node ids, so compare the shape
        assert_eq!(
            crate::ged::isomorphic(&g, &built, crate::ged::ISO_CAP),
            Some(true)
        );
        assert_eq!((g.nodes(), g.edges.len()), (4, 4));
    }

    #[test]
    #[should_panic(expected = "a successor outside the graph")]
    fn normalize_refuses_a_dangling_successor() {
        normalize(vec![true, true], vec![BTreeSet::from([7]), BTreeSet::new()]);
    }

    #[test]
    fn malformed_and_unbound_constructs_fail_closed() {
        for source in [
            "package p\nfunc f(){ if }",
            "package p\nfunc f(){ goto nope }",
            "package p\nfunc f(){ break }",
        ] {
            let t = parse(source).unwrap();
            assert!(
                build(definitions(&t)[0], source, &BTreeSet::new()).is_err(),
                "{source}"
            );
        }
    }
}
