//! Type ground truth from DWARF: every function's return class, parameter
//! classes (in order) and local variable classes, keyed by the function's
//! entry (`low_pc`, or the entry of a function with only `DW_AT_ranges`).
//!
//! Locals are `DW_TAG_variable` entries in the function (lexical blocks
//! included, inlined subroutines excluded) that have a location that is not a
//! static address: the variables the compiled code actually holds somewhere.
//! Concrete out-of-line instances read names/types through
//! `DW_AT_abstract_origin`.

use std::borrow::Cow;
use std::collections::HashMap;

use anyhow::Result;
use gimli::{AttributeValue, EndianSlice, RunTimeEndian, UnitOffset};
use object::{Object, ObjectSection};

use crate::types::{Signature, TypeClass};

type R<'a> = EndianSlice<'a, RunTimeEndian>;

/// Every unit of the file, so a reference into another compilation unit
/// (`DW_FORM_ref_addr`: LTO, partial units) can be followed.
struct Cx<'a, 'd> {
    dwarf: &'d gimli::Dwarf<R<'a>>,
    units: Vec<gimli::Unit<R<'a>>>,
}

/// Where a reference attribute points.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ref {
    /// the attribute is absent
    Absent,
    /// (unit index, offset in that unit)
    At(usize, UnitOffset),
    /// present, but in a form or place this reader cannot follow (a type
    /// signature, a supplementary file, an offset in no unit)
    Unresolved,
}

#[derive(Default)]
struct SignatureParts {
    params: Vec<TypeClass>,
    results: Vec<TypeClass>,
    locals: Vec<TypeClass>,
    slots: Vec<(i64, TypeClass)>,
    // An unrecognized result marker must not become a scalar signature.
    ambiguous_role: bool,
    // Go: a direct formal parameter named `.dict` (a generic shape
    // instantiation's dictionary) was listed
    go_dict: bool,
}

