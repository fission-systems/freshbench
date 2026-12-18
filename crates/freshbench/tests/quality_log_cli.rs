//! `freshbench dev log`: a record of a tool's rows per commit, and the page
//! that shows how each metric moved. Nothing is netted across metrics, a
//! scorer change is a break, and a bad input leaves the log as it was.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn row(f: &str, ged: Option<f64>, tool: &str, scorer: &str) -> String {
    let mut v = serde_json::json!({
        "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
        "binary": "b", "function": f, "tool": tool,
        "outcome": if ged.is_some() { "scored" } else { "no_output" },
        "scorer": scorer,
    });
    if let Some(g) = ged {
        v["ged"] = serde_json::json!({"value": g, "exact": true, "source_nodes": 3,
            "source_edges": 2, "output_nodes": 3, "output_edges": 2});
    }
    v.to_string() + "\n"
}

/// A rows file: function name and GED (None: no output).
fn rows(dir: &Path, name: &str, tool: &str, scorer: &str, r: &[(&str, Option<f64>)]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(
        &p,
        r.iter()
            .map(|(f, g)| row(f, *g, tool, scorer))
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

fn add(log: &Path, rows: &Path, commit: &str) -> Output {
    fb(&[
        "dev".as_ref(),
        "log".as_ref(),
        "add".as_ref(),
        log.as_os_str(),
        rows.as_os_str(),
        "--commit".as_ref(),
        commit.as_ref(),
    ])
}

fn render(log: &Path, out: &Path) -> Output {
    fb(&[
        "dev".as_ref(),
        "log".as_ref(),
        "render".as_ref(),
        log.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ])
}

const FNS: [&str; 4] = ["a", "b", "c", "d"];

/// Three commits of one tool: GED gets worse, then one function is perfect
/// again while another is lost.
fn three(d: &Path) -> PathBuf {
    let log = d.join("log.json");
    let mk = |n: &str, g: [Option<f64>; 4]| {
        rows(
            d,
            n,
            "t",
            "s",
            &FNS.iter().copied().zip(g).collect::<Vec<_>>(),
        )
    };
    let c1 = mk("c1.jsonl", [Some(0.0), Some(4.0), Some(4.0), Some(4.0)]);
    let c2 = mk("c2.jsonl", [Some(0.0), Some(6.0), Some(6.0), Some(6.0)]);
    let c3 = mk("c3.jsonl", [Some(0.0), Some(0.0), Some(6.0), None]);
    for (r, c) in [
        (&c1, "aaaaaaaaaaaa"),
        (&c2, "bbbbbbbbbbbb"),
        (&c3, "cccccccccccc"),
    ] {
        let o = add(&log, r, c);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    log
}

fn read(p: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

#[test]
fn a_record_holds_the_metric_vector_of_the_rows_in_the_order_of_add() {
    let d = tempfile::tempdir().unwrap();
    let log = three(d.path());
    let l = read(&log);
    assert_eq!(l["format"], "freshbench-quality-log/1");
    assert_eq!(l["sample"], true);
    assert_eq!(l["tool"], "t");
    let r = l["records"].as_array().unwrap();
    let commits: Vec<&str> = r.iter().map(|x| x["commit"].as_str().unwrap()).collect();
    assert_eq!(commits, ["aaaaaaaaaaaa", "bbbbbbbbbbbb", "cccccccccccc"]);
    assert_eq!(r[0]["label"], "aaaaaaaaaa", "the short commit is the label");
    // 4 rows, GED 0, 4, 4, 4: mean 3, one perfect row of four
    let v = &r[0]["values"];
    assert_eq!(v["mean_ged"], 3.0);
    assert_eq!(v["pass.ged"], 0.25);
    assert_eq!(v["coverage"], 1.0);
    // the third commit lost a function: 3 of 4 scored, and other rows were scored
    assert_eq!(r[2]["scored"], 3);
    assert_eq!(r[2]["values"]["coverage"], 0.75);
    assert_ne!(r[1]["scored_id"], r[2]["scored_id"]);
    assert_eq!(
        r[1]["rows_id"], r[2]["rows_id"],
        "the same rows were asked for"
    );
    // no recovery truth in these rows: nothing to measure, not a zero
    assert!(v["recall.calls"].is_null());
}

#[test]
fn the_page_names_what_a_commit_made_worse_and_better_apart() {
    let d = tempfile::tempdir().unwrap();
    let log = three(d.path());
    let out = d.path().join("out");
    let o = render(&log, &out);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let h = std::fs::read_to_string(out.join("commits.html")).unwrap();
    assert!(!h.contains("<script") && !h.contains("http://") && !h.contains("https://"));
    assert!(h.contains("SAMPLE") && out.join("SAMPLE.json").is_file());
    // bbbb made the mean GED worse; cccc made the perfect-row rate better and
    // the coverage worse: both are said, none is netted. cccc also scored other
    // rows, so its GED means are not judged: dropping a bad function from the
    // scored set would have made the mean look better.
    assert!(h.contains("Drift since <code>aaaaaaaaaa</code>"), "{h}");
    assert!(h.contains("✕ 2</b> <span class=flat>Mean GED"), "{h}");
    assert!(h.contains("✕ 1</b> <span class=flat>Rows scored"), "{h}");
    assert!(
        h.contains("✓ 2</b> <span class=flat>Perfect CFG (GED 0), Strict pass</span>"),
        "{h}"
    );
    assert!(h.contains("the GED means are not compared"), "{h}");
    assert!(h.contains("does not make up for"), "{h}");
    // the commit whose scored rows differ is marked, and the point is hollow
    assert!(h.contains("other rows were scored"), "{h}");
    assert!(h.contains("pt hollow"), "{h}");
    assert!(h.contains("not compared"), "{h}");
}

#[test]
fn a_scorer_change_is_a_break_and_nothing_is_compared_across_it() {
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("log.json");
    let f = |scorer: &str, g: f64, name: &str| {
        rows(
            d.path(),
            name,
            "t",
            scorer,
            &[("a", Some(g)), ("b", Some(g))],
        )
    };
    for (r, c) in [
        (f("s1", 1.0, "1.jsonl"), "c1"),
        (f("s2", 9.0, "2.jsonl"), "c2"),
        (f("s2", 8.0, "3.jsonl"), "c3"),
    ] {
        assert!(add(&log, &r, c).status.success());
    }
    let out = d.path().join("out");
    assert!(render(&log, &out).status.success());
    let h = std::fs::read_to_string(out.join("commits.html")).unwrap();
    // the drift starts at c2, so 9 -> 8 is better, and 1 -> 9 is not a step
    assert!(h.contains("Drift since <code>c2</code>"), "{h}");
    assert!(h.contains("▼ −1 better"), "{h}");
    assert!(h.contains("scorer or rows changed"), "{h}");
    assert!(h.contains("class=brk"), "{h}");
    assert!(
        !h.contains("▲ +8"),
        "no change is judged across the break: {h}"
    );
}

#[test]
fn bad_input_is_refused_and_leaves_the_log_as_it_was() {
    let d = tempfile::tempdir().unwrap();
    let log = three(d.path());
    let before = std::fs::read(&log).unwrap();
    let ok = rows(d.path(), "ok.jsonl", "t", "s", &[("a", Some(1.0))]);
    // a commit twice
    let o = add(&log, &ok, "aaaaaaaaaaaa");
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("already has commit"));
    // another tool
    let other = rows(d.path(), "u.jsonl", "u", "s", &[("a", Some(1.0))]);
    let o = add(&log, &other, "dddd");
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("one log holds one tool"));
    // a commit that is not a name
    let o = add(&log, &ok, "not a name");
    assert!(!o.status.success());
    // two scorers in one rows file
    let p = d.path().join("mixed.jsonl");
    std::fs::write(
        &p,
        row("a", Some(1.0), "t", "s") + &row("b", Some(1.0), "t", "other"),
    )
    .unwrap();
    assert!(!add(&log, &p, "eeee").status.success());
    assert_eq!(std::fs::read(&log).unwrap(), before, "the log is unchanged");
}

#[test]
fn render_is_deterministic() {
    let d = tempfile::tempdir().unwrap();
    let log = three(d.path());
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    assert!(render(&log, &a).status.success());
    assert!(render(&log, &b).status.success());
    assert_eq!(
        std::fs::read(a.join("commits.html")).unwrap(),
        std::fs::read(b.join("commits.html")).unwrap()
    );
}

/// The two rows files and the output directory of a `sample diff` of tool `t`.
fn diff_of(d: &Path, tool: &str) -> PathBuf {
    let base = rows(
        d,
        "base.jsonl",
        tool,
        "s",
        &[("a", Some(0.0)), ("b", Some(9.0))],
    );
    let head = rows(
        d,
        "head.jsonl",
        tool,
        "s",
        &[("a", Some(80.0)), ("b", Some(3.0))],
    );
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

#[test]
fn the_dashboard_gets_a_commits_page_when_a_log_is_given() {
    let d = tempfile::tempdir().unwrap();
    let log = three(d.path());
    let diff = diff_of(d.path(), "t");
    let dev = d.path().join("dev");
    let run = |out: &Path| {
        fb(&[
            "dev".as_ref(),
            "report".as_ref(),
            diff.as_os_str(),
            "--commits".as_ref(),
            log.as_os_str(),
            "--out".as_ref(),
            out.as_os_str(),
        ])
    };
    let o = run(&dev);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let commits = std::fs::read_to_string(dev.join("commits.html")).unwrap();
    assert!(commits.contains("aria-current=page>Commits"), "{commits}");
    assert!(commits.contains("Drift since"), "{commits}");
    // every page links to it
    for f in [
        "index.html",
        "metrics.html",
        "functions.html",
        "builds.html",
        "diff.html",
    ] {
        let h = std::fs::read_to_string(dev.join(f)).unwrap();
        assert!(
            h.contains("href=\"commits.html\""),
            "{f} links the commits page"
        );
    }
    // and without a log there is no such page or link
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
    assert!(!plain.join("commits.html").exists());
    assert!(!std::fs::read_to_string(plain.join("index.html"))
        .unwrap()
        .contains("commits.html"));
}

#[test]
fn a_log_of_another_tool_is_refused_and_nothing_is_written() {
    let d = tempfile::tempdir().unwrap();
    let log = three(d.path());
    let diff = diff_of(d.path(), "other");
    let dev = d.path().join("dev");
    let o = fb(&[
        "dev".as_ref(),
        "report".as_ref(),
        diff.as_os_str(),
        "--commits".as_ref(),
        log.as_os_str(),
        "--out".as_ref(),
        dev.as_os_str(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("shows one tool"));
    assert!(!dev.exists(), "nothing is written");
}
