"""Tests for build/m2_assemble_c.py."""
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

import m2_assemble_c as asm  # noqa: E402
import m2_qualify as mq  # noqa: E402

COMMIT = "a" * 40


def rule():
    return json.loads((ROOT / "selection/m2-c/rule.json").read_text())


class Qualifiers(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rule, cls.cands = mq.rule_and_candidates(ROOT / "selection/m2-c/rule.json", ROOT / "selection/m2-c")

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

    def test_each_band_gives_its_share_and_run_id(self):
        got = asm.qualifiers(self.rule, self.cands, self.verdicts(14))
        self.assertEqual(30, len(got))
        by_band = {}
        for q in got:
            by_band[q["band"]] = by_band.get(q["band"], 0) + 1
            self.assertEqual(str(100 + q["index"]), q["run_id"])
            self.assertRegex(q["commit"], "^[0-9a-f]{40}$")
        self.assertEqual({"50-499": 4, "500-4999": 13, ">=5000": 13}, by_band)  # share_amendment

    def test_unfinished_qualification_is_refused(self):
        with self.assertRaisesRegex(SystemExit, "needs_more"):
            asm.qualifiers(self.rule, self.cands, self.verdicts(9))


class StageAndManifest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        self.rule = rule()
        self.q = {"index": 3, "repo": "Own/Proj", "commit": COMMIT, "band": "50-499", "run_id": "1"}
        self.art = self.tmp / "artifacts"
        job = self.art / "3"
        src = self.tmp / "src"
        src.mkdir()
        (src / "main.c").write_text("int main(void) { return 0; }\n")
        (src / "LICENSE").write_text("MIT\n")
        (job / "src").mkdir(parents=True)
        sha = mq.pack_tree(str(src), str(job / "src/src.tar.gz"))
        (job / "license").mkdir(parents=True)
        (job / "license/LICENSE").write_text("MIT\n")
        self.screen = {"index": 3, "repo": "Own/Proj", "commit": COMMIT, "license": "MIT",
                       "result": "screened", "license_files": ["LICENSE"], "submodules": ["vendor/x"],
                       "tree_sha256": sha}
        (job / "screen").mkdir(parents=True)
        (job / "screen/screen.json").write_text(json.dumps(self.screen))
        for arch in self.rule["arches"]:
            snap = self.tmp / "snap-work" / arch / "snap"
            for b, comp, cfg in mq.build_names(self.rule, arch):
                d = snap / b
                (d / "bin").mkdir(parents=True)
                (d / "i").mkdir(parents=True)
                (d / "bin/app").write_bytes(f"{arch}-{comp}-{cfg}".encode())
                (d / "build.json").write_text(json.dumps({"success": True, "binaries": [{"file": "app"}]}))
                (d / "tu_log.jsonl").write_text("")
            out = job / f"tree-{arch}"
            out.mkdir(parents=True)
            tar = self.tmp / f"{arch}.tar"
            with tarfile.open(tar, "w") as t:
                t.add(snap, arcname="snap")
            subprocess.run(["zstd", "-q", "-f", str(tar), "-o", str(out / "snap.tar.zst")], check=True)

    def test_stage_and_manifest_layout(self):
        out = self.tmp / "out"
        meta = asm.stage_project(self.rule, self.q, self.art, out)
        self.assertEqual(meta["submodules"], ["vendor/x"])
        self.assertTrue((out / "corpus/corresponding-source/own__proj.tar.zst").is_file())
        for rel in ("LICENSE", "dependencies.json", "build/fbcc.py", "build/build_project.py",
                    "build/fb_postbuild.py", "build/Dockerfile.c", "build/rule.json"):
            self.assertTrue((out / "corpus/projects/own__proj" / rel).is_file())
        for arch in self.rule["arches"]:
            for comp in self.rule["compilers"]:
                for cfg in self.rule["configs"]:
                    self.assertTrue((out / "builds/own__proj" / arch / f"{comp}-{cfg}/build.json").is_file())
        # write dummy truth & binary files and check deterministic manifest
        for rel in ("binaries/gcc-O0/own__proj/app", "stripped/gcc-O0/own__proj/app",
                    "truth/gcc-O0/own__proj/targets.json", "sources/x86_64/own__proj/a.c"):
            p = out / "corpus" / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text("x")
        digest, count = asm.write_manifest(out / "corpus", [self.q])
        raw = gzip.open(out / "corpus/manifest.jsonl.gz", "rb").read()
        self.assertEqual(digest, hashlib.sha256(raw).hexdigest())
        entries = [json.loads(l) for l in raw.decode().splitlines()]
        self.assertEqual(count, len(entries))
        self.assertTrue(any(e["kind"] == "corresponding_source" and e["project"] == "own__proj" for e in entries))

    def test_wrong_tree_sha_is_refused(self):
        self.screen["tree_sha256"] = "0" * 64
        (self.art / "3/screen/screen.json").write_text(json.dumps(self.screen))
        with self.assertRaisesRegex(SystemExit, "screened tree"):
            asm.stage_project(self.rule, self.q, self.art, self.tmp / "out")

    def test_wrong_commit_is_refused(self):
        self.screen["commit"] = "b" * 40
        (self.art / "3/screen/screen.json").write_text(json.dumps(self.screen))
        with self.assertRaisesRegex(SystemExit, "screen record"):
            asm.stage_project(self.rule, self.q, self.art, self.tmp / "out")

    def test_merge_code_bytes_is_sorted(self):
        cb = self.tmp / "cb"
        (cb / "a").mkdir(parents=True)
        (cb / "b").mkdir(parents=True)
        (cb / "a/code-bytes.json").write_text(json.dumps([{"build": "gcc-O0", "project": "p", "binary": "z"}]))
        (cb / "b/code-bytes.json").write_text(json.dumps([{"build": "clang-O0", "project": "p", "binary": "a"}]))
        n = asm.merge_code_bytes(cb, self.tmp / "merged.json")
        self.assertEqual(n, 2)
        got = json.loads((self.tmp / "merged.json").read_text())
        self.assertEqual([e["build"] for e in got], ["clang-O0", "gcc-O0"])


if __name__ == "__main__":
    unittest.main()
