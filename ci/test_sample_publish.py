import json
import tempfile
import unittest
from pathlib import Path

from ci.sample_publish import main, problems, tool_policy
from ci.sample_tools import default

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = json.loads((ROOT / "ci" / "tools.json").read_text())


def section(registry=REGISTRY, evaluated=None, **overrides):
    required, excluded = tool_policy(registry)
    evaluated = required if evaluated is None else evaluated
    missing = sorted(set(required) - set(evaluated))
    out = {
        "sample": True,
        "label": "sample set",
        "tools": [{"tool": t, "kind": "rerun", "runs": ["1"]} for t in evaluated],
        "left_out_rows": 0,
        "info": {
            "run_id": "99",
            "run_date": "2026-12-16",
            "freshbench_commit": "0123456789abcdef",
            "sweep": None,
            "rerun": {t: {"version": t} for t in evaluated},
            "evaluate_run_dates": {},
            "others": {"status": "", "reason": "", "missing": [], "skipped": []},
        },
        "tool_set": {
            "complete": not missing and sorted(set(evaluated) - set(required)) == [],
            "required": required,
            "evaluated": evaluated,
            "missing": missing,
            "excluded": excluded,
        },
    }
    out.update(overrides)
    return out


class ToolPolicy(unittest.TestCase):
    def test_the_default_sample_excludes_sample_false_decompile_false_and_llm_tools_with_reasons(self):
        reg = {
            "ghidra": {},
            "revng": {"sample": False},
            "reko": {"decompile": False},
            "both": {"sample": False, "decompile": False},
            "bot": {"llm": True},
        }
        required, excluded = tool_policy(reg)
        self.assertEqual(required, ["ghidra"])
        self.assertEqual(set(excluded), {"revng", "reko", "both", "bot"})
        self.assertEqual(excluded["revng"], "excluded from the sample (sample: false)")
        self.assertEqual(excluded["reko"], "has no decompilation rows (decompile: false)")
        self.assertEqual(excluded["both"],
                         "has no decompilation rows (decompile: false); excluded from the sample (sample: false)")
        self.assertEqual(excluded["bot"], "LLM-based, not in the sample")

    def test_the_checked_in_registry_requires_the_default_sample_tools(self):
        required, excluded = tool_policy(REGISTRY)
        self.assertEqual(required, ["angr", "borer", "fission", "ghidra", "ghidra-rs", "kuna",
                                    "r2dec", "r2sleigh", "unlace", "zword"])
        self.assertEqual(excluded, {
            "b2r2": "has no decompilation rows (decompile: false)",
            "manifold": "has no decompilation rows (decompile: false)",
            "radare2": "has no decompilation rows (decompile: false)",
            "reko": "has no decompilation rows (decompile: false)",
            "revng": "excluded from the sample (sample: false)",
        })
        # the gate's required set is exactly what sample.yml's default matrix runs
        self.assertEqual(required, sorted(default(REGISTRY)))


class PublicationGate(unittest.TestCase):
    def test_a_complete_default_tool_set_and_full_row_coverage_pass(self):
        self.assertEqual(problems(section(), REGISTRY), [])

    def test_a_missing_required_tool_is_preview_only(self):
        required, _ = tool_policy(REGISTRY)
        evaluated = [t for t in required if t != "ghidra"]
        why = problems(section(evaluated=evaluated), REGISTRY)
        self.assertTrue(any("required tools were not evaluated" in w and "ghidra" in w for w in why), why)
        bad = section(evaluated=evaluated)
        bad["tool_set"]["complete"] = True
        self.assertTrue(problems(bad, REGISTRY))

    def test_an_extra_tool_outside_the_default_set_is_preview_only(self):
        required, _ = tool_policy(REGISTRY)
        bad = section(evaluated=required + ["revng"])
        why = problems(bad, REGISTRY)
        self.assertTrue(any("outside the default evaluation" in w and "revng" in w for w in why), why)

    def test_required_and_exclusion_reasons_must_match_the_registry(self):
        bad = section()
        bad["tool_set"]["required"] = bad["tool_set"]["required"][:-1]
        self.assertTrue(any("required tool set does not match" in w for w in problems(bad, REGISTRY)))
        bad = section()
        bad["tool_set"]["excluded"]["revng"] = "we did not feel like running it"
        self.assertTrue(any("exclusion reasons do not match" in w for w in problems(bad, REGISTRY)))

    def test_the_listed_tools_must_be_the_evaluated_tool_set(self):
        bad = section()
        bad["tools"] = bad["tools"][:-1]
        self.assertTrue(any("tools listed in results.json" in w for w in problems(bad, REGISTRY)))

    def test_missing_rows_are_preview_only(self):
        bad = section(left_out_rows=3)
        self.assertTrue(any("left_out_rows=3" in w for w in problems(bad, REGISTRY)))
        self.assertEqual(problems(section(left_out_rows=0), REGISTRY), [])

    def test_a_section_without_a_tool_set_record_is_refused(self):
        bad = section()
        del bad["tool_set"]
        self.assertEqual(problems(bad, REGISTRY),
                         ["no tool_set record: required, evaluated and exclusion reasons are missing"])

    def test_the_cli_exit_status_distinguishes_publishable_and_preview_only(self):
        with tempfile.TemporaryDirectory() as t:
            reg = Path(t) / "tools.json"
            reg.write_text(json.dumps(REGISTRY))
            good = Path(t) / "good.json"
            good.write_text(json.dumps(section()))
            self.assertEqual(main(["sample_publish.py", "check", str(good), "--registry", str(reg)]), 0)
            required, _ = tool_policy(REGISTRY)
            bad = Path(t) / "bad.json"
            bad.write_text(json.dumps(section(evaluated=required[:-1])))
            self.assertEqual(main(["sample_publish.py", "check", str(bad), "--registry", str(reg)]), 1)


if __name__ == "__main__":
    unittest.main()
