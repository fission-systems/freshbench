//! Which eligible functions of a prepared C project are rows under a corpus
//! rule (`freshbench prepare --rule`): what `selection/m2-c/rule.json`
//! requires before `m2-c` is prepared.
//!
//! [`crate::prepare::prepare`] writes every eligible function; [`apply`] then
//! edits that tree, in this order:
//!
//! 1. a function whose renamed fingerprint ([`crate::clones`], level
//!    `renamed`) is in M1's list is not a row (docs/rfc-m2-corpus.md 6.1, 8.3);
//! 2. the row cap per (project, build) is filled by function band
//!    (docs/rfc-stratification.md 6.5);
//! 3. a binary left without a row and a source text no row names are removed,
//!    as `prepare` never writes them.
//!
//! Not in the C scorer id. That id is the core of every language's id
//! (`score::scorer_of`), so the same code in `prepare.rs` would move the ids of
//! C++, Go and Rust rows too. Nothing here decides what a row contains;
//! which functions are rows is pinned by the corpus manifest.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::clones::Level;
use crate::lang::go_prepare::{Band, RowCap};
use crate::prepare::{PrepareSummary, PreparedBuild};

/// The parts of a corpus rule that decide its rows.
#[derive(Debug)]
pub struct Policy {
    pub cap: RowCap,
    /// eligible functions both O0 builds need (`o0_min_eligible_functions`),
    /// counted before M1's functions are left out, as the qualification counts
    pub o0_min_eligible: usize,
    /// M1's renamed fingerprints, never rows
    pub m1_renamed: BTreeSet<String>,
}

impl Policy {
    /// `list`: M1's renamed fingerprints (`freshbench fingerprints --renamed`).
    /// A rule that requires the list is refused without it, and an empty list
    /// is refused.
    pub fn new(rule: &[u8], list: Option<&[u8]>) -> Result<Self> {
        let value: serde_json::Value = serde_json::from_slice(rule).context("parse the rule")?;
        let o0_min_eligible = value
            .get("o0_min_eligible_functions")
            .and_then(|n| n.as_u64())
            .and_then(|n| usize::try_from(n).ok())
            .context("the rule has no o0_min_eligible_functions")?;
        let required = value
            .pointer("/strata/required_before_preparation/m1_fingerprints")
            .is_some();
        let m1_renamed: BTreeSet<String> = match list {
            Some(bytes) => {
                let set: BTreeSet<String> = serde_json::from_slice(bytes)
                    .context("the fingerprint list is not a JSON list of strings")?;
                ensure!(!set.is_empty(), "the fingerprint list is empty");
                set
            }
            None => {
                ensure!(
                    !required,
                    "the rule requires M1's renamed fingerprints: pass --exclude-renamed"
                );
                BTreeSet::new()
            }
        };
        Ok(Self {
            cap: RowCap::from_rule(rule)?,
            o0_min_eligible,
            m1_renamed,
        })
    }
}

/// The rows of one (project, build), before and after the policy.
#[derive(Debug, Serialize)]
pub struct Unit {
    pub build: String,
    pub project: String,
    pub eligible_rows: u64,
    pub x_m1_renamed: u64,
    pub x_over_cap: u64,
    pub rows: u64,
    /// by function band of the source CFG (`bands.rs`): eligible after M1's
    /// functions are left out, and kept by the cap
    pub bands: BTreeMap<String, Band>,
    /// M1's functions left out, by function band
    pub m1_renamed_bands: BTreeMap<String, u64>,
}

/// One entry of `code-bytes.json`, as `sample generate --rule` reads it from
/// the assembled corpus's `provenance/code-bytes.json`.
#[derive(Debug, Serialize)]
struct CodeSize {
    build: String,
    project: String,
    #[serde(flatten)]
    binary: crate::code_bytes::Measured,
}

