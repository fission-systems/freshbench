"""m2-cpp-r2: the decided rule and its candidate snapshot (selection/m2-cpp-r2/).

The rule is the m2-cpp audit's proposal (selection/m2-cpp/audit-2026-12-21.md) under the owner's
candidate scope of 2026-12-21 (docs/rfc-m2-corpus.md 8.0, M2-D22), decided 2027-01-01 following
m2-c's decision pattern. m2-cpp's own rule, snapshot and verdicts are fixed and tested in
ci/test_m2_qualify.py.
"""
import contextlib
import importlib.util
import io
import json
import os
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEL = ROOT / "selection" / "m2-cpp-r2"
RULE = json.loads((SEL / "rule.json").read_text())
R1 = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


en = load(ROOT / "selection" / "enumerate_created.py", "enumerate_created")


class RuleTest(unittest.TestCase):
    def test_the_rule_is_decided_and_supersedes_r1(self):
        self.assertEqual((RULE["corpus"], RULE["status"]), ("m2-cpp-r2", "decided"))
        self.assertIn("m2-cpp", RULE["supersedes"])
        self.assertNotIn("candidate_pool", RULE)  # D1, superseded by the scope
        self.assertNotIn("open_decisions", RULE)
        self.assertEqual(set(RULE["superseded"]["decisions"]), {"D1", "D3", "D6"})
        for key in ("D2 infrastructure handling", "D4 build image", "D5 build failure evidence", "license_gate",
                    "strata", "large_repository_budgets", "corresponding_source"):
            self.assertIn(key, RULE["decisions"])
        # D2/D5 flags enabled on r2 only
        for key in ("repository_unavailable", "submodule_unavailable", "exclude_prebuilt", "c_relocations"):
            self.assertIs(RULE[key], True, key)
            self.assertNotIn(key, R1)
        self.assertEqual(RULE["infrastructure_retry_after_s"], 86400)
        self.assertIn("git@github.com:", RULE["submodule_url_rewrite"])
        self.assertIn("build_failure_record", RULE)
        # what the scope did not touch is r1's
        for key in ("projects", "arches", "compilers", "configs", "o0_min_eligible_functions",
                    "max_rows_per_project_build", "require_rela_text", "budget_s", "container"):
            self.assertEqual(RULE[key], R1[key], key)
        self.assertEqual(RULE["candidates"]["github_language"], "C++")
        # r1 is unchanged by r2
        self.assertEqual(R1["candidates"]["created_on_or_after"], "2026-01-01T00:00:00Z")
        self.assertEqual(R1["candidates"]["stars"], [50, 3000])

    def test_the_candidate_scope_of_2026_12_21(self):
        # owner, second set (docs/rfc-m2-corpus.md 8.0, M2-D22): no cutoff, no star cap, every OSI
        # licence and other, 2 GiB, star bands
        c = RULE["candidates"]
        self.assertNotIn("created_on_or_after", c)
        self.assertNotIn("root_commit_on_or_after", RULE)
        self.assertEqual((c["stars"], c["max_size_kb"], RULE["license_gate"]), ([50, None], 2097152, "github-osi"))
        self.assertEqual(len(c["licenses"]), 39)
        self.assertEqual(c["licenses"]["other"], "NOASSERTION")
        self.assertIn("gpl-3.0", c["licenses"])
        self.assertNotIn("cc0-1.0", c["licenses"])  # not OSI-approved
        s = RULE["popularity_strata"]
        self.assertEqual([b["stars"] for b in s["bands"]], [[50, 499], [500, 4999], [5000, None]])
        en.check_strata(RULE)
        self.assertEqual(s["share"]["per_band"], {'50-499': 10, '500-4999': 10, '>=5000': 10})
        self.assertEqual(s["pin_prefix"]["per_band"], {k: s["pin_prefix"]["multiple"] * v
                                                       for k, v in s["share"]["per_band"].items()})
        self.assertEqual(RULE["strata"]["reference_build"], {'config': 'O0', 'arch': 'x86_64', 'compiler': 'gcc'})
        self.assertIn("no corpus-level size reserve", RULE["strata"]["status"])


