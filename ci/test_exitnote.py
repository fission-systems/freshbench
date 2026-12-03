"""Adapters that run the tool as a child say how it ended in the form
`freshbench` uses (`[signal: 9 (SIGKILL)]`, `[exit status: N]`), so a kill at
the memory cap is read as one (`adapters::is_oom_kill`) wherever the adapter
catches it."""
import importlib.util
import re
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("exitnote", ROOT / "adapters/common/exitnote.py")
exitnote = importlib.util.module_from_spec(spec)
spec.loader.exec_module(exitnote)


class EndedTest(unittest.TestCase):
    def test_a_real_child_killed_by_sigkill(self):
        p = subprocess.run(["sh", "-c", "kill -9 $$"])
        self.assertEqual(p.returncode, -9)
        self.assertEqual(exitnote.ended(p.returncode), "[signal: 9 (SIGKILL)]")

    def test_other_endings(self):
        self.assertEqual(exitnote.ended(0), "")
        self.assertEqual(exitnote.ended(None), "")
        self.assertEqual(exitnote.ended(3), "[exit status: 3]")
        self.assertEqual(exitnote.ended(137), "[exit status: 137]")
        self.assertEqual(exitnote.ended(-11), "[signal: 11 (SIGSEGV)]")
        self.assertEqual(exitnote.ended(-200), "[signal: 200 (signal 200)]")


class EveryAdapterSaysItTest(unittest.TestCase):
    """No adapter writes a child's return code in words of its own without the
    standard form beside it."""

    ADAPTERS = [p for p in sorted((ROOT / "adapters").glob("*/run")) + [ROOT / "adapters/common/kuna_family.py"]]

    def test_a_line_that_reports_a_childs_return_code_has_the_standard_note(self):
        said = re.compile(r"exited \{|was killed by signal|exit status \{")
        for path in self.ADAPTERS:
            for n, line in enumerate(path.read_text().splitlines(), 1):
                if said.search(line):
                    self.assertTrue("ended(" in line or "[exit status: " in line or "[signal: " in line,
                                    f"{path.relative_to(ROOT)}:{n}: {line.strip()}")

    def test_the_adapters_that_use_it_can_import_it(self):
        for path in self.ADAPTERS:
            text = path.read_text()
            if "ended(" in text:
                self.assertIn("from exitnote import ended", text, str(path))
                r = subprocess.run([sys.executable, "-m", "py_compile", str(path)], capture_output=True, text=True)
                self.assertEqual(r.returncode, 0, r.stderr)


if __name__ == "__main__":
    unittest.main()
