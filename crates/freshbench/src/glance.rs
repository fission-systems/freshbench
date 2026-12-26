//! The site's at-a-glance charts: one small horizontal bar chart per metric,
//! as inline SVG. No script and no colour of its own: bars and text take the
//! theme's colours through their classes, so light and dark both work. The
//! same panel always renders to the same bytes.

/// Which way a metric improves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Better {
    Higher,
    Lower,
}

/// One tool's bar. `label` is the value as the page prints it; a bar without
/// a value is drawn as `n/a`, never as a bar of length zero.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    pub tool: String,
    pub value: Option<f64>,
    /// a 95% interval drawn as a whisker, in the value's unit
    pub interval: Option<(f64, f64)>,
    pub label: String,
}

/// One chart: its bars in the order given, scaled so that `max` fills the bar
/// area. `link` is (href, text) of the table the panel summarises.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub id: String,
    pub title: String,
    pub unit: String,
    pub better: Better,
    pub better_text: String,
    pub na_text: String,
    pub link: Option<(String, String)>,
    pub max: f64,
    pub bars: Vec<Bar>,
    /// the page view the panel belongs to, when the page has views
    pub view: Option<View>,
}

/// A view of a page (`data-basis`): the page's script shows the panels of
/// the chosen one; `hidden` until then, so without the script only the
/// panels of the default view show.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub basis: String,
    pub hidden: bool,
}

/// Width of the drawing, in SVG units.
const WIDTH: f64 = 320.0;
/// Height of one tool's row.
const ROW: f64 = 22.0;
/// Width of the tool-name column; the bar area starts after it.
const NAME: f64 = 96.0;
/// Width of the bar area: a value of `max` fills it.
const AREA: f64 = 160.0;
/// Height of a bar, centred in its row.
const BAR: f64 = 12.0;

/// Where `v` falls in the bar area, from its start: clamped to the area, 0
/// when the scale is empty.
fn scale(v: f64, max: f64) -> f64 {
    if max > 0.0 && v.is_finite() {
        (v / max * AREA).clamp(0.0, AREA)
    } else {
        0.0
    }
}

/// `bars` best first: by value, higher first where higher is better and lower
/// first where lower is; a bar without a value last; ties by tool name, so
/// the order does not depend on the order given.
pub fn best_first(bars: &mut [Bar], better: Better) {
    bars.sort_by(|a, b| {
        let by_value = match (a.value, b.value) {
            (Some(x), Some(y)) => match better {
                Better::Higher => y.total_cmp(&x),
                Better::Lower => x.total_cmp(&y),
            },
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        };
        by_value.then_with(|| a.tool.cmp(&b.tool))
    });
}

