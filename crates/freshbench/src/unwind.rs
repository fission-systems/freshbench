//! R6, unwind at direct call sites (pilot): truth and scorer.
//! `docs/rfc-debug-tracks.md` sections 5.1-5.2 and 7.
//!
//! A debugger draws a backtrace from the frame state at each call: where the
//! caller's frame is and where the return address is. The truth is the CFI row
//! in force at each direct call instruction of project code in the unstripped
//! build (`.eh_frame` on x86-64, i686 and AArch64; `.debug_frame` on ARMv7),
//! read with `gimli`; the call instructions come from the `--emit-relocs` link
//! ([`retruth::direct_call_sites`]). A tool is scored from the no-unwind
//! stripped file, on the numbers it exports (`export::Unwind`), against that
//! truth. No disassembler, debugger or tool is truth, and nothing is executed.
//!
//! What is compared is `CFA - SP`: the CFA is defined by the ABI (the stack
//! pointer value before the call instruction that entered the function), so a
//! tool's `sp_depth` (bytes below the entry stack pointer) converts to it with
//! one constant per architecture ([`entry_to_cfa`]); nothing is fitted per
//! function or per tool. Where the truth's CFA rule names the frame pointer,
//! `CFA - SP` cannot be derived from the row alone, and the site is not
//! comparable: it is counted, never guessed.
//!
//! The truth is part of an `re-truth` pack (`retruth::Truth::unwind`), so its
//! rules are in `retruth::track_truth_id`. This module is NON_SCORING and not
//! a harness file: it moves neither `score::SCORER` nor `reuse::harness_sha256`.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, Context, Result};
use gimli::{
    BaseAddresses, CfaRule, DebugFrame, EhFrame, EndianSlice, RegisterRule, RunTimeEndian,
    UnwindContext, UnwindSection,
};
use object::{Object, ObjectSection};
use serde::{Deserialize, Serialize};

use crate::export::Unwind;
use crate::retruth::{self, Arch};

type R<'a> = EndianSlice<'a, RunTimeEndian>;

/// Bytes between the CFA and the stack pointer on entry to a function: the
/// return address a call pushes (x86), nothing on a link-register machine.
/// `CFA - SP = sp_depth + C` and `cfa_offset = sp_offset - C`.
pub fn entry_to_cfa(arch: Arch) -> i64 {
    match arch {
        Arch::X86_64 => 8,
        Arch::I686 => 4,
        Arch::Aarch64 | Arch::Armv7 => 0,
    }
}

/// The DWARF number of the stack pointer.
pub fn sp_register(arch: Arch) -> u16 {
    match arch {
        Arch::X86_64 => 7,
        Arch::I686 => 4,
        Arch::Aarch64 => 31,
        Arch::Armv7 => 13,
    }
}

/// The DWARF number of the return-address column.
pub fn ra_register(arch: Arch) -> u16 {
    match arch {
        Arch::X86_64 => 16,
        Arch::I686 => 8,
        Arch::Aarch64 => 30,
        Arch::Armv7 => 14,
    }
}

/// The DWARF number of a register named as the ABI does (one fixed table per
/// architecture); `None` for a name the table does not hold.
pub fn register_number(arch: Arch, name: &str) -> Option<u16> {
    let name = name.to_ascii_lowercase();
    match arch {
        Arch::X86_64 => {
            const NAMES: [&str; 8] = ["rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp"];
            if let Some(i) = NAMES.iter().position(|n| *n == name) {
                return Some(i as u16);
            }
            if name == "rip" {
                return Some(16);
            }
            let n: u16 = name.strip_prefix('r')?.parse().ok()?;
            (8..=15).contains(&n).then_some(n)
        }
        Arch::I686 => {
            const NAMES: [&str; 8] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];
            if let Some(i) = NAMES.iter().position(|n| *n == name) {
                return Some(i as u16);
            }
            (name == "eip").then_some(8)
        }
        Arch::Aarch64 => match name.as_str() {
            "sp" => Some(31),
            "fp" => Some(29),
            "lr" => Some(30),
            _ => {
                let n: u16 = name.strip_prefix('x')?.parse().ok()?;
                (n <= 30).then_some(n)
            }
        },
        Arch::Armv7 => match name.as_str() {
            "sp" => Some(13),
            "lr" => Some(14),
            "pc" => Some(15),
            "fp" => Some(11),
            "ip" => Some(12),
            _ => {
                let n: u16 = name.strip_prefix('r')?.parse().ok()?;
                (n <= 15).then_some(n)
            }
        },
    }
}

