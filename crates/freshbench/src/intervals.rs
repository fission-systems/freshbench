//! Clustered bootstrap intervals for the report.
//!
//! A corpus row is one (function, build). The same function appears once per
//! architecture, compiler and level, and a renamed copy of it in another
//! project is correlated with it too, so rows are not independent samples and
//! a row-level interval is too narrow. Here the unit that is resampled is the
//! cluster: the unique function (project, source file, name), or the project.
//!
//! * Pairwise differences between tools use one set of resampled clusters for
//!   every tool, so a difference is a paired one: the mean distance over the
//!   rows both tools scored, and the perfect rate over all rows.
//! * The micro average is over rows. The macro averages give every cluster the
//!   same weight: the mean of the per-function (or per-project) means.
//! * The breakdowns (architecture, compiler, level, size band) carry the
//!   function-clustered interval of their perfect rate.
//!
//! Percentile intervals (2.5% and 97.5%). Deterministic: a fixed seed, one
//! independently seeded SplitMix64 stream per replicate, replicates collected
//! in order, so the output depends on neither `--jobs` nor Rayon scheduling.
//! Nothing here reads a tool's name; every tool is treated alike.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use rayon::prelude::*;
use serde::Serialize;

use crate::bands;
use crate::headroom::SplitMix64;
use crate::report::{esc, num, Summary};
use crate::rows::{Row, RowKey, Table};

/// "FRESHBNC": the seed of every report.
pub const SEED: u64 = 0x4652_4553_4842_4e43;

/// A point estimate with its 95% percentile interval.
#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct Interval {
    pub est: f64,
    pub lo: f64,
    pub hi: f64,
}

impl Interval {
    pub fn excludes_zero(&self) -> bool {
        self.lo > 0.0 || self.hi < 0.0
    }

    pub fn overlaps(&self, o: &Interval) -> bool {
        self.lo <= o.hi && o.lo <= self.hi
    }

    /// The same quantity with the opposite sign (`b - a` from `a - b`).
    fn negated(&self) -> Interval {
        Interval {
            est: -self.est,
            lo: -self.hi,
            hi: -self.lo,
        }
    }
}

/// What is resampled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    /// the unique function: (project, source file, name), over every build
    Function,
    Project,
    /// every row on its own: the naive interval clustering is compared with
    Row,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ToolIntervals {
    /// mean distance over the rows the tool scored
    pub micro_mean: Option<Interval>,
    /// mean over clusters of each cluster's mean distance
    pub macro_mean: Option<Interval>,
    /// perfect / all rows
    pub micro_perfect: Option<Interval>,
    /// mean over clusters of each cluster's perfect rate
    pub macro_perfect: Option<Interval>,
}

/// A paired difference `a - b` (`a` sorts before `b`): negative distance
/// means `a` is closer to the source.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct PairInterval {
    pub a: String,
    pub b: String,
    /// rows both tools scored (the distance difference's population)
    pub common_scored: u64,
    pub mean_diff: Option<Interval>,
    pub perfect_diff: Option<Interval>,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct View {
    pub clusters: u64,
    pub tools: BTreeMap<String, ToolIntervals>,
    pub pairs: Vec<PairInterval>,
    /// bootstrap replicates in which a statistic was undefined (no row of
    /// its population among the drawn clusters), summed over every interval of
    /// the view; they are left out of that interval's percentiles
    pub undefined_replicates: u64,
}

/// dimension -> value -> tool -> interval of the perfect rate
pub type Breakdown = BTreeMap<String, BTreeMap<String, BTreeMap<String, Interval>>>;

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Clustered {
    pub resamples: u64,
    pub seed: u64,
    pub function: View,
    pub project: View,
    pub breakdown: Breakdown,
    /// as `View::undefined_replicates`, over the breakdown intervals
    pub breakdown_undefined_replicates: u64,
}

/// `a - b` seen from `a`, whichever way round the pair is stored.
#[derive(Clone, Copy, Debug)]
pub struct Oriented {
    pub common_scored: u64,
    pub mean_diff: Option<Interval>,
    pub perfect_diff: Option<Interval>,
}

impl View {
    pub fn pair(&self, a: &str, b: &str) -> Option<Oriented> {
        self.pairs.iter().find_map(|p| {
            let flip = if p.a == a && p.b == b {
                false
            } else if p.a == b && p.b == a {
                true
            } else {
                return None;
            };
            let f = |i: Option<Interval>| i.map(|i| if flip { i.negated() } else { i });
            Some(Oriented {
                common_scored: p.common_scored,
                mean_diff: f(p.mean_diff),
                perfect_diff: f(p.perfect_diff),
            })
        })
    }
}

// ---- engine ----------------------------------------------------------------

/// Cluster x statistic matrix: statistics are sums over a cluster's rows, so
/// the statistics of a resample are the sums of the drawn clusters' rows.
struct Matrix {
    k: usize,
    data: Vec<f64>,
}

