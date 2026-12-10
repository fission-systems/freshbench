//! Optional independent go/parser + go/cfg differential check.
//! Build the pinned oracle in tests/go-cfg-oracle and set its executable path
//! in FRESHBENCH_GO_CFG_ORACLE. No runtime dependency of the scorer.
use freshbench::lang::go_cfg::{build, definitions, parse};
use std::{collections::BTreeSet, process::Command};

#[test]
fn go_parser_definition_sites_and_simple_cfg_shapes_agree() {
    let Some(oracle) = std::env::var_os("FRESHBENCH_GO_CFG_ORACLE") else {
        eprintln!("SKIPPED: set FRESHBENCH_GO_CFG_ORACLE to the pinned test oracle");
        return;
    };
    let source = r#"package p
func straight(x int) int { x++; return x }
func branch(x bool) int { if x { return 1 }; return 0 }
func init(x int) int { if y := x+1; y>2 { return y }; return x }
type T int
func (t T) method(x int) int { if x>0 { return x }; return int(t) }
func literal(x bool) func() int {
    return func() int { if x { return 1 }; return 0 }
}
"#;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("source.go");
    std::fs::write(&path, source).unwrap();
    let out = Command::new(oracle).arg(&path).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reference: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    let tree = parse(source).unwrap();
    let defs = definitions(&tree);
    assert_eq!(defs.len(), reference.len());
    for (d, expected) in defs.iter().zip(reference) {
        assert_eq!(d.start_byte(), expected["start"].as_u64().unwrap() as usize);
        let result = build(*d, source, &BTreeSet::new()).unwrap();
        assert_eq!(
            result.nodes(),
            expected["nodes"].as_u64().unwrap() as usize,
            "{d:?}"
        );
        assert_eq!(
            result.edges.len(),
            expected["edges"].as_u64().unwrap() as usize,
            "{d:?}"
        );
    }
}
