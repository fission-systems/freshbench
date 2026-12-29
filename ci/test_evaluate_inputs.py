"""evaluate.yml downloads the inputs of a dataset-input job before it sets the tool up, on the
same runner. What that step installs must not reach the Python the tool runs in:
`ci/setup_tool.sh angr` refuses a package ci/angr-constraints.txt does not name
(evaluate run 51651568650), and the reuse key records the environment."""
import contextlib
import gzip
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import types
import unittest
from pathlib import Path
from unittest import mock

from ci import corpora, language_inputs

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

    def test_a_download_that_never_works_fails_after_waiting_out_six_windows(self):
        got, calls, waits = self.run_download(99)
        self.assertIsInstance(got, OSError)
        self.assertEqual(len(calls), len(waits) + 1)
        self.assertGreaterEqual(sum(waits), 6 * 300)

    def test_an_error_that_is_not_the_network_s_is_not_retried(self):
        with self.assertRaises(ValueError):
            self.run_download(1, error=ValueError)


class PartialSnapshotTest(unittest.TestCase):
    """After a failed call to the Hub `snapshot_download` answers with whatever its cache
    holds, without error (huggingface_hub 0.36.0: "we can't check if all the files are
    actually there"): m2-c sweep 28b7cbb02-52482068705 lost jobs to it."""

    def snapshots(self, *holdings):
        """A `snapshot_download` whose n-th call leaves `holdings[n]` (the last one again
        after that) in its snapshot, and the calls made."""
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        calls = []

        def snapshot_download(**kwargs):
            calls.append(dict(kwargs, xet_disabled=os.environ.get("HF_HUB_DISABLE_XET")))
            root = Path(kwargs.get("local_dir") or tmp.name)
            for rel in holdings[min(len(calls), len(holdings)) - 1]:
                (root / rel).parent.mkdir(parents=True, exist_ok=True)
                (root / rel).write_text("x")
            return str(root)

        return snapshot_download, calls

    def test_a_snapshot_without_every_expected_file_is_downloaded_again(self):
        snapshot_download, calls = self.snapshots(["a"], ["a", "d/b"])
        waits = []
        with contextlib.redirect_stderr(io.StringIO()):
            got = language_inputs.download(snapshot_download, expected=["a", "d/b"], sleep=waits.append)
        self.assertEqual((len(calls), len(waits)), (2, 1))
        self.assertTrue((Path(got) / "d/b").is_file())

    def test_a_snapshot_that_stays_partial_is_an_error(self):
        snapshot_download, calls = self.snapshots(["a"])
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaisesRegex(OSError, "1 of 2 files not downloaded"):
            language_inputs.download(snapshot_download, expected=["a", "b"], sleep=lambda _: None)
        self.assertEqual(len(calls), len(language_inputs.WAITS) + 1)

    def run_main(self, *argv, holdings):
        snapshot_download, calls = self.snapshots(*holdings)
        hub = types.SimpleNamespace(snapshot_download=snapshot_download)
        with mock.patch.dict(sys.modules, {"huggingface_hub": hub}), mock.patch.dict(os.environ), \
                mock.patch.object(language_inputs, "WAITS", (0,)), \
                mock.patch.object(sys, "argv", ["language_inputs.py", *argv]), \
                contextlib.redirect_stderr(io.StringIO()), contextlib.redirect_stdout(io.StringIO()):
            os.environ.pop("HF_HUB_DISABLE_XET", None)
            try:
                language_inputs.main()
            except OSError as e:
                return calls, e
        return calls, None

    def test_a_jobs_inputs_are_all_asked_for_over_plain_http(self):
        with tempfile.TemporaryDirectory() as tmp:
            calls, error = self.run_main("--corpus", "m2-c", "--project", "senegallang__senegal", "--arch",
                                         "x86_64", "--build", "gcc-O0", "--out", str(Path(tmp) / "out"),
                                         holdings=[[]])
        self.assertIn("files not downloaded", str(error))
        # a token request per Xet file runs into the Hub's smallest limit
        self.assertEqual({c["xet_disabled"] for c in calls}, {"1"})

    def test_the_gates_truth_download_is_complete_or_tried_again(self):
        meta = corpora.load("m2-c")
        with gzip.open(corpora.directory("m2-c") / "manifest.jsonl.gz", "rt") as f:
            truth = [f"m2-c/{e['path']}" for e in map(json.loads, f) if e["path"].startswith("truth/")]
        with tempfile.TemporaryDirectory() as tmp:
            calls, error = self.run_main("--truth", "--corpus", "m2-c", "--out", tmp,
                                         holdings=[truth[:500], truth])
            self.assertIsNone(error)
            self.assertEqual(len(calls), 2)
            self.assertEqual(calls[0]["revision"], meta["revision"])
            self.assertEqual(calls[0]["allow_patterns"], ["m2-c/truth/*"])
            self.assertTrue((Path(tmp) / truth[-1]).is_file())

    def test_the_publication_gate_downloads_truth_that_way(self):
        collect = (ROOT / "ci" / "collect_runs.sh").read_text()
        self.assertIn('python "$here/ci/language_inputs.py" --truth --corpus "$corpus" --out corpus-data', collect)
        self.assertNotIn("snapshot_download", collect)


if __name__ == "__main__":
    unittest.main()
