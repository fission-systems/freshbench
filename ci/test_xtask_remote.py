"""Mock remote mutations; fixtures test archived runner-minute calculation."""
import argparse
import contextlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from ci import xtask_remote as x, test_production_sweep as fixtures


def output(argv):
    with contextlib.redirect_stdout(io.StringIO()) as buf:
        rc = x.main(argv)
    return rc, json.loads(buf.getvalue())


class RemoteTests(unittest.TestCase):
    def test_real_m1_plan_is_internal_and_no_network(self):
        with patch.object(x, "gh", side_effect=AssertionError("unexpected remote call")):
            rc, result = output(["dispatch", "--corpus", "m1"])
        self.assertEqual(rc, 0)
        self.assertFalse(result["publishable"])
        self.assertIn("qualification=true", result["argv"])
        self.assertIn("reuse=none", result["argv"])
        _, slices = x.matrix("m1", 40)
        self.assertEqual(result["estimate"]["counts"], x.mode_counts(slices, "auto"))
        self.assertIsNone(result["estimate"]["estimated_runner_minutes"])

    def test_smoke_pins_single_job(self):
        args = ["smoke", "--corpus", "m1", "--project", "i-rinat__apulse", "--arch", "x86_64",
                "--build", "gcc-O0", "--tool", "kuna"]
        with patch.object(x, "gh", side_effect=AssertionError("unexpected remote call")):
            rc, r = output(args)
        self.assertEqual(rc, 0)
        self.assertIn("internal=true", r["argv"])
        self.assertIn("reuse_runs=[]", r["argv"])
        self.assertEqual(r["matrix_jobs"], 1)
        with patch.object(x, "gh", side_effect=AssertionError("unexpected remote call")):
            self.assertEqual(x.main([*args, "--execute"]), 1)

    def test_dispatch_requires_matrix_ack(self):
        with patch.object(x, "preflight"), patch.object(x, "gh", side_effect=AssertionError("POST")):
            self.assertEqual(x.main(["dispatch", "--execute", "--expected-sha", "a" * 40,
                                     "--accept-jobs", "1"]), 1)

    def test_dispatch_execution_is_internal_once(self):
        _, slices = x.matrix("m1", 40)
        jobs = x.mode_counts(slices, "auto")["matrix_jobs"]
        with patch.object(x, "preflight"), patch.object(x, "require_idle"), patch.object(x, "gh", return_value="url") as gh:
            rc, result = output(["dispatch", "--execute", "--expected-sha", "a" * 40, "--accept-jobs", str(jobs)])
        self.assertEqual(rc, 0)
        gh.assert_called_once()
        self.assertIn("qualification=true", gh.call_args.args)
        self.assertEqual(result["dispatch_response"], "url")

    def test_artifact_names_use_build_and_shard(self):
        slices = [dict(arch="x86_64", track="decompile", projects=["p"], tools=["t"],
                       builds=["gcc-O0"], shards=["0of4"])]
        self.assertEqual(x.artifact_map(slices, "x86_64", "decompile"),
                         {"run (p, t, gcc-O0, 0of4)": "eval-p-x86_64-t-gcc-O0-s0of4"})

    def test_paginated_rejects_duplicates_and_incomplete(self):
        with patch.object(x, "api", return_value='{"total_count":2,"artifacts":[{"id":1}]}'):
            with self.assertRaisesRegex(ValueError, "incomplete"):
                x.paginated("path", "artifacts")
        with patch.object(x, "api", return_value='{"total_count":2,"artifacts":[{"id":1}]} {"total_count":2,"artifacts":[{"id":1}]}'):
            with self.assertRaisesRegex(ValueError, "duplicate"):
                x.paginated("path", "artifacts")

    def test_retry_blocks_immutable_artifact_collision(self):
        s = dict(slices=[dict(arch="x86_64", track="decompile", projects=["p"], tools=["t"],
                               builds=[""], shards=[""])])
        r = dict(id=12, conclusion="failure", display_title="evaluate x86_64 decompile [sweep aaaaaaaaa-1]")
        with patch.object(x, "run_jobs", return_value=[{"name": "run (p, t)", "conclusion": "failure"}]), \
             patch.object(x, "paginated", return_value=[{"name": "eval-p-x86_64-t", "expired": False}]):
            with self.assertRaisesRegex(ValueError, "collide"):
                x.retry_preflight(s, r)

    def test_retry_build_failure_has_no_matrix(self):
        s = dict(slices=[dict(arch="x86_64", track="decompile", projects=["p"], tools=["t"],
                               builds=[""], shards=[""])])
        r = dict(id=12, conclusion="failure", display_title="evaluate x86_64 decompile [sweep aaaaaaaaa-1]")
        with patch.object(x, "run_jobs", return_value=[{"name": "build", "conclusion": "failure"}]), \
             patch.object(x, "paginated", return_value=[]):
            x.retry_preflight(s, r)

    def test_retry_job_listing_preserves_successes(self):
        r = {"id": 12, "run_attempt": 2}
        j1 = {"name": "run (p, t)", "id": 1, "run_id": 12, "conclusion": "success"}
        j2 = {"name": "run (q, t)", "id": 2, "run_id": 12, "conclusion": "failure"}
        j3 = {**j2, "id": 3, "conclusion": "success"}
        with patch.object(x, "attempt_jobs", side_effect=[{"jobs": [j1, j2]}, {"jobs": [j3]}]):
            self.assertEqual(x.run_jobs(r), [j1, j3])

    def test_collection_respects_cap_before_download(self):
        s = dict(slices=[dict(arch="x86_64", track="decompile", projects=["p"], tools=["t"],
                              builds=[""], shards=[""])])
        r = dict(id=12, conclusion="success", status="completed", run_attempt=1,
                 display_title="evaluate x86_64 decompile [sweep aaaaaaaaa-1]")
        with tempfile.TemporaryDirectory() as tmp, \
             patch.object(x, "run_jobs", return_value=[{"name": "run (p, t)", "conclusion": "success"}]), \
             patch.object(x, "paginated", return_value=[{"name": "eval-p-x86_64-t", "expired": False, "size_in_bytes": 20}]), \
             patch.object(x.archive_sweep, "archive", side_effect=AssertionError("download")):
            args = argparse.Namespace(out=Path(tmp)/"new", metadata_only=False, max_bytes=10)
            with self.assertRaisesRegex(ValueError, "exceed cap"):
                x.collect(args, None, s, [r], "token", {})

    def test_collect_retains_retried_attempt_metadata(self):
        s = dict(slices=[dict(arch="x86_64", track="decompile", projects=["p"], tools=["t"],
                              builds=[""], shards=[""])])
        r = dict(id=12, conclusion="success", status="completed", run_attempt=2,
                 display_title="evaluate x86_64 decompile [sweep aaaaaaaaa-1]")
        def archive(repo, path, out):
            out.mkdir()
            (out / "runs.json").write_text(json.dumps([r]))
        with tempfile.TemporaryDirectory() as tmp, patch.object(x, "run", return_value=r), \
             patch.object(x.archive_sweep, "archive", side_effect=archive), \
             patch.object(x, "attempt_jobs", side_effect=[{"jobs": [{"id": 1}]}, {"jobs": [{"id": 2}]}]), \
             contextlib.redirect_stdout(io.StringIO()):
            args = argparse.Namespace(out=Path(tmp)/"new", metadata_only=True, max_bytes=None)
            self.assertEqual(x.collect(args, None, s, [r], "token", {}), 0)
            self.assertTrue((args.out / "attempts/12/1.json").is_file())
            self.assertTrue((args.out / "attempts/12/2.json").is_file())

    def test_resume_refuses_qualification(self):
        s = dict(id="aaaaaaaaa-1", sha="a"*40, corpus="m1", qualification=True)
        r = dict(id=12, status="completed", conclusion="failure", run_attempt=1)
        with patch.object(x, "token", return_value="token"), \
             patch.object(x, "verified_manifest", return_value=(None, s)), \
             patch.object(x, "sweep_runs", return_value=[r]), \
             patch.object(x, "gh", side_effect=AssertionError("POST")):
            self.assertEqual(x.main(["resume", "--sweep", s["id"], "--run", "12", "--execute"]), 1)


