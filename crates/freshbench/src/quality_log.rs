//! The quality log: how one tool's quality vector moved, commit by commit.
//!
//! `sample diff` answers "what did this change do" against one base. A quality
//! that erodes by a hair per commit never fails that question, and nobody sees
//! it until the total is large. The log keeps one **record** per commit (the
//! numbers of the tool's rows file at that commit) so the trend and the drift
//! since a chosen commit can be read off a page.
//!
//! * **A vector, never a score.** A record holds each metric on its own
//!   (coverage, the rate of rows that pass each status, the GED mean and p95,
//!   the recall of each kind of recovered text). Nothing is summed, weighted or
//!   ranked, and a step is judged per metric: a commit that improved one metric
//!   and worsened another is both, never a net.
//! * **Only comparable steps are judged.** Two records compare when they have
//!   the same scorer and the same set of rows. Across a scorer or sample change
//!   the page marks a break and judges nothing across it. When the *scored* rows
//!   differ (the tool scored more or fewer functions) the GED mean is over
//!   other functions, so the point is drawn hollow and the page says so.
//! * **It reads no clock.** A date is text the caller gives; the commit is a
//!   name, not something FreshBench resolves. The order is the order of `add`.
//! * **One tool, one log, a sample result.** The log is marked `sample`; the
//!   publication gate refuses what is built from it.
//!
//! NON_SCORING: reads rows, writes a log and a view.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::metric_delta::{recovery_of, RECOVERY_KINDS};
use crate::rows::{MetricStatus, Outcome, Row};

pub const FORMAT: &str = "freshbench-quality-log/1";

/// Which way is better.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Higher,
    Lower,
}

/// How a metric's value is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// a fraction shown as a percentage
    Rate,
    /// a GED, in edits
    Ged,
}

/// Every metric of a record, in the order the page shows them:
/// (name, label, direction, unit).
pub const METRICS: [(&str, &str, Dir, Unit); 14] = [
    ("coverage", "Rows scored", Dir::Higher, Unit::Rate),
    ("pass.ged", "Perfect CFG (GED 0)", Dir::Higher, Unit::Rate),
    (
        "pass.joern_ged",
        "Perfect Joern graph",
        Dir::Higher,
        Unit::Rate,
    ),
    ("pass.types", "Types perfect", Dir::Higher, Unit::Rate),
    (
        "pass.recompile",
        "Recompiles exactly",
        Dir::Higher,
        Unit::Rate,
    ),
    ("pass.strict", "Strict pass", Dir::Higher, Unit::Rate),
    ("mean_ged", "Mean GED", Dir::Lower, Unit::Ged),
    ("ged_p95", "GED p95", Dir::Lower, Unit::Ged),
    ("mean_joern_ged", "Mean Joern GED", Dir::Lower, Unit::Ged),
    (
        "recall.constants",
        "Constants kept",
        Dir::Higher,
        Unit::Rate,
    ),
    ("recall.strings", "Strings kept", Dir::Higher, Unit::Rate),
    ("recall.calls", "Calls kept", Dir::Higher, Unit::Rate),
    (
        "recall.call_args",
        "Call arguments kept",
        Dir::Higher,
        Unit::Rate,
    ),
    (
        "recall.members",
        "Member accesses kept",
        Dir::Higher,
        Unit::Rate,
    ),
];

/// One commit's numbers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// the commit as the caller names it (a sha, a tag); unique in the log
    pub commit: String,
    /// shown on the page; the short commit unless given
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    pub scorer: String,
    pub rows: u64,
    pub scored: u64,
    /// fingerprint of the set of rows: records of other rows are not comparable
    pub rows_id: String,
    /// fingerprint of the set of rows that were scored: a GED mean over other
    /// rows is not a like-for-like step
    pub scored_id: String,
    /// metric name -> value (None: nothing to measure, e.g. no recovery truth)
    pub values: BTreeMap<String, Option<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QualityLog {
    pub format: String,
    /// always true: built from sample rows, never published
    pub sample: bool,
    pub tool: String,
    pub records: Vec<Record>,
}

