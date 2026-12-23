"""The image builders against a project's own inputs (docs/rfc-m2-corpus.md M2-D31).

Three defects of our own builders made a project's build fail, or be booked as its failure:

* a cross build's `<triplet>-<name>` compilers were links to the wrapper, which reads the compiler
  and the language from the name it runs under;
* output, arguments or names that are not UTF-8 crashed a builder, and a crashed builder was the
  candidate's `build_failed`;
* an autogen.sh that runs ./configure itself ran it without --host in a cross build.

The builders and the wrapper run here as they are, on this host, with stand-ins for the compilers.
The compiler-name, bytes and autogen cases also run with the real compilers and autoconf in the image
before a push (build/builder_smoke.py).
"""
import contextlib
import importlib.util
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BUILD = ROOT / "build"
sys.path.insert(0, str(BUILD))
import m2_qualify as mq  # noqa: E402

TRIPLETS = {"i686": "i686-linux-gnu", "aarch64": "aarch64-linux-gnu", "armv7": "arm-linux-gnueabihf"}
NAMES = ("gcc", "cc", "clang", "g++", "c++", "clang++")
# fbcc.py's compiler call is recorded and not run
STUB = r'''
import json, os, subprocess
def _call(cmd, **kw):
    with open(os.environ["FBCC_LOG"], "a") as f:
        f.write(json.dumps(cmd) + "\n")
    return 0
subprocess.call = _call
'''


def script(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text if isinstance(text, bytes) else text.encode())
    path.chmod(0o755)


def load(name):
    spec = importlib.util.spec_from_file_location("m2builders_" + name, BUILD / f"{name}.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = Path(self.tmp.name).resolve()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("FB_") and k != "CONFIG_SITE"}
        self.env.update(PYTHONUTF8="1", FB_PROJECT_WORK_ROOT=str(self.t / "work"),
                        FB_GO_WORK_ROOT=str(self.t / "work"), FB_RUST_WORK_ROOT=str(self.t / "work"))

    def tearDown(self):
        self.tmp.cleanup()

    def project(self, files):
        src = self.t / "src"
        shutil.rmtree(src, ignore_errors=True)
        src.mkdir()
        for name, text in files.items():
            script(src / name, text)
        return src

    def build(self, files, fam="gcc", arch="x86_64"):
        out = self.t / f"out-{fam}-{arch}"
        shutil.rmtree(out, ignore_errors=True)
        p = subprocess.run([sys.executable, str(BUILD / "build_project.py"), str(self.project(files)), fam, "O0",
                            str(out), arch], env=self.env, capture_output=True, timeout=120)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))
        return json.loads((out / "build.json").read_bytes().decode()), out


class CrossNameTest(Case):
    def test_every_cross_compiler_name_runs_the_builds_compiler_and_language(self):
        image = self.t / "image"  # the image's /usr/local/bin: fbcc and its four links
        image.mkdir()
        shutil.copy(BUILD / "fbcc.py", image / "fbcc")
        (image / "fbcc").chmod(0o755)
        for n in ("fbcc-gcc", "fbcc-clang", "fbcxx-gcc", "fbcxx-clang"):
            (image / n).symlink_to("fbcc")
        script(self.t / "site" / "sitecustomize.py", STUB)
        (self.t / "names").mkdir()
        wrong = []
        for arch, triplet in TRIPLETS.items():
            for fam in ("gcc", "clang"):
                self.build({"Makefile": "all:\n\t@true\n"}, fam, arch)
                for name in NAMES:
                    made = self.t / "work" / f"bin-{arch}-{fam}" / f"{triplet}-{name}"
                    here = self.t / "names" / made.name  # the same file, with /usr/local/bin moved to image/
                    here.unlink(missing_ok=True)
                    if made.is_symlink():
                        here.symlink_to(image / Path(os.readlink(made)).name)
                    else:
                        script(here, made.read_text().replace("/usr/local/bin/", f"{image}/"))
                    log = self.t / "log"
                    log.unlink(missing_ok=True)
                    subprocess.run([str(here), "-c", "a.c"], check=True, capture_output=True,
                                   env=dict(self.env, PYTHONPATH=str(self.t / "site"), FBCC_LOG=str(log),
                                            FB_ARCH=arch))
                    cmd = json.loads(log.read_text().splitlines()[0])
                    cxx = name.endswith("++")
                    want = (f"/opt/llvm/bin/clang{'++' if cxx else ''}" if fam == "clang"
                            else f"/opt/gcc-cross/bin/{triplet}-{'g++' if cxx else 'gcc'}")
                    std = "-std=gnu++17" if cxx else "-std=gnu17"
                    if cmd[0] != want or std not in cmd:
                        wrong.append(f"{arch} {fam} build, -{name}: ran {cmd[0]} "
                                     f"{'C++' if '-std=gnu++17' in cmd else 'C'}")
        self.assertEqual(wrong, [], "\n".join(wrong))

    def test_a_link_already_under_a_name_is_replaced_and_not_written_through(self):
        wrapper = self.t / "wrapper"
        wrapper.write_text("the wrapper\n")
        tdir = self.t / "work" / "bin-aarch64-gcc"
        tdir.mkdir(parents=True)
        (tdir / "aarch64-linux-gnu-gcc").symlink_to(wrapper)
        self.build({"Makefile": "all:\n\t@true\n"}, "gcc", "aarch64")
        self.assertEqual(wrapper.read_text(), "the wrapper\n")
        self.assertFalse((tdir / "aarch64-linux-gnu-gcc").is_symlink())


