#!/usr/bin/env python3
"""The M2 licence gate `osi-v1`: every OSI-approved licence, copyleft included, fail closed.

A rule selects it with `"license_gate": "osi-v1"` in its `rule.json`. A rule without the key, or
with `"cpp7"`, keeps CPP-7's gate (`m2_license.scan`, the ten permissive ids), unchanged, so the
verdicts `m2-cpp` (r1) made with it stay reproducible. `gate(rule)` names the gate of a rule and
refuses any other value.

Source of truth: the SPDX License List at the tag pinned in ci/pins.env (`SPDX_LICENSE_LIST_*`),
written by build/m2_spdx_import.py into `m2_licenses/spdx-osi-v1.json`: every licence with
`isOsiApproved: true`, its matching template and standard header, every licence exception, and the
matching guidelines' equivalent words. Owner decision of 2026-12-21: M2 accepts every OSI-approved
licence; SSPL, BUSL, Commons Clause, Elastic, PolyForm, CC-NC and anything with a field-of-use
rider stay out.

What a licence file must be (`classify`): a sequence of whole SPDX texts, nothing else but glue.

* **Parts.** The whole text of an OSI licence (its SPDX template), its standard header, or an SPDX
  exception text, matched over `m2_license.norm` (SPDX matching guidelines: case, whitespace,
  quotes, dashes, bullets, comment decoration, URL schemes) plus the guidelines' equivalent words
  (`licence`/`license`, `copyright owner`/`copyright holder`, ...). A template's variable text is
  constrained (`Template`): a word choice the template lists is taken as listed; a free name
  (`.+`) must look like a name (`holder_ok`: no word of `m2_license.FUNCTION_WORDS`, no sentence),
  the copyright variable must hold copyright lines, list bullets are short tokens. Deprecated ids
  (`GPL-2.0`, ...) are not matched (their text is their successor's); a text several ids share
  (`GPL-2.0-only`, `GPL-2.0-or-later`) is recorded with all of them.
* **Exceptions.** An exception text right after a licence text makes the part `<id> WITH <exc>`
  (`Apache-2.0 WITH LLVM-exception`, `Apache-2.0 WITH Swift-exception`); alone it is recorded as
  the exception. An exception only adds permissions to a licence.
* **Glue** (the text outside the parts, line by line or paragraph by paragraph): blank lines;
  copyright statements and the holder lines that continue one; `All rights reserved`; a title
  naming a licence or exception of the file's parts; an `SPDX-License-Identifier` line whose whole
  expression is OSI licences and SPDX exceptions; a bare URL; a statement that the work is
  licensed under named OSI licences (`licensed under either of ... at your option`, `dual licensed
  under the MIT or Apache-2.0 licenses`), every one of them named by its SPDX id, SPDX name or an
  alias of `ALIASES`; Rust's contribution sentence; `see <file>`. Anything else fails the file:
  unknown prose, an added restriction, a rider in a name, a licence not on the OSI list.
* **Trailer** (only after the last part, only where the glue above fails): where code came from
  (`Portions of <name> may have been adapted from <name> and/or <name>.`) and a copyright line
  labelled with a version range (`<name> 1.8.1 to <name> 57.1 © 1995-2016 <holder>`), the form
  ICU4X's crates print after Unicode-3.0 (`trailer_line`).
* **Statement files** (a file of at most `POINTER_MAX` characters without parts, only where the glue
  above fails): a bare SPDX expression (`MIT OR Apache-2.0`), the choice sentence (`You may use this
  code under the terms of either license.`), and Rust's COPYRIGHT forms (`Copyrights in the <name>
  project are retained by their contributors.`, `Except as otherwise noted ..., <name> is licensed
  under: <licence> <LICENSE-file> or <url>, ... at your option.`; `pointer_ids`). Such a file names
  texts and holds none: it passes only if every licence and exception it names has a passing whole
  text or standard header in its own directory (`pointer_text_missing-<id>` otherwise). A file the
  glue above passes is read exactly as before.
* **Non-OSI families** (`m2_license.markers`: SSPL, BUSL, Commons Clause, Elastic, PolyForm,
  CC-NC, CC-BY-SA) named anywhere outside the OSI texts fail the file with `not_osi-<family>`
  (EUPL-1.2 and CAL-1.0 name CC-BY-SA in their own texts); a confusable text fails before anything.

An attribution file (NOTICE, COPYRIGHT; `m2_license.is_attribution`) is read with the same parts
and glue, plus attribution lines (`attribution_line`): the project title, "Please visit ...",
"This product includes software developed by ...", "This product contains <what>" where <what>
holds no restricting word, `LICENSE (<OSI licence>):` and `HOMEPAGE:` list items, and the fixed
pointer to per-component licence files of Apple's and Netty's NOTICE files. Its terms stay the
licence's (Apache-2.0 section 4(d): a NOTICE does not modify the licence), but it is still read
fail closed.

`scan(src, texts)` returns (problems, record): problems as "path:reason" ([] passes), and the
record of what was found (`expressions`: per file, the SPDX expression of every part; `ids`: every
licence and exception id; `copyleft`: the ids that are not in `PERMISSIVE`, for which the corpus
must ship the corresponding source, see corpus/AGENTS.md). Which files are licence files is
`m2_license.is_license_file` under both gates. `lang_pilot.classify` is not used.
"""
import functools
import json
import os
import re
import sys

import m2_license as L

DATA_PATH = os.path.join(L.TEMPLATES, "spdx-osi-v1.json")
with open(DATA_PATH, encoding="utf-8") as _fh:
    DATA = json.load(_fh)

GATES = ("cpp7", "osi-v1")
OSI = frozenset(DATA["licenses"])
EXCEPTIONS = frozenset(DATA["exceptions"])
_BY_LOWER = {i.lower(): i for i in OSI | EXCEPTIONS}

# The GitHub search keys (`license:<key>`, github/choosealicense.com `_licenses/` at 08dc3d0e) whose
# `spdx_id` is OSI-approved in the pinned list, and `other`, GitHub's key for a licence it does not
# identify (`spdx_id` NOASSERTION; dual `MIT OR Apache-2.0` trees are mostly that): the screen's
# licence gate decides those. A rule under `osi-v1` copies this map into `candidates.licenses`.
# CC0-1.0, CC-BY-4.0, CC-BY-SA-4.0, BSD-4-Clause, GFDL-1.3, ODbL-1.0, Vim and WTFPL are not OSI.
GITHUB_OSI_LICENSES = {
    "0bsd": "0BSD", "afl-3.0": "AFL-3.0", "agpl-3.0": "AGPL-3.0", "apache-2.0": "Apache-2.0",
    "artistic-2.0": "Artistic-2.0", "blueoak-1.0.0": "BlueOak-1.0.0",
    "bsd-2-clause-patent": "BSD-2-Clause-Patent", "bsd-2-clause": "BSD-2-Clause",
    "bsd-3-clause": "BSD-3-Clause", "bsl-1.0": "BSL-1.0",
    "cecill-2.1": "CECILL-2.1", "cern-ohl-p-2.0": "CERN-OHL-P-2.0", "cern-ohl-s-2.0": "CERN-OHL-S-2.0",
    "cern-ohl-w-2.0": "CERN-OHL-W-2.0", "ecl-2.0": "ECL-2.0", "epl-1.0": "EPL-1.0", "epl-2.0": "EPL-2.0",
    "eupl-1.1": "EUPL-1.1", "eupl-1.2": "EUPL-1.2", "gpl-2.0": "GPL-2.0", "gpl-3.0": "GPL-3.0",
    "isc": "ISC", "lgpl-2.1": "LGPL-2.1", "lgpl-3.0": "LGPL-3.0", "lppl-1.3c": "LPPL-1.3c",
    "mit-0": "MIT-0", "mit": "MIT", "mpl-2.0": "MPL-2.0", "ms-pl": "MS-PL", "ms-rl": "MS-RL",
    "mulanpsl-2.0": "MulanPSL-2.0", "ncsa": "NCSA", "ofl-1.1": "OFL-1.1", "osl-3.0": "OSL-3.0",
    "postgresql": "PostgreSQL", "unlicense": "Unlicense", "upl-1.0": "UPL-1.0", "zlib": "Zlib",
    "other": "NOASSERTION",
}
# GitHub keys that are not OSI-approved, kept so that a test sees the whole key list is decided
GITHUB_NOT_OSI = ("bsd-3-clause-clear", "bsd-4-clause", "cc-by-4.0", "cc-by-sa-4.0", "cc0-1.0",
                  "gfdl-1.3", "odbl-1.0", "vim", "wtfpl")
