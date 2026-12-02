//! The M1 sample set: a small, pinned, tool-blind subset of M1 that one tool
//! can be run on in minutes, before a full sweep.
//!
//! It is never a ranking. The selection never reads a tool's output or score;
//! it reads the corpus truth (`truth/*/targets.json`), the source of the
//! chosen binaries' translation units (for the source CFG size band) and the
//! clone audit checked in next to the manifest. Scores of a sample run come
//! from the normal scorer (`dataset::rescore`) over a corpus-shaped root that
//! holds only the sample's targets, so a row is byte-identical to the row a
//! full run gives for the same target.
//!
//! Rule `m1-sample-v1`:
//!
//! 1. A binary is eligible when it has at least [`MIN_BINARY_FUNCTIONS`]
//!    selected functions (per-binary start-up cost dominates some tools).
//! 2. Every build (arch x compiler x level, 48 in M1) gets exactly one binary:
//!    candidate (build, project) pairs are ordered by
//!    sha256(`m1-sample-v1/unit/<build>/<project>`) and taken greedily while
//!    the build is unfilled and the project is used fewer than
//!    [`PROJECT_CAP`] times; the project's binary with the most selected
//!    functions (then by name) is the one.
//! 3. In a chosen binary, functions that are not the first member of a
//!    renamed-clone group are set aside, the rest are put in the source CFG
//!    size bands of `bands.rs`, and each band keeps its [`QUOTA`] functions
//!    with the smallest sha256(`m1-sample-v1/function/<build>/<project>/<source>/<name>`).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::bands::BANDS;
use crate::clones::{Level, Report};
use crate::corpus::{units, Unit};
use crate::manifest::sha256_bytes;
use crate::prepare::PreparedBuild;
use crate::rows::{Outcome, Row, RowKey, Table};

pub const RULE: &str = "m1-sample-v1";
pub const MIN_BINARY_FUNCTIONS: usize = 60;
pub const PROJECT_CAP: usize = 3;
/// Functions kept per size band, in `bands::BANDS` order.
pub const QUOTA: [usize; 6] = [2, 4, 6, 4, 2, 2];
/// Marker file in a sample root and in a run directory; the publication gate
/// refuses anything next to one.
pub const MARKER: &str = "SAMPLE.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub rule: String,
    pub corpus: String,
    pub corpus_revision: String,
    /// sha256 of the uncompressed corpus manifest the truth was verified against
    pub manifest_sha256: String,
    pub min_binary_functions: usize,
    pub project_cap: usize,
    pub quota: BTreeMap<String, usize>,
    pub builds: usize,
    pub binaries: usize,
    pub projects: usize,
    pub rows: usize,
    /// distinct (project, source file, function) of the rows
    pub distinct_functions: usize,
    /// the same after dropping renamed-clone copies (by construction equal
    /// when clone audits were given: copies are never selected)
    pub distinct_functions_after_clone_dedup: usize,
    /// functions of the chosen binaries with no readable source definition
    pub unbanded_functions: usize,
}

#[derive(Serialize, Deserialize)]
struct HeaderLine {
    sample_set: Header,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SampleRow {
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binary: String,
    pub function: String,
    pub source: String,
    pub band: String,
    pub source_nodes: u32,
}

impl SampleRow {
    pub fn key(&self) -> RowKey {
        RowKey {
            project: self.project.clone(),
            arch: self.arch.clone(),
            compiler: self.compiler.clone(),
            config: self.config.clone(),
            binary: self.binary.clone(),
            function: self.function.clone(),
        }
    }
    pub fn build(&self) -> String {
        crate::rows::build_name(&self.arch, &self.compiler, &self.config)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub header: Header,
    pub rows: Vec<SampleRow>,
}

impl Sample {
    pub fn render(&self) -> Result<String> {
        let mut s = serde_json::to_string(&HeaderLine {
            sample_set: self.header.clone(),
        })?;
        s.push('\n');
        for r in &self.rows {
            s.push_str(&serde_json::to_string(r)?);
            s.push('\n');
        }
        Ok(s)
    }

    pub fn parse(text: &str) -> Result<Sample> {
        let mut lines = text.lines().filter(|l| !l.trim().is_empty());
        let head: HeaderLine =
            serde_json::from_str(lines.next().context("empty sample file")?).context("header")?;
        let rows: Vec<SampleRow> = lines
            .map(|l| serde_json::from_str(l).context("sample row"))
            .collect::<Result<_>>()?;
        let s = Sample {
            header: head.sample_set,
            rows,
        };
        s.validate()?;
        Ok(s)
    }

    pub fn read(path: &Path) -> Result<Sample> {
        Sample::parse(&std::fs::read_to_string(path).with_context(|| path.display().to_string())?)
    }

