//! CPP-4's row cap on a real ELF, through the whole preparation of a build
//! (`cpp_prepare::prepare_build`): 161 eligible source functions; with the
//! `m2-cpp` rule's cap (150) the rows are the 150 with the smallest
//! `cpp_select::row_key`, and without a cap (the C++ pilot) all 161 are rows. Compiled with `clang++`, linked with `ld.lld`, never
//! run (skipped without the two programs unless `FRESHBENCH_REQUIRE_TOOLCHAIN`
//! is set).

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use freshbench::lang::{cpp_prepare, cpp_select};
use freshbench::pilot::rule_row_cap;

fn have(p: &str) -> bool {
    Command::new(p)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn toolchain() -> bool {
    let missing: Vec<&str> = ["clang++", "ld.lld"]
        .into_iter()
        .filter(|p| !have(p))
        .collect();
    if missing.is_empty() {
        return true;
    }
    assert!(
        std::env::var_os("FRESHBENCH_REQUIRE_TOOLCHAIN").is_none(),
        "{missing:?} not found and FRESHBENCH_REQUIRE_TOOLCHAIN is set"
    );
    eprintln!("SKIPPED: {missing:?} not found (set FRESHBENCH_REQUIRE_TOOLCHAIN to fail instead)");
    false
}

fn run(dir: &Path, prog: &str, args: &[&str]) {
    let o = Command::new(prog)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{prog} {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn a_build_has_at_most_150_rows_the_smallest_source_keys() {
    if !toolchain() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let w = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::create_dir_all(w.join("src")).unwrap();
    std::fs::create_dir_all(w.join("ii")).unwrap();
    let n = 160;
    let mut text = String::new();
    for i in 0..n {
        text += &format!("int f{i}(int x) {{ if (x > {i}) return x; return {i}; }}\n");
    }
    text += "int main() {\n  int s = 0;\n";
    for i in 0..n {
        text += &format!("  s += f{i}(s);\n");
    }
    text += "  return s;\n}\n";
    let src_path = w.join("src/a.cpp");
    std::fs::write(&src_path, &text).unwrap();
    let src = src_path.to_str().unwrap();
    let common = [
        "--target=x86_64-linux-gnu",
        "-std=c++17",
        "-g",
        "-O0",
        // the producer must name the optimization (`prepare::producer_ok`)
        "-grecord-command-line",
        "-ffreestanding",
        "-fno-exceptions",
        "-fno-rtti",
    ];
    let mut c: Vec<&str> = common.to_vec();
    c.extend(["-c", src, "-o", "a.o"]);
    run(&w, "clang++", &c);
    let mut e: Vec<&str> = common.to_vec();
    e.extend(["-E", src, "-o", "ii/a.ii"]);
    run(&w, "clang++", &e);
    run(&w, "ld.lld", &["-e", "main", "a.o", "-o", "a.elf"]);
    run(
        &w,
        "ld.lld",
        &["-s", "-e", "main", "a.o", "-o", "a.stripped"],
    );
    let tu_log = format!("{}\n", serde_json::json!({"src": src, "i": "/x/a.ii"}));
    let prepare = |row_cap: Option<usize>, out: &Path| {
        cpp_prepare::prepare_build(
            &cpp_prepare::Input {
                project: "p",
                arch: "x86_64",
                compiler: "clang",
                config: "O0",
                flags: "-O0",
                compiler_version: "clang",
                work_dir: w.to_str().unwrap(),
                binaries: vec![("a.elf".into(), w.join("a.elf"), w.join("a.stripped"))],
                tu_log: &tu_log,
                ii_dir: &w.join("ii"),
                strip_tool: "ld.lld -s",
                row_cap,
            },
            out,
        )
        .unwrap()
    };
    // the C++ pilot: no cap, every eligible function is a row, as before
    let all = prepare(None, &w.join("uncapped"));
    assert_eq!(all.rows.len() as u64, n + 1);
    assert_eq!(
        (all.stats["eligible_rows"], all.stats["x_over_cap"]),
        (n + 1, 0)
    );
    // m2-cpp: the cap its rule sets
    let cap = rule_row_cap(br#"{"corpus": "m2-cpp", "max_rows_per_project_build": 150}"#).unwrap();
    let out = w.join("prepared");
    let sel = prepare(Some(cap), &out);
    let st = &sel.stats;
    assert_eq!(st["eligible_rows"], n + 1, "{st:?}");
    assert_eq!((st["rows"], st["x_over_cap"]), (150, n + 1 - 150), "{st:?}");
    assert_eq!(sel.rows.len(), 150);
    // the rows are the 150 smallest keys of the 161 eligible functions
    let mut all: Vec<(String, String)> = (0..n)
        .map(|i| format!("f{i}"))
        .chain(["main".to_string()])
        .map(|q| {
            let key = freshbench::manifest::sha256_bytes(
                format!("freshbench-cpp/p/src/a.cpp/{}/{q}", line_of(&text, &q)).as_bytes(),
            );
            (key, q)
        })
        .collect();
    all.sort();
    let want: BTreeSet<String> = all.into_iter().take(150).map(|(_, q)| q).collect();
    let got: BTreeSet<String> = sel.rows.iter().map(|r| r.inst.qualified.clone()).collect();
    assert_eq!(got, want);
    for r in &sel.rows {
        assert_eq!(
            cpp_select::row_key("p", &r.inst),
            freshbench::manifest::sha256_bytes(
                format!(
                    "freshbench-cpp/p/src/a.cpp/{}/{}",
                    r.inst.line, r.inst.qualified
                )
                .as_bytes()
            )
        );
    }
    // the prepared build lists exactly the rows
    let m: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("clang-O0/manifest.json")).unwrap())
            .unwrap();
    let listed = m["binaries"]["a.elf"]["functions"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(listed, 150);
}

/// The 1-based line that defines `q` in the generated source.
fn line_of(text: &str, q: &str) -> usize {
    let head = format!("int {q}(");
    text.lines().position(|l| l.starts_with(&head)).unwrap() + 1
}
