//! R5, robustness and cost: the RE-tool-tracks track that needs no truth
//! (`docs/rfc-re-tool-tracks.md` 5.7; decisions D7, D8, D9, D11, D12, D14),
//! and the page the tracks share (the capability matrix and the R5 table).
//!
//! For every (tool, binary, mode) one [`Entry`]: a [`Status`] and what the run
//! cost (wall time, CPU time of the process tree, peak RSS), from the `Usage`
//! that `timing.jsonl` and the boundary rows already carry. The modes are the
//! tool runs FreshBench makes: `decompile` (one timing line per binary) and
//! the boundary track's list mode, `boundaries as-built` and `boundaries
//! no-unwind` (one boundary row per binary each). A failed list-mode run
//! has no usage (the harness keeps none): it is counted as a run of unknown
//! cost, never dropped.
//!
//! The status of a run, the first rule that applies ([`decompile_status`],
//! [`listing_status`]):
//!
//! * `infrastructure_error`: not the tool's. The CI job's own deadline cut it
//!   (`dataset::JOB_DEADLINE`, or a solo rerun the deadline cut); the harness
//!   could not read the adapter's result (failure kind `adapter`); or it ran
//!   beside other binaries (J>1, or J unrecorded, which `evaluate.yml` counts
//!   as several) and failed in one of the ways `adapters::needs_solo_rerun`
//!   reruns alone, without that solo rerun: a kill at the memory cap, a
//!   timeout, or a crash in a job whose cap killed something (`oom-kills.txt`
//!   of its artifact, the wrapper-hidden kill `reuse::mark_after_kills`
//!   reads). These are the runs `reuse.rs` refuses to treat as the tool's
//!   own. They are counted as not charged to the tool, and the tracks pages
//!   are not written while one exists ([`refusal`], owner decision): the
//!   decompilation pages are not affected.
//! * `oom`, `timeout`, `crash`: the tool's failure under FreshBench's per-call
//!   and per-binary limits (`fail`). Decompilation reads the binary's final
//!   rows, after the solo rerun of ci/AGENTS.md (#114): a binary that ran
//!   beside others and was killed or timed out is decompiled again alone, and
//!   only that run is the tool's; the first run (`SoloRerun::first`) is shown
//!   in `solo_reruns` and `not_charged` and never decides the status.
//! * `ok`: at least one function's output parsed as the language's code (the
//!   scorer's own verdict on the row: scored, or unscored for a reason after
//!   parsing).
//! * `not_measured`: there is nothing to decide on: a timing line without
//!   result rows, rows without a timing line, or output the scorer never
//!   parsed (a row unscored before parsing, such as `no_line_mappings`: the
//!   rows do not carry the text, so R5 cannot tell readable from not).
//!   Outside every rate, reported as partial.
//! * `malformed`: the tool printed output and the scorer read none of it as
//!   the function (`output_unparsable`, `output_has_no_function`). In list mode
//!   the harness reads the function list itself, so a damaged list is the
//!   `adapter` kind above, and a damaged track line is that track's failure
//!   (R1-R4, `export::standing`), not R5's.
//! * `no_output`: the run ended and gave nothing (no function with output; an
//!   empty function list). A function the tool answered with an error beside
//!   others with output does not fail the run.
//!
//! R5 needs no declaration (`export::Track` has no R5): every tool that runs
//! is in it. Analysis-only tools (`"decompile": false`) have no decompile mode
//! and are marked (D11). An engine is counted once (D12, owner decision): a
//! tool whose registry entry names an `engine` (r2dec: radare2) runs that
//! engine's analysis in list mode, so its list-mode runs are not R5 entries;
//! the engine's own entry (radare2 core) is, and is shown with no runs yet
//! when it has none, never with another entry's.
//!
//! This file is in `NON_SCORING` and not in `reuse::HARNESS` (D14): neither
//! `score::SCORER` nor the harness hash moves with it. R5 has its own id,
//! [`track_scorer_id`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::adapters::Usage;
use crate::boundaries::Row as BoundaryRow;
use crate::export::Track;
use crate::i18n::{tracks as tx, Lang, Place};
use crate::language::Language;
use crate::policy::ToolInfo;
use crate::report::{esc, num};
use crate::rows::{MetricStatus, Outcome, Row, Table};
use crate::speed::Timing;

/// The site directory of the tracks section, below a corpus's site path
/// (`ci/site_i18n.py` `TRACKS`, a reserved root name).
pub const SECTION: &str = "tracks";

/// The code R5's statuses and figures depend on outside SCORING: this file;
/// the timing lines (`speed.rs`); the registry rules (`policy.rs`); the
/// `Usage`, `SoloRerun` and solo-rerun contract of `adapters.rs` (its
/// `job_deadline` outcome, `needs_solo_rerun`); `export.rs` (`standing`,
/// `Track::ALL`); and `main.rs`, whole, for how `report` routes rows, timing
/// lines and boundary rows here and how `boundaries` writes a row's error.
/// What it reads from SCORING files (row fields, failure kinds, the boundary
/// row, the job deadline's text) and a language's own parser are in the
/// language's scorer id, which the track id contains.
const SOURCES: [(&str, &str); 6] = [
    ("r5.rs", include_str!("r5.rs")),
    ("speed.rs", include_str!("speed.rs")),
    ("policy.rs", include_str!("policy.rs")),
    ("adapters.rs", include_str!("adapters.rs")),
    ("export.rs", include_str!("export.rs")),
    ("main.rs", include_str!("main.rs")),
];

