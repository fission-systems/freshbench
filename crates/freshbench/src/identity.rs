//! Stable function identity.
//!
//! A target used to be named by `(project, arch, compiler, config, binary,
//! function name)`. A name is not an identity: the same name can be defined in
//! two translation units of one binary, two names can share an address
//! (aliases, COMDAT folding, identical code folding), one function can have
//! compiler clones (`.isra`, `.constprop`, `.part`) and a cold fragment lives
//! at another address than its entry.
//!
//! The identity of a function is
//!
//! - the sha256 of the unstripped binary,
//! - its entry address,
//! - the `.debug_info` offset of its `DW_TAG_subprogram` DIE, and
//! - the offset of the compilation unit that holds the DIE (an attribute of
//!   the DIE: a DIE lies in one unit, so it adds no information to the key).
//!
//! The name stays on the row as an attribute (the old key). The function's
//! range is the DIE's full address-range list, `DW_AT_ranges` included, not
//! only `[low_pc, high_pc)`; it is data of the truth ([`MapEntry::ranges`],
//! [`crate::dwarf::Subprogram::ranges`]), not part of the key.
//!
//! [`FunctionIdentity::key`] is the string two rows must agree on to be the
//! same target. It needs the DIE: an identity without one
//! ([`FunctionIdentity::die_offset`] `None`: the binary was not available, or
//! no single DIE matched) joins only by its name key, never by `(sha256,
//! entry)` alone, which two aliases or folded functions share.
//!
//! Rows written from [`crate::rows::ROW_SCHEMA`] 2 carry the identity beside
//! the name key. The M1 truth files are pinned and name functions only, so
//! M1's identities are derived from the unstripped binaries' DWARF when a row
//! is scored, and `freshbench identity-map` writes the versioned mapping from
//! each M1 name key to its identity (see [`MAP_FORMAT`]).

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::dwarf::Subprogram;
use crate::rows::RowKey;

/// Format tag on the first line of an identity map.
pub const MAP_FORMAT: &str = "freshbench-identity-map/1";

/// Who a function is, independent of what it is called.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FunctionIdentity {
    /// sha256 of the unstripped binary (the truth's `sha256`)
    pub binary_sha256: String,
    /// entry address as the truth records it (no Thumb bit)
    pub entry: u64,
    /// `.debug_info` offset of the subprogram DIE; `None` when it is unknown
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub die_offset: Option<u64>,
    /// `.debug_info` offset of the DIE's compilation unit
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cu_offset: Option<u64>,
}

impl FunctionIdentity {
    /// The identity's key: `<sha256>:<entry>:<die offset>`; `None` without a DIE.
    pub fn key(&self) -> Option<String> {
        self.die_offset
            .map(|d| format!("{}:{:#x}:{d:#x}", self.binary_sha256, self.entry))
    }

    /// `<sha256>:<entry>`: what the truth alone says. Several functions can
    /// share it, so it is a consistency check, never a join key.
    pub fn base_key(&self) -> String {
        format!("{}:{:#x}", self.binary_sha256, self.entry)
    }

    pub fn of(binary_sha256: &str, s: &Subprogram) -> FunctionIdentity {
        FunctionIdentity {
            binary_sha256: binary_sha256.to_string(),
            entry: s.entry,
            die_offset: Some(s.die_offset),
            cu_offset: Some(s.cu_offset),
        }
    }

    /// What the truth says without DWARF.
    pub fn base(binary_sha256: &str, entry: u64) -> FunctionIdentity {
        FunctionIdentity {
            binary_sha256: binary_sha256.to_string(),
            entry,
            die_offset: None,
            cu_offset: None,
        }
    }
}

/// How a (name, address) target found its DIE.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolved {
    /// exactly one DIE at the address has the name
    Name,
    /// no DIE has the name but exactly one DIE is at the address: the target's
    /// name is another name of the same function (alias, weak symbol)
    Address,
    /// several DIEs at the address have the name and the source file did not
    /// pick one (same-name statics folded to one address)
    Ambiguous,
    /// no DIE at the address
    Missing,
    /// the unstripped binary was not available
    NoBinary,
}

impl Resolved {
    pub fn is_resolved(self) -> bool {
        matches!(self, Resolved::Name | Resolved::Address)
    }
}

/// The DIE of the target `name` at `address`, if one DIE is it.
///
/// Candidates are the subprograms whose entry address is `address`. Among
/// them the ones with the name (or linkage name) are the match; if several
/// have it, `source` (the function's file in the project) picks the one whose
/// compilation unit it ends. A target whose name no DIE has but that has one
/// DIE at its address is an alias of it. The name is never enough: the same
/// name at two addresses is two functions.
pub fn resolve<'a>(
    subs: &'a [Subprogram],
    name: &str,
    address: u64,
    source: Option<&str>,
) -> (Resolved, Option<&'a Subprogram>) {
    let at: Vec<&Subprogram> = subs.iter().filter(|s| s.entry == address).collect();
    let named: Vec<&Subprogram> = at
        .iter()
        .copied()
        .filter(|s| s.name.as_deref() == Some(name) || s.linkage_name.as_deref() == Some(name))
        .collect();
    match named.len() {
        1 => return (Resolved::Name, Some(named[0])),
        0 => {}
        _ => {
            let by_source: Vec<&Subprogram> = named
                .iter()
                .copied()
                .filter(|s| {
                    source.is_some_and(|f| {
                        !f.is_empty() && (s.cu_name == f || s.cu_name.ends_with(&format!("/{f}")))
                    })
                })
                .collect();
            return match by_source.len() {
                1 => (Resolved::Name, Some(by_source[0])),
                _ => (Resolved::Ambiguous, None),
            };
        }
    }
    match at.len() {
        0 => (Resolved::Missing, None),
        1 => (Resolved::Address, Some(at[0])),
        _ => (Resolved::Ambiguous, None),
    }
}

