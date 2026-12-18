//! `freshbench dev tracks`: the RE tracks of two runs of one tool, base against
//! head. A run that was not the tool's is no claim, cost is shown and never
//! judged, and the page says what it does not compare.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use freshbench::adapters::Usage;
use freshbench::boundaries::{Counts, Row};

const DEADLINE: &str = "the job's time budget is spent";

fn fb(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(args)
        .output()
        .unwrap()
}

/// A boundary row of the tool `t` on binary `binary`.
fn row(
    t: &str,
    binary: &str,
    found: u64,
    start_match: u64,
    exact: u64,
    error: Option<&str>,
    wall: Option<f64>,
) -> Row {
    Row {
        tool: t.into(),
        variant: "as-built".into(),
        project: "p".into(),
        arch: "x86_64".into(),
        compiler: "gcc".into(),
        config: "O2".into(),
        binary: binary.into(),
        stripped_sha256: format!("sha-{binary}"),
        counts: Counts {
            truth: 10,
            truth_project: 10,
            found,
            start_match,
            start_match_project: start_match,
            exact,
            exact_project: exact,
            padded: 0,
            padded_project: 0,
        },
        error: error.map(str::to_string),
        usage: wall.map(|w| Usage {
            wall_s: w,
            cpu_s: w,
            max_rss_mb: 100.0,
        }),
        jobs: 1,
    }
}

/// A sample's work directory holding these boundary rows.
fn work(dir: &Path, name: &str, rows: &[Row]) -> PathBuf {
    let w = dir.join(name);
    let b = w.join("bound").join("t").join("boundaries");
    std::fs::create_dir_all(&b).unwrap();
    let text: String = rows
        .iter()
        .map(|r| serde_json::to_string(r).unwrap() + "\n")
        .collect();
    std::fs::write(b.join("t-as-built.jsonl"), text).unwrap();
    w
}

fn tracks(base: &Path, head: &Path, out: &Path, extra: &[&str]) -> Output {
    let mut a: Vec<&std::ffi::OsStr> = vec![
        "dev".as_ref(),
        "tracks".as_ref(),
        base.as_os_str(),
        head.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ];
    a.extend(extra.iter().map(|s| s.as_ref() as &std::ffi::OsStr));
    fb(&a)
}

