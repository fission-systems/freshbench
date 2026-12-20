//! `metric-delta.json`: what changed between two runs of one tool, metric by
//! metric and function by function (`freshbench sample diff`, tool CI).
//!
//! The gate of `sample_diff` answers one question (did the GED or the types of a
//! row get worse?). A developer needs the vector: *which* metric moved, on *which*
//! functions, and whether the output changed at all. This is that vector, read
//! from the rows of the two runs and nothing else; it computes no score and
//! never reads an output.
//!
//! Rules, the same as the gate's:
//!
//! - **Per function, never netted.** A metric's verdict is per row: `regressed`,
//!   `improved`, `uncertain` (the bounds cannot tell), `unmeasured` (a side has
//!   no value for it, for FreshBench's or the truth's reason, so nothing is
//!   claimed), or `unchanged`. Counts add the rows; a gain on one never offsets a
//!   loss on another, and there is no composite score.
//! - **GED by its bounds** (`sample_diff::interval_move`): proven worse, proven
//!   better, or uncertain; an approximation is never compared as a bare number.
//! - **Exact against approximate stays visible** (`mean_bound_width`).
//! - **Output churn** is the share of functions whose output text changed
//!   (`code_sha256`). Churn with no metric moving is *silent*; a metric moving
//!   while the output is byte-identical is a determinism alarm
//!   (`moved_without_output_change`), because one scorer scores one output to one
//!   row.
//!
//! A sample result like the diff beside it. NON_SCORING.

use std::collections::BTreeMap;

use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};

use crate::recovery::Recovery;
use crate::rows::{MetricStatus, Outcome, Row, RowKey};
use crate::sample_diff::{interval_move, lower_of, percentile, GedMove};

pub const FORMAT: &str = "freshbench-metric-delta/1";

/// What became of one metric on one row. Worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum V {
    Regressed,
    Uncertain,
    Unmeasured,
    Improved,
    Unchanged,
}

/// Row counts of the verdicts of one metric.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Counts {
    /// rows with a verdict for this metric
    pub compared: usize,
    pub regressed: usize,
    pub improved: usize,
    pub uncertain: usize,
    pub unmeasured: usize,
    pub unchanged: usize,
    /// regressed / compared (None when nothing was compared)
    pub regression_rate: Option<f64>,
    /// improved / compared
    pub improvement_rate: Option<f64>,
}

