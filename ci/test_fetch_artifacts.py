import gzip
import io
import json
import os
import tempfile
import threading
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
    served = {}  # blob id -> bytes sent
    ranges = True

    def log_message(self, *args):
        pass

    def do_GET(self):
        h = self.headers
        if self.path.startswith("/blob/"):
            return self.blob(int(self.path.split("/")[2]))
        if h.get("Authorization") != f"Bearer {TOKEN}":
            return self.send_error(401)
        if "/artifacts?" in self.path:
            body = json.dumps({"total_count": len(self.listing), "artifacts": self.listing}).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            return self.wfile.write(body)
        if self.path.endswith("/zip"):
            aid = self.path.split("/")[-2]
            self.send_response(302)
            self.send_header("Location", f"http://127.0.0.1:{self.server.server_port}/blob/{aid}")
            self.end_headers()
            return
        self.send_error(404)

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
        self.send_header("Content-Length", str(len(part)))
        self.end_headers()
        self.wfile.write(part)
        self.served[aid] = self.served.get(aid, 0) + len(part)


class FetchArtifactsTest(unittest.TestCase):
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
        Storage.served, Storage.ranges = {}, True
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


if __name__ == "__main__":
    unittest.main()
