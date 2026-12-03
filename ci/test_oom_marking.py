"""After a kill at the memory cap, evaluate.yml's provenance step runs
`freshbench reuse-mark-kills` with the job's J and kill count (the fallback for
kills the call's own text does not show). These tests run the workflow's real
shell with a stand-in `freshbench` that records its arguments: removing the
call, or feeding it the wrong J or count, fails them. The marking itself is
tested in reuse.rs (`mark_after_kills`) and through the real binary in
crates/freshbench/tests/oom_fallback.rs."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()


def provenance_script():
    """The shell of the provenance step, up to the `provenance write` call."""
    step = WORKFLOW.split("- name: provenance")[1].split('"$FB" provenance write')[0]
    return "set -euo pipefail\n" + step.split("run: |\n", 1)[1]


@unittest.skipUnless(shutil.which("bash") and shutil.which("awk"), "needs bash")
class KillFallbackTest(unittest.TestCase):
    def run_step(self, jobs=None, kills=None):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            fb = t / "bins/target/release/freshbench"
            fb.parent.mkdir(parents=True)
            fb.write_text(f'#!/bin/sh\necho "$@" >> "{t}/calls"\n')
            fb.chmod(0o755)
            if jobs is not None:
                (t / "fb-jobs").write_text(f"{jobs}\n")
            if kills is not None:
                (t / "oom-kills").write_text("".join(f"{k}\n" for k in kills))
            r = subprocess.run(["bash", "-c", provenance_script()], capture_output=True, text=True,
                               env={"RUNNER_TEMP": tmp, "PATH": "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin"})
            self.assertEqual(r.returncode, 0, r.stderr)
            calls = (t / "calls").read_text().splitlines() if (t / "calls").exists() else []
            return calls, (t / "up" / "oom-kills.txt").exists()

    def mark_call(self, calls):
        got = [c for c in calls if c.startswith("reuse-mark-kills")]
        self.assertEqual(len(got), 1, calls)
        return got[0]

    def test_the_job_s_binaries_at_once_and_the_sum_of_its_kills_are_passed(self):
        calls, uploaded = self.run_step(jobs=3, kills=[2, 3])
        self.assertTrue(self.mark_call(calls).endswith("--jobs 3 --kills 5"), calls)
        self.assertTrue(uploaded, "the kill count is still uploaded")

    def test_no_kills_is_passed_as_zero_and_an_unrecorded_j_counts_as_several(self):
        calls, uploaded = self.run_step(jobs=1)
        self.assertTrue(self.mark_call(calls).endswith("--jobs 1 --kills 0"), calls)
        self.assertFalse(uploaded)
        calls, _ = self.run_step(kills=[1])
        self.assertTrue(self.mark_call(calls).endswith("--jobs 2 --kills 1"), calls)

    def test_it_runs_before_the_provenance_is_written_and_the_run_steps_record_j(self):
        step = WORKFLOW.split("- name: provenance")[1]
        self.assertLess(step.index("reuse-mark-kills"), step.index('"$FB" provenance write'))
        self.assertEqual(WORKFLOW.count('echo "$J" > "$RUNNER_TEMP/fb-jobs"'), 2)

    def test_the_harness_decides_per_binary_with_the_jobs_it_ran_with(self):
        main = (ROOT / "crates/freshbench/src/main.rs").read_text()
        self.assertIn("reuse::reusable(&records, jobs)", main)
        self.assertIn("reuse::listing_reusable(error.as_deref(), jobs)", main)
        # the boundary track's deadline rewrite is called, not inlined
        self.assertIn("adapters::list_functions_within_export(&t, &input, asked, job)", main)


if __name__ == "__main__":
    unittest.main()