# OSI licences with no reciprocal (copyleft) obligation for a binary: the corpus ships their
# licence texts. Every other OSI id (GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL, OSL, MS-RL, CECILL,
# CERN-OHL-S/W, ...) is `copyleft` in the record, conservatively: the corpus ships the
# corresponding source with the binary. An allow-list, so a new id is copyleft until listed.
PERMISSIVE = frozenset({
    "0BSD", "AAL", "AFL-1.1", "AFL-1.2", "AFL-2.0", "AFL-2.1", "AFL-3.0", "Apache-1.1", "Apache-2.0",
    "Artistic-2.0", "BlueOak-1.0.0", "BSD-1-Clause", "BSD-2-Clause", "BSD-2-Clause-Patent",
    "BSD-3-Clause", "BSD-3-Clause-LBNL", "BSD-3-Clause-Open-MPI", "BSD-ask-to-endorse", "BSL-1.0",
    "CERN-OHL-P-2.0", "CNRI-Python", "CNRI-Python-GPL-Compatible", "curl", "ECL-1.0", "ECL-2.0",
    "EFL-1.0", "EFL-2.0", "Entessa", "Fair", "HPND", "ICU", "Intel", "ISC", "Jam", "LPL-1.0", "LPL-1.02",
    "MirOS", "MIT", "MIT-0", "MIT-Modern-Variant", "MS-PL", "MulanPSL-2.0", "Multics", "NCSA", "NTP",
    "OLDAP-2.8", "PHP-3.0", "PHP-3.01", "PostgreSQL", "Python-2.0", "Python-2.0.1", "UCL-1.0",
    "Unicode-3.0", "Unicode-DFS-2016", "Unlicense", "UPL-1.0", "W3C", "W3C-20150513", "Xnet", "Zlib",
    "ZPL-2.0", "ZPL-2.1",
})
# Non-OSI families of `m2_license.MARKERS`: named anywhere, they fail the file. The copyleft
# families (GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL, OSL) are OSI licences and are read as texts.
NOT_OSI_FAMILIES = ("SSPL", "CC-BY-SA", "CC-NC", "BUSL", "Commons-Clause", "Elastic", "PolyForm")


def gate(rule):
    """The licence gate a rule names: `cpp7` (absent: CPP-7, m2-cpp r1) or `osi-v1`."""
    g = rule.get("license_gate", "cpp7")
    if g not in GATES:
        raise SystemExit(f"unknown license_gate {g!r}: one of {', '.join(GATES)}")
    return g


# ---- normalisation: m2_license.norm, then the SPDX equivalent words -----------------------------

def _equivalents():
    rules = []
    for group in DATA["equivalent_words"]:
        canon = group[0].lower()
        for w in group[1:]:
            w = w.lower()
            if w == "&":
                rules.append((re.compile(r"(?<=\s)&(?=\s)"), canon))
            else:
                rules.append((re.compile(r"\b" + r"\s+".join(map(re.escape, w.split())) + r"\b"), canon))
    return rules


EQUIVALENT = _equivalents()


MD_ESCAPE = re.compile(r"\\([\\`*_{}\[\]()#+.!<>-])")  # a Markdown escape (`a\)`, `\*`) is its character
LINE_END_BULLET = re.compile(r"(?<!\S)(?:\(?[0-9]{1,2}[.)]|\((?!c\))[a-z]\)|[*•])$", re.M)


def norm(text):
    """`m2_license.norm`, plus: list numbering at the end of a line removed as `norm_line` removes it
    inside one (a text wrapped before "(2)" and a template that is not are the same text); braces
    read as brackets (`{yyyy}`, `[yyyy]`); Markdown escapes undone; every equivalent word replaced by
    the first of its group."""
    text = MD_ESCAPE.sub(r"\1", text)
    t = LINE_END_BULLET.sub("", L.norm(text)).replace("{", "[").replace("}", "]")
    for rx, canon in EQUIVALENT:
        t = rx.sub(canon, t)
    return t


# ---- names ----------------------------------------------------------------------------------

def _holder_ok_flat(h):
    """`m2_license.holder_ok` (which reads a comma-separated list, #280), also for a list separated
    by semicolons."""
    items = h.split(";")
    return all(i.strip() and L.holder_ok(i) for i in items)


def holder_ok(h):
    """`m2_license.holder_ok`, also for a name with a parenthetical that is itself a name, handle, e-mail
    address or URL (`Jane Doe (jdoe)`, `Victor Zverovich and [fmt] contributors`). Still no word of
    FUNCTION_WORDS, no sentence."""
    h = h.strip().rstrip(".").strip()
    if not h:
        return False
    h = re.sub(r"<([^<>@]*)>", r" \1 ", h)  # `<guelfey at gmail dot com>`: an obfuscated address
    inner = re.findall(r"\(([^()\[\]]*)\)|\[([^()\[\]]*)\]", h)
    if any(not _holder_ok_flat(a or b) for a, b in inner):
        return False
    flat = re.sub(r"\([^()\[\]]*\)|\[[^()\[\]]*\]", " ", h)
    if re.search(r"[()\[\]]", flat):
        return False
    return _holder_ok_flat(" ".join(flat.split()) or "x")


PLACEHOLDERS = L.APPENDIX_PLACEHOLDER | {" ".join(norm(p).split()) for p in L.APPENDIX_PLACEHOLDER} | {
    "<year> <copyright holders>", "<year> <owner>", "<year> <copyright holder>", "yyyy name of author",
    "<year> <owner>."}


def copyright_holder(s):
    """`m2_license.copyright_holder` with this module's `holder_ok`: the holder of a copyright line,
    or None. Also `Portions copyright ...`, `SPDX-FileCopyrightText: ...` and several statements on
    one line (`Copyright 2012 A. Portions copyright 2009 B.`)."""
    if len(s) > 240:
        return None
    s = re.sub(r"^spdx-filecopyrighttext:\s*", "", s)
    s = re.sub(r"^(?:some )?(?:parts |portions )?(?:of )?(?:the )?(?:original work |modified work |original |"
               r"modifications )?(?=copyright|\(c\))", "", s)
    several = re.split(r"(?<=[.;])\s+(?=(?:some )?(?:parts |portions )?(?:copyright\b|\(c\)))", s)
    if len(several) > 1:
        hs = [copyright_holder(x) for x in several]
        return None if any(h is None for h in hs) else ", ".join(h for h in hs if h)
    return _one_copyright(s)


def _one_copyright(s):
    m = re.fullmatch(r"(?:copyright\b\s*(?:\(c\)\s*)?|\(c\)\s*)(.*)", s)
    if not m:
        return None
    rest = L.REFERENCE.sub("", m.group(1)).strip()
    rest = re.sub(r"[.,]?\s*all rights reserved\.?$", "", rest).strip()
    if rest in PLACEHOLDERS or not rest:
        return rest
    filled = re.fullmatch(r"\[(\d{4}(?:\s*-+\s*\d{4})?)\]\s*\[([^\[\]]+)\]", rest)
    if filled:
        return filled.group(2) if holder_ok(filled.group(2)) else None
    parts = [L.YEARS.sub("", p).strip().rstrip(".").strip() for p in re.split(r",\s*(?=\d{4}\b)", rest)]
    if all((not p) or holder_ok(L.OPEN_TAIL.sub("", p)) for p in parts):
        return ", ".join(p for p in parts if p)
    return None


