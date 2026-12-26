//! C syntax with tree-sitter-c: finding a function in a translation unit or in
//! a decompiler's output, and counting what its text prints.
//!
//! Source functions and decompiled functions go through the same parser and
//! the same counting, so a difference in a count is a difference in the text.
//! tree-sitter recovers from errors, so the non-standard C that decompilers
//! print (unknown type names, `undefined4`, odd casts) still yields statements.

use std::collections::BTreeMap;

use anyhow::{anyhow, Result};
use serde::Serialize;
use tree_sitter::{Node, Parser, Tree};

pub fn parse(text: &str) -> Result<Tree> {
    parse_with(text, blank_line_markers(text))
}

/// Parse decompiler output for target `name`. For plain C identifiers this is
/// identical to [`parse`]. When the requested symbol itself is not a valid C
/// identifier (for example a Go qualified name containing `.`, `/`, `-`, or
/// `(*...)`), top-level declarator occurrences of that exact symbol name are
/// masked with equal-length underscores in the parsed copy so `tree-sitter-c`
/// can parse the function header without changing byte offsets, body text, or
/// any tool-specific syntax.
pub fn parse_for_function(text: &str, name: &str) -> Result<Tree> {
    if is_c_identifier(name) {
        return parse(text);
    }
    let blanked = blank_line_markers(text);
    let masked = mask_non_c_target_name(blanked.as_deref().unwrap_or(text), name).or(blanked);
    parse_with(text, masked)
}

fn parse_with(text: &str, prepared: Option<String>) -> Result<Tree> {
    let mut p = Parser::new();
    p.set_language(&tree_sitter_c::LANGUAGE.into())
        .map_err(|e| anyhow!("tree-sitter-c: {e}"))?;
    p.parse(prepared.as_deref().unwrap_or(text), None)
        .ok_or_else(|| anyhow!("tree-sitter returned no tree"))
}

fn is_c_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Replace top-level declarator occurrences of non-C target symbol `name`
/// (preceded by start-of-input, whitespace or `*`, followed by optional
/// whitespace and `(`) with `'_'` of the exact same byte length, skipping
/// comments, literals and function bodies.
fn mask_non_c_target_name(src: &str, name: &str) -> Option<String> {
    if name.is_empty() || is_c_identifier(name) {
        return None;
    }
    let bytes = src.as_bytes();
    let needle = name.as_bytes();
    let mut out: Option<Vec<u8>> = None;
    let mut i = 0;
    let mut depth = 0usize;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"//") {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            i += 2;
            while i + 1 < bytes.len() && !bytes[i..].starts_with(b"*/") {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if matches!(bytes[i], b'"' | b'\'') {
            let q = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                let end = bytes[i] == q;
                i += 1;
                if end {
                    break;
                }
            }
            continue;
        }
        if bytes[i] == b'{' {
            depth += 1;
            i += 1;
            continue;
        }
        if bytes[i] == b'}' {
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if depth == 0 && bytes[i..].starts_with(needle) {
            let before_ok = i == 0 || bytes[i - 1].is_ascii_whitespace() || bytes[i - 1] == b'*';
            let mut after = i + needle.len();
            while after < bytes.len() && bytes[after].is_ascii_whitespace() {
                after += 1;
            }
            let after_ok = after < bytes.len() && bytes[after] == b'(';
            if before_ok && after_ok {
                let buf = out.get_or_insert_with(|| bytes.to_vec());
                buf[i..i + needle.len()].fill(b'_');
                i += needle.len();
                continue;
            }
        }
        i += 1;
    }
    out.and_then(|buf| String::from_utf8(buf).ok())
}

/// A preprocessor line marker: `# 51 "file.c" 3` or `#line 51 "file.c"`.
fn is_line_marker(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix('#') else {
        return false;
    };
    let rest = rest.trim_start();
    rest.starts_with(|c: char| c.is_ascii_digit())
        || rest
            .strip_prefix("line")
            .is_some_and(|r| r.starts_with([' ', '\t']))
}

/// The text with every line marker replaced by spaces of the same length, or
/// None when it has none. GCC's `-E` puts markers inside expressions wherever
/// a system-header macro expands (`key[\n# 51 "x.c" 3\n 32\n# 51 "x.c"\n]`);
/// tree-sitter-c accepts directives only between statements, so such a
/// function parsed as ERROR and its definition was not found. Markers carry
/// no C meaning, and blanking them in place keeps every byte offset, so nodes
/// still index the original text.
fn blank_line_markers(text: &str) -> Option<String> {
    if !text.lines().any(is_line_marker) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if is_line_marker(body) {
            out.extend(std::iter::repeat_n(' ', body.len()));
            out.push_str(&line[body.len()..]);
        } else {
            out.push_str(line);
        }
    }
    Some(out)
}

