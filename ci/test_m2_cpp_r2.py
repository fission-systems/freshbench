"""m2-cpp-r2: the proposed rule and its candidate snapshot (selection/m2-cpp-r2/).

The rule is the m2-cpp audit's proposal (selection/m2-cpp/audit-2026-12-21.md) under the owner's
candidate scope of 2026-12-21 (docs/rfc-m2-corpus.md 8.0, M2-D22). m2-cpp's own rule, snapshot and
verdicts are fixed and tested in ci/test_m2_qualify.py.
"""
import contextlib
import importlib.util
import io
import json
import os
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEL = ROOT / "selection" / "m2-cpp-r2"
RULE = json.loads((SEL / "rule.json").read_text())
R1 = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


en = load(ROOT / "selection" / "enumerate_created.py", "enumerate_created")


class RuleTest(unittest.TestCase):
    def test_the_rule_is_a_proposal_that_supersedes_r1(self):
        self.assertEqual((RULE["corpus"], RULE["status"]), ("m2-cpp-r2", "proposed"))
        self.assertIn("m2-cpp", RULE["supersedes"])
        self.assertNotIn("candidate_pool", RULE)  # D1, superseded by the scope
        self.assertEqual(set(RULE["superseded"]["decisions"]), {"D1", "D3", "D6"})
        for key in ("D2 infrastructure handling", "D4 build image", "D5 build failure evidence", "license_gate"):
            self.assertIn(key, RULE["open_decisions"])
        # what the scope did not touch is r1's
        for key in ("projects", "arches", "compilers", "configs", "o0_min_eligible_functions",
                    "max_rows_per_project_build", "require_rela_text", "budget_s", "container"):
            self.assertEqual(RULE[key], R1[key], key)
        self.assertEqual(RULE["candidates"]["github_language"], "C++")
        # M2-D28: r2's gate, not r1's, whose verdicts stay as recorded
        for key in ("exclude_prebuilt", "c_relocations"):
            self.assertIs(RULE[key], True, key)
            self.assertNotIn(key, R1)
        # r1 is unchanged by r2
        self.assertEqual(R1["candidates"]["created_on_or_after"], "2026-01-01T00:00:00Z")
        self.assertEqual(R1["candidates"]["stars"], [50, 3000])

    def test_the_candidate_scope_of_2026_12_21(self):
        # owner, second set (docs/rfc-m2-corpus.md 8.0, M2-D22): no cutoff, no star cap, every OSI
        # licence and other, 2 GiB, star bands
        c = RULE["candidates"]
        self.assertNotIn("created_on_or_after", c)
        self.assertNotIn("root_commit_on_or_after", RULE)
        self.assertEqual((c["stars"], c["max_size_kb"], RULE["license_gate"]), ([50, None], 2097152, "github-osi"))
        self.assertEqual(len(c["licenses"]), 39)
        self.assertEqual(c["licenses"]["other"], "NOASSERTION")
        self.assertIn("gpl-3.0", c["licenses"])
        self.assertNotIn("cc0-1.0", c["licenses"])  # not OSI-approved
        s = RULE["popularity_strata"]
        self.assertEqual([b["stars"] for b in s["bands"]], [[50, 499], [500, 4999], [5000, None]])
        en.check_strata(RULE)
        self.assertEqual(s["share"]["per_band"], {'50-499': 10, '500-4999': 10, '>=5000': 10})
        self.assertEqual(s["pin_prefix"]["per_band"], {k: s["pin_prefix"]["multiple"] * v
                                                       for k, v in s["share"]["per_band"].items()})
        self.assertEqual(RULE["strata"]["reference_build"], {'config': 'O0', 'arch': 'x86_64', 'compiler': 'gcc'})
        self.assertIn("not decided", RULE["strata"]["status"])


class ImageTest(unittest.TestCase):
    def test_the_pin_is_a_digest_whose_recorded_wrapper_has_the_c_relocation_switch(self):
        # c_relocations (M2-D28): build/fbcc.py has FB_C_RELOC_TRUTH, and the image was built with it
        pins = dict(l.split("=", 1) for l in (ROOT / "ci" / "pins.env").read_text().splitlines()
                    if l and not l.startswith("#"))
        self.assertIn("BUILD_IMAGE_CPP_R2", RULE["image"])
        pin = pins["BUILD_IMAGE_CPP_R2"]
        self.assertRegex(pin, r"^ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}$")
        record = (SEL / "toolchains.txt").read_text()  # written by the image-lang.yml run that built this digest
        self.assertIn(f"image={pin}\n", record)
        # build/fbcc.py at 905dc44, the image's commit; the drivers also ask the image itself (check_wrapper)
        self.assertIn("186a3fc819de7dd510ae0c860decfe66567dd57765ad3eb9dbf62b6ab87f59a6  /usr/local/bin/fbcc\n", record)


