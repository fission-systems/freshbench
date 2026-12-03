#!/usr/bin/env python3
"""The licence gate of an M2 corpus (docs/rfc-m2-corpus.md, CPP-7), fail closed.

Three parts, each its own function:

* `is_license_file(rel)`: which files of a tree are licence files. A name whose stem is LICENSE,
  LICENCE, COPYING, UNLICENSE, NOTICE or COPYRIGHT, in any case, followed by a non-letter or the end
  or by `v<digit>` (`COPYING3`, `COPYINGv2`, `LICENSE_GPL.txt`, `LICENSE-MIT`, `LICENSE.html`; not
  `LicenseManager.cpp`); a name
  whose stem is a licence id (`gpl-3.0.txt`, `LGPL.txt`, `MPL-2.0.txt`, `CC0`); anything under a
  `LICENSES/` directory of any case (REUSE). A file with a programming-language source extension
  never is: source files are not scanned, so a GPL header inside a vendored `.cpp` is not seen.
* `classify(text)`: the one of CPP-7's ten SPDX ids whose canonical text (`build/m2_licenses/`) the
  whole file is, or why not. Before matching, both sides are normalised: Unicode compatibility forms,
  curly quotes and dashes, case, whitespace, list bullets and numbering, comment and Markdown
  decoration, `http(s)://www.` and `<...>` around URLs. What may vary is what the SPDX matching
  guidelines let vary in these licences: lines before the text that are copyright statements,
  `All rights reserved`, the licence's own title or its SPDX identifier, and the bounded name slots of
  the template (`<<var>>`: the holder in "IN NO EVENT SHALL ... BE LIABLE" and the like; at most 100
  characters, no `;:!?`, and none of the words of `OPERATIVE`). Anything else in the file, before or
  after the text, is extra text and fails: a second licence, an added restriction, unknown prose.
* `markers(text)`: the non-permissive licence families whose name, SPDX id or operative phrase
  appears anywhere in the text (GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL, OSL, SSPL, CC-BY-SA, CC-NC,
  BUSL, Commons Clause). A file with a marker fails whatever else it holds; a NOTICE or COPYRIGHT
  file (attribution: holders or a summary, not licence terms) fails only on a marker, unless it holds
  a full licence text (`full_license_text`: a canonical text of the ten, or Creative Commons / CC0
  operative text), which must then be one of the ten like any licence file.

`scan(src, texts, allowed)` applies them to the licence files of a tree. The C++ pilot's classifier
(`lang_pilot.classify`) is not used and not changed, so the pilots' verdicts stay reproducible.
"""
import os, re, unicodedata

HERE = os.path.dirname(os.path.abspath(__file__))
TEMPLATES = os.path.join(HERE, "m2_licenses")

STEM = re.compile(r"^(?:licen[cs]e|copying|unlicen[cs]e|notice|copyright)(?:(?![a-z])|v[0-9])", re.I)
ID_STEM = re.compile(
    r"^(?:(?:a|l)?gpl|mpl|epl|cddl|eupl|osl|sspl|busl|cc0|cc-by(?:-[a-z]+)*|mit(?:-0)?|apache|"
    r"bsd|0bsd|isc|zlib|bsl|boost|unlicense|wtfpl|artistic|mpl)(?:[-_ .]?v?[0-9][0-9.]*)?"
    r"(?:[-_](?:only|or[-_]later|clause|[0-9][0-9.]*|new|simplified|revised|modified|universal|"
    r"with|exception|llvm[-_]exception|no[-_]attribution))*\+?$", re.I)
SOURCE_EXT = (".c", ".cc", ".cpp", ".cxx", ".c++", ".cp", ".h", ".hh", ".hpp", ".hxx", ".h++", ".ipp",
              ".inl", ".tcc", ".ixx", ".cppm", ".m", ".mm", ".s", ".asm", ".py", ".go", ".rs", ".zig",
              ".java", ".kt", ".js", ".ts", ".cs", ".swift", ".sh", ".cmake")
