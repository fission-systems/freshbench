//! How many selected functions are the same function: a source-level clone
//! audit of a corpus.
//!
//! Hashing compiled bytes does not find duplicates: the same source compiles to
//! different bytes in different binaries, and different sources can compile to
//! the same bytes. This module compares the selected functions' source
//! definitions instead, at three levels of the usual clone taxonomy:
//!
//! * `exact` (type 1): the same token stream, comments and layout aside, with
//!   the function's own name masked (a copy under another name is a copy);
//! * `renamed` (type 2): additionally every identifier replaced by its
//!   first-occurrence index (consistent renaming of variables, fields, types,
//!   callees);
//! * `shape` (type 2, blind): additionally every literal masked.
//!
//! Each level groups the distinct functions (project, source file, name) of the
//! corpus. A group of `k` functions holds `k - 1` redundant ones; a row is
//! redundant when its function is. Small functions collide at the blind level
//! by construction (`return x;`), which is why the token count is reported.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tree_sitter::Node;

use crate::csyntax;
use crate::language::Language;
use crate::manifest::hex;

/// Maximum percentage of `unreadable` functions allowed before
/// `report::dedup` refuses to produce a deduplicated view from a clone audit.
pub const MAX_DEDUP_UNREADABLE_PCT: usize = 5;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, clap::ValueEnum,
)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Exact,
    Renamed,
    Shape,
}

pub const LEVELS: [Level; 3] = [Level::Exact, Level::Renamed, Level::Shape];

fn is_identifier(kind: &str) -> bool {
    matches!(
        kind,
        "identifier" | "field_identifier" | "type_identifier" | "statement_identifier"
    )
}

fn is_literal(kind: &str) -> bool {
    matches!(
        kind,
        "number_literal" | "string_content" | "escape_sequence" | "character" | "system_lib_string"
    )
}

/// The definition's leaf tokens (comments dropped), normalized for `level`.
pub fn tokens(def: Node, src: &str, level: Level) -> Vec<String> {
    let own = csyntax::function_name(def, src);
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut out = Vec::new();
    let mut stack = vec![def];
    while let Some(n) = stack.pop() {
        if n.kind() == "comment" {
            continue;
        }
        if n.child_count() == 0 {
            let t = &src[n.byte_range()];
            let k = n.kind();
            out.push(if is_identifier(k) && Some(t) == own {
                "$self".to_string()
            } else if level >= Level::Renamed && is_identifier(k) {
                let next = names.len();
                format!("$i{}", names.entry(t).or_insert(next))
            } else if level >= Level::Shape && is_literal(k) {
                "$lit".to_string()
            } else {
                t.to_string()
            });
            continue;
        }
        let mut c = n.walk();
        let kids: Vec<_> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

fn hash_tokens(tokens: &[String]) -> String {
    let mut h = Sha256::new();
    for (i, t) in tokens.iter().enumerate() {
        if i > 0 {
            h.update(b" ");
        }
        h.update(t.as_bytes());
    }
    hex(&h.finalize())
}

pub fn fingerprint(def: Node, src: &str, level: Level) -> String {
    hash_tokens(&tokens(def, src, level))
}

fn go_parse(src: &str) -> Option<tree_sitter::Tree> {
    let mut p = tree_sitter::Parser::new();
    p.set_language(&tree_sitter_go::LANGUAGE.into()).ok()?;
    let tree = p.parse(src, None)?;
    if tree.root_node().has_error() {
        return None;
    }
    Some(tree)
}

fn go_package<'a>(tree: &tree_sitter::Tree, src: &'a str) -> Option<&'a str> {
    let root = tree.root_node();
    root.named_children(&mut root.walk())
        .find(|n| n.kind() == "package_clause")
        .and_then(|n| n.named_child(0))
        .and_then(|n| src.get(n.byte_range()))
}