class EstimateTests(unittest.TestCase):
    def setUp(self):
        f = fixtures.SweepEvidence()
        f.setUp()
        self.addCleanup(f.doCleanups)
        self.fixture = f

    def test_complete_historical_estimate_includes_overhead(self):
        f = self.fixture
        folder = f.qualification_fixture("aaaaaaaaa-100", 1, "auto")
        with patch.object(x.corpora, "CORPORA", f.c.pins):
            doc = x.estimate(f.slices, f.c.id, "auto", folder)
        self.assertEqual(doc["estimated_runner_minutes"], 6)
        self.assertEqual(doc["matched_jobs"], 6)
        self.assertEqual(doc["missing_jobs"], 0)

    def test_mode_mismatch_refused(self):
        f = self.fixture
        folder = f.qualification_fixture("aaaaaaaaa-100", 1, "auto")
        with patch.object(x.corpora, "CORPORA", f.c.pins), self.assertRaisesRegex(ValueError, "same corpus/mode"):
            x.estimate(f.slices, f.c.id, "off", folder)

    def test_partial_history_refused(self):
        f = self.fixture
        folder = f.qualification_fixture("aaaaaaaaa-100", 1, "auto")
        (folder / "jobs/1.json").unlink()
        with patch.object(x.corpora, "CORPORA", f.c.pins), self.assertRaisesRegex(ValueError, "not complete"):
            x.estimate(f.slices, f.c.id, "auto", folder)

    def test_changed_slice_reports_unknown_not_zero(self):
        f = self.fixture
        folder = f.qualification_fixture("aaaaaaaaa-100", 1, "auto")
        slices = [{**s, "tools": ["another"]} for s in f.slices]
        with patch.object(x.corpora, "CORPORA", f.c.pins):
            doc = x.estimate(slices, f.c.id, "auto", folder)
        self.assertEqual(doc["matched_jobs"], 1)
        self.assertIsNone(doc["estimated_runner_minutes"])