# Stands in for autoreconf and the script's own native configure: it writes `configure`, then fails
# the way a target test program does unless a site file has named the target. It can run only once
# in a tree, and its failed run logs a translation unit.
AUTOGEN = """#!/bin/sh
mkdir aux-dir || exit 9
[ -n "$CONFIG_SITE" ] || echo first-run >> "$FB_LOG"
printf '#!/bin/sh\\nprintf "all:\\\\n" > Makefile\\n' > configure
chmod +x configure
host_alias=
[ -z "$CONFIG_SITE" ] || . "$CONFIG_SITE"
[ -z "$CONFIG_SITE" ] || [ "$cross_compiling" = maybe ] || exit 5
[ -n "$CONFIG_SITE" ] || echo left > "$FB_IDIR/first-run.i"
[ "$FB_ARCH" = x86_64 ] || [ -n "$host_alias" ] || exit 77
"""


class AutogenTest(Case):
    def autogen(self, text, arch):
        return self.build({"configure.ac": "", "autogen.sh": text}, "gcc", arch)

    @staticmethod
    def steps(bj):
        return [(s["cmd"].split()[-1] if "autogen" in s["cmd"] else s["cmd"].split()[0], s["rc"],
                 bool(s.get("superseded"))) for s in bj["steps"]]

    def test_a_cross_build_runs_a_failed_autogen_again_with_the_target_named(self):
        bj, out = self.autogen(AUTOGEN, "aarch64")
        self.assertTrue(bj["success"], bj["steps"])
        self.assertEqual(self.steps(bj), [("./autogen.sh", 77, True), ("./autogen.sh", 0, False),
                                          ("./configure", 0, False), ("make", 0, False)])
        self.assertTrue(bj["steps"][1]["cmd"].startswith("CONFIG_SITE="))
        self.assertEqual(bj["steps"][2]["cmd"], "./configure --host=aarch64-linux-gnu")
        self.assertIn("host_alias=aarch64-linux-gnu", (out / "config.site").read_text())
        self.assertNotIn("first-run", (out / "tu_log.jsonl").read_text())  # nothing of the first run stays
        self.assertFalse((out / "i" / "first-run.i").exists())

    def test_a_native_build_runs_autogen_once(self):
        bj, out = self.autogen(AUTOGEN, "x86_64")
        self.assertEqual([s["cmd"].split()[0] for s in bj["steps"]], ["./autogen.sh", "./configure", "make"])
        self.assertFalse((out / "config.site").exists())
        bj, _ = self.autogen("#!/bin/sh\nexit 1\n", "x86_64")
        self.assertEqual((bj["success"], [s["cmd"] for s in bj["steps"]]), (False, ["./autogen.sh"]))

    def test_an_autogen_that_was_cut_is_not_run_again(self):
        self.env["FB_STEP_TIMEOUT"] = "1"
        bj, _ = self.autogen("#!/bin/sh\nexec sleep 30\n", "aarch64")
        self.assertEqual((bj["success"], self.steps(bj)), (False, [("./autogen.sh", -999, False)]))

    def test_a_real_failure_stays_a_failure(self):
        bj, _ = self.autogen("#!/bin/sh\nexit 1\n", "aarch64")
        self.assertFalse(bj["success"])
        self.assertEqual(self.steps(bj), [("./autogen.sh", 1, True), ("./autogen.sh", 1, False)])


def names_of_bytes_work():
    """Whether this file system takes a name that is not UTF-8 (APFS does not)."""
    with tempfile.TemporaryDirectory() as d:
        try:
            open(os.path.join(os.fsencode(d), b"\xf6"), "wb").close()
        except OSError:
            return False
    return True


