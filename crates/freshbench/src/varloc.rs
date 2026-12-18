//! R7, variable location by PC (pilot, unpublished): truth and scorer.
//! `docs/rfc-debug-tracks.md` sections 5.1 and 5.3.
//!
//! A debugger shows a variable's value by reading where the variable lives at
//! the stopped PC. The truth is the unstripped build's DWARF: for each variable
//! of an out-of-line subprogram, `DW_AT_location` (one expression, or a
//! location list) as (address range, location), restricted to the two
//! locations a tool can state without DWARF: a register, and a stack slot as
//! `CFA + k`. A tool is scored from the ordinary stripped file on the ranges it
//! exports (`export::Varloc`), matched to the truth's variables one to one by
//! maximum-weight bipartite matching (weight: PC bytes on which both give the
//! same location), never by name. Nothing is executed.
//!
//! What this pilot step reads, and what it says it cannot:
//!
//! * a register (`DW_OP_regN`) and `DW_OP_fbreg` over `DW_AT_frame_base` =
//!   `DW_OP_call_frame_cfa` (GCC on every architecture), optionally followed by
//!   a constant and `DW_OP_plus` (Clang i686 at -O1 and above) are scorable;
//! * `DW_OP_bregN` and `DW_OP_fbreg` over a register frame base (Clang
//!   otherwise) need the CFA rule in force at each PC, which this step does not
//!   interpret: such a variable is counted `not_measured` with its reason,
//!   never converted by a guess;
//! * `DW_OP_entry_value`, `DW_OP_stack_value`, implicit values, constants, a
//!   missing location, dereferenced pointers, pieces, static addresses and
//!   empty ranges are `not_applicable`.
//!
//! The truth is part of an `re-truth` pack (`retruth::Truth::varloc`), so its
//! rules are in `retruth::track_truth_id`. This module is NON_SCORING and not
//! a harness file.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, Result};
use gimli::{AttributeValue, EndianSlice, Operation, RunTimeEndian};
use object::Object;
use serde::{Deserialize, Serialize};

use crate::export::{self, Varloc};
use crate::retruth::Arch;
use crate::unwind::{entry_to_cfa, register_number};

type R<'a> = EndianSlice<'a, RunTimeEndian>;

/// A location the truth can state and a tool can export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LocOut {
    /// a DWARF register number
    Reg { register: u16 },
    /// a stack slot at `CFA + offset`
    Cfa { offset: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangeOut {
    pub start: String,
    /// exclusive
    pub end: String,
    pub loc: LocOut,
}

/// One variable with a scorable location.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VarOut {
    /// the DIE's offset in `.debug_info`: the tie-break of the matching
    pub die: u64,
    /// the entry of the function that holds it
    pub function: String,
    pub ranges: Vec<RangeOut>,
}

/// R7 truth of one binary.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VarlocOut {
    /// sorted by (function, DIE)
    pub variables: Vec<VarOut>,
    /// reason -> variables the truth gives nothing to measure
    pub not_applicable: BTreeMap<String, u32>,
    /// reason -> variables this reader does not convert
    pub not_measured: BTreeMap<String, u32>,
}

fn hx(v: u64) -> String {
    format!("{v:#x}")
}

fn parse_hx(s: &str) -> Result<u64> {
    Ok(u64::from_str_radix(s.trim_start_matches("0x"), 16)?)
}

/// `DW_AT_frame_base` as far as R7 reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameBase {
    /// `CFA + n`
    Cfa(i64),
    /// a register or anything else: needs the CFI row at each PC
    Other,
}

