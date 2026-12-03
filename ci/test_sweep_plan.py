import gzip
import json
import tempfile
import unittest
from pathlib import Path

from ci.sweep_plan import TOTAL_PARALLEL, arch_of, plan, population, tools_for, weighted_share
from ci.sweep_weights import weights as job_weights


class SweepPlanTest(unittest.TestCase):
    def manifest(self, paths):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        p = Path(tmp.name) / "manifest.jsonl.gz"
        with gzip.open(p, "wt") as f:
            for path in paths:
                f.write(json.dumps({"path": path, "size": 1, "sha256": "x"}) + "\n")
        return p

    def test_arch_from_build_name(self):
        self.assertEqual(arch_of("gcc-O0"), "x86_64")
        self.assertEqual(arch_of("clang-O2-noinline"), "x86_64")
        self.assertEqual(arch_of("i686-gcc-O2"), "i686")
        self.assertEqual(arch_of("armv7-clang-Os"), "armv7")
        self.assertEqual(arch_of("aarch64-gcc-O3"), "aarch64")

    def test_population_reads_only_truth_target_files(self):
        m = self.manifest([
            "truth/gcc-O0/p/targets.json", "truth/gcc-O2/p/targets.json",
            "truth/i686-gcc-O0/q/targets.json", "binaries/gcc-O0/p/b",
            "truth/gcc-O0/p/other.json",
        ])
        self.assertEqual(population(m), {"i686": {"q": ["i686-gcc-O0"]},
                                         "x86_64": {"p": ["gcc-O0", "gcc-O2"]}})

    def test_tools_without_evidence_skip_the_decompile_track(self):
        reg = {"a": {}, "b": {"decompile": False}, "c": {"llm": True}, "d": {"sweep": False}}
        self.assertEqual(tools_for(reg, "decompile"), ["a"])
        self.assertEqual(tools_for(reg, "boundaries"), ["a", "b"])

    def test_plan_covers_every_target_once_per_track(self):
        pop = {a: {"big": [f"{a}-b{i}" for i in range(3)], "p": [f"{a}-b0"], "q": [f"{a}-b1"]}
               for a in ("x86_64", "i686", "aarch64", "armv7")}
        slices = plan(pop, {"a": {}, "b": {"decompile": False}}, ["big"])
        self.assertEqual(len(slices), 4 * 2 * 2)
        for arch in pop:
            for track in ("decompile", "boundaries"):
                mine = [s for s in slices if s["arch"] == arch and s["track"] == track]
                covered = sorted(p for s in mine for p in s["projects"])
                self.assertEqual(covered, ["big", "p", "q"])
                big = next(s for s in mine if s["projects"] == ["big"])
                self.assertEqual(big["builds"], pop[arch]["big"])
                rest = next(s for s in mine if s["projects"] != ["big"])
                self.assertEqual(rest["builds"], [""])
        self.assertTrue(all(s["tools"] == ["a"] for s in slices if s["track"] == "decompile"))

    def test_plan_refuses_an_unknown_split_project_and_a_missing_arch(self):
        pop = {a: {"p": ["b"]} for a in ("x86_64", "i686", "aarch64", "armv7")}
        with self.assertRaises(ValueError):
            plan(pop, {"a": {}}, ["nope"])
        del pop["armv7"]
        with self.assertRaises(ValueError):
            plan(pop, {"a": {}}, [])

    def test_plan_refuses_a_matrix_over_256_jobs(self):
        pop = {a: {f"p{i}": ["b"] for i in range(30)} for a in ("x86_64", "i686", "aarch64", "armv7")}
        with self.assertRaises(ValueError):
            plan(pop, {f"t{i}": {} for i in range(9)}, [])

    def test_the_runs_share_one_cap(self):
        pop = {a: {"big": [f"{a}-b{i}" for i in range(12)], "p": [f"{a}-b0"]}
               for a in ("x86_64", "i686", "aarch64", "armv7")}
        for total in (16, 40, 41, 60):
            slices = plan(pop, {"a": {}}, ["big"], total)
            parallel = [s["max_parallel"] for s in slices]
            self.assertEqual(sum(parallel), total)
            self.assertTrue(max(parallel) - min(parallel) <= 1 and min(parallel) >= 1)
        # the remainder goes to the larger runs
        slices = plan(pop, {"a": {}}, ["big"], 17)
        self.assertEqual([s["projects"] for s in slices if s["max_parallel"] == 2], [["big"]])
        with self.assertRaises(ValueError):
            plan(pop, {"a": {}}, ["big"], 15)

    def test_checked_in_corpus_and_registry(self):
        root = Path(__file__).resolve().parent.parent
        reg = json.loads((root / "ci/tools.json").read_text())
        slices = plan(population(root / "corpus/m1/manifest.jsonl.gz"), reg, ["ComposersDesktop__CDP8"])
        # 16, and on every arch the runs of revng (sharded) beside the others':
        # 2 tracks x (ordinary projects, CDP8) each
        self.assertEqual(len(slices), 16 + 4 * 4)
        self.assertEqual(sum(s["max_parallel"] for s in slices), TOTAL_PARALLEL)
        for s in slices:
            self.assertLessEqual(len(s["tools"]) * len(s["projects"]) * len(s["builds"]) * len(s["shards"]), 256)

    def test_manifests_are_read_only_through_the_checked_fetch(self):
        """sweep.yml (reuse and weights) and sweep-collect take a `sweep-<id>` manifest
        through ci/fetch_artifacts.py, which checks that its run is sweep.yml on main;
        a plain `gh run download` of it would trust a forged artifact."""
        root = Path(__file__).resolve().parent.parent
        for name in ("sweep.yml", "sweep-collect.yml"):
            text = (root / ".github/workflows" / name).read_text()
            self.assertNotIn('-n "sweep-', text, name)
            self.assertIn("ci/fetch_artifacts.py", text, name)
        self.assertIn('"prev/sweep-$old/sweep.json"', (root / ".github/workflows/sweep.yml").read_text())
        self.assertNotIn("prev/sweep.json", (root / ".github/workflows/sweep.yml").read_text())
        collect = (root / ".github/workflows/sweep-collect.yml").read_text()
        self.assertNotIn("manifest/sweep.json", collect)