def fake_elf():
    """The 20 bytes build_project's collector reads: a little-endian x86-64 ELF64 executable."""
    return b"\x7fELF\x02\x01\x01" + bytes(9) + (2).to_bytes(2, "little") + (0x3E).to_bytes(2, "little")


class NonUtf8Test(Case):
    def test_a_step_that_prints_other_bytes_is_not_a_builder_crash(self):
        bj, _ = self.build({"Makefile": "all:\n\t@printf 'J\\366rg\\n'; printf 'J\\366rg\\n' >&2\n"})
        self.assertTrue(bj["success"], bj["steps"])
        self.assertIn("J\ufffdrg", bj["steps"][0]["tail"])

    def test_an_argument_that_is_not_utf8_compiles_and_logs_a_readable_line(self):
        shutil.copy(BUILD / "fbcc.py", self.t / "fbcc-gcc")
        script(self.t / "site" / "sitecustomize.py", STUB)
        (self.t / "m.c").write_text("int main(void){return 0;}\n")
        (self.t / "i").mkdir()
        p = subprocess.run([sys.executable, str(self.t / "fbcc-gcc"), b'-DAUTHOR="J\xf6rg"', "m.c"], cwd=self.t,
                           env=dict(self.env, PYTHONPATH=str(self.t / "site"), FBCC_LOG=str(self.t / "calls"),
                                    FB_LOG=str(self.t / "tu_log.jsonl"), FB_IDIR=str(self.t / "i")),
                           capture_output=True)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))
        line = json.loads((self.t / "tu_log.jsonl").read_text())
        for s in [line["cwd"], line["src"], line["i"], *line["args"]]:
            s.encode("utf-8")  # no lone surrogate: the scorer's JSON parser refuses one
        self.assertIn('-DAUTHOR="J\ufffdrg"', line["args"])

    @unittest.skipUnless(names_of_bytes_work(), "this file system refuses a name that is not UTF-8")
    def test_binary_names_that_are_not_utf8_are_recorded_as_utf8(self):
        bj, out = self.build({"elf": fake_elf(),
                              "Makefile": "all:\n\tcp elf \"$$(printf 'pr\\366g')\"\n\tcp elf \"$$(printf 'pr\\367g')\"\n"})
        self.assertTrue(bj["success"], bj["steps"])
        files = sorted(b["file"] for b in bj["binaries"])
        self.assertEqual(len(set(files)), 3, files)  # elf and the two, which stay apart
        for b in bj["binaries"]:
            b["file"].encode("utf-8"), b["rel"].encode("utf-8")
            self.assertTrue((out / "bin" / b["file"]).is_file(), b["file"])

    @unittest.skipUnless(names_of_bytes_work(), "this file system refuses a name that is not UTF-8")
    def test_a_long_binary_name_that_is_not_utf8_still_fits_a_file_name(self):
        bj, out = self.build({"elf": fake_elf(),
                              "Makefile": "all:\n\tcp elf \"$$(printf '%0249d\\366' 0)\"\n"})
        self.assertTrue(bj["success"], bj["steps"])
        for b in bj["binaries"]:
            self.assertLessEqual(len(b["file"].encode()), 255)
            self.assertTrue((out / "bin" / b["file"]).is_file(), b["file"])

    def test_a_source_and_directory_that_are_not_utf8_compile_and_log_a_readable_line(self):
        if not names_of_bytes_work():
            self.skipTest("this file system refuses a name that is not UTF-8")
        shutil.copy(BUILD / "fbcc.py", self.t / "fbcc-gcc")
        script(self.t / "site" / "sitecustomize.py", STUB)
        work = os.path.join(os.fsencode(self.t), b"d\xf6")
        os.mkdir(work)
        with open(os.path.join(work, b"m\xf6.c"), "wb") as f:
            f.write(b"int main(void){return 0;}\n")
        (self.t / "i").mkdir()
        p = subprocess.run([sys.executable, str(self.t / "fbcc-gcc"), "-c", b"m\xf6.c"], cwd=work,
                           env=dict(self.env, PYTHONPATH=str(self.t / "site"), FBCC_LOG=str(self.t / "calls"),
                                    FB_LOG=str(self.t / "tu_log.jsonl"), FB_IDIR=str(self.t / "i")),
                           capture_output=True)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))
        line = json.loads((self.t / "tu_log.jsonl").read_text())
        for s in [line["cwd"], line["src"], line["i"], *line["args"]]:
            s.encode("utf-8")
        self.assertTrue(line["src"].endswith("m\ufffd.c"), line["src"])
        self.assertTrue(line["cwd"].endswith("d\ufffd"), line["cwd"])
        self.assertEqual(os.path.basename(line["i"]).split(".")[0], "m?")

    def test_a_strip_error_that_is_not_utf8_is_recorded(self):
        fp = load("fb_postbuild")
        fp.STRIP = str(self.t / "bin" / "strip")
        script(self.t / "bin" / "strip", "#!/bin/sh\nprintf 'J\\366rg\\n' >&2\nexit 1\n")
        out = self.t / "out"
        script(out / "bin" / "prog", "x")
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(fp.main(str(out), False), 1)
        self.assertIn("J\ufffdrg", json.loads((out / "postbuild.json").read_text())[0]["error"])

    def test_a_section_name_that_is_not_utf8_is_read(self):
        tq = importlib.util.spec_from_file_location("m2builders_tq", ROOT / "ci" / "test_m2_qualify.py")
        m = importlib.util.module_from_spec(tq)
        tq.loader.exec_module(m)
        data = m.elf64([".text", "sQ"]).replace(b"sQ\0", b"s\xff\0")
        self.assertEqual([n for n, _ in load("fb_postbuild").sections(data)], ["", ".text", "s\\xff", ".shstrtab"])

    def test_go_output_that_is_not_utf8_is_not_a_builder_crash(self):
        script(self.t / "bin" / "go", "#!/bin/sh\n[ \"$1\" = version ] && exit 0\nprintf 'J\\366rg\\n' >&2\nexit 1\n")
        out = self.t / "out"
        p = subprocess.run([sys.executable, str(BUILD / "build_go.py"), str(self.project({"go.mod": "module p\n"})),
                            "Nl", str(out)], env=dict(self.env, PATH=f"{self.t / 'bin'}:{self.env['PATH']}"),
                           capture_output=True, timeout=120)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))
        bj = json.loads((out / "build.json").read_text())
        self.assertEqual((bj["success"], bj["steps"][0]["rc"]), (False, 1))
        self.assertIn("J\ufffdrg", bj["steps"][0]["tail"])

    def test_cargo_output_that_is_not_utf8_is_not_a_builder_crash(self):
        rmc = load("rust_mir_capture")
        script(self.t / "bin" / "rustc", f"#!/bin/sh\necho 'release: {rmc.RELEASE}'\necho 'commit-hash: {rmc.COMMIT}'\n")
        script(self.t / "bin" / "cargo", "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\nprintf 'J\\366rg\\n' >&2\nexit 1\n")
        script(self.t / "bin" / "linker", "#!/bin/sh\necho linker\n")
        src = self.project({"Cargo.lock": "", ".cargo/config.toml": ""})
        out = self.t / "out"
        p = subprocess.run([sys.executable, str(BUILD / "build_rust.py"), str(src), "O0", str(out)],
                           env=dict(self.env, PATH=f"{self.t / 'bin'}:{self.env['PATH']}",
                                    FB_RUST_DIAGNOSTIC_LINKER=str(self.t / "bin" / "linker")),
                           capture_output=True, timeout=120)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))
        bj = json.loads((out / "build.json").read_text())
        self.assertFalse(bj["success"])
        self.assertIn("J\ufffdrg", bj["steps"][-1]["tail"])

    def test_git_output_that_is_not_utf8_is_read(self):
        (self.t / ".gitmodules").write_bytes(b'[submodule "a"]\n\tpath = lib\xf6\n')
        p = mq.git("config", "--file", ".gitmodules", "--get-regexp", "path", cwd=str(self.t))
        self.assertEqual((p.returncode, p.stdout), (0, "submodule.a.path lib\ufffd\n"))


