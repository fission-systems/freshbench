"""evaluate.yml downloads the inputs of a dataset-input job before it sets the tool up, on the
same runner. What that step installs must not reach the Python the tool runs in:
`ci/setup_tool.sh angr` refuses a package ci/angr-constraints.txt does not name
(evaluate run 51651568650), and the reuse key records the environment."""
import contextlib
import gzip
import hashlib
import io
import json
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from ci import language_inputs

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github" / "workflows" / "evaluate.yml").read_text()


def step_script(name):
    step = WORKFLOW.split(f"- name: {name}\n", 1)[1].split("\n      - ", 1)[0]
    return step.split("run: |\n", 1)[1]


# records who was asked to do what; `-m venv DIR` makes DIR's own interpreter
INTERPRETER = """#!/bin/sh
if [ "$1 $2" = "-m venv" ]; then
  mkdir -p "$3/bin"; sed 's/^who=shared$/who=venv/' "$0" > "$3/bin/python"; chmod +x "$3/bin/python"; exit 0
fi
who=shared
echo "$who $*" >> "$CALLS"
"""


@unittest.skipUnless(shutil.which("bash"), "needs bash")
class DatasetInputsTest(unittest.TestCase):
    def run_step(self, corpus, language, track):
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            (t / "path").mkdir()
            for name in ("python", "python3"):
                (t / "path" / name).write_text(INTERPRETER)
                (t / "path" / name).chmod(0o755)
            r = subprocess.run(["bash", "-c", step_script("verified dataset inputs")], capture_output=True,
                               text=True, env={"RUNNER_TEMP": tmp, "CALLS": f"{t}/calls", "CORPUS": corpus,
                                               "PROJECT": "o__r", "BUILD": "gc-Nl", "TRACK": track,
                                               "LANGUAGE": language,
                                               "MATRIX_ARCH": "x86_64", "PATH": f"{t}/path:/usr/bin:/bin"})
            calls = (t / "calls").read_text().splitlines() if (t / "calls").exists() else []
        return r, calls

    def test_the_download_is_installed_and_run_outside_the_tools_python(self):
        r, calls = self.run_step("m2-go", "go", "decompile")
        self.assertEqual(r.returncode, 0, r.stderr)
        shared = [c for c in calls if c.startswith("shared ")]
        self.assertEqual(shared, [], "the tool's interpreter installed or ran something")
        downloads = [c for c in calls if "ci/language_inputs.py" in c]
        self.assertEqual(len(downloads), 1, calls)
        self.assertIn("--corpus m2-go --project o__r --arch x86_64 --build gc-Nl", downloads[0])
        self.assertTrue(any("-m pip install" in c and "huggingface_hub==" in c for c in calls), calls)


    def test_a_c_corpus_runs_both_tracks_and_another_language_only_decompile(self):
        r, calls = self.run_step("m2-c", "c", "boundaries")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(any("ci/language_inputs.py" in c for c in calls), calls)
        r, calls = self.run_step("m2-go", "go", "boundaries")
        self.assertNotEqual(r.returncode, 0)
        self.assertEqual(calls, [])


class DatasetWorkflowTest(unittest.TestCase):
    def test_artifacts_and_dataset_inputs_are_chosen_by_the_corpus_not_its_language(self):
        self.assertNotIn("needs.build.outputs.language == 'c'", WORKFLOW)
        self.assertNotIn("needs.build.outputs.language != 'c'", WORKFLOW)
        self.assertEqual(WORKFLOW.count("if: needs.build.outputs.inputs == 'qualify_run'"), 2)
        self.assertEqual(WORKFLOW.count("if: needs.build.outputs.inputs == 'dataset'"), 2)

    def test_the_boundary_track_reads_the_downloaded_tree_when_there_is_one(self):
        script = step_script("function boundaries")
        self.assertIn('if [ -d "$RUNNER_TEMP/language-inputs" ]; then', script)


