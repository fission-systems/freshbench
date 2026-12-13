//! D2: declared object layout, independently read from C DWARF.
use std::{borrow::Cow, collections::BTreeSet};

use anyhow::Result;
use gimli::{AttributeValue, EndianSlice, RunTimeEndian, UnitOffset};
use object::{Object, ObjectSection};
use serde::{Deserialize, Serialize};

type R<'a> = EndianSlice<'a, RunTimeEndian>;
const DEPTH: usize = 8;
const NODES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Layout {
    Integer { bits: u64, signed: bool },
    Array { count: u64, element: Box<Layout> },
    Struct { bits: u64, fields: Vec<Field> },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub offset_bits: u64,
    pub layout: Layout,
}

impl Layout {
    // Normalise order but reject contradictory or partial field declarations.
    fn validate(&mut self, depth: usize, budget: &mut usize) -> Option<u64> {
        if depth > DEPTH || *budget == 0 {
            return None;
        }
        *budget -= 1;
        match self {
            Self::Integer { bits, .. } => matches!(bits, 8 | 16 | 32 | 64).then_some(*bits),
            Self::Array { count, element } => {
                if *count == 0 {
                    return None;
                }
                element.validate(depth + 1, budget)?.checked_mul(*count)
            }
            Self::Struct { bits, fields } => {
                if *bits == 0 || *bits % 8 != 0 || fields.is_empty() || fields.len() > NODES {
                    return None;
                }
                fields.sort_by_key(|f| f.offset_bits);
                let mut end = 0;
                for field in fields {
                    if field.offset_bits % 8 != 0 || field.offset_bits < end {
                        return None;
                    }
                    end = field
                        .offset_bits
                        .checked_add(field.layout.validate(depth + 1, budget)?)?;
                    if end > *bits {
                        return None;
                    }
                }
                Some(*bits)
            }
        }
    }
}

fn number(d: &gimli::DebuggingInformationEntry<R<'_>>, a: gimli::DwAt) -> Option<u64> {
    d.attr_value(a)?.udata_value()
}
/// A DIE: index into `Types::units`, and its offset there.
type Die = (usize, UnitOffset);

/// The units type references may reach. `units[0]` is the subprogram's own. Only
/// Go has more: its linker refers to types in other units by DW_FORM_ref_addr.
struct Types<'a> {
    units: Vec<gimli::Unit<R<'a>>>,
}

impl<'a> Types<'a> {
    fn entry(&self, (unit, off): Die) -> Option<gimli::DebuggingInformationEntry<R<'a>>> {
        self.units[unit].entry(off).ok()
    }
    /// The DW_AT_type of `d`, which lives in `unit`.
    fn reference(&self, unit: usize, d: &gimli::DebuggingInformationEntry<R<'a>>) -> Option<Die> {
        match d.attr_value(gimli::DW_AT_type)? {
            AttributeValue::UnitRef(off) => Some((unit, off)),
            AttributeValue::DebugInfoRef(off) => self
                .units
                .iter()
                .enumerate()
                .skip(1)
                .find_map(|(i, u)| Some((i, off.to_unit_offset(&u.header)?))),
            _ => None,
        }
    }
}
fn bytes(d: &gimli::DebuggingInformationEntry<R<'_>>) -> Option<u64> {
    number(d, gimli::DW_AT_byte_size)?.checked_mul(8)
}
fn has(d: &gimli::DebuggingInformationEntry<R<'_>>, attrs: &[gimli::DwAt]) -> bool {
    attrs.iter().any(|a| d.attr_value(*a).is_some())
}

fn resolve(types: &Types<'_>, mut at: Die) -> Option<Die> {
    for _ in 0..DEPTH {
        let d = types.entry(at)?;
        if matches!(
            d.tag(),
            gimli::DW_TAG_typedef
                | gimli::DW_TAG_const_type
                | gimli::DW_TAG_volatile_type
                | gimli::DW_TAG_restrict_type
        ) {
            at = types.reference(at.0, &d)?;
        } else {
            return Some(at);
        }
    }
    None
}