TEXT_EXT = (".txt", ".md", ".rst", ".html", ".htm", ".text", ".markdown")


def is_license_file(rel):
    """True for a licence file at `rel`, a path relative to the tree."""
    parts = rel.replace(os.sep, "/").split("/")
    name = parts[-1]
    low = name.lower()
    if low.endswith(SOURCE_EXT):
        return False
    if any(p.lower() == "licenses" for p in parts[:-1]):
        return True
    if STEM.match(name):
        return True
    stem = name
    for ext in TEXT_EXT:
        if low.endswith(ext):
            stem = name[:-len(ext)]
            break
    return bool(ID_STEM.match(stem))


ATTRIBUTION = re.compile(r"^(?:notice|copyright)(?![a-z])", re.I)


def is_attribution(rel):
    """A NOTICE or COPYRIGHT file (`NOTICE`, `NOTICE.txt`, `COPYRIGHT`, `COPYRIGHT.md`,
    `COPYRIGHT-MIT`, ...): attribution, a list of holders or a summary, not licence terms. It fails
    only on a non-permissive marker, and alone it is not a licence text (`no_license_text`)."""
    return bool(ATTRIBUTION.match(os.path.basename(rel)))


# ---- normalisation --------------------------------------------------------------------------

QUOTES = str.maketrans({c: "'" for c in "‘’‚‛′“”„‟″«»`\""})
DASHES = str.maketrans({c: "-" for c in "‐‑‒–—―−"})


def norm_line(line):
    s = unicodedata.normalize("NFKC", line).translate(QUOTES).translate(DASHES)
    s = s.replace("©", "(c)").lower()
    s = re.sub(r"'+", "'", s)
    s = re.sub(r"\*/\s*$", "", s)
    s = re.sub(r"^\s*(?:/\*+|\*+|//+|#+|>+|\|+|-{1,2}(?=\s)|;+)\s*", "", s)
    if re.fullmatch(r"\s*(?:[=\-_*#~]{3,})\s*", s):
        return ""
    s = s.replace("**", "").replace("__", "")
    s = re.sub(r"<((?:https?://)?[^<>\s]+\.[^<>\s]+)>", r"\1", s)
    s = re.sub(r"https?://(?:www\.)?", "", s)
    s = re.sub(r"(\S)/(?=[\s.,;)]|$)", r"\1", s)
    # list bullets and numbering anywhere: "1.", "2)", "(a)", "*", "•"
    s = re.sub(r"(?<!\S)(?:\(?[0-9]{1,2}[.)]|\((?!c\))[a-z]\)|[*•])(?=\s)", " ", s)
    return " ".join(s.split())


def norm(text):
    """The text, line by line, normalised; lines joined with newlines."""
    return "\n".join(norm_line(l) for l in text.splitlines())


# ---- canonical texts ------------------------------------------------------------------------

SLOT = r"[^;:!?]{1,100}?"
# words a name slot, a copyright line or a title never holds: an operative clause hidden in a slot
OPERATIVE = re.compile(r"\b(?:licen[cs]\w*|gpl\w*|commercial\w*|noncommercial|permi\w+|prohibit\w*|"
                       r"restrict\w*|terms?|conditions?|except\w*|provided|only|shall|must|may|not|"
                       r"warrant\w*|liabl\w*|use|sell|distribut\w*|redistribut\w*|modif\w*|grant\w*)\b")


def compile_template(text):
    """A canonical text with `<<var>>` slots and `[[...]]` optional parts, as a regex over `norm`."""
    t = norm(text)
    out, slot = [], 0
    for tok in re.split(r"(<<var>>|\[\[|\]\])", t):
        if tok == "<<var>>":
            out.append(f"(?P<v{slot}>{SLOT})")
            slot += 1
        elif tok == "[[":
            out.append("(?:")
        elif tok == "]]":
            out.append(")?")
        elif tok:
            words = re.split(r"(\s+)", tok)
            out.append("".join(r"\s+" if w.isspace() else re.escape(w) for w in words))
    rx = "".join(out)
    if rx.endswith(r"\."):  # a missing final full stop is not a different licence
        rx += "?"
    return re.compile(rx)