def continuation(line, state):
    """A holder line continuing the copyright statement just above (`state` is not None): a
    copyright line wrapped after any word (`... (c) 2009 The Go` / `Authors. All rights reserved.`),
    or a year-led statement. The line must still be a name (`holder_ok`)."""
    s = re.sub(r"[.,]?\s*all rights reserved\.?$", "", line.strip()).strip().rstrip(".")
    if state is None:
        return False, None
    if re.match(r"\d{4}\b", s):
        h = L.YEARS.sub("", s).strip()
        return (True, L.is_open(h)) if h and holder_ok(L.OPEN_TAIL.sub("", h)) else (False, None)
    if not s or not holder_ok(L.OPEN_TAIL.sub("", s)):
        return False, None
    return True, L.is_open(s)


# ---- templates ------------------------------------------------------------------------------

TOKEN = re.compile(r'<<beginOptional>>|<<endOptional>>|'
                   r'<<var;name="(?P<name>[^"]*)";original="(?P<orig>.*?)";match="(?P<match>.*?)">>', re.S)
SENT = re.compile(r"\x01(\d+)\x01")
BULLET = r"(?>(?:\(?(?:[0-9]{1,3}(?:\.[0-9]{1,3})*[.):]?|(?:[a-z]|[ivx]{1,5})[.):])|[-*•§])(?=\s))?"
NAME = r"[^;:!?\x01]"
# a match pattern of a template variable with a wildcard: `.+`, `.*`, `.{m,n}`, `.?`
WILD = re.compile(r"(?<!\\)\.(\+|\*|\?|\{(\d*),(\d*)\})")


# The Free Software Foundation's postal addresses, past and present, as the GNU texts print
# them: the template's `.{54,64}` admits any text, this gate only the FSF's addresses.
FSF_ADDRESSES = ("51 Franklin Street, Fifth Floor, Boston, MA 02110-1301, USA",
                 "51 Franklin St, Fifth Floor, Boston, MA 02110-1301, USA",
                 "59 Temple Place, Suite 330, Boston, MA 02111-1307, USA",
                 "675 Mass Ave, Cambridge, MA 02139, USA")
FSF_ADDRESS = "(?>" + "|".join(r"[\s,-]*+".join(re.findall(r"[a-z0-9]+", a.lower())) for a in FSF_ADDRESSES) + ")"


class Template:
    """One SPDX template as a regex over `norm`, with the checks of its variable text."""

    def __init__(self, ident, kind, text):
        self.ident, self.kind = ident, kind
        self.slots = {}  # group name -> ("name"|"copyright", original, may_be_empty)
        self.source, self.anchor = self._compile(text)
        self._regex = None

    @property
    def regex(self):
        """Compiled on first use: most templates are never tried (`anchor`)."""
        if self._regex is None:
            self._regex = re.compile(self.source, re.I)
        return self._regex

    def _var(self, name, orig, match, k):
        p = match.replace('\\"', "'").replace('"', "'")
        if name == "freeSoftwareFoundationAddress":
            return FSF_ADDRESS
        if p == ".{0,20}" and (name.lower().startswith("bullet") or len(L.norm_line(orig)) <= 4):
            return BULLET
        if name.lower() == "copyright" or p == ".{0,5000}":
            # whole lines, at most 20 of 200 characters, the last one possibly cut by the text
            # that follows (`Copyright <<var>>` ends on its own line in every template)
            g = f"c{k}"
            self.slots[g] = ("copyright", norm(orig), True)
            return f"(?P<{g}>(?:[^\\n]{{0,200}}\\n){{0,20}}?[^\\n]{{0,200}}?)"
        out, last, n = [], 0, 0
        for m in WILD.finditer(p):
            out.append(p[last:m.start()])
            q = m.group(1)
            lo, hi = (1, 150) if q == "+" else (0, 150) if q in ("*", "?") else (
                int(m.group(2) or 0), min(int(m.group(3) or 150), 150))
            g = f"n{k}_{n}"
            self.slots[g] = ("name", norm(orig), lo == 0)
            out.append(f"(?P<{g}>{NAME}{{{lo},{hi}}}?)")
            last, n = m.end(), n + 1
        out.append(p[last:])
        rx = "".join(out)
        try:
            re.compile(rx)
        except re.error:  # not a pattern this engine reads: only the original text is accepted
            return self._literal(norm(orig))
        return f"(?:{rx})"

    @staticmethod
    def _literal(chunk):
        """Words joined by whitespace; a word's final full stop may be missing (`... to your work`
        for `... to your work.`): a missing full stop is not a different licence."""
        words = chunk.split()
        return r"\s++".join(re.escape(w[:-1]) + r"\.?" if len(w) > 1 and w.endswith(".") else re.escape(w)
                           for w in words)

    def _compile(self, text):
        toks = []

        def keep(m):
            toks.append(m)
            return f" \x01{len(toks) - 1}\x01 "

        t = norm(TOKEN.sub(keep, text))
        pieces, anchors, depth = [], [], 0
        for i, part in enumerate(SENT.split(t)):
            if i % 2 == 0:
                if part.split():
                    pieces.append(self._literal(part))
                    if depth == 0:
                        anchors.append(" ".join(part.split()))
                continue
            m = toks[int(part)]
            tok = m.group(0)
            if tok == "<<beginOptional>>":
                pieces.append("(?:")
                depth += 1
            elif tok == "<<endOptional>>":
                pieces.append(")?")
                depth -= 1
            else:
                pieces.append(self._var(m.group("name"), m.group("orig"), m.group("match"), int(part)))
        # a name variable that ends the text (`... Free Software Foundation, Inc., <<var>> .`)
        # runs to the end of its line: lazy, it would stop at its shortest length
        last = pieces[-2] if len(pieces) > 1 and pieces[-1] == r"\." else pieces[-1] if pieces else ""
        tail = r"(?=[^\S\n]*+\.?[^\S\n]*+(?:\n|(?![\s\S])))" if "(?P<n" in last else ""
        rx = ""
        for p in pieces:
            if rx and not rx.endswith("(?:") and p != ")?":
                rx += r"\s*+"
            rx += p
            if p is last and tail:
                rx += tail
        if rx.endswith(r"\."):
            rx += "?"
        if rx.startswith(("(?:", "(?P<c")):  # a text that may start with a title or copyright lines
            rx = r"(?:(?<=\n)|(?<![\s\S]))" + rx  # starts at a line start
        anchor = max(anchors, key=len) if anchors else ""
        return rx, anchor

    def slot_ok(self, m, holders):
        for g, (kind, orig, empty) in self.slots.items():
            v = m.group(g)
            if v is None:
                continue
            v = " ".join(v.split())
            if kind == "copyright":
                if not copyright_block_ok(m.group(g), orig, self.ident, holders):
                    return False
            elif not name_ok(v, orig, empty, holders):
                return False
        return True


def copyright_block_ok(v, orig, ident, holders):
    """The copyright variable: empty, its own placeholder, or glue (`glue_ok`: copyright lines,
    holder lines continuing one, `All rights reserved`, a title of the template's licence). In a
    template that prints `Copyright` before the variable, the first line is read with it."""
    if not v.strip() or " ".join(v.split()) == " ".join(orig.split()).rstrip(".").strip() \
            or " ".join(v.split()) == " ".join(orig.split()):
        return True
    lines = v.split("\n")
    if not re.match(r"\s*(?:copyright|\(c\))", orig):
        lines[0] = "copyright " + lines[0]
    return glue_ok(lines, {ident}, set(), False, holders)


def name_ok(v, orig, empty, holders):
    v = v.strip().rstrip(".").strip()
    if not v:
        return empty or not orig
    if v == orig.strip().rstrip(".").strip() or v in L.HOLDER_PHRASES or L.slot_ok(v, holders):
        return True
    return holder_ok(v)


def _alternatives(p):
    """The literal texts a variable's match pattern lists (`a|b`, `(a)|(b)`, `()|( of the theme)`),
    or None when the pattern is not a plain list of texts."""
    if re.search(r"(?<!\\)[\[\]{}*+?^$.]|\\[sSwWdDbB]", p):
        return None
    alts = [re.sub(r"\\(.)", r"\1", re.sub(r"(?<!\\)[()]", "", a)) for a in re.split(r"(?<!\\)\|", p)]
    return alts


