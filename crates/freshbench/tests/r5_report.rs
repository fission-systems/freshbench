//! `report --tracks` writes the RE tool tracks section (`r5.rs`) beside the
//! decompilation pages and leaves those pages as they are. While an R5 run is
//! an `infrastructure_error` (a kill or timeout beside other binaries never
//! rerun alone, the job's deadline) only the tracks section is refused:
//! `report` succeeds, warns, and writes every other page as without
//! `--tracks` (owner decision 2026-12-04).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A rows directory, a `timing.jsonl` and boundary rows for one binary of
/// tool `t`, r2dec's list-mode row (`boundary_error`, run beside `jobs`
/// binaries) and radare2's, the engine's own R5 entry.
fn inputs(d: &Path, boundary_error: Option<&str>, jobs: u32) -> (PathBuf, PathBuf) {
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
            "padded_project": 0, "jobs": jobs,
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
        row("t", boundary_error) + &row("r2dec", None) + &row("radare2", None),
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
    let (rows, art) = inputs(d.path(), None, 1);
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
    // r2dec's list mode is radare2's engine: counted once, under radare2
    assert_eq!(json["engines"]["r2dec"], "radare2");
    assert_eq!(
        json["tools"]["radare2"]["modes"]["boundaries as-built"]["runs"],
        1
    );
    assert!(json["tools"]["r2dec"]["modes"]["boundaries as-built"].is_null());
}

/// A list-mode kill or timeout beside other binaries (no solo rerun in the
/// boundary track yet) and the job's deadline refuse the tracks pages only.
#[test]
fn a_run_not_charged_to_the_tool_refuses_only_the_tracks_pages() {
    for (error, jobs, why) in [
        (
            "adapter failed: x\n[signal: 9 (SIGKILL)]",
            4,
            "kill_beside_others_not_rerun_alone",
        ),
        (
            "timeout after 1800s",
            4,
            "timeout_beside_others_not_rerun_alone",
        ),
        (
            "timeout after 300s: the job's time budget is spent",
            1,
            "job_deadline",
        ),
        // a wrapper that hides its child's death: a crash in a job whose cap killed
        (
            "adapter failed: Segmentation fault\n[exit status: 1]",
            4,
            "crash_in_a_job_with_kills_not_rerun_alone",
        ),
    ] {
        let d = tempfile::tempdir().unwrap();
        let (rows, art) = inputs(d.path(), Some(error), jobs);
        if why.starts_with("crash") {
            std::fs::write(art.join("oom-kills.txt"), "1\n").unwrap();
        }
        let plain = tempfile::tempdir().unwrap();
        let o = report(plain.path(), &rows, &art, &[]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let o = report(d.path(), &rows, &art, &["--tracks"]);
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{err}");
        assert!(
            err.contains("warning: R5: the tracks pages are not written: 1 runs are not charged")
                && err.contains(why),
            "{err}"
        );
        let site = files(&d.path().join("site"));
        assert!(!site.iter().any(|(p, _)| p.contains("tracks")), "{why}");
        assert_eq!(site, files(&plain.path().join("site")), "{why}");
    }
    // the same kill when the binary ran alone is the tool's: the pages are written
    let d = tempfile::tempdir().unwrap();
    let (rows, art) = inputs(
        d.path(),
        Some("adapter failed: x\n[signal: 9 (SIGKILL)]"),
        1,
    );
    let o = report(d.path(), &rows, &art, &["--tracks"]);
    assert!(o.status.success() && !String::from_utf8_lossy(&o.stderr).contains("warning"));
    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(d.path().join("site/tracks/r5.json")).unwrap())
            .unwrap();
    assert_eq!(
        json["tools"]["t"]["modes"]["boundaries as-built"]["statuses"]["oom"],
        1
    );
}

#[test]
fn tracks_need_timing_lines_and_the_all_rows_view() {
    let d = tempfile::tempdir().unwrap();
    let (rows, art) = inputs(d.path(), None, 1);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_freshbench"))
            .arg("report")
            .arg(&rows)
            .arg("--out")
            .arg(d.path().join("site"))
            .args(args)
            .output()
            .unwrap()
    };
    let a = art.to_str().unwrap();
    // without --speed every decompile run would be not_measured
    let o = run(&["--boundaries", a, "--tracks"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("--speed"));
    // a view that drops rows would write an unlinked dedup/tracks/
    let o = run(&["--speed", a, "--matched", "--tracks"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("--matched"));
    assert!(!d.path().join("site").exists());
}
