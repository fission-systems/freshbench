//! The RE tool tracks, base against head: what a tool does under the
//! decompiler, compared between two runs of one tool.
//!
//! `docs/rfc-re-tool-tracks.md` measures a tool by more than its decompiled
//! text: whether it ran at all and what it cost (R5), and which functions it
//! lists (the boundary track every R-track export rides on). The leaderboard
//! shows those for one run. A developer asks something else: *did my change
//! make the tool crash on a binary it used to read, lose function starts it used
//! to find, or get twice as slow?* This module answers that from the same rows
//! the leaderboard reads, base against head, without a second scorer.
//!
//! * **It re-implements nothing.** A run's status is [`crate::r5::entries`]
//!   (`ok`, `crash`, `timeout`, `oom`, `no_output`, `malformed`,
//!   `infrastructure_error`, `not_measured`), read from a side's decompile
//!   rows, timing lines and boundary rows exactly as the tracks page reads them.
//!   The boundary counts are the boundary row's own.
//! * **A run that was not the tool's is no verdict.** `infrastructure_error`
//!   and `not_measured` on either side leave the run in the table as "no claim":
//!   a deadline that cut a job is not a regression of the tool.
//! * **Counts, not rates.** Function starts found, and function starts that are
//!   right, are compared as integers of one binary (the truth is the same on
//!   both sides, or the pair is no verdict). Precision is compared as exact
//!   cross-multiplied fractions. Nothing is averaged over binaries.
//! * **Cost is reported and never judged.** Wall time and peak memory are
//!   noisy; they are compared only when both runs succeeded under the same
//!   number of jobs, and a move of at least 1.5 times and an absolute floor is
//!   `uncertain` in either direction. It is never a regression and never an
//!   improvement.
//! * **No composite.** Every metric keeps its own verdict and its own count.
//! * **R1-R3 are declared, not compared.** Their scores need the truth packs
//!   (`re-truth`), which a sample run does not hold. The delta says which tracks
//!   the registry lists for the tool and that this page does not compare them;
//!   it never fills in a number for them.
//!
//! A sample result: the delta is marked `sample`, the publication gate refuses
//! it. NON_SCORING: reads rows, writes a view.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::adapters::Usage;
use crate::boundaries::Row as BoundaryRow;
use crate::metric_delta::{Counts, V};
use crate::policy::ToolInfo;
use crate::r5::{Entry, Mode, Status};

pub const FORMAT: &str = "freshbench-re-tracks-delta/1";

/// A cost moves when it changes by at least this factor ...
pub const COST_RATIO: f64 = 1.5;
/// ... and by at least this much in absolute terms (seconds of wall time).
pub const COST_MIN_WALL_S: f64 = 2.0;
/// ... (megabytes of peak resident memory).
pub const COST_MIN_RSS_MB: f64 = 128.0;

// ---- what one side holds ---------------------------------------------------

/// The runs of one side: every R5 entry and boundary row of a sample's work
/// directory (`rows/`, `bound/`, `root/results/`, as `sample run` leaves it).
pub struct Side {
    pub entries: Vec<Entry>,
    pub boundaries: Vec<BoundaryRow>,
    pub tools: BTreeSet<String>,
}

/// Read one side from a sample's work directory.
pub fn load_side(dir: &Path, registry: &BTreeMap<String, ToolInfo>) -> Result<Side> {
    ensure!(dir.is_dir(), "{} is not a directory", dir.display());
    let bound = dir.join("bound");
    let boundaries = if bound.is_dir() {
        crate::boundaries::load(&[&bound])?
    } else {
        Vec::new()
    };
    let timing_dirs: Vec<PathBuf> = [dir.join("root").join("results"), bound]
        .into_iter()
        .filter(|d| d.is_dir())
        .collect();
    let timings = crate::speed::load(&timing_dirs)?;
    let rows = dir.join("rows");
    let table = if rows.is_dir() {
        crate::rows::load_table(&rows)?
    } else {
        Default::default()
    };
    if timings.is_empty() && boundaries.is_empty() {
        bail!(
            "{}: no boundary rows (bound/) and no timing lines (root/results/): not a sample's work directory",
            dir.display()
        );
    }
    let outcomes = crate::r5::outcomes(&table);
    let killed = crate::r5::killed_runs(&timing_dirs)?;
    let tools: BTreeSet<String> = table
        .values()
        .flat_map(|m| m.keys().cloned())
        .chain(boundaries.iter().map(|r| r.tool.clone()))
        .chain(timings.iter().map(|r| r.tool.clone()))
        .collect();
    let (entries, _engines) = crate::r5::entries(&crate::r5::Inputs {
        timings: &timings,
        outcomes: &outcomes,
        boundaries: &boundaries,
        killed: &killed,
        registry,
        tools: &tools,
        language: crate::language::Language::C,
    });
    Ok(Side {
        entries,
        boundaries,
        tools,
    })
}

