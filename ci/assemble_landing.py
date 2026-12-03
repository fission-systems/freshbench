#!/usr/bin/env python3
"""Assemble the landing page (site-bootstrap/) into OUTDIR, as pages.yml's bootstrap
job and the sample-only deploy both need it: OUTDIR/index.html in English and
OUTDIR/ko/index.html and OUTDIR/zh/index.html in Korean and Chinese (ci/site_i18n.py),
from site-bootstrap/index.template.html and the strings of site-bootstrap/i18n.json,
with theme.css, theme.js and logo.svg (assets/logo.svg) beside them.
If the sample section was fetched into OUTDIR/sample first, every language's primary
nav gets one link to it (to its own language's page, or to the English page, marked
as English, for a section published before it had translations).

    assemble_landing.py OUTDIR
"""
import re
import shutil
import sys
from pathlib import Path

try:
    from ci import site_i18n as i18n
except ImportError:  # run as a script: ci/ is the script's directory
    import site_i18n as i18n

SAMPLE_ANCHOR = "<!-- sample-link -->"
TEMPLATE = Path("site-bootstrap") / "index.template.html"


def render(template, table, lang, sample_link=None):
    """The landing page in `lang`. Every {{key}} must be in the string table."""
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
    html = re.sub(r"\{\{([@a-z_]+)\}\}", fill, template)
    if "{{" in html or SAMPLE_ANCHOR not in html:
        raise ValueError("the landing template has an unknown placeholder or no primary nav anchor")
    return html.replace(SAMPLE_ANCHOR, sample_link or "", 1)


def assemble(root, out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    template = (root / TEMPLATE).read_text()
    table = i18n.load(root / "site-bootstrap" / "i18n.json")
    for lang in i18n.CODES:
        link = i18n.link_to_section(table, out, lang, "", "sample", "sample_link")
        path = out / i18n.page_path(lang, "", "index.html")
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(render(template, table, lang, link))
    shutil.copy(root / "crates/freshbench/src/report.css", out / "theme.css")
    shutil.copy(root / "crates/freshbench/src/report-theme.js", out / "theme.js")
    shutil.copy(root / "assets" / "logo.svg", out / "logo.svg")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    assemble(Path(__file__).resolve().parent.parent, sys.argv[1])