impl QualityLog {
    pub fn new(tool: &str) -> Self {
        Self {
            format: FORMAT.to_string(),
            sample: true,
            tool: tool.to_string(),
            records: Vec::new(),
        }
    }
}

pub fn read(path: &Path) -> Result<QualityLog> {
    let l: QualityLog = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("{}: not a quality log", path.display()))?;
    ensure!(
        l.format == FORMAT,
        "{}: format {} is not {FORMAT}",
        path.display(),
        l.format
    );
    ensure!(l.sample, "{}: not a sample log", path.display());
    Ok(l)
}

pub fn write_log(l: &QualityLog, path: &Path) -> Result<()> {
    if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(l)?)
        .with_context(|| format!("write {}", path.display()))
}

/// A commit is a name: no whitespace, no control characters, bounded.
fn check_name(what: &str, s: &str) -> Result<()> {
    ensure!(!s.trim().is_empty(), "{what} is empty");
    ensure!(
        s.chars().count() <= 80,
        "{what} is longer than 80 characters"
    );
    ensure!(
        s.chars().all(|c| !c.is_whitespace() && !c.is_control()),
        "{what} has whitespace or a control character"
    );
    Ok(())
}

fn fingerprint<'a>(keys: impl Iterator<Item = &'a String>) -> String {
    let mut h = Sha256::new();
    for k in keys {
        h.update(k.as_bytes());
        h.update(b"\n");
    }
    let d = h.finalize();
    d.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().fold(0.0, |a, x| a + x) / v.len() as f64)
}

/// The tool, scorer and record of a rows file at `commit`.
pub fn record_of(
    rows: &[Row],
    commit: &str,
    label: Option<&str>,
    date: Option<&str>,
) -> Result<(String, Record)> {
    check_name("the commit", commit)?;
    ensure!(!rows.is_empty(), "no rows: nothing to record");
    let tool = rows[0].tool.clone();
    let scorer = rows[0].scorer.clone();
    ensure!(
        rows.iter().all(|r| r.tool == tool),
        "rows of several tools: one record holds one tool"
    );
    ensure!(
        rows.iter().all(|r| r.scorer == scorer),
        "rows of several scorers: one record holds one scorer"
    );
    let mut keys: Vec<String> = rows.iter().map(|r| r.key.to_string()).collect();
    keys.sort();
    ensure!(
        keys.windows(2).all(|w| w[0] != w[1]),
        "a row is there twice"
    );
    let mut scored_keys: Vec<String> = rows
        .iter()
        .filter(|r| r.outcome == Outcome::Scored)
        .map(|r| r.key.to_string())
        .collect();
    scored_keys.sort();

    let n = rows.len() as f64;
    let mut values: BTreeMap<String, Option<f64>> = BTreeMap::new();
    values.insert("coverage".into(), Some(scored_keys.len() as f64 / n));
    let pass = |f: fn(&crate::rows::Statuses) -> MetricStatus| {
        rows.iter()
            .filter(|r| f(&r.status()) == MetricStatus::Pass)
            .count() as f64
            / n
    };
    values.insert("pass.ged".into(), Some(pass(|s| s.ged)));
    values.insert("pass.joern_ged".into(), Some(pass(|s| s.joern_ged)));
    values.insert("pass.types".into(), Some(pass(|s| s.types)));
    values.insert("pass.recompile".into(), Some(pass(|s| s.recompile)));
    values.insert("pass.strict".into(), Some(pass(|s| s.strict)));

    let mut ged: Vec<f64> = rows
        .iter()
        .filter_map(|r| r.ged.as_ref().map(|g| g.value))
        .collect();
    ged.sort_by(f64::total_cmp);
    values.insert("mean_ged".into(), mean(&ged));
    values.insert("ged_p95".into(), crate::sample_diff::percentile(&ged, 0.95));
    let joern: Vec<f64> = rows
        .iter()
        .filter_map(|r| r.joern_ged.as_ref().map(|g| g.value))
        .collect();
    values.insert("mean_joern_ged".into(), mean(&joern));
    for kind in RECOVERY_KINDS {
        let (mut truth, mut matched) = (0u64, 0u64);
        for r in rows {
            if let Some(x) = recovery_of(r, kind) {
                truth += x.truth as u64;
                matched += x.matched as u64;
            }
        }
        values.insert(
            format!("recall.{kind}"),
            (truth > 0).then(|| matched as f64 / truth as f64),
        );
    }
    let label = match label.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => l.to_string(),
        None => commit.chars().take(10).collect(),
    };
    Ok((
        tool,
        Record {
            commit: commit.to_string(),
            label,
            date: date.map(|d| d.trim().to_string()).filter(|d| !d.is_empty()),
            scorer,
            rows: rows.len() as u64,
            scored: scored_keys.len() as u64,
            rows_id: fingerprint(keys.iter()),
            scored_id: fingerprint(scored_keys.iter()),
            values,
        },
    ))
}

