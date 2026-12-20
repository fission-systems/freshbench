//! `diff.html`: a sample diff (`sample_diff::Diff`) as one readable page.
//!
//! The same facts as `diff.md` and `diff.json`, arranged so a developer sees in
//! this order: did the gate pass, what moved in the numbers (mean GED, tail,
//! proven regressions), how the functions split into worse / unproven / better
//! / unchanged, where the GED distribution shifted, and which functions to open
//! first. Nothing here is computed again: every number is a field of the `Diff`.
//!
//! A sample result, never a ranking. NON_SCORING.

use std::fmt::Write as _;

use crate::comparison_evidence::Comparison;
use crate::sample_diff::{Diff, RowChange, RowSide, Verdict, GED_BUCKETS};
use crate::viewkit::{change, esc, n2, nice_axis, page};

pub(crate) fn kpi(label: &str, value: &str, delta: &str, class: &str, note: &str) -> String {
    format!(
        "<div class=kpi><p class=k>{}</p><p class=v>{}</p><p class=\"d {}\">{}</p><p class=n>{}</p></div>",
        esc(label),
        esc(value),
        class,
        esc(delta),
        esc(note)
    )
}

fn opt(v: Option<f64>) -> String {
    v.map_or("-".to_string(), n2)
}

fn kpis(d: &Diff) -> String {
    let mut o = String::from("<div class=kpis>");
    // the headline number and its tail: both lower is better
    match (d.base.mean_ged_on_common, d.head.mean_ged_on_common) {
        (Some(b), Some(h)) => {
            let (t, c) = change(b, h, true);
            o += &kpi(
                "Mean GED",
                &n2(h),
                &t,
                c,
                &format!("base {} · {} rows scored in both", n2(b), d.common_scored),
            );
        }
        _ => o += &kpi("Mean GED", "-", "", "flat", "no row scored in both"),
    }
    match (d.base.ged_p95, d.head.ged_p95) {
        (Some(b), Some(h)) => {
            let (t, c) = change(b, h, true);
            o += &kpi(
                "GED p95 (worst 5%)",
                &n2(h),
                &t,
                c,
                &format!(
                    "base {} · p99 {} → {}",
                    n2(b),
                    opt(d.base.ged_p99),
                    opt(d.head.ged_p99)
                ),
            );
        }
        _ => o += &kpi("GED p95", "-", "", "flat", "no row scored in both"),
    }
    let (rc, rt) = if d.regressed == 0 {
        ("good", "none")
    } else {
        ("bad", "needs a fix")
    };
    o += &kpi(
        "Regressions",
        &d.regressed.to_string(),
        &format!("{} {rt}", if d.regressed == 0 { "✓" } else { "✕" }),
        rc,
        &format!("the gate allows {}", d.max_regressions),
    );
    o += &kpi(
        "Improved",
        &d.improved.to_string(),
        if d.improved > 0 {
            "▲ proven better"
        } else {
            "none"
        },
        if d.improved > 0 { "good" } else { "flat" },
        "status gained or GED proven lower",
    );
    o += &kpi(
        "Unproven",
        &d.uncertain.to_string(),
        if d.uncertain > 0 {
            "? bounds overlap"
        } else {
            "none"
        },
        if d.uncertain > 0 { "warn" } else { "flat" },
        "GED differs, neither side proven",
    );
    let (b, h) = (d.base.scored, d.head.scored);
    let (t, c) = change(b as f64, h as f64, false);
    o += &kpi(
        "Rows scored",
        &format!("{h}/{}", d.head.rows),
        &t,
        c,
        &format!("base {b}/{}", d.base.rows),
    );
    o += "</div>";
    o
}

