//! The function inspector: one page for one function, base against head, with
//! every number its two rows carry.
//!
//! The dashboard says *which* functions moved; this page says *how*, in the
//! order of the scorer: the outcome, the two GEDs (value, whether it is exact,
//! its interval), the five row statuses, types by component, what recovery kept
//! of the source's constants, strings, calls and members, recompilation, and
//! whether the output text changed at all. Every line carries the verdict
//! `metric-delta.json` gave that metric for this function, in a word and a
//! glyph: this module computes none, it only puts the two rows next to each
//! other.
//!
//! What it cannot show is the decompiled text: a row holds the sha256 of the
//! output, not the output, so the page says whether the text changed and leaves
//! the text to the run that produced it.
//!
//! NON_SCORING: presentation only; it reads rows and the delta, and writes
//! nothing but HTML.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use crate::manifest::sha256_bytes;
use crate::metric_delta::{FunctionDelta, V};
use crate::rows::{GedScore, Row};
use crate::sample_diff::{lower_of, Diff};
use crate::viewkit::{esc, n2, page, with_nav};

/// The file name (without extension) of a function's page: a short hash of its
/// identity, so it never depends on a character a file name cannot hold.
pub fn slug(f: &FunctionDelta) -> String {
    let id = format!("{}\0{}\0{}\0{}", f.build, f.project, f.binary, f.function);
    format!("f-{}", &sha256_bytes(id.as_bytes())[..12])
}

/// Rows by (build, project, binary, function), the identity `metric-delta.json`
/// names a function by.
pub fn index(rows: &[Row]) -> BTreeMap<(String, String, String, String), &Row> {
    rows.iter()
        .map(|r| {
            (
                (
                    crate::rows::build_name(&r.key.arch, &r.key.compiler, &r.key.config),
                    r.key.project.clone(),
                    r.key.binary.clone(),
                    r.key.function.clone(),
                ),
                r,
            )
        })
        .collect()
}

pub fn key_of(f: &FunctionDelta) -> (String, String, String, String) {
    (
        f.build.clone(),
        f.project.clone(),
        f.binary.clone(),
        f.function.clone(),
    )
}

/// The serde name of a plain enum (`scored`, `pass`, ...).
fn word<T: Serialize>(t: &T) -> String {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_default()
}

fn ged_cell(g: Option<&GedScore>) -> String {
    match g {
        None => "–".into(),
        Some(g) if g.exact => n2(g.value),
        Some(g) => {
            let l = lower_of(g);
            if l > 0.0 {
                format!("{}..{} ≈", n2(l), n2(g.value))
            } else {
                format!("≤ {}", n2(g.value))
            }
        }
    }
}

fn short(h: Option<&str>) -> String {
    h.map_or("not recorded".into(), |h| h.chars().take(12).collect())
}

fn pct(x: f64) -> String {
    format!("{:.1}%", 100.0 * x)
}

/// What the verdict of a metric says, as (class, glyph word).
fn verdict(v: V) -> (&'static str, &'static str) {
    match v {
        V::Regressed => ("bad", "✕ worse"),
        V::Improved => ("good", "✓ better"),
        V::Uncertain => ("warn", "? unproven"),
        V::Unmeasured => ("flat", "– not measured"),
        V::Unchanged => ("flat", "= same"),
    }
}

struct Line {
    label: &'static str,
    /// the metric key of `metric-delta.json` whose verdict this line shows
    key: Option<String>,
    /// a verdict decided by the two values themselves (a status pair), by the
    /// same function the delta uses
    fixed: Option<V>,
    base: String,
    head: String,
}

fn line(label: &'static str, key: Option<&str>, base: String, head: String) -> Line {
    Line {
        label,
        key: key.map(str::to_string),
        fixed: None,
        base,
        head,
    }
}

fn change_cell(f: &FunctionDelta, l: &Line) -> String {
    if let Some(v) = l.fixed {
        let (c, w) = verdict(v);
        return format!("<span class=\"chip {c}\">{w}</span>");
    }
    match &l.key {
        Some(k) => {
            let (c, w) = verdict(f.metrics.get(k).copied().unwrap_or(V::Unchanged));
            format!("<span class=\"chip {c}\">{w}</span>")
        }
        None if l.base == l.head => "<span class=flat>= same</span>".into(),
        None => "<span class=flat>changed</span>".into(),
    }
}