/// Whether [`compiler_clone`] reads the symbols of a language: C and C++,
/// whose identifiers have no `.`; Go's (`main.f`) do.
pub fn clone_rule_applies(lang: crate::language::Language) -> bool {
    matches!(
        lang,
        crate::language::Language::C | crate::language::Language::Cpp
    )
}

/// The function symbols of a binary's symbol table by address: the names the
/// toolchain gave the code at each address. On 32-bit ARM the Thumb bit of a
/// function symbol is cleared, so the address is the one DWARF and the truth
/// use; no other architecture has such a bit (x86 functions start at odd
/// addresses).
pub fn function_symbols(data: &[u8]) -> Result<std::collections::HashMap<u64, Vec<String>>> {
    use object::{Object, ObjectSymbol};
    let f = object::File::parse(data)?;
    let thumb = f.architecture() == object::Architecture::Arm;
    let mut out: std::collections::HashMap<u64, Vec<String>> = std::collections::HashMap::new();
    for s in f.symbols() {
        if s.kind() != object::SymbolKind::Text || s.is_undefined() {
            continue;
        }
        let Ok(name) = s.name() else { continue };
        if name.is_empty() {
            continue;
        }
        let at = if thumb { s.address() & !1 } else { s.address() };
        out.entry(at).or_default().push(name.to_string());
    }
    for v in out.values_mut() {
        v.sort();
        v.dedup();
    }
    Ok(out)
}

/// Is the code at a function's entry a compiler clone, and which symbol says
/// so? `at_entry` is what [`function_symbols`] has at the entry.
///
/// GCC writes a function it specialised (`.constprop`: a constant argument
/// propagated in), rewrote the parameters of (`.isra`) or split (`.part`: the
/// rest of a partly inlined function) as a concrete DIE whose
/// `DW_AT_abstract_origin` is the source function, so the DIE has the source
/// name and nothing in DWARF says the code is not that function as written
/// (`scale.constprop.0` can be `x * 3; ret` for a function with a branch). The
/// symbol table does: the code at the entry has only derived names,
/// `<name>.<suffix>`.
///
/// The rule is that fact, not a list of suffixes: the entry has function
/// symbols, and every one of them is a name, a `.` and more. A `.` is part of
/// no C identifier, and of no Itanium-mangled C++ name except as the clone
/// suffix the C++ ABI defines for exactly this (`_ZL5scaleii.constprop.0`), so
/// such a symbol is not a source function's own name; when no symbol at the
/// entry is a plain name, the code there is a derived function and not the
/// source one. A clone of an internal-linkage C++ function has no
/// `DW_AT_linkage_name` to compare with, so the rule does not compare names.
/// An entry without a symbol is no evidence and is not a clone. Languages
/// whose symbols are dotted names (Go's `main.f`) are not for this rule
/// ([`clone_rule_applies`]).
///
/// Whole functions with only a dotted symbol match too, and are refused and
/// counted rather than guessed at; none occurs in the local M1 binaries:
/// - a function renamed by link-time optimisation (`.lto_priv.N`, `.llvm.N`):
///   the symbol table cannot tell it from a clone;
/// - a GNU C nested function (`inner.0`): the compiler names it, but it is
///   never a target, since a C target is a top-level definition of its TU
///   (`csyntax::definitions`);
/// - a function whose source gives it an assembler name with a `.`
///   (`__asm__("labelled.v2")`): the source, not the compiler, chose the dot.
pub fn compiler_clone(at_entry: &[String]) -> Option<&str> {
    let derived = |s: &str| {
        s.split_once('.')
            .is_some_and(|(base, suffix)| !base.is_empty() && !suffix.is_empty())
    };
    if at_entry.is_empty() || !at_entry.iter().all(|s| derived(s)) {
        return None;
    }
    at_entry.first().map(String::as_str)
}

/// One line of an identity map (after the header): a target's name key, its
/// identity and the attributes the truth and the scorer need.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapEntry {
    #[serde(flatten)]
    pub key: RowKey,
    #[serde(flatten)]
    pub identity: FunctionIdentity,
    pub resolved: Resolved,
    /// `DW_AT_name` of the DIE's compilation unit
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cu_name: Option<String>,
    /// the DIE's full address-range list (hot and cold parts)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<(u64, u64)>,
}

/// First line of an identity map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapHeader {
    pub format: String,
    /// sha256 over the sorted `<path> <sha256 of the file>` lines (joined by
    /// `\n`) of the truth files the map was generated from, so a map states
    /// which truth it belongs to; `ci/leaderboard_gate.py` recomputes it from
    /// the corpus manifest
    pub truth_sha256: String,
    pub targets: usize,
    /// targets per [`Resolved`] spelling
    pub resolved: BTreeMap<String, usize>,
    /// every target resolved to a DIE
    pub complete: bool,
}

/// A whole map: header and entries sorted by name key.
#[derive(Clone, Debug, PartialEq)]
pub struct IdentityMap {
    pub header: MapHeader,
    pub entries: Vec<MapEntry>,
}

