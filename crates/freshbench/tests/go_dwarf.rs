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
