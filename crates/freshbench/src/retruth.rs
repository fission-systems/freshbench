//! RE-track truth packs: `freshbench re-truth build` (docs/re-truth.md;
//! `docs/rfc-re-tool-tracks.md` 5.1-5.5, 7.2, phase 2 of 8.5).
//!
//! The truth of the call-graph (R1), jump-table (R2) and cross-reference (R3)
//! tracks comes from compiler and linker metadata of a binary rebuilt with
//! `-Wl,--emit-relocs`: static relocations, DWARF call sites, the symbol table,
//! `.rela.plt` and clang's `.llvm_jump_table_sizes`. No decoder decides an
//! expected answer. `llvm-objdump -d` of the same binary is the audit of RFC
//! 5.2 (D3(a)): it can mark a caller `truth_incomplete` (left out of the call
//! graph's precision, kept in its recall) and never adds an edge.
//!
//! One pack per (build, project): gzip JSON with sorted keys and no
//! timestamp. A binary is keyed by the sha256 of the M1 *stripped* file (what
//! a tool sees) and its functions by `FunctionIdentity` (#89) of the M1
//! unstripped file. A rebuilt binary whose stripped bytes are not M1's is
//! refused, never re-keyed: its entry says why and holds no truth.
//!
//! What the metadata cannot say is recorded as such, never guessed:
//! - x86 relocations do not tell a call from a jump, so an edge seen only in a
//!   relocation has kind `unknown` there (`call`/`tail` come from DWARF, or
//!   from the relocation type on AArch64 and ARM);
//! - an x86-64 RIP-relative reference through a section symbol is `S + A + 4 +
//!   k` with `k` the size (0, 1, 2 or 4) of an immediate after the
//!   displacement, which only a decoder knows; when the candidates reach two
//!   objects the reference is `ambiguous`, not added, and the caller is
//!   `truth_incomplete` for cross-references (the same holds for an ARM
//!   PC-relative literal through a section symbol, whose bias is unknown);
//! - AArch64 and ARM jump tables have no relocations: `not_measured`.
//!
//! This module is NON_SCORING and not a harness file (D14): it moves neither
//! `score::SCORER` nor `reuse::harness_sha256`. Its own identity is
//! [`track_truth_id`], a hash of this file, carried by every pack.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use object::{Object, ObjectSection, ObjectSymbol, ObjectSymbolTable, RelocationTarget};
use serde::{Deserialize, Serialize};

use crate::boundaries::TrueFunction;
use crate::manifest::sha256_bytes;

/// Format tag of a pack.
pub const FORMAT: &str = "freshbench-re-truth/1";

/// The identity of this truth builder (RFC 8.3, `track_truth_id`): a hash of
/// every source a pack's contents depend on (this module, the load-image rule,
/// the function list and PLT ranges of `boundaries.rs`, the DIEs of
/// `dwarf.rs`, `identity.rs`'s symbols and keys, the manifest reader) and of
/// the locked versions of the ELF and DWARF readers (`object`, `gimli`). A
/// pack built by other rules or readers carries another id.
pub fn track_truth_id() -> String {
    let mut all = Vec::new();
    for (name, text) in truth_id_inputs() {
        let text: Vec<u8> = text.bytes().filter(|&b| b != b'\r').collect();
        all.extend_from_slice(format!("{name}\0{}\0", text.len()).as_bytes());
        all.extend_from_slice(&text);
    }
    format!("re-truth-1+{}", &sha256_bytes(&all)[..16])
}

/// What [`track_truth_id`] hashes: (label, contents).
fn truth_id_inputs() -> Vec<(&'static str, String)> {
    vec![
        ("retruth.rs", include_str!("retruth.rs").to_string()),
        ("unwind.rs", include_str!("unwind.rs").to_string()),
        ("varloc.rs", include_str!("varloc.rs").to_string()),
        (
            "retruth_image.rs",
            include_str!("retruth_image.rs").to_string(),
        ),
        ("boundaries.rs", include_str!("boundaries.rs").to_string()),
        ("dwarf.rs", include_str!("dwarf.rs").to_string()),
        ("identity.rs", include_str!("identity.rs").to_string()),
        ("manifest.rs", include_str!("manifest.rs").to_string()),
        ("readers", locked_readers()),
    ]
}