impl<'a> Cx<'a, '_> {
    fn resolve(&self, unit: usize, v: Option<AttributeValue<R<'a>>>) -> Ref {
        match v {
            None => Ref::Absent,
            Some(AttributeValue::UnitRef(o)) => Ref::At(unit, o),
            Some(AttributeValue::DebugInfoRef(off)) => self
                .units
                .iter()
                .enumerate()
                .find_map(|(i, u)| off.to_unit_offset(&u.header).map(|o| Ref::At(i, o)))
                .unwrap_or(Ref::Unresolved),
            Some(_) => Ref::Unresolved,
        }
    }

    fn class_of_type(&self, r: Ref, depth: u32) -> TypeClass {
        let (ui, off) = match r {
            // no DW_AT_type: void
            Ref::Absent => return TypeClass::Void,
            // a type exists but could not be read: unknown, never void
            Ref::Unresolved => return TypeClass::Unknown,
            Ref::At(ui, off) => (ui, off),
        };
        if depth > 16 {
            return TypeClass::Unknown;
        }
        let unit = &self.units[ui];
        let Ok(die) = unit.entry(off) else {
            return TypeClass::Unknown;
        };
        let next = || self.resolve(ui, die.attr_value(gimli::DW_AT_type));
        let size = || match die.attr_value(gimli::DW_AT_byte_size) {
            Some(AttributeValue::Udata(n)) => n as u8,
            Some(AttributeValue::Data1(n)) => n,
            Some(AttributeValue::Data2(n)) => n as u8,
            Some(AttributeValue::Data4(n)) => n as u8,
            _ => 0,
        };
        match die.tag() {
            gimli::DW_TAG_typedef
            | gimli::DW_TAG_const_type
            | gimli::DW_TAG_volatile_type
            | gimli::DW_TAG_restrict_type
            | gimli::DW_TAG_atomic_type => self.class_of_type(next(), depth + 1),
            gimli::DW_TAG_pointer_type
            | gimli::DW_TAG_reference_type
            | gimli::DW_TAG_rvalue_reference_type
            | gimli::DW_TAG_ptr_to_member_type
            | gimli::DW_TAG_subroutine_type => TypeClass::Ptr,
            gimli::DW_TAG_array_type => TypeClass::Array,
            gimli::DW_TAG_structure_type | gimli::DW_TAG_union_type | gimli::DW_TAG_class_type => {
                TypeClass::Struct
            }
            gimli::DW_TAG_enumeration_type => TypeClass::Int(size().max(4)),
            gimli::DW_TAG_base_type => {
                let enc = match die.attr_value(gimli::DW_AT_encoding) {
                    Some(AttributeValue::Encoding(e)) => e,
                    _ => return TypeClass::Unknown,
                };
                match enc {
                    gimli::DW_ATE_float => TypeClass::Float(size()),
                    gimli::DW_ATE_boolean => TypeClass::Bool,
                    _ => TypeClass::Int(size()),
                }
            }
            gimli::DW_TAG_unspecified_type => TypeClass::Void,
            _ => TypeClass::Unknown,
        }
    }

    /// The type of an entry, through abstract_origin/specification (which may
    /// lie in another unit) when it has none of its own.
    fn entry_type(&self, unit: usize, off: UnitOffset) -> Ref {
        let (mut ui, mut off) = (unit, off);
        for _ in 0..4 {
            let Ok(d) = self.units[ui].entry(off) else {
                return Ref::Unresolved;
            };
            match self.resolve(ui, d.attr_value(gimli::DW_AT_type)) {
                Ref::Absent => {}
                r => return r,
            }
            let origin = d
                .attr_value(gimli::DW_AT_abstract_origin)
                .or_else(|| d.attr_value(gimli::DW_AT_specification));
            match self.resolve(ui, origin) {
                Ref::At(u, o) => (ui, off) = (u, o),
                // no origin: the entry really has no type
                Ref::Absent => return Ref::Absent,
                Ref::Unresolved => return Ref::Unresolved,
            }
        }
        Ref::Unresolved
    }

    /// Go result markers follow abstract origins just like types. A missing,
    /// malformed or unresolved marker is unknown, not assumed to be an input.
    fn go_result(&self, unit: usize, off: UnitOffset) -> Option<bool> {
        let (mut ui, mut off) = (unit, off);
        for _ in 0..4 {
            let d = self.units[ui].entry(off).ok()?;
            match d.attr_value(gimli::DW_AT_variable_parameter) {
                Some(AttributeValue::Flag(value)) => return Some(value),
                Some(_) => return None,
                None => {}
            }
            match self.resolve(
                ui,
                d.attr_value(gimli::DW_AT_abstract_origin)
                    .or_else(|| d.attr_value(gimli::DW_AT_specification)),
            ) {
                Ref::At(u, o) => {
                    ui = u;
                    off = o;
                }
                _ => return None,
            }
        }
        None
    }

    /// Go's complex and other non-integer base encodings must not accidentally
    /// become scalar integers by the C reader's historical fallback rule.
    fn go_class(&self, r: Ref, depth: u32) -> TypeClass {
        let Ref::At(ui, off) = r else {
            return TypeClass::Unknown;
        };
        if depth > 16 {
            return TypeClass::Unknown;
        }
        let Ok(d) = self.units[ui].entry(off) else {
            return TypeClass::Unknown;
        };
        match d.tag() {
            gimli::DW_TAG_typedef
            | gimli::DW_TAG_const_type
            | gimli::DW_TAG_volatile_type
            | gimli::DW_TAG_restrict_type
            | gimli::DW_TAG_atomic_type => {
                self.go_class(self.resolve(ui, d.attr_value(gimli::DW_AT_type)), depth + 1)
            }
            gimli::DW_TAG_base_type => match d.attr_value(gimli::DW_AT_encoding) {
                Some(AttributeValue::Encoding(
                    gimli::DW_ATE_signed
                    | gimli::DW_ATE_unsigned
                    | gimli::DW_ATE_signed_char
                    | gimli::DW_ATE_unsigned_char
                    | gimli::DW_ATE_float
                    | gimli::DW_ATE_boolean,
                )) => self.class_of_type(r, depth),
                _ => TypeClass::Unknown,
            },
            gimli::DW_TAG_subroutine_type => TypeClass::Unknown,
            _ => self.class_of_type(r, depth),
        }
    }

    /// Does the variable live somewhere at run time? A location list counts
    /// only when it has at least one entry (DWARF 4 `.debug_loc` offsets and
    /// DWARF 5 `DW_FORM_loclistx` / `DW_FORM_sec_offset` alike).
    fn has_runtime_location(
        &self,
        unit: usize,
        die: &gimli::DebuggingInformationEntry<R<'a>>,
    ) -> bool {
        match die.attr_value(gimli::DW_AT_location) {
            None => false,
            // an expression that starts with DW_OP_addr (0x03) is a static
            Some(AttributeValue::Exprloc(e)) => {
                e.0.slice().first() != Some(&0x03) && !e.0.is_empty()
            }
            Some(v) => match self.dwarf.attr_locations(&self.units[unit], v) {
                Ok(Some(mut it)) => matches!(it.next(), Ok(Some(_))),
                // a location attribute this reader cannot decode: keep the variable
                Ok(None) | Err(_) => true,
            },
        }
    }

    fn collect(
        &self,
        unit: usize,
        node: gimli::EntriesTreeNode<'_, '_, R<'a>>,
        direct: bool,
        go: bool,
        parts: &mut SignatureParts,
    ) -> gimli::Result<()> {
        let mut ch = node.children();
        while let Some(c) = ch.next()? {
            let d = c.entry().clone();
            match d.tag() {
                gimli::DW_TAG_formal_parameter if direct => {
                    let r = self.entry_type(unit, d.offset());
                    if go {
                        let class = self.go_class(r, 0);
                        if self
                            .chained_string(unit, d.offset(), &[gimli::DW_AT_name])
                            .as_deref()
                            == Some(".dict")
                        {
                            parts.go_dict = true;
                        }
                        match self.go_result(unit, d.offset()) {
                            Some(true) => parts.results.push(class),
                            Some(false) => parts.params.push(class),
                            None => parts.ambiguous_role = true,
                        }
                    } else {
                        parts.params.push(self.class_of_type(r, 0));
                    }
                }
                gimli::DW_TAG_variable => {
                    if self.has_runtime_location(unit, &d) {
                        let r = self.entry_type(unit, d.offset());
                        let class = if go {
                            self.go_class(r, 0)
                        } else {
                            self.class_of_type(r, 0)
                        };
                        if let Some(off) = fbreg(&d) {
                            parts.slots.push((off, class.clone()));
                        }
                        parts.locals.push(class);
                    }
                }
                gimli::DW_TAG_lexical_block => self.collect(unit, c, false, go, parts)?,
                _ => {} // inlined subroutines and nested types are not this function's variables
            }
        }
        Ok(())
    }
}

