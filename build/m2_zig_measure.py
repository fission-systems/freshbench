#!/usr/bin/env python3
"""Measure the executables of one m2-zig build (build/m2_zig_qualify.py). Report only.

usage: m2_zig_measure.py <source-root> <excluded-dir>... -- <binary>...

Runs inside the pinned build image (pyelftools is the image's), on a read-only mount of the
runner's copy of the binaries, so a hostile ELF is parsed only inside the confined container. It
prints one JSON object on stdout and writes nothing else. It selects no row and derives no truth:
it records what the qualification gate and the RFC's pilot would have measured per build
(docs/rfc-m2-corpus.md 6.5):

* the ELF machine and type, `.interp`, `.rela.text`, the `.comment` strings (the linker: LLD writes
  `Linker: LLD <version>`, Zig's own ELF linker writes `zig <version>`);
* DWARF: the compile units, their `DW_AT_language` and `DW_AT_producer`. Zig's self-hosted backend
  writes `DW_LANG_Zig` (0x27, lib/std/dwarf/LANG.zig); its LLVM backend writes `DW_LANG_C99` (0x0c)
  with the producer `zig <version>`. `backend` is read from the compile units that hold
  project-owned functions;
* project-owned functions with code: a `DW_TAG_subprogram` with `DW_AT_low_pc` or `DW_AT_ranges`
  whose declaration file is under <source-root> and under none of the excluded directories (the
  fetched packages) or the vendored directory names below. The self-hosted backend writes no
  `DW_AT_decl_file` on subprograms (it writes `DW_AT_ZIG_parent`, 0x2ccd), but one compile unit per
  module whose `DW_AT_comp_dir` is the module's directory; there the compile unit's directory stands
  in for the file and the record says so (`owner_by_comp_dir`). A distinct source function is
  (file or module directory, declaration line, name); Zig files are counted apart from C and others.

The count is an upper bound of what the scorer may later find eligible: comptime control flow and
other ineligibility rules need the Zig source reference, which does not exist yet.
"""
import collections, hashlib, json, os, sys

EXCLUDED_DIRS = ("/vendor/", "/third_party/", "/thirdparty/", "/3rdparty/", "/external/", "/deps/")
LANG_ZIG, LANG_C99 = 0x27, 0x0C


def s(v):
    return v.decode("utf-8", "replace") if isinstance(v, bytes) else v


def attr(die, name):
    a = die.attributes.get(name)
    return a.value if a else None


def chase(die, name):
    """An attribute through DW_AT_abstract_origin / DW_AT_specification (at most 8 hops)."""
    for _ in range(8):
        v = attr(die, name)
        if v is not None:
            return v
        nxt = None
        for k in ("DW_AT_abstract_origin", "DW_AT_specification"):
            if k in die.attributes:
                nxt = die.get_DIE_from_attribute(k)
                break
        if nxt is None:
            return None
        die = nxt
    return None


def under(path, root):
    return path == root or path.startswith(root.rstrip("/") + "/")


def owned(path, root, excluded):
    if not path or not under(path, root) or any(under(path, e) for e in excluded):
        return False
    return not any(x in path[len(root.rstrip("/")):] + "/" for x in EXCLUDED_DIRS)


def line_files(dw, cu, comp):
    lp = dw.line_program_for_CU(cu)
    if lp is None:
        return {}
    ver = lp.header["version"]
    dirs = [s(d) for d in lp.header["include_directory"]]
    files = {}
    for i, fe in enumerate(lp.header["file_entry"]):
        n = s(fe.name)
        if not os.path.isabs(n):
            di = fe.dir_index
            if ver >= 5:
                d = dirs[di] if di < len(dirs) else ""
            else:
                d = dirs[di - 1] if 0 < di <= len(dirs) else comp
            if not os.path.isabs(d):
                d = os.path.join(comp, d)
            n = os.path.join(d, n)
        files[i if ver >= 5 else i + 1] = os.path.normpath(n)
    return files


