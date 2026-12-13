//! Pinned Rust DWARF ABI applicability and experimental physical-layout evidence.
//! No Rust ABI inference from C text or decompiler output, and no ranked metric.
use std::{borrow::Cow, collections::BTreeSet};

use gimli::{AttributeValue, EndianSlice, RunTimeEndian, UnitOffset};
use object::{Object, ObjectSection};
use serde::{Deserialize, Serialize};

use super::rust_mir::{COMMIT, RELEASE};
use crate::{
    evidence,
    manifest::sha256_bytes,
    types::{self, TypeClass},
};

type R<'a> = EndianSlice<'a, RunTimeEndian>;
type Die<'a> = gimli::DebuggingInformationEntry<R<'a>>;

/// The M2 Rust builds are x86-64 and AArch64; both qualify the scalar D15
/// subset. I686 is a physical-layout cross-check only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    X86_64,
    I686,
    Aarch64,
}

impl Target {
    pub fn triple(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64-unknown-linux-gnu",
            Self::I686 => "i686-unknown-linux-gnu",
            Self::Aarch64 => "aarch64-unknown-linux-gnu",
        }
    }
    /// The target whose ABI qualifies for a build's architecture name
    /// (`x86_64`, `aarch64`). I686 is never a qualified build target.
    pub fn qualified(arch: &str) -> Option<Self> {
        [Self::X86_64, Self::Aarch64]
            .into_iter()
            .find(|t| t.arch() == arch)
    }
    fn bytes(self) -> u64 {
        match self {
            Self::X86_64 | Self::Aarch64 => 8,
            Self::I686 => 4,
        }
    }
    fn arch(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::I686 => "i686",
            Self::Aarch64 => "aarch64",
        }
    }
    fn machine(self) -> object::Architecture {
        match self {
            Self::X86_64 => object::Architecture::X86_64,
            Self::I686 => object::Architecture::I386,
            Self::Aarch64 => object::Architecture::Aarch64,
        }
    }
    /// Whether the scalar D15 subset is qualified: with the pinned rustc each
    /// integer of 1-8 bytes, bool, f32/f64 and thin pointer is passed directly
    /// as one logical argument (one GPR or FPR on SysV x86-64 and AAPCS64), in
    /// source order, and returned in one register.
    fn abi_qualified(self) -> bool {
        matches!(self, Self::X86_64 | Self::Aarch64)
    }
}

/// Compiler version from the independently pinned build record, not tool output.
pub struct Pin<'a> {
    pub rustc_version: &'a str,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryError {
    UnsupportedCompiler,
    UnsupportedTarget,
    MissingOrAmbiguousFunction,
    UnsupportedDwarf,
    Malformed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    Signed,
    Unsigned,
    Float,
    Bool,
    Pointer,
    Record,
    Variant,
    Enum,
    Array,
    Unit,
    Unknown,
}

/// Source names are diagnostic only, never used to infer physical facts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub name: Option<String>,
    pub kind: Kind,
    pub bytes: Option<u64>,
    pub alignment: Option<u64>,
    pub fields: Vec<Field>,
    pub variants: Vec<Variant>,
    pub discriminant: Option<Box<Field>>,
    pub pointee: Option<Box<Layout>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub name: Option<String>,
    pub offset: Option<u64>,
    pub alignment: Option<u64>,
    pub layout: Layout,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    /// Absence of both discriminant attributes denotes a default variant, not zero.
    pub discriminant: Option<i128>,
    pub has_discriminant_value: bool,
    pub has_discriminant_list: bool,
    pub fields: Vec<Field>,
}

