"""Tests for build/m2_assemble_cpp_r2.py and .github/workflows/prepare-m2-cpp-r2.yml."""
import gzip
import hashlib
import importlib.util
import io
import json
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "build"))


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


asm = load(ROOT / "build" / "m2_assemble_cpp_r2.py", "m2_assemble_cpp_r2")
mq = asm.mq
RULE = json.loads((ROOT / "selection" / "m2-cpp-r2" / "rule.json").read_text())


def write_tar_gz(path, files):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(path, "w:gz") as t:
        for name, data in files.items():
            info = tarfile.TarInfo(name)
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
    return mq.sha256_file(str(path))


def write_snap_zst(path, rule, arches_build_fn):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        snap = Path(tmp) / "snap"
        arches_build_fn(snap)
        tar = Path(tmp) / "snap.tar"
        with tarfile.open(tar, "w") as t:
            t.add(snap, arcname="snap")
        subprocess.run(["zstd", "-q", "-f", str(tar), "-o", str(path)], check=True)


@unittest.skipUnless(shutil.which("zstd"), "zstd not installed")
class AssembleCppTest(unittest.TestCase):
    def test_assemble_and_provenance_roundtrip(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            q = {"index": 15, "band": "50-499", "repo": "Owner/Proj", "commit": "a" * 40, "run_id": "99"}
            job = t / "artifacts" / "15"
            tree_sha = write_tar_gz(job / "src" / "src.tar.gz", {"main.cpp": b"int main() {}\n"})
            (job / "license").mkdir(parents=True)
            (job / "license" / "LICENSE").write_text("MIT\n")
            screen = {
                "index": 15,
                "repo": "Owner/Proj",
                "commit": "a" * 40,
                "result": "screened",
                "license": "MIT",
                "license_files": ["LICENSE"],
                "submodules": [],
                "tree_sha256": tree_sha,
            }
            mq.write_json(str(job / "screen" / "screen.json"), screen)

            for arch in RULE["arches"]:
                def populate(snap, arch=arch):
                    for bname, comp, cfg in mq.build_names(RULE, arch):
                        b = snap / bname
                        (b / "bin").mkdir(parents=True)
                        (b / "stripped").mkdir(parents=True)
                        (b / "i").mkdir(parents=True)
                        (b / "bin" / "app").write_bytes(b"unstripped")
                        (b / "stripped" / "app").write_bytes(b"stripped")
                        (b / "i" / "0.ii").write_text("// tu\n")
                        (b / "tu_log.jsonl").write_text("{}\n")
                        (b / "postbuild.json").write_text("[]\n")
                        mq.write_json(str(b / "build.json"), {
                            "compiler": comp,
                            "config": cfg,
                            "arch": arch,
                            "flags": f"-{cfg}",
                            "work_dir": "/work",
                            "cc_fb_version": f"{comp} 16",
                            "binaries": [{"file": "app"}],
                        })
                write_snap_zst(job / f"tree-{arch}" / "snap.tar.zst", RULE, populate)

            raw = t / "raw"
            pin = asm.assemble(RULE, [q], str(t / "artifacts"), str(raw))
            raw_manifest = gzip.decompress((raw / "manifest.jsonl.gz").read_bytes())
            self.assertEqual(hashlib.sha256(raw_manifest).hexdigest(), pin)
            entries = [json.loads(l) for l in raw_manifest.decode().splitlines()]
            kinds = {e["kind"] for e in entries}
            self.assertEqual(kinds, {"binary", "stripped", "preprocessed", "source_archive", "license", "build_record"})

            prov = asm.provenance_from_manifest(str(raw))
            self.assertEqual(prov["projects"]["owner__proj"]["license"], "MIT")
            self.assertEqual(len(prov["builds"]), 12)
            self.assertEqual(prov["builds"]["owner__proj|gcc-O0"]["compiler_version"], "gcc 16")
            self.assertTrue((raw / "preprocessed" / "aarch64-clang-Os" / "owner__proj.tar.zst").is_file())

    def test_qualifiers_refuses_unfinished_qualification(self):
        cands = mq.load_candidates(str(ROOT / "selection" / "m2-cpp-r2"), mq.effective_rule(RULE))
        with self.assertRaises(SystemExit) as e:
            asm.qualifiers(RULE, cands, {})
        self.assertIn("not finished", str(e.exception))

    def test_rejects_unsafe_binary_name(self):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            q = {"index": 15, "band": "50-499", "repo": "Owner/Proj", "commit": "a" * 40, "run_id": "99"}
            job = t / "artifacts" / "15"
            tree_sha = write_tar_gz(job / "src" / "src.tar.gz", {"main.cpp": b"int main() {}\n"})
            mq.write_json(str(job / "screen" / "screen.json"), {
                "index": 15, "repo": "Owner/Proj", "commit": "a" * 40, "result": "screened",
                "license": "MIT", "license_files": [], "submodules": [], "tree_sha256": tree_sha,
            })

            def populate(snap):
                for bname, comp, cfg in mq.build_names(RULE, RULE["arches"][0]):
                    b = snap / bname
                    (b / "bin").mkdir(parents=True)
                    (b / "stripped").mkdir(parents=True)
                    (b / "i").mkdir(parents=True)
                    (b / "tu_log.jsonl").write_text("{}\n")
                    (b / "postbuild.json").write_text("[]\n")
                    mq.write_json(str(b / "build.json"), {
                        "compiler": comp, "config": cfg, "flags": "", "work_dir": "/w",
                        "binaries": [{"file": "../evil"}],
                    })
            write_snap_zst(job / f"tree-{RULE['arches'][0]}" / "snap.tar.zst", RULE, populate)
            with self.assertRaises(SystemExit) as e:
                asm.assemble(RULE, [q], str(t / "artifacts"), str(t / "raw"))
            self.assertIn("unsafe binary name", str(e.exception))


class WorkflowTest(unittest.TestCase):
    def test_prepare_workflow_uses_shared_lock_and_pilot_prepare(self):
        import yaml
        text = (ROOT / ".github" / "workflows" / "prepare-m2-cpp-r2.yml").read_text()
        wf = yaml.safe_load(text)
        self.assertEqual(list(wf[True]), ["workflow_dispatch"])
        self.assertEqual(wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})
        self.assertIn("freshbench pilot prepare /m2cpp/raw", text)
        self.assertIn("build/m2_assemble_cpp_r2.py", text)
        self.assertIn("include-hidden-files: true", text)


if __name__ == "__main__":
    unittest.main()