    /// Internal consistency: sorted, no duplicates, counts match the header.
    pub fn validate(&self) -> Result<()> {
        let h = &self.header;
        anyhow::ensure!(h.rule == RULE, "unknown sample rule {}", h.rule);
        anyhow::ensure!(
            self.rows.windows(2).all(|w| w[0].key() < w[1].key()),
            "sample rows are not sorted by key or repeat a row"
        );
        anyhow::ensure!(self.rows.len() == h.rows, "header says {} rows", h.rows);
        let bins: BTreeSet<_> = self
            .rows
            .iter()
            .map(|r| (r.build(), &r.project, &r.binary))
            .collect();
        anyhow::ensure!(bins.len() == h.binaries, "header binary count differs");
        let builds: BTreeSet<_> = self.rows.iter().map(|r| r.build()).collect();
        anyhow::ensure!(builds.len() == h.builds, "header build count differs");
        let ids: BTreeSet<_> = self.rows.iter().map(|r| r.identity()).collect();
        anyhow::ensure!(
            ids.len() == h.distinct_functions,
            "header distinct function count differs"
        );
        for r in &self.rows {
            anyhow::ensure!(
                crate::bands::band(Some(r.source_nodes)) == r.band,
                "band of {} does not match its {} nodes",
                r.function,
                r.source_nodes
            );
        }
        Ok(())
    }

    /// (build, project) units the sample touches.
    pub fn units(&self) -> BTreeSet<(String, String)> {
        self.rows
            .iter()
            .map(|r| (r.build(), r.project.clone()))
            .collect()
    }

