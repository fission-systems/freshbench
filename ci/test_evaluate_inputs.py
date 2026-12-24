"""evaluate.yml downloads a non-C job's inputs before it sets the tool up, on the
same runner. What that step installs must not reach the Python the tool runs in:
`ci/setup_tool.sh angr` refuses a package ci/angr-constraints.txt does not name
(evaluate run 51651568650), and the reuse key records the environment."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()


def step_script(name):
    step = WORKFLOW.split(f"- name: {name}\n", 1)[1].split("\n      - ", 1)[0]
    return step.split("run: |\n", 1)[1]


# records who was asked to do what; `-m venv DIR` makes DIR's own interpreter
INTERPRETER = """#!/bin/sh
if [ "$1 $2" = "-m venv" ]; then
  mkdir -p "$3/bin"; sed 's/^who=shared$/who=venv/' "$0" > "$3/bin/python"; chmod +x "$3/bin/python"; exit 0
fi
who=shared
echo "$who $*" >> "$CALLS"
"""


@unittest.skipUnless(shutil.which("bash"), "needs bash")
class NonCInputsTest(unittest.TestCase):
    def test_the_download_is_installed_and_run_outside_the_tools_python(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            (t / "path").mkdir()
            for name in ("python", "python3"):
                (t / "path" / name).write_text(INTERPRETER)
                (t / "path" / name).chmod(0o755)
            r = subprocess.run(["bash", "-c", step_script("verified non-C inputs")], capture_output=True,
                               text=True, env={"RUNNER_TEMP": tmp, "CALLS": f"{t}/calls", "CORPUS": "m2-go",
                                               "PROJECT": "o__r", "BUILD": "gc-Nl", "TRACK": "decompile",
                                               "MATRIX_ARCH": "x86_64", "PATH": f"{t}/path:/usr/bin:/bin"})
            self.assertEqual(r.returncode, 0, r.stderr)
            calls = (t / "calls").read_text().splitlines()
        shared = [c for c in calls if c.startswith("shared ")]
        self.assertEqual(shared, [], "the tool's interpreter installed or ran something")
        downloads = [c for c in calls if "ci/language_inputs.py" in c]
        self.assertEqual(len(downloads), 1, calls)
        self.assertIn("--corpus m2-go --project o__r --arch x86_64 --build gc-Nl", downloads[0])
        self.assertTrue(any("-m pip install" in c and "huggingface_hub==" in c for c in calls), calls)


if __name__ == "__main__":
    unittest.main()
