//! Per-row comparison of two sample runs of one tool (`freshbench sample diff`):
//! the regression check of the reusable tool-CI action
//! (`.github/actions/tool-ci`, `docs/tool-ci.md`).
//!
//! `sample check` compares counts, so ten rows that lose a perfect score and ten
//! that gain one pass it. This compares every row: a row whose GED status
//! (perfect > scored > not scored) or whose types-perfect flag got worse is a
//! regression, whatever the other rows did, and the check fails when there are
//! more regressed rows than allowed (none by default).
//!
//! It reads rows only, never outputs, and computes no score: both files come
//! from the normal scorer (`sample run`), and two files of different scorers are
//! refused instead of compared. NON_SCORING: nothing here changes a row.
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
    /// a status got worse (GED level or types perfect), whatever else improved
    Regressed,
    /// a status got better and none got worse
    Improved,
    /// no status moved, but the GED value or the type counts did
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
    pub changed: usize,
    pub unchanged: usize,
    pub max_regressions: usize,
    pub passed: bool,
    /// every row that is not unchanged, regressed first, then by build and name
    pub rows: Vec<RowChange>,
}

/// Read a rows file (JSON lines, `.gz` allowed).
pub fn read_rows(path: &Path) -> Result<Vec<Row>> {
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

fn side_of(r: &Row) -> RowSide {
    let (level, status, ged, exact) = match (r.outcome, &r.ged) {
        (Outcome::Scored, Some(g)) if g.value == 0.0 => (
            Level::Perfect,
            "perfect".to_string(),
            Some(g.value),
            g.exact,
        ),
        (Outcome::Scored, Some(g)) => (Level::Scored, "scored".to_string(), Some(g.value), g.exact),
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
            (Level::NotScored, s, None, false)
        }
    };
    RowSide {
        level,
        status,
        ged,
        ged_exact: exact,
        types_perfect: r.types.as_ref().map(|t| t.perfect),
        types: r.types.as_ref().map(|t| {
            format!(
                "params {}/{}, locals {}/{}",
                t.params_right, t.params_truth, t.locals_matched, t.locals_truth
            )
        }),
    }
}

fn totals(label: &str, m: &BTreeMap<RowKey, RowSide>, common: &BTreeSet<&RowKey>) -> Totals {
    Totals {
        label: label.to_string(),
        rows: m.len(),
        scored: m.values().filter(|s| s.level >= Level::Scored).count(),
        perfect: m.values().filter(|s| s.level == Level::Perfect).count(),
        types_perfect: m.values().filter(|s| s.types_perfect == Some(true)).count(),
        // a fold from +0.0: an empty f64 sum is -0.0
        distance_on_common: common
            .iter()
            .filter_map(|k| m[*k].ged)
            .fold(0.0, |a, g| a + g),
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

/// Compare two runs of one tool on the same rows.
pub fn diff(
    base: &[Row],
    head: &[Row],
    labels: (&str, &str),
    max_regressions: usize,
) -> Result<Diff> {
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
        if hs.level < bs.level {
            worse.push(format!("GED {} -> {}", bs.status, hs.status));
        } else if hs.level > bs.level {
            better.push(format!("GED {} -> {}", bs.status, hs.status));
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
        let ged_delta = match (bs.ged, hs.ged) {
            (Some(x), Some(y)) => Some(y - x),
            _ => None,
        };
        let moved =
            ged_delta.is_some_and(|d| d != 0.0) || bs.types != hs.types || bs.status != hs.status;
        let verdict = if !worse.is_empty() {
            Verdict::Regressed
        } else if !better.is_empty() {
            Verdict::Improved
        } else if moved {
            Verdict::Changed
        } else {
            unchanged += 1;
            continue;
        };
        let mut reasons = worse;
        reasons.extend(better);
        if verdict == Verdict::Changed {
            if let Some(d) = ged_delta.filter(|d| *d != 0.0) {
                reasons.push(format!("GED {d:+}"));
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
        changed: count(Verdict::Changed),
        unchanged,
        max_regressions,
        passed: regressed <= max_regressions,
        rows,
    })
}

fn ged_cell(s: &RowSide) -> String {
    match s.ged {
        Some(g) if s.ged_exact => format!("{g}"),
        Some(g) => format!("≤{g}"),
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

/// The comment / job summary. `keep` rows are listed per verdict; the rest are
/// in `diff.json`.
pub fn render_markdown(d: &Diff, keep: usize) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "{COMMENT_MARK}:{} -->", d.tool);
    let verdict = if d.passed { "passed" } else { "FAILED" };
    let _ = writeln!(
        o,
        "### FreshBench sample diff for `{}`: {verdict}\n",
        d.tool
    );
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
    let _ = writeln!(
        o,
        "| types perfect | {} | {} |\n",
        d.base.types_perfect, d.head.types_perfect
    );
    let _ = writeln!(
        o,
        "**{} regressed, {} improved, {} changed otherwise, {} unchanged.** The check fails \
         when more than {} rows regressed (a row regresses when its GED status, perfect > \
         scored > not scored, or its types-perfect flag got worse; rows that improved elsewhere \
         do not offset it).\n",
        d.regressed, d.improved, d.changed, d.unchanged, d.max_regressions
    );
    for (v, title) in [
        (Verdict::Regressed, "Regressed"),
        (Verdict::Improved, "Improved"),
        (Verdict::Changed, "Changed otherwise (no status moved)"),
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
        "Scorer `{}`. `≤` marks a GED that is an upper bound, not the exact distance.",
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
    fn every_status_drop_is_a_regression_and_a_value_move_is_not() {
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
        assert_eq!(
            v["worse_value"],
            (Verdict::Changed, vec!["GED +5".to_string()])
        );
        assert_eq!(v["gained"].0, Verdict::Improved);
        assert_eq!((d.regressed, d.improved, d.changed), (3, 1, 1));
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
}
