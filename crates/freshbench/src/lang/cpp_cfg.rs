//! The control-flow graph of a C++ function: FreshBench's reference for a C++
//! row, built from the preprocessed source with tree-sitter-cpp.
//!
//! The graph is the one `cfg.rs` defines for C (basic blocks, ENTRY, EXIT,
//! `&&` `||` `?:` as control flow, empty blocks removed and chains merged), so
//! `ged.rs` compares it with a decompiler's C unchanged. What C++ adds is
//! decided here on purpose, one construct at a time (RFC D3-D5, section 3.1):
//!
//! * `if`, `while` and `switch` conditions are a `condition_clause`, with an
//!   optional initializer statement; its value, or the initializer of a
//!   declaration used as the condition, is what decides.
//! * A range-based `for` is a loop: the range expression is evaluated, a test
//!   decides whether another element is left, the body runs, an advance block
//!   follows and the test runs again.
//! * `try { A } catch (...) { B }` is `A`. **Handlers are not in the
//!   reference** (D5): no path of the machine code reaches them except the
//!   unwinder's, and no decompiler prints them. `throw` ends the path at EXIT
//!   like a call to `abort`.
//! * A lambda is another function: its body is opaque to the function that
//!   contains it (RFC section 4, rule 4), exactly as the branches of a class
//!   defined in a body are.
//! * Constructor member initializers run before the body and are statements.
//!
//! What is not modelled is **refused, never skipped**: a construct this
//! builder has no rule for makes the function ineligible
//! (`Err(Unsupported)`: coroutines, SEH, `if constexpr`, statement
//! expressions, any statement kind not listed), as the README does for a
//! missing line mapping. The reference is built from source only: nothing of
//! a binary, a DWARF function or a tool's output is read here.
//!
//! The block-building code is `cfg.rs`'s, adapted to this grammar, and the
//! normalization at the end (`finish`) is a copy: a copy is cheaper than an
//! edit of a file that every C row's identity depends on. A test builds C
//! snippets with both and requires the same graph.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::cfg::{Graph, Label, NORETURN};

/// Calls to these end the path at EXIT (`cfg::NORETURN` and the C++ ones).
const NORETURN_CXX: &[&str] = &[
    "terminate",
    "unreachable",
    "__cxa_throw",
    "__throw_bad_alloc",
];

/// Statement kinds that are no code.
const NOOP: &[&str] = &[
    "comment",
    ";",
    "{",
    "}",
    "type_definition",
    "struct_specifier",
    "class_specifier",
    "enum_specifier",
    "union_specifier",
    "alias_declaration",
    "using_declaration",
    "static_assert_declaration",
    "namespace_alias_definition",
    "template_declaration",
    "concept_definition",
    "attribute_declaration",
    "preproc_call",
    "preproc_def",
    "preproc_function_def",
    "preproc_include",
];

/// A construct without a rule: the function is not a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsupported(pub String);

struct B<'s> {
    src: &'s str,
    /// per node: has a statement (non-empty)
    full: Vec<bool>,
    succ: Vec<BTreeSet<u32>>,
    labels: BTreeMap<String, u32>,
    breaks: Vec<u32>,
    continues: Vec<u32>,
    switches: Vec<(u32, bool)>, // (switch node, has default)
    unsupported: Option<String>,
}

const ENTRY: u32 = 0;
const EXIT: u32 = 1;

fn text<'a>(n: Node, src: &'a str) -> &'a str {
    &src[n.byte_range()]
}

