//! The rotating sample (L3) and the holdout (L4): what the commands refuse and
//! what they check. The draws themselves are tested on a synthetic corpus in
//! `sample.rs`; these tests use the committed pinned sample, split by project
//! into two samples that share nothing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use freshbench::sample::{Header, Sample};
use freshbench::sample_rotation::{commit_to, commitment_of, Derivation, Excluded};

fn fb(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(args)
        .output()
        .unwrap()
}

fn corpus(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/m1")
        .join(name)
}

fn pinned_text() -> String {
    std::fs::read_to_string(corpus("sample.jsonl")).unwrap()
}

/// The rows of `parent` of the projects `keep`, as a sample file with its
/// counts recomputed (the header is the parent's otherwise).
fn of_projects(parent: &Sample, keep: &BTreeSet<&str>, derivation: Option<Derivation>) -> Sample {
    let rows: Vec<_> = parent
        .rows
        .iter()
        .filter(|r| keep.contains(r.project.as_str()))
        .cloned()
        .collect();
    let header = Header {
        rows: rows.len(),
        binaries: rows
            .iter()
            .map(|r| (r.build(), &r.project, &r.binary))
            .collect::<BTreeSet<_>>()
            .len(),
        builds: rows
            .iter()
            .map(|r| r.build())
            .collect::<BTreeSet<_>>()
            .len(),
        projects: keep.len(),
        distinct_functions: rows
            .iter()
            .map(|r| (&r.project, &r.source, &r.function))
            .collect::<BTreeSet<_>>()
            .len(),
        derivation,
        ..parent.header.clone()
    };
    let s = Sample { header, rows };
    s.validate().unwrap();
    s
}

fn projects(parent: &Sample) -> Vec<String> {
    parent
        .rows
        .iter()
        .map(|r| r.project.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn write(dir: &Path, name: &str, s: &Sample) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, s.render().unwrap()).unwrap();
    p
}

fn salt() -> String {
    "s".repeat(32)
}

/// A holdout file, by hand: the half of the projects, with a derivation that
/// names the other half as what it is apart from.
fn holdout_of(parent: &Sample, text: &str) -> Sample {
    let all = projects(parent);
    let half: BTreeSet<&str> = all.iter().take(all.len() / 2).map(String::as_str).collect();
    of_projects(
        parent,
        &half,
        Some(Derivation {
            kind: "holdout".into(),
            period: None,
            commitment: Some(commit_to(&salt())),
            disjoint_from: vec![Excluded {
                name: "sample.jsonl".into(),
                sha256: freshbench::manifest::sha256_bytes(text.as_bytes()),
                rows: parent.rows.len(),
                binaries: parent.header.binaries,
            }],
            builds_left_out: vec![],
        }),
    )
}

#[test]
fn the_pinned_sample_still_renders_byte_for_byte() {
    // the optional `derivation` header field must not change the pinned file
    let text = pinned_text();
    let s = Sample::parse(&text).unwrap();
    assert!(s.header.derivation.is_none());
    assert_eq!(s.render().unwrap(), text);
}

