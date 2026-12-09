"""Network-free, synthetic evidence replay. No fixture is publication evidence."""
import gzip
import json
from pathlib import Path
import tempfile
import subprocess
import sys
import unittest

from ci import language_inputs as inputs, language_qualification as q
from ci import leaderboard_gate as gate
from ci.test_corpora import Corpus


class LanguageQualificationTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name)
        self.c = Corpus(self.base, "test-cpp", language="cpp", recompile=False,
                        arches=("x86_64", "aarch64"), configs=("O0", "O2"))
        self.c.write_meta(revision="a" * 40)
        self.rule = q.read_rule()
        self.pins = self.base / "pins"
        self.pins.write_text("FISSION_SHA=" + "f" * 40 + "\nANGR_VERSION=1\n")
        self.registry = {"fission": {"languages": ["c", "cpp"], "repo": "example/fission"},
                         "angr": {"languages": ["c", "cpp"], "version": "angr {ANGR_VERSION}", "repo": "example/angr"},
                         "other": {"version": "other 1"},
                         "analysis": {"decompile": False}, "llm": {"llm": True}}
        self.keys, self.binaries, self.facts, bases, _ = gate.load_population(
            self.c.data, self.c.dir / "manifest.jsonl.gz", self.c.meta)
        self.ids = gate.Identities(bases)

    def row(self, key, tool, mapped=True):
        return dict(zip(q.FIELDS, key), tool=tool, language=self.c.language,
                    scorer=f"freshbench-2+deadbeef.{self.c.language}+abc123 ged-budget=99",
                    function_id=self.ids.by_name[key], outcome="scored" if mapped else "no_output",
                    code_sha256="a" * 64 if mapped else None,
                    evidence={"mapped_lines": 1, "code_lines": 3, "valid_addresses": 1} if mapped else None,
                    source_graph={"nodes": 1, "edges": 0},
                    ged={"value": 0.0, "lower_bound": 0.0, "exact": True} if mapped else None,
                    row_schema=2, status={"ged": "pass" if mapped else "fail",
                    "strict": "pass" if mapped else "fail", "joern_ged": "not_measured" if mapped else "fail",
                    "types": "not_applicable" if mapped else "fail", "recompile": "not_measured" if mapped else "fail"})

    def jobs(self, tool, path, internal, run="123"):
        for key in sorted(self.keys):
            project, arch, _, _, *_ = key
            build = q.build_name(key)
            job_dir = path / run / f"{tool}-{build}-{project}"
            job_dir.mkdir(parents=True, exist_ok=True)
            row_dir = job_dir / "rows"
            row_dir.mkdir(exist_ok=True)
            proof = inputs.entries_for(self.c.meta, self.c.dir / "manifest.jsonl.gz", project, arch, build)
            version = q.pinned_version(tool, self.registry, self.pins)
            job = {"tool": tool, "tool_version": version, "freshbench_commit": "a" * 40,
                   "qualify_run": self.c.meta["qualify_run"], "evaluate_run": run,
                   "arch": arch, "project": project, "build": build, "track": "decompile",
                   "corpus": self.c.id, "corpus_manifest_sha256": self.c.meta["manifest_sha256"],
                   "internal": internal, "sweep": "abc" if not internal else "",
                   "language_qualification": {"language": self.c.language,
                       "context_sha256": "b" * 64, "inputs_sha256": inputs.entries_digest(proof)}}
            if tool != "fission":
                facts = self.facts[(build, project, key[4])]
                parts = {"tool": tool, "tool_version": version, "track": "decompile",
                         "project": project, "build": build, "binary": key[4],
                         **facts, "adapter_sha256": "c"*64, "harness_sha256": "b"*64, "env_sha256": "e"*64}
                job["reuse"] = [{"parts": parts, "key": gate.reuse_key(parts)}]
            (job_dir / "provenance.json").write_bytes(q.canonical(job))
            timing = dict(zip(q.FIELDS[:5], key[:5]), tool=tool, track="decompile",
                          wall_s=1, cpu_s=1, max_rss_mb=1, calls=1, failed_calls=0,
                          functions=2, jobs=1)
            (job_dir / "timing.jsonl").write_bytes(q.canonical(timing))
            with (row_dir / f"{tool}.jsonl").open("a") as f:
                f.write(q.canonical(self.row(key, tool)).decode())

    def cert(self, tool, path):
        return q.certificate(self.c.meta, self.keys, self.ids, self.registry, self.pins,
                             self.rule, tool, [path], 456, self.c.pins,
                             maintenance={"repo": self.registry[tool]["repo"], "commit": "a"*40,
                                          "checked_on": "2026-12-09", "committed_at": "2026-12-08T00:00:00Z"})

    def pin(self, tool, doc):
        path = self.c.dir / "qualification" / f"{tool}.json"
        path.parent.mkdir(exist_ok=True)
        path.write_bytes(q.canonical(doc))
        self.registry[tool]["qualification"] = {self.c.id: q.digest(path.read_bytes())}

    def test_fixed_sample_stratified_invariant_to_order(self):
        keys = {("p", arch, "gcc", cfg, "bin", f"f{i}") for arch in ("x86_64", "aarch64")
                for cfg in ("O0", "O2") for i in range(160)}
        a = q.sample(self.c.meta, keys, self.rule)
        self.assertEqual(a, q.sample(self.c.meta, reversed(sorted(keys)), self.rule))
        self.assertEqual(len(a), 400)
        self.assertEqual(len({k[1:4] for k in a}), 4)
        self.assertEqual(q.sample_plan(self.c.meta, keys, self.rule)["sample_sha256"],
                         q.digest(q.canonical(a)))

    def test_exact_50_percent_and_missing_infrastructure_are_not_passes(self):
        chosen = sorted(self.keys)
        rows = {k: self.row(k, "angr", i % 2 == 0) for i, k in enumerate(chosen)}
        self.assertEqual(q.summarize(chosen, rows, self.rule)["verdict"], "meets_threshold")
        del rows[chosen[1]]
        self.assertEqual(q.summarize(chosen, rows, self.rule)["verdict"], "incomplete")
        rows[chosen[1]] = self.row(chosen[1], "angr", False)
        rows[chosen[1]]["tags"] = ["job_deadline"]
        self.assertEqual(q.summarize(chosen, rows, self.rule)["verdict"], "incomplete")
        self.assertEqual(q.summarize(chosen, {}, self.rule)["verdict"], "not_run")
        pending = dict(self.rule, owner_approved=False)
        for k in chosen:
            rows[k] = self.row(k, "angr")
        self.assertEqual(q.summarize(chosen, rows, pending)["verdict"], "threshold_unset")
        rows[chosen[0]]["outcome"] = "abstain"
        self.assertEqual(q.summarize(chosen, rows, self.rule)["counts"]["unsupported"], 1)

    def test_certificate_deterministic_and_replayed_from_pinned_run(self):
        path = self.base / "qualification-run"
        self.jobs("angr", path, True)
        doc = self.cert("angr", path)
        self.assertEqual(q.canonical(doc), q.canonical(self.cert("angr", path)))
        self.assertEqual(doc["summary"]["verdict"], "meets_threshold")
        chosen = q.sample(self.c.meta, self.keys, self.rule)
        q.replay_certificate(doc, self.c.meta, chosen, self.ids, self.rule, "angr 1", self.c.pins)
        for field, value in (("sample_sha256", "0"*64), ("tool_version", "angr 2"),
                             ("summary", {"verdict": "meets_threshold"})):
            bad = dict(doc, **{field: value})
            with self.assertRaises(ValueError):
                q.replay_certificate(bad, self.c.meta, chosen, self.ids, self.rule, "angr 1", self.c.pins)
        self.pin("angr", doc)
        p = self.c.dir / "qualification/angr.json"
        p.write_bytes(p.read_bytes() + b" ")
        with self.assertRaisesRegex(ValueError, "digest mismatch"):
            q.read_certificate(self.c.meta, "angr", self.registry["angr"], self.c.pins, self.rule)

    def test_provenance_wrong_language_version_reuse_and_input_digest(self):
        path = self.base / "qualification-run"
        self.jobs("angr", path, True)
        prov = next(path.rglob("provenance.json"))
        orig = json.loads(prov.read_text())
        for edit in ({"internal": False}, {"tool_version": "angr 2"},
                     {"corpus_manifest_sha256": "0"*64}, {"reuse": [{"reused_from": "1"}]},
                     {"language_qualification": {"language": "cpp", "context_sha256": "a"*64, "inputs_sha256": "0"*64}}):
            prov.write_bytes(q.canonical(dict(orig, **edit)))
            with self.assertRaises(ValueError):
                self.cert("angr", path)
        prov.write_bytes(q.canonical(orig))
        # Extra artifact row cannot enter the denominator.
        rowfile = next((prov.parent / "rows").rglob("*.jsonl"))
        rowfile.write_bytes(rowfile.read_bytes() + rowfile.read_bytes())
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.cert("angr", path)

    def test_full_population_gate_and_qualification_context(self):
        qual = self.base / "qual"
        official = self.base / "official"
        rows = self.base / "rows"
        rows.mkdir()
        for tool in ("fission", "angr"):
            self.jobs(tool, qual, True)
            self.pin(tool, self.cert(tool, qual))
            self.jobs(tool, official, False, "789")
            for i, f in enumerate(sorted(official.rglob(f"{tool}.jsonl"))):
                (rows / f"{tool}-{i}.jsonl").write_bytes(f.read_bytes())
        self.assertEqual(set(q.eligible(self.c.meta, self.registry, self.c.pins, self.rule, self.pins)), {"angr", "fission"})
        def check():
            gate.validate_rows(rows, self.keys, self.registry, identities=self.ids, language="cpp")
            q.validate_publication(self.c.meta, self.registry, self.c.pins, self.pins, self.rule,
                                   self.keys, self.ids, rows, [official], self.binaries)
        check()
        f = rows / "angr-0.jsonl"
        orig = f.read_bytes()
        for update, msg in (({"language": "go"}, "language"), ({"scorer": "other"}, "scorer"),
                            ({"evidence": None}, "evidence"), ({"recompile": {}}, "C-only"),
                            ({"row_schema": 1}, "statuses")):
            r = json.loads(orig.splitlines()[0])
            r.update(update)
            f.write_bytes(q.canonical(r) + b"\n".join(orig.splitlines()[1:]) + b"\n")
            with self.assertRaisesRegex(ValueError, msg):
                check()
        f.write_bytes(orig)
        f.write_bytes(b"\n".join(orig.splitlines()[1:]) + b"\n")
        with self.assertRaisesRegex(ValueError, "incomplete"):
            check()
        f.write_bytes(orig)
        timing = next(official.rglob("timing.jsonl"))
        data = timing.read_bytes()
        timing.unlink()
        with self.assertRaisesRegex(ValueError, "incomplete timing"):
            check()
        timing.write_bytes(data)
        p = next(official.rglob("provenance.json"))
        job = json.loads(p.read_text())
        job["language_qualification"]["context_sha256"] = "d"*64
        p.write_bytes(q.canonical(job))
        with self.assertRaisesRegex(ValueError, "context differs"):
            check()

    def test_cli_replays_complete_cpp_go_and_rust_fixtures(self):
        for lang in ("cpp", "go", "rust"):
            with self.subTest(lang=lang):
                base = self.base / lang
                self.c = Corpus(base, f"test-{lang}", language=lang, recompile=False)
                self.c.write_meta(revision="a"*40)
                self.keys, self.binaries, self.facts, bases, _ = gate.load_population(
                    self.c.data, self.c.dir / "manifest.jsonl.gz", self.c.meta)
                self.ids = gate.Identities(bases)
                for tool in ("fission", "angr"):
                    self.registry[tool]["languages"] = ["c", lang]
                    self.jobs(tool, base / "qualification", True)
                    self.pin(tool, self.cert(tool, base / "qualification"))
                    self.jobs(tool, base / "official", False, "789")
                rows = base / "rows"
                rows.mkdir()
                for i, f in enumerate(sorted((base / "official").rglob("rows/*.jsonl"))):
                    (rows / f"{i}.jsonl").write_bytes(f.read_bytes())
                meta = base / "meta.json"
                meta.write_bytes(q.canonical({"pins": {"corpus build (qualify-arch run)": self.c.meta["qualify_run"]}}))
                registry = base / "registry.json"
                registry.write_bytes(q.canonical(self.registry))
                sweep = base / "manifests/sweep-abc"
                sweep.mkdir(parents=True)
                (sweep / "sweep.json").write_bytes(q.canonical({"runs": ["789"]}))
                audit = base / "audit.json"
                r = subprocess.run([sys.executable, str(q.ROOT / "ci/leaderboard_gate.py"),
                    "--corpus-id", self.c.id, "--corpora", str(self.c.pins),
                    "--corpus", str(self.c.data), "--manifest", str(self.c.dir / "manifest.jsonl.gz"),
                    "--rows", str(rows), "--meta", str(meta), "--registry", str(registry),
                    "--pins", str(self.pins), "--provenance", str(base / "official"),
                    "--sweep-manifests", str(base / "manifests"), "--qualification-out", str(audit)],
                    capture_output=True, text=True)
                self.assertEqual(r.returncode, 0, r.stderr)
                result = json.loads(audit.read_text())
                self.assertEqual(result["language"], lang)
                self.assertEqual(result["tools"]["other"]["verdict"], "not_run")
                self.assertEqual(result["tools"]["analysis"]["verdict"], "not_applicable")

    def test_go_rust_metric_applicability(self):
        for lang in ("go", "rust"):
            row = self.row(sorted(self.keys)[0], "angr")
            row["language"] = lang
            q.validate_metric_row(row, lang)
            row["status"]["joern_ged"] = "pass"
            with self.assertRaises(ValueError):
                q.validate_metric_row(row, lang)

    def test_not_eligible_without_declared_evidence_and_c_unchanged(self):
        with self.assertRaisesRegex(ValueError, "no pinned qualification"):
            q.eligible(self.c.meta, self.registry, self.c.pins, self.rule, self.pins)
        self.assertIs(q.eligible(dict(self.c.meta, language="c"), self.registry), self.registry)


