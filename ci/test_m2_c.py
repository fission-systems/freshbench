"""m2-c: what the C corpus adds to the M2 qualification (docs/rfc-m2-corpus.md 6.1;
selection/m2-c/rule.json).

The rule keys m2-c sets and C++ does not (`license_gate: github-osi`, `require_main: false`,
`require_build_system`, `count: prepare`, `exclude_fingerprints`, `relocation_sections`, `status: proposed`), the
FB_C_RELOC_TRUTH switch of build/fbcc.py, ELF32 in build/fb_postbuild.py, the committed rule and
open candidate snapshot, and the workflows. Offline, with ci/test_m2_qualify.py's
stubs (local git repositories over file://, a stub docker and a stub freshbench).
"""
import contextlib
import importlib.util
import io
import json
import math
import os
import statistics
import re
import shutil
import stat
import struct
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


tq = load(ROOT / "ci" / "test_m2_qualify.py", "m2c_test_m2_qualify")  # stubs and helpers
mq, en, L = tq.mq, tq.en, tq.mq.m2_license
SEL = ROOT / "selection" / "m2-c"
RULE = json.loads((SEL / "rule.json").read_text())


def pre_scope(rule):
    """The rule with the window values the owner's candidate-scope decisions of 2026-12-21 superseded
    (kept in the rule under `superseded`). The qualification code does not read the open rule yet (no
    cutoff keys, the OSI keys and `other`, the compressed snapshot, the band-aware plan: the follow-ups
    in corpus/m2-c/README.md), so its screen is exercised with these window values. The licence gate
    is the rule's own, github-osi."""
    old = rule["superseded"]["values"]
    r = json.loads(json.dumps(rule))
    r["candidates"]["created_on_or_after"] = old["candidates.created_on_or_after"]
    r["candidates"]["licenses"] = {v.lower(): v for v in old["candidates.licenses"]}
    r["root_commit_on_or_after"] = old["root_commit_on_or_after"]
    return r


PRE = pre_scope(RULE)
CPP_RULE = tq.RULE
ALLOWED = set(RULE["candidates"]["licenses"].values())
MAKE = {"Makefile": "all:\n"}
CFILE = "int f(int x)\n{\n    return x + 1;\n}\n"


def elf32(sections):
    """A minimal ELF32 little-endian file whose section headers name `sections`."""
    names = b"\0" + b"".join(s.encode() + b"\0" for s in sections + [".shstrtab"])
    shoff = 52 + len(names)
    hdrs = [b"\0" * 40]
    pos = 1
    for s in sections + [".shstrtab"]:
        off = 52 if s == ".shstrtab" else 0
        size = len(names) if s == ".shstrtab" else 0
        hdrs.append(struct.pack("<IIIIIIIIII", pos, 1, 0, 0, off, size, 0, 0, 1, 0))
        pos += len(s) + 1
    ident = b"\x7fELF" + bytes([1, 1, 1]) + b"\0" * 9
    eh = ident + struct.pack("<HHIIIIIHHHHHH", 2, 0x03, 1, 0, 0, shoff, 0, 52, 0, 0, 40,
                             len(hdrs), len(hdrs) - 1)
    return eh + names + b"".join(hdrs)


# ---- the rule -----------------------------------------------------------------------------------