fn go_symbol_and_name<'a>(def: Node<'_>, src: &'a str, prefix: &str) -> Option<(String, &'a str)> {
    if def.child_by_field_name("type_parameters").is_some() {
        return None;
    }
    let name = def
        .child_by_field_name("name")
        .and_then(|n| src.get(n.byte_range()))?;
    if name == "init" {
        return None;
    }
    let symbol = if def.kind() == "method_declaration" {
        let receiver = def.child_by_field_name("receiver")?;
        let params: Vec<_> = receiver
            .named_children(&mut receiver.walk())
            .filter(|n| n.kind() == "parameter_declaration")
            .collect();
        let [param] = params.as_slice() else {
            return None;
        };
        let ty = param.child_by_field_name("type")?;
        let recv = match ty.kind() {
            "type_identifier" => src.get(ty.byte_range())?.to_owned(),
            "pointer_type" => {
                let inner = ty
                    .named_child(0)
                    .filter(|n| n.kind() == "type_identifier")?;
                format!("(*{})", src.get(inner.byte_range())?)
            }
            _ => return None,
        };
        format!("{prefix}.{recv}.{name}")
    } else if def.kind() == "function_declaration" {
        format!("{prefix}.{name}")
    } else {
        return None;
    };
    Some((symbol, name))
}

fn go_top_defs<'a>(tree: &'a tree_sitter::Tree) -> Vec<Node<'a>> {
    let root = tree.root_node();
    root.named_children(&mut root.walk())
        .filter(|n| matches!(n.kind(), "function_declaration" | "method_declaration"))
        .collect()
}

fn go_match_def<'a>(
    tree: &'a tree_sitter::Tree,
    src: &'a str,
    source_rel: &str,
    line: Option<u32>,
    symbol: &str,
) -> Option<(Node<'a>, &'a str)> {
    let pkg = go_package(tree, src)?;
    let prefix = if pkg == "main" {
        "main"
    } else {
        source_rel.rsplit_once('/')?.0
    };
    let mut matches = Vec::new();
    for def in go_top_defs(tree) {
        if let Some(l) = line {
            let at_line = def.start_position().row + 1 == l as usize
                || def
                    .child_by_field_name("name")
                    .is_some_and(|n| n.start_position().row + 1 == l as usize);
            if !at_line {
                continue;
            }
        }
        let Some((sym, own)) = go_symbol_and_name(def, src, prefix) else {
            continue;
        };
        if sym == symbol {
            matches.push((def, own));
        }
    }
    if matches.len() == 1 {
        matches.pop()
    } else {
        None
    }
}

fn go_is_identifier(kind: &str) -> bool {
    matches!(
        kind,
        "identifier" | "field_identifier" | "type_identifier" | "package_identifier"
    )
}

fn go_is_literal(kind: &str) -> bool {
    matches!(
        kind,
        "int_literal"
            | "float_literal"
            | "imaginary_literal"
            | "rune_literal"
            | "interpreted_string_literal_content"
            | "raw_string_literal_content"
            | "raw_string_literal"
            | "escape_sequence"
    )
}

