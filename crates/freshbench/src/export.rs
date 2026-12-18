//! The analysis export: what a tool prints beside its function list.
//!
//! RFC `docs/rfc-re-tool-tracks.md` (accepted 2026-12-03) measures a tool by
//! what it recovers under the decompiler, in tracks of their own: the call
//! graph, jump tables and cross-references (R1-R3), the disassembly (R4, a
//! pilot), and robustness and cost (R5, which needs no export). A slow tool
//! pays its startup once per binary, so every track a tool declares comes out
//! of the one list-mode call (`run --list-functions`), in the same `--out`
//! file: the function lines of `adapters/README.md` and, after them, one
//! *track line* per declared track:
//!
//! ```text
//! {"start": "0x401000", "end": "0x401040", "kind": "function", "noreturn": false}
//! {"track": "callgraph", "edges": [{"site": "0x401010", "to": "0x401100", "kind": "call"}]}
//! {"track": "jumptables", "tables": [{"jump": "0x401020", "targets": ["0x401030", "0x401034"]}]}
//! {"track": "xrefs", "refs": [{"from": "0x401012", "to": "0x602000", "kind": "data"}]}
//! ```
//!
//! A function line without `kind` and `noreturn` is today's line, and a file
//! without track lines is today's output: the function list and its score do
//! not change. The truth for the tracks comes from compiler and linker
//! metadata only (relocations, DWARF, symbols), never from another tool; the
//! scorers live in their own modules and read this one.
//!
//! This reader is in the list-mode path of `adapters.rs`, a harness file whose
//! hash is part of every reuse key, but this module is not (it is not in
//! `reuse::HARNESS`), so a track line or field added here later does not
//! invalidate a tool's outputs. A stored [`Export`] (`reuse::Listed::export`)
//! is read back by later sweeps: change its shape only by adding fields with a
//! `serde(default)`.
//!
//! Who is measured on a track is declared in `ci/tools.json` before any result
//! exists (`tracks`, [`Track`]); [`standing`] says what a binary's export is
//! before a scorer looks at it: a tool that did not declare the track is
//! `not_applicable` and leaves its denominator, never a failure.

use std::collections::BTreeMap;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::rows::MetricStatus;

/// The version of this layout. A stored export carries it.
pub const SCHEMA: u32 = 1;

pub use crate::adapters::Found;

/// A track a tool can declare in `ci/tools.json`. R5 (robustness and cost)
/// has no export and no declaration: every tool has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Track {
    /// R1: call edges between functions, and to imports
    Callgraph,
    /// R2: the targets of a switch's indirect jump
    Jumptables,
    /// R3: references from code to data, strings and functions
    Xrefs,
    /// R4 (pilot): instruction starts and data inside code
    Disasm,
    /// R6 (pilot): the stack depth, saved registers and return-address slot
    /// at each direct call (`docs/rfc-debug-tracks.md`)
    Unwind,
    /// R7 (pilot): where a variable lives, per PC range
    Varloc,
}

impl Track {
    /// The tracks every report prints. R6 and R7 are pilots that publish
    /// nothing (`docs/rfc-debug-tracks.md` D4, D5): they are in [`Track::PILOTS`]
    /// until a report prints them, so no table gains a column by this change.
    pub const ALL: [Track; 4] = [
        Track::Callgraph,
        Track::Jumptables,
        Track::Xrefs,
        Track::Disasm,
    ];

    /// The debugger-support tracks a tool may declare and a pilot scores.
    pub const PILOTS: [Track; 2] = [Track::Unwind, Track::Varloc];

    pub fn as_str(self) -> &'static str {
        match self {
            Track::Callgraph => "callgraph",
            Track::Jumptables => "jumptables",
            Track::Xrefs => "xrefs",
            Track::Disasm => "disasm",
            Track::Unwind => "unwind",
            Track::Varloc => "varloc",
        }
    }
}

/// A source language of a corpus (`docs/rfc-multilang-corpus.md`): the one
/// `language::Language`. A tool that does not list `languages` in
/// `ci/tools.json` takes part in C only.
pub use crate::language::Language;

/// `languages` of a registry entry that has none.
pub fn default_languages() -> Vec<Language> {
    vec![Language::C]
}