class RuleTest(unittest.TestCase):
    def test_the_rule_is_decided_and_a_proposed_one_is_refused(self):
        self.assertEqual(RULE["status"], "decided")
        self.assertEqual(RULE["corpus"], "m2-c")
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "r.json").write_text(json.dumps({**RULE, "status": "proposed"}))
            with self.assertRaises(SystemExit) as e:
                mq.main(["plan", str(Path(d) / "r.json"), str(SEL), "3"])
        self.assertIn("proposed", str(e.exception))
        # the committed rule opens a window on the committed open snapshot (#289: an open rule reads
        # only an audited open snapshot), one candidate per popularity band in hash order
        with contextlib.redirect_stdout(io.StringIO()) as out:
            mq.main(["plan", str(SEL / "rule.json"), str(SEL), "3"])
        w = json.loads(out.getvalue())
        bands = [b["name"] for b in RULE["popularity_strata"]["bands"]]
        self.assertEqual([x["band"] for x in w], bands)
        rows = mq.load_candidates(str(SEL), mq.effective_rule(mq.check_rule(RULE)))["repos"]
        for x in w:
            r = rows[x["index"]]
            self.assertEqual((r["full_name"], r["band"], r["band_index"]), (x["repo"], x["band"], 0))

    def test_osi_licences_by_their_github_keys(self):
        # decided 2026-12-21 (every OSI-approved licence and other): GitHub's licence keys whose SPDX id
        # is OSI-approved, replacing M1's 27 ids; BSD-3-Clause-Clear, which M1's set had, is not OSI-approved
        m1 = load(ROOT / "selection" / "enumerate.py", "m1_enumerate").OSI_SPDX
        self.assertEqual(ALLOWED - {"NOASSERTION"} - m1, {"AFL-3.0", "BlueOak-1.0.0", "BSD-2-Clause-Patent", "CECILL-2.1",
                                                          "CERN-OHL-P-2.0", "CERN-OHL-S-2.0", "CERN-OHL-W-2.0", "EUPL-1.1",
                                                          "LPPL-1.3c", "MS-RL", "OFL-1.1", "PostgreSQL"})
        self.assertEqual(m1 - ALLOWED, {"CDDL-1.0", "BSD-3-Clause-Clear"})
        for key, spdx in RULE["candidates"]["licenses"].items():
            self.assertEqual(key, "other" if spdx == "NOASSERTION" else spdx.lower(), key)
        self.assertEqual(RULE["candidates"]["github_language"], "C")

    def test_window_matrix_and_gates(self):
        self.assertEqual(RULE["arches"], ["x86_64", "i686", "aarch64", "armv7"])
        self.assertEqual((RULE["compilers"], RULE["configs"]), (["gcc", "clang"], ["O0", "O2", "Os"]))
        self.assertEqual(RULE["relocation_sections"], {"x86_64": ".rela.text", "i686": ".rel.text",
                                                       "aarch64": ".rela.text", "armv7": ".rel.text"})
        self.assertEqual((RULE["o0_min_eligible_functions"], RULE["max_rows_per_project_build"]), (300, 300))
        self.assertEqual((RULE["license_gate"], RULE["require_main"], RULE["count"]), ("github-osi", False, "prepare"))
        self.assertIs(RULE["exclude_prebuilt"], True)  # M2-D28
        self.assertIs(RULE["require_build_system"], True)  # M2-D29
        self.assertNotIn("c_relocations", RULE)  # the m2-c image itself sets FB_C_RELOC_TRUTH
        self.assertEqual(RULE["max_infrastructure_attempts"], CPP_RULE["max_infrastructure_attempts"])

    def test_the_fingerprint_exclusions_are_committed_lists(self):
        for rel in RULE["exclude_fingerprints"]:
            v = json.loads((ROOT / rel).read_text())
            self.assertTrue(v and all(isinstance(x, str) for x in v), rel)
        with tempfile.TemporaryDirectory() as d:
            p = mq.exclusions(RULE, os.path.join(d, "x.json"))
            got = json.loads(Path(p).read_text())
            self.assertEqual(got, sorted(set(got)))
            self.assertIsNone(mq.exclusions(CPP_RULE, os.path.join(d, "y.json")))
            with self.assertRaises(RuntimeError):
                bad = Path(d) / "bad.json"
                bad.write_text('{"not": "a list"}')
                mq.exclusions({"exclude_fingerprints": [str(bad)]}, os.path.join(d, "z.json"))

    def test_unknown_rule_values_are_refused(self):
        c = tq.cand(0, "p", "c" * 40)
        with self.assertRaises(SystemExit):
            mq.screen({**PRE, "license_gate": "anything"}, c, "/nonexistent", "/nonexistent")
        with self.assertRaises(SystemExit):
            mq.reloc_section({**RULE, "relocation_sections": {"x86_64": ".rela.text"}}, "armv7")
        self.assertEqual(mq.reloc_section(CPP_RULE, "aarch64"), ".rela.text")


