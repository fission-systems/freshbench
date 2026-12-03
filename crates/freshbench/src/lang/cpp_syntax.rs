//! C++ syntax with tree-sitter-cpp: a preprocessed translation unit (`.ii`), the
//! function definitions in it, and where each of them was written.
//!
//! The source side of a C++ row is the preprocessed TU the compiler read, as
//! for C: what the compiler saw, one arm of every `#if`, every macro expanded
//! (an `assert` is a branch to `__assert_fail`, as in the binary). The text
//! keeps the preprocessor's line markers (`# 57 "file.h" 2`), and those are
//! what ties a function in the text to a DWARF declaration: DWARF says "file,
//! line", and [`LineMap`] says which (file, line) each line of the text is.
//!
//! Unlike C, a C++ name does not name a function in a file (overloads,
//! methods of different classes, templates), so nothing here looks a function
//! up by name: [`locate`] joins by (file, line), and the name is only checked
//! afterwards.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use tree_sitter::{Node, Parser, Tree};

/// Parse a preprocessed C++ translation unit. Line markers are blanked in
/// place first (they are not C++, and GCC's `-E` puts them inside
/// expressions wherever a system-header macro expands); byte offsets and
/// lines are unchanged.
pub fn parse(text: &str) -> Result<Tree> {
    let mut p = Parser::new();
    p.set_language(&tree_sitter_cpp::LANGUAGE.into())
        .map_err(|e| anyhow!("tree-sitter-cpp: {e}"))?;
    let blanked = blank_markers(text);
    p.parse(blanked.as_deref().unwrap_or(text), None)
        .ok_or_else(|| anyhow!("tree-sitter returned no tree"))
}

/// A preprocessor line marker: `# 51 "file.cpp" 3` or `#line 51 "file.cpp"`.
/// Returns (line, file, flags).
fn marker(line: &str) -> Option<(u32, &str, &str)> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let rest = rest.strip_prefix("line").map_or(rest, str::trim_start);
    let (num, rest) = rest.split_once(|c: char| c.is_ascii_whitespace())?;
    let n: u32 = num.parse().ok()?;
    let rest = rest.trim_start().strip_prefix('"')?;
    let (file, flags) = rest.split_once('"')?;
    Some((n, file, flags.trim()))
}

fn blank_markers(text: &str) -> Option<String> {
    let is_marker = |l: &str| marker(l).is_some();
    if !text.lines().any(is_marker) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if is_marker(body) {
            out.extend(std::iter::repeat_n(' ', body.len()));
            out.push_str(&line[body.len()..]);
        } else {
            out.push_str(line);
        }
    }
    Some(out)
}

/// Which (file, line) of the source each line of a preprocessed text is.
///
/// The preprocessor writes `# N "file" flags` and the next text line is line
/// N of that file; each line after it is one more. A line the markers do not
/// cover (before the first marker) has no origin.
pub struct LineMap {
    /// the file of each text line, as an index into `files` (u32::MAX: none)
    file_of: Vec<u32>,
    /// the source line of each text line
    line_of: Vec<u32>,
    /// every distinct file named, normalized
    pub files: Vec<PathBuf>,
}

impl LineMap {
    pub fn new(text: &str) -> LineMap {
        let mut files: Vec<PathBuf> = Vec::new();
        let mut index: BTreeMap<PathBuf, u32> = BTreeMap::new();
        let mut file_of = Vec::new();
        let mut line_of = Vec::new();
        let (mut cur, mut line) = (u32::MAX, 0u32);
        for l in text.lines() {
            if let Some((n, file, _)) = marker(l) {
                // `<built-in>` and `<command-line>` are not files
                cur = if file.starts_with('<') {
                    u32::MAX
                } else {
                    let p = crate::prepare::normalize(Path::new(file));
                    *index.entry(p.clone()).or_insert_with(|| {
                        files.push(p);
                        (files.len() - 1) as u32
                    })
                };
                line = n;
                // the marker line itself is no source line
                file_of.push(u32::MAX);
                line_of.push(0);
                continue;
            }
            file_of.push(cur);
            line_of.push(line);
            line += 1;
        }
        LineMap {
            file_of,
            line_of,
            files,
        }
    }

    /// (file, line) of the 0-based text row `row`.
    pub fn origin(&self, row: usize) -> Option<(&Path, u32)> {
        let f = *self.file_of.get(row)?;
        (f != u32::MAX).then(|| (self.files[f as usize].as_path(), self.line_of[row]))
    }

    /// The primary source file: the first real file the markers name (the
    /// translation unit's own `.cpp`, which `-E` names before any include).
    pub fn primary(&self) -> Option<&Path> {
        self.files.first().map(|p| p.as_path())
    }

