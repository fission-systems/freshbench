//! A multi-language pilot corpus (`pilot-cpp/` of the dataset) as a corpus
//! `freshbench` can score: verified against its manifest, selected and
//! prepared per (build, project), assembled into one corpus root.
//!
//! The pilot is a raw build: sources, unstripped and stripped binaries, the
//! preprocessed TUs, build logs, a toolchain record and a manifest with the
//! sha256 of every file. It has no selection and no truth; this is where they
//! are made, by `lang::cpp_prepare`, from the unstripped binaries' DWARF and
//! the TUs. Nothing in it is executed.
//!
//! The manifest is the pilot's own, so it proves the files are the ones that
//! were uploaded, not that they are the ones the owner meant: the manifest's
//! sha256 (uncompressed) is pinned from outside, as for a truth artifact, and
//! [`open`] refuses any other.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::lang::cpp_prepare;
use crate::{corpus, manifest, truth};

/// The manifest file of a pilot.
pub const MANIFEST: &str = "manifest.jsonl.gz";

/// A pilot whose files were checked against its pinned manifest.
#[derive(Debug)]
pub struct Opened {
    pub root: PathBuf,
    /// sha256 of the uncompressed manifest (the pin)
    pub manifest_sha256: String,
    /// files the manifest lists, all present with their size and sha256
    pub files: usize,
}

/// Check the pilot at `root` against its manifest, which must have sha256
/// `pin`. Every listed file must be present with its size and sha256, and no
/// file may be unlisted (the manifest itself is the one file it cannot list).
pub fn open(root: &Path, pin: &str) -> Result<Opened> {
    let path = root.join(MANIFEST);
    let sha = truth::manifest_sha256(&path)
        .with_context(|| format!("read the manifest {}", path.display()))?;
    ensure!(
        sha == pin,
        "the manifest of {} has sha256 {sha} but {pin} is pinned",
        root.display()
    );
    let entries = manifest::read(&path)?;
    let mut problems = manifest::verify(root, &entries)?;
    problems.retain(|p| p != &format!("unlisted {MANIFEST}"));
    if !problems.is_empty() {
        bail!(
            "{} does not match its manifest ({} problems), e.g. {}",
            root.display(),
            problems.len(),
            problems[..problems.len().min(5)].join("; ")
        );
    }
    Ok(Opened {
        root: root.to_path_buf(),
        manifest_sha256: sha,
        files: entries.len(),
    })
}

#[derive(Deserialize)]
struct BuildJson {
    compiler: String,
    config: String,
    #[serde(default)]
    flags: String,
    #[serde(default)]
    arch: Option<String>,
    work_dir: String,
    #[serde(default)]
    cc_fb_version: Option<String>,
    #[serde(default)]
    cc_version: String,
    binaries: Vec<BuildBinary>,
}

#[derive(Deserialize)]
struct BuildBinary {
    file: String,
}

impl Opened {
    /// Every (build, project) the pilot built, sorted: the directories of
    /// `builds/` that hold a `build.json`.
    pub fn units(&self) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        let builds = self.root.join("builds");
        for b in sorted_dirs(&builds)? {
            for p in sorted_dirs(&builds.join(&b))? {
                if builds.join(&b).join(&p).join("build.json").exists() {
                    out.push((b.clone(), p));
                }
            }
        }
        Ok(out)
    }
}

