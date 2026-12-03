//! R5, robustness and cost: the RE-tool-tracks track that needs no truth
//! (`docs/rfc-re-tool-tracks.md` 5.7; decisions D7, D8, D9, D11, D12, D14),
//! and the page the tracks share (the capability matrix and the R5 table).
//!
//! For every (tool, binary, mode) one [`Entry`]: a [`Status`] and what the run
//! cost (wall time, CPU time of the process tree, peak RSS), from the `Usage`
//! that `timing.jsonl` and the boundary rows already carry. The modes are the
//! tool runs FreshBench makes: `decompile` (one timing line per binary) and
//! the boundary track's list mode, `boundaries as-built` and `boundaries
//! no-unwind` (one boundary row per binary each).
//!
//! The status of a run, the first rule that applies ([`decompile_status`],
//! [`listing_status`]):
//!
//! * `infrastructure_error`: FreshBench failed, not the tool. The CI job's own
//!   deadline cut it (`dataset::JOB_DEADLINE`, or a solo rerun the deadline
//!   cut), the harness could not read the adapter's result (failure kind
//!   `adapter`), or the tool was killed at the memory cap while other
//!   binaries ran beside it (J>1) and was never run again alone. These are
//!   the cases `reuse.rs` already refuses to treat as the tool's own result
//!   (`reuse::reusable`, `reuse::listing_reusable`). A table with one is
//!   refused ([`refuse_infrastructure_errors`]), as the publication gate
//!   refuses such rows.
//! * `oom`, `timeout`, `crash`: the tool's failure under FreshBench's per-call
//!   and per-binary limits (`fail`). Decompilation reads the binary's final
//!   rows, after the solo rerun of ci/AGENTS.md (#114): a binary that ran
//!   beside others and was killed or timed out is decompiled again alone, and
//!   only that run is the tool's; the first run (`SoloRerun::first`) is shown
//!   as [`Entry::first_run`] and never decides the status.
//! * `no_output`: the run ended and gave nothing (no function with code; an
//!   empty function list).
//! * `malformed`: the tool printed output and none of it reads as C (every
//!   function with output is `output_unparsable` or `output_has_no_function`).
//!   In list mode the harness reads the function list itself, so a damaged
//!   list is the `adapter` kind above, and a damaged track line is that
//!   track's failure (R1-R4, `export::standing`), not R5's.
//! * `ok`.
//! * `not_measured`: there is nothing to read (a timing line without result
//!   rows, or rows without a timing line); outside every rate, reported as
//!   partial.
//!
//! R5 needs no declaration (`export::Track` has no R5): every tool that runs
//! is in it. Analysis-only tools (`"decompile": false`) have no decompile mode
//! and are marked (D11). An engine is counted once (D12): a tool whose
//! registry entry keeps its boundary rows out of the boundary table
//! (`policy::boundary_tools`, radare2 core today) repeats another entry's
//! list-mode analysis, so its list-mode runs are not R5 entries either.
//!
//! This file is in `NON_SCORING` and not in `reuse::HARNESS` (D14): neither
//! `score::SCORER` nor the harness hash moves with it. R5 has its own id,
//! [`track_scorer_id`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use anyhow::{bail, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::adapters::Usage;
use crate::boundaries::Row as BoundaryRow;
use crate::export::Track;
use crate::i18n::{tracks as tx, Lang, Place};
use crate::policy::ToolInfo;
use crate::report::{esc, num};
use crate::rows::{MetricStatus, Outcome, Row, Table};
use crate::speed::Timing;

/// The sources R5's statuses and figures are defined by: this file, the
/// timing lines it reads (`speed.rs`) and the registry rules it applies
/// (`policy.rs`). The rest it reads (row fields, failure kinds, the boundary
/// row) is in SCORING and moves `score::SCORER`, which the id contains.
const SOURCES: [(&str, &str); 3] = [
    ("r5.rs", include_str!("r5.rs")),
    ("speed.rs", include_str!("speed.rs")),
    ("policy.rs", include_str!("policy.rs")),
];

/// R5's own scorer id (D14): the core scorer id and a hash of [`SOURCES`].
pub fn track_scorer_id() -> String {
    let mut h = Sha256::new();
    for (name, text) in SOURCES {
        let text: Vec<u8> = text.bytes().filter(|&b| b != b'\r').collect();
        h.update(name.as_bytes());
        h.update([0]);
        h.update(&text);
        h.update([0]);
    }
    let hex: String = h.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{}.r5+{hex}", crate::score::SCORER)
}

/// What one run of a tool on one binary came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    Crash,
    Timeout,
    Oom,
    NoOutput,
    Malformed,
    InfrastructureError,
    NotMeasured,
}

impl Status {
    pub const ALL: [Status; 8] = [
        Status::Ok,
        Status::Crash,
        Status::Timeout,
        Status::Oom,
        Status::NoOutput,
        Status::Malformed,
        Status::InfrastructureError,
        Status::NotMeasured,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Crash => "crash",
            Status::Timeout => "timeout",
            Status::Oom => "oom",
            Status::NoOutput => "no_output",
            Status::Malformed => "malformed",
            Status::InfrastructureError => "infrastructure_error",
            Status::NotMeasured => "not_measured",
        }
    }

    /// The metric status of the run: `ok` passes, a failure of the tool fails.
    pub fn metric(self) -> MetricStatus {
        match self {
            Status::Ok => MetricStatus::Pass,
            Status::Crash
            | Status::Timeout
            | Status::Oom
            | Status::NoOutput
            | Status::Malformed => MetricStatus::Fail,
            Status::InfrastructureError => MetricStatus::InfrastructureError,
            Status::NotMeasured => MetricStatus::NotMeasured,
        }
    }
}

/// A kind of tool run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Mode {
    #[serde(rename = "decompile")]
    Decompile,
    #[serde(rename = "boundaries as-built")]
    ListAsBuilt,
    #[serde(rename = "boundaries no-unwind")]
    ListNoUnwind,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Decompile, Mode::ListAsBuilt, Mode::ListNoUnwind];

    /// The track name `speed.rs` uses for the same runs.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Decompile => "decompile",
            Mode::ListAsBuilt => "boundaries as-built",
            Mode::ListNoUnwind => "boundaries no-unwind",
        }
    }

    fn of_variant(v: &str) -> Option<Mode> {
        match v {
            "as-built" => Some(Mode::ListAsBuilt),
            "no-unwind" => Some(Mode::ListNoUnwind),
            _ => None,
        }
    }
}

/// Why a run is `infrastructure_error` or `not_measured`.
pub const JOB_DEADLINE: &str = "job_deadline";
pub const UNREADABLE_OUTPUT: &str = "unreadable_output";
pub const KILL_BESIDE_OTHERS: &str = "kill_beside_others_not_rerun_alone";
pub const NO_ROWS: &str = "no_result_rows";
pub const NO_TIMING: &str = "no_timing_line";

/// A function's final kind, from its row ([`row_kind`]): its code, or why it
/// has none.
pub const CODE: &str = "code";
/// Output that does not read as C (`output_unparsable`, `output_has_no_function`).
pub const UNREADABLE_C: &str = "unreadable_c";

/// (tool, project, arch, compiler, config, binary)
pub type BinaryKey = (String, String, String, String, String, String);