class SnapshotTest(unittest.TestCase):
    """The committed candidate snapshot (selection/enumerate_created.py): generated, never hand-edited."""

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
        # owner, 2026-12-28: 50-499 keeps its 4 qualifiers, its other 6 places go to the other bands
        mq.check_rule(RULE)
        self.assertEqual(mq.shares(RULE), {'50-499': 4, '500-4999': 13, '>=5000': 13})
        self.assertEqual(s["pin_prefix"]["per_band"], {k: s["pin_prefix"]["multiple"] * v
                                                       for k, v in s["share"]["per_band"].items()})
        self.assertEqual(RULE["strata"]["reference_build"], {'config': 'O0', 'arch': 'x86_64', 'compiler': 'gcc'})
        self.assertNotIn("open_decisions", RULE)

    def test_the_size_strata_are_decided_from_m1(self):
        s = RULE["strata"]
        self.assertTrue(s["status"].startswith("decided"), s["status"])
        self.assertEqual((s["reserve"], "min_projects_per_band" in s), (0, False))
        self.assertEqual((s["sample_rule"], RULE["sample_rule"], s["row_cap_by_function_band"]),
                         ("m2-c-sample-v2", "m2-c-sample-v2", True))
        self.assertEqual(set(s["required_before_preparation"]),
                         {"row_cap_by_function_band", "sample_rule", "m1_fingerprints"})
        # RFC 6.3: the quartiles of the per-project medians, each to the nearest power of two
        medians = s["size_bands_measured"]["per_project_median_project_code_bytes"]
        self.assertEqual(len(medians), 20)
        a, b, c = (2 ** round(math.log2(q)) for q in statistics.quantiles(medians, n=4, method="inclusive"))
        self.assertEqual(s["size_bands"], [["small", 0, a - 1], ["medium", a, b - 1], ["large", b, c - 1],
                                           ["huge", c, None]])

    def test_the_large_repository_budgets_are_decided_from_a_measurement(self):
        big = RULE["large_repository_budgets"]
        self.assertTrue(big["status"].startswith("decided"), big["status"])
        self.assertEqual(big["measured"]["run"], 51357864778)
        for stage, seconds in big["measured"]["max_s"].items():
            if stage in big["budget_s"]:
                self.assertGreaterEqual(big["budget_s"][stage], 1.5 * seconds, stage)

    def test_the_snapshot_is_the_rules_window(self):
        # the open rule: no cutoff, OSI licences and other, star bands, a pinned prefix per band
        sel = str(SEL)
        self.assertEqual(en.audit_open(RULE, sel), [])
        head, rows = en.load_open(sel)
        self.assertEqual(head["corpus"], "m2-c")
        self.assertEqual(RULE["snapshot"]["files"], {k: v["sha256"] for k, v in head["files"].items()})
        self.assertEqual((RULE["snapshot"]["taken"], RULE["snapshot"]["candidates"]), (head["snapshot"], head["count"]))
        self.assertTrue(all(r["language"] == "C" for r in rows["candidates.jsonl.gz"]))
        self.assertEqual(head["counts"]["incomplete_results"], 0)
        # a slice whose pages held fewer results than its total_count is recorded, never hidden
        leaves = [q for q in rows["queries.jsonl.gz"] if q.get("leaf")]
        self.assertEqual(head["counts"]["search_shortfall"], sum(q["shortfall"] for q in leaves))
        # the committed verdicts are ones the next window can read: each of a candidate of this
        # snapshot, once, with the run that reached it
        rule, cands = mq.rule_and_candidates(str(SEL / "rule.json"), sel)
        prior = mq.prior_verdicts(os.path.join(sel, "qualification.jsonl"), cands)
        self.assertTrue(prior)
        self.assertTrue(all(r["attempts"] and all(a.get("run_id") for a in r["attempts"]) for r in prior.values()))


