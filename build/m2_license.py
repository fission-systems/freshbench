#!/usr/bin/env python3
"""The licence gate of an M2 corpus (docs/rfc-m2-corpus.md, CPP-7), fail closed.

Every file is first cleared of Unicode format characters (`strip_format`: zero-width spaces, soft
hyphens, bidi controls); a word mixing two scripts fails the file (`confusable`). Then:

* `is_license_file(rel)`: which files of a tree are licence files. A name whose stem is LICENSE,
  LICENCE, COPYING, UNLICENSE, NOTICE, COPYRIGHT, LEGAL or EULA, in any case, followed by a
  non-letter, `v<digit>` or the end (`COPYING3`, `COPYINGv2`, `LICENSE_GPL.txt`, `EULA.txt`; not
  `LicenseManager.cpp`); a name whose stem is a licence id (`gpl-3.0.txt`, `LGPL.txt`, `CC0`);
  anything under a `LICENSES/`, `LICENCES/`, `license/` or `licence/` directory of any case. A file
  with a programming-language source extension (`SOURCE_EXT`: C and C++, assembly, LLVM IR, Fortran,
  GPU kernels and shaders, scripting languages) or an image extension never is: source files are
  not scanned, so a GPL header inside a vendored `.cpp` is not seen.
* `classify(text)`: the one of CPP-7's ten SPDX ids whose canonical text (`build/m2_licenses/`) the
  whole file is, or why not. Both sides are normalised: Unicode compatibility forms, curly quotes and
  dashes, case, whitespace, list bullets and numbering, comment and Markdown decoration, URL schemes.
  What may vary is what the SPDX matching guidelines let vary here, and only as a name: copyright
  lines (`copyright_line`, whose holder must look like a name: `holder_ok`) and the holder lines that
  continue one, the title or SPDX line, the name slots (`<<var>>`: one of HOLDER_PHRASES or a holder
  named on a copyright line of the file; `slot_ok`) and Apache-2.0's appendix copyright lines
  (`<<copyright>>`). Anything else in
  the file fails: a second licence, an added restriction, a rider in a name, unknown prose.
* `markers(text)`: the non-permissive families named anywhere in the text by name, SPDX id or
  operative phrase (GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL, OSL, SSPL, CC-BY-SA, CC-NC, BUSL, Commons
  Clause, Elastic, PolyForm). A file with a marker fails whatever else it holds.
* `attribution_ok(text)`: a NOTICE or COPYRIGHT file may hold only copyright lines, holder lines,
  `All rights reserved`, "This product includes software developed (at|by) <name>" and a product
  title line (an allow-list), unless it holds a full licence text
  (`full_license_text`: a canonical text of the ten, or Creative Commons / CC0 operative text), which
  must then be one of the ten like any licence file.

`scan(src, texts, allowed)` applies them to the licence files of a tree. `scan_osi(src, texts, allowed)` is
the gate of a corpus under M1's OSI rule (m2-c, `"license_gate": "osi"`): the same, except that a file
naming an open-source family or OSI id passes and one naming a family that is not open fails. The C++ pilot's classifier
(`lang_pilot.classify`) is not used and not changed, so the pilots' verdicts stay reproducible.
"""
import os, re, unicodedata

HERE = os.path.dirname(os.path.abspath(__file__))
TEMPLATES = os.path.join(HERE, "m2_licenses")

STEM = re.compile(r"^(?:licen[cs]e|copying|unlicen[cs]e|notice|copyright|legal|eula)(?:(?![a-z])|v[0-9])", re.I)
ID_STEM = re.compile(
    r"^(?:(?:a|l)?gpl|mpl|epl|cddl|eupl|osl|sspl|busl|cc0|cc-by(?:-[a-z]+)*|mit(?:-0)?|apache|"
    r"bsd|0bsd|isc|zlib|bsl|boost|unlicense|wtfpl|artistic|mpl)(?:[-_ .]?v?[0-9][0-9.]*)?"
    r"(?:[-_](?:only|or[-_]later|clause|[0-9][0-9.]*|new|simplified|revised|modified|universal|"
    r"with|exception|llvm[-_]exception|no[-_]attribution))*\+?$", re.I)