class LanguageInputsTest(unittest.TestCase):
    def test_pinned_subset_and_tampering(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            corpus = {"language": "rust", "revision": "a"*40, "arches": ["x86_64"],
                      "compilers": ["rustc"], "configs": ["O0"]}
            build, project = "rustc-O0", "p"
            source = "sources/x86_64/p/f.rs"
            binary = "b"
            data = {source: b"fn f() {}", f"binaries/{build}/{project}/{binary}": b"binary",
                    f"stripped/{build}/{project}/{binary}": b"stripped"}
            truth = {"language": "rust", "project": "p", "arch": "x86_64", "compiler": "rustc",
                     "config": "O0", "binaries": {"b": {"sha256": q.digest(b"binary"),
                       "stripped_sha256": q.digest(b"stripped"), "functions": [{"source_path": source}]}}}
            data[f"truth/{build}/{project}/targets.json"] = q.canonical(truth)
            manifest = root / "manifest.jsonl.gz"
            with gzip.open(manifest, "wb") as f:
                for name, content in data.items():
                    p = root / name
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_bytes(content)
                    f.write(q.canonical({"path": name, "size": len(content), "sha256": q.digest(content)}))
            entries = inputs.entries_for(corpus, manifest, project, "x86_64", build)
            self.assertEqual(inputs.verify(root, entries, corpus, project, "x86_64"), inputs.entries_digest(entries))
            (root / source).write_bytes(b"fn g() {}")
            with self.assertRaisesRegex(ValueError, "input digest mismatch"):
                inputs.verify(root, entries, corpus, project, "x86_64")
