import json
import tempfile
import unittest
from pathlib import Path

from ci.sample_sweep import fetch, manifest_reader, resolve

REPO = "fission-systems/freshbench"
SAMPLE = ['{"sample_set": {}}', json.dumps({"project": "a__b", "arch": "x86_64"})]
REGISTRY = {"ghidra": {}, "angr": {}}


class Fake:
    """sweeps: id -> {run id: (conclusion, title)}; artifacts: run id -> [names]."""

    def __init__(self, sweeps, artifacts=None, fail_download=None, fail_get=None):
        self.sweeps, self.artifacts = sweeps, artifacts or {}
        self.fail_download, self.fail_get = fail_download, fail_get
        self.downloaded = []

    def get(self, args):
        a = args[0]
        if self.fail_get and self.fail_get in a:
            raise RuntimeError("HTTP 503 Egress is over the account limit")
        if "matching-refs" in a:
            return [{"ref": f"refs/tags/sweep/{i}"} for i in self.sweeps]
        run = int(a.split("/runs/")[1].split("/")[0].split("?")[0])
        if "/artifacts" in a:
            return {"artifacts": [{"name": n, "expired": False} for n in self.artifacts.get(run, [])]}
        for runs in self.sweeps.values():
            if run in runs:
                c, t = runs[run]
                return {"id": run, "conclusion": c, "display_title": t, "status": "completed"}
        raise KeyError(run)

    def manifest(self, sweep):
        return {"runs": list(self.sweeps[sweep])} if sweep in self.sweeps else None

    def download(self, run, repo, name, dest):
        if self.fail_download:
            raise RuntimeError(self.fail_download)
        Path(dest).mkdir(parents=True, exist_ok=True)
        self.downloaded.append((run, name))


def ok(arch="x86_64", track="decompile", c="success"):
    return (c, f"evaluate {arch} {track} [sweep x]")


COMPLETE = {"aaaaaaaaa-100": {101: ok(), 102: ok(track="boundaries")}}
ART = {101: ["eval-a__b-x86_64-ghidra", "eval-a__b-x86_64-fission", "eval-z__z-x86_64-ghidra"]}


class Latest(unittest.TestCase):
    def test_the_newest_sweep_with_every_run_successful_is_used_and_newer_ones_are_listed(self):
        f = Fake({"aaaaaaaaa-100": {101: ok()}, "bbbbbbbbb-200": {201: ok(c="failure")},
                  "ccccccccc-300": {301: ok(), 302: ok("armv7", c="cancelled")}})
        r = resolve("latest", REPO, f.get, f.manifest)
        self.assertEqual((r["status"], r["sweep"], r["runs"]), ("complete", "aaaaaaaaa-100", ["101"]))
        self.assertEqual(len(r["skipped"]), 2)
        self.assertIn("ccccccccc-300", r["skipped"][0])

    def test_no_complete_sweep_means_none_with_a_reason(self):
        f = Fake({"bbbbbbbbb-200": {201: ok(c="failure")}})
        r = resolve("latest", REPO, f.get, f.manifest)
        self.assertEqual(r["status"], "none")
        self.assertIn("no sweep has every evaluate run successful", r["reason"])
        r = resolve("latest", REPO, Fake({}).get, Fake({}).manifest)
        self.assertEqual(r["status"], "none")


class Explicit(unittest.TestCase):
    SW = {"bbbbbbbbb-200": {201: ok(), 202: ok("armv7"), 203: ok("armv7", "boundaries", "failure"),
                            204: ok("aarch64", c="cancelled")},
          "aaaaaaaaa-100": {101: ok()}}

    def test_a_partial_sweep_uses_only_its_successful_runs_and_lists_the_missing(self):
        f = Fake(self.SW)
        r = resolve("bbbbbbbbb-200", REPO, f.get, f.manifest)
        self.assertEqual((r["status"], r["sweep"], r["runs"]), ("partial", "bbbbbbbbb-200", ["201", "202"]))
        self.assertEqual(sorted(r["missing"]), ["aarch64 decompile (run 204, cancelled)",
                                                "armv7 boundaries (run 203, failure)"])

    def test_an_explicit_sweep_never_falls_back_to_another(self):
        f = Fake(self.SW)
        r = resolve("ddddddddd-400", REPO, f.get, f.manifest)  # no manifest
        self.assertEqual((r["status"], r["sweep"]), ("none", None))
        self.assertIn("no manifest", r["reason"])
        f = Fake({"bbbbbbbbb-200": {201: ok(c="failure")}, "aaaaaaaaa-100": {101: ok()}})
        r = resolve("bbbbbbbbb-200", REPO, f.get, f.manifest)
        self.assertEqual(r["status"], "none")
        self.assertEqual(f.downloaded, [])