SOURCE_EXT = (".c", ".cc", ".cpp", ".cxx", ".c++", ".cp", ".h", ".hh", ".hpp", ".hxx", ".h++", ".ipp",
              ".inl", ".tcc", ".ixx", ".cppm", ".m", ".mm", ".s", ".asm", ".py", ".go", ".rs", ".zig",
              ".java", ".kt", ".js", ".ts", ".cs", ".swift", ".sh", ".cmake",
              # more source languages (LLVM IR and TableGen, Fortran, MLIR, GPU kernels and shaders,
              # scripting languages): the m2-cpp audit found LLVM tests named `legal-*.ll` and a
              # Fortran test `copying.f90` read as licence files
              ".ll", ".td", ".mlir", ".f", ".f77", ".f90", ".f95", ".f03", ".f08", ".for", ".cu", ".cuh",
              ".cl", ".glsl", ".hlsl", ".metal", ".vert", ".frag", ".comp", ".geom", ".tesc", ".tese",
              ".wgsl", ".lua", ".rb", ".php", ".dart", ".scala", ".jsx", ".tsx", ".mjs",
              ".cjs", ".vue", ".ino", ".pyx", ".pxd", ".ps1", ".bat", ".nim", ".hs", ".ml", ".mli",
              # images, which hold no text to classify (`copyright.png`, `copyright.svg` icons)
              ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".webp", ".svg")
TEXT_EXT = (".txt", ".md", ".rst", ".html", ".htm", ".text", ".markdown", ".texi")
LICENSE_DIRS = {"licenses", "licences", "license", "licence"}


def is_license_file(rel):
    """True for a licence file at `rel`, a path relative to the tree."""
    parts = rel.replace(os.sep, "/").split("/")
    name = parts[-1]
    low = name.lower()
    if low.endswith(SOURCE_EXT):
        return False
    if any(p.lower() in LICENSE_DIRS for p in parts[:-1]):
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


def strip_format(text):
    """Unicode format characters (category Cf: zero-width spaces and joiners, soft hyphens, bidi
    controls) removed: invisible, they could split a word so that no rule sees it."""
    return "".join(ch for ch in text if unicodedata.category(ch) != "Cf")


def norm(text):
    """The text, line by line, normalised; lines joined with newlines."""
    return "\n".join(norm_line(l) for l in strip_format(text).splitlines())


def script(ch):
    try:
        return unicodedata.name(ch).split()[0]
    except ValueError:
        return "UNKNOWN"


HOMOGLYPH_SCRIPTS = {"LATIN", "CYRILLIC", "GREEK"}


def confusable(text):
    """True if a word mixes Latin, Cyrillic and Greek letters (a Cyrillic `е` in `License`): the
    shape of a homoglyph. Han, Hiragana and Katakana, which Japanese and Chinese names mix with each
    other and with Latin (`Acme株式会社`), are not; the micro sign (U+00B5, `µSoft`) is read as `u`."""
    t = unicodedata.normalize("NFKC", strip_format(text).replace("\u00b5", "u"))
    for word in re.findall(r"[^\W\d_]+", t):
        if len({script(ch) for ch in word} & HOMOGLYPH_SCRIPTS) > 1:
            return True
    return False


# ---- canonical texts ------------------------------------------------------------------------

SLOT = r"[^;:!?]{1,100}?"  # what a slot may hold is checked after the match (slot_ok, an allow-list)


def compile_template(text):
    """A canonical text with `<<var>>` slots and `[[...]]` optional parts, as a regex over `norm`."""
    t = norm(text)
    out, slot = [], 0
    for tok in re.split(r"(<<var>>|<<copyright>>|\[\[|\]\])", t):
        if tok == "<<var>>":
            out.append(f"(?P<v{slot}>{SLOT})")
            slot += 1
        elif tok == "<<copyright>>":  # one or more copyright lines (Apache-2.0's appendix notice)
            out.append(f"(?P<c{slot}>(?:copyright|\\(c\\))[^\\n]{{0,160}}(?:\\n[ \\t]*\\S[^\\n]{{0,160}}){{0,15}})")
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
# the same titles in the British spelling ("The MIT Licence"): a title names the text that follows,
# which must still be the canonical text (the m2-cpp audit found "The MIT Licence." failing MIT)
TITLES = {k: v | {t.replace("license", "licence") for t in v} for k, v in TITLES.items()}