fn layout(types: &Types<'_>, at: Die, depth: usize, budget: &mut usize) -> Option<Layout> {
    if depth > DEPTH || *budget == 0 {
        return None;
    }
    *budget -= 1;
    let at = resolve(types, at)?;
    let (unit, off) = at;
    let d = types.entry(at)?;
    if has(
        &d,
        &[
            gimli::DW_AT_declaration,
            gimli::DW_AT_bit_size,
            gimli::DW_AT_bit_offset,
            gimli::DW_AT_data_bit_offset,
        ],
    ) {
        return None;
    }
    match d.tag() {
        gimli::DW_TAG_base_type => {
            let signed = match d.attr_value(gimli::DW_AT_encoding)? {
                AttributeValue::Encoding(gimli::DW_ATE_signed | gimli::DW_ATE_signed_char) => true,
                AttributeValue::Encoding(gimli::DW_ATE_unsigned | gimli::DW_ATE_unsigned_char) => {
                    false
                }
                _ => return None,
            };
            Some(Layout::Integer {
                bits: bytes(&d)?,
                signed,
            })
        }
        gimli::DW_TAG_structure_type => {
            let bits = bytes(&d)?;
            let mut tree = types.units[unit].entries_tree(Some(off)).ok()?;
            let mut children = tree.root().ok()?.children();
            let mut fields = Vec::new();
            while let Some(c) = children.next().ok()? {
                let m = c.entry();
                if m.tag() != gimli::DW_TAG_member
                    || has(
                        m,
                        &[
                            gimli::DW_AT_bit_size,
                            gimli::DW_AT_bit_offset,
                            gimli::DW_AT_data_bit_offset,
                            gimli::DW_AT_byte_size,
                            gimli::DW_AT_declaration,
                        ],
                    )
                {
                    return None;
                }
                fields.push(Field {
                    offset_bits: number(m, gimli::DW_AT_data_member_location)?.checked_mul(8)?,
                    layout: layout(types, types.reference(unit, m)?, depth + 1, budget)?,
                });
            }
            Some(Layout::Struct { bits, fields })
        }
        gimli::DW_TAG_array_type => {
            if has(
                &d,
                &[
                    gimli::DW_AT_byte_stride,
                    gimli::DW_AT_bit_stride,
                    gimli::DW_AT_ordering,
                ],
            ) {
                return None;
            }
            let mut tree = types.units[unit].entries_tree(Some(off)).ok()?;
            let mut children = tree.root().ok()?.children();
            let c = children.next().ok()??;
            let sub = c.entry();
            if sub.tag() != gimli::DW_TAG_subrange_type
                || has(sub, &[gimli::DW_AT_byte_stride, gimli::DW_AT_bit_stride])
            {
                return None;
            }
            if sub.attr_value(gimli::DW_AT_lower_bound).is_some()
                && number(sub, gimli::DW_AT_lower_bound) != Some(0)
            {
                return None;
            }
            let count = if sub.attr_value(gimli::DW_AT_count).is_some() {
                if sub.attr_value(gimli::DW_AT_upper_bound).is_some() {
                    return None;
                }
                number(sub, gimli::DW_AT_count)?
            } else {
                number(sub, gimli::DW_AT_upper_bound)?.checked_add(1)?
            };
            if children.next().ok()?.is_some() {
                return None;
            } // one rank only
            let mut arr = Layout::Array {
                count,
                element: Box::new(layout(
                    types,
                    types.reference(unit, &d)?,
                    depth + 1,
                    budget,
                )?),
            };
            let calculated = arr.validate(0, &mut { NODES })?;
            if d.attr_value(gimli::DW_AT_byte_size).is_some() && bytes(&d) != Some(calculated) {
                return None;
            }
            Some(arr)
        }
        _ => None,
    }
}

