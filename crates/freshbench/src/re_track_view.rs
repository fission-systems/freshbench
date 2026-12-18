//! The Tracks page: what a tool does under the decompiler, base against head,
//! from a `re-tracks-delta.json`.
//!
//! Laid out like the rest of the developer dashboard: one bar per metric with
//! the runs that got worse on the left and better on the right, every count in
//! a table, the runs that moved named with what changed, and direction always in
//! a glyph and a word beside the colour. Cost is shown as a number and a
//! direction in words and never coloured good or bad: it is noisy, and the delta
//! does not judge it. R1-R3 are named as declared and not compared.
//!
//! It judges nothing itself: every verdict is read from the delta.
//!
//! NON_SCORING: presentation only.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use crate::dev_dashboard::{chip_for, moved, table, verdict_chart_of};
use crate::re_track_delta::{ModeDelta, Run, RunSide, ToolDelta, TracksDelta};
use crate::viewkit::{esc, page};

/// runs listed per mode before the rest is left to the JSON
const KEEP: usize = 100;

fn int(v: f64) -> String {
    format!("{}", v as u64)
}

fn secs(v: f64) -> String {
    format!("{v:.1} s")
}

fn mb(v: f64) -> String {
    format!("{v:.0} MB")
}

/// "▲ 3.2× slower", in words and never good or bad.
fn cost_words(b: f64, h: f64, more: &str, less: &str) -> String {
    if b <= 0.0 || h <= 0.0 || (h / b - 1.0).abs() < 0.005 {
        return "<span class=flat>= about the same</span>".into();
    }
    let (glyph, word, r) = if h > b {
        ("▲", more, h / b)
    } else {
        ("▼", less, b / h)
    };
    format!("<span class=flat>{glyph} {r:.1}× {word}</span>")
}

fn mode_title(mode: &str) -> &'static str {
    match mode {
        "decompile" => "Decompile runs (R5)",
        "boundaries as-built" => "Function list, binary as built (R5 and boundary starts)",
        "boundaries no-unwind" => {
            "Function list, unwind information removed (R5 and boundary starts)"
        }
        _ => "Runs",
    }
}

fn what_changed(r: &Run) -> String {
    let mut out = Vec::new();
    let (b, h) = (&r.base, &r.head);
    if b.status != h.status {
        let why = |s: &RunSide| {
            s.reason
                .as_ref()
                .map(|x| format!(" ({})", esc(&x.replace('_', " "))))
                .unwrap_or_default()
        };
        out.push(format!(
            "<code>run</code> {}{} → {}{}",
            esc(&b.status.replace('_', " ")),
            why(b),
            esc(&h.status.replace('_', " ")),
            why(h)
        ));
    }
    if let (Some(x), Some(y)) = (&b.boundary, &h.boundary) {
        if x.start_match != y.start_match || x.found != y.found {
            out.push(format!(
                "<code>starts</code> {} right of {} listed → {} right of {} listed (of {} functions)",
                x.start_match, x.found, y.start_match, y.found, x.truth
            ));
        }
        if x.exact != y.exact {
            out.push(format!(
                "<code>exact</code> {} → {} starts with the right end",
                x.exact, y.exact
            ));
        }
    }
    if r.metrics.keys().any(|k| k.starts_with("cost.")) {
        if let (Some(x), Some(y)) = (b.usage, h.usage) {
            if r.metrics.contains_key("cost.wall") {
                out.push(format!(
                    "<code>wall</code> {} → {} {}",
                    secs(x.wall_s),
                    secs(y.wall_s),
                    cost_words(x.wall_s, y.wall_s, "slower", "faster")
                ));
            }
            if r.metrics.contains_key("cost.memory") {
                out.push(format!(
                    "<code>memory</code> {} → {} {}",
                    mb(x.max_rss_mb),
                    mb(y.max_rss_mb),
                    cost_words(x.max_rss_mb, y.max_rss_mb, "more", "less")
                ));
            }
        }
    }
    out.join("<br>")
}