/// Build the map of an assembled corpus (or prepared tree) at `root`.
///
/// The truth gives each target's binary sha256 and address; the unstripped
/// binary's DWARF gives the DIE. A binary that is not under `root` leaves its
/// targets as [`Resolved::NoBinary`] (an incomplete map, said in the header);
/// a binary whose sha256 is not the truth's is an error.
pub fn build_map(root: &Path) -> Result<IdentityMap> {
    let units = crate::corpus::units(root)?;
    let mut truth_lines = Vec::new();
    // (build, project, binary) -> where it is
    struct Job<'a> {
        unit: &'a crate::corpus::Unit,
        binary: &'a str,
    }
    let mut jobs = Vec::new();
    for u in &units {
        let t = &u.targets;
        // the truth file as it is on disk: its path under the root and the
        // sha256 of its bytes (what the corpus manifest records for it)
        let rel = if root.join("truth").is_dir() {
            format!("truth/{}/{}/targets.json", u.build, t.project)
        } else {
            let dir = u.binaries.strip_suffix("/binaries").unwrap_or(&u.binaries);
            format!("{dir}/manifest.json")
        };
        let bytes = std::fs::read(root.join(&rel)).with_context(|| format!("read {rel}"))?;
        truth_lines.push(format!("{rel} {}", crate::manifest::sha256_bytes(&bytes)));
        for bin in t.binaries.keys() {
            jobs.push(Job {
                unit: u,
                binary: bin,
            });
        }
    }
    truth_lines.sort();
    let truth_sha256 = crate::manifest::sha256_bytes(truth_lines.join("\n").as_bytes());
    let per: Vec<Result<Vec<MapEntry>>> = jobs
        .par_iter()
        .map(|j| {
            let t = &j.unit.targets;
            let b = &t.binaries[j.binary];
            let path = root.join(&j.unit.binaries).join(j.binary);
            let data = match std::fs::read(&path) {
                Ok(data) => Some(data),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
            };
            let subs = match &data {
                Some(d) => {
                    let got = crate::manifest::sha256_bytes(d);
                    if got != b.sha256 {
                        bail!(
                            "{}: sha256 {got} is not the truth's {}",
                            path.display(),
                            b.sha256
                        );
                    }
                    Some(
                        crate::dwarf::subprograms(d)
                            .with_context(|| format!("DWARF subprograms of {}", path.display()))?,
                    )
                }
                None => None,
            };
            let mut out = Vec::new();
            for f in &b.functions {
                let key = RowKey {
                    project: t.project.clone(),
                    arch: t.arch.clone(),
                    compiler: t.compiler.clone(),
                    config: t.config.clone(),
                    binary: j.binary.to_string(),
                    function: f.name.clone(),
                };
                let base = FunctionIdentity::base(&b.sha256, f.address);
                // Use the scorer's actual target resolver. In particular a
                // C++ key is not a DWARF name; the recorded DIE is authoritative.
                anyhow::ensure!(
                    f.die_offset.is_some() == f.cu_offset.is_some(),
                    "{key}: incomplete recorded DIE identity"
                );
                let (resolved, hit) = match &subs {
                    Some(s) => {
                        let target = crate::dataset::Target {
                            key: key.clone(),
                            address: Some(f.address),
                            source_path: f.source_path.clone(),
                            source: f.source.clone(),
                            binary_path: None,
                            flags: t.flags.clone(),
                            binary_sha256: b.sha256.clone(),
                            truth_die: f.die_offset.zip(f.cu_offset),
                            language: t.language,
                            line: f.line,
                            qualified_name: f.qualified_name.clone(),
                            linkage_name: f.linkage_name.clone(),
                        };
                        let (_, hit, resolved) = crate::dataset::resolve_target(s, &target, &path)?;
                        (resolved, hit)
                    }
                    None => (Resolved::NoBinary, None),
                };
                let entry = match hit {
                    Some(s) => MapEntry {
                        key,
                        identity: FunctionIdentity::of(&b.sha256, s),
                        resolved,
                        cu_name: Some(s.cu_name.clone()).filter(|n| !n.is_empty()),
                        ranges: s.ranges.clone(),
                    },
                    None => MapEntry {
                        key,
                        identity: base,
                        resolved,
                        cu_name: None,
                        ranges: Vec::new(),
                    },
                };
                out.push(entry);
            }
            Ok(out)
        })
        .collect();
    let mut entries = Vec::new();
    for p in per {
        entries.extend(p?);
    }
    entries.sort_by(|a, b| a.key.cmp(&b.key));
    for w in entries.windows(2) {
        if w[0].key == w[1].key {
            bail!("target {} occurs twice in the truth", w[0].key);
        }
    }
    // one identity under two names would join two targets
    let mut seen: BTreeMap<String, &RowKey> = BTreeMap::new();
    for e in &entries {
        if let Some(k) = e.identity.key() {
            if let Some(other) = seen.insert(k.clone(), &e.key) {
                bail!("identity {k} is claimed by {other} and {}", e.key);
            }
        }
    }
    let mut resolved: BTreeMap<String, usize> = BTreeMap::new();
    for e in &entries {
        let name = serde_json::to_value(e.resolved)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        *resolved.entry(name).or_default() += 1;
    }
    let complete = entries.iter().all(|e| e.resolved.is_resolved());
    Ok(IdentityMap {
        header: MapHeader {
            format: MAP_FORMAT.to_string(),
            truth_sha256,
            targets: entries.len(),
            resolved,
            complete,
        },
        entries,
    })
}

impl IdentityMap {
    /// The map's bytes: JSON lines, header first, entries in key order; gzip
    /// when `gz` (no timestamp, so the same map is the same bytes).
    pub fn to_bytes(&self, gz: bool) -> Result<Vec<u8>> {
        let mut text = Vec::new();
        serde_json::to_writer(&mut text, &self.header)?;
        text.push(b'\n');
        for e in &self.entries {
            serde_json::to_writer(&mut text, e)?;
            text.push(b'\n');
        }
        if !gz {
            return Ok(text);
        }
        let mut enc = flate2::GzBuilder::new()
            .mtime(0)
            .write(Vec::new(), flate2::Compression::best());
        enc.write_all(&text)?;
        Ok(enc.finish()?)
    }