impl Layout {
    fn unknown() -> Self {
        Self {
            name: None,
            kind: Kind::Unknown,
            bytes: None,
            alignment: None,
            fields: vec![],
            variants: vec![],
            discriminant: None,
            pointee: None,
        }
    }
    fn unit() -> Self {
        Self {
            kind: Kind::Unit,
            bytes: Some(0),
            ..Self::unknown()
        }
    }
    fn scalar(&self, target: Target) -> bool {
        match self.kind {
            Kind::Signed | Kind::Unsigned => matches!(self.bytes, Some(1 | 2 | 4 | 8)),
            Kind::Float => matches!(self.bytes, Some(4 | 8)),
            Kind::Bool => self.bytes == Some(1),
            Kind::Pointer => self.bytes == Some(target.bytes()),
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Location {
    Absent,
    Expression(Vec<u8>),
    ListOrUnsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    pub source_index: u32,
    /// Logical ABI argument index, never a register number or stack offset.
    pub abi_index: Option<u32>,
    pub name: Option<String>,
    pub artificial: bool,
    pub location: Location,
    pub layout: Layout,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Applicability {
    Applicable,
    UnsupportedTarget,
    AggregateParameter,
    AggregateReturn,
    UnresolvedParameter,
    UnresolvedReturn,
    UnsupportedScalar,
    ArtificialOrVariadic,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignatureLayout {
    pub entry: u64,
    pub cu_offset: u64,
    pub die_offset: u64,
    pub target: Target,
    pub binary_sha256: String,
    pub ranges: Vec<(u64, u64)>,
    pub params: Vec<Parameter>,
    pub ret: Layout,
    pub applicability: Applicability,
}

/// Coarse existing D15 seam. Never enables production support; the detailed
/// recovery above must also approve the exact compiler/target and signature.
pub fn coarse_applicable(sig: &types::Signature) -> bool {
    fn scalar(c: &TypeClass) -> bool {
        matches!(
            c,
            TypeClass::Int(1 | 2 | 4 | 8)
                | TypeClass::Float(4 | 8)
                | TypeClass::Bool
                | TypeClass::Ptr
        )
    }
    sig.params.iter().all(scalar)
        && sig
            .ret
            .as_ref()
            .is_some_and(|r| *r == TypeClass::Void || scalar(r))
}

fn classify(params: &[Parameter], ret: &Layout, target: Target, variadic: bool) -> Applicability {
    use Applicability::*;
    if !target.abi_qualified() {
        return UnsupportedTarget;
    }
    if variadic || params.iter().any(|p| p.artificial) {
        return ArtificialOrVariadic;
    }
    if ret.kind == Kind::Unknown || ret.bytes.is_none() {
        return UnresolvedReturn;
    }
    if matches!(
        ret.kind,
        Kind::Record | Kind::Variant | Kind::Enum | Kind::Array
    ) {
        return AggregateReturn;
    }
    if ret.kind != Kind::Unit && !ret.scalar(target) {
        return UnsupportedScalar;
    }
    for p in params {
        if matches!(
            p.layout.kind,
            Kind::Record | Kind::Variant | Kind::Enum | Kind::Array
        ) {
            return AggregateParameter;
        }
        if p.layout.kind == Kind::Unknown || p.layout.bytes.is_none() {
            return UnresolvedParameter;
        }
        if !p.layout.scalar(target) {
            return UnsupportedScalar;
        }
    }
    Applicable
}

struct Reader<'a, 'd> {
    unit: &'d gimli::Unit<R<'a>>,
    dwarf: &'d gimli::Dwarf<R<'a>>,
    target: Target,
}

fn number(d: &Die<'_>, attr: gimli::DwAt) -> Option<u64> {
    d.attr_value(attr)?.udata_value()
}
fn type_ref(d: &Die<'_>) -> Option<UnitOffset> {
    match d.attr_value(gimli::DW_AT_type) {
        Some(AttributeValue::UnitRef(o)) => Some(o),
        _ => None,
    }
}

impl<'a> Reader<'a, '_> {
    fn name(&self, d: &Die<'a>, attr: gimli::DwAt) -> Option<String> {
        self.dwarf
            .attr_string(self.unit, d.attr_value(attr)?)
            .ok()
            .map(|s| s.to_string_lossy().into_owned())
    }

    fn layout(
        &self,
        at: Option<UnitOffset>,
        depth: usize,
        budget: &mut usize,
    ) -> anyhow::Result<Layout> {
        let Some(at) = at else {
            return Ok(Layout::unknown());
        };
        if depth >= 12 || *budget == 0 {
            return Ok(Layout::unknown());
        }
        *budget -= 1;
        let d = self.unit.entry(at)?;
        let mut l = Layout {
            name: self.name(&d, gimli::DW_AT_name),
            bytes: number(&d, gimli::DW_AT_byte_size),
            alignment: number(&d, gimli::DW_AT_alignment),
            ..Layout::unknown()
        };
        l.kind = match d.tag() {
            gimli::DW_TAG_base_type => match d.attr_value(gimli::DW_AT_encoding) {
                Some(AttributeValue::Encoding(
                    gimli::DW_ATE_signed | gimli::DW_ATE_signed_char,
                )) => Kind::Signed,
                Some(AttributeValue::Encoding(
                    gimli::DW_ATE_unsigned | gimli::DW_ATE_unsigned_char,
                )) => Kind::Unsigned,
                Some(AttributeValue::Encoding(gimli::DW_ATE_float)) => Kind::Float,
                Some(AttributeValue::Encoding(gimli::DW_ATE_boolean)) => Kind::Bool,
                _ => Kind::Unknown,
            },
            gimli::DW_TAG_pointer_type | gimli::DW_TAG_reference_type => {
                if !matches!(
                    d.attr_value(gimli::DW_AT_address_class),
                    None | Some(AttributeValue::AddressClass(gimli::DwAddr(0)))
                ) {
                    Kind::Unknown
                } else {
                    // DWARF default address size from the verified CU header.
                    if l.bytes.is_none() && d.attr_value(gimli::DW_AT_byte_size).is_none() {
                        l.bytes = Some(self.target.bytes());
                    }
                    l.pointee = Some(Box::new(self.layout(type_ref(&d), depth + 1, budget)?));
                    Kind::Pointer
                }
            }
            gimli::DW_TAG_structure_type => {
                let mut tree = self.unit.entries_tree(Some(at))?;
                let mut children = tree.root()?.children();
                let mut variant = false;
                while let Some(child) = children.next()? {
                    match child.entry().tag() {
                        gimli::DW_TAG_member => {
                            l.fields.push(self.field(child.entry(), depth, budget)?)
                        }
                        gimli::DW_TAG_variant_part if !variant => {
                            variant = true;
                            let discr = match child.entry().attr_value(gimli::DW_AT_discr) {
                                Some(AttributeValue::UnitRef(o)) => Some(o),
                                _ => None,
                            };
                            let mut children = child.children();
                            while let Some(v) = children.next()? {
                                match v.entry().tag() {
                                    gimli::DW_TAG_member if Some(v.entry().offset()) == discr => {
                                        l.discriminant =
                                            Some(Box::new(self.field(v.entry(), depth, budget)?));
                                    }
                                    gimli::DW_TAG_variant => {
                                        let value = v
                                            .entry()
                                            .attr_value(gimli::DW_AT_discr_value)
                                            .and_then(|a| match a {
                                                AttributeValue::Sdata(n) => Some(i128::from(n)),
                                                _ => a.udata_value().map(i128::from),
                                            });
                                        let mut item = Variant {
                                            discriminant: value,
                                            has_discriminant_value: v
                                                .entry()
                                                .attr_value(gimli::DW_AT_discr_value)
                                                .is_some(),
                                            has_discriminant_list: v
                                                .entry()
                                                .attr_value(gimli::DW_AT_discr_list)
                                                .is_some(),
                                            fields: vec![],
                                        };
                                        let mut members = v.children();
                                        while let Some(m) = members.next()? {
                                            if m.entry().tag() == gimli::DW_TAG_member {
                                                item.fields.push(self.field(
                                                    m.entry(),
                                                    depth,
                                                    budget,
                                                )?);
                                            }
                                        }
                                        l.variants.push(item);
                                    }
                                    _ => (),
                                }
                            }
                        }
                        // Type parameters are not physical fields. Unknown
                        // children that could affect layout invalidate shape.
                        gimli::DW_TAG_template_type_parameter
                        | gimli::DW_TAG_template_value_parameter
                        | gimli::DW_TAG_subprogram => (),
                        _ => {
                            l.fields.push(Field {
                                name: None,
                                offset: None,
                                alignment: None,
                                layout: Layout::unknown(),
                            });
                        }
                    }
                }
                if variant {
                    Kind::Variant
                } else {
                    Kind::Record
                }
            }
            gimli::DW_TAG_enumeration_type => Kind::Enum,
            gimli::DW_TAG_array_type => Kind::Array,
            gimli::DW_TAG_unspecified_type => Kind::Unknown,
            _ => Kind::Unknown,
        };
        Ok(l)
    }

    fn field(&self, d: &Die<'a>, depth: usize, budget: &mut usize) -> anyhow::Result<Field> {
        // Bitfield/expression locations are not byte offsets.
        let offset = if d.attr_value(gimli::DW_AT_bit_size).is_some()
            || d.attr_value(gimli::DW_AT_data_bit_offset).is_some()
            || d.attr_value(gimli::DW_AT_bit_offset).is_some()
        {
            None
        } else {
            number(d, gimli::DW_AT_data_member_location)
        };
        Ok(Field {
            name: self.name(d, gimli::DW_AT_name),
            offset,
            alignment: number(d, gimli::DW_AT_alignment),
            layout: self.layout(type_ref(d), depth + 1, budget)?,
        })
    }
}

/// Recover exact function layout from unstripped executable DWARF. Never
/// follows an ambiguous DIE or guesses source/ABI identity from a name.
pub fn recover(data: &[u8], entry: u64, pin: Pin<'_>) -> Result<SignatureLayout, RecoveryError> {
    let v = pin.rustc_version;
    if !v.lines().any(|l| l == format!("release: {RELEASE}"))
        || !v.lines().any(|l| l == format!("commit-hash: {COMMIT}"))
    {
        return Err(RecoveryError::UnsupportedCompiler);
    }
    let file = object::File::parse(data).map_err(|e| RecoveryError::Malformed(e.to_string()))?;
    if file.format() != object::BinaryFormat::Elf
        || !file.is_little_endian()
        || file.architecture() != pin.target.machine()
        || !matches!(
            file.kind(),
            object::ObjectKind::Executable | object::ObjectKind::Dynamic
        )
    {
        return Err(RecoveryError::UnsupportedTarget);
    }
    let subs =
        crate::dwarf::subprograms(data).map_err(|e| RecoveryError::Malformed(e.to_string()))?;
    let mut matches = subs.iter().filter(|s| s.entry == entry);
    let sub = matches
        .next()
        .ok_or(RecoveryError::MissingOrAmbiguousFunction)?;
    if matches.next().is_some() || sub.origin.is_some() {
        return Err(RecoveryError::MissingOrAmbiguousFunction);
    }
    read_signature(data, &file, sub, pin.target)
        .map_err(|e| RecoveryError::Malformed(e.to_string()))?
        .ok_or(RecoveryError::UnsupportedDwarf)
}

fn read_signature(
    data: &[u8],
    file: &object::File<'_>,
    sub: &crate::dwarf::Subprogram,
    target: Target,
) -> anyhow::Result<Option<SignatureLayout>> {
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
        if header.offset().0 as u64 != sub.cu_offset {
            continue;
        }
        if u64::from(header.address_size()) != target.bytes() {
            return Ok(None);
        }
        let unit = dwarf.unit(header)?;
        let reader = Reader {
            unit: &unit,
            dwarf: &dwarf,
            target,
        };
        let mut entries = unit.entries();
        let Some(cu) = entries.next_dfs()? else {
            return Ok(None);
        };
        if cu.attr_value(gimli::DW_AT_language)
            != Some(AttributeValue::Language(gimli::DW_LANG_Rust))
            || reader.name(cu, gimli::DW_AT_producer).as_deref()
                != Some("clang LLVM (rustc version 1.100.1 (20ddd0171 2026-11-25))")
        {
            return Ok(None);
        }
        let off = UnitOffset(usize::try_from(
            sub.die_offset
                .checked_sub(sub.cu_offset)
                .ok_or_else(|| anyhow::anyhow!("invalid DIE offset"))?,
        )?);
        let mut tree = unit.entries_tree(Some(off))?;
        let root = tree.root()?;
        if root.entry().tag() != gimli::DW_TAG_subprogram
            || root
                .entry()
                .attr_value(gimli::DW_AT_specification)
                .is_some()
            || root
                .entry()
                .attr_value(gimli::DW_AT_abstract_origin)
                .is_some()
            || !matches!(
                root.entry().attr_value(gimli::DW_AT_calling_convention),
                None | Some(AttributeValue::CallingConvention(gimli::DW_CC_normal))
            )
        {
            return Ok(None);
        }
        let mut budget = 4096;
        let ret = if root.entry().attr_value(gimli::DW_AT_type).is_none() {
            Layout::unit()
        } else {
            reader.layout(type_ref(root.entry()), 0, &mut budget)?
        };
        let mut params = Vec::new();
        let mut variadic = false;
        let mut children = root.children();
        while let Some(child) = children.next()? {
            let d = child.entry();
            if d.tag() == gimli::DW_TAG_unspecified_parameters {
                variadic = true;
            }
            if d.tag() != gimli::DW_TAG_formal_parameter {
                continue;
            }
            let location = match d.attr_value(gimli::DW_AT_location) {
                None => Location::Absent,
                Some(AttributeValue::Exprloc(e)) => Location::Expression(e.0.slice().to_vec()),
                Some(_) => Location::ListOrUnsupported,
            };
            params.push(Parameter {
                source_index: u32::try_from(params.len())?,
                abi_index: None,
                name: reader.name(d, gimli::DW_AT_name),
                artificial: d.attr_value(gimli::DW_AT_artificial)
                    == Some(AttributeValue::Flag(true)),
                location,
                layout: if d.attr_value(gimli::DW_AT_specification).is_some()
                    || d.attr_value(gimli::DW_AT_abstract_origin).is_some()
                {
                    Layout::unknown()
                } else {
                    reader.layout(type_ref(d), 0, &mut budget)?
                },
            });
        }
        let applicability = classify(&params, &ret, target, variadic);
        if applicability == Applicability::Applicable {
            for p in &mut params {
                p.abi_index = Some(p.source_index);
            }
        }
        return Ok(Some(SignatureLayout {
            entry: sub.entry,
            cu_offset: sub.cu_offset,
            die_offset: sub.die_offset,
            target,
            binary_sha256: sha256_bytes(data),
            ranges: sub.ranges.clone(),
            params,
            ret,
            applicability,
        }));
    }
    Ok(None)
}

/// D2-style physical object shape. Only non-overlapping, byte-located
/// integer fields with known widths and alignments enter this pilot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub bytes: u64,
    pub alignment: u64,
    pub fields: Vec<PhysicalField>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicalField {
    pub offset: u64,
    pub bytes: u64,
    pub alignment: u64,
    pub signed: bool,
}

impl Shape {
    pub fn from_layout(layout: &Layout) -> Option<Self> {
        if layout.kind != Kind::Record
            || !layout.variants.is_empty()
            || layout.discriminant.is_some()
        {
            return None;
        }
        let mut fields = Vec::new();
        for field in &layout.fields {
            let signed = match field.layout.kind {
                Kind::Signed => true,
                Kind::Unsigned => false,
                _ => return None,
            };
            fields.push(PhysicalField {
                offset: field.offset?,
                bytes: field.layout.bytes?,
                alignment: field.alignment?,
                signed,
            });
        }
        let mut shape = Self {
            bytes: layout.bytes?,
            alignment: layout.alignment?,
            fields,
        };
        shape.valid().then_some(())?;
        shape.fields.sort();
        Some(shape)
    }

    fn valid(&self) -> bool {
        if self.bytes == 0
            || !self.alignment.is_power_of_two()
            || !self.bytes.is_multiple_of(self.alignment)
            || self.fields.is_empty()
            || self.fields.len() > 256
        {
            return false;
        }
        let mut fields = self.fields.iter().collect::<Vec<_>>();
        fields.sort();
        let mut end = 0;
        for f in fields {
            if !matches!(f.bytes, 1 | 2 | 4 | 8 | 16)
                || !f.alignment.is_power_of_two()
                || f.alignment > self.alignment
                || !f.offset.is_multiple_of(f.alignment)
                || f.offset < end
            {
                return false;
            }
            let Some(next) = f.offset.checked_add(f.bytes) else {
                return false;
            };
            if next > self.bytes {
                return false;
            }
            end = next;
        }
        true
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub binary_sha256: String,
    pub code_sha256: String,
    pub entry: u64,
    pub arg_index: u32,
    pub shape: Shape,
    pub evidence: evidence::Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum LayoutStatus {
    NotApplicable,
    Unknown,
    NotMeasured,
    Measured,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LayoutReport {
    pub definition: String,
    pub binary_sha256: String,
    pub entry: u64,
    pub arg_index: u32,
    pub code_sha256: Option<String>,
    pub evidence_sha256: Option<String>,
    pub status: LayoutStatus,
    pub reason: Option<&'static str>,
    pub truth: Option<Shape>,
    pub total_size_match: Option<bool>,
    pub alignment_match: Option<bool>,
    pub matching_fields: Option<usize>,
    pub missing_fields: Option<usize>,
    pub extra_fields: Option<usize>,
}

/// Only a proven thin pointer's pointee is eligible for D2 comparison. This
/// is an auxiliary research report, not a score/row or ABI aggregate claim.
pub fn compare(
    data: &[u8],
    entry: u64,
    pin: Pin<'_>,
    arg_index: u32,
    output: Option<&str>,
    claim: Option<&[u8]>,
) -> Result<LayoutReport, RecoveryError> {
    let sig = recover(data, entry, pin)?;
    let mut report = LayoutReport {
        definition: format!(
            "rust-physical-layout-v1+{}.{}",
            crate::score::scorer_of(crate::language::Language::Rust),
            &sha256_bytes(include_bytes!("rust_abi.rs"))[..16]
        ),
        binary_sha256: sig.binary_sha256.clone(),
        entry,
        arg_index,
        code_sha256: output.map(|s| sha256_bytes(s.as_bytes())),
        evidence_sha256: claim.map(sha256_bytes),
        status: LayoutStatus::NotApplicable,
        reason: Some("unsupported_signature_or_pointee"),
        truth: None,
        total_size_match: None,
        alignment_match: None,
        matching_fields: None,
        missing_fields: None,
        extra_fields: None,
    };
    if sig.applicability != Applicability::Applicable {
        return Ok(report);
    }
    let Some(param) = sig
        .params
        .iter()
        .find(|p| p.abi_index == Some(arg_index) && p.layout.kind == Kind::Pointer)
    else {
        return Ok(report);
    };
    let Some(truth) = param.layout.pointee.as_deref().and_then(Shape::from_layout) else {
        return Ok(report);
    };
    report.truth = Some(truth.clone());
    report.status = LayoutStatus::Unknown;
    report.reason = Some("missing_evidence");
    let (Some(output), Some(claim)) = (output, claim) else {
        return Ok(report);
    };
    let Ok(mut claim) = serde_json::from_slice::<Claim>(claim) else {
        report.reason = Some("malformed_evidence");
        return Ok(report);
    };
    if claim.binary_sha256 != report.binary_sha256
        || Some(&claim.code_sha256) != report.code_sha256.as_ref()
        || claim.entry != entry
        || claim.arg_index != arg_index
    {
        report.reason = Some("identity_mismatch");
        return Ok(report);
    }
    if !claim.shape.valid() {
        report.reason = Some("invalid_layout");
        return Ok(report);
    }
    let Some(starts) = evidence::starts_in(data, sig.target.arch(), entry, Some(&sig.ranges))
    else {
        report.status = LayoutStatus::NotMeasured;
        report.reason = Some("missing_instruction_index");
        return Ok(report);
    };
    if starts.parts() != sig.ranges || starts.addresses().is_empty() {
        report.status = LayoutStatus::NotMeasured;
        report.reason = Some("incomplete_instruction_index");
        return Ok(report);
    }
    let checked = evidence::validate(&mut claim.evidence, &starts, output);
    let args = claim
        .evidence
        .variables
        .iter()
        .filter(|v| v.arg_index == Some(arg_index))
        .collect::<Vec<_>>();
    if checked.mapped_lines == 0
        || args.len() != 1
        || args[0].addresses.is_empty()
        || args[0].size.map(u64::from) != Some(sig.target.bytes())
        || types::class_of_reported_type(
            &args[0].type_name,
            args[0].size,
            types::DataModel::for_arch(sig.target.arch()),
        ) != TypeClass::Ptr
    {
        report.reason = Some("unmatched_argument");
        return Ok(report);
    }
    let actual: BTreeSet<_> = claim.shape.fields.iter().collect();
    let expected: BTreeSet<_> = truth.fields.iter().collect();
    report.status = LayoutStatus::Measured;
    report.reason = None;
    report.total_size_match = Some(claim.shape.bytes == truth.bytes);
    report.alignment_match = Some(claim.shape.alignment == truth.alignment);
    report.matching_fields = Some(actual.intersection(&expected).count());
    report.missing_fields = Some(expected.difference(&actual).count());
    report.extra_fields = Some(actual.difference(&expected).count());
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, process::Command};

    fn pin(version: &str, target: Target) -> Pin<'_> {
        Pin {
            rustc_version: version,
            target,
        }
    }

    #[test]
    fn coarse_gate_rejects_aggregate_return_unknown_and_wide() {
        let mut s = types::Signature {
            ret: Some(TypeClass::Int(4)),
            params: vec![TypeClass::Ptr, TypeClass::Float(8)],
            ..Default::default()
        };
        assert!(super::super::rust::types_applicable(&s));
        for ty in [
            TypeClass::Struct,
            TypeClass::Array,
            TypeClass::Unknown,
            TypeClass::Int(16),
            TypeClass::Void,
        ] {
            s.params[0] = ty;
            assert!(!coarse_applicable(&s));
        }
        s.params[0] = TypeClass::Bool;
        for ret in [
            None,
            Some(TypeClass::Struct),
            Some(TypeClass::Unknown),
            Some(TypeClass::Int(16)),
        ] {
            s.ret = ret;
            assert!(!coarse_applicable(&s));
        }
        s.ret = Some(TypeClass::Void);
        assert!(coarse_applicable(&s));
    }

    #[test]
    fn detailed_gate_refuses_unresolved_and_hidden_arguments() {
        let mut p = Parameter {
            source_index: 0,
            abi_index: None,
            name: None,
            artificial: false,
            location: Location::Absent,
            layout: Layout::unknown(),
        };
        let ret = Layout::unit();
        assert_eq!(
            classify(&[], &Layout::unknown(), Target::X86_64, false),
            Applicability::UnresolvedReturn
        );
        assert_eq!(
            classify(&[p.clone()], &ret, Target::X86_64, false),
            Applicability::UnresolvedParameter
        );
        p.layout.kind = Kind::Unsigned;
        p.layout.bytes = Some(4);
        assert_eq!(
            classify(&[p.clone()], &ret, Target::X86_64, false),
            Applicability::Applicable
        );
        assert_eq!(
            classify(&[p.clone()], &ret, Target::X86_64, true),
            Applicability::ArtificialOrVariadic
        );
        assert_eq!(
            classify(&[p.clone()], &ret, Target::Aarch64, false),
            Applicability::Applicable
        );
        assert_eq!(
            classify(&[p.clone()], &ret, Target::I686, false),
            Applicability::UnsupportedTarget
        );
        p.artificial = true;
        assert_eq!(
            classify(&[p], &ret, Target::X86_64, false),
            Applicability::ArtificialOrVariadic
        );
    }

    #[test]
    fn build_architectures_map_to_qualified_targets_only() {
        assert_eq!(Target::qualified("x86_64"), Some(Target::X86_64));
        assert_eq!(Target::qualified("aarch64"), Some(Target::Aarch64));
        for arch in ["i686", "armv7", "arm64", "AArch64", ""] {
            assert_eq!(Target::qualified(arch), None, "{arch}");
        }
    }

    #[test]
    fn shape_validation_never_accepts_missing_overlap_or_bad_alignment() {
        let field = Field {
            name: Some("s".into()),
            offset: Some(0),
            alignment: Some(4),
            layout: Layout {
                kind: Kind::Unsigned,
                bytes: Some(4),
                ..Layout::unknown()
            },
        };
        let mut l = Layout {
            kind: Kind::Record,
            bytes: Some(8),
            alignment: Some(4),
            fields: vec![field.clone()],
            ..Layout::unknown()
        };
        assert!(Shape::from_layout(&l).is_some());
        l.fields.push(field.clone());
        assert!(Shape::from_layout(&l).is_none());
        l.fields.pop();
        l.fields[0].offset = None;
        assert!(Shape::from_layout(&l).is_none());
        l.fields[0] = field;
        l.alignment = None;
        assert!(Shape::from_layout(&l).is_none());
        l.alignment = Some(4);
        l.kind = Kind::Variant;
        assert!(Shape::from_layout(&l).is_none());
        assert_eq!(
            recover(b"invalid", 0, pin("release: wrong", Target::X86_64)),
            Err(RecoveryError::UnsupportedCompiler)
        );
    }

    fn fixture(target: Target) -> Option<(tempfile::TempDir, Vec<u8>, String)> {
        let requested = std::env::var_os("FRESHBENCH_RUSTC_ABI");
        let compiler = requested.clone().unwrap_or_else(|| "rustc".into());
        let v = Command::new(&compiler).arg("-Vv").output().ok();
        let version = v
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8(o.stdout).unwrap());
        let Some(version) = version.filter(|v| {
            v.lines().any(|l| l == format!("release: {RELEASE}"))
                && v.lines().any(|l| l == format!("commit-hash: {COMMIT}"))
        }) else {
            assert!(
                requested.is_none(),
                "explicitly requested pinned rustc is unavailable"
            );
            eprintln!("SKIPPED: set FRESHBENCH_RUSTC_ABI to pinned rustc 1.100.1");
            return None;
        };
        let d = tempfile::tempdir().unwrap();
        let obj = d.path().join("abi.o");
        let elf = d.path().join("abi.elf");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rust/abi_inputs.rs");
        let result = Command::new(&compiler)
            .args([
                "--target",
                target.triple(),
                "--crate-name",
                "abi_inputs",
                "--crate-type",
                "lib",
                "--edition",
                "2024",
                "-C",
                "opt-level=0",
                "-C",
                "debuginfo=2",
                "-C",
                "panic=unwind",
                "-C",
                "overflow-checks=no",
                "-C",
                "debug-assertions=no",
                "--emit=obj",
            ])
            .arg("-o")
            .arg(&obj)
            .arg(src)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        // Link with the pinned toolchain's own lld, which links every target
        // here from any host; the object is never executed.
        let host = version
            .lines()
            .find_map(|l| l.strip_prefix("host: "))
            .expect("rustc -Vv names its host");
        let sysroot = Command::new(&compiler)
            .args(["--print", "sysroot"])
            .output()
            .unwrap();
        assert!(sysroot.status.success());
        let lld = Path::new(String::from_utf8(sysroot.stdout).unwrap().trim())
            .join("lib/rustlib")
            .join(host)
            .join("bin/rust-lld");
        let result = Command::new(lld)
            .args([
                "-flavor",
                "gnu",
                "-m",
                match target {
                    Target::X86_64 => "elf_x86_64",
                    Target::I686 => "elf_i386",
                    Target::Aarch64 => "aarch64linux",
                },
                "-e",
                "scalar",
                "-o",
            ])
            .arg(&elf)
            .arg(&obj)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let data = std::fs::read(elf).unwrap();
        Some((d, data, version))
    }
    fn entry(data: &[u8], name: &str) -> u64 {
        crate::dwarf::subprograms(data)
            .unwrap()
            .into_iter()
            .find(|s| s.name.as_deref() == Some(name))
            .unwrap()
            .entry
    }

    #[test]
    fn pinned_compiler_layout_and_abi() {
        lp64_layout_and_abi(Target::X86_64);
    }

    // The M2 Rust builds are x86-64 and AArch64: the same scalar subset
    // qualifies on AAPCS64, and the physical layouts are AArch64's own DWARF.
    #[test]
    fn pinned_aarch64_layout_and_abi() {
        lp64_layout_and_abi(Target::Aarch64);
    }

    fn lp64_layout_and_abi(target: Target) {
        let Some((_d, data, version)) = fixture(target) else {
            return;
        };
        let get = |name| recover(&data, entry(&data, name), pin(&version, target)).unwrap();
        let scalar = get("scalar");
        assert_eq!(scalar.applicability, Applicability::Applicable);
        assert_eq!(
            scalar
                .params
                .iter()
                .map(|p| p.abi_index)
                .collect::<Vec<_>>(),
            vec![Some(0), Some(1), Some(2), Some(3)]
        );
        assert_eq!(scalar.params[3].layout.bytes, Some(8));
        assert_eq!(scalar.params[3].layout.kind, Kind::Pointer);
        assert_eq!(get("unit").applicability, Applicability::Applicable);
        assert_eq!(get("wide").applicability, Applicability::UnsupportedScalar);
        assert_eq!(get("zst").applicability, Applicability::UnsupportedScalar);
        assert_eq!(
            get("by_value").applicability,
            Applicability::AggregateParameter
        );
        assert_eq!(
            get("aggregate_return").applicability,
            Applicability::AggregateReturn
        );
        for name in ["text", "slice", "object"] {
            let s = get(name);
            assert_ne!(s.applicability, Applicability::Applicable);
            assert_eq!(s.params[0].layout.bytes, Some(16));
            assert_eq!(
                s.params[0]
                    .layout
                    .fields
                    .iter()
                    .map(|f| f.offset)
                    .collect::<Vec<_>>(),
                vec![Some(0), Some(8)]
            );
            assert_eq!(s.params[0].abi_index, None);
        }
        for name in ["niche", "tagged", "result"] {
            let s = get(name);
            assert_eq!(s.ret.kind, Kind::Variant);
            assert_ne!(s.applicability, Applicability::Applicable);
            assert!(s.ret.discriminant.is_some());
            assert!(s.ret.variants.len() >= 2);
        }
        let niche = get("niche").ret;
        assert_eq!(niche.bytes, Some(8));
        assert_eq!(niche.discriminant.unwrap().offset, Some(0));
        assert!(niche.variants.iter().any(|v| v.discriminant.is_none()
            && !v.has_discriminant_value
            && !v.has_discriminant_list));
        let c = get("thin").params.remove(0).layout.pointee.unwrap();
        let r = get("rust_record").params.remove(0).layout.pointee.unwrap();
        let c = Shape::from_layout(&c).unwrap();
        let r = Shape::from_layout(&r).unwrap();
        assert_eq!((c.bytes, c.alignment), (24, 8));
        assert_eq!(
            c.fields.iter().map(|f| f.offset).collect::<Vec<_>>(),
            vec![0, 8, 16]
        );
        assert_eq!((r.bytes, r.alignment), (16, 8));
        assert_eq!(
            r.fields.iter().map(|f| f.offset).collect::<Vec<_>>(),
            vec![0, 8, 10]
        );
        // The pin names the target: another target's binary is refused.
        for other in [Target::X86_64, Target::I686, Target::Aarch64] {
            if other != target {
                assert_eq!(
                    recover(&data, scalar.entry, pin(&version, other)),
                    Err(RecoveryError::UnsupportedTarget),
                    "{other:?}"
                );
            }
        }
        let mut wrong_producer = data.clone();
        let producer = b"clang LLVM (rustc version 1.100.1 (20ddd0171 2026-11-25))";
        let offset = wrong_producer
            .windows(producer.len())
            .position(|w| w == producer)
            .unwrap();
        wrong_producer[offset] = b'X';
        assert_eq!(
            recover(&wrong_producer, scalar.entry, pin(&version, target)),
            Err(RecoveryError::UnsupportedDwarf)
        );
        assert_eq!(
            recover(&data, 0, pin(&version, target)),
            Err(RecoveryError::MissingOrAmbiguousFunction)
        );
    }

    #[test]
    fn pinned_i686_layout_not_abi_qualified() {
        let Some((_d, data, version)) = fixture(Target::I686) else {
            return;
        };
        let get = |name| recover(&data, entry(&data, name), pin(&version, Target::I686)).unwrap();
        let s = get("thin");
        assert_eq!(s.applicability, Applicability::UnsupportedTarget);
        assert_eq!(s.params[0].abi_index, None);
        assert_eq!(s.params[0].layout.bytes, Some(4));
        let c = Shape::from_layout(s.params[0].layout.pointee.as_deref().unwrap()).unwrap();
        assert_eq!((c.bytes, c.alignment), (16, 4));
        assert_eq!(
            c.fields.iter().map(|f| f.offset).collect::<Vec<_>>(),
            vec![0, 4, 12]
        );
        assert_eq!(get("text").params[0].layout.bytes, Some(8));
        assert_eq!(get("niche").ret.bytes, Some(4));
    }

    #[test]
    fn comparison_requires_matching_evidence_and_never_scores_unknown() {
        let Some((_d, data, version)) = fixture(Target::X86_64) else {
            return;
        };
        let at = entry(&data, "thin");
        let output = "int f(void *a) { return 0; }";
        let compare_bytes = |claim: Option<&[u8]>| {
            compare(
                &data,
                at,
                pin(&version, Target::X86_64),
                0,
                Some(output),
                claim,
            )
            .unwrap()
        };
        let missing = compare_bytes(None);
        assert_eq!(missing.status, LayoutStatus::Unknown);
        assert!(missing.matching_fields.is_none());
        let mut c = Claim {
            binary_sha256: sha256_bytes(&data),
            code_sha256: sha256_bytes(output.as_bytes()),
            entry: at,
            arg_index: 0,
            shape: missing.truth.unwrap(),
            evidence: evidence::Evidence {
                line_mappings: vec![evidence::LineMap {
                    line: 1,
                    addresses: vec![at],
                }],
                variables: vec![evidence::Variable {
                    name: "a".into(),
                    type_name: "void *".into(),
                    arg_index: Some(0),
                    size: Some(8),
                    addresses: vec![at],
                    ..Default::default()
                }],
                ..Default::default()
            },
        };
        let report = |c: &Claim| compare_bytes(Some(&serde_json::to_vec(c).unwrap()));
        let correct = report(&c);
        assert_eq!(correct.status, LayoutStatus::Measured);
        assert!(correct
            .definition
            .contains(&crate::score::scorer_of(crate::language::Language::Rust)));
        assert_eq!(
            correct.evidence_sha256,
            Some(sha256_bytes(&serde_json::to_vec(&c).unwrap()))
        );
        assert_eq!(correct.matching_fields, Some(3));
        assert_eq!(correct.total_size_match, Some(true));
        c.shape.fields[1].signed = !c.shape.fields[1].signed;
        assert_eq!(report(&c).matching_fields, Some(2));
        assert_eq!(report(&c).missing_fields, Some(1));
        let mut bad = c.clone();
        bad.evidence
            .variables
            .push(bad.evidence.variables[0].clone());
        assert_eq!(report(&bad).reason, Some("unmatched_argument"));
        bad = c.clone();
        bad.shape.fields[1].offset = 0;
        assert_eq!(report(&bad).reason, Some("invalid_layout"));
        bad = c.clone();
        bad.code_sha256 = "wrong".into();
        assert_eq!(report(&bad).reason, Some("identity_mismatch"));
        c.evidence.variables[0].addresses.clear();
        assert_eq!(report(&c).status, LayoutStatus::Unknown);
        c.binary_sha256 = "stale".into();
        assert_eq!(report(&c).reason, Some("identity_mismatch"));
        assert_eq!(
            compare(
                &data,
                entry(&data, "niche"),
                pin(&version, Target::X86_64),
                0,
                None,
                None
            )
            .unwrap()
            .status,
            LayoutStatus::NotApplicable
        );
    }
}
