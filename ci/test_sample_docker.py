"""ci/sample_docker follows evaluate.yml: the runner's OS, the pinned Python and
JVM, the build job's source builds, ci/setup_tool.sh unchanged and the run job's
--jobs table. A change to one of those in the workflow that the Docker run does
not follow fails here."""
import json
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
D = ROOT / "ci" / "sample_docker"
WORKFLOW = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()
INSIDE = (D / "inside.sh").read_text()
DOCKERFILE = (D / "Dockerfile").read_text()
TOOLS = json.loads((ROOT / "ci" / "tools.json").read_text())


def pins():
    out = {}
    for line in (ROOT / "ci" / "pins.env").read_text().splitlines():
        m = re.match(r"^([A-Z0-9_]+)=(.*)$", line)
        if m:
            out[m.group(1)] = m.group(2)
    return out


def build_job():
    return WORKFLOW.split("\n  build:\n", 1)[1].split("\n  run:\n", 1)[0]


def jobs_table(text, var):
    m = re.search(r"case \"\$(?:MATRIX_TOOL|1)\" in (manifold\)[^\n]*?);? esac", text)
    assert m, "no --jobs table"
    arms = re.findall(r"([\w|*-]+)\) " + var + r"=(\d+);;", m.group(1))
    return [(a, int(n)) for a, n in arms]


