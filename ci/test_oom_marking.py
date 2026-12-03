"""evaluate.yml's provenance step marks the outputs of a job where the memory
cap killed something as not reusable, except for a job that ran one binary at
a time (J=1), where the kill is the tool's own result for that binary."""
import json
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()


def marking_script():
    """The shell of the provenance step from `mkdir` to the end of the OOM
    marking (before the freshbench call)."""
    step = WORKFLOW.split("- name: provenance")[1].split("FB=\"$RUNNER_TEMP/bins")[0]
    return "set -euo pipefail\n" + step.split("run: |\n", 1)[1]


@unittest.skipUnless(shutil.which("jq") and shutil.which("bash"), "needs jq and bash")
class OomMarkingTest(unittest.TestCase):
    def run_job(self, jobs):
        """A job that was killed at the cap, run with J=`jobs` (None: unrecorded);
        returns (fresh entry, reused entry) of its reuse.jsonl after the step."""
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            (t / "up").mkdir()
            (t / "oom-kills").write_text("3\n")
            if jobs is not None:
                (t / "fb-jobs").write_text(f"{jobs}\n")
            fresh = {"key": "a", "reusable": True, "reused_from": None}
            fresh.pop("reused_from")
            reused = {"key": "b", "reusable": True, "reused_from": "42"}
            (t / "up" / "reuse.jsonl").write_text(json.dumps(fresh) + "\n" + json.dumps(reused) + "\n")
            (t / "up" / "found").mkdir()
            (t / "up" / "found" / "x.jsonl").write_text(
                json.dumps({"entry": {"key": "c", "reusable": True}}) + "\n")
            r = subprocess.run(["bash", "-c", marking_script()], capture_output=True, text=True,
                               env={"RUNNER_TEMP": tmp, "PATH": "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin"})
            self.assertEqual(r.returncode, 0, r.stderr)
            rows = [json.loads(x) for x in (t / "up" / "reuse.jsonl").read_text().splitlines()]
            found = json.loads((t / "up" / "found" / "x.jsonl").read_text())
            self.assertTrue((t / "up" / "oom-kills.txt").is_file(), "the kill count is still uploaded")
            return rows[0]["reusable"], rows[1]["reusable"], found["entry"]["reusable"]

    def test_side_by_side_jobs_offer_nothing_they_ran_for_reuse(self):
        for jobs in (2, 3, 4, None):
            self.assertEqual(self.run_job(jobs), (False, True, False), jobs)

    def test_a_job_of_one_binary_at_a_time_keeps_its_outputs_reusable(self):
        self.assertEqual(self.run_job(1), (True, True, True))

    def test_the_run_steps_record_how_many_binaries_ran_at_once(self):
        # both the decompile and the boundary step, after revng/armv7's J=1
        self.assertEqual(len(re.findall(r'echo "\$J" > "\$RUNNER_TEMP/fb-jobs"', WORKFLOW)), 2)


if __name__ == "__main__":
    unittest.main()
