//! The C++ source reference (RFC `docs/rfc-multilang-corpus.md`, decision D1a).
//!
//! A C++ row's source function is read from the preprocessed translation unit
//! the compiler read (`.ii`, stored in the corpus as `source_path`), found by
//! (file, declaration line) and never by name (`cpp_syntax`), and turned into
//! the shared [`crate::cfg::Graph`] by `cpp_cfg`. The output side is C, as for
//! every language: a decompiler's text goes through `csyntax` and `cfg`
//! unchanged, so `ged.rs` compares like with like.
//!
//! Which functions are rows is `cpp_select`. This module is what scoring and
//! the truth artifact call: [`tu_truth`] is `dataset::tu_truth_of` for a C++
//! corpus, and [`function`] is the one place a (TU, file, line) becomes a
//! function's graph, features and fingerprint, so selection (which refuses
//! what cannot be built) and scoring (which rebuilds it) cannot disagree.
//!
//! Not defined for C++ yet, and therefore absent from its rows rather than
//! computed from C's rules: the recovery metric (`Language::has_text_truth`),
//! recompilation (it compiles C), and the Joern column when no Joern function
//! joins by (file, line).

use std::collections::BTreeMap;
use std::path::Path;

use crate::cfg::Graph;
use crate::csyntax::Features;
use crate::dataset::{SourceFn, Target, TuTruth};
use crate::lang::{cpp_cfg, cpp_syntax};

/// This build can score rows of this language.
pub const SUPPORTED: bool = true;

/// A preprocessed translation unit, parsed once.
pub struct Tu {
    pub text: String,
    pub tree: tree_sitter::Tree,
    pub map: cpp_syntax::LineMap,
    pub defs: Vec<cpp_syntax::Def>,
}

impl Tu {
    pub fn from_text(text: String) -> Option<Tu> {
        let tree = cpp_syntax::parse(&text).ok()?;
        let map = cpp_syntax::LineMap::new(&text);
        let defs = cpp_syntax::definitions(&tree);
        Some(Tu {
            text,
            tree,
            map,
            defs,
        })
    }

    pub fn read(path: &Path) -> Option<Tu> {
        Tu::from_text(String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned())
    }
}

/// Why a declaration has no source function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fail {
    /// the TU names no such file, or no definition is at the line (a macro
    /// wrote the function, or it is not in this text)
    NotInText,
    /// two definitions share the line
    AmbiguousLine,
    /// the definition at the line is called something else
    NameMismatch,
    /// tree-sitter recovered from a syntax error inside the function
    ParseError,
    /// a construct `cpp_cfg` has no rule for
    Unsupported(String),
}

impl Fail {
    /// The counter name (`cpp_select`).
    pub fn reason(&self) -> &'static str {
        match self {
            Fail::NotInText => "x_not_in_text",
            Fail::AmbiguousLine => "x_ambiguous_line",
            Fail::NameMismatch => "x_name_mismatch",
            Fail::ParseError => "x_parse_error",
            Fail::Unsupported(_) => "x_unsupported_construct",
        }
    }
}

/// A source function.
pub struct Found {
    pub graph: Graph,
    pub features: Features,
    pub fingerprint: String,
    pub how: cpp_syntax::Joined,
    /// the 1-based text line the definition starts on and its name's last
    /// segment: what a Joern function is joined by
    pub start_line: usize,
    pub name: String,
}

/// The function declared at `line` of the project file `source` (relative to
/// the build's work directory) with the DWARF name `name`, read in `tu`.
pub fn function(tu: &Tu, source: &str, line: u32, name: &str) -> Result<Found, Fail> {
    let file = tu.map.file_of_source(source).ok_or(Fail::NotInText)?;
    let (i, how) =
        cpp_syntax::locate(&tu.defs, &tu.map, &tu.text, file, line, name).map_err(|e| match e {
            cpp_syntax::NoJoin::NotInText => Fail::NotInText,
            cpp_syntax::NoJoin::Ambiguous => Fail::AmbiguousLine,
            cpp_syntax::NoJoin::NameMismatch => Fail::NameMismatch,
        })?;
    let node = tu.defs[i].node(&tu.tree).ok_or(Fail::NotInText)?;
    if node.has_error() {
        return Err(Fail::ParseError);
    }
    let graph = cpp_cfg::build(node, &tu.text).map_err(|e| Fail::Unsupported(e.0))?;
    Ok(Found {
        graph,
        features: crate::csyntax::features(node, &tu.text),
        fingerprint: crate::prepare::fingerprint(node, &tu.text),
        how,
        start_line: tu.defs[i].start_row + 1,
        name: cpp_syntax::last_segment(tu.defs[i].name_text(&tu.text)),
    })
}

