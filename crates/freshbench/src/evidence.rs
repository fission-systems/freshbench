//! What a decompiler says about its own output, as data: which binary
//! instructions each output line came from (`line_mappings`), the variables it
//! recovered with their ABI argument position, stack slot, size and the
//! instructions they occur at, and the return type. Required from every tool
//! (DecBench's native line-mapping contract, Noelo-Lab/decbench#129).
//!
//! FreshBench does not read types or variables out of the C text: a type is
//! scored only through this evidence, matched to DWARF by argument position
//! and stack slot. Every address is checked before it counts: it must be the
//! start of an instruction inside the function (`validate`), in any of its
//! address ranges: a function split into a hot and a cold part is indexed in
//! both (`dwarf::ranges`, FreshBench M2-D18). An output with no line that maps
//! to such an instruction is not scored at all.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LineMap {
    /// 1-based line of the output text
    pub line: u32,
    /// ELF virtual addresses of the instructions the line came from
    pub addresses: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Variable {
    pub name: String,
    /// the type as the tool prints it (`unsigned int`, `char *`, `undefined4`)
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// position in the ABI argument list (0-based); None for a local
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg_index: Option<u32>,
    /// stack slot, in the tool's own frame convention (calibrated when matched)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_offset: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    #[serde(default)]
    pub line_mappings: Vec<LineMap>,
    #[serde(default)]
    pub variables: Vec<Variable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<String>,
}

fn addr(v: &serde_json::Value) -> Option<u64> {
    match v {
        serde_json::Value::Number(n) => n.as_u64(),
        serde_json::Value::String(s) => {
            let t = s.trim();
            match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                Some(h) => u64::from_str_radix(h, 16).ok(),
                None => t.parse().ok(),
            }
        }
        _ => None,
    }
}

fn addrs(v: Option<&serde_json::Value>) -> Vec<u64> {
    v.and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(addr).collect())
        .unwrap_or_default()
}

impl Evidence {
    /// Read the evidence fields of one tool record, whatever spelling the tool
    /// uses (`line_number`/`line`, `type`/`type_name`, numbers or `0x` strings).
    /// None when the record carries none of them.
    pub fn from_json(rec: &serde_json::Value) -> Option<Evidence> {
        let lm = rec.get("line_mappings").and_then(|v| v.as_array());
        let vars = rec.get("variables").and_then(|v| v.as_array());
        let ret = rec
            .get("return_type")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        if lm.is_none() && vars.is_none() && ret.is_none() {
            return None;
        }
        let line_mappings = lm
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let line = u32::try_from(
                    m.get("line_number")
                        .or_else(|| m.get("line"))
                        .and_then(|l| l.as_u64())?,
                )
                .ok()?;
                Some(LineMap {
                    line,
                    addresses: addrs(m.get("addresses")),
                })
            })
            .collect();
        let variables = vars
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let s = |k: &str| v.get(k).and_then(|x| x.as_str());
                Some(Variable {
                    name: s("name").unwrap_or_default().to_string(),
                    type_name: s("type").or_else(|| s("type_name"))?.to_string(),
                    kind: s("kind").map(str::to_string),
                    arg_index: v
                        .get("arg_index")
                        .and_then(|x| x.as_u64())
                        .map(|x| x as u32),
                    stack_offset: v.get("stack_offset").and_then(|x| x.as_i64()),
                    size: v.get("size").and_then(|x| x.as_u64()).map(|x| x as u32),
                    addresses: addrs(v.get("addresses")),
                })
            })
            .collect();
        Some(Evidence {
            line_mappings,
            variables,
            return_type: ret,
        })
    }
}

/// Instruction set state of a stretch of code, from ELF mapping symbols
/// (ARM ELF ABI: `$a` A32, `$t` T32, `$x` A64, `$d` data in a code section).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    A32,
    T32,
    A64,
    Data,
}

/// The state of a mapping symbol's name (`$t`, `$d.12`, ...), None for any
/// other symbol.
pub fn mapping_region(name: &str) -> Option<Region> {
    let base = name.split('.').next()?;
    match base {
        "$a" => Some(Region::A32),
        "$t" => Some(Region::T32),
        "$x" => Some(Region::A64),
        "$d" => Some(Region::Data),
        _ => None,
    }
}

