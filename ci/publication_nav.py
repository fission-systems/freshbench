#!/usr/bin/env python3
"""Put the population nav on the report pages of SITE (pages.yml's build job, after
`freshbench report` wrote each corpus's site/<site_path> and its dedup/ in every
language): all rows, the renamed-clone-deduplicated view, the JSON (and speed.md
on the main page) and, for the corpus whose metadata says the site's sample
section is its own, when the section was fetched into SITE/sample, a link to it.
With more than one corpus a corpus switcher goes above it: one link per corpus
to the same view in the same language. Corpora are never pooled: each has its
own pages (ci/corpus_pages.py). The navs replace the `<!-- publication-nav -->`
marker of each index.html, in the page's language (ci/site_i18n.py); links never
depend on an absolute site URL, and a corpus label is never translated.
When `freshbench report --tracks` wrote a corpus's RE tool tracks
(<site_path>tracks/), its pages also link to them: a tab beside the
decompilation tables, never merged into them, and never to another corpus's.

    publication_nav.py SITE [TABLES]

TABLES is the JSON list of the tables built ([{corpus, label, site_path, ...}],
ci/corpus_pages.py plan); without it the site holds M1 alone, at its root.
"""
import html
import json
import sys
from pathlib import Path

try:
    from ci import corpora, site_i18n as i18n
except ImportError:  # run as a script: ci/ is the script's directory
    import corpora
    import site_i18n as i18n

MARKER = "<!-- publication-nav -->"


def m1_alone(corpora_dir=corpora.CORPORA):
    meta = corpora.load(corpora.LEGACY, corpora_dir, check_manifest=False)
    return [{"corpus": meta["id"], "label": meta["label"], "site_path": meta["site_path"]}]


def nav(table, site, lang, section, label="M1", sample=True, dedup=False, tracks=None):
    """The population nav of one page: `section` is the page's directory from the
    site root (`""`, `dedup`, `<id>/`, `<id>/dedup`), `dedup` whether the page is
    the deduplicated view (said by the caller that writes it, never read from the
    path: a corpus id may end in "dedup"); `label` the corpus's; `tracks` the
    directory of the corpus's RE tool tracks from the site root (linked only
    when its page exists)."""
    t = lambda key, *a: i18n.t(table, lang, key, *a)  # noqa: E731
    all_rows = t("all_rows", html.escape(label))
    json_link = f'<a href="{i18n.shared(lang, section, "summary.json")}">JSON</a>'
    if not dedup:
        parts = [f"<b>{all_rows}</b>", f'<a href="{i18n.DEDUP}/index.html">{t("deduplicated")}</a>', json_link,
                 f'<a href="{i18n.shared(lang, section, "speed.md")}">{t("speed")}</a>']
    else:
        parts = [f'<a href="../index.html">{all_rows}</a>', f"<b>{t('deduplicated')}</b>", json_link]
    # a link only: the sample set has its own page and no number of it is on these
    link = i18n.link_to_section(table, site, lang, section, i18n.SAMPLE, "sample_link") if sample else None
    if link:
        parts.append(link)
    # the corpus's own RE tool tracks (`freshbench report --tracks`), when written
    link = i18n.link_to_section(table, site, lang, section, tracks, "tracks_link") if tracks else None
    if link:
        parts.append(link)
    return f'<nav class="section-nav" aria-label="{t("population")}">' + " · ".join(parts) + "</nav>"


def switcher(table, lang, tables, current, view):
    """Links to the same view (`""` or `<DEDUP>/`) of every corpus, in the page's
    language; the corpus of the page in bold. Empty with one corpus."""
    if len(tables) < 2:
        return ""
    here = next(x for x in tables if x["corpus"] == current)
    up = i18n.up("en", here["site_path"] + view)  # same language: the same relative link as in English
    links = [f"<b>{html.escape(x['label'])}</b>" if x["corpus"] == current
             else f'<a href="{up}{x["site_path"]}{view}index.html">{html.escape(x["label"])}</a>' for x in tables]
    return (f'<nav class="section-nav" aria-label="{i18n.t(table, lang, "corpus_switcher")}">'
            + " · ".join(links) + "</nav>")


def inject(site, table=None, tables=None, corpora_dir=corpora.CORPORA):
    site = Path(site)
    table = table or i18n.load()
    tables = tables or m1_alone(corpora_dir)
    for t in tables:
        meta = corpora.load(t["corpus"], corpora_dir, check_manifest=False)
        for view in ("", f"{i18n.DEDUP}/"):
            section = (t["site_path"] + view).rstrip("/")
            for lang in i18n.CODES:
                p = site / i18n.page_path(lang, section, "index.html")
                page = p.read_text()
                if MARKER not in page:
                    raise ValueError(f"{p} has no {MARKER}")
                navs = switcher(table, lang, tables, t["corpus"], view) + nav(
                    table, site, lang, section, meta["label"], bool(meta.get("sample_section")), dedup=bool(view),
                    tracks=t["site_path"] + i18n.TRACKS)
                p.write_text(page.replace(MARKER, navs, 1))


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    inject(sys.argv[1], tables=json.loads(Path(sys.argv[2]).read_text()) if len(sys.argv) == 3 else None)
