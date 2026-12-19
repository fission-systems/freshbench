//! The Diagnostics page: the data-flow (D1), declared-type-layout (D2) and
//! static semantic equivalence (D5) pilots, base against head, from a
//! `diagnostics-delta.json`.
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
use crate::diagnostics_delta::{Decided, DiagnosticsDelta, Outcomes, PairDelta, Side, Track};
use crate::metric_delta::V;
use crate::readability::{self, Frac};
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
        // D5 answers (equivalent, different) are not evidence that was lost
        let answer = ["equivalent", "different"]
            .iter()
            .any(|a| b.status == *a || h.status == *a);
        out.push(format!(
            "<code>{}</code> {} → {}{}",
            if answer { "answer" } else { "evidence" },
            esc(&b.status.replace('_', " ")),
            esc(&h.status.replace('_', " ")),
            why(h)
        ));
    }
    // a pair that stopped being `different` still shows what its base got wrong
    for (side, s) in [("base", b), ("head", h)] {
        if let Some(d) = &s.detail {
            out.push(format!("{side} counterexample: {}", esc(d)));
        }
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

/// `n of d (p%)`, or a dash when there is nothing to take a share of.
fn share(n: usize, d: usize) -> String {
    if d == 0 {
        "–".to_string()
    } else {
        format!("{n} of {d} ({:.1}%)", 100.0 * n as f64 / d as f64)
    }
}

/// What the D5 verifier decided, base and head, and the two shares of the
/// eligible pairs that are worth a look: how many have a counterexample, and
/// how many have any answer at all. `unknown` stays in the denominator.
fn outcomes_table(x: &Outcomes) -> String {
    let row = |name: &str, d: &Decided| {
        vec![
            name.to_string(),
            d.equivalent.to_string(),
            d.different.to_string(),
            d.unknown.to_string(),
            share(d.different, d.eligible()),
            share(d.decided(), d.eligible()),
        ]
    };
    format!(
        "<h3 style=\"margin:16px 0 2px;font-size:1rem\">What the verifier decided <span class=flat>· every eligible pair, unknown counted in the denominator</span></h3>{}",
        table(
            &[
                ("Side", false),
                ("= Equivalent", true),
                ("✕ Counterexample", true),
                ("? Unknown", true),
                ("Counterexample rate", false),
                ("Decided", false),
            ],
            &[row("base", &x.base), row("head", &x.head)],
            "",
        )
    )
}

fn track_card(title: &str, what: &str, t: &Track) -> String {
    let lines: Vec<(String, &crate::metric_delta::Counts)> =
        t.metrics.iter().map(|(k, c)| (k.clone(), c)).collect();
    let mut o = format!(
        "<section class=card><h2>{}</h2><p class=sub>{what}</p>\
         <p class=sub><code style=\"overflow-wrap:anywhere\">{}</code><br>{} pair{} judged, {} not applicable (outside the pilot's closed fragment, in no verdict){}</p>",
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
    if let Some(x) = &t.outcomes {
        o += &outcomes_table(x);
    }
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

/// How a metric's number is written: a count, a signed difference, a share
/// in percent or a ratio.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Count,
    Delta,
    Share,
    Ratio,
}

fn shape_of(metric: &str) -> Shape {
    match metric {
        "max_nesting" => Shape::Count,
        "cyclomatic_delta" => Shape::Delta,
        "ast_size_ratio" | "expansion_ratio" => Shape::Ratio,
        _ => Shape::Share,
    }
}

/// `3/40 (7.5%)`, `31/20 (1.55×)`, `+2`, or a dash when there is nothing to
/// divide by. A pooled value (more than one pair) of a count or a difference is
/// the mean, with the sum and the number of pairs beside it.
fn show(metric: &str, f: &Frac, pooled: bool) -> String {
    let Some(v) = f.value() else {
        return "–".to_string();
    };
    match shape_of(metric) {
        Shape::Share => format!("{}/{} ({:.1}%)", f.n, f.d, 100.0 * v),
        Shape::Ratio => format!("{}/{} ({:.2}×)", f.n, f.d, v),
        Shape::Count if !pooled => f.n.to_string(),
        Shape::Delta if !pooled => format!("{:+}", f.n),
        Shape::Count => format!("{v:.2} mean ({} over {} pairs)", f.n, f.d),
        Shape::Delta => format!("{v:+.2} mean ({:+} over {} pairs)", f.n, f.d),
    }
}

/// Which way the head went on a metric, as a glyph and a word: never a colour
/// that says good or bad, because these are not verdicts.
fn way(less: usize, same: usize, more: usize) -> String {
    format!("▼ {less} less · = {same} same · ▲ {more} more")
}

fn readability_card(t: &readability::Track) -> String {
    let mut o = format!(
        "<section class=card><h2>Readability of the printed C</h2>\
         <p class=sub>Counts over the C the tool printed, read with the same parser as the source function. \
         <b>Not a score, and not good or bad:</b> a <code>goto</code>, a deeper nesting or a longer function is not a wrong decompilation, \
         and a tidy one is not a right one. Each metric says only which way the head went against the base, pair by pair; \
         the pairs that went each way are counted apart and never netted, and nothing here is combined with a structural or semantic metric.</p>\
         <p class=sub><code style=\"overflow-wrap:anywhere\">{}</code><br>{} pair{} compared, {} left out (the source function or an output is missing){}</p>",
        esc(&t.definition),
        t.compared,
        if t.compared == 1 { "" } else { "s" },
        t.incomplete,
        if t.parse_errors != (0, 0) {
            format!(
                "; the parser had to recover from errors in the output of {} base and {} head pair{}",
                t.parse_errors.0,
                t.parse_errors.1,
                if t.parse_errors.0 + t.parse_errors.1 == 1 { "" } else { "s" }
            )
        } else {
            String::new()
        }
    );
    if t.compared == 0 {
        return o + "<p class=empty>No pair has the source function and both outputs, so there is nothing to compare.</p></section>";
    }
    // which way the head went, one bar per metric (pairs, undefined left out)
    o += "<div class=\"stack wide\">";
    for (id, label, _) in readability::METRICS {
        let Some(s) = t.metrics.get(id) else { continue };
        let m = s.moves;
        let n = (m.less + m.same + m.more).max(1) as f64;
        let seg = |c: usize, var: &str| {
            if c == 0 {
                String::new()
            } else {
                format!(
                    "<i class=seg style=\"--w:{:.3};background:var(--{var})\"></i>",
                    100.0 * c as f64 / n
                )
            }
        };
        let _ = write!(
            o,
            "<span class=sl style=\"font-family:var(--sans);font-size:13px\">{}</span><span class=bar>{}{}{}</span><span class=tot>{}</span>",
            esc(label),
            seg(m.less, "s1"),
            seg(m.same, "other"),
            seg(m.more, "s7"),
            way(m.less, m.same, m.more)
        );
    }
    o += "</div><ul class=legend>\
          <li><span class=sw style=\"background:var(--s1)\"></span><span>▼ less in the head than in the base</span></li>\
          <li><span class=sw style=\"background:var(--other)\"></span><span>= the same</span></li>\
          <li><span class=sw style=\"background:var(--s7)\"></span><span>▲ more in the head</span></li></ul>";
    // every number
    let rows: Vec<Vec<String>> = readability::METRICS
        .iter()
        .filter_map(|(id, label, what)| t.metrics.get(*id).map(|s| (id, label, what, s)))
        .map(|(id, label, what, s)| {
            vec![
                format!("{}<br><span class=flat>{}</span>", esc(label), esc(what)),
                show(id, &s.base, true),
                show(id, &s.head, true),
                s.moves.undefined.to_string(),
            ]
        })
        .collect();
    o += &table(
        &[
            ("Metric", false),
            ("Base, all pairs together", false),
            ("Head, all pairs together", false),
            ("Undefined pairs", true),
        ],
        &rows,
        "",
    );
    // the pairs that moved
    if t.pairs.is_empty() {
        o += "<p class=empty>= No pair differs on any metric.</p>";
    } else {
        let rows: Vec<Vec<String>> = t
            .pairs
            .iter()
            .take(KEEP)
            .map(|p| {
                let what: Vec<String> = readability::METRICS
                    .iter()
                    .filter_map(|(id, label, _)| {
                        p.moved.get(*id).map(|(b, h)| {
                            let up = b.compare(h) == Some(std::cmp::Ordering::Less);
                            format!(
                                "{} {}: {} → {}",
                                if up { "▲" } else { "▼" },
                                esc(label),
                                show(id, b, false),
                                show(id, h, false)
                            )
                        })
                    })
                    .collect();
                vec![
                    format!(
                        "<code style=\"overflow-wrap:break-word\">{}</code>",
                        esc(&p.id)
                    ),
                    what.join("<br>"),
                ]
            })
            .collect();
        let _ = write!(
            o,
            "<h3 style=\"margin:16px 0 2px;font-size:1rem\">Pairs that differ <span class=flat>· {} of {}, the most metrics first</span></h3>{}",
            t.pairs.len(),
            t.compared,
            table(&[("Pair", false), ("What changed, base → head", false)], &rows, "")
        );
        if t.pairs.len() > KEEP {
            let _ = write!(
                o,
                "<p class=sub>{} more are in <code>diagnostics-delta.json</code>.</p>",
                t.pairs.len() - KEEP
            );
        }
    }
    o + "</section>"
}

/// The page's body.
pub fn body(d: &DiagnosticsDelta) -> String {
    let mut b = String::from(
        "<section class=card><h2>What this is</h2><p class=sub>The data-flow, declared-layout and static-equivalence pilots, run on the base's output and on the head's for each pair someone listed. \
         They count facts the source (or the DWARF) has and the output kept, and say whether the output is proved to compute what the original machine code does. A diagnostic over those pairs, <b>not a score and not a ranking</b>, and never combined with a CFG, type or recovery metric. \
         <b>Unknown is never a pass:</b> a pair measured on the base and unknown on the head lost its evidence, and that is a regression (for static equivalence, <i>unproven</i>: a lost proof is not a fault found); an output outside the pilot's fragment is counted apart and in no verdict.</p></section>",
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
    if let Some(t) = &d.semantic {
        b += &track_card(
            "Static semantic equivalence (D5)",
            "Whether the output, compiled exactly as printed, returns the same 32-bit value as the original machine code for every input, on a closed fragment (register-only leaf functions, unsigned 32-bit arguments). A counterexample is a pair of inputs on which they differ, checked by a second interpreter; an output the verifier cannot decide is unknown, never equivalent and never different.",
            t,
        );
    }
    if let Some(t) = &d.readability {
        b += &readability_card(t);
    }
    b
}

/// A standalone page.
pub fn render(d: &DiagnosticsDelta, title: &str) -> String {
    let h = format!(
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench diagnostics{}</p>\
         <h1>{}</h1><p class=sub>Data flow, declared layout, static equivalence and readability, base against head. A sample result: never published, never a ranking.</p></div></header>",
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
