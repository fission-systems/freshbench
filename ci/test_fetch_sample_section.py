import tempfile
import unittest
from pathlib import Path

from ci.fetch_sample_section import FILES, TRANSLATIONS, accept_run, fetch, fetch_current, valid_files

REPO = "fission-systems/freshbench"


def run(i, created="2026-12-01T00:00:00Z", **kw):
    r = {"id": i, "created_at": created, "path": ".github/workflows/sample.yml", "head_branch": "main",
         "head_repository": {"full_name": REPO}, "event": "workflow_dispatch", "conclusion": "success"}
    r.update(kw)
    return r


def write(d, names=FILES):
    d = Path(d)
    for n in names:
        (d / n).parent.mkdir(parents=True, exist_ok=True)
        (d / n).write_text(n)


class AcceptRun(unittest.TestCase):
    def test_only_a_successful_sample_yml_dispatch_on_main_of_this_repo(self):
        self.assertTrue(accept_run(run(1), REPO))
        self.assertTrue(accept_run(run(1, path=".github/workflows/sample.yml@refs/heads/main"), REPO))
        for bad in ({"head_repository": {"full_name": "evil/fork"}}, {"head_repository": None},
                    {"head_branch": "feature"}, {"path": ".github/workflows/test.yml"},
                    {"path": None}, {"event": "pull_request"}, {"event": "push"},
                    {"conclusion": "failure"}, {"conclusion": None}):
            self.assertFalse(accept_run(run(1, **bad), REPO), bad)


class ValidFiles(unittest.TestCase):
    def check(self, populate):
        with tempfile.TemporaryDirectory() as t:
            populate(Path(t))
            return valid_files(t)

    def test_exactly_the_three_plain_files(self):
        self.assertTrue(self.check(lambda d: write(d)))
        self.assertFalse(self.check(lambda d: write(d, FILES - {"results.json"})))
        self.assertFalse(self.check(lambda d: write(d, FILES | {"summary.json"})))
        self.assertFalse(self.check(lambda d: write(d, FILES | {"extra.html"})))
        self.assertFalse(self.check(lambda d: write(d, ["index.html"])))
        self.assertFalse(self.check(lambda d: None))
        # three plain files with other names
        self.assertFalse(self.check(lambda d: write(d, ["a.html", "b.json", "c.json"])))

    def test_the_translations_come_both_or_not_at_all(self):
        self.assertTrue(self.check(lambda d: write(d, FILES | TRANSLATIONS)))
        self.assertFalse(self.check(lambda d: write(d, FILES | {"ko/index.html"})))
        self.assertFalse(self.check(lambda d: write(d, FILES | TRANSLATIONS | {"ko/x.js"})))
        self.assertFalse(self.check(lambda d: write(d, FILES | TRANSLATIONS | {"fr/index.html"})))
        self.assertFalse(self.check(lambda d: write(d, TRANSLATIONS)))

        def empty_dir(d):
            write(d)
            (d / "ko").mkdir()
        self.assertFalse(self.check(empty_dir))

    def test_no_subdirectory_and_no_symlink(self):
        def nested(d):
            (d / "sub").mkdir()
            write(d / "sub")
            write(d, FILES - {"index.html"})
        self.assertFalse(self.check(nested))

        def link(d):
            write(d, FILES - {"index.html"})
            (d.parent / "real.html").write_text("x")  # a target that exists: is_file() follows it
            (d / "index.html").symlink_to(d.parent / "real.html")
        self.assertFalse(self.check(link))