/// The frame-base offset of a variable whose location is a single
/// `DW_OP_fbreg <sleb128>` expression.
fn fbreg(die: &gimli::DebuggingInformationEntry<R<'_>>) -> Option<i64> {
    let Some(AttributeValue::Exprloc(e)) = die.attr_value(gimli::DW_AT_location) else {
        return None;
    };
    let b = e.0.slice();
    if b.first() != Some(&0x91) {
        return None;
    }
    let (mut v, mut shift, mut i) = (0i64, 0u32, 1usize);
    loop {
        let byte = *b.get(i)?;
        v |= i64::from(byte & 0x7f) << shift;
        shift += 7;
        i += 1;
        if byte & 0x80 == 0 {
            if shift < 64 && byte & 0x40 != 0 {
                v |= -1i64 << shift;
            }
            break;
        }
        if shift >= 63 {
            return None;
        }
    }
    // only a bare fbreg: anything after it computes another address
    (i == b.len()).then_some(v)
}

/// entry -> every address range of the function ([`ranges`]).
pub type Ranges = HashMap<u64, Vec<(u64, u64)>>;

/// entry -> every address range of the function, for every subprogram with
/// code: what the instruction-start index of a function covers
/// (`evidence::starts_in`), and what the boundary track's truth is built from
/// (`boundaries::truth`). The ranges are sorted, non-empty, with overlapping
/// and adjacent ones merged ([`normalize_ranges`]); [`entry_part`] picks the
/// one that holds the entry.
///
/// A DIE with `low_pc` and `high_pc` is the one range `[low_pc, high_pc)`, as
/// before. A function split into a hot and a cold part has `DW_AT_ranges` and
/// no `low_pc`: it is keyed by its entry as [`subprograms`] reads it, and has
/// every range of its list, hot and cold parts alike (FreshBench M2-D18, owner
/// decision 2026-12-04). Before, its index ended with the part that holds the
/// entry and evidence that maps into its cold part was dropped, the same for
/// every tool; before #117 it had no entry here at all, and its index ran from
/// the entry to the end of the section, through every function after it. The
/// key is the entry, so the identity and the signature of a split function
/// stay where they were. A `low_pc` DIE keeps its key when a split one has the
/// same entry.
pub fn ranges(data: &[u8]) -> Result<Ranges> {
    ranges_in(&object::File::parse(data)?)
}

