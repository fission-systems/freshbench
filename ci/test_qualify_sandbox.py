"""ci/qualify_arch.sh runs each corpus project's own build system, which is
untrusted code, in the cross image. These tests pin the confinement that keeps
a build from reaching the runner:

- a build container mounts only its own output directory, with no network, no
  capabilities, no privilege gain, and memory and process limits;
- the runner never writes into a directory a build container mounts (a build
  could plant a link there and turn the runner's write into a write to a runner
  file, such as this script while bash is still reading it);
- licence texts are copied as regular files only, so a link named LICENSE
  cannot copy a runner file into the uploaded artifact;
- the pack step's chown changes a planted link itself, not what it points to.
"""

import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "ci" / "qualify_arch.sh"
WORKFLOW = ROOT / ".github" / "workflows" / "qualify-arch.yml"


def build_function(text):
    m = re.search(r"^build\(\) \{.*?^\}", text, re.S | re.M)
    if m is None:
        raise AssertionError("qualify_arch.sh has no build() function")
    # one logical command: join backslash continuations
    return m.group(0).replace("\\\n", " ")


class BuildContainer(unittest.TestCase):
    def setUp(self):
        self.build = build_function(SCRIPT.read_text())

    def test_the_build_container_is_confined(self):
        for flag in ("--network none", "--cap-drop ALL", "--security-opt no-new-privileges",
                     "--pids-limit", "--memory ", "--memory-swap"):
            self.assertIn(flag, self.build, flag)

    def test_a_build_mounts_only_its_own_output_directory(self):
        mounts = re.findall(r'-v\s+"([^"]+)"', self.build)
        self.assertIn('$src:/src:ro', mounts)
        writable = [m for m in mounts if not m.endswith(":ro")]
        self.assertEqual(writable, ['$out/builds/$1-$2:/out/$1-$2'], mounts)

    def test_the_runner_never_writes_into_a_mounted_directory(self):
        host_writes = re.findall(r'>\s*"([^"]+)"', self.build)
        self.assertTrue(host_writes, "build() writes no log")
        mounted = [m.split(":")[0] for m in re.findall(r'-v\s+"([^"]+)"', self.build)]
        for target in host_writes:
            for source in mounted:
                self.assertFalse(target == source or target.startswith(source + "/"),
                                 f"the runner writes {target} inside the mounted {source}")
            self.assertTrue(target.startswith("$out/logs/"), target)


class LicenceCopy(unittest.TestCase):
    def licence_copy(self):
        """The script's own lines, from the one that creates license/ to the
        first one ending in `|| true`, run as they are."""
        lines = SCRIPT.read_text().splitlines()
        start = next((i for i, l in enumerate(lines) if l.startswith('mkdir -p "$out/license"')), None)
        if start is None:
            raise AssertionError("qualify_arch.sh does not create $out/license")
        end = next(i for i in range(start, len(lines)) if lines[i].rstrip().endswith("|| true"))
        return "\n".join(lines[start:end + 1])

    def test_a_licence_link_copies_nothing_from_the_runner(self):
        if shutil.which("bash") is None:
            self.skipTest("no bash")
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            secret = d / "runner-secret"
            secret.write_text("token\n")
            src = d / "src"
            src.mkdir()
            (src / "LICENSE").symlink_to(secret)
            (src / "COPYING.txt").write_text("GPL\n")
            (src / "NOTICE").mkdir()
            out = d / "out"
            (out / "license").mkdir(parents=True)
            subprocess.run(["bash", "-c", self.licence_copy()], check=True,
                           env={"PATH": "/usr/bin:/bin", "src": str(src), "out": str(out)})
            got = sorted(p.name for p in (out / "license").iterdir())
            self.assertEqual(got, ["COPYING.txt"])
            for p in (out / "license").iterdir():
                self.assertNotIn("token", p.read_text())


class PackStep(unittest.TestCase):
    def test_chown_does_not_follow_planted_links(self):
        text = WORKFLOW.read_text()
        chowns = re.findall(r"chown\s+(-\S+)", text)
        self.assertTrue(chowns, "the pack step has no chown")
        for flags in chowns:
            self.assertIn("h", flags, flags)

    def test_the_logs_archive_reads_the_script_logs(self):
        text = WORKFLOW.read_text()
        self.assertIn("logs/*.log", text)
        self.assertNotIn("builds/*.log", text)


if __name__ == "__main__":
    unittest.main()
