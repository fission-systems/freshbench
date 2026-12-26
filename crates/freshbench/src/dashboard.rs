//! The charts and tabs of the leaderboard page. Plain HTML: bars are boxes
//! sized in percent, so the page stays readable on a narrow screen, and the
//! same input gives the same bytes. It draws what it is given and computes no
//! metric.

use std::fmt::Write as _;

use crate::report::{esc, file_safe, tool_badge};

/// One tool of the ranking chart. `lo` and `hi` bound its mean distance.
pub struct RankRow {
    pub tool: String,
    /// the rank as the table prints it
    pub rank: String,
    pub lo: f64,
    pub hi: f64,
    /// rows the distance is over; 0 draws no distance
    pub scored: u64,
    pub rows: u64,
    pub coverage: f64,
    pub perfect: Option<f64>,
}

/// Column heads of the ranking chart, already in the page's language.
pub struct RankLabels<'a> {
    pub chart: &'a str,
    pub tool: &'a str,
    pub distance: &'a str,
    pub coverage: &'a str,
    pub perfect: &'a str,
}

/// A share of the axis in percent, clamped to it; 0 when the axis is empty.
fn at(v: f64, max: f64) -> f64 {
    if max > 0.0 && v.is_finite() {
        (100.0 * v / max).clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// A rate as a bar with its number.
fn meter(class: &str, label: &str, v: Option<f64>) -> String {
    let label = esc(label);
    match v {
        Some(v) => format!(
            "<span class=\"cell {class}\" role=cell data-label=\"{label}\"><span class=meter><i style=\"width:{:.2}%\"></i></span><b>{:.1}%</b></span>",
            at(v, 1.0),
            100.0 * v
        ),
        None => format!("<span class=\"cell {class}\" role=cell data-label=\"{label}\"><span class=meter></span><b>-</b></span>"),
    }
}

/// Rows where every scored tool above has a strictly smaller upper bound than
/// the lower bound of every scored tool at or below this row.
fn bound_gap_before(rows: &[RankRow]) -> Vec<bool> {
    let n = rows.len();
    let mut min_lo_from = vec![None::<f64>; n + 1];
    for i in (0..n).rev() {
        min_lo_from[i] = match (rows[i].scored > 0, min_lo_from[i + 1]) {
            (true, Some(next)) => Some(rows[i].lo.min(next)),
            (true, None) => Some(rows[i].lo),
            (false, next) => next,
        };
    }
    let mut max_hi = None::<f64>;
    let mut gaps = vec![false; n];
    for (i, r) in rows.iter().enumerate() {
        if r.scored > 0 {
            if let (Some(hi), Some(lo)) = (max_hi, min_lo_from[i]) {
                gaps[i] = hi < lo;
            }
            max_hi = Some(max_hi.map_or(r.hi, |m| m.max(r.hi)));
        }
    }
    gaps
}

/// The ranking: one row per tool, its distance as a range on an axis from 0 to
/// `max` with the ranked (upper) end marked, beside its coverage and perfect
/// rate. `basis` names the view the common-rows toggle switches.
pub fn ranking(rows: &[RankRow], max: f64, basis: &str, hidden: bool, l: &RankLabels) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let gaps = bound_gap_before(rows);
    let mut h = format!(
        "<div class=rank role=table aria-label=\"{}\" data-basis={}{}><div class=rank-head role=row><span role=columnheader>#</span><span role=columnheader>{}</span><span role=columnheader>{}</span><span role=columnheader>{}</span><span role=columnheader>{}</span></div>",
        esc(l.chart),
        esc(basis),
        if hidden { " hidden" } else { "" },
        esc(l.tool),
        esc(l.distance),
        esc(l.coverage),
        esc(l.perfect),
    );
    for (i, r) in rows.iter().enumerate() {
        let class = if gaps[i] {
            "class=\"rank-row rank-gap\""
        } else {
            "class=rank-row"
        };
        let _ = write!(
            h,
            "<div {class} role=row><span class=rank-no role=cell>{}</span><span class=rank-tool role=cell><a href=\"gaps-{}.html\">{}<span translate=no>{}</span></a></span>",
            esc(&r.rank),
            esc(&file_safe(&r.tool)),
            tool_badge(&r.tool),
            esc(&r.tool),
        );
        if r.scored > 0 {
            let range = if r.lo < r.hi {
                format!("{:.1}\u{2013}{:.1}", r.lo, r.hi)
            } else {
                format!("{:.1}", r.hi)
            };
            let _ = write!(
                h,
                "<span class=\"cell rank-dist\" role=cell><span class=track><i class=range style=\"left:{:.2}%;width:{:.2}%\"></i><i class=dot style=\"left:{:.2}%\"></i></span><b>{:.1}</b><small>{range}</small></span>",
                at(r.lo, max),
                at(r.hi, max) - at(r.lo, max),
                at(r.hi, max),
                r.hi,
            );
        } else {
            h +=
                "<span class=\"cell rank-dist\" role=cell><span class=track></span><b>-</b></span>";
        }
        h += &meter("rank-cov", l.coverage, Some(r.coverage));
        h += &meter("rank-perfect", l.perfect, r.perfect);
        h += "</div>";
    }
    h + "</div>"
}

/// The difference of two neighbours of the ranking, `a - b`, with its interval.
pub struct Diff {
    pub a: String,
    pub b: String,
    pub est: f64,
    pub lo: f64,
    pub hi: f64,
    pub verdict: String,
    /// the order of the pair is supported
    pub apart: bool,
}

fn signed(v: f64) -> String {
    if v > 0.0 {
        format!("+{v:.1}")
    } else {
        format!("{v:.1}")
    }
}

/// Every pair's interval on one axis with zero in the middle.
pub fn differences(diffs: &[Diff], aria: &str) -> String {
    let max = diffs
        .iter()
        .flat_map(|d| [d.lo.abs(), d.hi.abs()])
        .fold(0.0, f64::max);
    if diffs.is_empty() {
        return String::new();
    }
    let x = |v: f64| {
        if max > 0.0 {
            50.0 + at(v.abs(), max) / 2.0 * v.signum()
        } else {
            50.0
        }
    };
    let mut h = format!("<div class=diffs role=list aria-label=\"{}\">", esc(aria));
    for d in diffs {
        let _ = write!(
            h,
            "<div class=\"diff{}\" role=listitem><span class=diff-pair translate=no>{} / {}</span><span class=diff-axis><i class=range style=\"left:{:.2}%;width:{:.2}%\"></i><i class=dot style=\"left:{:.2}%\"></i></span><span class=diff-value>{} [{}, {}]</span><span class=diff-verdict>{}</span></div>",
            if d.apart { " apart" } else { "" },
            esc(&d.a),
            esc(&d.b),
            x(d.lo),
            x(d.hi) - x(d.lo),
            x(d.est),
            signed(d.est),
            signed(d.lo),
            signed(d.hi),
            esc(&d.verdict),
        );
    }
    h + "</div>"
}

/// What happened to a tool's rows: scored, unscored, no output, abstain and
/// missing, which do not overlap. `note` names the failures.
pub struct Outcomes {
    pub tool: String,
    pub parts: [u64; 5],
    pub note: String,
}

/// One stacked bar per tool.
pub fn outcomes(rows: &[Outcomes], names: [&str; 5], aria: &str, table_label: &str) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let mut h = format!(
        "<div class=outcomes role=list aria-label=\"{}\"><ul class=legend>",
        esc(aria)
    );
    for (i, n) in names.iter().enumerate() {
        let _ = write!(h, "<li><i class=o{i}></i>{}</li>", esc(n));
    }
    h += "</ul>";
    for r in rows {
        let all: u64 = r.parts.iter().sum();
        let spoken: Vec<String> = names
            .iter()
            .zip(r.parts)
            .map(|(n, v)| format!("{n} {v}"))
            .collect();
        let spoken = format!("{}: {}", r.tool, spoken.join(", "));
        let _ = write!(
            h,
            "<div class=outcome role=listitem title=\"{}\" aria-label=\"{}\"><span translate=no>{}</span><span class=stack>",
            esc(&spoken),
            esc(&spoken),
            esc(&r.tool)
        );
        for (i, v) in r.parts.into_iter().enumerate() {
            if v > 0 {
                let _ = write!(
                    h,
                    "<i class=o{i} style=\"width:{:.2}%\"></i>",
                    at(v as f64, all as f64)
                );
            }
        }
        let _ = write!(
            h,
            "</span><b>{:.1}%</b><small>{}</small></div>",
            at(r.parts[0] as f64, all as f64),
            esc(&r.note)
        );
    }
    // the same counts as a table: colour is not the only way to read them
    let mut table = String::from("<table><tr><th></th>");
    for n in names {
        let _ = write!(table, "<th>{}</th>", esc(n));
    }
    table += "</tr>";
    for r in rows {
        let _ = write!(table, "<tr><td>{}</td>", esc(&r.tool));
        for v in r.parts {
            let _ = write!(table, "<td>{v}</td>");
        }
        table += "</tr>";
    }
    table += "</table>";
    h + "</div>" + &details(table_label, &table)
}

