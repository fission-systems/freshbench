//! Scoring defects DecBench found over the years, kept as tests of FreshBench.
//!
//! FreshBench shares no code with DecBench, but a defect in how a benchmark
//! scores is a defect in the idea, and a new implementation can make it again.
//! One test per DecBench issue or pull request that has a counterpart here;
//! `docs/decbench-compatibility-audit.md` lists them all, including the ones
//! that are not solved.

use std::path::PathBuf;

use freshbench::cfg::{self, Graph};
use freshbench::csyntax;
use freshbench::types::{self, DataModel, TypeClass};

fn graph(src: &str, name: &str) -> Graph {
    let tree = csyntax::parse(src).unwrap();
    let defs = csyntax::definitions(&tree, src);
    cfg::build(defs[name].expect("one definition"), src)
}

fn fixture(name: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// #5: a timeout kills the tool's whole process group, not only the child.
#[cfg(unix)]
#[test]
fn decbench_005_timeout_leaves_no_orphans() {
    use std::process::{Command, Stdio};
    use std::time::Duration;
    let d = tempfile::tempdir().unwrap();
    let pidf = d.path().join("pid");
    let mut c = Command::new("sh");
    c.arg("-c")
        .arg(format!("sleep 30 & echo $! > {}; wait", pidf.display()));
    let (ok, _, err) =
        freshbench::adapters::run_with_timeout(c, Duration::from_millis(500)).unwrap();
    assert!(!ok && err.starts_with("timeout"));
    std::thread::sleep(Duration::from_millis(200));
    let pid = std::fs::read_to_string(&pidf).unwrap();
    let alive = Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(!alive);
}

/// #6: a source without control flow has a degenerate CFG that an empty or
/// truncated output matches. FreshBench keeps such rows but reports them in
/// their own band and outside "perfect on functions with control flow".
#[test]
fn decbench_006_degenerate_source_cfg_is_not_evidence() {
    let src = "int a(int); int b(int);\n\
               int full(int x) { x = a(x); x = b(x); return x + 1; }\n\
               int truncated(int x) { }\n\
               int branchy(int x) { if (x) x = a(x); return x; }\n";
    // the defect's precondition is real here too: the two are the same graph
    assert_eq!(graph(src, "full"), graph(src, "truncated"));
    assert_eq!(graph(src, "full").nodes(), 2);
    // so the band, not the score, has to carry the information
    assert_eq!(
        freshbench::bands::band(Some(graph(src, "full").nodes() as u32)),
        freshbench::bands::STRAIGHT_LINE
    );
    assert_ne!(
        freshbench::bands::band(Some(graph(src, "branchy").nodes() as u32)),
        freshbench::bands::STRAIGHT_LINE
    );
}

/// #8: a tool with no result for a row keeps the row in its denominator.
#[test]
fn decbench_008_missing_results_stay_in_the_denominator() {
    let row = |f: &str, tool: &str, ged: f64| {
        freshbench::rows::parse_row(&format!(
            r#"{{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"{f}","tool":"{tool}","outcome":"scored","scorer":"s","ged":{{"value":{ged},"exact":true}}}}"#
        ))
        .unwrap()
    };
    let mut t = freshbench::rows::Table::new();
    for r in [row("f", "a", 0.0), row("g", "a", 5.0), row("f", "b", 0.0)] {
        t.entry(r.key.clone())
            .or_default()
            .insert(r.tool.clone(), r);
    }
    let s = freshbench::report::summarize(&t, 20);
    let b = &s.overall["b"];
    assert_eq!((b.rows, b.missing, b.perfect), (2, 1, 1));
    assert_eq!(b.perfect_rate, 0.5);
}

/// #57 (and #52): two large isomorphic CFGs score 0 whatever the GED budget.
#[test]
fn decbench_057_large_isomorphic_cfgs_are_perfect() {
    use freshbench::cfg::Label;
    let n = 300u32;
    let mut edges = Vec::new();
    for i in 0..n - 1 {
        edges.push((i, i + 1));
        if i % 4 == 0 && i + 9 < n {
            edges.push((i, i + 9));
        }
        if i % 13 == 7 {
            edges.push((i, i - 5));
        }
    }
    edges.sort_unstable();
    let mut labels = vec![Label::Block; n as usize];
    labels[0] = Label::Entry;
    labels[n as usize - 1] = Label::Exit;
    let a = Graph {
        labels: labels.clone(),
        edges: edges.clone(),
    };
    let perm: Vec<u32> = (0..n).map(|i| (i * 101 + 17) % n).collect();
    let mut pl = vec![Label::Block; n as usize];
    for (old, &new) in perm.iter().enumerate() {
        pl[new as usize] = labels[old];
    }
    let mut pe: Vec<_> = edges
        .iter()
        .map(|&(x, y)| (perm[x as usize], perm[y as usize]))
        .collect();
    pe.sort_unstable();
    let b = Graph {
        labels: pl,
        edges: pe,
    };
    let d = freshbench::ged::distance_with_budget(&a, &b, 1);
    assert_eq!((d.value, d.exact), (0, true));
}

/// The first of `candidates` whose `--version` `is` accepts. With
/// `FRESHBENCH_REQUIRE_TOOLCHAIN` set (CI) none fails the test; else it skips.
fn compiler(what: &str, candidates: &[&str], is: impl Fn(&str) -> bool) -> Option<String> {
    let found = candidates.iter().find(|c| {
        std::process::Command::new(c)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success() && is(&String::from_utf8_lossy(&o.stdout)))
    });
    if found.is_none() {
        assert!(
            std::env::var_os("FRESHBENCH_REQUIRE_TOOLCHAIN").is_none(),
            "no {what} found and FRESHBENCH_REQUIRE_TOOLCHAIN is set"
        );
        eprintln!("SKIPPED: no {what} (set FRESHBENCH_REQUIRE_TOOLCHAIN to fail instead)");
    }
    found.map(|c| c.to_string())
}

