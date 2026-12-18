"""Truth recorded with the gdbstub attached (truthg.<arch>) against truth without it (truth.<arch>).
Library frames (addresses >= 0x10000000 in these non-PIE probes) are compared as one token,
because their absolute addresses move when the gdbstub attaches on 64-bit guests."""
import re, sys, os
w = sys.argv[1]; g = sys.argv[2]
def load(p):
    d = {}
    for l in open(p):
        m = re.match(r"S pc=(\w+) hit=(\d+) sp=(\w+).* frames=(\S+)", l)
        if m:
            fr = ["LIB" if int(f, 16) >= 0x10000000 else f for f in m[4].split(",")]
            d[(m[1], m[2])] = (m[3], fr)
    return d
for a in ["x86_64", "i686", "aarch64", "armv7"]:
    t, tg = load(os.path.join(w, "truth." + a)), load(os.path.join(g, "truthg." + a))
    same_frames = sum(1 for k in t if k in tg and t[k][1] == tg[k][1])
    same_sp = sum(1 for k in t if k in tg and t[k][0] == tg[k][0])
    print(f"{a:8} stops={len(t)} normalised frames equal={same_frames} sp equal={same_sp}")