# ---- the licence gate -----------------------------------------------------------------------------

class CppGateTest(unittest.TestCase):
    def test_the_cpp_gate_is_unchanged(self):
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "COPYING").write_text(tq.GPL)
            self.assertEqual(L.scan(d, ["COPYING"], set(CPP_RULE["candidates"]["licenses"].values())),
                             ["COPYING:nonpermissive-GPL"])


class ScreenTest(tq.RepoCase):
    def screen(self, name, files, rule=PRE, **kw):
        head = tq.make_repo(self.base, name, files)
        return mq.screen(rule, tq.cand(0, name, head, **kw), str(self.out / name), str(self.work),
                         str(self.out / f"{name}-tree"))

    def test_a_copyleft_library_without_main_is_screened(self):
        v = self.screen("lib", {"src/lib.c": CFILE, "COPYING": tq.GPL, **MAKE}, lic="GPL-3.0")
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["license"], v["license_files"]), ("GPL-3.0", ["COPYING"]))
        self.assertTrue(v["tree_sha256"])
        # the C++ rule's main gate is still there
        self.assertEqual(self.screen("lib2", {"src/lib.c": CFILE, "LICENSE": tq.MIT}, rule=CPP_RULE)["result"],
                         "no_main")

    def test_a_project_without_a_build_system_is_refused_before_the_build_jobs(self):
        # 37 of the 64 C projects and 20 of the 64 C++ ones of the measurements (runs 51084901757 and
        # 51060180970) took a job per architecture to say so
        rule = {**PRE, "require_build_system": True}
        files = {"src/lib.c": CFILE, "LICENSE": tq.MIT}
        v = self.screen("nobuild", files, rule=rule)
        self.assertEqual((v["result"], mq.kind(v["result"])), ("no_build_system", "candidate"))
        self.assertFalse((self.out / "nobuild-tree" / "src.tar.gz").exists())
        self.assertEqual(self.screen("sub", {**files, "src/Makefile": "all:\n"}, rule=rule)["result"], "no_build_system")
        self.assertEqual(self.screen("make", {**files, "GNUmakefile": "all:\n"}, rule=rule)["result"], "screened")
        self.assertEqual(self.screen("nokey", files, rule={**PRE, "require_build_system": False})["result"], "screened")

    def test_licence_verdicts(self):
        self.assertEqual(self.screen("other", {"a.c": CFILE, "LICENSE": tq.MIT}, lic="NOASSERTION")["result"],
                         "license_not_osi")
        # github-osi reads no licence text: a closed licence on vendored code is not detected (the
        # documented limitation), and its file is recorded and shipped
        v = self.screen("sspl", {"a.c": CFILE, "LICENSE": tq.MIT, "third_party/db/LICENSE": "SSPL\n", **MAKE})
        self.assertEqual((v["result"], v["license_files"]), ("screened", ["LICENSE", "third_party/db/LICENSE"]))
        self.assertEqual(self.screen("bare", {"a.c": CFILE, **MAKE})["result"], "no_license_text")
        self.assertEqual(self.screen("old", {"a.c": CFILE, "LICENSE": tq.MIT}, created="2025-10-02T23:59:59Z")["result"],
                         "created_before_cutoff")

    def test_the_main_gate_reads_the_rules_extensions(self):
        d = self.work / "m"
        (d / "src").mkdir(parents=True)
        (d / "src" / "main.c").write_text("int main(void) { return 0; }\n")
        self.assertFalse(mq.has_main(str(d)))
        self.assertTrue(mq.has_main(str(d), [".c"]))
        rule = {**PRE, "require_main": True, "main_extensions": [".c"]}
        self.assertEqual(self.screen("withmain", {"main.c": tq.MAIN, "LICENSE": tq.MIT, **MAKE}, rule=rule)["result"],
                         "screened")
        self.assertEqual(self.screen("nomain", {"lib.c": CFILE, "LICENSE": tq.MIT}, rule=rule)["result"], "no_main")


