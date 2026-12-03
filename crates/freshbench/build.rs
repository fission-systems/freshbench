//! FRESHBENCH_SCORER_SRC: sha256 (16 hex) of everything a score depends on, so
//! a change to the CFG builders, GED, parsing, types or the vendored
//! rust-joern changes `score::SCORER`, and with it every score-cache key and
//! the `scorer` of every row. Nobody has to remember to bump a version.
//!
//! What is hashed is listed in `scoring_files.rs`: the SCORING files of `src/`,
//! `crates/rust-joern/src`, the manifest lines and the Cargo.lock entries of
//! the scoring crates and their dependencies. Every `.rs` file of `src/` must
//! be in that file's SCORING, RECOMPILE or NON_SCORING list; this script fails
//! otherwise. FRESHBENCH_RECOMPILE_SRC hashes the RECOMPILE files.

use std::path::PathBuf;

use sha2::{Digest, Sha256};

include!("scoring_files.rs");
use hashing::{read, rs_files, text};

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = here.join("src");
    // every module is classified: a file of `src/lang/` in exactly one
    // language's list, any other in exactly one of SCORING and NON_SCORING
    let mut all = Vec::new();
    rs_files(&src, &mut all);
    let names: Vec<String> = all
        .iter()
        .map(|p| {
            p.strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    let lang_files: Vec<&str> = LANG_SCORING
        .iter()
        .flat_map(|(_, f)| f.iter().copied())
        .collect();
    for n in &names {
        if n.starts_with("lang/") {
            let listed = lang_files.iter().filter(|f| **f == n.as_str()).count()
                + SCORING.contains(&n.as_str()) as usize
                + NON_SCORING.contains(&n.as_str()) as usize
                + RECOMPILE.contains(&n.as_str()) as usize;
            assert!(
                listed == 1,
                "src/{n} must be in exactly one language's list of LANG_SCORING (scoring_files.rs), \
                 and in neither SCORING nor NON_SCORING: a language's code is outside the C id"
            );
            continue;
        }
        let listed = SCORING.contains(&n.as_str()) as u8
            + NON_SCORING.contains(&n.as_str()) as u8
            + RECOMPILE.contains(&n.as_str()) as u8;
        assert!(
            listed == 1,
            "src/{n} must be in exactly one of SCORING, RECOMPILE and NON_SCORING \
             (scoring_files.rs): list it in SCORING if its code can change what a row contains"
        );
    }
    for n in SCORING
        .iter()
        .chain(NON_SCORING)
        .chain(RECOMPILE)
        .chain(lang_files.iter())
    {
        assert!(
            names.iter().any(|m| m == n),
            "scoring_files.rs lists src/{n}, which does not exist"
        );
    }

    let joern = here.join("../rust-joern/src");
    let manifest = here.join("Cargo.toml");
    let lock = here.join("../../Cargo.lock");
    let mut files = Vec::new();
    rs_files(&joern, &mut files);
    for f in SCORING
        .iter()
        .chain(RECOMPILE)
        .map(|n| src.join(n))
        .chain(files)
        .chain(
            LANG_SCORING
                .iter()
                .flat_map(|(_, f)| f.iter().map(|n| src.join(n))),
        )
    {
        println!("cargo:rerun-if-changed={}", f.display());
    }
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rerun-if-changed={}", lock.display());
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", joern.display());
    println!("cargo:rerun-if-changed=scoring_files.rs");
    let (m, l) = (text(&manifest), text(&lock));
    let hex = hashing::core_hash(&src, &joern, &m, &l);
    println!("cargo:rustc-env=FRESHBENCH_SCORER_SRC={hex}");
    // the recompile metric's own files (`recompile::recompile_id`); the
    // scorer id above never reads them
    println!(
        "cargo:rustc-env=FRESHBENCH_RECOMPILE_SRC={}",
        hashing::recompile_hash(&src)
    );
    // one more hash per language: its own files and crates, and nothing of
    // another language's (`score::scorer_of`); the core id never reads it
    for (lang, _) in LANG_SCORING {
        println!(
            "cargo:rustc-env=FRESHBENCH_SCORER_LANG_{}={}",
            lang.to_uppercase(),
            hashing::lang_hash(lang, &src, &m, &l)
        );
    }

    // Run metadata for `FRESHBENCH_PROFILE` (src/profile.rs). None of this is
    // part of the scorer id.
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let version = std::process::Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    println!("cargo:rustc-env=FRESHBENCH_RUSTC={version}");
    let lock_hex: String = Sha256::digest(read(&lock))
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    println!("cargo:rustc-env=FRESHBENCH_LOCK_SHA256={lock_hex}");
    println!(
        "cargo:rustc-env=FRESHBENCH_BUILD_PROFILE={}",
        std::env::var("PROFILE").unwrap_or_default()
    );
}