/// The Cargo.lock entries of the readers the truth is extracted with.
fn locked_readers() -> String {
    include_str!("../../../Cargo.lock")
        .split("[[package]]")
        .filter(|p| {
            p.lines()
                .any(|l| l == "name = \"object\"" || l == "name = \"gimli\"")
        })
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The evidence labels of RFC 5.1 (and `plt_jump_slot` for an import that
/// `.rela.plt` names).
pub mod evidence {
    pub const RELOC: &str = "reloc";
    pub const DWARF_CALL_SITE: &str = "dwarf_call_site";
    pub const PLT_JUMP_SLOT: &str = "plt_jump_slot";
    pub const LLVM_JT_SIZES: &str = "llvm_jt_sizes";
}

/// Sections whose relocations are unwind or exception data, not code or data
/// references (`.eh_frame` relocations point at every function).
const UNWIND: [&str; 6] = [
    ".eh_frame",
    ".eh_frame_hdr",
    ".ARM.exidx",
    ".ARM.extab",
    ".gcc_except_table",
    ".debug_frame",
];

const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const STT_SECTION: u8 = 3;
const STT_TLS: u8 = 6;
const STT_GNU_IFUNC: u8 = 10;
const STB_LOCAL: u8 = 0;

fn hx(v: u64) -> String {
    format!("{v:#x}")
}

// ---- the pack -------------------------------------------------------------

/// One (build, project).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pack {
    pub format: String,
    pub track_truth_id: String,
    /// `score::SCORER` of the build that wrote the pack
    pub scorer_c: String,
    pub lang: String,
    pub build: String,
    pub project: String,
    pub arch: String,
    pub inputs: PackInputs,
    /// sorted by name
    pub binaries: Vec<BinaryTruth>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackInputs {
    /// sha256 of the uncompressed corpus manifest the identities come from
    pub manifest_sha256: String,
    /// the version line of the strip tool (`freshbench prepare`'s strip)
    pub strip_tool: String,
    /// the version line of `llvm-objdump` (the audit)
    pub audit_tool: String,
    /// [`IDENTITY_RULE`]
    pub identity_rule: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryStatus {
    /// truth extracted from a rebuild whose identity was verified
    Measured,
    /// no truth: the rebuild is not M1's binary (`not_measured` for R1-R3)
    Refused,
}

/// One binary of the pack.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BinaryTruth {
    pub binary: String,
    pub status: BinaryStatus,
    /// why it was refused, with what differs
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<Refusal>,
    /// sha256 of the M1 stripped file: what a tool sees
    pub binary_sha256: String,
    /// sha256 of the M1 unstripped file: the `FunctionIdentity` binary
    pub unstripped_sha256: String,
    /// sha256 of the plain link (M1's own link, rebuilt)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plain_sha256: Option<String>,
    /// sha256 of the plain link stripped as M1 was: must be `binary_sha256`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plain_stripped_sha256: Option<String>,
    /// sha256 of the relocation copy the truth is read from
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relocs_sha256: Option<String>,
    /// what of the relocation copy was compared with the plain link and M1
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compared: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truth: Option<Truth>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    /// `not_rebuilt`, `stripped_sha256_mismatch`, `relocs_copy_missing`,
    /// `relocs_copy_differs`, `dwarf_mismatch`, `no_relocations`, `unreadable`
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detail: Vec<String>,
}

/// The truth of one binary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Truth {
    pub arch: String,
    /// sorted by entry
    pub functions: Vec<FunctionOut>,
    pub callgraph: CallgraphOut,
    pub jumptables: JumptablesOut,
    pub xrefs: XrefsOut,
    pub audit: AuditOut,
    /// R6: the CFI row at each direct call instruction of project code
    /// (`docs/rfc-debug-tracks.md` 5.2). Absent in a pack built before R6,
    /// which carries another `track_truth_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unwind: Option<crate::unwind::UnwindOut>,
    /// R7: the scorable variable locations of project functions
    /// (`docs/rfc-debug-tracks.md` 5.3), with what could not be converted and why
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub varloc: Option<crate::varloc::VarlocOut>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FunctionOut {
    /// entry address, Thumb bit cleared
    pub entry: String,
    /// every address range (a split function's cold part too)
    pub parts: Vec<[String; 2]>,
    /// function symbols at the entry
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// has DWARF (the project's code), not runtime or linker code
    pub project: bool,
    /// `FunctionIdentity::key` (`<unstripped sha256>:<entry>:<DIE>`) when one
    /// subprogram DIE has this entry
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// subprogram DIEs at the entry (several: folded or aliased functions)
    pub dies: u32,
    /// `DW_TAG_call_site` without a callee in this function; absent when its
    /// compilation unit has no call-site DIEs (O0): not measured, not zero
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indirect_call_sites: Option<u32>,
    /// tracks whose precision this function's truth cannot support
    /// (`callgraph` from the audit, `xrefs` from an ambiguous reference)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub truth_incomplete: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EdgeOut {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<String>,
    /// `tail` when any evidence shows a jump to the callee in place of a call
    /// (`DW_AT_call_tail_call` true, a jump relocation type, an x86 `jmp`/`jcc`
    /// opcode), else `call` when any shows a call, else `unknown`. A caller that
    /// both calls and tail-calls one callee has `tail` and `also_call`: the
    /// tail-edge metric counts it, the edge set has it once.
    pub kind: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub also_call: bool,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallgraphOut {
    /// function-level edges, multiplicity ignored, sorted
    pub edges: Vec<EdgeOut>,
    /// functions whose address is stored in data or computed by code
    pub address_taken: Vec<String>,
    pub dwarf_call_sites: u32,
    /// relocations and call sites that name a callee the truth could not place,
    /// by reason; none of them is an edge
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unresolved: BTreeMap<String, u32>,
    /// callers the metadata itself cannot give every edge of (`ifunc`,
    /// `got_reference_to_import`, `opcode_unknown`): `truth_incomplete` for
    /// `callgraph`, as the audit's
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub incomplete: Vec<MetadataIncomplete>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetadataIncomplete {
    pub function: String,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TableOut {
    /// the table's address in read-only data
    pub table: String,
    /// the functions whose code refers to it
    pub functions: Vec<String>,
    pub entries: u32,
    /// distinct targets, sorted
    pub targets: Vec<String>,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JumptablesOut {
    /// `measured` (x86 family) or `not_measured`
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub tables: Vec<TableOut>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RefOut {
    /// the referring function's entry
    pub from: String,
    /// the start of what it refers to
    pub to: String,
    /// `object` (a data symbol with a size), `label` (a data symbol without
    /// one: string literals, constants), `address` (no symbol), `function`
    /// (a function's address, also in `address_taken`), `jump_table`
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbiguousOut {
    pub from: String,
    /// `pc_bias` (x86-64 immediate size), `pc_bias_unknown` (ARM literal),
    /// `movw_movt_unpaired`, `no_object`
    pub reason: String,
    /// what each candidate address reaches
    pub candidates: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct XrefsOut {
    /// (function, target) pairs, sorted
    pub refs: Vec<RefOut>,
    /// references the metadata cannot place exactly: not in `refs`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ambiguous: Vec<AmbiguousOut>,
    /// code relocation types this builder does not read, by `<arch>:<type>`
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unhandled_relocations: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IncompleteOut {
    pub function: String,
    /// decoded callees the metadata does not have (`0x...` or `import:<name>`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// decoded direct calls to an address that is no function entry or PLT
    /// stub (a veneer, a mid-function target)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmapped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuditOut {
    /// `done` or `not_run`
    pub status: String,
    /// functions with at least one decoded direct call or tail jump
    pub callers: u32,
    pub truth_incomplete: Vec<IncompleteOut>,
    /// `.llvm_jump_table_sizes` records that disagree with the relocation
    /// tables (a cross-check, never truth)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jt_sizes_mismatches: Vec<String>,
}

// ---- reading the binary ---------------------------------------------------

/// The architectures of M1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    I686,
    Aarch64,
    Armv7,
}

impl Arch {
    pub fn as_str(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::I686 => "i686",
            Arch::Aarch64 => "aarch64",
            Arch::Armv7 => "armv7",
        }
    }

    pub fn of(a: object::Architecture) -> Result<Arch> {
        Ok(match a {
            object::Architecture::X86_64 => Arch::X86_64,
            object::Architecture::I386 => Arch::I686,
            object::Architecture::Aarch64 => Arch::Aarch64,
            object::Architecture::Arm => Arch::Armv7,
            other => bail!("architecture {other:?} has no RE truth rules"),
        })
    }

    fn clear(self, a: u64) -> u64 {
        if self == Arch::Armv7 {
            a & !1
        } else {
            a
        }
    }

    fn is_x86(self) -> bool {
        matches!(self, Arch::X86_64 | Arch::I686)
    }
}

/// What a relocation type means for the truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// a call or a jump to a function: `tail` when the type says which
    Branch {
        tail: Option<bool>,
    },
    /// an absolute address (`S + A`)
    Abs,
    /// a PC-relative value (`S + A - P`)
    Pc,
    /// `S + A - GOT`
    GotOff,
    /// through the GOT entry of a named symbol
    GotSym,
    /// the low or high half of an absolute address (ARM MOVW / MOVT)
    MovLo,
    MovHi,
    /// not read (TLS, the GOT base, ...)
    Other,
}

/// The class of `r_type` on `arch` (RFC 5.3: a PC32 to a function is a call
/// on i386 and an address on x86-64).
pub fn class(arch: Arch, r_type: object::elf::RelocationType) -> Class {
    use object::elf::*;
    match arch {
        Arch::X86_64 => match r_type {
            R_X86_64_PLT32 => Class::Branch { tail: None },
            R_X86_64_PC32 | R_X86_64_PC64 => Class::Pc,
            R_X86_64_64 | R_X86_64_32 | R_X86_64_32S => Class::Abs,
            R_X86_64_GOTOFF64 => Class::GotOff,
            R_X86_64_GOTPCREL
            | R_X86_64_GOTPCRELX
            | R_X86_64_REX_GOTPCRELX
            | R_X86_64_GOT32
            | R_X86_64_GOTPCREL64 => Class::GotSym,
            _ => Class::Other,
        },
        Arch::I686 => match r_type {
            R_386_PC32 | R_386_PLT32 => Class::Branch { tail: None },
            R_386_32 => Class::Abs,
            R_386_GOTOFF => Class::GotOff,
            R_386_GOT32 | R_386_GOT32X => Class::GotSym,
            _ => Class::Other,
        },
        Arch::Aarch64 => match r_type {
            R_AARCH64_CALL26 => Class::Branch { tail: Some(false) },
            R_AARCH64_JUMP26 => Class::Branch { tail: Some(true) },
            R_AARCH64_ABS64
            | R_AARCH64_ABS32
            | R_AARCH64_ADR_PREL_PG_HI21
            | R_AARCH64_ADR_PREL_PG_HI21_NC
            | R_AARCH64_ADR_PREL_LO21
            | R_AARCH64_ADD_ABS_LO12_NC
            | R_AARCH64_LDST8_ABS_LO12_NC
            | R_AARCH64_LDST16_ABS_LO12_NC
            | R_AARCH64_LDST32_ABS_LO12_NC
            | R_AARCH64_LDST64_ABS_LO12_NC
            | R_AARCH64_LDST128_ABS_LO12_NC
            | R_AARCH64_LD_PREL_LO19
            | R_AARCH64_MOVW_UABS_G0
            | R_AARCH64_MOVW_UABS_G0_NC
            | R_AARCH64_MOVW_UABS_G1
            | R_AARCH64_MOVW_UABS_G1_NC
            | R_AARCH64_MOVW_UABS_G2
            | R_AARCH64_MOVW_UABS_G2_NC
            | R_AARCH64_MOVW_UABS_G3 => Class::Abs,
            R_AARCH64_PREL64 | R_AARCH64_PREL32 => Class::Pc,
            R_AARCH64_ADR_GOT_PAGE | R_AARCH64_LD64_GOT_LO12_NC | R_AARCH64_LD64_GOTPAGE_LO15 => {
                Class::GotSym
            }
            _ => Class::Other,
        },
        Arch::Armv7 => match r_type {
            R_ARM_THM_PC22 | R_ARM_CALL => Class::Branch { tail: Some(false) },
            R_ARM_THM_JUMP24 | R_ARM_JUMP24 | R_ARM_THM_JUMP19 => {
                Class::Branch { tail: Some(true) }
            }
            R_ARM_PC24 => Class::Branch { tail: None },
            R_ARM_ABS32 => Class::Abs,
            R_ARM_REL32 => Class::Pc,
            R_ARM_GOTOFF => Class::GotOff,
            R_ARM_GOT32 | R_ARM_GOT_PREL | R_ARM_GOT_ABS => Class::GotSym,
            R_ARM_MOVW_ABS_NC | R_ARM_THM_MOVW_ABS_NC => Class::MovLo,
            R_ARM_MOVT_ABS | R_ARM_THM_MOVT_ABS => Class::MovHi,
            _ => Class::Other,
        },
    }
}

#[derive(Clone, Debug)]
struct Sym {
    name: String,
    value: u64,
    size: u64,
    typ: u8,
    bind: u8,
    defined: bool,
}

impl Sym {
    /// A symbol a reference can be identified by: not a section symbol, not
    /// nameless, not an ARM/AArch64 mapping symbol (`$a`, `$t`, `$d`, `$x`).
    fn named(&self) -> bool {
        self.typ != STT_SECTION && !self.name.is_empty() && !is_mapping_symbol(&self.name)
    }
}

#[derive(Clone, Debug)]
struct Sect {
    addr: u64,
    size: u64,
    exec: bool,
    write: bool,
    alloc: bool,
}

/// One static relocation, in a linked file: `place` is a virtual address.
#[derive(Clone, Debug)]
struct Rel {
    place: u64,
    r_type: object::elf::RelocationType,
    sym: usize,
    /// RELA's addend; None for REL, whose addend is in the place
    addend: Option<i64>,
    /// the 4 bytes at the place (REL addends, ARM branch and MOVW/MOVT fields)
    bytes: Option<[u8; 4]>,
    /// the 2 bytes before the place: on x86 the opcode or ModRM byte(s) the
    /// displacement follows ([`x86_site_role`])
    before: Option<[u8; 2]>,
    /// the relocated section is executable
    code: bool,
    /// the relocated section is writable
    write: bool,
}

/// A DWARF call site.
#[derive(Clone, Debug)]
struct Site {
    /// `DW_AT_call_pc`, else the return address minus one: inside the call
    pc: Option<u64>,
    /// global `.debug_info` offset of the callee DIE
    origin: Option<u64>,
    tail: bool,
}

/// What a callee DIE names.
#[derive(Clone, Debug, Default)]
struct DieName {
    name: Option<String>,
    linkage: Option<String>,
}

struct Dwarf {
    sites: Vec<Site>,
    names: BTreeMap<u64, DieName>,
    /// compilation units (header offsets) that have call-site DIEs
    cus_with_sites: BTreeSet<u64>,
    /// `DW_AT_producer` of each compilation unit (header offset)
    producers: BTreeMap<u64, String>,
}

/// Everything the rules read from one ELF file.
struct Model {
    arch: Arch,
    syms: Vec<Sym>,
    sects: Vec<Sect>,
    relocs: Vec<Rel>,
    got: Option<u64>,
    /// names of `.rela.plt` / `.rel.plt` JUMP_SLOT relocations
    jump_slots: BTreeSet<String>,
    /// `.llvm_jump_table_sizes`: (table address, entries)
    jt_sizes: Option<Vec<(u64, u64)>>,
}

fn st_info(s: &object::Symbol<'_, '_>) -> (u8, u8) {
    match s.flags() {
        object::SymbolFlags::Elf { st_info, .. } => (st_info.0 & 0xf, st_info.0 >> 4),
        _ => (0, 0),
    }
}

fn read_model(data: &[u8]) -> Result<Model> {
    let f = object::File::parse(data).context("not an object file")?;
    let arch = Arch::of(f.architecture())?;
    let little = f.is_little_endian();
    if !little {
        bail!("big-endian files have no RE truth rules");
    }
    let mut syms = Vec::new();
    if let Some(t) = f.symbol_table() {
        let mut by_index: BTreeMap<usize, Sym> = BTreeMap::new();
        for s in t.symbols() {
            let (typ, bind) = st_info(&s);
            by_index.insert(
                s.index().0,
                Sym {
                    name: s.name().unwrap_or("").to_string(),
                    value: s.address(),
                    size: s.size(),
                    typ,
                    bind,
                    defined: !s.is_undefined(),
                },
            );
        }
        let n = by_index.keys().next_back().map_or(0, |k| k + 1);
        syms = (0..n)
            .map(|i| {
                by_index.remove(&i).unwrap_or(Sym {
                    name: String::new(),
                    value: 0,
                    size: 0,
                    typ: 0,
                    bind: 0,
                    defined: false,
                })
            })
            .collect();
    }
    let mut sects = Vec::new();
    let mut relocs = Vec::new();
    for s in f.sections() {
        let flags = match s.flags() {
            object::SectionFlags::Elf { sh_flags, .. } => sh_flags.0,
            _ => 0,
        };
        let name = s.name().unwrap_or("").to_string();
        let sect = Sect {
            addr: s.address(),
            size: s.size(),
            exec: flags & object::elf::SHF_EXECINSTR.0 != 0,
            write: flags & object::elf::SHF_WRITE.0 != 0,
            alloc: flags & object::elf::SHF_ALLOC.0 != 0,
        };
        if sect.alloc && !UNWIND.contains(&name.as_str()) {
            let bytes = s.data().unwrap_or(&[]);
            for (place, r) in s.relocations() {
                let object::RelocationFlags::Elf { r_type } = r.flags() else {
                    continue;
                };
                let RelocationTarget::Symbol(idx) = r.target() else {
                    continue;
                };
                let off = place.wrapping_sub(sect.addr) as usize;
                let word = bytes
                    .get(off..off.saturating_add(4))
                    .and_then(|b| <[u8; 4]>::try_from(b).ok());
                let before = off
                    .checked_sub(2)
                    .and_then(|o| bytes.get(o..off))
                    .and_then(|b| <[u8; 2]>::try_from(b).ok());
                relocs.push(Rel {
                    place,
                    r_type,
                    sym: idx.0,
                    addend: (!r.has_implicit_addend()).then(|| r.addend()),
                    bytes: word,
                    before,
                    code: sect.exec,
                    write: sect.write,
                });
            }
        }
        sects.push(sect);
    }
    let got = syms
        .iter()
        .find(|s| s.name == "_GLOBAL_OFFSET_TABLE_" && s.defined)
        .map(|s| s.value);
    let mut jump_slots = BTreeSet::new();
    let slot_type = match arch {
        Arch::X86_64 => object::elf::R_X86_64_JUMP_SLOT,
        Arch::I686 => object::elf::R_386_JMP_SLOT,
        Arch::Aarch64 => object::elf::R_AARCH64_JUMP_SLOT,
        Arch::Armv7 => object::elf::R_ARM_JUMP_SLOT,
    };
    if let (Some(rels), Some(dynsym)) = (f.dynamic_relocations(), f.dynamic_symbol_table()) {
        for (_, r) in rels {
            if r.flags() != (object::RelocationFlags::Elf { r_type: slot_type }) {
                continue;
            }
            if let RelocationTarget::Symbol(i) = r.target() {
                if let Ok(s) = dynsym.symbol_by_index(i) {
                    if let Ok(n) = s.name() {
                        jump_slots.insert(clean_name(n).to_string());
                    }
                }
            }
        }
    }
    let jt_sizes = f
        .section_by_name(".llvm_jump_table_sizes")
        .and_then(|s| s.data().ok())
        .map(|d| {
            let w = if f.is_64() { 8 } else { 4 };
            d.chunks_exact(2 * w)
                .map(|c| (le(&c[..w]), le(&c[w..])))
                .collect()
        });
    Ok(Model {
        arch,
        syms,
        sects,
        relocs,
        got,
        jump_slots,
        jt_sizes,
    })
}

fn le(b: &[u8]) -> u64 {
    b.iter()
        .rev()
        .fold(0u64, |acc, &x| (acc << 8) | u64::from(x))
}

/// A label of data the compiler made (a string literal's `.LC0`, `.L.str`): a
/// local, named, not-a-function symbol; never a section anchor.
fn is_label(s: &Sym) -> bool {
    s.named() && s.bind == STB_LOCAL && s.typ != STT_FUNC && !s.name.starts_with(".LANCHOR")
}

/// `$a`, `$t`, `$d`, `$x`, optionally `.<suffix>`: they mark code and data
/// inside sections, they name nothing.
pub fn is_mapping_symbol(n: &str) -> bool {
    let base = n.split('.').next().unwrap_or(n);
    matches!(base, "$a" | "$t" | "$d" | "$x")
}

/// `puts@GLIBC_2.2.5` -> `puts`.
fn clean_name(n: &str) -> &str {
    n.split('@').next().unwrap_or(n)
}

fn dwarf_calls(data: &[u8]) -> Result<Dwarf> {
    use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
    use std::borrow::Cow;
    let file = object::File::parse(data)?;
    let load = |id: gimli::SectionId| -> Result<Cow<[u8]>, object::Error> {
        match file.section_by_name(id.name()) {
            Some(s) => s.uncompressed_data(),
            None => Ok(Cow::Borrowed(&[][..])),
        }
    };
    let owned = gimli::DwarfSections::load(load)?;
    let dwarf = owned.borrow(|s| EndianSlice::new(s, RunTimeEndian::Little));
    let mut out = Dwarf {
        sites: Vec::new(),
        names: BTreeMap::new(),
        cus_with_sites: BTreeSet::new(),
        producers: BTreeMap::new(),
    };
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        let unit = dwarf.unit(header)?;
        let u = unit.unit_ref(&dwarf);
        let cu = unit.header.offset().0 as u64;
        let string = |v: Option<AttributeValue<_>>| {
            v.and_then(|v| u.attr_string(v).ok())
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
        };
        let mut cursor = unit.entries();
        while let Some(die) = cursor.next_dfs()? {
            let at = cu + die.offset().0 as u64;
            if die.tag() == gimli::DW_TAG_compile_unit {
                if let Some(p) = string(die.attr_value(gimli::DW_AT_producer)) {
                    out.producers.insert(cu, p);
                }
                continue;
            }
            if die.tag() == gimli::DW_TAG_subprogram {
                out.names.insert(
                    at,
                    DieName {
                        name: string(die.attr_value(gimli::DW_AT_name)),
                        linkage: string(
                            die.attr_value(gimli::DW_AT_linkage_name)
                                .or_else(|| die.attr_value(gimli::DW_AT_MIPS_linkage_name)),
                        ),
                    },
                );
                continue;
            }
            let gnu = die.tag() == gimli::DW_TAG_GNU_call_site;
            if die.tag() != gimli::DW_TAG_call_site && !gnu {
                continue;
            }
            out.cus_with_sites.insert(cu);
            let origin = die
                .attr_value(gimli::DW_AT_call_origin)
                .or_else(|| die.attr_value(gimli::DW_AT_abstract_origin))
                .and_then(|v| match v {
                    AttributeValue::UnitRef(o) => Some(cu + o.0 as u64),
                    AttributeValue::DebugInfoRef(o) => Some(o.0 as u64),
                    _ => None,
                });
            let tail = flag_value(die.attr_value(gimli::DW_AT_call_tail_call))
                || flag_value(die.attr_value(gimli::DW_AT_GNU_tail_call));
            let addr = |a| {
                die.attr_value(a)
                    .and_then(|v| u.attr_address(v).ok().flatten())
            };
            let ret = addr(gimli::DW_AT_call_return_pc).or_else(|| {
                if gnu {
                    addr(gimli::DW_AT_low_pc)
                } else {
                    None
                }
            });
            let pc = site_pc(addr(gimli::DW_AT_call_pc), ret);
            out.sites.push(Site { pc, origin, tail });
        }
    }
    Ok(out)
}

/// The value of a flag attribute: `DW_FORM_flag_present` is true, `DW_FORM_flag`
/// is its byte (a flag of 0 is false, not "present"), absent is false.
pub fn flag_value<R: gimli::Reader>(v: Option<gimli::AttributeValue<R>>) -> bool {
    match v {
        None => false,
        Some(gimli::AttributeValue::Flag(b)) => b,
        Some(_) => true,
    }
}

/// An address inside a call site's instruction: `DW_AT_call_pc`, else the
/// return address minus one (a call that ends its function returns to the
/// next function's first byte).
pub fn site_pc(call_pc: Option<u64>, return_pc: Option<u64>) -> Option<u64> {
    call_pc.or_else(|| return_pc.map(|r| r.saturating_sub(1)))
}

// ---- deriving the truth ---------------------------------------------------

/// The functions of the binary and where an address falls.
struct Functions {
    list: Vec<TrueFunction>,
    /// (lo, hi, index), sorted
    parts: Vec<(u64, u64, usize)>,
    entries: BTreeMap<u64, usize>,
}

impl Functions {
    fn new(list: Vec<TrueFunction>) -> Functions {
        let mut parts = Vec::new();
        let mut entries = BTreeMap::new();
        for (i, f) in list.iter().enumerate() {
            entries.insert(f.start, i);
            for &(lo, hi) in &f.parts {
                parts.push((lo, hi, i));
            }
        }
        parts.sort_unstable();
        Functions {
            list,
            parts,
            entries,
        }
    }

    /// The function whose code holds `a`.
    fn at(&self, a: u64) -> Option<usize> {
        let i = self.parts.partition_point(|&(lo, _, _)| lo <= a);
        (0..i)
            .rev()
            .take(8)
            .find(|&j| self.parts[j].0 <= a && a < self.parts[j].1)
            .map(|j| self.parts[j].2)
    }

    fn entry(&self, a: u64) -> Option<usize> {
        self.entries.get(&a).copied()
    }
}

/// The callee of an edge.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Callee {
    Entry(u64),
    Import(String),
}

impl Callee {
    fn describe(&self) -> String {
        match self {
            Callee::Entry(a) => hx(*a),
            Callee::Import(n) => format!("import:{n}"),
        }
    }
}

#[derive(Default)]
struct EdgeAcc {
    tail: bool,
    call: bool,
    evidence: BTreeSet<&'static str>,
}

/// What a data address is, for cross-references.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Entity {
    Object { start: u64, name: String },
    Label { start: u64, name: String },
    Function(u64),
    Address(u64),
}

impl Entity {
    fn describe(&self) -> String {
        match self {
            Entity::Object { start, name } => format!("object:{name}@{}", hx(*start)),
            Entity::Label { start, name } => format!("label:{name}@{}", hx(*start)),
            Entity::Function(a) => format!("function@{}", hx(*a)),
            Entity::Address(a) => format!("address@{}", hx(*a)),
        }
    }
}

/// The truth of one binary before the audit.
pub struct Derived {
    arch: Arch,
    funcs: Functions,
    edges: BTreeMap<(usize, Callee), EdgeAcc>,
    address_taken: BTreeSet<u64>,
    unresolved: BTreeMap<String, u32>,
    dwarf_sites: u32,
    indirect: BTreeMap<usize, u32>,
    measured_cus: BTreeSet<u64>,
    refs: BTreeMap<(usize, u64, String), Option<String>>,
    ambiguous: Vec<(usize, String, Vec<String>)>,
    unhandled: BTreeMap<String, u32>,
    tables: Option<Vec<TableOut>>,
    jt_sizes_mismatches: Vec<String>,
    names: std::collections::HashMap<u64, Vec<String>>,
    subprograms: Vec<crate::dwarf::Subprogram>,
    /// PLT sections (`boundaries::plt_ranges`)
    plt: Vec<(u64, u64)>,
    /// callers whose edges the metadata cannot all name, with why
    cg_incomplete: BTreeMap<usize, BTreeSet<String>>,
}

/// The value of a relocation's place in a linked REL file, sign-extended.
fn rel_word(r: &Rel) -> Option<i64> {
    r.bytes.map(|b| i64::from(i32::from_le_bytes(b)))
}

/// The destination of an ARM-family branch read from its instruction
/// (the REL addend of R_ARM_THM_CALL & co. is the instruction's offset).
pub fn arm_branch_dest(
    r_type: object::elf::RelocationType,
    place: u64,
    bytes: [u8; 4],
) -> Option<u64> {
    use object::elf::*;
    let p = place as i64;
    let sext = |v: u32, bits: u32| -> i64 { ((v << (32 - bits)) as i32 >> (32 - bits)) as i64 };
    match r_type {
        R_ARM_THM_PC22 | R_ARM_THM_JUMP24 => {
            let h1 = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
            let h2 = u32::from(u16::from_le_bytes([bytes[2], bytes[3]]));
            let s = (h1 >> 10) & 1;
            let j1 = (h2 >> 13) & 1;
            let j2 = (h2 >> 11) & 1;
            let i1 = !(j1 ^ s) & 1;
            let i2 = !(j2 ^ s) & 1;
            let imm =
                (s << 24) | (i1 << 23) | (i2 << 22) | ((h1 & 0x3ff) << 12) | ((h2 & 0x7ff) << 1);
            let off = sext(imm, 25);
            // BLX (bit 12 clear) switches to ARM state: the target is word-aligned
            let base = if r_type == R_ARM_THM_PC22 && h2 & 0x1000 == 0 {
                (p + 4) & !3
            } else {
                p + 4
            };
            Some((base + off) as u64)
        }
        R_ARM_THM_JUMP19 => {
            let h1 = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
            let h2 = u32::from(u16::from_le_bytes([bytes[2], bytes[3]]));
            let s = (h1 >> 10) & 1;
            let j1 = (h2 >> 13) & 1;
            let j2 = (h2 >> 11) & 1;
            let imm =
                (s << 20) | (j2 << 19) | (j1 << 18) | ((h1 & 0x3f) << 12) | ((h2 & 0x7ff) << 1);
            Some((p + 4 + sext(imm, 21)) as u64)
        }
        R_ARM_CALL | R_ARM_JUMP24 | R_ARM_PC24 => {
            let w = u32::from_le_bytes(bytes);
            let mut off = sext((w & 0xff_ffff) << 2, 26);
            if w >> 28 == 0xf {
                off += i64::from((w >> 24) & 1) << 1; // BLX imm: H bit
            }
            Some((p + 8 + off) as u64)
        }
        _ => None,
    }
}

/// The 16-bit immediate of an ARM or Thumb-2 MOVW/MOVT.
pub fn arm_mov_imm(r_type: object::elf::RelocationType, bytes: [u8; 4]) -> Option<u64> {
    use object::elf::*;
    match r_type {
        R_ARM_THM_MOVW_ABS_NC | R_ARM_THM_MOVT_ABS => {
            let h1 = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
            let h2 = u32::from(u16::from_le_bytes([bytes[2], bytes[3]]));
            let imm4 = h1 & 0xf;
            let i = (h1 >> 10) & 1;
            let imm3 = (h2 >> 12) & 7;
            let imm8 = h2 & 0xff;
            Some(u64::from((imm4 << 12) | (i << 11) | (imm3 << 8) | imm8))
        }
        R_ARM_MOVW_ABS_NC | R_ARM_MOVT_ABS => {
            let w = u32::from_le_bytes(bytes);
            Some(u64::from(((w >> 4) & 0xf000) | (w & 0xfff)))
        }
        _ => None,
    }
}

/// Where a code relocation through a section symbol points, as candidates:
/// one address when the metadata fixes it, the four `S + A + 4 + k` of an
/// x86-64 RIP-relative reference (the immediate after the displacement,
/// `k` in 0, 1, 2, 4, is not in the metadata), none when it cannot say.
pub fn section_ref_candidates(arch: Arch, class: Class, sa: Option<i64>, place: u64) -> Vec<u64> {
    match (arch, class, sa) {
        (Arch::X86_64, Class::Pc, Some(sa)) => [4u64, 5, 6, 8]
            .iter()
            .map(|k| (sa as u64).wrapping_add(*k))
            .collect(),
        (_, Class::Abs | Class::GotOff, Some(sa)) => vec![sa as u64],
        (Arch::Aarch64, Class::Pc, Some(sa)) => vec![sa as u64],
        _ => {
            let _ = place;
            Vec::new()
        }
    }
}

impl Model {
    fn sect_of(&self, a: u64) -> Option<&Sect> {
        self.sects
            .iter()
            .find(|s| s.alloc && s.size > 0 && s.addr <= a && a < s.addr + s.size)
    }

    /// `S + A` of a relocation (the address it designates, before any
    /// instruction bias), from the addend or, for REL, from the place.
    fn s_plus_a(&self, r: &Rel, class: Class) -> Option<i64> {
        let s = self.syms.get(r.sym)?.value as i64;
        if let Some(a) = r.addend {
            return Some(s.wrapping_add(a));
        }
        let v = rel_word(r)?;
        let p = r.place as i64;
        match class {
            // V = S + A
            Class::Abs => Some(v & 0xffff_ffff),
            // V = S + A - P
            Class::Pc => Some(v.wrapping_add(p) & 0xffff_ffff),
            // V = S + A - GOT
            Class::GotOff => self.got.map(|g| (v.wrapping_add(g as i64)) & 0xffff_ffff),
            _ => None,
        }
    }

    /// The function a branch relocation reaches, if it reaches an entry.
    fn branch_dest(&self, r: &Rel) -> Option<u64> {
        let a = self.arch;
        if a == Arch::Armv7 {
            return r
                .bytes
                .and_then(|b| arm_branch_dest(r.r_type, r.place, b))
                .map(|d| a.clear(d));
        }
        let s = self.syms.get(r.sym)?.value as i64;
        let sa = match r.addend {
            Some(add) => s.wrapping_add(add),
            // i386: V = S + A - P
            None => rel_word(r)?.wrapping_add(r.place as i64),
        };
        let bias = if a.is_x86() { 4 } else { 0 };
        let d = sa.wrapping_add(bias) as u64;
        Some(if a == Arch::I686 { d & 0xffff_ffff } else { d })
    }

    /// What a data address is: the object holding it, else a symbol at it,
    /// else the address itself.
    fn entity_at(&self, a: u64, funcs: &Functions) -> Entity {
        if let Some(f) = funcs.entry(self.arch.clear(a)) {
            if self.sect_of(a).is_some_and(|s| s.exec) {
                return Entity::Function(funcs.list[f].start);
            }
        }
        let mut objects: Vec<&Sym> = self
            .syms
            .iter()
            .filter(|s| {
                s.defined
                    && s.named()
                    && matches!(s.typ, STT_OBJECT | STT_TLS)
                    && s.size > 0
                    && s.value <= a
                    && a < s.value + s.size
            })
            .collect();
        objects.sort_by(|x, y| (x.value, x.size, &x.name).cmp(&(y.value, y.size, &y.name)));
        if let Some(o) = objects.first() {
            return Entity::Object {
                start: o.value,
                name: o.name.clone(),
            };
        }
        let mut labels: Vec<&Sym> = self
            .syms
            .iter()
            .filter(|s| s.defined && s.value == a && is_label(s))
            .collect();
        labels.sort_by(|x, y| x.name.cmp(&y.name));
        if let Some(l) = labels.first() {
            return Entity::Label {
                start: a,
                name: l.name.clone(),
            };
        }
        Entity::Address(a)
    }

    /// The entity a named symbol is.
    fn entity_of_sym(&self, s: &Sym, funcs: &Functions) -> Entity {
        let a = self.arch.clear(s.value);
        if s.typ == STT_FUNC || funcs.entry(a).is_some() && self.sect_of(a).is_some_and(|x| x.exec)
        {
            return Entity::Function(a);
        }
        if matches!(s.typ, STT_OBJECT | STT_TLS) && s.size > 0 {
            return Entity::Object {
                start: s.value,
                name: s.name.clone(),
            };
        }
        // a symbol without a size (a string literal's label) may still lie in
        // an object; a global one (a linker symbol such as `__bss_start`) is no
        // label of what it points at
        match self.entity_at(s.value, funcs) {
            Entity::Address(_) if is_label(s) => Entity::Label {
                start: s.value,
                name: s.name.clone(),
            },
            e => e,
        }
    }
}

/// Every candidate's entity; one distinct entity places the reference.
fn place_candidates(m: &Model, cands: &[u64], funcs: &Functions) -> Result<Entity, Vec<String>> {
    let found: Vec<Entity> = cands.iter().map(|&c| m.entity_at(c, funcs)).collect();
    if found.len() == 1 {
        return Ok(found[0].clone());
    }
    // several candidates (the x86-64 immediate size): placed only when every
    // one is inside the same object; an address no object holds, a label (no
    // extent) or two objects leave it ambiguous
    match &found[0] {
        Entity::Object { start, .. }
            if found
                .iter()
                .all(|e| matches!(e, Entity::Object { start: s, .. } if s == start)) =>
        {
            Ok(found[0].clone())
        }
        _ => Err(found.iter().map(Entity::describe).collect()),
    }
}

/// Derive the truth of one binary from its metadata.
pub fn derive(data: &[u8]) -> Result<Derived> {
    derive_from(data, true)
}

/// The call edges the relocations alone give (no DWARF call site): what the
/// relocation rules decide, kind included.
pub fn relocation_edges(data: &[u8]) -> Result<Vec<EdgeOut>> {
    let d = derive_from(data, false)?;
    Ok(finish(&d, "", None).callgraph.edges)
}

fn derive_from(data: &[u8], with_dwarf: bool) -> Result<Derived> {
    let m = read_model(data)?;
    if !m.relocs.iter().any(|r| r.code) {
        bail!("no static relocations in code: not linked with --emit-relocs");
    }
    let mut dw = dwarf_calls(data)?;
    if !with_dwarf {
        dw.sites.clear();
    }
    let d = Derived {
        arch: m.arch,
        funcs: Functions::new(crate::boundaries::truth(data)?),
        edges: BTreeMap::new(),
        address_taken: BTreeSet::new(),
        unresolved: BTreeMap::new(),
        dwarf_sites: dw.sites.len() as u32,
        indirect: BTreeMap::new(),
        measured_cus: dw.cus_with_sites.clone(),
        refs: BTreeMap::new(),
        ambiguous: Vec::new(),
        unhandled: BTreeMap::new(),
        tables: None,
        jt_sizes_mismatches: Vec::new(),
        names: crate::identity::function_symbols(data)?,
        subprograms: crate::dwarf::subprograms(data)?,
        plt: crate::boundaries::plt_ranges(data)?,
        cg_incomplete: BTreeMap::new(),
    };
    Ok(apply_rules(&m, &dw, d))
}

/// A direct call instruction of project code (R6, `docs/rfc-debug-tracks.md`
/// section 7): the unit the unwind track scores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CallSite {
    /// the call instruction's address, Thumb bit cleared
    pub site: u64,
    /// the entry of the project function that holds it
    pub caller: u64,
}

/// Every direct call instruction of a project function that a relocation of
/// an `--emit-relocs` link names, sorted by address, once each.
///
/// The address is the relocation's place minus the opcode bytes before the
/// field on x86 (`e8 rel32`: one byte), and the place itself where the
/// relocation covers the instruction (AArch64 `CALL26`, ARM `CALL` and
/// `THM_CALL`). On x86 the opcode before the field decides call versus jump,
/// as [`derive`] does; elsewhere the relocation type does. A jump (a tail
/// call) and every indirect call are not listed: they have no return address
/// of their own (RFC 5.2).
pub fn direct_call_sites(data: &[u8]) -> Result<Vec<CallSite>> {
    let m = read_model(data)?;
    if !m.relocs.iter().any(|r| r.code) {
        bail!("no static relocations in code: not linked with --emit-relocs");
    }
    let arch = m.arch;
    let funcs = Functions::new(crate::boundaries::truth(data)?);
    let mut sites = BTreeSet::new();
    for r in m.relocs.iter().filter(|r| r.code) {
        let site = match (arch.is_x86(), class(arch, r.r_type)) {
            (true, Class::Branch { .. } | Class::Pc) => match r.before.map(x86_site_role) {
                Some(X86Role::Call) => r.place.checked_sub(1),
                _ => None,
            },
            (false, Class::Branch { tail: Some(false) }) => Some(r.place),
            _ => None,
        };
        let Some(site) = site.map(|s| arch.clear(s)) else {
            continue;
        };
        let Some(caller) = funcs.at(site) else {
            continue;
        };
        let f = &funcs.list[caller];
        if f.project {
            sites.insert(CallSite {
                site,
                caller: f.start,
            });
        }
    }
    Ok(sites.into_iter().collect())
}

/// The rules of R1-R3 over what was read (`d` holds the functions, symbols
/// and DIEs; the edges, tables and references are added).
fn apply_rules(m: &Model, dw: &Dwarf, mut d: Derived) -> Derived {
    let arch = m.arch;
    let bump = |m: &mut BTreeMap<String, u32>, k: &str| *m.entry(k.to_string()).or_default() += 1;

    // R1 from relocations, R3 from relocations
    // x86 jump-table starts: candidate address -> (referring functions, the
    // reference's candidate set)
    let mut table_refs: BTreeMap<u64, BTreeSet<usize>> = BTreeMap::new();
    let mut table_ref_sets: Vec<(usize, Vec<u64>)> = Vec::new();
    let mut movs: Vec<(usize, &Rel, Class)> = Vec::new();
    // functions GCC may have compiled with section anchors (ARM, AArch64): a
    // reference through an anchor names the block, the object is reached by a
    // displacement in a later instruction. Clang does not use anchors there.
    // A function without a DIE is counted as one: what built it is unknown.
    let mut cu_of: BTreeMap<u64, u64> = BTreeMap::new();
    for s in &d.subprograms {
        cu_of.entry(arch.clear(s.entry)).or_insert(s.cu_offset);
    }
    let gnu_callers: BTreeSet<usize> = (0..d.funcs.list.len())
        .filter(|&i| {
            cu_of
                .get(&d.funcs.list[i].start)
                .and_then(|cu| dw.producers.get(cu))
                .is_none_or(|p| !p.contains("clang version"))
        })
        .collect();
    for r in m.relocs.iter().filter(|r| r.code) {
        let Some(caller) = d.funcs.at(arch.clear(r.place)) else {
            continue;
        };
        let Some(sym) = m.syms.get(r.sym) else {
            continue;
        };
        let c = class(arch, r.r_type);
        // x86: the opcode or ModRM byte before the displacement says what the
        // instruction does with the address (a call, a jump, a memory operand)
        let role = if arch.is_x86() {
            r.before.map(x86_site_role)
        } else {
            None
        };
        let x86_kind = match role {
            Some(X86Role::Call) => Some(false),
            Some(X86Role::Jump) => Some(true),
            _ => None,
        };
        match c {
            Class::Branch { tail } => {
                let tail = if arch.is_x86() { x86_kind } else { tail };
                add_branch(&mut d, m, caller, r, sym, tail);
            }
            // x86-64: a PC32 is an address unless the instruction is a call or
            // a jump; GNU as writes PC32 against a section symbol for a call to
            // a local function in another section (.text.startup, .text.unlikely)
            // (`call *fp(%rip)`, `ff 15`/`ff 25`, reads the pointer at `fp`: a
            // memory reference to fp, the callee unknown)
            Class::Pc
                if arch == Arch::X86_64
                    && !matches!(
                        role,
                        Some(X86Role::Memory)
                            | Some(X86Role::IndirectCall)
                            | Some(X86Role::IndirectJump)
                    ) =>
            {
                match role {
                    Some(X86Role::Call) | Some(X86Role::Jump) => {
                        add_branch(&mut d, m, caller, r, sym, x86_kind);
                    }
                    _ => {
                        d.ambiguous
                            .push((caller, "opcode_unknown".into(), Vec::new()));
                        flag_callgraph(&mut d, caller, "opcode_unknown");
                    }
                }
            }
            // a call through the GOT (-fno-plt): on x86 the ModRM says call or jmp
            Class::GotSym if !sym.defined => {
                if sym.name.is_empty() {
                    continue;
                }
                let import = Callee::Import(clean_name(&sym.name).to_string());
                match role {
                    Some(X86Role::IndirectCall) | Some(X86Role::IndirectJump) => {
                        let e = d.edges.entry((caller, import)).or_default();
                        e.evidence.insert(evidence::RELOC);
                        if role == Some(X86Role::IndirectJump) {
                            e.tail = true;
                        } else {
                            e.call = true;
                        }
                    }
                    Some(_) => {} // the import's address, loaded
                    // AArch64/ARM: a GOT load of an import may be a call
                    None => flag_callgraph(&mut d, caller, "got_reference_to_import"),
                }
            }
            Class::Other => {
                *d.unhandled
                    .entry(format!("{}:{}", arch.as_str(), r.r_type.0))
                    .or_default() += 1;
            }
            Class::MovLo | Class::MovHi => {
                if gnu_callers.contains(&caller)
                    && (!sym.named() || sym.name.starts_with(".LANCHOR"))
                {
                    if c == Class::MovLo {
                        d.ambiguous
                            .push((caller, "section_anchor".into(), Vec::new()));
                    }
                } else if sym.named() && sym.defined {
                    let e = m.entity_of_sym(sym, &d.funcs);
                    add_ref(&mut d, caller, e);
                } else {
                    movs.push((caller, r, c));
                }
            }
            Class::Abs | Class::Pc | Class::GotOff | Class::GotSym => {
                if !sym.defined {
                    continue; // an imported object or function through the GOT
                }
                let anchor = matches!(arch, Arch::Aarch64 | Arch::Armv7)
                    && gnu_callers.contains(&caller)
                    && (!sym.named() || sym.name.starts_with(".LANCHOR"));
                if anchor && c != Class::GotSym {
                    let sa = m.s_plus_a(r, c);
                    d.ambiguous.push((
                        caller,
                        "section_anchor".into(),
                        sa.map(|v| vec![m.entity_at(v as u64, &d.funcs).describe()])
                            .unwrap_or_default(),
                    ));
                    continue;
                }
                if sym.named() {
                    let e = m.entity_of_sym(sym, &d.funcs);
                    if let Some(sec) = m.sect_of(sym.value) {
                        if !sec.exec && !sec.write {
                            table_refs.entry(sym.value).or_default().insert(caller);
                            table_ref_sets.push((caller, vec![sym.value]));
                        }
                    }
                    add_ref(&mut d, caller, e);
                    continue;
                }
                if c == Class::GotSym {
                    continue;
                }
                let sa = m.s_plus_a(r, c);
                if arch == Arch::Armv7 && c == Class::Pc {
                    d.ambiguous.push((
                        caller,
                        "pc_bias_unknown".into(),
                        sa.map(|v| vec![Entity::Address(v as u64).describe()])
                            .unwrap_or_default(),
                    ));
                    continue;
                }
                let cands = section_ref_candidates(arch, c, sa, r.place);
                if cands.is_empty() {
                    bump(&mut d.unresolved, "reference_without_address");
                    continue;
                }
                if cands
                    .iter()
                    .any(|&a| m.sect_of(a).is_some_and(|s| !s.exec && !s.write))
                {
                    for &a in &cands {
                        table_refs.entry(a).or_default().insert(caller);
                    }
                    table_ref_sets.push((caller, cands.clone()));
                }
                match place_candidates(m, &cands, &d.funcs) {
                    Ok(e) => add_ref(&mut d, caller, e),
                    Err(desc) => {
                        let reason = if cands.len() > 1 {
                            "pc_bias"
                        } else {
                            "no_object"
                        };
                        d.ambiguous.push((caller, reason.into(), desc));
                    }
                }
            }
        }
    }
    // ARM MOVW/MOVT through a section symbol: the pair gives the address
    for &(caller, hi, _) in movs.iter().filter(|(_, _, c)| *c == Class::MovHi) {
        // the MOVW that wrote the same register, below the MOVT
        let rd = |r: &Rel| r.bytes.and_then(|b| arm_mov_rd(r.r_type, b));
        let los: Vec<&(usize, &Rel, Class)> = movs
            .iter()
            .filter(|(f, lo, c)| {
                *c == Class::MovLo
                    && *f == caller
                    && lo.sym == hi.sym
                    && rd(lo).is_some()
                    && rd(lo) == rd(hi)
                    && lo.place < hi.place
            })
            .collect();
        let best = los
            .iter()
            .map(|(_, lo, _)| (lo.place.abs_diff(hi.place), lo))
            .min_by_key(|(dist, _)| *dist);
        let ties = best.map_or(0, |(dist, _)| {
            los.iter()
                .filter(|(_, lo, _)| lo.place.abs_diff(hi.place) == dist)
                .count()
        });
        match (best, ties) {
            (Some((_, lo)), 1) => {
                let (Some(lb), Some(hb)) = (lo.bytes, hi.bytes) else {
                    continue;
                };
                let (Some(l), Some(h)) = (arm_mov_imm(lo.r_type, lb), arm_mov_imm(hi.r_type, hb))
                else {
                    continue;
                };
                let e = m.entity_at((h << 16) | l, &d.funcs);
                add_ref(&mut d, caller, e);
            }
            _ => d
                .ambiguous
                .push((caller, "movw_movt_unpaired".into(), Vec::new())),
        }
    }

    // address-taken functions stored in data
    for r in m.relocs.iter().filter(|r| !r.code) {
        let Some(sym) = m.syms.get(r.sym) else {
            continue;
        };
        if !sym.defined || class(arch, r.r_type) != Class::Abs {
            continue;
        }
        let target = if sym.named() && sym.typ == STT_FUNC {
            Some(arch.clear(sym.value))
        } else {
            m.s_plus_a(r, Class::Abs).map(|v| arch.clear(v as u64))
        };
        if let Some(t) = target {
            if d.funcs.entry(t).is_some() && m.sect_of(t).is_some_and(|s| s.exec) {
                d.address_taken.insert(t);
            }
        }
    }

    // R1 from DWARF call sites
    let by_die: BTreeMap<u64, u64> = d
        .subprograms
        .iter()
        .map(|s| (s.die_offset, arch.clear(s.entry)))
        .collect();
    let mut global_funcs: BTreeMap<&str, BTreeSet<u64>> = BTreeMap::new();
    let mut undefined: BTreeSet<&str> = BTreeSet::new();
    for s in &m.syms {
        if s.typ == STT_FUNC && s.defined && s.bind != STB_LOCAL && !s.name.is_empty() {
            global_funcs
                .entry(s.name.as_str())
                .or_default()
                .insert(arch.clear(s.value));
        } else if !s.defined && !s.name.is_empty() {
            undefined.insert(clean_name(&s.name));
        }
    }
    for site in &dw.sites {
        let Some(caller) = site.pc.and_then(|pc| d.funcs.at(arch.clear(pc))) else {
            bump(&mut d.unresolved, "call_site_without_address");
            continue;
        };
        let Some(origin) = site.origin else {
            *d.indirect.entry(caller).or_default() += 1;
            continue;
        };
        let callee = if let Some(&e) = by_die.get(&origin) {
            d.funcs
                .entry(e)
                .map(|f| Callee::Entry(d.funcs.list[f].start))
        } else {
            let n = dw.names.get(&origin).cloned().unwrap_or_default();
            let mut found = None;
            for name in [n.linkage.as_deref(), n.name.as_deref()]
                .into_iter()
                .flatten()
            {
                if let Some(set) = global_funcs.get(name) {
                    if set.len() == 1 {
                        found = set
                            .iter()
                            .next()
                            .and_then(|&e| d.funcs.entry(e))
                            .map(|f| Callee::Entry(d.funcs.list[f].start));
                    }
                    break;
                }
                if undefined.contains(name) {
                    found = Some(Callee::Import(name.to_string()));
                    break;
                }
            }
            found
        };
        let Some(callee) = callee else {
            bump(&mut d.unresolved, "call_site_origin_not_placed");
            continue;
        };
        let e = d.edges.entry((caller, callee)).or_default();
        e.evidence.insert(evidence::DWARF_CALL_SITE);
        if site.tail {
            e.tail = true;
        } else {
            e.call = true;
        }
    }
    for ((_, callee), e) in d.edges.iter_mut() {
        if let Callee::Import(n) = callee {
            if m.jump_slots.contains(n) {
                e.evidence.insert(evidence::PLT_JUMP_SLOT);
            }
        }
    }

    // R2: x86 tables from relocations in read-only data
    if arch.is_x86() {
        let (tables, mismatches) = x86_tables(m, &d.funcs, &table_refs, &table_ref_sets);
        // a reference to a table start is to the table, not to an unnamed address
        let starts: BTreeSet<u64> = tables
            .iter()
            .filter_map(|t| u64::from_str_radix(t.table.trim_start_matches("0x"), 16).ok())
            .collect();
        let refs = std::mem::take(&mut d.refs);
        for ((f, to, kind), name) in refs {
            let kind = if starts.contains(&to) && kind == "address" {
                "jump_table".to_string()
            } else {
                kind
            };
            d.refs.insert((f, to, kind), name);
        }
        // an ambiguous reference whose candidates hold a table start is the table's
        d.ambiguous.retain(|(f, _, cands)| {
            let hit: Vec<u64> = cands
                .iter()
                .filter_map(|c| c.rsplit_once('@'))
                .filter_map(|(_, a)| u64::from_str_radix(a.trim_start_matches("0x"), 16).ok())
                .filter(|a| starts.contains(a))
                .collect();
            if hit.len() == 1 {
                d.refs.insert((*f, hit[0], "jump_table".into()), None);
                false
            } else {
                true
            }
        });
        d.tables = Some(tables);
        d.jt_sizes_mismatches = mismatches;
    }
    d
}

/// What an x86 instruction does with the 32-bit field a relocation fills,
/// read from the two bytes before the field (no decoder: the forms are fixed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum X86Role {
    /// `e8 rel32`
    Call,
    /// `e9 rel32`, `0f 8x rel32`
    Jump,
    /// `ff /2` with a memory operand: `call *disp`
    IndirectCall,
    /// `ff /4`: `jmp *disp`
    IndirectJump,
    /// another instruction with a RIP-relative or absolute memory operand
    Memory,
    /// none of these
    Unknown,
}

pub fn x86_site_role(b: [u8; 2]) -> X86Role {
    let (op, modrm) = (b[0], b[1]);
    if modrm == 0xe8 {
        return X86Role::Call;
    }
    if modrm == 0xe9 || (op == 0x0f && (0x80..=0x8f).contains(&modrm)) {
        return X86Role::Jump;
    }
    // a ModRM byte with a 32-bit displacement: mod 00 rm 101 (RIP or
    // absolute), or mod 10 (a base register plus disp32, i386 GOT forms)
    let memory = modrm & 0xc7 == 0x05 || modrm & 0xc0 == 0x80;
    if memory && op == 0xff {
        return match (modrm >> 3) & 7 {
            2 => X86Role::IndirectCall,
            4 => X86Role::IndirectJump,
            _ => X86Role::Memory,
        };
    }
    if memory {
        X86Role::Memory
    } else {
        X86Role::Unknown
    }
}

/// The register a MOVW/MOVT writes (Thumb-2 T3, ARM A2).
pub fn arm_mov_rd(r_type: object::elf::RelocationType, bytes: [u8; 4]) -> Option<u8> {
    use object::elf::*;
    match r_type {
        R_ARM_THM_MOVW_ABS_NC | R_ARM_THM_MOVT_ABS => {
            Some(((u16::from_le_bytes([bytes[2], bytes[3]]) >> 8) & 0xf) as u8)
        }
        R_ARM_MOVW_ABS_NC | R_ARM_MOVT_ABS => Some(((u32::from_le_bytes(bytes) >> 12) & 0xf) as u8),
        _ => None,
    }
}

fn flag_callgraph(d: &mut Derived, caller: usize, reason: &str) {
    d.cg_incomplete
        .entry(caller)
        .or_default()
        .insert(reason.to_string());
}

/// A call or jump from `caller` through relocation `r` against `sym`: an
/// edge to an import (by name) or to the function entry it reaches. A jump
/// inside the caller (into its own cold part) is a branch, not an edge. A call
/// to an IFUNC symbol reaches its resolver, not the function the program
/// runs: no edge, the caller is `truth_incomplete`.
fn add_branch(d: &mut Derived, m: &Model, caller: usize, r: &Rel, sym: &Sym, tail: Option<bool>) {
    let arch = m.arch;
    let bump = |d: &mut Derived, k: &str| *d.unresolved.entry(k.to_string()).or_default() += 1;
    if sym.typ == STT_GNU_IFUNC {
        flag_callgraph(d, caller, "ifunc");
        return;
    }
    let callee = if !sym.defined {
        if sym.name.is_empty() {
            bump(d, "undefined_nameless");
            return;
        }
        Callee::Import(clean_name(&sym.name).to_string())
    } else {
        let dest = if sym.named() && sym.typ == STT_FUNC {
            Some(arch.clear(sym.value))
        } else {
            m.branch_dest(r)
        };
        match dest.and_then(|a| d.funcs.entry(a)) {
            Some(f) => Callee::Entry(d.funcs.list[f].start),
            None => {
                if tail != Some(false) && dest.and_then(|a| d.funcs.at(a)) == Some(caller) {
                    return;
                }
                bump(d, "branch_target_not_an_entry");
                return;
            }
        }
    };
    let e = d.edges.entry((caller, callee)).or_default();
    e.evidence.insert(evidence::RELOC);
    match tail {
        Some(true) => e.tail = true,
        Some(false) => e.call = true,
        None => {}
    }
}

fn add_ref(d: &mut Derived, caller: usize, e: Entity) {
    let (to, kind, name) = match e {
        Entity::Object { start, name } => (start, "object", Some(name)),
        Entity::Label { start, name } => (start, "label", Some(name)),
        Entity::Function(a) => {
            d.address_taken.insert(a);
            (a, "function", None)
        }
        Entity::Address(a) => (a, "address", None),
    };
    d.refs.insert((caller, to, kind.to_string()), name);
}

/// x86 jump tables: a run of relocations in read-only data starting at an
/// address code refers to, each entry reaching inside the referring
/// function. Entry target: `S + A` (absolute), `S + A - P + T` (relative to
/// the table start `T`). A run ends at a gap, at an entry outside the
/// function, or at the start another reference names.
fn x86_tables(
    m: &Model,
    funcs: &Functions,
    starts: &BTreeMap<u64, BTreeSet<usize>>,
    ref_sets: &[(usize, Vec<u64>)],
) -> (Vec<TableOut>, Vec<String>) {
    let arch = m.arch;
    let data: BTreeMap<u64, &Rel> = m
        .relocs
        .iter()
        .filter(|r| !r.code && !r.write)
        .map(|r| (r.place, r))
        .collect();
    let mut out: Vec<TableOut> = Vec::new();
    let mut covered: BTreeSet<u64> = BTreeSet::new();
    for (&t, owners) in starts {
        if covered.contains(&t) || !data.contains_key(&t) {
            continue;
        }
        // starts named by a reference whose candidates do not include t
        let others: BTreeSet<u64> = ref_sets
            .iter()
            .filter(|(_, c)| !c.contains(&t))
            .flat_map(|(_, c)| c.iter().copied())
            .collect();
        let mut p = t;
        let mut targets: Vec<u64> = Vec::new();
        let mut places = Vec::new();
        let mut width = 0u64;
        while let Some(r) = data.get(&p) {
            if p != t && others.contains(&p) {
                break;
            }
            let c = class(arch, r.r_type);
            let w = match (arch, r.r_type) {
                (Arch::X86_64, object::elf::R_X86_64_64) => 8,
                _ => 4,
            };
            if width != 0 && w != width {
                break;
            }
            width = w;
            let Some(sa) = m.s_plus_a(r, c) else { break };
            let target = match c {
                Class::Abs | Class::GotOff => sa as u64,
                Class::Pc => (sa - p as i64 + t as i64) as u64,
                // i386 PC32 in data is a table-relative entry too
                Class::Branch { .. } if arch == Arch::I686 => {
                    (sa - p as i64 + t as i64) as u64 & 0xffff_ffff
                }
                _ => break,
            };
            let inside = funcs
                .at(target)
                .is_some_and(|f| owners.iter().any(|&o| o == f));
            if !inside {
                break;
            }
            targets.push(target);
            places.push(p);
            p += w;
        }
        if targets.len() < 2 {
            continue;
        }
        covered.extend(places);
        let mut distinct: Vec<u64> = targets.clone();
        distinct.sort_unstable();
        distinct.dedup();
        out.push(TableOut {
            table: hx(t),
            functions: owners.iter().map(|&o| hx(funcs.list[o].start)).collect(),
            entries: targets.len() as u32,
            targets: distinct.into_iter().map(hx).collect(),
            evidence: vec![evidence::RELOC.to_string()],
        });
    }
    let mut mismatches = Vec::new();
    if let Some(sizes) = &m.jt_sizes {
        for &(addr, n) in sizes {
            match out.iter_mut().find(|t| t.table == hx(addr)) {
                Some(t) if u64::from(t.entries) == n => {
                    t.evidence.push(evidence::LLVM_JT_SIZES.to_string());
                }
                Some(t) => mismatches.push(format!(
                    "{}: {} entries in .llvm_jump_table_sizes, {} from relocations",
                    hx(addr),
                    n,
                    t.entries
                )),
                None => mismatches.push(format!(
                    "{}: {} entries in .llvm_jump_table_sizes, no table from relocations",
                    hx(addr),
                    n
                )),
            }
        }
    }
    (out, mismatches)
}

// ---- the audit ------------------------------------------------------------

/// A direct branch `llvm-objdump -d --no-show-raw-insn` decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub site: u64,
    pub target: u64,
    /// the symbol objdump names in `<...>` (without `+offset`), if any
    pub label: Option<String>,
    /// the label had an offset (`<f+0x10>`)
    pub has_offset: bool,
    pub call: bool,
}

const COND: [&str; 16] = [
    "eq", "ne", "cs", "hs", "cc", "lo", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le",
];

fn branch_kind(m: &str) -> Option<bool> {
    // Some(true): call; Some(false): jump
    match m {
        "call" | "callq" | "calll" | "callw" | "bl" | "blx" => return Some(true),
        "jmp" | "jmpq" | "jmpl" | "jmpw" | "b" | "b.w" | "b.n" | "cbz" | "cbnz" | "tbz"
        | "tbnz" => return Some(false),
        _ => {}
    }
    // x86 conditional jumps
    if m.starts_with('j') && m.len() <= 6 && m.chars().all(|c| c.is_ascii_lowercase()) {
        return Some(false);
    }
    // AArch64 b.<cond>, ARM b<cond>[.w|.n]
    if let Some(c) = m.strip_prefix("b.") {
        return COND.contains(&c).then_some(false);
    }
    if let Some(rest) = m.strip_prefix('b') {
        let c = rest.trim_end_matches(".w").trim_end_matches(".n");
        return COND.contains(&c).then_some(false);
    }
    None
}

/// The direct branches of a disassembly.
pub fn parse_objdump(text: &str) -> Vec<Decoded> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((addr, rest)) = line.split_once(':') else {
            continue;
        };
        let addr = addr.trim();
        if addr.is_empty() || !addr.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let Ok(site) = u64::from_str_radix(addr, 16) else {
            continue;
        };
        let mut it = rest.split_whitespace();
        let Some(mnem) = it.next() else { continue };
        let Some(call) = branch_kind(&mnem.to_ascii_lowercase()) else {
            continue;
        };
        let operands: String = it.collect::<Vec<_>>().join(" ");
        let Some(open) = operands.find('<') else {
            continue; // indirect
        };
        let Some(tok) = operands[..open].split_whitespace().last() else {
            continue;
        };
        let tok = tok.trim_end_matches(',');
        let Ok(target) = u64::from_str_radix(tok.trim_start_matches("0x"), 16) else {
            continue;
        };
        let close = operands[open..]
            .find('>')
            .map_or(operands.len(), |c| c + open);
        let inner = &operands[open + 1..close];
        let (label, has_offset) = match inner.rfind("+0x") {
            Some(i) => (&inner[..i], true),
            None => (inner, false),
        };
        out.push(Decoded {
            site,
            target,
            label: (!label.is_empty()).then(|| label.to_string()),
            has_offset,
            call,
        });
    }
    out
}

