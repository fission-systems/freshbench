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
Every retired corpus (corpus/retired.json, ci/corpora.py `retired`) gets a notice
in the leaderboard section, in every language: it is retired, its ranking and
sample set are no longer published, and its data stays at its pinned dataset
revision (linked) for provenance.

    assemble_landing.py OUTDIR
"""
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


def render(template, table, lang, sample_link=None, sample_card_link=None, notices=""):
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
    if "{{" in html or any(a not in html for a in (SAMPLE_ANCHOR, SAMPLE_CARD_ANCHOR, RETIRED_ANCHOR)):
        raise ValueError("the landing template has an unknown placeholder, or no primary nav, sample card "
                         "or retired notice anchor")
    card = (f"<p>{sample_card_link}</p>" if sample_card_link
            else f'<p class="mute">{i18n.t(table, lang, "card_sample_none")}</p>')
    return (html.replace(SAMPLE_ANCHOR, sample_link or "", 1).replace(SAMPLE_CARD_ANCHOR, card, 1)
            .replace(RETIRED_ANCHOR, notices, 1))


def assemble(root, out, corpora_dir=None):
    corpora_dir = Path(root) / "corpus" if corpora_dir is None else corpora_dir
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    template = (root / TEMPLATE).read_text()
    table = i18n.load(root / "site-bootstrap" / "i18n.json")
    for lang in i18n.CODES:
        link = i18n.link_to_section(table, out, lang, "", i18n.SAMPLE, "sample_link")
        card = i18n.link_to_section(table, out, lang, "", i18n.SAMPLE, "card_sample_link")
        path = out / i18n.page_path(lang, "", "index.html")
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(render(template, table, lang, link, card, retired_notices(table, lang, corpora_dir)))
    for name, source in i18n.LANDING_FILES.items():
        if name != "index.html":  # rendered above, in every language
            shutil.copy(root / source, out / name)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    assemble(Path(__file__).resolve().parent.parent, sys.argv[1])