def measure(path, root, excluded):
    from elftools.elf.elffile import ELFFile
    with open(path, "rb") as fh:
        data = fh.read()
    res = {"file": os.path.basename(path), "sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}
    with open(path, "rb") as fh:
        elf = ELFFile(fh)
        secs = [sec.name for sec in elf.iter_sections()]
        com = elf.get_section_by_name(".comment")
        res.update(machine=elf["e_machine"], type=elf["e_type"], interp=".interp" in secs,
                   rela_text=".rela.text" in secs,
                   comment=sorted({s(x) for x in com.data().split(b"\0") if x}) if com else [])
        cus = langs = None
        if elf.has_dwarf_info():
            dw = elf.get_dwarf_info(relocate_dwarf_sections=False)
            cus, langs, prods = 0, collections.Counter(), collections.Counter()
            owner_cus = collections.Counter()
            total = no_decl = by_dir = 0
            sites = {"zig": set(), "other": set()}
            for cu in dw.iter_CUs():
                cus += 1
                top = cu.get_top_DIE()
                lang = attr(top, "DW_AT_language")
                prod = s(attr(top, "DW_AT_producer") or b"")
                comp = os.path.normpath(s(attr(top, "DW_AT_comp_dir") or b"") or "/")
                langs[f"0x{lang:x}" if isinstance(lang, int) else "none"] += 1
                prods[prod] += 1
                files = line_files(dw, cu, comp)
                for die in cu.iter_DIEs():
                    if die.tag != "DW_TAG_subprogram":
                        continue
                    if "DW_AT_low_pc" not in die.attributes and "DW_AT_ranges" not in die.attributes:
                        continue
                    if attr(die, "DW_AT_low_pc") == 0:
                        continue  # a discarded function's tombstone
                    total += 1
                    df = chase(die, "DW_AT_decl_file")
                    if df is not None and df in files:
                        f, method = files[df], "file"
                    elif lang == LANG_ZIG:
                        f, method = comp, "comp_dir"
                    else:
                        no_decl += 1
                        continue
                    if not owned(f, root, excluded):
                        continue
                    by_dir += method == "comp_dir"
                    name = s(chase(die, "DW_AT_name") or chase(die, "DW_AT_linkage_name") or b"{anon}")
                    is_zig = f.endswith(".zig") or method == "comp_dir"
                    sites["zig" if is_zig else "other"].add((f, chase(die, "DW_AT_decl_line"), name))
                    owner_cus[(f"0x{lang:x}" if isinstance(lang, int) else "none", prod)] += 1
            res.update(
                dwarf_cus=cus, languages=dict(sorted(langs.items())), producers=dict(prods.most_common(8)),
                functions_with_code=total, functions_without_declaration=no_decl,
                project_zig_functions=len(sites["zig"]), project_other_functions=len(sites["other"]),
                owner_by_comp_dir=by_dir,
                project_cus=[{"language": k[0], "producer": k[1], "functions": n}
                             for k, n in sorted(owner_cus.items())],
                backend=backend(owner_cus),
                sites=sorted(f"{f}:{ln}:{n}" for f, ln, n in sites["zig"]))
        if not cus:
            res.update(dwarf_cus=0, backend=None)
    return res


def backend(owner_cus):
    """`self_hosted`, `llvm`, `mixed` or None, from the compile units holding project functions."""
    kinds = set()
    for (lang, prod) in owner_cus:
        if lang == f"0x{LANG_ZIG:x}":
            kinds.add("self_hosted")
        elif prod.startswith("zig "):
            kinds.add("llvm")
        else:
            kinds.add("other")
    if not kinds:
        return None
    return kinds.pop() if len(kinds) == 1 else "mixed"


def main(argv):
    if "--" not in argv or len(argv) < 2:
        raise SystemExit(__doc__)
    cut = argv.index("--")
    root, excluded, bins = argv[0], argv[1:cut], argv[cut + 1:]
    out = []
    for b in bins:
        try:
            out.append(measure(b, root, excluded))
        except Exception as e:  # noqa: BLE001 - a malformed binary is reported, never a crash
            out.append({"file": os.path.basename(b), "error": f"{type(e).__name__}: {str(e)[:300]}"})
    json.dump({"binaries": out}, sys.stdout, sort_keys=True)


if __name__ == "__main__":
    main(sys.argv[1:])
