import gzip
import json
from pathlib import Path
import tempfile
import unittest
from contextlib import redirect_stdout, redirect_stderr
import io

from ci import performance_qualify as q


# Implements the command/profile protocol, not FreshBench scoring. This
# fixture exercises the qualification driver and cannot qualify a scorer.
FAKE = r'''#!/usr/bin/env python3
import json, os, pathlib, sys
args = sys.argv[1:]
if args[0] == "truth":
    sys.exit(0)
def opt(k):
    return args[args.index(k)+1]
cache = pathlib.Path(opt("--cache")) if "--cache" in args else None
warm = cache is not None and cache.exists()
if cache:
    cache.write_text("cache")
budget = int(opt("--budget"))
variant = "head" if "head" in pathlib.Path(sys.argv[0]).name else "base"
mode = pathlib.Path(sys.argv[0]).read_text().splitlines()[-1]
language = os.environ.get("QUAL_FIXTURE_LANG", "c")
rows = []
for name, outcome in [("f", "scored"), ("g", "no_output")]:
    r = dict(project="p", arch="x86_64", compiler="gcc", config="O0",
             binary="b", function=name, tool=opt("--tool"), outcome=outcome,
             row_schema=2, status={"ged": "pass" if name == "f" else "fail"},
             scorer=variant + " ged-budget=" + str(budget))
    if name == "f":
        r["ged"] = {"value": 0, "exact": True, "lower_bound": 0}
    else:
        r["failure"] = "no_record"
    if language != "c":
        r["language"] = language
    rows.append(r)
if variant == "head" and "mutate-ged" in mode:
    rows[0]["ged"]["lower_bound"] = 1
if variant == "head" and "drop-row" in mode:
    rows.pop()
if variant == "head" and "change-failure" in mode:
    rows[1]["failure"] = "crash"
if warm and "bad-warm" in mode:
    warm = False
if warm and "reorder" in mode:
    rows.reverse()
pathlib.Path(opt("--out")).write_text("".join(json.dumps(r)+"\n" for r in rows))
meta = dict(kind="meta", command="rescore", commit=os.environ["FRESHBENCH_COMMIT"],
            corpus_revision=os.environ["FRESHBENCH_CORPUS_REVISION"], ged_budget=budget,
            jobs=int(os.environ["RAYON_NUM_THREADS"]), build_profile="release",
            rustc="test-rust", cargo_lock_sha256="abc", cpu_model="test", scorer=variant,
            cores=4, memory_bytes=42, os="linux", arch="x86_64", os_version="test",
            total_wall_ns=1000000000 if variant=="base" else 500000000,
            cpu_s=1, peak_rss_kib=1024)
pathlib.Path(os.environ["FRESHBENCH_PROFILE_OUT"]).write_text(json.dumps(meta)+"\n")
print("score cache: 1 hits, 0 scored;" if warm else "score cache: 0 hits, 1 scored;", file=sys.stderr)
'''