    pub fn read(path: &Path) -> Result<IdentityMap> {
        let mut lines = crate::rows::open_lines(path)?.lines();
        let first = lines
            .next()
            .with_context(|| format!("{}: empty identity map", path.display()))??;
        let header: MapHeader = serde_json::from_str(&first)
            .with_context(|| format!("{}: identity map header", path.display()))?;
        if header.format != MAP_FORMAT {
            bail!(
                "{}: identity map format {:?}, this reader reads {MAP_FORMAT}",
                path.display(),
                header.format
            );
        }
        let mut entries = Vec::new();
        for line in lines {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            entries.push(serde_json::from_str(&line).context("identity map entry")?);
        }
        if entries.len() != header.targets {
            bail!(
                "{}: header says {} targets, file has {}",
                path.display(),
                header.targets,
                entries.len()
            );
        }
        Ok(IdentityMap { header, entries })
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    //! Hand-built DWARF 4 in an x86-64 ELF: no compiler, no corpus binary.

    use object::write::{Object, StandardSection, Symbol, SymbolSection};
    use object::{
        Architecture, BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope,
    };

    /// per unit: (die label, `.debug_info` offset)
    pub type DieOffsets = Vec<Vec<(&'static str, u64)>>;

    pub const TAG_CU: u8 = 0x11;
    pub const TAG_SUBPROGRAM: u8 = 0x2e;

    /// One DIE of a fixture unit.
    pub enum Code {
        /// `DW_AT_low_pc` + `DW_AT_high_pc` (length form)
        Pc(u64, u64),
        /// `DW_AT_ranges`: entries of the unit's range list
        Ranges(Vec<(u64, u64)>),
        /// `DW_AT_ranges` and a `DW_AT_entry_pc`
        RangesEntry(Vec<(u64, u64)>, u64),
        /// no code (an abstract instance)
        None,
    }

    pub struct Die {
        /// label other DIEs refer to
        pub label: &'static str,
        pub name: Option<&'static str>,
        pub code: Code,
        /// `DW_AT_abstract_origin` to another DIE of the same unit, by label
        pub origin: Option<&'static str>,
    }

    pub struct Unit {
        pub name: &'static str,
        pub dies: Vec<Die>,
    }

    fn uleb(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }

    /// `(elf bytes, [(unit name, [(die label, .debug_info offset)])])`
    pub fn elf(units: &[Unit], symbols: &[(&str, u64)]) -> (Vec<u8>, DieOffsets) {
        // abbreviations: 1 CU(name, low_pc=0), then per DIE shape
        // 2 pc: name low high | 3 ranges: name ranges | 4 ranges+entry_pc
        // 5 none: name | each optionally with abstract_origin (ref4): 6..9
        let mut abbrev = Vec::new();
        let mut def = |code: u64, tag: u8, attrs: &[(u64, u64)]| {
            uleb(&mut abbrev, code);
            abbrev.push(tag);
            abbrev.push(0); // no children flag patched below
            for (a, f) in attrs {
                uleb(&mut abbrev, *a);
                uleb(&mut abbrev, *f);
            }
            abbrev.extend_from_slice(&[0, 0]);
        };
        // DW_AT_name 0x03, low_pc 0x11, high_pc 0x12, ranges 0x55, entry_pc 0x52,
        // abstract_origin 0x31; forms: string 0x08, addr 0x01, data8 0x07,
        // sec_offset 0x17, ref4 0x13
        def(1, TAG_CU, &[(0x03, 0x08), (0x11, 0x01)]);
        let shapes: [&[(u64, u64)]; 4] = [
            &[(0x11, 0x01), (0x12, 0x07)],
            &[(0x55, 0x17)],
            &[(0x55, 0x17), (0x52, 0x01)],
            &[],
        ];
        for (i, extra) in shapes.iter().enumerate() {
            for origin in [false, true] {
                let code = 2 + (i as u64) * 2 + origin as u64;
                let mut attrs: Vec<(u64, u64)> = Vec::new();
                // a DIE with an origin has no name of its own
                if !origin {
                    attrs.push((0x03, 0x08));
                } else {
                    attrs.push((0x31, 0x13));
                }
                attrs.extend_from_slice(extra);
                def(code, TAG_SUBPROGRAM, &attrs);
            }
        }
        abbrev.push(0);
        // the CU abbreviation has children
        // (flag byte after the tag of abbrev 1)
        abbrev[2] = 1;

        let mut info = Vec::new();
        let mut ranges_sec: Vec<u8> = Vec::new();
        let mut offsets: Vec<Vec<(&'static str, u64)>> = Vec::new();
        for unit in units {
            let start = info.len();
            let mut body = Vec::new();
            body.extend_from_slice(&4u16.to_le_bytes()); // version
            body.extend_from_slice(&0u32.to_le_bytes()); // abbrev offset
            body.push(8); // address size
                          // CU DIE
            uleb(&mut body, 1);
            body.extend_from_slice(unit.name.as_bytes());
            body.push(0);
            body.extend_from_slice(&0u64.to_le_bytes()); // base address 0
                                                         // header is 4 (length) + 7 bytes before the first DIE
            let mut pos: Vec<(&'static str, u64)> = Vec::new();
            let mut fixups: Vec<(usize, &'static str)> = Vec::new();
            let mut here = Vec::new();
            for d in &unit.dies {
                let off = start + 4 + body.len();
                pos.push((d.label, off as u64));
                here.push((d.label, off as u64));
                let shape = match d.code {
                    Code::Pc(..) => 0,
                    Code::Ranges(_) => 1,
                    Code::RangesEntry(..) => 2,
                    Code::None => 3,
                };
                let code = 2 + shape * 2 + d.origin.is_some() as u64;
                uleb(&mut body, code);
                match d.origin {
                    Some(l) => {
                        fixups.push((body.len(), l));
                        body.extend_from_slice(&0u32.to_le_bytes());
                    }
                    None => {
                        body.extend_from_slice(d.name.unwrap_or("").as_bytes());
                        body.push(0);
                    }
                }
                match &d.code {
                    Code::Pc(lo, len) => {
                        body.extend_from_slice(&lo.to_le_bytes());
                        body.extend_from_slice(&len.to_le_bytes());
                    }
                    Code::Ranges(r) | Code::RangesEntry(r, _) => {
                        body.extend_from_slice(&(ranges_sec.len() as u32).to_le_bytes());
                        for (a, b) in r {
                            ranges_sec.extend_from_slice(&a.to_le_bytes());
                            ranges_sec.extend_from_slice(&b.to_le_bytes());
                        }
                        ranges_sec.extend_from_slice(&[0u8; 16]);
                        if let Code::RangesEntry(_, e) = &d.code {
                            body.extend_from_slice(&e.to_le_bytes());
                        }
                    }
                    Code::None => {}
                }
            }
            body.push(0); // end of the CU's children
            for (at, label) in fixups {
                let target = pos
                    .iter()
                    .find(|(l, _)| *l == label)
                    .map(|(_, o)| *o)
                    .expect("origin label") as usize;
                // ref4 is relative to the unit header
                let rel = (target - start) as u32;
                body[at..at + 4].copy_from_slice(&rel.to_le_bytes());
            }
            info.extend_from_slice(&(body.len() as u32).to_le_bytes());
            info.extend_from_slice(&body);
            offsets.push(here);
        }

        let mut o = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
        let text = o.section_id(StandardSection::Text);
        o.set_section_data(text, vec![0x90; 0x4000], 1);
        for (name, data) in [
            (".debug_info", info),
            (".debug_abbrev", abbrev),
            (".debug_ranges", ranges_sec),
        ] {
            let s = o.add_section(Vec::new(), name.as_bytes().to_vec(), SectionKind::Debug);
            o.set_section_data(s, data, 1);
        }
        for (n, v) in symbols {
            o.add_symbol(Symbol {
                name: n.as_bytes().to_vec(),
                value: *v,
                size: 1,
                kind: SymbolKind::Text,
                scope: SymbolScope::Linkage,
                weak: false,
                section: SymbolSection::Section(text),
                flags: SymbolFlags::None,
            });
        }
        (o.write().expect("write elf"), offsets)
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;
    use crate::dwarf::subprograms;

    fn die(label: &'static str, name: &'static str, code: Code) -> Die {
        Die {
            label,
            name: Some(name),
            code,
            origin: None,
        }
    }

    fn find(subs: &[Subprogram], off: u64) -> &Subprogram {
        subs.iter().find(|s| s.die_offset == off).unwrap()
    }

    #[test]
    fn identity_key_needs_a_die_and_base_key_is_shared() {
        let a = FunctionIdentity {
            binary_sha256: "ab".into(),
            entry: 0x1000,
            die_offset: Some(0x2d),
            cu_offset: Some(0),
        };
        assert_eq!(a.key().as_deref(), Some("ab:0x1000:0x2d"));
        assert_eq!(a.base_key(), "ab:0x1000");
        let b = FunctionIdentity::base("ab", 0x1000);
        assert_eq!(b.key(), None);
        assert_eq!(a.base_key(), b.base_key());
        // an identity without a DIE writes only what it knows
        assert_eq!(
            serde_json::to_string(&b).unwrap(),
            r#"{"binary_sha256":"ab","entry":4096}"#
        );
    }

    /// The same name defined as a static in two translation units of one
    /// binary: one name, two functions.
    #[test]
    fn same_name_statics_in_two_units_are_two_identities() {
        let (elf, offs) = elf(
            &[
                Unit {
                    name: "src/a.c",
                    dies: vec![die("f", "helper", Code::Pc(0x1000, 0x20))],
                },
                Unit {
                    name: "src/b.c",
                    dies: vec![die("f", "helper", Code::Pc(0x1100, 0x30))],
                },
            ],
            &[],
        );
        let subs = subprograms(&elf).unwrap();
        assert_eq!(subs.len(), 2);
        let (da, db) = (offs[0][0].1, offs[1][0].1);
        assert_ne!(da, db);
        let (ra, ha) = resolve(&subs, "helper", 0x1000, Some("src/a.c"));
        let (rb, hb) = resolve(&subs, "helper", 0x1100, Some("src/b.c"));
        assert_eq!((ra, rb), (Resolved::Name, Resolved::Name));
        let (ia, ib) = (
            FunctionIdentity::of("sha", ha.unwrap()),
            FunctionIdentity::of("sha", hb.unwrap()),
        );
        assert_eq!(ia.die_offset, Some(da));
        assert_eq!(ib.die_offset, Some(db));
        assert_ne!(ia.cu_offset, ib.cu_offset);
        assert_ne!(ia.key(), ib.key());
        assert_eq!(ha.unwrap().cu_name, "src/a.c");
    }

    /// Two statics of one name that identical code folding put at one
    /// address: the name and the address are the same, the DIEs are not.
    #[test]
    fn same_name_folded_to_one_address_is_told_apart_by_source() {
        let (elf, _) = elf(
            &[
                Unit {
                    name: "/w/src/a.c",
                    dies: vec![die("f", "cb", Code::Pc(0x1000, 0x10))],
                },
                Unit {
                    name: "/w/src/b.c",
                    dies: vec![die("f", "cb", Code::Pc(0x1000, 0x10))],
                },
            ],
            &[],
        );
        let subs = subprograms(&elf).unwrap();
        // without the file the target is ambiguous: refused, not guessed
        assert_eq!(resolve(&subs, "cb", 0x1000, None).0, Resolved::Ambiguous);
        let (r, a) = resolve(&subs, "cb", 0x1000, Some("src/a.c"));
        let (_, b) = resolve(&subs, "cb", 0x1000, Some("src/b.c"));
        assert_eq!(r, Resolved::Name);
        assert_ne!(a.unwrap().die_offset, b.unwrap().die_offset);
        // a file that is the suffix of a component, not of the path, is no match
        assert_eq!(
            resolve(&subs, "cb", 0x1000, Some("c.c")).0,
            Resolved::Ambiguous
        );
    }

    /// COMDAT / identical code folding: two names, two DIEs, one address.
    /// `(sha256, entry)` is the same, the identity is not.
    #[test]
    fn two_names_at_one_address_are_two_identities() {
        let (elf, _) = elf(
            &[
                Unit {
                    name: "a.c",
                    dies: vec![die("f", "f_int", Code::Pc(0x2000, 0x18))],
                },
                Unit {
                    name: "b.c",
                    dies: vec![die("g", "f_uint", Code::Pc(0x2000, 0x18))],
                },
            ],
            &[],
        );
        let subs = subprograms(&elf).unwrap();
        let (r1, a) = resolve(&subs, "f_int", 0x2000, None);
        let (r2, b) = resolve(&subs, "f_uint", 0x2000, None);
        assert_eq!((r1, r2), (Resolved::Name, Resolved::Name));
        let (ia, ib) = (
            FunctionIdentity::of("s", a.unwrap()),
            FunctionIdentity::of("s", b.unwrap()),
        );
        assert_eq!(ia.base_key(), ib.base_key());
        assert_ne!(ia.key(), ib.key());
    }

    /// An alias or weak symbol has a symbol-table name and no DIE of its
    /// own: its target resolves to the function's one DIE by address, and its
    /// identity is the function's.
    #[test]
    fn an_alias_resolves_to_the_function_it_names() {
        let (elf, _) = elf(
            &[Unit {
                name: "a.c",
                dies: vec![die("f", "real", Code::Pc(0x3000, 0x40))],
            }],
            &[("real", 0x3000), ("alias_of_real", 0x3000)],
        );
        let subs = subprograms(&elf).unwrap();
        let (r1, a) = resolve(&subs, "real", 0x3000, None);
        let (r2, b) = resolve(&subs, "alias_of_real", 0x3000, None);
        assert_eq!((r1, r2), (Resolved::Name, Resolved::Address));
        assert_eq!(
            FunctionIdentity::of("s", a.unwrap()),
            FunctionIdentity::of("s", b.unwrap())
        );
        // a name that is nobody's, at an address nobody has
        assert_eq!(resolve(&subs, "real", 0x3004, None).0, Resolved::Missing);
        // the right name at the wrong address is not the function
        assert_eq!(resolve(&subs, "real", 0x9999, None).0, Resolved::Missing);
    }

    /// `.isra`, `.constprop` and `.part` clones: concrete DIEs whose
    /// `DW_AT_abstract_origin` is the abstract function, so every clone has
    /// the function's name. The address, not the name, picks one.
    #[test]
    fn compiler_clones_share_a_name_and_not_an_identity() {
        let abs = Die {
            label: "abs",
            name: Some("parse"),
            code: Code::None,
            origin: None,
        };
        let clone = |label: &'static str, at: u64| Die {
            label,
            name: None,
            code: Code::Pc(at, 0x20),
            origin: Some("abs"),
        };
        let (elf, _) = elf(
            &[Unit {
                name: "a.c",
                dies: vec![
                    abs,
                    clone("whole", 0x4000),
                    clone("isra", 0x4100),
                    clone("constprop", 0x4200),
                    clone("part", 0x4300),
                ],
            }],
            &[
                ("parse", 0x4000),
                ("parse.isra.0", 0x4100),
                ("parse.constprop.0", 0x4200),
                ("parse.part.0", 0x4300),
            ],
        );
        let subs = subprograms(&elf).unwrap();
        // the abstract instance has no code and is not a function
        assert_eq!(subs.len(), 4);
        assert!(subs.iter().all(|s| s.name.as_deref() == Some("parse")));
        let origin = subs[0].origin.unwrap();
        assert!(subs.iter().all(|s| s.origin == Some(origin)));
        let mut keys = std::collections::BTreeSet::new();
        for at in [0x4000, 0x4100, 0x4200, 0x4300] {
            let (r, h) = resolve(&subs, "parse", at, None);
            assert_eq!(r, Resolved::Name, "{at:#x}");
            keys.insert(FunctionIdentity::of("s", h.unwrap()).key().unwrap());
        }
        assert_eq!(keys.len(), 4);
        // the name alone says nothing: four DIEs have it
        assert_eq!(
            subs.iter()
                .filter(|s| s.name.as_deref() == Some("parse"))
                .count(),
            4
        );
        // a clone's symbol name is an alias of its DIE (the DIE's name is "parse")
        let (r, h) = resolve(&subs, "parse.isra.0", 0x4100, None);
        assert_eq!(r, Resolved::Address);
        assert_eq!(h.unwrap().entry, 0x4100);
    }

    /// A function split into a hot and a cold part is one DIE with
    /// `DW_AT_ranges`: its range is both parts, and it has no `low_pc`.
    #[test]
    fn a_function_with_a_cold_part_keeps_all_its_ranges() {
        let (elf, offs) = elf(
            &[Unit {
                name: "a.c",
                dies: vec![
                    // the cold part is listed first and the entry says where
                    // the function starts
                    die(
                        "split",
                        "g",
                        Code::RangesEntry(vec![(0x6000, 0x6010), (0x5000, 0x5040)], 0x5000),
                    ),
                    // no entry_pc: the first range listed
                    die(
                        "noentry",
                        "h",
                        Code::Ranges(vec![(0x5100, 0x5110), (0x7000, 0x7008)]),
                    ),
                    die("plain", "k", Code::Pc(0x5200, 0x10)),
                ],
            }],
            &[],
        );
        let subs = subprograms(&elf).unwrap();
        let g = find(&subs, offs[0][0].1);
        assert_eq!(g.low_pc, None);
        assert_eq!(g.entry, 0x5000);
        assert_eq!(g.ranges, [(0x5000, 0x5040), (0x6000, 0x6010)]);
        let h = find(&subs, offs[0][1].1);
        assert_eq!(h.entry, 0x5100);
        assert_eq!(h.ranges, [(0x5100, 0x5110), (0x7000, 0x7008)]);
        let k = find(&subs, offs[0][2].1);
        assert_eq!((k.low_pc, k.entry), (Some(0x5200), 0x5200));
        assert_eq!(k.ranges, [(0x5200, 0x5210)]);
        // `dwarf::ranges` (the instruction-start path) indexes a split
        // function by its entry, in every part of it (M2-D18), not to the end
        // of the section (it used to have no entry for one); a cold part is no
        // function's key
        let idx = crate::dwarf::ranges(&elf).unwrap();
        assert_eq!(idx[&0x5200], [(0x5200, 0x5210)]);
        assert_eq!(idx[&0x5000], [(0x5000, 0x5040), (0x6000, 0x6010)]);
        assert_eq!(idx[&0x5100], [(0x5100, 0x5110), (0x7000, 0x7008)]);
        assert!(!idx.contains_key(&0x6000) && !idx.contains_key(&0x7000));
        // and the split function is selectable by its entry address
        let (r, hit) = resolve(&subs, "g", 0x5000, None);
        assert_eq!(r, Resolved::Name);
        assert_eq!(hit.unwrap().die_offset, g.die_offset);
        // an address inside the cold part is not the function's entry
        assert_eq!(resolve(&subs, "g", 0x6000, None).0, Resolved::Missing);
    }

    /// The clone rule reads the symbol table: only derived names
    /// (`<name>.<suffix>`) at the entry. Anything else is no evidence.
    #[test]
    fn a_compiler_clone_is_named_by_the_symbol_table_not_by_the_die() {
        let syms = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let clone = syms(&["scale.constprop.0"]);
        assert_eq!(compiler_clone(&clone), Some("scale.constprop.0"));
        // stacked suffixes; a C++ clone, whose DIE may have no linkage name
        let cpp = syms(&["_ZL4partPii.part.0.isra.0"]);
        assert_eq!(compiler_clone(&cpp), Some("_ZL4partPii.part.0.isra.0"));
        // the function itself is at the entry too, or an alias of it
        assert_eq!(compiler_clone(&syms(&["scale", "scale.localalias"])), None);
        assert_eq!(compiler_clone(&syms(&["_ZL4bothii"])), None);
        assert_eq!(compiler_clone(&syms(&["my_scale"])), None);
        // no symbol, or a dot that is not between a name and a suffix
        assert_eq!(compiler_clone(&[]), None);
        assert_eq!(compiler_clone(&syms(&["scale."])), None);
        assert_eq!(compiler_clone(&syms(&[".L123"])), None);
    }

    /// The real binary of `tests/fixtures/clones`: the symbols at each entry,
    /// and which DIEs the rule calls clones.
    #[test]
    fn the_clones_of_a_gcc_binary_are_found_and_the_functions_are_not() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/clones/clones-x86_64.elf"
        ))
        .unwrap();
        let syms = function_symbols(&data).unwrap();
        // an odd address keeps its low bit: only ARM has a Thumb bit
        assert_eq!(syms[&0x401009], ["split.cold"]);
        let mut clones = Vec::new();
        for s in subprograms(&data).unwrap() {
            let at = syms.get(&s.entry).map(Vec::as_slice).unwrap_or(&[]);
            if let Some(c) = compiler_clone(at) {
                clones.push((s.entry, c.to_string()));
            }
        }
        clones.sort();
        assert_eq!(
            clones,
            [
                (0x4010f0, "both.constprop.0".to_string()),
                (0x401120, "scale.constprop.0".to_string())
            ]
        );
    }

    /// A Thumb function's symbol is its address with bit 0 set; DWARF and the
    /// truth use the address. On 32-bit ARM the bit is cleared, so the clone
    /// at a Thumb entry is found; nowhere else is it (`clones-x86_64.elf` has
    /// `split.cold` at an odd address).
    #[test]
    fn a_thumb_symbol_is_found_at_its_even_address() {
        use object::write::{Object, StandardSection, Symbol, SymbolSection};
        use object::{
            Architecture, BinaryFormat, Endianness, SymbolFlags, SymbolKind, SymbolScope,
        };
        let mut o = Object::new(BinaryFormat::Elf, Architecture::Arm, Endianness::Little);
        let text = o.section_id(StandardSection::Text);
        o.set_section_data(text, vec![0; 0x100], 4);
        for (name, value) in [("f.constprop.0", 0x41), ("arm_f", 0x80)] {
            o.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value,
                size: 4,
                kind: SymbolKind::Text,
                scope: SymbolScope::Linkage,
                weak: false,
                section: SymbolSection::Section(text),
                flags: SymbolFlags::None,
            });
        }
        let syms = function_symbols(&o.write().unwrap()).unwrap();
        assert_eq!(compiler_clone(&syms[&0x40]), Some("f.constprop.0"));
        assert!(!syms.contains_key(&0x41));
        assert_eq!(syms[&0x80], ["arm_f"]);
    }