#[derive(Debug, Serialize)]
pub struct Truth {
    pub binary_sha256: String,
    pub entry: u64,
    pub die_offset: u64,
    pub pointer_bits: u64,
    pub layout: Layout,
    pub ranges: Vec<(u64, u64)>,
}

fn truth(data: &[u8], entry: u64) -> Result<Option<Truth>> {
    truth_for(data, entry, false, None)
}

fn truth_for(
    data: &[u8],
    entry: u64,
    cpp: bool,
    go_version: Option<&str>,
) -> Result<Option<Truth>> {
    let file = object::File::parse(data)?;
    if file.format() != object::BinaryFormat::Elf
        || !file.is_little_endian()
        || !matches!(
            file.kind(),
            object::ObjectKind::Executable | object::ObjectKind::Dynamic
        )
    {
        return Ok(None);
    }
    let pointer_bits = match file.architecture() {
        object::Architecture::X86_64 => 64,
        object::Architecture::I386 => 32,
        _ => return Ok(None),
    };
    let subs = crate::dwarf::subprograms(data)?;
    let mut matched = subs.iter().filter(|s| s.entry == entry);
    let Some(target) = matched.next() else {
        return Ok(None);
    };
    if matched.next().is_some() || target.origin.is_some() {
        return Ok(None);
    }
    let owned = gimli::DwarfSections::load(
        |id: gimli::SectionId| -> Result<Cow<'_, [u8]>, object::Error> {
            match file.section_by_name(id.name()) {
                Some(s) => s.uncompressed_data(),
                None => Ok(Cow::Borrowed(&[])),
            }
        },
    )?;
    let dwarf = owned.borrow(|s| EndianSlice::new(s, RunTimeEndian::Little));
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        if header.offset().0 as u64 != target.cu_offset {
            continue;
        }
        if u64::from(header.address_size()) * 8 != pointer_bits {
            return Ok(None);
        }
        let unit = dwarf.unit(header)?;
        let mut cursor = unit.entries();
        let Some(cu) = cursor.next_dfs()? else {
            return Ok(None);
        };
        let language = cu.attr_value(gimli::DW_AT_language);
        let supported = if let Some(version) = go_version {
            // Scope to the independently recorded Go compiler version and
            // the register ABI used by the M3 pilot, never infer from names.
            pointer_bits == 64
                && matches!(language, Some(AttributeValue::Language(gimli::DW_LANG_Go)))
                && version == "go1.27.4"
                && cu
                    .attr_value(gimli::DW_AT_producer)
                    .and_then(|p| unit.unit_ref(&dwarf).attr_string(p).ok())
                    .is_some_and(|p| {
                        // "Go cmd/compile go1.27.4; <flags> regabi"
                        p.to_string_lossy()
                            .split_once(';')
                            .is_some_and(|(id, flags)| {
                                id.split_whitespace().eq(["Go", "cmd/compile", version])
                                    && flags.split_whitespace().any(|v| v == "regabi")
                            })
                    })
        } else if cpp {
            matches!(
                language,
                Some(AttributeValue::Language(
                    gimli::DW_LANG_C_plus_plus
                        | gimli::DW_LANG_C_plus_plus_03
                        | gimli::DW_LANG_C_plus_plus_11
                        | gimli::DW_LANG_C_plus_plus_14
                ))
            )
        } else {
            matches!(
                language,
                Some(AttributeValue::Language(
                    gimli::DW_LANG_C | gimli::DW_LANG_C89 | gimli::DW_LANG_C99 | gimli::DW_LANG_C11
                ))
            )
        };
        if !supported {
            return Ok(None);
        }
        let off = UnitOffset(usize::try_from(target.die_offset - target.cu_offset)?);
        let mut types = Types { units: vec![unit] };
        if go_version.is_some() {
            let mut all = dwarf.units();
            while let Some(header) = all.next()? {
                if u64::from(header.address_size()) * 8 == pointer_bits {
                    types.units.push(dwarf.unit(header)?);
                }
            }
        }
        let unit = &types.units[0];
        let d = unit.entry(off)?;
        if has(
            &d,
            &[
                gimli::DW_AT_abstract_origin,
                gimli::DW_AT_specification,
                gimli::DW_AT_calling_convention,
            ],
        ) {
            return Ok(None);
        }
        // Restrict to void/integer returns, so no hidden sret argument.
        if go_version.is_some() && d.attr_value(gimli::DW_AT_type).is_some() {
            return Ok(None);
        }
        if d.attr_value(gimli::DW_AT_type).is_some() {
            let Some(ret) = types.reference(0, &d).and_then(|r| resolve(&types, r)) else {
                return Ok(None);
            };
            if !matches!(
                layout(&types, ret, 0, &mut { NODES }),
                Some(Layout::Integer { .. })
            ) {
                return Ok(None);
            }
        }
        let mut tree = unit.entries_tree(Some(off))?;
        let mut children = tree.root()?.children();
        let mut arg = None;
        while let Some(c) = children.next()? {
            if c.entry().tag() == gimli::DW_TAG_unspecified_parameters {
                return Ok(None);
            }
            if go_version.is_some() && c.entry().tag() == gimli::DW_TAG_formal_parameter {
                // Only a single thin input pointer, no result or additional
                // arguments. No assumptions about split aggregate ABI slots.
                if !matches!(
                    c.entry().attr_value(gimli::DW_AT_variable_parameter),
                    Some(AttributeValue::Flag(false))
                ) || arg.is_some()
                    || c.entry().attr_value(gimli::DW_AT_artificial).is_some()
                    || c.entry().attr_value(gimli::DW_AT_abstract_origin).is_some()
                {
                    return Ok(None);
                }
            }
            if cpp
                && c.entry().tag() == gimli::DW_TAG_formal_parameter
                && (c.entry().attr_value(gimli::DW_AT_artificial).is_some()
                    || c.entry().attr_value(gimli::DW_AT_abstract_origin).is_some())
            {
                return Ok(None);
            }
            if c.entry().tag() != gimli::DW_TAG_formal_parameter || arg.is_some() {
                continue;
            }
            arg = types
                .reference(0, c.entry())
                .and_then(|r| resolve(&types, r));
            if arg.is_none() {
                return Ok(None);
            }
        }
        let Some(arg) = arg else {
            return Ok(None);
        };
        let Some(pointer) = types.entry(arg) else {
            return Ok(None);
        };
        if pointer.tag() != gimli::DW_TAG_pointer_type
            || (pointer.attr_value(gimli::DW_AT_byte_size).is_some()
                && bytes(&pointer) != Some(pointer_bits))
        {
            return Ok(None);
        }
        let Some(mut layout) = types
            .reference(arg.0, &pointer)
            .and_then(|r| layout(&types, r, 0, &mut { NODES }))
        else {
            return Ok(None);
        };
        if !matches!(layout, Layout::Struct { .. }) || layout.validate(0, &mut { NODES }).is_none()
        {
            return Ok(None);
        }
        return Ok(Some(Truth {
            binary_sha256: crate::manifest::sha256_bytes(data),
            entry,
            die_offset: target.die_offset,
            pointer_bits,
            layout,
            ranges: target.ranges.clone(),
        }));
    }
    Ok(None)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub binary_sha256: String,
    pub code_sha256: String,
    pub entry: u64,
    pub arg_index: u32,
    pub layout: Layout,
    pub evidence: crate::evidence::Evidence,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub definition: String,
    pub binary_sha256: String,
    pub entry: u64,
    pub code_sha256: Option<String>,
    pub evidence_sha256: Option<String>,
    pub status: &'static str,
    pub reason: Option<&'static str>,
    pub truth: Option<Truth>,
    pub total_size_match: Option<bool>,
    pub true_positive: Option<usize>,
    pub false_positive: Option<usize>,
    pub false_negative: Option<usize>,
    pub precision: Option<f64>,
    pub recall: Option<f64>,
}

