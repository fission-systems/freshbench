//! Readability of the C a tool printed, base against head: goto density,
//! nesting depth, cyclomatic complexity against the source, size against the
//! source, single-use temporaries and casts.
//!
//! These are **diagnostics, not quality scores.** A function with a `goto` or
//! forty more lines than the source is not necessarily a wrong decompilation,
//! and a tidy one is not necessarily right, so nothing here is a regression or
//! an improvement, nothing is summed with a structural or semantic metric, and
//! the page uses neutral words (less, more) and no good/bad colour. Counts of
//! the pairs that went each way are kept apart and never netted: a function
//! that got less nested does not make up for one that got more.
//!
//! * **One parser, one counting rule, both sides.** The source function and
//!   the output of the base and of the head go through tree-sitter-c and the
//!   same walk, so a difference in a number is a difference in the text.
//! * **Exact numbers.** A density or a ratio is an integer fraction (`3/40`);
//!   two are compared by cross-multiplication, never as floats. A fraction with
//!   nothing to divide by (no statements) is undefined and left out of that
//!   metric's counts.
//! * **No type information, so no claim a type would be needed for.** A cast
//!   is called redundant by a compiler that knows the types; this module counts
//!   casts and casts of casts (`(int)(long)x`), and says so.
//! * **Partial pairs are not compared.** A pair is in the counts only when the
//!   source function and both outputs were found; the others are counted
//!   apart, so a tool is not made to look tidier by printing nothing.
//!
//! NON_SCORING: reads the text a tool printed, writes a view. It uses
//! `csyntax`'s parser and function lookup and changes neither.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use crate::csyntax::{definitions, output_function, parse, text};

/// the metric ids, in the order a page lists them
pub const METRICS: [(&str, &str, &str); 8] = [
    ("goto_density", "goto density", "gotos per statement"),
    (
        "max_nesting",
        "nesting depth",
        "deepest nesting of if, loops and switch (an else-if is not a level)",
    ),
    (
        "cyclomatic_delta",
        "cyclomatic complexity vs source",
        "decision points of the output minus those of the source",
    ),
    (
        "ast_size_ratio",
        "syntax tree size vs source",
        "named syntax nodes of the output per node of the source",
    ),
    (
        "expansion_ratio",
        "output expansion vs source",
        "tokens of the output per token of the source",
    ),
    (
        "temp_density",
        "single-use temporaries",
        "locals written once and read once, per local",
    ),
    ("cast_density", "casts", "casts per statement"),
    (
        "stacked_cast_density",
        "stacked casts",
        "casts of a cast, `(int)(long)x`, per statement",
    ),
];

/// Pairs in one manifest are bounded by the diagnostics manifest's own limit.
pub const FORMAT_NOTE: &str = "readability counts, never a score";

// ---- counting -------------------------------------------------------------

/// What one function's text has, counted the same way for every text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub statements: u32,
    pub gotos: u32,
    pub max_nesting: u32,
    /// 1 + the decision points: if, loops, `case`, `?:`, `&&`, `||`
    pub cyclomatic: u32,
    /// named syntax nodes, comments left out
    pub ast_nodes: u32,
    /// leaf tokens, comments left out
    pub tokens: u32,
    /// locals declared once in the body
    pub locals: u32,
    /// of those: written once, read once, never address-taken or updated
    pub single_use_temps: u32,
    pub casts: u32,
    /// casts whose operand is itself a cast
    pub stacked_casts: u32,
    /// error nodes tree-sitter had to recover from
    pub parse_errors: u32,
}

fn is_statement(kind: &str) -> bool {
    matches!(
        kind,
        "expression_statement"
            | "return_statement"
            | "if_statement"
            | "for_statement"
            | "while_statement"
            | "do_statement"
            | "switch_statement"
            | "goto_statement"
            | "break_statement"
            | "continue_statement"
            | "declaration"
    )
}

fn is_nesting(kind: &str) -> bool {
    matches!(
        kind,
        "if_statement" | "for_statement" | "while_statement" | "do_statement" | "switch_statement"
    )
}

