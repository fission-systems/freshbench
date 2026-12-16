import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

from ci.cpp_pilot_e2e import run_pipeline


class PilotPipelineTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.args = SimpleNamespace(out=Path(self.temp.name) / "result",
            freshbench=Path("freshbench"), pilot=Path("pilot-cpp"), build="gcc-O0",
            tool="kuna", jobs=1, binary_timeout=60, function_timeout=20, adapter=["adapter"])
        self.calls = []
        self.header = dict(language="cpp",complete=True,targets=2,digest="a"*64)
        self.live = "a\nb\n"
        self.result = "a\nb\n"

    def fake(self, cmd, check, stdout=None):
        self.assertTrue(check)
        self.calls.append(cmd)
        if cmd[1:3] == ["truth","build"]:
            json.dump(self.header, stdout)
        elif cmd[1] == "rescore":
            out = Path(cmd[cmd.index("--out")+1])
            out.write_text(self.result if "--truth" in cmd else self.live)
        elif cmd[1] == "qualify-language":
            json.dump(dict(rows=2,scored=1), stdout)

    def test_end_to_end_uses_truth_and_full_denominator(self):
        run_pipeline(self.args,self.fake)
        self.assertEqual([c[1] for c in self.calls],
            ["pilot","truth","truth","decompile","rescore","rescore","qualify-language","report"])
        self.assertIn("--corpus",self.calls[-1])
        self.assertIn("--truth-digest",self.calls[4])
        with self.assertRaises(FileExistsError):
            run_pipeline(self.args,self.fake)

    def test_partial_rows_and_inconsistent_truth_refused(self):
        self.result = "a\n"
        self.live = "a\n"
        with self.assertRaisesRegex(ValueError,"denominator"):
            run_pipeline(self.args,self.fake)
        self.args.out = self.args.out.with_name("other")
        self.live = "b\n"
        with self.assertRaisesRegex(ValueError,"different rows"):
            run_pipeline(self.args,self.fake)

    def test_fission_runs_through_its_built_in_path(self):
        self.args.tool = "fission"
        self.args.adapter = None
        self.args.fission_cli = Path("fission-bin/fission_cli")
        self.args.resource_root = Path("fission-bin/utils")
        run_pipeline(self.args, self.fake)
        decompile = next(c for c in self.calls if c[1] == "decompile")
        self.assertEqual(decompile[decompile.index("--tool") + 1], "fission")
        self.assertEqual(decompile[-4:], ["--fission-cli", "fission-bin/fission_cli",
                                          "--resource-root", "fission-bin/utils"])
        self.assertNotIn("--adapter", decompile)

    def test_the_way_to_run_the_tool_must_fit_the_tool(self):
        # fission with an adapter, or missing its resource root; another tool with
        # Fission's options or without an adapter: refused before anything runs
        for tool, adapter, cli, root in [("fission", ["adapter"], None, None),
                                         ("fission", None, Path("cli"), None),
                                         ("kuna", ["adapter"], Path("cli"), Path("utils")),
                                         ("kuna", None, None, None)]:
            self.args.tool, self.args.adapter = tool, adapter
            self.args.fission_cli, self.args.resource_root = cli, root
            with self.assertRaises(ValueError):
                run_pipeline(self.args, self.fake)
        self.assertEqual(self.calls, [])
        self.assertFalse(self.args.out.exists())

    def test_partial_truth_refused(self):
        self.header["complete"] = False
        with self.assertRaisesRegex(ValueError,"complete nonempty"):
            run_pipeline(self.args,self.fake)

if __name__ == "__main__":
    unittest.main()
