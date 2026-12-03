import unittest

from ci.sample_only_guard import refusals

REPO = "fission-systems/freshbench"
URL = "https://example.invalid/freshbench"


class Fake:
    """runs: workflow -> list of (id, status, [(job name, conclusion)])."""

    def __init__(self, runs=None, broken=None, first_attempt=None, total=None):
        self.runs, self.broken = runs or {}, broken
        self.first_attempt = first_attempt or {}  # run id -> jobs only `filter=all` shows
        self.total, self.pages = total, []  # total: that many filler pages.yml runs

    def get(self, args):
        a = args[0]
        if self.broken and self.broken in a:
            raise RuntimeError("HTTP 503")
        if "/workflows/" in a:
            wf = a.split("/workflows/")[1].split("/")[0]
            status = dict(p.split("=") for p in a.split("?")[1].split("&")).get("status")
            page = int(dict(p.split("=") for p in a.split("?")[1].split("&"))["page"])
            rs = [{"id": i, "status": st} for i, st, _ in self.runs.get(wf, [])
                  if status is None or st == status]
            if self.total and wf == "pages.yml" and status is None:
                self.pages.append(page)
                filler = [{"id": 1000 + n, "status": "completed"} for n in range(self.total)]
                return {"workflow_runs": (filler + rs)[(page - 1) * 100: page * 100]}
            return {"workflow_runs": rs if page == 1 else []}
        rid = int(a.split("/runs/")[1].split("/")[0])
        if rid in self.first_attempt and "filter=all" in a:
            return {"jobs": [{"name": n, "conclusion": c} for n, c in self.first_attempt[rid]]}
        for rs in self.runs.values():
            for i, _, jobs in rs:
                if i == rid:
                    return {"jobs": [{"name": n, "conclusion": c} for n, c in jobs]}
        return {"jobs": []}


def why(fake, status=lambda u: 404):
    return refusals(REPO, URL, fake.get, status)


class Guard(unittest.TestCase):
    def test_nothing_deployed_and_nothing_pending_is_allowed(self):
        landing_only = {"pages.yml": [(1, "completed", [("plan", "success"), ("bootstrap-deploy", "success")]),
                                      (2, "completed", [("build", "success"), ("deploy", "skipped")])]}
        self.assertEqual(why(Fake(landing_only)), [])
        self.assertEqual(why(Fake()), [])

    def test_a_live_summary_json_refuses_with_that_reason(self):
        r = why(Fake(), lambda u: 200)
        self.assertEqual(len(r), 1)
        self.assertIn("has summary.json", r[0])
        self.assertNotIn("cannot be checked", r[0])

    def test_a_summary_json_that_cannot_be_checked_refuses_with_another_reason(self):
        r = why(Fake(), lambda u: 503)
        self.assertEqual(len(r), 1)
        self.assertIn("cannot be checked", r[0])
        self.assertNotIn("has summary.json", r[0])

        def boom(u):
            raise OSError("network down")
        r = why(Fake(), boom)
        self.assertTrue(r and "cannot be checked" in r[0])

    def test_a_deploy_that_succeeded_and_was_rerun_is_still_found(self):
        # the latest attempt of run 7 shows the deploy skipped; the first attempt deployed
        f = Fake({"pages.yml": [(7, "completed", [("build", "success"), ("deploy", "skipped")])]},
                 first_attempt={7: [("build", "success"), ("deploy", "success")]})
        r = why(f)
        self.assertTrue(r and "7" in r[0])

    def test_history_is_read_past_one_page(self):
        deployed = {"pages.yml": [(555, "completed", [("deploy", "success")])]}
        f = Fake(deployed, total=150)  # the deploy sits beyond the first 100 runs
        r = why(f)
        self.assertTrue(r and "555" in r[0])
        self.assertEqual(f.pages, [1, 2])

    def test_a_pages_run_with_a_successful_deploy_job_refuses_forever(self):
        old = {"pages.yml": [(7, "completed", [("build", "success"), ("deploy", "success")])]}
        r = why(Fake(old))
        self.assertTrue(r and "7" in r[0])

    def test_a_pending_official_workflow_refuses_for_every_active_status(self):
        for wf in ("pages.yml", "sweep-collect.yml"):
            for st in ("queued", "in_progress", "waiting", "requested", "pending"):
                r = why(Fake({wf: [(9, st, [])]}))
                self.assertTrue(r and wf in r[0] and st in r[0], (wf, st, r))

    def test_a_finished_sweep_collect_or_other_workflow_does_not_refuse(self):
        self.assertEqual(why(Fake({"sweep-collect.yml": [(9, "completed", [])], "evaluate.yml": [(5, "in_progress", [])]})), [])

    def test_an_unreadable_history_fails_closed(self):
        self.assertTrue(why(Fake({"pages.yml": [(1, "completed", [])]}, broken="/jobs")))
        self.assertTrue(why(Fake(broken="/workflows/pages.yml")))
        self.assertTrue(why(Fake(broken="/workflows/sweep-collect.yml")))


if __name__ == "__main__":
    unittest.main()
