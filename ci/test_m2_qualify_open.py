"""The shared M2 qualification under the candidate scope of 2026-12-21 (build/m2_qualify.py;
docs/rfc-m2-corpus.md section 8.0, M2-D21 to M2-D23).

* Popularity strata (M2-D22): `plan` and `decide` read an open snapshot
  (selection/enumerate_created.py `load_open`, audited with `audit_open`), walk each band in hash
  order inside its pinned prefix, take the band's share, report a short band and never fill it from
  another band; a prefix that runs out stops the walk until a committed `extend` record pins more.
* m2-cpp r1, which has no strata, plans and decides byte for byte as before.
* The screen of an open rule: no cutoff, the dates still recorded; the licence gate the rule names;
  `github-osi` reads GitHub's detected licence, never a licence text (owner, 2026-12-22); M2-D21's
  manifest licence refused under it; a candidate over its screen budget gets a verdict.
* The licence files of fetched dependencies (presence only), and the large-repository budgets against the workflows'
  `timeout-minutes`.
* The workflows: one lock for every qualify-m2-* workflow, and a sweep that waits for all of them.

Offline, with ci/test_m2_qualify.py's local repositories and ci/test_enumerate_created.py's search
stub.
"""
import copy
import hashlib
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


tq = load(ROOT / "ci" / "test_m2_qualify.py", "open_test_m2_qualify")  # repositories, stubs
te = load(ROOT / "ci" / "test_enumerate_created.py", "open_test_enumerate_created")  # search stub
mq, en = tq.mq, tq.en
CPP = ROOT / "selection" / "m2-cpp"
R1 = json.loads((CPP / "rule.json").read_text())
WORKFLOWS = ROOT / ".github" / "workflows"
HOSTED_JOB_LIMIT_S = 6 * 3600  # a GitHub-hosted job is cancelled after 6 hours

# An open rule for these tests: the enumeration stub's rule with the qualification keys of r1, the
# github-osi gate and a pin prefix of 5 per band.
RULE = copy.deepcopy(te.RULE)
for k in ("arches", "compilers", "configs", "container", "budget_s", "max_build_output_bytes",
          "max_build_output_files", "max_infrastructure_attempts", "o0_min_eligible_functions",
          "require_rela_text", "max_rows_per_project_build"):
    RULE[k] = copy.deepcopy(R1[k])
RULE["license_gate"] = "github-osi"
RULE["candidates"]["licenses"] = dict(mq.GITHUB_OSI_LICENSES)
OPEN_RULES = ("m2-c", "m2-cpp-r2", "m2-go", "m2-rust", "m2-swift", "m2-zig")
# licence files the removed text gate refused on 2026-12-22 (measurement runs 50998382994 and
# 51000027393): godot's MIT text, whose copyright line ends in "(see AUTHORS.md)", and kubernetes'
# generated LICENSES/ files, a whole text between two generated lines
GODOT = tq.MIT.split("\n\n", 1)
GODOT = "Copyright (c) 2014-present Godot Engine contributors (see AUTHORS.md).\n\n" + GODOT[1]
KUBERNETES = ("= vendor/cel.dev/expr licensed under: =\n\n" + tq.MIT
              + "\n= vendor/cel.dev/expr/LICENSE 3b83ef96387f14655fc854ddc3c6bd57\n")


def universe():
    """39 repositories, all created long before any old cutoff: 24 in the 50-499 band, 12 in
    500-4999 and 3 at 5,000 or more."""
    rs = [te.repo(i, 60 + i, "2010-01-01T00:00:00Z", name=f"p{i}/small{i}") for i in range(24)]
    rs += [te.repo(100 + i, 600 + i, "2011-01-01T00:00:00Z", name=f"q{i}/mid{i}") for i in range(12)]
    rs += [te.repo(200 + i, 9000 + i, "2012-01-01T00:00:00Z", name=f"s{i}/big{i}") for i in range(3)]
    return rs


def lookup(names):
    return {n: {"nameWithOwner": n, "defaultBranchRef": {"name": "main", "target": {
        "oid": hashlib.sha1(n.encode()).hexdigest(), "committedDate": "2026-12-01T00:00:00Z"}}} for n in names}


NOW = "2026-12-21T00:00:00Z"


def write_snapshot(d, rule=RULE):
    """An open snapshot of `universe()` under `rule`, written as `enumerate_created.py` writes one."""
    final, excluded, log, counts, per = en.build_open(copy.deepcopy(rule), te.Search(universe()), lookup,
                                                      te.M1, NOW)
    head = {"corpus": rule["corpus"], "snapshot": NOW, "rule": "selection/m2-test/rule.json",
            "window": rule["candidates"], "popularity_strata": rule["popularity_strata"], "api": "stub",
            "counts": counts, "bands": per}
    en.write_open(str(d), head, final, excluded, log)
    return final


def final(c, result):
    return {**mq.base_record(c), "result": result, "final": True,
            "attempts": [{"run_id": "1", "result": result, "kind": mq.kind(result)}]}


class OpenCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = Path(self.tmp.name) / "snap"
        self.rows = write_snapshot(self.d)
        self.rule = mq.effective_rule(RULE)
        self.cands = mq.load_candidates(str(self.d), self.rule)

    def tearDown(self):
        self.tmp.cleanup()

    def band(self, name):
        return [r for r in self.cands["repos"] if r["band"] == name]

    def verdicts(self, results):
        """{band: [result per band index]} as final verdicts."""
        out = {}
        for name, rs in results.items():
            for r, res in zip(self.band(name), rs):
                out[r["index"]] = final(r, res)
        return out


# ---- popularity strata: plan and decide ---------------------------------------------------------

class StrataTest(OpenCase):
    def test_the_snapshot_is_read_and_audited_as_the_rules(self):
        self.assertEqual([len(self.band(b)) for b in ("50-499", "500-4999", ">=5000")], [24, 12, 3])
        self.assertEqual(self.cands["prefix"], {"50-499": 5, "500-4999": 5, ">=5000": 5})
        # the header path reads the same snapshot
        self.assertEqual(mq.load_candidates(str(self.d / "candidates.json"), self.rule)["repos"], self.cands["repos"])
        # another rule's window is refused (audit_open), and so is a snapshot that is not its header's
        other = copy.deepcopy(RULE)
        other["candidates"]["max_size_kb"] = 1000
        with self.assertRaises(SystemExit):
            mq.load_candidates(str(self.d), other)
        (self.d / "candidates.jsonl.gz").write_bytes(b"\x1f\x8b" + b"0" * 20)
        with self.assertRaises(SystemExit):
            mq.load_candidates(str(self.d), self.rule)

    def test_an_open_rule_needs_an_open_snapshot_and_r1_a_list(self):
        with self.assertRaises(SystemExit):
            mq.load_candidates(str(CPP), self.rule)
        with self.assertRaises(SystemExit):
            mq.load_candidates(str(self.d), R1)

    def test_plan_walks_each_band_in_hash_order_inside_the_prefix(self):
        d = mq.decide(self.rule, self.cands, {})
        self.assertEqual(d["state"], "needs_more")
        self.assertEqual({n: b["next_start"] for n, b in d["bands"].items()},
                         {"50-499": 0, "500-4999": 0, ">=5000": 0})
        w = mq.window(self.cands, {}, 100, d)
        # every band's prefix (5, 5 and the band's 3), one band after another in turn, nothing past it
        self.assertEqual(len(w), 13)
        rows = {r["index"]: r for r in self.cands["repos"]}
        self.assertEqual([(rows[i]["band"], rows[i]["band_index"]) for i in w[:6]],
                         [("50-499", 0), ("500-4999", 0), (">=5000", 0), ("50-499", 1), ("500-4999", 1), (">=5000", 1)])
        for b in ("50-499", "500-4999", ">=5000"):
            self.assertEqual([rows[i]["band_index"] for i in w if rows[i]["band"] == b], list(range(min(5, len(self.band(b))))))
        self.assertTrue(all(rows[i]["band_index"] < 5 for i in w))
        self.assertEqual(mq.window(self.cands, {}, 4, d), w[:4])

    def test_each_band_takes_its_share_and_a_short_band_is_never_refilled(self):
        v = self.verdicts({"50-499": ["qualifies", "no_main", "qualifies", "qualifies", "qualifies"],
                           "500-4999": ["no_main"] * 5,
                           ">=5000": ["build_failed", "qualifies", "no_main"]})
        d = mq.decide(self.rule, self.cands, v)
        b = d["bands"]
        self.assertEqual((b["50-499"]["state"], b["50-499"]["qualifiers"], b["50-499"]["last_band_index"]),
                         ("complete", 2, 2))
        # five tried, none qualified, seven more not pinned: stop and report, never extend by itself
        self.assertEqual((b["500-4999"]["state"], b["500-4999"]["shortfall"], b["500-4999"]["prefix"],
                          b["500-4999"]["candidates"]), ("prefix_exhausted", 2, 5, 12))
        # every candidate of the band tried: a short band, reported with its count
        self.assertEqual((b[">=5000"]["state"], b[">=5000"]["qualifiers"], b[">=5000"]["shortfall"]),
                         ("exhausted", 1, 1))
        self.assertEqual(d["state"], "prefix_exhausted")
        self.assertEqual(d["short_bands"], {"500-4999": 2, ">=5000": 1})
        # the 50-499 band's third and fourth qualifiers do not take the short bands' places
        self.assertEqual(len(d["qualifiers"]), 3)
        self.assertEqual(sorted(q["band"] for q in d["qualifiers"]), ["50-499", "50-499", ">=5000"])
        self.assertEqual(mq.window(self.cands, v, 100, d), [])
        self.assertEqual(b["50-499"]["results"], {"no_main": 1, "qualifies": 4})

    def test_an_amended_share_moves_a_short_bands_places(self):
        # owner, 2026-12-28 (m2-c): the places a band cannot fill are given to named bands by a
        # recorded amendment; popularity_strata, which the snapshot header copies, is not edited
        v = self.verdicts({"50-499": ["qualifies", "no_main", "no_main", "no_main", "no_main"],
                           "500-4999": ["qualifies", "qualifies", "no_main", "qualifies"],
                           ">=5000": ["qualifies", "qualifies"]})
        self.assertEqual(mq.decide(self.rule, self.cands, v)["state"], "prefix_exhausted")
        rule = copy.deepcopy(self.rule)
        rule["share_amendment"] = {"per_band": {"50-499": 1, "500-4999": 3, ">=5000": 2}}
        mq.check_rule(rule)
        d = mq.decide(rule, mq.load_candidates(str(self.d), rule), v)
        self.assertEqual(d["state"], "complete")
        self.assertEqual({n: (b["share"], b["qualifiers"]) for n, b in d["bands"].items()},
                         {"50-499": (1, 1), "500-4999": (3, 3), ">=5000": (2, 2)})

    def test_an_amendment_that_changes_the_target_or_the_bands_is_refused(self):
        for per in ({"50-499": 1, "500-4999": 3, ">=5000": 3}, {"50-499": 1, "500-4999": 5},
                    {"50-499": -1, "500-4999": 4, ">=5000": 3}, {"50-499": 1, "500-4999": 3, ">=500": 2}):
            rule = copy.deepcopy(self.rule)
            rule["share_amendment"] = {"per_band": per}
            with self.assertRaisesRegex(SystemExit, "share_amendment", msg=str(per)):
                mq.check_rule(rule)

    def test_a_band_whose_candidates_all_failed_is_exhausted_with_the_others_complete(self):
        v = self.verdicts({"50-499": ["qualifies", "qualifies"], "500-4999": ["qualifies", "qualifies"],
                           ">=5000": ["no_main", "no_main", "qualifies"]})
        d = mq.decide(self.rule, self.cands, v)
        self.assertEqual((d["state"], d["shortfall"], d["short_bands"]), ("exhausted", 1, {">=5000": 1}))
        v[self.band(">=5000")[1]["index"]] = final(self.band(">=5000")[1], "qualifies")
        d = mq.decide(self.rule, self.cands, v)
        self.assertEqual((d["state"], len(d["qualifiers"])), ("complete", 6))
        self.assertNotIn("short_bands", d)

    def test_a_pending_candidate_holds_its_band_only(self):
        v = self.verdicts({"50-499": ["qualifies", "qualifies"], "500-4999": ["no_main"],
                           ">=5000": ["qualifies", "qualifies"]})
        retry = self.band("500-4999")[1]
        v[retry["index"]] = {**final(retry, None), "final": False}
        d = mq.decide(self.rule, self.cands, v)
        self.assertEqual(d["state"], "needs_more")
        self.assertEqual(d["bands"]["500-4999"]["next_start"], 1)
        self.assertEqual([b["state"] for b in d["bands"].values()], ["complete", "needs_more", "complete"])
        self.assertEqual(mq.window(self.cands, v, 2, d), [retry["index"], self.band("500-4999")[2]["index"]])

    def test_a_committed_extension_is_the_only_way_past_the_prefix(self):
        v = self.verdicts({"50-499": ["qualifies", "qualifies"], "500-4999": ["no_main"] * 5,
                           ">=5000": ["qualifies", "qualifies"]})
        d = mq.decide(self.rule, self.cands, v)
        self.assertEqual(d["state"], "prefix_exhausted")
        with tempfile.TemporaryDirectory() as t:
            (Path(t) / "rule.json").write_text(json.dumps(RULE))
            (Path(t) / "q.jsonl").write_text("".join(json.dumps(v[i], sort_keys=True) + "\n" for i in sorted(v)))
            p = subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), "plan", str(Path(t) / "rule.json"),
                                str(self.d), "10", "--prior", str(Path(t) / "q.jsonl")], capture_output=True, text=True)
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("prefix_exhausted", p.stderr)
            self.assertIn("enumerate_created.py extend", p.stderr)
            en.extend(str(self.d), "500-4999", 8, lookup, "2026-12-22T00:00:00Z")
            p = subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), "plan", str(Path(t) / "rule.json"),
                                str(self.d), "10", "--prior", str(Path(t) / "q.jsonl")], capture_output=True, text=True)
            self.assertEqual(p.returncode, 0, p.stderr)
            got = json.loads(p.stdout)
        self.assertEqual([(w["band"], w["index"]) for w in got],
                         [("500-4999", r["index"]) for r in self.band("500-4999")[5:8]])

    def test_the_band_is_in_every_record_and_checked(self):
        c = self.band("500-4999")[0]
        rec = mq.base_record(c)
        self.assertEqual((rec["band"], rec["band_index"]), ("500-4999", 0))
        with tempfile.TemporaryDirectory() as t:
            p = Path(t) / "screen-{}".format(c["index"])
            p.mkdir()
            (p / "screen.json").write_text(json.dumps({**rec, "result": "no_main", "run": {"run_id": "7"}}))
            allv, d = mq.decide_run(self.rule, self.cands, t, {c["index"]}, {}, "7")
        self.assertEqual((allv[c["index"]]["band"], allv[c["index"]]["band_index"]), ("500-4999", 0))
        self.assertEqual(d["bands"]["500-4999"]["results"], {"no_main": 1})
        # a record that names another band is not the candidate's
        with self.assertRaises(SystemExit):
            mq.check_identity({**final(c, "no_main"), "band": ">=5000"}, self.cands, "committed verdict")
        self.assertIsNotNone(mq.identity_problem({**rec, "band_index": 3, "result": "no_main", "run": {"run_id": "7"}},
                                                 self.cands, c["index"], "7"))

    def test_plan_and_decide_on_disk_with_the_snapshot_directory(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "rule.json").write_text(json.dumps({**RULE, "status": "proposed"}))

            def run(*a):
                return subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), *a],
                                      capture_output=True, text=True, env=dict(os.environ, GITHUB_RUN_ID="7"))

            p = run("plan", str(t / "rule.json"), str(self.d), "4")
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("proposed", p.stderr)  # a proposed rule never opens a window
            (t / "rule.json").write_text(json.dumps(RULE))
            p = run("plan", str(t / "rule.json"), str(self.d), "4")
            self.assertEqual(p.returncode, 0, p.stderr)
            w = json.loads(p.stdout)
            self.assertEqual([x["band"] for x in w], ["50-499", "500-4999", ">=5000", "50-499"])
            (t / "w.json").write_text(p.stdout)
            for x in w[:2]:
                c = self.cands["repos"][x["index"]]
                (t / "v" / f"screen-{c['index']}").mkdir(parents=True)
                (t / "v" / f"screen-{c['index']}" / "screen.json").write_text(
                    json.dumps({**mq.base_record(c), "result": "no_main", "run": {"run_id": "7"}}))
            p = run("decide", str(t / "rule.json"), str(self.d), str(t / "v"), "--out", str(t / "o"),
                    "--window", str(t / "w.json"))
            self.assertEqual(p.returncode, 0, p.stderr)
            dec = json.loads((t / "o" / "decision.json").read_text())
            self.assertEqual((dec["state"], len(dec["unfinished"])), ("needs_more", 2))
            lines = [json.loads(l) for l in (t / "o" / "qualification.jsonl").read_text().splitlines()]
            self.assertTrue(all("band" in l and "band_index" in l for l in lines))
            self.assertEqual(dec["bands"]["50-499"]["next_start"], 1)

    def test_screen_refuses_a_candidate_outside_the_pinned_prefix(self):
        c = self.band("50-499")[7]
        self.assertNotIn("commit", c)
        with self.assertRaises(SystemExit):
            mq.candidate(self.cands, c["index"])
        self.assertEqual(mq.candidate(self.cands, self.band("50-499")[4]["index"])["band_index"], 4)


