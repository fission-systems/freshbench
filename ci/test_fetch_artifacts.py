import gzip
import io
import json
import os
import re
import random
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from ci import fetch_artifacts as fa

TOKEN = "t0ken"


def artifact_zip(members):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in members.items():
            z.writestr(name, data)
    return buf.getvalue()


class Storage(BaseHTTPRequestHandler):
    """The GitHub API (listing, redirect) and the blob storage (range requests)."""

    zips = {}
    listing = []
    runs = {}   # run id -> the run's metadata, or None: the API answers 500
    branch = {"commit": {"sha": "aaaa"}}      # branches/main
    compare = {}                              # (base, head) -> {"status": ...}, or absent: 500
    served = {}  # blob id -> bytes sent
    requests = {}  # blob id -> requested byte ranges
    ranges = True
    refusals = {}  # artifact id -> [(status, headers, message)] answered before the redirect

    def log_message(self, *args):
        pass

    def do_GET(self):
        h = self.headers
        if self.path.startswith("/blob/"):
            return self.blob(int(self.path.split("/")[2]))
        if h.get("Authorization") != f"Bearer {TOKEN}":
            return self.send_error(401)
        if self.path == "/repos/o/r/branches/main":
            return self.json(self.branch)
        m = re.fullmatch(r"/repos/o/r/compare/([0-9a-f]+)\.\.\.([0-9a-f]+)", self.path)
        if m:
            return self.json(self.compare.get((m.group(1), m.group(2))))
        m = re.fullmatch(r"/repos/o/r/actions/runs/(\d+)", self.path)
        if m:
            doc = self.runs.get(m.group(1))
            if doc is None:
                return self.send_error(500)
            body = json.dumps(doc).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            return self.wfile.write(body)
        if "/artifacts?" in self.path:
            body = json.dumps({"total_count": len(self.listing), "artifacts": self.listing}).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            return self.wfile.write(body)
        if self.path.endswith("/zip"):
            aid = self.path.split("/")[-2]
            if self.refusals.get(aid):
                status, headers, message = self.refusals[aid].pop(0)
                body = json.dumps({"message": message}).encode()
                self.send_response(status)
                for k, v in headers.items():
                    self.send_header(k, v)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                return self.wfile.write(body)
            self.send_response(302)
            self.send_header("Location", f"http://127.0.0.1:{self.server.server_port}/blob/{aid}")
            self.end_headers()
            return
        self.send_error(404)

    def json(self, doc):
        if doc is None:
            return self.send_error(500)
        body = json.dumps(doc).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def blob(self, aid):
        aid = str(aid)
        data = self.zips[aid]
        rng = self.headers.get("Range")
        if rng and self.ranges:
            a, b = rng.removeprefix("bytes=").split("-")
            a, b = int(a), min(int(b), len(data) - 1)
            part = data[a:b + 1]
            self.send_response(206)
            self.send_header("Content-Range", f"bytes {a}-{b}/{len(data)}")
        else:
            part = data
            self.send_response(200)
        self.requests.setdefault(aid, []).append((a, b) if rng and self.ranges else None)
        self.send_header("Content-Length", str(len(part)))
        self.end_headers()
        self.wfile.write(part)
        self.served[aid] = self.served.get(aid, 0) + len(part)