/// Which rows `cap` keeps; a row is its source CFG size and its selection key.
/// By function band, each band first takes an equal share of the cap in key
/// order; the places left (a short band, the remainder of the division) go to
/// all other rows in key order. The rule of `go_prepare`'s cap, written again
/// because an edit of that file moves the Go scorer id. Every C row has a
/// source CFG, so none is unbanded.
fn capped(rows: &[(u32, &str)], cap: RowCap) -> Vec<bool> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&i| (rows[i].1, i));
    let share = if cap.by_function_band {
        cap.rows / crate::bands::BANDS.len()
    } else {
        0
    };
    let mut keep = vec![false; rows.len()];
    let mut left = cap.rows;
    let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
    for &i in &order {
        let count = taken
            .entry(crate::bands::band(Some(rows[i].0)))
            .or_default();
        if *count < share {
            *count += 1;
            keep[i] = true;
            left -= 1;
        }
    }
    for &i in &order {
        if left > 0 && !keep[i] {
            keep[i] = true;
            left -= 1;
        }
    }
    keep
}

/// What the policy reads of a function's definition.
struct Definition {
    nodes: u32,
    renamed: String,
}

/// A function by the text that defines it (`source_path`) and its name.
type Key = (String, String);

/// The definition of every function of `pb`.
fn definitions(root: &Path, pb: &PreparedBuild) -> Result<BTreeMap<Key, Definition>> {
    use rayon::prelude::*;
    let mut by_text: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for f in pb.binaries.values().flat_map(|b| &b.functions) {
        by_text.entry(&f.source_path).or_default().insert(&f.name);
    }
    let read = |path: &str, names: &BTreeSet<&str>| -> Result<Vec<(Key, Definition)>> {
        let bytes = std::fs::read(root.join(path)).with_context(|| format!("read {path}"))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let tree = crate::csyntax::parse(&text)?;
        let defs = crate::csyntax::definitions(&tree, &text);
        names
            .iter()
            .map(|name| {
                let def = defs
                    .get(*name)
                    .copied()
                    .flatten()
                    .with_context(|| format!("{path} does not define {name} exactly once"))?;
                let found = Definition {
                    nodes: crate::cfg::build(def, &text).nodes() as u32,
                    renamed: crate::clones::fingerprint(def, &text, Level::Renamed),
                };
                Ok(((path.to_string(), name.to_string()), found))
            })
            .collect()
    };
    let texts: Vec<(&str, &BTreeSet<&str>)> = by_text.iter().map(|(p, n)| (*p, n)).collect();
    let pool = crate::dataset::big_stack_pool()?;
    let per: Vec<Result<Vec<(Key, Definition)>>> =
        pool.install(|| texts.par_iter().map(|(p, names)| read(p, names)).collect());
    let mut out = BTreeMap::new();
    for part in per {
        out.extend(part?);
    }
    Ok(out)
}

/// [`apply`] on what `prepare` wrote with every eligible function selected, and
/// its summary corrected to the rows that are left: the builds' `selected`, the
/// policy's counts, and whether both O0 builds have the rule's eligible count.
pub fn apply_to_project(
    builds: &Path,
    out: &Path,
    summary: &mut PrepareSummary,
    policy: &Policy,
) -> Result<()> {
    let built: Vec<String> = summary
        .builds
        .iter()
        .filter(|(_, b)| b.get("error").is_none())
        .map(|(key, _)| key.clone())
        .collect();
    let units = apply(&summary.project, builds, out, &built, policy)?;
    for (key, unit) in &units {
        let b = summary
            .builds
            .get_mut(key)
            .context("a build without its summary")?;
        b["selected"] = unit.rows.into();
        b["rows"] = serde_json::to_value(unit)?;
    }
    summary.select = policy.cap.rows;
    summary.qualifies = ["gcc-O0", "clang-O0"].iter().all(|key| {
        units
            .get(*key)
            .is_some_and(|u| u.eligible_rows >= policy.o0_min_eligible as u64)
    });
    Ok(())
}

/// What `build_project` records of a build that is needed here.
#[derive(Deserialize)]
struct BuildRecord {
    work_dir: String,
    arch: Option<String>,
}

