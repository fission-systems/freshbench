//! Version history of a sample ranking (`freshbench history add | render`):
//! how the tools rank from one version to the next.
//!
//! A *snapshot* is one `results.json` written by `sample site`: the tools run on
//! the sample in that run, each with the version it was built from, the rank
//! the page published and its mean GED. `history add` appends a snapshot to a
//! history file; `history render` draws the ranks as one chart (a rank line per
//! tool across the snapshots, so an overtaking is a crossing) and the mean GED
//! as a second, with a table of the same numbers.
//!
//! What it never does:
//!
//! - **It computes no rank.** A rank is the one the snapshot's page published
//!   (`distance_ranks`, the leaderboard's rule); a tool that page did not rank
//!   (a rescored one) is not in the history.
//! - **It never compares a value across scorers.** Two snapshots of different
//!   scorers (or sample rules) have comparable ranks within each, not values
//!   between them: the chart marks the change and the mean-GED lines break there.
//! - **It is a sample result.** The output directory carries the sample marker,
//!   so the publication gate and the official `report` refuse it like any other
//!   sample output; nothing of it enters the leaderboard.
//!
//! NON_SCORING: reads result files, writes a view.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::viewkit::{change, esc, f2, n2, nice_axis, page, series_var};

pub const FORMAT: &str = "freshbench-history/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub tool: String,
    /// the tool's version string as the run recorded it
    pub version: String,
    /// the rank the snapshot's page published (1 = lowest mean GED)
    pub rank: usize,
    /// the rank's 95% interval overlaps a neighbour's: not a proven order
    #[serde(default)]
    pub rank_overlaps: bool,
    pub mean_ged: Option<f64>,
    pub perfect_rate: Option<f64>,
    pub rows: u64,
    pub scored: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// what the x axis shows (a release, a date, a run name); unique
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    pub scorer: String,
    /// rows of the sample run
    pub rows: u64,
    /// rows missing from the run's tools (0: the page is complete)
    pub left_out_rows: u64,
    pub tools: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub format: String,
    /// always true: built from sample results, never published
    pub sample: bool,
    /// what is ranked
    pub metric: String,
    pub snapshots: Vec<Snapshot>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            format: FORMAT.to_string(),
            sample: true,
            metric: "mean GED over the rows each tool scored (lower is better)".to_string(),
            snapshots: Vec::new(),
        }
    }
}

pub fn read(path: &Path) -> Result<History> {
    let h: History = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("{}: not a history file", path.display()))?;
    ensure!(
        h.format == FORMAT,
        "{}: format {} is not {FORMAT}",
        path.display(),
        h.format
    );
    Ok(h)
}

fn str_of<'a>(v: &'a serde_json::Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(|x| x.as_str())
}

/// A number a sample page writes either bare or as the interval it prints
/// (`{"est": .., "lo": .., "hi": ..}`: the real `mean_ged` and `perfect_rate`).
/// Only the estimate is kept, which is the value the page shows.
fn number(v: Option<&serde_json::Value>) -> Option<f64> {
    let v = v?;
    v.as_f64().or_else(|| v.get("est").and_then(|x| x.as_f64()))
}

/// The snapshot a sample `results.json` holds. Refuses what is not a sample
/// result (the official `results.json` has another meaning) and a tool list
/// without a published rank.
pub fn snapshot_of(
    results: &serde_json::Value,
    label: &str,
    date: Option<&str>,
) -> Result<Snapshot> {
    ensure!(!label.trim().is_empty(), "a snapshot needs a label");
    ensure!(
        results.get("sample") == Some(&serde_json::Value::Bool(true)),
        "not a sample results.json (no `\"sample\": true`): the history is built from sample runs only"
    );
    let scorer = str_of(results, "scorer").context("results.json has no `scorer`")?;
    let mut tools = Vec::new();
    for t in results
        .get("tools")
        .and_then(|t| t.as_array())
        .context("results.json has no `tools`")?
    {
        // a rescored tool answered other requests: it has no rank on the page
        let Some(rank) = t.get("rank").and_then(|r| r.as_u64()) else {
            continue;
        };
        let name = str_of(t, "tool").context("a tool without a name")?;
        tools.push(Entry {
            tool: name.to_string(),
            version: str_of(t, "version").unwrap_or_default().to_string(),
            rank: rank as usize,
            rank_overlaps: t
                .get("rank_overlaps")
                .and_then(|b| b.as_bool())
                .unwrap_or(false),
            mean_ged: number(t.get("mean_ged")),
            perfect_rate: number(t.get("perfect_rate")),
            rows: t.get("rows").and_then(|x| x.as_u64()).unwrap_or(0),
            scored: t.get("scored").and_then(|x| x.as_u64()).unwrap_or(0),
        });
    }
    ensure!(!tools.is_empty(), "results.json ranks no tool");
    tools.sort_by(|a, b| (a.rank, &a.tool).cmp(&(b.rank, &b.tool)));
    Ok(Snapshot {
        label: label.trim().to_string(),
        date: date.map(|d| d.trim().to_string()).filter(|d| !d.is_empty()),
        scorer: scorer.to_string(),
        rows: results.get("rows").and_then(|x| x.as_u64()).unwrap_or(0),
        left_out_rows: results
            .get("left_out_rows")
            .and_then(|x| x.as_u64())
            .unwrap_or(0),
        tools,
    })
}

