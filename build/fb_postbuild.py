#!/usr/bin/env python3
"""Strip the binaries of one build and verify the result, for the multi-language pilot corpora.

usage: fb_postbuild <build_out_dir> [--go]
Reads <build_out_dir>/bin/*, writes <build_out_dir>/stripped/<same name> with the pinned
`llvm-strip --strip-all -R .comment -R .note.gnu.build-id` (exactly what `freshbench prepare` runs
for M1), and checks that every code byte survived and no symbol table, DWARF or relocation section
is left (relocations are linked in by --emit-relocs for truth and must not reach a decompiler).
With --go also writes <build_out_dir>/stripped-no-pclntab/: the as-built stripped binary with the
bytes of .gopclntab zeroed and its section header made SHT_NULL, the Go analogue of the scorer's
`no-unwind` variant (docs/rfc-multilang-corpus.md 6.3, D10). Sizes and addresses do not change.
Reads ELF64 and, for m2-c's i686 and armv7 builds, ELF32, whose --emit-relocs sections are `.rel.*`;
for an ELF64 binary the record is what it always was.
"""
import hashlib, json, os, struct, subprocess, sys

STRIP = "/opt/llvm/bin/llvm-strip"


def sections(data):
    assert data[:4] == b"\x7fELF" and data[4] in (1, 2) and data[5] == 1, "little-endian ELF only"
    if data[4] == 2:
        shoff, = struct.unpack_from("<Q", data, 0x28)
        shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x3A)
        fmt = "<IIQQQQ"
    else:  # ELF32: the same fields, 32 bits wide
        shoff, = struct.unpack_from("<I", data, 0x20)
        shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x2E)
        fmt = "<IIIIII"
    raw = []
    for i in range(shnum):
        o = shoff + i * shentsize
        name, typ, flags, addr, off, size = struct.unpack_from(fmt, data, o)
        raw.append([name, typ, flags, addr, off, size, o])
    stroff = raw[shstrndx][4]
    out = []
    for r in raw:
        end = data.index(b"\0", stroff + r[0])
        # a section name is any bytes: keep distinct names distinct, with no lone surrogate
        out.append((data[stroff + r[0]:end].decode("utf-8", "backslashreplace"), r))
    return out


def text_bytes(data):
    return {n: data[r[4]:r[4] + r[5]] for n, r in sections(data) if r[2] & 4 and r[1] == 1}


def no_pclntab(data):
    d = bytearray(data)
    n = 0
    for name, r in sections(data):
        if name == ".gopclntab":
            d[r[4]:r[4] + r[5]] = b"\0" * r[5]
            struct.pack_into("<I", d, r[6] + 4, 0)  # sh_type = SHT_NULL
            n += 1
    if n != 1:
        raise SystemExit(f"expected one .gopclntab, found {n}")
    return bytes(d)


def main(out, go):
    bindir, sdir = os.path.join(out, "bin"), os.path.join(out, "stripped")
    os.makedirs(sdir, exist_ok=True)
    rep = []
    for fn in sorted(os.listdir(bindir)):
        src = os.path.join(bindir, fn)
        dst = os.path.join(sdir, fn)
        r = subprocess.run([STRIP, "--strip-all", "-R", ".comment", "-R", ".note.gnu.build-id", src,
                            "-o", dst], capture_output=True, encoding="utf-8", errors="replace")
        if r.returncode:
            rep.append({"file": fn, "error": r.stderr[-500:]}); continue
        a, b = open(src, "rb").read(), open(dst, "rb").read()
        names = [n for n, _ in sections(b)]
        problems = []
        if text_bytes(a) != text_bytes(b):
            problems.append("allocated code/data bytes changed")
        for bad in (".symtab", ".strtab"):
            if bad in names:
                problems.append(f"still has {bad}")
        problems += [f"still has {n}" for n in names if n.startswith((".debug_", ".rela.", ".rel."))
                     and n not in (".rela.dyn", ".rela.plt", ".rel.dyn", ".rel.plt")
                     and n != ".debug_gdb_scripts"]  # rustc's allocated gdb-script stub, not DWARF
        ent = {"file": fn, "sha256": hashlib.sha256(a).hexdigest(), "size": len(a),
               "stripped_sha256": hashlib.sha256(b).hexdigest(), "stripped_size": len(b),
               "problems": problems,
               # ELF32 (i686, armv7) relocates with REL: its --emit-relocs sections are .rel.*
               "had_relocation_sections": sorted(n for n in [n for n, _ in sections(a)]
                                                 if n.startswith((".rela.", ".rel.") if a[4] == 1 else ".rela.")
                                                 and n not in (".rela.dyn", ".rela.plt", ".rel.dyn", ".rel.plt"))[:6]}
        if go:
            nd = os.path.join(out, "stripped-no-pclntab"); os.makedirs(nd, exist_ok=True)
            c = no_pclntab(b)
            open(os.path.join(nd, fn), "wb").write(c)
            ent["no_pclntab_sha256"] = hashlib.sha256(c).hexdigest()
            ent["no_pclntab_size"] = len(c)
        rep.append(ent)
    json.dump(rep, open(os.path.join(out, "postbuild.json"), "w"), indent=1)
    bad = [e for e in rep if e.get("error") or e.get("problems")]
    print(json.dumps({"binaries": len(rep), "problems": len(bad)}))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], "--go" in sys.argv))
