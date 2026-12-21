#!/usr/bin/env python3
"""L0 debugger-track probe: truth extraction from an unstripped ELF using only compiler/linker
metadata (symtab, relocations, .eh_frame/.debug_frame/.ARM.exidx, DWARF info/line/loclists).
No disassembler, no execution. usage: analyze.py <elf> [--json out.json]
"""
import sys, json, bisect, collections
from elftools.elf.elffile import ELFFile
from elftools.elf.relocation import RelocationSection
from elftools.dwarf.callframe import FDE, CIE, ZERO
from elftools.dwarf.dwarf_expr import DWARFExprParser
from elftools.dwarf.locationlists import LocationParser, LocationExpr, LocationEntry, BaseAddressEntry

ARCH = {  # (SP, FP candidates, RA column-name for info, address size)
    "EM_X86_64": dict(sp=7, fp={6}, name="x86_64"),
    "EM_386": dict(sp=4, fp={5}, name="i686"),
    "EM_AARCH64": dict(sp=31, fp={29}, name="aarch64"),
    "EM_ARM": dict(sp=13, fp={7, 11}, name="armv7"),
}
CALL_RELOCS = {"EM_X86_64": ("R_X86_64_PLT32", "R_X86_64_PC32"), "EM_386": ("R_386_PLT32", "R_386_PC32"),
               "EM_AARCH64": ("R_AARCH64_CALL26", "R_AARCH64_JUMP26"),
               "EM_ARM": ("R_ARM_THM_CALL", "R_ARM_THM_JUMP24", "R_ARM_CALL", "R_ARM_JUMP24")}