/// Append a snapshot. A label is used once; one tool is in a snapshot once.
pub fn add(h: &mut History, s: Snapshot) -> Result<()> {
    if h.snapshots.iter().any(|x| x.label == s.label) {
        bail!("the history already has a snapshot labelled {}", s.label);
    }
    let mut seen = BTreeMap::new();
    for e in &s.tools {
        ensure!(
            seen.insert(&e.tool, ()).is_none(),
            "{} is twice in the snapshot",
            e.tool
        );
    }
    h.snapshots.push(s);
    Ok(())
}

pub fn write_history(h: &History, path: &Path) -> Result<()> {
    if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, serde_json::to_vec_pretty(h)?)
        .with_context(|| format!("write {}", path.display()))
}

/// The tools in the order of their first appearance (then their rank there):
/// the order that assigns a colour, so a tool keeps its colour when a snapshot
/// is added.
fn tool_order(h: &History) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    for s in &h.snapshots {
        for e in &s.tools {
            if !order.contains(&e.tool) {
                order.push(e.tool.clone());
            }
        }
    }
    order
}

/// A tool's place in a snapshot, 0-based and unique (ties by name).
fn place(s: &Snapshot, tool: &str) -> Option<usize> {
    s.tools.iter().position(|e| e.tool == tool)
}

fn entry<'a>(s: &'a Snapshot, tool: &str) -> Option<&'a Entry> {
    s.tools.iter().find(|e| e.tool == tool)
}

fn clip(s: &str, n: usize) -> String {
    let mut o: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        o.push('…');
    }
    o
}

struct Geometry {
    left: f64,
    right: f64,
    dx: f64,
    top: f64,
}

impl Geometry {
    fn x(&self, i: usize) -> f64 {
        self.left + self.dx * i as f64
    }
    fn width(&self, n: usize) -> f64 {
        self.left + self.dx * n.saturating_sub(1) as f64 + self.right
    }
}

/// Spread end labels so two never overlap: ascending by y, at least `gap`
/// apart, pushed down. Returns the y of each input, in the input order.
fn spread(ys: &[f64], gap: f64) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..ys.len()).collect();
    idx.sort_by(|a, b| ys[*a].total_cmp(&ys[*b]));
    let mut out = ys.to_vec();
    let mut last = f64::NEG_INFINITY;
    for i in idx {
        out[i] = ys[i].max(last + gap);
        last = out[i];
    }
    out
}

/// Where the scorer differs from the previous snapshot's: the boundaries
/// between snapshots across which a value is not comparable.
fn scorer_breaks(h: &History) -> Vec<usize> {
    (1..h.snapshots.len())
        .filter(|i| h.snapshots[*i].scorer != h.snapshots[*i - 1].scorer)
        .collect()
}

fn x_axis(s: &mut String, h: &History, g: &Geometry, y: f64) {
    for (i, sn) in h.snapshots.iter().enumerate() {
        let x = g.x(i);
        let _ = write!(
            s,
            "<text class=ax x=\"{x:.1}\" y=\"{:.1}\" text-anchor=middle font-weight=600>{}</text>",
            y,
            esc(&clip(&sn.label, 14))
        );
        if let Some(d) = &sn.date {
            let _ = write!(
                s,
                "<text class=ax x=\"{x:.1}\" y=\"{:.1}\" text-anchor=middle>{}</text>",
                y + 15.0,
                esc(&clip(d, 12))
            );
        }
        if sn.left_out_rows > 0 {
            let _ = write!(
                s,
                "<text class=ax x=\"{x:.1}\" y=\"{:.1}\" text-anchor=middle>partial</text>",
                y + 30.0
            );
        }
    }
}

