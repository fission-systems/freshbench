#!/usr/bin/env python3
"""RFC probe: extract RE-track ground truth from a --emit-relocs ELF using only
compiler/linker metadata (symtab, relocations, DWARF). No disassembler is used for truth.
usage: probe_truth.py <elf> [--json out.json]     (needs pyelftools; output is deterministic)
Truth produced:
  call edges        (caller fn, callee fn)  from code relocations to function symbols + DWARF DW_TAG_call_site
  address-taken fns functions whose address is stored in data or materialised by code (relocation to a function)
  code->data xrefs  (function, data object) from code relocations to object symbols / .rodata/.data offsets
  jump tables       (function, table offset, [target addresses]) from relocations in read-only data
"""
import sys, json, bisect
from elftools.elf.elffile import ELFFile
from elftools.elf.relocation import RelocationSection
from elftools.elf.enums import ENUM_RELOC_TYPE_x64, ENUM_RELOC_TYPE_AARCH64, ENUM_RELOC_TYPE_ARM, ENUM_RELOC_TYPE_i386

TABS = {"EM_X86_64": ENUM_RELOC_TYPE_x64, "EM_AARCH64": ENUM_RELOC_TYPE_AARCH64,
        "EM_ARM": ENUM_RELOC_TYPE_ARM, "EM_386": ENUM_RELOC_TYPE_i386}
# relocation types that a compiler emits for a call or tail jump, per ELF machine. A PC32 to a
# function is a call on i386 but an address computation (lea) on x86-64, where calls use PLT32.
CALLS = {"EM_X86_64": ("PLT32",), "EM_386": ("PLT32", "PC32"), "EM_AARCH64": ("CALL26", "JUMP26"),
         "EM_ARM": ("THM_CALL", "THM_JUMP24", "THM_JUMP19", "_CALL", "_JUMP24")}
PCREL = ("PC32", "PLT32", "PREL32")