    #[test]
    fn ranges_are_sorted_merged_and_never_empty() {
        assert_eq!(
            crate::dwarf::normalize_ranges(vec![(10, 20), (0, 5), (20, 30), (7, 7), (4, 6)]),
            [(0, 6), (10, 30)]
        );
        assert!(crate::dwarf::normalize_ranges(vec![(5, 5)]).is_empty());
    }

    fn corpus(dir: &Path, with_binary: bool) {
        use crate::prepare::{PreparedBinary, PreparedBuild, SelectedFunction};
        let (elf, _) = elf(
            &[
                Unit {
                    name: "src/a.c",
                    dies: vec![die("f", "helper", Code::Pc(0x1000, 0x20))],
                },
                Unit {
                    name: "src/b.c",
                    dies: vec![
                        die("f", "helper", Code::Pc(0x1100, 0x30)),
                        die(
                            "g",
                            "split",
                            Code::Ranges(vec![(0x1200, 0x1210), (0x1400, 0x1408)]),
                        ),
                    ],
                },
            ],
            &[],
        );
        let sha = crate::manifest::sha256_bytes(&elf);
        let func = |name: &str, source: &str, address: u64| SelectedFunction {
            name: name.into(),
            source: source.into(),
            address,
            high_pc: None,
            selection_key: String::new(),
            thumb: false,
            tu_sha256: String::new(),
            source_path: String::new(),
            die_offset: None,
            cu_offset: None,
            ranges: Vec::new(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let pb = PreparedBuild {
            language: Default::default(),
            project: "o__p".into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O0".into(),
            flags: "-O0".into(),
            compiler_version: "gcc".into(),
            binaries: [(
                "p.elf".to_string(),
                PreparedBinary {
                    sha256: sha,
                    stripped_sha256: String::new(),
                    strip_tool: String::new(),
                    functions: vec![
                        func("helper", "src/a.c", 0x1000),
                        func("helper2", "src/b.c", 0x1100),
                        func("split", "src/b.c", 0x1200),
                    ],
                },
            )]
            .into(),
        };
        let d = dir.join("gcc-O0");
        std::fs::create_dir_all(d.join("binaries")).unwrap();
        std::fs::write(d.join("manifest.json"), serde_json::to_vec(&pb).unwrap()).unwrap();
        if with_binary {
            std::fs::write(d.join("binaries/p.elf"), &elf).unwrap();
        }
    }

    /// `build_map` over a prepared tree: resolutions, ranges, determinism,
    /// round trip through the file, and the incomplete map without binaries.
    #[test]
    fn the_identity_map_is_generated_from_truth_and_dwarf() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path(), true);
        let m = build_map(d.path()).unwrap();
        assert_eq!(m.header.format, MAP_FORMAT);
        assert_eq!(m.header.targets, 3);
        // helper2 is named for the folded-name case; its DIE says `helper`,
        // so it resolves through its address
        assert_eq!(m.header.resolved["name"], 2);
        assert_eq!(m.header.resolved["address"], 1);
        assert!(m.header.complete);
        let split = m
            .entries
            .iter()
            .find(|e| e.key.function == "split")
            .unwrap();
        assert_eq!(split.ranges, [(0x1200, 0x1210), (0x1400, 0x1408)]);
        assert_eq!(split.cu_name.as_deref(), Some("src/b.c"));
        assert!(m.entries.iter().all(|e| e.identity.key().is_some()));
        let keys: std::collections::BTreeSet<_> = m
            .entries
            .iter()
            .map(|e| e.identity.key().unwrap())
            .collect();
        assert_eq!(keys.len(), 3);

        // deterministic bytes, and the file reads back the same
        let again = build_map(d.path()).unwrap();
        assert_eq!(m.to_bytes(true).unwrap(), again.to_bytes(true).unwrap());
        let f = d.path().join("map.jsonl.gz");
        std::fs::write(&f, m.to_bytes(true).unwrap()).unwrap();
        assert_eq!(IdentityMap::read(&f).unwrap(), m);

        // no binary: base identities only, said in the header
        let d2 = tempfile::tempdir().unwrap();
        corpus(d2.path(), false);
        let p = build_map(d2.path()).unwrap();
        assert!(!p.header.complete);
        assert_eq!(p.header.resolved["no_binary"], 3);
        assert!(p.entries.iter().all(|e| e.identity.key().is_none()));
        assert!(p.entries.iter().all(|e| e.identity.entry != 0));
        // same truth, same digest
        assert_eq!(p.header.truth_sha256, m.header.truth_sha256);
    }