fn breaks(s: &mut String, h: &History, g: &Geometry, y0: f64, y1: f64) {
    for i in scorer_breaks(h) {
        let x = (g.x(i - 1) + g.x(i)) / 2.0;
        let _ = write!(
            s,
            "<line x1=\"{x:.1}\" x2=\"{x:.1}\" y1=\"{y0:.1}\" y2=\"{y1:.1}\" stroke=\"var(--mute)\" stroke-width=\"1.5\" stroke-dasharray=\"5 4\"/>\
             <text class=ax x=\"{x:.1}\" y=\"{:.1}\" text-anchor=middle>scorer changed</text>",
            y0 - 8.0
        );
    }
}

/// Rank by version: one line per tool, rank 1 on top.
fn rank_chart(h: &History, order: &[String]) -> String {
    let n = h.snapshots.len();
    let k = h.snapshots.iter().map(|s| s.tools.len()).max().unwrap_or(1);
    let g = Geometry {
        left: 70.0,
        right: 230.0,
        dx: 120.0,
        top: 48.0,
    };
    let row = 46.0;
    let vw = g.width(n.max(2));
    let plot_bottom = g.top + row * (k.saturating_sub(1)) as f64;
    let vh = plot_bottom + 74.0;
    let mut s = format!(
        "<svg viewBox=\"0 0 {vw:.0} {vh:.0}\" style=\"--w:{vw:.0}px\" role=img aria-label=\"Rank of each tool by version, rank 1 on top\">"
    );
    for r in 0..k {
        let y = g.top + row * r as f64;
        let _ = write!(
            s,
            "<line class=grid x1=\"{:.1}\" x2=\"{:.1}\" y1=\"{y:.1}\" y2=\"{y:.1}\"/>\
             <text class=ax x=\"{:.1}\" y=\"{:.1}\" text-anchor=end>#{}</text>",
            g.left - 24.0,
            g.x(n.saturating_sub(1)) + 20.0,
            g.left - 34.0,
            y + 4.0,
            r + 1
        );
    }
    breaks(&mut s, h, &g, g.top - 14.0, plot_bottom + 14.0);
    for (ci, tool) in order.iter().enumerate() {
        let color = series_var(ci);
        let _ = write!(s, "<g class=tool><title>{}</title>", esc(tool));
        // a line is broken where the tool has no entry
        let mut run: Vec<(f64, f64)> = Vec::new();
        let flush = |s: &mut String, run: &mut Vec<(f64, f64)>| {
            if run.len() > 1 {
                let pts: Vec<String> = run.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
                let _ = write!(
                    s,
                    "<polyline class=line fill=none stroke=\"{color}\" stroke-width=\"3\" stroke-linejoin=round stroke-linecap=round points=\"{}\"/>",
                    pts.join(" ")
                );
            }
            run.clear();
        };
        let mut last = None;
        for (i, sn) in h.snapshots.iter().enumerate() {
            match place(sn, tool) {
                Some(p) => {
                    let (x, y) = (g.x(i), g.top + row * p as f64);
                    run.push((x, y));
                    last = Some((i, x, y));
                }
                None => flush(&mut s, &mut run),
            }
        }
        flush(&mut s, &mut run);
        for (i, sn) in h.snapshots.iter().enumerate() {
            let (Some(p), Some(e)) = (place(sn, tool), entry(sn, tool)) else {
                continue;
            };
            let (x, y) = (g.x(i), g.top + row * p as f64);
            let tip = format!(
                "{} · {} · #{} · mean GED {}{}",
                tool,
                if e.version.is_empty() {
                    "version not recorded"
                } else {
                    &e.version
                },
                p + 1,
                e.mean_ged.map_or("-".to_string(), n2),
                if e.rank_overlaps {
                    " · order within the 95% interval of a neighbour"
                } else {
                    ""
                }
            );
            // hollow: the order against a neighbour is not proven
            let (fill, sw) = if e.rank_overlaps {
                ("var(--surface)", 3.0)
            } else {
                (color.as_str(), 2.0)
            };
            let stroke = if e.rank_overlaps {
                color.as_str()
            } else {
                "var(--surface)"
            };
            let _ = write!(
                s,
                "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"8.5\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{sw}\"><title>{}</title></circle>",
                esc(&tip)
            );
        }
        if let Some((i, x, y)) = last {
            let e = entry(&h.snapshots[i], tool);
            // the rank rides on the label: the `#n` axis scrolls out of sight on a phone
            let rank = place(&h.snapshots[i], tool).map_or(0, |p| p + 1);
            let _ = write!(
                s,
                "<text class=lbl x=\"{:.1}\" y=\"{:.1}\" font-weight=700 font-size=\"14\">#{rank} {}</text>",
                x + 16.0,
                y + 1.0,
                esc(&clip(tool, 18))
            );
            if let Some(e) = e.filter(|e| !e.version.is_empty()) {
                let _ = write!(
                    s,
                    "<text class=\"ax lbl\" x=\"{:.1}\" y=\"{:.1}\">{}</text>",
                    x + 16.0,
                    y + 15.0,
                    esc(&clip(&e.version, 26))
                );
            }
        }
        s += "</g>";
    }
    x_axis(&mut s, h, &g, plot_bottom + 38.0);
    s += "</svg>";
    s
}

