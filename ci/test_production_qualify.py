"""Production staging must derive complete units from reviewed parent pins."""
import gzip
import json
from pathlib import Path
from types import SimpleNamespace
import tempfile
import unittest

from ci import production_qualify as p, performance_qualify as q
from ci.test_corpora import Corpus


class ProductionScope(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.c = Corpus(self.root, "test-prod", projects=("p", "q"), configs=("O0",))
        entries = []

        def write(rel, content, kind):
            path = self.c.data / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
            entries.append(dict(path=rel, kind=kind, size=len(content), sha256=q.sha(path)))
            return q.sha(path)

        for project in self.c.projects:
            unit = f"gcc-O0/{project}"
            rel = f"truth/{unit}/targets.json"
            truth = json.loads((self.c.data / rel).read_text())
            binary = truth["binaries"]["bin"]
            binary["sha256"] = write(f"binaries/{unit}/bin", b"debug", "binary")
            binary["stripped_sha256"] = write(f"stripped/{unit}/bin", b"stripped", "stripped")
            source = f"sources/x86_64/{project}/a.c"
            write(source, b"int f(void) { return 0; }", "source")
            write(f"projects/{project}/LICENSE", b"license", "license")
            for row in binary["functions"]:
                row["source_path"] = source
            write(rel, json.dumps(truth).encode(), "ground_truth")
        manifest = self.c.dir / "manifest.jsonl.gz"
        with gzip.open(manifest, "wt") as f:
            for entry in entries:
                f.write(json.dumps(entry) + "\n")
        self.c.meta["manifest_sha256"] = q.sha(manifest, compressed=True)
        (self.c.dir / "corpus.json").write_text(json.dumps(self.c.meta))
        self.args = SimpleNamespace(corpus=self.c.id, corpora=self.c.pins, unit=["gcc-O0/p"],
                                    all=False, max_bytes=100000, source_dir=self.c.data,
                                    fetch=False, out=self.root / "stage")

    def test_subset_and_full(self):
        scope = p.stage(self.args)
        self.assertEqual((scope["targets"], scope["files"]), (2, 5))
        self.assertFalse(scope["full_corpus"])
        self.assertEqual(scope, p.verify_scope(self.args.out, self.c.id, self.c.pins))
        self.args.out = self.root / "full"
        self.args.all, self.args.unit = True, []
        scope = p.stage(self.args)
        self.assertEqual((scope["targets"], scope["files"]), (4, 10))
        self.assertTrue(scope["full_corpus"])
        self.assertEqual(scope["manifest_sha256"], self.c.meta["manifest_sha256"])
        self.assertEqual(scope, p.verify_scope(self.args.out, self.c.id, self.c.pins))

    def test_tampering(self):
        p.stage(self.args)
        path = self.args.out / "data/sources/x86_64/p/a.c"
        path.write_text("modified")
        with self.assertRaisesRegex(ValueError, "manifest content mismatch"):
            p.verify_scope(self.args.out, self.c.id, self.c.pins)

    def test_self_consistent_subset_forgery(self):
        scope = p.stage(self.args)
        manifest = self.args.out / "manifest.jsonl.gz"
        with gzip.open(manifest, "rt") as f:
            lines = [line for line in f if "LICENSE" not in line]
        (self.args.out / "data/projects/p/LICENSE").unlink()
        with gzip.open(manifest, "wt") as f:
            f.writelines(lines)
        scope["files"] -= 1
        scope["bytes"] -= len(b"license")
        scope["manifest_sha256"] = q.sha(manifest, compressed=True)
        (self.args.out / "scope.json").write_text(json.dumps(scope))
        with self.assertRaisesRegex(ValueError, "differs from parent"):
            p.verify_scope(self.args.out, self.c.id, self.c.pins)

    def test_byte_cap_and_duplicate_unit(self):
        self.args.max_bytes = 1
        with self.assertRaisesRegex(ValueError, "byte cap"):
            p.stage(self.args)
        self.args.out = self.root / "duplicate"
        self.args.unit *= 2
        with self.assertRaisesRegex(ValueError, "duplicate"):
            p.stage(self.args)

    def test_group_selection_and_parallel_staging(self):
        self.args.unit = []
        self.args.project = ["p"]
        self.args.arch = ["x86_64"]
        self.args.fetch_workers = 2
        scope = p.stage(self.args)
        self.assertEqual(scope["units"], ["gcc-O0/p"])
        self.assertEqual(scope, p.verify_scope(self.args.out, self.c.id, self.c.pins))
        self.args.out = self.root / "unknown"
        self.args.arch = ["armv7"]
        with self.assertRaisesRegex(ValueError, "unknown"):
            p.stage(self.args)
        self.args.arch = ["x86_64"]
        self.args.fetch_workers = 9
        with self.assertRaisesRegex(ValueError, "fetch-workers"):
            p.stage(self.args)
        self.args.fetch_workers = 2
        self.args.all = True
        with self.assertRaisesRegex(ValueError, "cannot mix"):
            p.stage(self.args)
