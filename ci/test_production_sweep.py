"""Archived sweep comparisons fail closed on incomplete or partial evidence."""
import json
from pathlib import Path
import tempfile
import unittest

from ci import production_sweep as p, sweep_plan
from ci.test_corpora import Corpus


class SweepEvidence(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.c = Corpus(self.root, "test-prod", configs=("O0",))
        self.registry = {"kuna": {}}
        self.slices = sweep_plan.plan(sweep_plan.population(self.c.dir / "manifest.jsonl.gz"),
                                      self.registry, [], arches=["x86_64"])

    def fixture(self, name, sha, start, partial=False):
        d = self.root / name
        (d / "jobs").mkdir(parents=True)
        slices = self.slices[:1] if partial else self.slices
        ids, runs = [], []
        for index, s in enumerate(slices):
            rid = start + index
            ids.append(rid)
            runs.append(dict(id=rid, head_sha=sha * 40, run_attempt=1, status="completed",
                             conclusion="success", display_title=f"evaluate x86_64 {s['track']} [sweep {name}]"))
            job = dict(id=rid * 10, run_id=rid, name="run (p, kuna)", status="completed",
                       conclusion="success", started_at="2026-01-01T00:00:00Z",
                       completed_at="2026-01-01T00:01:00Z")
            self.write(d / "jobs" / f"{rid}.json", dict(total_count=1, jobs=[job]))
        self.write(d / "sweep.json", dict(id=name, corpus=self.c.id, qualify_run=self.c.meta["qualify_run"],
                                        sha=sha * 40, internal=True, reuse_runs=[], runs=ids, slices=slices))
        self.write(d / "runs.json", runs)
        self.write(d / "tools.json", self.registry)
        self.write(d / "environment.json", dict(tool_identities={"kuna": "digest"}, runner_image="runner",
                                                timeout_policy="standard", ged_budget=200000))
        return d

    @staticmethod
    def write(path, value):
        path.write_text(json.dumps(value))

    def compare(self, a, b):
        return p.compare(a, b, self.c.id, self.c.pins, a / "environment.json", b / "environment.json")

    def test_complete(self):
        a, b = self.fixture("base", "a", 1), self.fixture("head", "b", 3)
        result = self.compare(a, b)
        self.assertEqual(result["status"], "complete_observed_comparison")
        self.assertEqual(result["runner_minutes_ratio"], 1.0)

    def test_equal_partial_is_not_full(self):
        a, b = self.fixture("base", "a", 1, True), self.fixture("head", "b", 3, True)
        result = self.compare(a, b)
        self.assertEqual(result["status"], "blocked")
        self.assertFalse(result["baseline"]["full_plan_verified"])

    def test_missing_cancelled_and_paginated(self):
        a = self.fixture("base", "a", 1)
        (a / "jobs/1.json").unlink()
        runs = p.read(a / "runs.json")
        runs[0]["conclusion"] = "cancelled"
        self.write(a / "runs.json", runs)
        result, _ = p.audit(a, self.c.id, self.c.pins)
        self.assertEqual(result["status"], "blocked")
        self.assertNotIn("all_job_runner_minutes", result)
        listing = p.read(a / "jobs/2.json")
        listing["total_count"] = 2
        self.write(a / "jobs/2.json", listing)
        with self.assertRaisesRegex(ValueError, "pagination"):
            p.audit(a, self.c.id, self.c.pins)

    def test_reuse_and_environment(self):
        a, b = self.fixture("base", "a", 1), self.fixture("head", "b", 3)
        sweep = p.read(b / "sweep.json")
        sweep["reuse_runs"] = [123]
        self.write(b / "sweep.json", sweep)
        env = p.read(b / "environment.json")
        env["runner_image"] = "different"
        self.write(b / "environment.json", env)
        result = self.compare(a, b)
        self.assertEqual(result["status"], "blocked")
        self.assertEqual(len(result["issues"]), 2)

    def qualification_fixture(self, name, start, mode):
        d = self.fixture(name, "a", start)
        sweep = p.read(d / "sweep.json")
        sweep.update(qualification=True, truth_mode=mode, total_parallel=40, tag=f"internal/{name}")
        self.write(d / "sweep.json", sweep)
        for index, rid in enumerate(sweep["runs"]):
            path = d / "jobs" / f"{rid}.json"
            listing = p.read(path)
            job = listing["jobs"][0]
            listing["jobs"].append({**job, "id": rid*10+1, "name": "build"})
            if mode == "auto" and sweep["slices"][index]["track"] == "decompile":
                listing["jobs"].append({**job, "id": rid*10+2, "name": "truth_prepare (p)"})
            else:
                listing["jobs"].append({**job, "id": rid*10+2, "name": "truth_prepare", "conclusion": "skipped"})
            listing["jobs"].append({**job, "id": rid*10+3, "name": "sweep-collect", "conclusion": "skipped"})
            listing["total_count"] = len(listing["jobs"])
            self.write(path, listing)
        dispatch = int(name.split("-")[1])
        self.write(d / "dispatch.json", dict(id=dispatch, head_sha="a"*40, run_attempt=1, status="completed",
                                             conclusion="success", path=".github/workflows/sweep.yml",
                                             event="workflow_dispatch"))
        self.write(d / "dispatch-jobs.json", dict(total_count=1, jobs=[
            dict(id=dispatch*10, run_id=dispatch, name="start", status="completed", conclusion="success",
                 started_at="2026-01-01T00:00:00Z", completed_at="2026-01-01T00:01:00Z")]))
        return d

    def test_internal_same_revision_mode_comparison_counts_preparation_and_dispatch(self):
        a = self.qualification_fixture("aaaaaaaaa-100", 1, "off")
        b = self.qualification_fixture("aaaaaaaaa-101", 3, "auto")
        result = p.compare(a, b, self.c.id, self.c.pins, a / "environment.json",
                           b / "environment.json", mode_comparison=True)
        self.assertEqual(result["status"], "complete_observed_comparison")
        self.assertEqual(result["baseline"]["total_runner_minutes"], 5)
        self.assertEqual(result["candidate"]["total_runner_minutes"], 6)
        self.assertAlmostEqual(result["total_runner_minutes_ratio"], 5/6)
        self.assertEqual(self.compare(a, b)["status"], "blocked")

    def test_missing_pack_job_or_dispatch_blocks(self):
        a = self.qualification_fixture("aaaaaaaaa-100", 1, "auto")
        (a / "dispatch-jobs.json").unlink()
        res, _ = p.audit(a, self.c.id, self.c.pins)
        self.assertEqual(res["status"], "blocked")
        listing = p.read(a / "jobs/1.json")
        listing["jobs"] = [j for j in listing["jobs"] if not j["name"].startswith("truth_prepare")]
        listing["total_count"] = len(listing["jobs"])
        self.write(a / "jobs/1.json", listing)
        res, _ = p.audit(a, self.c.id, self.c.pins)
        self.assertEqual(res["status"], "blocked")
        self.assertTrue(any("preparation population" in x for x in res["issues"]))