/// Append a record. A commit is there once, and a log holds one tool.
pub fn add(log: &mut QualityLog, tool: &str, r: Record) -> Result<()> {
    if log.records.is_empty() && log.tool.is_empty() {
        log.tool = tool.to_string();
    }
    ensure!(
        log.tool == tool,
        "the log is of {}, these rows are of {tool}: one log holds one tool",
        log.tool
    );
    if log.records.iter().any(|x| x.commit == r.commit) {
        bail!("the log already has commit {}", r.commit);
    }
    if log.records.iter().any(|x| x.label == r.label) {
        bail!(
            "the log already has a record labelled {}: pass --label",
            r.label
        );
    }
    log.records.push(r);
    Ok(())
}

// ---- reading the trend ----------------------------------------------------

/// What a step between two records did to one metric.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Worse,
    Better,
    Same,
    /// no judgement: a scorer or sample change in between, or no value
    NotComparable,
    /// a mean over the scored rows, and other rows were scored: it is an
    /// average of other functions, so it is not judged (a function that drops
    /// out of the scored set would otherwise look like an improvement)
    OtherRows,
}

/// The metrics that are over the rows a tool *scored*: their population moves
/// with the tool's coverage. The rates over all rows and the recalls over the
/// source's own text do not.
pub fn over_scored_rows(metric: &str) -> bool {
    matches!(metric, "mean_ged" | "ged_p95" | "mean_joern_ged")
}

pub fn direction(metric: &str) -> Dir {
    METRICS
        .iter()
        .find(|m| m.0 == metric)
        .map_or(Dir::Higher, |m| m.2)
}

/// Whether two records may be judged against each other.
pub fn comparable(a: &Record, b: &Record) -> bool {
    a.scorer == b.scorer && a.rows_id == b.rows_id
}

/// The step of `metric` from `a` to `b` (exact values: a scorer is
/// deterministic, so any difference is a difference).
pub fn step(metric: &str, a: &Record, b: &Record) -> Step {
    if !comparable(a, b) {
        return Step::NotComparable;
    }
    let (Some(Some(x)), Some(Some(y))) = (a.values.get(metric), b.values.get(metric)) else {
        return Step::NotComparable;
    };
    if over_scored_rows(metric) && a.scored_id != b.scored_id {
        return Step::OtherRows;
    }
    if (x - y).abs() < 1e-12 {
        return Step::Same;
    }
    let up = y > x;
    match (direction(metric), up) {
        (Dir::Higher, true) | (Dir::Lower, false) => Step::Better,
        _ => Step::Worse,
    }
}