class SnapshotTest(unittest.TestCase):
    def test_the_snapshot_is_the_rules_window(self):
        # the open rule: no cutoff, OSI licences and other, star bands, a pinned prefix per band
        sel = str(SEL)
        self.assertEqual(en.audit_open(RULE, sel), [])
        head, rows = en.load_open(sel)
        self.assertEqual(head["corpus"], "m2-cpp-r2")
        self.assertEqual(RULE["snapshot"]["files"], {k: v["sha256"] for k, v in head["files"].items()})
        self.assertEqual((RULE["snapshot"]["taken"], RULE["snapshot"]["candidates"]), (head["snapshot"], head["count"]))
        self.assertTrue(all(r["language"] == "C++" for r in rows["candidates.jsonl.gz"]))
        self.assertEqual(head["counts"]["incomplete_results"], 0)
        # a slice whose pages held fewer results than its total_count is recorded, never hidden
        leaves = [q for q in rows["queries.jsonl.gz"] if q.get("leaf")]
        self.assertEqual(head["counts"]["search_shortfall"], sum(q["shortfall"] for q in leaves))
        self.assertFalse(os.path.exists(os.path.join(sel, "qualification.jsonl")))  # no verdict yet



if __name__ == "__main__":
    unittest.main()


class LargeBudgetTest(unittest.TestCase):
    """M2-D23: the large-repository budgets must fit the job they run in (qualify-m2-cpp-r2.yml's
    build and screen timeouts) and a hosted job's 6 hours."""

    def test_the_large_budgets_fit_a_hosted_job(self):
        import sys
        import yaml
        sys.path.insert(0, str(ROOT / "build"))
        import m2_qualify as mq
        r = mq.effective_rule(RULE)
        wf = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-cpp-r2.yml").read_text())
        self.assertLessEqual(mq.build_job_seconds(r), wf["jobs"]["build"]["timeout-minutes"] * 60)
        self.assertLessEqual(mq.screen_job_seconds(r), wf["jobs"]["screen"]["timeout-minutes"] * 60)


class WorkflowTest(unittest.TestCase):
    """qualify-m2-cpp-r2.yml: the shared driver on r2's rule, snapshot, image pin and run history.
    A workflow of its own, not an input of qualify-m2-cpp.yml: `plan` refuses while a finished run
    of its workflow left results that are not committed, so r1's runs would block every r2 window."""

    def setUp(self):
        import yaml
        flows = ROOT / ".github" / "workflows"
        self.text = (flows / "qualify-m2-cpp-r2.yml").read_text()
        self.wf = yaml.safe_load(self.text)
        self.jobs = self.wf["jobs"]
        self.r1 = yaml.safe_load((flows / "qualify-m2-cpp.yml").read_text())

    def test_manual_one_window_and_r2s_files(self):
        self.assertEqual(self.wf["name"], "qualify-m2-cpp-r2")
        self.assertEqual(list(self.wf[True]), ["workflow_dispatch"])
        self.assertEqual(self.wf["env"], {"RULE": "selection/m2-cpp-r2/rule.json",
                                          "SNAPSHOT": "selection/m2-cpp-r2",
                                          "PRIOR": "selection/m2-cpp-r2/qualification.jsonl"})
        self.assertNotIn("m2-cpp/", self.text)  # none of r1's files
        self.assertEqual(self.wf["permissions"], {"contents": "read"})
        self.assertEqual(self.wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})

    def test_plan_reads_r2s_pin_and_its_own_runs(self):
        run = self.jobs["plan"]["steps"][-1]["run"]
        self.assertIn('"${BUILD_IMAGE_CPP_R2:-}" =~ ^ghcr\\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}$', run)
        self.assertIn('echo "image=$BUILD_IMAGE_CPP_R2"', run)
        self.assertNotIn("BUILD_IMAGE_LANG", self.text)  # r1's image has no c_relocations switch
        self.assertIn("actions/workflows/qualify-m2-cpp-r2.yml/runs", run)
        self.assertNotIn("actions/workflows/qualify-m2-cpp.yml/runs", run)
        self.assertIn("for wf in sweep.yml evaluate.yml; do", run)
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", run)
        self.assertIn("-gt 128", run)  # two arches: at most 256 build jobs in one matrix
        self.assertEqual(128 * len(RULE["arches"]), 256)

    def test_every_job_is_r1s_step_for_step(self):
        for cmd in ("plan", "stale", "screen", "passed", "build", "decide"):
            self.assertIn(f"build/m2_qualify.py {cmd} ", self.text)
        for job in ("screen", "freshbench", "gather", "build"):
            self.assertEqual(self.jobs[job]["steps"], self.r1["jobs"][job]["steps"], job)
        self.assertEqual(self.jobs["build"]["strategy"], self.r1["jobs"]["build"]["strategy"])
        summary = self.jobs["decide"]["steps"][-2]["run"]
        self.assertIn("## m2-cpp-r2 qualification", summary)
        self.assertIn("selection/m2-cpp-r2/qualification.jsonl", summary)

    def test_no_window_opens_while_the_rule_is_proposed(self):
        import sys
        sys.path.insert(0, str(ROOT / "build"))
        import m2_qualify as mq
        with self.assertRaises(SystemExit) as e:
            mq.main(["plan", str(SEL / "rule.json"), str(SEL), "3"])
        self.assertIn("proposed", str(e.exception))
        # the status is all that stops it: the same rule, decided, opens one candidate per band
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "r.json").write_text(json.dumps({**RULE, "status": "decided"}))
            with contextlib.redirect_stdout(io.StringIO()) as out:
                mq.main(["plan", str(Path(d) / "r.json"), str(SEL), "3"])
        self.assertEqual([x["band"] for x in json.loads(out.getvalue())],
                         [b["name"] for b in RULE["popularity_strata"]["bands"]])