// ---- the delta ------------------------------------------------------------

/// What one side did on one run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunSide {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    pub jobs: u32,
    /// list-mode runs: what the boundary row counted
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<Boundary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boundary {
    /// functions of the truth
    pub truth: u64,
    /// function starts the tool listed
    pub found: u64,
    /// ... that are a true function's start
    pub start_match: u64,
    /// ... whose end is the true end too
    pub exact: u64,
    pub stripped_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binary: String,
    pub base: RunSide,
    pub head: RunSide,
    /// the worst verdict over the metrics
    pub verdict: V,
    /// regressed on one metric and improved on another
    pub mixed: bool,
    /// every metric that did not stay unchanged or unmeasured
    pub metrics: BTreeMap<String, V>,
}

impl Run {
    /// project, arch, compiler, config, binary, as one label
    pub fn label(&self) -> String {
        format!(
            "{} · {} {} {} · {}",
            self.project, self.arch, self.compiler, self.config, self.binary
        )
    }
}

/// Totals over the runs both sides have.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub base_wall_s: f64,
    pub head_wall_s: f64,
    /// largest peak resident memory of any run
    pub base_peak_rss_mb: f64,
    pub head_peak_rss_mb: f64,
    /// boundary counts over the runs whose truth is the same on both sides
    pub truth: u64,
    pub base_found: u64,
    pub head_found: u64,
    pub base_start_match: u64,
    pub head_start_match: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModeDelta {
    /// runs both sides have
    pub compared: usize,
    /// runs only the base has / only the head has: never in a verdict
    pub only_base: usize,
    pub only_head: usize,
    /// metric -> verdict counts
    pub metrics: BTreeMap<String, Counts>,
    /// status of the base -> status of the head, for runs whose status moved
    pub status_moves: BTreeMap<String, usize>,
    pub totals: Totals,
    /// runs with a metric that moved, worst first
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ToolDelta {
    /// tracks the registry lists for the tool (RFC D6)
    pub declared: Vec<String>,
    /// the tool does not decompile (`"decompile": false`)
    pub analysis_only: bool,
    /// mode -> delta
    pub modes: BTreeMap<String, ModeDelta>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TracksDelta {
    pub format: String,
    /// always true: a sample result, never published
    pub sample: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    pub tools: BTreeMap<String, ToolDelta>,
    /// tools only one side ran: never compared
    pub only_base: Vec<String>,
    pub only_head: Vec<String>,
}

// ---- judging ---------------------------------------------------------------

fn parse_status(s: &str) -> Option<Status> {
    Status::ALL.iter().copied().find(|x| x.as_str() == s)
}

/// A run that passed and now fails is a regression; the reverse an
/// improvement; failing both times is unchanged (what it failed with is shown,
/// not judged). A run that was not the tool's (an infrastructure error, a run
/// nobody could read) on either side is no claim.
pub fn status_verdict(b: Status, h: Status) -> V {
    use crate::rows::MetricStatus as M;
    match (b.metric(), h.metric()) {
        (M::Pass, M::Pass) | (M::Fail, M::Fail) => V::Unchanged,
        (M::Pass, M::Fail) => V::Regressed,
        (M::Fail, M::Pass) => V::Improved,
        _ => V::Unmeasured,
    }
}

fn cmp_up(b: u64, h: u64) -> V {
    match h.cmp(&b) {
        std::cmp::Ordering::Greater => V::Improved,
        std::cmp::Ordering::Less => V::Regressed,
        std::cmp::Ordering::Equal => V::Unchanged,
    }
}

/// The function starts the head found, against the base's, of one binary.
/// The binary and its truth must be the same, or nothing is claimed.
pub fn start_recall_verdict(b: &Boundary, h: &Boundary) -> V {
    if b.stripped_sha256 != h.stripped_sha256 || b.truth != h.truth {
        return V::Unmeasured;
    }
    cmp_up(b.start_match, h.start_match)
}

/// The share of listed starts that are right, as exact fractions
/// `start_match / found` (cross-multiplied). Undefined when a side listed
/// nothing.
pub fn start_precision_verdict(b: &Boundary, h: &Boundary) -> V {
    if b.stripped_sha256 != h.stripped_sha256 || b.truth != h.truth {
        return V::Unmeasured;
    }
    if b.found == 0 || h.found == 0 {
        return V::Unmeasured;
    }
    let l = h.start_match as u128 * b.found as u128;
    let r = b.start_match as u128 * h.found as u128;
    match l.cmp(&r) {
        std::cmp::Ordering::Greater => V::Improved,
        std::cmp::Ordering::Less => V::Regressed,
        std::cmp::Ordering::Equal => V::Unchanged,
    }
}

/// Starts whose end is right too.
pub fn exact_verdict(b: &Boundary, h: &Boundary) -> V {
    if b.stripped_sha256 != h.stripped_sha256 || b.truth != h.truth {
        return V::Unmeasured;
    }
    cmp_up(b.exact, h.exact)
}

/// A cost that moved by [`COST_RATIO`] and at least `floor`, in either direction.
/// Never a regression: wall time and memory are noisy.
pub fn cost_verdict(b: f64, h: f64, floor: f64) -> V {
    let moved = |a: f64, z: f64| z >= a * COST_RATIO && z - a >= floor;
    if moved(b, h) || moved(h, b) {
        V::Uncertain
    } else {
        V::Unchanged
    }
}

/// The verdicts of one run, every metric apart.
pub fn judge(b: &RunSide, h: &RunSide) -> BTreeMap<String, V> {
    let mut m = BTreeMap::new();
    let (sb, sh) = (parse_status(&b.status), parse_status(&h.status));
    let status = match (sb, sh) {
        (Some(x), Some(y)) => status_verdict(x, y),
        _ => V::Unmeasured,
    };
    m.insert("run".to_string(), status);
    let ok = |s: Option<Status>| s == Some(Status::Ok);
    if let (Some(x), Some(y)) = (&b.boundary, &h.boundary) {
        if ok(sb) && ok(sh) {
            m.insert("starts.found".to_string(), start_recall_verdict(x, y));
            m.insert(
                "starts.precision".to_string(),
                start_precision_verdict(x, y),
            );
            m.insert("starts.exact".to_string(), exact_verdict(x, y));
        }
    }
    if ok(sb) && ok(sh) && b.jobs == h.jobs && b.jobs > 0 {
        if let (Some(x), Some(y)) = (b.usage, h.usage) {
            m.insert(
                "cost.wall".to_string(),
                cost_verdict(x.wall_s, y.wall_s, COST_MIN_WALL_S),
            );
            m.insert(
                "cost.memory".to_string(),
                cost_verdict(x.max_rss_mb, y.max_rss_mb, COST_MIN_RSS_MB),
            );
        }
    }
    m
}

// ---- comparing the sides ---------------------------------------------------

type Key = (String, String, String, String, String);

fn key_of(e: &Entry) -> Key {
    (
        e.project.clone(),
        e.arch.clone(),
        e.compiler.clone(),
        e.config.clone(),
        e.binary.clone(),
    )
}

fn boundary_of(rows: &[BoundaryRow], e: &Entry) -> Option<Boundary> {
    let variant = e.mode.as_str().strip_prefix("boundaries ")?;
    rows.iter()
        .find(|r| {
            r.tool == e.tool
                && r.variant == variant
                && (&r.project, &r.arch, &r.compiler, &r.config, &r.binary)
                    == (&e.project, &e.arch, &e.compiler, &e.config, &e.binary)
        })
        .filter(|r| r.error.is_none())
        .map(|r| Boundary {
            truth: r.counts.truth,
            found: r.counts.found,
            start_match: r.counts.start_match,
            exact: r.counts.exact,
            stripped_sha256: r.stripped_sha256.clone(),
        })
}

fn run_side(rows: &[BoundaryRow], e: &Entry) -> RunSide {
    RunSide {
        status: e.status.as_str().to_string(),
        reason: e.reason.map(str::to_string),
        usage: e.usage,
        jobs: e.jobs,
        boundary: boundary_of(rows, e),
    }
}

/// The verdict of a run: the worst of the metrics that claim something.
fn finish_run(key: Key, b: RunSide, h: RunSide) -> (Run, BTreeMap<String, V>) {
    let all = judge(&b, &h);
    let kept: BTreeMap<String, V> = all
        .iter()
        .filter(|(_, v)| matches!(v, V::Regressed | V::Improved | V::Uncertain))
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    let verdict = kept.values().copied().min().unwrap_or(V::Unchanged);
    let mixed =
        kept.values().any(|v| *v == V::Regressed) && kept.values().any(|v| *v == V::Improved);
    let (project, arch, compiler, config, binary) = key;
    (
        Run {
            project,
            arch,
            compiler,
            config,
            binary,
            base: b,
            head: h,
            verdict,
            mixed,
            metrics: kept,
        },
        all,
    )
}

fn fold_mode(tool: &str, mode: Mode, base: &Side, head: &Side) -> ModeDelta {
    let pick = |s: &Side| -> BTreeMap<Key, usize> {
        s.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.tool == tool && e.mode == mode)
            .map(|(i, e)| (key_of(e), i))
            .collect()
    };
    let (bi, hi) = (pick(base), pick(head));
    let mut d = ModeDelta {
        only_base: bi.keys().filter(|k| !hi.contains_key(*k)).count(),
        only_head: hi.keys().filter(|k| !bi.contains_key(*k)).count(),
        ..ModeDelta::default()
    };
    for (key, &i) in &bi {
        let Some(&j) = hi.get(key) else { continue };
        let (eb, eh) = (&base.entries[i], &head.entries[j]);
        let (sb, sh) = (
            run_side(&base.boundaries, eb),
            run_side(&head.boundaries, eh),
        );
        d.compared += 1;
        if sb.status != sh.status {
            *d.status_moves
                .entry(format!("{} → {}", sb.status, sh.status))
                .or_insert(0) += 1;
        }
        if let (Some(x), Some(y)) = (sb.usage, sh.usage) {
            d.totals.base_wall_s += x.wall_s;
            d.totals.head_wall_s += y.wall_s;
            d.totals.base_peak_rss_mb = d.totals.base_peak_rss_mb.max(x.max_rss_mb);
            d.totals.head_peak_rss_mb = d.totals.head_peak_rss_mb.max(y.max_rss_mb);
        }
        if let (Some(x), Some(y)) = (&sb.boundary, &sh.boundary) {
            if x.stripped_sha256 == y.stripped_sha256 && x.truth == y.truth {
                d.totals.truth += x.truth;
                d.totals.base_found += x.found;
                d.totals.head_found += y.found;
                d.totals.base_start_match += x.start_match;
                d.totals.head_start_match += y.start_match;
            }
        }
        let (run, all) = finish_run(key.clone(), sb, sh);
        for (name, v) in all {
            d.metrics.entry(name).or_default().add(v);
        }
        if !run.metrics.is_empty() || run.base.status != run.head.status {
            d.runs.push(run);
        }
    }
    d.metrics = d
        .metrics
        .into_iter()
        .map(|(k, c)| (k, c.finish()))
        .collect();
    d.runs.sort_by_key(|a| (a.verdict, !a.mixed, a.label()));
    d
}

/// Compare two sides. With `tool`, only that tool; else every tool both ran.
pub fn compare(
    base: &Side,
    head: &Side,
    registry: &BTreeMap<String, ToolInfo>,
    tool: Option<&str>,
) -> Result<TracksDelta> {
    let in_scope = |t: &&String| tool.is_none_or(|x| x == t.as_str());
    let both: Vec<&String> = base
        .tools
        .intersection(&head.tools)
        .filter(in_scope)
        .collect();
    if let Some(t) = tool {
        ensure!(
            base.tools.contains(t) && head.tools.contains(t),
            "{t} is not in both sides (base has: {}; head has: {})",
            join(&base.tools),
            join(&head.tools)
        );
    }
    ensure!(
        !both.is_empty(),
        "the sides share no tool (base has: {}; head has: {})",
        join(&base.tools),
        join(&head.tools)
    );
    let mut tools = BTreeMap::new();
    for t in both {
        let info = registry.get(t);
        let mut td = ToolDelta {
            declared: info
                .map(|i| i.tracks.iter().map(|x| x.as_str().to_string()).collect())
                .unwrap_or_default(),
            analysis_only: info.is_some_and(|i| !i.decompile),
            modes: BTreeMap::new(),
        };
        for mode in Mode::ALL {
            let m = fold_mode(t, mode, base, head);
            if m.compared + m.only_base + m.only_head > 0 {
                td.modes.insert(mode.as_str().to_string(), m);
            }
        }
        tools.insert(t.clone(), td);
    }
    let only = |a: &BTreeSet<String>, b: &BTreeSet<String>| -> Vec<String> {
        a.difference(b)
            .filter(|t| tool.is_none_or(|x| x == t.as_str()))
            .cloned()
            .collect()
    };
    Ok(TracksDelta {
        format: FORMAT.to_string(),
        sample: true,
        tool: tool.map(str::to_string),
        tools,
        only_base: only(&base.tools, &head.tools),
        only_head: only(&head.tools, &base.tools),
    })
}

fn join(s: &BTreeSet<String>) -> String {
    if s.is_empty() {
        "nothing".into()
    } else {
        s.iter().cloned().collect::<Vec<_>>().join(", ")
    }
}

/// Read, compare, and check the two directories.
pub fn compute(
    base: &Path,
    head: &Path,
    registry: &BTreeMap<String, ToolInfo>,
    tool: Option<&str>,
) -> Result<TracksDelta> {
    compare(
        &load_side(base, registry)?,
        &load_side(head, registry)?,
        registry,
        tool,
    )
}

/// Read a `re-tracks-delta.json`.
pub fn read(path: &Path) -> Result<TracksDelta> {
    let d: TracksDelta = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("{}: not a tracks delta", path.display()))?;
    ensure!(
        d.format == FORMAT,
        "{}: format {} is not {FORMAT}",
        path.display(),
        d.format
    );
    ensure!(d.sample, "{}: not a sample result", path.display());
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(truth: u64, found: u64, start_match: u64, exact: u64) -> Boundary {
        Boundary {
            truth,
            found,
            start_match,
            exact,
            stripped_sha256: "aa".into(),
        }
    }

    fn side(status: &str, jobs: u32, wall: f64, rss: f64, boundary: Option<Boundary>) -> RunSide {
        RunSide {
            status: status.into(),
            reason: None,
            usage: Some(Usage {
                wall_s: wall,
                cpu_s: wall,
                max_rss_mb: rss,
            }),
            jobs,
            boundary,
        }
    }

    #[test]
    fn a_pass_that_now_fails_is_a_regression_and_the_reverse_an_improvement() {
        assert_eq!(status_verdict(Status::Ok, Status::Crash), V::Regressed);
        assert_eq!(status_verdict(Status::Ok, Status::Timeout), V::Regressed);
        assert_eq!(status_verdict(Status::Oom, Status::Ok), V::Improved);
        assert_eq!(status_verdict(Status::Ok, Status::Ok), V::Unchanged);
        // failing both times is not a verdict on the change, however it fails
        assert_eq!(status_verdict(Status::Crash, Status::Timeout), V::Unchanged);
    }

    #[test]
    fn a_run_that_was_not_the_tools_is_never_a_verdict() {
        for s in [Status::InfrastructureError, Status::NotMeasured] {
            assert_eq!(status_verdict(Status::Ok, s), V::Unmeasured);
            assert_eq!(status_verdict(s, Status::Ok), V::Unmeasured);
            assert_eq!(status_verdict(s, Status::Crash), V::Unmeasured);
        }
    }

    #[test]
    fn found_starts_are_compared_as_integers_of_one_binary() {
        assert_eq!(
            start_recall_verdict(&b(10, 9, 8, 6), &b(10, 9, 7, 6)),
            V::Regressed
        );
        assert_eq!(
            start_recall_verdict(&b(10, 9, 8, 6), &b(10, 9, 9, 6)),
            V::Improved
        );
        assert_eq!(
            start_recall_verdict(&b(10, 9, 8, 6), &b(10, 9, 8, 6)),
            V::Unchanged
        );
        // another binary, or another truth: nothing is claimed
        let mut other = b(10, 9, 9, 6);
        other.stripped_sha256 = "bb".into();
        assert_eq!(start_recall_verdict(&b(10, 9, 8, 6), &other), V::Unmeasured);
        assert_eq!(
            start_recall_verdict(&b(10, 9, 8, 6), &b(11, 9, 9, 6)),
            V::Unmeasured
        );
    }

    #[test]
    fn precision_is_an_exact_fraction_and_listing_nothing_is_no_claim() {
        // 8/9 against 8/10: more wrong starts listed
        assert_eq!(
            start_precision_verdict(&b(10, 9, 8, 0), &b(10, 10, 8, 0)),
            V::Regressed
        );
        // 8/10 against 9/10
        assert_eq!(
            start_precision_verdict(&b(10, 10, 8, 0), &b(10, 10, 9, 0)),
            V::Improved
        );
        // 1/3 against 2/6 is the same fraction
        assert_eq!(
            start_precision_verdict(&b(10, 3, 1, 0), &b(10, 6, 2, 0)),
            V::Unchanged
        );
        assert_eq!(
            start_precision_verdict(&b(10, 0, 0, 0), &b(10, 5, 5, 0)),
            V::Unmeasured
        );
        assert_eq!(
            start_precision_verdict(&b(10, 5, 5, 0), &b(10, 0, 0, 0)),
            V::Unmeasured
        );
    }

    #[test]
    fn a_head_that_finds_more_starts_and_lists_more_wrong_ones_is_mixed() {
        let m = judge(
            &side("ok", 1, 1.0, 10.0, Some(b(100, 90, 80, 60))),
            &side("ok", 1, 1.0, 10.0, Some(b(100, 120, 85, 60))),
        );
        assert_eq!(m["starts.found"], V::Improved);
        assert_eq!(m["starts.precision"], V::Regressed);
        let (run, _) = finish_run(
            (
                "p".into(),
                "x86_64".into(),
                "clang".into(),
                "O2".into(),
                "bin".into(),
            ),
            side("ok", 1, 1.0, 10.0, Some(b(100, 90, 80, 60))),
            side("ok", 1, 1.0, 10.0, Some(b(100, 120, 85, 60))),
        );
        assert!(run.mixed);
        assert_eq!(run.verdict, V::Regressed);
    }

    #[test]
    fn cost_is_uncertain_in_either_direction_and_never_a_verdict() {
        // 1.5x and 2 s: moved
        assert_eq!(cost_verdict(10.0, 15.0, COST_MIN_WALL_S), V::Uncertain);
        assert_eq!(cost_verdict(15.0, 10.0, COST_MIN_WALL_S), V::Uncertain);
        // doubling a 0.2 s run is below the floor
        assert_eq!(cost_verdict(0.2, 0.4, COST_MIN_WALL_S), V::Unchanged);
        // 40 % slower is not enough
        assert_eq!(cost_verdict(10.0, 14.0, COST_MIN_WALL_S), V::Unchanged);
        let m = judge(
            &side("ok", 1, 10.0, 100.0, None),
            &side("ok", 1, 100.0, 5000.0, None),
        );
        assert_eq!(m["cost.wall"], V::Uncertain);
        assert_eq!(m["cost.memory"], V::Uncertain);
        assert!(!m.values().any(|v| *v == V::Regressed));
    }

    #[test]
    fn cost_is_compared_only_between_successful_runs_under_the_same_jobs() {
        let slow = |jobs, status| side(status, jobs, 100.0, 10.0, None);
        let fast = |jobs, status| side(status, jobs, 10.0, 10.0, None);
        assert!(!judge(&fast(1, "ok"), &slow(4, "ok")).contains_key("cost.wall"));
        assert!(!judge(&fast(0, "ok"), &slow(0, "ok")).contains_key("cost.wall"));
        assert!(!judge(&fast(1, "ok"), &slow(1, "crash")).contains_key("cost.wall"));
        assert!(judge(&fast(1, "ok"), &slow(1, "ok")).contains_key("cost.wall"));
    }

    #[test]
    fn boundaries_of_a_failed_run_are_not_compared() {
        // the base listed fewer, but the head crashed: the run's own verdict
        // says so and no starts metric claims anything from a crash
        let m = judge(
            &side("ok", 1, 1.0, 1.0, Some(b(10, 5, 5, 5))),
            &side("crash", 1, 1.0, 1.0, None),
        );
        assert_eq!(m["run"], V::Regressed);
        assert!(!m.contains_key("starts.found"));
    }
}