/// The split of the rows by what became of them: one bar, a 2px gap between
/// segments, a legend with the counts (the bar's labels, so colour is not
/// alone).
fn split(d: &Diff) -> String {
    let total = d.base.rows.max(1);
    let parts = [
        ("Regressed", d.regressed, "var(--bad)"),
        ("Unproven", d.uncertain, "var(--s4)"),
        ("Improved", d.improved, "var(--good)"),
        ("Changed, within tolerance", d.changed, "var(--s7)"),
        ("Unchanged", d.unchanged, "var(--neutral)"),
    ];
    let w = 1000.0;
    let mut svg =
        format!("<svg viewBox=\"0 0 {w} 44\" role=img aria-label=\"rows by what became of them\">");
    let mut x = 0.0;
    let mut legend = String::from("<ul class=legend>");
    for (name, n, color) in parts {
        if n > 0 {
            let seg = w * n as f64 / total as f64;
            let _ = write!(
                svg,
                "<rect x=\"{:.2}\" y=\"4\" width=\"{:.2}\" height=\"36\" rx=\"4\" fill=\"{color}\" stroke=\"var(--surface)\" stroke-width=\"2\"><title>{}: {n} of {total} rows</title></rect>",
                x,
                (seg - 0.0).max(3.0),
                esc(name)
            );
            x += seg;
        }
        let _ = write!(
            legend,
            "<li><span class=sw style=\"background:{color}\"></span>{} <b>{n}</b></li>",
            esc(name)
        );
    }
    svg += "</svg>";
    legend += "</ul>";
    format!("{svg}{legend}")
}

/// The GED histogram, base and head side by side, over the rows scored on both.
fn histogram(d: &Diff) -> String {
    let (b, h) = (&d.base.ged_histogram, &d.head.ged_histogram);
    if b.len() != GED_BUCKETS.len() || h.len() != GED_BUCKETS.len() || d.common_scored == 0 {
        return "<p class=empty>No row is scored on both sides.</p>".to_string();
    }
    let (max, step) = nice_axis(b.iter().chain(h).copied().max().unwrap_or(1).max(1) as f64);
    let (vw, vh, left, top, bottom) = (760.0, 300.0, 44.0, 22.0, 46.0);
    let plot_h = vh - top - bottom;
    let slot = (vw - left) / GED_BUCKETS.len() as f64;
    let bw = slot * 0.34;
    let mut s = format!(
        "<svg viewBox=\"0 0 {vw} {vh}\" role=img aria-label=\"GED distribution, base against head\">"
    );
    let mut v = 0.0;
    while v <= max + step / 2.0 {
        let y = top + plot_h - plot_h * v / max;
        let _ = write!(
            s,
            "<line class=grid x1=\"{left}\" x2=\"{vw}\" y1=\"{y:.1}\" y2=\"{y:.1}\"/><text class=ax x=\"{}\" y=\"{:.1}\" text-anchor=end>{}</text>",
            left - 8.0,
            y + 4.0,
            n2(v)
        );
        v += step;
    }
    for (i, (label, _)) in GED_BUCKETS.iter().enumerate() {
        let cx = left + slot * (i as f64 + 0.5);
        for (j, (n, name, color)) in [(b[i], "base", "var(--s1)"), (h[i], "head", "var(--s2)")]
            .into_iter()
            .enumerate()
        {
            let bh = plot_h * n as f64 / max;
            let x = if j == 0 { cx - bw - 1.0 } else { cx + 1.0 };
            let y = top + plot_h - bh;
            if n > 0 {
                let _ = write!(
                    s,
                    "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{bw:.1}\" height=\"{:.1}\" rx=\"3\" fill=\"{color}\"><title>GED {label}, {name}: {n} rows</title></rect>",
                    bh.max(1.0)
                );
            }
            let _ = write!(
                s,
                "<text class=val x=\"{:.1}\" y=\"{:.1}\" text-anchor=middle>{n}</text>",
                x + bw / 2.0,
                y - 5.0
            );
        }
        let _ = write!(
            s,
            "<text class=ax x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=middle>{label}</text>",
            vh - bottom + 20.0
        );
    }
    let _ = write!(
        s,
        "<text class=ax x=\"{:.1}\" y=\"{:.1}\" text-anchor=middle>GED of a row (edit distance of its control-flow graph, lower is better)</text></svg>",
        left + (vw - left) / 2.0,
        vh - 4.0
    );
    format!(
        "{s}<ul class=legend><li><span class=sw style=\"background:var(--s1)\"></span>base <b>{}</b></li>\
         <li><span class=sw style=\"background:var(--s2)\"></span>head <b>{}</b></li></ul>",
        esc(&d.base.label),
        esc(&d.head.label)
    )
}