/// Per caller (function index): decoded callees missing from the truth and
/// decoded calls to no function entry. The audit reads `edges` and never
/// writes it.
/// Per flagged caller: (missing callees, unmapped call sites).
type Flagged = BTreeMap<usize, (Vec<String>, Vec<String>)>;

fn audit(d: &Derived, decoded: &[Decoded]) -> (u32, Flagged) {
    let arch = d.arch;
    let mut by_caller: BTreeMap<usize, (BTreeSet<Callee>, BTreeSet<u64>)> = BTreeMap::new();
    for b in decoded {
        let Some(caller) = d.funcs.at(arch.clear(b.site)) else {
            continue;
        };
        let target = arch.clear(b.target);
        let callee = match d.funcs.entry(target) {
            Some(f) if !b.has_offset || b.label.is_none() => {
                if !b.call && f == caller {
                    continue; // a jump to its own entry: a loop
                }
                Some(Callee::Entry(d.funcs.list[f].start))
            }
            _ => match b.label.as_deref().and_then(|l| l.strip_suffix("@plt")) {
                Some(name) if !b.has_offset => Some(Callee::Import(clean_name(name).to_string())),
                // a call into a PLT stub objdump does not name (ARM's Thumb
                // stubs): it calls an import, and a call to an import always
                // carries a relocation, so it cannot show the metadata short
                _ if d.plt.iter().any(|&(lo, hi)| lo <= target && target < hi) => continue,
                _ => None,
            },
        };
        match callee {
            Some(c) => {
                by_caller.entry(caller).or_default().0.insert(c);
            }
            None if b.call => {
                by_caller.entry(caller).or_default().1.insert(b.site);
            }
            None => {} // a branch inside a function
        }
    }
    let mut out = BTreeMap::new();
    for (&caller, (callees, unmapped)) in &by_caller {
        let covered = |c: &Callee| -> bool {
            if d.edges.contains_key(&(caller, c.clone())) {
                return true;
            }
            // a call through the PLT stub of a function the binary defines
            // (a shared object's preemptible symbol) is the edge to it
            if let Callee::Import(n) = c {
                return d.edges.keys().any(|(f, e)| {
                    *f == caller
                        && matches!(e, Callee::Entry(a)
                            if d.names.get(a).is_some_and(|ns| ns.iter().any(|x| clean_name(x) == n)))
                });
            }
            false
        };
        let missing: Vec<String> = callees
            .iter()
            .filter(|c| !covered(c))
            .map(Callee::describe)
            .collect();
        if !missing.is_empty() || !unmapped.is_empty() {
            out.insert(
                caller,
                (missing, unmapped.iter().map(|&a| hx(a)).collect::<Vec<_>>()),
            );
        }
    }
    (by_caller.len() as u32, out)
}

