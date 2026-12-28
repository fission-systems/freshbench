//! Static results site: `index.html`, one `gaps-<tool>.html` per tool, and the
//! same numbers as `summary.json`. Generated from result rows only; no number is
//! written by hand. Output is deterministic: no timestamps, sorted keys, fixed
//! float formatting.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::bands;
use crate::headroom::{self, Headroom};
use crate::i18n::{common, dash, report as tr, sample as sm, Lang, Place};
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
        anyhow::ensure!(
            !report.unreadable_exceeds_limit(),
            "the duplicates report has too many unreadable functions ({}/{}, limit {}%); refusing deduplicated view",
            report.unreadable,
            report.functions,
            crate::clones::MAX_DEDUP_UNREADABLE_PCT,
        );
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

pub(crate) fn pct(x: f64) -> String {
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
/// Official tool marks as CSS data URIs (`assets/tools/tool-logos.css`).
const TOOL_LOGOS_CSS: &str = include_str!("../../../assets/tools/tool-logos.css");
const THEME_JS: &str = include_str!("report-theme.js");
/// The rank basis toggle ([`basis_toggle`]); inert on a page without one.
const BASIS_JS: &str = include_str!("report-basis.js");
/// The copy button of a summary page ([`crate::about::summary_body`]).
const COPY_JS: &str = include_str!("report-copy.js");
/// The index page's tabs ([`crate::dashboard::tabs`]).
const TABS_JS: &str = include_str!("report-tabs.js");
/// The mark in the report pages' top bar: the same file the landing page serves as logo.svg.
const LOGO: &str = include_str!("../../../assets/logo.svg");

fn page(title: &str, meta: &Meta, body: &str, at: &Place, file: &str) -> String {
    let l = at.lang;
    // a page with tabs folds the provenance under them, so no tab ends in it
    let (provenance_open, provenance_close) = if body.contains("data-dash") {
        (
            format!(
                "<details class=\"data foot\" id=provenance><summary>{}</summary>",
                common::PROVENANCE.get(l)
            ),
            "</details>",
        )
    } else {
        (
            format!("<h2 id=provenance>{}</h2>", common::PROVENANCE.get(l)),
            "",
        )
    };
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
        "<!doctype html>\n<html lang={lang}><head><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>{t}</title>{alternates}<style>{CSS}{TOOL_LOGOS_CSS}</style></head><body>\n\
<header class=topbar><div class=shell><a class=brand href=\"index.html\"><span class=brand-mark aria-hidden=true>{LOGO}</span>freshbench</a>\
<nav aria-label=\"{primary}\"><a href=\"index.html\">{leaderboard}</a><a href=\"#provenance\">{provenance}</a><a href=\"#methodology\">{methodology}</a></nav>\
<div class=end>{switcher}<a href=\"https://github.com/fission-systems/freshbench\">GitHub</a>{theme}</div></div></header>\n\
<main class=shell><p class=eyebrow>{eyebrow}</p><h1>{t}</h1><p class=sub id=corpus>{corpus}</p>{lang_note}\n\
<!-- publication-nav -->\n\
<details class=note id=methodology><summary>{method_summary}</summary><p>{method_body}</p></details>\n\
{body}\n{provenance_open}<div class=table-scroll tabindex=0 role=region aria-label=\"{provenance_table}\"><table>{pins}</table></div><ul>{notes}</ul>{provenance_close}\n\
<footer>{footer}</footer>\n</main><script>{THEME_JS}{BASIS_JS}{COPY_JS}{TABS_JS}</script></body></html>\n",
        body = scroll_tables(body, l),
        t = esc(title),
        corpus = esc(&meta.corpus),
        lang_note = lang_note(meta.language, l),
        lang = l.tag(),
        alternates = at.alternates(file),
        switcher = at.switcher(file),
        theme = theme_button(l),
        primary = common::PRIMARY.get(l),
        leaderboard = common::LEADERBOARD.get(l),
        provenance = common::PROVENANCE.get(l),
        provenance_open = provenance_open,
        provenance_close = provenance_close,
        methodology = tr::METHODOLOGY.get(l),
        eyebrow = tr::EYEBROW.get(l),
        method_summary = tr::METHOD_SUMMARY.get(l),
        method_body = tr::METHOD_BODY.get(l),
        provenance_table = tr::PROVENANCE_TABLE.get(l),
        footer = tr::FOOTER.get(l),
    )
}

/// Every table of a page body in a focusable horizontal scroller.
fn scroll_tables(body: &str, l: Lang) -> String {
    body.replace(
        "<table>",
        &format!(
            "<div class=table-scroll tabindex=0 role=region aria-label=\"{}\"><table>",
            common::METRIC_TABLE.get(l)
        ),
    )
    .replace("</table>", "</table></div>")
}

/// The theme button; `report-theme.js` sets its label from the two data
/// attributes, so the page's language decides the label.
fn theme_button(l: Lang) -> String {
    format!(
        "<button type=button class=theme-toggle data-theme-toggle data-light=\"{}\" data-dark=\"{}\" hidden>{}</button>",
        common::LIGHT_MODE.get(l),
        common::DARK_MODE.get(l),
        common::THEME.get(l)
    )
}

/// What a table of a language other than C says about itself: its reference
/// graph is that language's own, so its numbers are read within the table and
/// never against another language's (empty for C: the headline table's page
/// is unchanged).
fn lang_note(l: crate::language::Language, ui: Lang) -> String {
    if l.is_c() {
        return String::new();
    }
    format!(
        "<p class=sub>{}</p>",
        tr::LANG_NOTE.fill(ui, &[&esc(l.as_str())])
    )
}

/// A self-contained page for a section next to the leaderboard (the sample
/// set): the site's theme and chrome, a nav that leads back to the official
/// leaderboard one level up, and no leaderboard content. `body` is trusted
/// HTML built by the caller from escaped values.
pub fn section_page(title: &str, body: &str) -> String {
    section_page_at(title, body, &Place::english())
}

/// [`section_page`] in the language of `at`, for page `index.html`.
pub fn section_page_at(title: &str, body: &str, at: &Place) -> String {
    section_page_named(
        title,
        body,
        at,
        sm::NAV.get(at.lang),
        sm::FOOTER.get(at.lang),
    )
}

/// [`section_page_at`] for any section: `section` names it in the nav and
/// `footer` closes the page (both already in the page's language).
pub fn section_page_named(
    title: &str,
    body: &str,
    at: &Place,
    section: &str,
    footer: &str,
) -> String {
    section_page_file(title, body, at, section, footer, "index.html")
}

/// [`section_page_named`] for the section's page `file` (its about and
/// summary pages next to `index.html`).
pub fn section_page_file(
    title: &str,
    body: &str,
    at: &Place,
    section: &str,
    footer: &str,
    file: &str,
) -> String {
    let l = at.lang;
    format!(
        "<!doctype html>\n<html lang={lang}><head><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>{t}</title>{alternates}<style>{CSS}{TOOL_LOGOS_CSS}</style></head><body>\n\
<header class=topbar><div class=shell><a class=brand href=\"../index.html\"><span class=brand-mark aria-hidden=true>{LOGO}</span>freshbench</a>\
<nav aria-label=\"{primary}\"><a href=\"../index.html\">{leaderboard}</a><a href=\"../index.html#corpus\">{corpus}</a>\
<a href=\"../index.html#methodology\">{methodology}</a><a href=\"index.html\"{current}>{section}</a></nav>\
<div class=end>{switcher}<a href=\"https://github.com/fission-systems/freshbench\">GitHub</a>{theme}</div></div></header>\n\
<main class=shell>{body}\n\
<footer>{footer}</footer>\n</main><script>{THEME_JS}{BASIS_JS}{COPY_JS}{TABS_JS}</script></body></html>\n",
        t = esc(title),
        body = scroll_tables(body, l),
        lang = l.tag(),
        alternates = at.alternates(file),
        switcher = at.switcher(file),
        current = if file == "index.html" {
            " aria-current=page"
        } else {
            ""
        },
        theme = theme_button(l),
        primary = common::PRIMARY.get(l),
        leaderboard = common::LEADERBOARD.get(l),
        corpus = common::CORPUS.get(l),
        methodology = tr::METHODOLOGY.get(l),
    )
}

pub fn dim_table(s: &Summary, dim: &str, order: &[&str], l: Lang) -> String {
    dim_table_with(s, dim, order, l, false)
}

/// [`dim_table`]; `heat` shades each cell by its rate against the table's
/// highest.
fn dim_table_with(s: &Summary, dim: &str, order: &[&str], l: Lang, heat: bool) -> String {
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
    let top = m
        .values()
        .flat_map(|cells| cells.values().map(|c| c.rate()))
        .fold(0.0, f64::max);
    let mut h = String::from("<table><tr><th></th>");
    for t in &s.tools {
        let _ = write!(h, "<th>{}</th>", esc(t));
    }
    let _ = write!(h, "<th>{}</th></tr>", tr::ROWS.get(l));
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
                    let shade = if heat {
                        let share = if top > 0.0 { c.rate() / top } else { 0.0 };
                        format!(" class=heat style=\"--v:{share:.2}\"")
                    } else {
                        String::new()
                    };
                    let _ = write!(h, "<td{shade}>{}{range}</td>", pct(c.rate()));
                }
                None => h += "<td class=mute>-</td>",
            }
        }
        let _ = write!(h, "<td class=mute>{}</td></tr>", num(rows));
    }
    h + "</table>"
}

/// The rows a GED rank is over. `Scored`, the leaderboard's: the rows each
/// tool scored. `Common`: the rows every tool of the table scored
/// (`Summary::common_rows`), the same functions for every tool, but only
/// those every tool could score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankBasis {
    Scored,
    Common,
}

impl RankBasis {
    /// The `data-basis` value of this basis' view.
    pub fn name(self) -> &'static str {
        match self {
            RankBasis::Scored => "scored",
            RankBasis::Common => "common",
        }
    }

    /// The tool's (mean, mean lower bound) on this basis; None when it has
    /// none (nothing scored, or no common row).
    fn mean(self, s: &Summary, d: &Distance) -> Option<(f64, f64)> {
        match self {
            _ if d.scored == 0 => None,
            RankBasis::Scored => Some((d.mean, d.mean_lower_bound)),
            RankBasis::Common if s.common_rows == 0 => None,
            RankBasis::Common => Some((d.common_mean, d.common_mean_lower_bound)),
        }
    }
}

/// Tools by mean distance, best first; a tool that scored nothing last.
pub fn distance_order(s: &Summary) -> Vec<&String> {
    distance_order_on(s, RankBasis::Scored)
}