class ImageTest(unittest.TestCase):
    def test_the_pin_is_a_digest_whose_recorded_wrapper_has_the_c_relocation_switch(self):
        # c_relocations (M2-D28): build/fbcc.py has FB_C_RELOC_TRUTH, and the image was built with it
        pins = dict(l.split("=", 1) for l in (ROOT / "ci" / "pins.env").read_text().splitlines()
                    if l and not l.startswith("#"))
        self.assertIn("BUILD_IMAGE_CPP_R2", RULE["image"])
        pin = pins["BUILD_IMAGE_CPP_R2"]
        self.assertRegex(pin, r"^ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}$")
        record = (SEL / "toolchains.txt").read_text()  # written by the image-lang.yml run that built this digest
        self.assertIn(f"image={pin}\n", record)
        # build/fbcc.py at 905dc44, the image's commit; the drivers also ask the image itself (check_wrapper)
        self.assertIn("186a3fc819de7dd510ae0c860decfe66567dd57765ad3eb9dbf62b6ab87f59a6  /usr/local/bin/fbcc\n", record)


class SnapshotTest(unittest.TestCase):
    def test_the_snapshot_is_the_rules_window(self):
        # the open rule: no cutoff, OSI licences and other, star bands, a pinned prefix per band
        sel = str(SEL)
        self.assertEqual(en.audit_open(RULE, sel), [])
        head, rows = en.load_open(sel)
        self.assertEqual(head["corpus"], "m2-cpp-r2")
        self.assertEqual(RULE["snapshot"]["files"], {k: v["sha256"] for k, v in head["files"].items()})
        self.assertEqual((RULE["snapshot"]["taken"], RULE["snapshot"]["candidates"]), (head["snapshot"], head["count"]))
        self.assertTrue(all(r["language"] == "C++" for r in rows["candidates.jsonl.gz"]))
        self.assertEqual(head["counts"]["incomplete_results"], 0)
        # a slice whose pages held fewer results than its total_count is recorded, never hidden
        leaves = [q for q in rows["queries.jsonl.gz"] if q.get("leaf")]
        self.assertEqual(head["counts"]["search_shortfall"], sum(q["shortfall"] for q in leaves))
        # qualification.jsonl holds committed window verdicts (never empty or malformed)
        if os.path.exists(os.path.join(sel, "qualification.jsonl")):
            rows_q = [json.loads(l) for l in Path(sel, "qualification.jsonl").read_text().splitlines() if l.strip()]
            self.assertGreater(len(rows_q), 0)



if __name__ == "__main__":
    unittest.main()


class LargeBudgetTest(unittest.TestCase):
    """M2-D23: the large-repository budgets must fit the job they run in (qualify-m2-cpp-r2.yml's
    build and screen timeouts) and a hosted job's 6 hours."""

    def test_the_large_budgets_fit_a_hosted_job(self):
        import sys
        import yaml
        sys.path.insert(0, str(ROOT / "build"))
        import m2_qualify as mq
        r = mq.effective_rule(RULE)
        wf = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-cpp-r2.yml").read_text())
        self.assertLessEqual(mq.build_job_seconds(r), wf["jobs"]["build"]["timeout-minutes"] * 60)
        self.assertLessEqual(mq.screen_job_seconds(r), wf["jobs"]["screen"]["timeout-minutes"] * 60)


