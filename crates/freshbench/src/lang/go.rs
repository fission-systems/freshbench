//! The `go` source reference.
//!
//! Not implemented in this build: `SUPPORTED` is false, so a corpus of this
//! language is refused (`Language::ensure_supported`) before anything is scored.
//! The file exists so that the language's code, when it lands, is outside the
//! C scorer id's hash domain (`scoring_files.rs`: `LANG_SCORING`).

/// This build can score rows of this language. In this crate's own tests it
/// can, with a stand-in reference (below): the tests of what a language's
/// hooks do to a row need a language whose hook can say no.
pub const SUPPORTED: bool = cfg!(test);

/// The ground truth of the TU at `root/sp` for `ts` (`dataset::tu_truth_of`).
/// Not reachable while [`SUPPORTED`] is false: `dataset::targets` refuses the
/// corpus first.
pub fn tu_truth(
    _root: &std::path::Path,
    _sp: &str,
    _ts: &[&crate::dataset::Target],
) -> crate::dataset::TuTruth {
    // tests only: the "Go" corpus there is C text read by C's own reference
    #[cfg(test)]
    return crate::dataset::tu_truth(_root, _sp, _ts.iter().map(|t| t.key.function.as_str()));
    #[cfg(not(test))]
    unreachable!("no source reference for this language in this build")
}

