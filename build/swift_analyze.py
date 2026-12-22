#!/usr/bin/env python3
"""Measurements of the binaries of one Swift build (docs/rfc-m2-swift.md, sections 5 and 6). Report
only: nothing here selects a function, and no truth is derived from it. Runs in the build image
(build/Dockerfile.swift: pyelftools, swift-demangle) inside a confined container of
build/m2_swift.py, on a copy of the build's binaries.

usage: swift_analyze <dir> <package-root>
Reads <dir>/bin/*, writes <dir>/analysis.json: one entry per binary with

* `elf`: class, machine, type, whether it has an interpreter (an executable, not a library);
* `relocations`: the number of entries of `.rela.text` (0 when there is none), and whether every
  allocated code section has its `.rela` section (`--emit-relocs`, docs/re-truth.md);
* `linkage`: DT_NEEDED and the Swift runtime's linkage: `dynamic` (libswiftCore.so is needed),
  `static` (swift_retain is defined in the binary) or `none`;
* `swift_sections`: the number of `swift5_*` metadata sections;
* `dwarf`: versions, compile units by DW_LANG, producers, subprograms with code (`DW_AT_low_pc`
  inside an executable section), and the project's own: a subprogram with code whose declaration
  file is under <package-root>, not under its `.build/` (dependencies, generated code) and not
  under a vendored directory (`EXCLUDED_DIRS`, as build/fb_analyze.py). `project_functions` counts
  distinct (declaration file, line, linkage name) among them; `project_kinds` sorts them by what
  `swift-demangle` says they are (closure, protocol witness, thunk, generic specialization, async
  partial function, other Swift, not Swift). The categories are a measurement for the RFC's
  eligibility questions, not a rule.
"""
import collections, json, os, subprocess, sys

from elftools.common.exceptions import ELFError, DWARFError
from elftools.elf.dynamic import DynamicSection
from elftools.elf.elffile import ELFFile

EXCLUDED_DIRS = ("/vendor/", "/third_party/", "/thirdparty/", "/3rdparty/", "/external/", "/deps/")
EXEC = 0x4  # SHF_EXECINSTR


def attr(die, name):
    a = die.attributes.get(name)
    return a.value if a else None


def chase(die, name):
    """An attribute through DW_AT_abstract_origin / DW_AT_specification (at most 8 hops)."""
    for _ in range(8):
        v = attr(die, name)
        if v is not None:
            return v, die
        nxt = None
        for k in ("DW_AT_abstract_origin", "DW_AT_specification"):
            if k in die.attributes:
                try:
                    nxt = die.get_DIE_from_attribute(k)
                except (DWARFError, KeyError, ValueError, IndexError):
                    nxt = None
                break
        if nxt is None:
            return None, die
        die = nxt
    return None, die


def s(v):
    return v.decode(errors="replace") if isinstance(v, bytes) else v


def file_names(cu, dwarf):
    """{file index: absolute path} of a compile unit's line program (DWARF 4 and 5)."""
    lp = dwarf.line_program_for_CU(cu)
    if lp is None:
        return {}
    ver = lp.header["version"]
    comp_dir = s(attr(cu.get_top_DIE(), "DW_AT_comp_dir")) or ""
    dirs = [s(d.name) if hasattr(d, "name") else s(d) for d in lp.header["include_directory"]]
    out = {}
    for i, fe in enumerate(lp.header["file_entry"]):
        name = s(fe.name)
        di = fe.dir_index
        if ver >= 5:
            d = dirs[di] if di < len(dirs) else ""
            idx = i
        else:
            d = comp_dir if di == 0 else (dirs[di - 1] if di - 1 < len(dirs) else "")
            idx = i + 1
        if d and not os.path.isabs(d):
            d = os.path.join(comp_dir, d)
        out[idx] = os.path.normpath(name if os.path.isabs(name) else os.path.join(d or comp_dir, name))
    return out


def owned(path, root):
    root = root.rstrip("/") + "/"
    if not path or not path.startswith(root) or path.startswith(root + ".build/"):
        return False
    return not any(x in "/" + path[len(root):] for x in EXCLUDED_DIRS)


def kind_of(demangled, mangled):
    if mangled is None or not mangled.startswith(("$s", "_$s", "$S", "_T")):
        return "not_swift"
    d = demangled or ""
    if "protocol witness" in d:
        return "witness"
    if "generic specialization" in d or "function signature specialization" in d:
        return "specialization"
    if "thunk" in d:
        return "thunk"
    if "(suspend resumption)" in d or "await resume partial function" in d or "suspend resume partial function" in d:
        return "async_partial"
    if "closure #" in d or "implicit closure" in d:
        return "closure"
    return "other_swift"


def demangle(names):
    names = [n for n in names if n]
    if not names:
        return {}
    p = subprocess.run(["swift-demangle", "--compact"], input="\n".join(names) + "\n",
                       capture_output=True, text=True, timeout=600)
    lines = p.stdout.split("\n")
    return {n: (lines[i] if i < len(lines) else None) for i, n in enumerate(names)}