    pub fn label(&self) -> String {
        format!(
            "sample set, {} rows, {} distinct functions \u{2014} not the leaderboard",
            self.header.rows, self.header.distinct_functions
        )
    }
}

impl SampleRow {
    fn identity(&self) -> (String, String, String) {
        (
            self.project.clone(),
            self.source.clone(),
            self.function.clone(),
        )
    }
}

fn h(s: String) -> String {
    sha256_bytes(s.as_bytes())
}

/// Identities (project, source, name) that are not the first member of a
/// renamed-clone group, per architecture.
/// (project, source file, function name)
pub type Identity = (String, String, String);

pub fn clone_copies(reports: &[Report]) -> Result<BTreeMap<String, HashSet<Identity>>> {
    let mut out: BTreeMap<String, HashSet<_>> = BTreeMap::new();
    for r in reports {
        let arch = r
            .arch
            .clone()
            .context("a clone audit must name its architecture")?;
        let l = r
            .levels
            .iter()
            .find(|l| l.level == Level::Renamed)
            .context("no renamed level in a clone audit")?;
        anyhow::ensure!(
            l.top.len() == l.groups,
            "clone audit lists {} of {} groups",
            l.top.len(),
            l.groups
        );
        let set = out.entry(arch).or_default();
        for f in l.top.iter().flat_map(|g| g.members.iter().skip(1)) {
            set.insert((f.project.clone(), f.source.clone(), f.name.clone()));
        }
    }
    Ok(out)
}

/// Pick one (project, binary) per build. Pure function of the pool.
fn choose_binaries(us: &[Unit]) -> Result<BTreeMap<String, (String, String)>> {
    let mut pairs: Vec<(String, String, String, String)> = Vec::new();
    let mut builds = BTreeSet::new();
    for u in us {
        builds.insert(u.build.clone());
        let best = u
            .targets
            .binaries
            .iter()
            .map(|(n, b)| (b.functions.len(), n))
            .filter(|(c, _)| *c >= MIN_BINARY_FUNCTIONS)
            .min_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        if let Some((_, bin)) = best {
            pairs.push((
                h(format!("{RULE}/unit/{}/{}", u.build, u.targets.project)),
                u.build.clone(),
                u.targets.project.clone(),
                bin.clone(),
            ));
        }
    }
    pairs.sort();
    let mut chosen: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    for (_, build, project, bin) in pairs {
        if chosen.contains_key(&build) || used.get(&project).copied().unwrap_or(0) >= PROJECT_CAP {
            continue;
        }
        *used.entry(project.clone()).or_default() += 1;
        chosen.insert(build, (project, bin));
    }
    for b in &builds {
        anyhow::ensure!(
            chosen.contains_key(b),
            "no eligible binary left for build {b} (cap {PROJECT_CAP} per project)"
        );
    }
    Ok(chosen)
}

/// Source CFG node count of every function of `binary`, by name; None when the
/// TU or the definition cannot be read.
fn source_nodes(
    root: &Path,
    pb: &PreparedBuild,
    binary: &str,
) -> Result<BTreeMap<String, Option<u32>>> {
    let mut out = BTreeMap::new();
    let mut by_tu: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for f in &pb.binaries[binary].functions {
        by_tu.entry(&f.source_path).or_default().push(&f.name);
    }
    for (sp, names) in by_tu {
        let p = root.join(sp);
        let text = std::fs::read(&p)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .with_context(|| {
                format!(
                    "source {} of a chosen binary is needed to place its functions in size bands",
                    p.display()
                )
            })?;
        let tree = crate::csyntax::parse(&text).ok();
        let defs = tree
            .as_ref()
            .map(|t| crate::csyntax::definitions(t, &text))
            .unwrap_or_default();
        for n in names {
            let nodes = defs
                .get(n)
                .copied()
                .flatten()
                .map(|d| crate::cfg::build(d, &text).nodes() as u32);
            out.insert(n.to_string(), nodes);
        }
    }
    Ok(out)
}

pub struct Inputs<'a> {
    pub root: &'a Path,
    /// the pinned manifest; the truth files are checked against it
    pub manifest: Option<&'a Path>,
    pub revision: &'a str,
    pub clone_audits: &'a [Report],
}

pub fn generate(inp: &Inputs) -> Result<Sample> {
    let mut manifest_sha = String::new();
    if let Some(m) = inp.manifest {
        let entries = crate::manifest::read(m)?;
        let mut raw = Vec::new();
        {
            use std::io::Read;
            let f = std::fs::File::open(m)?;
            if m.extension().is_some_and(|e| e == "gz") {
                flate2::read::GzDecoder::new(f).read_to_end(&mut raw)?;
            } else {
                std::io::BufReader::new(f).read_to_end(&mut raw)?;
            }
        }
        manifest_sha = sha256_bytes(&raw);
        let mut n = 0;
        for e in entries.iter().filter(|e| e.path.starts_with("truth/")) {
            let got = crate::manifest::sha256_file(&inp.root.join(&e.path))
                .with_context(|| format!("truth file {} of the manifest", e.path))?;
            anyhow::ensure!(
                got == e.sha256,
                "truth file {} differs from the manifest",
                e.path
            );
            n += 1;
        }
        anyhow::ensure!(n > 0, "the manifest lists no truth files");
    }
    let copies = clone_copies(inp.clone_audits)?;
    let us = units(inp.root)?;
    anyhow::ensure!(!us.is_empty(), "no truth under {}", inp.root.display());
    let chosen = choose_binaries(&us)?;
    let by_unit: BTreeMap<(&str, &str), &Unit> = us
        .iter()
        .map(|u| ((u.build.as_str(), u.targets.project.as_str()), u))
        .collect();
    let work: Vec<(&String, &(String, String))> = chosen.iter().collect();
    let pool = crate::dataset::big_stack_pool()?;
    use rayon::prelude::*;
    let per: Vec<Result<(Vec<SampleRow>, usize)>> = pool.install(|| {
        work.par_iter()
            .map(|(build, (project, bin))| {
                let u = by_unit[&(build.as_str(), project.as_str())];
                let pb = &u.targets;
                let nodes = source_nodes(inp.root, pb, bin)?;
                let mut unbanded = 0;
                let mut bands: Vec<Vec<(String, SampleRow)>> = vec![Vec::new(); BANDS.len()];
                for f in &pb.binaries[bin.as_str()].functions {
                    let Some(Some(n)) = nodes.get(&f.name) else {
                        unbanded += 1;
                        continue;
                    };
                    if copies.get(&pb.arch).is_some_and(|s| {
                        s.contains(&(pb.project.clone(), f.source.clone(), f.name.clone()))
                    }) {
                        continue;
                    }
                    let label = crate::bands::band(Some(*n));
                    let bi = BANDS.iter().position(|b| b.0 == label).unwrap_or(0);
                    bands[bi].push((
                        h(format!(
                            "{RULE}/function/{build}/{}/{}/{}",
                            pb.project, f.source, f.name
                        )),
                        SampleRow {
                            project: pb.project.clone(),
                            arch: pb.arch.clone(),
                            compiler: pb.compiler.clone(),
                            config: pb.config.clone(),
                            binary: (*bin).clone(),
                            function: f.name.clone(),
                            source: f.source.clone(),
                            band: label.to_string(),
                            source_nodes: *n,
                        },
                    ));
                }
                let mut rows = Vec::new();
                for (bi, mut c) in bands.into_iter().enumerate() {
                    c.sort_by(|a, b| a.0.cmp(&b.0));
                    rows.extend(c.into_iter().take(QUOTA[bi]).map(|(_, r)| r));
                }
                Ok((rows, unbanded))
            })
            .collect()
    });
    let mut rows = Vec::new();
    let mut unbanded = 0;
    for p in per {
        let (r, u) = p?;
        rows.extend(r);
        unbanded += u;
    }
    rows.sort_by_key(|r| r.key());
    let ids: BTreeSet<_> = rows.iter().map(|r| r.identity()).collect();
    let after: BTreeSet<_> = ids
        .iter()
        .filter(|(p, s, n)| {
            !copies
                .values()
                .any(|set| set.contains(&(p.clone(), s.clone(), n.clone())))
        })
        .collect();
    let header = Header {
        rule: RULE.into(),
        corpus: "M1".into(),
        corpus_revision: inp.revision.into(),
        manifest_sha256: manifest_sha,
        min_binary_functions: MIN_BINARY_FUNCTIONS,
        project_cap: PROJECT_CAP,
        quota: BANDS
            .iter()
            .zip(QUOTA)
            .map(|(b, q)| (b.0.to_string(), q))
            .collect(),
        builds: chosen.len(),
        binaries: chosen.len(),
        projects: chosen.values().map(|c| &c.0).collect::<BTreeSet<_>>().len(),
        rows: rows.len(),
        distinct_functions: ids.len(),
        distinct_functions_after_clone_dedup: after.len(),
        unbanded_functions: unbanded,
    };
    let s = Sample { header, rows };
    s.validate()?;
    Ok(s)
}

/// Corpus-relative files a sample run needs. Without `root`, the truth,
/// stripped and unstripped binaries (derivable from the sample alone); with a
/// root that has the truth, also the source files of the chosen functions.
pub fn needed_files(s: &Sample, root: Option<&Path>) -> Result<Vec<String>> {
    let mut out = BTreeSet::new();
    for r in &s.rows {
        let b = r.build();
        out.insert(format!("truth/{b}/{}/targets.json", r.project));
        out.insert(format!("stripped/{b}/{}/{}", r.project, r.binary));
        out.insert(format!("binaries/{b}/{}/{}", r.project, r.binary));
    }
    if let Some(root) = root {
        for (_, wanted) in filtered_truth(root, s)? {
            for f in wanted.binaries.values().flat_map(|b| &b.functions) {
                out.insert(f.source_path.clone());
            }
        }
    }
    Ok(out.into_iter().collect())
}

fn read_truth(root: &Path, build: &str, project: &str) -> Result<PreparedBuild> {
    let p = root
        .join("truth")
        .join(build)
        .join(project)
        .join("targets.json");
    serde_json::from_slice(&std::fs::read(&p).with_context(|| format!("read {}", p.display()))?)
        .with_context(|| format!("parse {}", p.display()))
}

/// For each unit of the sample: (its full truth's identity, the truth cut to
/// the sample's functions). A sample function the truth lacks is an error: the
/// corpus is not the one the sample was generated on.
fn filtered_truth(root: &Path, s: &Sample) -> Result<Vec<(PreparedBuild, PreparedBuild)>> {
    let mut out = Vec::new();
    for (build, project) in s.units() {
        let full = read_truth(root, &build, &project)?;
        let mut cut: PreparedBuild = serde_json::from_value(serde_json::to_value(&full)?)?;
        let wanted: BTreeSet<(&str, &str)> = s
            .rows
            .iter()
            .filter(|r| r.build() == build && r.project == project)
            .map(|r| (r.binary.as_str(), r.function.as_str()))
            .collect();
        for (bin, b) in cut.binaries.iter_mut() {
            b.functions
                .retain(|f| wanted.contains(&(bin.as_str(), f.name.as_str())));
        }
        cut.binaries.retain(|_, b| !b.functions.is_empty());
        let found: usize = cut.binaries.values().map(|b| b.functions.len()).sum();
        anyhow::ensure!(
            found == wanted.len(),
            "{build}/{project}: the truth has {found} of the sample's {} functions; \
             this is not the corpus the sample was generated on",
            wanted.len()
        );
        // a function name occurring twice in a binary would be ambiguous
        out.push((full, cut));
    }
    Ok(out)
}

fn put(src: &Path, dst: &Path) -> Result<()> {
    if let (Ok(a), Ok(b)) = (std::fs::metadata(src), std::fs::metadata(dst)) {
        if a.len() == b.len() {
            return Ok(());
        }
    }
    std::fs::create_dir_all(dst.parent().unwrap())?;
    std::fs::copy(src, dst).with_context(|| format!("copy {}", src.display()))?;
    Ok(())
}

/// Build a corpus-shaped root holding only the sample's targets. `decompile`,
/// `rescore`, `sweep run` and `report --corpus` work on it as on the corpus.
pub fn prepare(corpus: &Path, s: &Sample, out: &Path) -> Result<()> {
    for (_, cut) in filtered_truth(corpus, s)? {
        let build = crate::rows::build_name(&cut.arch, &cut.compiler, &cut.config);
        let dir = out.join("truth").join(&build).join(&cut.project);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("targets.json"), serde_json::to_vec_pretty(&cut)?)?;
        for (bin, b) in &cut.binaries {
            for kind in ["stripped", "binaries"] {
                let rel = format!("{kind}/{build}/{}/{bin}", cut.project);
                put(&corpus.join(&rel), &out.join(&rel))?;
            }
            for f in &b.functions {
                put(&corpus.join(&f.source_path), &out.join(&f.source_path))?;
            }
        }
    }
    std::fs::write(
        out.join(MARKER),
        serde_json::to_vec_pretty(&serde_json::json!({
            "sample": true,
            "label": s.label(),
            "header": s.header,
        }))?,
    )?;
    Ok(())
}

