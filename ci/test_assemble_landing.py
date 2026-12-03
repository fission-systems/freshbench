import re
import tempfile
import unittest
from pathlib import Path

from ci import site_i18n as i18n
from ci.assemble_landing import SAMPLE_ANCHOR, assemble

ROOT = Path(__file__).resolve().parent.parent


def cells(html):
    """The data of a page: every <td> that is not a translated label, and every headline number."""
    td = [c for c in re.findall(r"<td[ >].*?</td>", html) if "data-i18n" not in c.split(">", 1)[0]]
    return td + re.findall(r"<strong>.*?</strong>", html)


class AssembleLanding(unittest.TestCase):
    def test_every_language_is_written_with_the_same_numbers(self):
        with tempfile.TemporaryDirectory() as t:
            assemble(ROOT, t)
            out = Path(t)
            self.assertTrue(all((out / f).is_file() for f in ("theme.css", "theme.js", "logo.svg")))
            self.assertIn('<img src="logo.svg" width="24" height="24" alt="">freshbench', (out / "index.html").read_text())
            en = (out / "index.html").read_text()
            self.assertIn('<html lang="en">', en)
            self.assertIn("<h1>Decompiler leaderboard</h1>", en)
            self.assertIn('href="theme.css"', en)
            self.assertGreater(len(cells(en)), 30)
            for lang, tag, heading in (("ko", "ko", "디컴파일러 리더보드"), ("zh", "zh-Hans", "反编译器排行榜")):
                page = (out / lang / "index.html").read_text()
                self.assertEqual(cells(page), cells(en), lang)
                self.assertIn(f'<html lang="{tag}">', page)
                self.assertIn(f"<h1>{heading}</h1>", page)
                self.assertIn('href="../theme.css"', page)
                self.assertIn('src="../logo.svg"', page)
                self.assertIn('<a href="../index.html" hreflang=en lang=en>English</a>', page)
            for page in (en, (out / "ko" / "index.html").read_text()):
                self.assertNotIn("{{", page)
                self.assertNotIn("TODO", page)  # template notes are not published
                self.assertNotIn("}}", page)
                self.assertNotIn(SAMPLE_ANCHOR, page)
                self.assertNotIn("sample/index.html", page)  # no section, no link
                self.assertNotIn("summary.json", page)  # no leaderboard is claimed

    def test_with_a_section_each_language_links_to_its_own_page_or_says_it_is_english(self):
        with tempfile.TemporaryDirectory() as t:
            out = Path(t)
            (out / "sample").mkdir()
            (out / "sample" / "index.html").write_text("x")
            (out / "ko" / "sample").mkdir(parents=True)
            (out / "ko" / "sample" / "index.html").write_text("x")
            assemble(ROOT, t)
            en = (out / "index.html").read_text()
            self.assertEqual(en.count('<a href="sample/index.html">Sample set (not a ranking)</a>'), 1)
            ko = (out / "ko" / "index.html").read_text()
            self.assertEqual(ko.count('<a href="sample/index.html">샘플 세트 (순위 아님)</a>'), 1)
            # no Chinese section page (published before translations): the English one, marked
            zh = (out / "zh" / "index.html").read_text()
            self.assertEqual(zh.count('<a href="../sample/index.html">样本集（不是排名）（英文）</a>'), 1)

    def test_an_unknown_placeholder_is_refused(self):
        from ci.assemble_landing import render
        table = i18n.load()
        with self.assertRaises(KeyError):
            render("<p>{{no_such_key}}</p>" + SAMPLE_ANCHOR, table, "ko")


if __name__ == "__main__":
    unittest.main()
