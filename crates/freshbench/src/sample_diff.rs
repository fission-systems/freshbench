//! Per-row comparison of two sample runs of one tool (`freshbench sample diff`):
//! the regression check of the reusable tool-CI action
//! (`.github/actions/tool-ci`, `docs/tool-ci.md`).
//!
//! `sample check` compares counts, so ten rows that lose a perfect score and ten
//! that gain one pass it. This compares every row: a row whose GED status
//! (perfect > scored > not scored), whose types-perfect flag or whose GED
//! *value* got worse is a regression, whatever the other rows did, and the
//! check fails when there are more regressed rows than allowed (none by
//! default).
//!
//! A GED is an exact distance or an approximation with a lower bound
//! (`GedScore::exact`, `lower_bound`), so two values are never compared as bare
//! numbers: the true distance of a side lies in `[lower, upper]` (`upper` is the
//! reported value, `lower` equals it for an exact score and is `0` when a
//! non-exact score reports no bound). Head is *proven worse* when its lower bound
//! is above base's upper bound, *proven better* when its upper bound is below
//! base's lower bound, and *uncertain* when the values differ but the intervals
//! overlap: an uncertain row is listed for review and never counts as a
//! regression or an improvement.
//!
//! It reads rows only, never outputs, and computes no score: both files come
//! from the normal scorer (`sample run`), and two files of different scorers are
//! refused instead of compared. NON_SCORING: nothing here changes a row.
//!
//! `diff.html` is the same facts as a one-page dashboard (`diff_view`).
//!
//! What it writes is a sample result. The output directory carries the sample
//! marker (`sample::MARKER`), so the publication gate (`refuse_sample`) and the
//! official `report` (`sample::refuse_sample_input`) refuse it as they refuse
//! any other sample run.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::BufRead;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::comparison_evidence::{Comparison, Evidence};
use crate::rows::{Outcome, Row, RowKey};

pub const FORMAT: &str = "freshbench-sample-diff/1";
/// First line of the Markdown, followed by `:<tool>`: the action finds the
/// comment it posted earlier on a pull request by it.
pub const COMMENT_MARK: &str = "<!-- freshbench-sample-diff";

/// A row's GED status, worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// no score: no output, unscored output (e.g. `no_line_mappings`), abstained
    NotScored,
    /// scored, GED above zero
    Scored,
    /// scored, GED zero
    Perfect,
}

/// What became of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// a status got worse (GED level, types perfect) or the GED is proven
    /// worse by more than the tolerance, whatever else improved
    Regressed,
    /// the GED values differ but the bounds cannot say which side is better:
    /// needs a look, counts as neither a regression nor an improvement
    Uncertain,
    /// a status got better or the GED is proven better, and none got worse
    Improved,
    /// no status moved and no GED move is proven beyond the tolerance, but the
    /// type counts or a within-tolerance GED value did
    Changed,
}

/// One side of a row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RowSide {
    pub level: Level,
    /// `perfect`, `scored`, or the outcome and failure of a row without a score
    pub status: String,
    pub ged: Option<f64>,
    /// the GED value is the exact distance (else an upper bound)
    pub ged_exact: bool,
    /// lower bound of the true distance: the value itself when exact, the
    /// scorer's `lower_bound` otherwise (0 when it reports none); `ged` is the
    /// upper bound
    #[serde(default)]
    pub ged_lower: Option<f64>,
    /// the row's types are perfect (`types::TypeScore::perfect`); None: no type score
    pub types_perfect: Option<bool>,
    /// `params right/truth, locals matched/truth`; None: no type score
    pub types: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RowChange {
    pub verdict: Verdict,
    pub build: String,
    pub project: String,
    pub binary: String,
    pub function: String,
    pub base: RowSide,
    pub head: RowSide,
    /// head minus base, on a row scored on both sides
    pub ged_delta: Option<f64>,
    /// what moved, in words
    pub reasons: Vec<String>,
}

/// Totals of one side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Totals {
    pub label: String,
    pub rows: usize,
    pub scored: usize,
    pub perfect: usize,
    pub types_perfect: usize,
    /// GED summed over the rows scored on both sides (the same rows for both)
    pub distance_on_common: f64,
    /// the same rows: mean GED (upper bounds), None without such a row
    #[serde(default)]
    pub mean_ged_on_common: Option<f64>,
    /// the same rows: nearest-rank 90th / 95th / 99th percentile of the GED
    #[serde(default)]
    pub ged_p90: Option<f64>,
    #[serde(default)]
    pub ged_p95: Option<f64>,
    #[serde(default)]
    pub ged_p99: Option<f64>,
    /// the same rows: mean width `upper - lower` of the GED interval, the
    /// uncertainty of the approximation (0 when every score is exact)
    #[serde(default)]
    pub mean_bound_width: Option<f64>,
    /// the same rows by GED (upper bound), in the buckets of [`GED_BUCKETS`]
    #[serde(default)]
    pub ged_histogram: Vec<usize>,
}

/// Upper edges of the GED histogram's buckets (the last one is open), as
/// labels: a row is in the first bucket whose edge it does not exceed.
pub const GED_BUCKETS: [(&str, f64); 8] = [
    ("0", 0.0),
    ("1", 1.0),
    ("2", 2.0),
    ("3-4", 4.0),
    ("5-8", 8.0),
    ("9-16", 16.0),
    ("17-32", 32.0),
    ("33+", f64::INFINITY),
];

/// One gated metric (`--gate-metrics name[=N]`): the rows that regressed on it
/// against the rows it may regress on. Judged on its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricGate {
    pub metric: String,
    /// the most rows that may regress on this metric
    pub max: usize,
    /// rows the gate could judge: a proven comparison on both sides (unproven and
    /// not-measured rows are not); 0 means the gate could not judge
    pub judged: usize,
    pub regressed: usize,
    pub passed: bool,
}

