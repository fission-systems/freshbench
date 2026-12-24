//! Compile-only fixtures using the explicit Go 1.25.5 toolchain. The emitted
//! ELFs are read as data and never executed. Run with FRESHBENCH_GO=<go path>.
use freshbench::lang::go::types_applicable;
use freshbench::types::{compare_evidence, DataModel, TypeClass::*};
use std::process::Command;

#[test]
fn pinned_go_dwarf_roles_and_scalar_applicability() {
    let Some(go) = std::env::var_os("FRESHBENCH_GO") else {
        eprintln!("SKIPPED: set FRESHBENCH_GO to Go 1.25.5");
        return;
    };
    let version = Command::new(&go).arg("version").output().unwrap();
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("go version go1.25.5 "));
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("main.go");
    std::fs::write(&src, include_str!("fixtures/go/signatures.go")).unwrap();
    for (arch, fb_arch) in [("amd64", "x86_64"), ("arm64", "aarch64")] {
        let bin = tmp.path().join(arch);
        let result = Command::new(&go)
            .env("CGO_ENABLED", "0")
            .env("GOOS", "linux")
            .env("GOARCH", arch)
            .env("GOTOOLCHAIN", "local")
            .env("GOPROXY", "off")
            .env("GOWORK", "off")
            .args(["build", "-gcflags=all=-N -l", "-o"])
            .arg(&bin)
            .arg(&src)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let data = std::fs::read(bin).unwrap();
        let subs = freshbench::dwarf::subprograms(&data).unwrap();
        let sigs = freshbench::dwarf::signatures(&data).unwrap();
        let signature = |name: &str| {
            let s = subs
                .iter()
                .find(|s| s.name.as_deref() == Some(name))
                .unwrap();
            &sigs[&s.entry]
        };
        let scalar = signature("main.scalar");
        assert_eq!(scalar.params, [Int(4), Int(8), Ptr]);
        assert_eq!(scalar.ret, Some(Int(8)));
        assert!(types_applicable(scalar));
        let missing = compare_evidence(scalar, &Default::default(), DataModel::for_arch(fb_arch));
        assert!(!missing.perfect);
        let multi = signature("main.multi");
        assert_eq!(multi.params, [Int(8)]);
        assert_eq!(multi.ret, Some(Unknown));
        assert!(!types_applicable(multi));
        let agg = signature("main.aggregates");
        assert_eq!(agg.params, [Struct, Struct, Struct, Struct]);
        assert_eq!(agg.ret, Some(Int(8)));
        assert!(!types_applicable(agg));
        let no = signature("main.noResult");
        assert_eq!(no.params, [Int(8)]);
        assert_eq!(no.ret, Some(Void));
        assert!(types_applicable(no));
        let complex = signature("main.complexArg");
        assert_eq!(complex.params, [Unknown]);
        assert!(!types_applicable(complex));
    }
}

#[test]
fn go_abi_applicability_fails_closed() {
    use freshbench::types::Signature;
    for ty in [Unknown, Void, Struct, Array, Int(0), Int(16), Float(16)] {
        assert!(!types_applicable(&Signature {
            ret: Some(Void),
            params: vec![ty],
            ..Default::default()
        }));
    }
    assert!(!types_applicable(&Signature {
        ret: None,
        params: vec![Int(8)],
        ..Default::default()
    }));
    assert!(!types_applicable(&Signature {
        ret: Some(Struct),
        params: vec![Ptr],
        ..Default::default()
    }));
}

/// The Go version `FRESHBENCH_GO` must be (the pilot and corpus toolchain).
const GO: &str = "go version go1.25.5 ";