enum Verdict {
    Scorable(LocOut),
    NotApplicable(&'static str),
    NotMeasured(&'static str),
}

fn frame_base(expr: gimli::Expression<R<'_>>, enc: gimli::Encoding) -> FrameBase {
    let mut ops = expr.operations(enc);
    let mut cfa = false;
    let mut add: Option<i64> = None;
    let mut pending: Option<i64> = None;
    loop {
        match ops.next() {
            Ok(Some(Operation::CallFrameCFA)) if !cfa && add.is_none() => cfa = true,
            Ok(Some(Operation::SignedConstant { value })) if cfa && pending.is_none() => {
                pending = Some(value)
            }
            Ok(Some(Operation::UnsignedConstant { value })) if cfa && pending.is_none() => {
                pending = i64::try_from(value).ok()
            }
            Ok(Some(Operation::Plus)) if cfa && pending.is_some() && add.is_none() => {
                add = pending.take()
            }
            Ok(Some(Operation::PlusConstant { value })) if cfa && add.is_none() => {
                add = i64::try_from(value).ok()
            }
            Ok(None) => break,
            _ => return FrameBase::Other,
        }
    }
    match (cfa, add, pending) {
        (true, None, None) => FrameBase::Cfa(0),
        (true, Some(n), None) => FrameBase::Cfa(n),
        _ => FrameBase::Other,
    }
}

fn classify(expr: gimli::Expression<R<'_>>, enc: gimli::Encoding, fb: FrameBase) -> Verdict {
    let mut ops = expr.operations(enc);
    let first = match ops.next() {
        Ok(Some(op)) => op,
        _ => return Verdict::NotMeasured("unreadable_expression"),
    };
    let verdict = match first {
        Operation::Register { register } => Verdict::Scorable(LocOut::Reg {
            register: register.0,
        }),
        Operation::FrameOffset { offset } => match fb {
            FrameBase::Cfa(n) => Verdict::Scorable(LocOut::Cfa { offset: n + offset }),
            FrameBase::Other => return Verdict::NotMeasured("register_frame_base"),
        },
        Operation::RegisterOffset { .. } => return Verdict::NotMeasured("register_based"),
        Operation::EntryValue { .. } => return Verdict::NotApplicable("entry_value"),
        Operation::ImplicitValue { .. }
        | Operation::ImplicitPointer { .. }
        | Operation::StackValue => return Verdict::NotApplicable("implicit_or_stack_value"),
        Operation::Address { .. } => return Verdict::NotApplicable("static_address"),
        Operation::Deref { .. } => return Verdict::NotApplicable("dereferenced"),
        Operation::Piece { .. } => return Verdict::NotApplicable("piece"),
        _ => return Verdict::NotMeasured("unsupported_expression"),
    };
    // anything after the one operation makes it another kind of location
    match ops.next() {
        Ok(None) => verdict,
        Ok(Some(Operation::Piece { .. })) => Verdict::NotApplicable("piece"),
        Ok(Some(Operation::StackValue)) => Verdict::NotApplicable("implicit_or_stack_value"),
        Ok(Some(Operation::Deref { .. })) => Verdict::NotApplicable("dereferenced"),
        _ => Verdict::NotMeasured("unsupported_expression"),
    }
}

struct Walk<'a, 'd> {
    dwarf: &'d gimli::Dwarf<R<'a>>,
    arch: Arch,
    out: VarlocOut,
}

impl<'a> Walk<'a, '_> {
    fn bump(map: &mut BTreeMap<String, u32>, reason: &str) {
        *map.entry(reason.to_string()).or_default() += 1;
    }

    fn start(&self, a: u64) -> u64 {
        if self.arch == Arch::Armv7 {
            a & !1
        } else {
            a
        }
    }

    fn scope(
        &mut self,
        unit: &gimli::Unit<R<'a>>,
        node: gimli::EntriesTreeNode<'_, '_, R<'a>>,
        function: Option<(u64, FrameBase)>,
        scope: &[(u64, u64)],
    ) -> Result<()> {
        let die = node.entry().clone();
        let mut function = function;
        let mut scope = scope.to_vec();
        match die.tag() {
            gimli::DW_TAG_subprogram => {
                // an out-of-line instance: a DIE with code of its own
                let mut ranges = Vec::new();
                let mut it = self.dwarf.die_ranges(unit, &die)?;
                while let Some(r) = it.next()? {
                    if r.begin < r.end {
                        ranges.push((self.start(r.begin), r.end));
                    }
                }
                if ranges.is_empty() {
                    return Ok(()); // an abstract instance: no code, no location
                }
                let entry = match die.attr_value(gimli::DW_AT_low_pc) {
                    Some(AttributeValue::Addr(a)) => a,
                    _ => ranges[0].0,
                };
                let fb = match die.attr_value(gimli::DW_AT_frame_base) {
                    Some(AttributeValue::Exprloc(e)) => frame_base(e, unit.encoding()),
                    _ => FrameBase::Other,
                };
                function = Some((self.start(entry), fb));
                scope = ranges;
            }
            gimli::DW_TAG_lexical_block => {
                let mut ranges = Vec::new();
                let mut it = self.dwarf.die_ranges(unit, &die)?;
                while let Some(r) = it.next()? {
                    if r.begin < r.end {
                        ranges.push((self.start(r.begin), r.end));
                    }
                }
                if !ranges.is_empty() {
                    scope = ranges;
                }
            }
            // inlined variables are outside the pilot (RFC 5.4)
            gimli::DW_TAG_inlined_subroutine => return Ok(()),
            gimli::DW_TAG_formal_parameter | gimli::DW_TAG_variable => {
                if let Some((entry, fb)) = function {
                    self.variable(unit, &die, entry, fb, &scope)?;
                }
                return Ok(());
            }
            _ => {}
        }
        let mut children = node.children();
        while let Some(child) = children.next()? {
            self.scope(unit, child, function, &scope)?;
        }
        Ok(())
    }

    fn variable(
        &mut self,
        unit: &gimli::Unit<R<'a>>,
        die: &gimli::DebuggingInformationEntry<R<'a>>,
        function: u64,
        fb: FrameBase,
        scope: &[(u64, u64)],
    ) -> Result<()> {
        let Some(loc) = die.attr_value(gimli::DW_AT_location) else {
            let reason = if die.attr_value(gimli::DW_AT_const_value).is_some() {
                "const_value"
            } else {
                "no_location"
            };
            Self::bump(&mut self.out.not_applicable, reason);
            return Ok(());
        };
        let enc = unit.encoding();
        let mut pieces: Vec<(u64, u64, Verdict)> = Vec::new();
        match loc {
            AttributeValue::Exprloc(e) => {
                let v = classify(e, enc, fb);
                // one expression holds for the whole scope
                for &(a, b) in scope {
                    let v = match &v {
                        Verdict::Scorable(l) => Verdict::Scorable(*l),
                        Verdict::NotApplicable(r) => Verdict::NotApplicable(r),
                        Verdict::NotMeasured(r) => Verdict::NotMeasured(r),
                    };
                    pieces.push((a, b, v));
                }
            }
            other => {
                let Some(mut list) = self.dwarf.attr_locations(unit, other)? else {
                    Self::bump(&mut self.out.not_measured, "unreadable_location");
                    return Ok(());
                };
                while let Some(entry) = list.next()? {
                    if entry.range.begin >= entry.range.end {
                        // an empty range (a location view): nothing to measure
                        continue;
                    }
                    pieces.push((
                        self.start(entry.range.begin),
                        entry.range.end,
                        classify(entry.data, enc, fb),
                    ));
                }
            }
        }
        let mut ranges = Vec::new();
        let mut reasons_na: BTreeSet<&'static str> = BTreeSet::new();
        let mut reasons_nm: BTreeSet<&'static str> = BTreeSet::new();
        for (a, b, v) in pieces {
            match v {
                Verdict::Scorable(l) => ranges.push(RangeOut {
                    start: hx(a),
                    end: hx(b),
                    loc: l,
                }),
                Verdict::NotApplicable(r) => {
                    reasons_na.insert(r);
                }
                Verdict::NotMeasured(r) => {
                    reasons_nm.insert(r);
                }
            }
        }
        if ranges.is_empty() {
            // counted once, under its first reason
            if let Some(r) = reasons_nm.iter().next() {
                Self::bump(&mut self.out.not_measured, r);
            } else if let Some(r) = reasons_na.iter().next() {
                Self::bump(&mut self.out.not_applicable, r);
            } else {
                Self::bump(&mut self.out.not_applicable, "empty_ranges");
            }
            return Ok(());
        }
        ranges.sort_by(|a, b| {
            (
                parse_hx(&a.start).unwrap_or(0),
                parse_hx(&a.end).unwrap_or(0),
            )
                .cmp(&(
                    parse_hx(&b.start).unwrap_or(0),
                    parse_hx(&b.end).unwrap_or(0),
                ))
        });
        // the DIE's offset in .debug_info, as `dwarf::subprograms` reports it
        let cu = unit.header.offset().0 as u64;
        self.out.variables.push(VarOut {
            die: cu + die.offset().0 as u64,
            function: hx(function),
            ranges,
        });
        Ok(())
    }
}

/// The R7 truth of one unstripped build.
pub fn truth(data: &[u8]) -> Result<VarlocOut> {
    let file = object::File::parse(data)?;
    let arch = Arch::of(file.architecture())?;
    crate::dwarf::with_dwarf(&file, |dwarf| {
        let mut w = Walk {
            dwarf,
            arch,
            out: VarlocOut::default(),
        };
        let mut headers = dwarf.units();
        while let Some(h) = headers.next()? {
            let unit = dwarf.unit(h)?;
            let mut tree = unit.entries_tree(None)?;
            let root = tree.root()?;
            w.scope(&unit, root, None, &[])?;
        }
        w.out
            .variables
            .sort_by(|a, b| (&a.function, a.die).cmp(&(&b.function, b.die)));
        Ok(w.out)
    })
}

// ---- the scorer -----------------------------------------------------------

/// R7 counts for one (tool, binary), in PC bytes. Rates are derived.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    /// functions with at least one scorable truth variable
    pub functions: u32,
    /// bytes of truth with a scorable location (the recall denominator)
    pub truth_bytes: u64,
    /// bytes the tool claims inside scorable truth ranges, unmatched variables
    /// included (the precision denominator)
    pub claimed_bytes: u64,
    /// bytes of the matched pairs on which both give the same location
    pub equal_bytes: u64,
    /// variables of the tool in a function the truth has no scorable variable in
    pub extra_variables: u32,
    /// registers the tool named that the architecture's table does not hold
    pub unknown_registers: u32,
}