/// The identifier of a declaration inside a function body, when `n` is the
/// name being declared (not a use in an initializer or an array size).
/// `Some(has_initializer)` then.
fn declares(n: Node) -> Option<bool> {
    let mut cur = n;
    let mut init = false;
    loop {
        let p = cur.parent()?;
        match p.kind() {
            "init_declarator" => {
                if p.child_by_field_name("declarator") != Some(cur) {
                    return None;
                }
                init = true;
                cur = p;
            }
            "pointer_declarator" | "array_declarator" | "parenthesized_declarator" => {
                if p.child_by_field_name("declarator") != Some(cur) {
                    return None;
                }
                cur = p;
            }
            "declaration" => return Some(init),
            _ => return None,
        }
    }
}

#[derive(Default)]
struct Uses {
    declared: u32,
    initialized: bool,
    writes: u32,
    reads: u32,
    /// address taken, updated in place, or compound-assigned: not a temporary
    escapes: bool,
}

/// True when `n` names a parameter (inside a `parameter_declaration` of the
/// function's own list or of a function-pointer parameter's list).
fn in_parameter(n: Node) -> bool {
    let mut cur = n;
    while let Some(p) = cur.parent() {
        match p.kind() {
            "parameter_declaration" => return true,
            "compound_statement" | "function_definition" => return false,
            _ => cur = p,
        }
    }
    false
}

/// Counts over the subtree of `def` (a function_definition) of `src`.
pub fn count(def: Node, src: &str) -> Counts {
    let mut c = Counts {
        cyclomatic: 1,
        ..Counts::default()
    };
    let mut names: BTreeMap<&str, Uses> = BTreeMap::new();
    // names the function's parameters use: a local of the same name is
    // ambiguous (two scopes, one name) and is left out like a twice-declared one
    let mut params: BTreeSet<&str> = BTreeSet::new();
    // (node, nesting depth, node is the `if` of an `else if`)
    let mut stack = vec![(def, 0u32, false)];
    while let Some((n, depth, else_if)) = stack.pop() {
        let kind = n.kind();
        if n.is_named() && kind != "comment" {
            c.ast_nodes += 1;
        }
        if n.child_count() == 0 && kind != "comment" && !n.is_missing() {
            c.tokens += 1;
        }
        if is_statement(kind) {
            c.statements += 1;
        }
        let mut inner = depth;
        if is_nesting(kind) && !else_if {
            inner = depth + 1;
            c.max_nesting = c.max_nesting.max(inner);
        }
        match kind {
            "goto_statement" => c.gotos += 1,
            "if_statement"
            | "for_statement"
            | "while_statement"
            | "do_statement"
            | "conditional_expression" => c.cyclomatic += 1,
            "case_statement" if n.child_by_field_name("value").is_some() => c.cyclomatic += 1,
            "binary_expression" => {
                if matches!(
                    n.child_by_field_name("operator").map(|o| o.kind()),
                    Some("&&" | "||")
                ) {
                    c.cyclomatic += 1;
                }
            }
            "cast_expression" => {
                c.casts += 1;
                let mut v = n.child_by_field_name("value");
                while let Some(x) = v.filter(|x| x.kind() == "parenthesized_expression") {
                    v = x.named_child(0);
                }
                if v.is_some_and(|x| x.kind() == "cast_expression") {
                    c.stacked_casts += 1;
                }
            }
            "ERROR" => c.parse_errors += 1,
            "identifier" if in_parameter(n) => {
                params.insert(text(n, src));
            }
            "identifier" => {
                let u = names.entry(text(n, src)).or_default();
                // `(x)` is a use of `x` like any other: look through parentheses
                let mut at = n;
                while let Some(q) = at
                    .parent()
                    .filter(|q| q.kind() == "parenthesized_expression")
                {
                    at = q;
                }
                if let Some(init) = declares(n) {
                    u.declared += 1;
                    u.initialized |= init;
                } else if let Some(p) = at.parent() {
                    match p.kind() {
                        "assignment_expression" if p.child_by_field_name("left") == Some(at) => {
                            if p.child_by_field_name("operator").map(|o| o.kind()) == Some("=") {
                                u.writes += 1;
                            } else {
                                u.escapes = true;
                            }
                        }
                        "update_expression" => u.escapes = true,
                        // tree-sitter-c calls `&x` a pointer_expression
                        "pointer_expression" | "unary_expression"
                            if p.child_by_field_name("operator").map(|o| o.kind()) == Some("&") =>
                        {
                            u.escapes = true
                        }
                        _ => u.reads += 1,
                    }
                }
            }
            _ => {}
        }
        let mut w = n.walk();
        let kids: Vec<Node> = n.children(&mut w).collect();
        for k in kids.into_iter().rev() {
            // an `if` directly under an `else` continues the chain
            let continues = kind == "else_clause" && k.kind() == "if_statement";
            stack.push((k, if continues { depth } else { inner }, continues));
        }
    }
    for u in names
        .iter()
        .filter(|(name, u)| u.declared == 1 && !params.contains(*name))
        .map(|(_, u)| u)
    {
        c.locals += 1;
        let writes = u.writes + u32::from(u.initialized);
        if writes == 1 && u.reads == 1 && !u.escapes {
            c.single_use_temps += 1;
        }
    }
    c
}

