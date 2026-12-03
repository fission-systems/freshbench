//! The fallback for kills at the memory cap that the call's text does not show,
//! through the real binary: `freshbench reuse-mark-kills`.

use std::process::Command;

fn run(dir: &std::path::Path, jobs: &str, kills: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args([
            "reuse-mark-kills",
            dir.to_str().unwrap(),
            "--jobs",
            jobs,
            "--kills",
            kills,
        ])
        .output()
        .unwrap()
}

#[test]
fn the_binary_marks_a_crashed_binary_only_when_binaries_ran_side_by_side_and_something_was_killed()
{
    let d = tempfile::tempdir().unwrap();
    let found = d.path().join("found");
    std::fs::create_dir_all(&found).unwrap();
    let line = |error: Option<&str>| {
        serde_json::json!({
            "entry": {"key": "k", "parts": {}, "reusable": true},
            "found": [],
            "error": error,
        })
        .to_string()
            + "\n"
    };
    let f = found.join("t-as-built.jsonl");
    std::fs::write(
        &f,
        line(Some("adapter failed: wrapper exited 1")) + &line(None),
    )
    .unwrap();
    let marks = || -> Vec<bool> {
        std::fs::read_to_string(&f)
            .unwrap()
            .lines()
            .map(|l| {
                serde_json::from_str::<serde_json::Value>(l).unwrap()["entry"]["reusable"]
                    .as_bool()
                    .unwrap()
            })
            .collect()
    };
    for (jobs, kills) in [("1", "4"), ("3", "0")] {
        assert!(run(d.path(), jobs, kills).status.success());
        assert_eq!(marks(), [true, true], "jobs {jobs} kills {kills}");
    }
    let o = run(d.path(), "3", "2");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(marks(), [false, true]);
}
