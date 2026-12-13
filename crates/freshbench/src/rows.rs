//! Result rows: one decompiler's result on one function.
//!
//! FreshBench's native JSON contract ([`Row`]); only native result rows are accepted.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};

/// Architectures of the corpus; `x86_64` builds use unprefixed names.
pub const ARCHES: [&str; 4] = ["x86_64", "i686", "aarch64", "armv7"];
pub const COMPILERS: [&str; 4] = ["gcc", "clang", "msvc", "mingw"];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RowKey {
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binary: String,
    pub function: String,
}

impl RowKey {
    /// "gcc-O2" on x86-64, "aarch64-gcc-O2" elsewhere.
    pub fn build(&self) -> String {
        build_name(&self.arch, &self.compiler, &self.config)
    }
}

impl fmt::Display for RowKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}/{}/{}/{}",
            self.project,
            self.build(),
            self.binary,
            self.function
        )
    }
}

pub fn build_name(arch: &str, compiler: &str, config: &str) -> String {
    if arch == "x86_64" {
        format!("{compiler}-{config}")
    } else {
        format!("{arch}-{compiler}-{config}")
    }
}

/// Inverse of [`build_name`]: (arch, compiler, config).
pub fn split_build(build: &str) -> Result<(String, String, String)> {
    let mut parts: Vec<&str> = build.split('-').collect();
    let mut arch = "x86_64";
    if let Some(first) = parts.first() {
        if ARCHES.contains(first) {
            arch = first;
            parts.remove(0);
        }
    }
    if parts.len() < 2 || (!COMPILERS.contains(&parts[0]) && parts[0] != "gc") {
        bail!("not a build name: {build}");
    }
    Ok((arch.to_string(), parts[0].to_string(), parts[1..].join("-")))
}

/// What happened when the tool was asked for this function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The tool does not support this target (declared per tool, not inferred).
    Abstain,
    /// The tool ran and printed nothing for the function (crash, timeout, missing).
    NoOutput,
    /// Output exists but could not be scored (it did not parse into a function).
    Unscored,
    /// Scored.
    Scored,
}

/// GED of the output's CFG against the source's, with how it was obtained.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GedScore {
    pub value: f64,
    /// `value` is the exact minimum (else an upper bound >= the true distance).
    #[serde(default)]
    pub exact: bool,
    #[serde(default)]
    pub lower_bound: Option<f64>,
    #[serde(default)]
    pub method: String,
    pub source_nodes: Option<u32>,
    pub source_edges: Option<u32>,
    pub output_nodes: Option<u32>,
    pub output_edges: Option<u32>,
}

/// The source function's graph sizes. Ground truth: built from the pinned
/// source whatever the tool did, so every tool's row of a function carries the
/// same value, failures included. Denominators and bands are read from here,
/// never from another tool's score.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceGraph {
    pub nodes: u32,
    pub edges: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joern_nodes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joern_edges: Option<u32>,
}

/// The source graph of one function, from any of its rows (they agree:
/// `load_table` refuses rows that do not).
pub fn source_graph_of(per: &BTreeMap<String, Row>) -> Option<SourceGraph> {
    per.values().find_map(|r| r.source_graph)
}

/// Ground truth of functions read from a truth artifact (`report --truth`):
/// what a function without any row, or with rows that lack it, still has.
type CorpusTruth = BTreeMap<RowKey, (SourceGraph, Option<crate::recovery::TextScore>)>;

static CORPUS_TRUTH: std::sync::RwLock<CorpusTruth> = std::sync::RwLock::new(BTreeMap::new());

/// Make `truth` the fallback of [`source_graph_for`] and [`text_truth_for`]
/// (added to what is installed). The report reads it; rows never do.
pub fn install_corpus_truth(
    truth: impl IntoIterator<Item = (RowKey, SourceGraph, Option<crate::recovery::TextScore>)>,
) {
    let mut g = CORPUS_TRUTH.write().unwrap_or_else(|e| e.into_inner());
    for (k, sg, t) in truth {
        g.insert(k, (sg, t));
    }
}

/// [`source_graph_of`], else the installed corpus truth of `key`: a function
/// no tool has a row for has a source graph all the same.
pub fn source_graph_for(key: &RowKey, per: &BTreeMap<String, Row>) -> Option<SourceGraph> {
    source_graph_of(per).or_else(|| {
        CORPUS_TRUTH
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .map(|(g, _)| *g)
    })
}

/// [`text_truth_of`], else the installed corpus truth of `key`.
pub fn text_truth_for(
    key: &RowKey,
    per: &BTreeMap<String, Row>,
) -> Option<crate::recovery::TextScore> {
    text_truth_of(per).or_else(|| {
        CORPUS_TRUTH
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .and_then(|(_, t)| t.map(|t| crate::recovery::TextScore::truth_only_from(&t)))
    })
}

/// The source-side text counts of one function, from any of its rows (they
/// agree: `load_table` refuses rows that do not).
pub fn text_truth_of(per: &BTreeMap<String, Row>) -> Option<crate::recovery::TextScore> {
    per.values()
        .find_map(|r| r.text)
        .map(|t| crate::recovery::TextScore::truth_only_from(&t))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    #[serde(flatten)]
    pub key: RowKey,
    pub tool: String,
    pub outcome: Outcome,
    #[serde(default)]
    pub address: Option<u64>,
    #[serde(default)]
    pub code_sha256: Option<String>,
    #[serde(default)]
    pub ged: Option<GedScore>,
    /// GED on Joern-compatible CFGs (vendored rust-joern), same GED engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joern_ged: Option<GedScore>,
    /// Signature and local type classes against DWARF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub types: Option<crate::types::TypeScore>,
    /// Recompilation against the original code (from `*.recompile.jsonl`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recompile: Option<crate::recompile::RecompileScore>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Scorer that produced the numbers.
    #[serde(default)]
    pub scorer: String,
    /// Why there is no output (`NoOutput` rows): `adapters::failure_kind`,
    /// `empty`, or `no_record` (the run produced nothing for this row).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
    /// the function's source file in the project: with project and function,
    /// the identity of a function across builds (`report --matched/--dedup`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// what of the tool's line mappings and variable addresses was valid
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<crate::evidence::Checked>,
    /// the source function's graph sizes, on every row whose source could be
    /// built (None: `source_missing`, or a row from an older scorer)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_graph: Option<SourceGraph>,
    /// constants, strings, imported calls and member accesses the source has
    /// and the output kept (`recovery`): on every row whose source function
    /// exists, the output side zero when nothing was scored
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<crate::recovery::TextScore>,
    /// Row schema version. Absent: a row from before explicit statuses, whose
    /// [`Row::status`] is derived from its other fields ([`Statuses::derive`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_schema: Option<u32>,
    /// What happened on each metric, written by the scorer ([`ROW_SCHEMA`] 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Statuses>,
    /// Who the function is, beside the name key above ([`ROW_SCHEMA`] 2):
    /// binary sha256, entry address and the DIE. Rows from before it have none
    /// and join by their name key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_id: Option<crate::identity::FunctionIdentity>,
    /// The language of the source function (`Language`). A C row has no such
    /// key, so every row written before the key existed is a C row and is
    /// written back unchanged. A language has its own scorer id and its own
    /// tables: `load_table` refuses a table of rows of two languages.
    #[serde(default, skip_serializing_if = "crate::language::Language::is_c")]
    pub language: crate::language::Language,
    /// The function as the language spells it (`ns::Class::method`) and the
    /// toolchain's own name for it (the Itanium linkage name), verbatim from
    /// the truth: attributes, never demangled and never the row's identity
    /// (`function_id` is). Absent on a C row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualified_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linkage_name: Option<String>,
}

/// The row schema this build writes and the newest it reads. Schema 1 adds
/// `row_schema` and `status`; rows without them are read by deriving the
/// status. Schema 2 adds `function_id` (the stable function identity beside the
/// name key); a schema 1 row, or a row without a schema, has none.
pub const ROW_SCHEMA: u32 = 2;

