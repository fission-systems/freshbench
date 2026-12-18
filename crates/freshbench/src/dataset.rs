//! A dataset tree: targets (functions to decompile), their source TUs, and
//! each tool's decompiled code.
//!
//! Layout: see `corpus` for prepared trees and assembled corpus manifests.
//!   sources/<arch>/<project>/<tu>.c  preprocessed translation units
//!   results/<tool>/<build>/<project>/records.jsonl.gz   {binary, function, code}

use std::collections::{BTreeMap, HashMap};
use std::io::BufRead;
use std::path::Path;

use anyhow::{Context, Result};
use rayon::prelude::*;
use serde::Deserialize;

use crate::language::Language;
use crate::profile::{self, Stage};
use crate::rows::{open_lines, split_build, GedScore, Outcome, Row, RowKey};
use crate::{cfg, csyntax, ged, manifest, score, taxonomy};

#[derive(Clone, Debug)]
pub struct Target {
    pub key: RowKey,
    pub address: Option<u64>,
    pub source_path: String,
    /// the function's source file in the project (selection identity)
    pub source: String,
    /// unstripped binary, relative to the root (type ground truth)
    pub binary_path: Option<String>,
    /// the build's optimization flags (recompilation)
    pub flags: String,
    /// sha256 of the unstripped binary, as the truth records it
    pub binary_sha256: String,
    /// the DIE and unit offsets the truth recorded (newer truth only)
    pub truth_die: Option<(u64, u64)>,
    /// the language of the corpus the target is from (`Language`)
    pub language: crate::language::Language,
    /// the declaration line, the qualified name and the linkage name the truth
    /// recorded (`SelectedFunction`); None for C
    pub line: Option<u32>,
    pub qualified_name: Option<String>,
    pub linkage_name: Option<String>,
}

/// Targets in an assembled corpus or per-project prepared tree.
pub fn targets(root: &Path) -> Result<Vec<Target>> {
    let targets = prepared_targets(root)?;
    anyhow::ensure!(
        !targets.is_empty(),
        "no prepared targets in {}",
        root.display()
    );
    // a corpus is one language, and this build must be able to score it
    let language = targets[0].language;
    anyhow::ensure!(
        targets.iter().all(|t| t.language == language),
        "{} mixes languages: a corpus has one",
        root.display()
    );
    language
        .ensure_supported()
        .with_context(|| format!("corpus {}", root.display()))?;
    Ok(targets)
}

fn prepared_targets(root: &Path) -> Result<Vec<Target>> {
    let mut out = BTreeMap::new();
    for u in crate::corpus::units(root)? {
        let pb = &u.targets;
        for (bin, b) in &pb.binaries {
            for f in &b.functions {
                let key = RowKey {
                    project: pb.project.clone(),
                    arch: pb.arch.clone(),
                    compiler: pb.compiler.clone(),
                    config: pb.config.clone(),
                    binary: bin.clone(),
                    function: f.name.clone(),
                };
                out.insert(
                    key.clone(),
                    Target {
                        key,
                        address: Some(f.address),
                        source_path: f.source_path.clone(),
                        source: f.source.clone(),
                        binary_path: Some(format!("{}/{bin}", u.binaries)),
                        flags: pb.flags.clone(),
                        binary_sha256: b.sha256.clone(),
                        truth_die: f.die_offset.zip(f.cu_offset),
                        language: pb.language,
                        line: f.line,
                        qualified_name: f.qualified_name.clone(),
                        linkage_name: f.linkage_name.clone(),
                    },
                );
            }
        }
    }
    Ok(out.into_values().collect())
}

#[derive(Deserialize)]
struct Rec {
    binary: String,
    function: String,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    evidence: Option<crate::evidence::Evidence>,
}

/// What a tool's run left for one row: its code (empty when none), the
/// error the adapter recorded, and the tool's line mappings and variables.
pub type Output = (String, Option<String>, Option<crate::evidence::Evidence>);

/// Decompiled code of one tool, keyed by row.
pub fn records(root: &Path, tool: &str) -> Result<HashMap<RowKey, Output>> {
    records_in(&root.join("results").join(tool))
}

/// Records under `base/<build>/<project>/records.jsonl.gz`.
pub fn records_in(base: &Path) -> Result<HashMap<RowKey, Output>> {
    let mut files = Vec::new();
    for build in sorted_dir(base)? {
        let Ok((arch, compiler, config)) = split_build(&build) else {
            continue;
        };
        for project in sorted_dir(&base.join(&build))? {
            let f = base.join(&build).join(&project).join("records.jsonl.gz");
            if f.exists() {
                files.push((f, project, arch.clone(), compiler.clone(), config.clone()));
            }
        }
    }
    let parts: Vec<Result<Vec<(RowKey, Output)>>> = files
        .par_iter()
        .map(|(f, project, arch, compiler, config)| {
            let mut v = Vec::new();
            for line in open_lines(f)?.lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                let r: Rec = serde_json::from_str(&line)?;
                let key = RowKey {
                    project: project.clone(),
                    arch: arch.clone(),
                    compiler: compiler.clone(),
                    config: config.clone(),
                    binary: r.binary,
                    function: r.function,
                };
                v.push((key, (r.code.unwrap_or_default(), r.error, r.evidence)));
            }
            Ok(v)
        })
        .collect();
    let mut out = HashMap::new();
    for p in parts {
        out.extend(p?);
    }
    Ok(out)
}

fn sorted_dir(p: &Path) -> Result<Vec<String>> {
    let mut v: Vec<String> = std::fs::read_dir(p)
        .with_context(|| format!("read_dir {}", p.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    Ok(v)
}

/// What a (function, output) pair scored; cached by content.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
pub struct Cached {
    pub outcome: Outcome,
    pub ged: Option<GedScore>,
    #[serde(default)]
    pub joern_ged: Option<GedScore>,
    #[serde(default)]
    pub types: Option<crate::types::TypeScore>,
    pub tags: Vec<String>,
    #[serde(default)]
    pub text: Option<crate::recovery::TextScore>,
}

/// Bumped whenever a metric's definition changes, so cached scores are not reused across definitions.
pub const METRICS_REV: &str = "fbcfg2+joern2+types2+text1";

/// Content-addressed scores: the key is sha256(scorer | metrics revision |
/// budget | function name | source definition fingerprint and DWARF signature |
/// output sha256), so the same source function
/// and the same output text are scored once - across optimization levels,
/// architectures, tools and runs - and always get the same score. Persisted as
/// append-only JSON lines; on load the first value for a key wins.
#[derive(Default)]
pub struct ScoreCache {
    map: std::sync::Mutex<HashMap<String, std::sync::Arc<std::sync::OnceLock<Cached>>>>,
    new: std::sync::Mutex<Vec<(String, Cached)>>,
    ged: GedCache,
    pub hits: std::sync::atomic::AtomicU64,
    pub misses: std::sync::atomic::AtomicU64,
}

type GedCell = std::sync::Arc<std::sync::OnceLock<GedScore>>;

/// Independent from whole-row caching: output text/evidence may change while
/// the ordered CFG pair stays identical. Never bypass evidence validation.
#[derive(Default)]
struct GedCache {
    map: std::sync::Mutex<HashMap<String, GedCell>>,
    new: std::sync::Mutex<Vec<(String, GedScore)>>,
}

impl GedCache {
    fn path(path: &Path) -> std::path::PathBuf {
        let mut name = path.as_os_str().to_os_string();
        name.push(".ged.jsonl");
        name.into()
    }

    fn key(
        language: Language,
        budget: u64,
        backend: &str,
        a: &cfg::Graph,
        b: &cfg::Graph,
    ) -> String {
        // Keep raw node/edge order, direction and budget: approximate GED
        // depends on the order in which the deterministic search expands.
        manifest::sha256_bytes(
            format!(
                "ged-v1|{}|{METRICS_REV}|{budget}|{backend}|{a:?}|{b:?}",
                score::scorer_of(language)
            )
            .as_bytes(),
        )
    }

    fn get_or_compute(&self, key: String, compute: impl FnOnce() -> GedScore) -> GedScore {
        let cell = {
            let mut map = self.map.lock().unwrap();
            map.entry(key.clone()).or_default().clone()
        };
        cell.get_or_init(|| {
            let value = compute();
            self.new.lock().unwrap().push((key, value.clone()));
            value
        })
        .clone()
    }

    fn load(&self, path: &Path) -> Result<()> {
        let path = Self::path(path);
        if path.exists() {
            let mut map = self.map.lock().unwrap();
            for line in open_lines(&path)?.lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                #[derive(Deserialize)]
                struct Entry {
                    key: String,
                    value: GedScore,
                }
                let entry: Entry = serde_json::from_str(&line)?;
                map.entry(entry.key)
                    .or_insert_with(|| std::sync::Arc::new(std::sync::OnceLock::from(entry.value)));
            }
        }
        Ok(())
    }

    fn save(&self, path: &Path) -> Result<()> {
        use std::io::Write;
        let mut new = self.new.lock().unwrap();
        if new.is_empty() {
            return Ok(());
        }
        new.sort_by(|a, b| a.0.cmp(&b.0));
        let mut f = std::io::BufWriter::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(Self::path(path))?,
        );
        for (key, value) in new.iter() {
            serde_json::to_writer(&mut f, &serde_json::json!({"key": key, "value": value}))?;
            f.write_all(b"\n")?;
        }
        f.flush()?;
        new.clear();
        Ok(())
    }
}

fn metric_ged(
    cache: Option<(&ScoreCache, Language)>,
    backend: &str,
    a: &cfg::Graph,
    b: &cfg::Graph,
    budget: u64,
) -> GedScore {
    let compute = || {
        let d = ged::distance_with_budget(a, b, budget);
        GedScore {
            value: d.value as f64,
            exact: d.exact,
            lower_bound: Some(d.lower_bound as f64),
            method: d.method.to_string(),
            source_nodes: Some(a.nodes() as u32),
            source_edges: Some(a.edges.len() as u32),
            output_nodes: Some(b.nodes() as u32),
            output_edges: Some(b.edges.len() as u32),
        }
    };
    match cache {
        Some((cache, language)) => cache
            .ged
            .get_or_compute(GedCache::key(language, budget, backend, a, b), compute),
        None => compute(),
    }
}

impl ScoreCache {
    pub fn load(path: &Path) -> Result<ScoreCache> {
        let c = ScoreCache::default();
        if path.exists() {
            let mut m = c.map.lock().unwrap();
            for line in open_lines(path)?.lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                #[derive(Deserialize)]
                struct L {
                    key: String,
                    value: Cached,
                }
                let l: L = serde_json::from_str(&line)?;
                m.entry(l.key)
                    .or_insert_with(|| std::sync::Arc::new(std::sync::OnceLock::from(l.value)));
            }
        }
        c.ged.load(path)?;
        Ok(c)
    }

    pub fn key(
        language: Language,
        budget: u64,
        function: &str,
        src_fp: &str,
        out_sha: &str,
    ) -> String {
        Self::key_at(METRICS_REV, language, budget, function, src_fp, out_sha)
    }

    /// The key under a given metrics revision: a change to a CFG builder, the
    /// vendored rust-joern or the type classes bumps `METRICS_REV`, so no score
    /// from an older definition is ever returned.
    fn key_at(
        rev: &str,
        language: Language,
        budget: u64,
        function: &str,
        src_fp: &str,
        out_sha: &str,
    ) -> String {
        manifest::sha256_bytes(
            format!(
                "{}|{rev}|budget={budget}|{function}|{src_fp}|{out_sha}",
                score::scorer_of(language)
            )
            .as_bytes(),
        )
    }

    /// One worker computes a missing key; other workers wait for that key
    /// without holding the map lock. Unrelated keys can run concurrently.
    fn get_or_compute(&self, k: String, compute: impl FnOnce() -> Cached) -> Cached {
        use std::sync::atomic::Ordering;
        let cell = {
            let mut map = self.map.lock().unwrap();
            map.entry(k.clone()).or_default().clone()
        };
        let mut computed = false;
        let value = cell.get_or_init(|| {
            computed = true;
            self.misses.fetch_add(1, Ordering::Relaxed);
            let value = compute();
            self.new.lock().unwrap().push((k, value.clone()));
            value
        });
        if !computed {
            self.hits.fetch_add(1, Ordering::Relaxed);
        }
        value.clone()
    }

    pub fn len(&self) -> usize {
        self.map.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Append this run's new entries, sorted by key, to `path`.
    pub fn save(&self, path: &Path) -> Result<usize> {
        use std::io::Write;
        let mut new = std::mem::take(&mut *self.new.lock().unwrap());
        new.sort_by(|a, b| a.0.cmp(&b.0));
        let mut f = std::io::BufWriter::new(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?,
        );
        for (key, value) in &new {
            serde_json::to_writer(&mut f, &serde_json::json!({"key": key, "value": value}))?;
            f.write_all(b"\n")?;
        }
        f.flush()?;
        self.ged.save(path)?;
        Ok(new.len())
    }
}

/// Score `tool` on every target (or the first `limit` source TUs' targets). Rows sorted by key.
/// Score `tool`'s records under `root`. A non-empty `builds` (arch-qualified
/// names, `rows::build_name`) keeps only those builds' functions, so a job that
/// decompiled one build scores only that build.
pub fn rescore(
    root: &Path,
    tool: &str,
    limit_tus: Option<usize>,
    budget: u64,
    cache: &ScoreCache,
    builds: &[String],
) -> Result<Vec<Row>> {
    let code = {
        let _p = profile::phase(Stage::CorpusLoad);
        records(root, tool)?
    };
    rescore_records(root, &code, tool, limit_tus, budget, cache, builds)
}

/// [`rescore`] with the records given (a sweep keeps them outside the corpus).
pub fn rescore_records(
    root: &Path,
    code: &HashMap<RowKey, Output>,
    tool: &str,
    limit_tus: Option<usize>,
    budget: u64,
    cache: &ScoreCache,
    builds: &[String],
) -> Result<Vec<Row>> {
    rescore_records_with(
        root, code, tool, limit_tus, budget, cache, builds, None, None,
    )
}

