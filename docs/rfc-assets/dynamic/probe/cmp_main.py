"""Compare backtraces up to and including the first frame inside main (mainr.txt: arch start size)."""
import sys, re, os
w = sys.argv[1]
syms = {}
for l in open(os.path.join(w, "syms.txt")):
    a, f, x = l.split(); syms.setdefault(a, {})[int(x, 16)] = f
mainr = {}
for l in open(os.path.join(w, "mainr.txt")):
    a, s, n = l.split(); mainr[a] = (int(s, 16), int(s, 16) + int(n, 16))
def load(p):
    d = {}
    if not os.path.exists(p): return None
    for l in open(p):
        m = re.match(r"S pc=(\w+) hit=(\d+).* frames=(\S+)", l)
        if m: d[(int(m[1], 16), int(m[2]))] = m[3].split(",")
    return d
def cut(frames, lo, hi):
    out = []
    for f in frames:
        out.append(f)
        try: v = int(f, 16) & ~1
        except ValueError: continue
        if lo <= v < hi: break
    return out
def norm(frames):
    # frames outside the (non-PIE, low-address) executable are shared-library frames; their absolute
    # addresses move when the gdbstub is attached (64-bit guests), so compare them as one token.
    out = []
    for f in frames:
        try: v = int(f, 16)
        except ValueError: out.append(f); continue
        out.append(f if v < 0x10000000 else "LIB")
    return out
for arch in ["x86_64", "i686", "aarch64", "armv7"]:
    lo, hi = mainr[arch]
    T = load(os.path.join(w, "truth." + arch))
    for tool in ["gdb", "gdbnoeh", "lldb"]:
        D = load(os.path.join(w, f"{tool}.{arch}"))
        if D is None: print(arch, tool, "no output"); continue
        exact = tot = 0; bad = {}
        for k, tf in T.items():
            tot += 1
            df = D.get(k)
            if df is None: continue
            a, b = norm(cut(tf, lo, hi)), norm(cut(df, lo, hi))
            if a == b: exact += 1
            else: bad.setdefault(syms[arch].get(k[0], hex(k[0])), 0); bad[syms[arch].get(k[0], hex(k[0]))] += 1
        print(f"{arch:8} {tool:8} exact_to_main={exact}/{tot} misses={bad}")