# a name, a copyright line or a holder line never holds these: a rider in a name is a sentence
FUNCTION_WORDS = re.compile(
    r"\b(?:is|are|was|be|been|being|for|use|used|uses|using|only|no|not|never|nor|must|may|might|"
    r"shall|should|would|cannot|could|without|except|unless|if|provided|permitted|allowed|"
    r"forbidden|prohibited|licen[cs]ed|licen[cs]es?|terms?|conditions?|commercial|noncommercial|"
    r"military|fees?|payment|pay|paid|due|sell|sale|under|see|per|copies|copy|distribute|distribution|"
    r"modify|modified|purposes?|any|all|every|publish\w*|source|derivative|works?|agree\w*|grant\w*|"
    r"warrant\w*|liabl\w*|reserved?|"
    # restrictions phrased like a proper name ("Acme Proprietary Confidential", "Resale Disallowed, Inc.")
    r"proprietary|confidential|disallow\w*|exclusiv\w*|copyleft|resale|redistribut\w*|hobby\w*|"
    r"evaluation|trial)\b", re.I)
ABBREVIATION = re.compile(r"\b(?:inc|ltd|llc|co|corp|gmbh|ag|bv|plc|pty|jr|sr|dr|st|e\.v|s\.a|[a-z])\.")


URLISH = re.compile(r"\S+@\S+|\S*[\w-]\.(?:com|org|net|io|dev|edu|gov|info|me|de|fr|uk|cn|jp|ru)\b\S*")


def sentence_break(s):
    """A full stop followed by more text, abbreviations, initials, e-mail addresses and host names
    aside."""
    return bool(re.search(r"\.\s+\S", ABBREVIATION.sub(" ", URLISH.sub(" ", s))))


# The holder phrases the ten canonical texts and their common variants put in a name slot ("IN NO
# EVENT SHALL <slot> BE LIABLE", "Neither the name of <slot> nor the names of <slot> contributors").
# A slot must be one of these, or a holder named on a copyright line of the same file (alone or as
# "<holder> or contributors"): an allow-list, not a filter.
HOLDER_PHRASES = {
    "the authors or copyright holders", "the authors", "the author", "authors", "author",
    "the copyright holders", "the copyright holder", "copyright holders", "copyright holder",
    "the copyright owner", "the copyright owners", "copyright owner",
    "the copyright holders and contributors", "copyright holders and contributors",
    "the copyright holder or contributors", "the copyright holders or contributors",
    "copyright holder or contributors", "the copyright owner or contributors",
    "the copyright owners and contributors", "the copyright owner and contributors",
    "the contributors", "contributors", "the regents and contributors", "the regents",
    "the regents of the university of california", "the university of california",
    "the author and contributors", "the authors and contributors",
    "its", "their", "the", "any", "other", "isc", "[]", "{}",
}
CORPORATE = re.compile(r",\s*(?:inc|llc|ltd|l\.l\.c|gmbh|co|corp|s\.a|b\.v|pty ltd|ag|plc|e\.v)\.?(?=\s|$)")
YEARS = re.compile(r"^(?:(?:\d{4}(?:\s*-+\s*(?:\d{4}|present|\*))?|present)\s*[,-]?\s*)+")
REFERENCE = re.compile(r"\s*see (?:the )?(?:authors|contributors|copyright|notice)(?:\.\w+)?(?: file)?"
                       r"(?: for (?:the|a) (?:full )?list(?: of (?:authors|contributors))?)?\.?$")


def holder_ok(h):
    """A holder looks like a name, or a list of names separated by commas (`CWI, Jane Doe, and John
    Roe`): letters (any script), digits and `.&'-+/_@`, an e-mail address in `<>` or `()`, a URL in
    `()`, a corporate suffix after a comma (`, Inc.`); no empty list item, no other parenthesis, no
    spaced dash, no sentence break, no word of FUNCTION_WORDS anywhere in it."""
    h = CORPORATE.sub(" ", h.strip().rstrip("."))
    # an e-mail address is a name too: its local part, split on `-`, `_` and `.`, holds no such word
    for local in re.findall(r"([^<>()\s@]+)@[^<>()\s]+", h):
        if FUNCTION_WORDS.search(" ".join(re.split(r"[-_.+]", local))):
            return False
    h = re.sub(r"<[^<>\s]+@[^<>\s]+>", " ", h)
    h = re.sub(r"\((?:[^()\s]+@[^()\s]+|[^()\s]*[\w-]\.[a-z]{2,}[^()\s]*)\)", " ", h)
    if not h.strip():
        return True
    if sentence_break(h) or FUNCTION_WORDS.search(h) or re.search(r"\s-+\s|\s-+$|^-", h):
        return False  # a spaced dash starts a tail ("Foo - Redistribution Disallowed"); "Jean-Luc" is a name
    # every item of a comma-separated list is a name by the same rule (the m2-cpp audit: holder
    # lists such as "Lua.org, PUC-Rio" or "CWI, TU Munich, FSU Jena" failed whole licence texts)
    return all(re.fullmatch(r"[\w .&'@/+-]+", item) and item.strip()
               for item in (re.sub(r"^\s*and\s+", "", p) for p in h.split(",")))