class Qualification(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.d = Path(self.tmp.name)
        self.root = self.d / "corpus"
        self.truth = self.root / "truth/gcc-O0/p/targets.json"
        self.truth.parent.mkdir(parents=True)
        self.truth.write_text(json.dumps(dict(project="p", arch="x86_64", compiler="gcc",
                                             config="O0", binaries={"b": {"functions": [
                                                 {"name": "f"}, {"name": "g"}]}})))
        result = self.root / "results/t/gcc-O0/p/records.jsonl.gz"
        result.parent.mkdir(parents=True)
        with gzip.open(result, "wt") as f:
            f.write('{"function":"f"}\n')
        for v in ("base", "head"):
            self.scorer(v)
        self.out = self.d / "out"

    def scorer(self, variant, mode="normal"):
        path = self.d / variant
        path.write_text(FAKE + "\n# " + mode + "\n")
        path.chmod(0o755)

    def run_args(self, *extra, language="c", diagnostic=True):
        args = ["--root", str(self.root), "--out", str(self.out),
                "--baseline", str(self.d / "base"), "--candidate", str(self.d / "head"),
                "--base-commit", "a"*40, "--head-commit", "b"*40,
                "--revision", "test", "--tool", "t", "--language", language,
                "--jobs", "1", "2", "--repeats", "1"]
        if diagnostic:
            args.append("--diagnostic")
        with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
            code = q.main(args + list(extra))
        return code, json.loads((self.out / "qualification.json").read_text())

    def test_cold_warm_thread_and_scorer_equivalence(self):
        code, report = self.run_args()
        self.assertEqual(code, 0)
        self.assertEqual(report["status"], "passed")
        self.assertFalse(report["publishable"])
        self.assertEqual(report["expected_rows"], 2)
        self.assertEqual(len(report["runs"]), 12)
        self.assertEqual(len({r["semantic_sha256"] for r in report["runs"]}), 1)
        self.assertEqual(len({r["row_sha256"] for r in report["runs"]}), 2)
        self.assertTrue(all(r["hit_rate"] == 1 for r in report["runs"] if r["mode"] == "warm"))
        self.assertTrue(all(r["wall_speedup"] == 2 for r in report["summaries"]
                            if r["variant"] == "head"))

    def test_all_language_populations_kept_separate(self):
        for lang in q.LANGUAGES:
            with self.subTest(lang=lang):
                pb = json.loads(self.truth.read_text())
                pb["language"] = lang
                self.truth.write_text(json.dumps(pb))
                self.assertEqual(len(q.targets(self.root, lang)), 2)
                for wrong in set(q.LANGUAGES) - {lang}:
                    with self.assertRaisesRegex(ValueError, "wrong language"):
                        q.targets(self.root, wrong)

    def test_changed_ged_and_failures_and_population_rejected(self):
        for mode in ("mutate-ged", "change-failure", "drop-row", "reorder", "bad-warm"):
            with self.subTest(mode=mode):
                self.out = self.d / mode
                self.scorer("head", mode)
                code, report = self.run_args()
                self.assertEqual(code, 1)
                self.assertEqual(report["status"], "failed")
                self.assertNotIn("summaries", report)

    def test_pinned_manifest_allows_separately_hashed_outputs(self):
        manifest = self.d / "manifest.jsonl.gz"
        with gzip.open(manifest, "wt") as f:
            f.write(json.dumps({"path": self.truth.relative_to(self.root).as_posix(),
                                "size": self.truth.stat().st_size, "sha256": q.sha(self.truth)}) + "\n")
        digest = q.sha(manifest, compressed=True)
        code, report = self.run_args("--manifest", str(manifest), "--manifest-digest", digest,
                                     diagnostic=False)
        self.assertEqual(code, 0)
        self.assertEqual(report["scope"], "manifest_verified")
        self.truth.write_text("{}")
        with self.assertRaisesRegex(ValueError, "manifest content mismatch"):
            q.verify_manifest(self.root, manifest, digest)

    def test_snapshot_and_duplicate_truth(self):
        initial = q.snapshot(self.root)
        (self.root / "extra").write_text("new")
        self.assertNotEqual(initial, q.snapshot(self.root))
        pb = json.loads(self.truth.read_text())
        pb["binaries"]["b"]["functions"].append({"name": "f"})
        self.truth.write_text(json.dumps(pb))
        with self.assertRaisesRegex(ValueError, "duplicate truth"):
            q.targets(self.root, "c")

    def test_truth_path_and_digest_reused_without_cache(self):
        truth = self.d / "pack"
        truth.mkdir()
        (truth / "TRUTH.json").write_text("{}")
        code, report = self.run_args("--truth", str(truth), "--truth-digest", "c"*64)
        self.assertEqual(code, 0)
        self.assertEqual(len([r for r in report["runs"] if r["mode"] == "truth"]), 2)

    def test_truth_with_existing_warm_cache(self):
        truth = self.d / "pack"
        truth.mkdir()
        (truth / "TRUTH.json").write_text("{}")
        code, report = self.run_args("--truth", str(truth), "--truth-digest", "c"*64, "--truth-cache")
        self.assertEqual(code, 0)
        combined = [r for r in report["runs"] if r["mode"] in ("truth_cold", "truth_warm")]
        self.assertEqual(len(combined), 4)
        self.assertTrue(all(r["hit_rate"] == (r["mode"] == "truth_warm") for r in combined))
        self.assertEqual(len({r["semantic_sha256"] for r in report["runs"]}), 1)


if __name__ == "__main__":
    unittest.main()
