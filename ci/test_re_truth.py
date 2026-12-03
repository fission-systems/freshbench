"""The RE-truth rebuild (docs/re-truth.md): the link-only wrapper and the workflow's limits."""

import importlib.util
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent
_spec = importlib.util.spec_from_file_location("re_truth_fbcc", ROOT / "ci" / "re_truth_fbcc.py")
fbcc = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(fbcc)


class LinkOnlyFlag(unittest.TestCase):
    def test_a_link_gets_emit_relocs(self):
        for args in (["-o", "prog", "a.o", "b.o", "-lm"], ["-shared", "-o", "lib.so", "x.o"],
                     ["-o", "prog", "prog.c"]):
            cmd = fbcc.command("/usr/local/bin/fbcc-gcc", args)
            self.assertEqual(cmd[-1], "-Wl,--emit-relocs", args)
            self.assertEqual(cmd[2:-1], args)

    def test_everything_else_is_passed_through_unchanged(self):
        for args in (["-c", "a.c", "-o", "a.o"], ["-E", "a.c"], ["-S", "a.c"], ["-M", "a.c"],
                     ["-r", "a.o", "-o", "b.o"], ["--fb-version"], ["--version"], ["-dumpversion"],
                     ["-print-file-name=crtbegin.o"], ["-###", "a.c"], []):
            cmd = fbcc.command("/usr/local/bin/fbcc-clang", args)
            self.assertEqual(cmd[2:], args, args)

    def test_the_image_wrapper_runs_under_the_name_it_was_called_by(self):
        cmd = fbcc.command("/usr/local/bin/fbcxx-clang", ["-c", "a.cc"])
        self.assertEqual(cmd[1], "/usr/local/lib/fbretruth/fbcxx-clang")

    def test_the_flag_is_not_added_twice(self):
        cmd = fbcc.command("fbcc-gcc", ["-o", "p", "a.o", "-Wl,--emit-relocs"])
        self.assertEqual(cmd.count("-Wl,--emit-relocs"), 1)


class Workflow(unittest.TestCase):
    def setUp(self):
        self.wf = yaml.safe_load((ROOT / ".github" / "workflows" / "re-truth.yml").read_text())

    def test_manual_only_and_read_only(self):
        on = self.wf.get("on", self.wf.get(True))
        self.assertEqual(list(on), ["workflow_dispatch"])
        self.assertEqual(self.wf["permissions"], {"contents": "read"})
        for name, job in self.wf["jobs"].items():
            self.assertNotIn("permissions", job, name)

    def test_at_most_40_jobs_at_once_on_hosted_runners(self):
        text = (ROOT / ".github" / "workflows" / "re-truth.yml").read_text()
        self.assertIn("if not 1 <= par <= 40", text)
        for name, job in self.wf["jobs"].items():
            self.assertEqual(job["runs-on"], "ubuntu-24.04", name)
        self.assertIn("max-parallel", self.wf["jobs"]["rebuild"]["strategy"])

    def test_nothing_is_published(self):
        text = (ROOT / ".github" / "workflows" / "re-truth.yml").read_text()
        for word in ("upload_folder", "upload_file", "create_commit", "HfApi", "HF_TOKEN", "secrets."):
            self.assertNotIn(word, text)


if __name__ == "__main__":
    unittest.main()