fn read(p: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

/// Six binaries: the head lost starts, crashed, was fixed, is the same (and
/// 4x slower), hit the job deadline, and one only the base has.
fn sides(d: &Path) -> (PathBuf, PathBuf) {
    let base = work(
        d,
        "base",
        &[
            row("t", "lost", 10, 9, 8, None, None),
            row("t", "crashed", 10, 9, 8, None, None),
            row("t", "fixed", 0, 0, 0, Some("exit status: 1"), None),
            row("t", "same", 10, 9, 8, None, Some(10.0)),
            row("t", "deadline", 10, 9, 8, None, None),
            row("t", "gone", 10, 9, 8, None, None),
        ],
    );
    let head = work(
        d,
        "head",
        &[
            // 7 right of 8 listed: fewer found and a lower share
            row("t", "lost", 8, 7, 6, None, None),
            row("t", "crashed", 0, 0, 0, Some("exit status: 1"), None),
            row("t", "fixed", 10, 9, 8, None, None),
            row("t", "same", 10, 9, 8, None, Some(40.0)),
            row("t", "deadline", 0, 0, 0, Some(DEADLINE), None),
        ],
    );
    (base, head)
}

fn mode(v: &serde_json::Value) -> &serde_json::Value {
    &v["tools"]["t"]["modes"]["boundaries as-built"]
}

#[test]
fn the_head_is_judged_run_by_run_and_what_was_not_the_tools_is_no_claim() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = sides(d.path());
    let out = d.path().join("out");
    let o = tracks(&base, &head, &out, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v = read(&out.join("re-tracks-delta.json"));
    assert_eq!(v["format"], "freshbench-re-tracks-delta/1");
    assert_eq!(v["sample"], true);
    let m = mode(&v);
    assert_eq!(m["compared"], 5);
    assert_eq!(
        m["only_base"], 1,
        "a run only the base has is never a verdict"
    );
    // the run: crashed regressed, fixed improved, the deadline is no claim
    let run = &m["metrics"]["run"];
    assert_eq!(run["regressed"], 1, "{run}");
    assert_eq!(run["improved"], 1, "{run}");
    assert_eq!(run["unmeasured"], 1, "{run}");
    assert_eq!(run["unchanged"], 2, "{run}");
    // function starts are compared only where both sides ran: lost and same
    let found = &m["metrics"]["starts.found"];
    assert_eq!(found["compared"], 2, "{found}");
}

#[test]
fn starts_are_counts_and_a_lower_share_of_right_starts_is_its_own_verdict() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = sides(d.path());
    let out = d.path().join("out");
    assert!(tracks(&base, &head, &out, &[]).status.success());
    let v = read(&out.join("re-tracks-delta.json"));
    let m = mode(&v);
    // lost: 9 right of 10 listed -> 7 right of 8 listed
    assert_eq!(m["metrics"]["starts.found"]["regressed"], 1);
    assert_eq!(m["metrics"]["starts.precision"]["regressed"], 1);
    assert_eq!(m["metrics"]["starts.exact"]["regressed"], 1);
    let lost = m["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["binary"] == "lost")
        .unwrap();
    assert_eq!(lost["verdict"], "regressed");
    assert_eq!(lost["metrics"]["starts.found"], "regressed");
    assert_eq!(lost["head"]["boundary"]["start_match"], 7);
}

#[test]
fn cost_is_shown_and_never_a_regression() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = sides(d.path());
    let out = d.path().join("out");
    assert!(tracks(&base, &head, &out, &[]).status.success());
    let v = read(&out.join("re-tracks-delta.json"));
    let m = mode(&v);
    let wall = &m["metrics"]["cost.wall"];
    assert_eq!(
        wall["compared"], 1,
        "only the run with a time on both sides"
    );
    assert_eq!(wall["uncertain"], 1);
    assert_eq!(wall["regressed"], 0);
    assert_eq!(wall["improved"], 0);
    // the totals are the sums, so the page can say 4x slower in words
    assert_eq!(m["totals"]["base_wall_s"], 10.0);
    assert_eq!(m["totals"]["head_wall_s"], 40.0);
    let page = std::fs::read_to_string(out.join("tracks.html")).unwrap();
    assert!(page.contains("▲ 4.0× slower"), "{page}");
    assert!(
        !page.contains("class=\"chip bad\">✕ cost"),
        "cost is never bad"
    );
}

#[test]
fn the_page_says_what_it_compares_and_what_it_does_not() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = sides(d.path());
    let out = d.path().join("out");
    assert!(tracks(&base, &head, &out, &[]).status.success());
    let page = std::fs::read_to_string(out.join("tracks.html")).unwrap();
    assert!(page.contains("SAMPLE"));
    assert!(page.contains("no claim"), "{page}");
    assert!(page.contains("never judged"));
    assert!(page.contains("Runs that moved"));
    assert!(page.contains("1 only the base has"));
    assert!(out.join("SAMPLE.json").exists());
}

#[test]
fn the_output_is_deterministic() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = sides(d.path());
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    assert!(tracks(&base, &head, &a, &[]).status.success());
    assert!(tracks(&base, &head, &b, &[]).status.success());
    for f in ["re-tracks-delta.json", "tracks.html"] {
        assert_eq!(
            std::fs::read(a.join(f)).unwrap(),
            std::fs::read(b.join(f)).unwrap()
        );
    }
}