class Download(unittest.TestCase):
    def run_fetch(self, f, want="latest"):
        with tempfile.TemporaryDirectory() as t:
            out = Path(t) / "sweep"
            st = fetch(want, REPO, SAMPLE, REGISTRY, out, f.get, f.manifest, f.download)
            return st, out.exists()

    def test_only_the_samples_artifacts_of_registered_tools_are_downloaded(self):
        f = Fake(COMPLETE, ART)
        st, _ = self.run_fetch(f)
        self.assertEqual(st["status"], "complete")
        self.assertEqual(f.downloaded, [("101", "eval-a__b-x86_64-ghidra")])

    def test_the_egress_limit_gives_fission_alone_not_a_failure(self):
        for f in (Fake(COMPLETE, ART, fail_download="HTTP 503 Egress is over the account limit"),
                  Fake(COMPLETE, ART, fail_get="/artifacts")):
            st, left = self.run_fetch(f)
            self.assertEqual(st["status"], "none")
            self.assertIn("Egress is over the account limit", st["reason"])
            self.assertIn("failed", st["reason"])
            self.assertIsNone(st["sweep"])
            self.assertFalse(left, "a part of the outputs must not be used")

    def test_listing_failure_is_the_same(self):
        st, _ = self.run_fetch(Fake(COMPLETE, ART, fail_get="matching-refs"))
        self.assertEqual(st["status"], "none")
        self.assertIn("503", st["reason"])

    def test_a_sweep_without_outputs_for_the_sample_is_none(self):
        st, _ = self.run_fetch(Fake(COMPLETE, {101: ["eval-z__z-x86_64-ghidra"]}))
        self.assertEqual(st["status"], "none")
        self.assertIn("no output for the sample", st["reason"])

    def test_a_partial_sweep_status_survives_the_download(self):
        f = Fake({"bbbbbbbbb-200": {201: ok(), 202: ok("armv7", c="failure")}}, {201: ART[101]})
        st, _ = self.run_fetch(f, "bbbbbbbbb-200")
        self.assertEqual((st["status"], len(st["missing"])), ("partial", 1))


class ManifestReader(unittest.TestCase):
    """None only for an artifact that is really gone; everything else raises."""

    def reader(self, listing=None, download=None, get_error=None):
        def get(args):
            if get_error:
                raise RuntimeError(get_error)
            return {"artifacts": listing or []}

        def dl(run, repo, name, dest):
            if download == "fail":
                raise RuntimeError("HTTP 503 Egress is over the account limit")
            if download == "empty":
                return
            (Path(dest) / "sweep.json").write_text(json.dumps({"runs": [1]}))
        return manifest_reader(REPO, get, dl)

    NAME = "sweep-aaaaaaaaa-100"

    def test_present_gives_the_manifest(self):
        self.assertEqual(self.reader([{"name": self.NAME, "expired": False}])("aaaaaaaaa-100"), {"runs": [1]})

    def test_absent_and_expired_are_none(self):
        self.assertIsNone(self.reader([])("aaaaaaaaa-100"))
        self.assertIsNone(self.reader([{"name": "other", "expired": False}])("aaaaaaaaa-100"))
        self.assertIsNone(self.reader([{"name": self.NAME, "expired": True}])("aaaaaaaaa-100"))

    def test_a_503_or_any_download_failure_raises_never_none(self):
        live = [{"name": self.NAME, "expired": False}]
        with self.assertRaisesRegex(RuntimeError, "503"):
            self.reader(live, download="fail")("aaaaaaaaa-100")
        with self.assertRaisesRegex(RuntimeError, "no sweep.json"):  # partial / empty download
            self.reader(live, download="empty")("aaaaaaaaa-100")
        with self.assertRaisesRegex(RuntimeError, "503"):  # the listing itself fails
            self.reader(get_error="HTTP 503 Egress is over the account limit")("aaaaaaaaa-100")

    def test_a_failed_newest_manifest_never_falls_back_to_an_older_sweep(self):
        sweeps = {"aaaaaaaaa-100": {101: ok()}, "bbbbbbbbb-200": {201: ok()}}
        f = Fake(sweeps, {101: ART[101]})
        listing = [{"name": "sweep-bbbbbbbbb-200", "expired": False}, {"name": "sweep-aaaaaaaaa-100", "expired": False}]

        def dl(run, repo, name, dest):
            if name == "sweep-bbbbbbbbb-200":
                raise RuntimeError("HTTP 503 Egress is over the account limit")
            (Path(dest) / "sweep.json").write_text(json.dumps({"runs": [101]}))
        reader = manifest_reader(REPO, lambda a: f.get(a) if "matching-refs" in a[0] or "/runs/" in a[0] and "/artifacts" not in a[0]
                                 else {"artifacts": [x for x in listing if x["name"].endswith(a[0].split("name=")[1])]}, dl)
        with tempfile.TemporaryDirectory() as t:
            st = fetch("latest", REPO, SAMPLE, REGISTRY, Path(t) / "sweep", f.get, reader, f.download)
        self.assertEqual((st["status"], st["sweep"]), ("none", None))
        self.assertIn("Egress is over the account limit", st["reason"])
        self.assertEqual(f.downloaded, [])

    def test_an_expired_newest_manifest_is_passed_over_and_listed(self):
        f = Fake({"aaaaaaaaa-100": {101: ok()}, "bbbbbbbbb-200": {201: ok()}})
        reader = lambda sweep: None if sweep.startswith("bbb") else {"runs": [101]}  # noqa: E731
        r = resolve("latest", REPO, f.get, reader)
        self.assertEqual((r["status"], r["sweep"]), ("complete", "aaaaaaaaa-100"))
        self.assertEqual(r["skipped"], ["bbbbbbbbb-200 (no manifest)"])


if __name__ == "__main__":
    unittest.main()