fn named_children(n: Node<'_>) -> Vec<Node<'_>> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

fn has_token(n: Node, kind: &str) -> bool {
    let mut c = n.walk();
    let found = n.children(&mut c).any(|k| k.kind() == kind);
    found
}

impl<'s> B<'s> {
    fn new(src: &'s str) -> Self {
        B {
            src,
            full: vec![false, false],
            succ: vec![BTreeSet::new(), BTreeSet::new()],
            labels: BTreeMap::new(),
            breaks: vec![],
            continues: vec![],
            switches: vec![],
            unsupported: None,
        }
    }

    fn refuse(&mut self, what: &str) {
        self.unsupported.get_or_insert_with(|| what.to_string());
    }

    fn node(&mut self, full: bool) -> u32 {
        self.full.push(full);
        self.succ.push(BTreeSet::new());
        (self.full.len() - 1) as u32
    }

    fn edge(&mut self, a: u32, b: u32) {
        self.succ[a as usize].insert(b);
    }

    /// A block holding one statement, entered from `cur` (unreachable if None).
    fn stmt_node(&mut self, cur: Option<u32>) -> u32 {
        let n = self.node(true);
        if let Some(c) = cur {
            self.edge(c, n);
        }
        n
    }

    fn label(&mut self, name: &str) -> u32 {
        if let Some(&n) = self.labels.get(name) {
            return n;
        }
        let n = self.node(false);
        self.labels.insert(name.to_string(), n);
        n
    }

    /// The expression that decides a condition and the point control is at once
    /// it has run its initializer. A `condition_clause` has an optional
    /// initializer statement and a value; a declaration used as the value
    /// (`while (auto p = next())`) decides by its initializer.
    fn decide<'t>(&mut self, c: Node<'t>, cur: Option<u32>) -> (Option<u32>, Option<Node<'t>>) {
        if c.kind() != "condition_clause" {
            return (cur, Some(c));
        }
        let mut cur = cur;
        if let Some(init) = c.child_by_field_name("initializer") {
            cur = self.init_statement(init, cur);
        }
        let value = c.child_by_field_name("value").and_then(|v| {
            if v.kind() == "declaration" {
                v.child_by_field_name("value")
                    .or_else(|| declarator_value(v))
            } else {
                Some(v)
            }
        });
        (cur, value)
    }

    /// `init_statement`: a declaration or an expression statement.
    fn init_statement(&mut self, init: Node, cur: Option<u32>) -> Option<u32> {
        let mut cur = cur;
        for ch in named_children(init) {
            cur = self.stmt(ch, cur);
        }
        cur
    }

    /// Branch on what `c` decides from `cur`, to `t` (true) / `f` (false).
    fn branch_on(&mut self, c: Option<Node>, cur: Option<u32>, t: u32, f: u32) {
        match c {
            Some(v) => self.cond(v, cur, t, f),
            None => self.branch(cur, t, f),
        }
    }

    /// Statement; returns where control continues (None: it does not fall through).
    fn stmt(&mut self, n: Node, cur: Option<u32>) -> Option<u32> {
        match n.kind() {
            "compound_statement" => {
                let mut cur = cur;
                for ch in named_children(n) {
                    cur = self.stmt(ch, cur);
                }
                cur
            }
            "if_statement" => {
                if has_token(n, "constexpr") {
                    // only the branch that is taken is compiled
                    self.refuse("if_constexpr");
                }
                let then_n = self.node(false);
                let else_n = self.node(false);
                let after = self.node(false);
                match n.child_by_field_name("condition") {
                    Some(c) => {
                        let (cur, v) = self.decide(c, cur);
                        self.branch_on(v, cur, then_n, else_n);
                    }
                    None => {
                        if let Some(x) = cur {
                            self.edge(x, then_n);
                        }
                    }
                }
                if let Some(t) = n.child_by_field_name("consequence") {
                    if let Some(e) = self.stmt(t, Some(then_n)) {
                        self.edge(e, after);
                    }
                } else {
                    self.edge(then_n, after);
                }
                match n.child_by_field_name("alternative") {
                    Some(alt) => {
                        let body = if alt.kind() == "else_clause" {
                            alt.named_child(0)
                        } else {
                            Some(alt)
                        };
                        match body.map(|b| self.stmt(b, Some(else_n))) {
                            Some(Some(e)) => self.edge(e, after),
                            Some(None) => {}
                            None => self.edge(else_n, after),
                        }
                    }
                    None => self.edge(else_n, after),
                }
                Some(after)
            }
            "while_statement" => {
                let header = self.node(false);
                let body = self.node(false);
                let after = self.node(false);
                if let Some(x) = cur {
                    self.edge(x, header);
                }
                match n.child_by_field_name("condition") {
                    Some(c) => {
                        let (cur, v) = self.decide(c, Some(header));
                        self.branch_on(v, cur, body, after);
                    }
                    None => self.edge(header, body),
                }
                self.loop_body(n.child_by_field_name("body"), body, header, after);
                Some(after)
            }
            "do_statement" => {
                let body = self.node(false);
                let cond_n = self.node(false);
                let after = self.node(false);
                if let Some(x) = cur {
                    self.edge(x, body);
                }
                self.loop_body(n.child_by_field_name("body"), body, cond_n, after);
                match n.child_by_field_name("condition") {
                    Some(c) => {
                        let (cur, v) = self.decide(c, Some(cond_n));
                        self.branch_on(v, cur, body, after);
                    }
                    None => self.edge(cond_n, after),
                }
                Some(after)
            }
            "for_statement" => {
                let mut cur = cur;
                if let Some(init) = n.child_by_field_name("initializer") {
                    cur = match init.kind() {
                        "declaration" => self.stmt(init, cur),
                        "init_statement" => self.init_statement(init, cur),
                        _ => self.expr_stmt(init, cur),
                    };
                }
                let header = self.node(false);
                let body = self.node(false);
                let update = self.node(false);
                let after = self.node(false);
                if let Some(x) = cur {
                    self.edge(x, header);
                }
                match n.child_by_field_name("condition") {
                    Some(c) => {
                        let (cur, v) = self.decide(c, Some(header));
                        self.branch_on(v, cur, body, after);
                    }
                    None => self.edge(header, body),
                }
                self.loop_body(n.child_by_field_name("body"), body, update, after);
                let mut u = Some(update);
                if let Some(upd) = n.child_by_field_name("update") {
                    u = self.expr_stmt(upd, u);
                }
                if let Some(u) = u {
                    self.edge(u, header);
                }
                Some(after)
            }
            "for_range_loop" => {
                // init; evaluate the range (begin/end); test; body; advance; test
                let mut cur = cur;
                if let Some(init) = n.child_by_field_name("initializer") {
                    cur = self.init_statement(init, cur);
                }
                if let Some(range) = n.child_by_field_name("right") {
                    cur = self.expr_stmt(range, cur);
                }
                let header = self.node(false);
                let body = self.node(false);
                let advance = self.node(false);
                let after = self.node(false);
                if let Some(x) = cur {
                    self.edge(x, header);
                }
                // "is there another element": one test, a branch
                let test = self.stmt_node(Some(header));
                self.edge(test, body);
                self.edge(test, after);
                self.loop_body(n.child_by_field_name("body"), body, advance, after);
                let adv = self.stmt_node(Some(advance));
                self.edge(adv, header);
                Some(after)
            }
            "switch_statement" => {
                let mut cur = cur;
                if let Some(c) = n.child_by_field_name("condition") {
                    let (c2, v) = self.decide(c, cur);
                    cur = c2;
                    if let Some(v) = v {
                        cur = self.expr(v, cur);
                    }
                }
                let sw = self.stmt_node(cur);
                let after = self.node(false);
                self.switches.push((sw, false));
                self.breaks.push(after);
                let end = n
                    .child_by_field_name("body")
                    .and_then(|b| self.stmt(b, None));
                self.breaks.pop();
                let (_, has_default) = self.switches.pop().unwrap();
                if let Some(e) = end {
                    self.edge(e, after);
                }
                if !has_default {
                    self.edge(sw, after);
                }
                Some(after)
            }
            "case_statement" => {
                let target = self.node(false);
                if let Some(x) = cur {
                    self.edge(x, target); // fall-through from the previous case
                }
                if let Some(top) = self.switches.last_mut() {
                    if n.child_by_field_name("value").is_none() {
                        top.1 = true;
                    }
                    let sw = top.0;
                    self.edge(sw, target);
                }
                let mut cur = Some(target);
                let value = n.child_by_field_name("value").map(|v| v.id());
                for ch in named_children(n) {
                    if Some(ch.id()) == value {
                        continue;
                    }
                    cur = self.stmt(ch, cur);
                }
                cur
            }
            "labeled_statement" => {
                let name = n
                    .child_by_field_name("label")
                    .map(|l| text(l, self.src).to_string())
                    .unwrap_or_default();
                let l = self.label(&name);
                if let Some(x) = cur {
                    self.edge(x, l);
                }
                let label_id = n.child_by_field_name("label").map(|l| l.id());
                let mut cur = Some(l);
                for ch in named_children(n) {
                    if Some(ch.id()) != label_id {
                        cur = self.stmt(ch, cur);
                    }
                }
                cur
            }
            "goto_statement" => {
                // a jump is an edge, not a block
                if let (Some(c), Some(l)) = (cur, n.child_by_field_name("label")) {
                    let t = self.label(text(l, self.src));
                    self.edge(c, t);
                }
                None
            }
            "return_statement" => match n.named_child(0) {
                Some(v) => {
                    let c = self.expr(v, cur);
                    let s = self.stmt_node(c);
                    self.edge(s, EXIT);
                    None
                }
                None => {
                    if let Some(c) = cur {
                        self.edge(c, EXIT);
                    }
                    None
                }
            },
            // a throw ends the path like a call to abort (RFC D5): the handler
            // is reached only by the unwinder and is not in the reference
            "throw_statement" => {
                let c = match n.named_child(0) {
                    Some(v) => self.expr(v, cur),
                    None => cur,
                };
                let s = self.stmt_node(c);
                self.edge(s, EXIT);
                None
            }
            // `try { A } catch ...`: A. The handlers are not code any path of
            // the machine reaches except the unwinder's (RFC D5).
            "try_statement" => match n.child_by_field_name("body") {
                Some(b) => self.stmt(b, cur),
                None => cur,
            },
            "break_statement" | "continue_statement" => {
                let t = if n.kind() == "break_statement" {
                    self.breaks.last()
                } else {
                    self.continues.last()
                };
                if let (Some(c), Some(&t)) = (cur, t) {
                    self.edge(c, t);
                }
                None
            }
            "expression_statement" => match n.named_child(0) {
                Some(e) => self.expr_stmt(e, cur),
                None => cur, // `;`
            },
            "attributed_statement" => {
                let mut cur = cur;
                for ch in named_children(n) {
                    cur = self.stmt(ch, cur);
                }
                cur
            }
            "declaration" => {
                // only initialized declarators are code
                let mut cur = cur;
                for d in named_children(n) {
                    if d.kind() == "init_declarator" {
                        if let Some(v) = d.child_by_field_name("value") {
                            cur = self.expr_stmt(v, cur);
                        }
                    }
                }
                cur
            }
            // the compiler's own rewriting of the function: another function
            "co_return_statement" | "co_yield_statement" => {
                self.refuse("coroutine");
                Some(self.stmt_node(cur))
            }
            "seh_try_statement" | "seh_leave_statement" => {
                self.refuse("seh");
                Some(self.stmt_node(cur))
            }
            k if NOOP.contains(&k) => cur,
            other => {
                // no rule for this statement: the function is refused
                self.refuse(other);
                Some(self.stmt_node(cur))
            }
        }
    }

    fn loop_body(&mut self, body: Option<Node>, entry: u32, cont: u32, after: u32) {
        self.breaks.push(after);
        self.continues.push(cont);
        let end = match body {
            Some(b) => self.stmt(b, Some(entry)),
            None => Some(entry),
        };
        self.breaks.pop();
        self.continues.pop();
        if let Some(e) = end {
            self.edge(e, cont);
        }
    }

    /// An expression evaluated for effect: one statement block plus any control flow inside it.
    fn expr_stmt(&mut self, e: Node, cur: Option<u32>) -> Option<u32> {
        let c = self.expr(e, cur);
        if self.is_noreturn_call(e) {
            let s = self.stmt_node(c);
            self.edge(s, EXIT);
            return None;
        }
        Some(self.stmt_node(c))
    }

    fn is_noreturn_call(&self, e: Node) -> bool {
        let e = strip_parens(e);
        if e.kind() != "call_expression" {
            return false;
        }
        let Some(f) = e.child_by_field_name("function") else {
            return false;
        };
        // `abort()`, `std::abort()`, `::exit(1)`: the called name
        let name = match f.kind() {
            "identifier" => text(f, self.src),
            "qualified_identifier" => match f.child_by_field_name("name") {
                Some(n) if n.kind() == "identifier" => text(n, self.src),
                _ => return false,
            },
            _ => return false,
        };
        NORETURN.contains(&name) || NORETURN_CXX.contains(&name)
    }

    /// Control flow inside an expression (`&&`, `||`, `?:`); returns the join.
    fn expr(&mut self, e: Node, cur: Option<u32>) -> Option<u32> {
        match e.kind() {
            "binary_expression" if matches!(op(e), Some("&&" | "and" | "||" | "or")) => {
                let t = self.node(false);
                let f = self.node(false);
                let join = self.node(false);
                self.cond(e, cur, t, f);
                self.edge(t, join);
                self.edge(f, join);
                Some(join)
            }
            "conditional_expression" => {
                let t = self.node(false);
                let f = self.node(false);
                let join = self.node(false);
                match e.child_by_field_name("condition") {
                    Some(c) => self.cond(c, cur, t, f),
                    None => {
                        if let Some(x) = cur {
                            self.edge(x, t);
                        }
                    }
                }
                for (arm, start) in [("consequence", t), ("alternative", f)] {
                    let mut c = Some(start);
                    if let Some(a) = e.child_by_field_name(arm) {
                        c = self.expr(a, c);
                        if self.is_noreturn_call(a) {
                            let s = self.stmt_node(c);
                            self.edge(s, EXIT);
                            c = None;
                        } else {
                            c = Some(self.stmt_node(c));
                        }
                    }
                    if let Some(x) = c {
                        self.edge(x, join);
                    }
                }
                Some(join)
            }
            "sizeof_expression" | "alignof_expression" | "offsetof_expression" | "decltype" => cur,
            // another function: its branches are not this function's (RFC section 4)
            "lambda_expression" => cur,
            "co_await_expression" | "co_yield_expression" => {
                self.refuse("coroutine");
                cur
            }
            // a GNU statement expression holds statements inside an expression
            "compound_statement" => {
                self.refuse("statement_expression");
                cur
            }
            _ => {
                let mut cur = cur;
                for ch in named_children(e) {
                    cur = self.expr(ch, cur);
                }
                cur
            }
        }
    }

    /// Branch on `c` from `cur` to `t` (true) / `f` (false).
    fn cond(&mut self, c: Node, cur: Option<u32>, t: u32, f: u32) {
        let c = strip_parens(c);
        match c.kind() {
            "binary_expression" if matches!(op(c), Some("&&" | "and")) => {
                let mid = self.node(false);
                if let Some(l) = c.child_by_field_name("left") {
                    self.cond(l, cur, mid, f);
                }
                if let Some(r) = c.child_by_field_name("right") {
                    self.cond(r, Some(mid), t, f);
                }
            }
            "binary_expression" if matches!(op(c), Some("||" | "or")) => {
                let mid = self.node(false);
                if let Some(l) = c.child_by_field_name("left") {
                    self.cond(l, cur, t, mid);
                }
                if let Some(r) = c.child_by_field_name("right") {
                    self.cond(r, Some(mid), t, f);
                }
            }
            "unary_expression" if matches!(op(c), Some("!" | "not")) => {
                match c.child_by_field_name("argument") {
                    Some(a) => self.cond(a, cur, f, t),
                    None => self.branch(cur, t, f),
                }
            }
            "comma_expression" => {
                // (a, b): a for effect, b decides
                let mut cc = cur;
                if let Some(l) = c.child_by_field_name("left") {
                    cc = self.expr_stmt(l, cc);
                }
                match c.child_by_field_name("right") {
                    Some(r) => self.cond(r, cc, t, f),
                    None => self.branch(cc, t, f),
                }
            }
            _ => match literal_truth(c, self.src) {
                Some(true) => {
                    let cc = self.expr(c, cur);
                    if let Some(x) = cc {
                        self.edge(x, t);
                    }
                }
                Some(false) => {
                    let cc = self.expr(c, cur);
                    if let Some(x) = cc {
                        self.edge(x, f);
                    }
                }
                None => {
                    let cc = self.expr(c, cur);
                    let b = self.stmt_node(cc);
                    self.edge(b, t);
                    self.edge(b, f);
                }
            },
        }
    }

    fn branch(&mut self, cur: Option<u32>, t: u32, f: u32) {
        let b = self.stmt_node(cur);
        self.edge(b, t);
        self.edge(b, f);
    }
}

