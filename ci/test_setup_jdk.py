"""Ghidra jobs install the pinned JDK themselves (ci/setup_jdk.sh): the file
ci/pins.env names, checked by its sha256. actions/setup-java resolves even an
exact version through api.adoptium.net, and every Ghidra job failed while that
API was offline (evaluate runs 51655231752 and 51655235954)."""
import hashlib
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "ci" / "setup_jdk.sh"
WORKFLOW = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()


@unittest.skipUnless(shutil.which("bash") and shutil.which("sha256sum"), "needs bash and sha256sum")
class SetupJdkTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.t = Path(self.tmp.name)
        java = self.t / "src" / "jdk-25+8" / "bin" / "java"
        java.parent.mkdir(parents=True)
        java.write_text('#!/bin/sh\necho stand-in-jdk >&2\n')
        java.chmod(0o755)
        self.archive = self.t / "jdk.tar.gz"
        with tarfile.open(self.archive, "w:gz") as tar:
            tar.add(self.t / "src" / "jdk-25+8", arcname="jdk-25+8")
        (self.t / "runner").mkdir()

    def run_script(self, sha):
        pins = self.t / "pins.env"
        pins.write_text(f"JAVA_URL=file://{self.archive}\nJAVA_SHA256={sha}\n")
        env = {"RUNNER_TEMP": str(self.t / "runner"), "GITHUB_ENV": str(self.t / "env"),
               "GITHUB_PATH": str(self.t / "path"), "PATH": "/usr/bin:/bin:/sbin"}
        return subprocess.run(["bash", str(SCRIPT), str(pins)], env=env, capture_output=True, text=True)

    def test_the_pinned_file_becomes_java_home_and_the_first_java(self):
        r = self.run_script(hashlib.sha256(self.archive.read_bytes()).hexdigest())
        self.assertEqual(r.returncode, 0, r.stderr)
        home = self.t / "runner" / "jdk"
        self.assertEqual((self.t / "env").read_text(), f"JAVA_HOME={home}\n")
        self.assertEqual((self.t / "path").read_text(), f"{home}/bin\n")
        self.assertIn("stand-in-jdk", r.stderr)

    def test_a_file_that_is_not_the_pinned_one_installs_nothing(self):
        r = self.run_script("0" * 64)
        self.assertNotEqual(r.returncode, 0)
        self.assertFalse((self.t / "env").exists())
        self.assertFalse((self.t / "runner" / "jdk").exists())

    def test_the_pins_name_one_release_and_evaluate_uses_the_script(self):
        pins = dict(line.split("=", 1) for line in (ROOT / "ci" / "pins.env").read_text().splitlines()
                    if line.startswith("JAVA_"))
        version, build = pins["JAVA_VERSION"].split("+")
        build = build.split(".")[0]
        self.assertIn(f"/jdk-{version}%2B{build}/", pins["JAVA_URL"])
        self.assertIn(f"_{version}_{build}.tar.gz", pins["JAVA_URL"])
        self.assertRegex(pins["JAVA_SHA256"], r"^[0-9a-f]{64}$")
        self.assertIn("ci/setup_jdk.sh", WORKFLOW)
        self.assertNotIn("actions/setup-java", WORKFLOW)


if __name__ == "__main__":
    unittest.main()
