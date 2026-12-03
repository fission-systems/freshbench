"""The reusable tool-CI action (.github/actions/tool-ci) and its dogfood workflow
(.github/workflows/tool-ci.yml): pinned, injection-free, the same for every tool.

What the action computes is tested in Rust (`sample_diff`), and that the gate refuses
its artifact in ci/test_leaderboard_gate.py; this reads the YAML itself.
"""

import json
import re
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent
ACTION = ROOT / ".github" / "actions" / "tool-ci" / "action.yml"
DOGFOOD = ROOT / ".github" / "workflows" / "tool-ci.yml"
PINNED = re.compile(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")


def steps(doc):
    if "runs" in doc:
        return doc["runs"]["steps"]
    return [s for job in doc["jobs"].values() for s in job.get("steps", [])]


class ToolCiActionTest(unittest.TestCase):
    def setUp(self):
        self.action = yaml.safe_load(ACTION.read_text())
        self.dogfood = yaml.safe_load(DOGFOOD.read_text())

    def test_every_third_party_action_is_pinned_by_commit(self):
        for doc in (self.action, self.dogfood):
            for s in steps(doc):
                if "uses" in s and not s["uses"].startswith("./"):
                    self.assertRegex(s["uses"], PINNED)

    def test_no_expression_is_expanded_inside_a_script(self):
        # inputs reach the shell through env only (template injection)
        for doc in (self.action, self.dogfood):
            for s in steps(doc):
                self.assertNotIn("${{", s.get("run", ""), s.get("name", s.get("id")))
        for s in steps(self.action):
            if "run" in s:
                self.assertEqual(s["shell"], "bash")

    def test_the_action_never_branches_on_a_tool_name(self):
        names = json.loads((ROOT / "ci" / "tools.json").read_text())
        scripts = "\n".join(s.get("run", "") for s in steps(self.action))
        for name in names:
            with self.subTest(tool=name):
                # `--fission-cli` is the harness's own flag, not a test of the name
                self.assertIsNone(re.search(rf"(?<![\w-]){re.escape(name)}(?![\w-])", scripts))
        # the one use of the registry: the gate's LLM rule
        self.assertIn("(.[$t].llm // false) != true", scripts)

    def test_the_baseline_is_the_base_side_of_the_same_job(self):
        setup = next(s for s in steps(self.action) if s.get("id") == "setup")["run"]
        for check in ("no base run in this job", "another FreshBench", "other limits"):
            self.assertIn(check, setup)
        diff = next(s for s in steps(self.action) if s.get("id") == "diff")["run"]
        self.assertIn('"$FB_CI/base/rows/$TOOL.jsonl"', diff)
        self.assertIn("--registry", diff)

    def test_regressions_fail_after_the_report_is_out(self):
        names = [s.get("name") or s.get("uses", "") for s in steps(self.action)]
        last = steps(self.action)[-1]
        self.assertEqual(last["name"], "fail on regressions")
        self.assertLess(names.index("comment on the pull request"), names.index("fail on regressions"))
        upload = next(s for s in steps(self.action) if "upload-artifact" in s.get("uses", ""))
        self.assertIn("always()", upload["if"])

    def test_a_fork_gets_no_comment_and_a_summary(self):
        comment = next(s for s in steps(self.action) if s.get("name") == "comment on the pull request")
        self.assertIn('"$head_repo" != "$GITHUB_REPOSITORY"', comment["run"])
        self.assertIn("GITHUB_STEP_SUMMARY", comment["run"])

    def test_the_dogfood_runs_on_pull_requests_of_its_own_paths_only(self):
        on = self.dogfood[True] if True in self.dogfood else self.dogfood["on"]
        self.assertEqual(list(on), ["pull_request"])
        self.assertIn(".github/actions/tool-ci/**", on["pull_request"]["paths"])
        self.assertEqual(self.dogfood["permissions"], {})
        job = self.dogfood["jobs"]["fission"]
        self.assertEqual(job["permissions"], {"contents": "read", "pull-requests": "write"})
        sides = [s["with"]["side"] for s in job["steps"] if s.get("uses") == "./.github/actions/tool-ci"]
        self.assertEqual(sides, ["base", "head"])


if __name__ == "__main__":
    unittest.main()