// ---- the truth ------------------------------------------------------------

/// How the CFI row says to find the CFA at a site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CfaOut {
    /// `CFA = SP + offset`: `CFA - SP` is `offset`
    Sp { offset: i64 },
    /// `CFA = register + offset` with another register (the frame pointer):
    /// not comparable
    Register { register: u16, offset: i64 },
    /// a DWARF expression (for example GCC i686 `main` realigning the stack)
    Expression,
}

/// Where the row says the return address is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RaOut {
    /// saved at `CFA + cfa_offset`
    Slot { cfa_offset: i64 },
    /// still in a register (a link register not yet saved)
    Register { register: u16 },
    /// a rule this reader does not interpret
    Other,
}

/// A callee-saved register's slot, `CFA + cfa_offset`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SavedOut {
    pub register: u16,
    pub cfa_offset: i64,
}

/// The truth at one direct call instruction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteOut {
    pub site: String,
    /// the entry of the function that holds it
    pub caller: String,
    pub cfa: CfaOut,
    /// registers with an `offset(N)` rule, the return-address column excluded
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved: Vec<SavedOut>,
    pub ra: RaOut,
}

/// R6 truth of one binary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnwindOut {
    /// `measured`, or `not_applicable` when the file has no CFI section
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// the sections the rows were read from, sorted
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<String>,
    /// direct call instructions of project code with no CFI row: code without
    /// CFI is `not_applicable` for R6, never a tool failure (RFC 5.1)
    pub without_cfi: u32,
    /// sorted by address
    pub sites: Vec<SiteOut>,
}

fn hx(v: u64) -> String {
    format!("{v:#x}")
}

fn parse_hx(s: &str) -> Result<u64> {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).with_context(|| format!("address {s:?}"))
}

/// One CFI row read at an address.
struct Row {
    cfa: CfaOut,
    saved: Vec<SavedOut>,
    ra: RaOut,
}

fn row_at<'a, S>(
    section: &S,
    bases: &BaseAddresses,
    ctx: &mut UnwindContext<usize>,
    arch: Arch,
    address: u64,
) -> Option<Row>
where
    S: UnwindSection<R<'a>>,
{
    // a Thumb function's FDE may start at its address with bit 0 set
    let candidates = if arch == Arch::Armv7 {
        vec![address, address | 1]
    } else {
        vec![address]
    };
    for a in candidates {
        let Ok(fde) = section.fde_for_address(bases, a, S::cie_from_offset) else {
            continue;
        };
        let ra_column = fde.cie().return_address_register().0;
        let Ok(row) = fde.unwind_info_for_address(section, bases, ctx, a) else {
            continue;
        };
        let sp = sp_register(arch);
        let cfa = match row.cfa() {
            CfaRule::RegisterAndOffset { register, offset } if register.0 == sp => {
                CfaOut::Sp { offset: *offset }
            }
            CfaRule::RegisterAndOffset { register, offset } => CfaOut::Register {
                register: register.0,
                offset: *offset,
            },
            CfaRule::Expression(_) => CfaOut::Expression,
        };
        let mut saved = Vec::new();
        for (reg, rule) in row.registers() {
            if let RegisterRule::Offset(n) = rule {
                if reg.0 != ra_column {
                    saved.push(SavedOut {
                        register: reg.0,
                        cfa_offset: *n,
                    });
                }
            }
        }
        saved.sort();
        let ra = match row.register(gimli::Register(ra_column)) {
            Some(RegisterRule::Offset(n)) => RaOut::Slot { cfa_offset: n },
            // no rule, or "same value": the column still holds the value it had
            // on entry, a link register on AArch64 and ARM
            None | Some(RegisterRule::SameValue) => RaOut::Register {
                register: ra_column,
            },
            Some(RegisterRule::Register(r)) => RaOut::Register { register: r.0 },
            Some(_) => RaOut::Other,
        };
        return Some(Row { cfa, saved, ra });
    }
    None
}

