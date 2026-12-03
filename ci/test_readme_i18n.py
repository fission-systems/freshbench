"""The README in three languages stays one document.

README.md (English) is authoritative; README.ko.md (Korean) and README.zh-CN.md
(Simplified Chinese) are full translations of it. A translation keeps every
command, path, identifier, metric and status name as it is, so whatever is not
prose must be the same in all three: the heading structure, the code blocks,
the inline code, the link targets and the explicit anchors. Prose is not
compared. The anchors that code links to (`sample.rs` links README.md#sample-set
and #sample-biases from the site) must exist in the English file.

Run from the repository root: python -m unittest ci.test_readme_i18n
"""

import re
import textwrap
import unittest
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
READMES = {"README.md": "English", "README.ko.md": "한국어", "README.zh-CN.md": "简体中文"}
FENCE = re.compile(r"^\s*```")


def split(text: str):
    """(prose lines, code blocks as (info string, dedented body))."""
    prose, blocks, block, info = [], [], None, ""
    for line in text.splitlines():
        if FENCE.match(line):
            if block is None:
                block, info = [], line.strip()[3:].strip()
            else:
                blocks.append((info, textwrap.dedent("\n".join(block))))
                block = None
            continue
        if block is None:
            prose.append(line)
        else:
            block.append(line)
    assert block is None, "unclosed code fence"
    return prose, blocks


def headings(prose):
    return [(len(m.group(1)), m.group(2).strip())
            for m in (re.match(r"^(#{1,6})\s+(.*)$", line) for line in prose) if m]


def slug(title: str) -> str:
    """GitHub's heading anchor: markup dropped, lower case, every character
    that is not a letter, digit, `_`, `-` or space removed, spaces to `-`."""
    title = re.sub(r"<[^>]+>", "", title)
    title = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", title)
    title = re.sub(r"[^\w\- ]", "", title.strip().lower())
    return title.replace(" ", "-")


def anchors(prose):
    seen, out = Counter(), set()
    for _, title in headings(prose):
        s = slug(title)
        out.add(s if not seen[s] else f"{s}-{seen[s]}")
        seen[s] += 1
    return out | ids(prose)


def ids(prose):
    return set(re.findall(r'\bid="([^"]+)"', "\n".join(prose)))


def targets(prose):
    text = "\n".join(prose)
    return re.findall(r"\]\(([^)\s]+)\)", text) + re.findall(r'\b(?:href|src)="([^"]+)"', text)


def inline_code(prose):
    """Code spans, whitespace normalized (a span may wrap across lines)."""
    return {" ".join(span.split()) for span in re.findall(r"`([^`]+)`", "\n".join(prose))}


class ReadmeTranslationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.docs = {}
        for name in READMES:
            cls.docs[name] = split((ROOT / name).read_text(encoding="utf-8"))
        cls.english = cls.docs["README.md"]

    def others(self):
        return [n for n in READMES if n != "README.md"]

    def test_every_readme_opens_with_the_logo_and_the_language_switcher(self):
        for name, (prose, _) in self.docs.items():
            head = "\n".join(prose[:8])
            self.assertIn('src="assets/logo.svg"', head, name)
            switch = [line for line in prose[:8] if all(lang in line for lang in READMES.values())]
            self.assertEqual(len(switch), 1, f"{name}: no single language switcher line")
            links = set(re.findall(r'href="([^"]+)"', switch[0]))
            self.assertEqual(links, set(READMES) - {name}, name)

    def test_heading_structure_matches(self):
        levels = [level for level, _ in headings(self.english[0])]
        for name in self.others():
            self.assertEqual([level for level, _ in headings(self.docs[name][0])], levels, name)

    def test_code_blocks_match(self):
        """Commands are never translated; diagrams are, so only their count is compared."""
        code = [b for b in self.english[1] if b[0] != "mermaid"]
        diagrams = sum(b[0] == "mermaid" for b in self.english[1])
        for name in self.others():
            blocks = self.docs[name][1]
            self.assertEqual([b for b in blocks if b[0] != "mermaid"], code, name)
            self.assertEqual(sum(b[0] == "mermaid" for b in blocks), diagrams, name)

    def test_inline_code_matches(self):
        """Paths, identifiers, metric and status names stay as they are."""
        want = inline_code(self.english[0])
        for name in self.others():
            got = inline_code(self.docs[name][0])
            self.assertEqual(sorted(got - want), [], f"{name}: inline code not in README.md")
            self.assertEqual(sorted(want - got), [], f"{name}: inline code of README.md missing")

    def test_link_targets_match(self):
        """The same files, pages and sites, other than the in-page anchors and
        the other translations."""
        def outside(prose):
            return {t for t in targets(prose)
                    if not t.startswith("#") and t.split("#")[0] not in READMES}
        want = outside(self.english[0])
        for name in self.others():
            self.assertEqual(outside(self.docs[name][0]), want, name)

    def test_explicit_anchors_match(self):
        want = ids(self.english[0])
        for name in self.others():
            self.assertEqual(ids(self.docs[name][0]), want, name)

    def test_in_page_links_resolve(self):
        for name, (prose, _) in self.docs.items():
            have = anchors(prose)
            for t in targets(prose):
                if t.startswith("#"):
                    self.assertIn(t[1:], have, f"{name}: broken in-page link {t}")

    def test_anchors_that_code_links_to_exist(self):
        have = anchors(self.english[0])
        linked = set()
        for path in (ROOT / "crates").rglob("*.rs"):
            linked |= set(re.findall(r"freshbench/blob/main/README\.md#([\w-]+)", path.read_text(errors="ignore")))
        self.assertTrue(linked, "no README anchor found in the crates; the scan is wrong")
        self.assertEqual(sorted(linked - have), [])

    def test_the_slug_rule(self):
        self.assertEqual(slug("Improvement targets: `freshbench gaps`"), "improvement-targets-freshbench-gaps")
        self.assertEqual(slug("What is measured, and what is not"), "what-is-measured-and-what-is-not")
        self.assertEqual(slug("빠른 시작"), "빠른-시작")
        self.assertEqual(slug("快速开始"), "快速开始")


if __name__ == "__main__":
    unittest.main()
