//! `freshbench dev diagnostics`: the data-flow and type-layout pilots, base
//! against head, over the pairs of a manifest. The pilots' own facts and
//! states are used as they are; unknown is never a pass.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SRC: &str = "unsigned int f(unsigned int a,unsigned int b){return a+b;}";
const GOOD: &str = "unsigned int g(unsigned int x,unsigned int y){return y+x;}";
const BAD: &str = "unsigned int g(unsigned int x,unsigned int y){return x;}";

fn fb(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(args)
        .output()
        .unwrap()
}

fn file(dir: &Path, name: &str, text: &str) -> &'static str {
    std::fs::write(dir.join(name), text).unwrap();
    // names are static in these tests
    Box::leak(name.to_string().into_boxed_str())
}

fn run(manifest: &Path, out: &Path) -> Output {
    fb(&[
        "dev".as_ref(),
        "diagnostics".as_ref(),
        manifest.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ])
}

/// Five D1 pairs: the head got worse, better, lost its output, is the same, and
/// one source outside the pilot's fragment.
fn manifest(d: &Path, tool: Option<&str>) -> PathBuf {
    let src = file(d, "src.c", SRC);
    let shift = file(d, "shift.c", "int f(int a){return a>>1;}");
    let good = file(d, "good.c", GOOD);
    let bad = file(d, "bad.c", BAD);
    let pair = |id: &str, source: &str, base: Option<&str>, head: Option<&str>| serde_json::json!({"id": id, "data_flow": {"source": source, "base": base, "head": head}});
    let mut m = serde_json::json!({
        "format": "freshbench-diagnostics-pairs/1",
        "pairs": [
            pair("worse", src, Some(good), Some(bad)),
            pair("better", src, Some(bad), Some(good)),
            pair("lost", src, Some(good), None),
            pair("same", src, Some(good), Some(good)),
            pair("outside", shift, Some(good), Some(good)),
        ],
    });
    if let Some(t) = tool {
        m["tool"] = t.into();
    }
    let p = d.join("pairs.json");
    std::fs::write(&p, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    p
}

fn read(p: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

#[test]
fn the_head_is_judged_against_the_base_fact_by_fact() {
    let d = tempfile::tempdir().unwrap();
    let m = manifest(d.path(), None);
    let out = d.path().join("out");
    let o = run(&m, &out);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let delta = read(&out.join("diagnostics-delta.json"));
    assert_eq!(delta["format"], "freshbench-diagnostics-delta/1");
    assert_eq!(delta["sample"], true);
    let t = &delta["data_flow"];
    assert_eq!(
        t["compared"], 4,
        "the source outside the fragment is not compared"
    );
    assert_eq!(t["not_applicable"], 1);
    // input recall: worse (2 -> 1), better (1 -> 2), the rest unchanged
    let r = &t["metrics"]["input_dependencies.recall"];
    assert_eq!(
        (r["regressed"].as_u64(), r["improved"].as_u64()),
        (Some(1), Some(1))
    );
    // a head with no output is a pair that was measured and is now unknown
    let e = &t["metrics"]["evidence"];
    assert_eq!(
        (
            e["regressed"].as_u64(),
            e["improved"].as_u64(),
            e["unchanged"].as_u64()
        ),
        (Some(1), Some(0), Some(3))
    );
    // the pairs that moved, worst first; "same" is not listed
    let ids: Vec<&str> = t["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"worse") && ids.contains(&"better") && ids.contains(&"lost"));
    assert!(!ids.contains(&"same") && !ids.contains(&"outside"));
    let first = t["pairs"][0]["verdict"].as_str().unwrap();
    assert_eq!(first, "regressed");
    // the pilot's own definition is recorded, with the hash of its source
    assert!(t["definition"]
        .as_str()
        .unwrap()
        .starts_with("d1-source-u32-v1+"));
}

#[test]
fn the_page_says_it_is_no_score_and_that_unknown_is_never_a_pass() {
    let d = tempfile::tempdir().unwrap();
    let m = manifest(d.path(), None);
    let out = d.path().join("out");
    assert!(run(&m, &out).status.success());
    let h = std::fs::read_to_string(out.join("diagnostics.html")).unwrap();
    assert!(!h.contains("<script") && !h.contains("http://") && !h.contains("https://"));
    assert!(h.contains("SAMPLE") && out.join("SAMPLE.json").is_file());
    assert!(h.contains("Data flow (D1)"), "{h}");
    assert!(h.contains("not a score and not a ranking"), "{h}");
    assert!(h.contains("Unknown is never a pass"), "{h}");
    assert!(h.contains("1 not applicable"), "{h}");
    // what changed is said in facts, the lost output as lost evidence
    assert!(h.contains("found 2 of 2 → 1 of 2"), "{h}");
    assert!(h.contains("measured → unknown (missing output)"), "{h}");
    assert!(h.contains("✕ input_dependencies.recall"), "{h}");
    assert!(h.contains("✓ input_dependencies.recall"), "{h}");
}

#[test]
fn a_bad_manifest_is_refused_and_nothing_is_written() {
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("out");
    let src = file(d.path(), "src.c", SRC);
    let write = |v: serde_json::Value| {
        let p = d.path().join("m.json");
        std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
        p
    };
    let flow =
        |id: &str, source: &str| serde_json::json!({"id": id, "data_flow": {"source": source}});
    for (what, m, msg) in [
        (
            "a file that is not there",
            serde_json::json!({"format": "freshbench-diagnostics-pairs/1", "pairs": [flow("a", "gone.c")]}),
            "gone.c",
        ),
        (
            "an id twice",
            serde_json::json!({"format": "freshbench-diagnostics-pairs/1", "pairs": [flow("a", src), flow("a", src)]}),
            "there twice",
        ),
        (
            "no pair",
            serde_json::json!({"format": "freshbench-diagnostics-pairs/1", "pairs": []}),
            "lists no pair",
        ),
        (
            "another format",
            serde_json::json!({"format": "other/1", "pairs": [flow("a", src)]}),
            "is not freshbench-diagnostics-pairs/1",
        ),
        (
            "a pair with neither pilot",
            serde_json::json!({"format": "freshbench-diagnostics-pairs/1", "pairs": [{"id": "a"}]}),
            "none of data_flow, type_layout, semantic and readability",
        ),
    ] {
        let o = run(&write(m), &out);
        assert!(!o.status.success(), "{what}");
        let e = String::from_utf8_lossy(&o.stderr);
        assert!(e.contains(msg), "{what}: {e}");
        assert!(!out.exists(), "{what}: nothing is written");
    }
}

#[test]
fn a_binary_the_pilot_cannot_read_is_counted_as_an_error_not_a_regression() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("junk"), b"not an elf").unwrap();
    let m = d.path().join("m.json");
    std::fs::write(
        &m,
        serde_json::to_vec(&serde_json::json!({
            "format": "freshbench-diagnostics-pairs/1",
            "pairs": [{"id": "p", "type_layout": {
                "binary": "junk", "entry": 16, "base": {}, "head": {}}}]
        }))
        .unwrap(),
    )
    .unwrap();
    let out = d.path().join("out");
    assert!(run(&m, &out).status.success());
    let t = &read(&out.join("diagnostics-delta.json"))["type_layout"];
    assert_eq!(t["errors"], 1);
    assert_eq!(t["metrics"]["evidence"]["regressed"], 0);
    let h = std::fs::read_to_string(out.join("diagnostics.html")).unwrap();
    assert!(h.contains("the pilot could not run"), "{h}");
}

#[test]
fn the_output_is_deterministic() {
    let d = tempfile::tempdir().unwrap();
    let m = manifest(d.path(), None);
    let (a, b) = (d.path().join("a"), d.path().join("b"));
    assert!(run(&m, &a).status.success());
    assert!(run(&m, &b).status.success());
    for f in ["diagnostics-delta.json", "diagnostics.html"] {
        assert_eq!(
            std::fs::read(a.join(f)).unwrap(),
            std::fs::read(b.join(f)).unwrap()
        );
    }
}

fn row(f: &str, ged: f64, tool: &str) -> String {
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
        std::fs::write(&p, row("a", g[0], tool) + &row("b", g[1], tool)).unwrap();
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
        "--diagnostics".as_ref(),
        delta.as_os_str(),
        "--out".as_ref(),
        out.as_os_str(),
    ])
}