/// What happened to one metric on one row. Aggregates are defined over this
/// and nothing else: only `Pass` counts as perfect, and a metric that is
/// `NotMeasured` or `InfrastructureError` is never a pass and is reported as
/// partial.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricStatus {
    /// measured and perfect
    Pass,
    /// measured, not perfect (including the tool's own failure to produce
    /// something scorable, and a GED whose lower bound proves it above 0)
    Fail,
    /// the ground truth gives nothing to measure here, for every tool alike
    NotApplicable,
    /// the ground truth or the evaluation has no value for it (a truth gap,
    /// or a step that was not run), for every tool alike
    NotMeasured,
    /// a GED that is not exact and whose lower bound is 0: perfect or not is
    /// undecided (never counted as perfect)
    Unknown,
    /// FreshBench failed, not the tool; refused by the publication gate
    InfrastructureError,
}

impl MetricStatus {
    pub fn is_pass(self) -> bool {
        self == Self::Pass
    }
    /// A metric that should have a value and has none, for lack of
    /// measurement: what makes a table partial for it.
    pub fn lacks_measurement(self) -> bool {
        matches!(self, Self::NotMeasured | Self::InfrastructureError)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::NotApplicable => "not_applicable",
            Self::NotMeasured => "not_measured",
            Self::Unknown => "unknown",
            Self::InfrastructureError => "infrastructure_error",
        }
    }
}

/// The status of each metric of one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Statuses {
    /// GED 0 on the FreshBench CFG
    pub ged: MetricStatus,
    /// GED 0 on the Joern-compatible CFG
    pub joern_ged: MetricStatus,
    /// signature and local type classes against DWARF
    pub types: MetricStatus,
    /// recompiles to the same instructions
    pub recompile: MetricStatus,
    /// GED 0 from an output parsed without error recovery
    pub strict: MetricStatus,
}

/// Metric names in `Statuses`, in a fixed order.
pub const METRICS: [&str; 5] = ["ged", "joern_ged", "types", "recompile", "strict"];

/// Whose problem a row without a score is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Scored,
    /// FreshBench's own failure: `no_instruction_index`, `scorer_panic`
    Ours,
    /// the truth has no source graph (`source_missing`), or the target's entry
    /// holds a compiler clone (`compiler_clone`): the same for every tool
    TruthGap,
    /// the tool's: no output, abstained, output that cannot be scored
    Tool,
    /// unscored for a reason this reader does not know
    Other,
}

fn class(r: &Row) -> Class {
    let has = |t: &str| r.tags.iter().any(|x| x == t);
    match r.outcome {
        Outcome::Scored => Class::Scored,
        _ if has(crate::dataset::NO_INSTRUCTION_INDEX)
            || has(crate::dataset::JOB_DEADLINE)
            || has("scorer_panic") =>
        {
            Class::Ours
        }
        _ if has("source_missing") || has(crate::dataset::COMPILER_CLONE) => Class::TruthGap,
        Outcome::NoOutput | Outcome::Abstain => Class::Tool,
        Outcome::Unscored
            if has(crate::dataset::NO_LINE_MAPPINGS)
                || has("output_unparsable")
                || has("output_has_no_function") =>
        {
            Class::Tool
        }
        Outcome::Unscored => Class::Other,
    }
}

impl Class {
    /// The status of every metric of a row without a score.
    fn unscored(self) -> MetricStatus {
        match self {
            Class::Ours => MetricStatus::InfrastructureError,
            Class::TruthGap => MetricStatus::NotMeasured,
            Class::Tool => MetricStatus::Fail,
            Class::Other | Class::Scored => MetricStatus::Unknown,
        }
    }
}

fn ged_status(g: &GedScore) -> MetricStatus {
    if g.value == 0.0 {
        MetricStatus::Pass
    } else if g.exact || g.lower_bound.is_some_and(|l| l > 0.0) {
        // exactly above 0, or a lower bound that proves it
        MetricStatus::Fail
    } else {
        MetricStatus::Unknown
    }
}

impl Statuses {
    /// The status of each metric from a row's other fields: what the scorer
    /// writes, and how a row without `status` is read. The pass/not-pass
    /// outcome of every metric is exactly what the aggregates computed from
    /// the fields before statuses existed.
    pub fn derive(r: &Row) -> Statuses {
        let c = class(r);
        let recompile = match &r.recompile {
            // a compiler clone is out of recompilation too, whatever a side
            // file says (owner decision 2026-12-03)
            _ if is_compiler_clone(r) => c.unscored(),
            Some(rc) if rc.exact => MetricStatus::Pass,
            Some(_) => MetricStatus::Fail,
            None if c == Class::Scored => MetricStatus::NotMeasured,
            None => c.unscored(),
        };
        if c != Class::Scored {
            let u = c.unscored();
            return Statuses {
                ged: u,
                joern_ged: u,
                types: u,
                recompile,
                strict: u,
            };
        }
        let ged = r.ged.as_ref().map_or(MetricStatus::NotMeasured, ged_status);
        let joern_ged = match &r.joern_ged {
            Some(g) => ged_status(g),
            // no Joern graph of the source: nothing to compare, for every
            // tool; a source graph without one for the output is the tool's
            None if r.source_graph.is_some_and(|g| g.joern_nodes.is_some()) => MetricStatus::Fail,
            None => MetricStatus::NotMeasured,
        };
        let types = match &r.types {
            Some(t) if t.perfect => MetricStatus::Pass,
            Some(_) => MetricStatus::Fail,
            // `Signature::type_checkable` decided on the DWARF alone
            None => MetricStatus::NotApplicable,
        };
        let recovered = r.tags.iter().any(|t| t == crate::dataset::PARSE_RECOVERED);
        let strict = if recovered { MetricStatus::Fail } else { ged };
        Statuses {
            ged,
            joern_ged,
            types,
            recompile,
            strict,
        }
    }

    /// (metric, status) in the order of [`METRICS`].
    pub fn all(&self) -> [(&'static str, MetricStatus); 5] {
        [
            (METRICS[0], self.ged),
            (METRICS[1], self.joern_ged),
            (METRICS[2], self.types),
            (METRICS[3], self.recompile),
            (METRICS[4], self.strict),
        ]
    }
}

impl Row {
    /// The row's metric statuses: written by the scorer, or derived for a row
    /// from before the field existed (identical for the same row either way).
    pub fn status(&self) -> Statuses {
        self.status.unwrap_or_else(|| Statuses::derive(self))
    }

    /// Set the schema and status the scorer writes.
    pub fn finalize_status(&mut self) {
        self.row_schema = Some(ROW_SCHEMA);
        self.status = Some(Statuses::derive(self));
    }
}

impl Row {
    /// (project, source file or binary, function): the same function in every build.
    pub fn identity(&self) -> (String, String, String) {
        (
            self.key.project.clone(),
            self.source
                .clone()
                .unwrap_or_else(|| self.key.binary.clone()),
            self.key.function.clone(),
        )
    }
}

impl Row {
    pub fn scored_ged(&self) -> Option<f64> {
        match (self.outcome, &self.ged) {
            (Outcome::Scored, Some(g)) => Some(g.value),
            _ => None,
        }
    }

    pub fn scored_joern_ged(&self) -> Option<f64> {
        match (self.outcome, &self.joern_ged) {
            (Outcome::Scored, Some(g)) => Some(g.value),
            _ => None,
        }
    }

    /// Perfect on at least one metric family.
    pub fn union_perfect(&self) -> bool {
        let s = self.status();
        s.ged.is_pass() || s.joern_ged.is_pass() || s.types.is_pass() || s.recompile.is_pass()
    }

    /// GED 0 from an output whose function parsed without error recovery.
    pub fn strict_perfect(&self) -> bool {
        self.status().strict.is_pass()
    }

    /// GED 0 on both CFG families.
    pub fn cfg_agreement(&self) -> bool {
        let s = self.status();
        s.ged.is_pass() && s.joern_ged.is_pass()
    }

    /// Perfect on every metric that applies to the row: both CFG families,
    /// types unless the DWARF gives nothing to check (`NotApplicable`), and
    /// recompilation when it is part of the evaluation (`recompile_measured`:
    /// the table has recompile results). A metric that applies and was not
    /// measured is not a pass.
    pub fn intersection_perfect_in(&self, recompile_measured: bool) -> bool {
        let s = self.status();
        self.cfg_agreement()
            && matches!(s.types, MetricStatus::Pass | MetricStatus::NotApplicable)
            && if recompile_measured {
                s.recompile.is_pass()
            } else {
                s.recompile != MetricStatus::Fail
            }
    }