    /// The file of the TU that the project-relative `source` is, whatever
    /// directory the build ran in: a marker file `P/<source>` where `P` is a
    /// parent directory of the primary file (the build's work directory, as
    /// the build's own sources are under it). A system header with a
    /// similar tail is not under the primary's directories.
    pub fn file_of_source(&self, source: &str) -> Option<&Path> {
        let primary = self.primary()?;
        let mut found: Vec<&Path> = Vec::new();
        for f in &self.files {
            let Some(prefix) = f
                .to_str()
                .and_then(|s| s.strip_suffix(source))
                .and_then(|s| s.strip_suffix('/'))
            else {
                continue;
            };
            if primary.starts_with(prefix) {
                found.push(f);
            }
        }
        found.sort();
        found.dedup();
        match found.as_slice() {
            [one] => Some(one),
            _ => None,
        }
    }
}

/// A function definition of the text: where it is, owned (the tree is not
/// borrowed), so a TU's definitions are listed once and looked up many times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Def {
    /// the whole `function_definition`
    pub range: std::ops::Range<usize>,
    /// the declarator's name (`ns::C::m`, `~C`, `operator==`)
    pub name: std::ops::Range<usize>,
    /// text rows (0-based) of the definition's start, of its name, and of the
    /// start of its body
    pub start_row: usize,
    pub name_row: usize,
    pub body_row: usize,
}

impl Def {
    /// The `function_definition` node of this definition in `tree`.
    pub fn node<'t>(&self, tree: &'t Tree) -> Option<Node<'t>> {
        let mut n = tree
            .root_node()
            .descendant_for_byte_range(self.range.start, self.range.end)?;
        loop {
            if n.kind() == "function_definition" && n.byte_range() == self.range {
                return Some(n);
            }
            n = n.parent()?;
        }
    }

    pub fn name_text<'a>(&self, text: &'a str) -> &'a str {
        &text[self.name.clone()]
    }
}

/// The function definitions of a tree, outside any function body but inside
/// everything else (namespaces, classes, templates, linkage blocks and the
/// ERROR nodes tree-sitter wraps a stretch of a system header in), in text
/// order. A function nested in a body (a local class's member) is its own
/// definition and is listed too.
pub fn definitions(tree: &Tree) -> Vec<Def> {
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if n.kind() == "function_definition" {
            if let Some(name) = declarator_name(n) {
                out.push(Def {
                    range: n.byte_range(),
                    name: name.byte_range(),
                    start_row: n.start_position().row,
                    name_row: name.start_position().row,
                    body_row: body_row(n),
                });
            }
        }
        let mut c = n.walk();
        let kids: Vec<_> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    out.sort_by_key(|d| d.range.start);
    out
}

/// The name node of a function definition's declarator.
pub fn declarator_name(def: Node<'_>) -> Option<Node<'_>> {
    let mut d = def.child_by_field_name("declarator")?;
    loop {
        match d.kind() {
            "function_declarator" => {
                let inner = d.child_by_field_name("declarator")?;
                if inner.kind() == "parenthesized_declarator" || is_declarator_wrapper(inner.kind())
                {
                    d = inner;
                    continue;
                }
                return Some(inner);
            }
            k if is_declarator_wrapper(k) => {
                d = d
                    .child_by_field_name("declarator")
                    .or_else(|| d.named_child(0))?;
            }
            _ => return None,
        }
    }
}

fn is_declarator_wrapper(k: &str) -> bool {
    matches!(
        k,
        "pointer_declarator"
            | "reference_declarator"
            | "parenthesized_declarator"
            | "attributed_declarator"
    )
}

/// The last segment of a (qualified) function name without template
/// arguments: `ns::C<T>::m<int>` -> `m`, `C::~C` -> `~C`,
/// `A::operator==` -> `operator==`, `operator ()` -> `operator()`.
pub fn last_segment(name: &str) -> String {
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut segments: Vec<String> = Vec::new();
    let chars: Vec<char> = name.chars().collect();
    let mut i = 0;
    // `operator<`, `operator<<`, `operator()` and `operator->` carry their
    // own brackets: from the keyword on, the rest is the segment
    while i < chars.len() {
        let rest: String = chars[i..].iter().collect();
        if depth == 0 && rest.starts_with("operator") && !cur.chars().any(|c| c.is_alphanumeric()) {
            segments.push(rest.chars().filter(|c| !c.is_whitespace()).collect());
            cur.clear();
            break;
        }
        let c = chars[i];
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            ':' if depth == 0 && chars.get(i + 1) == Some(&':') => {
                segments.push(std::mem::take(&mut cur));
                i += 2;
                continue;
            }
            _ if depth == 0 && !c.is_whitespace() => cur.push(c),
            _ => {}
        }
        i += 1;
    }
    if !cur.is_empty() {
        segments.push(cur);
    }
    segments.pop().unwrap_or_default()
}