class SampleDockerTest(unittest.TestCase):
    def test_runner_os_and_platform(self):
        self.assertIn("runs-on: ubuntu-24.04", WORKFLOW)
        self.assertRegex(DOCKERFILE, r"(?m)^ARG BASE=ubuntu:24\.04@sha256:[0-9a-f]{64}$")
        self.assertRegex(DOCKERFILE, r"(?m)^FROM --platform=linux/amd64 \$\{BASE\}$")

    def test_python_and_java_from_the_pins(self):
        p = pins()
        # Python: installed at pins.env's PYTHON_VERSION, read from the file itself
        self.assertIn("COPY --from=ci pins.env /etc/freshbench/pins.env", DOCKERFILE)
        self.assertIn('uv python install "${PYTHON_VERSION}"', DOCKERFILE)
        # Java: the Temurin build JAVA_VERSION names (e.g. 25.0.5+8.0.LTS)
        m = re.match(r"^(\d+)\.(\d+)\.(\d+)\+(\d+)", p["JAVA_VERSION"])
        major, minor, patch, build = m.groups()
        url = re.search(r"(?m)^ARG JDK_URL=(\S+)$", DOCKERFILE).group(1)
        self.assertIn(f"/temurin{major}-binaries/", url)
        self.assertIn(f"/jdk-{major}.{minor}.{patch}%2B{build}/", url)
        self.assertTrue(url.endswith(f"_{major}.{minor}.{patch}_{build}.tar.gz"), url)
        self.assertRegex(DOCKERFILE, r"(?m)^ARG JDK_SHA256=[0-9a-f]{64}$")

    def test_every_built_decompile_tool_is_built(self):
        built = set(re.findall(r"if: contains\(inputs\.tools, '([\w-]+)'\) && steps", build_job()))
        decompile = {t for t, e in TOOLS.items() if e.get("decompile", True)}
        self.assertTrue(built, "no build steps found in evaluate.yml")
        arms = re.search(r"build\(\) \{\n  case \"\$1\" in\n(.*?)\n  esac", INSIDE, re.S).group(1)
        have = set(re.findall(r"([\w-]+)\) build_", arms))
        # every decompile tool the build job builds or fetches (rev.ng's distribution)
        self.assertEqual(have, built & decompile)
        self.assertLessEqual({"fission", "revng", "unlace", "ghidra-rs", "r2sleigh", "r2dec"}, have)

    def test_build_commands_are_the_build_jobs(self):
        job = build_job()
        for cmd in [
            "cargo build -p fission-cli --release --locked",
            'cp -r "$s/utils" "$B/fission-bin/utils"',
            "cargo build --release --locked -p unlace-cli",
            "cargo build --release --locked --manifest-path adapters/ghidra-rs/Cargo.toml",
            'grep -A3 \'^name = "ghidra-decompiler"$\' "$lock" | grep -qx "version = \\"$GHIDRA_RS_VERSION\\""',
            'grep -A3 \'^name = "ghidra-decompiler"$\' "$lock" | grep -qx "checksum = \\"$GHIDRA_RS_CRATE_SHA256\\""',
            "rustup show active-toolchain ||",
            "ci/r2sleigh_build.sh",
            'curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o radare2.deb "$RADARE2_DEB_URL" && echo "$RADARE2_DEB_SHA256  radare2.deb" | sha256sum -c -',
            'curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o radare2-dev.deb "$RADARE2_DEV_DEB_URL" && echo "$RADARE2_DEV_DEB_SHA256  radare2-dev.deb" | sha256sum -c -',
            'curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o r2dec-src.zip "$R2DEC_SRC_URL" && echo "$R2DEC_SRC_SHA256  r2dec-src.zip" | sha256sum -c -',
            "sudo apt-get install -y -q ./radare2.deb ./radare2-dev.deb meson ninja-build pkg-config",
            "meson setup build --buildtype=release --wrap-mode=nodownload && ninja -C build",
            "r2dsrc/build/libcore_pdd.so",
            '"$REVNG_URL"',
        ]:
            norm = cmd.replace('"$s/utils" "$B/fission-bin/utils"', "fsrc/utils fission-bin/utils")
            self.assertIn(norm, job, f"evaluate.yml's build job no longer has: {norm}")
            self.assertIn(cmd, INSIDE, f"inside.sh does not run: {cmd}")

    def test_setup_tool_unchanged_with_runner_variables(self):
        self.assertIn('ci/setup_tool.sh "$t"', INSIDE)
        self.assertIn('export RUNNER_TEMP="$rt" GITHUB_ENV="$rt/github_env"', INSIDE)
        self.assertIn("- run: ci/setup_tool.sh \"$MATRIX_TOOL\"", WORKFLOW)
        # the run job's layout of RUNNER_TEMP, which setup_tool.sh reads
        setup = (ROOT / "ci" / "setup_tool.sh").read_text()
        for path in ("$RUNNER_TEMP/bins/", "$RUNNER_TEMP/revng-dist/revng.tar.xz"):
            self.assertIn(path, setup)
        self.assertIn('mkdir -p "$rt/bins"', INSIDE)
        self.assertIn('"$rt/revng-dist/"', INSIDE)

    def test_jobs_table_is_the_run_jobs(self):
        self.assertEqual(jobs_table(INSIDE, "j"), jobs_table(build_job() + WORKFLOW.split("\n  run:\n", 1)[1], "J"))

    def test_decompile_and_rescore_as_the_run_job(self):
        self.assertIn('--tool "$t" --adapter $FB_ADAPTER', INSIDE)
        self.assertIn('--fission-cli "$B/fission-bin/fission_cli" --resource-root "$B/fission-bin/utils"', INSIDE)
        self.assertIn('"$FB" rescore "$R" --tool "$t" --out "$OUT/rows/$t.jsonl"', INSIDE)
        self.assertIn('--tool "$MATRIX_TOOL" ${FB_REUSE:-} --adapter $FB_ADAPTER', WORKFLOW)

    def test_default_tools_are_the_registered_decompile_tools(self):
        # what a sweep runs: rev.ng ("sweep": false) only when named
        self.assertIn(
            "jq -r 'to_entries[] | select(.value.decompile != false and .value.sweep != false) | .key' ci/tools.json",
            INSIDE,
        )
        self.assertIs(TOOLS["revng"].get("sweep"), False)
        # a registered tool left out is named on the report, never silently absent
        self.assertIn('notes+=(--note "NOT RUN: $t ($why)', INSIDE)

    def test_a_failed_tool_is_reported_not_dropped(self):
        self.assertIn('record "$t" failed "$stage" "$rc" "$secs"', INSIDE)
        self.assertIn('notes+=(--note "FAILED: $t', INSIDE)
        # a tool with no output for any function failed; it is not a row of zeros
        self.assertIn("map(select(.code_sha256 != null)) | length", INSIDE)

    def test_the_pinned_jdk_is_the_only_one(self):
        # Ghidra falls back to any supported JDK under /usr/lib/jvm when it
        # rejects JAVA_HOME; ci/ghidra_jdk_check.sh refuses that, and the image
        # carries no second JDK it could fall back to
        self.assertRegex(DOCKERFILE, r"(?m)^ENV JAVA_HOME=/opt/java$")
        self.assertNotIn("/usr/lib/jvm", DOCKERFILE)
        self.assertEqual(len(re.findall(r"(?m)^ARG JDK\w*_URL=", DOCKERFILE)), 1)

    def test_shell_syntax(self):
        for f in ("inside.sh", "run.sh"):
            subprocess.run(["bash", "-n", str(D / f)], check=True)


if __name__ == "__main__":
    unittest.main()
