"""m2-go candidate snapshot and qualification (docs/rfc-m2-corpus.md 6.2 and 12; build/m2_qualify_go.py).

Everything runs offline: the repositories are local git repositories served over file://, and the
image (vendoring, builds, strip) and freshbench are stub programs. What build/m2_qualify.py does
itself (root commits, clone, the licence gates, the open snapshot, the band walk of plan and decide,
`dependency_licenses`) is ci/test_m2_qualify.py's and ci/test_m2_qualify_open.py's; this file tests what the Go qualifier adds and how it uses them: the open
rule of 2026-12-21 (no cutoff, github-osi for the project, a licence file for every vendored module, the budgets of
`effective_rule`, the snapshot read through `load_candidates`).
"""
import contextlib
import importlib.util
import io
import json
import math
import os
import re
import stat
import statistics
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RULE_PATH = ROOT / "selection" / "m2-go" / "rule.json"
RULE = json.loads(RULE_PATH.read_text())


def cutoff_rule(rule):
    """The rule without popularity strata and with the creation and root-commit cutoffs the owner's
    candidate-scope decisions of 2026-12-21 superseded (kept under `superseded`): the screen still
    applies a cutoff a rule names, as build/m2_qualify.py's does."""
    old = rule["superseded"]["values"]
    r = json.loads(json.dumps(rule))
    del r["popularity_strata"]
    r["candidates"]["created_on_or_after"] = old["candidates.created_on_or_after"]
    r["root_commit_on_or_after"] = old["root_commit_on_or_after"]
    r["status"] = "decided"
    return r


FIX = ROOT / "ci" / "fixtures" / "m2_licenses"
SNAPSHOT = ROOT / "selection" / "m2-go"
WORKFLOW = ROOT / ".github" / "workflows" / "qualify-m2-go.yml"


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sys.path.insert(0, str(ROOT / "build"))
mg = load(ROOT / "build" / "m2_qualify_go.py", "m2_qualify_go")
mq = mg.mq
en = load(ROOT / "selection" / "enumerate_created.py", "enumerate_created")
tqo = load(ROOT / "ci" / "test_m2_qualify_open.py", "go_test_m2_qualify_open")  # open snapshot fixture
ODD = "no known licence text\n"  # a licence file's text is never read

GIT_ID = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false",
          "-c", "init.defaultBranch=main"]
MIT = (FIX / "MIT.txt").read_text()
MAIN_GO = "package main\n\nfunc main() {}\n"
GO_MOD = "module example.org/p\n\ngo 1.24\n"
IMAGE = "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "a" * 64
OLD_IMAGE = next(iter(mg.PRE_ARM64_IMAGES))


def decided(**kw):
    """The open rule, decided, with its effective budgets (what `rule_and_candidates` gives a step)."""
    r = mq.effective_rule(mq.check_rule(json.loads(json.dumps(RULE))))
    r["status"] = "decided"
    r.update(kw)
    return r


def git(cwd, *args, date=None):
    env = dict(os.environ)
    if date:
        env.update(GIT_AUTHOR_DATE=date, GIT_COMMITTER_DATE=date)
    r = subprocess.run(["git", *GIT_ID, *args], cwd=cwd, env=env, capture_output=True, text=True)
    if r.returncode:
        raise AssertionError(r.stderr)
    return r.stdout.strip()


def make_repo(base, name, files, date="2026-02-01T00:00:00+00:00"):
    d = base / "owner" / name
    d.mkdir(parents=True)
    git(d, "init", "-q")
    git(d, "config", "uploadpack.allowFilter", "true")
    git(d, "config", "uploadpack.allowAnySHA1InWant", "true")
    for rel, text in files.items():
        p = d / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)
    git(d, "add", "-A")
    git(d, "commit", "-q", "-m", "first", date=date)
    return git(d, "rev-parse", "HEAD")


def cand(index, name, commit, created="2026-01-15T00:00:00Z", lic="MIT"):
    return {"index": index, "full_name": f"owner/{name}", "hash": f"{index:064x}", "license": lic,
            "stars": 100, "created_at": created, "commit": commit, "band": "50-499", "band_index": index}


def project(**extra):
    files = {"go.mod": GO_MOD, "cmd/p/main.go": MAIN_GO, "LICENSE": MIT}
    files.update(extra)
    return {k: v for k, v in files.items() if v is not None}


def elf64(machine):
    ident = b"\x7fELF" + bytes([2, 1, 1]) + b"\0" * 9
    return ident + struct.pack("<HHIQQQIHHHHHH", 2, machine, 1, 0, 0, 0, 0, 64, 0, 0, 64, 0, 0)


# The vendoring container writes vendor/modules.txt and each module's files from FAKE_MODULES:
# [{"path": ..., "version": ..., "replace": ..., "packages": n, "files": {rel: text}}]
FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, shutil, sys
a = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps(a) + "\n")
if a[:2] == ["rm", "-f"]:
    sys.exit(0)
if a[0] == "pull":
    sys.exit(1 if os.environ.get("FAKE_PULL_FAIL") else 0)
assert a[:2] == ["run", "--rm"], a
a = a[2:]
mounts, limit, i = {}, None, 0
while a[i].startswith("-"):
    if a[i] == "-e" and a[i + 1].startswith("FB_STEP_TIMEOUT="):
        limit = int(a[i + 1].split("=")[1])
    if a[i] == "-v":
        host, ctr = a[i + 1].split(":")[:2]
        mounts[ctr] = host
    i += 2
image, a = a[i], a[i + 1:]
if a[0] == "env" and any(x.startswith("GOPROXY=") for x in a):  # the vendoring container
    src = mounts["/src"]
    assert not os.path.exists(os.path.join(src, "vendor")), "the committed vendor/ was not removed"
    n = os.environ.get("FAKE_VENDOR_COUNT")
    if n is not None:
        c = int(open(n).read() or 0) + 1 if os.path.exists(n) else 1
        open(n, "w").write(str(c))
    if os.environ.get("FAKE_VENDOR_SLEEP"):
        import time
        time.sleep(float(os.environ["FAKE_VENDOR_SLEEP"]))
    if os.environ.get("FAKE_VENDOR_BYTES"):
        sys.stderr.buffer.write(b"go: d\xf6: malformed import path\n")
        sys.exit(1)
    fail = os.environ.get("FAKE_VENDOR_FAIL")
    if fail:
        sys.stderr.write(fail)
        sys.exit(1)
    mods = json.loads(os.environ.get("FAKE_MODULES", "[]"))
    if not mods:
        sys.exit(0)
    lines = []
    for m in mods:
        head = f"# {m['path']} {m['version']}"
        if m.get("replace"):
            head += f" => {m['replace']}"
        lines.append(head)
        lines.append("## explicit")
        for k in range(m.get("packages", 1)):
            lines.append(m["path"] + ("" if k == 0 else f"/sub{k}"))
        for rel, text in m.get("files", {}).items():
            p = os.path.join(src, "vendor", m["path"], rel)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, "w").write(text)
    open(os.path.join(src, "vendor", "modules.txt"), "w").write("\n".join(lines) + "\n")
    sys.exit(0)
