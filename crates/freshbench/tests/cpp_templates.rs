//! D6 on a real ELF: one row per source function, however many instances the
//! build holds. Compiles a header with two template instantiations of a
//! function and of a member with `clang++` and links with `ld.lld`
//! (freestanding, never run); without both programs the test does nothing.

use std::path::Path;
use std::process::Command;

use freshbench::lang::cpp_select::{read_tus, select};

fn have(p: &str) -> bool {
    Command::new(p)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Skips (and says so) without `clang++` and `ld.lld`; fails instead when
/// `FRESHBENCH_REQUIRE_TOOLCHAIN` is set, as CI does.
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
fn two_instantiations_are_one_row_and_the_entry_is_the_one_dwarf_rs_reads() {
    if !toolchain() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let w = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::create_dir_all(w.join("src")).unwrap();
    std::fs::create_dir_all(w.join("include")).unwrap();
    std::fs::create_dir_all(w.join("ii")).unwrap();
    std::fs::write(
        w.join("include/t.h"),
        "template <class T> T tmax(T a, T b) { return a > b ? a : b; }\ntemplate <class T> struct Box {\n  T v;\n  T get() const { if (v) return v; return v; }\n};\n",
    )
    .unwrap();
    std::fs::write(
        w.join("src/a.cpp"),
        "#include \"t.h\"\nint plain(int x) { if (x) return x; return 0; }\nint main() {\n  Box<int> bi{3};\n  Box<double> bd{2.0};\n  return tmax(bi.get(), 2) + (int)tmax(bd.get(), 1.0) + plain(1);\n}\n",
    )
    .unwrap();
    // absolute paths, as the pilot's CMake builds name them
    let src_path = w.join("src/a.cpp");
    let src = src_path.to_str().unwrap();
    let inc = format!("-I{}", w.join("include").display());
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
        inc.as_str(),
    ];
    let mut c: Vec<&str> = common.to_vec();
    c.extend(["-c", src, "-o", "a.o"]);
    run(&w, "clang++", &c);
    let mut e: Vec<&str> = common.to_vec();
    e.extend(["-E", src, "-o", "ii/a.ii"]);
    run(&w, "clang++", &e);
    run(&w, "ld.lld", &["-e", "main", "a.o", "-o", "a.elf"]);
    let tu_log = format!(
        "{}\n",
        serde_json::json!({"src": w.join("src/a.cpp"), "i": "/x/a.ii"})
    );
    let tus = read_tus(&tu_log, &w.join("ii"));
    let bin = std::fs::read(w.join("a.elf")).unwrap();
    let sel = select(
        &[("a.elf".to_string(), bin.clone())],
        &tus,
        w.to_str().unwrap(),
        "clang",
        "O0",
    )
    .unwrap();
    let names: Vec<&str> = sel.rows.iter().map(|r| r.inst.qualified.as_str()).collect();
    let count = |frag: &str| names.iter().filter(|n| n.starts_with(frag)).count();
    // 2 instances of tmax and 2 of Box::get are 1 row each
    assert_eq!(count("tmax"), 1, "{names:?} {:?}", sel.stats);
    assert_eq!(
        names
            .iter()
            .filter(|n| n.contains("Box") && n.ends_with("get"))
            .count(),
        1,
        "{names:?}"
    );
    assert_eq!(count("plain"), 1);
    assert_eq!(count("main"), 1);
    assert_eq!(sel.stats["instances_not_chosen"], 2, "{:?}", sel.stats);
    assert!(sel.refused.is_empty(), "{:?}", sel.refused);
    // the entry of every row is the one dwarf.rs reads for the same DIE
    let subs = freshbench::dwarf::subprograms(&bin).unwrap();
    for r in &sel.rows {
        let s = subs
            .iter()
            .find(|s| s.die_offset == r.inst.die)
            .expect("the DIE");
        assert_eq!(s.entry, r.inst.entry, "{}", r.inst.qualified);
    }
}
