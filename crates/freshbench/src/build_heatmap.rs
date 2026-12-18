//! The dashboard's Builds page: where a change landed, build by build.
//!
//! Two maps over the same grid (architecture and compiler down, optimisation
//! level across) and the table behind them. The first colours a build by the
//! functions whose metrics are *proven* worse or better; the second by the mean
//! GED, which is only a mean of reported values and proves nothing, and says so.
//! Both draw every number in the cell, and the direction in a glyph and a word
//! beside the colour, so they read in greyscale. A build in which something
//! regressed is shaded as regressed even when other functions of it improved:
//! gains elsewhere do not offset a regression.
//!
//! It computes no verdict: the counts are `cells::Cell`s from the metric delta.
//!
//! NON_SCORING: presentation only.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::cells::{config_rank, Cell};
use crate::dev_dashboard::{footer, header, moved, nav, table, Extras};
use crate::metric_delta::MetricDelta;
use crate::sample_diff::Diff;
use crate::viewkit::{esc, f2, page, with_nav};

/// A shade from 0 to 100: `share` of `full` (or more) is the darkest.
fn shade(share: f64, full: f64) -> u32 {
    (100.0 * (share / full)).clamp(8.0, 100.0).round() as u32
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The cell of the verdict map: the counts that moved, then "of N".
fn verdict_cell(c: &Cell) -> String {
    let n = c.rows.max(1) as f64;
    let (class, a) = if c.regressed > 0 {
        ("bad", shade(c.regressed as f64 / n, 0.25))
    } else if c.improved > 0 {
        ("good", shade(c.improved as f64 / n, 0.25))
    } else if c.uncertain > 0 {
        ("warn", 45)
    } else {
        ("", 0)
    };
    let mut lines = String::new();
    if c.regressed > 0 {
        let _ = write!(lines, "<b>✕ {}</b>", c.regressed);
    }
    if c.improved > 0 {
        let _ = write!(lines, "<b>✓ {}</b>", c.improved);
    }
    if c.uncertain > 0 {
        let _ = write!(lines, "<b>? {}</b>", c.uncertain);
    }
    if lines.is_empty() {
        lines = "<b>=</b>".into();
    }
    let title = format!(
        "{}: {} regressed{}, {} improved, {} unproven, {} unchanged, of {}",
        c.build(),
        c.regressed,
        if c.mixed > 0 {
            format!(" ({} of them also improved elsewhere)", c.mixed)
        } else {
            String::new()
        },
        c.improved,
        c.uncertain,
        c.unchanged,
        plural(c.rows, "function", "functions")
    );
    format!(
        "<td class=\"c {class}\" style=\"--a:{a}\" title=\"{}\">{lines}<small>of {}</small></td>",
        esc(&title),
        c.rows
    )
}

/// The cell of the GED map: the change of the mean, then the rows it is over.
fn ged_cell(c: &Cell) -> String {
    let (Some(b), Some(h)) = (c.base_mean(), c.head_mean()) else {
        return "<td class=\"c\" title=\"no row of this build has a GED on both sides\"><b>–</b></td>"
            .into();
    };
    let d = h - b;
    let (class, a, text) = if d.abs() < 0.005 {
        ("", 0, "=".to_string())
    } else {
        let rel = if b > 0.0 { d.abs() / b } else { 1.0 };
        (
            if d > 0.0 { "bad" } else { "good" },
            shade(rel, 0.10),
            format!(
                "{} {}{:.1}",
                if d > 0.0 { "▲" } else { "▼" },
                if d > 0.0 { "+" } else { "−" },
                d.abs()
            ),
        )
    };
    let title = format!(
        "{}: mean GED {} → {} over {}",
        c.build(),
        f2(b),
        f2(h),
        plural(c.ged_rows, "function", "functions")
    );
    format!(
        "<td class=\"c {class}\" style=\"--a:{a}\" title=\"{}\"><b>{text}</b><small>of {}</small></td>",
        esc(&title),
        c.ged_rows
    )
}

/// A map: one line per (arch, compiler), one column per optimisation level.
fn grid(cells: &[Cell], label: &str, one: fn(&Cell) -> String) -> String {
    let lines: BTreeSet<(&str, &str)> = cells
        .iter()
        .map(|c| (c.arch.as_str(), c.compiler.as_str()))
        .collect();
    let mut cols: Vec<&str> = cells
        .iter()
        .map(|c| c.config.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    cols.sort_by_key(|c| config_rank(c));
    let mut o = format!(
        "<div class=table-wrap><table class=hm aria-label=\"{}\"><thead><tr><th scope=col>build</th>",
        esc(label)
    );
    for c in &cols {
        let _ = write!(o, "<th scope=col>{}</th>", esc(c));
    }
    o += "</tr></thead><tbody>";
    for (arch, compiler) in lines {
        let _ = write!(
            o,
            "<tr><th scope=row>{} <span class=flat>·</span> {}</th>",
            esc(arch),
            esc(compiler)
        );
        for col in &cols {
            match cells
                .iter()
                .find(|c| c.arch == arch && c.compiler == compiler && c.config == *col)
            {
                Some(c) => o += &one(c),
                None => o += "<td class=\"c none\" title=\"not in the sample\">·</td>",
            }
        }
        o += "</tr>";
    }
    o + "</tbody></table></div>"
}

fn legend(items: &[(&str, &str)]) -> String {
    let mut o = String::from("<ul class=\"legend key\">");
    for (class, text) in items {
        let _ = write!(
            o,
            "<li><span class=\"sw {class}\"></span><span>{text}</span></li>"
        );
    }
    o + "</ul>"
}

fn builds_table(cells: &[Cell]) -> String {
    let mut sorted: Vec<&Cell> = cells.iter().collect();
    // the worst builds first: most regressed functions, then the most rows
    sorted.sort_by(|a, b| {
        b.regressed
            .cmp(&a.regressed)
            .then(b.rows.cmp(&a.rows))
            .then(a.build().cmp(&b.build()))
    });
    let rows: Vec<Vec<String>> = sorted
        .iter()
        .map(|c| {
            let mut r = vec![
                format!("<code>{}</code>", esc(&c.build())),
                c.rows.to_string(),
                c.regressed.to_string(),
                c.uncertain.to_string(),
                c.improved.to_string(),
                c.unchanged.to_string(),
            ];
            r.extend(moved(c.base_mean(), c.head_mean(), true, f2));
            r
        })
        .collect();
    table(
        &[
            ("Build", false),
            ("Functions", true),
            ("✕ Regressed", true),
            ("? Unproven", true),
            ("✓ Improved", true),
            ("= Unchanged", true),
            ("Mean GED base", true),
            ("Mean GED head", true),
            ("Change", false),
        ],
        &rows,
        "",
    )
}

pub fn render(d: &Diff, m: &MetricDelta, extras: Extras) -> String {
    let mut b = header(
        d,
        "builds",
        "Where the change landed: the same functions, build by build. A total over every build can hide one that got worse.",
    );
    if m.cells.is_empty() {
        b += "<p class=empty>This <code>metric-delta.json</code> has no per-build counts (it was written before they existed). Run <code>freshbench sample diff</code> again.</p>";
        b += &footer(d);
        return with_nav(&page("Builds", "en", &b), &nav("builds.html", extras));
    }
    let worse = m.cells.iter().filter(|c| c.regressed > 0).count();
    let better = m
        .cells
        .iter()
        .filter(|c| c.regressed == 0 && c.improved > 0)
        .count();
    let _ = write!(
        b,
        "<section class=card><h2>Which builds got worse</h2>\
         <p class=sub><b class=\"{}\">{}</b> of {} got a function proven worse on some metric; <b class=\"{}\">{}</b> only got better.</p>{}{}\
         <p class=sub>Counts are functions, each counted once by its worst metric, as on the Overview. A build that regressed is shaded as regressed even if other functions of it improved. \
         Shade is the share of the build's functions: darkest at a quarter or more.</p></section>",
        if worse > 0 { "bad" } else { "flat" },
        worse,
        plural(m.cells.len(), "build", "builds"),
        if better > 0 { "good" } else { "flat" },
        better,
        grid(&m.cells, "Functions that got worse or better, by build", verdict_cell),
        legend(&[
            ("bad", "<b>✕</b> proven worse"),
            ("good", "<b>✓</b> proven better"),
            ("warn", "<b>?</b> unproven"),
            ("", "<b>=</b> nothing moved"),
        ]),
    );
    let _ = write!(
        b,
        "<section class=card><h2>Mean GED by build</h2>\
         <p class=sub>Head minus base, on the functions with a GED on both sides. <b>▲</b> is a higher GED, which is worse; <b>▼</b> a lower one. \
         A mean of the reported values, upper bounds where a GED is not exact: it shows where to look and proves nothing; the map above counts proven moves only. \
         Shade: darkest at a tenth of the base mean or more.</p>{}{}</section>",
        grid(&m.cells, "Change of the mean GED, by build", ged_cell),
        legend(&[
            ("bad", "<b>▲</b> mean GED higher: worse"),
            ("good", "<b>▼</b> mean GED lower: better"),
            ("", "<b>=</b> no change"),
        ]),
    );
    let _ = write!(
        b,
        "<section class=card><h2>Every build</h2><p class=sub>The numbers behind both maps, the builds with the most regressed functions first.</p>{}</section>",
        builds_table(&m.cells)
    );
    b += &footer(d);
    with_nav(&page("Builds", "en", &b), &nav("builds.html", extras))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(regressed: usize, improved: usize, uncertain: usize, rows: usize) -> Cell {
        Cell {
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O2".into(),
            rows,
            regressed,
            improved,
            uncertain,
            unchanged: rows - regressed - improved - uncertain,
            ..Cell::default()
        }
    }

    #[test]
    fn a_build_with_a_regression_is_shaded_as_regressed_even_if_it_improved_too() {
        let mixed = verdict_cell(&cell(1, 5, 0, 10));
        assert!(mixed.contains("class=\"c bad\""), "{mixed}");
        let better = verdict_cell(&cell(0, 5, 0, 10));
        assert!(better.contains("class=\"c good\""), "{better}");
    }

    #[test]
    fn a_cell_says_what_moved_in_glyphs_and_a_quiet_one_says_so() {
        let c = verdict_cell(&cell(2, 0, 1, 10));
        assert!(
            c.contains("✕ 2") && c.contains("? 1") && c.contains("of 10"),
            "{c}"
        );
        let q = verdict_cell(&cell(0, 0, 0, 10));
        assert!(q.contains("<b>=</b>") && q.contains("class=\"c \""), "{q}");
    }

    #[test]
    fn the_ged_map_points_up_for_worse_and_down_for_better() {
        let mut c = cell(0, 0, 0, 4);
        c.ged_rows = 4;
        c.ged_base_total = 40.0;
        c.ged_head_total = 48.0;
        let up = ged_cell(&c);
        assert!(up.contains("▲ +2.0") && up.contains("c bad"), "{up}");
        c.ged_head_total = 36.0;
        let down = ged_cell(&c);
        assert!(down.contains("▼ −1.0") && down.contains("c good"), "{down}");
        c.ged_head_total = 40.0;
        assert!(ged_cell(&c).contains("<b>=</b>"));
        c.ged_rows = 0;
        assert!(ged_cell(&c).contains("–"));
    }

    #[test]
    fn the_shade_is_clamped_so_a_small_share_is_still_visible() {
        assert_eq!(shade(0.0, 0.25), 8);
        assert_eq!(shade(0.125, 0.25), 50);
        assert_eq!(shade(0.9, 0.25), 100);
    }
}
