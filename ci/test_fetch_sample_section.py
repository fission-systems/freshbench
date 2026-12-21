import json
import tempfile
import unittest
from pathlib import Path

from ci.fetch_sample_section import (FILES, FIRST_RUN, PAGE_TRANSLATIONS, PAGES, TRANSLATIONS, accept_run, fetch,
                                      valid_files)

ALL = FILES | TRANSLATIONS | PAGES | PAGE_TRANSLATIONS
from ci.sample_publish import tool_policy
from ci.test_sample_publish import HEADER, live_corpora

REPO = "fission-systems/freshbench"
REGISTRY = json.loads((Path(__file__).resolve().parent / "tools.json").read_text())
REQUIRED, EXCLUDED = tool_policy(REGISTRY)


def good_results():
    return {
        "sample": True,
        "label": "sample set",
        "tools": [{"tool": t, "kind": "rerun", "runs": ["42"]} for t in REQUIRED],
        "left_out_rows": 0,
        "info": {
            "run_id": "42",
            "run_date": "2026-12-01",
            "freshbench_commit": "0123456789abcdef",
            "sweep": None,
            "rerun": {t: {"version": t} for t in REQUIRED},
            "evaluate_run_dates": {},
            "others": {"status": "", "reason": "", "missing": [], "skipped": []},
        },
        "tool_set": {
            "complete": True,
            "required": REQUIRED,
            "evaluated": REQUIRED,
            "missing": [],
            "excluded": EXCLUDED,
        },
        "header": dict(HEADER),
    }


def run(i, created="2026-12-01T00:00:00Z", **kw):
    r = {"id": i, "created_at": created, "path": ".github/workflows/sample.yml", "head_branch": "main",
         "head_repository": {"full_name": REPO}, "event": "workflow_dispatch", "conclusion": "success"}
    r.update(kw)
    return r


def write(d, names=FILES, results=None):
    d = Path(d)
    for n in names:
        (d / n).parent.mkdir(parents=True, exist_ok=True)
        if n == "results.json":
            (d / n).write_text(json.dumps(results if results is not None else good_results()))
        else:
            (d / n).write_text(n)


