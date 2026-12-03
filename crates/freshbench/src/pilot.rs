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

#[cfg(test)]
mod tests {
    use super::*;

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