/// Copy other tools' outputs from downloaded `eval-*` artifacts into the
/// sample root for the units of the sample. Returns tool -> units covered.
pub fn import_outputs(
    artifacts: &[PathBuf],
    s: &Sample,
    root: &Path,
    skip_tool: &str,
) -> Result<BTreeMap<String, BTreeSet<(String, String)>>> {
    let wanted = s.units();
    let mut covered: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
    for a in artifacts {
        let mut files = Vec::new();
        crate::rows::walk_sorted(a, &mut |p| {
            if p.file_name().is_some_and(|n| n == "records.jsonl.gz") {
                files.push(p.to_path_buf());
            }
        })?;
        for f in files {
            let c: Vec<_> = f
                .components()
                .rev()
                .skip(1)
                .take(4)
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            // project, build, tool, "results"
            if c.len() < 4 || c[3] != "results" {
                continue;
            }
            let (project, build, tool) = (c[0].clone(), c[1].clone(), c[2].clone());
            if tool == skip_tool || !wanted.contains(&(build.clone(), project.clone())) {
                continue;
            }
            let dst = root
                .join("results")
                .join(&tool)
                .join(&build)
                .join(&project)
                .join("records.jsonl.gz");
            if dst.exists() && std::fs::read(&dst)? != std::fs::read(&f)? {
                bail!("two artifacts hold different {tool} outputs for {build}/{project}");
            }
            put(&f, &dst)?;
            covered.entry(tool).or_default().insert((build, project));
        }
    }
    Ok(covered)
}