/// The functions of a TU in Joern's C++ CFG (the vendored rust-joern in `cpp`
/// mode): (name, 1-based text line it starts on, graph), or rust-joern's own
/// error text when it could not read the TU (a diagnostic of the run, never
/// part of a row). It is the second graph family, Joern's own definition; a
/// function is joined to a [`Found`] by its start line and name, never by name
/// alone ([`joern_join`]).
pub type JoernFunctions = Result<Vec<(String, usize, Graph)>, String>;

/// The options FreshBench reads a C++ TU with. rust-joern is tolerant here:
/// a TU it cannot parse well comes back as `Analysis::diagnostics`, not as an
/// error; `analyze` returns `Err` only for options it refuses (an unknown
/// language) or, with `strict`, for a TU with error diagnostics, which would
/// reject nearly every TU (the standard library's headers are in it).
pub fn joern_options() -> rust_joern::graph::Options {
    rust_joern::graph::Options {
        language: Some("cpp".into()),
        preprocessed: true,
        ..Default::default()
    }
}

pub fn joern_cfgs(text: &str) -> JoernFunctions {
    joern_cfgs_with(text, &joern_options())
}

/// [`joern_cfgs`] with other options (the tests make rust-joern fail for
/// real with options it refuses).
pub fn joern_cfgs_with(text: &str, options: &rust_joern::graph::Options) -> JoernFunctions {
    rust_joern::analyze(text, "source.ii", options).map(|a| {
        a.functions
            .iter()
            .map(|f| {
                (
                    f.name.clone(),
                    f.start_line.max(0) as usize,
                    crate::joern::to_graph(&f.cfg),
                )
            })
            .collect()
    })
}

/// Why a source function has no Joern graph. The row stays `not_measured` on
/// the Joern metric for every tool (`rows::Statuses`): a missing *source*
/// graph is ground truth FreshBench could not read, never a tool's failure.
/// The reason is kept in the run's summary, not in the row.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum JoernMiss {
    /// rust-joern could not read the TU at all (its error text is a
    /// diagnostic of the TU)
    JoernParseError,
    /// the source function could not be read again in this pass (the selection
    /// read it: FreshBench's own inconsistency, not rust-joern's, and not a
    /// tool's)
    JoernSourceNotRead,
    /// no Joern function starts on the line
    JoernNoFunctionAtSite,
    /// Joern has function(s) starting on the line, none with our name
    JoernNameMismatch { ours: String, theirs: Vec<String> },
    /// more than one Joern function of that name starts on the line
    JoernAmbiguousSite { count: usize },
}

impl JoernMiss {
    pub fn reason(&self) -> &'static str {
        match self {
            JoernMiss::JoernParseError => "joern_parse_error",
            JoernMiss::JoernSourceNotRead => "joern_source_not_read",
            JoernMiss::JoernNoFunctionAtSite => "joern_no_function_at_site",
            JoernMiss::JoernNameMismatch { .. } => "joern_name_mismatch",
            JoernMiss::JoernAmbiguousSite { .. } => "joern_ambiguous_site",
        }
    }
}

/// The name rust-joern gives a function of ours. It names an operator by its
/// symbol alone (`=`, `*`), where our name (the last segment of the
/// definition's declarator) is `operator=`, `operator*`. The two are the same
/// function exactly when the symbol is: a name that is `operator` followed by
/// nothing but symbol characters (no letter, digit or `_`) is that symbol; any
/// other name (`operator new`, `operator int`, an ordinary identifier) is its
/// own. No identifier can equal an operator's symbol, so this never makes a
/// function match another; same-line functions with one symbol (two
/// `operator=` overloads on a line) still match twice and are refused
/// (`joern_ambiguous_site`).
pub fn joern_name(ours: &str) -> &str {
    match ours.strip_prefix("operator") {
        Some(sym) if !sym.is_empty() && sym.chars().all(|c| !c.is_alphanumeric() && c != '_') => {
            sym
        }
        _ => ours,
    }
}