class ArtifactServerTest(unittest.TestCase):
    """The fake API and storage; no tests of its own."""

    def setUp(self):
        records = gzip.compress(os.urandom(40000))  # does not compress further: big in the zip
        self.members = {
            "provenance.json": b'{"tool": "revng"}',
            "rows/revng.jsonl": b'{"row": 1}\n' * 50,
            "results/revng/gcc-O0/p/timing.jsonl": b'{"wall_s": 1.5}\n',
            "results/revng/gcc-O0/p/reuse.jsonl": b'{"key": "k"}\n',
            "results/revng/gcc-O0/p/records.jsonl.gz": records,
            "results/revng/gcc-O1/p/records.jsonl.gz": gzip.compress(os.urandom(40000)),
            "results/revng/gcc-O1/p/timing.jsonl": b'{"wall_s": 2.5}\n',
        }
        Storage.zips = {"5": artifact_zip(self.members), "6": artifact_zip({"x.txt": b"hi"}),
                        "7": artifact_zip({"y": b"no"})}
        Storage.listing = [
            {"id": 5, "name": "eval-p-x86_64-revng", "size_in_bytes": len(Storage.zips["5"]), "expired": False},
            {"id": 6, "name": "bound-p-x86_64-revng", "size_in_bytes": 1, "expired": False},
            {"id": 7, "name": "bins", "size_in_bytes": 1, "expired": False},
        ]
        Storage.served, Storage.ranges, Storage.requests = {}, True, {}
        Storage.refusals = {}
        # the real tail read is 256 KiB: larger than this whole test zip
        old = fa.TAIL
        fa.TAIL = 4096
        self.addCleanup(setattr, fa, "TAIL", old)
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Storage)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.api = f"http://127.0.0.1:{self.server.server_port}"
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.out = Path(self.tmp.name)

    def fetch(self, patterns=("eval-*", "bound-*"), skip=("*records.jsonl.gz",)):
        return fa.fetch_run("o/r", 1, str(self.out), list(patterns), list(skip), TOKEN, api=self.api,
                            workers=2, sleep=lambda s: None)