/// Addresses are `"0x..."` strings in the files, so a tool never has to
/// write a 64-bit number as a JSON number; `0x` is optional on reading.
mod hex {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn parse(s: &str) -> Result<u64, std::num::ParseIntError> {
        u64::from_str_radix(s.trim().trim_start_matches("0x"), 16)
    }

    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{v:#x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let s = String::deserialize(d)?;
        parse(&s).map_err(|e| serde::de::Error::custom(format!("{s:?}: not a hex address: {e}")))
    }

    pub mod opt {
        use super::*;

        pub fn serialize<S: Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
            match v {
                Some(v) => super::serialize(v, s),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
            Option::<String>::deserialize(d)?
                .map(|s| {
                    parse(&s).map_err(|e| {
                        serde::de::Error::custom(format!("{s:?}: not a hex address: {e}"))
                    })
                })
                .transpose()
        }
    }

    pub mod list {
        use super::*;

        pub fn serialize<S: Serializer>(v: &[u64], s: S) -> Result<S::Ok, S::Error> {
            s.collect_seq(v.iter().map(|a| format!("{a:#x}")))
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u64>, D::Error> {
            Vec::<String>::deserialize(d)?
                .into_iter()
                .map(|s| {
                    parse(&s).map_err(|e| {
                        serde::de::Error::custom(format!("{s:?}: not a hex address: {e}"))
                    })
                })
                .collect()
        }
    }
}

// ---- function lines -------------------------------------------------------

/// What a tool calls a function it lists, where it says. Optional: a tool
/// that does not classify its functions leaves it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionKind {
    /// an ordinary function
    Function,
    /// a stub that only jumps to another function
    Thunk,
    /// a piece of a function (a cold part, a case body the tool listed alone)
    Fragment,
    /// a kind this reader does not know
    #[serde(other)]
    Other,
}

/// What a function line says besides its start and end.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FunctionAttr {
    #[serde(with = "hex")]
    pub start: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<FunctionKind>,
    /// the tool says the function does not return
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noreturn: Option<bool>,
}

/// One function line as the adapters write it; `start` and `end` are what
/// the boundary track has always read.
#[derive(Deserialize)]
struct FunctionLine {
    #[serde(with = "hex")]
    start: u64,
    #[serde(default, with = "hex::opt")]
    end: Option<u64>,
    // read leniently: the boundary track needs `start` and `end` only, so a
    // value of the wrong type here costs that attribute, not the listing
    #[serde(default)]
    kind: Option<serde_json::Value>,
    #[serde(default)]
    noreturn: Option<serde_json::Value>,
}

// ---- track payloads -------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Call,
    /// a jump to another function in place of a call
    Tail,
    /// the tool does not say; scored on the edge set only
    #[default]
    Unknown,
}

/// A call edge. The caller is the function that holds `site` (the scorer maps
/// the address into the true function); `from` is the caller's entry where
/// the tool states it. The callee is an entry address (`to`) or an imported
/// name (`import`), never both.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Edge {
    #[serde(default, with = "hex::opt", skip_serializing_if = "Option::is_none")]
    pub site: Option<u64>,
    #[serde(default, with = "hex::opt", skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    #[serde(default, with = "hex::opt", skip_serializing_if = "Option::is_none")]
    pub to: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<String>,
    #[serde(default)]
    pub kind: EdgeKind,
}

/// An indirect call the tool saw, with the targets it resolved.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct IndirectSite {
    #[serde(with = "hex")]
    pub site: u64,
    #[serde(default, with = "hex::opt", skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    #[serde(default, with = "hex::list")]
    pub targets: Vec<u64>,
}

/// R1: the call graph.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Callgraph {
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indirect_sites: Vec<IndirectSite>,
}

/// A switch's indirect jump and the targets the tool resolved for it.
/// `function` (its entry) and `table` (the table's address) where the tool
/// states them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JumpTable {
    #[serde(with = "hex")]
    pub jump: u64,
    #[serde(default, with = "hex::opt", skip_serializing_if = "Option::is_none")]
    pub function: Option<u64>,
    #[serde(default, with = "hex::opt", skip_serializing_if = "Option::is_none")]
    pub table: Option<u64>,
    #[serde(with = "hex::list")]
    pub targets: Vec<u64>,
}

/// R2: jump tables.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Jumptables {
    #[serde(default)]
    pub tables: Vec<JumpTable>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    Data,
    String,
    Code,
}

/// A reference from the instruction at `from` to the address `to`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Ref {
    #[serde(with = "hex")]
    pub from: u64,
    #[serde(with = "hex")]
    pub to: u64,
    pub kind: RefKind,
}

