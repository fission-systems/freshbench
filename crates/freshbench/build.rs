//! FRESHBENCH_SCORER_SRC: sha256 (16 hex) of everything a score depends on, so
//! a change to the CFG builders, GED, parsing, types or the vendored
//! rust-joern changes `score::SCORER`, and with it every score-cache key and
//! the `scorer` of every row. Nobody has to remember to bump a version.
//!
//! What is hashed is listed in `scoring_files.rs`: the SCORING files of `src/`,
//! `crates/rust-joern/src`, the manifest lines and the Cargo.lock entries of
//! the scoring crates and their dependencies. Every `.rs` file of `src/` must
//! be in that file's SCORING or NON_SCORING list; this script fails otherwise.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

include!("scoring_files.rs");

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut es: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    es.sort();
    for p in es {
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn read(f: &Path) -> Vec<u8> {
    // line endings normalized so a Windows checkout hashes the same
    std::fs::read(f)
        .unwrap_or_else(|e| panic!("read {}: {e}", f.display()))
        .into_iter()
        .filter(|&b| b != b'\r')
        .collect()
}

fn text(f: &Path) -> String {
    String::from_utf8(read(f)).unwrap_or_else(|e| panic!("{}: {e}", f.display()))
}

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = here.join("src");

    // every module is classified
    let mut all = Vec::new();
    rs_files(&src, &mut all);
    let names: Vec<String> = all
        .iter()
        .map(|p| p.strip_prefix(&src).unwrap().to_string_lossy().into_owned())
        .collect();
    for n in &names {
        let listed = SCORING.contains(&n.as_str()) as u8 + NON_SCORING.contains(&n.as_str()) as u8;
        assert!(
            listed == 1,
            "src/{n} must be in exactly one of SCORING and NON_SCORING (scoring_files.rs): \
             list it in SCORING if its code can change what a row contains"
        );
    }
    for n in SCORING.iter().chain(NON_SCORING) {
        assert!(
            names.iter().any(|m| m == n),
            "scoring_files.rs lists src/{n}, which does not exist"
        );
    }

    let mut h = Sha256::new();
    let mut part = |label: &str, bytes: &[u8]| {
        h.update(label.as_bytes());
        h.update([0]);
        h.update(bytes);
        h.update([0]);
    };
    let mut scoring: Vec<&str> = SCORING.to_vec();
    scoring.sort();
    for n in scoring {
        let f = src.join(n);
        println!("cargo:rerun-if-changed={}", f.display());
        part(&format!("src/{n}"), &read(&f));
    }
    let joern = here.join("../rust-joern/src");
    let mut files = Vec::new();
    rs_files(&joern, &mut files);
    files.sort();
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let rel = f.strip_prefix(&joern).unwrap();
        part(&format!("rust-joern/{}", rel.display()), &read(f));
    }
    let manifest = here.join("Cargo.toml");
    let lock = here.join("../../Cargo.lock");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rerun-if-changed={}", lock.display());
    for l in scoring_dependency_lines(&text(&manifest), SCORING_CRATES) {
        part("dependency", l.as_bytes());
    }
    for l in lock_closure(&text(&lock), SCORING_CRATES) {
        part("locked", l.as_bytes());
    }
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", joern.display());
    println!("cargo:rerun-if-changed=scoring_files.rs");
    let hex: String = h.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    println!("cargo:rustc-env=FRESHBENCH_SCORER_SRC={hex}");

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