fn run_row(r: &Run) -> Vec<String> {
    let mut chips: Vec<String> = r.metrics.iter().map(|(k, v)| chip_for(k, *v)).collect();
    if r.mixed {
        chips.push("<span class=\"chip warn\">mixed</span>".into());
    }
    vec![
        format!(
            "<code style=\"overflow-wrap:break-word\">{}</code>",
            esc(&r.label())
        ),
        chips.join(" "),
        what_changed(r),
    ]
}

fn mode_card(mode: &str, m: &ModeDelta) -> String {
    let mut o = format!(
        "<h3 style=\"margin:18px 0 2px;font-size:1.05rem\">{}</h3><p class=sub>{} run{} on both sides{}{}</p>",
        esc(mode_title(mode)),
        m.compared,
        if m.compared == 1 { "" } else { "s" },
        if m.only_base > 0 {
            format!(" · <b class=bad>{} only the base has</b>", m.only_base)
        } else {
            String::new()
        },
        if m.only_head > 0 {
            format!(" · {} only the head has", m.only_head)
        } else {
            String::new()
        }
    );
    if m.compared == 0 {
        return o + "<p class=empty>No run is on both sides, so there is nothing to compare.</p>";
    }
    let lines: Vec<(String, &crate::metric_delta::Counts)> =
        m.metrics.iter().map(|(k, c)| (k.clone(), c)).collect();
    o += &verdict_chart_of(lines, 150);
    let rows: Vec<Vec<String>> = m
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
            ("Runs", true),
            ("✕ Regressed", true),
            ("? Unproven", true),
            ("✓ Improved", true),
            ("= Unchanged", true),
            ("– No claim", true),
        ],
        &rows,
        "",
    );
    // the numbers behind the bars
    let t = &m.totals;
    let mut num: Vec<Vec<String>> = Vec::new();
    let mut add = |name: &str, v: Vec<String>| {
        let mut r = vec![name.to_string()];
        r.extend(v);
        num.push(r);
    };
    if t.truth > 0 {
        add(
            "function starts right",
            moved(
                Some(t.base_start_match as f64),
                Some(t.head_start_match as f64),
                false,
                int,
            ),
        );
        add(
            "function starts listed",
            vec![
                int(t.base_found as f64),
                int(t.head_found as f64),
                format!(
                    "<span class=flat>{}</span>",
                    if t.base_found == t.head_found {
                        "= same".to_string()
                    } else if t.head_found > t.base_found {
                        format!("▲ {} more", t.head_found - t.base_found)
                    } else {
                        format!("▼ {} fewer", t.base_found - t.head_found)
                    }
                ),
            ],
        );
    }
    if t.base_wall_s > 0.0 || t.head_wall_s > 0.0 {
        add(
            "wall time, summed",
            vec![
                secs(t.base_wall_s),
                secs(t.head_wall_s),
                cost_words(t.base_wall_s, t.head_wall_s, "slower", "faster"),
            ],
        );
        add(
            "peak memory, largest run",
            vec![
                mb(t.base_peak_rss_mb),
                mb(t.head_peak_rss_mb),
                cost_words(t.base_peak_rss_mb, t.head_peak_rss_mb, "more", "less"),
            ],
        );
    }
    if !num.is_empty() {
        o += &table(
            &[
                ("Number", false),
                ("Base", true),
                ("Head", true),
                ("Change", false),
            ],
            &num,
            "",
        );
    }
    if !m.status_moves.is_empty() {
        let rows: Vec<Vec<String>> = m
            .status_moves
            .iter()
            .map(|(k, n)| vec![esc(&k.replace('_', " ")), n.to_string()])
            .collect();
        o += &table(&[("Run, base → head", false), ("Runs", true)], &rows, "");
    }
    if m.runs.is_empty() {
        o += "<p class=empty>= No run moved on any metric.</p>";
    } else {
        let rows: Vec<Vec<String>> = m.runs.iter().take(KEEP).map(run_row).collect();
        let _ = write!(
            o,
            "<h4 style=\"margin:14px 0 2px;font-size:.95rem\">Runs that moved <span class=flat>· {} of {}, worst first</span></h4>{}",
            m.runs.len(),
            m.compared,
            table(
                &[("Binary", false), ("Verdicts", false), ("What changed", false)],
                &rows,
                ""
            )
        );
        if m.runs.len() > KEEP {
            let _ = write!(
                o,
                "<p class=sub>{} more are in <code>re-tracks-delta.json</code>.</p>",
                m.runs.len() - KEEP
            );
        }
    }
    o
}

