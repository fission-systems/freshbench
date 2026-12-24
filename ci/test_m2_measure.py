"""The large-repository budget measurement of the six M2 rules (build/m2_measure.py,
.github/workflows/measure-m2-budgets.yml; docs/rfc-m2-corpus.md M2-D23).

* Targets are mechanical: the N largest candidates (`size_kb` of the committed open snapshot) inside
  each band's pinned prefix, ties by the selection hash; never a hand-picked repository.
* The measurement runs each language's own driver (`screen`, `build`) in-process with timers around
  its steps and the rule's budgets raised to a hosted job's limit, and never plans, decides or writes
  a qualification record.
* A language whose build image is not pinned by digest in ci/pins.env is refused.
* The summary: the maximum per step, the implied budget (1.5 x, rounded up to 300 s) and whether
  the job fits a hosted job's 6 hours; a cut step is a lower bound, a missing job is reported.
* The workflow: the shared `qualify-m2` lock and the qualify-m2-* plan guard, no qualification
  artifact, pinned actions, least privilege, every job inside 6 hours.

Offline: local repositories over file:// and the stub image and freshbench of ci/test_m2_qualify.py.
"""
import copy
import hashlib
import importlib.util
import json
import os
import re
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "build"))
import m2_measure as mm  # noqa: E402

mq = mm.mq
WORKFLOW = ROOT / ".github" / "workflows" / "measure-m2-budgets.yml"
LANGS = ("c", "cpp-r2", "go", "rust", "zig", "swift")


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


tq = load(ROOT / "ci" / "test_m2_qualify.py", "measure_test_m2_qualify")  # repositories, stub image
te = load(ROOT / "ci" / "test_enumerate_created.py", "measure_test_enumerate_created")  # search stub
tqo = load(ROOT / "ci" / "test_m2_qualify_open.py", "measure_test_m2_qualify_open")  # the open test rule
en = mm.mq.enumerate_created()

DIGEST = "@sha256:" + "a" * 64
PINS = {"BUILD_IMAGE_LANG": "ghcr.io/fission-systems/freshbench-build-lang" + DIGEST,
        "BUILD_IMAGE_CPP_R2": "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "c" * 64,
        "BUILD_IMAGE_M2C": "ghcr.io/fission-systems/freshbench-build-c" + DIGEST,
        "BUILD_IMAGE_GO": "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "e" * 64,
        "BUILD_IMAGE_RUST": "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "f" * 64,
        "BUILD_IMAGE_ZIG": "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "b" * 64,
        "BUILD_IMAGE_SWIFT_X86_64": "ghcr.io/fission-systems/freshbench-build-swift@sha256:" + "c" * 64,
        "BUILD_IMAGE_SWIFT_AARCH64": "ghcr.io/fission-systems/freshbench-build-swift@sha256:" + "d" * 64}


def row(i, band, band_index, size, commit="c" * 40, h=None):
    return {"index": i, "full_name": f"o/r{i}", "hash": h or f"{i:064x}", "band": band, "band_index": band_index,
            "size_kb": size, "commit": commit, "stars": 100, "license": "MIT", "created_at": "2020-01-01T00:00:00Z"}


# ---- targets ----------------------------------------------------------------------------------------

class TargetTest(unittest.TestCase):
    def test_the_largest_inside_the_prefix_ties_by_hash(self):
        rows = [row(0, "a", 0, 10), row(1, "a", 1, 50, h="f" * 64), row(2, "b", 0, 50, h="1" * 64),
                row(3, "a", 2, 999),  # outside a's prefix (2): never a target, however large
                row(4, "b", 1, 70, commit=None),  # pinned without a head: nothing to fetch
                row(5, "b", 2, 20), row(6, "c", 0, 30)]
        del rows[3]["commit"]
        cands = {"repos": rows, "prefix": {"a": 2, "b": 3, "c": 1}}
        got = mm.largest(cands, 3)
        self.assertEqual([t["index"] for t in got], [2, 1, 6])  # 50 (hash 1...) before 50 (hash f...)
        self.assertEqual([t["rank"] for t in got], [1, 2, 3])
        self.assertEqual(set(got[0]), {"rank", "index", "repo", "hash", "commit", "size_kb", "band",
                                       "band_index", "stars", "license"})
        self.assertEqual([t["index"] for t in mm.largest(cands, 10)], [2, 1, 6, 5, 0])
        with self.assertRaises(SystemExit):
            mm.largest({"repos": rows}, 3)  # a snapshot without a pinned prefix is not an open rule's

    def test_the_selection_order_is_the_first_qualification_windows(self):
        for lang in LANGS:
            rule, cands = mm.rule_and_candidates(lang)
            want = mq.window(cands, {}, 12, mq.decide_bands(rule, cands, {}))
            got = mm.targets(lang, 12, order="selection")
            self.assertEqual([t["index"] for t in got], want, lang)
            self.assertEqual([t["rank"] for t in got], list(range(1, 13)))
            # the bands in turn, each in hash order from its start
            names = [b["name"] for b in rule["popularity_strata"]["bands"]]
            self.assertEqual([t["band"] for t in got[:len(names)]], names)
            self.assertEqual({t["band_index"] for t in got[:len(names)]}, {0})

    def test_a_plan_says_which_order_it_took(self):
        p = mm.plan("c", 2, PINS, tries=6, order="selection")
        self.assertEqual(p["order"], "selection")
        self.assertEqual([t["index"] for t in p["languages"]["c"]["targets"]],
                         [t["index"] for t in mm.targets("c", 6, order="selection")])
        self.assertIn("qualification window", p["selection"])
        self.assertNotIn("largest", p["selection"])
        self.assertIn("never lower a budget", mm.plan_markdown(p))
        size = mm.plan("c", 2, PINS, tries=6)
        self.assertEqual(size["order"], "size")
        self.assertNotIn("never lower a budget", mm.plan_markdown(size))
        with self.assertRaisesRegex(SystemExit, "order"):
            mm.plan("c", 2, PINS, tries=6, order="stars")

    def test_every_language_takes_its_targets_from_its_committed_snapshot(self):
        for lang in LANGS:
            rule, cands = mm.rule_and_candidates(lang)
            self.assertEqual(rule["corpus"], mm.LANGUAGES[lang]["corpus"], lang)
            got = mm.targets(lang, 3)
            inside = [r for r in cands["repos"] if r.get("commit") and r["band_index"] < cands["prefix"][r["band"]]]
            want = sorted(inside, key=lambda r: (-r["size_kb"], r["hash"]))[:3]
            self.assertEqual([t["index"] for t in got], [r["index"] for r in want], lang)
            for t in got:  # each a candidate the driver itself accepts (mq.candidate: inside the prefix)
                self.assertEqual(mq.candidate(cands, t["index"])["full_name"], t["repo"])


