//! The Commits page: one chart per metric over the commits of a quality log,
//! the drift since the start of the comparable run, and the commit-by-commit
//! table of what each commit made worse and better.
//!
//! Readable first, like the rest of the developer dashboard: one small chart per
//! metric, each on its own scale (they have different units, so none shares an
//! axis with another), the direction of every metric written next to its name,
//! every change as a glyph and a word beside the colour, and the same numbers in
//! a table. A scorer or sample change is a dashed break in the line with nothing
//! judged across it; a point whose scored rows differ from the commit before is
//! hollow. Self-contained HTML: no script, no request.
//!
//! It judges nothing itself: steps and drift come from `quality_log`, and no
//! metric is ever combined with another.
//!
//! NON_SCORING: presentation only.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use crate::dev_dashboard::table;
use crate::quality_log::{
    comparable, current_run, direction, drift, moves, Dir, Drift, QualityLog, Record, Step, Unit,
    METRICS,
};
use crate::viewkit::{esc, f2, n2, page};

fn unit_of(metric: &str) -> Unit {
    METRICS
        .iter()
        .find(|m| m.0 == metric)
        .map_or(Unit::Rate, |m| m.3)
}

fn label_of(metric: &str) -> &'static str {
    METRICS.iter().find(|m| m.0 == metric).map_or("", |m| m.1)
}

/// A value as the page writes it: a rate as a percentage, a GED in edits.
pub fn value_text(metric: &str, x: Option<f64>) -> String {
    match (x, unit_of(metric)) {
        (None, _) => "–".into(),
        (Some(v), Unit::Rate) => format!("{:.1}%", 100.0 * v),
        (Some(v), Unit::Ged) => f2(v),
    }
}

/// The change of a metric from `a` to `b`, with its direction in a glyph and
/// words, and the class that colours it.
pub fn delta_text(metric: &str, a: f64, b: f64) -> (String, &'static str) {
    let d = b - a;
    if d.abs() < 1e-12 {
        return ("= no change".into(), "flat");
    }
    let better = (d > 0.0) == (direction(metric) == Dir::Higher);
    let amount = match unit_of(metric) {
        Unit::Rate => format!(
            "{}{} pts",
            if d > 0.0 { "+" } else { "−" },
            n2(100.0 * d.abs())
        ),
        Unit::Ged => format!("{}{}", if d > 0.0 { "+" } else { "−" }, n2(d.abs())),
    };
    (
        format!(
            "{} {amount} {}",
            if d > 0.0 { "▲" } else { "▼" },
            if better { "better" } else { "worse" }
        ),
        if better { "good" } else { "bad" },
    )
}

fn series_of(log: &QualityLog, metric: &str) -> Vec<Option<f64>> {
    log.records
        .iter()
        .map(|r| r.values.get(metric).copied().flatten())
        .collect()
}