if a[:1] == ["timeout"] and "build_go" in a:
    goarch = [x for x in a if x.startswith("FB_GO_ARCH=")][0].split("=", 1)[1]
    cfg = a[-2]
    d = mounts["/out"]
    name = os.path.basename(d)
    arch = {"amd64": "x86_64", "arm64": "aarch64"}[goarch]
    if name == os.environ.get("FAKE_CRASH"):
        sys.exit(70)
    if name == os.environ.get("FAKE_FAIL"):
        json.dump({"success": False, "binaries": []}, open(d + "/build.json", "w"))
        sys.exit(0)
    os.makedirs(d + "/bin")
    elf = os.environ["FAKE_ELF_" + ("aarch64" if name == os.environ.get("FAKE_WRONGARCH") else arch)]
    shutil.copy(elf, d + "/bin/p")
    env = {"GOARCH": goarch, "GOOS": "linux", "CGO_ENABLED": "0"}
    if name == os.environ.get("FAKE_WRONGENV"):
        env["GOARCH"] = "amd64" if goarch == "arm64" else "arm64"
    rec = {"success": True, "arch": arch, "compiler": "gc", "config": cfg, "env": env,
           "binaries": [{"file": "p", "package": "example.org/p/cmd/p"}], "step_timeout_s": limit}
    json.dump(rec, open(d + "/build.json", "w"))
    sys.exit(0)
if a[0] == "fb_postbuild":
    assert a[-1] == "--go", a
    d = mounts["/out"]
    for kind in ("stripped", "stripped-no-pclntab"):
        os.makedirs(d + "/" + kind, exist_ok=True)
        if kind == "stripped-no-pclntab" and os.environ.get("FAKE_NO_PCLNTAB_MISSING"):
            continue
        shutil.copy(d + "/bin/p", d + "/" + kind + "/p")
    json.dump([{"file": "p", "problems": []}], open(d + "/postbuild.json", "w"))
    sys.exit(0)
sys.exit("unexpected docker call: %r" % a)
'''

FAKE_FRESHBENCH = r'''#!/usr/bin/env python3
import json, os, sys
a = sys.argv[1:]
assert a[:2] == ["pilot", "count-go"] and a[3] == "--tree", a
snap, tree = a[2], a[4]
if "/snap/" not in snap:
    sys.exit("counted a build directory the candidate wrote")