def _expand(text, limit=8):
    """A template whose listed-text variable is glued to the text around it (`gnu.org/<<var:
    philosophy|licenses>>/why-not-lgpl.html`, `forms<<var: |of the theme>>,`) as one text per
    choice, so that normalisation (URLs, quotes) sees each choice in its place."""
    for m in TOKEN.finditer(text):
        if not m.group("name"):
            continue
        before, after = text[m.start() - 1:m.start()], text[m.end():m.end() + 1]
        if not ((before and not before.isspace()) and (after and not after.isspace())) and not before == ":":
            continue
        alts = _alternatives(m.group("match").replace('\\"', '"'))
        if alts is None:
            continue
        out = []
        for a in alts:
            out.extend(_expand(text[:m.start()] + a + text[m.end():], limit))
        return out[:limit]
    return [text]


@functools.lru_cache(maxsize=None)
def templates():
    """Every template, built on first use: a `cpp7` screen never pays for them. Python 3.11 or
    later: atomic groups and possessive quantifiers bound the matching work."""
    if sys.version_info < (3, 11):
        raise SystemExit("the osi-v1 licence gate needs Python 3.11 or later")
    out = []
    for ident, lic in sorted(DATA["licenses"].items()):
        if lic["deprecated"]:
            continue
        out.extend(Template(ident, "license", t) for t in _expand(lic["template"]))
        if lic["header"]:
            out.extend(Template(ident, "header", t) for t in _expand(lic["header"]))
    for ident, exc in sorted(DATA["exceptions"].items()):
        if not exc["deprecated"]:
            out.extend(Template(ident, "exception", t) for t in _expand(exc["template"]))
    for ident, text in LOCAL_HEADERS:
        out.append(Template(ident, "header", text))
    return out


# Standard notices of an OSI licence that the SPDX list does not carry as its header (FreshBench's
# additions, each the notice as its licensor publishes it, with the licensor a name variable):
# the ASF's source header and the form Apple's and Netty's NOTICE files use.
_APACHE_TAIL = ('you may not use this file except in compliance with the License. You may obtain a copy of '
                'the License at<<beginOptional>>:<<endOptional>> http://www.apache.org/licenses/LICENSE-2.0 Unless '
                'required by applicable law or agreed to in writing, software distributed under the License is '
                'distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or '
                'implied. See the License for the specific language governing permissions and limitations under '
                'the License.')
LOCAL_HEADERS = (
    ("Apache-2.0", 'Licensed to <<var;name="asf";original="the Apache Software Foundation (ASF)";match=".+">> '
                   'under one or more contributor license agreements. See the NOTICE file distributed with this '
                   'work for additional information regarding copyright ownership. <<var;name="licensor";'
                   'original="The ASF";match=".+">> licenses this file to you under the Apache License, Version 2.0 '
                   '(the "License"); ' + _APACHE_TAIL),
    ("Apache-2.0", '<<var;name="licensor";original="The Project";match=".+">> licenses this file to you under the '
                   'Apache License, version 2.0 (the "License"); ' + _APACHE_TAIL),
)


# ---- glue -----------------------------------------------------------------------------------

def _names():
    """Every way a file may name an OSI licence or an exception: SPDX id, SPDX name, and ALIASES."""
    out = {}
    for ident, d in list(DATA["licenses"].items()) + list(DATA["exceptions"].items()):
        for n in (ident, d["name"]):
            n = " ".join(norm(n).split()).rstrip(".")
            out.setdefault(n, set()).add(ident)
            if n.startswith("the "):
                out.setdefault(n[4:], set()).add(ident)
    for alias, ident in ALIASES.items():
        out.setdefault(alias, set()).add(ident)
    return out


# Common names of OSI licences that are neither an SPDX id nor an SPDX name. Each names one
# licence; a family name without a version (`GPL`, `BSD`) is not one: it may be a non-OSI version.
ALIASES = {
    "mit": "MIT", "mit license": "MIT", "the mit license": "MIT", "mit license (mit)": "MIT", "expat": "MIT",
    "the mit license (mit)": "MIT", "mit license (expat)": "MIT", "expat license": "MIT",
    "apache license, version 2.0": "Apache-2.0", "apache license version 2.0": "Apache-2.0",
    "apache license v2.0": "Apache-2.0", "apache license 2": "Apache-2.0", "apache 2.0": "Apache-2.0",
    "apache 2": "Apache-2.0", "apache-2": "Apache-2.0", "apache v2": "Apache-2.0", "apache v2.0": "Apache-2.0",
    "apache 2.0 license": "Apache-2.0", "apache license, version 2": "Apache-2.0",
    "apache license, v2.0": "Apache-2.0", "apache software license 2.0": "Apache-2.0",
    "apache license (version 2.0)": "Apache-2.0",
    "bsd-2": "BSD-2-Clause", "bsd-3": "BSD-3-Clause", "bsd 2": "BSD-2-Clause", "bsd 3": "BSD-3-Clause",
    "bsd 2-clause license": "BSD-2-Clause", "bsd-2-clause license": "BSD-2-Clause", "bsd 2-clause": "BSD-2-Clause",
    "simplified bsd license": "BSD-2-Clause", "bsd 3-clause license": "BSD-3-Clause", "bsd 3-clause": "BSD-3-Clause",
    "bsd-3-clause license": "BSD-3-Clause", "new bsd license": "BSD-3-Clause", "revised bsd license": "BSD-3-Clause",
    "modified bsd license": "BSD-3-Clause", "isc license": "ISC", "zlib license": "Zlib", "zlib": "Zlib",
    "boost software license": "BSL-1.0", "boost software license, version 1.0": "BSL-1.0",
    "boost license": "BSL-1.0", "the unlicense": "Unlicense", "unlicense": "Unlicense",
    "mozilla public license 2.0": "MPL-2.0", "mozilla public license, version 2.0": "MPL-2.0",
    "mozilla public license, v. 2.0": "MPL-2.0", "mpl 2.0": "MPL-2.0",
    "gnu gpl v2": "GPL-2.0", "gnu gpl v3": "GPL-3.0", "gplv2": "GPL-2.0", "gplv3": "GPL-3.0", "gpl v2": "GPL-2.0",
    "gpl v3": "GPL-3.0", "gpl-2": "GPL-2.0", "gpl-3": "GPL-3.0", "gpl 2.0": "GPL-2.0", "gpl 3.0": "GPL-3.0",
    "lgplv2.1": "LGPL-2.1", "lgplv3": "LGPL-3.0", "lgpl v2.1": "LGPL-2.1", "lgpl v3": "LGPL-3.0",
    "agplv3": "AGPL-3.0", "agpl v3": "AGPL-3.0",
    "gnu general public license v2.0": "GPL-2.0", "gnu general public license v3.0": "GPL-3.0",
    "gnu general public license, version 2": "GPL-2.0", "gnu general public license, version 3": "GPL-3.0",
    "gnu general public license version 2": "GPL-2.0", "gnu general public license version 3": "GPL-3.0",
    "gnu lesser general public license, version 2.1": "LGPL-2.1",
    "gnu lesser general public license, version 3": "LGPL-3.0",
    "gnu affero general public license, version 3": "AGPL-3.0",
    "gnu affero general public license v3.0": "AGPL-3.0",
    "eclipse public license 2.0": "EPL-2.0", "eclipse public license, version 2.0": "EPL-2.0",
    "llvm exceptions to the apache 2.0 license": "LLVM-exception", "llvm exceptions": "LLVM-exception",
    "llvm exception": "LLVM-exception",
    "runtime library exception to the apache 2.0 license": "Swift-exception",
}
NAMES = _names()
NAME_RX = "|".join(re.escape(n) for n in sorted(NAMES, key=len, reverse=True))
GENERIC_TITLES = {"license", "licenses", "copying", "copyright", "copyright notice", "legal", "notice",
                  "license text", "copyright and license", "license and copyright", "licensing",
                  "copyright and license information", "license information", "original work",
                  "modified work", "original license", "license text follows"}