pub(crate) fn ranges_in(file: &object::File<'_>) -> Result<Ranges> {
    with_dwarf(file, ranges_from)
}

/// Load (and decompress) each DWARF section only once for multiple queries.
pub(crate) fn with_dwarf<T>(
    file: &object::File<'_>,
    query: impl FnOnce(&gimli::Dwarf<R<'_>>) -> Result<T>,
) -> Result<T> {
    let endian = if file.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let load = |id: gimli::SectionId| -> Result<Cow<[u8]>, object::Error> {
        match file.section_by_name(id.name()) {
            Some(s) => s.uncompressed_data(),
            None => Ok(Cow::Borrowed(&[][..])),
        }
    };
    let owned = gimli::DwarfSections::load(load)?;
    let dwarf = owned.borrow(|s| EndianSlice::new(s, endian));
    query(&dwarf)
}

pub(crate) fn ranges_from(dwarf: &gimli::Dwarf<R<'_>>) -> Result<Ranges> {
    let mut out = HashMap::new();
    let mut split = Vec::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next()? {
        let unit = dwarf.unit(header)?;
        let u = unit.unit_ref(dwarf);
        let mut cursor = unit.entries();
        while let Some(die) = cursor.next_dfs()? {
            if die.tag() != gimli::DW_TAG_subprogram {
                continue;
            }
            let Some(lv) = die.attr_value(gimli::DW_AT_low_pc) else {
                // no low_pc: a function with only a range list (hot/cold)
                if let Some(c) = code_of(dwarf, &unit, die)? {
                    let parts = normalize_ranges(c.listed);
                    if entry_part(c.entry, &parts).is_some() {
                        split.push((c.entry, parts));
                    }
                }
                continue;
            };
            let Ok(Some(low)) = u.attr_address(lv) else {
                continue;
            };
            let high = match die.attr_value(gimli::DW_AT_high_pc) {
                Some(AttributeValue::Udata(n)) => Some(low + n),
                Some(v) => u.attr_address(v).ok().flatten(),
                None => None,
            };
            if let Some(h) = high {
                out.insert(low, vec![(low, h)]);
            }
        }
    }
    for (entry, parts) in split {
        out.entry(entry).or_insert(parts);
    }
    Ok(out)
}

/// The range of `parts` that holds `entry`: where a function is entered and
/// runs on from (a split function's hot part). None when no range holds it.
pub fn entry_part(entry: u64, parts: &[(u64, u64)]) -> Option<(u64, u64)> {
    parts
        .iter()
        .copied()
        .find(|&(a, b)| a <= entry && entry < b)
}

/// The entry address of a function: `low_pc`, else `DW_AT_entry_pc`, else
/// the first non-empty range *listed* (DWARF 5, 2.18). A function split into
/// hot and cold parts lists the hot one first, which is not the lowest
/// address, so the sorted ranges are not where the entry is.
pub fn entry_of(low: Option<u64>, entry_pc: Option<u64>, listed: &[(u64, u64)]) -> Option<u64> {
    low.or(entry_pc)
        .or_else(|| listed.iter().find(|(a, b)| a < b).map(|(a, _)| *a))
}

/// Where a subprogram DIE's code is.
struct DieCode {
    /// `DW_AT_low_pc`, when the DIE has one
    low_pc: Option<u64>,
    /// `low_pc`; else `DW_AT_entry_pc` as an address; else the first address
    /// of the first range listed (DWARF 5, 2.18): a split function lists its
    /// hot part first, which need not be its lowest address
    entry: u64,
    /// the ranges as listed
    listed: Vec<(u64, u64)>,
}

/// The code of a subprogram DIE: None when it has neither `DW_AT_low_pc` nor
/// `DW_AT_ranges`, or no address to enter it at.
fn code_of<'a>(
    dwarf: &gimli::Dwarf<R<'a>>,
    unit: &gimli::Unit<R<'a>>,
    die: &gimli::DebuggingInformationEntry<R<'a>>,
) -> gimli::Result<Option<DieCode>> {
    let has_low = die.attr_value(gimli::DW_AT_low_pc).is_some();
    if !has_low && die.attr_value(gimli::DW_AT_ranges).is_none() {
        return Ok(None);
    }
    let u = unit.unit_ref(dwarf);
    let mut listed = Vec::new();
    let mut it = dwarf.die_ranges(unit, die)?;
    while let Some(r) = it.next()? {
        listed.push((r.begin, r.end));
    }
    let low_pc = match die.attr_value(gimli::DW_AT_low_pc) {
        Some(v) => u.attr_address(v).ok().flatten(),
        None => None,
    };
    let entry_pc = match die.attr_value(gimli::DW_AT_entry_pc) {
        Some(v @ AttributeValue::Addr(_)) | Some(v @ AttributeValue::DebugAddrIndex(_)) => {
            u.attr_address(v).ok().flatten()
        }
        _ => None,
    };
    let Some(entry) = entry_of(low_pc, entry_pc, &listed) else {
        return Ok(None);
    };
    Ok(Some(DieCode {
        low_pc,
        entry,
        listed,
    }))
}

