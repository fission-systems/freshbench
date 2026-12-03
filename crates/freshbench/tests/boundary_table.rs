//! A tool that opts out of the boundary table (`"boundaries": false` in
//! `ci/tools.json`: radare2 core, an engine r2dec's rows already count) runs the
//! boundary job to export its tracks, and its rows are never published: not
//! with `--tools`, and not without it.

use std::path::Path;
use std::process::Command;

use freshbench::boundaries::{Counts, Row};

fn row(tool: &str) -> Row {
    Row {
        tool: tool.into(),
        variant: "as-built".into(),
        project: "p".into(),
        arch: "x86_64".into(),
        compiler: "gcc".into(),
        config: "O0".into(),
        binary: "b".into(),
        stripped_sha256: "00".into(),
        counts: Counts {
            truth: 4,
            start_match: 3,
            ..Counts::default()
        },
        error: None,
        usage: None,
        jobs: 1,
    }
}

fn site(d: &Path, extra: &[&str]) -> String {
    let rows = d.join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    let b = d.join("boundaries");
    std::fs::create_dir_all(&b).unwrap();
    let lines: String = ["radare2", "r2dec", "notatool"]
        .iter()
        .map(|t| serde_json::to_string(&row(t)).unwrap() + "\n")
        .collect();
    std::fs::write(b.join("rows.jsonl"), lines).unwrap();
    let out = d.join("site");
    let o = Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .arg("report")
        .arg(&rows)
        .arg("--out")
        .arg(&out)
        .arg("--boundaries")
        .arg(&b)
        .args(extra)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut all = String::new();
    for e in std::fs::read_dir(&out).unwrap() {
        let p = e.unwrap().path();
        if let Ok(t) = std::fs::read_to_string(&p) {
            all.push_str(&t);
        }
    }
    all
}

/// The page and the summary name a tool in a table cell or as a `tool` key; the
/// note that says why it is left out may name it in prose.
fn not_in_the_table(text: &str) {
    for shape in ["radare2</", "\"radare2\":", "\"tool\":\"radare2\""] {
        assert!(!text.contains(shape), "radare2 is published ({shape})");
    }
}

#[test]
fn an_opted_out_engine_is_not_in_the_boundary_table_without_tools() {
    let d = tempfile::tempdir().unwrap();
    let text = site(d.path(), &[]);
    assert!(text.contains("r2dec"), "the engine's other entry is there");
    not_in_the_table(&text);
}

#[test]
fn an_opted_out_engine_is_not_in_the_boundary_table_with_tools() {
    let d = tempfile::tempdir().unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let last = d.path().join("last.json");
    std::fs::write(
        &last,
        r#"{"radare2":"2026-11-20","r2dec":"2026-11-20","notatool":"2026-11-20"}"#,
    )
    .unwrap();
    let text = site(
        d.path(),
        &[
            "--tools",
            repo.join("ci/tools.json").to_str().unwrap(),
            "--last-commits",
            last.to_str().unwrap(),
            "--now",
            "2026-12-03",
        ],
    );
    assert!(text.contains("r2dec"));
    not_in_the_table(&text);
}

/// `boundaries` takes an earlier job's listing through `reuse::replay`, which
/// reads the stored raw output with today's reader; a record kept as it was
/// parsed would freeze the reader's mistakes into every reuse
/// (`reuse::tests::a_reused_listing_is_read_by_the_reader_of_the_day`).
#[test]
fn the_boundary_command_reuses_listings_through_replay() {
    let main = include_str!("../src/main.rs");
    assert!(main.contains("reuse::replay(p, source.get(&reuse::key(p))?)"));
    assert!(
        !main.contains("h.export.clone()"),
        "a stored export is used as it was parsed"
    );
}