# ---- image pins ---------------------------------------------------------------------------------------

class PinTest(unittest.TestCase):
    def test_pins_are_read_as_the_workflows_source_them(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "pins.env"
            p.write_text("# a comment\nBUILD_IMAGE_LANG=" + PINS["BUILD_IMAGE_LANG"] + "\n\nOTHER=x=y\n")
            self.assertEqual(mm.read_pins(p), {"BUILD_IMAGE_LANG": PINS["BUILD_IMAGE_LANG"], "OTHER": "x=y"})
        self.assertIn("BUILD_IMAGE_LANG", mm.read_pins(ROOT / "ci" / "pins.env"))

    def test_each_language_uses_its_qualify_workflows_image(self):
        for lang in LANGS:
            imgs, why = mm.images(lang, PINS)
            self.assertIsNone(why, lang)
            rule = mm.rule_and_candidates(lang)[0]
            self.assertEqual(sorted(imgs), sorted(rule["arches"]), lang)
            wf = (ROOT / ".github" / "workflows" / f"qualify-m2-{mm.LANGUAGES[lang]['workflow']}.yml").read_text()
            for var in set(mm.LANGUAGES[lang]["image"].values()):
                if var == "BUILD_IMAGE_GO" and var not in mm.read_pins(ROOT / "ci" / "pins.env"):
                    # Before #292 lands, qualify-m2-go.yml still reads BUILD_IMAGE_LANG and the
                    # pin does not exist, so `plan` refuses Go. Once #292 adds the pin, the
                    # strict check below applies to Go as well.
                    self.assertIn("BUILD_IMAGE_LANG", wf)
                    continue
                if lang == "cpp-r2":  # qualify-m2-cpp.yml is still r1's; r2's rule names its image
                    self.assertIn(var, rule["image"])
                    continue
                self.assertIn(var, wf, lang)  # the very variable its qualify workflow reads
        self.assertEqual(mm.images("swift", PINS)[0], {"x86_64": PINS["BUILD_IMAGE_SWIFT_X86_64"],
                                                       "aarch64": PINS["BUILD_IMAGE_SWIFT_AARCH64"]})
        # c_relocations (M2-D28) needs a wrapper the image behind BUILD_IMAGE_LANG does not have
        self.assertEqual(set(mm.images("cpp-r2", PINS)[0].values()), {PINS["BUILD_IMAGE_CPP_R2"]})
        # Rust has its own too: BUILD_IMAGE_LANG stays what m2-cpp r1 was qualified with (M2-D29)
        self.assertEqual(set(mm.images("rust", PINS)[0].values()), {PINS["BUILD_IMAGE_RUST"]})
        # Go has its own pin: the image behind BUILD_IMAGE_LANG builds Go for amd64 only (#292)
        self.assertEqual(set(mm.images("go", PINS)[0].values()), {PINS["BUILD_IMAGE_GO"]})

    def test_a_missing_or_unpinned_image_refuses_the_language(self):
        for lang, var in (("c", "BUILD_IMAGE_M2C"), ("zig", "BUILD_IMAGE_ZIG"), ("swift", "BUILD_IMAGE_SWIFT_AARCH64")):
            pins = {k: v for k, v in PINS.items() if k != var}
            imgs, why = mm.images(lang, pins)
            self.assertIsNone(imgs)
            self.assertIn(var, why)
        pins = {**PINS, "BUILD_IMAGE_M2C": "ghcr.io/fission-systems/freshbench-build-c:latest"}
        self.assertIn("not pinned by digest", mm.images("c", pins)[1])
        pins = {**PINS, "BUILD_IMAGE_M2C": "ghcr.io/someone/else" + DIGEST}  # another repository
        self.assertIsNotNone(mm.images("c", pins)[1])

    def test_plan_refuses_one_language_and_reports_it_under_all(self):
        pins = {k: v for k, v in PINS.items() if k != "BUILD_IMAGE_ZIG"}
        with self.assertRaises(SystemExit) as e:
            mm.plan("zig", 3, pins)
        self.assertIn("BUILD_IMAGE_ZIG", str(e.exception))
        p = mm.plan("all", 3, pins)
        self.assertEqual(sorted(p["refused"]), ["zig"])
        self.assertEqual(sorted(p["languages"]), sorted(set(LANGS) - {"zig"}))
        self.assertEqual(len(p["screens"]), 3 * 5)
        self.assertTrue(p["freshbench"])
        s = p["screens"][0]
        self.assertEqual(set(s), {"lang", "index", "rank", "repo", "size_kb", "screen_image"})
        go = [s for s in p["screens"] if s["lang"] == "go"]
        self.assertTrue(all(s["screen_image"] == PINS["BUILD_IMAGE_GO"] for s in go))  # go mod vendor
        self.assertTrue(all(s["screen_image"] == "" for s in p["screens"] if s["lang"] == "cpp-r2"))
        self.assertFalse(mm.plan("swift", 3, PINS)["freshbench"])  # swift and zig count in the image
        with self.assertRaises(SystemExit):
            mm.plan("fortran", 3, PINS)
        for bad in (0, 65):
            with self.assertRaises(SystemExit):
                mm.plan("go", bad, PINS)

    def test_plan_screens_the_tries_largest_and_builds_top_of_them(self):
        p = mm.plan("go", 3, PINS, tries=10)
        self.assertEqual((p["top"], p["tries"]), (3, 10))
        self.assertEqual([s["index"] for s in p["screens"]], [t["index"] for t in mm.targets("go", 10)])
        self.assertIn("first 3", p["selection"])
        self.assertIn("10 candidate(s)", p["selection"])
        self.assertEqual(mm.plan("go", 3, PINS)["tries"], 3)  # no tries given: only the top are screened
        for bad in (2, 0, 201, "10"):  # fewer than top, or more than a run may screen per language
            with self.assertRaises(SystemExit):
                mm.plan("go", 3, PINS, tries=bad)

    def test_plan_prints_the_selection_rule_and_each_target(self):
        text = mm.plan_markdown(mm.plan("go", 2, PINS))
        self.assertIn("size_kb", text)
        self.assertIn("pinned prefix", text)
        self.assertIn("selection/m2-go/rule.json", text)
        self.assertIn(hashlib.sha256((ROOT / "selection" / "m2-go" / "rule.json").read_bytes()).hexdigest(), text)
        for t in mm.targets("go", 2):
            self.assertIn(t["repo"], text)


# ---- telemetry ------------------------------------------------------------------------------------------

class TelemetryTest(unittest.TestCase):
    def test_a_run_refuses_while_telemetry_is_set(self):
        for var in ("FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN"):
            with self.assertRaises(SystemExit) as e:
                mm.refuse_telemetry({var: "1"})
            self.assertIn(var, str(e.exception))
        mm.refuse_telemetry({"SENTRY_DSN": ""})
        for cmd in (["plan", "go"], ["screen", "go", "0", "/nonexistent"]):
            p = subprocess.run([sys.executable, str(ROOT / "build" / "m2_measure.py"), *cmd], capture_output=True,
                               text=True, env=dict(os.environ, FISSION_SENTRY="1"))
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("FISSION_SENTRY", p.stderr)


# ---- budgets and the instrumented drivers ---------------------------------------------------------------

class InstrumentTest(unittest.TestCase):
    def test_every_budget_and_output_cap_is_raised_and_nothing_else(self):
        for lang in LANGS:
            rule = mm.rule_and_candidates(lang)[0]
            before = copy.deepcopy(rule)
            r = mm.raise_budgets(rule)
            self.assertEqual(rule, before)  # a copy: the rule itself is unchanged
            self.assertEqual(set(r["budget_s"]), set(rule["budget_s"]))
            self.assertTrue(all(v == mm.HOSTED_JOB_LIMIT_S for v in r["budget_s"].values()), lang)
            self.assertGreater(r["max_build_output_bytes"], rule["max_build_output_bytes"])
            self.assertGreater(r["max_build_output_files"], rule["max_build_output_files"])
            self.assertEqual({k: v for k, v in r.items() if k not in mm.RAISED},
                             {k: v for k, v in rule.items() if k not in mm.RAISED}, lang)

    def test_each_driver_sees_the_raised_budgets_inside_the_measurement_only(self):
        for lang in LANGS:
            spec = mm.LANGUAGES[lang]
            rec = mm.Recorder(None, {})
            drv = mm.driver(lang)
            rac = getattr(drv, "rule_and_candidates", mq.rule_and_candidates)
            with mm.instrumented(lang, rec):
                rule, _ = rac(str(ROOT / spec["rule"]), str(ROOT / spec["snapshot"]))
                self.assertTrue(all(v == mm.HOSTED_JOB_LIMIT_S for v in rule["budget_s"].values()), lang)
            self.assertEqual(rec.data["budgets"]["applied"], rule["budget_s"])
            self.assertEqual(rec.data["budgets"]["rule"], mm.rule_and_candidates(lang)[0]["budget_s"])
            rule, _ = rac(str(ROOT / spec["rule"]), str(ROOT / spec["snapshot"]))
            self.assertNotEqual(rule["budget_s"], rec.data["budgets"]["applied"], lang)  # restored

    def test_every_timed_step_names_a_function_of_its_driver(self):
        for lang in LANGS:
            mods = mm.modules(lang)
            seen = set()
            for mod, attr, step, label, post in mm.steps(lang):
                f = getattr(mods[mod], attr)
                self.assertTrue(callable(f), (lang, attr))
                key = (id(mods[mod]), attr)
                self.assertNotIn(key, seen, (lang, mod, attr))  # wrapped once
                seen.add(key)
                params = set(__import__("inspect").signature(f).parameters)
                for p in ((label,) if label else ()) + tuple(post[1:] if post else ()):
                    self.assertIn(p, params, (lang, attr, p))
                if post:
                    self.assertIn(post[0], mm.OUTPUTS, (lang, attr))
            names = mm.step_names(lang)
            self.assertTrue({"screen", "build", "strip"} <= names, lang)
            for budget in mm.rule_and_candidates(lang)[0]["budget_s"]:
                self.assertIn(budget, mm.BUDGET_SOURCE, (lang, budget))
                src = mm.BUDGET_SOURCE[budget]
                self.assertTrue(src in names or src in ("pack", "overhead"), (lang, budget, src))

    def test_the_wrappers_are_removed_afterwards(self):
        for lang in LANGS:
            mods = mm.modules(lang)
            before = {(m, a): getattr(mods[m], a) for m, a, *_ in mm.steps(lang)}
            eff = mq.effective_rule
            with mm.instrumented(lang, mm.Recorder(None, {})):
                self.assertIsNot(mq.effective_rule, eff)
                self.assertTrue(any(getattr(mods[m], a) is not f for (m, a), f in before.items()))
            self.assertIs(mq.effective_rule, eff)
            for (m, a), f in before.items():
                self.assertIs(getattr(mods[m], a), f, (lang, a))

    def test_a_step_that_raises_is_recorded_and_raises(self):
        rec = mm.Recorder(None, {})

        def boom(x):
            raise ValueError("no")

        w = mm.timed(boom, "clone", None, None, rec)
        with self.assertRaises(ValueError):
            w(1)
        self.assertEqual(rec.data["open"], [])
        (s,) = rec.data["steps"]
        self.assertEqual((s["step"], s["error"]), ("clone", "ValueError"))


# ---- a real driver under the measurement (C++'s, m2_qualify) -------------------------------------------

NOW = "2026-12-21T00:00:00Z"


def write_snapshot(d, rule, repos, heads):
    """An open snapshot of `repos` under `rule`, each name's head the one in `heads`."""
    def lookup(names):
        return {n: {"nameWithOwner": n, "defaultBranchRef": {"name": "main", "target": {
            "oid": heads.get(n, hashlib.sha1(n.encode()).hexdigest()), "committedDate": NOW}}} for n in names}

    final, excluded, log, counts, per = en.build_open(copy.deepcopy(rule), te.Search(repos), lookup, te.M1, NOW)
    head = {"corpus": rule["corpus"], "snapshot": NOW, "rule": "selection/m2-test/rule.json",
            "window": rule["candidates"], "popularity_strata": rule["popularity_strata"], "api": "stub",
            "counts": counts, "bands": per}
    en.write_open(str(d), head, final, excluded, log)
    return final


class RunTest(tq.BuildBase):
    """screen and build of one candidate through mq.main, as the workflow runs them."""

    def setUp(self):
        super().setUp()
        t = Path(self.tmp.name)
        self.rule_path = t / "rule.json"
        self.rule_path.write_text(json.dumps({**tqo.RULE, "status": "proposed"}))  # undecided: still measured
        name = "big/proj"
        head = tq.make_repo(self.base, "proj", {"src/main.cpp": tq.MAIN, "LICENSE": tq.MIT,
                                                "data/blob.bin": "x" * 5000})
        (self.base / "big").mkdir()
        os.rename(self.base / "owner" / "proj", self.base / "big" / "proj")
        repos = [te.repo(0, 60, "2010-01-01T00:00:00Z", name=name, size=900000),
                 te.repo(1, 70, "2010-01-01T00:00:00Z", name="small/one", size=10)]
        self.snap = t / "snapshot"
        rows = write_snapshot(self.snap, tqo.RULE, repos, {name: head})
        self.index = next(r["index"] for r in rows if r["full_name"] == name)
        self.m = t / "m"
        self.over = {"rule_path": str(self.rule_path), "snapshot": str(self.snap)}

    def test_targets_screen_and_build_are_measured_and_never_qualify(self):
        self.assertEqual(mm.targets("cpp-r2", 1, **self.over)[0]["repo"], "big/proj")
        rc = mm.run_screen("cpp-r2", self.index, str(self.m / "s"), **self.over)
        self.assertEqual(rc, 0)
        s = json.loads((self.m / "s" / "measurement.json").read_text())
        self.assertEqual((s["kind"], s["language"], s["index"], s["repo"]), ("screen", "cpp-r2", self.index, "big/proj"))
        self.assertEqual(s["result"]["result"], "screened", s["result"])
        self.assertIn("not a qualification", s["note"])
        steps = [e["step"] for e in s["steps"]]
        for want in ("screen", "root_fetch", "clone", "main", "license_texts", "license_gate", "pack_tree"):
            self.assertIn(want, steps)
        self.assertEqual(s["open"], [])
        pack = next(e for e in s["steps"] if e["step"] == "pack_tree")
        self.assertGreater(pack["output"]["bytes"], 0)
        self.assertGreaterEqual(next(e for e in s["steps"] if e["step"] == "clone")["output"]["files"], 3)
        self.assertTrue(all(v == mm.HOSTED_JOB_LIMIT_S for v in s["budgets"]["applied"].values()))
        self.assertEqual(s["budgets"]["rule"], tqo.RULE["budget_s"])
        self.assertGreater(s["disk"]["peak_used_bytes"], 0)
        self.assertTrue((self.m / "s" / "tree" / "src.tar.gz").is_file())

        rc = mm.run_build("cpp-r2", self.index, "aarch64", str(self.m / "b"), str(self.m / "s" / "tree" / "src.tar.gz"),
                          str(self.m / "s" / "screen" / "screen.json"), **self.over)
        self.assertEqual(rc, 0)
        b = json.loads((self.m / "b" / "measurement.json").read_text())
        self.assertEqual((b["kind"], b["arch"], b["image"]), ("build", "aarch64", tq.IMAGE))
        self.assertEqual(b["result"]["result"], "qualifies", b["result"])
        names = sorted(f"aarch64-{c}-{o}" for c in ("gcc", "clang") for o in ("O0", "O2", "Os"))
        by = {}
        for e in b["steps"]:
            by.setdefault(e["step"], []).append(e)
        self.assertEqual(sorted(e["label"] for e in by["build"]), names)
        self.assertEqual(sorted(e["label"] for e in by["strip"]), names)
        self.assertEqual(sorted(e["label"] for e in by["count"]), ["aarch64-clang-O0", "aarch64-gcc-O0"])
        self.assertEqual(sorted(e["label"] for e in by["snapshot"]), names)
        built = by["build"][0]["output"]
        self.assertGreater(built["bytes"], 0)
        self.assertGreaterEqual(built["i_entries"], 1)
        self.assertGreater(by["snapshot"][0]["output"]["bytes"], 0)
        # the stub build received the raised budget, not the rule's
        runs = [c for c in self.calls() if c[0] == "run" and "build_project" in c]
        self.assertTrue(runs and all(c[c.index("timeout") + 1] == str(mm.HOSTED_JOB_LIMIT_S) for c in runs))

        self.assertEqual(mm.pack(str(self.m / "b")), 0)
        mm.finish(str(self.m / "b"), t0=b["started_at"] - 5, image_step_s=7)
        b = json.loads((self.m / "b" / "measurement.json").read_text())
        jt = b["job_timing"]
        self.assertGreater(jt["pack"]["bytes"], 0)
        self.assertGreaterEqual(jt["elapsed_s"], 5)
        self.assertEqual(jt["image_step_s"], 7)
        self.assertGreaterEqual(jt["overhead_s"], 0)
        # nothing a qualification reads or commits
        for p in self.m.rglob("*"):
            self.assertNotIn(p.name, ("qualification.jsonl", "decision.json"))

    def test_the_log_of_a_failed_build_is_kept(self):
        logs = self.m / "q" / "logs"
        logs.mkdir(parents=True)
        (logs / "gcc-O0.log").write_text("x" * 9000 + "\nfatal error: zlib.h: No such file\n")
        got = mm.failed_log(str(self.m / "q"), {"result": "build_failed", "failed_build": "gcc-O0"})
        self.assertTrue(got.endswith("fatal error: zlib.h: No such file\n"))
        self.assertLessEqual(len(got), mm.LOG_TAIL)
        self.assertIsNone(mm.failed_log(str(self.m / "q"), {"result": "qualifies"}))
        self.assertIsNone(mm.failed_log(str(self.m / "q"), {"failed_build": "../../rule"}))
        self.assertIsNone(mm.failed_log(str(self.m / "q"), {"failed_build": "missing"}))

    def test_the_failed_steps_of_a_build_are_kept(self):
        # the C, C++, Go and Rust builders print one line and put a command's output in build.json
        d = self.m / "q" / "builds" / "gcc-O0"
        d.mkdir(parents=True)
        ok = {"cmd": "cmake -S .", "rc": 0, "secs": 1.0, "tail": "fine"}
        bad = {"cmd": "ninja " + "a" * 900, "rc": 2, "secs": 3.5, "tail": "y" * 9000 + "zlib.h: No such file"}
        v = {"result": "build_failed", "failed_build": "gcc-O0"}
        (d / "build.json").write_text(json.dumps({"steps": [ok, {**ok, "rc": 1, "superseded": True}, bad]}))
        (got,) = mm.failed_steps(str(self.m / "q"), v)
        self.assertEqual((got["rc"], got["secs"]), (2, 3.5))
        self.assertTrue(got["tail"].endswith("zlib.h: No such file"))
        self.assertLessEqual(len(got["tail"]), mm.LOG_TAIL)
        self.assertLessEqual(len(got["cmd"]), 500)
        # no build system: a step without a command
        (d / "build.json").write_text(json.dumps({"steps": [{"cmd": None, "rc": None, "tail": "no recognised build system"}]}))
        self.assertEqual([s["tail"] for s in mm.failed_steps(str(self.m / "q"), v)], ["no recognised build system"])
        (d / "build.json").write_text(json.dumps({"steps": [bad] * 9}))
        self.assertEqual(len(mm.failed_steps(str(self.m / "q"), v)), 3)
        for steps in ("x", [1, {"rc": 2, "tail": 7}], None):  # the candidate's container wrote it
            (d / "build.json").write_text(json.dumps({"steps": steps}))
            self.assertIsInstance(mm.failed_steps(str(self.m / "q"), v), list)
        (d / "build.json").unlink()
        (d / "build.json").symlink_to(self.m / "elsewhere.json")
        (self.m / "elsewhere.json").write_text(json.dumps({"steps": [bad]}))
        self.assertEqual(mm.failed_steps(str(self.m / "q"), v), [])
        self.assertEqual(mm.failed_steps(str(self.m / "q"), {"failed_build": "../../rule"}), [])
        self.assertEqual(mm.failed_steps(str(self.m / "q"), {"result": "qualifies"}), [])

    def test_a_driver_refusal_is_recorded_and_fails_the_step(self):
        os.environ["FB_IMAGE"] = "ghcr.io/fission-systems/freshbench-build-lang:latest"
        (self.m / "s" / "screen").mkdir(parents=True)
        (self.m / "s" / "screen" / "screen.json").write_text(json.dumps({"tree_sha256": "0" * 64}))
        rc = mm.run_build("cpp-r2", self.index, "aarch64", str(self.m / "b"), str(self.m / "none.tar.gz"),
                          str(self.m / "s" / "screen" / "screen.json"), **self.over)
        self.assertNotEqual(rc, 0)
        b = json.loads((self.m / "b" / "measurement.json").read_text())
        self.assertIn("pinned by digest", b["exit"])


# ---- gather and summary -----------------------------------------------------------------------------------

def piece(d, lang, kind, index, arch=None, steps=(), open_=(), result="qualifies", timing=None, disk=None, **kw):
    name = f"measure-piece-{lang}-{index}-{arch or 'screen'}"
    p = Path(d) / name
    p.mkdir(parents=True)
    rec = {"schema": mm.SCHEMA, "language": lang, "kind": kind, "index": index, "arch": arch, "repo": f"o/r{index}",
           "started_at": 1000.0, "heartbeat_at": 1000.0 + max([s[2] for s in open_] or [0]),
           "steps": [{"step": s, "label": l, "start_s": 0.0, "seconds": sec, **({"output": o} if o else {})}
                     for s, l, sec, *rest in steps for o in [rest[0] if rest else None]],
           "open": [{"step": s, "label": l, "start_s": 0.0} for s, l, _ in open_],
           "result": {"result": result}, "disk": disk or {"peak_used_bytes": 10, "min_free_bytes": 5},
           "job_timing": timing, **kw}
    (p / "measurement.json").write_text(json.dumps(rec))
    return p


class SummaryTest(unittest.TestCase):
    def test_implied_budget_is_one_and_a_half_times_rounded_up_to_300_s(self):
        self.assertEqual([mm.implied(s) for s in (0, 1, 200, 201, 1000, 1001, 3600)], [300, 300, 300, 600, 1500, 1800, 5400])

    def test_the_worst_job_formulas_are_the_qualify_workflows(self):
        # the sums each rule's `large_repository_budgets.assumption` states (and the language tests check)
        want = {"c": 19320, "cpp-r2": 19320, "rust": 21540, "swift": 21540}
        for lang in LANGS:
            rule = mm.rule_and_candidates(lang)[0]
            b = rule["budget_s"]
            got = mm.worst_build_job(lang, rule, b)
            if lang in want:
                self.assertEqual(got, want[lang], lang)
        rule = mm.rule_and_candidates("go")[0]
        b = rule["budget_s"]
        n = len(rule["configs"])
        self.assertEqual(mm.worst_build_job("go", rule, b), n * (b["build"] + 120) + len(rule["count_configs"]) * b["count"]
                         + n * b["strip"] + b["pack"] + b["build_job_overhead"])
        rule = mm.rule_and_candidates("zig")[0]
        b = rule["budget_s"]
        n = len(rule["modes"])
        self.assertEqual(mm.worst_build_job("zig", rule, b), n * (b["build"] + 120) + n * b["measure"] + n * b["strip"]
                         + b["pack"] + b["build_job_overhead"])
        self.assertEqual(mm.worst_screen_job("rust", mm.rule_and_candidates("rust")[0]["budget_s"]), 7830)
        self.assertEqual(mm.worst_screen_job("c", {"screen": 5400}), 6000)

    def test_gather_builds_each_screened_candidate_on_every_arch_with_its_runner_and_image(self):
        plan = mm.plan("all", 1, PINS)
        with tempfile.TemporaryDirectory() as d:
            for s in plan["screens"]:
                p = piece(d, s["lang"], "screen", s["index"], result="screened")
                (p / "screen").mkdir()
                ok = s["lang"] != "go"
                (p / "screen" / "screen.json").write_text(json.dumps(
                    {"index": s["index"], "result": "screened" if ok else "vendor_failed", "tree_sha256": "e" * 64}))
            builds = mm.gather(d, plan)
        langs = {b["lang"] for b in builds}
        self.assertEqual(langs, set(LANGS) - {"go"})
        c = [b for b in builds if b["lang"] == "c"]
        self.assertEqual(sorted(b["arch"] for b in c), ["aarch64", "armv7", "i686", "x86_64"])
        self.assertTrue(all(b["runner"] == "ubuntu-24.04" and b["image"] == PINS["BUILD_IMAGE_M2C"] for b in c))
        sw = {b["arch"]: b for b in builds if b["lang"] == "swift"}
        self.assertEqual((sw["aarch64"]["runner"], sw["aarch64"]["image"]), ("ubuntu-24.04-arm", PINS["BUILD_IMAGE_SWIFT_AARCH64"]))
        self.assertTrue(all(b["freshbench"] == (b["lang"] in ("c", "cpp-r2", "go", "rust")) for b in builds))

    def test_gather_builds_the_first_top_that_pass_in_size_order(self):
        plan = mm.plan("cpp-r2", 2, PINS, tries=5)
        order = [s["index"] for s in plan["screens"]]
        with tempfile.TemporaryDirectory() as d:
            for k, i in enumerate(order):  # the 1st and 3rd largest fail, the others pass
                (piece(d, "cpp-r2", "screen", i) / "screen").mkdir()
                (Path(d) / f"measure-piece-cpp-r2-{i}-screen" / "screen" / "screen.json").write_text(json.dumps(
                    {"index": i, "result": "no_main" if k in (0, 2) else "screened", "tree_sha256": "e" * 64}))
            builds = mm.gather(d, plan)
            got = sorted({(b["rank"], b["index"]) for b in builds})
            self.assertEqual(got, [(2, order[1]), (4, order[3])])  # never the 5th, which also passed
            self.assertEqual(len(builds), 2 * len(plan["languages"]["cpp-r2"]["arches"]))

    def test_a_failed_build_measures_nothing(self):
        # run 51016372810: every build failed within 105 s, and the summary implied a 300 s build
        # budget from those failures and said that the language fits a hosted job
        plan = mm.plan("go", 1, PINS)
        t = plan["screens"][0]["index"]
        builds = [{"lang": "go", "index": t, "arch": a} for a in ("x86_64", "aarch64")]
        with tempfile.TemporaryDirectory() as d:
            piece(d, "go", "screen", t, steps=[("screen", None, 100.0)], result="screened",
                  timing={"elapsed_s": 150.0, "overhead_s": 50.0})
            for a in ("x86_64", "aarch64"):
                p = piece(d, "go", "build", t, a, result="build_failed",
                          steps=[("build", "gc-Nl", 400.0, {"bytes": 5, "files": 1}),
                                 ("build", "gc-default", 60.0, {"bytes": 9 << 30, "files": 1})],
                          timing={"elapsed_s": 500.0, "overhead_s": 40.0})
                m = json.loads((p / "measurement.json").read_text())
                m["result"]["builds"] = {"gc-Nl": {"success": True, "status": "ok"},
                                         "gc-default": {"success": False, "status": "ok"}}
                m["steps"][1]["seconds"] = 900.0  # the failed build ran longest: still no measurement
                (p / "measurement.json").write_text(json.dumps(m))
            summary, text = mm.summarize(d, plan, builds, str(Path(d) / "out"))
        go = summary["go"]
        self.assertEqual(go["budgets"]["build"]["measured_s"], 400.0)
        self.assertEqual(go["outputs"]["max_out_bytes"], 5)
        self.assertEqual(go["failed_builds"], [f"build {t} {a} gc-default" for a in ("aarch64", "x86_64")])
        self.assertEqual((go["built_targets"], go["qualified_targets"]), (1, 0))
        self.assertTrue(go["partial"])
        self.assertIsNone(go["fit"]["fits_hosted_job"])
        self.assertIn("0 of the 1 wanted targets built on every architecture", text)

    def test_a_language_whose_every_build_failed_has_no_build_measurement(self):
        plan = mm.plan("go", 1, PINS)
        t = plan["screens"][0]["index"]
        with tempfile.TemporaryDirectory() as d:
            p = piece(d, "go", "build", t, "x86_64", result="build_failed", steps=[("build", "gc-Nl", 60.0)],
                      timing={"elapsed_s": 500.0, "overhead_s": 40.0})
            m = json.loads((p / "measurement.json").read_text())
            m["result"]["builds"] = {"gc-Nl": {"success": False, "status": "ok"}}
            (p / "measurement.json").write_text(json.dumps(m))
            summary, _ = mm.summarize(d, plan, [{"lang": "go", "index": t, "arch": "x86_64"}], str(Path(d) / "out"))
        self.assertIsNone(summary["go"]["budgets"]["build"]["implied_s"])
        self.assertIsNone(summary["go"]["fit"]["fits_hosted_job"])

    def test_the_summary_says_when_fewer_than_top_passed_the_screen(self):
        plan = mm.plan("go", 2, PINS, tries=3)
        order = [s["index"] for s in plan["screens"]]
        with tempfile.TemporaryDirectory() as d:
            for i in order:
                piece(d, "go", "screen", i, steps=[("screen", None, 10.0)], result="no_main",
                      timing={"elapsed_s": 20.0, "overhead_s": 10.0})
            summary, text = mm.summarize(d, plan, [], str(Path(d) / "out"))
        go = summary["go"]
        self.assertEqual((go["built_targets"], go["wanted_targets"], go["screened_targets"]), (0, 2, 3))
        self.assertTrue(go["partial"])
        self.assertIsNone(go["fit"]["fits_hosted_job"])  # nothing was built: the rule's values prove nothing
        self.assertIn("0 of the 2 wanted targets built on every architecture", text)

    def test_the_summary_takes_the_maximum_and_states_what_is_unmeasured(self):
        plan = mm.plan("go", 2, PINS)
        t = [s["index"] for s in plan["screens"]]
        builds = [{"lang": "go", "index": t[0], "arch": a} for a in ("x86_64", "aarch64")] + \
                 [{"lang": "go", "index": t[1], "arch": "x86_64"}]
        with tempfile.TemporaryDirectory() as d:
            piece(d, "go", "screen", t[0], steps=[("screen", None, 1000.0), ("pull", None, 100.0), ("clone", None, 50.0)],
                  result="screened", timing={"elapsed_s": 1300.0, "overhead_s": 300.0})
            piece(d, "go", "screen", t[1], steps=[("screen", None, 400.0)], result="screened",
                  timing={"elapsed_s": 500.0, "overhead_s": 100.0})
            piece(d, "go", "build", t[0], "x86_64",
                  steps=[("build", "gc-Nl", 2000.0, {"bytes": 3 << 30, "files": 10, "i_entries": 0}),
                         ("build", "gc-default", 1001.0), ("count", "gc-Nl", 100.0),
                         ("snapshot", "gc-Nl", 5.0, {"bytes": 2 << 30, "files": 4}), ("strip", "gc-Nl", 20.0)],
                  timing={"elapsed_s": 4000.0, "overhead_s": 600.0, "pack": {"seconds": 50.0, "bytes": 9}},
                  disk={"peak_used_bytes": 50 << 30, "min_free_bytes": 20 << 30})
            # cut in its second build after 3000 s: a lower bound, larger than every finished build
            piece(d, "go", "build", t[0], "aarch64", steps=[("build", "aarch64-gc-Nl", 10.0)],
                  open_=[("build", "aarch64-gc-default", 3000.0)], result=None, exit="cut", timing=None)
            # the third build job left no record
            out = Path(d) / "out"
            summary, text = mm.summarize(d, plan, builds, str(out))
            saved = json.loads((out / "budget-measurement-go.json").read_text())
        go = summary["go"]
        b = go["budgets"]
        self.assertEqual((b["build"]["measured_s"], b["build"]["lower_bound"]), (3000.0, True))
        self.assertEqual(b["build"]["implied_s"], 4500)
        self.assertEqual((b["screen"]["measured_s"], b["screen"]["implied_s"]), (1000.0, 1500))
        self.assertEqual((b["pull"]["measured_s"], b["pull"]["implied_s"]), (100.0, 300))
        self.assertEqual(b["pack"]["measured_s"], 50.0)
        self.assertEqual(b["build_job_overhead"]["measured_s"], 600.0)
        self.assertEqual(b["count"]["measured_s"], 100.0)
        self.assertEqual(go["missing"], [f"build {t[1]} x86_64"])
        self.assertTrue(go["partial"])
        self.assertEqual(go["outputs"]["max_snapshot_bytes"], 2 << 30)
        self.assertEqual(go["outputs"]["max_out_bytes"], 3 << 30)
        self.assertEqual(go["disk"]["peak_used_bytes"], 50 << 30)
        fit = go["fit"]
        rule = mm.rule_and_candidates("go")[0]
        implied = {k: v["implied_s"] if v["implied_s"] is not None else rule["budget_s"][k] for k, v in b.items()}
        self.assertEqual(fit["build_job_worst_s"], mm.worst_build_job("go", rule, implied))
        within = (fit["build_job_worst_s"] <= mm.HOSTED_JOB_LIMIT_S
                  and fit["screen_job_worst_s"] <= mm.HOSTED_JOB_LIMIT_S)
        # a cut step and a job without a record make the worst case a lower bound: it can show
        # that a job does not fit, never that it fits
        self.assertTrue(fit["lower_bound"])
        self.assertIs(fit["fits_hosted_job"], None if within else False)
        self.assertIn("unknown" if within else "does NOT fit", text)
        self.assertEqual(fit["measured_max_build_job_s"], 4000.0)
        self.assertEqual(saved["budgets"], json.loads(json.dumps(b)))
        self.assertEqual(len(saved["jobs"]), 4)
        self.assertIn("partial", text)
        self.assertIn("1.5", text)
        self.assertIn("lower bound", text)

    def test_only_a_complete_uncut_measurement_can_fit(self):
        plan = mm.plan("go", 1, PINS)
        t = plan["screens"][0]["index"]
        builds = [{"lang": "go", "index": t, "arch": a} for a in ("x86_64", "aarch64")]
        with tempfile.TemporaryDirectory() as d:
            piece(d, "go", "screen", t, steps=[("screen", None, 100.0)], result="screened",
                  timing={"elapsed_s": 150.0, "overhead_s": 50.0})
            for a in ("x86_64", "aarch64"):
                piece(d, "go", "build", t, a, steps=[("build", "gc-Nl", 30.0), ("strip", "gc-Nl", 2.0)],
                      timing={"elapsed_s": 90.0, "overhead_s": 40.0, "pack": {"seconds": 5.0, "bytes": 9}})
            summary, text = mm.summarize(d, plan, builds, str(Path(d) / "out"))
        fit = summary["go"]["fit"]
        self.assertFalse(summary["go"]["partial"])
        self.assertFalse(fit["lower_bound"])
        self.assertLessEqual(fit["build_job_worst_s"], mm.HOSTED_JOB_LIMIT_S)
        self.assertIs(fit["fits_hosted_job"], True)
        self.assertIn(": fits in", text)

    def test_a_refused_language_is_in_the_summary(self):
        pins = {k: v for k, v in PINS.items() if k != "BUILD_IMAGE_ZIG"}
        plan = mm.plan("all", 1, pins)
        with tempfile.TemporaryDirectory() as d:
            summary, text = mm.summarize(d, plan, [], str(Path(d) / "out"))
            self.assertIn("BUILD_IMAGE_ZIG", summary["zig"]["refused"])
            self.assertTrue((Path(d) / "out" / "budget-measurement-zig.json").is_file())
        self.assertIn("refused", text)
        self.assertTrue(all(summary[l]["partial"] for l in summary))  # nothing ran: every one is partial


# ---- the workflow -----------------------------------------------------------------------------------------

class WorkflowTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        import yaml
        cls.text = WORKFLOW.read_text()
        cls.wf = yaml.safe_load(cls.text)
        cls.on = cls.wf.get("on", cls.wf.get(True))

    def test_manual_only_with_a_language_input(self):
        self.assertEqual(list(self.on), ["workflow_dispatch"])
        lang = self.on["workflow_dispatch"]["inputs"]["language"]
        self.assertEqual(lang["options"], ["all", *LANGS])
        self.assertEqual(list(mm.LANGUAGES), list(LANGS))
        self.assertFalse(WORKFLOW.name.startswith("qualify-m2-"))  # not a qualification (test_m2_qualify_open)

    def test_plan_gets_the_order(self):
        o = self.on["workflow_dispatch"]["inputs"]["order"]
        self.assertEqual((o["type"], o["options"], o["default"]), ("choice", ["size", "selection"], "size"))
        plan = "\n".join(s.get("run", "") for s in self.wf["jobs"]["plan"]["steps"])
        self.assertIn('--order "$ORDER"', plan)

    def test_plan_gets_the_number_of_candidates_to_screen(self):
        self.assertEqual(self.on["workflow_dispatch"]["inputs"]["tries"]["default"], "10")
        plan = "\n".join(s.get("run", "") for s in self.wf["jobs"]["plan"]["steps"])
        self.assertIn('--tries "$TRIES"', plan)
        # one matrix holds every screen of `all`: GitHub refuses more than 256 jobs
        self.assertEqual(mm.MAX_JOBS, 256)
        with self.assertRaisesRegex(SystemExit, "screen jobs"):
            mm.plan("all", 3, PINS, tries=43)

    def test_the_largest_run_fits_the_matrices_and_the_environment(self):
        # the builds matrix has the same limit, and the plan reaches `gather` and `summary` in one
        # environment variable, which Linux caps at 128 KiB (MAX_ARG_STRLEN)
        for lang, top, tries in (("all", 18, 42), ("c", 64, 200), ("cpp-r2", 64, 200), ("rust", 64, 200)):
            p = mm.plan(lang, top, PINS, tries=tries)
            self.assertLessEqual(len(p["screens"]), 256)
            self.assertLessEqual(top * sum(len(L["arches"]) for L in p["languages"].values()), 256)
            self.assertLess(len(("PLAN=" + json.dumps(p, separators=(",", ":"))).encode()) + 1, 128 << 10, lang)
        with self.assertRaisesRegex(SystemExit, "build jobs"):
            mm.plan("all", 19, PINS, tries=42)
        run = "\n".join(s.get("run", "") for s in self.wf["jobs"]["plan"]["steps"])
        for var, limit in (("TOP", mm.MAX_TOP), ("TRIES", mm.MAX_TRIES)):
            pattern = re.search(rf'"\${var}" =~ (\S+) \]\]', run).group(1)
            self.assertTrue(re.fullmatch(pattern.strip("^$"), str(limit)), var)
            self.assertFalse(re.fullmatch(pattern.strip("^$"), "0"), var)

    def test_it_takes_the_qualify_m2_lock_and_the_plan_guard(self):
        self.assertEqual(self.wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})
        plan = "\n".join(s.get("run", "") for s in self.wf["jobs"]["plan"]["steps"])
        self.assertIn("for wf in sweep.yml evaluate.yml; do", plan)
        self.assertIn("for st in queued in_progress; do", plan)
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml ", plan)
        self.assertIn("select(.databaseId != $GITHUB_RUN_ID)", plan)
        self.assertIn("measure-m2-budgets.yml", plan)
        for job, j in self.wf["jobs"].items():
            if job != "plan":
                self.assertIn("plan", [j["needs"]] if isinstance(j["needs"], str) else j["needs"], job)

    def test_no_qualification_artifact_and_no_qualification_step(self):
        for word in ("qualification.jsonl", "decision.json", " decide ", " stale ", "PRIOR", "name: qualification"):
            self.assertNotIn(word, self.text)
        names = []
        for job, j in self.wf["jobs"].items():
            for s in j["steps"]:
                if s.get("uses", "").startswith("actions/upload-artifact@"):
                    names.append(s["with"]["name"])
                run = s.get("run", "")
                for m in re.finditer(r"build/(m2_[a-z_]+)\.py", run):
                    self.assertEqual(m.group(1), "m2_measure", (job, run))  # the drivers only through it
        self.assertTrue(names)
        for n in names:
            self.assertRegex(n, r"^(freshbench-bin|measure-(piece|tree)-\$\{\{ matrix\.[a-z]\.lang \}\}-.*|budget-measurement-[a-z0-9-]+)$")
        self.assertEqual(sorted(n for n in names if n.startswith("budget-measurement-")),
                         sorted(f"budget-measurement-{l}" for l in LANGS))

    def test_jobs_fit_a_hosted_job_and_actions_are_pinned(self):
        for job, j in self.wf["jobs"].items():
            self.assertLessEqual(j["timeout-minutes"], 360, job)
            for s in j["steps"]:
                self.assertLess(s.get("timeout-minutes", 0), j["timeout-minutes"], (job, s.get("name")))
                if "uses" in s:
                    self.assertRegex(s["uses"], r"^[\w./-]+@[0-9a-f]{40}$")
                self.assertNotIn("${{", s.get("run", ""), (job, s.get("name")))  # values reach run: by env
        for job in ("screen", "build"):
            m = next(s for s in self.wf["jobs"][job]["steps"] if s.get("name") == "measure")
            self.assertGreaterEqual(m["timeout-minutes"], 280, job)  # the steps run long, never cut at a rule budget

    def test_least_privilege(self):
        self.assertEqual(self.wf["permissions"], {"contents": "read"})
        for job, j in self.wf["jobs"].items():
            for k, v in j.get("permissions", {}).items():
                self.assertEqual(v, "read", (job, k))
        self.assertEqual(self.wf["jobs"]["plan"]["permissions"], {"contents": "read", "actions": "read"})

    def test_the_build_job_pulls_its_pinned_image_and_runs_on_its_runner(self):
        b = self.wf["jobs"]["build"]
        self.assertEqual(b["runs-on"], "${{ matrix.b.runner }}")
        img = next(s for s in b["steps"] if s.get("name") == "image")
        self.assertEqual(img["env"]["FB_IMAGE"], "${{ matrix.b.image }}")
        self.assertIn("timeout 600 docker pull", img["run"])
        self.assertGreaterEqual(img["timeout-minutes"] * 60, 3 * 610)  # the step holds all three attempts

    def test_test_yml_runs_these_tests(self):
        self.assertIn("ci.test_m2_measure", (ROOT / ".github" / "workflows" / "test.yml").read_text())


if __name__ == "__main__":
    unittest.main()