def holder_names(h):
    """A holder and, for a list, each of its comma-separated names: the names a slot may take."""
    h = OPEN_TAIL.sub("", h).strip()
    items = [re.sub(r"^and\s+", "", p.strip()).strip().rstrip(".") for p in CORPORATE.sub("", h).split(",")]
    return {h} | ({i for i in items if i} if len(items) > 1 else set())


# the canonical texts' own unfilled placeholders
APPENDIX_PLACEHOLDER = {"[yyyy] [name of copyright owner]", "{yyyy} {name of copyright owner}",
                        "<year> <copyright holders>", "[year] [fullname]", "<year> <owner>"}


def copyright_holder(s):
    """The holder of a copyright line (`Copyright (c) <years> <holder>`, `(c) <holder>`, with an
    optional `All rights reserved` and a "see AUTHORS" reference), or None if `s` is not one. At
    most 160 characters."""
    if len(s) > 160:
        return None
    m = re.fullmatch(r"(?:copyright\b\s*(?:\(c\)\s*)?|\(c\)\s*)(.*)", s)
    if not m:
        return None
    rest = REFERENCE.sub("", m.group(1)).strip()
    rest = re.sub(r"[.,]?\s*all rights reserved\.?$", "", rest).strip()
    if rest in APPENDIX_PLACEHOLDER:  # a canonical text's own placeholder, unfilled
        return rest
    filled = re.fullmatch(r"\[(\d{4}(?:\s*-+\s*\d{4})?)\]\s*\[([^\[\]]+)\]", rest)  # "[2015] [Jane Doe]"
    if filled:
        return filled.group(2) if holder_ok(filled.group(2)) else None
    # several statements on one line, each led by its year: "2019 Jane Doe, 2021 John Roe"
    parts = [YEARS.sub("", p).strip().rstrip(".").strip() for p in re.split(r",\s*(?=\d{4}\b)", rest)]
    if all(holder_ok(OPEN_TAIL.sub("", p)) for p in parts):
        return parts[-1] if len(parts) == 1 else ", ".join(parts)
    return None


# a holder that visibly goes on to the next line ("Jane Doe and", "Jane Doe,"): only then is the next
# line a holder line too
OPEN_TAIL = re.compile(r"(?:,|\s+and|\s*&)$")


def is_open(holder):
    return bool(holder) and bool(OPEN_TAIL.search(holder))


def continuation(line, state):
    """The holder line that continues a copyright block. `state` is None outside a block, else
    whether the last line is open. Accepted after an open line, or, inside a block, when led by its
    own year ("2013 Jane Doe" under "Copyright 2011 Example Inc."). Returns (ok, new state)."""
    s = line.strip().rstrip(".")
    if state is not None and re.match(r"\d{4}\b", s):
        h = YEARS.sub("", s).strip()
        return (True, is_open(h)) if h and holder_ok(OPEN_TAIL.sub("", h)) else (False, None)
    if state is not True or not holder_ok(OPEN_TAIL.sub("", s)):
        return False, None
    return True, is_open(s)


def copyright_line(s):
    return copyright_holder(s) is not None


TITLE_WORD = re.compile(r"[^\W\d_]{3,}")
DEVELOPED = re.compile(r"this product includes software developed (?:at|by) (.+?)"
                       r"(?:\s*\(([^()\s]*[\w-]\.[a-z]{2,}[^()\s]*)\))?\.?")