/// R3: references from code.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Xrefs {
    #[serde(default)]
    pub refs: Vec<Ref>,
}

/// Bytes `[start, end)` the tool takes for data inside code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DataRange {
    #[serde(with = "hex")]
    pub start: u64,
    #[serde(with = "hex")]
    pub end: u64,
}

/// R4 (pilot): the instructions the tool decoded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Disasm {
    #[serde(default, with = "hex::list")]
    pub instructions: Vec<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_ranges: Vec<DataRange>,
}

/// A callee-saved register's slot: `sp_offset` is the slot's signed byte
/// offset from the stack pointer value at the function's entry (negative
/// below it); the scorer converts it to a CFA offset.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SavedSlot {
    pub reg: String,
    pub sp_offset: i64,
}

/// The return-address slot, as an offset from the entry stack pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RaSlot {
    pub sp_offset: i64,
}

/// What a tool says about the frame at one direct call instruction.
/// `sp_depth` is the number of bytes the stack pointer is below its value at
/// the function's entry (`entry SP - SP`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UnwindSite {
    #[serde(with = "hex")]
    pub site: u64,
    pub sp_depth: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub saved: Vec<SavedSlot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ra: Option<RaSlot>,
}

/// R6 (pilot): the frame at each direct call.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unwind {
    #[serde(default)]
    pub sites: Vec<UnwindSite>,
}

/// Where a variable lives over a PC range: a register by its ABI name, or a
/// stack slot as a signed byte offset from the entry stack pointer.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Loc {
    Reg { reg: String },
    Slot { sp_offset: i64 },
}

/// `[start, end)` and where the variable is on it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VarRange {
    #[serde(with = "hex")]
    pub start: u64,
    #[serde(with = "hex")]
    pub end: u64,
    pub loc: Loc,
}

/// One variable of the function that starts at `function`. The name is for a
/// reader only: a scorer never matches by it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VarEntry {
    #[serde(with = "hex")]
    pub function: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub ranges: Vec<VarRange>,
}

/// R7 (pilot): variable locations by PC.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Varloc {
    #[serde(default)]
    pub vars: Vec<VarEntry>,
}

/// One track line: `{"track": "<name>", ...payload}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "track", rename_all = "lowercase")]
pub enum TrackLine {
    Callgraph(Callgraph),
    Jumptables(Jumptables),
    Xrefs(Xrefs),
    Disasm(Disasm),
    Unwind(Unwind),
    Varloc(Varloc),
}

impl TrackLine {
    pub fn track(&self) -> Track {
        match self {
            TrackLine::Callgraph(_) => Track::Callgraph,
            TrackLine::Jumptables(_) => Track::Jumptables,
            TrackLine::Xrefs(_) => Track::Xrefs,
            TrackLine::Disasm(_) => Track::Disasm,
            TrackLine::Unwind(_) => Track::Unwind,
            TrackLine::Varloc(_) => Track::Varloc,
        }
    }

