//! D1: local, source-oriented data-flow pilot. No ranked scores.
use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

const MAX_BYTES: usize = 16_384;
const MAX_TOKENS: usize = 1024;
const MAX_EXPR: usize = 256;
const MAX_DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Expr {
    Input(u8),
    Constant(u32),
    Binary(char, Box<Expr>, Box<Expr>),
}

impl Expr {
    fn size(&self) -> usize {
        match self {
            Self::Binary(_, a, b) => 1 + a.size() + b.size(),
            _ => 1,
        }
    }

    pub(crate) fn binary(op: char, mut a: Self, mut b: Self) -> Option<Self> {
        if 1 + a.size() + b.size() > MAX_EXPR {
            return None;
        }
        if matches!(op, '+' | '*' | '&' | '|' | '^') && a > b {
            std::mem::swap(&mut a, &mut b);
        }
        Some(Self::Binary(op, Box::new(a), Box::new(b)))
    }

    fn facts(&self, inputs: &mut BTreeSet<u8>, ops: &mut BTreeSet<String>) {
        match self {
            Self::Input(i) => {
                inputs.insert(*i);
            }
            Self::Constant(_) => {}
            Self::Binary(_, a, b) => {
                ops.insert(format!("{self:?}"));
                a.facts(inputs, ops);
                b.facts(inputs, ops);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Function {
    pub name: String,
    pub arity: u8,
    pub result: Expr,
}

type Parsed<T> = Result<T, &'static str>;

/// Deliberately small lexical grammar, not tree-sitter's error-recovery path.
/// Rejects every token outside the fragment, including directives and comments.
fn lex(code: &str) -> Parsed<Vec<&str>> {
    if code.len() > MAX_BYTES || !code.is_ascii() {
        return Err("input_size_or_encoding");
    }
    let mut tokens = Vec::new();
    let bytes = code.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if matches!(c, b' ' | b'\t' | b'\r' | b'\n') {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        if c.is_ascii_alphanumeric() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
        } else if !b"(){},;=+-*&|^".contains(&c) {
            return Err("unsupported_token");
        } else if i < bytes.len()
            && matches!(
                (c, bytes[i]),
                (b'+', b'+') | (b'-', b'-') | (b'&', b'&') | (b'|', b'|')
            )
        {
            return Err("unsupported_operator");
        }
        tokens.push(&code[start..i]);
        if tokens.len() > MAX_TOKENS {
            return Err("token_budget");
        }
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: Vec<&'a str>,
    pos: usize,
    vars: BTreeMap<&'a str, Expr>,
    go: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str {
        self.tokens.get(self.pos).copied().unwrap_or("")
    }
    fn take(&mut self) -> &'a str {
        let s = self.peek();
        self.pos += 1;
        s
    }
    fn expect(&mut self, token: &str) -> Parsed<()> {
        if self.take() == token {
            Ok(())
        } else {
            Err("unsupported_syntax")
        }
    }
    fn name(&mut self) -> Parsed<&'a str> {
        let s = self.take();
        // Reject reserved words, implementation-reserved identifiers, and
        // all non-ASCII identifiers. The subset intentionally admits only
        // ordinary identifiers (not compiler extensions).
        if !s.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
            || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || matches!(
                s,
                "auto"
                    | "break"
                    | "case"
                    | "char"
                    | "const"
                    | "continue"
                    | "default"
                    | "do"
                    | "double"
                    | "else"
                    | "enum"
                    | "extern"
                    | "float"
                    | "for"
                    | "goto"
                    | "if"
                    | "inline"
                    | "int"
                    | "long"
                    | "register"
                    | "restrict"
                    | "return"
                    | "short"
                    | "signed"
                    | "sizeof"
                    | "static"
                    | "struct"
                    | "switch"
                    | "typedef"
                    | "union"
                    | "unsigned"
                    | "void"
                    | "volatile"
                    | "while"
                    | "asm"
                    | "typeof"
            )
        {
            return Err("unsupported_identifier");
        }
        Ok(s)
    }
    fn ty(&mut self) -> Parsed<()> {
        self.expect("unsigned")?;
        self.expect("int")
    }
    fn expr(&mut self, min: u8, depth: usize) -> Parsed<Expr> {
        if depth > MAX_DEPTH {
            return Err("expression_depth");
        }
        let token = self.take();
        let mut lhs = if token == "(" {
            let x = self.expr(0, depth + 1)?;
            self.expect(")")?;
            x
        } else if let Some(v) = self.vars.get(token) {
            v.clone()
        } else {
            if self.go {
                return Err("unsupported_go_constant_or_operand");
            }
            let digits = token
                .strip_suffix(['u', 'U'])
                .ok_or("unknown_or_non_unsigned_operand")?;
            if digits.is_empty()
                || (digits.len() > 1 && digits.starts_with('0'))
                || !digits.bytes().all(|b| b.is_ascii_digit())
            {
                return Err("unsupported_literal");
            }
            Expr::Constant(digits.parse().map_err(|_| "literal_width")?)
        };
        loop {
            let (op, prec) = match (self.go, self.peek()) {
                (true, "+" | "-" | "|" | "^") => (self.peek().as_bytes()[0] as char, 1),
                (true, "*" | "&") => (self.peek().as_bytes()[0] as char, 2),
                (true, _) => break,
                (false, "|") => ('|', 1),
                (false, "^") => ('^', 2),
                (false, "&") => ('&', 3),
                (false, "+") => ('+', 4),
                (false, "-") => ('-', 4),
                (false, "*") => ('*', 5),
                _ => break,
            };
            if prec < min {
                break;
            }
            self.take();
            let rhs = self.expr(prec + 1, depth + 1)?;
            lhs = Expr::binary(op, lhs, rhs).ok_or("expression_budget")?;
        }
        Ok(lhs)
    }
}

pub(crate) fn lower(code: &str) -> Parsed<Function> {
    let mut p = Parser {
        tokens: lex(code)?,
        pos: 0,
        vars: BTreeMap::new(),
        go: false,
    };
    p.ty()?;
    let name = p.name()?.to_owned();
    p.expect("(")?;
    let mut arity = 0;
    if p.peek() == "void" {
        p.take();
    } else {
        loop {
            p.ty()?;
            let arg = p.name()?;
            if arity == 6 || p.vars.insert(arg, Expr::Input(arity)).is_some() {
                return Err("parameter_limit_or_duplicate");
            }
            arity += 1;
            if p.peek() != "," {
                break;
            }
            p.take();
        }
    }
    p.expect(")")?;
    p.expect("{")?;
    loop {
        match p.peek() {
            "return" => {
                p.take();
                let result = p.expr(0, 0)?;
                p.expect(";")?;
                p.expect("}")?;
                if p.pos != p.tokens.len() {
                    return Err("trailing_tokens");
                }
                return Ok(Function {
                    name,
                    arity,
                    result,
                });
            }
            "" => return Err("missing_return"),
            _ => {
                let declaration = p.peek() == "unsigned";
                if declaration {
                    p.ty()?;
                }
                let name = p.name()?;
                if declaration == p.vars.contains_key(name) {
                    return Err("duplicate_or_unknown_variable");
                }
                p.expect("=")?;
                let value = p.expr(0, 0)?;
                p.expect(";")?;
                p.vars.insert(name, value);
            }
        }
    }
}

/// Go's explicit-semicolon, typed uint32 subset; no implicit semicolon
/// insertion, untyped constants, receivers, globals, calls or memory.
fn lower_go(code: &str) -> Parsed<Function> {
    if code.trim().contains(['\n', '\r']) {
        return Err("implicit_go_semicolon_not_modeled");
    }
    let mut p = Parser {
        tokens: lex(code)?,
        pos: 0,
        vars: BTreeMap::new(),
        go: true,
    };
    p.expect("func")?;
    let name = go_name(&mut p)?.to_owned();
    p.expect("(")?;
    let mut arity = 0;
    if p.peek() != ")" {
        loop {
            let arg = go_name(&mut p)?;
            p.expect("uint32")?;
            if arity == 6 || p.vars.insert(arg, Expr::Input(arity)).is_some() {
                return Err("parameter_limit_or_duplicate");
            }
            arity += 1;
            if p.peek() != "," {
                break;
            }
            p.take();
        }
    }
    p.expect(")")?;
    p.expect("uint32")?;
    p.expect("{")?;
    loop {
        match p.peek() {
            "return" => {
                p.take();
                let result = p.expr(0, 0)?;
                p.expect(";")?;
                p.expect("}")?;
                if p.pos != p.tokens.len() {
                    return Err("trailing_tokens");
                }
                return Ok(Function {
                    name,
                    arity,
                    result,
                });
            }
            "" => return Err("missing_return"),
            _ => {
                let declaration = p.peek() == "var";
                if declaration {
                    p.take();
                }
                let name = go_name(&mut p)?;
                if declaration {
                    p.expect("uint32")?;
                }
                if declaration == p.vars.contains_key(name) {
                    return Err("duplicate_or_unknown_variable");
                }
                p.expect("=")?;
                let value = p.expr(0, 0)?;
                p.expect(";")?;
                p.vars.insert(name, value);
            }
        }
    }
}

fn go_name<'a>(p: &mut Parser<'a>) -> Parsed<&'a str> {
    let name = p.name()?;
    if matches!(
        name,
        "func"
            | "var"
            | "uint32"
            | "package"
            | "import"
            | "defer"
            | "go"
            | "select"
            | "range"
            | "chan"
            | "map"
            | "interface"
            | "type"
            | "fallthrough"
            | "nil"
            | "true"
            | "false"
            | "iota"
    ) {
        return Err("unsupported_identifier");
    }
    Ok(name)
}