# ---- builds: M1's prepare count and the ELF32 relocation section --------------------------------

FAKE_PREPARE = r'''#!/usr/bin/env python3
import json, os, sys
a = sys.argv[1:]
with open(os.environ["FAKE_PREPARE_LOG"], "a") as f:
    f.write(json.dumps(a) + "\n")
assert a[0] == "prepare", a
opt = {}
i = 1
while i < len(a):
    if a[i] == "--count-only":
        opt["--count-only"] = True; i += 1
    else:
        opt[a[i]] = a[i + 1]; i += 2
key = opt["--only"]
link = os.path.join(opt["--builds"], key)
# the count must read the runner's snapshot, never the build's /out
if not os.path.islink(link) or "/snap/" not in os.readlink(link) or not os.path.isfile(os.path.join(link, "build.json")):
    sys.exit("counted something that is not the runner's snapshot")
if os.environ.get("FAKE_PREPARE_FAIL"):
    sys.exit("prepare failed")
n = int(os.environ.get("FAKE_ROWS_" + os.path.basename(os.readlink(link)).replace("-", "_"), os.environ["FAKE_ROWS"]))
os.makedirs(opt["--out"], exist_ok=True)
rec = {} if os.environ.get("FAKE_PREPARE_EMPTY") else {key: {"eligible": n, "stats": {"eligible": n}}}
json.dump({"builds": rec}, open(os.path.join(opt["--out"], "prepare_summary.json"), "w"))
'''


class BuildTest(tq.BuildBase):
    def setUp(self):
        super().setUp()
        t = Path(self.tmp.name)
        (t / "freshbench").write_text(FAKE_PREPARE)
        (t / "rel32.elf").write_bytes(elf32([".text", ".rel.text"]))
        (t / "norel32.elf").write_bytes(elf32([".text"]))
        self.plog = t / "prepare.log"
        os.environ.update(FAKE_PREPARE_LOG=str(self.plog), FAKE_ROWS="300", FAKE_ELF=str(t / "rel32.elf"))

    def build(self, arch="i686", rule=RULE, sha=None, subs=("vendor/x",)):
        self.n = getattr(self, "n", 0) + 1
        out, work = self.out / f"job{self.n}", self.work / f"job{self.n}"
        return mq.build(rule, tq.cand(0, "p", "c" * 40), arch, str(out), str(work), str(self.tree),
                        sha or self.sha, list(subs))

    def prepares(self):
        return [json.loads(l) for l in self.plog.read_text().splitlines()] if self.plog.exists() else []

    def test_an_elf32_build_with_rel_text_qualifies_on_m1s_count(self):
        v = self.build()
        self.assertEqual(v["result"], "qualifies", v)
        self.assertEqual(sorted(v["builds"]), sorted(f"i686-{c}-{o}" for c in ("gcc", "clang") for o in ("O0", "O2", "Os")))
        self.assertEqual(v["builds"]["i686-gcc-O0"]["eligible"], 300)
        calls = self.prepares()
        self.assertEqual(len(calls), 2)  # one count per O0 build
        for c, key in zip(calls, ("gcc-O0", "clang-O0")):
            self.assertEqual(c[c.index("--only") + 1], key)
            self.assertEqual(c[c.index("--project") + 1], "owner__p")
            self.assertEqual(c[c.index("--select") + 1], "300")
            self.assertEqual(c[c.index("--submodules") + 1], "vendor/x")
            self.assertIn("--count-only", c)
            exc = json.loads(Path(c[c.index("--exclude") + 1]).read_text())
            self.assertEqual(len(exc), len(json.loads((ROOT / RULE["exclude_fingerprints"][0]).read_text())))

    def test_the_relocation_section_is_the_arches(self):
        os.environ["FAKE_ELF"] = str(Path(self.tmp.name) / "norel32.elf")
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("no_rela_text", "i686-gcc-O0"))
        os.environ["FAKE_ELF"] = str(Path(self.tmp.name) / "rela.elf")  # ELF64 .rela.text is not i686's
        self.assertEqual(self.build("armv7")["result"], "no_rela_text")
        self.assertEqual(self.build("x86_64")["result"], "qualifies")
        os.environ["FAKE_ELF"] = str(Path(self.tmp.name) / "rel32.elf")
        self.assertEqual(self.build("x86_64")["result"], "no_rela_text")

    def test_the_minimum_is_inclusive_and_a_count_failure_is_infrastructure(self):
        os.environ["FAKE_ROWS_i686_clang_O0"] = "299"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("too_few_functions", "i686-clang-O0"))
        os.environ.pop("FAKE_ROWS_i686_clang_O0")
        for env in ("FAKE_PREPARE_FAIL", "FAKE_PREPARE_EMPTY"):
            os.environ[env] = "1"
            v = self.build()
            self.assertEqual((v["result"], mq.kind(v["result"])), ("count_failed", "infrastructure"), env)
            os.environ.pop(env)

    def test_no_submodules_no_flag(self):
        self.assertEqual(self.build(subs=())["result"], "qualifies")
        self.assertNotIn("--submodules", self.prepares()[-1])

    def test_the_build_job_fits_its_timeout(self):
        import yaml
        wf = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-c.yml").read_text())
        b = RULE["budget_s"]
        builds = len(RULE["compilers"]) * len(RULE["configs"])
        worst = builds * (b["build"] + 120) + len(RULE["compilers"]) * b["count"] + builds * b["strip"] \
            + b["pack"] + b["build_job_overhead"]
        self.assertLessEqual(worst, wf["jobs"]["build"]["timeout-minutes"] * 60)


