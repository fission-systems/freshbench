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
    assert_eq!(scoring.len(), SCORING.len(), "SCORING lists a file twice");
    assert_eq!(
        non.len(),
        NON_SCORING.len(),
        "NON_SCORING lists a file twice"
    );
    assert!(scoring.is_disjoint(&non), "a file is in both lists");
    let listed: BTreeSet<String> = scoring.union(&non).cloned().collect();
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