DECOR = " -=#*~_:|"


def named(s):
    """The ids a name stands for (`NAMES`), or an empty set."""
    s = " ".join(s.split()).strip(DECOR).rstrip(".").strip(DECOR)
    s = re.sub(r"\s*\((?:spdx: ?)?([\w.+-]+)\)$", lambda m: "" if m.group(1) in _BY_LOWER else m.group(0), s)
    return NAMES.get(s, set()) or NAMES.get(re.sub(r"^the ", "", s), set())


def title_ok(s, ids):
    s = " ".join(s.split()).strip(DECOR).rstrip(".").strip(DECOR)
    if s.startswith("(") and s.endswith(")"):
        s = s[1:-1].strip()
    if s in GENERIC_TITLES or s in L.TITLES.get(next(iter(ids), ""), set()):
        return True
    for i in ids:
        if s in L.TITLES.get(i, set()):
            return True
    n = named(s)
    return bool(n) and bool(n & ids)


def spdx_expression(s):
    """The ids of an `SPDX-License-Identifier:` expression whose every licence is OSI and every
    exception an SPDX exception; None otherwise (`LicenseRef-`, an unknown id, a malformed one)."""
    m = re.fullmatch(r"spdx-license-identifier:\s*(.+?)\s*\.?", s)
    if not m:
        return None
    toks = re.findall(r"\(|\)|[\w.+-]+", m.group(1))
    if "".join(toks) != re.sub(r"\s+", "", m.group(1)):
        return None
    ids, prev, depth = [], None, 0
    for t in toks:
        if t == "(":
            depth += 1
        elif t == ")":
            depth -= 1
            if depth < 0:
                return None
        elif t in ("and", "or"):
            if prev in (None, "and", "or", "with", "("):
                return None
        elif t == "with":
            if prev in (None, "and", "or", "with", "("):
                return None
        else:
            base = t[:-1] if t.endswith("+") else t
            ident = _BY_LOWER.get(base) or _BY_LOWER.get(t)
            if ident is None:
                return None
            want_exc = prev == "with"
            if (ident in EXCEPTIONS) != want_exc:
                return None
            ids.append(ident)
        prev = t
    return ids if depth == 0 and ids and prev not in ("and", "or", "with") else None


URL_ONLY = re.compile(r"<?(?:[\w-]+\.)+[a-z]{2,}(?:/[^\s<>]*)?>?\.?")
FILE_REF = r"[\w][\w./<>-]*"
SEE = re.compile(rf"(?:please )?see (?:the )?(?:files? )?{FILE_REF}(?:(?:,| and| or) (?:the )?{FILE_REF})*"
                 r"(?: files?)?(?: (?:for|in) (?:the )?(?:full |complete )?(?:license |copyright )?"
                 r"(?:text|texts|details|terms|information))?\.?")
# A licence family named without its version (`Apache`, `BSD`, `GPL`) names an OSI licence only in a
# file that holds a text of that family: it then stands for that text (`This project is covered by
# two different licenses: MIT and Apache.` above an Apache-2.0 notice). Elsewhere it may be a
# version that is not OSI-approved (Apache-1.0, BSD-4-Clause, GPL-1.0), and fails.
FAMILIES = {"apache": "Apache-", "apache license": "Apache-", "the apache license": "Apache-", "bsd": "BSD-",
            "bsd license": "BSD-", "gpl": "GPL-", "gnu gpl": "GPL-", "lgpl": "LGPL-", "gnu lgpl": "LGPL-",
            "mpl": "MPL-", "agpl": "AGPL-", "epl": "EPL-"}
REF_RX = "|".join(re.escape(n) for n in sorted(set(NAMES) | set(FAMILIES), key=len, reverse=True))
L_REF = rf"(?:the )?(?:{REF_RX})(?: licenses?)?(?: \((?:{FILE_REF}|(?:[\w-]+\.)+[a-z]{{2,}}[^\s()]*)" \
        rf"(?:(?: or|,| and) (?:{FILE_REF}|(?:[\w-]+\.)+[a-z]{{2,}}[^\s()]*))*\))?"
STATEMENT = re.compile(
    rf"(?:(?P<subject>[\w][\w .'/-]{{0,60}}?) (?:is|are) (?:still )?)?"
    rf"(?:(?:dual|multi)[- ]?)?"
    rf"(?:(?:licensed|released|distributed|available|covered|made available) (?:under|by)|(?<=\bis )under|"
    rf"(?<=\bare )under) (?:the terms of )?"
    rf"(?:either (?:of )?)?(?:the )?(?:(?:two|three|both|several|multiple|the following) (?:different )?"
    rf"licenses:? )?(?:either )?"
    rf"(?P<refs>{L_REF}(?:(?:,? (?:or|and/or|and|with)|,|;)? {L_REF})*)"
    rf"(?:,? at your (?:option|choice))?(?:,? (?:see|as described in) {FILE_REF}(?: and {FILE_REF})?)?"
    rf"(?:,? (?:as )?(?:reproduced|copied|included) below|,? with the spdx identifier)?[.:]?")
CONTRIBUTION = norm(
    "Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the "
    "work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any "
    "additional terms or conditions.")


def refs_ids(refs, parts):
    """The ids the licence names in `refs` stand for; None if one names no OSI licence."""
    ids = []
    refs = re.sub(r" \([^()]*\)", "", refs)  # the file or URL a name points to names nothing
    for ref in re.finditer(REF_RX, refs):
        n = NAMES.get(ref.group(0))
        if not n and ref.group(0) in FAMILIES:
            n = {i for i in parts if i.startswith(FAMILIES[ref.group(0)])}
        if not n:
            return None
        ids.extend(sorted(n))
    return ids


def statement_ids(s, parts=frozenset()):
    """The ids a licence statement names, or None if `s` is not one (`STATEMENT`): every licence it
    names must be an OSI licence (`NAMES`, or a family name standing for one of `parts`), its
    subject must hold no restricting word."""
    s = " ".join(s.split())
    if s == " ".join(CONTRIBUTION.split()):
        return []
    if SEE.fullmatch(s):
        return []
    m = STATEMENT.fullmatch(s)
    if not m:
        return None
    subject = re.sub(r"^(?:this|the|all the|all|its own) ", "", m.group("subject") or "")
    if L.FUNCTION_WORDS.search(subject):
        return None
    ids = refs_ids(m.group("refs"), parts)
    return ids or None


DESC_STOP = re.compile(
    r"\b(?:is|are|be|only|no|not|never|nor|must|may|might|shall|should|cannot|could|without|except|unless|"
    r"if|provided|permitted|allowed|forbidden|prohibited|terms?|conditions?|commercial|noncommercial|"
    r"non-commercial|military|fees?|payment|pay|paid|sell|sale|resale|purposes?|agree\w*|grant\w*|warrant\w*|"
    r"liabl\w*|proprietary|confidential|disallow\w*|exclusiv\w*|evaluation|trial|personal|internal|"
    r"educational|academic|research)\b")


def attribution_line(s, ids_out):
    """A line of an attribution (NOTICE) file that is attribution, not terms. Records the licences
    a `LICENSE (<name>):` item names in `ids_out`; one that names no OSI licence fails."""
    if URL_ONLY.fullmatch(s):
        return True
    if re.fullmatch(r"(?:please )?visit the [\w .'-]{1,60} (?:web ?site|homepage|home page) for more "
                    r"information:?", s):
        return True
    if re.fullmatch(r"homepage:?(?: \S+)?", s):
        return True
    m = re.fullmatch(r"licen[cs]e(?: \((.+)\))?:?(?: (.+))?", s)
    if m:
        name = m.group(1) or m.group(2)
        if name is None:
            return True
        if URL_ONLY.fullmatch(name):
            return True
        n = named(name) or set(spdx_expression(f"spdx-license-identifier: {name}") or ())
        if not n:
            return False
        ids_out.update(n)
        return True
    m = L.DEVELOPED.fullmatch(s)
    if m and holder_ok(m.group(1)):
        return True
    m = re.fullmatch(r"this (?:product|project|software|library|package|repository|code|work|module|crate|"
                     r"program|application|app|tool|distribution)(?: library| package| module)?(?:,? [\w./-]{1,80},)?"
                     r" (?:also )?(?:contains|"
                     r"includes|bundles|uses|is (?:heavily )?(?:based on|influenced by|derived from|inspired by))"
                     r"(?: a)? (.{1,240}?)(?:,? see the (?:original )?(?:full )?(?:copyright|license) "
                     r"(?:notice|text)s? below:?)?", s)
    if m:
        what = re.sub(r"\((?:copyright|\(c\))[^()]*\)", " ", m.group(1))
        return not DESC_STOP.search(what) and not L.sentence_break(what.rstrip(".:"))
    return False


