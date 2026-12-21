"""The dynamic track's instrument (docs/rfc-dynamic-analysis.md 4.2-4.6), without
running it: the sandbox runner refuses telemetry and builds the pinned, sandboxed
command lines; the emulator plugin stays read-only; every image input is pinned; the
drivers read an ELF file's entry point as the debugger loads it.

Running the instrument needs Docker and the image (ci/dynamic/build_image.sh); the
records it writes are scored by `freshbench dynamic b1`, which
crates/freshbench/tests/dynamic_run.rs tests.

Run from the repository root: python -m unittest ci.test_dynamic
"""
import importlib.util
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


if __name__ == "__main__":
    unittest.main()