/// Rescore every tool under `root/results` with the normal scorer; one rows
/// file per tool in `rows_dir`.
pub fn rescore_all(root: &Path, rows_dir: &Path) -> Result<Vec<String>> {
    use std::io::Write;
    std::fs::create_dir_all(rows_dir)?;
    let mut tools = Vec::new();
    for e in std::fs::read_dir(root.join("results"))? {
        let e = e?;
        if e.file_type()?.is_dir() {
            tools.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    tools.sort();
    let cache = crate::dataset::ScoreCache::default();
    for t in &tools {
        let rows = crate::dataset::rescore(root, t, None, crate::ged::DEFAULT_BUDGET, &cache, &[])?;
        let mut w =
            std::io::BufWriter::new(std::fs::File::create(rows_dir.join(format!("{t}.jsonl")))?);
        for r in &rows {
            serde_json::to_writer(&mut w, r)?;
            w.write_all(b"\n")?;
        }
        w.flush()?;
    }
    Ok(tools)
}

/// Keep only the rows of units every tool has an output for. Returns the
/// number of rows left out.
pub fn restrict_to_common_units(
    table: &mut Table,
    covered: &BTreeMap<String, BTreeSet<(String, String)>>,
) -> usize {
    let before = table.len();
    table.retain(|k, per| {
        let u = (k.build(), k.project.clone());
        per.keys()
            .all(|t| covered.get(t).is_none_or(|c| c.contains(&u)))
    });
    before - table.len()
}

/// Baseline of one tool's sample rows, for `check`.
#[derive(Debug, Serialize, Deserialize)]
pub struct Baseline {
    pub sample_rule: String,
    pub tool: String,
    pub scorer: String,
    pub rows: usize,
    pub scored: usize,
    pub perfect: usize,
    pub total_distance: f64,
    /// row key -> GED value of a scored row
    pub ged: BTreeMap<String, f64>,
}

fn key_string(k: &RowKey) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}",
        k.project, k.arch, k.compiler, k.config, k.binary, k.function
    )
}

pub fn baseline_of(rows: &[Row], tool: &str) -> Result<Baseline> {
    anyhow::ensure!(!rows.is_empty(), "no rows");
    let scorers: BTreeSet<_> = rows.iter().map(|r| r.scorer.clone()).collect();
    anyhow::ensure!(scorers.len() == 1, "rows from several scorers");
    let mut ged = BTreeMap::new();
    for r in rows {
        if let (Outcome::Scored, Some(g)) = (r.outcome, &r.ged) {
            ged.insert(key_string(&r.key), g.value);
        }
    }
    Ok(Baseline {
        sample_rule: RULE.into(),
        tool: tool.into(),
        scorer: scorers.into_iter().next().unwrap_or_default(),
        rows: rows.len(),
        scored: ged.len(),
        perfect: ged.values().filter(|v| **v == 0.0).count(),
        total_distance: ged.values().sum(),
        ged,
    })
}