# ---- m2-cpp r1: byte for byte ---------------------------------------------------------------------

# sha256 of what build/m2_qualify.py printed and wrote on r1's committed data at origin/main 13115a6,
# before this change (plan's stdout; decide's decision.json and qualification.jsonl)
R1_PLAN_100 = "9efad6816d239b5ae0cd679009b9f7af3679e579242ffa93919cab8e48012c2b"
R1_PLAN_7 = "4f791c4a2582ec28e04d1dd82142d95910cfddc8b2b01622c56c6e55b1630dc3"
R1_DECIDE_EMPTY = "e9346ef87504b921c98d5ecc5fa969ed26c998ed57d0059015c90316e6184041"
R1_DECIDE_WINDOW = ("72a4b5da01ee3f1c37698319e169d179a861e87f054447ac470a619d6461548a",
                    "0537632ea4c6afe8e638b65996abaf1202eab11744e499b84c3aa96ead0e69f7")


class R1Test(unittest.TestCase):
    def run_q(self, *a, env=None):
        return subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), *a], capture_output=True,
                              env=dict(os.environ, GITHUB_RUN_ID="r1-fixture", GITHUB_RUN_ATTEMPT="1", **(env or {})))

    def test_r1_plans_byte_for_byte(self):
        for snap in (str(CPP / "candidates.json"), str(CPP)):
            for count, want in (("100", R1_PLAN_100), ("7", R1_PLAN_7)):
                p = self.run_q("plan", str(CPP / "rule.json"), snap, count, "--prior", str(CPP / "qualification.jsonl"))
                self.assertEqual(p.returncode, 0, p.stderr)
                self.assertEqual(hashlib.sha256(p.stdout).hexdigest(), want, (snap, count))

    def test_r1_decides_byte_for_byte(self):
        with tempfile.TemporaryDirectory() as t:
            t = Path(t)
            (t / "w.json").write_text("[]")
            (t / "v").mkdir()
            p = self.run_q("decide", str(CPP / "rule.json"), str(CPP), str(t / "v"), "--out", str(t / "o"),
                           "--window", str(t / "w.json"), "--prior", str(CPP / "qualification.jsonl"))
            self.assertEqual(p.returncode, 0, p.stderr)
            # the committed verdicts come back unchanged
            self.assertEqual((t / "o" / "qualification.jsonl").read_bytes(), (CPP / "qualification.jsonl").read_bytes())
            self.assertEqual(hashlib.sha256((t / "o" / "decision.json").read_bytes()).hexdigest(), R1_DECIDE_EMPTY)
            # a window of three: one fails a gate, one qualifies on both arches, one never finished
            cands = json.loads((CPP / "candidates.json").read_text())
            w = json.loads(self.run_q("plan", str(CPP / "rule.json"), str(CPP), "3", "--prior",
                                      str(CPP / "qualification.jsonl")).stdout)
            (t / "w3.json").write_text(json.dumps(w))
            a, b, _ = (cands["repos"][x["index"]] for x in w)
            for c, name, res in ((a, f"screen-{a['index']}", "no_main"), (b, f"screen-{b['index']}", "screened")):
                (t / "v3" / name).mkdir(parents=True)
                (t / "v3" / name / "screen.json").write_text(json.dumps(
                    {**mq.base_record(c), "result": res, "tree_sha256": "ab", "run": {"run_id": "r1-fixture"}}))
            for arch in R1["arches"]:
                (t / "v3" / f"build-{b['index']}-{arch}").mkdir(parents=True)
                (t / "v3" / f"build-{b['index']}-{arch}" / "verdict.json").write_text(json.dumps(
                    {**mq.base_record(b), "arch": arch, "result": "qualifies", "run": {"run_id": "r1-fixture"}}))
            p = self.run_q("decide", str(CPP / "rule.json"), str(CPP / "candidates.json"), str(t / "v3"),
                           "--out", str(t / "o3"), "--window", str(t / "w3.json"), "--prior",
                           str(CPP / "qualification.jsonl"))
            self.assertEqual(p.returncode, 0, p.stderr)
            got = tuple(hashlib.sha256((t / "o3" / f).read_bytes()).hexdigest()
                        for f in ("decision.json", "qualification.jsonl"))
            self.assertEqual(got, R1_DECIDE_WINDOW)

    def test_r1_keeps_cpp7_and_its_cutoffs(self):
        self.assertEqual(mq.license_gate(R1), "cpp7")
        self.assertNotIn("license_gate", R1)
        self.assertNotIn("popularity_strata", R1)
        self.assertIs(mq.effective_rule(R1), R1)  # no large-repository budgets: the rule as written
        self.assertEqual(R1["candidates"]["created_on_or_after"], "2026-01-01T00:00:00Z")
        # CPP-7's gate on a copyleft tree: its verdict
        with tempfile.TemporaryDirectory() as t:
            (Path(t) / "COPYING").write_text(tq.GPL)
            self.assertEqual(mq.project_licences(R1, t, ["COPYING"])[0], "license_scan_failed")

    def test_the_readme_names_the_commit_r1_reproduces_at(self):
        text = (ROOT / "corpus" / "m2-cpp" / "README.md").read_text()
        self.assertIn("r1's verdicts reproduce at commit `60c4a1d`", text)


