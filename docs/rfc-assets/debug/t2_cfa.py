#!/usr/bin/env python3
"""T2: classify every (variable, location-range) of dbg.c subprograms by scorability, weighted by
PC bytes, and test whether memory locations can be expressed CFA-relative using only the CFI row at
each PC (same base register as the CFA rule, or DW_OP_call_frame_cfa frame base).
usage: t2_cfa.py <elf> <eh_frame|debug_frame>"""
import sys, collections, json
from elftools.elf.elffile import ELFFile
from elftools.dwarf.callframe import FDE
from elftools.dwarf.dwarf_expr import DWARFExprParser
from elftools.dwarf.locationlists import LocationParser, LocationExpr, LocationEntry, BaseAddressEntry

elf, src = sys.argv[1], sys.argv[2]
f = ELFFile(open(elf, "rb")); mach = f["e_machine"]; arm = mach == "EM_ARM"
clr = (lambda a: a & ~1) if arm else (lambda a: a)
SP = {"EM_X86_64": 7, "EM_386": 4, "EM_AARCH64": 31, "EM_ARM": 13}[mach]
dw = f.get_dwarf_info(relocate_dwarf_sections=False)
ents = dw.EH_CFI_entries() if src == "eh_frame" else dw.CFI_entries()
fdes = []
for e in ents:
    if not isinstance(e, FDE): continue
    lo = clr(e.header["initial_location"]); hi = lo + e.header["address_range"]
    t = e.get_decoded().table
    segs = []
    for i, r in enumerate(t):
        a0 = clr(r["pc"]); a1 = clr(t[i + 1]["pc"]) if i + 1 < len(t) else hi
        segs.append((a0, a1, r["cfa"]))
    fdes.append((lo, hi, segs))
P = DWARFExprParser(dw.structs); LP = LocationParser(dw.location_lists())
out = collections.Counter(); per_var = collections.Counter(); locviews = 0; zero_len = 0


def cfa_segments(b, e):
    for lo, hi, segs in fdes:
        if hi <= b or lo >= e: continue
        for a0, a1, c in segs:
            x0, x1 = max(a0, b), min(a1, e)
            if x1 > x0: yield x0, x1, c


def base_reg(ops, fb_ops):
    """returns ('cfa', None) | ('reg', n) | None for a memory location of form fbreg/bregN [+ deref-free]"""
    o = ops[0]
    if o.op_name == "DW_OP_fbreg":
        if fb_ops and fb_ops[0].op_name == "DW_OP_call_frame_cfa": return ("cfa", None)
        if fb_ops and fb_ops[0].op_name.startswith("DW_OP_reg") and len(fb_ops) == 1:
            return ("reg", int(fb_ops[0].op_name[9:]) if fb_ops[0].op_name != "DW_OP_regx" else fb_ops[0].args[0])
        return ("fb_other", None)
    if o.op_name.startswith("DW_OP_breg") and o.op_name != "DW_OP_bregx": return ("reg", int(o.op_name[10:]))
    return None


for cu in dw.iter_CUs():
    top = cu.get_top_DIE()
    if not top.attributes["DW_AT_name"].value.decode().endswith("dbg.c"): continue
    cu_low = top.attributes.get("DW_AT_low_pc"); cu_low = cu_low.value if cu_low else 0
    for sp in cu.iter_DIEs():
        if sp.tag != "DW_TAG_subprogram": continue
        at = sp.attributes
        if "DW_AT_low_pc" in at:
            lo = at["DW_AT_low_pc"].value; h = at["DW_AT_high_pc"]; hi = h.value if h.form == "DW_FORM_addr" else lo + h.value
            ranges = [(clr(lo), clr(hi))]
        elif "DW_AT_ranges" in at:
            ranges = []
            for r in dw.range_lists().get_range_list_at_offset(at["DW_AT_ranges"].value, cu=cu):
                if hasattr(r, "begin_offset"):
                    b, e = r.begin_offset, r.end_offset
                    if not r.is_absolute: b += cu_low; e += cu_low
                    ranges.append((clr(b), clr(e)))
        else: continue
        fb = at.get("DW_AT_frame_base"); fb_ops = P.parse_expr(fb.value) if fb else None
        stack = [sp]
        vars_ = []
        def walk(d):
            for c in d.iter_children():
                if c.tag in ("DW_TAG_formal_parameter", "DW_TAG_variable"): vars_.append(c)
                elif c.tag == "DW_TAG_lexical_block": walk(c)
        walk(sp)
        flen = sum(h - l for l, h in ranges)
        for v in vars_:
            va = v.attributes
            if "DW_AT_GNU_locviews" in va: locviews += 1
            if "DW_AT_location" not in va:
                out["var:no_location_attr" if "DW_AT_const_value" not in va else "var:const_value"] += 1; continue
            loc = LP.parse_from_attribute(va["DW_AT_location"], cu["version"], v)
            items = []
            if isinstance(loc, LocationExpr):
                items = [(l, h, loc.loc_expr) for l, h in ranges]
            else:
                base = cu_low
                for e in loc:
                    if isinstance(e, BaseAddressEntry): base = e.base_address; continue
                    if not isinstance(e, LocationEntry): continue
                    b, en = (e.begin_offset, e.end_offset) if e.is_absolute else (e.begin_offset + base, e.end_offset + base)
                    if en == b: zero_len += 1
                    items.append((clr(b), clr(en), e.loc_expr))
            for b, e, ex in items:
                # clip to the function's own ranges
                spans = [(max(b, l), min(e, h)) for l, h in ranges if min(e, h) > max(b, l)]
                ops = P.parse_expr(ex); names = [o.op_name for o in ops]
                for x0, x1 in spans:
                    n = x1 - x0
                    if any(o in names for o in ("DW_OP_entry_value", "DW_OP_GNU_entry_value")): out["bytes:entry_value(not_applicable)"] += n
                    elif "DW_OP_stack_value" in names or "DW_OP_implicit_value" in names: out["bytes:implicit/stack_value(not_applicable)"] += n
                    elif "DW_OP_piece" in names: out["bytes:piece(composite)"] += n
                    elif len(ops) == 1 and (names[0].startswith("DW_OP_reg") or names[0] == "DW_OP_regx"): out["bytes:register"] += n
                    elif len(ops) == 1 and (br := base_reg(ops, fb_ops)):
                        kind, reg = br
                        if kind == "cfa": out["bytes:mem:fbreg->call_frame_cfa (CFA-relative directly)"] += n
                        elif kind == "fb_other": out["bytes:mem:fbreg(other frame base)"] += n
                        else:
                            for y0, y1, c in cfa_segments(x0, x1):
                                if c.expr is None and c.reg == reg: out["bytes:mem:reg-based, CFI CFA uses same reg (convertible)"] += y1 - y0
                                elif c.expr is None and c.reg is not None:
                                    out[f"bytes:mem:reg-based, CFI CFA uses other reg (NOT convertible: base {'SP' if reg == SP else 'FP' if reg != SP else reg} vs CFA {'SP' if c.reg == SP else 'FP'})"] += y1 - y0
                                else: out["bytes:mem:CFA expression"] += y1 - y0
                    else: out["bytes:other:" + "+".join(names)] += n
tot = sum(v for k, v in out.items() if k.startswith("bytes:"))
res = {k: (v, f"{100 * v / tot:.1f}%") if k.startswith("bytes:") else v for k, v in sorted(out.items())}
res["vars_with_GNU_locviews"] = locviews; res["zero_length_loclist_entries"] = zero_len
print(json.dumps({"file": elf, **res}))