/// Instruction starts of a function in a binary: which addresses may count.
pub struct Starts {
    /// the indexed ranges, sorted and disjoint: `[low, high)` of a contiguous
    /// function, every part of a split one
    parts: Vec<(u64, u64)>,
    /// every instruction start in `parts`, sorted
    starts: Vec<u64>,
}

impl Starts {
    /// `code` holds the function's bytes, `code[0]` at `low`, all in the
    /// architecture's default state (ARMv7: Thumb-2, AArch64: A64). Use
    /// [`Starts::with_regions`] when mapping symbols are known.
    pub fn new(arch: &str, low: u64, high: u64, code: &[u8]) -> Starts {
        let state = match arch {
            "armv7" => Some(Region::T32),
            "aarch64" => Some(Region::A64),
            _ => None,
        };
        Starts::with_regions(
            arch,
            low,
            high,
            code,
            &state.map(|r| (low, r)).into_iter().collect::<Vec<_>>(),
        )
    }

    /// Like [`Starts::new`], with the code state at each address: `regions`
    /// holds (address, state) changes sorted by address; the last change at or
    /// before an address gives its state. x86 ignores them.
    ///
    /// x86 is decoded linearly; a byte that does not decode is not a start.
    /// T32 is walked halfword by halfword: a first halfword whose top five bits
    /// are 0b11101, 0b11110 or 0b11111 begins a 32-bit instruction, anything
    /// else is a 16-bit one, so the second halfword of a 32-bit instruction is
    /// never a start. A32 and A64 instructions are 4 bytes, 4-aligned. A data
    /// region (`$d`: literal pools, jump tables) has no starts.
    pub fn with_regions(
        arch: &str,
        low: u64,
        high: u64,
        code: &[u8],
        regions: &[(u64, Region)],
    ) -> Starts {
        let mut starts = Vec::new();
        match arch {
            "x86_64" | "i686" => {
                use iced_x86::{Decoder, DecoderOptions};
                let bits = if arch == "x86_64" { 64 } else { 32 };
                let mut d = Decoder::with_ip(bits, code, low, DecoderOptions::NONE);
                while d.can_decode() {
                    let i = d.decode();
                    if i.is_invalid() {
                        // the decoder may swallow what follows an invalid
                        // byte; resume at the next byte instead
                        let next = (i.ip() - low) as usize + 1;
                        if d.set_position(next).is_err() {
                            break;
                        }
                        d.set_ip(i.ip() + 1);
                    } else {
                        starts.push(i.ip());
                    }
                }
            }
            _ => {
                // `regions` is sorted: one binary search finds the last change
                // at or before pc (its state) and the next change after it,
                // instead of two scans of the whole list per step.
                let lookup = |a: u64| {
                    let i = regions.partition_point(|(r, _)| *r <= a);
                    let state = i.checked_sub(1).map(|prev| regions[prev].1);
                    let end = regions.get(i).map_or(high, |(r, _)| (*r).min(high));
                    (state, end)
                };
                let half = |a: u64| -> Option<u16> {
                    let o = usize::try_from(a.checked_sub(low)?).ok()?;
                    Some(u16::from_le_bytes([*code.get(o)?, *code.get(o + 1)?]))
                };
                let mut pc = low;
                while pc < high {
                    let (state, end) = lookup(pc);
                    match state {
                        None | Some(Region::Data) => pc = end,
                        Some(Region::A32 | Region::A64) => {
                            pc = pc.next_multiple_of(4);
                            while pc + 4 <= end {
                                starts.push(pc);
                                pc += 4;
                            }
                            pc = pc.max(end);
                        }
                        Some(Region::T32) => {
                            pc = pc.next_multiple_of(2);
                            while pc + 2 <= end {
                                let Some(h) = half(pc) else {
                                    pc = end;
                                    break;
                                };
                                let len = if h >> 11 >= 0b11101 { 4 } else { 2 };
                                if pc + len > end {
                                    break;
                                }
                                starts.push(pc);
                                pc += len;
                            }
                            pc = pc.max(end);
                        }
                    }
                }
            }
        }
        starts.sort_unstable();
        starts.dedup();
        Starts {
            parts: vec![(low, high)],
            starts,
        }
    }

