#!/usr/bin/env python3
"""Count a binary's functions by DWARF, for the multi-language pilot corpora. Report only.

usage: fb_analyze <unstripped-binary> <lang: cpp|go|rust> <owner> > report.json
owner: the build's work_dir prefix (cpp, rust: a function is project-owned when its declaration
       file is under it and not under a vendor/ third_party/ directory) or the main module path
       (go: a declaration file under it and not under vendor/).

This is a measurement of how many source functions a binary could offer, never a selection:
it does not choose rows and no truth is derived from it. It records what docs/rfc-multilang-corpus.md
4 asks to be counted: tombstoned DIEs (gc-sections, `low_pc` not in an executable section), DIEs
without a declaration site, project-owned DIEs, distinct source functions (decl file, decl line,
qualified name), and how many of them have several instances (templates, generics, constructor
variants: monomorphization), plus the DW_AT_producer histogram (the optimization check for C++ and
Go; rustc's producer carries no opt-level).
"""
import collections, hashlib, json, os, re, sys
from elftools.elf.elffile import ELFFile

path, lang, owner = sys.argv[1:4]
EXCLUDED_DIRS = ("/vendor/", "/third_party/", "/thirdparty/", "/3rdparty/", "/external/", "/deps/")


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
                nxt = die.get_DIE_from_attribute(k)
                break
        if nxt is None:
            return None, die
        die = nxt
    return None, die


def s(v):
    return v.decode("utf-8", "replace") if isinstance(v, bytes) else v


def qual(die):
    parts = []
    d = die
    while d is not None:
        if d.tag in ("DW_TAG_namespace", "DW_TAG_structure_type", "DW_TAG_class_type",
                     "DW_TAG_union_type", "DW_TAG_subprogram", "DW_TAG_module", "DW_TAG_enumeration_type"):
            n, _ = chase(d, "DW_AT_name")
            parts.append(s(n) if n else "{anon}")
        d = d.get_parent()
    return "::".join(reversed(parts))


with open(path, "rb") as fh:
    elf = ELFFile(fh)
    sha = hashlib.sha256(open(path, "rb").read()).hexdigest()
    execs = [(sec["sh_addr"], sec["sh_addr"] + sec["sh_size"]) for sec in elf.iter_sections()
             if sec["sh_flags"] & 4 and sec["sh_addr"]]
    res = {"binary": os.path.basename(path), "sha256": sha, "lang": lang, "has_dwarf": elf.has_dwarf_info()}
    if not elf.has_dwarf_info():
        print(json.dumps(res)); sys.exit(0)
    dw = elf.get_dwarf_info(relocate_dwarf_sections=False)  # linked ELF: --emit-relocs leaves .rela.debug_* that must not be applied
    producers = collections.Counter()
    total = tomb = nodecl = owned_dies = closures = 0
    sites = collections.defaultdict(list)  # (file, line, qualified name) -> [entry]
    ranges_from = None
    for cu in dw.iter_CUs():
        top = cu.get_top_DIE()
        prod = s(attr(top, "DW_AT_producer") or b"")
        lp = dw.line_program_for_CU(cu)
        files = {}
        if lp is not None:
            ver = lp.header["version"]
            dirs = [s(d) for d in lp.header["include_directory"]]
            comp = s(top.attributes["DW_AT_comp_dir"].value) if "DW_AT_comp_dir" in top.attributes else ""
            for i, fe in enumerate(lp.header["file_entry"]):
                n = s(fe.name)
                if os.path.isabs(n):
                    full = n
                else:
                    di = fe.dir_index
                    if ver >= 5:
                        d = dirs[di] if di < len(dirs) else ""
                    else:
                        d = dirs[di - 1] if di > 0 and di - 1 < len(dirs) else comp
                    if not os.path.isabs(d) and lang != "go":
                        d = os.path.join(comp, d)
                    full = os.path.join(d, n)
                files[i if ver >= 5 else i + 1] = os.path.normpath(full) if lang != "go" else full
        cu_owned = False
        cu_funcs = 0
        for die in cu.iter_DIEs():
            if die.tag != "DW_TAG_subprogram":
                continue
            if "DW_AT_low_pc" not in die.attributes and "DW_AT_ranges" not in die.attributes:
                continue  # declaration or abstract instance: no code of its own
            total += 1
            if "DW_AT_low_pc" in die.attributes:
                lo = die.attributes["DW_AT_low_pc"].value
                if lo == 0 or not any(a <= lo < b for a, b in execs):
                    tomb += 1
                    continue
            df, _ = chase(die, "DW_AT_decl_file")
            dl, _ = chase(die, "DW_AT_decl_line")
            name, _ = chase(die, "DW_AT_name")
            link, _ = chase(die, "DW_AT_linkage_name")
            if df is None or df not in files:
                nodecl += 1
                continue
            f = files[df]
            if lang == "go":
                own = f.startswith(owner + "/") and "/vendor/" not in f
            else:
                own = f.startswith(owner.rstrip("/") + "/") and not any(x in f[len(owner):] for x in EXCLUDED_DIRS)
            if not own:
                continue
            owned_dies += 1
            # Go generic instances read pkg.F[go.shape.int]; the shape list is the instance, not the site
            qn = qual(die) if lang != "go" else re.sub(r"\[[^\]]*\]", "[]", s(name) if name else "{anon}")
            # lambdas, closures and Go function literals are separate machine functions whose
            # source lies inside another function: not rows in a first cut (RFC 4, rule 4);
            # counted, not dropped silently
            if (lang == "cpp" and "lambda" in qn) or (lang == "rust" and "{closure" in qn) \
                    or (lang == "go" and re.search(r"\.func\d+(\.\d+)*$|-fm$", qn)):
                closures += 1
                continue
            ent = {"instance_key": s(link) if link else (s(name) if name else "{anon}")}
            sites[(f, dl, qn)].append(ent)
            producers[prod] += 0  # ensure key
            cu_funcs += 1
        if cu_funcs:
            producers[prod] += cu_funcs
    multi = {k: v for k, v in sites.items() if len(v) > 1}
    res.update({
        "dies_with_code": total, "tombstoned": tomb, "no_declaration_site": nodecl,
        "project_owned_dies": owned_dies, "lambdas_closures_literals_excluded": closures,
        "distinct_source_functions": len(sites),
        "sites_with_several_instances": len(multi),
        "instances_in_those_sites": sum(len(v) for v in multi.values()),
        "max_instances_of_one_site": max((len(v) for v in sites.values()), default=0),
        "producers_of_project_dies": dict(producers.most_common(8)),
        "source_files": sorted({k[0] for k in sites}),
        "functions": sorted({f"{k[0]}:{k[1]}:{k[2]}" for k in sites}),
    })
    print(json.dumps(res))