/// Apply `policy` to the tree `prepare` wrote at `out` for the builds `keys`
/// (`<compiler>-<config>`) of `builds`, and write `code-bytes.json` beside it:
/// the project code bytes of every kept binary, the project's files being those
/// under the directory it was built in.
pub fn apply(
    project: &str,
    builds: &Path,
    out: &Path,
    keys: &[String],
    policy: &Policy,
) -> Result<BTreeMap<String, Unit>> {
    let mut units = BTreeMap::new();
    let mut sizes = Vec::new();
    for key in keys {
        let path = builds.join(key).join("build.json");
        let record: BuildRecord = serde_json::from_slice(
            &std::fs::read(&path).with_context(|| format!("read {}", path.display()))?,
        )
        .with_context(|| format!("parse {}", path.display()))?;
        let (compiler, config) = key
            .split_once('-')
            .with_context(|| format!("{key} is not a <compiler>-<config> build"))?;
        let arch = record.arch.as_deref().unwrap_or("x86_64");
        let build = crate::rows::build_name(arch, compiler, config);
        let dir = out.join(&build);
        let unit = apply_to_build(project, &build, out, &dir, policy)
            .with_context(|| format!("rows of {project} in {build}"))?;
        units.insert(key.clone(), unit);
        for binary in crate::code_bytes::tree_build(&dir.join("binaries"), &record.work_dir)? {
            sizes.push(CodeSize {
                build: build.clone(),
                project: project.to_string(),
                binary,
            });
        }
    }
    std::fs::write(
        out.join("code-bytes.json"),
        serde_json::to_vec_pretty(&sizes)?,
    )?;
    remove_unused_sources(project, out)?;
    Ok(units)
}

fn apply_to_build(
    project: &str,
    build: &str,
    out: &Path,
    dir: &Path,
    policy: &Policy,
) -> Result<Unit> {
    let path = dir.join("manifest.json");
    let mut pb: PreparedBuild = serde_json::from_slice(
        &std::fs::read(&path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("parse {}", path.display()))?;
    ensure!(
        pb.project == project && pb.language.is_c(),
        "{} is not a C build of {project}",
        path.display()
    );
    let definitions = definitions(out, &pb)?;
    let mut unit = Unit {
        build: build.to_string(),
        project: project.to_string(),
        eligible_rows: 0,
        x_m1_renamed: 0,
        x_over_cap: 0,
        rows: 0,
        bands: BTreeMap::new(),
        m1_renamed_bands: BTreeMap::new(),
    };
    // every function in binary then file order: None if it is M1's
    let mut facts: Vec<Option<(u32, String)>> = Vec::new();
    for f in pb.binaries.values().flat_map(|b| &b.functions) {
        let d = definitions
            .get(&(f.source_path.clone(), f.name.clone()))
            .context("a function without its definition")?;
        unit.eligible_rows += 1;
        let band = crate::bands::band(Some(d.nodes)).to_string();
        if policy.m1_renamed.contains(&d.renamed) {
            unit.x_m1_renamed += 1;
            *unit.m1_renamed_bands.entry(band).or_default() += 1;
            facts.push(None);
        } else {
            unit.bands.entry(band).or_default().eligible += 1;
            facts.push(Some((d.nodes, f.selection_key.clone())));
        }
    }
    let rows: Vec<(u32, &str)> = facts
        .iter()
        .flatten()
        .map(|(nodes, key)| (*nodes, key.as_str()))
        .collect();
    let mut verdicts = capped(&rows, policy.cap).into_iter();
    let mut keep = Vec::with_capacity(facts.len());
    for fact in &facts {
        let kept = match fact {
            Some((nodes, _)) => {
                let kept = verdicts.next().context("a row without a verdict")?;
                if kept {
                    let band = crate::bands::band(Some(*nodes)).to_string();
                    unit.bands.entry(band).or_default().kept += 1;
                    unit.rows += 1;
                } else {
                    unit.x_over_cap += 1;
                }
                kept
            }
            None => false,
        };
        keep.push(kept);
    }
    let mut keep = keep.into_iter();
    for b in pb.binaries.values_mut() {
        b.functions.retain(|_| keep.next().unwrap_or(false));
    }
    let empty: Vec<String> = pb
        .binaries
        .iter()
        .filter(|(_, b)| b.functions.is_empty())
        .map(|(name, _)| name.clone())
        .collect();
    for name in empty {
        pb.binaries.remove(&name);
        for kind in ["binaries", "stripped"] {
            let file = dir.join(kind).join(&name);
            std::fs::remove_file(&file).with_context(|| format!("remove {}", file.display()))?;
        }
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&pb)?)?;
    Ok(unit)
}

