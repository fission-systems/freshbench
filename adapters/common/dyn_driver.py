"""The dynamic track's driver contract (docs/rfc-dynamic-analysis.md 4.5), shared by
adapters/gdb/dyn and adapters/lldb/dyn.

A driver is started by ci/dynamic/run.py in its own container, which shares only the
loopback of the program's container:

    dyn --port P --binary B --sysroot S --stops 0xV[@K],0xV[@K],... --out FILE

`B` is the stripped file being executed; each stop is a virtual address of `B`'s ELF
file, `0xV` for every activation of it and `0xV@K` for activation K only. The driver
attaches the debugger to qemu-user's gdbstub on 127.0.0.1:P, asks the debugger where it
loaded `B`, sets a breakpoint at every stop address, lets the debugger skip the
activations that are no stop (its own ignore count), continues, and at every stop writes
one JSON line: `{"pc": "0x..", "hit": N, "frames": ["0x..", ...]}`, the debugger's
own count of the breakpoint's activations and the PC of each frame it reports,
innermost first. It ends with `{"end": "exited"}` when the
program exited, or `{"end": "error", "detail": "..."}` (the debugger failed, or the
program stopped somewhere that is no stop). It adds no analysis: which frame follows which is
the debugger's answer, and FreshBench normalises and scores the lines.
"""
import argparse
import json
import struct

# frames asked of a debugger at one stop; a deeper backtrace is cut here and compared
# as cut (the truth's cut lies far inside it for every workload the gate admits)
MAX_FRAMES = 256


def args():
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--binary", required=True)
    ap.add_argument("--sysroot", required=True)
    ap.add_argument("--stops", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    a.stop_text = a.stops
    a.stops = parse_stops(a.stops)
    return a


def parse_stops(text):
    """`0xV[@K],...` as {address: sorted activations, or None for every activation}."""
    plan = {}
    for s in text.split(","):
        if not s:
            continue
        addr, _, k = s.partition("@")
        if not addr.startswith("0x"):
            raise ValueError("a stop is a 0x address: %r" % s)
        v = int(addr, 16)
        if not k:
            plan[v] = None
            continue
        if not k.isdigit() or int(k) < 1:
            raise ValueError("an activation is a positive number: %r" % s)
        if v in plan and plan[v] is None:
            continue
        plan[v] = sorted(set((plan.get(v) or []) + [int(k)]))
    return plan


def next_ignore(wanted, hit):
    """After activation `hit`, how many activations the debugger skips before the next
    stop, or None when the address has no stop left (wanted None: every activation)."""
    if wanted is None:
        return 0
    later = [k for k in wanted if k > hit]
    return later[0] - hit - 1 if later else None


EM_ARM = 40


def elf_entry(path):
    """The entry point recorded in an ELF file's header (a virtual address of the file).
    On ARM bit 0 only says the entry is Thumb code; it is not part of the address."""
    with open(path, "rb") as f:
        h = f.read(32)
    if h[:4] != b"\x7fELF" or h[5] != 1:
        raise ValueError("not a little-endian ELF file")
    entry = struct.unpack_from("<Q" if h[4] == 2 else "<I", h, 24)[0]
    if struct.unpack_from("<H", h, 18)[0] == EM_ARM:
        entry &= ~1
    return entry


class Writer:
    def __init__(self, path):
        self.f = open(path, "w")

    def stop(self, pc, frames, hit=None):
        rec = {"pc": hex(pc)}
        if hit is not None:
            rec["hit"] = hit
        rec["frames"] = [hex(x) for x in frames]
        self.f.write(json.dumps(rec) + "\n")
        self.f.flush()

    def end(self, how, detail=None):
        rec = {"end": how}
        if detail:
            rec["detail"] = str(detail)[:500]
        self.f.write(json.dumps(rec) + "\n")
        self.f.close()
