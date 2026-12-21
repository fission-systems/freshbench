"""The dynamic track's instrument (docs/rfc-dynamic-analysis.md 4.2-4.6), without
running it: the sandbox runner refuses telemetry and builds the pinned, sandboxed
command lines; the emulator plugin stays read-only; every image input is pinned; the
drivers read an ELF file's entry point as the debugger loads it.

Running the instrument needs Docker and the image (ci/dynamic/build_image.sh); the
records it writes are scored by `freshbench dynamic b1`, which
crates/freshbench/tests/dynamic_run.rs tests.

Run from the repository root: python -m unittest ci.test_dynamic
"""
import gzip
import hashlib
import importlib.util
import json
import os
import re
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

ROOT = Path(__file__).resolve().parent.parent
DYN = ROOT / "ci" / "dynamic"


def load(name, path):
    spec = importlib.util.spec_from_loader(name, importlib.machinery.SourceFileLoader(name, str(path)))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


run = load("fb_dynamic_run", DYN / "run.py")
qualify = load("fb_dynamic_qualify", DYN / "qualify.py")
sys.path.insert(0, str(ROOT / "adapters" / "common"))
dyn_driver = load("dyn_driver", ROOT / "adapters" / "common" / "dyn_driver.py")


def elf(machine, entry, is64=True, interp=None):
    """A minimal little-endian ELF header plus one PT_INTERP program header."""
    if is64:
        ehdr = bytearray(64)
        ehdr[:4] = b"\x7fELF"
        ehdr[4], ehdr[5] = 2, 1
        struct.pack_into("<HHIQQQIHHHHHH", ehdr, 16, 2, machine, 1, entry, 64, 0, 0, 64, 56,
                         1 if interp else 0, 0, 0, 0)
        if not interp:
            return bytes(ehdr)
        off = 64 + 56
        ph = struct.pack("<IIQQQQQQ", 3, 4, off, 0, 0, len(interp) + 1, len(interp) + 1, 1)
        return bytes(ehdr) + ph + interp.encode() + b"\0"
    ehdr = bytearray(52)
    ehdr[:4] = b"\x7fELF"
    ehdr[4], ehdr[5] = 1, 1
    struct.pack_into("<HHIIIIIHHHHHH", ehdr, 16, 2, machine, 1, entry, 52, 0, 0, 52, 32,
                     1 if interp else 0, 0, 0, 0)
    if not interp:
        return bytes(ehdr)
    off = 52 + 32
    ph = struct.pack("<IIIIIIII", 3, off, 0, 0, len(interp) + 1, len(interp) + 1, 4, 1)
    return bytes(ehdr) + ph + interp.encode() + b"\0"


def write(data):
    f = tempfile.NamedTemporaryFile(delete=False)
    f.write(data)
    f.close()
    return f.name


