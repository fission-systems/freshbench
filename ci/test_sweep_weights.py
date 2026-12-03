import json
import unittest

from ci import sweep_weights as sw


def job(name, minutes, conclusion="success"):
    return {"name": name, "status": "completed", "conclusion": conclusion,
            "started_at": "2026-12-01T00:00:00Z",
            "completed_at": f"2026-12-01T{int(minutes) // 60:02d}:{int(minutes) % 60:02d}:00Z"}


class FakeApi:
    """A jobs API that answers pages of 10 from a list, failing some calls first."""

    def __init__(self, jobs, fail_first=0, big_pages_fail=True):
        self.jobs, self.fail_first, self.calls, self.big_pages_fail = jobs, fail_first, [], big_pages_fail

    def __call__(self, path):
        self.calls.append(path)
        if "per_page=100" in path and self.big_pages_fail:
            raise RuntimeError("HTTP 502")
        if len(self.calls) <= self.fail_first:
            raise RuntimeError("HTTP 502")
        if path.endswith("/jobs") or "/jobs?" not in path:
            return {"display_title": "evaluate x86_64 decompile [sweep abc-1]"}
        q = dict(kv.split("=") for kv in path.split("?")[1].split("&"))
        per, page = int(q["per_page"]), int(q["page"])
        return {"total_count": len(self.jobs), "jobs": self.jobs[(page - 1) * per: page * per]}


class JobsApiTest(unittest.TestCase):
    def test_a_run_is_read_in_pages_of_ten_never_a_hundred(self):
        jobs = [job(f"run (P{i}, kuna)", 1) for i in range(35)]
        api = FakeApi(jobs)
        got = sw.run_jobs("o/r", 7, api)
        self.assertEqual(len(got), 35)
        self.assertEqual(len(api.calls), 4)
        self.assertTrue(all("per_page=10&" in c for c in api.calls))

    def test_an_exact_multiple_of_a_page_is_not_read_twice(self):
        api = FakeApi([job(f"run (P{i}, kuna)", 1) for i in range(20)])
        self.assertEqual(len(sw.run_jobs("o/r", 7, api)), 20)
        self.assertEqual(len(api.calls), 2)

    def test_a_page_is_retried_with_a_growing_wait(self):
        waits, answers = [], [subprocess_result(1, "", "HTTP 502")] * 3 + [subprocess_result(0, '{"jobs": []}', "")]
        it = iter(answers)
        doc = sw.gh_page("p", run=lambda *a, **k: next(it), sleep=waits.append)
        self.assertEqual(doc, {"jobs": []})
        self.assertEqual(waits, [5, 15, 30])

    def test_a_page_that_never_answers_is_an_error(self):
        waits = []
        always = lambda *a, **k: subprocess_result(1, "", "HTTP 502")
        with self.assertRaises(RuntimeError) as e:
            sw.gh_page("p", tries=3, run=always, sleep=waits.append)
        self.assertIn("HTTP 502", str(e.exception))
        self.assertEqual(len(waits), 2)

    def test_retries_stop_when_the_time_budget_is_spent(self):
        now = [0.0]
        budget = sw.Budget(100, clock=lambda: now[0])
        waits = []

        def sleep(n):
            waits.append(n)
            now[0] += 60

        always = lambda *a, **k: subprocess_result(1, "", "HTTP 502")
        with self.assertRaises(RuntimeError) as e:
            sw.gh_page("p", run=always, sleep=sleep, budget=budget)
        self.assertIn("time budget spent", str(e.exception))
        self.assertEqual(len(waits), 2)

    def test_an_unreadable_run_does_not_cost_the_others(self):
        good = FakeApi([job("run (P, kuna)", 12)])

        def page(path):
            if "/runs/2" in path:
                raise RuntimeError("HTTP 502")
            return good(path)

        runs, failed = sw.read_runs("o/r", [1, 2, 3], page, workers=1)
        self.assertEqual(len(runs), 2)
        self.assertEqual([rid for rid, _ in failed], [2])
        self.assertEqual(sw.weights(runs), {"x86_64 decompile P kuna": 24.0})

    def test_a_job_lost_before_its_work_is_not_a_measurement(self):
        jobs = [job("run (P, revng, armv7-gcc-O0)", 1, "failure"),
                job("run (P, revng, armv7-gcc-O1)", 200, "failure"),
                job("run (P, revng, armv7-gcc-O2)", 3, "success")]
        w = sw.weights([("evaluate armv7 decompile [sweep a-1]", jobs)])
        self.assertEqual(w, {"armv7 decompile P revng": 203.0})


def subprocess_result(code, out, err):
    class R:
        returncode, stdout, stderr = code, out, err
    return R()


if __name__ == "__main__":
    unittest.main()