pub fn text<'a>(n: Node, src: &'a str) -> &'a str {
    &src[n.byte_range()]
}

/// The declared name of a function_definition (through pointer/attributed declarators).
pub fn function_name<'a>(def: Node, src: &'a str) -> Option<&'a str> {
    let mut d = def.child_by_field_name("declarator")?;
    loop {
        match d.kind() {
            "function_declarator"
            | "pointer_declarator"
            | "parenthesized_declarator"
            | "attributed_declarator" => {
                d = d
                    .child_by_field_name("declarator")
                    .or_else(|| d.named_child(0))?;
            }
            "identifier" => return Some(text(d, src)),
            _ => return None,
        }
    }
}

/// Top-level function definitions: name -> node; a name defined twice maps to None.
pub fn definitions<'t>(tree: &'t Tree, src: &str) -> BTreeMap<String, Option<Node<'t>>> {
    let mut out: BTreeMap<String, Option<Node<'t>>> = BTreeMap::new();
    let root = tree.root_node();
    let mut cur = root.walk();
    for child in root.named_children(&mut cur) {
        collect_defs(child, src, &mut out);
    }
    out
}

fn collect_defs<'t>(n: Node<'t>, src: &str, out: &mut BTreeMap<String, Option<Node<'t>>>) {
    match n.kind() {
        "function_definition" => {
            if let Some(name) = function_name(n, src) {
                out.entry(name.to_string())
                    .and_modify(|e| *e = None)
                    .or_insert(Some(n));
            }
        }
        // `extern "C" { ... }`-like wrappers and preprocessor conditionals left in the
        // text; and ERROR: tree-sitter's error recovery can wrap a long stretch of a
        // TU, function definitions included, in one ERROR node
        "ERROR"
        | "linkage_specification"
        | "declaration_list"
        | "preproc_if"
        | "preproc_ifdef"
        | "preproc_else"
        | "preproc_elif" => {
            let mut c = n.walk();
            for ch in n.named_children(&mut c) {
                collect_defs(ch, src, out);
            }
        }
        _ => {}
    }
}