/// A panel as a `<figure>` with its caption, the chart and its link.
pub fn panel(p: &Panel) -> String {
    use crate::report::esc;
    use std::fmt::Write as _;
    let arrow = match p.better {
        Better::Higher => "\u{2191}",
        Better::Lower => "\u{2193}",
    };
    // what a screen reader hears: every tool and its value, in order
    let spoken: Vec<String> = p
        .bars
        .iter()
        .map(|b| {
            let v = if b.value.is_some() {
                &b.label
            } else {
                &p.na_text
            };
            format!("{} {}", b.tool, v)
        })
        .collect();
    let view = p
        .view
        .as_ref()
        .map(|v| {
            format!(
                " data-basis={}{}",
                esc(&v.basis),
                if v.hidden { " hidden" } else { "" }
            )
        })
        .unwrap_or_default();
    // a chart without a value is set aside by the stylesheet, not dropped
    let class = if !p.bars.is_empty() && p.bars.iter().all(|b| b.value.is_none()) {
        "\"glance-panel is-empty\""
    } else {
        "glance-panel"
    };
    let mut h = format!(
        "<figure class={class}{view} id=glance-{}><figcaption><b>{}</b> <span class=mute>{} \u{00b7} {arrow} {}</span></figcaption>",
        esc(&p.id),
        esc(&p.title),
        esc(&p.unit),
        esc(&p.better_text),
    );
    let height = ROW * p.bars.len() as f64;
    let _ = write!(
        h,
        "<svg class=glance-svg role=img viewBox=\"0 0 {WIDTH:.1} {height:.1}\" aria-label=\"{}: {}\">",
        esc(&p.title),
        esc(&spoken.join("; "))
    );
    for (i, b) in p.bars.iter().enumerate() {
        let top = ROW * i as f64;
        let mid = top + ROW / 2.0;
        let _ = write!(
            h,
            "<text class=glance-name x=\"{:.1}\" y=\"{mid:.1}\" text-anchor=end dominant-baseline=middle>{}</text>",
            NAME - 4.0,
            esc(&b.tool)
        );
        match b.value {
            Some(v) => {
                let w = scale(v, p.max);
                let _ = write!(
                    h,
                    "<rect class=glance-bar x=\"{NAME:.1}\" y=\"{:.1}\" width=\"{w:.1}\" height=\"{BAR:.1}\"/>",
                    mid - BAR / 2.0
                );
                if let Some((lo, hi)) = b.interval {
                    let _ = write!(
                        h,
                        "<line class=glance-ci x1=\"{:.1}\" x2=\"{:.1}\" y1=\"{mid:.1}\" y2=\"{mid:.1}\"/>",
                        NAME + scale(lo, p.max),
                        NAME + scale(hi, p.max)
                    );
                }
                let _ = write!(
                    h,
                    "<text class=glance-val x=\"{:.1}\" y=\"{mid:.1}\" dominant-baseline=middle>{}</text>",
                    NAME + AREA + 4.0,
                    esc(&b.label)
                );
            }
            None => {
                let _ = write!(
                    h,
                    "<text class=glance-na x=\"{:.1}\" y=\"{mid:.1}\" dominant-baseline=middle>{}</text>",
                    NAME + 4.0,
                    esc(&p.na_text)
                );
            }
        }
    }
    h += "</svg>";
    if let Some((href, text)) = &p.link {
        let _ = write!(h, "<a href=\"{}\">{}</a>", esc(href), esc(text));
    }
    h + "</figure>"
}