/// A subprogram DIE that has code: where it is and what it is called.
///
/// One DIE is one definition. Two names at one address, the same name in two
/// compilation units, a function and its `.isra`/`.constprop`/`.part` clones,
/// a function and its cold fragment: each of these is told apart by the DIE
/// (and its compilation unit), which `low_pc` and the name alone cannot do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subprogram {
    /// offset of the DIE in `.debug_info` (uncompressed section)
    pub die_offset: u64,
    /// offset of its unit's header in `.debug_info`
    pub cu_offset: u64,
    /// `DW_AT_name` of the unit's root DIE
    pub cu_name: String,
    /// `DW_AT_name`, through `DW_AT_abstract_origin` / `DW_AT_specification`
    pub name: Option<String>,
    /// `DW_AT_linkage_name`, through the same chain
    pub linkage_name: Option<String>,
    /// `.debug_info` offset of the DIE this one is an instance or definition of
    /// (`DW_AT_abstract_origin`, else `DW_AT_specification`): a clone and the
    /// function it was cloned from share it
    pub origin: Option<u64>,
    /// `DW_AT_low_pc`, when the DIE has one
    pub low_pc: Option<u64>,
    /// the entry address: `DW_AT_low_pc`; else `DW_AT_entry_pc` as an address;
    /// else the first address of the first range listed (DWARF 5, 2.18)
    pub entry: u64,
    /// every address range of the function (`DW_AT_low_pc`/`DW_AT_high_pc`, or
    /// the full `DW_AT_ranges` list, hot and cold parts alike): sorted,
    /// non-empty, overlapping and adjacent ranges merged
    pub ranges: Vec<(u64, u64)>,
}

