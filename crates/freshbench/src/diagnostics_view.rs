//! The Diagnostics page: the data-flow (D1) and declared-type-layout (D2)
//! pilots, base against head, from a `diagnostics-delta.json`.
//!
//! Laid out like the rest of the developer dashboard: one bar per metric with
//! the pairs that got worse on the left and better on the right, every count in
//! a table, the pairs that moved named with what changed in facts (found 3 of 4
//! to 1 of 4), and direction always in a glyph and a word beside the colour. It
//! says what these are: a diagnostic over the pairs somebody listed, not a
//! score, not a ranking, and never combined with another metric.
//!
//! It judges nothing itself: every verdict is read from the delta.
//!
//! NON_SCORING: presentation only.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use crate::dev_dashboard::{chip_for, table, verdict_chart_of};
use crate::diagnostics_delta::{DiagnosticsDelta, PairDelta, Side, Track};
use crate::metric_delta::V;
use crate::viewkit::{esc, page};

/// pairs listed per track before the rest is left to the JSON
const KEEP: usize = 100;

fn facts(b: &Side, h: &Side) -> Vec<String> {
    let mut out = Vec::new();
    if b.status != h.status {
        let why = |s: &Side| {
            s.reason
                .as_ref()
                .map(|r| format!(" ({})", esc(&r.replace('_', " "))))
                .unwrap_or_default()
        };
        out.push(format!(
            "<code>evidence</code> {} → {}{}",
            esc(&b.status.replace('_', " ")),
            esc(&h.status.replace('_', " ")),
            why(h)
        ));
    }
    if b.status == "measured" && h.status == "measured" {
        for (k, x) in &b.tallies {
            let Some(y) = h.tallies.get(k) else { continue };
            if x != y {
                out.push(format!(
                    "<code>{}</code> found {} of {} → {} of {}, extra {} → {}",
                    esc(k),
                    x.found,
                    x.truth(),
                    y.found,
                    y.truth(),
                    x.extra,
                    y.extra
                ));
            }
        }
        if let (Some(x), Some(y)) = (b.size_match, h.size_match) {
            if x != y {
                out.push(format!(
                    "<code>total size</code> {} → {}",
                    if x { "agrees" } else { "differs" },
                    if y { "agrees" } else { "differs" }
                ));
            }
        }
    }
    out
}

fn pair_row(p: &PairDelta) -> Vec<String> {
    let mut chips: Vec<String> = p
        .metrics
        .iter()
        .filter(|(_, v)| **v != V::Unmeasured)
        .map(|(k, v)| chip_for(k, *v))
        .collect();
    if p.mixed {
        chips.push("<span class=\"chip warn\">mixed</span>".into());
    }
    let mut what = facts(&p.base, &p.head).join("<br>");
    if let Some(e) = &p.error {
        let _ = write!(
            what,
            "<span class=flat>the pilot could not run on this pair: {}</span>",
            esc(e)
        );
    }
    vec![
        format!(
            "<code style=\"overflow-wrap:break-word\">{}</code>",
            esc(&p.id)
        ),
        chips.join(" "),
        what,
    ]
}