impl Score {
    pub fn recall(&self) -> Option<f64> {
        (self.truth_bytes > 0).then(|| self.equal_bytes as f64 / self.truth_bytes as f64)
    }

    /// Undefined (not 1) when the tool claims nothing inside scorable truth.
    pub fn precision(&self) -> Option<f64> {
        (self.claimed_bytes > 0).then(|| self.equal_bytes as f64 / self.claimed_bytes as f64)
    }
}

type Span = (u64, u64, LocOut);

fn tool_spans(arch: Arch, v: &export::VarEntry, unknown: &mut u32) -> Vec<Span> {
    let c = entry_to_cfa(arch);
    v.ranges
        .iter()
        .filter_map(|r| {
            let loc = match &r.loc {
                export::Loc::Reg { reg } => match register_number(arch, reg) {
                    Some(n) => LocOut::Reg { register: n },
                    None => {
                        *unknown += 1;
                        return None;
                    }
                },
                export::Loc::Slot { sp_offset } => LocOut::Cfa {
                    offset: sp_offset - c,
                },
            };
            Some((r.start, r.end, loc))
        })
        .collect()
}

fn truth_spans(v: &VarOut) -> Result<Vec<Span>> {
    v.ranges
        .iter()
        .map(|r| Ok((parse_hx(&r.start)?, parse_hx(&r.end)?, r.loc)))
        .collect()
}