// ---- exact numbers --------------------------------------------------------

/// `n / d`, never a float. `d == 0` is undefined.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frac {
    pub n: i64,
    pub d: u64,
}

impl Frac {
    fn new(n: i64, d: u64) -> Self {
        Self { n, d }
    }
    pub fn defined(&self) -> bool {
        self.d != 0
    }
    /// `self` against `o`, by cross-multiplication; None if either is undefined
    pub fn compare(&self, o: &Frac) -> Option<std::cmp::Ordering> {
        if !self.defined() || !o.defined() {
            return None;
        }
        Some((self.n as i128 * o.d as i128).cmp(&(o.n as i128 * self.d as i128)))
    }
    /// the value for display only
    pub fn value(&self) -> Option<f64> {
        self.defined().then(|| self.n as f64 / self.d as f64)
    }
}

/// Every metric of a function. `source` is the source function's counts, for
/// the metrics that are relative to it.
pub fn values(m: &Counts, source: &Counts) -> BTreeMap<&'static str, Frac> {
    let st = u64::from(m.statements);
    BTreeMap::from([
        ("goto_density", Frac::new(m.gotos.into(), st)),
        ("max_nesting", Frac::new(m.max_nesting.into(), 1)),
        (
            "cyclomatic_delta",
            Frac::new(i64::from(m.cyclomatic) - i64::from(source.cyclomatic), 1),
        ),
        (
            "ast_size_ratio",
            Frac::new(m.ast_nodes.into(), source.ast_nodes.into()),
        ),
        (
            "expansion_ratio",
            Frac::new(m.tokens.into(), source.tokens.into()),
        ),
        (
            "temp_density",
            Frac::new(m.single_use_temps.into(), m.locals.into()),
        ),
        ("cast_density", Frac::new(m.casts.into(), st)),
        (
            "stacked_cast_density",
            Frac::new(m.stacked_casts.into(), st),
        ),
    ])
}

// ---- the track ------------------------------------------------------------

/// Which way the head's value went against the base's, in words that do not
/// say better or worse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moves {
    /// the head's value is lower than the base's
    pub less: usize,
    pub same: usize,
    pub more: usize,
    /// a side had nothing to divide by
    pub undefined: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub moves: Moves,
    /// the metric over every pair of the side taken together (numerators and
    /// denominators added), so a long function weighs what its size says
    pub base: Frac,
    pub head: Frac,
}

/// One pair that moved on at least one metric.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairRead {
    pub id: String,
    /// metric -> (base, head), only the metrics that differ
    pub moved: BTreeMap<String, (Frac, Frac)>,
    /// error nodes tree-sitter recovered from, on each side
    pub parse_errors: (u32, u32),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// the definition of the counting, with the hash of its source
    pub definition: String,
    /// pairs whose source function and both outputs were found
    pub compared: usize,
    /// pairs missing one of the three (no output, no such function, a name
    /// defined twice): in no count
    pub incomplete: usize,
    /// of the compared, the pairs whose output had parse errors on the base / the head
    pub parse_errors: (usize, usize),
    pub metrics: BTreeMap<String, Summary>,
    /// pairs that differ on a metric, most metrics first
    pub pairs: Vec<PairRead>,
}

pub fn definition() -> String {
    use crate::manifest::sha256_bytes;
    format!(
        "readability-c-v1+{}.{}",
        &sha256_bytes(include_bytes!("readability.rs"))[..16],
        &sha256_bytes(include_bytes!("csyntax.rs"))[..16]
    )
}

/// The counts of the function `name` of `code`, None when it is not there.
fn counts_of(code: &str, name: &str) -> Option<Counts> {
    let tree = parse(code).ok()?;
    let def = output_function(&tree, code, name)?;
    Some(count(def, code))
}

