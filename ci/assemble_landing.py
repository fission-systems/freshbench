#!/usr/bin/env python3
"""Assemble the landing page (site-bootstrap/) into OUTDIR, as pages.yml's bootstrap
job and the sample-only deploy both need it: OUTDIR/index.html in English and
OUTDIR/ko/index.html and OUTDIR/zh/index.html in Korean and Chinese (ci/site_i18n.py),
from site-bootstrap/index.template.html and the strings of site-bootstrap/i18n.json,
with theme.css, theme.js and logo.svg (assets/logo.svg) beside them.
If the sample section was fetched into OUTDIR/sample first, every language's primary
nav gets one link to it (to its own language's page, or to the English page, marked
as English, for a section published before it had translations), and so does the
sample card; without the section, the card says nothing is published.
Where the build holds a corpus's ranking (OUTDIR/<site_path>summary.json, written by
ci/corpus_pages.py before it calls this), the page draws it: each language takes the
block the report page of that language marks `<!-- ranking -->`, so the numbers, the
order and the marks are the report's own, and the parts of the template that say
nothing is published are dropped.
Every retired corpus (corpus/retired.json, ci/corpora.py `retired`) gets a notice
in the leaderboard section, in every language: it is retired, its ranking and
sample set are no longer published, and its data stays at its pinned dataset
revision (linked) for provenance.

    assemble_landing.py OUTDIR
"""
import json
import re
import shutil
import sys
from html import escape
from pathlib import Path

try:
    from ci import corpora, site_i18n as i18n
except ImportError:  # run as a script: ci/ is the script's directory
    import corpora
    import site_i18n as i18n

SAMPLE_ANCHOR = "<!-- sample-link -->"
SAMPLE_CARD_ANCHOR = "<!-- sample-card -->"
RETIRED_ANCHOR = "<!-- retired-notice -->"
TEMPLATE = Path(i18n.LANDING_FILES["index.html"])
RANKING = re.compile(r"<!-- ranking -->(.*?)<!-- /ranking -->", re.S)
TOOL_LOGOS = Path("assets/tools/tool-logos.css")


def published(out, corpora_dir=corpora.CORPORA):
    """(metadata, summary) of the live corpora this build holds a ranking of."""
    gone = corpora.retired(corpora_dir)
    found = []
    for cid in corpora.available(corpora_dir):
        if cid in gone:
            continue
        meta = corpora.load(cid, corpora_dir, check_manifest=False)
        summary = Path(out) / meta["site_path"] / "summary.json"
        if meta["site_path"] and summary.is_file():
            found.append((meta, json.loads(summary.read_text())["summary"]))
    return found


def leaderboards(out, table, lang, tables):
    """One section per published corpus: its ranking as its report page drew it,
    the links relative to the landing page."""
    cards = []
    for meta, summary in tables:
        path = meta["site_path"]
        page = Path(out) / i18n.page_path(lang, path, "index.html")
        block = RANKING.search(page.read_text())
        if not block:
            raise ValueError(f"{page}: a published ranking without its marked ranking block")
        ranking = re.sub(r'href="(?![a-z]+:|[#/])', lambda _: f'href="{escape(path, quote=True)}', block.group(1))
        counts = i18n.t(table, lang, "lb_summary", f"{summary['rows']:,}", str(len(summary["tools"])),
                        str(meta["projects"]))
        cards.append(f'<section class="leaderboard-card"><h2>{escape(meta["label"])}</h2>'
                     f'<p class="mute">{counts}</p>{ranking}'
                     f'<p><a href="{escape(path, quote=True)}index.html">{i18n.t(table, lang, "lb_open")}</a></p></section>')
    return "".join(cards) + f'<p class="mute caveat">{i18n.t(table, lang, "lb_caveat")}</p>'


def corpus_links(table, lang, tables):
    """Each published corpus's manifests and its dataset at the pinned revision."""
    out = []
    for meta, _ in tables:
        manifests = f"https://github.com/fission-systems/freshbench/tree/main/corpus/{meta['id']}"
        dataset = f"https://huggingface.co/datasets/{meta['dataset']}/tree/{meta['revision']}/{meta['subtree']}"
        out.append(f'<div class="panel"><p class="eyebrow">{escape(meta["label"])}</p>'
                   f'<a href="{escape(manifests, quote=True)}">{i18n.t(table, lang, "corpus_manifests")}</a> · '
                   f'<a href="{escape(dataset, quote=True)}">{i18n.t(table, lang, "dataset")}</a></div>')
    return "".join(out)


