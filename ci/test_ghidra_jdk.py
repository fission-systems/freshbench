"""Ghidra runs on the pinned JDK or not at all (ci/ghidra_jdk_check.sh).

With JAVA_VERSION 21 pinned, Ghidra 12.2 (Java 25 or later) rejected JAVA_HOME
and ran on the runner image's own JDK 25, while provenance and reuse keys
recorded 21. The check asks Ghidra's LaunchSupport which JDK it picks; here a
stub `java` answers as LaunchSupport would."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHECK = ROOT / "ci" / "ghidra_jdk_check.sh"


class GhidraJdkCheckTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.ghidra = self.root / "ghidra"
        (self.ghidra / "support").mkdir(parents=True)
        (self.ghidra / "support" / "LaunchSupport.jar").write_bytes(b"")
        (self.ghidra / "Ghidra").mkdir()
        (self.ghidra / "Ghidra" / "application.properties").write_text("application.java.min=25\n")
        self.pinned = self.jdk("pinned")
        self.other = self.jdk("other")

    def jdk(self, name):
        home = self.root / name
        (home / "bin").mkdir(parents=True)
        java = home / "bin" / "java"
        # LaunchSupport prints the JDK home it picks last (warnings before it)
        java.write_text('#!/bin/sh\nprintf "%s\\n" "$STUB_ANSWER"\nexit "${STUB_RC:-0}"\n')
        java.chmod(0o755)
        return home

    def run_check(self, answer, java_home=None, rc=0):
        env = {**os.environ, "JAVA_HOME": str(java_home or self.pinned), "STUB_ANSWER": answer, "STUB_RC": str(rc)}
        return subprocess.run([str(CHECK), str(self.ghidra)], env=env, capture_output=True, text=True)

    def test_the_pinned_jdk_passes(self):
        r = self.run_check(str(self.pinned))
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_the_same_jdk_through_a_link_passes(self):
        link = self.root / "link"
        link.symlink_to(self.pinned)
        r = self.run_check(str(self.pinned), java_home=link)
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_a_fallback_to_another_jdk_fails(self):
        # what happened on the runners: JAVA_HOME rejected, the image's JDK taken
        r = self.run_check(str(self.other))
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("would not run on JAVA_HOME", r.stderr)
        self.assertIn("Java 25 or later", r.stderr)

    def test_no_jdk_found_fails(self):
        r = self.run_check("WARNING: JAVA_HOME environment specifies unsupported java version: x")
        self.assertNotEqual(r.returncode, 0)

    def test_no_supported_jdk_anywhere_fails_with_the_reason(self):
        # LaunchSupport exits 1 when no JDK on the machine is supported (Ghidra 12.2
        # with only JDK 21 installed); the diagnosis must still be printed
        r = self.run_check("WARNING: JAVA_HOME environment specifies unsupported java version: x", rc=1)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("would not run on JAVA_HOME", r.stderr)
        self.assertIn("Java 25 or later", r.stderr)

    def test_setup_tool_checks_before_ghidra_is_offered(self):
        setup = (ROOT / "ci" / "setup_tool.sh").read_text()
        ghidra = setup.split("  ghidra)\n", 1)[1].split(";;", 1)[0]
        check = ghidra.index('"$here/ci/ghidra_jdk_check.sh" "$T/$GHIDRA_DIR"')
        self.assertLess(check, ghidra.index("GHIDRA_INSTALL_DIR="))
        self.assertLess(check, ghidra.index("FB_ADAPTER="))

    def test_the_pin_is_a_java_ghidra_supports(self):
        pins = dict(
            line.split("=", 1)
            for line in (ROOT / "ci" / "pins.env").read_text().splitlines()
            if "=" in line and not line.startswith("#")
        )
        major = int(pins["JAVA_VERSION"].split(".", 1)[0])
        # Ghidra 12.x: application.java.min=25
        self.assertTrue(pins["GHIDRA_DIR"].startswith("ghidra_12."), pins["GHIDRA_DIR"])
        self.assertGreaterEqual(major, 25)


if __name__ == "__main__":
    unittest.main()