fn mir_place(s: &str) -> Parsed<u32> {
    s.strip_prefix('_')
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse().ok())
        .ok_or("unsupported_mir_place")
}

fn mir_operand(s: &str, vars: &BTreeMap<u32, Expr>) -> Parsed<Expr> {
    // Every value in this fragment is `u32`, so `move` reads what `copy` reads.
    if let Some(place) = s.strip_prefix("copy ").or_else(|| s.strip_prefix("move ")) {
        return vars
            .get(&mir_place(place)?)
            .cloned()
            .ok_or("uninitialized_mir_place");
    }
    let n = s
        .strip_prefix("const ")
        .and_then(|s| s.strip_suffix("_u32"))
        .ok_or("unsupported_mir_operand")?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return Err("unsupported_mir_constant");
    }
    Ok(Expr::Constant(n.parse().map_err(|_| "literal_width")?))
}

/// Independently captured, version-checked MIR. Only a single ordinary
/// non-cleanup block, exact u32 arguments/return, scalar assignments.
fn lower_mir(code: &str, version: &str, function: &str) -> Parsed<Function> {
    use crate::lang::rust_mir::{self, BodyKind, TerminatorKind};
    if code.len() > 1_048_576 {
        return Err("mir_artifact_budget");
    }
    let bodies = rust_mir::parse(code, version).map_err(|_| "unsupported_mir_artifact")?;
    let mut selected = bodies
        .iter()
        .filter(|b| b.kind == BodyKind::Function && b.name == function);
    let body = selected.next().ok_or("missing_mir_function")?;
    if selected.next().is_some() || body.blocks.len() != 1 {
        return Err("ambiguous_or_nonstraightline_mir");
    }
    let block = body.blocks.get(&0).ok_or("missing_entry_block")?;
    if block.cleanup
        || block.terminator.kind != TerminatorKind::Return
        || !block.terminator.normal.is_empty()
        || block.terminator.unwind.is_some()
        || block.statements.len() > MAX_TOKENS
    {
        return Err("unsupported_mir_control");
    }
    let (_, args) = body
        .signature
        .split_once('(')
        .ok_or("unsupported_mir_signature")?;
    let args = args
        .strip_suffix(") -> u32 {")
        .ok_or("unsupported_mir_signature")?;
    let mut vars = BTreeMap::new();
    let mut arity = 0;
    if !args.is_empty() {
        for arg in args.split(", ") {
            let (place, ty) = arg.split_once(": ").ok_or("unsupported_mir_signature")?;
            if ty != "u32" || arity == 6 || mir_place(place)? != u32::from(arity) + 1 {
                return Err("unsupported_mir_signature");
            }
            vars.insert(mir_place(place)?, Expr::Input(arity));
            arity += 1;
        }
    }
    for statement in &block.statements {
        let (lhs, rhs) = statement
            .trim_end_matches(';')
            .split_once(" = ")
            .ok_or("unsupported_mir_statement")?;
        let place = mir_place(lhs)?;
        let value = if let Some((op, operands)) = rhs.split_once('(') {
            let op = match op {
                "Add" => '+',
                "Sub" => '-',
                "Mul" => '*',
                "BitAnd" => '&',
                "BitOr" => '|',
                "BitXor" => '^',
                _ => return Err("unsupported_mir_operation"),
            };
            let (a, b) = operands
                .strip_suffix(')')
                .and_then(|s| s.split_once(", "))
                .ok_or("unsupported_mir_operation")?;
            Expr::binary(op, mir_operand(a, &vars)?, mir_operand(b, &vars)?)
                .ok_or("expression_budget")?
        } else {
            mir_operand(rhs, &vars)?
        };
        vars.insert(place, value);
    }
    Ok(Function {
        name: function.to_owned(),
        arity,
        result: vars.remove(&0).ok_or("missing_mir_return")?,
    })
}