POINTER = norm(
    "Also, please refer to each LICENSE.<component>.txt file, which is located in the 'license' directory of "
    "the distribution file, for the license terms of the components that this product depends on.")


def _pointer_forms():
    p = " ".join(POINTER.split())
    return {p, p.replace("license.<component>.txt", "license.txt")}


POINTERS = _pointer_forms()


# ---- statement files that point at the texts beside them, and trailers after a text ----------

# A statement file (rand's and rustix's COPYRIGHT, memchr's COPYING, typenum's bare `MIT OR
# Apache-2.0`) holds no licence text: it states the licensing and names the texts. Its forms below
# are read only in a short file without parts (`POINTER_MAX`), and such a file passes only beside
# a passing whole text of every licence and exception it names, in its own directory (`_scan`):
# a name is never a text's substitute.
POINTER_MAX = 2048  # characters of the normalised file
P_NAME = r"[\w'][\w .'&+-]{0,60}?"
POINTER_SENTENCES = (
    # the choice between the licences the file names
    re.compile(r"you may use this (?:code|project|software|work|crate|library|package) under the terms of "
               r"(?:either|any) (?:license|one of (?:these|the|those) licenses|of (?:these|the|those) licenses)\."),
    # Rust's COPYRIGHT file: who holds copyright, where authorship is recorded, what code came from
    re.compile(rf"copyrights in (?:the )?(?P<n0>{P_NAME}) project are retained by their contributors\."),
    re.compile(rf"no copyright assignment is required to contribute to (?:the )?(?P<n0>{P_NAME}) project\."),
    re.compile(r"for full authorship information, see the version control history"
               r"(?: or (?:[\w-]+\.)+[a-z]{2,}[^\s]*?)?\."),
    re.compile(rf"some files include code derived from (?P<n0>{P_NAME}); see the comments in the code for details\."),
    re.compile(rf"the (?P<n0>{P_NAME}) project includes code from the (?P<n1>{P_NAME}) project published under "
               r"these same licenses\."),
    re.compile(r"(?:short|long|longer|full) version(?: for non-lawyers)?:"),
)
# `<LICENSE-MIT> or <http://opensource.org/licenses/MIT>` after a licence's name: the file and the
# URL it names, as `STATEMENT` reads them (`(LICENSE-MIT or opensource.org/licenses/mit)`)
POINTER_REF = re.compile(r" <?([\w.-]*(?:licen[cs]e|copying)[\w./-]*)>? or ((?:[\w-]+\.)+[a-z]{2,}(?:/[^\s,<>()]*)?)")


def _pointer_statement(s, parts):
    """A licensing statement in a statement file's wording, read as `STATEMENT`: an `except as
    otherwise noted` lead, `triple-licensed`, `licensed under:` before a list, `<file> or <url>`
    after a name, `... and MIT terms`, a list item's `the` before a name (`... the Apache License,
    Version 2.0`, which `refs_ids` would read as the versionless family `the apache license`). The
    ids it names, or None."""
    s = re.sub(r"^except as otherwise noted(?: \(below and/or in individual files\))?, ", "", s)
    s = re.sub(r"'([\w.-]+)'", r"\1", s)
    s = re.sub(r"\btriple[- ]licensed\b", "multi-licensed", s)
    s = re.sub(r"\blicensed under: ", "licensed under ", s)
    s = POINTER_REF.sub(r" (\1 or \2)", s)
    s = re.sub(rf"(?<=[\s(]|,)the (?=(?:{NAME_RX})\b)", "", s)
    s = re.sub(r"(?<=\w) terms\.$", ".", s)
    return statement_ids(s, parts)


def pointer_ids(s, parts=frozenset()):
    """The ids a paragraph of a statement file names, or None if it is not one: every sentence is a
    form of `POINTER_SENTENCES` (its names `holder_ok`, no restricting word) or a licensing statement
    (`_pointer_statement`)."""
    s = " ".join(s.split())
    ids = []
    for sent in re.split(r"(?<=\.)\s+", s):
        for rx in POINTER_SENTENCES:
            m = rx.fullmatch(sent)
            if m and all(holder_ok(v) and not DESC_STOP.search(v) and not HEADING_STOP.search(v)
                         for v in m.groupdict().values()):
                break
        else:
            st = _pointer_statement(sent, parts)
            if st is None:
                return None
            ids.extend(st)
    return ids


# A text's attribution trailer, after the last part only (ICU4X's crates end Unicode-3.0 with
# `Portions of ICU4X may have been adapted from ICU4C and/or ICU4J.` and `ICU 1.8.1 to ICU 57.1 ©
# 1995-2016 International Business Machines Corporation and others.`): where code came from, and a
# copyright line labelled with a version range. Every name `holder_ok`, no restricting word.
T_NAME = r"[\w'][\w .'&+-]{0,60}?"
TRAILER_PORTIONS = re.compile(
    rf"portions of (?P<n0>{T_NAME}) (?:may have been|have been|were|are) (?:adapted|derived|ported|taken) from "
    rf"(?P<n1>{T_NAME}(?:(?:,| and/or| and| or) {T_NAME})*)\.?")
TRAILER_RANGE = re.compile(r"(?P<n0>[\w][\w .&'-]{0,40}?) v?\d+(?:\.\d+)* (?:to|through|-) "
                           r"(?P<n1>[\w][\w .&'-]{0,40}?) v?\d+(?:\.\d+)* (?P<c>(?:copyright|\(c\)) .+)")


def trailer_line(s):
    """A line of a text's attribution trailer (`TRAILER_PORTIONS`, `TRAILER_RANGE`)."""
    m = TRAILER_PORTIONS.fullmatch(s)
    if m:
        names = re.split(r",\s*| and/or | and | or ", m.group("n0") + "," + m.group("n1"))
    else:
        m = TRAILER_RANGE.fullmatch(s)
        if not m or copyright_holder(m.group("c")) is None:
            return False
        names = [m.group("n0"), m.group("n1")]
    return all(n.strip() and holder_ok(n) and not DESC_STOP.search(n) and not HEADING_STOP.search(n)
               for n in names)


# words a component label never holds: the vocabulary of a restriction ("Non-transferable",
# "Usage restricted", "Revocable"), beside DESC_STOP's
HEADING_STOP = re.compile(
    r"\b(?:non-?\w+|\w*transfer\w*|restrict\w*|limit\w*|revo\w*|sublicens\w*|assign\w*|use|uses|used|usage|"
    r"using|users?|licensees?|licensors?|copy|copies|resale|distribut\w*|redistribut\w*|modif\w*|"
    r"permission\w*|rights?|reserved|binary|binaries|source|sources|forbid\w*|ban\w*|"
    r"sole|solely|strictly|private|copyleft|patent\w*|royalt\w*|charge\w*|cost\w*|free)\b")


# the version line under a licence title, apart from it ("Version 2.0, January 2004")
VERSION_LINE = re.compile(r"version \d+(?:\.\d+)*,?(?: (?:\d{1,2} )?(?:january|february|march|april|may|june|"
                          r"july|august|september|october|november|december)(?: \d{1,2},?)? \d{4})?")


# a line of comment or rule decoration only (`*/`, `/* -----`, `=====`)
DECOR_ONLY = re.compile(r"[/*#=_~|+.:;<>\\-]+(?:\s+[/*#=_~|+.:;<>\\-]+)*")


