"""A build command is cut by the rule's build budget, never by the builder's own limit, and a cut
command is `build_timeout`, never `build_failed` (docs/rfc-m2-corpus.md M2-D29).

The builders of the images (build/build_project.py, build_go.py, build_rust.py) stop one command
after 1,500, 1,800 or 3,000 s unless FB_STEP_TIMEOUT says otherwise. The builders run here as they
are, on this host; the drivers run with a stub docker that writes the record a cut build leaves.
"""
import ast
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUILD = ROOT / "build"
sys.path.insert(0, str(BUILD))
import m2_qualify as mq  # noqa: E402
import m2_qualify_go as mg  # noqa: E402
import m2_qualify_rust as mr  # noqa: E402

IMAGE = "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "a" * 64
OPEN = ("m2-c", "m2-cpp-r2", "m2-go", "m2-rust")


def rule_of(corpus):
    return mq.effective_rule(json.loads((ROOT / "selection" / corpus / "rule.json").read_text()))


class BuilderTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = Path(self.tmp.name).resolve()

    def tearDown(self):
        self.tmp.cleanup()

    def project(self, limit):
        """build_project on a Makefile whose one command takes 20 s."""
        src, out = self.t / "src", self.t / "out"
        shutil.rmtree(src, ignore_errors=True)
        shutil.rmtree(out, ignore_errors=True)
        src.mkdir()
        (src / "Makefile").write_text("all:\n\tsleep 20\n")
        env = {k: v for k, v in os.environ.items() if k != "FB_STEP_TIMEOUT"}
        env["FB_PROJECT_WORK_ROOT"] = str(self.t / "work")
        if limit is not None:
            env["FB_STEP_TIMEOUT"] = limit
        p = subprocess.run([sys.executable, str(BUILD / "build_project.py"), str(src), "gcc", "O0", str(out)],
                           env=env, capture_output=True, text=True, timeout=60)
        return p, out / "build.json"

    def test_build_project_cuts_a_command_at_the_given_limit_and_records_it(self):
        p, record = self.project("1")
        self.assertEqual(p.returncode, 0, p.stderr)
        bj = json.loads(record.read_text())
        self.assertEqual((bj["success"], bj["steps"][0]["rc"], bj["step_timeout_s"]), (False, -999, 1))

    def test_a_limit_that_is_no_positive_number_stops_the_builder(self):
        for bad in ("0", "-1", "soon"):
            p, record = self.project(bad)
            self.assertNotEqual(p.returncode, 0, bad)
            self.assertFalse(record.exists(), bad)

    def test_every_builder_takes_the_limit_and_keeps_its_own_without_it(self):
        # unset, a builder and its record are what they were: M1, the pilots and m2-cpp r1
        for name, default in (("build_project.py", "1500"), ("build_go.py", "1800"), ("build_rust.py", "3000")):
            text = (BUILD / name).read_text()
            self.assertIn(f'STEP_TIMEOUT = int(os.environ.get("FB_STEP_TIMEOUT", "{default}"))', text, name)
            run = next(n for n in ast.walk(ast.parse(text)) if isinstance(n, ast.FunctionDef) and n.name == "run")
            self.assertEqual(len(run.args.args), 1, name)  # no call has a limit of its own
            self.assertIn('**({"step_timeout_s": STEP_TIMEOUT} if "FB_STEP_TIMEOUT" in os.environ else {})', text, name)

    def test_the_images_that_build_c_and_cpp_carry_this_builder(self):
        # the base image has its own older `build_project`, which has no such switch
        for name in ("Dockerfile.c", "Dockerfile.lang"):
            text = (BUILD / name).read_text()
            self.assertIn("COPY build_project.py /usr/local/bin/build_project\n", text, name)

    def test_every_pinned_image_of_an_open_rule_was_built_with_the_limit(self):
        # each pin is the image its toolchain record names, and the record has the sha256 of the builder
        # with FB_STEP_TIMEOUT (build/ at 905dc44, the images' commit)
        pins = dict(l.split("=", 1) for l in (ROOT / "ci" / "pins.env").read_text().splitlines()
                    if l and not l.startswith("#"))
        project = "5aa06ff5e9222baad91352d7726fa27a1ca0f3b9c091fc5bc0d0a7137025fedb  /usr/local/bin/build_project\n"
        go = "498fd4ce21c252d7c1d84864f4ceeaf047d4b881f54ae7b3e323846dd96b3f59  /usr/local/bin/build_go.py\n"
        rust = "589e3755a58c7970b0cb15da98de4ebb6f37bb306a46b560186ba2bad9d371bb  /usr/local/bin/build_rust.py\n"
        for var, record, builder in (("BUILD_IMAGE_M2C", "corpus/m2-c", project),
                                     ("BUILD_IMAGE_CPP_R2", "selection/m2-cpp-r2", project),
                                     ("BUILD_IMAGE_GO", "corpus/m2-go", go), ("BUILD_IMAGE_RUST", "corpus/m2-rust", rust)):
            text = (ROOT / record / "toolchains.txt").read_text()
            self.assertIn(f"image={pins[var]}\n", text, var)
            self.assertIn(builder, text, var)
        # what m2-cpp r1 was qualified with does not move
        self.assertEqual(pins["BUILD_IMAGE_LANG"], "ghcr.io/fission-systems/freshbench-build-lang@sha256:"
                         "a6329a7bd3fa2eb82c9851108b0656fb111c24c46adb458214a15fcfcbecc155")


FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, sys
a = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(a) + "\n")
out = [x.split(":")[0] for x in a if x.endswith(":/out")][0]
with open(os.path.join(out, "build.json"), "w") as f:
    f.write(os.environ["FAKE_RECORD"])
'''


class DriverTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = Path(self.tmp.name)
        docker = self.t / "docker"
        docker.write_text(FAKE_DOCKER)
        docker.chmod(docker.stat().st_mode | stat.S_IEXEC)
        self.old = dict(os.environ)
        os.environ.update(FB_DOCKER=str(docker), FAKE_LOG=str(self.t / "log"))
        self.n = 0

    def tearDown(self):
        os.environ.clear()
        os.environ.update(self.old)
        self.tmp.cleanup()

    def run_build(self, rule, record):
        self.n += 1
        d = self.t / f"b{self.n}"
        os.environ["FAKE_RECORD"] = json.dumps(record)
        args = (rule, IMAGE, str(self.t), str(d / "builds"), "x")
        logs = str(d / "logs")
        if rule["corpus"] == "m2-go":
            return mg.run_build(*args, "Nl", "amd64", logs)
        if rule["corpus"] == "m2-rust":
            return mr.run_build(*args, "O0", "x86_64-unknown-linux-gnu", logs)
        return mq.run_build(*args, "gcc", "O0", "x86_64", logs)

    @staticmethod
    def cut(**kw):
        return {"success": False, "steps": [{"cmd": "a", "rc": 0}, {"cmd": "b", "rc": -999, "secs": 9.0}], **kw}

    def test_every_open_rule_gives_its_build_budget_to_the_builder(self):
        for corpus in OPEN:
            rule = rule_of(corpus)
            self.assertEqual(self.run_build(rule, {"success": False, "steps": []})[0], "ok", corpus)
            call = json.loads((self.t / "log").read_text().splitlines()[-1])
            want = f"FB_STEP_TIMEOUT={rule['budget_s']['build']}"
            self.assertEqual(call[call.index(want) - 1], "-e", corpus)

    def test_a_cut_command_is_a_timeout(self):
        for corpus in OPEN:
            rule = rule_of(corpus)
            got = self.run_build(rule, self.cut(step_timeout_s=rule["budget_s"]["build"]))
            self.assertEqual(got, ("timeout", None), corpus)

    def test_a_failed_command_stays_a_failure(self):
        for steps in ([{"rc": 1}], [], None, "x", [None, 3]):
            rule = rule_of("m2-c")
            self.assertEqual(self.run_build(rule, {"success": False, "steps": steps})[0], "ok", steps)

    def test_an_image_whose_builder_cut_at_its_own_limit_is_refused(self):
        # grpc (run 51060180970): cut after 1,500 s by the builder, although its budget was 6 hours
        for corpus in OPEN:
            for kw in ({}, {"step_timeout_s": 1500}):
                with self.assertRaisesRegex(SystemExit, "FB_STEP_TIMEOUT"):
                    self.run_build(rule_of(corpus), self.cut(**kw))

    def test_the_image_smoke_refuses_a_builder_without_the_limit(self):
        # before the push, so no such image is ever pinned
        rule = rule_of("m2-c")
        want = rule["budget_s"]["build"]
        self.assertIsNone(mq.limit_problem(rule, {"step_timeout_s": want}))
        for bj in ({}, {"step_timeout_s": want - 1}):
            self.assertIn("FB_STEP_TIMEOUT", mq.limit_problem(rule, bj))
        self.assertIsNone(mq.limit_problem(json.loads((ROOT / "selection/m2-cpp/rule.json").read_text()), {}))
        for driver in ("m2_qualify.py", "m2_qualify_go.py"):
            text = (BUILD / driver).read_text()
            self.assertIn("limit_problem(rule, bj)", text[text.index("def smoke("):], driver)
        wf = (ROOT / ".github" / "workflows" / "image-lang.yml").read_text()
        self.assertIn("m2_qualify.py smoke selection/m2-cpp-r2/rule.json build/m2_smoke |", wf)
        self.assertLess(wf.index("smoke selection/m2-cpp-r2"), wf.index('docker push "$img"'))
        self.assertIn("grep -q FB_STEP_TIMEOUT /usr/local/bin/build_rust.py", wf)  # Rust has no smoke here

    def test_r1_is_unchanged(self):
        rule = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())
        status, bj = self.run_build(rule, self.cut())
        self.assertEqual((status, bj["success"]), ("ok", False))
        self.assertNotIn("FB_STEP_TIMEOUT", (self.t / "log").read_text())


class BuildSystemTest(unittest.TestCase):
    def test_the_screen_knows_the_builders_build_systems(self):
        # every file name build_project's detection asks for; `configure` also has to be executable
        tree = ast.parse((BUILD / "build_project.py").read_text())
        chain = next(n for n in tree.body if isinstance(n, ast.If)
                     and isinstance(n.test, ast.Call) and getattr(n.test.func, "id", "") == "has")
        names = set()
        while True:
            names |= {a.value for c in ast.walk(chain.test) if isinstance(c, ast.Call)
                      and getattr(c.func, "id", "") == "has" for a in c.args}
            if not (len(chain.orelse) == 1 and isinstance(chain.orelse[0], ast.If)):
                break
            chain = chain.orelse[0]
        self.assertEqual(names, {*mq.BUILD_FILES, "configure"})

    def test_what_counts_as_a_build_system(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            self.assertFalse(mq.has_build_system(d))
            (root / "sub").mkdir()
            (root / "sub" / "Makefile").write_text("all:\n")  # the root only, as the builder
            (root / "configure").write_text("#!/bin/sh\n")
            (root / "configure").chmod(0o644)
            self.assertFalse(mq.has_build_system(d))
            (root / "configure").chmod(0o755)
            self.assertTrue(mq.has_build_system(d))
            (root / "configure").unlink()
            for name in mq.BUILD_FILES:
                (root / name).write_text("")
                self.assertTrue(mq.has_build_system(d), name)
                (root / name).unlink()
            os.symlink("nowhere", root / "Makefile")  # what a link leads to is the build's to find out
            self.assertTrue(mq.has_build_system(d))

    def test_both_open_c_rules_ask_for_one(self):
        for corpus, want in (("m2-c", True), ("m2-cpp-r2", True), ("m2-cpp", None)):
            rule = json.loads((ROOT / "selection" / corpus / "rule.json").read_text())
            self.assertIs(rule.get("require_build_system"), want, corpus)


if __name__ == "__main__":
    unittest.main()
