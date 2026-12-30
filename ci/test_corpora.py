"""The corpus dimension (RFC M2, CPP-9): tables of several frozen corpora are
swept, gated and published side by side and never pooled.

- M1 is the corpus `m1`, and its pinned metadata says what the gate used to
  hard-code (285,875 targets in 960 truth files of 48 builds);
- a second corpus is gated by its own manifest and metadata, added as files;
- a table that mixes corpora, or whose jobs ran on another corpus than its run
  list names, is refused;
- a corpus without a recompile column refuses recompile side files;
- the site gets one ranking per corpus at the corpus's own path;
- the sweep plan takes a corpus.

Run from the repository root: python -m unittest ci.test_corpora
"""
import gzip
import hashlib
import itertools
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from ci import corpora, corpus_pages, publication_nav
from ci.leaderboard_gate import (KEY_FIELDS, load_population, refuse_recompile, reuse_key, truth_facts,
                                 validate_corpus_provenance)
from ci.sweep_plan import plan, population

ROOT = Path(__file__).resolve().parent.parent
GATE = ROOT / "ci" / "leaderboard_gate.py"
SWEEP_PLAN = ROOT / "ci" / "sweep_plan.py"


def build_name(arch, compiler, config):
    return f"{compiler}-{config}" if arch == "x86_64" else f"{arch}-{compiler}-{config}"


class Corpus:
    """A synthetic frozen corpus: `corpus/<id>/` (metadata, manifest, dedup
    files) under `pins`, and its downloaded truth under `data`."""

    def __init__(self, base, cid, language="c", arches=("x86_64",), compilers=("gcc",), configs=("O0", "O2"),
                 projects=("p",), functions=("f", "g"), recompile=True, site_path=None, salt=""):
        self.id, self.language, self.projects = cid, language, tuple(projects)
        self.pins = Path(base) / "corpora"
        self.dir = self.pins / cid
        self.data = Path(base) / "data" / cid
        self.dir.mkdir(parents=True)
        entries, self.keys = [], set()
        for arch, compiler, config, project in itertools.product(arches, compilers, configs, projects):
            build = build_name(arch, compiler, config)
            funcs = [{"name": f, "address": 0x1000 + 0x10 * i, "high_pc": 0x1008 + 0x10 * i}
                     for i, f in enumerate(functions)]
            unit = {"project": project, "arch": arch, "compiler": compiler, "config": config,
                    "binaries": {"bin": {"sha256": hashlib.sha256(f"{salt}{build}{project}".encode()).hexdigest(),
                                         "stripped_sha256": hashlib.sha256(f"s{salt}{build}".encode()).hexdigest(),
                                         "functions": funcs}}}
            if language != "c":
                unit["language"] = language
            rel = f"truth/{build}/{project}/targets.json"
            data = json.dumps(unit).encode()
            (self.data / rel).parent.mkdir(parents=True, exist_ok=True)
            (self.data / rel).write_bytes(data)
            entries.append({"path": rel, "sha256": hashlib.sha256(data).hexdigest(), "size": len(data),
                            "kind": "ground_truth", "project": project, "arch": arch, "compiler": compiler,
                            "config": config})
            self.keys |= {(project, arch, compiler, config, "bin", f) for f in functions}
        text = "".join(json.dumps(e) + "\n" for e in entries).encode()
        with gzip.open(self.dir / "manifest.jsonl.gz", "wb") as f:
            f.write(text)
        dedup = [f"duplicates-{a}.json" for a in arches]
        for d in dedup:
            (self.dir / d).write_text("{}")
        self.meta = {
            "id": cid, "label": cid.upper() if cid == "m1" else cid, "language": language,
            "dataset": "example/dataset", "subtree": cid, "revision": "r" * 40,
            # one qualify run per corpus: two corpora never share one (corpora.check_distinct)
            "qualify_run": "1111" if cid == "m1" else "1234", "manifest_sha256": hashlib.sha256(text).hexdigest(),
            "arches": list(arches), "compilers": list(compilers), "configs": list(configs),
            "projects": len(projects), "truth_files": len(entries), "targets": len(self.keys),
            "recompile": recompile, "site_path": f"{cid}/" if site_path is None else site_path,
            "split": [], "dedup": dedup,
        }
        self.write_meta()

    def write_meta(self, **changes):
        self.meta.update(changes)
        (self.dir / "corpus.json").write_text(json.dumps(self.meta, indent=2))
        return self.meta


class Table:
    """The inputs of one gate run over a corpus: two tools' rows, their jobs'
    provenance, the sweep's manifest and the page metadata."""

    def __init__(self, base, corpus, prov_corpus="same", tools=("fission", "angr")):
        self.base, self.corpus = Path(base), corpus
        self.dl = self.base / "dl"
        self.rows = self.base / "site-src" / "rows"
        self.rows.mkdir(parents=True)
        self.registry = self.base / "tools.json"
        self.registry.write_text(json.dumps({t: {} for t in tools}))
        self.sweeps = self.base / "sweep-manifests"
        runs = []
        for i, tool in enumerate(tools):
            run = str(100 + i)
            runs.append(run)
            for project in corpus.projects:
                self.job(tool, run, prov_corpus, project=project)
        (self.sweeps / "sweep-abcdef012-1").mkdir(parents=True)
        (self.sweeps / "sweep-abcdef012-1" / "sweep.json").write_text(json.dumps({"runs": runs}))
        self.meta = self.base / "meta.json"
        self.meta.write_text(json.dumps({"pins": {"corpus build (qualify-arch run)": corpus.meta["qualify_run"]}}))

    def job(self, tool, run, prov_corpus, project):
        c = self.corpus
        job = self.dl / run / f"eval-{project}-{tool}"
        (job / "rows").mkdir(parents=True)
        rows = [dict(zip(KEY_FIELDS, k), tool=tool, scorer="s", outcome="no_output", tags=[],
                     **({"language": c.language} if c.language != "c" else {}))
                for k in sorted(k for k in c.keys if k[0] == project)]
        text = "".join(json.dumps(r) + "\n" for r in rows)
        (job / "rows" / f"{tool}.jsonl").write_text(text)
        (self.rows / f"{run}_{project}_{tool}.jsonl").write_text(text)
        timing = []
        for rel in sorted((c.data / "truth").rglob("targets.json")):
            unit = json.loads(rel.read_text())
            if unit["project"] != project:
                continue
            for binary, record in unit["binaries"].items():
                timing.append(dict(tool=tool, track="decompile", project=project,
                                   arch=unit["arch"], compiler=unit["compiler"], config=unit["config"],
                                   binary=binary, functions=truth_facts(unit, record)["functions"],
                                   calls=1, failed_calls=0, jobs=1, wall_s=1.0, cpu_s=0.5, max_rss_mb=1.0))
        (job / "timing.jsonl").write_text("".join(json.dumps(t) + "\n" for t in timing))
        prov = {"tool": tool, "tool_version": f"{tool} 1", "qualify_run": c.meta["qualify_run"],
                "evaluate_run": run, "project": project, "track": "decompile", "sweep": "abcdef012-1"}
        if prov_corpus == "same":
            prov.update(corpus=c.id, corpus_manifest_sha256=c.meta["manifest_sha256"])
        elif prov_corpus is not None:  # (corpus id, manifest sha) of another corpus
            prov.update(corpus=prov_corpus[0], corpus_manifest_sha256=prov_corpus[1])
        if tool != "fission":
            prov["reuse"] = self.reuse_entries(tool, project)
        (job / "provenance.json").write_text(json.dumps(prov))

    def reuse_entries(self, tool, project):
        out = []
        for rel in sorted((self.corpus.data / "truth").rglob("targets.json")):
            unit = json.loads(rel.read_text())
            if unit["project"] != project:
                continue
            for binary, record in unit["binaries"].items():
                facts = truth_facts(unit, record)
                parts = {"tool": tool, "tool_version": f"{tool} 1", "track": "decompile", "project": project,
                         "build": rel.parent.parent.name, "binary": binary,
                         "stripped_sha256": facts["stripped_sha256"], "requests_sha256": facts["requests_sha256"],
                         "adapter_sha256": "a", "harness_sha256": "h", "env_sha256": "e"}
                out.append({"key": reuse_key(parts), "parts": parts})
        return out

    def gate(self, corpus_id=None, corpus=None):
        c = corpus or self.corpus
        return subprocess.run(
            [sys.executable, str(GATE), "--corpora", str(c.pins), "--corpus-id", corpus_id or c.id,
             "--corpus", str(c.data), "--manifest", str(c.dir / "manifest.jsonl.gz"),
             "--rows", str(self.rows), "--meta", str(self.meta), "--registry", str(self.registry),
             "--boundaries", str(self.dl), "--provenance", str(self.dl), "--sweep-manifests", str(self.sweeps)],
            capture_output=True, text=True)


