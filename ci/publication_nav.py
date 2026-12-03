#!/usr/bin/env python3
"""Put the population nav on the report pages of SITE (pages.yml's build job, after
`freshbench report` wrote site/ and site/dedup/ in every language): all rows,
the renamed-clone-deduplicated view, the JSON (and speed.md on the main page),
when the sample section was fetched into SITE/sample, a link to it and, when
`freshbench report --tracks` wrote SITE/tracks, a link to the RE tool tracks. The nav
replaces the `<!-- publication-nav -->` marker of each index.html, in the page's
language (ci/site_i18n.py); links never depend on an absolute site URL.

    publication_nav.py SITE
"""
import sys
from pathlib import Path

try:
    from ci import site_i18n as i18n
except ImportError:  # run as a script: ci/ is the script's directory
    import site_i18n as i18n

MARKER = "<!-- publication-nav -->"


def nav(table, site, lang, section):
    t = lambda key: i18n.t(table, lang, key)  # noqa: E731
    json_link = f'<a href="{i18n.shared(lang, section, "summary.json")}">JSON</a>'
    if section == "":
        parts = [f"<b>{t('all_rows')}</b>", f'<a href="dedup/index.html">{t("deduplicated")}</a>', json_link,
                 f'<a href="{i18n.shared(lang, section, "speed.md")}">{t("speed")}</a>']
    else:
        parts = [f'<a href="../index.html">{t("all_rows")}</a>', f"<b>{t('deduplicated')}</b>", json_link]
    # a link only: the sample set has its own page and no number of it is on these
    sample = i18n.link_to_section(table, site, lang, section, "sample", "sample_link")
    if sample:
        parts.append(sample)
    # the RE tool tracks (`freshbench report --tracks`): a tab beside the
    # decompilation tables, never merged into them; only when it was written
    tracks = i18n.link_to_section(table, site, lang, section, "tracks", "tracks_link")
    if tracks:
        parts.append(tracks)
    return f'<nav class="section-nav" aria-label="{t("population")}">' + " · ".join(parts) + "</nav>"


def inject(site, table=None):
    site = Path(site)
    table = table or i18n.load()
    for lang in i18n.CODES:
        for section in ("", "dedup"):
            p = site / i18n.page_path(lang, section, "index.html")
            html = p.read_text()
            if MARKER not in html:
                raise ValueError(f"{p} has no {MARKER}")
            p.write_text(html.replace(MARKER, nav(table, site, lang, section), 1))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    inject(sys.argv[1])