/// What one function's final row says about the tool's run: [`CODE`], the
/// failure kind of a function without output (`taxonomy::failure_kind`,
/// `empty`, `abstain`), [`JOB_DEADLINE`] or [`UNREADABLE_C`]. `None` for a row
/// the run has no record for (`no_record`): nothing to read.
pub fn row_kind(r: &Row) -> Option<String> {
    let has = |t: &str| r.tags.iter().any(|x| x == t);
    if has(crate::dataset::JOB_DEADLINE) {
        return Some(JOB_DEADLINE.into());
    }
    match r.outcome {
        Outcome::Scored => Some(CODE.into()),
        Outcome::Abstain => Some("abstain".into()),
        Outcome::NoOutput => match r.failure.as_deref() {
            Some("no_record") => None,
            Some(k) => Some(k.to_string()),
            None => Some("empty".into()),
        },
        Outcome::Unscored if has("output_unparsable") || has("output_has_no_function") => {
            Some(UNREADABLE_C.into())
        }
        // printed code the scorer did not score for another reason (no line
        // mapping, a truth gap, a scorer failure): the tool ran and answered
        Outcome::Unscored => Some(CODE.into()),
    }
}

/// Every (tool, binary) of `table` with its functions by [`row_kind`].
pub fn outcomes(table: &Table) -> BTreeMap<BinaryKey, BTreeMap<String, u64>> {
    let mut m: BTreeMap<BinaryKey, BTreeMap<String, u64>> = BTreeMap::new();
    for (k, per) in table {
        for (tool, r) in per {
            if let Some(kind) = row_kind(r) {
                *m.entry((
                    tool.clone(),
                    k.project.clone(),
                    k.arch.clone(),
                    k.compiler.clone(),
                    k.config.clone(),
                    k.binary.clone(),
                ))
                .or_default()
                .entry(kind)
                .or_insert(0) += 1;
            }
        }
    }
    m
}

/// The status of a binary's decompile run from its functions' final kinds,
/// run with `jobs` binaries at once.
fn classify(kinds: &BTreeMap<String, u64>, jobs: u32) -> (Status, Option<&'static str>) {
    let has = |k: &str| kinds.get(k).is_some_and(|n| *n > 0);
    if has(JOB_DEADLINE) {
        return (Status::InfrastructureError, Some(JOB_DEADLINE));
    }
    if kinds.values().all(|n| *n == 0) {
        return (Status::NotMeasured, Some(NO_ROWS));
    }
    if has("adapter") {
        return (Status::InfrastructureError, Some(UNREADABLE_OUTPUT));
    }
    if has("oom") {
        // beside other binaries, a kill at the shared cap is not the tool's
        // until it happens alone (#114); a binary that ran alone is charged
        return if jobs > 1 {
            (Status::InfrastructureError, Some(KILL_BESIDE_OTHERS))
        } else {
            (Status::Oom, None)
        };
    }
    if has("timeout") {
        return (Status::Timeout, None);
    }
    if has("crash") {
        return (Status::Crash, None);
    }
    if !has(CODE) {
        return if has(UNREADABLE_C) {
            (Status::Malformed, None)
        } else {
            (Status::NoOutput, None)
        };
    }
    (Status::Ok, None)
}

/// The status of a binary's decompile run: its timing line and its
/// functions' final kinds (`None`: no rows). Only the final, post-rerun
/// result is read; a solo rerun the job's deadline cut is FreshBench's.
pub fn decompile_status(
    t: &Timing,
    kinds: Option<&BTreeMap<String, u64>>,
) -> (Status, Option<&'static str>) {
    if t.solo_rerun
        .as_ref()
        .is_some_and(|s| s.outcome == "job_deadline")
    {
        return (Status::InfrastructureError, Some(JOB_DEADLINE));
    }
    match kinds {
        Some(k) => classify(k, t.jobs),
        None => (Status::NotMeasured, Some(NO_ROWS)),
    }
}

/// The status of a list-mode run from its boundary row.
pub fn listing_status(r: &BoundaryRow) -> (Status, Option<&'static str>) {
    let Some(e) = r.error.as_deref() else {
        return if r.counts.found == 0 {
            (Status::NoOutput, None)
        } else {
            (Status::Ok, None)
        };
    };
    if crate::dataset::is_job_deadline(e) {
        return (Status::InfrastructureError, Some(JOB_DEADLINE));
    }
    match crate::taxonomy::failure_kind(e) {
        "adapter" => (Status::InfrastructureError, Some(UNREADABLE_OUTPUT)),
        // the boundary track has no solo rerun: a kill beside others stays
        // FreshBench's
        "oom" if r.jobs > 1 => (Status::InfrastructureError, Some(KILL_BESIDE_OTHERS)),
        "oom" => (Status::Oom, None),
        "timeout" => (Status::Timeout, None),
        _ => (Status::Crash, None),
    }
}

/// One run of a tool on one binary.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub tool: String,
    pub mode: Mode,
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binary: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    /// what the run cost; a decompile run includes the first run of a solo
    /// rerun (as `speed` counts it); a failed list-mode run has none
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    pub jobs: u32,
    /// the first run beside other binaries, for a binary decompiled again
    /// alone: what it was. Never the status (the solo run's result is).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_run: Option<Status>,
    pub size_band: &'static str,
}

/// Bands of a binary's size: the number of functions in its unstripped
/// truth (the boundary track's `truth`), inclusive.
pub const SIZE_BANDS: [(&str, u64, u64); 5] = [
    ("0-9", 0, 9),
    ("10-49", 10, 49),
    ("50-199", 50, 199),
    ("200-999", 200, 999),
    (">999", 1000, u64::MAX),
];

pub fn size_band(functions: Option<u64>) -> &'static str {
    match functions {
        None => crate::bands::UNKNOWN,
        Some(n) => SIZE_BANDS
            .iter()
            .find(|(_, lo, hi)| *lo <= n && n <= *hi)
            .map_or(crate::bands::UNKNOWN, |b| b.0),
    }
}

/// What R5 reads.
pub struct Inputs<'a> {
    /// `timing.jsonl` lines (only `decompile` ones are read)
    pub timings: &'a [Timing],
    /// every (tool, binary)'s final function kinds ([`outcomes`])
    pub outcomes: &'a BTreeMap<BinaryKey, BTreeMap<String, u64>>,
    /// boundary rows, every tool's (before the boundary table's filter)
    pub boundaries: &'a [BoundaryRow],
    pub registry: &'a BTreeMap<String, ToolInfo>,
    /// the tools the page shows (published ones)
    pub tools: &'a BTreeSet<String>,
}

fn analysis_only(registry: &BTreeMap<String, ToolInfo>, tool: &str) -> bool {
    registry.get(tool).is_some_and(|i| !i.decompile)
}