#[derive(Debug, Serialize)]
pub struct Counts {
    pub true_positive: usize,
    pub false_positive: usize,
    pub false_negative: usize,
    pub precision: Option<f64>,
    pub recall: Option<f64>,
}

fn counts<T: Ord>(truth: &BTreeSet<T>, observed: &BTreeSet<T>) -> Counts {
    let tp = truth.intersection(observed).count();
    Counts {
        true_positive: tp,
        false_positive: observed.len() - tp,
        false_negative: truth.len() - tp,
        precision: (!observed.is_empty()).then(|| tp as f64 / observed.len() as f64),
        recall: (!truth.is_empty()).then(|| tp as f64 / truth.len() as f64),
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub definition: String,
    pub source_sha256: String,
    pub source_function: Option<String>,
    pub eligible_inputs: Option<usize>,
    pub eligible_operator_subexpressions: Option<usize>,
    pub output_sha256: Option<String>,
    pub status: &'static str,
    pub reason: Option<&'static str>,
    pub input_dependencies: Option<Counts>,
    pub operator_subexpressions: Option<Counts>,
}

/// One explicitly supplied pair, source eligibility decided before output.
/// Unsupported/missing output on an eligible source is unresolved, not excluded.
pub fn compare(source: &str, output: Option<&str>) -> Report {
    compare_lowered(source, output, lower(source), "d1-source-u32-v1")
}

/// No output rewriting: all tools continue to use the same closed C grammar.
pub fn compare_native(
    language: crate::language::Language,
    source: &str,
    output: Option<&str>,
    function: Option<&str>,
    rustc_version: Option<&str>,
) -> Report {
    use crate::language::Language;
    let (truth, definition) = match language {
        Language::C => return compare(source, output),
        Language::Cpp => (lower(source), "d1-cpp-u32-v1"),
        Language::Go => (lower_go(source), "d1-go-u32-v1"),
        Language::Rust => (
            match (function, rustc_version) {
                (Some(f), Some(v)) => lower_mir(source, v, f),
                _ => Err("missing_mir_identity"),
            },
            "d1-rust-mir-u32-v1",
        ),
    };
    let mut report = compare_lowered(source, output, truth, definition);
    if language == Language::Rust {
        report.definition.push('.');
        report
            .definition
            .push_str(&crate::manifest::sha256_bytes(include_bytes!("lang/rust_mir.rs"))[..16]);
    }
    report
}

fn compare_lowered(
    source: &str,
    output: Option<&str>,
    truth: Parsed<Function>,
    definition: &str,
) -> Report {
    let mut r = Report {
        definition: format!(
            "{definition}+{}",
            &crate::manifest::sha256_bytes(include_bytes!("data_flow.rs"))[..16]
        ),
        source_sha256: crate::manifest::sha256_bytes(source.as_bytes()),
        source_function: None,
        eligible_inputs: None,
        eligible_operator_subexpressions: None,
        output_sha256: output.map(|s| crate::manifest::sha256_bytes(s.as_bytes())),
        status: "not_applicable",
        reason: None,
        input_dependencies: None,
        operator_subexpressions: None,
    };
    let truth = match truth {
        Ok(f) => f,
        Err(e) => {
            r.reason = Some(e);
            return r;
        }
    };
    r.source_function = Some(truth.name);
    let (mut ti, mut to) = (BTreeSet::new(), BTreeSet::new());
    truth.result.facts(&mut ti, &mut to);
    r.eligible_inputs = Some(ti.len());
    r.eligible_operator_subexpressions = Some(to.len());
    r.status = "unknown";
    let observed = match output.map(lower) {
        Some(Ok(f)) if f.arity == truth.arity => f,
        Some(Ok(_)) => {
            r.reason = Some("arity_mismatch");
            return r;
        }
        Some(Err(e)) => {
            r.reason = Some(e);
            return r;
        }
        None => {
            r.reason = Some("missing_output");
            return r;
        }
    };
    let (mut oi, mut oo) = (BTreeSet::new(), BTreeSet::new());
    observed.result.facts(&mut oi, &mut oo);
    r.status = "measured";
    r.input_dependencies = Some(counts(&ti, &oi));
    r.operator_subexpressions = Some(counts(&to, &oo));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_and_renaming_keep_facts() {
        let a = "unsigned int f(unsigned int a,unsigned int b){unsigned int x=a+b;return x;}";
        let b = "unsigned int g(unsigned int c,unsigned int d){return d+c;}";
        let r = compare(a, Some(b));
        assert_eq!(r.input_dependencies.unwrap().recall, Some(1.0));
        assert_eq!(r.operator_subexpressions.unwrap().recall, Some(1.0));
    }

    #[test]
    fn operand_order_and_operator_are_not_cfg_shape() {
        let a = "unsigned int f(unsigned int a,unsigned int b){return a-b;}";
        for b in ["b-a", "a+b", "a"] {
            let r = compare(
                a,
                Some(&format!(
                    "unsigned int f(unsigned int a,unsigned int b){{return {b};}}"
                )),
            );
            assert_eq!(r.operator_subexpressions.unwrap().recall, Some(0.0));
        }
    }

    #[test]
    fn erased_dependency_and_empty_truth() {
        let a = "unsigned int f(unsigned int a){return a;}";
        let b = "unsigned int f(unsigned int a){return 0u;}";
        assert_eq!(
            compare(a, Some(b)).input_dependencies.unwrap().recall,
            Some(0.0)
        );
        assert_eq!(compare(b, Some(b)).input_dependencies.unwrap().recall, None);
        assert_eq!(compare(a, None).status, "unknown");
    }

    #[test]
    fn refuses_outside_fragment() {
        for body in [
            "return a++;",
            "return a+a; return a;",
            "return a && a;",
            "return a+1;",
            "return 01u;",
            "return a/0u;",
            "unsigned int x=x;return x;",
            "return a a;",
            "return 4294967296u;",
            "return a; } extra",
        ] {
            let code = format!("unsigned int f(unsigned int a){{{body}}}");
            assert!(lower(&code).is_err(), "{code}");
        }
        assert!(lower("int f(int a){return a;}").is_err());
        let mut code = "unsigned int f(unsigned int a){".to_owned();
        for _ in 0..10 {
            code.push_str("a=a+a;");
        }
        code.push_str("return a;}");
        assert!(lower(&code).is_err());
    }
}

#[cfg(test)]
mod multilingual_tests {
    use super::*;
    use crate::language::Language;

    #[test]
    fn go_precedence_is_not_c_precedence() {
        let source = "func f(a uint32, b uint32, c uint32) uint32 {return a+b&c;}";
        let correct =
            "unsigned int g(unsigned int a,unsigned int b,unsigned int c){return a+(b&c);}";
        let wrong = "unsigned int g(unsigned int a,unsigned int b,unsigned int c){return (a+b)&c;}";
        let compare = |out| compare_native(Language::Go, source, out, None, None);
        assert_eq!(
            compare(Some(correct))
                .operator_subexpressions
                .unwrap()
                .recall,
            Some(1.0)
        );
        assert_eq!(
            compare(Some(wrong)).operator_subexpressions.unwrap().recall,
            Some(0.0)
        );
        let missing = compare(None);
        assert_eq!(missing.status, "unknown");
        assert_eq!(missing.eligible_operator_subexpressions, Some(2));
    }

    #[test]
    fn go_refuses_implicit_semicolons_and_untyped_constants() {
        for source in [
            "func f(a uint32) uint32 {return a+1;}",
            "func f(a uint32) uint32 {return a\n;}",
            "func f(a uint32) uint32 {return g(a);}",
            "func f(a *uint32) uint32 {return *a;}",
            "func f(a uint32) uint32 {return a&&a;}",
        ] {
            assert_eq!(
                compare_native(Language::Go, source, None, None, None).status,
                "not_applicable"
            );
        }
    }

    #[test]
    fn pinned_mir_facts_and_refusal() {
        let version = format!(
            "release: {}\ncommit-hash: {}",
            crate::lang::rust_mir::RELEASE,
            crate::lang::rust_mir::COMMIT
        );
        let artifact = concat!(
            "// WARNING: This output format is intended for human consumers only\n",
            "// and is subject to change without notice. Knock yourself out.\n",
            "// HINT: See also -Z dump-mir for MIR at specific points during compilation.\n",
            "fn f(_1: u32, _2: u32) -> u32 {\n",
            "    let mut _0: u32;\n",
            "    bb0: {\n",
            "        _0 = Sub(copy _1, copy _2);\n",
            "        return;\n",
            "    }\n",
            "}\n"
        );
        let output = "unsigned int g(unsigned int x,unsigned int y){return x-y;}";
        let r = compare_native(
            Language::Rust,
            artifact,
            Some(output),
            Some("f"),
            Some(&version),
        );
        assert_eq!(r.operator_subexpressions.unwrap().recall, Some(1.0));
        let wrong = artifact.replace("Sub(", "SubUnchecked(");
        assert_eq!(
            compare_native(
                Language::Rust,
                &wrong,
                Some(output),
                Some("f"),
                Some(&version)
            )
            .status,
            "not_applicable"
        );
        assert_eq!(
            compare_native(
                Language::Rust,
                artifact,
                Some(output),
                Some("f"),
                Some("wrong")
            )
            .status,
            "not_applicable"
        );
    }

    #[test]
    fn mir_temporaries_are_read_by_move() {
        // `a + b * c` as rustc prints it: the product is a temporary, read by `move`
        let mir = r#"// WARNING: This output format is intended for human consumers only
// and is subject to change without notice. Knock yourself out.
// HINT: See also -Z dump-mir for MIR at specific points during compilation.
fn f(_1: u32, _2: u32, _3: u32) -> u32 {
    debug a => _1;
    debug b => _2;
    debug c => _3;
    let mut _0: u32;
    let mut _4: u32;

    bb0: {
        _4 = Mul(copy _2, copy _3);
        _0 = Add(copy _1, move _4);
        return;
    }
}
"#;
        let version = format!(
            "release: {}\ncommit-hash: {}",
            crate::lang::rust_mir::RELEASE,
            crate::lang::rust_mir::COMMIT
        );
        let out = "unsigned int g(unsigned int a,unsigned int b,unsigned int c){return a+b*c;}";
        let run =
            |mir: &str| compare_native(Language::Rust, mir, Some(out), Some("f"), Some(&version));
        let report = run(mir);
        assert_eq!(report.status, "measured", "{:?}", report.reason);
        assert_eq!(report.operator_subexpressions.unwrap().recall, Some(1.0));
        let unassigned = mir.replace("move _4", "move _9");
        assert_eq!(run(&unassigned).reason, Some("uninitialized_mir_place"));
    }
}
