#!/usr/bin/env python3
"""Write the files search engines read into an assembled site directory.

    search_files.py SITE BASE_URL

SITE is a directory about to be uploaded to Pages (the landing page, the
sample-only site or the official leaderboard); BASE_URL is the site's address
as actions/configure-pages reports it. Every deploy path calls this last, so
the files describe exactly what is published:

* robots.txt: everything may be crawled; names the sitemap.
* sitemap.xml: every HTML page, by absolute URL (a directory's index.html as
  the directory). A page whose translations exist under ko/ and zh/ (ci/site_i18n.py
  LANGS) lists them as hreflang alternates: the pages' own <link rel=alternate>
  are relative (ci/test_site_urls.py), and search engines ignore relative
  alternates, so the sitemap carries the absolute ones.
* <key>.txt: the IndexNow key (site-bootstrap/indexnow-key.txt), which shows that
  whoever notifies Bing, Naver, Yandex or Seznam of new pages controls the site.
  It is public by design.

The pages themselves are not changed: no page depends on an absolute URL.
"""
import sys
from pathlib import Path
from xml.sax.saxutils import escape

try:
    from ci import site_i18n as i18n
except ImportError:  # run as a script: ci/ is the script's directory
    import site_i18n as i18n

KEY_FILE = Path(__file__).resolve().parent.parent / "site-bootstrap" / "indexnow-key.txt"


def url(base, rel):
    rel = rel[: -len("index.html")] if rel == "index.html" or rel.endswith("/index.html") else rel
    return base + rel


def write(site, base_url):
    site = Path(site)
    base = base_url.rstrip("/") + "/"
    dirs = {d for _, d, _, _ in i18n.LANGS if d}
    pages = sorted(p.relative_to(site).as_posix() for p in site.rglob("*.html"))
    have = set(pages)
    rows = []
    for rel in pages:
        top = rel.split("/", 1)
        english = top[1] if len(top) == 2 and top[0] in dirs else rel
        variants = [(tag, (f"{d}/{english}" if d else english)) for _, d, tag, _ in i18n.LANGS]
        alts = ""
        if all(v in have for _, v in variants):
            alts = "".join(f'    <xhtml:link rel="alternate" hreflang="{tag}" href="{escape(url(base, v))}"/>\n'
                           for tag, v in variants)
            alts += f'    <xhtml:link rel="alternate" hreflang="x-default" href="{escape(url(base, english))}"/>\n'
        rows.append(f"  <url>\n    <loc>{escape(url(base, rel))}</loc>\n{alts}  </url>\n")
    robots, sitemap = i18n.SEARCH_FILES
    (site / sitemap).write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" '
        'xmlns:xhtml="http://www.w3.org/1999/xhtml">\n' + "".join(rows) + "</urlset>\n",
        encoding="utf-8")
    (site / robots).write_text(f"User-agent: *\nAllow: /\n\nSitemap: {base}{sitemap}\n", encoding="utf-8")
    key = KEY_FILE.read_text(encoding="utf-8").strip()
    if not (len(key) >= 8 and all(c in "0123456789abcdefABCDEF-" for c in key)):
        raise SystemExit(f"{KEY_FILE}: not an IndexNow key")
    (site / f"{key}.txt").write_text(key, encoding="utf-8")
    return len(rows)


if __name__ == "__main__":
    if len(sys.argv) != 3 or not sys.argv[2].startswith("https://"):
        raise SystemExit(__doc__)
    print(f"sitemap.xml: {write(sys.argv[1], sys.argv[2])} pages")