/// One metric's chart: a line over the commits, broken where nothing compares.
fn sparkline(log: &QualityLog, metric: &str) -> String {
    const W: f64 = 260.0;
    const H: f64 = 84.0;
    const PAD: f64 = 10.0;
    let vals = series_of(log, metric);
    let present: Vec<f64> = vals.iter().flatten().copied().collect();
    let aria = format!(
        "{} over {} commits, from {} to {}",
        label_of(metric),
        log.records.len(),
        value_text(metric, vals.first().copied().flatten()),
        value_text(metric, vals.last().copied().flatten())
    );
    let mut s = format!(
        "<svg viewBox=\"0 0 {W:.0} {H:.0}\" role=img aria-label=\"{}\">",
        esc(&aria)
    );
    if present.is_empty() {
        s += "<text class=ax x=\"130\" y=\"46\" text-anchor=middle>no value</text></svg>";
        return s;
    }
    let (lo, hi) = (
        present.iter().copied().fold(f64::INFINITY, f64::min),
        present.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    );
    let n = vals.len();
    let x = |i: usize| {
        if n == 1 {
            W / 2.0
        } else {
            PAD + (W - 2.0 * PAD) * i as f64 / (n - 1) as f64
        }
    };
    let y = |v: f64| {
        if hi - lo < 1e-12 {
            H / 2.0
        } else {
            H - PAD - (H - 2.0 * PAD) * (v - lo) / (hi - lo)
        }
    };
    // the line, in runs: a break or a missing value ends a run
    let mut run: Vec<(f64, f64)> = Vec::new();
    let flush = |s: &mut String, run: &mut Vec<(f64, f64)>| {
        if run.len() > 1 {
            let pts: Vec<String> = run.iter().map(|(a, b)| format!("{a:.1},{b:.1}")).collect();
            let _ = write!(s, "<polyline class=ln points=\"{}\"/>", pts.join(" "));
        }
        run.clear();
    };
    for i in 0..n {
        let broken = i > 0 && !comparable(&log.records[i - 1], &log.records[i]);
        if broken {
            flush(&mut s, &mut run);
            let bx = (x(i - 1) + x(i)) / 2.0;
            let _ = write!(
                s,
                "<line class=brk x1=\"{bx:.1}\" x2=\"{bx:.1}\" y1=\"4\" y2=\"{:.0}\"><title>scorer or rows changed: nothing is compared across this line</title></line>",
                H - 4.0
            );
        }
        match vals[i] {
            Some(v) => run.push((x(i), y(v))),
            None => flush(&mut s, &mut run),
        }
    }
    flush(&mut s, &mut run);
    for (i, v) in vals.iter().enumerate() {
        let Some(v) = v else { continue };
        let r = &log.records[i];
        let hollow = i > 0
            && comparable(&log.records[i - 1], r)
            && log.records[i - 1].scored_id != r.scored_id;
        let _ = write!(
            s,
            "<circle class=\"pt{}\" cx=\"{:.1}\" cy=\"{:.1}\" r=\"3.5\"><title>{}: {}{}</title></circle>",
            if hollow { " hollow" } else { "" },
            x(i),
            y(*v),
            esc(&r.label),
            value_text(metric, Some(*v)),
            if hollow {
                " (other rows were scored than at the commit before)"
            } else {
                ""
            }
        );
    }
    s + "</svg>"
}

fn card(log: &QualityLog, d: &Drift, since: &str) -> String {
    let m = d.metric;
    let dir = match direction(m) {
        Dir::Higher => "↑ higher is better",
        Dir::Lower => "↓ lower is better",
    };
    let vals = series_of(log, m);
    let present: Vec<f64> = vals.iter().flatten().copied().collect();
    let measured = !present.is_empty();
    let range = if present.is_empty() {
        String::new()
    } else {
        let lo = present.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = present.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        format!(
            "<span class=flat>range {} to {}</span>",
            value_text(m, Some(lo)),
            value_text(m, Some(hi))
        )
    };
    let change = match (d.first, d.latest, d.net) {
        (Some(a), Some(b), Step::Worse | Step::Better | Step::Same) => {
            let (t, c) = delta_text(m, a, b);
            format!(
                "<b class={c}>{}</b> <span class=flat>since {}</span>",
                esc(&t),
                esc(since)
            )
        }
        _ if d.net == Step::OtherRows => {
            "<span class=flat>not compared: other rows were scored</span>".to_string()
        }
        _ if !measured => "<span class=flat>not measured in these rows</span>".to_string(),
        _ => "<span class=flat>no change to judge yet</span>".to_string(),
    };
    let steps = if d.steps > 0 && measured {
        format!(
            "<span class=flat>worse in {} of {} steps, better in {}</span>",
            d.worse_steps, d.steps, d.better_steps
        )
    } else {
        String::new()
    };
    format!(
        "<div class=sm><h3>{} <span class=dir>{dir}</span></h3>{}\
         <p class=now>{} <span class=flat>now</span></p><p class=sub>{change}<br>{steps}<br>{range}</p></div>",
        esc(label_of(m)),
        sparkline(log, m),
        value_text(m, d.latest.or(vals.iter().rev().flatten().next().copied()))
    )
}

fn moves_cell(names: &[&str], glyph: &str, class: &str) -> String {
    if names.is_empty() {
        return "<span class=flat>–</span>".into();
    }
    let labels: Vec<String> = names.iter().map(|n| esc(label_of(n))).collect();
    format!(
        "<b class={class}>{glyph} {}</b> <span class=flat>{}</span>",
        names.len(),
        labels.join(", ")
    )
}