fn ged_text(s: &RowSide) -> String {
    match (s.ged, s.ged_lower) {
        (Some(u), _) if s.ged_exact => n2(u),
        (Some(u), Some(l)) if l > 0.0 => format!("{}…{}", n2(l), n2(u)),
        (Some(u), _) => format!("≤{}", n2(u)),
        _ => s.status.clone(),
    }
}

fn row_table(rows: &[&RowChange], keep: usize, class: &str) -> String {
    let mut o = String::from(
        "<div class=table-wrap><table><thead><tr><th>Function</th><th>Build</th>\
         <th class=num>GED base</th><th class=num>GED head</th><th class=num>Δ</th><th>What moved</th></tr></thead><tbody>",
    );
    for r in rows.iter().take(keep) {
        let delta = r.ged_delta.map_or_else(
            || "status".to_string(),
            |x| format!("{}{}", if x > 0.0 { "+" } else { "" }, n2(x)),
        );
        let _ = write!(
            o,
            "<tr><td><code>{}</code><br><span class=\"mono flat\">{}/{}</span></td><td><code>{}</code></td>\
             <td class=num>{}</td><td class=num>{}</td><td class=num><span class=\"pill {class}\">{}</span></td><td>{}</td></tr>",
            esc(&r.function),
            esc(&r.project),
            esc(&r.binary),
            esc(&r.build),
            esc(&ged_text(&r.base)),
            esc(&ged_text(&r.head)),
            esc(&delta),
            esc(&r.reasons.join("; "))
        );
    }
    o += "</tbody></table></div>";
    if rows.len() > keep {
        let _ = write!(
            o,
            "<p class=sub>… and {} more in <code>diff.json</code>.</p>",
            rows.len() - keep
        );
    }
    o
}

/// Worst first: a lost score (no number), then the largest GED increase.
fn worst_first(rows: &mut [&RowChange]) {
    rows.sort_by(|a, b| {
        let key = |r: &RowChange| r.ged_delta.map_or(f64::NEG_INFINITY, |d| -d);
        key(a)
            .total_cmp(&key(b))
            .then_with(|| a.function.cmp(&b.function))
    });
}

fn section(d: &Diff, v: Verdict, title: &str, class: &str, open: bool, keep: usize) -> String {
    let mut rows: Vec<&RowChange> = d.rows.iter().filter(|r| r.verdict == v).collect();
    if rows.is_empty() {
        return String::new();
    }
    if v == Verdict::Improved {
        // the biggest gain first
        rows.sort_by(|a, b| {
            let key = |r: &RowChange| r.ged_delta.unwrap_or(f64::INFINITY);
            key(a)
                .total_cmp(&key(b))
                .then_with(|| a.function.cmp(&b.function))
        });
    } else {
        worst_first(&mut rows);
    }
    format!(
        "<details{}><summary>{} ({})</summary>{}</details>",
        if open { " open" } else { "" },
        esc(title),
        rows.len(),
        row_table(&rows, keep, class)
    )
}

