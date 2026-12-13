#!/usr/bin/env python3
"""Compare artifact fetchers on an identical deterministic local ZIP.

Usage: python -m ci.bench_fetch_artifacts --baseline /tmp/fetch_artifacts_before.py
No GitHub requests, tokens, corpus binaries, or publication are involved.
"""
import argparse
import hashlib
import importlib.util
import random
import statistics
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

from ci import fetch_artifacts
from ci.test_fetch_artifacts import Storage, TOKEN, artifact_zip


def load_baseline(path):
    spec = importlib.util.spec_from_file_location("baseline_fetch_artifacts", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--delay-ms", type=float, default=5)
    parser.add_argument("--layout", choices=("dense", "sparse"), default="dense")
    args = parser.parse_args()
    if args.repeats < 1 or args.delay_ms < 0:
        parser.error("repeats must be positive and delay nonnegative")
    baseline = load_baseline(args.baseline)
    rng = random.Random(94)
    if args.layout == "dense":
        members = {f"rows/before-{i}.jsonl": rng.randbytes(4096) for i in range(128)}
        members["results/p/records.jsonl.gz"] = rng.randbytes(2 * 1024 * 1024)
        members.update({f"rows/after-{i}.jsonl": rng.randbytes(4096) for i in range(128)})
    else:
        members = {}
        for i in range(256):
            members[f"rows/{i}.jsonl"] = rng.randbytes(4096)
            members[f"results/{i}/records.jsonl.gz"] = rng.randbytes(8192)
    archive = artifact_zip(members)

    class DelayedStorage(Storage):
        def blob(self, aid):
            time.sleep(args.delay_ms / 1000)
            return super().blob(aid)

    DelayedStorage.zips = {"5": archive}
    DelayedStorage.listing = [{"id": 5, "name": "eval-fixture",
                               "size_in_bytes": len(archive), "expired": False}]
    server = ThreadingHTTPServer(("127.0.0.1", 0), DelayedStorage)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    api = f"http://127.0.0.1:{server.server_port}"
    expected = {name: hashlib.sha256(data).hexdigest()
                for name, data in members.items() if not name.endswith("records.jsonl.gz")}
    results = {"base": [], "head": []}
    try:
        for i in range(args.repeats):
            order = [("base", baseline), ("head", fetch_artifacts)]
            if i % 2:
                order.reverse()
            for name, module in order:
                DelayedStorage.requests, DelayedStorage.served = {}, {}
                with tempfile.TemporaryDirectory() as tmp:
                    wall, cpu = time.perf_counter(), time.process_time()
                    _, count, got, _ = module.fetch_run(
                        "o/r", 1, tmp, ["eval-*"], ["*records.jsonl.gz"],
                        TOKEN, api=api, workers=1, sleep=lambda _: None)
                    elapsed, consumed = time.perf_counter() - wall, time.process_time() - cpu
                    root = Path(tmp) / "eval-fixture"
                    actual = {p.relative_to(root).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
                              for p in root.rglob("*") if p.is_file()}
                    if count != len(expected) or actual != expected:
                        raise RuntimeError("extraction differs from the independent fixture")
                    results[name].append((elapsed, consumed, len(DelayedStorage.requests["5"]), got))
    finally:
        server.shutdown()
        server.server_close()
        thread.join()
    print(f"ZIP: {len(archive)} bytes; {len(expected)} selected members; "
          f"{args.layout} layout, 2 MiB skipped payload; {args.delay_ms:g} ms/blob request")
    print("version  median_wall_s  median_cpu_s  requests  fetched_bytes")
    for name, rows in results.items():
        wall, cpu, requests, got = map(statistics.median, zip(*rows))
        print(f"{name:7}  {wall:13.4f}  {cpu:12.4f}  {requests:8.0f}  {got:13.0f}")
        print("  wall samples:", ", ".join(f"{row[0]:.4f}" for row in rows))
    print("All written file hashes match the independent fixture (both versions).")


if __name__ == "__main__":
    main()
