"""Diagnostic runner and milestone decision (no binaries executed)."""
import importlib.util
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

from ci import go_pilot_e2e as runner

p = Path(__file__).resolve().parents[1] / "selection/m2-go/decide.py"
spec = importlib.util.spec_from_file_location("go_decision", p)
decision = importlib.util.module_from_spec(spec)
spec.loader.exec_module(decision)


def args(out, **kw):
    a = dict(tool="kuna", out=out, pin="a"*64, freshbench=Path("fb"), pilot=Path("raw"),
             build="gc-Nl", jobs=1, binary_timeout=20, function_timeout=10, adapter=["adapter"],
             fission_cli=None, resource_root=None)
    a.update(kw)
    return SimpleNamespace(**a)


class GoPilotTests(unittest.TestCase):
    def fake(self, calls, mismatch=False):
        def run(cmd, check, stdout=None):
            calls.append(cmd)
            if cmd[1:3] == ["pilot", "prepare-go"]:
                json.dump({"stats":{"rows":2}}, stdout)
            elif cmd[1:3] == ["truth", "build"]:
                self.assertIn("--manifest", cmd)
                json.dump({"language":"go", "complete":True, "targets":2, "digest":"b"*64}, stdout)
            elif cmd[1] == "rescore":
                o = Path(cmd[cmd.index("--out")+1])
                o.write_text('{"outcome":"scored"}\n{"outcome":"no_output"}\n' +
                    ("\n" if mismatch and o.name=="live.jsonl" else ""))
            elif cmd[1] == "qualify-language":
                json.dump({"rows":2,"scored":1}, stdout)
        return run

    def test_pipeline_keeps_missing_rows_and_requires_pinned_live_match(self):
        with tempfile.TemporaryDirectory() as tmp:
            for mismatch in (False, True):
                a = args(Path(tmp) / str(mismatch))
                calls = []
                run = self.fake(calls, mismatch)
                if mismatch:
                    with self.assertRaisesRegex(ValueError, "different rows"):
                        runner.run_pipeline(a, run)
                else:
                    runner.run_pipeline(a, run)
                    steps = [c[1:3] for c in calls]
                    self.assertIn(["manifest","verify"], steps)
                    self.assertIn(["truth","verify"], steps)
                    self.assertTrue(any(c[0]=="report" for c in steps))
                    decompile = next(c for c in calls if c[1] == "decompile")
                    self.assertEqual(decompile[-2:], ["--adapter", "adapter"])

    def test_fission_runs_through_its_built_in_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            a = args(Path(tmp) / "out", tool="fission", adapter=None,
                     fission_cli=Path("fission-bin/fission_cli"),
                     resource_root=Path("fission-bin/utils"))
            calls = []
            runner.run_pipeline(a, self.fake(calls))
            decompile = next(c for c in calls if c[1] == "decompile")
            self.assertEqual(decompile[decompile.index("--tool") + 1], "fission")
            self.assertEqual(decompile[-4:], ["--fission-cli", "fission-bin/fission_cli",
                                              "--resource-root", "fission-bin/utils"])
            self.assertNotIn("--adapter", decompile)

    def test_the_way_to_run_the_tool_must_fit_the_tool(self):
        # fission with an adapter, or missing its resource root; another tool with
        # Fission's options or without an adapter: refused before anything runs
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            for tool, adapter, cli, root in [("fission", ["adapter"], None, None),
                                             ("fission", None, Path("cli"), None),
                                             ("kuna", ["adapter"], Path("cli"), Path("utils")),
                                             ("kuna", None, None, None)]:
                calls = []
                with self.assertRaises(ValueError):
                    runner.run_pipeline(args(out, tool=tool, adapter=adapter, fission_cli=cli,
                                             resource_root=root), self.fake(calls))
                self.assertEqual(calls, [])
                self.assertFalse(out.exists())

    def test_command_line_refuses_a_tool_option_that_does_not_fit(self):
        base = ["--freshbench", "fb", "--pilot", "raw", "--out", "out", "--pin", "a"*64]
        for argv in (["--tool", "fission", "--adapter", "adapter"],
                     ["--tool", "fission", "--fission-cli", "cli"],
                     ["--tool", "kuna"],
                     ["--tool", "kuna", "--jobs", "0", "--adapter", "adapter"]):
            with mock.patch("sys.argv", ["go_pilot_e2e.py", *base, *argv]), \
                 mock.patch.object(runner, "run_pipeline") as run, \
                 mock.patch("sys.stderr", io.StringIO()), self.assertRaises(SystemExit):
                runner.main()
            run.assert_not_called()
        with mock.patch("sys.argv", ["go_pilot_e2e.py", *base, "--tool", "fission",
                                     "--fission-cli", "cli", "--resource-root", "utils"]), \
             mock.patch.object(runner, "run_pipeline") as run:
            runner.main()
        self.assertEqual(run.call_args.args[0].fission_cli, Path("cli"))


class MilestoneTests(unittest.TestCase):
    def setUp(self):
        import hashlib
        repos = [{"full_name": name, "commit":"a"*40,
            "hash": hashlib.sha256(("freshbench-v1/"+name).encode()).hexdigest()}
            for name in ("a/x","b/y","c/z")]
        repos.sort(key=lambda r:r["hash"])
        for i,r in enumerate(repos): r["index"]=i
        self.c = {"repos":repos}
        self.rule = {"build_image_digest":"sha256:"+"f"*64,"projects":1,"max_candidates":2,"configs":["Nl","default"],
            "o0_min_eligible_functions":40,"o0_max_eligible_functions":600,"default_min_eligible_functions":1}

    def v(self, i, result="qualifies"):
        r=self.c["repos"][i]
        return {"index":i,"repo":r["full_name"],"commit":r["commit"],"result":result,
            "build_image_digest":self.rule["build_image_digest"],"reason":"build_failed","rows":{"Nl":42,"default":20},"raw_manifest_sha256":"b"*64,
            "prepared_manifest_sha256":"c"*64,"truth_digest":"d"*64,"offline":True,"dependency_licenses_ok":True}

    def test_order_pending_exhaustion_and_gates(self):
        self.assertEqual(decision.decide(self.rule,self.c,[self.v(1)])["next_start"],0)
        self.assertEqual(decision.decide(self.rule,self.c,[self.v(1),self.v(0,"rejected")])["last_index"],1)
        self.assertEqual(decision.decide(self.rule,self.c,[self.v(0,"rejected"),self.v(1,"rejected")])["state"],"exhausted")
        bad=self.v(0);bad["rows"]["Nl"]=39
        with self.assertRaises(ValueError):decision.decide(self.rule,self.c,[bad])
        bad=self.v(0);bad["commit"]="b"*40
        with self.assertRaises(ValueError):decision.decide(self.rule,self.c,[bad])


if __name__ == "__main__":
    unittest.main()
