import gzip
import importlib.util
import io
import json
import os
import stat
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

BUILD = Path(__file__).resolve().parent.parent / "build"


def load(name):
    spec = importlib.util.spec_from_file_location(name, BUILD / f"{name}.py")
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


lp = load("lang_pilot")
notes = load("pilot_notes")


class SpdxTest(unittest.TestCase):
    def test_copyleft_inside_and_is_rejected(self):
        # the reviewed bug: `.strip("()")` made this True
        self.assertFalse(lp.spdx_ok("GPL-3.0 AND (MIT OR Apache-2.0)"))
        self.assertFalse(lp.spdx_ok("(MIT OR Apache-2.0) AND GPL-3.0"))

    def test_basic(self):
        for ok in ("MIT", "MIT OR Apache-2.0", "MIT/Apache-2.0", "(MIT OR Apache-2.0) AND Unicode-3.0",
                   "Apache-2.0+", "MIT AND (ISC OR GPL-2.0)", "GPL-2.0 OR MIT", "((MIT))"):
            self.assertTrue(lp.spdx_ok(ok), ok)
        for bad in ("GPL-3.0", "MPL-2.0", "MIT AND MPL-2.0", "MPL-2.0 OR GPL-3.0", "GPL-2.0+", "MIT AND (GPL-2.0 OR LGPL-3.0)"):
            self.assertFalse(lp.spdx_ok(bad), bad)

    def test_with_exceptions(self):
        self.assertTrue(lp.spdx_ok("Apache-2.0 WITH LLVM-exception"))
        self.assertTrue(lp.spdx_ok("MIT OR (Apache-2.0 WITH LLVM-exception)"))
        self.assertFalse(lp.spdx_ok("MIT WITH Classpath-exception-2.0"))        # unknown exception
        self.assertFalse(lp.spdx_ok("GPL-2.0-only WITH Classpath-exception-2.0"))
        self.assertFalse(lp.spdx_ok("Apache-2.0 WITH"))
        self.assertFalse(lp.spdx_ok("Apache-2.0 WITH (LLVM-exception)"))

    def test_nesting(self):
        self.assertTrue(lp.spdx_ok("(MIT AND (ISC OR GPL-3.0)) OR GPL-2.0"))
        self.assertFalse(lp.spdx_ok("(MIT AND (GPL-3.0 OR LGPL-3.0)) OR GPL-2.0"))
        self.assertFalse(lp.spdx_ok("(MIT AND (ISC OR MIT)"))     # unbalanced
        self.assertFalse(lp.spdx_ok("MIT)"))

    def test_fails_closed(self):
        for bad in ("", "  ", None, "mit", "MIT and Apache-2.0", "MIT AND", "AND MIT", "MIT OR OR ISC", "MIT ISC",
                    "LicenseRef-custom", "MIT; GPL-3.0", "MIT,ISC", "()", "MIT OR ()"):
            self.assertFalse(lp.spdx_ok(bad), repr(bad))


class ScanTest(unittest.TestCase):
    MIT = "Permission is hereby granted, free of charge, to any person obtaining a copy"
    GPL = "This program is free software under the GNU General Public License"

    def tree(self, files):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        for rel, text in files.items():
            p = Path(d.name, rel)
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        return d.name

    def test_cpp_strict_rejects_unclassified(self):
        src = self.tree({"LICENSE": self.MIT, "third_party/x/LICENSE": "All rights reserved. Do what we say."})
        self.assertEqual(lp.scan_license_files(src, strict=True), ["third_party/x/LICENSE:UNCLASSIFIED"])

    def test_lenient_keeps_old_behaviour_for_go_rust_vendor_trees(self):
        src = self.tree({"LICENSE": self.MIT, "vendor/x/LICENSE": "custom text"})
        self.assertEqual(lp.scan_license_files(src, strict=False), [])

    def test_copyleft_always_flagged_and_permissive_passes(self):
        src = self.tree({"LICENSE": self.MIT, "a/COPYING": self.GPL})
        self.assertEqual(lp.scan_license_files(src, strict=False), ["a/COPYING:GPL-family"])
        self.assertEqual(lp.scan_license_files(self.tree({"LICENSE": self.MIT, "b/LICENSE_1_0.txt": "Boost Software License - Version 1.0"}), True), [])


