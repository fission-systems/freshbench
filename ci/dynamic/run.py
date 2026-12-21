#!/usr/bin/env python3
"""Run one dynamic-track workload in the sandbox (docs/rfc-dynamic-analysis.md 4.2-4.6).

    run.py --image IMG --binary B --arch ARCH --stops 0xV[@K],... --budget N --out DIR
           [--tool gdb|lldb | --count] [--input FILE ...] [--wall-timeout S] [-- ARGV...]

Three containers from the image built by ci/dynamic/build_image.sh:

A stop `0xV` stops at every activation of that address, `0xV@K` at activation K only
(RFC 4.4 picks the first and the middle one). A count run (--count) stops nowhere: the
record says how often each stop address ran, and `freshbench dynamic stops` chooses the
workload's stops from it.

* the program: qemu-user with FreshBench's shadow-stack plugin runs `B`, as an
  unprivileged user, with no network, no capabilities, no privilege gain, a read-only
  root, a small private /tmp (its working directory), PID and memory limits, its own
  read-only copy of `B` at /w and of each --input file at /w/in/, an empty pinned
  environment, stdin from /dev/null, a pinned CPU model and a pinned seed for
  AT_RANDOM and getrandom(2). With --tool it waits on a gdbstub on its own loopback.
* the debugger (--tool only): the driver adapters/<tool>/dyn, sharing only the
  program's loopback, with its own output directory the program cannot see.
* the reader: owns a FIFO on a private tmpfs volume shared with the program and streams
  what the plugin writes to its standard output, which this script saves as
  DIR/truth.rec. The plugin opens the FIFO before the guest starts and unlinks it, so
  the guest has no path to the record, and the plugin ends the run if a guest syscall
  names its descriptor.

Nothing the program can write is read back: DIR holds the reader's copy, the driver's
lines (DIR/tool/tool.jsonl) and run.json (what ran, and how each container ended). The
debugger runs as the invoking user so that it can write DIR/tool; it has no
capabilities either. A run
without --tool is the debugger-free reference run. A wall-clock timeout is only an
infrastructure guard; the guest instruction budget bounds the program.

Refuses to start while FRESHBENCH_SENTRY, FISSION_SENTRY or SENTRY_DSN is set.
"""
import argparse
import hashlib
import json
import os
import shutil
import struct
import subprocess
import sys
import time
import uuid

TELEMETRY = ("FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN")

# per architecture: qemu-user target, guest sysroot in the image (arch:all *-cross
# packages), CPU model. "max" is TCG's own model: its CPUID/ID registers depend on the
# pinned QEMU build only. AArch64 is pinned to an ARMv8.0 core without pointer
# authentication: Debian's libc signs return addresses when the CPU has PAuth, and
# QEMU's gdbstub reports the PAC masks as org.gnu.gdb.aarch64.pauth_v2, which is not
# how a Linux kernel or gdbserver reports them, so a debugger's unwind would measure
# the emulator's interface rather than the debugger.
ARCHES = {
    "x86_64": ("x86_64", "/usr/x86_64-linux-gnu", "max"),
    "i686": ("i386", "/usr/i686-linux-gnu", "max"),
    "aarch64": ("aarch64", "/usr/aarch64-linux-gnu", "cortex-a57"),
    "armv7": ("arm", "/usr/arm-linux-gnueabihf", "max"),
}
SEED = "1"      # AT_RANDOM
GUEST_ENV = ["LD_BIND_NOW=1"]  # no lazy binding: i386's resolver returns through `ret`
PORT = 1234
NOBODY = "65534:65534"

SANDBOX = ["--network", "none", "--cap-drop", "ALL", "--security-opt", "no-new-privileges"]
# what a container prints is kept to 1 MiB by Docker and read back in full by nothing
LOGS = ["--log-driver", "json-file", "--log-opt", "max-size=1m", "--log-opt", "max-file=1"]
LOG_TAIL = 4000


def refuse_telemetry(environ=os.environ):
    on = [k for k in TELEMETRY if environ.get(k)]
    if on:
        raise SystemExit(f"run.py executes a dynamic workload and runs with telemetry off, "
                         f"but {', '.join(on)} {'is' if len(on) == 1 else 'are'} set")