/// The metric vector: one row per metric, the verdicts of its rows side by side
/// (no sum across metrics: a gain on one never offsets a loss on another).
/// The gated metrics (`--gate-metrics`), one row each, with the word and the glyph
/// of the result. Empty when none is gated.
fn gates_card(d: &Diff, keep: usize) -> String {
    if d.metric_gates.is_empty() {
        return String::new();
    }
    let mut o = String::from(
        "<section class=card><h2>Metric gates</h2><p class=sub>Each gated metric is judged alone: it may regress on \
         at most the number of rows shown, and an improvement on another metric does not offset it.</p>\
         <div class=table-wrap><table class=stk><thead><tr><th>Metric</th><th class=num>Regressed</th><th class=num>Judged</th>\
         <th class=num>Allowed</th><th>Result</th></tr></thead><tbody>",
    );
    for g in &d.metric_gates {
        let (class, word) = if g.judged == 0 {
            (
                "bad",
                "✕ failed: no row could be judged, so the gate could not pass",
            )
        } else if g.passed {
            ("good", "✓ passed")
        } else {
            ("bad", "✕ failed")
        };
        let _ = write!(
            o,
            "<tr><td><code>{}</code></td><td class=num data-l=regressed>{}</td><td class=num data-l=judged>{}</td>\
             <td class=num data-l=allowed>{}</td>\
             <td data-l=result><span class=\"pill {class}\" style=\"white-space:normal\">{word}</span></td></tr>",
            esc(&g.metric),
            g.regressed,
            g.judged,
            g.max
        );
    }
    o += "</tbody></table></div>";
    // the functions behind a failed gate: the GED sections below do not hold a
    // regression that only the recovery or recompilation metrics saw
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
            let _ = write!(
                o,
                "<details open><summary>Regressed on <code>{}</code> ({})</summary><ul>",
                esc(&g.metric),
                fns.len()
            );
            for f in fns.iter().take(keep) {
                let _ = write!(
                    o,
                    "<li><code>{}</code> <span class=sub>{}/{} in {}</span></li>",
                    esc(&f.function),
                    esc(&f.project),
                    esc(&f.binary),
                    esc(&f.build)
                );
            }
            o += "</ul>";
            if fns.len() > keep {
                let _ = write!(
                    o,
                    "<p class=sub>... and {} more in <code>metric-delta.json</code>.</p>",
                    fns.len() - keep
                );
            }
            o += "</details>";
        }
    }
    o += "</section>";
    o
}