#[test]
fn the_dashboard_gets_a_diagnostics_page_when_a_delta_is_given() {
    let d = tempfile::tempdir().unwrap();
    let m = manifest(d.path(), Some("t"));
    let dd = d.path().join("diag");
    assert!(run(&m, &dd).status.success());
    let diff = diff_of(d.path(), "t");
    let dev = d.path().join("dev");
    let o = report(&diff, &dd.join("diagnostics-delta.json"), &dev);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let page = std::fs::read_to_string(dev.join("diagnostics.html")).unwrap();
    assert!(page.contains("aria-current=page>Diagnostics"), "{page}");
    assert!(page.contains("Data flow (D1)"));
    for f in [
        "index.html",
        "metrics.html",
        "functions.html",
        "builds.html",
        "diff.html",
    ] {
        let h = std::fs::read_to_string(dev.join(f)).unwrap();
        assert!(h.contains("href=\"diagnostics.html\""), "{f} links it");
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
    assert!(!plain.join("diagnostics.html").exists());
}

#[test]
fn a_delta_of_another_tool_is_refused_and_nothing_is_written() {
    let d = tempfile::tempdir().unwrap();
    let m = manifest(d.path(), Some("other"));
    let dd = d.path().join("diag");
    assert!(run(&m, &dd).status.success());
    let diff = diff_of(d.path(), "t");
    let dev = d.path().join("dev");
    let o = report(&diff, &dd.join("diagnostics-delta.json"), &dev);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("shows one tool"));
    assert!(!dev.exists());
}