fn outcome(r: &Row) -> String {
    match &r.failure {
        Some(why) => format!("{} ({})", word(&r.outcome), esc(&why.replace('_', " "))),
        None => word(&r.outcome),
    }
}

/// "+3 nodes · -1 edges" (output minus source), "same size", or a dash.
fn gap(g: Option<&GedScore>) -> String {
    match g.map(crate::cfg_breakdown::decompose) {
        Some(Ok(p)) if p.node_gap == 0 && p.edge_gap == 0 => "same size".into(),
        Some(Ok(p)) => format!("{:+} nodes · {:+} edges", p.node_gap, p.edge_gap),
        _ => "–".into(),
    }
}

/// The edits the size gap does not explain: a relabelled block or a rewired
/// edge. An upper bound when the GED is not exact.
fn beyond(g: Option<&GedScore>) -> String {
    match g.map(crate::cfg_breakdown::decompose) {
        Some(Ok(p)) if p.exact => n2(p.beyond()),
        Some(Ok(p)) => format!("≤ {}", n2(p.beyond())),
        _ => "–".into(),
    }
}

fn lines(b: &Row, h: &Row) -> Vec<(&'static str, Vec<Line>)> {
    let mut g: Vec<(&'static str, Vec<Line>)> = Vec::new();

    g.push((
        "Outcome",
        vec![
            line("outcome", None, outcome(b), outcome(h)),
            line(
                "output text",
                None,
                short(b.code_sha256.as_deref()),
                short(h.code_sha256.as_deref()),
            ),
        ],
    ));

    let size = |r: &Row| {
        r.ged
            .as_ref()
            .and_then(|g| g.output_nodes.zip(g.output_edges))
            .map_or("–".to_string(), |(n, e)| format!("{n} nodes · {e} edges"))
    };
    g.push((
        "Control-flow graph",
        vec![
            line(
                "GED",
                Some("ged"),
                ged_cell(b.ged.as_ref()),
                ged_cell(h.ged.as_ref()),
            ),
            line("output graph", None, size(b), size(h)),
            line("size gap", None, gap(b.ged.as_ref()), gap(h.ged.as_ref())),
            line(
                "beyond the size gap",
                None,
                beyond(b.ged.as_ref()),
                beyond(h.ged.as_ref()),
            ),
        ],
    ));
    let jsize = |r: &Row| {
        r.joern_ged
            .as_ref()
            .and_then(|g| g.output_nodes.zip(g.output_edges))
            .map_or("–".to_string(), |(n, e)| format!("{n} nodes · {e} edges"))
    };
    g.push((
        "Joern graph",
        vec![
            line(
                "GED",
                Some("joern_ged"),
                ged_cell(b.joern_ged.as_ref()),
                ged_cell(h.joern_ged.as_ref()),
            ),
            line("output graph", None, jsize(b), jsize(h)),
            line(
                "size gap",
                None,
                gap(b.joern_ged.as_ref()),
                gap(h.joern_ged.as_ref()),
            ),
            line(
                "beyond the size gap",
                None,
                beyond(b.joern_ged.as_ref()),
                beyond(h.joern_ged.as_ref()),
            ),
        ],
    ));

    let (sb, sh) = (b.status(), h.status());
    // a status pair is judged by the delta's own rule, whether or not the delta
    // lists the status among the function's metrics
    let st =
        |l: &'static str, _k: &str, x: crate::rows::MetricStatus, y: crate::rows::MetricStatus| {
            let mut ln = line(l, None, word(&x), word(&y));
            ln.fixed = Some(crate::metric_delta::status_verdict(x, y));
            ln
        };
    g.push((
        "Row statuses",
        vec![
            st("ged = 0", "ged", sb.ged, sh.ged),
            st("joern ged = 0", "joern_ged", sb.joern_ged, sh.joern_ged),
            st("types perfect", "types", sb.types, sh.types),
            st(
                "recompiles exactly",
                "recompile",
                sb.recompile,
                sh.recompile,
            ),
            st("strict ged = 0", "strict", sb.strict, sh.strict),
        ],
    ));

    let ty = |r: &Row, f: fn(&crate::types::TypeScore) -> String| {
        r.types.as_ref().map_or("–".to_string(), f)
    };
    let ret = |t: &crate::types::TypeScore| {
        if !t.return_truth {
            "n/a".to_string()
        } else if !t.return_reported {
            "not reported".to_string()
        } else if t.return_right {
            "right".to_string()
        } else {
            "wrong".to_string()
        }
    };
    g.push((
        "Types",
        vec![
            line(
                "parameters right",
                Some("types.params_right"),
                ty(b, |t| format!("{}/{}", t.params_right, t.params_truth)),
                ty(h, |t| format!("{}/{}", t.params_right, t.params_truth)),
            ),
            line(
                "locals matched",
                Some("types.locals_matched"),
                ty(b, |t| format!("{}/{}", t.locals_matched, t.locals_truth)),
                ty(h, |t| format!("{}/{}", t.locals_matched, t.locals_truth)),
            ),
            line(
                "return type",
                Some("types.return_right"),
                ty(b, ret),
                ty(h, ret),
            ),
            line(
                "perfect",
                Some("types.perfect"),
                ty(b, |t| if t.perfect { "yes" } else { "no" }.into()),
                ty(h, |t| if t.perfect { "yes" } else { "no" }.into()),
            ),
        ],
    ));

    let rec = |r: &Row, f: fn(&crate::recovery::TextScore) -> crate::recovery::Recovery| {
        r.text.as_ref().map_or("–".to_string(), |t| {
            let x = f(t);
            if x.truth == 0 {
                "nothing in source".to_string()
            } else {
                format!("{}/{} kept", x.matched, x.truth)
            }
        })
    };
    g.push((
        "Recovery of the source's",
        vec![
            line(
                "constants",
                Some("recovery.constants"),
                rec(b, |t| t.constants),
                rec(h, |t| t.constants),
            ),
            line(
                "strings",
                Some("recovery.strings"),
                rec(b, |t| t.strings),
                rec(h, |t| t.strings),
            ),
            line(
                "calls",
                Some("recovery.calls"),
                rec(b, |t| t.calls),
                rec(h, |t| t.calls),
            ),
            line(
                "call arguments",
                Some("recovery.call_args"),
                rec(b, |t| t.call_args),
                rec(h, |t| t.call_args),
            ),
            line(
                "members",
                Some("recovery.members"),
                rec(b, |t| t.members),
                rec(h, |t| t.members),
            ),
        ],
    ));

    let rc = |r: &Row, f: fn(&crate::recompile::RecompileScore) -> String| {
        r.recompile.as_ref().map_or("–".to_string(), f)
    };
    g.push((
        "Recompilation",
        vec![
            line(
                "compiles",
                Some("recompile.compiles"),
                rc(b, |x| if x.compiles { "yes" } else { "no" }.into()),
                rc(h, |x| if x.compiles { "yes" } else { "no" }.into()),
            ),
            line(
                "same instructions",
                Some("recompile.exact"),
                rc(b, |x| if x.exact { "yes" } else { "no" }.into()),
                rc(h, |x| if x.exact { "yes" } else { "no" }.into()),
            ),
            line(
                "similarity",
                Some("recompile.similarity"),
                rc(b, |x| x.similarity.map_or("–".into(), pct)),
                rc(h, |x| x.similarity.map_or("–".into(), pct)),
            ),
        ],
    ));

    let ev = |r: &Row| {
        r.evidence.as_ref().map_or("–".to_string(), |e| {
            format!("{}/{} lines mapped", e.mapped_lines, e.code_lines)
        })
    };
    g.push((
        "Line mappings",
        vec![line("valid evidence", None, ev(b), ev(h))],
    ));
    g
}