def elf_interp(path):
    """PT_INTERP of an ELF file, or None (static)."""
    with open(path, "rb") as f:
        data = f.read()
    if data[:4] != b"\x7fELF" or data[5] != 1:
        raise SystemExit(f"{path}: not a little-endian ELF file")
    is64 = data[4] == 2
    if is64:
        phoff, = struct.unpack_from("<Q", data, 32)
        phentsize, phnum = struct.unpack_from("<HH", data, 54)
    else:
        phoff, = struct.unpack_from("<I", data, 28)
        phentsize, phnum = struct.unpack_from("<HH", data, 42)
    for i in range(phnum):
        o = phoff + i * phentsize
        ptype, = struct.unpack_from("<I", data, o)
        if ptype == 3:
            off, size = (struct.unpack_from("<QQ", data, o + 8)[0], struct.unpack_from("<Q", data, o + 32)[0]) \
                if is64 else (struct.unpack_from("<I", data, o + 4)[0], struct.unpack_from("<I", data, o + 16)[0])
            return data[off:off + size].split(b"\0")[0].decode()
    return None


def qemu_command(a, sysroot, qtarget, cpu, name, interp):
    plugin = ["/opt/qemu/shadow.so", "out=/p/truth", "unlink=on", f"exe=/w/{name}"]
    if interp:
        plugin.append(f"interp={sysroot}{interp}")
    plugin += [f"stop={s}" for s in a.stops.split(",") if s]
    if getattr(a, "count", False):
        plugin.append("count=on")
    plugin.append(f"budget={a.budget}")
    plugin.append("getrandom=seeded")  # the image's QEMU answers getrandom from -seed
    cmd = ["env", "-i", *GUEST_ENV, f"/opt/qemu/bin/qemu-{qtarget}", "-one-insn-per-tb",
           "-cpu", cpu, "-seed", SEED, "-L", sysroot]
    if a.tool:
        cmd += ["-g", str(PORT)]
    return cmd + ["-plugin", ",".join(plugin), f"/w/{name}", *a.argv]


def stage(binary, inputs, dest):
    """Copy the program and its inputs into `dest`, which the program's container mounts
    read-only at /w: files from the corpus store carry no mode, and the program never
    sees the caller's files. Returns each input's sha256 by name."""
    names = [os.path.basename(p) for p in inputs]
    if len(set(names)) != len(names):
        raise SystemExit("two inputs have the same name")
    os.makedirs(os.path.join(dest, "in"))
    prog = os.path.join(dest, os.path.basename(binary))
    shutil.copyfile(binary, prog)
    os.chmod(prog, 0o555)
    sums = {}
    for p, n in zip(inputs, names):
        shutil.copyfile(p, os.path.join(dest, "in", n))
        os.chmod(os.path.join(dest, "in", n), 0o444)
        with open(p, "rb") as f:
            sums[n] = hashlib.sha256(f.read()).hexdigest()
    os.chmod(os.path.join(dest, "in"), 0o555)
    # the program runs as nobody: /w must be traversable whatever the caller's umask
    os.chmod(dest, 0o555)
    return sums


def unstage(dest):
    if os.path.isdir(dest):
        for root, dirs, _ in os.walk(dest):
            os.chmod(root, 0o755)
        shutil.rmtree(dest)


def docker(*args, check=True, capture=True, timeout=None):
    r = subprocess.run(["docker", *args], stdout=subprocess.PIPE if capture else None,
                       stderr=subprocess.STDOUT if capture else None, text=True, timeout=timeout)
    if check and r.returncode != 0:
        raise RuntimeError(f"docker {args[0]}: {(r.stdout or '')[-500:]}")
    return r


def logs(name):
    """The end of a container's output; Docker keeps at most 1 MiB of it (LOGS)."""
    return docker("logs", "--tail", "100", name, check=False).stdout[-LOG_TAIL:]


