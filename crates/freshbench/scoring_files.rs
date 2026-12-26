// What `score::SCORER` hashes. Included by `build.rs` (which computes the hash)
// and by `tests/scorer_identity.rs` (which checks this file against `src/`), so
// both read one definition.
//
// A change to a SCORING file, to `crates/rust-joern/src`, or to the resolved
// version of a crate in SCORING_CRATES' closure gives every row a new scorer
// id, and a published table must then be rescored in full. A change to a
// RECOMPILE file gives every recompile line a new recompile id (which also
// holds the scorer id), and its side files must be regenerated. A change to a
// NON_SCORING file does neither. Every `.rs` file of `src/` is in exactly one
// of the three lists; build.rs refuses a file in none, so a new module cannot
// be left out silently.

/// Files whose code decides what a row contains: the CFG families, GED, the
/// evidence checked against DWARF, the ground truth and the row contract.
pub const SCORING: &[&str] = &[
    "boundaries.rs",
    "cfg.rs",
    // which units of a corpus are rows
    "corpus.rs",
    "csyntax.rs",
    "dataset.rs",
    "dwarf.rs",
    "evidence.rs",
    "ged.rs",
    // the identity a row carries and the map from name keys to it
    "identity.rs",
    "joern.rs",
    // the languages and the match that sends a language to its module
    "language.rs",
    "manifest.rs",
    "prepare.rs",
    // constants, strings, imported calls and member accesses kept
    "recovery.rs",
    "rows.rs",
    "score.rs",
    "taxonomy.rs",
    "truth.rs",
    "types.rs",
];

/// What each language's id hashes besides the core: its own files under
/// `src/lang/` (paths relative to `src/`). A file under `src/lang/` is in
/// exactly one of these lists and in neither SCORING nor NON_SCORING, so the
/// code of one language can never move another language's id, and above all
/// never the C id. `lang` below is the name in `Language::as_str`.
pub const LANG_SCORING: &[(&str, &[&str])] = &[
    (
        "cpp",
        &[
            "lang/cpp.rs",
            "lang/cpp_cfg.rs",
            "lang/cpp_prepare.rs",
            "lang/cpp_select.rs",
            "lang/cpp_syntax.rs",
        ],
    ),
    ("go", &["lang/go.rs", "lang/go_cfg.rs", "lang/go_prepare.rs"]),
    ("rust", &["lang/rust.rs", "lang/rust_abi.rs", "lang/rust_cfg.rs", "lang/rust_mir.rs", "lang/rust_prepare.rs"]),
];

/// Crates a language's reference needs that C does not: their locked versions
/// (and those of their dependencies) enter that language's id only.
pub const LANG_SCORING_CRATES: &[(&str, &[&str])] =
    &[("cpp", &["tree-sitter-cpp"]), ("go", &["tree-sitter-go"]), ("rust", &[])];

/// The labels of everything the C scorer id hashes, in hash order: SCORING
/// files, the vendored Joern port, the scoring crates. `build.rs` hashes
/// exactly these (with their contents), and `tests/scorer_identity.rs`
/// asserts no language's file or crate is among them.
pub fn core_labels() -> Vec<String> {
    let mut v: Vec<String> = SCORING.iter().map(|n| format!("src/{n}")).collect();
    v.sort();
    v.push("crates/rust-joern/src".to_string());
    v.extend(SCORING_CRATES.iter().map(|c| format!("crate/{c}")));
    v
}

/// The labels a language adds to the core ones.
pub fn lang_labels(lang: &str) -> Vec<String> {
    let mut v = Vec::new();
    for (l, files) in LANG_SCORING {
        if *l == lang {
            v.extend(files.iter().map(|n| format!("src/{n}")));
        }
    }
    for (l, crates) in LANG_SCORING_CRATES {
        if *l == lang {
            v.extend(crates.iter().map(|c| format!("crate/{c}")));
        }
    }
    v.sort();
    v
}

