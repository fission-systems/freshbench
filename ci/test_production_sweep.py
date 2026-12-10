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
