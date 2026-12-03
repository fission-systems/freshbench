//! Static results site: `index.html`, one `gaps-<tool>.html` per tool, and the
//! same numbers as `summary.json`. Generated from result rows only; no number is
//! written by hand. Output is deterministic: no timestamps, sorted keys, fixed
//! float formatting.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::bands;
use crate::headroom::{self, Headroom};
use crate::rows::{Outcome, Table};

/// Provenance shown on every page (from `--meta`): corpus revision, pins, notes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Meta {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub corpus: String,
    #[serde(default)]
    pub pins: BTreeMap<String, String>,
    #[serde(default)]
    pub notes: Vec<String>,
    /// The language of the table's rows. Shown only for a language other than
    /// C (the headline table), and written to `summary.json` only then.
    #[serde(default, skip_serializing_if = "crate::language::Language::is_c")]
    pub language: crate::language::Language,
}

/// Results that come from other tracks, shown on the same page.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Extras {
    /// function boundaries (`freshbench boundaries` rows)
    pub boundaries: Option<crate::boundaries::Summary>,
    /// what each tool cost (`timing.jsonl`, boundary rows)
    pub speed: Option<crate::speed::Summary>,
    /// the corpus publishes no recompile column (its `corpus.json` says
    /// `"recompile": false`, owner decision M2-D20): the columns are left out
    /// of the page, not shown empty
    #[serde(skip)]
    pub no_recompile: bool,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Cell {
    pub rows: u64,
    pub perfect: u64,
}

impl Cell {
    pub fn rate(&self) -> f64 {
        if self.rows == 0 {
            0.0
        } else {
            self.perfect as f64 / self.rows as f64
        }
    }
}

/// One kind of text the source prints (`recovery`), summed over the table.
/// `truth` counts every row whose source function exists, a row the tool has
/// no result or no score for included; `output` and `matched` come from
/// scored rows. `recall` = matched / truth, `precision` = matched / output.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct RecoveryRate {
    pub truth: u64,
    pub output: u64,
    pub matched: u64,
    pub recall: Option<f64>,
    pub precision: Option<f64>,
}

impl RecoveryRate {
    fn add(&mut self, r: &crate::recovery::Recovery) {
        self.truth += u64::from(r.truth);
        self.output += u64::from(r.output);
        self.matched += u64::from(r.matched);
    }

    fn finish(&mut self) {
        self.recall = (self.truth > 0).then(|| self.matched as f64 / self.truth as f64);
        self.precision = (self.output > 0).then(|| self.matched as f64 / self.output as f64);
    }
}

/// The kinds of `recovery::TextScore`, in report order.
pub const RECOVERY_KINDS: [&str; 5] = ["constants", "strings", "calls", "call_args", "members"];