# ---- the screen of an open rule ------------------------------------------------------------------

class OpenScreenTest(tq.RepoCase):
    def screen(self, rule, name, files, date="2010-03-01T00:00:00+00:00", **kw):
        head = tq.make_repo(self.base, name, files, date=date)
        c = {**tq.cand(0, name, head, created="2009-12-01T00:00:00Z", **kw), "band": "50-499", "band_index": 0}
        return mq.screen(mq.effective_rule(rule), c, str(self.out / name), str(self.work), str(self.out / f"{name}-tree"))

    def test_no_cutoff_but_the_dates_are_recorded(self):
        v = self.screen(RULE, "old", {"main.cpp": tq.MAIN, "LICENSE": tq.MIT})
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["repo_created_at"], "2009-12-01T00:00:00Z")
        self.assertEqual(v["root_commit_at"], "2010-03-01T00:00:00Z")
        self.assertEqual((v["band"], v["band_index"]), ("50-499", 0))
        # the same tree under r1's cutoffs
        self.assertEqual(self.screen(R1, "old-r1", {"main.cpp": tq.MAIN, "LICENSE": tq.MIT})["result"],
                         "created_before_cutoff")

    def test_the_rules_gate_decides_the_licence(self):
        files = {"main.cpp": tq.MAIN, "LICENSE": tq.MIT, "third_party/g/COPYING": tq.GPL}
        v = self.screen(RULE, "gpl", files, lic="GPL-3.0")
        self.assertEqual(v["result"], "screened", v)
        cpp7 = {k: v for k, v in RULE.items() if k != "license_gate"}
        cpp7["candidates"] = {**RULE["candidates"], "licenses": R1["candidates"]["licenses"]}
        self.assertEqual(self.screen(cpp7, "gpl-cpp7", files)["result"], "license_scan_failed")

    def test_github_osi_never_reads_a_licence_text(self):
        # owner, 2026-12-22: the text gate is dropped. An OSI id GitHub detected passes whatever the
        # tree's licence files say; every one of them is recorded and copied to ship with the corpus
        files = {"main.cpp": tq.MAIN, "LICENSE.txt": GODOT, "LICENSES/vendor/cel.dev/expr/LICENSE": KUBERNETES,
                 "thirdparty/x/LICENSE": "no known licence text\n"}
        v = self.screen(RULE, "odd", files)
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["license_files"], sorted(k for k in files if k != "main.cpp"))
        for rel in v["license_files"]:
            self.assertEqual((self.out / "odd" / rel).read_text(), files[rel])
        self.assertNotIn("license_record", v)

    def test_a_licence_github_did_not_identify_is_refused_before_the_clone(self):
        # NOASSERTION (GitHub's `other`) is in the snapshots, so the rule lists it; the gate refuses it.
        # The repository does not exist: a verdict here means nothing was fetched
        self.assertIn("NOASSERTION", RULE["candidates"]["licenses"].values())
        for lic in ("NOASSERTION", "BSD-4-Clause", "CC-BY-SA-4.0", None, ""):
            c = {**tq.cand(0, "absent", "f" * 40, lic=lic), "band": "50-499", "band_index": 0}
            v = mq.screen(RULE, c, str(self.out), str(self.work))
            self.assertEqual((v["result"], mq.kind(v["result"])), ("license_not_osi", "candidate"), lic)
            self.assertNotIn("root_commits", v)
        # an id is OSI because this list says so: a rule cannot admit another by naming it
        rule = {**RULE, "candidates": {**RULE["candidates"], "licenses": {"cc0-1.0": "CC0-1.0", "mit": "MIT"}}}
        self.assertEqual(mq.license_refused(rule, {"license": "CC0-1.0"}), "license_not_osi")
        self.assertIsNone(mq.license_refused(rule, {"license": "MIT"}))
        self.assertEqual(mq.license_refused(rule, {"license": "ISC"}), "license_not_osi")

    def test_a_project_without_a_licence_file_is_refused(self):
        self.assertEqual(self.screen(RULE, "bare", {"main.cpp": tq.MAIN})["result"], "no_license_text")
        # a NOTICE is attribution, by its name: no licence file
        self.assertEqual(self.screen(RULE, "notice", {"main.cpp": tq.MAIN, "NOTICE": "Example\n"})["result"],
                         "no_license_text")

    def test_every_open_rule_names_github_osi_and_none_keeps_a_text_gate(self):
        for corpus in OPEN_RULES:
            rule = json.loads((ROOT / "selection" / corpus / "rule.json").read_text())
            self.assertEqual(mq.license_gate(rule), "github-osi", corpus)
            self.assertEqual(rule["candidates"]["licenses"], mq.GITHUB_OSI_LICENSES, corpus)
            mq.check_rule(rule)
        with self.assertRaises(SystemExit):  # the dropped gate is no longer a gate
            mq.license_gate({"license_gate": "osi-v1"})
        self.assertFalse(set(mq.GITHUB_OSI_LICENSES) & set(mq.GITHUB_NOT_OSI))

    def test_m2_d21s_manifest_licence_is_refused_under_github_osi(self):
        with self.assertRaises(SystemExit) as e:
            mq.check_rule({**RULE, "manifest_license": ["NOASSERTION"]})
        self.assertIn("M2-D21", str(e.exception))
        mq.check_rule({**R1, "manifest_license": ["NOASSERTION"]})  # cpp7: not this gate's question
        mq.check_rule(RULE)
        with self.assertRaises(SystemExit):  # M2-D23's cap
            mq.check_rule({**RULE, "candidates": {**RULE["candidates"], "max_size_kb": 2097153}})

    def test_a_candidate_over_its_screen_budget_gets_a_verdict(self):
        tq.make_repo(self.base, "slow", {"main.cpp": tq.MAIN, "LICENSE": tq.MIT})
        rule = copy.deepcopy(RULE)
        rule["budget_s"]["screen"] = 0
        c = {**tq.cand(0, "slow", "f" * 40), "band": "50-499", "band_index": 0}
        v = mq.screen(rule, c, str(self.out), str(self.work))
        self.assertEqual((v["result"], mq.kind(v["result"]), v["budget"]), ("budget_exceeded", "candidate", "screen"))
        # the committed record keeps which budget ran out and in which screen stage
        a, s = mq.attempt_of(rule, {"repos": [c]}, 0, v, {}, {"run_id": "1"})
        rec = mq.fold(rule, None, 0, a, s, {"repos": [c]})
        self.assertEqual((rec["result"], rec["final"]), ("budget_exceeded", True))
        self.assertEqual((rec["attempts"][-1]["budget"], rec["attempts"][-1]["budget_stage"]), ("screen", v["stage"]))
        # r1's rule: the same failure stays an infrastructure attempt, as r1 recorded it
        r1 = copy.deepcopy(R1)
        r1["budget_s"]["screen"] = 0
        v = mq.screen(r1, tq.cand(0, "slow", "f" * 40), str(self.out), str(self.work))
        self.assertEqual(v["result"], "root_fetch_failed")
        # a fetch that fails inside the budget is still infrastructure under an open rule
        v = mq.screen(RULE, {**tq.cand(0, "slow", "f" * 40), "band": "50-499", "band_index": 0},
                      str(self.out), str(self.work))
        self.assertEqual(v["result"], "root_fetch_failed")