pub fn compare(
    data: &[u8],
    entry: u64,
    output: Option<&str>,
    claim: Option<&[u8]>,
) -> Result<Report> {
    compare_for(data, entry, output, claim, false, None)
}

/// C++ free functions with concrete DWARF and disjoint integer records.
/// No implicit this, inheritance, virtual layouts, or hidden ABI parameters.
pub fn compare_cpp(
    data: &[u8],
    entry: u64,
    output: Option<&str>,
    claim: Option<&[u8]>,
) -> Result<Report> {
    compare_for(data, entry, output, claim, true, None)
}

/// Go physical pointee layout; never a by-value aggregate ABI score.
pub fn compare_go(
    data: &[u8],
    entry: u64,
    output: Option<&str>,
    claim: Option<&[u8]>,
    version: &str,
) -> Result<Report> {
    compare_for(data, entry, output, claim, false, Some(version))
}

fn compare_for(
    data: &[u8],
    entry: u64,
    output: Option<&str>,
    claim: Option<&[u8]>,
    cpp: bool,
    go_version: Option<&str>,
) -> Result<Report> {
    let definition = if go_version.is_some() {
        "d2-go-regabi-pointee-v1"
    } else if cpp {
        "d2-cpp-declared-layout-v1"
    } else {
        "d2-declared-layout-v1"
    };
    let mut r = Report {
        definition: format!(
            "{definition}+{}.{}",
            crate::score::SCORER,
            &crate::manifest::sha256_bytes(include_bytes!("type_layout.rs"))[..16]
        ),
        binary_sha256: crate::manifest::sha256_bytes(data),
        entry,
        code_sha256: output.map(|o| crate::manifest::sha256_bytes(o.as_bytes())),
        evidence_sha256: claim.map(crate::manifest::sha256_bytes),
        status: "not_applicable",
        reason: Some("unsupported_or_ambiguous_dwarf"),
        truth: if cpp || go_version.is_some() {
            truth_for(data, entry, cpp, go_version)?
        } else {
            truth(data, entry)?
        },
        total_size_match: None,
        true_positive: None,
        false_positive: None,
        false_negative: None,
        precision: None,
        recall: None,
    };
    let Some(t) = &r.truth else {
        return Ok(r);
    };
    r.status = "unknown";
    r.reason = Some("missing_evidence");
    let (Some(output), Some(claim)) = (output, claim) else {
        return Ok(r);
    };
    let mut c: Claim = match serde_json::from_slice(claim) {
        Ok(c) => c,
        Err(_) => {
            r.reason = Some("malformed_evidence");
            return Ok(r);
        }
    };
    if c.binary_sha256 != r.binary_sha256
        || Some(&c.code_sha256) != r.code_sha256.as_ref()
        || c.entry != entry
        || c.arg_index != 0
    {
        r.reason = Some("identity_mismatch");
        return Ok(r);
    }
    let arch = if t.pointer_bits == 64 {
        "x86_64"
    } else {
        "i686"
    };
    let Some(starts) = crate::evidence::starts_in(data, arch, entry, Some(&t.ranges)) else {
        r.status = "not_measured";
        r.reason = Some("missing_instruction_index");
        return Ok(r);
    };
    if starts.parts() != t.ranges || starts.addresses().is_empty() {
        r.status = "not_measured";
        r.reason = Some("incomplete_instruction_index");
        return Ok(r);
    }
    let check = crate::evidence::validate(&mut c.evidence, &starts, output);
    let args: Vec<_> = c
        .evidence
        .variables
        .iter()
        .filter(|v| v.arg_index == Some(0))
        .collect();
    if check.mapped_lines == 0
        || args.len() != 1
        || args[0].addresses.is_empty()
        || args[0].size.map(u64::from) != Some(t.pointer_bits / 8)
        || crate::types::class_of_reported_type(
            &args[0].type_name,
            args[0].size,
            crate::types::DataModel::for_arch(arch),
        ) != crate::types::TypeClass::Ptr
    {
        r.reason = Some("unmatched_argument");
        return Ok(r);
    }
    if c.layout.validate(0, &mut { NODES }).is_none() {
        r.reason = Some("invalid_layout");
        return Ok(r);
    }
    let (
        Layout::Struct {
            bits: tb,
            fields: tf,
        },
        Layout::Struct {
            bits: ob,
            fields: of,
        },
    ) = (&t.layout, &c.layout)
    else {
        r.reason = Some("unsupported_layout");
        return Ok(r);
    };
    let truth: BTreeSet<_> = tf.iter().collect();
    let observed: BTreeSet<_> = of.iter().collect();
    let tp = truth.intersection(&observed).count();
    r.status = "measured";
    r.reason = None;
    r.total_size_match = Some(tb == ob);
    r.true_positive = Some(tp);
    r.false_positive = Some(observed.len() - tp);
    r.false_negative = Some(truth.len() - tp);
    r.precision = Some(tp as f64 / observed.len() as f64);
    r.recall = Some(tp as f64 / truth.len() as f64);
    Ok(r)
}

