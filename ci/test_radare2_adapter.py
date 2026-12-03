"""The radare2 adapter translates radare2's own JSON into the analysis export
(`crates/freshbench/src/export.rs`). The fixtures are real radare2 6.2.6 output
(`aaa; aflj`, `axlj`, `fj`) of the stripped x86-64 probe binary of
docs/rfc-assets/probe-mini.c, built as probe-run.sh builds it."""
import importlib.machinery
import importlib.util
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIX = ROOT / "crates/freshbench/tests/fixtures/radare2"
RUN = ROOT / "adapters/radare2/run"


def adapter():
    os.environ.setdefault("R2_BIN", "r2")
    loader = importlib.machinery.SourceFileLoader("radare2_adapter", str(RUN))
    spec = importlib.util.spec_from_loader("radare2_adapter", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def fixture(name):
    return json.loads((FIX / f"{name}.json").read_text())


def expected():
    return [json.loads(l) for l in (FIX / "expected.jsonl").read_text().splitlines()]


def track(lines, name):
    return next(l for l in lines if l.get("track") == name)


class TranslateTest(unittest.TestCase):
    def setUp(self):
        self.lines = adapter().translate(fixture("aflj"), fixture("axlj"), fixture("fj"))

    def test_matches_the_checked_in_listing(self):
        self.assertEqual(self.lines, expected())

    def test_function_lines_are_the_boundary_list(self):
        funcs = [l for l in self.lines if "start" in l]
        self.assertEqual(len(funcs), 18)
        self.assertEqual([f["start"] for f in funcs], sorted(f["start"] for f in funcs))
        # radare2's own type and flag: `loc` is a fragment, `fcn` a function
        by = {f["start"]: f for f in funcs}
        self.assertEqual(by["0x201280"]["kind"], "fragment")
        self.assertEqual(by["0x201300"]["kind"], "function")
        self.assertIs(by["0x201300"]["noreturn"], False)
        self.assertEqual(by["0x201300"]["end"], "0x201385")

    def test_jump_tables_are_radares_case_flags(self):
        tables = {t["jump"]: t["targets"] for t in track(self.lines, "jumptables")["tables"]}
        # two real switches (9 and 7 cases) and the 4-case table radare2 also
        # reports at an indirect call through a function-pointer array
        self.assertEqual({j: len(t) for j, t in tables.items()}, {"0x2012db": 4, "0x201307": 9, "0x201398": 7})

    def test_call_edges_and_what_is_not_one(self):
        edges = track(self.lines, "callgraph")["edges"]
        self.assertTrue(edges and all(e["kind"] in ("call", "tail") for e in edges))
        self.assertTrue(all("site" in e and ("to" in e) != ("import" in e) for e in edges))
        # a switch's jumps to its case locations are not edges
        starts = {l["start"] for l in self.lines if l.get("kind") == "fragment"}
        self.assertFalse([e for e in edges if e["kind"] == "tail" and e["to"] in starts])
        # no indirect sites: radare2 exports none
        self.assertNotIn("indirect_sites", track(self.lines, "callgraph"))

    def test_xrefs_are_data_and_strings(self):
        refs = track(self.lines, "xrefs")["refs"]
        self.assertEqual({r["kind"] for r in refs}, {"data", "string"})
        self.assertEqual(sum(r["kind"] == "string" for r in refs), 2)

    def test_imports_are_edges_to_a_name(self):
        a = adapter()
        aflj = [
            {"addr": 0x1000, "name": "main", "type": "fcn", "minaddr": 0x1000, "maxaddr": 0x1040},
            {"addr": 0x1100, "name": "sym.imp.puts", "type": "sym", "minaddr": 0x1100, "maxaddr": 0x1106},
            {"addr": 0x1200, "name": "fcn.00001200", "type": "fcn", "minaddr": 0x1200, "maxaddr": 0x1210},
        ]
        axlj = [
            {"from": 0x1010, "addr": 0x1100, "type": "CALL"},
            {"from": 0x1020, "addr": 0x1200, "type": "CODE", "name": "main+32"},
            # a jump inside the function it targets is a loop, not a tail call
            {"from": 0x1205, "addr": 0x1200, "type": "CODE"},
        ]
        lines = a.translate(aflj, axlj, [])
        self.assertEqual([l["start"] for l in lines if "start" in l], ["0x1000", "0x1200"])
        self.assertEqual(
            track(lines, "callgraph")["edges"],
            [
                {"site": "0x1010", "import": "puts", "kind": "call"},
                {"site": "0x1020", "to": "0x1200", "kind": "tail"},
            ],
        )

    def test_decompile_answers_every_address_with_an_error(self):
        a = adapter()
        with tempfile.TemporaryDirectory() as t:
            addrs, out = Path(t, "a"), Path(t, "o")
            addrs.write_text("0x10\n\n0x20\n")

            class A:
                addresses, out = str(addrs), str(Path(t, "o"))

            self.assertEqual(a.decompile(A), 0)
            rows = [json.loads(l) for l in out.read_text().splitlines()]
        self.assertEqual([r["address"] for r in rows], ["0x10", "0x20"])
        self.assertTrue(all(r["code"] is None and r["error"] for r in rows))


class FakeRadare2Test(unittest.TestCase):
    """The adapter against a radare2 that dies, stops early or prints strange
    JSON: never "delivered, empty" (an empty track on a binary without switches
    scores perfect), always a non-zero exit with the child's ending in the
    harness's form (`[signal: N (SIG...)]`)."""

    FULL = (
        "FBR2_AFLJ_FBR2\n" + json.dumps(fixture("aflj")) + "\n"
        "FBR2_AXLJ_FBR2\n" + json.dumps(fixture("axlj")) + "\n"
        "FBR2_FJ_FBR2\n" + json.dumps(fixture("fj")) + "\n"
        "FBR2_END_FBR2\n"
    )

    def run_adapter(self, printed, then="exit 0"):
        with tempfile.TemporaryDirectory() as t:
            fake = Path(t, "r2")
            Path(t, "printed").write_text(printed)
            fake.write_text(f"#!/bin/sh\ncat '{t}/printed'\n{then}\n")
            fake.chmod(0o755)
            out = Path(t, "out.jsonl")
            p = subprocess.run(
                [str(RUN), "--list-functions", "--binary", str(FIX / "mini-x86_64.stripped"), "--elf-base", "0x0", "--out", str(out)],
                capture_output=True, text=True, env={**os.environ, "R2_BIN": str(fake)},
            )
            return p, (out.read_text() if out.exists() else None)

    def test_a_complete_run_is_delivered(self):
        p, out = self.run_adapter(self.FULL)
        self.assertEqual((p.returncode, [json.loads(l) for l in out.splitlines()]), (0, expected()), p.stderr)

    def test_a_crash_after_the_function_list_delivers_nothing(self):
        partial = self.FULL.split("FBR2_AXLJ_FBR2")[0]
        p, out = self.run_adapter(partial, then="kill -SEGV $$")
        self.assertEqual(p.returncode, 1)
        self.assertIsNone(out)
        self.assertIn("[signal: 11 (SIGSEGV)]", p.stderr)
        self.assertIn("AXLJ", p.stderr)

    def test_a_kill_reads_as_the_memory_cap_kills(self):
        p, out = self.run_adapter(self.FULL.split("FBR2_FJ_FBR2")[0], then="kill -KILL $$")
        self.assertEqual(p.returncode, 1)
        self.assertIn("[signal: 9 (SIGKILL)]", p.stderr)

    def test_partial_output_with_a_clean_exit_delivers_nothing(self):
        # radare2 ended 0 after the first two commands: the tables must not be "empty"
        p, out = self.run_adapter(self.FULL.split("FBR2_FJ_FBR2")[0])
        self.assertEqual(p.returncode, 1)
        self.assertIsNone(out)
        self.assertIn("FJ", p.stderr)

    def test_a_missing_end_marker_delivers_nothing(self):
        p, out = self.run_adapter(self.FULL.replace("FBR2_END_FBR2\n", ""))
        self.assertEqual(p.returncode, 1)
        self.assertIsNone(out)
        self.assertIn("END", p.stderr)

    def test_a_blank_line_before_the_json_is_not_a_missing_document(self):
        full = self.FULL.replace("FBR2_FJ_FBR2\n", "FBR2_FJ_FBR2\n\n")
        p, out = self.run_adapter(full)
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertEqual([json.loads(l) for l in out.splitlines()], expected())
        self.assertIsNone(adapter().json_of("\n\n"))

    def test_a_command_that_printed_no_json_is_unreadable_output(self):
        empty = self.FULL.replace("FBR2_FJ_FBR2\n", "FBR2_FJ_FBR2\nsome text\n", 1).replace(json.dumps(fixture("fj")) + "\n", "", 1)
        p, out = self.run_adapter(empty)
        self.assertEqual(p.returncode, 1)
        self.assertIsNone(out)
        self.assertIn("output is not JSON", p.stderr)

    def test_json_the_adapter_cannot_read_is_unreadable_output_not_a_crash(self):
        bad = self.FULL.replace('"addr"', '"adr"', 1)
        p, out = self.run_adapter(bad)
        self.assertEqual(p.returncode, 1)
        self.assertIsNone(out)
        # `adapters.rs failure_kind` sorts this text as the harness's own
        self.assertIn("output is not JSON", p.stderr)


@unittest.skipUnless(
    shutil.which("r2") and subprocess.run(["r2", "-v"], capture_output=True, text=True).stdout.startswith("radare2 6.2.6"),
    "radare2 6.2.6 (the pin) is not installed",
)
class EndToEndTest(unittest.TestCase):
    def test_the_adapter_on_the_fixture_binary_writes_the_checked_in_listing(self):
        with tempfile.TemporaryDirectory() as t:
            out = Path(t, "functions.jsonl")
            subprocess.run(
                [str(RUN), "--list-functions", "--binary", str(FIX / "mini-x86_64.stripped"), "--elf-base", "0x200000", "--out", str(out)],
                check=True,
                env={**os.environ, "R2_BIN": shutil.which("r2")},
            )
            self.assertEqual([json.loads(l) for l in out.read_text().splitlines()], expected())


if __name__ == "__main__":
    unittest.main()