#[test]
fn a_directory_that_is_not_a_work_directory_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let (base, _) = sides(d.path());
    let empty = d.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let out = d.path().join("out");
    let o = tracks(&base, &empty, &out, &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("not a sample's work directory"));
    assert!(!out.exists(), "nothing is written");
    let o = tracks(&d.path().join("missing"), &base, &out, &[]);
    assert!(!o.status.success());
}

#[test]
fn sides_that_share_no_tool_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let (base, _) = sides(d.path());
    let head = work(d.path(), "other", &[row("u", "x", 1, 1, 1, None, None)]);
    let out = d.path().join("out");
    let o = tracks(&base, &head, &out, &[]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("share no tool"));
    // with --tool it names the missing one
    let o = tracks(&base, &head, &out, &["--tool", "t"]);
    assert!(!o.status.success());
    assert!(!out.exists());
}

fn dev_row(f: &str, ged: f64, tool: &str) -> String {
    serde_json::json!({
        "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
        "binary": "b", "function": f, "tool": tool, "outcome": "scored", "scorer": "s",
        "ged": {"value": ged, "exact": true, "source_nodes": 3, "source_edges": 2,
                "output_nodes": 3, "output_edges": 2},
    })
    .to_string()
        + "\n"
}

/// The output directory of a `sample diff` of `tool`.
fn diff_of(d: &Path, tool: &str) -> PathBuf {
    let mk = |name: &str, g: [f64; 2]| {
        let p = d.join(name);
        std::fs::write(&p, dev_row("a", g[0], tool) + &dev_row("b", g[1], tool)).unwrap();
        p
    };
    let (base, head) = (mk("base.jsonl", [0.0, 9.0]), mk("head.jsonl", [80.0, 3.0]));
    let out = d.join("diff");
    let o = fb(&[
        "sample".as_ref(),
        "diff".as_ref(),
        base.as_os_str(),
        head.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ]);
    assert_eq!(o.status.code(), Some(1));
    out
}

fn report(diff: &Path, delta: &Path, out: &Path) -> Output {
    fb(&[
        "dev".as_ref(),
        "report".as_ref(),
        diff.as_os_str(),
        "--tracks".as_ref(),
        delta.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ])
}

#[test]
fn the_dashboard_gets_a_tracks_page_when_a_delta_is_given() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = sides(d.path());
    let tr = d.path().join("tr");
    assert!(tracks(&base, &head, &tr, &["--tool", "t"]).status.success());
    let diff = diff_of(d.path(), "t");
    let dev = d.path().join("dev");
    let o = report(&diff, &tr.join("re-tracks-delta.json"), &dev);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let page = std::fs::read_to_string(dev.join("tracks.html")).unwrap();
    assert!(page.contains("aria-current=page>Tracks"), "{page}");
    assert!(page.contains("Runs that moved"));
    for f in [
        "index.html",
        "metrics.html",
        "functions.html",
        "builds.html",
        "diff.html",
    ] {
        let h = std::fs::read_to_string(dev.join(f)).unwrap();
        assert!(h.contains("href=\"tracks.html\""), "{f} links it");
    }
    // without a delta there is no such page or link
    let plain = d.path().join("plain");
    assert!(fb(&[
        "dev".as_ref(),
        "report".as_ref(),
        diff.as_os_str(),
        "--out".as_ref(),
        plain.as_os_str()
    ])
    .status
    .success());
    assert!(!plain.join("tracks.html").exists());
}

#[test]
fn a_delta_of_another_tool_is_refused_and_nothing_is_written() {
    let d = tempfile::tempdir().unwrap();
    let (base, head) = sides(d.path());
    let tr = d.path().join("tr");
    assert!(tracks(&base, &head, &tr, &["--tool", "t"]).status.success());
    let diff = diff_of(d.path(), "someone-else");
    let dev = d.path().join("dev");
    let o = report(&diff, &tr.join("re-tracks-delta.json"), &dev);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("shows one tool"));
    assert!(!dev.exists());
}