class TimingCoverageTest(unittest.TestCase):
    def test_missing_mismatched_and_duplicate_timing(self):
        with tempfile.TemporaryDirectory() as d:
            c = Corpus(d, "m1")
            t = Table(Path(d) / "table", c)
            self.assertEqual(t.gate().returncode, 0)
            f = next(t.dl.rglob("timing.jsonl"))
            original = f.read_text()
            lines = original.splitlines()
            f.write_text(lines[0] + "\n")
            self.assertIn("incomplete timing", t.gate().stderr)
            v = json.loads(lines[0])
            v["functions"] += 1
            f.write_text(json.dumps(v) + "\n" + lines[1] + "\n")
            self.assertIn("timing function count", t.gate().stderr)
            v = json.loads(lines[0])
            v["cpu_s"] += 1
            f.write_text(original + json.dumps(v) + "\n")
            self.assertIn("conflicting timing", t.gate().stderr)
            f.write_text(original + lines[0] + "\n")
            self.assertEqual(t.gate().returncode, 0)


class M1MetadataTest(unittest.TestCase):
    """The committed M1 metadata says what the gate used to hard-code."""

    def test_m1_pins_the_former_constants_and_its_committed_manifest(self):
        m1 = corpora.load("m1")  # checks the committed manifest is the pinned one
        self.assertEqual((m1["revision"], m1["qualify_run"], m1["targets"], m1["truth_files"]),
                         ("15b6f2c52c379cf9361f22edaa75886602e5e1ff", "45460924446", 285875, 960))
        self.assertEqual((m1["language"], m1["site_path"], m1["recompile"], m1["label"]), ("c", "", True, "M1"))
        # the README pins the same manifest digest and revision
        readme = (ROOT / "corpus" / "m1" / "README.md").read_text()
        self.assertIn(m1["manifest_sha256"], readme)
        self.assertIn(m1["revision"], readme)
        # every truth file of the manifest is one of the metadata's 48 builds, all present, 20 projects each
        with gzip.open(ROOT / "corpus" / "m1" / "manifest.jsonl.gz", "rt") as f:
            truth = [e for e in map(json.loads, f) if e["path"].startswith("truth/")
                     and e["path"].endswith("/targets.json")]
        self.assertEqual(len(truth), m1["truth_files"])
        builds = {(e["arch"], e["compiler"], e["config"]) for e in truth}
        self.assertEqual(builds, set(itertools.product(m1["arches"], m1["compilers"], m1["configs"])))
        self.assertEqual(len(builds), 48)
        self.assertEqual(len({e["project"] for e in truth}), m1["projects"])
        # the sweep's old defaults: M1's arch order and split
        self.assertEqual(tuple(m1["arches"]), ("x86_64", "i686", "aarch64", "armv7"))
        self.assertEqual(m1["split"], ["ComposersDesktop__CDP8"])

    def test_every_committed_corpus_loads_and_the_run_list_parses(self):
        self.assertIn("m1", corpora.available())
        for cid in corpora.available():
            corpora.load(cid)
        runs = corpora.load_run_list((ROOT / "ci" / "leaderboard_runs.json").read_text())
        self.assertTrue(set(runs) <= set(corpora.available()))
        corpora.site_paths(runs)

    def test_every_published_corpus_has_a_clone_audit_the_dedup_report_accepts(self):
        # crates/freshbench/src/clones.rs MAX_DEDUP_UNREADABLE_PCT: the report refuses
        # a deduplicated view over it, which fails the whole pages build
        for cid in set(corpora.available()) - set(corpora.retired()):
            for name in corpora.load(cid, check_manifest=False)["dedup"]:
                audit = json.loads((ROOT / "corpus" / cid / name).read_text())
                self.assertLessEqual(audit["unreadable"] * 100, audit["functions"] * 5,
                                     f"{cid}/{name}: {audit['unreadable']} of {audit['functions']} unreadable")


class MetadataAndRunListTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.m1 = Corpus(self.tmp.name, "m1", site_path="")
        self.m2 = Corpus(self.tmp.name, "m2-test", language="cpp", recompile=False)
        self.pins = self.m1.pins

    def test_metadata_is_checked(self):
        corpora.load("m2-test", self.pins)
        for change, why in (({"id": "m2-other"}, "directory's name"), ({"site_path": "elsewhere/"}, "site_path"),
                            ({"manifest_sha256": "0" * 64}, "is not the manifest"), ({"targets": True}, "targets"),
                            ({"language": "fortran"}, "unknown language"), ({"surprise": 1}, "unknown fields"),
                            ({"arches": ["sparc"]}, "unknown arch"), ({"dedup": ["missing.json"]}, "dedup")):
            with self.subTest(change=change):
                saved = dict(self.m2.meta)
                self.m2.write_meta(**change)
                with self.assertRaisesRegex(ValueError, why):
                    corpora.load("m2-test", self.pins)
                self.m2.meta = saved
                self.m2.write_meta()
        del self.m2.meta["recompile"]
        self.m2.write_meta()
        with self.assertRaisesRegex(ValueError, "no recompile"):
            corpora.load("m2-test", self.pins)
        with self.assertRaisesRegex(ValueError, "not a corpus id"):
            corpora.load("../m1", self.pins)

    def test_a_job_takes_its_inputs_from_the_qualify_run_or_the_dataset(self):
        # a C corpus says where its jobs' inputs are; another language's are always the dataset's
        self.assertEqual(corpora.inputs(corpora.load("m1", self.pins)), "qualify_run")
        self.assertEqual(corpora.inputs(corpora.load("m2-test", self.pins)), "dataset")
        self.m1.write_meta(inputs="dataset")
        self.assertEqual(corpora.inputs(corpora.load("m1", self.pins)), "dataset")
        for value in ("qualify_run", "artifacts"):
            with self.subTest(value=value):
                self.m1.write_meta(inputs=value)
                with self.assertRaisesRegex(ValueError, "the only value is 'dataset'"):
                    corpora.load("m1", self.pins)

    def test_only_the_dynamic_corpus_may_execute_and_static_gates_never_see_it(self):
        # a static corpus cannot declare it, and no other value exists
        self.m2.write_meta(execution="sandboxed")
        with self.assertRaisesRegex(ValueError, "only the dynamic corpus 'd1'"):
            corpora.load("m2-test", self.pins)
        self.m2.write_meta(execution="host")
        with self.assertRaisesRegex(ValueError, "the only value is 'sandboxed'"):
            corpora.load("m2-test", self.pins)
        del self.m2.meta["execution"]
        self.m2.write_meta()
        corpora.load("m2-test", self.pins)
        self.assertEqual(corpora.sandboxed(self.pins), [])

        # the id d1 is the dynamic corpus's: without the declaration it is refused
        d1 = Corpus(self.tmp.name, "d1")
        with self.assertRaisesRegex(ValueError, "must declare execution 'sandboxed'"):
            corpora.load("d1", self.pins)
        d1.write_meta(execution="sandboxed")
        self.assertEqual(corpora.load("d1", self.pins)["execution"], "sandboxed")
        # ... and then it is in the dynamic list and in no static one
        self.assertEqual(corpora.sandboxed(self.pins), ["d1"])
        self.assertNotIn("d1", corpora.available(self.pins))
        self.assertEqual(corpora.available(self.pins), ["m1", "m2-test"])
        corpora.check_distinct(self.pins)
        with self.assertRaisesRegex(ValueError, "unknown corpus|no corpus"):
            corpora.load_run_list(json.dumps({"d1": ["1"]}), self.pins)

    def test_the_run_list_is_one_list_per_corpus_and_a_bare_list_is_m1s(self):
        load = lambda text: corpora.load_run_list(text, self.pins)  # noqa: E731
        self.assertEqual(load("[]"), {"m1": []})
        self.assertEqual(load("[1, 2]"), {"m1": ["1", "2"]})
        self.assertEqual(load('{"m1": [1], "m2-test": ["2"]}'), {"m1": ["1"], "m2-test": ["2"]})
        for text, why in (('{"m1": [1], "m1": [2]}', "twice"), ('{"m3": [1]}', "unknown corpus"),
                          ('{"m1": [1], "m2-test": [1]}', "of one corpus"), ('{"m1": ["x"]}', "not a run ID"),
                          ('{"m1": [true]}', "not a run ID"), ('{"m1": [1, 1]}', "listed twice"),
                          ('{"m1": 1}', "not a list")):
            with self.subTest(text=text), self.assertRaisesRegex(ValueError, why):
                load(text)

    def test_two_corpora_never_share_a_build_a_manifest_or_a_subtree(self):
        corpora.check_distinct(self.pins)
        for field, value in (("qualify_run", self.m1.meta["qualify_run"]),
                             ("manifest_sha256", self.m1.meta["manifest_sha256"]),
                             ("subtree", "m1"), ("site_path", "")):
            with self.subTest(field=field):
                saved = dict(self.m2.meta)
                self.m2.write_meta(**{field: value})
                with self.assertRaisesRegex(ValueError, f"corpora m1 and m2-test share the {field}"):
                    corpora.check_distinct(self.pins)
                # the run list (pages) refuses them as well
                with self.assertRaisesRegex(ValueError, "share the"):
                    corpora.load_run_list("[]", self.pins)
                self.m2.meta = saved
                self.m2.write_meta()

    def test_an_evaluate_dispatch_is_checked_against_its_corpus(self):
        run = lambda *a: subprocess.run([sys.executable, str(ROOT / "ci" / "corpora.py"), *a],  # noqa: E731
                                        capture_output=True, text=True, cwd=ROOT)
        m1 = corpora.load("m1")
        self.assertEqual(run("check-run", "m1", m1["qualify_run"]).returncode, 0)
        bad = run("check-run", "m1", "1")
        self.assertNotEqual(bad.returncode, 0)
        self.assertIn("is not corpus m1's", bad.stderr)
        self.assertIn("no corpus m9", run("check-run", "m9", "1").stderr)
        self.assertIn("not a corpus id", run("check-run", "../x", "1").stderr)

    def test_two_corpora_never_share_a_page(self):
        self.m2.write_meta(site_path="")
        with self.assertRaisesRegex(ValueError, "both publish at /"):
            corpora.site_paths(["m1", "m2-test"], self.pins)


class ReservedIdsTest(unittest.TestCase):
    """No corpus may have the id of a top-level entry the site has of its own: a
    corpus publishes at /<id>/ and would write into the language mirror, the
    dedup view or the sample section. One test per reserved name below, made
    from the same derived set the code refuses (corpora.reserved_ids)."""

    def test_the_set_is_derived_and_holds_the_sections(self):
        reserved = corpora.reserved_ids()
        self.assertTrue({"ko", "zh", "dedup", "sample", "tracks"} <= set(reserved), reserved)
        from ci import site_i18n
        self.assertEqual({d for _, d, _, _ in site_i18n.LANGS if d}
                         | {site_i18n.DEDUP, site_i18n.SAMPLE, site_i18n.TRACKS}
                         | set(site_i18n.LANDING_FILES) | set(site_i18n.SPEED_FILES)
                         | set(site_i18n.SEARCH_FILES), set(reserved))
        # the committed corpora and an ordinary id are not among them
        for cid in corpora.available() + ["m2-cpp", "foo-dedup"]:
            corpora.directory(cid)

    def refused(self, name):
        with tempfile.TemporaryDirectory() as tmp:
            # even a fully committed corpus under that name
            c = Corpus(tmp, "m1", site_path="")
            bad = c.pins / name
            bad.mkdir()
            (bad / "corpus.json").write_text(json.dumps(dict(c.meta, id=name, site_path=f"{name}/")))
            why = corpora.reserved_ids()[name]
            for call in (lambda: corpora.directory(name), lambda: corpora.load(name, c.pins),
                         lambda: corpora.check_distinct(c.pins), lambda: corpora.load_run_list("[]", c.pins)):
                with self.assertRaisesRegex(ValueError, f"corpus id {name!r} is refused: /{name} is the site's {why}"):
                    call()


for _name in sorted(corpora.reserved_ids()):
    setattr(ReservedIdsTest, f"test_reserved_{_name.replace('.', '_').replace('-', '_')}",
            lambda self, n=_name: self.refused(n))