/// `fixtures/go/abi.go` for one GOARCH in one corpus configuration (`gc-Nl`:
/// `-gcflags=all=-N -l`; `gc-default`: no flags), compiled only.
fn build_abi(go: &std::ffi::OsStr, dir: &std::path::Path, arch: &str, nl: bool) -> Vec<u8> {
    let src = dir.join("main.go");
    std::fs::write(&src, include_str!("fixtures/go/abi.go")).unwrap();
    let bin = dir.join(format!("{arch}-{}", if nl { "Nl" } else { "default" }));
    let mut cmd = Command::new(go);
    cmd.env("CGO_ENABLED", "0")
        .env("GOOS", "linux")
        .env("GOARCH", arch)
        .env("GOTOOLCHAIN", "local")
        .env("GOPROXY", "off")
        .env("GOWORK", "off")
        .arg("build");
    if nl {
        cmd.arg("-gcflags=all=-N -l");
    }
    let out = cmd.arg("-o").arg(&bin).arg(&src).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read(bin).unwrap()
}

#[test]
fn go_abi_roles_widths_and_shapes_in_both_corpus_configurations() {
    let Some(go) = std::env::var_os("FRESHBENCH_GO") else {
        eprintln!("SKIPPED: set FRESHBENCH_GO to Go 1.25.5");
        return;
    };
    let version = Command::new(&go).arg("version").output().unwrap();
    assert!(String::from_utf8_lossy(&version.stdout).starts_with(GO));
    let tmp = tempfile::tempdir().unwrap();
    for arch in ["amd64", "arm64"] {
        for nl in [true, false] {
            let what = format!("{arch} gc-{}", if nl { "Nl" } else { "default" });
            let data = build_abi(&go, tmp.path(), arch, nl);
            let subs = freshbench::dwarf::subprograms(&data).unwrap();
            let sigs = freshbench::dwarf::signatures(&data).unwrap();
            let sig = |name: &str| {
                let s = subs
                    .iter()
                    .find(|s| s.name.as_deref() == Some(name))
                    .unwrap_or_else(|| panic!("{what}: no subprogram {name}"));
                (sigs[&s.entry].clone(), what.clone())
            };
            let check = |name: &str, params: &[freshbench::types::TypeClass], ret, applicable| {
                let (s, what) = sig(name);
                assert_eq!(s.params, params, "{what} {name}");
                assert_eq!(s.ret, Some(ret), "{what} {name}");
                assert_eq!(types_applicable(&s), applicable, "{what} {name}");
            };
            // every scalar width, in both configurations and both ISAs
            check(
                "main.widths",
                &[
                    Bool,
                    Int(1),
                    Int(2),
                    Int(4),
                    Int(8),
                    Int(8),
                    Int(8),
                    Float(4),
                    Float(8),
                ],
                Float(8),
                true,
            );
            // one machine word each: a pointer, unsafe.Pointer, a map, a channel
            check("main.pointerShaped", &[Ptr, Ptr, Ptr, Ptr], Int(8), true);
            // a func value is one word in the ABI, but its DWARF type is a
            // subroutine type this reader does not classify: not applicable,
            // never a guessed pointer
            check("main.funcArg", &[Unknown], Int(8), false);
            // results never count as inputs; two results are not one return
            check("main.namedResults", &[Int(8)], Unknown, false);
            check("main.unnamedResults", &[Int(8)], Unknown, false);
            // receivers are the first input; a struct receiver is an aggregate
            check("main.T.valueMethod", &[Struct, Int(8)], Int(8), false);
            check("main.(*T).pointerMethod", &[Ptr, Int(8)], Int(8), true);
            // inlined at one call and kept out of line for the function value
            check("main.inlinedToo", &[Int(8), Int(4)], Int(8), true);
            // generic shape instantiations: the dictionary is the first ABI
            // argument; gc-Nl lists `.dict`, gc-default does not (even when the
            // body reads it), so there the signature is incomplete
            for (name, ret) in [
                ("main.unusedDict[go.shape.int]", Int(8)),
                ("main.unusedDict[go.shape.int64]", Int(8)),
                ("main.usedDict[go.shape.int]", Bool),
            ] {
                if nl {
                    check(name, &[Ptr, Int(8)], ret, true);
                } else {
                    check(name, &[Int(8)], Unknown, false);
                }
            }
        }
    }
}