# ---- the licence files of dependencies ------------------------------------------------------------

class DependencyLicenceTest(unittest.TestCase):
    def tree(self, files):
        t = Path(self.tmp.name)
        for rel, text in files.items():
            (t / rel).parent.mkdir(parents=True, exist_ok=True)
            (t / rel).write_text(text)
        return str(t)

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()

    def tearDown(self):
        self.tmp.cleanup()

    def test_every_dependencys_licence_files_are_recorded_unclassified(self):
        src = self.tree({"vendor/a/LICENSE": "no known licence text\n", "vendor/b/COPYING": tq.GPL,
                         "vendor/b/v2/LICENSE": tq.MIT, "LICENSE": tq.MIT})
        deps = {"a": "vendor/a", "b": "vendor/b", "b/v2": "vendor/b/v2"}
        result, missing, rec = mq.dependency_licenses(RULE, src, deps)
        self.assertEqual((result, missing), (None, []))
        # each file is its nearest dependency's: b/v2's licence is not b's
        self.assertEqual(rec, {"dependencies": {
            "a": {"dir": "vendor/a", "files": ["vendor/a/LICENSE"]},
            "b": {"dir": "vendor/b", "files": ["vendor/b/COPYING"]},
            "b/v2": {"dir": "vendor/b/v2", "files": ["vendor/b/v2/LICENSE"]}}, "outside_every_dependency": []})

    def test_a_dependency_without_a_licence_file_is_refused(self):
        # owner, 2026-12-22: discarded; a manifest's licence field is never accepted in its place
        src = self.tree({"vendor/a/LICENSE": tq.MIT, "vendor/n/Cargo.toml": 'license = "MIT"\n',
                         "vendor/o/NOTICE": "Example\n"})
        result, missing, rec = mq.dependency_licenses(
            RULE, src, {"a": "vendor/a", "n": "vendor/n", "o": "vendor/o"})
        self.assertEqual((result, missing), ("dependency_license_missing", ["n", "o"]))
        self.assertEqual(rec["dependencies"]["n"]["files"], [])
        # a nested dependency's licence is not its parent's
        src = self.tree({"vendor/p/x.go": "", "vendor/p/v2/LICENSE": tq.MIT})
        self.assertEqual(mq.dependency_licenses(RULE, src, {"p": "vendor/p", "p/v2": "vendor/p/v2"})[:2],
                         ("dependency_license_missing", ["p"]))

    def test_a_fetched_licence_file_of_no_dependency_is_recorded(self):
        src = self.tree({"vendor/a/LICENSE": tq.MIT, "vendor/LICENSE.stray": tq.MIT})
        result, missing, rec = mq.dependency_licenses(RULE, src, {"a": "vendor/a"}, within="vendor")
        self.assertEqual((result, missing, rec["outside_every_dependency"]), (None, [], ["vendor/LICENSE.stray"]))

    def test_only_a_github_osi_rule_uses_it(self):
        with self.assertRaises(SystemExit):
            mq.dependency_licenses(R1, self.tree({}), {})

    def test_the_record_is_kept_by_decide(self):
        c = tq.cand(0, "r0", "c" * 40)
        s = {**mq.base_record(c), "result": "screened", "dependency_license_record": {"dependencies": {}}}
        rec = mq.fold(RULE, None, 0, {"run_id": "1", "result": "no_main", "kind": "candidate"}, s, {"repos": [c]})
        self.assertEqual(rec["dependency_license_record"], {"dependencies": {}})


