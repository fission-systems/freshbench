"""Every ci script a workflow (or a ci shell script) runs must import the way
the workflow runs it.

`python3 ci/x.py` puts ci/ on sys.path[0], not the repository root, while the
unit tests import `ci.x` from the root. A `from ci.y import ...` inside x then
passes every test and fails in CI (sample.yml run 47005899193). This test reads
the real command lines and loads each script under the same sys.path the
command gives it, without running its main block.
"""

import re
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# `python3 ci/x.py`, or `python "$here/ci/x.py"` from a ci script that runs from any directory
SCRIPT = re.compile(r"\bpython3?\s+\"?(?:\$here/)?(ci/[A-Za-z0-9_]+\.py)\b")
MODULE = re.compile(r"\bpython3?\s+-m\s+(ci\.[A-Za-z0-9_]+)\b")

# Loads a script the way `python3 ci/x.py` does (sys.path[0] = the script's
# directory, the root not on the path) but under a run name other than
# __main__, so only its top level (the imports) executes.
LOAD = (
    "import runpy, sys; "
    "sys.path[0] = sys.argv[1]; "
    "runpy.run_path(sys.argv[2], run_name='entrypoint_check')"
)


def commands():
    """(source file, kind, target) for every python ci command line."""
    found = []
    sources = sorted((ROOT / ".github" / "workflows").glob("*.yml")) + sorted(
        (ROOT / "ci").glob("*.sh")
    )
    for src in sources:
        text = src.read_text()
        found += [(src.name, "script", m) for m in SCRIPT.findall(text)]
        found += [(src.name, "module", m) for m in MODULE.findall(text)]
    return found


def load(kind, target):
    if kind == "script":
        path = ROOT / target
        args = [sys.executable, "-c", LOAD, str(path.parent), str(path)]
    else:
        args = [sys.executable, "-c", f"import importlib; importlib.import_module({target!r})"]
    return subprocess.run(args, cwd=ROOT, capture_output=True, text=True, timeout=120)


class WorkflowEntrypointsTest(unittest.TestCase):
    def test_the_command_lines_are_found(self):
        targets = {t for _, _, t in commands()}
        # the scripts of the sample workflows and of the sweep are all seen
        for want in ("ci/sample_sweep.py", "ci/fetch_sample_section.py",
                     "ci/sample_only_guard.py", "ci/sweep_plan.py", "ci/leaderboard_gate.py",
                     "ci/corpora.py", "ci/corpus_pages.py"):
            self.assertIn(want, targets)

    def test_every_entrypoint_imports_as_the_workflow_runs_it(self):
        for src, kind, target in sorted(set(commands())):
            with self.subTest(source=src, target=target):
                if kind == "script":
                    self.assertTrue((ROOT / target).is_file(), f"{src} runs missing {target}")
                r = load(kind, target)
                self.assertEqual(r.returncode, 0, f"{src}: {target} does not import:\n{r.stderr[-2000:]}")

    def test_a_package_import_without_the_root_is_caught(self):
        # the failure this test exists for, on a throwaway script
        probe = ROOT / "ci" / "_entrypoint_probe.py"
        probe.write_text("from ci.sample_others import select\n")
        try:
            self.assertNotEqual(load("script", "ci/_entrypoint_probe.py").returncode, 0)
        finally:
            probe.unlink()


if __name__ == "__main__":
    unittest.main()