/// Groups where neither side has a value on any line (a metric nobody ran).
fn is_empty_group(ls: &[Line]) -> bool {
    ls.iter()
        .all(|l| l.fixed.is_none() && l.base == "–" && l.head == "–")
}

fn table(f: &FunctionDelta, b: &Row, h: &Row) -> String {
    let (groups, empty): (Vec<_>, Vec<_>) = lines(b, h)
        .into_iter()
        .partition(|(_, ls)| !is_empty_group(ls));
    let mut o = String::from(
        "<div class=table-wrap><table class=insp><thead><tr><th></th><th>Base</th><th>Head</th><th>Verdict</th></tr></thead>",
    );
    for (title, ls) in groups {
        let _ = write!(
            o,
            "<tbody><tr><td colspan=4 class=grp>{}</td></tr>",
            esc(title)
        );
        for l in ls {
            let _ = write!(
                o,
                "<tr><td>{}</td><td class=mono>{}</td><td class=mono>{}</td><td>{}</td></tr>",
                esc(l.label),
                l.base,
                l.head,
                change_cell(f, &l)
            );
        }
        o += "</tbody>";
    }
    o += "</table></div>";
    if !empty.is_empty() {
        let _ = write!(
            o,
            "<p class=sub>Not measured on either side: {}.</p>",
            empty
                .iter()
                .map(|(t, _)| esc(&t.to_lowercase()))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    o
}

/// Bars of the graph sizes: the source's (the same on both sides), base's and
/// head's output, scaled together. Direct labels; colour only tells the rows
/// apart.
fn size_bars(title: &str, source: Option<u32>, base: Option<u32>, head: Option<u32>) -> String {
    let vals = [
        ("source", source, "other"),
        ("base", base, "s1"),
        ("head", head, "s2"),
    ];
    if vals.iter().all(|v| v.1.is_none()) {
        return String::new();
    }
    let max = vals.iter().filter_map(|v| v.1).max().unwrap_or(0).max(1) as f64;
    let mut o = format!("<div class=sz><span class=\"h sp\">{}</span>", esc(title));
    for (name, v, col) in vals {
        match v {
            Some(n) => {
                let _ = write!(
                    o,
                    "<span class=sl>{name}</span><span class=st><i class=bar style=\"--w:{:.2};background:var(--{col})\"></i><b>{n}</b></span>",
                    100.0 * n as f64 / max
                );
            }
            None => {
                let _ = write!(
                    o,
                    "<span class=sl>{name}</span><span class=\"st flat\">–</span>"
                );
            }
        }
    }
    o + "</div>"
}

fn sizes(b: &Row, h: &Row) -> String {
    let src = b.source_graph.or(h.source_graph);
    let g = |r: &Row, f: fn(&GedScore) -> Option<u32>| r.ged.as_ref().and_then(f);
    let j = |r: &Row, f: fn(&GedScore) -> Option<u32>| r.joern_ged.as_ref().and_then(f);
    let all = [
        size_bars(
            "CFG nodes",
            src.map(|s| s.nodes),
            g(b, |x| x.output_nodes),
            g(h, |x| x.output_nodes),
        ),
        size_bars(
            "CFG edges",
            src.map(|s| s.edges),
            g(b, |x| x.output_edges),
            g(h, |x| x.output_edges),
        ),
        size_bars(
            "Joern nodes",
            src.and_then(|s| s.joern_nodes),
            j(b, |x| x.output_nodes),
            j(h, |x| x.output_nodes),
        ),
        size_bars(
            "Joern edges",
            src.and_then(|s| s.joern_edges),
            j(b, |x| x.output_edges),
            j(h, |x| x.output_edges),
        ),
    ];
    let shown: String = all.concat();
    if shown.is_empty() {
        "<p class=empty>No graph size was recorded for this function.</p>".to_string()
    } else {
        format!("<div class=grid2>{shown}</div>")
    }
}

/// One function's page. `nav` is the dashboard's navigation (links reach the
/// parent directory), `d` the diff the function belongs to.
pub fn render(f: &FunctionDelta, b: &Row, h: &Row, d: &Diff, nav: &str) -> String {
    let (badge, word_) = match f.verdict {
        V::Regressed => ("fail", "✕ Regressed"),
        V::Uncertain => ("warn", "? Unproven"),
        V::Unmeasured => ("warn", "– Not measured"),
        V::Improved => ("pass", "✓ Improved"),
        V::Unchanged => ("pass", "= Unchanged"),
    };
    let name = b
        .qualified_name
        .as_deref()
        .or(h.qualified_name.as_deref())
        .unwrap_or(&f.function);
    let mut o = String::new();
    let source = b
        .source
        .as_deref()
        .or(h.source.as_deref())
        .map_or(String::new(), |s| format!(" · <code>{}</code>", esc(s)));
    let addr = b
        .address
        .or(h.address)
        .map_or(String::new(), |a| format!(" · <code>{a:#x}</code>"));
    let _ = write!(
        o,
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench function inspector</p>\
         <h1><code>{}</code></h1><p class=sub>{} · {} / {}{source}{addr}<br>{} · {} → {}</p></div>\
         <span class=\"badge {badge}\">{word_}</span></header>",
        esc(name),
        esc(&f.build),
        esc(&f.project),
        esc(&f.binary),
        esc(&d.tool),
        esc(&d.base.label),
        esc(&d.head.label),
    );
    let mut chips = String::new();
    for (k, v) in &f.metrics {
        let (c, w) = verdict(*v);
        let _ = write!(
            chips,
            "<span class=\"chip {c}\">{} {}</span>",
            w.split(' ').next().unwrap_or(""),
            esc(k)
        );
    }
    if f.mixed {
        chips += "<span class=\"chip warn\">mixed</span>";
    }
    let _ = write!(
        o,
        "<section class=card><h2>What moved</h2>{}{}</section>",
        if chips.is_empty() {
            "<p class=empty>No metric of this function moved.</p>".to_string()
        } else {
            format!("<div class=chips>{chips}</div>")
        },
        if f.mixed {
            "<p class=sub style=\"margin-top:10px\">Worse on one metric and better on another. The two are not netted: each line below has its own verdict.</p>"
        } else {
            ""
        }
    );
    let _ = write!(
        o,
        "<section class=card><h2>Graph sizes</h2><p class=sub>Nodes and edges of the source function's graph and of each side's output. \
         The closer an output is to the source's size, the less a GED has to explain.</p>{}</section>",
        sizes(b, h)
    );
    let _ = write!(
        o,
        "<section class=card><h2>Side by side</h2><p class=sub>Every number the two rows carry, in scorer order. \
         The verdict on a line is the one <code>metric-delta.json</code> recorded for it. A GED written <code>l..g ≈</code> is an approximation \
         whose true distance lies between <code>l</code> and <code>g</code>; <code>≤ g</code> is an upper bound.</p>{}</section>",
        table(f, b, h)
    );
    let same = match (&b.code_sha256, &h.code_sha256) {
        (Some(x), Some(y)) => Some(x == y),
        _ => None,
    };
    let _ = write!(
        o,
        "<div class=note>The decompiled text is not part of a row, only its hash. {} \
         To read it, open the run that produced the rows.</div>",
        match same {
            Some(true) => "The output is <b>byte-identical</b> on both sides.",
            Some(false) => "The output <b>changed</b> between base and head.",
            None => "One side has no output text.",
        }
    );
    o += &format!(
        "<p class=sub><a href=\"../functions.html\">← all functions</a></p><footer>Scorer <code>{}</code>. A sample result, not published.</footer>",
        esc(&d.scorer)
    );
    with_nav(&page(&format!("{name} · inspector"), "en", &o), nav)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fd(f: &str) -> FunctionDelta {
        FunctionDelta {
            build: "gcc-O2".into(),
            project: "p".into(),
            binary: "b".into(),
            function: f.into(),
            output_changed: Some(true),
            verdict: V::Regressed,
            mixed: false,
            metrics: BTreeMap::new(),
        }
    }

    #[test]
    fn a_slug_is_stable_short_and_safe() {
        let a = slug(&fd("f"));
        assert_eq!(a, slug(&fd("f")));
        assert_ne!(a, slug(&fd("g")));
        assert!(a.len() == 14 && a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'));
        // a name with odd characters does not reach the file name
        assert!(!slug(&fd("../x<y>")).contains(['/', '<', '.']));
    }

    #[test]
    fn a_ged_says_whether_it_is_exact() {
        let g = |value: f64, exact: bool, lower: Option<f64>| GedScore {
            value,
            exact,
            lower_bound: lower,
            ..Default::default()
        };
        assert_eq!(ged_cell(Some(&g(4.0, true, None))), "4");
        assert_eq!(ged_cell(Some(&g(9.0, false, Some(3.0)))), "3..9 ≈");
        assert_eq!(ged_cell(Some(&g(9.0, false, None))), "≤ 9");
        assert_eq!(ged_cell(None), "–");
    }

    #[test]
    fn size_bars_share_one_scale_and_are_labelled() {
        let h = size_bars("CFG nodes", Some(10), Some(5), None);
        assert!(h.contains("--w:100.00") && h.contains("--w:50.00"), "{h}");
        assert!(h.contains(">source<") && h.contains(">base<") && h.contains(">head<"));
        // a side with no graph is a dash, not a zero-width bar
        assert!(h.contains("st flat\">–"));
    }
}