/// Hand-built linked x86-64 ELF images with DWARF, so these paths are tested on
/// every platform and without a second toolchain. Nothing is executed.
#[cfg(test)]
pub(crate) mod fixtures {
    use gimli::write::{
        Address, AttributeValue as V, DebugInfoRef, Dwarf, EndianVec, LineProgram, Sections, Unit,
        UnitEntryId, UnitId,
    };
    use gimli::{Encoding, Format, RunTimeEndian};
    use object::write::{Object, StandardSection, Symbol, SymbolSection};

    pub const ENTRY: u64 = 16;

    fn unit(dwarf: &mut Dwarf, language: gimli::DwLang) -> UnitId {
        let encoding = Encoding {
            format: Format::Dwarf32,
            version: 4,
            address_size: 8,
        };
        let id = dwarf.units.add(Unit::new(encoding, LineProgram::none()));
        let unit = dwarf.units.get_mut(id);
        let root = unit.root();
        unit.get_mut(root)
            .set(gimli::DW_AT_language, V::Language(language));
        id
    }
    fn child(unit: &mut Unit, parent: UnitEntryId, tag: gimli::DwTag) -> UnitEntryId {
        unit.add(parent, tag)
    }
    fn u32_type(unit: &mut Unit) -> UnitEntryId {
        let base = child(unit, unit.root(), gimli::DW_TAG_base_type);
        let die = unit.get_mut(base);
        die.set(gimli::DW_AT_encoding, V::Encoding(gimli::DW_ATE_unsigned));
        die.set(gimli::DW_AT_byte_size, V::Udata(4));
        base
    }
    fn subprogram(unit: &mut Unit, name: &str, size: u64) -> UnitEntryId {
        let f = child(unit, unit.root(), gimli::DW_TAG_subprogram);
        let die = unit.get_mut(f);
        die.set(gimli::DW_AT_name, V::String(name.into()));
        die.set(gimli::DW_AT_low_pc, V::Address(Address::Constant(ENTRY)));
        die.set(gimli::DW_AT_high_pc, V::Udata(size));
        f
    }
    fn elf(mut dwarf: Dwarf, symbol: &str, code: &[u8]) -> Vec<u8> {
        let mut object = Object::new(
            object::BinaryFormat::Elf,
            object::Architecture::X86_64,
            object::Endianness::Little,
        );
        let text = object.section_id(StandardSection::Text);
        let mut bytes = vec![0x90; ENTRY as usize];
        bytes.extend_from_slice(code);
        object.append_section_data(text, &bytes, 16);
        object.add_symbol(Symbol {
            name: symbol.into(),
            value: ENTRY,
            size: code.len() as u64,
            kind: object::SymbolKind::Text,
            scope: object::SymbolScope::Linkage,
            weak: false,
            section: SymbolSection::Section(text),
            flags: object::SymbolFlags::None,
        });
        let mut sections = Sections::new(EndianVec::new(RunTimeEndian::Little));
        dwarf.write(&mut sections).unwrap();
        sections
            .for_each(|id, data| -> Result<(), ()> {
                if !data.slice().is_empty() {
                    let s = object.add_section(
                        Vec::new(),
                        id.name().into(),
                        object::SectionKind::Debug,
                    );
                    object.append_section_data(s, data.slice(), 1);
                }
                Ok(())
            })
            .unwrap();
        let mut image = object.write().unwrap();
        // The writer only produces ET_REL; mark it ET_EXEC. Addresses are constants.
        image[16..18].copy_from_slice(&2u16.to_le_bytes());
        image
    }