def analyze(path, root):
    rec = {"file": os.path.basename(path)}
    with open(path, "rb") as f:
        elf = ELFFile(f)
        rec["elf"] = {"class": elf.elfclass, "machine": elf["e_machine"], "type": elf["e_type"],
                      "interp": any(seg["p_type"] == "PT_INTERP" for seg in elf.iter_segments())}
        secs = list(elf.iter_sections())
        names = {sec.name for sec in secs}
        rela_text = elf.get_section_by_name(".rela.text")
        exec_secs = [sec for sec in secs if sec["sh_flags"] & EXEC and sec["sh_type"] == "SHT_PROGBITS"]
        rec["relocations"] = {
            "rela_text": int(rela_text["sh_size"] // max(1, rela_text["sh_entsize"])) if rela_text else 0,
            "code_sections_without_rela": sorted(sec.name for sec in exec_secs
                                                 if sec["sh_size"] and f".rela{sec.name}" not in names)}
        rec["swift_sections"] = sum(1 for n in names if n.startswith("swift5_"))
        needed = []
        for sec in secs:
            if isinstance(sec, DynamicSection):
                needed += [t.needed for t in sec.iter_tags() if t.entry.d_tag == "DT_NEEDED"]
        static = False
        symtab = elf.get_section_by_name(".symtab")
        if symtab is not None:
            for sym in symtab.get_symbol_by_name("swift_retain") or []:
                static = static or sym["st_shndx"] != "SHN_UNDEF"
        rec["linkage"] = {"needed": sorted(needed),
                          "swift_runtime": "dynamic" if any(n.startswith("libswiftCore.so") for n in needed)
                          else "static" if static else "none"}
        if not elf.has_dwarf_info() or ".debug_info" not in names:
            rec["dwarf"] = None
            return rec
        ranges = [(sec["sh_addr"], sec["sh_addr"] + sec["sh_size"]) for sec in exec_secs]
        # a linked binary's DWARF is final: its .rela.debug_* sections (kept by --emit-relocs) are
        # not applied again (pyelftools would, and stops at R_AARCH64_NONE)
        dwarf = elf.get_dwarf_info(relocate_dwarf_sections=elf["e_type"] == "ET_REL")
        versions, langs, producers = collections.Counter(), collections.Counter(), collections.Counter()
        total, tomb, project = 0, 0, {}
        for cu in dwarf.iter_CUs():
            versions[cu["version"]] += 1
            top = cu.get_top_DIE()
            langs[str(attr(top, "DW_AT_language"))] += 1
            prod = s(attr(top, "DW_AT_producer")) or ""
            producers[prod.split(" (")[0][:80]] += 1
            files = None
            for die in cu.iter_DIEs():
                if die.tag != "DW_TAG_subprogram" or "DW_AT_low_pc" not in die.attributes:
                    continue
                lo = attr(die, "DW_AT_low_pc")
                if not any(a <= lo < b for a, b in ranges):
                    tomb += 1
                    continue
                total += 1
                fidx, _ = chase(die, "DW_AT_decl_file")
                if fidx is None:
                    continue
                if files is None:
                    files = file_names(cu, dwarf)
                path = files.get(fidx)
                if not owned(path, root):
                    continue
                line, _ = chase(die, "DW_AT_decl_line")
                link, _ = chase(die, "DW_AT_linkage_name")
                if link is None:
                    link, _ = chase(die, "DW_AT_MIPS_linkage_name")
                name, _ = chase(die, "DW_AT_name")
                key = (path, line, s(link) or s(name))
                project.setdefault(key, s(link))
        dm = demangle(sorted({v for v in project.values() if v}))
        kinds = collections.Counter(kind_of(dm.get(m), m) for m in project.values())
        rec["dwarf"] = {"versions": {str(k): v for k, v in sorted(versions.items())},
                        "cu_languages": dict(sorted(langs.items())),
                        "producers": dict(sorted(producers.items())),
                        "subprograms_with_code": total, "tombstoned": tomb,
                        "project_functions": len(project), "project_kinds": dict(sorted(kinds.items()))}
    return rec


def main(argv):
    d, root = argv[0], argv[1]
    out = []
    bindir = os.path.join(d, "bin")
    for fn in sorted(os.listdir(bindir)):
        try:
            out.append(analyze(os.path.join(bindir, fn), root))
        except (ELFError, DWARFError, OSError, ValueError, KeyError, IndexError, AssertionError,
                subprocess.TimeoutExpired) as e:
            out.append({"file": fn, "error": f"{type(e).__name__}: {str(e)[:300]}"})
    with open(os.path.join(d, "analysis.json"), "w") as f:
        json.dump(out, f, indent=1, sort_keys=True)
        f.write("\n")
    print(json.dumps({"binaries": len(out), "errors": sum(1 for e in out if "error" in e)}))


if __name__ == "__main__":
    main(sys.argv[1:])
