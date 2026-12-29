import gzip
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import yaml

from ci import corpora, language_qualification
from ci.sweep_plan import (TOTAL_PARALLEL, arch_of, plan, population, predicted_finish,
                           scheduled_share, tools_for, weighted_share)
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

    def test_more_projects_than_one_matrix_holds_take_several_runs(self):
        # 30 projects x 9 tools is 270 jobs; GitHub runs at most 256 from one matrix
        pop = {a: {f"p{i:02d}": ["b"] for i in range(30)} for a in ("x86_64", "i686", "aarch64", "armv7")}
        slices = plan(pop, {f"t{i}": {} for i in range(9)}, [])
        self.assertEqual(len(slices), 4 * 2 * 2)
        for arch in pop:
            for track in ("decompile", "boundaries"):
                mine = [s for s in slices if s["arch"] == arch and s["track"] == track]
                self.assertEqual([p for s in mine for p in s["projects"]], sorted(pop[arch]))
                for s in mine:
                    self.assertEqual(len(s["tools"]), 9)
                    self.assertLessEqual(len(s["tools"]) * len(s["projects"]), 256)

    def test_plan_refuses_one_job_group_over_256_jobs(self):
        # no list of projects can be divided enough when one project alone is too many
        pop = {a: {"p": ["b"]} for a in ("x86_64", "i686", "aarch64", "armv7")}
        with self.assertRaises(ValueError):
            plan(pop, {f"t{i}": {} for i in range(257)}, [], 300)

    def test_the_runs_share_one_cap(self):
        pop = {a: {"big": [f"{a}-b{i}" for i in range(12)], "p": [f"{a}-b0"]}
               for a in ("x86_64", "i686", "aarch64", "armv7")}
        for total in (16, 40, 41, 60):
            slices = plan(pop, {"a": {}}, ["big"], total)
            parallel = [s["max_parallel"] for s in slices]
            self.assertEqual(sum(parallel), total)
            self.assertTrue(min(parallel) >= 1)
        with self.assertRaises(ValueError):
            plan(pop, {"a": {}}, ["big"], 15)

    def test_without_earlier_times_the_shares_follow_the_job_counts(self):
        # 8 runs of 12 jobs and 8 of 1: a run of 1 job cannot use a second slot,
        # so every spare slot goes to the long runs and they end together
        pop = {a: {"big": [f"{a}-b{i}" for i in range(12)], "p": [f"{a}-b0"]}
               for a in ("x86_64", "i686", "aarch64", "armv7")}
        slices = plan(pop, {"a": {}}, ["big"], 40)
        self.assertEqual({(s["projects"][0], s["max_parallel"]) for s in slices},
                         {("big", 4), ("p", 1)})

    def test_checked_in_corpus_and_registry(self):
        root = Path(__file__).resolve().parent.parent
        reg = json.loads((root / "ci/tools.json").read_text())
        slices = plan(population(root / "corpus/m1/manifest.jsonl.gz"), reg, ["ComposersDesktop__CDP8"])
        # 4 archs x 2 tracks x (ordinary projects, CDP8) = 16, and ghidra, angr
        # and r2dec in sharded runs of their own on x86_64 and aarch64 (3 x 2 x
        # 2 x 2 = 24); rev.ng is out of sweeps (`"sweep": false`)
        self.assertEqual(len(slices), 40)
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

    def test_checked_in_registry_shards_the_tools_that_outrun_the_job_deadline(self):
        # m2-go qualification (run 51728786801): for openimsdk__open-im-server one
        # build took ghidra 509, angr 372 and r2dec 256 job-minutes, against the
        # 290-minute job deadline; on 4 shards the longest job was 181 minutes. A
        # function the deadline cuts off is FreshBench's failure, not the tool's.
        root = Path(__file__).resolve().parent.parent
        reg = json.loads((root / "ci/tools.json").read_text())
        corpus = root / "corpus/m2-go"
        meta = corpora.load("m2-go")
        slices = plan(population(corpus / "manifest.jsonl.gz"), language_qualification.eligible(meta, reg),
                      meta["split"], arches=tuple(meta["arches"]), tracks=("decompile",))
        four = ["0of4", "1of4", "2of4", "3of4"]
        for arch in ("x86_64", "aarch64"):
            for tool in ("ghidra", "angr", "r2dec"):
                mine = [s for s in slices if s["arch"] == arch and tool in s["tools"]]
                self.assertTrue(mine)
                for s in mine:
                    self.assertEqual(s["shards"], four, (arch, tool))
        for s in slices:
            if s["shards"] == four:
                self.assertIn(s["tools"], (["ghidra"], ["angr"], ["r2dec"]))

    def test_checked_in_registry_keeps_revng_out_of_sweeps(self):
        # owner decision 2026-12-08: rev.ng is left out of sweeps. It took 82% of
        # the job-hours of sweep a66f087e1 (972 of 1,182 finished hours) and kept
        # it running for days. It stays registered, with its 4 shards per arch
        # (owner decision 2026-12-03), for a run dispatched by hand.
        root = Path(__file__).resolve().parent.parent
        reg = json.loads((root / "ci/tools.json").read_text())
        self.assertIs(reg["revng"]["sweep"], False)
        self.assertEqual(reg["revng"]["shards"], {"x86_64": 4, "i686": 4, "aarch64": 4, "armv7": 4})
        self.assertNotIn("revng", tools_for(reg, "decompile"))
        self.assertNotIn("revng", tools_for(reg, "boundaries"))
        slices = plan(population(root / "corpus/m1/manifest.jsonl.gz"), reg, ["ComposersDesktop__CDP8"])
        for s in slices:
            self.assertNotIn("revng", s["tools"])
            # the only sharded runs are the deadline ones below
            if s["shards"] != [""]:
                self.assertIn(s["tools"], (["ghidra"], ["angr"], ["r2dec"]))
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

    def test_indivisible_long_job_does_not_steal_slots(self):
        # The old allocation treats 100 + 1 as divisible work; the 100-minute
        # job sets a floor no additional slot can improve.
        slices = [{"tools": ["a"], "projects": ["p", "q"], "builds": [""]},
                  {"tools": ["a"], "projects": list("abcdef"), "builds": [""]}]
        durations = [[100.0, 1.0], [30.0] * 6]
        old = weighted_share([dict(s) for s in slices], 3, [sum(d) for d in durations])
        new = scheduled_share([dict(s) for s in slices], 3, durations)
        finish = lambda ss: max(predicted_finish(d, s["max_parallel"])
                                for d, s in zip(durations, ss))
        self.assertLessEqual(finish(new), finish(old))
        self.assertEqual(sum(s["max_parallel"] for s in new), 3)

    def test_finish_time_allocation_matches_exhaustive_search(self):
        import itertools

        durations = [[70, 3, 3, 3], [25, 25, 25], [19, 11, 4, 4, 2]]
        slices = [{"tools": ["a"], "projects": list(range(len(d))), "builds": [""]}
                  for d in durations]
        for cap in range(3, 13):
            out = scheduled_share([dict(s) for s in slices], cap, durations)
            got = tuple(s["max_parallel"] for s in out)
            finish = lambda ns: max(predicted_finish(d, n) for d, n in zip(durations, ns))
            feasible = [ns for ns in itertools.product(*(range(1, len(d) + 1)
                                                        for d in durations))
                        if sum(ns) <= cap]
            self.assertLessEqual(sum(got), cap)
            self.assertEqual(finish(got), min(map(finish, feasible)))

    def test_weighted_plan_keeps_matrix_population(self):
        registry = {"a": {}, "b": {"shards": {"armv7": 3}}}
        weights = {"armv7 decompile big b": 150.0, "x86_64 decompile p a": 7.0}
        old = plan(self.pop(), registry, ["big"], 40)
        new = plan(self.pop(), registry, ["big"], 40, weights)
        jobs = lambda ss: sorted((s["arch"], s["track"], p, t, b, sh)
                                 for s in ss for p in s["projects"] for t in s["tools"]
                                 for b in s["builds"] for sh in s["shards"])
        self.assertEqual(jobs(old), jobs(new))
        self.assertLessEqual(sum(s["max_parallel"] for s in new), 40)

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


