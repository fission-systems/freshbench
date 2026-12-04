import tempfile
import unittest
from pathlib import Path

from ci.publication_nav import MARKER, inject


def site(t, sample=None, tracks=None):
    root = Path(t)
    for lang in ("", "ko/", "zh/"):
        for section in ("", "dedup/"):
            p = root / f"{lang}{section}index.html"
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(f"<main>{MARKER}\n<p>x</p></main>")
    for name, langs in (("sample", sample), ("tracks", tracks)):
        for lang in langs or []:
            p = root / lang / name / "index.html"
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text("x")
    return root


class PublicationNav(unittest.TestCase):
    def test_english_is_the_nav_pages_yml_always_wrote(self):
        with tempfile.TemporaryDirectory() as t:
            root = site(t, sample=[""])
            inject(root)
            self.assertEqual(
                (root / "index.html").read_text(),
                '<main><nav class="section-nav" aria-label="Population"><b>All M1 rows</b> · <a href="dedup/index.html">'
                'Renamed-clone-deduplicated</a> · <a href="summary.json">JSON</a> · <a href="speed.md">Speed</a> · '
                '<a href="sample/index.html">Sample set (not a ranking)</a></nav>\n<p>x</p></main>')
            self.assertEqual(
                (root / "dedup" / "index.html").read_text(),
                '<main><nav class="section-nav" aria-label="Population"><a href="../index.html">All M1 rows</a> · '
                '<b>Renamed-clone-deduplicated</b> · <a href="summary.json">JSON</a> · '
                '<a href="../sample/index.html">Sample set (not a ranking)</a></nav>\n<p>x</p></main>')

    def test_translations_link_to_their_own_pages_and_to_the_one_copy_of_the_data(self):
        with tempfile.TemporaryDirectory() as t:
            root = site(t, sample=["", "ko"])
            inject(root)
            ko = (root / "ko" / "index.html").read_text()
            self.assertIn('aria-label="모집단"><b>M1 전체 행</b>', ko)
            self.assertIn('<a href="../summary.json">JSON</a>', ko)
            self.assertIn('<a href="../speed.md">속도</a>', ko)
            self.assertIn('<a href="sample/index.html">샘플 세트 (순위 아님)</a>', ko)
            kd = (root / "ko" / "dedup" / "index.html").read_text()
            self.assertIn('<a href="../../dedup/summary.json">JSON</a>', kd)
            self.assertIn('<a href="../sample/index.html">샘플 세트 (순위 아님)</a>', kd)
            # no Chinese section: the English one, marked as English
            zd = (root / "zh" / "dedup" / "index.html").read_text()
            self.assertIn('<a href="../../sample/index.html">样本集（不是排名）（英文）</a>', zd)

    def test_the_re_tool_tracks_are_a_tab_of_both_populations_in_every_language(self):
        with tempfile.TemporaryDirectory() as t:
            root = site(t, sample=[""], tracks=["", "ko", "zh"])
            inject(root)
            self.assertTrue((root / "index.html").read_text().endswith(
                '<a href="sample/index.html">Sample set (not a ranking)</a> · '
                '<a href="tracks/index.html">RE tool tracks</a></nav>\n<p>x</p></main>'))
            self.assertIn('<a href="../tracks/index.html">RE tool tracks</a></nav>',
                          (root / "dedup" / "index.html").read_text())
            self.assertIn('<a href="tracks/index.html">RE 도구 트랙</a></nav>',
                          (root / "ko" / "index.html").read_text())
            self.assertIn('<a href="../tracks/index.html">逆向工具赛道</a></nav>',
                          (root / "zh" / "dedup" / "index.html").read_text())

    def test_without_a_section_there_is_no_sample_link_and_a_missing_marker_fails(self):
        with tempfile.TemporaryDirectory() as t:
            root = site(t)
            inject(root)
            self.assertNotIn("sample", (root / "zh" / "index.html").read_text())
            self.assertNotIn("tracks", (root / "index.html").read_text())
            with self.assertRaises(ValueError):
                inject(root)  # the marker is gone now


if __name__ == "__main__":
    unittest.main()