class DecideTest(unittest.TestCase):
    def test_any_of_four_arches_failing_a_gate_decides(self):
        c = {"repos": [tq.cand(0, "p", "c" * 40)]}
        s = {"result": "screened"}
        run = {"run_id": "7"}
        ok = {a: {"result": "qualifies"} for a in RULE["arches"]}
        self.assertEqual(mq.attempt_of(RULE, c, 0, s, ok, run)[0]["result"], "qualifies")
        a, _ = mq.attempt_of(RULE, c, 0, s, {**ok, "armv7": {"result": "build_failed"}}, run)
        self.assertEqual((a["result"], a["failed_arch"]), ("build_failed", "armv7"))
        a, _ = mq.attempt_of(RULE, c, 0, s, {k: v for k, v in ok.items() if k != "i686"}, run)
        self.assertEqual((a["result"], a["kind"]), ("unfinished", "infrastructure"))
        rec = mq.fold(RULE, None, 0, {"run_id": "7", "result": "screened", "kind": "pass"},
                      {"result": "screened", "license_files": ["COPYING"]}, c)
        self.assertEqual(rec["license_files"], ["COPYING"])


# ---- the image scripts ---------------------------------------------------------------------------

SITE = r'''
import json, os, subprocess
class _R:
    def __init__(self, out):
        self.stdout, self.returncode = out, 0
def _log(cmd):
    with open(os.environ["FBCC_LOG"], "a") as f:
        f.write(json.dumps(cmd) + "\n")
def _call(cmd, **kw):
    _log(cmd)
    return 0
def _run(cmd, **kw):
    _log(cmd)
    return _R("gcc (GCC) 16.2.0\n")
subprocess.call, subprocess.run = _call, _run
'''