// ---- assembling a binary's truth -----------------------------------------

/// The identity of a binary as the corpus manifest gives it.
#[derive(Clone, Debug)]
pub struct BinaryId {
    pub binary: String,
    /// M1 stripped sha256
    pub binary_sha256: String,
    /// M1 unstripped sha256
    pub unstripped_sha256: String,
}

/// The audit's input: `llvm-objdump -d --no-show-raw-insn` of the same file.
pub struct AuditInput<'a> {
    pub text: &'a str,
}

/// The truth of one rebuilt binary. `audit` None leaves every function
/// unaudited (`audit.status` `not_run`).
pub fn binary_truth(data: &[u8], id: &BinaryId, audit_in: Option<AuditInput<'_>>) -> Result<Truth> {
    let d = derive(data)?;
    let mut t = finish(&d, &id.unstripped_sha256, audit_in);
    // a CFI reader that cannot read this file is said, never dropped: R6 for
    // the binary is then `not_measured` with the reason
    t.unwind = Some(
        crate::unwind::truth(data).unwrap_or_else(|e| crate::unwind::UnwindOut {
            status: "not_measured".into(),
            reason: Some(format!("{e:#}")),
            sections: Vec::new(),
            without_cfi: 0,
            sites: Vec::new(),
        }),
    );
    // likewise for R7: an unreadable DWARF is an explicit `unreadable_dwarf`
    t.varloc = Some(crate::varloc::truth(data).unwrap_or_else(|_| {
        let mut v = crate::varloc::VarlocOut::default();
        v.not_measured.insert("unreadable_dwarf".into(), 1);
        v
    }));
    Ok(t)
}

