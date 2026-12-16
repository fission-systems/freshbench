//! Optional independent go/parser + go/types + go/cfg differential check.
//!
//! Build the pinned oracle in tests/go-cfg-oracle (`go build -o <bin> .`) and
//! set its path in FRESHBENCH_GO_CFG_ORACLE; CI does (test.yml). The oracle is
//! a test dependency only, never part of the scorer or of truth.
//!
//! For every function and literal of `testdata/agree.go` the oracle gives
//! go/cfg's raw block graph and the panic calls go/types resolves to the
//! builtin. The raw graph goes through `go_cfg::normalize`, the basic-block
//! rule `go_cfg::build` itself ends with, and the two graphs must be
//! isomorphic, not merely of equal size. Constructs whose reference policy
//! differs from go/cfg's are listed at the top of `agree.go` and are not here.
use freshbench::cfg::Graph;
use freshbench::ged::{isomorphic, ISO_CAP};
use freshbench::lang::go_cfg::{build, definitions, normalize, parse, Unsupported};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize)]
struct Block {
    full: bool,
    succs: Vec<u32>,
}

#[derive(Deserialize)]
struct Definition {
    start: usize,
    blocks: Vec<Block>,
}

#[derive(Deserialize)]
struct Output {
    panics: Vec<usize>,
    definitions: Vec<Definition>,
}

fn oracle() -> Option<PathBuf> {
    match std::env::var_os("FRESHBENCH_GO_CFG_ORACLE") {
        Some(p) => Some(p.into()),
        None => {
            eprintln!("SKIPPED: set FRESHBENCH_GO_CFG_ORACLE to the pinned test oracle");
            None
        }
    }
}

fn run(oracle: &Path, file: &Path) -> Output {
    let out = Command::new(oracle).arg(file).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn reference(d: &Definition) -> Graph {
    normalize(
        d.blocks.iter().map(|b| b.full).collect(),
        d.blocks
            .iter()
            .map(|b| b.succs.iter().copied().collect())
            .collect(),
    )
}

fn line_of(source: &str, byte: usize) -> usize {
    source[..byte].matches('\n').count() + 1
}

#[test]
fn go_cfg_and_the_reference_agree_structurally_on_shared_policy() {
    let Some(oracle) = oracle() else { return };
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/go-cfg-oracle/testdata/agree.go");
    let source = std::fs::read_to_string(&file).unwrap();
    let got = run(&oracle, &file);
    let panics: BTreeSet<usize> = got.panics.iter().copied().collect();
    // the explicit panics of agree.go, each resolved by go/types
    assert_eq!(panics.len(), 4, "{panics:?}");
    let tree = parse(&source).unwrap();
    assert!(!tree.root_node().has_error());
    let defs = definitions(&tree);
    assert_eq!(defs.len(), got.definitions.len());
    assert!(defs.len() >= 30, "{} definitions", defs.len());
    let mut failures = Vec::new();
    for (d, expected) in defs.iter().zip(&got.definitions) {
        let line = line_of(&source, d.start_byte());
        assert_eq!(
            d.start_byte(),
            expected.start,
            "definition site at line {line}"
        );
        let ours =
            build(*d, &source, &panics).unwrap_or_else(|e| panic!("line {line}: refused {e:?}"));
        let theirs = reference(expected);
        match isomorphic(&ours, &theirs, ISO_CAP) {
            Some(true) => {}
            Some(false) => failures.push(format!(
                "line {line}: ours {} nodes {:?}, go/cfg {} nodes {:?}",
                ours.nodes(),
                ours.edges,
                theirs.nodes(),
                theirs.edges
            )),
            None => failures.push(format!("line {line}: isomorphism undecided")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_shadowed_panic_is_not_resolved_and_the_reference_refuses_it() {
    let Some(oracle) = oracle() else { return };
    let source = "package p\n\nfunc f(x int) int {\n\tpanic := func(int) {}\n\tif x > 0 {\n\t\tpanic(x)\n\t}\n\treturn x\n}\n";
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("shadow.go");
    std::fs::write(&file, source).unwrap();
    let got = run(&oracle, &file);
    // go/types: the callee is the local, not the builtin
    assert!(got.panics.is_empty());
    let tree = parse(source).unwrap();
    let d = definitions(&tree)[0];
    assert_eq!(
        build(d, source, &BTreeSet::new()),
        Err(Unsupported("unresolved panic binding".into()))
    );
}