/// How a DWARF declaration `(file, line)` found its definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Joined {
    /// the one definition whose name is on `line`
    NameLine,
    /// no name on `line`, but exactly one definition spans it (a name that
    /// the declaration places on another line of a multi-line head)
    Span,
}

/// Why a declaration found no definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoJoin {
    /// no definition of the file spans or names the line (a macro wrote the
    /// function, or it is not in this text)
    NotInText,
    /// two definitions name (or, failing that, span) the line
    Ambiguous,
    /// the definition's name is not the DWARF name's last segment
    NameMismatch,
}

/// The definition at (`file`, `line`) in a text whose line map is `map`, if
/// exactly one is, and its last name segment is `dwarf_name`'s. Returns its
/// index in `defs`.
///
/// `line` is `DW_AT_decl_line`: the line of the function's name. The first
/// join is by the name's line; when no name is on it, by a definition whose
/// head spans it.
pub fn locate(
    defs: &[Def],
    map: &LineMap,
    text: &str,
    file: &Path,
    line: u32,
    dwarf_name: &str,
) -> std::result::Result<(usize, Joined), NoJoin> {
    let in_file = |row: usize| matches!(map.origin(row), Some((f, _)) if f == file);
    let src_line = |row: usize| map.origin(row).map(|(_, l)| l);
    let by_name: Vec<usize> = (0..defs.len())
        .filter(|&i| in_file(defs[i].name_row) && src_line(defs[i].name_row) == Some(line))
        .collect();
    let (hit, how) = match by_name.as_slice() {
        [one] => (*one, Joined::NameLine),
        [] => {
            let spanning: Vec<usize> = (0..defs.len())
                .filter(|&i| {
                    let d = &defs[i];
                    in_file(d.name_row)
                        && matches!(
                            (src_line(d.start_row), src_line(d.body_row)),
                            (Some(x), Some(y)) if x <= line && line <= y
                        )
                })
                .collect();
            match spanning.as_slice() {
                [one] => (*one, Joined::Span),
                [] => return Err(NoJoin::NotInText),
                _ => return Err(NoJoin::Ambiguous),
            }
        }
        _ => return Err(NoJoin::Ambiguous),
    };
    let written = last_segment(defs[hit].name_text(text));
    if written != last_segment(dwarf_name) {
        return Err(NoJoin::NameMismatch);
    }
    Ok((hit, how))
}