# ---- large repositories (M2-D23) and the workflows' timeouts ---------------------------------------

def workflow_rules():
    """(workflow, its rule, the yaml) for every qualify-m2-* workflow whose rule is committed."""
    import yaml
    out = []
    for p in sorted(WORKFLOWS.glob("qualify-m2-*.yml")):
        wf = yaml.safe_load(p.read_text())
        rule = ROOT / wf["env"]["RULE"]
        out.append((p.name, json.loads(rule.read_text()), wf))
    return out


def timeout_problems(name, rule, wf):
    """Why `wf`'s job timeouts do not hold `rule`'s effective budgets (shared driver steps only)."""
    text = json.dumps(wf)
    jobs, bad = wf["jobs"], []
    for job, j in jobs.items():
        if j.get("timeout-minutes", 360) * 60 > HOSTED_JOB_LIMIT_S:
            bad.append(f"{name} {job}: timeout-minutes {j['timeout-minutes']} is past a hosted job's 6 hours")
    r = mq.effective_rule(rule)
    if "build/m2_qualify.py screen " in text and mq.screen_job_seconds(r) > jobs["screen"]["timeout-minutes"] * 60:
        bad.append(f"{name} screen: {mq.screen_job_seconds(r)} s of budget, timeout {jobs['screen']['timeout-minutes']} min")
    if "build/m2_qualify.py build " in text and mq.build_job_seconds(r) > jobs["build"]["timeout-minutes"] * 60:
        bad.append(f"{name} build: {mq.build_job_seconds(r)} s of budget, timeout {jobs['build']['timeout-minutes']} min")
    return bad


