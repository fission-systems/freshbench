"""Tests for build/m2_assemble_c.py."""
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
                (d / "build.json").write_text(json.dumps({"success": True, "binaries": [{"file": "app"}], "flags": f"-{cfg}",
                                                          "cc_fb_version": f"{comp} 1.0 target={arch}"}))
                (d / "tu_log.jsonl").write_text("")
            out = job / f"tree-{arch}"
            out.mkdir(parents=True)
            tar = self.tmp / f"{arch}.tar"
            with tarfile.open(tar, "w") as t:
                t.add(snap, arcname="snap")
            subprocess.run(["zstd", "-q", "-f", str(tar), "-o", str(out / "snap.tar.zst")], check=True)

    def test_stage_layout_and_provenance(self):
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
        # what `freshbench manifest build --provenance` is given
        self.assertEqual(meta["builds"]["aarch64-clang-O2"],
                         {"compiler_version": "clang 1.0 target=aarch64", "flags": "-O2"})
        self.assertEqual(meta["builds"]["gcc-Os"]["flags"], "-Os")
        prov = asm.provenance([meta])
        self.assertEqual(prov["projects"], {"own__proj": {
            "source_commit": COMMIT, "source_repo": "https://github.com/Own/Proj", "license": "MIT"}})
        self.assertEqual(len(prov["builds"]), 24)
        self.assertEqual(prov["builds"]["own__proj|gcc-Os"], meta["builds"]["gcc-Os"])

    def test_the_manifest_is_the_canonical_one_beside_the_corpus(self):
        # run 52352245710: a manifest inside the corpus root is `unlisted` to `manifest verify`, and
        # a manifest written here had its own kind names, which `truth verify` does not read
        wf = (ROOT / ".github/workflows/prepare-m2-c.yml").read_text()
        self.assertIn('"$fb" manifest build /m2c/out/corpus /m2c/out/manifest.jsonl.gz', wf)
        self.assertIn('manifest="/m2c/out/manifest.jsonl.gz"', wf)
        self.assertNotIn("m2_assemble_c.py manifest", wf)

    def test_the_corpus_artifact_keeps_hidden_files(self):
        # run 52391083682: libtool's `.libs__*` binaries are in the manifest, and upload-artifact
        # leaves hidden files out unless it is told otherwise
        wf = (ROOT / ".github/workflows/prepare-m2-c.yml").read_text()
        upload = wf[wf.index("name: m2-c-corpus"):]
        self.assertIn("include-hidden-files: true", upload)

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

    def test_merge_code_bytes_reads_every_file_the_workflow_copies_and_sorts(self):
        # prepare-m2-c copies each (project, arch)'s code-bytes.json to one directory as
        # <project>-<arch>-code-bytes.json; matching the bare name alone merged nothing
        # (run 52423109185 published "[]")
        cb = self.tmp / "cb"
        cb.mkdir()
        (cb / "p-x86_64-code-bytes.json").write_text(json.dumps(
            [{"build": "gcc-O0", "project": "p", "file": "z"}, {"build": "gcc-O0", "project": "p", "file": "b"}]))
        (cb / "p-armv7-code-bytes.json").write_text(json.dumps([{"build": "clang-O0", "project": "p", "file": "a"}]))
        n = asm.merge_code_bytes(cb, self.tmp / "merged.json")
        self.assertEqual(n, 3)
        got = json.loads((self.tmp / "merged.json").read_text())
        self.assertEqual([(e["build"], e["file"]) for e in got], [("clang-O0", "a"), ("gcc-O0", "b"), ("gcc-O0", "z")])

    def test_merge_code_bytes_refuses_a_file_with_nothing_measured(self):
        cb = self.tmp / "cb"
        cb.mkdir()
        with self.assertRaisesRegex(SystemExit, "no code bytes"):
            asm.merge_code_bytes(cb, self.tmp / "merged.json")
        (cb / "p-x86_64-code-bytes.json").write_text("[]")
        with self.assertRaisesRegex(SystemExit, "no code bytes"):
            asm.merge_code_bytes(cb, self.tmp / "merged.json")


if __name__ == "__main__":
    unittest.main()