class Runner(unittest.TestCase):
    def test_refuses_to_run_with_telemetry_on(self):
        for var in ("FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN"):
            with self.assertRaises(SystemExit) as e:
                run.refuse_telemetry({var: "1"})
            self.assertIn(var, str(e.exception))
        run.refuse_telemetry({"FRESHBENCH_SENTRY": ""})  # set but empty is off

    def test_container_output_is_bounded(self):
        self.assertIn("max-size=1m", run.LOGS)
        src = (DYN / "run.py").read_text()
        self.assertEqual(src.count("*LOGS"), 2)
        self.assertNotRegex(src, r'docker\("logs", (prog|dbg)')

    def test_the_program_container_is_sandboxed(self):
        for flag in ("--network", "none", "--cap-drop", "ALL", "--security-opt", "no-new-privileges"):
            self.assertIn(flag, run.SANDBOX)
        src = (DYN / "run.py").read_text()
        for flag in ('"--read-only"', '"--pids-limit"', '"--memory"', 'NOBODY', ':ro"'):
            self.assertIn(flag, src)

    def test_the_emulator_command_is_pinned(self):
        a = SimpleNamespace(stops="0x401250,0x401240", budget=1000, tool="gdb", argv=["4"])
        cmd = run.qemu_command(a, "/usr/x86_64-linux-gnu", "x86_64", "max", "prog",
                               "/lib64/ld-linux-x86-64.so.2")
        self.assertEqual(cmd[:2], ["env", "-i"])
        self.assertIn("LD_BIND_NOW=1", cmd)
        self.assertIn("-one-insn-per-tb", cmd)
        self.assertEqual(cmd[cmd.index("-cpu") + 1], "max")
        self.assertEqual(cmd[cmd.index("-seed") + 1], run.SEED)
        self.assertEqual(cmd[cmd.index("-g") + 1], str(run.PORT))
        plugin = cmd[cmd.index("-plugin") + 1].split(",")
        self.assertEqual(plugin[0], "/opt/qemu/shadow.so")
        for arg in ("out=/p/truth", "unlink=on", "exe=/w/prog", "stop=0x401250", "stop=0x401240",
                    "budget=1000", "getrandom=seeded",
                    "interp=/usr/x86_64-linux-gnu/lib64/ld-linux-x86-64.so.2"):
            self.assertIn(arg, plugin)
        self.assertEqual(cmd[-2:], ["/w/prog", "4"])
        # the reference run has no gdbstub
        a.tool = None
        self.assertNotIn("-g", run.qemu_command(a, "/s", "x86_64", "max", "prog", None))

    def test_stops_name_activations_and_a_count_run_stops_nowhere(self):
        a = SimpleNamespace(stops="0x401250@1,0x401250@3,0x401240", budget=1000, tool=None,
                            argv=[], count=True)
        plugin = run.qemu_command(a, "/s", "x86_64", "max", "prog", None)
        plugin = plugin[plugin.index("-plugin") + 1].split(",")
        for arg in ("stop=0x401250@1", "stop=0x401250@3", "stop=0x401240", "count=on"):
            self.assertIn(arg, plugin)
        a.count = False
        plugin = run.qemu_command(a, "/s", "x86_64", "max", "prog", None)
        self.assertNotIn("count=on", plugin[plugin.index("-plugin") + 1].split(","))

    def test_a_count_run_has_no_debugger(self):
        with self.assertRaises(SystemExit) as e:
            run.main(["--image", "i", "--binary", "b", "--arch", "x86_64", "--stops", "0x1",
                      "--budget", "1", "--out", "o", "--tool", "gdb", "--count"])
        self.assertIn("--count", str(e.exception))

    def test_the_program_sees_a_read_only_copy_of_its_files(self):
        # files from the corpus store carry no mode; the program gets its own copy,
        # executable and read-only, and its inputs read-only under in/
        d = Path(tempfile.mkdtemp())
        (d / "prog").write_bytes(b"\x7fELF")
        (d / "a.wav").write_bytes(b"RIFF")
        stage = d / "stage"
        sums = run.stage(str(d / "prog"), [str(d / "a.wav")], str(stage))
        self.assertEqual((stage / "prog").stat().st_mode & 0o777, 0o555)
        self.assertEqual((stage / "in" / "a.wav").stat().st_mode & 0o777, 0o444)
        self.assertEqual(sums, {"a.wav": hashlib.sha256(b"RIFF").hexdigest()})
        with self.assertRaises(SystemExit):
            run.stage(str(d / "prog"), [str(d / "a.wav"), str(d / "a.wav")], str(d / "stage2"))

    def test_the_staged_directory_is_readable_under_a_private_umask(self):
        # the program runs as nobody: /w itself must be traversable whatever the caller's umask
        d = Path(tempfile.mkdtemp())
        (d / "prog").write_bytes(b"\x7fELF")
        old = os.umask(0o077)
        try:
            run.stage(str(d / "prog"), [], str(d / "stage"))
        finally:
            os.umask(old)
        self.assertEqual((d / "stage").stat().st_mode & 0o777, 0o555)

    def test_aarch64_runs_on_a_core_without_pointer_authentication(self):
        self.assertEqual(run.ARCHES["aarch64"][2], "cortex-a57")

    def test_elf_interp(self):
        p = write(elf(62, 0x401000, True, "/lib64/ld-linux-x86-64.so.2"))
        self.assertEqual(run.elf_interp(p), "/lib64/ld-linux-x86-64.so.2")
        p = write(elf(3, 0x8049000, False, "/lib/ld-linux.so.2"))
        self.assertEqual(run.elf_interp(p), "/lib/ld-linux.so.2")
        self.assertIsNone(run.elf_interp(write(elf(62, 0x401000))))
        with self.assertRaises(SystemExit):
            run.elf_interp(write(b"MZ" + bytes(62)))


