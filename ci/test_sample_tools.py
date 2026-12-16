import json
import tempfile
import unittest
from pathlib import Path

from ci.sample_tools import default, info, main, matrix, runnable

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = {
    "alpha": {"repo": "a/a"},
    "fission": {"repo": "f/f"},
    "llm-tool": {"repo": "l/l", "llm": True, "version": "llm {X}"},
    "boundaries-only": {"repo": "b/b", "decompile": False, "version": "b {X}"},
    "beta": {"repo": "b/b", "version": "beta {BETA_TAG} sha256:{BETA_SHA256}"},
    "slow": {"repo": "s/s", "version": "slow {X}", "sample": False},
}
REGISTRY["alpha"]["version"] = "alpha {ALPHA_SHA}"


class MatrixTest(unittest.TestCase):
    def test_all_means_every_registered_non_llm_decompiler_in_registry_order(self):
        self.assertEqual(matrix(REGISTRY, []), ["alpha", "fission", "beta"])

    def test_a_tool_the_registry_keeps_off_the_sample_runs_only_when_named(self):
        self.assertNotIn("slow", matrix(REGISTRY, []))
        self.assertIn("slow", runnable(REGISTRY))
        self.assertEqual(matrix(REGISTRY, ["slow", "alpha"]), ["alpha", "slow"])
        # only an explicit false leaves a tool out
        for value in (True, None, 0, "false"):
            with self.subTest(value=value):
                self.assertEqual(default({"t": {"repo": "t/t", "sample": value}}), ["t"])

    def test_a_subset_keeps_registry_order(self):
        self.assertEqual(matrix(REGISTRY, ["beta", "alpha"]), ["alpha", "beta"])

    def test_tools_that_cannot_run_on_the_sample_are_refused(self):
        for bad in (["llm-tool"], ["boundaries-only"], ["nope"], ["alpha", "alpha"], "alpha", [1]):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                matrix(REGISTRY, bad)

    def test_the_real_registry_runs_every_decompiler_it_registers(self):
        registry = json.loads((ROOT / "ci" / "tools.json").read_text())
        tools = runnable(registry)
        self.assertIn("fission", tools)
        self.assertGreater(len(tools), 1)  # never Fission alone
        for t, i in registry.items():
            self.assertEqual(t in tools, not i.get("llm", False) and i.get("decompile", True) is not False, t)

    def test_the_real_registry_keeps_only_revng_off_the_default_list(self):
        # owner decision 2026-12-16: rev.ng's sample job did not finish within the
        # job limit; every other decompiler stays in the default list
        registry = json.loads((ROOT / "ci" / "tools.json").read_text())
        self.assertEqual(sorted(set(runnable(registry)) - set(default(registry))), ["revng"])
        self.assertIn("fission", default(registry))
        self.assertGreater(len(default(registry)), 1)  # never Fission alone
        for t, i in registry.items():
            self.assertIn(i.get("sample", True), (True, False), t)


class InfoTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.work = Path(self.tmp.name) / "sample-run"
        self.pins = Path(self.tmp.name) / "pins.env"
        self.pins.write_text("FISSION_SHA=abc123\nALPHA_SHA=a1\nBETA_TAG=v2\nBETA_SHA256=ff\nX=x1\n# comment\n")

    def ran(self, *tools, rows=True, results=True):
        for t in tools:
            if rows:
                (self.work / "rows").mkdir(parents=True, exist_ok=True)
                (self.work / "rows" / f"{t}.jsonl").write_text('{"x":1}\n')
            if results:
                (self.work / "root" / "results" / t).mkdir(parents=True, exist_ok=True)

    def make(self, tools):
        return info(REGISTRY, self.pins, tools, self.work, "77", "2026-12-15", "deadbeef")

    def test_every_tool_is_a_rerun_with_its_pinned_version_and_nothing_is_imported(self):
        self.ran("alpha", "fission", "beta")
        doc = self.make(["alpha", "fission", "beta"])
        self.assertEqual(doc["rerun"], {"alpha": {"version": "alpha a1"}, "fission": {"version": "fission abc123"},
                                        "beta": {"version": "beta v2 sha256:ff"}})
        self.assertEqual(doc["others"]["status"], "")
        self.assertIsNone(doc["sweep"])
        self.assertEqual((doc["run_id"], doc["run_date"], doc["freshbench_commit"]), ("77", "2026-12-15", "deadbeef"))

    def test_every_candidate_the_run_did_not_start_is_named_with_why(self):
        self.ran("alpha", "beta")
        doc = self.make(["alpha", "beta"])
        # fission was not named; slow is off the default list by the registry;
        # the LLM and boundaries-only tools are not candidates at all
        self.assertEqual(doc["not_run"], {"fission": "not_named", "slow": "sample_false"})
        self.ran("fission", "slow")
        self.assertEqual(self.make(["alpha", "fission", "beta", "slow"])["not_run"], {})

    def test_the_reasons_are_the_ones_the_page_knows(self):
        src = (ROOT / "crates/freshbench/src/sample.rs").read_text()
        for reason in ("sample_false", "not_named"):
            self.assertIn(f'&str = "{reason}";', src)

    def test_a_tool_without_rows_or_outputs_is_an_error_not_a_smaller_page(self):
        self.ran("alpha")
        self.ran("beta", rows=False)
        with self.assertRaisesRegex(ValueError, "beta: no rows"):
            self.make(["alpha", "beta"])
        self.ran("beta", results=False)
        (self.work / "root" / "results" / "beta").rmdir()
        with self.assertRaisesRegex(ValueError, "beta: no outputs"):
            self.make(["alpha", "beta"])

    def test_empty_rows_are_refused(self):
        self.ran("alpha")
        (self.work / "rows" / "alpha.jsonl").write_text("")
        with self.assertRaisesRegex(ValueError, "alpha: no rows"):
            self.make(["alpha"])

    def test_a_tool_the_run_did_not_start_is_refused(self):
        self.ran("alpha", "beta")
        with self.assertRaisesRegex(ValueError, "did not start"):
            self.make(["alpha"])

    def test_command_line_writes_the_file_or_fails(self):
        self.ran("alpha", "fission", "beta")
        reg = Path(self.tmp.name) / "tools.json"
        reg.write_text(json.dumps(REGISTRY))
        out = Path(self.tmp.name) / "info.json"
        args = ["info", "--registry", str(reg), "--pins", str(self.pins), "--work", str(self.work),
                "--run-id", "1", "--run-date", "2026-12-15", "--commit", "c", "--out", str(out)]
        self.assertEqual(main(args + ["--tools", "[]"]), 0)
        self.assertEqual(sorted(json.loads(out.read_text())["rerun"]), ["alpha", "beta", "fission"])
        self.assertEqual(main(args + ["--tools", '["llm-tool"]']), 1)
        self.assertEqual(main(["matrix", "--registry", str(reg), "--want", "not json"]), 1)


if __name__ == "__main__":
    unittest.main()