fn sorted_dirs(p: &Path) -> Result<Vec<String>> {
    let mut v: Vec<String> = std::fs::read_dir(p)
        .with_context(|| format!("read_dir {}", p.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    Ok(v)
}

/// Decompress `archive` (`.tar.zst`) into `dir` with the `zstd` and `tar`
/// programs: the pilot's preprocessed TUs and sources are archives, and a
/// pure-Rust decoder is not a dependency of this crate.
pub fn extract(zstd: &str, archive: &Path, dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut z = Command::new(zstd)
        .arg("-dc")
        .arg(archive)
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("run {zstd} (needed to read {})", archive.display()))?;
    let tar = Command::new("tar")
        .args(["-xf", "-", "-C"])
        .arg(dir)
        .stdin(z.stdout.take().context("no pipe from zstd")?)
        .status()
        .context("run tar")?;
    let zs = z.wait()?;
    ensure!(
        zs.success() && tar.success(),
        "extracting {} failed (zstd {zs}, tar {tar})",
        archive.display()
    );
    Ok(())
}

/// What preparing one (build, project) did.
#[derive(Debug, Serialize)]
pub struct UnitSummary {
    pub build: String,
    pub project: String,
    pub stats: BTreeMap<String, u64>,
    /// source functions that are not rows, with the reason
    pub refused: Vec<crate::lang::cpp_select::Refused>,
    /// rows with no Joern graph and why (counts are `joern_*` in `stats`)
    pub joern_misses: Vec<crate::lang::cpp::JoernMissRow>,
    /// rust-joern's error text per TU it could not read
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub manifest_sha256: String,
    /// the rows per (project, build) the corpus's rule allows (CPP-4); None:
    /// no cap, every eligible function is a row (the C++ pilot)
    pub row_cap: Option<usize>,
    pub units: Vec<UnitSummary>,
    /// the sum of every unit's counts
    pub total: BTreeMap<String, u64>,
}

/// The row cap a corpus's selection rule sets: `max_rows_per_project_build`
/// of `selection/<corpus>/rule.json` (CPP-4: 150 for `m2-cpp`). A rule
/// without the key, or with anything but a positive integer there, is an
/// error, never "no cap".
pub fn rule_row_cap(rule: &[u8]) -> Result<usize> {
    let v: serde_json::Value = serde_json::from_slice(rule).context("parse the rule")?;
    let n = v
        .get("max_rows_per_project_build")
        .and_then(|n| n.as_u64())
        .filter(|&n| n > 0)
        .context("the rule has no positive max_rows_per_project_build")?;
    usize::try_from(n).context("max_rows_per_project_build")
}

/// Prepare every (build, project) of the pilot (those whose build name is in
/// `only`, when it is not empty) and assemble the corpus at `out`. `row_cap`:
/// at most that many rows per (project, build) ([`rule_row_cap`]); None keeps
/// every eligible function, as the C++ pilot was prepared.
pub fn prepare(
    pilot: &Opened,
    out: &Path,
    only: &[String],
    zstd: &str,
    row_cap: Option<usize>,
) -> Result<Summary> {
    let units: Vec<(String, String)> = pilot
        .units()?
        .into_iter()
        .filter(|(b, _)| only.is_empty() || only.contains(b))
        .collect();
    ensure!(
        !units.is_empty(),
        "no (build, project) of the pilot matches --builds"
    );
    let work = tempfile::Builder::new()
        .prefix("freshbench-pilot-")
        .tempdir()
        .context("create the working directory")?;
    let mut summary = Summary {
        manifest_sha256: pilot.manifest_sha256.clone(),
        row_cap,
        units: Vec::new(),
        total: BTreeMap::new(),
    };
    let mut projects: Vec<String> = units.iter().map(|(_, p)| p.clone()).collect();
    projects.dedup();
    projects.sort();
    projects.dedup();
    for project in &projects {
        let tree = work.path().join("tree").join(project);
        for (build, p) in units.iter().filter(|(_, p)| p == project) {
            let bdir = pilot.root.join("builds").join(build).join(p);
            let meta: BuildJson = serde_json::from_slice(&std::fs::read(bdir.join("build.json"))?)
                .with_context(|| format!("parse {}/build.json", bdir.display()))?;
            let ii = work.path().join("ii").join(build).join(p);
            extract(
                zstd,
                &pilot
                    .root
                    .join("preprocessed")
                    .join(build)
                    .join(format!("{p}.tar.zst")),
                &ii,
            )?;
            let tu_log = std::fs::read_to_string(bdir.join("tu_log.jsonl"))?;
            let mut binaries: Vec<(String, PathBuf, PathBuf)> = meta
                .binaries
                .iter()
                .map(|b| {
                    (
                        b.file.clone(),
                        pilot
                            .root
                            .join("binaries")
                            .join(build)
                            .join(p)
                            .join(&b.file),
                        pilot
                            .root
                            .join("stripped")
                            .join(build)
                            .join(p)
                            .join(&b.file),
                    )
                })
                .collect();
            binaries.sort();
            let compiler_version = meta
                .cc_fb_version
                .clone()
                .unwrap_or_else(|| meta.cc_version.clone());
            let sel = cpp_prepare::prepare_build(
                &cpp_prepare::Input {
                    project,
                    arch: meta.arch.as_deref().unwrap_or("x86_64"),
                    compiler: &meta.compiler,
                    config: &meta.config,
                    flags: &meta.flags,
                    compiler_version: &compiler_version,
                    work_dir: &meta.work_dir,
                    binaries,
                    tu_log: &tu_log,
                    ii_dir: &ii,
                    strip_tool: "llvm-strip --strip-all -R .comment -R .note.gnu.build-id",
                    row_cap,
                },
                &tree,
            )
            .with_context(|| format!("{build}/{p}"))?;
            for (k, v) in &sel.stats {
                *summary.total.entry(k.clone()).or_default() += v;
            }
            summary.units.push(UnitSummary {
                build: build.clone(),
                project: p.clone(),
                stats: sel.stats,
                refused: sel.refused,
                joern_misses: sel.joern_misses,
                diagnostics: sel.diagnostics,
            });
            // the preprocessed text of this build is not needed any more
            std::fs::remove_dir_all(&ii).ok();
        }
        corpus::assemble(&tree, Some(&pilot.root.join("projects").join(project)), out)
            .with_context(|| format!("assemble {project}"))?;
    }
    Ok(summary)
}

/// What [`count`] found in one raw C++ build.
#[derive(Debug, Serialize)]
pub struct Count {
    pub compiler: String,
    pub config: String,
    pub arch: String,
    pub binaries: usize,
    /// distinct eligible project-owned source functions: the rows `prepare`
    /// would choose from, before any per-build cap
    pub rows: u64,
    /// `cpp_select`'s counts of every step and every reason a function was
    /// left out
    pub stats: BTreeMap<String, u64>,
    /// source functions refused for want of a source reference
    pub refused: usize,
}

/// Count the eligible source functions of one raw C++ build directory as a
/// build job leaves it (`build.json`, `bin/<file>`, `tu_log.jsonl`, `i/`),
/// with the same `cpp_select::select` that `prepare` runs, so a qualification
/// gate on this count and the later selection agree on what is eligible
/// (docs/rfc-m2-corpus.md, CPP-4 item 5). Nothing is written or executed.
pub fn count(build_dir: &Path) -> Result<Count> {
    let meta: BuildJson = serde_json::from_slice(
        &std::fs::read(build_dir.join("build.json"))
            .with_context(|| format!("read {}/build.json", build_dir.display()))?,
    )
    .with_context(|| format!("parse {}/build.json", build_dir.display()))?;
    let mut binaries: Vec<(String, Vec<u8>)> = Vec::new();
    for b in &meta.binaries {
        let p = build_dir.join("bin").join(&b.file);
        binaries.push((
            b.file.clone(),
            std::fs::read(&p).with_context(|| format!("read {}", p.display()))?,
        ));
    }
    binaries.sort();
    let log = build_dir.join("tu_log.jsonl");
    let tu_log =
        std::fs::read_to_string(&log).with_context(|| format!("read {}", log.display()))?;
    let tus = crate::lang::cpp_select::read_tus(&tu_log, &build_dir.join("i"));
    let sel = crate::lang::cpp_select::select(
        &binaries,
        &tus,
        &meta.work_dir,
        &meta.compiler,
        &meta.config,
    )?;
    Ok(Count {
        arch: meta.arch.clone().unwrap_or_else(|| "x86_64".into()),
        compiler: meta.compiler,
        config: meta.config,
        binaries: binaries.len(),
        rows: sel.rows.len() as u64,
        stats: sel.stats,
        refused: sel.refused.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Skips without `clang++` and `ld.lld`; fails instead when
    /// `FRESHBENCH_REQUIRE_TOOLCHAIN` is set, as CI does.
    fn toolchain() -> bool {
        let have = |p: &str| {
            Command::new(p)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success())
        };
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
        eprintln!("SKIPPED: {missing:?} not found");
        false
    }

    /// A raw build as a qualification job leaves it: three project functions
    /// and one lambda. The count is the selection's rows (the lambda is
    /// ineligible), and a build whose TUs are missing counts no row, so the
    /// gate cannot pass on DWARF alone.
    #[test]
    fn a_raw_build_counts_the_rows_selection_would_choose_from() {
        if !toolchain() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let w = std::fs::canonicalize(d.path()).unwrap();
        let src = "int add(int a, int b)\n{\n  return a + b;\n}\n\
                   int pick(int a, int b)\n{\n  if (a > b) return a;\n  return b;\n}\n\
                   int main()\n{\n  auto f = [](int x) { return x * 2; };\n  \
                   return add(pick(1, 2), f(3));\n}\n";
        std::fs::write(w.join("m.cpp"), src).unwrap();
        let b = w.join("build");
        std::fs::create_dir_all(b.join("bin")).unwrap();
        std::fs::create_dir_all(b.join("i")).unwrap();
        let flags = [
            "--target=x86_64-linux-gnu",
            "-g",
            "-grecord-command-line",
            "-O0",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-exceptions",
            "-fno-rtti",
            "-std=gnu++17",
        ];
        // absolute source paths, as a CMake build passes them
        let m = w.join("m.cpp").to_string_lossy().into_owned();
        for (prog, args) in [
            ("clang++", [&flags[..], &["-c", &m, "-o", "m.o"]].concat()),
            (
                "clang++",
                [&flags[..], &["-E", &m, "-o", "build/i/m.x.ii"]].concat(),
            ),
            ("ld.lld", vec!["-e", "main", "m.o", "-o", "build/bin/m"]),
        ] {
            let o = Command::new(prog)
                .args(&args)
                .current_dir(&w)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        }
        let build_json = serde_json::json!({
            "compiler": "clang", "config": "O0", "flags": "-O0", "arch": "x86_64",
            "work_dir": w.to_string_lossy(), "binaries": [{"file": "m"}],
        });
        std::fs::write(b.join("build.json"), build_json.to_string()).unwrap();
        let tu = serde_json::json!({
            "cwd": w.to_string_lossy(), "src": w.join("m.cpp").to_string_lossy(),
            "i": "/out/b/i/m.x.ii",
        });
        std::fs::write(b.join("tu_log.jsonl"), format!("{tu}\n")).unwrap();
        let c = count(&b).unwrap();
        assert_eq!((c.compiler.as_str(), c.config.as_str()), ("clang", "O0"));
        assert_eq!(c.binaries, 1);
        assert_eq!(c.rows, 3, "{:?}", c.stats);
        // without the TUs no function has a source reference: no row
        std::fs::write(b.join("tu_log.jsonl"), "").unwrap();
        assert_eq!(count(&b).unwrap().rows, 0);
        // a build directory without build.json is an error, not zero
        let e = count(&w).unwrap_err().to_string();
        assert!(e.contains("build.json"), "{e}");
    }

    /// A pilot of one file, with a manifest that lists it.
    fn tiny(dir: &Path) -> String {
        std::fs::create_dir_all(dir.join("builds/gcc-O0/p")).unwrap();
        std::fs::write(dir.join("builds/gcc-O0/p/build.json"), b"{}").unwrap();
        let entries = vec![manifest::Entry {
            path: "builds/gcc-O0/p/build.json".into(),
            sha256: manifest::sha256_bytes(b"{}"),
            size: 2,
            kind: "other".into(),
            ..Default::default()
        }];
        let mut lines = String::new();
        for e in &entries {
            lines += &(serde_json::to_string(e).unwrap() + "\n");
        }
        let f = std::fs::File::create(dir.join(MANIFEST)).unwrap();
        let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
        std::io::Write::write_all(&mut gz, lines.as_bytes()).unwrap();
        gz.finish().unwrap();
        manifest::sha256_bytes(lines.as_bytes())
    }

    #[test]
    fn a_pilot_is_opened_only_with_its_pinned_manifest_and_its_listed_files() {
        let d = tempfile::tempdir().unwrap();
        let pin = tiny(d.path());
        let o = open(d.path(), &pin).unwrap();
        assert_eq!((o.files, o.manifest_sha256.as_str()), (1, pin.as_str()));
        assert_eq!(
            o.units().unwrap(),
            [("gcc-O0".to_string(), "p".to_string())]
        );
        // another manifest than the one pinned
        let e = open(d.path(), &"0".repeat(64)).unwrap_err().to_string();
        assert!(e.contains("is pinned"), "{e}");
        // a file that is not what the manifest lists
        std::fs::write(d.path().join("builds/gcc-O0/p/build.json"), b"{ }").unwrap();
        let e = open(d.path(), &pin).unwrap_err().to_string();
        assert!(
            e.contains("does not match its manifest") && e.contains("build.json"),
            "{e}"
        );
        std::fs::write(d.path().join("builds/gcc-O0/p/build.json"), b"{}").unwrap();
        // a file the manifest does not list
        std::fs::write(d.path().join("extra.txt"), b"x").unwrap();
        let e = open(d.path(), &pin).unwrap_err().to_string();
        assert!(e.contains("unlisted extra.txt"), "{e}");
    }

    /// The cap comes from the corpus's rule (`selection/m2-cpp/rule.json`:
    /// 150) and only from there; a rule that does not set it is refused, never
    /// read as "no cap".
    #[test]
    fn the_row_cap_is_the_rules_and_nothing_else() {
        let rule = br#"{"corpus": "m2-cpp", "max_rows_per_project_build": 150}"#;
        assert_eq!(rule_row_cap(rule).unwrap(), 150);
        for bad in [
            &br#"{"corpus": "m2-cpp"}"#[..],
            br#"{"max_rows_per_project_build": 0}"#,
            br#"{"max_rows_per_project_build": "150"}"#,
            b"not json",
        ] {
            assert!(
                rule_row_cap(bad).is_err(),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    /// The committed m2-cpp rule is the one `pilot prepare --rule` reads: its
    /// cap is CPP-4's 150, so qualification (which counts every eligible
    /// function, before any cap) and preparation agree on the rule file.
    #[test]
    fn the_committed_m2_cpp_rule_sets_the_cap_prepare_reads() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../selection/m2-cpp/rule.json"
        );
        let rule = std::fs::read(path).unwrap();
        assert_eq!(rule_row_cap(&rule).unwrap(), 150);
    }

    #[test]
    fn a_missing_zstd_is_an_error_that_names_the_program() {
        let d = tempfile::tempdir().unwrap();
        let e = extract(
            "/nonexistent/zstd",
            &d.path().join("a.tar.zst"),
            &d.path().join("o"),
        )
        .unwrap_err();
        assert!(format!("{e:#}").contains("/nonexistent/zstd"), "{e:#}");
    }
}