/// Files whose code decides a recompile result and nothing else: the
/// recompile metric's definition (`recompile::recompile_id`, the scorer id
/// plus a hash of these). Outside the scorer id, so a change to the metric
/// moves its side files only and the rows keep their id; a recompile line
/// carries the id and `load_table` refuses lines of two ids.
pub const RECOMPILE: &[&str] = &["recompile.rs"];

/// Files that cannot change a score: aggregation and publication policy, the
/// CLI, telemetry, run bookkeeping.
pub const NON_SCORING: &[&str] = &[
    // the charts and tabs of the leaderboard page
    "dashboard.rs",
    // runs tools and reads what they print; the failure category of a no-output
    // row (`failure_kind`) moved to taxonomy.rs, which is SCORING
    "adapters.rs",
    // the site's about pages and the ranking summary to copy
    "about.rs",
    "bands.rs",
    // which eligible functions of a C corpus are rows under its rule, applied to
    // the tree prepare.rs wrote; the corpus manifest pins the result
    "c_rows.rs",
    "callsites.rs",
    "clones.rs",
    // project code bytes of a binary, read to set size bands; selects nothing
    "code_bytes.rs",
    // D1 source data-flow experiment, own definition id
    "data_flow.rs",
    // the typed analysis export (tracks) a tool prints beside its function list
    "export.rs",
    // the site's at-a-glance charts
    "glance.rs",
    "headroom.rs",
    // the site's strings in every language (report and sample pages)
    "i18n.rs",
    "internal.rs",
    "intervals.rs",
    "lib.rs",
    "main.rs",
    // Auxiliary non-C recovery research, never ranked.
    "multilang_research.rs",
    // the pilot corpora's reading, manifest check and assembly; what is a row is
    // decided in lang/
    "pilot.rs",
    "policy.rs",
    "profile.rs",
    "provenance.rs",
    // the qualification run of a tool for a language
    "qualify.rs",
    // read-only quality diagnostics, versioned separately from the scorer
    "quality.rs",
    // RE tool track R5, robustness and cost, and the tracks page: its own
    // id (`r5::track_scorer_id`, RFC D14), never part of SCORER or the harness
    "r5.rs",
    "report.rs",
    // RE-track truth packs (re-truth build): own id, track_truth_id; not a harness file
    "retruth.rs",
    "retruth_image.rs",
    "reuse.rs",
    "sample.rs",
    // per-row comparison of two sample runs (the tool-CI action); reads rows only
    "sample_diff.rs",
    // smaller, tool-blind subsets derived from the pinned sample (micro tier)
    "sample_tier.rs",
    // the rotating sample (L3) and the holdout (L4): sample files kept apart from the pinned one
    "sample_rotation.rs",
    // the per-metric, per-function vector of a sample diff; reads rows only
    "metric_delta.rs",
    // is a base/head comparison evidence (provenance of the two sides); reads two small files
    "comparison_evidence.rs",
    // one-page HTML of a sample diff, the version-rank history and their shared page kit
    "diff_view.rs",
    // the developer dashboard (`dev report`): lays out a diff's metric delta, computes nothing
    "dev_dashboard.rs",
    // one page per function, base against head, from two rows and the metric delta
    "inspector.rs",
    // splits a reported GED into the size gap and the rest, from the sizes a row carries
    "cfg_breakdown.rs",
    // per build (arch, compiler, optimisation), the verdicts the metric delta already decided
    "cells.rs",
    // the dashboard's Builds page: two maps and a table of those cells
    "build_heatmap.rs",
    // the quality log: one record of a tool's rows per commit, and how its metrics moved between them
    // the D1 / D2 pilots' reports, base against head, over the pairs of a manifest
    "diagnostics_delta.rs",
    // the dashboard's Diagnostics page
    "diagnostics_view.rs",
    "quality_log.rs",
    // the dashboard's Commits page: the trend of each metric over the log
    "quality_view.rs",
    // the RE tracks (run status, function starts, cost), base against head, and the dashboard's Tracks page
    "re_track_delta.rs",
    "re_track_view.rs",
    // readability of the printed C (goto, nesting, size, temporaries, casts), base against head: diagnostics, never a score
    "readability.rs",
    "history.rs",
    "viewkit.rs",
    // D5 static verifier, own definition id
    "semantic_equivalence.rs",
    "shard.rs",
    "speed.rs",
    "sweep.rs",
    "telemetry.rs",
    // D2 declared layout experiment, own definition id
    "type_layout.rs",
    // RE track R6 (pilot, docs/rfc-debug-tracks.md): the truth is part of a re-truth
    // pack (its rules are in track_truth_id), the scorer has no scored row
    "unwind.rs",
    // dynamic track (pilot, docs/rfc-dynamic-analysis.md): scores records the
    // sandboxed emulator and a debugger wrote; its own statuses, not rows.rs
    "dynamic.rs",
    // reads the dynamic track's run records into dynamic.rs; executes nothing
    "dynamic_run.rs",
    // RE track R7 (pilot, docs/rfc-debug-tracks.md): as unwind.rs
    "varloc.rs",
];

