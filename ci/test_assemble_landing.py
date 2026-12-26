import json
import re
import tempfile
import unittest
from pathlib import Path

from ci import corpora, site_i18n as i18n
from ci.assemble_landing import RETIRED_ANCHOR, SAMPLE_ANCHOR, SAMPLE_CARD_ANCHOR, assemble
from ci.test_sample_publish import live_corpora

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
            self.assertEqual(en.count('<a href="sample/index.html">Sample set</a>'), 1)
            ko = (out / "ko" / "index.html").read_text()
            self.assertEqual(ko.count('<a href="sample/index.html">샘플 세트</a>'), 1)
            # no Chinese section page (published before translations): the English one, marked
            zh = (out / "zh" / "index.html").read_text()
            self.assertEqual(zh.count('<a href="../sample/index.html">样本集（英文）</a>'), 1)

    def card(self, html):
        """The sample card of a landing page."""
        at = html.index('id="card-sample"')
        return html[at:html.index("</section>", at)]

    def test_with_a_section_the_card_links_to_it(self):
        with tempfile.TemporaryDirectory() as t:
            out = Path(t)
            (out / "sample").mkdir()
            (out / "sample" / "index.html").write_text("x")
            (out / "ko" / "sample").mkdir(parents=True)
            (out / "ko" / "sample" / "index.html").write_text("x")
            assemble(ROOT, t)
            table = i18n.load()
            en = self.card((out / "index.html").read_text())
            self.assertIn(f'<a href="sample/index.html">{table["en"]["card_sample_link"]}</a>', en)
            ko = self.card((out / "ko" / "index.html").read_text())
            self.assertIn(f'<a href="sample/index.html">{table["ko"]["card_sample_link"]}</a>', ko)
            # no Chinese page: the English one, marked as English
            zh = self.card((out / "zh" / "index.html").read_text())
            label = table["zh"]["in_english"].replace("{0}", table["zh"]["card_sample_link"])
            self.assertIn(f'<a href="../sample/index.html">{label}</a>', zh)
            self.assertNotIn(table["en"]["card_sample_none"], en)

    def test_without_a_section_the_card_says_not_published(self):
        with tempfile.TemporaryDirectory() as t:
            assemble(ROOT, t)
            table = i18n.load()
            for lang, page in (("en", "index.html"), ("ko", "ko/index.html"), ("zh", "zh/index.html")):
                html = (Path(t) / page).read_text()
                card = self.card(html)
                self.assertIn(table[lang]["card_sample_none"], card, lang)
                self.assertNotIn("href", card, lang)
                self.assertNotIn(SAMPLE_CARD_ANCHOR, html, lang)
                # the official card comes first, both right after the corpus numbers
                self.assertLess(html.index('id="corpus"'), html.index('id="card-official"'))
                self.assertLess(html.index('id="card-official"'), html.index('id="card-sample"'))
                self.assertLess(html.index('id="card-sample"'), html.index('id="leaderboard"'))

    def test_a_retired_corpus_gets_a_notice_in_every_language_in_place_of_its_ranking(self):
        # owner decision 2026-12-21: M1 is retired; its data stays at its pinned revision
        m1 = corpora.load("m1", check_manifest=False)
        url = f"https://huggingface.co/datasets/{m1['dataset']}/tree/{m1['revision']}/{m1['subtree']}"
        link = f'<a href="{url}"><code>{m1["revision"][:12]}</code></a>'
        table = i18n.load()
        with tempfile.TemporaryDirectory() as t:
            assemble(ROOT, t)
            for lang, page in (("en", "index.html"), ("ko", "ko/index.html"), ("zh", "zh/index.html")):
                html = (Path(t) / page).read_text()
                self.assertNotIn(RETIRED_ANCHOR, html, lang)
                want = i18n.t(table, lang, "retired_notice", "M1", "2026-12-21", link)
                self.assertEqual(html.count(f'<p class="note" id="retired-m1">{want}</p>'), 1, lang)
                for language in ("C, C++, Go, Rust, Zig, Swift", "C、C++、Go、Rust、Zig、Swift"):
                    if language in want:
                        break
                else:
                    self.fail(f"{lang}: the notice names no M2 languages")
                # in the leaderboard section, where a ranking would be
                at = html.index('id="retired-m1"')
                self.assertLess(html.index('id="leaderboard"'), at)
                self.assertLess(at, html.index('id="methodology"'))
                self.assertNotIn("sample/index.html", html, lang)

    def test_without_a_retired_corpus_there_is_no_notice(self):
        with tempfile.TemporaryDirectory() as t:
            live = live_corpora(Path(t) / "corpus")
            assemble(ROOT, Path(t) / "site", corpora_dir=live)
            for page in ("index.html", "ko/index.html", "zh/index.html"):
                html = (Path(t) / "site" / page).read_text()
                self.assertNotIn("retired-", html, page)
                self.assertNotIn(RETIRED_ANCHOR, html, page)

    def test_a_published_ranking_is_drawn_on_the_landing_page(self):
        # the ranking is the report's own marked block, so numbers, order and marks cannot differ
        with tempfile.TemporaryDirectory() as t:
            out = Path(t)
            meta = corpora.load("m2-go", check_manifest=False)
            for lang in ("", "ko", "zh"):
                page = out / lang / meta["site_path"] / "index.html"
                page.parent.mkdir(parents=True, exist_ok=True)
                page.write_text(f'<p>x</p><!-- ranking --><div class=rank><a href="gaps-a.html">{lang}a 12.5</a></div>'
                                '<!-- /ranking --><p>rest</p>')
            (out / meta["site_path"] / "summary.json").write_text(
                json.dumps({"summary": {"rows": 1234, "tools": ["a", "b"]}}))
            assemble(ROOT, out)
            table = i18n.load()
            for lang, page in (("", "index.html"), ("ko", "ko/index.html"), ("zh", "zh/index.html")):
                html = (out / page).read_text()
                code = lang or "en"
                self.assertIn(f'<div class=rank><a href="m2-go/gaps-a.html">{lang}a 12.5</a></div>', html, code)
                self.assertNotIn("<p>rest</p>", html, code)
                self.assertIn('href="m2-go/index.html"', html, code)
                self.assertIn("1,234", html, code)
                self.assertIn(".tool-badge[data-tool=", html, code)
                # nothing on the page still says that no ranking is published
                for key in ("card_official_text", "status_line"):
                    self.assertNotIn(table[code][key], html, f"{code}.{key}")
                self.assertNotIn('<td class="mute" data-i18n>', html, code)  # the "not published" rows
                self.assertNotIn("285,875", html, code)
                self.assertLess(html.index('id="leaderboard"'), html.index("class=rank>"), code)

    def test_without_a_published_ranking_the_page_says_so(self):
        with tempfile.TemporaryDirectory() as t:
            assemble(ROOT, t)
            table = i18n.load()
            html = (Path(t) / "index.html").read_text()
            self.assertIn(table["en"]["status_line"], html)
            self.assertNotIn("class=rank", html)
            for marker in ("<!-- published -->", "<!-- unpublished -->", "<!-- leaderboards -->"):
                self.assertNotIn(marker, html)
            self.assertNotIn(table["en"]["published_line"], html)

    def test_a_template_without_the_card_anchor_is_refused(self):
        from ci.assemble_landing import render
        with self.assertRaises(ValueError):
            render("<p>x</p>" + SAMPLE_ANCHOR, i18n.load(), "en")
        with self.assertRaises(ValueError):  # nor one without the retired notice's
            render("<p>x</p>" + SAMPLE_ANCHOR + SAMPLE_CARD_ANCHOR, i18n.load(), "en")

    def test_an_unknown_placeholder_is_refused(self):
        from ci.assemble_landing import render
        table = i18n.load()
        with self.assertRaises(KeyError):
            render("<p>{{no_such_key}}</p>" + SAMPLE_ANCHOR + SAMPLE_CARD_ANCHOR, table, "ko")


if __name__ == "__main__":
    unittest.main()