#[test]
fn overlap_passes_for_samples_that_share_nothing_and_fails_for_a_subset() {
    let d = tempfile::tempdir().unwrap();
    let parent = Sample::parse(&pinned_text()).unwrap();
    let all = projects(&parent);
    let (a, b): (BTreeSet<&str>, BTreeSet<&str>) = (
        all.iter().take(9).map(String::as_str).collect(),
        all.iter().skip(9).map(String::as_str).collect(),
    );
    let fa = write(d.path(), "a.jsonl", &of_projects(&parent, &a, None));
    let fb_ = write(d.path(), "b.jsonl", &of_projects(&parent, &b, None));
    let o = fb(&[
        "sample".as_ref(),
        "overlap".as_ref(),
        fa.as_os_str(),
        fb_.as_os_str(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(String::from_utf8_lossy(&o.stdout).contains("0 binaries and 0 functions in both"));
    // the committed micro tier is a subset of the pinned sample
    let o = fb(&[
        "sample".as_ref(),
        "overlap".as_ref(),
        corpus("sample.jsonl").as_os_str(),
        corpus("sample-micro.jsonl").as_os_str(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("binaries"));
    assert!(String::from_utf8_lossy(&o.stderr).contains("not disjoint"));
}

#[test]
fn a_holdout_is_refused_by_sample_run_without_release_check_and_marked_with_it() {
    let d = tempfile::tempdir().unwrap();
    let text = pinned_text();
    let parent = Sample::parse(&text).unwrap();
    let h = write(d.path(), "holdout.jsonl", &holdout_of(&parent, &text));
    let work = d.path().join("work");
    let no_corpus = d.path().join("no-corpus");
    let run = |extra: &[&str]| {
        let mut a: Vec<&std::ffi::OsStr> = vec![
            "sample".as_ref(),
            "run".as_ref(),
            no_corpus.as_os_str(),
            "--sample".as_ref(),
            h.as_os_str(),
            "--work".as_ref(),
            work.as_os_str(),
            "--tool".as_ref(),
            "t".as_ref(),
        ];
        a.extend(extra.iter().map(|s| s.as_ref() as &std::ffi::OsStr));
        fb(&a)
    };
    let o = run(&[]);
    assert!(!o.status.success());
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        err.contains("holdout") && err.contains("--release-check"),
        "{err}"
    );
    assert!(!work.exists(), "nothing is written before the refusal");
    // with the flag it goes on (and fails here, there being no corpus), and the
    // directory is marked before anything else is written
    let o = run(&["--release-check"]);
    assert!(!o.status.success());
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(work.join("SAMPLE.json")).unwrap()).unwrap();
    assert_eq!(marker["holdout"], true);
}

fn rows_line(f: &str, ged: f64) -> String {
    serde_json::json!({
        "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
        "binary": "b", "function": f, "tool": "t", "outcome": "scored", "scorer": "s",
        "ged": {"value": ged, "exact": true, "source_nodes": 3, "source_edges": 2,
                "output_nodes": 3, "output_edges": 2},
    })
    .to_string()
        + "\n"
}

/// `<root>/work/rows/t.jsonl` and, when `marker` is given, the work directory's
/// sample marker.
fn rows_in(root: &Path, marker: Option<&str>) -> PathBuf {
    let rows = root.join("work").join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    let f = rows.join("t.jsonl");
    std::fs::write(&f, rows_line("a", 0.0) + &rows_line("b", 4.0)).unwrap();
    if let Some(m) = marker {
        std::fs::write(root.join("work").join("SAMPLE.json"), m).unwrap();
    }
    f
}

#[test]
fn the_per_function_views_refuse_the_rows_of_a_holdout_run() {
    let d = tempfile::tempdir().unwrap();
    let held = rows_in(
        &d.path().join("held"),
        Some(r#"{"sample":true,"holdout":true}"#),
    );
    let pinned = rows_in(&d.path().join("pinned"), Some(r#"{"sample":true}"#));
    let out = d.path().join("out");
    // sample diff
    let o = fb(&[
        "sample".as_ref(),
        "diff".as_ref(),
        held.as_os_str(),
        held.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("is a holdout run"));
    assert!(!out.exists());
    // dev log add
    let log = d.path().join("log.json");
    let add = |rows: &Path| {
        fb(&[
            "dev".as_ref(),
            "log".as_ref(),
            "add".as_ref(),
            log.as_os_str(),
            rows.as_os_str(),
            "--commit".as_ref(),
            "abc1234".as_ref(),
        ])
    };
    let o = add(&held);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("is a holdout run"));
    assert!(!log.exists());
    // a pinned sample run is unaffected
    let o = add(&pinned);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(log.exists());
    // a baseline and a check against one list every function's distance
    let base = d.path().join("baseline.json");
    let o = fb(&[
        "sample".as_ref(),
        "baseline".as_ref(),
        held.as_os_str(),
        "--out".as_ref(),
        base.as_os_str(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("is a holdout run"));
    assert!(!base.exists());
    let o = fb(&[
        "sample".as_ref(),
        "baseline".as_ref(),
        pinned.as_os_str(),
        "--out".as_ref(),
        base.as_os_str(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = fb(&[
        "sample".as_ref(),
        "check".as_ref(),
        held.as_os_str(),
        "--baseline".as_ref(),
        base.as_os_str(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("is a holdout run"));
}

/// A work directory with one tool's rows for the first unit of the pinned
/// sample and the record file that says the tool has an output for it.
fn work_of_pinned(root: &Path, marker: &str) -> PathBuf {
    let s = Sample::parse(&pinned_text()).unwrap();
    let r = &s.rows[0];
    let work = root.join("work");
    let rows = work.join("rows");
    std::fs::create_dir_all(&rows).unwrap();
    let line = serde_json::json!({
        "project": r.project, "arch": r.arch, "compiler": r.compiler, "config": r.config,
        "binary": r.binary, "function": r.function, "tool": "t", "outcome": "scored",
        "scorer": "s", "source_graph": {"nodes": 3, "edges": 2},
        "ged": {"value": 0.0, "exact": true, "source_nodes": 3, "source_edges": 2,
                "output_nodes": 3, "output_edges": 2},
    });
    std::fs::write(rows.join("t.jsonl"), format!("{line}\n")).unwrap();
    let rec = work.join("root/results/t").join(r.build()).join(&r.project);
    std::fs::create_dir_all(&rec).unwrap();
    std::fs::write(rec.join("records.jsonl.gz"), b"").unwrap();
    std::fs::write(work.join("SAMPLE.json"), marker).unwrap();
    work
}

#[test]
fn a_report_of_a_holdout_run_keeps_the_mark_and_names_no_function() {
    let d = tempfile::tempdir().unwrap();
    let pinned_file = corpus("sample.jsonl");
    // the report is made with the pinned sample file, as `sample report`
    // does when it is not given the holdout's
    let held = work_of_pinned(&d.path().join("held"), r#"{"sample":true,"holdout":true}"#);
    let o = fb(&[
        "sample".as_ref(),
        "report".as_ref(),
        held.as_os_str(),
        "--sample".as_ref(),
        pinned_file.as_os_str(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(held.join("SAMPLE.json")).unwrap()).unwrap();
    assert_eq!(marker["holdout"], true);
    let report = held.join("report");
    let names: Vec<String> = std::fs::read_dir(&report)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().any(|n| n == "index.html"), "{names:?}");
    assert!(names.iter().all(|n| !n.starts_with("gaps-")), "{names:?}");
    for n in &names {
        let text = std::fs::read_to_string(report.join(n)).unwrap();
        assert!(!text.contains("gaps-"), "{n}");
    }
    // and its rows stay refused after the report
    let o = fb(&[
        "sample".as_ref(),
        "baseline".as_ref(),
        held.join("rows/t.jsonl").as_os_str(),
        "--out".as_ref(),
        d.path().join("b.json").as_os_str(),
    ]);
    assert!(!o.status.success());
    // a pinned run's report has them
    let plain = work_of_pinned(&d.path().join("plain"), r#"{"sample":true}"#);
    let o = fb(&[
        "sample".as_ref(),
        "report".as_ref(),
        plain.as_os_str(),
        "--sample".as_ref(),
        pinned_file.as_os_str(),
    ]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(plain.join("report/gaps-t.html").is_file());
    let marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(plain.join("SAMPLE.json")).unwrap()).unwrap();
    assert!(marker.get("holdout").is_none());
}

#[test]
fn a_holdout_is_checked_against_its_commitment_and_its_salt() {
    let d = tempfile::tempdir().unwrap();
    let text = pinned_text();
    let parent = Sample::parse(&text).unwrap();
    let h = holdout_of(&parent, &text);
    let htext = h.render().unwrap();
    let hf = write(d.path(), "holdout.jsonl", &h);
    let c = d.path().join("commitment.json");
    std::fs::write(
        &c,
        serde_json::to_vec_pretty(&commitment_of(&h, &htext).unwrap()).unwrap(),
    )
    .unwrap();
    let good_salt = d.path().join("salt");
    std::fs::write(&good_salt, format!("{}\n", salt())).unwrap();
    let wrong = d.path().join("wrong");
    std::fs::write(&wrong, "w".repeat(40)).unwrap();
    let short = d.path().join("short");
    std::fs::write(&short, "short").unwrap();
    let check = |salt: Option<&Path>| {
        let mut a: Vec<&std::ffi::OsStr> = vec![
            "sample".as_ref(),
            "holdout-check".as_ref(),
            hf.as_os_str(),
            "--commitment".as_ref(),
            c.as_os_str(),
        ];
        if let Some(s) = salt {
            a.push("--salt-file".as_ref());
            a.push(s.as_os_str());
        }
        fb(&a)
    };
    assert!(check(None).status.success());
    assert!(check(Some(&good_salt)).status.success());
    let o = check(Some(&wrong));
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("not the one committed to"));
    let o = check(Some(&short));
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("at least 32"));
    // an edited file is not the one committed to
    std::fs::write(&hf, htext.replace("\"rows\":", "\"rows\" :")).unwrap();
    assert!(!check(None).status.success());
}

#[test]
fn the_site_is_not_built_from_a_rotating_sample_or_a_holdout() {
    let d = tempfile::tempdir().unwrap();
    let text = pinned_text();
    let parent = Sample::parse(&text).unwrap();
    let h = write(d.path(), "holdout.jsonl", &holdout_of(&parent, &text));
    let info = d.path().join("info.json");
    std::fs::write(&info, "{}").unwrap();
    let work = d.path().join("work");
    let site = d.path().join("site");
    std::fs::create_dir_all(&work).unwrap();
    let o = fb(&[
        "sample".as_ref(),
        "site".as_ref(),
        work.as_os_str(),
        "--sample".as_ref(),
        h.as_os_str(),
        "--info".as_ref(),
        info.as_os_str(),
        "--out".as_ref(),
        site.as_os_str(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("pinned sample set"));
    assert!(!site.exists());
}

#[test]
fn a_derived_file_cannot_be_the_parent_of_a_micro_tier() {
    let d = tempfile::tempdir().unwrap();
    let text = pinned_text();
    let parent = Sample::parse(&text).unwrap();
    let h = write(d.path(), "holdout.jsonl", &holdout_of(&parent, &text));
    let micro = d.path().join("micro.jsonl");
    let o = fb(&[
        "sample".as_ref(),
        "subset".as_ref(),
        "--from".as_ref(),
        h.as_os_str(),
        "--out".as_ref(),
        micro.as_os_str(),
    ]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("rotating sample or a holdout"));
}