def attribution_ok(text, allowed=()):
    """An attribution file (NOTICE, COPYRIGHT) may hold only (an allow-list):
    * blank and decoration lines;
    * copyright lines, `All rights reserved`, and holder lines continuing a copyright line that
      visibly goes on (ends with `,`, `and` or `&`);
    * `This product includes software developed (at|by) <name> (<url>).`, wrapped or not;
    * an SPDX line naming one of `allowed`;
    * a first line naming the product, when a copyright line follows it and shares a word with it.
    Anything else fails."""
    lines = [l.strip() for l in norm(text).split("\n")]
    spdx = {f"spdx-license-identifier: {a.lower()}" for a in allowed}
    first = next((i for i, l in enumerate(lines) if l), None)
    state, i = None, 0
    while i < len(lines):
        s = lines[i]
        if not s:
            state = None
        elif re.fullmatch(r"all rights reserved\.?", s) or s in spdx:
            state = None
        elif copyright_line(s):
            state = is_open(copyright_holder(s))
        elif continuation(s, state)[0]:
            state = continuation(s, state)[1]
        elif s.startswith("this product includes software developed"):
            for j in range(i, min(i + 3, len(lines))):
                if not lines[j]:
                    return False
                m = DEVELOPED.fullmatch(" ".join(lines[i:j + 1]))
                if m and holder_ok(m.group(1)):
                    i = j
                    break
            else:
                return False
            state = None
        elif i == first and holder_ok(s) and len(s.split()) <= 6:
            nxt = next((l for l in lines[i + 1:] if l), "")
            h = copyright_holder(nxt) if nxt else None
            if h is None or not set(TITLE_WORD.findall(s)) & set(TITLE_WORD.findall(h)):
                return False
        else:
            return False
        i += 1
    return True


def _preamble_ok(lines, spdx):
    """The lines before the canonical text: copyright statements (and the holder lines that
    continue one), `All rights reserved`, the licence's title or SPDX id line, blank lines. Nothing
    else. Returns the holders named (for the name slots), or None."""
    titles = TITLES.get(spdx, set()) | {f"spdx-license-identifier: {spdx.lower()}"}
    state = None
    holders = set()
    for line in lines:
        s = line.strip()
        if not s:
            state = None
            continue
        if s.rstrip(".") in titles or s in titles:
            state = None
            continue
        if re.fullmatch(r"all rights reserved\.?", s):
            state = None
            continue
        h = copyright_holder(s)
        if h is not None:
            state = is_open(h)
            if h:
                holders |= holder_names(h)
            continue
        ok, state = continuation(s, state)
        if ok:
            holders.add(OPEN_TAIL.sub("", s.rstrip(".")).strip())
            continue
        return None
    return holders


def block_ok(lines):
    """Apache-2.0's appendix notice: copyright lines, each possibly continued while it is open."""
    state = None
    for i, s in enumerate(lines):
        h = copyright_holder(s)
        if h is not None:
            state = is_open(h)
            continue
        ok, state = continuation(s, state)
        if i == 0 or not ok:
            return False
    return bool(lines)


def slot_ok(v, holders):
    """A name slot is one of HOLDER_PHRASES or a holder of this file's copyright lines. The holders
    passed holder_ok on their copyright lines, so a slot naming one is held to the same rules."""
    v = " ".join(v.split()).rstrip(".").strip()
    if v in HOLDER_PHRASES:
        return True
    for h in holders:
        for form in (h, f"the {h}", f"{h} or contributors", f"{h} and contributors",
                     f"{h} or its contributors", f"{h} and its contributors"):
            if v == form or v == form.rstrip("."):
                return True
    return False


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
        cblocks = [[l.strip() for l in v.split("\n") if l.strip()] for k, v in m.groupdict().items()
                   if v and k.startswith("c")]
        if not all(block_ok(b) for b in cblocks):
            continue
        if t[m.end():].strip():
            continue
        holders = _preamble_ok(t[:m.start()].split("\n"), spdx)
        if holders is None:
            continue
        holders |= {h for b in cblocks for l in b if (h := copyright_holder(l))}
        if not all(slot_ok(v, holders) for k, v in m.groupdict().items() if v and k.startswith("v")):
            continue
        return spdx, None
    return None, (f"extra_text-{seen}" if seen else "UNCLASSIFIED")


# ---- non-permissive markers -----------------------------------------------------------------