class Fetch(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.out = Path(self.tmp.name) / "site" / "sample"

    def run_fetch(self, runs, artifacts, contents=None):
        """artifacts: run id -> list of artifact dicts; contents: run id -> file names a download gives."""
        asked = []
        contents = contents or {}

        def get(args):
            if "/workflows/sample.yml/runs" in args[0]:
                return {"workflow_runs": runs}
            return {"artifacts": artifacts.get(int(args[0].split("/runs/")[1].split("/")[0]), [])}

        def download(rid, repo, dest):
            asked.append(rid)
            if rid not in contents:
                return False
            write(dest, contents[rid])
            return True

        return fetch(REPO, self.out, get, download), asked

    ART = [{"name": "sample-site", "expired": False}]

    def test_the_newest_accepted_run_with_an_artifact_is_used(self):
        runs = [run(1, "2026-11-01T00:00:00Z"), run(2, "2026-12-01T00:00:00Z"), run(3, "2026-12-02T00:00:00Z")]
        got, asked = self.run_fetch(runs, {1: self.ART, 2: self.ART}, {1: FILES, 2: FILES})
        # run 3 has no artifact (publish was false): run 2 is the newest with one
        self.assertEqual((got, asked), (2, [2]))
        self.assertEqual({p.name for p in self.out.iterdir()}, FILES)

    def test_translations_go_to_the_language_mirrors_and_stale_ones_go(self):
        site = self.out.parent
        got, _ = self.run_fetch([run(1)], {1: self.ART}, {1: FILES | TRANSLATIONS})
        self.assertEqual(got, 1)
        self.assertEqual({p.name for p in self.out.iterdir()}, FILES)
        for lang in ("ko", "zh"):
            self.assertEqual((site / lang / "sample" / "index.html").read_text(), f"{lang}/index.html")
        # an older section without translations: the stale ones are removed
        got, _ = self.run_fetch([run(2)], {2: self.ART}, {2: FILES})
        self.assertEqual(got, 2)
        self.assertFalse((site / "ko" / "sample").exists() or (site / "zh" / "sample").exists())

    def test_runs_that_are_not_sample_yml_on_main_are_never_downloaded(self):
        runs = [run(5, "2026-12-05T00:00:00Z", head_repository={"full_name": "evil/fork"}),
                run(4, "2026-12-04T00:00:00Z", head_branch="x"),
                run(3, "2026-12-03T00:00:00Z", path=".github/workflows/test.yml"),
                run(1, "2026-11-01T00:00:00Z")]
        arts = {i: self.ART for i in (1, 3, 4, 5)}
        got, asked = self.run_fetch(runs, arts, {i: FILES for i in (1, 3, 4, 5)})
        self.assertEqual((got, asked), (1, [1]))

    def test_decoy_artifacts_cannot_crowd_out_the_real_one(self):
        # a hundred decoy runs would fill any name-based listing; here they are not even candidates
        decoys = [run(100 + i, f"2026-12-{(i % 28) + 1:02d}T00:00:00Z", event="pull_request") for i in range(60)]
        runs = decoys + [run(1, "2026-11-01T00:00:00Z")]
        arts = {r["id"]: self.ART for r in runs}
        got, asked = self.run_fetch(runs, arts, {r["id"]: FILES for r in runs})
        self.assertEqual((got, asked), (1, [1]))

    def test_a_bad_newest_artifact_publishes_nothing_and_never_falls_back(self):
        runs = [run(1, "2026-11-01T00:00:00Z"), run(2, "2026-12-01T00:00:00Z")]
        arts = {1: self.ART, 2: self.ART}
        for contents in ({1: FILES, 2: FILES | {"extra.js"}}, {1: FILES}):  # extra file; download fails
            got, asked = self.run_fetch(runs, arts, contents)
            self.assertEqual((got, asked), (None, [2]))
            self.assertFalse(self.out.exists())

    def test_expired_or_absent_artifacts_give_nothing(self):
        got, _ = self.run_fetch([run(1)], {1: [{"name": "sample-site", "expired": True}]}, {1: FILES})
        self.assertIsNone(got)
        got, _ = self.run_fetch([], {})
        self.assertIsNone(got)


class FetchCurrent(unittest.TestCase):
    """The sample-only deploy takes this run's own section, found by run id."""

    ART = [{"name": "sample-site", "expired": False}]

    def go(self, run_fields=None, arts=None, files=FILES):
        with tempfile.TemporaryDirectory() as t:
            out = Path(t) / "site" / "sample"
            r = {**run(42, conclusion=None), "status": "in_progress", **(run_fields or {})}

            def get(args):
                return {"artifacts": self.ART if arts is None else arts} if "/artifacts" in args[0] else r

            def download(rid, repo, dest):
                write(dest, files)
                return True
            return fetch_current(REPO, 42, out, get, download), out.exists()

    def test_the_runs_own_section_is_taken(self):
        self.assertEqual(self.go(), (42, True))

    def test_a_run_that_is_not_sample_yml_on_main_in_progress_is_refused(self):
        for bad in ({"head_repository": {"full_name": "evil/fork"}}, {"head_branch": "x"},
                    {"path": ".github/workflows/test.yml"}, {"event": "pull_request"},
                    {"status": "completed"}, {"status": "queued"}):
            self.assertEqual(self.go(bad), (None, False), bad)

    def test_no_artifact_or_a_bad_file_set_gives_nothing(self):
        self.assertEqual(self.go(arts=[]), (None, False))
        self.assertEqual(self.go(arts=[{"name": "sample-site", "expired": True}]), (None, False))
        self.assertEqual(self.go(files=FILES | {"x.js"}), (None, False))


if __name__ == "__main__":
    unittest.main()