    /// One index of several ranges, each decoded on its own: a split
    /// function's parts. Adjacent ranges are joined.
    ///
    /// Precondition: the ranges do not overlap (`dwarf::ranges` merges them
    /// first). Two decodings of one byte can disagree on x86, and a union of
    /// both would hold starts neither decoding of the merged range has.
    pub fn union(all: Vec<Starts>) -> Starts {
        let mut parts = Vec::new();
        let mut starts = Vec::new();
        for s in all {
            parts.extend(s.parts);
            starts.extend(s.starts);
        }
        parts.retain(|(a, b)| a < b);
        parts.sort_unstable();
        debug_assert!(
            parts.windows(2).all(|w| w[0].1 <= w[1].0),
            "Starts::union of overlapping ranges: {parts:?}"
        );
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(parts.len());
        for (a, b) in parts {
            match merged.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        starts.sort_unstable();
        starts.dedup();
        Starts {
            parts: merged,
            starts,
        }
    }

    /// Rehydrate an independently pinned index without decoding. Its exact
    /// bytes are authenticated by the truth artifact, not by these structural
    /// checks. Do not use for untrusted adapter evidence.
    pub(crate) fn from_index(parts: Vec<(u64, u64)>, starts: Vec<u64>) -> Option<Self> {
        if parts.iter().any(|&(lo, hi)| lo >= hi)
            || parts.windows(2).any(|w| w[0].1 >= w[1].0)
            || starts.windows(2).any(|w| w[0] >= w[1])
        {
            return None;
        }
        let mut part = 0;
        for &address in &starts {
            while parts.get(part).is_some_and(|&(_, hi)| hi <= address) {
                part += 1;
            }
            if !parts
                .get(part)
                .is_some_and(|&(lo, hi)| lo <= address && address < hi)
            {
                return None;
            }
        }
        Some(Self { parts, starts })
    }

    pub fn contains(&self, a: u64) -> bool {
        self.parts.iter().any(|&(lo, hi)| a >= lo && a < hi)
            && self.starts.binary_search(&a).is_ok()
    }

    /// The indexed ranges, sorted and disjoint.
    pub fn parts(&self) -> &[(u64, u64)] {
        &self.parts
    }

    /// Every instruction start, ascending.
    pub fn addresses(&self) -> &[u64] {
        &self.starts
    }
}

/// The instruction starts of a function of an unstripped binary entered at
/// `entry`. `parts` is every address range of the function
/// (`dwarf::ranges`: `[low_pc, high_pc)`, or each part of a function split into
/// a hot and a cold part); None: from the entry to the end of its section.
/// Each part is decoded on its own, from its first byte, and cut at the end of
/// the section that holds its start; a part whose start is in no section with
/// bytes is not indexed. None when `entry` is in no section with bytes. On ARM
/// the code state comes from the binary's mapping symbols; without any, from
/// the function symbol's Thumb bit at the entry (ARMv7) or A64, for every part.
pub fn starts_in(
    data: &[u8],
    arch: &str,
    entry: u64,
    parts: Option<&[(u64, u64)]>,
) -> Option<Starts> {
    InstructionFile::new(data).ok()?.starts(arch, entry, parts)
}

/// A binary parsed once for every target. ARM mapping symbols are indexed
/// lazily, preserving their original order for equal addresses.
pub(crate) struct InstructionFile<'data> {
    file: object::File<'data>,
    arm: std::cell::OnceCell<ArmSymbols>,
}

#[derive(Default)]
struct ArmSymbols {
    regions: std::collections::HashMap<object::SectionIndex, Vec<(u64, Region)>>,
    addresses: std::collections::HashSet<u64>,
    text: std::collections::HashSet<u64>,
}

