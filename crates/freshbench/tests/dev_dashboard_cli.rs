//! `freshbench dev report`: the dashboard is laid out from `sample diff`'s
//! files, is a marked sample result, carries no script, and refuses files that
//! do not belong together.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn row(f: &str, ged: f64, scorer: &str, tool: &str) -> String {
    serde_json::json!({
        "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
        "binary": "b", "function": f, "tool": tool, "outcome": "scored", "scorer": scorer,
        "ged": {"value": ged, "exact": true, "source_nodes": 3, "source_edges": 2,
                "output_nodes": 3, "output_edges": 2},
    })
    .to_string()
        + "\n"
}

fn rows(dir: &Path, name: &str, r: &[(&str, f64)]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(
        &p,
        r.iter()
            .map(|(f, g)| row(f, *g, "s", "t"))
            .collect::<String>(),
    )
    .unwrap();
    p
}

fn fb(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(args)
        .output()
        .unwrap()
}

/// A diff output directory: `a` got much worse, `b` better, `c` the same.
fn diff_dir(d: &Path) -> PathBuf {
    let base = rows(d, "base.jsonl", &[("a", 2.0), ("b", 9.0), ("c", 4.0)]);
    let head = rows(d, "head.jsonl", &[("a", 80.0), ("b", 3.0), ("c", 4.0)]);
    let out = d.join("diff");
    let o = fb(&[
        "sample".as_ref(),
        "diff".as_ref(),
        base.as_os_str(),
        head.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ]);
    assert_eq!(o.status.code(), Some(1), "a regression fails the gate");
    out
}

fn report(diff: &Path, out: &Path, extra: &[&std::ffi::OsStr]) -> Output {
    let mut a: Vec<&std::ffi::OsStr> = vec![
        "dev".as_ref(),
        "report".as_ref(),
        diff.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ];
    a.extend_from_slice(extra);
    fb(&a)
}

#[test]
fn report_writes_the_linked_pages_and_the_sample_marker() {
    let d = tempfile::tempdir().unwrap();
    let diff = diff_dir(d.path());
    let out = d.path().join("dev");
    let o = report(&diff, &out, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    for f in ["index.html", "metrics.html", "functions.html", "diff.html"] {
        let h = std::fs::read_to_string(out.join(f)).unwrap();
        assert!(
            !h.contains("<script") && !h.contains("http://") && !h.contains("https://"),
            "{f} must be self-contained"
        );
        assert!(h.contains("SAMPLE"), "{f} says it is a sample result");
        // every page links to every other, and marks the current one
        for (l, label) in [
            ("index.html", "Overview"),
            ("metrics.html", "Metrics"),
            ("functions.html", "Functions"),
            ("diff.html", "Gate"),
        ] {
            assert!(h.contains(&format!("href=\"{l}\"")), "{f} links {l}");
            assert_eq!(
                h.contains(&format!("aria-current=page>{label}")),
                f == l,
                "{f} marks {label}"
            );
        }
        assert!(!h.contains("history.html"), "no history was given");
    }
    assert!(out.join("SAMPLE.json").is_file());
    assert!(!out.join("history.html").exists());

    let index = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains("Gate failed"), "{index}");
    assert!(index.contains("class=dv"), "the verdict chart is drawn");
    assert!(index.contains("✕ 1") && index.contains("✓ 1"), "{index}");
    assert!(
        index.contains("<code>a</code>"),
        "the regressed function is named"
    );

    let functions = std::fs::read_to_string(out.join("functions.html")).unwrap();
    assert!(functions.contains("id=\"regressed\"") && functions.contains("id=\"improved\""));
    assert!(
        functions.contains("✕ ged"),
        "a chip says which metric and which way"
    );
    assert!(
        !functions.contains("<code>c</code>"),
        "an unchanged function is not listed"
    );
}

#[test]
fn report_is_deterministic() {
    let d = tempfile::tempdir().unwrap();
    let diff = diff_dir(d.path());
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    assert!(report(&diff, &a, &[]).status.success());
    assert!(report(&diff, &b, &[]).status.success());
    for f in ["index.html", "metrics.html", "functions.html", "diff.html"] {
        assert_eq!(
            std::fs::read(a.join(f)).unwrap(),
            std::fs::read(b.join(f)).unwrap(),
            "{f}"
        );
    }
}