fn commit_table(log: &QualityLog) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    // newest first: the commit that just landed is the one being asked about
    for (i, r) in log.records.iter().enumerate().rev() {
        let (worse, better, note) = if i == 0 {
            (
                "<span class=flat>–</span>".to_string(),
                "<span class=flat>–</span>".to_string(),
                "first record".to_string(),
            )
        } else {
            let m = moves(&log.records[i - 1], r);
            let note = if m.broken {
                "scorer or rows changed: not compared".to_string()
            } else if m.other_scored_rows {
                "other rows were scored: the GED means are not compared".to_string()
            } else {
                String::new()
            };
            (
                moves_cell(&m.worse, "✕", "bad"),
                moves_cell(&m.better, "✓", "good"),
                note,
            )
        };
        rows.push(vec![
            format!(
                "<code>{}</code>{}",
                esc(&r.label),
                r.date
                    .as_ref()
                    .map(|d| format!("<br><span class=flat>{}</span>", esc(d)))
                    .unwrap_or_default()
            ),
            format!("{} / {}", r.scored, r.rows),
            worse,
            better,
            esc(&note),
        ]);
    }
    table(
        &[
            ("Commit", false),
            ("Scored", true),
            ("Made worse", false),
            ("Made better", false),
            ("Note", false),
        ],
        &rows,
        "",
    )
}

fn drift_table(ds: &[Drift], since: &str) -> String {
    let rows: Vec<Vec<String>> = ds
        .iter()
        .map(|d| {
            let change = match (d.first, d.latest, d.net) {
                (Some(a), Some(b), Step::Worse | Step::Better | Step::Same) => {
                    let (t, c) = delta_text(d.metric, a, b);
                    format!("<span class={c}>{}</span>", esc(&t))
                }
                _ if d.net == Step::OtherRows => "<span class=flat>not compared</span>".into(),
                _ => "<span class=flat>–</span>".into(),
            };
            vec![
                esc(label_of(d.metric)),
                value_text(d.metric, d.first),
                value_text(d.metric, d.latest),
                change,
                format!("✕ {} · ✓ {} of {}", d.worse_steps, d.better_steps, d.steps),
            ]
        })
        .collect();
    let _ = since;
    table(
        &[
            ("Metric", false),
            ("First", true),
            ("Latest", true),
            ("Change", false),
            ("Steps", true),
        ],
        &rows,
        "",
    )
}

fn since_label(run: &[Record]) -> String {
    run.first().map(|r| r.label.clone()).unwrap_or_default()
}

/// The page's body for a log of at least one record.
pub fn body(log: &QualityLog) -> String {
    if log.records.is_empty() {
        return "<p class=empty>The log has no record yet. Add one with <code>freshbench dev log add</code>.</p>"
            .into();
    }
    let run = current_run(log);
    let since = since_label(run);
    let ds = drift(log);
    let count = |s: Step| ds.iter().filter(|d| d.net == s).count();
    let (worse, better, same) = (count(Step::Worse), count(Step::Better), count(Step::Same));
    let other_rows = count(Step::OtherRows);
    let mut b = String::new();
    let _ = write!(
        b,
        "<section class=card><h2>Drift since <code>{}</code></h2>\
         <p class=sub>{}. Each metric stands on its own: \
         <b class=\"{}\">✕ {worse} worse</b>, <b class=\"{}\">✓ {better} better</b>, = {same} unchanged{}. A metric that got better does not make up for one that got worse.</p>",
        esc(&since),
        if run.len() == log.records.len() {
            format!(
                "{} commit{}, all compared with each other",
                run.len(),
                if run.len() == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "{} commit{} since the last scorer or sample change ({} in the log)",
                run.len(),
                if run.len() == 1 { "" } else { "s" },
                log.records.len()
            )
        },
        if worse > 0 { "bad" } else { "flat" },
        if better > 0 { "good" } else { "flat" },
        if other_rows > 0 {
            format!(", {other_rows} not compared because other rows were scored")
        } else {
            String::new()
        },
    );
    if run.len() < log.records.len() {
        b += "<p class=note>The scorer or the set of rows changed in this log. Nothing before the dashed line is compared with what comes after it, and the drift is measured from the first commit after it.</p>";
    }
    if run.len() < 2 {
        b += "<p class=empty>One record is a starting point, not a trend. Add the next commit to see how each metric moved.</p>";
    }
    b += "<div class=smg>";
    for d in &ds {
        b += &card(log, d, &since);
    }
    b += "</div>";
    b += "<p class=sub>Each chart has its own scale, from the lowest to the highest value it has. A dashed line is a scorer or sample change; a hollow point is a commit whose scored rows differ from the commit before: the GED means there are over other functions and are not compared, because a function that stops being scored would otherwise look like an improvement.</p></section>";
    let _ = write!(
        b,
        "<section class=card><h2>Every commit</h2><p class=sub>Newest first. What each commit made worse and better than the one before it, metric by metric.</p>{}</section>",
        commit_table(log)
    );
    let _ = write!(
        b,
        "<section class=card><h2>The numbers behind the charts</h2><p class=sub>First and latest value of each metric in the comparable run, the change, and in how many steps it got worse or better.</p>{}</section>",
        drift_table(&ds, &since)
    );
    b
}

