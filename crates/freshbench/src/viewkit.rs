//! The page kit of FreshBench's developer views (`diff_view`, `history`): one
//! stylesheet, one page shell, and the small SVG helpers both share.
//!
//! The views are self-contained HTML (no script, no external font, no request),
//! so a CI artifact opens offline and a strict content-security policy cannot
//! break it. The palette is the data-viz reference palette: eight categorical
//! slots in a fixed order, stepped for the light and the dark surface (the
//! surface follows the viewer's colour scheme). Colour never carries a meaning
//! alone: every status has a glyph and a word, every series a direct label.
//!
//! NON_SCORING: presentation only, nothing here reads or writes a row.

use std::fmt::Write as _;

pub use crate::report::esc;

/// The stylesheet, written against roles (`--s1`.. series, `--good`, `--bad`).
pub const CSS: &str = r#"
:root{color-scheme:light dark;--bg:#f6f6f8;--surface:#fff;--raised:#f1f1f5;--fg:#191919;--mute:#5f5f6b;--line:#dcdce4;--grid:#e8e8ee;
--s1:#257de0;--s2:#f47230;--s3:#00b894;--s4:#f2a600;--s5:#ee7fac;--s6:#008a17;--s7:#6a4ce2;--s8:#ec4647;--other:#8a8a96;
--good:#0b7a2a;--bad:#c4262a;--warn:#9a6700;--neutral:#8a8a96;--good-bg:#e3f5e8;--bad-bg:#fde8e8;--warn-bg:#fff3d6;
--mono:ui-monospace,SFMono-Regular,Menlo,Consolas,"Liberation Mono",monospace;
--sans:system-ui,-apple-system,"Segoe UI","Apple SD Gothic Neo","Noto Sans CJK KR",Roboto,sans-serif}
@media(prefers-color-scheme:dark){:root{--bg:#0f0f17;--surface:#191922;--raised:#22222e;--fg:#efeff5;--mute:#a3a3b3;--line:#303042;--grid:#26263a;
--s1:#338ced;--s2:#e76624;--s3:#00a888;--s4:#d28e05;--s5:#e24d8b;--s6:#0aac23;--s7:#9887ef;--s8:#eb6263;--other:#8a8a9a;
--good:#4cd37a;--bad:#ff7b7e;--warn:#e8b339;--good-bg:#12301d;--bad-bg:#3a1618;--warn-bg:#3a2e10}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--fg);font:15px/1.6 var(--sans);-webkit-font-smoothing:antialiased}
main{max-width:1180px;margin:0 auto;padding:28px 24px 56px}
header.top{display:flex;flex-wrap:wrap;gap:12px 20px;align-items:flex-end;justify-content:space-between;margin-bottom:20px}
h1{font-size:1.7rem;line-height:1.2;margin:0 0 6px;letter-spacing:-.02em}
h2{font-size:1.1rem;margin:0 0 4px}
.eyebrow{font:600 12px var(--mono);letter-spacing:.1em;text-transform:uppercase;color:var(--mute);margin:0 0 6px}
.sub{color:var(--mute);margin:0;max-width:78ch}
.badge{display:inline-flex;align-items:center;gap:7px;border-radius:999px;padding:6px 14px;font-weight:700;font-size:14px;border:1.5px solid currentColor}
.badge.pass{color:var(--good);background:var(--good-bg)}.badge.fail{color:var(--bad);background:var(--bad-bg)}.badge.warn{color:var(--warn);background:var(--warn-bg)}
.sample{display:inline-block;font:600 12px var(--mono);color:var(--warn);background:var(--warn-bg);border-radius:6px;padding:3px 9px;margin-right:8px}
.kpis{display:grid;grid-template-columns:repeat(auto-fit,minmax(160px,1fr));gap:12px;margin:0 0 18px}
.kpi{background:var(--surface);border:1px solid var(--line);border-radius:12px;padding:14px 16px;min-width:0}
.kpi .k{font-size:13px;color:var(--mute);margin:0}
.kpi .v{font:600 1.9rem/1.15 var(--mono);letter-spacing:-.03em;margin:4px 0 2px;overflow-wrap:anywhere}
.kpi .d{font-size:13px;margin:0;font-weight:600}
.kpi .n{font-size:12px;color:var(--mute);margin:2px 0 0}
.good{color:var(--good)}.bad{color:var(--bad)}.warn{color:var(--warn)}.flat{color:var(--mute)}
.card{background:var(--surface);border:1px solid var(--line);border-radius:12px;padding:18px 20px;margin:0 0 16px}
.card>p.sub{margin:2px 0 14px}
.grid2{display:grid;grid-template-columns:repeat(auto-fit,minmax(420px,1fr));gap:16px}
@media(max-width:560px){.grid2{grid-template-columns:1fr}main{padding:18px 14px 40px}}
svg{display:block;width:100%;height:auto;overflow:visible}
svg text{font-family:var(--sans);fill:var(--fg)}
svg .ax{fill:var(--mute);font-size:12px}
svg .grid{stroke:var(--grid);stroke-width:1}
svg .lbl{paint-order:stroke;stroke:var(--surface);stroke-width:5px;stroke-linejoin:round}
svg .val{font:600 12px var(--mono)}
.legend{display:flex;flex-wrap:wrap;gap:6px 18px;list-style:none;margin:12px 0 0;padding:0;font-size:14px}
.legend li{display:flex;align-items:center;gap:8px}
.legend b{font-family:var(--mono)}
.sw{width:12px;height:12px;border-radius:3px;flex:none;display:inline-block}
.table-wrap{overflow-x:auto;border:1px solid var(--line);border-radius:10px;margin-top:10px}
table{border-collapse:collapse;width:100%;font-size:14px}
th,td{padding:9px 12px;border-bottom:1px solid var(--line);text-align:left;vertical-align:top}
th{background:var(--raised);font-size:12px;letter-spacing:.04em;text-transform:uppercase;color:var(--mute);white-space:nowrap}
td.num,th.num{text-align:right;font-family:var(--mono);white-space:nowrap}
tr:last-child td{border-bottom:0}
td code,.mono{font-family:var(--mono);font-size:.92em;overflow-wrap:anywhere}
.pill{display:inline-block;border-radius:6px;padding:1px 8px;font:600 12px var(--mono);white-space:nowrap}
.pill.bad{background:var(--bad-bg)}.pill.good{background:var(--good-bg)}.pill.warn{background:var(--warn-bg)}
details{margin:10px 0 0}summary{cursor:pointer;font-weight:600;padding:4px 0}
details>summary:focus-visible,a:focus-visible{outline:2px solid var(--s1);outline-offset:3px;border-radius:4px}
.note{border-left:3px solid var(--s1);background:var(--raised);border-radius:0 8px 8px 0;padding:10px 14px;margin:12px 0;font-size:14px}
.empty{color:var(--mute);border:1px dashed var(--line);border-radius:10px;padding:14px 16px}
footer{color:var(--mute);font-size:13px;margin-top:28px;border-top:1px solid var(--line);padding-top:14px}
.scrollhint{display:none;font-size:13px}@media(max-width:560px){.scrollhint{display:block}}
.nav{display:flex;flex-wrap:wrap;gap:4px;margin:0 0 22px;padding:4px;background:var(--surface);border:1px solid var(--line);border-radius:12px;position:sticky;top:8px;z-index:2}
.nav a{padding:7px 14px;border-radius:9px;color:var(--mute);text-decoration:none;font-weight:600;font-size:14px}
.nav a:hover{background:var(--raised);color:var(--fg)}
.nav a[aria-current=page]{background:var(--fg);color:var(--bg)}
.smg{display:grid;grid-template-columns:repeat(auto-fill,minmax(250px,1fr));gap:12px;margin-top:12px}
.sm{border:1px solid var(--line);border-radius:12px;padding:10px 12px;background:var(--surface);min-width:0}
.sm h3{margin:0;font-size:14px}.sm .dir{font-weight:400;color:var(--mute);font-size:12px;white-space:nowrap}
.sm svg{width:100%;height:auto;display:block;margin:6px 0 2px}
.sm .now{margin:0;font:700 20px var(--mono)}.sm .now .flat{font:400 12px var(--sans)}.sm .sub{margin:4px 0 0;font-size:13px}
.sm .ln{fill:none;stroke:var(--s1);stroke-width:2;stroke-linejoin:round;stroke-linecap:round}
.sm .pt{fill:var(--s1);stroke:var(--surface);stroke-width:1.5}.sm .pt.hollow{fill:var(--surface);stroke:var(--s1);stroke-width:2}
.sm .brk{stroke:var(--mute);stroke-width:1.5;stroke-dasharray:4 3}.sm .ax{font-size:11px;fill:var(--mute)}
.hm{table-layout:fixed}.hm th{text-transform:none;letter-spacing:0;font-size:13px;white-space:normal;text-align:center}
.hm th[scope=row]{text-align:left;width:9.5rem;padding-right:10px;font:600 13px var(--sans);color:var(--fg)}
.hm td.c{text-align:center;padding:8px 4px;background:var(--bad-bg);background:color-mix(in srgb,var(--tint,transparent) calc(var(--a,0)*.4%),transparent);border:1px solid var(--line);line-height:1.25}
.hm td.c b{display:block;font:700 14px var(--mono)}.hm td.c small{display:block;color:var(--mute);font-size:11px;margin-top:2px}
.hm td.c.bad{--tint:var(--bad)}.hm td.c.good{--tint:var(--good)}.hm td.c.warn{--tint:var(--warn)}
.hm td.c.none{color:var(--mute);background:transparent}
.hm td.c:not(.bad):not(.good):not(.warn){background:transparent}
.key .sw{border:1px solid var(--line)}.key .sw.bad{background:var(--bad-bg)}.key .sw.good{background:var(--good-bg)}.key .sw.warn{background:var(--warn-bg)}
.dv{display:grid;grid-template-columns:minmax(96px,var(--lw,176px)) 1fr 1fr;align-items:center;row-gap:7px;margin-top:10px}
.dv .h{font-size:12px;font-weight:600;color:var(--mute);padding-bottom:4px}
.dv .h.l{text-align:right;padding-right:8px}.dv .h.r{padding-left:8px}
.dv .dl{font:13px var(--mono);overflow-wrap:anywhere;padding-right:10px}
.dv .side{display:flex;align-items:center;height:24px;min-width:0}
.dv .left{justify-content:flex-end;border-right:2px solid var(--fg)}
.dv .bar{display:block;height:18px;flex:none;border-radius:3px;margin:0 1px;width:calc(var(--w)*1%)}
.dv .bar.bad{background:var(--bad)}.dv .bar.good{background:var(--good)}
.dv .bar.warn{background:repeating-linear-gradient(135deg,var(--warn) 0 4px,transparent 4px 7px);outline:1.5px solid var(--warn);outline-offset:-1.5px}
.dv .num{font:600 12px var(--mono);padding:0 7px;white-space:nowrap}
a{color:var(--s1)}a:visited{color:var(--s7)}
@media(max-width:560px){
.dv{grid-template-columns:1fr 1fr}.dv .dl{grid-column:1/-1;padding-top:8px}.dv .h:first-child{display:none}.dv .bar{width:calc(var(--w)*.55%)}.dv .num{padding:0 4px}
table.fn thead{display:none}table.fn,table.fn tbody{display:block}
table.fn tr{display:block;padding:10px 12px;border-bottom:1px solid var(--line)}
table.fn td{display:block;border:0;padding:1px 0}
table.fn td.where{font-size:13px;color:var(--mute)}
table.fn td.out::before{content:"output ";color:var(--mute)}
table.fn td.moves{padding-top:5px}
.hm th[scope=row]{width:5.6rem;padding:6px 8px 6px 4px}.hm th{font-size:12px;padding:6px 2px}.hm td.c{padding:6px 1px}.hm td.c b{font-size:12px}
table.stk thead{display:none}table.stk,table.stk tbody{display:block}
table.stk tr{display:grid;grid-template-columns:1fr 1fr;gap:2px 10px;padding:8px 12px;border-bottom:1px solid var(--line)}
table.stk td{border:0;padding:1px 0;min-width:0;overflow-wrap:anywhere;text-align:left}
table.stk td:first-child{grid-column:1/-1;font-weight:600}
table.stk td:not(:first-child):not(:empty)::before{content:attr(data-l) " ";color:var(--mute);font:400 12px var(--sans)}
table.stk td:last-child:nth-child(n+4){grid-column:1/-1}
table.insp thead{display:none}table.insp,table.insp tbody{display:block}
table.insp tr{display:grid;grid-template-columns:1fr 1fr;gap:0 10px;padding:8px 12px;border-bottom:1px solid var(--line)}
table.insp td{border:0;padding:1px 0;min-width:0;overflow-wrap:anywhere}
table.insp td:first-child{grid-column:1/-1;font-weight:600}
table.insp td:nth-child(2)::before{content:"base ";color:var(--mute);font-family:var(--sans);font-weight:400}
table.insp td:nth-child(3)::before{content:"head ";color:var(--mute);font-family:var(--sans);font-weight:400}
table.insp td:nth-child(4){grid-column:1/-1;padding-top:3px}
table.insp td.grp{padding:3px 0}}
.stack{display:grid;grid-template-columns:48px 1fr auto;gap:8px 10px;align-items:center;margin-top:8px}
.stack .sl{font:12px var(--mono);color:var(--mute)}
.stack .bar{display:flex;height:22px;border-radius:4px;overflow:hidden;background:var(--raised);min-width:0}
.stack .seg{display:block;height:100%;width:calc(var(--w)*1%);border-right:2px solid var(--surface)}
.stack .seg:last-child{border-right:0}
.stack .tot{font:600 13px var(--mono);white-space:nowrap}
.stack.wide{grid-template-columns:minmax(130px,230px) 1fr auto}
@media(max-width:560px){.stack.wide{grid-template-columns:1fr}.stack.wide .tot{white-space:normal}.stack.wide .sl{margin-top:6px}}
.grp{background:var(--raised);font:600 12px var(--mono);text-transform:uppercase;letter-spacing:.06em;color:var(--mute)}
.sz{display:grid;grid-template-columns:64px 1fr;gap:5px 10px;align-items:center}
.sz .h{font-weight:600;font-size:14px}.sz .sp{grid-column:1/-1}
.sz .sl{font:12px var(--mono);color:var(--mute)}
.sz .st{display:flex;align-items:center;gap:8px;min-width:0}
.sz .bar{display:block;height:14px;border-radius:3px;flex:none;width:calc(var(--w)*.8%)}
.sz b{font:600 12px var(--mono)}
.chips{display:flex;flex-wrap:wrap;gap:4px}
.chip{display:inline-block;border-radius:6px;padding:1px 7px;font:600 12px var(--mono);background:var(--raised);white-space:nowrap}
.chip.bad{background:var(--bad-bg);color:var(--bad)}.chip.good{background:var(--good-bg);color:var(--good)}.chip.warn{background:var(--warn-bg);color:var(--warn)}
.matrix td.diag{color:var(--mute)}.matrix td.off{font-weight:700}
.hist svg .line{transition:opacity .15s}
.hscroll{overflow-x:auto;direction:rtl}.hscroll>svg,.hscroll>table{direction:ltr}
.hist svg{min-width:min(var(--w),600px)}
table.snap th:first-child,table.snap td:first-child{position:sticky;left:0;background:var(--surface);box-shadow:1px 0 0 var(--line)}
table.snap th:first-child{background:var(--raised)}
@media(max-width:560px){.hist svg{min-width:var(--w)}}
.hist svg:has(.tool:hover) .tool:not(:hover){opacity:.18}
.tool:hover .line{stroke-width:4.5}
"#;

/// A complete page. `title` is the tab title, `body` is trusted markup built by
/// the views (every outside text in it went through [`esc`]).
pub fn page(title: &str, lang: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
         <meta name=\"robots\" content=\"noindex\">\n<title>{}</title>\n<style>{}</style></head>\n\
         <body><main>\n{}\n</main></body></html>\n",
        esc(lang),
        esc(title),
        CSS,
        body
    )
}

/// Put `nav` at the top of a page made by [`page`] (the views that are also
/// written alone do not carry one).
pub fn with_nav(html: &str, nav: &str) -> String {
    html.replacen("<main>\n", &format!("<main>\n{nav}\n"), 1)
}

/// The CSS variable of a categorical slot: eight in a fixed order, a muted
/// grey after (the ninth series is never a generated hue).
pub fn series_var(i: usize) -> String {
    if i < 8 {
        format!("var(--s{})", i + 1)
    } else {
        "var(--other)".to_string()
    }
}

/// Format a number for a label: no trailing zeros, `-0` never.
pub fn n2(x: f64) -> String {
    let s = format!("{x:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s
    }
}

/// Fixed two decimals, for table columns that must line up.
pub fn f2(x: f64) -> String {
    let s = format!("{x:.2}");
    if s == "-0.00" {
        "0.00".to_string()
    } else {
        s
    }
}

/// A "nice" axis from 0 to at least `max`: (top, step), four to six steps of
/// 1, 2, 2.5 or 5 times a power of ten, so the ticks read 0, 20, 40 and never
/// 0, 16.5, 33.
pub fn nice_axis(max: f64) -> (f64, f64) {
    if !max.is_finite() || max <= 0.0 {
        return (1.0, 0.25);
    }
    let raw = max / 5.0;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .iter()
        .map(|m| m * mag)
        .find(|s| *s >= raw)
        .unwrap_or(10.0 * mag);
    ((max / step).ceil() * step, step)
}

/// A signed change with its direction in words and a glyph, so it reads
/// without colour. `lower_is_better`: a drop is good.
pub fn change(from: f64, to: f64, lower_is_better: bool) -> (String, &'static str) {
    let d = to - from;
    if d == 0.0 {
        return ("= no change".to_string(), "flat");
    }
    let better = (d < 0.0) == lower_is_better;
    let pct = if from != 0.0 {
        format!(" ({:+.1}%)", 100.0 * d / from.abs())
    } else {
        String::new()
    };
    let mut s = String::new();
    let _ = write!(
        s,
        "{} {}{} {}",
        if d < 0.0 { "▼" } else { "▲" },
        if d > 0.0 { "+" } else { "" },
        n2(d),
        pct
    );
    let _ = write!(s, " {}", if better { "better" } else { "worse" });
    (s.replace("  ", " "), if better { "good" } else { "bad" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_changes_read_without_colour() {
        assert_eq!(n2(4.0), "4");
        assert_eq!(n2(4.8249), "4.82");
        assert_eq!(n2(-0.0), "0");
        let (t, c) = change(10.0, 8.75, true);
        assert_eq!((t.as_str(), c), ("▼ -1.25 (-12.5%) better", "good"));
        let (t, c) = change(2.0, 3.0, true);
        assert!(t.contains("worse") && t.starts_with('▲'), "{t}");
        assert_eq!(c, "bad");
        assert_eq!(change(1.0, 1.0, true).1, "flat");
        // zero base: no percentage, no division
        assert!(!change(0.0, 2.0, true).0.contains('%'));
    }

    #[test]
    fn axes_use_round_ticks() {
        assert_eq!(nice_axis(66.0), (80.0, 20.0));
        assert_eq!(nice_axis(9.4), (10.0, 2.0));
        assert_eq!(nice_axis(0.0), (1.0, 0.25));
        assert_eq!(nice_axis(f64::NAN), (1.0, 0.25));
        let (top, step) = nice_axis(1234.0);
        assert!(top >= 1234.0 && (top / step).round() <= 6.0, "{top} {step}");
        assert_eq!(f2(-0.0), "0.00");
        assert_eq!(f2(4.0), "4.00");
    }

    #[test]
    fn the_ninth_series_is_never_a_new_hue() {
        assert_eq!(series_var(0), "var(--s1)");
        assert_eq!(series_var(7), "var(--s8)");
        assert_eq!(series_var(8), "var(--other)");
        let p = page("a<b", "en", "<p>x</p>");
        assert!(p.contains("<title>a&lt;b</title>") && p.contains("<p>x</p>"));
        assert!(!p.contains("<script") && !p.contains("http"));
    }
}