impl<'data> InstructionFile<'data> {
    pub(crate) fn new(data: &'data [u8]) -> Result<Self, object::Error> {
        Ok(Self {
            file: object::File::parse(data)?,
            arm: std::cell::OnceCell::new(),
        })
    }

    pub(crate) fn file(&self) -> &object::File<'data> {
        &self.file
    }

    fn arm_symbols(&self) -> &ArmSymbols {
        use object::{Object, ObjectSymbol};
        self.arm.get_or_init(|| {
            let mut index = ArmSymbols::default();
            for symbol in self.file.symbols() {
                index.addresses.insert(symbol.address());
                if symbol.kind() == object::SymbolKind::Text {
                    index.text.insert(symbol.address());
                }
                if let (Some(section), Some(region)) = (
                    symbol.section_index(),
                    symbol.name().ok().and_then(mapping_region),
                ) {
                    index
                        .regions
                        .entry(section)
                        .or_default()
                        .push((symbol.address(), region));
                }
            }
            for regions in index.regions.values_mut() {
                regions.sort_by_key(|(a, _)| *a);
                regions.dedup_by_key(|(a, _)| *a);
            }
            index
        })
    }

    pub(crate) fn starts(
        &self,
        arch: &str,
        entry: u64,
        parts: Option<&[(u64, u64)]>,
    ) -> Option<Starts> {
        use object::{Object, ObjectSection};
        let f = &self.file;
        let section_of = |a: u64| {
            f.sections().find(|s| {
                s.file_range().is_some() && s.address() <= a && a < s.address() + s.size()
            })
        };
        let home = section_of(entry)?;
        // the entry's own bytes are unreadable: no index, as for no section
        home.data().ok()?;
        let whole = [(entry, home.address() + home.size())];
        let parts = parts.unwrap_or(&whole);
        let arm = matches!(arch, "armv7" | "aarch64");
        // no mapping symbols: one state for the whole function, from its entry
        let fallback = || {
            if arch == "aarch64" {
                Region::A64
            } else {
                // the function symbol says Thumb (odd value) or ARM
                let symbols = self.arm_symbols();
                let thumb = symbols.addresses.contains(&(entry | 1));
                let a32 = symbols.text.contains(&entry);
                if a32 && !thumb {
                    Region::A32
                } else {
                    Region::T32
                }
            }
        };
        let mut all = Vec::new();
        for &(low, high) in parts {
            let Some(s) = section_of(low) else { continue };
            let end = s.address() + s.size();
            let high = high.min(end).max(low);
            let Ok(bytes) = s.data() else { continue };
            let a = (low - s.address()) as usize;
            let b = ((high - s.address()) as usize).min(bytes.len());
            let code = &bytes[a.min(b)..b];
            if !arm {
                all.push(Starts::new(arch, low, high, code));
                continue;
            }
            let regions = self.arm_symbols().regions.get(&s.index());
            match regions {
                Some(regions) => all.push(Starts::with_regions(arch, low, high, code, regions)),
                None => all.push(Starts::with_regions(
                    arch,
                    low,
                    high,
                    code,
                    &[(low, fallback())],
                )),
            }
        }
        Some(Starts::union(all))
    }
}

/// What survived validation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Checked {
    /// output lines with at least one valid instruction address
    pub mapped_lines: u32,
    /// non-blank lines of the output (the mapping coverage's denominator)
    #[serde(default)]
    pub code_lines: u32,
    pub valid_addresses: u32,
    pub dropped_addresses: u32,
    /// Distinct instruction addresses covered by valid output-line mappings.
    #[serde(default)]
    pub mapped_instructions: u32,
    /// Number of line records outside the output or on blank lines.
    #[serde(default)]
    pub invalid_lines: u32,
}

