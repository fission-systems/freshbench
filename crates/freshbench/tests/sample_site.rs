//! The sample section is separate from the leaderboard: the official `report`
//! command refuses sample-set data, so sample rows cannot be rendered in, ranked
//! in or counted by the official table. (`ci/leaderboard_gate.py` refuses the
//! same data before publication; this is the same rule at the report itself.)

use std::process::Command;

fn report(root: &std::path::Path, out: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .arg("report")
        .arg(root)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap()
}

#[test]
fn the_official_report_refuses_rows_of_a_sample_run() {
    let d = tempfile::tempdir().unwrap();
    // what `freshbench sample run` leaves: rows/ next to a SAMPLE.json marker
    let work = d.path().join("sample-run");
    let rows = work.join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    std::fs::write(rows.join("fission.jsonl"), "").unwrap();
    std::fs::write(work.join("SAMPLE.json"), r#"{"sample":true}"#).unwrap();
    let out = d.path().join("site");
    let o = report(&rows, &out);
    assert!(!o.status.success(), "the official report took sample rows");
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("sample-set results are never part of the official report"),
        "{err}"
    );
    // nothing was rendered
    assert!(!out.join("index.html").exists());
}

#[test]
fn the_official_report_refuses_the_downloaded_sample_section_too() {
    let d = tempfile::tempdir().unwrap();
    // the section as the workflow publishes it: SAMPLE.json and results.json beside index.html
    let section = d.path().join("sample-site");
    std::fs::create_dir_all(&section).unwrap();
    std::fs::write(section.join("SAMPLE.json"), r#"{"sample":true}"#).unwrap();
    let o = report(&section, &d.path().join("site"));
    assert!(!o.status.success());
}

#[test]
fn a_directory_of_official_rows_is_not_refused() {
    let d = tempfile::tempdir().unwrap();
    let rows = d.path().join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    // an empty official table renders (the refusal is about sample data only)
    let o = report(&rows, &d.path().join("site"));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!err.contains("never part of the official report"), "{err}");
}
