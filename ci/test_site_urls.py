"""The site is served at the root of its own domain (https://bench.fission-systems.dev/),
not under the old /freshbench/ path of github.io. So no file may assume a path
prefix or the old host, and every link of the generated pages must resolve from
the site root. (Relative links are what makes both true; this pins it.)"""

import re
import subprocess
import tempfile
import unittest
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin, urlsplit

from ci import assemble_landing

ROOT = Path(__file__).resolve().parent.parent
HOST = "bench.fission-systems.dev"
# third-party text that merely contains the words: not links to this site
SKIP = ("crates/rust-joern/", "selection/", "ci/test_site_urls.py")


class _Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []

    def handle_starttag(self, tag, attrs):
        self.links += [v for k, v in attrs if k in ("href", "src") and v]


def broken_links(site):
    """(page, link, why) for every link of the HTML under `site` that does not
    resolve when `site` is served at the root of the domain. Root-absolute
    links are refused: they would break the day the site moves again."""
    site, bad = Path(site).resolve(), []
    for page in sorted(site.rglob("*.html")):
        p = _Links()
        p.feed(page.read_text())
        rel = page.relative_to(site).as_posix()
        for link in p.links:
            if link.startswith(("mailto:", "javascript:", "data:")):
                continue
            u = urlsplit(urljoin(f"https://{HOST}/{rel}", link))
            if u.netloc != HOST:
                continue
            if link.startswith("/"):
                bad.append((rel, link, "root-absolute"))
            target = site / u.path.lstrip("/")
            if target.is_dir():
                target = target / "index.html"
            if not target.is_file():
                bad.append((rel, link, "missing"))
    return bad


class SiteUrls(unittest.TestCase):
    def tracked_text(self):
        names = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True,
                               capture_output=True, text=True).stdout.split("\0")
        for name in filter(None, names):
            if name.startswith(SKIP):
                continue
            try:
                yield name, (ROOT / name).read_text()
            except (UnicodeDecodeError, OSError):
                continue

    def test_no_file_names_the_old_site_url(self):
        old = re.compile(r"fission-systems\.github\.io|\.github\.io/\$\{")
        hits = [n for n, text in self.tracked_text() if old.search(text)]
        self.assertEqual(hits, [], "link the site as https://bench.fission-systems.dev/")

    def test_no_page_assumes_the_freshbench_path_prefix(self):
        root_abs = re.compile(r"""(?:href|src)\s*=\s*["']/freshbench\b|url\(\s*/freshbench\b""")
        hits = [n for n, text in self.tracked_text() if root_abs.search(text)]
        self.assertEqual(hits, [])

    def test_landing_pages_link_only_to_things_that_exist_at_the_root(self):
        with tempfile.TemporaryDirectory() as t:
            assemble_landing.assemble(ROOT, t)
            self.assertTrue((Path(t) / "ko" / "index.html").is_file())
            self.assertEqual(broken_links(t), [])

    def test_the_checker_finds_a_broken_and_a_root_absolute_link(self):
        with tempfile.TemporaryDirectory() as t:
            (Path(t) / "a").mkdir()
            (Path(t) / "index.html").write_text('<a href="a/">ok</a><a href="gone.html">x</a>')
            (Path(t) / "a" / "index.html").write_text('<a href="/freshbench/index.html">x</a><a href="../index.html">ok</a>')
            self.assertEqual(
                sorted(broken_links(t)),
                [("a/index.html", "/freshbench/index.html", "missing"),
                 ("a/index.html", "/freshbench/index.html", "root-absolute"),
                 ("index.html", "gone.html", "missing")])


if __name__ == "__main__":
    unittest.main()
