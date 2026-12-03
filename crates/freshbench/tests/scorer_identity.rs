//! What `score::SCORER` hashes (`scoring_files.rs`, read by `build.rs` too).

use std::collections::BTreeSet;
use std::path::PathBuf;

include!("../scoring_files.rs");

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn src_modules() -> BTreeSet<String> {
    std::fs::read_dir(manifest_dir().join("src"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".rs"))
        .collect()
}

#[test]
fn every_module_is_classified_exactly_once() {
    let scoring: BTreeSet<String> = SCORING.iter().map(|s| s.to_string()).collect();
    let non: BTreeSet<String> = NON_SCORING.iter().map(|s| s.to_string()).collect();
    let recompile: BTreeSet<String> = RECOMPILE.iter().map(|s| s.to_string()).collect();
    assert_eq!(scoring.len(), SCORING.len(), "SCORING lists a file twice");
    assert_eq!(
        non.len(),
        NON_SCORING.len(),
        "NON_SCORING lists a file twice"
    );
    assert_eq!(
        recompile.len(),
        RECOMPILE.len(),
        "RECOMPILE lists a file twice"
    );
    assert!(
        scoring.is_disjoint(&non),
        "a file is in SCORING and NON_SCORING"
    );
    assert!(
        recompile.is_disjoint(&scoring) && recompile.is_disjoint(&non),
        "a RECOMPILE file is in another list"
    );
    let listed: BTreeSet<String> = scoring
        .union(&non)
        .cloned()
        .collect::<BTreeSet<_>>()
        .union(&recompile)
        .cloned()
        .collect();
    assert_eq!(listed, src_modules(), "scoring_files.rs and src/ disagree");
}

#[test]
fn the_modules_that_compute_a_score_are_scoring() {
    for m in [
        "cfg.rs",
        "csyntax.rs",
        "ged.rs",
        "joern.rs",
        "evidence.rs",
        "types.rs",
        "dwarf.rs",
        "score.rs",
        "dataset.rs",
        "rows.rs",
        "prepare.rs",
        "language.rs",
    ] {
        assert!(SCORING.contains(&m), "{m} computes what a row contains");
    }
    for m in [
        "report.rs",
        "main.rs",
        "telemetry.rs",
        "policy.rs",
        "sweep.rs",
        "speed.rs",
    ] {
        assert!(NON_SCORING.contains(&m), "{m} only reads or presents rows");
    }
}

const LOCK: &str = r#"
[[package]]
name = "gimli"
version = "0.33.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaa"
dependencies = [
 "stable_deref_trait",
]

[[package]]
name = "gimli"
version = "0.34.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "ggg"

[[package]]
name = "stable_deref_trait"
version = "1.2.1"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "sss"

[[package]]
name = "rust-joern"
version = "0.1.0"
dependencies = [
 "serde",
 "gimli 0.34.0",
]

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "ser"

[[package]]
name = "clap"
version = "4.6.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "ccc"
dependencies = [
 "serde",
]
"#;

#[test]
fn the_lock_closure_follows_dependencies_and_nothing_else() {
    let c = lock_closure(LOCK, &["gimli", "rust-joern"]);
    assert_eq!(
        c,
        [
            "gimli 0.33.0 aaa",
            "gimli 0.34.0 ggg",
            "rust-joern 0.1.0 ",
            "serde 1.0.0 ser",
            "stable_deref_trait 1.2.1 sss",
        ]
    );
    // a root only: its own dependencies, not the crates that merely share one
    assert_eq!(lock_closure(LOCK, &["serde"]), ["serde 1.0.0 ser"]);
    assert!(lock_closure(LOCK, &["no-such-crate"]).is_empty());
}

#[test]
fn a_dependency_with_a_version_selects_that_version_only() {
    // rust-joern names "gimli 0.34.0": the 0.33.0 package is not its dependency
    let c = lock_closure(LOCK, &["rust-joern"]);
    assert!(c.contains(&"gimli 0.34.0 ggg".to_string()));
    assert!(!c.iter().any(|l| l.starts_with("gimli 0.33.0")), "{c:?}");
}

#[test]
fn a_version_bump_of_a_scoring_crate_changes_the_closure_an_unrelated_one_does_not() {
    let base = lock_closure(LOCK, SCORING_CRATES);
    let bump_gimli = LOCK.replace("version = \"0.34.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"ggg\"", "version = \"0.35.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"hhh\"");
    assert_ne!(lock_closure(&bump_gimli, SCORING_CRATES), base);
    let bump_clap = LOCK
        .replace("version = \"4.6.0\"", "version = \"4.7.0\"")
        .replace("\"ccc\"", "\"ddd\"");
    assert_eq!(lock_closure(&bump_clap, SCORING_CRATES), base);
}