/// Go AST leaf tokens (comments dropped), normalized for `level`.
fn go_tokens(def: Node, src: &str, own: &str, level: Level) -> Vec<String> {
    let mut names: HashMap<&str, usize> = HashMap::new();
    let mut out = Vec::new();
    let mut stack = vec![def];
    while let Some(n) = stack.pop() {
        if n.kind() == "comment" {
            continue;
        }
        if n.child_count() == 0 {
            let t = &src[n.byte_range()];
            let k = n.kind();
            out.push(if go_is_identifier(k) && t == own {
                "$self".to_string()
            } else if level >= Level::Renamed && go_is_identifier(k) {
                let next = names.len();
                format!("$i{}", names.entry(t).or_insert(next))
            } else if level >= Level::Shape && go_is_literal(k) {
                "$lit".to_string()
            } else {
                t.to_string()
            });
            continue;
        }
        let mut c = n.walk();
        let kids: Vec<_> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out
}

fn go_fingerprint(def: Node, src: &str, own: &str, level: Level) -> String {
    hash_tokens(&go_tokens(def, src, own, level))
}

/// One distinct selected function and how many rows it has.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Function {
    pub project: String,
    pub source: String,
    pub name: String,
    pub rows: usize,
    pub tokens: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Group {
    pub tokens: usize,
    pub projects: usize,
    pub members: Vec<Function>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LevelReport {
    pub level: Level,
    /// groups of two or more distinct functions
    pub groups: usize,
    pub cross_project_groups: usize,
    /// distinct functions minus groups (what deduplication would remove)
    pub redundant_functions: usize,
    pub redundant_rows: usize,
    /// redundant functions whose definition has at least 50 tokens
    pub redundant_functions_50_tokens: usize,
    /// the largest groups, then by token count
    pub top: Vec<Group>,
}

/// Selected functions that also occur in another corpus, per level.
#[derive(Debug, Serialize, Deserialize)]
pub struct Overlap {
    pub level: Level,
    pub functions: usize,
    pub rows: usize,
    pub functions_50_tokens: usize,
    /// up to `top` of them
    pub examples: Vec<Function>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    /// the architecture audited (`--arch`); preprocessed text differs per
    /// architecture, so clone groups are per architecture
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arch: Option<String>,
    pub rows: usize,
    pub functions: usize,
    /// functions whose definition could not be read back (counted, not grouped)
    pub unreadable: usize,
    pub levels: Vec<LevelReport>,
    /// against `--against` (every definition in its .c/.i/.go files)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub against: Vec<Overlap>,
}

impl Report {
    /// True when the unreadable fraction strictly exceeds
    /// [`MAX_DEDUP_UNREADABLE_PCT`] (exact integer arithmetic).
    pub fn unreadable_exceeds_limit(&self) -> bool {
        self.functions > 0
            && self.unreadable.saturating_mul(100)
                > self.functions.saturating_mul(MAX_DEDUP_UNREADABLE_PCT)
    }
}

/// Fingerprints at every level of every function defined in the .c/.i/.go files
/// under `dir`.
pub fn corpus_fingerprints(dir: &Path) -> Result<[std::collections::HashSet<String>; 3]> {
    use rayon::prelude::*;
    let mut files = Vec::new();
    crate::rows::walk_sorted(dir, &mut |p| {
        if p.extension()
            .is_some_and(|e| e == "c" || e == "i" || e == "go")
        {
            files.push(p.to_path_buf());
        }
    })?;
    let per: Vec<Vec<[String; 3]>> = files
        .par_iter()
        .map(|p| {
            let t = std::fs::read(p)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            if p.extension().is_some_and(|e| e == "go") {
                let Some(tree) = go_parse(&t) else {
                    return vec![];
                };
                return go_top_defs(&tree)
                    .into_iter()
                    .filter_map(|def| {
                        if def.child_by_field_name("type_parameters").is_some() {
                            return None;
                        }
                        let own = def
                            .child_by_field_name("name")
                            .and_then(|n| t.get(n.byte_range()))?;
                        if own == "init" {
                            return None;
                        }
                        Some(LEVELS.map(|l| go_fingerprint(def, &t, own, l)))
                    })
                    .collect();
            }
            let Ok(tree) = csyntax::parse(&t) else {
                return vec![];
            };
            csyntax::definitions(&tree, &t)
                .into_values()
                .flatten()
                .map(|n| LEVELS.map(|l| fingerprint(n, &t, l)))
                .collect()
        })
        .collect();
    let mut out: [std::collections::HashSet<String>; 3] = Default::default();
    for fps in per.into_iter().flatten() {
        for (i, f) in fps.into_iter().enumerate() {
            out[i].insert(f);
        }
    }
    Ok(out)
}

/// Audit the corpus at `root` (assembled or prepared), optionally one arch,
/// optionally against another corpus's sources.
pub fn audit(
    root: &Path,
    arch: Option<&str>,
    top: usize,
    against: Option<&Path>,
) -> Result<Report> {
    use rayon::prelude::*;
    // (project, source, name) -> (first TU text path in sorted order, language, line, rows)
    type Key = (String, String, String);
    struct Entry {
        source_path: String,
        language: Language,
        line: Option<u32>,
        rows: usize,
    }
    let mut fns: BTreeMap<Key, Entry> = BTreeMap::new();
    let mut rows = 0;
    for u in crate::corpus::units(root)? {
        let t = &u.targets;
        if arch.is_some_and(|a| a != t.arch) {
            continue;
        }
        for b in t.binaries.values() {
            for f in &b.functions {
                rows += 1;
                let e = fns
                    .entry((t.project.clone(), f.source.clone(), f.name.clone()))
                    .or_insert_with(|| Entry {
                        source_path: f.source_path.clone(),
                        language: t.language,
                        line: f.line,
                        rows: 0,
                    });
                if f.source_path < e.source_path {
                    e.source_path = f.source_path.clone();
                    e.line = f.line;
                }
                e.rows += 1;
            }
        }
    }
    let mut by_tu: BTreeMap<&str, Vec<(&Key, &Entry)>> = BTreeMap::new();
    for (k, e) in &fns {
        by_tu
            .entry(e.source_path.as_str())
            .or_default()
            .push((k, e));
    }
    type Fp = (Function, [String; 3]);
    let read: Vec<Option<Fp>> = by_tu
        .par_iter()
        .flat_map_iter(|(sp, members)| {
            let text = std::fs::read(root.join(sp))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            let lang = members[0].1.language;
            match lang {
                Language::C => {
                    let tree = csyntax::parse(&text).ok();
                    let defs = tree
                        .as_ref()
                        .map(|t| csyntax::definitions(t, &text))
                        .unwrap_or_default();
                    members
                        .iter()
                        .map(|((project, source, name), e)| {
                            let def = (*defs.get(name.as_str())?)?;
                            let f = Function {
                                project: project.clone(),
                                source: source.clone(),
                                name: name.clone(),
                                rows: e.rows,
                                tokens: tokens(def, &text, Level::Exact).len(),
                            };
                            Some((f, LEVELS.map(|l| fingerprint(def, &text, l))))
                        })
                        .collect::<Vec<_>>()
                }
                Language::Go => {
                    let tree = go_parse(&text);
                    members
                        .iter()
                        .map(|((project, source, name), e)| {
                            let tree = tree.as_ref()?;
                            let (def, own) = go_match_def(tree, &text, source, e.line, name)?;
                            let f = Function {
                                project: project.clone(),
                                source: source.clone(),
                                name: name.clone(),
                                rows: e.rows,
                                tokens: go_tokens(def, &text, own, Level::Exact).len(),
                            };
                            Some((f, LEVELS.map(|l| go_fingerprint(def, &text, own, l))))
                        })
                        .collect::<Vec<_>>()
                }
                Language::Cpp | Language::Rust => vec![None; members.len()],
            }
        })
        .collect();
    let unreadable = read.iter().filter(|r| r.is_none()).count();
    let read: Vec<Fp> = read.into_iter().flatten().collect();
    let mut levels = Vec::new();
    for (i, level) in LEVELS.into_iter().enumerate() {
        let mut groups: BTreeMap<&str, Vec<&Function>> = BTreeMap::new();
        for (f, fps) in &read {
            groups.entry(fps[i].as_str()).or_default().push(f);
        }
        let mut multi: Vec<Group> = groups
            .into_values()
            .filter(|g| g.len() > 1)
            .map(|g| {
                let mut projects: Vec<&str> = g.iter().map(|f| f.project.as_str()).collect();
                projects.sort();
                projects.dedup();
                Group {
                    tokens: g[0].tokens,
                    projects: projects.len(),
                    members: g.into_iter().cloned().collect(),
                }
            })
            .collect();
        // the first member (sorted by project, source, name) is kept, the rest are redundant
        let redundant = |g: &Group| g.members.iter().skip(1).cloned().collect::<Vec<_>>();
        let red: Vec<Function> = multi.iter().flat_map(redundant).collect();
        multi.sort_by(|a, b| {
            (b.members.len(), b.tokens, &a.members[0].name).cmp(&(
                a.members.len(),
                a.tokens,
                &b.members[0].name,
            ))
        });
        levels.push(LevelReport {
            level,
            groups: multi.len(),
            cross_project_groups: multi.iter().filter(|g| g.projects > 1).count(),
            redundant_functions: red.len(),
            redundant_rows: red.iter().map(|f| f.rows).sum(),
            redundant_functions_50_tokens: red.iter().filter(|f| f.tokens >= 50).count(),
            top: multi.into_iter().take(top).collect(),
        });
    }
    let mut overlap = Vec::new();
    if let Some(dir) = against {
        let other = corpus_fingerprints(dir)?;
        for (i, level) in LEVELS.into_iter().enumerate() {
            let hit: Vec<&Function> = read
                .iter()
                .filter(|(_, fps)| other[i].contains(&fps[i]))
                .map(|(f, _)| f)
                .collect();
            let mut examples: Vec<Function> = hit.iter().map(|f| (*f).clone()).collect();
            examples.sort_by_key(|f| std::cmp::Reverse(f.tokens));
            examples.truncate(top);
            overlap.push(Overlap {
                level,
                functions: hit.len(),
                rows: hit.iter().map(|f| f.rows).sum(),
                functions_50_tokens: hit.iter().filter(|f| f.tokens >= 50).count(),
                examples,
            });
        }
    }
    Ok(Report {
        arch: arch.map(str::to_string),
        rows,
        functions: fns.len(),
        unreadable,
        levels,
        against: overlap,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(src: &str, name: &str, level: Level) -> String {
        let tree = csyntax::parse(src).unwrap();
        let defs = csyntax::definitions(&tree, src);
        fingerprint(defs[name].unwrap(), src, level)
    }

    #[test]
    fn levels_separate_copies_renamings_and_literals() {
        let src = "int a(int x) { /* c */ return x + 1; }\n\
                   int b(int x)\n{\n  return x + 1;\n}\n\
                   int c(int y) { return y + 1; }\n\
                   int d(int y) { return y + 2; }\n\
                   int e(int y) { return y * 2; }\n\
                   int f(int n) { return n ? f(n - 1) : 0; }\n\
                   int g(int n) { return n ? g(n - 1) : 0; }\n";
        // a copy under another name, layout and comments aside
        assert_eq!(fp(src, "a", Level::Exact), fp(src, "b", Level::Exact));
        // a renamed variable is a different text, the same renamed clone
        assert_ne!(fp(src, "a", Level::Exact), fp(src, "c", Level::Exact));
        assert_eq!(fp(src, "a", Level::Renamed), fp(src, "c", Level::Renamed));
        // another constant: blind only
        assert_ne!(fp(src, "c", Level::Renamed), fp(src, "d", Level::Renamed));
        assert_eq!(fp(src, "c", Level::Shape), fp(src, "d", Level::Shape));
        // another operator is never a clone
        assert_ne!(fp(src, "d", Level::Shape), fp(src, "e", Level::Shape));
        // recursion through its own name is the same function under another name
        assert_eq!(fp(src, "f", Level::Exact), fp(src, "g", Level::Exact));
        // consistent renaming only: `x + x` is not `x + y`
        let s2 = "int p(int x, int y) { return x + x; }\nint q(int x, int y) { return x + y; }\n";
        assert_ne!(fp(s2, "p", Level::Shape), fp(s2, "q", Level::Shape));
    }

    fn go_fp(src: &str, rel: &str, sym: &str, level: Level) -> String {
        let tree = go_parse(src).unwrap();
        let (def, own) = go_match_def(&tree, src, rel, None, sym).unwrap();
        go_fingerprint(def, src, own, level)
    }

    #[test]
    fn go_levels_separate_copies_renamings_literals_and_methods() {
        let src = "package p\n\
func a(x int) int { /* c */ return x + 1 }\n\
func b(x int) int {\n\treturn x + 1\n}\n\
func c(y int) int { return y + 1 }\n\
func d(y int) int { return y + 2 }\n\
func e(y int) int { return y * 2 }\n\
func f(n int) int { if n == 0 { return 0 }; return f(n - 1) }\n\
func g(n int) int { if n == 0 { return 0 }; return g(n - 1) }\n\
type S struct{}\n\
type T struct{}\n\
func (s *S) m(x int) int { return x + 1 }\n\
func (t *T) n(x int) int { return x + 1 }\n\
func s1() string { return `hello` }\n\
func s2() string { return `world` }\n";
        let rel = "example.com/p/f.go";
        assert_eq!(
            go_fp(src, rel, "example.com/p.a", Level::Exact),
            go_fp(src, rel, "example.com/p.b", Level::Exact)
        );
        assert_ne!(
            go_fp(src, rel, "example.com/p.a", Level::Exact),
            go_fp(src, rel, "example.com/p.c", Level::Exact)
        );
        assert_eq!(
            go_fp(src, rel, "example.com/p.a", Level::Renamed),
            go_fp(src, rel, "example.com/p.c", Level::Renamed)
        );
        assert_ne!(
            go_fp(src, rel, "example.com/p.c", Level::Renamed),
            go_fp(src, rel, "example.com/p.d", Level::Renamed)
        );
        assert_eq!(
            go_fp(src, rel, "example.com/p.c", Level::Shape),
            go_fp(src, rel, "example.com/p.d", Level::Shape)
        );
        assert_ne!(
            go_fp(src, rel, "example.com/p.d", Level::Shape),
            go_fp(src, rel, "example.com/p.e", Level::Shape)
        );
        // recursion through own name matches under Exact
        assert_eq!(
            go_fp(src, rel, "example.com/p.f", Level::Exact),
            go_fp(src, rel, "example.com/p.g", Level::Exact)
        );
        // methods with distinct receiver types differ at Exact, match at Renamed
        assert_ne!(
            go_fp(src, rel, "example.com/p.(*S).m", Level::Exact),
            go_fp(src, rel, "example.com/p.(*T).n", Level::Exact)
        );
        assert_eq!(
            go_fp(src, rel, "example.com/p.(*S).m", Level::Renamed),
            go_fp(src, rel, "example.com/p.(*T).n", Level::Renamed)
        );
        // raw string literals masked at Shape only
        assert_ne!(
            go_fp(src, rel, "example.com/p.s1", Level::Renamed),
            go_fp(src, rel, "example.com/p.s2", Level::Renamed)
        );
        assert_eq!(
            go_fp(src, rel, "example.com/p.s1", Level::Shape),
            go_fp(src, rel, "example.com/p.s2", Level::Shape)
        );
        // unreadable limit uses exact integer arithmetic at MAX_DEDUP_UNREADABLE_PCT (5%)
        let r = |functions, unreadable| Report {
            arch: None,
            rows: functions,
            functions,
            unreadable,
            levels: vec![],
            against: vec![],
        };
        assert!(!r(0, 0).unreadable_exceeds_limit());
        assert!(!r(20, 1).unreadable_exceeds_limit());
        assert!(r(19, 1).unreadable_exceeds_limit());
        assert!(r(4440, 4440).unreadable_exceeds_limit());
    }

    #[test]
    fn audit_reads_go_corpus_and_groups_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("sources/x86_64/p");
        std::fs::create_dir_all(&src_dir).unwrap();
        let go_src = "package main\n\
func alpha(x int) int { return x + 1 }\n\
func beta(x int) int { return x + 1 }\n\
func gamma(y int) int { return y + 1 }\n";
        std::fs::write(src_dir.join("main.go"), go_src).unwrap();
        let tdir = dir.path().join("truth/gc-Nl/p");
        std::fs::create_dir_all(&tdir).unwrap();
        let targets = serde_json::json!({
            "project": "p",
            "arch": "x86_64",
            "compiler": "gc",
            "config": "Nl",
            "flags": "",
            "compiler_version": "go1.27",
            "language": "go",
            "binaries": {
                "bin": {
                    "sha256": "00",
                    "stripped_sha256": "11",
                    "strip_tool": "llvm-strip",
                    "functions": [
                        {"name": "main.alpha", "source": "main.go", "source_path": "sources/x86_64/p/main.go", "line": 2, "address": 1, "high_pc": null, "selection_key": "k1", "tu_sha256": "aa"},
                        {"name": "main.beta", "source": "main.go", "source_path": "sources/x86_64/p/main.go", "line": 3, "address": 2, "high_pc": null, "selection_key": "k2", "tu_sha256": "aa"},
                        {"name": "main.gamma", "source": "main.go", "source_path": "sources/x86_64/p/main.go", "line": 4, "address": 3, "high_pc": null, "selection_key": "k3", "tu_sha256": "aa"}
                    ]
                }
            }
        });
        std::fs::write(tdir.join("targets.json"), targets.to_string()).unwrap();
        let rep = audit(dir.path(), Some("x86_64"), 10, None).unwrap();
        assert_eq!(rep.functions, 3);
        assert_eq!(rep.unreadable, 0);
        let exact = rep.levels.iter().find(|l| l.level == Level::Exact).unwrap();
        assert_eq!(exact.groups, 1);
        assert_eq!(exact.redundant_functions, 1);
        let renamed = rep
            .levels
            .iter()
            .find(|l| l.level == Level::Renamed)
            .unwrap();
        assert_eq!(renamed.groups, 1);
        assert_eq!(renamed.redundant_functions, 2);
    }
}
