"""build/m2_assemble_go.py: qualification artifacts to the raw corpus `prepare-go` reads."""
import gzip
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "build"))

import m2_assemble_go as asm  # noqa: E402
import m2_qualify as mq  # noqa: E402

COMMIT = "a" * 40
BUILDS = {"x86_64": ["gc-Nl", "gc-default"], "aarch64": ["aarch64-gc-Nl", "aarch64-gc-default"]}


def rule():
    return json.loads((ROOT / "selection/m2-go/rule.json").read_text())


class Qualifiers(unittest.TestCase):
    """The projects of the corpus are decide's: each band's first share of qualifiers."""

    @classmethod
    def setUpClass(cls):
        cls.rule, cls.cands = mq.rule_and_candidates(ROOT / "selection/m2-go/rule.json", ROOT / "selection/m2-go")

    def verdicts(self, per_band):
        out, seen = {}, {}
        for r in self.cands["repos"]:
            n = seen.get(r["band"], 0)
            if n < per_band:
                seen[r["band"]] = n + 1
                out[r["index"]] = {"index": r["index"], "repo": r["full_name"], "commit": r["commit"],
                                   "final": True, "result": "qualifies",
                                   "attempts": [{"run_id": "1"}, {"run_id": str(100 + r["index"])}]}
        return out

    def test_each_band_gives_its_share_and_the_run_that_qualified(self):
        got = asm.qualifiers(self.rule, self.cands, self.verdicts(11))
        self.assertEqual(30, len(got))
        by_band = {}
        for q in got:
            by_band[q["band"]] = by_band.get(q["band"], 0) + 1
            self.assertEqual(str(100 + q["index"]), q["run_id"])
            self.assertRegex(q["commit"], "^[0-9a-f]{40}$")
        self.assertEqual({10}, set(by_band.values()))

    def test_an_unfinished_qualification_is_refused(self):
        with self.assertRaisesRegex(SystemExit, "needs_more"):
            asm.qualifiers(self.rule, self.cands, self.verdicts(9))