/// Remove every text of `sources/<project>/` that no prepared build under `out`
/// names.
fn remove_unused_sources(project: &str, out: &Path) -> Result<()> {
    let mut used = BTreeSet::new();
    for entry in std::fs::read_dir(out)? {
        let path = entry?.path().join("manifest.json");
        if !path.is_file() {
            continue;
        }
        let pb: PreparedBuild = serde_json::from_slice(&std::fs::read(&path)?)
            .with_context(|| format!("parse {}", path.display()))?;
        for f in pb.binaries.values().flat_map(|b| &b.functions) {
            used.insert(out.join(&f.source_path));
        }
    }
    for entry in std::fs::read_dir(out.join("sources").join(project))? {
        let path = entry?.path();
        if !used.contains(&path) {
            std::fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepare::{PreparedBinary, SelectedFunction};

    fn kept(rows: &[(u32, String)], cap: usize, by_function_band: bool) -> Vec<usize> {
        let refs: Vec<(u32, &str)> = rows.iter().map(|(n, k)| (*n, k.as_str())).collect();
        let cap = RowCap {
            rows: cap,
            by_function_band,
        };
        capped(&refs, cap)
            .into_iter()
            .enumerate()
            .filter(|(_, k)| *k)
            .map(|(i, _)| i)
            .collect()
    }

    /// Five rows in each of the six function bands, the key ordering them by
    /// band first: the fixture and the results of `go_prepare`'s tests, so the
    /// two caps stay one rule.
    fn six_bands() -> Vec<(u32, String)> {
        [2u32, 4, 10, 30, 60, 200]
            .iter()
            .enumerate()
            .flat_map(|(band, n)| (0..5).map(move |i| (*n, format!("{band}{i}"))))
            .collect()
    }

    #[test]
    fn the_cap_gives_every_function_band_an_equal_share_in_key_order() {
        let rows = six_bands();
        assert_eq!(
            kept(&rows, 12, true),
            [0, 1, 5, 6, 10, 11, 15, 16, 20, 21, 25, 26]
        );
        assert_eq!(kept(&rows, 7, false), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(kept(&rows, 300, true).len(), 30);
    }

    #[test]
    fn places_a_band_cannot_fill_and_the_remainder_go_to_the_rest_in_key_order() {
        let mut rows = six_bands();
        rows.truncate(26);
        assert_eq!(
            kept(&rows, 14, true),
            [0, 1, 2, 3, 4, 5, 6, 10, 11, 15, 16, 20, 21, 25]
        );
    }

    #[test]
    fn a_rule_that_requires_m1s_list_is_refused_without_it() {
        let rule = include_bytes!("../../../selection/m2-c/rule.json");
        let e = Policy::new(rule, None).unwrap_err().to_string();
        assert!(e.contains("--exclude-renamed"), "{e}");
        assert!(Policy::new(rule, Some(b"[]")).is_err());
        let p = Policy::new(rule, Some(br#"["a"]"#)).unwrap();
        assert_eq!((p.cap.rows, p.cap.by_function_band), (300, true));
        assert_eq!(p.o0_min_eligible, 300);
    }

    const TEXT: &str = "int get(int x) { return x; }\n\
                        int one(int x) { if (x) { return 1; } return 2; }\n\
                        int two(int x) { if (x) { return 3; } return 4; }\n";

    /// A tree as `prepare` writes it: `get` alone in `lib`, the rest in `app`.
    fn tree(out: &Path) {
        let f = |name: &str, key: &str, text: &str| SelectedFunction {
            name: name.into(),
            source: "a.c".into(),
            address: 0x1000,
            high_pc: None,
            selection_key: key.into(),
            thumb: false,
            tu_sha256: "ab".into(),
            source_path: format!("sources/o__p/{text}"),
            die_offset: None,
            cu_offset: None,
            ranges: Vec::new(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let bin = |functions| PreparedBinary {
            sha256: "x".into(),
            stripped_sha256: "y".into(),
            strip_tool: "s".into(),
            functions,
        };
        let pb = PreparedBuild {
            project: "o__p".into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O0".into(),
            flags: String::new(),
            compiler_version: String::new(),
            binaries: BTreeMap::from([
                (
                    "app".to_string(),
                    bin(vec![f("one", "2", "a.c"), f("two", "1", "a.c")]),
                ),
                ("lib".to_string(), bin(vec![f("get", "0", "b.c")])),
            ]),
            language: Default::default(),
        };
        let dir = out.join("gcc-O0");
        for kind in ["binaries", "stripped"] {
            std::fs::create_dir_all(dir.join(kind)).unwrap();
            for name in ["app", "lib"] {
                std::fs::write(dir.join(kind).join(name), name).unwrap();
            }
        }
        std::fs::create_dir_all(out.join("sources/o__p")).unwrap();
        for name in ["a.c", "b.c"] {
            std::fs::write(out.join("sources/o__p").join(name), TEXT).unwrap();
        }
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_vec_pretty(&pb).unwrap(),
        )
        .unwrap();
    }

    fn renamed(src: &str, name: &str) -> String {
        let t = crate::csyntax::parse(src).unwrap();
        let defs = crate::csyntax::definitions(&t, src);
        crate::clones::fingerprint(defs[name].unwrap(), src, Level::Renamed)
    }

    #[test]
    fn m1s_functions_leave_first_then_the_cap_and_nothing_unused_stays() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path();
        tree(out);
        // M1's accessor under other names: the same renamed clone as `get`
        let m1 = renamed("int size(int n) { return n; }\n", "size");
        let policy = Policy {
            cap: RowCap {
                rows: 1,
                by_function_band: true,
            },
            o0_min_eligible: 1,
            m1_renamed: BTreeSet::from([m1]),
        };
        let unit = apply_to_build("o__p", "gcc-O0", out, &out.join("gcc-O0"), &policy).unwrap();
        remove_unused_sources("o__p", out).unwrap();
        assert_eq!(
            (
                unit.eligible_rows,
                unit.x_m1_renamed,
                unit.x_over_cap,
                unit.rows
            ),
            (3, 1, 1, 1)
        );
        assert_eq!(unit.m1_renamed_bands.values().sum::<u64>(), 1);
        assert_eq!(unit.bands.values().map(|b| b.eligible).sum::<u64>(), 2);
        assert_eq!(unit.bands.values().map(|b| b.kept).sum::<u64>(), 1);
        let pb: PreparedBuild =
            serde_json::from_slice(&std::fs::read(out.join("gcc-O0/manifest.json")).unwrap())
                .unwrap();
        // `two` has the smaller key; `lib` lost its only function
        assert_eq!(pb.binaries.len(), 1);
        assert_eq!(pb.binaries["app"].functions[0].name, "two");
        assert!(out.join("gcc-O0/stripped/app").exists());
        assert!(!out.join("gcc-O0/binaries/lib").exists());
        assert!(!out.join("gcc-O0/stripped/lib").exists());
        assert!(out.join("sources/o__p/a.c").exists());
        assert!(!out.join("sources/o__p/b.c").exists());
    }

    #[test]
    fn a_function_its_text_does_not_define_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        std::fs::write(d.path().join("sources/o__p/a.c"), "int other;\n").unwrap();
        let policy = Policy {
            cap: RowCap {
                rows: 1,
                by_function_band: true,
            },
            o0_min_eligible: 1,
            m1_renamed: BTreeSet::new(),
        };
        let dir = d.path().join("gcc-O0");
        let e = apply_to_build("o__p", "gcc-O0", d.path(), &dir, &policy).unwrap_err();
        assert!(format!("{e:#}").contains("exactly once"), "{e:#}");
    }
}