/// An x86-64 C compiler of `family` (`clang`, or a real GCC rather than a
/// `gcc` that is Clang, as on macOS); `llvm-objdump` is never reached by the
/// tests that use it (they only compile).
fn x86_64(family: &str) -> Option<freshbench::recompile::Toolchain> {
    let (cc, target) = if family == "clang" {
        let cc = compiler(
            "clang",
            &[
                "/opt/llvm/bin/clang",
                "/opt/homebrew/opt/llvm/bin/clang",
                "/usr/lib/llvm-18/bin/clang",
                "clang",
            ],
            |v| v.contains("clang"),
        )?;
        (cc, vec!["--target=x86_64-linux-gnu".to_string()])
    } else {
        let cc = compiler(
            "GCC",
            &["gcc", "x86_64-linux-gnu-gcc", "x86_64-linux-musl-gcc"],
            |v| v.contains("Free Software Foundation"),
        )?;
        (cc, vec![])
    };
    Some(freshbench::recompile::Toolchain {
        cc: [vec![cc], target].concat(),
        env: vec![],
        flags: vec!["-O2".into()],
        objdump: PathBuf::from("llvm-objdump"),
        arch: "x86_64".into(),
        compiler: family.into(),
        version_args: vec!["--version".into()],
    })
}

/// Does `text` compile (the recompile metric's compile step; the original
/// is never read, as a text that does not compile stops before it)?
fn compiles(
    tc: &freshbench::recompile::Toolchain,
    text: &str,
) -> freshbench::recompile::RecompileScore {
    freshbench::recompile::score(tc, text, "h", std::path::Path::new("/nonexistent"), 0, 4)
}