fn finish(d: &Derived, unstripped_sha256: &str, audit_in: Option<AuditInput<'_>>) -> Truth {
    let arch = d.arch;
    let (callers, incomplete) = match &audit_in {
        Some(a) => audit(d, &parse_objdump(a.text)),
        None => (0, BTreeMap::new()),
    };
    let mut xref_incomplete: BTreeSet<usize> = BTreeSet::new();
    for (f, _, _) in &d.ambiguous {
        xref_incomplete.insert(*f);
    }
    let mut dies: BTreeMap<u64, Vec<&crate::dwarf::Subprogram>> = BTreeMap::new();
    for s in &d.subprograms {
        dies.entry(arch.clear(s.entry)).or_default().push(s);
    }
    let functions = d
        .funcs
        .list
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let at = dies.get(&f.start).map(Vec::as_slice).unwrap_or(&[]);
            // the entry as the truth records it (no Thumb bit)
            let identity = match at {
                [one] => crate::identity::FunctionIdentity {
                    binary_sha256: unstripped_sha256.to_string(),
                    entry: f.start,
                    die_offset: Some(one.die_offset),
                    cu_offset: Some(one.cu_offset),
                }
                .key(),
                _ => None,
            };
            let measured = at
                .first()
                .is_some_and(|s| d.measured_cus.contains(&s.cu_offset));
            let mut incomplete_tracks = Vec::new();
            if incomplete.contains_key(&i) || d.cg_incomplete.contains_key(&i) {
                incomplete_tracks.push("callgraph".to_string());
            }
            if xref_incomplete.contains(&i) {
                incomplete_tracks.push("xrefs".to_string());
            }
            let mut names = d.names.get(&f.start).cloned().unwrap_or_default();
            names.sort();
            FunctionOut {
                entry: hx(f.start),
                parts: f.parts.iter().map(|&(a, b)| [hx(a), hx(b)]).collect(),
                names,
                project: f.project,
                identity,
                dies: at.len() as u32,
                indirect_call_sites: measured.then(|| d.indirect.get(&i).copied().unwrap_or(0)),
                truth_incomplete: incomplete_tracks,
            }
        })
        .collect();
    let edges = d
        .edges
        .iter()
        .map(|((f, callee), e)| EdgeOut {
            from: hx(d.funcs.list[*f].start),
            to: match callee {
                Callee::Entry(a) => Some(hx(*a)),
                Callee::Import(_) => None,
            },
            import: match callee {
                Callee::Import(n) => Some(n.clone()),
                Callee::Entry(_) => None,
            },
            kind: if e.tail {
                "tail"
            } else if e.call {
                "call"
            } else {
                "unknown"
            }
            .to_string(),
            also_call: e.tail && e.call,
            evidence: e.evidence.iter().map(|s| s.to_string()).collect(),
        })
        .collect();
    let refs = d
        .refs
        .iter()
        .map(|((f, to, kind), name)| RefOut {
            from: hx(d.funcs.list[*f].start),
            to: hx(*to),
            kind: kind.clone(),
            name: name.clone(),
            evidence: vec![evidence::RELOC.to_string()],
        })
        .collect();
    let mut ambiguous: Vec<(u64, &String, &Vec<String>)> = d
        .ambiguous
        .iter()
        .map(|(f, r, c)| (d.funcs.list[*f].start, r, c))
        .collect();
    ambiguous.sort();
    ambiguous.dedup();
    let jumptables = match &d.tables {
        Some(t) => JumptablesOut {
            status: "measured".into(),
            reason: None,
            tables: t.clone(),
        },
        None => JumptablesOut {
            status: "not_measured".into(),
            reason: Some(format!(
                "{}: no relocation gives a jump table's targets (RFC 5.4)",
                arch.as_str()
            )),
            tables: Vec::new(),
        },
    };
    Truth {
        arch: arch.as_str().to_string(),
        functions,
        callgraph: CallgraphOut {
            edges,
            address_taken: d.address_taken.iter().map(|&a| hx(a)).collect(),
            dwarf_call_sites: d.dwarf_sites,
            unresolved: d.unresolved.clone(),
            incomplete: d
                .cg_incomplete
                .iter()
                .map(|(f, r)| MetadataIncomplete {
                    function: hx(d.funcs.list[*f].start),
                    reasons: r.iter().cloned().collect(),
                })
                .collect(),
        },
        jumptables,
        xrefs: XrefsOut {
            refs,
            ambiguous: ambiguous
                .into_iter()
                .map(|(f, r, c)| AmbiguousOut {
                    from: hx(f),
                    reason: r.clone(),
                    candidates: c.clone(),
                })
                .collect(),
            unhandled_relocations: d.unhandled.clone(),
        },
        audit: AuditOut {
            status: if audit_in.is_some() {
                "done"
            } else {
                "not_run"
            }
            .into(),
            callers,
            truth_incomplete: incomplete
                .iter()
                .map(|(f, (missing, unmapped))| IncompleteOut {
                    function: hx(d.funcs.list[*f].start),
                    missing: missing.clone(),
                    unmapped: unmapped.clone(),
                })
                .collect(),
            jt_sizes_mismatches: d.jt_sizes_mismatches.clone(),
        },
        unwind: None,
        varloc: None,
    }
}

/// Deterministic JSON: every object's keys sorted (serde_json's map is
/// ordered), arrays in the order the builder sorted them.
pub fn canonical_json<T: Serialize>(v: &T, pretty: bool) -> Result<Vec<u8>> {
    let value = serde_json::to_value(v)?;
    let mut out = if pretty {
        serde_json::to_vec_pretty(&value)?
    } else {
        serde_json::to_vec(&value)?
    };
    out.push(b'\n');
    Ok(out)
}

/// gzip without a timestamp or a file name.
pub fn gz(bytes: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write;
    let mut enc = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::default());
    enc.write_all(bytes)?;
    Ok(enc.finish()?)
}

pub fn read_pack(path: &Path) -> Result<Pack> {
    use std::io::Read;
    let f = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut s = String::new();
    flate2::read::GzDecoder::new(f).read_to_string(&mut s)?;
    serde_json::from_str(&s).with_context(|| format!("{}: not a truth pack", path.display()))
}

// ---- the corpus: identity checks and packs --------------------------------

/// One binary the manifest lists: its file name and M1's two sha256s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedBinary {
    pub binary: String,
    pub unstripped_sha256: String,
    pub stripped_sha256: String,
}

/// One (build, project) of the manifest: one pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedPack {
    pub arch: String,
    pub project: String,
    pub build: String,
    pub compiler: String,
    pub config: String,
    pub binaries: Vec<PlannedBinary>,
}

/// Every pack the manifest implies, sorted by (arch, project, build); only
/// `binaries/` and `stripped/` lines are read (sources, truth and licence
/// lines are not binaries). A binary with one of its two entries missing, or
/// a build without compiler and config, is an error of the manifest.
pub fn plan(entries: &[crate::manifest::Entry]) -> Result<Vec<PlannedPack>> {
    type Slot = (Option<String>, Option<String>);
    let mut slots: BTreeMap<(String, String, String), BTreeMap<String, Slot>> = BTreeMap::new();
    let mut configs: BTreeMap<(String, String, String), (String, String)> = BTreeMap::new();
    for e in entries {
        let parts: Vec<&str> = e.path.split('/').collect();
        let [top, build, project, bin] = parts.as_slice() else {
            continue;
        };
        let unstripped = match (*top, e.kind.as_str()) {
            ("binaries", "binary") => true,
            ("stripped", "stripped") => false,
            _ => continue,
        };
        let arch = e
            .arch
            .clone()
            .with_context(|| format!("{}: no arch", e.path))?;
        let key = (arch, project.to_string(), build.to_string());
        let slot = slots
            .entry(key.clone())
            .or_default()
            .entry(bin.to_string())
            .or_default();
        if unstripped {
            slot.0 = Some(e.sha256.clone());
        } else {
            slot.1 = Some(e.sha256.clone());
        }
        if let (Some(c), Some(k)) = (&e.compiler, &e.config) {
            configs.insert(key, (c.clone(), k.clone()));
        }
    }
    let mut out = Vec::new();
    for (key, bins) in slots {
        let (compiler, config) = configs
            .get(&key)
            .cloned()
            .with_context(|| format!("{}/{}: no compiler/config in the manifest", key.2, key.1))?;
        let mut binaries = Vec::new();
        for (bin, (u, s)) in bins {
            let (Some(u), Some(s)) = (u, s) else {
                bail!(
                    "{}/{}/{bin}: the manifest lacks the unstripped or stripped entry",
                    key.2,
                    key.1
                );
            };
            binaries.push(PlannedBinary {
                binary: bin,
                unstripped_sha256: u,
                stripped_sha256: s,
            });
        }
        out.push(PlannedPack {
            arch: key.0,
            project: key.1,
            build: key.2,
            compiler,
            config,
            binaries,
        });
    }
    Ok(out)
}

/// The two programs a build runs: the strip of `freshbench prepare` and the
/// audit's disassembler. Functions, so a test can stand in for them.
pub struct Tools<'a> {
    /// what M1's strip does to an unstripped file
    pub strip: &'a dyn Fn(&[u8]) -> Result<Vec<u8>>,
    /// `llvm-objdump -d --no-show-raw-insn` of a file
    pub objdump: &'a dyn Fn(&Path) -> Result<String>,
    /// recorded in the pack: the tools' version lines
    pub strip_tool: String,
    pub audit_tool: String,
}

/// Options of [`build`].
pub struct BuildOptions<'a> {
    pub manifest: &'a Path,
    pub project: &'a str,
    pub arch: &'a str,
    /// the rebuild, per configuration `<builds>/<compiler>-<config>/`:
    /// `bin/<binary>` (the plain link, as build_project collects it),
    /// `build.json` (`work_dir`, `binaries[].rel/file`) and
    /// `relocs/<relocs_key>` (the `--emit-relocs` copy, ci/re_truth_fbcc.py)
    pub builds: &'a Path,
    pub out: &'a Path,
    /// the M1 tree (`binaries/`, `stripped/`): `.symtab` and DWARF of the
    /// copy are compared with M1's unstripped file; refusals say what differs
    pub m1: &'a Path,
    pub tools: &'a Tools<'a>,
}

/// Strip as `freshbench prepare` did (copy, then strip in place).
pub fn strip_like_m1(strip_tool: &Path, data: &[u8]) -> Result<Vec<u8>> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("bin");
    std::fs::write(&p, data)?;
    let st = std::process::Command::new(strip_tool)
        .args(["--strip-all", "-R", ".comment", "-R", ".note.gnu.build-id"])
        .arg(&p)
        .status()
        .with_context(|| format!("run {}", strip_tool.display()))?;
    if !st.success() {
        bail!("{} failed", strip_tool.display());
    }
    Ok(std::fs::read(&p)?)
}