    /// `func f(p *struct{ a uint32 })`. With `split`, the types live in their own
    /// unit and are referenced by DW_FORM_ref_addr, as Go's linker writes them.
    pub fn go(producer: &str, split: bool) -> Vec<u8> {
        let mut dwarf = Dwarf::new();
        let code_unit = unit(&mut dwarf, gimli::DW_LANG_Go);
        let type_unit = if split {
            unit(&mut dwarf, gimli::DW_LANG_Go)
        } else {
            code_unit
        };
        let types = dwarf.units.get_mut(type_unit);
        let base = u32_type(types);
        let record = child(types, types.root(), gimli::DW_TAG_structure_type);
        types
            .get_mut(record)
            .set(gimli::DW_AT_byte_size, V::Udata(4));
        let member = child(types, record, gimli::DW_TAG_member);
        types
            .get_mut(member)
            .set(gimli::DW_AT_type, V::UnitRef(base));
        types
            .get_mut(member)
            .set(gimli::DW_AT_data_member_location, V::Udata(0));
        let pointer = child(types, types.root(), gimli::DW_TAG_pointer_type);
        types
            .get_mut(pointer)
            .set(gimli::DW_AT_type, V::UnitRef(record));
        types
            .get_mut(pointer)
            .set(gimli::DW_AT_byte_size, V::Udata(8));

        let code = dwarf.units.get_mut(code_unit);
        let root = code.root();
        code.get_mut(root)
            .set(gimli::DW_AT_producer, V::String(producer.into()));
        let f = subprogram(code, "main.f", 1);
        let p = child(code, f, gimli::DW_TAG_formal_parameter);
        code.get_mut(p)
            .set(gimli::DW_AT_variable_parameter, V::Flag(false));
        let ty = if split {
            V::DebugInfoRef(DebugInfoRef::Entry(type_unit, pointer))
        } else {
            V::UnitRef(pointer)
        };
        code.get_mut(p).set(gimli::DW_AT_type, ty);
        elf(dwarf, "main.f", &[0xc3])
    }

