"""The adapters that set a per-function time limit for FreshBench mark a
function stopped at it with `timed_out` (adapters/README.md), from the tool's
own state: FreshBench reruns such a binary alone when it ran beside others
(crates/freshbench/src/adapters.rs `needs_solo_rerun`; the harness side is
tested in crates/freshbench/tests/solo_rerun.rs). ghidra-rs's line is tested
in its own crate (`cargo test --manifest-path adapters/ghidra-rs/Cargo.toml`).
The Ghidra script needs a Ghidra install to run, so its contract is pinned
here on its source: the marker comes from `isTimedOut()`, never from the
error message."""
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


class GhidraTimeoutMarkerTest(unittest.TestCase):
    def setUp(self):
        self.src = (ROOT / "adapters/ghidra/FreshBenchDecompile.java").read_text()

    def test_the_marker_is_ghidra_s_timeout_state(self):
        self.assertRegex(self.src, r"timedOut\s*=\s*r\s*!=\s*null\s*&&\s*r\.isTimedOut\(\)\s*;")
        # the limit is the one the adapter sets
        self.assertIn('getOrDefault("GHIDRA_FUNCTION_TIMEOUT", "300")', self.src)
        self.assertIn("dec.decompileFunction(f, timeout, monitor)", self.src)

    def test_the_marker_is_written_on_the_answer_line_and_read_from_no_message(self):
        self.assertRegex(self.src, r'\(timedOut \? ",\\"timed_out\\":true" : ""\)')
        # never derived from the error's wording
        self.assertNotRegex(self.src, r"timedOut\s*=.*(getErrorMessage|contains|matches)")


if __name__ == "__main__":
    unittest.main()