fn tool_card(name: &str, t: &ToolDelta) -> String {
    let mut o = format!(
        "<section class=card><h2>{}{}</h2>",
        esc(name),
        if t.analysis_only {
            " <span class=flat>· analysis only</span>"
        } else {
            ""
        }
    );
    if t.declared.is_empty() {
        o += "<p class=sub>The registry lists no analysis track for this tool, so only the runs below are compared.</p>";
    } else {
        let _ = write!(
            o,
            "<p class=sub>Declared tracks: {}. <b>Not compared here:</b> a track's score needs its truth pack (<code>re-truth</code>), which a sample run does not hold; this page never fills in a number for them.</p>",
            t.declared
                .iter()
                .map(|x| format!("<code>{}</code>", esc(x)))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if t.modes.is_empty() {
        return o + "<p class=empty>This tool has no run on either side.</p></section>";
    }
    for (mode, m) in &t.modes {
        o += &mode_card(mode, m);
    }
    o + "</section>"
}

/// The page's body.
pub fn body(d: &TracksDelta) -> String {
    let mut b = String::from(
        "<section class=card><h2>What this is</h2><p class=sub>Whether the tool ran, how many function starts it listed and how many of those are right, and what it cost, on the base and on the head, \
         binary by binary. They are the rows the tracks page reads, not a second scorer. <b>A run that was not the tool's</b> (a deadline that cut the job, output nobody could read) is <b>no claim</b>, never a regression. \
         Starts are compared as counts of one binary, precision as an exact fraction, and nothing is averaged or combined. \
         <b>Cost is reported and never judged:</b> a move of 1.5× and at least 2 s (or 128 MB) is marked <i>unproven</i> in either direction, and only between successful runs under the same number of jobs.</p></section>",
    );
    if !d.only_base.is_empty() || !d.only_head.is_empty() {
        let _ = write!(
            b,
            "<section class=card><h2>Tools on one side only</h2><p class=sub>Never compared. Only the base ran: {}. Only the head ran: {}.</p></section>",
            list(&d.only_base),
            list(&d.only_head)
        );
    }
    for (name, t) in &d.tools {
        b += &tool_card(name, t);
    }
    b
}

fn list(v: &[String]) -> String {
    if v.is_empty() {
        "none".into()
    } else {
        v.iter()
            .map(|t| format!("<code>{}</code>", esc(t)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// A standalone page.
pub fn render(d: &TracksDelta, title: &str) -> String {
    let h = format!(
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench tracks{}</p>\
         <h1>{}</h1><p class=sub>Robustness, function starts and cost, base against head. A sample result: never published, never a ranking.</p></div></header>",
        d.tool
            .as_ref()
            .map(|t| format!(" · {}", esc(t)))
            .unwrap_or_default(),
        esc(title)
    );
    page(title, "en", &(h + &body(d)))
}

/// Write `re-tracks-delta.json`, `tracks.html` and the sample marker.
pub fn write(d: &TracksDelta, title: &str, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("create {}", out.display()))?;
    std::fs::write(
        out.join("re-tracks-delta.json"),
        serde_json::to_vec_pretty(d)?,
    )?;
    std::fs::write(out.join("tracks.html"), render(d, title))?;
    std::fs::write(
        out.join(crate::sample::MARKER),
        serde_json::to_vec_pretty(
            &serde_json::json!({"sample": true, "re_tracks": crate::re_track_delta::FORMAT}),
        )?,
    )?;
    Ok(())
}
