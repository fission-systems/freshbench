"""The borer adapter's list mode reads every function's end from the `end`
column of `borer functions --include-end` (borer v0.3.6, borer#35), in one
paged listing, and never lists starts without ends. A fake `borer` answers
from a scenario and logs the calls, so the tests see what the adapter asked
and what it wrote."""
import json
import os
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUN = ROOT / "adapters/borer/run"

FAKE = textwrap.dedent('''\
    #!/usr/bin/env python3
    import json, os, sys
    spec = json.load(open(os.environ["BORER_FAKE"]))
    args = sys.argv[1:]
    with open(os.environ["BORER_FAKE_LOG"], "a") as log:
        log.write(json.dumps(args) + "\\n")
    if args[0] != "functions":
        sys.exit(2)
    offset, n = int(args[3]), int(args[4])
    rows = spec["rows"]
    print(f"# showing {min(n, len(rows) - offset)} of {len(rows)} functions; 1 import thunks left out")
    print(spec["columns"])
    for r in rows[offset:offset + n]:
        print(r)
''')

COLUMNS = "# entry end size blocks instrs callers callees src name"


class ListFunctions(unittest.TestCase):
    def run_list(self, rows, columns=COLUMNS):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            fake = d / "borer"
            fake.write_text(FAKE)
            fake.chmod(0o755)
            (d / "spec.json").write_text(json.dumps({"rows": rows, "columns": columns}))
            env = {**os.environ, "BORER_BIN": str(fake), "BORER_FAKE": str(d / "spec.json"),
                   "BORER_FAKE_LOG": str(d / "log")}
            p = subprocess.run([sys.executable, str(RUN), "--list-functions", "--binary", str(d / "bin"),
                                "--elf-base", "0", "--out", str(d / "out.jsonl")],
                               capture_output=True, text=True, env=env)
            out = [json.loads(l) for l in (d / "out.jsonl").read_text().splitlines()] \
                if (d / "out.jsonl").exists() else None
            calls = [json.loads(l) for l in (d / "log").read_text().splitlines()]
            return p, out, calls

    def test_ends_come_from_the_end_column_of_one_paged_listing(self):
        rows = [f"{0x1000 + 0x40 * i:#x} {0x1000 + 0x40 * i + 0x23:#x} 30 2 9 1 0 sym f{i}" for i in range(301)]
        rows.append("0x9000 - 4 1 1 0 0 sub sub_9000")
        p, out, calls = self.run_list(rows)
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertEqual(len(out), 302)
        self.assertEqual(out[0], {"start": "0x1000", "end": "0x1023"})
        self.assertEqual(out[300], {"start": "0x5b00", "end": "0x5b23"})
        # an end borer does not give is null, never the start or a guess
        self.assertEqual(out[-1], {"start": "0x9000", "end": None})
        # two pages of `functions --include-end`, and no call per function
        self.assertEqual([c[0] for c in calls], ["functions", "functions"])
        self.assertTrue(all(c[-1] == "--include-end" for c in calls))
        self.assertEqual([c[3] for c in calls], ["0", "300"])

    def test_a_listing_without_the_end_column_is_an_error(self):
        # a borer that ignores --include-end prints the old table: no list without ends
        p, out, _ = self.run_list(["0x1000 30 2 9 1 0 sym f"],
                                  columns="# entry size blocks instrs callers callees src name")
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("end column", p.stderr)
        self.assertIsNone(out)


if __name__ == "__main__":
    unittest.main()