/// Bytes on which both lists give the same location.
fn equal_bytes(a: &[Span], b: &[Span]) -> u64 {
    let mut total = 0;
    for &(s1, e1, l1) in a {
        for &(s2, e2, l2) in b {
            if l1 == l2 {
                let (s, e) = (s1.max(s2), e1.min(e2));
                if s < e {
                    total += e - s;
                }
            }
        }
    }
    total
}

/// The union of the spans' PC intervals, sorted and merged.
fn union(spans: impl Iterator<Item = (u64, u64)>) -> Vec<(u64, u64)> {
    crate::dwarf::normalize_ranges(spans.collect())
}

fn bytes_inside(spans: &[Span], area: &[(u64, u64)]) -> u64 {
    let own = union(spans.iter().map(|s| (s.0, s.1)));
    let mut total = 0;
    for &(s1, e1) in &own {
        for &(s2, e2) in area {
            let (s, e) = (s1.max(s2), e1.min(e2));
            if s < e {
                total += e - s;
            }
        }
    }
    total
}

/// The maximum-weight one-to-one matching of rows to columns (the Hungarian
/// algorithm on the negated weights, padded to a square). Returns, for each
/// row, the column it is matched to, if any. Deterministic: no randomness, and
/// ties are decided by the weights the caller perturbs (see [`score`]).
fn assign(weights: &[Vec<i128>]) -> Vec<Option<usize>> {
    let rows = weights.len();
    let cols = weights.first().map_or(0, Vec::len);
    let n = rows.max(cols);
    if n == 0 {
        return Vec::new();
    }
    // 1-indexed potentials, as in the classic formulation
    let cost = |i: usize, j: usize| -> i128 {
        if i < rows && j < cols {
            -weights[i][j]
        } else {
            0
        }
    };
    let inf = i128::MAX / 4;
    let (mut u, mut v) = (vec![0i128; n + 1], vec![0i128; n + 1]);
    let (mut p, mut way) = (vec![0usize; n + 1], vec![0usize; n + 1]);
    for i in 1..=n {
        p[0] = i;
        let mut j0 = 0;
        let mut minv = vec![inf; n + 1];
        let mut used = vec![false; n + 1];
        loop {
            used[j0] = true;
            let (i0, mut delta, mut j1) = (p[j0], inf, 0);
            for j in 1..=n {
                if !used[j] {
                    let cur = cost(i0 - 1, j - 1) - u[i0] - v[j];
                    if cur < minv[j] {
                        minv[j] = cur;
                        way[j] = j0;
                    }
                    if minv[j] < delta {
                        delta = minv[j];
                        j1 = j;
                    }
                }
            }
            for j in 0..=n {
                if used[j] {
                    u[p[j]] += delta;
                    v[j] -= delta;
                } else {
                    minv[j] -= delta;
                }
            }
            j0 = j1;
            if p[j0] == 0 {
                break;
            }
        }
        loop {
            let j1 = way[j0];
            p[j0] = p[j1];
            j0 = j1;
            if j0 == 0 {
                break;
            }
        }
    }
    let mut out = vec![None; rows];
    for j in 1..=n {
        let i = p[j];
        if i >= 1 && i - 1 < rows && j - 1 < cols {
            out[i - 1] = Some(j - 1);
        }
    }
    out
}