impl Counts {
    pub(crate) fn add(&mut self, v: V) {
        self.compared += 1;
        match v {
            V::Regressed => self.regressed += 1,
            V::Improved => self.improved += 1,
            V::Uncertain => self.uncertain += 1,
            V::Unmeasured => self.unmeasured += 1,
            V::Unchanged => self.unchanged += 1,
        }
    }
    pub(crate) fn finish(mut self) -> Self {
        let n = self.compared as f64;
        self.regression_rate = (self.compared > 0).then(|| self.regressed as f64 / n);
        self.improvement_rate = (self.compared > 0).then(|| self.improved as f64 / n);
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusDelta {
    pub counts: Counts,
    /// every `base->head` status pair, with its rows
    pub transitions: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GedDelta {
    pub counts: Counts,
    /// scored on base, not on head
    pub lost: usize,
    /// scored on head, not on base
    pub gained: usize,
    /// on the rows scored on both: mean, nearest-rank p95 and mean bound width
    /// of the GED (upper bounds)
    pub base_mean: Option<f64>,
    pub head_mean: Option<f64>,
    pub base_p95: Option<f64>,
    pub head_p95: Option<f64>,
    pub base_bound_width: Option<f64>,
    pub head_bound_width: Option<f64>,
    /// the least that the proven worsenings / improvements add up to
    pub proven_worse_by_at_least: f64,
    pub proven_better_by_at_least: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TypesDelta {
    /// a row regresses when any component got worse, improves when one got
    /// better and none worse
    pub counts: Counts,
    pub params_right: Counts,
    pub locals_matched: Counts,
    pub return_right: Counts,
    pub perfect: Counts,
    /// types on base and not on head (evidence lost) / the reverse
    pub lost: usize,
    pub gained: usize,
    /// DWARF truth differs between the two sides of a row: nothing is claimed
    pub truth_mismatch: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecoveryDelta {
    pub counts: Counts,
    /// what the source has, on the compared rows
    pub truth: u64,
    pub base_matched: u64,
    pub head_matched: u64,
    /// matched / truth, over the compared rows
    pub base_recall: Option<f64>,
    pub head_recall: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecompileDelta {
    pub compiles: Counts,
    pub exact: Counts,
    pub similarity: Counts,
    pub lost: usize,
    pub gained: usize,
    pub base_mean_similarity: Option<f64>,
    pub head_mean_similarity: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Churn {
    /// rows with an output hash on both sides
    pub compared: usize,
    pub changed: usize,
    pub churn_rate: Option<f64>,
    /// the output changed and no metric moved
    pub silent: usize,
    /// the output is byte-identical and a metric moved: not possible for one
    /// scorer, so a determinism alarm (a timeout on one side, a flaky tool)
    pub moved_without_output_change: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Coverage {
    pub base_scored: usize,
    pub head_scored: usize,
    /// `scored->no_output`, `unscored->scored`, ... with their rows (every pair
    /// that is not the identity)
    pub outcome_transitions: BTreeMap<String, usize>,
    /// why rows that left "scored" did, by the head's failure (or outcome)
    pub left_scored_by: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub rows: usize,
    /// functions with at least one regressed metric
    pub functions_regressed: usize,
    /// regressed on one metric and improved on another: the case a sum hides
    pub functions_mixed: usize,
    pub functions_improved_only: usize,
    pub functions_uncertain_only: usize,
    pub functions_unchanged: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FunctionDelta {
    pub build: String,
    pub project: String,
    pub binary: String,
    pub function: String,
    /// the output text changed (None: no output on a side)
    pub output_changed: Option<bool>,
    /// the worst verdict over the metrics
    pub verdict: V,
    pub mixed: bool,
    /// every metric that did not stay unchanged
    pub metrics: BTreeMap<String, V>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricDelta {
    pub format: String,
    /// always true: a sample result, never published
    pub sample: bool,
    pub tool: String,
    pub scorer: String,
    pub summary: Summary,
    pub coverage: Coverage,
    pub churn: Churn,
    /// the five row statuses (`rows::METRICS`) and how rows moved between them
    pub status: BTreeMap<String, StatusDelta>,
    pub ged: GedDelta,
    pub joern_ged: GedDelta,
    pub types: TypesDelta,
    /// constants, strings, calls, call_args, members
    pub recovery: BTreeMap<String, RecoveryDelta>,
    pub recompile: RecompileDelta,
    /// where the GEDs come from: the size gap and what it does not explain
    /// (`cfg_breakdown`); absent in a file written before it existed
    #[serde(default)]
    pub breakdown: crate::cfg_breakdown::Breakdown,
    /// the verdicts counted per build (`cells`); absent in a file written
    /// before it existed
    #[serde(default)]
    pub cells: Vec<crate::cells::Cell>,
    /// functions with a metric that did not stay unchanged, worst first
    pub functions: Vec<FunctionDelta>,
}

impl MetricDelta {
    /// One line per metric for the diff's table: (name, counts).
    pub fn lines(&self) -> Vec<(String, &Counts)> {
        let mut v: Vec<(String, &Counts)> = vec![
            ("ged".to_string(), &self.ged.counts),
            ("joern_ged".to_string(), &self.joern_ged.counts),
            ("types".to_string(), &self.types.counts),
        ];
        for (k, d) in &self.recovery {
            v.push((format!("recovery.{k}"), &d.counts));
        }
        v.push(("recompile.exact".to_string(), &self.recompile.exact));
        for m in ["recompile", "strict"] {
            if let Some(d) = self.status.get(m) {
                v.push((format!("status.{m}"), &d.counts));
            }
        }
        v
    }
}

impl MetricDelta {
    /// How many rows a gate on `name` could judge: the rows with a proven comparison.
    /// Rows whose verdict is unproven or not measured judge nothing, and a status
    /// that is not available on both sides (`not_measured` to `not_measured` reads
    /// "unchanged") is no comparison either. `None` when `name` is no metric.
    pub fn judged(&self, name: &str) -> Option<usize> {
        let (_, c) = self.lines().into_iter().find(|(n, _)| n == name)?;
        if let Some(status) = name.strip_prefix("status.") {
            let measured = |s: &str| matches!(s, "pass" | "fail");
            let d = self.status.get(status)?;
            return Some(
                d.transitions
                    .iter()
                    .filter(|(k, _)| {
                        k.split_once("->")
                            .is_some_and(|(b, h)| measured(b) && measured(h))
                    })
                    .map(|(_, n)| *n)
                    .sum(),
            );
        }
        Some(c.compared.saturating_sub(c.unmeasured + c.uncertain))
    }

    /// Whether `f` regressed on the metric `name`. A metric made of components
    /// (`types`: params, locals, return, perfect) regresses when one of them did.
    pub fn regressed_on(f: &FunctionDelta, name: &str) -> bool {
        let sub = format!("{name}.");
        f.metrics
            .iter()
            .any(|(k, v)| *v == V::Regressed && (k == name || k.starts_with(&sub)))
    }
}

pub(crate) fn status_verdict(b: MetricStatus, h: MetricStatus) -> V {
    use MetricStatus::*;
    match (b, h) {
        (x, y) if x == y => V::Unchanged,
        (Pass, Fail) => V::Regressed,
        (Fail, Pass) => V::Improved,
        // a GED whose perfection is undecided: nothing is proven either way
        (Unknown, Pass | Fail) | (Pass | Fail, Unknown) => V::Uncertain,
        // not applicable, not measured, a FreshBench failure: no claim
        _ => V::Unmeasured,
    }
}

fn ged_interval(g: &crate::rows::GedScore) -> (f64, f64) {
    (lower_of(g), g.value)
}

/// The verdict of a GED move (`Worse(by)`, `Better(by)`).
fn ged_verdict(m: GedMove) -> V {
    match m {
        GedMove::Same => V::Unchanged,
        GedMove::Worse(_) => V::Regressed,
        GedMove::Better(_) => V::Improved,
        GedMove::Unknown => V::Uncertain,
    }
}

fn higher_is_better(b: u32, h: u32) -> V {
    match h.cmp(&b) {
        std::cmp::Ordering::Less => V::Regressed,
        std::cmp::Ordering::Greater => V::Improved,
        std::cmp::Ordering::Equal => V::Unchanged,
    }
}

fn ratio(n: u64, d: u64) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().fold(0.0, |a, x| a + x) / v.len() as f64)
}

fn ged_delta(
    pairs: &[(&Row, &Row)],
    pick: impl Fn(&Row) -> Option<&crate::rows::GedScore>,
    verdicts: &mut [BTreeMap<String, V>],
    name: &str,
) -> GedDelta {
    let mut d = GedDelta::default();
    let (mut bs, mut hs) = (Vec::new(), Vec::new());
    let (mut bw, mut hw) = (Vec::new(), Vec::new());
    for (i, (b, h)) in pairs.iter().enumerate() {
        let v = match (pick(b), pick(h)) {
            (Some(x), Some(y)) => {
                let (bi, hi) = (ged_interval(x), ged_interval(y));
                let m = interval_move(bi, hi);
                match m {
                    GedMove::Worse(by) => d.proven_worse_by_at_least += by,
                    GedMove::Better(by) => d.proven_better_by_at_least += by,
                    _ => {}
                }
                bs.push(x.value);
                hs.push(y.value);
                bw.push(x.value - bi.0);
                hw.push(y.value - hi.0);
                ged_verdict(m)
            }
            (Some(_), None) => {
                d.lost += 1;
                V::Regressed
            }
            (None, Some(_)) => {
                d.gained += 1;
                V::Improved
            }
            (None, None) => continue,
        };
        d.counts.add(v);
        if v != V::Unchanged {
            verdicts[i].insert(name.to_string(), v);
        }
    }
    bs.sort_by(f64::total_cmp);
    hs.sort_by(f64::total_cmp);
    d.base_mean = mean(&bs);
    d.head_mean = mean(&hs);
    d.base_p95 = percentile(&bs, 0.95);
    d.head_p95 = percentile(&hs, 0.95);
    d.base_bound_width = mean(&bw);
    d.head_bound_width = mean(&hw);
    d.counts = d.counts.finish();
    d
}

pub(crate) fn recovery_of(r: &Row, kind: &str) -> Option<Recovery> {
    let t = r.text.as_ref()?;
    Some(match kind {
        "constants" => t.constants,
        "strings" => t.strings,
        "calls" => t.calls,
        "call_args" => t.call_args,
        _ => t.members,
    })
}

pub(crate) const RECOVERY_KINDS: [&str; 5] =
    ["constants", "strings", "calls", "call_args", "members"];

/// Pair the rows of two runs by key. Refuses what the gate refuses.
/// The rows of the two runs paired by key, with the tool and the scorer they share.
type Paired<'a> = (Vec<(&'a Row, &'a Row)>, String, String);

fn pair<'a>(base: &'a [Row], head: &'a [Row]) -> Result<Paired<'a>> {
    ensure!(
        !base.is_empty() && !head.is_empty(),
        "no rows: nothing to compare"
    );
    let one = |rows: &'a [Row], f: fn(&Row) -> &str, what: &str| -> Result<String> {
        let first = f(&rows[0]);
        if rows.iter().any(|r| f(r) != first) {
            bail!("rows of several {what}s: one file holds one run of one tool");
        }
        Ok(first.to_string())
    };
    let (tool, scorer) = (
        one(base, |r| &r.tool, "tool")?,
        one(base, |r| &r.scorer, "scorer")?,
    );
    ensure!(
        one(head, |r| &r.tool, "tool")? == tool && one(head, |r| &r.scorer, "scorer")? == scorer,
        "base and head are of another tool or scorer"
    );
    let mut m: BTreeMap<&RowKey, &Row> = BTreeMap::new();
    for r in head {
        ensure!(m.insert(&r.key, r).is_none(), "a head row is there twice");
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for b in base {
        ensure!(seen.insert(&b.key), "a base row is there twice");
        let Some(h) = m.get(&b.key) else {
            bail!("base and head are not the same rows");
        };
        out.push((b, *h));
    }
    ensure!(
        out.len() == head.len(),
        "base and head are not the same rows"
    );
    out.sort_by(|x, y| x.0.key.cmp(&y.0.key));
    Ok((out, tool, scorer))
}

/// The vector of changes from `base` to `head` (the same rows of one tool).
pub fn compute(base: &[Row], head: &[Row]) -> Result<MetricDelta> {
    let (pairs, tool, scorer) = pair(base, head)?;
    let n = pairs.len();
    // metric -> verdict, per pair (only what did not stay unchanged)
    let mut verdicts: Vec<BTreeMap<String, V>> = vec![BTreeMap::new(); n];

    // the five statuses
    let mut status: BTreeMap<String, StatusDelta> = BTreeMap::new();
    for (i, (b, h)) in pairs.iter().enumerate() {
        let (bs, hs) = (b.status(), h.status());
        for (name, x, y) in [
            ("ged", bs.ged, hs.ged),
            ("joern_ged", bs.joern_ged, hs.joern_ged),
            ("types", bs.types, hs.types),
            ("recompile", bs.recompile, hs.recompile),
            ("strict", bs.strict, hs.strict),
        ] {
            let d = status.entry(name.to_string()).or_default();
            let v = status_verdict(x, y);
            d.counts.add(v);
            *d.transitions
                .entry(format!("{}->{}", x.as_str(), y.as_str()))
                .or_default() += 1;
            // the GED statuses are the GED rows' own verdicts below
            if v != V::Unchanged && !matches!(name, "ged" | "joern_ged") {
                verdicts[i].insert(format!("status.{name}"), v);
            }
        }
    }
    for d in status.values_mut() {
        d.counts = std::mem::take(&mut d.counts).finish();
    }

    let ged = ged_delta(&pairs, |r| r.ged.as_ref(), &mut verdicts, "ged");
    let joern = ged_delta(&pairs, |r| r.joern_ged.as_ref(), &mut verdicts, "joern_ged");

    // types
    let mut types = TypesDelta::default();
    for (i, (b, h)) in pairs.iter().enumerate() {
        match (&b.types, &h.types) {
            (Some(x), Some(y)) => {
                if (x.params_truth, x.locals_truth) != (y.params_truth, y.locals_truth) {
                    types.truth_mismatch += 1;
                    types.counts.add(V::Unmeasured);
                    verdicts[i].insert("types".to_string(), V::Unmeasured);
                    continue;
                }
                let comps = [
                    (
                        "params_right",
                        higher_is_better(x.params_right, y.params_right),
                    ),
                    (
                        "locals_matched",
                        higher_is_better(x.locals_matched, y.locals_matched),
                    ),
                    (
                        "return_right",
                        higher_is_better(x.return_right as u32, y.return_right as u32),
                    ),
                ];
                let perfect = higher_is_better(x.perfect as u32, y.perfect as u32);
                types.params_right.add(comps[0].1);
                types.locals_matched.add(comps[1].1);
                types.return_right.add(comps[2].1);
                types.perfect.add(perfect);
                let any = |v: V| comps.iter().any(|c| c.1 == v) || perfect == v;
                let row = if any(V::Regressed) {
                    V::Regressed
                } else if any(V::Improved) {
                    V::Improved
                } else {
                    V::Unchanged
                };
                types.counts.add(row);
                for (k, v) in comps {
                    if v != V::Unchanged {
                        verdicts[i].insert(format!("types.{k}"), v);
                    }
                }
                if perfect != V::Unchanged {
                    verdicts[i].insert("types.perfect".to_string(), perfect);
                }
            }
            (Some(_), None) => {
                types.lost += 1;
                types.counts.add(V::Regressed);
                verdicts[i].insert("types".to_string(), V::Regressed);
            }
            (None, Some(_)) => {
                types.gained += 1;
                types.counts.add(V::Improved);
                verdicts[i].insert("types".to_string(), V::Improved);
            }
            (None, None) => {}
        }
    }
    for c in [
        &mut types.counts,
        &mut types.params_right,
        &mut types.locals_matched,
        &mut types.return_right,
        &mut types.perfect,
    ] {
        *c = std::mem::take(c).finish();
    }

    // recovery
    let mut recovery = BTreeMap::new();
    for kind in RECOVERY_KINDS {
        let mut d = RecoveryDelta::default();
        for (i, (b, h)) in pairs.iter().enumerate() {
            let (Some(x), Some(y)) = (recovery_of(b, kind), recovery_of(h, kind)) else {
                continue;
            };
            if x.truth != y.truth {
                d.counts.add(V::Unmeasured);
                verdicts[i].insert(format!("recovery.{kind}"), V::Unmeasured);
                continue;
            }
            let v = higher_is_better(x.matched, y.matched);
            d.counts.add(v);
            d.truth += x.truth as u64;
            d.base_matched += x.matched as u64;
            d.head_matched += y.matched as u64;
            if v != V::Unchanged {
                verdicts[i].insert(format!("recovery.{kind}"), v);
            }
        }
        d.base_recall = ratio(d.base_matched, d.truth);
        d.head_recall = ratio(d.head_matched, d.truth);
        d.counts = std::mem::take(&mut d.counts).finish();
        recovery.insert(kind.to_string(), d);
    }

    // recompilation
    let mut rc = RecompileDelta::default();
    let (mut bsim, mut hsim) = (Vec::new(), Vec::new());
    for (i, (b, h)) in pairs.iter().enumerate() {
        match (&b.recompile, &h.recompile) {
            (Some(x), Some(y)) => {
                let c = higher_is_better(x.compiles as u32, y.compiles as u32);
                let e = higher_is_better(x.exact as u32, y.exact as u32);
                rc.compiles.add(c);
                rc.exact.add(e);
                if c != V::Unchanged {
                    verdicts[i].insert("recompile.compiles".to_string(), c);
                }
                if e != V::Unchanged {
                    verdicts[i].insert("recompile.exact".to_string(), e);
                }
                if let (Some(s), Some(t)) = (x.similarity, y.similarity) {
                    bsim.push(s);
                    hsim.push(t);
                    let v = if t < s - 1e-9 {
                        V::Regressed
                    } else if t > s + 1e-9 {
                        V::Improved
                    } else {
                        V::Unchanged
                    };
                    rc.similarity.add(v);
                    if v != V::Unchanged {
                        verdicts[i].insert("recompile.similarity".to_string(), v);
                    }
                }
            }
            (Some(_), None) => rc.lost += 1,
            (None, Some(_)) => rc.gained += 1,
            (None, None) => {}
        }
    }
    rc.base_mean_similarity = mean(&bsim);
    rc.head_mean_similarity = mean(&hsim);
    for c in [&mut rc.compiles, &mut rc.exact, &mut rc.similarity] {
        *c = std::mem::take(c).finish();
    }

    // coverage and churn
    let mut cov = Coverage::default();
    let mut churn = Churn::default();
    let mut changed_flags = Vec::with_capacity(n);
    let outcome = |o: Outcome| match o {
        Outcome::Scored => "scored",
        Outcome::NoOutput => "no_output",
        Outcome::Unscored => "unscored",
        Outcome::Abstain => "abstain",
    };
    for (i, (b, h)) in pairs.iter().enumerate() {
        cov.base_scored += (b.outcome == Outcome::Scored) as usize;
        cov.head_scored += (h.outcome == Outcome::Scored) as usize;
        if b.outcome != h.outcome {
            *cov.outcome_transitions
                .entry(format!("{}->{}", outcome(b.outcome), outcome(h.outcome)))
                .or_default() += 1;
        }
        if b.outcome == Outcome::Scored && h.outcome != Outcome::Scored {
            let why = h
                .failure
                .clone()
                .map(|f| f.chars().take(40).collect::<String>())
                .unwrap_or_else(|| outcome(h.outcome).to_string());
            *cov.left_scored_by.entry(why).or_default() += 1;
        }
        let moved = verdicts[i]
            .values()
            .any(|v| matches!(v, V::Regressed | V::Improved | V::Uncertain));
        let changed = match (&b.code_sha256, &h.code_sha256) {
            (Some(x), Some(y)) => {
                churn.compared += 1;
                let c = x != y;
                if c {
                    churn.changed += 1;
                    churn.silent += (!moved) as usize;
                } else {
                    churn.moved_without_output_change += moved as usize;
                }
                Some(c)
            }
            _ => None,
        };
        changed_flags.push(changed);
    }
    churn.churn_rate = ratio(churn.changed as u64, churn.compared as u64);

    // functions, worst first
    let mut summary = Summary {
        rows: n,
        ..Summary::default()
    };
    let mut functions = Vec::new();
    for (i, (b, _)) in pairs.iter().enumerate() {
        let m = &verdicts[i];
        let has = |v: V| m.values().any(|x| *x == v);
        let (reg, imp, unc) = (has(V::Regressed), has(V::Improved), has(V::Uncertain));
        match (reg, imp, unc) {
            (true, true, _) => {
                summary.functions_regressed += 1;
                summary.functions_mixed += 1;
            }
            (true, false, _) => summary.functions_regressed += 1,
            (false, true, _) => summary.functions_improved_only += 1,
            (false, false, true) => summary.functions_uncertain_only += 1,
            _ => summary.functions_unchanged += 1,
        }
        if m.is_empty() {
            continue;
        }
        functions.push(FunctionDelta {
            build: b.key.build(),
            project: b.key.project.clone(),
            binary: b.key.binary.clone(),
            function: b.key.function.clone(),
            output_changed: changed_flags[i],
            verdict: m.values().copied().min().unwrap_or(V::Unchanged),
            mixed: reg && imp,
            metrics: m.clone(),
        });
    }
    functions.sort_by(|a, b| {
        (a.verdict, &a.build, &a.project, &a.binary, &a.function).cmp(&(
            b.verdict,
            &b.build,
            &b.project,
            &b.binary,
            &b.function,
        ))
    });
    let breakdown = crate::cfg_breakdown::compute(&pairs);
    let cells = crate::cells::compute(&pairs, &verdicts);
    Ok(MetricDelta {
        format: FORMAT.to_string(),
        sample: true,
        tool,
        scorer,
        summary,
        coverage: cov,
        churn,
        status,
        ged,
        joern_ged: joern,
        types,
        recovery,
        recompile: rc,
        breakdown,
        cells,
        functions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        f: &str,
        ged: Option<(f64, bool, Option<f64>)>,
        code: Option<&str>,
        types: Option<(u32, u32, bool)>,
        consts: Option<(u32, u32)>,
    ) -> Row {
        let mut v = serde_json::json!({
            "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
            "binary": "b", "function": f, "tool": "t", "scorer": "s",
            "outcome": if ged.is_some() { "scored" } else { "no_output" },
        });
        if let Some((g, exact, lower)) = ged {
            v["ged"] = serde_json::json!({"value": g, "exact": exact, "lower_bound": lower,
                "source_nodes": 3, "source_edges": 2, "output_nodes": 3, "output_edges": 2});
        } else {
            v["failure"] = "timeout".into();
        }
        if let Some(c) = code {
            v["code_sha256"] = c.into();
        }
        if let Some((pr, lm, perfect)) = types {
            v["types"] = serde_json::json!({"params_truth": 3, "params_output": 3, "params_right": pr,
                "return_right": false, "locals_truth": 2, "locals_output": 2, "locals_matched": lm,
                "perfect": perfect});
        }
        if let Some((truth, matched)) = consts {
            let z = serde_json::json!({"truth": 0, "output": 0, "matched": 0});
            v["text"] = serde_json::json!({"constants": {"truth": truth, "output": matched, "matched": matched},
                "strings": z, "calls": z, "call_args": z, "members": z});
        }
        serde_json::from_value(v).unwrap()
    }

    fn ex(g: f64) -> Option<(f64, bool, Option<f64>)> {
        Some((g, true, None))
    }

    fn find<'a>(d: &'a MetricDelta, f: &str) -> &'a FunctionDelta {
        d.functions.iter().find(|x| x.function == f).unwrap()
    }

    #[test]
    fn a_mixed_function_and_the_sum_that_hides_it() {
        // a: GED better, types worse. b: GED worse, types better. Equal totals.
        let base = vec![
            row("a", ex(10.0), Some("1"), Some((3, 2, true)), None),
            row("b", ex(2.0), Some("2"), Some((1, 0, false)), None),
        ];
        let head = vec![
            row("a", ex(2.0), Some("3"), Some((2, 2, false)), None),
            row("b", ex(10.0), Some("4"), Some((3, 2, true)), None),
        ];
        let d = compute(&base, &head).unwrap();
        assert_eq!(d.summary.functions_mixed, 2);
        assert_eq!(d.summary.functions_regressed, 2);
        let a = find(&d, "a");
        assert!(a.mixed);
        assert_eq!(a.metrics["ged"], V::Improved);
        assert_eq!(a.metrics["types.params_right"], V::Regressed);
        assert_eq!(a.metrics["types.perfect"], V::Regressed);
        assert_eq!(a.verdict, V::Regressed);
        assert_eq!((d.ged.counts.regressed, d.ged.counts.improved), (1, 1));
        assert_eq!((d.types.counts.regressed, d.types.counts.improved), (1, 1));
        // equal mean GED: a composite would call this "no change"
        assert_eq!(d.ged.base_mean, d.ged.head_mean);
        assert_eq!(d.ged.counts.regression_rate, Some(0.5));
        assert_eq!(d.ged.proven_worse_by_at_least, 8.0);
        assert_eq!(d.ged.proven_better_by_at_least, 8.0);
    }

    #[test]
    fn a_ged_is_compared_by_its_bounds() {
        let base = vec![
            row("w", ex(2.0), None, None, None),
            row("u", ex(8.0), None, None, None),
        ];
        let head = vec![
            row("w", Some((30.0, false, Some(20.0))), None, None, None),
            row("u", Some((12.0, false, Some(5.0))), None, None, None),
        ];
        let d = compute(&base, &head).unwrap();
        assert_eq!(find(&d, "w").metrics["ged"], V::Regressed);
        assert_eq!(find(&d, "u").metrics["ged"], V::Uncertain);
        assert_eq!(find(&d, "u").verdict, V::Uncertain);
        assert_eq!(d.ged.proven_worse_by_at_least, 18.0);
        assert_eq!(d.ged.head_bound_width, Some((10.0 + 7.0) / 2.0));
        assert_eq!(d.ged.base_bound_width, Some(0.0));
        assert_eq!(d.summary.functions_uncertain_only, 1);
    }

    #[test]
    fn losing_or_gaining_a_score_is_coverage_not_a_number() {
        let base = vec![
            row("lost", ex(4.0), Some("x"), None, None),
            row("gained", None, None, None, None),
            row("same", ex(1.0), Some("y"), None, None),
        ];
        let head = vec![
            row("lost", None, None, None, None),
            row("gained", ex(9.0), Some("z"), None, None),
            row("same", ex(1.0), Some("y"), None, None),
        ];
        let d = compute(&base, &head).unwrap();
        assert_eq!((d.ged.lost, d.ged.gained), (1, 1));
        assert_eq!(find(&d, "lost").metrics["ged"], V::Regressed);
        assert_eq!(find(&d, "gained").metrics["ged"], V::Improved);
        assert_eq!((d.coverage.base_scored, d.coverage.head_scored), (2, 2));
        assert_eq!(d.coverage.outcome_transitions["scored->no_output"], 1);
        assert_eq!(d.coverage.outcome_transitions["no_output->scored"], 1);
        assert_eq!(d.coverage.left_scored_by["timeout"], 1);
        // the gained row's 9 does not enter the mean of rows scored on both
        assert_eq!(d.ged.base_mean, Some(1.0));
    }

    #[test]
    fn churn_separates_silent_changes_from_a_determinism_alarm() {
        let base = vec![
            row("silent", ex(1.0), Some("a"), None, None),
            row("moved", ex(1.0), Some("b"), None, None),
            row("alarm", ex(1.0), Some("c"), None, None),
            row("stable", ex(1.0), Some("d"), None, None),
        ];
        let head = vec![
            row("silent", ex(1.0), Some("a2"), None, None),
            row("moved", ex(5.0), Some("b2"), None, None),
            row("alarm", ex(5.0), Some("c"), None, None),
            row("stable", ex(1.0), Some("d"), None, None),
        ];
        let d = compute(&base, &head).unwrap();
        assert_eq!((d.churn.compared, d.churn.changed), (4, 2));
        assert_eq!(d.churn.churn_rate, Some(0.5));
        assert_eq!(d.churn.silent, 1);
        assert_eq!(d.churn.moved_without_output_change, 1);
        assert_eq!(find(&d, "alarm").output_changed, Some(false));
        assert_eq!(find(&d, "moved").output_changed, Some(true));
    }

    #[test]
    fn recovery_and_types_report_components_not_one_score() {
        let base = vec![row("f", ex(1.0), None, Some((3, 2, true)), Some((10, 8)))];
        let head = vec![row("f", ex(1.0), None, Some((3, 1, false)), Some((10, 9)))];
        let d = compute(&base, &head).unwrap();
        let f = find(&d, "f");
        assert_eq!(f.metrics["types.locals_matched"], V::Regressed);
        assert!(!f.metrics.contains_key("types.params_right"));
        assert_eq!(f.metrics["recovery.constants"], V::Improved);
        assert!(f.mixed);
        let c = &d.recovery["constants"];
        assert_eq!((c.base_recall, c.head_recall), (Some(0.8), Some(0.9)));
        assert_eq!(c.truth, 10);
        // a source with no strings: nothing to compare, nothing claimed
        assert_eq!(d.recovery["strings"].counts.compared, 1);
        assert_eq!(d.recovery["strings"].base_recall, None);
    }

    #[test]
    fn statuses_that_cannot_be_compared_claim_nothing() {
        use MetricStatus::*;
        assert_eq!(status_verdict(Pass, Fail), V::Regressed);
        assert_eq!(status_verdict(Fail, Pass), V::Improved);
        assert_eq!(status_verdict(Unknown, Pass), V::Uncertain);
        assert_eq!(status_verdict(Fail, Unknown), V::Uncertain);
        assert_eq!(status_verdict(Pass, InfrastructureError), V::Unmeasured);
        assert_eq!(status_verdict(NotMeasured, Pass), V::Unmeasured);
        assert_eq!(status_verdict(NotApplicable, NotApplicable), V::Unchanged);
        let base = vec![row("f", ex(0.0), None, Some((3, 2, true)), None)];
        let head = vec![row("f", ex(4.0), None, Some((3, 2, true)), None)];
        let d = compute(&base, &head).unwrap();
        assert_eq!(d.status["ged"].transitions["pass->fail"], 1);
        assert_eq!(d.status["types"].transitions["pass->pass"], 1);
        assert_eq!(d.status["ged"].counts.regressed, 1);
    }

    #[test]
    fn identical_runs_have_an_empty_vector_and_different_rows_are_refused() {
        let rows = vec![
            row("a", ex(1.0), Some("x"), Some((3, 2, true)), Some((4, 4))),
            row("b", None, None, None, None),
        ];
        let d = compute(&rows, &rows).unwrap();
        assert!(d.functions.is_empty());
        assert_eq!((d.summary.functions_unchanged, d.summary.rows), (2, 2));
        assert_eq!(d.churn.changed, 0);
        assert_eq!(d.ged.counts.regressed + d.types.counts.regressed, 0);
        assert!(compute(&rows, &rows[..1]).is_err());
        assert!(compute(&[], &rows).is_err());
        let twice = vec![rows[0].clone(), rows[0].clone()];
        assert!(compute(&twice, &twice).is_err());
        let mut other = rows.clone();
        other[0].scorer = "s2".into();
        assert!(compute(&rows, &other).is_err());
        // the same input twice gives the same bytes
        let (x, y) = (
            compute(&rows, &rows).unwrap(),
            compute(&rows, &rows).unwrap(),
        );
        assert_eq!(
            serde_json::to_string(&x).unwrap(),
            serde_json::to_string(&y).unwrap()
        );
    }

    #[test]
    fn the_functions_list_is_worst_first_and_deterministic() {
        let base = vec![
            row("z_imp", ex(5.0), None, None, None),
            row("a_unc", ex(8.0), None, None, None),
            row("m_reg", ex(1.0), None, None, None),
        ];
        let head = vec![
            row("z_imp", ex(1.0), None, None, None),
            row("a_unc", Some((9.0, false, Some(2.0))), None, None, None),
            row("m_reg", ex(7.0), None, None, None),
        ];
        let d = compute(&base, &head).unwrap();
        let order: Vec<_> = d
            .functions
            .iter()
            .map(|f| (f.function.as_str(), f.verdict))
            .collect();
        assert_eq!(
            order,
            [
                ("m_reg", V::Regressed),
                ("a_unc", V::Uncertain),
                ("z_imp", V::Improved)
            ]
        );
        let names: Vec<_> = d.lines().into_iter().map(|l| l.0).collect();
        assert_eq!(&names[..3], ["ged", "joern_ged", "types"]);
    }
}