/// Crates whose code computes a score: C parsing, DWARF, ELF/object reading,
/// x86 decoding and the vendored Joern port. Their resolved versions in
/// Cargo.lock, and those of everything they depend on, are part of the scorer
/// id; no other crate's version is (a bump of clap, sentry or sha2 cannot
/// change a score).
pub const SCORING_CRATES: &[&str] = &[
    "gimli",
    "iced-x86",
    "object",
    "rust-joern",
    "tree-sitter",
    "tree-sitter-c",
];

/// One line per package in the closure of `roots` in a Cargo.lock, sorted:
/// `name version checksum` (a path package has no checksum). A dependency
/// written `"name"` stands for every version of that name in the lock; one
/// written `"name version"` for that version.
pub fn lock_closure(lock: &str, roots: &[&str]) -> Vec<String> {
    struct Package<'a> {
        name: &'a str,
        version: &'a str,
        checksum: &'a str,
        deps: Vec<&'a str>,
    }
    let mut packages: Vec<Package> = Vec::new();
    let mut in_deps = false;
    for line in lock.lines() {
        if line == "[[package]]" {
            packages.push(Package { name: "", version: "", checksum: "", deps: Vec::new() });
            in_deps = false;
            continue;
        }
        let Some(p) = packages.last_mut() else { continue };
        let value = |key: &str| {
            line.strip_prefix(key)
                .and_then(|r| r.strip_prefix(" = \""))
                .and_then(|r| r.strip_suffix('"'))
        };
        if let Some(v) = value("name") {
            p.name = v;
        } else if let Some(v) = value("version") {
            p.version = v;
        } else if let Some(v) = value("checksum") {
            p.checksum = v;
        } else if line.starts_with("dependencies = [") {
            in_deps = !line.ends_with(']');
        } else if in_deps {
            if line == "]" {
                in_deps = false;
            } else if let Some(d) = line.trim().trim_end_matches(',').strip_prefix('"') {
                p.deps.push(d.trim_end_matches('"'));
            }
        }
    }
    let mut seen = vec![false; packages.len()];
    let mut todo: Vec<usize> = (0..packages.len())
        .filter(|&i| roots.contains(&packages[i].name))
        .collect();
    while let Some(i) = todo.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        for dep in &packages[i].deps {
            let mut parts = dep.split(' ');
            let name = parts.next().unwrap_or("");
            let version = parts.next();
            for (j, q) in packages.iter().enumerate() {
                if q.name == name && version.is_none_or(|v| q.version == v) && !seen[j] {
                    todo.push(j);
                }
            }
        }
    }
    let mut out: Vec<String> = packages
        .iter()
        .zip(&seen)
        .filter(|(_, &s)| s)
        .map(|(p, _)| format!("{} {} {}", p.name, p.version, p.checksum))
        .collect();
    out.sort();
    out
}