class FetchArtifactsTest(ArtifactServerTest):
    def test_the_layout_is_gh_run_download_s_without_the_skipped_members(self):
        n, files, got, total = self.fetch()
        self.assertEqual((n, files), (2, 6))
        base = self.out / "eval-p-x86_64-revng"
        for name, data in self.members.items():
            if name.endswith("records.jsonl.gz"):
                self.assertFalse((base / name).exists(), name)
            else:
                self.assertEqual((base / name).read_bytes(), data, name)
        self.assertEqual((self.out / "bound-p-x86_64-revng" / "x.txt").read_bytes(), b"hi")
        self.assertFalse((self.out / "bins").exists())

    def test_the_skipped_bytes_are_never_fetched(self):
        _, _, got, total = self.fetch()
        with zipfile.ZipFile(io.BytesIO(Storage.zips["5"])) as z:
            big = sum(i.compress_size for i in z.infolist() if i.filename.endswith("records.jsonl.gz"))
        self.assertGreater(big, 60000)
        # a tail, a central directory and four small files: far less than the skipped 80 kB
        self.assertLess(got, big // 4)
        self.assertLess(Storage.served["5"], big // 4)

    def test_contiguous_members_are_coalesced_without_crossing_skipped_records(self):
        rng = random.Random(123)
        members = {f"rows/before-{i}.jsonl": rng.randbytes(1024) for i in range(40)}
        skipped = "results/p/records.jsonl.gz"
        members[skipped] = rng.randbytes(100_000)
        members.update({f"rows/after-{i}.jsonl": rng.randbytes(1024) for i in range(40)})
        data = artifact_zip(members)
        Storage.zips["5"] = data
        self.fetch(patterns=("eval-*",))
        ranges = Storage.requests["5"]
        # Size probe, tail, at most one directory prefix and two member ranges.
        self.assertLessEqual(len(ranges), 5)
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            start = z.getinfo(skipped).header_offset
            end = z.getinfo("rows/after-0.jsonl").header_offset
        self.assertTrue(all(b < start or a >= end for a, b in ranges))
        base = self.out / "eval-p-x86_64-revng"
        for name, payload in members.items():
            if name == skipped:
                self.assertFalse((base / name).exists())
            else:
                self.assertEqual((base / name).read_bytes(), payload)

    def test_small_zip_reuses_the_tail_without_additional_requests(self):
        Storage.zips["5"] = artifact_zip({"rows/a.jsonl": b"a", "rows/b.jsonl": b"b"})
        self.fetch(patterns=("eval-*",))
        self.assertEqual(len(Storage.requests["5"]), 2)  # size probe and tail
        self.assertEqual(Storage.served["5"], len(Storage.zips["5"]) + 1)

    def test_range_cap_and_unusual_directory_order(self):
        entries = [("a", 0, 20, 20, 0, 0), ("b", 100, 20, 20, 0, 0),
                   ("c", 200, 20, 20, 0, 0)]
        old = fa.BATCH_BYTES
        fa.BATCH_BYTES = 150
        self.addCleanup(setattr, fa, "BATCH_BYTES", old)
        self.assertEqual([len(b) for b in fa.member_ranges(entries, 300, [])], [1, 1, 1])
        self.assertEqual(list(fa.member_ranges(entries[::-1], 300, [])),
                         [[(e, None)] for e in entries[::-1]])
        # A large gap between local headers isn't eagerly buffered.
        padded = [entries[0], ("b", 2000, 20, 20, 0, 0)]
        fa.BATCH_BYTES = old
        self.assertEqual(next(fa.member_ranges(padded, 2100, [])), [(padded[0], None)])

    def test_stored_members_with_local_extra_fields_and_large_member_fallback(self):
        buf = io.BytesIO()
        with zipfile.ZipFile(buf, "w", zipfile.ZIP_STORED) as z:
            z.writestr("dir/", b"")
            info = zipfile.ZipInfo("dir/extras")
            info.extra = b"\xff\xff\x04\x00test"
            z.writestr(info, b"small")
            z.writestr("dir/large", b"X" * 5000)
            z.writestr("dir/empty", b"")
        Storage.zips["5"] = buf.getvalue()
        old = fa.BATCH_BYTES
        fa.BATCH_BYTES = 1024
        self.addCleanup(setattr, fa, "BATCH_BYTES", old)
        self.fetch(patterns=("eval-*",), skip=())
        root = self.out / "eval-p-x86_64-revng" / "dir"
        self.assertEqual((root / "extras").read_bytes(), b"small")
        self.assertEqual((root / "large").read_bytes(), b"X" * 5000)
        self.assertEqual((root / "empty").read_bytes(), b"")

    def test_streamed_zip_data_descriptors_are_not_mistaken_for_payload(self):
        class Unseekable(io.BytesIO):
            def seek(self, *args):
                raise OSError("unseekable")

        buf = Unseekable()
        with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("rows/a", b"first")
            z.writestr("rows/b", b"second")
        Storage.zips["5"] = buf.getvalue()
        with zipfile.ZipFile(io.BytesIO(buf.getvalue())) as z:
            self.assertTrue(all(i.flag_bits & 8 for i in z.infolist()))
        self.fetch(patterns=("eval-*",), skip=())
        root = self.out / "eval-p-x86_64-revng" / "rows"
        self.assertEqual((root / "a").read_bytes(), b"first")
        self.assertEqual((root / "b").read_bytes(), b"second")

    def test_without_a_skip_every_member_is_fetched_identically(self):
        self.fetch(skip=())
        base = self.out / "eval-p-x86_64-revng"
        for name, data in self.members.items():
            self.assertEqual((base / name).read_bytes(), data, name)

    def test_no_matching_artifact_is_an_error(self):
        with self.assertRaises(fa.FetchError):
            self.fetch(patterns=("nothing-*",))

    def test_an_expired_artifact_is_an_error(self):
        Storage.listing[0]["expired"] = True
        with self.assertRaises(fa.FetchError) as e:
            self.fetch()
        self.assertIn("expired", str(e.exception))

    def test_storage_without_range_requests_is_refused_not_misread(self):
        Storage.ranges = False
        with self.assertRaises(fa.FetchError):
            self.fetch()

    def test_a_damaged_member_is_refused(self):
        z = bytearray(Storage.zips["5"])
        z[30 + len("provenance.json") + 2] ^= 0xFF  # a byte of the first member's data
        Storage.zips["5"] = bytes(z)
        with self.assertRaises(fa.FetchError) as e:
            self.fetch()
        self.assertIn("damaged", str(e.exception))

    def test_unsafe_member_names_are_refused(self):
        for bad in ("../x", "/etc/passwd", "a/../../b", "a\\b"):
            with self.assertRaises(fa.FetchError):
                fa.safe_member(bad)
        self.assertEqual(str(fa.safe_member("results/t/b/p/timing.jsonl")), "results/t/b/p/timing.jsonl")

    def test_a_wrong_token_is_not_retried_forever(self):
        waits = []
        with self.assertRaises(fa.FetchError):
            fa.fetch_run("o/r", 1, str(self.out), ["eval-*"], [], "wrong", api=self.api, sleep=waits.append)
        self.assertEqual(waits, [])



REAL_RUN = {"path": ".github/workflows/sweep.yml", "head_branch": "main", "event": "workflow_dispatch",
            "head_sha": "bbbb", "repository": {"full_name": "o/r"}, "head_repository": {"full_name": "o/r"}}


class RateLimitTest(ArtifactServerTest):
    """A sweep has more artifacts than one hour's API limit (5,000+ downloads for M2 C)."""

    def fetch_slept(self):
        slept = []
        fa.fetch_run("o/r", "1", str(self.out), ["eval-*"], [], TOKEN, api=self.api,
                     workers=1, sleep=slept.append)
        return slept

    def primary(self, seconds):
        headers = {"x-ratelimit-remaining": "0", "x-ratelimit-reset": str(int(time.time()) + seconds)}
        return (403, headers, "API rate limit exceeded for installation ID 1.")

    def test_an_exhausted_limit_is_waited_out_until_its_reset(self):
        Storage.refusals = {"5": [self.primary(1200)]}
        slept = self.fetch_slept()
        self.assertEqual(len(slept), 1)
        self.assertTrue(1195 <= slept[0] <= 1210, slept)

    def test_waiting_out_the_limit_does_not_use_up_the_retries(self):
        Storage.refusals = {"5": [self.primary(30)] + [(500, {}, "oops")] * (fa.TRIES - 1)}
        self.fetch_slept()
        self.assertTrue((self.out / "eval-p-x86_64-revng" / "provenance.json").is_file())

    def test_retry_after_is_honoured(self):
        Storage.refusals = {"5": [(429, {"retry-after": "90"}, "slow down")]}
        self.assertEqual(self.fetch_slept(), [90])

    def test_a_secondary_limit_without_headers_waits_a_minute(self):
        Storage.refusals = {"5": [(403, {}, "You have exceeded a secondary rate limit.")]}
        self.assertEqual(self.fetch_slept(), [60])

    def test_a_limit_that_never_lifts_is_given_up_with_the_reason(self):
        Storage.refusals = {"5": [self.primary(30)] * 50}
        with self.assertRaisesRegex(fa.FetchError, "rate limit exceeded"):
            self.fetch_slept()

    def test_another_403_is_retried_as_before(self):
        Storage.refusals = {"5": [(403, {"x-ratelimit-remaining": "4000"}, "Resource not accessible")] * 50}
        slept = []
        with self.assertRaisesRegex(fa.FetchError, "Resource not accessible"):
            fa.fetch_run("o/r", "1", str(self.out), ["eval-*"], [], TOKEN, api=self.api,
                         workers=1, sleep=slept.append)
        self.assertEqual(slept, list(fa.BACKOFF))


class RunWithoutArtifactsTest(unittest.TestCase):
    """A run that is over and left nothing is an answer; one that is not over, or whose state
    cannot be read, is "try again later". sweep-collect's gate takes exit 3 as the answer and
    anything else as a retry: a sweep with a run that failed before uploading anything was
    retried every hour and never closed (sweep d24137096-47223745492)."""

    def setUp(self):
        Storage.zips, Storage.listing, Storage.served, Storage.ranges = {}, [], {}, True
        Storage.runs = {}
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Storage)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.api = f"http://127.0.0.1:{self.server.server_port}"
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.out = Path(self.tmp.name)

    def fetch(self, run="11"):
        return fa.fetch_run("o/r", run, str(self.out), ["eval-*", "bound-*"], [], TOKEN, api=self.api,
                            workers=1, sleep=lambda s: None)

    def test_a_completed_run_that_did_not_succeed_and_has_no_artifact_is_an_answer(self):
        for conclusion in ("cancelled", "failure", "timed_out", "skipped"):
            Storage.runs = {"11": {"status": "completed", "conclusion": conclusion}}
            with self.assertRaises(fa.RunWithoutArtifacts) as e:
                self.fetch()
            self.assertIn("run 11", str(e.exception))
            self.assertIn(conclusion, str(e.exception))

    def test_a_run_still_going_is_not_an_answer(self):
        for status in ("in_progress", "queued", "waiting"):
            Storage.runs = {"11": {"status": status, "conclusion": None}}
            with self.assertRaises(fa.FetchError) as e:
                self.fetch()
            self.assertNotIsInstance(e.exception, fa.RunWithoutArtifacts)

    def test_a_completed_successful_run_without_artifacts_is_still_an_error_to_retry(self):
        Storage.runs = {"11": {"status": "completed", "conclusion": "success"}}
        with self.assertRaises(fa.FetchError) as e:
            self.fetch()
        self.assertNotIsInstance(e.exception, fa.RunWithoutArtifacts)

    def test_a_run_whose_state_cannot_be_read_is_not_an_answer(self):
        Storage.runs = {}   # the API answers 500 for it
        with self.assertRaises(fa.FetchError) as e:
            self.fetch()
        self.assertNotIsInstance(e.exception, fa.RunWithoutArtifacts)

    def test_a_dead_run_that_uploaded_something_is_fetched_as_before(self):
        zipped = artifact_zip({"rows/x.jsonl": b"{}\n"})
        Storage.zips = {"5": zipped}
        Storage.listing = [{"id": 5, "name": "eval-p", "size_in_bytes": len(zipped), "expired": False}]
        Storage.runs = {"11": {"status": "completed", "conclusion": "failure"}}
        self.assertEqual(self.fetch()[0], 1)


class CollectRunsExitCodeTest(unittest.TestCase):
    """ci/collect_runs.sh end to end as far as the fetch: exit 3 (the gate refuses, and the
    reason names the runs) for a run that is over and left nothing; any other non-zero status for
    one that is not over or cannot be read. `python` is a shim that points fetch_artifacts at a
    local API; everything else is the real script."""

    ROOT = Path(__file__).resolve().parent.parent

    def setUp(self):
        Storage.zips, Storage.listing, Storage.served, Storage.ranges = {}, [], {}, True
        Storage.runs = {}
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Storage)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.work = Path(self.tmp.name)
        shim = self.work / "bin"
        shim.mkdir()
        py = shim / "python"
        py.write_text(
            "#!/usr/bin/env bash\n"
            'case "$1" in\n'
            "  *fetch_artifacts.py)\n"
            "    shift\n"
            f"    export PYTHONPATH={self.ROOT}\n"
            '    exec %s -c "import sys, functools; from ci import fetch_artifacts as fa; '
            "fa.fetch_run = functools.partial(fa.fetch_run, api=sys.argv.pop(1), sleep=lambda s: None); "
            'fa.main()" "$FA_API" "$@" ;;\n'
            "  *) exec %s \"$@\" ;;\n"
            "esac\n" % (sys.executable, sys.executable))
        py.chmod(0o755)
        self.env = dict(os.environ, PATH=f"{shim}:{os.environ['PATH']}", GH_TOKEN=TOKEN,
                        GITHUB_REPOSITORY="o/r", FA_API=f"http://127.0.0.1:{self.server.server_port}")

    def collect(self, runs):
        return subprocess.run(["bash", str(self.ROOT / "ci" / "collect_runs.sh"), json.dumps(runs), "/bin/true"],
                              cwd=self.work, env=self.env, capture_output=True, text=True, timeout=120)

    def test_a_cancelled_run_with_no_artifacts_is_refused_with_the_run_named(self):
        Storage.runs = {"11": {"status": "completed", "conclusion": "cancelled"},
                        "12": {"status": "completed", "conclusion": "failure"}}
        p = self.collect(["11", "12"])
        self.assertEqual(p.returncode, 3, p.stdout + p.stderr)
        line = next(l for l in p.stdout.splitlines() if l.startswith("error:"))   # the line the sweep issue quotes
        self.assertIn("11", line)
        self.assertIn("12", line)

    def test_a_run_not_over_is_a_retry(self):
        Storage.runs = {"11": {"status": "in_progress", "conclusion": None}}
        p = self.collect(["11"])
        self.assertNotIn(p.returncode, (0, 3), p.stdout + p.stderr)

    def test_a_fetch_error_is_a_retry(self):
        Storage.runs = {}   # the API answers 500
        p = self.collect(["11"])
        self.assertNotIn(p.returncode, (0, 3), p.stdout + p.stderr)


