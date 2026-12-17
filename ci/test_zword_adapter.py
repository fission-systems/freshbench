"""The zword adapter translates zword's JSON replies into the adapter contract
(adapters/README.md) and adds nothing of its own. A fake `zword` stands in for
the tool: it answers each command from a scenario and logs the calls, so the
tests see exactly what the adapter asked and what it wrote."""
import json
import os
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUN = ROOT / "adapters/zword/run"

FAKE = textwrap.dedent('''\
    #!/usr/bin/env python3
    import base64, json, os, sys
    spec = json.load(open(os.environ["ZWORD_FAKE"]))
    args = sys.argv[1:]
    store = args[args.index("--store") + 1]
    with open(os.path.join(os.environ["ZWORD_FAKE_LOG"]), "a") as log:
        log.write(json.dumps(args[:3]) + "\\n")
    cmd = args[0]
    if cmd == "define-function":
        starts = json.load(open(args[args.index("--from") + 1]))
        refused = [{"address": a, "reason": spec["refuse"][a]} for a in starts if a in spec.get("refuse", {})]
        print(json.dumps({"functions": [{"address": a} for a in starts if a not in spec.get("refuse", {})],
                          "refused": refused}))
    elif cmd == "decompile":
        a = args[2]
        f = spec["functions"].get(a)
        if f is None:
            print(json.dumps({"status": "complete", "address_match": "body", "binary_id": "b" * 64,
                              "function": {"address": spec["containing"]}, "lines": [{"text": "x"}],
                              "decompilation": {"artifact_id": "c"}}))
        else:
            print(json.dumps({"status": "complete", "address_match": "entry", "binary_id": "b" * 64,
                              "function": {"address": a}, "lines": f["lines"],
                              "decompilation": {"artifact_id": "art-" + a}}))
    elif cmd == "read-semantic-document":
        a = args[2]
        doc = json.dumps({"summary": spec["functions"][a]["summary"]}).encode()
        print(json.dumps({"data_base64": base64.b64encode(doc).decode(), "next_offset": None}))
    elif cmd == "read-decompilation":
        print(json.dumps({"library_types": spec["functions"][args[2]].get("types", {})}))
    elif cmd == "sweep-prepare":
        print(json.dumps({"sweep_id": "s", "binary_id": "b" * 64}))
    elif cmd == "functions":
        print(json.dumps({"functions": spec["candidates"], "next_offset": None}))
    else:
        print(json.dumps({"status": "error", "message": "unknown"}))
        sys.exit(1)
''')


def elf(machine):
    """An ELF header with this e_machine, little-endian; nothing else is read."""
    head = bytearray(64)
    head[:4] = b"\x7fELF"
    head[4], head[5] = 1, 1
    head[18:20] = machine.to_bytes(2, "little")
    return bytes(head)


def body(address):
    return [
        {"text": "uint64_t sub(uint64_t rdi) {", "source": None},
        {"text": "    if (rdi == 0) {", "source": {"address": address + 2}, "control_address": hex(address + 6)},
        {"text": "        f(rdi);", "source": {"address": hex(address + 8)},
         "call_sites": [{"address": hex(address + 12)}]},
        {"text": "    }", "source": None},
        {"text": "}", "source": None},
    ]