class Plugin(unittest.TestCase):
    src = (DYN / "plugin" / "shadow.c").read_text()

    def test_the_plugin_never_writes_the_guest(self):
        # RFC 4.3: read-only by contract; QEMU's API could write registers, memory
        # and the PC and filter syscalls
        for api in ("qemu_plugin_write_register", "qemu_plugin_write_memory",
                    "qemu_plugin_set_pc", "syscall_filter", "qemu_plugin_reset"):
            self.assertNotIn(api, self.src)

    def test_the_record_format_is_versioned(self):
        self.assertTrue('"V freshbench-shadow 1\\nA %s\\n"' in self.src)

    def test_getrandom_is_pinned_only_when_the_emulator_seeds_it(self):
        self.assertRegex(self.src, r"SYS_IS\(num, getrandom\) && !getrandom_seeded")

    def test_every_descriptor_argument_that_can_write_is_guarded(self):
        # the destination of tee is its 2nd argument, of splice and
        # copy_file_range the 3rd; io_uring names no descriptor at all
        self.assertRegex(self.src, r"SYS_IS\(num, tee\)\) &&\s*\(int64_t\)a2 == out_fd")
        self.assertRegex(self.src, r"SYS_IS\(num, copy_file_range\)\) && \(int64_t\)a3 == out_fd")
        self.assertIn('end_run("G", "io_uring", d)', self.src)
        self.assertIn('end_run("G", "guest_opened_record", d)', self.src)

    def test_host_dependent_files_are_unpinned_sources(self):
        for path in ('"/proc/"', '"/sys/"', '"/dev/"', '"/dev/null"', '"/dev/zero"', '"/dev/full"'):
            self.assertIn(path, self.src)
        self.assertIn("host_dependent(pend_path) || host_dependent_fd((int)ret)", self.src)

    def test_a_stop_can_name_one_activation_and_a_count_run_counts(self):
        self.assertIn('fprintf(out, "H %" PRIx64 " %u\\n", va[i], s->hits);', self.src)
        self.assertIn('if (*end == \'@\') {', self.src)
        self.assertIn('!strcmp(a, "count=on")', self.src)
        # a count run writes no stop
        self.assertIn("if (s && !count_mode &&", self.src)

    def test_unpinned_instructions_count_in_every_module(self):
        self.assertIn("if (in->kind & K_UNPINNED) {", self.src)
        self.assertNotIn("K_UNPINNED) && exe_start", self.src)


