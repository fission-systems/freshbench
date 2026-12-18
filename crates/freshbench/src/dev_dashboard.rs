//! The developer dashboard: one static site (`dev/`) for the question "what did
//! my change do?", built from the two files `sample diff` writes (`diff.json`,
//! `metric-delta.json`) and, when there is one, a version history.
//!
//! | page             | answers |
//! |------------------|---------|
//! | `index.html`     | did the gate pass, which metric moved which way, what needs a look |
//! | `metrics.html`   | by how much: GED, status transitions, types, recovery, recompile, coverage |
//! | `functions.html` | which functions, worst first, with the metrics that moved |
//! | `builds.html`    | which builds (arch, compiler, optimisation) got worse or better |
//! | `diagnostics.html` | the data-flow and type-layout pilots, base against head (with `--diagnostics`) |
//! | `tracks.html` | run status, function starts and cost of the RE tracks, base against head (with `--tracks`) |
//! | `diff.html`      | the gate page of `sample diff` (rows, GED distribution) |
//! | `history.html`   | rank and mean GED by version (when a history is given) |
//!
//! The principles are those of the rest of the developer loop:
//!
//! * **It is a sample result.** The directory carries the sample marker; the
//!   publication gate refuses it, and nothing here enters a leaderboard.
//! * **No composite score.** Every metric has its own row, bar and number. A
//!   function that regressed on one metric and improved on another is counted on
//!   both and called out, never netted.
//! * **It computes no verdict.** Every count and verdict is read from
//!   `diff.json` / `metric-delta.json`; this module only lays them out. A file
//!   that does not belong together (another tool, another scorer, not a sample
//!   result) is refused rather than shown.
//! * **Readable first.** Self-contained HTML (no script, no request), light and
//!   dark, direction always in a word and a glyph beside the colour, the
//!   bars drawn in HTML so text keeps its size on a phone.
//!
//! NON_SCORING: presentation only.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};

use crate::comparison_evidence::Comparison;
use crate::diff_view::kpi;
use crate::metric_delta::{Counts, FunctionDelta, GedDelta, MetricDelta, V};
use crate::sample_diff::Diff;
use crate::viewkit::{change, esc, f2, n2, nice_axis, page, with_nav};

/// Pages, in navigation order: (file, label).
const PAGES: [(&str, &str); 4] = [
    ("index.html", "Overview"),
    ("metrics.html", "Metrics"),
    ("functions.html", "Functions"),
    ("builds.html", "Builds"),
];

/// The optional pages of a dashboard: each is there when its file was given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    /// `--history`: rank by version
    pub history: bool,
    /// `--commits`: the quality log, commit by commit
    pub commits: bool,
    /// `--diagnostics`: the data-flow and type-layout pilots, base against head
    pub diagnostics: bool,
    /// `--tracks`: robustness, function starts and cost, base against head
    pub tracks: bool,
}

pub(crate) fn nav(current: &str, extras: Extras) -> String {
    nav_in(current, extras, "")
}

/// The navigation of a page `prefix` away from the dashboard's root (`../`
/// from a function's page).
fn nav_in(current: &str, extras: Extras, prefix: &str) -> String {
    let mut links: Vec<(&str, &str)> = PAGES.to_vec();
    links.push(("diff.html", "Gate"));
    if extras.diagnostics {
        links.push(("diagnostics.html", "Diagnostics"));
    }
    if extras.tracks {
        links.push(("tracks.html", "Tracks"));
    }
    if extras.commits {
        links.push(("commits.html", "Commits"));
    }
    if extras.history {
        links.push(("history.html", "History"));
    }
    let mut o = String::from("<nav class=nav aria-label=\"Developer dashboard\">");
    for (f, l) in links {
        let _ = write!(
            o,
            "<a href=\"{prefix}{f}\"{}>{l}</a>",
            if f == current {
                " aria-current=page"
            } else {
                ""
            }
        );
    }
    o + "</nav>"
}

pub(crate) fn header(d: &Diff, what: &str, sub: &str) -> String {
    let (badge, word) = if d.passed {
        ("pass", "✓ Gate passed")
    } else if d.inconclusive() {
        ("warn", "? Inconclusive")
    } else {
        ("fail", "✕ Gate failed")
    };
    format!(
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench developer dashboard · {}</p>\
         <h1>{} <span class=flat>·</span> {} → {}</h1><p class=sub>{}</p></div>\
         <span class=\"badge {badge}\">{word}</span></header>",
        esc(what),
        esc(&d.tool),
        esc(&d.base.label),
        esc(&d.head.label),
        sub
    )
}

pub(crate) fn footer(d: &Diff) -> String {
    format!(
        "<footer>Scorer <code>{}</code>. A sample result: rows of the pinned sample, base against head of one tool. \
         Not a ranking, and not published.</footer>",
        esc(&d.scorer)
    )
}

/// Whether the two files belong together and are what they claim to be.
pub fn check_inputs(d: &Diff, m: &MetricDelta) -> Result<()> {
    ensure!(d.sample, "diff.json is not a sample result");
    ensure!(m.sample, "metric-delta.json is not a sample result");
    ensure!(
        d.tool == m.tool,
        "diff.json is of tool {} and metric-delta.json of tool {}",
        d.tool,
        m.tool
    );
    ensure!(
        d.scorer == m.scorer,
        "diff.json and metric-delta.json were scored by different scorers ({} and {})",
        d.scorer,
        m.scorer
    );
    ensure!(
        m.format == crate::metric_delta::FORMAT,
        "metric-delta.json has format {}, expected {}",
        m.format,
        crate::metric_delta::FORMAT
    );
    Ok(())
}

// ---- the verdict chart ---------------------------------------------------

/// One bar per metric, worse to the left of a common axis and better to the
/// right, on one scale. Rows that stayed unchanged are not drawn (they are
/// nearly all of them); a metric with nothing to show says so in words.
fn verdict_chart(m: &MetricDelta) -> String {
    verdict_chart_of(m.lines(), 176)
}