/// The Joern graph of `f` among `joern` (from [`joern_cfgs`]): the one
/// function that starts on the same text line and has the same name
/// ([`joern_name`]), or why there is none.
pub fn joern_join(joern: &JoernFunctions, f: &Found) -> Result<Graph, JoernMiss> {
    let Ok(all) = joern else {
        return Err(JoernMiss::JoernParseError);
    };
    let at: Vec<&(String, usize, Graph)> =
        all.iter().filter(|(_, l, _)| *l == f.start_line).collect();
    if at.is_empty() {
        return Err(JoernMiss::JoernNoFunctionAtSite);
    }
    let want = joern_name(&f.name);
    let named: Vec<&&(String, usize, Graph)> = at
        .iter()
        .filter(|(n, _, _)| *n == f.name || n == want)
        .collect();
    match named.as_slice() {
        [one] => Ok(one.2.clone()),
        [] => Err(JoernMiss::JoernNameMismatch {
            ours: f.name.clone(),
            theirs: at.iter().map(|(n, _, _)| n.clone()).collect(),
        }),
        many => Err(JoernMiss::JoernAmbiguousSite { count: many.len() }),
    }
}

/// One source function with no Joern graph, for the run's summary.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct JoernMissRow {
    pub source: String,
    pub line: u32,
    pub qualified: String,
    #[serde(flatten)]
    pub miss: JoernMiss,
}