/// The page's sections behind tabs: `(id, label, body)`. A section without a
/// body is left out. Without script every section shows, one after another;
/// `report-tabs.js` shows one at a time and follows the address.
pub fn tabs(sections: &[(&str, &str, &str)]) -> String {
    let mut nav = String::from("<div class=dash data-dash><nav class=tabs>");
    let mut body = String::new();
    for (id, label, html) in sections {
        if html.is_empty() {
            continue;
        }
        let _ = write!(
            nav,
            "<a href=\"#tab-{id}\" data-tab-link={id}>{}</a>",
            esc(label)
        );
        let _ = write!(
            body,
            "<section class=tab id=tab-{id} data-tab={id}>{html}</section>"
        );
    }
    nav + "</nav>" + &body + "</div>"
}

/// A table behind a click.
pub fn details(summary: &str, html: &str) -> String {
    if html.is_empty() {
        return String::new();
    }
    format!(
        "<details class=data><summary>{}</summary>{html}</details>",
        esc(summary)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(tool: &str, lo: f64, hi: f64, scored: u64) -> RankRow {
        RankRow {
            tool: tool.into(),
            rank: "1 \u{2248}".into(),
            lo,
            hi,
            scored,
            rows: 10,
            coverage: scored as f64 / 10.0,
            perfect: Some(0.25),
        }
    }

    const LABELS: RankLabels = RankLabels {
        chart: "ranking",
        tool: "Tool",
        distance: "Distance",
        coverage: "Coverage",
        perfect: "Perfect",
    };

    #[test]
    fn a_rank_row_places_its_range_and_values_on_the_shared_axis() {
        let h = ranking(
            &[rank("a<b", 20.0, 30.0, 8)],
            40.0,
            "scored",
            false,
            &LABELS,
        );
        assert!(h.contains("data-basis=scored"), "{h}");
        assert!(!h.contains(" hidden"), "{h}");
        assert!(h.contains("a&lt;b") && !h.contains("a<b"), "{h}");
        // the link in the form a holdout report removes (sample_rotation::aggregate_only),
        // inside the cell, so the row keeps its columns without it
        assert!(
            h.contains("<span class=rank-tool role=cell><a href=\"gaps-a_b.html\">"),
            "{h}"
        );
        // lower bound at half the axis, a quarter wide; the point at three quarters
        assert!(
            h.contains("class=range style=\"left:50.00%;width:25.00%\""),
            "{h}"
        );
        assert!(h.contains("class=dot style=\"left:75.00%\""), "{h}");
        assert!(
            h.contains("20.0\u{2013}30.0") && h.contains("80.0%") && h.contains("25.0%"),
            "{h}"
        );
    }

    #[test]
    fn a_tool_that_scored_nothing_has_no_distance_mark() {
        let mut r = rank("a", 0.0, 0.0, 0);
        r.perfect = None;
        let h = ranking(&[r], 40.0, "common", true, &LABELS);
        assert!(h.contains("data-basis=common hidden"), "{h}");
        // a distance over no row is not a distance of zero
        assert!(
            !h.contains("class=dot") && !h.contains("0.0\u{2013}"),
            "{h}"
        );
    }

    #[test]
    fn differences_are_drawn_around_zero_and_say_whether_they_are_separated() {
        let d = |a: &str, est: f64, lo: f64, hi: f64, apart: bool| Diff {
            a: a.into(),
            b: "z".into(),
            est,
            lo,
            hi,
            verdict: if apart { "separated" } else { "not separated" }.into(),
            apart,
        };
        let h = differences(
            &[
                d("a", -2.0, -4.0, -1.0, true),
                d("b", 0.5, -1.0, 2.0, false),
            ],
            "pairs",
        );
        // the axis is symmetric: 4 is the largest bound, so zero is in the middle
        assert!(h.contains("left:0.00%;width:37.50%"), "{h}");
        assert_eq!(h.matches("class=\"diff apart\"").count(), 1, "{h}");
        assert!(
            h.contains("-2.0 [-4.0, -1.0]") && h.contains("+0.5 [-1.0, +2.0]"),
            "{h}"
        );
        assert_eq!(differences(&[], "pairs"), "");
    }

    #[test]
    fn outcomes_split_every_row_of_a_tool() {
        let h = outcomes(
            &[Outcomes {
                tool: "a".into(),
                parts: [6, 2, 1, 1, 0],
                note: "timeout 2".into(),
            }],
            ["scored", "unscored", "no output", "abstain", "missing"],
            "outcomes",
            "Table",
        );
        assert!(h.contains("class=o0 style=\"width:60.00%\""), "{h}");
        assert!(h.contains("class=o1 style=\"width:20.00%\""), "{h}");
        assert!(
            !h.contains("class=o4 style"),
            "a part of no row is not drawn: {h}"
        );
        assert!(
            h.contains("a: scored 6, unscored 2, no output 1, abstain 1, missing 0"),
            "{h}"
        );
        assert!(h.contains("timeout 2"), "{h}");
        // the counts are also a table: colour is not the only way to read them
        assert!(
            h.contains("<details class=data><summary>Table</summary><table>"),
            "{h}"
        );
        assert!(
            h.contains("<th>abstain</th>")
                && h.contains("<td>a</td><td>6</td><td>2</td><td>1</td><td>1</td><td>0</td>"),
            "{h}"
        );
    }

    #[test]
    fn tabs_link_to_their_sections_and_work_without_script() {
        let h = tabs(&[
            ("rank", "Ranking", "<p>one</p>"),
            ("cost", "Cost", "<p>two</p>"),
        ]);
        assert!(h.contains("href=\"#tab-rank\" data-tab-link=rank"), "{h}");
        assert!(
            h.contains("<section class=tab id=tab-cost data-tab=cost>"),
            "{h}"
        );
        // nothing is hidden until the script runs
        assert!(!h.contains(" hidden"), "{h}");
        // a tab without content is left out, link and section
        let h = tabs(&[("rank", "Ranking", "<p>one</p>"), ("cost", "Cost", "")]);
        assert!(!h.contains("cost"), "{h}");
    }

    #[test]
    fn details_keep_the_table_one_click_away() {
        assert_eq!(
            details("Table", "<table></table>"),
            "<details class=data><summary>Table</summary><table></table></details>"
        );
        assert_eq!(details("Table", ""), "");
    }

    #[test]
    fn ranking_marks_a_gap_only_when_bounds_above_and_below_do_not_overlap() {
        let rows = vec![
            rank("unlace", 24.4, 33.7, 8),
            rank("kuna", 26.5, 36.1, 8),
            rank("ghidra", 41.2, 49.0, 6),
            rank("fission", 42.6, 49.8, 10),
        ];
        assert_eq!(bound_gap_before(&rows), vec![false, false, true, false]);
        let h = ranking(&rows, 60.0, "scored", false, &LABELS);
        assert_eq!(h.matches("class=\"rank-row rank-gap\"").count(), 1, "{h}");
        assert!(
            h.contains("class=\"rank-row rank-gap\" role=row><span class=rank-no role=cell>1 \u{2248}</span><span class=rank-tool role=cell><a href=\"gaps-ghidra.html\">"),
            "{h}"
        );

        // touching bounds overlap, so no gap line
        assert_eq!(
            bound_gap_before(&[rank("a", 10.0, 20.0, 1), rank("b", 20.0, 30.0, 1)]),
            vec![false, false]
        );
        // a wide bound spanning across the cut prevents a gap line
        assert_eq!(
            bound_gap_before(&[
                rank("a", 10.0, 20.0, 1),
                rank("b", 5.0, 25.0, 1),
                rank("c", 21.0, 30.0, 1),
            ]),
            vec![false, false, false]
        );
        // unscored trailing rows never get a gap line
        assert_eq!(
            bound_gap_before(&[rank("a", 10.0, 20.0, 1), rank("u", 0.0, 0.0, 0)]),
            vec![false, false]
        );
    }
}
