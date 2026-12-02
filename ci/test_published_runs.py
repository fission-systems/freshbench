import json
import unittest

from ci.published_runs import accept, latest, read_record

REPO = "fission-systems/freshbench"


def run(i, created="2026-12-01T00:00:00Z", **kw):
    r = {"id": i, "created_at": created, "path": ".github/workflows/pages.yml", "head_branch": "main",
         "head_repository": {"full_name": REPO}, "event": "workflow_dispatch"}
    r.update(kw)
    return r


DEPLOYED = [{"name": "build", "conclusion": "success"}, {"name": "deploy", "conclusion": "success"}]


def record(i, runs=("11", "22")):
    return json.dumps({"evaluate_runs": list(runs), "pages_run": str(i)})


class PublishedRuns(unittest.TestCase):
    def test_the_record_is_read_for_its_own_run_only(self):
        self.assertEqual(read_record(record(5), 5), ["11", "22"])
        self.assertIsNone(read_record(record(5), 6))
        for bad in ("", "[]", "{}", '{"evaluate_runs": [], "pages_run": "5"}',
                    '{"evaluate_runs": ["x"], "pages_run": "5"}', "not json"):
            self.assertIsNone(read_record(bad, 5))

    def test_foreign_repo_branch_workflow_or_undeployed_run_is_refused(self):
        self.assertTrue(accept(run(1), DEPLOYED, REPO))
        self.assertTrue(accept(run(1, path=".github/workflows/pages.yml@refs/heads/main"), DEPLOYED, REPO))
        self.assertFalse(accept(run(1, head_repository={"full_name": "evil/fork"}), DEPLOYED, REPO))
        self.assertFalse(accept(run(1, head_branch="feature"), DEPLOYED, REPO))
        self.assertFalse(accept(run(1, path=".github/workflows/test.yml"), DEPLOYED, REPO))
        self.assertFalse(accept(run(1, event="pull_request"), DEPLOYED, REPO))
        self.assertFalse(accept(run(1), [{"name": "bootstrap-deploy", "conclusion": "success"}], REPO))
        self.assertFalse(accept(run(1), [{"name": "deploy", "conclusion": "failure"}], REPO))

    def fake(self, runs, jobs, records):
        def get(args):
            if "/jobs" in args[0]:
                return {"jobs": jobs[int(args[0].split("/runs/")[1].split("/")[0])]}
            return {"workflow_runs": runs}
        return get, lambda rid, repo: records.get(rid)

    def test_latest_takes_the_newest_accepted_run_with_a_record(self):
        runs = [run(1, "2026-11-01T00:00:00Z"), run(2, "2026-12-01T00:00:00Z"),
                run(3, "2026-12-02T00:00:00Z", head_repository={"full_name": "evil/fork"})]
        jobs = {1: DEPLOYED, 2: DEPLOYED, 3: DEPLOYED}
        get, rec = self.fake(runs, jobs, {1: record(1, ("1",)), 2: record(2, ("2",)), 3: record(3, ("3",))})
        self.assertEqual(latest(REPO, get, rec), ["2"])
        # a newer deploy without a record (older pages.yml) falls back to an older one
        get, rec = self.fake(runs, jobs, {1: record(1, ("1",))})
        self.assertEqual(latest(REPO, get, rec), ["1"])

    def test_with_no_record_there_is_no_run_list(self):
        get, rec = self.fake([run(1)], {1: DEPLOYED}, {})
        self.assertIsNone(latest(REPO, get, rec))
        get, rec = self.fake([], {}, {})
        self.assertIsNone(latest(REPO, get, rec))


if __name__ == "__main__":
    unittest.main()
