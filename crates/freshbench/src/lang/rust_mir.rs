//! Version-scoped parser for rustc's human-readable MIR (RFC D2).
//! No lowering or source/DWARF association is performed here.
use std::collections::{BTreeMap, BTreeSet};

pub const RELEASE: &str = "1.100.1";
pub const COMMIT: &str = "20ddd01716a87c0fcf06ae4752d85a4abc15bcdf";
const HEADER: &str = "// WARNING: This output format is intended for human consumers only\n// and is subject to change without notice. Knock yourself out.\n// HINT: See also -Z dump-mir for MIR at specific points during compilation.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BodyKind {
    Function,
    Ctfe,
    Constant,
    Static,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    pub kind: BodyKind,
    pub name: String,
    pub signature: String,
    pub blocks: BTreeMap<u32, Block>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub cleanup: bool,
    /// Statements in compiler order; expressions remain opaque.
    pub statements: Vec<String>,
    pub terminator: Terminator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminatorKind {
    Goto,
    SwitchInt,
    Call,
    Drop,
    Assert,
    Return,
    Unreachable,
    Resume,
    UnwindTerminate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unwind {
    Block(u32),
    Continue,
    Unreachable,
    Terminate(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terminator {
    pub kind: TerminatorKind,
    pub text: String,
    /// Labels are retained, including switch values and otherwise.
    pub normal: Vec<(String, u32)>,
    pub unwind: Option<Unwind>,
}

fn number(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn bb(s: &str) -> Option<u32> {
    number(s.strip_prefix("bb")?)
}

fn place(s: &str) -> bool {
    let s = s.trim_start_matches(['(', '*']);
    s.strip_prefix('_')
        .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
}

fn assignment(s: &str) -> bool {
    s.split_once(" = ")
        .is_some_and(|(lhs, rhs)| place(lhs) && !rhs.is_empty())
}

fn statement(s: &str) -> bool {
    assignment(s)
        || s == "nop"
        || [
            "StorageLive(",
            "StorageDead(",
            "Deinit(",
            "FakeRead(",
            "PlaceMention(",
            "AscribeUserType(",
            "Retag(",
            "SetDiscriminant(",
            "discriminant(",
        ]
        .iter()
        .any(|p| s.starts_with(p) && (s.ends_with(')') || s.contains(" = ")))
}

fn unwind(s: &str) -> Option<Unwind> {
    match s {
        "unwind continue" => Some(Unwind::Continue),
        "unwind unreachable" => Some(Unwind::Unreachable),
        _ => {
            if let Some(n) = s.strip_prefix("unwind: ").and_then(bb) {
                Some(Unwind::Block(n))
            } else {
                let reason = s.strip_prefix("unwind terminate(")?.strip_suffix(')')?;
                matches!(reason, "cleanup" | "abi").then(|| Unwind::Terminate(reason.to_owned()))
            }
        }
    }
}

// Ignore arrows inside string literals. We do not interpret MIR expressions.
fn edge_suffix(s: &str) -> Option<(&str, &str)> {
    let (mut quoted, mut escaped, mut arrow) = (false, false, None);
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
        } else if quoted && c == '\\' {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if !quoted && s[i..].starts_with(" -> ") {
            arrow = Some(i);
        }
    }
    arrow.map(|i| (&s[..i], &s[i + 4..]))
}

fn terminator(s: &str) -> Result<Option<Terminator>, String> {
    use TerminatorKind::*;
    let simple = match s {
        "return" => Some(Return),
        "unreachable" => Some(Unreachable),
        "resume" => Some(Resume),
        "abort" | "terminate(cleanup)" | "terminate(abi)" => Some(UnwindTerminate),
        _ => None,
    };
    let make = |kind, normal, unwind| Terminator {
        kind,
        text: s.to_owned(),
        normal,
        unwind,
    };
    if let Some(kind) = simple {
        return Ok(Some(make(kind, vec![], None)));
    }
    // The actual edge suffix is last, even if the operand contains " -> ".
    let Some((op, edges)) = edge_suffix(s) else {
        return Ok(None);
    };
    let malformed = || format!("unsupported or malformed terminator: {s}");
    let kind = if op == "goto" {
        Goto
    } else if op.starts_with("switchInt(") && op.ends_with(')') {
        SwitchInt
    } else if op.starts_with("drop(") && op.ends_with(')') {
        Drop
    } else if op.starts_with("assert(") && op.ends_with(')') {
        Assert
    } else if assignment(op) && op.ends_with(')') {
        Call
    } else {
        return Err(malformed());
    };
    if kind == Goto {
        return Ok(Some(make(
            kind,
            vec![("goto".into(), bb(edges).ok_or_else(malformed)?)],
            None,
        )));
    }
    let mut normal = Vec::new();
    let mut unw = None;
    let mut labels = BTreeSet::new();
    if let Some(inner) = edges.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        for edge in inner.split(", ") {
            if edge.starts_with("unwind") {
                if unw.is_some() || kind == SwitchInt {
                    return Err(malformed());
                }
                unw = Some(unwind(edge).ok_or_else(malformed)?);
            } else {
                let (label, dest) = edge.split_once(": ").ok_or_else(malformed)?;
                let valid = match kind {
                    SwitchInt => label == "otherwise" || label.parse::<u128>().is_ok(),
                    Drop | Call => label == "return",
                    Assert => label == "success",
                    _ => false,
                };
                if !valid || !labels.insert(label) {
                    return Err(malformed());
                }
                normal.push((label.to_owned(), bb(dest).ok_or_else(malformed)?));
            }
        }
    } else if kind == Call {
        // rustc prints a lone successor without brackets. A call with no
        // normal target whose unwind action is a cleanup block has exactly
        // that one successor (`-> bbN`); `parse` checks it is a cleanup block.
        unw = Some(
            bb(edges)
                .map(Unwind::Block)
                .or_else(|| unwind(edges))
                .ok_or_else(malformed)?,
        );
    } else {
        return Err(malformed());
    }
    if (kind == SwitchInt && (!labels.contains("otherwise") || unw.is_some()))
        || (kind != SwitchInt && unw.is_none())
        || (matches!(kind, Drop | Assert) && normal.len() != 1)
    {
        return Err(malformed());
    }
    Ok(Some(make(kind, normal, unw)))
}

/// Read a `coroutine layout { ... }` section up to its closing line and
/// return the number of saved fields. Its contents are metadata: only their
/// shape is checked (`field _sN: T;`, one `variant_fields` map, one
/// `storage_conflicts` matrix last), so a changed format fails closed.
fn coroutine_layout<'a>(
    lines: &mut impl Iterator<Item = (usize, &'a str)>,
) -> Result<u32, &'static str> {
    let (mut fields, mut variants, mut conflicts) = (0, false, false);
    loop {
        let (_, l) = lines.next().ok_or("unterminated coroutine layout")?;
        if l == "    }" && variants && conflicts {
            return Ok(fields);
        }
        let l = l
            .strip_prefix("        ")
            .filter(|l| !l.starts_with(' ') && !conflicts)
            .ok_or("invalid coroutine layout")?;
        if let Some(field) = l.strip_prefix("field _s") {
            let (id, ty) = field.split_once(": ").ok_or("invalid coroutine field")?;
            if variants || number(id) != Some(fields) || !ty.ends_with(';') {
                return Err("invalid coroutine field");
            }
            fields += 1;
        } else if l == "variant_fields = {" && !variants {
            variants = true;
            loop {
                let (_, v) = lines.next().ok_or("unterminated coroutine layout")?;
                if v == "        }" {
                    break;
                }
                let variant = v
                    .strip_prefix("            ")
                    .filter(|v| !v.starts_with(' ') && v.ends_with("],") && v.contains("): ["));
                if variant.is_none() {
                    return Err("invalid coroutine variant");
                }
            }
        } else if l.starts_with("storage_conflicts = BitMatrix(") && l.ends_with('}') && variants {
            conflicts = true;
        } else {
            return Err("invalid coroutine layout");
        }
    }
}

/// Parse a complete compiler artifact. The version comes from its build record,
/// not from the MIR text (which carries no compiler identity). Unknown or
/// unsupported syntax fails the entire artifact, not just the offending block.
pub fn parse(text: &str, rustc_version: &str) -> Result<Vec<Body>, String> {
    if !rustc_version
        .lines()
        .any(|l| l == format!("release: {RELEASE}"))
        || !rustc_version
            .lines()
            .any(|l| l == format!("commit-hash: {COMMIT}"))
    {
        return Err("unsupported rustc MIR compiler".into());
    }
    let text = text
        .strip_prefix(HEADER)
        .and_then(|s| s.strip_prefix('\n'))
        .ok_or("unknown MIR header")?;
    let mut lines = text.lines().enumerate();
    let mut bodies = Vec::new();
    let mut names = BTreeSet::new();
    let mut allocations = BTreeMap::new();
    let mut ctfe = false;
    while let Some((line, header)) = lines.next() {
        if header.is_empty() {
            continue;
        }
        if header == "// MIR FOR CTFE" && !ctfe {
            ctfe = true;
            continue;
        }
        let err = |reason: &str| format!("MIR line {}: {reason}: {header}", line + 4);
        // Allocation dumps aren't code bodies. Retain no graph for them.
        if let Some((id, rest)) = header.split_once(" (") {
            if id.strip_prefix("alloc").and_then(number).is_some() {
                // The allocation behind a `static` names it first:
                // `allocN (static: PATH, size: S, align: A) {`.
                let sized = match rest.strip_prefix("static: ") {
                    Some(r) => r
                        .split_once(", size: ")
                        .filter(|(path, _)| !path.is_empty())
                        .map(|(_, r)| r),
                    None => rest.strip_prefix("size: "),
                };
                if ctfe || !sized.is_some_and(|r| r.ends_with(") {")) {
                    return Err(err("invalid allocation"));
                }
                let mut dump = vec![header];
                loop {
                    match lines.next() {
                        Some((_, "}")) => break,
                        Some((_, l)) if l.starts_with("    ") => dump.push(l),
                        _ => return Err(err("unterminated allocation")),
                    }
                }
                // rustc repeats the same constant allocation dump after
                // different bodies (e.g. assert! and debug_assert!). Only
                // byte-identical repetitions are valid, not conflicts.
                if let Some(previous) = allocations.insert(id, dump.clone()) {
                    if previous != dump {
                        return Err(err("conflicting allocation dump"));
                    }
                }
                continue;
            }
        }
        let (kind, name) = if let Some(f) = header.strip_prefix("fn ") {
            let (name, _) = f.split_once('(').ok_or_else(|| err("invalid function"))?;
            if !header.ends_with(" {") || !header.contains(") -> ") || name.is_empty() {
                return Err(err("invalid function"));
            }
            (
                if ctfe {
                    BodyKind::Ctfe
                } else {
                    BodyKind::Function
                },
                name,
            )
        } else if let Some(c) = header
            .strip_prefix("const ")
            .or_else(|| header.strip_prefix("static "))
        {
            if ctfe {
                return Err(err("CTFE marker outside function"));
            }
            let (name, rest) = c.split_once(": ").ok_or_else(|| err("invalid constant"))?;
            if !rest.contains(" = ") || !(rest.ends_with(" = {") || rest.ends_with(';')) {
                return Err(err("invalid constant"));
            }
            (
                if header.starts_with("const ") {
                    BodyKind::Constant
                } else {
                    BodyKind::Static
                },
                name,
            )
        } else {
            return Err(err("unknown top-level item"));
        };
        ctfe = false;
        if !names.insert((kind, name)) {
            return Err(err("duplicate body"));
        }
        let mut blocks = BTreeMap::new();
        if header.ends_with(" {") {
            let mut scopes = 0;
            let mut scope_ids = BTreeSet::new();
            let mut local_ids = BTreeSet::new();
            let mut metadata = false;
            // Saved coroutine fields (`_sN`), once a layout has been read.
            let mut coroutine_fields = None;
            loop {
                let (_, l) = lines.next().ok_or_else(|| err("unterminated body"))?;
                if l == "}" && scopes == 0 {
                    break;
                }
                if l.is_empty() {
                    continue;
                }
                if let Some(block) = l.strip_prefix("    ").and_then(|s| s.strip_suffix(": {")) {
                    let (id, cleanup) = match block.strip_suffix(" (cleanup)") {
                        Some(id) => (id, true),
                        None => (block, false),
                    };
                    let id = bb(id).ok_or_else(|| err("invalid block identifier"))?;
                    if scopes != 0 || blocks.contains_key(&id) {
                        return Err(err("duplicate block or unclosed scope"));
                    }
                    let mut statements = Vec::new();
                    let term = loop {
                        let (_, l) = lines.next().ok_or_else(|| err("unterminated block"))?;
                        let s = l
                            .strip_prefix("        ")
                            .and_then(|s| s.strip_suffix(';'))
                            .ok_or_else(|| err("invalid statement or missing terminator"))?;
                        if let Some(term) = terminator(s)? {
                            if !matches!(lines.next(), Some((_, "    }"))) {
                                return Err(err("terminator must end block"));
                            }
                            break term;
                        }
                        if !statement(s) {
                            return Err(err("unknown statement"));
                        }
                        statements.push(s.to_owned());
                    };
                    blocks.insert(
                        id,
                        Block {
                            cleanup,
                            statements,
                            terminator: term,
                        },
                    );
                } else if blocks.is_empty() {
                    // Local declarations and nested debug scopes are metadata.
                    let prefix = "    ".repeat(scopes + 1);
                    let first = !std::mem::replace(&mut metadata, true);
                    if l == "    coroutine layout {" {
                        // A coroutine body (async fn/block/closure) opens with
                        // its saved-local layout. Only closure bodies carry one;
                        // they are separate bodies that `rust_cfg` refuses.
                        if !first || kind != BodyKind::Function || !name.contains("::{closure#") {
                            return Err(err("unexpected coroutine layout"));
                        }
                        coroutine_fields = Some(coroutine_layout(&mut lines).map_err(&err)?);
                    } else if l == "    ".repeat(scopes) + "}" && scopes > 0 {
                        scopes -= 1;
                    } else if let Some(l) = l.strip_prefix(&prefix) {
                        if let Some(id) = l
                            .strip_prefix("scope ")
                            .and_then(|s| s.strip_suffix(" {"))
                            .and_then(number)
                        {
                            if !scope_ids.insert(id) {
                                return Err(err("duplicate scope"));
                            }
                            scopes += 1;
                        } else if let Some(local) = l.strip_prefix("let ") {
                            let local = local.strip_prefix("mut ").unwrap_or(local);
                            let id = local
                                .split_once(": ")
                                .and_then(|(name, _)| name.strip_prefix('_'))
                                .and_then(number)
                                .ok_or_else(|| err("invalid local identifier"))?;
                            if !l.ends_with(';') || !local_ids.insert(id) {
                                return Err(err("invalid or duplicate local"));
                            }
                        } else if let Some(debug) = l.strip_prefix("coroutine debug ") {
                            let field = debug
                                .strip_suffix(';')
                                .and_then(|d| d.split_once(" => "))
                                .and_then(|(_, f)| f.strip_prefix("_s"))
                                .and_then(number);
                            if !field.is_some_and(|f| coroutine_fields.is_some_and(|n| f < n)) {
                                return Err(err("invalid coroutine debug"));
                            }
                        } else if !(l.ends_with(';')
                            && l.starts_with("debug ")
                            && l.contains(" => "))
                        {
                            return Err(err("unknown local metadata"));
                        }
                    } else {
                        return Err(err("invalid local metadata indentation"));
                    }
                } else {
                    return Err(err("unknown body content"));
                }
            }
            if !blocks.contains_key(&0) || blocks[&0].cleanup {
                return Err(err("missing non-cleanup entry bb0"));
            }
            for block in blocks.values() {
                for (_, dest) in &block.terminator.normal {
                    if !blocks.contains_key(dest) || blocks[dest].cleanup != block.cleanup {
                        return Err(err("invalid normal successor"));
                    }
                }
                if let Some(Unwind::Block(dest)) = block.terminator.unwind {
                    if !blocks.get(&dest).is_some_and(|b| b.cleanup) {
                        return Err(err("invalid unwind successor"));
                    }
                }
            }
        }
        bodies.push(Body {
            kind,
            name: name.to_owned(),
            signature: header.to_owned(),
            blocks,
        });
    }
    if ctfe {
        return Err("dangling CTFE marker".into());
    }
    Ok(bodies)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MIR: &str = include_str!("../../tests/fixtures/rust/mir_inputs.mir");
    fn version() -> String {
        format!("release: {RELEASE}\ncommit-hash: {COMMIT}")
    }

    #[test]
    fn pinned_compiler_fixture() {
        let bodies = parse(MIR, &version()).unwrap();
        let get = |name| {
            bodies
                .iter()
                .find(|b| b.name == name && b.kind == BodyKind::Function)
                .unwrap()
        };
        assert_eq!(
            get("generic").blocks[&0].terminator.kind,
            TerminatorKind::Return
        );
        assert_eq!(get("choose").blocks[&0].terminator.normal.len(), 3);
        assert_eq!(
            get("propagate").blocks[&1].terminator.kind,
            TerminatorKind::SwitchInt
        );
        assert_eq!(
            get("checked").blocks[&0].terminator.kind,
            TerminatorKind::Assert
        );
        assert_eq!(get("panic_explicit").blocks[&2].terminator.normal.len(), 0);
        assert_eq!(
            get("cleanup").blocks[&0].terminator.unwind,
            Some(Unwind::Block(4))
        );
        assert!(get("cleanup").blocks[&4].cleanup);
        assert_eq!(
            get("cleanup").blocks[&5].terminator.kind,
            TerminatorKind::Resume
        );
        assert!(bodies
            .iter()
            .any(|b| b.kind == BodyKind::Ctfe && b.name == "Tuple"));
        assert!(bodies
            .iter()
            .any(|b| b.kind == BodyKind::Constant && b.name == "promoted::promoted[0]"));
        assert!(bodies.iter().any(|b| b.name == "closure::{closure#0}"));
    }

    const FORMS: &str = include_str!("../../tests/fixtures/rust/forms_inputs.mir");

    fn function<'a>(bodies: &'a [Body], name: &str) -> &'a Body {
        bodies
            .iter()
            .find(|b| b.name == name && b.kind == BodyKind::Function)
            .unwrap()
    }

    // #196: a call that can only unwind prints its one successor bare.
    #[test]
    fn unwind_only_call_has_a_cleanup_successor_and_no_normal_edge() {
        let bodies = parse(FORMS, &version()).unwrap();
        let f = function(&bodies, "unwind_only");
        let call = &f.blocks[&2].terminator;
        assert_eq!(call.kind, TerminatorKind::Call);
        assert!(call.normal.is_empty());
        assert_eq!(call.unwind, Some(Unwind::Block(6)));
        assert!(f.blocks[&6].cleanup);
        let call = "_3 = std::rt::panic_fmt(move _4) -> bb6;";
        for (old, new) in [
            // not a cleanup block, a missing block, a non-call terminator
            (call, "_3 = std::rt::panic_fmt(move _4) -> bb5;"),
            (call, "_3 = std::rt::panic_fmt(move _4) -> bb99;"),
            (
                "drop(_1) -> [return: bb5, unwind continue];",
                "drop(_1) -> bb5;",
            ),
            (
                "switchInt(copy _2) -> [0: bb3, otherwise: bb1];",
                "switchInt(copy _2) -> bb1;",
            ),
            (call, "_3 = std::rt::panic_fmt(move _4) -> bb6 bb7;"),
        ] {
            assert!(FORMS.contains(old), "{old}");
            assert!(
                parse(&FORMS.replacen(old, new, 1), &version()).is_err(),
                "{old} -> {new}"
            );
        }
    }

    // #197: the allocation behind a static names it before its size.
    #[test]
    fn static_allocation_headers() {
        let bodies = parse(FORMS, &version()).unwrap();
        assert!(bodies.iter().any(|b| b.name == "read_static"));
        assert!(bodies
            .iter()
            .any(|b| b.kind == BodyKind::Static && b.name == "G"));
        // A static's path can contain spaces (`<Unit as Get>::get::X`).
        assert!(FORMS.contains("(static: <Unit as Get>::get::X, size: 4, align: 4) {"));
        assert!(bodies
            .iter()
            .any(|b| b.name == "<impl at forms_inputs.rs:19:1: 19:18>::get"));
        for (old, new) in [
            // a conflicting repeat (alloc2 is already the dump of M)
            ("alloc1 (static: G,", "alloc2 (static: G,"),
            ("alloc1 (static: G,", "alloc1 (mutable: G,"),
            ("alloc1 (static: G,", "alloc1 (static: ,"),
            ("(static: G, size: 4, align: 4) {", "(static: G) {"),
            (
                "(static: G, size: 4, align: 4) {",
                "(static: G, align: 4) {",
            ),
        ] {
            assert!(FORMS.contains(old), "{old}");
            assert!(
                parse(&FORMS.replacen(old, new, 1), &version()).is_err(),
                "{old} -> {new}"
            );
        }
    }

    // #198: a coroutine body opens with its layout; it parses, and the
    // artifact's other functions are kept.
    #[test]
    fn coroutine_layouts() {
        let bodies = parse(FORMS, &version()).unwrap();
        for name in [
            "leaf",
            "leaf::{closure#0}",
            "awaits::{closure#0}",
            "async_block::{closure#0}",
            "async_closure::{closure#0}::{closure#0}",
            "async_closure::{closure#0}::{synthetic#0}",
            "ordinary",
        ] {
            assert!(!function(&bodies, name).blocks.is_empty(), "{name}");
        }
        for (old, new) in [
            // a layout outside a closure body
            ("fn leaf::{closure#0}(", "fn leaf_closure("),
            (
                "storage_conflicts = BitMatrix",
                "storage_conflict = BitMatrix",
            ),
            ("        field _s1: usize;", "        field _s2: usize;"),
            ("        field _s1: usize;", "        field: usize;"),
            (
                "    coroutine debug v => _s0;",
                "    coroutine debug v => _s4;",
            ),
            (
                "    coroutine debug v => _s0;",
                "    coroutine debug v => _1;",
            ),
            // `coroutine debug` in a body without a layout (`ordinary`)
            (
                "    debug x => _1;\n    let mut _0: u32;\n    let mut _2: bool;",
                "    coroutine debug x => _s0;\n    let mut _0: u32;\n    let mut _2: bool;",
            ),
            ("            Returned (1): [],", "            Returned (1)"),
            ("        storage_conflicts = BitMatrix(0x0) {}\n", ""),
        ] {
            assert!(FORMS.contains(old), "{old}");
            assert!(
                parse(&FORMS.replacen(old, new, 1), &version()).is_err(),
                "{old} -> {new}"
            );
        }
    }

    #[test]
    fn repeated_allocation_dumps_must_agree() {
        let text = include_str!("../../tests/fixtures/rust/cfg_yes.mir");
        assert!(parse(text, &version()).is_ok());
        let first = text.find("alloc1 (size: 19, align: 1)").unwrap();
        let second = text[first + 1..]
            .find("alloc1 (size: 19, align: 1)")
            .unwrap()
            + first
            + 1;
        let mut conflict = text.to_owned();
        conflict.replace_range(
            second..second + "alloc1 (size: 19, align: 1)".len(),
            "alloc1 (size: 20, align: 1)",
        );
        assert!(parse(&conflict, &version())
            .unwrap_err()
            .contains("conflicting allocation"));
    }

    #[test]
    fn rejects_unqualified_or_malformed_inputs() {
        assert!(parse(MIR, "release: 1.100.1").is_err());
        for (old, new) in [
            ("goto -> bb4;", "goto -> bb99;"),
            ("bb1: {", "bb0: {"),
            ("return;", "future_terminator;"),
            ("_0 = copy _1;", "future_statement(_1);"),
            ("unwind: bb4", "unwind: bb1"),
            ("otherwise: bb1", "0: bb1"),
            ("fn choose(", "fn generic("),
            ("scope 3 {", "scope 1 {"),
            ("let _5: std::result", "let _6: std::result"),
            ("return;\n    }", "return;\n        return;\n    }"),
        ] {
            assert!(
                parse(&MIR.replacen(old, new, 1), &version()).is_err(),
                "{old} -> {new}"
            );
        }
        assert!(parse(&MIR.replace(HEADER, "// changed format"), &version()).is_err());
        assert!(parse(
            &MIR.replace("_0 = copy _1;", "_0 = const \"literal -> bb99\";"),
            &version()
        )
        .is_ok());
    }
}