/// [`rescore`] with the ground truth read from a truth artifact
/// ([`crate::truth`]) instead of rebuilt from the sources and binaries. The
/// rows are the same bytes as without it.
pub fn rescore_with_truth(
    root: &Path,
    tool: &str,
    limit_tus: Option<usize>,
    budget: u64,
    cache: &ScoreCache,
    builds: &[String],
    truth: &crate::truth::Store,
) -> Result<Vec<Row>> {
    let code = {
        let _p = profile::phase(Stage::CorpusLoad);
        records(root, tool)?
    };
    rescore_records_with(
        root,
        &code,
        tool,
        limit_tus,
        budget,
        cache,
        builds,
        Some(truth),
        None,
    )
}

/// [`rescore`] / [`rescore_with_truth`] for one shard of a job's binaries
/// ([`crate::shard`]): only the binaries the shard holds are scored, so a job
/// that decompiled its shard emits no `no_record` row for the others'.
#[allow(clippy::too_many_arguments)]
pub fn rescore_shard(
    root: &Path,
    tool: &str,
    limit_tus: Option<usize>,
    budget: u64,
    cache: &ScoreCache,
    builds: &[String],
    truth: Option<&crate::truth::Store>,
    shard: crate::shard::Shard,
) -> Result<Vec<Row>> {
    // a shard that holds no binary of the job's builds decompiled nothing and
    // left no results: a valid, empty result, not a missing one
    let holds_any = crate::corpus::units(root)?
        .iter()
        .filter(|u| builds.is_empty() || builds.contains(&u.build))
        .any(|u| {
            u.targets
                .binaries
                .keys()
                .any(|b| shard.keeps(&u.build, &u.targets.project, b))
        });
    if !holds_any {
        return Ok(Vec::new());
    }
    let code = {
        let _p = profile::phase(Stage::CorpusLoad);
        records(root, tool)?
    };
    rescore_records_with(
        root,
        &code,
        tool,
        limit_tus,
        budget,
        cache,
        builds,
        truth,
        Some(&shard),
    )
}

/// [`rescore_records`] with an optional truth artifact. The artifact must
/// hold every target scored here, for the binaries and scorer in use
/// ([`crate::truth::Store::check`]); otherwise this is an error, never a
/// silent rebuild.
#[allow(clippy::too_many_arguments)]
pub fn rescore_records_with(
    root: &Path,
    code: &HashMap<RowKey, Output>,
    tool: &str,
    limit_tus: Option<usize>,
    budget: u64,
    cache: &ScoreCache,
    builds: &[String],
    truth: Option<&crate::truth::Store>,
    shard: Option<&crate::shard::Shard>,
) -> Result<Vec<Row>> {
    let mut targets = {
        let _p = profile::phase(Stage::CorpusLoad);
        targets(root)?
    };
    if !builds.is_empty() {
        targets.retain(|t| {
            let b = crate::rows::build_name(&t.key.arch, &t.key.compiler, &t.key.config);
            builds.contains(&b)
        });
    }
    if shard.is_some() {
        targets
            .retain(|t| crate::shard::keeps(shard, &t.key.build(), &t.key.project, &t.key.binary));
    }
    if let Some(store) = truth {
        let _p = profile::phase(Stage::TruthLoad);
        store.check(&targets)?;
        // before any binary is decoded: what is on disk is what was built from
        store.check_inputs(root, &targets)?;
    }
    let mut by_tu: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
    for t in &targets {
        by_tu.entry(t.source_path.as_str()).or_default().push(t);
    }
    let groups: Vec<_> = by_tu
        .into_iter()
        .take(limit_tus.unwrap_or(usize::MAX))
        .collect();
    let sigs = SignatureCache::default();
    let starts = {
        let _p = profile::phase(Stage::InstructionIndex);
        match truth
            .map(|store| store.instruction_starts(&targets))
            .transpose()?
            .flatten()
        {
            Some(index) => index,
            None => instruction_starts(root, &targets)?,
        }
    };
    let imports = {
        let _p = profile::phase(Stage::BinaryImports);
        match truth {
            Some(store) => store.imports_map(&targets),
            None => binary_imports(root, &targets)?,
        }
    };
    let ids = {
        let _p = profile::phase(Stage::Identities);
        match truth {
            Some(store) => store.identities(&targets),
            None => identities(root, &targets)?,
        }
    };
    let clones = match truth {
        Some(store) => store.compiler_clones(&targets),
        None => compiler_clones(root, &targets)?,
    };
    // Recursive-descent parsers and the CFG builder recurse with the nesting of the
    // text; deeply nested decompiler output overflows a default thread stack.
    let pool = big_stack_pool()?;
    profile::note("jobs", pool.current_num_threads());
    let _parallel = profile::phase(Stage::ScoreParallel);
    let mut rows: Vec<Row> = pool.install(|| {
        groups
            .par_iter()
            .flat_map_iter(|(sp, ts)| {
                score_tu(
                    root, sp, ts, code, tool, budget, cache, &sigs, &starts, &imports, &ids,
                    &clones, truth,
                )
            })
            .collect()
    });
    drop(_parallel);
    rows.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(rows)
}

/// (unstripped binary, function entry) -> where an instruction of that
/// function may start, in any of its address ranges (`dwarf::ranges`). Each
/// binary is read once.
pub type StartsMap = HashMap<(String, u64), crate::evidence::Starts>;

/// A binary that cannot be read or whose DWARF cannot be parsed is an error:
/// without its instruction index every output for it would read as having no
/// valid line mapping, an infrastructure failure charged to the tool.
pub fn instruction_starts(root: &Path, targets: &[Target]) -> Result<StartsMap> {
    let mut by_bin: BTreeMap<&str, Vec<(&str, u64)>> = BTreeMap::new();
    for t in targets {
        if let (Some(b), Some(a)) = (&t.binary_path, t.address) {
            by_bin
                .entry(b.as_str())
                .or_default()
                .push((t.key.arch.as_str(), a));
        }
    }
    let per_bin: Vec<Result<Vec<_>>> = by_bin
        .par_iter()
        .map(|(bin, fns)| {
            let p = root.join(bin);
            let data = std::fs::read(&p)
                .with_context(|| format!("instruction index: read {}", p.display()))?;
            let file = crate::evidence::InstructionFile::new(&data)
                .with_context(|| format!("instruction index: DWARF ranges of {}", p.display()))?;
            let ranges = {
                let _s = profile::span(Stage::DwarfRanges);
                crate::dwarf::ranges_in(file.file()).with_context(|| {
                    format!("instruction index: DWARF ranges of {}", p.display())
                })?
            };
            Ok(fns
                .iter()
                .filter_map(|(arch, low)| {
                    // every range of the function: both parts of a split one
                    let parts = ranges.get(low).map(Vec::as_slice);
                    let st = file.starts(arch, *low, parts)?;
                    Some(((bin.to_string(), *low), st))
                })
                .collect())
        })
        .collect();
    let mut out = StartsMap::new();
    for r in per_bin {
        out.extend(r?);
    }
    Ok(out)
}

/// The stable identity of every target ([`crate::identity`]): the truth's
/// binary sha256 and address, and the DIE and unit of the subprogram that is
/// the function, from the unstripped binary's DWARF.
///
/// A target with no single DIE (none at its address, or several the name and
/// source file cannot tell apart) keeps the truth's sha256 and address only;
/// such an identity joins by its name key. Truth that records a DIE must agree
/// with the DWARF: a disagreement is an error, not a choice.
pub fn identities(
    root: &Path,
    targets: &[Target],
) -> Result<HashMap<RowKey, crate::identity::FunctionIdentity>> {
    use crate::identity::FunctionIdentity;
    let mut by_bin: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
    let mut out = HashMap::new();
    for t in targets {
        let base = FunctionIdentity::base(&t.binary_sha256, t.address.unwrap_or(0));
        match (&t.binary_path, t.address) {
            (Some(b), Some(_)) => by_bin.entry(b.as_str()).or_default().push(t),
            _ => {
                out.insert(t.key.clone(), base);
            }
        }
    }
    let per_bin: Vec<Result<Vec<(RowKey, FunctionIdentity)>>> = by_bin
        .par_iter()
        .map(|(bin, ts)| {
            let p = root.join(bin);
            let subs = match std::fs::read(&p) {
                Ok(data) => {
                    // a DIE offset means something only in the binary the
                    // truth describes
                    let got = manifest::sha256_bytes(&data);
                    if let Some(t) = ts.iter().find(|t| t.binary_sha256 != got) {
                        anyhow::bail!(
                            "identity: {} has sha256 {got}, the truth says {}",
                            p.display(),
                            t.binary_sha256
                        );
                    }
                    crate::dwarf::subprograms(&data).with_context(|| {
                        format!("identity: DWARF subprograms of {}", p.display())
                    })?
                }
                Err(_) => Vec::new(),
            };
            let mut v = Vec::new();
            for t in ts {
                let (id, _, _) = resolve_target(&subs, t, &p)?;
                v.push((t.key.clone(), id));
            }
            Ok(v)
        })
        .collect();
    for r in per_bin {
        out.extend(r?);
    }
    Ok(out)
}

/// The targets whose entry holds a compiler clone of the function, with the
/// symbol that names it ([`crate::identity::compiler_clone`]): what the truth
/// artifact records ([`crate::truth::Record::compiler_clone`]), read from the
/// unstripped binaries' symbol tables. A binary that is not there gives none,
/// as it gives no DIE to [`identities`].
pub fn compiler_clones(root: &Path, targets: &[Target]) -> Result<HashMap<RowKey, String>> {
    let mut by_bin: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
    for t in targets {
        if let (Some(b), Some(_)) = (&t.binary_path, t.address) {
            if crate::identity::clone_rule_applies(t.language) {
                by_bin.entry(b.as_str()).or_default().push(t);
            }
        }
    }
    let per_bin: Vec<Result<Vec<(RowKey, String)>>> = by_bin
        .par_iter()
        .map(|(bin, ts)| {
            let p = root.join(bin);
            let Ok(data) = std::fs::read(&p) else {
                return Ok(Vec::new());
            };
            let syms = crate::identity::function_symbols(&data)
                .with_context(|| format!("compiler clones: symbols of {}", p.display()))?;
            Ok(ts
                .iter()
                .filter_map(|t| {
                    let at = syms.get(&t.address?)?;
                    let c = crate::identity::compiler_clone(at)?;
                    Some((t.key.clone(), c.to_string()))
                })
                .collect())
        })
        .collect();
    let mut out = HashMap::new();
    for r in per_bin {
        out.extend(r?);
    }
    Ok(out)
}

/// The identity of one target among the DWARF subprograms of its binary
/// (`binary` is only named in errors), the DIE that is it and how it was
/// found. Truth that records a DIE has a function the DWARF must show: not
/// finding exactly one is a FreshBench-side inconsistency (an error of the
/// run), never a row of the tool.
pub(crate) fn resolve_target<'a>(
    subs: &'a [crate::dwarf::Subprogram],
    t: &Target,
    binary: &Path,
) -> Result<(
    crate::identity::FunctionIdentity,
    Option<&'a crate::dwarf::Subprogram>,
    crate::identity::Resolved,
)> {
    use crate::identity::{resolve, FunctionIdentity};
    let address = t.address.unwrap_or(0);
    // C resolves a target by its name (and source file) among the DIEs at its
    // address. Another language's name key is not a DWARF name (C++ overloads,
    // methods and template instances share names): its truth always records
    // the DIE, and the DIE is the function.
    if !t.language.is_c() {
        let Some((die, cu)) = t.truth_die else {
            anyhow::bail!(
                "{}: a {} target has no recorded DIE: the corpus's truth is incomplete",
                t.key,
                t.language
            );
        };
        let hit = subs
            .iter()
            .find(|s| s.die_offset == die && s.cu_offset == cu && s.entry == address);
        let Some(s) = hit else {
            anyhow::bail!(
                "{}: the truth records DIE {die:#x} at {address:#x} but the DWARF of {} has no such function",
                t.key,
                binary.display()
            );
        };
        return Ok((
            FunctionIdentity::of(&t.binary_sha256, s),
            Some(s),
            crate::identity::Resolved::Name,
        ));
    }
    let (how, hit) = resolve(subs, &t.key.function, address, Some(&t.source));
    if t.truth_die.is_some() && hit.is_none() {
        anyhow::bail!(
            "{}: the truth records a DIE but {} resolves to {how:?} in the DWARF of {}",
            t.key,
            t.key.function,
            binary.display()
        );
    }
    let id = match hit {
        Some(s) => FunctionIdentity::of(&t.binary_sha256, s),
        None => FunctionIdentity::base(&t.binary_sha256, address),
    };
    if let (Some((die, cu)), Some(found)) = (t.truth_die, id.die_offset) {
        anyhow::ensure!(
            Some(die) == id.die_offset && Some(cu) == id.cu_offset,
            "{}: the truth says DIE {die:#x} in unit {cu:#x}, the DWARF of {} says {found:#x}",
            t.key,
            binary.display()
        );
    }
    Ok((id, hit, how))
}

/// unstripped binary -> the functions it imports (`recovery::imports`) and a
/// fingerprint of that list for score-cache keys.
pub type Imports = (std::collections::BTreeSet<String>, String);
pub type ImportsMap = HashMap<String, Imports>;

/// The fingerprint of an import list that score-cache keys carry.
pub fn imports_fingerprint(names: &std::collections::BTreeSet<String>) -> String {
    manifest::sha256_bytes(
        names
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
            .as_bytes(),
    )
}