/// Score a tool's export against the truth (`arch`: the pack's name).
pub fn score(arch: &str, truth: &VarlocOut, tool: &Varloc) -> Result<Score> {
    let arch = match arch {
        "x86_64" => Arch::X86_64,
        "i686" => Arch::I686,
        "aarch64" => Arch::Aarch64,
        "armv7" => Arch::Armv7,
        other => bail!("architecture {other:?} has no R7 rules"),
    };
    type Group<'a> = (Vec<&'a VarOut>, Vec<(usize, &'a export::VarEntry)>);
    let mut by_function: BTreeMap<u64, Group> = BTreeMap::new();
    for v in &truth.variables {
        by_function
            .entry(parse_hx(&v.function)?)
            .or_default()
            .0
            .push(v);
    }
    for (i, v) in tool.vars.iter().enumerate() {
        by_function.entry(v.function).or_default().1.push((i, v));
    }
    let mut out = Score::default();
    for (_, (mut tv, tool_vars)) in by_function {
        if tv.is_empty() {
            out.extra_variables += tool_vars.len() as u32;
            continue;
        }
        out.functions += 1;
        // the DWARF order breaks ties: lower DIE offset first
        tv.sort_by_key(|v| v.die);
        let truth_spans: Vec<Vec<Span>> =
            tv.iter().map(|v| truth_spans(v)).collect::<Result<_>>()?;
        let area = union(truth_spans.iter().flatten().map(|s| (s.0, s.1)));
        out.truth_bytes += truth_spans
            .iter()
            .map(|s| s.iter().map(|x| x.1 - x.0).sum::<u64>())
            .sum::<u64>();
        let mut unknown = 0;
        let tool_spans: Vec<Vec<Span>> = tool_vars
            .iter()
            .map(|(_, v)| tool_spans(arch, v, &mut unknown))
            .collect();
        out.unknown_registers += unknown;
        out.claimed_bytes += tool_spans
            .iter()
            .map(|s| bytes_inside(s, &area))
            .sum::<u64>();
        let (nd, nt) = (truth_spans.len() as i128, tool_spans.len() as i128);
        if nt == 0 {
            continue;
        }
        // weight: equal bytes, scaled past every tie-break term; the tie-break
        // prefers lower DIE offsets first, then the tool's earlier listing
        let s = nt * nt + 1;
        let scale = (nd * s + nt + 1) * (nd.min(nt) + 1);
        let bytes: Vec<Vec<u64>> = truth_spans
            .iter()
            .map(|d| tool_spans.iter().map(|t| equal_bytes(d, t)).collect())
            .collect();
        let weights: Vec<Vec<i128>> = bytes
            .iter()
            .enumerate()
            .map(|(d, row)| {
                row.iter()
                    .enumerate()
                    .map(|(t, &b)| i128::from(b) * scale + (nd - d as i128) * s + (nt - t as i128))
                    .collect()
            })
            .collect();
        for (d, matched) in assign(&weights).into_iter().enumerate() {
            if let Some(t) = matched {
                out.equal_bytes += bytes[d][t];
            }
        }
    }
    Ok(out)
}