    /// `extern "C" uint32_t f(uint32_t a, uint32_t b) { return a - b; }`
    pub fn cpp_sub() -> Vec<u8> {
        let mut dwarf = Dwarf::new();
        let id = unit(&mut dwarf, gimli::DW_LANG_C_plus_plus_14);
        let unit = dwarf.units.get_mut(id);
        let base = u32_type(unit);
        let code = [0x89, 0xf8, 0x29, 0xf0, 0xc3];
        let f = subprogram(unit, "f", code.len() as u64);
        unit.get_mut(f).set(gimli::DW_AT_type, V::UnitRef(base));
        for _ in 0..2 {
            let p = child(unit, f, gimli::DW_TAG_formal_parameter);
            unit.get_mut(p).set(gimli::DW_AT_type, V::UnitRef(base));
        }
        elf(dwarf, "f", &code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go_status(producer: &str, split: bool) -> &'static str {
        let elf = fixtures::go(producer, split);
        compare_go(&elf, fixtures::ENTRY, None, None, "go1.27.4")
            .unwrap()
            .status
    }

    #[test]
    fn go_producer_flags_follow_a_semicolon() {
        // eligible, with no tool evidence yet
        for producer in [
            "Go cmd/compile go1.27.4; regabi",
            "Go cmd/compile go1.27.4; -l regabi",
        ] {
            assert_eq!(go_status(producer, false), "unknown", "{producer}");
        }
        for producer in [
            "Go cmd/compile go1.27.4",
            "Go cmd/compile go1.27.4; -l",
            "Go cmd/compile go1.27.40; regabi",
            "Go cmd/compile go1.27.4 X:rangefunc; regabi",
        ] {
            assert_eq!(go_status(producer, false), "not_applicable", "{producer}");
        }
    }

    #[test]
    fn go_types_in_another_unit_are_resolved() {
        assert_eq!(
            go_status("Go cmd/compile go1.27.4; regabi", true),
            "unknown"
        );
    }

    #[test]
    fn rejects_overlapping_and_out_of_bounds_fields() {
        let field = |offset_bits| Field {
            offset_bits,
            layout: Layout::Integer {
                bits: 32,
                signed: true,
            },
        };
        for fields in [
            vec![field(0), field(16)],
            vec![field(48)],
            vec![field(0), field(0)],
        ] {
            assert!(Layout::Struct { bits: 64, fields }
                .validate(0, &mut { NODES })
                .is_none());
        }
    }

    #[test]
    fn gcc_declared_layout_and_evidence() -> Result<()> {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("f.c");
        let elf = dir.path().join("f");
        let output = "int f(void *p) { return 1; }";
        std::fs::write(&src, "typedef unsigned short U; struct P { int a; U b[3]; }; int f(struct P *p){return p->a;} int main(void){return 0;}")?;
        let status = std::process::Command::new("gcc")
            .args(["-g", "-O0", "-std=c11", "-o"])
            .arg(&elf)
            .arg(&src)
            .status()?;
        assert!(status.success());
        let data = std::fs::read(elf)?;
        let sub = crate::dwarf::subprograms(&data)?
            .into_iter()
            .find(|s| s.name.as_deref() == Some("f"))
            .expect("fixture f");
        let t = truth(&data, sub.entry)?.expect("fixture layout");
        let expected = Layout::Struct {
            bits: 96,
            fields: vec![
                Field {
                    offset_bits: 0,
                    layout: Layout::Integer {
                        bits: 32,
                        signed: true,
                    },
                },
                Field {
                    offset_bits: 32,
                    layout: Layout::Array {
                        count: 3,
                        element: Box::new(Layout::Integer {
                            bits: 16,
                            signed: false,
                        }),
                    },
                },
            ],
        };
        assert_eq!(t.layout, expected);
        let mut claim = serde_json::json!({
            "binary_sha256": t.binary_sha256, "code_sha256": crate::manifest::sha256_bytes(output.as_bytes()), "entry": sub.entry, "arg_index": 0,
            "layout": expected,
            "evidence": {"line_mappings":[{"line":1,"addresses":[sub.entry]}],"variables":[{"name":"p","type":"void *","arg_index":0,"size":8,"addresses":[sub.entry]}]}
        });
        let measure = |c: &serde_json::Value| {
            compare(
                &data,
                sub.entry,
                Some(output),
                Some(&serde_json::to_vec(c).unwrap()),
            )
        };
        assert_eq!(measure(&claim)?.recall, Some(1.0));
        claim["layout"]["fields"][0]["layout"]["signed"] = false.into();
        assert_eq!(measure(&claim)?.recall, Some(0.5));
        claim["code_sha256"] = "stale".into();
        assert_eq!(measure(&claim)?.status, "unknown");
        assert_eq!(compare(&data, sub.entry, None, None)?.status, "unknown");
        Ok(())
    }
}
