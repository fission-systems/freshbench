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

/// Joern's C++ CFG (the vendored rust-joern in `cpp` mode) of every function
/// of a preprocessed TU: (name, 1-based text line it starts on, graph). It
/// is the second graph family, Joern's own definition; a function is joined
/// to a [`Found`] by its start line and name, never by name alone.
pub fn joern_cfgs(text: &str) -> Vec<(String, usize, Graph)> {
    let options = rust_joern::graph::Options {
        language: Some("cpp".into()),
        preprocessed: true,
        ..Default::default()
    };
    match rust_joern::analyze(text, "source.ii", &options) {
        Ok(a) => a
            .functions
            .iter()
            .map(|f| {
                (
                    f.name.clone(),
                    f.start_line.max(0) as usize,
                    crate::joern::to_graph(&f.cfg),
                )
            })
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// The Joern graph of `f` among `joern` (from [`joern_cfgs`]): the function
/// that starts on the same text line and has the same name, if there is one.
pub fn joern_of(joern: &[(String, usize, Graph)], f: &Found) -> Option<Graph> {
    let mut hit = joern
        .iter()
        .filter(|(n, l, _)| *l == f.start_line && *n == f.name);
    let first = hit.next()?;
    hit.next().is_none().then(|| first.2.clone())
}

/// `dataset::tu_truth_of` for a C++ corpus: the TU at `root/sp`, the source
/// function of each target in it (its declaration site: `source`, `line` and
/// the qualified name's last segment), keyed by the row's function key.
pub fn tu_truth(root: &Path, sp: &str, ts: &[&Target]) -> TuTruth {
    let tu = Tu::read(&root.join(sp));
    let joern_all = tu.as_ref().map(|t| joern_cfgs(&t.text)).unwrap_or_default();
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
            joern.insert(key.to_string(), joern_of(&joern_all, &f));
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
        let g = joern_of(&joern, &f).expect("joern has over(int) at its line");
        assert!(g.nodes() >= 2);
        let h = function(&tu, "src/a.cpp", 6, "over").unwrap();
        let g2 = joern_of(&joern, &h).expect("and over(double)");
        assert_ne!(g, g2, "two functions of one name, two graphs");
    }
}