MARKERS = {
    "GPL": [r"\bgnu general public licen[cs]e\b", r"\bgnu gpl\b", r"\bgplv?-?[123](?:\.[0-9])?\b", r"\bgpl\b"],
    "LGPL": [r"\bgnu (?:lesser|library) general public licen[cs]e\b", r"\bgnu lgpl\b",
             r"\blgplv?-?[23](?:\.[0-9])?\b", r"\blgpl\b"],
    "AGPL": [r"\bgnu affero general public licen[cs]e\b", r"\bgnu agpl\b", r"\bagplv?-?[13](?:\.[0-9])?\b",
             r"\bagpl\b"],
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
    "Elastic": [r"\belastic licen[cs]e\b", r"\belv2\b"],
    "PolyForm": [r"\bpolyform\b"],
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
        if confusable(text):
            bad.append(f"{rel}:confusable_text")
            continue
        fams = markers(text)
        if fams:
            bad.append(f"{rel}:nonpermissive-{','.join(fams)}")
            continue
        if is_attribution(rel) and not full_license_text(text):
            if not attribution_ok(text, allowed):
                bad.append(f"{rel}:attribution_with_terms")
            continue
        spdx, why = classify(text)
        if spdx is None:
            bad.append(f"{rel}:{why}")
        elif spdx not in allowed:
            bad.append(f"{rel}:{spdx}")
    return bad


# ---- M1's OSI rule (m2-c: `"license_gate": "osi"` in rule.json, docs/rfc-m2-corpus.md 6.1) ---------

# Families of MARKERS that are open-source licences: under M1's rule their binaries ship with their
# sources (copyleft), so a file naming one passes. The others of MARKERS are not open-source
# licences (no commercial or service use, a field-of-use rider) and fail.
OPEN_FAMILIES = ("GPL", "LGPL", "AGPL", "MPL", "EPL", "CDDL", "EUPL", "OSL", "CC-BY-SA")
NOT_OPEN = tuple(f for f in MARKERS if f not in OPEN_FAMILIES)
# M1's OSI ids that are neither one of the ten canonical texts nor a family of MARKERS, by the name
# or clause their texts carry. A file naming one passes when the rule allows that id.
OSI_NAMES = {
    "Artistic-2.0": [r"\bartistic licen[cs]e 2\.0\b"],
    "NCSA": [r"\buniversity of illinois ?/ ?ncsa open source licen[cs]e\b"],
    "UPL-1.0": [r"\buniversal permissive licen[cs]e\b"],
    "ECL-2.0": [r"\beducational community licen[cs]e\b"],
    "MS-PL": [r"\bmicrosoft public licen[cs]e\b"],
    "MulanPSL-2.0": [r"\bmulan permissive software licen[cs]e\b"],
    "BSD-3-Clause-Clear": [r"\bno express or implied licen[cs]es to any party's patent rights are granted by this licen[cs]e\b"],
}
OSI_RX = {k: [re.compile(p) for p in ps] for k, ps in OSI_NAMES.items()}


def osi_names(text):
    """The ids of OSI_NAMES that `text` names, sorted."""
    t = " ".join(norm(text).split())
    return sorted(k for k, rxs in OSI_RX.items() if any(r.search(t) for r in rxs))


def scan_osi(src, texts, allowed):
    """The licence gate under M1's OSI rule: (problems as "path:reason", the licences the files
    name or are). [] passes. Fail closed, like `scan`, with copyleft admitted:
    * a `confusable` file fails;
    * a file naming a family that is not open (NOT_OPEN: SSPL, CC-NC, BUSL, Commons Clause, Elastic,
      PolyForm) fails, whatever else it names;
    * a file naming an open family (OPEN_FAMILIES) or an id of OSI_NAMES that is in `allowed` passes,
      and what it names is recorded;
    * any other file is read as `scan` reads it: an attribution file against the allow-list, any
      other one must be one of the ten canonical texts (`classify`) and in `allowed`. An unknown text
      fails (`UNCLASSIFIED`).
    Naming a licence is a weaker test than `classify`'s whole-text match: a GPL text with an added
    restriction passes. Every file's names are kept with the verdict, and the files themselves ship
    with the corpus, so that is checked again before publication."""
    bad, seen = [], set()
    for rel in texts:
        with open(os.path.join(src, rel), errors="replace") as fh:
            text = fh.read()
        if confusable(text):
            bad.append(f"{rel}:confusable_text")
            continue
        fams = markers(text)
        closed = [f for f in fams if f in NOT_OPEN]
        if closed:
            bad.append(f"{rel}:not_open-{','.join(closed)}")
            continue
        named = fams + [k for k in osi_names(text) if k in allowed]
        if named:
            seen.update(named)
            continue
        if is_attribution(rel) and not full_license_text(text):
            if not attribution_ok(text, allowed):
                bad.append(f"{rel}:attribution_with_terms")
            continue
        spdx, why = classify(text)
        if spdx is None:
            bad.append(f"{rel}:{why}")
        elif spdx not in allowed:
            bad.append(f"{rel}:{spdx}")
        else:
            seen.add(spdx)
    return bad, sorted(seen)