/// An unstripped ELF with DWARF holding an unsigned `sub` and a signed
/// function, compiled by the system GCC (never executed). None where there is
/// no such compiler.
fn elf(dir: &Path) -> Option<PathBuf> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64"))
        || !Path::new("/usr/bin/gcc").is_file()
    {
        return None;
    }
    let c = dir.join("orig.c");
    std::fs::write(
        &c,
        "unsigned int sub(unsigned int a,unsigned int b){return a-b;} \
         int signed_f(int a){return a;} int main(void){return 0;}",
    )
    .unwrap();
    let elf = dir.join("orig");
    let ok = Command::new("/usr/bin/gcc")
        .args(["-g", "-O2", "-std=c11"])
        .arg(&c)
        .arg("-o")
        .arg(&elf)
        .status()
        .unwrap()
        .success();
    ok.then_some(elf)
}

#[test]
fn the_static_equivalence_track_counts_counterexamples_and_never_calls_unknown_a_pass() {
    let d = tempfile::tempdir().unwrap();
    if elf(d.path()).is_none() {
        return;
    }
    let right = file(
        d.path(),
        "right.c",
        "unsigned int g(unsigned int x,unsigned int y){return x-y;}",
    );
    let wrong = file(
        d.path(),
        "wrong.c",
        "unsigned int g(unsigned int x,unsigned int y){return y-x;}",
    );
    let pair = |id: &str, function: &str, base: Option<&str>, head: Option<&str>| {
        serde_json::json!({"id": id, "semantic": {
            "binary": "orig", "function": function, "base": base, "head": head}})
    };
    let m = serde_json::json!({
        "format": "freshbench-diagnostics-pairs/1",
        "pairs": [
            pair("fixed", "sub", Some(wrong), Some(right)),
            pair("broke", "sub", Some(right), Some(wrong)),
            pair("lost", "sub", Some(right), None),
            pair("gained", "sub", None, Some(right)),
            pair("same", "sub", Some(right), Some(right)),
            pair("outside", "signed_f", Some(right), Some(right)),
        ],
    });
    let p = d.path().join("pairs.json");
    std::fs::write(&p, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    let out = d.path().join("out");
    let o = run(&p, &out);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let delta = read(&out.join("diagnostics-delta.json"));
    let t = &delta["semantic"];
    assert!(t["definition"]
        .as_str()
        .unwrap()
        .starts_with("d5-sysv-u32-v1+"));
    assert_eq!(
        (t["compared"].as_u64(), t["not_applicable"].as_u64()),
        (Some(5), Some(1))
    );
    let e = &t["metrics"]["equivalence"];
    let n = |k: &str| e[k].as_u64().unwrap();
    // broke is the one regression; lost is a proof that is gone, unproven and
    // not wrong; fixed and gained are better; same did not move
    assert_eq!(
        (
            n("regressed"),
            n("uncertain"),
            n("improved"),
            n("unchanged")
        ),
        (1, 1, 2, 1)
    );
    // what the verifier decided on each side, unknown in the denominator
    let b = &t["outcomes"]["base"];
    let h = &t["outcomes"]["head"];
    assert_eq!(
        (
            b["equivalent"].as_u64(),
            b["different"].as_u64(),
            b["unknown"].as_u64()
        ),
        (Some(3), Some(1), Some(1))
    );
    assert_eq!(
        (
            h["equivalent"].as_u64(),
            h["different"].as_u64(),
            h["unknown"].as_u64()
        ),
        (Some(3), Some(1), Some(1))
    );
    // the worst pair is the one that gained a counterexample, and it carries it
    let first = &t["pairs"][0];
    assert_eq!(first["id"], "broke");
    assert!(first["head"]["detail"]
        .as_str()
        .unwrap()
        .contains("the original returns"));
    let h = std::fs::read_to_string(out.join("diagnostics.html")).unwrap();
    assert!(h.contains("Static semantic equivalence (D5)"), "{h}");
    assert!(h.contains("Counterexample rate"), "{h}");
    assert!(h.contains("1 of 5 (20.0%)"), "{h}");
    assert!(h.contains("head counterexample: inputs"), "{h}");
    // a pair that stopped being `different` still shows what its base got wrong
    assert!(h.contains("base counterexample: inputs"), "{h}");
    assert!(h.contains("equivalent → unknown"), "{h}");
    assert!(!h.contains("<script") && !h.contains("https://"));
}

const READ_SRC: &str = "int f(int a, int b) { if (a > b) { return a - b; } return b - a; }\n";
const READ_TIDY: &str = "int f(int a, int b) { if (a > b) { return a - b; } return b - a; }\n";
const READ_MESSY: &str = "int f(int a, int b) {\n    int t1; int t2;\n    t1 = (int)(long)a;\n    if (t1 <= b) goto L1;\n    t2 = a - b;\n    return t2;\nL1:\n    t2 = b - a;\n    return t2;\n}\n";

#[test]
fn the_readability_track_says_which_way_the_head_went_and_never_good_or_bad() {
    let d = tempfile::tempdir().unwrap();
    let src = file(d.path(), "src.c", READ_SRC);
    let tidy = file(d.path(), "tidy.c", READ_TIDY);
    let messy = file(d.path(), "messy.c", READ_MESSY);
    let pair = |id: &str, base: Option<&str>, head: Option<&str>| {
        serde_json::json!({"id": id, "readability": {
            "source": src, "function": "f", "base": base, "head": head}})
    };
    let m = serde_json::json!({
        "format": "freshbench-diagnostics-pairs/1",
        "pairs": [
            pair("tidier", Some(messy), Some(tidy)),
            pair("messier", Some(tidy), Some(messy)),
            pair("same", Some(tidy), Some(tidy)),
            pair("printed nothing", Some(tidy), None),
        ],
    });
    let p = d.path().join("pairs.json");
    std::fs::write(&p, serde_json::to_vec_pretty(&m).unwrap()).unwrap();
    let out = d.path().join("out");
    let o = run(&p, &out);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let delta = read(&out.join("diagnostics-delta.json"));
    let t = &delta["readability"];
    assert!(t["definition"]
        .as_str()
        .unwrap()
        .starts_with("readability-c-v1+"));
    // the pair that printed nothing is in no count: a tool is not made tidier by silence
    assert_eq!(
        (t["compared"].as_u64(), t["incomplete"].as_u64()),
        (Some(3), Some(1))
    );
    let g = &t["metrics"]["goto_density"]["moves"];
    let n = |k: &str| g[k].as_u64().unwrap();
    // one pair has fewer gotos in the head, one more, one the same: apart, not netted
    assert_eq!((n("less"), n("same"), n("more")), (1, 1, 1));
    // there is no verdict anywhere in the track
    let raw = serde_json::to_string(t).unwrap();
    assert!(
        !raw.contains("regressed") && !raw.contains("improved"),
        "{raw}"
    );
    let ids: Vec<&str> = t["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"tidier") && ids.contains(&"messier") && !ids.contains(&"same"));
    let h = std::fs::read_to_string(out.join("diagnostics.html")).unwrap();
    let card = &h[h.find("Readability of the printed C").unwrap()..];
    assert!(card.contains("Not a score, and not good or bad"), "{card}");
    assert!(card.contains("▼ 1 less · = 1 same · ▲ 1 more"), "{card}");
    assert!(card.contains("goto density"), "{card}");
    assert!(card.contains("3 pairs compared, 1 left out"), "{card}");
    // direction is a glyph and a word; no colour says good or bad
    assert!(
        !card.contains("class=\"chip") && !card.contains("class=bad"),
        "{card}"
    );
    assert!(!h.contains("<script") && !h.contains("https://"));
}