/// A standalone page: the log's body under a title.
pub fn render(log: &QualityLog, title: &str) -> String {
    let mut h = format!(
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench quality log · {}</p>\
         <h1>{}</h1><p class=sub>How one tool's quality vector moved, commit by commit. A sample result: never published, never a ranking.</p></div></header>",
        esc(&log.tool),
        esc(title)
    );
    h += &body(log);
    page(title, "en", &h)
}

/// Write `commits.html` and the sample marker to `out`.
pub fn write(log: &QualityLog, title: &str, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("create {}", out.display()))?;
    std::fs::write(out.join("commits.html"), render(log, title))?;
    std::fs::write(
        out.join(crate::sample::MARKER),
        serde_json::to_vec_pretty(
            &serde_json::json!({"sample": true, "quality_log": crate::quality_log::FORMAT}),
        )?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn rec(c: &str, scorer: &str, scored_id: &str, ged: f64, perfect: f64) -> Record {
        let mut values = BTreeMap::new();
        values.insert("mean_ged".to_string(), Some(ged));
        values.insert("pass.ged".to_string(), Some(perfect));
        Record {
            commit: c.into(),
            label: c.into(),
            date: None,
            scorer: scorer.into(),
            rows: 10,
            scored: 9,
            rows_id: "r".into(),
            scored_id: scored_id.into(),
            values,
        }
    }

    #[test]
    fn a_change_says_its_direction_in_a_glyph_and_a_word() {
        let (t, c) = delta_text("mean_ged", 5.0, 6.5);
        assert_eq!((t.as_str(), c), ("▲ +1.5 worse", "bad"));
        let (t, c) = delta_text("pass.ged", 0.5, 0.45);
        assert_eq!((t.as_str(), c), ("▼ −5 pts worse", "bad"));
        let (t, c) = delta_text("pass.ged", 0.5, 0.52);
        assert_eq!((t.as_str(), c), ("▲ +2 pts better", "good"));
        assert_eq!(delta_text("mean_ged", 2.0, 2.0).1, "flat");
    }

    #[test]
    fn a_break_is_drawn_and_a_changed_scored_set_is_a_hollow_point() {
        let log = QualityLog {
            records: vec![
                rec("a", "s1", "x", 5.0, 0.5),
                rec("b", "s1", "y", 6.0, 0.5),
                rec("c", "s2", "y", 9.0, 0.5),
            ],
            ..QualityLog::new("t")
        };
        let s = sparkline(&log, "mean_ged");
        assert_eq!(s.matches("class=brk").count(), 1, "{s}");
        assert_eq!(s.matches("pt hollow").count(), 1, "{s}");
        assert_eq!(s.matches("<circle").count(), 3);
        // the line stops at the break: only the first two points are joined
        assert_eq!(s.matches("<polyline").count(), 1, "{s}");
    }

    #[test]
    fn the_page_counts_each_metric_apart_and_names_what_a_commit_made_worse() {
        let log = QualityLog {
            records: vec![rec("a", "s", "x", 5.0, 0.5), rec("b", "s", "x", 6.0, 0.6)],
            ..QualityLog::new("t")
        };
        let h = body(&log);
        assert!(h.contains("✕ 1 worse") && h.contains("✓ 1 better"), "{h}");
        assert!(h.contains("does not make up for"), "{h}");
        assert!(h.contains("Mean GED"), "{h}");
        assert!(!h.contains("<script"));
        // newest first, and the worse metric is named for the commit that did it
        let table = &h[h.find("Every commit").unwrap()..];
        let (b, a) = (
            table.find("<code>b</code>").unwrap(),
            table.find("<code>a</code>").unwrap(),
        );
        assert!(b < a);
        assert!(h.contains("✕ 1</b> <span class=flat>Mean GED"), "{h}");
    }

    #[test]
    fn one_record_is_a_starting_point_not_a_trend() {
        let log = QualityLog {
            records: vec![rec("a", "s", "x", 5.0, 0.5)],
            ..QualityLog::new("t")
        };
        assert!(body(&log).contains("starting point"));
        assert!(body(&QualityLog::new("t")).contains("no record yet"));
    }
}
