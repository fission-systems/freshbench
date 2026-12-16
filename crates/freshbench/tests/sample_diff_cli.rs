//! `freshbench sample diff` as the tool-CI action calls it: its exit code is the
//! check (0 passed, 1 too many regressed rows, 2 refused), and the action's
//! wiring depends on exactly those three (`ci/test_tool_ci_action.py`).

use std::path::Path;
use std::process::Command;

fn row(f: &str, ged: f64, scorer: &str) -> String {
    serde_json::json!({
        "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
        "binary": "b", "function": f, "tool": "t", "outcome": "scored", "scorer": scorer,
        "ged": {"value": ged, "exact": true, "source_nodes": 3, "source_edges": 2,
                "output_nodes": 3, "output_edges": 2},
    })
    .to_string()
        + "\n"
}

fn rows(dir: &Path, name: &str, r: &[(&str, f64)], scorer: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(
        &p,
        r.iter()
            .map(|(f, g)| row(f, *g, scorer))
            .collect::<String>(),
    )
    .unwrap();
    p
}

fn diff(base: &Path, head: &Path, out: &Path, extra: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(["sample", "diff"])
        .arg(base)
        .arg(head)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
    )
}

#[test]
fn sample_diff_exits_0_1_or_2() {
    let d = tempfile::tempdir().unwrap();
    let base = rows(d.path(), "base.jsonl", &[("a", 0.0), ("b", 4.0)], "s");
    // one row worse, one better: equal counts, still a regression
    let head = rows(d.path(), "head.jsonl", &[("a", 4.0), ("b", 0.0)], "s");
    let (rc, md) = diff(&base, &base, &d.path().join("same"), &[]);
    assert_eq!(rc, 0, "{md}");
    assert!(md.contains(": passed"));
    let (rc, md) = diff(&base, &head, &d.path().join("worse"), &[]);
    assert_eq!(rc, 1, "{md}");
    assert!(
        md.contains(": FAILED") && md.contains("1 regressed, 1 improved"),
        "{md}"
    );
    let j: serde_json::Value =
        serde_json::from_slice(&std::fs::read(d.path().join("worse/diff.json")).unwrap()).unwrap();
    assert_eq!(
        (j["passed"].as_bool(), j["regressed"].as_u64()),
        (Some(false), Some(1))
    );
    assert!(d.path().join("worse/SAMPLE.json").is_file());
    // the threshold
    let (rc, _) = diff(
        &base,
        &head,
        &d.path().join("allowed"),
        &["--max-regressions", "1"],
    );
    assert_eq!(rc, 0);
    // refused: another scorer; nothing written
    let other = rows(d.path(), "other.jsonl", &[("a", 0.0), ("b", 4.0)], "s2");
    let (rc, _) = diff(&base, &other, &d.path().join("refused"), &[]);
    assert_eq!(rc, 2);
    assert!(!d.path().join("refused/diff.json").exists());
    // refused: an LLM tool of the registry
    let reg = d.path().join("tools.json");
    std::fs::write(&reg, r#"{"t": {"repo": "o/t", "llm": true}}"#).unwrap();
    let (rc, _) = diff(
        &base,
        &base,
        &d.path().join("llm"),
        &["--registry", reg.to_str().unwrap()],
    );
    assert_eq!(rc, 2);
}
