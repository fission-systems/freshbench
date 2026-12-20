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

/// The gap this check had: a GED that rises inside one status (2 to 80) passed.
#[test]
fn a_large_ged_rise_inside_one_status_fails_unless_the_tolerance_allows_it() {
    let d = tempfile::tempdir().unwrap();
    let base = rows(d.path(), "base.jsonl", &[("a", 2.0), ("b", 9.0)], "s");
    let head = rows(d.path(), "head.jsonl", &[("a", 80.0), ("b", 9.0)], "s");
    let (rc, md) = diff(&base, &head, &d.path().join("o1"), &[]);
    assert_eq!(rc, 1, "{md}");
    assert!(md.contains("1 regressed"), "{md}");
    let (rc, _) = diff(
        &base,
        &head,
        &d.path().join("o2"),
        &["--ged-tolerance", "100"],
    );
    assert_eq!(rc, 0, "a proven rise within the tolerance is only a change");
    let (rc, _) = diff(
        &base,
        &head,
        &d.path().join("o3"),
        &["--ged-tolerance", "-1"],
    );
    assert_eq!(rc, 2, "a negative tolerance is refused");
    let html = std::fs::read_to_string(d.path().join("o1/diff.html")).unwrap();
    assert!(
        html.contains("Gate failed") && html.contains("<code>a</code>"),
        "{html}"
    );
}

/// `history add` then `history render`: the file grows, the page is written next
/// to the sample marker, and what is not a sample result is refused.
#[test]
fn history_add_and_render_write_a_marked_sample_page() {
    let d = tempfile::tempdir().unwrap();
    let results = |scorer: &str, ged: f64| {
        serde_json::json!({"sample": true, "scorer": scorer, "rows": 10, "left_out_rows": 0,
            "tools": [{"tool": "a", "version": "a 1", "rank": 1, "mean_ged": ged, "rows": 10, "scored": 10}]})
        .to_string()
    };
    let (r1, r2) = (d.path().join("r1.json"), d.path().join("r2.json"));
    std::fs::write(&r1, results("s", 3.0)).unwrap();
    std::fs::write(&r2, results("s", 2.0)).unwrap();
    let hist = d.path().join("h.json");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_freshbench"))
            .arg("history")
            .args(args)
            .output()
            .unwrap()
    };
    let add = |r: &Path, label: &str| {
        run(&[
            "add",
            hist.to_str().unwrap(),
            r.to_str().unwrap(),
            "--label",
            label,
        ])
    };
    assert!(add(&r1, "v1").status.success());
    assert!(add(&r2, "v2").status.success());
    assert!(!add(&r2, "v2").status.success(), "a label is used once");
    let out = d.path().join("view");
    let o = run(&[
        "render",
        hist.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]);
    assert!(o.status.success());
    assert!(out.join("history.html").is_file() && out.join("SAMPLE.json").is_file());
    let bad = d.path().join("bad.json");
    std::fs::write(&bad, r#"{"scorer": "s", "tools": []}"#).unwrap();
    assert!(!add(&bad, "v3").status.success(), "not a sample result");
}

fn provenance(dir: &Path, name: &str, version: &str, sha: Option<&str>) -> std::path::PathBuf {
    let p = dir.join(name);
    let mut v = serde_json::json!({"sample": true, "tool": "t", "version": version});
    if let Some(s) = sha {
        v["tool_sha256"] = serde_json::json!(s.repeat(64));
    }
    std::fs::write(&p, v.to_string()).unwrap();
    p
}

/// The exit codes of the provenance check: 3 is "inconclusive", between a pass and a refusal.
#[test]
fn an_identical_or_unrecorded_binary_exits_3_and_a_different_one_compares() {
    let d = tempfile::tempdir().unwrap();
    let base = rows(d.path(), "base.jsonl", &[("a", 0.0)], "s");
    let head = rows(d.path(), "head.jsonl", &[("a", 0.0)], "s");
    let run = |name: &str, b: &Path, h: &Path, extra: &[&str]| {
        let (b, h) = (b.to_str().unwrap(), h.to_str().unwrap());
        let mut args = vec!["--base-provenance", b, "--head-provenance", h];
        args.extend_from_slice(extra);
        diff(&base, &head, &d.path().join(name), &args)
    };
    let (pa1, pa2) = (
        provenance(d.path(), "pa1.json", "c1", Some("a")),
        provenance(d.path(), "pa2.json", "c2", Some("a")),
    );
    let pb = provenance(d.path(), "pb.json", "c2", Some("b"));
    let none = provenance(d.path(), "none.json", "c2", None);
    let (rc, md) = run("same", &pa1, &pa2, &[]);
    assert_eq!(rc, 3, "{md}");
    assert!(md.contains(": INCONCLUSIVE"), "{md}");
    let j: serde_json::Value =
        serde_json::from_slice(&std::fs::read(d.path().join("same/diff.json")).unwrap()).unwrap();
    assert_eq!(
        (j["passed"].as_bool(), j["evidence"]["comparison"].as_str()),
        (Some(false), Some("inconclusive"))
    );
    assert!(std::fs::read_to_string(d.path().join("same/diff.html"))
        .unwrap()
        .contains("Inconclusive"));
    assert_eq!(
        run("unrecorded", &pa1, &none, &[]).0,
        3,
        "no binary hash: cannot be told"
    );
    assert_eq!(run("distinct", &pa1, &pb, &[]).0, 0);
    assert_eq!(run("allowed", &pa1, &pa2, &["--allow-identical"]).0, 0);
    assert_eq!(
        run("unrec-allowed", &pa1, &none, &["--allow-identical"]).0,
        3
    );
    assert_eq!(
        run("accepted", &pa1, &none, &["--accept-inconclusive"]).0,
        0
    );
    // without provenance nothing is assessed (the old behaviour)
    assert_eq!(diff(&base, &head, &d.path().join("plain"), &[]).0, 0);
    // refused: another tool's provenance, a lone flag
    let mut other = serde_json::json!({"sample": true, "tool": "u", "tool_sha256": "a".repeat(64)});
    other["version"] = "c".into();
    let po = d.path().join("po.json");
    std::fs::write(&po, other.to_string()).unwrap();
    assert_eq!(run("other", &pa1, &po, &[]).0, 2);
    let (rc, _) = diff(
        &base,
        &head,
        &d.path().join("lone"),
        &["--base-provenance", pa1.to_str().unwrap()],
    );
    assert_eq!(rc, 2);
}