    /// [`Row::intersection_perfect_in`] for this row alone (recompilation
    /// required when the row has a recompile result).
    pub fn intersection_perfect(&self) -> bool {
        self.intersection_perfect_in(self.recompile.is_some())
    }

    pub fn types_perfect(&self) -> bool {
        self.status().types.is_pass()
    }
}

/// Parse one native result row.
pub fn parse_row(line: &str) -> Result<Row> {
    let row: Row = serde_json::from_str(line)?;
    anyhow::ensure!(!row.scorer.is_empty(), "missing scorer identity");
    if let Some(v) = row.row_schema {
        anyhow::ensure!(
            v <= ROW_SCHEMA,
            "row schema {v} is newer than this reader ({ROW_SCHEMA})"
        );
        anyhow::ensure!(
            v == 0 || row.status.is_some(),
            "row schema {v} without a status"
        );
        anyhow::ensure!(
            v < 2 || row.function_id.is_some(),
            "row schema {v} without a function_id"
        );
    }
    if let Some(status) = row.status {
        anyhow::ensure!(
            status == Statuses::derive(&row),
            "stored metric status disagrees with row evidence"
        );
    }
    Ok(row)
}

pub fn open_lines(path: &Path) -> Result<Box<dyn BufRead>> {
    let f = File::open(path).with_context(|| format!("open {}", path.display()))?;
    if path.extension().is_some_and(|e| e == "gz") {
        Ok(Box::new(BufReader::with_capacity(
            1 << 20,
            GzDecoder::new(f),
        )))
    } else {
        Ok(Box::new(BufReader::with_capacity(1 << 20, f)))
    }
}

/// Row files under a dataset or run tree, in sorted order.
///
/// Dataset tree: `results/rows/*.jsonl[.gz]`.
/// Run tree: every `rows.jsonl` / `rows.jsonl.gz` below the root.
pub fn row_files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    walk_sorted(root, &mut |p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let under_rows = p
            .parent()
            .and_then(|d| d.file_name())
            .is_some_and(|d| d == "rows");
        if name == "rows.jsonl"
            || name == "rows.jsonl.gz"
            || (under_rows && (name.ends_with(".jsonl") || name.ends_with(".jsonl.gz")))
        {
            out.push(p.to_path_buf());
        }
    })?;
    Ok(out)
}

pub fn walk_sorted(dir: &Path, f: &mut dyn FnMut(&Path)) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .with_context(|| format!("read_dir {}", dir.display()))?
        .collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let ft = e.file_type()?;
        if ft.is_dir() {
            if !e.file_name().to_string_lossy().starts_with('.') {
                walk_sorted(&p, f)?;
            }
        } else if ft.is_file() {
            f(&p);
        }
    }
    Ok(())
}

fn is_recompile_file(p: &Path) -> bool {
    p.to_string_lossy().ends_with(".recompile.jsonl")
}

/// Call `f` for every row under `root` (recompile side files are not rows).
pub fn for_each_row(root: &Path, mut f: impl FnMut(Row)) -> Result<()> {
    for path in row_files(root)?
        .into_iter()
        .filter(|p| !is_recompile_file(p))
    {
        for (i, line) in open_lines(&path)?.lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let row = parse_row(&line).with_context(|| format!("{}:{}", path.display(), i + 1))?;
            f(row);
        }
    }
    Ok(())
}

/// All rows grouped by key, then tool.
pub type Table = BTreeMap<RowKey, BTreeMap<String, Row>>;

/// A line of `<tool>.recompile.jsonl`: which row, what measured it, and its
/// recompilation score or why there is none.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecompileLine {
    #[serde(flatten)]
    pub key: RowKey,
    pub tool: String,
    /// sha256 of the output text that was recompiled (the row's `code_sha256`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_sha256: Option<String>,
    /// The metric's definition (`recompile::recompile_id`): the scorer id and
    /// the recompile files' hash. Required: `load_table` refuses a line
    /// without one, lines of two ids, and an id of another scorer than the rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recompile_id: Option<String>,
    /// The compiler and disassembler of the row's build (`recompile::identify`);
    /// one per build (arch, compiler) in a table. Required on a measured line;
    /// None when no toolchain could rebuild the build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchain: Option<String>,
    /// Why the row was not measured: no toolchain can rebuild its build, or the
    /// truth has nothing to compare with (`dataset::NO_HIGH_PC`). The row's
    /// recompile status stays `not_measured`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_measured: Option<String>,
    /// Whose gap a not-measured line is ([`NotMeasuredClass`]); present
    /// exactly when `not_measured` is. Publication reads this, never the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_measured_class: Option<NotMeasuredClass>,
    /// The score, on a measured line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recompile: Option<crate::recompile::RecompileScore>,
}

/// Why a recompile line has no score, by whose gap it is (owner decision
/// 2026-12-03). Both leave the row's recompile status `not_measured`; they
/// differ in what may be published (`ci/leaderboard_gate.py`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotMeasuredClass {
    /// The run did not cover the row: no toolchain it had rebuilds the row's
    /// build (an unsupported compiler or architecture, a local `--toolchain`
    /// run). Another run would measure it; never published.
    Coverage,
    /// The target itself has nothing to compare with (no `high_pc` in its
    /// DWARF): the same for every tool and every run, published as such.
    TruthGap,
}

/// The scorer a recompile id was made with: `<scorer>.recompile+<hash>`.
fn recompile_scorer(id: &str) -> Option<&str> {
    id.rsplit_once(".recompile+").map(|(s, _)| s)
}

/// Rows grouped by key and tool, with `*.recompile.jsonl` scores attached.
/// All rows under `root`. Refuses a table that mixes scorers (numbers from
/// different metric definitions are not comparable) and a (row, tool) that
/// occurs twice with different content (two runs of one tool collected
/// together); an identical duplicate is kept once.
pub fn load_table(root: &Path) -> Result<Table> {
    Ok(load_table_and_clones(root)?.0)
}

/// Whether a row is a compiler clone's (`dataset::COMPILER_CLONE`): the code
/// at its entry is not the source function, for every tool.
pub fn is_compiler_clone(r: &Row) -> bool {
    r.tags.iter().any(|t| t == crate::dataset::COMPILER_CLONE)
}