/// The metrics a commit made worse and better than its predecessor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves {
    pub worse: Vec<&'static str>,
    pub better: Vec<&'static str>,
    /// the step is not comparable (a scorer or row-set change)
    pub broken: bool,
    /// the scored rows differ: the GED means are over other functions and are
    /// not judged
    pub other_scored_rows: bool,
}

pub fn moves(prev: &Record, cur: &Record) -> Moves {
    let mut m = Moves {
        broken: !comparable(prev, cur),
        ..Moves::default()
    };
    m.other_scored_rows = !m.broken && prev.scored_id != cur.scored_id;
    for (name, _, _, _) in METRICS {
        match step(name, prev, cur) {
            Step::Worse => m.worse.push(name),
            Step::Better => m.better.push(name),
            _ => {}
        }
    }
    m
}

/// The records from the last break on: the run the drift is measured over.
pub fn current_run(log: &QualityLog) -> &[Record] {
    let r = &log.records;
    let start = (1..r.len())
        .rev()
        .find(|i| !comparable(&r[*i - 1], &r[*i]))
        .unwrap_or(0);
    &r[start..]
}

/// One metric over the current run.
#[derive(Clone, Debug, PartialEq)]
pub struct Drift {
    pub metric: &'static str,
    pub first: Option<f64>,
    pub latest: Option<f64>,
    /// the whole run: first record against the latest
    pub net: Step,
    pub worse_steps: usize,
    pub better_steps: usize,
    pub steps: usize,
}