def main():
    path = sys.argv[1]
    f = ELFFile(open(path, "rb"))
    mach = f["e_machine"]; A = ARCH[mach]; arm = mach == "EM_ARM"
    clr = (lambda a: a & ~1) if arm else (lambda a: a)
    out = {"file": path, "arch": A["name"], "sections": sorted(s.name for s in f.iter_sections() if s.name)}

    # ---------- symtab functions ----------
    symtab = f.get_section_by_name(".symtab")
    syms = list(symtab.iter_symbols())
    funcs = {}
    for s in syms:
        if s["st_info"]["type"] == "STT_FUNC" and s["st_shndx"] != "SHN_UNDEF":
            a = clr(s["st_value"])
            funcs.setdefault(a, (s.name, s["st_size"], bool(s["st_value"] & 1) if arm else False))
    out["symtab_functions"] = len(funcs)

    dw = f.get_dwarf_info(relocate_dwarf_sections=False)  # --emit-relocs keeps .rela.debug_*: never re-apply

    # ---------- DWARF subprograms ----------
    subs = []  # dict(name, ranges, frame_base, die, cu)
    rl = dw.range_lists()
    import os
    cu_suffix = os.environ.get("CU_SUFFIX", "dbg.c"); out["cus"] = []; out["foreign_dwarf_subprograms"] = []
    for cu in dw.iter_CUs():
        top = cu.get_top_DIE()
        cun = top.attributes["DW_AT_name"].value.decode() if "DW_AT_name" in top.attributes else "?"
        out["cus"].append(cun)
        if not cun.endswith(cu_suffix):
            out["foreign_dwarf_subprograms"] += [name_of(d) for d in cu.iter_DIEs() if d.tag == "DW_TAG_subprogram" and ("DW_AT_low_pc" in d.attributes or "DW_AT_ranges" in d.attributes)]
            continue
        cu_low = top.attributes.get("DW_AT_low_pc"); cu_low = cu_low.value if cu_low else 0
        for die in cu.iter_DIEs():
            if die.tag != "DW_TAG_subprogram": continue
            at = die.attributes
            ranges = []
            if "DW_AT_low_pc" in at and "DW_AT_high_pc" in at:
                lo = at["DW_AT_low_pc"].value; hi = at["DW_AT_high_pc"]
                hi = hi.value if hi.form == "DW_FORM_addr" else lo + hi.value
                ranges = [(clr(lo), clr(hi))]
            elif "DW_AT_ranges" in at:
                for r in rl.get_range_list_at_offset(at["DW_AT_ranges"].value, cu=cu) if at["DW_AT_ranges"].form != "DW_FORM_rnglistx" else rl.get_range_list_at_offset_ex(at["DW_AT_ranges"].value):
                    if hasattr(r, "begin_offset"):
                        b, e = r.begin_offset, r.end_offset
                        if not getattr(r, "is_absolute", False): b += cu_low; e += cu_low
                        ranges.append((clr(b), clr(e)))
            if not ranges: continue
            nm = name_of(die)
            fb = at.get("DW_AT_frame_base")
            subs.append(dict(name=nm, ranges=ranges, fb=fb, die=die, cu=cu))
    out["dwarf_subprograms"] = len(subs)

    # ---------- CFI ----------
    fdes = []  # (lo, hi, source, decoded table)
    for src, has, get in (("eh_frame", dw.has_EH_CFI, dw.EH_CFI_entries), ("debug_frame", dw.has_CFI, dw.CFI_entries)):
        if not has(): continue
        try:
            ents = get()
        except Exception as ex:
            out.setdefault("cfi_errors", []).append(f"{src}: {ex!r}"); continue
        for e in ents:
            if not isinstance(e, FDE): continue
            lo = clr(e.header["initial_location"]); hi = lo + e.header["address_range"]
            if hi == lo: continue
            try:
                tab = e.get_decoded().table
            except Exception as ex:
                out.setdefault("cfi_errors", []).append(f"{src}@{lo:#x}: {ex!r}"); continue
            fdes.append((lo, hi, src, tab))
    out["fde_count"] = collections.Counter(s for _, _, s, _ in fdes)

    def fde_for(pc, src=None):
        for lo, hi, s, tab in fdes:
            if lo <= pc < hi and (src is None or s == src): return lo, hi, s, tab
        return None

    def row_at(tab, pc):
        r = None
        for row in tab:
            if clr(row["pc"]) <= pc: r = row
            else: break
        return r

    def classify_cfa(row):
        c = row["cfa"]
        if c.expr is not None: return ("expr", None)
        if c.reg == A["sp"]: return ("SP", c.offset)
        if c.reg in A["fp"]: return ("FP", c.offset)
        return (f"r{c.reg}", c.offset)

    # ARM EHABI
    if arm and f.has_ehabi_info():
        ex = collections.Counter(); ex_funcs = {}
        for info in f.get_ehabi_infos():
            for i in range(info.num_entry()):
                ent = info.get_entry(i)
                kind = type(ent).__name__
                if kind == "EHABIEntry":
                    kind = "compact_inline" if ent.eh_table_offset is None else ("extab_compact" if ent.personality is not None and ent.personality < 3 else "extab_personality")
                ex[kind] += 1
                ex_funcs[clr(ent.function_offset)] = kind
        out["arm_exidx"] = dict(ex)
        out["arm_exidx_entries"] = {funcs.get(a, (hex(a),))[0]: k for a, k in sorted(ex_funcs.items())}

    # ---------- per-function CFI coverage ----------
    cfi_rows = []
    sub_starts = set(r[0] for s in subs for r in s["ranges"])
    for a, (nm, sz, thumb) in sorted(funcs.items()):
        if sz == 0: continue
        cov = collections.Counter()
        for lo, hi, s, tab in fdes:
            o = max(0, min(hi, a + sz) - max(lo, a))
            if o: cov[s] += o
        cfi_rows.append(dict(name=nm, addr=hex(a), size=sz, has_dwarf=a in sub_starts,
                             eh_frame_bytes=cov["eh_frame"], debug_frame_bytes=cov["debug_frame"],
                             exidx=out.get("arm_exidx_entries", {}).get(nm)))
    out["functions"] = cfi_rows
    plt = {}
    for sec in f.iter_sections():
        if sec.name.startswith(".plt") or sec.name == ".iplt":
            lo, hi = sec["sh_addr"], sec["sh_addr"] + sec["sh_size"]
            plt[sec.name] = dict(size=sec["sh_size"], cfi_bytes=sum(max(0, min(h, hi) - max(l, lo)) for l, h, _, _ in fdes))
    out["plt_cfi"] = plt

    # call sites from relocations (requires --emit-relocs); return address = end of the call insn
    calls = []
    for rs in f.iter_sections():
        if not isinstance(rs, RelocationSection): continue
        tgt = f.get_section(rs["sh_info"])
        if not tgt["sh_flags"] & 4: continue
        for r in rs.iter_relocations():
            from elftools.elf.descriptions import describe_reloc_type
            t = describe_reloc_type(r["r_info_type"], f)
            if t in CALL_RELOCS[mach]:
                if mach in ("EM_X86_64", "EM_386"):
                    # PC32 on x86-64 is also used for lea; keep only when the preceding byte is e8/e9 (call/jmp rel32)
                    data = tgt.data(); off = r["r_offset"] - tgt["sh_addr"]
                    op = data[off - 1]
                    if op not in (0xE8, 0xE9): continue
                    kind = "call" if op == 0xE8 else "tail"
                    ra = r["r_offset"] + 4
                else:
                    kind = "tail" if "JUMP" in t else "call"
                    ra = r["r_offset"] + 4
                calls.append((clr(r["r_offset"]), ra, kind))
    calls.sort()
    # DWARF call sites (return pc)
    dw_calls = []
    for s in subs:
        for d in s["die"].iter_children() if False else walk(s["die"]):
            if d.tag in ("DW_TAG_call_site", "DW_TAG_GNU_call_site"):
                at = d.attributes
                for k in ("DW_AT_call_return_pc", "DW_AT_low_pc"):
                    if k in at:
                        v = at[k].value
                        dw_calls.append((clr(v), "DW_AT_call_tail_call" in at)); break

    # ---------- T1 scored-PC statistics ----------
    def tally(pcs, src_pref):
        t = collections.Counter()
        for pc in pcs:
            fd = fde_for(pc, src_pref) or fde_for(pc)
            if fd is None: t["no_cfi"] += 1; continue
            row = row_at(fd[3], pc)
            k, off = classify_cfa(row)
            t[k] += 1
        return dict(t)
    pref = "eh_frame" if any(s == "eh_frame" for *_, s, _ in [(0, 0, x[2], 0) for x in fdes]) else "debug_frame"
    entries = [r[0] for s in subs for r in s["ranges"][:1]]
    # unwinders look up the row at RA-1 (the call insn), so use RA-1 for call frames
    ras = [ra - 1 for _, ra, k in calls if k == "call" and any(lo <= ra - 1 < hi for s in subs for lo, hi in s["ranges"])]
    # all-PC view weighted by bytes per row-range, within DWARF functions
    bytes_by = collections.Counter(); rows_by = collections.Counter(); switches = 0; fnswitch = 0
    sp_only_fns = 0
    for s in subs:
        saw_fp = False
        for lo, hi in s["ranges"]:
            for flo, fhi, src, tab in fdes:
                if src != pref or fhi <= lo or flo >= hi: continue
                prev = None
                for i, row in enumerate(tab):
                    end = clr(tab[i + 1]["pc"]) if i + 1 < len(tab) else fhi
                    a0, a1 = max(clr(row["pc"]), lo), min(end, hi)
                    if a1 <= a0: continue
                    k, _ = classify_cfa(row)
                    bytes_by[k] += a1 - a0; rows_by[k] += 1
                    if k == "FP": saw_fp = True
                    if prev and prev != k: switches += 1
                    prev = k
        fnswitch += saw_fp; sp_only_fns += not saw_fp
    out["T1"] = dict(cfi_source_used=pref,
                     entry_pcs=tally(entries, pref),
                     call_site_ra_minus_1=tally(ras, pref), n_call_sites_reloc=len([c for c in calls if c[2] == "call"]),
                     n_tail_reloc=len([c for c in calls if c[2] == "tail"]),
                     dwarf_call_sites=len(dw_calls),
                     dwarf_call_sites_ra_minus_1=tally([pc - 1 for pc, tail in dw_calls if not tail], pref),
                     bytes_by_cfa_reg=dict(bytes_by), rows_by_cfa_reg=dict(rows_by),
                     functions_with_fp_cfa=fnswitch, functions_sp_only=sp_only_fns)
    # RA and callee-saved rules at call sites (CFA-relative: convention-free)
    ra_rules = collections.Counter(); csr = collections.Counter()
    for pc in ras:
        fd = fde_for(pc, pref) or fde_for(pc)
        if not fd: continue
        row = row_at(fd[3], pc)
        regs = {k: v for k, v in row.items() if isinstance(k, int)}
        csr[len(regs)] += 1
        for k, v in regs.items():
            ra_rules[f"r{k}:{v.type}:{v.arg if not isinstance(v.arg, (bytes, list)) else 'expr'}"] += 1
    out["T1"]["reg_rules_at_call_sites"] = dict(sorted(ra_rules.items()))

    # ---------- T2 variables ----------
    expr_parser = DWARFExprParser(dw.structs)
    locparser = LocationParser(dw.location_lists())
    vstats = collections.Counter(); ops = collections.Counter(); fbs = collections.Counter()
    var_rows = []
    for s in subs:
        cu = s["cu"]; ver = cu["version"]
        fb = s["fb"]
        if fb is not None:
            try:
                fbs[" ".join(o.op_name for o in expr_parser.parse_expr(fb.value))] += 1
            except Exception:
                fbs[f"form:{fb.form}"] += 1
        else:
            fbs["none"] += 1
        flen = sum(hi - lo for lo, hi in s["ranges"])
        cu_low = cu.get_top_DIE().attributes.get("DW_AT_low_pc"); cu_low = cu_low.value if cu_low else 0
        for d, inl in walk_vars(s["die"]):
            nm = name_of(d) or "?"
            kind = "param" if d.tag == "DW_TAG_formal_parameter" else "local"
            if inl: kind = "inl_" + kind
            vstats[kind] += 1
            at = d.attributes
            row = dict(fn=s["name"], var=nm, kind=kind)
            if "DW_AT_const_value" in at:
                row["loc"] = "const_value"; vstats[kind + ":const_value"] += 1; var_rows.append(row); continue
            if "DW_AT_location" not in at:
                row["loc"] = "none"; vstats[kind + ":no_location"] += 1; var_rows.append(row); continue
            attr = at["DW_AT_location"]
            try:
                loc = locparser.parse_from_attribute(attr, ver, d)
            except Exception as ex:
                row["loc"] = f"parse_error:{ex!r}"; vstats[kind + ":parse_error"] += 1; var_rows.append(row); continue
            if isinstance(loc, LocationExpr):
                o = [x.op_name for x in expr_parser.parse_expr(loc.loc_expr)]
                row.update(loc="single", ops=o, coverage=1.0)
                for x in o: ops[x] += 1
                vstats[kind + ":single"] += 1
                vstats[kind + ":class:" + loc_class(o)] += 1
            else:
                base = cu_low; covered = 0; classes = collections.Counter(); n = 0
                for e in loc:
                    if isinstance(e, BaseAddressEntry): base = e.base_address; continue
                    if not isinstance(e, LocationEntry): continue
                    b, en = (e.begin_offset, e.end_offset) if e.is_absolute else (e.begin_offset + base, e.end_offset + base)
                    b, en = clr(b), clr(en)
                    for lo, hi in s["ranges"]:
                        covered += max(0, min(en, hi) - max(b, lo))
                    o = [x.op_name for x in expr_parser.parse_expr(e.loc_expr)]
                    for x in o: ops[x] += 1
                    classes[loc_class(o)] += max(0, en - b); n += 1
                row.update(loc="list", entries=n, coverage=round(covered / flen, 3) if flen else 0, classes=dict(classes))
                vstats[kind + ":list"] += 1
                for c in classes: vstats[kind + ":class:" + c] += 1
            var_rows.append(row)
    out["T2"] = dict(var_stats=dict(sorted(vstats.items())), op_counts=dict(sorted(ops.items())),
                     frame_base=dict(fbs), variables=var_rows)

    # ---------- T3 prologue_end ----------
    pe = []
    for cu in dw.iter_CUs():
        lp = dw.line_program_for_CU(cu)
        if lp is None: continue
        rows = []
        for ent in lp.get_entries():
            st = ent.state
            if st is None: continue
            rows.append((clr(st.address), st.line, st.is_stmt, st.prologue_end, st.end_sequence))
        for s in subs:
            if s["cu"].cu_offset != cu.cu_offset: continue
            lo, hi = s["ranges"][0]
            r_in = [r for r in rows if lo <= r[0] < hi and not r[4]]
            pes = sorted(set(r[0] for r in r_in if r[3]))
            addrs = sorted(set(r[0] for r in r_in))
            second = addrs[1] if len(addrs) > 1 else None
            # gdb-like fallback: address of the second distinct line (first address whose line != entry line)
            entry_line = next((r[1] for r in r_in if r[0] == lo), None)
            sec_line = next((r[0] for r in sorted(r_in) if r[1] != entry_line and r[1] != 0), None)
            pe.append(dict(fn=s["name"], low_pc=hex(lo), n_prologue_end=len(pes),
                           first_pe_off=(pes[0] - lo) if pes else None,
                           second_line_off=(sec_line - lo) if sec_line is not None else None,
                           pe_at_entry=bool(pes and pes[0] == lo)))
    out["T3"] = pe
    if len(sys.argv) > 3: json.dump(out, open(sys.argv[3], "w"), indent=1, sort_keys=True, default=str)
    return out