/// Mean GED by version, one axis, broken where the scorer changes.
fn value_chart(h: &History, order: &[String]) -> String {
    let n = h.snapshots.len();
    let g = Geometry {
        left: 70.0,
        right: 200.0,
        dx: 120.0,
        top: 36.0,
    };
    let max = h
        .snapshots
        .iter()
        .flat_map(|s| s.tools.iter().filter_map(|e| e.mean_ged))
        .fold(0.0_f64, f64::max);
    if max <= 0.0 {
        return "<p class=empty>No tool has a mean GED in these snapshots.</p>".to_string();
    }
    let (ph, vh) = (240.0, 240.0 + g.top + 74.0);
    let vw = g.width(n.max(2));
    let (top_v, step) = nice_axis(max);
    let y_of = |v: f64| g.top + ph - ph * v / top_v;
    let mut s = format!(
        "<svg viewBox=\"0 0 {vw:.0} {vh:.0}\" style=\"--w:{vw:.0}px\" role=img aria-label=\"Mean GED of each tool by version, lower is better\">"
    );
    let mut v = 0.0;
    while v <= top_v + step / 2.0 {
        let y = y_of(v);
        let _ = write!(
            s,
            "<line class=grid x1=\"{:.1}\" x2=\"{:.1}\" y1=\"{y:.1}\" y2=\"{y:.1}\"/>\
             <text class=ax x=\"{:.1}\" y=\"{:.1}\" text-anchor=end>{}</text>",
            g.left - 24.0,
            g.x(n.saturating_sub(1)) + 20.0,
            g.left - 34.0,
            y + 4.0,
            n2(v)
        );
        v += step;
    }
    breaks(&mut s, h, &g, g.top - 14.0, g.top + ph + 8.0);
    let broken = scorer_breaks(h);
    let mut ends: Vec<(usize, f64, f64, f64)> = Vec::new(); // (tool index, x, y, value)
    for (ci, tool) in order.iter().enumerate() {
        let color = series_var(ci);
        let _ = write!(s, "<g class=tool><title>{}</title>", esc(tool));
        let mut run: Vec<(f64, f64)> = Vec::new();
        let flush = |s: &mut String, run: &mut Vec<(f64, f64)>| {
            if run.len() > 1 {
                let pts: Vec<String> = run.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
                let _ = write!(
                    s,
                    "<polyline class=line fill=none stroke=\"{color}\" stroke-width=\"2.5\" stroke-linejoin=round stroke-linecap=round points=\"{}\"/>",
                    pts.join(" ")
                );
            }
            run.clear();
        };
        let mut last = None;
        for (i, sn) in h.snapshots.iter().enumerate() {
            if broken.contains(&i) {
                flush(&mut s, &mut run);
            }
            match entry(sn, tool).and_then(|e| e.mean_ged) {
                Some(v) => {
                    let (x, y) = (g.x(i), y_of(v));
                    run.push((x, y));
                    last = Some((x, y, v));
                    let _ = write!(
                        s,
                        "<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"4.5\" fill=\"{color}\" stroke=\"var(--surface)\" stroke-width=\"2\"><title>{}</title></circle>",
                        esc(&format!(
                            "{tool} · {} · mean GED {}",
                            entry(sn, tool).map_or("", |e| e.version.as_str()),
                            n2(v)
                        ))
                    );
                }
                None => flush(&mut s, &mut run),
            }
        }
        flush(&mut s, &mut run);
        s += "</g>";
        if let Some((x, y, v)) = last {
            ends.push((ci, x, y, v));
        }
    }
    let ys = spread(&ends.iter().map(|e| e.2).collect::<Vec<_>>(), 16.0);
    for ((ci, x, _, v), y) in ends.iter().zip(ys) {
        // the value rides on the label: the axis scrolls out of sight on a phone
        let _ = write!(
            s,
            "<text class=lbl x=\"{:.1}\" y=\"{:.1}\" font-size=\"13\" font-weight=600>{} {}</text>",
            x + 14.0,
            y + 4.0,
            esc(&clip(&order[*ci], 16)),
            f2(*v)
        );
    }
    x_axis(&mut s, h, &g, g.top + ph + 36.0);
    s += "</svg>";
    s
}