impl Matrix {
    fn clusters(&self) -> usize {
        self.data.len().checked_div(self.k).unwrap_or(0)
    }

    fn totals(&self) -> Vec<f64> {
        let mut t = vec![0.0; self.k];
        for row in self.data.chunks(self.k.max(1)) {
            for (s, x) in t.iter_mut().zip(row) {
                *s += x;
            }
        }
        t
    }
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The statistic sums of `n` bootstrap resamples. Replicate `r` has its own
/// stream, so replicates are independent of each other and of the order they
/// run in. (SplitMix64 streams seeded `seed + r` would be the same stream
/// shifted by `r`.)
fn replicates(m: &Matrix, n: usize, seed: u64) -> Vec<Vec<f64>> {
    let c = m.clusters();
    (0..n)
        .into_par_iter()
        .map(|r| {
            let mut sums = vec![0.0; m.k];
            if c == 0 {
                return sums;
            }
            let mut rng = SplitMix64(mix(
                seed ^ mix((r as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            ));
            for _ in 0..c {
                let i = (rng.next_u64() % c as u64) as usize;
                for (s, x) in sums.iter_mut().zip(&m.data[i * m.k..(i + 1) * m.k]) {
                    *s += x;
                }
            }
            sums
        })
        .collect()
}

fn ratio(num: f64, den: f64) -> Option<f64> {
    (den > 0.0).then(|| num / den)
}

/// The estimate on the full sample and the 2.5%/97.5% percentiles of `f` over
/// the replicates. None with fewer than two clusters (a resample of one is
/// the sample) or when `f` is undefined on the sample. Replicates where `f` is
/// undefined are left out and counted in `undefined`.
fn interval(
    clusters: usize,
    total: &[f64],
    reps: &[Vec<f64>],
    undefined: &Cell<u64>,
    f: impl Fn(&[f64]) -> Option<f64>,
) -> Option<Interval> {
    if clusters < 2 {
        return None;
    }
    let est = f(total)?;
    let mut v: Vec<f64> = reps.iter().filter_map(|s| f(s)).collect();
    undefined.set(undefined.get() + (reps.len() - v.len()) as u64);
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((q * (v.len() - 1) as f64) as usize).min(v.len() - 1)];
    Some(Interval {
        est,
        lo: at(0.025),
        hi: at(0.975),
    })
}

// ---- main view -------------------------------------------------------------

/// per tool: sum of distances, rows scored, perfect rows, rows, the cluster's
/// mean distance, whether it has one, the cluster's perfect rate
const T: usize = 7;

fn cluster_key(g: Grouping, i: usize, key: &RowKey, per: &BTreeMap<String, Row>) -> String {
    match g {
        Grouping::Function => {
            let (p, s, n) = per.values().next().map_or_else(
                || {
                    (
                        key.project.clone(),
                        key.binary.clone(),
                        key.function.clone(),
                    )
                },
                Row::identity,
            );
            format!("{p}\0{s}\0{n}")
        }
        Grouping::Project => key.project.clone(),
        Grouping::Row => i.to_string(),
    }
}

fn build(table: &Table, tools: &[String], g: Grouping) -> (Matrix, Vec<(usize, usize)>) {
    let n = tools.len();
    let pairs: Vec<(usize, usize)> = (0..n)
        .flat_map(|a| (a + 1..n).map(move |b| (a, b)))
        .collect();
    let k = n * T + pairs.len() * 3;
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut data: Vec<f64> = Vec::new();
    for (i, (key, per)) in table.iter().enumerate() {
        let next = ids.len();
        let c = *ids.entry(cluster_key(g, i, key, per)).or_insert(next);
        if (c + 1) * k > data.len() {
            data.resize((c + 1) * k, 0.0);
        }
        // the distance population is the rows with a known source graph, like
        // `Distance`; the perfect rate counts every row, like `ToolSummary`
        let known = crate::rows::source_graph_for(key, per).is_some();
        let row = &mut data[c * k..(c + 1) * k];
        let ged: Vec<Option<f64>> = tools
            .iter()
            .map(|t| per.get(t).and_then(Row::scored_ged))
            .collect();
        let perfect: Vec<bool> = tools
            .iter()
            .map(|t| per.get(t).is_some_and(|r| r.status().ged.is_pass()))
            .collect();
        for (a, v) in ged.iter().enumerate() {
            row[a * T + 3] += 1.0;
            row[a * T + 2] += f64::from(perfect[a]);
            if let (true, Some(v)) = (known, v) {
                row[a * T] += v;
                row[a * T + 1] += 1.0;
            }
        }
        for (p, &(a, b)) in pairs.iter().enumerate() {
            let o = n * T + p * 3;
            if let (true, Some(x), Some(y)) = (known, ged[a], ged[b]) {
                row[o] += x - y;
                row[o + 1] += 1.0;
            }
            row[o + 2] += f64::from(perfect[a]) - f64::from(perfect[b]);
        }
    }
    if k > 0 {
        for row in data.chunks_mut(k) {
            for a in 0..n {
                if row[a * T + 1] > 0.0 {
                    row[a * T + 4] = row[a * T] / row[a * T + 1];
                    row[a * T + 5] = 1.0;
                }
                row[a * T + 6] = row[a * T + 2] / row[a * T + 3].max(1.0);
            }
        }
    }
    (Matrix { k, data }, pairs)
}

/// The intervals of `tools` over `table`, resampling `g` clusters.
pub fn view(table: &Table, tools: &[String], g: Grouping, resamples: usize, seed: u64) -> View {
    let (m, pairs) = build(table, tools, g);
    let c = m.clusters();
    let total = m.totals();
    let reps = replicates(&m, resamples, seed);
    let n = tools.len();
    let cf = c as f64;
    let undefined = Cell::new(0);
    let iv = |f: &dyn Fn(&[f64]) -> Option<f64>| interval(c, &total, &reps, &undefined, f);
    let mut v = View {
        clusters: c as u64,
        ..Default::default()
    };
    for (a, t) in tools.iter().enumerate() {
        let o = a * T;
        v.tools.insert(
            t.clone(),
            ToolIntervals {
                micro_mean: iv(&|s| ratio(s[o], s[o + 1])),
                macro_mean: iv(&|s| ratio(s[o + 4], s[o + 5])),
                micro_perfect: iv(&|s| ratio(s[o + 2], s[o + 3])),
                macro_perfect: iv(&|s| ratio(s[o + 6], cf)),
            },
        );
    }
    for (p, &(a, b)) in pairs.iter().enumerate() {
        let o = n * T + p * 3;
        v.pairs.push(PairInterval {
            a: tools[a].clone(),
            b: tools[b].clone(),
            common_scored: total[o + 1] as u64,
            mean_diff: iv(&|s| ratio(s[o], s[o + 1])),
            // every tool has every row, so any tool's row count is the total
            perfect_diff: iv(&|s| ratio(s[o + 2], s[3])),
        });
    }
    v.undefined_replicates = undefined.get();
    v
}

// ---- breakdowns ------------------------------------------------------------

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The function-clustered interval of every tool's perfect rate in every
/// slice of `Summary::by`: the same rows and the same rate as its cell.
fn breakdown(table: &Table, tools: &[String], resamples: usize, seed: u64) -> (Breakdown, u64) {
    // slice -> (function -> cluster index, rows x [perfect, rows] per tool)
    type Slice = (BTreeMap<String, usize>, Vec<f64>);
    let n = tools.len();
    let k = n * 2;
    let mut slices: BTreeMap<(&'static str, String), Slice> = BTreeMap::new();
    for (key, per) in table {
        let band = crate::rows::source_graph_for(key, per)
            .map(|g| bands::band(Some(g.nodes)))
            .unwrap_or(bands::UNKNOWN);
        let fkey = cluster_key(Grouping::Function, 0, key, per);
        let perfect: Vec<bool> = tools
            .iter()
            .map(|t| per.get(t).is_some_and(|r| r.status().ged.is_pass()))
            .collect();
        for (dim, val) in [
            ("arch", key.arch.as_str()),
            ("compiler", key.compiler.as_str()),
            ("config", key.config.as_str()),
            ("band", band),
        ] {
            let (ids, data) = slices.entry((dim, val.to_string())).or_default();
            let next = ids.len();
            let c = *ids.entry(fkey.clone()).or_insert(next);
            if (c + 1) * k > data.len() {
                data.resize((c + 1) * k, 0.0);
            }
            for (a, p) in perfect.iter().enumerate() {
                data[c * k + a * 2] += f64::from(*p);
                data[c * k + a * 2 + 1] += 1.0;
            }
        }
    }
    let mut out = Breakdown::new();
    let undefined = Cell::new(0);
    for ((dim, val), (_, data)) in slices {
        let m = Matrix { k, data };
        let c = m.clusters();
        let total = m.totals();
        let reps = replicates(&m, resamples, seed ^ fnv(&format!("{dim}\0{val}")));
        for (a, t) in tools.iter().enumerate() {
            if let Some(i) = interval(c, &total, &reps, &undefined, |s| {
                ratio(s[a * 2], s[a * 2 + 1])
            }) {
                out.entry(dim.to_string())
                    .or_default()
                    .entry(val.clone())
                    .or_default()
                    .insert(t.clone(), i);
            }
        }
    }
    (out, undefined.get())
}

/// Every interval of the report. `resamples == 0` turns them off.
pub fn compute(table: &Table, tools: &[String], resamples: usize, seed: u64) -> Clustered {
    if resamples == 0 || tools.is_empty() {
        return Clustered::default();
    }
    let (breakdown, breakdown_undefined) = breakdown(table, tools, resamples, seed ^ 2);
    Clustered {
        resamples: resamples as u64,
        seed,
        function: view(table, tools, Grouping::Function, resamples, seed),
        project: view(table, tools, Grouping::Project, resamples, seed ^ 1),
        breakdown,
        breakdown_undefined_replicates: breakdown_undefined,
    }
}

// ---- rendering -------------------------------------------------------------

fn sgn(x: f64) -> String {
    format!("{x:+.2}")
}

fn ci(i: Option<Interval>) -> String {
    i.map_or_else(
        || "-".into(),
        |i| {
            format!(
                "{:.2} <span class=mute>[{:.2}, {:.2}]</span>",
                i.est, i.lo, i.hi
            )
        },
    )
}

fn ci_pct(i: Option<Interval>) -> String {
    i.map_or_else(
        || "-".into(),
        |i| {
            format!(
                "{:.1}% <span class=mute>[{:.1}, {:.1}]</span>",
                100.0 * i.est,
                100.0 * i.lo,
                100.0 * i.hi
            )
        },
    )
}

fn diff(i: Option<Interval>, scale: f64) -> String {
    i.map_or_else(
        || "-".into(),
        |i| {
            let t = format!(
                "{:+.2} [{:+.2}, {:+.2}]",
                scale * i.est,
                scale * i.lo,
                scale * i.hi
            );
            if i.excludes_zero() {
                format!("<b>{t}</b>")
            } else {
                t
            }
        },
    )
}

/// How two neighbouring tools compare, `a` ranked before `b` (a lower mean
/// distance over the rows it scored).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// on the rows both scored, `a` is closer to the source: the paired
    /// difference's interval is below 0
    Separated,
    /// on the rows both scored, `b` is closer: the interval is above 0. `a`
    /// ranks first only because it scored fewer or easier rows
    Reversed,
    /// the interval contains 0
    Overlap,
}

/// The order of `a` and `b` (`a` ranked first) on the rows both scored. Every
/// clustering that has an interval, functions and projects, must agree on the
/// sign; otherwise the order is not established. None when there is no
/// interval at all.
pub fn neighbour_order(s: &Summary, a: &str, b: &str) -> Option<Order> {
    let f = s.clustered.function.pair(a, b)?.mean_diff?;
    let p = s.clustered.project.pair(a, b).and_then(|o| o.mean_diff);
    let all = |pred: &dyn Fn(&Interval) -> bool| pred(&f) && p.as_ref().is_none_or(pred);
    Some(if all(&|i| i.hi < 0.0) {
        Order::Separated
    } else if all(&|i| i.lo > 0.0) {
        Order::Reversed
    } else {
        Order::Overlap
    })
}

/// The tools with a distance, in ranking order.
fn ranked<'a>(s: &'a Summary, order: &[&'a String]) -> Vec<&'a String> {
    order
        .iter()
        .copied()
        .filter(|t| s.distance.get(*t).is_some_and(|d| d.scored > 0))
        .collect()
}

/// The main table's column: this tool against the next one in the ranking.
pub fn next_cell(s: &Summary, order: &[&String], tool: &String) -> String {
    let r = ranked(s, order);
    let Some(i) = r.iter().position(|t| *t == tool) else {
        return "-".into();
    };
    let Some(next) = r.get(i + 1) else {
        return "-".into();
    };
    let Some(d) = s
        .clustered
        .function
        .pair(tool, next)
        .and_then(|o| o.mean_diff)
    else {
        return "-".into();
    };
    let verdict = match neighbour_order(s, tool, next) {
        Some(Order::Separated) => "separated",
        Some(Order::Reversed) => {
            "<span title=\"on the rows both tools scored the next tool is closer; this one ranks first on its own scored rows only\">reversed on common rows</span>"
        }
        _ => "<span title=\"the paired difference's interval contains 0\">not separated</span>",
    };
    format!(
        "{} {} <span class=mute>[{}, {}] vs {}</span>",
        verdict,
        sgn(d.est),
        sgn(d.lo),
        sgn(d.hi),
        esc(next)
    )
}

fn matrix(s: &Summary, tools: &[&String], project: bool, perfect: bool) -> String {
    let view = if project {
        &s.clustered.project
    } else {
        &s.clustered.function
    };
    let mut h = String::from("<table><tr><th></th>");
    for t in tools {
        let _ = write!(h, "<th>{}</th>", esc(t));
    }
    h += "</tr>";
    for a in tools {
        let _ = write!(h, "<tr><td>{}</td>", esc(a));
        for b in tools {
            if a == b {
                h += "<td class=mute>-</td>";
                continue;
            }
            let o = view.pair(a, b);
            let cell = if perfect {
                diff(o.and_then(|o| o.perfect_diff), 100.0)
            } else {
                diff(o.and_then(|o| o.mean_diff), 1.0)
            };
            let _ = write!(h, "<td>{cell}</td>");
        }
        h += "</tr>";
    }
    h + "</table>"
}

/// The uncertainty section: macro against micro averages, the adjacent
/// pairs in ranking order, and the full pairwise matrices.
pub fn render(s: &Summary, order: &[&String]) -> String {
    let c = &s.clustered;
    if c.resamples == 0 {
        return String::new();
    }
    let mut b = format!(
        "<h3 id=uncertainty>Uncertainty and clustering</h3><p class=mute>Rows are not independent: one source function \
appears once per architecture, compiler and level, and renamed copies of it in other projects are correlated with it. \
The intervals below resample <b>{} unique functions</b> (the unit that repeats across builds; with <code>--dedup</code> \
renamed copies are one function) or <b>{} projects</b> (two separate one-level bootstraps, not nested), {} times each with a fixed seed, and give the 2.5% and 97.5% percentiles. \
Every tool is resampled with the same draws, so a difference between two tools is a paired difference. \
<b>Micro</b> weighs every row equally. <b>Macro</b> weighs every function (or project) equally: the mean of the per-function \
(per-project) means, so a function with many builds counts once. Where the micro and the macro average differ, the large \
clusters differ from the small ones.</p>",
        num(c.function.clusters),
        num(c.project.clusters),
        num(c.resamples)
    );
    let r = ranked(s, order);
    let named = |o: Order| -> Vec<String> {
        r.windows(2)
            .filter(|w| neighbour_order(s, w[0], w[1]) == Some(o))
            .map(|w| format!("{} / {}", esc(w[0]), esc(w[1])))
            .collect()
    };
    let (overlapping, reversed) = (named(Order::Overlap), named(Order::Reversed));
    // no interval at all: no row both scored, or fewer than 2 clusters
    let untested: Vec<String> = r
        .windows(2)
        .filter(|w| neighbour_order(s, w[0], w[1]).is_none())
        .map(|w| format!("{} / {}", esc(w[0]), esc(w[1])))
        .collect();
    if r.len() > 1 {
        if overlapping.is_empty() && reversed.is_empty() && untested.is_empty() {
            b += "<p>Every pair of neighbouring tools in the ranking is separated: on the rows both scored, the first tool is closer \
to the source, and the interval of the paired difference of the mean distance lies below 0 when resampling functions and \
when resampling projects.</p>";
        }
        if !overlapping.is_empty() {
            let _ = write!(
                b,
                "<p><b>Ranking caveat.</b> Neighbouring tools whose paired difference does not exclude 0, so the data do not \
establish their order: {}.</p>",
                overlapping.join("; ")
            );
        }
        if !untested.is_empty() {
            let _ = write!(
                b,
                "<p><b>No interval.</b> Neighbouring tools with no common rows (no row both scored) or fewer than 2 \
clusters of them, so nothing establishes their order: {}.</p>",
                untested.join("; ")
            );
        }
        if !reversed.is_empty() {
            let _ = write!(
                b,
                "<p><b>Reversed on common rows.</b> The first tool of each pair ranks ahead by its mean over the rows it scored, \
but on the rows both tools scored the second is closer to the source, and the interval excludes 0: the first ranks ahead \
because it scores fewer or easier rows (see coverage). Pairs: {}.</p>",
                reversed.join("; ")
            );
        }
    }
    let undefined = c.function.undefined_replicates
        + c.project.undefined_replicates
        + c.breakdown_undefined_replicates;
    if undefined > 0 {
        let _ = write!(
            b,
            "<p class=mute>{} bootstrap replicates, over all intervals below, drew no row of a statistic's population (for example no row both tools scored) \
and are left out of that interval; <code>summary.json</code> has the counts per view.</p>",
            num(undefined)
        );
    }
    b += "<table><tr><th>tool</th><th>mean distance, micro</th><th>per-function macro</th><th>per-project macro</th>\
<th>perfect rate, micro</th><th>per-function macro</th><th>per-project macro</th></tr>";
    for t in &r {
        let f = c.function.tools.get(*t).cloned().unwrap_or_default();
        let p = c.project.tools.get(*t).cloned().unwrap_or_default();
        let _ = write!(
            b,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(t),
            ci(f.micro_mean),
            ci(f.macro_mean),
            ci(p.macro_mean),
            ci_pct(f.micro_perfect),
            ci_pct(f.macro_perfect),
            ci_pct(p.macro_perfect)
        );
    }
    b += "</table><p class=mute>Mean distance is over the rows the tool scored; the perfect rate is over all rows. \
Micro intervals resample functions; the per-function macro resamples functions, the per-project macro resamples projects.</p>";
    if r.len() > 1 {
        b += "<table><tr><th>neighbours</th><th>common scored rows</th>\
<th>&Delta; mean distance, functions</th><th>&Delta; mean distance, projects</th><th>&Delta; perfect rate (points), functions</th>\
<th>&Delta; perfect rate (points), projects</th><th>order</th></tr>";
        for w in r.windows(2) {
            let f = c.function.pair(w[0], w[1]);
            let p = c.project.pair(w[0], w[1]);
            let _ = write!(
                b,
                "<tr><td>{} vs {}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(w[0]),
                esc(w[1]),
                num(f.map_or(0, |o| o.common_scored)),
                diff(f.and_then(|o| o.mean_diff), 1.0),
                diff(p.and_then(|o| o.mean_diff), 1.0),
                diff(f.and_then(|o| o.perfect_diff), 100.0),
                diff(p.and_then(|o| o.perfect_diff), 100.0),
                match neighbour_order(s, w[0], w[1]) {
                    Some(Order::Separated) => "separated",
                    Some(Order::Reversed) => "reversed on common rows",
                    Some(Order::Overlap) => "not separated",
                    None => "-",
                }
            );
        }
        b += "</table><p class=mute>&Delta; = first tool minus second tool, with its 95% interval; bold when the interval excludes 0. \
A negative distance difference means the first tool is closer to the source. The distance difference is over the rows both \
tools scored.</p>";
        b += "<details><summary>Every pair of tools</summary>";
        let all: Vec<&String> = r;
        for (title, project, perfect) in [
            (
                "&Delta; mean distance, resampling functions (row tool minus column tool)",
                false,
                false,
            ),
            ("&Delta; mean distance, resampling projects", true, false),
            (
                "&Delta; perfect rate in points, resampling functions",
                false,
                true,
            ),
            (
                "&Delta; perfect rate in points, resampling projects",
                true,
                true,
            ),
        ] {
            let _ = write!(b, "<h4>{title}</h4>{}", matrix(s, &all, project, perfect));
        }
        b += "</details>";
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(project: &str, f: &str, config: &str, tool: &str, ged: Option<f64>) -> Row {
        serde_json::from_value(serde_json::json!({
            "project": project,
            "arch": "x86_64",
            "compiler": "gcc",
            "config": config,
            "binary": "b",
            "function": f,
            "tool": tool,
            "outcome": if ged.is_some() { "scored" } else { "no_output" },
            "ged": ged.map(|value| serde_json::json!({
                "value": value,
                "exact": true,
                "source_nodes": 8,
                "source_edges": 8,
            })),
            "source_graph": {
                "nodes": 8,
                "edges": 8,
            },
        }))
        .expect("valid test row")
    }

    /// (project, function, config, [distance per tool])
    fn table(rows: &[(&str, &str, &str, &[Option<f64>])], tools: &[&str]) -> Table {
        let mut t = Table::new();
        for (p, f, c, v) in rows {
            for (tool, g) in tools.iter().zip(*v) {
                let r = row(p, f, c, tool, *g);
                t.entry(r.key.clone())
                    .or_default()
                    .insert(r.tool.clone(), r);
            }
        }
        t
    }

    fn names(t: &[&str]) -> Vec<String> {
        t.iter().map(|s| s.to_string()).collect()
    }

    /// `n` functions with `builds` builds each; function i is perfect for tool
    /// "a" when i is even (else distance 8), and always at distance 4 for tool "b":
    /// both average 4.
    fn duplicated(n: usize, builds: usize) -> Table {
        let mut t = Table::new();
        for i in 0..n {
            for b in 0..builds {
                let a = if i % 2 == 0 { 0.0 } else { 8.0 };
                for (tool, g) in [("a", a), ("b", 4.0)] {
                    let r = row(
                        &format!("p{}", i % 5),
                        &format!("f{i}"),
                        &format!("O{b}"),
                        tool,
                        Some(g),
                    );
                    t.entry(r.key.clone())
                        .or_default()
                        .insert(r.tool.clone(), r);
                }
            }
        }
        t
    }

    #[test]
    fn same_seed_same_intervals_and_other_seed_differs() {
        let tools = names(&["a", "b"]);
        let t = duplicated(30, 3);
        let v = |seed| view(&t, &tools, Grouping::Function, 300, seed);
        assert_eq!(v(7), v(7));
        assert_ne!(v(7), v(8));
        // and the whole computation, breakdowns included
        assert_eq!(
            compute(&t, &tools, 100, SEED),
            compute(&t, &tools, 100, SEED)
        );
    }

    #[test]
    fn clustering_widens_the_interval_when_rows_are_duplicated() {
        let tools = names(&["a", "b"]);
        // 12 builds of each of 40 functions: the rows of a function are one fact
        let t = duplicated(40, 12);
        let width = |g| {
            let i = view(&t, &tools, g, 1000, 3).tools["a"]
                .micro_perfect
                .unwrap();
            i.hi - i.lo
        };
        let (rows, funcs) = (width(Grouping::Row), width(Grouping::Function));
        assert!(
            funcs > 2.0 * rows,
            "function-clustered width {funcs} should be well above the row-level {rows}"
        );
        // the estimate is the same either way
        let e = |g| {
            view(&t, &tools, g, 50, 3).tools["a"]
                .micro_perfect
                .unwrap()
                .est
        };
        assert_eq!(e(Grouping::Row), e(Grouping::Function));
    }

    #[test]
    fn identical_tools_have_a_difference_interval_containing_zero() {
        let tools = names(&["a", "b"]);
        let mut rows = Vec::new();
        for i in 0..20 {
            rows.push((format!("p{}", i % 4), format!("f{i}"), (i % 7) as f64));
        }
        let owned: Vec<(&str, &str, &str, Vec<Option<f64>>)> = rows
            .iter()
            .map(|(p, f, g)| (p.as_str(), f.as_str(), "O2", vec![Some(*g), Some(*g)]))
            .collect();
        let refs: Vec<(&str, &str, &str, &[Option<f64>])> = owned
            .iter()
            .map(|(p, f, c, v)| (*p, *f, *c, v.as_slice()))
            .collect();
        let v = view(
            &table(&refs, &["a", "b"]),
            &tools,
            Grouping::Function,
            400,
            1,
        );
        let p = v.pair("a", "b").unwrap();
        for i in [p.mean_diff.unwrap(), p.perfect_diff.unwrap()] {
            assert!(i.lo == 0.0 && i.hi == 0.0 && i.est == 0.0, "{i:?}");
            assert!(!i.excludes_zero());
        }
        // a real difference is told apart, in the right direction and both ways round
        let v = view(&duplicated(40, 2), &tools, Grouping::Function, 400, 1);
        let ab = v.pair("a", "b").unwrap().mean_diff.unwrap();
        let ba = v.pair("b", "a").unwrap().mean_diff.unwrap();
        assert!(ab.est == -ba.est && ab.lo == -ba.hi && ab.hi == -ba.lo);
        let perfect = v.pair("a", "b").unwrap().perfect_diff.unwrap();
        assert!(perfect.est > 0.0 && perfect.excludes_zero());
    }

    #[test]
    fn macro_average_differs_from_micro_when_cluster_sizes_differ() {
        let tools = names(&["a"]);
        // f1 has 10 builds at distance 10, f2 one build at distance 0, in two projects
        let mut rows: Vec<(&str, &str, String, Vec<Option<f64>>)> = (0..10)
            .map(|b| ("p1", "f1", format!("O{b}"), vec![Some(10.0)]))
            .collect();
        rows.push(("p2", "f2", "O0".into(), vec![Some(0.0)]));
        let refs: Vec<(&str, &str, &str, &[Option<f64>])> = rows
            .iter()
            .map(|(p, f, c, v)| (*p, *f, c.as_str(), v.as_slice()))
            .collect();
        let t = table(&refs, &["a"]);
        let f = &view(&t, &tools, Grouping::Function, 200, 1).tools["a"];
        let micro = f.micro_mean.unwrap().est;
        let mac = f.macro_mean.unwrap().est;
        assert!((micro - 100.0 / 11.0).abs() < 1e-12, "{micro}");
        assert_eq!(mac, 5.0);
        // perfect: 1 of 11 rows, but one of two functions
        assert!((f.micro_perfect.unwrap().est - 1.0 / 11.0).abs() < 1e-12);
        assert_eq!(f.macro_perfect.unwrap().est, 0.5);
        // projects here coincide with functions
        let p = &view(&t, &tools, Grouping::Project, 200, 1).tools["a"];
        assert_eq!(p.macro_mean.unwrap().est, 5.0);
    }

    #[test]
    fn estimates_match_the_summary_and_one_cluster_has_no_interval() {
        let t = duplicated(10, 2);
        let s = crate::report::summarize(&t, 100);
        let d = &s.distance["a"];
        let f = &s.clustered.function.tools["a"];
        assert_eq!(f.micro_mean.unwrap().est, d.mean);
        assert_eq!(f.micro_perfect.unwrap().est, s.overall["a"].perfect_rate);
        let one = duplicated(1, 3);
        assert!(
            view(&one, &names(&["a", "b"]), Grouping::Function, 50, 1).tools["a"]
                .micro_mean
                .is_none()
        );
    }

    #[test]
    fn breakdown_cells_carry_an_interval_and_the_report_says_when_tools_overlap() {
        let t = duplicated(40, 2);
        let s = crate::report::summarize(&t, 200);
        let i = s.clustered.breakdown["arch"]["x86_64"]["a"];
        assert_eq!(i.est, s.overall["a"].perfect_rate);
        assert!(i.lo < i.est && i.est < i.hi);
        let html = crate::report::render_index(&s, &crate::report::Meta::default());
        assert!(html.contains("Uncertainty and clustering"));
        assert!(
            html.contains("<span class=mute>["),
            "intervals in the breakdown"
        );
        // a is better on half the functions and worse on the other half
        // (mean 4 vs 4): the neighbours cannot be told apart
        assert_eq!(neighbour_order(&s, "a", "b"), Some(Order::Overlap));
        assert!(html.contains("Ranking caveat") && html.contains("a / b"));
        assert!(html.contains("not separated"));
    }

    #[test]
    fn a_clear_difference_is_reported_as_separated() {
        let rows: Vec<(String, String)> = (0..30)
            .map(|i| (format!("p{}", i % 3), format!("f{i}")))
            .collect();
        let v: Vec<Option<f64>> = vec![Some(1.0), Some(5.0)];
        let refs: Vec<(&str, &str, &str, &[Option<f64>])> = rows
            .iter()
            .map(|(p, f)| (p.as_str(), f.as_str(), "O2", v.as_slice()))
            .collect();
        let t = table(&refs, &["a", "b"]);
        let s = crate::report::summarize(&t, 200);
        // zero variance in the difference: the interval is a point away from 0
        assert_eq!(neighbour_order(&s, "a", "b"), Some(Order::Separated));
        let html = crate::report::render_index(&s, &crate::report::Meta::default());
        assert!(html.contains("Every pair of neighbouring tools in the ranking is separated"));
    }

    /// 40 functions in 3 projects. Tool "a" scores all of them; tool "b" only
    /// the 10 easy ones f0..f9. On those, a is 0 for f0..f4 and 1 for f5..f9
    /// and b is always a + 1, so b is worse on every common row, yet b's mean
    /// over what it scored (1.5) beats a's (15.125) and b ranks first.
    fn coverage_table() -> Table {
        let owned: Vec<(String, String, Vec<Option<f64>>)> = (0..40)
            .map(|i| {
                let v = if i < 5 {
                    vec![Some(0.0), Some(1.0)]
                } else if i < 10 {
                    vec![Some(1.0), Some(2.0)]
                } else {
                    vec![Some(20.0), None]
                };
                (format!("p{}", i % 3), format!("f{i}"), v)
            })
            .collect();
        let refs: Vec<(&str, &str, &str, &[Option<f64>])> = owned
            .iter()
            .map(|(p, f, v)| (p.as_str(), f.as_str(), "O2", v.as_slice()))
            .collect();
        table(&refs, &["a", "b"])
    }

    #[test]
    fn a_tool_ranked_first_by_scoring_fewer_rows_is_reversed_not_separated() {
        let s = crate::report::summarize(&coverage_table(), 300);
        assert!(s.distance["b"].mean < s.distance["a"].mean, "b ranks first");
        // only the 10 rows both scored; a row one tool scored is not a 0
        let f = s.clustered.function.pair("b", "a").unwrap();
        assert_eq!(f.common_scored, 10);
        let d = f.mean_diff.unwrap();
        assert_eq!((d.est, d.lo, d.hi), (1.0, 1.0, 1.0));
        // over all 40 rows: a perfect on 5, b on none
        let pd = f.perfect_diff.unwrap();
        assert_eq!(pd.est, -5.0 / 40.0);
        let ab = s
            .clustered
            .function
            .pair("a", "b")
            .unwrap()
            .perfect_diff
            .unwrap();
        assert_eq!(ab.est, 5.0 / 40.0);
        assert_eq!(neighbour_order(&s, "b", "a"), Some(Order::Reversed));
        let html = crate::report::render_index(&s, &crate::report::Meta::default());
        assert!(html.contains("reversed on common rows"));
        assert!(html.contains("Reversed on common rows."));
        assert!(!html.contains("is separated"));
        assert!(!html.contains(">separated<") && !html.contains("<td>separated</td>"));
    }

    /// Two neighbours that never scored the same row have no paired
    /// difference: the page must not call them separated.
    #[test]
    fn neighbours_without_common_rows_are_not_called_separated() {
        let owned: Vec<(String, String, Vec<Option<f64>>)> = (0..20)
            .map(|i| {
                let v = if i < 10 {
                    vec![Some(1.0), None]
                } else {
                    vec![None, Some(5.0)]
                };
                (format!("p{}", i % 3), format!("f{i}"), v)
            })
            .collect();
        let refs: Vec<(&str, &str, &str, &[Option<f64>])> = owned
            .iter()
            .map(|(p, f, v)| (p.as_str(), f.as_str(), "O2", v.as_slice()))
            .collect();
        let s = crate::report::summarize(&table(&refs, &["a", "b"]), 200);
        assert_eq!(neighbour_order(&s, "a", "b"), None);
        let html = crate::report::render_index(&s, &crate::report::Meta::default());
        assert!(!html.contains("is separated"));
        assert!(html.contains("No interval.") && html.contains("a / b"));
    }

    #[test]
    fn undefined_replicates_are_counted_and_reported() {
        // b scored only f0: replicates that draw only f1 have no common row
        let rows: Vec<(&str, &str, &str, Vec<Option<f64>>)> = vec![
            ("p0", "f0", "O2", vec![Some(1.0), Some(1.0)]),
            ("p1", "f1", "O2", vec![Some(2.0), None]),
        ];
        let refs: Vec<(&str, &str, &str, &[Option<f64>])> = rows
            .iter()
            .map(|(p, f, c, v)| (*p, *f, *c, v.as_slice()))
            .collect();
        let s = crate::report::summarize(&table(&refs, &["a", "b"]), 400);
        assert!(s.clustered.function.undefined_replicates > 0);
        let html = crate::report::render_index(&s, &crate::report::Meta::default());
        assert!(html.contains("bootstrap replicates"));
        // a fully defined table reports none
        let s = crate::report::summarize(&duplicated(20, 2), 100);
        assert_eq!(s.clustered.function.undefined_replicates, 0);
        assert_eq!(s.clustered.breakdown_undefined_replicates, 0);
    }
}