/// The counts of the source function (a name defined once in the source).
fn source_counts(code: &str, name: &str) -> Option<Counts> {
    let tree = parse(code).ok()?;
    let def = (*definitions(&tree, code).get(name)?)?;
    Some(count(def, code))
}

/// What the three texts of one pair have, or None when one is missing.
pub struct Measured {
    pub source: Counts,
    pub base: Counts,
    pub head: Counts,
}

pub fn measure(
    source: &str,
    function: &str,
    base: Option<&str>,
    head: Option<&str>,
) -> Option<Measured> {
    Some(Measured {
        source: source_counts(source, function)?,
        base: counts_of(base?, function)?,
        head: counts_of(head?, function)?,
    })
}

/// Fold measured pairs into a track. `None` entries are the incomplete ones.
pub fn fold(items: Vec<(String, Option<Measured>)>) -> Track {
    let mut t = Track {
        definition: definition(),
        ..Track::default()
    };
    for (id, m) in items {
        let Some(m) = m else {
            t.incomplete += 1;
            continue;
        };
        t.compared += 1;
        t.parse_errors.0 += usize::from(m.base.parse_errors > 0);
        t.parse_errors.1 += usize::from(m.head.parse_errors > 0);
        let (b, h) = (values(&m.base, &m.source), values(&m.head, &m.source));
        let mut moved = BTreeMap::new();
        for (name, _, _) in METRICS {
            let (x, y) = (b[name], h[name]);
            let s = t.metrics.entry(name.to_string()).or_default();
            match x.compare(&y) {
                None => s.moves.undefined += 1,
                Some(std::cmp::Ordering::Equal) => s.moves.same += 1,
                Some(std::cmp::Ordering::Less) => {
                    s.moves.more += 1;
                    moved.insert(name.to_string(), (x, y));
                }
                Some(std::cmp::Ordering::Greater) => {
                    s.moves.less += 1;
                    moved.insert(name.to_string(), (x, y));
                }
            }
            // a side with nothing to divide by adds nothing to the pooled value
            if x.defined() && y.defined() {
                s.base = Frac::new(s.base.n + x.n, s.base.d + x.d);
                s.head = Frac::new(s.head.n + y.n, s.head.d + y.d);
            }
        }
        if !moved.is_empty() {
            t.pairs.push(PairRead {
                id,
                moved,
                parse_errors: (m.base.parse_errors, m.head.parse_errors),
            });
        }
    }
    t.pairs
        .sort_by(|a, b| (b.moved.len(), &a.id).cmp(&(a.moved.len(), &b.id)));
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(code: &str, name: &str) -> Counts {
        counts_of(code, name).expect("function")
    }

    #[test]
    fn statements_gotos_and_decisions_are_counted_from_the_syntax() {
        let c = counts(
            r#"
int f(int a, int b) {
    int r = 0;
    if (a && b || !a) goto out;
    for (int i = 0; i < a; i++) { r += i; }
    while (b) b--;
    do { a++; } while (a < 10);
    switch (a) { case 1: return 1; case 2: break; default: return 0; }
    r = a ? 1 : 2;
out:
    return r;
}"#,
            "f",
        );
        assert_eq!(c.gotos, 1);
        // 1 + if + for + while + do + two cases + ?: + && + ||  (default is not a decision)
        assert_eq!(c.cyclomatic, 10);
        assert_eq!(c.parse_errors, 0);
        // `int r`, if, goto, for, `r += i`, while, `b--`, do, `a++`, switch,
        // return 1, break, return 0, `r = ...`, the labelled return
        // (the `for`'s own `int i` is part of the for)
        assert_eq!(c.statements, 16, "{c:?}");
        assert_eq!(c.max_nesting, 1, "none of them sits inside another");
    }

    #[test]
    fn nesting_counts_levels_and_an_else_if_chain_is_one() {
        let flat = counts(
            "int f(int a){ if (a==1) return 1; else if (a==2) return 2; else if (a==3) return 3; else return 0; }",
            "f",
        );
        assert_eq!(flat.max_nesting, 1, "else-if is a chain, not a staircase");
        let deep = counts(
            "int f(int a){ if (a) { while (a) { if (a>3) { for (;;) { a--; } } } } return 0; }",
            "f",
        );
        assert_eq!(deep.max_nesting, 4);
        let sw = counts(
            "int f(int a){ switch(a){ case 1: if (a) return 1; } return 0; }",
            "f",
        );
        assert_eq!(sw.max_nesting, 2);
        assert_eq!(counts("int f(void){ return 1; }", "f").max_nesting, 0);
    }

    #[test]
    fn comments_and_layout_change_no_count() {
        let tight = "int f(int a){if(a){return 1;}return 0;}";
        let loose = "int f(int a)\n{\n  /* a long comment with goto x; and if (y) */\n  if (a)\n  {\n    return 1; // note\n  }\n\n  return 0;\n}\n";
        assert_eq!(counts(tight, "f"), counts(loose, "f"));
    }

    #[test]
    fn a_temporary_is_written_once_and_read_once_and_nothing_else() {
        let c = counts(
            r#"
int f(int a, int b) {
    int t1 = a + b;      /* temp: initialised once, read once */
    int t2;
    int keep = a;        /* read twice */
    int esc = b;         /* address taken */
    int acc = 0;         /* compound-assigned */
    int unused = 7;      /* never read */
    t2 = t1 * 2;         /* written once ... */
    acc += keep;
    g(&esc);
    return t2 + keep;    /* ... read once */
}"#,
            "f",
        );
        // locals: t1 t2 keep esc acc unused
        assert_eq!(c.locals, 6);
        // t1 (1 write 1 read) and t2 (1 write 1 read); keep is read three times
        assert_eq!(c.single_use_temps, 2, "{c:?}");
    }

    #[test]
    fn a_name_declared_twice_is_not_judged() {
        let c = counts(
            "int f(int a){ { int x = a; a = x; } { int x = 2; a += x; } return a; }",
            "f",
        );
        assert_eq!(c.locals, 0, "two scopes, one name: ambiguous, left out");
    }

    #[test]
    fn parentheses_do_not_change_what_a_use_is() {
        // `g(&x)` and `g(&(x))` take the address alike, so neither is a temporary
        for body in ["g(&x);", "g(&(x));", "g(&((x)));", "(x)++;", "(x) += 1;"] {
            let c = counts(
                &format!("int f(void){{ int x = 1; {body} return x; }}"),
                "f",
            );
            assert_eq!(c.locals, 1, "{body}");
            assert_eq!(c.single_use_temps, 0, "{body}: x escapes or is updated");
        }
        // a parenthesised plain write and read still make a temporary
        let t = counts("int f(int a){ int x; (x) = a; return (x); }", "f");
        assert_eq!(t.single_use_temps, 1, "{t:?}");
        // `*(p)` dereferences: a read, not an escape
        let d = counts("int f(int *a){ int p = 1; return *(&p) + *a; }", "f");
        assert_eq!(d.single_use_temps, 0, "{d:?}");
    }

    #[test]
    fn a_parameter_name_is_not_a_local_and_renaming_it_changes_nothing() {
        let same = counts("int f(int x){ { int x = 1; return x; } }", "f");
        let renamed = counts("int f(int y){ { int x = 1; return x; } }", "f");
        assert_eq!(same.locals, 0, "parameter and local share a name: left out");
        assert_eq!(renamed.locals, 1);
        // a parameter alone is never counted, whatever it is used for
        let p = counts("int f(int a, int b){ return a + b; }", "f");
        assert_eq!((p.locals, p.single_use_temps), (0, 0), "{p:?}");
        // a function-pointer parameter's own parameter names count as parameters too
        let fp = counts("int f(int (*cb)(int n)){ int n = 2; return cb(n); }", "f");
        assert_eq!(fp.locals, 0, "{fp:?}");
    }

    #[test]
    fn casts_and_stacked_casts() {
        let c = counts(
            "long f(int a){ long x = (long)a; int y = (int)(long)a; return (long)((int)(short)x) + y; }",
            "f",
        );
        assert_eq!(c.casts, 6);
        // (int)(long)a, (long)((int)...) through its parentheses, (int)(short)x
        assert_eq!(c.stacked_casts, 3);
    }

    #[test]
    fn fractions_compare_exactly_and_an_undefined_one_compares_with_nothing() {
        use std::cmp::Ordering::*;
        assert_eq!(Frac::new(1, 3).compare(&Frac::new(2, 6)), Some(Equal));
        assert_eq!(Frac::new(2, 3).compare(&Frac::new(3, 5)), Some(Greater));
        assert_eq!(Frac::new(-2, 1).compare(&Frac::new(0, 1)), Some(Less));
        assert_eq!(Frac::new(0, 0).compare(&Frac::new(1, 2)), None);
        // no overflow at the ends of the integers
        assert_eq!(
            Frac::new(i64::MAX, u64::MAX).compare(&Frac::new(i64::MAX, u64::MAX)),
            Some(Equal)
        );
    }

    const SRC: &str = "int f(int a, int b) { if (a > b) { return a - b; } return b - a; }";
    const TIDY: &str = "int f(int a, int b) { if (a > b) { return a - b; } return b - a; }";
    const MESSY: &str = r#"
int f(int a, int b) {
    int t1; int t2;
    t1 = (int)(long)a;
    if (t1 <= b) goto L1;
    t2 = a - b;
    return t2;
L1:
    t2 = b - a;
    return t2;
}"#;

    fn pair(id: &str, base: &str, head: &str) -> (String, Option<Measured>) {
        (id.to_string(), measure(SRC, "f", Some(base), Some(head)))
    }

    #[test]
    fn a_pair_is_judged_in_directions_never_in_better_or_worse() {
        let t = fold(vec![pair("p", TIDY, MESSY)]);
        assert_eq!((t.compared, t.incomplete), (1, 0));
        let g = &t.metrics["goto_density"];
        assert_eq!(
            g.moves,
            Moves {
                less: 0,
                same: 0,
                more: 1,
                undefined: 0
            }
        );
        // the tidy output has the source's size exactly
        let ast = &t.metrics["ast_size_ratio"];
        assert_eq!(ast.base.n, ast.base.d as i64);
        assert!(ast.head.n > ast.head.d as i64);
        // tidy against itself moves nothing
        let same = fold(vec![pair("p", TIDY, TIDY)]);
        assert!(same.pairs.is_empty());
        for (name, s) in &same.metrics {
            // the tidy output declares no local: nothing to take a share of
            let want = if name == "temp_density" {
                Moves {
                    undefined: 1,
                    ..Moves::default()
                }
            } else {
                Moves {
                    same: 1,
                    ..Moves::default()
                }
            };
            assert_eq!(s.moves, want, "{name}");
        }
        // the other way round is "less", the same pair
        let back = fold(vec![pair("p", MESSY, TIDY)]);
        assert_eq!(back.metrics["goto_density"].moves.less, 1);
        assert_eq!(back.pairs[0].moved["goto_density"].0.n, 1);
    }

    #[test]
    fn a_pair_missing_a_side_is_counted_apart_and_in_no_metric() {
        let t = fold(vec![
            pair("whole", TIDY, MESSY),
            ("no output".to_string(), measure(SRC, "f", Some(TIDY), None)),
            (
                "no function".to_string(),
                measure(SRC, "missing", Some(TIDY), Some(TIDY)),
            ),
        ]);
        assert_eq!((t.compared, t.incomplete), (1, 2));
        assert!(t.metrics.values().all(|s| {
            let m = s.moves;
            m.less + m.same + m.more + m.undefined == 1
        }));
    }

    #[test]
    fn what_went_each_way_is_kept_apart_and_not_netted() {
        // one function got more gotos, another got fewer: both are said
        let t = fold(vec![pair("a", TIDY, MESSY), pair("b", MESSY, TIDY)]);
        let g = &t.metrics["goto_density"];
        assert_eq!((g.moves.less, g.moves.more), (1, 1));
        // the pooled value is a pooled fraction, not a verdict
        assert_eq!(g.base, g.head);
    }

    #[test]
    fn nothing_to_divide_by_is_undefined_not_zero() {
        // a function with no statements has no goto density
        let empty = "int f(int a) { }";
        let t = fold(vec![(
            "p".into(),
            measure(SRC, "f", Some(empty), Some(TIDY)),
        )]);
        let g = &t.metrics["goto_density"];
        assert_eq!(g.moves.undefined, 1);
        assert_eq!(g.base, Frac::default(), "an undefined side adds nothing");
    }

    #[test]
    fn the_definition_names_the_counting_and_its_source() {
        let d = definition();
        assert!(d.starts_with("readability-c-v1+"), "{d}");
    }
}