fn metric_table(m: &crate::metric_delta::MetricDelta) -> String {
    let mut o = String::from(
        "<section class=card><h2>Metric by metric</h2><p class=sub>Rows per verdict for each metric. \
         A function that got worse on one metric and better on another is counted on both, never netted.</p>\
         <div class=table-wrap><table><thead><tr><th>Metric</th><th class=num>Compared</th><th class=num>Regressed</th>\
         <th class=num>Unproven</th><th class=num>Improved</th><th class=num>Unchanged</th><th class=num>Not measured</th></tr></thead><tbody>",
    );
    let (shown, empty): (Vec<_>, Vec<_>) = m.lines().into_iter().partition(|l| l.1.compared > 0);
    for (name, c) in shown {
        let cell = |n: usize, class: &str| {
            if n > 0 {
                format!("<td class=num><span class=\"pill {class}\">{n}</span></td>")
            } else {
                "<td class=num>0</td>".to_string()
            }
        };
        let _ = write!(
            o,
            "<tr><td><code>{}</code></td><td class=num>{}</td>{}{}{}<td class=num>{}</td><td class=num>{}</td></tr>",
            esc(&name),
            c.compared,
            cell(c.regressed, "bad"),
            cell(c.uncertain, "warn"),
            cell(c.improved, "good"),
            c.unchanged,
            c.unmeasured
        );
    }
    let churn = if m.churn.compared > 0 {
        format!(
            "Output text changed on {} of {} functions ({} of them with no metric moving). ",
            m.churn.changed, m.churn.compared, m.churn.silent
        )
    } else {
        "No output hash was recorded, so output churn is not known. ".to_string()
    };
    let none = if empty.is_empty() {
        String::new()
    } else {
        format!(
            "No row has a value for {} on both sides. ",
            empty
                .iter()
                .map(|l| l.0.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let _ = write!(
        o,
        "</tbody></table></div><p class=sub>{churn}{none}{} functions got worse on one metric and better on another.{}</p></section>",
        m.summary.functions_mixed,
        if m.churn.moved_without_output_change > 0 {
            format!(
                " <b class=warn>⚠ {} functions have a metric that moved with a byte-identical output: look for a flaky tool or a timeout on one side.</b>",
                m.churn.moved_without_output_change
            )
        } else {
            String::new()
        }
    );
    o
}

/// The one-page dashboard for a diff. `keep`: rows listed per section.
pub fn render(d: &Diff, keep: usize) -> String {
    let mut b = String::new();
    let (badge, word) = if d.passed {
        ("pass", "✓ Gate passed")
    } else if d.inconclusive() {
        ("warn", "? Inconclusive")
    } else {
        ("fail", "✕ Gate failed")
    };
    let _ = write!(
        b,
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench developer diff</p>\
         <h1>{} <span class=flat>·</span> {} → {}</h1>\
         <p class=sub>Rows of the pinned sample, one tool, base against head. A check for development, never a ranking.</p></div>\
         <span class=\"badge {badge}\">{word}</span></header>",
        esc(&d.tool),
        esc(&d.base.label),
        esc(&d.head.label),
    );
    if let Some(e) = d
        .evidence
        .as_ref()
        .filter(|e| e.comparison != Comparison::Conclusive)
    {
        let _ = write!(
            b,
            "<div class=note><b>{}</b> {} <span class=mono>base {} · head {}</span></div>",
            if e.comparison == Comparison::Inconclusive {
                "Inconclusive: this comparison is not evidence of anything."
            } else {
                "Accepted although not evidence."
            },
            esc(&e.reason),
            esc(&e
                .base
                .tool_sha256
                .as_deref()
                .map_or("not recorded".into(), |h| h
                    .chars()
                    .take(12)
                    .collect::<String>())),
            esc(&e
                .head
                .tool_sha256
                .as_deref()
                .map_or("not recorded".into(), |h| h
                    .chars()
                    .take(12)
                    .collect::<String>())),
        );
    }
    b += &kpis(d);

    let _ = write!(
        b,
        "<section class=card><h2>What became of the {} rows</h2>\
         <p class=sub>A row is <b>regressed</b> only when the comparison is proven: its GED status or types got worse, \
         or head's GED lower bound is above base's upper bound. When the values differ but the bounds overlap, the row is \
         <b>unproven</b>: look at it, but it neither fails nor passes the gate.</p>{}</section>",
        d.base.rows,
        split(d)
    );

    let _ = write!(
        b,
        "<section class=card><h2>GED distribution</h2>\
         <p class=sub>The {} rows scored on both sides, by GED (upper bound). Mean bound width: base {}, head {} \
         (0 means every score is exact).</p>{}</section>",
        d.common_scored,
        opt(d.base.mean_bound_width),
        opt(d.head.mean_bound_width),
        histogram(d)
    );

    b += &gates_card(d, keep);
    if let Some(delta) = &d.delta {
        b += &metric_table(delta);
    }
    b += "<section class=card><h2>Where to look</h2>";
    let any = d.regressed + d.uncertain + d.improved + d.changed > 0
        || d.metric_gates.iter().any(|g| !g.passed && g.regressed > 0);
    if !any {
        b += "<p class=empty>No row moved: base and head scored every row the same.</p>";
    }
    b += &section(d, Verdict::Regressed, "Regressed", "bad", true, keep);
    b += &section(
        d,
        Verdict::Uncertain,
        "Unproven: GED differs, bounds overlap",
        "warn",
        d.regressed == 0,
        keep,
    );
    b += &section(d, Verdict::Improved, "Improved", "good", false, keep);
    b += &section(
        d,
        Verdict::Changed,
        "Changed within the tolerance",
        "warn",
        false,
        keep,
    );
    b += "</section>";

    let _ = write!(
        b,
        "<section class=card><h2>Table view of the distribution</h2><details><summary>Show the numbers</summary>\
         <div class=table-wrap><table><thead><tr><th>GED</th><th class=num>base</th><th class=num>head</th></tr></thead><tbody>"
    );
    for (i, (label, _)) in GED_BUCKETS.iter().enumerate() {
        let g = |h: &Vec<usize>| h.get(i).map_or("-".to_string(), |n| n.to_string());
        let _ = write!(
            b,
            "<tr><td>{label}</td><td class=num>{}</td><td class=num>{}</td></tr>",
            g(&d.base.ged_histogram),
            g(&d.head.ged_histogram)
        );
    }
    b += "</tbody></table></div></details></section>";

    let _ = write!(
        b,
        "<footer>Scorer <code>{}</code>. Gate: more than {} regressed rows fails; a proven GED worsening of at most {} is \
         \"changed\". <code>l…g</code> is an approximation whose true distance lies between its lower bound <code>l</code> and \
         <code>g</code>; <code>≤g</code> has no lower bound. Sample results are never published.</footer>",
        esc(&d.scorer),
        d.max_regressions,
        n2(d.ged_tolerance)
    );
    page(&format!("FreshBench diff · {}", d.tool), "en", &b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Row;
    use crate::sample_diff::diff_with;

    fn row(f: &str, ged: Option<f64>, exact: bool, lower: Option<f64>) -> Row {
        let mut v = serde_json::json!({
            "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
            "binary": "b", "function": f, "tool": "t", "scorer": "s",
            "outcome": if ged.is_some() { "scored" } else { "no_output" },
        });
        if let Some(g) = ged {
            v["ged"] = serde_json::json!({"value": g, "exact": exact, "lower_bound": lower,
                "source_nodes": 3, "source_edges": 2, "output_nodes": 3, "output_edges": 2});
        }
        serde_json::from_value(v).unwrap()
    }

    fn sample() -> Diff {
        let base = vec![
            row("worse", Some(2.0), true, None),
            row("better", Some(80.0), true, None),
            row("unsure", Some(8.0), true, None),
            row("lost", Some(5.0), true, None),
            row("same", Some(1.0), true, None),
        ];
        let head = vec![
            row("worse", Some(80.0), true, None),
            row("better", Some(2.0), true, None),
            row("unsure", Some(12.0), false, Some(5.0)),
            row("lost", None, false, None),
            row("same", Some(1.0), true, None),
        ];
        diff_with(&base, &head, ("main", "pr<1>"), 0, 0.0).unwrap()
    }

    #[test]
    fn the_page_leads_with_the_gate_and_lists_the_worst_first() {
        let d = sample();
        let h = render(&d, 50);
        assert!(h.contains("✕ Gate failed"), "{h}");
        assert!(h.contains("Regressions"), "{h}");
        // a lost score (no number) comes before the +78 row
        let (lost, worse) = (
            h.find("<code>lost</code>").unwrap(),
            h.find("<code>worse</code>").unwrap(),
        );
        assert!(lost < worse);
        assert!(h.contains("Unproven: GED differs, bounds overlap"));
        assert!(h.contains("5…12") || h.contains("5\u{2026}12"), "{h}");
        // direction is in words and glyphs, never colour alone
        assert!(h.contains("▲") && h.contains("worse"));
    }

    #[test]
    fn outside_text_is_escaped_and_the_page_is_self_contained() {
        let h = render(&sample(), 50);
        assert!(h.contains("pr&lt;1&gt;") || h.contains("pr(1)"), "{h}");
        assert!(!h.contains("<script"), "no script");
        assert!(
            !h.contains("http://") && !h.contains("https://"),
            "no request"
        );
        assert_eq!(h.matches("<svg").count(), h.matches("</svg>").count());
    }

    #[test]
    fn an_inconclusive_comparison_is_not_shown_as_a_pass() {
        let r = vec![row("a", Some(1.0), true, None)];
        let side = |v: &str| crate::comparison_evidence::SideEvidence {
            version: v.into(),
            tool_sha256: Some("a".repeat(64)),
            inputs_sha256: None,
        };
        let e = crate::comparison_evidence::assess(side("1"), side("2"), false, false);
        let d = diff_with(&r, &r, ("a", "b"), 0, 0.0)
            .unwrap()
            .with_evidence(e);
        let h = render(&d, 50);
        assert!(
            h.contains("? Inconclusive") && !h.contains("✓ Gate passed"),
            "{h}"
        );
        assert!(h.contains("not evidence of anything"), "{h}");
    }

    #[test]
    fn an_unchanged_diff_says_so_and_passes() {
        let r = vec![row("a", Some(1.0), true, None)];
        let d = diff_with(&r, &r, ("a", "b"), 0, 0.0).unwrap();
        let h = render(&d, 50);
        assert!(
            h.contains("✓ Gate passed") && h.contains("No row moved"),
            "{h}"
        );
        // nothing scored in both: no chart, no division by zero
        let none = vec![row("a", None, false, None)];
        let d = diff_with(&none, &none, ("a", "b"), 0, 0.0).unwrap();
        assert!(render(&d, 50).contains("No row is scored on both sides"));
    }

    #[test]
    fn the_histogram_counts_every_scored_row_once() {
        let d = sample();
        assert_eq!(d.base.ged_histogram.iter().sum::<usize>(), d.common_scored);
        assert_eq!(d.head.ged_histogram.iter().sum::<usize>(), d.common_scored);
    }
}