#[test]
fn keep_limits_the_listed_functions_and_says_how_many_are_left() {
    let d = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..5).map(|i| format!("f{i}")).collect();
    let base: Vec<(&str, f64)> = names.iter().map(|n| (n.as_str(), 2.0)).collect();
    let head: Vec<(&str, f64)> = names.iter().map(|n| (n.as_str(), 90.0)).collect();
    let b = rows(d.path(), "base.jsonl", &base);
    let h = rows(d.path(), "head.jsonl", &head);
    let diff = d.path().join("diff");
    let o = fb(&[
        "sample".as_ref(),
        "diff".as_ref(),
        b.as_os_str(),
        h.as_os_str(),
        "--out".as_ref(),
        diff.as_os_str(),
    ]);
    assert_eq!(o.status.code(), Some(1));
    let out = d.path().join("dev");
    assert!(report(&diff, &out, &["--keep".as_ref(), "2".as_ref()])
        .status
        .success());
    let f = std::fs::read_to_string(out.join("functions.html")).unwrap();
    assert_eq!(f.matches("<tr><td><code>f").count(), 2);
    assert!(
        f.contains("3 more in <code>metric-delta.json</code>"),
        "{f}"
    );
}

#[test]
fn a_history_adds_its_page_and_a_link() {
    let d = tempfile::tempdir().unwrap();
    let diff = diff_dir(d.path());
    let results = |ged: f64| {
        serde_json::json!({"sample": true, "scorer": "s", "rows": 10, "left_out_rows": 0,
            "tools": [{"tool": "a", "version": "a 1", "rank": 1, "mean_ged": ged, "rows": 10, "scored": 10}]})
        .to_string()
    };
    let hist = d.path().join("h.json");
    for (i, g) in [3.0, 2.0].iter().enumerate() {
        let r = d.path().join(format!("r{i}.json"));
        std::fs::write(&r, results(*g)).unwrap();
        let label = format!("v{i}");
        let o = fb(&[
            "history".as_ref(),
            "add".as_ref(),
            hist.as_os_str(),
            r.as_os_str(),
            "--label".as_ref(),
            label.as_ref(),
        ]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    let out = d.path().join("dev");
    let o = report(&diff, &out, &["--history".as_ref(), hist.as_os_str()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let h = std::fs::read_to_string(out.join("history.html")).unwrap();
    assert!(h.contains("aria-current=page>History") && h.contains("href=\"index.html\""));
    let index = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains("href=\"history.html\""));
}

#[test]
fn files_that_do_not_belong_together_are_refused_and_nothing_is_written() {
    let d = tempfile::tempdir().unwrap();
    let diff = diff_dir(d.path());

    // metric-delta.json of another tool
    let bad = d.path().join("other-tool");
    std::fs::create_dir_all(&bad).unwrap();
    for f in ["diff.json", "metric-delta.json", "SAMPLE.json"] {
        std::fs::copy(diff.join(f), bad.join(f)).unwrap();
    }
    let mut m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(bad.join("metric-delta.json")).unwrap()).unwrap();
    m["tool"] = "someone-else".into();
    std::fs::write(
        bad.join("metric-delta.json"),
        serde_json::to_vec(&m).unwrap(),
    )
    .unwrap();
    let out = d.path().join("o1");
    let o = report(&bad, &out, &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("someone-else"));
    assert!(!out.exists());

    // a different scorer
    m["tool"] = "t".into();
    m["scorer"] = "another".into();
    std::fs::write(
        bad.join("metric-delta.json"),
        serde_json::to_vec(&m).unwrap(),
    )
    .unwrap();
    let out = d.path().join("o2");
    assert!(!report(&bad, &out, &[]).status.success());
    assert!(!out.exists());

    // no sample marker: not a sample diff output
    std::fs::remove_file(bad.join("SAMPLE.json")).unwrap();
    m["scorer"] = serde_json::from_slice::<serde_json::Value>(
        &std::fs::read(diff.join("metric-delta.json")).unwrap(),
    )
    .unwrap()["scorer"]
        .clone();
    std::fs::write(
        bad.join("metric-delta.json"),
        serde_json::to_vec(&m).unwrap(),
    )
    .unwrap();
    let out = d.path().join("o3");
    let o = report(&bad, &out, &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("SAMPLE.json"));

    // a directory that is not a diff output at all
    let out = d.path().join("o4");
    let o = report(d.path(), &out, &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("sample diff"));
}