/// The R6 truth of one `--emit-relocs` unstripped build: a row per direct call
/// instruction of project code. The rows come from the CFI section the
/// architecture uses (`.eh_frame`; `.debug_frame` on ARMv7); a site the first
/// section has no FDE for is looked up in the other one, and every section a
/// row came from is named in `sections` (the M1 builds carry the project's CFI
/// in the preferred section, but a build with other flags, such as the golden
/// fixture's Clang x86 files, keeps it in `.debug_frame`).
pub fn truth(data: &[u8]) -> Result<UnwindOut> {
    let file = object::File::parse(data).context("not an object file")?;
    let arch = Arch::of(file.architecture())?;
    let calls = retruth::direct_call_sites(data)?;
    let preferred: [&str; 2] = if arch == Arch::Armv7 {
        [".debug_frame", ".eh_frame"]
    } else {
        [".eh_frame", ".debug_frame"]
    };
    let mut present: Vec<(&str, u64, Vec<u8>)> = Vec::new();
    for name in preferred {
        if let Some(sec) = file.section_by_name(name) {
            present.push((name, sec.address(), sec.uncompressed_data()?.into_owned()));
        }
    }
    if present.is_empty() {
        return Ok(UnwindOut {
            status: "not_applicable".into(),
            reason: Some("the file has no .eh_frame or .debug_frame".into()),
            sections: Vec::new(),
            without_cfi: calls.len() as u32,
            sites: Vec::new(),
        });
    }
    let endian = if file.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let address_size = if file.is_64() { 8 } else { 4 };
    let text = file.section_by_name(".text").map(|t| t.address());
    let mut ctx = UnwindContext::new();
    let mut sites = Vec::new();
    let mut used: BTreeSet<&str> = BTreeSet::new();
    let mut without_cfi = 0u32;
    for c in calls {
        let mut found = None;
        for (name, addr, bytes) in &present {
            let mut bases = BaseAddresses::default().set_eh_frame(*addr);
            if let Some(t) = text {
                bases = bases.set_text(t);
            }
            let row = if *name == ".eh_frame" {
                let mut s = EhFrame::new(bytes, endian);
                s.set_address_size(address_size);
                row_at(&s, &bases, &mut ctx, arch, c.site)
            } else {
                let mut s = DebugFrame::new(bytes, endian);
                s.set_address_size(address_size);
                row_at(&s, &bases, &mut ctx, arch, c.site)
            };
            if let Some(r) = row {
                found = Some((*name, r));
                break;
            }
        }
        match found {
            Some((name, r)) => {
                used.insert(name);
                sites.push(SiteOut {
                    site: hx(c.site),
                    caller: hx(c.caller),
                    cfa: r.cfa,
                    saved: r.saved,
                    ra: r.ra,
                });
            }
            None => without_cfi += 1,
        }
    }
    Ok(UnwindOut {
        status: "measured".into(),
        reason: None,
        sections: used.into_iter().map(str::to_string).collect(),
        without_cfi,
        sites,
    })
}

// ---- the scorer -----------------------------------------------------------

/// What a binary's R6 comes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// the truth has no call site with CFI: nothing to measure, for every tool
    NotApplicable,
    /// call sites exist and none has an SP-based CFA (every Clang AArch64
    /// build): `not_measured`, never `pass`
    NotMeasured,
    /// at least one comparable site: the rates are reported
    Measured,
}

/// R6 counts for one (tool, binary). Rates are derived, never stored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Score {
    /// the truth's call sites with a CFI row
    pub scored: u32,
    /// of those, sites whose CFA rule is SP-based
    pub comparable: u32,
    /// comparable sites where the tool's `CFA - SP` equals the truth's
    pub depth_exact: u32,
    /// comparable sites the tool listed with another depth
    pub depth_wrong: u32,
    /// comparable sites the tool did not list: a miss
    pub depth_missing: u32,
    /// sites the tool listed that are not scored sites; reported apart, they
    /// do not change depth exactness
    pub extra: u32,
    /// (site, register, CFA offset) in the truth
    pub saved_truth: u32,
    /// in the tool's answer, on scored sites
    pub saved_tool: u32,
    /// in both
    pub saved_match: u32,
    /// registers the tool named that the architecture's table does not hold
    pub saved_unknown_register: u32,
    /// AArch64 and ARMv7 sites whose return address is saved in a slot
    pub ra_scored: u32,
    /// of those, sites where the tool's slot equals the truth's
    pub ra_exact: u32,
    /// sites where the truth has the return address still in a register
    pub ra_in_register: u32,
}

