//! The text that explains a page's tables, moved from the page to its about
//! page, and the ranking as plain Markdown to copy.
//!
//! A renderer marks explanatory text with [`about`]; [`split_about`] takes
//! the marked text out of the finished page body, leaves a link in its place
//! and groups the text under the heading it followed. Tables, charts,
//! findings and every caveat a reader needs to read a number correctly stay
//! unmarked, on the page.

use crate::i18n::{common, Lang};
use crate::report::{esc, num, pct, Summary};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const OPEN: &str = "<!--about-->";
const CLOSE: &str = "<!--/about-->";

/// `html` marked as text that explains a table: [`split_about`] moves it to
/// the about page. A page rendered without the split shows it in place (the
/// marks are comments).
pub fn about(html: &str) -> String {
    format!("{OPEN}{html}{CLOSE}")
}

/// One section of an about page: the text marked under one heading of the
/// page (`id`, `title`: the heading's anchor and inner HTML).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AboutPart {
    pub id: String,
    pub title: String,
    pub html: String,
}

/// `body` without its marked text, and that text by heading, in page order.
/// Marked text belongs to the nearest `<h2 id=…>` or `<h3 id=…>` before it.
/// The page keeps one link to the about page per heading, where the heading's
/// first marked text was.
pub fn split_about(body: &str, l: Lang) -> (String, Vec<AboutPart>) {
    let mut page = String::with_capacity(body.len());
    let mut parts: Vec<AboutPart> = Vec::new();
    let mut rest = body;
    while let Some(i) = rest.find(OPEN) {
        let after = &rest[i + OPEN.len()..];
        let Some(j) = after.find(CLOSE) else { break };
        page.push_str(&rest[..i]);
        let text = &after[..j];
        rest = &after[j + CLOSE.len()..];
        let (id, title) = heading_before(&page)
            .unwrap_or_else(|| ("overview".into(), common::ABOUT_GENERAL.get(l).into()));
        match parts.iter_mut().find(|p| p.id == id) {
            // one text rendered twice (a page's two views) is moved once
            Some(p) if p.html.contains(text) => {}
            Some(p) => p.html.push_str(text),
            None => {
                let _ = write!(
                    page,
                    "<p class=about-link><a href=\"about.html#{id}\">{}</a></p>",
                    common::SEE_ABOUT.get(l)
                );
                parts.push(AboutPart {
                    id,
                    title,
                    html: text.into(),
                });
            }
        }
    }
    page.push_str(rest);
    (page, parts)
}

/// The id and inner HTML of the last `<h2 id=…>` or `<h3 id=…>` of `html`.
fn heading_before(html: &str) -> Option<(String, String)> {
    let at = ["<h2 id=", "<h3 id="]
        .iter()
        .filter_map(|open| html.rfind(open))
        .max()?;
    let html = &html[at..];
    // `<h2 id=` and `<h3 id=` are as long; the element closes as it opened
    let close = if html.starts_with("<h2") {
        "</h2>"
    } else {
        "</h3>"
    };
    let tag = &html["<h2 id=".len()..];
    let id = &tag[..tag.find([' ', '>'])?];
    let inner = &tag[tag.find('>')? + 1..];
    let title = &inner[..inner.find(close)?];
    Some((id.trim_matches('"').to_string(), title.to_string()))
}

/// The body of an about page: what it is, then every part under its own
/// heading with a link back to the table it explains.
pub fn about_body(parts: &[AboutPart], l: Lang) -> String {
    let mut b = format!("<p class=sub>{}</p>", common::ABOUT_INTRO.get(l));
    for p in parts {
        let _ = write!(
            b,
            "<section class=about-part><h2 id={id}>{}</h2>{}<p class=about-link><a href=\"index.html#{id}\">{}</a></p></section>",
            p.title,
            p.html,
            common::BACK_TO_TABLE.get(l),
            id = p.id,
        );
    }
    b
}

/// The body of a summary page: the Markdown in a read-only text box, a copy
/// button (`report-copy.js` shows it) and a link to the same text as a file.
pub fn summary_body(md: &str, file: &str, l: Lang) -> String {
    format!(
        "<p class=sub>{intro}</p><div class=copy-bar><button type=button data-copy=summary-md data-copied=\"{copied}\" hidden>{copy}</button>\
<a href=\"{file}\">{raw}</a></div><textarea id=summary-md class=copy-text readonly spellcheck=false rows={rows}>{text}</textarea>",
        intro = common::SUMMARY_INTRO.get(l),
        copied = common::COPIED.get(l),
        copy = common::COPY.get(l),
        raw = common::SUMMARY_RAW.get(l),
        rows = md.lines().count().clamp(8, 40),
        text = esc(md),
    )
}