class Image(unittest.TestCase):
    def test_every_input_is_pinned(self):
        pins = dict(re.findall(r"^(DYN_[A-Z0-9_]+)=(.*)$", (ROOT / "ci" / "pins.env").read_text(), re.M))
        self.assertRegex(pins["DYN_BASE_IMAGE"], r"@sha256:[0-9a-f]{64}$")
        self.assertRegex(pins["DYN_SNAPSHOT"], r"^\d{8}T\d{6}Z$")
        self.assertRegex(pins["DYN_QEMU_SHA256"], r"^[0-9a-f]{64}$")
        self.assertIn(pins["DYN_QEMU_VERSION"], pins["DYN_QEMU_URL"])
        for k in ("DYN_GDB_VERSION", "DYN_LLDB_VERSION", "DYN_CAPSTONE_VERSION",
                  "DYN_GLIBC_CROSS_VERSION", "DYN_GCC_CROSS_VERSION"):
            self.assertTrue(pins[k] and pins[k] not in ("latest", "*"), k)
        docker = (DYN / "Dockerfile").read_text()
        self.assertIn('sha256sum -c', docker)
        self.assertIn('grep -qx "$DYN_QEMU_VERSION" /qemu/VERSION', docker)
        # every apt package of the runtime stage is held to a pinned version
        for pkg in ("gdb-multiarch", "lldb-23", "python3-lldb-23", "libcapstone5",
                    "libc6-amd64-cross", "libc6-i386-cross", "libc6-arm64-cross", "libc6-armhf-cross"):
            self.assertRegex(docker, r'"%s=\$\{DYN_[A-Z_]+\}"' % re.escape(pkg))

    def test_every_qemu_patch_is_applied_and_explains_itself(self):
        patches = sorted((DYN / "qemu").glob("*.patch"))
        self.assertTrue(patches)
        for p in patches:
            text = p.read_text()
            self.assertTrue(text.startswith("FreshBench:"), p.name)
            self.assertIn("--- a/", text)
        self.assertIn("patch -p1 --forward", (DYN / "Dockerfile").read_text())


class Driver(unittest.TestCase):
    def test_entry_point_drops_the_thumb_bit_on_arm_only(self):
        self.assertEqual(dyn_driver.elf_entry(write(elf(40, 0x10441, False))), 0x10440)
        self.assertEqual(dyn_driver.elf_entry(write(elf(3, 0x8049001, False))), 0x8049001)
        self.assertEqual(dyn_driver.elf_entry(write(elf(183, 0x400601))), 0x400601)

    def test_stops_parse_into_activations_per_address(self):
        self.assertEqual(dyn_driver.parse_stops("0x401250@3,0x401250@1,0x401240"),
                         {0x401250: [1, 3], 0x401240: None})
        # every activation wins over a chosen one
        self.assertEqual(dyn_driver.parse_stops("0x10@2,0x10"), {0x10: None})
        for bad in ("0x10@0", "0x10@x", "401250"):
            with self.assertRaises(ValueError):
                dyn_driver.parse_stops(bad)

    def test_the_next_ignore_count_reaches_the_next_chosen_activation(self):
        self.assertEqual(dyn_driver.next_ignore([1, 3], 1), 1)
        self.assertIsNone(dyn_driver.next_ignore([1, 3], 3))
        self.assertEqual(dyn_driver.next_ignore(None, 7), 0)

    def test_writer_reports_the_debuggers_hit_count(self):
        p = write(b"")
        w = dyn_driver.Writer(p)
        w.stop(0x401250, [0x401250], hit=3)
        w.end("exited")
        self.assertEqual(Path(p).read_text().splitlines()[0],
                         '{"pc": "0x401250", "hit": 3, "frames": ["0x401250"]}')

    def test_the_drivers_skip_activations_with_the_debuggers_ignore_count(self):
        self.assertIn("ignore_count", (ROOT / "adapters" / "gdb" / "dyn").read_text())
        self.assertIn("SetIgnoreCount", (ROOT / "adapters" / "lldb" / "dyn").read_text())

    def test_writer_lines(self):
        p = write(b"")
        w = dyn_driver.Writer(p)
        w.stop(0x401250, [0x401250, 0x4012a0])
        w.end("error", "x" * 600)
        lines = Path(p).read_text().splitlines()
        self.assertEqual(lines[0], '{"pc": "0x401250", "frames": ["0x401250", "0x4012a0"]}')
        self.assertTrue(lines[1].startswith('{"end": "error", "detail": "xxx'))
        self.assertLessEqual(len(lines[1]), 540)

    def test_the_drivers_report_a_stop_that_is_no_stop(self):
        for tool in ("gdb", "lldb"):
            src = (ROOT / "adapters" / tool / "dyn").read_text()
            self.assertIn("which is no stop", src, tool)
            self.assertIn("-nx" if tool == "gdb" else "--no-lldbinit", src, tool)