/// #70 (measure the target architecture instead of assuming x86): a build is
/// recompiled by the toolchain that built it, or not at all. `recompile
/// --toolchain <llvm dir>` compiled every row, GCC and AArch64 rows included,
/// as x86-64 Clang and compared the result with the original.
#[test]
fn decbench_070_a_toolchain_that_cannot_rebuild_a_build_abstains() {
    use freshbench::recompile::ToolchainSource;
    let llvm = ToolchainSource::Llvm(PathBuf::from("/opt/llvm/bin"));
    let tc = llvm
        .for_build("x86_64", "clang", "-O2 -fno-inline")
        .unwrap();
    assert_eq!(tc.cc[1], "--target=x86_64-linux-gnu");
    assert_eq!(tc.flags, ["-O2", "-fno-inline"]);
    assert_eq!(
        (tc.arch.as_str(), tc.compiler.as_str()),
        ("x86_64", "clang")
    );
    for (arch, compiler) in [("x86_64", "gcc"), ("aarch64", "clang"), ("i686", "gcc")] {
        let why = llvm.for_build(arch, compiler, "-O2").unwrap_err();
        assert!(why.contains(arch) && why.contains(compiler), "{why}");
    }
    let image = ToolchainSource::Image;
    let tc = image.for_build("armv7", "gcc", "-O2").unwrap();
    assert_eq!(tc.cc, ["fbcc-gcc"]);
    assert!(tc.env.contains(&("FB_ARCH".into(), "armv7".into())));
    assert_eq!(tc.version_args, ["--fb-version"]);
    assert!(image.for_build("x86_64", "msvc", "/O2").is_err());
    assert!(image.for_build("riscv64", "gcc", "-O2").is_err());
}

/// #75 (a deterministic compiler-error summary): the stored error was the
/// first stderr line containing "error", with the temporary directory in it,
/// so two runs of one row wrote two different lines.
#[test]
fn decbench_075_two_runs_write_the_same_error() {
    let Some(clang) = x86_64("clang") else { return };
    let out = "int h(int a)\n{\n  return a->b;\n}\n";
    let (one, two) = (compiles(&clang, out), compiles(&clang, out));
    assert!(!one.compiles, "{one:?}");
    assert_eq!(one, two);
    let e = one.error.unwrap();
    assert!(e.starts_with("f.c:3:") && e.contains("error:"), "{e}");
    assert!(!e.contains('/'), "{e}");
}

/// #75, the locale: GCC quotes with `'` in the C locale and with `‘’` in a
/// UTF-8 one (and translates messages in another language), so the same row
/// stored different bytes on two machines and `load_table` refused the two
/// runs' side files. The compiler runs in the C locale whatever the caller's.
#[test]
fn decbench_075_the_stored_error_does_not_depend_on_the_locale() {
    let out = "int h(int a)\n{\n  return a->b;\n}\n";
    for family in ["gcc", "clang"] {
        let Some(mut tc) = x86_64(family) else {
            continue;
        };
        let mut errors = Vec::new();
        for locale in ["C", "C.UTF-8", "en_US.UTF-8"] {
            tc.env = vec![
                ("LC_ALL".into(), locale.into()),
                ("LANG".into(), locale.into()),
            ];
            errors.push(compiles(&tc, out).error.unwrap());
        }
        assert!(errors.iter().all(|e| e.is_ascii()), "{family}: {errors:?}");
        assert!(
            errors.iter().all(|e| *e == errors[0]),
            "{family}: {errors:?}"
        );
        // whether this compiler would have shown it: its own text in UTF-8
        let raw = std::process::Command::new(&tc.cc[0])
            .args(&tc.cc[1..])
            .args(["-fsyntax-only", "-x", "c", "-"])
            .env("LC_ALL", "C.UTF-8")
            .env("LANG", "C.UTF-8")
            .stdin(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write;
                c.stdin.take().unwrap().write_all(out.as_bytes())?;
                c.wait_with_output()
            })
            .map(|o| String::from_utf8_lossy(&o.stderr).into_owned())
            .unwrap_or_default();
        if raw.is_ascii() {
            eprintln!(
                "NOTE: {family} prints ASCII quotes in C.UTF-8 here; the defect does not show"
            );
        }
    }
}