class ManifestProvenanceTest(unittest.TestCase):
    """`sweep-<id>` is accepted only from the sweep.yml run on main of this repository."""

    def setUp(self):
        manifest = artifact_zip({"sweep.json": b'{"id": "abc123def-1", "runs": [5]}'})
        Storage.zips = {"9": manifest}
        self.wr = {"id": 1, "repository_id": 7, "head_repository_id": 7, "head_branch": "main", "head_sha": "bbbb"}
        Storage.branch = {"commit": {"sha": "aaaa"}}
        Storage.compare = {("aaaa", "bbbb"): {"status": "behind"}}   # main is ahead of the run's commit
        Storage.listing = [{"id": 9, "name": "sweep-abc123def-1", "size_in_bytes": len(manifest),
                            "expired": False, "workflow_run": dict(self.wr)}]
        Storage.runs = {"1": dict(REAL_RUN)}
        Storage.served, Storage.ranges = {}, True
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Storage)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.api = f"http://127.0.0.1:{self.server.server_port}"
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.out = Path(self.tmp.name)

    def fetch(self):
        return fa.fetch_run("o/r", 1, str(self.out), ["sweep-*"], [], TOKEN, api=self.api, workers=1,
                            sleep=lambda s: None)

    def refused(self, pattern):
        with self.assertRaisesRegex(fa.FetchError, pattern):
            self.fetch()
        self.assertFalse(list(self.out.rglob("sweep.json")), "a refused manifest was written")

    def test_the_real_sweep_run_is_accepted(self):
        self.assertEqual(self.fetch()[0], 1)
        self.assertTrue((self.out / "sweep-abc123def-1" / "sweep.json").is_file())

    def test_a_tag_named_main_whose_commit_is_not_on_main_is_refused(self):
        # the run says head_branch == "main" because a TAG of that name was dispatched;
        # its commit carries a modified sweep.yml that main never had
        for status in ("ahead", "diverged"):
            Storage.compare = {("aaaa", "bbbb"): {"status": status}}
            self.refused(f"not on main \\(compare says '{status}'\\)")
        Storage.compare = {("aaaa", "bbbb"): {}}
        self.refused("compare says None")

    def test_a_commit_on_main_is_accepted_even_when_main_has_moved_on(self):
        for status in ("behind", "identical"):
            Storage.compare = {("aaaa", "bbbb"): {"status": status}}
            self.assertEqual(self.fetch()[0], 1)

    def test_an_api_error_in_the_branch_check_fails_closed(self):
        Storage.compare = {}                      # compare answers 500
        self.refused("500|compare")
        Storage.compare = {("aaaa", "bbbb"): {"status": "behind"}}
        Storage.branch = None                     # branches/main answers 500
        self.refused("500|branches")
        Storage.branch = {"commit": {}}
        self.refused("no readable commit")

    def test_the_artifact_must_name_the_runs_commit(self):
        Storage.listing[0]["workflow_run"]["head_sha"] = "cccc"
        self.refused("names another commit")
        Storage.listing[0]["workflow_run"].pop("head_sha")
        self.refused("names another commit")
        Storage.listing[0]["workflow_run"]["head_sha"] = "bbbb"
        Storage.runs["1"] = {k: v for k, v in REAL_RUN.items() if k != "head_sha"}
        self.refused("names no commit")

    def test_a_run_of_another_repository_than_this_is_refused_whatever_its_head_says(self):
        # the run's own repository differs while its head repository is this one
        Storage.runs["1"] = {**REAL_RUN, "repository": {"full_name": "someone/r"}}
        self.refused("repository is 'someone/r'")

    def test_an_artifact_with_no_repository_ids_is_refused_even_when_both_are_missing(self):
        # None == None must not pass for "the same repository"
        for wr in ({"repository_id": None, "head_repository_id": None},
                   {"repository_id": None, "head_repository_id": 7},
                   {"head_repository_id": 7}, {}):
            Storage.listing[0]["workflow_run"] = {**self.wr, **wr}
            for k in [k for k in ("repository_id", "head_repository_id") if k not in wr]:
                Storage.listing[0]["workflow_run"].pop(k)
            self.refused("another repository")

    def test_a_manifest_from_a_branch_workflow_is_refused(self):
        Storage.runs["1"] = {**REAL_RUN, "head_branch": "attacker/sweep"}
        self.refused("head branch is 'attacker/sweep'")
        Storage.listing[0]["workflow_run"]["head_branch"] = "attacker/sweep"
        Storage.runs["1"] = dict(REAL_RUN)
        self.refused("does not say it came from run 1 on main")

    def test_a_manifest_from_another_workflow_file_is_refused(self):
        Storage.runs["1"] = {**REAL_RUN, "path": ".github/workflows/evil.yml"}
        self.refused("path is '.github/workflows/evil.yml'")

    def test_a_manifest_from_a_fork_is_refused(self):
        Storage.runs["1"] = {**REAL_RUN, "head_repository": {"full_name": "someone/r"}}
        self.refused("head repository is 'someone/r'")
        Storage.runs["1"] = dict(REAL_RUN)
        Storage.listing[0]["workflow_run"]["head_repository_id"] = 8
        self.refused("another repository")

    def test_a_manifest_of_a_run_that_was_not_dispatched_is_refused(self):
        Storage.runs["1"] = {**REAL_RUN, "event": "push"}
        self.refused("event is 'push'")

    def test_a_run_whose_metadata_cannot_be_read_fails_closed(self):
        Storage.runs["1"] = None   # the API answers 500 for it
        self.refused("500|actions/runs/1")
        Storage.runs["1"] = {"path": ".github/workflows/sweep.yml"}   # fields missing
        self.refused("head branch is None")
        # an artifact that names another run than the one it was listed under
        Storage.runs["1"] = dict(REAL_RUN)
        Storage.listing[0]["workflow_run"]["id"] = 2
        self.refused("does not say it came from run 1")
        Storage.listing[0].pop("workflow_run")
        self.refused("does not say it came from run 1")

    def test_other_artifacts_are_not_subject_to_it(self):
        # eval-/bound- artifacts of any run are fetched as before: the check is for manifests
        Storage.zips["5"] = artifact_zip({"provenance.json": b"{}"})
        Storage.listing = [{"id": 5, "name": "eval-p-x86_64-revng", "size_in_bytes": 1, "expired": False}]
        Storage.runs = {}
        n = fa.fetch_run("o/r", 1, str(self.out), ["eval-*"], [], TOKEN, api=self.api, workers=1, sleep=lambda s: None)
        self.assertEqual(n[0], 1)


if __name__ == "__main__":
    unittest.main()