#[test]
fn go_type_evidence_is_scored_position_by_position_against_the_abi() {
    let Some(go) = std::env::var_os("FRESHBENCH_GO") else {
        eprintln!("SKIPPED: set FRESHBENCH_GO to Go 1.25.5");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let data = build_abi(&go, tmp.path(), "amd64", false);
    let subs = freshbench::dwarf::subprograms(&data).unwrap();
    let sigs = freshbench::dwarf::signatures(&data).unwrap();
    let entry = |name: &str| {
        subs.iter()
            .find(|s| s.name.as_deref() == Some(name))
            .unwrap()
            .entry
    };
    let evidence = |types: &[&str], ret: &str| -> freshbench::evidence::Evidence {
        let vars: Vec<_> = types
            .iter()
            .enumerate()
            .map(|(i, t)| serde_json::json!({"name": format!("a{i}"), "type": t, "arg_index": i}))
            .collect();
        serde_json::from_value(serde_json::json!({"variables": vars, "return_type": ret})).unwrap()
    };
    let dm = DataModel::for_arch("x86_64");
    let widths = &sigs[&entry("main.widths")];
    let right = compare_evidence(
        widths,
        &evidence(
            &[
                "bool",
                "unsigned char",
                "short",
                "int",
                "long",
                "unsigned long",
                "unsigned long",
                "float",
                "double",
            ],
            "double",
        ),
        dm,
    );
    assert_eq!((right.params_truth, right.params_right), (9, 9));
    assert!(right.return_right);
    // every argument printed as a 64-bit integer: only the three that are
    let wrong = compare_evidence(widths, &evidence(&["long"; 9], "long"), dm);
    assert_eq!(wrong.params_right, 3);
    assert!(!wrong.return_right && !wrong.perfect);
    // a tool that recovers the dictionary of a gc-default shape function
    // would be charged for it position by position: hence not applicable
    let shape = &sigs[&entry("main.unusedDict[go.shape.int]")];
    let abi = compare_evidence(shape, &evidence(&["void *", "long"], "long"), dm);
    assert_eq!(abi.params_right, 0);
    assert!(!types_applicable(shape));
}

/// m2-go's qualification count (`freshbench pilot count-go`) on what the
/// image's builder records: `build/build_go.py` for linux/amd64 and, with
/// `FB_GO_ARCH=arm64`, linux/arm64. Both builds name their architecture and
/// count the same project functions; a record for another architecture than
/// its environment says is refused, as `prepare-go` refuses it.
#[test]
fn qualification_count_reads_build_go_records_of_both_architectures() {
    let Some(go) = std::env::var_os("FRESHBENCH_GO") else {
        eprintln!("SKIPPED: set FRESHBENCH_GO to Go 1.25.5");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let src = root.join("src");
    std::fs::create_dir_all(src.join("cmd/hello")).unwrap();
    std::fs::write(src.join("go.mod"), "module example.org/hello\n\ngo 1.22\n").unwrap();
    std::fs::write(
        src.join("cmd/hello/main.go"),
        "package main\n\nfunc add(a, b int) int {\n\tif a > b {\n\t\treturn a - b\n\t}\n\treturn a + b\n}\n\nfunc main() { println(add(1, 2)) }\n",
    )
    .unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../build/build_go.py");
    let bin_dir = std::path::Path::new(&go).parent().unwrap().to_owned();
    let path = std::env::join_paths(
        std::iter::once(bin_dir).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let mut counts = Vec::new();
    for (goarch, arch, build) in [
        ("amd64", "x86_64", "gc-Nl"),
        ("arm64", "aarch64", "aarch64-gc-Nl"),
    ] {
        let out = root.join(build);
        let run = Command::new("python3")
            .arg(&script)
            .arg(&src)
            .arg("Nl")
            .arg(&out)
            .env("PATH", &path)
            .env("FB_GO_ARCH", goarch)
            .env("FB_GO_WORK_ROOT", root.join("work"))
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        let c = freshbench::lang::go_prepare::count(&out, &src).unwrap();
        assert_eq!((c.build.as_str(), c.arch.as_str()), (build, arch));
        assert_eq!(c.binaries, 1);
        counts.push(c.eligible_source_functions);
        // the record must say what its environment says
        let record = out.join("build.json");
        let text = std::fs::read_to_string(&record).unwrap();
        let other = if arch == "x86_64" {
            "aarch64"
        } else {
            "x86_64"
        };
        std::fs::write(
            &record,
            text.replace(
                &format!("\"arch\": \"{arch}\""),
                &format!("\"arch\": \"{other}\""),
            ),
        )
        .unwrap();
        assert!(freshbench::lang::go_prepare::count(&out, &src).is_err());
    }
    assert_eq!(counts, vec![2, 2], "main.add and main.main on both");
}

/// Run `program` with `args` and fail with its stderr.
fn run(program: &std::ffi::OsStr, args: &[&std::ffi::OsStr]) {
    let out = Command::new(program).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{program:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn llvm_strip() -> std::ffi::OsString {
    std::env::var_os("FRESHBENCH_LLVM_STRIP").unwrap_or_else(|| "llvm-strip".into())
}

/// Functions of three function bands, all linked in: ten without control flow,
/// ten with one `if` and ten with twelve.
fn banded_program() -> String {
    let mut src = String::from("package main\n\n");
    let mut calls = String::new();
    for i in 0..10 {
        src.push_str(&format!("func flat{i}(a int) int {{ return a + {i} }}\n"));
        src.push_str(&format!(
            "func one{i}(a int) int {{\n\tif a > {i} {{\n\t\ta -= {i}\n\t}}\n\treturn a\n}}\n"
        ));
        src.push_str(&format!("func many{i}(a int) int {{\n"));
        for j in 0..12 {
            src.push_str(&format!("\tif a > {j} {{\n\t\ta += {i}\n\t}}\n"));
        }
        src.push_str("\treturn a\n}\n");
        calls.push_str(&format!("\tprintln(flat{i}(1), one{i}(2), many{i}(3))\n"));
    }
    src.push_str(&format!("func main() {{\n{calls}}}\n"));
    src
}

/// `prepare-go` under m2-go's rule, on a raw corpus built by the image's
/// builder: the row cap is filled by function band, the project code bytes of
/// every binary are recorded, and the built source tree travels with the
/// corpus (M2-D24).
#[test]
fn prepare_go_caps_rows_by_function_band_and_keeps_the_built_source() {
    assembled_rows_are_capped_and_keep_the_built_source("amd64", "x86_64", "gc-Nl");
}

/// The m2-go rule builds AArch64 too.
#[test]
fn prepare_go_reads_an_assembled_aarch64_build() {
    assembled_rows_are_capped_and_keep_the_built_source("arm64", "aarch64", "aarch64-gc-Nl");
}

fn assembled_rows_are_capped_and_keep_the_built_source(goarch: &str, arch: &str, build: &str) {
    let Some(go) = std::env::var_os("FRESHBENCH_GO") else {
        eprintln!("SKIPPED: set FRESHBENCH_GO to Go 1.25.5");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("go.mod"), "module example.org/banded\n\ngo 1.22\n").unwrap();
    std::fs::write(src.join("main.go"), banded_program()).unwrap();
    std::fs::write(src.join("LICENSE"), "MIT\n").unwrap();
    let out = root.join("out");
    let bin_dir = std::path::Path::new(&go).parent().unwrap().to_owned();
    let path = std::env::join_paths(
        std::iter::once(bin_dir).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let built = Command::new("python3")
        .arg(repo.join("build/build_go.py"))
        .arg(&src)
        .arg("Nl")
        .arg(&out)
        .env("PATH", &path)
        .env("FB_GO_ARCH", goarch)
        .env("FB_GO_WORK_ROOT", root.join("work"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("build.json")).unwrap()).unwrap();

    // what a qualification run keeps of this candidate: the screen record, the
    // licence files, the screened tree and the build's snapshot
    let (project, commit) = ("o__banded", "a".repeat(40));
    let job = root.join("artifacts/0");
    let snap = root.join("work-snap/snap").join(build);
    for kind in ["bin", "stripped", "stripped-no-pclntab"] {
        std::fs::create_dir_all(snap.join(kind)).unwrap();
    }
    std::fs::copy(out.join("build.json"), snap.join("build.json")).unwrap();
    std::fs::write(snap.join("postbuild.json"), "{}").unwrap();
    for b in record["binaries"].as_array().unwrap() {
        let name = b["file"].as_str().unwrap();
        let original = snap.join("bin").join(name);
        std::fs::copy(out.join("bin").join(name), &original).unwrap();
        let stripped = snap.join("stripped").join(name);
        run(
            &llvm_strip(),
            &[
                "--strip-all".as_ref(),
                "-o".as_ref(),
                stripped.as_os_str(),
                original.as_os_str(),
            ],
        );
        let variant = snap.join("stripped-no-pclntab").join(name);
        let script = "import pathlib, sys; sys.path.insert(0, sys.argv[1]); import fb_postbuild; \
                      pathlib.Path(sys.argv[3]).write_bytes(fb_postbuild.no_pclntab(pathlib.Path(sys.argv[2]).read_bytes()))";
        run(
            "python3".as_ref(),
            &[
                "-c".as_ref(),
                script.as_ref(),
                repo.join("build").as_os_str(),
                stripped.as_os_str(),
                variant.as_os_str(),
            ],
        );
    }
    for dir in ["screen", "license", "src", &format!("tree-{arch}")] {
        std::fs::create_dir_all(job.join(dir)).unwrap();
    }
    let tar = root.join("snap.tar");
    run(
        "tar".as_ref(),
        &[
            "-cf".as_ref(),
            tar.as_os_str(),
            "-C".as_ref(),
            root.join("work-snap").as_os_str(),
            "snap".as_ref(),
        ],
    );
    run(
        "zstd".as_ref(),
        &[
            "-q".as_ref(),
            tar.as_os_str(),
            "-o".as_ref(),
            job.join(format!("tree-{arch}/snap.tar.zst")).as_os_str(),
        ],
    );
    let tree = job.join("src/src.tar.gz");
    run(
        "tar".as_ref(),
        &[
            "-czf".as_ref(),
            tree.as_os_str(),
            "-C".as_ref(),
            src.as_os_str(),
            "go.mod".as_ref(),
            "main.go".as_ref(),
            "LICENSE".as_ref(),
        ],
    );
    std::fs::write(job.join("license/LICENSE"), "MIT\n").unwrap();
    std::fs::write(
        job.join("screen/screen.json"),
        serde_json::json!({
            "index": 0, "repo": "o/banded", "commit": commit, "license": "MIT",
            "result": "screened", "license_files": ["LICENSE"],
            "tree_sha256": freshbench::manifest::sha256_file(&tree).unwrap(),
            "dependency_license_record": {"dependencies": {}},
        })
        .to_string(),
    )
    .unwrap();
    let rule = root.join("rule.json");
    std::fs::write(
        &rule,
        serde_json::json!({
            "arches": [arch], "compilers": ["gc"], "configs": ["Nl"],
            "license_gate": "github-osi",
        })
        .to_string(),
    )
    .unwrap();
    let chosen = root.join("qualifiers.json");
    std::fs::write(
        &chosen,
        serde_json::json!([{"index": 0, "repo": "o/banded", "commit": commit}]).to_string(),
    )
    .unwrap();
    let raw = root.join("raw");
    let assembled = Command::new("python3")
        .arg(repo.join("build/m2_assemble_go.py"))
        .arg("assemble")
        .args([&rule, &chosen, &root.join("artifacts"), &raw])
        .output()
        .unwrap();
    assert!(
        assembled.status.success(),
        "{}",
        String::from_utf8_lossy(&assembled.stderr)
    );
    let pin = String::from_utf8(assembled.stdout)
        .unwrap()
        .trim()
        .to_owned();

    let opened = freshbench::pilot::open(&raw, &pin).unwrap();
    let cap = freshbench::lang::go_prepare::RowCap {
        rows: 12,
        by_function_band: true,
    };
    let corpus = root.join("corpus");
    let summary =
        freshbench::lang::go_prepare::prepare(&opened, &corpus, &[], "zstd", Some(cap)).unwrap();

    // 31 eligible (30 functions and main), 12 kept: 2 of each band's share of 2,
    // then 6 free places by key
    assert_eq!(summary.stats["eligible_rows"], 31);
    assert_eq!(summary.stats["rows"], 12);
    assert_eq!(summary.stats["x_over_cap"], 19);
    let unit = &summary.units[0];
    assert_eq!(
        (unit.build.as_str(), unit.project.as_str()),
        (build, project)
    );
    assert_eq!((unit.eligible_rows, unit.rows), (31, 12));
    for band in ["straight-line", "3-5", "21-50"] {
        assert!(unit.bands[band].kept >= 2, "{band}: {:?}", unit.bands);
    }
    assert_eq!(unit.bands.values().map(|b| b.eligible).sum::<u64>(), 31);
    assert_eq!(unit.bands.values().map(|b| b.kept).sum::<u64>(), 12);

    let targets: serde_json::Value = serde_json::from_slice(
        &std::fs::read(corpus.join(format!("corpus/truth/{build}/{project}/targets.json")))
            .unwrap(),
    )
    .unwrap();
    let rows: usize = targets["binaries"]
        .as_object()
        .unwrap()
        .values()
        .map(|b| b["functions"].as_array().unwrap().len())
        .sum();
    assert_eq!(rows, 12);

    let code: serde_json::Value = serde_json::from_slice(
        &std::fs::read(corpus.join("corpus/provenance/code-bytes.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(code.as_array().unwrap().len(), 1);
    assert_eq!(code[0]["build"], build);
    assert_eq!(code[0]["project"], project);
    assert_eq!(code[0]["banded"], true);
    assert_eq!(code[0]["project_functions"], 31);

    assert_eq!(
        std::fs::read(corpus.join(format!("corpus/corresponding-source/{project}.tar.zst")))
            .unwrap(),
        std::fs::read(raw.join(format!("sources/{project}.tar.zst"))).unwrap()
    );
    for rel in ["LICENSE", "build/build_go.py", "build/Dockerfile.lang"] {
        assert!(corpus
            .join(format!("corpus/projects/{project}/{rel}"))
            .is_file());
    }
    let listed = freshbench::manifest::read(&corpus.join("manifest.jsonl.gz")).unwrap();
    assert!(
        freshbench::manifest::verify(&corpus.join("corpus"), &listed)
            .unwrap()
            .is_empty()
    );

    // the rest of prepare-m2-go.yml on the same corpus
    let cli = std::path::Path::new(env!("CARGO_BIN_EXE_freshbench"));
    let (data, listed) = (corpus.join("corpus"), corpus.join("manifest.jsonl.gz"));
    let truth = root.join("truth-artifact");
    run(
        cli.as_os_str(),
        &[
            "truth".as_ref(),
            "build".as_ref(),
            data.as_os_str(),
            truth.as_os_str(),
            "--manifest".as_ref(),
            listed.as_os_str(),
        ],
    );
    run(
        cli.as_os_str(),
        &[
            "truth".as_ref(),
            "verify".as_ref(),
            truth.as_os_str(),
            "--manifest".as_ref(),
            listed.as_os_str(),
            "--corpus".as_ref(),
            data.as_os_str(),
        ],
    );
    run(
        cli.as_os_str(),
        &[
            "duplicates".as_ref(),
            data.as_os_str(),
            "--arch".as_ref(),
            arch.as_ref(),
        ],
    );
    // what an evaluate job of a non-C corpus checks before it runs a tool
    let inputs = "import json, sys; sys.path.insert(0, sys.argv[1]); import language_inputs as li; \
                  c = {'language': 'go', 'revision': '0' * 40, 'arches': [sys.argv[4]], 'compilers': ['gc'], 'configs': ['Nl']}; \
                  e = li.entries_for(c, sys.argv[3], sys.argv[5], sys.argv[4], ''); \
                  li.verify(sys.argv[2], e, c, sys.argv[5], sys.argv[4])";
    run(
        "python3".as_ref(),
        &[
            "-c".as_ref(),
            inputs.as_ref(),
            repo.join("ci").as_os_str(),
            data.as_os_str(),
            listed.as_os_str(),
            arch.as_ref(),
            project.as_ref(),
        ],
    );
}