class ZwordAdapterTest(unittest.TestCase):
    def run_adapter(self, spec, machine, addresses=None, list_mode=False):
        d = tempfile.mkdtemp()
        fake = Path(d, "zword")
        fake.write_text(FAKE)
        fake.chmod(0o755)
        Path(d, "spec.json").write_text(json.dumps(spec))
        binary = Path(d, "bin")
        binary.write_bytes(elf(machine))
        out = Path(d, "out.jsonl")
        log = Path(d, "calls.jsonl")
        env = {**os.environ, "ZWORD_BIN": str(fake), "ZWORD_FAKE": str(Path(d, "spec.json")),
               "ZWORD_FAKE_LOG": str(log)}
        cmd = [sys.executable, str(RUN), "--binary", str(binary), "--elf-base", "0x0", "--out", str(out)]
        if list_mode:
            cmd.append("--list-functions")
        else:
            Path(d, "addr").write_text("".join(a + "\n" for a in addresses))
            cmd += ["--addresses", str(Path(d, "addr"))]
        p = subprocess.run(cmd, env=env, capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stderr)
        rows = [json.loads(l) for l in out.read_text().splitlines()]
        calls = [json.loads(l) for l in log.read_text().splitlines()]
        return rows, calls

    def test_an_odd_x86_start_is_asked_as_given(self):
        # gcc -Os places x86 functions at odd addresses; bit 0 is no Thumb bit there
        spec = {"functions": {"0x401001": {"lines": body(0x401001), "summary": {"params": []}}},
                "containing": "0x401000"}
        rows, calls = self.run_adapter(spec, 62, ["0x401001"])
        self.assertIsNone(rows[0]["error"])
        self.assertEqual([c[2] for c in calls if c[0] == "decompile"], ["0x401001"])

    def test_a_thumb_start_is_decompiled_without_its_bit_and_answered_as_requested(self):
        spec = {"functions": {"0x650": {"lines": body(0x650), "summary": {"params": []}}}, "containing": "0x0"}
        rows, calls = self.run_adapter(spec, 40, ["0x651"])
        self.assertEqual(rows[0]["address"], "0x651")
        self.assertIsNone(rows[0]["error"])
        self.assertEqual([c[2] for c in calls if c[0] == "decompile"], ["0x650"])

    def test_a_refused_start_has_zwords_reason_and_no_code(self):
        spec = {"functions": {}, "containing": "0x0", "refuse": {"0x401001": "inside the instruction at 0x401000"}}
        rows, calls = self.run_adapter(spec, 62, ["0x401001"])
        self.assertIsNone(rows[0]["code"])
        self.assertIn("inside the instruction at 0x401000", rows[0]["error"])
        self.assertFalse([c for c in calls if c[0] == "decompile"])

    def test_another_function_is_an_error_not_an_answer(self):
        spec = {"functions": {}, "containing": "0x401000"}
        rows, _ = self.run_adapter(spec, 62, ["0x401010"])
        self.assertIsNone(rows[0]["code"])
        self.assertIn("0x401000", rows[0]["error"])

    def test_lines_carry_zwords_own_addresses_only(self):
        spec = {"functions": {"0x401000": {"lines": body(0x401000), "summary": {"params": []}}},
                "containing": "0x0"}
        rows, _ = self.run_adapter(spec, 62, ["0x401000"])
        r = rows[0]
        self.assertEqual(r["code"], "\n".join(l["text"] for l in body(0x401000)) + "\n")
        self.assertEqual(r["line_mappings"], [
            {"line_number": 2, "addresses": [0x401002, 0x401006]},
            {"line_number": 3, "addresses": [0x401008, 0x40100c]},
        ])

    def test_parameters_take_the_summarys_order_and_only_stated_types(self):
        summary = {"returns": "value", "params": [
            {"name": "rdi", "place": {"register": 3}}, {"name": "rsi", "place": {"register": 2}},
            {"name": "stack_8", "place": {"stack": {"offset": 8}}}]}
        types = {"inferred": [{"name": "rdi", "kind": "parameter", "type": "uint32_t"}],
                 "returns": {"name": "", "kind": "return", "type": "char *"}}
        spec = {"functions": {"0x401000": {"lines": body(0x401000), "summary": summary, "types": types}},
                "containing": "0x0"}
        r = self.run_adapter(spec, 62, ["0x401000"])[0][0]
        self.assertEqual(r["variables"], [
            {"name": "rdi", "type": "uint32_t", "kind": "arg", "arg_index": 0},
            # untyped: zword's uintN_t is a width, not a type
            {"name": "rsi", "type": "", "kind": "arg", "arg_index": 1},
            {"name": "stack_8", "type": "", "kind": "arg", "arg_index": 2, "stack_offset": 8},
        ])
        self.assertEqual(r["return_type"], "char *")

    def test_mixed_register_classes_state_no_position(self):
        summary = {"returns": "nothing", "params": [
            {"name": "rdi", "place": {"register": 3}}, {"name": "xmm0", "place": {"register": 40}}]}
        spec = {"functions": {"0x401000": {"lines": body(0x401000), "summary": summary}}, "containing": "0x0"}
        r = self.run_adapter(spec, 62, ["0x401000"])[0][0]
        self.assertEqual([v["arg_index"] for v in r["variables"]], [None, None])
        self.assertEqual(r["return_type"], "void")

    def test_an_unstated_return_type_is_null(self):
        spec = {"functions": {"0x401000": {"lines": body(0x401000), "summary": {"returns": "value", "params": []}}},
                "containing": "0x0"}
        r = self.run_adapter(spec, 62, ["0x401000"])[0][0]
        self.assertIsNone(r["return_type"])

    def test_list_mode_leaves_out_plt_stubs_and_states_no_end(self):
        spec = {"candidates": [
            {"address": 4200, "evidence": [{"kind": "unwind_table"}]},
            {"address": 4100, "evidence": [{"kind": "elf_plt_stub"}, {"kind": "direct_call"}]},
            {"address": 4000, "evidence": [{"kind": "elf_symbol"}]}]}
        rows, calls = self.run_adapter(spec, 62, list_mode=True)
        self.assertEqual(rows, [{"start": "0xfa0", "end": None}, {"start": "0x1068", "end": None}])
        self.assertFalse([c for c in calls if c[0] == "define-function"])


if __name__ == "__main__":
    unittest.main()