def main():
    path = sys.argv[1]
    f = ELFFile(open(path, "rb"))
    mach = f["e_machine"]; arm = mach == "EM_ARM"
    clr = (lambda a: a & ~1) if arm else (lambda a: a)
    rname = {v: k for k, v in TABS[mach].items()}
    syms = list(f.get_section_by_name(".symtab").iter_symbols())
    funcs = {clr(s["st_value"]): (s.name, clr(s["st_value"]) + s["st_size"])
             for s in syms if s["st_info"]["type"] == "STT_FUNC" and s["st_size"] > 0}
    starts = sorted(funcs)
    def fn_of(a):
        i = bisect.bisect_right(starts, a) - 1
        return starts[i] if i >= 0 and a < funcs[starts[i]][1] else None
    objs = sorted((s["st_value"], s["st_size"], s.name) for s in syms
                  if s["st_info"]["type"] == "STT_OBJECT" and s["st_size"] > 0)
    def obj_of(a):
        for v, sz, n in objs:
            if v <= a < v + sz: return n
    secs = list(f.iter_sections())
    def alloc_sec(a):
        for s in secs:
            if s["sh_addr"] and s["sh_flags"] & 2 and s["sh_addr"] <= a < s["sh_addr"] + s["sh_size"]: return s
    code_rel, data_rel = [], []
    for rs in secs:
        if not isinstance(rs, RelocationSection): continue
        tgt = secs[rs["sh_info"]]
        if not tgt["sh_flags"] & 2: continue                    # .debug_* relocations are not truth for this
        for r in rs.iter_relocations():
            sym = syms[r["r_info_sym"]]
            if "r_addend" in r.entry: a = r["r_addend"]
            else:   # SHT_REL (i386, ARM): the addend is stored in the place; only data words are read back
                tn = rname.get(r["r_info_type"], "")
                a = 0
                if tn in ("R_386_32", "R_386_PC32", "R_ARM_ABS32", "R_ARM_REL32"):
                    sec_data = tgt.data(); off = r["r_offset"] - tgt["sh_addr"]
                    v = int.from_bytes(sec_data[off:off + 4], "little", signed=False)
                    S0 = sym["st_value"]
                    # a linked file holds the FINAL value in the place, not the original addend
                    a = ((v - S0) if tn in ("R_386_32", "R_ARM_ABS32") else (v - S0 + r["r_offset"])) & 0xFFFFFFFF
                    a = a - (1 << 32) if a >= 1 << 31 else a
            e = (rname.get(r["r_info_type"], str(r["r_info_type"])), r["r_offset"], sym, a)  # in a linked file r_offset is a virtual address
            (code_rel if tgt["sh_flags"] & 4 else data_rel).append(e)
    call_edges, taken, xrefs, rodata_targets, xref_addrs = set(), set(), set(), [], set()
    for rt, P, sym, A in code_rel:
        caller = fn_of(P)
        if caller is None: continue
        st = sym["st_info"]["type"]
        if st == "STT_FUNC" and clr(sym["st_value"]) in funcs:
            if any(c in rt for c in CALLS[mach]): call_edges.add((funcs[caller][0], sym.name))
            else: taken.add(sym.name)                            # lea/mov/adrp of a function: address-taken
        elif st == "STT_SECTION" and any(c in rt for c in CALLS[mach]) and mach != "EM_ARM":
            ta = clr(sym["st_value"] + A + (4 if rt.endswith(PCREL) and mach in ("EM_X86_64", "EM_386") else 0))
            if ta in funcs: call_edges.add((funcs[caller][0], funcs[ta][0]))   # call to a static function via its section symbol
        else:
            S = sym["st_value"] + A + (4 if rt.endswith(PCREL) and mach.startswith("EM_X86") else 0)
            n = obj_of(S) or (obj_of(sym["st_value"]) if st == "STT_OBJECT" else None)
            if n: xrefs.add((funcs[caller][0], n)); xref_addrs.add((caller, next(v for v, _, nm in objs if nm == n)))
            else:
                sec = alloc_sec(S)
                if sec is not None and not sec["sh_flags"] & 4: rodata_targets.append((S, funcs[caller][0]))
    # jump tables: code references a table start T in read-only data; relocations at T.. give entries
    tstarts = sorted(set(S for S, _ in rodata_targets))
    tables = {}
    for rt, P, sym, A in data_rel:
        st = sym["st_info"]["type"]
        if st == "STT_FUNC" and clr(sym["st_value"]) in funcs and A == 0 and not rt.endswith(PCREL):
            taken.add(sym.name); continue                         # function-pointer table
        i = bisect.bisect_right(tstarts, P) - 1
        T = tstarts[i] if i >= 0 else None
        S = sym["st_value"] + A
        tgt = S - (P - T) if (rt.endswith(PCREL) and T is not None) else S
        fa = fn_of(clr(tgt))
        if T is not None and fa is not None and clr(tgt) != fa:
            tables.setdefault(T, []).append((P, clr(tgt), funcs[fa][0]))
    jts = {}
    for T, ents in sorted(tables.items()):
        ents.sort(); owner = {fnm for _, fnm in [(0, x) for _, x in rodata_targets if _ == T]}
        jts[hex(T)] = {"function": sorted(owner), "entries": len(ents),
                       "distinct_targets": len({t for _, t, _ in ents}), "target_function": sorted({n for *_, n in ents})}
    nm2a = {v[0]: k for k, v in funcs.items()}
    d = f.get_dwarf_info(); cs = {"direct": 0, "indirect": 0, "tail": 0}; dw_edges = set()
    for cu in d.iter_CUs():
        for die in cu.iter_DIEs():
            if die.tag != "DW_TAG_call_site": continue
            a = die.attributes; par = die.get_parent()
            nm = par.attributes["DW_AT_name"].value.decode()
            if "DW_AT_call_tail_call" in a: cs["tail"] += 1
            if "DW_AT_call_origin" in a:
                cs["direct"] += 1
                dw_edges.add((nm, die.get_DIE_from_attribute("DW_AT_call_origin").attributes["DW_AT_name"].value.decode()))
            else: cs["indirect"] += 1
    out = {"arch": mach, "functions": len(funcs), "call_edges_reloc": sorted(call_edges), "call_edges_dwarf": sorted(dw_edges),
           "dwarf_call_sites": cs, "address_taken": sorted(taken), "code_data_xrefs": sorted(xrefs), "xref_addrs": sorted(xref_addrs), "call_edge_addrs": sorted((nm2a[a], nm2a[b]) for a, b in (call_edges | dw_edges)), "jump_tables": jts}
    if len(sys.argv) > 3 and sys.argv[2] == "--json": json.dump(out, open(sys.argv[3], "w"), indent=1, sort_keys=True)
    u = call_edges | dw_edges
    print(f"{path}: {mach}, {len(funcs)} functions")
    print(f"  call edges: reloc {len(call_edges)}  dwarf-call_site {len(dw_edges)}  union {len(u)}  reloc-only {len(call_edges-dw_edges)}  dwarf-only {len(dw_edges-call_edges)}")
    print(f"  DWARF call sites: {cs}")
    print(f"  address-taken functions: {len(taken)} {sorted(taken)}")
    print(f"  code->data xrefs: {len(xrefs)}")
    print(f"  jump tables: {len(jts)}: " + "; ".join(f"{','.join(v['function'])}:{v['entries']} entries/{v['distinct_targets']} targets" for v in jts.values()))
main()