class ShardedToolTest(unittest.TestCase):
    ARCHES = ("x86_64", "i686", "aarch64", "armv7")

    def pop(self):
        return {a: {"big": [f"{a}-b{i}" for i in range(12)], "p": [f"{a}-b0"], "q": [f"{a}-b1"]}
                for a in self.ARCHES}

    def test_a_sharded_tool_gets_runs_of_its_own_on_that_arch_only(self):
        reg = {"a": {}, "slow": {"shards": {"armv7": 4}}}
        slices = plan(self.pop(), reg, ["big"])
        for arch in self.ARCHES:
            mine = [s for s in slices if s["arch"] == arch and s["track"] == "decompile"]
            if arch != "armv7":
                self.assertEqual([s["tools"] for s in mine], [["a", "slow"]] * 2, arch)
                self.assertTrue(all(s["shards"] == [""] for s in mine))
            else:
                self.assertEqual(sorted(map(tuple, (s["tools"] for s in mine))),
                                 [("a",), ("a",), ("slow",), ("slow",)])
                for s in mine:
                    self.assertEqual(s["shards"], ["0of4", "1of4", "2of4", "3of4"] if s["tools"] == ["slow"] else [""])

    def test_every_job_exists_once_and_the_shards_partition_each_one(self):
        reg = {"a": {}, "slow": {"shards": {"armv7": 4, "i686": 2}}}
        slices = plan(self.pop(), reg, ["big"])
        jobs = {}
        for s in slices:
            for p in s["projects"]:
                for t in s["tools"]:
                    for b in s["builds"]:
                        for sh in s["shards"]:
                            key = (s["arch"], s["track"], p, t, b)
                            jobs.setdefault(key, []).append(sh)
        for (arch, track, p, t, b), shards in jobs.items():
            want = {"slow": {"armv7": 4, "i686": 2}.get(arch, 1)}.get(t, 1)
            self.assertEqual(len(shards), want, (arch, p, t, b))
            self.assertEqual(len(set(shards)), want)
        # the unsplit projects of the other builds are covered too
        self.assertEqual({k[2] for k in jobs}, {"big", "p", "q"})

    def test_shards_count_in_the_cap_and_the_256_limit(self):
        reg = {"a": {}, "slow": {"shards": {"armv7": 4}}}
        slices = plan(self.pop(), reg, ["big"], 40)
        self.assertEqual(sum(s["max_parallel"] for s in slices), 40)
        for s in slices:
            self.assertLessEqual(s["max_parallel"], len(s["tools"]) * len(s["projects"]) * len(s["builds"]) * len(s["shards"]))
        big = {a: {f"p{i}": [f"{a}-b{j}" for j in range(12)] for i in range(20)} for a in self.ARCHES}
        with self.assertRaises(ValueError):
            plan(big, {"slow": {"shards": {"armv7": 30}}}, ["p0"])  # 12 builds x 30 shards

    def test_a_bad_shard_count_is_refused(self):
        for bad in (0, -1, "4", 2.5):
            with self.assertRaises(ValueError):
                plan(self.pop(), {"slow": {"shards": {"armv7": bad}}}, ["big"])

    def test_sharded_and_unsharded_job_names_are_one_job_of_a_project_and_tool(self):
        def job(name, minutes):
            return {"name": name, "status": "completed", "started_at": "2026-12-01T00:00:00Z",
                    "completed_at": f"2026-12-01T{minutes // 60:02d}:{minutes % 60:02d}:00Z"}
        jobs = [job("run (P, revng, , 0of4)", 60), job("run (P, revng, , 1of4)", 70),
                job("run (CDP8, revng, armv7-gcc-O0, 2of4)", 30), job("run (Q, kuna)", 1)]
        w = job_weights([("evaluate armv7 decompile [sweep a-1]", jobs)])
        self.assertEqual(w, {"armv7 decompile CDP8 revng": 30.0, "armv7 decompile P revng": 130.0,
                             "armv7 decompile Q kuna": 1.0})

    def test_checked_in_registry_shards_revng_on_every_arch_inside_the_matrix_limit(self):
        # owner decision 2026-12-03: rev.ng in 4 shards on every architecture
        # (armv7 since a3615ac00; x86_64, i686 and aarch64 with the solo rerun)
        root = Path(__file__).resolve().parent.parent
        reg = json.loads((root / "ci/tools.json").read_text())
        self.assertEqual(reg["revng"]["shards"], {"x86_64": 4, "i686": 4, "aarch64": 4, "armv7": 4})
        slices = plan(population(root / "corpus/m1/manifest.jsonl.gz"), reg, ["ComposersDesktop__CDP8"])
        revng = [s for s in slices if s["tools"] == ["revng"]]
        self.assertEqual({(s["arch"], s["track"]) for s in revng},
                         {(a, t) for a in ("x86_64", "i686", "aarch64", "armv7") for t in ("decompile", "boundaries")})
        for s in revng:
            self.assertEqual(s["shards"], ["0of4", "1of4", "2of4", "3of4"])
        # every other tool runs unsharded, beside the others
        for s in slices:
            if s["tools"] != ["revng"]:
                self.assertNotIn("revng", s["tools"])
                self.assertEqual(s["shards"], [""])
        for s in slices:
            self.assertLessEqual(len(s["tools"]) * len(s["projects"]) * len(s["builds"]) * len(s["shards"]), 256)
        self.assertEqual(sum(s["max_parallel"] for s in slices), TOTAL_PARALLEL)