/// The grid of panels, or nothing when there is none.
pub fn grid(panels: &[String]) -> String {
    if panels.is_empty() {
        String::new()
    } else {
        format!("<div class=glance>{}</div>", panels.concat())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(tool: &str, value: Option<f64>, interval: Option<(f64, f64)>) -> Bar {
        Bar {
            tool: tool.into(),
            value,
            interval,
            label: value.map(|v| format!("{v:.1}")).unwrap_or_default(),
        }
    }

    fn of(bars: Vec<Bar>, max: f64) -> Panel {
        Panel {
            id: "perfect".into(),
            title: "Perfect".into(),
            unit: "%".into(),
            better: Better::Higher,
            better_text: "higher is better".into(),
            na_text: "n/a".into(),
            link: Some(("#metrics".into(), "see the table".into())),
            max,
            bars,
            view: None,
        }
    }

    fn svg(html: &str) -> &str {
        let at = html.find("<svg").unwrap();
        &html[at..html.find("</svg>").unwrap()]
    }

    /// A chart with no value at all is marked, so the page can set it aside.
    #[test]
    fn a_panel_without_any_value_is_marked_empty() {
        let p = of(vec![bar("a", None, None), bar("b", None, None)], 0.0);
        assert!(panel(&p).starts_with("<figure class=\"glance-panel is-empty\" id=glance-perfect>"));
        let p = of(vec![bar("a", None, None), bar("b", Some(0.0), None)], 1.0);
        assert!(panel(&p).starts_with("<figure class=glance-panel id=glance-perfect>"));
    }

    /// A panel of one of a page's views says which, and one shown only when
    /// that view is chosen starts hidden; a panel of no view has neither.
    #[test]
    fn panel_can_belong_to_a_hidden_view() {
        let mut p = of(vec![bar("a", Some(1.0), None)], 1.0);
        assert!(panel(&p).starts_with("<figure class=glance-panel id=glance-perfect>"));
        p.view = Some(View {
            basis: "common".into(),
            hidden: true,
        });
        assert!(panel(&p)
            .starts_with("<figure class=glance-panel data-basis=common hidden id=glance-perfect>"));
        p.view = Some(View {
            basis: "scored".into(),
            hidden: false,
        });
        assert!(panel(&p)
            .starts_with("<figure class=glance-panel data-basis=scored id=glance-perfect>"));
    }

    #[test]
    fn best_first_follows_the_metric_direction_and_puts_no_value_last() {
        let mut v = vec![
            bar("n", None, None),
            bar("b", Some(1.0), None),
            bar("c", Some(3.0), None),
            bar("a", Some(1.0), None),
        ];
        best_first(&mut v, Better::Higher);
        let names = |v: &[Bar]| v.iter().map(|b| b.tool.clone()).collect::<Vec<_>>();
        assert_eq!(names(&v), ["c", "a", "b", "n"]);
        best_first(&mut v, Better::Lower);
        assert_eq!(names(&v), ["a", "b", "c", "n"]);
    }

    #[test]
    fn panel_keeps_the_given_order() {
        let h = panel(&of(
            vec![bar("b", Some(1.0), None), bar("a", Some(2.0), None)],
            2.0,
        ));
        let s = svg(&h);
        assert!(s.find(">b<").unwrap() < s.find(">a<").unwrap());
    }

    #[test]
    fn panel_draws_na_without_a_bar() {
        let h = panel(&of(
            vec![
                bar("a", Some(1.0), None),
                bar("b", None, None),
                bar("c", Some(0.0), None),
            ],
            1.0,
        ));
        let s = svg(&h);
        assert!(s.contains("class=glance-na") && s.contains(">n/a<"));
        assert_eq!(s.matches("class=glance-bar").count(), 2);
    }

    #[test]
    fn panel_draws_whiskers_only_with_an_interval() {
        let h = panel(&of(
            vec![
                bar("a", Some(0.5), Some((0.4, 0.6))),
                bar("b", Some(0.5), None),
            ],
            1.0,
        ));
        assert_eq!(svg(&h).matches("class=glance-ci").count(), 1);
    }

    #[test]
    fn panel_scales_to_max() {
        let w = |v: f64, max: f64| panel(&of(vec![bar("a", Some(v), None)], max));
        assert!(w(0.5, 1.0).contains("width=\"80.0\""));
        assert!(w(2.0, 1.0).contains("width=\"160.0\""));
        assert!(w(0.5, 0.0).contains("width=\"0.0\""));
    }

    #[test]
    fn panel_escapes_tool_names() {
        let h = panel(&of(vec![bar("a<b&c", Some(1.0), None)], 1.0));
        assert!(h.contains(">a&lt;b&amp;c<"));
        let label = &h[h.find("aria-label=\"").unwrap()..];
        assert!(label[..label[12..].find('"').unwrap() + 12].contains("a&lt;b&amp;c"));
        assert!(!h.contains("a<b"));
    }

    #[test]
    fn panel_uses_theme_classes_only() {
        let h = panel(&of(
            vec![bar("a", Some(0.5), Some((0.4, 0.6))), bar("b", None, None)],
            1.0,
        ));
        assert!(!h.contains("fill=\"#") && !h.contains("stroke=\"#"));
        assert!(!h.contains("style="));
    }

    #[test]
    fn panel_is_deterministic() {
        let p = of(
            vec![bar("a", Some(0.25), Some((0.1, 0.3))), bar("b", None, None)],
            1.0,
        );
        assert_eq!(panel(&p), panel(&p));
    }

    #[test]
    fn grid_of_nothing_is_empty() {
        assert_eq!(grid(&[]), "");
        assert_eq!(
            grid(&["<figure></figure>".into()]),
            "<div class=glance><figure></figure></div>"
        );
    }

    #[test]
    fn panel_without_a_link_has_no_anchor() {
        let mut p = of(vec![bar("a", Some(1.0), None)], 1.0);
        p.link = None;
        assert!(!panel(&p).contains("<a "));
        p.link = Some(("#metrics".into(), "see the table".into()));
        assert!(panel(&p).contains("<a href=\"#metrics\">see the table</a>"));
    }
}
