"""ci/search_files.py: robots.txt, sitemap.xml and the IndexNow key of a deployed site."""
import tempfile
import unittest
import xml.dom.minidom
from pathlib import Path

from ci import assemble_landing, search_files

ROOT = Path(__file__).resolve().parent.parent
BASE = "https://bench.fission-systems.dev/"


class SearchFiles(unittest.TestCase):
    def test_the_landing_page_in_every_language_with_absolute_alternates(self):
        with tempfile.TemporaryDirectory() as t:
            assemble_landing.assemble(ROOT, t)
            self.assertEqual(search_files.write(t, BASE.rstrip("/")), 3)
            sitemap = (Path(t) / "sitemap.xml").read_text()
            xml.dom.minidom.parseString(sitemap)  # well-formed
            for loc in ("https://bench.fission-systems.dev/", "https://bench.fission-systems.dev/ko/",
                        "https://bench.fission-systems.dev/zh/"):
                self.assertIn(f"<loc>{loc}</loc>", sitemap)
            self.assertIn('hreflang="zh-Hans" href="https://bench.fission-systems.dev/zh/"', sitemap)
            self.assertIn('hreflang="x-default" href="https://bench.fission-systems.dev/"', sitemap)
            self.assertNotIn("index.html", sitemap)
            robots = (Path(t) / "robots.txt").read_text()
            self.assertIn("Sitemap: https://bench.fission-systems.dev/sitemap.xml", robots)
            key = (ROOT / "site-bootstrap" / "indexnow-key.txt").read_text().strip()
            self.assertEqual((Path(t) / f"{key}.txt").read_text(), key)

    def test_a_page_without_every_translation_has_no_alternates(self):
        with tempfile.TemporaryDirectory() as t:
            site = Path(t)
            (site / "sample").mkdir()
            (site / "sample" / "index.html").write_text("<p>")
            (site / "ko" / "sample").mkdir(parents=True)
            (site / "ko" / "sample" / "index.html").write_text("<p>")
            search_files.write(t, BASE)
            sitemap = (site / "sitemap.xml").read_text()
            self.assertIn("<loc>https://bench.fission-systems.dev/sample/</loc>", sitemap)
            self.assertIn("<loc>https://bench.fission-systems.dev/ko/sample/</loc>", sitemap)
            self.assertNotIn("hreflang", sitemap)


if __name__ == "__main__":
    unittest.main()