def wait(name, timeout):
    try:
        r = docker("wait", name, timeout=timeout)
        return int(r.stdout.strip().splitlines()[-1])
    except subprocess.TimeoutExpired:
        docker("kill", name, check=False)
        return None


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--image", required=True)
    ap.add_argument("--binary", required=True)
    ap.add_argument("--arch", required=True, choices=sorted(ARCHES))
    ap.add_argument("--stops", required=True)
    ap.add_argument("--budget", type=int, required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--tool", choices=["gdb", "lldb"])
    ap.add_argument("--count", action="store_true",
                    help="a count run: no stop, each stop address's activations")
    ap.add_argument("--input", action="append", default=[],
                    help="a file the program reads, at /w/in/NAME (repeatable)")
    ap.add_argument("--wall-timeout", type=int, default=600)
    ap.add_argument("argv", nargs="*")
    a = ap.parse_args(argv)
    refuse_telemetry()
    if a.budget <= 0:
        raise SystemExit("--budget must be positive")
    if a.count and a.tool:
        raise SystemExit("--count is a debugger-free run; it takes no --tool")
    qtarget, sysroot, cpu = ARCHES[a.arch]
    binary = os.path.abspath(a.binary)
    name = os.path.basename(binary)
    interp = elf_interp(binary)
    out = os.path.abspath(a.out)
    os.makedirs(out, exist_ok=True)
    staged = os.path.join(out, "stage")
    unstage(staged)
    inputs = stage(binary, a.input, staged)
    tool_out = os.path.join(out, "tool")
    if a.tool:
        os.makedirs(tool_out, exist_ok=True)
    repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    rid = "fbdyn-" + uuid.uuid4().hex[:12]
    vol, reader, prog, dbg = rid, rid + "-r", rid + "-p", rid + "-t"
    run = {"image": docker("image", "inspect", "-f", "{{.Id}}", a.image).stdout.strip(),
           "manifest": docker("run", "--rm", *SANDBOX, a.image, "cat", "/opt/qemu/manifest.txt").stdout,
           "binary": name, "binary_sha256": hashlib.sha256(open(binary, "rb").read()).hexdigest(),
           "arch": a.arch, "stops": a.stops, "budget": a.budget, "argv": a.argv, "tool": a.tool,
           "count": a.count, "inputs": inputs,
           "cpu": cpu, "seed": SEED, "guest_env": GUEST_ENV}
    t0 = time.monotonic()
    reading = record = None
    try:
        # a tmpfs owned by the unprivileged user: nobody needs CAP_CHOWN or DAC_OVERRIDE
        docker("volume", "create", "--driver", "local", "--opt", "type=tmpfs", "--opt", "device=tmpfs",
               "--opt", "o=size=1m,uid=65534,gid=65534,mode=0700", vol)
        record = open(os.path.join(out, "truth.rec"), "wb")
        reading = subprocess.Popen(
            ["docker", "run", "--name", reader, "-a", "stdout", *SANDBOX, "--read-only",
             "--user", NOBODY, "-v", f"{vol}:/p", a.image, "sh", "-c",
             "mkfifo -m 600 /p/truth && exec cat /p/truth"],
            stdout=record, stderr=subprocess.DEVNULL)
        for _ in range(100):
            if docker("exec", reader, "test", "-p", "/p/truth", check=False).returncode == 0:
                break
            time.sleep(0.1)
        else:
            raise RuntimeError("the reader made no FIFO")
        docker("run", "-d", "--name", prog, *SANDBOX, *LOGS, "--pids-limit", "64", "--memory", "2g",
               "--memory-swap", "2g", "--read-only", "--tmpfs", "/tmp:rw,size=64m,mode=1777",
               "--user", NOBODY, "-w", "/tmp", "-v", f"{vol}:/p", "-v", f"{staged}:/w:ro",
               a.image, *qemu_command(a, sysroot, qtarget, cpu, name, interp))
        if a.tool:
            docker("run", "-d", "--name", dbg, *LOGS, "--network", f"container:{prog}",
                   "--cap-drop", "ALL",
                   "--security-opt", "no-new-privileges", "--pids-limit", "256", "--memory", "4g",
                   "--read-only", "--tmpfs", "/tmp:rw,size=256m,mode=1777",
                   "--user", f"{os.getuid()}:{os.getgid()}",
                   "-e", "HOME=/tmp", "-v", f"{staged}:/w:ro",
                   "-v", f"{repo}/adapters:/fb/adapters:ro", "-v", f"{tool_out}:/o",
                   a.image, "python3", f"/fb/adapters/{a.tool}/dyn", "--port", str(PORT),
                   "--binary", f"/w/{name}", "--sysroot", sysroot, "--stops", a.stops,
                   "--out", "/o/tool.jsonl")
            run["tool_exit"] = wait(dbg, a.wall_timeout)
            run["tool_log"] = logs(dbg)
        left = max(1, a.wall_timeout - int(time.monotonic() - t0))
        run["program_exit"] = wait(prog, left)
        run["program_log"] = logs(prog)
        try:
            run["reader_exit"] = reading.wait(timeout=60)
        except subprocess.TimeoutExpired:
            docker("kill", reader, check=False)
            run["reader_exit"] = None
        run["timed_out"] = run["program_exit"] is None or bool(a.tool and run["tool_exit"] is None)
    finally:
        if reading is not None and reading.poll() is None:
            docker("kill", reader, check=False)
            reading.wait()
        if record is not None:
            record.close()
        for c in (dbg, prog, reader):
            docker("rm", "-f", c, check=False)
        docker("volume", "rm", "-f", vol, check=False)
        unstage(staged)
    with open(os.path.join(out, "run.json"), "w") as f:
        json.dump(run, f, indent=1, sort_keys=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