def keep(template, shown, dropped):
    """The template with the `dropped` blocks removed and the `shown` ones unmarked."""
    template = re.sub(rf"<!-- {dropped} -->.*?<!-- /{dropped} -->\n?", "", template, flags=re.S)
    return re.sub(rf"<!-- /?{shown} -->\n?", "", template)


def retired_notices(table, lang, corpora_dir=corpora.CORPORA):
    """One notice per retired corpus, in `lang`: its label and retirement date,
    and its pinned dataset revision, linked. A corpus label is never translated."""
    gone = corpora.retired(corpora_dir)
    out = []
    for cid in sorted(gone):
        meta = corpora.load(cid, corpora_dir, check_manifest=False)
        url = f"https://huggingface.co/datasets/{meta['dataset']}/tree/{meta['revision']}/{meta['subtree']}"
        rev = f'<a href="{escape(url, quote=True)}"><code>{escape(meta["revision"][:12])}</code></a>'
        text = i18n.t(table, lang, "retired_notice", escape(meta["label"]), escape(gone[cid]["since"]), rev)
        out.append(f'<p class="note" id="retired-{escape(cid, quote=True)}">{text}</p>')
    return "".join(out)


def render(template, table, lang, sample_link=None, sample_card_link=None, notices="", ranked=None):
    """The landing page in `lang`. Every {{key}} must be in the string table. `ranked` is
    None, or the (leaderboards, corpus links, style) of the rankings this build holds."""
    def fill(m):
        key = m.group(1)
        if key == "@lang":
            return dict((c, tag) for c, _, tag, _ in i18n.LANGS)[lang]
        if key == "@root":
            return i18n.up(lang)
        if key == "@switcher":
            return i18n.switcher(table, lang, "", "index.html")
        if key == "@alternates":
            return i18n.alternates(lang, "", "index.html")
        return i18n.t(table, lang, key)

    # {{! ... }}: a note for the template's readers, never published
    template = re.sub(r"\{\{!.*?\}\}\n?", "", template, flags=re.S)
    shown, dropped = ("published", "unpublished") if ranked else ("unpublished", "published")
    template = keep(template, shown, dropped)
    html = re.sub(r"\{\{([@a-z_]+)\}\}", fill, template)
    if "{{" in html or any(a not in html for a in (SAMPLE_ANCHOR, SAMPLE_CARD_ANCHOR, RETIRED_ANCHOR)):
        raise ValueError("the landing template has an unknown placeholder, or no primary nav, sample card "
                         "or retired notice anchor")
    card = (f"<p>{sample_card_link}</p>" if sample_card_link
            else f'<p class="mute">{i18n.t(table, lang, "card_sample_none")}</p>')
    boards, links, style = ranked or ("", "", "")
    return (html.replace(SAMPLE_ANCHOR, sample_link or "", 1).replace(SAMPLE_CARD_ANCHOR, card, 1)
            .replace(RETIRED_ANCHOR, notices, 1).replace("<!-- leaderboard-style -->\n", style, 1)
            .replace("<!-- leaderboards -->", boards, 1).replace("<!-- corpus-links -->", links, 1))


def assemble(root, out, corpora_dir=None):
    corpora_dir = Path(root) / "corpus" if corpora_dir is None else corpora_dir
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    template = (root / TEMPLATE).read_text()
    table = i18n.load(root / "site-bootstrap" / "i18n.json")
    tables = published(out, corpora_dir)
    style = f"<style>{(root / TOOL_LOGOS).read_text()}</style>\n" if tables else ""
    for lang in i18n.CODES:
        link = i18n.link_to_section(table, out, lang, "", i18n.SAMPLE, "sample_link")
        card = i18n.link_to_section(table, out, lang, "", i18n.SAMPLE, "card_sample_link")
        path = out / i18n.page_path(lang, "", "index.html")
        path.parent.mkdir(parents=True, exist_ok=True)
        ranked = (leaderboards(out, table, lang, tables), corpus_links(table, lang, tables), style) if tables else None
        path.write_text(render(template, table, lang, link, card, retired_notices(table, lang, corpora_dir), ranked))
    for name, source in i18n.LANDING_FILES.items():
        if name != "index.html":  # rendered above, in every language
            shutil.copy(root / source, out / name)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    assemble(Path(__file__).resolve().parent.parent, sys.argv[1])