/// #81: a function GCC split into a hot and a cold part (`split` and
/// `split.cold` of `tests/fixtures/clones`, one DWARF subprogram) has valid
/// evidence in its cold part, which lies below the entry. A check against the
/// part that holds the entry dropped it; the index of every part keeps it, and
/// still drops an address of the function between the two parts (`main`).
#[test]
fn decbench_081_evidence_in_a_cold_part_is_kept() {
    use freshbench::evidence::{self, Evidence, LineMap};
    let data = fixture("clones/clones-x86_64.elf");
    let split = freshbench::dwarf::subprograms(&data)
        .unwrap()
        .into_iter()
        .find(|s| s.name.as_deref() == Some("split"))
        .unwrap();
    let parts = freshbench::dwarf::ranges(&data).unwrap()[&split.entry].clone();
    let cold = *parts
        .iter()
        .find(|p| p.0 < split.entry)
        .expect("a cold part below");
    let main = 0x401040;
    assert!(cold.1 <= main && main < split.entry);
    let st = evidence::starts_in(&data, "x86_64", split.entry, Some(&parts)).unwrap();
    let mut ev = Evidence {
        line_mappings: vec![LineMap {
            line: 1,
            addresses: vec![cold.0, main],
        }],
        ..Default::default()
    };
    let c = evidence::validate(&mut ev, &st, "g = a;");
    assert_eq!((c.mapped_lines, c.dropped_addresses), (1, 1));
    assert_eq!(ev.line_mappings[0].addresses, [cold.0]);
}

/// #99 (rust-joern's strict parse changed GED a lot): the output's Joern CFG
/// is built leniently, and rust-joern's error diagnostics were dropped. A
/// graph built around an error inside the function is now flagged.
#[test]
fn decbench_099_joern_errors_inside_the_function_are_flagged() {
    let clean = "int f(int a)\n{\n  if (a) return 1;\n  return 0;\n}\n";
    let goto = "int f(int a)\n{\n  if (a) goto *(a + 8);\n  return 0;\n}\n";
    assert!(!freshbench::joern::output_cfg(clean, "f").unwrap().recovered);
    assert!(freshbench::joern::output_cfg(goto, "f").unwrap().recovered);
}

/// #104: ARM32 (and i686) are ILP32; `long` and pointers are 4 bytes there.
#[test]
fn decbench_104_ilp32_targets_are_not_lp64() {
    for arch in ["armv7", "i686"] {
        let dm = DataModel::for_arch(arch);
        assert_eq!(
            types::class_of_name("long", dm),
            TypeClass::Int(4),
            "{arch}"
        );
        assert_eq!(
            types::class_of_name("unsigned long", dm),
            TypeClass::Int(4),
            "{arch}"
        );
        assert_eq!(
            types::class_of_name("size_t", dm),
            TypeClass::Int(4),
            "{arch}"
        );
    }
    let lp64 = DataModel::for_arch("aarch64");
    assert_eq!(types::class_of_name("long", lp64), TypeClass::Int(8));
}

/// #105: the spellings of an endless loop are one CFG.
#[test]
fn decbench_105_constant_true_loops_are_one_shape() {
    let src = "int a(int);\n\
               int w(int x) { while (1) { x = a(x); if (x) break; } return x; }\n\
               int f(int x) { for (;;) { x = a(x); if (x) break; } return x; }\n\
               int d(int x) { do { x = a(x); if (x) break; } while (1); return x; }\n";
    assert_eq!(graph(src, "w"), graph(src, "f"));
    assert_eq!(graph(src, "w"), graph(src, "d"));
}