class LongNameTest(Case):
    def test_a_path_longer_than_a_file_name_is_collected_under_a_cut_name(self):
        deep = "/".join(c * 60 for c in "abcde")  # flattened: over 255 bytes, each part under it
        bj, out = self.build({"elf": fake_elf(),
                              "Makefile": f"all:\n\tmkdir -p {deep}\n\tcp elf {deep}/one\n\tcp elf {deep}/two\n"})
        self.assertTrue(bj["success"], bj["steps"])
        files = [b["file"] for b in bj["binaries"]]
        self.assertEqual(len(set(files)), 3, files)
        for b in bj["binaries"]:
            self.assertLessEqual(len(b["file"].encode()), 255)
            self.assertTrue((out / "bin" / b["file"]).is_file(), b["file"])
        self.assertEqual(sorted(b["rel"] for b in bj["binaries"]), [f"{deep}/one", f"{deep}/two", "elf"])


class CrashTest(Case):
    def test_a_builder_that_crashes_has_its_own_exit_status(self):
        # a source tree that is not there stands in for any defect of the builder itself
        for name, cfg in (("build_project", ("gcc", "O0")), ("build_go", ("Nl",)), ("build_rust", ("O0",))):
            p = subprocess.run([sys.executable, str(BUILD / f"{name}.py"), str(self.t / "absent"), *cfg,
                                str(self.t / "out")], env=self.env, capture_output=True, timeout=60)
            self.assertEqual(p.returncode, mq.BUILDER_CRASH, name)
            self.assertIn(b"Traceback", p.stderr, name)
        self.assertEqual(mq.BUILDER_CRASH, 70)

    def test_a_refused_argument_is_not_a_crash(self):
        p = subprocess.run([sys.executable, str(BUILD / "build_project.py"), str(self.t), "gcc", "O0",
                            str(self.t / "out")], env=dict(self.env, FB_STEP_TIMEOUT="0"), capture_output=True,
                           timeout=60)
        self.assertEqual(p.returncode, 1)