/// `--gate-metrics` values: `name` (no row may regress) or `name=N`.
pub fn parse_gates(specs: &[String]) -> Result<Vec<(String, usize)>> {
    let mut v: Vec<(String, usize)> = Vec::new();
    for spec in specs {
        let spec = spec.trim();
        let (name, max) = match spec.split_once('=') {
            Some((n, m)) => (
                n.trim(),
                m.trim()
                    .parse::<usize>()
                    .with_context(|| format!("--gate-metrics `{spec}`: `{m}` is not a number"))?,
            ),
            None => (spec, 0),
        };
        anyhow::ensure!(!name.is_empty(), "--gate-metrics: an empty metric name");
        anyhow::ensure!(
            !v.iter().any(|(n, _)| n == name),
            "--gate-metrics: `{name}` is given twice"
        );
        v.push((name.to_string(), max));
    }
    Ok(v)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diff {
    pub format: String,
    /// always true: a sample result, never published
    pub sample: bool,
    pub tool: String,
    pub scorer: String,
    pub base: Totals,
    pub head: Totals,
    /// rows scored on both sides (the rows `distance_on_common` sums)
    pub common_scored: usize,
    pub regressed: usize,
    pub improved: usize,
    /// GED values differ, bounds cannot tell which is better
    #[serde(default)]
    pub uncertain: usize,
    pub changed: usize,
    pub unchanged: usize,
    pub max_regressions: usize,
    /// the vector of changes by metric and function (`metric-delta.json`); not in diff.json
    #[serde(skip)]
    pub delta: Option<crate::metric_delta::MetricDelta>,
    /// whether the two sides were different builds (`comparison_evidence`);
    /// absent when no provenance was given: the comparison was not assessed
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
    /// a proven GED move of at most this much is `changed`, not a regression
    #[serde(default)]
    pub ged_tolerance: f64,
    /// the metrics gated one by one (`--gate-metrics`); empty when none was asked for
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub metric_gates: Vec<MetricGate>,
    pub passed: bool,
    /// every row that is not unchanged, regressed first, then by build and name
    pub rows: Vec<RowChange>,
}

impl Diff {
    /// The comparison is not evidence and was not accepted: the check does not pass
    /// (a diff without provenance is not assessed and is never inconclusive).
    pub fn inconclusive(&self) -> bool {
        self.evidence
            .as_ref()
            .is_some_and(|e| e.comparison == Comparison::Inconclusive)
    }

    /// A gated metric regressed on more rows than it is allowed (or could not be judged).
    pub fn gates_failed(&self) -> bool {
        self.metric_gates.iter().any(|g| !g.passed)
    }

    fn judge(&mut self) {
        self.passed =
            self.regressed <= self.max_regressions && !self.gates_failed() && !self.inconclusive();
    }

    /// Attach the judgement of the two sides' provenance. An inconclusive
    /// comparison does not pass, whatever the rows say.
    pub fn with_evidence(mut self, e: Evidence) -> Self {
        self.evidence = Some(e);
        self.judge();
        self
    }

    /// Gate metrics one by one (`--gate-metrics`): each named metric of
    /// `metric-delta.json` may regress on at most its own number of rows. A gate
    /// never reads another metric: a regression here is not offset by an
    /// improvement elsewhere, and no metric is summed into a score. A name that is
    /// not a metric of this comparison is refused, and a gate that judged no
    /// row cannot pass: it would be a check that cannot fail.
    pub fn with_metric_gates(mut self, gates: &[(String, usize)]) -> Result<Self> {
        let delta = self
            .delta
            .as_ref()
            .context("no per-metric comparison to gate")?;
        let lines = delta.lines();
        let mut out = Vec::new();
        for (name, max) in gates {
            let (Some((_, c)), Some(judged)) =
                (lines.iter().find(|(n, _)| n == name), delta.judged(name))
            else {
                anyhow::bail!(
                    "--gate-metrics: `{name}` is not a metric of this comparison; the metrics are {}",
                    lines
                        .iter()
                        .map(|(n, _)| format!("`{n}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            };
            out.push(MetricGate {
                metric: name.clone(),
                max: *max,
                judged,
                regressed: c.regressed,
                passed: judged > 0 && c.regressed <= *max,
            });
        }
        self.metric_gates = out;
        self.judge();
        Ok(self)
    }

    /// The exit code of `sample diff`: 0 passed, 1 too many regressed rows or a gated
    /// metric over its limit (the findings that matter most), 3 inconclusive (2 is a
    /// refusal).
    pub fn exit_code(&self) -> u8 {
        if self.regressed > self.max_regressions || self.gates_failed() {
            1
        } else if self.inconclusive() {
            3
        } else {
            0
        }
    }
}

/// The banner of an assessed comparison; empty for a conclusive one.
pub fn evidence_banner(e: &Evidence) -> String {
    let (head, tail) = match e.comparison {
        Comparison::Conclusive => return String::new(),
        Comparison::Inconclusive => (
            "> [!WARNING]\n> **INCONCLUSIVE: this comparison is not evidence of anything.**",
            "The check does not pass: a run that cannot differ cannot show a regression. Build the head \
             into its own target directory, record the binary (`tool-binary`), or name the resources it \
             reads (`fingerprint`).",
        ),
        Comparison::Accepted => (
            "> **Accepted although not evidence.**",
            "It was accepted on purpose (`allow-identical`, `on-inconclusive: warn`), so the rows are \
             compared as usual, but a pass here proves nothing about the change.",
        ),
    };
    format!(
        "{head}\n> {}\n> base `{}` binary `{}`, head `{}` binary `{}`. {tail}\n",
        clean(&e.reason),
        clean(&e.base.version),
        short(e.base.tool_sha256.as_deref()),
        clean(&e.head.version),
        short(e.head.tool_sha256.as_deref()),
    )
}

fn short(h: Option<&str>) -> String {
    h.map_or("not recorded".to_string(), |h| h.chars().take(12).collect())
}

/// Read a rows file (JSON lines, `.gz` allowed).
pub fn read_rows(path: &Path) -> Result<Vec<Row>> {
    // every per-function view (`sample diff`, `dev log add`, `dev report`)
    // reads its rows here: the rows of a holdout run are not one of them
    crate::sample_rotation::refuse_holdout_run(path, "a per-function view")?;
    let mut v = Vec::new();
    for (i, l) in crate::rows::open_lines(path)?.lines().enumerate() {
        let l = l.with_context(|| format!("read {}", path.display()))?;
        if l.trim().is_empty() {
            continue;
        }
        v.push(
            serde_json::from_str(&l)
                .with_context(|| format!("{}:{}: not a row", path.display(), i + 1))?,
        );
    }
    Ok(v)
}

fn one<'a>(rows: &'a [Row], what: &str, f: impl Fn(&'a Row) -> &'a str) -> Result<&'a str> {
    let all: BTreeSet<&str> = rows.iter().map(f).collect();
    match all.len() {
        0 => bail!("no rows"),
        1 => Ok(all.into_iter().next().unwrap_or_default()),
        _ => bail!(
            "rows of several {what}s ({}): one file holds one run of one tool",
            all.into_iter().collect::<Vec<_>>().join(", ")
        ),
    }
}

fn by_key(rows: &[Row], side: &str) -> Result<BTreeMap<RowKey, RowSide>> {
    let mut m = BTreeMap::new();
    for r in rows {
        ensure!(
            m.insert(r.key.clone(), side_of(r)).is_none(),
            "{side}: the row {} is there twice",
            show_key(&r.key)
        );
    }
    Ok(m)
}

fn show_key(k: &RowKey) -> String {
    format!("{} {}/{} {}", k.build(), k.project, k.binary, k.function)
}

/// The lower bound of a score's true distance, never above its value: the
/// value when the score is exact, else the scorer's bound (0 when it has none).
pub(crate) fn lower_of(g: &crate::rows::GedScore) -> f64 {
    if g.exact {
        g.value
    } else {
        g.lower_bound.unwrap_or(0.0).clamp(0.0, g.value)
    }
}

fn side_of(r: &Row) -> RowSide {
    let (level, status, ged, exact, lower) = match (r.outcome, &r.ged) {
        (Outcome::Scored, Some(g)) if g.value == 0.0 => (
            Level::Perfect,
            "perfect".to_string(),
            Some(g.value),
            g.exact,
            Some(0.0),
        ),
        (Outcome::Scored, Some(g)) => (
            Level::Scored,
            "scored".to_string(),
            Some(g.value),
            g.exact,
            Some(lower_of(g)),
        ),
        (o, _) => {
            let o = match o {
                Outcome::Abstain => "abstain",
                Outcome::NoOutput => "no_output",
                Outcome::Unscored => "unscored",
                // a scored row without a GED: no number to compare
                Outcome::Scored => "scored_without_ged",
            };
            let s = match &r.failure {
                Some(f) => format!("{o}: {}", clean(f)),
                None => o.to_string(),
            };
            (Level::NotScored, s, None, false, None)
        }
    };
    RowSide {
        level,
        status,
        ged,
        ged_exact: exact,
        ged_lower: lower,
        types_perfect: r.types.as_ref().map(|t| t.perfect),
        types: r.types.as_ref().map(|t| {
            format!(
                "params {}/{}, locals {}/{}",
                t.params_right, t.params_truth, t.locals_matched, t.locals_truth
            )
        }),
    }
}

/// Nearest-rank percentile of an ascending list (None when empty).
pub(crate) fn percentile(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    Some(sorted[rank - 1])
}

fn totals(label: &str, m: &BTreeMap<RowKey, RowSide>, common: &BTreeSet<&RowKey>) -> Totals {
    let mut ged: Vec<f64> = common.iter().filter_map(|k| m[*k].ged).collect();
    ged.sort_by(f64::total_cmp);
    let n = ged.len() as f64;
    // a fold from +0.0: an empty f64 sum is -0.0
    let sum = ged.iter().fold(0.0, |a, g| a + g);
    let width = common
        .iter()
        .filter_map(|k| m[*k].ged.zip(m[*k].ged_lower).map(|(u, l)| u - l))
        .fold(0.0, |a, w| a + w);
    Totals {
        label: label.to_string(),
        rows: m.len(),
        scored: m.values().filter(|s| s.level >= Level::Scored).count(),
        perfect: m.values().filter(|s| s.level == Level::Perfect).count(),
        types_perfect: m.values().filter(|s| s.types_perfect == Some(true)).count(),
        distance_on_common: sum,
        mean_ged_on_common: (n > 0.0).then(|| sum / n),
        ged_p90: percentile(&ged, 0.90),
        ged_p95: percentile(&ged, 0.95),
        ged_p99: percentile(&ged, 0.99),
        mean_bound_width: (n > 0.0).then(|| width / n),
        ged_histogram: GED_BUCKETS
            .iter()
            .enumerate()
            .map(|(i, (_, hi))| {
                let lo = if i == 0 {
                    f64::NEG_INFINITY
                } else {
                    GED_BUCKETS[i - 1].1
                };
                ged.iter().filter(|g| **g > lo && **g <= *hi).count()
            })
            .collect(),
    }
}

/// Text from outside (labels, names, failure texts) goes into Markdown: one
/// line, nothing that ends a code span or a table cell or opens markup,
/// bounded. The renderer puts every such text inside a code span, where
/// GitHub makes no mention, issue reference or link of `@x`, `#1` or a URL.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '`' => '\'',
            '<' => '(',
            '>' => ')',
            '|' => '/',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(80)
        .collect()
}

/// Refuse a tool the registry marks as LLM-based, the rule the publication
/// gate applies (`validate_rows`): FreshBench measures static decompilers only.
pub fn refuse_llm(tool: &str, registry: &Path) -> Result<()> {
    let text = std::fs::read_to_string(registry)
        .with_context(|| format!("read {}", registry.display()))?;
    let reg: BTreeMap<String, crate::policy::ToolInfo> = serde_json::from_str(&text)
        .with_context(|| format!("{}: not a tool registry", registry.display()))?;
    if reg.get(tool).is_some_and(|t| t.llm) {
        bail!(
            "{tool} is an LLM-based tool in {}: FreshBench does not measure it",
            registry.display()
        );
    }
    Ok(())
}

/// What head's GED did against base's, from the two intervals.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum GedMove {
    /// the same value
    Same,
    /// head's lower bound is above base's upper bound by this much: worse
    /// whatever the true distances are
    Worse(f64),
    /// head's upper bound is below base's lower bound by this much: better
    Better(f64),
    /// the values differ, the intervals overlap: unknown
    Unknown,
}

/// Compare two GED intervals `(lower, upper)` of one row: head against base.
pub(crate) fn interval_move(b: (f64, f64), h: (f64, f64)) -> GedMove {
    let ((bl, bu), (hl, hu)) = (b, h);
    if hl > bu {
        GedMove::Worse(hl - bu)
    } else if hu < bl {
        GedMove::Better(bl - hu)
    } else if hu != bu {
        GedMove::Unknown
    } else {
        GedMove::Same
    }
}

/// Compare two sides that are both scored.
fn ged_move(b: &RowSide, h: &RowSide) -> GedMove {
    let (Some(bu), Some(hu)) = (b.ged, h.ged) else {
        return GedMove::Same;
    };
    interval_move(
        (b.ged_lower.unwrap_or(bu), bu),
        (h.ged_lower.unwrap_or(hu), hu),
    )
}

fn bounds(s: &RowSide) -> String {
    match (s.ged_lower, s.ged) {
        (Some(l), Some(u)) if l != u => format!("[{l}, {u}]"),
        (_, Some(u)) => format!("{u}"),
        _ => s.status.clone(),
    }
}

/// Compare two runs of one tool on the same rows: every GED change counts
/// (tolerance 0), see [`diff_with`].
pub fn diff(
    base: &[Row],
    head: &[Row],
    labels: (&str, &str),
    max_regressions: usize,
) -> Result<Diff> {
    diff_with(base, head, labels, max_regressions, 0.0)
}

/// Compare two runs of one tool on the same rows. `ged_tolerance`: a GED move
/// that is proven but not larger than this is `changed`, not a regression or an
/// improvement (a perfect score lost or gained is a status and is never
/// tolerated).
pub fn diff_with(
    base: &[Row],
    head: &[Row],
    labels: (&str, &str),
    max_regressions: usize,
    ged_tolerance: f64,
) -> Result<Diff> {
    ensure!(
        ged_tolerance.is_finite() && ged_tolerance >= 0.0,
        "the GED tolerance must be a number of at least 0"
    );
    let tool = one(base, "tool", |r| &r.tool).context("base")?;
    let head_tool = one(head, "tool", |r| &r.tool).context("head")?;
    ensure!(
        tool == head_tool,
        "base rows are of {tool}, head rows of {head_tool}: compare one tool with itself"
    );
    let scorer = one(base, "scorer", |r| &r.scorer).context("base")?;
    let head_scorer = one(head, "scorer", |r| &r.scorer).context("head")?;
    ensure!(
        scorer == head_scorer,
        "base and head were scored by different scorers ({scorer} and {head_scorer}): \
         score both with one freshbench build"
    );
    let (b, h) = (by_key(base, "base")?, by_key(head, "head")?);
    let only_base: Vec<_> = b.keys().filter(|k| !h.contains_key(*k)).collect();
    let only_head: Vec<_> = h.keys().filter(|k| !b.contains_key(*k)).collect();
    if !only_base.is_empty() || !only_head.is_empty() {
        let first = only_base
            .iter()
            .chain(&only_head)
            .next()
            .map(|k| show_key(k));
        bail!(
            "base and head are not the same rows ({} only in base, {} only in head, e.g. {}): \
             run both on the same sample",
            only_base.len(),
            only_head.len(),
            first.unwrap_or_default()
        );
    }
    let common: BTreeSet<&RowKey> = b
        .iter()
        .filter(|(k, s)| s.ged.is_some() && h[*k].ged.is_some())
        .map(|(k, _)| k)
        .collect();
    let mut rows = Vec::new();
    let mut unchanged = 0;
    for (k, bs) in &b {
        let hs = &h[k];
        let mut worse = Vec::new();
        let mut better = Vec::new();
        let mut notes = Vec::new();
        let mut unknown = false;
        let ged_delta = match (bs.ged, hs.ged) {
            (Some(x), Some(y)) => Some(y - x),
            _ => None,
        };
        let both_scored = bs.level >= Level::Scored && hs.level >= Level::Scored;
        if !both_scored {
            // one side has no score: a status, not a value
            if hs.level < bs.level {
                worse.push(format!("GED {} -> {}", bs.status, hs.status));
            } else if hs.level > bs.level {
                better.push(format!("GED {} -> {}", bs.status, hs.status));
            }
        } else {
            let mv = ged_move(bs, hs);
            let d = ged_delta.unwrap_or(0.0);
            // an interval is a point when both scores are exact
            let exact = bs.ged_exact && hs.ged_exact;
            let sized = |what: &str, by: f64| {
                if exact {
                    format!("GED {d:+}")
                } else {
                    format!(
                        "GED {what} by at least {by} (bounds: base {}, head {})",
                        bounds(bs),
                        bounds(hs)
                    )
                }
            };
            match mv {
                // a perfect score is a status: lost when head cannot be zero
                GedMove::Worse(_) if bs.level == Level::Perfect => {
                    worse.push(format!("GED {} -> {}", bs.status, hs.status));
                }
                GedMove::Better(_) if hs.level == Level::Perfect => {
                    better.push(format!("GED {} -> {}", bs.status, hs.status));
                }
                GedMove::Worse(by) if by > ged_tolerance => worse.push(sized("worse", by)),
                GedMove::Better(by) if by > ged_tolerance => better.push(sized("better", by)),
                GedMove::Worse(by) | GedMove::Better(by) => notes.push(format!(
                    "{} (within the tolerance {ged_tolerance})",
                    sized(
                        if matches!(mv, GedMove::Worse(_)) {
                            "worse"
                        } else {
                            "better"
                        },
                        by
                    )
                )),
                GedMove::Unknown => {
                    unknown = true;
                    notes.push(format!(
                        "GED {d:+}, unproven: bounds overlap (base {}, head {})",
                        bounds(bs),
                        bounds(hs)
                    ));
                }
                GedMove::Same => {}
            }
        }
        let (bt, ht) = (
            bs.types_perfect == Some(true),
            hs.types_perfect == Some(true),
        );
        if bt && !ht {
            worse.push("types perfect lost".to_string());
        } else if ht && !bt {
            better.push("types perfect gained".to_string());
        }
        let moved = ged_delta.is_some_and(|d| d != 0.0)
            || bs.types != hs.types
            || bs.status != hs.status
            || bs.ged_lower != hs.ged_lower;
        let verdict = if !worse.is_empty() {
            Verdict::Regressed
        } else if !better.is_empty() {
            Verdict::Improved
        } else if unknown {
            Verdict::Uncertain
        } else if moved {
            Verdict::Changed
        } else {
            unchanged += 1;
            continue;
        };
        let mut reasons = worse;
        reasons.extend(better);
        reasons.extend(notes);
        if verdict == Verdict::Changed {
            if reasons.is_empty() {
                if let Some(d) = ged_delta.filter(|d| *d != 0.0) {
                    reasons.push(format!("GED {d:+}"));
                }
            }
            if bs.types != hs.types {
                reasons.push("type counts moved".to_string());
            }
            if bs.status != hs.status && bs.level == hs.level {
                reasons.push(format!("{} -> {}", bs.status, hs.status));
            }
        }
        rows.push(RowChange {
            verdict,
            build: k.build(),
            project: k.project.clone(),
            binary: k.binary.clone(),
            function: k.function.clone(),
            base: bs.clone(),
            head: hs.clone(),
            ged_delta,
            reasons,
        });
    }
    rows.sort_by(|x, y| {
        (x.verdict, &x.build, &x.project, &x.binary, &x.function).cmp(&(
            y.verdict,
            &y.build,
            &y.project,
            &y.binary,
            &y.function,
        ))
    });
    let count = |v: Verdict| rows.iter().filter(|r| r.verdict == v).count();
    let regressed = count(Verdict::Regressed);
    Ok(Diff {
        format: FORMAT.to_string(),
        sample: true,
        tool: clean(tool),
        scorer: scorer.to_string(),
        base: totals(&clean(labels.0), &b, &common),
        head: totals(&clean(labels.1), &h, &common),
        common_scored: common.len(),
        regressed,
        improved: count(Verdict::Improved),
        uncertain: count(Verdict::Uncertain),
        changed: count(Verdict::Changed),
        unchanged,
        max_regressions,
        evidence: None,
        delta: Some(crate::metric_delta::compute(base, head)?),
        ged_tolerance,
        metric_gates: Vec::new(),
        passed: regressed <= max_regressions,
        rows,
    })
}

fn ged_cell(s: &RowSide) -> String {
    match s.ged {
        Some(g) if s.ged_exact => format!("{g}"),
        Some(g) => match s.ged_lower.filter(|l| *l > 0.0) {
            Some(l) => format!("{l}..{g}"),
            None => format!("≤{g}"),
        },
        None => s.status.clone(),
    }
}

fn types_cell(s: &RowSide) -> String {
    match (s.types_perfect, &s.types) {
        (Some(true), _) => "perfect".to_string(),
        (Some(false), Some(t)) => t.clone(),
        _ => "-".to_string(),
    }
}

/// The gated metrics, each on its own line, and the functions that regressed on a
/// failed one. Empty when no metric is gated.
fn gates_markdown(d: &Diff, keep: usize) -> String {
    if d.metric_gates.is_empty() {
        return String::new();
    }
    let mut o = String::from(
        "**Metric gates** (`--gate-metrics`): each metric is judged alone, so a regression on one \
         is not offset by an improvement on another.\n\n| metric | regressed | allowed | |\n|---|---:|---:|---|\n",
    );
    for g in &d.metric_gates {
        let word = if g.judged == 0 {
            "✕ failed: no row could be judged, so the gate could not pass"
        } else if g.passed {
            "✓ passed"
        } else {
            "✕ failed"
        };
        let _ = writeln!(
            o,
            "| `{}` | {} of {} | {} | {word} |",
            clean(&g.metric),
            g.regressed,
            g.judged,
            g.max
        );
    }
    o.push('\n');
    if let Some(delta) = &d.delta {
        for g in d
            .metric_gates
            .iter()
            .filter(|g| !g.passed && g.regressed > 0)
        {
            let fns: Vec<_> = delta
                .functions
                .iter()
                .filter(|f| crate::metric_delta::MetricDelta::regressed_on(f, &g.metric))
                .collect();
            let _ = writeln!(
                o,
                "<details open><summary>Regressed on `{}` ({})</summary>\n",
                clean(&g.metric),
                fns.len()
            );
            for f in fns.iter().take(keep) {
                let _ = writeln!(
                    o,
                    "- `{}` `{}/{}` in `{}`",
                    clean(&f.function),
                    clean(&f.project),
                    clean(&f.binary),
                    clean(&f.build)
                );
            }
            if fns.len() > keep {
                let _ = writeln!(
                    o,
                    "\n... and {} more in `metric-delta.json`.",
                    fns.len() - keep
                );
            }
            let _ = writeln!(o, "\n</details>\n");
        }
    }
    o
}

/// The comment / job summary. `keep` rows are listed per verdict; the rest are
/// in `diff.json`.
pub fn render_markdown(d: &Diff, keep: usize) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "{COMMENT_MARK}:{} -->", d.tool);
    let verdict = if d.passed {
        "passed"
    } else if d.exit_code() == 3 {
        "INCONCLUSIVE"
    } else {
        "FAILED"
    };
    let _ = writeln!(
        o,
        "### FreshBench sample diff for `{}`: {verdict}\n",
        d.tool
    );
    if let Some(e) = &d.evidence {
        let b = evidence_banner(e);
        if !b.is_empty() {
            let _ = writeln!(o, "{b}");
        }
    }
    let _ = writeln!(
        o,
        "Rows of the pinned M1 sample set, base against head of one tool. A check, never a \
         ranking: FreshBench does not publish these results (the publication gate refuses them).\n"
    );
    let _ = writeln!(o, "| | base `{}` | head `{}` |", d.base.label, d.head.label);
    let _ = writeln!(o, "|---|---:|---:|");
    let _ = writeln!(o, "| rows | {} | {} |", d.base.rows, d.head.rows);
    let _ = writeln!(o, "| scored | {} | {} |", d.base.scored, d.head.scored);
    let _ = writeln!(
        o,
        "| perfect (GED 0) | {} | {} |",
        d.base.perfect, d.head.perfect
    );
    let _ = writeln!(
        o,
        "| total GED on the {} rows scored in both | {} | {} |",
        d.common_scored, d.base.distance_on_common, d.head.distance_on_common
    );
    let f = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.2}"));
    let _ = writeln!(
        o,
        "| mean GED on those rows | {} | {} |",
        f(d.base.mean_ged_on_common),
        f(d.head.mean_ged_on_common)
    );
    let _ = writeln!(
        o,
        "| GED p95 / p99 on those rows | {} / {} | {} / {} |",
        f(d.base.ged_p95),
        f(d.base.ged_p99),
        f(d.head.ged_p95),
        f(d.head.ged_p99)
    );
    let _ = writeln!(
        o,
        "| mean GED bound width (0: all exact) | {} | {} |",
        f(d.base.mean_bound_width),
        f(d.head.mean_bound_width)
    );
    let _ = writeln!(
        o,
        "| types perfect | {} | {} |\n",
        d.base.types_perfect, d.head.types_perfect
    );
    if let Some(delta) = &d.delta {
        let _ = writeln!(
            o,
            "<details><summary>Metric by metric (rows per verdict; <code>metric-delta.json</code> has \
             every function)</summary>\n"
        );
        let _ = writeln!(
            o,
            "| metric | compared | regressed | uncertain | improved | unchanged | not measured |"
        );
        let _ = writeln!(o, "|---|---:|---:|---:|---:|---:|---:|");
        for (name, c) in delta.lines().into_iter().filter(|l| l.1.compared > 0) {
            let _ = writeln!(
                o,
                "| `{name}` | {} | {} | {} | {} | {} | {} |",
                c.compared, c.regressed, c.uncertain, c.improved, c.unchanged, c.unmeasured
            );
        }
        if delta.churn.compared > 0 {
            let _ = writeln!(
                o,
                "\nOutput changed on {} of {} functions ({} with no metric moving).",
                delta.churn.changed, delta.churn.compared, delta.churn.silent
            );
        }
        let _ = writeln!(
            o,
            "\n{} functions regressed on one metric and improved on another.\n\n</details>\n",
            delta.summary.functions_mixed
        );
    }
    o += &gates_markdown(d, keep);
    let _ = writeln!(
        o,
        "**{} regressed, {} improved, {} uncertain, {} changed otherwise, {} unchanged.** The \
         check fails when more than {} rows regressed. A row regresses when its GED status \
         (perfect > scored > not scored) or its types-perfect flag got worse, or when its GED \
         is *proven* worse: head's lower bound is above base's upper bound by more than {}. \
         An *uncertain* row has a different GED whose bounds overlap, so neither side is \
         proven better; it is listed to be looked at and never counts for or against. Rows \
         that improved elsewhere do not offset a regression.\n",
        d.regressed,
        d.improved,
        d.uncertain,
        d.changed,
        d.unchanged,
        d.max_regressions,
        d.ged_tolerance
    );
    for (v, title) in [
        (Verdict::Regressed, "Regressed"),
        (
            Verdict::Uncertain,
            "Uncertain (GED differs, bounds overlap)",
        ),
        (Verdict::Improved, "Improved"),
        (
            Verdict::Changed,
            "Changed otherwise (nothing proven beyond the tolerance)",
        ),
    ] {
        let rows: Vec<_> = d.rows.iter().filter(|r| r.verdict == v).collect();
        if rows.is_empty() {
            continue;
        }
        let open = if v == Verdict::Regressed { " open" } else { "" };
        let _ = writeln!(
            o,
            "<details{open}><summary>{title} ({})</summary>\n",
            rows.len()
        );
        let _ = writeln!(
            o,
            "| build | function | GED base -> head | types base -> head | what moved |"
        );
        let _ = writeln!(o, "|---|---|---|---|---|");
        for r in rows.iter().take(keep) {
            let _ = writeln!(
                o,
                "| `{}` | `{}` `{}/{}` | `{}` -> `{}` | {} -> {} | `{}` |",
                clean(&r.build),
                clean(&r.function),
                clean(&r.project),
                clean(&r.binary),
                ged_cell(&r.base),
                ged_cell(&r.head),
                types_cell(&r.base),
                types_cell(&r.head),
                r.reasons.join("; ")
            );
        }
        if rows.len() > keep {
            let _ = writeln!(o, "\n... and {} more in `diff.json`.", rows.len() - keep);
        }
        let _ = writeln!(o, "\n</details>\n");
    }
    let _ = writeln!(
        o,
        "Scorer `{}`. `≤g` marks a GED that is an upper bound, `l..g` an approximation whose true \
         distance lies between its lower bound `l` and `g`.",
        d.scorer
    );
    o
}