/// The ranks a summary lists, and in which order.
pub struct Ranking<'a> {
    /// the ranked tools, best first
    pub order: &'a [&'a String],
    /// by mean GED over the rows each tool scored
    pub ranks: &'a BTreeMap<String, (usize, bool)>,
    /// by mean GED over the rows every tool scored
    pub ranks_common: &'a BTreeMap<String, (usize, bool)>,
}

/// The ranking as a Markdown table, with the numbers the page's tables print
/// (an approximate mean keeps its lower bound), then what `≈` and the common
/// rows mean. A tool without a value has `-`, never 0.
pub fn ranking_markdown(s: &Summary, r: &Ranking, l: Lang) -> String {
    let rank = |x: Option<&(usize, bool)>| match x {
        Some((k, true)) => format!("{k} ≈"),
        Some((k, false)) => k.to_string(),
        None => "-".into(),
    };
    let range = |lo: f64, hi: f64| {
        if lo < hi {
            format!("{lo:.1}–{hi:.1}")
        } else {
            format!("{hi:.1}")
        }
    };
    let mut b = String::from("|");
    for h in [
        common::SUM_RANK,
        common::SUM_TOOL,
        common::SUM_GED,
        common::SUM_SCORED,
        common::SUM_RANK_COMMON,
        common::SUM_GED_COMMON,
        common::SUM_PERFECT,
    ] {
        let _ = write!(b, " {} |", h.get(l));
    }
    b += "\n|---:|---|---:|---:|---:|---:|---:|\n";
    for &t in r.order {
        let d = s.distance.get(t).cloned().unwrap_or_default();
        let ged = if d.scored > 0 {
            range(d.mean_lower_bound, d.mean)
        } else {
            "-".into()
        };
        let common_ged = if d.scored > 0 && s.common_rows > 0 {
            range(d.common_mean_lower_bound, d.common_mean)
        } else {
            "-".into()
        };
        let perfect = s
            .overall
            .get(t)
            .filter(|o| o.rows > 0)
            .map_or_else(|| "-".into(), |o| pct(o.perfect_rate));
        let _ = writeln!(
            b,
            "| {} | {} | {ged} | {}/{} | {} | {common_ged} | {perfect} |",
            rank(r.ranks.get(t)),
            t.replace('|', "\\|"),
            num(d.scored),
            num(d.rows),
            rank(r.ranks_common.get(t)),
        );
    }
    let _ = write!(b, "\n{}\n", common::SUMMARY_OVERLAP.get(l));
    if s.common_rows > 0 {
        let _ = writeln!(
            b,
            "{}",
            common::SUMMARY_COMMON.fill(l, &[&num(s.common_rows)])
        );
    }
    b
}

/// `html` as plain text: tags dropped (`<code>` as backticks), the escapes of
/// [`esc`] undone.
pub fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let Some(j) = rest[i..].find('>') else {
            rest = &rest[i..];
            break;
        };
        let tag = &rest[i..i + j + 1];
        if tag == "<code>" || tag == "</code>" {
            out.push('`');
        }
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same text in two views of a page is one text on the about page.
    #[test]
    fn text_rendered_twice_is_moved_once() {
        let body = format!("<h2 id=a>A</h2>{0}{0}", about("<p>x</p>"));
        let (page, parts) = split_about(&body, Lang::En);
        assert_eq!(page.matches("about.html#a").count(), 1);
        assert_eq!(parts[0].html, "<p>x</p>");
    }

    /// Marked text before any heading still has a section, and an unclosed
    /// mark leaves the rest of the page as it was.
    #[test]
    fn text_without_a_heading_or_a_close() {
        let (page, parts) = split_about(&about("<p>x</p>"), Lang::En);
        assert!(page.contains("about.html#overview"));
        assert_eq!(parts[0].title, common::ABOUT_GENERAL.get(Lang::En));
        let open = format!("<p>a</p>{OPEN}<p>b</p>");
        assert_eq!(split_about(&open, Lang::En), (open.clone(), vec![]));
    }

    #[test]
    fn plain_drops_tags_and_escapes() {
        assert_eq!(
            plain("Language: <code>c&amp;c</code>. <b>x</b> &lt;y&gt;"),
            "Language: `c&c`. x <y>"
        );
    }
}