/// Sort, drop empty ranges, merge overlapping and adjacent ones.
pub fn normalize_ranges(mut v: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    v.retain(|(a, b)| a < b);
    v.sort_unstable();
    let mut out: Vec<(u64, u64)> = Vec::with_capacity(v.len());
    for (a, b) in v {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

impl<'a> Cx<'a, '_> {
    /// A string attribute of an entry, following `DW_AT_abstract_origin` and
    /// `DW_AT_specification` (also across units) when the entry has none.
    fn chained_string(
        &self,
        unit: usize,
        off: UnitOffset,
        attrs: &[gimli::DwAt],
    ) -> Option<String> {
        let (mut ui, mut off) = (unit, off);
        for _ in 0..8 {
            let d = self.units[ui].entry(off).ok()?;
            for at in attrs {
                if let Some(v) = d.attr_value(*at) {
                    let u = self.units[ui].unit_ref(self.dwarf);
                    if let Ok(s) = u.attr_string(v) {
                        let s = s.to_string_lossy();
                        if !s.is_empty() {
                            return Some(s.into_owned());
                        }
                    }
                }
            }
            match self.origin_of(ui, &d) {
                Ref::At(u, o) => (ui, off) = (u, o),
                _ => return None,
            }
        }
        None
    }

    fn origin_of(&self, unit: usize, d: &gimli::DebuggingInformationEntry<R<'a>>) -> Ref {
        let origin = d
            .attr_value(gimli::DW_AT_abstract_origin)
            .or_else(|| d.attr_value(gimli::DW_AT_specification));
        self.resolve(unit, origin)
    }
}

/// Every subprogram DIE with code in the binary, in `.debug_info` order.
///
/// A DIE has code when it has `DW_AT_low_pc` or `DW_AT_ranges`: unlike
/// [`ranges`], which keeps only `low_pc` + `high_pc`, a function split into a
/// hot and a cold part (one DIE, `DW_AT_ranges`) is returned with all of its
/// ranges.
pub fn subprograms(data: &[u8]) -> Result<Vec<Subprogram>> {
    with_dwarf(&object::File::parse(data)?, subprograms_from)
}

pub(crate) fn subprograms_from(dwarf: &gimli::Dwarf<R<'_>>) -> Result<Vec<Subprogram>> {
    let mut all = Vec::new();
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        all.push(dwarf.unit(header)?);
    }
    let cx = Cx { dwarf, units: all };
    let mut out = Vec::new();
    for (ui, unit) in cx.units.iter().enumerate() {
        let u = unit.unit_ref(dwarf);
        let cu_offset = unit.header.offset().0 as u64;
        let mut cu_name = String::new();
        let mut cursor = unit.entries();
        let mut first = true;
        while let Some(die) = cursor.next_dfs()? {
            if first {
                first = false;
                if let Some(n) = die.attr_value(gimli::DW_AT_name) {
                    if let Ok(s) = u.attr_string(n) {
                        cu_name = s.to_string_lossy().into_owned();
                    }
                }
            }
            if die.tag() != gimli::DW_TAG_subprogram {
                continue;
            }
            let Some(DieCode {
                low_pc,
                entry,
                listed,
            }) = code_of(dwarf, unit, die)?
            else {
                continue;
            };
            let ranges = normalize_ranges(listed);
            if ranges.is_empty() {
                continue;
            }
            let origin = match cx.origin_of(ui, die) {
                Ref::At(u, o) => Some(cx.units[u].header.offset().0 as u64 + o.0 as u64),
                _ => None,
            };
            let die_offset = cu_offset + die.offset().0 as u64;
            out.push(Subprogram {
                die_offset,
                cu_offset,
                cu_name: cu_name.clone(),
                name: cx.chained_string(ui, die.offset(), &[gimli::DW_AT_name]),
                linkage_name: cx.chained_string(
                    ui,
                    die.offset(),
                    &[gimli::DW_AT_linkage_name, gimli::DW_AT_MIPS_linkage_name],
                ),
                origin,
                low_pc,
                entry,
                ranges,
            });
        }
    }
    Ok(out)
}

/// entry -> signature, for every subprogram with code in the binary.
///
/// The key is the entry as [`subprograms`] reads it, so a function split into
/// a hot and a cold part (`DW_AT_ranges`, no `low_pc`) has its signature like
/// any other. Several DIEs can have one entry (identical code folding, an
/// alias with a DIE of its own); when their signatures differ the entry has
/// none, because the address cannot say which one a target is. Before, the
/// last DIE in `.debug_info` won, and a target could be scored against
/// another function's types.
pub fn signatures(data: &[u8]) -> Result<HashMap<u64, Signature>> {
    let file = object::File::parse(data)?;
    with_dwarf(&file, |dwarf| signatures_from(dwarf, file.architecture()))
}

