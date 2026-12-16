"""The opt-in stage log must not affect output or suppress errors."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ADAPTER = Path(__file__).resolve().parents[1] / "adapters" / "angr"
spec = importlib.util.spec_from_file_location("stage_profile", ADAPTER / "stage_profile.py")
profile = importlib.util.module_from_spec(spec)
spec.loader.exec_module(profile)


class StageProfileTests(unittest.TestCase):
    def test_disabled_and_missing_dir(self):
        with tempfile.TemporaryDirectory() as d:
            for dest in (None, os.path.join(d, "missing")):
                with profile.Profile(dest, "f").span("cfg_fast"):
                    pass
            self.assertEqual(list(Path(d).iterdir()), [])

    def test_exception_preserved_and_nested_spans(self):
        with tempfile.TemporaryDirectory() as d:
            p = profile.Profile(d, "f")
            with self.assertRaisesRegex(RuntimeError, "unchanged"):
                with p.span("evidence", "0x10"):
                    with p.span("unified_locals", "0x10"):
                        raise RuntimeError("unchanged")
            p.close()
            records = [json.loads(l) for l in next(Path(d).iterdir()).read_text().splitlines()]
            self.assertEqual([r["kind"] for r in records], ["meta", "begin", "begin", "end", "end"])
            self.assertEqual([r["status"] for r in records[-2:]], ["error", "error"])
            self.assertTrue(all(r["wall_ns"] >= 0 for r in records[-2:]))

    def test_adapter_records_identical_with_fake_angr(self):
        # No real angr installation is claimed; exercise the wiring through
        # the complete adapter with a tiny stand-in for the pinned API.
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "angr").mkdir()
            (root / "angr" / "__init__.py").write_text("""
from types import SimpleNamespace as NS
class Project:
    def __init__(self, *args, **kwargs):
        self.arch = NS(name="AMD64")
        self.analyses = NS(CFGFast=lambda **kw: NS(
            kb=NS(functions=NS(function=lambda addr: NS(addr=addr))),
            model=None), Decompiler=lambda fn, cfg: NS(codegen=NS(
                text="int f(void){return 0;}", map_pos_to_addr={},
                cfunc=NS(arg_list=[], get_unified_local_vars=lambda: {},
                         functy=NS(returnty="int")))))
""")
            (root / "angr" / "sim_variable.py").write_text("class SimStackVariable: pass\n")
            (root / "binary").write_bytes(bytes(18))
            (root / "addresses").write_text("0x10\n0x20\n")
            logs = root / "logs"
            logs.mkdir()
            args = [sys.executable, str(ADAPTER / "run"),
                    "--binary", str(root / "binary"), "--elf-base", "0x0",
                    "--addresses", str(root / "addresses"), "--out", str(root / "out")]
            env = dict(os.environ, PYTHONPATH=str(root))
            env.pop("FB_ANGR_PROFILE_DIR", None)
            subprocess.run(args, env=env, check=True)
            baseline = (root / "out").read_bytes()
            env["FB_ANGR_PROFILE_DIR"] = str(logs)
            subprocess.run(args, env=env, check=True)
            self.assertEqual(baseline, (root / "out").read_bytes())
            records = [json.loads(l) for l in next(logs.iterdir()).read_text().splitlines()]
            begins = [(r["stage"], r["address"]) for r in records if r["kind"] == "begin"]
            self.assertEqual(begins[:2], [("project", None), ("cfg_fast", None)])
            for address in ("0x10", "0x20"):
                for stage in ("decompiler", "evidence", "line_mappings", "unified_locals"):
                    self.assertIn((stage, address), begins)

    def test_abrupt_exit_leaves_begin(self):
        with tempfile.TemporaryDirectory() as d:
            code = "from stage_profile import Profile; import os, sys\np=Profile(sys.argv[1], 'f')\nwith p.span('cfg_fast'): os._exit(7)"
            env = dict(os.environ, PYTHONPATH=str(ADAPTER))
            r = subprocess.run([sys.executable, "-c", code, d], env=env)
            self.assertEqual(r.returncode, 7)
            records = [json.loads(l) for l in next(Path(d).iterdir()).read_text().splitlines()]
            self.assertEqual([r["kind"] for r in records], ["meta", "begin"])
            self.assertEqual(records[-1]["stage"], "cfg_fast")


if __name__ == "__main__":
    unittest.main()