class Assemble(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        self.q = {"index": 7, "repo": "Own/Tool", "commit": COMMIT, "band": "50-499", "run_id": "1"}
        self.art = self.tmp / "artifacts"
        job = self.art / "7"
        src = self.tmp / "src"
        (src / "vendor/a.org/x").mkdir(parents=True)
        (src / "go.mod").write_text("module example.org/tool\n")
        (src / "LICENSE").write_text("MIT\n")
        (src / "vendor/a.org/x/LICENSE").write_text("BSD\n")
        (job / "src").mkdir(parents=True)
        sha = mq.pack_tree(str(src), str(job / "src/src.tar.gz"))
        (job / "license/vendor/a.org/x").mkdir(parents=True)
        (job / "license/LICENSE").write_text("MIT\n")
        (job / "license/vendor/a.org/x/LICENSE").write_text("BSD\n")
        self.screen = {"index": 7, "repo": "Own/Tool", "commit": COMMIT, "license": "MIT", "result": "screened",
                       "license_files": ["LICENSE"], "tree_sha256": sha,
                       "dependency_license_record": {"dependencies": {}}}
        self.write_screen()
        for arch, builds in BUILDS.items():
            self.snapshot(arch, builds)

    def write_screen(self):
        (self.art / "7/screen").mkdir(exist_ok=True)
        (self.art / "7/screen/screen.json").write_text(json.dumps(self.screen))

    def snapshot(self, arch, builds, extra=None):
        snap = self.tmp / "snap-work" / arch / "snap"
        shutil.rmtree(snap, ignore_errors=True)
        for b in builds:
            for kind in ("bin", "stripped", "stripped-no-pclntab"):
                (snap / b / kind).mkdir(parents=True)
                (snap / b / kind / "tool").write_bytes(f"{arch} {b} {kind}".encode())
            (snap / b / "build.json").write_text(json.dumps(
                {"go_version": "go version go1.27.4 linux/amd64", "flags": "-gcflags=all=-N -l",
                 "binaries": [{"file": "tool"}]}))
            (snap / b / "postbuild.json").write_text("{}")
        if extra:
            extra(snap)
        out = self.art / "7" / f"tree-{arch}"
        out.mkdir(parents=True, exist_ok=True)
        tar = self.tmp / "snap.tar"
        with tarfile.open(tar, "w") as t:
            t.add(snap, arcname="snap")
        subprocess.run(["zstd", "-q", "-f", str(tar), "-o", str(out / "snap.tar.zst")], check=True)

    def assemble(self, out="raw"):
        return asm.assemble(rule(), [self.q], self.art, self.tmp / out)

    def entries(self):
        with gzip.open(self.tmp / "raw/manifest.jsonl.gz", "rt") as f:
            return {e["path"]: e for e in map(json.loads, f)}

    def test_the_raw_layout_is_what_prepare_go_reads(self):
        pin = self.assemble()
        raw = self.tmp / "raw"
        self.assertEqual(pin, hashlib.sha256(gzip.open(raw / "manifest.jsonl.gz").read()).hexdigest())
        entries = self.entries()
        for builds in BUILDS.values():
            for b in builds:
                self.assertIn(f"builds/{b}/own__tool/build.json", entries)
                for kind in ("binaries", "stripped", "stripped-no-pclntab"):
                    e = entries[f"{kind}/{b}/own__tool/tool"]
                    self.assertEqual(COMMIT, e["source_commit"])
                    self.assertEqual("go version go1.27.4 linux/amd64", e["compiler_version"])
                    self.assertEqual("-gcflags=all=-N -l", e["flags"])
        source = entries["sources/own__tool.tar.zst"]
        self.assertEqual(
            (COMMIT, "https://github.com/Own/Tool", "MIT"),
            (source["source_commit"], source["source_repo"], source["license"]))
        deps = json.loads((raw / "projects/own__tool/dependencies.json").read_text())
        self.assertEqual(("go", COMMIT, "github-osi", "MIT", ["LICENSE"]), (
            deps["lang"], deps["commit"], deps["license_gate"], deps["license"], deps["license_files"]))
        # corresponding source: licence files and the build scripts travel with the project
        for rel in ("LICENSE", "vendor/a.org/x/LICENSE", "build/build_go.py", "build/fb_postbuild.py",
                    "build/Dockerfile.lang", "build/rule.json"):
            self.assertIn(f"projects/own__tool/{rel}", entries)
        # every file but the manifest is listed with its size and digest
        files = {p.relative_to(raw).as_posix() for p in raw.rglob("*") if p.is_file()}
        self.assertEqual(files - {"manifest.jsonl.gz"}, set(entries))
        for rel, e in entries.items():
            data = (raw / rel).read_bytes()
            self.assertEqual((len(data), hashlib.sha256(data).hexdigest()), (e["size"], e["sha256"]))
        listed = subprocess.run(f"zstd -dc '{raw}/sources/own__tool.tar.zst' | tar -tf -", shell=True,
                                capture_output=True, text=True, check=True).stdout.split()
        self.assertIn("vendor/a.org/x/LICENSE", listed)
        self.assertIn("go.mod", listed)

    def test_the_same_artifacts_give_the_same_manifest(self):
        self.assertEqual(self.assemble("one"), self.assemble("two"))

    def test_a_tree_that_is_not_the_screened_one_is_refused(self):
        self.screen["tree_sha256"] = "0" * 64
        self.write_screen()
        with self.assertRaisesRegex(SystemExit, "screened tree"):
            self.assemble()

    def test_a_record_of_another_commit_is_refused(self):
        self.screen["commit"] = "b" * 40
        self.write_screen()
        with self.assertRaisesRegex(SystemExit, "screen record"):
            self.assemble()

    def test_a_missing_build_is_refused(self):
        self.snapshot("aarch64", ["aarch64-gc-Nl"])
        with self.assertRaisesRegex(SystemExit, "aarch64-gc-default"):
            self.assemble()

    def test_a_link_in_a_snapshot_is_refused(self):
        def link(snap):
            (snap / "gc-Nl/bin/tool").unlink()
            (snap / "gc-Nl/bin/tool").symlink_to("/etc/passwd")
        self.snapshot("x86_64", BUILDS["x86_64"], link)
        with self.assertRaisesRegex(SystemExit, "not a regular file"):
            self.assemble()


class SummaryTest(unittest.TestCase):
    def summary(self, refused):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "summary.json"
            with path.open("w") as f:  # the layout `pilot prepare-go` prints: `refused` last
                json.dump({"raw_manifest_sha256": "a" * 64, "stats": {"rows": 2},
                           "units": [{"build": "gc-Nl", "project": "p", "eligible_rows": 3, "rows": 2, "bands": {}}],
                           "refused": refused}, f, indent=2)
            return asm.summary(path)

    def test_the_summary_counts_the_refusals_without_listing_them(self):
        refusal = {"binary": "b", "die": 1, "entry": 2, "name": None, "reason": "generic_or_init"}
        got = self.summary([refusal] * 3)
        self.assertEqual(got["refused"], 3)
        self.assertEqual(got["stats"], {"rows": 2})
        self.assertEqual(got["units"][0]["rows"], 2)
        self.assertEqual(self.summary([])["refused"], 0)

if __name__ == "__main__":
    unittest.main()