    /// The payload's own rules: what a scorer may rely on.
    fn validate(&self) -> Result<()> {
        match self {
            TrackLine::Callgraph(c) => {
                for (i, e) in c.edges.iter().enumerate() {
                    match (&e.to, &e.import) {
                        (Some(_), None) => {}
                        (None, Some(name)) if !name.is_empty() => {}
                        _ => bail!("edge {i}: exactly one of `to` and `import` (a name)"),
                    }
                    if e.site.is_none() && e.from.is_none() {
                        bail!("edge {i}: neither `site` nor `from`: the caller is unknown");
                    }
                }
            }
            TrackLine::Jumptables(j) => {
                for (i, t) in j.tables.iter().enumerate() {
                    if t.targets.is_empty() {
                        bail!("table {i}: no targets");
                    }
                }
            }
            TrackLine::Xrefs(_) => {}
            TrackLine::Disasm(d) => {
                for (i, r) in d.data_ranges.iter().enumerate() {
                    if r.start >= r.end {
                        bail!("data range {i}: empty or reversed");
                    }
                }
            }
            TrackLine::Unwind(u) => {
                let mut seen = std::collections::BTreeSet::new();
                for (i, s) in u.sites.iter().enumerate() {
                    // two answers for one call: which is the tool's is not ours to say
                    if !seen.insert(s.site) {
                        bail!("site {i}: {:#x} listed twice", s.site);
                    }
                    if let Some(r) = s.saved.iter().find(|r| r.reg.is_empty()) {
                        bail!("site {i}: a saved register without a name ({r:?})");
                    }
                }
            }
            TrackLine::Varloc(v) => {
                for (i, e) in v.vars.iter().enumerate() {
                    if e.ranges.is_empty() {
                        bail!("variable {i}: no ranges");
                    }
                    for r in &e.ranges {
                        if r.start >= r.end {
                            bail!(
                                "variable {i}: range {:#x}..{:#x} is empty or reversed",
                                r.start,
                                r.end
                            );
                        }
                        if matches!(&r.loc, Loc::Reg { reg } if reg.is_empty()) {
                            bail!("variable {i}: a register without a name");
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

// ---- the export of one binary ---------------------------------------------

/// Everything a tool exported for one binary besides the function list the
/// boundary track reads: the per-function attributes and the tracks it wrote.
/// A track that was written but cannot be read is in `errors` (the tool's
/// export is malformed), and its payload is absent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Export {
    pub schema: u32,
    /// functions whose line said a kind or `noreturn`, by start
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub functions: Vec<FunctionAttr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callgraph: Option<Callgraph>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jumptables: Option<Jumptables>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xrefs: Option<Xrefs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disasm: Option<Disasm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unwind: Option<Unwind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub varloc: Option<Varloc>,
    /// track name -> why its line could not be used
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub errors: BTreeMap<String, String>,
}

impl Default for Export {
    fn default() -> Self {
        Export {
            schema: SCHEMA,
            functions: Vec::new(),
            callgraph: None,
            jumptables: None,
            xrefs: None,
            disasm: None,
            unwind: None,
            varloc: None,
            errors: BTreeMap::new(),
        }
    }
}

impl Export {
    /// Nothing exported: the output of a tool that prints only a function list.
    pub fn is_empty(&self) -> bool {
        *self == Export::default()
    }

    /// Whether the tool wrote `track` and it could be read.
    pub fn has(&self, track: Track) -> bool {
        match track {
            Track::Callgraph => self.callgraph.is_some(),
            Track::Jumptables => self.jumptables.is_some(),
            Track::Xrefs => self.xrefs.is_some(),
            Track::Disasm => self.disasm.is_some(),
            Track::Unwind => self.unwind.is_some(),
            Track::Varloc => self.varloc.is_some(),
        }
    }

    fn put(&mut self, line: TrackLine) {
        match line {
            TrackLine::Callgraph(c) => self.callgraph = Some(c),
            TrackLine::Jumptables(j) => self.jumptables = Some(j),
            TrackLine::Xrefs(x) => self.xrefs = Some(x),
            TrackLine::Disasm(d) => self.disasm = Some(d),
            TrackLine::Unwind(u) => self.unwind = Some(u),
            TrackLine::Varloc(v) => self.varloc = Some(v),
        }
    }

    /// `track` could not be read: its error, and no payload of it.
    fn fail_track(&mut self, track: &str, why: String) {
        self.fail(track, why);
        match track {
            "callgraph" => self.drop_track(Track::Callgraph),
            "jumptables" => self.drop_track(Track::Jumptables),
            "xrefs" => self.drop_track(Track::Xrefs),
            "disasm" => self.drop_track(Track::Disasm),
            "unwind" => self.drop_track(Track::Unwind),
            "varloc" => self.drop_track(Track::Varloc),
            _ => {}
        }
    }

    fn fail(&mut self, track: &str, why: String) {
        self.errors.entry(track.to_string()).or_insert(why);
    }

    /// Sorted and without repeats, so the same export is the same bytes
    /// whatever order the tool listed it in.
    fn normalize(&mut self) {
        self.functions.sort();
        self.functions.dedup();
        if let Some(c) = &mut self.callgraph {
            c.edges.sort();
            c.edges.dedup();
            c.indirect_sites.sort();
            c.indirect_sites.dedup();
            for s in &mut c.indirect_sites {
                s.targets.sort_unstable();
                s.targets.dedup();
            }
        }
        if let Some(j) = &mut self.jumptables {
            for t in &mut j.tables {
                t.targets.sort_unstable();
                t.targets.dedup();
            }
            j.tables.sort();
            j.tables.dedup();
        }
        if let Some(x) = &mut self.xrefs {
            x.refs.sort();
            x.refs.dedup();
        }
        if let Some(d) = &mut self.disasm {
            d.instructions.sort_unstable();
            d.instructions.dedup();
            d.data_ranges.sort();
            d.data_ranges.dedup();
        }
        if let Some(u) = &mut self.unwind {
            for s in &mut u.sites {
                s.saved.sort();
                s.saved.dedup();
            }
            u.sites.sort();
        }
        if let Some(v) = &mut self.varloc {
            for e in &mut v.vars {
                e.ranges.sort();
                e.ranges.dedup();
            }
            v.vars.sort();
            v.vars.dedup();
        }
    }
}

/// The track a line that is not JSON says it is for (`"track": "xrefs"`),
/// `?` when it does not say; `None` when it is not a track line at all.
fn damaged_track_name(line: &str) -> Option<String> {
    let rest = line.split_once("\"track\"")?.1;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let name: String = rest
        .strip_prefix('"')
        .map(|r| {
            r.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect()
        })
        .unwrap_or_default();
    Some(if name.is_empty() { "?".into() } else { name })
}

/// Read the `--out` file of a list-mode call: the functions (as the boundary
/// track has always read them: a damaged function line is an error) and
/// the export beside them (a damaged track line, JSON or not, is that track's
/// error and costs nothing else; its payload, if an earlier line gave one, is
/// dropped with it).
pub fn parse_listing(text: &str) -> Result<(Found, Export)> {
    let mut found = Found::new();
    let mut export = Export::default();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => match damaged_track_name(line) {
                Some(name) => {
                    export.fail_track(&name, format!("not JSON: {e}"));
                    continue;
                }
                None => return Err(e.into()),
            },
        };
        if let Some(name) = value
            .get("track")
            .map(|t| t.as_str().unwrap_or("?").to_string())
        {
            let parsed = serde_json::from_value::<TrackLine>(value)
                .map_err(anyhow::Error::from)
                .and_then(|l| l.validate().map(|()| l));
            match parsed {
                Ok(l) if export.has(l.track()) => {
                    // which of two is the tool's answer is not for us to say
                    let t = l.track();
                    export.fail(&name, "written twice".into());
                    export.drop_track(t);
                }
                Ok(l) if export.errors.contains_key(&name) => drop(l),
                Ok(l) => export.put(l),
                Err(e) => export.fail_track(&name, format!("{e:#}")),
            }
            continue;
        }
        let f: FunctionLine = serde_json::from_value(value).context("function line")?;
        found.push((f.start, f.end));
        let kind = f
            .kind
            .and_then(|k| serde_json::from_value::<FunctionKind>(k).ok());
        let noreturn = f.noreturn.and_then(|n| n.as_bool());
        if kind.is_some() || noreturn.is_some() {
            export.functions.push(FunctionAttr {
                start: f.start,
                kind,
                noreturn,
            });
        }
    }
    export.normalize();
    Ok((found, export))
}

/// `text` without its track lines: the function lines of a list-mode output,
/// as kept for a variant whose export is not kept.
pub fn without_tracks(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let is_track = match serde_json::from_str::<serde_json::Value>(line) {
            Ok(v) => v.get("track").is_some(),
            Err(_) => damaged_track_name(line).is_some(),
        };
        if !is_track && !line.trim().is_empty() {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

impl Export {
    fn drop_track(&mut self, t: Track) {
        match t {
            Track::Callgraph => self.callgraph = None,
            Track::Jumptables => self.jumptables = None,
            Track::Xrefs => self.xrefs = None,
            Track::Disasm => self.disasm = None,
            Track::Unwind => self.unwind = None,
            Track::Varloc => self.varloc = None,
        }
    }
}

// ---- what a binary's export is before it is scored ------------------------

/// Where one (tool, binary, track) stands before a scorer looks at it
/// (RFC 5.3 status table, D6 and D9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// the tool did not declare the track: `not_applicable`, outside the
    /// denominator, whatever it printed
    NotDeclared,
    /// declared and readable: the scorer decides pass or fail
    Delivered,
    /// declared, and the tool failed to deliver (crash, timeout, memory kill,
    /// no export line, a line that cannot be read): `fail`, the tool's own
    ToolFailed(String),
    /// FreshBench's failure (the job's deadline cut the call, the adapter's
    /// output could not be read): `infrastructure_error`
    OurFailure(String),
}

impl Standing {
    /// The status the track's metrics have already, before any score;
    /// `None` when the scorer decides.
    pub fn status(&self) -> Option<MetricStatus> {
        match self {
            Standing::NotDeclared => Some(MetricStatus::NotApplicable),
            Standing::Delivered => None,
            Standing::ToolFailed(_) => Some(MetricStatus::Fail),
            Standing::OurFailure(_) => Some(MetricStatus::InfrastructureError),
        }
    }
}

/// `declared`: the track is in the tool's `tracks` in `ci/tools.json`.
/// `listing_error`: why the list-mode call failed, as the boundary row says
/// it. `export`: what the call exported when it did not fail.
pub fn standing(
    declared: bool,
    listing_error: Option<&str>,
    export: Option<&Export>,
    track: Track,
) -> Standing {
    if !declared {
        return Standing::NotDeclared;
    }
    if let Some(e) = listing_error {
        let why = e.chars().take(200).collect::<String>();
        // the same two cases `reuse::listing_reusable` calls not the tool's
        return if e.contains("job's time budget") || crate::taxonomy::failure_kind(e) == "adapter" {
            Standing::OurFailure(why)
        } else {
            Standing::ToolFailed(why)
        };
    }
    let Some(export) = export else {
        return Standing::ToolFailed("no export".into());
    };
    if let Some(why) = export.errors.get(track.as_str()) {
        return Standing::ToolFailed(format!("malformed {}: {why}", track.as_str()));
    }
    if export.has(track) {
        Standing::Delivered
    } else {
        Standing::ToolFailed(format!("no {} line", track.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = r#"
{"start": "0x401000", "end": "0x401040"}
{"start": "0x401040", "end": null, "kind": "thunk", "noreturn": true}
{"start": "0x401100"}
{"track": "callgraph", "edges": [{"site": "0x401010", "to": "0x401100", "kind": "call"}, {"site": "0x401030", "import": "puts", "kind": "call"}, {"site": "0x401050", "from": "0x401040", "to": "0x401100", "kind": "tail"}, {"site": "0x401010", "to": "0x401100", "kind": "call"}], "indirect_sites": [{"site": "0x401060", "targets": ["0x401100", "0x401000", "0x401100"]}]}
{"track": "jumptables", "tables": [{"jump": "0x401020", "targets": ["0x401034", "0x401030"], "table": "0x402000"}]}
{"track": "xrefs", "refs": [{"from": "0x401012", "to": "0x602000", "kind": "data"}, {"from": "0x401014", "to": "0x402010", "kind": "string"}]}
"#;

    #[test]
    fn a_listing_with_track_lines_reads_functions_and_tracks() {
        let (found, e) = parse_listing(LISTING).unwrap();
        assert_eq!(
            found,
            vec![
                (0x401000, Some(0x401040)),
                (0x401040, None),
                (0x401100, None)
            ]
        );
        assert_eq!(
            e.functions,
            vec![FunctionAttr {
                start: 0x401040,
                kind: Some(FunctionKind::Thunk),
                noreturn: Some(true)
            }]
        );
        let cg = e.callgraph.as_ref().unwrap();
        // the repeated edge is one edge
        assert_eq!(cg.edges.len(), 3);
        assert!(cg
            .edges
            .iter()
            .any(|x| x.import.as_deref() == Some("puts") && x.to.is_none()));
        assert_eq!(cg.indirect_sites[0].targets, vec![0x401000, 0x401100]);
        assert_eq!(
            e.jumptables.as_ref().unwrap().tables[0].targets,
            vec![0x401030, 0x401034]
        );
        assert_eq!(e.xrefs.as_ref().unwrap().refs.len(), 2);
        assert!(e.errors.is_empty() && e.disasm.is_none());
    }

    /// What the harness stores and a later sweep reads back.
    #[test]
    fn the_export_round_trips_and_is_the_same_bytes_in_any_order() {
        let (_, e) = parse_listing(LISTING).unwrap();
        let text = serde_json::to_string(&e).unwrap();
        let back: Export = serde_json::from_str(&text).unwrap();
        assert_eq!(back, e);
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
        // addresses are hex strings, never numbers
        assert!(text.contains(r#""site":"0x401010""#), "{text}");
        // the same lines in another order
        let mut ls: Vec<&str> = LISTING.trim().lines().collect();
        ls.reverse();
        let (_, e2) = parse_listing(&ls.join("\n")).unwrap();
        assert_eq!(serde_json::to_string(&e2).unwrap(), text);
    }

    /// A tool that prints today's output exports nothing.
    #[test]
    fn a_plain_function_list_is_an_empty_export_and_the_same_functions() {
        let (found, e) = parse_listing(
            "{\"start\":\"0x10\",\"end\":\"0x20\"}\n\n{\"start\":\"30\",\"end\":null}\n",
        )
        .unwrap();
        assert_eq!(found, vec![(0x10, Some(0x20)), (0x30, None)]);
        assert!(e.is_empty());
        // and a stored empty export is nothing on the wire
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"schema":1}"#);
    }

    #[test]
    fn a_damaged_function_line_is_an_error_as_it_always_was() {
        assert!(parse_listing("{\"start\":\"0x10\"}\n{not json\n").is_err());
        assert!(parse_listing("{\"end\":\"0x10\"}\n").is_err());
        assert!(parse_listing("{\"start\":\"0xzz\"}\n").is_err());
        // an unknown kind is not a damaged line
        let (found, e) = parse_listing("{\"start\":\"0x10\",\"kind\":\"wrapper\"}\n").unwrap();
        assert_eq!(found, vec![(0x10, None)]);
        assert_eq!(e.functions[0].kind, Some(FunctionKind::Other));
    }

    /// A track line that cannot be used costs that track, not the functions.
    #[test]
    fn a_damaged_track_line_is_that_tracks_error_only() {
        let text = [
            r#"{"start":"0x10","end":"0x20"}"#,
            // neither `to` nor `import`
            r#"{"track":"callgraph","edges":[{"site":"0x10"}]}"#,
            // both
            r#"{"track":"xrefs","refs":[{"from":"0x1","to":"0x2","kind":"sideways"}]}"#,
            r#"{"track":"jumptables","tables":[{"jump":"0x10","targets":[]}]}"#,
            r#"{"track":"disasm","instructions":["0x10"],"data_ranges":[{"start":"0x20","end":"0x20"}]}"#,
            r#"{"track":"telepathy","x":1}"#,
        ]
        .join("\n");
        let (found, e) = parse_listing(&text).unwrap();
        assert_eq!(found, vec![(0x10, Some(0x20))]);
        for t in ["callgraph", "xrefs", "jumptables", "disasm", "telepathy"] {
            assert!(e.errors.contains_key(t), "{t}: {:?}", e.errors);
        }
        assert!(e.callgraph.is_none() && e.xrefs.is_none() && e.jumptables.is_none());
        assert!(e.errors["callgraph"].contains("exactly one"));
        let both = r#"{"track":"callgraph","edges":[{"site":"0x1","to":"0x2","import":"f"}]}"#;
        assert!(parse_listing(both).unwrap().1.callgraph.is_none());
        let no_caller = r#"{"track":"callgraph","edges":[{"to":"0x2"}]}"#;
        assert!(parse_listing(no_caller).unwrap().1.errors["callgraph"].contains("caller"));
    }

    /// The three ways a bad extra used to cost more than itself.
    #[test]
    fn a_bad_extra_costs_only_itself() {
        // a wrong-typed kind or noreturn is not a damaged function line
        let (found, e) = parse_listing(
            "{\"start\":\"0x10\",\"end\":\"0x20\",\"kind\":7,\"noreturn\":\"yes\"}\n\
             {\"start\":\"0x30\",\"kind\":\"thunk\",\"noreturn\":3}\n",
        )
        .unwrap();
        assert_eq!(found, vec![(0x10, Some(0x20)), (0x30, None)]);
        assert_eq!(
            e.functions,
            vec![FunctionAttr {
                start: 0x30,
                kind: Some(FunctionKind::Thunk),
                noreturn: None
            }]
        );
        // a track line that is not JSON is that track's error, the rest reads
        let (found, e) = parse_listing(
            "{\"start\":\"0x10\"}\n{\"track\": \"xrefs\", \"refs\": [{\"from\": \n{\"track\":\"callgraph\",\"edges\":[{\"site\":\"0x1\",\"to\":\"0x2\"}]}\n",
        )
        .unwrap();
        assert_eq!(found, vec![(0x10, None)]);
        assert!(e.errors["xrefs"].starts_with("not JSON"), "{:?}", e.errors);
        assert!(e.callgraph.is_some() && e.xrefs.is_none());
        // ... but a function line that is not JSON is still the listing's error
        assert!(parse_listing("{\"start\": \"0x10\"\n").is_err());
        // a good track line followed by a bad one of the same track keeps the error only
        let good = r#"{"track":"xrefs","refs":[{"from":"0x1","to":"0x2","kind":"data"}]}"#;
        for bad in [
            r#"{"track":"xrefs","refs":[{"from":"zz"}]}"#,
            r#"{"track": "xrefs", "refs": [ "#,
        ] {
            let (_, e) = parse_listing(&format!("{good}\n{bad}\n")).unwrap();
            assert!(e.xrefs.is_none(), "{bad}");
            assert!(e.errors.contains_key("xrefs"), "{bad}");
        }
        // the function lines of a listing without its track lines
        let both = format!("{{\"start\":\"0x10\"}}\n{good}\n{{\"track\": \"x\n");
        assert_eq!(without_tracks(&both), "{\"start\":\"0x10\"}\n");
    }

    #[test]
    fn a_track_written_twice_is_not_read_at_all() {
        let line = r#"{"track":"xrefs","refs":[{"from":"0x1","to":"0x2","kind":"data"}]}"#;
        let (_, e) = parse_listing(&format!("{line}\n{line}\n")).unwrap();
        assert!(e.xrefs.is_none());
        assert_eq!(e.errors["xrefs"], "written twice");
    }

    #[test]
    fn the_standing_of_a_track_before_any_score() {
        let (_, good) = parse_listing(LISTING).unwrap();
        let (_, bad) = parse_listing(r#"{"track":"xrefs","refs":[{"from":"zz"}]}"#).unwrap();
        let cg = Track::Callgraph;
        // not declared: not applicable whatever the tool printed or how it ended
        for (err, ex) in [
            (None, Some(&good)),
            (None, None),
            (Some("adapter failed: timeout after 300s"), None),
        ] {
            let s = standing(false, err, ex, cg);
            assert_eq!(s, Standing::NotDeclared);
            assert_eq!(s.status(), Some(MetricStatus::NotApplicable));
        }
        // declared and delivered: the scorer decides
        assert_eq!(standing(true, None, Some(&good), cg).status(), None);
        // declared, and not delivered: the tool's failure
        for (err, ex) in [
            (Some("adapter failed: timeout after 1800s"), None),
            (
                Some("adapter failed: revng project init failed: exit status -9"),
                None,
            ),
            (Some("adapter failed: Segmentation fault"), None),
            (Some("no function at address"), None),
            (None, Some(&Export::default())),
            (None, None),
        ] {
            let s = standing(true, err, ex, cg);
            assert!(matches!(s, Standing::ToolFailed(_)), "{err:?} {s:?}");
            assert_eq!(s.status(), Some(MetricStatus::Fail));
        }
        // the track it wrote is the one that counts
        assert!(matches!(
            standing(true, None, Some(&good), Track::Disasm),
            Standing::ToolFailed(_)
        ));
        let s = standing(true, None, Some(&bad), Track::Xrefs);
        assert!(
            matches!(&s, Standing::ToolFailed(w) if w.starts_with("malformed xrefs")),
            "{s:?}"
        );
        // FreshBench's: the job's deadline, an adapter result nobody could read
        for err in [
            "timeout after 17400s: the job's time budget is spent",
            "adapter wrote no output",
            "fission_cli output is not JSON",
        ] {
            let s = standing(true, Some(err), None, cg);
            assert!(matches!(s, Standing::OurFailure(_)), "{err}");
            assert_eq!(s.status(), Some(MetricStatus::InfrastructureError));
        }
        // the binary's own time budget is the tool's limit, not the job's
        assert!(matches!(
            standing(
                true,
                Some("timeout after 1800s: the binary's time budget is spent"),
                None,
                cg
            ),
            Standing::ToolFailed(_)
        ));
    }

    #[test]
    fn track_and_language_names_are_the_registry_spellings() {
        for t in Track::ALL {
            let s = serde_json::to_string(&t).unwrap();
            assert_eq!(s, format!("\"{}\"", t.as_str()));
            assert_eq!(serde_json::from_str::<Track>(&s).unwrap(), t);
        }
        assert!(serde_json::from_str::<Track>("\"call_graph\"").is_err());
        for (l, name) in [
            (Language::C, "c"),
            (Language::Cpp, "cpp"),
            (Language::Rust, "rust"),
            (Language::Go, "go"),
        ] {
            assert_eq!(serde_json::to_string(&l).unwrap(), format!("\"{name}\""));
        }
        assert_eq!(default_languages(), vec![Language::C]);
    }
}