/// The function a decompiler printed for `name`: its definition if present,
/// else the only definition in the text. None when absent or ambiguous.
pub fn output_function<'t>(tree: &'t Tree, src: &str, name: &str) -> Option<Node<'t>> {
    let defs = definitions(tree, src);
    if let Some(found) = defs.get(name) {
        return *found;
    }
    let all: Vec<_> = defs.values().flatten().collect();
    if all.len() == 1 {
        Some(*all[0])
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Features {
    pub goto: u32,
    pub labels: u32,
    pub returns: u32,
    pub ifs: u32,
    pub loops: u32,
    pub switches: u32,
    pub cases: u32,
    pub logical_and: u32,
    pub logical_or: u32,
    pub ternary: u32,
    pub indirect_calls: u32,
    pub parse_errors: u32,
    /// Direct calls by callee name.
    pub calls: BTreeMap<String, u32>,
    /// Integer and character literals by value.
    #[serde(skip)]
    pub int_constants: BTreeMap<i128, u32>,
    /// String literals by content, escapes decoded (adjacent literals joined).
    #[serde(skip)]
    pub strings: BTreeMap<Vec<u8>, u32>,
    /// Direct calls by (callee name, argument count).
    #[serde(skip)]
    pub call_args: BTreeMap<(String, u32), u32>,
    /// Member accesses (`a.b`, `p->b`).
    pub members: u32,
}

impl Features {
    pub fn n_calls(&self) -> u32 {
        self.calls.values().sum()
    }
}

/// Counts over the subtree of `n` (normally a function_definition).
pub fn features(n: Node, src: &str) -> Features {
    let mut f = Features::default();
    let mut stack = vec![n];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "goto_statement" => f.goto += 1,
            "labeled_statement" => f.labels += 1,
            "return_statement" => f.returns += 1,
            "if_statement" => f.ifs += 1,
            "for_statement" | "while_statement" | "do_statement" => f.loops += 1,
            "switch_statement" => f.switches += 1,
            "case_statement" => f.cases += 1,
            "conditional_expression" => f.ternary += 1,
            "ERROR" => f.parse_errors += 1,
            "binary_expression" => match n.child_by_field_name("operator").map(|o| o.kind()) {
                Some("&&") => f.logical_and += 1,
                Some("||") => f.logical_or += 1,
                _ => {}
            },
            "call_expression" => match n.child_by_field_name("function") {
                Some(func) if func.kind() == "identifier" => {
                    let name = text(func, src).to_string();
                    let args = n.child_by_field_name("arguments").map_or(0, |a| {
                        let mut c = a.walk();
                        a.named_children(&mut c)
                            .filter(|x| x.kind() != "comment")
                            .count() as u32
                    });
                    *f.call_args.entry((name.clone(), args)).or_default() += 1;
                    *f.calls.entry(name).or_default() += 1;
                }
                _ => f.indirect_calls += 1,
            },
            "number_literal" | "char_literal" => {
                let v = if n.kind() == "char_literal" {
                    char_value(text(n, src))
                } else {
                    int_value(text(n, src))
                };
                if let Some(v) = v {
                    let neg = n.parent().is_some_and(|p| {
                        p.kind() == "unary_expression"
                            && p.child_by_field_name("operator")
                                .is_some_and(|o| o.kind() == "-")
                    });
                    *f.int_constants.entry(if neg { -v } else { v }).or_default() += 1;
                }
                continue;
            }
            "string_literal" | "concatenated_string" => {
                // adjacent literals are one string; their parts are not counted again
                let mut bytes = Vec::new();
                let mut ok = true;
                if n.kind() == "string_literal" {
                    ok &= decode_string(text(n, src), &mut bytes);
                } else {
                    let mut c = n.walk();
                    for part in n.named_children(&mut c) {
                        ok &= part.kind() == "string_literal"
                            && decode_string(text(part, src), &mut bytes);
                    }
                }
                if ok {
                    *f.strings.entry(bytes).or_default() += 1;
                }
                continue;
            }
            "field_expression" => f.members += 1,
            _ => {}
        }
        let mut c = n.walk();
        let kids: Vec<_> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    f
}

/// Assembler names given to declared functions: `extern int sscanf (...)
/// __asm__ ("" "__isoc23_sscanf");` makes every call to `sscanf` in this
/// translation unit a call to the symbol `__isoc23_sscanf`. glibc's headers
/// redirect `scanf`, `strtol` and their kind like this in every TU that
/// includes them. Declarations inside function bodies are left out.
pub fn asm_labels(tree: &Tree, src: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "function_definition" => continue,
            "function_declarator" => {
                let name = n
                    .child_by_field_name("declarator")
                    .filter(|d| d.kind() == "identifier")
                    .map(|d| text(d, src).to_string());
                let mut c = n.walk();
                let asm = n
                    .named_children(&mut c)
                    .find(|x| x.kind() == "gnu_asm_expression")
                    .and_then(|a| a.child_by_field_name("assembly_code"));
                if let (Some(name), Some(code)) = (name, asm) {
                    let mut bytes = Vec::new();
                    let ok = if code.kind() == "string_literal" {
                        decode_string(text(code, src), &mut bytes)
                    } else {
                        let mut c = code.walk();
                        let parts: Vec<_> = code.named_children(&mut c).collect();
                        parts.iter().all(|part| {
                            part.kind() == "string_literal"
                                && decode_string(text(*part, src), &mut bytes)
                        })
                    };
                    if let (true, Ok(label)) = (ok, String::from_utf8(bytes)) {
                        if !label.is_empty() {
                            out.insert(name, label);
                        }
                    }
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        stack.extend(n.named_children(&mut c));
    }
    out
}

/// Strip a string or character literal's encoding prefix and quotes.
fn literal_body(lit: &str, quote: char) -> Option<&str> {
    let s = lit
        .trim_start_matches("u8")
        .trim_start_matches(['L', 'u', 'U']);
    s.strip_prefix(quote)?.strip_suffix(quote)
}

/// Append the bytes a C literal body denotes (escapes decoded, UTF-8 for
/// universal character names). False when an escape is malformed.
fn decode_escapes(body: &str, out: &mut Vec<u8>) -> bool {
    let mut it = body.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\\' {
            let mut b = [0; 4];
            out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            continue;
        }
        let Some(e) = it.next() else { return false };
        match e {
            'n' => out.push(b'\n'),
            't' => out.push(b'\t'),
            'r' => out.push(b'\r'),
            'a' => out.push(7),
            'b' => out.push(8),
            'f' => out.push(12),
            'v' => out.push(11),
            'e' | 'E' => out.push(27),
            '0'..='7' => {
                let mut v = e.to_digit(8).unwrap_or(0);
                for _ in 0..2 {
                    match it.peek().and_then(|d| d.to_digit(8)) {
                        Some(d) => {
                            v = v * 8 + d;
                            it.next();
                        }
                        None => break,
                    }
                }
                out.push(v as u8);
            }
            'x' => {
                let mut v: u32 = 0;
                let mut n = 0;
                while let Some(d) = it.peek().and_then(|d| d.to_digit(16)) {
                    v = v.wrapping_mul(16).wrapping_add(d);
                    n += 1;
                    it.next();
                }
                if n == 0 {
                    return false;
                }
                out.push(v as u8);
            }
            'u' | 'U' => {
                let len = if e == 'u' { 4 } else { 8 };
                let hex: String = (0..len).filter_map(|_| it.next()).collect();
                let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) else {
                    return false;
                };
                let mut b = [0; 4];
                out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
            }
            other => {
                // \\ \' \" \? and unknown escapes stand for the character itself
                let mut b = [0; 4];
                out.extend_from_slice(other.encode_utf8(&mut b).as_bytes());
            }
        }
    }
    true
}