/// Write `diff.json`, `diff.md` and the sample marker into `out`.
pub fn write(d: &Diff, keep: usize, out: &Path) -> Result<String> {
    std::fs::create_dir_all(out).with_context(|| format!("create {}", out.display()))?;
    let md = render_markdown(d, keep);
    std::fs::write(out.join("diff.json"), serde_json::to_vec_pretty(d)?)?;
    std::fs::write(out.join("diff.md"), &md)?;
    if let Some(delta) = &d.delta {
        std::fs::write(
            out.join("metric-delta.json"),
            serde_json::to_vec_pretty(delta)?,
        )?;
    }
    std::fs::write(out.join("diff.html"), crate::diff_view::render(d, keep))?;
    std::fs::write(
        out.join(crate::sample::MARKER),
        serde_json::to_vec_pretty(&serde_json::json!({"sample": true, "diff": FORMAT}))?,
    )?;
    Ok(md)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(f: &str, outcome: &str, ged: Option<f64>, types: Option<bool>, scorer: &str) -> Row {
        let mut v = serde_json::json!({
            "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
            "binary": "b", "function": f, "tool": "t", "outcome": outcome,
            "scorer": scorer,
        });
        if let Some(g) = ged {
            v["ged"] = serde_json::json!({"value": g, "exact": true,
                "source_nodes": 3, "source_edges": 2, "output_nodes": 3, "output_edges": 2});
        }
        if outcome == "no_output" {
            v["failure"] = serde_json::json!("timeout");
        }
        if let Some(p) = types {
            v["types"] = serde_json::json!({"params_truth": 2, "params_output": 2,
                "params_right": if p { 2 } else { 1 }, "return_right": false,
                "locals_truth": 1, "locals_output": 1, "locals_matched": 1, "perfect": p});
        }
        serde_json::from_value(v).unwrap()
    }

    fn perfect(f: &str) -> Row {
        row(f, "scored", Some(0.0), Some(true), "s")
    }
    fn imperfect(f: &str) -> Row {
        row(f, "scored", Some(4.0), Some(true), "s")
    }

    /// The mutation the check exists for: ten rows lose a perfect score and ten
    /// others gain one. The counts are equal, so `sample check` passes; the
    /// per-row diff fails.
    #[test]
    fn ten_worse_and_ten_better_fails_where_the_count_check_passes() {
        let names: Vec<String> = (0..40).map(|i| format!("f{i:02}")).collect();
        let base: Vec<Row> = names
            .iter()
            .enumerate()
            .map(|(i, n)| if i < 20 { perfect(n) } else { imperfect(n) })
            .collect();
        // f00..f09 perfect -> scored, f20..f29 scored -> perfect
        let head: Vec<Row> = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                if i < 10 || (20..30).contains(&i) {
                    if i < 10 {
                        imperfect(n)
                    } else {
                        perfect(n)
                    }
                } else {
                    base[i].clone()
                }
            })
            .collect();
        let count_check = crate::sample::check(
            &crate::sample::baseline_of(&base, "t").unwrap(),
            &crate::sample::baseline_of(&head, "t").unwrap(),
        );
        assert!(count_check.is_ok(), "the aggregate check is blind to it");
        let d = diff(&base, &head, ("main", "pr"), 0).unwrap();
        assert_eq!((d.regressed, d.improved, d.unchanged), (10, 10, 20));
        assert!(!d.passed);
        assert_eq!(d.base.perfect, d.head.perfect);
        assert_eq!(d.rows[0].verdict, Verdict::Regressed);
        assert_eq!(d.rows[0].function, "f00");
        assert_eq!(d.rows[0].reasons, ["GED perfect -> scored"]);
        assert_eq!(d.rows[0].ged_delta, Some(4.0));
        // the threshold is configurable: ten regressions allowed passes
        assert!(diff(&base, &head, ("main", "pr"), 10).unwrap().passed);
        assert!(!diff(&base, &head, ("main", "pr"), 9).unwrap().passed);
        let md = render_markdown(&d, 3);
        assert!(
            md.starts_with("<!-- freshbench-sample-diff:t -->\n"),
            "{md}"
        );
        assert!(md.contains(": FAILED"), "{md}");
        assert!(md.contains("10 regressed, 10 improved"), "{md}");
        assert!(md.contains("... and 7 more in `diff.json`"), "{md}");
    }

    /// A row with an approximate GED: `value` is the upper bound, `lower` the
    /// scorer's lower bound.
    fn approx(f: &str, value: f64, lower: Option<f64>) -> Row {
        let mut r = row(f, "scored", Some(value), None, "s");
        if let Some(g) = r.ged.as_mut() {
            g.exact = false;
            g.lower_bound = lower;
        }
        r
    }
    fn exact(f: &str, value: f64) -> Row {
        row(f, "scored", Some(value), None, "s")
    }
    fn one_verdict(base: Row, head: Row, tol: f64) -> (Verdict, Vec<String>) {
        let d = diff_with(&[base], &[head], ("a", "b"), 0, tol).unwrap();
        match d.rows.first() {
            Some(r) => (r.verdict, r.reasons.clone()),
            None => (Verdict::Changed, vec!["unchanged".into()]),
        }
    }

    /// The review's table: 2 -> 80 used to be a mere change, 80 -> 2 too.
    #[test]
    fn a_large_exact_move_inside_one_status_is_proven_either_way() {
        assert_eq!(
            one_verdict(exact("f", 2.0), exact("f", 80.0), 0.0),
            (Verdict::Regressed, vec!["GED +78".to_string()])
        );
        assert_eq!(
            one_verdict(exact("f", 80.0), exact("f", 2.0), 0.0),
            (Verdict::Improved, vec!["GED -78".to_string()])
        );
        // 10 -> 10 and 0 -> 1 keep their verdicts
        assert_eq!(
            one_verdict(exact("f", 10.0), exact("f", 10.0), 0.0).1,
            ["unchanged"]
        );
        assert_eq!(
            one_verdict(exact("f", 0.0), exact("f", 1.0), 0.0),
            (
                Verdict::Regressed,
                vec!["GED perfect -> scored".to_string()]
            )
        );
        // 5 -> no output
        let d = diff(
            &[exact("f", 5.0)],
            &[row("f", "no_output", None, None, "s")],
            ("a", "b"),
            0,
        )
        .unwrap();
        assert_eq!(d.rows[0].verdict, Verdict::Regressed);
    }

    #[test]
    fn overlapping_bounds_are_uncertain_and_never_fail_the_gate() {
        // base 8 (exact); head <= 12, true distance somewhere in 5..12
        let (v, why) = one_verdict(exact("f", 8.0), approx("f", 12.0, Some(5.0)), 0.0);
        assert_eq!(v, Verdict::Uncertain);
        assert!(
            why[0].starts_with("GED +4, unproven: bounds overlap"),
            "{why:?}"
        );
        assert!(
            why[0].contains("head 5..12") || why[0].contains("head [5, 12]"),
            "{why:?}"
        );
        let d = diff(
            &[exact("f", 8.0)],
            &[approx("f", 12.0, Some(5.0))],
            ("a", "b"),
            0,
        )
        .unwrap();
        assert_eq!((d.regressed, d.improved, d.uncertain), (0, 0, 1));
        assert!(d.passed, "an unproven move must not fail the check");
        // no lower bound reported: 0, so 8 -> <=12 is also unproven
        assert_eq!(
            one_verdict(exact("f", 8.0), approx("f", 12.0, None), 0.0).0,
            Verdict::Uncertain
        );
    }

    #[test]
    fn a_proven_move_through_bounds_is_a_regression_or_an_improvement() {
        // head's true distance is at least 20, base's at most 10
        let (v, why) = one_verdict(
            approx("f", 10.0, Some(4.0)),
            approx("f", 30.0, Some(20.0)),
            0.0,
        );
        assert_eq!(v, Verdict::Regressed);
        assert!(why[0].starts_with("GED worse by at least 10 "), "{why:?}");
        // and the other way round
        let (v, why) = one_verdict(
            approx("f", 30.0, Some(20.0)),
            approx("f", 10.0, Some(4.0)),
            0.0,
        );
        assert_eq!(v, Verdict::Improved);
        assert!(why[0].starts_with("GED better by at least 10 "), "{why:?}");
        // equal values with different bounds: nothing moved in the score
        let d = diff(
            &[approx("f", 10.0, Some(4.0))],
            &[approx("f", 10.0, Some(9.0))],
            ("a", "b"),
            0,
        )
        .unwrap();
        assert_eq!((d.regressed, d.uncertain), (0, 0));
    }

    #[test]
    fn a_perfect_score_is_lost_only_when_the_head_cannot_be_perfect() {
        // head <= 6 with lower bound 0 may be a perfect row the search missed
        assert_eq!(
            one_verdict(exact("f", 0.0), approx("f", 6.0, Some(0.0)), 0.0).0,
            Verdict::Uncertain
        );
        // lower bound 2: it is not perfect, whatever the tolerance
        assert_eq!(
            one_verdict(exact("f", 0.0), approx("f", 6.0, Some(2.0)), 100.0),
            (
                Verdict::Regressed,
                vec!["GED perfect -> scored".to_string()]
            )
        );
        // gaining one needs the same proof about base
        assert_eq!(
            one_verdict(approx("f", 6.0, Some(2.0)), exact("f", 0.0), 100.0).0,
            Verdict::Improved
        );
        assert_eq!(
            one_verdict(approx("f", 6.0, Some(0.0)), exact("f", 0.0), 0.0).0,
            Verdict::Uncertain
        );
    }

    #[test]
    fn the_tolerance_moves_a_small_proven_change_out_of_the_gate() {
        let (v, why) = one_verdict(exact("f", 10.0), exact("f", 12.0), 2.0);
        assert_eq!(v, Verdict::Changed);
        assert_eq!(why, ["GED +2 (within the tolerance 2)"]);
        assert_eq!(
            one_verdict(exact("f", 10.0), exact("f", 13.0), 2.0).0,
            Verdict::Regressed
        );
        assert!(diff_with(&[exact("f", 1.0)], &[exact("f", 1.0)], ("a", "b"), 0, -1.0).is_err());
        assert!(diff_with(
            &[exact("f", 1.0)],
            &[exact("f", 1.0)],
            ("a", "b"),
            0,
            f64::NAN
        )
        .is_err());
    }

    #[test]
    fn a_mixed_row_is_a_regression_and_an_improvement_elsewhere_does_not_offset_it() {
        // 2 -> 80 and 80 -> 2: equal sums, one regression, one improvement
        let base = vec![exact("a", 2.0), exact("b", 80.0)];
        let head = vec![exact("a", 80.0), exact("b", 2.0)];
        let d = diff(&base, &head, ("a", "b"), 0).unwrap();
        assert_eq!((d.regressed, d.improved), (1, 1));
        assert_eq!(d.base.distance_on_common, d.head.distance_on_common);
        assert!(!d.passed);
    }

    #[test]
    fn totals_carry_the_tail_and_the_uncertainty_of_the_ged() {
        let names: Vec<String> = (1..=100).map(|i| format!("f{i:03}")).collect();
        let base: Vec<Row> = names
            .iter()
            .enumerate()
            .map(|(i, n)| exact(n, i as f64 + 1.0))
            .collect();
        let d = diff(&base, &base, ("a", "b"), 0).unwrap();
        assert_eq!(
            (d.base.ged_p90, d.base.ged_p95, d.base.ged_p99),
            (Some(90.0), Some(95.0), Some(99.0))
        );
        assert_eq!(d.base.mean_ged_on_common, Some(50.5));
        assert_eq!(d.base.mean_bound_width, Some(0.0));
        let wide = vec![approx("a", 10.0, Some(4.0)), approx("b", 6.0, Some(6.0))];
        let d = diff(&wide, &wide, ("a", "b"), 0).unwrap();
        assert_eq!(d.base.mean_bound_width, Some(3.0));
        // nothing scored: no statistic, never NaN
        let none = vec![row("c", "no_output", None, None, "s")];
        let d = diff(&none, &none, ("a", "b"), 0).unwrap();
        assert_eq!((d.base.mean_ged_on_common, d.base.ged_p95), (None, None));
    }

    fn ev(
        bv: &str,
        bt: Option<&str>,
        hv: &str,
        ht: Option<&str>,
        allow: bool,
        accept: bool,
    ) -> Evidence {
        let side = |v: &str, t: Option<&str>| crate::comparison_evidence::SideEvidence {
            version: v.into(),
            tool_sha256: t.map(|t| t.repeat(64)),
            inputs_sha256: None,
        };
        crate::comparison_evidence::assess(side(bv, bt), side(hv, ht), allow, accept)
    }

    /// The failure this closes: base and head ran one binary, every row is equal, the check
    /// passed and said (at most) "warning".
    #[test]
    fn an_identical_binary_is_inconclusive_and_does_not_pass() {
        let rows = vec![perfect("a"), imperfect("b")];
        let d = diff(&rows, &rows, ("c1", "c2"), 0).unwrap();
        assert!(
            d.passed && d.exit_code() == 0,
            "without provenance: not assessed"
        );
        let d = d.with_evidence(ev("c1", Some("a"), "c2", Some("a"), false, false));
        assert!(!d.passed && d.inconclusive());
        assert_eq!(d.exit_code(), 3);
        let md = render_markdown(&d, 50);
        assert!(
            md.contains(": INCONCLUSIVE") && md.contains("not evidence of anything"),
            "{md}"
        );
        assert!(md.contains("[!WARNING]"), "{md}");
        // the banner comes before the numbers; the mark stays the first line
        assert!(md.starts_with("<!-- freshbench-sample-diff:t -->\n"));
        assert!(md.find("INCONCLUSIVE").unwrap() < md.find("| rows |").unwrap());
        let json = serde_json::to_value(&d).unwrap();
        assert_eq!(json["evidence"]["relation"], "identical_source_changed");
        assert_eq!(json["evidence"]["comparison"], "inconclusive");
        assert_eq!(json["passed"], false);
    }

    #[test]
    fn a_regression_outranks_an_inconclusive_comparison_in_the_exit_code() {
        let (base, head) = (vec![perfect("a")], vec![imperfect("a")]);
        let d = diff(&base, &head, ("a", "b"), 0).unwrap().with_evidence(ev(
            "1",
            Some("a"),
            "2",
            Some("a"),
            false,
            false,
        ));
        assert_eq!(d.exit_code(), 1);
        // allowed regressions: only the inconclusive comparison is left
        let d = diff(&base, &head, ("a", "b"), 1).unwrap().with_evidence(ev(
            "1",
            Some("a"),
            "2",
            Some("a"),
            false,
            false,
        ));
        assert_eq!(d.exit_code(), 3);
    }

    #[test]
    fn a_distinct_or_accepted_comparison_keeps_the_rows_verdict() {
        let rows = vec![perfect("a")];
        let d = diff(&rows, &rows, ("a", "b"), 0).unwrap();
        let conclusive = d
            .clone()
            .with_evidence(ev("1", Some("a"), "2", Some("b"), false, false));
        assert!(conclusive.passed && conclusive.exit_code() == 0);
        assert!(!render_markdown(&conclusive, 50).contains("INCONCLUSIVE"));
        assert!(!render_markdown(&conclusive, 50).contains("Accepted"));
        let accepted = d.with_evidence(ev("1", Some("a"), "2", Some("a"), true, false));
        assert!(accepted.passed && !accepted.inconclusive());
        let md = render_markdown(&accepted, 50);
        assert!(
            md.contains("Accepted although not evidence") && md.contains(": passed"),
            "{md}"
        );
        // accepted, but a regression still fails
        let (b, h) = (vec![perfect("a")], vec![imperfect("a")]);
        let r = diff(&b, &h, ("a", "b"), 0).unwrap().with_evidence(ev(
            "1",
            Some("a"),
            "2",
            Some("a"),
            true,
            true,
        ));
        assert_eq!(r.exit_code(), 1);
    }

    #[test]
    fn a_version_name_cannot_break_the_banner() {
        let rows = vec![perfect("a")];
        let e = ev("@a `x`\n<b>", Some("a"), "#1 | y", Some("a"), false, false);
        let md = render_markdown(
            &diff(&rows, &rows, ("a", "b"), 0).unwrap().with_evidence(e),
            50,
        );
        let banner: String = md.lines().filter(|l| l.starts_with("> base")).collect();
        for bad in ["@a", "#1", "<b>", "|"] {
            assert!(
                !banner
                    .split('`')
                    .step_by(2)
                    .collect::<String>()
                    .contains(bad),
                "{bad}: {banner}"
            );
        }
    }

    #[test]
    fn identical_runs_pass_with_nothing_listed() {
        let base = vec![
            perfect("a"),
            imperfect("b"),
            row("c", "no_output", None, None, "s"),
        ];
        let d = diff(&base, &base, ("x", "y"), 0).unwrap();
        assert!(d.passed);
        assert!(d.rows.is_empty());
        assert_eq!((d.unchanged, d.common_scored), (3, 2));
        assert!(render_markdown(&d, 50).contains(": passed"));
        // nothing scored: a total of 0, not -0
        let none = vec![row("c", "no_output", None, None, "s")];
        let md = render_markdown(&diff(&none, &none, ("x", "y"), 0).unwrap(), 50);
        assert!(
            md.contains("| total GED on the 0 rows scored in both | 0 | 0 |"),
            "{md}"
        );
    }

    #[test]
    fn every_status_drop_and_every_proven_value_worsening_is_a_regression() {
        let base = vec![
            perfect("lost_score"),
            imperfect("lost_output"),
            imperfect("worse_value"),
            imperfect("types_lost"),
            row("gained", "no_output", None, None, "s"),
        ];
        let head = vec![
            row("lost_score", "unscored", None, None, "s"),
            row("lost_output", "no_output", None, None, "s"),
            row("worse_value", "scored", Some(9.0), Some(true), "s"),
            row("types_lost", "scored", Some(4.0), Some(false), "s"),
            perfect("gained"),
        ];
        let d = diff(&base, &head, ("a", "b"), 0).unwrap();
        let v: BTreeMap<&str, (Verdict, Vec<String>)> = d
            .rows
            .iter()
            .map(|r| (r.function.as_str(), (r.verdict, r.reasons.clone())))
            .collect();
        assert_eq!(v["lost_score"].0, Verdict::Regressed);
        assert_eq!(
            v["lost_score"].1,
            ["GED perfect -> unscored", "types perfect lost"]
        );
        assert_eq!(
            v["lost_output"].1,
            ["GED scored -> no_output: timeout", "types perfect lost"]
        );
        assert_eq!(v["types_lost"].1, ["types perfect lost"]);
        // exact 4 -> exact 9: the old gate passed this ("changed"); the bounds
        // prove it worse
        assert_eq!(
            v["worse_value"],
            (Verdict::Regressed, vec!["GED +5".to_string()])
        );
        assert_eq!(v["gained"].0, Verdict::Improved);
        assert_eq!((d.regressed, d.improved, d.changed), (4, 1, 0));
        // distance only over the rows scored on both sides
        assert_eq!(d.common_scored, 2);
        assert_eq!(
            (d.base.distance_on_common, d.head.distance_on_common),
            (8.0, 13.0)
        );
    }

    #[test]
    fn a_row_better_on_one_metric_and_worse_on_another_is_a_regression() {
        let base = vec![row("f", "scored", Some(3.0), Some(true), "s")];
        let head = vec![row("f", "scored", Some(0.0), Some(false), "s")];
        let d = diff(&base, &head, ("a", "b"), 0).unwrap();
        assert_eq!(d.rows[0].verdict, Verdict::Regressed);
        assert_eq!(
            d.rows[0].reasons,
            ["types perfect lost", "GED scored -> perfect"]
        );
    }

    #[test]
    fn different_scorers_tools_or_rows_are_refused_not_compared() {
        let base = vec![perfect("a"), perfect("b")];
        let other_scorer = vec![
            row("a", "scored", Some(0.0), None, "s2"),
            row("b", "scored", Some(0.0), None, "s2"),
        ];
        let e = diff(&base, &other_scorer, ("a", "b"), 0)
            .unwrap_err()
            .to_string();
        assert!(e.contains("different scorers"), "{e}");
        let mixed = vec![perfect("a"), row("b", "scored", Some(0.0), None, "s2")];
        assert!(
            format!("{:#}", diff(&base, &mixed, ("a", "b"), 0).unwrap_err())
                .contains("several scorers")
        );
        let mut other_tool = base.clone();
        for r in &mut other_tool {
            r.tool = "u".into();
        }
        assert!(diff(&base, &other_tool, ("a", "b"), 0)
            .unwrap_err()
            .to_string()
            .contains("one tool"));
        let fewer = vec![perfect("a")];
        let e = diff(&base, &fewer, ("a", "b"), 0).unwrap_err().to_string();
        assert!(e.contains("1 only in base"), "{e}");
        let twice = vec![perfect("a"), perfect("a")];
        assert!(diff(&twice, &base, ("a", "b"), 0)
            .unwrap_err()
            .to_string()
            .contains("twice"));
        assert!(diff(&[], &base, ("a", "b"), 0).is_err());
    }

    #[test]
    fn failure_text_cannot_break_the_table() {
        let mut bad = row("f", "no_output", None, None, "s");
        bad.failure = Some("crash | <img src=x> `x`\nnext".into());
        let d = diff(&[perfect("f")], &[bad], ("a", "b"), 0).unwrap();
        assert_eq!(
            d.rows[0].head.status,
            "no_output: crash / (img src=x) 'x' next"
        );
        let md = render_markdown(&d, 50);
        let line = md.lines().find(|l| l.contains("`f`")).unwrap();
        assert_eq!(line.matches('|').count(), 6, "{line}");
    }

    /// Adapter stderr ends up in failure texts: it must not ping anyone, link
    /// an issue or carry a link into the pull request's comment. Outside code
    /// spans a table line holds only the renderer's own words.
    #[test]
    fn external_text_is_only_ever_inside_code_spans() {
        let mut bad = row("f@x", "no_output", None, None, "s");
        bad.failure = Some("@octocat see #12 and https://example.com/x".into());
        bad.key.project = "@org #3".into();
        let mut base = perfect("f@x");
        base.key.project = "@org #3".into();
        let d = diff(&[base], &[bad], ("@a #4", "http://b"), 0).unwrap();
        let md = render_markdown(&d, 50);
        for line in md.lines() {
            let outside: String = line.split('`').step_by(2).collect();
            for bad in ["@", "#1", "#3", "#4", "http"] {
                assert!(!outside.contains(bad), "{bad} outside a code span: {line}");
            }
        }
        assert!(md.contains("@octocat see #12"), "{md}");
    }

    #[test]
    fn an_llm_tool_in_the_registry_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let reg = d.path().join("tools.json");
        std::fs::write(
            &reg,
            r#"{"t": {"repo": "o/t"}, "l": {"repo": "o/l", "llm": true}}"#,
        )
        .unwrap();
        refuse_llm("t", &reg).unwrap();
        refuse_llm("unregistered", &reg).unwrap();
        assert!(refuse_llm("l", &reg)
            .unwrap_err()
            .to_string()
            .contains("LLM"));
    }

    #[test]
    fn the_output_is_marked_as_a_sample_and_refused_by_the_report() {
        let d = tempfile::tempdir().unwrap();
        let base = vec![perfect("a")];
        let diff = diff(&base, &base, ("a`b\n<x>", "c"), 0).unwrap();
        assert_eq!(diff.base.label, "a'b (x)");
        let out = d.path().join("diff");
        write(&diff, 50, &out).unwrap();
        let marker: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join(crate::sample::MARKER)).unwrap())
                .unwrap();
        assert_eq!(marker["sample"], true);
        let j: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join("diff.json")).unwrap()).unwrap();
        assert_eq!(j["sample"], true);
        assert_eq!(j["format"], FORMAT);
        assert!(crate::sample::refuse_sample_input(&out).is_err());
        assert!(crate::sample::refuse_sample_input(d.path()).is_err());
    }

    /// A scored row (GED 4 on both sides in these tests) whose imported-call recovery
    /// found `matched` of `truth` calls.
    fn calls(f: &str, truth: u32, matched: u32) -> Row {
        let mut r = imperfect(f);
        let z = serde_json::json!({"truth": 0, "output": 0, "matched": 0});
        r.text = Some(
            serde_json::from_value(serde_json::json!({
                "constants": z, "strings": z, "members": z, "call_args": z,
                "calls": {"truth": truth, "output": matched, "matched": matched},
            }))
            .unwrap(),
        );
        r
    }

    /// Two functions lose calls and three gain them; the GED never moves.
    fn calls_moved() -> (Vec<Row>, Vec<Row>) {
        let names = ["f0", "f1", "f2", "f3", "f4", "f5"];
        let base: Vec<Row> = names.iter().map(|n| calls(n, 6, 3)).collect();
        let head: Vec<Row> = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                calls(
                    n,
                    6,
                    if i < 2 {
                        1
                    } else if i < 5 {
                        5
                    } else {
                        3
                    },
                )
            })
            .collect();
        (base, head)
    }

    #[test]
    fn a_gated_metric_fails_on_its_own_and_an_improvement_elsewhere_does_not_offset_it() {
        let (base, head) = calls_moved();
        let d = diff(&base, &head, ("a", "b"), 0).unwrap();
        assert!(
            d.passed && d.exit_code() == 0,
            "the GED gate sees nothing move"
        );
        let c = &d.delta.as_ref().unwrap().recovery["calls"].counts;
        assert_eq!((c.regressed, c.improved), (2, 3));

        let g = d
            .clone()
            .with_metric_gates(&[("recovery.calls".into(), 0)])
            .unwrap();
        assert!(!g.passed && g.exit_code() == 1);
        assert_eq!(
            g.metric_gates,
            [MetricGate {
                metric: "recovery.calls".into(),
                max: 0,
                judged: 6,
                regressed: 2,
                passed: false
            }],
            "three functions improved and the gate still fails"
        );
        let md = render_markdown(&g, 50);
        assert!(md.contains(": FAILED"), "{md}");
        assert!(
            md.contains("| `recovery.calls` | 2 of 6 | 0 | ✕ failed |"),
            "{md}"
        );
        assert!(md.contains("Regressed on `recovery.calls` (2)"), "{md}");
        assert!(
            md.contains("`f0`") && md.contains("`f1`") && !md.contains("- `f2`"),
            "{md}"
        );
        let html = crate::diff_view::render(&g, 50);
        assert!(
            html.contains("Metric gates") && html.contains("✕ failed"),
            "{html}"
        );

        // the limit is the metric's own: two rows may regress, then it passes
        let ok = d
            .clone()
            .with_metric_gates(&[("recovery.calls".into(), 2)])
            .unwrap();
        assert!(ok.passed && ok.exit_code() == 0 && ok.metric_gates[0].passed);
        assert!(render_markdown(&ok, 50).contains("✓ passed"));
        // a gate does not loosen the row gate: a GED regression still fails it
        let mut worse = head.clone();
        worse[5] = perfect("f5");
        let mut base2 = base.clone();
        base2[5] = imperfect("f5");
        let r = diff(&base2, &worse, ("a", "b"), 0).unwrap();
        assert!(r.passed, "f5 improved");
        let mut worse2 = head.clone();
        worse2[5] = row("f5", "no_output", None, None, "s");
        let r2 = diff(&base, &worse2, ("a", "b"), 0)
            .unwrap()
            .with_metric_gates(&[("recovery.calls".into(), 99)])
            .unwrap();
        assert!(
            !r2.passed && r2.exit_code() == 1,
            "the row gate is still on"
        );
    }

    #[test]
    fn a_gate_that_cannot_judge_or_names_no_metric_is_not_a_pass() {
        // no row has a text score: nothing is compared, so the gate cannot pass
        let base = vec![imperfect("a"), imperfect("b")];
        let d = diff(&base, &base, ("a", "b"), 0).unwrap();
        let g = d
            .clone()
            .with_metric_gates(&[("recovery.calls".into(), 5)])
            .unwrap();
        assert_eq!(
            (g.metric_gates[0].judged, g.metric_gates[0].passed),
            (0, false)
        );
        assert!(!g.passed && g.exit_code() == 1);
        assert!(render_markdown(&g, 50).contains("no row could be judged"));
        // a name that is no metric of the comparison is refused, with the real ones listed
        let e = d
            .clone()
            .with_metric_gates(&[("recovery.nothing".into(), 0)])
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("recovery.nothing") && e.contains("`recovery.calls`"),
            "{e}"
        );
        // the inconclusive comparison keeps failing whichever is applied first
        let (b2, h2) = calls_moved();
        let ev = || ev("1", None, "2", None, false, false);
        let a = diff(&b2, &h2, ("a", "b"), 0)
            .unwrap()
            .with_metric_gates(&[("recovery.calls".into(), 9)])
            .unwrap()
            .with_evidence(ev());
        assert!(!a.passed && a.metric_gates[0].passed);
    }

    /// `status.recompile` reads "unchanged" for a row that no side measured; counting it
    /// would let a gate pass on a run that never recompiled anything.
    #[test]
    fn a_status_nobody_measured_is_no_row_the_gate_could_judge() {
        let base = vec![imperfect("a"), imperfect("b"), imperfect("c")];
        let g = diff(&base, &base, ("a", "b"), 0)
            .unwrap()
            .with_metric_gates(&[("status.recompile".into(), 0)])
            .unwrap();
        let line = g.delta.as_ref().unwrap().lines();
        let compared = line
            .iter()
            .find(|l| l.0 == "status.recompile")
            .unwrap()
            .1
            .compared;
        assert_eq!(compared, 3, "the rows are paired: that is the trap");
        assert_eq!(
            (g.metric_gates[0].judged, g.metric_gates[0].passed),
            (0, false)
        );
        assert!(!g.passed && g.exit_code() == 1);
    }

    /// A types regression is stored under its component (`types.perfect`, ...), so the
    /// list behind a failed `types` gate must read the components, in the Markdown and
    /// in the page, and a regression only a metric saw is not "no row moved".
    #[test]
    fn a_failed_gate_lists_its_functions_in_both_views() {
        let base = vec![imperfect("a"), imperfect("b")];
        let mut head = base.clone();
        head[0] = row("a", "scored", Some(4.0), Some(false), "s");
        let g = diff(&base, &head, ("a", "b"), 9)
            .unwrap()
            .with_metric_gates(&[("types".into(), 0)])
            .unwrap();
        assert!(!g.metric_gates[0].passed);
        let md = render_markdown(&g, 50);
        assert!(
            md.contains("Regressed on `types` (1)") && md.contains("- `a`"),
            "{md}"
        );
        let html = crate::diff_view::render(&g, 50);
        assert!(
            html.contains("Regressed on <code>types</code> (1)") && html.contains("<code>a</code>"),
            "{html}"
        );
        // only recovery.calls moved: the GED sections are empty, the page must not say so
        let (b2, h2) = calls_moved();
        let r = diff(&b2, &h2, ("a", "b"), 0)
            .unwrap()
            .with_metric_gates(&[("recovery.calls".into(), 0)])
            .unwrap();
        let html = crate::diff_view::render(&r, 50);
        assert!(
            html.contains("Regressed on <code>recovery.calls</code> (2)")
                && html.contains("<code>f0</code>")
                && !html.contains("No row moved"),
            "{html}"
        );
    }

    #[test]
    fn gate_specs_parse_as_name_or_name_equals_n_and_refuse_nonsense() {
        let p = |v: &[&str]| parse_gates(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            p(&["recovery.calls", " types = 3 "]).unwrap(),
            [("recovery.calls".to_string(), 0), ("types".to_string(), 3)]
        );
        assert!(p(&[]).unwrap().is_empty());
        assert!(p(&["types=x"])
            .unwrap_err()
            .to_string()
            .contains("not a number"));
        assert!(p(&["types=-1"]).is_err());
        assert!(p(&[""]).is_err());
        assert!(p(&["types", "types=2"])
            .unwrap_err()
            .to_string()
            .contains("twice"));
    }

    #[test]
    fn diff_json_names_the_gates_only_when_there_are_some() {
        let (base, head) = calls_moved();
        let d = diff(&base, &head, ("a", "b"), 0).unwrap();
        let plain = serde_json::to_value(&d).unwrap();
        assert!(
            plain.get("metric_gates").is_none(),
            "an old diff.json is unchanged"
        );
        let g = d
            .with_metric_gates(&[("recovery.calls".into(), 0)])
            .unwrap();
        let j = serde_json::to_value(&g).unwrap();
        assert_eq!(j["metric_gates"][0]["metric"], "recovery.calls");
        assert_eq!(j["metric_gates"][0]["regressed"], 2);
        assert_eq!(j["passed"], false);
    }
}