fn recovery_parts(t: &crate::recovery::TextScore) -> [&crate::recovery::Recovery; 5] {
    [&t.constants, &t.strings, &t.calls, &t.call_args, &t.members]
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ToolSummary {
    /// every row of the table (the union of all tools' rows): rows a tool has
    /// no result for count as `missing`, so a run that failed on a hard project
    /// does not shrink that tool's denominator
    pub rows: u64,
    /// rows of the table this tool has no row for (artifact or job missing)
    pub missing: u64,
    /// no-output rows by `Row::failure`
    pub failures: BTreeMap<String, u64>,
    /// scored rows whose output needed tree-sitter error recovery, and how many
    /// of the perfect ones did
    pub parse_recovered: u64,
    pub perfect_parse_recovered: u64,
    /// scored rows whose Joern CFG rust-joern built after an error inside the
    /// function (`joern_parse_recovered`), and how many of the Joern-perfect
    /// ones did
    pub joern_parse_recovered: u64,
    pub joern_perfect_parse_recovered: u64,
    /// perfect / scored: the rate on functions the tool printed
    pub perfect_rate_of_scored: f64,
    pub scored: u64,
    pub perfect: u64,
    pub no_output: u64,
    pub unscored: u64,
    pub abstain: u64,
    pub upper_bound_only: u64,
    pub perfect_rate: f64,
    pub perfect_rate_ci95: (f64, f64),
    /// GED 0 on Joern-compatible CFGs
    pub joern_perfect: u64,
    /// types perfect (`types::compare_evidence`): arity, every parameter class
    /// and every stack-slot local class right; the return class is not part of it
    pub types_perfect: u64,
    /// rows with type ground truth
    pub types_rows: u64,
    /// local variable classes matched / DWARF locals with a location
    pub locals_coverage: Option<f64>,
    /// perfect on at least one metric family
    pub union_perfect: u64,
    /// Union over the `branching_rows` only (owner decision 2026-12-03, option
    /// B): a source without control flow matches any output without control
    /// flow, so this is Union without those rows. The headline Union is
    /// unchanged.
    pub branching_union_perfect: u64,
    pub branching_union_rate: f64,
    /// rows whose source function has control flow (not `straight-line`),
    /// and the perfect ones among them
    pub branching_rows: u64,
    pub branching_perfect: u64,
    pub branching_perfect_rate: f64,
    /// GED 0 without tree-sitter error recovery inside the function
    pub strict_perfect: u64,
    /// GED 0 on both CFG families
    pub cfg_agreement: u64,
    /// outputs not scored because no line maps to an instruction of the function
    pub no_line_mappings: u64,
    /// output lines with a valid instruction address, and all non-blank lines
    pub mapped_lines: u64,
    pub code_lines: u64,
    /// recompiled to the same instructions (byte match, auxiliary)
    pub recompile_exact: u64,
    /// rows a recompilation was attempted on, and how many compiled
    pub recompile_rows: u64,
    pub recompile_compiles: u64,
    /// perfect on every metric that applies to the row
    pub intersection_perfect: u64,
    /// metric -> status -> rows, over the tool's rows (`rows::Statuses`)
    pub status_counts: BTreeMap<String, BTreeMap<String, u64>>,
    pub median_normalized_ged: Option<f64>,
    /// total GED on the rows every tool scored
    pub ged_on_common_rows: f64,
    /// constants, strings, imported calls (and their argument counts) and
    /// member accesses the output kept, by kind (`RECOVERY_KINDS`)
    pub recovery: BTreeMap<String, RecoveryRate>,
    /// of `types_rows`: as many parameters as DWARF, and every parameter class right
    pub arity_right: u64,
    pub params_right_all: u64,
    /// of `types_rows` whose DWARF gives a return type, and the right ones
    pub return_rows: u64,
    pub return_right: u64,
}

/// GED distance from the source and coverage, two ranked axes (#78).
/// The distance is over the rows the tool scored only: charging a failed row
/// the size of its source graph (nodes + edges) made failing score better
/// than an output larger than the source, on 8-15% of every tool's scored
/// rows. Coverage is the share of rows with a score, so a tool that emits
/// only easy functions shows it there, and the distance over the rows every
/// tool scored (`common_*`) compares all tools on the same functions. Rows
/// whose source graph no tool reported are left out for every tool.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Distance {
    /// rows with a known source graph (the coverage denominator)
    pub rows: u64,
    /// rows the tool scored: the distance's denominator
    pub scored: u64,
    /// rows without a score (no output, unparsable, no result at all)
    pub unscored: u64,
    /// scored / rows
    pub coverage: f64,
    pub mean: f64,
    pub mean_lower_bound: f64,
    pub median: f64,
    pub median_lower_bound: f64,
    /// scored rows at distance 0
    pub at_zero: u64,
    /// the same over rows whose source has control flow
    pub branching_rows: u64,
    pub branching_scored: u64,
    pub branching_coverage: f64,
    pub branching_mean: f64,
    pub branching_mean_lower_bound: f64,
    pub branching_median: f64,
    pub branching_median_lower_bound: f64,
    pub branching_at_zero: u64,
    /// the distance over the rows every tool of the table scored
    /// (`Summary::common_rows` of them)
    pub common_mean: f64,
    pub common_mean_lower_bound: f64,
    pub common_median: f64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Summary {
    /// tool -> GED distance (FreshBench CFG)
    pub distance: BTreeMap<String, Distance>,
    /// rows no tool scored, so their source size is unknown (out of `distance`)
    pub distance_unmeasured: u64,
    pub tools: Vec<String>,
    pub rows: u64,
    /// rows every tool scored: the population of `Distance::common_*` and of
    /// `ToolSummary::ged_on_common_rows`
    pub common_rows: u64,
    pub overall: BTreeMap<String, ToolSummary>,
    /// metric -> tool -> rows whose status is `not_measured` or
    /// `infrastructure_error`: the metric is partial for that tool. Only
    /// partial metrics appear; recompilation only when the table has recompile
    /// results (otherwise it is not part of the evaluation).
    pub partial_metrics: BTreeMap<String, BTreeMap<String, u64>>,
    /// dimension -> value -> tool -> cell
    pub by: BTreeMap<String, BTreeMap<String, BTreeMap<String, Cell>>>,
    /// bootstrap intervals clustered by function and project (`intervals`)
    pub clustered: crate::intervals::Clustered,
}

#[derive(Default, Clone, Copy)]
struct Pair(u64, u64);

impl std::ops::AddAssign<(u64, u64)> for Pair {
    fn add_assign(&mut self, (a, b): (u64, u64)) {
        self.0 += a;
        self.1 += b;
    }
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// Per-row distances of one tool: (upper, lower bound) for every scored row.
#[derive(Default)]
struct Scores {
    all: Vec<(f64, f64)>,
    branching: Vec<(f64, f64)>,
    common: Vec<(f64, f64)>,
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

/// (mean, mean lower bound, median, median lower bound) of `v`.
fn spread(v: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    let (mut up, mut lo): (Vec<f64>, Vec<f64>) = v.iter().copied().unzip();
    (mean(&up), mean(&lo), median(&mut up), median(&mut lo))
}

/// Fill `out` with every tool's distance and coverage; returns the rows left
/// out. The common-row distance is over `Summary::common_rows`, which counts
/// only rows with a known source graph, like this function.
fn distances(table: &Table, tools: &[String], out: &mut BTreeMap<String, Distance>) -> u64 {
    let mut scores: BTreeMap<&str, Scores> = BTreeMap::new();
    let mut unmeasured = 0;
    for (key, per) in table {
        // the denominator comes from the ground truth every row carries (or
        // the truth artifact), never from whichever tool happened to be scored
        let Some(n) = crate::rows::source_graph_for(key, per).map(|g| g.nodes) else {
            unmeasured += 1;
            continue;
        };
        let branching = bands::band(Some(n)) != bands::STRAIGHT_LINE;
        let got: Vec<Option<(f64, f64)>> = tools
            .iter()
            .map(|t| {
                let r = per.get(t)?;
                let v = r.scored_ged()?;
                let lo = r.ged.as_ref().map_or(0.0, |g| {
                    if g.exact {
                        v
                    } else {
                        g.lower_bound.unwrap_or(0.0).clamp(0.0, v)
                    }
                });
                Some((v, lo))
            })
            .collect();
        let everyone = got.iter().all(Option::is_some);
        for (t, g) in tools.iter().zip(&got) {
            let o = out.entry(t.clone()).or_default();
            o.rows += 1;
            o.branching_rows += u64::from(branching);
            let Some(g) = *g else {
                o.unscored += 1;
                continue;
            };
            o.scored += 1;
            o.at_zero += u64::from(g.0 == 0.0);
            let sc = scores.entry(t.as_str()).or_default();
            sc.all.push(g);
            if branching {
                o.branching_scored += 1;
                o.branching_at_zero += u64::from(g.0 == 0.0);
                sc.branching.push(g);
            }
            if everyone {
                sc.common.push(g);
            }
        }
    }
    for (t, o) in out.iter_mut() {
        let sc = scores.remove(t.as_str()).unwrap_or_default();
        (o.mean, o.mean_lower_bound, o.median, o.median_lower_bound) = spread(&sc.all);
        (
            o.branching_mean,
            o.branching_mean_lower_bound,
            o.branching_median,
            o.branching_median_lower_bound,
        ) = spread(&sc.branching);
        (o.common_mean, o.common_mean_lower_bound, o.common_median, _) = spread(&sc.common);
        o.coverage = o.scored as f64 / o.rows.max(1) as f64;
        o.branching_coverage = o.branching_scored as f64 / o.branching_rows.max(1) as f64;
    }
    unmeasured
}

/// Complete a table with the corpus's targets no tool has a row for (each
/// tool's `missing`), except compiler clones (`rows::load_table_and_clones`),
/// which are in no denominator. Returns how many were added.
pub fn add_corpus_targets(
    table: &mut Table,
    targets: &[crate::dataset::Target],
    clones: &std::collections::BTreeSet<crate::rows::RowKey>,
) -> usize {
    let before = table.len();
    for t in targets {
        if !clones.contains(&t.key) {
            table.entry(t.key.clone()).or_default();
        }
    }
    table.len() - before
}

pub fn summarize(table: &Table, resamples: usize) -> Summary {
    let mut s = Summary::default();
    let mut tools: Vec<String> = table.values().flat_map(|p| p.keys().cloned()).collect();
    tools.sort();
    tools.dedup();
    let mut norm: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut locals: BTreeMap<String, Pair> = BTreeMap::new();
    let mut per_project: BTreeMap<String, BTreeMap<String, (u64, u64)>> = BTreeMap::new();
    s.rows = table.len() as u64;
    // recompilation is part of this evaluation when any row has a result; a
    // row without one is then not measured, never a pass
    let recompile_measured = table
        .values()
        .any(|per| per.values().any(|r| r.recompile.is_some()));
    for (key, per) in table {
        // scored by every tool, on a row whose source graph is known: the
        // same population as `Distance::common_*` (a row from an older
        // scorer can be scored without carrying its source graph)
        let common = crate::rows::source_graph_for(key, per).is_some()
            && tools
                .iter()
                .all(|t| per.get(t).and_then(|r| r.scored_ged()).is_some());
        if common {
            s.common_rows += 1;
        }
        let band = crate::rows::source_graph_for(key, per)
            .map(|g| bands::band(Some(g.nodes)))
            .unwrap_or(bands::UNKNOWN);
        let branching = band != bands::STRAIGHT_LINE;
        let text_truth = crate::rows::text_truth_for(key, per);
        for tool in &tools {
            let o = s.overall.entry(tool.clone()).or_default();
            o.rows += 1;
            o.branching_rows += u64::from(branching);
            // what the source prints counts for a tool whatever it did; a row
            // it has no result for is charged the source's counts
            if let Some(t) = per.get(tool).and_then(|r| r.text).or(text_truth) {
                for (k, part) in RECOVERY_KINDS.iter().zip(recovery_parts(&t)) {
                    o.recovery.entry(k.to_string()).or_default().add(part);
                }
            }
            let Some(r) = per.get(tool) else {
                o.missing += 1;
                per_project
                    .entry(tool.clone())
                    .or_default()
                    .entry(key.project.clone())
                    .or_default()
                    .1 += 1;
                for (dim, val) in [
                    ("arch", key.arch.as_str()),
                    ("compiler", key.compiler.as_str()),
                    ("config", key.config.as_str()),
                    ("band", band),
                ] {
                    s.by.entry(dim.to_string())
                        .or_default()
                        .entry(val.to_string())
                        .or_default()
                        .entry(tool.clone())
                        .or_default()
                        .rows += 1;
                }
                continue;
            };
            if let Some(f) = &r.failure {
                *o.failures.entry(f.clone()).or_default() += 1;
            }
            let recovered = r.outcome == Outcome::Scored
                && r.tags.iter().any(|t| t == crate::dataset::PARSE_RECOVERED);
            o.parse_recovered += u64::from(recovered);
            match r.outcome {
                Outcome::NoOutput => o.no_output += 1,
                Outcome::Unscored => o.unscored += 1,
                Outcome::Abstain => o.abstain += 1,
                Outcome::Scored => o.scored += 1,
            }
            let perfect = r.status().ged.is_pass();
            o.perfect += u64::from(perfect);
            o.branching_perfect += u64::from(perfect && branching);
            o.perfect_parse_recovered += u64::from(perfect && recovered);
            let st = r.status();
            for (metric, status) in st.all() {
                *o.status_counts
                    .entry(metric.to_string())
                    .or_default()
                    .entry(status.as_str().to_string())
                    .or_default() += 1;
            }
            o.joern_perfect += u64::from(st.joern_ged.is_pass());
            let joern_recovered = r.outcome == Outcome::Scored
                && r.tags
                    .iter()
                    .any(|t| t == crate::dataset::JOERN_PARSE_RECOVERED);
            o.joern_parse_recovered += u64::from(joern_recovered);
            o.joern_perfect_parse_recovered += u64::from(joern_recovered && st.joern_ged.is_pass());
            o.union_perfect += u64::from(r.union_perfect());
            o.branching_union_perfect += u64::from(branching && r.union_perfect());
            o.strict_perfect += u64::from(r.strict_perfect());
            o.cfg_agreement += u64::from(r.cfg_agreement());
            o.no_line_mappings +=
                u64::from(r.tags.iter().any(|t| t == crate::dataset::NO_LINE_MAPPINGS));
            if let Some(e) = &r.evidence {
                o.mapped_lines += u64::from(e.mapped_lines);
                o.code_lines += u64::from(e.code_lines);
            }
            if let Some(rc) = &r.recompile {
                o.recompile_rows += 1;
                o.recompile_compiles += u64::from(rc.compiles);
                o.recompile_exact += u64::from(rc.exact);
            }
            o.intersection_perfect += u64::from(r.intersection_perfect_in(recompile_measured));
            if let Some(t) = &r.types {
                o.types_rows += 1;
                o.types_perfect += u64::from(r.types_perfect());
                let arity = t.params_output == t.params_truth;
                o.arity_right += u64::from(arity);
                o.params_right_all += u64::from(arity && t.params_right == t.params_truth);
                if t.return_truth {
                    o.return_rows += 1;
                    o.return_right += u64::from(t.return_right);
                }
                *locals.entry(tool.clone()).or_default() +=
                    (u64::from(t.locals_matched), u64::from(t.locals_truth));
            }
            if let Some(g) = &r.ged {
                if r.outcome == Outcome::Scored && !g.exact {
                    o.upper_bound_only += 1;
                }
                if let Some(n) =
                    bands::normalized_ged(r.scored_ged(), g.source_nodes, g.source_edges)
                {
                    norm.entry(tool.clone()).or_default().push(n);
                }
            }
            if common {
                o.ged_on_common_rows += r.scored_ged().unwrap_or(0.0);
            }
            let pp = per_project
                .entry(tool.clone())
                .or_default()
                .entry(key.project.clone())
                .or_default();
            pp.0 += u64::from(perfect);
            pp.1 += 1;
            for (dim, val) in [
                ("arch", key.arch.as_str()),
                ("compiler", key.compiler.as_str()),
                ("config", key.config.as_str()),
                ("band", band),
            ] {
                let c =
                    s.by.entry(dim.to_string())
                        .or_default()
                        .entry(val.to_string())
                        .or_default()
                        .entry(tool.clone())
                        .or_default();
                c.rows += 1;
                c.perfect += u64::from(perfect);
            }
        }
    }
    s.distance_unmeasured = distances(table, &tools, &mut s.distance);
    for (tool, o) in &s.overall {
        for (metric, by_status) in &o.status_counts {
            if metric == "recompile" && !recompile_measured {
                continue;
            }
            let n: u64 = by_status
                .iter()
                .filter(|(st, _)| *st == "not_measured" || *st == "infrastructure_error")
                .map(|(_, n)| n)
                .sum();
            if n > 0 {
                s.partial_metrics
                    .entry(metric.clone())
                    .or_default()
                    .insert(tool.clone(), n);
            }
        }
    }
    for (tool, o) in s.overall.iter_mut() {
        o.perfect_rate = if o.rows > 0 {
            o.perfect as f64 / o.rows as f64
        } else {
            0.0
        };
        o.branching_perfect_rate = if o.branching_rows > 0 {
            o.branching_perfect as f64 / o.branching_rows as f64
        } else {
            0.0
        };
        o.branching_union_rate = if o.branching_rows > 0 {
            o.branching_union_perfect as f64 / o.branching_rows as f64
        } else {
            0.0
        };
        o.perfect_rate_of_scored = if o.scored > 0 {
            o.perfect as f64 / o.scored as f64
        } else {
            0.0
        };
        let (_, lo, hi) = headroom::bootstrap_rate(&per_project[tool], resamples, 0);
        o.perfect_rate_ci95 = (lo, hi);
        if let Some(Pair(m, t)) = locals.get(tool) {
            o.locals_coverage = (*t > 0).then(|| *m as f64 / *t as f64);
        }
        if let Some(v) = norm.get_mut(tool) {
            v.sort_by(f64::total_cmp);
            o.median_normalized_ged = v.get(v.len() / 2).copied();
        }
        for r in o.recovery.values_mut() {
            r.finish();
        }
    }
    s.clustered = crate::intervals::compute(table, &tools, resamples, crate::intervals::SEED);
    s.tools = tools;
    s
}

/// The matched track: only functions present in every build of the table,
/// so a difference between compilers, levels or architectures is not a
/// difference in which functions were measured.
pub fn matched(table: &Table) -> Table {
    use std::collections::{BTreeSet, HashMap};
    type Build<'a> = (&'a str, &'a str, &'a str);
    let builds: BTreeSet<Build> = table
        .keys()
        .map(|k| (k.arch.as_str(), k.compiler.as_str(), k.config.as_str()))
        .collect();
    let mut seen: HashMap<(String, String, String), BTreeSet<Build>> = HashMap::new();
    for (k, per) in table {
        if let Some(r) = per.values().next() {
            seen.entry(r.identity()).or_default().insert((
                k.arch.as_str(),
                k.compiler.as_str(),
                k.config.as_str(),
            ));
        }
    }
    table
        .iter()
        .filter(|(_, per)| {
            per.values()
                .next()
                .is_some_and(|r| seen[&r.identity()].len() == builds.len())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// Drop the rows of functions that `freshbench duplicates` found to be copies
/// (every member of a clone group but the first, at `level`). Each report
/// covers one architecture (or all, when it names none); a row of an
/// architecture no report covers is an error, not silently kept.
pub fn dedup(
    table: &Table,
    reports: &[crate::clones::Report],
    level: crate::clones::Level,
) -> anyhow::Result<Table> {
    use std::collections::{BTreeMap, HashSet};
    type Id = (String, String, String);
    let mut drop: BTreeMap<Option<&str>, HashSet<Id>> = BTreeMap::new();
    for report in reports {
        let l = report
            .levels
            .iter()
            .find(|l| l.level == level)
            .ok_or_else(|| anyhow::anyhow!("no {level:?} level in the duplicates report"))?;
        anyhow::ensure!(
            l.top.len() == l.groups,
            "the duplicates report lists {} of {} groups; rerun it with --top 1000000",
            l.top.len(),
            l.groups
        );
        let set = drop.entry(report.arch.as_deref()).or_default();
        for f in l.top.iter().flat_map(|g| g.members.iter().skip(1)) {
            set.insert((f.project.clone(), f.source.clone(), f.name.clone()));
        }
    }
    let mut out = Table::new();
    for (k, per) in table {
        let set = drop
            .get(&Some(k.arch.as_str()))
            .or_else(|| drop.get(&None))
            .ok_or_else(|| anyhow::anyhow!("no duplicates report covers {}", k.arch))?;
        if per
            .values()
            .next()
            .is_none_or(|r| !set.contains(&r.identity()))
        {
            out.insert(k.clone(), per.clone());
        }
    }
    Ok(out)
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn pct(x: f64) -> String {
    format!("{:.1}%", 100.0 * x)
}

pub fn num(x: u64) -> String {
    let s = x.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

const CSS: &str = include_str!("report.css");
const THEME_JS: &str = include_str!("report-theme.js");

fn page(title: &str, meta: &Meta, body: &str) -> String {
    let mut pins = String::new();
    for (k, v) in &meta.pins {
        let _ = write!(
            pins,
            "<tr><td>{}</td><td class=ex><code>{}</code></td></tr>",
            esc(k),
            esc(v)
        );
    }
    let notes: String = meta
        .notes
        .iter()
        .map(|n| format!("<li>{}</li>", esc(n)))
        .collect();
    format!(
        "<!doctype html>\n<html lang=en><head><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>{t}</title><style>{CSS}</style></head><body>\n\
<header class=topbar><div class=shell><a class=brand href=\"index.html\"><span class=brand-mark aria-hidden=true>[f]</span>freshbench</a>\
<nav aria-label=\"Primary\"><a href=\"index.html\">Leaderboard</a><a href=\"#provenance\">Provenance</a><a href=\"#methodology\">Methodology</a></nav>\
<div class=end><a href=\"https://github.com/fission-systems/freshbench\">GitHub</a><button type=button class=theme-toggle data-theme-toggle hidden>Theme</button></div></div></header>\n\
<main class=shell><p class=eyebrow>Research benchmark / evaluation results</p><h1>{t}</h1><p class=sub>{corpus}</p>{lang_note}\n\
<!-- publication-nav -->\n\
<details class=note id=methodology><summary>What this measures</summary><p> Main: the control-flow graph edit distance (GED) between each decompiled function and its source, \
over the functions a tool scored, next to its coverage (the share of functions it scored), both graphs built by FreshBench's one CFG builder (<code>&amp;&amp;</code>, <code>||</code> and <code>?:</code> are control flow), \
and whether a tool finds the functions of a stripped binary by itself (function boundaries). \
Auxiliary: perfect rates on FreshBench's CFG, on Joern's CFG (vendored rust-joern, same GED engine), on types \
(perfect = arity, every parameter class and every stack-slot local class right against DWARF, from the tool's own evidence; the return class is a signature part, not part of it; locals coverage = local classes matched / DWARF locals with a location) and on recompilation \
(byte match: the output, compiled as printed with the binary's own compiler, gives the original instructions). \
<b>Union</b> = perfect on at least one of those (one is enough, so a right signature with a wrong body counts); <b>Intersection</b> = perfect on \
every one that applies (types where DWARF gives a parameter or stack local to check, recompilation when it was run; a tool that reports no evidence is not perfect there); <b>both CFGs</b> = GED 0 on both graph families; <b>strict</b> = GED 0 from output that parsed without error recovery. \
A source without control flow matches any output without control flow, an empty body included, so <b>with control flow</b> columns leave those rows out. \
Recovery: the constants, strings, calls to imported functions (with their argument counts) and member accesses of the source that the output also \
prints, counted on both sides with the same parser; a GED of 0 says nothing about them. \
Only maintained decompilers are shown, and no LLM-based ones (the corpus is public). <b>It does not measure correctness</b>: a function can \
print a wrong constant or argument and still score perfect on the CFG (Recovery shows some of that, not all). Compare tools on the same rows; do not read a score as proof that output is right or wrong.</p></details>\n\
{body}\n<h2 id=provenance>Provenance</h2><div class=table-scroll tabindex=0 role=region aria-label=\"Provenance table\"><table>{pins}</table></div><ul>{notes}</ul>\n\
<footer>Generated by <code>freshbench report</code> from result rows. Metric families follow \
<a href=\"https://github.com/Noelo-Lab/decbench\">DecBench</a> (Noelo-Lab); FreshBench uses no DecBench code, so these are not DecBench scores. \
<a href=\"https://github.com/fission-systems/freshbench\">Source and method</a>.</footer>\n</main><script>{THEME_JS}</script></body></html>\n",
        body = body.replace("<table>", "<div class=table-scroll tabindex=0 role=region aria-label=\"Metric table\"><table>").replace("</table>", "</table></div>"),
        t = esc(title),
        corpus = esc(&meta.corpus),
        lang_note = lang_note(meta.language),
    )
}

/// What a table of a language other than C says about itself: its reference
/// graph is that language's own, so its numbers are read within the table and
/// never against another language's (empty for C: the headline table's page
/// is unchanged).
fn lang_note(l: crate::language::Language) -> String {
    if l.is_c() {
        return String::new();
    }
    format!(
        "<p class=sub>Language: <code>{}</code>. The reference graph is defined for this language; \
compare tools on the rows of this table, not with another language's.</p>",
        esc(l.as_str())
    )
}

/// A self-contained page for a section next to the leaderboard (the sample
/// set): the site's theme and chrome, a nav that leads back to the official
/// leaderboard one level up, and no leaderboard content. `body` is trusted
/// HTML built by the caller from escaped values.
pub fn section_page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=en><head><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>{t}</title><style>{CSS}</style></head><body>\n\
<header class=topbar><div class=shell><a class=brand href=\"../index.html\"><span class=brand-mark aria-hidden=true>[f]</span>freshbench</a>\
<nav aria-label=\"Primary\"><a href=\"../index.html\">Leaderboard</a><a href=\"index.html\" aria-current=page>Sample set (not a ranking)</a></nav>\
<div class=end><a href=\"https://github.com/fission-systems/freshbench\">GitHub</a><button type=button class=theme-toggle data-theme-toggle hidden>Theme</button></div></div></header>\n\
<main class=shell>{body}\n\
<footer>Generated by <code>freshbench sample site</code> from sample-set result rows. \
<a href=\"https://github.com/fission-systems/freshbench\">Source and method</a>.</footer>\n</main><script>{THEME_JS}</script></body></html>\n",
        t = esc(title),
        body = body.replace("<table>", "<div class=table-scroll tabindex=0 role=region aria-label=\"Metric table\"><table>").replace("</table>", "</table></div>"),
    )
}

fn dim_table(s: &Summary, dim: &str, order: &[&str]) -> String {
    let Some(m) = s.by.get(dim) else {
        return String::new();
    };
    let mut vals: Vec<&String> = m.keys().collect();
    vals.sort_by_key(|v| {
        (
            order.iter().position(|o| o == v).unwrap_or(usize::MAX),
            (*v).clone(),
        )
    });
    let mut h = String::from("<table><tr><th></th>");
    for t in &s.tools {
        let _ = write!(h, "<th>{}</th>", esc(t));
    }
    h += "<th>rows</th></tr>";
    for v in vals {
        let _ = write!(h, "<tr><td>{}</td>", esc(v));
        let mut rows = 0;
        for t in &s.tools {
            match m[v].get(t) {
                Some(c) => {
                    rows = rows.max(c.rows);
                    let range = s
                        .clustered
                        .breakdown
                        .get(dim)
                        .and_then(|d| d.get(v))
                        .and_then(|d| d.get(t))
                        .map(|i| {
                            format!(
                                " <span class=mute>[{:.1}–{:.1}]</span>",
                                100.0 * i.lo,
                                100.0 * i.hi
                            )
                        })
                        .unwrap_or_default();
                    let _ = write!(h, "<td>{}{range}</td>", pct(c.rate()));
                }
                None => h += "<td class=mute>-</td>",
            }
        }
        let _ = write!(h, "<td class=mute>{}</td></tr>", num(rows));
    }
    h + "</table>"
}

/// Tools by mean distance, best first; a tool that scored nothing last.
pub fn distance_order(s: &Summary) -> Vec<&String> {
    let mut order: Vec<&String> = s.tools.iter().collect();
    order.sort_by(|a, b| {
        let d = |t: &String| {
            s.distance
                .get(t)
                .filter(|d| d.scored > 0)
                .map_or(f64::MAX, |d| d.mean)
        };
        d(a).total_cmp(&d(b)).then(a.cmp(b))
    });
    order
}

fn f1(x: Option<&crate::boundaries::Rates>) -> String {
    x.map(|r| format!("{:.3}", r.start_f1))
        .unwrap_or_else(|| "-".into())
}

/// A tool's rank by GED distance as measured over the rows it scored: the
/// mean upper bound, the distance of the best edit script found under the
/// same search budget for every tool (lower is better; equal means share a
/// rank). `true` when its lower-to-upper bound range overlaps another tool's
/// of the next better or next worse rank: the true distances could order
/// those two the other way. A tool that scored nothing has no rank.
pub fn distance_ranks(s: &Summary) -> BTreeMap<String, (usize, bool)> {
    let ranked: BTreeMap<&String, &Distance> =
        s.distance.iter().filter(|(_, d)| d.scored > 0).collect();
    let means: Vec<(String, f64)> = ranked
        .iter()
        .map(|(t, d)| ((*t).clone(), -d.mean))
        .collect();
    let ranks = value_ranks(&means);
    ranked
        .iter()
        .map(|(&t, &d)| {
            let k = ranks[t].0;
            let overlaps = ranked.iter().any(|(&u, &e)| {
                let j = ranks[u].0;
                u != t
                    && (j + 1 == k || k + 1 == j || j == k)
                    && e.mean_lower_bound <= d.mean
                    && d.mean_lower_bound <= e.mean
            });
            (t.clone(), (k, overlaps))
        })
        .collect()
}

/// A tool's rank by coverage, the share of rows it scored (higher is better,
/// equal to 0.1 percentage point shares a rank).
pub fn coverage_ranks(s: &Summary) -> BTreeMap<String, (usize, bool)> {
    let v: Vec<(String, f64)> = s
        .distance
        .iter()
        .map(|(t, d)| (t.clone(), (d.coverage * 1000.0).round()))
        .collect();
    value_ranks(&v)
}

/// Ranks of point values (higher is better), equal values sharing a rank.
fn value_ranks(v: &[(String, f64)]) -> BTreeMap<String, (usize, bool)> {
    v.iter()
        .map(|(t, x)| {
            let k = v.iter().filter(|(_, y)| y > x).count() + 1;
            let shared = v.iter().any(|(u, y)| u != t && y == x);
            (t.clone(), (k, shared))
        })
        .collect()
}

fn rank_text(r: Option<&(usize, bool)>) -> String {
    match r {
        Some((k, true)) => format!("{k}="),
        Some((k, false)) => k.to_string(),
        None => "-".into(),
    }
}

/// Function boundaries for every tool that took part, boundary-only tools
/// included, ranked by start F1 without unwind tables (with them, the
/// tables hand every boundary out on x86-64 and AArch64).
fn render_boundaries(x: &Extras) -> String {
    let Some(bs) = &x.boundaries else {
        return String::new();
    };
    let mut tools: Vec<String> = bs
        .overall
        .keys()
        .filter_map(|k| k.rsplit_once(' ').map(|(t, _)| t.to_string()))
        .collect();
    tools.sort();
    tools.dedup();
    let get = |t: &str, v: &str| bs.overall.get(&format!("{t} {v}"));
    // a tool ranks on the F1 it shows: three decimals
    let f1s: Vec<(String, f64)> = tools
        .iter()
        .filter_map(|t| {
            get(t, "no-unwind").map(|r| (t.clone(), (r.start_f1 * 1000.0).round() / 1000.0))
        })
        .collect();
    let ranks = value_ranks(&f1s);
    let mut order = tools.clone();
    order.sort_by(|a, b| {
        let k = |t: &String| ranks.get(t).map_or(usize::MAX, |r| r.0);
        k(a).cmp(&k(b)).then(a.cmp(b))
    });
    let mut b = String::from(
        "<h2 id=boundaries>Function boundaries</h2><p class=mute>Every tool that lists the functions of the stripped binary by \
itself, the ones that take part in this track only included. Ranked by start F1 without unwind tables; equal F1 (to three decimals) shares \
a rank (=). F1 is over every binary: a binary the tool failed on finds nothing. Ends: share of true functions whose end was found exactly.</p>\
<table><tr><th>rank</th><th>tool</th><th>start F1 no unwind</th><th>precision</th><th>recall</th><th>ends</th>\
<th>start F1 as built</th><th>ends as built</th><th>binaries failed</th></tr>",
    );
    for t in &order {
        let nu = get(t, "no-unwind");
        let ab = get(t, "as-built");
        let p = |r: Option<&crate::boundaries::Rates>, f: fn(&crate::boundaries::Rates) -> f64| {
            r.map(|r| pct(f(r))).unwrap_or_else(|| "-".into())
        };
        let failed = [nu, ab]
            .iter()
            .flatten()
            .map(|r| format!("{} of {}", num(r.failed_binaries), num(r.binaries)))
            .collect::<Vec<_>>()
            .join(" · ");
        let _ = write!(
            b,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            rank_text(ranks.get(t)),
            esc(t),
            f1(nu),
            p(nu, |r| r.start_precision),
            p(nu, |r| r.start_recall),
            p(nu, |r| r.exact_rate),
            f1(ab),
            p(ab, |r| r.exact_rate),
            failed,
        );
    }
    b += "</table>";
    b
}

/// The main metrics: GED distance, function boundaries, and cost.
fn render_main(s: &Summary, x: &Extras) -> String {
    let mut b = String::from(
        "<h2 id=main-metrics>Main metrics</h2><p class=mute><b>GED distance</b>: edits from the output's control-flow graph to the source's \
(FreshBench CFG), mean, median and rows at 0, over the rows the tool scored. <b>Coverage</b>: the share of rows the tool scored, \
ranked on its own. A row without a score is not charged into the distance: charging it the source graph made failing score better \
than an output larger than the source (<a href=\"https://github.com/fission-systems/freshbench/issues/78\">#78</a>), so read the \
distance next to coverage, never alone. <b>On common rows</b>: the distance over the rows every tool scored, the same functions for \
every tool, so any two tools compare on equal ground there. Ranges show deterministic GED lower and upper bounds; the 95% CI is a statistical interval \
that resamples unique functions (see Uncertainty below). Read the mean next to the median: a few large functions dominate the mean. <b>Rank</b>: by the mean distance \
as measured over scored rows (the upper bound: the best edit script found, under the same search budget for every tool). \
<b>≈</b>: the tool's bound range overlaps the range of a tool ranked next to it, so the true distances could order the two the \
other way. \
<b>With control flow</b>: the same over rows whose source has a branch or a loop. \
<b>Function boundaries</b>: start F1 of the functions a tool finds by itself in the stripped binary, as built and with the unwind tables \
removed (they hand out every boundary on x86-64 and AArch64); <b>ends</b>: share of true functions whose end it also found exactly, \
without unwind tables. <b>Cost</b>: CPU milliseconds per function to decompile (the tool's whole process tree). \
<b>Line mappings</b>: share of output lines the tool maps to an instruction of the function, and outputs with no mapped line, which are not \
scored (every tool must say which instructions its lines came from). \
Lower distance and cost, higher F1 and ends are better.</p>",
    );
    let ranks = distance_ranks(s);
    let rank = |t: &String| match ranks.get(t) {
        Some((k, true)) => {
            format!("{k} <span class=mute title=\"bound ranges overlap with a neighbour\">≈</span>")
        }
        Some((k, false)) => k.to_string(),
        None => "-".into(),
    };
    let cov_ranks = coverage_ranks(s);
    let _ = write!(
        b,
        "<table><tr><th>rank</th><th>tool</th><th>GED distance <span class=mute>(scored rows)</span></th>\
<th>coverage</th><th>on common rows <span class=mute>({})</span></th><th>with control flow</th><th>&Delta; distance to next tool <span class=mute>(paired, 95% CI)</span></th><th>start F1 as built</th>\
<th>start F1 no unwind</th><th>ends, no unwind</th><th>cost (CPU ms / fn)</th><th>peak memory</th><th>line mappings</th></tr>",
        num(s.common_rows)
    );
    let order = distance_order(s);
    for &t in &order {
        let d = s.distance.get(t).cloned().unwrap_or_default();
        let bnd = |v: &str| {
            x.boundaries
                .as_ref()
                .and_then(|bs| bs.overall.get(&format!("{t} {v}")))
        };
        let sp = x
            .speed
            .as_ref()
            .and_then(|sp| sp.overall.get("decompile"))
            .and_then(|m| m.get(t));
        // a distance over no row is not a distance of 0: "-" there, never
        // "0.0–0.0", which reads as perfect
        let ged = if d.scored > 0 {
            format!(
                "{:.1}–{:.1} <span class=mute>med {:.0}–{:.0} · {}/{} at 0{}</span>",
                d.mean_lower_bound,
                d.mean,
                d.median_lower_bound,
                d.median,
                num(d.at_zero),
                num(d.scored),
                s.clustered
                    .function
                    .tools
                    .get(t)
                    .and_then(|i| i.micro_mean)
                    .map(|i| format!(" · 95% CI {:.1}–{:.1}", i.lo, i.hi))
                    .unwrap_or_default()
            )
        } else {
            "- <span class=mute>nothing scored</span>".into()
        };
        let common = if s.common_rows > 0 && d.scored > 0 {
            format!(
                "{:.1}–{:.1} <span class=mute>med {:.0}</span>",
                d.common_mean_lower_bound, d.common_mean, d.common_median
            )
        } else {
            "-".into()
        };
        let branching = if d.branching_scored > 0 {
            format!(
                "{:.1}–{:.1} <span class=mute>med {:.0}–{:.0} · {}/{} at 0 · {} covered</span>",
                d.branching_mean_lower_bound,
                d.branching_mean,
                d.branching_median_lower_bound,
                d.branching_median,
                num(d.branching_at_zero),
                num(d.branching_scored),
                pct(d.branching_coverage)
            )
        } else {
            "-".into()
        };
        let _ = write!(
            b,
            "<tr><td>{rank}</td><td><a href=\"gaps-{f}.html\">{n}</a></td>\
<td>{ged}</td><td>{} <span class=mute>rank {} · {}/{}</span></td><td>{common}</td><td>{branching}</td><td>{next}</td>\
<td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            pct(d.coverage),
            rank_text(cov_ranks.get(t)),
            num(d.scored),
            num(d.rows),
            f1(bnd("as-built")),
            f1(bnd("no-unwind")),
            bnd("no-unwind")
                .map(|r| pct(r.exact_rate))
                .unwrap_or_else(|| "-".into()),
            sp.map(|v| format!("{:.1}", v.cpu_ms_per_function))
                .unwrap_or_else(|| "-".into()),
            sp.map(|v| format!("{:.0} MB", v.max_rss_mb))
                .unwrap_or_else(|| "-".into()),
            s.overall
                .get(t)
                .map(|o| format!(
                    "{} of lines <span class=mute>· {} outputs unmapped</span>",
                    pct(o.mapped_lines as f64 / o.code_lines.max(1) as f64),
                    num(o.no_line_mappings)
                ))
                .unwrap_or_default(),
            f = esc(&file_safe(t)),
            n = esc(t),
            rank = rank(t),
            next = crate::intervals::next_cell(s, &order, t),
        );
    }
    b += "</table>";
    b += &crate::intervals::render(s, &order);
    b += &render_boundaries(x);
    if s.distance_unmeasured > 0 {
        let _ = write!(
            b,
            "<p class=mute>{} rows no tool scored are out of the distance (their source size is unknown).</p>",
            num(s.distance_unmeasured)
        );
    }
    if let Some(sp) = &x.speed {
        b += "<h3>Cost</h3><p class=mute>CPU time is user + system of the tool's whole process tree; wall time depends on \
how many binaries ran at once and on the machine, so compare CPU.</p>\
<table><tr><th>track</th><th>tool</th><th>binaries</th><th>functions</th><th>CPU ms / fn</th><th>median CPU s / binary</th>\
<th>p90</th><th>max</th><th>median memory</th><th>peak memory</th><th>failed calls</th></tr>";
        for (track, tools) in &sp.overall {
            let mut o: Vec<_> = tools.iter().collect();
            o.sort_by(|a, b| {
                a.1.cpu_ms_per_function
                    .total_cmp(&b.1.cpu_ms_per_function)
                    .then(a.0.cmp(b.0))
            });
            for (t, v) in o {
                let _ = write!(
                    b,
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td><td>{:.0} MB</td><td>{:.0} MB</td><td>{}</td></tr>",
                    esc(track),
                    esc(t),
                    num(v.binaries),
                    num(v.functions),
                    v.cpu_ms_per_function,
                    v.median_cpu_s_per_binary,
                    v.p90_cpu_s_per_binary,
                    v.max_cpu_s_per_binary,
                    v.median_rss_mb,
                    v.max_rss_mb,
                    num(v.failed_calls)
                );
            }
        }
        b += "</table>";
        b += &render_pareto(s, x);
    }
    b
}

/// A rate with what it is out of, or `-` when nothing applies.
fn rate_of(v: Option<f64>, of: u64) -> String {
    match v {
        Some(v) => format!("{} <span class=mute>of {}</span>", pct(v), num(of)),
        None => "-".into(),
    }
}

/// What the source prints that the output kept, and the signature split
/// into its parts.
fn render_recovery(s: &Summary) -> String {
    let mut b = String::from(
        "<h2 id=recovery>Recovery</h2><p class=mute>What the source function prints that the output kept, counted on both \
sides by the same parser: <b>constants</b> (integer and character literals other than -1, 0 and 1; another form of the same value, \
<code>0xffffffff</code> for <code>-1</code>, is another value), <b>strings</b> (contents, escapes decoded), <b>imported calls</b> (calls to functions \
the binary imports, by callee: the program's own functions have no name in a stripped binary, and a call the compiler inlined is in no tool's \
output), <b>call arguments</b> (the same calls with the source's argument count) and <b>member accesses</b> (<code>p-&gt;x</code>, <code>s.x</code>; \
counted, not matched by offset, so printing more than the source gains nothing). Recall is over every row whose source exists (a row without \
a score keeps nothing); precision is over what scored outputs printed. Recall and precision are reported apart: neither ranks a tool alone. \
Calls have no precision column: a callee the compiler inlined brings its calls into the caller's machine code but not into the caller's source, \
so at -O1 and above every tool prints imported calls the source function does not have (<code>summary.json</code> has the counts). \
<b>Signature</b>, of scored rows with DWARF types: as many parameters as DWARF (<b>arity</b>), every parameter class right as well, \
and the return type class where DWARF gives one. Auxiliary: the ranking above does not use them.</p>",
    );
    b += "<table><tr><th>tool</th><th>constants recall</th><th>precision</th><th>strings recall</th><th>precision</th>\
<th>imported calls</th><th>call arguments</th><th>member accesses</th><th>arity</th><th>parameter types</th><th>return type</th></tr>";
    let mut order: Vec<&String> = s.tools.iter().collect();
    order.sort();
    for t in order {
        let o = &s.overall[t];
        let r = |k: &str| o.recovery.get(k).cloned().unwrap_or_default();
        let (c, st, ca, cg, m) = (
            r("constants"),
            r("strings"),
            r("calls"),
            r("call_args"),
            r("members"),
        );
        let prec = |x: &RecoveryRate| x.precision.map(pct).unwrap_or_else(|| "-".into());
        let of = |n: u64, d: u64| rate_of((d > 0).then(|| n as f64 / d as f64), d);
        let _ = write!(
            b,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            esc(t),
            rate_of(c.recall, c.truth),
            prec(&c),
            rate_of(st.recall, st.truth),
            prec(&st),
            rate_of(ca.recall, ca.truth),
            rate_of(cg.recall, cg.truth),
            rate_of(m.recall, m.truth),
            of(o.arity_right, o.types_rows),
            of(o.params_right_all, o.types_rows),
            of(o.return_right, o.return_rows),
        );
    }
    b += "</table>";
    b
}

/// Quality against cost: each tool's mean GED distance on the rows every
/// tool scored (lower is better) against its decompile CPU time per
/// function, on a log scale. A tool no
/// other tool beats on both is on the front.
fn render_pareto(s: &Summary, x: &Extras) -> String {
    let Some(sp) = x.speed.as_ref().and_then(|sp| sp.overall.get("decompile")) else {
        return String::new();
    };
    // the distance on the rows every tool scored, so no point is lower only
    // because its tool skipped harder functions; with no such row, the
    // distance over each tool's own scored rows
    let common = s.common_rows > 0;
    let pts: Vec<(&String, f64, f64)> = s
        .tools
        .iter()
        .filter_map(|t| {
            let cost = sp.get(t)?.cpu_ms_per_function;
            let d = s.distance.get(t).filter(|d| d.scored > 0)?;
            let d = if common { d.common_mean } else { d.mean };
            (cost > 0.0 && d.is_finite()).then_some((t, cost, d))
        })
        .collect();
    if pts.len() < 2 {
        return String::new();
    }
    let front = |&(_, c, d): &(&String, f64, f64)| {
        !pts.iter()
            .any(|&(_, c2, d2)| c2 <= c && d2 <= d && (c2 < c || d2 < d))
    };
    let (w, h, pad) = (640.0, 300.0, 48.0);
    let lx: Vec<f64> = pts.iter().map(|p| p.1.log10()).collect();
    let x0 = lx.iter().copied().fold(f64::MAX, f64::min).floor();
    let x1 = lx
        .iter()
        .copied()
        .fold(f64::MIN, f64::max)
        .ceil()
        .max(x0 + 1.0);
    let ymax = pts.iter().map(|p| p.2).fold(0.0, f64::max) * 1.1;
    let px = |c: f64| pad + (c.log10() - x0) / (x1 - x0).max(1e-9) * (w - 2.0 * pad);
    let py = |d: f64| h - pad - d / ymax.max(1e-9) * (h - 2.0 * pad);
    let mut b = format!(
        "<h3 id=pareto>Quality against cost</h3><p class=mute>Mean GED distance {} (lower is better) against decompile CPU \
milliseconds per function (log scale). A filled point is on the front: no other tool has both a lower distance and a lower cost. \
Each point's coverage is in its label.</p>",
        if common {
            format!("on the {} rows every tool scored", num(s.common_rows))
        } else {
            "over the rows each tool scored".to_string()
        }
    );
    let _ = write!(
        b,
        "<div class=table-scroll><svg viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=img aria-label=\"GED distance against CPU time per function\" style=\"font:12px var(--sans);max-width:100%;height:auto\">\
<line x1=\"{pad}\" y1=\"{yb}\" x2=\"{xr}\" y2=\"{yb}\" stroke=\"var(--line)\"/><line x1=\"{pad}\" y1=\"{pad}\" x2=\"{pad}\" y2=\"{yb}\" stroke=\"var(--line)\"/>\
<text x=\"{xm}\" y=\"{yl}\" fill=\"var(--mute)\" text-anchor=middle>CPU ms per function (log)</text>\
<text x=\"14\" y=\"{ym}\" fill=\"var(--mute)\" text-anchor=middle transform=\"rotate(-90 14 {ym})\">mean GED distance</text>",
        yb = h - pad,
        xr = w - pad,
        xm = w / 2.0,
        yl = h - 10.0,
        ym = h / 2.0,
    );
    let mut e = x0;
    while e <= x1 {
        let v = 10f64.powf(e);
        let _ = write!(
            b,
            "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"var(--mute)\" text-anchor=middle>{}</text>",
            px(v),
            h - pad + 16.0,
            if v >= 1.0 {
                format!("{v:.0}")
            } else {
                format!("{v}")
            }
        );
        e += 1.0;
    }
    for v in [0.0, ymax / 1.1] {
        let _ = write!(
            b,
            "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"var(--mute)\" text-anchor=end>{:.0}</text>",
            pad - 6.0,
            py(v) + 4.0,
            v
        );
    }
    for p in &pts {
        let on = front(p);
        let _ = write!(
            b,
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"5\" fill=\"{}\" stroke=\"var(--acc)\" stroke-width=\"1.5\"><title>{}: {:.1} ms, {:.1}</title></circle>\
<text x=\"{:.1}\" y=\"{:.1}\" fill=\"var(--fg)\">{} · {}</text>",
            px(p.1),
            py(p.2),
            if on { "var(--acc)" } else { "var(--surface)" },
            esc(p.0),
            p.1,
            p.2,
            px(p.1) + 8.0,
            py(p.2) - 6.0,
            esc(p.0),
            pct(s.distance.get(p.0).map_or(0.0, |d| d.coverage))
        );
    }
    b += "</svg></div>";
    b
}

/// A note under the metrics table for every metric some tool has rows
/// without a measurement for (`not_measured`: a truth gap or a step that was
/// not run; `infrastructure_error`: FreshBench failed). Those rows are never
/// counted as perfect; the rate of such a metric is over a partial population.
fn render_partial(s: &Summary) -> String {
    if s.partial_metrics.is_empty() {
        return String::new();
    }
    let mut b = String::from(
        "<p class=mute>Partial metrics (rows with no measurement, never counted as perfect): ",
    );
    let parts: Vec<String> = s
        .partial_metrics
        .iter()
        .map(|(m, tools)| {
            let t: Vec<String> = tools
                .iter()
                .map(|(t, n)| format!("{} {}", esc(t), num(*n)))
                .collect();
            format!("<b>{}</b> ({})", esc(m), t.join(", "))
        })
        .collect();
    b += &parts.join("; ");
    b += ".</p>";
    b
}

pub fn render_index(s: &Summary, meta: &Meta) -> String {
    render_index_with(s, meta, &Extras::default())
}

pub fn render_index_with(s: &Summary, meta: &Meta, x: &Extras) -> String {
    let mut b = format!(
        "<div class=stats><div class=stat><span>Evaluation rows</span><strong>{}</strong></div>\
<div class=stat><span>Tools</span><strong>{}</strong></div>\
<div class=stat><span>Common scored rows</span><strong>{}</strong></div>\
<div class=stat><span>Source size unavailable</span><strong>{}</strong></div></div>\
<nav class=section-nav aria-label=\"Result sections\"><a href=\"#main-metrics\">Main metrics</a><a href=\"#boundaries\">Boundaries</a><a href=\"#auxiliary\">Auxiliary</a><a href=\"#recovery\">Recovery</a><a href=\"#architecture\">Architecture</a><a href=\"#compiler\">Compiler</a><a href=\"#optimization\">Optimization</a><a href=\"summary.json\">JSON</a></nav>",
        num(s.rows), num(s.tools.len() as u64), num(s.common_rows), num(s.distance_unmeasured)
    );
    b += &render_main(s, x);
    let _ = write!(
        b,
        "<h2 id=auxiliary>Auxiliary metrics</h2><p class=mute>Perfect rates on each metric family{}. \
They are kept for comparison with other benchmarks and to show where a tool is exact; the ranking above does not use them. {} rows, one per (function, build): the same source function appears once per architecture, \
compiler and level, and some functions are copies of others, so rows are not distinct functions (published pages also show every table \
with one function per clone group, under <code>dedup/</code>). A tool's rate is over all rows (no output and a missing result count as not perfect). \
95% interval from resampling projects. {} rows were scored by every tool; GED totals are over those.</p>",
        if x.no_recompile {
            ""
        } else {
            ", including recompilation (byte match)"
        },
        num(s.rows),
        num(s.common_rows)
    );
    b += "<table><tr><th>tool</th><th>perfect (FreshBench CFG)</th><th>with control flow</th><th>95% interval</th><th>perfect (Joern CFG)</th><th>types perfect</th><th>locals coverage</th><th>Union</th><th>";
    b += UNION_WITH_CONTROL_FLOW;
    b += "</th><th>Intersection</th><th>both CFGs</th><th>strict</th>";
    if !x.no_recompile {
        b += "<th>recompiles</th><th>byte match</th>";
    }
    b += "<th>median normalized GED</th><th>GED on common rows</th><th>no output</th><th>missing</th><th>unscored</th><th>upper bound only</th><th>parse recovered</th><th>Joern parse recovered</th></tr>";
    let mut order: Vec<&String> = s.tools.iter().collect();
    order.sort_by(|a, b| {
        s.overall[*b]
            .perfect_rate
            .total_cmp(&s.overall[*a].perfect_rate)
            .then(a.cmp(b))
    });
    for t in order {
        let o = &s.overall[t];
        let _ = write!(
            b,
            "<tr><td><a href=\"gaps-{f}.html\">{n}</a></td><td>{} <span class=mute>({}/{})</span></td><td>{} <span class=mute>({}/{})</span></td><td>{}-{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{} <span class=mute>({}/{})</span></td><td>{}</td><td>{}</td><td>{}</td>{}<td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            pct(o.perfect_rate),
            num(o.perfect),
            num(o.rows),
            pct(o.branching_perfect_rate),
            num(o.branching_perfect),
            num(o.branching_rows),
            pct(o.perfect_rate_ci95.0),
            pct(o.perfect_rate_ci95.1),
            pct(o.joern_perfect as f64 / o.rows.max(1) as f64),
            pct(o.types_perfect as f64 / o.rows.max(1) as f64),
            o.locals_coverage.map(pct).unwrap_or_default(),
            pct(o.union_perfect as f64 / o.rows.max(1) as f64),
            pct(o.branching_union_rate),
            num(o.branching_union_perfect),
            num(o.branching_rows),
            pct(o.intersection_perfect as f64 / o.rows.max(1) as f64),
            pct(o.cfg_agreement as f64 / o.rows.max(1) as f64),
            pct(o.strict_perfect as f64 / o.rows.max(1) as f64),
            if x.no_recompile {
                String::new()
            } else if o.recompile_rows > 0 {
                format!(
                    "<td>{} ({}/{})</td><td>{}</td>",
                    pct(o.recompile_compiles as f64 / o.recompile_rows as f64),
                    num(o.recompile_compiles),
                    num(o.recompile_rows),
                    pct(o.recompile_exact as f64 / o.recompile_rows as f64)
                )
            } else {
                "<td>-</td><td>-</td>".into()
            },
            o.median_normalized_ged.map(|m| format!("{m:.3}")).unwrap_or_default(),
            num(o.ged_on_common_rows as u64),
            num(o.no_output),
            num(o.missing),
            num(o.unscored),
            num(o.upper_bound_only),
            num(o.parse_recovered),
            num(o.joern_parse_recovered),
            f = esc(&file_safe(t)),
            n = esc(t),
        );
    }
    b += "</table>";
    b += &render_partial(s);
    b += &render_recovery(s);
    let band_order: Vec<&str> = bands::labels().chain([bands::UNKNOWN]).collect();
    b += "<h2>Perfect rate by function size (source CFG nodes)</h2><p class=mute>GED grows with size; compare tools within a band.</p>";
    b += &dim_table(s, "band", &band_order);
    b += "<h2 id=architecture>By architecture</h2>";
    b += &dim_table(s, "arch", &["x86_64", "i686", "aarch64", "armv7"]);
    b += "<h2 id=compiler>By compiler</h2>";
    b += &dim_table(s, "compiler", &["gcc", "clang", "msvc", "mingw"]);
    b += "<h2 id=optimization>By optimization</h2>";
    b += &dim_table(s, "config", &["O0", "O1", "O2", "O3", "Os", "O2-noinline"]);
    b += "<p>Per tool: where it can improve (rows another tool gets perfect, GED gap to the best other tool) - follow a tool's name above.</p>";
    let title = if meta.title.is_empty() {
        "FreshBench results"
    } else {
        &meta.title
    };
    page(title, meta, &b)
}

/// The header of the index's Union column over rows with control flow (owner
/// decision 2026-12-03, option B), one string so a translated page can
/// replace it.
pub const UNION_WITH_CONTROL_FLOW: &str = "Union with control flow";

pub fn file_safe(tool: &str) -> String {
    tool.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn group_rows(
    title: &str,
    m: &BTreeMap<String, headroom::Group>,
    order: Option<&[&str]>,
) -> String {
    let mut keys: Vec<&String> = m.keys().collect();
    match order {
        Some(o) => keys.sort_by_key(|k| {
            (
                o.iter().position(|x| x == k).unwrap_or(usize::MAX),
                (*k).clone(),
            )
        }),
        None => keys.sort_by(|a, b| m[*b].gap.total_cmp(&m[*a].gap).then(a.cmp(b))),
    }
    let mut h = format!(
        "<h2>{}</h2><table><tr><th></th><th>rows</th><th>perfect</th><th>reachable</th><th>GED gap</th><th>proven gap</th><th>inconclusive rows</th><th>no score</th><th>worst rows (gap)</th></tr>",
        esc(title)
    );
    for k in keys {
        let g = &m[k];
        let ex: Vec<String> = g
            .examples
            .iter()
            .take(3)
            .map(|e| format!("<code>{}</code> ({:.0})", esc(&e.row), e.gap))
            .collect();
        let _ = write!(
            h,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=ex>{}</td></tr>",
            esc(k),
            num(g.rows),
            num(g.perfect),
            num(g.reachable),
            num(g.gap as u64),
            num(g.proven_gap as u64),
            num(g.inconclusive_rows),
            num(g.uncovered),
            ex.join("<br>")
        );
    }
    h + "</table>"
}

pub fn render_gaps(h: &Headroom, meta: &Meta) -> String {
    let o = &h.overall;
    let others: Vec<String> = h.tools.iter().filter(|t| **t != h.tool).cloned().collect();
    let mut b = format!(
        "<p><a href=\"index.html\">All tools</a></p>\
<p><b>{tool}</b> against {others}. <b>Reachable</b>: another decompiler printed the source's control flow exactly (GED 0) \
from the same stripped binary and {tool} did not. <b>GED gap</b>: {tool}'s GED minus the best other tool's on that row; GED from a budget-limited search is an upper bound, \
so the <b>proven gap</b> uses {tool}'s lower bound instead and rows where the bounds overlap are <b>inconclusive</b>. \
These are similarity gaps, not correctness defects; open the output before acting on one.</p>\
<table><tr><th></th><th>value</th></tr>\
<tr><td>rows</td><td>{}</td></tr><tr><td>perfect</td><td>{}</td></tr><tr><td>reachable</td><td>{}</td></tr>\
<tr><td>no score where another tool scored</td><td>{}</td></tr>\
<tr><td>GED on rows both scored ({})</td><td>{}</td></tr><tr><td>per-row best of all tools on those rows</td><td>{}</td></tr>\
<tr><td>gap to the best other tool</td><td>{}</td></tr><tr><td>of which proven (lower bound)</td><td>{}</td></tr>\
<tr><td>rows with an inconclusive gap</td><td>{}</td></tr></table>",
        num(o.rows),
        num(o.perfect),
        num(o.reachable),
        num(o.uncovered),
        num(h.common_rows),
        num(h.tool_ged_on_common as u64),
        num(h.virtual_best_ged_on_common as u64),
        num(o.gap as u64),
        num(o.proven_gap as u64),
        num(o.inconclusive_rows),
        tool = esc(&h.tool),
        others = esc(&others.join(", ")),
    );
    let band_order: Vec<&str> = bands::labels().chain([bands::UNKNOWN]).collect();
    b += &group_rows("By function size", &h.by_band, Some(&band_order));
    b += &group_rows("By outcome", &h.by_outcome, None);
    if !h.by_tag.is_empty() {
        b += "<p class=mute>Shape tags compare what the output prints with the source; a row counts under each of its tags, so tag totals overlap.</p>";
        b += &group_rows("By shape tag", &h.by_tag, None);
    }
    let title = format!(
        "{}: where {} can improve",
        if meta.title.is_empty() {
            "FreshBench"
        } else {
            &meta.title
        },
        h.tool
    );
    page(&title, meta, &b)
}

/// Every file of the site: (relative path, contents).
pub fn site(table: &Table, meta: &Meta, resamples: usize, keep: usize) -> Vec<(String, String)> {
    site_with(table, meta, resamples, keep, &Extras::default())
}

pub fn site_with(
    table: &Table,
    meta: &Meta,
    resamples: usize,
    keep: usize,
    x: &Extras,
) -> Vec<(String, String)> {
    let s = summarize(table, resamples);
    let mut out = vec![
        ("index.html".to_string(), render_index_with(&s, meta, x)),
        (
            "summary.json".to_string(),
            serde_json::to_string_pretty(
                &serde_json::json!({"meta": meta, "summary": s, "extras": x}),
            )
            .unwrap()
                + "\n",
        ),
    ];
    for t in &s.tools {
        let h = headroom::compute(table, t, None, keep);
        out.push((format!("gaps-{}.html", file_safe(t)), render_gaps(&h, meta)));
        out.push((
            format!("gaps-{}.json", file_safe(t)),
            serde_json::to_string_pretty(&h).unwrap() + "\n",
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{GedScore, Row, RowKey};

    fn row(project: &str, arch: &str, f: &str, tool: &str, ged: Option<f64>, sn: u32) -> Row {
        Row {
            key: RowKey {
                project: project.into(),
                arch: arch.into(),
                compiler: "gcc".into(),
                config: "O2".into(),
                binary: "b".into(),
                function: f.into(),
            },
            tool: tool.into(),
            outcome: if ged.is_some() {
                Outcome::Scored
            } else {
                Outcome::NoOutput
            },
            address: None,
            code_sha256: None,
            ged: ged.map(|value| GedScore {
                value,
                exact: true,
                source_nodes: Some(sn),
                source_edges: Some(sn),
                ..Default::default()
            }),
            joern_ged: None,
            types: None,
            recompile: None,
            tags: vec!["over_noded".into()],
            scorer: String::new(),
            failure: None,
            source: None,
            evidence: None,
            source_graph: Some(crate::rows::SourceGraph {
                nodes: sn,
                edges: sn,
                ..Default::default()
            }),
            text: None,
            row_schema: None,
            status: None,
            function_id: None,
            language: Default::default(),
            qualified_name: None,
            linkage_name: None,
        }
    }

    fn table() -> Table {
        let mut t = Table::new();
        for r in [
            row("p1", "x86_64", "f", "a", Some(0.0), 3),
            row("p1", "x86_64", "f", "b<x>", Some(2.0), 3),
            row("p2", "armv7", "g", "a", Some(5.0), 30),
            row("p2", "armv7", "g", "b<x>", None, 30),
        ] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        t
    }

    #[test]
    fn summary_numbers() {
        let s = summarize(&table(), 200);
        assert_eq!(s.tools, ["a", "b<x>"]);
        assert_eq!((s.rows, s.common_rows), (2, 1));
        let a = &s.overall["a"];
        assert_eq!((a.rows, a.scored, a.perfect, a.no_output), (2, 2, 1, 0));
        assert_eq!(a.perfect_rate, 0.5);
        assert_eq!(a.ged_on_common_rows, 0.0);
        assert_eq!(s.overall["b<x>"].no_output, 1);
        assert_eq!(s.overall["b<x>"].ged_on_common_rows, 2.0);
        assert_eq!(
            s.by["arch"]["armv7"]["a"],
            Cell {
                rows: 1,
                perfect: 0
            }
        );
        assert_eq!(
            s.by["band"]["3-5"]["a"],
            Cell {
                rows: 1,
                perfect: 1
            }
        );
        assert_eq!(
            s.by["band"]["21-50"]["b<x>"],
            Cell {
                rows: 1,
                perfect: 0
            }
        );
    }

    #[test]
    fn only_a_language_other_than_c_is_named_on_the_page() {
        let c = Meta {
            title: "T".into(),
            ..Default::default()
        };
        let cpp = Meta {
            language: crate::language::Language::Cpp,
            ..c.clone()
        };
        let (pc, pcpp) = (site(&table(), &c, 50, 3), site(&table(), &cpp, 50, 3));
        let find = |v: &[(String, String)], n: &str| {
            v.iter()
                .find(|(k, _)| k == n)
                .map(|(_, b)| b.clone())
                .unwrap()
        };
        assert!(!find(&pc, "index.html").contains("Language:"));
        assert!(!find(&pc, "summary.json").contains("\"language\""));
        assert!(find(&pcpp, "index.html").contains("Language: <code>cpp</code>"));
        assert!(find(&pcpp, "summary.json").contains("\"language\": \"cpp\""));
    }

    #[test]
    fn site_is_deterministic_escaped_and_complete() {
        let meta = Meta {
            title: "T".into(),
            corpus: "c & d".into(),
            ..Default::default()
        };
        let a = site(&table(), &meta, 200, 3);
        assert_eq!(a, site(&table(), &meta, 200, 3));
        let names: Vec<_> = a.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "index.html",
                "summary.json",
                "gaps-a.html",
                "gaps-a.json",
                "gaps-b_x_.html",
                "gaps-b_x_.json"
            ]
        );
        let index = &a[0].1;
        assert!(index.contains("b&lt;x&gt;") && !index.contains("b<x>"));
        assert!(index.contains("c &amp; d"));
        assert!(index.contains("It does not measure correctness"));
        assert!(index.contains("50.0%"));
        assert!(a[2].1.contains("reachable"));
    }

    #[test]
    fn a_missing_result_stays_in_the_denominator() {
        // tool c ran only on the easy row (p1/f, perfect) and has no row for
        // p2/g: it must not score 100%
        let mut t = table();
        let r = row("p1", "x86_64", "f", "c", Some(0.0), 3);
        t.get_mut(&r.key).unwrap().insert("c".into(), r);
        let mut nr = row("p2", "armv7", "g", "a", None, 30);
        nr.failure = Some("timeout".into());
        t.get_mut(&nr.key).unwrap().insert("a".into(), nr);
        let s = summarize(&t, 50);
        let c = &s.overall["c"];
        assert_eq!((c.rows, c.missing, c.perfect), (2, 1, 1));
        assert_eq!(c.perfect_rate, 0.5);
        assert_eq!(c.perfect_rate_of_scored, 1.0);
        assert_eq!(
            s.by["arch"]["armv7"]["c"],
            Cell {
                rows: 1,
                perfect: 0
            }
        );
        assert_eq!(s.overall["a"].failures["timeout"], 1);
        assert_eq!(s.overall["a"].missing, 0);
    }

    /// #25: a function every tool fails on counts against every tool's
    /// coverage, and one tool's own distance and coverage do not depend on
    /// which other tools are in the table.
    #[test]
    fn distance_denominator_is_ground_truth_not_other_tools() {
        let one = |rows: Vec<Row>| {
            let mut t = Table::new();
            for r in rows {
                t.entry(r.key.clone())
                    .or_default()
                    .insert(r.tool.clone(), r);
            }
            t
        };
        // nobody produced a score: uncovered for both, and no distance rank
        let all_fail = one(vec![
            row("p", "x86_64", "f", "a", None, 4),
            row("p", "x86_64", "f", "b", None, 4),
        ]);
        let s = summarize(&all_fail, 50);
        assert_eq!(s.distance_unmeasured, 0);
        for t in ["a", "b"] {
            let d = &s.distance[t];
            assert_eq!(
                (d.rows, d.unscored, d.scored, d.coverage),
                (1, 1, 0, 0.0),
                "{t}"
            );
        }
        assert!(distance_ranks(&s).is_empty());
        // tool a failed; whether b (which scored) is in the table or not, a's
        // distance is the same
        let with_b = one(vec![
            row("p", "x86_64", "f", "a", None, 4),
            row("p", "x86_64", "f", "b", Some(1.0), 4),
            row("p", "x86_64", "g", "a", Some(2.0), 6),
        ]);
        let without_b = one(vec![
            row("p", "x86_64", "f", "a", None, 4),
            row("p", "x86_64", "g", "a", Some(2.0), 6),
        ]);
        let (x, y) = (summarize(&with_b, 50), summarize(&without_b, 50));
        // the common-row distance is the one part that depends on the other
        // tools, by design: it is over the rows all of them scored
        let own = |d: &Distance| Distance {
            common_mean: 0.0,
            common_mean_lower_bound: 0.0,
            common_median: 0.0,
            ..d.clone()
        };
        assert_eq!(own(&x.distance["a"]), own(&y.distance["a"]));
        let a = &y.distance["a"];
        assert_eq!((a.rows, a.unscored, a.mean, a.coverage), (2, 1, 2.0, 0.5));
        assert_eq!(x.overall["a"].branching_rows, y.overall["a"].branching_rows);
    }

    #[test]
    fn matched_and_dedup_views() {
        let mut t = Table::new();
        let mut put = |f: &str, src: &str, arch: &str| {
            let mut r = row("p", arch, f, "a", Some(0.0), 3);
            r.source = Some(src.into());
            t.entry(r.key.clone()).or_default().insert("a".into(), r);
        };
        put("f", "x.c", "x86_64");
        put("f", "x.c", "armv7");
        put("g", "x.c", "x86_64"); // inlined away on armv7
        put("h", "y.c", "x86_64");
        put("h", "y.c", "armv7");
        let m = matched(&t);
        let names: Vec<_> = m.keys().map(|k| k.function.as_str()).collect();
        assert_eq!(names, ["f", "h", "f", "h"]);
        // h in y.c is a renamed copy of f in x.c
        let f = |name: &str, source: &str| crate::clones::Function {
            project: "p".into(),
            source: source.into(),
            name: name.into(),
            rows: 2,
            tokens: 9,
        };
        let rep = crate::clones::Report {
            arch: None,
            rows: 5,
            functions: 3,
            unreadable: 0,
            levels: vec![crate::clones::LevelReport {
                level: crate::clones::Level::Renamed,
                groups: 1,
                cross_project_groups: 0,
                redundant_functions: 1,
                redundant_rows: 2,
                redundant_functions_50_tokens: 0,
                top: vec![crate::clones::Group {
                    tokens: 9,
                    projects: 1,
                    members: vec![f("f", "x.c"), f("h", "y.c")],
                }],
            }],
            against: vec![],
        };
        let d = dedup(
            &t,
            std::slice::from_ref(&rep),
            crate::clones::Level::Renamed,
        )
        .unwrap();
        assert_eq!(d.len(), 3);
        assert!(d.keys().all(|k| k.function != "h"));
        assert!(dedup(&t, std::slice::from_ref(&rep), crate::clones::Level::Exact).is_err());
        // a report for one architecture does not speak for another
        let mut x86 = rep;
        x86.arch = Some("x86_64".into());
        let e = dedup(
            &t,
            std::slice::from_ref(&x86),
            crate::clones::Level::Renamed,
        );
        assert!(format!("{:#}", e.unwrap_err()).contains("armv7"));
    }

    /// DecBench #6: a perfect on a source without control flow is reported
    /// apart, because an empty output scores it too.
    /// #27: a metric that applies and was not measured is not a pass.
    #[test]
    fn recovery_charges_rows_without_a_score_and_splits_the_signature() {
        use crate::recovery::{Recovery, TextScore};
        let rc = |truth, output, matched| Recovery {
            truth,
            output,
            matched,
        };
        let text = |m| TextScore {
            strings: rc(2, m, m),
            ..Default::default()
        };
        let mut a = row("p", "x86_64", "f", "a", Some(0.0), 3);
        a.text = Some(text(2));
        a.types = Some(crate::types::TypeScore {
            params_truth: 2,
            params_output: 2,
            params_right: 1,
            return_truth: true,
            return_right: true,
            ..Default::default()
        });
        // b printed nothing: charged the source's two strings
        let mut b = row("p", "x86_64", "f", "b", None, 3);
        b.outcome = Outcome::NoOutput;
        b.text = Some(TextScore::truth_only_from(&text(0)));
        // only a has a row for g: b is charged g's strings from a's row
        let mut g = row("p", "x86_64", "g", "a", Some(0.0), 3);
        g.text = Some(text(1));
        let mut t = Table::new();
        for r in [a, b, g] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        let s = summarize(&t, 10);
        let st = |tool: &str| s.overall[tool].recovery["strings"].clone();
        assert_eq!((st("a").truth, st("a").matched, st("a").output), (4, 3, 3));
        assert_eq!((st("b").truth, st("b").matched, st("b").output), (4, 0, 0));
        assert_eq!(st("a").recall, Some(0.75));
        assert_eq!(st("b").precision, None);
        let o = &s.overall["a"];
        assert_eq!((o.types_rows, o.arity_right, o.params_right_all), (1, 1, 0));
        assert_eq!((o.return_rows, o.return_right), (1, 1));
        let html = render_index(&s, &Meta::default());
        assert!(
            html.contains("id=recovery") && html.contains("75.0%"),
            "{html}"
        );
    }

    #[test]
    fn distance_ranks_follow_the_measured_mean_and_flag_overlaps() {
        let mut s = Summary::default();
        for (t, lo, hi) in [
            ("a", 10.0, 12.0),
            ("b", 11.0, 13.0),
            ("c", 20.0, 22.0),
            ("d", 13.5, 14.0),
        ] {
            s.distance.insert(
                t.into(),
                Distance {
                    scored: 1,
                    mean_lower_bound: lo,
                    mean: hi,
                    ..Default::default()
                },
            );
        }
        s.tools = ["a", "b", "c", "d"].map(String::from).to_vec();
        let r = distance_ranks(&s);
        // a and b overlap; d is clear of b and c; c of d
        assert_eq!(r["a"], (1, true));
        assert_eq!(r["b"], (2, true));
        assert_eq!(r["d"], (3, false));
        assert_eq!(r["c"], (4, false));
        let html = render_main(&s, &Extras::default());
        assert!(
            html.contains("<td>3</td>") && html.contains("1 <span class=mute"),
            "{html}"
        );
    }

    /// #78: a failed row is not charged into the distance. A tool that fails
    /// a row where another tool's output is farther than nothing (GED above
    /// the source's nodes plus edges) still ranks first on distance, which is
    /// over its own scored rows; it pays on coverage instead, and the
    /// common-row distance puts both tools on the rows both scored, where
    /// they are equal here.
    #[test]
    fn failing_moves_coverage_not_distance() {
        let mut t = Table::new();
        for r in [
            // source 2+2: b's output is 9 edits away, more than nothing (4)
            row("p", "x86_64", "big", "a", None, 2),
            row("p", "x86_64", "big", "b", Some(9.0), 2),
            row("p", "x86_64", "easy", "a", Some(1.0), 3),
            row("p", "x86_64", "easy", "b", Some(1.0), 3),
        ] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        let s = summarize(&t, 20);
        let (a, b) = (&s.distance["a"], &s.distance["b"]);
        // a's distance is over "easy" only; it is not charged 4 for "big"
        assert_eq!((a.scored, a.mean, a.coverage), (1, 1.0, 0.5));
        assert_eq!((b.scored, b.mean, b.coverage), (2, 5.0, 1.0));
        // on the one row both scored they are equal
        assert_eq!(s.common_rows, 1);
        assert_eq!((a.common_mean, b.common_mean), (1.0, 1.0));
        // ranked on two axes: a ahead on distance, b ahead on coverage
        assert_eq!(distance_ranks(&s)["a"].0, 1);
        assert_eq!(coverage_ranks(&s)["b"].0, 1);
        assert_eq!(coverage_ranks(&s)["a"].0, 2);
        let html = render_main(&s, &Extras::default());
        assert!(
            html.contains("50.0% <span class=mute>rank 2 · 1/2</span>"),
            "{html}"
        );
        assert!(
            html.contains("on common rows <span class=mute>(1)</span>"),
            "{html}"
        );
    }

    /// A distance over no row prints "-", never "0.0–0.0", which reads as
    /// perfect: a tool that scored nothing, and the common-row column when
    /// no row was scored by every tool.
    #[test]
    fn a_distance_over_no_row_is_not_printed_as_zero() {
        let mut t = Table::new();
        for r in [
            row("p", "x86_64", "f", "good", Some(4.0), 3),
            row("p", "x86_64", "f", "none", None, 3),
        ] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        let s = summarize(&t, 20);
        assert_eq!((s.common_rows, s.distance["good"].mean), (0, 4.0));
        assert_eq!(s.distance["none"].scored, 0);
        let html = render_main(&s, &Extras::default());
        let row_of = |tool: &str| {
            let i = html.find(&format!(">{tool}</a>")).unwrap();
            html[i..i + html[i..].find("</tr>").unwrap()].to_string()
        };
        let (good, none) = (row_of("good"), row_of("none"));
        assert!(
            good.contains("<td>4.0–4.0 <span class=mute>med 4–4"),
            "{good}"
        );
        assert!(
            none.contains("<td>- <span class=mute>nothing scored</span></td>"),
            "{none}"
        );
        for r in [&good, &none] {
            assert!(!r.contains("0.0–0.0"), "{r}");
        }
        // the tool that scored nothing has no distance rank, and sorts last
        assert!(none.starts_with(">none</a>") && html.find(">good<") < html.find(">none<"));
        assert!(!distance_ranks(&s).contains_key("none"));
    }

    /// A row from an older scorer can be scored without its source graph.
    /// It is out of the distance, so it is out of `common_rows` too: the
    /// count says how many rows `common_mean` is over.
    #[test]
    fn common_rows_is_the_population_of_the_common_distance() {
        let mut t = Table::new();
        for (f, graph) in [("old", false), ("new", true)] {
            for tool in ["a", "b"] {
                let mut r = row("p", "x86_64", f, tool, Some(2.0), 3);
                if !graph {
                    r.source_graph = None;
                }
                t.entry(r.key.clone())
                    .or_default()
                    .insert(r.tool.clone(), r);
            }
        }
        let s = summarize(&t, 20);
        assert_eq!((s.common_rows, s.distance_unmeasured), (1, 1));
        assert_eq!(
            (s.distance["a"].scored, s.distance["a"].common_mean),
            (1, 2.0)
        );
        // only old rows: nothing in common, printed as "-", not 0.0
        t.remove(&t.keys().find(|k| k.function == "new").unwrap().clone());
        let s = summarize(&t, 20);
        assert_eq!(s.common_rows, 0);
        let html = render_main(&s, &Extras::default());
        assert!(
            html.contains("on common rows <span class=mute>(0)</span>"),
            "{html}"
        );
    }

    #[test]
    fn the_boundary_table_ranks_every_tool_of_the_track() {
        let rates = |f1: f64| crate::boundaries::Rates {
            binaries: 10,
            start_f1: f1,
            ..Default::default()
        };
        let mut bs = crate::boundaries::Summary::default();
        for (k, f1) in [
            ("ghidra no-unwind", 0.9001),
            ("ghidra as-built", 0.99),
            ("borer no-unwind", 0.95),
            ("borer as-built", 0.98),
            ("b2r2 no-unwind", 0.9004),
        ] {
            bs.overall.insert(k.into(), rates(f1));
        }
        let x = Extras {
            boundaries: Some(bs),
            speed: None,
            no_recompile: false,
        };
        let html = render_boundaries(&x);
        let row = |t: &str| {
            let i = html.find(&format!("<td>{t}</td>")).unwrap();
            html[..i]
                .rsplit("<tr><td>")
                .next()
                .unwrap()
                .trim_end_matches("</td>")
                .to_string()
        };
        // borer takes part in this track only and still ranks; equal F1 at
        // three decimals shares a rank
        assert_eq!(row("borer"), "1");
        assert_eq!(row("ghidra"), "2=");
        assert_eq!(row("b2r2"), "2=");
        assert!(html.find("borer").unwrap() < html.find("ghidra").unwrap());
    }

    #[test]
    fn the_cost_chart_marks_the_front() {
        let mut s = Summary {
            tools: vec!["cheap".into(), "dominated".into(), "good".into()],
            ..Default::default()
        };
        for (t, d) in [("cheap", 9.0), ("dominated", 12.0), ("good", 3.0)] {
            s.distance.insert(
                t.into(),
                Distance {
                    scored: 1,
                    mean: d,
                    ..Default::default()
                },
            );
        }
        let mut sp = crate::speed::Summary::default();
        let track = sp.overall.entry("decompile".into()).or_default();
        for (t, ms) in [("cheap", 2.0), ("dominated", 50.0), ("good", 40.0)] {
            let mut v = crate::speed::Speed::default();
            v.cpu_ms_per_function = ms;
            track.insert(t.into(), v);
        }
        let x = Extras {
            speed: Some(sp),
            boundaries: None,
            no_recompile: false,
        };
        let svg = render_pareto(&s, &x);
        let filled = |t: &str| {
            let i = svg.find(&format!("<title>{t}:")).unwrap();
            svg[..i]
                .rfind("fill=\"var(--acc)\" stroke")
                .is_some_and(|j| svg[j..i].matches("<circle").count() == 0)
        };
        assert!(filled("cheap") && filled("good"), "{svg}");
        assert!(!filled("dominated"), "{svg}");
        // one tool alone has nothing to compare
        let one = Extras {
            speed: x.speed.clone(),
            boundaries: None,
            no_recompile: false,
        };
        s.tools.truncate(1);
        assert!(render_pareto(&s, &one).is_empty());
    }

    /// A metric that is `not_measured` or `infrastructure_error` for some
    /// tool is reported as partial and is never counted as perfect.
    #[test]
    fn unmeasured_metrics_are_partial_and_never_perfect() {
        use crate::rows::{MetricStatus, Statuses};
        let mut t = Table::new();
        let mut put = |r: Row| {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        };
        // f: both tools perfect on both CFGs, types not measured for a
        let mut a = row("p", "x86_64", "f", "a", Some(0.0), 3);
        a.joern_ged = a.ged.clone();
        let mut b = a.clone();
        b.tool = "b".into();
        a.status = Some(Statuses {
            ged: MetricStatus::Pass,
            joern_ged: MetricStatus::Pass,
            types: MetricStatus::NotMeasured,
            recompile: MetricStatus::NotMeasured,
            strict: MetricStatus::Pass,
        });
        b.status = Some(Statuses {
            types: MetricStatus::NotApplicable,
            ..a.status.unwrap()
        });
        put(a);
        put(b);
        // g: FreshBench failed for b
        let mut a = row("p", "x86_64", "g", "a", Some(1.0), 3);
        a.joern_ged = a.ged.clone();
        let mut b = row("p", "x86_64", "g", "b", None, 3);
        b.outcome = Outcome::Unscored;
        b.tags = vec!["scorer_panic".into()];
        put(a);
        put(b);
        let s = summarize(&t, 50);
        let (a, b) = (&s.overall["a"], &s.overall["b"]);
        // the unmeasured types of `a` never make it intersection perfect
        assert_eq!(a.intersection_perfect, 0);
        assert_eq!(b.intersection_perfect, 1);
        assert_eq!((a.types_perfect, b.types_perfect), (0, 0));
        assert_eq!(a.status_counts["types"]["not_measured"], 1);
        assert_eq!(b.status_counts["ged"]["infrastructure_error"], 1);
        // partial, per metric and tool; recompile is not part of this table
        assert_eq!(s.partial_metrics["types"]["a"], 1);
        // b's panicked row has no type measurement either; its f row (not
        // applicable) adds nothing
        assert_eq!(s.partial_metrics["types"]["b"], 1);
        assert_eq!(s.partial_metrics["ged"]["b"], 1);
        assert!(!s.partial_metrics.contains_key("recompile"));
        let page = render_index(&s, &Meta::default());
        assert!(page.contains("Partial metrics"), "{page}");
        // nothing to be partial about
        assert!(summarize(&Table::new(), 50).partial_metrics.is_empty());
    }

    #[test]
    fn missing_evidence_and_missing_recompile_are_not_intersection_perfect() {
        use crate::types::TypeScore;
        // CFG agreement on both families
        let base = || {
            let mut r = row("p", "x86_64", "f", "a", Some(0.0), 3);
            r.joern_ged = r.ged.clone();
            r
        };
        let mut reported = base();
        reported.types = Some(TypeScore {
            params_truth: 1,
            params_output: 1,
            params_right: 1,
            perfect: true,
            ..Default::default()
        });
        assert!(reported.intersection_perfect_in(false));
        // types apply (DWARF has a parameter) and the tool said nothing: the
        // scorer records a non-perfect score, so no free pass
        let mut silent = base();
        silent.types = Some(crate::types::compare_evidence(
            &crate::types::Signature {
                params: vec![crate::types::TypeClass::Int(4)],
                ..Default::default()
            },
            &crate::evidence::Evidence::default(),
            crate::types::DataModel::for_arch("x86_64"),
        ));
        assert!(!silent.intersection_perfect_in(false));
        // recompilation part of the evaluation, no result for this row
        assert!(!reported.intersection_perfect_in(true));
        let mut t = Table::new();
        let mut other = row("p", "x86_64", "g", "a", Some(0.0), 3);
        other.joern_ged = other.ged.clone();
        other.recompile = Some(crate::recompile::RecompileScore {
            exact: true,
            ..Default::default()
        });
        for r in [reported, other] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        // f has no recompile result while g has one: only g is perfect
        assert_eq!(summarize(&t, 50).overall["a"].intersection_perfect, 1);
    }

    #[test]
    fn straight_line_sources_are_reported_apart() {
        let mut t = Table::new();
        for r in [
            row("p", "x86_64", "leaf", "a", Some(0.0), 2), // entry -> exit only
            row("p", "x86_64", "loop", "a", Some(3.0), 9),
        ] {
            t.entry(r.key.clone()).or_default().insert("a".into(), r);
        }
        let s = summarize(&t, 50);
        let a = &s.overall["a"];
        assert_eq!((a.rows, a.perfect), (2, 1));
        assert_eq!((a.branching_rows, a.branching_perfect), (1, 0));
        assert_eq!(a.branching_perfect_rate, 0.0);
        assert_eq!(s.by["band"][bands::STRAIGHT_LINE]["a"].perfect, 1);
    }

    /// DecBench #99: a Joern graph rust-joern built after an error inside the
    /// function is counted, beside tree-sitter's `parse_recovered`, and among
    /// the Joern-perfect rows; the Joern perfect count itself does not move.
    #[test]
    fn joern_parse_recovery_is_counted_like_tree_sitter_recovery() {
        let mut t = Table::new();
        for (f, joern, recovered) in [("a", 0.0, true), ("b", 2.0, true), ("c", 0.0, false)] {
            let mut r = row("p", "x86_64", f, "a", Some(0.0), 4);
            r.joern_ged = Some(GedScore {
                value: joern,
                exact: true,
                ..Default::default()
            });
            if recovered {
                r.tags.push(crate::dataset::JOERN_PARSE_RECOVERED.into());
            }
            t.entry(r.key.clone()).or_default().insert("a".into(), r);
        }
        let a = &summarize(&t, 20).overall["a"];
        assert_eq!(
            (a.joern_parse_recovered, a.joern_perfect_parse_recovered),
            (2, 1)
        );
        assert_eq!((a.joern_perfect, a.parse_recovered), (2, 0));
    }

    /// Owner decision 2026-12-03 (DecBench #6, option B): Union over the rows
    /// whose source has control flow is reported beside the headline Union,
    /// which still counts every row.
    #[test]
    fn union_with_control_flow_leaves_straight_line_rows_out_and_the_headline_alone() {
        let mut t = Table::new();
        for r in [
            row("p", "x86_64", "leaf", "a", Some(0.0), 2), // entry -> exit only
            row("p", "x86_64", "loop", "a", Some(0.0), 9),
            row("p", "x86_64", "branch", "a", Some(3.0), 6),
        ] {
            t.entry(r.key.clone()).or_default().insert("a".into(), r);
        }
        let s = summarize(&t, 20);
        let a = &s.overall["a"];
        assert_eq!((a.rows, a.union_perfect), (3, 2));
        assert_eq!((a.branching_rows, a.branching_union_perfect), (2, 1));
        assert_eq!(a.branching_union_rate, 0.5);
        let html = render_index(&s, &Meta::default());
        assert!(html.contains(&format!("<th>{UNION_WITH_CONTROL_FLOW}</th>")));
        assert!(html.contains("<span class=mute>(1/2)</span>"), "{html}");
    }

    /// Owner decision M2-D20: a corpus without a recompile column
    /// (`"recompile": false`) gets a page without it, every other page keeps it
    /// as it was, and header and rows stay aligned either way.
    #[test]
    fn a_corpus_without_recompile_has_no_recompile_columns() {
        let s = summarize(&table(), 20);
        let cols = |html: &str| {
            let t = &html[html.find("<h2 id=auxiliary>").unwrap()..];
            let t = &t[..t.find("</table>").unwrap()];
            let rows: Vec<&str> = t.split("<tr>").skip(1).collect();
            let head = rows[0].matches("<th>").count();
            for r in &rows[1..] {
                assert_eq!(r.matches("<td>").count(), head, "{r}");
            }
            head
        };
        let with = render_index(&s, &Meta::default());
        assert!(with.contains("<th>recompiles</th><th>byte match</th>"));
        assert!(with.contains("including recompilation (byte match)"));
        let x = Extras {
            no_recompile: true,
            ..Default::default()
        };
        let without = render_index_with(&s, &Meta::default(), &x);
        assert!(!without.contains("<th>recompiles</th>"));
        assert!(!without.contains("<th>byte match</th>"));
        assert!(!without.contains("including recompilation"));
        assert_eq!(cols(&with), cols(&without) + 2);
    }

    #[test]
    fn ged_ranges_include_approximate_scores_and_fixed_penalties() {
        let mut t = table();
        for per in t.values_mut() {
            if let Some(g) = per.get_mut("a").and_then(|r| r.ged.as_mut()) {
                if g.value > 0.0 {
                    g.exact = false;
                    g.lower_bound = Some(1.0);
                }
            }
        }
        let s = summarize(&t, 20);
        let a = &s.distance["a"];
        assert_eq!((a.mean_lower_bound, a.mean), (0.5, 2.5));
        assert_eq!((a.median_lower_bound, a.median), (0.5, 2.5));
        // b failed g: not charged into its distance, counted in its coverage
        let b = &s.distance["b<x>"];
        assert_eq!((b.mean_lower_bound, b.mean), (2.0, 2.0));
        assert_eq!((b.unscored, b.coverage), (1, 0.5));
    }

    #[test]
    fn generated_pages_share_dashboard_theme_and_accessible_tables() {
        let s = summarize(&table(), 20);
        let html = render_index(&s, &Meta::default());
        assert!(html.contains("class=topbar"));
        assert!(html.contains("data-theme-toggle"));
        assert!(html.contains("class=table-scroll tabindex=0"));
        assert!(html.contains("id=main-metrics"));
        assert!(html.contains("<!-- publication-nav -->"));
        assert!(html.contains("summary.json"));
        assert!(html.contains("b&lt;x&gt;"));
    }

    #[test]
    fn thousands() {
        assert_eq!(num(0), "0");
        assert_eq!(num(1234567), "1,234,567");
        assert_eq!(num(999), "999");
    }
}
