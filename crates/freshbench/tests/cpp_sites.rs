//! Sites that hold more than one function, and closures, on a real ELF:
//! compiled with `clang++`, linked with `ld.lld`, never run (skipped without
//! the two programs).
//!
//! clang writes no declaration column, so two overloads on one line share a
//! (file, line, column); so do the overloads one macro expansion writes, with
//! both compilers. They are two functions, and D6's "one row per source
//! function" must not pick one and call the other an instance that was not
//! chosen: the site is refused, with its own reason.

use std::path::Path;
use std::process::Command;

use freshbench::lang::cpp_select::{read_tus, select};

fn have(p: &str) -> bool {
    Command::new(p)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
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
fn overloads_that_share_a_site_are_refused_and_a_clang_lambda_is_not_a_row() {
    if !have("clang++") || !have("ld.lld") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let w = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::create_dir_all(w.join("src")).unwrap();
    std::fs::create_dir_all(w.join("ii")).unwrap();
    let src_path = w.join("src/a.cpp");
    std::fs::write(
        &src_path,
        "int ov(int a) { return a; } long ov(long a) { return a + 1; }\n#define BOTH int bo(int x) { return x; } long bo(long x) { return x + 1; }\nBOTH\nint plain(int x) { if (x) return x; return 0; }\nint main() {\n  auto l = [](int a) { if (a) return 1; return 2; };\n  return ov(1) + (int)ov(2L) + bo(1) + (int)bo(2L) + plain(l(3));\n}\n",
    )
    .unwrap();
    let src = src_path.to_str().unwrap();
    let common = [
        "--target=x86_64-linux-gnu",
        "-std=c++17",
        "-g",
        "-O0",
        "-grecord-command-line",
        "-ffreestanding",
        "-fno-exceptions",
        "-fno-rtti",
        "-fno-builtin",
    ];
    let mut c: Vec<&str> = common.to_vec();
    c.extend(["-c", src, "-o", "a.o"]);
    run(&w, "clang++", &c);
    let mut e: Vec<&str> = common.to_vec();
    e.extend(["-E", src, "-o", "ii/a.ii"]);
    run(&w, "clang++", &e);
    run(&w, "ld.lld", &["-e", "main", "a.o", "-o", "a.elf"]);
    let tu_log = format!("{}\n", serde_json::json!({"src": src, "i": "/x/a.ii"}));
    let tus = read_tus(&tu_log, &w.join("ii"));
    let bin = std::fs::read(w.join("a.elf")).unwrap();
    let sel = select(
        &[("a.elf".to_string(), bin)],
        &tus,
        w.to_str().unwrap(),
        "clang",
        "O0",
    )
    .unwrap();
    let rows: Vec<&str> = sel.rows.iter().map(|r| r.inst.qualified.as_str()).collect();
    let refused: Vec<(&str, &str)> = sel
        .refused
        .iter()
        .map(|r| (r.qualified.as_str(), r.reason.as_str()))
        .collect();
    // the controls are rows; neither pair of overloads is, and each says why
    assert!(
        rows.contains(&"plain") && rows.contains(&"main"),
        "{rows:?} {refused:?}"
    );
    assert!(!rows.contains(&"ov") && !rows.contains(&"bo"), "{rows:?}");
    for f in ["ov", "bo"] {
        assert!(
            refused.contains(&(f, "x_ambiguous_site:2_functions")),
            "{f}: {refused:?} {:?}",
            sel.stats
        );
    }
    assert_eq!(sel.stats["x_ambiguous_site"], 2, "{:?}", sel.stats);
    // none of them was silently dropped as an instance that was not chosen
    assert_eq!(sel.stats["instances_not_chosen"], 0, "{:?}", sel.stats);
    // clang names the closure's class nothing: its call operator is a lambda, not a row
    assert!(
        sel.stats.get("x_lambda").copied().unwrap_or(0) >= 1,
        "{:?}",
        sel.stats
    );
    assert!(!rows.iter().any(|n| n.contains("operator()")), "{rows:?}");
}