#[test]
fn the_real_lock_has_every_scoring_crate_and_leaves_the_cli_out() {
    let lock = std::fs::read_to_string(manifest_dir().join("../../Cargo.lock")).unwrap();
    let c = lock_closure(&lock, SCORING_CRATES);
    for krate in SCORING_CRATES {
        assert!(
            c.iter().any(|l| l.starts_with(&format!("{krate} "))),
            "{krate} missing from the closure"
        );
    }
    // object inflates compressed DWARF sections with flate2: it does count
    assert!(
        c.iter().any(|l| l.starts_with("flate2 ")),
        "flate2 is object's dependency"
    );
    for krate in ["clap", "sentry", "sha2", "tempfile", "anyhow"] {
        assert!(
            !c.iter().any(|l| l.starts_with(&format!("{krate} "))),
            "{krate} is not a scoring dependency"
        );
    }
}

#[test]
fn dependency_lines_are_those_of_scoring_crates() {
    let manifest = "[package]\nname = \"x\"\n\n[dependencies]\nclap = \"4\"\ngimli = { version = \"0.33\", features = [\"read\"] }\nobject = \"0.39\"\n\n[dev-dependencies]\nobject = { version = \"0.39\", features = [\"write\"] }\n";
    assert_eq!(
        scoring_dependency_lines(manifest, SCORING_CRATES),
        [
            "gimli = { version = \"0.33\", features = [\"read\"] }",
            "object = \"0.39\""
        ]
    );
}

fn lang_dir_files() -> BTreeSet<String> {
    std::fs::read_dir(manifest_dir().join("src/lang"))
        .unwrap()
        .map(|e| format!("lang/{}", e.unwrap().file_name().into_string().unwrap()))
        .collect()
}

#[test]
fn every_language_file_is_listed_for_exactly_one_language() {
    let mut listed = Vec::new();
    for (_, files) in LANG_SCORING {
        listed.extend(files.iter().map(|f| f.to_string()));
    }
    let set: BTreeSet<String> = listed.iter().cloned().collect();
    assert_eq!(set.len(), listed.len(), "a language file is listed twice");
    assert_eq!(set, lang_dir_files(), "LANG_SCORING and src/lang disagree");
}

#[test]
fn the_languages_of_the_lists_are_the_languages_of_the_crate() {
    let from_lists: BTreeSet<&str> = LANG_SCORING.iter().map(|(l, _)| *l).collect();
    let from_crates: BTreeSet<&str> = LANG_SCORING_CRATES.iter().map(|(l, _)| *l).collect();
    let all: BTreeSet<&str> = freshbench::language::Language::ALL
        .iter()
        .filter(|l| !l.is_c())
        .map(|l| l.as_str())
        .collect();
    assert_eq!(from_lists, all, "every language but C has its files");
    assert_eq!(from_crates, all);
}

/// The id of C rows hashes `core_labels()` and nothing else (`build.rs`), so
/// this is the statement that no language's code or dependency is in the C
/// hash domain: adding or editing anything of a language cannot move the C id.
#[test]
fn no_language_module_or_crate_is_in_the_c_hash_domain() {
    let core = core_labels();
    assert!(
        core.iter().all(|l| !l.starts_with("src/lang/")),
        "a language file is hashed into the C id: {core:?}"
    );
    for (lang, files) in LANG_SCORING {
        for f in files.iter() {
            assert!(!SCORING.contains(f), "{lang}: {f} is in SCORING");
            assert!(!NON_SCORING.contains(f), "{lang}: {f} is in NON_SCORING");
            assert!(!RECOMPILE.contains(f), "{lang}: {f} is in RECOMPILE");
            assert!(
                !core.contains(&format!("src/{f}")),
                "{lang}: {f} is in the core labels"
            );
        }
    }
    for (lang, crates) in LANG_SCORING_CRATES {
        for c in crates.iter() {
            assert!(
                !SCORING_CRATES.contains(c),
                "{lang}: crate {c} is a core scoring crate"
            );
            assert!(!core.contains(&format!("crate/{c}")));
        }
    }
    // and what a language adds is its own and nobody else's
    for (a, _) in LANG_SCORING {
        for (b, _) in LANG_SCORING {
            if a != b {
                let (la, lb) = (lang_labels(a), lang_labels(b));
                assert!(
                    la.iter().all(|x| !lb.contains(x)),
                    "{a} and {b} share a label"
                );
            }
        }
        assert!(!lang_labels(a).is_empty());
    }
}