/// The initializer of a declaration used as a condition when tree-sitter
/// puts it in a declarator (`while (T x = f())`).
fn declarator_value<'t>(decl: Node<'t>) -> Option<Node<'t>> {
    named_children(decl)
        .into_iter()
        .find(|d| d.kind() == "init_declarator")
        .and_then(|d| d.child_by_field_name("value"))
}

fn op<'a>(n: Node<'a>) -> Option<&'static str> {
    n.child_by_field_name("operator").map(|o| o.kind())
}

fn strip_parens(mut n: Node) -> Node {
    while n.kind() == "parenthesized_expression" {
        match n.named_child(0) {
            Some(c) => n = c,
            None => break,
        }
    }
    n
}

fn literal_truth(n: Node, src: &str) -> Option<bool> {
    let n = strip_parens(n);
    match n.kind() {
        "true" => Some(true),
        "false" => Some(false),
        "number_literal" => crate::csyntax::int_value(text(n, src)).map(|v| v != 0),
        "cast_expression" => n
            .child_by_field_name("value")
            .and_then(|v| literal_truth(v, src)),
        _ => None,
    }
}

/// CFG of a `function_definition` node, or the construct that has no rule.
pub fn build(def: Node, src: &str) -> Result<Graph, Unsupported> {
    let mut b = B::new(src);
    // constructor member initializers run before the body
    let mut cur = Some(ENTRY);
    let mut c = def.walk();
    let inits: Vec<Node> = def
        .children(&mut c)
        .filter(|k| k.kind() == "field_initializer_list")
        .collect();
    for list in inits {
        for fi in named_children(list) {
            if fi.kind() == "field_initializer" {
                for a in named_children(fi) {
                    if a.kind() == "argument_list" || a.kind() == "initializer_list" {
                        cur = b.expr_stmt(a, cur);
                    }
                }
            }
        }
    }
    let end = match def.child_by_field_name("body") {
        Some(body) => b.stmt(body, cur),
        None => cur,
    };
    if let Some(e) = end {
        b.edge(e, EXIT);
    }
    if let Some(what) = b.unsupported {
        return Err(Unsupported(what));
    }
    Ok(finish(b.full, b.succ))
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
    use crate::lang::cpp_syntax;

    fn cpp(src: &str, name: &str) -> Result<Graph, Unsupported> {
        let t = cpp_syntax::parse(src).unwrap();
        let defs = cpp_syntax::definitions(&t);
        let d = defs
            .iter()
            .find(|d| cpp_syntax::last_segment(d.name_text(src)) == name)
            .unwrap_or_else(|| panic!("no {name} in {src}"));
        let node = d.node(&t).unwrap();
        assert!(!node.has_error(), "parse error in {src}");
        build(node, src)
    }

    fn c(src: &str, name: &str) -> Graph {
        let t = crate::csyntax::parse(src).unwrap();
        let defs = crate::csyntax::definitions(&t, src);
        crate::cfg::build(defs[name].unwrap(), src)
    }

    fn shape(g: &Graph) -> (usize, usize) {
        (g.nodes(), g.edges.len())
    }

    #[test]
    fn a_c_function_has_the_same_graph_from_either_builder() {
        // the copy of the C builder, adapted: for what the C grammar can say, the same graph
        for src in [
            "int f(int a){ if (a) return 1; return 0; }",
            "int f(int a, int b){ if (a && b) return 1; return 0; }",
            "int f(int a, int b){ if (a || (b && !a)) return 1; else return 2; }",
            "int f(int n){ int s = 0; while (n > 0) { s += n; n--; } return s; }",
            "int f(int n){ int s = 0; do { s++; if (s > n) break; } while (1); return s; }",
            "int f(int n){ int s = 0; for (int i = 0; i < n; i++) { if (i == 3) continue; s += i; } return s; }",
            "int f(int k){ switch (k) { case 0: return 10; case 1: case 2: k++; default: return k; } }",
            "int f(int k){ switch (k) { case 0: return 1; case 1: return 2; } return 0; }",
            "int f(int a){ if (a) goto out; a++; out: return a; }",
            "int f(int a, int b){ return a ? b : (a || b ? 1 : 2); }",
            "int f(int a){ for (;;) { if (a) break; } return a; }",
            "int f(int a){ abort(); return a; }",
            "int f(int a){ while (a) { if (a == 3) exit(1); a--; } return 0; }",
            "int f(int a){ int x = a && g(a); return x; }",
        ] {
            assert_eq!(cpp(src, "f").unwrap(), c(src, "f"), "{src}");
        }
    }

    #[test]
    fn a_condition_clause_does_not_hide_short_circuit() {
        // the probe's case: with the C grammar over C++ text this was 6 nodes
        let g = cpp("int f(int a,int b){ if (a && b) return 1; return 0; }", "f").unwrap();
        assert_eq!(shape(&g), (5, 6));
        let g = cpp(
            "int f(int a,int b){ while (a and b) { a--; } return a; }",
            "f",
        )
        .unwrap();
        assert_eq!(
            g,
            c(
                "int f(int a,int b){ while (a && b) { a--; } return a; }",
                "f"
            )
        );
        // `not` is `!`
        assert_eq!(
            cpp(
                "int f(int a,int b){ if (not a || b) return 1; return 0; }",
                "f"
            )
            .unwrap(),
            c(
                "int f(int a,int b){ if (!a || b) return 1; return 0; }",
                "f"
            )
        );
    }

    #[test]
    fn an_initializer_runs_before_the_condition_and_a_declared_condition_decides_by_its_value() {
        let with_init = cpp(
            "int f(int a, int b){ if (int x = g(a); x > 1 && b) { return 1; } return 0; }",
            "f",
        )
        .unwrap();
        let plain = c(
            "int f(int a, int b){ int x = g(a); if (x > 1 && b) { return 1; } return 0; }",
            "f",
        );
        assert_eq!(with_init, plain);
        let declared = cpp(
            "int f(){ while (auto p = next()) { use(p); } return 0; }",
            "f",
        )
        .unwrap();
        assert_eq!(
            declared,
            c("int f(){ while (next()) { use(1); } return 0; }", "f")
        );
        // switch with an initializer
        let s = cpp(
            "int f(int a){ switch (int k = a + 1; k) { case 1: return 1; default: return 0; } }",
            "f",
        )
        .unwrap();
        assert!(s.nodes() > 2);
    }

    #[test]
    fn a_range_for_is_a_loop() {
        let r = cpp("void f(V& v){ for (auto x : v) { h(x); } }", "f").unwrap();
        // the control flow of `while (more) { h(x); advance }`, the same shape
        let w = c("void f(int it){ while (it) { h(it); it++; } }", "f");
        assert_eq!(r, w);
        assert!(r.edges.iter().any(|(a, b)| b < a || a == b), "a back edge");
        // a break and a continue are those of the loop
        let r2 = cpp(
            "int f(V& v){ for (auto x : v) { if (x) continue; if (g(x)) break; } return 0; }",
            "f",
        )
        .unwrap();
        // `continue` goes to the advance, as in a C `for` with an update
        let w2 = c(
            "int f(int it){ for (; it; it++) { if (it) continue; if (g(it)) break; } return 0; }",
            "f",
        );
        assert_eq!(r2, w2);
        // with an initializer (C++20)
        assert!(cpp(
            "void f(V& v){ for (int i = 0; auto x : v) { h(x, i++); } }",
            "f"
        )
        .is_ok());
    }

    #[test]
    fn a_try_is_its_body_and_a_handler_is_not_in_the_reference() {
        let t = cpp(
            "int f(int a){ try { if (a) g(); return h(); } catch (const E& e) { if (a && e.x) k(); return -1; } catch (...) { return -2; } }",
            "f",
        )
        .unwrap();
        // the same function without the handlers
        let body = cpp("int f(int a){ if (a) g(); return h(); }", "f").unwrap();
        assert_eq!(t, body);
        // function-try-block, constructor-try-block
        let ft = cpp("void f() try { g(); } catch (...) { h(); }", "f").unwrap();
        assert_eq!(ft, cpp("void f() { g(); }", "f").unwrap());
        // a try in a loop leaves the loop alone
        let l = cpp(
            "int f(int n){ while (n) { try { g(n); } catch (...) { break; } n--; } return 0; }",
            "f",
        )
        .unwrap();
        assert_eq!(
            l,
            cpp("int f(int n){ while (n) { g(n); n--; } return 0; }", "f").unwrap()
        );
    }

    #[test]
    fn a_throw_ends_the_path_like_a_call_to_abort() {
        let t = cpp(
            "int f(int a){ if (a) throw std::runtime_error(\"x\"); return 1; }",
            "f",
        )
        .unwrap();
        assert_eq!(t, c("int f(int a){ if (a) abort(); return 1; }", "f"));
        let rethrow = cpp("int f(int a){ if (a) throw; return 1; }", "f").unwrap();
        assert_eq!(rethrow, c("int f(int a){ if (a) abort(); return 1; }", "f"));
        // std:: qualified no-return calls
        let a = cpp("void f(int a){ if (a) std::abort(); g(); }", "f").unwrap();
        assert_eq!(a, c("void f(int a){ if (a) abort(); g(); }", "f"));
        let a = cpp("void f(int a){ if (a) std::terminate(); g(); }", "f").unwrap();
        assert_eq!(a, c("void f(int a){ if (a) abort(); g(); }", "f"));
    }

    #[test]
    fn a_lambda_is_another_function_and_its_branches_are_not_ours() {
        let l = cpp(
            "int f(int a){ auto g = [&](int z) { if (z && a) { for (;;) { z++; } } return 0; }; return g(1); }",
            "f",
        )
        .unwrap();
        assert_eq!(
            l,
            cpp("int f(int a){ auto g = 0; return g; }", "f").unwrap()
        );
        assert_eq!(shape(&l), (2, 1));
        // a lambda passed as an argument, with a condition around it
        let l2 = cpp(
            "int f(int a){ if (a) run([=]{ while (a) a--; }); return 1; }",
            "f",
        )
        .unwrap();
        assert_eq!(l2, c("int f(int a){ if (a) run(0); return 1; }", "f"));
    }

    #[test]
    fn member_initializers_are_statements_before_the_body() {
        let s = "struct S { S(int a) : x(a ? 1 : 2), y(g()) { if (a) h(); } int x; int y; };";
        let g = cpp(s, "S").unwrap();
        // `a ? 1 : 2` is control flow of its own, then g(), then the body's `if`
        let flat = cpp(
            "struct S { S(int a) { int t = a ? 1 : 2; g(); if (a) h(); } };",
            "S",
        )
        .unwrap();
        assert_eq!(g, flat);
    }

    #[test]
    fn new_delete_and_local_types_are_code_or_nothing() {
        let g = cpp(
            "int f(int a){ struct L { int m() { if (a) return 1; return 2; } }; using T = int; static_assert(true, \"x\"); int* p = new int(3); delete p; return a; }",
            "f",
        )
        .unwrap();
        assert_eq!(shape(&g), (2, 1));
        // a method of a local class is its own function and is found as one
        let src = "int f(int a){ struct L { int m() { if (a) return 1; return 2; } }; return 0; }";
        let m = cpp(src, "m").unwrap();
        assert_eq!(shape(&m), (4, 4));
    }

    #[test]
    fn what_has_no_rule_is_refused_and_never_skipped() {
        for (src, what) in [
            ("int f(int a){ co_return a; }", "coroutine"),
            (
                "int f(int a){ if constexpr (sizeof(int) == 4) { a++; } return a; }",
                "if_constexpr",
            ),
            (
                "int f(int a){ __try { g(); } __except(1) { } return a; }",
                "seh",
            ),
            (
                "int f(int a){ int x = ({ int z = a; z; }); return x; }",
                "statement_expression",
            ),
        ] {
            let e = cpp(src, "f")
                .err()
                .unwrap_or_else(|| panic!("{src} was built"));
            assert_eq!(e.0, what, "{src}");
        }
    }

    #[test]
    fn tinyxml2_style_code_builds_what_the_source_says() {
        // a class method with a loop over children and early returns, in the
        // shape of tinyxml2's XMLNode::DeleteChildren / XMLUtil::SkipWhiteSpace
        let src = r#"
struct Node { Node* _next; Node* _firstChild; };
const char* SkipWhiteSpace(const char* p, int* curLineNumPtr)
{
    while (IsWhiteSpace(*p)) {
        if (curLineNumPtr && *p == '\n') {
            ++(*curLineNumPtr);
        }
        ++p;
    }
    return p;
}
void DeleteChildren(Node* self)
{
    while (self->_firstChild) {
        Node* child = self->_firstChild;
        self->_firstChild = child->_next;
        delete child;
    }
}
bool ParseText(const char* p, const char* end, int& flags)
{
    if (!p || !*p) {
        return false;
    }
    try {
        while (*p && p != end) {
            if (*p == '&' && (flags & 1)) {
                p++;
                continue;
            }
            p++;
        }
    } catch (...) {
        return false;
    }
    return *p == 0;
}
"#;
        let s = cpp(src, "SkipWhiteSpace").unwrap();
        assert_eq!(
            s,
            c(
                "const char* f(const char* p, int* n){ while (w(*p)) { if (n && *p == 10) { ++(*n); } ++p; } return p; }",
                "f"
            )
        );
        let d = cpp(src, "DeleteChildren").unwrap();
        assert_eq!(
            d,
            c(
                "void f(int* s){ while (s[0]) { int c = s[0]; s[0] = c; free(c); } }",
                "f"
            )
        );
        let t = cpp(src, "ParseText").unwrap();
        let no_try = c(
            "int f(const char* p, const char* e, int* flags){ if (!p || !*p) { return 0; } while (*p && p != e) { if (*p == 38 && (*flags & 1)) { p++; continue; } p++; } return *p == 0; }",
            "f",
        );
        assert_eq!(t, no_try);
    }

    #[test]
    fn the_copy_of_finish_is_the_original() {
        // empty blocks, a chain, an unreachable node and a parallel edge: the
        // same input, the same graph as cfg.rs's
        let src = "int f(int a){ ; ; if (a) { } else { } while (0) { a++; } return a; }";
        assert_eq!(cpp(src, "f").unwrap(), c(src, "f"));
        let src = "void f(void){ for (;;) { } }";
        assert_eq!(cpp(src, "f").unwrap(), c(src, "f"));
    }
}
