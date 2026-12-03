"""Whether a binary's output is reused after a kill at the memory cap is decided
per binary by the harness (`reuse.rs`, with the number of binaries run at once),
not by a job-wide marking in the workflow: a marking there made every output of
a job unreusable, and the binaries that ran first and failed under the tool's
own limit were then rerun every sweep."""
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()


class OomKillsAreNotMarkedPerJobTest(unittest.TestCase):
    def provenance_step(self):
        return WORKFLOW.split("- name: provenance")[1].split("- uses: actions/upload-artifact")[0]

    def test_the_provenance_step_no_longer_makes_a_job_unreusable(self):
        step = self.provenance_step()
        self.assertNotIn("reusable = false", step)
        self.assertNotIn("fb-jobs", WORKFLOW)

    def test_the_kill_count_is_still_uploaded_for_information(self):
        self.assertIn('cp "$RUNNER_TEMP/oom-kills" "$RUNNER_TEMP/up/oom-kills.txt"', self.provenance_step())

    def test_the_harness_decides_per_binary_with_the_jobs_it_ran_with(self):
        main = (ROOT / "crates/freshbench/src/main.rs").read_text()
        self.assertIn("reuse::reusable(&records, jobs)", main)
        self.assertIn("reuse::listing_reusable(error.as_deref(), jobs)", main)


if __name__ == "__main__":
    unittest.main()
