"""The RE-truth rebuild (docs/re-truth.md): the two-link wrapper, the confinement of the
rebuild script, the M1 fetch and the workflow's limits."""

import gzip
import importlib.util
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "ci" / "re_truth_rebuild.sh"
WORKFLOW = ROOT / ".github" / "workflows" / "re-truth.yml"


def load(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / "ci" / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


fbcc = load("re_truth_fbcc")
fetch = load("re_truth_fetch")


class TwoLinks(unittest.TestCase):
    def test_the_plain_command_is_the_image_wrapper_unchanged(self):
        for args in (["-o", "prog", "a.o", "-lm"], ["-c", "a.c", "-o", "a.o"], ["--fb-version"]):
            cmd = fbcc.command("/usr/local/bin/fbcc-gcc", args)
            self.assertEqual(cmd[1:], ["/usr/local/lib/fbretruth/fbcc-gcc"] + args)

    def test_only_a_link_gets_a_second_link(self):
        for args in (["-o", "prog", "a.o", "b.o"], ["-shared", "-o", "lib.so", "x.o"],
                     ["-o", "prog", "prog.c"], ["a.o"]):
            self.assertTrue(fbcc.is_link(args), args)
        for args in (["-c", "a.c", "-o", "a.o"], ["-E", "a.c"], ["-S", "a.c"], ["-M", "a.c"],
                     ["-r", "a.o", "-o", "b.o"], ["--fb-version"], ["--version"], ["-dumpversion"],
                     ["-print-file-name=crtbegin.o"], ["-###", "a.c"], []):
            self.assertFalse(fbcc.is_link(args), args)

    def test_the_second_link_writes_beside_the_build_never_into_it(self):
        cmd = fbcc.relocs_command("/x/fbcc-clang", ["-O2", "-o", "out/prog", "a.o"], "/out/c/relocs",
                                  "/tmp/fbwork/clang-O2/src")
        self.assertEqual(cmd[-1], "-Wl,--emit-relocs")
        self.assertEqual(cmd[2:-1], ["-O2", "-o", "/out/c/relocs/tmp__fbwork__clang-O2__src__out__prog",
                                     "a.o"])
        # -oFILE and no -o at all
        cmd = fbcc.relocs_command("fbcc-gcc", ["-oprog", "a.o"], "/r", "/w")
        self.assertIn("-o/r/w__prog", cmd)
        cmd = fbcc.relocs_command("fbcc-gcc", ["a.o"], "/r", "/w")
        self.assertEqual(cmd[-3:], ["-o", "/r/w__a.out", "-Wl,--emit-relocs"])

    def test_the_key_is_freshbenchs(self):
        # retruth::relocs_key normalizes the same way (tests in retruth.rs)
        self.assertEqual(fbcc.relocs_key("x/../prog", "/tmp/fbwork/gcc-O2/src/."),
                         "tmp__fbwork__gcc-O2__src__prog")

    def test_every_name_build_project_calls_the_wrapper_by(self):
        for name in ("fbcc-gcc", "fbcc-clang", "fbcxx-gcc", "fbcxx-clang"):
            self.assertEqual(fbcc.image_wrapper(f"/usr/local/bin/{name}"),
                             f"/usr/local/lib/fbretruth/{name}")
        # build_project.py's cross symlinks: <triplet>-gcc/-cc/-clang/-g++/-c++/-clang++
        for triplet in ("i686-linux-gnu", "aarch64-linux-gnu", "arm-linux-gnueabihf"):
            for n in ("gcc", "cc", "clang", "g++", "c++", "clang++"):
                name = f"{triplet}-{n}"
                self.assertEqual(fbcc.image_wrapper(f"/tmp/fbwork/bin-x/{name}"),
                                 f"/usr/local/lib/fbretruth/{name}", name)
        with self.assertRaises(SystemExit):
            fbcc.image_wrapper("/usr/bin/gcc")

    def test_the_rebuild_script_links_every_name(self):
        self.assertIn('ci/re_truth_fbcc.py" --names', SCRIPT.read_text())
        out = subprocess.run([sys.executable, str(ROOT / "ci" / "re_truth_fbcc.py"), "--names"],
                             capture_output=True, text=True, check=True).stdout.split()
        self.assertEqual(out, fbcc.NAMES)

    def test_two_links_run_end_to_end_with_a_stand_in_compiler(self):
        """The wrapper runs the plain command, then the relocation link into relocs/ without the
        log variables; a stand-in image wrapper records what it was given."""
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            lib = d / "lib"
            lib.mkdir()
            record = d / "calls.jsonl"
            (lib / "fbcc").write_text(
                "import json, os, sys\n"
                f"open({str(record)!r}, 'a').write(json.dumps([os.path.basename(sys.argv[0]), "
                "sys.argv[1:], 'FB_LOG' in os.environ]) + '\\n')\n")
            os.symlink("fbcc", lib / "aarch64-linux-gnu-gcc")
            out = d / "out" / "cfg"
            out.mkdir(parents=True)
            env = dict(os.environ, FB_LOG=str(out / "tu_log.jsonl"), FB_IDIR=str(out / "i"))
            code = (
                "import runpy, sys; m = runpy.run_path(sys.argv[1], run_name='x'); "
                "m['main'].__globals__['IMAGE_WRAPPER_DIR'] = sys.argv[2]; "
                "sys.argv = sys.argv[3:]; sys.exit(m['main']())"
            )
            def wrap(*args):
                subprocess.run([sys.executable, "-c", code, str(ROOT / "ci" / "re_truth_fbcc.py"),
                                str(lib), str(d / "bin" / "aarch64-linux-gnu-gcc"), *args],
                               cwd=d, env=env, check=True)

            # a compile runs once, unchanged
            wrap("-c", "a.c", "-o", "a.o")
            calls = [json.loads(line) for line in record.read_text().splitlines()]
            self.assertEqual(calls, [["aarch64-linux-gnu-gcc", ["-c", "a.c", "-o", "a.o"], True]])
            record.unlink()
            # a link runs twice
            wrap("-o", "prog", "a.o")
            calls = [json.loads(line) for line in record.read_text().splitlines()]
            self.assertEqual(len(calls), 2)
            self.assertEqual(calls[0], ["aarch64-linux-gnu-gcc", ["-o", "prog", "a.o"], True])
            name, args, logged = calls[1]
            self.assertEqual(name, "aarch64-linux-gnu-gcc")
            self.assertFalse(logged)
            self.assertEqual(args[-1], "-Wl,--emit-relocs")
            self.assertTrue(args[1].startswith(str(out / "relocs") + "/"), args)


def build_function(text):
    m = re.search(r"^build\(\) \{.*?^\}", text, re.S | re.M)
    if m is None:
        raise AssertionError("re_truth_rebuild.sh has no build() function")
    return m.group(0).replace("\\\n", " ")


class Confinement(unittest.TestCase):
    """As ci/test_qualify_sandbox.py pins ci/qualify_arch.sh (#127): the project's build system
    is untrusted code."""

    def setUp(self):
        self.text = SCRIPT.read_text()
        self.build = build_function(self.text)

    def test_every_container_is_confined(self):
        limits = " ".join(re.search(r"^limits=\((.*?)\)", self.text, re.S | re.M).group(1).split())
        for flag in ("--network none", "--cap-drop ALL", "--security-opt no-new-privileges",
                     "--pids-limit 4096", "--memory 12g", "--memory-swap 12g"):
            self.assertIn(flag, limits, flag)
        runs = re.findall(r"docker run[^\n]*", self.text)
        self.assertGreaterEqual(len(runs), 3)
        for run in runs:
            self.assertIn('"${limits[@]}"', run, run)

    def test_a_build_mounts_only_its_own_output_directory(self):
        mounts = re.findall(r'-v\s+"([^"]+)"', self.build)
        writable = [m for m in mounts if not m.endswith(":ro")]
        self.assertEqual(writable, ["$out/builds/$1-$2:/out/$1-$2"], mounts)
        for ro in ("$src:/src:ro", "$wrap/fbcc:/usr/local/bin/fbcc:ro",
                   "$wrap/lib:/usr/local/lib/fbretruth:ro"):
            self.assertIn(ro, mounts)

    def test_the_script_never_writes_into_a_mounted_directory(self):
        mounted = {m.split(":")[0] for m in re.findall(r'-v\s+"([^"]+)"', self.text)
                   if not m.endswith(":ro")}
        writes = re.findall(r'(?:>|tee)\s*"([^"]+)"', self.text)
        writes += [w.rstrip("/") for w in re.findall(r'cp\s.*"([^"]+)"\s*(?:\\;)?\)?\s*$', self.text, re.M)]
        self.assertTrue(writes)
        for target in writes:
            for source in mounted:
                src = source.replace("$1-$2", "")
                self.assertFalse(target == source or target.startswith(src),
                                 f"the script writes {target} inside the mounted {source}")
            self.assertTrue(target.startswith(("$logs/", "$meta/", "$wrap/", "$out/upload")), target)

    def test_packs_are_read_back_as_regular_files_only(self):
        self.assertIn("find . -type f -name '*.json.gz'", self.text)
        self.assertIn('path: "${{ runner.temp }}/rt/upload"', WORKFLOW.read_text())

    def test_the_logs_step_does_not_follow_planted_links(self):
        wf = WORKFLOW.read_text()
        chowns = re.findall(r"chown\s+(-\S+)", wf)
        self.assertTrue(chowns)
        for flags in chowns:
            self.assertIn("h", flags, flags)
        self.assertIn("logs/*.log", wf)
        self.assertNotIn("builds/*.log", wf)


class Fetch(unittest.TestCase):
    def test_only_this_jobs_binaries_are_fetched(self):
        lines = [json.dumps(x) for x in (
            {"path": "binaries/gcc-O0/p/a", "sha256": "1", "kind": "binary", "project": "p", "arch": "x86_64"},
            {"path": "stripped/gcc-O0/p/a", "sha256": "2", "kind": "stripped", "project": "p", "arch": "x86_64"},
            {"path": "sources/x86_64/p/a.c", "sha256": "3", "kind": "source", "project": "p", "arch": "x86_64"},
            {"path": "truth/gcc-O0/p/targets.json", "sha256": "4", "kind": "ground_truth", "project": "p",
             "arch": "x86_64"},
            {"path": "binaries/i686-gcc-O0/p/a", "sha256": "5", "kind": "binary", "project": "p", "arch": "i686"},
            {"path": "binaries/gcc-O0/q/a", "sha256": "6", "kind": "binary", "project": "q", "arch": "x86_64"},
        )]
        self.assertEqual(fetch.wanted(lines, "p", "x86_64"),
                         [("binaries/gcc-O0/p/a", "1"), ("stripped/gcc-O0/p/a", "2")])

    def test_no_path_leaves_the_destination(self):
        def line(path, project="p"):
            return json.dumps({"path": path, "sha256": "1", "kind": "binary", "project": project,
                               "arch": "x86_64"})
        bad = ["binaries/gcc-O0/p/../../../etc/x", "binaries/../p/x/y", "/binaries/gcc-O0/p/x",
               "binaries/gcc-O0/p/sub/x", "binaries/gcc-O0/p/..", "binaries/gcc-O0/p/.",
               "binaries/gcc-O0//x", "binaries/gcc-O0/q/x", "binaries/gcc-O0/p/a\\b"]
        self.assertEqual(fetch.wanted([line(b) for b in bad], "p", "x86_64"), [])
        self.assertEqual(fetch.wanted([line("binaries/gcc-O0/p/x")], "p", "x86_64"),
                         [("binaries/gcc-O0/p/x", "1")])

    def test_the_url_is_the_pinned_revision(self):
        self.assertEqual(fetch.url("abc", "binaries/b/p/x"),
                         "https://huggingface.co/datasets/sjkim1127/freshbench-v2/resolve/abc/m1/binaries/b/p/x")

    def test_a_file_whose_sha256_is_not_the_manifests_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            target = Path(d) / "binaries/b/p/x"
            target.parent.mkdir(parents=True)
            target.write_bytes(b"planted")
            real = fetch.urllib.request.urlopen

            class Resp:
                def __enter__(self):
                    return self

                def __exit__(self, *a):
                    return False

                def read(self):
                    return b"not what the manifest says"

            fetch.urllib.request.urlopen = lambda *a, **k: Resp()
            try:
                with self.assertRaises(SystemExit):
                    fetch.fetch("rev", "binaries/b/p/x", "0" * 64, d, tries=1)
            finally:
                fetch.urllib.request.urlopen = real

    def test_the_m1_manifest_gives_both_kinds_per_binary(self):
        with gzip.open(ROOT / "corpus" / "m1" / "manifest.jsonl.gz", "rt") as f:
            lines = f.readlines()
        files = fetch.wanted(lines, "ComposersDesktop__CDP8", "armv7")
        self.assertTrue(files)
        self.assertEqual(sum(1 for p, _ in files if p.startswith("binaries/")),
                         sum(1 for p, _ in files if p.startswith("stripped/")))


class Workflow(unittest.TestCase):
    def setUp(self):
        self.text = WORKFLOW.read_text()
        self.wf = yaml.safe_load(self.text)

    def test_manual_only_and_read_only(self):
        on = self.wf.get("on", self.wf.get(True))
        self.assertEqual(list(on), ["workflow_dispatch"])
        self.assertEqual(self.wf["permissions"], {"contents": "read"})
        for name, job in self.wf["jobs"].items():
            self.assertNotIn("permissions", job, name)

    def test_at_most_40_jobs_at_once_on_hosted_runners(self):
        self.assertIn("if not 1 <= par <= 40", self.text)
        for name, job in self.wf["jobs"].items():
            self.assertEqual(job["runs-on"], "ubuntu-24.04", name)
        self.assertIn("max-parallel", self.wf["jobs"]["rebuild"]["strategy"])

    def test_nothing_is_published_or_installed(self):
        for word in ("upload_folder", "upload_file", "create_commit", "HfApi", "HF_TOKEN", "secrets.",
                     "pip install"):
            self.assertNotIn(word, self.text)

    def test_the_report_never_runs_without_a_plan(self):
        report = self.wf["jobs"]["report"]
        self.assertIn("plan", report["needs"])
        self.assertIn("needs.plan.result == 'success'", report["if"])
        self.assertIn("--manifest corpus/m1/manifest.jsonl.gz", self.text)

    def test_jobs_and_artifact_names_do_not_repeat(self):
        self.assertIn("names one project twice", self.text)
        self.assertIn("must not repeat", self.text)


if __name__ == "__main__":
    unittest.main()
