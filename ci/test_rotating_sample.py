"""The rotating-sample workflow (.github/workflows/rotating-sample.yml) and the script it runs
(ci/rotating_sample.sh).

What the draw selects is tested in Rust (`sample_rotation`, `tests/sample_rotation_cli.rs`).
This runs the script itself, in a scratch checkout holding a three-file corpus, against a stub
`curl` (it serves the fixture files and logs the URLs) and a stub `freshbench` (it writes a
deterministic draw and logs its arguments), so what is tested is the wiring: which files are
fetched, what each is checked against, which samples the draw is kept apart from, and that a
draw that is not the same twice, or that overlaps, fails the job.
"""

import datetime
import gzip
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "rotating-sample.yml"
PINNED = re.compile(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")
REV = "ab" * 20

STUB_CURL = r"""#!/usr/bin/env bash
# serves $FIXTURES/<path after /m1/>, logs the URL; STUB_CURL_CORRUPT=1 serves other bytes
out=; url=
while [ $# -gt 0 ]; do
  case "$1" in -o) out=$2; shift 2;; -*) shift;; *) url=$1; shift;; esac
done
echo "$url" >> "$STUB_LOG/curl"
p=${url#*/m1/}
mkdir -p "$(dirname "$out")"
if [ -n "${STUB_CURL_CORRUPT:-}" ]; then echo corrupt > "$out"; else cp "$FIXTURES/$p" "$out"; fi
"""

STUB_FB = r"""#!/usr/bin/env bash
# `sample rotate ... --period P ... --out F`: a draw that depends on P only (and on a counter
# when STUB_NONDET is set); `sample overlap A B`: exits STUB_OVERLAP_RC
echo "$*" >> "$STUB_LOG/freshbench"
[ "$1 $2" = "sample overlap" ] && { echo "0 binaries and 0 functions in both"; exit "${STUB_OVERLAP_RC:-0}"; }
[ "$1 $2" = "sample rotate" ] || exit 2
shift 2
period=; out=
while [ $# -gt 0 ]; do
  case "$1" in --period) period=$2; shift 2;; --out) out=$2; shift 2;; *) shift;; esac
done
n=$(cat "$STUB_LOG/n" 2>/dev/null || echo 0); echo $((n + 1)) > "$STUB_LOG/n"
extra=; [ -n "${STUB_NONDET:-}" ] && extra=$n
printf '{"sample_set":{"rows":825,"binaries":48,"distinct_functions":709,"derivation":{"kind":"rotating","period":"%s","builds_left_out":["x"]}}}\n' "$period" > "$out"
echo "row $period $extra" >> "$out"
"""


def sha(b):
    return hashlib.sha256(b).hexdigest()


class RotatingSampleTest(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        self.root = self.tmp / "repo"
        self.log = self.tmp / "log"
        self.fix = self.tmp / "fixtures"
        self.bin = self.tmp / "bin"
        for d in (self.root / "ci", self.root / "corpus" / "m1", self.log, self.fix, self.bin):
            d.mkdir(parents=True)
        for name in ("rotating_sample.sh", "retry.sh"):
            shutil.copy(ROOT / "ci" / name, self.root / "ci" / name)
        # corpora.py: only `field m1 <key>`, read from the scratch corpus.json
        (self.root / "ci" / "corpora.py").write_text(
            "import json, sys\n"
            "print(json.load(open(sys.path[0] + '/../corpus/m1/corpus.json'))[sys.argv[3]])\n"
        )
        files = {"truth/p/a.json": b'{"a":1}', "sources/p/a.c": b"int a(void){return 1;}\n",
                 "binaries/x/p/a": b"\x7fELF-not-fetched"}
        for p, data in files.items():
            (self.fix / p).parent.mkdir(parents=True, exist_ok=True)
            (self.fix / p).write_bytes(data)
        manifest = "".join(json.dumps({"path": p, "sha256": sha(d), "size": len(d)}) + "\n"
                           for p, d in files.items()).encode()
        m1 = self.root / "corpus" / "m1"
        with gzip.GzipFile(m1 / "manifest.jsonl.gz", "wb", mtime=0) as f:
            f.write(manifest)
        (m1 / "corpus.json").write_text(json.dumps({"revision": REV}))
        (m1 / "sample.jsonl").write_text(json.dumps(
            {"sample_set": {"corpus_revision": REV, "manifest_sha256": sha(manifest)}}) + "\n")
        (m1 / "duplicates-x86_64.json").write_text("{}")
        for name, body in (("curl", STUB_CURL), ("freshbench", STUB_FB)):
            p = self.bin / name
            p.write_text(body)
            p.chmod(p.stat().st_mode | stat.S_IEXEC)
        self.env = {**os.environ, "PATH": f"{self.bin}:{os.environ['PATH']}", "STUB_LOG": str(self.log),
                    "FIXTURES": str(self.fix), "RETRY_WAIT_S": "0", "ROTATING_DATA": str(self.tmp / "data")}
        self.out = self.tmp / "out"

    def run_script(self, period, **env):
        return subprocess.run(
            [str(self.root / "ci" / "rotating_sample.sh"), str(self.bin / "freshbench"), period, str(self.out)],
            capture_output=True, text=True, env={**self.env, **env}, timeout=120)

    def logged(self, name):
        p = self.log / name
        return p.read_text().splitlines() if p.exists() else []

    def rotate_args(self):
        return [l for l in self.logged("freshbench") if l.startswith("sample rotate")]

    def test_a_period_is_drawn_from_the_pinned_files_only(self):
        r = self.run_script("2026-W51")
        self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
        urls = self.logged("curl")
        self.assertEqual(len(urls), 2, urls)  # the truth file and the source, never a binary
        self.assertTrue(all(f"/resolve/{REV}/m1/" in u for u in urls), urls)
        self.assertFalse([u for u in urls if "binaries/" in u], urls)
        self.assertTrue((self.out / "rotating-2026-W51.jsonl").is_file())
        summary = (self.out / "summary.md").read_text()
        self.assertIn("Rotating sample (L3) of 2026-W51", summary)
        self.assertIn("| rows | 825 |", summary)
        self.assertIn("never published", summary)
        # the same period twice and the pinned sample named as the one kept apart from
        args = self.rotate_args()
        self.assertEqual(len(args), 2)
        self.assertIn("--period 2026-W51", args[0])
        self.assertIn(f"--disjoint-from {self.root}/corpus/m1/sample.jsonl", args[0])

    def test_no_period_is_the_current_iso_week(self):
        r = self.run_script("")
        self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
        y, w, _ = datetime.datetime.now(datetime.timezone.utc).isocalendar()
        self.assertTrue((self.out / f"rotating-{y}-W{w:02d}.jsonl").is_file(), list(self.out.iterdir()))

    def test_a_period_of_another_shape_is_refused_before_anything_is_fetched(self):
        for bad in ("week51", "2026-W5", "2026-12-01", "../x", "2026-W51; rm -rf /", "2026 W51"):
            with self.subTest(period=bad):
                r = self.run_script(bad)
                self.assertNotEqual(r.returncode, 0)
                self.assertIn("period is a week", r.stdout + r.stderr)
                self.assertEqual(self.logged("curl"), [])
                self.assertEqual(self.logged("freshbench"), [])

    def test_a_committed_draw_of_another_period_is_kept_apart_from_but_not_the_periods_own(self):
        rot = self.root / "corpus" / "m1" / "rotating"
        rot.mkdir()
        (rot / "2026-W50.jsonl").write_text("{}\n")
        (rot / "2026-W51.jsonl").write_text("{}\n")
        r = self.run_script("2026-W51")
        self.assertEqual(r.returncode, 0, r.stderr + r.stdout)
        first = self.rotate_args()[0]
        self.assertIn("rotating/2026-W50.jsonl", first)
        self.assertNotIn("rotating/2026-W51.jsonl", first)
        # and the draw is checked against each of them
        overlaps = [l for l in self.logged("freshbench") if l.startswith("sample overlap")]
        self.assertEqual(len(overlaps), 2, overlaps)

    def test_a_fetched_file_that_differs_from_the_manifest_fails_before_any_draw(self):
        r = self.run_script("2026-W51", STUB_CURL_CORRUPT="1")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("differs from the pinned manifest", r.stdout + r.stderr)
        self.assertEqual(self.rotate_args(), [])

    def test_a_file_already_in_the_data_directory_is_checked_not_trusted(self):
        bad = self.tmp / "data" / "truth" / "p" / "a.json"
        bad.parent.mkdir(parents=True)
        bad.write_text("tampered")
        r = self.run_script("2026-W51")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("differs from the pinned manifest", r.stdout + r.stderr)
        self.assertEqual(self.rotate_args(), [])

    def test_a_sample_that_names_another_revision_than_the_pin_is_refused(self):
        s = self.root / "corpus" / "m1" / "sample.jsonl"
        s.write_text(s.read_text().replace(REV, "cd" * 20))
        r = self.run_script("2026-W51")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("another corpus revision", r.stdout + r.stderr)
        self.assertEqual(self.logged("curl"), [])

    def test_a_draw_that_is_not_the_same_twice_fails(self):
        r = self.run_script("2026-W51", STUB_NONDET="1")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("not the same bytes twice", r.stdout + r.stderr)

    def test_a_draw_that_shares_something_with_the_pinned_sample_fails(self):
        r = self.run_script("2026-W51", STUB_OVERLAP_RC="1")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("shares binaries or functions", r.stdout + r.stderr)


class WorkflowTest(unittest.TestCase):
    def setUp(self):
        self.text = WORKFLOW.read_text()
        self.doc = yaml.safe_load(self.text)
        # PyYAML reads the key `on` as True
        self.on = self.doc.get("on", self.doc.get(True))
        self.steps = [s for j in self.doc["jobs"].values() for s in j["steps"]]

    def test_only_a_schedule_and_a_manual_run_start_it(self):
        self.assertEqual(sorted(self.on), ["schedule", "workflow_dispatch"])
        self.assertEqual(sorted(self.on["workflow_dispatch"]["inputs"]), ["period"])

    def test_it_runs_on_main_with_a_read_only_token_and_no_secret(self):
        job = self.doc["jobs"]["draw"]
        self.assertEqual(job["if"], "github.ref == 'refs/heads/main'")
        self.assertEqual(self.doc["permissions"], {})
        self.assertEqual(job["permissions"], {"contents": "read"})
        self.assertNotIn("secrets.", self.text)

    def test_every_action_is_pinned_by_commit_and_no_expression_is_in_a_script(self):
        for s in self.steps:
            if "uses" in s:
                self.assertRegex(s["uses"], PINNED)
            self.assertNotIn("${{", s.get("run", ""))

    def test_the_period_reaches_the_script_through_env_and_the_draw_is_kept(self):
        draw = next(s for s in self.steps if "rotating_sample.sh" in s.get("run", ""))
        self.assertEqual(draw["env"]["PERIOD"], "${{ inputs.period }}")
        self.assertIn('"$PERIOD"', draw["run"])
        upload = next(s for s in self.steps if s.get("uses", "").startswith("actions/upload-artifact@"))
        self.assertEqual(upload["with"]["name"], "rotating-sample")

    def test_no_decompiler_is_built_or_run_and_nothing_is_published(self):
        # what the steps run and use, not the comments that say what they do not
        code = "\n".join(s.get("run", "") + " " + s.get("uses", "") for s in self.steps)
        for word in ("sample run", "sample site", "setup_tool", "pages.yml", "git push", "gh api", "gh pr"):
            self.assertNotIn(word, code, word)
        self.assertEqual(self.doc["jobs"]["draw"]["permissions"], {"contents": "read"})


if __name__ == "__main__":
    unittest.main()
