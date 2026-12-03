//! A run that carries other tools' results over from an earlier sweep is an
//! internal comparison. The real `freshbench` binary refuses it wherever the
//! published report could read it, and prints it only as text for maintainers
//! (`ci/leaderboard_gate.py::refuse_internal` is the same rule before
//! publication).

use std::path::Path;
use std::process::{Command, Output};

fn fb(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(args)
        .output()
        .unwrap()
}

fn report(root: &Path, out: &Path) -> Output {
    fb(&[
        "report",
        root.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ])
}

const NEVER: &str = "never part of the published report";

fn run_dir(d: &Path) -> std::path::PathBuf {
    let run = d.join("internal-run");
    let rows = run.join("dl").join("eval-a").join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    std::fs::write(rows.join("t.jsonl"), "").unwrap();
    run
}

#[test]
fn the_report_refuses_the_marker_beside_above_and_below_its_input() {
    for place in ["beside", "parent", "grandparent", "below"] {
        let d = tempfile::tempdir().unwrap();
        let run = run_dir(d.path());
        let rows = run.join("dl/eval-a/rows");
        let (marker_dir, input) = match place {
            "beside" => (rows.clone(), rows.clone()),
            "parent" => (run.join("dl/eval-a"), rows.clone()),
            "grandparent" => (run.join("dl"), rows.clone()),
            _ => (rows.clone(), run.clone()),
        };
        std::fs::write(marker_dir.join("INTERNAL.json"), r#"{"internal":true}"#).unwrap();
        let out = d.path().join("site");
        let o = report(&input, &out);
        assert!(
            !o.status.success(),
            "{place}: the report took an internal run"
        );
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(err.contains(NEVER), "{place}: {err}");
        assert!(
            !out.join("index.html").exists(),
            "{place}: something was rendered"
        );
    }
}

#[test]
fn the_report_refuses_a_provenance_flag_and_every_other_published_reader_does_too() {
    let d = tempfile::tempdir().unwrap();
    let run = run_dir(d.path());
    let art = run.join("dl/eval-a");
    std::fs::write(
        art.join("provenance.json"),
        r#"{"tool":"a","internal":true}"#,
    )
    .unwrap();
    let o = report(&art.join("rows"), &d.path().join("site"));
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains(NEVER));
    // the boundary and speed inputs of the report
    let clean = d.path().join("clean");
    std::fs::create_dir_all(clean.join("rows")).unwrap();
    for flag in ["--boundaries", "--speed"] {
        let o = fb(&[
            "report",
            clean.join("rows").to_str().unwrap(),
            flag,
            art.to_str().unwrap(),
            "--out",
            d.path().join("site").to_str().unwrap(),
        ]);
        assert!(!o.status.success(), "{flag}");
        assert!(String::from_utf8_lossy(&o.stderr).contains(NEVER), "{flag}");
    }
    // provenance meta (the first step of the collection) and speed
    let o = fb(&[
        "provenance",
        "meta",
        run.to_str().unwrap(),
        "--corpus",
        "c",
        "--out",
        d.path().join("m.json").to_str().unwrap(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains(NEVER));
    let o = fb(&["speed", run.to_str().unwrap()]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains(NEVER));
}

#[test]
fn a_provenance_without_the_flag_is_not_refused() {
    let d = tempfile::tempdir().unwrap();
    let run = run_dir(d.path());
    std::fs::write(
        run.join("dl/eval-a/provenance.json"),
        r#"{"tool":"a","internal":false}"#,
    )
    .unwrap();
    let o = report(&run.join("dl/eval-a/rows"), &d.path().join("site"));
    assert!(!String::from_utf8_lossy(&o.stderr).contains(NEVER));
}

#[test]
fn compare_prints_text_and_writes_no_site() {
    let d = tempfile::tempdir().unwrap();
    let run = d.path().join("run");
    let rows = run.join("dl/eval-a/rows");
    std::fs::create_dir_all(&rows).unwrap();
    std::fs::write(
        rows.join("t.jsonl"),
        r#"{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"f","tool":"other","outcome":"no_output","scorer":"s","failure":"timeout"}
"#,
    )
    .unwrap();
    std::fs::write(
        run.join("INTERNAL.json"),
        r#"{"internal":true,"fresh_tool":"fission","carried_from":["9"]}"#,
    )
    .unwrap();
    let o = fb(&["internal", "compare", run.to_str().unwrap()]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = String::from_utf8_lossy(&o.stdout);
    assert!(
        text.starts_with("INTERNAL COMPARISON - not a ranking"),
        "{text}"
    );
    assert!(text.contains("| other | carried |"), "{text}");
    assert!(!run.join("index.html").exists());
}

/// The evaluate jobs of an internal run record it themselves: the artifact the
/// job uploads says `internal: true` and its sweep, before anything is
/// assembled, so no later mix of runs can hide it.
#[test]
fn a_job_of_an_internal_run_writes_a_provenance_the_report_refuses() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("pins.env"), "V=1\n").unwrap();
    std::fs::write(
        d.path().join("tools.json"),
        r#"{"ghidra":{"repo":"r/r","version":"ghidra {V}"}}"#,
    )
    .unwrap();
    let write = |name: &str, extra: &[&str]| {
        let art = d.path().join(name);
        std::fs::create_dir_all(art.join("rows")).unwrap();
        std::fs::write(art.join("rows/ghidra.jsonl"), "").unwrap();
        let mut args = vec![
            "provenance",
            "write",
            "--pins",
            "pins.env",
            "--registry",
            "tools.json",
            "--tool",
            "ghidra",
            "--freshbench-commit",
            "c",
            "--qualify-run",
            "1",
            "--evaluate-run",
            "2",
            "--arch",
            "x86_64",
            "--project",
            "p",
            "--sweep",
            "abc-9",
        ];
        args.extend_from_slice(extra);
        let out = art.join("provenance.json");
        args.extend(["--out", out.to_str().unwrap()]);
        let o = Command::new(env!("CARGO_BIN_EXE_freshbench"))
            .current_dir(d.path())
            .args(&args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        art
    };
    let plain = write("plain", &[]);
    let internal = write("internal", &["--internal"]);
    let doc = |p: &Path| -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(p.join("provenance.json")).unwrap()).unwrap()
    };
    assert_eq!(doc(&plain)["sweep"], "abc-9");
    assert!(doc(&plain).get("internal").is_none());
    assert_eq!(doc(&internal)["internal"], true);
    let site = d.path().join("site");
    let o = report(&internal.join("rows"), &site);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains(NEVER));
    let o = report(&plain.join("rows"), &site);
    assert!(!String::from_utf8_lossy(&o.stderr).contains(NEVER));
}