/// Validate output line numbers and instruction starts, merging repeated
/// records for the same line. Address counts describe input occurrences;
/// mapped_lines and mapped_instructions count distinct surviving items.
pub fn validate(ev: &mut Evidence, starts: &Starts, output: &str) -> Checked {
    use std::collections::{BTreeMap, BTreeSet};

    let lines: Vec<bool> = output.lines().map(|l| !l.trim().is_empty()).collect();
    let mut c = Checked {
        code_lines: lines.iter().filter(|&&line| line).count() as u32,
        ..Default::default()
    };
    let keep = |v: &mut Vec<u64>, c: &mut Checked| {
        let before = v.len();
        v.retain(|a| starts.contains(*a));
        c.valid_addresses += v.len() as u32;
        c.dropped_addresses += (before - v.len()) as u32;
        v.sort_unstable();
        v.dedup();
    };
    let mut by_line = BTreeMap::<u32, BTreeSet<u64>>::new();
    for mut m in std::mem::take(&mut ev.line_mappings) {
        if m.line == 0 || !lines.get(m.line as usize - 1).copied().unwrap_or(false) {
            c.invalid_lines += 1;
            c.dropped_addresses += m.addresses.len() as u32;
            continue;
        }
        keep(&mut m.addresses, &mut c);
        if !m.addresses.is_empty() {
            by_line.entry(m.line).or_default().extend(m.addresses);
        }
    }
    let mut instructions = BTreeSet::new();
    ev.line_mappings = by_line
        .into_iter()
        .map(|(line, addresses)| {
            instructions.extend(addresses.iter().copied());
            LineMap {
                line,
                addresses: addresses.into_iter().collect(),
            }
        })
        .collect();
    c.mapped_lines = ev.line_mappings.len() as u32;
    c.mapped_instructions = instructions.len() as u32;
    for v in &mut ev.variables {
        keep(&mut v.addresses, &mut c);
    }
    c
}