/// The imports of every target's binary, each read once. An unreadable
/// binary is an error, as for [`instruction_starts`].
pub fn binary_imports(root: &Path, targets: &[Target]) -> Result<ImportsMap> {
    let bins: std::collections::BTreeSet<&str> = targets
        .iter()
        .filter_map(|t| t.binary_path.as_deref())
        .collect();
    let per: Vec<Result<(String, Imports)>> = bins
        .par_iter()
        .map(|bin| {
            let p = root.join(bin);
            let data =
                std::fs::read(&p).with_context(|| format!("imports: read {}", p.display()))?;
            let names = crate::recovery::imports(&data)
                .with_context(|| format!("imports: dynamic symbols of {}", p.display()))?;
            let fp = imports_fingerprint(&names);
            Ok((bin.to_string(), (names, fp)))
        })
        .collect();
    per.into_iter().collect()
}

/// Tag of a row that cannot be scored because the target has no instruction
/// index (its address is in no section of the binary, or the target has no
/// binary or address): a truth or infrastructure failure, never the tool's.
pub const NO_INSTRUCTION_INDEX: &str = "no_instruction_index";

/// Tag of a row whose function the job's own deadline cut off before the tool
/// was run on it (or while it ran under the shortened limit): the job ran out
/// of CI time, which says nothing about the tool. FreshBench's failure, so the
/// publication gate refuses it and the sweep is rerun; the tool's own per-call
/// and per-binary time limits stay tool timeouts.
pub const JOB_DEADLINE: &str = "job_deadline";

/// The text `adapters::within_job` and `decompile_binary_until` put on a
/// function the job's deadline cut off.
const JOB_BUDGET_TEXT: &str = "the job's time budget is spent";

/// Whether a record's error is the job deadline's, not the tool's.
pub fn is_job_deadline(error: &str) -> bool {
    error.contains(JOB_BUDGET_TEXT)
}

/// Tag of a row whose target's entry holds a compiler clone of the function
/// (`.constprop`, `.isra`, `.part`: [`compiler_clones`]), not the function the
/// source defines: a truth gap, the same for every tool whatever it printed.
/// The row has no source graph, so it is out of every distance and coverage.
pub const COMPILER_CLONE: &str = "compiler_clone";

/// Tag of an output that is not scored because no line maps to an instruction
/// of the function.
pub const NO_LINE_MAPPINGS: &str = "no_line_mappings";

/// A rayon pool whose threads have a 512 MiB stack (address space, not memory).
pub fn big_stack_pool() -> Result<rayon::ThreadPool> {
    Ok(rayon::ThreadPoolBuilder::new()
        .stack_size(512 << 20)
        .build()?)
}

/// A source function's ground truth: its CFG, its features and the
/// fingerprint of its definition.
pub type SourceFn = (cfg::Graph, csyntax::Features, String);

/// The ground truth of one source translation unit that scoring reads: the
/// FreshBench graph, features and fingerprint of each requested function, the
/// Joern graph of each function of the unit, and the assembler names it
/// declares. Built by [`tu_truth`] or read from a truth artifact
/// ([`crate::truth::Store::tu_truth`]); both give the same values.
#[derive(Default)]
pub struct TuTruth {
    /// assembler names declared in the TU (`csyntax::asm_labels`)
    pub labels: BTreeMap<String, String>,
    /// sha256 of the labels' JSON (score-cache keys)
    pub labels_fp: String,
    /// Joern CFG by name; a name defined more than once maps to None
    pub joern: BTreeMap<String, Option<cfg::Graph>>,
    /// by function name; None: no single definition (or no readable TU)
    pub src: HashMap<String, Option<SourceFn>>,
}

/// The ground truth of the TU at `root/sp` for the targets `ts`, from their
/// language's source reference. C is [`tu_truth`] below, by function name; the
/// other languages' references are in `crate::lang` and are never reached for
/// a language this build does not support (`targets` refuses that corpus).
pub fn tu_truth_of(root: &Path, sp: &str, ts: &[&Target]) -> TuTruth {
    match ts.first().map(|t| t.language).unwrap_or_default() {
        Language::C => tu_truth(root, sp, ts.iter().map(|t| t.key.function.as_str())),
        Language::Cpp => crate::lang::cpp::tu_truth(root, sp, ts),
        Language::Go => crate::lang::go::tu_truth(root, sp, ts),
        Language::Rust => crate::lang::rust::tu_truth(root, sp, ts),
    }
}

/// Build the ground truth of the TU at `root/sp` for `functions`.
pub fn tu_truth<'a>(root: &Path, sp: &str, functions: impl Iterator<Item = &'a str>) -> TuTruth {
    let tu = std::fs::read(root.join(sp))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .ok();
    let parse_span = profile::span(Stage::SourceParse);
    let tree = tu.as_deref().and_then(|t| csyntax::parse(t).ok());
    let defs = match (&tree, &tu) {
        (Some(tr), Some(t)) => csyntax::definitions(tr, t),
        _ => BTreeMap::new(),
    };
    let labels = match (&tree, &tu) {
        (Some(tr), Some(t)) => csyntax::asm_labels(tr, t),
        _ => BTreeMap::new(),
    };
    let labels_fp = labels_fingerprint(&labels);
    drop(parse_span);
    let joern = {
        let _s = profile::span(Stage::JoernSourceCfg);
        tu.as_deref()
            .map(crate::joern::source_cfgs)
            .unwrap_or_default()
    };
    let mut src: HashMap<String, Option<SourceFn>> = HashMap::new();
    for function in functions {
        if src.contains_key(function) {
            continue;
        }
        let built = (|| {
            let def = defs.get(function).copied().flatten()?;
            let t = tu.as_deref()?;
            let _s = profile::span(Stage::SourceCfg);
            Some((
                cfg::build(def, t),
                csyntax::features(def, t),
                crate::prepare::fingerprint(def, t),
            ))
        })();
        src.insert(function.to_string(), built);
    }
    TuTruth {
        labels,
        labels_fp,
        joern,
        src,
    }
}

/// The fingerprint of a TU's assembler names that score-cache keys carry.
pub fn labels_fingerprint(labels: &BTreeMap<String, String>) -> String {
    manifest::sha256_bytes(serde_json::to_string(labels).unwrap_or_default().as_bytes())
}

/// DWARF signatures per unstripped binary, read once.
#[derive(Default)]
pub struct SignatureCache {
    map: std::sync::Mutex<HashMap<String, std::sync::Arc<HashMap<u64, crate::types::Signature>>>>,
}

impl SignatureCache {
    pub fn get(&self, root: &Path, rel: &str, address: u64) -> Option<crate::types::Signature> {
        let existing = self.map.lock().unwrap().get(rel).cloned();
        let m = match existing {
            Some(m) => m,
            None => {
                let _s = profile::span(Stage::DwarfSignatures);
                let m = std::sync::Arc::new(
                    std::fs::read(root.join(rel))
                        .ok()
                        .and_then(|d| crate::dwarf::signatures(&d).ok())
                        .unwrap_or_default(),
                );
                self.map
                    .lock()
                    .unwrap()
                    .entry(rel.to_string())
                    .or_insert(m)
                    .clone()
            }
        };
        m.get(&address).cloned()
    }
}

#[allow(clippy::too_many_arguments)]
fn score_tu(
    root: &Path,
    sp: &str,
    ts: &[&Target],
    code: &HashMap<RowKey, Output>,
    tool: &str,
    budget: u64,
    cache: &ScoreCache,
    sigs: &SignatureCache,
    starts: &StartsMap,
    imports: &ImportsMap,
    ids: &HashMap<RowKey, crate::identity::FunctionIdentity>,
    clones: &HashMap<RowKey, String>,
    truth: Option<&crate::truth::Store>,
) -> Vec<Row> {
    let no_imports = (std::collections::BTreeSet::new(), String::new());
    // the ground truth of the translation unit: built here from the source,
    // or read from the truth artifact (the same values, `crate::truth`)
    let tt = match truth {
        Some(store) => store.tu_truth(ts),
        None => tu_truth_of(root, sp, ts),
    };
    let labels = &tt.labels;
    let labels_fp = &tt.labels_fp;
    let mut out = Vec::with_capacity(ts.len());
    for t in ts {
        let mut row = Row {
            key: t.key.clone(),
            tool: tool.to_string(),
            outcome: Outcome::NoOutput,
            address: t.address,
            code_sha256: None,
            ged: None,
            joern_ged: None,
            types: None,
            recompile: None,
            tags: vec![],
            scorer: score::scorer_id(t.language, budget),
            failure: None,
            source: Some(t.source.clone()),
            evidence: None,
            source_graph: None,
            text: None,
            row_schema: None,
            status: None,
            function_id: ids.get(&t.key).cloned(),
            language: t.language,
            qualified_name: t.qualified_name.clone(),
            linkage_name: t.linkage_name.clone(),
        };
        // a compiler clone at the entry: the binary has no code of the source
        // function there, for any tool; whatever was printed is not scored
        // (its hash is kept, so a recompile side file still belongs to it)
        if clones.contains_key(&t.key) {
            row.outcome = Outcome::Unscored;
            row.tags = vec![COMPILER_CLONE.into()];
            row.code_sha256 = code
                .get(&t.key)
                .map(|(c, _, _)| c)
                .filter(|c| !c.trim().is_empty())
                .map(|c| manifest::sha256_bytes(c.as_bytes()));
            out.push(row);
            continue;
        }
        // the source graph is ground truth: recorded on every row, whatever
        // the tool did, so no denominator depends on another tool's result
        let src = tt.src.get(t.key.function.as_str()).and_then(|s| s.as_ref());
        let jg = tt.joern.get(&t.key.function).and_then(|g| g.as_ref());
        row.source_graph = src.map(|(sg, _, _)| crate::rows::SourceGraph {
            nodes: sg.nodes() as u32,
            edges: sg.edges.len() as u32,
            joern_nodes: jg.map(|g| g.nodes() as u32),
            joern_edges: jg.map(|g| g.edges.len() as u32),
        });
        // what the source prints is ground truth too: a row with nothing
        // scored carries it with the output side zero
        let (imp, imp_fp) = t
            .binary_path
            .as_ref()
            .and_then(|b| imports.get(b))
            .unwrap_or(&no_imports);
        let names = crate::recovery::Names {
            imports: imp.clone(),
            labels: labels.clone(),
        };
        row.text = src
            .filter(|_| t.language.has_text_truth())
            .map(|(_, sf, _)| crate::recovery::TextScore::truth_only(sf, &names));
        let Some(text) = code
            .get(&t.key)
            .map(|(c, _, _)| c)
            .filter(|c| !c.trim().is_empty())
        else {
            if code
                .get(&t.key)
                .and_then(|(_, e, _)| e.as_deref())
                .is_some_and(is_job_deadline)
            {
                row.outcome = Outcome::Unscored;
                row.tags = vec![JOB_DEADLINE.into()];
                row.failure = Some(JOB_DEADLINE.into());
                out.push(row);
                continue;
            }
            row.failure = Some(
                match code.get(&t.key) {
                    // the run never produced a record for this row
                    None => "no_record",
                    Some((_, Some(e), _)) => crate::adapters::failure_kind(e),
                    Some((_, None, _)) => "empty",
                }
                .to_string(),
            );
            out.push(row);
            continue;
        };
        let out_sha = manifest::sha256_bytes(text.as_bytes());
        row.code_sha256 = Some(out_sha.clone());
        // the tool's evidence, every address checked against the function's
        // instructions; without one line that maps to an instruction of this
        // function the output is not scored (DecBench's line-mapping contract)
        let mut ev = code.get(&t.key).and_then(|(_, _, e)| e.clone());
        let st = match (&t.binary_path, t.address) {
            (Some(b), Some(a)) => starts.get(&(b.clone(), a)),
            _ => None,
        };
        // no instruction index for the target (its address is in no section
        // of the binary): a ground-truth problem, not the tool's, and named
        // as such instead of reading as "no valid line mapping"
        if st.is_none() {
            row.outcome = Outcome::Unscored;
            row.tags = vec![NO_INSTRUCTION_INDEX.into()];
            out.push(row);
            continue;
        }
        let evidence_span = profile::span(Stage::Evidence);
        let checked = match (&mut ev, st) {
            (Some(e), Some(st)) => crate::evidence::validate(e, st, text),
            _ => crate::evidence::Checked::default(),
        };
        drop(evidence_span);
        let mut checked = checked;
        checked.code_lines = text.lines().filter(|l| !l.trim().is_empty()).count() as u32;
        row.evidence = Some(checked.clone());
        if checked.mapped_lines == 0 {
            row.outcome = Outcome::Unscored;
            row.tags = vec![NO_LINE_MAPPINGS.into()];
            out.push(row);
            continue;
        }
        let ev = ev.unwrap_or_default();
        let ev_sha =
            manifest::sha256_bytes(serde_json::to_string(&ev).unwrap_or_default().as_bytes());
        let Some((sg, sf, src_fp)) = src else {
            row.outcome = Outcome::Unscored;
            row.tags = vec!["source_missing".into()];
            out.push(row);
            continue;
        };
        let signature = match truth {
            Some(store) => store.signature(&t.key),
            None => match (&t.binary_path, t.address) {
                (Some(b), Some(a)) => sigs.get(root, b, a),
                _ => None,
            },
        };
        // the language decides whether the types metric applies (D15)
        let signature = signature.filter(|s| t.language.types_applicable(s));
        let key_span = profile::span(Stage::CacheKey);
        let truth_id = signature
            .as_ref()
            .map(|s| {
                manifest::sha256_bytes(serde_json::to_string(s).unwrap_or_default().as_bytes())
            })
            .unwrap_or_default();
        // every input of the score is in the key: the two source graphs
        // themselves (a definition's token fingerprint does not pin the CFG a
        // parser builds from the whole translation unit), the DWARF signature,
        // and the target's data model (`long` is 4 bytes on i686 and ARMv7,
        // so the same output text has another type class there)
        let dm = crate::types::DataModel::for_arch(&t.key.arch);
        let graph_id = |g: &cfg::Graph| manifest::sha256_bytes(format!("{g:?}").as_bytes());
        let key = ScoreCache::key(
            t.language,
            budget,
            &t.key.function,
            &format!(
                "{src_fp}|{truth_id}|long{}ptr{}ld{}|fb:{}|joern:{}|imports:{imp_fp}|labels:{labels_fp}",
                dm.long,
                dm.ptr,
                dm.long_double,
                graph_id(sg),
                jg.map(graph_id).unwrap_or_default()
            ),
            &format!("{out_sha}|{ev_sha}"),
        );
        drop(key_span);
        let c = cache.get_or_compute(key, || {
            // a parser or builder panic on one output costs that row only
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                score_output_cached(
                    sg,
                    sf,
                    jg,
                    signature.as_ref(),
                    dm,
                    text,
                    &t.key.function,
                    budget,
                    &ev,
                    t.language.has_text_truth().then_some(&names),
                    Some((cache, t.language)),
                )
            }))
            .unwrap_or_else(|_| Cached {
                outcome: Outcome::Unscored,
                ged: None,
                joern_ged: None,
                types: None,
                tags: vec!["scorer_panic".into()],
                text: None,
            })
        });
        row.outcome = c.outcome;
        row.ged = c.ged;
        row.joern_ged = c.joern_ged;
        row.types = c.types;
        row.tags = c.tags;
        if c.text.is_some() {
            row.text = c.text;
        }
        out.push(row);
    }
    // the status of every metric, on every row (a recompile score is attached
    // later from its side file, which sets the recompile status)
    for row in &mut out {
        row.finalize_status();
    }
    out
}