class BudgetTest(unittest.TestCase):
    def test_large_repository_budgets_replace_the_rules_budgets(self):
        big = {"budget_s": {**R1["budget_s"], "screen": 5400, "build": 2000}, "max_build_output_bytes": 8 << 30,
               "max_build_output_files": 400000, "status": "proposed"}
        r = mq.effective_rule({**RULE, "large_repository_budgets": big})
        self.assertEqual((r["budget_s"]["screen"], r["budget_s"]["build"], r["max_build_output_bytes"],
                          r["max_build_output_files"]), (5400, 2000, 8 << 30, 400000))
        self.assertEqual(RULE["budget_s"]["screen"], R1["budget_s"]["screen"])  # the rule itself is unchanged
        with self.assertRaises(SystemExit):  # a budget only one of them names is not ignored
            mq.effective_rule({**RULE, "large_repository_budgets": {**big, "budget_s": {**big["budget_s"], "clone": 1}}})
        short = {k: v for k, v in big["budget_s"].items() if k != "pack"}
        with self.assertRaises(SystemExit):  # nor half applied
            mq.effective_rule({**RULE, "large_repository_budgets": {**big, "budget_s": short}})

    def test_every_qualify_m2_workflow_holds_its_rules_budgets(self):
        found = workflow_rules()
        self.assertIn("qualify-m2-cpp.yml", [n for n, _, _ in found])
        for name, rule, wf in found:
            self.assertEqual(timeout_problems(name, rule, wf), [], name)

    def test_the_check_fails_when_a_budget_drifts(self):
        name, rule, wf = next(x for x in workflow_rules() if x[0] == "qualify-m2-cpp.yml")
        r = copy.deepcopy(rule)
        r["budget_s"]["build"] += 600
        self.assertTrue(any("build:" in b for b in timeout_problems(name, r, wf)))
        r = {**rule, "large_repository_budgets": {"budget_s": {**rule["budget_s"], "screen": 5400},
                                                  "max_build_output_bytes": 1, "max_build_output_files": 1}}
        self.assertTrue(any("screen:" in b for b in timeout_problems(name, r, wf)))
        w = copy.deepcopy(wf)
        w["jobs"]["build"]["timeout-minutes"] = 400
        self.assertTrue(any("6 hours" in b for b in timeout_problems(name, rule, w)))