/// The `[dependencies]` lines of a crate manifest that name a scoring crate:
/// their version requirement and feature list decide what the crate compiles.
pub fn scoring_dependency_lines(manifest: &str, roots: &[&str]) -> Vec<String> {
    let mut in_deps = false;
    let mut out = Vec::new();
    for line in manifest.lines() {
        if line.starts_with('[') {
            in_deps = line.trim() == "[dependencies]";
        } else if in_deps {
            let key = line.split('=').next().unwrap_or("").trim();
            if roots.contains(&key) {
                out.push(line.trim().to_string());
            }
        }
    }
    out.sort();
    out
}

/// What the scorer ids hash, in one place, so `build.rs` and the tests run the
/// same code (`tests/scorer_identity.rs` recomputes ids on a copy of the tree).
#[allow(dead_code)]
pub mod hashing {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};

    pub fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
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

    pub fn read(f: &Path) -> Vec<u8> {
        // line endings normalized so a Windows checkout hashes the same
        std::fs::read(f)
            .unwrap_or_else(|e| panic!("read {}: {e}", f.display()))
            .into_iter()
            .filter(|&b| b != b'\r')
            .collect()
    }

    pub fn text(f: &Path) -> String {
        String::from_utf8(read(f)).unwrap_or_else(|e| panic!("{}: {e}", f.display()))
    }

    struct Parts(Sha256);

    impl Parts {
        fn part(&mut self, label: &str, bytes: &[u8]) {
            self.0.update(label.as_bytes());
            self.0.update([0]);
            self.0.update(bytes);
            self.0.update([0]);
        }

        fn hex(self) -> String {
            self.0.finalize()[..8]
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        }
    }

    /// The hash of the C id: the SCORING files of `src`, the vendored Joern
    /// port's sources, the manifest lines and lock entries of the scoring
    /// crates. Nothing of `src/lang/` is read.
    pub fn core_hash(src: &Path, joern: &Path, manifest: &str, lock: &str) -> String {
        let mut p = Parts(Sha256::new());
        let mut scoring: Vec<&str> = SCORING.to_vec();
        scoring.sort();
        for n in scoring {
            p.part(&format!("src/{n}"), &read(&src.join(n)));
        }
        let mut files = Vec::new();
        rs_files(joern, &mut files);
        files.sort();
        for f in &files {
            let rel = f.strip_prefix(joern).unwrap();
            p.part(&format!("rust-joern/{}", rel.display()), &read(f));
        }
        for l in scoring_dependency_lines(manifest, SCORING_CRATES) {
            p.part("dependency", l.as_bytes());
        }
        for l in lock_closure(lock, SCORING_CRATES) {
            p.part("locked", l.as_bytes());
        }
        p.hex()
    }

    /// The hash the recompile id adds to the scorer id: the RECOMPILE files.
    pub fn recompile_hash(src: &Path) -> String {
        let mut p = Parts(Sha256::new());
        let mut files: Vec<&str> = RECOMPILE.to_vec();
        files.sort();
        for n in files {
            p.part(&format!("src/{n}"), &read(&src.join(n)));
        }
        p.hex()
    }

    /// The hash a language adds: its own files and crates, nothing else's.
    pub fn lang_hash(lang: &str, src: &Path, manifest: &str, lock: &str) -> String {
        let mut p = Parts(Sha256::new());
        for (l, files) in LANG_SCORING {
            if *l == lang {
                let mut files: Vec<&str> = files.to_vec();
                files.sort();
                for n in files {
                    p.part(&format!("src/{n}"), &read(&src.join(n)));
                }
            }
        }
        let crates: Vec<&str> = LANG_SCORING_CRATES
            .iter()
            .filter(|(l, _)| *l == lang)
            .flat_map(|(_, c)| c.iter().copied())
            .collect();
        for l in scoring_dependency_lines(manifest, &crates) {
            p.part("dependency", l.as_bytes());
        }
        for l in lock_closure(lock, &crates) {
            p.part("locked", l.as_bytes());
        }
        p.hex()
    }
}