/// Compare a run with a baseline. Ok(report) when no worse; Err(report) when
/// the perfect count or the number of scored rows dropped. The total distance
/// over the rows both scored is always shown next to the perfect count.
pub fn check(base: &Baseline, now: &Baseline) -> std::result::Result<String, String> {
    let mut out = String::new();
    if base.scorer != now.scorer {
        return Err(format!(
            "scorer changed ({} -> {}): rebuild the baseline with `sample baseline`\n",
            base.scorer, now.scorer
        ));
    }
    if base.rows != now.rows {
        return Err(format!(
            "sample has {} rows, baseline {}\n",
            now.rows, base.rows
        ));
    }
    let both: Vec<_> = now
        .ged
        .iter()
        .filter_map(|(k, v)| base.ged.get(k).map(|b| (*b, *v)))
        .collect();
    let (db, dn): (f64, f64) = both.iter().fold((0.0, 0.0), |a, (b, n)| (a.0 + b, a.1 + n));
    let lost = now
        .ged
        .iter()
        .filter(|(k, v)| **v != 0.0 && base.ged.get(*k) == Some(&0.0))
        .count();
    let gained = now
        .ged
        .iter()
        .filter(|(k, v)| **v == 0.0 && base.ged.get(*k).is_some_and(|b| *b != 0.0))
        .count();
    out.push_str(&format!(
        "perfect {} -> {} ({lost} lost, {gained} gained)\nscored {} -> {}\ntotal distance on the {} rows both scored {db} -> {dn}\n",
        base.perfect, now.perfect, base.scored, now.scored, both.len()
    ));
    if now.perfect < base.perfect || now.scored < base.scored {
        Err(out)
    } else {
        Ok(out)
    }
}