class DatasetEntriesTest(unittest.TestCase):
    """What a job downloads of a corpus whose inputs are the dataset's, C included (whose
    truth files carry no `language` key, crates/freshbench/src/language.rs)."""

    def corpus(self, tmp, language, **extra):
        files = {"binaries/gcc-O0/o__r/b": b"full", "stripped/gcc-O0/o__r/b": b"strip",
                 "sources/x86_64/o__r/0.m.c": b"int f(void){return 0;}"}
        sha = {p: hashlib.sha256(d).hexdigest() for p, d in files.items()}
        unit = {"project": "o__r", "arch": "x86_64", "compiler": "gcc", "config": "O0",
                "binaries": {"b": {"sha256": sha["binaries/gcc-O0/o__r/b"],
                                   "stripped_sha256": sha["stripped/gcc-O0/o__r/b"],
                                   "functions": [{"source_path": "sources/x86_64/o__r/0.m.c"}]}}}
        if language != "c":
            unit["language"] = language
        files["truth/gcc-O0/o__r/targets.json"] = json.dumps(unit).encode()
        root = Path(tmp)
        lines = []
        for path, data in files.items():
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            (root / path).write_bytes(data)
            lines.append(json.dumps({"path": path, "size": len(data),
                                     "sha256": hashlib.sha256(data).hexdigest()}) + "\n")
        manifest = root / "manifest.jsonl.gz"
        with gzip.open(manifest, "wt") as f:
            f.write("".join(lines))
        meta = {"language": language, "arches": ["x86_64"], "compilers": ["gcc"], "configs": ["O0"],
                "revision": "a" * 40, **extra}
        return meta, manifest

    def test_a_c_corpus_with_dataset_inputs_is_downloaded_and_verified(self):
        with tempfile.TemporaryDirectory() as tmp:
            meta, manifest = self.corpus(tmp, "c", inputs="dataset")
            entries = language_inputs.entries_for(meta, manifest, "o__r", "x86_64", "")
            self.assertEqual(len(entries), 4)
            self.assertEqual(language_inputs.verify(tmp, entries, meta, "o__r", "x86_64"),
                             language_inputs.entries_digest(entries))

    def test_a_c_corpus_with_a_qualify_runs_artifacts_is_not_downloaded(self):
        with tempfile.TemporaryDirectory() as tmp:
            meta, manifest = self.corpus(tmp, "c")
            with self.assertRaisesRegex(ValueError, "qualify run"):
                language_inputs.entries_for(meta, manifest, "o__r", "x86_64", "")


class HubTokenTest(unittest.TestCase):
    """The download steps authenticate to the Hub; nothing else in the workflow,
    least of all a step that runs a measured tool, is given the token."""

    TOKEN = "HF_TOKEN: ${{ secrets.HF_TOKEN }}"

    def test_every_download_step_and_only_a_download_step_has_the_token(self):
        steps = WORKFLOW.split("\n      - ")
        downloads = [s for s in steps if "ci/language_inputs.py" in s]
        self.assertEqual(len(downloads), 2)  # truth_prepare and run
        for step in downloads:
            self.assertIn(self.TOKEN, step.split("run: |\n", 1)[0], step.splitlines()[0])
        self.assertEqual(WORKFLOW.count("secrets.HF_TOKEN"), len(downloads))
        for step in downloads:
            self.assertNotIn("setup_tool.sh", step)


class RateLimitedDownloadTest(unittest.TestCase):
    """The Hub limits a runner's IP (429, five-minute windows): two m2-go runs
    lost every tool job to it (51662532548, 51662543733)."""

    def run_download(self, failures, error=OSError):
        calls, waits = [], []

        def snapshot_download(**kwargs):
            calls.append(kwargs)
            if len(calls) <= failures:
                raise error("429 Client Error: Too Many Requests")
            return "/snapshot"

        err, out = io.StringIO(), io.StringIO()
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(out):
            try:
                got = language_inputs.download(snapshot_download, sleep=waits.append, repo_id="r", revision="v")
            except OSError as e:
                got = e
        self.assertEqual(out.getvalue(), "", "stdout carries the job's input digest")
        self.assertTrue(all(c == {"repo_id": "r", "revision": "v"} for c in calls), calls)
        return got, calls, waits

    def test_a_download_that_is_limited_twice_is_taken_the_third_time(self):
        got, calls, waits = self.run_download(2)
        self.assertEqual((got, len(calls), len(waits)), ("/snapshot", 3, 2))

    def test_a_download_that_never_works_fails_after_waiting_out_two_windows(self):
        got, calls, waits = self.run_download(99)
        self.assertIsInstance(got, OSError)
        self.assertEqual(len(calls), len(waits) + 1)
        self.assertGreaterEqual(sum(waits), 600)

    def test_an_error_that_is_not_the_network_s_is_not_retried(self):
        with self.assertRaises(ValueError):
            self.run_download(1, error=ValueError)


if __name__ == "__main__":
    unittest.main()
