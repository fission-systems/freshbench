import json
import unittest
from pathlib import Path

from ci.sample_others import registered_tools, select, wanted_pairs

ROOT = Path(__file__).resolve().parent.parent
TOOLS = {"ghidra", "ghidra-rs", "angr", "kuna"}
PAIRS = {("a__b", "x86_64"), ("c__d", "armv7")}


def art(run, name):
    return {"run": run, "name": name}


class SampleOthers(unittest.TestCase):
    def test_only_the_samples_projects_and_architectures_of_registered_tools(self):
        arts = [art(1, "eval-a__b-x86_64-ghidra"), art(1, "eval-a__b-x86_64-angr"),
                art(2, "eval-c__d-armv7-kuna"),
                art(1, "eval-a__b-aarch64-ghidra"),       # an architecture the sample has not for it
                art(1, "eval-z__z-x86_64-ghidra"),        # a project the sample lacks
                art(1, "eval-a__b-x86_64-fission"),       # not a registered other tool
                art(1, "bound-a__b-x86_64-ghidra"),       # boundary track
                art(1, "eval-a__b-x86_64-mystery")]       # unregistered
        got = select(arts, PAIRS, TOOLS)
        self.assertEqual(got, [("1", "eval-a__b-x86_64-angr"), ("1", "eval-a__b-x86_64-ghidra"),
                               ("2", "eval-c__d-armv7-kuna")])

    def test_a_tool_run_in_shards_keeps_every_shard(self):
        arts = [art(5, f"eval-c__d-armv7-revng-s{k}of4") for k in range(4)]
        arts += [art(5, "eval-c__d-armv7-revng-armv7-gcc-O2-s1of4"),   # a split project, sharded
                 art(5, "eval-c__d-armv7-revng-sxof4"),                # not a shard
                 art(5, "eval-c__d-armv7-revng-s0of4-extra")]
        got = {n for _, n in select(arts, PAIRS, {"revng", "kuna"})}
        self.assertEqual(got, {f"eval-c__d-armv7-revng-s{k}of4" for k in range(4)}
                         | {"eval-c__d-armv7-revng-armv7-gcc-O2-s1of4"})

    def test_a_split_project_names_its_build_and_a_longer_tool_name_is_not_its_prefix(self):
        arts = [art(3, "eval-a__b-x86_64-ghidra-gcc-O2"), art(3, "eval-a__b-x86_64-ghidra-rs"),
                art(3, "eval-a__b-x86_64-ghidra-rs-clang-O0"), art(3, "eval-c__d-armv7-kuna-armv7-clang-Os")]
        # armv7-qualified build: the arch is part of the build name
        self.assertEqual({n for _, n in select(arts, PAIRS, {"ghidra", "ghidra-rs"})},
                         {"eval-a__b-x86_64-ghidra-gcc-O2", "eval-a__b-x86_64-ghidra-rs",
                          "eval-a__b-x86_64-ghidra-rs-clang-O0"})
        # `ghidra-rs` is not mistaken for `ghidra` + build `rs` when only ghidra is registered
        self.assertEqual(select([art(3, "eval-a__b-x86_64-ghidra-rs")], PAIRS, {"ghidra"}), [])
        self.assertEqual({n for _, n in select(arts, PAIRS, {"kuna"})},
                         {"eval-c__d-armv7-kuna-armv7-clang-Os"})

    def test_registry_skips_the_tool_under_test_and_tools_a_sweep_leaves_out(self):
        reg = json.loads((ROOT / "ci" / "tools.json").read_text())
        tools = registered_tools(reg)
        self.assertNotIn("fission", tools)
        self.assertIn("ghidra", tools)
        self.assertNotIn("manifold", tools)  # "sweep": false
        self.assertNotIn("b2r2", tools)      # "decompile": false

    def test_the_checked_in_sample_gives_its_projects(self):
        lines = (ROOT / "corpus" / "m1" / "sample.jsonl").read_text().splitlines()
        pairs = wanted_pairs(lines)
        self.assertTrue(all(arch in ("x86_64", "i686", "aarch64", "armv7") for _, arch in pairs))
        self.assertGreaterEqual(len({p for p, _ in pairs}), 18)
        with self.assertRaises(ValueError):
            wanted_pairs(['{"project": "a"}'])


if __name__ == "__main__":
    unittest.main()