fn decode_string(lit: &str, out: &mut Vec<u8>) -> bool {
    literal_body(lit, '"').is_some_and(|b| decode_escapes(b, out))
}

/// Value of a character literal of one character; None otherwise.
pub fn char_value(lit: &str) -> Option<i128> {
    let mut bytes = Vec::new();
    if !decode_escapes(literal_body(lit, '\'')?, &mut bytes) {
        return None;
    }
    match std::str::from_utf8(&bytes) {
        Ok(s) if s.chars().count() == 1 => s.chars().next().map(|c| i128::from(u32::from(c))),
        // one byte that is not UTF-8 (`'\xff'`)
        _ if bytes.len() == 1 => Some(i128::from(bytes[0])),
        _ => None,
    }
}

/// Value of an integer literal (suffixes ignored); None for floating point.
pub fn int_value(lit: &str) -> Option<i128> {
    let s = lit.trim_end_matches(['u', 'U', 'l', 'L']);
    let s = s.replace('\'', "");
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return i128::from_str_radix(h, 16).ok();
    }
    if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        return i128::from_str_radix(b, 2).ok();
    }
    if s.contains(['.', 'e', 'E', 'f', 'F', 'p', 'P']) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return i128::from_str_radix(&s[1..], 8).ok();
    }
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feats(code: &str, name: &str) -> Features {
        let t = parse(code).unwrap();
        let def = output_function(&t, code, name).expect("function");
        features(def, code)
    }

    #[test]
    fn control_counts() {
        let src = r#"
int f(int a, int b) {
    if (a && b || !a) goto out;
    for (int i = 0; i < a; i++) { a += i; }
    while (b) b--;
    do { a++; } while (a < 10);
    switch (a) { case 1: return 1; case 2: break; default: return 0; }
    b = a ? 1 : 2;
out:
    return b;
}"#;
        let f = feats(src, "f");
        assert_eq!(
            (f.goto, f.labels, f.returns, f.ifs, f.loops, f.switches, f.cases),
            (1, 1, 3, 1, 3, 1, 3)
        );
        assert_eq!(
            (f.logical_and, f.logical_or, f.ternary, f.parse_errors),
            (1, 1, 1, 0)
        );
    }

    #[test]
    fn calls_and_comments() {
        let code = r#"extern long syscall(long n, ...);
/* goto x; foo(); */
unsigned g(long p) {
    x = (int)foo(p) + sizeof(int);
    s->cb(p);
    if (!bar(1)) return baz(2, qux(3)); // nope();
    return 0;
}"#;
        let f = feats(code, "g");
        let want: BTreeMap<String, u32> = [("bar", 1), ("baz", 1), ("foo", 1), ("qux", 1)]
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        assert_eq!(f.calls, want);
        assert_eq!(f.indirect_calls, 1);
        assert_eq!(f.goto, 0);
    }

    #[test]
    fn constants() {
        let f = feats(
            "void h(void){ x = 0x10 + 010 - 3; y = -7; z = 1.5; w = 42u; }",
            "h",
        );
        assert_eq!(f.int_constants.get(&16), Some(&1));
        assert_eq!(f.int_constants.get(&8), Some(&1));
        assert_eq!(f.int_constants.get(&3), Some(&1));
        assert_eq!(f.int_constants.get(&-7), Some(&1));
        assert_eq!(f.int_constants.get(&42), Some(&1));
        assert_eq!(int_value("0xffUL"), Some(255));
        assert_eq!(int_value("1e3"), None);
    }

    #[test]
    fn strings_chars_arguments_and_members() {
        let f = feats(
            r#"void k(struct s *p){ puts("a\tb" "c"); printf("%d\x41\101\n", p->x, q.y.z); c = 'A' + '\n' + -'\x01'; g(/* none */); }"#,
            "k",
        );
        let s = |v: &[u8]| f.strings.get(v).copied();
        assert_eq!(s(b"a\tbc"), Some(1));
        assert_eq!(s(b"%dAA\n"), Some(1));
        assert_eq!(
            f.strings.len(),
            2,
            "the parts of a joined literal are not counted again"
        );
        assert_eq!(f.int_constants.get(&65), Some(&1));
        assert_eq!(f.int_constants.get(&10), Some(&1));
        assert_eq!(f.int_constants.get(&-1), Some(&1));
        let args = |n: &str, a: u32| f.call_args.get(&(n.to_string(), a)).copied();
        assert_eq!(args("puts", 1), Some(1));
        assert_eq!(args("printf", 3), Some(1));
        assert_eq!(args("g", 0), Some(1), "a comment is not an argument");
        assert_eq!(f.members, 3);
        assert_eq!(char_value("L'x'"), Some(120));
        assert_eq!(char_value("'ab'"), None);
        assert_eq!(char_value("'\\xff'"), Some(255));
    }

    #[test]
    fn assembler_names_of_declarations() {
        let src = "extern int sscanf (const char *__s, const char *__format, ...) __asm__ (\"\" \"__isoc23_sscanf\") __attribute__ ((__nothrow__ , __leaf__));\n\
extern long int strtol (const char *__restrict __nptr, char **__restrict __endptr, int __base) __asm__ (\"__isoc23_strtol\");\n\
extern int plain (int);\nint f(void) { extern int inner(void) __asm__(\"x\"); return sscanf(\"1\", \"%d\") + inner(); }\n";
        let t = parse(src).unwrap();
        let l = asm_labels(&t, src);
        assert_eq!(l.get("sscanf").map(String::as_str), Some("__isoc23_sscanf"));
        assert_eq!(l.get("strtol").map(String::as_str), Some("__isoc23_strtol"));
        assert_eq!(l.len(), 2, "{l:?}");
    }

    #[test]
    fn definitions_skip_prototypes_and_flag_duplicates() {
        let tu = "static int helper(int x);\nstatic int *helper2(void) { return 0; }\nstatic int\nhelper(int x)\n{ return x; }\nint dup(void){return 1;}\nint dup(void){return 2;}\n";
        let t = parse(tu).unwrap();
        let d = definitions(&t, tu);
        assert!(d["helper"].is_some());
        assert!(d["helper2"].is_some());
        assert!(d["dup"].is_none());
        assert!(!d.contains_key("nothere"));
    }

    /// GCC -E output: line markers inside an option-table initializer, where
    /// a system-header macro expanded. Shape found by minimizing a real GCC
    /// 16.2.0 TU whose definition tree-sitter-c lost; identifiers are made up.
    const GCC_MARKERS: &str = "int run(int n, char **v)\n{\n char buf[\n ];\n static struct opt table[] = {\n  {\"alpha\",\n ((void *)0)\n , 'a'},\n  {\"beta\",\n# 12 \"t.c\" 3\n   0\n# 12 \"t.c\"\n   , 'b'},\n  {\"gamma\",\n# 13 \"t.c\" 3\n   1\n# 13 \"t.c\"\n   , 'g'},\n  {\"delta\",\n   1\n   , 'd'},\n };\n while ((c = next(n, v, table)) != -1) {\n  switch (c) {\n  }\n }\n return finish(buf, c);\n}\n";

    #[test]
    fn line_markers_inside_expressions() {
        let plain: String = GCC_MARKERS
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| format!("{l}\n"))
            .collect();
        let graph = |src: &str| {
            let t = parse(src).unwrap();
            let d = definitions(&t, src);
            let def = d.get("run").copied().flatten().expect("cmd defined once");
            assert_eq!(
                text(def, src).lines().next(),
                Some("int run(int n, char **v)")
            );
            crate::cfg::build(def, src)
        };
        // the same function with and without markers: same graph
        assert_eq!(graph(GCC_MARKERS), graph(&plain));
        assert!(is_line_marker("#line 7 \"a.c\""));
        assert!(!is_line_marker("#define X 1"));
        assert!(!is_line_marker("#linex"));
        assert_eq!(blank_line_markers("int x;\n"), None);
    }

    #[test]
    fn definitions_inside_error_recovery() {
        // a real function (lumabri) whose `(typeof(*seen)){a, b}` compound literal makes
        // tree-sitter-c wrap the rest of the file, the next definition included, in ERROR
        let tu = include_str!("../tests/fixtures/typeof_compound_literal.c");
        let t = parse(tu).unwrap();
        let top = t.root_node();
        let mut c = top.walk();
        let has_error = top.children(&mut c).any(|n| n.kind() == "ERROR");
        assert!(has_error, "fixture must trigger error recovery");
        let d = definitions(&t, tu);
        assert!(
            d.get("after").is_some_and(|x| x.is_some()),
            "{:?}",
            d.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn decompiler_types_still_parse_statements() {
        let code = "undefined4 FUN_00401000(undefined8 param_1)\n{\n  uint uVar1;\n  uVar1 = func_0x00401200(param_1);\n  if (uVar1 == 0) { return 1; }\n  return 0;\n}\n";
        let t = parse(code).unwrap();
        let def = output_function(&t, code, "other_name").expect("only definition is taken");
        let f = features(def, code);
        assert_eq!((f.ifs, f.returns), (1, 2));
        assert_eq!(f.calls.get("func_0x00401200"), Some(&1));
    }

    #[test]
    fn non_c_target_symbol_name_parses_without_error() {
        let go_name = "github.com/yuin/gopher-lua.(*LFunction).Type";
        let kuna = format!("unsigned long {go_name}(void)\n{{\n  return 4;\n}}\n");
        let borer = format!("uint32_t {go_name}()\n{{\n  return 4;\n}}\n");
        for code in [&kuna, &borer] {
            // Raw tree-sitter-c loses the definition on `-`, `/`, `(*...)`.
            let raw = parse(code).unwrap();
            assert!(output_function(&raw, code, go_name).is_none(), "{code}");
            // Masking only the exact requested declarator name restores clean parsing
            // while keeping byte offsets pointing at the original symbol name.
            let t = parse_for_function(code, go_name).unwrap();
            let def = output_function(&t, code, go_name).expect("definition found");
            assert!(!def.has_error(), "unexpected parse error in {code}");
            assert_eq!(function_name(def, code), Some(go_name));
            assert_eq!(features(def, code).returns, 1);
        }

        // Plain dotted Go name (`main.main`) no longer triggers `parse_recovered`.
        let main_code = "void main.main(void)\n{\n  return;\n}\n";
        let t = parse_for_function(main_code, "main.main").unwrap();
        let def = output_function(&t, main_code, "main.main").expect("main.main found");
        assert!(!def.has_error(), "main.main should parse cleanly");
        assert_eq!(function_name(def, main_code), Some("main.main"));
    }

    #[test]
    fn mask_non_c_target_name_leaves_comments_literals_bodies_and_other_names_alone() {
        let name = "pkg/sub-a.(*T).F";
        // C identifiers short-circuit without allocation.
        assert_eq!(mask_non_c_target_name("int foo(void){}", "foo"), None);
        // Comment, string literal, and body call occurrences are left untouched.
        let code = format!(
            "// {name}(void)\n/* {name}(void) */\nvoid {name}(void);\nvoid {name}(void) {{\n  const char *s = \"{name}(x)\";\n  {name}();\n}}\n"
        );
        let masked = mask_non_c_target_name(&code, name).expect("header masked");
        assert_eq!(masked.len(), code.len());
        assert_eq!(masked.matches(&format!("{name}(")).count(), 4);
        assert_eq!(masked.matches(&"_".repeat(name.len())).count(), 2);
        // Unrequested non-C symbols and non-C return syntax are not touched.
        let other = "xunknown1  [16] func_0x1(void) { return; }\n";
        assert_eq!(mask_non_c_target_name(other, name), None);
    }
}