def templates():
    out = {}
    for f in sorted(os.listdir(TEMPLATES)):
        if f.endswith(".tmpl"):
            with open(os.path.join(TEMPLATES, f)) as fh:
                # `<id>~<form>.tmpl`: another accepted form of the same licence (Apache-2.0's own
                # boilerplate notice, from its appendix)
                out[f[:-5]] = compile_template(fh.read())
    return out


TEMPLATE = templates()
TITLES = {
    "MIT": {"mit license", "the mit license", "the mit license (mit)", "mit license (mit)", "mit",
            "the mit license (expat)", "expat license"},
    "MIT-0": {"mit no attribution", "mit-0", "mit no attribution license", "mit-0 license"},
    "Apache-2.0": {"apache license", "apache license 2.0", "apache-2.0"},
    "BSD-2-Clause": {"bsd 2-clause license", "bsd-2-clause license", "bsd-2-clause", "bsd 2-clause",
                     "the bsd 2-clause license", "simplified bsd license", "freebsd license",
                     "bsd 2-clause 'simplified' license"},
    "BSD-3-Clause": {"bsd 3-clause license", "bsd-3-clause license", "bsd-3-clause", "bsd 3-clause",
                     "the bsd 3-clause license", "new bsd license", "modified bsd license",
                     "bsd 3-clause 'new' or 'revised' license", "bsd license", "the bsd license"},
    "ISC": {"isc license", "isc license (isc)", "isc", "the isc license"},
    "0BSD": {"bsd zero clause license", "zero-clause bsd", "0bsd", "0bsd license"},
    "Zlib": {"zlib license", "the zlib license", "zlib"},
    "BSL-1.0": {"boost software license 1.0", "bsl-1.0"},
    "Unlicense": {"the unlicense", "unlicense", "the unlicense (unlicense)"},
}


def _preamble_ok(lines, spdx):
    """The lines before the canonical text: copyright statements (and the name lines that continue
    one), `All rights reserved`, the licence's title or SPDX id line, blank lines. Nothing else."""
    titles = TITLES.get(spdx, set()) | {f"spdx-license-identifier: {spdx.lower()}"}
    in_copyright = False
    for line in lines:
        s = line.strip()
        if not s:
            in_copyright = False
            continue
        if s.rstrip(".") in titles or s in titles:
            in_copyright = False
            continue
        if re.fullmatch(r"all rights reserved\.?", s):
            continue
        if re.match(r"(?:copyright\b|\(c\))", s) and not OPERATIVE.search(s):
            in_copyright = True
            continue
        if in_copyright and len(s) <= 100 and re.fullmatch(r"[\w .,&()'@<>/+-]+", s) and not OPERATIVE.search(s):
            continue
        return False
    return True


def classify(text):
    """(spdx id, None) when the whole file is one of the ten canonical texts, else (None, why):
    `extra_text-<id>` when a canonical text is in it with anything else, `UNCLASSIFIED` otherwise."""
    t = norm(text)
    seen = None
    for form, rx in TEMPLATE.items():
        spdx = form.split("~")[0]
        m = rx.search(t)
        if not m:
            continue
        seen = seen or spdx
        if any(OPERATIVE.search(v) for v in m.groupdict().values() if v):
            continue
        if t[m.end():].strip():
            continue
        if not _preamble_ok(t[:m.start()].split("\n"), spdx):
            continue
        return spdx, None
    return None, (f"extra_text-{seen}" if seen else "UNCLASSIFIED")


# ---- non-permissive markers -----------------------------------------------------------------

