"""The site's languages for the pages Python writes (the landing page and the
publication nav of the report pages); the report pages themselves are
translated in crates/freshbench/src/i18n.rs, with the same URL scheme.

English is the site root, as it always was; Korean and Chinese mirror it under
ko/ and zh/ (`/dedup/index.html` is `/ko/dedup/index.html` in Korean). Links
between pages of one language are the same relative links in every language;
only links to the shared files (summary.json, speed.md, theme.css, ...), which
exist once, and the language switcher depend on where a page is.

Strings come from site-bootstrap/i18n.json. A key that is missing raises
KeyError: there is no silent fallback. English stands in for another language
only where a caller says so (`in_english`).
"""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STRINGS = ROOT / "site-bootstrap" / "i18n.json"

# (code, directory, BCP 47 tag, own name), English first: the default, at the root
LANGS = [("en", "", "en", "English"), ("ko", "ko", "ko", "한국어"), ("zh", "zh", "zh-Hans", "简体中文")]
CODES = [code for code, _, _, _ in LANGS]


def load(path=STRINGS):
    table = json.loads(Path(path).read_text())
    return {code: table[code] for code in CODES}


def t(table, lang, key, *args):
    """The string `key` in `lang`, `{n}` filled with args[n] (already HTML)."""
    s = table[lang][key]
    return re.sub(r"\{(\d+)\}", lambda m: args[int(m.group(1))], s) if args else s


def lang_dir(lang):
    return {code: d for code, d, _, _ in LANGS}[lang]


def up(lang, section=""):
    """`../` from a page of `section` (relative to the site root) in `lang` up to the site root."""
    depth = len([p for p in section.split("/") if p]) + (lang != "en")
    return "../" * depth


def href(lang, section, to, file):
    """From a page of `section` in `lang` to `file` of the same section in `to`."""
    parts = [p for p in (lang_dir(to), section.strip("/"), file) if p]
    return up(lang, section) + "/".join(parts)


def shared(lang, section, file):
    """A file that exists once, next to the English page of `section` (summary.json)."""
    return file if lang == "en" else href(lang, section, "en", file)


def page_path(lang, section, file):
    """Where the page `file` of `section` in `lang` is, relative to the site root."""
    return "/".join(p for p in (lang_dir(lang), section.strip("/"), file) if p)


def switcher(table, lang, section, file):
    links = "".join(
        f'<a href="{href(lang, section, code, file)}" hreflang={tag} lang={tag}'
        f'{" aria-current=page" if code == lang else ""}>{name}</a>'
        for code, _, tag, name in LANGS
    )
    return f'<nav class=lang-switch aria-label="{t(table, lang, "language")}">{links}</nav>'


def alternates(lang, section, file):
    links = "".join(f'<link rel=alternate hreflang={tag} href="{href(lang, section, code, file)}">'
                    for code, _, tag, _ in LANGS)
    return links + f'<link rel=alternate hreflang=x-default href="{href(lang, section, "en", file)}">'


def link_to_section(table, site, lang, section_from, section_to, label_key):
    """A link from a page of `section_from` in `lang` to `<section_to>/index.html`
    of the same language, or to the English one, labelled as English, when the
    section has no page in that language (a section published before it had
    translations). None when the section is not there at all."""
    site = Path(site)
    if (site / page_path(lang, section_to, "index.html")).is_file():
        # same language: the same relative link as in English
        target = up("en", section_from) + page_path("en", section_to, "index.html")
        return f'<a href="{target}">{t(table, lang, label_key)}</a>'
    if (site / page_path("en", section_to, "index.html")).is_file():
        target = up(lang, section_from) + page_path("en", section_to, "index.html")
        label = t(table, lang, label_key)
        if lang != "en":
            label = t(table, lang, "in_english", label)
        return f'<a href="{target}">{label}</a>'
    return None