assert os.path.isfile(os.path.join(snap, "build.json")), "build.json not in the snapshot"
assert os.path.isfile(os.path.join(tree, "go.mod")), "the count needs the screened tree"
if os.environ.get("FAKE_COUNT_FAIL"):
    sys.exit("refused")
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps(["count-go", os.path.basename(snap)]) + "\n")
n = int(os.environ["FAKE_ROWS"])
print(json.dumps({"eligible_source_functions": n, "stats": {}}))
'''


class mock_env:
    def __init__(self, **kv):
        self.kv, self.old = kv, {}

    def __enter__(self):
        for k, v in self.kv.items():
            self.old[k] = os.environ.get(k)
            os.environ[k] = v

    def __exit__(self, *a):
        for k, v in self.old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        t = Path(self.tmp.name)
        self.t, self.base, self.work, self.out = t, t / "server", t / "work", t / "out"
        for name, text in (("docker", FAKE_DOCKER), ("freshbench", FAKE_FRESHBENCH)):
            (t / name).write_text(text)
            (t / name).chmod((t / name).stat().st_mode | stat.S_IEXEC)
        (t / "x86.elf").write_bytes(elf64(0x3E))
        (t / "a64.elf").write_bytes(elf64(0xB7))
        self.log = t / "docker.log"
        self.env = mock_env(FB_GIT_BASE="file://" + str(self.base), FB_GIT_PROTOCOL="file", FB_RETRY_SLEEP="0",
                            FB_DOCKER=str(t / "docker"), FRESHBENCH_BIN=str(t / "freshbench"), FB_IMAGE=IMAGE,
                            FAKE_LOG=str(self.log), FAKE_ELF_x86_64=str(t / "x86.elf"),
                            FAKE_ELF_aarch64=str(t / "a64.elf"), FAKE_ROWS="80")
        self.env.__enter__()

    def tearDown(self):
        self.env.__exit__(None, None, None)
        for k in list(os.environ):
            if k.startswith("FAKE_") and k not in ("FAKE_LOG",):
                os.environ.pop(k, None)
        self.tmp.cleanup()

    def calls(self):
        if not self.log.exists():
            return []
        return [json.loads(l) for l in self.log.read_text().splitlines()]


# ---- the rule and the snapshot ----------------------------------------------------------------

class RuleTest(unittest.TestCase):
    def test_the_rule_is_decided_and_only_a_decided_rule_opens_a_window(self):
        self.assertEqual(RULE["status"], "decided")
        self.assertEqual(RULE["corpus"], "m2-go")
        self.assertNotIn("open_decisions", RULE)
        self.assertNotIn("proposed", RULE)
        for part in (RULE["strata"], RULE["large_repository_budgets"]):
            self.assertTrue(part["status"].startswith("decided 2026-12-24"), part["status"])
        # popularity_strata is in the snapshot header, so its own status is not rewritten
        self.assertTrue(RULE["decisions"]["popularity_strata.pin_prefix"].startswith("decided 2026-12-24"))
        for key in ("projects", "arches", "o0_min_eligible_functions", "dependency_license_gate", "budget_s",
                    "license_gate", "popularity_strata.pin_prefix", "strata", "large_repository_budgets",
                    "corresponding_source"):
            self.assertIn(key, RULE["decisions"])
        with mock_env(FB_IMAGE=IMAGE):
            mg.plan_allowed(RULE)
            with self.assertRaises(SystemExit) as e:
                mg.plan_allowed({**RULE, "status": "proposed"})
            self.assertIn("not \"decided\"", str(e.exception))
        # the committed rule and snapshot open one candidate per popularity band
        sel = ROOT / "selection" / "m2-go"
        with mock_env(FB_IMAGE=IMAGE), contextlib.redirect_stdout(io.StringIO()) as out:
            mg.main(["plan", str(sel / "rule.json"), str(sel), "3"])
        self.assertEqual([x["band"] for x in json.loads(out.getvalue())],
                         [b["name"] for b in RULE["popularity_strata"]["bands"]])

    def test_the_size_bands_are_the_pilots_quartiles_and_nothing_reserves_a_place(self):
        # rfc-stratification.md 6.3: quartiles of the per-project medians, to the nearest power of
        # two on a log scale (the boundaries are geometric)
        s = RULE["strata"]
        medians = s["size_bands_measured"]["per_project_median_project_code_bytes"]
        self.assertEqual(len(medians), 5)
        bounds = [2 ** round(math.log2(q)) for q in statistics.quantiles(medians, n=4, method="inclusive")]
        self.assertEqual(bounds, [65536, 131072, 262144])
        self.assertEqual(s["size_bands"], [["small", 0, bounds[0] - 1], ["medium", bounds[0], bounds[1] - 1],
                                           ["large", bounds[1], bounds[2] - 1], ["huge", bounds[2], None]])
        self.assertEqual(s["reserve"], 0)  # owner, 2026-12-24
        self.assertNotIn("min_projects_per_band", s)
        self.assertEqual((s["row_cap_by_function_band"], s["sample_rule"], RULE["sample_rule"]),
                         (True, "m2-go-sample-v2", "m2-go-sample-v2"))
        self.assertEqual(set(s["required_before_preparation"]), {"row_cap_by_function_band", "sample_rule"})

    def test_the_rule_is_the_shared_drivers_open_rule(self):
        # #289: the shared driver checks the rule and gives its effective budgets (M2-D23)
        self.assertTrue(mq.is_open(RULE))
        self.assertEqual(mq.license_gate(RULE), "github-osi")
        mq.check_rule(RULE)
        self.assertEqual(mq.effective_rule(RULE)["budget_s"], RULE["large_repository_budgets"]["budget_s"])
        # the old dependency check's switch is gone (dependency_licenses replaces it), kept as
        # a superseded value
        self.assertNotIn("dependency_license_gate", RULE)
        self.assertEqual(RULE["superseded"]["values"]["dependency_license_gate"], "m2_license")
        self.assertNotIn("m2_license.scan", (ROOT / "build" / "m2_qualify_go.py").read_text())

    def test_the_image_pinned_before_build_go_could_target_arm64_is_refused_for_aarch64(self):
        with mock_env(FB_IMAGE=OLD_IMAGE):
            with self.assertRaises(SystemExit) as e:
                mg.plan_allowed(decided())
            self.assertIn("image-lang.yml", str(e.exception))
            mg.plan_allowed(decided(arches=["x86_64"]))

    def test_the_rule_matches_the_rfc_recommendations_and_the_scorer(self):
        self.assertEqual((RULE["projects"], RULE["arches"], RULE["compilers"], RULE["configs"]),
                         (30, ["x86_64", "aarch64"], ["gc"], ["Nl", "default"]))
        self.assertEqual(RULE["count_configs"], ["Nl"])
        self.assertEqual((RULE["o0_min_eligible_functions"], RULE["max_rows_per_project_build"]), (50, 150))
        self.assertEqual(RULE["goarch"], {"x86_64": "amd64", "aarch64": "arm64"})
        self.assertFalse(RULE["require_rela_text"])  # Go's internal linker writes none (RFC 6.2)
        # the pinned release is the image's (build/Dockerfile.lang)
        self.assertIn(f"ARG GO_VER={RULE['go_release']}\n", (ROOT / "build" / "Dockerfile.lang").read_text())
        # the build names are the scorer's (rows::build_name)
        self.assertEqual(mg.build_names(RULE, "x86_64"), [("gc-Nl", "Nl"), ("gc-default", "default")])
        self.assertEqual(mg.build_names(RULE, "aarch64"), [("aarch64-gc-Nl", "Nl"), ("aarch64-gc-default", "default")])

    def test_the_large_budgets_hold_the_measured_maxima_with_the_margin(self):
        # M2-D23: from measured builds, not from a paper estimate (run 51102774809)
        big = RULE["large_repository_budgets"]
        m = big["measured"]
        self.assertEqual(m["run"], 51102774809)
        self.assertEqual(set(m["max_s"]), set(big["budget_s"]))
        for step, s in m["max_s"].items():
            self.assertGreaterEqual(big["budget_s"][step], 1.5 * s, step)  # build/m2_measure.py MARGIN
        self.assertGreaterEqual(big["max_build_output_bytes"], 1.5 * m["max_snapshot_bytes"])

    def test_the_jobs_fit_their_timeouts(self):
        import yaml
        wf = yaml.safe_load(WORKFLOW.read_text())
        b = mq.effective_rule(RULE)["budget_s"]  # the large-repository budgets (M2-D23) when the rule has them
        n = len(RULE["configs"])
        build = (n * (b["build"] + 120) + len(RULE["count_configs"]) * b["count"] + n * b["strip"] + b["pack"]
                 + b["build_job_overhead"])
        self.assertLessEqual(build, wf["jobs"]["build"]["timeout-minutes"] * 60)
        self.assertLessEqual(wf["jobs"]["build"]["timeout-minutes"], 360)
        screen = b["screen"] + 3 * (b["pull"] + 10) + 600
        self.assertLessEqual(screen, wf["jobs"]["screen"]["timeout-minutes"] * 60)
        for job in wf["jobs"].values():  # a hosted job is cancelled after 6 hours
            self.assertLessEqual(job.get("timeout-minutes", 360), 360)
        # the shared check of every qualify-m2-* workflow (it reads build/m2_qualify.py's steps only)
        self.assertEqual(tqo.timeout_problems(WORKFLOW.name, RULE, wf), [])


class SnapshotTest(unittest.TestCase):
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
        self.assertEqual(RULE["strata"]["reference_build"], {'config': 'Nl', 'arch': 'x86_64', 'compiler': 'gc'})

    def test_the_committed_snapshot_is_go_in_hash_order_and_its_counts_add_up(self):
        # the open rule: no cutoff, OSI licences and other, star bands, a pinned prefix per band
        sel = str(ROOT / "selection" / "m2-go")
        self.assertEqual(en.audit_open(RULE, sel), [])
        head, rows = en.load_open(sel)
        self.assertEqual(head["corpus"], "m2-go")
        self.assertEqual(RULE["snapshot"]["files"], {k: v["sha256"] for k, v in head["files"].items()})
        self.assertEqual((RULE["snapshot"]["taken"], RULE["snapshot"]["candidates"]), (head["snapshot"], head["count"]))
        self.assertTrue(all(r["language"] == "Go" for r in rows["candidates.jsonl.gz"]))
        self.assertEqual(head["counts"]["incomplete_results"], 0)
        # a slice whose pages held fewer results than its total_count is recorded, never hidden
        leaves = [q for q in rows["queries.jsonl.gz"] if q.get("leaf")]
        self.assertEqual(head["counts"]["search_shortfall"], sum(q["shortfall"] for q in leaves))

    def test_the_committed_verdicts_are_of_the_committed_snapshot(self):
        sel = str(ROOT / "selection" / "m2-go")
        rule, cands = mq.rule_and_candidates(str(ROOT / "selection/m2-go/rule.json"), sel)
        verdicts = mq.prior_verdicts(os.path.join(sel, "qualification.jsonl"), cands)  # checks each identity
        self.assertTrue(verdicts)
        self.assertTrue(all(v["attempts"][-1]["run_id"] for v in verdicts.values()))
        # no band ever counts more than its share
        bands = mq.decide_bands(rule, cands, verdicts)["bands"]
        self.assertTrue(all(b["qualifiers"] <= b["share"] for b in bands.values()))


# ---- the module gates -------------------------------------------------------------------------

class ModuleGateTest(unittest.TestCase):
    def gate(self, files, rule=RULE):
        with tempfile.TemporaryDirectory() as d:
            for rel, text in files.items():
                p = Path(d) / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(text)
            return mg.module_gates(rule, d)

    def test_each_gate_is_the_verdict_it_names(self):
        self.assertEqual(self.gate(project()), (None, {"go_directive": "1.24"}))
        self.assertEqual(self.gate(project(**{"go.mod": None}))[0], "no_root_go_mod")
        self.assertEqual(self.gate(project(**{"go.mod": "module x\ngo 1.22\ngo 1.23\n"}))[0], "go_mod_invalid")
        self.assertEqual(self.gate(project(**{"go.mod": "module x\ngo one\n"}))[0], "go_mod_invalid")
        # a module without a go line is go 1.16's default: the pinned Go builds it
        self.assertIsNone(self.gate(project(**{"go.mod": "module x\n"}))[0])
        lib = project(**{"cmd/p/main.go": None, "lib.go": "package p\n", "vendor/x/main.go": MAIN_GO,
                         "testdata/m/main.go": MAIN_GO, "_tools/main.go": MAIN_GO, ".hidden/main.go": MAIN_GO,
                         "p_test.go": MAIN_GO})
        self.assertEqual(self.gate(lib)[0], "no_main")

    def test_the_go_line_is_the_pinned_release_or_older(self):
        for v, want in (("1.27.4", None), ("1.27", None), ("1.21", None), ("1.27rc1", None),
                        ("1.27.5", "go_version_unsupported"), ("1.28", "go_version_unsupported"),
                        ("1.28rc1", "go_version_unsupported"), ("2.0", "go_version_unsupported")):
            got = self.gate(project(**{"go.mod": f"module x\n\ngo {v} // comment\n"}))
            self.assertEqual(got[0], want, v)
        self.assertLess(mg.go_version("1.27rc1"), mg.go_version("1.27.0"))

    def test_has_main_reads_no_link(self):
        with tempfile.TemporaryDirectory() as d:
            outside = Path(d) / "outside.go"
            outside.write_text(MAIN_GO)
            (Path(d) / "t").mkdir()
            os.symlink(outside, Path(d) / "t" / "main.go")
            self.assertFalse(mg.has_main(str(Path(d) / "t")))


class VendoredModulesTest(unittest.TestCase):
    def test_modules_txt(self):
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "vendor").mkdir()
            (Path(d) / "vendor" / "modules.txt").write_text(
                "# a.org/x v1.0.0\n## explicit; go 1.20\na.org/x\na.org/x/y\n"
                "# b.org/z v0.1.0 => ./local/z\n## explicit\nb.org/z\n"
                "# c.org/w v2.0.0\n## explicit\n")
            self.assertEqual(mg.vendored_modules(d), [("a.org/x", "v1.0.0", None, 2),
                                                     ("b.org/z", "v0.1.0", "./local/z", 1),
                                                     ("c.org/w", "v2.0.0", None, 0)])
            (Path(d) / "vendor" / "modules.txt").write_text("a.org/x\n")
            with self.assertRaises(ValueError):
                mg.vendored_modules(d)
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(mg.vendored_modules(d), [])
        # which module owns a licence file is m2_qualify dependency_texts' (the deepest module
        # directory): ScreenTest.test_a_nested_modules_licence_is_never_its_parents


# ---- screen: vendoring and the dependency gate ------------------------------------------------

def mod(path, version="v1.0.0", replace=None, packages=1, licence=MIT):
    files = {"x.go": "package x\n"}
    if licence is not None:
        files["LICENSE"] = licence
    return {"path": path, "version": version, "replace": replace, "packages": packages, "files": files}


class ScreenTest(Case):
    def test_vendoring_output_that_is_not_utf8_is_still_the_candidates(self):
        os.environ["FAKE_VENDOR_BYTES"] = "1"
        v = self.screen("bytes", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("vendor_failed", "candidate"), v)
        self.assertIn("d\ufffd", v["why"])

    def screen(self, name, files, rule=None, **kw):
        head = make_repo(self.base, name, files)
        return mg.screen(rule or decided(), cand(0, name, head, **kw), str(self.out / name), str(self.work / name),
                         str(self.out / f"{name}-tree"))

    def test_a_clean_candidate_is_vendored_checked_and_packed(self):
        os.environ["FAKE_MODULES"] = json.dumps([mod("a.org/x"), mod("b.org/y", packages=0, licence=None)])
        v = self.screen("ok", project(**{"vendor/modules.txt": "# stale\n", "vendor/q/LICENSE": MIT,
                                         "go.sum": "a.org/x v1.0.0 h1:x\n"}))
        self.assertEqual(v["result"], "screened", v)
        self.assertTrue(v["committed_vendor_replaced"])
        # a vendored module no package uses (nothing in modules.txt under it) is not gated
        self.assertEqual((v["vendored_modules"], v["vendor_attempts"], v["license_files"]), (1, 1, ["LICENSE"]))
        self.assertEqual(v["vendored_license_files"], 1)
        # every vendored module's licence files are recorded, unread
        dep = v["dependency_license_record"]
        self.assertEqual(sorted(dep["dependencies"]), ["a.org/x@v1.0.0"])
        self.assertEqual(dep["dependencies"]["a.org/x@v1.0.0"]["dir"], "vendor/a.org/x")
        self.assertEqual(dep["dependencies"]["a.org/x@v1.0.0"]["files"], ["vendor/a.org/x/LICENSE"])
        self.assertEqual(dep["outside_every_dependency"], [])
        for k in ("go_mod_sha256", "go_sum_sha256", "modules_txt_sha256"):
            self.assertRegex(v[k], r"^[0-9a-f]{64}$")
        self.assertTrue((self.out / "ok" / "vendor" / "a.org" / "x" / "LICENSE").is_file())
        self.assertFalse((self.out / "ok" / "vendor" / "q").exists())
        dest = self.work / "unpacked"
        self.assertTrue(mq.unpack_tree(str(self.out / "ok-tree" / "src.tar.gz"), v["tree_sha256"], str(dest)))
        self.assertTrue((dest / "vendor" / "a.org" / "x" / "x.go").is_file())
        self.assertIn("# a.org/x v1.0.0", (dest / "vendor" / "modules.txt").read_text())
        runs = [c for c in self.calls() if c[0] == "run"]
        self.assertEqual(len(runs), 1)
        j = " ".join(runs[0])
        self.assertIn("--network bridge", j)  # the only container with a network
        for flag in ("--cap-drop ALL", "--security-opt no-new-privileges", f"--user {os.getuid()}:{os.getgid()}",
                     "--pids-limit 4096", "--memory 12g", f"GOPROXY={RULE['goproxy']}", "GOTOOLCHAIN=local",
                     "GOFLAGS=-mod=mod", "CGO_ENABLED=0", "GOWORK=off"):
            self.assertIn(flag, j)
        self.assertIn(["pull", "-q", IMAGE], self.calls())

    def test_a_module_without_dependencies_has_nothing_to_gate(self):
        v = self.screen("nodeps", project())
        self.assertEqual((v["result"], v["vendored_modules"], v["vendored_license_files"]), ("screened", 0, 0))
        self.assertNotIn("modules_txt_sha256", v)

    def test_gates_before_the_network_pull_no_image(self):
        self.assertEqual(self.screen("nomod", project(**{"go.mod": None}))["result"], "no_root_go_mod")
        self.assertEqual(self.screen("new", project(**{"go.mod": "module x\ngo 1.99\n"}))["result"],
                         "go_version_unsupported")
        self.assertEqual(self.screen("lib", project(**{"cmd/p/main.go": "package p\n"}))["result"], "no_main")
        self.assertEqual(self.screen("bare", project(LICENSE=None))["result"], "no_license_text")
        self.assertEqual(self.calls(), [])

    def test_no_licence_text_is_read(self):
        os.environ["FAKE_MODULES"] = json.dumps([mod("a.org/x", licence=ODD)])
        v = self.screen("odd", project(LICENSE=ODD, **{"third_party/COPYING": ODD}), lic="GPL-3.0")
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["license_files"], ["LICENSE", "third_party/COPYING"])
        self.assertEqual((self.out / "odd" / "vendor" / "a.org" / "x" / "LICENSE").read_text(), ODD)

    def test_no_cutoff_under_the_open_rule_but_the_dates_are_recorded(self):
        old = make_repo(self.base, "old", project(), date="2010-06-01T00:00:00+00:00")
        v = mg.screen(decided(), cand(0, "old", old, created="2010-05-01T00:00:00Z"), str(self.out / "old"),
                      str(self.work / "old"))
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["repo_created_at"], v["root_commit_at"]), ("2010-05-01T00:00:00Z", "2010-06-01T00:00:00Z"))
        self.assertEqual((v["band"], v["band_index"]), ("50-499", 0))

    def test_a_cutoff_the_rule_names_still_applies(self):
        old = make_repo(self.base, "old", project(), date="2025-06-01T00:00:00+00:00")
        v = mg.screen(cutoff_rule(RULE), cand(0, "old", old), str(self.out / "old"), str(self.work / "old"))
        self.assertEqual(v["result"], "root_commit_before_cutoff")
        v = mg.screen(cutoff_rule(RULE), cand(0, "e", "c" * 40, created="2025-12-31T23:59:59Z"), "", "")
        self.assertEqual(v["result"], "created_before_cutoff")
        self.assertEqual(self.calls(), [])

    def test_the_rechecks_and_a_sha256_repository_are_final_verdicts(self):
        v = mg.screen(decided(), cand(0, "s", "e" * 64), str(self.out / "s"), str(self.work / "s"))
        self.assertEqual((v["result"], mq.kind(v["result"])), ("unsupported_object_format", "candidate"))
        for lic in ("CC0-1.0", "NOASSERTION"):  # refused before anything is fetched
            self.assertEqual(mg.screen(decided(), cand(0, "g", "c" * 40, lic=lic), "", "")["result"],
                             "license_not_osi")
        self.assertEqual(mg.screen(decided(), cand(0, "n", None), "", "")["result"], "no_head")
        self.assertEqual(self.calls(), [])

    def test_a_candidate_over_its_screen_budget_gets_a_verdict(self):
        # M2-D23: under the open rule, a fetch or the vendoring that runs out of the screen budget is
        # the candidate's `budget_exceeded`, with the stage; a failure inside the budget stays
        # infrastructure
        make_repo(self.base, "slow", project())
        v = mg.screen(decided(budget_s={**decided()["budget_s"], "screen": 0}), cand(0, "slow", "f" * 40),
                      str(self.out / "slow"), str(self.work / "slow"))
        self.assertEqual((v["result"], mq.kind(v["result"]), v["budget"], v["stage"]),
                         ("budget_exceeded", "candidate", "screen", "root_fetch"))
        v = mg.screen(decided(), cand(0, "slow", "f" * 40), str(self.out / "slow2"), str(self.work / "slow2"))
        self.assertEqual(v["result"], "root_fetch_failed")
        os.environ["FAKE_VENDOR_SLEEP"] = "30"
        v = self.screen("vslow", project(), rule=decided(budget_s={**decided()["budget_s"], "screen": 4}))
        self.assertEqual((v["result"], v["budget"], v["stage"]), ("budget_exceeded", "screen", "vendor"))
        # without strata (the superseded scope) the same is the infrastructure failure it was
        v = self.screen("vslow-r", project(), rule=cutoff_rule(RULE) | {"budget_s": {**RULE["budget_s"], "screen": 4}},
                        created="2026-02-01T00:00:00Z")
        self.assertEqual((v["result"], mq.kind(v["result"])), ("vendor_fetch_failed", "infrastructure"))

    def test_a_failed_pull_is_infrastructure(self):
        os.environ["FAKE_PULL_FAIL"] = "1"
        v = self.screen("pull", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("docker_error", "infrastructure"))

    def test_an_unpinned_image_stops(self):
        os.environ["FB_IMAGE"] = "ghcr.io/fission-systems/freshbench-build-lang:latest"
        with self.assertRaises(SystemExit):
            self.screen("unpinned", project())

    def test_a_network_failure_is_retried_then_infrastructure_a_candidate_failure_is_not(self):
        counter = self.t / "vendor-count"
        os.environ.update(FAKE_VENDOR_COUNT=str(counter),
                          FAKE_VENDOR_FAIL="go: a.org/x@v1.0.0: Get \"https://proxy.golang.org/a.org/x/@v/v1.0.0.zip\": "
                                           "dial tcp: lookup proxy.golang.org: i/o timeout")
        v = self.screen("net", project())
        self.assertEqual((v["result"], mq.kind(v["result"]), v["vendor_attempts"]),
                         ("vendor_fetch_failed", "infrastructure", RULE["vendor_attempts"]))
        self.assertEqual(counter.read_text(), str(RULE["vendor_attempts"]))
        counter.unlink()
        for msg in ("go: a.org/x@v1.0.0: reading https://proxy.golang.org/a.org/x/@v/v1.0.0.zip: 404 Not Found",
                    "verifying a.org/x@v1.0.0: checksum mismatch",
                    "go: updates to go.mod needed; to update it:\n\tgo mod tidy"):
            os.environ["FAKE_VENDOR_FAIL"] = msg
            name = f"cand{len(self.calls())}"
            v = self.screen(name, project())
            self.assertEqual((v["result"], mq.kind(v["result"]), v["vendor_attempts"]),
                             ("vendor_failed", "candidate", 1), msg)
            self.assertIn(msg.split("\n")[0][-20:], v["why"])
            self.assertEqual(counter.read_text(), "1")
            counter.unlink()

    def test_the_dependency_gates(self):
        # mq.dependency_licenses(rule, src, deps, within="vendor"): a licence file per vendored module
        for mods, want, why in (
                ([mod("a.org/x"), mod("r.org/y", replace="../y")], "dependency_replaced", ["r.org/y@v1.0.0 => ../y"]),
                ([mod("a.org/x"), mod("n.org/y", licence=None)], "dependency_license_missing", ["n.org/y@v1.0.0"]),
                # a text no gate knows passes: it is not read
                ([mod("a.org/x"), mod("s.org/y", licence=ODD)], "screened", None),
                # a licence file under vendor/ of no module a package comes from is recorded
                ([mod("a.org/x"), mod("u.org/y", packages=0)], "screened", None),
                ([mod("a.org/x"), mod("b.org/y")], "screened", None)):
            os.environ["FAKE_MODULES"] = json.dumps(mods)
            name = f"dep{len(self.calls())}"
            v = self.screen(name, project())
            self.assertEqual(v["result"], want, (mods[-1], v))
            self.assertEqual(mq.kind(v["result"]), "pass" if want == "screened" else "candidate")
            if why is not None:
                self.assertEqual(v["why"], why)
            if want != "dependency_replaced":
                stray = ["vendor/u.org/y/LICENSE"] if mods[-1]["path"] == "u.org/y" else []
                self.assertEqual(v["dependency_license_record"]["outside_every_dependency"], stray)

    def replaced(self, name, mods, **files):
        os.environ["FAKE_MODULES"] = json.dumps(mods)
        return self.screen(name, project(**files))

    def test_a_module_replaced_by_a_pinned_module_is_held_to_the_same_gate(self):
        # M2-D30: 42 of the 200 measured candidates replace a module; go.sum pins what replaces it
        v = self.replaced("fork", [mod("a.org/x"), mod("r.org/y", replace="s.org/y v1.2.0")])
        self.assertEqual(v["result"], "screened", v)
        deps = v["dependency_license_record"]["dependencies"]
        self.assertEqual(deps["r.org/y@v1.0.0"], {"dir": "vendor/r.org/y", "files": ["vendor/r.org/y/LICENSE"],
                                                  "replacement": {"Path": "s.org/y", "Version": "v1.2.0"}})
        self.assertNotIn("replacement", deps["a.org/x@v1.0.0"])
        # its own licence file, never the project's
        v = self.replaced("bare", [mod("r.org/y", replace="s.org/y v1.2.0", licence=None)])
        self.assertEqual((v["result"], v["why"]), ("dependency_license_missing", ["r.org/y@v1.0.0"]))

    def test_a_module_replaced_by_a_directory_of_the_repository_is_the_repositorys(self):
        api = {"staging/api/go.mod": "module r.org/api\n", "staging/api/a.go": "package api\n"}
        r = mod("r.org/api", replace="./staging/api", licence=None)
        v = self.replaced("own", [r], **api)  # no licence of its own: the nearest directory's above it
        self.assertEqual(v["result"], "screened", v)
        want = {"dir": "vendor/r.org/api", "files": [], "replacement": {"Path": "./staging/api", "Version": None}}
        self.assertEqual(v["dependency_license_record"]["dependencies"]["r.org/api@v1.0.0"],
                         {**want, "repository_files": ["LICENSE"]})
        v = self.replaced("near", [r], **api, **{"staging/COPYING": ODD})
        self.assertEqual(v["dependency_license_record"]["dependencies"]["r.org/api@v1.0.0"]["repository_files"],
                         ["staging/COPYING"])
        # the licence `go mod vendor` copied is the module's own
        v = self.replaced("copied", [mod("r.org/api", replace="./staging/api")], **api)
        self.assertEqual(v["dependency_license_record"]["dependencies"]["r.org/api@v1.0.0"],
                         {**want, "files": ["vendor/r.org/api/LICENSE"]})
        # no licence file in the directory or above it, although the tree has one elsewhere
        v = self.replaced("none", [r], LICENSE=None, **api, **{"cmd/LICENSE": MIT})
        self.assertEqual((v["result"], v["why"]), ("dependency_license_missing", ["r.org/api@v1.0.0"]))

    def test_a_submodules_directory_is_not_the_repositorys(self):
        with tempfile.TemporaryDirectory() as d:
            for rel in ("LICENSE", "ext/fork/sub/a.go", "vendor/r.org/y/a.go"):
                p = Path(d) / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text("x\n")
            (Path(d) / "vendor" / "modules.txt").write_text("# r.org/y v1.0.0 => ./ext/fork/sub\n## explicit\nr.org/y\n")
            self.assertEqual(mg.dependency_gate(decided(), d)[0], None)
            (Path(d) / "ext" / "fork" / ".git").write_text("gitdir: ../../.git/modules/ext/fork\n")  # as git checks one out
            res, why, _ = mg.dependency_gate(decided(), d)
            self.assertEqual((res, why), ("dependency_license_missing", ["r.org/y@v1.0.0"]))
            (Path(d) / "ext" / "fork" / "LICENSE").write_text("x\n")
            res, _, rec = mg.dependency_gate(decided(), d)
            self.assertEqual((res, rec["dependency_license_record"]["dependencies"]["r.org/y@v1.0.0"]["repository_files"]),
                             (None, ["ext/fork/LICENSE"]))

    def test_what_a_replacement_may_be(self):
        with tempfile.TemporaryDirectory() as d:
            t = Path(d).resolve() / "t"
            (t / "a" / "b c").mkdir(parents=True)
            (t.parent / "out").mkdir()
            (t / "file").write_text("")
            os.symlink(t.parent / "out", t / "link")
            for text, want in (("s.org/y v1.2.0", {"Path": "s.org/y", "Version": "v1.2.0"}),
                               ("s.org/y v0.0.0-20260101000000-abcdefabcdef",
                                {"Path": "s.org/y", "Version": "v0.0.0-20260101000000-abcdefabcdef"}),
                               ("./a", {"Path": "./a", "Version": None}),
                               ("./a/b c", {"Path": "./a/b c", "Version": None}),
                               ("./a/../a", {"Path": "./a/../a", "Version": None}),
                               ("./", {"Path": "./", "Version": None}),
                               ("../t/a", None), ("../out", None), ("/etc", None), (str(t / "a"), None),
                               ("./a/../../out", None), ("./link", None), ("./file", None), ("./absent", None),
                               ("s.org/y", None), ("s.org/y main", None), ("s.org/y v1.0.0 x", None), ("", None)):
                self.assertEqual(mg.replacement(str(t), text), want, text)

    def test_a_nested_modules_licence_is_never_its_parents(self):
        parent = {**mod("a.org/x", licence=None), "files": {"x.go": "package x\n", "v2/LICENSE": MIT}}
        os.environ["FAKE_MODULES"] = json.dumps([parent, mod("a.org/x/v2", version="v2.0.0", licence=None)])
        v = self.screen("nested", project())
        self.assertEqual((v["result"], v["why"]), ("dependency_license_missing", ["a.org/x@v1.0.0"]), v)

    def test_a_rule_without_github_osi_stops_before_the_network(self):
        rule = decided()
        rule["candidates"] = {**rule["candidates"], "licenses": {"mit": "MIT"}}
        del rule["license_gate"]
        with self.assertRaises(SystemExit) as e:
            self.screen("gate", project(), rule=rule)
        self.assertIn("github-osi", str(e.exception))
        self.assertEqual(self.calls(), [])


# ---- build ------------------------------------------------------------------------------------

class BuildTest(Case):
    def setUp(self):
        super().setUp()
        src = self.t / "tree-src"
        for rel, text in project(**{"vendor/modules.txt": "# a.org/x v1.0.0\na.org/x\n"}).items():
            p = src / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        self.tree = self.t / "tree" / "src.tar.gz"
        self.sha = mq.pack_tree(str(src), str(self.tree))

    def build(self, arch="aarch64", rule=None, sha=None):
        self.n = getattr(self, "n", 0) + 1
        return mg.build(rule or decided(), cand(0, "p", "c" * 40), arch, str(self.out / f"j{self.n}"),
                        str(self.work / f"j{self.n}"), str(self.tree), sha or self.sha)

    def test_two_builds_per_arch_offline_confined_counted_and_stripped(self):
        for arch, goarch in RULE["goarch"].items():
            v = self.build(arch)
            self.assertEqual(v["result"], "qualifies", v)
            pre = "" if arch == "x86_64" else "aarch64-"
            self.assertEqual(sorted(v["builds"]), sorted(f"{pre}gc-{c}" for c in RULE["configs"]))
            self.assertEqual(v["builds"][f"{pre}gc-Nl"]["eligible"], 80)
            self.assertNotIn("eligible", v["builds"][f"{pre}gc-default"])
            builds = [c for c in self.calls() if "build_go" in c]
            self.assertEqual(builds[0][-2], "Nl")  # the counted gate first
            self.assertTrue(all(f"FB_GO_ARCH={goarch}" in c for c in builds))
            for c in builds:
                self.assertIn("--network none", " ".join(c))
                self.assertIn("/src:ro", " ".join(c))
            self.assertEqual([c for c in self.calls() if c[0] == "count-go"], [["count-go", f"{pre}gc-Nl"]])
            self.assertEqual(len([c for c in self.calls() if "fb_postbuild" in c]), len(RULE["configs"]))
            snap = self.out / f"j{self.n}" / "snap" / f"{pre}gc-default"
            for kind in ("stripped", "stripped-no-pclntab"):
                self.assertTrue((snap / kind / "p").is_file(), kind)
            self.log.unlink()

    def test_the_minimum_is_inclusive_and_counted_on_the_snapshot(self):
        os.environ["FAKE_ROWS"] = "50"
        self.assertEqual(self.build()["result"], "qualifies")
        os.environ["FAKE_ROWS"] = "49"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("too_few_functions", "aarch64-gc-Nl"))
        self.assertNotIn("aarch64-gc-default", v["builds"])  # nothing more is built

    def test_a_builder_that_crashed_is_infrastructure(self):
        os.environ["FAKE_CRASH"] = "aarch64-gc-default"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"], mq.kind(v["result"])),
                         ("infrastructure_error", "aarch64-gc-default", "infrastructure"))

    def test_gates_and_their_kinds(self):
        os.environ["FAKE_FAIL"] = "aarch64-gc-default"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"], mq.kind(v["result"])),
                         ("build_failed", "aarch64-gc-default", "candidate"))
        os.environ.pop("FAKE_FAIL")
        os.environ["FAKE_COUNT_FAIL"] = "1"
        v = self.build()
        self.assertEqual((v["result"], mq.kind(v["result"])), ("count_failed", "infrastructure"))
        os.environ.pop("FAKE_COUNT_FAIL")
        os.environ["FAKE_NO_PCLNTAB_MISSING"] = "1"
        v = self.build()
        self.assertEqual((v["result"], mq.kind(v["result"])), ("strip_failed", "candidate"))
        self.assertIn("stripped-no-pclntab", v["why"][0])
        os.environ.pop("FAKE_NO_PCLNTAB_MISSING")
        self.assertEqual(self.build(sha="0" * 64)["result"], "tree_missing")

    def test_a_build_the_image_did_not_make_for_the_arch_is_infrastructure(self):
        os.environ["FAKE_WRONGARCH"] = "gc-default"
        v = self.build("x86_64")
        self.assertEqual((v["result"], v["failed_build"], mq.kind(v["result"])),
                         ("image_mismatch", "gc-default", "infrastructure"))
        self.assertIn("not an x86_64 ELF", v["why"])
        os.environ.pop("FAKE_WRONGARCH")
        self.log.unlink()
        os.environ["FAKE_WRONGENV"] = "aarch64-gc-Nl"
        v = self.build("aarch64")
        self.assertEqual((v["result"], v["failed_build"]), ("image_mismatch", "aarch64-gc-Nl"))
        self.assertEqual([c for c in self.calls() if c[0] == "count-go"], [])  # never counted

    def test_an_unpinned_image_an_unknown_arch_or_a_writable_freshbench_stops(self):
        with self.assertRaises(SystemExit):
            self.build("armv7")
        os.environ["FRESHBENCH_BIN"] = str(self.out / "j99" / "freshbench")
        with self.assertRaises(SystemExit):
            mg.build(decided(), cand(0, "p", "c" * 40), "x86_64", str(self.out / "j99"), str(self.work / "j99"),
                     str(self.tree), self.sha)
        os.environ["FB_IMAGE"] = "ghcr.io/fission-systems/freshbench-build-lang:latest"
        with self.assertRaises(SystemExit):
            self.build()


class SmokeTest(Case):
    def test_the_image_smoke_builds_every_configuration_on_every_architecture(self):
        with mock_env(FB_WORK=str(self.work)):
            self.assertEqual(mg.smoke(decided(), str(ROOT / "build" / "m2_smoke_go")), [])
            builds = [c for c in self.calls() if "build_go" in c]
            self.assertEqual(sorted((c[c.index("env") + 1], c[-2]) for c in builds),
                             sorted((f"FB_GO_ARCH={g}", cfg) for g in RULE["goarch"].values() for cfg in RULE["configs"]))
            os.environ["FAKE_WRONGARCH"] = "gc-Nl"
            probs = mg.smoke(decided(), str(ROOT / "build" / "m2_smoke_go"))
            self.assertEqual(len(probs), 1)
            self.assertTrue(probs[0].startswith("gc-Nl: "), probs)
        self.assertTrue((ROOT / "build" / "m2_smoke_go" / "go.mod").is_file())


# ---- decide (m2_qualify's) with the Go results ------------------------------------------------

class DecideTest(unittest.TestCase):
    def test_go_infrastructure_results_are_retried_and_capped(self):
        for r in ("vendor_fetch_failed", "image_mismatch", "docker_error", "count_failed", "strip_error", "unfinished"):
            self.assertEqual(mq.kind(r), "infrastructure", r)
        for r in ("vendor_failed", "dependency_replaced", "dependency_license_missing",
                  "no_root_go_mod", "go_mod_invalid", "go_version_unsupported", "no_main", "unsupported_object_format"):
            self.assertEqual(mq.kind(r), "candidate", r)
        cands = {"repos": [cand(0, "p", "c" * 40)]}
        rec = None
        for run in ("1", "2"):
            a = {"run_id": run, "result": "vendor_fetch_failed", "kind": "infrastructure", "stage": "screen"}
            rec = mq.fold(decided(), rec, 0, a, None, cands)
        self.assertEqual((rec["result"], rec["final"], len(rec["attempts"])), ("infrastructure_failed_twice", True, 2))

    def test_plan_and_decide_through_the_go_driver_walk_the_bands_of_the_audited_snapshot(self):
        # an open snapshot of ci/test_m2_qualify_open.py's universe, under its rule with Go's keys
        rule = {**json.loads(json.dumps(tqo.RULE)), **{k: RULE[k] for k in (
            "corpus", "goarch", "compilers", "configs", "count_configs", "go_release", "goproxy", "vendor_attempts")}}
        rule["arches"] = ["x86_64", "aarch64"]
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            tqo.write_snapshot(d / "snap", rule)
            cands = mq.load_candidates(str(d / "snap"), rule)
            (d / "r.json").write_text(json.dumps({**rule, "status": "decided"}))
            (d / "p.json").write_text(json.dumps({**rule, "status": "proposed"}))
            drv = [sys.executable, str(ROOT / "build" / "m2_qualify_go.py")]
            env = dict(os.environ, FB_IMAGE=IMAGE, GITHUB_RUN_ID="7")

            def run(*a, **kw):
                return subprocess.run(drv + [str(x) for x in a], capture_output=True, text=True, env=kw.get("env", env))

            p = run("plan", d / "r.json", d / "snap", 4)
            self.assertEqual(p.returncode, 0, p.stderr)
            w = json.loads(p.stdout)
            self.assertEqual([x["band"] for x in w], ["50-499", "500-4999", ">=5000", "50-499"])
            # the header alone is the same snapshot
            self.assertEqual(run("plan", d / "r.json", d / "snap" / "candidates.json", 4).stdout, p.stdout)
            p2 = run("plan", d / "p.json", d / "snap", 4)
            self.assertNotEqual(p2.returncode, 0)
            self.assertIn("proposed", p2.stderr)
            p2 = run("plan", d / "r.json", d / "snap", 4, env=dict(env, FB_IMAGE=OLD_IMAGE))
            self.assertNotEqual(p2.returncode, 0)
            self.assertIn("FB_GO_ARCH", p2.stderr)
            # a snapshot that is not the rule's is refused (load_candidates audits it)
            (d / "o.json").write_text(json.dumps({**rule, "status": "decided", "corpus": "m2-other"}))
            self.assertNotEqual(run("plan", d / "o.json", d / "snap", 4).returncode, 0)
            # a plain candidate list is not an open snapshot
            (d / "c.json").write_text(json.dumps({"repos": [cand(0, "p0", "c" * 40)]}))
            p2 = run("plan", d / "r.json", d / "c.json", 4)
            self.assertNotEqual(p2.returncode, 0)
            self.assertIn("not an open snapshot", p2.stderr)
            # decide: the band of every record, through m2_qualify's band walk
            (d / "w.json").write_text(p.stdout)
            for x in w[:2]:
                c = cands["repos"][x["index"]]
                (d / "v" / f"screen-{c['index']}").mkdir(parents=True)
                (d / "v" / f"screen-{c['index']}" / "screen.json").write_text(
                    json.dumps({**mq.base_record(c), "result": "no_root_go_mod", "run": {"run_id": "7"}}))
            p = run("decide", d / "r.json", d / "snap", d / "v", "--out", d / "o", "--window", d / "w.json")
            self.assertEqual(p.returncode, 0, p.stderr)
            dec = json.loads((d / "o" / "decision.json").read_text())
            self.assertEqual((dec["state"], len(dec["unfinished"])), ("needs_more", 2))
            self.assertIn("bands", dec)
            lines = [json.loads(l) for l in (d / "o" / "qualification.jsonl").read_text().splitlines()]
            self.assertTrue(all("band" in l and "band_index" in l for l in lines))
            # screen refuses a candidate outside its band's pinned prefix before anything runs
            out = [r for r in cands["repos"] if "commit" not in r]
            self.assertTrue(out)
            p = run("screen", d / "r.json", d / "snap", out[0]["index"], d / "s")
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("pinned prefix", p.stderr)
            self.assertFalse((d / "s" / "screen.json").exists())


# ---- the workflows ----------------------------------------------------------------------------

class WorkflowTest(unittest.TestCase):
    def test_manual_one_window_at_a_time_and_every_step_runs_the_go_driver(self):
        import yaml
        text = WORKFLOW.read_text()
        wf = yaml.safe_load(text)
        self.assertEqual(list(wf[True]), ["workflow_dispatch"])
        # the one qualify-m2 lock (ci/test_m2_qualify_open.py WorkflowLockTest checks its plan guard)
        self.assertEqual(wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})
        self.assertEqual(wf["env"], {"RULE": "selection/m2-go/rule.json", "SNAPSHOT": "selection/m2-go",
                                     "PRIOR": "selection/m2-go/qualification.jsonl"})
        self.assertNotIn("CANDIDATES", text)
        for cmd in ("stale", "plan", "screen", "passed", "build", "decide"):
            self.assertIn(f"python3 build/m2_qualify_go.py {cmd}", text)
        for cmd in ("plan", "screen", "build", "decide"):
            self.assertRegex(text, rf'build/m2_qualify_go\.py {cmd} "\$RULE" "\$SNAPSHOT"')
        self.assertNotIn("build/m2_qualify.py ", text)
        self.assertNotIn("m2-cpp", text)
        self.assertNotIn("rust", text.lower())
        self.assertIn("actions/workflows/qualify-m2-go.yml/runs", text)
        # its own pin: moving BUILD_IMAGE_LANG would move m2-cpp's image, and the image it pins
        # predates build_go's FB_GO_ARCH (PRE_ARM64_IMAGES), so Go cannot use it
        self.assertIn('FB_IMAGE="$BUILD_IMAGE_GO" python3 build/m2_qualify_go.py plan', text)
        self.assertNotIn("BUILD_IMAGE_LANG", text)
        pins = dict(re.findall(r"^([A-Z0-9_]+)=(\S+)$", (ROOT / "ci" / "pins.env").read_text(), re.M))
        self.assertRegex(pins["BUILD_IMAGE_GO"], r"^ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}$")
        self.assertNotIn(pins["BUILD_IMAGE_GO"], mg.PRE_ARM64_IMAGES)
        screen = wf["jobs"]["screen"]
        self.assertEqual(screen["permissions"], {"contents": "read", "packages": "read"})
        steps = [s.get("name") for s in screen["steps"]]
        self.assertLess(steps.index("registry login"), steps.index("screen"))
        self.assertLess(steps.index("screen"), steps.index("registry logout"))

    def test_a_sweep_refuses_to_start_during_go_qualification(self):
        # sweep.yml's guard globs every qualify-m2-*.yml, this one included (no per-language step)
        sweep = (ROOT / ".github" / "workflows" / "sweep.yml").read_text()
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", sweep)
        self.assertTrue(WORKFLOW.match("qualify-m2-*.yml"))
        self.assertNotIn("--workflow qualify-m2-go.yml", sweep)

    def test_the_language_image_is_smoked_for_go(self):
        text = (ROOT / ".github" / "workflows" / "image-lang.yml").read_text()
        self.assertIn("build/m2_qualify_go.py smoke selection/m2-go/rule.json build/m2_smoke_go", text)


if __name__ == "__main__":
    unittest.main()