MARKERS = {
    "GPL": [r"\bgnu general public licen[cs]e\b", r"\bgnu gpl\b", r"\bgplv?-?[123](?:\.[0-9])?\b"],
    "LGPL": [r"\bgnu (?:lesser|library) general public licen[cs]e\b", r"\bgnu lgpl\b",
             r"\blgplv?-?[23](?:\.[0-9])?\b"],
    "AGPL": [r"\bgnu affero general public licen[cs]e\b", r"\bgnu agpl\b", r"\bagplv?-?[13](?:\.[0-9])?\b"],
    "MPL": [r"\bmozilla public licen[cs]e\b", r"\bmpl-?[12]\.[01]\b"],
    "EPL": [r"\beclipse public licen[cs]e\b", r"\bepl-[12]\.0\b"],
    "CDDL": [r"\bcommon development and distribution licen[cs]e\b", r"\bcddl\b"],
    "EUPL": [r"\beuropean union public licen[cs]e\b", r"\beupl\b"],
    "OSL": [r"\bopen software licen[cs]e\b", r"\bosl-[123]\.[01]\b"],
    "SSPL": [r"\bserver side public licen[cs]e\b", r"\bsspl\b"],
    "CC-BY-SA": [r"\bcc-by(?:-nc)?-sa\b", r"\battribution-?sharealike\b", r"\battribution-noncommercial-sharealike\b"],
    "CC-NC": [r"\bcc-by-nc\b", r"\battribution-noncommercial\b"],
    "BUSL": [r"\bbusiness source licen[cs]e\b", r"\bbusl\b"],
    "Commons-Clause": [r"\bcommons clause\b"],
}
MARKER_RX = {f: [re.compile(p) for p in ps] for f, ps in MARKERS.items()}


def markers(text):
    """The non-permissive families named anywhere in `text`, sorted."""
    t = " ".join(norm(text).split())
    return sorted(f for f, rxs in MARKER_RX.items() if any(r.search(t) for r in rxs))


# Creative Commons operative text: a CC licence or CC0 in full, not a mention of one
CC_FULL = [re.compile(p) for p in (
    r"\bcreative commons legal code\b", r"\bcc0 1\.0 universal\b", r"\bcreative commons corporation\b",
    r"\bwaive all of his or her\b", r"\bcreative commons attribution[-\w ]* [0-9.]+ international public licen[cs]e\b",
    r"\bstatement of purpose\b.*\bcreative commons\b", r"\bcreative commons\b.*\bstatement of purpose\b")]


def full_license_text(text):
    """True when `text` holds a recognisable full licence text: one of the ten canonical texts
    (anywhere in it) or Creative Commons / CC0 operative text. An attribution file that does is read
    as a licence text, so the ten-id rule never depends on a file's name."""
    t = norm(text)
    flat = " ".join(t.split())
    return any(rx.search(t) for rx in TEMPLATE.values()) or any(rx.search(flat) for rx in CC_FULL)


def counts_as_license(src, rel):
    """Whether a licence file satisfies `no_license_text`: any file but an attribution one, and an
    attribution one that holds a full licence text."""
    if not is_attribution(rel):
        return True
    with open(os.path.join(src, rel), errors="replace") as fh:
        return full_license_text(fh.read())


def scan(src, texts, allowed):
    """The problems of the licence files `texts` (relative to `src`) as "path:reason"; [] passes.
    A NOTICE or COPYRIGHT file is attribution unless it holds a full licence text
    ([`full_license_text`]): then it must be one of `allowed` like any licence file."""
    bad = []
    for rel in texts:
        with open(os.path.join(src, rel), errors="replace") as fh:
            text = fh.read()
        fams = markers(text)
        if fams:
            bad.append(f"{rel}:nonpermissive-{','.join(fams)}")
            continue
        if is_attribution(rel) and not full_license_text(text):
            continue
        spdx, why = classify(text)
        if spdx is None:
            bad.append(f"{rel}:{why}")
        elif spdx not in allowed:
            bad.append(f"{rel}:{spdx}")
    return bad