pub fn objdump_text(objdump: &Path, file: &Path) -> Result<String> {
    let o = std::process::Command::new(objdump)
        .args(["-d", "--no-show-raw-insn"])
        .arg(file)
        .output()
        .with_context(|| format!("run {}", objdump.display()))?;
    if !o.status.success() {
        bail!("{} failed on {}", objdump.display(), file.display());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// First line of `<tool> --version` that names a version.
pub fn tool_version(tool: &Path) -> Result<String> {
    let o = std::process::Command::new(tool)
        .arg("--version")
        .output()
        .with_context(|| format!("run {}", tool.display()))?;
    let text = String::from_utf8_lossy(&o.stdout);
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| l.to_ascii_lowercase().contains("version"))
        .unwrap_or_default()
        .to_string();
    if line.is_empty() {
        bail!("{} names no version", tool.display());
    }
    Ok(line)
}

/// The DWARF sections a `FunctionIdentity` reads (DIE offsets, addresses,
/// ranges, lines). `.debug_str` may differ (a producer string that records
/// the link flag) without moving a DIE.
pub const IDENTITY_DWARF: [&str; 8] = [
    ".debug_info",
    ".debug_abbrev",
    ".debug_addr",
    ".debug_rnglists",
    ".debug_ranges",
    ".debug_line",
    ".debug_loclists",
    ".debug_loc",
];

/// Sections of `a` and `b` that differ: one line per section missing from
/// either side or with other address, size or bytes. `only` limits it to
/// those names.
pub fn section_differences(a: &[u8], b: &[u8], only: Option<&[&str]>) -> Result<Vec<String>> {
    let (fa, fb) = (object::File::parse(a)?, object::File::parse(b)?);
    let list = |f: &object::File| -> BTreeMap<String, (u64, u64, Vec<u8>)> {
        f.sections()
            .filter_map(|s| {
                let n = s.name().ok()?.to_string();
                if only.is_some_and(|o| !o.contains(&n.as_str())) {
                    return None;
                }
                let bytes = s.data().map(<[u8]>::to_vec).unwrap_or_default();
                Some((n, (s.address(), s.size(), bytes)))
            })
            .collect()
    };
    let (la, lb) = (list(&fa), list(&fb));
    let mut out = Vec::new();
    for (n, x) in &la {
        match lb.get(n) {
            None => out.push(format!("{n}: only in the M1 file")),
            Some(y) if x.0 != y.0 || x.1 != y.1 => out.push(format!(
                "{n}: address/size {}/{} in M1, {}/{} rebuilt",
                hx(x.0),
                x.1,
                hx(y.0),
                y.1
            )),
            Some(y) if x.2 != y.2 => out.push(format!("{n}: bytes differ")),
            _ => {}
        }
    }
    for n in lb.keys().filter(|n| !la.contains_key(*n)) {
        out.push(format!("{n}: only in the rebuilt file"));
    }
    Ok(out)
}

/// The file name of a link output's relocation copy: its absolute path with
/// `/` as `__` (ci/re_truth_fbcc.py's `relocs_key`).
pub fn relocs_key(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("__")
}

/// `bin/<file>` -> the relocation copy's path, from build.json.
fn relocs_copies(cfg_dir: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let raw = std::fs::read(cfg_dir.join("build.json"))?;
    let v: serde_json::Value = serde_json::from_slice(&raw)?;
    let work = v["work_dir"].as_str().context("build.json: no work_dir")?;
    let mut out = BTreeMap::new();
    for b in v["binaries"].as_array().into_iter().flatten() {
        if let (Some(rel), Some(file)) = (b["rel"].as_str(), b["file"].as_str()) {
            let key = relocs_key(&format!("{work}/{rel}"));
            out.insert(file.to_string(), cfg_dir.join("relocs").join(key));
        }
    }
    Ok(out)
}

/// Write the pack of every build of `project` on `arch` that the manifest
/// lists; return them. One binary's failure refuses that binary
/// (`unreadable`), never the pack.
pub fn build(o: &BuildOptions<'_>) -> Result<Vec<Pack>> {
    let raw = {
        use std::io::Read;
        let f = std::fs::File::open(o.manifest)?;
        let mut s = Vec::new();
        if o.manifest.extension().is_some_and(|e| e == "gz") {
            flate2::read::GzDecoder::new(f).read_to_end(&mut s)?;
        } else {
            std::io::BufReader::new(f).read_to_end(&mut s)?;
        }
        s
    };
    let manifest_sha256 = sha256_bytes(&raw);
    let planned: Vec<PlannedPack> = plan(&crate::manifest::read(o.manifest)?)?
        .into_iter()
        .filter(|p| p.project == o.project && p.arch == o.arch)
        .collect();
    if planned.is_empty() {
        bail!(
            "the manifest lists no binary of {} on {}",
            o.project,
            o.arch
        );
    }
    let mut packs = Vec::new();
    for pp in &planned {
        let cfg_dir = o.builds.join(format!("{}-{}", pp.compiler, pp.config));
        let copies = relocs_copies(&cfg_dir).unwrap_or_default();
        let mut out_bins = Vec::new();
        for b in &pp.binaries {
            let id = BinaryId {
                binary: b.binary.clone(),
                binary_sha256: b.stripped_sha256.clone(),
                unstripped_sha256: b.unstripped_sha256.clone(),
            };
            let copy = copies.get(&b.binary).map(PathBuf::as_path);
            let one = one_binary(
                o,
                &pp.build,
                &id,
                &cfg_dir.join("bin").join(&b.binary),
                copy,
            )
            .unwrap_or_else(|e| refused(&id, "unreadable", vec![format!("{e:#}")]));
            out_bins.push(one);
        }
        let pack = Pack {
            format: FORMAT.into(),
            track_truth_id: track_truth_id(),
            scorer_c: crate::score::SCORER.into(),
            lang: "c".into(),
            build: pp.build.clone(),
            project: o.project.into(),
            arch: o.arch.into(),
            inputs: PackInputs {
                manifest_sha256: manifest_sha256.clone(),
                strip_tool: o.tools.strip_tool.clone(),
                audit_tool: o.tools.audit_tool.clone(),
                identity_rule: IDENTITY_RULE.into(),
            },
            binaries: out_bins,
        };
        let dir = o.out.join(&pp.build);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.json.gz", o.project));
        if path.exists() {
            bail!("{} exists: packs are never overwritten", path.display());
        }
        std::fs::write(&path, gz(&canonical_json(&pack, false)?)?)?;
        packs.push(pack);
    }
    Ok(packs)
}

/// The identity rule a pack was built under (owner decision (b), 2026-12-04).
pub const IDENTITY_RULE: &str = "link-twice/1: strip(plain link) == M1 stripped; \
     relocation copy == plain link under retruth_image::load_image_differences; \
     copy .symtab and identity DWARF == M1 unstripped";

fn refused(id: &BinaryId, reason: &str, detail: Vec<String>) -> BinaryTruth {
    BinaryTruth {
        binary: id.binary.clone(),
        status: BinaryStatus::Refused,
        refused: Some(Refusal {
            reason: reason.into(),
            detail,
        }),
        binary_sha256: id.binary_sha256.clone(),
        unstripped_sha256: id.unstripped_sha256.clone(),
        plain_sha256: None,
        plain_stripped_sha256: None,
        relocs_sha256: None,
        compared: Vec::new(),
        truth: None,
    }
}

/// One binary: the plain link must strip to M1's stripped file; the
/// relocation copy must be the plain link's load image, with M1's `.symtab`
/// and identity DWARF; then the truth is read from the copy.
fn one_binary(
    o: &BuildOptions<'_>,
    build: &str,
    id: &BinaryId,
    plain_path: &Path,
    copy_path: Option<&Path>,
) -> Result<BinaryTruth> {
    let Ok(plain) = std::fs::read(plain_path) else {
        return Ok(refused(id, "not_rebuilt", Vec::new()));
    };
    let mut hashes = refused(id, "", Vec::new());
    hashes.plain_sha256 = Some(sha256_bytes(&plain));
    let stripped = (o.tools.strip)(&plain)?;
    hashes.plain_stripped_sha256 = Some(sha256_bytes(&stripped));
    let refuse = |reason: &str, detail: Vec<String>, h: &BinaryTruth| {
        let mut b = h.clone();
        b.refused = Some(Refusal {
            reason: reason.into(),
            detail,
        });
        b
    };
    let m1_file = |top: &str| o.m1.join(top).join(build).join(o.project).join(&id.binary);
    if hashes.plain_stripped_sha256.as_deref() != Some(id.binary_sha256.as_str()) {
        let detail = match std::fs::read(m1_file("stripped")) {
            Ok(m1) if sha256_bytes(&m1) == id.binary_sha256 => {
                let mut d = section_differences(&m1, &stripped, None)?;
                if d.is_empty() {
                    d.push("sections equal; headers or symbol bytes differ".into());
                }
                d
            }
            Ok(_) => vec!["the M1 stripped file is not the manifest's".into()],
            Err(_) => vec!["the M1 stripped file is not available".into()],
        };
        return Ok(refuse("stripped_sha256_mismatch", detail, &hashes));
    }
    let copy = match copy_path.map(std::fs::read) {
        Some(Ok(c)) => c,
        _ => return Ok(refuse("relocs_copy_missing", Vec::new(), &hashes)),
    };
    hashes.relocs_sha256 = Some(sha256_bytes(&copy));
    let (compared, mut diffs) = crate::retruth_image::load_image_differences(&plain, &copy)?;
    hashes.compared = compared;
    let m1_path = m1_file("binaries");
    let m1 = std::fs::read(&m1_path).with_context(|| format!("read {}", m1_path.display()))?;
    if sha256_bytes(&m1) != id.unstripped_sha256 {
        bail!("{}: not the manifest's unstripped file", m1_path.display());
    }
    diffs.extend(crate::retruth_image::symtab_differences(&m1, &copy)?);
    hashes.compared.push(".symtab (M1 unstripped)".into());
    if !diffs.is_empty() {
        return Ok(refuse("relocs_copy_differs", diffs, &hashes));
    }
    let dwarf = section_differences(&m1, &copy, Some(&IDENTITY_DWARF))?;
    if !dwarf.is_empty() {
        return Ok(refuse("dwarf_mismatch", dwarf, &hashes));
    }
    let copy_path = copy_path.expect("read above");
    let text = (o.tools.objdump)(copy_path)?;
    let truth = match binary_truth(&copy, id, Some(AuditInput { text: &text })) {
        Ok(t) => t,
        Err(e) => {
            let reason = if e.to_string().contains("--emit-relocs") {
                "no_relocations"
            } else {
                "unreadable"
            };
            return Ok(refuse(reason, vec![format!("{e:#}")], &hashes));
        }
    };
    let mut b = hashes;
    b.status = BinaryStatus::Measured;
    b.refused = None;
    b.truth = Some(truth);
    Ok(b)
}

// ---- the audit report -----------------------------------------------------

/// Completeness of the truth, per build (RFC 9.4: "publish that completeness
/// figure first").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportRow {
    pub packs: u32,
    /// packs the manifest implies for the jobs that were run, with none read
    /// (a failed job): their binaries are in `binaries` and in `refused`
    pub missing_packs: u32,
    pub binaries: u32,
    pub measured: u32,
    pub refused: BTreeMap<String, u32>,
    pub functions: u32,
    pub audited_callers: u32,
    pub callgraph_truth_incomplete: u32,
    pub xrefs_truth_incomplete: u32,
    pub edges: u32,
    pub edges_by_evidence: BTreeMap<String, u32>,
    pub edges_by_kind: BTreeMap<String, u32>,
    pub address_taken: u32,
    pub tables: u32,
    pub xrefs: u32,
    pub xrefs_ambiguous: BTreeMap<String, u32>,
    pub jt_sizes_mismatches: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub format: String,
    /// every pack's `track_truth_id` (one, unless packs of two builders were mixed)
    pub track_truth_ids: Vec<String>,
    pub by_build: BTreeMap<String, ReportRow>,
    pub total: ReportRow,
}

fn add_row(r: &mut ReportRow, b: &BinaryTruth) {
    r.binaries += 1;
    let Some(t) = &b.truth else {
        let reason = b
            .refused
            .as_ref()
            .map_or("unknown".to_string(), |x| x.reason.clone());
        *r.refused.entry(reason).or_default() += 1;
        return;
    };
    r.measured += 1;
    r.functions += t.functions.len() as u32;
    r.audited_callers += t.audit.callers;
    for f in &t.functions {
        if f.truth_incomplete.iter().any(|x| x == "callgraph") {
            r.callgraph_truth_incomplete += 1;
        }
        if f.truth_incomplete.iter().any(|x| x == "xrefs") {
            r.xrefs_truth_incomplete += 1;
        }
    }
    r.edges += t.callgraph.edges.len() as u32;
    for e in &t.callgraph.edges {
        *r.edges_by_evidence.entry(e.evidence.join("+")).or_default() += 1;
        *r.edges_by_kind.entry(e.kind.clone()).or_default() += 1;
    }
    r.address_taken += t.callgraph.address_taken.len() as u32;
    r.tables += t.jumptables.tables.len() as u32;
    r.xrefs += t.xrefs.refs.len() as u32;
    for a in &t.xrefs.ambiguous {
        *r.xrefs_ambiguous.entry(a.reason.clone()).or_default() += 1;
    }
    r.jt_sizes_mismatches += t.audit.jt_sizes_mismatches.len() as u32;
}

/// What a report's denominator is: the packs the manifest implies for the
/// (project, arch) jobs that were planned.
pub struct Expected<'a> {
    pub plan: &'a [PlannedPack],
    /// (project, arch) of every job; None: every job of the plan
    pub jobs: Option<&'a BTreeSet<(String, String)>>,
}

/// Every `*.json.gz` pack under `dirs`, summed per build. With `expect`, a
/// pack that should exist and does not (its job failed) counts its binaries
/// as `job_failed_or_no_pack`.
pub fn report(dirs: &[PathBuf], expect: Option<&Expected<'_>>) -> Result<Report> {
    let mut files = Vec::new();
    for d in dirs {
        collect_packs(d, &mut files)?;
    }
    files.sort();
    let mut rep = Report {
        format: "freshbench-re-truth-report/1".into(),
        ..Default::default()
    };
    let mut ids = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for f in &files {
        let p = read_pack(f)?;
        if p.format != FORMAT {
            bail!("{}: format {}", f.display(), p.format);
        }
        if !seen.insert((p.arch.clone(), p.project.clone(), p.build.clone())) {
            bail!(
                "{}: a second pack of {}/{}",
                f.display(),
                p.build,
                p.project
            );
        }
        ids.insert(p.track_truth_id.clone());
        let row = rep.by_build.entry(p.build.clone()).or_default();
        row.packs += 1;
        rep.total.packs += 1;
        for b in &p.binaries {
            add_row(row, b);
            add_row(&mut rep.total, b);
        }
    }
    if let Some(x) = expect {
        for pp in x.plan {
            let job = (pp.project.clone(), pp.arch.clone());
            if x.jobs.is_some_and(|j| !j.contains(&job))
                || seen.contains(&(pp.arch.clone(), pp.project.clone(), pp.build.clone()))
            {
                continue;
            }
            let n = pp.binaries.len() as u32;
            for row in [
                rep.by_build.entry(pp.build.clone()).or_default(),
                &mut rep.total,
            ] {
                row.missing_packs += 1;
                row.binaries += n;
                *row.refused
                    .entry("job_failed_or_no_pack".into())
                    .or_default() += n;
            }
        }
    }
    rep.track_truth_ids = ids.into_iter().collect();
    Ok(rep)
}

fn collect_packs(d: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    if d.is_file() {
        out.push(d.to_path_buf());
        return Ok(());
    }
    for e in std::fs::read_dir(d).with_context(|| format!("read {}", d.display()))? {
        let p = e?.path();
        if p.is_dir() {
            collect_packs(&p, out)?;
        } else if p.to_string_lossy().ends_with(".json.gz") {
            out.push(p);
        }
    }
    Ok(())
}

/// The report as a Markdown table.
pub fn report_markdown(r: &Report) -> String {
    let mut s = String::from(
        "| build | binaries | measured | refused | missing packs | functions | audited callers | callgraph truth_incomplete | xrefs truth_incomplete | edges | x86 tables | xrefs |\n|---|---:|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    let line = |name: &str, x: &ReportRow| {
        let refused: Vec<String> = x.refused.iter().map(|(k, v)| format!("{k} {v}")).collect();
        format!(
            "| {name} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            x.binaries,
            x.measured,
            refused.join(", "),
            x.missing_packs,
            x.functions,
            x.audited_callers,
            x.callgraph_truth_incomplete,
            x.xrefs_truth_incomplete,
            x.edges,
            x.tables,
            x.xrefs,
        )
    };
    for (b, x) in &r.by_build {
        s.push_str(&line(b, x));
    }
    s.push_str(&line("**all**", &r.total));
    s
}

// ---- the CLI --------------------------------------------------------------

#[derive(clap::Subcommand)]
pub enum Cmd {
    /// Write one truth pack per build of a (project, architecture) from its
    /// rebuild (every binary linked twice: plain, and with `--emit-relocs`),
    /// refusing every binary whose plain link does not strip to M1's file or
    /// whose relocation copy is not the plain link's load image.
    Build {
        /// the corpus manifest (corpus/m1/manifest.jsonl.gz)
        #[arg(long)]
        manifest: PathBuf,
        /// project slug (`owner__repo`)
        #[arg(long)]
        project: String,
        /// x86_64 | i686 | aarch64 | armv7
        #[arg(long)]
        arch: String,
        #[arg(long)]
        builds: PathBuf,
        /// `<out>/<build>/<project>.json.gz`; an existing pack is an error
        #[arg(long)]
        out: PathBuf,
        /// the M1 tree holding `binaries/` and `stripped/` of these builds
        #[arg(long)]
        m1: PathBuf,
        #[arg(long, default_value = "/opt/llvm/bin/llvm-strip")]
        strip_tool: PathBuf,
        #[arg(long, default_value = "/opt/llvm/bin/llvm-objdump")]
        objdump: PathBuf,
    },
    /// The packs and binaries a manifest implies (JSON): what `build` writes
    /// over all jobs.
    Plan {
        #[arg(long)]
        manifest: PathBuf,
    },
    /// The truth of one ELF (JSON, sorted keys), for a fixture or a check by
    /// hand; its identity fields are the file's own sha256.
    Binary {
        elf: PathBuf,
        /// `llvm-objdump -d --no-show-raw-insn` of it, for the audit
        #[arg(long)]
        objdump_text: Option<PathBuf>,
    },
    /// Completeness of packs, per build (JSON; `--markdown` for a table).
    /// With `--manifest`, a pack the manifest implies and nobody wrote counts
    /// its binaries as `job_failed_or_no_pack`; `--matrix` (the workflow's
    /// `{"include": [{"project", "arch"}...]}`) limits that to the jobs run.
    Report {
        dirs: Vec<PathBuf>,
        #[arg(long)]
        markdown: bool,
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long, requires = "manifest")]
        matrix: Option<String>,
    },
    /// Compare a relocation copy with the plain link it must equal (the load
    /// image rule of `retruth_image`); exit 1 when they differ.
    Compare { reference: PathBuf, copy: PathBuf },
    /// This build's ids: the truth builder's, the C and C++ scorers', the harness's.
    Ids,
}