class WeightedShareTest(unittest.TestCase):
    def pop(self):
        return {a: {"big": [f"{a}-b{i}" for i in range(3)], "p": [f"{a}-b0"], "q": [f"{a}-b1"]}
                for a in ("x86_64", "i686", "aarch64", "armv7")}

    def test_shares_follow_the_expected_work_and_sum_to_the_cap(self):
        # armv7's jobs took ten times as long as every other arch's
        w = {f"{a} {t} {p} {tool}": (100.0 if a == "armv7" else 10.0)
             for a in ("x86_64", "i686", "aarch64", "armv7") for t in ("decompile", "boundaries")
             for p in ("big", "p", "q") for tool in ("a", "b")}
        slices = plan(self.pop(), {"a": {}, "b": {}}, ["big"], 40, w)
        self.assertEqual(sum(s["max_parallel"] for s in slices), 40)
        arm = sum(s["max_parallel"] for s in slices if s["arch"] == "armv7")
        x86 = sum(s["max_parallel"] for s in slices if s["arch"] == "x86_64")
        self.assertGreater(arm, x86)
        self.assertTrue(all(s["max_parallel"] >= 1 for s in slices))

    def test_longest_projects_and_tools_come_first(self):
        w = {"x86_64 decompile p slow": 90.0, "x86_64 decompile p fast": 1.0,
             "x86_64 decompile q slow": 300.0, "x86_64 decompile q fast": 1.0}
        pop = {a: {"p": [f"{a}-b0"], "q": [f"{a}-b0"]} for a in ("x86_64", "i686", "aarch64", "armv7")}
        slices = plan(pop, {"fast": {}, "slow": {}}, [], 16, w)
        s = next(s for s in slices if s["arch"] == "x86_64" and s["track"] == "decompile")
        self.assertEqual(s["projects"], ["q", "p"])
        self.assertEqual(s["tools"], ["slow", "fast"])

    def test_a_share_never_exceeds_a_runs_jobs(self):
        slices = [{"tools": ["a"], "projects": ["p"], "builds": [""]},
                  {"tools": ["a", "b"], "projects": ["p", "q", "r"], "builds": [""]}]
        out = weighted_share(slices, 10, [1000.0, 1.0])
        self.assertEqual([s["max_parallel"] for s in out], [1, 6])
        with self.assertRaises(ValueError):
            weighted_share(slices, 1, [1.0, 1.0])

    def test_weights_sum_builds_and_skip_unfinished_jobs(self):
        jobs = [
            {"name": "run (P, revng, gcc-O0)", "status": "completed",
             "started_at": "2026-11-30T00:00:00Z", "completed_at": "2026-11-30T01:00:00Z"},
            {"name": "run (P, revng, gcc-O2)", "status": "completed",
             "started_at": "2026-11-30T00:00:00Z", "completed_at": "2026-11-30T00:30:00Z"},
            {"name": "run (Q, kuna)", "status": "in_progress", "started_at": "2026-11-30T00:00:00Z",
             "completed_at": None},
            {"name": "build", "status": "completed",
             "started_at": "2026-11-30T00:00:00Z", "completed_at": "2026-11-30T00:10:00Z"},
        ]
        w = job_weights([("evaluate armv7 decompile [sweep abc-1]", jobs), ("something else", jobs)])
        self.assertEqual(w, {"armv7 decompile P revng": 90.0})


if __name__ == "__main__":
    unittest.main()