/// [`load_table`], and the functions it leaves out: those whose rows are
/// compiler clones (owner decision 2026-12-03). A clone is in no metric for
/// any tool: not in the table, so in no denominator (`report`), and no
/// recompile side file attaches to it. The rows still exist, are counted
/// here and are what the publication gate checks for completeness.
pub fn load_table_and_clones(root: &Path) -> Result<(Table, std::collections::BTreeSet<RowKey>)> {
    let mut t = Table::new();
    let mut scorers = std::collections::BTreeSet::new();
    let mut conflicts = Vec::new();
    for_each_row(root, |r| {
        scorers.insert(r.scorer.clone());
        let slot = t.entry(r.key.clone()).or_default();
        match slot.get(&r.tool) {
            Some(old) if *old != r => conflicts.push(format!("{} {:?}", r.tool, r.key)),
            Some(_) => {}
            None => {
                slot.insert(r.tool.clone(), r);
            }
        }
    })?;
    if scorers.len() > 1 {
        anyhow::bail!("rows from different scorers: {scorers:?}");
    }
    // one language per table: its graph definition is its own, and a number
    // averaged over two languages is a number about neither
    let languages: std::collections::BTreeSet<&str> = t
        .values()
        .flat_map(|per| per.values())
        .map(|r| r.language.as_str())
        .collect();
    if languages.len() > 1 {
        anyhow::bail!("rows from different languages: {languages:?}");
    }
    // one function has one identity whoever scored it, and one identity is
    // one function: two names for it would count it twice
    let mut claimed: BTreeMap<String, &RowKey> = BTreeMap::new();
    for (k, per) in &t {
        let mut seen = per.values().filter_map(|r| r.function_id.as_ref());
        let Some(first) = seen.next() else { continue };
        if seen.any(|i| i != first) {
            conflicts.push(format!("identity of {k:?}"));
        }
        if let Some(id) = first.key() {
            if let Some(other) = claimed.insert(id, k) {
                if other != k {
                    conflicts.push(format!("identity shared by {other:?} and {k:?}"));
                }
            }
        }
    }
    // the source graph is ground truth: every tool's row of a function must
    // carry the same one
    for (k, per) in &t {
        let mut seen = per.values().filter_map(|r| r.source_graph);
        if let Some(first) = seen.next() {
            if seen.any(|g| g != first) {
                conflicts.push(format!("source graph of {k:?}"));
            }
        }
        let mut seen = per.values().filter_map(|r| r.text.map(|t| t.truth()));
        if let Some(first) = seen.next() {
            if seen.any(|g| g != first) {
                conflicts.push(format!("source text counts of {k:?}"));
            }
        }
    }
    if !conflicts.is_empty() {
        anyhow::bail!(
            "{} rows occur twice with different content, e.g. {}",
            conflicts.len(),
            conflicts[0]
        );
    }
    // a compiler clone is one for every tool's row of the function (the same
    // truth); it leaves the table before recompile scores are attached
    let mut clones = std::collections::BTreeSet::new();
    for (k, per) in &t {
        let n = per.values().filter(|r| is_compiler_clone(r)).count();
        if n == per.len() {
            clones.insert(k.clone());
        } else if n > 0 {
            conflicts.push(format!("{k:?}"));
        }
    }
    if !conflicts.is_empty() {
        anyhow::bail!(
            "{} functions are a compiler clone in some tools' rows only, e.g. {}",
            conflicts.len(),
            conflicts[0]
        );
    }
    t.retain(|k, _| !clones.contains(k));
    let mut stale = Vec::new();
    // one recompile definition per table, and one toolchain per build: a
    // number from another definition or compiler is a number of another metric
    let mut ids = std::collections::BTreeSet::new();
    let mut toolchains: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    for path in row_files(root)?
        .into_iter()
        .filter(|p| is_recompile_file(p))
    {
        for (i, line) in open_lines(&path)?.lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let at = || format!("{}:{}", path.display(), i + 1);
            let l: RecompileLine = serde_json::from_str(&line).with_context(at)?;
            let Some(id) = &l.recompile_id else {
                bail!(
                    "{}: a recompile line without a recompile id, from before results were \
                     bound to the metric's definition; run `freshbench recompile` again",
                    at()
                );
            };
            ids.insert(id.clone());
            anyhow::ensure!(
                l.recompile.is_some() != l.not_measured.is_some()
                    && l.not_measured.is_some() == l.not_measured_class.is_some()
                    && (l.recompile.is_none() || l.toolchain.is_some()),
                "{}: a recompile line has a score and a toolchain, or a reason it was not measured",
                at()
            );
            let build = (l.key.arch.clone(), l.key.compiler.clone());
            match toolchains.get(&build) {
                Some(old) if *old != l.toolchain => bail!(
                    "recompile lines of two toolchains for the {} {} build: {:?} and {:?}",
                    build.0,
                    build.1,
                    old,
                    l.toolchain
                ),
                Some(_) => {}
                None => {
                    toolchains.insert(build, l.toolchain.clone());
                }
            }
            let Some(score) = l.recompile else {
                // not measured: the row keeps no recompile score
                continue;
            };
            let Some(r) = t.get_mut(&l.key).and_then(|m| m.get_mut(&l.tool)) else {
                continue;
            };
            // a recompile score belongs to one output text: an older side file
            // must not attach to a newer decompilation of the same row
            if l.code_sha256.is_some() && l.code_sha256 != r.code_sha256 {
                stale.push(format!("{} {}", l.tool, l.key));
                continue;
            }
            match &r.recompile {
                Some(old) if *old != score => {
                    anyhow::bail!(
                        "two recompile scores for {} {} ({})",
                        l.tool,
                        l.key,
                        path.display()
                    )
                }
                _ => r.recompile = Some(score),
            }
            // the scorer wrote `not_measured`: the side file measured it
            if r.status.is_some() {
                r.status = Some(Statuses::derive(r));
            }
        }
    }
    if ids.len() > 1 {
        bail!("recompile lines of different recompile definitions: {ids:?}");
    }
    // the recompile definition holds the scorer that found the function in
    // the output; the rows must be that scorer's
    if let (Some(id), Some(scorer)) = (ids.first(), scorers.first()) {
        let rows_core = scorer.split(' ').next().unwrap_or_default();
        if recompile_scorer(id) != Some(rows_core) {
            bail!("recompile lines of {id} beside rows of the scorer {scorer}");
        }
    }
    if !stale.is_empty() {
        anyhow::bail!(
            "{} recompile scores are for another output than the row's, e.g. {}",
            stale.len(),
            stale[0]
        );
    }
    Ok((t, clones))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_names_roundtrip() {
        assert_eq!(
            build_name("x86_64", "gcc", "O2-noinline"),
            "gcc-O2-noinline"
        );
        assert_eq!(build_name("aarch64", "clang", "Os"), "aarch64-clang-Os");
        assert_eq!(
            split_build("gcc-O2-noinline").unwrap(),
            ("x86_64".into(), "gcc".into(), "O2-noinline".into())
        );
        assert_eq!(
            split_build("armv7-gcc-O0").unwrap(),
            ("armv7".into(), "gcc".into(), "O0".into())
        );
        assert!(split_build("O2").is_err());
        assert!(split_build("aarch64-O2").is_err());
    }

    #[test]
    fn a_c_row_has_no_language_key_and_a_cpp_row_does() {
        let c = native_row();
        assert!(c.language.is_c());
        assert!(!serde_json::to_string(&c).unwrap().contains("language"));
        let mut json = serde_json::to_value(&c).unwrap();
        json["language"] = "cpp".into();
        let cpp = parse_row(&json.to_string()).unwrap();
        assert_eq!(cpp.language, crate::language::Language::Cpp);
        assert!(serde_json::to_string(&cpp)
            .unwrap()
            .contains("\"language\":\"cpp\""));
    }

    /// Real rows read and written back are the same bytes (RFC 8.4, schema):
    /// the `language` field does not appear on a C row. Runs when
    /// `FRESHBENCH_ROWS_DIR` names a directory of `*.jsonl` row files (the
    /// sample set's published rows); skipped otherwise, since the rows are
    /// not in this repository.
    #[test]
    fn real_rows_roundtrip_byte_for_byte() {
        let Some(dir) = std::env::var_os("FRESHBENCH_ROWS_DIR") else {
            return;
        };
        let (mut n, mut checked) = (0, std::collections::BTreeSet::new());
        for f in row_files(Path::new(&dir)).unwrap() {
            if is_recompile_file(&f) {
                continue;
            }
            for line in open_lines(&f).unwrap().lines() {
                let line = line.unwrap();
                if line.trim().is_empty() {
                    continue;
                }
                // rows from a scorer before `return_truth` (types) are written
                // back with the field, so they cannot round-trip: not this test's
                if line.contains("\"types\":{") && !line.contains("return_truth") {
                    continue;
                }
                let row = parse_row(&line).unwrap();
                assert!(row.language.is_c());
                let back = serde_json::to_string(&row).unwrap();
                if back != line {
                    let i = back
                        .bytes()
                        .zip(line.bytes())
                        .take_while(|(a, b)| a == b)
                        .count();
                    panic!(
                        "{}: row differs at byte {i}: wrote ...{} but read ...{}",
                        f.display(),
                        &back[i.saturating_sub(40)..(i + 60).min(back.len())],
                        &line[i.saturating_sub(40)..(i + 60).min(line.len())]
                    );
                }
                checked.insert(row.tool);
                n += 1;
            }
        }
        assert!(n > 0, "no rows under {}", Path::new(&dir).display());
        eprintln!(
            "{n} real rows of {} tools round-trip byte for byte",
            checked.len()
        );
    }

    #[test]
    fn a_table_of_two_languages_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let c = native_row();
        let mut cpp = native_row();
        cpp.key.function = "g".into();
        cpp.language = crate::language::Language::Cpp;
        let lines = [&c, &cpp]
            .iter()
            .map(|r| serde_json::to_string(r).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(dir.path().join("rows.jsonl"), lines + "\n").unwrap();
        let err = load_table(dir.path()).unwrap_err().to_string();
        assert!(err.contains("different languages"), "{err}");
    }

    fn native_row() -> Row {
        parse_row(r#"{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"f","tool":"t","outcome":"scored","scorer":"s","ged":{"value":1.0,"exact":true}}"#).unwrap()
    }

    #[test]
    fn native_rows_roundtrip_and_reject_missing_outcome() {
        let r = native_row();
        assert_eq!(parse_row(&serde_json::to_string(&r).unwrap()).unwrap(), r);
        let mut json = serde_json::to_value(&r).unwrap();
        json.as_object_mut().unwrap().remove("outcome");
        assert!(parse_row(&json.to_string()).is_err());
    }

    #[test]
    fn display_is_the_row_id() {
        let k = RowKey {
            project: "p".into(),
            arch: "i686".into(),
            compiler: "gcc".into(),
            config: "O0".into(),
            binary: "b".into(),
            function: "f".into(),
        };
        assert_eq!(k.to_string(), "p/i686-gcc-O0/b/f");
    }

    #[test]
    fn load_table_refuses_mixed_runs() {
        let line = |tool: &str, ged: f64, scorer: &str| {
            let mut r = native_row();
            r.tool = tool.into();
            r.ged.as_mut().unwrap().value = ged;
            r.scorer = scorer.into();
            serde_json::to_string(&r).unwrap() + "\n"
        };
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        // the same row twice (one tool's artifact collected twice): kept once
        std::fs::write(rows.join("a.jsonl"), line("t", 1.0, "s1")).unwrap();
        std::fs::write(rows.join("b.jsonl"), line("t", 1.0, "s1")).unwrap();
        assert_eq!(load_table(d.path()).unwrap().len(), 1);
        // a different result for the same row: two runs mixed
        std::fs::write(rows.join("b.jsonl"), line("t", 2.0, "s1")).unwrap();
        assert!(format!("{:#}", load_table(d.path()).unwrap_err()).contains("twice"));
        // another tool scored by another scorer version
        std::fs::write(rows.join("b.jsonl"), line("u", 2.0, "s2")).unwrap();
        assert!(format!("{:#}", load_table(d.path()).unwrap_err()).contains("scorers"));
    }

    /// #43: rows of every schema load together; one name never carries two
    /// identities and one identity never two names.
    #[test]
    fn load_table_joins_old_and_new_rows_and_refuses_identity_conflicts() {
        use crate::identity::FunctionIdentity;
        let id = |entry: u64, die: u64| FunctionIdentity {
            binary_sha256: "ab".into(),
            entry,
            die_offset: Some(die),
            cu_offset: Some(0),
        };
        let line = |tool: &str, function: &str, identity: Option<FunctionIdentity>| {
            let mut r = native_row();
            r.tool = tool.into();
            r.key.function = function.into();
            if identity.is_some() {
                r.function_id = identity;
                r.finalize_status();
            }
            serde_json::to_string(&r).unwrap() + "\n"
        };
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        let write = |a: String, b: String| {
            std::fs::write(rows.join("a.jsonl"), a).unwrap();
            std::fs::write(rows.join("b.jsonl"), b).unwrap();
        };
        // a row from before schema 2 and one with an identity join by name
        write(line("t", "f", None), line("u", "f", Some(id(0x10, 0x30))));
        let t = load_table(d.path()).unwrap();
        assert_eq!(t.len(), 1);
        assert_eq!(t.values().next().unwrap().len(), 2);
        // two tools, two identities for one name
        write(
            line("t", "f", Some(id(0x10, 0x30))),
            line("u", "f", Some(id(0x10, 0x60))),
        );
        assert!(format!("{:#}", load_table(d.path()).unwrap_err()).contains("identity of"));
        // one identity under two names would count a function twice
        write(
            line("t", "f", Some(id(0x10, 0x30))),
            line("t", "g", Some(id(0x10, 0x30))),
        );
        assert!(format!("{:#}", load_table(d.path()).unwrap_err()).contains("identity shared"));
        // two DIEs at one address are two functions
        write(
            line("t", "f", Some(id(0x10, 0x30))),
            line("t", "g", Some(id(0x10, 0x60))),
        );
        assert_eq!(load_table(d.path()).unwrap().len(), 2);
    }

    /// Owner decision 2026-12-03: a compiler clone is in no metric for any
    /// tool. Its rows leave the table (so every denominator of the report),
    /// are counted as clones, and take no recompile score from a side file;
    /// a function that is a clone for some tools only is refused.
    #[test]
    fn compiler_clone_rows_leave_the_table_and_every_metric() {
        let scored = |tool: &str| {
            let mut r = native_row();
            r.tool = tool.into();
            r
        };
        let clone = |tool: &str| {
            let mut r = native_row();
            r.tool = tool.into();
            r.key.function = "g".into();
            r.outcome = Outcome::Unscored;
            r.ged = None;
            r.tags = vec![crate::dataset::COMPILER_CLONE.into()];
            r.code_sha256 = Some("c".into());
            r
        };
        let side = |r: &Row| {
            serde_json::to_string(&RecompileLine {
                key: r.key.clone(),
                tool: r.tool.clone(),
                code_sha256: r.code_sha256.clone(),
                recompile_id: Some(RID.into()),
                toolchain: Some(TC.into()),
                not_measured: None,
                not_measured_class: None,
                recompile: Some(rscore(true)),
            })
            .unwrap()
                + "\n"
        };
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        let mut text = String::new();
        let mut sides = String::new();
        for tool in ["t", "u"] {
            for r in [scored(tool), clone(tool)] {
                text += &(serde_json::to_string(&r).unwrap() + "\n");
                sides += &side(&r);
            }
        }
        std::fs::write(rows.join("all.jsonl"), &text).unwrap();
        std::fs::write(rows.join("all.recompile.jsonl"), &sides).unwrap();
        let (t, clones) = load_table_and_clones(d.path()).unwrap();
        let g = clone("t").key;
        assert_eq!(clones, std::collections::BTreeSet::from([g.clone()]));
        assert_eq!(
            t.keys().map(|k| k.function.as_str()).collect::<Vec<_>>(),
            ["f"]
        );
        assert_eq!(load_table(d.path()).unwrap(), t);
        // the report's denominators: one row per tool, not two
        let s = crate::report::summarize(&t, 10);
        assert_eq!(
            (s.rows, s.overall["t"].rows, s.overall["u"].rows),
            (1, 1, 1)
        );
        // the corpus's targets complete the table, clones aside
        let target = |k: &RowKey| crate::dataset::Target {
            key: k.clone(),
            address: Some(0x10),
            source_path: String::new(),
            source: String::new(),
            binary_path: None,
            flags: String::new(),
            binary_sha256: String::new(),
            truth_die: None,
            language: Default::default(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let mut h = RowKey {
            function: "h".into(),
            ..g.clone()
        };
        let mut t2 = t.clone();
        let added = crate::report::add_corpus_targets(
            &mut t2,
            &[target(&g), target(&h)],
            &[g.clone()].into(),
        );
        assert_eq!(added, 1);
        assert!(t2.contains_key(&h) && !t2.contains_key(&g));
        // a clone for one tool only is a contradiction in the truth
        h.function = "f".into();
        let mut odd = scored("u");
        odd.tags = vec![crate::dataset::COMPILER_CLONE.into()];
        std::fs::write(
            rows.join("all.jsonl"),
            serde_json::to_string(&scored("t")).unwrap()
                + "\n"
                + &serde_json::to_string(&odd).unwrap()
                + "\n",
        )
        .unwrap();
        std::fs::remove_file(rows.join("all.recompile.jsonl")).unwrap();
        let e = format!("{:#}", load_table(d.path()).unwrap_err());
        assert!(e.contains("compiler clone in some tools' rows only"), "{e}");
    }

    /// A clone row's recompile status is not measured even with a score on
    /// it, so it can make no row union-perfect.
    #[test]
    fn a_compiler_clone_has_no_recompile_status() {
        let mut r = native_row();
        r.outcome = Outcome::Unscored;
        r.ged = None;
        r.tags = vec![crate::dataset::COMPILER_CLONE.into()];
        r.recompile = Some(crate::recompile::RecompileScore {
            compiles: true,
            exact: true,
            ..Default::default()
        });
        let st = r.status();
        assert_eq!(st.recompile, MetricStatus::NotMeasured);
        assert_eq!(st.ged, MetricStatus::NotMeasured);
        assert!(!r.union_perfect());
    }

    /// A recompile side file from an older decompilation of the same row is refused.
    #[test]
    fn stale_recompile_scores_are_refused() {
        let mut r = native_row();
        r.code_sha256 = Some("new".into());
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        std::fs::write(
            rows.join("t.jsonl"),
            serde_json::to_string(&r).unwrap() + "\n",
        )
        .unwrap();
        let side = |sha: &str, exact: bool| {
            serde_json::to_string(&RecompileLine {
                key: r.key.clone(),
                tool: "t".into(),
                code_sha256: Some(sha.into()),
                recompile_id: Some(RID.into()),
                toolchain: Some(TC.into()),
                not_measured: None,
                not_measured_class: None,
                recompile: Some(crate::recompile::RecompileScore {
                    compiles: true,
                    exact,
                    ..Default::default()
                }),
            })
            .unwrap()
                + "\n"
        };
        std::fs::write(rows.join("t.recompile.jsonl"), side("new", true)).unwrap();
        let t = load_table(d.path()).unwrap();
        assert!(t[&r.key]["t"].recompile.as_ref().unwrap().exact);
        assert!(t[&r.key]["t"].union_perfect() && !t[&r.key]["t"].intersection_perfect());
        // scored for another output text
        std::fs::write(rows.join("t.recompile.jsonl"), side("old", true)).unwrap();
        assert!(format!("{:#}", load_table(d.path()).unwrap_err()).contains("another output"));
        // two different scores for the same output
        std::fs::write(rows.join("t.recompile.jsonl"), side("new", true)).unwrap();
        std::fs::write(rows.join("u.recompile.jsonl"), side("new", false)).unwrap();
        assert!(format!("{:#}", load_table(d.path()).unwrap_err()).contains("two recompile"));
    }

    /// #25: the source graph is ground truth; two rows of one function that
    /// disagree on it are refused like conflicting duplicates.
    #[test]
    fn rows_that_disagree_on_the_source_text_counts_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let line = |tool: &str, strings: u32| {
            format!(
                r#"{{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"f","tool":"{tool}","outcome":"no_output","scorer":"s","text":{{"constants":{{"truth":1,"output":0,"matched":0}},"strings":{{"truth":{strings},"output":0,"matched":0}},"calls":{{"truth":0,"output":0,"matched":0}},"call_args":{{"truth":0,"output":0,"matched":0}},"members":{{"truth":0,"output":0,"matched":0}}}}}}"#
            )
        };
        let rows = dir.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        std::fs::write(rows.join("a.jsonl"), line("a", 2) + "\n").unwrap();
        std::fs::write(rows.join("b.jsonl"), line("b", 2) + "\n").unwrap();
        let t = load_table(dir.path()).unwrap();
        let per = t.values().next().unwrap();
        assert_eq!(text_truth_of(per).map(|x| x.strings.truth), Some(2));
        std::fs::write(rows.join("b.jsonl"), line("b", 3) + "\n").unwrap();
        let e = format!("{:#}", load_table(dir.path()).unwrap_err());
        assert!(e.contains("source text counts"), "{e}");
    }

    #[test]
    fn rows_that_disagree_on_the_source_graph_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        let line = |tool: &str, nodes: u32| {
            format!(
                r#"{{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"f","tool":"{tool}","outcome":"no_output","scorer":"s","source_graph":{{"nodes":{nodes},"edges":3}}}}"#
            )
        };
        std::fs::write(rows.join("a.jsonl"), line("a", 4) + "\n").unwrap();
        std::fs::write(rows.join("b.jsonl"), line("b", 4) + "\n").unwrap();
        let t = load_table(d.path()).unwrap();
        let per = t.values().next().unwrap();
        assert_eq!(source_graph_of(per).map(|g| g.nodes), Some(4));
        std::fs::write(rows.join("b.jsonl"), line("b", 5) + "\n").unwrap();
        let e = format!("{:#}", load_table(d.path()).unwrap_err());
        assert!(e.contains("source graph"), "{e}");
    }

    // ---- metric statuses ----

    use MetricStatus::*;

    fn ged(value: f64, exact: bool, lb: Option<f64>) -> GedScore {
        GedScore {
            value,
            exact,
            lower_bound: lb,
            ..Default::default()
        }
    }

    fn bare(outcome: Outcome, tags: &[&str]) -> Row {
        let mut r = native_row();
        r.outcome = outcome;
        r.ged = None;
        r.tags = tags.iter().map(|t| t.to_string()).collect();
        r
    }

    fn tscore(perfect: bool) -> crate::types::TypeScore {
        crate::types::TypeScore {
            perfect,
            ..Default::default()
        }
    }

    fn rscore(exact: bool) -> crate::recompile::RecompileScore {
        crate::recompile::RecompileScore {
            compiles: true,
            exact,
            ..Default::default()
        }
    }

    fn all_of(s: Statuses) -> Vec<MetricStatus> {
        vec![s.ged, s.joern_ged, s.types, s.strict]
    }

    /// Every way a row goes unscored, and whose failure it is.
    #[test]
    fn unscored_rows_map_to_the_status_of_whoever_failed() {
        let cases: [(Outcome, &[&str], MetricStatus); 10] = [
            // FreshBench's own
            (
                Outcome::Unscored,
                &["no_instruction_index"],
                InfrastructureError,
            ),
            (Outcome::Unscored, &["scorer_panic"], InfrastructureError),
            // the CI job ran out of time: never charged to the tool
            (Outcome::Unscored, &["job_deadline"], InfrastructureError),
            // a truth gap, the same for every tool
            (Outcome::Unscored, &["source_missing"], NotMeasured),
            // the tool's
            (Outcome::Unscored, &["no_line_mappings"], Fail),
            (Outcome::Unscored, &["output_unparsable"], Fail),
            (Outcome::Unscored, &["output_has_no_function"], Fail),
            (Outcome::NoOutput, &[], Fail),
            (Outcome::Abstain, &[], Fail),
            // a reason this reader does not know
            (Outcome::Unscored, &["something_new"], Unknown),
        ];
        for (outcome, tags, want) in cases {
            let s = bare(outcome, tags).status();
            for m in all_of(s) {
                assert_eq!(m, want, "{outcome:?} {tags:?}");
            }
            assert!(!bare(outcome, tags).union_perfect());
            assert!(!bare(outcome, tags).intersection_perfect());
        }
        // the failures a tool can have (`failure`) are no_output rows
        for f in ["no_record", "tool_error", "timeout", "crash", "empty"] {
            let mut r = bare(Outcome::NoOutput, &[]);
            r.failure = Some(f.into());
            assert_eq!(r.status().ged, Fail, "{f}");
        }
        // no recompile result on an unscored row: the same class
        assert_eq!(
            bare(Outcome::Unscored, &["scorer_panic"])
                .status()
                .recompile,
            InfrastructureError
        );
        // a recompile result is a result whatever the row
        let mut r = bare(Outcome::NoOutput, &[]);
        r.recompile = Some(rscore(true));
        assert_eq!(r.status().recompile, Pass);
    }

    #[test]
    fn ged_status_follows_exactness_and_the_lower_bound() {
        let mut r = native_row();
        for (g, want) in [
            (ged(0.0, true, Some(0.0)), Pass),
            (ged(3.0, true, Some(3.0)), Fail),
            // not exact, but the lower bound proves the distance is above 0
            (ged(5.0, false, Some(2.0)), Fail),
            // not exact and the lower bound is 0: perfect is undecided
            (ged(5.0, false, Some(0.0)), Unknown),
            (ged(5.0, false, None), Unknown),
        ] {
            r.ged = Some(g.clone());
            assert_eq!(r.status().ged, want, "{g:?}");
            assert_eq!(r.status().strict, want, "strict follows it: {g:?}");
            // an undecided GED is never perfect
            assert_eq!(r.union_perfect(), want == Pass);
        }
        // parse recovery fails strict only
        r.ged = Some(ged(0.0, true, Some(0.0)));
        r.tags = vec![crate::dataset::PARSE_RECOVERED.into()];
        assert_eq!((r.status().ged, r.status().strict), (Pass, Fail));
        assert!(!r.strict_perfect());
    }

    #[test]
    fn joern_types_and_recompile_statuses() {
        let mut r = native_row();
        // scored, no Joern graph, source without one: nothing to compare
        assert_eq!(r.status().joern_ged, NotMeasured);
        // the source has one and the output does not: the tool's
        r.source_graph = Some(SourceGraph {
            nodes: 1,
            edges: 0,
            joern_nodes: Some(1),
            joern_edges: Some(0),
        });
        assert_eq!(r.status().joern_ged, Fail);
        r.joern_ged = Some(ged(0.0, true, Some(0.0)));
        assert_eq!(r.status().joern_ged, Pass);
        // types: DWARF decides applicability
        assert_eq!(r.status().types, NotApplicable);
        r.types = Some(tscore(false));
        assert_eq!(r.status().types, Fail);
        r.types = Some(tscore(true));
        assert_eq!(r.status().types, Pass);
        // recompile: not run on a scored row until a side file says so
        assert_eq!(r.status().recompile, NotMeasured);
        r.recompile = Some(rscore(false));
        assert_eq!(r.status().recompile, Fail);
        r.recompile = Some(rscore(true));
        assert_eq!(r.status().recompile, Pass);
    }

    /// The aggregates as they were computed from the fields before statuses
    /// existed.
    fn old_union(r: &Row) -> bool {
        r.scored_ged() == Some(0.0)
            || r.scored_joern_ged() == Some(0.0)
            || (r.outcome == Outcome::Scored && r.types.as_ref().is_some_and(|t| t.perfect))
            || r.recompile.as_ref().is_some_and(|x| x.exact)
    }
    fn old_cfg(r: &Row) -> bool {
        r.scored_ged() == Some(0.0) && r.scored_joern_ged() == Some(0.0)
    }
    fn old_strict(r: &Row) -> bool {
        r.scored_ged() == Some(0.0) && !r.tags.iter().any(|t| t == "parse_recovered")
    }
    fn old_intersection(r: &Row, measured: bool) -> bool {
        old_cfg(r)
            && r.types.as_ref().is_none_or(|t| t.perfect)
            && if measured {
                r.recompile.as_ref().is_some_and(|x| x.exact)
            } else {
                r.recompile.as_ref().is_none_or(|x| x.exact)
            }
    }

    /// Rows written before statuses existed (no `row_schema`, no `status`) and
    /// the same rows with the scorer's status give identical aggregates, and
    /// both equal the pre-status definitions, on every combination of fields.
    #[test]
    fn old_rows_and_new_rows_aggregate_identically() {
        let geds = [
            None,
            Some(ged(0.0, true, Some(0.0))),
            Some(ged(2.0, true, Some(2.0))),
            Some(ged(2.0, false, Some(0.0))),
            Some(ged(2.0, false, Some(1.0))),
        ];
        let outcomes = [
            Outcome::Scored,
            Outcome::NoOutput,
            Outcome::Unscored,
            Outcome::Abstain,
        ];
        let tagsets: [&[&str]; 5] = [
            &[],
            &["parse_recovered"],
            &["source_missing"],
            &["scorer_panic"],
            &["no_line_mappings"],
        ];
        let types = [None, Some(tscore(true)), Some(tscore(false))];
        let rcs = [None, Some(rscore(true)), Some(rscore(false))];
        let mut n = 0;
        for outcome in outcomes {
            for tags in tagsets {
                for g in &geds {
                    for jg in &geds {
                        for t in &types {
                            for rc in &rcs {
                                let mut old = native_row();
                                old.outcome = outcome;
                                old.tags = tags.iter().map(|t| t.to_string()).collect();
                                old.ged = g.clone();
                                old.joern_ged = jg.clone();
                                old.types = t.clone();
                                old.recompile = rc.clone();
                                // as the row reader would see it
                                let line = serde_json::to_string(&old).unwrap();
                                assert!(!line.contains("row_schema") && !line.contains("status"));
                                let old = parse_row(&line).unwrap();
                                let mut new = old.clone();
                                new.function_id =
                                    Some(crate::identity::FunctionIdentity::base("ab", 1));
                                new.finalize_status();
                                let new = parse_row(&serde_json::to_string(&new).unwrap()).unwrap();
                                assert_eq!(new.row_schema, Some(ROW_SCHEMA));
                                for r in [&old, &new] {
                                    assert_eq!(r.union_perfect(), old_union(&old));
                                    assert_eq!(r.cfg_agreement(), old_cfg(&old));
                                    assert_eq!(r.strict_perfect(), old_strict(&old));
                                    assert_eq!(
                                        r.types_perfect(),
                                        old.outcome == Outcome::Scored
                                            && old.types.as_ref().is_some_and(|t| t.perfect)
                                    );
                                    for m in [false, true] {
                                        assert_eq!(r.intersection_perfect_in(m), old_intersection(&old, m), "{outcome:?} {tags:?} {g:?} {jg:?} {t:?} {rc:?} measured={m}");
                                    }
                                }
                                assert_eq!(old.status(), new.status());
                                n += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(n, 4 * 5 * 25 * 9);
    }

    /// A metric that was not measured is no pass, in every aggregate.
    #[test]
    fn a_metric_that_was_not_measured_is_never_counted_as_passing() {
        let all_pass = Statuses {
            ged: Pass,
            joern_ged: Pass,
            types: Pass,
            recompile: Pass,
            strict: Pass,
        };
        let mut r = native_row();
        r.status = Some(all_pass);
        assert!(r.union_perfect() && r.intersection_perfect_in(true) && r.strict_perfect());
        for bad in [NotMeasured, InfrastructureError, Unknown, Fail] {
            // a missing type or recompile measurement is not a pass
            let mut s = all_pass;
            s.types = bad;
            r.status = Some(s);
            assert!(!r.intersection_perfect_in(true), "types {bad:?}");
            assert!(!r.intersection_perfect_in(false), "types {bad:?}");
            assert!(!r.types_perfect());
            let mut s = all_pass;
            s.recompile = bad;
            r.status = Some(s);
            assert!(!r.intersection_perfect_in(true), "recompile {bad:?}");
            // either CFG family
            let mut s = all_pass;
            s.ged = bad;
            r.status = Some(s);
            assert!(!r.cfg_agreement() && !r.intersection_perfect_in(true));
            let mut s = all_pass;
            s.joern_ged = bad;
            r.status = Some(s);
            assert!(!r.cfg_agreement() && !r.intersection_perfect_in(true));
            // nothing passes at all
            r.status = Some(Statuses {
                ged: bad,
                joern_ged: bad,
                types: bad,
                recompile: bad,
                strict: bad,
            });
            assert!(!r.union_perfect() && !r.strict_perfect());
        }
        // not applicable is not a failure, for types
        let mut s = all_pass;
        s.types = NotApplicable;
        r.status = Some(s);
        assert!(r.intersection_perfect_in(true));
    }

    #[test]
    fn row_schema_is_checked_and_a_status_serializes_by_name() {
        let mut r = native_row();
        r.function_id = Some(crate::identity::FunctionIdentity::base("ab", 1));
        r.finalize_status();
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["row_schema"], 2);
        assert_eq!(j["status"]["ged"], "fail");
        assert_eq!(j["status"]["types"], "not_applicable");
        assert_eq!(j["status"]["recompile"], "not_measured");
        // a newer schema than this reader knows is refused
        let mut newer = j.clone();
        newer["row_schema"] = 3.into();
        assert!(parse_row(&newer.to_string()).is_err());
        // a schema 2 row without its identity is refused
        let mut noid = j.clone();
        noid.as_object_mut().unwrap().remove("function_id");
        assert!(format!("{:#}", parse_row(&noid.to_string()).unwrap_err()).contains("function_id"));
        // a schema 1 row (status, no identity) is still read, and has none
        noid["row_schema"] = 1.into();
        assert_eq!(parse_row(&noid.to_string()).unwrap().function_id, None);
        // a versioned row without its status is refused
        let mut nostatus = j;
        nostatus.as_object_mut().unwrap().remove("status");
        assert!(parse_row(&nostatus.to_string()).is_err());
    }

    #[test]
    fn contradictory_stored_status_is_refused() {
        let mut r = native_row();
        r.outcome = Outcome::NoOutput;
        r.ged = None;
        r.finalize_status();
        let mut j = serde_json::to_value(&r).unwrap();
        j["row_schema"] = 1.into();
        assert!(parse_row(&j.to_string()).is_ok());
        j["status"]["ged"] = "pass".into();
        assert!(parse_row(&j.to_string()).is_err());
    }

    /// A side file measures recompilation: the stored status follows it.
    #[test]
    fn a_recompile_side_file_updates_the_stored_status() {
        let mut r = native_row();
        r.code_sha256 = Some("x".into());
        r.function_id = Some(crate::identity::FunctionIdentity::base("ab", 1));
        r.finalize_status();
        assert_eq!(r.status().recompile, NotMeasured);
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        std::fs::write(
            rows.join("t.jsonl"),
            serde_json::to_string(&r).unwrap() + "\n",
        )
        .unwrap();
        let line = serde_json::to_string(&RecompileLine {
            key: r.key.clone(),
            tool: "t".into(),
            code_sha256: Some("x".into()),
            recompile_id: Some(RID.into()),
            toolchain: Some(TC.into()),
            not_measured: None,
            not_measured_class: None,
            recompile: Some(rscore(true)),
        })
        .unwrap();
        std::fs::write(rows.join("t.recompile.jsonl"), line + "\n").unwrap();
        let t = load_table(d.path()).unwrap();
        assert_eq!(t[&r.key]["t"].status().recompile, Pass);
        assert_eq!(
            t[&r.key]["t"].status,
            Some(Statuses::derive(&t[&r.key]["t"]))
        );
    }

    /// A recompile id of `native_row`'s scorer ("s") and a toolchain.
    const RID: &str = "s.recompile+0123456789abcdef";
    const TC: &str =
        "fbcc-gcc: gcc (GCC) 16.2.0 target=x86_64-linux-gnu; objdump: LLVM version 23.1.6";

    /// A table of `native_row` (tool t, gcc) and one of its own recompile
    /// lines per side file.
    fn table_with(sides: &[(&str, serde_json::Value)]) -> Result<Table> {
        let mut r = native_row();
        r.code_sha256 = Some("x".into());
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        std::fs::write(
            rows.join("t.jsonl"),
            serde_json::to_string(&r).unwrap() + "\n",
        )
        .unwrap();
        for (name, v) in sides {
            std::fs::write(rows.join(name), v.to_string() + "\n").unwrap();
        }
        load_table(d.path())
    }

    fn side(f: impl FnOnce(&mut RecompileLine)) -> serde_json::Value {
        let mut l = RecompileLine {
            key: native_row().key,
            tool: "t".into(),
            code_sha256: Some("x".into()),
            recompile_id: Some(RID.into()),
            toolchain: Some(TC.into()),
            not_measured: None,
            not_measured_class: None,
            recompile: Some(rscore(true)),
        };
        f(&mut l);
        serde_json::to_value(&l).unwrap()
    }

    /// DecBench #69/#127 (results of an older metric definition, or of another
    /// compiler, stayed in the table): a recompile result is a result of one
    /// definition and one compiler. A line without the id, lines of two definitions, a
    /// definition of another scorer than the rows' and two compilers for one
    /// build are refused; before, any line whose hash matched was attached.
    #[test]
    fn recompile_lines_of_two_definitions_or_toolchains_are_refused() {
        let ok = table_with(&[("t.recompile.jsonl", side(|_| {}))]).unwrap();
        assert_eq!(ok.values().next().unwrap()["t"].status().recompile, Pass);
        let err =
            |sides: &[(&str, serde_json::Value)]| format!("{:#}", table_with(sides).unwrap_err());
        let mut old = side(|_| {});
        old.as_object_mut().unwrap().remove("recompile_id");
        old.as_object_mut().unwrap().remove("toolchain");
        assert!(err(&[("t.recompile.jsonl", old)]).contains("without a recompile id"));
        // two definitions, in two side files of one table
        let other = side(|l| l.recompile_id = Some("s.recompile+fedcba9876543210".into()));
        assert!(err(&[
            ("t.recompile.jsonl", side(|_| {})),
            ("u.recompile.jsonl", other)
        ])
        .contains("different recompile definitions"));
        // the definition of another scorer
        let foreign = side(|l| l.recompile_id = Some("s2.recompile+0123456789abcdef".into()));
        assert!(err(&[("t.recompile.jsonl", foreign)]).contains("beside rows of the scorer"));
        // two compilers for the gcc build
        let clang = side(|l| {
            l.toolchain = Some("clang --target=x86_64-linux-gnu: clang version 22".into())
        });
        assert!(err(&[
            ("t.recompile.jsonl", side(|_| {})),
            ("u.recompile.jsonl", clang)
        ])
        .contains("two toolchains"));
        // a line is a score or a reason it was not measured, never both
        let both = side(|l| {
            l.not_measured = Some("no toolchain".into());
            l.not_measured_class = Some(NotMeasuredClass::Coverage);
        });
        assert!(err(&[("t.recompile.jsonl", both)]).contains("has a score and a toolchain"));
        // a reason without its class (or a class without a reason) is refused:
        // publication reads the class
        let unclassed = side(|l| {
            l.recompile = None;
            l.not_measured = Some(crate::dataset::NO_HIGH_PC.into());
        });
        assert!(err(&[("t.recompile.jsonl", unclassed)]).contains("has a score and a toolchain"));
        // a measured line must say what measured it
        let anonymous = side(|l| l.toolchain = None);
        assert!(err(&[("t.recompile.jsonl", anonymous)]).contains("has a score and a toolchain"));
    }

    /// Owner decision 2026-12-03: a truth gap (no `high_pc`) is a line that
    /// names its build's toolchain and says why it was not measured; it is
    /// accepted, and the row's recompile status is `not_measured`.
    #[test]
    fn a_truth_gap_line_keeps_its_toolchain_and_is_not_measured() {
        let gap = side(|l| {
            l.recompile = None;
            l.not_measured = Some(crate::dataset::NO_HIGH_PC.into());
            l.not_measured_class = Some(NotMeasuredClass::TruthGap);
        });
        let t = table_with(&[("t.recompile.jsonl", gap)]).unwrap();
        let r = &t.values().next().unwrap()["t"];
        assert_eq!(
            (r.recompile.as_ref(), r.status().recompile),
            (None, NotMeasured)
        );
    }

    /// DecBench #70: a row the toolchain cannot rebuild is not measured, with
    /// the reason in the side file, and is never a pass or a fail; such a
    /// line and a measured one for the same build are two toolchains.
    #[test]
    fn a_row_the_toolchain_cannot_rebuild_is_not_measured() {
        let abstain = side(|l| {
            l.toolchain = None;
            l.recompile = None;
            l.not_measured =
                Some("a local LLVM toolchain rebuilds x86_64 clang builds only".into());
            l.not_measured_class = Some(NotMeasuredClass::Coverage);
        });
        let t = table_with(&[("t.recompile.jsonl", abstain.clone())]).unwrap();
        let r = &t.values().next().unwrap()["t"];
        assert_eq!(r.recompile, None);
        assert_eq!(r.status().recompile, NotMeasured);
        let err = format!(
            "{:#}",
            table_with(&[
                ("t.recompile.jsonl", abstain),
                ("u.recompile.jsonl", side(|_| {}))
            ])
            .unwrap_err()
        );
        assert!(err.contains("two toolchains"), "{err}");
    }
}