impl Score {
    /// The headline: depth exactness over comparable sites.
    pub fn depth_exactness(&self) -> Option<f64> {
        (self.comparable > 0).then(|| f64::from(self.depth_exact) / f64::from(self.comparable))
    }

    /// Published beside the headline, always: comparable sites over scored.
    pub fn comparable_rate(&self) -> Option<f64> {
        (self.scored > 0).then(|| f64::from(self.comparable) / f64::from(self.scored))
    }

    pub fn saved_recall(&self) -> Option<f64> {
        (self.saved_truth > 0).then(|| f64::from(self.saved_match) / f64::from(self.saved_truth))
    }

    pub fn saved_precision(&self) -> Option<f64> {
        (self.saved_tool > 0).then(|| f64::from(self.saved_match) / f64::from(self.saved_tool))
    }

    pub fn outcome(&self) -> Outcome {
        match (self.scored, self.comparable) {
            (0, _) => Outcome::NotApplicable,
            (_, 0) => Outcome::NotMeasured,
            _ => Outcome::Measured,
        }
    }
}

/// Score a tool's export against the truth. `arch` is the truth pack's
/// architecture name (`x86_64`, `i686`, `aarch64`, `armv7`).
pub fn score(arch: &str, truth: &UnwindOut, tool: &Unwind) -> Result<Score> {
    let arch = parse_arch(arch)?;
    let c = entry_to_cfa(arch);
    let mut tool_sites: BTreeMap<u64, &crate::export::UnwindSite> = BTreeMap::new();
    for s in &tool.sites {
        if tool_sites.insert(s.site, s).is_some() {
            bail!("site {:#x} listed twice", s.site);
        }
    }
    let mut out = Score::default();
    let mut truth_sites = BTreeSet::new();
    for t in &truth.sites {
        let site = parse_hx(&t.site)?;
        truth_sites.insert(site);
        out.scored += 1;
        let listed = tool_sites.get(&site).copied();
        if let CfaOut::Sp { offset } = &t.cfa {
            out.comparable += 1;
            match listed {
                Some(s) if s.sp_depth + c == *offset => out.depth_exact += 1,
                Some(_) => out.depth_wrong += 1,
                None => out.depth_missing += 1,
            }
        }
        out.saved_truth += t.saved.len() as u32;
        let truth_saved: BTreeSet<(u16, i64)> =
            t.saved.iter().map(|s| (s.register, s.cfa_offset)).collect();
        if let Some(s) = listed {
            let mut claimed = BTreeSet::new();
            let mut unknown = 0u32;
            for slot in &s.saved {
                match register_number(arch, &slot.reg) {
                    Some(r) => {
                        claimed.insert((r, slot.sp_offset - c));
                    }
                    // a claim that cannot match: it lowers precision
                    None => unknown += 1,
                }
            }
            out.saved_unknown_register += unknown;
            out.saved_tool += claimed.len() as u32 + unknown;
            out.saved_match += claimed.intersection(&truth_saved).count() as u32;
        }
        if matches!(arch, Arch::Aarch64 | Arch::Armv7) {
            match &t.ra {
                RaOut::Slot { cfa_offset } => {
                    out.ra_scored += 1;
                    if listed
                        .and_then(|s| s.ra)
                        .is_some_and(|ra| ra.sp_offset - c == *cfa_offset)
                    {
                        out.ra_exact += 1;
                    }
                }
                RaOut::Register { .. } => out.ra_in_register += 1,
                RaOut::Other => {}
            }
        }
    }
    out.extra = tool_sites
        .keys()
        .filter(|a| !truth_sites.contains(a))
        .count() as u32;
    Ok(out)
}

fn parse_arch(name: &str) -> Result<Arch> {
    Ok(match name {
        "x86_64" => Arch::X86_64,
        "i686" => Arch::I686,
        "aarch64" => Arch::Aarch64,
        "armv7" => Arch::Armv7,
        other => bail!("architecture {other:?} has no R6 rules"),
    })
}