/// The row where a definition's body begins (its head ends).
fn body_row(def: Node<'_>) -> usize {
    def.child_by_field_name("body")
        .map_or(def.end_position().row, |b| b.start_position().row)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TU: &str = "# 0 \"/w/src/a.cpp\"\n# 1 \"<built-in>\"\n# 1 \"/w/src/a.cpp\"\n# 1 \"/usr/include/c++/v.h\" 1 3\nnamespace std { int abs(int x) { return x < 0 ? -x : x; } }\n# 3 \"/w/src/a.cpp\" 2\n# 1 \"/w/include/lib/b.h\" 1\nstruct B {\n  int get() const { return v; }\n  int v;\n};\n# 4 \"/w/src/a.cpp\" 2\nint B_get(const B& b)\n{\n  return b.get();\n}\nint over(int a) { return a; }\nint over(double a) { return 1; }\n";

    fn defs_of(text: &str) -> (Tree, LineMap) {
        (parse(text).unwrap(), LineMap::new(text))
    }

    #[test]
    fn markers_tie_text_lines_to_source_lines() {
        let m = LineMap::new(TU);
        // the `get` line of b.h is line 2 there
        let row = TU.lines().position(|l| l.contains("int get()")).unwrap();
        assert_eq!(m.origin(row), Some((Path::new("/w/include/lib/b.h"), 2)));
        // after `# 4 "a.cpp" 2` the next line is line 4 of a.cpp
        let row = TU.lines().position(|l| l.starts_with("int B_get")).unwrap();
        assert_eq!(m.origin(row), Some((Path::new("/w/src/a.cpp"), 4)));
        assert_eq!(m.origin(row + 3), Some((Path::new("/w/src/a.cpp"), 7)));
        assert_eq!(m.primary(), Some(Path::new("/w/src/a.cpp")));
        // `<built-in>` is not a file
        assert!(!m.files.iter().any(|f| f.to_string_lossy().starts_with('<')));
    }

    #[test]
    fn a_function_is_joined_by_file_and_line_not_by_name() {
        let (t, m) = defs_of(TU);
        let defs = definitions(&t);
        let name = |i: usize| defs[i].name_text(TU).to_string();
        assert!((0..defs.len()).any(|i| name(i) == "abs"));
        // the in-class method of a header: file and line
        let (d, how) = locate(&defs, &m, TU, Path::new("/w/include/lib/b.h"), 2, "get").unwrap();
        assert_eq!((name(d), how), ("get".to_string(), Joined::NameLine));
        // two overloads of one name are told apart by their line
        let a = locate(&defs, &m, TU, Path::new("/w/src/a.cpp"), 8, "over").unwrap();
        let b = locate(&defs, &m, TU, Path::new("/w/src/a.cpp"), 9, "over").unwrap();
        assert_ne!(a.0, b.0);
        // a line no definition names or spans
        assert_eq!(
            locate(&defs, &m, TU, Path::new("/w/src/a.cpp"), 1, "x").err(),
            Some(NoJoin::NotInText)
        );
        // a definition at the line whose name is not the DWARF name's
        assert_eq!(
            locate(&defs, &m, TU, Path::new("/w/src/a.cpp"), 8, "other").err(),
            Some(NoJoin::NameMismatch)
        );
        // the same line of another file is another function
        assert_eq!(
            locate(&defs, &m, TU, Path::new("/usr/include/c++/v.h"), 2, "get").err(),
            Some(NoJoin::NotInText)
        );
    }

    #[test]
    fn a_head_that_spans_lines_joins_by_span_when_no_name_is_on_the_line() {
        let text = "# 1 \"/w/a.cpp\"\nstatic inline\nint\nlong_name(int a,\n          int b)\n{\n  return a + b;\n}\n";
        let (t, m) = defs_of(text);
        let defs = definitions(&t);
        // `static inline` is line 1, `int` line 2, the name line 3: a DWARF line
        // with no name on it is joined by the head that spans it
        for line in [1, 2, 4] {
            let (_, how) =
                locate(&defs, &m, text, Path::new("/w/a.cpp"), line, "long_name").unwrap();
            assert_eq!(how, Joined::Span, "line {line}");
        }
        // on the name's own line: by name
        let (_, how) = locate(&defs, &m, text, Path::new("/w/a.cpp"), 3, "long_name").unwrap();
        assert_eq!(how, Joined::NameLine);
        // past the head: nothing
        assert_eq!(
            locate(&defs, &m, text, Path::new("/w/a.cpp"), 7, "long_name").err(),
            Some(NoJoin::NotInText)
        );
    }

    #[test]
    fn the_last_segment_is_the_function_name_without_scope_or_template_arguments() {
        for (full, last) in [
            ("tinyxml2::XMLNode::ParseDeep", "ParseDeep"),
            ("ns::C<int>::m<double>", "m"),
            ("C::~C", "~C"),
            ("A::operator==", "operator=="),
            ("A::operator ()", "operator()"),
            ("A::operator<", "operator<"),
            ("operator<<", "operator<<"),
            ("A::operator->", "operator->"),
            ("main", "main"),
            ("tmax<int>", "tmax"),
        ] {
            assert_eq!(last_segment(full), last, "{full}");
        }
    }

    #[test]
    fn a_source_is_found_by_its_project_path_under_the_primary_directory() {
        let m = LineMap::new(TU);
        assert_eq!(
            m.file_of_source("include/lib/b.h"),
            Some(Path::new("/w/include/lib/b.h"))
        );
        // a system header with a tail that matches is not under /w
        let m2 = LineMap::new(
            "# 1 \"/w/a.cpp\"\n# 1 \"/usr/include/lib/b.h\" 1 3\nint x;\n# 2 \"/w/a.cpp\" 2\n",
        );
        assert_eq!(m2.file_of_source("include/lib/b.h"), None);
        assert_eq!(m.file_of_source("nope.h"), None);
    }

    #[test]
    fn markers_inside_an_expression_do_not_break_the_parse() {
        let text = "# 1 \"/w/a.cpp\"\nint f(int a)\n{\n  int k[\n# 3 \"/w/a.cpp\" 3\n 4\n# 3 \"/w/a.cpp\"\n  ];\n  return a;\n}\n";
        let (t, _) = defs_of(text);
        assert!(!t.root_node().has_error());
        assert_eq!(definitions(&t).len(), 1);
    }
}