def name_of(die):
    seen = 0
    while die is not None and seen < 4:
        at = die.attributes
        if "DW_AT_name" in at: return at["DW_AT_name"].value.decode()
        nxt = None
        for k in ("DW_AT_abstract_origin", "DW_AT_specification"):
            if k in at: nxt = die.get_DIE_from_attribute(k); break
        die = nxt; seen += 1
    return None


def walk(die):
    for c in die.iter_children():
        yield c
        if c.tag != "DW_TAG_subprogram": yield from walk(c)


def walk_vars(die, inl=False):
    for c in die.iter_children():
        if c.tag in ("DW_TAG_formal_parameter", "DW_TAG_variable"):
            yield c, inl
        elif c.tag == "DW_TAG_lexical_block":
            yield from walk_vars(c, inl)
        elif c.tag == "DW_TAG_inlined_subroutine":
            yield from walk_vars(c, True)


def loc_class(o):
    s = set(o)
    if "DW_OP_entry_value" in s or "DW_OP_GNU_entry_value" in s: c = "entry_value"
    elif "DW_OP_implicit_value" in s or "DW_OP_stack_value" in s: c = "implicit"
    elif "DW_OP_piece" in s or "DW_OP_bit_piece" in s: c = "piece"
    elif o and o[0] == "DW_OP_fbreg" and len(o) == 1: c = "fbreg"
    elif o and o[0].startswith("DW_OP_breg") and len(o) == 1: c = "breg"
    elif o and (o[0].startswith("DW_OP_reg") or o[0] == "DW_OP_regx") and len(o) == 1: c = "reg"
    elif o and o[0] in ("DW_OP_addr", "DW_OP_addrx"): c = "addr"
    elif "DW_OP_call_frame_cfa" in s: c = "cfa"
    else: c = "other:" + "+".join(o)
    return c


if __name__ == "__main__":
    r = main()
    T1 = r["T1"]
    print(json.dumps({k: r[k] for k in ("arch", "symtab_functions", "dwarf_subprograms", "fde_count")}, default=str))
    print("T1", json.dumps({k: v for k, v in T1.items() if k != "reg_rules_at_call_sites"}))
