//! A corpus whose `corpus.json` says `"recompile": false` (owner decision
//! M2-D20: a non-C corpus publishes no recompile column at first) is reported
//! with `report --no-recompile`: the page has no recompile column, and a
//! recompile side file among its rows is refused, never ignored
//! (`ci/leaderboard_gate.py::refuse_recompile` is the same rule before
//! publication).

use std::path::Path;
use std::process::{Command, Output};

fn report(root: &Path, out: &Path, no_recompile: bool) -> Output {
    let mut args = vec![
        "report".to_string(),
        root.display().to_string(),
        "--out".into(),
        out.display().to_string(),
    ];
    if no_recompile {
        args.push("--no-recompile".into());
    }
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(&args)
        .output()
        .unwrap()
}

#[test]
fn no_recompile_drops_the_columns_and_refuses_side_files() {
    let d = tempfile::tempdir().unwrap();
    let rows = d.path().join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    std::fs::write(rows.join("a.jsonl"), "").unwrap();

    let with = d.path().join("with");
    let o = report(&rows, &with, false);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let page = std::fs::read_to_string(with.join("index.html")).unwrap();
    assert!(page.contains("<th>recompiles</th><th>byte match</th>"));

    let without = d.path().join("without");
    let o = report(&rows, &without, true);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let page = std::fs::read_to_string(without.join("index.html")).unwrap();
    assert!(!page.contains("<th>recompiles</th>"), "{page}");
    assert!(!page.contains("<th>byte match</th>"), "{page}");

    // a side file beside the rows of such a corpus is refused, even an empty one
    std::fs::write(rows.join("a.recompile.jsonl"), "").unwrap();
    let refused = d.path().join("refused");
    let o = report(&rows, &refused, true);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("recompile side files"), "{err}");
    assert!(!refused.join("index.html").exists());
    // and the corpus with a recompile column takes it as before
    let o = report(&rows, &d.path().join("again"), false);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