pub(crate) fn signatures_from(
    dwarf: &gimli::Dwarf<R<'_>>,
    architecture: object::Architecture,
) -> Result<HashMap<u64, Signature>> {
    let mut all = Vec::new();
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        all.push(dwarf.unit(header)?);
    }
    let cx = Cx { dwarf, units: all };
    let mut found = Vec::new();
    for (ui, unit) in cx.units.iter().enumerate() {
        let mut subprograms = Vec::new();
        let mut cursor = unit.entries();
        let mut go = false;
        let mut known_go_abi = false;
        if let Some(root) = cursor.next_dfs()? {
            go = matches!(
                root.attr_value(gimli::DW_AT_language),
                Some(AttributeValue::Language(gimli::DW_LANG_Go))
            );
            if go {
                let u = unit.unit_ref(dwarf);
                known_go_abi = matches!(
                    architecture,
                    object::Architecture::X86_64 | object::Architecture::Aarch64
                ) && root
                    .attr_value(gimli::DW_AT_producer)
                    .and_then(|p| u.attr_string(p).ok())
                    .is_some_and(|p| {
                        let p = p.to_string_lossy();
                        p.starts_with("Go cmd/compile go")
                            && p.split_whitespace().any(|v| v == "regabi")
                    });
            }
        }
        while let Some(die) = cursor.next_dfs()? {
            if die.tag() != gimli::DW_TAG_subprogram {
                continue;
            }
            if let Some(c) = code_of(dwarf, unit, die)? {
                subprograms.push((c.entry, die.offset()));
            }
        }
        for (entry, off) in subprograms {
            let mut parts = SignatureParts::default();
            let mut tree = unit.entries_tree(Some(off))?;
            cx.collect(ui, tree.root()?, true, go, &mut parts)?;
            let ret = if go {
                // A generic shape instantiation (`pkg.f[go.shape.int]`) takes
                // its dictionary as the first ABI argument (amd64: AX), but an
                // optimised build's DWARF does not list `.dict`, even when the
                // body reads it (go1.25.5 gc-default, x86-64 and AArch64;
                // gc-Nl lists it). The listed parameters are then not the
                // ABI's, position by position: the signature is incomplete,
                // and no dictionary parameter is invented in its place.
                let shape_without_dict = !parts.go_dict
                    && cx
                        .chained_string(ui, off, &[gimli::DW_AT_name])
                        .is_some_and(|n| n.contains("[go.shape."));
                // Signature currently represents a single C-like return.
                // Multi-result and unresolved roles cannot be compared by it.
                if parts.ambiguous_role || !known_go_abi || shape_without_dict {
                    TypeClass::Unknown
                } else {
                    match parts.results.as_slice() {
                        [] => TypeClass::Void,
                        [one] => one.clone(),
                        _ => TypeClass::Unknown,
                    }
                }
            } else {
                cx.class_of_type(cx.entry_type(ui, off), 0)
            };
            parts.locals.sort();
            parts.slots.sort();
            found.push((
                entry,
                Signature {
                    ret: Some(ret),
                    params: parts.params,
                    locals: parts.locals,
                    local_slots: parts.slots,
                },
            ));
        }
    }
    Ok(by_entry(found))
}

