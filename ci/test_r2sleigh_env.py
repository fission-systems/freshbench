"""r2sleigh's reuse environment is its build's inputs, so builds that are not
bit-reproducible give one key."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INFO = ROOT / "ci" / "r2sleigh_build_info.sh"
BUILD = ROOT / "ci" / "r2sleigh_build.sh"
ENV = ROOT / "ci" / "r2sleigh_env.sh"


class R2sleighEnvTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)

    def toolchain(self, rustc="rustc 1.100.0 (abc 2026-01-01)", cxx="c++ (Ubuntu 13.3.0) 13.3.0"):
        """A PATH holding the compilers a build would run."""
        self.n = getattr(self, "n", 0) + 1
        bin_ = self.root / f"path{self.n}"
        bin_.mkdir()
        for name, text in (("rustc", rustc), ("cargo", "cargo 1.100.0 (def 2026-01-01)"), ("c++", cxx)):
            f = bin_ / name
            f.write_text(f"#!/bin/sh\necho '{text}'\n")
            f.chmod(0o755)
        return {**os.environ, "PATH": f"{bin_}:{os.environ['PATH']}"}

    def build(self, name, binary_bytes, env, lock="lock-v1"):
        """One build: a source tree, the r2s it produced, its build-info."""
        src = self.root / name / "rsrc"
        src.mkdir(parents=True)
        (src / "Cargo.lock").write_text(lock)
        out = self.root / name / "bin"
        out.mkdir()
        (out / "r2s").write_bytes(binary_bytes)
        subprocess.run([str(INFO), str(src), str(out / "build-info.txt"), "cargo build --release --locked -p r2s --features sleigh"],
                       check=True, env=env)
        return out

    def env_of(self, out):
        return subprocess.run([str(ENV), str(out)], capture_output=True, text=True)

    def test_two_builds_whose_binaries_differ_have_one_environment(self):
        env = self.toolchain()
        a = self.build("a", b"\x7fELF built at 10:01", env)
        b = self.build("b", b"\x7fELF built at 10:07, other section order", env)
        self.assertNotEqual((a / "r2s").read_bytes(), (b / "r2s").read_bytes())
        ra, rb = self.env_of(a), self.env_of(b)
        self.assertEqual(ra.returncode, 0, ra.stderr)
        self.assertEqual(ra.stdout, rb.stdout)
        # and the record says what it is made of, not a hash of the binary
        self.assertIn("rustc 1.100.0", ra.stdout)
        self.assertIn("lock sha256:", ra.stdout)

    def test_every_input_of_the_build_changes_the_environment(self):
        base = self.env_of(self.build("base", b"x", self.toolchain())).stdout
        for name, kw, env in (
            ("rust", {}, self.toolchain(rustc="rustc 1.101.0 (zzz 2026-02-01)")),
            ("cxx", {}, self.toolchain(cxx="c++ (Ubuntu 14.1.0) 14.1.0")),
            ("lock", {"lock": "lock-v2"}, self.toolchain()),
        ):
            got = self.env_of(self.build(name, b"x", env, **kw)).stdout
            self.assertNotEqual(got, base, name)

    def test_a_build_of_another_commit_or_without_info_is_refused(self):
        out = self.build("c", b"x", self.toolchain())
        text = (out / "build-info.txt").read_text()
        (out / "build-info.txt").write_text(text.replace("@", "@0000"))
        r = self.env_of(out)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("not for", r.stderr)
        (out / "build-info.txt").unlink()
        r = self.env_of(out)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("no ", r.stderr)

    def test_the_recorded_build_command_is_the_one_that_ran(self):
        """ci/r2sleigh_build.sh runs and records one array: with a fake cargo that logs
        its arguments, the build line is exactly them, and changing the features
        in the script changes both."""
        env = self.toolchain()
        log = self.root / "cargo.log"
        cargo = Path(env["PATH"].split(":")[0]) / "cargo"
        cargo.write_text(f"#!/bin/sh\nif [ \"$1\" = build ]; then echo \"$@\" >> {log}; mkdir -p target/release; echo r2s > target/release/r2s; else echo 'cargo 1.100.0'; fi\n")
        cargo.chmod(0o755)

        def build(script, name):
            src = self.root / name / "rsrc"
            src.mkdir(parents=True)
            (src / "Cargo.lock").write_text("lock")
            out = self.root / name / "bin"
            subprocess.run([str(script), str(src), str(out)], check=True, env=env)
            return out, self.env_of(out).stdout

        out, text = build(BUILD, "a")
        ran = log.read_text().splitlines()[-1]
        self.assertIn(f"build cargo {ran}\n", text)
        self.assertIn("--features sleigh", ran)
        self.assertTrue((out / "r2s").is_file())
        # the same script with other features: the build and its record both change
        other = self.root / "other.sh"
        other.write_text(BUILD.read_text().replace("--features sleigh", "--features sleigh,extra")
                         .replace('"$(dirname "$0")/r2sleigh_build_info.sh"', f'"{ROOT}/ci/r2sleigh_build_info.sh"'))
        other.chmod(0o755)
        _, text2 = build(other, "b")
        self.assertIn("--features sleigh,extra", log.read_text().splitlines()[-1])
        self.assertIn("build cargo build --release --locked -p r2s --features sleigh,extra", text2)
        self.assertNotEqual(text, text2)

    def test_the_repository_url_is_matched_as_a_fixed_string(self):
        # `.` in the URL must not match any character
        env = self.toolchain()
        out = self.build("d", b"x", env)
        text = (out / "build-info.txt").read_text()
        (out / "build-info.txt").write_text(text.replace("radareorg/r2sleigh", "radareorgXr2sleigh").replace("github.com", "githubXcom"))
        r = self.env_of(out)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("not for", r.stderr)

    def test_setup_tool_records_the_build_inputs_and_not_the_binary_hash(self):
        text = (ROOT / "ci" / "setup_tool.sh").read_text()
        self.assertIn('r2sleigh) "$here/ci/r2sleigh_env.sh" "$r"', text)
        self.assertNotIn('sha256sum "$r/r2s"', text)
        wf = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()
        self.assertIn("ci/r2sleigh_build.sh rsrc r2sleigh-bin", wf)
        self.assertNotIn("cargo build --release --locked -p r2s", wf)


if __name__ == "__main__":
    unittest.main()