fn legend(order: &[String]) -> String {
    let mut o = String::from("<ul class=legend>");
    for (i, t) in order.iter().enumerate() {
        let _ = write!(
            o,
            "<li><span class=sw style=\"background:{}\"></span>{}</li>",
            series_var(i),
            esc(t)
        );
    }
    o += "</ul>";
    o
}

/// Who moved between the last two snapshots.
fn latest_moves(h: &History) -> String {
    let n = h.snapshots.len();
    if n < 2 {
        return "<p class=empty>One snapshot so far: the next one shows who moved.</p>".to_string();
    }
    let (a, b) = (&h.snapshots[n - 2], &h.snapshots[n - 1]);
    let same_scorer = a.scorer == b.scorer;
    let mut rows = String::new();
    for e in &b.tools {
        let prev = entry(a, &e.tool);
        let now = place(b, &e.tool).map_or(0, |p| p + 1);
        let (rank_cell, rank_class) = match prev.and(place(a, &e.tool)) {
            Some(p) if p + 1 > now => {
                (format!("▲ {} → {}  up {}", p + 1, now, p + 1 - now), "good")
            }
            Some(p) if p + 1 < now => (
                format!("▼ {} → {}  down {}", p + 1, now, now - (p + 1)),
                "bad",
            ),
            Some(p) => (format!("= {} → {}  same", p + 1, now), "flat"),
            None => (format!("new at {now}"), "flat"),
        };
        let ged_cell = match (prev.and_then(|p| p.mean_ged), e.mean_ged) {
            (Some(x), Some(y)) if same_scorer => {
                let (t, c) = change(x, y, true);
                format!(
                    "<span class={c}>{} <span class=flat>({} → {})</span></span>",
                    esc(&t),
                    n2(x),
                    n2(y)
                )
            }
            (Some(_), Some(y)) => format!("<span class=flat>{} · scorer changed</span>", n2(y)),
            (None, Some(y)) => format!("<span class=flat>{}</span>", f2(y)),
            _ => "-".to_string(),
        };
        let ver = match prev {
            Some(p) if p.version != e.version => format!(
                "{} → {}",
                esc(&clip(&p.version, 24)),
                esc(&clip(&e.version, 24))
            ),
            _ => esc(&clip(&e.version, 34)),
        };
        let _ = write!(
            rows,
            "<tr><td><b>{}</b></td><td class={rank_class} data-l=rank>{}</td><td data-l=\"mean GED\">{}</td><td class=mono data-l=version>{}</td></tr>",
            esc(&e.tool),
            esc(&rank_cell),
            ged_cell,
            ver
        );
    }
    format!(
        "<div class=table-wrap><table class=stk><thead><tr><th>Tool</th><th>Rank</th><th>Mean GED</th><th>Version</th></tr></thead><tbody>{rows}</tbody></table></div>\
         <p class=sub>{} → {}{}</p>",
        esc(&a.label),
        esc(&b.label),
        if same_scorer { "" } else { ": the scorer changed between the two, so ranks are compared but mean GED values are not" }
    )
}

fn table(h: &History, order: &[String]) -> String {
    let mut o = String::from(
        "<div class=\"table-wrap hscroll\"><table class=snap><thead><tr><th>Tool</th>",
    );
    for s in &h.snapshots {
        let _ = write!(o, "<th class=num>{}</th>", esc(&clip(&s.label, 16)));
    }
    o += "</tr></thead><tbody>";
    for t in order {
        let _ = write!(o, "<tr><td><b>{}</b></td>", esc(t));
        for s in &h.snapshots {
            match (place(s, t), entry(s, t)) {
                (Some(p), Some(e)) => {
                    let _ = write!(
                        o,
                        "<td class=num title=\"{}\">#{}{} · {}</td>",
                        esc(&e.version),
                        p + 1,
                        if e.rank_overlaps { "~" } else { "" },
                        e.mean_ged.map_or("-".to_string(), f2)
                    );
                }
                _ => o += "<td class=num>-</td>",
            }
        }
        o += "</tr>";
    }
    o += "</tbody></table></div>";
    o
}