/// Test helper: an x86-64 ELF executable whose `.text` holds `code` at `addr`.
#[cfg(test)]
pub fn test_elf(addr: u64, code: &[u8]) -> Vec<u8> {
    use object::write::{Object, Symbol, SymbolSection};
    use object::{
        Architecture, BinaryFormat, Endianness, SectionKind, SymbolFlags, SymbolKind, SymbolScope,
    };
    let mut o = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
    let text = o.section_id(object::write::StandardSection::Text);
    // pad so the code lands at `addr` inside the section
    let mut bytes = vec![0x90u8; addr as usize];
    bytes.extend_from_slice(code);
    o.set_section_data(text, bytes, 1);
    o.add_symbol(Symbol {
        name: b"f".to_vec(),
        value: addr,
        size: code.len() as u64,
        kind: SymbolKind::Text,
        scope: SymbolScope::Linkage,
        weak: false,
        section: SymbolSection::Section(text),
        flags: SymbolFlags::None,
    });
    let _ = SectionKind::Text;
    o.write().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_spelling() {
        let rec = serde_json::json!({
            "address": "0x10", "code": "int f(void){}",
            "line_mappings": [{"line_number": 3, "addresses": [4222405, "0x406dc6"]}, {"line": 4, "addresses": []}],
            "variables": [{"name": "param_1", "type": "uint", "arg_index": 0, "kind": "arg"},
                          {"name": "local_10", "type_name": "char *", "stack_offset": -16, "size": 8, "addresses": ["0x406dc5"]},
                          {"name": "no_type"}],
            "return_type": "int"
        });
        let e = Evidence::from_json(&rec).unwrap();
        assert_eq!(e.line_mappings[0].addresses, [4222405, 0x406dc6]);
        assert_eq!(e.line_mappings[1].line, 4);
        assert_eq!(e.variables.len(), 2);
        assert_eq!(e.variables[0].arg_index, Some(0));
        assert_eq!(e.variables[1].stack_offset, Some(-16));
        assert_eq!(e.return_type.as_deref(), Some("int"));
        assert!(Evidence::from_json(&serde_json::json!({"code": "x"})).is_none());
    }

    #[test]
    fn invalid_and_duplicate_lines_cannot_inflate_coverage() {
        let s = Starts::new("x86_64", 0x1000, 0x1002, &[0x90, 0xc3]);
        let mut e = Evidence {
            line_mappings: [
                (0, 0x1000),
                (1, 0x1000),
                (1, 0x1000),
                (1, 0x1001),
                (2, 0x1001),
                (4, 0x1000),
            ]
            .into_iter()
            .map(|(line, address)| LineMap {
                line,
                addresses: vec![address],
            })
            .collect(),
            ..Default::default()
        };
        let c = validate(&mut e, &s, "return 1;\n\n}");
        assert_eq!(
            (c.mapped_lines, c.code_lines, c.mapped_instructions),
            (1, 2, 2)
        );
        assert_eq!(c.invalid_lines, 3);
        assert_eq!(e.line_mappings[0].addresses, [0x1000, 0x1001]);
    }

    #[test]
    fn only_instruction_starts_in_the_function_count() {
        // push rbp; mov rbp, rsp; mov eax, 1; pop rbp; ret
        let code = [0x55, 0x48, 0x89, 0xe5, 0xb8, 0x01, 0, 0, 0, 0x5d, 0xc3];
        let s = Starts::new("x86_64", 0x1000, 0x1000 + code.len() as u64, &code);
        assert!(
            s.contains(0x1000) && s.contains(0x1001) && s.contains(0x1004) && s.contains(0x100a)
        );
        // inside an instruction, before and after the function
        assert!(
            !s.contains(0x1002) && !s.contains(0x1005) && !s.contains(0xfff) && !s.contains(0x100b)
        );
        let mut e = Evidence {
            line_mappings: vec![
                LineMap {
                    line: 1,
                    addresses: vec![0x1004, 0x1005],
                },
                LineMap {
                    line: 2,
                    addresses: vec![0x2000],
                },
            ],
            variables: vec![Variable {
                addresses: vec![0x1001, 0x1003],
                ..Default::default()
            }],
            return_type: None,
        };
        let c = validate(&mut e, &s, "return 1;\nreturn 2;");
        assert_eq!(
            (c.mapped_lines, c.valid_addresses, c.dropped_addresses),
            (1, 2, 3)
        );
        assert_eq!(e.line_mappings[0].addresses, [0x1004]);
        // A64: 4-byte instructions
        let a64 = Starts::new("aarch64", 0x400, 0x410, &[0; 16]);
        assert!(a64.contains(0x404) && !a64.contains(0x406));
        // Thumb-2: decoded, not just aligned (movs; bl is 32-bit; bx lr)
        let t2 = Starts::new(
            "armv7",
            0x400,
            0x408,
            &[0x01, 0x20, 0x00, 0xf0, 0x00, 0xf8, 0x70, 0x47],
        );
        assert!(t2.contains(0x400) && t2.contains(0x402) && t2.contains(0x406));
        assert!(!t2.contains(0x404) && !t2.contains(0x407));
        // from a binary: the section holding the function
        let elf = test_elf(0x10, &code);
        let s = starts_in(&elf, "x86_64", 0x10, None).unwrap();
        assert!(s.contains(0x10) && s.contains(0x14) && !s.contains(0x12));
    }

    /// An ARM ELF with mapping symbols: `$t` code, a `$d` literal pool, `$a`.
    fn arm_elf(arch: object::Architecture, code: &[u8], maps: &[(&str, u64)]) -> Vec<u8> {
        use object::write::{Object, Symbol, SymbolSection};
        use object::{BinaryFormat, Endianness, SymbolFlags, SymbolKind, SymbolScope};
        let mut o = Object::new(BinaryFormat::Elf, arch, Endianness::Little);
        let text = o.section_id(object::write::StandardSection::Text);
        o.set_section_data(text, code.to_vec(), 4);
        for (name, value) in maps {
            o.add_symbol(Symbol {
                name: name.as_bytes().to_vec(),
                value: *value,
                size: 0,
                kind: SymbolKind::Label,
                scope: SymbolScope::Compilation,
                weak: false,
                section: SymbolSection::Section(text),
                flags: SymbolFlags::None,
            });
        }
        o.write().unwrap()
    }

    /// Thumb-2 and A64 starts come from decoding under the mapping symbols:
    /// the second halfword of a 32-bit Thumb instruction and every byte of a
    /// literal pool are not instruction starts, although they are aligned.
    #[test]
    fn arm_starts_follow_mapping_symbols() {
        // $t: movs r0,#1 (16) ; bl (32) ; bx lr (16) | $d: literal | $a: nop (A32)
        let code = [
            0x01, 0x20, 0x00, 0xf0, 0x00, 0xf8, 0x70, 0x47, 0x78, 0x56, 0x34, 0x12, 0x00, 0xf0,
            0x20, 0xe3,
        ];
        let elf = arm_elf(
            object::Architecture::Arm,
            &code,
            &[("$t", 0), ("$d", 8), ("$a.1", 12)],
        );
        let s = starts_in(&elf, "armv7", 0, Some(&[(0, 16)])).unwrap();
        for a in [0, 2, 6, 12] {
            assert!(s.contains(a), "{a:#x} is a start");
        }
        for a in [4, 8, 10, 14] {
            assert!(!s.contains(a), "{a:#x} is not a start");
        }
        let reader = InstructionFile::new(&elf).unwrap();
        for (entry, parts) in [(0, &[(0, 16)][..]), (12, &[(12, 16)][..])] {
            let shared = reader.starts("armv7", entry, Some(parts)).unwrap();
            let standalone = starts_in(&elf, "armv7", entry, Some(parts)).unwrap();
            assert_eq!(shared.parts(), standalone.parts());
            assert_eq!(shared.addresses(), standalone.addresses());
        }
        // A64 with a literal pool after two instructions
        let mut a64 = [0x1f, 0x20, 0x03, 0xd5].repeat(2);
        a64.extend_from_slice(&[0; 8]);
        let elf = arm_elf(object::Architecture::Aarch64, &a64, &[("$x", 0), ("$d", 8)]);
        let s = starts_in(&elf, "aarch64", 0, Some(&[(0, 16)])).unwrap();
        assert!(s.contains(0) && s.contains(4) && !s.contains(8) && !s.contains(12));
        assert_eq!(mapping_region("$d.42"), Some(Region::Data));
        assert_eq!(mapping_region("$tx"), None);
    }

    /// The binary search in `Starts::with_regions` finds the same state and
    /// next change as a linear scan of the sorted list, including duplicate
    /// addresses (the last one wins), changes before `low`, at `high` and past
    /// it, and an empty list.
    #[test]
    fn region_lookup_matches_a_linear_scan() {
        fn linear(low: u64, high: u64, code: &[u8], regions: &[(u64, Region)]) -> Vec<u64> {
            let state_at = |a: u64| {
                regions
                    .iter()
                    .take_while(|(r, _)| *r <= a)
                    .last()
                    .map(|(_, s)| *s)
            };
            let next_change = |a: u64| {
                regions
                    .iter()
                    .map(|(r, _)| *r)
                    .find(|r| *r > a)
                    .unwrap_or(high)
                    .min(high)
            };
            let half = |a: u64| -> Option<u16> {
                let o = usize::try_from(a.checked_sub(low)?).ok()?;
                Some(u16::from_le_bytes([*code.get(o)?, *code.get(o + 1)?]))
            };
            let mut starts = Vec::new();
            let mut pc = low;
            while pc < high {
                let end = next_change(pc);
                match state_at(pc) {
                    None | Some(Region::Data) => pc = end,
                    Some(Region::A32 | Region::A64) => {
                        pc = pc.next_multiple_of(4);
                        while pc + 4 <= end {
                            starts.push(pc);
                            pc += 4;
                        }
                        pc = pc.max(end);
                    }
                    Some(Region::T32) => {
                        pc = pc.next_multiple_of(2);
                        while pc + 2 <= end {
                            let Some(h) = half(pc) else {
                                pc = end;
                                break;
                            };
                            let len = if h >> 11 >= 0b11101 { 4 } else { 2 };
                            if pc + len > end {
                                break;
                            }
                            starts.push(pc);
                            pc += len;
                        }
                        pc = pc.max(end);
                    }
                }
            }
            starts.sort_unstable();
            starts.dedup();
            starts
        }
        // deterministic pseudo-random inputs (64-bit LCG)
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |m: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % m
        };
        let states = [Region::A32, Region::T32, Region::A64, Region::Data];
        for case in 0..2_000 {
            let low = 0x1000 + next(8);
            let high = low + next(96);
            let code: Vec<u8> = (0..(high - low)).map(|_| next(256) as u8).collect();
            let mut regions: Vec<(u64, Region)> = (0..next(12))
                .map(|_| (low - 4 + next(high - low + 12), states[next(4) as usize]))
                .collect();
            if case % 5 == 0 {
                // a duplicate address: the later entry decides the state
                if let Some(&(a, _)) = regions.first() {
                    regions.push((a, states[next(4) as usize]));
                }
            }
            regions.sort_by_key(|(a, _)| *a);
            let got = Starts::with_regions("armv7", low, high, &code, &regions);
            assert_eq!(
                got.addresses(),
                linear(low, high, &code, &regions).as_slice(),
                "case {case}: low {low:#x} high {high:#x} regions {regions:?}"
            );
        }
    }

    /// M2-D18: a function split into a hot and a cold part (`split` of
    /// `tests/fixtures/clones`: hot `[0x401150, 0x401167)` holds the entry,
    /// cold `[0x401009, 0x401036)` lies below it) is indexed in both parts,
    /// each decoded from its own first byte. The functions between and around
    /// them, and the padding after the cold part, are not in the index.
    #[test]
    fn a_split_function_is_indexed_in_every_part() {
        let data = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/clones/clones-x86_64.elf"
        ))
        .unwrap();
        let parts = [(0x401009, 0x401036), (0x401150, 0x401167)];
        let s = starts_in(&data, "x86_64", 0x401150, Some(&parts)).unwrap();
        assert_eq!(s.parts(), parts);
        for a in [0x401150, 0x401158, 0x401166, 0x401009, 0x40100e, 0x401031] {
            assert!(s.contains(a), "{a:#x} is a start");
        }
        // rare (before), the cold part's padding, main and both (after it),
        // the middle of a cold instruction, the end of the hot part
        for a in [0x401000, 0x401036, 0x401040, 0x4010a0, 0x40100a, 0x401167] {
            assert!(!s.contains(a), "{a:#x} is not a start");
        }
        assert_eq!(s.addresses().len(), 15);
        // validation accepts the cold part and still drops the rest
        let mut e = Evidence {
            line_mappings: vec![LineMap {
                line: 1,
                addresses: vec![0x401009, 0x401040],
            }],
            ..Default::default()
        };
        let c = validate(&mut e, &s, "g = a;");
        assert_eq!((c.valid_addresses, c.dropped_addresses), (1, 1));
        assert_eq!(e.line_mappings[0].addresses, [0x401009]);
        // the part that holds the entry alone (#117) has no cold start
        let hot = starts_in(&data, "x86_64", 0x401150, Some(&parts[1..])).unwrap();
        assert!(hot.contains(0x401150) && !hot.contains(0x401009));
    }

    /// Without mapping symbols every part has the state of the entry, also a
    /// part below the entry (A64 here; the fallback used to be set at the
    /// entry only, so a lower part had no state and no starts).
    #[test]
    fn every_part_has_the_entrys_state_without_mapping_symbols() {
        let elf = arm_elf(
            object::Architecture::Aarch64,
            &[0x1f, 0x20, 0x03, 0xd5].repeat(6),
            &[],
        );
        let s = starts_in(&elf, "aarch64", 16, Some(&[(0, 8), (16, 24)])).unwrap();
        for a in [0, 4, 16, 20] {
            assert!(s.contains(a), "{a:#x} is a start");
        }
        for a in [8, 12, 2] {
            assert!(!s.contains(a), "{a:#x} is not a start");
        }
    }

    /// x86: a byte that does not decode is not an instruction start.
    #[test]
    fn undecodable_x86_bytes_are_not_starts() {
        // 0x06 (push es) is invalid in 64-bit mode; ret follows
        let s = Starts::new("x86_64", 0x10, 0x12, &[0x06, 0xc3]);
        assert!(!s.contains(0x10) && s.contains(0x11));
    }
}