/// What the report says of itself.
pub fn meta(s: &Sample, tool_note: &str, extra: Vec<String>) -> crate::report::Meta {
    let mut notes = vec![
        format!("{}. Rows are a pinned subset chosen without any tool's score ({}); results here are a check, never a ranking.", s.label(), s.header.rule),
        format!(
            "{} binaries in {} builds from {} projects; band quotas {:?}.",
            s.header.binaries, s.header.builds, s.header.projects, s.header.quota
        ),
        tool_note.to_string(),
    ];
    notes.extend(extra);
    crate::report::Meta {
        title: format!("FreshBench M1 {}", s.label()),
        corpus: format!("M1 sample set (dataset {})", s.header.corpus_revision),
        pins: BTreeMap::new(),
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepare::{PreparedBinary, SelectedFunction};

    /// A synthetic corpus: 2 archs x 2 builds, 3 projects, one big binary each.
    fn corpus(dir: &Path) {
        let projects = ["a__a", "b__b", "c__c"];
        for (arch, builds) in [
            ("x86_64", ["gcc-O0", "clang-O2"]),
            ("aarch64", ["gcc-O0", "clang-O2"]),
        ] {
            for b in builds {
                let (compiler, config) = b.split_once('-').unwrap();
                let bn = crate::rows::build_name(arch, compiler, config);
                for p in projects {
                    let tu = format!("sources/{arch}/{p}/0123.main.c");
                    let mut text = String::new();
                    let mut fns = Vec::new();
                    for i in 0..70 {
                        let body = match i % 3 {
                            0 => "return 1;".to_string(),
                            1 => format!("if (x > {i}) {{ return 2; }} return 3;"),
                            _ => "while (x) { if (x & 1) { x--; } else { x -= 2; } } return x;"
                                .to_string(),
                        };
                        text.push_str(&format!("int f{i}(int x) {{ {body} }}\n"));
                        fns.push(SelectedFunction {
                            name: format!("f{i}"),
                            source: "main.c".into(),
                            address: 0x1000 + i as u64 * 16,
                            high_pc: None,
                            selection_key: String::new(),
                            thumb: false,
                            tu_sha256: "ab".into(),
                            source_path: tu.clone(),
                        });
                    }
                    std::fs::create_dir_all(dir.join(format!("sources/{arch}/{p}"))).unwrap();
                    std::fs::write(dir.join(&tu), text).unwrap();
                    let pb = PreparedBuild {
                        project: p.into(),
                        arch: arch.into(),
                        compiler: compiler.into(),
                        config: config.into(),
                        flags: format!("-{config}"),
                        compiler_version: "x".into(),
                        binaries: [
                            (
                                "big".to_string(),
                                PreparedBinary {
                                    sha256: "x".into(),
                                    stripped_sha256: "y".into(),
                                    strip_tool: "s".into(),
                                    functions: fns,
                                },
                            ),
                            (
                                "tiny".to_string(),
                                PreparedBinary {
                                    sha256: "x".into(),
                                    stripped_sha256: "y".into(),
                                    strip_tool: "s".into(),
                                    functions: vec![],
                                },
                            ),
                        ]
                        .into(),
                    };
                    let d = dir.join("truth").join(&bn).join(p);
                    std::fs::create_dir_all(&d).unwrap();
                    std::fs::write(d.join("targets.json"), serde_json::to_vec(&pb).unwrap())
                        .unwrap();
                    for kind in ["stripped", "binaries"] {
                        let d = dir.join(kind).join(&bn).join(p);
                        std::fs::create_dir_all(&d).unwrap();
                        std::fs::write(d.join("big"), b"elf").unwrap();
                    }
                }
            }
        }
    }

    fn gen(dir: &Path) -> Sample {
        generate(&Inputs {
            root: dir,
            manifest: None,
            revision: "rev",
            clone_audits: &[],
        })
        .unwrap()
    }

    #[test]
    fn selection_is_deterministic_stratified_and_roundtrips() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let a = gen(d.path());
        let b = gen(d.path());
        assert_eq!(a.render().unwrap(), b.render().unwrap());
        assert_eq!(Sample::parse(&a.render().unwrap()).unwrap(), a);
        // one binary per build, every build covered, project cap respected
        assert_eq!(a.header.builds, 4);
        assert_eq!(a.header.binaries, 4);
        let mut per_project: BTreeMap<&str, usize> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for r in &a.rows {
            if seen.insert((r.build(), r.project.clone())) {
                *per_project.entry(r.project.as_str()).or_default() += 1;
            }
        }
        assert!(per_project.values().all(|n| *n <= PROJECT_CAP));
        // band quotas are never exceeded and straight-line, branching bands are present
        for (bi, band) in BANDS.iter().enumerate() {
            for u in a.units() {
                let n = a
                    .rows
                    .iter()
                    .filter(|r| (r.build(), r.project.clone()) == u && r.band == band.0)
                    .count();
                assert!(n <= QUOTA[bi]);
            }
        }
        assert!(a.rows.iter().any(|r| r.band == "straight-line"));
        assert!(a.rows.iter().any(|r| r.band == "3-5"));
        assert!(a.rows.iter().any(|r| r.band == "6-20"));
    }

    #[test]
    fn selection_ignores_row_order_and_never_reads_results() {
        // the generator takes only truth and sources: results/ cannot matter
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let before = gen(d.path()).render().unwrap();
        std::fs::create_dir_all(d.path().join("results/tool/gcc-O0/a__a")).unwrap();
        std::fs::write(
            d.path().join("results/tool/gcc-O0/a__a/records.jsonl.gz"),
            b"junk",
        )
        .unwrap();
        assert_eq!(gen(d.path()).render().unwrap(), before);
    }

    #[test]
    fn clone_copies_are_not_selected() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let plain = gen(d.path());
        let victim = plain.rows[0].clone();
        let audit: Report = serde_json::from_value(serde_json::json!({
            "arch": victim.arch, "rows": 1, "functions": 2, "unreadable": 0,
            "levels": [{"level": "renamed", "groups": 1, "cross_project_groups": 0,
              "redundant_functions": 1, "redundant_rows": 1, "redundant_functions_50_tokens": 0,
              "top": [{"tokens": 9, "projects": 1, "members": [
                {"project": victim.project, "source": "main.c", "name": "other", "rows": 1, "tokens": 9},
                {"project": victim.project, "source": victim.source, "name": victim.function, "rows": 1, "tokens": 9}]}]}]
        })).unwrap();
        let s = generate(&Inputs {
            root: d.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[audit],
        })
        .unwrap();
        assert!(!s
            .rows
            .iter()
            .any(|r| r.identity() == victim.identity() && r.arch == victim.arch));
    }

    #[test]
    fn prepared_root_has_only_the_samples_targets_and_the_same_truth() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let s = gen(d.path());
        let out = tempfile::tempdir().unwrap();
        prepare(d.path(), &s, out.path()).unwrap();
        let t = crate::dataset::targets(out.path()).unwrap();
        assert_eq!(t.len(), s.rows.len());
        assert!(out.path().join(MARKER).is_file());
        let full = crate::dataset::targets(d.path()).unwrap();
        for x in &t {
            let y = full.iter().find(|f| f.key == x.key).unwrap();
            assert_eq!(
                (x.address, &x.source_path, &x.flags),
                (y.address, &y.source_path, &y.flags)
            );
        }
        // files listed for download cover what prepare copied
        let files = needed_files(&s, Some(d.path())).unwrap();
        assert!(files.iter().all(|f| d.path().join(f).is_file()));
        // a truth that lacks a sample function is refused
        let mut bad = s.clone();
        bad.rows[0].function = "nope".into();
        assert!(prepare(d.path(), &bad, out.path()).is_err());
    }

    #[test]
    fn checked_in_sample_is_consistent() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/m1/sample.jsonl");
        let s = Sample::read(&p).unwrap();
        assert_eq!(s.render().unwrap(), std::fs::read_to_string(&p).unwrap());
        // every binary is a file of the pinned manifest
        let m = crate::manifest::read(&p.with_file_name("manifest.jsonl.gz")).unwrap();
        let paths: HashSet<_> = m.iter().map(|e| e.path.as_str()).collect();
        for f in needed_files(&s, None).unwrap() {
            assert!(paths.contains(f.as_str()), "{f} is not in the M1 manifest");
        }
    }

    /// Regenerates the checked-in file from the real corpus; set
    /// FRESHBENCH_M1_ROOT to a download of M1 (truth and the sources of the
    /// chosen binaries are enough).
    #[test]
    fn checked_in_sample_regenerates_byte_for_byte() {
        let Ok(root) = std::env::var("FRESHBENCH_M1_ROOT") else {
            eprintln!("skipped: FRESHBENCH_M1_ROOT is not set");
            return;
        };
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/m1");
        let audits: Vec<Report> = ["x86_64", "i686", "aarch64", "armv7"]
            .iter()
            .map(|a| {
                serde_json::from_slice(
                    &std::fs::read(dir.join(format!("duplicates-{a}.json"))).unwrap(),
                )
                .unwrap()
            })
            .collect();
        let want = Sample::read(&dir.join("sample.jsonl")).unwrap();
        let got = generate(&Inputs {
            root: Path::new(&root),
            manifest: Some(&dir.join("manifest.jsonl.gz")),
            revision: &want.header.corpus_revision,
            clone_audits: &audits,
        })
        .unwrap();
        assert_eq!(
            got.render().unwrap(),
            std::fs::read_to_string(dir.join("sample.jsonl")).unwrap()
        );
    }

    fn base(tool: &str, v: &[(&str, f64)], scorer: &str) -> Baseline {
        let ged: BTreeMap<String, f64> = v.iter().map(|(k, x)| (k.to_string(), *x)).collect();
        Baseline {
            sample_rule: RULE.into(),
            tool: tool.into(),
            scorer: scorer.into(),
            rows: 3,
            scored: ged.len(),
            perfect: ged.values().filter(|x| **x == 0.0).count(),
            total_distance: ged.values().sum(),
            ged,
        }
    }

    #[test]
    fn check_fails_on_fewer_perfect_or_scored_and_names_both() {
        let b = base("t", &[("a", 0.0), ("b", 4.0), ("c", 0.0)], "s");
        // same perfect count but more distance: passes, and says so
        let ok = check(&b, &base("t", &[("a", 0.0), ("b", 9.0), ("c", 0.0)], "s")).unwrap();
        assert!(ok.contains("4 -> 9"), "{ok}");
        // a perfect lost and another gained: the count is equal, so it passes
        assert!(check(&b, &base("t", &[("a", 0.0), ("b", 0.0), ("c", 3.0)], "s")).is_ok());
        let e = check(&b, &base("t", &[("a", 0.0), ("b", 4.0), ("c", 2.0)], "s")).unwrap_err();
        assert!(
            e.contains("perfect 2 -> 1") && e.contains("total distance"),
            "{e}"
        );
        assert!(check(&b, &base("t", &[("a", 0.0), ("b", 4.0)], "s")).is_err());
        assert!(check(
            &b,
            &base("t", &[("a", 0.0), ("b", 4.0), ("c", 0.0)], "other")
        )
        .unwrap_err()
        .contains("scorer"));
    }

    #[test]
    fn comparison_keeps_only_units_every_tool_has() {
        let mk = |p: &str| RowKey {
            project: p.into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O0".into(),
            binary: "b".into(),
            function: "f".into(),
        };
        let row = |p: &str, t: &str| {
            let mut r: Row = serde_json::from_value(serde_json::json!({
                "project": p, "arch": "x86_64", "compiler": "gcc", "config": "O0", "binary": "b",
                "function": "f", "tool": t, "outcome": "no_output", "scorer": "s"}))
            .unwrap();
            r.key = mk(p);
            r
        };
        let mut table = Table::new();
        for p in ["p1", "p2"] {
            for t in ["mine", "other"] {
                table
                    .entry(mk(p))
                    .or_default()
                    .insert(t.to_string(), row(p, t));
            }
        }
        let covered: BTreeMap<_, _> = [(
            "other".to_string(),
            [("gcc-O0".to_string(), "p1".to_string())].into(),
        )]
        .into();
        assert_eq!(restrict_to_common_units(&mut table, &covered), 1);
        assert_eq!(table.len(), 1);
    }
}