def et_dyn(data):
    b = bytearray(data)
    struct.pack_into("<H", b, 16, 3)
    return bytes(b)


class Qualify(unittest.TestCase):
    rule = {"arches": ["x86_64", "aarch64"], "compilers": ["gcc", "clang"], "configs": ["O0", "O2"]}

    def entry(self, kind, build, name, sha, arch="x86_64", compiler="gcc", config="O0"):
        top = "binaries" if kind == "binary" else "stripped"
        return {"path": f"{top}/{build}/proj/{name}", "kind": kind, "sha256": sha, "arch": arch,
                "compiler": compiler, "config": config, "project": "proj"}

    def test_candidates_are_stripped_binaries_with_twins_in_the_pinned_order(self):
        m = [self.entry("stripped", "gcc-O0", "a", "1" * 64), self.entry("binary", "gcc-O0", "a", "2" * 64),
             self.entry("stripped", "gcc-O0", "b", "3" * 64), self.entry("binary", "gcc-O0", "b", "4" * 64),
             # another arch, another compiler, a config outside the rule
             self.entry("stripped", "aarch64-gcc-O0", "a", "5" * 64, arch="aarch64"),
             self.entry("stripped", "clang-O0", "a", "6" * 64, compiler="clang"),
             self.entry("stripped", "gcc-O1", "a", "7" * 64, config="O1"),
             {"path": "source/x", "kind": "source", "sha256": "8" * 64}]
        c = qualify.candidates(self.rule, m, "x86_64", "gcc")
        self.assertEqual(sorted(x["stripped"] for x in c), ["stripped/gcc-O0/proj/a", "stripped/gcc-O0/proj/b"])
        key = lambda sha: hashlib.sha256(("freshbench-d1/" + sha).encode()).hexdigest()  # noqa: E731
        self.assertEqual([x["sha256"] for x in c], sorted(["1" * 64, "3" * 64], key=key))
        a = next(x for x in c if x["stripped"].endswith("/a"))
        self.assertEqual((a["twin"], a["twin_sha256"]), ("binaries/gcc-O0/proj/a", "2" * 64))
        self.assertEqual(a["key"], key("1" * 64)[:16])
        # a stripped binary without its twin has no static truth: refused, not skipped
        with self.assertRaises(SystemExit):
            qualify.candidates(self.rule, m[:1], "x86_64", "gcc")

    def test_a_program_is_an_executable_or_has_an_interpreter(self):
        self.assertTrue(qualify.is_program(write(elf(62, 0x401000))))
        self.assertTrue(qualify.is_program(write(et_dyn(elf(62, 0x1040, True, "/lib64/ld-linux-x86-64.so.2")))))
        # a shared library runs only under a driver (RFC 4.1), not in this rule
        self.assertFalse(qualify.is_program(write(et_dyn(elf(62, 0x1040)))))

    def test_a_host_verdict_names_the_first_gate_a_run_failed(self):
        ok = {"timed_out": False, "program_exit": 0}
        rec = "V freshbench-shadow 1\nA x86_64\nI 7f\nX p 0 1\nE 10 0\n"
        self.assertEqual(qualify.host_verdict(ok, rec), "measured")
        self.assertEqual(qualify.host_verdict(dict(ok, timed_out=True), rec), "timed_out")
        self.assertEqual(qualify.host_verdict(ok, rec.replace("E 10 0\n", "")), "incomplete_record")
        self.assertEqual(qualify.host_verdict(ok, rec.replace("X p", "G guest_used_record_fd 3\nX p")),
                         "untrusted:guest_used_record_fd")
        self.assertEqual(qualify.host_verdict(ok, rec.replace("X p", "N threads 56\nX p")),
                         "not_measured:threads")
        self.assertEqual(qualify.host_verdict(dict(ok, program_exit=255), rec), "exit:255")
        self.assertEqual(qualify.host_verdict(dict(ok, program_exit=None), rec), "timed_out")

    def test_every_candidate_gets_a_verdict_even_without_a_result(self):
        hosts = ["h1", "h2"]
        cands = [{"key": "a", "stripped": "stripped/gcc-O0/p/a"}, {"key": "b", "stripped": "stripped/gcc-O0/p/b"}]
        row = {"verdict": "measured", "stops": ["0x10@1"], "count": "c", "reference": "r", "icount": 5}
        out = qualify.decide_rows(hosts, cands, {"a": {"h1": row, "h2": row}}, lambda x, y: None)
        self.assertEqual([(r["key"], r["verdict"]) for r in out],
                         [("a", "qualified"), ("b", "infrastructure:no_result_from_h1")])
        self.assertEqual(out[1]["hosts"], {})
        # a result for a key the rule does not have is refused
        with self.assertRaises(SystemExit):
            qualify.decide_rows(hosts, cands[:1], {"a": {"h1": row}, "z": {"h1": row}}, lambda x, y: None)

    def test_a_run_where_no_shard_left_a_result_still_gives_every_verdict(self):
        d = Path(tempfile.mkdtemp())
        m = [self.entry("stripped", "gcc-O0", "a", "1" * 64), self.entry("binary", "gcc-O0", "a", "2" * 64)]
        with gzip.open(d / "m.jsonl.gz", "wt") as f:
            f.write("".join(json.dumps(e) + "\n" for e in m))
        rule = d / "rule.json"
        rule.write_text(json.dumps(dict(self.rule, hosts=["h1", "h2"], argv=[], inputs=[], budget=1, n=1,
                                        source={"manifest": str(d / "m.jsonl.gz")})))
        qualify.main(["decide", "--rule", str(rule), "--freshbench", "fb", "--out", str(d / "o")])
        rows = [json.loads(x) for x in (d / "o" / "qualification.jsonl").read_text().splitlines()]
        self.assertEqual([r["verdict"] for r in rows], ["infrastructure:no_result_from_h1"])
        self.assertEqual((d / "o" / "workloads.jsonl").read_text(), "")

    def test_a_trial_run_is_never_decided(self):
        d = Path(tempfile.mkdtemp())
        (d / "host.jsonl").write_text(json.dumps({"key": "k", "host": "h", "verdict": "measured",
                                                  "partial": True}) + "\n")
        rule = d / "rule.json"
        rule.write_text(json.dumps({"hosts": ["h"], "argv": [], "inputs": [], "budget": 1, "n": 1}))
        with self.assertRaises(SystemExit) as e:
            qualify.main(["decide", "--rule", str(rule), "--freshbench", "fb", "--out", str(d / "o"), str(d)])
        self.assertIn("trial", str(e.exception))

    def test_a_workload_qualifies_only_when_both_hosts_agree(self):
        hosts = ["ubuntu-24.04", "ubuntu-24.04-arm"]
        row = {"verdict": "measured", "stops": ["0x10@1"], "count": "a.rec", "reference": "b.rec"}
        same = lambda x, y: None  # noqa: E731
        self.assertEqual(qualify.decide_one(hosts, {h: row for h in hosts}, same), "qualified")
        self.assertEqual(qualify.decide_one(hosts, {hosts[0]: row}, same),
                         "infrastructure:no_result_from_ubuntu-24.04-arm")
        bad = dict(row, verdict="exit:1")
        self.assertEqual(qualify.decide_one(hosts, {hosts[0]: bad, hosts[1]: bad}, same),
                         "ubuntu-24.04:exit:1")
        other = dict(row, stops=["0x10@2"])
        self.assertEqual(qualify.decide_one(hosts, {hosts[0]: row, hosts[1]: other}, same),
                         "hosts_disagree:stops")
        differ = lambda x, y: "guest instructions: 1 and 2"  # noqa: E731
        self.assertEqual(qualify.decide_one(hosts, {h: row for h in hosts}, differ),
                         "hosts_disagree:count:guest instructions: 1 and 2")


if __name__ == "__main__":
    unittest.main()