def signature_ok(s, holders):
    """The holders signing the text (zlib's `Jean-loup Gailly  Mark Adler` and their addresses): every
    word is a word of a holder of the file's copyright lines or an e-mail address."""
    words = {w for h in holders for w in re.findall(r"[^\W_]+(?:[-'][^\W_]+)*", h)} - {"and", "the", "of"}
    toks = s.split()
    return bool(words) and bool(toks) and all(
        re.fullmatch(r"<?[\w.+-]+@[\w-]+(?:\.[\w-]+)+>?", t) or t in words for t in toks)


def heading_ok(s):
    """A label before a part (`AVL Tree:`, `github.com/x/y`, `miniz`, `go-toml v2`): a URL or path,
    a label ending in `:`, or at most three words; at most six words, a name by `holder_ok`, no word
    of DESC_STOP or HEADING_STOP. `glue_ok` reads a heading only in a gap that a part follows, never
    after the last text."""
    raw = s.strip(DECOR)
    colon = raw.endswith(":")
    s = raw.rstrip(":").strip()
    if not s or len(s.split()) > 6 or DESC_STOP.search(s) or HEADING_STOP.search(s):
        return False
    if URL_ONLY.fullmatch(s) or re.fullmatch(r"[\w.@~+-]+(?:/[\w.@~+-]+)+", s):
        return True
    return (colon or len(s.split()) <= 3) and holder_ok(s)


def description(lines, i):
    """The lines from `i` that name or describe the product at the head of an attribution file
    (`wazero`, `Prometheus instrumentation library for Go applications`, `procfs provides functions
    to retrieve ... metrics from the pseudo-filesystem proc.`): up to the first blank or copyright
    line, one sentence of at most 30 words, no restricting word (`DESC_STOP`), no word about
    licences, use or copies. Returns how many lines, 0 if they are not that."""
    para = []
    while i + len(para) < len(lines) and lines[i + len(para)] and copyright_holder(lines[i + len(para)]) is None:
        para.append(lines[i + len(para)])
    text = " ".join(para)
    ok = (para and len(text.split()) <= 30 and not DESC_STOP.search(text) and not L.sentence_break(text.rstrip("."))
          and not re.search(r"\b(?:licen[cs]\w*|use[sd]?|using|cop(?:y|ies)|distribut\w*|redistribut\w*)\b", text))
    return len(para) if ok else 0


ATTRIBUTION_SENTENCES = (
    re.compile(r"the following (?:components|software|libraries|packages|projects|third[- ]party "
               r"(?:components|software|libraries|code)) (?:are|is) (?:included|bundled|used) in this "
               r"(?:product|project|software|library|package|repository)[.:]?"),
)


def glue_ok(lines, ids, found, attribution, holders, parts=False, trailer=False, pointer=None):
    """Whether the lines outside the parts are glue. `ids` are the parts' ids (for titles); ids
    named by SPDX lines and statements are added to `found`. `parts`: a part (licence text, header or
    exception) follows these lines, so a short label (`heading_ok`) may head it. `attribution`: a NOTICE or
    COPYRIGHT file, whose first line may name the product. `trailer`: the lines after the last part
    of a file, which may hold a text's attribution trailer (`trailer_line`). `pointer`: a dict when the
    lines are a short statement file's (`POINTER_MAX`), which may use the statement-file forms
    (`pointer_ids`, a bare SPDX expression); `pointer["used"]` is set when one is used."""
    i, state, first = 0, None, True
    lines = [l.strip() for l in lines]
    while i < len(lines):
        s = lines[i]
        if not s:
            state = None
            i += 1
            continue
        if re.fullmatch(r"all rights reserved\.?", s):
            state = None
        elif (h := copyright_holder(s)) is not None:
            state = L.is_open(h)
            if h:
                holders.add(L.OPEN_TAIL.sub("", h).strip())
        elif continuation(s, state)[0]:
            state = continuation(s, state)[1]
        elif title_ok(s, ids | found):
            state = None
        elif (e := spdx_expression(s)) is not None:
            found.update(e)
            state = None
        elif URL_ONLY.fullmatch(s) or VERSION_LINE.fullmatch(s) or DECOR_ONLY.fullmatch(s) \
                or signature_ok(s, holders):
            state = None
        elif attribution and first and description(lines, i):
            # the product's name or a one-sentence description of it, before anything else
            i += description(lines, i)
            state, first = None, False
            continue
        elif parts and heading_ok(s):
            state = None
        else:
            # a statement or an attribution sentence may run over several lines of one paragraph
            # ... or over up to three paragraphs: `Licensed under either of`, a list of licences,
            # `at your option.` (blank lines between them, as READMEs and Rust crates print it)
            one = i  # the end of this paragraph: pointers and attribution lines stay within it
            while one < len(lines) and lines[one]:
                one += 1
            end, paras = i, 0
            while end < len(lines) and paras < 3:
                while end < len(lines) and lines[end]:
                    end += 1
                paras += 1
                while paras < 3 and end < len(lines) and not lines[end]:
                    end += 1
            while end > i and not lines[end - 1]:
                end -= 1
            for j in range(end, i, -1):
                if not lines[j - 1]:
                    continue
                para = " ".join(l for l in lines[i:j] if l)
                st = statement_ids(para, ids)
                if st is None and j > one:
                    continue
                if st is None and (" ".join(para.split()) in POINTERS
                                   or any(rx.fullmatch(" ".join(para.split())) for rx in ATTRIBUTION_SENTENCES)):
                    st = []
                if st is None and attribution_line(" ".join(para.split()), found):
                    st = []
                if st is not None:
                    found.update(st)
                    i = j
                    break
            else:
                # only what the forms above do not read: a file they pass is read as before
                if trailer and trailer_line(s):
                    state, first = None, False
                    i += 1
                    continue
                e = spdx_expression(f"spdx-license-identifier: {s}") if pointer is not None else None
                if e is not None:  # a bare expression (`MIT OR Apache-2.0`)
                    found.update(e)
                    pointer["used"] = True
                    state, first = None, False
                    i += 1
                    continue
                for j in range(end if pointer is not None else i, i, -1):
                    # over up to three paragraphs, as a statement
                    if lines[j - 1] and (st := pointer_ids(" ".join(l for l in lines[i:j] if l), ids)) is not None:
                        found.update(st)
                        pointer["used"] = True
                        i = j
                        break
                else:
                    return False
            state, first = None, False
            continue
        first = False
        i += 1
    return True


# ---- classification -------------------------------------------------------------------------

RETRIES = 16  # later starts tried per template after a match whose variable text fails (work, not time)


def _matches(t, flat, holders):
    """Every match of every template whose anchor is in the text and whose variable text passes,
    left to right without overlap per template. After a failing match the next start is tried, at
    most RETRIES times per template: a match given up is a part missing, which fails the file."""
    out = []
    for tpl in templates():
        if tpl.anchor and tpl.anchor not in flat:
            continue
        pos, retries = 0, 0
        while pos <= len(t):
            m = tpl.regex.search(t, pos)
            if not m:
                break
            if m.end() > m.start() and tpl.slot_ok(m, holders):
                out.append((m.start(), m.end(), tpl, m))
                pos = m.end()
            else:  # a later start may match with acceptable variable text
                retries += 1
                if retries > RETRIES:
                    break
                nl = t.find("\n", m.start() + 1)
                pos = m.start() + 1 if tpl.source.startswith("(?:(?<=") is False or nl < 0 else nl + 1
    return out


def _best(cands):
    """The non-overlapping set of matches covering the most text (ties: fewer parts), as
    [((start, end), [(template, match)])], templates sharing one span grouped. Weighted interval
    scheduling over the spans in order of their end."""
    spans = {}
    for s, e, tpl, m in cands:
        spans.setdefault((s, e), []).append((tpl, m))
    items = sorted(spans.items(), key=lambda kv: (kv[0][1], kv[0][0]))
    best = [((0, 0), ())]  # best[k]: the best choice among the first k spans
    for k, ((s, e), group) in enumerate(items):
        j = k
        while j > 0 and items[j - 1][0][1] > s:
            j -= 1
        base = best[j]  # sorted by end: the first j spans are those ending at or before s
        cand = ((base[0][0] + e - s, base[0][1] - 1), base[1] + (((s, e), group),))
        best.append(max(best[-1], cand, key=lambda b: b[0]))
    return list(best[-1][1])