class AcceptRun(unittest.TestCase):
    def test_only_a_successful_sample_yml_dispatch_on_main_of_this_repo(self):
        self.assertTrue(accept_run(run(1), REPO, first=1))
        self.assertTrue(accept_run(run(1, path=".github/workflows/sample.yml@refs/heads/main"), REPO, first=1))
        for bad in ({"head_repository": {"full_name": "evil/fork"}}, {"head_repository": None},
                    {"head_branch": "feature"}, {"path": ".github/workflows/test.yml"},
                    {"path": None}, {"event": "pull_request"}, {"event": "push"},
                    {"conclusion": "failure"}, {"conclusion": None}):
            self.assertFalse(accept_run(run(1, **bad), REPO, first=1), bad)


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

    def test_the_about_and_summary_pages_come_in_every_language_or_not_at_all(self):
        self.assertTrue(self.check(lambda d: write(d, ALL)))
        # pages without translations, translations of one page missing, one language's pages missing
        self.assertFalse(self.check(lambda d: write(d, FILES | PAGES)))
        self.assertFalse(self.check(lambda d: write(d, FILES | TRANSLATIONS | PAGES)))
        self.assertFalse(self.check(lambda d: write(d, ALL - {"zh/summary.md"})))
        self.assertFalse(self.check(lambda d: write(d, ALL - {"about.html"})))
        self.assertFalse(self.check(lambda d: write(d, ALL | {"ko/extra.html"})))
        self.assertFalse(self.check(lambda d: write(d, ALL | {"fr/about.html"})))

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
    FIRST = 1  # the selection logic, with the all-tools cutoff below every fixture id (see FirstRun)

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.out = Path(self.tmp.name) / "site" / "sample"
        # the sections below are of a corpus that still publishes (M1 before 2026-12-21)
        self.corpora = live_corpora(Path(self.tmp.name) / "corpus")

    def run_fetch(self, runs, artifacts, contents=None, corpora_dir=None):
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
            spec = contents[rid]
            if isinstance(spec, tuple):
                write(dest, spec[0], spec[1])
            else:
                write(dest, spec)
            return True

        return fetch(REPO, self.out, get, download, first=self.FIRST,
                     corpora_dir=corpora_dir or self.corpora), asked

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

    def test_the_pages_go_beside_their_languages_index(self):
        site = self.out.parent
        got, _ = self.run_fetch([run(1)], {1: self.ART}, {1: ALL})
        self.assertEqual(got, 1)
        self.assertEqual({p.name for p in self.out.iterdir()}, FILES | PAGES)
        for lang in ("ko", "zh"):
            names = {p.name for p in (site / lang / "sample").iterdir()}
            self.assertEqual(names, {"index.html"} | PAGES)
            self.assertEqual((site / lang / "sample" / "summary.md").read_text(), f"{lang}/summary.md")
        # an older section: the pages of the newer one do not stay behind
        got, _ = self.run_fetch([run(2)], {2: self.ART}, {2: FILES | TRANSLATIONS})
        self.assertEqual(got, 2)
        self.assertEqual({p.name for p in self.out.iterdir()}, FILES)
        self.assertEqual({p.name for p in (site / "ko" / "sample").iterdir()}, {"index.html"})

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

    def test_a_partial_tool_set_is_not_published_and_does_not_fall_back_to_an_older_section(self):
        partial = good_results()
        partial["tool_set"]["evaluated"] = REQUIRED[:-1]
        partial["tool_set"]["missing"] = [REQUIRED[-1]]
        partial["tool_set"]["complete"] = False
        partial["tools"] = partial["tools"][:-1]
        runs = [run(1, "2026-11-01T00:00:00Z"), run(2, "2026-12-01T00:00:00Z")]
        arts = {1: self.ART, 2: self.ART}
        got, asked = self.run_fetch(runs, arts, {1: FILES, 2: (FILES, partial)})
        self.assertEqual((got, asked), (None, [2]))
        self.assertFalse(self.out.exists())

    def test_an_extra_tool_missing_rows_or_wrong_reasons_is_not_published(self):
        cases = []
        extra = good_results()
        extra["tool_set"]["evaluated"] = REQUIRED + ["revng"]
        extra["tool_set"]["complete"] = False
        extra["tools"].append({"tool": "revng", "kind": "rerun", "runs": ["42"]})
        cases.append(extra)
        missing_rows = good_results()
        missing_rows["left_out_rows"] = 2
        cases.append(missing_rows)
        wrong_reason = good_results()
        wrong_reason["tool_set"]["excluded"] = {}
        cases.append(wrong_reason)
        for i, results in enumerate(cases):
            rid = 2 + i
            runs = [run(rid, "2026-12-01T00:00:00Z")]
            got, asked = self.run_fetch(runs, {rid: self.ART}, {rid: (FILES, results)})
            self.assertEqual((got, asked), (None, [rid]), i)
            self.assertFalse(self.out.exists(), i)

    def test_a_section_of_a_retired_corpus_is_not_published_and_does_not_fall_back(self):
        runs = [run(1, "2026-11-01T00:00:00Z"), run(2, "2026-12-01T00:00:00Z")]
        arts = {1: self.ART, 2: self.ART}
        (self.corpora / "retired.json").write_text(json.dumps(
            {"m1": {"since": "2026-12-21", "decision": "retired in a test"}}))
        got, asked = self.run_fetch(runs, arts, {1: ALL, 2: ALL})
        self.assertEqual((got, asked), (None, [2]))
        self.assertFalse(self.out.exists())
        self.assertFalse((self.out.parent / "ko" / "sample").exists())

    def test_the_committed_corpora_publish_no_m1_sample_section(self):
        # owner decision 2026-12-21: M1 is retired, and its newest section stays off the site
        root = Path(__file__).resolve().parent.parent / "corpus"
        got, asked = self.run_fetch([run(1)], {1: self.ART}, {1: ALL}, corpora_dir=root)
        self.assertEqual((got, asked), (None, [1]))
        self.assertFalse(self.out.exists())

    def test_expired_or_absent_artifacts_give_nothing(self):
        got, _ = self.run_fetch([run(1)], {1: [{"name": "sample-site", "expired": True}]}, {1: FILES})
        self.assertIsNone(got)
        got, _ = self.run_fetch([], {})
        self.assertIsNone(got)


class FirstRun(unittest.TestCase):
    """The Fission-only section (run 47010081488) is never published again."""

    def test_runs_before_the_all_tools_workflow_are_refused(self):
        self.assertEqual(FIRST_RUN, 49567125672)
        self.assertFalse(accept_run(run(47010081488), REPO))
        self.assertFalse(accept_run(run(FIRST_RUN - 1), REPO))
        self.assertTrue(accept_run(run(FIRST_RUN), REPO))
        self.assertFalse(accept_run(run(str(FIRST_RUN)), REPO))  # never compared as text

    def test_no_newer_section_publishes_nothing_rather_than_the_old_one(self):
        old, new = 47010081488, FIRST_RUN + 10
        asked = []

        def get(args):
            if "/runs?" in args[0]:
                return {"workflow_runs": [run(old, "2026-12-03T00:00:00Z"), run(new, "2026-12-15T00:00:00Z")]}
            rid = int(args[0].split("/runs/")[1].split("/")[0])
            return {"artifacts": [{"name": "sample-site", "expired": False}] if rid == old else []}

        def download(rid, repo, dest):
            asked.append(rid)
            write(dest, FILES)
            return True

        with tempfile.TemporaryDirectory() as t:
            out = Path(t) / "site" / "sample"
            self.assertIsNone(fetch(REPO, out, get, download))
            self.assertFalse(out.exists())
        self.assertEqual(asked, [])


if __name__ == "__main__":
    unittest.main()