/// Score one output text against an already built source function.
#[allow(clippy::too_many_arguments)]
pub fn score_output(
    sg: &cfg::Graph,
    sf: &csyntax::Features,
    joern_source: Option<&cfg::Graph>,
    truth: Option<&crate::types::Signature>,
    dm: crate::types::DataModel,
    text: &str,
    function: &str,
    budget: u64,
    ev: &crate::evidence::Evidence,
    names: Option<&crate::recovery::Names>,
) -> Cached {
    score_output_cached(
        sg,
        sf,
        joern_source,
        truth,
        dm,
        text,
        function,
        budget,
        ev,
        names,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn score_output_cached(
    sg: &cfg::Graph,
    sf: &csyntax::Features,
    joern_source: Option<&cfg::Graph>,
    truth: Option<&crate::types::Signature>,
    dm: crate::types::DataModel,
    text: &str,
    function: &str,
    budget: u64,
    ev: &crate::evidence::Evidence,
    names: Option<&crate::recovery::Names>,
    cache: Option<(&ScoreCache, Language)>,
) -> Cached {
    let unscored = |tag: &str| Cached {
        outcome: Outcome::Unscored,
        ged: None,
        joern_ged: None,
        types: None,
        tags: vec![tag.to_string()],
        text: None,
    };
    let parse_span = profile::span(Stage::OutputParse);
    let Ok(ot) = csyntax::parse(text) else {
        return unscored("output_unparsable");
    };
    let Some(odef) = csyntax::output_function(&ot, text, function) else {
        return unscored("output_has_no_function");
    };
    drop(parse_span);
    // tree-sitter recovered from a syntax error inside the function: the CFG
    // may be built from a partly misread body, so the score is flagged
    let recovered = odef.has_error();
    let cfg_span = profile::span(Stage::OutputCfg);
    let og = cfg::build(odef, text);
    let of = csyntax::features(odef, text);
    drop(cfg_span);
    let ged_span = profile::span(Stage::Ged);
    let d = metric_ged(cache, "freshbench", sg, &og, budget);
    drop(ged_span);
    let (sn, on) = (sg.nodes() as u32, og.nodes() as u32);
    let mut joern_recovered = false;
    let joern_ged = joern_source.and_then(|jsg| {
        let jo = {
            let _s = profile::span(Stage::JoernOutputCfg);
            crate::joern::output_cfg(text, function)?
        };
        joern_recovered = jo.recovered;
        let jog = jo.graph;
        let _s = profile::span(Stage::JoernGed);
        Some(metric_ged(cache, "joern", jsg, &jog, budget))
    });
    // types come from the tool's evidence only, never from the C text. Whether
    // the metric applies is the ground truth's call: a tool that reports no
    // variables is scored like any other (and is not perfect), and a signature
    // with nothing to check is not applicable to anyone
    let types_span = profile::span(Stage::Types);
    let types = truth
        .filter(|t| t.type_checkable())
        .map(|t| crate::types::compare_evidence(t, ev, dm));
    let text = names.map(|n| crate::recovery::score(sf, &of, n));
    drop(types_span);
    Cached {
        outcome: Outcome::Scored,
        joern_ged,
        types,
        text,
        ged: Some(d),
        tags: {
            let mut t = taxonomy::tags(Some(sn), Some(on), Some(sf), Some(&of));
            if recovered {
                t.push(PARSE_RECOVERED.into());
            }
            if joern_recovered {
                t.push(JOERN_PARSE_RECOVERED.into());
            }
            t
        },
    }
}

/// Tag of a score whose output function needed tree-sitter error recovery.
pub const PARSE_RECOVERED: &str = "parse_recovered";

/// Tag of a score whose output function rust-joern recovered from an error
/// in (`joern::OutputCfg::recovered`). Like `parse_recovered` for the
/// FreshBench CFG, it flags the Joern GED and changes no status: the graph is
/// scored as built and the report counts the rows it is on. It is not in
/// `strict`, which is defined on the FreshBench CFG alone.
pub const JOERN_PARSE_RECOVERED: &str = "joern_parse_recovered";

/// Why a recompile line of a target whose DWARF gives no end address
/// (`high_pc`) is not measured.
pub const NO_HIGH_PC: &str = "no high_pc in DWARF: the original function's range is unknown";

/// Recompile every target `tool` printed and compare it with the original code.
/// `source` gives the compiler for a build; a build it cannot rebuild the way
/// the corpus built it gives lines that say so (`not_measured`), never a score
/// from another compiler or target. Every line carries the recompile id and,
/// when measured, the identity of its build's toolchain.
pub fn recompile_all(
    root: &Path,
    tool: &str,
    source: &crate::recompile::ToolchainSource,
    limit: Option<usize>,
) -> Result<Vec<crate::rows::RecompileLine>> {
    let targets = targets(root)?;
    let code = records(root, tool)?;
    // a compiler clone is out of recompilation (owner decision 2026-12-03)
    let clones = compiler_clones(root, &targets)?;
    let ranges: std::sync::Mutex<HashMap<String, std::sync::Arc<crate::dwarf::Ranges>>> =
        Default::default();
    let todo: Vec<&Target> = targets
        .iter()
        .filter(|t| {
            !clones.contains_key(&t.key)
                && code
                    .get(&t.key)
                    .is_some_and(|(c, _, _)| !c.trim().is_empty())
                && t.binary_path.is_some()
                && t.address.is_some()
        })
        .take(limit.unwrap_or(usize::MAX))
        .collect();
    // each build's toolchain identity, or why there is no toolchain for it;
    // a toolchain that exists and cannot say what it is fails the run
    let mut builds: BTreeMap<(String, String), Result<String, String>> = BTreeMap::new();
    for t in &todo {
        let b = (t.key.arch.clone(), t.key.compiler.clone());
        if builds.contains_key(&b) {
            continue;
        }
        let id = match source.for_build(&b.0, &b.1, &t.flags) {
            Ok(tc) => Ok(crate::recompile::identify(&tc)
                .with_context(|| format!("identify the {} {} toolchain", b.0, b.1))?),
            Err(why) => Err(why),
        };
        builds.insert(b, id);
    }
    use crate::rows::NotMeasuredClass::{self, Coverage, TruthGap};
    let recompile_id = crate::recompile::recompile_id();
    let pool = big_stack_pool()?;
    let mut out: Vec<crate::rows::RecompileLine> = pool.install(|| {
        todo.par_iter()
            .map(|t| {
                let line =
                    |toolchain, not_measured: Option<(NotMeasuredClass, String)>, recompile| {
                        let (class, reason) = not_measured.unzip();
                        crate::rows::RecompileLine {
                            key: t.key.clone(),
                            tool: tool.to_string(),
                            code_sha256: Some(manifest::sha256_bytes(code[&t.key].0.as_bytes())),
                            recompile_id: Some(recompile_id.clone()),
                            toolchain,
                            not_measured: reason,
                            not_measured_class: class,
                            recompile,
                        }
                    };
                let build = (t.key.arch.clone(), t.key.compiler.clone());
                let identity = match &builds[&build] {
                    Ok(id) => id.clone(),
                    Err(why) => return line(None, Some((Coverage, why.clone())), None),
                };
                let tc = match source.for_build(&t.key.arch, &t.key.compiler, &t.flags) {
                    Ok(tc) => tc,
                    Err(why) => return line(None, Some((Coverage, why)), None),
                };
                let bp = t.binary_path.as_ref().unwrap();
                let existing = ranges.lock().unwrap().get(bp).cloned();
                let r = match existing {
                    Some(r) => r,
                    None => {
                        let r = std::sync::Arc::new(
                            std::fs::read(root.join(bp))
                                .ok()
                                .and_then(|d| crate::dwarf::ranges(&d).ok())
                                .unwrap_or_default(),
                        );
                        ranges
                            .lock()
                            .unwrap()
                            .entry(bp.clone())
                            .or_insert(r)
                            .clone()
                    }
                };
                let low = t.address.unwrap();
                // the original is cut at the end of the range that holds the
                // entry: a split function's cold part is not compared
                let high = r
                    .get(&low)
                    .and_then(|parts| crate::dwarf::entry_part(low, parts))
                    .map(|(_, high)| high);
                let score = match high {
                    Some(high) => crate::recompile::score(
                        &tc,
                        &code[&t.key].0,
                        &t.key.function,
                        &root.join(bp),
                        low,
                        high,
                    ),
                    // a truth gap, the same for every tool (owner decision
                    // 2026-12-03): without the end of the original there is
                    // nothing to compare with, so the row is not measured
                    None => {
                        return line(
                            Some(identity),
                            Some((TruthGap, NO_HIGH_PC.to_string())),
                            None,
                        )
                    }
                };
                line(Some(identity), None, Some(score))
            })
            .collect()
    });
    out.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::adapters::{write_records, Record};
    use crate::prepare::{PreparedBinary, PreparedBuild, SelectedFunction};
    use std::sync::atomic::Ordering;

    /// #43: identities come from the unstripped binary's DWARF; truth that
    /// records a DIE must agree with it.
    /// The job's deadline is told apart from the tool's own time limits by
    /// the texts the harness really produces, not by a copy of them.
    #[test]
    fn only_the_job_deadline_is_the_jobs_failure() {
        use std::time::{Duration, Instant};
        // the text `within_job` gives once the job's time is spent
        let spent = Some((
            Instant::now() - Duration::from_secs(1),
            Duration::from_secs(17400),
        ));
        let job = crate::adapters::within_job(Duration::from_secs(300), spent).unwrap_err();
        assert!(is_job_deadline(&job), "{job}");
        assert!(is_job_deadline(
            "adapter failed: timeout after 17400s: the job's time budget is spent"
        ));
        // the tool's per-function, per-binary limits and its crashes stay the tool's
        for tool in [
            "adapter failed: timeout after 300s",
            "timeout after 3600s: the binary's time budget is spent",
            "adapter failed: revng project init failed: exit status -9",
            "fission_cli failed: Segmentation fault",
        ] {
            assert!(!is_job_deadline(tool), "{tool}");
        }
        assert_eq!(JOB_DEADLINE, "job_deadline");
    }

    #[test]
    fn identities_read_the_die_and_check_it_against_the_truth() {
        use crate::identity::fixtures::*;
        let d = tempfile::tempdir().unwrap();
        let (elf, offs) = elf(
            &[
                Unit {
                    name: "src/a.c",
                    dies: vec![Die {
                        label: "f",
                        name: Some("f"),
                        code: Code::Pc(0x1000, 0x20),
                        origin: None,
                    }],
                },
                Unit {
                    name: "src/b.c",
                    dies: vec![Die {
                        label: "f",
                        name: Some("f"),
                        code: Code::Pc(0x1100, 0x20),
                        origin: None,
                    }],
                },
            ],
            &[],
        );
        std::fs::create_dir_all(d.path().join("bins")).unwrap();
        std::fs::write(d.path().join("bins/b"), &elf).unwrap();
        let sha = manifest::sha256_bytes(&elf);
        let target = |source: &str, address: u64, truth_die: Option<(u64, u64)>| Target {
            key: RowKey {
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: format!("O{address}"),
                binary: "b".into(),
                function: "f".into(),
            },
            address: Some(address),
            source_path: String::new(),
            source: source.into(),
            binary_path: Some("bins/b".into()),
            flags: String::new(),
            binary_sha256: sha.clone(),
            truth_die,
            language: Default::default(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let subs = crate::dwarf::subprograms(&elf).unwrap();
        let cu_of = |die: u64| subs.iter().find(|s| s.die_offset == die).unwrap().cu_offset;
        let ts = [
            target("src/a.c", 0x1000, None),
            target("src/b.c", 0x1100, Some((offs[1][0].1, cu_of(offs[1][0].1)))),
        ];
        let ids = identities(d.path(), &ts).unwrap();
        // one name, two functions: told apart by address and DIE
        let (a, b) = (&ids[&ts[0].key], &ids[&ts[1].key]);
        assert_eq!(a.die_offset, Some(offs[0][0].1));
        assert_eq!(b.die_offset, Some(offs[1][0].1));
        assert_ne!(a.key(), b.key());
        assert_eq!(a.binary_sha256, sha);
        // truth that names another DIE is an inconsistency, not a choice
        let bad = [target("src/b.c", 0x1100, Some((offs[0][0].1, 0)))];
        let e = format!("{:#}", identities(d.path(), &bad).unwrap_err());
        assert!(e.contains("the truth says DIE"), "{e}");
        // an address no DIE has keeps the truth's sha256 and address ...
        let none = [target("src/a.c", 0x9000, None)];
        let id = &identities(d.path(), &none).unwrap()[&none[0].key];
        assert_eq!((id.entry, id.die_offset), (0x9000, None));
        // ... unless the truth records a DIE: then the function must be there
        // (missing, or ambiguous between two units), an error of the run
        let gone = [target("src/a.c", 0x9000, Some((offs[0][0].1, 0)))];
        let e = format!("{:#}", identities(d.path(), &gone).unwrap_err());
        assert!(
            e.contains("truth records a DIE") && e.contains("Missing"),
            "{e}"
        );
        // a binary that is not the truth's is refused before its DIEs are used
        let mut other = ts[0].clone();
        other.binary_sha256 = "0".repeat(64);
        let e = format!("{:#}", identities(d.path(), &[other]).unwrap_err());
        assert!(e.contains("the truth says"), "{e}");
    }

    /// A target of another language is its recorded DIE, whatever its name key
    /// is: C++ overloads and methods share a plain name, so the name cannot
    /// find the function. C still resolves by name.
    #[test]
    fn a_target_of_another_language_resolves_by_its_die_not_its_name() {
        use crate::identity::fixtures::*;
        let (elf, offs) = elf(
            &[Unit {
                name: "src/a.cpp",
                dies: vec![
                    Die {
                        label: "f",
                        name: Some("f"),
                        code: Code::Pc(0x1000, 0x20),
                        origin: None,
                    },
                    Die {
                        label: "g",
                        name: Some("f"),
                        code: Code::Pc(0x1100, 0x20),
                        origin: None,
                    },
                ],
            }],
            &[],
        );
        let sha = manifest::sha256_bytes(&elf);
        let subs = crate::dwarf::subprograms(&elf).unwrap();
        let cu = subs[0].cu_offset;
        let target = |function: &str, address: u64, die: Option<u64>, language| Target {
            key: RowKey {
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: "O0".into(),
                binary: "b".into(),
                function: function.into(),
            },
            address: Some(address),
            source_path: String::new(),
            source: "src/a.cpp".into(),
            binary_path: None,
            flags: String::new(),
            binary_sha256: sha.clone(),
            truth_die: die.map(|d| (d, cu)),
            language,
            line: Some(3),
            qualified_name: Some("ns::f".into()),
            linkage_name: Some("_ZN2ns1fEv".into()),
        };
        let p = Path::new("b");
        let cpp = Language::Cpp;
        // the name key is the mangled name, which no DIE of this fixture has
        let (id, hit, how) = resolve_target(
            &subs,
            &target("_ZN2ns1fEv", 0x1100, Some(offs[0][1].1), cpp),
            p,
        )
        .unwrap();
        assert_eq!(id.die_offset, Some(offs[0][1].1));
        assert_eq!(hit.map(|s| s.entry), Some(0x1100));
        assert_eq!(how, crate::identity::Resolved::Name);
        // no recorded DIE, a DIE that is not at the address, a DIE that is
        // not in the binary: errors of the corpus, never a guess
        for bad in [
            target("_ZN2ns1fEv", 0x1100, None, cpp),
            target("_ZN2ns1fEv", 0x1000, Some(offs[0][1].1), cpp),
            target("_ZN2ns1fEv", 0x1100, Some(0xdead), cpp),
        ] {
            assert!(resolve_target(&subs, &bad, p).is_err(), "{:?}", bad.key);
        }
        // C: the name resolves, and two DIEs that share it are still told
        // apart by their address
        let (_, _, how) =
            resolve_target(&subs, &target("f", 0x1100, None, Language::C), p).unwrap();
        assert_eq!(how, crate::identity::Resolved::Name);
    }

    /// Two units define one name at one address: the truth's DIE alone does
    /// not make it unique, and the source file is what picks one.
    #[test]
    fn a_recorded_die_that_is_ambiguous_is_an_error() {
        use crate::identity::fixtures::*;
        let d = tempfile::tempdir().unwrap();
        let die = |at| Die {
            label: "f",
            name: Some("f"),
            code: Code::Pc(at, 0x20),
            origin: None,
        };
        let (elf, offs) = elf(
            &[
                Unit {
                    name: "/w/a.c",
                    dies: vec![die(0x1000)],
                },
                Unit {
                    name: "/w/b.c",
                    dies: vec![die(0x1000)],
                },
            ],
            &[],
        );
        std::fs::create_dir_all(d.path().join("bins")).unwrap();
        std::fs::write(d.path().join("bins/b"), &elf).unwrap();
        let t = Target {
            key: RowKey {
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: "O0".into(),
                binary: "b".into(),
                function: "f".into(),
            },
            address: Some(0x1000),
            source_path: String::new(),
            source: "other.c".into(),
            binary_path: Some("bins/b".into()),
            flags: String::new(),
            binary_sha256: manifest::sha256_bytes(&elf),
            truth_die: Some((offs[0][0].1, 0)),
            language: Default::default(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let e = format!(
            "{:#}",
            identities(d.path(), std::slice::from_ref(&t)).unwrap_err()
        );
        assert!(e.contains("Ambiguous"), "{e}");
        // without a recorded DIE the same target keeps the truth's identity
        let mut plain = t;
        plain.truth_die = None;
        let id = &identities(d.path(), std::slice::from_ref(&plain)).unwrap()[&plain.key];
        assert_eq!(id.die_offset, None);
    }

    pub(crate) fn tree(root: &Path) {
        let src =
            "int g(int);\nint f(int a, int b)\n{\n  if (a && b) return g(a);\n  return 0;\n}\n";
        std::fs::create_dir_all(root.join("sources/p")).unwrap();
        std::fs::write(root.join("sources/p/0000.f.c"), src).unwrap();
        for (config, code) in [
            ("O2", "int sub_10(int a, int b)\n{\n  if (a == 0) return 0;\n  if (b == 0) return 0;\n  return g(a);\n}\n"),
            ("O3", "int sub_10(int a, int b)\n{\n  if (a == 0) return 0;\n  if (b == 0) return 0;\n  return g(a);\n}\n"),
            ("Os", "int sub_10(int a)\n{\n  return g(a);\n}\n"),
        ] {
            let build = format!("gcc-{config}");
            let pb = PreparedBuild {
                language: Default::default(),
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: config.into(),
                flags: String::new(),
                compiler_version: String::new(),
                binaries: [(
                    "bin".to_string(),
                    PreparedBinary {
                        sha256: manifest::sha256_bytes(&crate::evidence::test_elf(
                            0x10,
                            &[0x55, 0xb8, 1, 0, 0, 0, 0xc3],
                        )),
                        stripped_sha256: String::new(),
                        strip_tool: String::new(),
                        functions: vec![SelectedFunction {
                            name: "f".into(),
                            source: "f.c".into(),
                            address: 0x10,
                            high_pc: None,
                            selection_key: String::new(),
                            thumb: false,
                            tu_sha256: "0000".into(),
                            source_path: "sources/p/0000.f.c".into(),
                            die_offset: None,
                            cu_offset: None,
                            ranges: Vec::new(),
                        line: None,
                        qualified_name: None,
                        linkage_name: None,
}],
                    },
                )]
                .into(),
            };
            std::fs::create_dir_all(root.join(&build).join("binaries")).unwrap();
            std::fs::write(root.join(&build).join("manifest.json"), serde_json::to_vec(&pb).unwrap()).unwrap();
            // the function's bytes: push rbp; mov eax, 1; ret
            let elf = crate::evidence::test_elf(0x10, &[0x55, 0xb8, 1, 0, 0, 0, 0xc3]);
            std::fs::write(root.join(&build).join("binaries/bin"), elf).unwrap();
            // the tool maps line 3 to the `mov` and line 4 to an address inside it
            let ev = crate::evidence::Evidence {
                line_mappings: vec![
                    crate::evidence::LineMap { line: 3, addresses: vec![0x11] },
                    crate::evidence::LineMap { line: 4, addresses: vec![0x12] },
                ],
                ..Default::default()
            };
            let rec = Record { binary: "bin".into(), function: "f".into(), address: 0x10, code: Some(code.into()), error: None, evidence: Some(ev), name: None, knowledge_provenance: None };
            write_records(&root.join("results/t").join(&build).join("p/records.jsonl.gz"), &[rec]).unwrap();
        }
    }

    /// A build the toolchain cannot rebuild gives `coverage` lines: a gap of
    /// the run, which the publication gate refuses (owner decision
    /// 2026-12-03), unlike a truth gap. The fixture's builds are GCC builds,
    /// which a local LLVM does not rebuild, so no compiler runs here.
    #[test]
    fn a_build_the_toolchain_cannot_rebuild_gives_coverage_lines() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let source = crate::recompile::ToolchainSource::Llvm("/nonexistent/llvm".into());
        let lines = recompile_all(d.path(), "t", &source, None).unwrap();
        assert_eq!(lines.len(), 3);
        for l in &lines {
            assert_eq!(l.recompile, None, "{l:?}");
            assert_eq!(l.toolchain, None);
            assert_eq!(
                l.not_measured_class,
                Some(crate::rows::NotMeasuredClass::Coverage)
            );
            assert!(l.not_measured.as_deref().unwrap().contains("x86_64 clang"));
        }
    }

    /// Owner decision 2026-12-03: a target whose DWARF gives no `high_pc` has
    /// no original range to compare with; that is the truth's gap, the same
    /// for every tool, so its recompile line is `not_measured` with the reason
    /// (it was a compile failure, `Fail`, charged to the tool). Needs an LLVM
    /// to rebuild the fixture's builds as x86_64 clang.
    #[test]
    fn a_target_without_high_pc_is_not_measured_for_any_tool() {
        let llvm = [
            "/opt/llvm/bin",
            "/opt/homebrew/opt/llvm/bin",
            "/usr/lib/llvm-18/bin",
        ]
        .iter()
        .map(std::path::PathBuf::from)
        .find(|p| p.join("clang").exists() && p.join("llvm-objdump").exists());
        let Some(llvm) = llvm else {
            assert!(
                std::env::var_os("FRESHBENCH_REQUIRE_TOOLCHAIN").is_none(),
                "no LLVM found and FRESHBENCH_REQUIRE_TOOLCHAIN is set"
            );
            return;
        };
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        // the fixture's builds as clang builds, which a local LLVM rebuilds
        for config in ["O2", "O3", "Os"] {
            let (gcc, clang) = (format!("gcc-{config}"), format!("clang-{config}"));
            let m = d.path().join(&gcc).join("manifest.json");
            let mut pb: PreparedBuild =
                serde_json::from_slice(&std::fs::read(&m).unwrap()).unwrap();
            pb.compiler = "clang".into();
            std::fs::write(&m, serde_json::to_vec(&pb).unwrap()).unwrap();
            std::fs::rename(d.path().join(&gcc), d.path().join(&clang)).unwrap();
            let r = d.path().join("results/t");
            std::fs::rename(r.join(&gcc), r.join(&clang)).unwrap();
        }
        let source = crate::recompile::ToolchainSource::Llvm(llvm);
        let lines = recompile_all(d.path(), "t", &source, None).unwrap();
        assert_eq!(lines.len(), 3);
        for l in &lines {
            // the fixture's ELF has no DWARF: no target has a high_pc
            assert_eq!(l.recompile, None, "{l:?}");
            assert_eq!(l.not_measured.as_deref(), Some(NO_HIGH_PC));
            // a property of the target, not of the run: publishable
            assert_eq!(
                l.not_measured_class,
                Some(crate::rows::NotMeasuredClass::TruthGap)
            );
            assert!(l.toolchain.is_some() && l.recompile_id.is_some());
        }
    }

    /// `FRESHBENCH_PROFILE` writes its own file and cannot change a row; the
    /// log names every stage of a scored function.
    #[test]
    fn profiling_does_not_change_rows() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let score = || {
            let rows = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
            rows.iter()
                .map(|r| serde_json::to_string(r).unwrap())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let plain = score();
        let log = d.path().join("profile.jsonl");
        crate::profile::start(&log, "rescore");
        let profiled = score();
        crate::profile::finish();
        assert_eq!(plain, profiled, "rows must not depend on profiling");
        assert!(!plain.contains("busy_ns"));
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let meta = lines.iter().find(|l| l["kind"] == "meta").unwrap();
        for k in [
            "rustc",
            "cargo_lock_sha256",
            "scorer",
            "os",
            "cores",
            "jobs",
        ] {
            assert!(!meta[k].is_null(), "meta lacks {k}");
        }
        let stages: std::collections::BTreeSet<&str> = lines
            .iter()
            .filter(|l| l["kind"] != "meta")
            .map(|l| l["stage"].as_str().unwrap())
            .collect();
        for s in [
            "corpus_load",
            "instruction_index",
            "dwarf_ranges",
            "source_parse",
            "source_cfg",
            "joern_source_cfg",
            "output_parse",
            "output_cfg",
            "ged",
            "types",
            "cache_key",
            "score_parallel",
        ] {
            assert!(stages.contains(s), "no span for {s}: {stages:?}");
        }
        // one phase line carries the peak RSS
        assert!(lines
            .iter()
            .any(|l| l["kind"] == "phase" && l["rss_hwm_kib"].as_u64().is_some_and(|k| k > 0)));
    }

    /// Writes a synthetic prepared tree for the performance baseline
    /// (docs/performance-baseline.md). Not a test: run with
    /// `FRESHBENCH_WORKLOAD_DIR=<dir> [FB_WL_BUILDS=n FB_WL_PROJECTS=n FB_WL_FUNCS=n FB_WL_PER_TU=n]
    ///  cargo test --release -p freshbench generate_profile_workload -- --ignored`,
    /// then `freshbench rescore <dir> --tool t --out rows.jsonl`.
    #[test]
    #[ignore]
    fn generate_profile_workload() {
        let Some(dir) = std::env::var_os("FRESHBENCH_WORKLOAD_DIR") else {
            return;
        };
        let root = Path::new(&dir);
        let env = |k: &str, d: usize| -> usize {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let (builds, projects, funcs) = (
            env("FB_WL_BUILDS", 1),
            env("FB_WL_PROJECTS", 1),
            env("FB_WL_FUNCS", 60),
        );
        // functions per source translation unit: scoring parallelises over TUs
        let per_tu = env("FB_WL_PER_TU", 10).max(1);
        // if-blocks per function: many small, a few large
        let sizes = [2, 3, 4, 6, 8, 12, 16, 24, 40];
        let configs = ["O0", "O1", "O2", "O3", "Os", "O2-noinline"];
        let src_fn = |k: usize, blocks: usize| -> String {
            let mut b = format!("int f{k}(int a, int b)\n{{\n  int r = 0;\n");
            for i in 0..blocks {
                b += &format!("  if (a > {i} && b) {{ r += g(a + {i}); }} else {{ r -= {i}; }}\n");
            }
            b + "  return r;\n}\n"
        };
        let out_fn = |addr: u64, blocks: usize, variant: usize| -> String {
            let mut b = format!("int sub_{addr:x}(int param_1, int param_2)\n{{\n  int r = 0;\n");
            for i in 0..blocks {
                b += &match variant % 3 {
                    0 => format!(
                        "  if (param_1 > {i} && param_2) {{ r += g(param_1 + {i}); }} else {{ r -= {i}; }}\n"
                    ),
                    1 => format!(
                        "  if (param_1 > {i}) {{ if (param_2) {{ r += g(param_1 + {i}); }} else {{ r -= {i}; }} }} else {{ r -= {i}; }}\n"
                    ),
                    _ => format!(
                        "  if (param_1 <= {i}) goto L{i}a;\n  if (param_2 == 0) goto L{i}a;\n  r += g(param_1 + {i});\n  goto L{i}b;\nL{i}a:\n  r -= {i};\nL{i}b:\n"
                    ),
                };
            }
            b + "  return r;\n}\n"
        };
        for pi in 0..projects {
            let project = format!("p{pi}");
            std::fs::create_dir_all(root.join("sources").join(&project)).unwrap();
            let mut specs = Vec::new();
            let mut tus: Vec<String> = Vec::new();
            for k in 0..funcs {
                let blocks = sizes[(k * 7 + pi) % sizes.len()];
                if k % per_tu == 0 {
                    tus.push(String::from("int g(int);\n"));
                }
                tus.last_mut().unwrap().push_str(&src_fn(k, blocks));
                let sp = format!("sources/{project}/{:04}.f.c", k / per_tu);
                specs.push((k, blocks, 0x10 + 16 * k as u64, sp));
            }
            for (i, tu) in tus.iter().enumerate() {
                std::fs::write(root.join(format!("sources/{project}/{i:04}.f.c")), tu).unwrap();
            }
            // every function: push rbp; mov eax, 1; ret, padded to 16 bytes
            let mut code = Vec::new();
            for _ in 0..funcs {
                code.extend_from_slice(&[0x55, 0xb8, 1, 0, 0, 0, 0xc3]);
                code.extend(std::iter::repeat_n(0x90, 9));
            }
            let elf = crate::evidence::test_elf(0x10, &code);
            for bi in 0..builds {
                let config = configs[bi % configs.len()];
                let compiler = if (bi / configs.len()).is_multiple_of(2) {
                    "gcc"
                } else {
                    "clang"
                };
                let build = format!("{compiler}-{config}");
                let dir = root.join(format!("{build}-{project}"));
                std::fs::create_dir_all(dir.join("binaries")).unwrap();
                std::fs::write(dir.join("binaries/bin"), &elf).unwrap();
                let pb = PreparedBuild {
                    language: Default::default(),
                    project: project.clone(),
                    arch: "x86_64".into(),
                    compiler: compiler.into(),
                    config: config.into(),
                    flags: String::new(),
                    compiler_version: String::new(),
                    binaries: [(
                        "bin".to_string(),
                        PreparedBinary {
                            sha256: crate::manifest::sha256_bytes(&elf),
                            stripped_sha256: String::new(),
                            strip_tool: String::new(),
                            functions: specs
                                .iter()
                                .map(|(k, _, addr, sp)| SelectedFunction {
                                    name: format!("f{k}"),
                                    source: "f.c".into(),
                                    address: *addr,
                                    high_pc: None,
                                    selection_key: String::new(),
                                    thumb: false,
                                    tu_sha256: crate::manifest::sha256_bytes(
                                        &std::fs::read(root.join(sp)).unwrap(),
                                    ),
                                    source_path: sp.clone(),
                                    die_offset: None,
                                    cu_offset: None,
                                    ranges: Vec::new(),
                                    line: None,
                                    qualified_name: None,
                                    linkage_name: None,
                                })
                                .collect(),
                        },
                    )]
                    .into(),
                };
                std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&pb).unwrap())
                    .unwrap();
                let recs: Vec<Record> = specs
                    .iter()
                    .map(|&(k, blocks, addr, _)| Record {
                        binary: "bin".into(),
                        function: format!("f{k}"),
                        address: addr,
                        code: Some(out_fn(addr, blocks, k + bi)),
                        error: None,
                        name: None,
                        knowledge_provenance: None,
                        evidence: Some(crate::evidence::Evidence {
                            line_mappings: vec![
                                crate::evidence::LineMap {
                                    line: 3,
                                    addresses: vec![addr + 1],
                                },
                                crate::evidence::LineMap {
                                    line: 4,
                                    addresses: vec![addr + 2],
                                },
                            ],
                            ..Default::default()
                        }),
                    })
                    .collect();
                write_records(
                    &root
                        .join("results/t")
                        .join(&build)
                        .join(&project)
                        .join("records.jsonl.gz"),
                    &recs,
                )
                .unwrap();
            }
        }
    }

    /// The scorer itself (`score_tu`) tells a function the CI job's deadline
    /// cut off from the tool's own timeout: reverting that branch makes the
    /// first assertion fail.
    #[test]
    fn a_record_the_job_deadline_cut_is_a_job_deadline_row_not_a_tool_timeout() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let p = d.path().join("results/t/gcc-O3/p/records.jsonl.gz");
        let read = || -> Vec<Record> {
            use std::io::BufRead;
            std::io::BufReader::new(flate2::read::GzDecoder::new(
                std::fs::File::open(&p).unwrap(),
            ))
            .lines()
            .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
            .collect()
        };
        let row_with = |error: &str| {
            let mut r = read();
            r[0].code = None;
            r[0].evidence = None;
            r[0].error = Some(error.into());
            write_records(&p, &r).unwrap();
            let rows = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
            rows.into_iter().find(|r| r.key.config == "O3").unwrap()
        };
        let cut = row_with("timeout after 17400s: the job's time budget is spent");
        assert_eq!(cut.outcome, Outcome::Unscored);
        assert_eq!(cut.tags, [JOB_DEADLINE]);
        assert_eq!(cut.failure.as_deref(), Some(JOB_DEADLINE));
        assert_eq!(
            cut.status().ged,
            crate::rows::MetricStatus::InfrastructureError
        );
        // the tool's own limits are the tool's failure
        for own in [
            "adapter failed: timeout after 300s",
            "timeout after 3600s: the binary's time budget is spent",
        ] {
            let r = row_with(own);
            assert_eq!(r.outcome, Outcome::NoOutput, "{own}");
            assert_eq!(r.failure.as_deref(), Some("timeout"), "{own}");
            assert_eq!(r.status().ged, crate::rows::MetricStatus::Fail, "{own}");
            assert!(r.tags.is_empty(), "{own}");
        }
    }

    /// What the source prints is ground truth: an unscored row carries the
    /// source's text counts with nothing recovered, the same counts as a
    /// scored row of the function.
    #[test]
    fn every_row_carries_the_source_text_counts() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        std::fs::write(
            d.path().join("sources/p/0000.f.c"),
            "int g(int);\nint f(int a, int b)\n{\n  if (a && b) return g(a + 5);\n  return 0;\n}\n",
        )
        .unwrap();
        let p = d.path().join("results/t/gcc-O3/p/records.jsonl.gz");
        let mut r: Vec<Record> = {
            use std::io::BufRead;
            std::io::BufReader::new(flate2::read::GzDecoder::new(
                std::fs::File::open(&p).unwrap(),
            ))
            .lines()
            .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
            .collect()
        };
        r[0].code = Some("int sub_10(int a)\n{\n  return g(a + 5);\n}\n".into());
        r[0].evidence = None;
        write_records(&p, &r).unwrap();
        let rows = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let by = |c: &str| rows.iter().find(|r| r.key.config == c).unwrap();
        assert_eq!(by("O2").outcome, Outcome::Scored);
        assert_eq!(by("O3").outcome, Outcome::Unscored);
        // every row carries the stable identity beside the name key; this
        // binary has no DWARF, so it is the truth's sha256 and address
        for r in &rows {
            let id = r.function_id.as_ref().unwrap();
            assert_eq!((id.entry, id.die_offset), (0x10, None));
        }
        // the scorer writes the status of every metric on every row, and it
        // is what the reader derives from the row's other fields
        for r in &rows {
            let mut bare = r.clone();
            bare.status = None;
            bare.row_schema = None;
            assert_eq!(r.row_schema, Some(crate::rows::ROW_SCHEMA));
            assert_eq!(r.status, Some(bare.status()));
        }
        assert_eq!(
            by("O2").status().types,
            crate::rows::MetricStatus::NotApplicable
        );
        // no line mapping: the tool's failure on every metric
        assert_eq!(by("O3").status().ged, crate::rows::MetricStatus::Fail);
        assert_eq!(by("O3").status().types, crate::rows::MetricStatus::Fail);
        let five = crate::recovery::Recovery {
            truth: 1,
            output: 0,
            matched: 0,
        };
        // O2 printed no 5; O3 printed one, but it was not scored
        assert_eq!(by("O2").text.unwrap().constants, five);
        assert_eq!(by("O3").text.unwrap().constants, five);
        assert!(rows
            .iter()
            .all(|r| r.text.unwrap().truth() == [1, 0, 0, 0, 0]));
    }

    /// The same output for the same source on a 32-bit target is another
    /// score (`long` is 4 bytes there): it must not come from the cache.
    #[test]
    fn cache_does_not_cross_data_models() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        // make the O3 build an i686 build with the same output text
        let m = d.path().join("gcc-O3/manifest.json");
        let mut pb: PreparedBuild = serde_json::from_slice(&std::fs::read(&m).unwrap()).unwrap();
        pb.arch = "i686".into();
        std::fs::write(&m, serde_json::to_vec(&pb).unwrap()).unwrap();
        std::fs::rename(
            d.path().join("results/t/gcc-O3"),
            d.path().join("results/t/i686-gcc-O3"),
        )
        .unwrap();
        let c = ScoreCache::default();
        let rows = rescore(d.path(), "t", None, 1000, &c, &[]).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows.iter().filter(|r| r.key.arch == "i686").count(), 1);
        assert_eq!(
            (
                c.hits.load(Ordering::Relaxed),
                c.misses.load(Ordering::Relaxed)
            ),
            (0, 3)
        );
    }

    /// Every output must map at least one line to an instruction of its
    /// function; otherwise it is not scored (DecBench's line-mapping contract).
    #[test]
    fn outputs_without_valid_line_mappings_are_not_scored() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let rewrite = |config: &str, ev: Option<crate::evidence::Evidence>| {
            let p = d
                .path()
                .join(format!("results/t/gcc-{config}/p/records.jsonl.gz"));
            let mut r: Vec<Record> = {
                use std::io::BufRead;
                std::io::BufReader::new(flate2::read::GzDecoder::new(
                    std::fs::File::open(&p).unwrap(),
                ))
                .lines()
                .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
                .collect()
            };
            r[0].evidence = ev;
            write_records(&p, &r).unwrap();
        };
        // O3: no evidence at all; Os: an address in the middle of an instruction
        rewrite("O3", None);
        rewrite(
            "Os",
            Some(crate::evidence::Evidence {
                line_mappings: vec![crate::evidence::LineMap {
                    line: 2,
                    addresses: vec![0x12, 0x99],
                }],
                ..Default::default()
            }),
        );
        let rows = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let by = |c: &str| rows.iter().find(|r| r.key.config == c).unwrap();
        assert_eq!(by("O2").outcome, Outcome::Scored);
        assert_eq!(by("O2").evidence.as_ref().unwrap().mapped_lines, 1);
        assert_eq!(by("O2").evidence.as_ref().unwrap().dropped_addresses, 1);
        for c in ["O3", "Os"] {
            assert_eq!(by(c).outcome, Outcome::Unscored, "{c}");
            assert_eq!(by(c).tags, [NO_LINE_MAPPINGS]);
            assert!(by(c).code_sha256.is_some());
            // #25: an unscored row still carries the source graph, the same
            // ground truth as the scored row of the same function
            assert!(by(c).ged.is_none());
            assert_eq!(by(c).source_graph, by("O2").source_graph, "{c}");
        }
        let g = by("O2").source_graph.expect("source graph on every row");
        let s = by("O2").ged.as_ref().unwrap();
        assert_eq!(
            (Some(g.nodes), Some(g.edges)),
            (s.source_nodes, s.source_edges)
        );
    }

    /// #27: a tool that reports no type evidence is scored where DWARF has
    /// something to check, and is not perfect; a signature with nothing to
    /// check has no type score for anyone.
    #[test]
    fn missing_type_evidence_is_scored_not_skipped() {
        let src = "int f(int a)\n{\n  return a;\n}\n";
        let tree = csyntax::parse(src).unwrap();
        let def = csyntax::definitions(&tree, src)["f"].unwrap();
        let (sg, sf) = (cfg::build(def, src), csyntax::features(def, src));
        let dm = crate::types::DataModel::for_arch("x86_64");
        let ev = crate::evidence::Evidence {
            line_mappings: vec![crate::evidence::LineMap {
                line: 3,
                addresses: vec![0x10],
            }],
            ..Default::default()
        };
        let score = |truth: &crate::types::Signature| {
            score_output(
                &sg,
                &sf,
                None,
                Some(truth),
                dm,
                src,
                "f",
                1000,
                &ev,
                Some(&Default::default()),
            )
            .types
        };
        let one_param = crate::types::Signature {
            params: vec![crate::types::TypeClass::Int(4)],
            ..Default::default()
        };
        let t = score(&one_param).expect("applies: DWARF has a parameter");
        assert!(!t.perfect);
        assert_eq!(t.params_output, 0);
        assert!(score(&crate::types::Signature::default()).is_none());
    }

    /// DecBench #99: a Joern graph rust-joern built after an error inside the
    /// function carries `joern_parse_recovered`, the same kind of flag as
    /// tree-sitter's `parse_recovered`; like it, the flag changes no status
    /// (the graph is scored as built, and `strict` is the FreshBench CFG's).
    #[test]
    fn a_joern_error_in_the_function_tags_the_row_and_moves_no_status() {
        let src = "int f(int a)\n{\n  if (a)\n    return 1;\n  return 0;\n}\n";
        let tree = csyntax::parse(src).unwrap();
        let def = csyntax::definitions(&tree, src)["f"].unwrap();
        let (sg, sf) = (cfg::build(def, src), csyntax::features(def, src));
        let jsg = crate::joern::source_cfgs(src)["f"].clone().unwrap();
        let dm = crate::types::DataModel::for_arch("x86_64");
        let ev = crate::evidence::Evidence::default();
        let score =
            |out: &str| score_output(&sg, &sf, Some(&jsg), None, dm, out, "f", 1000, &ev, None);
        let clean = score(src);
        assert!(!clean.tags.iter().any(|t| t == JOERN_PARSE_RECOVERED));
        let out = "int f(int a)\n{\n  if (a)\n    goto *(a + 8);\n  return 0;\n}\n";
        let c = score(out);
        assert!(
            c.tags.iter().any(|t| t == JOERN_PARSE_RECOVERED),
            "{:?}",
            c.tags
        );
        let mut row = crate::rows::parse_row(
            r#"{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"f","tool":"t","outcome":"scored","scorer":"s"}"#,
        )
        .unwrap();
        (row.ged, row.joern_ged, row.tags) = (c.ged.clone(), c.joern_ged.clone(), c.tags.clone());
        let flagged = crate::rows::Statuses::derive(&row);
        row.tags.retain(|t| t != JOERN_PARSE_RECOVERED);
        assert_eq!(flagged, crate::rows::Statuses::derive(&row));
    }

    /// An unreadable binary stops scoring with an error naming it, and a
    /// target with no instruction index is tagged as such: neither may read
    /// as the tool's "no valid line mapping".
    #[test]
    fn missing_instruction_index_is_not_charged_as_no_line_mappings() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let ok = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        assert!(ok
            .iter()
            .all(|r| !r.tags.iter().any(|t| t == NO_INSTRUCTION_INDEX)));
        // the target's address lies in no section of the binary
        let m = d.path().join("gcc-O3/manifest.json");
        let mut pb: PreparedBuild = serde_json::from_slice(&std::fs::read(&m).unwrap()).unwrap();
        pb.binaries.get_mut("bin").unwrap().functions[0].address = 0x10_0000;
        std::fs::write(&m, serde_json::to_vec(&pb).unwrap()).unwrap();
        let p = d.path().join("results/t/gcc-O3/p/records.jsonl.gz");
        let mut recs: Vec<Record> = {
            use std::io::BufRead;
            std::io::BufReader::new(flate2::read::GzDecoder::new(
                std::fs::File::open(&p).unwrap(),
            ))
            .lines()
            .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
            .collect()
        };
        recs[0].address = 0x10_0000;
        write_records(&p, &recs).unwrap();
        let rows = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let o3 = rows.iter().find(|r| r.key.config == "O3").unwrap();
        assert_eq!(o3.outcome, Outcome::Unscored);
        assert_eq!(o3.tags, [NO_INSTRUCTION_INDEX]);
        assert_eq!(
            o3.status().ged,
            crate::rows::MetricStatus::InfrastructureError
        );
        // the binary is gone: an error, not a column of unscored rows
        std::fs::remove_file(d.path().join("gcc-Os/binaries/bin")).unwrap();
        let e = format!(
            "{:#}",
            rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap_err()
        );
        assert!(e.contains("gcc-Os/binaries/bin"), "{e}");
    }

    /// Rows scored under two GED budgets are two metric definitions: they
    /// carry different scorer ids, so `load_table` refuses to mix them.
    #[test]
    fn rows_from_two_ged_budgets_do_not_mix() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let rows_dir = d.path().join("rows");
        std::fs::create_dir_all(&rows_dir).unwrap();
        let write = |tool: &str, budget: u64| {
            let rows = rescore(d.path(), "t", None, budget, &ScoreCache::default(), &[]).unwrap();
            let text: String = rows
                .into_iter()
                .map(|mut r| {
                    r.tool = tool.into();
                    serde_json::to_string(&r).unwrap() + "\n"
                })
                .collect();
            std::fs::write(rows_dir.join(format!("{tool}.jsonl")), text).unwrap();
        };
        write("a", 1000);
        write("b", 1000);
        assert!(crate::rows::load_table(d.path()).is_ok());
        write("b", 2000);
        let e = format!("{:#}", crate::rows::load_table(d.path()).unwrap_err());
        assert!(e.contains("different scorers"), "{e}");
    }

    #[test]
    fn ged_cache_reuses_ordered_graph_pairs_across_runs() {
        let text = "int f(int x) { if (x) return 1; return 0; }";
        let tree = csyntax::parse(text).unwrap();
        let def = csyntax::output_function(&tree, text, "f").unwrap();
        let graph = cfg::build(def, text);
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("scores.jsonl");
        let cache = ScoreCache::default();
        let expected = metric_ged(None, "freshbench", &graph, &graph, 10);
        assert_eq!(
            metric_ged(
                Some((&cache, Language::C)),
                "freshbench",
                &graph,
                &graph,
                10,
            ),
            expected
        );
        assert_eq!(cache.ged.map.lock().unwrap().len(), 1);
        cache.save(&path).unwrap();
        let loaded = ScoreCache::load(&path).unwrap();
        let key = GedCache::key(Language::C, 10, "freshbench", &graph, &graph);
        assert_eq!(
            loaded
                .ged
                .get_or_compute(key.clone(), || panic!("persisted GED missed")),
            expected
        );
        assert_ne!(
            key,
            GedCache::key(Language::C, 11, "freshbench", &graph, &graph)
        );
        assert_ne!(key, GedCache::key(Language::C, 10, "joern", &graph, &graph));
    }

    #[test]
    fn cache_key_changes_with_the_metrics_revision() {
        let k = ScoreCache::key(Language::C, 200_000, "f", "src", "out");
        assert_eq!(
            k,
            ScoreCache::key_at(METRICS_REV, Language::C, 200_000, "f", "src", "out")
        );
        assert_ne!(
            k,
            ScoreCache::key_at("older", Language::C, 200_000, "f", "src", "out")
        );
    }

    #[test]
    fn concurrent_requests_compute_a_key_once() {
        let cache = ScoreCache::default();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    barrier.wait();
                    let result = cache.get_or_compute("shared".into(), || {
                        calls.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        Cached {
                            outcome: Outcome::Unscored,
                            ged: None,
                            joern_ged: None,
                            types: None,
                            tags: vec!["test".into()],
                            text: None,
                        }
                    });
                    assert_eq!(result.tags, ["test"]);
                });
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(cache.misses.load(Ordering::Relaxed), 1);
        assert_eq!(cache.hits.load(Ordering::Relaxed), 7);
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn cache_hits_identical_outputs_and_changes_nothing() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let none = ScoreCache::default();
        let a = rescore(d.path(), "t", None, 1000, &none, &[]).unwrap();
        assert_eq!(a.len(), 3);
        // O2 and O3 printed the same text for the same source: scored once
        assert_eq!(
            (
                none.hits.load(Ordering::Relaxed),
                none.misses.load(Ordering::Relaxed)
            ),
            (1, 2)
        );
        assert_eq!(a[0].ged, a[1].ged);
        // the output duplicates `return 0` into two blocks: insert one node and two
        // edges, delete one edge (worked by hand)
        assert_eq!(a[0].ged.as_ref().unwrap().value, 4.0);
        // persisted cache: a second run scores nothing and gives the same rows
        let p = d.path().join("cache.jsonl");
        assert_eq!(none.save(&p).unwrap(), 2);
        let warm = ScoreCache::load(&p).unwrap();
        let b = rescore(d.path(), "t", None, 1000, &warm, &[]).unwrap();
        assert_eq!(a, b);
        assert_eq!(
            (
                warm.hits.load(Ordering::Relaxed),
                warm.misses.load(Ordering::Relaxed)
            ),
            (3, 0)
        );
        // a different budget is a different key
        let other = ScoreCache::load(&p).unwrap();
        rescore(d.path(), "t", None, 999, &other, &[]).unwrap();
        assert_eq!(other.hits.load(Ordering::Relaxed), 1);
        // a build filter keeps only that build's rows
        let one = rescore(d.path(), "t", None, 1000, &warm, &["gcc-O3".into()]).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].key.config, "O3");
        assert_eq!(one[0], *a.iter().find(|r| r.key.config == "O3").unwrap());
        assert!(
            rescore(d.path(), "t", None, 1000, &warm, &["clang-O3".into()])
                .unwrap()
                .is_empty()
        );
    }

    fn lines(rows: &[Row]) -> String {
        rows.iter()
            .map(|r| serde_json::to_string(r).unwrap())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// #42: rows scored from a truth artifact are the same bytes as rows scored
    /// with the truth rebuilt, and the artifact verifies, is deterministic and
    /// is never overwritten.
    #[test]
    fn rows_from_the_truth_artifact_equal_rows_without_it() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let out = d.path().join("art-a");
        let opts = |jobs| crate::truth::BuildOptions {
            builds: &[],
            manifest: None,
            jobs,
        };
        let h = crate::truth::build(d.path(), &out, &opts(1)).unwrap();
        assert_eq!((h.targets, h.complete, h.packs.len()), (3, true, 3));
        // deterministic: another thread count, another path, the same bytes
        let again = d.path().join("art-b");
        let h2 = crate::truth::build(d.path(), &again, &opts(3)).unwrap();
        assert_eq!(h.digest, h2.digest);
        for p in &h.packs {
            assert_eq!(
                std::fs::read(out.join(&p.path)).unwrap(),
                std::fs::read(again.join(&p.path)).unwrap()
            );
        }
        // immutable: an existing path is not written again
        let e = format!(
            "{:#}",
            crate::truth::build(d.path(), &out, &opts(1)).unwrap_err()
        );
        assert!(e.contains("never overwritten"), "{e}");
        assert!(crate::truth::verify(&out, None, None, None)
            .unwrap()
            .is_empty());
        assert!(crate::truth::verify(&out, None, Some(d.path()), None)
            .unwrap()
            .is_empty());

        let plain = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let store = crate::truth::Store::open(&out, &[], None).unwrap();
        let from = rescore_with_truth(
            d.path(),
            "t",
            None,
            1000,
            &ScoreCache::default(),
            &[],
            &store,
        )
        .unwrap();
        assert_eq!(lines(&plain), lines(&from));
        assert!(
            plain.iter().any(|r| r.ged.is_some()),
            "something was scored"
        );
        // the record carries what the row does
        let r = store.record(&plain[0].key).unwrap();
        assert_eq!(r.source_graph, plain[0].source_graph);
        assert_eq!(
            r.band(),
            crate::bands::band(r.source_graph.map(|g| g.nodes))
        );
        assert_ne!(r.band(), crate::bands::UNKNOWN);
        assert_eq!(r.identity, plain[0].function_id.clone().unwrap());
        // one build only
        let one = crate::truth::Store::open(&out, &["gcc-O3".to_string()], None).unwrap();
        assert_eq!(one.len(), 1);
        let part = rescore_with_truth(
            d.path(),
            "t",
            None,
            1000,
            &ScoreCache::default(),
            &["gcc-O3".to_string()],
            &one,
        )
        .unwrap();
        assert_eq!(part.len(), 1);
        assert_eq!(lines(&part), lines(&plain[1..2]));
        // a shard with no binary of this job is an empty result even though its
        // job left no `results/` at all
        let bare = tempfile::tempdir().unwrap();
        tree(bare.path());
        std::fs::remove_dir_all(bare.path().join("results")).unwrap();
        let units = crate::corpus::units(bare.path()).unwrap();
        let none = (0..64u32)
            .map(|index| crate::shard::Shard { index, count: 64 })
            .find(|sh| {
                !units.iter().any(|u| {
                    u.targets
                        .binaries
                        .keys()
                        .any(|b| sh.keeps(&u.build, &u.targets.project, b))
                })
            })
            .unwrap();
        let empty = rescore_shard(
            bare.path(),
            "t",
            None,
            1000,
            &ScoreCache::default(),
            &[],
            None,
            none,
        )
        .unwrap();
        assert!(empty.is_empty());
        // while a shard that does hold binaries and has no results is still an error
        let all = crate::shard::Shard { index: 0, count: 1 };
        assert!(rescore_shard(
            bare.path(),
            "t",
            None,
            1000,
            &ScoreCache::default(),
            &[],
            None,
            all
        )
        .is_err());
        // shards of a job: together exactly the rows of the whole, none twice,
        // and a shard scores only its own binaries (no `no_record` for the rest)
        for count in [1u32, 2, 3] {
            let mut got = Vec::new();
            for index in 0..count {
                let shard = crate::shard::Shard { index, count };
                let mine = rescore_shard(
                    d.path(),
                    "t",
                    None,
                    1000,
                    &ScoreCache::default(),
                    &[],
                    Some(&store),
                    shard,
                )
                .unwrap();
                assert!(mine.iter().all(|r| shard.keeps(
                    &r.key.build(),
                    &r.key.project,
                    &r.key.binary
                )));
                got.extend(mine);
            }
            let mut a: Vec<_> = got
                .iter()
                .map(|r| serde_json::to_string(r).unwrap())
                .collect();
            let mut b: Vec<_> = plain
                .iter()
                .map(|r| serde_json::to_string(r).unwrap())
                .collect();
            a.sort();
            b.sort();
            assert_eq!(a, b, "{count} shards");
        }
        // an artifact that lacks a build scored here is an error, not a rebuild
        let e = rescore_with_truth(d.path(), "t", None, 1000, &ScoreCache::default(), &[], &one)
            .unwrap_err();
        assert!(format!("{e:#}").contains("no record for"), "{e:#}");
    }

    /// A truth artifact is bound to its scorer and to its content.
    #[test]
    fn a_truth_artifact_of_another_scorer_or_edited_is_refused() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let out = d.path().join("art");
        let h = crate::truth::build(
            d.path(),
            &out,
            &crate::truth::BuildOptions {
                builds: &["gcc-O2".to_string()],
                manifest: None,
                jobs: 1,
            },
        )
        .unwrap();
        assert!(!h.complete, "a build filter says the artifact is partial");
        // a C artifact has no language key: what was written before the key
        // existed reads as C, and a C artifact reads back as it was written
        assert!(h.language.is_c());
        let text = std::fs::read_to_string(out.join("TRUTH.json")).unwrap();
        assert!(!text.contains("language"), "{text}");
        assert_eq!(h.scorer, score::scorer_of(Language::C));
        // another scorer: the header is rewritten consistently (digest too)
        let rewrite = |scorer: &str| {
            let dir = d.path().join("other");
            let _ = std::fs::remove_dir_all(&dir);
            crate::rows::walk_sorted(&out, &mut |p| {
                let to = dir.join(p.strip_prefix(&out).unwrap());
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::copy(p, to).unwrap();
            })
            .unwrap();
            let mut x = crate::truth::read_header(&dir).unwrap();
            x.scorer = scorer.into();
            x.digest.clear();
            x.digest = manifest::sha256_bytes(&serde_json::to_vec(&x).unwrap());
            std::fs::write(
                dir.join("TRUTH.json"),
                serde_json::to_vec_pretty(&x).unwrap(),
            )
            .unwrap();
            dir
        };
        let e = crate::truth::Store::open(&rewrite("freshbench-0+old"), &[], None)
            .err()
            .unwrap();
        assert!(
            format!("{e:#}").contains("never read across scorers"),
            "{e:#}"
        );
        // a header edited without its digest
        let dir = rewrite(score::SCORER);
        let mut x: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("TRUTH.json")).unwrap()).unwrap();
        x["targets"] = 99.into();
        std::fs::write(dir.join("TRUTH.json"), serde_json::to_vec(&x).unwrap()).unwrap();
        assert!(crate::truth::read_header(&dir).is_err());
        // a pack edited: its content hash no longer matches the header
        let pack = out.join(&h.packs[0].path);
        let mut raw = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(std::fs::File::open(&pack).unwrap()),
            &mut raw,
        )
        .unwrap();
        let text = String::from_utf8(raw)
            .unwrap()
            .replacen("\"gcc\"", "\"gcd\"", 1);
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut enc, text.as_bytes()).unwrap();
        std::fs::write(&pack, enc.finish().unwrap()).unwrap();
        let problems = crate::truth::verify(&out, None, None, None).unwrap();
        assert!(!problems.is_empty(), "{problems:?}");
        assert!(crate::truth::Store::open(&out, &[], None).is_err());
    }

    /// `report --truth`: a function without a row has the truth's source
    /// graph, and a row that carries one wins.
    #[test]
    fn corpus_truth_gives_unattempted_functions_a_source_graph() {
        let key = |f: &str| RowKey {
            project: "truth-fallback".into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O0".into(),
            binary: "b".into(),
            function: f.into(),
        };
        let g = |n| crate::rows::SourceGraph {
            nodes: n,
            ..Default::default()
        };
        crate::rows::install_corpus_truth([(key("a"), g(7), None), (key("b"), g(9), None)]);
        let none = BTreeMap::new();
        assert_eq!(
            crate::rows::source_graph_for(&key("a"), &none).map(|g| g.nodes),
            Some(7)
        );
        assert!(crate::rows::source_graph_for(&key("zzz"), &none).is_none());
    }

    /// The C rows are pinned: a fixed corpus of C functions, scored through the
    /// same path every sweep uses (`rescore_records`), must serialize to the
    /// bytes in `tests/golden/c_rows.jsonl`, with the scorer id masked (it
    /// moves whenever a scoring file does; nothing else may). The golden file
    /// was written by the parent of the language-seam change
    /// (`FRESHBENCH_WRITE_GOLDEN=<path>` on that commit), so the seam passes
    /// it unmodified. A C row has no `language` key.
    #[test]
    fn c_rows_are_byte_identical_to_the_golden_ones() {
        let d = tempfile::tempdir().unwrap();
        golden_corpus(d.path());
        let code = records(d.path(), "t").unwrap();
        let rows = rescore_records(
            d.path(),
            &code,
            "t",
            None,
            200_000,
            &ScoreCache::default(),
            &[],
        )
        .unwrap();
        let scorer = score::scorer_id(Default::default(), 200_000);
        let mut text = String::new();
        for r in &rows {
            let line = serde_json::to_string(r).unwrap();
            assert!(line.contains(&scorer), "{line}");
            text += &line.replace(&scorer, "<scorer>");
            text.push('\n');
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/c_rows.jsonl");
        if let Some(out) = std::env::var_os("FRESHBENCH_WRITE_GOLDEN") {
            std::fs::write(out, &text).unwrap();
            return;
        }
        let golden = std::fs::read_to_string(&path).unwrap();
        assert!(!golden.contains("language"), "a C row has no language key");
        assert_eq!(text, golden, "C rows changed (scorer masked)");
        // the golden set has every kind of row
        for kind in [
            "\"outcome\":\"scored\"",
            "\"outcome\":\"unscored\"",
            "\"outcome\":\"no_output\"",
            "no_line_mappings",
            "source_missing",
            "output_has_no_function",
            "extra_goto",
            "no_record",
        ] {
            assert!(golden.contains(kind), "the golden rows lack {kind}");
        }
    }

    /// A corpus of a language this build has no source reference for is
    /// refused where its targets are read, before anything is scored: a
    /// language is never scored by guessing, and never as C.
    #[test]
    fn a_corpus_of_a_language_without_a_reference_is_refused() {
        let d = tempfile::tempdir().unwrap();
        golden_corpus(d.path());
        assert!(targets(d.path()).is_ok());
        for lang in Language::ALL.into_iter().filter(|l| !l.supported()) {
            for build in ["gcc-O0", "clang-O2"] {
                let p = d.path().join(build).join("manifest.json");
                let mut v: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
                v["language"] = lang.as_str().into();
                std::fs::write(&p, serde_json::to_vec(&v).unwrap()).unwrap();
            }
            let e = format!("{:#}", targets(d.path()).unwrap_err());
            assert!(
                e.contains(&format!("no source reference for language {lang}")),
                "{e}"
            );
        }
    }

    /// The corpus of the golden test: two builds of one project, one binary,
    /// eight C functions of different shapes and a tool output for each that
    /// is perfect, wrong in a known way, or missing.
    fn golden_corpus(root: &Path) {
        const SRC: &[(&str, &str)] = &[
            ("both", "int both(int a, int b)\n{\n  if (a && b) return g(a);\n  return 0;\n}\n"),
            ("loop", "int loop(int n)\n{\n  int s = 0;\n  while (n > 0) { s += n; n--; }\n  return s;\n}\n"),
            ("pick", "int pick(int k)\n{\n  switch (k) { case 0: return 10; case 1: return 20; case 2: return 30; default: return 0; }\n}\n"),
            ("tail", "int tail(int a, int b)\n{\n  if (a) { if (b) return g(b); }\n  return -1;\n}\n"),
            ("flat", "int flat(int a)\n{\n  return a + 1;\n}\n"),
            ("orphan", "int orphan(int a)\n{\n  if (a) return 1;\n  return 2;\n}\n"),
            ("nomap", "int nomap(int a)\n{\n  while (a) a--;\n  return a;\n}\n"),
            ("garbled", "int garbled(int a)\n{\n  return a ? 1 : 2;\n}\n"),
        ];
        // what a tool printed, per function and build (None: no record at all)
        let out = |name: &str, build: usize| -> Option<String> {
            Some(match (name, build) {
                ("both", _) => "int FUN_1(int param_1, int param_2)\n{\n  if (param_1 != 0) {\n    if (param_2 != 0) {\n      return g(param_1);\n    }\n  }\n  return 0;\n}\n".into(),
                ("loop", 0) => "int FUN_2(int param_1)\n{\n  int iVar1 = 0;\n  while (0 < param_1) {\n    iVar1 = iVar1 + param_1;\n    param_1 = param_1 + -1;\n  }\n  return iVar1;\n}\n".into(),
                ("loop", _) => "int FUN_2(int param_1)\n{\n  int iVar1 = 0;\nLAB_a:\n  if (param_1 < 1) goto LAB_b;\n  iVar1 = iVar1 + param_1;\n  param_1 = param_1 + -1;\n  goto LAB_a;\nLAB_b:\n  return iVar1;\n}\n".into(),
                ("pick", _) => "int FUN_3(int param_1)\n{\n  if (param_1 == 0) return 10;\n  if (param_1 == 1) return 20;\n  if (param_1 == 2) return 30;\n  return 0;\n}\n".into(),
                ("tail", _) => "int FUN_4(int param_1, int param_2)\n{\n  if (param_1 == 0) goto LAB_1;\n  if (param_2 == 0) goto LAB_1;\n  return g(param_2);\nLAB_1:\n  return -1;\n}\n".into(),
                ("flat", _) => "int FUN_5(int param_1)\n{\n  return param_1 + 1;\n}\n".into(),
                ("orphan", _) => return None,
                ("nomap", _) => "int FUN_7(int param_1)\n{\n  while (param_1 != 0) { param_1 = param_1 - 1; }\n  return param_1;\n}\n".into(),
                ("garbled", _) => "int a;\nint b;\nint c;\nint d;\n".into(),
                ("ghost", _) => "int FUN_9(int param_1)\n{\n  return param_1;\n}\n".into(),
                _ => unreachable!(),
            })
        };
        // `ghost` is selected by the truth but has no definition in the TU
        let names: Vec<&str> = SRC.iter().map(|(n, _)| *n).chain(["ghost"]).collect();
        let n = names.len() as u64;
        // every function: push rbp; mov eax, 1; ret, padded to 16 bytes
        let mut code = Vec::new();
        for _ in 0..n {
            code.extend_from_slice(&[0x55, 0xb8, 1, 0, 0, 0, 0xc3]);
            code.extend(std::iter::repeat_n(0x90, 9));
        }
        let elf = crate::evidence::test_elf(0x10, &code);
        let tu: String = SRC
            .iter()
            .fold("int g(int);\n".to_string(), |a, (_, t)| a + t);
        std::fs::create_dir_all(root.join("sources/p")).unwrap();
        std::fs::write(root.join("sources/p/0000.f.c"), &tu).unwrap();
        for (bi, (compiler, config)) in [("gcc", "O0"), ("clang", "O2")].into_iter().enumerate() {
            let build = format!("{compiler}-{config}");
            let dir = root.join(&build);
            std::fs::create_dir_all(dir.join("binaries")).unwrap();
            std::fs::write(dir.join("binaries/bin"), &elf).unwrap();
            let functions: Vec<_> = names
                .iter()
                .enumerate()
                .map(|(k, name)| {
                    serde_json::json!({
                        "name": name, "source": "f.c", "address": 0x10 + 16 * k as u64,
                        "high_pc": null, "selection_key": "", "tu_sha256": "0000",
                        "source_path": "sources/p/0000.f.c",
                    })
                })
                .collect();
            let pb = serde_json::json!({
                "project": "p", "arch": "x86_64", "compiler": compiler, "config": config,
                "flags": "", "compiler_version": "",
                "binaries": {"bin": {"sha256": manifest::sha256_bytes(&elf),
                    "stripped_sha256": "", "strip_tool": "", "functions": functions}},
            });
            std::fs::write(dir.join("manifest.json"), serde_json::to_vec(&pb).unwrap()).unwrap();
            let recs: Vec<Record> = names
                .iter()
                .enumerate()
                .filter_map(|(k, name)| {
                    let addr = 0x10 + 16 * k as u64;
                    let code = out(name, bi)?;
                    // the tool maps lines 3-4 to real instruction starts, except
                    // for `nomap`, whose evidence maps nothing
                    let line_mappings = if name == &"nomap" {
                        Vec::new()
                    } else {
                        vec![
                            crate::evidence::LineMap {
                                line: 3,
                                addresses: vec![addr + 1],
                            },
                            crate::evidence::LineMap {
                                line: 4,
                                addresses: vec![addr + 6],
                            },
                        ]
                    };
                    Some(Record {
                        binary: "bin".into(),
                        function: name.to_string(),
                        address: addr,
                        code: Some(code),
                        error: None,
                        name: None,
                        knowledge_provenance: None,
                        evidence: Some(crate::evidence::Evidence {
                            line_mappings,
                            ..Default::default()
                        }),
                    })
                })
                .collect();
            write_records(
                &root
                    .join("results/t")
                    .join(&build)
                    .join("p/records.jsonl.gz"),
                &recs,
            )
            .unwrap();
        }
    }
}