/// The metric vector is written beside the diff and agrees with it.
#[test]
fn the_diff_writes_the_metric_vector_beside_it() {
    let d = tempfile::tempdir().unwrap();
    let base = rows(
        d.path(),
        "base.jsonl",
        &[("a", 2.0), ("b", 80.0), ("c", 5.0)],
        "s",
    );
    let head = rows(
        d.path(),
        "head.jsonl",
        &[("a", 80.0), ("b", 2.0), ("c", 5.0)],
        "s",
    );
    let (rc, md) = diff(&base, &head, &d.path().join("o"), &[]);
    assert_eq!(rc, 1, "{md}");
    assert!(
        md.contains("Metric by metric") && md.contains("| `ged` | 3 | 1 | 0 | 1 | 1 | 0 |"),
        "{md}"
    );
    let j: serde_json::Value =
        serde_json::from_slice(&std::fs::read(d.path().join("o/metric-delta.json")).unwrap())
            .unwrap();
    assert_eq!(j["format"], "freshbench-metric-delta/1");
    assert_eq!(j["sample"], true);
    assert_eq!(j["ged"]["counts"]["regressed"], 1);
    assert_eq!(j["ged"]["counts"]["improved"], 1);
    assert_eq!(j["functions"][0]["function"], "a");
    assert_eq!(j["functions"][0]["metrics"]["ged"], "regressed");
    // the same numbers as the gate's
    let g: serde_json::Value =
        serde_json::from_slice(&std::fs::read(d.path().join("o/diff.json")).unwrap()).unwrap();
    assert_eq!(g["regressed"], j["ged"]["counts"]["regressed"]);
    assert!(g.get("delta").is_none(), "diff.json stays small");
    let html = std::fs::read_to_string(d.path().join("o/diff.html")).unwrap();
    assert!(html.contains("Metric by metric"), "{html}");
}

/// A scored row (GED 4 on both sides) whose imported-call recovery found `matched`
/// of 6 calls.
fn call_row(f: &str, matched: u32) -> String {
    let z = serde_json::json!({"truth": 0, "output": 0, "matched": 0});
    serde_json::json!({
        "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
        "binary": "b", "function": f, "tool": "t", "outcome": "scored", "scorer": "s",
        "ged": {"value": 4.0, "exact": true, "source_nodes": 3, "source_edges": 2,
                "output_nodes": 3, "output_edges": 2},
        "text": {"constants": z, "strings": z, "members": z, "call_args": z,
                 "calls": {"truth": 6, "output": matched, "matched": matched}},
    })
    .to_string()
        + "\n"
}

fn call_rows(dir: &Path, name: &str, matched: &[u32]) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(
        &p,
        matched
            .iter()
            .enumerate()
            .map(|(i, m)| call_row(&format!("f{i}"), *m))
            .collect::<String>(),
    )
    .unwrap();
    p
}

#[test]
fn gate_metrics_fails_one_metric_on_its_own_and_refuses_a_name_that_is_no_metric() {
    let d = tempfile::tempdir().unwrap();
    // f0 and f1 lose calls, f2..f4 gain them; the GED of every row stays 4
    let base = call_rows(d.path(), "base.jsonl", &[3, 3, 3, 3, 3, 3]);
    let head = call_rows(d.path(), "head.jsonl", &[1, 1, 5, 5, 5, 3]);
    let out = d.path().join("o");

    let (rc, md) = diff(&base, &head, &out, &[]);
    assert_eq!(rc, 0, "no gate: nothing the row gate sees moved\n{md}");

    let (rc, md) = diff(&base, &head, &out, &["--gate-metrics", "recovery.calls"]);
    assert_eq!(rc, 1, "{md}");
    assert!(
        md.contains("| `recovery.calls` | 2 of 6 | 0 | ✕ failed |"),
        "{md}"
    );
    let j: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("diff.json")).unwrap()).unwrap();
    assert_eq!(j["passed"], false);
    assert_eq!(j["metric_gates"][0]["regressed"], 2);
    let html = std::fs::read_to_string(out.join("diff.html")).unwrap();
    assert!(
        html.contains("Metric gates") && html.contains("✕ failed"),
        "{html}"
    );

    // each metric has its own limit, comma-separated: two rows may regress
    let (rc, md) = diff(
        &base,
        &head,
        &out,
        &["--gate-metrics", "recovery.calls=2,ged"],
    );
    assert_eq!(rc, 0, "{md}");
    assert!(md.contains("✓ passed"), "{md}");

    // a name that is no metric of the comparison is a refusal (2), never a silent pass
    let (rc, _) = diff(&base, &head, &out, &["--gate-metrics", "recovery.nothing"]);
    assert_eq!(rc, 2);
    let (rc, _) = diff(&base, &head, &out, &["--gate-metrics", "ged=many"]);
    assert_eq!(rc, 2);
}