class WorkflowTest(unittest.TestCase):
    """qualify-m2-cpp-r2.yml: the shared driver on r2's rule, snapshot, image pin and run history.
    A workflow of its own, not an input of qualify-m2-cpp.yml: `plan` refuses while a finished run
    of its workflow left results that are not committed, so r1's runs would block every r2 window."""

    def setUp(self):
        import yaml
        flows = ROOT / ".github" / "workflows"
        self.text = (flows / "qualify-m2-cpp-r2.yml").read_text()
        self.wf = yaml.safe_load(self.text)
        self.jobs = self.wf["jobs"]
        self.r1 = yaml.safe_load((flows / "qualify-m2-cpp.yml").read_text())

    def test_manual_one_window_and_r2s_files(self):
        self.assertEqual(self.wf["name"], "qualify-m2-cpp-r2")
        self.assertEqual(list(self.wf[True]), ["workflow_dispatch"])
        self.assertEqual(self.wf["env"], {"RULE": "selection/m2-cpp-r2/rule.json",
                                          "SNAPSHOT": "selection/m2-cpp-r2",
                                          "PRIOR": "selection/m2-cpp-r2/qualification.jsonl"})
        self.assertNotIn("m2-cpp/", self.text)  # none of r1's files
        self.assertEqual(self.wf["permissions"], {"contents": "read"})
        self.assertEqual(self.wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})

    def test_plan_reads_r2s_pin_and_its_own_runs(self):
        run = self.jobs["plan"]["steps"][-1]["run"]
        self.assertIn('"${BUILD_IMAGE_CPP_R2:-}" =~ ^ghcr\\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}$', run)
        self.assertIn('echo "image=$BUILD_IMAGE_CPP_R2"', run)
        self.assertNotIn("BUILD_IMAGE_LANG", self.text)  # r1's image has no c_relocations switch
        self.assertIn("actions/workflows/qualify-m2-cpp-r2.yml/runs", run)
        self.assertNotIn("actions/workflows/qualify-m2-cpp.yml/runs", run)
        self.assertIn("for wf in sweep.yml evaluate.yml; do", run)
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", run)
        self.assertIn("-gt 128", run)  # two arches: at most 256 build jobs in one matrix
        self.assertEqual(128 * len(RULE["arches"]), 256)

    def test_every_job_is_r1s_step_for_step(self):
        for cmd in ("plan", "stale", "screen", "passed", "build", "decide"):
            self.assertIn(f"build/m2_qualify.py {cmd} ", self.text)
        for job in ("freshbench", "gather"):
            self.assertEqual(self.jobs[job]["steps"], self.r1["jobs"][job]["steps"], job)
        # screen adds GH_TOKEN for repository_unavailable API checks (D2); all else matches r1
        self.assertEqual(self.jobs["screen"]["steps"][1]["env"]["GH_TOKEN"], "${{ github.token }}")
        screen_no_tok = json.loads(json.dumps(self.jobs["screen"]["steps"]))
        del screen_no_tok[1]["env"]["GH_TOKEN"]
        self.assertEqual(screen_no_tok, self.r1["jobs"]["screen"]["steps"])
        # build pack includes failed/ sanitized build.json records (D5); all else matches r1
        pack_step = next(s for s in self.jobs["build"]["steps"] if s.get("name") == "pack")
        self.assertIn("logs failed snap/*/build.json", pack_step["run"])
        build_like_r1 = json.loads(json.dumps(self.jobs["build"]["steps"]))
        next(s for s in build_like_r1 if s.get("name") == "pack")["run"] = \
            pack_step["run"].replace("logs failed snap/*/build.json", "logs snap/*/build.json")
        self.assertEqual(build_like_r1, self.r1["jobs"]["build"]["steps"])
        self.assertEqual(self.jobs["build"]["strategy"], self.r1["jobs"]["build"]["strategy"])
        summary = self.jobs["decide"]["steps"][-2]["run"]
        self.assertIn("## m2-cpp-r2 qualification", summary)
        self.assertIn("selection/m2-cpp-r2/qualification.jsonl", summary)

    def test_the_decided_rule_opens_one_candidate_per_band(self):
        import sys
        sys.path.insert(0, str(ROOT / "build"))
        import m2_qualify as mq
        # without prior verdicts, one candidate per band opens in rule order
        with contextlib.redirect_stdout(io.StringIO()) as out:
            mq.main(["plan", str(SEL / "rule.json"), str(SEL), "3"])
        self.assertEqual([x["band"] for x in json.loads(out.getvalue())],
                         [b["name"] for b in RULE["popularity_strata"]["bands"]])
        # a proposed copy is still refused
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "r.json").write_text(json.dumps({**RULE, "status": "proposed"}))
            with self.assertRaises(SystemExit) as e:
                mq.main(["plan", str(Path(d) / "r.json"), str(SEL), "3"])
        self.assertIn("proposed", str(e.exception))


