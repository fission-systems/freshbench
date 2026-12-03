"""ci/shard_costs.py: the pinned per-binary costs the shards are balanced by
(crates/freshbench/src/shard.rs reads the table and tests the assignment)."""
import json
import tempfile
import unittest
from pathlib import Path

from ci.shard_costs import costs

ROOT = Path(__file__).resolve().parent.parent
REG = {"slow": {"shards": {"x86_64": 4}}, "fast": {}}


def timing(root, tool, build, project, lines):
    d = Path(root) / "art" / "results" / tool / build / project
    d.mkdir(parents=True, exist_ok=True)
    (d / "timing.jsonl").write_text("".join(json.dumps(x) + "\n" for x in lines))


def line(tool, binary, wall, arch="x86_64", **extra):
    return {"tool": tool, "track": "decompile", "arch": arch, "binary": binary, "wall_s": wall, **extra}


class ShardCostsTest(unittest.TestCase):
    def test_only_sharded_tools_and_arches_and_the_first_run_counts(self):
        with tempfile.TemporaryDirectory() as t:
            timing(t, "slow", "gcc-O0", "p", [
                line("slow", "a", 3600.0),
                line("slow", "b", 600.0, solo_rerun={"first_usage": {"wall_s": 3600.0}}),
            ])
            timing(t, "slow", "armv7-gcc-O0", "p", [line("slow", "a", 99.0, arch="armv7")])
            timing(t, "fast", "gcc-O0", "p", [line("fast", "a", 5.0)])
            self.assertEqual(costs(REG, [t]), {"slow": {"x86_64": {"gcc-O0/p/a": 3600.0, "gcc-O0/p/b": 4200.0}}})

    def test_the_same_artifacts_give_the_same_table_and_a_repeat_keeps_the_highest(self):
        with tempfile.TemporaryDirectory() as t1, tempfile.TemporaryDirectory() as t2:
            timing(t1, "slow", "gcc-O0", "p", [line("slow", "a", 10.0)])
            timing(t2, "slow", "gcc-O0", "p", [line("slow", "a", 30.0)])
            self.assertEqual(costs(REG, [t1, t2]), costs(REG, [t2, t1]))
            self.assertEqual(costs(REG, [t1, t2])["slow"]["x86_64"]["gcc-O0/p/a"], 30.0)

    def test_the_checked_in_table_names_sharded_tools_and_whole_keys(self):
        table = json.loads((ROOT / "ci/shard_costs.json").read_text())
        reg = json.loads((ROOT / "ci/tools.json").read_text())
        self.assertTrue(table["source"])
        for tool, arches in table["costs"].items():
            for arch, binaries in arches.items():
                self.assertGreater(reg[tool]["shards"][arch], 1, (tool, arch))
                for key, cost in binaries.items():
                    self.assertEqual(len(key.split("/")), 3, key)
                    self.assertGreater(cost, 0, key)


if __name__ == "__main__":
    unittest.main()