    #[test]
    fn map_uses_the_same_recorded_die_as_the_scorer() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path(), true);
        let manifest = d.path().join("gcc-O0/manifest.json");
        let mut pb: crate::prepare::PreparedBuild =
            serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        let subs = crate::dwarf::subprograms(
            &std::fs::read(d.path().join("gcc-O0/binaries/p.elf")).unwrap(),
        )
        .unwrap();
        pb.language = crate::language::Language::Cpp;
        let funcs = &mut pb.binaries.get_mut("p.elf").unwrap().functions;
        for f in funcs.iter_mut() {
            let sub = subs.iter().find(|s| s.entry == f.address).unwrap();
            f.die_offset = Some(sub.die_offset);
            f.cu_offset = Some(sub.cu_offset);
        }
        funcs[0].name = "qualified::name@line".into();
        std::fs::write(&manifest, serde_json::to_vec(&pb).unwrap()).unwrap();
        let map = build_map(d.path()).unwrap();
        assert!(map.header.complete);
        assert_eq!(map.header.resolved["name"], 3);
        let targets = crate::dataset::targets(d.path()).unwrap();
        let ids = crate::dataset::identities(d.path(), &targets).unwrap();
        for e in map.entries {
            assert_eq!(e.identity, ids[&e.key]);
        }
        let funcs = &mut pb.binaries.get_mut("p.elf").unwrap().functions;
        funcs[0].die_offset = funcs[1].die_offset;
        std::fs::write(&manifest, serde_json::to_vec(&pb).unwrap()).unwrap();
        assert!(build_map(d.path()).is_err(), "stale DIE must be refused");
        pb.language = crate::language::Language::C;
        std::fs::write(&manifest, serde_json::to_vec(&pb).unwrap()).unwrap();
        assert!(
            build_map(d.path()).is_err(),
            "C recorded DIE must agree too"
        );
    }

    #[test]
    fn a_binary_that_is_not_the_truths_is_refused() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path(), true);
        let p = d.path().join("gcc-O0/binaries/p.elf");
        let mut bytes = std::fs::read(&p).unwrap();
        bytes.push(0);
        std::fs::write(&p, bytes).unwrap();
        let e = format!("{:#}", build_map(d.path()).unwrap_err());
        assert!(e.contains("is not the truth's"), "{e}");
    }

    #[test]
    fn a_map_of_another_format_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("m.jsonl");
        std::fs::write(
            &f,
            r#"{"format":"freshbench-identity-map/9","truth_sha256":"","targets":0,"resolved":{},"complete":true}"#
                .to_string()
                + "\n",
        )
        .unwrap();
        assert!(format!("{:#}", IdentityMap::read(&f).unwrap_err()).contains("format"));
    }
}