/// The real lock: a language's own crates are not in the closure the C id
/// hashes (the test is vacuous while a language has no crate; it starts to
/// bite when the first one is added).
#[test]
fn the_c_lock_closure_has_no_language_crate() {
    let lock = std::fs::read_to_string(manifest_dir().join("../../Cargo.lock")).unwrap();
    let c = lock_closure(&lock, SCORING_CRATES);
    for (lang, crates) in LANG_SCORING_CRATES {
        for krate in crates.iter() {
            assert!(
                !c.iter().any(|l| l.starts_with(&format!("{krate} "))),
                "{lang}: {krate} is in the C closure"
            );
        }
    }
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dst = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &dst);
        } else {
            std::fs::copy(e.path(), dst).unwrap();
        }
    }
}

/// RFC 8.4.3, the real one: the C id is recomputed by the code `build.rs`
/// runs (`hashing::core_hash`) on a copy of the tree. A throwaway file under
/// `src/lang/` and an edit of a language's own file do not move it; an edit
/// of a shared file does; and the language's own hash moves with its file and
/// with no other language's.
#[test]
fn a_file_under_lang_does_not_move_the_c_id() {
    let d = tempfile::tempdir().unwrap();
    let (src, joern) = (d.path().join("src"), d.path().join("joern"));
    copy_tree(&manifest_dir().join("src"), &src);
    copy_tree(&manifest_dir().join("../rust-joern/src"), &joern);
    let m = std::fs::read_to_string(manifest_dir().join("Cargo.toml")).unwrap();
    let l = std::fs::read_to_string(manifest_dir().join("../../Cargo.lock")).unwrap();
    let core = |s: &std::path::Path| hashing::core_hash(s, &joern, &m, &l);
    let base = core(&src);
    // what this build was compiled with is what the code computes
    assert_eq!(base, env!("FRESHBENCH_SCORER_SRC"));
    let (cpp, go) = (
        hashing::lang_hash("cpp", &src, &m, &l),
        hashing::lang_hash("go", &src, &m, &l),
    );
    std::fs::write(src.join("lang/zz_throwaway.rs"), "pub fn x() {}\n").unwrap();
    let mut cpp_rs = std::fs::read_to_string(src.join("lang/cpp.rs")).unwrap();
    cpp_rs.push_str("\n// an edit of the cpp module\n");
    std::fs::write(src.join("lang/cpp.rs"), cpp_rs).unwrap();
    assert_eq!(core(&src), base, "a language file moved the C id");
    assert_ne!(hashing::lang_hash("cpp", &src, &m, &l), cpp);
    assert_eq!(hashing::lang_hash("go", &src, &m, &l), go);
    // the control: a shared file does move it
    let mut cs = std::fs::read_to_string(src.join("csyntax.rs")).unwrap();
    cs.push_str("\n// an edit of a shared file\n");
    std::fs::write(src.join("csyntax.rs"), cs).unwrap();
    assert_ne!(core(&src), base);
}

/// DecBench #69/#127 (a metric definition changed and old results stayed in
/// the table): the recompile metric's files have their own hash. An edit of
/// recompile.rs moves it and not the C id, so the rows keep theirs; an edit of
/// a SCORING file moves the C id, which the recompile id contains
/// (`recompile::recompile_id`), so its side files move with the rows.
#[test]
fn recompile_rs_moves_the_recompile_hash_and_not_the_c_id() {
    assert_eq!(RECOMPILE, ["recompile.rs"]);
    assert!(!SCORING.contains(&"recompile.rs") && !NON_SCORING.contains(&"recompile.rs"));
    let d = tempfile::tempdir().unwrap();
    let (src, joern) = (d.path().join("src"), d.path().join("joern"));
    copy_tree(&manifest_dir().join("src"), &src);
    copy_tree(&manifest_dir().join("../rust-joern/src"), &joern);
    let m = std::fs::read_to_string(manifest_dir().join("Cargo.toml")).unwrap();
    let l = std::fs::read_to_string(manifest_dir().join("../../Cargo.lock")).unwrap();
    let core = |s: &std::path::Path| hashing::core_hash(s, &joern, &m, &l);
    let (c, r) = (core(&src), hashing::recompile_hash(&src));
    assert_eq!(r, env!("FRESHBENCH_RECOMPILE_SRC"));
    let id = freshbench::recompile::recompile_id();
    assert!(id.starts_with(freshbench::score::SCORER), "{id}");
    assert!(id.ends_with(&format!(".recompile+{r}")), "{id}");
    let mut rc = std::fs::read_to_string(src.join("recompile.rs")).unwrap();
    rc.push_str("\n// an edit of the recompile metric\n");
    std::fs::write(src.join("recompile.rs"), rc).unwrap();
    assert_eq!(core(&src), c, "recompile.rs moved the C id");
    assert_ne!(hashing::recompile_hash(&src), r);
}
