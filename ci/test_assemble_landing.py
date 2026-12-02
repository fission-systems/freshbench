import tempfile
import unittest
from pathlib import Path

from ci.assemble_landing import LINK, assemble

ROOT = Path(__file__).resolve().parent.parent


class AssembleLanding(unittest.TestCase):
    def test_without_a_section_the_landing_page_is_unchanged(self):
        with tempfile.TemporaryDirectory() as t:
            assemble(ROOT, t)
            self.assertEqual((Path(t) / "index.html").read_text(), (ROOT / "site-bootstrap" / "index.html").read_text())
            self.assertTrue((Path(t) / "theme.css").is_file() and (Path(t) / "theme.js").is_file())

    def test_with_a_section_the_primary_nav_links_to_it_once_and_nothing_else_changes(self):
        with tempfile.TemporaryDirectory() as t:
            (Path(t) / "sample").mkdir()
            (Path(t) / "sample" / "index.html").write_text("x")
            assemble(ROOT, t)
            html = (Path(t) / "index.html").read_text()
            self.assertEqual(html.count(LINK), 1)
            self.assertEqual(html.replace(LINK, ""), (ROOT / "site-bootstrap" / "index.html").read_text())
            self.assertNotIn("summary.json", html)  # no leaderboard is claimed


if __name__ == "__main__":
    unittest.main()