fn track_card(title: &str, what: &str, t: &Track) -> String {
    let lines: Vec<(String, &crate::metric_delta::Counts)> =
        t.metrics.iter().map(|(k, c)| (k.clone(), c)).collect();
    let mut o = format!(
        "<section class=card><h2>{}</h2><p class=sub>{what}</p>\
         <p class=sub><code>{}</code><br>{} pair{} judged, {} not applicable (outside the pilot's closed fragment, in no verdict){}</p>",
        esc(title),
        esc(&t.definition),
        t.compared,
        if t.compared == 1 { "" } else { "s" },
        t.not_applicable,
        if t.errors > 0 {
            format!(", <b class=bad>{} the pilot could not run on</b>", t.errors)
        } else {
            String::new()
        }
    );
    if t.compared == 0 {
        return o + "<p class=empty>Nothing was inside the pilot's fragment, so there is nothing to compare.</p></section>";
    }
    o += &verdict_chart_of(lines, 300);
    // counts
    let rows: Vec<Vec<String>> = t
        .metrics
        .iter()
        .map(|(k, c)| {
            vec![
                format!("<code>{}</code>", esc(k)),
                c.compared.to_string(),
                c.regressed.to_string(),
                c.uncertain.to_string(),
                c.improved.to_string(),
                c.unchanged.to_string(),
                c.unmeasured.to_string(),
            ]
        })
        .collect();
    o += &table(
        &[
            ("Metric", false),
            ("Pairs", true),
            ("✕ Regressed", true),
            ("? Unproven", true),
            ("✓ Improved", true),
            ("= Unchanged", true),
            ("– No claim", true),
        ],
        &rows,
        "",
    );
    // the pairs that moved
    let moved: Vec<&PairDelta> = t.pairs.iter().collect();
    if moved.is_empty() {
        o += "<p class=empty>= No pair moved on any metric.</p>";
    } else {
        let rows: Vec<Vec<String>> = moved.iter().take(KEEP).map(|p| pair_row(p)).collect();
        let _ = write!(
            o,
            "<h3 style=\"margin:16px 0 2px;font-size:1rem\">Pairs that moved <span class=flat>· {} of {}, worst first</span></h3>{}",
            moved.len(),
            t.compared,
            table(
                &[("Pair", false), ("Verdicts", false), ("What changed", false)],
                &rows,
                ""
            )
        );
        if moved.len() > KEEP {
            let _ = write!(
                o,
                "<p class=sub>{} more are in <code>diagnostics-delta.json</code>.</p>",
                moved.len() - KEEP
            );
        }
    }
    o + "</section>"
}

/// The page's body.
pub fn body(d: &DiagnosticsDelta) -> String {
    let mut b = String::from(
        "<section class=card><h2>What this is</h2><p class=sub>The data-flow and declared-layout pilots, run on the base's output and on the head's for each pair someone listed. \
         They count facts the source (or the DWARF) has and the output kept. A diagnostic over those pairs, <b>not a score and not a ranking</b>, and never combined with a CFG, type or recovery metric. \
         <b>Unknown is never a pass:</b> a pair measured on the base and unknown on the head lost its evidence, and that is a regression; an output outside the pilot's fragment is counted apart and in no verdict.</p></section>",
    );
    if let Some(t) = &d.data_flow {
        b += &track_card(
            "Data flow (D1)",
            "Which input positions reach the return, and which operator subexpressions it has, in the output against the source. Recall is the facts found of those the source has; precision the facts that are right of those the output claims.",
            t,
        );
    }
    if let Some(t) = &d.type_layout {
        b += &track_card(
            "Declared type layout (D2)",
            "The layout of the struct the first pointer argument points to, in the tool's claim against the DWARF: the fields it got right, and whether the total size agrees.",
            t,
        );
    }
    b
}

/// A standalone page.
pub fn render(d: &DiagnosticsDelta, title: &str) -> String {
    let h = format!(
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench diagnostics{}</p>\
         <h1>{}</h1><p class=sub>Data flow and declared layout, base against head. A sample result: never published, never a ranking.</p></div></header>",
        d.tool
            .as_ref()
            .map(|t| format!(" · {}", esc(t)))
            .unwrap_or_default(),
        esc(title)
    );
    page(title, "en", &(h + &body(d)))
}

/// Write `diagnostics-delta.json`, `diagnostics.html` and the sample marker.
pub fn write(d: &DiagnosticsDelta, title: &str, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("create {}", out.display()))?;
    std::fs::write(
        out.join("diagnostics-delta.json"),
        serde_json::to_vec_pretty(d)?,
    )?;
    std::fs::write(out.join("diagnostics.html"), render(d, title))?;
    std::fs::write(
        out.join(crate::sample::MARKER),
        serde_json::to_vec_pretty(
            &serde_json::json!({"sample": true, "diagnostics": crate::diagnostics_delta::FORMAT}),
        )?,
    )?;
    Ok(())
}