/// The verdict chart of any list of (metric, counts): one bar per metric.
///
/// `label_px` is the widest the name column grows: longer names need more.
pub(crate) fn verdict_chart_of(lines: Vec<(String, &Counts)>, label_px: u32) -> String {
    let lines: Vec<_> = lines.into_iter().filter(|l| l.1.compared > 0).collect();
    if lines.is_empty() {
        return "<p class=empty>No metric has a value on both sides.</p>".into();
    }
    // a metric where no row moved is one sentence, not a row of nothing
    let (lines, still): (Vec<_>, Vec<_>) = lines
        .into_iter()
        .partition(|(_, c)| c.regressed + c.uncertain + c.improved > 0);
    if lines.is_empty() {
        return format!(
            "<p class=empty>= No row moved on any metric ({}).</p>",
            still
                .iter()
                .map(|(n, _)| format!("<code>{}</code>", esc(n)))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let max = lines
        .iter()
        .map(|(_, c)| (c.regressed + c.uncertain).max(c.improved))
        .max()
        .unwrap_or(0) as f64;
    let (top, _) = nice_axis(max);
    // a bar keeps 78% of its side at most, so its number fits beside it
    let pct = |n: usize| 78.0 * n as f64 / top;
    let mut o = format!(
        "<div class=dv style=\"--lw:{label_px}px\" role=img aria-label=\"Rows that got worse and better, by metric\">\
         <span class=h></span><span class=\"h l\">◀ worse</span><span class=\"h r\">better ▶</span>",
    );
    for (name, c) in &lines {
        let _ = write!(o, "<span class=dl>{}</span>", esc(name));
        // left, from the outside in: unproven, regressed
        o += "<span class=\"side left\">";
        if c.uncertain > 0 {
            let _ = write!(o, "<span class=num>? {}</span>", c.uncertain);
        }
        if c.regressed > 0 {
            let _ = write!(o, "<span class=num>✕ {}</span>", c.regressed);
        }
        if c.uncertain > 0 {
            let _ = write!(
                o,
                "<i class=\"bar warn\" style=\"--w:{:.2}\" title=\"{} unproven\"></i>",
                pct(c.uncertain),
                c.uncertain
            );
        }
        if c.regressed > 0 {
            let _ = write!(
                o,
                "<i class=\"bar bad\" style=\"--w:{:.2}\" title=\"{} regressed\"></i>",
                pct(c.regressed),
                c.regressed
            );
        }
        o += "</span><span class=\"side right\">";
        if c.improved > 0 {
            let _ = write!(
                o,
                "<i class=\"bar good\" style=\"--w:{:.2}\" title=\"{} improved\"></i><span class=num>✓ {}</span>",
                pct(c.improved),
                c.improved,
                c.improved
            );
        }
        o += "</span>";
    }
    o += "</div>";
    if !still.is_empty() {
        let _ = write!(
            o,
            "<p class=sub style=\"margin-top:12px\"><b class=flat>= No row moved</b> on {}.</p>",
            still
                .iter()
                .map(|(n, _)| format!("<code>{}</code>", esc(n)))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let _ = write!(
        o,
        "<p class=sub style=\"margin-top:10px\">Full width of a side is {} rows. \
         <b class=bad>✕ regressed</b> is proven worse; <b class=warn>? unproven</b> (hatched) differs with overlapping bounds and counts for neither side; \
         <b class=good>✓ improved</b> is proven better. Every row count is in the table below.</p>",
        n2(top)
    );
    o
}

fn counts_table(m: &MetricDelta) -> String {
    let mut o = String::from(
        "<div class=table-wrap><table><thead><tr><th>Metric</th><th class=num>Compared</th><th class=num>✕ Regressed</th>\
         <th class=num>? Unproven</th><th class=num>✓ Improved</th><th class=num>= Unchanged</th><th class=num>Not measured</th></tr></thead><tbody>",
    );
    for (name, c) in m.lines().into_iter().filter(|l| l.1.compared > 0) {
        let cell = |n: usize, class: &str| {
            if n > 0 {
                format!("<td class=num><span class=\"pill {class}\">{n}</span></td>")
            } else {
                "<td class=num>0</td>".into()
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
    o + "</tbody></table></div>"
}

// ---- what needs a look ---------------------------------------------------

/// The things a reader should not miss, each as (class, html).
fn attention(d: &Diff, m: &MetricDelta) -> Vec<(&'static str, String)> {
    let mut v: Vec<(&'static str, String)> = Vec::new();
    if let Some(e) = d
        .evidence
        .as_ref()
        .filter(|e| e.comparison != Comparison::Conclusive)
    {
        v.push((
            if e.comparison == Comparison::Inconclusive {
                "bad"
            } else {
                "warn"
            },
            format!(
                "<b>{}</b> {}",
                if e.comparison == Comparison::Inconclusive {
                    "? Inconclusive: this comparison is not evidence of anything."
                } else {
                    "? Accepted although not evidence."
                },
                esc(&e.reason)
            ),
        ));
    }
    if m.churn.moved_without_output_change > 0 {
        v.push((
            "bad",
            format!(
                "<b>⚠ Determinism alarm.</b> {} functions have a metric that moved while the output is byte-identical. \
                 One scorer cannot do that: look for a flaky tool, or a timeout on one side.",
                m.churn.moved_without_output_change
            ),
        ));
    }
    if m.summary.functions_mixed > 0 {
        v.push((
            "warn",
            format!(
                "<b>{} functions are worse on one metric and better on another.</b> The two are not netted: \
                 <a href=\"functions.html#regressed\">see them</a> (marked <span class=\"chip warn\">mixed</span>).",
                m.summary.functions_mixed
            ),
        ));
    }
    if m.ged.lost > 0 {
        let why = m
            .coverage
            .left_scored_by
            .iter()
            .map(|(k, n)| format!("{} {}", n, esc(k)))
            .collect::<Vec<_>>()
            .join(", ");
        v.push((
            "bad",
            format!(
                "<b>✕ {} rows lost their GED</b> (scored on base, not on head{}). A lost row is a coverage loss, not a neutral change.",
                m.ged.lost,
                if why.is_empty() {
                    String::new()
                } else {
                    format!(": {why}")
                }
            ),
        ));
    }
    if m.ged.counts.uncertain > 0 {
        v.push((
            "warn",
            format!(
                "<b>? {} rows have a different GED whose bounds overlap.</b> Neither side is proven better; \
                 a tighter GED budget would settle them.",
                m.ged.counts.uncertain
            ),
        ));
    }
    if m.churn.silent > 0 {
        v.push((
            "flat",
            format!(
                "{} functions changed output without any metric moving: a change the benchmark cannot see.",
                m.churn.silent
            ),
        ));
    }
    if m.types.truth_mismatch > 0 {
        v.push((
            "warn",
            format!(
                "{} rows have different DWARF truth on the two sides; nothing is claimed for their types.",
                m.types.truth_mismatch
            ),
        ));
    }
    v
}

fn attention_html(d: &Diff, m: &MetricDelta) -> String {
    let items = attention(d, m);
    if items.is_empty() {
        return "<p class=\"note\"><b class=good>✓ Nothing needs a look.</b> No determinism alarm, no lost row, no unproven or mixed function.</p>".into();
    }
    items
        .into_iter()
        .map(|(c, h)| {
            format!(
                "<div class=note style=\"border-left-color:var(--{})\">{h}</div>",
                match c {
                    "bad" => "bad",
                    "warn" => "warn",
                    _ => "neutral",
                }
            )
        })
        .collect()
}

// ---- functions -----------------------------------------------------------

pub(crate) fn chip_for(metric: &str, v: V) -> String {
    let (class, glyph) = match v {
        V::Regressed => ("bad", "✕"),
        V::Improved => ("good", "✓"),
        V::Uncertain => ("warn", "?"),
        V::Unmeasured => ("", "–"),
        V::Unchanged => ("", "="),
    };
    format!(
        "<span class=\"chip {class}\">{glyph} {}</span>",
        esc(metric)
    )
}

/// The pages of the inspector that were written: a function in it is a link.
pub type Linked = BTreeSet<String>;

fn function_row(f: &FunctionDelta, linked: &Linked) -> String {
    let slug = crate::inspector::slug(f);
    let name = if linked.contains(&slug) {
        format!(
            "<a href=\"fn/{slug}.html\"><code>{}</code></a>",
            esc(&f.function)
        )
    } else {
        format!("<code>{}</code>", esc(&f.function))
    };
    let out = match f.output_changed {
        Some(true) => "changed",
        Some(false) => "same",
        None => "–",
    };
    let mut chips = String::new();
    for (k, v) in &f.metrics {
        chips += &chip_for(k, *v);
    }
    if f.mixed {
        chips += " <span class=\"chip warn\">mixed</span>";
    }
    format!(
        "<tr><td>{name}</td><td class=where><code>{}</code><br>{} / {}</td><td class=out>{out}</td>\
         <td class=moves><div class=chips>{chips}</div></td></tr>",
        esc(&f.build),
        esc(&f.project),
        esc(&f.binary)
    )
}

fn function_table(rows: &[&FunctionDelta], keep: usize, linked: &Linked) -> String {
    let mut o = String::from(
        "<div class=table-wrap><table class=fn><thead><tr><th>Function</th><th>Where</th><th>Output</th><th>Metrics that moved</th></tr></thead><tbody>",
    );
    for f in rows.iter().take(keep) {
        o += &function_row(f, linked);
    }
    o += "</tbody></table></div>";
    if rows.len() > keep {
        let _ = write!(
            o,
            "<p class=sub>{} more in <code>metric-delta.json</code>.</p>",
            rows.len() - keep
        );
    }
    o
}

/// The functions with a given worst verdict, in the file's order (worst first,
/// then by build and name).
fn with_verdict(m: &MetricDelta, v: V) -> Vec<&FunctionDelta> {
    m.functions.iter().filter(|f| f.verdict == v).collect()
}

pub fn render_functions(
    d: &Diff,
    m: &MetricDelta,
    keep: usize,
    extras: Extras,
    linked: &Linked,
) -> String {
    let mut b = header(
        d,
        "functions",
        "Every function that did not stay unchanged on every metric, worst first. A chip is one metric: \
         <b class=bad>✕</b> proven worse, <b class=warn>?</b> unproven, <b class=good>✓</b> proven better, – not measured.",
    );
    b += &format!(
        "<div class=kpis>{}{}{}{}</div>",
        kpi(
            "Regressed",
            &with_verdict(m, V::Regressed).len().to_string(),
            "✕ at least one metric worse",
            "bad",
            "of which some also improved elsewhere: see mixed"
        ),
        kpi(
            "Mixed",
            &m.summary.functions_mixed.to_string(),
            "worse and better",
            "warn",
            "never netted"
        ),
        kpi(
            "Unproven",
            &with_verdict(m, V::Uncertain).len().to_string(),
            "? bounds overlap",
            "warn",
            "no regression proven"
        ),
        kpi(
            "Improved only",
            &m.summary.functions_improved_only.to_string(),
            "✓ nothing got worse",
            "good",
            "at least one metric better"
        ),
    );
    let sections = [
        (
            "regressed",
            "Regressed",
            V::Regressed,
            "A metric of these functions is proven worse. Mixed ones also improved on another metric.",
        ),
        (
            "uncertain",
            "Unproven",
            V::Uncertain,
            "A value differs but its bounds overlap: neither side is proven better.",
        ),
        (
            "unmeasured",
            "Not measured",
            V::Unmeasured,
            "Something that was measured on one side and not on the other, with nothing worse or better elsewhere.",
        ),
        (
            "improved",
            "Improved",
            V::Improved,
            "At least one metric is proven better and none is worse.",
        ),
    ];
    let mut any = false;
    for (id, title, v, text) in sections {
        let rows = with_verdict(m, v);
        if rows.is_empty() {
            continue;
        }
        any = true;
        let _ = write!(
            b,
            "<section class=card id=\"{id}\"><h2>{title} <span class=flat>· {}</span></h2><p class=sub>{text}</p>{}</section>",
            rows.len(),
            function_table(&rows, keep, linked)
        );
    }
    if !any {
        b += "<p class=empty>No function moved on any metric.</p>";
    }
    b += &footer(d);
    with_nav(&page("Functions", "en", &b), &nav("functions.html", extras))
}

// ---- metrics -------------------------------------------------------------

/// A table that stacks into cards on a phone: every cell carries its column's
/// name (`data-l`), which the stylesheet prints before it once the columns no
/// longer fit. A table with a `class` of its own (a matrix) is left a table.
pub(crate) fn table(head: &[(&str, bool)], rows: &[Vec<String>], class: &str) -> String {
    let class = if class.is_empty() { "stk" } else { class };
    let mut o = format!("<div class=table-wrap><table class=\"{class}\"><thead><tr>");
    for (h, num) in head {
        let _ = write!(o, "<th{}>{h}</th>", if *num { " class=num" } else { "" });
    }
    o += "</tr></thead><tbody>";
    for r in rows {
        o += "<tr>";
        for (i, c) in r.iter().enumerate() {
            let _ = write!(
                o,
                "<td data-l=\"{}\"{}>{c}</td>",
                esc(head[i].0),
                if head[i].1 { " class=num" } else { "" }
            );
        }
        o += "</tr>";
    }
    o + "</tbody></table></div>"
}

/// base, head and the change in words, for one number.
pub(crate) fn moved(
    b: Option<f64>,
    h: Option<f64>,
    lower_is_better: bool,
    fmt: fn(f64) -> String,
) -> Vec<String> {
    match (b, h) {
        (Some(b), Some(h)) => {
            let (t, c) = change(b, h, lower_is_better);
            vec![
                fmt(b),
                fmt(h),
                format!("<span class={c}>{}</span>", esc(&t)),
            ]
        }
        (b, h) => vec![
            b.map_or("–".into(), fmt),
            h.map_or("–".into(), fmt),
            "<span class=flat>not comparable</span>".into(),
        ],
    }
}

fn ged_card(title: &str, g: &GedDelta) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut add = |name: &str, v: Vec<String>| {
        let mut r = vec![name.to_string()];
        r.extend(v);
        rows.push(r);
    };
    add("mean GED", moved(g.base_mean, g.head_mean, true, f2));
    add("p95 (worst 5%)", moved(g.base_p95, g.head_p95, true, f2));
    add(
        "mean bound width",
        moved(g.base_bound_width, g.head_bound_width, true, f2),
    );
    let c = &g.counts;
    format!(
        "<section class=card><h2>{}</h2><p class=sub>On the {} rows with a GED on both sides. Lower is better. \
         A row is regressed only when head's lower bound is above base's upper bound.</p>{}\
         <p class=sub>✕ {} regressed · ? {} unproven · ✓ {} improved · = {} unchanged. \
         Rows lost (scored on base only): <b class={}>{}</b>; gained: {}. \
         Proven worse by at least <b>{}</b> in total, proven better by at least <b>{}</b>.</p></section>",
        esc(title),
        c.compared,
        table(
            &[("", false), ("Base", true), ("Head", true), ("Change", false)],
            &rows,
            ""
        ),
        c.regressed,
        c.uncertain,
        c.improved,
        c.unchanged,
        if g.lost > 0 { "bad" } else { "flat" },
        g.lost,
        g.gained,
        n2(g.proven_worse_by_at_least),
        n2(g.proven_better_by_at_least)
    )
}

/// The base-to-head matrix of one status: where the rows were and where they
/// went. The diagonal (nothing moved) is muted, the rest is what changed.
fn transition_matrix(t: &std::collections::BTreeMap<String, usize>) -> String {
    let order = ["pass", "fail", "unknown", "not_applicable", "not_measured"];
    let mut states: Vec<String> = order.iter().map(|s| s.to_string()).collect();
    for k in t.keys() {
        for s in k.split("->") {
            if !states.iter().any(|x| x == s) {
                states.push(s.to_string());
            }
        }
    }
    let used: Vec<&String> = states
        .iter()
        .filter(|s| {
            t.keys().any(|k| {
                let mut p = k.split("->");
                p.next() == Some(s.as_str()) || p.next() == Some(s.as_str())
            })
        })
        .collect();
    let mut o = String::from(
        "<div class=table-wrap><table class=matrix><thead><tr><th>base ↓ · head →</th>",
    );
    for s in &used {
        let _ = write!(o, "<th class=num>{}</th>", esc(&s.replace('_', " ")));
    }
    o += "</tr></thead><tbody>";
    for b in &used {
        let _ = write!(o, "<tr><td><code>{}</code></td>", esc(&b.replace('_', " ")));
        for h in &used {
            let n = t.get(&format!("{b}->{h}")).copied().unwrap_or(0);
            let (class, text) = if b == h {
                ("diag", n.to_string())
            } else if n == 0 {
                ("diag", "·".to_string())
            } else {
                (
                    "off",
                    format!("<span class=\"pill {}\">{n}</span>", transition_class(b, h)),
                )
            };
            let _ = write!(o, "<td class=\"num {class}\">{text}</td>");
        }
        o += "</tr>";
    }
    o + "</tbody></table></div>"
}

fn transition_class(from: &str, to: &str) -> &'static str {
    match (from, to) {
        ("pass", "fail") => "bad",
        ("fail", "pass") => "good",
        ("pass" | "fail", "unknown") | ("unknown", "pass" | "fail") => "warn",
        _ => "",
    }
}

fn counts_row(name: &str, c: &Counts) -> Vec<String> {
    vec![
        format!("<code>{}</code>", esc(name)),
        c.compared.to_string(),
        c.regressed.to_string(),
        c.uncertain.to_string(),
        c.improved.to_string(),
        c.unchanged.to_string(),
    ]
}

fn pct1(x: f64) -> String {
    format!("{:.1}%", 100.0 * x)
}

// ---- where the GED comes from ----------------------------------------------

/// Base and head as two stacked bars of one GED total, on one scale: the size
/// gap (nodes, edges) and what it does not explain. Every segment's number is
/// in the legend below, so colour tells the parts apart and nothing more.
fn composition_bars(g: &crate::cfg_breakdown::GraphBreakdown) -> String {
    let max = g.base.ged.max(g.head.ged).max(1.0);
    let seg = |v: f64, var: &str| {
        if v > 0.0 {
            format!(
                "<i class=seg style=\"--w:{:.3};background:var(--{var})\"></i>",
                100.0 * v / max
            )
        } else {
            String::new()
        }
    };
    let mut o = String::from("<div class=stack>");
    for (name, s) in [("base", &g.base), ("head", &g.head)] {
        let _ = write!(
            o,
            "<span class=sl>{name}</span><span class=bar>{}{}{}</span><span class=tot>{}</span>",
            seg(s.node_gap_total, "s1"),
            seg(s.edge_gap_total, "s3"),
            seg(s.beyond_total, "s2"),
            n2(s.ged)
        );
    }
    o += "</div><ul class=legend>";
    for (var, label, key) in [
        ("s1", "node gap", 0),
        ("s3", "edge gap", 1),
        ("s2", "beyond the size gap", 2),
    ] {
        let part = |s: &crate::cfg_breakdown::Side| match key {
            0 => s.node_gap_total,
            1 => s.edge_gap_total,
            _ => s.beyond_total,
        };
        let _ = write!(
            o,
            "<li><span class=sw style=\"background:var(--{var})\"></span><span>{label}: base <b>{}</b> → head <b>{}</b></span></li>",
            n2(part(&g.base)),
            n2(part(&g.head))
        );
    }
    o + "</ul>"
}

fn breakdown_graph(title: &str, g: &crate::cfg_breakdown::GraphBreakdown) -> String {
    if g.common == 0 {
        return String::new();
    }
    let (b, h) = (&g.base, &g.head);
    let mean = |s: &crate::cfg_breakdown::Side| s.ged / s.rows as f64;
    let gap = |x: Option<f64>| x.map_or("–".to_string(), |v| format!("{v:+.2}"));
    let share = |s: &crate::cfg_breakdown::Side| s.beyond_share().map_or("–".to_string(), pct1);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut moved_row = |label: &str, bv: Option<f64>, hv: Option<f64>, fmt: fn(f64) -> String| {
        let mut r = vec![label.to_string()];
        r.extend(moved(bv, hv, true, fmt));
        rows.push(r);
    };
    moved_row("mean GED", Some(mean(b)), Some(mean(h)), f2);
    moved_row(
        "mean node gap, size only",
        Some(b.node_gap_total / b.rows as f64),
        Some(h.node_gap_total / h.rows as f64),
        f2,
    );
    moved_row(
        "mean edge gap, size only",
        Some(b.edge_gap_total / b.rows as f64),
        Some(h.edge_gap_total / h.rows as f64),
        f2,
    );
    moved_row(
        "mean beyond the size gap",
        Some(b.beyond_total / b.rows as f64),
        Some(h.beyond_total / h.rows as f64),
        f2,
    );
    let plain =
        |label: &str, bv: String, hv: String| vec![label.to_string(), bv, hv, String::new()];
    rows.push(plain("share beyond the size gap", share(b), share(h)));
    rows.push(plain(
        "output has more nodes than the source",
        format!("{} rows", b.nodes_more),
        format!("{} rows", h.nodes_more),
    ));
    rows.push(plain(
        "output has fewer nodes",
        format!("{} rows", b.nodes_fewer),
        format!("{} rows", h.nodes_fewer),
    ));
    rows.push(plain(
        "output has as many nodes",
        format!("{} rows", b.nodes_same),
        format!("{} rows", h.nodes_same),
    ));
    rows.push(plain(
        "mean node difference (signed)",
        gap(b.mean_node_gap),
        gap(h.mean_node_gap),
    ));
    rows.push(plain(
        "mean edge difference (signed)",
        gap(b.mean_edge_gap),
        gap(h.mean_edge_gap),
    ));

    let band_rows: Vec<Vec<String>> = g
        .bands
        .iter()
        .map(|r| {
            let (t, c) = change(r.base_mean_ged, r.head_mean_ged, true);
            vec![
                format!("<code>{}</code>", esc(&r.band)),
                r.rows.to_string(),
                f2(r.base_mean_ged),
                f2(r.head_mean_ged),
                format!("<span class={c}>{}</span>", esc(&t)),
                r.head_beyond_share.map_or("–".into(), pct1),
            ]
        })
        .collect();
    let left_out: usize = g.skipped.values().sum();
    format!(
        "<section class=card><h2>{}</h2>\
         <p class=sub>The {} rows scored on both sides. Every GED is at least the size difference of its graphs \
         (a block more or fewer is one edit, so is an edge): that part is the <b>size gap</b>. The rest is \
         <b>beyond the size gap</b>, edits that need a relabelled block or a rewired edge, a graph of the right size \
         and the wrong shape. A split of the number, not the edit path.</p>{}{}\
         <h3 style=\"margin:16px 0 2px;font-size:1rem\">By source size</h3>\
         <p class=sub>Source graphs grouped by node count; mean GED per row, base against head.</p>{}{}</section>",
        esc(title),
        g.common,
        composition_bars(g),
        table(
            &[("", false), ("Base", true), ("Head", true), ("Change", false)],
            &rows,
            ""
        ),
        table(
            &[
                ("Source nodes", false),
                ("Rows", true),
                ("Base mean", true),
                ("Head mean", true),
                ("Change", false),
                ("Beyond gap (head)", true)
            ],
            &band_rows,
            ""
        ),
        if left_out > 0 {
            format!(
                "<p class=sub>{left_out} rows are left out of this split: {}.</p>",
                g.skipped
                    .iter()
                    .map(|(k, n)| format!("{n} {}", esc(&k.replace('_', " "))))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        } else {
            String::new()
        }
    )
}

fn breakdown_html(m: &MetricDelta) -> String {
    breakdown_graph("Where the CFG GED comes from", &m.breakdown.cfg)
        + &breakdown_graph("Where the Joern GED comes from", &m.breakdown.joern)
}

pub fn render_metrics(d: &Diff, m: &MetricDelta, extras: Extras) -> String {
    let mut b = header(
        d,
        "metrics",
        "How far each metric moved. Nothing here is summed across metrics: a gain on one never offsets a loss on another.",
    );
    let mut no_ged: Vec<&str> = Vec::new();
    for (title, g) in [
        ("GED of the control-flow graph", &m.ged),
        ("GED of the Joern graph", &m.joern_ged),
    ] {
        if g.counts.compared > 0 {
            b += &ged_card(title, g);
        } else {
            no_ged.push(title);
        }
    }
    if !no_ged.is_empty() {
        let _ = write!(
            b,
            "<p class=empty>No row has a value for {} on both sides.</p>",
            no_ged.join(" or ")
        );
    }

    b += &breakdown_html(m);

    // row statuses
    let mut st = String::new();
    for (name, s) in m.status.iter().filter(|(_, s)| s.counts.compared > 0) {
        let moved: usize = s
            .transitions
            .iter()
            .filter(|(k, _)| {
                let mut p = k.split("->");
                p.next() != p.next()
            })
            .map(|(_, n)| n)
            .sum();
        let _ = write!(
            st,
            "<h3 style=\"margin:14px 0 2px;font-size:1rem\"><code>{}</code> <span class=flat>· {} of {} rows changed status</span></h3>{}",
            esc(name),
            moved,
            s.counts.compared,
            transition_matrix(&s.transitions)
        );
    }
    if !st.is_empty() {
        let _ = write!(
            b,
            "<section class=card><h2>Row statuses</h2><p class=sub>Where the rows of each status went, base to head. \
             <span class=\"pill bad\">pass → fail</span> is a regression, <span class=\"pill good\">fail → pass</span> an improvement, \
             and a move to or from <i>unknown</i> is unproven.</p>{st}</section>"
        );
    }

    // types
    let t = &m.types;
    if t.counts.compared > 0 {
        let rows = vec![
            counts_row("types (any component)", &t.counts),
            counts_row("params right", &t.params_right),
            counts_row("locals matched", &t.locals_matched),
            counts_row("return right", &t.return_right),
            counts_row("perfect", &t.perfect),
        ];
        let _ = write!(
            b,
            "<section class=card><h2>Types</h2><p class=sub>By component. A row regresses when any component got worse and improves when one got better and none worse.</p>{}\
             <p class=sub>Evidence lost (types on base, none on head): <b class={}>{}</b>; gained: {}.</p></section>",
            table(
                &[("Component", false), ("Compared", true), ("✕ Regressed", true), ("? Unproven", true), ("✓ Improved", true), ("= Unchanged", true)],
                &rows,
                ""
            ),
            if t.lost > 0 { "bad" } else { "flat" },
            t.lost,
            t.gained
        );
    }

    // recovery
    if m.recovery
        .values()
        .any(|r| r.counts.compared > 0 && r.truth > 0)
    {
        let rows: Vec<Vec<String>> = m
            .recovery
            .iter()
            .filter(|(_, r)| r.counts.compared > 0 && r.truth > 0)
            .map(|(k, r)| {
                let mut row = vec![format!("<code>{}</code>", esc(k)), r.truth.to_string()];
                row.extend(moved(r.base_recall, r.head_recall, false, pct1));
                row.push(format!(
                    "✕ {} · ✓ {}",
                    r.counts.regressed, r.counts.improved
                ));
                row
            })
            .collect();
        let _ = write!(
            b,
            "<section class=card><h2>Recovery</h2><p class=sub>How much of what the source has the output has too (constants, strings, calls, call arguments, members), over the rows compared. Higher is better.</p>{}</section>",
            table(
                &[("Kind", false), ("In source", true), ("Base recall", true), ("Head recall", true), ("Change", false), ("Rows", true)],
                &rows,
                ""
            )
        );
    }

    // recompile
    let rc = &m.recompile;
    if rc.compiles.compared + rc.exact.compared + rc.similarity.compared > 0 {
        let rows = vec![
            counts_row("compiles", &rc.compiles),
            counts_row("exact", &rc.exact),
            counts_row("similarity", &rc.similarity),
        ];
        let sim = moved(
            rc.base_mean_similarity,
            rc.head_mean_similarity,
            false,
            pct1,
        );
        let _ = write!(
            b,
            "<section class=card><h2>Recompile</h2><p class=sub>Does the output compile again, and how close is the result. Mean similarity: base {}, head {}, <span>{}</span>.</p>{}\
             <p class=sub>Lost: <b class={}>{}</b>; gained: {}.</p></section>",
            sim[0],
            sim[1],
            sim[2],
            table(
                &[("", false), ("Compared", true), ("✕ Regressed", true), ("? Unproven", true), ("✓ Improved", true), ("= Unchanged", true)],
                &rows,
                ""
            ),
            if rc.lost > 0 { "bad" } else { "flat" },
            rc.lost,
            rc.gained
        );
    }

    // coverage and churn
    let cv = &m.coverage;
    let (cc, ct) = change(cv.base_scored as f64, cv.head_scored as f64, false);
    let mut trans: Vec<(&String, &usize)> = cv.outcome_transitions.iter().collect();
    trans.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    let trows: Vec<Vec<String>> = trans
        .iter()
        .map(|(k, n)| {
            vec![
                format!("<code>{}</code>", esc(&k.replace("->", " → "))),
                n.to_string(),
            ]
        })
        .collect();
    let ch = &m.churn;
    let _ = write!(
        b,
        "<section class=card><h2>Coverage and churn</h2><p class=sub>Rows scored: base {}, head {}, <b class={ct}>{}</b>.</p>{}\
         <p class=sub>Output churn: {}. {}</p></section>",
        cv.base_scored,
        cv.head_scored,
        esc(&cc),
        if trows.is_empty() {
            "<p class=empty>No row changed its outcome.</p>".to_string()
        } else {
            table(&[("Outcome moved", false), ("Rows", true)], &trows, "")
        },
        if ch.compared > 0 {
            format!(
                "the output text changed on <b>{}</b> of {} functions ({}), {} of them with no metric moving",
                ch.changed,
                ch.compared,
                ch.churn_rate.map_or("-".into(), pct1),
                ch.silent
            )
        } else {
            "no output hash was recorded, so it is not known".into()
        },
        if ch.moved_without_output_change > 0 {
            format!(
                "<b class=bad>⚠ {} functions moved a metric with a byte-identical output.</b>",
                ch.moved_without_output_change
            )
        } else {
            String::new()
        }
    );
    b += &footer(d);
    with_nav(&page("Metrics", "en", &b), &nav("metrics.html", extras))
}

// ---- overview ------------------------------------------------------------

pub fn render_index(d: &Diff, m: &MetricDelta, extras: Extras, linked: &Linked) -> String {
    let mut b = header(
        d,
        "overview",
        "What this change did, metric by metric. The gate verdict is the badge; \
         everything below it is context, and no number here is a sum across metrics.",
    );
    let mut k = String::from("<div class=kpis>");
    match (d.base.mean_ged_on_common, d.head.mean_ged_on_common) {
        (Some(bm), Some(hm)) => {
            let (t, c) = change(bm, hm, true);
            k += &kpi(
                "Mean GED",
                &n2(hm),
                &t,
                c,
                &format!("base {} · {} rows in both", n2(bm), d.common_scored),
            );
        }
        _ => k += &kpi("Mean GED", "-", "", "flat", "no row scored in both"),
    }
    k += &kpi(
        "Regressed rows",
        &d.regressed.to_string(),
        &format!(
            "{} the gate allows {}",
            if d.regressed <= d.max_regressions {
                "✓"
            } else {
                "✕"
            },
            d.max_regressions
        ),
        if d.regressed == 0 {
            "good"
        } else if d.regressed <= d.max_regressions {
            "warn"
        } else {
            "bad"
        },
        "status or GED proven worse",
    );
    k += &kpi(
        "Improved rows",
        &d.improved.to_string(),
        if d.improved > 0 {
            "✓ proven better"
        } else {
            "none"
        },
        if d.improved > 0 { "good" } else { "flat" },
        "status gained or GED proven lower",
    );
    k += &kpi(
        "Mixed functions",
        &m.summary.functions_mixed.to_string(),
        if m.summary.functions_mixed > 0 {
            "worse and better"
        } else {
            "none"
        },
        if m.summary.functions_mixed > 0 {
            "warn"
        } else {
            "flat"
        },
        "never netted against each other",
    );
    let (t, c) = change(d.base.scored as f64, d.head.scored as f64, false);
    k += &kpi(
        "Rows scored",
        &format!("{}/{}", d.head.scored, d.head.rows),
        &t,
        c,
        &format!("base {}/{}", d.base.scored, d.base.rows),
    );
    k += &kpi(
        "Output churn",
        &m.churn.churn_rate.map_or("-".into(), pct1),
        &format!("{} of {} functions", m.churn.changed, m.churn.compared),
        "flat",
        "how many outputs changed at all",
    );
    k += "</div>";
    b += &k;

    let _ = write!(
        b,
        "<section class=card><h2>Needs a look</h2>{}</section>",
        attention_html(d, m)
    );
    let _ = write!(
        b,
        "<section class=card><h2>What moved, metric by metric</h2>\
         <p class=sub>Each metric on its own row. Rows that got worse go left, rows that got better go right, on one scale.</p>{}\
         <details><summary>The same as a table</summary>{}</details></section>",
        verdict_chart(m),
        counts_table(m)
    );

    let worst: Vec<&FunctionDelta> = m
        .functions
        .iter()
        .filter(|f| f.verdict == V::Regressed)
        .collect();
    if !worst.is_empty() {
        let _ = write!(
            b,
            "<section class=card><h2>Worst functions</h2><p class=sub>The first of {} regressed functions. \
             <a href=\"functions.html#regressed\">All of them</a>.</p>{}</section>",
            worst.len(),
            function_table(&worst, 8, linked)
        );
    }
    b += &footer(d);
    with_nav(
        &page("Developer dashboard", "en", &b),
        &nav("index.html", extras),
    )
}

/// The two rows files `sample diff` was given, for the function inspector: a
/// page for each of the first `limit` functions of the delta (worst first).
pub struct InspectRows<'a> {
    pub base: &'a Path,
    pub head: &'a Path,
    pub limit: usize,
}

/// The rows of the functions that get a page, paired. Refuses rows that are not
/// the ones the diff was made from, before anything is written.
fn inspected<'a>(
    d: &Diff,
    m: &'a MetricDelta,
    base: &'a [crate::rows::Row],
    head: &'a [crate::rows::Row],
    limit: usize,
) -> Result<
    Vec<(
        &'a FunctionDelta,
        &'a crate::rows::Row,
        &'a crate::rows::Row,
    )>,
> {
    ensure!(
        base.len() == d.base.rows && head.len() == d.head.rows,
        "the rows files have {} and {} rows, the diff was made from {} and {}: not the same files",
        base.len(),
        head.len(),
        d.base.rows,
        d.head.rows
    );
    for (side, rows) in [("base", base), ("head", head)] {
        ensure!(
            rows.iter()
                .all(|r| r.tool == d.tool && r.scorer == d.scorer),
            "the {side} rows are of another tool or scorer than the diff ({}, {})",
            d.tool,
            d.scorer
        );
    }
    let (bi, hi) = (crate::inspector::index(base), crate::inspector::index(head));
    let mut out = Vec::new();
    for f in m.functions.iter().take(limit) {
        let k = crate::inspector::key_of(f);
        match (bi.get(&k), hi.get(&k)) {
            (Some(b), Some(h)) => out.push((f, *b, *h)),
            _ => bail!(
                "function {} ({}, {}) of the diff is not in the rows files: not the same files",
                f.function,
                f.project,
                f.build
            ),
        }
    }
    Ok(out)
}

/// The files that add a page each to the dashboard (all optional).
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtraFiles<'a> {
    /// a history file (`history add`): the rank by version
    pub history: Option<&'a Path>,
    /// a quality log (`dev log add`): the Commits page
    pub commits: Option<&'a Path>,
    /// a `diagnostics-delta.json`: the Diagnostics page
    pub diagnostics: Option<&'a Path>,
    /// a `re-tracks-delta.json`: the Tracks page
    pub tracks: Option<&'a Path>,
}

/// Write the dashboard of the diff in `diff_dir` into `out`. `history` is the
/// history file to draw, when there is one; `rows` adds a page per function.
pub fn write(
    diff_dir: &Path,
    files: ExtraFiles,
    rows: Option<InspectRows>,
    keep: usize,
    out: &Path,
) -> Result<()> {
    let ExtraFiles {
        history,
        commits,
        diagnostics,
        tracks,
    } = files;
    let read = |name: &str| -> Result<Vec<u8>> {
        std::fs::read(diff_dir.join(name)).with_context(|| {
            format!(
                "{} (is this a `sample diff` output directory?)",
                diff_dir.join(name).display()
            )
        })
    };
    let mut d: Diff = serde_json::from_slice(&read("diff.json")?).context("diff.json")?;
    let m: MetricDelta =
        serde_json::from_slice(&read("metric-delta.json")?).context("metric-delta.json")?;
    check_inputs(&d, &m)?;
    if !diff_dir.join(crate::sample::MARKER).exists() {
        bail!(
            "{} has no {}: not a sample diff output",
            diff_dir.display(),
            crate::sample::MARKER
        );
    }
    let hist = match history {
        Some(p) => Some(crate::history::read(p)?),
        None => None,
    };
    let log = match commits {
        Some(p) => {
            let l = crate::quality_log::read(p)?;
            ensure!(
                l.tool == d.tool,
                "{} is a log of {}, the diff is of {}: the commits page shows one tool",
                p.display(),
                l.tool,
                d.tool
            );
            Some(l)
        }
        None => None,
    };
    let diag = match diagnostics {
        Some(p) => {
            let x = crate::diagnostics_delta::read(p)?;
            if let Some(t) = &x.tool {
                ensure!(
                    *t == d.tool,
                    "{} is of {t}, the diff is of {}: the diagnostics page shows one tool",
                    p.display(),
                    d.tool
                );
            }
            Some(x)
        }
        None => None,
    };
    let trk = match tracks {
        Some(p) => {
            let x = crate::re_track_delta::read(p)?;
            if let Some(t) = &x.tool {
                ensure!(
                    *t == d.tool,
                    "{} is of {t}, the diff is of {}: the tracks page shows one tool",
                    p.display(),
                    d.tool
                );
            }
            Some(x)
        }
        None => None,
    };
    let extras = Extras {
        history: hist.is_some(),
        commits: log.is_some(),
        diagnostics: diag.is_some(),
        tracks: trk.is_some(),
    };
    let loaded = match &rows {
        Some(r) => Some((
            crate::sample_diff::read_rows(r.base)?,
            crate::sample_diff::read_rows(r.head)?,
            r.limit,
        )),
        None => None,
    };
    let pages = match &loaded {
        Some((b, h, limit)) => inspected(&d, &m, b, h, *limit)?,
        None => Vec::new(),
    };
    let linked: Linked = pages
        .iter()
        .map(|(f, _, _)| crate::inspector::slug(f))
        .collect();
    std::fs::create_dir_all(out).with_context(|| format!("create {}", out.display()))?;
    std::fs::write(
        out.join("index.html"),
        render_index(&d, &m, extras, &linked),
    )?;
    std::fs::write(out.join("metrics.html"), render_metrics(&d, &m, extras))?;
    std::fs::write(
        out.join("functions.html"),
        render_functions(&d, &m, keep, extras, &linked),
    )?;
    std::fs::write(
        out.join("builds.html"),
        crate::build_heatmap::render(&d, &m, extras),
    )?;
    if !pages.is_empty() {
        let dir = out.join("fn");
        std::fs::create_dir_all(&dir)?;
        let nav = nav_in("functions.html", extras, "../");
        for (f, b, h) in &pages {
            std::fs::write(
                dir.join(format!("{}.html", crate::inspector::slug(f))),
                crate::inspector::render(f, b, h, &d, &nav),
            )?;
        }
    }
    d.delta = Some(m);
    std::fs::write(
        out.join("diff.html"),
        with_nav(
            &crate::diff_view::render(&d, keep),
            &nav("diff.html", extras),
        ),
    )?;
    if let Some(x) = &diag {
        let mut b = header(
            &d,
            "diagnostics",
            "The data-flow and declared-layout pilots on the base's output and the head's. A diagnostic over listed pairs, never a score.",
        );
        b += &crate::diagnostics_view::body(x);
        b += &footer(&d);
        std::fs::write(
            out.join("diagnostics.html"),
            with_nav(
                &page("Diagnostics", "en", &b),
                &nav("diagnostics.html", extras),
            ),
        )?;
    }
    if let Some(x) = &trk {
        let mut b = header(
            &d,
            "tracks",
            "Whether the tool ran, the function starts it listed and what it cost, on the base and on the head. Each metric on its own; cost is shown, never judged.",
        );
        b += &crate::re_track_view::body(x);
        b += &footer(&d);
        std::fs::write(
            out.join("tracks.html"),
            with_nav(&page("Tracks", "en", &b), &nav("tracks.html", extras)),
        )?;
    }
    if let Some(l) = &log {
        let mut b = header(
            &d,
            "commits",
            "How this tool's quality vector moved, commit by commit. Each metric on its own; a drift too small for any one gate shows here.",
        );
        b += &crate::quality_view::body(l);
        b += &footer(&d);
        std::fs::write(
            out.join("commits.html"),
            with_nav(&page("Commits", "en", &b), &nav("commits.html", extras)),
        )?;
    }
    if let Some(h) = hist {
        std::fs::write(
            out.join("history.html"),
            with_nav(
                &crate::history::render(&h, "Version history"),
                &nav(
                    "history.html",
                    Extras {
                        history: true,
                        ..extras
                    },
                ),
            ),
        )?;
    }
    std::fs::write(
        out.join(crate::sample::MARKER),
        serde_json::to_vec_pretty(&serde_json::json!({"sample": true, "dev_dashboard": FORMAT}))?,
    )?;
    Ok(())
}

pub const FORMAT: &str = "freshbench-dev-dashboard/1";

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_status_matrix_names_regressions_and_mutes_the_diagonal() {
        let t: BTreeMap<String, usize> = [
            ("pass->pass", 5),
            ("pass->fail", 2),
            ("fail->pass", 1),
            ("fail->fail", 9),
            ("pass->unknown", 3),
        ]
        .into_iter()
        .map(|(k, n)| (k.to_string(), n))
        .collect();
        let h = transition_matrix(&t);
        assert!(h.contains("<span class=\"pill bad\">2</span>"), "{h}");
        assert!(h.contains("<span class=\"pill good\">1</span>"));
        assert!(h.contains("<span class=\"pill warn\">3</span>"));
        assert!(h.contains("class=\"num diag\">9<"), "{h}");
        // a state nobody was in or went to is not a column
        assert!(!h.contains("not applicable"));
    }

    #[test]
    fn the_current_page_is_marked_and_the_history_link_is_optional() {
        let n = nav("metrics.html", Extras::default());
        assert!(n.contains("aria-current=page>Metrics"));
        assert_eq!(n.matches("aria-current").count(), 1);
        assert!(!n.contains("history.html"));
        assert!(nav(
            "history.html",
            Extras {
                history: true,
                ..Extras::default()
            }
        )
        .contains("aria-current=page>History"));
        let n = nav(
            "commits.html",
            Extras {
                commits: true,
                ..Extras::default()
            },
        );
        assert!(n.contains("aria-current=page>Commits") && !n.contains("history.html"));
    }

    #[test]
    fn a_page_with_a_nav_has_exactly_one_at_the_top() {
        let p = with_nav(&page("t", "en", "<p>x</p>"), "<nav>n</nav>");
        assert_eq!(p.matches("<nav>").count(), 1);
        assert!(p.find("<nav>").unwrap() < p.find("<p>x</p>").unwrap());
    }
}