/// #112: `restrict`, `volatile` and `_Atomic` do not hide the type under
/// them. Exercised on the path production scores: the tool's reported type
/// strings (`types::compare_evidence`), never the output's C text.
#[test]
fn decbench_112_qualifiers_are_read_through() {
    use freshbench::evidence::{Evidence, Variable};
    let dm = DataModel::for_arch("x86_64");
    let truth = types::Signature {
        params: vec![
            TypeClass::Ptr,
            TypeClass::Int(4),
            TypeClass::Ptr,
            TypeClass::Ptr,
            TypeClass::Ptr,
        ],
        ..Default::default()
    };
    let reported = [
        "const char *restrict",
        "_Atomic int",
        "volatile long *const",
        "char *__restrict",
        "int *volatile",
    ];
    let ev = Evidence {
        variables: reported
            .iter()
            .enumerate()
            .map(|(i, t)| Variable {
                name: format!("p{i}"),
                type_name: t.to_string(),
                arg_index: Some(i as u32),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    for (t, want) in reported.iter().zip(&truth.params) {
        assert_eq!(&types::class_of_type_string(t, dm), want, "{t}");
    }
    let s = types::compare_evidence(&truth, &ev, dm);
    assert!(s.perfect, "{s:?}");
    assert_eq!(s.params_right, 5);
}

/// #119 / #101: two functions with one name are never silently merged; the
/// name maps to nothing rather than to one of them.
#[test]
fn decbench_119_same_named_functions_are_not_merged() {
    let src = "static int helper(int x) { return x; }\n\
               int other(int x) { return x + 1; }\n\
               static int helper(int x) { if (x) return 1; return 2; }\n";
    let tree = csyntax::parse(src).unwrap();
    let defs = csyntax::definitions(&tree, src);
    assert!(defs["helper"].is_none());
    assert!(defs["other"].is_some());
}

/// #120: DWARF references into another compilation unit (`DW_FORM_ref_addr`,
/// GCC LTO) are followed; a type that cannot be read is unknown, never void.
#[test]
fn decbench_120_cross_unit_dwarf_references() {
    let sigs = freshbench::dwarf::signatures(&fixture("dwarf/gcc16_lto_aarch64.elf")).unwrap();
    // `double scale(const struct pt *, unsigned char)` with one int local
    let scale = sigs
        .values()
        .find(|s| s.ret == Some(TypeClass::Float(8)))
        .expect("scale: before the fix every type in it read as void");
    let mut params = scale.params.clone();
    params.sort();
    let mut want = vec![TypeClass::Ptr, TypeClass::Int(1)];
    want.sort();
    assert_eq!(params, want);
    assert_eq!(scale.locals, [TypeClass::Int(4)]);
    // nothing in the file reads as an all-void function with parameters
    assert!(!sigs
        .values()
        .any(|s| !s.params.is_empty() && s.params.iter().all(|p| *p == TypeClass::Void)));
}

/// #127 (the compile result depends on the compiler): one flag set,
/// `-fpermissive`, made GCC 14+ accept what Clang refuses (Clang ignores the
/// flag), so a row's recompile result depended on which compiler built it.
/// With each compiler's own spelling of the rule, every text here compiles
/// under both or under neither; the last two under neither.
#[test]
fn decbench_127_one_text_compiles_under_gcc_and_clang_or_under_neither() {
    let cases = [
        (
            "implicit declaration and int to pointer",
            "int h(int a){long v=k(a);char *p=v;return *p;}\n",
            true,
        ),
        ("implicit declaration", "int h(int a){return k(a);}\n", true),
        (
            "implicit int",
            "int h(int a){static x=1;return a+x;}\n",
            true,
        ),
        (
            "int to pointer",
            "char *h(long v){char *p=v;return p;}\n",
            true,
        ),
        (
            "pointer to pointer",
            "int *h(long *p){int *q=p;return q;}\n",
            true,
        ),
        (
            "function pointer",
            "typedef int (*F)(int); long g(long); F h(void){F f=g;return f;}\n",
            true,
        ),
        (
            "return without a value",
            "int h(int a){if(a) return; return 1;}\n",
            true,
        ),
        ("return with a value", "void h(int a){return a;}\n", true),
        (
            "unknown type",
            "int h(int a){Foo x = 0; return a + (int)x;}\n",
            false,
        ),
        ("member of an int", "int h(int a){return a->b;}\n", false),
    ];
    for family in ["clang", "gcc"] {
        let Some(tc) = x86_64(family) else { continue };
        for (what, text, ok) in cases {
            let r = compiles(&tc, text);
            assert_eq!(r.compiles, ok, "{family}: {what}: {r:?}");
        }
    }
}
