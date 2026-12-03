#!/usr/bin/env python3
"""Assemble the landing page (site-bootstrap/) into OUTDIR, as pages.yml's bootstrap
job and the sample-only deploy both need it. If OUTDIR/sample/index.html exists
(the sample section was fetched there first) the landing page gets one link to it.

    assemble_landing.py OUTDIR
"""
import shutil
import sys
from pathlib import Path

LINK = '<a href="sample/index.html">Sample set (not a ranking)</a>'
ANCHOR = '<a href="#methodology">Methodology</a></nav>'


def assemble(root, out):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    html = (root / "site-bootstrap" / "index.html").read_text()
    if (out / "sample" / "index.html").is_file():
        if ANCHOR not in html:
            raise ValueError("the landing page has no primary nav to put the sample link in")
        html = html.replace(ANCHOR, ANCHOR.replace("</nav>", LINK + "</nav>"), 1)
    (out / "index.html").write_text(html)
    shutil.copy(root / "crates/freshbench/src/report.css", out / "theme.css")
    shutil.copy(root / "crates/freshbench/src/report-theme.js", out / "theme.js")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    assemble(Path(__file__).resolve().parent.parent, sys.argv[1])