class RustCrossToolsTest(Case):
    """A dependency's build script compiles C for the target (cc-rs, configure, CMake). `-C linker`
    does not reach it: the AArch64 build ran with the x86-64 `cc` and failed."""
    A64 = "aarch64_unknown_linux_gnu"
    WANT = {f"CC_{A64}": "/opt/gcc-cross/bin/aarch64-linux-gnu-gcc",
            f"CXX_{A64}": "/opt/gcc-cross/bin/aarch64-linux-gnu-g++",
            f"AR_{A64}": "/usr/bin/aarch64-linux-gnu-ar",
            f"RANLIB_{A64}": "/usr/bin/aarch64-linux-gnu-ranlib",
            f"PKG_CONFIG_{A64}": "/usr/bin/aarch64-linux-gnu-pkg-config"}
    TOOLS = ("CC", "CXX", "AR", "RANLIB", "PKG_CONFIG", "TARGET_", "CROSS_", "HOST_")

    def build(self, triple):
        """The environment `cargo build` gets, and build.json."""
        rmc = load("rust_mir_capture")
        bin_, seen, out = self.t / "bin", self.t / "env.json", self.t / "out"
        script(bin_ / "rustc",
               f"#!/bin/sh\necho 'release: {rmc.RELEASE}'\necho 'commit-hash: {rmc.COMMIT}'\n")
        script(bin_ / "cargo",
               f"#!{sys.executable}\nimport json, os, sys\n"
               "if sys.argv[1] == 'build':\n"
               f"    json.dump(dict(os.environ), open({str(seen)!r}, 'w'))\n"
               "    sys.exit(101)\n"
               "print('{}')\n")
        script(bin_ / "linker", "#!/bin/sh\necho linker\n")
        src = self.project({"Cargo.lock": ""})
        (src / "vendor").mkdir()
        (src / ".cargo").mkdir()
        (src / ".cargo/config.toml").write_text("")
        env = {k: v for k, v in self.env.items() if not k.startswith(self.TOOLS)}
        env.update(PATH=f"{bin_}:{env['PATH']}", FB_RUST_TARGET=triple,
                   FB_RUST_WORK_ROOT=str(self.t / "work"), FB_RUST_DIAGNOSTIC_LINKER=str(bin_ / "linker"))
        p = subprocess.run([sys.executable, str(BUILD / "build_rust.py"), str(src), "O0", str(out)],
                           env=env, capture_output=True, timeout=120)
        self.assertEqual(p.returncode, 0, p.stderr.decode(errors="replace"))
        return json.loads(seen.read_text()), json.loads((out / "build.json").read_text())

    def test_aarch64_build_scripts_get_the_aarch64_tools_under_target_names(self):
        env, record = self.build("aarch64-unknown-linux-gnu")
        self.assertEqual({k: env.get(k) for k in self.WANT}, self.WANT)
        # a name without the target would reach host build scripts and proc-macros too
        self.assertEqual([k for k in ("CC", "CXX", "AR", "RANLIB", "PKG_CONFIG") if k in env], [])
        self.assertEqual(record.get("target_tools"), self.WANT)
        # the C compiler is the GCC that links
        self.assertEqual(record["linker"], str(self.t / "bin" / "linker"))
        self.assertIn(f'"aarch64", 0xB7, "{self.WANT["CC_" + self.A64]}"',
                      (BUILD / "build_rust.py").read_text())

    def test_the_native_build_is_unchanged(self):
        env, record = self.build("x86_64-unknown-linux-gnu")
        self.assertEqual([k for k in env if k.startswith(("CC", "CXX", "AR_", "RANLIB", "PKG_CONFIG"))], [])
        self.assertNotIn("target_tools", record)

if __name__ == "__main__":
    unittest.main()