/// Tests only: make the hook say "not applicable". A process-global flag: the
/// only test that sets it (`a_language_that_says_not_applicable_...`) resets
/// it, and no other test scores a corpus of this language.
#[cfg(test)]
pub static REJECT_TYPES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// RFC D15: only a scalar ABI signature is applicable. The shared DWARF
/// reader reports multi-result and unsupported ABI signatures as Unknown.
pub fn types_applicable(sig: &crate::types::Signature) -> bool {
    use crate::types::TypeClass;
    #[cfg(test)]
    if REJECT_TYPES.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    let scalar = |c: &TypeClass| {
        matches!(
            c,
            TypeClass::Int(1 | 2 | 4 | 8)
                | TypeClass::Float(4 | 8)
                | TypeClass::Bool
                | TypeClass::Ptr
        )
    };
    sig.params.iter().all(scalar)
        && sig
            .ret
            .as_ref()
            .is_some_and(|r| *r == TypeClass::Void || scalar(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::{write_records, Record};
    use crate::dataset::{self, ScoreCache};
    use crate::evidence::{Evidence, LineMap};
    use crate::rows::MetricStatus;
    use std::process::Command;

    fn have(p: &str) -> bool {
        Command::new(p)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    /// The false branch of RFC D15's hook: when the language says the types
    /// metric does not apply to a signature, the row has no types score, its
    /// status is `not_applicable`, and it is not in the report's `types_rows`;
    /// when it says yes, the same row is scored. Needs `clang` and `ld.lld`
    /// for a real DWARF signature (never run); skipped without them.
    /// Skips (and says so) without `clang` and `ld.lld`; fails instead when
    /// `FRESHBENCH_REQUIRE_TOOLCHAIN` is set, as CI does.
    fn toolchain() -> bool {
        let missing: Vec<&str> = ["clang", "ld.lld"]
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
        eprintln!(
            "SKIPPED: {missing:?} not found (set FRESHBENCH_REQUIRE_TOOLCHAIN to fail instead)"
        );
        false
    }

    /// `dataset`'s test of a corpus of an unsupported language loops over the
    /// languages that are not supported; in this crate's tests this stand-in
    /// makes Go supported, so that loop must still have one: Rust.
    #[test]
    fn the_unsupported_language_loop_is_not_empty() {
        use crate::language::Language;
        let unsupported: Vec<Language> = Language::ALL
            .into_iter()
            .filter(|l| !l.supported())
            .collect();
        assert_eq!(unsupported, [Language::Rust]);
    }

    #[test]
    fn a_language_that_says_not_applicable_gives_a_row_without_types() {
        if !toolchain() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let w = std::fs::canonicalize(d.path()).unwrap();
        std::fs::write(
            w.join("f.c"),
            "int f(int a, int b)\n{\n  if (a && b) return 1;\n  return 0;\n}\n",
        )
        .unwrap();
        for (prog, args) in [
            (
                "clang",
                vec![
                    "--target=x86_64-linux-gnu",
                    "-g",
                    "-O0",
                    "-ffreestanding",
                    "-fno-builtin",
                    "-c",
                    "f.c",
                    "-o",
                    "f.o",
                ],
            ),
            ("ld.lld", vec!["-e", "f", "f.o", "-o", "f.elf"]),
        ] {
            let o = Command::new(prog)
                .args(&args)
                .current_dir(&w)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        let elf = std::fs::read(w.join("f.elf")).unwrap();
        let sub = crate::dwarf::subprograms(&elf)
            .unwrap()
            .into_iter()
            .find(|s| s.name.as_deref() == Some("f"))
            .unwrap();
        let root = w.join("corpus");
        let dir = |p: &str| {
            let x = root.join(p);
            std::fs::create_dir_all(&x).unwrap();
            x
        };
        std::fs::write(dir("binaries/gcc-O0/p").join("bin"), &elf).unwrap();
        std::fs::copy(w.join("f.c"), dir("sources/x86_64/p").join("abcd.f.c")).unwrap();
        let pb = serde_json::json!({
            "language": "go", "project": "p", "arch": "x86_64", "compiler": "gcc",
            "config": "O0", "flags": "", "compiler_version": "",
            "binaries": {"bin": {"sha256": crate::manifest::sha256_bytes(&elf),
                "stripped_sha256": "", "strip_tool": "", "functions": [{
                "name": "f", "source": "f.c", "address": sub.entry, "selection_key": "",
                "tu_sha256": "", "source_path": "sources/x86_64/p/abcd.f.c",
                "die_offset": sub.die_offset, "cu_offset": sub.cu_offset}]}},
        });
        std::fs::write(
            dir("truth/gcc-O0/p").join("targets.json"),
            serde_json::to_vec(&pb).unwrap(),
        )
        .unwrap();
        write_records(
            &root.join("results/t/gcc-O0/p/records.jsonl.gz"),
            &[Record {
                binary: "bin".into(),
                function: "f".into(),
                address: sub.entry,
                code: Some(
                    "int FUN_1(int a, int b)\n{\n  if (a && b) return 1;\n  return 0;\n}\n".into(),
                ),
                error: None,
                evidence: Some(Evidence {
                    line_mappings: vec![LineMap {
                        line: 3,
                        addresses: vec![sub.entry],
                    }],
                    ..Default::default()
                }),
            }],
        )
        .unwrap();
        let score =
            || dataset::rescore(&root, "t", None, 200_000, &ScoreCache::default(), &[]).unwrap();
        let types_rows = |rows: &[crate::rows::Row]| {
            let mut t = crate::rows::Table::new();
            for r in rows {
                t.entry(r.key.clone())
                    .or_default()
                    .insert(r.tool.clone(), r.clone());
            }
            crate::report::summarize(&t, 20).overall["t"].types_rows
        };
        // the language says yes: the signature is checked
        REJECT_TYPES.store(false, std::sync::atomic::Ordering::SeqCst);
        let rows = score();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].types.is_some(), "{:?}", rows[0].tags);
        assert_ne!(rows[0].status().types, MetricStatus::NotApplicable);
        assert_eq!(types_rows(&rows), 1);
        // the language says no: no score, not applicable, not in `types_rows`
        REJECT_TYPES.store(true, std::sync::atomic::Ordering::SeqCst);
        let rows = score();
        REJECT_TYPES.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(rows[0].types.is_none());
        assert_eq!(rows[0].status().types, MetricStatus::NotApplicable);
        assert_eq!(types_rows(&rows), 0);
        assert!(!rows[0].types_perfect(), "never perfect");
        // the rest of the row is untouched
        assert_eq!(rows[0].outcome, crate::rows::Outcome::Scored);
    }
}