/// [`distance_order`] on `basis`; a tool without a mean on it last.
pub fn distance_order_on(s: &Summary, basis: RankBasis) -> Vec<&String> {
    let mut order: Vec<&String> = s.tools.iter().collect();
    order.sort_by(|a, b| {
        let d = |t: &String| {
            s.distance
                .get(t)
                .and_then(|d| basis.mean(s, d))
                .map_or(f64::MAX, |m| m.0)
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
    distance_ranks_on(s, RankBasis::Scored)
}

/// [`distance_ranks`] on `basis`: over the common rows, the mean over them
/// and its lower bound, with the same overlap rule. Empty when no tool has a
/// mean on `basis`.
pub fn distance_ranks_on(s: &Summary, basis: RankBasis) -> BTreeMap<String, (usize, bool)> {
    let ranked: BTreeMap<&String, (f64, f64)> = s
        .distance
        .iter()
        .filter_map(|(t, d)| basis.mean(s, d).map(|m| (t, m)))
        .collect();
    let means: Vec<(String, f64)> = ranked.iter().map(|(t, m)| ((*t).clone(), -m.0)).collect();
    let ranks = value_ranks(&means);
    ranked
        .iter()
        .map(|(&t, &(mean, lower))| {
            let k = ranks[t].0;
            let overlaps = ranked.iter().any(|(&u, &(e_mean, e_lower))| {
                let j = ranks[u].0;
                u != t && (j + 1 == k || k + 1 == j || j == k) && e_lower <= mean && lower <= e_mean
            });
            (t.clone(), (k, overlaps))
        })
        .collect()
}

/// The toggle between a page's two rank views, with the note on what the
/// common rows leave out (shown with the common view); empty when no row was
/// scored by every tool, so there is no second view. Hidden until
/// `report-basis.js` shows it.
pub fn basis_toggle(common_rows: u64, l: Lang) -> String {
    if common_rows == 0 {
        return String::new();
    }
    format!(
        "<div class=basis-toggle data-basis-toggle role=group aria-label=\"{g}\" hidden><span class=mute>{g}</span>\
<button type=button data-basis-set=scored aria-pressed=true>{a}</button>\
<button type=button data-basis-set=common aria-pressed=false>{b}</button></div>\
<p class=mute data-basis=common hidden>{note}</p>",
        g = common::BASIS_GROUP.get(l),
        a = common::BASIS_SCORED.get(l),
        b = common::BASIS_COMMON.fill(l, &[&num(common_rows)]),
        note = common::BASIS_NOTE.get(l),
    )
}

/// `html` as the view of `basis`: the leaderboard's shown, the common-rows
/// one hidden until chosen.
pub fn basis_view(basis: RankBasis, html: &str) -> String {
    match basis {
        RankBasis::Scored => format!("<div data-basis=scored>{html}</div>"),
        RankBasis::Common => format!("<div data-basis=common hidden>{html}</div>"),
    }
}

/// A [`distance_ranks`] entry as the rank cell shows it: the rank, `≈` when
/// a neighbour's bound range overlaps, `-` for a tool without one.
pub fn distance_rank_cell(r: Option<&(usize, bool)>, l: Lang) -> String {
    match r {
        Some((k, true)) => format!(
            "{k} <span class=mute title=\"{}\">≈</span>",
            tr::OVERLAP_TITLE.get(l)
        ),
        Some((k, false)) => k.to_string(),
        None => "-".into(),
    }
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

/// Every tool of the function-boundaries track, boundary-only tools
/// included, sorted by name.
fn boundary_tools(x: &Extras) -> Vec<String> {
    let Some(bs) = &x.boundaries else {
        return Vec::new();
    };
    let mut tools: Vec<String> = bs
        .overall
        .keys()
        .filter_map(|k| k.rsplit_once(' ').map(|(t, _)| t.to_string()))
        .collect();
    tools.sort();
    tools.dedup();
    tools
}

fn boundaries_heading(l: Lang) -> String {
    format!(
        "<h2 id=boundaries>{}</h2><!--about--><p class=mute>{}</p><!--/about-->",
        tr::BOUNDARIES_H.get(l),
        tr::BOUNDARIES_P.get(l)
    )
}

/// The function-boundaries table, ranked by start F1 without unwind tables.
fn boundaries_table(x: &Extras, l: Lang) -> String {
    let Some(bs) = &x.boundaries else {
        return String::new();
    };
    let tools = boundary_tools(x);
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
    let mut b = String::from("<table><tr>");
    for h in [
        tr::RANK,
        tr::TOOL,
        tr::START_F1_NO_UNWIND,
        tr::PRECISION,
        tr::RECALL,
        tr::ENDS,
        tr::START_F1_AS_BUILT,
        tr::ENDS_AS_BUILT,
        tr::BINARIES_FAILED,
    ] {
        let _ = write!(b, "<th>{}</th>", h.get(l));
    }
    b += "</tr>";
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

/// The boundary track's rates as charts, one panel per column of
/// [`boundaries_table`] that is not already in the overview.
fn boundaries_panels(x: &Extras, l: Lang) -> String {
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    let Some(bs) = &x.boundaries else {
        return String::new();
    };
    let tools = boundary_tools(x);
    if tools.is_empty() {
        return String::new();
    }
    type Value = fn(&crate::boundaries::Rates) -> f64;
    let specs: [(&str, crate::i18n::Text, &str, Value); 5] = [
        ("boundary-precision", dash::BOUNDARY_PRECISION, "%", |r| {
            r.start_precision
        }),
        ("boundary-recall", dash::BOUNDARY_RECALL, "%", |r| {
            r.start_recall
        }),
        ("boundary-ends", dash::BOUNDARY_ENDS, "%", |r| r.exact_rate),
        (
            "boundary-start-as-built",
            dash::BOUNDARY_START_AS_BUILT,
            "F1",
            |r| r.start_f1,
        ),
        (
            "boundary-ends-as-built",
            dash::BOUNDARY_ENDS_AS_BUILT,
            "%",
            |r| r.exact_rate,
        ),
    ];
    let panels: Vec<String> = specs
        .into_iter()
        .map(|(id, title, unit, value)| {
            let variant = if id.ends_with("as-built") {
                "as-built"
            } else {
                "no-unwind"
            };
            let mut bars: Vec<Bar> = tools
                .iter()
                .map(|t| {
                    let v = bs.overall.get(&format!("{t} {variant}")).map(value);
                    Bar {
                        tool: t.clone(),
                        value: v,
                        interval: None,
                        label: v
                            .map(|v| {
                                if unit == "%" {
                                    pct(v)
                                } else {
                                    format!("{v:.3}")
                                }
                            })
                            .unwrap_or_default(),
                    }
                })
                .collect();
            glance::best_first(&mut bars, Better::Higher);
            glance::panel(&Panel {
                id: id.into(),
                title: title.get(l).into(),
                unit: if unit == "%" {
                    gx::UNIT_PCT.get(l).into()
                } else {
                    unit.into()
                },
                better: Better::Higher,
                better_text: gx::HIGHER.get(l).into(),
                na_text: gx::NA.get(l).into(),
                link: None,
                max: 1.0,
                bars,
                view: None,
            })
        })
        .collect();
    glance::grid(&panels)
}

/// Function boundaries for every tool that took part, boundary-only tools
/// included, ranked by start F1 without unwind tables (with them, the
/// tables hand every boundary out on x86-64 and AArch64).
/// The function-boundaries section, ranked by start F1 without unwind
/// tables: the leaderboard's and the sample page's.
pub fn boundaries_section(x: &Extras, l: Lang) -> String {
    let table = boundaries_table(x, l);
    if table.is_empty() {
        return String::new();
    }
    boundaries_heading(l) + &table
}

/// The main metrics: GED distance, function boundaries, and cost.
fn render_main(s: &Summary, x: &Extras, l: Lang) -> String {
    let mut b = format!(
        "<h2 id=main-metrics>{}</h2><!--about--><p class=mute>{}</p><p class=mute>{}</p><!--/about-->",
        tr::MAIN_H.get(l),
        tr::MAIN_P.get(l),
        tr::NOTATION.get(l)
    );
    let cov_ranks = coverage_ranks(s);
    // one view of the table: its order and ranks on `basis`; the column that
    // tests a tool against the next one is the leaderboard order's, so only
    // that view has it
    let view = |basis: RankBasis| -> (Vec<&String>, String) {
        let ranks = distance_ranks_on(s, basis);
        let rank = |t: &String| distance_rank_cell(ranks.get(t), l);
        let with_next = basis == RankBasis::Scored;
        let order = distance_order_on(s, basis);
        let mut b = String::from("<table><tr>");
        for h in [
            tr::RANK.get(l).to_string(),
            tr::TOOL.get(l).to_string(),
            tr::GED_SCORED.get(l).to_string(),
            tr::COVERAGE.get(l).to_string(),
            tr::ON_COMMON.fill(l, &[&num(s.common_rows)]),
            tr::WITH_CF.get(l).to_string(),
            tr::START_F1_AS_BUILT.get(l).to_string(),
            tr::START_F1_NO_UNWIND.get(l).to_string(),
            tr::ENDS_NO_UNWIND.get(l).to_string(),
            tr::COST_CPU.get(l).to_string(),
            tr::PEAK_MEMORY.get(l).to_string(),
            tr::LINE_MAPPINGS.get(l).to_string(),
        ] {
            let _ = write!(b, "<th>{h}</th>");
            if with_next && h == tr::WITH_CF.get(l) {
                let _ = write!(b, "<th>{}</th>", tr::DELTA_NEXT.get(l));
            }
        }
        b += "</tr>";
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
<td>{ged}</td><td>{} <span class=mute>rank {} · {}/{}</span></td><td>{common}</td><td>{branching}</td>{next}\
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
            next = if with_next {
                format!("<td>{}</td>", crate::intervals::next_cell_in(s, &order, t, l))
            } else {
                String::new()
            },
        );
        }
        b += "</table>";
        (order, b)
    };
    let (order, scored) = view(RankBasis::Scored);
    if s.common_rows > 0 {
        b += &basis_view(RankBasis::Scored, &scored);
        b += &basis_view(RankBasis::Common, &view(RankBasis::Common).1);
    } else {
        b += &scored;
    }
    b += &crate::intervals::render_in(s, &order, l);
    if s.distance_unmeasured > 0 {
        let _ = write!(
            b,
            "<p class=mute>{}</p>",
            tr::UNMEASURED_P.fill(l, &[&num(s.distance_unmeasured)])
        );
    }
    b
}

/// What each tool cost, as a table.
fn render_cost(x: &Extras, l: Lang) -> String {
    let mut b = String::new();
    if let Some(sp) = &x.speed {
        let _ = write!(
            b,
            "<h3 id=cost>{}</h3><!--about--><p class=mute>{}</p><!--/about--><table><tr>",
            tr::COST_H.get(l),
            tr::COST_P.get(l)
        );
        for h in [
            tr::TRACK,
            tr::TOOL,
            tr::BINARIES,
            tr::FUNCTIONS,
            tr::CPU_MS_FN,
            tr::MEDIAN_CPU,
            tr::P90,
            tr::MAX,
            tr::MEDIAN_MEMORY,
            tr::PEAK_MEMORY,
            tr::FAILED_CALLS,
        ] {
            let _ = write!(b, "<th>{}</th>", h.get(l));
        }
        b += "</tr>";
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

/// The recovery heading and the explanation that is moved to the about page.
fn recovery_heading(data: &str, l: Lang) -> String {
    format!(
        "<h2 id=recovery>{}</h2><!--about--><p class=mute>{}</p><!--/about-->",
        tr::RECOVERY_H.get(l),
        tr::RECOVERY_P.fill(l, &[data])
    )
}

/// The recovery table, one row per tool, with the counts in their cells.
fn recovery_table(s: &Summary, l: Lang) -> String {
    let mut b = String::from("<table><tr>");
    for h in [
        tr::TOOL,
        tr::CONSTANTS_RECALL,
        tr::PRECISION,
        tr::STRINGS_RECALL,
        tr::PRECISION,
        tr::IMPORTED_CALLS,
        tr::CALL_ARGS,
        tr::MEMBER_ACCESSES,
        tr::ARITY,
        tr::PARAM_TYPES,
        tr::RETURN_TYPE,
    ] {
        let _ = write!(b, "<th>{}</th>", h.get(l));
    }
    b += "</tr>";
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

/// The recovery table's rates as charts, best first on each metric.
fn recovery_panels(s: &Summary, l: Lang) -> String {
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    let order: Vec<&String> = s.tools.iter().collect();
    if order.is_empty() {
        return String::new();
    }
    type Value = fn(&ToolSummary) -> Option<f64>;
    let specs: [(&str, crate::i18n::Text, Value); 10] = [
        ("rec-constants-recall", tr::CONSTANTS_RECALL, |o| {
            o.recovery.get("constants").and_then(|r| r.recall)
        }),
        (
            "rec-constants-precision",
            dash::REC_CONSTANTS_PRECISION,
            |o| o.recovery.get("constants").and_then(|r| r.precision),
        ),
        ("rec-strings-recall", tr::STRINGS_RECALL, |o| {
            o.recovery.get("strings").and_then(|r| r.recall)
        }),
        ("rec-strings-precision", dash::REC_STRINGS_PRECISION, |o| {
            o.recovery.get("strings").and_then(|r| r.precision)
        }),
        ("rec-imported-calls", tr::IMPORTED_CALLS, |o| {
            o.recovery.get("calls").and_then(|r| r.recall)
        }),
        ("rec-call-args", tr::CALL_ARGS, |o| {
            o.recovery.get("call_args").and_then(|r| r.recall)
        }),
        ("rec-member-accesses", tr::MEMBER_ACCESSES, |o| {
            o.recovery.get("members").and_then(|r| r.recall)
        }),
        ("rec-arity", tr::ARITY, |o| {
            (o.types_rows > 0).then(|| o.arity_right as f64 / o.types_rows as f64)
        }),
        ("rec-param-types", tr::PARAM_TYPES, |o| {
            (o.types_rows > 0).then(|| o.params_right_all as f64 / o.types_rows as f64)
        }),
        ("rec-return-type", tr::RETURN_TYPE, |o| {
            (o.return_rows > 0).then(|| o.return_right as f64 / o.return_rows as f64)
        }),
    ];
    let panels: Vec<String> = specs
        .into_iter()
        .map(|(id, title, value)| {
            let mut bars: Vec<Bar> = order
                .iter()
                .map(|t| {
                    let v = s.overall.get(*t).filter(|o| o.rows > 0).and_then(value);
                    Bar {
                        tool: t.to_string(),
                        value: v,
                        interval: None,
                        label: v.map(pct).unwrap_or_default(),
                    }
                })
                .collect();
            glance::best_first(&mut bars, Better::Higher);
            glance::panel(&Panel {
                id: id.into(),
                title: title.get(l).into(),
                unit: gx::UNIT_PCT.get(l).into(),
                better: Better::Higher,
                better_text: gx::HIGHER.get(l).into(),
                na_text: gx::NA.get(l).into(),
                link: None,
                max: 1.0,
                bars,
                view: None,
            })
        })
        .collect();
    glance::grid(&panels)
}

/// What the source prints that the output kept, and the signature split
/// into its parts.
/// `data` is the page's data file, which has the counts.
pub fn render_recovery(s: &Summary, l: Lang, data: &str) -> String {
    recovery_heading(data, l) + &recovery_table(s, l)
}

/// Quality against cost: each tool's mean GED distance on the rows every
/// tool scored (lower is better) against its decompile CPU time per
/// function, on a log scale. A tool no
/// other tool beats on both is on the front.
/// The box a scatter label takes, `(x0, y0, x1, y1)`, from its text anchor.
fn label_box(x: f64, y: f64, end: bool, text: &str) -> (f64, f64, f64, f64) {
    let wide = 6.6 * text.chars().count() as f64;
    let x0 = if end { x - wide } else { x };
    (x0, y - 11.0, x0 + wide, y + 3.0)
}

/// Where each point's label goes, `(x, baseline, anchored at its end)`: the
/// first place around the point that covers no point and no earlier label and
/// stays inside the chart, else above and to the right.
fn place_labels(points: &[(f64, f64, &str)], w: f64, h: f64) -> Vec<(f64, f64, bool)> {
    let hit = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| {
        a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
    };
    let mut taken: Vec<_> = points
        .iter()
        .map(|p| (p.0 - 6.0, p.1 - 6.0, p.0 + 6.0, p.1 + 6.0))
        .collect();
    points
        .iter()
        .map(|&(px, py, text)| {
            let at = [-6.0, 14.0, -21.0, 29.0, -36.0, 44.0]
                .into_iter()
                .flat_map(|dy| [(px + 8.0, py + dy, false), (px - 8.0, py + dy, true)])
                .find(|&(x, y, end)| {
                    let b = label_box(x, y, end, text);
                    b.0 >= 0.0
                        && b.1 >= 0.0
                        && b.2 <= w
                        && b.3 <= h
                        && !taken.iter().any(|&t| hit(t, b))
                })
                .unwrap_or((px + 8.0, py - 6.0, false));
            taken.push(label_box(at.0, at.1, at.2, text));
            at
        })
        .collect()
}

fn render_pareto(s: &Summary, x: &Extras, l: Lang) -> String {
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
    let (w, h, pad) = (1040.0, 360.0, 48.0);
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
        "<h3 id=pareto>{}</h3><p class=mute>{}</p>",
        tr::PARETO_H.get(l),
        tr::PARETO_P.fill(
            l,
            &[&if common {
                tr::PARETO_COMMON.fill(l, &[&num(s.common_rows)])
            } else {
                tr::PARETO_OWN.get(l).to_string()
            }]
        )
    );
    let _ = write!(
        b,
        "<div class=table-scroll><svg viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=img aria-label=\"{aria}\" style=\"font:12px var(--sans);max-width:100%;height:auto\">\
<line x1=\"{pad}\" y1=\"{yb}\" x2=\"{xr}\" y2=\"{yb}\" stroke=\"var(--line)\"/><line x1=\"{pad}\" y1=\"{pad}\" x2=\"{pad}\" y2=\"{yb}\" stroke=\"var(--line)\"/>\
<text x=\"{xm}\" y=\"{yl}\" fill=\"var(--mute)\" text-anchor=middle>{axis_cost}</text>\
<text x=\"14\" y=\"{ym}\" fill=\"var(--mute)\" text-anchor=middle transform=\"rotate(-90 14 {ym})\">{axis_distance}</text>",
        yb = h - pad,
        xr = w - pad,
        xm = w / 2.0,
        yl = h - 10.0,
        ym = h / 2.0,
        aria = tr::PARETO_ARIA.get(l),
        axis_cost = tr::AXIS_COST.get(l),
        axis_distance = tr::AXIS_DISTANCE.get(l),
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
    let labels: Vec<String> = pts
        .iter()
        .map(|p| {
            let coverage = s.distance.get(p.0).map_or(0.0, |d| d.coverage);
            format!("{} \u{b7} {}", p.0, pct(coverage))
        })
        .collect();
    let marks: Vec<(f64, f64, &str)> = pts
        .iter()
        .zip(&labels)
        .map(|(p, t)| (px(p.1), py(p.2), t.as_str()))
        .collect();
    for (p, (&(cx, cy, label), (tx, ty, end))) in
        pts.iter().zip(marks.iter().zip(place_labels(&marks, w, h)))
    {
        let _ = write!(
            b,
            "<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"5\" fill=\"{}\" stroke=\"var(--acc)\" stroke-width=\"1.5\"><title>{}: {:.1} ms, {:.1}</title></circle>\
<text x=\"{tx:.1}\" y=\"{ty:.1}\" fill=\"var(--fg)\"{}>{}</text>",
            if front(p) { "var(--acc)" } else { "var(--surface)" },
            esc(p.0),
            p.1,
            p.2,
            if end { " text-anchor=end" } else { "" },
            esc(label)
        );
    }
    b += "</svg></div>";
    b
}

/// A note under the metrics table for every metric some tool has rows
/// without a measurement for (`not_measured`: a truth gap or a step that was
/// not run; `infrastructure_error`: FreshBench failed). Those rows are never
/// counted as perfect; the rate of such a metric is over a partial population.
pub fn render_partial(s: &Summary, l: Lang) -> String {
    if s.partial_metrics.is_empty() {
        return String::new();
    }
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
    format!(
        "<p class=mute>{}</p>",
        tr::PARTIAL_P.fill(l, &[&parts.join("; ")])
    )
}

pub fn render_index(s: &Summary, meta: &Meta) -> String {
    render_index_with(s, meta, &Extras::default())
}

pub fn render_index_with(s: &Summary, meta: &Meta, x: &Extras) -> String {
    render_index_at(s, meta, x, &Place::english())
}

/// The index page in the language of `at`; the text that explains its
/// tables is on its about page ([`index_pages_at`]).
pub fn render_index_at(s: &Summary, meta: &Meta, x: &Extras, at: &Place) -> String {
    index_pages_at(s, meta, x, at).0
}

/// The title of the report's pages.
fn report_title(meta: &Meta, l: Lang) -> &str {
    if meta.title.is_empty() {
        tr::DEFAULT_TITLE.get(l)
    } else {
        &meta.title
    }
}

/// The clustered-bootstrap estimates with their 95% intervals as charts:
/// micro and macro, resampling functions and projects.
fn uncertainty_panels(s: &Summary, order: &[&String], l: Lang) -> String {
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    if s.clustered.resamples == 0 || order.is_empty() {
        return String::new();
    }
    let any = s.clustered.function.tools.values().any(|i| {
        i.micro_mean.is_some()
            || i.macro_mean.is_some()
            || i.micro_perfect.is_some()
            || i.macro_perfect.is_some()
    }) || s
        .clustered
        .project
        .tools
        .values()
        .any(|i| i.macro_mean.is_some() || i.macro_perfect.is_some());
    if !any {
        return String::new();
    }
    type Value = fn(&crate::intervals::ToolIntervals) -> Option<crate::intervals::Interval>;
    let specs: [(&str, crate::i18n::Text, bool, bool, Value); 6] = [
        ("unc-mean-micro", dash::UNC_MEAN_MICRO, false, false, |i| {
            i.micro_mean
        }),
        (
            "unc-mean-function",
            dash::UNC_MEAN_FUNCTION,
            false,
            false,
            |i| i.macro_mean,
        ),
        (
            "unc-mean-project",
            dash::UNC_MEAN_PROJECT,
            true,
            false,
            |i| i.macro_mean,
        ),
        (
            "unc-perfect-micro",
            dash::UNC_PERFECT_MICRO,
            false,
            true,
            |i| i.micro_perfect,
        ),
        (
            "unc-perfect-function",
            dash::UNC_PERFECT_FUNCTION,
            false,
            true,
            |i| i.macro_perfect,
        ),
        (
            "unc-perfect-project",
            dash::UNC_PERFECT_PROJECT,
            true,
            true,
            |i| i.macro_perfect,
        ),
    ];
    let panels: Vec<String> = specs
        .into_iter()
        .map(|(id, title, project, perfect, value)| {
            let view = if project {
                &s.clustered.project
            } else {
                &s.clustered.function
            };
            let mut bars: Vec<Bar> = order
                .iter()
                .map(|t| {
                    let iv = view.tools.get(*t).and_then(value);
                    let est = iv.map(|i| i.est);
                    Bar {
                        tool: t.to_string(),
                        value: est,
                        interval: iv.map(|i| (i.lo, i.hi)),
                        label: est
                            .map(|v| if perfect { pct(v) } else { format!("{v:.2}") })
                            .unwrap_or_default(),
                    }
                })
                .collect();
            let max = if perfect {
                1.0
            } else {
                bars.iter()
                    .filter_map(|b| b.interval.map(|i| i.1).or(b.value))
                    .fold(0.0, f64::max)
            };
            let better = if perfect {
                Better::Higher
            } else {
                Better::Lower
            };
            glance::best_first(&mut bars, better);
            glance::panel(&Panel {
                id: id.into(),
                title: title.get(l).into(),
                unit: if perfect {
                    gx::UNIT_PCT.get(l).into()
                } else {
                    gx::UNIT_EDITS.get(l).into()
                },
                better,
                better_text: match better {
                    Better::Higher => gx::HIGHER,
                    Better::Lower => gx::LOWER,
                }
                .get(l)
                .into(),
                na_text: gx::NA.get(l).into(),
                link: None,
                max,
                bars,
                view: None,
            })
        })
        .collect();
    glance::grid(&panels)
}

/// The ranking as a chart on both bases, the neighbours' differences, and the
/// main table behind a click.
fn rank_tab(s: &Summary, x: &Extras, l: Lang) -> String {
    use crate::dashboard::{details, differences, ranking, Diff, RankLabels, RankRow};
    let labels = RankLabels {
        chart: dash::RANK_ARIA.get(l),
        tool: tr::TOOL.get(l),
        distance: dash::DISTANCE.get(l),
        coverage: dash::COVERAGE.get(l),
        perfect: dash::PERFECT.get(l),
    };
    // one axis for both views, so switching does not rescale the bars
    let max = s
        .distance
        .values()
        .filter(|d| d.scored > 0)
        .flat_map(|d| [Some(d.mean), (s.common_rows > 0).then_some(d.common_mean)])
        .flatten()
        .fold(0.0, f64::max);
    let view = |basis: RankBasis| -> String {
        let ranks = distance_ranks_on(s, basis);
        let rows: Vec<RankRow> = distance_order_on(s, basis)
            .into_iter()
            .map(|t| {
                let d = s.distance.get(t).cloned().unwrap_or_default();
                let mean = basis.mean(s, &d);
                RankRow {
                    tool: t.clone(),
                    rank: match ranks.get(t) {
                        Some((k, true)) => format!("{k} \u{2248}"),
                        Some((k, false)) => k.to_string(),
                        None => "-".into(),
                    },
                    lo: mean.map_or(0.0, |m| m.1),
                    hi: mean.map_or(0.0, |m| m.0),
                    scored: if mean.is_some() { d.scored } else { 0 },
                    rows: d.rows,
                    coverage: d.coverage,
                    perfect: s.overall.get(t).map(|o| o.perfect_rate),
                }
            })
            .collect();
        ranking(
            &rows,
            max,
            basis.name(),
            basis == RankBasis::Common,
            &labels,
        )
    };
    let mut b = basis_toggle(s.common_rows, l);
    // marked for the landing page, which copies this block (ci/assemble_landing.py)
    let _ = write!(
        b,
        "<!-- ranking -->{}<!-- /ranking -->",
        view(RankBasis::Scored)
    );
    if s.common_rows > 0 {
        b += &view(RankBasis::Common);
    }
    let _ = write!(b, "<p class=\"mute caveat\">{}</p>", dash::CAVEAT.get(l));

    // each tool against the one ranked next, on the rows both scored
    let order: Vec<&String> = distance_order(s)
        .into_iter()
        .filter(|t| s.distance.get(*t).is_some_and(|d| d.scored > 0))
        .collect();
    let diffs: Vec<Diff> = order
        .windows(2)
        .filter_map(|w| {
            let d = s.clustered.function.pair(w[0], w[1])?.mean_diff?;
            let order = crate::intervals::neighbour_order(s, w[0], w[1]);
            Some(Diff {
                a: w[0].clone(),
                b: w[1].clone(),
                est: d.est,
                lo: d.lo,
                hi: d.hi,
                verdict: match order {
                    Some(crate::intervals::Order::Separated) => dash::DIFF_SEPARATED,
                    Some(crate::intervals::Order::Reversed) => dash::DIFF_REVERSED,
                    _ => dash::DIFF_NOT_SEPARATED,
                }
                .get(l)
                .into(),
                apart: order == Some(crate::intervals::Order::Separated),
            })
        })
        .collect();
    if !diffs.is_empty() {
        let _ = write!(
            b,
            "<h2 id=differences>{}</h2><p class=mute>{}</p>{}",
            dash::DIFF_H.get(l),
            dash::DIFF_P.get(l),
            differences(&diffs, dash::DIFF_H.get(l))
        );
    }
    let unc = uncertainty_panels(s, &order, l);
    if !unc.is_empty() {
        let _ = write!(
            b,
            "<h2 id=uncertainty-charts>{}</h2><p class=mute>{}</p>{unc}",
            tr::UNCERTAINTY_H.get(l),
            dash::UNCERTAINTY_P.get(l),
        );
    }
    b += &details(dash::SHOW_TABLE.get(l), &render_main(s, x, l));
    let _ = write!(b, "<p class=mute>{}</p>", tr::PER_TOOL_P.get(l));
    b
}

/// The share of output lines with a valid instruction mapping, over the
/// tool's rows, as a chart. The same fraction the main table prints.
fn line_mappings_panel(s: &Summary, order: &[&String], l: Lang) -> Option<String> {
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    if order.is_empty() {
        return None;
    }
    let mut bars: Vec<Bar> = order
        .iter()
        .map(|t| {
            let o = s.overall.get(*t).filter(|o| o.rows > 0);
            let v = o.map(|o| o.mapped_lines as f64 / o.code_lines.max(1) as f64);
            Bar {
                tool: t.to_string(),
                value: v,
                interval: None,
                label: v.map(pct).unwrap_or_default(),
            }
        })
        .collect();
    glance::best_first(&mut bars, Better::Higher);
    Some(glance::panel(&Panel {
        id: "line-mappings".into(),
        title: dash::MAPPINGS_COVERAGE.get(l).into(),
        unit: gx::UNIT_PCT.get(l).into(),
        better: Better::Higher,
        better_text: gx::HIGHER.get(l).into(),
        na_text: gx::NA.get(l).into(),
        link: Some(("#main-metrics".into(), gx::SEE_TABLE.get(l).into())),
        max: 1.0,
        bars,
        view: None,
    }))
}

/// Mean GED over the rows whose source has control flow, as a chart.
fn control_flow_distance_panel(s: &Summary, order: &[&String], l: Lang) -> Option<String> {
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    let mut bars: Vec<Bar> = order
        .iter()
        .map(|t| {
            let d = s.distance.get(*t).filter(|d| d.branching_scored > 0);
            let v = d.map(|d| d.branching_mean);
            Bar {
                tool: t.to_string(),
                value: v,
                interval: None,
                label: d
                    .map(|d| {
                        if d.branching_mean_lower_bound < d.branching_mean {
                            format!(
                                "{:.1}\u{2013}{:.1}",
                                d.branching_mean_lower_bound, d.branching_mean
                            )
                        } else {
                            format!("{:.1}", d.branching_mean)
                        }
                    })
                    .unwrap_or_default(),
            }
        })
        .collect();
    if !bars.iter().any(|b| b.value.is_some()) {
        return None;
    }
    let max = bars.iter().filter_map(|b| b.value).fold(0.0, f64::max);
    glance::best_first(&mut bars, Better::Lower);
    Some(glance::panel(&Panel {
        id: "ged-cf".into(),
        title: dash::MEAN_GED_CF.get(l).into(),
        unit: gx::UNIT_EDITS.get(l).into(),
        better: Better::Lower,
        better_text: gx::LOWER.get(l).into(),
        na_text: gx::NA.get(l).into(),
        link: Some(("#main-metrics".into(), gx::SEE_TABLE.get(l).into())),
        max,
        bars,
        view: None,
    }))
}

/// The other quality metrics as charts, their tables behind a click.
fn quality_tab(s: &Summary, meta: &Meta, x: &Extras, l: Lang) -> String {
    use crate::dashboard::details;
    let order = distance_order(s);
    let mut panels: Vec<String> = glance_list(
        s,
        x.boundaries.as_ref(),
        None,
        &order,
        &index_glance(meta),
        l,
    )
    .into_iter()
    .filter(|(id, _)| matches!(*id, "perfect" | "types" | "recompile" | "boundaries"))
    .map(|(_, p)| p)
    .collect();
    if let Some(p) = line_mappings_panel(s, &order, l) {
        panels.push(p);
    }
    if let Some(p) = control_flow_distance_panel(s, &order, l) {
        panels.push(p);
    }
    let mut b = if panels.is_empty() {
        String::new()
    } else {
        format!(
            "<p class=mute>{}</p><div class=glance>{}</div>",
            crate::i18n::glance::P_REPORT.get(l),
            panels.concat()
        )
    };
    b += &aux_panels(s, x, meta.language, &s.tools.iter().collect::<Vec<_>>(), l);
    b += &render_partial(s, l);
    let mut aux = format!(
        "<h2 id=auxiliary>{}</h2><!--about--><p class=mute>{}</p><!--/about-->",
        tr::AUX_H.get(l),
        if x.no_recompile {
            tr::AUX_P_NO_RECOMPILE
        } else {
            tr::AUX_P
        }
        .fill(l, &[&num(s.rows), &num(s.common_rows)])
    );
    aux += &aux_table(s, x, meta.language, l, AuxOptions { gap_links: true });
    b += &details(dash::SHOW_TABLE.get(l), &aux);
    let btable = boundaries_table(x, l);
    if !btable.is_empty() {
        b += &boundaries_heading(l);
        b += &boundaries_panels(x, l);
        b += &details(dash::SHOW_TABLE.get(l), &btable);
    }
    b += &recovery_heading("summary.json", l);
    b += &recovery_panels(s, l);
    b += &details(dash::SHOW_TABLE.get(l), &recovery_table(s, l));
    b
}

fn index_glance(meta: &Meta) -> GlanceOptions<'static> {
    GlanceOptions {
        links: GlanceLinks {
            perfect: "#auxiliary",
            ged: "#main-metrics",
            types: "#auxiliary",
            recompile: "#auxiliary",
            boundaries: "#boundaries",
            cost: Some("#cost"),
        },
        language: meta.language,
        tables: GlanceTables::Index,
    }
}

/// CPU, memory and failed calls as charts, quality against cost, and the cost
/// table behind a click.
fn cost_tab(s: &Summary, meta: &Meta, x: &Extras, l: Lang) -> String {
    use crate::dashboard::details;
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    let Some(dec) = x.speed.as_ref().and_then(|sp| sp.overall.get("decompile")) else {
        return details(dash::SHOW_TABLE.get(l), &render_cost(x, l));
    };
    let order = distance_order(s);
    let mut b: String = glance_list(s, None, x.speed.as_ref(), &order, &index_glance(meta), l)
        .into_iter()
        .filter(|(id, _)| *id == "cpu")
        .map(|(_, p)| p)
        .collect();
    let lower = |id: &str, title: crate::i18n::Text, unit: &str, mut bars: Vec<Bar>| {
        let max = bars.iter().filter_map(|b| b.value).fold(0.0, f64::max);
        glance::best_first(&mut bars, Better::Lower);
        glance::panel(&Panel {
            view: None,
            id: id.into(),
            title: title.get(l).into(),
            unit: unit.into(),
            better: Better::Lower,
            better_text: gx::LOWER.get(l).into(),
            na_text: gx::NA.get(l).into(),
            link: Some(("#cost".into(), gx::SEE_TABLE.get(l).into())),
            max,
            bars,
        })
    };
    type Value = fn(&crate::speed::Speed) -> f64;
    let extra: [(&str, crate::i18n::Text, &str, Value, usize); 6] = [
        (
            "median-cpu",
            tr::MEDIAN_CPU,
            "s",
            |v| v.median_cpu_s_per_binary,
            1,
        ),
        (
            "p90-cpu",
            dash::COST_P90_CPU,
            "s",
            |v| v.p90_cpu_s_per_binary,
            1,
        ),
        (
            "max-cpu",
            dash::COST_MAX_CPU,
            "s",
            |v| v.max_cpu_s_per_binary,
            1,
        ),
        (
            "median-memory",
            tr::MEDIAN_MEMORY,
            "MB",
            |v| v.median_rss_mb,
            0,
        ),
        ("memory", tr::PEAK_MEMORY, "MB", |v| v.max_rss_mb, 0),
        ("failed", tr::FAILED_CALLS, "", |v| v.failed_calls as f64, 0),
    ];
    for (id, title, unit, value, decimals) in extra {
        let bars = order
            .iter()
            .map(|t| {
                let v = dec.get(*t).map(value);
                Bar {
                    tool: t.to_string(),
                    value: v,
                    interval: None,
                    label: v
                        .map(|v| {
                            if decimals == 0 {
                                format!("{v:.0}")
                            } else {
                                format!("{v:.1}")
                            }
                        })
                        .unwrap_or_default(),
                }
            })
            .collect();
        b += &lower(id, title, unit, bars);
    }
    let mut b = format!("<div class=glance>{b}</div>");
    b += &render_pareto(s, x, l);
    b += &details(dash::SHOW_TABLE.get(l), &render_cost(x, l));
    b
}

/// The perfect rate by size, architecture, compiler and level, shaded.
fn breakdown_tab(s: &Summary, l: Lang) -> String {
    let band_order: Vec<&str> = bands::labels().chain([bands::UNKNOWN]).collect();
    let parts = [
        (
            "size",
            tr::SIZE_H.get(l),
            dim_table_with(s, "band", &band_order, l, true),
        ),
        (
            "architecture",
            tr::BY_ARCHITECTURE.get(l),
            dim_table_with(s, "arch", &["x86_64", "i686", "aarch64", "armv7"], l, true),
        ),
        (
            "compiler",
            tr::BY_COMPILER.get(l),
            dim_table_with(s, "compiler", &["gcc", "clang", "msvc", "mingw"], l, true),
        ),
        (
            "optimization",
            tr::BY_OPTIMIZATION.get(l),
            dim_table_with(
                s,
                "config",
                &["O0", "O1", "O2", "O3", "Os", "O2-noinline"],
                l,
                true,
            ),
        ),
    ];
    let mut b = String::new();
    for (id, title, table) in parts {
        if !table.is_empty() {
            let _ = write!(b, "<h2 id={id}>{title}</h2>{table}");
        }
    }
    if !b.is_empty() {
        let _ = write!(
            b,
            "<p class=mute>{} {}</p>",
            dash::HEAT_P.get(l),
            tr::SIZE_P.get(l)
        );
    }
    b
}

/// What happened to every row of every tool. `<!-- tool-status -->` is where
/// ci/corpus_pages.py puts the qualification of a corpus that has one.
fn run_tab(s: &Summary, l: Lang) -> String {
    use crate::dashboard::{outcomes, Outcomes};
    let rows: Vec<Outcomes> = distance_order(s)
        .into_iter()
        .filter_map(|t| {
            let o = s.overall.get(t)?;
            let note: Vec<String> = o
                .failures
                .iter()
                .map(|(k, v)| format!("{k} {}", num(*v)))
                .collect();
            Some(Outcomes {
                tool: t.clone(),
                parts: [o.scored, o.unscored, o.no_output, o.abstain, o.missing],
                note: note.join(" \u{00b7} "),
            })
        })
        .collect();
    format!(
        "<h2 id=outcomes>{}</h2>{}<!-- tool-status -->",
        dash::OUTCOME_H.get(l),
        outcomes(
            &rows,
            ["scored", "unscored", "no_output", "abstain", "missing"],
            dash::OUTCOME_H.get(l),
            dash::SHOW_TABLE.get(l)
        )
    )
}

/// The index page and its about page (the text marked with
/// [`crate::about::about`]), in the language of `at`.
pub fn index_pages_at(s: &Summary, meta: &Meta, x: &Extras, at: &Place) -> (String, String) {
    let l = at.lang;
    let mut b = String::from("<div class=\"stats compact\">");
    for (label, v) in [
        (tr::STAT_ROWS, s.rows),
        (tr::STAT_TOOLS, s.tools.len() as u64),
        (tr::STAT_COMMON, s.common_rows),
        (tr::STAT_UNMEASURED, s.distance_unmeasured),
    ] {
        let _ = write!(
            b,
            "<div class=stat><span>{}</span><strong>{}</strong></div>",
            label.get(l),
            num(v)
        );
    }
    b += "</div>";
    let _ = write!(
        b,
        "<nav class=page-links><a href=\"about.html\">{}</a><a href=\"summary.html\">{}</a><a href=\"{}\">JSON</a></nav>",
        common::PAGE_ABOUT.get(l),
        common::PAGE_SUMMARY.get(l),
        at.data("summary.json")
    );
    b += &crate::dashboard::tabs(&[
        ("rank", dash::TAB_RANK.get(l), &rank_tab(s, x, l)),
        (
            "quality",
            dash::TAB_QUALITY.get(l),
            &quality_tab(s, meta, x, l),
        ),
        ("cost", dash::TAB_COST.get(l), &cost_tab(s, meta, x, l)),
        (
            "breakdown",
            dash::TAB_BREAKDOWN.get(l),
            &breakdown_tab(s, l),
        ),
        ("run", dash::TAB_RUN.get(l), &run_tab(s, l)),
    ]);
    let title = report_title(meta, l);
    let (b, parts) = crate::about::split_about(&b, l);
    (
        page(title, meta, &b, at, "index.html"),
        page(
            &format!("{title}: {}", common::PAGE_ABOUT.get(l)),
            meta,
            &crate::about::about_body(&parts, l),
            at,
            "about.html",
        ),
    )
}

/// The report's ranking as Markdown to copy: what the table covers, both
/// ranks of every tool with the numbers the tables print, any partial metric,
/// and the provenance of the run.
pub fn summary_markdown(s: &Summary, meta: &Meta, l: Lang) -> String {
    use crate::about::{plain, ranking_markdown, Ranking};
    let mut b = format!("# {}\n\n", report_title(meta, l));
    if !meta.corpus.is_empty() {
        let _ = write!(b, "{}\n\n", meta.corpus);
    }
    if !meta.language.is_c() {
        let _ = write!(b, "{}\n\n", plain(&lang_note(meta.language, l)));
    }
    for (label, v) in [
        (tr::STAT_ROWS, s.rows),
        (tr::STAT_TOOLS, s.tools.len() as u64),
        (tr::STAT_COMMON, s.common_rows),
    ] {
        let _ = writeln!(b, "- {}: {}", label.get(l), num(v));
    }
    b += "\n";
    b += &ranking_markdown(
        s,
        &Ranking {
            order: &distance_order(s),
            ranks: &distance_ranks(s),
            ranks_common: &distance_ranks_on(s, RankBasis::Common),
        },
        l,
    );
    let partial = render_partial(s, l);
    if !partial.is_empty() {
        let _ = writeln!(b, "\n{}", plain(&partial));
    }
    let _ = write!(b, "\n## {}\n\n", common::PROVENANCE.get(l));
    for (k, v) in &meta.pins {
        let _ = writeln!(b, "- {k}: {v}");
    }
    for n in &meta.notes {
        let _ = writeln!(b, "- {n}");
    }
    b
}

/// The summary page around [`summary_markdown`], in the language of `at`.
fn summary_page(md: &str, meta: &Meta, at: &Place) -> String {
    let l = at.lang;
    page(
        &format!("{}: {}", report_title(meta, l), common::PAGE_SUMMARY.get(l)),
        meta,
        &crate::about::summary_body(md, "summary.md", l),
        at,
        "summary.html",
    )
}

/// Where each at-a-glance panel links: the table it summarises (`cost`:
/// `None` on a page without a cost table).
#[derive(Clone, Copy, Debug)]
pub struct GlanceLinks<'a> {
    pub perfect: &'a str,
    pub ged: &'a str,
    pub types: &'a str,
    pub recompile: &'a str,
    pub boundaries: &'a str,
    pub cost: Option<&'a str>,
}

/// Which page's tables the at-a-glance panels summarise: each draws the
/// intervals its own tables print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlanceTables {
    /// the report index: the perfect rate's interval resamples projects (the
    /// auxiliary table), mean GED is a lower-to-upper bound (the main table)
    Index,
    /// the sample page: both intervals resample functions (its tables)
    Sample,
}

/// How the at-a-glance panels read their page: links, the corpus language
/// (whether a tool without type rows is "not perfect" or "not applicable",
/// as in the auxiliary table) and which tables they summarise.
#[derive(Clone, Copy, Debug)]
pub struct GlanceOptions<'a> {
    pub links: GlanceLinks<'a>,
    pub language: crate::language::Language,
    pub tables: GlanceTables,
}

/// The at-a-glance grid: one panel per metric the run measured, every tool
/// in `order`.
pub fn glance_panels(
    s: &Summary,
    boundaries: Option<&crate::boundaries::Summary>,
    speed: Option<&crate::speed::Summary>,
    order: &[&String],
    opts: &GlanceOptions,
    l: Lang,
) -> String {
    let panels = glance_list(s, boundaries, speed, order, opts, l);
    crate::glance::grid(&panels.into_iter().map(|(_, p)| p).collect::<Vec<_>>())
}

/// The panels of [`glance_panels`], each with the metric it shows.
fn glance_list(
    s: &Summary,
    boundaries: Option<&crate::boundaries::Summary>,
    speed: Option<&crate::speed::Summary>,
    order: &[&String],
    opts: &GlanceOptions,
    l: Lang,
) -> Vec<(&'static str, String)> {
    let links = &opts.links;
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    if order.is_empty() {
        return Vec::new();
    }
    let mk_in = |view: Option<glance::View>,
                 id: &str,
                 title: crate::i18n::Text,
                 unit: &str,
                 better: Better,
                 href: Option<&str>,
                 max: f64,
                 mut bars: Vec<Bar>| {
        // every chart best first on its own metric
        glance::best_first(&mut bars, better);
        glance::panel(&Panel {
            view,
            id: id.into(),
            title: title.get(l).into(),
            unit: unit.into(),
            better,
            better_text: match better {
                Better::Higher => gx::HIGHER,
                Better::Lower => gx::LOWER,
            }
            .get(l)
            .into(),
            na_text: gx::NA.get(l).into(),
            link: href.map(|h| (h.to_string(), gx::SEE_TABLE.get(l).to_string())),
            max,
            bars,
        })
    };
    let mk = |id: &str,
              title: crate::i18n::Text,
              unit: &str,
              better: Better,
              href: Option<&str>,
              max: f64,
              bars: Vec<Bar>| mk_in(None, id, title, unit, better, href, max, bars);
    // a share of rows, printed as the tables print it
    let share = |t: &String, v: Option<f64>, iv: Option<(f64, f64)>| Bar {
        tool: t.to_string(),
        value: v,
        interval: iv,
        label: v.map(|v| format!("{:.1}%", 100.0 * v)).unwrap_or_default(),
    };
    let ratio = |n: u64, d: u64| (d > 0).then(|| n as f64 / d as f64);
    // the largest value drawn (an interval's upper end included)
    let top = |bars: &[Bar]| {
        bars.iter()
            .filter_map(|b| b.interval.map(|i| i.1).or(b.value))
            .fold(0.0, f64::max)
    };
    let cluster = |t: &String| s.clustered.function.tools.get(t);
    let mut panels = Vec::new();

    // the perfect rate over all rows, with the interval its table prints
    let bars = order
        .iter()
        .map(|t| {
            let o = s.overall.get(*t).filter(|o| o.rows > 0);
            let iv = match opts.tables {
                GlanceTables::Index => o.map(|o| o.perfect_rate_ci95),
                GlanceTables::Sample => cluster(t)
                    .and_then(|i| i.micro_perfect)
                    .map(|i| (i.lo, i.hi)),
            };
            share(t, o.map(|o| o.perfect_rate), iv)
        })
        .collect();
    panels.push((
        "perfect",
        mk(
            "perfect",
            gx::PERFECT,
            gx::UNIT_PCT.get(l),
            Better::Higher,
            Some(links.perfect),
            1.0,
            bars,
        ),
    ));

    // mean GED (the upper bound) over the rows a tool scored, none when it
    // scored nothing; the label keeps an approximate distance's lower bound,
    // as the main table does, so exact and approximate stay distinguishable
    let bars: Vec<Bar> = order
        .iter()
        .map(|t| {
            let d = s.distance.get(*t).filter(|d| d.scored > 0);
            let iv = match opts.tables {
                GlanceTables::Index => None,
                GlanceTables::Sample => d
                    .and(cluster(t).and_then(|i| i.micro_mean))
                    .map(|i| (i.lo, i.hi)),
            };
            Bar {
                tool: t.to_string(),
                value: d.map(|d| d.mean),
                interval: iv,
                label: d
                    .map(|d| {
                        if d.mean_lower_bound < d.mean {
                            format!("{:.1}\u{2013}{:.1}", d.mean_lower_bound, d.mean)
                        } else {
                            format!("{:.1}", d.mean)
                        }
                    })
                    .unwrap_or_default(),
            }
        })
        .collect();
    let max = top(&bars);
    // with common rows, the page has two rank views (`basis_toggle`): this
    // panel is the leaderboard's, and a second one, over the common rows in
    // their own order, is the other's
    let common = s.common_rows > 0;
    let view = |basis: RankBasis| {
        common.then(|| glance::View {
            basis: basis.name().into(),
            hidden: basis == RankBasis::Common,
        })
    };
    panels.push((
        "mean-ged",
        mk_in(
            view(RankBasis::Scored),
            "mean-ged",
            gx::MEAN_GED,
            gx::UNIT_EDITS.get(l),
            Better::Lower,
            Some(links.ged),
            max,
            bars,
        ),
    ));
    if common {
        let mean = |t: &String| s.distance.get(t).and_then(|d| RankBasis::Common.mean(s, d));
        let mut by_common: Vec<&String> = order.to_vec();
        by_common.sort_by(|a, b| {
            let m = |t: &String| mean(t).map_or(f64::MAX, |m| m.0);
            m(a).total_cmp(&m(b)).then(a.cmp(b))
        });
        let bars: Vec<Bar> = by_common
            .iter()
            .map(|t| {
                let m = mean(t);
                Bar {
                    tool: t.to_string(),
                    value: m.map(|m| m.0),
                    interval: None,
                    label: m
                        .map(|(m, lo)| {
                            if lo < m {
                                format!("{lo:.1}\u{2013}{m:.1}")
                            } else {
                                format!("{m:.1}")
                            }
                        })
                        .unwrap_or_default(),
                }
            })
            .collect();
        let max = top(&bars);
        panels.push((
            "mean-ged-common",
            mk_in(
                view(RankBasis::Common),
                "mean-ged-common",
                gx::MEAN_GED_COMMON,
                gx::UNIT_EDITS.get(l),
                Better::Lower,
                Some(links.ged),
                max,
                bars,
            ),
        ));
    }

    // types perfect over every row, as the auxiliary table: a row without
    // type evidence is not perfect; only off C, a tool without any type row
    // has no value (the table's "-")
    let bars = order
        .iter()
        .map(|t| {
            let v = s.overall.get(*t).and_then(|o| {
                if !opts.language.is_c() && o.types_rows == 0 {
                    None
                } else {
                    ratio(o.types_perfect, o.rows)
                }
            });
            share(t, v, None)
        })
        .collect();
    panels.push((
        "types",
        mk(
            "types",
            gx::TYPES,
            gx::UNIT_PCT.get(l),
            Better::Higher,
            Some(links.types),
            1.0,
            bars,
        ),
    ));

    // recompilation, when the run measured it
    if s.overall.values().any(|o| o.recompile_rows > 0) {
        let bars = order
            .iter()
            .map(|t| {
                let o = s.overall.get(*t);
                share(
                    t,
                    o.and_then(|o| ratio(o.recompile_compiles, o.recompile_rows)),
                    None,
                )
            })
            .collect();
        panels.push((
            "recompile",
            mk(
                "recompile",
                gx::RECOMPILE,
                gx::UNIT_PCT.get(l),
                Better::Higher,
                Some(links.recompile),
                1.0,
                bars,
            ),
        ));
    }

    // function boundaries: the ranked start F1, without unwind tables, for
    // every tool of the boundaries table (those that only list functions
    // after the others, by name)
    if let Some(bs) = boundaries {
        let mut listers: Vec<String> = bs
            .overall
            .keys()
            .filter_map(|k| k.rsplit_once(' ').map(|(t, _)| t.to_string()))
            .filter(|t| !order.contains(&t))
            .collect();
        listers.dedup();
        let bars = order
            .iter()
            .copied()
            .chain(listers.iter())
            .map(|t| {
                let v = bs
                    .overall
                    .get(&format!("{t} no-unwind"))
                    .map(|r| r.start_f1);
                Bar {
                    tool: t.to_string(),
                    value: v,
                    interval: None,
                    label: v.map(|v| format!("{v:.3}")).unwrap_or_default(),
                }
            })
            .collect();
        panels.push((
            "boundaries",
            mk(
                "boundaries",
                gx::BOUNDARY_F1,
                "F1",
                Better::Higher,
                Some(links.boundaries),
                1.0,
                bars,
            ),
        ));
    }

    // CPU time per function of the decompile track, when measured
    if let Some(dec) = speed.and_then(|sp| sp.overall.get("decompile")) {
        let bars: Vec<Bar> = order
            .iter()
            .map(|t| {
                let v = dec.get(*t).map(|v| v.cpu_ms_per_function);
                Bar {
                    tool: t.to_string(),
                    value: v,
                    interval: None,
                    label: v.map(|v| format!("{v:.1}")).unwrap_or_default(),
                }
            })
            .collect();
        let max = top(&bars);
        panels.push((
            "cpu",
            mk(
                "cpu",
                gx::CPU_MS,
                gx::UNIT_MS.get(l),
                Better::Lower,
                links.cost,
                max,
                bars,
            ),
        ));
    }
    panels
}

/// Registered tools with an official mark in `assets/tools/` (the CSS in
/// `tool-logos.css` draws it by `data-tool`).
pub const LOGO_TOOLS: [&str; 15] = [
    "fission",
    "ghidra",
    "ghidra-rs",
    "angr",
    "kuna",
    "borer",
    "unlace",
    "reko",
    "revng",
    "radare2",
    "r2sleigh",
    "manifold",
    "r2dec",
    "zword",
    "b2r2",
];

/// A tool's mark. Known registered tools use their official brand SVG from
/// `assets/tools/`; an unknown name gets a neutral initials badge.
pub fn tool_badge(tool: &str) -> String {
    if LOGO_TOOLS.contains(&tool) {
        return format!(
            "<span class=tool-badge data-tool=\"{}\" aria-hidden=true translate=no></span>",
            esc(tool)
        );
    }
    let mut cs = tool.chars().filter(|c| c.is_ascii_alphanumeric());
    let a = cs.next().unwrap_or('?').to_ascii_uppercase();
    let mark = match cs.next() {
        Some(b) => format!("{a}{}", b.to_ascii_uppercase()),
        None => a.to_string(),
    };
    format!(
        "<span class=tool-badge data-tone=gray aria-hidden=true translate=no>{}</span>",
        esc(&mark)
    )
}

/// Three ranked metrics side by side: every tool of `order` that scored
/// something, at its mean GED over the rows it scored (the leaderboard's
/// upper bound), its coverage and its perfect rate, the values the tables
/// print. Each metric column is a shared track across the tool rows; no
/// combined score is made. Empty when no tool of `order` scored anything.
pub fn metric_facets_block(s: &Summary, order: &[&String], l: Lang) -> String {
    use crate::i18n::glance as gx;
    use std::fmt::Write as _;
    let tools: Vec<(&String, &Distance, &ToolSummary)> = order
        .iter()
        .filter_map(|t| {
            let d = s.distance.get(*t).filter(|d| d.scored > 0)?;
            let o = s.overall.get(*t).filter(|o| o.rows > 0)?;
            Some((*t, d, o))
        })
        .collect();
    if tools.is_empty() {
        return String::new();
    }
    let span =
        |vs: &[f64], unit: f64, clamp_lo: Option<f64>, clamp_hi: Option<f64>| -> (f64, f64) {
            let mut lo = vs.iter().copied().fold(f64::INFINITY, f64::min);
            let mut hi = vs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let pad = ((hi - lo) * 0.12).max(unit);
            lo -= pad;
            hi += pad;
            if let Some(m) = clamp_lo {
                lo = lo.max(m);
            }
            if let Some(m) = clamp_hi {
                hi = hi.min(m);
            }
            if hi <= lo {
                (lo, lo + unit)
            } else {
                (lo, hi)
            }
        };
    let (ged_lo, ged_hi) = span(
        &tools.iter().map(|(_, d, _)| d.mean).collect::<Vec<_>>(),
        1.0,
        Some(0.0),
        None,
    );
    let (cov_lo, cov_hi) = span(
        &tools.iter().map(|(_, d, _)| d.coverage).collect::<Vec<_>>(),
        0.02,
        Some(0.0),
        Some(1.0),
    );
    let (per_lo, per_hi) = span(
        &tools
            .iter()
            .map(|(_, _, o)| o.perfect_rate)
            .collect::<Vec<_>>(),
        0.02,
        Some(0.0),
        Some(1.0),
    );
    let pos = |v: f64, (lo, hi): (f64, f64)| -> f64 {
        if hi > lo {
            ((v - lo) / (hi - lo) * 100.0).clamp(0.0, 100.0)
        } else {
            50.0
        }
    };
    let ged_tick = |v: f64| {
        if (ged_hi - ged_lo) < 10.0 {
            format!("{v:.1}")
        } else {
            format!("{v:.0}")
        }
    };
    let pct_tick = |v: f64| format!("{:.0}%", 100.0 * v);
    let metric_head = |title: &str, arrow: &str, dir: &str, lo: &str, hi: &str| {
        format!(
            "<th scope=col class=metric-facets-metric><span class=metric-title>{title}</span>\
             <span class=metric-dir><span aria-hidden=true>{arrow}</span> {dir}</span>\
             <span class=metric-range aria-hidden=true><span>{lo}</span><span>{hi}</span></span></th>"
        )
    };
    let items: Vec<String> = tools
        .iter()
        .map(|(t, d, o)| {
            // an approximate distance keeps its lower bound, as the tables do
            let ged = if d.mean_lower_bound < d.mean {
                format!("{:.1}\u{2013}{:.1}", d.mean_lower_bound, d.mean)
            } else {
                format!("{:.1}", d.mean)
            };
            gx::FACETS_ITEM.fill(
                l,
                &[
                    &esc(t),
                    &ged,
                    &crate::report::pct(d.coverage),
                    &crate::report::pct(o.perfect_rate),
                ],
            )
        })
        .collect();
    let mut b = String::new();
    let _ = write!(
        b,
        "<section class=metric-facets-block aria-labelledby=metric-facets-h><h2 id=metric-facets-h>{h}</h2>\
         <!--about--><p class=mute>{p}</p><!--/about-->\
         <table class=metric-facets-table aria-label=\"{aria}\"><thead><tr><th scope=col>{tool}</th>{ged}{cov}{per}</tr></thead><tbody>",
        h = gx::FACETS_H.get(l),
        p = gx::FACETS_P.get(l),
        aria = esc(&format!("{}: {}", gx::FACETS_H.get(l), items.join("; "))),
        tool = crate::i18n::report::TOOL.get(l),
        ged = metric_head(
            gx::FACETS_AX_GED.get(l),
            "\u{2193}",
            gx::LOWER.get(l),
            &ged_tick(ged_lo),
            &ged_tick(ged_hi),
        ),
        cov = metric_head(
            gx::FACETS_AX_COVERAGE.get(l),
            "\u{2191}",
            gx::HIGHER.get(l),
            &pct_tick(cov_lo),
            &pct_tick(cov_hi),
        ),
        per = metric_head(
            gx::FACETS_AX_PERFECT.get(l),
            "\u{2191}",
            gx::HIGHER.get(l),
            &pct_tick(per_lo),
            &pct_tick(per_hi),
        ),
    );
    for (t, d, o) in &tools {
        let ged = if d.mean_lower_bound < d.mean {
            format!("{:.1}\u{2013}{:.1}", d.mean_lower_bound, d.mean)
        } else {
            format!("{:.1}", d.mean)
        };
        let _ = write!(
            b,
            "<tr><td class=metric-facets-tool><span class=tool-ident>{}<span class=tool-name translate=no>{}</span></span></td>\
             <td class=metric-facets-cell><span class=metric-track aria-hidden=true><span class=metric-dot style=\"left:{:.1}%\"></span></span><span class=metric-value>{}</span></td>\
             <td class=metric-facets-cell><span class=metric-track aria-hidden=true><span class=metric-dot style=\"left:{:.1}%\"></span></span><span class=metric-value>{}</span></td>\
             <td class=metric-facets-cell><span class=metric-track aria-hidden=true><span class=metric-dot style=\"left:{:.1}%\"></span></span><span class=metric-value>{}</span></td></tr>",
            tool_badge(t),
            esc(t),
            pos(d.mean, (ged_lo, ged_hi)),
            esc(&ged),
            pos(d.coverage, (cov_lo, cov_hi)),
            esc(&crate::report::pct(d.coverage)),
            pos(o.perfect_rate, (per_lo, per_hi)),
            esc(&crate::report::pct(o.perfect_rate)),
        );
    }
    b += "</tbody></table></section>";
    b
}

/// The auxiliary table's other columns as charts, each best first, with the
/// table's values and denominators. What the glance block already draws
/// (perfect rate, types, recompiles) is left out; so is a column that does
/// not apply to the whole table (byte match without recompilation, the
/// common-rows total without a common row). A tool for which a column does
/// not apply (Joern truth off C and C++) is n/a, never 0.
pub fn aux_panels(
    s: &Summary,
    x: &Extras,
    language: crate::language::Language,
    order: &[&String],
    l: Lang,
) -> String {
    use crate::glance::{self, Bar, Better, Panel};
    use crate::i18n::glance as gx;
    if order.is_empty() {
        return String::new();
    }
    let joern = matches!(
        language,
        crate::language::Language::C | crate::language::Language::Cpp
    );
    let byte_match = !x.no_recompile && s.overall.values().any(|o| o.recompile_rows > 0);
    type Value = fn(&ToolSummary) -> Option<f64>;
    let mut specs: Vec<(&str, crate::i18n::Text, &str, Better, Value)> = vec![(
        "aux-perfect-cf",
        gx::AUX_PERFECT_CF,
        "%",
        Better::Higher,
        |o| (o.branching_rows > 0).then_some(o.branching_perfect_rate),
    )];
    if joern {
        specs.push(("aux-joern", gx::AUX_JOERN, "%", Better::Higher, |o| {
            Some(o.joern_perfect as f64 / o.rows as f64)
        }));
    } else {
        specs.push(("aux-joern", gx::AUX_JOERN, "%", Better::Higher, |_| None));
    }
    specs.push(("aux-locals", gx::AUX_LOCALS, "%", Better::Higher, |o| {
        o.locals_coverage
    }));
    specs.push(("aux-union", gx::AUX_UNION, "%", Better::Higher, |o| {
        Some(o.union_perfect as f64 / o.rows as f64)
    }));
    specs.push(
        ("aux-union-cf", gx::AUX_UNION_CF, "%", Better::Higher, |o| {
            (o.branching_rows > 0).then_some(o.branching_union_rate)
        }),
    );
    if joern {
        specs.push((
            "aux-intersection",
            gx::AUX_INTERSECTION,
            "%",
            Better::Higher,
            |o| Some(o.intersection_perfect as f64 / o.rows as f64),
        ));
        specs.push((
            "aux-both-cfgs",
            gx::AUX_BOTH_CFGS,
            "%",
            Better::Higher,
            |o| Some(o.cfg_agreement as f64 / o.rows as f64),
        ));
    } else {
        specs.push((
            "aux-intersection",
            gx::AUX_INTERSECTION,
            "%",
            Better::Higher,
            |_| None,
        ));
        specs.push((
            "aux-both-cfgs",
            gx::AUX_BOTH_CFGS,
            "%",
            Better::Higher,
            |_| None,
        ));
    }
    specs.push(("aux-strict", gx::AUX_STRICT, "%", Better::Higher, |o| {
        Some(o.strict_perfect as f64 / o.rows as f64)
    }));
    if byte_match {
        specs.push((
            "aux-byte-match",
            gx::AUX_BYTE_MATCH,
            "%",
            Better::Higher,
            |o| (o.recompile_rows > 0).then(|| o.recompile_exact as f64 / o.recompile_rows as f64),
        ));
    }
    specs.push((
        "aux-median-normalized",
        gx::AUX_MEDIAN_NORMALIZED,
        "ratio",
        Better::Lower,
        |o| o.median_normalized_ged,
    ));
    if s.common_rows > 0 {
        specs.push((
            "aux-ged-common",
            gx::AUX_GED_COMMON,
            "edits",
            Better::Lower,
            |o| Some(o.ged_on_common_rows),
        ));
    }
    let panels: Vec<String> = specs
        .into_iter()
        .map(|(id, title, unit, better, value)| {
            let mut bars: Vec<Bar> = order
                .iter()
                .map(|t| {
                    let v = s.overall.get(*t).filter(|o| o.rows > 0).and_then(value);
                    Bar {
                        tool: t.to_string(),
                        value: v,
                        interval: None,
                        label: v
                            .map(|v| match unit {
                                "%" => pct(v),
                                "ratio" => format!("{v:.3}"),
                                _ => num(v.round() as u64),
                            })
                            .unwrap_or_default(),
                    }
                })
                .collect();
            let max = if unit == "%" {
                1.0
            } else {
                bars.iter().filter_map(|b| b.value).fold(0.0, f64::max)
            };
            glance::best_first(&mut bars, better);
            glance::panel(&Panel {
                id: id.into(),
                title: title.get(l).into(),
                unit: match unit {
                    "%" => gx::UNIT_PCT.get(l),
                    "ratio" => gx::UNIT_RATIO.get(l),
                    _ => gx::UNIT_EDITS.get(l),
                }
                .into(),
                better,
                better_text: match better {
                    Better::Higher => gx::HIGHER,
                    Better::Lower => gx::LOWER,
                }
                .get(l)
                .into(),
                na_text: gx::NA.get(l).into(),
                link: None,
                max,
                bars,
                view: None,
            })
        })
        .collect();
    glance::grid(&panels)
}

/// How [`aux_table`] lists the tools, always by perfect rate: the leaderboard
/// links each to its gap page; the sample page has no gap pages.
#[derive(Clone, Copy, Debug)]
pub struct AuxOptions {
    pub gap_links: bool,
}

/// The auxiliary-metrics table (perfect rates of every metric family, types,
/// recompilation, failure counts), one row per tool: the leaderboard's and the
/// sample page's, from one definition.
pub fn aux_table(
    s: &Summary,
    x: &Extras,
    language: crate::language::Language,
    l: Lang,
    opts: AuxOptions,
) -> String {
    let mut b = String::from("<table><tr>");
    for h in [
        tr::TOOL.get(l),
        tr::PERFECT_FB.get(l),
        tr::WITH_CF.get(l),
        tr::INTERVAL_95.get(l),
        tr::PERFECT_JOERN.get(l),
        tr::TYPES_PERFECT.get(l),
        tr::LOCALS_COVERAGE.get(l),
        // metric names, never translated
        "Union",
        tr::UNION_WITH_CONTROL_FLOW.get(l),
        "Intersection",
        tr::BOTH_CFGS.get(l),
        "strict",
        tr::RECOMPILES.get(l),
        tr::BYTE_MATCH.get(l),
        tr::MEDIAN_NORMALIZED.get(l),
        tr::GED_COMMON.get(l),
        tr::NO_OUTPUT.get(l),
        tr::MISSING.get(l),
        tr::UNSCORED.get(l),
        tr::UPPER_ONLY.get(l),
        tr::PARSE_RECOVERED.get(l),
        tr::JOERN_PARSE_RECOVERED.get(l),
    ] {
        // a corpus without a recompile column has neither header (M2-D20)
        if x.no_recompile && (h == tr::RECOMPILES.get(l) || h == tr::BYTE_MATCH.get(l)) {
            continue;
        }
        let _ = write!(b, "<th>{h}</th>");
    }
    b += "</tr>";
    let mut order: Vec<&String> = s.tools.iter().collect();
    order.sort_by(|a, b| {
        s.overall[*b]
            .perfect_rate
            .total_cmp(&s.overall[*a].perfect_rate)
            .then(a.cmp(b))
    });
    for t in order {
        let tool = esc(t);
        let name = if opts.gap_links {
            format!("<a href=\"gaps-{}.html\">{tool}</a>", esc(&file_safe(t)))
        } else {
            tool
        };
        let o = &s.overall[t];
        // The Go and Rust reference builders do not define Joern truth.
        // Their unmeasured metrics are not zero-percent recovery.
        let joern_applicable = matches!(
            language,
            crate::language::Language::C | crate::language::Language::Cpp
        );
        let joern_cell = |n| {
            if joern_applicable {
                pct(n as f64 / o.rows.max(1) as f64)
            } else {
                "N/A".into()
            }
        };
        let types_cell = if !language.is_c() && o.types_rows == 0 {
            "-".into()
        } else {
            pct(o.types_perfect as f64 / o.rows.max(1) as f64)
        };
        let _ = write!(
            b,
            "<tr><td>{name}</td><td>{} <span class=mute>({}/{})</span></td><td>{} <span class=mute>({}/{})</span></td><td>{}-{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{} <span class=mute>({}/{})</span></td><td>{}</td><td>{}</td><td>{}</td>{}<td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            pct(o.perfect_rate),
            num(o.perfect),
            num(o.rows),
            pct(o.branching_perfect_rate),
            num(o.branching_perfect),
            num(o.branching_rows),
            pct(o.perfect_rate_ci95.0),
            pct(o.perfect_rate_ci95.1),
            joern_cell(o.joern_perfect),
            types_cell,
            o.locals_coverage.map(pct).unwrap_or_default(),
            pct(o.union_perfect as f64 / o.rows.max(1) as f64),
            pct(o.branching_union_rate),
            num(o.branching_union_perfect),
            num(o.branching_rows),
            joern_cell(o.intersection_perfect),
            joern_cell(o.cfg_agreement),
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
        );
    }
    b += "</table>";
    b
}

/// The header of the index's Union column over rows with control flow (owner
/// decision 2026-12-03, option B), in English; the translated pages use
/// `i18n::report::UNION_WITH_CONTROL_FLOW`, of which this is the English text.
pub const UNION_WITH_CONTROL_FLOW: &str = tr::UNION_WITH_CONTROL_FLOW.en;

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
    l: Lang,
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
    let mut h = format!("<h2>{}</h2><table><tr><th></th>", esc(title));
    for c in [
        tr::ROWS,
        tr::PERFECT,
        tr::REACHABLE,
        tr::GED_GAP,
        tr::PROVEN_GAP,
        tr::INCONCLUSIVE_ROWS,
        tr::NO_SCORE,
        tr::WORST_ROWS,
    ] {
        let _ = write!(h, "<th>{}</th>", c.get(l));
    }
    h += "</tr>";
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
    render_gaps_at(h, meta, &Place::english())
}

/// A tool's gap page in the language of `at`.
pub fn render_gaps_at(h: &Headroom, meta: &Meta, at: &Place) -> String {
    let l = at.lang;
    let o = &h.overall;
    let others: Vec<String> = h.tools.iter().filter(|t| **t != h.tool).cloned().collect();
    let tool = esc(&h.tool);
    let mut b = format!(
        "<p><a href=\"index.html\">{}</a></p><p>{}</p><table><tr><th></th><th>{}</th></tr>",
        tr::ALL_TOOLS.get(l),
        tr::GAPS_P.fill(l, &[&tool, &esc(&others.join(", "))]),
        tr::VALUE.get(l),
    );
    // the labels are translated, the values are not: `data-i18n` marks a
    // cell as a label (the cross-language test compares every other cell)
    for (label, v) in [
        (tr::ROWS.get(l).to_string(), num(o.rows)),
        (tr::PERFECT.get(l).to_string(), num(o.perfect)),
        (tr::REACHABLE.get(l).to_string(), num(o.reachable)),
        (tr::NO_SCORE_OTHER.get(l).to_string(), num(o.uncovered)),
        (
            tr::GED_BOTH.fill(l, &[&num(h.common_rows)]),
            num(h.tool_ged_on_common as u64),
        ),
        (
            tr::BEST_OF_ALL.get(l).to_string(),
            num(h.virtual_best_ged_on_common as u64),
        ),
        (tr::GAP_TO_BEST.get(l).to_string(), num(o.gap as u64)),
        (
            tr::OF_WHICH_PROVEN.get(l).to_string(),
            num(o.proven_gap as u64),
        ),
        (
            tr::INCONCLUSIVE_GAP.get(l).to_string(),
            num(o.inconclusive_rows),
        ),
    ] {
        let _ = write!(b, "<tr><td data-i18n>{label}</td><td>{v}</td></tr>");
    }
    b += "</table>";
    let band_order: Vec<&str> = bands::labels().chain([bands::UNKNOWN]).collect();
    b += &group_rows(tr::BY_SIZE.get(l), &h.by_band, Some(&band_order), l);
    b += &group_rows(tr::BY_OUTCOME.get(l), &h.by_outcome, None, l);
    if !h.by_tag.is_empty() {
        let _ = write!(b, "<p class=mute>{}</p>", tr::TAGS_P.get(l));
        b += &group_rows(tr::BY_TAG.get(l), &h.by_tag, None, l);
    }
    let title = tr::GAPS_TITLE.fill(
        l,
        &[
            if meta.title.is_empty() {
                "FreshBench"
            } else {
                &meta.title
            },
            &h.tool,
        ],
    );
    let file = format!("gaps-{}.html", file_safe(&h.tool));
    page(&title, meta, &b, at, &file)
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
    let at = Place::english();
    let (index, about) = index_pages_at(&s, meta, x, &at);
    let md = summary_markdown(&s, meta, Lang::En);
    let mut out = vec![
        ("index.html".to_string(), index),
        ("about.html".to_string(), about),
        ("summary.html".to_string(), summary_page(&md, meta, &at)),
        ("summary.md".to_string(), md),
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

/// Every file of the site in every language, with paths relative to the site
/// root: `dir` is where the English pages go (`""` for the root, `"dedup"`
/// for the deduplicated view), and the Korean and Chinese pages mirror them
/// under `ko/<dir>/` and `zh/<dir>/`. The JSON files exist once, next to the
/// English pages; the translated pages link to them. Only words differ between
/// the languages: every number comes from the one summary.
pub fn site_localized(
    table: &Table,
    meta: &Meta,
    resamples: usize,
    keep: usize,
    x: &Extras,
    dir: &str,
) -> Vec<(String, String)> {
    let s = summarize(table, resamples);
    let gaps: Vec<Headroom> = s
        .tools
        .iter()
        .map(|t| headroom::compute(table, t, None, keep))
        .collect();
    let dir = dir.trim_matches('/');
    let mut out = Vec::new();
    for l in Lang::ALL {
        let at = Place::new(l, dir);
        let path = |name: &str| {
            [l.dir(), dir, name]
                .iter()
                .filter(|p| !p.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join("/")
        };
        let (index, about) = index_pages_at(&s, meta, x, &at);
        let md = summary_markdown(&s, meta, l);
        out.push((path("index.html"), index));
        out.push((path("about.html"), about));
        out.push((path("summary.html"), summary_page(&md, meta, &at)));
        out.push((path("summary.md"), md));
        if l == Lang::En {
            out.push((
                path("summary.json"),
                serde_json::to_string_pretty(
                    &serde_json::json!({"meta": meta, "summary": s, "extras": x}),
                )
                .unwrap()
                    + "\n",
            ));
        }
        for h in &gaps {
            let name = file_safe(&h.tool);
            out.push((
                path(&format!("gaps-{name}.html")),
                render_gaps_at(h, meta, &at),
            ));
            if l == Lang::En {
                out.push((
                    path(&format!("gaps-{name}.json")),
                    serde_json::to_string_pretty(h).unwrap() + "\n",
                ));
            }
        }
    }
    out
}

/// What must not change between the languages of a page (tests of the
/// report and of the sample section).
#[cfg(test)]
pub(crate) mod cells {
    /// Every data cell (`<td>`, title attributes, which are tooltips, left
    /// out) and every headline number (`<strong>`), in page order. A cell
    /// that declares itself a label (`<td data-i18n>`) is not data.
    pub fn data(html: &str) -> Vec<String> {
        let mut v = Vec::new();
        for (open, close) in [("<td", "</td>"), ("<strong>", "</strong>")] {
            let mut rest = html;
            while let Some(i) = rest.find(open) {
                let tail = &rest[i..];
                let Some(j) = tail.find(close) else { break };
                let cell = &tail[..j];
                rest = &tail[j..];
                if open == "<td" && !(cell.starts_with("<td>") || cell.starts_with("<td ")) {
                    continue;
                }
                if cell.starts_with("<td data-i18n") {
                    continue;
                }
                v.push(strip_titles(cell));
            }
        }
        v
    }

    /// The numbers inside the label cells (`<td data-i18n>`), in page order:
    /// a translated label may reword, never renumber.
    pub fn label_numbers(html: &str) -> Vec<String> {
        let mut v = Vec::new();
        let mut rest = html;
        while let Some(i) = rest.find("<td data-i18n>") {
            let tail = &rest[i..];
            let j = tail.find("</td>").unwrap_or(tail.len());
            let mut n = String::new();
            for c in tail[..j].chars() {
                if c.is_ascii_digit() || (c == ',' && !n.is_empty()) {
                    n.push(c);
                } else if !n.is_empty() {
                    v.push(std::mem::take(&mut n));
                }
            }
            if !n.is_empty() {
                v.push(n);
            }
            rest = &tail[j..];
        }
        v
    }

    fn strip_titles(cell: &str) -> String {
        let mut out = String::new();
        let mut rest = cell;
        while let Some(i) = rest.find(" title=\"") {
            out.push_str(&rest[..i]);
            let tail = &rest[i + 8..];
            rest = tail.find('"').map_or("", |j| &tail[j + 1..]);
        }
        out.push_str(rest);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::about::{about, split_about, AboutPart};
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
    fn go_and_rust_reports_do_not_show_unavailable_joern_as_zero() {
        use crate::language::Language;
        let summary = summarize(&table(), 50);
        for language in [Language::Go, Language::Rust] {
            let meta = Meta {
                language,
                ..Default::default()
            };
            let extras = Extras {
                no_recompile: true,
                ..Default::default()
            };
            for lang in Lang::ALL {
                let html = render_index_at(&summary, &meta, &extras, &Place::new(lang, "test"));
                assert!(html.contains("<td>N/A</td>"), "{language}");
            }
        }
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
                "about.html",
                "summary.html",
                "summary.md",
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
        let gaps = &a.iter().find(|(n, _)| n == "gaps-a.html").unwrap().1;
        assert!(gaps.contains("reachable"));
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
        // an audit that could not read more than MAX_DEDUP_UNREADABLE_PCT of functions is refused
        let mut bad = x86;
        bad.arch = None;
        bad.functions = 19;
        bad.unreadable = 1;
        assert!(format!(
            "{:#}",
            dedup(
                &t,
                std::slice::from_ref(&bad),
                crate::clones::Level::Renamed
            )
            .unwrap_err()
        )
        .contains("too many unreadable"));
        bad.functions = 20;
        bad.unreadable = 1;
        assert!(dedup(
            &t,
            std::slice::from_ref(&bad),
            crate::clones::Level::Renamed
        )
        .is_ok());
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
        let html = render_main(&s, &Extras::default(), Lang::En);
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
        let html = render_main(&s, &Extras::default(), Lang::En);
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
        let html = render_main(&s, &Extras::default(), Lang::En);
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
        let html = render_main(&s, &Extras::default(), Lang::En);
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
        let html = boundaries_section(&x, Lang::En);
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

    /// Points close together keep their labels readable: no label over
    /// another or over a point, none outside the chart.
    #[test]
    fn close_scatter_points_keep_their_labels_apart() {
        let pts = [
            (400.0, 100.0, "ghidra \u{b7} 61.1%"),
            (404.0, 101.0, "angr \u{b7} 78.7%"),
            (398.0, 90.0, "borer \u{b7} 76.6%"),
            (636.0, 100.0, "r2dec \u{b7} 92.9%"),
        ];
        let placed = place_labels(&pts, 640.0, 300.0);
        let boxes: Vec<_> = placed
            .iter()
            .zip(pts)
            .map(|(&(x, y, end), p)| label_box(x, y, end, p.2))
            .collect();
        let hit = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| {
            a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
        };
        for (i, &a) in boxes.iter().enumerate() {
            assert!(
                a.0 >= 0.0 && a.1 >= 0.0 && a.2 <= 640.0 && a.3 <= 300.0,
                "{a:?}"
            );
            for &b in &boxes[..i] {
                assert!(!hit(a, b), "{a:?} {b:?}");
            }
            for p in pts {
                assert!(
                    !hit(a, (p.0 - 5.0, p.1 - 5.0, p.0 + 5.0, p.1 + 5.0)),
                    "{a:?}"
                );
            }
        }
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
        let svg = render_pareto(&s, &x, Lang::En);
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
        assert!(render_pareto(&s, &one, Lang::En).is_empty());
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

    /// `t`'s row of `f` with type evidence, perfect or not.
    fn typed(mut r: Row, perfect: bool) -> Row {
        let mut v = serde_json::to_value(&r).unwrap();
        v["types"] = serde_json::json!({
            "params_truth": 1, "params_output": 1, "params_right": 1,
            "return_right": perfect, "return_reported": true, "return_truth": true,
            "locals_truth": 0, "locals_output": 0, "locals_matched": 0,
            "slots_truth": 0, "perfect": perfect
        });
        r = serde_json::from_value(v).unwrap();
        r
    }

    fn glance_table(rows: Vec<Row>) -> Summary {
        let mut t = Table::new();
        for r in rows {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        summarize(&t, 20)
    }

    const LINKS: GlanceLinks<'static> = GlanceLinks {
        perfect: "#p",
        ged: "#g",
        types: "#t",
        recompile: "#r",
        boundaries: "#b",
        cost: None,
    };

    /// The sample page's tables, a C corpus.
    const SAMPLE: GlanceOptions<'static> = GlanceOptions {
        links: LINKS,
        language: crate::language::Language::C,
        tables: GlanceTables::Sample,
    };

    /// The figure `id` of a glance grid.
    fn figure<'a>(html: &'a str, id: &str) -> &'a str {
        let at = html.find(&format!("id=glance-{id}>")).unwrap();
        &html[at..at + html[at..].find("</figure>").unwrap()]
    }

    /// Types follow the auxiliary table: on C, a tool without type evidence
    /// is not perfect (0.0%, never a reward); on another language, a tool
    /// without any type row has no value (`n/a`), as the table's `-`.
    #[test]
    fn glance_types_follow_the_tables_applicability() {
        let s = glance_table(vec![
            typed(row("p", "x86_64", "f", "a", Some(0.0), 3), true),
            row("p", "x86_64", "f", "b", Some(0.0), 3),
        ]);
        let (a, b) = (s.tools[0].clone(), s.tools[1].clone());
        let h = glance_panels(&s, None, None, &[&a, &b], &SAMPLE, Lang::En);
        let types = figure(&h, "types");
        assert!(
            types.contains(">0.0%<") && !types.contains("class=glance-na "),
            "{types}"
        );
        let cpp = GlanceOptions {
            language: crate::language::Language::Cpp,
            ..SAMPLE
        };
        let types = figure(
            &glance_panels(&s, None, None, &[&a, &b], &cpp, Lang::En),
            "types",
        )
        .to_string();
        assert!(types.contains(">b</text><text class=glance-na"), "{types}");
        assert_eq!(types.matches("class=glance-bar").count(), 1);
    }

    /// Without boundaries, speed or recompilation, their panels are left out,
    /// never drawn empty.
    #[test]
    fn glance_leaves_out_panels_without_data() {
        let s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "f", "b", Some(2.0), 3),
        ]);
        let (a, b) = (s.tools[0].clone(), s.tools[1].clone());
        let h = glance_panels(&s, None, None, &[&a, &b], &SAMPLE, Lang::En);
        // three panels, and the common-rows GED one behind the toggle
        assert_eq!(h.matches("<figure").count(), 4);
        assert_eq!(h.matches(" data-basis=common hidden").count(), 1);
        for id in ["perfect", "mean-ged", "types"] {
            assert!(h.contains(&format!("id=glance-{id}>")), "{id}");
        }
        let empty = Summary::default();
        assert_eq!(
            glance_panels(&empty, None, None, &[], &SAMPLE, Lang::En),
            ""
        );
    }

    /// The types bar is the auxiliary table's types perfect rate, over the
    /// rows with type evidence; mean GED is `n/a` for a tool that scored no
    /// row, and the panels keep the order they are given.
    #[test]
    fn glance_uses_the_tables_denominators() {
        let s = glance_table(vec![
            typed(row("p", "x86_64", "f", "a", Some(0.0), 3), true),
            typed(row("p", "x86_64", "g", "a", Some(4.0), 3), false),
            row("p", "x86_64", "h", "a", Some(4.0), 3),
            row("p", "x86_64", "f", "b", None, 3),
            row("p", "x86_64", "g", "b", None, 3),
            row("p", "x86_64", "h", "b", None, 3),
        ]);
        let o = &s.overall["a"];
        assert_eq!((o.types_perfect, o.types_rows), (1, 2));
        let (a, b) = (s.tools[0].clone(), s.tools[1].clone());
        let h = glance_panels(&s, None, None, &[&b, &a], &SAMPLE, Lang::En);
        // the auxiliary table's denominator: every row (1 of 3), not the
        // rows with type evidence (1 of 2)
        let types = figure(&h, "types");
        assert!(types.contains(">33.3%<"), "{types}");
        let ged = figure(&h, "mean-ged");
        assert!(ged.contains(">b</text><text class=glance-na"), "{ged}");
        // a tool without a value comes last
        assert!(ged.find(">a<").unwrap() < ged.find(">b<").unwrap());
        assert!(ged.contains("<a href=\"#g\">"));
    }

    /// Boundaries (start F1 without unwind tables), recompilation and cost
    /// get a panel each when the run measured them; cost is lower-is-better.
    #[test]
    fn glance_draws_measured_tracks() {
        let mut s = glance_table(vec![row("p", "x86_64", "f", "a", Some(0.0), 3)]);
        s.overall.get_mut("a").unwrap().recompile_rows = 4;
        s.overall.get_mut("a").unwrap().recompile_compiles = 3;
        let a = s.tools[0].clone();
        let mut bs = crate::boundaries::Summary::default();
        for (v, f1) in [("as-built", 0.99), ("no-unwind", 0.5)] {
            let r = crate::boundaries::Rates {
                start_f1: f1,
                ..Default::default()
            };
            bs.overall.insert(format!("a {v}"), r);
        }
        let mut sp = crate::speed::Summary::default();
        sp.overall
            .entry("decompile".into())
            .or_default()
            .insert("a".into(), {
                let mut v = crate::speed::Speed::default();
                v.cpu_ms_per_function = 12.5;
                v
            });
        let opts = GlanceOptions {
            links: GlanceLinks {
                cost: Some("#cost"),
                ..LINKS
            },
            ..SAMPLE
        };
        let h = glance_panels(&s, Some(&bs), Some(&sp), &[&a], &opts, Lang::En);
        // six panels, and the common-rows GED one behind the toggle
        assert_eq!(h.matches("<figure").count(), 7);
        assert_eq!(h.matches(" data-basis=common hidden").count(), 1);
        assert!(figure(&h, "recompile").contains(">75.0%<"));
        assert!(figure(&h, "boundaries").contains(">0.500<"));
        let cost = figure(&h, "cpu");
        assert!(cost.contains(">12.5<") && cost.contains("\u{2193}"));
        assert!(cost.contains("<a href=\"#cost\">"));
    }

    /// The values do not depend on an interval: without the bootstrap (one
    /// function, no resamples), perfect rate and mean GED still show the
    /// tables' values, only without a whisker.
    #[test]
    fn glance_values_do_not_need_an_interval() {
        let mut s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "g", "a", Some(4.0), 3),
        ]);
        s.clustered = Default::default();
        let a = s.tools[0].clone();
        let h = glance_panels(&s, None, None, &[&a], &SAMPLE, Lang::En);
        assert!(figure(&h, "perfect").contains(">50.0%<"));
        assert!(figure(&h, "mean-ged").contains(">2.0<"));
        assert!(!h.contains("class=glance-na ") && !h.contains("class=glance-ci"));
    }

    /// On the index, the perfect-rate whisker is the auxiliary table's
    /// interval (projects resampled), and mean GED shows its lower and upper
    /// bound as the main table does when they differ.
    #[test]
    fn glance_on_the_index_draws_the_index_tables_intervals_and_bounds() {
        let mut s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "g", "a", Some(4.0), 3),
        ]);
        s.overall.get_mut("a").unwrap().perfect_rate_ci95 = (0.25, 0.75);
        s.distance.get_mut("a").unwrap().mean_lower_bound = 1.0;
        let a = s.tools[0].clone();
        let index = GlanceOptions {
            tables: GlanceTables::Index,
            ..SAMPLE
        };
        let h = glance_panels(&s, None, None, &[&a], &index, Lang::En);
        assert!(figure(&h, "perfect").contains("x1=\"136.0\" x2=\"216.0\""));
        assert!(figure(&h, "mean-ged").contains(">1.0\u{2013}2.0<"));
        // exact distances keep a single number
        s.distance.get_mut("a").unwrap().mean_lower_bound = 2.0;
        let h = glance_panels(&s, None, None, &[&a], &index, Lang::En);
        assert!(figure(&h, "mean-ged").contains(">2.0<"));
    }

    /// Every tool of the boundaries table is in the boundaries chart: those
    /// that only list functions come after the given order, by name.
    #[test]
    fn glance_boundaries_include_boundary_only_tools() {
        let s = glance_table(vec![row("p", "x86_64", "f", "a", Some(0.0), 3)]);
        let a = s.tools[0].clone();
        let mut bs = crate::boundaries::Summary::default();
        for t in ["a", "reko", "b2r2"] {
            for v in ["as-built", "no-unwind"] {
                let r = crate::boundaries::Rates {
                    start_f1: 0.5,
                    ..Default::default()
                };
                bs.overall.insert(format!("{t} {v}"), r);
            }
        }
        let h = glance_panels(&s, Some(&bs), None, &[&a], &SAMPLE, Lang::En);
        let f = figure(&h, "boundaries");
        let at = |t: &str| f.find(&format!(">{t}<")).unwrap();
        assert!(at("a") < at("b2r2") && at("b2r2") < at("reko"));
        // the other panels keep only the given tools
        assert!(!figure(&h, "perfect").contains(">reko<"));
    }

    /// The index leads with the at-a-glance block, before the main table,
    /// each chart best first (not alphabetical).
    #[test]
    fn index_glance_lists_tools_best_first() {
        let s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(5.0), 3),
            row("p", "x86_64", "f", "m", Some(2.0), 3),
            row("p", "x86_64", "f", "z", Some(0.0), 3),
        ]);
        let order = distance_order(&s);
        assert_eq!(order, ["z", "m", "a"]);
        let at = Place::new(Lang::En, "test");
        let html = render_index_at(&s, &Meta::default(), &Extras::default(), &at);
        assert!(
            html.find("<div class=\"stats compact\">").unwrap()
                < html.find("<div class=dash data-dash>").unwrap()
        );
        // the ranking is the first tab, its rows in rank order
        let rank = tab(&html, "rank");
        assert!(html.find("id=tab-rank ").unwrap() < html.find("id=tab-quality ").unwrap());
        let pos: Vec<usize> = order
            .iter()
            .map(|t| {
                rank.find(&format!("<span translate=no>{t}</span>"))
                    .unwrap()
            })
            .collect();
        assert!(pos.windows(2).all(|w| w[0] < w[1]), "{pos:?}");
        // the landing page copies this block (ci/assemble_landing.py)
        assert!(rank.contains("<!-- ranking --><div class=rank "), "{rank}");
        assert!(rank.contains("</div><!-- /ranking -->"), "{rank}");
        // perfect rate, higher first: z (100%), then the 0% ones by name
        let first = figure(&html, "perfect");
        assert!(first.find(">z<").unwrap() < first.find(">a<").unwrap());
        assert!(first.find(">a<").unwrap() < first.find(">m<").unwrap());
        assert!(tab(&html, "quality").contains(crate::i18n::glance::P_REPORT.get(Lang::En)));
        assert!(first.contains("<a href=\"#auxiliary\">"));
    }

    #[test]
    fn rank_tab_localizes_neighbour_verdicts_outside_tables() {
        use crate::intervals::{Clustered, Interval, PairInterval, View};
        let mut s = Summary::default();
        for (t, mean) in [("a", 10.0), ("b", 20.0), ("c", 30.0), ("d", 40.0)] {
            s.tools.push(t.into());
            s.distance.insert(
                t.into(),
                Distance {
                    rows: 10,
                    scored: 10,
                    coverage: 1.0,
                    mean,
                    mean_lower_bound: mean,
                    ..Default::default()
                },
            );
        }
        let pair = |a: &str, b: &str, est: f64, lo: f64, hi: f64| PairInterval {
            a: a.into(),
            b: b.into(),
            common_scored: 10,
            mean_diff: Some(Interval { est, lo, hi }),
            perfect_diff: None,
        };
        let view = View {
            clusters: 10,
            pairs: vec![
                pair("a", "b", -5.0, -7.0, -3.0),
                pair("b", "c", 2.0, 1.0, 3.0),
                pair("c", "d", -1.0, -3.0, 1.0),
            ],
            ..Default::default()
        };
        s.clustered = Clustered {
            resamples: 10,
            function: view.clone(),
            project: view,
            ..Default::default()
        };

        let ko = rank_tab(&s, &Extras::default(), Lang::Ko);
        let ko_diffs = ko.split("details class=data").next().unwrap();
        assert!(
            ko_diffs.contains("<span class=diff-verdict>분리됨</span>"),
            "{ko_diffs}"
        );
        assert!(
            ko_diffs.contains("<span class=diff-verdict>공통 행에서 역전</span>"),
            "{ko_diffs}"
        );
        assert!(
            ko_diffs.contains("<span class=diff-verdict>분리되지 않음</span>"),
            "{ko_diffs}"
        );
        assert!(!ko_diffs.contains(">separated<"), "{ko_diffs}");
        // data table cells stay in English notation across languages
        assert!(ko.contains("reversed on common rows"));

        let zh = rank_tab(&s, &Extras::default(), Lang::Zh);
        let zh_diffs = zh.split("details class=data").next().unwrap();
        assert!(
            zh_diffs.contains("<span class=diff-verdict>已分离</span>"),
            "{zh_diffs}"
        );
        assert!(
            zh_diffs.contains("<span class=diff-verdict>在共同行上逆转</span>"),
            "{zh_diffs}"
        );
        assert!(
            zh_diffs.contains("<span class=diff-verdict>未分离</span>"),
            "{zh_diffs}"
        );
    }

    /// The auxiliary table's other columns as charts, from the table's own
    /// values and denominators: a column that does not apply (Joern truth off
    /// C and C++, recompilation not measured, no common row) has no chart or
    /// only n/a, never a bar of zero.
    #[test]
    fn aux_charts_draw_the_tables_other_columns() {
        let s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "g", "a", Some(4.0), 3),
            row("p", "x86_64", "f", "b", Some(1.0), 3),
            row("p", "x86_64", "g", "b", Some(1.0), 3),
        ]);
        let (a, b) = (&s.tools[0], &s.tools[1]);
        let c = crate::language::Language::C;
        let h = aux_panels(&s, &Extras::default(), c, &[a, b], Lang::En);
        for id in [
            "aux-perfect-cf",
            "aux-joern",
            "aux-locals",
            "aux-union",
            "aux-union-cf",
            "aux-intersection",
            "aux-both-cfgs",
            "aux-strict",
            "aux-median-normalized",
            "aux-ged-common",
        ] {
            assert!(h.contains(&format!("id=glance-{id}>")), "{id}");
        }
        // what the top glance block already draws is not drawn twice
        for id in ["perfect", "types", "recompile", "aux-byte-match"] {
            assert!(!h.contains(&format!("id=glance-{id}>")), "{id}");
        }
        // the table's denominator: every row of the tool
        let o = &s.overall["a"];
        let union = figure(&h, "aux-union");
        assert!(
            union.contains(&format!(
                ">{}<",
                pct(o.union_perfect as f64 / o.rows as f64)
            )),
            "{union}"
        );
        // the common-rows total, lower first: b (2) before a (4)
        let common = figure(&h, "aux-ged-common");
        assert!(common.find(">b<").unwrap() < common.find(">a<").unwrap());
        // Joern truth is not defined for Go: n/a, not 0%
        let go = aux_panels(
            &s,
            &Extras::default(),
            crate::language::Language::Go,
            &[a, b],
            Lang::En,
        );
        let joern = figure(&go, "aux-joern");
        assert!(!joern.contains("class=glance-bar") && joern.contains("class=glance-na "));
        // byte match only when recompilation was measured
        let mut r = s.clone();
        r.overall.get_mut("a").unwrap().recompile_rows = 2;
        r.overall.get_mut("a").unwrap().recompile_exact = 1;
        let h = aux_panels(&r, &Extras::default(), c, &[a, b], Lang::En);
        assert!(figure(&h, "aux-byte-match").contains(">50.0%<"));
        let none = Extras {
            no_recompile: true,
            ..Extras::default()
        };
        assert!(!aux_panels(&r, &none, c, &[a, b], Lang::En).contains("aux-byte-match"));
        // no common row: no common-rows chart
        let apart = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(1.0), 3),
            row("p", "x86_64", "g", "b", Some(0.0), 3),
        ]);
        let (a, b) = (&apart.tools[0], &apart.tools[1]);
        assert!(
            !aux_panels(&apart, &Extras::default(), c, &[a, b], Lang::En)
                .contains("aux-ged-common")
        );
    }

    /// The index draws them between the auxiliary section's intro and its table.
    #[test]
    fn index_draws_the_aux_charts_above_the_aux_table() {
        let s = flipped_on_common_rows();
        let at = Place::new(Lang::En, "test");
        let html = render_index_at(&s, &Meta::default(), &Extras::default(), &at);
        let quality = tab(&html, "quality");
        let grid = quality.find("id=glance-aux-union>").unwrap();
        let folded = quality.find("<details class=data>").unwrap();
        let heading = quality.find("<h2 id=auxiliary>").unwrap();
        assert!(grid < folded && folded < heading, "{quality}");
    }

    /// The boundary track's other columns are charts above its folded table:
    /// start precision, recall, ends, and the as-built variants.
    #[test]
    fn boundary_charts_draw_every_rate_column() {
        let rates = |f1, precision, recall, ends| crate::boundaries::Rates {
            binaries: 10,
            failed_binaries: 1,
            start_f1: f1,
            start_precision: precision,
            start_recall: recall,
            exact_rate: ends,
            ..Default::default()
        };
        let mut bs = crate::boundaries::Summary::default();
        for (k, r) in [
            ("a no-unwind", rates(0.5, 0.6, 0.7, 0.4)),
            ("a as-built", rates(0.9, 0.8, 0.9, 0.85)),
            ("b no-unwind", rates(0.8, 0.9, 0.8, 0.6)),
            ("b as-built", rates(0.95, 0.95, 0.9, 0.9)),
        ] {
            bs.overall.insert(k.into(), r);
        }
        let x = Extras {
            boundaries: Some(bs),
            ..Default::default()
        };
        let s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "f", "b", Some(1.0), 3),
        ]);
        let html = render_index_at(&s, &Meta::default(), &x, &Place::new(Lang::En, "test"));
        let quality = tab(&html, "quality");
        for id in [
            "boundary-precision",
            "boundary-recall",
            "boundary-ends",
            "boundary-start-as-built",
            "boundary-ends-as-built",
        ] {
            assert!(quality.contains(&format!("id=glance-{id}>")), "{id}");
        }
        let precision = figure(quality, "boundary-precision");
        assert!(
            precision.find(">b<").unwrap() < precision.find(">a<").unwrap()
                && precision.contains(">90.0%<")
                && precision.contains(">60.0%<"),
            "{precision}"
        );
        let built = figure(quality, "boundary-start-as-built");
        assert!(
            built.contains(">0.950<") && built.contains(">0.900<"),
            "{built}"
        );
        let heading = quality.find("<h2 id=boundaries>").unwrap();
        let chart = quality.find("id=glance-boundary-precision>").unwrap();
        let table = quality[heading..].find("<details class=data>").unwrap();
        assert!(heading < chart && chart < heading + table, "{quality}");
    }

    /// Recovery recall, precision and signature match get charts each, with
    /// a denominator that does not apply drawn as n/a.
    #[test]
    fn recovery_charts_draw_text_and_signature_recovery() {
        let mut s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "f", "b", Some(1.0), 3),
        ]);
        let a = s.overall.get_mut("a").unwrap();
        for (k, recall, precision) in [
            ("constants", 0.5, 1.0),
            ("strings", 0.4, 0.8),
            ("calls", 0.3, 0.0),
            ("call_args", 0.2, 0.0),
            ("members", 0.1, 0.0),
        ] {
            a.recovery.insert(
                k.into(),
                RecoveryRate {
                    truth: 10,
                    output: 5,
                    matched: 5,
                    recall: Some(recall),
                    precision: (k == "constants" || k == "strings").then_some(precision),
                },
            );
        }
        a.types_rows = 4;
        a.arity_right = 3;
        a.params_right_all = 2;
        a.return_rows = 2;
        a.return_right = 1;
        let b = s.overall.get_mut("b").unwrap();
        b.types_rows = 2;
        b.arity_right = 2;
        b.params_right_all = 2;
        let html = render_index_at(
            &s,
            &Meta::default(),
            &Extras::default(),
            &Place::new(Lang::En, "test"),
        );
        let quality = tab(&html, "quality");
        for id in [
            "rec-constants-recall",
            "rec-constants-precision",
            "rec-strings-recall",
            "rec-strings-precision",
            "rec-imported-calls",
            "rec-call-args",
            "rec-member-accesses",
            "rec-arity",
            "rec-param-types",
            "rec-return-type",
        ] {
            assert!(quality.contains(&format!("id=glance-{id}>")), "{id}");
        }
        assert!(figure(quality, "rec-constants-recall").contains(">50.0%<"));
        let arity = figure(quality, "rec-arity");
        assert!(arity.find(">b<").unwrap() < arity.find(">a<").unwrap());
        assert!(
            arity.contains(">100.0%<") && arity.contains(">75.0%<"),
            "{arity}"
        );
        // b has no return-type denominator: n/a, never 0%
        let ret = figure(quality, "rec-return-type");
        assert!(
            ret.contains(">50.0%<") && ret.contains("class=glance-na "),
            "{ret}"
        );
        assert!(
            quality.find("<h2 id=recovery>").unwrap()
                < quality.find("id=glance-rec-arity>").unwrap()
        );
    }

    /// Every cost table column beyond CPU per function is a chart: the
    /// per-binary distribution and median memory.
    #[test]
    fn cost_charts_draw_distribution_and_memory() {
        let s = glance_table(vec![row("p", "x86_64", "f", "a", Some(0.0), 3)]);
        let mut sp = crate::speed::Summary::default();
        let mut v = crate::speed::Speed::default();
        v.cpu_ms_per_function = 2.0;
        v.median_cpu_s_per_binary = 0.5;
        v.p90_cpu_s_per_binary = 1.5;
        v.max_cpu_s_per_binary = 3.0;
        v.median_rss_mb = 100.0;
        v.max_rss_mb = 250.0;
        v.failed_calls = 2;
        sp.overall
            .entry("decompile".into())
            .or_default()
            .insert("a".into(), v);
        let x = Extras {
            speed: Some(sp),
            ..Default::default()
        };
        let html = render_index_at(&s, &Meta::default(), &x, &Place::new(Lang::En, "test"));
        let cost = tab(&html, "cost");
        for id in [
            "median-cpu",
            "p90-cpu",
            "max-cpu",
            "median-memory",
            "memory",
            "failed",
            "cpu",
        ] {
            assert!(cost.contains(&format!("id=glance-{id}>")), "{id}");
        }
        for (id, value) in [
            ("median-cpu", ">0.5<"),
            ("p90-cpu", ">1.5<"),
            ("max-cpu", ">3.0<"),
            ("median-memory", ">100<"),
            ("memory", ">250<"),
        ] {
            assert!(figure(cost, id).contains(value), "{id}");
        }
    }

    /// `n` functions with `builds` builds each; tool "a" alternates 0 and 8,
    /// tool "b" is always 4, so both average 4 with different variance.
    fn duplicated(n: usize, builds: usize) -> Table {
        let mut t = Table::new();
        for i in 0..n {
            for b in 0..builds {
                let a = if i % 2 == 0 { 0.0 } else { 8.0 };
                for (tool, g) in [("a", a), ("b", 4.0)] {
                    let mut r = row(
                        &format!("p{}", i % 5),
                        "x86_64",
                        &format!("f{i}"),
                        tool,
                        Some(g),
                        3,
                    );
                    r.key.config = format!("O{b}");
                    t.entry(r.key.clone())
                        .or_default()
                        .insert(r.tool.clone(), r);
                }
            }
        }
        t
    }

    /// The uncertainty table's macro and micro estimates, with their
    /// clustered intervals, are charts in the ranking tab; without a
    /// bootstrap there is no interval panel.
    #[test]
    fn uncertainty_charts_draw_clustered_intervals() {
        let s = summarize(&duplicated(30, 3), 100);
        let html = render_index_at(
            &s,
            &Meta::default(),
            &Extras::default(),
            &Place::new(Lang::En, "test"),
        );
        let rank = tab(&html, "rank");
        for id in [
            "unc-mean-micro",
            "unc-mean-function",
            "unc-mean-project",
            "unc-perfect-micro",
            "unc-perfect-function",
            "unc-perfect-project",
        ] {
            assert!(rank.contains(&format!("id=glance-{id}>")), "{id}");
            assert!(figure(rank, id).contains("class=glance-ci"), "{id}");
        }
        let mut no_boot = s.clone();
        no_boot.clustered.resamples = 0;
        let html = render_index_at(
            &no_boot,
            &Meta::default(),
            &Extras::default(),
            &Place::new(Lang::En, "test"),
        );
        assert!(!tab(&html, "rank").contains("uncertainty-charts"));
    }

    /// The overview also charts line-mapping coverage and distance over the
    /// rows with control flow, using the main table's denominators.
    #[test]
    fn quality_charts_draw_line_mappings_and_control_flow_distance() {
        let mut s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "f", "b", Some(1.0), 3),
        ]);
        let a = s.overall.get_mut("a").unwrap();
        a.mapped_lines = 90;
        a.code_lines = 100;
        let b = s.overall.get_mut("b").unwrap();
        b.mapped_lines = 50;
        b.code_lines = 100;
        for (t, lo, mean) in [("a", 3.0, 4.0), ("b", 5.0, 6.0)] {
            let d = s.distance.get_mut(t).unwrap();
            d.branching_scored = 2;
            d.branching_mean = mean;
            d.branching_mean_lower_bound = lo;
        }
        let html = render_index_at(
            &s,
            &Meta::default(),
            &Extras::default(),
            &Place::new(Lang::En, "test"),
        );
        let quality = tab(&html, "quality");
        let map = figure(quality, "line-mappings");
        assert!(map.find(">a<").unwrap() < map.find(">b<").unwrap(), "{map}");
        assert!(map.contains(">90.0%<") && map.contains(">50.0%<"), "{map}");
        let cf = figure(quality, "ged-cf");
        assert!(
            cf.contains("3.0\u{2013}4.0") && cf.contains("5.0\u{2013}6.0"),
            "{cf}"
        );
    }

    /// Marked prose leaves the page for the about page, grouped under the
    /// heading it followed; the page keeps one link per heading in its place.
    #[test]
    fn split_about_moves_marked_text_under_its_heading() {
        let body = format!(
            "<h2 id=a>A <span>x</span></h2><p>table</p>{}<h3>sub</h3>{}<h2 id=b>B</h2>{}<p>kept</p>",
            about("<p>long A</p>"),
            about("<p>more A</p>"),
            about("<p>long B</p>")
        );
        let (page, parts) = split_about(&body, Lang::En);
        assert!(
            !page.contains("long A") && !page.contains("long B"),
            "{page}"
        );
        assert!(page.contains("<p>table</p>") && page.contains("<p>kept</p>"));
        assert_eq!(page.matches("href=\"about.html#a\"").count(), 1);
        assert_eq!(page.matches("href=\"about.html#b\"").count(), 1);
        assert_eq!(
            parts,
            [
                AboutPart {
                    id: "a".into(),
                    title: "A <span>x</span>".into(),
                    html: "<p>long A</p><p>more A</p>".into()
                },
                AboutPart {
                    id: "b".into(),
                    title: "B".into(),
                    html: "<p>long B</p>".into()
                },
            ]
        );
        // nothing marked: the page as it was, and no part
        assert_eq!(
            split_about("<p>x</p>", Lang::En),
            ("<p>x</p>".into(), vec![])
        );
    }

    /// The report's index keeps its tables, charts and findings; the text
    /// that explains them is on about.html, in every language, and the
    /// index links to it and to the summary to copy.
    #[test]
    fn index_moves_its_prose_to_the_about_page() {
        let mut t = Table::new();
        for r in [
            row("p", "x86_64", "easy", "a", Some(1.0), 3),
            row("p", "x86_64", "easy", "b", Some(0.0), 3),
            row("p", "x86_64", "hard", "a", None, 3),
            row("p", "x86_64", "hard", "b", Some(9.0), 3),
        ] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        let files: BTreeMap<String, String> =
            site_localized(&t, &Meta::default(), 20, 5, &Extras::default(), "")
                .into_iter()
                .collect();
        for f in [
            "about.html",
            "ko/about.html",
            "zh/about.html",
            "summary.html",
            "summary.md",
            "ko/summary.md",
        ] {
            assert!(files.contains_key(f), "{f}");
        }
        let index = &files["index.html"];
        let about = &files["about.html"];
        let main_p = tr::MAIN_P.get(Lang::En);
        assert!(!index.contains(main_p) && about.contains(main_p));
        assert!(about.contains("<h2 id=main-metrics>"));
        assert!(index.contains("href=\"about.html#main-metrics\""));
        assert!(index.contains("href=\"summary.html\""));
        // the tables and their numbers stay
        assert!(index.contains("<h2 id=main-metrics>") && index.contains("gaps-a.html"));
    }

    /// The summary to copy: the ranked tools with both ranks, their mean GED
    /// as the tables print it, scored rows and perfect rate, the provenance
    /// and what `≈` means; the HTML page holds the same text to copy.
    #[test]
    fn summary_lists_the_ranked_tools_to_copy() {
        let mut t = Table::new();
        for r in [
            row("p", "x86_64", "easy", "a", Some(1.0), 3),
            row("p", "x86_64", "easy", "b", Some(0.0), 3),
            row("p", "x86_64", "hard", "a", None, 3),
            row("p", "x86_64", "hard", "b", Some(9.0), 3),
        ] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        let meta = Meta {
            pins: [("scorer".to_string(), "s-1".to_string())].into(),
            ..Meta::default()
        };
        let files: BTreeMap<String, String> =
            site_localized(&t, &meta, 20, 5, &Extras::default(), "")
                .into_iter()
                .collect();
        let md = &files["summary.md"];
        assert!(
            md.contains("| 1 | a | 1.0 | 1/2 | 2 | 1.0 | 0.0% |"),
            "{md}"
        );
        assert!(
            md.contains("| 2 | b | 4.5 | 2/2 | 1 | 0.0 | 50.0% |"),
            "{md}"
        );
        assert!(md.contains("scorer: s-1"));
        assert!(md.contains(crate::i18n::common::SUMMARY_OVERLAP.get(Lang::En)));
        let page = &files["summary.html"];
        assert!(page.contains(&esc(md)) && page.contains("data-copy"));
        assert!(files["ko/summary.md"].contains(crate::i18n::common::SUMMARY_OVERLAP.get(Lang::Ko)));
    }

    /// The three-metric block keeps one row per ranked tool, with a shared
    /// track per metric for mean GED, coverage and perfect rate, and prints the
    /// values and a badge. A tool that scored nothing is not drawn, and no
    /// ranked tool means no block.
    #[test]
    fn every_registered_tool_has_an_official_logo_style() {
        let reg = crate::policy::embedded_registry();
        for t in reg.keys() {
            assert!(LOGO_TOOLS.contains(&t.as_str()), "no logo mark for {t}");
            assert!(
                TOOL_LOGOS_CSS.contains(&format!(".tool-badge[data-tool=\"{t}\"]")),
                "no logo CSS for {t}"
            );
        }
        assert_eq!(LOGO_TOOLS.len(), reg.len());
        assert!(tool_badge("ghidra").contains("class=tool-badge data-tool=\"ghidra\""));
        assert!(tool_badge("unknown")
            .contains("data-tone=gray aria-hidden=true translate=no>UN</span>"));
    }

    #[test]
    fn metric_facets_place_every_ranked_tool_at_its_three_values() {
        let s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "g", "a", Some(4.0), 3),
            row("p", "x86_64", "f", "b", Some(1.0), 3),
            row("p", "x86_64", "g", "b", None, 3),
            row("p", "x86_64", "f", "c", None, 3),
            row("p", "x86_64", "g", "c", None, 3),
        ]);
        let order = distance_order(&s);
        let h = metric_facets_block(&s, &order, Lang::En);
        assert!(h.contains("<section class=metric-facets-block"), "{h}");
        assert!(h.contains("class=metric-facets-table"), "{h}");
        assert!(h.contains("<span class=tool-badge"), "{h}");
        let b = h.find("translate=no>b<").unwrap();
        let a = h.find("translate=no>a<").unwrap();
        assert!(b < a, "{h}");
        assert!(h.contains("2.0") && h.contains("1.0"), "{h}");
        assert!(h.contains("100.0%") && h.contains("50.0%"), "{h}");
        assert!(h.contains(crate::i18n::glance::FACETS_P.get(Lang::En)));
        assert!(
            h.contains("a: mean GED 2.0, coverage 100.0%, perfect 50.0%"),
            "{h}"
        );
        let none = glance_table(vec![row("p", "x86_64", "f", "c", None, 3)]);
        assert_eq!(
            metric_facets_block(&none, &distance_order(&none), Lang::En),
            ""
        );
    }

    /// The index has the block right after the glance block, with no 3D script.
    #[test]
    fn index_ranking_shows_distance_coverage_and_perfect_together() {
        let s = flipped_on_common_rows();
        let at = Place::new(Lang::En, "test");
        let html = render_index_at(&s, &Meta::default(), &Extras::default(), &at);
        let rank = tab(&html, "rank");
        for cell in ["rank-dist", "rank-cov", "rank-perfect"] {
            assert!(rank.contains(cell), "{cell}: {rank}");
        }
        // the full table is one click away
        let folded = rank.find("<details class=data>").unwrap();
        assert!(folded < rank.find("<h2 id=main-metrics>").unwrap());
        assert!(!html.contains("scatter3d"));
        assert!(!section_page("t", "").contains("scatter3d"));
    }

    /// Every chart lists its tools best first on its own metric, whatever
    /// order the tools are given in: higher first where higher is better,
    /// lower first where lower is, a tool without a value last, ties by name.
    #[test]
    fn every_glance_chart_lists_its_best_tool_first() {
        let s = glance_table(vec![
            // a: perfect on f, far on g (mean 3, perfect 50%)
            row("p", "x86_64", "f", "a", Some(0.0), 3),
            row("p", "x86_64", "g", "a", Some(6.0), 3),
            // b: close on both, perfect on neither (mean 1, perfect 0%)
            row("p", "x86_64", "f", "b", Some(1.0), 3),
            row("p", "x86_64", "g", "b", Some(1.0), 3),
            // c: nothing scored
            row("p", "x86_64", "f", "c", None, 3),
            row("p", "x86_64", "g", "c", None, 3),
        ]);
        let (a, b, c) = (&s.tools[0], &s.tools[1], &s.tools[2]);
        let h = glance_panels(&s, None, None, &[c, a, b], &SAMPLE, Lang::En);
        let order = |id: &str| -> Vec<&str> {
            let f = figure(&h, id);
            let mut at: Vec<(usize, &str)> = ["a", "b", "c"]
                .into_iter()
                .map(|t| (f.find(&format!(">{t}</text>")).unwrap(), t))
                .collect();
            at.sort();
            at.into_iter().map(|(_, t)| t).collect()
        };
        assert_eq!(order("perfect"), ["a", "b", "c"]);
        assert_eq!(order("mean-ged"), ["b", "a", "c"]);
    }

    /// `a` scores only the easy row, `b` both: over the rows each scored `a`
    /// ranks first, over the one row both scored `b` does.
    fn flipped_on_common_rows() -> Summary {
        glance_table(vec![
            row("p", "x86_64", "easy", "a", Some(1.0), 3),
            row("p", "x86_64", "easy", "b", Some(0.0), 3),
            row("p", "x86_64", "hard", "a", None, 3),
            row("p", "x86_64", "hard", "b", Some(9.0), 3),
        ])
    }

    /// The common-rows rank orders the tools by their mean over the rows every
    /// tool scored, with the same overlap rule as the leaderboard's rank.
    #[test]
    fn common_ranks_follow_the_mean_over_common_rows() {
        let s = flipped_on_common_rows();
        assert_eq!(s.common_rows, 1);
        assert_eq!(distance_ranks(&s)["a"].0, 1);
        let c = distance_ranks_on(&s, RankBasis::Common);
        assert_eq!((c["b"], c["a"]), ((1, false), (2, false)));
        assert_eq!(distance_order_on(&s, RankBasis::Common), ["b", "a"]);
        assert_eq!(distance_order_on(&s, RankBasis::Scored), distance_order(&s));
        // no common row: no common rank, the order keeps every tool
        let none = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(1.0), 3),
            row("p", "x86_64", "g", "b", Some(0.0), 3),
        ]);
        assert_eq!(none.common_rows, 0);
        assert!(distance_ranks_on(&none, RankBasis::Common).is_empty());
        assert_eq!(distance_order_on(&none, RankBasis::Common).len(), 2);
    }

    /// The main table in both orders: the leaderboard's, shown, and the
    /// common-rows one behind the toggle, hidden until it is chosen, without
    /// the column that compares a tool with the next one of the other order.
    #[test]
    fn main_table_has_a_common_rows_view_behind_a_toggle() {
        let s = flipped_on_common_rows();
        let html = render_main(&s, &Extras::default(), Lang::En);
        // the toggle is the ranking tab's, which these views follow
        assert!(!html.contains("data-basis-toggle"), "{html}");
        let scored = html.find("<div data-basis=scored>").unwrap();
        let common = html.find("<div data-basis=common hidden>").unwrap();
        assert!(scored < common, "{html}");
        let scored_view = &html[scored..common];
        let common_view = &html[common..];
        let at = |v: &str, t: &str| v.find(&format!(">{t}</a>")).unwrap();
        assert!(at(scored_view, "a") < at(scored_view, "b"));
        assert!(at(common_view, "b") < at(common_view, "a"));
        assert!(common_view.contains("<tr><td>1</td><td><a href=\"gaps-b.html\">"));
        let next = tr::DELTA_NEXT.get(Lang::En);
        assert!(
            scored_view.contains(next)
                && !common_view[..common_view.find("</table>").unwrap()].contains(next)
        );
    }

    /// Without a row every tool scored there is nothing to switch to: no
    /// toggle and one table, as before.
    #[test]
    fn no_common_rows_no_toggle() {
        let s = glance_table(vec![
            row("p", "x86_64", "f", "a", Some(1.0), 3),
            row("p", "x86_64", "g", "b", Some(0.0), 3),
        ]);
        let at = Place::new(Lang::En, "test");
        let html = render_index_at(&s, &Meta::default(), &Extras::default(), &at);
        // the script is on every page; with nothing to switch it finds no toggle
        assert!(
            !html.contains("class=basis-toggle") && !html.contains("<div data-basis"),
            "{html}"
        );
        assert!(!glance_panels(
            &s,
            None,
            None,
            &[&s.tools[0], &s.tools[1]],
            &SAMPLE,
            Lang::En
        )
        .contains("mean-ged-common"));
    }

    /// The glance block has the toggle too, and a second mean-GED panel over
    /// the common rows, hidden, in its own order; the other panels keep the
    /// leaderboard's order in both views.
    #[test]
    fn glance_has_a_hidden_common_rows_ged_panel() {
        let s = flipped_on_common_rows();
        let order = distance_order(&s);
        let h = glance_panels(&s, None, None, &order, &SAMPLE, Lang::En);
        assert!(h.contains("<figure class=glance-panel data-basis=scored id=glance-mean-ged>"));
        assert!(h.contains(
            "<figure class=glance-panel data-basis=common hidden id=glance-mean-ged-common>"
        ));
        let c = figure(&h, "mean-ged-common");
        assert!(
            c.find(">b</text>").unwrap() < c.find(">a</text>").unwrap(),
            "{c}"
        );
        assert!(c.contains(">0.0</text>") && c.contains(">1.0</text>") && !c.contains("glance-ci"));
        let g = figure(&h, "mean-ged");
        assert!(g.find(">a</text>").unwrap() < g.find(">b</text>").unwrap());
        let at = Place::new(Lang::En, "test");
        let html = render_index_at(&s, &Meta::default(), &Extras::default(), &at);
        let rank = tab(&html, "rank");
        let toggle = rank.find("data-basis-toggle").unwrap();
        let scored = rank.find("data-basis=scored>").unwrap();
        let common = rank
            .find("data-basis=common hidden><div class=rank-head")
            .unwrap();
        assert!(toggle < scored && scored < common, "{rank}");
        // the note on what common rows leave out comes with the common view
        assert!(rank.contains(&format!(
            "<p class=mute data-basis=common hidden>{}</p>",
            crate::i18n::common::BASIS_NOTE.get(Lang::En)
        )));
        // each view in its own order
        let at = |v: &str, t: &str| v.find(&format!("<span translate=no>{t}</span>")).unwrap();
        assert!(at(&rank[scored..common], "a") < at(&rank[scored..common], "b"));
        assert!(at(&rank[common..], "b") < at(&rank[common..], "a"));
    }

    /// The part of an index page behind the tab `id`.
    fn tab<'a>(html: &'a str, id: &str) -> &'a str {
        let start = html
            .find(&format!("<section class=tab id=tab-{id} "))
            .unwrap();
        let rest = &html[start + 1..];
        let end = rest.find("<section class=tab ").unwrap_or(rest.len());
        &html[start..start + 1 + end]
    }

    /// Both report pages carry the script that switches the views.
    #[test]
    fn pages_carry_the_view_switch() {
        let at = Place::new(Lang::En, "test");
        let s = flipped_on_common_rows();
        let html = render_index_at(&s, &Meta::default(), &Extras::default(), &at);
        assert!(html.contains(BASIS_JS) && section_page("t", "").contains(BASIS_JS));
    }

    /// The sample page lists the auxiliary metrics in the leaderboard's
    /// perfect-rate order without gap links; the leaderboard keeps its links.
    #[test]
    fn aux_table_can_leave_out_gap_links() {
        let mut t = Table::new();
        for r in [
            row("p1", "x86_64", "f", "a", Some(4.0), 3),
            row("p1", "x86_64", "f", "z", Some(0.0), 3),
        ] {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        let s = summarize(&t, 20);
        let x = Extras::default();
        let c = crate::language::Language::C;
        let board = aux_table(&s, &x, c, Lang::En, AuxOptions { gap_links: true });
        assert!(board.find("gaps-z.html").unwrap() < board.find("gaps-a.html").unwrap());
        let sample = aux_table(&s, &x, c, Lang::En, AuxOptions { gap_links: false });
        assert!(!sample.contains("gaps-"));
        // the leaderboard's order: z (perfect) before a
        assert!(sample.find("<td>z</td>").unwrap() < sample.find("<td>a</td>").unwrap());
        // the same cells otherwise
        assert_eq!(
            sample.matches("<td>").count(),
            board.matches("<td>").count()
        );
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
        // the sentence that names the columns is on the about page
        let pages = |x: &Extras, l: Lang| {
            let (index, about) = index_pages_at(&s, &Meta::default(), x, &Place::new(l, ""));
            (index, about)
        };
        let (with, with_about) = pages(&Extras::default(), Lang::En);
        assert!(with.contains("<th>recompiles</th><th>byte match</th>"));
        assert!(with_about.contains("including recompilation (byte match)"));
        let x = Extras {
            no_recompile: true,
            ..Default::default()
        };
        let (without, without_about) = pages(&x, Lang::En);
        assert!(!without.contains("<th>recompiles</th>"));
        assert!(!without.contains("<th>byte match</th>"));
        assert!(!without_about.contains("including recompilation"));
        assert_eq!(cols(&with), cols(&without) + 2);
        // in every language: the columns and the sentence that names them go
        // together, and the page with the column is the one it always was
        let args = [num(s.rows), num(s.common_rows)];
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        for l in Lang::ALL {
            let at = Place::new(l, "");
            let (with, with_about) = index_pages_at(&s, &Meta::default(), &Extras::default(), &at);
            let (without, without_about) = index_pages_at(&s, &Meta::default(), &x, &at);
            let heads = format!(
                "<th>{}</th><th>{}</th>",
                tr::RECOMPILES.get(l),
                tr::BYTE_MATCH.get(l)
            );
            assert!(with.contains(&heads), "{l:?}");
            assert!(with_about.contains(&tr::AUX_P.fill(l, &args)), "{l:?}");
            assert!(!without.contains(&heads), "{l:?}");
            assert!(!without_about.contains(&tr::AUX_P.fill(l, &args)), "{l:?}");
            assert!(
                without_about.contains(&tr::AUX_P_NO_RECOMPILE.fill(l, &args)),
                "{l:?}"
            );
            assert_eq!(cols(&with), cols(&without) + 2, "{l:?}");
        }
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
        // the top bar carries the logo itself, not a text stand-in
        assert!(html.contains("<span class=brand-mark aria-hidden=true><svg"));
        assert!(html.contains("data-theme-toggle"));
        assert!(html.contains("class=table-scroll tabindex=0"));
        assert!(html.contains("id=main-metrics"));
        assert!(html.contains("<!-- publication-nav -->"));
        assert!(html.contains("summary.json"));
        assert!(html.contains("b&lt;x&gt;"));
    }

    /// Only words change between the languages: every data cell and headline
    /// number is byte-identical in English, Korean and Chinese, the label
    /// cells carry the same numbers, and the translated pages mirror the
    /// English paths under ko/ and zh/ and link to the one copy of the data.
    #[test]
    fn every_language_shows_the_same_numbers() {
        let mut t = table();
        let r = row("p1", "x86_64", "f", "c", Some(1.0), 3);
        t.get_mut(&r.key).unwrap().insert("c".into(), r);
        // rows that fill the Union-with-control-flow and Joern-recovered columns
        for (f, tool, ged, recovered) in [
            ("loop", "a", 0.0, true),
            ("loop", "b<x>", 2.0, false),
            ("loop", "c", 0.0, true),
        ] {
            let mut r = row("p3", "x86_64", f, tool, Some(ged), 9);
            r.joern_ged = Some(GedScore {
                value: ged,
                exact: true,
                ..Default::default()
            });
            if recovered {
                r.tags.push(crate::dataset::JOERN_PARSE_RECOVERED.into());
            }
            t.entry(r.key.clone()).or_default().insert(tool.into(), r);
        }
        let mut bs = crate::boundaries::Summary::default();
        for (k, f1) in [
            ("a no-unwind", 0.9),
            ("a as-built", 0.95),
            ("b<x> no-unwind", 0.8),
            ("b<x> as-built", 0.85),
        ] {
            bs.overall.insert(
                k.into(),
                crate::boundaries::Rates {
                    binaries: 4,
                    failed_binaries: 1,
                    start_f1: f1,
                    ..Default::default()
                },
            );
        }
        let mut sp = crate::speed::Summary::default();
        let track = sp.overall.entry("decompile".into()).or_default();
        for (tool, ms) in [("a", 2.0), ("b<x>", 50.0), ("c", 9.0)] {
            let mut v = crate::speed::Speed::default();
            v.cpu_ms_per_function = ms;
            v.binaries = 3;
            track.insert(tool.into(), v);
        }
        let x = Extras {
            boundaries: Some(bs),
            speed: Some(sp),
            no_recompile: false,
        };
        let meta = Meta {
            title: "T".into(),
            corpus: "c & d".into(),
            pins: [("corpus".to_string(), "rev 1".to_string())].into(),
            notes: vec!["n".into()],
            ..Default::default()
        };
        let files = site_localized(&t, &meta, 200, 3, &x, "dedup");
        assert_eq!(files, site_localized(&t, &meta, 200, 3, &x, "dedup"));
        let by: BTreeMap<&str, &str> = files
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_str()))
            .collect();
        // the data files exist once, next to the English pages
        assert!(by.contains_key("dedup/summary.json") && by.contains_key("dedup/gaps-a.json"));
        assert!(!by
            .keys()
            .any(|k| !k.starts_with("dedup/") && k.ends_with(".json")));
        for name in ["index.html", "gaps-a.html", "gaps-b_x_.html", "gaps-c.html"] {
            let en = by[format!("dedup/{name}").as_str()];
            let data = cells::data(en);
            assert!(
                data.len() > if name == "index.html" { 100 } else { 10 },
                "{name}: {}",
                data.len()
            );
            assert!(en.contains("<html lang=en>"));
            for (lang, tag, heading) in [
                (
                    "ko",
                    "ko",
                    if name == "index.html" {
                        "주요 지표"
                    } else {
                        "함수 크기별"
                    },
                ),
                (
                    "zh",
                    "zh-Hans",
                    if name == "index.html" {
                        "主要指标"
                    } else {
                        "按函数规模"
                    },
                ),
            ] {
                let page = by[format!("{lang}/dedup/{name}").as_str()];
                assert_eq!(cells::data(page), data, "{lang}/{name}: data cells differ");
                assert_eq!(
                    cells::label_numbers(page),
                    cells::label_numbers(en),
                    "{lang}/{name}"
                );
                assert!(
                    page.contains(&format!("<html lang={tag}>")),
                    "{lang}/{name}"
                );
                assert!(page.contains(heading), "{lang}/{name} lacks {heading}");
                // the switcher leads to the same page in every language
                assert!(page.contains(&format!("href=\"../../dedup/{name}\" hreflang=en")));
                assert!(en.contains(&format!("href=\"../ko/dedup/{name}\" hreflang=ko")));
            }
        }
        // the auxiliary table: as many heads as cells in every row, in every
        // language, and the two columns #116 added are translated, not dropped
        let aux = |page: &str| -> (usize, Vec<usize>) {
            let a = &page[page.find("id=auxiliary").unwrap()..];
            let a = &a[a.find("<table>").unwrap()..a.find("</table>").unwrap()];
            let mut rows = a.split("<tr>").skip(1);
            let heads = rows.next().unwrap().matches("<th>").count();
            (heads, rows.map(|r| r.matches("<td").count()).collect())
        };
        let (heads, rows) = aux(by["dedup/index.html"]);
        assert_eq!(heads, 22);
        assert!(
            rows.len() == 3 && rows.iter().all(|n| *n == heads),
            "{rows:?}"
        );
        for (l, lang) in [
            (Lang::En, "dedup"),
            (Lang::Ko, "ko/dedup"),
            (Lang::Zh, "zh/dedup"),
        ] {
            let page = by[format!("{lang}/index.html").as_str()];
            assert_eq!(aux(page), (heads, rows.clone()), "{lang}");
            for h in [
                crate::i18n::report::UNION_WITH_CONTROL_FLOW,
                crate::i18n::report::JOERN_PARSE_RECOVERED,
            ] {
                assert!(
                    page.contains(&format!("<th>{}</th>", h.get(l))),
                    "{lang}: {}",
                    h.key
                );
            }
        }
        let s = summarize(&t, 20);
        assert!(
            s.overall["a"].joern_parse_recovered > 0 && s.overall["a"].branching_union_perfect > 0
        );
        assert!(by["ko/dedup/index.html"].contains("href=\"../../dedup/summary.json\">JSON</a>"));
        assert!(by["dedup/index.html"].contains("href=\"summary.json\">JSON</a>"));
        // the publication nav is filled in per language by ci/publication_nav.py
        for l in [
            "dedup/index.html",
            "ko/dedup/index.html",
            "zh/dedup/index.html",
        ] {
            assert!(by[l].contains("<!-- publication-nav -->"));
        }
    }

    #[test]
    fn thousands() {
        assert_eq!(num(0), "0");
        assert_eq!(num(1234567), "1,234,567");
        assert_eq!(num(999), "999");
    }
}
