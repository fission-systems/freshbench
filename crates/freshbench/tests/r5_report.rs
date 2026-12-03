//! `report --tracks` writes the RE tool tracks section (`r5.rs`) beside the
//! decompilation pages and leaves those pages as they are; a table with an R5
//! `infrastructure_error` is refused and nothing is written.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A rows directory, a `timing.jsonl` and boundary rows for one binary of
/// tool `t` (and radare2's list-mode rows, which R5 counts under r2dec's).
fn inputs(d: &Path, boundary_error: Option<&str>) -> (PathBuf, PathBuf) {
    let rows = d.join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    std::fs::write(
        rows.join("t.jsonl"),
        r#"{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"f","tool":"t","outcome":"no_output","failure":"crash","scorer":"s"}
"#,
    )
    .unwrap();
    let art = d.join("art");
    let timing = art.join("results/t/gcc-O0/p/timing.jsonl");
    std::fs::create_dir_all(timing.parent().unwrap()).unwrap();
    std::fs::write(
        &timing,
        r#"{"tool":"t","track":"decompile","project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","functions":1,"calls":1,"failed_calls":1,"jobs":1,"wall_s":2.0,"cpu_s":1.5,"max_rss_mb":10.0}
"#,
    )
    .unwrap();
    let b = art.join("boundaries");
    std::fs::create_dir_all(&b).unwrap();
    let row = |tool: &str, error: Option<&str>| {
        let mut v = serde_json::json!({
            "tool": tool, "variant": "as-built", "project": "p", "arch": "x86_64",
            "compiler": "gcc", "config": "O0", "binary": "b", "stripped_sha256": "00",
            "truth": 4, "truth_project": 4, "found": 3, "start_match": 3,
            "start_match_project": 3, "exact": 0, "exact_project": 0, "padded": 0,
            "padded_project": 0, "jobs": 1,
            "usage": {"wall_s": 1.0, "cpu_s": 0.5, "max_rss_mb": 5.0}
        });
        if let Some(e) = error {
            v["error"] = e.into();
            v["found"] = 0.into();
            v.as_object_mut().unwrap().remove("usage");
        }
        v.to_string() + "\n"
    };
    std::fs::write(
        b.join("rows.jsonl"),
        row("r2dec", boundary_error) + &row("radare2", None),
    )
    .unwrap();
    (rows, art)
}

fn report(d: &Path, rows: &Path, art: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .arg("report")
        .arg(rows)
        .arg("--out")
        .arg(d.join("site"))
        .arg("--speed")
        .arg(art)
        .arg("--boundaries")
        .arg(art)
        .args(["--resamples", "10"])
        .args(extra)
        .output()
        .unwrap()
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
            } else {
                let rel = p.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_tracks_section_is_added_and_the_decompilation_pages_stay_as_they_are() {
    let d = tempfile::tempdir().unwrap();
    let (rows, art) = inputs(d.path(), None);
    let plain = tempfile::tempdir().unwrap();
    let o = report(plain.path(), &rows, &art, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let before = files(&plain.path().join("site"));
    assert!(!before.iter().any(|(p, _)| p.contains("tracks")));

    let o = report(d.path(), &rows, &art, &["--tracks"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let after = files(&d.path().join("site"));
    let (tracks, rest): (Vec<_>, Vec<_>) =
        after.into_iter().partition(|(p, _)| p.contains("tracks"));
    assert_eq!(rest, before, "a decompilation page changed");
    let names: Vec<&str> = tracks.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        names,
        [
            "ko/tracks/index.html",
            "tracks/index.html",
            "tracks/r5.json",
            "zh/tracks/index.html"
        ]
    );
    let json: serde_json::Value = serde_json::from_slice(&tracks[2].1).unwrap();
    assert_eq!(
        json["tools"]["t"]["modes"]["decompile"]["statuses"]["crash"],
        1
    );
    assert_eq!(json["engine_counted_elsewhere"][0], "radare2");
}

#[test]
fn an_infrastructure_error_refuses_the_report_and_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (rows, art) = inputs(
        d.path(),
        Some("timeout after 300s: the job's time budget is spent"),
    );
    let o = report(d.path(), &rows, &art, &["--tracks"]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("R5 refused") && err.contains("job_deadline"),
        "{err}"
    );
    assert!(!d.path().join("site").exists());
    // without --tracks the report is what it always was
    let o = report(d.path(), &rows, &art, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}
