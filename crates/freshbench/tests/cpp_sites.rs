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

fn have(p: &str) -> bool {
    Command::new(p)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The probe tests need `clang++` and `ld.lld`. Without them they say so and
/// skip; with `FRESHBENCH_REQUIRE_TOOLCHAIN` set (CI sets it) they fail, so a
/// runner without the programs cannot pass them by doing nothing.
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
fn overloads_that_share_a_site_are_refused_and_a_clang_lambda_is_not_a_row() {
    if !toolchain() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let w = std::fs::canonicalize(tmp.path()).unwrap();
    std::fs::create_dir_all(w.join("src")).unwrap();
    std::fs::create_dir_all(w.join("ii")).unwrap();
    let src_path = w.join("src/a.cpp");
    std::fs::write(
        &src_path,
        "int ov(int a) { return a; } long ov(long a) { return a + 1; }\n#define BOTH int bo(int x) { return x; } long bo(long x) { return x + 1; }\nBOTH\nint plain(int x) { if (x) return x; return 0; }\ntemplate <class... T> int va(T... a) { if (sizeof...(T)) return (int)sizeof...(T); return 0; }\ntemplate <class... Ts> struct X { int f() { if (sizeof...(Ts)) return 1; return 0; } };\nstruct S { int v; S& operator=(const S& o) { if (this != &o) v = o.v; return *this; } } sa, sb;\nstruct N {\n  static void* operator new(__SIZE_TYPE__) { return 0; }\n  static void operator delete(void*) {}\n  int q;\n};\nint mk() { N* pn = new N; int r = pn ? 1 : 0; delete pn; return r; }\nstruct { int operator()(int x) const { if (x) return x; return 0; } } fn;\nint main() {\n  auto l = [](int a) { if (a) return 1; return 2; };\n  return ov(1) + (int)ov(2L) + bo(1) + (int)bo(2L) + plain(l(3)) + va(1) + va(1.0, 2) + X<int>().f() + X<int, char>().f() + fn(3) + (sa = sb).v + mk();\n}\n",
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
    // the stripped copy a tool would read (symbols and debug information gone)
    run(
        &w,
        "ld.lld",
        &["-s", "-e", "main", "a.o", "-o", "a.stripped"],
    );
    let tu_log = format!("{}\n", serde_json::json!({"src": src, "i": "/x/a.ii"}));
    let out = w.join("prepared");
    // the whole preparation of a build: selection, then the Joern join of each row
    let sel = freshbench::lang::cpp_prepare::prepare_build(
        &freshbench::lang::cpp_prepare::Input {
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
            row_cap: None,
        },
        &out,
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
    // the instances of a pack-only template (no type parameter of its own in
    // the DIE: DW_TAG_GNU_template_parameter_pack) are one function each, not
    // distinct functions
    let one = |frag: &str| rows.iter().filter(|n| n.starts_with(frag)).count();
    assert_eq!(one("va"), 1, "{rows:?} {refused:?}");
    assert_eq!(one("X<"), 1, "{rows:?} {refused:?}");
    assert!(
        !refused
            .iter()
            .any(|(q, _)| q.starts_with("va") || q.starts_with("X<")),
        "{refused:?}"
    );
    // none of the overloads was silently dropped as an instance that was not
    // chosen: the two instances of each template were (2 + 2), and every
    // instance is accounted for
    assert_eq!(sel.stats["instances_not_chosen"], 2, "{:?}", sel.stats);
    assert_eq!(
        sel.stats["x_ambiguous_site_instances"], 4,
        "{:?}",
        sel.stats
    );
    assert_eq!(
        sel.stats["candidates"],
        sel.stats["source_functions"]
            + sel.stats["instances_not_chosen"]
            + sel.stats["x_ambiguous_site_instances"],
        "{:?}",
        sel.stats
    );
    // clang names the closure's class nothing: its call operator is a lambda, not a row
    assert!(
        sel.stats.get("x_lambda").copied().unwrap_or(0) >= 1,
        "{:?}",
        sel.stats
    );
    // a functor written by hand (an unnamed struct, not a closure class) is
    // a function like any other, in both compilers
    assert_eq!(
        rows.iter().filter(|n| n.contains("operator()")).count(),
        1,
        "{rows:?}"
    );
    // every row has a Joern graph or a reason, and the counts add up; an
    // operator is joined by its symbol (rust-joern calls `operator=` `=`)
    let st = &sel.stats;
    let reasons: u64 = freshbench::lang::cpp_prepare::JOERN_REASONS
        .iter()
        .map(|k| st[*k])
        .sum();
    assert_eq!(st["rows"], st["joern_joined"] + reasons, "{st:?}");
    assert_eq!(sel.joern_misses.len() as u64, reasons);
    assert!(
        !sel.joern_misses
            .iter()
            .any(|m| m.qualified.contains("operator=")),
        "{:?}",
        sel.joern_misses
    );
    assert!(
        sel.rows
            .iter()
            .any(|r| r.inst.qualified.ends_with("operator=")),
        "{rows:?}"
    );
    // a row that misses, with its reason and both names: rust-joern names a
    // member `operator new` something that is not our name for it
    let miss = sel
        .joern_misses
        .iter()
        .find(|m| m.qualified.contains("operator new"))
        .unwrap_or_else(|| {
            panic!(
                "no operator new in {:?} {rows:?} refused {:?} stats {:?}",
                sel.joern_misses, sel.refused, sel.stats
            )
        });
    assert_eq!(miss.miss.reason(), "joern_name_mismatch", "{miss:?}");
    // both names are kept (our last segment has no space; rust-joern says `new`)
    assert!(
        matches!(&miss.miss, freshbench::lang::cpp::JoernMiss::JoernNameMismatch { ours, theirs }
            if ours == "operatornew" && theirs.iter().any(|t| t == "new")),
        "{miss:?}"
    );
    assert!(reasons >= 1 && st["joern_name_mismatch"] >= 1, "{st:?}");
    assert!(
        st["joern_joined"] >= 4 && st["joern_joined"] < st["rows"],
        "{st:?}"
    );
    // a miss is a miss for the run's summary only: the TU read fine
    assert!(sel.diagnostics.is_empty(), "{:?}", sel.diagnostics);

    // rust-joern really failing on this TU (options it refuses): every row of
    // it is a `joern_parse_error` and the error text is the TU's diagnostic
    let mut again = freshbench::lang::cpp_select::select(
        &[("a.elf".to_string(), std::fs::read(w.join("a.elf")).unwrap())],
        &freshbench::lang::cpp_select::read_tus(&tu_log, &w.join("ii")),
        w.to_str().unwrap(),
        "clang",
        "O0",
    )
    .unwrap();
    let refused = rust_joern::graph::Options {
        language: Some("fortran".into()),
        ..Default::default()
    };
    freshbench::lang::cpp_prepare::joern_report_with(&mut again, &refused);
    assert_eq!(
        again.stats["joern_parse_error"], again.stats["rows"],
        "{:?}",
        again.stats
    );
    assert_eq!(again.stats["joern_joined"], 0);
    assert_eq!(again.diagnostics.len(), 1, "{:?}", again.diagnostics);
    assert!(
        again.diagnostics[0].contains("unsupported language: fortran"),
        "{:?}",
        again.diagnostics
    );
    assert!(again
        .joern_misses
        .iter()
        .all(|m| m.miss.reason() == "joern_parse_error"));
}