# ---- the workflows -------------------------------------------------------------------------------

class WorkflowLockTest(unittest.TestCase):
    def test_every_qualify_m2_workflow_takes_the_one_lock(self):
        import yaml
        names = []
        for p in sorted(WORKFLOWS.glob("qualify-m2-*.yml")):
            wf = yaml.safe_load(p.read_text())
            names.append(p.name)
            self.assertEqual(wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False}, p.name)
            plan = wf["jobs"]["plan"]["steps"][-1]["run"]
            # and plan refuses while any other one is in progress (a run outside the lock included)
            self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", plan, p.name)
            # its own workflow too, minus this run alone: an older run dispatched from a ref whose
            # workflow predates the lock holds another group and may still be building
            self.assertNotIn("&& continue", plan, p.name)
            self.assertIn("select(.databaseId != $GITHUB_RUN_ID)", plan, p.name)
        self.assertGreaterEqual(len(names), 2)

    def test_the_shared_driver_reads_the_snapshot_directory(self):
        import yaml
        for name in ("qualify-m2-cpp.yml", "qualify-m2-c.yml"):
            text = (WORKFLOWS / name).read_text()
            wf = yaml.safe_load(text)
            corpus = name[len("qualify-"):-len(".yml")]
            self.assertEqual(wf["env"]["SNAPSHOT"], f"selection/{corpus}")
            self.assertNotIn("CANDIDATES", text)
            for cmd in ("plan", "screen", "build", "decide"):
                self.assertRegex(text, rf'build/m2_qualify\.py {cmd} "\$RULE" "\$SNAPSHOT"')

    def test_a_sweep_waits_for_every_qualify_m2_workflow(self):
        sweep = (WORKFLOWS / "sweep.yml").read_text()
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", sweep)
        self.assertNotRegex(sweep, r"--workflow qualify-m2-[a-z0-9-]+\.yml")


if __name__ == "__main__":
    unittest.main()