class VerdictTest(unittest.TestCase):
    def run_qualify(self, fetch):
        old = lp.fetch
        lp.fetch = fetch
        try:
            buf = io.StringIO()
            with redirect_stdout(buf):
                lp.qualify("rust", "o/r@" + "0" * 40, "30", "400")
        finally:
            lp.fetch = old
        line = [l for l in buf.getvalue().splitlines() if l.startswith("VERDICT ")][-1]
        return json.loads(line[8:])

    def test_fetch_failure_keeps_stderr_tail(self):
        v = self.run_qualify(lambda *a: lp.sh("echo 'error: lock file needs to be updated' >&2; exit 101"))
        self.assertEqual(v["result"], "fails_fetch")
        self.assertIn("lock file needs to be updated", v["why"])
        self.assertIn("exit 101", v["why"])

    def test_sh_raises_with_stderr(self):
        with self.assertRaises(lp.ShError) as c:
            lp.sh(["sh", "-c", "echo boom >&2; exit 3"])
        self.assertIn("boom", str(c.exception))
        self.assertEqual(lp.sh("exit 3", check=False).returncode, 3)


class GoVendorTest(unittest.TestCase):
    def run_script(self, go_body):
        with tempfile.TemporaryDirectory() as d:
            bindir = Path(d, "bin")
            bindir.mkdir()
            go = bindir / "go"
            go.write_text("#!/bin/sh\n" + go_body)
            go.chmod(go.stat().st_mode | stat.S_IEXEC)
            (Path(d) / "src").mkdir()
            script = lp.GO_VENDOR_SCRIPT.replace("cd /src", f"cd {d}/src")
            return subprocess.run(["sh", "-c", script], env={"PATH": f"{bindir}:/usr/bin:/bin"},
                                  capture_output=True, text=True)

    def test_verify_failure_rejects(self):
        r = self.run_script('case "$2" in vendor) exit 0;; verify) echo "mismatch" >&2; exit 1;; esac')
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("mismatch", r.stderr)

    def test_vendor_failure_rejects(self):
        r = self.run_script('case "$2" in vendor) echo "no such module" >&2; exit 1;; verify) exit 0;; esac')
        self.assertNotEqual(r.returncode, 0)

    def test_no_dependencies_is_tolerated_and_still_verified(self):
        r = self.run_script('case "$2" in vendor) echo "go: no dependencies to vendor"; exit 1;; verify) echo "all modules verified"; exit 0;; esac')
        self.assertEqual(r.returncode, 0)
        r = self.run_script('case "$2" in vendor) echo "go: no dependencies to vendor"; exit 0;; verify) exit 1;; esac')
        self.assertNotEqual(r.returncode, 0)


class NotesTest(unittest.TestCase):
    def test_licenses_come_from_the_verdict_log(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d, "q.jsonl")
            p.write_text(json.dumps({"repo": "a/b", "license": "MIT", "result": "qualifies"}) + "\n"
                         + json.dumps({"repo": "c/d", "result": "no_main"}) + "\n")
            self.assertEqual(notes.licenses_from_qualification(p), {"a/b": "MIT"})

    def test_addendum_says_hand_stopped_and_no_milestone_rule(self):
        for lang in ("cpp", "go", "rust"):
            t = "\n".join(notes.addendum(lang))
            self.assertIn("stopped by hand", t)
            self.assertIn("not a milestone rule", t)
            self.assertIn("pinned image digest", t)
            self.assertIn("no recorded verdict", t)


if __name__ == "__main__":
    unittest.main()