pub fn drift(log: &QualityLog) -> Vec<Drift> {
    let run = current_run(log);
    METRICS
        .iter()
        .map(|(name, _, _, _)| {
            let (first, latest) = (run.first(), run.last());
            let get = |r: Option<&Record>| r.and_then(|r| r.values.get(*name).copied().flatten());
            let mut d = Drift {
                metric: name,
                first: get(first),
                latest: get(latest),
                net: match (first, latest) {
                    (Some(a), Some(b)) if run.len() > 1 => step(name, a, b),
                    _ => Step::NotComparable,
                },
                worse_steps: 0,
                better_steps: 0,
                steps: run.len().saturating_sub(1),
            };
            for w in run.windows(2) {
                match step(name, &w[0], &w[1]) {
                    Step::Worse => d.worse_steps += 1,
                    Step::Better => d.better_steps += 1,
                    _ => {}
                }
            }
            d
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(
        commit: &str,
        scorer: &str,
        rows_id: &str,
        scored_id: &str,
        v: &[(&str, f64)],
    ) -> Record {
        Record {
            commit: commit.into(),
            label: commit.into(),
            date: None,
            scorer: scorer.into(),
            rows: 10,
            scored: 9,
            rows_id: rows_id.into(),
            scored_id: scored_id.into(),
            values: v.iter().map(|(k, x)| (k.to_string(), Some(*x))).collect(),
        }
    }

    #[test]
    fn a_step_is_judged_by_the_direction_of_its_metric() {
        let a = rec("a", "s", "r", "x", &[("mean_ged", 5.0), ("pass.ged", 0.5)]);
        let b = rec("b", "s", "r", "x", &[("mean_ged", 6.0), ("pass.ged", 0.6)]);
        assert_eq!(
            step("mean_ged", &a, &b),
            Step::Worse,
            "a higher GED is worse"
        );
        assert_eq!(
            step("pass.ged", &a, &b),
            Step::Better,
            "a higher rate is better"
        );
        assert_eq!(step("mean_ged", &a, &a), Step::Same);
        assert_eq!(
            step("recall.calls", &a, &b),
            Step::NotComparable,
            "no value"
        );
    }

    #[test]
    fn a_commit_that_helped_one_metric_and_hurt_another_is_both_and_never_a_net() {
        let a = rec("a", "s", "r", "x", &[("mean_ged", 5.0), ("pass.ged", 0.5)]);
        let b = rec("b", "s", "r", "x", &[("mean_ged", 6.0), ("pass.ged", 0.6)]);
        let m = moves(&a, &b);
        assert_eq!(m.worse, ["mean_ged"]);
        assert_eq!(m.better, ["pass.ged"]);
    }

    #[test]
    fn nothing_is_judged_across_a_scorer_or_a_row_set_change() {
        let a = rec("a", "s1", "r", "x", &[("mean_ged", 5.0)]);
        let other_scorer = rec("b", "s2", "r", "x", &[("mean_ged", 9.0)]);
        let other_rows = rec("c", "s1", "r2", "x", &[("mean_ged", 9.0)]);
        for b in [&other_scorer, &other_rows] {
            assert_eq!(step("mean_ged", &a, b), Step::NotComparable);
            let m = moves(&a, b);
            assert!(m.broken && m.worse.is_empty() && m.better.is_empty());
        }
    }

    #[test]
    fn a_mean_over_other_scored_rows_is_not_judged_but_a_rate_over_all_rows_is() {
        let a = rec("a", "s", "r", "x", &[("mean_ged", 5.0), ("pass.ged", 0.5)]);
        let b = rec("b", "s", "r", "y", &[("mean_ged", 1.0), ("pass.ged", 0.4)]);
        let m = moves(&a, &b);
        assert!(m.other_scored_rows && !m.broken);
        // the mean "improved" only because other functions were scored
        assert_eq!(step("mean_ged", &a, &b), Step::OtherRows);
        assert!(m.better.is_empty(), "{m:?}");
        // the rate has the same denominator on both sides
        assert_eq!(m.worse, ["pass.ged"]);
    }

    #[test]
    fn the_drift_is_measured_from_the_last_break() {
        let log = QualityLog {
            records: vec![
                rec("a", "s1", "r", "x", &[("mean_ged", 1.0)]),
                rec("b", "s2", "r", "x", &[("mean_ged", 5.0)]),
                rec("c", "s2", "r", "x", &[("mean_ged", 6.0)]),
                rec("d", "s2", "r", "x", &[("mean_ged", 5.5)]),
            ],
            ..QualityLog::new("t")
        };
        assert_eq!(current_run(&log).len(), 3);
        let d = drift(&log);
        let g = d.iter().find(|d| d.metric == "mean_ged").unwrap();
        assert_eq!((g.first, g.latest), (Some(5.0), Some(5.5)));
        assert_eq!(g.net, Step::Worse, "net worse since the break");
        assert_eq!((g.worse_steps, g.better_steps, g.steps), (1, 1, 2));
    }

    #[test]
    fn a_log_is_of_one_tool_and_a_commit_is_there_once() {
        let mut l = QualityLog::new("t");
        let r = rec("a", "s", "r", "x", &[]);
        add(&mut l, "t", r.clone()).unwrap();
        assert!(add(&mut l, "t", r.clone())
            .unwrap_err()
            .to_string()
            .contains("already has commit"));
        let other = rec("b", "s", "r", "x", &[]);
        assert!(add(&mut l, "u", other.clone())
            .unwrap_err()
            .to_string()
            .contains("one tool"));
        let mut same_label = other;
        same_label.label = "a".into();
        assert!(add(&mut l, "t", same_label)
            .unwrap_err()
            .to_string()
            .contains("labelled"));
    }

    #[test]
    fn commit_names_are_names() {
        assert!(check_name("c", "abc123").is_ok());
        assert!(check_name("c", "a b").is_err());
        assert!(check_name("c", "").is_err());
        assert!(check_name("c", "a\nb").is_err());
        assert!(check_name("c", &"x".repeat(81)).is_err());
    }

    #[test]
    fn every_metric_has_a_direction_and_none_is_listed_twice() {
        let mut names: Vec<&str> = METRICS.iter().map(|m| m.0).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), METRICS.len());
        assert_eq!(direction("mean_ged"), Dir::Lower);
        assert_eq!(direction("coverage"), Dir::Higher);
    }
}