/// The page. `title`: the tab and heading.
pub fn render(h: &History, title: &str) -> String {
    let order = tool_order(h);
    let mut b = String::new();
    let _ = write!(
        b,
        "<header class=top><div><p class=eyebrow><span class=sample>SAMPLE</span>FreshBench version history</p>\
         <h1>{}</h1><p class=sub>How the tools rank from one version to the next, on the pinned sample. \
         Rank 1 is the lowest mean GED. A sample result: it never enters the leaderboard.</p></div></header>",
        esc(title)
    );
    if h.snapshots.is_empty() {
        b += "<p class=empty>The history has no snapshot yet. Add one with <code>freshbench history add</code>.</p>";
        return page(title, "en", &b);
    }
    let partial = h.snapshots.iter().filter(|s| s.left_out_rows > 0).count();
    let breaks = scorer_breaks(h).len();
    let _ = write!(
        b,
        "<div class=kpis>\
         <div class=kpi><p class=k>Snapshots</p><p class=v>{}</p><p class=n>{} → {}</p></div>\
         <div class=kpi><p class=k>Tools</p><p class=v>{}</p><p class=n>ranked at least once</p></div>\
         <div class=kpi><p class=k>Scorer changes</p><p class=v>{}</p><p class=n>values are not comparable across one</p></div>\
         <div class=kpi><p class=k>Partial snapshots</p><p class=v>{}</p><p class=n>with rows left out</p></div></div>",
        h.snapshots.len(),
        esc(&clip(&h.snapshots[0].label, 14)),
        esc(&clip(&h.snapshots[h.snapshots.len() - 1].label, 14)),
        order.len(),
        breaks,
        partial
    );
    let _ = write!(
        b,
        "<section class=\"card hist\"><h2>Rank by version</h2>\
         <p class=sub>One line per tool, one column per snapshot; a crossing is one tool overtaking another. \
         A hollow dot: its order against a neighbour is within the 95% interval, not proven. \
         Hover a tool to isolate its line; hover a dot for its version.</p>\
         <p class=\"sub scrollhint\">Opens at the latest version; swipe right for older ones.</p>\
         <div class=hscroll>{}</div>{}</section>",
        rank_chart(h, &order),
        legend(&order)
    );
    let _ = write!(
        b,
        "<section class=\"card hist\"><h2>Mean GED by version</h2>\
         <p class=sub>Lower is better. One axis; a line breaks where the scorer changed, because a value is only comparable under one scorer.</p>\
         <p class=\"sub scrollhint\">Opens at the latest version; swipe right for older ones.</p>\
         <div class=hscroll>{}</div></section>",
        value_chart(h, &order)
    );
    let _ = write!(
        b,
        "<section class=card><h2>Latest change</h2>{}</section>",
        latest_moves(h)
    );
    let _ = write!(
        b,
        "<section class=card><h2>All snapshots</h2><p class=sub>Rank · mean GED. <code>~</code>: order not proven. \
         Hover a cell for the tool's version.</p>\
         <p class=\"sub scrollhint\">Opens at the latest version; the tool names stay in view.</p>{}</section>",
        table(h, &order)
    );
    let scorers: Vec<String> = {
        let mut v: Vec<String> = Vec::new();
        for s in &h.snapshots {
            if !v.contains(&s.scorer) {
                v.push(s.scorer.clone());
            }
        }
        v
    };
    let _ = write!(
        b,
        "<footer>Metric: {}. Scorer{}: {}. Ranks are the ones each snapshot's sample page published; a tool it did not rank (a rescored one) is not here.</footer>",
        esc(&h.metric),
        if scorers.len() > 1 { "s" } else { "" },
        scorers
            .iter()
            .map(|s| format!("<code>{}</code>", esc(&clip(s, 40))))
            .collect::<Vec<_>>()
            .join(", ")
    );
    page(title, "en", &b)
}

