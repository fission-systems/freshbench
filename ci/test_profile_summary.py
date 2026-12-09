import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stdout

try:
    from ci import profile_summary as ps
except ImportError:  # run as `discover -s ci`
    import profile_summary as ps


def log(path, jobs, parallel_ns, ged_ns):
    lines = [
        {"kind": "meta", "command": "rescore", "jobs": jobs, "total_wall_ns": 10_000_000_000,
         "peak_rss_kib": 2048},
        {"kind": "phase", "stage": "corpus_load", "start_ns": 0, "wall_ns": 1_000_000_000, "rss_hwm_kib": 1024},
        {"kind": "phase", "stage": "score_parallel", "start_ns": 1, "wall_ns": parallel_ns, "rss_hwm_kib": 2048},
        {"kind": "agg", "stage": "ged", "count": 4, "busy_ns": ged_ns, "max_ns": ged_ns // 2},
        {"kind": "agg", "stage": "output_parse", "count": 4, "busy_ns": ged_ns // 3, "max_ns": 1},
    ]
    with open(path, "w") as f:
        for r in lines:
            f.write(json.dumps(r) + "\n")


class Summary(unittest.TestCase):
    def test_shares_and_amdahl(self):
        with tempfile.TemporaryDirectory() as d:
            p, t = os.path.join(d, "p.jsonl"), os.path.join(d, "t.jsonl")
            log(p, 2, 8_000_000_000, 6_000_000_000)
            with open(t, "w") as f:
                f.write(json.dumps({"wall_s": 90.0, "cpu_s": 100.0, "max_rss_mb": 5}) + "\n")
            out = io.StringIO()
            with redirect_stdout(out):
                ps.main([p, "--timing", t, "--json"])
            r = json.loads(out.getvalue())
            s = r["runs"][0]
            self.assertAlmostEqual(s["phases"][0]["share"], 0.1)
            self.assertAlmostEqual(sum(x["share"] for x in s["per_function"]), 1.0)
            self.assertAlmostEqual(s["parallel_efficiency"], 8.0 / 16.0)
            a = r["amdahl"][0]
            self.assertAlmostEqual(a["scoring_share"], 0.1)
            self.assertAlmostEqual(a["table"][-1]["end_to_end_s"], 90.0)

    def test_cpu_path_is_used_when_the_log_has_it(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "p.jsonl")
            lines = [
                {"kind": "meta", "command": "rescore", "jobs": 2, "total_wall_ns": 10_000_000_000},
                {"kind": "phase", "stage": "score_parallel", "start_ns": 0, "wall_ns": 8_000_000_000},
                # wall time inflated by load; CPU time is what the shares must use
                {"kind": "agg", "stage": "ged", "count": 2, "busy_ns": 9_000_000_000,
                 "cpu_ns": 3_000_000_000, "max_ns": 5_000_000_000, "max_cpu_ns": 2_000_000_000},
                {"kind": "agg", "stage": "output_parse", "count": 2, "busy_ns": 1_000_000_000,
                 "cpu_ns": 1_000_000_000, "max_ns": 1, "max_cpu_ns": 1},
            ]
            with open(p, "w") as f:
                for r in lines:
                    f.write(json.dumps(r) + "\n")
            out = io.StringIO()
            with redirect_stdout(out):
                ps.main([p, "--json"])
            s = json.loads(out.getvalue())["runs"][0]
            self.assertEqual(s["time_basis"], "thread CPU")
            ged = s["per_function"][[x["stage"] for x in s["per_function"]].index("ged")]
            self.assertAlmostEqual(ged["share"], 0.75)  # 3 / (3 + 1), not 9 / 10
            self.assertAlmostEqual(ged["max_ms"], 2000.0)  # CPU, not the 5 s wall
            self.assertAlmostEqual(s["parallel_efficiency"], 4.0 / (8.0 * 2))

    def test_median_separates_jobs_and_refuses_mixed_provenance(self):
        with tempfile.TemporaryDirectory() as d:
            paths = [os.path.join(d, f"small-r{i}.jsonl") for i in (1, 2, 3)]
            for p, jobs in zip(paths, (1, 2, 1)):
                log(p, jobs, 8_000_000_000, 6_000_000_000)
            out = io.StringIO()
            with redirect_stdout(out):
                ps.main(paths + ["--median", "--json"])
            runs = json.loads(out.getvalue())["runs"]
            self.assertEqual([(r["jobs"], r["repetitions"]) for r in runs], [(1, 2), (2, 1)])
            with open(paths[2]) as f:
                records = [json.loads(l) for l in f]
            records[0]["commit"] = "another"
            with open(paths[2], "w") as f:
                for r in records:
                    f.write(json.dumps(r) + "\n")
            with self.assertRaisesRegex(SystemExit, "different run metadata"):
                ps.main(paths + ["--median"])

    def test_dwarf_ranges_not_counted_in_parallel_efficiency(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "p.jsonl")
            log(p, 2, 8_000_000_000, 6_000_000_000)
            with open(p, "a") as f:
                f.write(json.dumps({"kind": "agg", "stage": "dwarf_ranges", "count": 1,
                                    "busy_ns": 4_000_000_000, "max_ns": 4_000_000_000}) + "\n")
            run = ps.summarise(ps.read_runs([p])[0])
            self.assertAlmostEqual(run["parallel_efficiency"], 0.5)
            self.assertEqual(run["busy_s"], 12.0)

    def test_amdahl_json_has_no_infinity(self):
        a = ps.amdahl(10.0, {"wall_s": 90.0})
        self.assertIsNone(a["table"][-1]["scoring_speedup"])
        json.dumps(a, allow_nan=False)

    def test_text_render(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "p.jsonl")
            log(p, 1, 5_000_000_000, 3_000_000_000)
            out = io.StringIO()
            with redirect_stdout(out):
                ps.main([p])
            self.assertIn("| ged |", out.getvalue())


if __name__ == "__main__":
    unittest.main()