class GateTest(unittest.TestCase):
    """The gate reads the population of the table's corpus from its pinned
    files and refuses a table of another or of two corpora."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name)
        self.m1 = Corpus(self.base, "m1", site_path="", arches=("x86_64", "aarch64"), configs=("O0", "O2", "Os"))
        self.m2 = Corpus(self.base, "m2-test", language="cpp", recompile=False, arches=("x86_64", "aarch64"),
                         compilers=("gcc", "clang"), configs=("O0",), projects=("q",),
                         functions=("h", "i", "j"), salt="2")

    def table(self, corpus, name, **kw):
        return Table(self.base / name, corpus, **kw)

    def passes(self, run):
        self.assertEqual(run.returncode, 0, run.stderr)
        return run.stdout

    def refuses(self, run, why):
        self.assertNotEqual(run.returncode, 0, run.stdout)
        self.assertRegex(run.stderr, why)

    def test_a_second_corpus_is_gated_by_its_own_manifest(self):
        # The population check still handles a second corpus; #163 adds an
        # independent language qualification requirement before publication.
        self.refuses(self.table(self.m2, "t").gate(), "fewer than two qualified sweep tools")
        targets, *_ = load_population(self.m2.data, self.m2.dir / "manifest.jsonl.gz", self.m2.meta)
        self.assertEqual(targets, self.m2.keys)
        # its own counts, not M1's: a population that disagrees with them is refused
        for change, why in (({"targets": len(self.m2.keys) + 1}, "unexpected m2-test row count"),
                            ({"truth_files": 3}, "expected 3 m2-test truth files"),
                            ({"projects": 2}, "expected 2 m2-test projects"),
                            ({"configs": ["O0", "O2"]}, "of its 8 builds"),
                            ({"compilers": ["gcc"]}, "is not one of corpus m2-test's"),
                            ({"language": "c"}, "a cpp unit in the c corpus")):
            with self.subTest(change=change):
                saved = dict(self.m2.meta)
                self.m2.write_meta(**change)
                with self.assertRaisesRegex(ValueError, why):
                    load_population(self.m2.data, self.m2.dir / "manifest.jsonl.gz", self.m2.meta)
                self.m2.meta = saved
                self.m2.write_meta()

    def test_m1_accepts_legacy_and_new_provenance_and_refuses_as_before(self):
        # jobs from before corpora record none: they are M1's
        self.passes(self.table(self.m1, "legacy", prov_corpus=None).gate())
        out = self.passes(self.table(self.m1, "new").gate())
        self.assertIn("M1 publication gate passed", out)
        # an incomplete tool is refused as before
        t = self.table(self.m1, "short")
        rows = sorted(t.rows.glob("*_angr.jsonl"))[0]
        rows.write_text("".join(rows.read_text().splitlines(keepends=True)[1:]))
        self.refuses(t.gate(), "incomplete result sets: angr")

    def test_a_run_list_entry_whose_corpus_disagrees_with_its_rows_is_refused(self):
        # m2-test's runs listed under m1: their jobs say m2-test
        t = self.table(self.m2, "listed-as-m1")
        # (the page metadata alone would already refuse it: a run list's meta pins its qualify run)
        self.refuses(t.gate(corpus=self.m1), "does not match M1 qualification run")
        t.meta.write_text(json.dumps({"pins": {"corpus build (qualify-arch run)": "1111"}}))
        self.refuses(t.gate(corpus=self.m1), "runs of corpus m2-test listed for corpus m1")
        # even when every job claims m1 (corpus, manifest and qualify run), the rows are not M1's targets
        t = self.table(self.m2, "claims-m1", prov_corpus=("m1", self.m1.meta["manifest_sha256"]))
        for prov in t.dl.rglob("provenance.json"):
            prov.write_text(json.dumps(dict(json.loads(prov.read_text()), qualify_run="1111")))
        t.meta.write_text(json.dumps({"pins": {"corpus build (qualify-arch run)": "1111"}}))
        self.refuses(t.gate(corpus=self.m1), "unexpected target|row of language cpp")
        # a job that records no corpus was written before corpora: it is M1's, never another corpus's
        t = self.table(self.m2, "legacy-in-m2", prov_corpus=None)
        self.refuses(t.gate(), "runs of corpus m1 listed for corpus m2-test")
        with self.assertRaisesRegex(ValueError, "runs of corpus m1 listed for corpus m2-test"):
            validate_corpus_provenance([t.dl], self.m2.meta)
        # and a job that names m2-test with another corpus's manifest is refused
        t = self.table(self.m2, "other-manifest", prov_corpus=("m2-test", self.m1.meta["manifest_sha256"]))
        self.refuses(t.gate(), "corpus manifest .* is not m2-test's")

    def test_a_table_that_mixes_corpora_is_refused(self):
        t = self.table(self.m1, "mixed")
        # a third tool's job ran on m2-test
        t.job("ghidra", "102", ("m2-test", self.m2.meta["manifest_sha256"]), "p")
        sweep = t.sweeps / "sweep-abcdef012-1" / "sweep.json"
        sweep.write_text(json.dumps({"runs": ["100", "101", "102"]}))
        t.registry.write_text(json.dumps({"fission": {}, "angr": {}, "ghidra": {}}))
        self.refuses(t.gate(), "a table mixes corpora")
        with self.assertRaisesRegex(ValueError, "a table mixes corpora"):
            validate_corpus_provenance([t.dl], self.m1.meta)
        # a provenance with a manifest and no corpus is not M1's either
        prov = next(t.dl.rglob("provenance.json"))
        doc = json.loads(prov.read_text())
        doc.pop("corpus")
        prov.write_text(json.dumps(doc))
        with self.assertRaisesRegex(ValueError, "a manifest without its corpus"):
            validate_corpus_provenance([t.dl], self.m1.meta)

    def test_a_job_of_another_qualify_run_is_refused(self):
        t = self.table(self.m2, "qual")
        prov = next(t.dl.rglob("provenance.json"))
        doc = json.loads(prov.read_text())
        doc["qualify_run"] = "999"
        prov.write_text(json.dumps(doc))
        self.refuses(t.gate(), "qualify-arch run 999 is not m2-test's 1234")

    def test_partial_recompile_track_is_refused(self):
        t = self.table(self.m1, "partial-rc")
        path = next(t.rows.glob("*.jsonl"))
        rows = [json.loads(line) for line in path.read_text().splitlines()]
        rows[0].update(outcome="scored", code_sha256="output")
        path.write_text("".join(json.dumps(row) + "\n" for row in rows))
        # The workflow can omit the entire optional track; it cannot publish
        # an incomplete track once a side file exists.
        self.assertIn("recompile: not measured", self.passes(t.gate()))
        (t.rows / "partial.recompile.jsonl").write_text("")
        self.refuses(t.gate(), "missing recompile results")

    def test_a_corpus_without_recompile_refuses_side_files_and_m1_keeps_them(self):
        t = self.table(self.m2, "rc")
        (t.rows / "100_q_fission.recompile.jsonl").write_text("")
        self.refuses(t.gate(), "m2-test publishes no recompile column")
        with self.assertRaisesRegex(ValueError, "no recompile column"):
            refuse_recompile(t.rows, self.m2.meta)
        # M1 has its column: an (empty) side file is read as before
        t = self.table(self.m1, "rc1")
        (t.rows / "100_p_fission.recompile.jsonl").write_text("")
        refuse_recompile(t.rows, self.m1.meta)
        self.passes(t.gate())


class PagesTest(unittest.TestCase):
    """One ranking per corpus, at the corpus's own path."""

    OLD_NAV = [  # pages.yml's inline nav before corpora, for the M1-only site
        ("index.html", '<nav><b>All M1 rows</b> · <a href="dedup/index.html">Renamed-clone-deduplicated</a> · '
                       '<a href="summary.json">JSON</a> · <a href="speed.md">Speed</a></nav>', "sample/index.html"),
        ("dedup/index.html", '<nav><a href="../index.html">All M1 rows</a> · <b>Renamed-clone-deduplicated</b> · '
                             '<a href="summary.json">JSON</a></nav>', "../sample/index.html"),
    ]

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.base = Path(self.tmp.name)
        self.m1 = Corpus(self.base, "m1", site_path="")
        self.m1.write_meta(sample_section=True)  # as the committed M1's
        self.m2 = Corpus(self.base, "m2-test", language="cpp", recompile=False)
        self.pins = self.m1.pins
        self.runs = self.base / "runs.json"

    def plan(self, run_list, **kw):
        self.runs.write_text(run_list)
        return corpus_pages.plan(self.runs.read_text(), corpora_dir=self.pins, **kw)

    def test_the_tables_are_one_per_corpus_root_first(self):
        self.assertEqual(self.plan('{"m1": []}'), [])
        self.assertEqual(self.plan("[]"), [])
        self.assertEqual(self.plan('{"m1": [5]}'), [{"corpus": "m1", "label": "M1", "site_path": "", "runs": ["5"]}])
        got = self.plan('{"m2-test": [7], "m1": [5]}')
        self.assertEqual([(t["corpus"], t["site_path"], t["runs"]) for t in got],
                         [("m1", "", ["5"]), ("m2-test", "m2-test/", ["7"])])
        # a dispatch builds its corpus's runs beside the run list's other corpora
        got = self.plan('{"m1": [5]}', dispatch_runs="[8]", dispatch_corpus="m2-test")
        self.assertEqual([(t["corpus"], t["runs"]) for t in got], [("m1", ["5"]), ("m2-test", ["8"])])
        got = self.plan('{"m1": [5]}', dispatch_runs="[9]", dispatch_corpus="m1")
        self.assertEqual([(t["corpus"], t["runs"]) for t in got], [("m1", ["9"])])
        self.assertEqual(self.plan('{"m1": [5]}', dispatch_runs="[]", dispatch_corpus="m1"), [])
        with self.assertRaisesRegex(ValueError, "of one corpus"):
            self.plan('{"m1": [5]}', dispatch_runs="[5]", dispatch_corpus="m2-test")
        with self.assertRaisesRegex(ValueError, "no corpus"):
            self.plan("[]", dispatch_runs="[5]", dispatch_corpus="m9")

    def test_a_deploy_keeps_what_the_last_deploy_published_or_stops(self):
        m2 = dict(dispatch_runs="[8]", dispatch_corpus="m2-test")
        pairs = lambda got: [(t["corpus"], t["runs"]) for t in got]  # noqa: E731
        # no ranking was ever deployed: the dispatched corpus alone
        self.assertEqual(pairs(self.plan("[]", published={"state": "never"}, **m2)), [("m2-test", ["8"])])
        # the last deploy published M1: rebuilt from its record beside the new corpus
        record = {"state": "record", "tables": [{"corpus": "m1", "label": "M1", "site_path": "", "runs": ["5"]}]}
        self.assertEqual(pairs(self.plan("[]", published=record, **m2)), [("m1", ["5"]), ("m2-test", ["8"])])
        # what this build names wins over the record
        self.assertEqual(pairs(self.plan('{"m1": [6]}', published=record, **m2)), [("m1", ["6"]), ("m2-test", ["8"])])
        # the last deploy published m2-test, a dispatch of M1 keeps it: never dropped
        rec2 = {"state": "record", "tables": [{"corpus": "m2-test", "runs": ["8"]}, {"corpus": "m1", "runs": ["5"]}]}
        self.assertEqual(pairs(self.plan("[]", published=rec2, dispatch_runs="[9]", dispatch_corpus="m1")),
                         [("m1", ["9"]), ("m2-test", ["8"])])
        # a deploy before records published M1 alone: built, or the deploy stops
        with self.assertRaisesRegex(ValueError, "would remove it"):
            self.plan("[]", published={"state": "legacy"}, **m2)
        self.assertEqual(len(self.plan('{"m1": [5]}', published={"state": "legacy"}, **m2)), 2)
        # an unreadable record stops the deploy, unless the live corpora are declared and all built
        unknown = {"state": "unknown", "why": "expired"}
        with self.assertRaisesRegex(ValueError, "cannot be told \\(expired\\)"):
            self.plan("[]", published=unknown, **m2)
        with self.assertRaisesRegex(ValueError, "m1 is declared published but has no runs"):
            self.plan("[]", published=unknown, declared='["m1", "m2-test"]', **m2)
        self.assertEqual(len(self.plan('{"m1": [5]}', published=unknown, declared='["m1"]', **m2)), 2)
        with self.assertRaisesRegex(ValueError, "unknown corpora"):
            self.plan('{"m1": [5]}', published=unknown, declared='["m9"]', **m2)
        # a record of a corpus this checkout has not, or a state it does not know, stops it too
        with self.assertRaisesRegex(ValueError, "not a corpus here"):
            self.plan("[]", published={"state": "record", "tables": [{"corpus": "m9", "runs": ["1"]}]}, **m2)
        with self.assertRaisesRegex(ValueError, "unknown deploy history state"):
            self.plan("[]", published={"state": "live"}, **m2)
        # a preview (no deploy) takes no history
        self.assertEqual(pairs(self.plan("[]", **m2)), [("m2-test", ["8"])])

    def test_a_carried_run_is_still_of_one_corpus(self):
        # the last deploy's m2-test list names M1's run 8 (a bad record): refused, not built twice
        record = {"state": "record", "tables": [{"corpus": "m2-test", "runs": ["8"]}]}
        with self.assertRaisesRegex(ValueError, "run 8 is listed for m1 and m2-test"):
            self.plan("[]", published=record, dispatch_runs="[8]", dispatch_corpus="m1")

    def test_the_cli_reads_the_history_state_file(self):
        self.runs.write_text("[]")
        state = self.base / "published.json"
        state.write_text(json.dumps({"state": "record", "tables": [{"corpus": "m1", "runs": ["5"]}]}))
        cli = [sys.executable, str(ROOT / "ci" / "corpus_pages.py"), "plan", "--run-list", str(self.runs),
               "--dispatch-runs", "[8]", "--dispatch-corpus", "m1", "--published", str(state)]
        r = subprocess.run([*cli, "--corpora", str(self.pins)], capture_output=True, text=True, cwd=ROOT)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual([t["corpus"] for t in json.loads(r.stdout)], ["m1"])
        # the committed corpora: M1 is retired (2026-12-21), so a dispatch of its runs is refused
        r = subprocess.run(cli, capture_output=True, text=True, cwd=ROOT)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("m1 is retired since 2026-12-21", r.stderr)

    def retire(self, *ids, since="2026-12-21"):
        (self.pins / "retired.json").write_text(json.dumps(
            {c: {"since": since, "decision": "retired in a test"} for c in ids}))

    def test_a_retired_corpus_is_never_built_and_a_deploy_removes_its_ranking(self):
        pairs = lambda got: [(t["corpus"], t["runs"]) for t in got]  # noqa: E731
        m2 = dict(dispatch_runs="[8]", dispatch_corpus="m2-test")
        self.retire("m1")
        # the run list may name it without runs, never with
        self.assertEqual(self.plan('{"m1": []}'), [])
        self.assertEqual(self.plan("[]"), [])
        with self.assertRaisesRegex(ValueError, "names runs of m1, retired since 2026-12-21"):
            self.plan('{"m1": [5]}')
        with self.assertRaisesRegex(ValueError, "names runs of m1"):
            self.plan("[5]")  # a bare list is M1's
        # a dispatch of it is refused; another corpus's is built
        with self.assertRaisesRegex(ValueError, "m1 is retired since 2026-12-21"):
            self.plan("[]", dispatch_runs="[9]", dispatch_corpus="m1")
        self.assertEqual(pairs(self.plan('{"m1": []}', **m2)), [("m2-test", ["8"])])
        # the last deploy published it: this deploy does not carry it, so its ranking goes
        record = {"state": "record", "tables": [{"corpus": "m1", "runs": ["5"]}, {"corpus": "m2-test", "runs": ["7"]}]}
        self.assertEqual(pairs(self.plan("[]", published=record, **m2)), [("m2-test", ["8"])])
        self.assertEqual(pairs(self.plan('{"m2-test": [7]}', published=record)), [("m2-test", ["7"])])
        # a legacy deploy published M1 alone: no longer required
        self.assertEqual(pairs(self.plan("[]", published={"state": "legacy"}, **m2)), [("m2-test", ["8"])])
        # declared live but retired: not rebuilt; another declared corpus still must be
        unknown = {"state": "unknown", "why": "expired"}
        self.assertEqual(pairs(self.plan("[]", published=unknown, declared='["m1", "m2-test"]', **m2)),
                         [("m2-test", ["8"])])
        self.retire("m2-test")
        with self.assertRaisesRegex(ValueError, "m2-test is retired"):
            self.plan("[]", **m2)
        # nothing left to build: nothing is built (no deploy is planned)
        self.assertEqual(self.plan("[]", published=record), [])

    def test_the_retired_list_is_checked(self):
        for doc, why in (({"m9": {"since": "2026-12-21", "decision": "x"}}, "not a static corpus"),
                         ({"m1": {"since": "2026-12-21"}}, "exactly `since` and `decision`"),
                         ({"m1": {"since": "21.12.2026", "decision": "x"}}, "not a YYYY-MM-DD date"),
                         ({"m1": {"since": "2026-12-21", "decision": " "}}, "names no decision"),
                         (["m1"], "not an object")):
            with self.subTest(doc=doc):
                (self.pins / "retired.json").write_text(json.dumps(doc))
                with self.assertRaisesRegex(ValueError, why):
                    corpora.retired(self.pins)
        (self.pins / "retired.json").write_text('{"m1": {"since": "2026-12-21", "decision": "x"}, "m1": {}}')
        with self.assertRaisesRegex(ValueError, "twice"):
            corpora.retired(self.pins)
        (self.pins / "retired.json").unlink()
        self.assertEqual(corpora.retired(self.pins), {})
        # a retired corpus stays a corpus: loaded, listed and distinct as before
        self.retire("m1")
        self.assertIn("m1", corpora.available(self.pins))
        corpora.load("m1", self.pins)
        corpora.check_distinct(self.pins)

    def test_m1_is_retired_and_keeps_its_pinned_files(self):
        # owner decision 2026-12-21; corpus/m1/ is not edited, so its manifest still verifies
        self.assertEqual(corpora.retired()["m1"]["since"], "2026-12-21")
        corpora.load("m1")
        run = lambda *a: subprocess.run([sys.executable, str(ROOT / "ci" / "corpora.py"), *a],  # noqa: E731
                                        capture_output=True, text=True, cwd=ROOT)
        self.assertEqual(run("retired", "m1").stdout, "true\n")
        self.assertIn("no corpus m9", run("retired", "m9").stderr)

    def fake_freshbench(self):
        """A stand-in for `freshbench`: records its arguments, writes a page
        with the nav marker and a summary of the rows of its --corpus."""
        fb = self.base / "fb"
        fb.write_text(f"""#!{sys.executable}
import json, sys
from pathlib import Path
a = sys.argv[1:]
with open({str(self.base / 'calls')!r}, "a") as f:
    f.write(json.dumps(a) + "\\n")
if a[0] == "speed":
    print("speed of " + a[1])
    sys.exit(0)
out = Path(a[a.index("--out") + 1]); out.mkdir(parents=True, exist_ok=True)
root = Path(a[a.index("--site-root") + 1]) if "--site-root" in a else out
corpus = Path(a[a.index("--corpus") + 1])
rows = sum(len(f["name"] and [1]) for t in corpus.rglob("targets.json")
           for b in json.loads(t.read_text())["binaries"].values() for f in b["functions"])
# like `freshbench report`: English at --out, Korean and Chinese mirrored under the site root
for lang in ("", "ko", "zh"):
    page = root / lang / out.relative_to(root) / "index.html"
    page.parent.mkdir(parents=True, exist_ok=True)
    page.write_text("<h1>" + lang + str(corpus) + "</h1><!-- publication-nav --><!-- tool-status -->"
                    "<!-- ranking --><div class=rank></div><!-- /ranking -->")
(out / "summary.json").write_text(json.dumps({{"summary": {{"rows": rows, "tools": ["a", "b"], "distance": [1, 2]}}}}))
""")
        fb.chmod(0o755)
        return fb

    def test_each_corpus_is_reported_at_its_own_path_with_a_switcher(self):
        tables = self.plan('{"m1": [5], "m2-test": [7]}')
        work = self.base / "work"
        for c in (self.m1, self.m2):  # what ci/collect_runs.sh leaves
            (work / c.id / "corpus-data").mkdir(parents=True)
            (work / c.id / "corpus-data" / c.id).symlink_to(c.data)
        audit = {"corpus": self.m2.id, "language": "cpp", "manifest_sha256": self.m2.meta["manifest_sha256"],
                 "sample_rows": 4, "minimum_percent": 50, "tools": {
                     t: {"verdict": "meets_threshold", "with_valid_line_mappings": 4, "rows": 4,
                         "qualification_run": "123"} for t in ("a", "b")}}
        (work / self.m2.id / "language-qualification.json").write_text(json.dumps(audit))
        site = self.base / "site"
        (site / "sample").mkdir(parents=True)
        (site / "sample" / "index.html").write_text("sample")
        corpus_pages.report(site, tables, str(self.fake_freshbench()), work, ["--now", "2026-12-04"],
                            corpora_dir=self.pins)
        calls = [json.loads(l) for l in (self.base / "calls").read_text().splitlines()]
        reports = [c for c in calls if c[0] == "report"]
        self.assertEqual(len(reports), 4)
        for c, out in ((self.m1, site), (self.m2, site / "m2-test")):
            mine = [r for r in reports if r[1] == str(work / c.id / "site-src")]
            self.assertEqual([r[r.index("--out") + 1] for r in mine], [str(out), str(out / "dedup")])
            for r in mine:
                # every report under the one site root: its translations are at ko/<path>, zh/<path>
                self.assertEqual(r[r.index("--site-root") + 1], str(site))
                self.assertEqual(r[r.index("--corpus") + 1], str(work / c.id / "corpus-data" / c.id))
                self.assertEqual(r[r.index("--meta") + 1], str(work / c.id / "meta.json"))
                self.assertEqual("--no-recompile" in r, c is self.m2)
            dedup = mine[1][mine[1].index("--dedup") + 1:]
            self.assertEqual(dedup, [str(c.dir / d) for d in c.meta["dedup"]])
            self.assertEqual((out / "speed.md").read_text(), f"speed of {work / c.id / 'dl'}\n")
        # nothing of one corpus on the other's page
        data = {c.id: str(work / c.id / "corpus-data" / c.id) for c in (self.m1, self.m2)}
        self.assertIn(data["m1"], (site / "index.html").read_text())
        self.assertNotIn(data["m2-test"], (site / "index.html").read_text())
        self.assertIn(data["m2-test"], (site / "m2-test" / "index.html").read_text())
        self.assertNotIn(data["m1"], (site / "m2-test" / "index.html").read_text())
        publication_nav.inject(site, tables=tables, corpora_dir=self.pins)
        root = (site / "index.html").read_text()
        self.assertIn('<nav class="section-nav" aria-label="Corpus"><b>M1</b> · '
                      '<a href="m2-test/index.html">m2-test</a></nav>'
                      '<nav class="section-nav" aria-label="Population"><b>All M1 rows</b>', root)
        self.assertIn('<a href="sample/index.html">Sample set</a>', root)
        other = (site / "m2-test" / "dedup" / "index.html").read_text()
        self.assertIn('<a href="../../dedup/index.html">M1</a> · <b>m2-test</b>', other)
        self.assertIn('<a href="../index.html">All m2-test rows</a>', other)
        self.assertIn('<a href="summary.json">JSON</a>', other)
        # the sample section is M1's: not linked from another corpus's pages
        self.assertNotIn("Sample set", other)
        # every language: the switcher's label is translated, the corpus labels are not,
        # and the shared data is the English page's
        ko = (site / "ko" / "m2-test" / "index.html").read_text()
        self.assertIn('<nav class="section-nav" aria-label="코퍼스"><a href="../index.html">M1</a> · '
                      '<b>m2-test</b></nav>', ko)
        self.assertIn("<b>m2-test 전체 행</b>", ko)
        self.assertIn('<a href="../../m2-test/summary.json">JSON</a>', ko)
        zh = (site / "zh" / "dedup" / "index.html").read_text()
        self.assertIn('<nav class="section-nav" aria-label="语料库"><b>M1</b> · '
                      '<a href="../m2-test/dedup/index.html">m2-test</a></nav>', zh)
        self.assertIn('<a href="../index.html">M1 全部行</a>', zh)
        pages = sorted(site.rglob("index.html"))
        self.assertEqual(len([p for p in pages if "sample" not in p.parts]), 12)  # 2 corpora x 2 views x 3 languages
        self.assertIn("도구 자격 검증", ko)
        self.assertNotIn("tool-qualification", root)
        self.assertIn("Tool qualification (not a ranking)", other)
        # the qualification sits in the run tab, not above the tabs; its rate is drawn, and the
        # failure counts are the report's own outcome chart's, not a second table of JSON
        self.assertIn('<!-- tool-status --><h2 id="tool-qualification">', other)
        self.assertIn('<span class=meter><i style="width:100.00%"></i></span> 4/4', other)
        self.assertNotIn("Full-run failures", other)
        # every relative link of every page resolves
        for page in pages:
            for href in __import__("re").findall(r'href="([^"]+\.(?:html|json|md))"', page.read_text()):
                if href.endswith(".md"):
                    continue  # speed.md exists once per corpus, written by `report` (checked above)
                self.assertTrue((page.parent / href).resolve().is_file(), f"{page}: {href}")

    def test_a_build_with_no_table_at_the_root_still_has_the_landing_page(self):
        # M1 is retired, so a later M2-only build owns no root page. A Pages deploy replaces the
        # whole site, so the build itself writes the landing page (and its retirement notice)
        # in every language, or /, /ko/ and /zh/ would vanish.
        tables = self.plan('{"m2-test": [7]}')
        work = self.base / "work"
        (work / "m2-test" / "corpus-data").mkdir(parents=True)
        (work / "m2-test" / "corpus-data" / "m2-test").symlink_to(self.m2.data)
        audit = {"corpus": self.m2.id, "language": "cpp", "manifest_sha256": self.m2.meta["manifest_sha256"],
                 "sample_rows": 4, "minimum_percent": 50, "tools": {
                     t: {"verdict": "meets_threshold", "with_valid_line_mappings": 4, "rows": 4,
                         "qualification_run": "123"} for t in ("a", "b")}}
        (work / "m2-test" / "language-qualification.json").write_text(json.dumps(audit))
        site = self.base / "site"
        corpus_pages.report(site, tables, str(self.fake_freshbench()), work, [], corpora_dir=self.pins)
        for page in ("index.html", "ko/index.html", "zh/index.html"):
            self.assertTrue((site / page).is_file(), page)
        self.assertIn("m2-test", str(sorted(p.relative_to(site) for p in site.rglob("index.html"))))
        # a build with a table at the root keeps that table's page there (tested above): the
        # landing page is written only when nothing owns the root

    def test_a_ranking_short_of_its_corpus_is_refused(self):
        tables = self.plan('{"m2-test": [7]}')
        work = self.base / "work"
        (work / "m2-test" / "corpus-data").mkdir(parents=True)
        (work / "m2-test" / "corpus-data" / "m2-test").symlink_to(self.m2.data)
        self.m2.write_meta(targets=self.m2.meta["targets"] + 1)
        with self.assertRaisesRegex(ValueError, "rows, corpus m2-test has"):
            corpus_pages.report(self.base / "site", tables, str(self.fake_freshbench()), work, [],
                                corpora_dir=self.pins)

    def test_a_corpus_id_ending_in_dedup_gets_the_view_of_its_page_not_of_its_name(self):
        foo = Corpus(self.base, "foo-dedup", salt="f")
        foo.write_meta(qualify_run="4321")
        tables = self.plan('{"m1": [5], "foo-dedup": [6]}')
        site = self.base / "site-foo"
        for lang in ("", "ko/", "zh/"):
            for path in ("", "dedup/", "foo-dedup/", "foo-dedup/dedup/"):
                page = site / f"{lang}{path}index.html"
                page.parent.mkdir(parents=True, exist_ok=True)
                page.write_text("<!-- publication-nav -->")
        publication_nav.inject(site, tables=tables, corpora_dir=self.pins)
        table = __import__("ci.site_i18n", fromlist=["load"]).load()
        for code, lang in (("en", ""), ("ko", "ko/"), ("zh", "zh/")):
            all_rows = table[code]["all_rows"].replace("{0}", "foo-dedup")
            dedup = table[code]["deduplicated"]
            main = (site / f"{lang}foo-dedup/index.html").read_text()
            view = (site / f"{lang}foo-dedup/dedup/index.html").read_text()
            # the all-rows page: its own view in bold, a link to its dedup view
            self.assertIn(f"<b>{all_rows}</b> · <a href=\"dedup/index.html\">{dedup}</a>", main, code)
            # the dedup page: a link back to all rows, its own view in bold
            self.assertIn(f"<a href=\"../index.html\">{all_rows}</a> · <b>{dedup}</b>", view, code)

    def test_the_re_tool_tracks_tab_links_only_a_corpus_to_its_own_tracks(self):
        foo = Corpus(self.base, "foo", salt="t")
        foo.write_meta(qualify_run="4322")
        tables = self.plan('{"m1": [5], "foo": [6]}')
        for with_foo in (False, True):
            with self.subTest(with_foo=with_foo):
                site = self.base / f"site-tracks-{with_foo}"
                for lang in ("", "ko/", "zh/"):
                    for path in ("", "dedup/", "foo/", "foo/dedup/"):
                        page = site / f"{lang}{path}index.html"
                        page.parent.mkdir(parents=True, exist_ok=True)
                        page.write_text("<!-- publication-nav -->")
                    # `report --tracks` on M1 (site path ""): /tracks/, a reserved root name
                    for path in ("tracks/",) + (("foo/tracks/",) if with_foo else ()):
                        (site / f"{lang}{path}").mkdir(parents=True)
                        (site / f"{lang}{path}index.html").write_text("t")
                publication_nav.inject(site, tables=tables, corpora_dir=self.pins)
                for lang in ("", "ko/", "zh/"):
                    self.assertIn('<a href="tracks/index.html">', (site / f"{lang}index.html").read_text())
                    self.assertIn('<a href="../tracks/index.html">', (site / f"{lang}dedup/index.html").read_text())
                    foo_main = (site / f"{lang}foo/index.html").read_text()
                    foo_view = (site / f"{lang}foo/dedup/index.html").read_text()
                    if with_foo:
                        # its own tracks, never M1's
                        self.assertIn('<a href="../foo/tracks/index.html">', foo_main)
                        self.assertIn('<a href="../../foo/tracks/index.html">', foo_view)
                        self.assertNotIn('href="../tracks/', foo_main)
                    else:
                        self.assertNotIn("tracks", foo_main + foo_view, lang)

    def test_an_m1_only_site_gets_exactly_the_nav_it_had_in_every_language(self):
        tables = self.plan('{"m1": [5]}')
        for sample in (True, False):
            with self.subTest(sample=sample):
                sites = []
                for name in ("tables", "default"):
                    site = self.base / f"site-{sample}-{name}"
                    for lang in ("", "ko/", "zh/"):
                        for view in ("", "dedup/"):
                            page = site / f"{lang}{view}index.html"
                            page.parent.mkdir(parents=True, exist_ok=True)
                            page.write_text("a<!-- publication-nav -->b")
                    if sample:
                        (site / "sample").mkdir()
                        (site / "sample" / "index.html").write_text("s")
                    sites.append(site)
                # the tables of an M1-only build, and the call without tables (the committed m1)
                publication_nav.inject(sites[0], tables=tables, corpora_dir=self.pins)
                publication_nav.inject(sites[1])
                for page in sorted(sites[0].rglob("index.html")):
                    rel = page.relative_to(sites[0])
                    self.assertEqual(page.read_text(), (sites[1] / rel).read_text(), rel)
                    self.assertNotIn("aria-label=\"Corpus\"", page.read_text())
                for page, nav, href in self.OLD_NAV:
                    if sample:
                        nav = nav.replace("</nav>", f' · <a href="{href}">Sample set</a></nav>')
                    want = "a" + nav.replace("<nav>", '<nav class="section-nav" aria-label="Population">') + "b"
                    self.assertEqual((sites[0] / page).read_text(), want)
                # the translations as #118 wrote them
                ko = (sites[0] / "ko" / "index.html").read_text()
                self.assertIn('aria-label="모집단"><b>M1 전체 행</b>', ko)
                self.assertIn('<a href="../summary.json">JSON</a>', ko)
                self.assertIn("M1 全部行", (sites[0] / "zh" / "dedup" / "index.html").read_text())


class SweepPlanTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.m2 = Corpus(self.tmp.name, "m2-test", language="cpp", arches=("x86_64", "aarch64"),
                         compilers=("gcc", "clang"), projects=("big", "small"))
        self.m2.write_meta(split=["big"])
        self.registry = Path(self.tmp.name) / "tools.json"
        self.registry.write_text(json.dumps({"fission": {}, "angr": {}}))

    def run_plan(self, *args):
        r = subprocess.run([sys.executable, str(SWEEP_PLAN), "--corpora", str(self.m2.pins),
                            "--registry", str(self.registry), *args], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        return json.loads(r.stdout)

    def test_a_corpus_sweep_has_its_arches_builds_and_split(self):
        # Test generic matrix construction independently of the new public
        # sweep qualification gate (fixture has no real qualification).
        reg = json.loads(self.registry.read_text())
        pop = population(self.m2.dir / "manifest.jsonl.gz")
        slices = plan(pop, reg, self.m2.meta["split"], arches=tuple(self.m2.meta["arches"]))
        self.assertEqual(sorted({s["arch"] for s in slices}), ["aarch64", "x86_64"])
        big = [s for s in slices if s["projects"] == ["big"]]
        self.assertEqual(len(big), 4)  # 2 arches x 2 tracks
        self.assertEqual(sorted(big[0]["builds"]), ["clang-O0", "clang-O2", "gcc-O0", "gcc-O2"])
        aarch = [s for s in big if s["arch"] == "aarch64"][0]
        self.assertEqual(sorted(aarch["builds"]), ["aarch64-clang-O0", "aarch64-clang-O2",
                                                   "aarch64-gcc-O0", "aarch64-gcc-O2"])
        self.assertTrue(all(s["projects"] in (["big"], ["small"]) for s in slices))
        # an explicit split still wins
        self.assertTrue(all(s["builds"] == [""] for s in plan(
            pop, reg, [], arches=tuple(self.m2.meta["arches"]))))
        denied = subprocess.run([sys.executable, str(SWEEP_PLAN), "--corpora", str(self.m2.pins),
                                 "--registry", str(self.registry), "--corpus", "m2-test"],
                                capture_output=True, text=True)
        self.assertNotEqual(denied.returncode, 0)
        self.assertIn("fewer than two qualified sweep tools", denied.stderr)

    def test_arches_outside_the_corpus_are_refused(self):
        pop = population(self.m2.dir / "manifest.jsonl.gz")
        with self.assertRaisesRegex(ValueError, "does not have: \\['x86_64'\\]"):
            plan(pop, {"a": {}}, [], arches=("aarch64",))
        with self.assertRaisesRegex(ValueError, "no targets for armv7"):
            plan(pop, {"a": {}}, [], arches=("x86_64", "aarch64", "armv7"))

    def test_m1_is_the_default_and_the_same_plan_as_naming_it(self):
        reg = ["--registry", str(ROOT / "ci" / "tools.json")]
        default = subprocess.run([sys.executable, str(SWEEP_PLAN), *reg], capture_output=True, text=True, cwd=ROOT)
        named = subprocess.run([sys.executable, str(SWEEP_PLAN), *reg, "--corpus", "m1"], capture_output=True,
                               text=True, cwd=ROOT)
        self.assertEqual(default.returncode, 0, default.stderr)
        self.assertEqual(default.stdout, named.stdout)
        slices = json.loads(default.stdout)
        self.assertEqual([s["arch"] for s in slices][0], "x86_64")
        self.assertEqual({s["arch"] for s in slices}, {"x86_64", "i686", "aarch64", "armv7"})
        self.assertIn(["ComposersDesktop__CDP8"], [s["projects"] for s in slices])


class WorkflowWiringTest(unittest.TestCase):
    """The workflows pass the corpus along; none names M1's population."""

    def read(self, name):
        return (ROOT / ".github" / "workflows" / name).read_text()

    def test_no_workflow_or_ci_script_hard_codes_m1s_population(self):
        for p in [*(ROOT / ".github" / "workflows").glob("*.yml"), ROOT / "ci" / "collect_runs.sh",
                  GATE, SWEEP_PLAN]:
            text = p.read_text()
            for literal in ("285875", "45460924446", "15b6f2c52c379cf9361f22edaa75886602e5e1ff", "corpus-data/m1"):
                self.assertNotIn(literal, text, f"{p.name} names {literal}")

    def test_the_corpus_flows_from_sweep_to_evaluate_to_provenance_and_to_pages(self):
        sweep = self.read("sweep.yml")
        self.assertIn('python ci/sweep_plan.py --corpus "$CORPUS"', sweep)
        self.assertIn('-f corpus="$CORPUS"', sweep)
        self.assertIn("corpus: $corpus", sweep)  # recorded in the sweep's manifest
        self.assertIn('qual=$(python ci/corpora.py field "$CORPUS" qualify_run)', sweep)
        self.assertIn("no other sweep is running", sweep)
        evaluate = self.read("evaluate.yml")
        self.assertIn('--corpus-id "$CORPUS" --corpus-manifest-sha256', evaluate)
        # a bad corpus or another corpus's qualify run fails in the first step, not hours later
        build = evaluate[evaluate.index("\n  build:"):evaluate.index("\n  run:\n")]
        check = build.index('python3 ci/corpora.py check-run "$CORPUS" "$QUALIFY_RUN"')
        self.assertLess(check, build.index("cargo build"))
        self.assertLess(build.index("actions/checkout"), check)
        collect = self.read("sweep-collect.yml")
        self.assertIn('ci/collect_runs.sh "$RUNS" target/release/freshbench "$CORPUS"', collect)
        self.assertIn('-f corpus="$CORPUS"', collect)
        pages = self.read("pages.yml")
        self.assertIn("ci/corpus_pages.py plan", pages)
        # what is published comes from the last deploy's record, never from the live site
        self.assertIn("--published published.json", pages)
        self.assertIn("name: pages-tables, path: tables.json", pages)
        plan_job = pages[pages.index("  plan:"):pages.index("  bootstrap:")]
        self.assertNotIn("summary.json", plan_job)
        self.assertNotIn("html_url", plan_job)
        self.assertNotIn("--live", pages)
        self.assertIn('"$GITHUB_WORKSPACE/target/release/freshbench" "$id"', pages)

    def test_sweep_collect_never_dispatches_pages_for_a_retired_corpus(self):
        # owner decision 2026-12-21: M1 is retired; a sweep of it is gated, never published
        collect = self.read("sweep-collect.yml")
        self.assertIn('retired=$(python ci/corpora.py retired "$corpus")', collect)
        self.assertIn('RETIRED: "${{ steps.find.outputs.retired }}"', collect)
        publish = collect[collect.index("name: publish the ranking, or report the refusal"):]
        guard = publish.index('if [ "$RC" = 0 ] && [ "$RETIRED" != false ]; then')
        dispatch = publish.index("gh workflow run pages.yml")
        # checked first and fail-closed: anything but `false` publishes nothing
        self.assertLess(guard, dispatch)
        branch = publish[guard:publish.index('elif [ "$RC" = 0 ]; then')]
        self.assertNotIn("gh workflow run", branch)
        self.assertIn("not published (corpus retired)", branch)


if __name__ == "__main__":
    unittest.main()