class D2D5Test(unittest.TestCase):
    """D2 (infrastructure handling) and D5 (failed build evidence) in build/m2_qualify.py."""

    @classmethod
    def setUpClass(cls):
        import sys
        sys.path.insert(0, str(ROOT / "build"))
        import m2_qualify as mq
        cls.mq = mq

    def test_submodule_url_rewrite_adds_instead_of_rules(self):
        cfg = self.mq.git_config()
        self.assertFalse(any("insteadOf" in c for c in cfg))
        rewritten = self.mq.git_config(url_rewrites=RULE["submodule_url_rewrite"])
        self.assertIn("url.https://github.com/.insteadOf=git@github.com:", rewritten)
        self.assertIn("url.https://github.com/.insteadOf=ssh://git@github.com/", rewritten)
        self.assertFalse(any("insteadOf=decision" in c for c in rewritten))

    def test_submodule_error_classification_is_conservative(self):
        c = self.mq.classify_submodule_error
        self.assertEqual(c("ERROR: Repository not found."), "not_found")
        self.assertEqual(c("fatal: upload-pack: not our ref deadbeef"), "commit_missing")
        self.assertEqual(c("dumb http transport does not support shallow capabilities"), "shallow_unsupported")
        self.assertEqual(c("fatal: transport 'ssh' not allowed"), "transport_refused")
        self.assertEqual(c("fatal: could not read Username for 'https://github.com'"), "auth_required")
        # transient failures stay None -> clone_failed (infrastructure)
        self.assertIsNone(c("fatal: unable to access: Could not resolve host: github.com"))
        self.assertIsNone(c("error: RPC failed; HTTP 503 curl 22"))
        self.assertIsNone(c("timeout: git submodule"))

    def test_repository_unavailable_requires_two_confirmed_attempts_24h_apart(self):
        mq = self.mq
        cands = mq.load_candidates(str(SEL), mq.effective_rule(RULE))
        c = cands["repos"][0]
        i = c["index"]
        s1 = {**mq.base_record(c), "result": "root_fetch_failed", "api_status": 404,
              "repo_unavailable": True, "at": "2027-01-01T00:00:00Z"}
        a1, _ = mq.attempt_of(RULE, cands, i, s1, {}, {"run_id": "1", "run_attempt": "1"})
        v1 = mq.fold(RULE, None, i, a1, s1, cands)
        self.assertFalse(v1["final"])
        self.assertIsNone(v1["result"])
        # retry before 24 h is deferred by window()
        d = mq.decide(RULE, cands, {i: v1})
        w_early = mq.window(cands, {i: v1}, 3, d, rule=RULE, now=mq.utc("2027-01-01T12:00:00Z"))
        self.assertNotIn(i, w_early)
        w_due = mq.window(cands, {i: v1}, 3, d, rule=RULE, now=mq.utc("2027-01-02T00:00:01Z"))
        self.assertIn(i, w_due)
        # second 404 after 24 h folds into final repository_unavailable
        s2 = {**mq.base_record(c), "result": "root_fetch_failed", "api_status": 404,
              "repo_unavailable": True, "at": "2027-01-02T00:00:01Z"}
        a2, _ = mq.attempt_of(RULE, cands, i, s2, {}, {"run_id": "2", "run_attempt": "1"})
        v2 = mq.fold(RULE, v1, i, a2, s2, cands)
        self.assertTrue(v2["final"])
        self.assertEqual(v2["result"], "repository_unavailable")
        # second attempt answering 503 stays infrastructure_failed_twice (fail closed)
        s2_err = {**mq.base_record(c), "result": "root_fetch_failed", "api_status": 503,
                  "at": "2027-01-02T00:00:01Z"}
        a2_err, _ = mq.attempt_of(RULE, cands, i, s2_err, {}, {"run_id": "2", "run_attempt": "1"})
        v2_err = mq.fold(RULE, v1, i, a2_err, s2_err, cands)
        self.assertEqual(v2_err["result"], mq.FINAL_INFRA)

    def test_build_failure_classification_and_sanitized_record(self):
        mq = self.mq
        self.assertEqual(mq.classify_build_failure("timeout", None), "timeout")
        self.assertEqual(mq.classify_build_failure("ok", {"system": "none", "steps": []}), "no_build_system")
        self.assertEqual(
            mq.classify_build_failure("ok", {"steps": [{"cmd": "cmake -S . -B _fbbuild", "rc": 1,
                                                        "tail": "Could not find a package configuration file provided by Foo"}]}),
            "missing_dependency",
        )
        self.assertEqual(
            mq.classify_build_failure("ok", {"steps": [{"cmd": "cmake --build _fbbuild", "rc": 2,
                                                        "tail": "undefined reference to `bar()'"}]}),
            "link_failed",
        )
        self.assertEqual(
            mq.classify_build_failure("ok", {"steps": [{"cmd": "cmake --build _fbbuild", "rc": 2,
                                                        "tail": "src/a.cpp:3: error: expected ';'"}]}),
            "compile_failed",
        )
        with tempfile.TemporaryDirectory() as d:
            dest = Path(d) / "failed" / "gcc-O0-build.json"
            mq.save_failed_build_record(
                {"system": "cmake", "success": False, "steps": [{"cmd": "make", "rc": 2, "tail": "x" * 9000}]},
                str(dest), "compile_failed",
            )
            saved = json.loads(dest.read_text())
            self.assertEqual(saved["failure_class"], "compile_failed")
            self.assertEqual(len(saved["steps"][0]["tail"]), mq.FAILED_TAIL_LIMIT)