/// `dataset::tu_truth_of` for a C++ corpus: the TU at `root/sp`, the source
/// function of each target in it (its declaration site: `source`, `line` and
/// the qualified name's last segment), keyed by the row's function key.
pub fn tu_truth(root: &Path, sp: &str, ts: &[&Target]) -> TuTruth {
    let tu = Tu::read(&root.join(sp));
    let joern_all: JoernFunctions = match &tu {
        Some(t) => joern_cfgs(&t.text),
        None => Err("the TU is unreadable".into()),
    };
    let mut joern: BTreeMap<String, Option<Graph>> = BTreeMap::new();
    let mut src: std::collections::HashMap<String, Option<SourceFn>> = Default::default();
    for t in ts {
        let key = t.key.function.as_str();
        if src.contains_key(key) {
            continue;
        }
        let built = (|| {
            let tu = tu.as_ref()?;
            let name = t.qualified_name.as_deref().unwrap_or(key);
            let f = function(tu, &t.source, t.line?, name).ok()?;
            joern.insert(key.to_string(), joern_join(&joern_all, &f).ok());
            Some((f.graph, f.features, f.fingerprint))
        })();
        joern.entry(key.to_string()).or_insert(None);
        src.insert(key.to_string(), built);
    }
    let labels = BTreeMap::new();
    TuTruth {
        labels_fp: crate::dataset::labels_fingerprint(&labels),
        labels,
        joern,
        src,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::{write_records, Record};
    use crate::dataset::{self, ScoreCache};
    use crate::evidence::{Evidence, LineMap};
    use crate::identity::fixtures::{elf, Code, Die, Unit};
    use crate::language::Language;
    use crate::rows::Outcome;

    /// Two overloads of one name in one TU, as the compiler's `-E` writes it.
    const II: &str = "# 0 \"/w/src/a.cpp\"\n# 1 \"/w/src/a.cpp\"\nint over(int a)\n{\n  if (a && a > 1) return 1;\n  return 2;\n}\nint over(double a) { return a > 0.5 ? 3 : 4; }\n";

    /// A one-build C++ corpus in the assembled layout: two functions with the
    /// same name, told apart by their line, DIE and linkage name.
    fn corpus(root: &Path) {
        let (binary, offs) = elf(
            &[Unit {
                name: "src/a.cpp",
                dies: vec![
                    Die {
                        label: "i",
                        name: Some("over"),
                        code: Code::Pc(0x1000, 0x20),
                        origin: None,
                    },
                    Die {
                        label: "d",
                        name: Some("over"),
                        code: Code::Pc(0x1100, 0x20),
                        origin: None,
                    },
                ],
            }],
            &[],
        );
        let sha = crate::manifest::sha256_bytes(&binary);
        let subs = crate::dwarf::subprograms(&binary).unwrap();
        let cu = subs[0].cu_offset;
        let dir = |p: &str| {
            let d = root.join(p);
            std::fs::create_dir_all(&d).unwrap();
            d
        };
        std::fs::write(dir("binaries/gcc-O0/p").join("bin"), &binary).unwrap();
        std::fs::write(dir("sources/x86_64/p").join("abcd.a.ii"), II).unwrap();
        let f = |key: &str, addr: u64, die: u64, line: u32| {
            serde_json::json!({
                "name": key, "source": "src/a.cpp", "address": addr, "selection_key": "",
                "tu_sha256": "abcd", "source_path": "sources/x86_64/p/abcd.a.ii",
                "die_offset": die, "cu_offset": cu, "line": line,
                "qualified_name": "over", "linkage_name": key,
            })
        };
        let pb = serde_json::json!({
            "language": "cpp", "project": "p", "arch": "x86_64", "compiler": "gcc",
            "config": "O0", "flags": "-O0", "compiler_version": "g++",
            "binaries": {"bin": {"sha256": sha, "stripped_sha256": "", "strip_tool": "",
                "functions": [f("_Z4overi", 0x1000, offs[0][0].1, 1), f("_Z4overd", 0x1100, offs[0][1].1, 6)]}},
        });
        std::fs::write(
            dir("truth/gcc-O0/p").join("targets.json"),
            serde_json::to_vec(&pb).unwrap(),
        )
        .unwrap();
        // what a tool printed for each (C text, whatever the names)
        let ev = |a: u64| Evidence {
            line_mappings: vec![
                LineMap {
                    line: 3,
                    addresses: vec![a + 1],
                },
                LineMap {
                    line: 4,
                    addresses: vec![a + 2],
                },
            ],
            ..Default::default()
        };
        let rec = |key: &str, addr: u64, code: &str| Record {
            binary: "bin".into(),
            function: key.into(),
            address: addr,
            code: Some(code.into()),
            error: None,
            evidence: Some(ev(addr)),
            name: None,
            knowledge_provenance: None,
        };
        write_records(
            &root.join("results/t/gcc-O0/p/records.jsonl.gz"),
            &[
                // over(int): the same control flow as the source
                rec("_Z4overi", 0x1000, "int FUN_1(int a)\n{\n  if (a != 0) {\n    if (a > 1) {\n      return 1;\n    }\n  }\n  return 2;\n}\n"),
                // over(double): the source's ternary
                rec("_Z4overd", 0x1100, "int FUN_2(double a)\n{\n  return (a > 0.5) ? 3 : 4;\n}\n"),
            ],
        )
        .unwrap();
    }

    #[test]
    fn a_cpp_corpus_is_scored_by_line_not_by_name_and_with_its_own_scorer() {
        assert!(Language::Cpp.supported());
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let code = dataset::records(d.path(), "t").unwrap();
        let rows = dataset::rescore_records(
            d.path(),
            &code,
            "t",
            None,
            200_000,
            &ScoreCache::default(),
            &[],
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        for r in &rows {
            assert_eq!(r.language, Language::Cpp, "{}", r.key);
            assert!(
                r.scorer
                    .starts_with(&crate::score::scorer_of(Language::Cpp)),
                "{}",
                r.scorer
            );
            assert_ne!(r.scorer, crate::score::scorer_id(Language::C, 200_000));
            assert_eq!(r.outcome, Outcome::Scored, "{} {:?}", r.key, r.tags);
            // the same name, two functions, each against its own source
            assert_eq!(r.ged.as_ref().map(|g| g.value), Some(0.0), "{}", r.key);
            assert_eq!(r.qualified_name.as_deref(), Some("over"));
            assert_eq!(r.linkage_name.as_deref(), Some(r.key.function.as_str()));
            assert!(r
                .function_id
                .as_ref()
                .is_some_and(|i| i.die_offset.is_some()));
            // the recovery metric is not defined for C++: no number from C's rules
            assert!(r.text.is_none());
            assert!(r.source_graph.is_some());
        }
        let by = |f: &str| rows.iter().find(|r| r.key.function == f).unwrap();
        assert_ne!(
            by("_Z4overi").function_id.as_ref().unwrap().die_offset,
            by("_Z4overd").function_id.as_ref().unwrap().die_offset
        );
        // the two sources are different graphs: (int) has a short-circuit, (double) a ternary
        assert_ne!(by("_Z4overi").source_graph, by("_Z4overd").source_graph);
        // the C row bytes are untouched by any of this: a C++ row carries its language
        assert!(serde_json::to_string(by("_Z4overi"))
            .unwrap()
            .contains("\"language\":\"cpp\""));
    }

    #[test]
    fn a_cpp_truth_artifact_builds_verifies_and_scores_the_same_rows() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let out = d.path().join("truth-artifact");
        let h = crate::truth::build(
            d.path(),
            &out,
            &crate::truth::BuildOptions {
                builds: &[],
                manifest: None,
                jobs: 1,
            },
        )
        .unwrap();
        assert_eq!(h.language, Language::Cpp);
        assert_eq!(h.scorer, crate::score::scorer_of(Language::Cpp));
        assert_eq!(h.targets, 2);
        let text = std::fs::read_to_string(out.join("TRUTH.json")).unwrap();
        assert!(text.contains("\"language\": \"cpp\""), "{text}");
        // verified on its own and against the corpus it was built from
        let problems = crate::truth::verify(&out, None, Some(d.path()), Some(&h.digest)).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        // no recovery truth: the artifact has none for a language without the metric
        let store = crate::truth::Store::open(&out, &[], Some(&h.digest)).unwrap();
        assert_eq!(store.len(), 2);
        assert!(store.corpus_truth().iter().all(|(_, _, t)| t.is_none()));
        let plain =
            dataset::rescore(d.path(), "t", None, 200_000, &ScoreCache::default(), &[]).unwrap();
        let with = dataset::rescore_with_truth(
            d.path(),
            "t",
            None,
            200_000,
            &ScoreCache::default(),
            &[],
            &store,
        )
        .unwrap();
        assert_eq!(plain, with, "the rows are the same from the artifact");
        assert!(plain.iter().all(|r| r.outcome == Outcome::Scored));
    }

    #[test]
    fn a_cpp_corpus_is_not_scored_as_c_and_a_c_scorer_does_not_read_its_artifact() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let out = d.path().join("truth-artifact");
        let h = crate::truth::build(
            d.path(),
            &out,
            &crate::truth::BuildOptions {
                builds: &[],
                manifest: None,
                jobs: 1,
            },
        )
        .unwrap();
        // the artifact's scorer is the cpp scorer: rewrite it to the C one and it is refused
        let mut x = crate::truth::read_header(&out).unwrap();
        x.scorer = crate::score::scorer_of(Language::C);
        x.digest.clear();
        x.digest = crate::manifest::sha256_bytes(&serde_json::to_vec(&x).unwrap());
        std::fs::write(
            out.join("TRUTH.json"),
            serde_json::to_vec_pretty(&x).unwrap(),
        )
        .unwrap();
        let e = crate::truth::Store::open(&out, &[], None).err().unwrap();
        assert!(
            format!("{e:#}").contains("never read across scorers"),
            "{e:#}"
        );
        let _ = h;
    }

    #[test]
    fn the_joern_graph_is_joined_by_start_line_and_name() {
        let tu = Tu::from_text(II.to_string()).unwrap();
        let joern = joern_cfgs(&tu.text);
        let f = function(&tu, "src/a.cpp", 1, "over").unwrap();
        let g = joern_join(&joern, &f).expect("joern has over(int) at its line");
        assert!(g.nodes() >= 2);
        let h = function(&tu, "src/a.cpp", 6, "over").unwrap();
        let g2 = joern_join(&joern, &h).expect("and over(double)");
        assert_ne!(g, g2, "two functions of one name, two graphs");
    }

    fn found(name: &str, line: usize) -> Found {
        Found {
            graph: Graph {
                labels: vec![],
                edges: vec![],
            },
            features: Default::default(),
            fingerprint: String::new(),
            how: cpp_syntax::Joined::NameLine,
            start_line: line,
            name: name.into(),
        }
    }

    fn g(n: usize) -> Graph {
        Graph {
            labels: vec![crate::cfg::Label::Block; n],
            edges: vec![],
        }
    }

    #[test]
    fn a_missing_joern_graph_says_why() {
        // rust-joern could not read the TU: its error text is a diagnostic, the reason a name
        let err: JoernFunctions = Err("syntax error at 3:1".into());
        assert_eq!(
            joern_join(&err, &found("f", 3)),
            Err(JoernMiss::JoernParseError)
        );
        let some: JoernFunctions = Ok(vec![("f".into(), 3, g(2)), ("h".into(), 9, g(3))]);
        // nothing starts on the line
        assert_eq!(
            joern_join(&some, &found("f", 4)),
            Err(JoernMiss::JoernNoFunctionAtSite)
        );
        // something starts there under another name: both names are kept
        assert_eq!(
            joern_join(&some, &found("k", 3)),
            Err(JoernMiss::JoernNameMismatch {
                ours: "k".into(),
                theirs: vec!["f".into()]
            })
        );
        // two of that name start there
        let dup: JoernFunctions = Ok(vec![("f".into(), 3, g(2)), ("f".into(), 3, g(3))]);
        assert_eq!(
            joern_join(&dup, &found("f", 3)),
            Err(JoernMiss::JoernAmbiguousSite { count: 2 })
        );
        assert_eq!(joern_join(&some, &found("h", 9)), Ok(g(3)));
        for (m, r) in [
            (JoernMiss::JoernParseError, "joern_parse_error"),
            (
                JoernMiss::JoernNoFunctionAtSite,
                "joern_no_function_at_site",
            ),
            (
                JoernMiss::JoernAmbiguousSite { count: 2 },
                "joern_ambiguous_site",
            ),
        ] {
            assert_eq!(m.reason(), r);
        }
    }

    /// rust-joern names an operator by its symbol: the five pilot rows with no
    /// Joern graph were `operator=` and `operator*`, whose names were `=` and
    /// `*` there. The rule is the symbol's identity and joins nothing else.
    #[test]
    fn an_operator_is_joined_by_its_symbol_and_never_to_another_function() {
        assert_eq!(joern_name("operator="), "=");
        assert_eq!(joern_name("operator*="), "*=");
        assert_eq!(joern_name("operator()"), "()");
        // not a symbol: its own name
        for n in [
            "operator",
            "operatornew",
            "operatorint",
            "operator_x",
            "operator1",
            "f",
            "~S",
        ] {
            assert_eq!(joern_name(n), n);
        }
        // `*` is not `*=`, and a function called `=` is not another
        let list: JoernFunctions = Ok(vec![("*".into(), 5, g(2)), ("*=".into(), 5, g(3))]);
        assert_eq!(joern_join(&list, &found("operator*", 5)), Ok(g(2)));
        assert_eq!(joern_join(&list, &found("operator*=", 5)), Ok(g(3)));
        assert_eq!(
            joern_join(&list, &found("operator+", 5)),
            Err(JoernMiss::JoernNameMismatch {
                ours: "operator+".into(),
                theirs: vec!["*".into(), "*=".into()]
            })
        );
        // two `operator=` overloads on one line both have the symbol: refused, not one of them
        let two: JoernFunctions = Ok(vec![("=".into(), 5, g(2)), ("=".into(), 5, g(3))]);
        assert_eq!(
            joern_join(&two, &found("operator=", 5)),
            Err(JoernMiss::JoernAmbiguousSite { count: 2 })
        );
        // on rust-joern itself, with the definitions as the compiler wrote them
        let ii = "# 1 \"/w/a.cpp\"\nstruct S {\n  int v;\n  S& operator=(const S& o) { if (this != &o) v = o.v; return *this; }\n  int operator*() const { while (v) v--; return v; }\n};\n";
        let tu = Tu::from_text(ii.to_string()).unwrap();
        let joern = joern_cfgs(&tu.text);
        let a = function(&tu, "a.cpp", 3, "operator=").unwrap();
        let b = function(&tu, "a.cpp", 4, "operator*").unwrap();
        let (ga, gb) = (joern_join(&joern, &a), joern_join(&joern, &b));
        assert!(
            ga.is_ok() && gb.is_ok(),
            "{ga:?} {gb:?} {:?}",
            joern
                .as_ref()
                .map(|v| v.iter().map(|x| (&x.0, x.1)).collect::<Vec<_>>())
        );
        assert_ne!(ga, gb, "each operator got its own graph");
    }

    /// rust-joern fails for real on real input: with the options FreshBench
    /// uses a TU with a syntax error is a recovered diagnostic, with `strict`
    /// it is an `Err`, and so is an option it refuses. That text is returned, never
    /// replaced by an empty list.
    #[test]
    fn a_joern_failure_is_an_error_not_an_empty_tu() {
        // rust-joern recovers from this as a diagnostic by default and
        // rejects it under `strict`
        let garbage = "int f() { goto ; }\n";
        let strict = rust_joern::graph::Options {
            strict: true,
            ..joern_options()
        };
        let e = joern_cfgs_with(garbage, &strict).unwrap_err();
        assert!(e.contains("expected ';'"), "{e}");
        // tolerant, as FreshBench reads: no error, whatever was recovered
        assert!(joern_cfgs(garbage).is_ok());
        let fortran = rust_joern::graph::Options {
            language: Some("fortran".into()),
            ..Default::default()
        };
        assert_eq!(
            joern_cfgs_with(II, &fortran).unwrap_err(),
            "unsupported language: fortran"
        );
    }
}