/// Write `history.html` and the sample marker into `out`.
pub fn write(h: &History, title: &str, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out).with_context(|| format!("create {}", out.display()))?;
    std::fs::write(out.join("history.html"), render(h, title))?;
    std::fs::write(out.join("history.json"), serde_json::to_vec_pretty(h)?)?;
    std::fs::write(
        out.join(crate::sample::MARKER),
        serde_json::to_vec_pretty(&serde_json::json!({"sample": true, "history": FORMAT}))?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(scorer: &str, tools: &[(&str, &str, Option<u64>, f64)]) -> serde_json::Value {
        serde_json::json!({
            "sample": true, "scorer": scorer, "rows": 910, "left_out_rows": 0,
            "tools": tools.iter().map(|(t, v, r, g)| serde_json::json!({
                "tool": t, "version": v, "kind": if r.is_some() {"rerun"} else {"rescored"},
                "rank": r, "rank_overlaps": false, "mean_ged": g, "perfect_rate": 0.1,
                "rows": 910, "scored": 900,
            })).collect::<Vec<_>>(),
        })
    }

    fn history() -> History {
        let mut h = History::default();
        for (label, scorer, tools) in [
            (
                "v1",
                "s1",
                vec![
                    ("a", "a 1", Some(1), 3.0),
                    ("b", "b 1", Some(2), 4.0),
                    ("c", "c 1", Some(3), 9.0),
                ],
            ),
            (
                "v2",
                "s1",
                vec![
                    ("a", "a 2", Some(2), 4.5),
                    ("b", "b 1", Some(1), 3.5),
                    ("c", "c 2", Some(3), 8.0),
                    ("d", "d 1", Some(4), 12.0),
                ],
            ),
            (
                "v3",
                "s2",
                vec![
                    ("a", "a 3", Some(1), 2.0),
                    ("b", "b 2", Some(2), 2.5),
                    ("d", "d 1", Some(3), 6.0),
                ],
            ),
        ] {
            add(
                &mut h,
                snapshot_of(&results(scorer, &tools), label, Some("2026-12-01")).unwrap(),
            )
            .unwrap();
        }
        h
    }

    #[test]
    fn a_snapshot_takes_the_published_ranks_and_leaves_rescored_tools_out() {
        let r = results(
            "s",
            &[
                ("z", "z 1", Some(2), 5.0),
                ("a", "a 1", Some(1), 4.0),
                ("r", "r 1", None, 1.0),
            ],
        );
        let s = snapshot_of(&r, " v1 ", None).unwrap();
        assert_eq!(s.label, "v1");
        let names: Vec<_> = s.tools.iter().map(|e| (e.tool.as_str(), e.rank)).collect();
        assert_eq!(
            names,
            [("a", 1), ("z", 2)],
            "the rescored tool has no rank, so no row"
        );
    }

    #[test]
    fn the_mean_ged_of_a_real_page_is_an_interval_and_its_estimate_is_kept() {
        // the shape `sample site` writes: `mean_ged` and `perfect_rate` are `{est, lo, hi}`
        let r = serde_json::json!({
            "sample": true, "scorer": "s", "rows": 904, "left_out_rows": 0,
            "tools": [
                {"tool": "a", "version": "a 1", "kind": "rerun", "rank": 1, "rank_overlaps": true,
                 "mean_ged": {"est": 45.5, "lo": 38.8, "hi": 52.9},
                 "perfect_rate": {"est": 0.25, "lo": 0.2, "hi": 0.3}, "rows": 904, "scored": 796},
                {"tool": "b", "version": "b 1", "kind": "rerun", "rank": 2, "rank_overlaps": false,
                 "mean_ged": 60.0, "rows": 904, "scored": 800},
                {"tool": "c", "version": "c 1", "kind": "rerun", "rank": 3, "rank_overlaps": false,
                 "mean_ged": {"lo": 1.0}, "rows": 904, "scored": 800}
            ]
        });
        let s = snapshot_of(&r, "v1", None).unwrap();
        let ged: Vec<_> = s.tools.iter().map(|e| e.mean_ged).collect();
        assert_eq!(
            ged,
            [Some(45.5), Some(60.0), None],
            "an interval without an estimate is no value"
        );
        assert_eq!(s.tools[0].perfect_rate, Some(0.25));
        // and the chart has lines, not "No tool has a mean GED"
        let mut h = History::default();
        add(&mut h, s).unwrap();
        let html = render(&h, "t");
        assert!(!html.contains("No tool has a mean GED"), "{html}");
        assert!(html.contains("a 45.50"), "{html}");
    }

    #[test]
    fn what_is_not_a_sample_result_or_a_second_use_of_a_label_is_refused() {
        let mut r = results("s", &[("a", "a", Some(1), 1.0)]);
        r["sample"] = serde_json::json!(false);
        assert!(snapshot_of(&r, "x", None)
            .unwrap_err()
            .to_string()
            .contains("sample"));
        r.as_object_mut().unwrap().remove("sample");
        assert!(snapshot_of(&r, "x", None).is_err());
        assert!(
            snapshot_of(&results("s", &[("a", "a", None, 1.0)]), "x", None).is_err(),
            "no ranked tool"
        );
        assert!(snapshot_of(&results("s", &[("a", "a", Some(1), 1.0)]), "  ", None).is_err());
        let mut h = History::default();
        let s = snapshot_of(&results("s", &[("a", "a", Some(1), 1.0)]), "v1", None).unwrap();
        add(&mut h, s.clone()).unwrap();
        assert!(add(&mut h, s).unwrap_err().to_string().contains("already"));
    }

    #[test]
    fn the_page_draws_ranks_values_and_a_table_without_script() {
        let h = history();
        let html = render(&h, "Sample ranking by version");
        assert!(html.contains("Rank by version") && html.contains("Mean GED by version"));
        assert_eq!(html.matches("<svg").count(), 2);
        assert_eq!(html.matches("<svg").count(), html.matches("</svg>").count());
        assert!(!html.contains("<script") && !html.contains("http"));
        // a line per tool in the rank chart; tool d starts at v2 so its line has two points
        assert!(html.matches("<polyline").count() >= 4);
        // the scorer changed between v2 and v3
        assert!(html.contains("scorer changed"), "{html}");
        // the colour of a tool follows its first appearance, never its rank
        assert_eq!(tool_order(&h), ["a", "b", "c", "d"]);
        // the latest change: a is up from 2 to 1, and the values are not compared across scorers
        assert!(html.contains("▲ 2 → 1"), "{html}");
        assert!(html.contains("not comparable"), "{html}");
    }

    #[test]
    fn the_page_reads_on_a_phone_without_the_axes_or_a_wide_table() {
        let h = history();
        let html = render(&h, "t");
        // each chart keeps its own width as a variable, so a phone can draw it at full size
        assert_eq!(html.matches("style=\"--w:").count(), 2, "{html}");
        assert!(!html.contains("style=\"min-width"), "no fixed width inline");
        // both charts open at the latest version, with a hint
        assert_eq!(html.matches("<div class=hscroll>").count(), 2);
        assert!(html.matches("Opens at the latest version").count() >= 3);
        // the axes scroll out of sight, so the end labels carry the rank and the value:
        // tool a ends at #1 with mean GED 2.00 in v3
        assert!(html.contains(">#1 a</text>"), "{html}");
        assert!(html.contains(">a 2.00</text>"), "{html}");
        // the latest change stacks on a phone: every cell names itself
        let latest =
            &html[html.find("<h2>Latest change").unwrap()..html.find("<h2>All snapshots").unwrap()];
        assert!(latest.contains("<table class=stk>"));
        for l in ["data-l=rank", "data-l=\"mean GED\"", "data-l=version"] {
            assert!(latest.contains(l), "{l}");
        }
        // the snapshot table keeps its tool column in view and starts at the latest column
        assert!(html.contains("<div class=\"table-wrap hscroll\"><table class=snap>"));
    }

    #[test]
    fn a_tool_missing_from_a_snapshot_breaks_its_line_and_a_ninth_tool_is_grey() {
        let mut h = History::default();
        let names: Vec<String> = (0..10).map(|i| format!("t{i}")).collect();
        let tools: Vec<(&str, &str, Option<u64>, f64)> = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), "v", Some(i as u64 + 1), i as f64 + 1.0))
            .collect();
        add(
            &mut h,
            snapshot_of(&results("s", &tools), "v1", None).unwrap(),
        )
        .unwrap();
        let mut fewer = tools.clone();
        fewer.remove(3);
        add(
            &mut h,
            snapshot_of(&results("s", &fewer), "v2", None).unwrap(),
        )
        .unwrap();
        add(
            &mut h,
            snapshot_of(&results("s", &tools), "v3", None).unwrap(),
        )
        .unwrap();
        let html = render(&h, "x");
        assert!(html.contains("var(--other)"), "the ninth series is grey");
        assert!(!html.contains("var(--s9)"));
        // t3 is in v1 and v3 only: two single points, no line
        let t3 = html
            .split("<g class=tool><title>t3</title>")
            .nth(1)
            .unwrap();
        let t3 = t3.split("</g>").next().unwrap();
        assert!(!t3.contains("<polyline"), "{t3}");
        assert_eq!(t3.matches("<circle").count(), 2);
    }

    #[test]
    fn end_labels_never_overlap() {
        let ys = spread(&[10.0, 11.0, 12.0, 80.0], 16.0);
        assert_eq!(ys, [10.0, 26.0, 42.0, 80.0]);
        let ys = spread(&[30.0, 10.0], 16.0);
        assert_eq!(ys, [30.0, 10.0]);
        assert!(spread(&[], 16.0).is_empty());
    }

    #[test]
    fn an_empty_or_single_snapshot_history_still_renders() {
        assert!(render(&History::default(), "x").contains("no snapshot yet"));
        let mut h = History::default();
        add(
            &mut h,
            snapshot_of(&results("s", &[("a", "a", Some(1), 1.0)]), "v1", None).unwrap(),
        )
        .unwrap();
        let html = render(&h, "x");
        assert!(html.contains("One snapshot so far"));
    }

    #[test]
    fn the_output_is_marked_as_a_sample_and_the_file_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let h = history();
        let p = d.path().join("h/history.json");
        write_history(&h, &p).unwrap();
        assert_eq!(read(&p).unwrap(), h);
        let out = d.path().join("view");
        write(&h, "t", &out).unwrap();
        assert!(out.join("history.html").is_file());
        assert!(crate::sample::refuse_sample_input(&out).is_err());
        std::fs::write(
            &p,
            br#"{"format":"other/9","sample":true,"metric":"","snapshots":[]}"#,
        )
        .unwrap();
        assert!(read(&p).is_err());
    }
}