/// Every R5 entry, sorted, and the tools whose list-mode runs are counted
/// under another entry of their engine (D12).
pub fn entries(i: &Inputs) -> (Vec<Entry>, Vec<String>) {
    type Bin = (String, String, String, String, String);
    let mut size: BTreeMap<Bin, u64> = BTreeMap::new();
    for b in i.boundaries {
        let k = (
            b.project.clone(),
            b.arch.clone(),
            b.compiler.clone(),
            b.config.clone(),
            b.binary.clone(),
        );
        let v = size.entry(k).or_insert(b.counts.truth);
        *v = (*v).max(b.counts.truth);
    }
    let band = |p: &str, a: &str, c: &str, g: &str, b: &str| {
        size_band(
            size.get(&(p.into(), a.into(), c.into(), g.into(), b.into()))
                .copied(),
        )
    };
    let mut out = Vec::new();
    let mut timed = BTreeSet::new();
    for t in i.timings {
        if t.track != Mode::Decompile.as_str()
            || !i.tools.contains(&t.tool)
            || analysis_only(i.registry, &t.tool)
        {
            continue;
        }
        let k: BinaryKey = (
            t.tool.clone(),
            t.project.clone(),
            t.arch.clone(),
            t.compiler.clone(),
            t.config.clone(),
            t.binary.clone(),
        );
        let (status, reason) = decompile_status(t, i.outcomes.get(&k));
        let mut usage = t.usage;
        let first_run = t.solo_rerun.as_ref().map(|s| {
            usage.add(&s.first_usage);
            classify(&s.first, s.first_jobs).0
        });
        out.push(Entry {
            tool: t.tool.clone(),
            mode: Mode::Decompile,
            project: t.project.clone(),
            arch: t.arch.clone(),
            compiler: t.compiler.clone(),
            config: t.config.clone(),
            binary: t.binary.clone(),
            status,
            reason,
            usage: Some(usage),
            jobs: t.jobs,
            first_run,
            size_band: band(&t.project, &t.arch, &t.compiler, &t.config, &t.binary),
        });
        timed.insert(k);
    }
    // result rows of a binary with no timing line: the run is not readable
    for (k, _) in i.outcomes.iter().filter(|(k, _)| !timed.contains(*k)) {
        let (tool, project, arch, compiler, config, binary) = k;
        if !i.tools.contains(tool) || analysis_only(i.registry, tool) {
            continue;
        }
        out.push(Entry {
            tool: tool.clone(),
            mode: Mode::Decompile,
            project: project.clone(),
            arch: arch.clone(),
            compiler: compiler.clone(),
            config: config.clone(),
            binary: binary.clone(),
            status: Status::NotMeasured,
            reason: Some(NO_TIMING),
            usage: None,
            jobs: 0,
            first_run: None,
            size_band: band(project, arch, compiler, config, binary),
        });
    }
    let listed: BTreeSet<String> = i.boundaries.iter().map(|b| b.tool.clone()).collect();
    let (counted, _) = crate::policy::boundary_tools(&listed, i.registry);
    let elsewhere: Vec<String> = listed
        .iter()
        .filter(|t| i.tools.contains(*t) && !counted.contains(*t))
        .cloned()
        .collect();
    for b in i.boundaries {
        let Some(mode) = Mode::of_variant(&b.variant) else {
            continue;
        };
        if !i.tools.contains(&b.tool) || !counted.contains(&b.tool) {
            continue;
        }
        let (status, reason) = listing_status(b);
        out.push(Entry {
            tool: b.tool.clone(),
            mode,
            project: b.project.clone(),
            arch: b.arch.clone(),
            compiler: b.compiler.clone(),
            config: b.config.clone(),
            binary: b.binary.clone(),
            status,
            reason,
            usage: b.usage,
            jobs: b.jobs,
            first_run: None,
            size_band: band(&b.project, &b.arch, &b.compiler, &b.config, &b.binary),
        });
    }
    out.sort_by(|a, b| {
        (
            &a.tool,
            a.mode,
            &a.project,
            &a.arch,
            &a.compiler,
            &a.config,
            &a.binary,
        )
            .cmp(&(
                &b.tool,
                b.mode,
                &b.project,
                &b.arch,
                &b.compiler,
                &b.config,
                &b.binary,
            ))
    });
    // a boundary row found twice (two artifacts) is one run
    out.dedup();
    (out, elsewhere)
}

/// Failed of measured (`pass` + `fail`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Rate {
    pub measured: u64,
    pub failed: u64,
    pub rate: Option<f64>,
}

impl Rate {
    fn add(&mut self, s: Status) {
        match s.metric() {
            MetricStatus::Pass => self.measured += 1,
            MetricStatus::Fail => {
                self.measured += 1;
                self.failed += 1;
            }
            _ => {}
        }
    }

    fn finish(&mut self) {
        self.rate = (self.measured > 0).then(|| self.failed as f64 / self.measured as f64);
    }
}

/// Median and max per binary, over the runs that have a usage.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Times {
    pub binaries: u64,
    pub median_cpu_s: f64,
    pub max_cpu_s: f64,
    pub median_wall_s: f64,
    pub max_wall_s: f64,
    pub median_rss_mb: f64,
    pub max_rss_mb: f64,
    #[serde(skip)]
    raw: Vec<Usage>,
}

impl Times {
    fn finish(&mut self) {
        // the quantile `speed` uses
        let q = |mut v: Vec<f64>, p: f64| {
            v.sort_by(f64::total_cmp);
            if v.is_empty() {
                0.0
            } else {
                v[((v.len() - 1) as f64 * p).round() as usize]
            }
        };
        let col = |f: fn(&Usage) -> f64| self.raw.iter().map(f).collect::<Vec<f64>>();
        self.binaries = self.raw.len() as u64;
        self.median_cpu_s = q(col(|u| u.cpu_s), 0.5);
        self.max_cpu_s = q(col(|u| u.cpu_s), 1.0);
        self.median_wall_s = q(col(|u| u.wall_s), 0.5);
        self.max_wall_s = q(col(|u| u.wall_s), 1.0);
        self.median_rss_mb = q(col(|u| u.max_rss_mb), 0.5);
        self.max_rss_mb = q(col(|u| u.max_rss_mb), 1.0);
    }
}

/// One tool in one mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ModeSummary {
    pub runs: u64,
    pub statuses: BTreeMap<String, u64>,
    /// the headline (D8): failed of measured
    pub failure: Rate,
    pub by_arch: BTreeMap<String, Rate>,
    /// the second headline (D8): median CPU s per binary
    pub cost: Times,
    pub by_size: BTreeMap<String, Times>,
    /// binaries decompiled again alone whose first run beside others failed:
    /// not charged
    pub first_runs_not_charged: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ToolSummary {
    pub analysis_only: bool,
    pub modes: BTreeMap<Mode, ModeSummary>,
}

/// A cell of the capability matrix (6.2): declared, or `not_applicable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cell {
    Declared,
    NotApplicable,
}