class SweepDispatchTest(unittest.TestCase):
    """sweep.yml's dispatch step, run with a stand-in `gh`."""
    ROOT = Path(__file__).resolve().parent.parent
    STEP = "tag the commit and dispatch every evaluate run from the tag"

    def dispatch(self, answer):
        """Run the step for a plan of two runs. `answer` is what a dispatch
        prints for run number $n; no listing of runs by title finds anything,
        as when GitHub titles a run only half an hour after its dispatch."""
        sweep = yaml.safe_load((self.ROOT / ".github/workflows/sweep.yml").read_text())
        script = next(s["run"] for s in sweep["jobs"]["start"]["steps"] if s.get("name") == self.STEP)
        # bash before 4.4 (macOS) calls an empty array unbound under `set -u`
        script = script.replace("set -euo pipefail", "set -eo pipefail")
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        work, bin_ = Path(tmp.name), Path(tmp.name) / "bin"
        bin_.mkdir()
        for name in ("ci", "corpus"):
            (work / name).symlink_to(self.ROOT / name)
        (bin_ / "python").symlink_to(sys.executable)
        (bin_ / "sleep").write_text("#!/bin/sh\n")
        (bin_ / "gh").write_text('#!/bin/sh\n[ "$1 $2" = "workflow run" ] || exit 0\n'
                                 'n=$(($(cat n 2>/dev/null || echo 0) + 1)); echo $n > n\n' + answer + "\n")
        for name in ("sleep", "gh"):
            (bin_ / name).chmod(0o755)
        one = {"arch": "x86_64", "track": "decompile", "tools": ["a"], "projects": ["p"],
               "builds": [""], "shards": [""], "max_parallel": 1}
        (work / "plan.json").write_text(json.dumps([one, dict(one, track="boundaries")]))
        env = dict(os.environ, PATH=f"{bin_}{os.pathsep}{os.environ['PATH']}", CORPUS="m2-c",
                   REUSE="none", SPLIT="", TOTAL="2", TOOLS="", TRUTH_MODE="auto", QUALIFICATION="false",
                   GITHUB_SHA="0" * 40, GITHUB_RUN_ID="7", GITHUB_REPOSITORY="o/r",
                   GITHUB_ENV=str(work / "env"), GITHUB_STEP_SUMMARY=str(work / "summary"))
        done = subprocess.run(["bash", "-c", script], cwd=work, env=env, capture_output=True, text=True)
        return done, work / "sweep.json"

    def test_the_run_ids_come_from_the_dispatches_not_from_run_titles(self):
        done, record = self.dispatch('echo "https://github.com/o/r/actions/runs/$((500 + n))"')
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(json.loads(record.read_text())["runs"], [501, 502])

    def test_a_dispatch_that_names_no_run_fails_the_sweep(self):
        done, record = self.dispatch("true")
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("returned no run URL", done.stderr)
        self.assertFalse(record.exists())


if __name__ == "__main__":
    unittest.main()
