"""Local opt-in diagnostic for issue #41. Never part of a result record."""
import contextlib
import json
import os
import tempfile
import time


class Profile:
    def __init__(self, directory, binary):
        self.file = None
        if directory:
            try:
                self.file = tempfile.NamedTemporaryFile(
                    mode="w", encoding="utf-8", prefix="angr-", suffix=".jsonl",
                    dir=directory, delete=False,
                )
            except OSError:
                return  # diagnostics cannot change an adapter result
            self.write({"kind": "meta", "binary": binary, "pid": os.getpid()})

    def write(self, record):
        if self.file is not None:
            try:
                self.file.write(json.dumps(record, separators=(",", ":")) + "\n")
                # A timeout/kill must leave the last stage's begin record.
                self.file.flush()
            except OSError:
                with contextlib.suppress(OSError):
                    self.file.close()
                self.file = None

    @contextlib.contextmanager
    def span(self, stage, address=None):
        if self.file is None:
            yield
            return
        wall = time.monotonic_ns()
        cpu = time.process_time_ns()
        record = {"stage": stage, "address": address}
        self.write({"kind": "begin", **record, "monotonic_ns": wall})
        status = "error"
        try:
            yield
            status = "ok"
        finally:
            self.write({"kind": "end", **record, "status": status,
                        "wall_ns": time.monotonic_ns() - wall,
                        "cpu_ns": time.process_time_ns() - cpu})

    def close(self):
        if self.file is not None:
            with contextlib.suppress(OSError):
                self.file.close()
            self.file = None