impl Cell {
    /// The status the track's metrics have before any score, as
    /// `export::standing` gives it; `None` when the track's scorer decides.
    pub fn status(self) -> Option<MetricStatus> {
        match self {
            Cell::Declared => None,
            Cell::NotApplicable => Some(MetricStatus::NotApplicable),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MatrixRow {
    pub analysis_only: bool,
    pub tracks: BTreeMap<Track, Cell>,
}

/// The capability matrix of `tools`: what each declared in the registry. A
/// tool the registry does not list declares nothing.
pub fn matrix(
    tools: &BTreeSet<String>,
    registry: &BTreeMap<String, ToolInfo>,
) -> BTreeMap<String, MatrixRow> {
    tools
        .iter()
        .map(|t| {
            let info = registry.get(t);
            let tracks = Track::ALL
                .iter()
                .map(|&k| {
                    let declared = info.is_some_and(|i| i.declares(k));
                    let cell = match crate::export::standing(declared, None, None, k) {
                        crate::export::Standing::NotDeclared => Cell::NotApplicable,
                        _ => Cell::Declared,
                    };
                    (k, cell)
                })
                .collect();
            (
                t.clone(),
                MatrixRow {
                    analysis_only: analysis_only(registry, t),
                    tracks,
                },
            )
        })
        .collect()
}

/// The denominator of `track` (D9): the tools that declared it. A tool that
/// did not is `not_applicable` there and in no count of the track.
pub fn participants(m: &BTreeMap<String, MatrixRow>, track: Track) -> BTreeSet<String> {
    m.iter()
        .filter(|(_, r)| r.tracks.get(&track) == Some(&Cell::Declared))
        .map(|(t, _)| t.clone())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub track_scorer_id: String,
    pub scorer: String,
    /// the order of the table, fixed before results (D8)
    pub headline: [&'static str; 2],
    pub tools: BTreeMap<String, ToolSummary>,
    pub capability: BTreeMap<String, MatrixRow>,
    /// tools whose list-mode runs are another entry's engine (D12)
    pub engine_counted_elsewhere: Vec<String>,
    pub not_measured: u64,
}

pub fn summarize(i: &Inputs) -> (Summary, Vec<Entry>) {
    let (entries, elsewhere) = entries(i);
    let mut tools: BTreeMap<String, ToolSummary> = BTreeMap::new();
    let mut not_measured = 0;
    for e in &entries {
        let ts = tools.entry(e.tool.clone()).or_insert_with(|| ToolSummary {
            analysis_only: analysis_only(i.registry, &e.tool),
            modes: BTreeMap::new(),
        });
        let m = ts.modes.entry(e.mode).or_default();
        m.runs += 1;
        *m.statuses.entry(e.status.as_str().into()).or_insert(0) += 1;
        m.failure.add(e.status);
        m.by_arch.entry(e.arch.clone()).or_default().add(e.status);
        if let Some(u) = e.usage {
            m.cost.raw.push(u);
            m.by_size
                .entry(e.size_band.to_string())
                .or_default()
                .raw
                .push(u);
        }
        if e.first_run.is_some_and(|f| f != Status::Ok) {
            m.first_runs_not_charged += 1;
        }
        if e.status == Status::NotMeasured {
            not_measured += 1;
        }
    }
    for ts in tools.values_mut() {
        for m in ts.modes.values_mut() {
            m.failure.finish();
            m.by_arch.values_mut().for_each(Rate::finish);
            m.cost.finish();
            m.by_size.values_mut().for_each(Times::finish);
        }
    }
    let summary = Summary {
        track_scorer_id: track_scorer_id(),
        scorer: crate::score::SCORER.to_string(),
        headline: ["failure_rate", "median_cpu_s_per_binary"],
        tools,
        capability: matrix(i.tools, i.registry),
        engine_counted_elsewhere: elsewhere,
        not_measured,
    };
    (summary, entries)
}

/// Refuse a table with an `infrastructure_error`: a run FreshBench failed
/// would be published as if it said something about the tool.
pub fn refuse_infrastructure_errors(entries: &[Entry]) -> Result<()> {
    let mut bad: BTreeMap<(String, &'static str, &'static str), u64> = BTreeMap::new();
    for e in entries
        .iter()
        .filter(|e| e.status == Status::InfrastructureError)
    {
        *bad.entry((e.tool.clone(), e.mode.as_str(), e.reason.unwrap_or("")))
            .or_insert(0) += 1;
    }
    if bad.is_empty() {
        return Ok(());
    }
    let n: u64 = bad.values().sum();
    let list: Vec<String> = bad
        .iter()
        .map(|((t, m, r), n)| format!("{t} {m}: {n} ({r})"))
        .collect();
    bail!(
        "R5 refused: {n} runs are infrastructure_error (FreshBench's failure, never the tool's); rerun them: {}",
        list.join(", ")
    )
}

/// The headline order (D8): failure rate as shown (0.1 %), then median CPU
/// s per binary as shown (0.1 s), then the name; a mode with nothing
/// measured last.
pub fn order(s: &Summary, mode: Mode) -> Vec<&String> {
    let mut v: Vec<&String> = s
        .tools
        .iter()
        .filter(|(_, t)| t.modes.contains_key(&mode))
        .map(|(n, _)| n)
        .collect();
    let key = |t: &String| {
        let m = &s.tools[t].modes[&mode];
        let rate = m
            .failure
            .rate
            .map_or(i64::MAX, |r| (r * 1000.0).round() as i64);
        let cpu = if m.cost.binaries == 0 {
            i64::MAX
        } else {
            (m.cost.median_cpu_s * 10.0).round() as i64
        };
        (rate, cpu)
    };
    v.sort_by(|a, b| key(a).cmp(&key(b)).then(a.cmp(b)));
    v
}

fn rate_cell(r: Option<&Rate>) -> String {
    match r {
        Some(r) => match r.rate {
            Some(x) => format!(
                "{:.1}% ({} of {})",
                100.0 * x,
                num(r.failed),
                num(r.measured)
            ),
            None => "-".into(),
        },
        None => "-".into(),
    }
}

const ARCH_ORDER: [&str; 4] = ["x86_64", "i686", "aarch64", "armv7"];

fn role(analysis: bool, l: Lang) -> &'static str {
    if analysis {
        tx::ANALYSIS_ONLY.get(l)
    } else {
        tx::DECOMPILER.get(l)
    }
}

/// The body of the tracks page in language `l`; `json` is the link to
/// `r5.json` from the page.
pub fn render(s: &Summary, l: Lang, json: &str) -> String {
    let mut b = format!(
        "<p class=eyebrow>{}</p><h1>{}</h1><p class=sub>{}</p>",
        tx::EYEBROW.get(l),
        tx::TITLE.get(l),
        tx::INTRO.get(l)
    );
    // the capability matrix: alphabetical, no counts
    let _ = write!(
        b,
        "<h2 id=capability>{}</h2><p class=mute>{}</p><table><tr><th>{}</th><th>{}</th>",
        tx::MATRIX_H.get(l),
        tx::MATRIX_P.get(l),
        tx::TOOL.get(l),
        tx::ROLE.get(l)
    );
    for h in [tx::R1, tx::R2, tx::R3, tx::R4, tx::R5] {
        let _ = write!(b, "<th>{}</th>", h.get(l));
    }
    b += "</tr>";
    for (t, row) in &s.capability {
        let _ = write!(
            b,
            "<tr><td>{}</td><td data-i18n>{}</td>",
            esc(t),
            role(row.analysis_only, l)
        );
        for k in Track::ALL {
            let cell = match row.tracks.get(&k) {
                Some(Cell::Declared) => tx::DECLARED.get(l),
                _ => tx::NO_EXPORT.get(l),
            };
            let _ = write!(b, "<td data-i18n>{cell}</td>");
        }
        let _ = write!(b, "<td data-i18n>{}</td></tr>", tx::APPLIES.get(l));
    }
    b += "</table>";
    // R5
    let _ = write!(
        b,
        "<h2 id=r5>{}</h2><p class=mute>{}</p><p class=mute>{}</p>",
        tx::R5_H.get(l),
        tx::R5_P.get(l),
        tx::R5_ORDER.get(l)
    );
    for t in &s.engine_counted_elsewhere {
        let _ = write!(
            b,
            "<p class=mute>{}</p>",
            tx::ENGINE_ONCE.fill(l, &[&esc(t)])
        );
    }
    if s.not_measured > 0 {
        let _ = write!(
            b,
            "<p class=note>{}</p>",
            tx::PARTIAL.fill(l, &[&num(s.not_measured)])
        );
    }
    let mut arches: Vec<String> = s
        .tools
        .values()
        .flat_map(|t| t.modes.values())
        .flat_map(|m| m.by_arch.keys().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    arches.sort_by_key(|a| {
        (
            ARCH_ORDER.iter().position(|o| o == a).unwrap_or(usize::MAX),
            a.clone(),
        )
    });
    let _ = write!(
        b,
        "<table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th>",
        tx::MODE.get(l),
        tx::TOOL.get(l),
        tx::ROLE.get(l),
        tx::FAILURE_RATE.get(l),
        tx::MEDIAN_CPU.get(l),
        tx::MAX_CPU.get(l)
    );
    for a in &arches {
        let _ = write!(b, "<th>{}</th>", esc(a));
    }
    for st in Status::ALL {
        let _ = write!(b, "<th>{}</th>", st.as_str());
    }
    b += "</tr>";
    let mut bands_rows = String::new();
    let band_labels: Vec<&str> = SIZE_BANDS
        .iter()
        .map(|x| x.0)
        .chain([crate::bands::UNKNOWN])
        .collect();
    for mode in Mode::ALL {
        for t in order(s, mode) {
            let ts = &s.tools[t];
            let m = &ts.modes[&mode];
            let cpu = |x: f64| {
                if m.cost.binaries == 0 {
                    "-".to_string()
                } else {
                    format!("{x:.1}")
                }
            };
            let _ = write!(
                b,
                "<tr><td>{}</td><td>{}</td><td data-i18n>{}</td><td>{}</td><td>{}</td><td>{}</td>",
                mode.as_str(),
                esc(t),
                role(ts.analysis_only, l),
                rate_cell(Some(&m.failure)),
                cpu(m.cost.median_cpu_s),
                cpu(m.cost.max_cpu_s)
            );
            for a in &arches {
                let _ = write!(b, "<td>{}</td>", rate_cell(m.by_arch.get(a)));
            }
            for st in Status::ALL {
                let _ = write!(
                    b,
                    "<td>{}</td>",
                    num(m.statuses.get(st.as_str()).copied().unwrap_or(0))
                );
            }
            b += "</tr>";
            let _ = write!(
                bands_rows,
                "<tr><td>{}</td><td>{}</td><td data-i18n>{}</td>",
                mode.as_str(),
                esc(t),
                role(ts.analysis_only, l)
            );
            for band in &band_labels {
                match m.by_size.get(*band) {
                    Some(x) if x.binaries > 0 => {
                        let _ = write!(
                            bands_rows,
                            "<td>{:.1} / {:.1} <span class=mute>({})</span></td>",
                            x.median_cpu_s,
                            x.max_cpu_s,
                            num(x.binaries)
                        );
                    }
                    _ => bands_rows += "<td class=mute>-</td>",
                }
            }
            bands_rows += "</tr>";
        }
    }
    b += "</table>";
    let _ = write!(
        b,
        "<h3 id=r5-size>{}</h3><p class=mute>{}</p><table><tr><th>{}</th><th>{}</th><th>{}</th>",
        tx::SIZE_H.get(l),
        tx::SIZE_P.fill(l, &[&esc(json)]),
        tx::MODE.get(l),
        tx::TOOL.get(l),
        tx::ROLE.get(l)
    );
    for band in &band_labels {
        let _ = write!(b, "<th>{}</th>", esc(band));
    }
    b += "</tr>";
    b += &bands_rows;
    b += "</table>";
    b
}

/// The tracks section of the site in every language: `<dir>/tracks/index.html`
/// (and `ko/`, `zh/` mirrors) and `<dir>/tracks/r5.json`, paths relative to
/// the site root as `report::site_localized` gives them.
pub fn site(s: &Summary, dir: &str) -> Vec<(String, String)> {
    let section: String = [dir.trim_matches('/'), "tracks"]
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("/");
    let mut out = Vec::new();
    for l in Lang::ALL {
        let at = Place::new(l, &section);
        let body = render(s, l, &at.data("r5.json"));
        let footer = tx::FOOTER.fill(l, &[&esc(&s.track_scorer_id)]);
        let page = crate::report::section_page_named(
            tx::TITLE.get(l),
            &body,
            &at,
            tx::NAV.get(l),
            &footer,
        );
        let path = [l.dir(), section.as_str(), "index.html"]
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("/");
        out.push((path, page));
    }
    out.push((
        format!("{section}/r5.json"),
        serde_json::to_string_pretty(s).expect("the summary serializes") + "\n",
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::RowKey;

    /// `timing.jsonl` text as `report --speed` reads it (`speed::load`).
    fn timings(text: &str) -> Vec<Timing> {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("results/t/gcc-O0/p/timing.jsonl");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, text).unwrap();
        crate::speed::load(&[d.path()]).unwrap()
    }

    fn timing(tool: &str, binary: &str, jobs: u32, extra: &str) -> String {
        format!(
            r#"{{"tool":"{tool}","track":"decompile","project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"{binary}","functions":3,"calls":1,"failed_calls":0,"jobs":{jobs},"wall_s":2.0,"cpu_s":1.0,"max_rss_mb":10.0{extra}}}"#
        ) + "\n"
    }

    /// A solo rerun's record in a timing line: the first run beside others.
    fn solo(first: &str, outcome: &str) -> String {
        format!(
            r#","solo_rerun":{{"first_jobs":3,"first":{first},"first_calls":1,"first_failed_calls":1,"first_usage":{{"wall_s":5.0,"cpu_s":4.0,"max_rss_mb":900.0}},"kills":1,"outcome":"{outcome}"}}"#
        )
    }

    /// Rows of one binary: (function, outcome, failure, tags).
    fn rows(
        table: &mut Table,
        tool: &str,
        binary: &str,
        fs: &[(&str, &str, Option<&str>, &[&str])],
    ) {
        for (f, outcome, failure, tags) in fs {
            let r: Row = serde_json::from_value(serde_json::json!({
                "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O0",
                "binary": binary, "function": f, "tool": tool, "outcome": outcome,
                "failure": failure, "tags": tags,
            }))
            .unwrap();
            table
                .entry(r.key.clone())
                .or_default()
                .insert(tool.to_string(), r);
        }
    }

    fn boundary(
        tool: &str,
        variant: &str,
        binary: &str,
        error: Option<&str>,
        jobs: u32,
    ) -> BoundaryRow {
        let mut v = serde_json::json!({
            "tool": tool, "variant": variant, "project": "p", "arch": "x86_64",
            "compiler": "gcc", "config": "O0", "binary": binary, "stripped_sha256": "00",
            "truth": 120, "truth_project": 100, "found": if error.is_some() { 0 } else { 110 },
            "start_match": 0, "start_match_project": 0, "exact": 0, "exact_project": 0,
            "padded": 0, "padded_project": 0, "jobs": jobs,
        });
        match error {
            Some(e) => v["error"] = e.into(),
            None => {
                v["usage"] = serde_json::json!({"wall_s": 3.0, "cpu_s": 2.5, "max_rss_mb": 50.0})
            }
        }
        serde_json::from_value(v).unwrap()
    }

    fn registry() -> BTreeMap<String, ToolInfo> {
        serde_json::from_str(
            r#"{"t":{"repo":"o/t"},"u":{"repo":"o/u"},
                "r2dec":{"repo":"o/r2dec"},
                "radare2":{"repo":"o/radare2","decompile":false,"boundaries":false,"tracks":["callgraph","jumptables","xrefs"]},
                "reko":{"repo":"o/reko","decompile":false}}"#,
        )
        .unwrap()
    }

    fn run(t: &[Timing], table: &Table, b: &[BoundaryRow]) -> (Summary, Vec<Entry>) {
        let reg = registry();
        let tools: BTreeSet<String> = reg.keys().cloned().collect();
        let o = outcomes(table);
        summarize(&Inputs {
            timings: t,
            outcomes: &o,
            boundaries: b,
            registry: &reg,
            tools: &tools,
        })
    }

    fn status_of<'a>(e: &'a [Entry], tool: &str, mode: Mode, binary: &str) -> &'a Entry {
        e.iter()
            .find(|e| e.tool == tool && e.mode == mode && e.binary == binary)
            .unwrap_or_else(|| panic!("no entry {tool} {mode:?} {binary}"))
    }

    #[test]
    fn oom_crash_and_timeout_are_told_apart_in_both_modes() {
        let t = timings(
            &[
                timing("t", "killed", 1, ""),
                timing("t", "crashed", 1, ""),
                timing("t", "slow", 1, ""),
                timing("t", "fine", 1, ""),
            ]
            .concat(),
        );
        let mut table = Table::new();
        // a binary with a kill, a timeout and a crash is the kill's: the memory
        // cap ended a call before any other limit decided
        rows(
            &mut table,
            "t",
            "killed",
            &[
                ("a", "no_output", Some("oom"), &[]),
                ("b", "no_output", Some("timeout"), &[]),
                ("c", "scored", None, &[]),
            ],
        );
        rows(
            &mut table,
            "t",
            "crashed",
            &[
                ("a", "no_output", Some("crash"), &[]),
                ("b", "scored", None, &[]),
            ],
        );
        rows(
            &mut table,
            "t",
            "slow",
            &[
                ("a", "no_output", Some("timeout"), &[]),
                ("b", "no_output", Some("crash"), &[]),
            ],
        );
        // a function the tool answered with an error is not a failed run
        rows(
            &mut table,
            "t",
            "fine",
            &[
                ("a", "no_output", Some("tool_error"), &[]),
                ("b", "unscored", None, &["no_line_mappings"]),
            ],
        );
        let b = [
            boundary(
                "t",
                "as-built",
                "killed",
                Some("adapter failed: x\n[signal: 9 (SIGKILL)]"),
                1,
            ),
            boundary(
                "t",
                "as-built",
                "crashed",
                Some("adapter failed: Segmentation fault\n[signal: 11 (SIGSEGV)]"),
                1,
            ),
            boundary("t", "as-built", "slow", Some("timeout after 1800s"), 1),
            boundary("t", "as-built", "fine", None, 1),
        ];
        let (s, e) = run(&t, &table, &b);
        for mode in [Mode::Decompile, Mode::ListAsBuilt] {
            assert_eq!(
                status_of(&e, "t", mode, "killed").status,
                Status::Oom,
                "{mode:?}"
            );
            assert_eq!(
                status_of(&e, "t", mode, "crashed").status,
                Status::Crash,
                "{mode:?}"
            );
            assert_eq!(
                status_of(&e, "t", mode, "slow").status,
                Status::Timeout,
                "{mode:?}"
            );
            assert_eq!(
                status_of(&e, "t", mode, "fine").status,
                Status::Ok,
                "{mode:?}"
            );
            let m = &s.tools["t"].modes[&mode];
            assert_eq!((m.failure.failed, m.failure.measured), (3, 4));
            for st in [Status::Oom, Status::Crash, Status::Timeout] {
                assert_eq!(st.metric(), MetricStatus::Fail);
            }
        }
        // a failed list-mode run has no usage; a decompile run always has one
        assert!(status_of(&e, "t", Mode::ListAsBuilt, "slow")
            .usage
            .is_none());
        assert_eq!(s.tools["t"].modes[&Mode::Decompile].cost.binaries, 4);
    }

    #[test]
    fn no_output_and_malformed() {
        let t = timings(&[timing("t", "silent", 1, ""), timing("t", "garbage", 1, "")].concat());
        let mut table = Table::new();
        rows(
            &mut table,
            "t",
            "silent",
            &[
                ("a", "no_output", Some("missing"), &[]),
                ("b", "no_output", None, &[]),
            ],
        );
        rows(
            &mut table,
            "t",
            "garbage",
            &[
                ("a", "unscored", None, &["output_unparsable"]),
                ("b", "unscored", None, &["output_has_no_function"]),
                ("c", "no_output", Some("missing"), &[]),
            ],
        );
        let b = [boundary("t", "as-built", "silent", None, 1)];
        let mut b0 = b[0].clone();
        b0.counts.found = 0;
        let (_, e) = run(&t, &table, &[b0]);
        assert_eq!(
            status_of(&e, "t", Mode::Decompile, "silent").status,
            Status::NoOutput
        );
        assert_eq!(
            status_of(&e, "t", Mode::Decompile, "garbage").status,
            Status::Malformed
        );
        assert_eq!(
            status_of(&e, "t", Mode::ListAsBuilt, "silent").status,
            Status::NoOutput
        );
    }

    #[test]
    fn a_deadline_cut_or_unreadable_output_is_an_infrastructure_error_and_is_refused() {
        let t = timings(
            &[
                timing("t", "cut", 1, ""),
                timing(
                    "t",
                    "cut-solo",
                    1,
                    &solo(r#"{"timeout":3}"#, "job_deadline"),
                ),
                timing("t", "unreadable", 1, ""),
                timing("t", "fine", 1, ""),
            ]
            .concat(),
        );
        let mut table = Table::new();
        rows(
            &mut table,
            "t",
            "cut",
            &[
                ("a", "unscored", Some("job_deadline"), &["job_deadline"]),
                ("b", "scored", None, &[]),
            ],
        );
        rows(
            &mut table,
            "t",
            "unreadable",
            &[
                ("a", "no_output", Some("adapter"), &[]),
                ("b", "scored", None, &[]),
            ],
        );
        rows(&mut table, "t", "fine", &[("a", "scored", None, &[])]);
        // "cut-solo" has no rows: the deadline decides before anything is read
        let b = [
            boundary(
                "t",
                "no-unwind",
                "cut",
                Some("timeout after 300s: the job's time budget is spent"),
                1,
            ),
            boundary(
                "t",
                "no-unwind",
                "unreadable",
                Some("adapter output is not JSON (function list): x"),
                1,
            ),
        ];
        let (s, e) = run(&t, &table, &b);
        for (mode, bin, why) in [
            (Mode::Decompile, "cut", JOB_DEADLINE),
            (Mode::Decompile, "cut-solo", JOB_DEADLINE),
            (Mode::Decompile, "unreadable", UNREADABLE_OUTPUT),
            (Mode::ListNoUnwind, "cut", JOB_DEADLINE),
            (Mode::ListNoUnwind, "unreadable", UNREADABLE_OUTPUT),
        ] {
            let x = status_of(&e, "t", mode, bin);
            assert_eq!(
                (x.status, x.reason),
                (Status::InfrastructureError, Some(why)),
                "{mode:?} {bin}"
            );
        }
        // never the tool's: out of the rate
        assert_eq!(s.tools["t"].modes[&Mode::Decompile].failure.measured, 1);
        let err = format!("{:#}", refuse_infrastructure_errors(&e).unwrap_err());
        assert!(err.contains("5 runs are infrastructure_error"), "{err}");
        let fine: Vec<Entry> = e.into_iter().filter(|x| x.binary == "fine").collect();
        refuse_infrastructure_errors(&fine).unwrap();
    }

    #[test]
    fn a_kill_beside_others_is_charged_only_when_the_solo_rerun_fails_too() {
        let t = timings(
            &[
                // killed beside two others, passed alone: the solo result is the tool's
                timing(
                    "t",
                    "passed-alone",
                    1,
                    &solo(r#"{"code":2,"oom":1}"#, "ran"),
                ),
                // killed beside others and again alone: charged
                timing("t", "failed-alone", 1, &solo(r#"{"oom":3}"#, "ran")),
                // killed beside others, never rerun alone (no solo rerun yet): not charged
                timing("t", "never-alone", 3, ""),
            ]
            .concat(),
        );
        let mut table = Table::new();
        rows(
            &mut table,
            "t",
            "passed-alone",
            &[
                ("a", "scored", None, &[]),
                ("b", "scored", None, &[]),
                ("c", "scored", None, &[]),
            ],
        );
        rows(
            &mut table,
            "t",
            "failed-alone",
            &[("a", "no_output", Some("oom"), &[])],
        );
        rows(
            &mut table,
            "t",
            "never-alone",
            &[("a", "no_output", Some("oom"), &[])],
        );
        // the boundary track has no solo rerun: a kill beside others stays ours
        let kill = "adapter failed: x\n[signal: 9 (SIGKILL)]";
        let b = [
            boundary("t", "as-built", "passed-alone", Some(kill), 4),
            boundary("t", "as-built", "failed-alone", Some(kill), 1),
        ];
        let (s, e) = run(&t, &table, &b);
        let passed = status_of(&e, "t", Mode::Decompile, "passed-alone");
        assert_eq!(passed.status, Status::Ok);
        assert_eq!(passed.first_run, Some(Status::InfrastructureError));
        // what getting the result cost: both runs, as `speed` counts it
        let u = passed.usage.unwrap();
        assert_eq!((u.cpu_s, u.wall_s, u.max_rss_mb), (5.0, 7.0, 900.0));
        assert_eq!(
            status_of(&e, "t", Mode::Decompile, "failed-alone").status,
            Status::Oom
        );
        let never = status_of(&e, "t", Mode::Decompile, "never-alone");
        assert_eq!(
            (never.status, never.reason),
            (Status::InfrastructureError, Some(KILL_BESIDE_OTHERS))
        );
        assert_eq!(
            status_of(&e, "t", Mode::ListAsBuilt, "passed-alone").status,
            Status::InfrastructureError
        );
        assert_eq!(
            status_of(&e, "t", Mode::ListAsBuilt, "failed-alone").status,
            Status::Oom
        );
        let m = &s.tools["t"].modes[&Mode::Decompile];
        assert_eq!((m.failure.failed, m.failure.measured), (1, 2));
        assert_eq!(m.first_runs_not_charged, 2);
    }

    #[test]
    fn an_undeclared_tool_is_not_applicable_and_outside_the_denominator() {
        let reg = registry();
        let tools: BTreeSet<String> = ["radare2", "t", "unregistered"].map(String::from).into();
        let m = matrix(&tools, &reg);
        for track in Track::ALL {
            assert_eq!(m["t"].tracks[&track], Cell::NotApplicable);
            assert_eq!(
                m["t"].tracks[&track].status(),
                Some(MetricStatus::NotApplicable)
            );
            assert_eq!(m["unregistered"].tracks[&track], Cell::NotApplicable);
            let p = participants(&m, track);
            assert!(!p.contains("t") && !p.contains("unregistered"), "{track:?}");
        }
        assert_eq!(
            participants(&m, Track::Callgraph),
            ["radare2".to_string()].into()
        );
        assert!(participants(&m, Track::Disasm).is_empty());
        assert_eq!(m["radare2"].tracks[&Track::Callgraph].status(), None);
        // the page shows it as no export, never as a failure or a zero
        let s = Summary {
            capability: m,
            ..run(&[], &Table::new(), &[]).0
        };
        let html = render(&s, Lang::En, "r5.json");
        let row = &html[html.find("<tr><td>t</td>").unwrap()..];
        let row = &row[..row.find("</tr>").unwrap()];
        assert_eq!(row.matches("no export").count(), 4, "{row}");
        assert!(!row.contains("fail") && !row.contains("0%"), "{row}");
    }

    #[test]
    fn analysis_only_tools_are_marked_and_have_no_decompile_mode() {
        // a stray decompile timing line of an analysis-only tool is no entry
        let t = timings(&[timing("reko", "x", 1, ""), timing("t", "x", 1, "")].concat());
        let mut table = Table::new();
        rows(
            &mut table,
            "reko",
            "x",
            &[("a", "no_output", Some("tool_error"), &[])],
        );
        rows(&mut table, "t", "x", &[("a", "scored", None, &[])]);
        let b = [
            boundary("reko", "as-built", "x", None, 1),
            boundary("t", "as-built", "x", None, 1),
        ];
        let (s, e) = run(&t, &table, &b);
        assert!(s.tools["reko"].analysis_only && !s.tools["t"].analysis_only);
        assert!(!e
            .iter()
            .any(|x| x.tool == "reko" && x.mode == Mode::Decompile));
        assert!(s.capability["reko"].analysis_only);
        for l in Lang::ALL {
            let html = render(&s, l, "r5.json");
            let reko = format!(
                "<td>boundaries as-built</td><td>reko</td><td data-i18n>{}</td>",
                tx::ANALYSIS_ONLY.get(l)
            );
            let t = format!(
                "<td>boundaries as-built</td><td>t</td><td data-i18n>{}</td>",
                tx::DECOMPILER.get(l)
            );
            assert!(html.contains(&reko) && html.contains(&t), "{l:?}");
            assert!(!html.contains("<td>decompile</td><td>reko</td>"));
        }
    }

    #[test]
    fn the_radare2_engine_is_counted_once() {
        let b = [
            boundary("r2dec", "as-built", "x", None, 1),
            boundary("r2dec", "no-unwind", "x", None, 1),
            boundary("radare2", "as-built", "x", None, 1),
            boundary("radare2", "no-unwind", "x", Some("timeout after 1800s"), 1),
        ];
        let (s, e) = run(&[], &Table::new(), &b);
        assert!(e.iter().all(|x| x.tool == "r2dec"), "{e:?}");
        assert_eq!(e.len(), 2);
        assert_eq!(s.engine_counted_elsewhere, ["radare2".to_string()]);
        assert!(!s.tools.contains_key("radare2"));
        // still in the capability matrix, as the engine's one track entry
        assert_eq!(
            participants(&s.capability, Track::Xrefs),
            ["radare2".to_string()].into()
        );
        let html = render(&s, Lang::En, "r5.json");
        assert!(html.contains(&tx::ENGINE_ONCE.fill(Lang::En, &["radare2"])));
    }

    #[test]
    fn the_headline_order_is_failure_rate_then_cpu_time() {
        let mut lines = String::new();
        let mut table = Table::new();
        // a: no failure, 3 s; b: one failure in two, 1 s; c: no failure, 2 s
        for (tool, bin, cpu, ok) in [
            ("a", "x", 3.0, true),
            ("a", "y", 3.0, true),
            ("b", "x", 1.0, true),
            ("b", "y", 1.0, false),
            ("c", "x", 2.0, true),
            ("c", "y", 2.0, true),
        ] {
            lines +=
                &timing(tool, bin, 1, "").replace("\"cpu_s\":1.0", &format!("\"cpu_s\":{cpu:.1}"));
            let r = if ok {
                ("f", "scored", None, &[][..])
            } else {
                ("f", "no_output", Some("crash"), &[][..])
            };
            rows(&mut table, tool, bin, &[r]);
        }
        let mut reg = registry();
        for t in ["a", "b", "c"] {
            reg.insert(t.into(), serde_json::from_str(r#"{"repo":"o/x"}"#).unwrap());
        }
        let tools: BTreeSet<String> = ["a", "b", "c"].map(String::from).into();
        let o = outcomes(&table);
        let t = timings(&lines);
        let (s, _) = summarize(&Inputs {
            timings: &t,
            outcomes: &o,
            boundaries: &[],
            registry: &reg,
            tools: &tools,
        });
        assert_eq!(order(&s, Mode::Decompile), ["c", "a", "b"]);
        assert_eq!(s.headline, ["failure_rate", "median_cpu_s_per_binary"]);
        let html = render(&s, Lang::En, "r5.json");
        let at = |t: &str| {
            html.find(&format!("<td>decompile</td><td>{t}</td>"))
                .unwrap()
        };
        assert!(at("c") < at("a") && at("a") < at("b"));
    }

    #[test]
    fn rows_without_a_timing_line_and_timing_lines_without_rows_are_not_measured() {
        let t = timings(&timing("t", "no-rows", 1, ""));
        let mut table = Table::new();
        rows(&mut table, "t", "no-timing", &[("a", "scored", None, &[])]);
        // a row the run has no record for is nothing to read
        rows(
            &mut table,
            "u",
            "x",
            &[("a", "no_output", Some("no_record"), &[])],
        );
        let (s, e) = run(&t, &table, &[]);
        assert_eq!(
            status_of(&e, "t", Mode::Decompile, "no-rows").reason,
            Some(NO_ROWS)
        );
        assert_eq!(
            status_of(&e, "t", Mode::Decompile, "no-timing").reason,
            Some(NO_TIMING)
        );
        assert!(!e.iter().any(|x| x.tool == "u"));
        assert_eq!(s.not_measured, 2);
        assert_eq!(s.tools["t"].modes[&Mode::Decompile].failure.measured, 0);
        refuse_infrastructure_errors(&e).unwrap();
        assert!(render(&s, Lang::En, "r5.json").contains("<b>Partial.</b> 2 binary runs"));
    }

    #[test]
    fn times_are_median_and_max_per_binary_size_band() {
        let mut lines = String::new();
        let mut table = Table::new();
        let mut b = Vec::new();
        for (bin, cpu, truth) in [
            ("s1", 1.0, 5),
            ("s2", 3.0, 7),
            ("s3", 2.0, 9),
            ("l", 50.0, 2000),
        ] {
            lines +=
                &timing("t", bin, 1, "").replace("\"cpu_s\":1.0", &format!("\"cpu_s\":{cpu:.1}"));
            rows(&mut table, "t", bin, &[("a", "scored", None, &[])]);
            let mut r = boundary("t", "as-built", bin, None, 1);
            r.counts.truth = truth;
            b.push(r);
        }
        let t = timings(&lines);
        let (s, e) = run(&t, &table, &b);
        let m = &s.tools["t"].modes[&Mode::Decompile];
        assert_eq!(
            (m.by_size["0-9"].median_cpu_s, m.by_size["0-9"].max_cpu_s),
            (2.0, 3.0)
        );
        assert_eq!(m.by_size[">999"].binaries, 1);
        // the quantile `speed` uses: of an even count, the upper middle
        assert_eq!((m.cost.median_cpu_s, m.cost.max_cpu_s), (3.0, 50.0));
        assert_eq!(size_band(None), "unknown");
        assert_eq!(status_of(&e, "t", Mode::Decompile, "l").size_band, ">999");
    }

    #[test]
    fn the_page_has_the_same_data_in_every_language_and_its_json_once() {
        let t = timings(&[timing("t", "x", 1, ""), timing("t", "y", 1, "")].concat());
        let mut table = Table::new();
        rows(&mut table, "t", "x", &[("a", "scored", None, &[])]);
        rows(
            &mut table,
            "t",
            "y",
            &[("a", "no_output", Some("crash"), &[])],
        );
        let b = [
            boundary("reko", "as-built", "x", None, 1),
            boundary("radare2", "as-built", "x", None, 1),
        ];
        let (s, _) = run(&t, &table, &b);
        let files: BTreeMap<String, String> = site(&s, "").into_iter().collect();
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            [
                "ko/tracks/index.html",
                "tracks/index.html",
                "tracks/r5.json",
                "zh/tracks/index.html"
            ]
        );
        let en = &files["tracks/index.html"];
        for other in ["ko/tracks/index.html", "zh/tracks/index.html"] {
            assert_eq!(
                crate::report::cells::data(&files[other]),
                crate::report::cells::data(en)
            );
        }
        assert!(en.contains("<a href=\"r5.json\">r5.json</a>"));
        assert!(
            files["ko/tracks/index.html"].contains("<a href=\"../../tracks/r5.json\">r5.json</a>")
        );
        assert!(en.contains(&s.track_scorer_id));
        assert!(s
            .track_scorer_id
            .starts_with(&format!("{}.r5+", crate::score::SCORER)));
        // the dedup view puts its section under its own directory
        let dedup: Vec<String> = site(&s, "dedup").into_iter().map(|f| f.0).collect();
        assert!(dedup.contains(&"ko/dedup/tracks/index.html".to_string()));
        let json: serde_json::Value = serde_json::from_str(&files["tracks/r5.json"]).unwrap();
        assert_eq!(
            json["tools"]["t"]["modes"]["decompile"]["failure"]["failed"],
            1
        );
        assert_eq!(
            json["capability"]["radare2"]["tracks"]["callgraph"],
            "declared"
        );
    }

    /// The tab in the leaderboard's nav (ci/publication_nav.py) and the
    /// page's own nav name the section the same way.
    #[test]
    fn the_tab_and_the_page_have_one_name() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../site-bootstrap/i18n.json")).unwrap();
        for (l, code) in [(Lang::En, "en"), (Lang::Ko, "ko"), (Lang::Zh, "zh")] {
            assert_eq!(table[code]["tracks_link"], tx::NAV.get(l));
        }
    }

    #[test]
    fn row_kinds_follow_the_row() {
        let mut table = Table::new();
        rows(
            &mut table,
            "t",
            "x",
            &[
                ("a", "scored", None, &[]),
                ("b", "unscored", None, &["no_line_mappings"]),
                ("c", "unscored", Some("job_deadline"), &["job_deadline"]),
                ("d", "abstain", None, &[]),
                ("e", "no_output", None, &[]),
            ],
        );
        let k: Vec<Option<String>> = table.values().map(|per| row_kind(&per["t"])).collect();
        let s = |x: &str| Some(x.to_string());
        assert_eq!(
            k,
            [s(CODE), s(CODE), s(JOB_DEADLINE), s("abstain"), s("empty")]
        );
        let key = RowKey {
            project: "p".into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O0".into(),
            binary: "x".into(),
            function: "a".into(),
        };
        assert!(table.contains_key(&key));
    }
}