/// One signature per entry: the DIEs' own when they agree, none when two DIEs
/// at one entry disagree.
fn by_entry(found: Vec<(u64, Signature)>) -> HashMap<u64, Signature> {
    let mut out: HashMap<u64, Signature> = HashMap::new();
    let mut ambiguous = std::collections::HashSet::new();
    for (entry, sig) in found {
        match out.get(&entry) {
            Some(have) if *have != sig => {
                ambiguous.insert(entry);
            }
            Some(_) => {}
            None => {
                out.insert(entry, sig);
            }
        }
    }
    for e in ambiguous {
        out.remove(&e);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boundary track reads [`ranges`]: a split function is the project's
    /// own there, from its entry to the end of its hot part, like any DWARF
    /// function (before #117, only its symbol listed it, as runtime code), and
    /// its parts are the ranges the instruction index covers. Its cold part is
    /// a piece of it, not a function: `split.cold`'s symbol no longer makes it
    /// a true start (M2-D18).
    #[test]
    fn a_split_function_is_a_project_function_of_the_boundary_truth() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/clones/clones-x86_64.elf"
        ))
        .unwrap();
        let truth = crate::boundaries::truth(&data).unwrap();
        let at = |a: u64| truth.iter().find(|f| f.start == a).unwrap();
        let split = subprograms(&data)
            .unwrap()
            .into_iter()
            .find(|s| s.name.as_deref() == Some("split"))
            .unwrap();
        let hot = split.ranges.iter().find(|r| r.0 == split.entry).unwrap();
        let f = at(split.entry);
        assert!(f.project, "{f:?}");
        assert_eq!(f.end, hot.1);
        assert_eq!(f.parts, split.ranges);
        let cold = split.ranges.iter().find(|r| r.0 != split.entry).unwrap();
        // the symbol table names the cold part as a function of its own
        let syms = crate::identity::function_symbols(&data).unwrap();
        assert_eq!(syms[&cold.0], ["split.cold"]);
        assert!(truth.iter().all(|f| f.start != cold.0), "{truth:?}");
        // the functions around it are still there: rare before, main after
        assert!(at(0x401000).project && at(0x401040).project);
        // the instruction index covers the same parts
        let st = crate::evidence::starts_in(
            &data,
            "x86_64",
            split.entry,
            ranges(&data).unwrap().get(&split.entry).map(Vec::as_slice),
        )
        .unwrap();
        assert_eq!(st.parts(), f.parts.as_slice());
    }

    /// Two DIEs at one entry (folded functions, an alias with a DIE of its
    /// own): the address cannot say which a target is, so a disagreement
    /// leaves the entry without a signature instead of the last DIE's.
    #[test]
    fn an_entry_whose_dies_disagree_has_no_signature() {
        let sig = |ret: TypeClass| Signature {
            ret: Some(ret),
            ..Default::default()
        };
        let m = by_entry(vec![
            (0x10, sig(TypeClass::Int(8))),
            (0x10, sig(TypeClass::Ptr)),
            (0x20, sig(TypeClass::Int(4))),
            (0x20, sig(TypeClass::Int(4))),
            (0x30, sig(TypeClass::Void)),
        ]);
        assert_eq!(m.get(&0x10), None);
        assert_eq!(m.get(&0x20), Some(&sig(TypeClass::Int(4))));
        assert_eq!(m.get(&0x30), Some(&sig(TypeClass::Void)));
    }

    /// `split` of `tests/fixtures/clones` is a real gcc hot/cold split: one DIE
    /// with `DW_AT_ranges` and no `low_pc`. Its types and its instruction
    /// index are keyed by its entry like any function's, and the index covers
    /// every part of it (M2-D18): its hot part, which holds the entry, and its
    /// cold part, not the end of the section.
    #[test]
    fn a_split_function_has_a_signature_and_an_index_of_every_part() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/clones/clones-x86_64.elf"
        ))
        .unwrap();
        let split = subprograms(&data)
            .unwrap()
            .into_iter()
            .find(|s| s.name.as_deref() == Some("split"))
            .unwrap();
        assert_eq!(split.low_pc, None);
        assert_eq!(split.ranges.len(), 2);
        let hot = *split
            .ranges
            .iter()
            .find(|(a, _)| *a == split.entry)
            .expect("a part starts at the entry");
        let parts = ranges(&data).unwrap()[&split.entry].clone();
        assert_eq!(parts, split.ranges);
        assert_eq!(entry_part(split.entry, &parts), Some(hot));
        let sig = signatures(&data).unwrap();
        let sig = sig.get(&split.entry).expect("a signature at the entry");
        assert_eq!(sig.ret, Some(TypeClass::Int(4)));
        assert_eq!(sig.params, [TypeClass::Int(4), TypeClass::Int(4)]);
    }

    /// Linux only: compile a small function with cc -g and read its signature back.
    #[cfg(target_os = "linux")]
    #[test]
    fn signature_from_elf() {
        use std::process::Command;
        if Command::new("cc").arg("--version").output().is_err() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.c");
        std::fs::write(&src, "typedef unsigned long ul;\nstruct s { int a; };\nstatic int keep;\n\
            double f(const char *p, ul n, struct s v) { int i = (int)n; char buf[8]; buf[0] = p[i]; keep = buf[0] + v.a; return (double)i; }\n\
            int main(void) { struct s v = {1}; return (int)f(\"x\", 1, v); }\n").unwrap();
        let bin = d.path().join("a.out");
        assert!(Command::new("cc")
            .args(["-g", "-O0"])
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .status()
            .unwrap()
            .success());
        let data = std::fs::read(&bin).unwrap();
        let sigs = signatures(&data).unwrap();
        let f = sigs.values().find(|s| s.params.len() == 3).expect("f");
        assert_eq!(f.ret, Some(TypeClass::Float(8)));
        assert_eq!(
            f.params,
            [TypeClass::Ptr, TypeClass::Int(8), TypeClass::Struct]
        );
        assert_eq!(f.locals, [TypeClass::Int(4), TypeClass::Array]);
    }
}