/// R5's own scorer id (D14): the scorer id of the rows' language
/// (`score::scorer_of`) and a hash of [`SOURCES`].
pub fn track_scorer_id(language: Language) -> String {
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
    format!("{}.r5+{hex}", crate::score::scorer_of(language))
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
    pub const LIST: [Mode; 2] = [Mode::ListAsBuilt, Mode::ListNoUnwind];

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

/// Why a run is `infrastructure_error` or `not_measured`, or why a run is not
/// charged to the tool.
pub const JOB_DEADLINE: &str = "job_deadline";
pub const UNREADABLE_OUTPUT: &str = "unreadable_output";
pub const KILL_BESIDE_OTHERS: &str = "kill_beside_others_not_rerun_alone";
pub const TIMEOUT_BESIDE_OTHERS: &str = "timeout_beside_others_not_rerun_alone";
pub const HIDDEN_KILL_BESIDE_OTHERS: &str = "crash_in_a_job_with_kills_not_rerun_alone";
pub const NO_ROWS: &str = "no_result_rows";
pub const NO_TIMING: &str = "no_timing_line";
pub const OUTPUT_NOT_PARSED: &str = "output_not_parsed_by_the_scorer";
pub const FIRST_RUN_REPLACED: &str = "first_run_beside_others_replaced_by_its_solo_rerun";

/// A function's final kind, from its row ([`row_kind`]): output the scorer
/// parsed as the function.
pub const CODE: &str = "code";
/// Output the scorer could not read as the function (`output_unparsable`,
/// `output_has_no_function`).
pub const UNREADABLE_C: &str = "unreadable_code";
/// Output the scorer never parsed (unscored before parsing).
pub const UNPARSED: &str = "unparsed_output";

/// (tool, project, arch, compiler, config, binary)
pub type BinaryKey = (String, String, String, String, String, String);
/// A run: its tool, mode and binary.
pub type RunKey = (String, Mode, String, String, String, String, String);

/// What one function's final row says about the tool's run: [`CODE`],
/// [`UNREADABLE_C`], [`UNPARSED`], the failure kind of a function without
/// output (`taxonomy::failure_kind`, `empty`, `abstain`) or [`JOB_DEADLINE`].
/// Readable or not is the scorer's verdict (its parse of the output in the
/// row's language), never a tag that was set before parsing. `None` for a row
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
        // unscored before the output was parsed (no line mapping, a truth
        // gap, no instruction index, a scorer panic): undecided
        Outcome::Unscored => Some(UNPARSED.into()),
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

/// A run with `jobs` binaries at once ran alone: J=1. An unrecorded J (0, a
/// boundary row from before `jobs` existed) counts as several, as
/// `evaluate.yml`'s kill marking counts it.
fn alone(jobs: u32) -> bool {
    jobs == 1
}

/// The status of a binary's decompile run from its functions' final kinds,
/// run with `jobs` binaries at once, in a job whose memory cap killed
/// something (`killed`).
fn classify(
    kinds: &BTreeMap<String, u64>,
    jobs: u32,
    killed: bool,
) -> (Status, Option<&'static str>) {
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
    // beside other binaries, a kill at the shared cap, a timeout on shared
    // CPUs and a crash after the cap killed something are not the tool's
    // until they happen alone (#114, `adapters::needs_solo_rerun`)
    if has("oom") {
        return if alone(jobs) {
            (Status::Oom, None)
        } else {
            (Status::InfrastructureError, Some(KILL_BESIDE_OTHERS))
        };
    }
    if has("timeout") {
        return if alone(jobs) {
            (Status::Timeout, None)
        } else {
            (Status::InfrastructureError, Some(TIMEOUT_BESIDE_OTHERS))
        };
    }
    if has("crash") {
        return if !alone(jobs) && killed {
            (Status::InfrastructureError, Some(HIDDEN_KILL_BESIDE_OTHERS))
        } else {
            (Status::Crash, None)
        };
    }
    if has(CODE) {
        return (Status::Ok, None);
    }
    if has(UNPARSED) {
        return (Status::NotMeasured, Some(OUTPUT_NOT_PARSED));
    }
    if has(UNREADABLE_C) {
        return (Status::Malformed, None);
    }
    (Status::NoOutput, None)
}

/// The status of a binary's decompile run: its timing line and its
/// functions' final kinds (`None`: no rows). Only the final, post-rerun
/// result is read; a solo rerun the job's deadline cut is FreshBench's.
pub fn decompile_status(
    t: &Timing,
    kinds: Option<&BTreeMap<String, u64>>,
    killed: bool,
) -> (Status, Option<&'static str>) {
    if t.solo_rerun
        .as_ref()
        .is_some_and(|s| s.outcome == "job_deadline")
    {
        return (Status::InfrastructureError, Some(JOB_DEADLINE));
    }
    match kinds {
        Some(k) => classify(k, t.jobs, killed),
        None => (Status::NotMeasured, Some(NO_ROWS)),
    }
}

/// The status of a list-mode run from its boundary row, in a job whose
/// memory cap killed something (`killed`). The boundary track has no solo
/// rerun yet: its runs beside others stay unjudged.
pub fn listing_status(r: &BoundaryRow, killed: bool) -> (Status, Option<&'static str>) {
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
    match (crate::taxonomy::failure_kind(e), alone(r.jobs)) {
        ("adapter", _) => (Status::InfrastructureError, Some(UNREADABLE_OUTPUT)),
        ("oom", true) => (Status::Oom, None),
        ("oom", false) => (Status::InfrastructureError, Some(KILL_BESIDE_OTHERS)),
        ("timeout", true) => (Status::Timeout, None),
        ("timeout", false) => (Status::InfrastructureError, Some(TIMEOUT_BESIDE_OTHERS)),
        (_, false) if killed => (Status::InfrastructureError, Some(HIDDEN_KILL_BESIDE_OTHERS)),
        _ => (Status::Crash, None),
    }
}

/// The job deadline's text (`dataset::is_job_deadline` reads it; a test
/// checks they agree).
const JOB_SPENT: &str = "the job's time budget is spent";

/// A failed list-mode call's text as the boundary row keeps it, at most about
/// `max` characters: the head, every phrase the failure's kind is read from
/// (`taxonomy::failure_kind`, `taxonomy::is_oom_kill`, the job deadline's
/// text) found anywhere in it, and its last line when that is the ending
/// `run_measured` puts on a failed call (`[signal: 9 (SIGKILL)]`, `[exit
/// status: …]`). That ending follows up to 2000 characters of the tool's
/// stderr, so a plain cut lost it and a kill read as a crash; the clipped
/// text is read as the whole one is, by `failure_kind` and by
/// `reuse::listing_reusable`.
pub fn clip_error(full: &str, max: usize) -> String {
    if full.chars().count() <= max {
        return full.to_string();
    }
    use crate::taxonomy::{is_oom_kill, MISSING, NOT_JSON, NO_OUTPUT, TIMEOUT};
    let mut marks: Vec<String> = Vec::new();
    if is_oom_kill(full) {
        if let Some(m) = ["signal: 9 (SIGKILL)", "exit status: 137", "exit status -9"]
            .into_iter()
            .find(|m| full.contains(m) && is_oom_kill(&format!("[{m}]")))
        {
            marks.push(format!("[{m}]"));
        }
    }
    for p in [TIMEOUT, MISSING, NO_OUTPUT, NOT_JSON, JOB_SPENT] {
        if full.contains(p) {
            marks.push(format!("[{p}]"));
        }
    }
    if let Some((_, last)) = full.rsplit_once('\n') {
        if last.starts_with('[') && last.ends_with(']') && last.chars().count() <= 80 {
            marks.push(last.to_string());
        }
    }
    let gap = " \u{2026} ";
    let room = marks.iter().map(|m| m.chars().count() + 3).sum::<usize>();
    let mut out: String = full
        .chars()
        .take(max.saturating_sub(room).max(40))
        .collect();
    for m in &marks {
        out.push_str(gap);
        out.push_str(m);
    }
    out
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
    /// rerun (as `speed` counts it); a failed list-mode run has none (cost
    /// unknown)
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
    /// runs of jobs whose memory cap killed something ([`killed_runs`])
    pub killed: &'a BTreeSet<RunKey>,
    pub registry: &'a BTreeMap<String, ToolInfo>,
    /// the tools the page shows (published ones)
    pub tools: &'a BTreeSet<String>,
    /// the rows' language: whose parser decided `malformed`
    pub language: Language,
}

fn analysis_only(registry: &BTreeMap<String, ToolInfo>, tool: &str) -> bool {
    registry.get(tool).is_some_and(|i| !i.decompile)
}

/// The engine whose entry counts `tool`'s list-mode runs, when it is
/// another registered tool's (D12).
fn engine_of<'a>(registry: &'a BTreeMap<String, ToolInfo>, tool: &str) -> Option<&'a str> {
    registry
        .get(tool)
        .and_then(|i| i.engine.as_deref())
        .filter(|e| *e != tool && registry.contains_key(*e))
}