class FbccTest(unittest.TestCase):
    """build/fbcc.py runs with subprocess stubbed (a sitecustomize): the command it would run."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = Path(self.tmp.name)
        (self.t / "site").mkdir()
        (self.t / "site" / "sitecustomize.py").write_text(SITE)
        for name in ("fbcc-gcc", "fbcxx-gcc"):
            shutil.copy(ROOT / "build" / "fbcc.py", self.t / name)

    def tearDown(self):
        self.tmp.cleanup()

    def run_fbcc(self, name, args, **env):
        log = self.t / "log"
        if log.exists():
            log.unlink()
        e = {k: v for k, v in os.environ.items() if not k.startswith("FB_")}
        e.update(PYTHONPATH=str(self.t / "site"), FBCC_LOG=str(log), **env)
        p = subprocess.run([sys.executable, str(self.t / name), *args], env=e, capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stderr)
        return [json.loads(l) for l in log.read_text().splitlines()], p.stdout

    def test_the_c_path_is_m1s_unless_the_switch_is_set(self):
        m1 = ["/usr/local/bin/gcc", "-c", "a.c", "-o", "a.o", "-std=gnu17", "-g", "-fno-builtin", "-O0"]
        truth = ["-ffunction-sections", "-Wl,--emit-relocs"]
        args = ["-c", "a.c", "-o", "a.o", "-O3", "-g"]
        self.assertEqual(self.run_fbcc("fbcc-gcc", args)[0], [m1])
        for v in ("0", "true", ""):
            self.assertEqual(self.run_fbcc("fbcc-gcc", args, FB_C_RELOC_TRUTH=v)[0], [m1], v)
        self.assertEqual(self.run_fbcc("fbcc-gcc", args, FB_C_RELOC_TRUTH="1")[0], [m1 + truth])
        cxx = ["/usr/local/bin/g++", "-c", "a.c", "-o", "a.o", "-std=gnu++17", "-g", "-fno-builtin", "-O0"] + truth
        for env in ({}, {"FB_C_RELOC_TRUTH": "1"}):  # C++ always has them, switch or not
            self.assertEqual(self.run_fbcc("fbcxx-gcc", args, **env)[0], [cxx])

    def test_the_switch_is_part_of_the_version_record(self):
        self.assertEqual(self.run_fbcc("fbcc-gcc", ["--fb-version"])[1], "gcc (GCC) 16.2.0 target=x86_64-linux-gnu\n")
        self.assertEqual(self.run_fbcc("fbcc-gcc", ["--fb-version"], FB_C_RELOC_TRUTH="1")[1],
                         "gcc (GCC) 16.2.0 target=x86_64-linux-gnu c_reloc_truth=1\n")
        self.assertEqual(self.run_fbcc("fbcxx-gcc", ["--fb-version"], FB_C_RELOC_TRUTH="1")[1],
                         "gcc (GCC) 16.2.0 target=x86_64-linux-gnu\n")


class PostbuildTest(unittest.TestCase):
    def test_elf32_is_read_and_the_elf64_record_is_unchanged(self):
        pb = load(ROOT / "build" / "fb_postbuild.py", "fb_postbuild")
        self.assertEqual([n for n, _ in pb.sections(elf32([".text", ".rel.text"]))], ["", ".text", ".rel.text", ".shstrtab"])
        self.assertEqual([n for n, _ in pb.sections(tq.elf64([".text"]))], ["", ".text", ".shstrtab"])
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            (d / "bin").mkdir()
            (d / "bin" / "a32").write_bytes(elf32([".text", ".rel.text", ".rel.dyn"]))
            # an ELF64 `.rel.*` section never entered the record; it still does not
            (d / "bin" / "a64").write_bytes(tq.elf64([".text", ".rela.text", ".rel.text", ".rela.plt"]))
            strip = d / "strip"
            strip.write_text("#!/usr/bin/env python3\nimport shutil, sys\nshutil.copy(sys.argv[-3], sys.argv[-1])\n")
            strip.chmod(strip.stat().st_mode | stat.S_IEXEC)
            pb.STRIP = str(strip)
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(pb.main(str(d), False), 1)  # the copy still has its relocations
            rep = {e["file"]: e for e in json.loads((d / "postbuild.json").read_text())}
            self.assertEqual(rep["a32"]["had_relocation_sections"], [".rel.text"])
            self.assertEqual(rep["a64"]["had_relocation_sections"], [".rela.text"])
            self.assertIn("still has .rel.text", rep["a32"]["problems"])


# ---- workflows and the image ---------------------------------------------------------------------

class WorkflowTest(unittest.TestCase):
    def setUp(self):
        import yaml
        self.text = (ROOT / ".github" / "workflows" / "qualify-m2-c.yml").read_text()
        self.wf = yaml.safe_load(self.text)
        self.jobs = self.wf["jobs"]

    def test_manual_one_window_and_m2_cs_files(self):
        self.assertEqual(list(self.wf[True]), ["workflow_dispatch"])
        # the lock every qualify-m2-* workflow shares (ci/test_m2_qualify_open.py)
        self.assertEqual(self.wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})
        self.assertEqual(self.wf["env"], {"RULE": "selection/m2-c/rule.json",
                                          "SNAPSHOT": "selection/m2-c",
                                          "PRIOR": "selection/m2-c/qualification.jsonl"})
        self.assertNotIn("m2-cpp/", self.text)

    def test_plan_refuses_an_unpinned_image_and_other_runs(self):
        run = self.jobs["plan"]["steps"][-1]["run"]
        self.assertIn("BUILD_IMAGE_M2C", run)
        self.assertIn("freshbench-build-c@sha256:[0-9a-f]{64}", run)
        self.assertIn("for wf in sweep.yml evaluate.yml; do", run)
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", run)  # qualify-m2-cpp among them
        self.assertIn("actions/workflows/qualify-m2-c.yml/runs", run)
        self.assertIn("-gt 64", run)  # four arches: at most 256 build jobs in one matrix
        self.assertEqual(64 * len(RULE["arches"]), 256)

    def test_every_step_runs_the_qualification_driver(self):
        for cmd in ("plan", "stale", "screen", "passed", "build", "decide"):
            self.assertIn(f"build/m2_qualify.py {cmd} ", self.text)
        self.assertEqual(self.jobs["build"]["strategy"]["matrix"]["arch"], "${{ fromJSON(needs.plan.outputs.arches) }}")
        # the build job is qualify-m2-cpp's, step for step
        import yaml
        cpp = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-cpp.yml").read_text())
        for job in ("screen", "freshbench", "gather", "build"):
            self.assertEqual(self.jobs[job]["steps"], cpp["jobs"][job]["steps"], job)

    def test_a_sweep_refuses_to_start_during_m2_c_qualification(self):
        sweep = (ROOT / ".github" / "workflows" / "sweep.yml").read_text()
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", sweep)  # qualify-m2-c.yml among them

    def test_the_image_is_the_cross_image_with_the_switch(self):
        pins = dict(re.findall(r"^([A-Z0-9_]+)=(\S+)$", (ROOT / "ci" / "pins.env").read_text(), re.M))
        df = (ROOT / "build" / "Dockerfile.c").read_text()
        self.assertEqual(re.search(r"^ARG BASE=(\S+)$", df, re.M).group(1), pins["BUILD_IMAGE_CROSS"])
        body = [l for l in df.splitlines() if l and not l.startswith("#")]
        self.assertEqual([l.split()[0] for l in body], ["ARG", "FROM", "COPY", "COPY", "COPY", "RUN", "&&", "ENV"])
        self.assertIn("ENV FB_C_RELOC_TRUTH=1", body)
        img = (ROOT / ".github" / "workflows" / "image-c.yml").read_text()
        self.assertIn("build/m2_qualify.py smoke selection/m2-c/rule.json build/m2_smoke_c", img)
        self.assertLess(img.index("m2_qualify.py smoke"), img.index('docker push "$img"'))
        self.assertEqual(list(__import__("yaml").safe_load(img)[True]), ["workflow_dispatch"])


if __name__ == "__main__":
    unittest.main()
