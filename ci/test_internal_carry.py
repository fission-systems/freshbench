import json
import tempfile
import unittest
from pathlib import Path

from ci.internal_carry import assemble
from ci.leaderboard_gate import refuse_internal


def artifact(root, run, name, tool, scorer="s"):
    a = Path(root) / run / name
    (a / "rows").mkdir(parents=True)
    (a / "rows" / f"{tool}.jsonl").write_text(json.dumps({"tool": tool, "scorer": scorer}) + "\n")
    (a / "provenance.json").write_text(json.dumps({"tool": tool, "evaluate_run": run}))
    return a


class CarryTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.fresh, self.carry, self.out = self.root / "fresh", self.root / "carry", self.root / "run"
        artifact(self.fresh, "900", "eval-p-x86_64-fission", "fission")
        artifact(self.carry, "100", "eval-p-x86_64-fission", "fission")
        artifact(self.carry, "100", "eval-p-x86_64-ghidra", "ghidra")
        artifact(self.carry, "101", "bound-p-x86_64-angr", "angr")

    def test_the_other_tools_are_carried_and_the_old_one_is_the_baseline(self):
        marker = assemble(self.fresh, self.carry, "fission", self.out)
        self.assertEqual((marker["fresh_tool"], marker["fresh_runs"], marker["carried_from"]),
                         ("fission", ["900"], ["100", "101"]))
        self.assertTrue((self.out / "dl/900/eval-p-x86_64-fission/rows/fission.jsonl").is_file())
        self.assertTrue((self.out / "dl/100/eval-p-x86_64-ghidra/rows/ghidra.jsonl").is_file())
        self.assertTrue((self.out / "baseline/100/eval-p-x86_64-fission/rows/fission.jsonl").is_file())
        # the old Fission is not among what is compared
        self.assertFalse((self.out / "dl/100/eval-p-x86_64-fission").exists())
        self.assertEqual(json.loads((self.out / "INTERNAL.json").read_text())["internal"], True)

    def test_every_provenance_carries_the_flag_and_the_gate_refuses_the_run_everywhere(self):
        assemble(self.fresh, self.carry, "fission", self.out)
        for prov in self.out.rglob("provenance.json"):
            self.assertTrue(json.loads(prov.read_text())["internal"], prov)
        for d in (self.out, self.out / "dl", self.out / "dl/100/eval-p-x86_64-ghidra/rows",
                  self.out / "dl/900/eval-p-x86_64-fission"):
            with self.assertRaisesRegex(ValueError, "never published"):
                refuse_internal(d)

    def test_even_without_the_marker_the_flag_alone_refuses(self):
        assemble(self.fresh, self.carry, "fission", self.out)
        (self.out / "INTERNAL.json").unlink()
        with self.assertRaisesRegex(ValueError, "never published"):
            refuse_internal(self.out / "dl")

    def test_the_inputs_are_left_as_they_were(self):
        assemble(self.fresh, self.carry, "fission", self.out)
        for prov in list(self.fresh.rglob("provenance.json")) + list(self.carry.rglob("provenance.json")):
            self.assertNotIn("internal", json.loads(prov.read_text()), prov)

    def test_two_scorers_are_refused(self):
        artifact(self.carry, "102", "eval-p-x86_64-kuna", "kuna", scorer="other")
        with self.assertRaisesRegex(ValueError, "different scorers"):
            assemble(self.fresh, self.carry, "fission", self.out)

    def test_the_fresh_run_must_be_the_one_tool(self):
        artifact(self.fresh, "900", "eval-p-x86_64-ghidra", "ghidra")
        with self.assertRaisesRegex(ValueError, "alone"):
            assemble(self.fresh, self.carry, "fission", self.out)

    def test_nothing_to_carry_and_a_second_assembly_are_refused(self):
        only = self.root / "only"
        artifact(only, "100", "eval-p-x86_64-fission", "fission")
        with self.assertRaisesRegex(ValueError, "nothing to carry"):
            assemble(self.fresh, only, "fission", self.out)
        assemble(self.fresh, self.carry, "fission", self.out)
        with self.assertRaisesRegex(ValueError, "not empty"):
            assemble(self.fresh, self.carry, "fission", self.out)


if __name__ == "__main__":
    unittest.main()
