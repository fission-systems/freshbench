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

/// The two rows files and the output directory of their diff: `a` got much
/// worse (and lost its perfect GED), `b` better, `c` is the same.
fn fixture(d: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let base = rows(d, "base.jsonl", &[("a", 0.0), ("b", 9.0), ("c", 4.0)]);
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
    (base, head, out)
}

fn diff_dir(d: &Path) -> PathBuf {
    fixture(d).2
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

    for f in [
        "index.html",
        "metrics.html",
        "functions.html",
        "builds.html",
        "diff.html",
    ] {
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
            ("builds.html", "Builds"),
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
    for f in [
        "index.html",
        "metrics.html",
        "functions.html",
        "builds.html",
        "diff.html",
    ] {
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

fn inspect_args<'a>(b: &'a Path, h: &'a Path) -> Vec<&'a std::ffi::OsStr> {
    vec![
        "--base-rows".as_ref(),
        b.as_os_str(),
        "--head-rows".as_ref(),
        h.as_os_str(),
    ]
}

fn pages(out: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(out.join("fn"))
        .map(|r| {
            r.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn rows_give_each_moved_function_a_page_linked_from_the_lists() {
    let d = tempfile::tempdir().unwrap();
    let (b, h, diff) = fixture(d.path());
    let out = d.path().join("dev");
    let o = report(&diff, &out, &inspect_args(&b, &h));
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));

    // a and b moved, c did not
    let p = pages(&out);
    assert_eq!(p.len(), 2, "{p:?}");
    for f in &p {
        assert!(f.starts_with("f-") && f.ends_with(".html"));
        let html = std::fs::read_to_string(out.join("fn").join(f)).unwrap();
        assert!(
            !html.contains("<script") && !html.contains("http://") && !html.contains("https://")
        );
        // the navigation reaches the dashboard from one directory down
        assert!(
            html.contains("href=\"../index.html\"") && html.contains("href=\"../functions.html\"")
        );
        assert!(html.contains("aria-current=page>Functions"));
        assert!(html.contains("SAMPLE"));
    }
    let functions = std::fs::read_to_string(out.join("functions.html")).unwrap();
    for f in &p {
        assert!(
            functions.contains(&format!("href=\"fn/{f}\"")),
            "{f} is linked"
        );
    }
    let index = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(index.contains("href=\"fn/f-"));

    // the page of `a`: GED 0 -> 80, perfect lost. Its status line is judged
    // even though the delta lists no `status.ged` metric for it
    let a = p
        .iter()
        .map(|f| std::fs::read_to_string(out.join("fn").join(f)).unwrap())
        .find(|h| h.contains("<code>a</code></h1>"))
        .expect("a page for a");
    assert!(a.contains("Regressed"));
    assert!(a.contains("<tr><td>GED</td><td class=mono>0</td><td class=mono>80</td><td><span class=\"chip bad\">✕ worse</span>"), "{a}");
    assert!(a.contains("<tr><td>ged = 0</td><td class=mono>pass</td><td class=mono>fail</td><td><span class=\"chip bad\">✕ worse</span>"), "{a}");
    // nothing was measured but the GED: the other groups say so
    assert!(a.contains("Not measured on either side"), "{a}");
}

#[test]
fn inspect_limits_the_pages_worst_first() {
    let d = tempfile::tempdir().unwrap();
    let (b, h, diff) = fixture(d.path());
    let out = d.path().join("dev");
    let mut args = inspect_args(&b, &h);
    args.push("--inspect".as_ref());
    args.push("1".as_ref());
    assert!(report(&diff, &out, &args).status.success());
    let p = pages(&out);
    assert_eq!(p.len(), 1);
    // the one page is the regressed function's, not the improved one's
    let html = std::fs::read_to_string(out.join("fn").join(&p[0])).unwrap();
    assert!(html.contains("<code>a</code></h1>") && html.contains("Regressed"));
    // the improved function is listed but not linked: one link in all
    let functions = std::fs::read_to_string(out.join("functions.html")).unwrap();
    assert!(functions.contains("<code>b</code>"));
    assert_eq!(functions.matches("<a href=\"fn/f-").count(), 1);
}

#[test]
fn pages_are_deterministic() {
    let d = tempfile::tempdir().unwrap();
    let (b, h, diff) = fixture(d.path());
    let (x, y) = (d.path().join("x"), d.path().join("y"));
    assert!(report(&diff, &x, &inspect_args(&b, &h)).status.success());
    assert!(report(&diff, &y, &inspect_args(&b, &h)).status.success());
    let (px, py) = (pages(&x), pages(&y));
    assert_eq!(px, py);
    for f in px {
        assert_eq!(
            std::fs::read(x.join("fn").join(&f)).unwrap(),
            std::fs::read(y.join("fn").join(&f)).unwrap()
        );
    }
}

#[test]
fn rows_that_are_not_the_diffs_are_refused_and_nothing_is_written() {
    let d = tempfile::tempdir().unwrap();
    let (b, h, diff) = fixture(d.path());

    // another number of rows than the diff was made from
    let short = d.path().join("short.jsonl");
    let text = std::fs::read_to_string(&h).unwrap();
    std::fs::write(
        &short,
        text.lines().take(2).collect::<Vec<_>>().join("\n") + "\n",
    )
    .unwrap();
    let out = d.path().join("o1");
    let o = report(&diff, &out, &inspect_args(&b, &short));
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("not the same files"));
    assert!(!out.exists());

    // the same number of rows of another tool
    let other = d.path().join("other.jsonl");
    std::fs::write(&other, text.replace("\"tool\":\"t\"", "\"tool\":\"u\"")).unwrap();
    let out = d.path().join("o2");
    let o = report(&diff, &out, &inspect_args(&b, &other));
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("another tool"));
    assert!(!out.exists());

    // one side only is a usage error
    let out = d.path().join("o3");
    let o = report(&diff, &out, &["--base-rows".as_ref(), b.as_os_str()]);
    assert!(!o.status.success());
    assert!(!out.exists());
}

#[test]
fn the_metrics_page_splits_the_ged_into_its_size_gap_and_the_rest() {
    let d = tempfile::tempdir().unwrap();
    let (b, h, diff) = fixture(d.path());
    let out = d.path().join("dev");
    assert!(report(&diff, &out, &inspect_args(&b, &h)).status.success());

    // the delta carries the split, so the page needs no extra input
    let m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(diff.join("metric-delta.json")).unwrap()).unwrap();
    let cfg = &m["breakdown"]["cfg"];
    assert_eq!(cfg["common"], 3);
    // sizes are equal in the fixture: the whole GED is beyond the size gap
    assert_eq!(cfg["base"]["node_gap_total"], 0.0);
    assert_eq!(cfg["head"]["beyond_total"], cfg["head"]["ged"]);
    // the parts add up to the GED on both sides
    for side in ["base", "head"] {
        let s = &cfg[side];
        let sum = s["node_gap_total"].as_f64().unwrap()
            + s["edge_gap_total"].as_f64().unwrap()
            + s["beyond_total"].as_f64().unwrap();
        assert_eq!(sum, s["ged"].as_f64().unwrap(), "{side}");
    }

    let html = std::fs::read_to_string(out.join("metrics.html")).unwrap();
    assert!(html.contains("Where the CFG GED comes from"), "{html}");
    assert!(html.contains("beyond the size gap") && html.contains("By source size"));
    // a Joern GED nobody scored has no card of its own
    assert!(!html.contains("Where the Joern GED comes from"));
    // every table carries its column names for the phone layout
    assert!(html.contains("data-l=\"Base\""));

    // and the function page says it too
    let p = pages(&out);
    let a = p
        .iter()
        .map(|f| std::fs::read_to_string(out.join("fn").join(f)).unwrap())
        .find(|h| h.contains("<code>a</code></h1>"))
        .unwrap();
    assert!(
        a.contains("<tr><td>size gap</td><td class=mono>same size</td>"),
        "{a}"
    );
    assert!(
        a.contains("<tr><td>beyond the size gap</td><td class=mono>0</td><td class=mono>80</td>"),
        "{a}"
    );
}

#[test]
fn a_delta_from_before_the_split_still_renders_without_it() {
    let d = tempfile::tempdir().unwrap();
    let diff = diff_dir(d.path());
    let path = diff.join("metric-delta.json");
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    m.as_object_mut().unwrap().remove("breakdown").unwrap();
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
    let out = d.path().join("dev");
    let o = report(&diff, &out, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let html = std::fs::read_to_string(out.join("metrics.html")).unwrap();
    assert!(!html.contains("Where the CFG GED comes from"));
}

/// One row of the build `arch`/`compiler`/`config`.
fn build_row(f: &str, build: (&str, &str, &str), ged: f64) -> String {
    serde_json::json!({
        "project": "p", "arch": build.0, "compiler": build.1, "config": build.2,
        "binary": "b", "function": f, "tool": "t", "outcome": "scored", "scorer": "s",
        "ged": {"value": ged, "exact": true, "source_nodes": 3, "source_edges": 2,
                "output_nodes": 3, "output_edges": 2},
    })
    .to_string()
        + "\n"
}

/// Three builds: `gcc -O2` where a function got worse, `gcc -Os` where one got
/// better, and `aarch64 clang -O0` where nothing moved.
fn builds_diff(d: &Path) -> PathBuf {
    let gcc_o2 = ("x86_64", "gcc", "O2");
    let gcc_os = ("x86_64", "gcc", "Os");
    let arm = ("aarch64", "clang", "O0");
    let mk = |name: &str, g: [f64; 4]| {
        let p = d.join(name);
        let body: String = [
            ("a", gcc_o2, g[0]),
            ("b", gcc_o2, g[1]),
            ("c", gcc_os, g[2]),
            ("d", arm, g[3]),
        ]
        .iter()
        .map(|(f, b, x)| build_row(f, *b, *x))
        .collect();
        std::fs::write(&p, body).unwrap();
        p
    };
    let base = mk("base.jsonl", [0.0, 5.0, 9.0, 4.0]);
    let head = mk("head.jsonl", [80.0, 5.0, 3.0, 4.0]);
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
fn the_builds_page_says_which_build_got_worse_and_which_got_better() {
    let d = tempfile::tempdir().unwrap();
    let diff = builds_diff(d.path());
    let out = d.path().join("dev");
    let o = report(&diff, &out, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let html = std::fs::read_to_string(out.join("builds.html")).unwrap();

    // the grid: one line per arch and compiler, one column per level, in order
    assert!(html.contains("Which builds got worse"));
    assert!(
        html.contains("<b class=\"bad\">1</b> of 3 builds"),
        "{html}"
    );
    assert!(
        html.contains("<b class=\"good\">1</b> only got better"),
        "{html}"
    );
    let (o2, os) = (
        html.find("<th scope=col>O2</th>"),
        html.find("<th scope=col>Os</th>"),
    );
    assert!(o2.is_some() && o2 < os, "O2 comes before Os");
    // the regression keeps its own shading although the build has a better function too
    assert!(html.contains("class=\"c bad\"") && html.contains("class=\"c good\""));
    assert!(html.contains("✕ 1") && html.contains("✓ 1"), "{html}");
    // a line of the grid with no such build says so
    assert!(html.contains("class=\"c none\""), "{html}");
    // the GED map points the right way, and the table carries the numbers
    assert!(
        html.contains("▲ +40.0") && html.contains("▼ −6.0"),
        "{html}"
    );
    assert!(html.contains("<code>aarch64-clang-O0</code>"));
    assert!(!html.contains("<script"));
}

#[test]
fn the_builds_of_the_delta_add_up_to_its_summary() {
    let d = tempfile::tempdir().unwrap();
    let diff = builds_diff(d.path());
    let m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(diff.join("metric-delta.json")).unwrap()).unwrap();
    let cells = m["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 3);
    let sum = |k: &str| cells.iter().map(|c| c[k].as_u64().unwrap()).sum::<u64>();
    let s = &m["summary"];
    assert_eq!(sum("rows"), s["rows"].as_u64().unwrap());
    assert_eq!(sum("regressed"), s["functions_regressed"].as_u64().unwrap());
    assert_eq!(
        sum("improved"),
        s["functions_improved_only"].as_u64().unwrap()
    );
    assert_eq!(sum("unchanged"), s["functions_unchanged"].as_u64().unwrap());
    // sorted by arch, compiler, config: the order of the file does not move
    let names: Vec<String> = cells
        .iter()
        .map(|c| format!("{}/{}/{}", c["arch"], c["compiler"], c["config"]))
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
}

#[test]
fn a_delta_from_before_the_builds_still_renders_and_says_why_the_page_is_bare() {
    let d = tempfile::tempdir().unwrap();
    let diff = diff_dir(d.path());
    let path = diff.join("metric-delta.json");
    let mut m: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    m.as_object_mut().unwrap().remove("cells").unwrap();
    std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
    let out = d.path().join("dev");
    let o = report(&diff, &out, &[]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let html = std::fs::read_to_string(out.join("builds.html")).unwrap();
    assert!(html.contains("no per-build counts"), "{html}");
    assert!(!html.contains("<table class=hm"));
}