def _gnu_versions(ident):
    """`GPL-3.0-only` -> both `GPL-3.0-only` and `GPL-3.0-or-later`: a GNU licence's own text does not
    say which (the notice that applies it does, as its standard header), so the record names both."""
    m = re.fullmatch(r"(.+)-(only|or-later)", ident)
    if not m:
        return [ident]
    return [i for i in (f"{m.group(1)}-only", f"{m.group(1)}-or-later") if i in OSI]


def classify(text, attribution=False):
    """(parts, None) when the whole file is OSI texts and glue, else (None, why). A part is
    (kind, [ids], exception id or None); `why` is `extra_text-<id>` when a text matched with
    anything else, `UNCLASSIFIED` when none did."""
    parts, why, _, _ = _classify(text, attribution)
    return parts, why


def _classify(text, attribution):
    """`classify`, the text outside the parts (normalised), and whether the file is a statement file
    that used a statement-file form (`pointer_ids`): it passes only beside the texts it names."""
    t = norm(text)
    flat = " ".join(t.split())
    holders = set()
    for line in t.split("\n"):
        h = copyright_holder(line.strip())
        if h:
            holders.add(L.OPEN_TAIL.sub("", h).strip())
    cands = _matches(t, flat, holders)
    seen = None
    chosen = _best(cands)
    parts, pos, gaps = [], 0, []
    for (s, e), group in chosen:
        gaps.append(t[pos:s])
        kinds = {tpl.kind for tpl, _ in group}
        kind = "license" if "license" in kinds else "header" if "header" in kinds else "exception"
        ids = sorted({tpl.ident for tpl, _ in group if tpl.kind == kind})
        if kind == "license":  # the GNU texts are one text for `-only` and `-or-later`
            ids = sorted({j for i in ids for j in _gnu_versions(i)})
        parts.append([kind, ids, None])
        pos = e
        seen = seen or ids[0]
    gaps.append(t[pos:])
    residue = "\n".join(gaps)
    # an exception right after a licence text (only glue between) is that licence's `WITH`
    merged = []
    for k, part in enumerate(parts):
        if part[0] == "exception" and merged and merged[-1][0] in ("license", "header") and merged[-1][2] is None \
                and all(not l.strip() or title_ok(l, set(part[1])) for l in gaps[k].split("\n")):
            merged[-1][2] = part[1][0]
            continue
        merged.append(part)
    ids = {i for p in parts for i in p[1]}
    found = set()
    # statement-file forms only in a short file without parts
    pointer = {} if not parts and len(t) <= POINTER_MAX else None
    for k, g in enumerate(gaps):
        # a heading only before a part: the gap after the last text never holds one; a trailer only there
        last = k == len(gaps) - 1
        if not glue_ok(g.split("\n"), ids, found, attribution, holders, not last, last and bool(parts), pointer):
            return None, (f"extra_text-{seen}" if seen else "UNCLASSIFIED"), residue, False
    if not parts and not found and not attribution:
        return None, "UNCLASSIFIED", residue, False
    named_parts = [("named", [f], None) for f in sorted(found - ids)]
    return [(k, i, x) for k, i, x in merged] + named_parts, None, residue, bool(pointer and pointer.get("used"))


def expression(part):
    kind, ids, exc = part
    base = ids[0] if len(ids) == 1 else "(" + " | ".join(ids) + ")"
    return f"{base} WITH {exc}" if exc else base


def scan(src, texts):
    """The problems of the licence files `texts` (relative to `src`) as "path:reason" ([] passes),
    and the record of what they hold: per file the expression of each part, every id, and the ids
    that oblige the corpus to ship the corresponding source (`copyleft`)."""
    bad, rec, _ = _scan(src, texts)
    return bad, rec


def _scan(src, texts):
    """`scan`, and the files that hold a whole licence text or standard header (`texted`)."""
    bad, files, ids, texted, pointers, parsed = [], {}, set(), [], {}, {}
    texts_order = {rel: n for n, rel in enumerate(texts)}

    def record(rel, parts):
        parsed[rel] = parts
        files[rel] = [expression(p) for p in parts]
        for _, i, x in parts:
            ids.update(i)
            if x:
                ids.add(x)

    for rel in texts:
        with open(os.path.join(src, rel), errors="replace") as fh:
            text = fh.read()
        if L.confusable(text):
            bad.append(f"{rel}:confusable_text")
            continue
        attribution = L.is_attribution(rel)
        parts, why, residue, points = _classify(text, attribution)
        # a non-OSI family named outside the OSI texts (EUPL-1.2 and CAL-1.0 themselves name
        # CC-BY-SA among compatible licences): the reason, whatever the rest of the file is
        closed = [f for f in L.markers(residue) if f in NOT_OSI_FAMILIES]
        if closed:
            bad.append(f"{rel}:not_osi-{','.join(closed)}")
            continue
        if parts is None:
            bad.append(f"{rel}:{why}")
            continue
        if points:
            pointers[rel] = parts
            continue
        record(rel, parts)
        if any(k in ("license", "header") for k, _, _ in parts):
            texted.append(rel)
    # a statement file passes only if every licence and exception it names has a passing whole text
    # (or standard header) in its own directory: another package's texts are not its texts
    for rel, parts in sorted(pointers.items()):
        here = os.path.dirname(rel)
        beside = {j for t in texted if os.path.dirname(t) == here
                  for _, i, x in parsed[t] for j in (*i, *([x] if x else []))}
        missing = sorted(i for _, n, _ in parts for i in n if not _beside(i, beside))
        if missing:
            bad.extend(f"{rel}:pointer_text_missing-{i}" for i in dict.fromkeys(missing))
            continue
        record(rel, parts)
    bad.sort(key=lambda b: texts_order[b.rpartition(":")[0]])  # in the order of `texts`, as before
    copyleft = sorted(i for i in ids if i in OSI and i not in PERMISSIVE)
    return bad, {"expressions": files, "ids": sorted(ids), "copyleft": copyleft}, texted


def _beside(ident, beside):
    """Whether a licence a statement names is among the ids of the texts beside it. A GNU id named
    without `-only`/`-or-later` (`GPL-2.0`, deprecated) is either one's text."""
    return ident in beside or any(f"{ident}-{v}" in beside for v in ("only", "or-later"))


def counts_as_license(src, rel):
    """Whether a licence file satisfies `no_license_text` under osi-v1: it holds a whole licence
    text or standard header, whatever its name. A name alone (an `SPDX-License-Identifier` line, a
    `licensed under` statement) or an exception text alone is not a licence text: such a file passes
    the scan beside the texts it points to, never in their place."""
    with open(os.path.join(src, rel), errors="replace") as fh:
        parts, _ = classify(fh.read(), L.is_attribution(rel))
    return bool(parts) and any(k in ("license", "header") for k, _, _ in parts)


# ---- the gate a rule names, as the screen applies it ----------------------------------------

def check(rule, src, texts):
    """The licence step of the screen under the rule's gate: (result or None when it passes,
    problems, record). `cpp7` is CPP-7's gate exactly as m2-cpp r1 ran it (`m2_license.scan` with
    the rule's ten ids, then `no_license_text`), with no record; `osi-v1` is this module's."""
    if gate(rule) == "cpp7":
        bad = L.scan(src, texts, set(rule["candidates"]["licenses"].values()))
        if bad:
            return "license_scan_failed", bad, None
        if not [t for t in texts if L.counts_as_license(src, t)]:
            return "no_license_text", [], None
        return None, [], None
    bad, rec, texted = _scan(src, texts)
    if bad:
        return "license_scan_failed", bad, rec
    if not texted:  # at least one whole licence text or header in the tree (`counts_as_license`)
        return "no_license_text", [], rec
    return None, [], rec