/// The kill count of the artifact a result file is in: `oom-kills.txt` at its
/// root (`evaluate.yml`), the first number of each line summed.
fn kills_of(file: &Path, root: &Path) -> Result<u64> {
    for dir in file.ancestors().skip(1) {
        let f = dir.join("oom-kills.txt");
        if f.is_file() {
            let text =
                std::fs::read_to_string(&f).with_context(|| format!("read {}", f.display()))?;
            return Ok(text
                .lines()
                .filter_map(|l| l.split_whitespace().next()?.parse::<u64>().ok())
                .sum());
        }
        if dir == root {
            break;
        }
    }
    Ok(0)
}

/// The runs (timing lines and boundary rows under `paths`) of jobs whose
/// memory cap killed something: the fallback `reuse::mark_after_kills` uses
/// for a wrapper that hides its child's death behind a crash.
pub fn killed_runs(paths: &[PathBuf]) -> Result<BTreeSet<RunKey>> {
    let mut out = BTreeSet::new();
    for p in paths {
        let mut files = Vec::new();
        if p.is_dir() {
            crate::rows::walk_sorted(p, &mut |f| {
                if f.file_name().is_some_and(|n| n == "timing.jsonl")
                    || crate::boundaries::is_boundary_file(f)
                {
                    files.push(f.to_path_buf())
                }
            })?;
        } else {
            files.push(p.clone());
        }
        let root = if p.is_dir() {
            p.clone()
        } else {
            p.parent().and_then(Path::parent).unwrap_or(p).to_path_buf()
        };
        for f in files {
            if kills_of(&f, &root)? == 0 {
                continue;
            }
            if crate::boundaries::is_boundary_file(&f) {
                for b in crate::boundaries::load(&[&f])? {
                    if let Some(mode) = Mode::of_variant(&b.variant) {
                        out.insert((
                            b.tool, mode, b.project, b.arch, b.compiler, b.config, b.binary,
                        ));
                    }
                }
            } else {
                for t in crate::speed::load(&[&f])? {
                    if t.track == Mode::Decompile.as_str() {
                        out.insert((
                            t.tool,
                            Mode::Decompile,
                            t.project,
                            t.arch,
                            t.compiler,
                            t.config,
                            t.binary,
                        ));
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Every R5 entry, sorted, and the tools whose list-mode runs are counted
/// under their engine's entry, with that engine (D12).
pub fn entries(i: &Inputs) -> (Vec<Entry>, BTreeMap<String, String>) {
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
    let killed = |tool: &str, mode: Mode, p: &str, a: &str, c: &str, g: &str, b: &str| {
        i.killed.contains(&(
            tool.into(),
            mode,
            p.into(),
            a.into(),
            c.into(),
            g.into(),
            b.into(),
        ))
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
        let hit = killed(
            &t.tool,
            Mode::Decompile,
            &t.project,
            &t.arch,
            &t.compiler,
            &t.config,
            &t.binary,
        );
        let (status, reason) = decompile_status(t, i.outcomes.get(&k), hit);
        let mut usage = t.usage;
        let first_run = t.solo_rerun.as_ref().map(|s| {
            usage.add(&s.first_usage);
            classify(&s.first, s.first_jobs, s.kills > 0).0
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
    let mut engines = BTreeMap::new();
    for t in i.tools {
        if let Some(e) = engine_of(i.registry, t) {
            engines.insert(t.clone(), e.to_string());
        }
    }
    for b in i.boundaries {
        let Some(mode) = Mode::of_variant(&b.variant) else {
            continue;
        };
        // an engine's list mode is its own entry's, never another's
        if !i.tools.contains(&b.tool) || engine_of(i.registry, &b.tool).is_some() {
            continue;
        }
        let hit = killed(
            &b.tool,
            mode,
            &b.project,
            &b.arch,
            &b.compiler,
            &b.config,
            &b.binary,
        );
        let (status, reason) = listing_status(b, hit);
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
    (out, engines)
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

/// Median and max per binary, over the runs with a usage; `unknown_cost`
/// runs have none (a failed list-mode call) and are counted, not dropped.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Times {
    pub binaries: u64,
    pub unknown_cost: u64,
    pub median_cpu_s: Option<f64>,
    pub max_cpu_s: Option<f64>,
    pub median_wall_s: Option<f64>,
    pub max_wall_s: Option<f64>,
    pub median_rss_mb: Option<f64>,
    pub max_rss_mb: Option<f64>,
    #[serde(skip)]
    raw: Vec<Usage>,
}

impl Times {
    fn add(&mut self, u: Option<Usage>) {
        match u {
            Some(u) => self.raw.push(u),
            None => self.unknown_cost += 1,
        }
    }

    fn finish(&mut self) {
        // the quantile `speed` uses
        let q = |mut v: Vec<f64>, p: f64| {
            v.sort_by(f64::total_cmp);
            (!v.is_empty()).then(|| v[((v.len() - 1) as f64 * p).round() as usize])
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
    /// the tool has a row in the R5 table (a tool whose only runs are
    /// counted under its engine's entry has none)
    pub r5: bool,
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
                    r5: false,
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

/// A binary decompiled again alone: its first run and the solo result.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SoloAudit {
    pub tool: String,
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binary: String,
    pub first_run: Status,
    pub status: Status,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub track_scorer_id: String,
    pub scorer: String,
    pub language: Language,
    /// the order of the table, fixed before results (D8)
    pub headline: [&'static str; 2],
    pub tools: BTreeMap<String, ToolSummary>,
    pub capability: BTreeMap<String, MatrixRow>,
    /// tools whose list-mode runs are counted under their engine's entry
    /// (D12): tool -> engine
    pub engines: BTreeMap<String, String>,
    /// engine entries with no list-mode run at all (partial: no runs yet)
    pub engines_without_runs: Vec<String>,
    pub not_measured: u64,
    /// runs not charged to the tool, by why
    pub not_charged: BTreeMap<String, u64>,
    pub solo_reruns: Vec<SoloAudit>,
}

pub fn summarize(i: &Inputs) -> (Summary, Vec<Entry>) {
    let (entries, engines) = entries(i);
    let mut tools: BTreeMap<String, ToolSummary> = BTreeMap::new();
    let mut not_measured = 0;
    let mut not_charged: BTreeMap<String, u64> = BTreeMap::new();
    let mut solo_reruns = Vec::new();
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
        m.cost.add(e.usage);
        m.by_size
            .entry(e.size_band.to_string())
            .or_default()
            .add(e.usage);
        if let Some(first) = e.first_run {
            *not_charged.entry(FIRST_RUN_REPLACED.into()).or_insert(0) += 1;
            solo_reruns.push(SoloAudit {
                tool: e.tool.clone(),
                project: e.project.clone(),
                arch: e.arch.clone(),
                compiler: e.compiler.clone(),
                config: e.config.clone(),
                binary: e.binary.clone(),
                first_run: first,
                status: e.status,
            });
        }
        match e.status {
            Status::NotMeasured => not_measured += 1,
            Status::InfrastructureError => {
                *not_charged
                    .entry(e.reason.unwrap_or("").into())
                    .or_insert(0) += 1
            }
            _ => {}
        }
    }
    // an engine's own entry, with no runs yet: shown as such, never filled
    // with another entry's runs
    let mut engines_without_runs = Vec::new();
    for e in engines.values().collect::<BTreeSet<_>>() {
        let ts = tools.entry(e.clone()).or_insert_with(|| ToolSummary {
            analysis_only: analysis_only(i.registry, e),
            modes: BTreeMap::new(),
        });
        if Mode::LIST.iter().all(|m| !ts.modes.contains_key(m)) {
            for m in Mode::LIST {
                ts.modes.insert(m, ModeSummary::default());
            }
            engines_without_runs.push(e.clone());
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
    let shown: BTreeSet<String> = i
        .tools
        .iter()
        .cloned()
        .chain(engines.values().cloned())
        .collect();
    let mut capability = matrix(&shown, i.registry);
    for (t, row) in capability.iter_mut() {
        row.r5 = tools.contains_key(t);
    }
    let summary = Summary {
        track_scorer_id: track_scorer_id(i.language),
        scorer: crate::score::scorer_of(i.language),
        language: i.language,
        headline: ["failure_rate", "median_cpu_s_per_binary"],
        tools,
        capability,
        engines,
        engines_without_runs,
        not_measured,
        not_charged,
        solo_reruns,
    };
    (summary, entries)
}

/// Why the tracks pages are not written, when a run is `infrastructure_error`
/// (owner decision: only the tracks pages are refused; the decompilation
/// pages and `report`'s exit status are not affected). `None` when they are.
pub fn refusal(entries: &[Entry]) -> Option<String> {
    let mut bad: BTreeMap<(String, &'static str, &'static str), u64> = BTreeMap::new();
    for e in entries
        .iter()
        .filter(|e| e.status == Status::InfrastructureError)
    {
        *bad.entry((e.tool.clone(), e.mode.as_str(), e.reason.unwrap_or("")))
            .or_insert(0) += 1;
    }
    if bad.is_empty() {
        return None;
    }
    let n: u64 = bad.values().sum();
    let list: Vec<String> = bad
        .iter()
        .map(|((t, m, r), n)| format!("{t} {m}: {n} ({r})"))
        .collect();
    Some(format!(
        "R5: the tracks pages are not written: {n} runs are not charged to the tool (infrastructure_error, FreshBench's): {}; the decompilation pages are written as usual",
        list.join(", ")
    ))
}

/// A figure as the page shows it (one decimal) in tenths, so the order is
/// the one a reader sees: `format!` rounds half to even on the exact value,
/// which `f64::round` does not.
fn shown_tenths(x: f64) -> i64 {
    format!("{x:.1}")
        .parse::<f64>()
        .map_or(i64::MAX, |v| (v * 10.0).round() as i64)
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
        let rate = m.failure.rate.map_or(i64::MAX, |r| shown_tenths(100.0 * r));
        let cpu = m.cost.median_cpu_s.map_or(i64::MAX, shown_tenths);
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

fn opt1(x: Option<f64>) -> String {
    x.map_or_else(|| "-".into(), |v| format!("{v:.1}"))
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
        let r5 = match s.engines.get(t) {
            _ if row.r5 => tx::APPLIES.get(l).to_string(),
            Some(e) => tx::UNDER_ENGINE.fill(l, &[&esc(e)]),
            None => tx::NO_RUNS.get(l).to_string(),
        };
        let _ = write!(b, "<td data-i18n>{r5}</td></tr>");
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
    for (t, e) in &s.engines {
        let _ = write!(
            b,
            "<p class=mute>{}</p>",
            tx::ENGINE_ONCE.fill(l, &[&esc(t), &esc(e)])
        );
    }
    for e in &s.engines_without_runs {
        let _ = write!(
            b,
            "<p class=note>{}</p>",
            tx::ENGINE_NO_RUNS.fill(l, &[&esc(e)])
        );
    }
    if s.not_measured > 0 {
        let _ = write!(
            b,
            "<p class=note>{}</p>",
            tx::PARTIAL.fill(l, &[&num(s.not_measured)])
        );
    }
    let not_charged: u64 = s.not_charged.values().sum();
    if not_charged > 0 {
        let _ = write!(
            b,
            "<p class=mute>{}</p>",
            tx::NOT_CHARGED.fill(l, &[&num(not_charged), &esc(json)])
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
        "<table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th>",
        tx::MODE.get(l),
        tx::TOOL.get(l),
        tx::ROLE.get(l),
        tx::FAILURE_RATE.get(l),
        tx::MEDIAN_CPU.get(l),
        tx::MAX_CPU.get(l),
        tx::NO_COST.get(l)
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
            let rate = if m.runs == 0 {
                format!("<td data-i18n>{}</td>", tx::NO_RUNS.get(l))
            } else {
                format!("<td>{}</td>", rate_cell(Some(&m.failure)))
            };
            let _ = write!(
                b,
                "<tr><td>{}</td><td>{}</td><td data-i18n>{}</td>{rate}<td>{}</td><td>{}</td><td>{}</td>",
                mode.as_str(),
                esc(t),
                role(ts.analysis_only, l),
                opt1(m.cost.median_cpu_s),
                opt1(m.cost.max_cpu_s),
                num(m.cost.unknown_cost)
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
                    Some(x) if x.binaries + x.unknown_cost > 0 => {
                        let unknown = if x.unknown_cost > 0 {
                            format!(", +{} no cost", num(x.unknown_cost))
                        } else {
                            String::new()
                        };
                        let _ = write!(
                            bands_rows,
                            "<td>{} / {} <span class=mute>({}{unknown})</span></td>",
                            opt1(x.median_cpu_s),
                            opt1(x.max_cpu_s),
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
    let section: String = [dir.trim_matches('/'), SECTION]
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

    type F<'a> = (&'a str, &'a str, Option<&'a str>, &'a [&'a str]);

    /// Rows of one binary: (function, outcome, failure, tags).
    fn rows(table: &mut Table, tool: &str, binary: &str, fs: &[F]) {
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
                "r2dec":{"repo":"o/r2dec","engine":"radare2"},
                "radare2":{"repo":"o/radare2","decompile":false,"boundaries":false,"tracks":["callgraph","jumptables","xrefs"]},
                "reko":{"repo":"o/reko","decompile":false}}"#,
        )
        .unwrap()
    }

    fn run_killed(
        t: &[Timing],
        table: &Table,
        b: &[BoundaryRow],
        killed: &BTreeSet<RunKey>,
    ) -> (Summary, Vec<Entry>) {
        let reg = registry();
        let tools: BTreeSet<String> = reg.keys().cloned().collect();
        let o = outcomes(table);
        summarize(&Inputs {
            timings: t,
            outcomes: &o,
            boundaries: b,
            killed,
            registry: &reg,
            tools: &tools,
            language: Language::C,
        })
    }

    fn run(t: &[Timing], table: &Table, b: &[BoundaryRow]) -> (Summary, Vec<Entry>) {
        run_killed(t, table, b, &BTreeSet::new())
    }

    fn status_of<'a>(e: &'a [Entry], tool: &str, mode: Mode, binary: &str) -> &'a Entry {
        e.iter()
            .find(|e| e.tool == tool && e.mode == mode && e.binary == binary)
            .unwrap_or_else(|| panic!("no entry {tool} {mode:?} {binary}"))
    }

    const KILL: &str = "adapter failed: x\n[signal: 9 (SIGKILL)]";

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
                ("b", "scored", None, &[]),
            ],
        );
        let b = [
            boundary("t", "as-built", "killed", Some(KILL), 1),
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
        }
        for st in [Status::Oom, Status::Crash, Status::Timeout] {
            assert_eq!(st.metric(), MetricStatus::Fail);
        }
    }

    /// A kill marker at the end of a long stderr survives the row's 300
    /// characters: read as a kill, at J=1 the tool's, at J>1 not charged.
    #[test]
    fn a_kill_after_long_stderr_is_still_a_kill() {
        let stderr = "x".repeat(1500);
        for (full, kind) in [
            (
                format!("adapter failed: {stderr}\n[signal: 9 (SIGKILL)]"),
                "oom",
            ),
            (
                format!(
                    "adapter failed: radare2 exited (exit status -9) {stderr}\n[exit status: 1]"
                ),
                "oom",
            ),
            (
                format!("adapter failed: {stderr}\n[exit status: 137]"),
                "oom",
            ),
            (
                format!("adapter failed: {stderr}\n[signal: 11 (SIGSEGV)]"),
                "crash",
            ),
            (
                format!("adapter output is not JSON (function list): {stderr}"),
                "adapter",
            ),
            (
                format!("adapter failed: {stderr} timeout after 30s"),
                "timeout",
            ),
            (
                format!("timeout after 300s: {JOB_SPENT} {stderr}"),
                "timeout",
            ),
        ] {
            let clipped = clip_error(&full, 300);
            assert!(clipped.chars().count() <= 340, "{}", clipped.len());
            assert_eq!(crate::taxonomy::failure_kind(&full), kind);
            assert_eq!(crate::taxonomy::failure_kind(&clipped), kind, "{clipped}");
            assert_eq!(
                crate::dataset::is_job_deadline(&clipped),
                crate::dataset::is_job_deadline(&full)
            );
            for jobs in [1, 4] {
                assert_eq!(
                    crate::reuse::listing_reusable(Some(&clipped), jobs),
                    crate::reuse::listing_reusable(Some(&full), jobs),
                    "{kind} J={jobs}"
                );
            }
        }
        // a short text is kept as it is
        assert_eq!(clip_error(KILL, 300), KILL);
        assert!(crate::dataset::is_job_deadline(JOB_SPENT));
        let long = format!("adapter failed: {stderr}\n[signal: 9 (SIGKILL)]");
        let b = [
            boundary("t", "as-built", "alone", Some(&clip_error(&long, 300)), 1),
            boundary("t", "as-built", "beside", Some(&clip_error(&long, 300)), 4),
        ];
        let (_, e) = run(&[], &Table::new(), &b);
        assert_eq!(
            status_of(&e, "t", Mode::ListAsBuilt, "alone").status,
            Status::Oom
        );
        let beside = status_of(&e, "t", Mode::ListAsBuilt, "beside");
        assert_eq!(
            (beside.status, beside.reason),
            (Status::InfrastructureError, Some(KILL_BESIDE_OTHERS))
        );
    }

    #[test]
    fn no_output_malformed_and_output_never_parsed() {
        let t = timings(
            &[
                timing("t", "silent", 1, ""),
                timing("t", "garbage", 1, ""),
                timing("t", "unmapped", 1, ""),
            ]
            .concat(),
        );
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
        // output that maps to no instruction is never parsed: neither ok nor
        // malformed
        rows(
            &mut table,
            "t",
            "unmapped",
            &[
                ("a", "unscored", None, &["no_line_mappings"]),
                ("b", "unscored", None, &["output_unparsable"]),
            ],
        );
        let mut b0 = boundary("t", "as-built", "silent", None, 1);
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
        let u = status_of(&e, "t", Mode::Decompile, "unmapped");
        assert_eq!(
            (u.status, u.reason),
            (Status::NotMeasured, Some(OUTPUT_NOT_PARSED))
        );
        assert_eq!(
            status_of(&e, "t", Mode::ListAsBuilt, "silent").status,
            Status::NoOutput
        );
    }

    #[test]
    fn a_deadline_cut_or_unreadable_output_is_an_infrastructure_error_and_refuses_the_pages() {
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
        // never the tool's: out of the rate, counted as not charged
        assert_eq!(s.tools["t"].modes[&Mode::Decompile].failure.measured, 1);
        assert_eq!(s.not_charged[JOB_DEADLINE], 3);
        assert_eq!(s.not_charged[UNREADABLE_OUTPUT], 2);
        let why = refusal(&e).unwrap();
        assert!(why.contains("5 runs are not charged"), "{why}");
        let fine: Vec<Entry> = e.into_iter().filter(|x| x.binary == "fine").collect();
        assert!(refusal(&fine).is_none());
    }

    #[test]
    fn a_failure_beside_others_is_charged_only_when_the_solo_rerun_fails_too() {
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
                // killed beside others, never rerun alone (data from before #114)
                timing("t", "never-alone", 3, ""),
                // a timeout, and a crash in a job whose cap killed, beside others
                // and never rerun alone
                timing("t", "slow-beside", 3, ""),
                timing("t", "crash-beside", 3, ""),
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
        rows(
            &mut table,
            "t",
            "slow-beside",
            &[("a", "no_output", Some("timeout"), &[])],
        );
        rows(
            &mut table,
            "t",
            "crash-beside",
            &[("a", "no_output", Some("crash"), &[])],
        );
        // the boundary track has no solo rerun: a kill, a timeout or (in a job
        // whose cap killed something) a crash beside others stays unjudged; a
        // row without `jobs` ran beside an unknown number
        let crash = "adapter failed: Segmentation fault\n[signal: 11 (SIGSEGV)]";
        let b = [
            boundary("t", "as-built", "k4", Some(KILL), 4),
            boundary("t", "as-built", "k1", Some(KILL), 1),
            boundary("t", "as-built", "k0", Some(KILL), 0),
            boundary("t", "as-built", "t4", Some("timeout after 1800s"), 4),
            boundary("t", "as-built", "c4-killed-job", Some(crash), 4),
            boundary("t", "as-built", "c4", Some(crash), 4),
            boundary("t", "as-built", "c1-killed-job", Some(crash), 1),
        ];
        let mut killed: BTreeSet<RunKey> = ["c4-killed-job", "c1-killed-job"]
            .into_iter()
            .map(|b| {
                (
                    "t".into(),
                    Mode::ListAsBuilt,
                    "p".into(),
                    "x86_64".into(),
                    "gcc".into(),
                    "O0".into(),
                    b.into(),
                )
            })
            .collect();
        killed.insert((
            "t".into(),
            Mode::Decompile,
            "p".into(),
            "x86_64".into(),
            "gcc".into(),
            "O0".into(),
            "crash-beside".into(),
        ));
        let (s, e) = run_killed(&t, &table, &b, &killed);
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
        let st = |m, b| {
            let x = status_of(&e, "t", m, b);
            (x.status, x.reason)
        };
        let infra = |r| (Status::InfrastructureError, Some(r));
        assert_eq!(
            st(Mode::Decompile, "never-alone"),
            infra(KILL_BESIDE_OTHERS)
        );
        assert_eq!(
            st(Mode::Decompile, "slow-beside"),
            infra(TIMEOUT_BESIDE_OTHERS)
        );
        assert_eq!(
            st(Mode::Decompile, "crash-beside"),
            infra(HIDDEN_KILL_BESIDE_OTHERS)
        );
        assert_eq!(st(Mode::ListAsBuilt, "k4"), infra(KILL_BESIDE_OTHERS));
        assert_eq!(st(Mode::ListAsBuilt, "k0"), infra(KILL_BESIDE_OTHERS));
        assert_eq!(st(Mode::ListAsBuilt, "k1"), (Status::Oom, None));
        assert_eq!(st(Mode::ListAsBuilt, "t4"), infra(TIMEOUT_BESIDE_OTHERS));
        assert_eq!(
            st(Mode::ListAsBuilt, "c4-killed-job"),
            infra(HIDDEN_KILL_BESIDE_OTHERS)
        );
        assert_eq!(st(Mode::ListAsBuilt, "c4"), (Status::Crash, None));
        assert_eq!(
            st(Mode::ListAsBuilt, "c1-killed-job"),
            (Status::Crash, None)
        );
        let m = &s.tools["t"].modes[&Mode::Decompile];
        assert_eq!((m.failure.failed, m.failure.measured), (1, 2));
        // the not-charged runs are counted, and the solo reruns kept for audit
        assert_eq!(s.not_charged[FIRST_RUN_REPLACED], 2);
        assert_eq!(s.not_charged[KILL_BESIDE_OTHERS], 3);
        assert_eq!(s.not_charged[TIMEOUT_BESIDE_OTHERS], 2);
        assert_eq!(s.not_charged[HIDDEN_KILL_BESIDE_OTHERS], 2);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["solo_reruns"].as_array().unwrap().len(), 2);
        assert_eq!(json["solo_reruns"][0]["first_run"], "infrastructure_error");
        assert_eq!(json["solo_reruns"][0]["binary"], "failed-alone");
    }

    /// A job's kill count is read from `oom-kills.txt` at the root of its
    /// artifact; the runs of a job without one are not suspects.
    #[test]
    fn killed_runs_come_from_the_artifacts_kill_count() {
        let d = tempfile::tempdir().unwrap();
        let put = |p: std::path::PathBuf, text: String| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let row = |b: &str| {
            serde_json::to_string(&boundary("t", "as-built", b, Some(KILL), 4)).unwrap() + "\n"
        };
        put(
            d.path().join("bound-a/boundaries/t-as-built.jsonl"),
            row("x"),
        );
        put(d.path().join("bound-a/oom-kills.txt"), "2\n1\n".into());
        put(
            d.path().join("bound-b/boundaries/t-as-built.jsonl"),
            row("y"),
        );
        put(
            d.path().join("bound-c/boundaries/t-as-built.jsonl"),
            row("z"),
        );
        put(d.path().join("bound-c/oom-kills.txt"), "0\n".into());
        put(
            d.path().join("eval-a/results/t/gcc-O0/p/timing.jsonl"),
            timing("t", "w", 3, ""),
        );
        put(d.path().join("eval-a/oom-kills.txt"), "1\n".into());
        let k = killed_runs(&[d.path().to_path_buf()]).unwrap();
        let bins: Vec<(Mode, &str)> = k.iter().map(|r| (r.1, r.6.as_str())).collect();
        assert_eq!(bins, [(Mode::Decompile, "w"), (Mode::ListAsBuilt, "x")]);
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

    /// D12 (owner): radare2 core's own list-mode runs are the engine's one R5
    /// entry; r2dec's list mode is the same engine and is out; r2dec keeps
    /// its decompile mode.
    #[test]
    fn the_radare2_engine_is_counted_once_under_its_own_entry() {
        let t = timings(&timing("r2dec", "x", 1, ""));
        let mut table = Table::new();
        rows(&mut table, "r2dec", "x", &[("a", "scored", None, &[])]);
        let b = [
            boundary("r2dec", "as-built", "x", None, 1),
            boundary("r2dec", "no-unwind", "x", None, 1),
            boundary("radare2", "as-built", "x", None, 1),
            boundary("radare2", "no-unwind", "x", Some("timeout after 1800s"), 1),
        ];
        let (s, e) = run(&t, &table, &b);
        let modes = |tool: &str| -> Vec<Mode> {
            e.iter()
                .filter(|x| x.tool == tool)
                .map(|x| x.mode)
                .collect()
        };
        assert_eq!(modes("r2dec"), [Mode::Decompile]);
        assert_eq!(modes("radare2"), [Mode::ListAsBuilt, Mode::ListNoUnwind]);
        assert_eq!(
            s.engines,
            [("r2dec".to_string(), "radare2".to_string())].into()
        );
        assert!(s.engines_without_runs.is_empty());
        // the matrix's R5 cell is a row of the table for both
        assert!(s.capability["radare2"].r5 && s.capability["r2dec"].r5);
        assert_eq!(
            participants(&s.capability, Track::Xrefs),
            ["radare2".to_string()].into()
        );
        let html = render(&s, Lang::En, "r5.json");
        assert!(html.contains(&tx::ENGINE_ONCE.fill(Lang::En, &["r2dec", "radare2"])));
        assert!(html.contains("<td>boundaries as-built</td><td>radare2</td>"));
        assert!(!html.contains("<td>boundaries as-built</td><td>r2dec</td>"));
    }

    /// Without a radare2 run the engine's row says so, and r2dec's list-mode
    /// runs never stand in for it.
    #[test]
    fn an_engine_without_runs_is_partial_and_never_filled_with_another_entrys() {
        let b = [
            boundary("r2dec", "as-built", "x", None, 1),
            boundary("r2dec", "no-unwind", "x", Some(KILL), 1),
        ];
        let (s, e) = run(&[], &Table::new(), &b);
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(s.engines_without_runs, ["radare2".to_string()]);
        let r = &s.tools["radare2"];
        assert!(r.analysis_only);
        for m in Mode::LIST {
            assert_eq!(r.modes[&m].runs, 0);
            assert_eq!(r.modes[&m].cost.median_cpu_s, None);
        }
        assert!(s.capability["radare2"].r5);
        for l in Lang::ALL {
            let html = render(&s, l, "r5.json");
            assert!(html.contains(&format!(
                "<td>boundaries as-built</td><td>radare2</td><td data-i18n>{}</td><td data-i18n>{}</td>",
                tx::ANALYSIS_ONLY.get(l),
                tx::NO_RUNS.get(l)
            )));
            assert!(html.contains(&tx::ENGINE_NO_RUNS.fill(l, &["radare2"])));
        }
    }

    /// The matrix's R5 cell says what is true: a row, the engine it is
    /// counted under, or no runs.
    #[test]
    fn the_matrix_r5_cell_matches_the_table() {
        let reg = registry();
        let tools: BTreeSet<String> = ["r2dec", "t", "u"].map(String::from).into();
        let t = timings(&timing("t", "x", 1, ""));
        let mut table = Table::new();
        rows(&mut table, "t", "x", &[("a", "scored", None, &[])]);
        let o = outcomes(&table);
        let b = [boundary("r2dec", "as-built", "x", None, 1)];
        let (s, _) = summarize(&Inputs {
            timings: &t,
            outcomes: &o,
            boundaries: &b,
            killed: &BTreeSet::new(),
            registry: &reg,
            tools: &tools,
            language: Language::C,
        });
        assert!(s.capability["t"].r5 && !s.capability["u"].r5 && !s.capability["r2dec"].r5);
        let html = render(&s, Lang::En, "r5.json");
        let cell = |tool: &str| {
            let row = &html[html.find(&format!("<tr><td>{tool}</td>")).unwrap()..];
            let row = &row[..row.find("</tr>").unwrap()];
            row.rsplit("<td data-i18n>")
                .next()
                .unwrap()
                .trim_end_matches("</td>")
                .to_string()
        };
        assert_eq!(cell("t"), "applies");
        assert_eq!(cell("u"), "no runs yet");
        assert_eq!(cell("r2dec"), "under radare2");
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
            let r: F = if ok {
                ("f", "scored", None, &[])
            } else {
                ("f", "no_output", Some("crash"), &[])
            };
            rows(&mut table, tool, bin, &[r]);
        }
        let s = summary_of(&lines, &table, &["a", "b", "c"]);
        assert_eq!(order(&s, Mode::Decompile), ["c", "a", "b"]);
        assert_eq!(s.headline, ["failure_rate", "median_cpu_s_per_binary"]);
        let html = render(&s, Lang::En, "r5.json");
        let at = |t: &str| {
            html.find(&format!("<td>decompile</td><td>{t}</td>"))
                .unwrap()
        };
        assert!(at("c") < at("a") && at("a") < at("b"));
    }

    fn summary_of(lines: &str, table: &Table, names: &[&str]) -> Summary {
        let mut reg = registry();
        for t in names {
            reg.insert(
                t.to_string(),
                serde_json::from_str(r#"{"repo":"o/x"}"#).unwrap(),
            );
        }
        let tools: BTreeSet<String> = names.iter().map(|s| s.to_string()).collect();
        let o = outcomes(table);
        let t = timings(lines);
        summarize(&Inputs {
            timings: &t,
            outcomes: &o,
            boundaries: &[],
            killed: &BTreeSet::new(),
            registry: &reg,
            tools: &tools,
            language: Language::C,
        })
        .0
    }

    /// Ties are as the page shows them: one decimal, rounded half to even on
    /// the exact value (`format!`), never `f64::round`'s half away from zero.
    #[test]
    fn the_order_ties_on_the_figures_as_shown() {
        // rate: 1 of 16 is 6.25 %, shown 6.2 %, which ties with 1 of 16.13...;
        // b fails 1 of 16 (6.2 % as shown) with less CPU, a fails 31 of 500
        // (6.2 %): tied on the rate shown, so CPU decides and b is first
        let mut lines = String::new();
        let mut table = Table::new();
        for i in 0..500 {
            let bin = format!("a{i}");
            lines += &timing("a", &bin, 1, "").replace("\"cpu_s\":1.0", "\"cpu_s\":2.0");
            let r: F = if i < 31 {
                ("f", "no_output", Some("crash"), &[])
            } else {
                ("f", "scored", None, &[])
            };
            rows(&mut table, "a", &bin, &[r]);
        }
        for i in 0..16 {
            let bin = format!("b{i}");
            lines += &timing("b", &bin, 1, "");
            let r: F = if i < 1 {
                ("f", "no_output", Some("crash"), &[])
            } else {
                ("f", "scored", None, &[])
            };
            rows(&mut table, "b", &bin, &[r]);
        }
        let s = summary_of(&lines, &table, &["a", "b"]);
        assert_eq!(format!("{:.1}", 100.0 / 16.0), "6.2");
        assert_eq!(order(&s, Mode::Decompile), ["b", "a"]);
        // CPU: medians 0.25 (shown 0.2) and 0.2 tie as shown, so the name decides
        let mut lines = String::new();
        let mut table = Table::new();
        for (tool, cpu) in [("x", "0.25"), ("y", "0.2")] {
            lines +=
                &timing(tool, "z", 1, "").replace("\"cpu_s\":1.0", &format!("\"cpu_s\":{cpu}"));
            rows(&mut table, tool, "z", &[("f", "scored", None, &[])]);
        }
        let s = summary_of(&lines, &table, &["x", "y"]);
        assert_eq!(format!("{:.1}", 0.25), "0.2");
        assert_eq!(order(&s, Mode::Decompile), ["x", "y"]);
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
        assert!(refusal(&e).is_none());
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
            let mut r = boundary("u", "as-built", bin, None, 1);
            r.counts.truth = truth;
            b.push(r);
        }
        let t = timings(&lines);
        let (s, e) = run(&t, &table, &b);
        let m = &s.tools["t"].modes[&Mode::Decompile];
        assert_eq!(
            (m.by_size["0-9"].median_cpu_s, m.by_size["0-9"].max_cpu_s),
            (Some(2.0), Some(3.0))
        );
        assert_eq!(m.by_size[">999"].binaries, 1);
        // the quantile `speed` uses: of an even count, the upper middle
        assert_eq!(
            (m.cost.median_cpu_s, m.cost.max_cpu_s),
            (Some(3.0), Some(50.0))
        );
        assert_eq!(size_band(None), "unknown");
        assert_eq!(status_of(&e, "t", Mode::Decompile, "l").size_band, ">999");
    }

    /// A failed list-mode run has no recorded cost: it is counted, shown as
    /// such, and the medians are of the runs with one; with none they are
    /// null, never 0.
    #[test]
    fn a_failed_listing_is_a_run_of_unknown_cost() {
        let mut b = Vec::new();
        for i in 0..9 {
            b.push(boundary("t", "as-built", &format!("ok{i}"), None, 1));
        }
        b.push(boundary(
            "t",
            "as-built",
            "slow",
            Some("timeout after 1800s"),
            1,
        ));
        b.push(boundary(
            "u",
            "as-built",
            "slow",
            Some("timeout after 1800s"),
            1,
        ));
        let (s, _) = run(&[], &Table::new(), &b);
        let m = &s.tools["t"].modes[&Mode::ListAsBuilt];
        assert_eq!((m.runs, m.cost.binaries, m.cost.unknown_cost), (10, 9, 1));
        assert_eq!(m.cost.max_cpu_s, Some(2.5));
        let u = &s.tools["u"].modes[&Mode::ListAsBuilt].cost;
        assert_eq!(
            (u.unknown_cost, u.median_cpu_s, u.max_cpu_s),
            (1, None, None)
        );
        let json = serde_json::to_value(&s).unwrap();
        assert!(
            json["tools"]["u"]["modes"]["boundaries as-built"]["cost"]["median_cpu_s"].is_null()
        );
        let html = render(&s, Lang::En, "r5.json");
        assert!(
            html.contains("<td>2.5</td><td>2.5</td><td>1</td>"),
            "the runs-without-cost column"
        );
        assert!(html.contains("<td>2.5 / 2.5 <span class=mute>(9, +1 no cost)</span></td>"));
        assert!(html.contains("<td>boundaries as-built</td><td>u</td><td data-i18n>decompiler</td><td>100.0% (1 of 1)</td><td>-</td><td>-</td><td>1</td>"));
    }

    /// For another language, R5's id and scorer are that language's: its
    /// parser decided `malformed`.
    #[test]
    fn the_track_id_is_the_rows_languages() {
        let c = track_scorer_id(Language::C);
        let cpp = track_scorer_id(Language::Cpp);
        assert!(
            c.starts_with(&format!("{}.r5+", crate::score::SCORER)),
            "{c}"
        );
        assert!(
            cpp.starts_with(&format!("{}.r5+", crate::score::scorer_of(Language::Cpp))),
            "{cpp}"
        );
        assert_ne!(c, cpp);
        assert_eq!(c.rsplit('+').next(), cpp.rsplit('+').next());
        let reg = registry();
        let (s, _) = summarize(&Inputs {
            timings: &[],
            outcomes: &BTreeMap::new(),
            boundaries: &[],
            killed: &BTreeSet::new(),
            registry: &reg,
            tools: &BTreeSet::new(),
            language: Language::Cpp,
        });
        assert_eq!(
            (s.track_scorer_id, s.scorer),
            (cpp, crate::score::scorer_of(Language::Cpp))
        );
        // the id reads every file it names
        let names: Vec<&str> = SOURCES.iter().map(|s| s.0).collect();
        for f in ["adapters.rs", "export.rs", "main.rs", "r5.rs"] {
            assert!(names.contains(&f), "{f}");
        }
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
    /// page's own nav name the section the same way, and the section's
    /// directory is the one `ci/site_i18n.py` reserves.
    #[test]
    fn the_tab_the_page_and_the_reserved_name_agree() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../site-bootstrap/i18n.json")).unwrap();
        for (l, code) in [(Lang::En, "en"), (Lang::Ko, "ko"), (Lang::Zh, "zh")] {
            assert_eq!(table[code]["tracks_link"], tx::NAV.get(l));
        }
        let py = include_str!("../../../ci/site_i18n.py");
        let value = py
            .lines()
            .find_map(|l| l.strip_prefix("TRACKS = "))
            .expect("ci/site_i18n.py defines TRACKS");
        assert_eq!(value.trim().trim_matches('"'), SECTION);
        let files = site(&run(&[], &Table::new(), &[]).0, "");
        assert!(files
            .iter()
            .all(|(p, _)| p.split('/').any(|c| c == SECTION)));
    }

    #[test]
    fn row_kinds_follow_the_scorers_parse() {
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
                ("f", "unscored", None, &["output_unparsable"]),
            ],
        );
        let k: Vec<Option<String>> = table.values().map(|per| row_kind(&per["t"])).collect();
        let s = |x: &str| Some(x.to_string());
        assert_eq!(
            k,
            [
                s(CODE),
                s(UNPARSED),
                s(JOB_DEADLINE),
                s("abstain"),
                s("empty"),
                s(UNREADABLE_C)
            ]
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