pub fn run(cmd: Cmd) -> Result<std::process::ExitCode> {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    match cmd {
        Cmd::Build {
            manifest,
            project,
            arch,
            builds,
            out,
            m1,
            strip_tool,
            objdump,
        } => {
            let strip = |d: &[u8]| strip_like_m1(&strip_tool, d);
            let disasm = |p: &Path| objdump_text(&objdump, p);
            let tools = Tools {
                strip: &strip,
                objdump: &disasm,
                strip_tool: tool_version(&strip_tool)?,
                audit_tool: tool_version(&objdump)?,
            };
            let packs = build(&BuildOptions {
                manifest: &manifest,
                project: &project,
                arch: &arch,
                builds: &builds,
                out: &out,
                m1: &m1,
                tools: &tools,
            })?;
            let mut summary = Report {
                format: "freshbench-re-truth-report/1".into(),
                track_truth_ids: vec![track_truth_id()],
                ..Default::default()
            };
            for p in &packs {
                let row = summary.by_build.entry(p.build.clone()).or_default();
                row.packs += 1;
                summary.total.packs += 1;
                for b in &p.binaries {
                    add_row(row, b);
                    add_row(&mut summary.total, b);
                }
            }
            stdout.write_all(&canonical_json(&summary, true)?)?;
        }
        Cmd::Plan { manifest } => {
            let plan = plan(&crate::manifest::read(&manifest)?)?;
            let mut by_arch: BTreeMap<String, (u32, u32)> = BTreeMap::new();
            for p in &plan {
                let e = by_arch.entry(p.arch.clone()).or_default();
                e.0 += 1;
                e.1 += p.binaries.len() as u32;
            }
            let jobs: BTreeSet<(&str, &str)> = plan
                .iter()
                .map(|p| (p.project.as_str(), p.arch.as_str()))
                .collect();
            let v = serde_json::json!({
                "jobs": jobs.len(),
                "packs": plan.len(),
                "binaries": plan.iter().map(|p| p.binaries.len()).sum::<usize>(),
                "by_arch": by_arch.iter().map(|(a, (p, b))| (a.clone(), serde_json::json!({"packs": p, "binaries": b}))).collect::<serde_json::Map<_, _>>(),
            });
            stdout.write_all(&canonical_json(&v, true)?)?;
        }
        Cmd::Binary { elf, objdump_text } => {
            let data = std::fs::read(&elf).with_context(|| format!("read {}", elf.display()))?;
            let sha = sha256_bytes(&data);
            let text = objdump_text
                .map(|p| {
                    std::fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))
                })
                .transpose()?;
            let id = BinaryId {
                binary: elf
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                binary_sha256: sha.clone(),
                unstripped_sha256: sha,
            };
            let t = binary_truth(&data, &id, text.as_deref().map(|text| AuditInput { text }))?;
            stdout.write_all(&canonical_json(&t, true)?)?;
        }
        Cmd::Report {
            dirs,
            markdown,
            manifest,
            matrix,
        } => {
            let plan = manifest
                .map(|m| -> Result<_> { plan(&crate::manifest::read(&m)?) })
                .transpose()?;
            let jobs: Option<BTreeSet<(String, String)>> = matrix
                .map(|m| -> Result<_> {
                    let v: serde_json::Value = serde_json::from_str(&m).context("--matrix")?;
                    Ok(v["include"]
                        .as_array()
                        .context("--matrix: no include list")?
                        .iter()
                        .filter_map(|j| {
                            Some((
                                j["project"].as_str()?.to_string(),
                                j["arch"].as_str()?.to_string(),
                            ))
                        })
                        .collect())
                })
                .transpose()?;
            let expect = plan.as_deref().map(|p| Expected {
                plan: p,
                jobs: jobs.as_ref(),
            });
            let r = report(&dirs, expect.as_ref())?;
            if markdown {
                stdout.write_all(report_markdown(&r).as_bytes())?;
            } else {
                stdout.write_all(&canonical_json(&r, true)?)?;
            }
        }
        Cmd::Compare { reference, copy } => {
            let (r, c) = (std::fs::read(&reference)?, std::fs::read(&copy)?);
            let (compared, differences) = crate::retruth_image::load_image_differences(&r, &c)?;
            let same = differences.is_empty();
            let v = serde_json::json!({"compared": compared, "differences": differences});
            stdout.write_all(&canonical_json(&v, true)?)?;
            if !same {
                return Ok(std::process::ExitCode::from(1));
            }
        }
        Cmd::Ids => {
            let ids = serde_json::json!({
                "track_truth_id": track_truth_id(),
                "scorer_c": crate::score::scorer_of(crate::language::Language::C),
                "scorer_cpp": crate::score::scorer_of(crate::language::Language::Cpp),
                "harness_sha256": crate::reuse::harness_sha256(),
            });
            stdout.write_all(&canonical_json(&ids, true)?)?;
        }
    }
    Ok(std::process::ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_follow_the_rfc_type_tables() {
        use object::elf::*;
        // a PC32 to a function is a call on i386 and an address on x86-64
        assert_eq!(class(Arch::I686, R_386_PC32), Class::Branch { tail: None });
        assert_eq!(class(Arch::X86_64, R_X86_64_PC32), Class::Pc);
        assert_eq!(
            class(Arch::X86_64, R_X86_64_PLT32),
            Class::Branch { tail: None }
        );
        assert_eq!(
            class(Arch::Aarch64, R_AARCH64_JUMP26),
            Class::Branch { tail: Some(true) }
        );
        assert_eq!(
            class(Arch::Aarch64, R_AARCH64_CALL26),
            Class::Branch { tail: Some(false) }
        );
        assert_eq!(
            class(Arch::Armv7, R_ARM_THM_JUMP24),
            Class::Branch { tail: Some(true) }
        );
        assert_eq!(
            class(Arch::Armv7, R_ARM_THM_PC22),
            Class::Branch { tail: Some(false) }
        );
    }

    #[test]
    fn x86_64_rip_relative_section_reference_has_four_candidates() {
        // `movl $7, a2(%rip)` through `.bss`: S + A + 4 is 4 bytes before a2
        assert_eq!(
            section_ref_candidates(Arch::X86_64, Class::Pc, Some(0x2070), 0),
            vec![0x2074, 0x2075, 0x2076, 0x2078]
        );
        // absolute and AArch64 references are exact
        assert_eq!(
            section_ref_candidates(Arch::I686, Class::Abs, Some(0x100), 0),
            vec![0x100]
        );
        assert_eq!(
            section_ref_candidates(Arch::Aarch64, Class::Abs, Some(0x100), 0),
            vec![0x100]
        );
    }

    #[test]
    fn thumb_and_arm_branches_decode_to_their_targets() {
        use object::elf::*;
        // bl from 0x10400 to 0x10300: offset -0x104 (Thumb, T1)
        let enc = |from: i64, to: i64| -> [u8; 4] {
            let off = (to - from - 4) as u32;
            let s = (off >> 24) & 1;
            let i1 = (off >> 23) & 1;
            let i2 = (off >> 22) & 1;
            let j1 = (!(i1 ^ s)) & 1;
            let j2 = (!(i2 ^ s)) & 1;
            let h1 = 0xf000 | (s << 10) | ((off >> 12) & 0x3ff);
            let h2 = 0xd000 | (j1 << 13) | (j2 << 11) | ((off >> 1) & 0x7ff);
            let mut b = [0u8; 4];
            b[..2].copy_from_slice(&(h1 as u16).to_le_bytes());
            b[2..].copy_from_slice(&(h2 as u16).to_le_bytes());
            b
        };
        for (from, to) in [(0x10400, 0x10300), (0x10400, 0x30000), (0x200000, 0x10)] {
            assert_eq!(
                arm_branch_dest(R_ARM_THM_PC22, from as u64, enc(from, to)),
                Some(to as u64)
            );
        }
        // ARM bl: imm24 = (target - P - 8) >> 2
        let w = 0xeb00_0000u32 | (((0x8000i64 - 0x9000 - 8) >> 2) as u32 & 0xff_ffff);
        assert_eq!(
            arm_branch_dest(R_ARM_CALL, 0x9000, w.to_le_bytes()),
            Some(0x8000)
        );
        // Thumb-2 movw r0, #0x1234 / movt r0, #0x5678
        let mov = |imm: u32, top: bool| -> [u8; 4] {
            let h1 = if top { 0xf2c0u32 } else { 0xf240 }
                | ((imm >> 12) & 0xf)
                | (((imm >> 11) & 1) << 10);
            let h2 = (((imm >> 8) & 7) << 12) | (imm & 0xff);
            let mut b = [0u8; 4];
            b[..2].copy_from_slice(&(h1 as u16).to_le_bytes());
            b[2..].copy_from_slice(&(h2 as u16).to_le_bytes());
            b
        };
        assert_eq!(
            arm_mov_imm(R_ARM_THM_MOVW_ABS_NC, mov(0x1234, false)),
            Some(0x1234)
        );
        assert_eq!(
            arm_mov_imm(R_ARM_THM_MOVT_ABS, mov(0xfedc, true)),
            Some(0xfedc)
        );
    }

    #[test]
    fn objdump_branches_are_parsed_on_every_arch() {
        let text = "
0000000000000500 <o0_caller>:
     527:      \tcallq\t0x350 <ext_put@plt>
     52f:      \tcallq\t0x550 <s_helper>
     53f:      \tcallq\t*%rax
     540:      \tjle\t0x52c <o0_caller+0x2c>
     560:      \tb.ne\t0x770 <compute+0x20>
     564:      \tbl\t0x600 <memcpy@plt>
     568:      \tcbz\tx0, 0x800 <tailed>
     56c:      \tbne.w\t0x900 <other>
     570:      \tblx\tr3
     574:      \tbic\tr0, r0, #1
";
        let d = parse_objdump(text);
        let got: Vec<(u64, u64, bool, bool)> = d
            .iter()
            .map(|b| (b.site, b.target, b.call, b.has_offset))
            .collect();
        assert_eq!(
            got,
            vec![
                (0x527, 0x350, true, false),
                (0x52f, 0x550, true, false),
                (0x540, 0x52c, false, true),
                (0x560, 0x770, false, true),
                (0x564, 0x600, true, false),
                (0x568, 0x800, false, false),
                (0x56c, 0x900, false, false),
            ]
        );
        assert_eq!(d[0].label.as_deref(), Some("ext_put@plt"));
    }

    // ---- the rules on hand-made metadata: relocation forms the fixture lacks

    fn sym(name: &str, value: u64, size: u64, typ: u8, bind: u8) -> Sym {
        Sym {
            name: name.into(),
            value,
            size,
            typ,
            bind,
            defined: true,
        }
    }

    fn sect(addr: u64, size: u64, exec: bool, write: bool) -> Sect {
        Sect {
            addr,
            size,
            exec,
            write,
            alloc: true,
        }
    }

    fn rel(
        place: u64,
        r_type: object::elf::RelocationType,
        sym: usize,
        addend: Option<i64>,
        word: Option<[u8; 4]>,
        code: bool,
    ) -> Rel {
        Rel {
            place,
            r_type,
            sym,
            addend,
            bytes: word,
            before: None,
            code,
            write: false,
        }
    }

    /// `rel` with the two bytes before its field (an x86 opcode, a ModRM).
    fn rel_after(mut r: Rel, before: [u8; 2]) -> Rel {
        r.before = Some(before);
        r
    }

    /// Two functions f1 [0x1000, 0x1010) and f2 [0x1010, 0x1020) in .text
    /// (section symbol 1), data at 0x2000 (section symbol 2) holding the
    /// object `obj` (8 bytes at 0x2004), the GOT at 0x3000.
    fn run(arch: Arch, relocs: Vec<Rel>, data_write: bool) -> Truth {
        finish(
            &derived_for(arch, relocs, data_write, Vec::new()),
            "sha",
            None,
        )
    }

    fn derived_for(arch: Arch, relocs: Vec<Rel>, data_write: bool, extra: Vec<Sym>) -> Derived {
        derived_by(arch, relocs, data_write, extra, "clang version 22")
    }

    /// The same, the functions' compilation unit made by `producer`.
    fn derived_by(
        arch: Arch,
        relocs: Vec<Rel>,
        data_write: bool,
        extra: Vec<Sym>,
        producer: &str,
    ) -> Derived {
        let mut syms = vec![
            sym("", 0, 0, 0, 0),
            sym("", 0x1000, 0, STT_SECTION, STB_LOCAL),
            sym("", 0x2000, 0, STT_SECTION, STB_LOCAL),
            sym("obj", 0x2004, 8, STT_OBJECT, STB_LOCAL),
        ];
        syms.extend(extra);
        let m = Model {
            arch,
            syms,
            sects: vec![
                sect(0x1000, 0x20, true, false),
                sect(0x2000, 0x20, false, data_write),
            ],
            relocs,
            got: Some(0x3000),
            jump_slots: BTreeSet::new(),
            jt_sizes: None,
        };
        let f = |a: u64| TrueFunction {
            start: a,
            end: a + 0x10,
            project: true,
            parts: vec![(a, a + 0x10)],
        };
        let d = Derived {
            arch,
            funcs: Functions::new(vec![f(0x1000), f(0x1010)]),
            edges: BTreeMap::new(),
            address_taken: BTreeSet::new(),
            unresolved: BTreeMap::new(),
            dwarf_sites: 0,
            indirect: BTreeMap::new(),
            measured_cus: BTreeSet::new(),
            refs: BTreeMap::new(),
            ambiguous: Vec::new(),
            unhandled: BTreeMap::new(),
            tables: None,
            jt_sizes_mismatches: Vec::new(),
            names: Default::default(),
            // no producer: functions without DWARF
            subprograms: [0x1000u64, 0x1010]
                .iter()
                .filter(|_| !producer.is_empty())
                .map(|&a| crate::dwarf::Subprogram {
                    die_offset: a,
                    cu_offset: 0,
                    cu_name: "t.c".into(),
                    name: None,
                    linkage_name: None,
                    origin: None,
                    low_pc: Some(a),
                    entry: a,
                    ranges: vec![(a, a + 0x10)],
                })
                .collect(),
            plt: Vec::new(),
            cg_incomplete: BTreeMap::new(),
        };
        let dw = Dwarf {
            sites: Vec::new(),
            names: BTreeMap::new(),
            cus_with_sites: BTreeSet::new(),
            producers: [(0u64, producer.to_string())].into_iter().collect(),
        };
        apply_rules(&m, &dw, d)
    }

    fn word(v: i64) -> Option<[u8; 4]> {
        Some((v as i32).to_le_bytes())
    }

    fn edges(t: &Truth) -> Vec<(String, Option<String>, String)> {
        t.callgraph
            .edges
            .iter()
            .map(|e| (e.from.clone(), e.to.clone(), e.kind.clone()))
            .collect()
    }

    #[test]
    fn a_call_through_a_section_symbol_reaches_its_entry() {
        use object::elf::*;
        let want = vec![(
            "0x1000".to_string(),
            Some("0x1010".to_string()),
            "unknown".to_string(),
        )];
        // x86-64 RELA: S + A + 4, A = 0x10 - 4
        let t = run(
            Arch::X86_64,
            vec![rel(0x1005, R_X86_64_PLT32, 1, Some(0xc), None, true)],
            false,
        );
        assert_eq!(edges(&t), want);
        // i386 REL: the place holds S + A - P, the call's target is P + 4 + V
        let t = run(
            Arch::I686,
            vec![rel(
                0x1005,
                R_386_PC32,
                1,
                None,
                word(0x1010 - 0x1005 - 4),
                true,
            )],
            false,
        );
        assert_eq!(edges(&t), want);
        // ARM REL: the offset is in the BL instruction
        let off = (0x1010i64 - 0x1004 - 4) as u32;
        let (s, i1, i2) = ((off >> 24) & 1, (off >> 23) & 1, (off >> 22) & 1);
        let h1 = 0xf000 | (s << 10) | ((off >> 12) & 0x3ff);
        let h2 = 0xd000 | ((!(i1 ^ s) & 1) << 13) | ((!(i2 ^ s) & 1) << 11) | ((off >> 1) & 0x7ff);
        let mut b = [0u8; 4];
        b[..2].copy_from_slice(&(h1 as u16).to_le_bytes());
        b[2..].copy_from_slice(&(h2 as u16).to_le_bytes());
        let t = run(
            Arch::Armv7,
            vec![rel(0x1004, R_ARM_THM_PC22, 1, None, Some(b), true)],
            false,
        );
        assert_eq!(edges(&t)[0].2, "call");
        assert_eq!(edges(&t)[0].1.as_deref(), Some("0x1010"));
    }

    fn refs(t: &Truth) -> Vec<(String, String, Option<String>)> {
        t.xrefs
            .refs
            .iter()
            .map(|r| (r.from.clone(), r.kind.clone(), r.name.clone()))
            .collect()
    }

    #[test]
    fn gotoff_and_movw_movt_place_a_section_reference() {
        use object::elf::*;
        let obj = vec![(
            "0x1000".to_string(),
            "object".to_string(),
            Some("obj".to_string()),
        )];
        // i386 GOTOFF: V = S + A - GOT
        let t = run(
            Arch::I686,
            vec![rel(
                0x1002,
                R_386_GOTOFF,
                2,
                None,
                word(0x2006 - 0x3000),
                true,
            )],
            true,
        );
        assert_eq!(refs(&t), obj);
        // ARM Thumb-2 MOVW/MOVT pair: low and high halves of 0x2006
        let mov = |imm: u32, top: bool| -> Option<[u8; 4]> {
            let h1 = if top { 0xf2c0u32 } else { 0xf240 }
                | ((imm >> 12) & 0xf)
                | (((imm >> 11) & 1) << 10);
            let h2 = (((imm >> 8) & 7) << 12) | (imm & 0xff);
            let mut b = [0u8; 4];
            b[..2].copy_from_slice(&(h1 as u16).to_le_bytes());
            b[2..].copy_from_slice(&(h2 as u16).to_le_bytes());
            Some(b)
        };
        let pair = vec![
            rel(
                0x1002,
                R_ARM_THM_MOVW_ABS_NC,
                2,
                None,
                mov(0x2006, false),
                true,
            ),
            rel(0x1006, R_ARM_THM_MOVT_ABS, 2, None, mov(0, true), true),
        ];
        let t = run(Arch::Armv7, pair, true);
        assert_eq!(refs(&t), obj);
        // the high half counts: 0x1_0006 is in `far`, not in `obj`
        let pair = vec![
            rel(
                0x1002,
                R_ARM_THM_MOVW_ABS_NC,
                2,
                None,
                mov(0x0006, false),
                true,
            ),
            rel(0x1006, R_ARM_THM_MOVT_ABS, 2, None, mov(1, true), true),
        ];
        let far = vec![sym("far", 0x1_0004, 8, STT_OBJECT.0, STB_LOCAL.0)];
        let t = finish(&derived_for(Arch::Armv7, pair, true, far), "sha", None);
        assert_eq!(
            refs(&t),
            vec![(
                "0x1000".to_string(),
                "object".to_string(),
                Some("far".to_string())
            )]
        );
        // a MOVT without its MOVW is not guessed
        let t = run(
            Arch::Armv7,
            vec![rel(0x1006, R_ARM_THM_MOVT_ABS, 2, None, mov(0, true), true)],
            true,
        );
        assert!(refs(&t).is_empty());
        assert_eq!(t.xrefs.ambiguous[0].reason, "movw_movt_unpaired");
        // an ARM PC-relative literal through a section symbol: bias unknown
        let t = run(
            Arch::Armv7,
            vec![rel(0x100c, R_ARM_REL32, 2, None, word(0x10), true)],
            true,
        );
        assert!(refs(&t).is_empty());
        assert_eq!(t.xrefs.ambiguous[0].reason, "pc_bias_unknown");
        assert_eq!(t.functions[0].truth_incomplete, vec!["xrefs"]);
    }

    #[test]
    fn an_i386_gotoff_jump_table_is_read() {
        use object::elf::*;
        let got = |a: i64| word(a - 0x3000);
        let mut rs = vec![rel(0x1002, R_386_GOTOFF, 2, None, got(0x2010), true)];
        for (i, target) in [0x1004i64, 0x1008, 0x100c, 0x1008].iter().enumerate() {
            rs.push(rel(
                0x2010 + 4 * i as u64,
                R_386_GOTOFF,
                1,
                None,
                got(*target),
                false,
            ));
        }
        let t = run(Arch::I686, rs, false);
        let tab = &t.jumptables.tables[0];
        assert_eq!((tab.table.as_str(), tab.entries), ("0x2010", 4));
        assert_eq!(tab.targets, vec!["0x1004", "0x1008", "0x100c"]);
        assert_eq!(tab.functions, vec!["0x1000"]);
    }

    #[test]
    fn a_call_site_ending_its_function_belongs_to_it() {
        // a noreturn call as a function's last instruction returns to the next
        // function's first byte
        assert_eq!(site_pc(None, Some(0x1010)), Some(0x100f));
        assert_eq!(site_pc(Some(0x100a), Some(0x1010)), Some(0x100a));
    }

    #[test]
    fn a_plt_call_to_a_function_the_binary_defines_is_its_edge() {
        use object::elf::*;
        // a shared object calls its own preemptible `foo` through the PLT: the
        // relocation names the defined symbol, objdump names the stub `foo@plt`
        let mut d = derived_for(
            Arch::X86_64,
            vec![rel(0x1005, R_X86_64_PLT32, 4, Some(-4), None, true)],
            false,
            vec![sym("foo", 0x1010, 0x10, STT_FUNC.0, 1)],
        );
        d.names.insert(0x1010, vec!["foo".into()]);
        let decoded = |label: &str| Decoded {
            site: 0x1004,
            target: 0x5000,
            label: Some(label.into()),
            has_offset: false,
            call: true,
        };
        let (callers, flagged) = audit(&d, &[decoded("foo@plt")]);
        assert_eq!((callers, flagged.len()), (1, 0));
        let (_, flagged) = audit(&d, &[decoded("bar@plt")]);
        assert_eq!(flagged[&0].0, vec!["import:bar"]);
    }

    #[test]
    fn unwind_sections_are_not_read() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/re_truth/armv7.elf"
        ))
        .unwrap();
        let f = object::File::parse(&*data).unwrap();
        let eh = f.section_by_name(".ARM.exidx").unwrap();
        assert!(
            eh.relocations().next().is_some(),
            "the fixture has .ARM.exidx relocations"
        );
        let (lo, hi) = (eh.address(), eh.address() + eh.size());
        let m = read_model(&data).unwrap();
        assert!(!m.relocs.is_empty());
        assert!(m.relocs.iter().all(|r| r.place < lo || r.place >= hi));
    }

    #[test]
    fn x86_roles_come_from_the_bytes_before_the_field() {
        assert_eq!(x86_site_role([0x00, 0xe8]), X86Role::Call);
        assert_eq!(x86_site_role([0x00, 0xe9]), X86Role::Jump);
        assert_eq!(x86_site_role([0x0f, 0x85]), X86Role::Jump);
        // lea 0x0(%rip), %rax: 48 8d 05
        assert_eq!(x86_site_role([0x8d, 0x05]), X86Role::Memory);
        // call *x(%rip): ff 15; jmp *x(%rip): ff 25; i386 call *x@GOT(%ebx): ff 93
        assert_eq!(x86_site_role([0xff, 0x15]), X86Role::IndirectCall);
        assert_eq!(x86_site_role([0xff, 0x25]), X86Role::IndirectJump);
        assert_eq!(x86_site_role([0xff, 0x93]), X86Role::IndirectCall);
        assert_eq!(x86_site_role([0x48, 0xc7]), X86Role::Unknown);
    }

    /// HIGH 3: a PC32 through a section symbol is a call when the opcode is
    /// e8, a tail call when it is e9, an address when it is a memory operand,
    /// and ambiguous otherwise; a jump into the caller itself (its cold part)
    /// is no edge.
    #[test]
    fn an_x86_64_pc32_call_through_a_section_symbol_is_an_edge() {
        use object::elf::*;
        let pc32 = |before: [u8; 2], target: i64| {
            rel_after(
                rel(
                    0x1005,
                    R_X86_64_PC32,
                    1,
                    Some(target - 0x1000 - 4),
                    None,
                    true,
                ),
                before,
            )
        };
        let t = run(Arch::X86_64, vec![pc32([0x00, 0xe8], 0x1010)], false);
        assert_eq!(
            edges(&t),
            vec![("0x1000".into(), Some("0x1010".into()), "call".into())]
        );
        assert!(t.callgraph.address_taken.is_empty());
        let t = run(Arch::X86_64, vec![pc32([0x00, 0xe9], 0x1010)], false);
        assert_eq!(edges(&t)[0].2, "tail");
        // lea f2(%rip): a memory operand, no edge; where in f2 it points
        // depends on the immediate size, so it is ambiguous, not address-taken
        let t = run(Arch::X86_64, vec![pc32([0x8d, 0x05], 0x1010)], false);
        assert!(edges(&t).is_empty());
        assert!(t.callgraph.address_taken.is_empty());
        assert_eq!(t.xrefs.ambiguous[0].reason, "pc_bias");
        // an opcode that says neither: not guessed
        let t = run(Arch::X86_64, vec![pc32([0x48, 0xc7], 0x1010)], false);
        assert!(edges(&t).is_empty() && t.callgraph.address_taken.is_empty());
        assert_eq!(t.xrefs.ambiguous[0].reason, "opcode_unknown");
        assert_eq!(t.functions[0].truth_incomplete, vec!["callgraph", "xrefs"]);
        // jne into the caller's own body (a cold part): a branch
        let t = run(Arch::X86_64, vec![pc32([0x0f, 0x85], 0x100c)], false);
        assert!(edges(&t).is_empty());
        assert!(t.callgraph.unresolved.is_empty());
        assert!(t.xrefs.refs.is_empty() && t.xrefs.ambiguous.is_empty());
    }

    /// -fno-plt: a call through the GOT to an import is an edge on x86 (the
    /// ModRM says call or jmp); a GOT load of an import on AArch64/ARM may be a
    /// call, so the caller is flagged.
    #[test]
    fn got_calls_to_imports_are_edges_or_flagged() {
        use object::elf::*;
        let puts = vec![Sym {
            name: "puts".into(),
            value: 0,
            size: 0,
            typ: STT_FUNC.0,
            bind: 1,
            defined: false,
        }];
        let got = |before: [u8; 2]| {
            vec![rel_after(
                rel(0x1006, R_X86_64_GOTPCRELX, 4, Some(-4), None, true),
                before,
            )]
        };
        for (before, kind) in [([0xff, 0x15], "call"), ([0xff, 0x25], "tail")] {
            let t = finish(
                &derived_for(Arch::X86_64, got(before), false, puts.clone()),
                "sha",
                None,
            );
            let e = &t.callgraph.edges[0];
            assert_eq!((e.import.as_deref(), e.kind.as_str()), (Some("puts"), kind));
        }
        // mov puts@GOTPCREL(%rip), %rax: the address, no edge, no flag
        let t = finish(
            &derived_for(Arch::X86_64, got([0x8b, 0x05]), false, puts.clone()),
            "sha",
            None,
        );
        assert!(t.callgraph.edges.is_empty() && t.callgraph.incomplete.is_empty());
        let a64 = vec![rel(0x1004, R_AARCH64_ADR_GOT_PAGE, 4, Some(0), None, true)];
        let t = finish(&derived_for(Arch::Aarch64, a64, false, puts), "sha", None);
        assert!(t.callgraph.edges.is_empty());
        assert_eq!(
            t.callgraph.incomplete[0].reasons,
            vec!["got_reference_to_import"]
        );
        assert_eq!(t.functions[0].truth_incomplete, vec!["callgraph"]);
    }

    /// An IFUNC symbol's value is its resolver: no edge to it, the caller
    /// flagged.
    #[test]
    fn a_call_to_an_ifunc_is_flagged_not_an_edge_to_the_resolver() {
        use object::elf::*;
        let ifunc = vec![sym("memcpy", 0x1010, 0x10, STT_GNU_IFUNC.0, 1)];
        let r = vec![rel(0x1004, R_AARCH64_CALL26, 4, Some(0), None, true)];
        let t = finish(&derived_for(Arch::Aarch64, r, false, ifunc), "sha", None);
        assert!(t.callgraph.edges.is_empty());
        assert_eq!(t.callgraph.incomplete[0].reasons, vec!["ifunc"]);
    }

    /// HIGH 4: GCC's section anchors on AArch64/ARM: a reference through a
    /// section symbol from a GCC unit is ambiguous; the same from clang is placed.
    #[test]
    fn gcc_anchor_references_are_ambiguous_clang_ones_are_not() {
        use object::elf::*;
        let r = || {
            vec![rel(
                0x1004,
                R_AARCH64_ADD_ABS_LO12_NC,
                2,
                Some(6),
                None,
                true,
            )]
        };
        let t = finish(
            &derived_by(Arch::Aarch64, r(), true, Vec::new(), "GNU C17 14.2.0 -O2"),
            "sha",
            None,
        );
        assert!(refs(&t).is_empty());
        assert_eq!(t.xrefs.ambiguous[0].reason, "section_anchor");
        let t = run(Arch::Aarch64, r(), true);
        assert_eq!(
            refs(&t),
            vec![("0x1000".into(), "object".into(), Some("obj".into()))]
        );
    }

    /// The anchor rule's producer test: a unit is clang's only when its
    /// producer says "clang version" (a GCC unit may name a clang path in its
    /// flags); a function without DWARF may be GCC's.
    #[test]
    fn anchor_producers_are_read_strictly() {
        use object::elf::*;
        let r = || {
            vec![rel(
                0x1004,
                R_AARCH64_ADD_ABS_LO12_NC,
                2,
                Some(6),
                None,
                true,
            )]
        };
        let anchored = |producer: &str| {
            let t = finish(
                &derived_by(Arch::Aarch64, r(), true, Vec::new(), producer),
                "sha",
                None,
            );
            t.xrefs
                .ambiguous
                .iter()
                .any(|a| a.reason == "section_anchor")
        };
        assert!(anchored("GNU C17 14.2.0 -O2 -I/usr/lib/clang/22/include"));
        assert!(!anchored("Homebrew clang version 22.1.8"));
        // no DIE: what built the function is unknown
        assert!(anchored(""));
    }

    /// LOW 3: `call *fp(%rip)` (ff 15) through a PC32 reads the pointer `fp`:
    /// a reference to `fp`, no edge, nothing incomplete.
    #[test]
    fn an_indirect_call_through_memory_is_a_reference_to_the_pointer() {
        use object::elf::*;
        let fp = vec![sym("fp", 0x2010, 8, STT_OBJECT.0, STB_LOCAL.0)];
        for before in [[0xff, 0x15], [0xff, 0x25]] {
            let r = vec![rel_after(
                rel(0x1006, R_X86_64_PC32, 4, Some(-4), None, true),
                before,
            )];
            let t = finish(&derived_for(Arch::X86_64, r, true, fp.clone()), "sha", None);
            assert_eq!(
                refs(&t),
                vec![("0x1000".into(), "object".into(), Some("fp".into()))]
            );
            assert!(t.callgraph.edges.is_empty());
            assert!(t.functions[0].truth_incomplete.is_empty());
        }
    }

    /// MEDIUM 5: every candidate must be in the one object: `lea x+3(%rip)`
    /// one past `x` (a gap, then `y`) is not a reference to `y`.
    #[test]
    fn one_past_the_end_is_not_the_next_object() {
        use object::elf::*;
        // char x[3] at 0x2010, a gap byte, y at 0x2014
        let xy = vec![
            sym("x", 0x2010, 3, STT_OBJECT.0, STB_LOCAL.0),
            sym("y", 0x2014, 4, STT_OBJECT.0, STB_LOCAL.0),
        ];
        let lea = vec![rel_after(
            rel(
                0x1005,
                R_X86_64_PC32,
                2,
                Some(0x2013 - 0x2000 - 4),
                None,
                true,
            ),
            [0x8d, 0x05],
        )];
        let t = finish(&derived_for(Arch::X86_64, lea, true, xy), "sha", None);
        assert!(refs(&t).is_empty(), "{:?}", refs(&t));
        assert_eq!(t.xrefs.ambiguous[0].reason, "pc_bias");
        // all four inside one object: placed
        let t = run(
            Arch::X86_64,
            vec![rel_after(
                rel(
                    0x1005,
                    R_X86_64_PC32,
                    2,
                    Some(0x2004 - 0x2000 - 4),
                    None,
                    true,
                ),
                [0x8b, 0x05],
            )],
            true,
        );
        assert_eq!(
            refs(&t),
            vec![("0x1000".into(), "object".into(), Some("obj".into()))]
        );
        // one candidate in obj, the others in no object: not placed
        let t = run(
            Arch::X86_64,
            vec![rel_after(
                rel(
                    0x1005,
                    R_X86_64_PC32,
                    2,
                    Some(0x200a - 0x2000 - 4),
                    None,
                    true,
                ),
                [0x8b, 0x05],
            )],
            true,
        );
        assert!(refs(&t).is_empty(), "{:?}", refs(&t));
    }

    /// A global symbol without a size (`__bss_start`) is no label.
    #[test]
    fn linker_symbols_are_not_labels() {
        use object::elf::*;
        let bss = vec![sym("__bss_start", 0x2018, 0, 0, 1)];
        let r = vec![rel(0x1002, R_386_32, 2, None, word(0x2018), true)];
        let t = finish(&derived_for(Arch::I686, r, true, bss), "sha", None);
        assert_eq!(refs(&t), vec![("0x1000".into(), "address".into(), None)]);
    }

    /// LOW: MOVW/MOVT pairs are matched by the register they write, so two
    /// interleaved pairs are not crossed.
    #[test]
    fn interleaved_movw_movt_pairs_are_matched_by_register() {
        use object::elf::*;
        let mov = |imm: u32, top: bool, rd: u32| -> Option<[u8; 4]> {
            let h1 = if top { 0xf2c0u32 } else { 0xf240 }
                | ((imm >> 12) & 0xf)
                | (((imm >> 11) & 1) << 10);
            let h2 = (((imm >> 8) & 7) << 12) | (rd << 8) | (imm & 0xff);
            let mut b = [0u8; 4];
            b[..2].copy_from_slice(&(h1 as u16).to_le_bytes());
            b[2..].copy_from_slice(&(h2 as u16).to_le_bytes());
            Some(b)
        };
        // r0 = far (0x1_0004), r1 = obj (0x2006)
        let rs = vec![
            rel(
                0x1000,
                R_ARM_THM_MOVW_ABS_NC,
                2,
                None,
                mov(0x0004, false, 0),
                true,
            ),
            rel(
                0x1004,
                R_ARM_THM_MOVW_ABS_NC,
                2,
                None,
                mov(0x2006, false, 1),
                true,
            ),
            rel(0x1008, R_ARM_THM_MOVT_ABS, 2, None, mov(1, true, 0), true),
            rel(0x100c, R_ARM_THM_MOVT_ABS, 2, None, mov(0, true, 1), true),
        ];
        let far = vec![sym("far", 0x1_0004, 8, STT_OBJECT.0, STB_LOCAL.0)];
        let t = finish(&derived_for(Arch::Armv7, rs, true, far), "sha", None);
        let mut got = refs(&t);
        got.sort();
        assert_eq!(
            got,
            vec![
                ("0x1000".into(), "object".into(), Some("far".into())),
                ("0x1000".into(), "object".into(), Some("obj".into())),
            ]
        );
    }

    #[test]
    fn a_tail_flag_of_zero_is_not_a_tail_call() {
        use gimli::{AttributeValue, EndianSlice, LittleEndian};
        type V<'a> = AttributeValue<EndianSlice<'a, LittleEndian>>;
        assert!(!flag_value::<EndianSlice<LittleEndian>>(None));
        assert!(flag_value(Some(V::Flag(true))));
        assert!(!flag_value(Some(V::Flag(false))));
    }

    /// A caller that both calls and tail-calls one callee: `tail`, `also_call`.
    #[test]
    fn tail_takes_precedence_and_also_call_is_kept() {
        use object::elf::*;
        let rs = vec![
            rel(0x1004, R_AARCH64_CALL26, 1, Some(0x10), None, true),
            rel(0x1008, R_AARCH64_JUMP26, 1, Some(0x10), None, true),
        ];
        let t = run(Arch::Aarch64, rs, false);
        let e = &t.callgraph.edges[0];
        assert_eq!((e.kind.as_str(), e.also_call), ("tail", true));
    }

    #[test]
    fn the_truth_id_covers_every_source_a_pack_depends_on() {
        let names: Vec<&str> = truth_id_inputs().iter().map(|(n, _)| *n).collect();
        for want in [
            "retruth.rs",
            "retruth_image.rs",
            "boundaries.rs",
            "dwarf.rs",
            "identity.rs",
            "manifest.rs",
            "readers",
        ] {
            assert!(names.contains(&want), "{want}");
        }
        assert!(truth_id_inputs().iter().all(|(_, t)| !t.is_empty()));
    }

    #[test]
    fn the_truth_id_covers_the_readers_versions() {
        let l = locked_readers();
        assert!(
            l.contains("name = \"object\"") && l.contains("name = \"gimli\""),
            "{l}"
        );
    }

    #[test]
    fn the_relocs_key_is_the_wrappers() {
        // ci/re_truth_fbcc.py: normpath(join(cwd, out)).lstrip("/").replace("/", "__")
        assert_eq!(
            relocs_key("/tmp/fbwork/gcc-O2/src/./x/../prog"),
            "tmp__fbwork__gcc-O2__src__prog"
        );
    }

    #[test]
    fn track_truth_id_is_a_hash_of_this_file() {
        let id = track_truth_id();
        assert!(id.starts_with("re-truth-1+"), "{id}");
        assert_eq!(id.len(), "re-truth-1+".len() + 16);
    }
}
