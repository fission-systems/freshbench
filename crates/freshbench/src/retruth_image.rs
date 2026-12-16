//! The identity rule of the RE-truth rebuild (owner decision (b), 2026-12-04; review b′):
//! is a relocation copy (the same link with `-Wl,--emit-relocs`) the same load image as the
//! plain link that reproduces M1?
//!
//! `--emit-relocs` adds `.rela.<section>` headers, which moves every later section's index,
//! keeps an empty `.tm_clone_table`, and leaves the old indices in `.dynsym` (`st_shndx`), which
//! stripping does not rewrite (the AArch64 PIE fixture). So the copy is compared with the plain
//! link after naming what may differ, and nothing else:
//!
//! - the ELF header, except `e_shoff`, `e_shnum` and `e_shstrndx`;
//! - the program header table, byte for byte;
//! - the bytes of every PT_LOAD, PT_DYNAMIC, PT_NOTE, PT_TLS and PT_GNU_RELRO range, gaps
//!   included, after zeroing the descriptor of `.note.gnu.build-id` and the `st_shndx` of
//!   `.dynsym` (whose entries are compared one by one: an index in [1, SHN_LORESERVE) by the
//!   name of its section, a special index as it is);
//! - every non-empty SHF_ALLOC section by name, type, flags, address, size, alignment and entry
//!   size, `sh_link` and a section-index `sh_info` by the name of the section they name. An
//!   empty allocated section may exist on one side only.
//!
//! [`symtab_differences`] compares the copy's `.symtab` with M1's unstripped file. One function
//! each, so the reference can be M1's own file instead of the plain link (the owner's option (c))
//! without touching the rules.

use std::collections::BTreeMap;

use anyhow::{bail, Result};

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_NOTE: u32 = 4;
const PT_TLS: u32 = 7;
const PT_GNU_RELRO: u32 = 0x6474_e552;
const SHF_ALLOC: u64 = 2;
const SHF_INFO_LINK: u64 = 0x40;
const SHT_RELA: u32 = 4;
const SHT_REL: u32 = 9;
const SHT_NOBITS: u32 = 8;
const SHN_LORESERVE: u16 = 0xff00;
const STB_LOCAL: u8 = 0;
const STB_WEAK: u8 = 2;
const STT_NOTYPE: u8 = 0;
const STT_OBJECT: u8 = 1;
const STT_SECTION: u8 = 3;
#[cfg(test)]
const STT_FUNC_LOCAL: u8 = 2;
const NT_GNU_BUILD_ID: u64 = 3;

/// A section header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shdr {
    pub name: String,
    pub typ: u32,
    pub flags: u64,
    pub addr: u64,
    pub offset: u64,
    pub size: u64,
    pub link: u32,
    pub info: u32,
    pub addralign: u64,
    pub entsize: u64,
}

/// A little-endian ELF file, read raw.
pub struct RawElf<'a> {
    pub data: &'a [u8],
    pub is64: bool,
    pub phoff: u64,
    pub phentsize: u64,
    pub phnum: u64,
    pub sections: Vec<Shdr>,
}

fn rd(d: &[u8], off: u64, n: usize) -> Result<u64> {
    let o = off as usize;
    let b = d
        .get(o..o.saturating_add(n))
        .ok_or_else(|| anyhow::anyhow!("truncated ELF at {off:#x}"))?;
    Ok(b.iter().rev().fold(0u64, |a, &x| (a << 8) | u64::from(x)))
}

/// (name, offset, size) of the ELF header fields, 64- or 32-bit.
fn header_fields(is64: bool) -> Vec<(&'static str, u64, usize)> {
    let w = if is64 { 8 } else { 4 };
    let (entry, phoff, shoff) = (24, 24 + w as u64, 24 + 2 * w as u64);
    let rest = 24 + 3 * w as u64;
    vec![
        ("e_ident", 0, 16),
        ("e_type", 16, 2),
        ("e_machine", 18, 2),
        ("e_version", 20, 4),
        ("e_entry", entry, w),
        ("e_phoff", phoff, w),
        ("e_shoff", shoff, w),
        ("e_flags", rest, 4),
        ("e_ehsize", rest + 4, 2),
        ("e_phentsize", rest + 6, 2),
        ("e_phnum", rest + 8, 2),
        ("e_shentsize", rest + 10, 2),
        ("e_shnum", rest + 12, 2),
        ("e_shstrndx", rest + 14, 2),
    ]
}

/// The header fields `--emit-relocs` may change: where the section headers are and how many.
pub const HEADER_EXEMPT: [&str; 3] = ["e_shoff", "e_shnum", "e_shstrndx"];

impl<'a> RawElf<'a> {
    pub fn parse(data: &'a [u8]) -> Result<RawElf<'a>> {
        if data.get(..4) != Some(b"\x7fELF") {
            bail!("not an ELF file");
        }
        if data.get(5) != Some(&1) {
            bail!("not little-endian");
        }
        let is64 = match data.get(4) {
            Some(2) => true,
            Some(1) => false,
            _ => bail!("unknown ELF class"),
        };
        let f = header_fields(is64);
        let get = |name: &str| -> Result<u64> {
            let (_, off, n) = f.iter().find(|x| x.0 == name).copied().expect("a field");
            rd(data, off, n)
        };
        let (shoff, shentsize, shnum, shstrndx) = (
            get("e_shoff")?,
            get("e_shentsize")?,
            get("e_shnum")?,
            get("e_shstrndx")?,
        );
        let mut raw = Vec::new();
        for i in 0..shnum {
            let b = shoff + i * shentsize;
            let s = if is64 {
                Shdr {
                    name: String::new(),
                    typ: rd(data, b + 4, 4)? as u32,
                    flags: rd(data, b + 8, 8)?,
                    addr: rd(data, b + 16, 8)?,
                    offset: rd(data, b + 24, 8)?,
                    size: rd(data, b + 32, 8)?,
                    link: rd(data, b + 40, 4)? as u32,
                    info: rd(data, b + 44, 4)? as u32,
                    addralign: rd(data, b + 48, 8)?,
                    entsize: rd(data, b + 56, 8)?,
                }
            } else {
                Shdr {
                    name: String::new(),
                    typ: rd(data, b + 4, 4)? as u32,
                    flags: rd(data, b + 8, 4)?,
                    addr: rd(data, b + 12, 4)?,
                    offset: rd(data, b + 16, 4)?,
                    size: rd(data, b + 20, 4)?,
                    link: rd(data, b + 24, 4)? as u32,
                    info: rd(data, b + 28, 4)? as u32,
                    addralign: rd(data, b + 32, 4)?,
                    entsize: rd(data, b + 36, 4)?,
                }
            };
            raw.push((rd(data, b, 4)?, s));
        }
        let strtab = raw.get(shstrndx as usize).map(|(_, s)| s.clone());
        let mut sections = Vec::new();
        for (name_off, mut s) in raw {
            if let Some(t) = &strtab {
                let start = (t.offset + name_off) as usize;
                if let Some(b) = data.get(start..) {
                    let end = b.iter().position(|&c| c == 0).unwrap_or(0);
                    s.name = String::from_utf8_lossy(&b[..end]).into_owned();
                }
            }
            sections.push(s);
        }
        Ok(RawElf {
            data,
            is64,
            phoff: get("e_phoff")?,
            phentsize: get("e_phentsize")?,
            phnum: get("e_phnum")?,
            sections,
        })
    }

    fn header_field(&self, name: &str) -> Option<&[u8]> {
        let (_, off, n) = header_fields(self.is64).into_iter().find(|x| x.0 == name)?;
        self.data.get(off as usize..off as usize + n)
    }

    /// (type, offset, filesz) and the raw bytes of each program header.
    fn phdrs(&self) -> Result<Vec<Phdr<'_>>> {
        let mut out = Vec::new();
        for i in 0..self.phnum {
            let b = self.phoff + i * self.phentsize;
            let raw = self
                .data
                .get(b as usize..(b + self.phentsize) as usize)
                .ok_or_else(|| anyhow::anyhow!("truncated program header {i}"))?;
            let t = rd(self.data, b, 4)? as u32;
            let (off, filesz) = if self.is64 {
                (rd(self.data, b + 8, 8)?, rd(self.data, b + 32, 8)?)
            } else {
                (rd(self.data, b + 4, 4)?, rd(self.data, b + 16, 4)?)
            };
            out.push(((t, off, filesz), raw));
        }
        Ok(out)
    }

    fn section(&self, name: &str) -> Option<&Shdr> {
        self.sections.iter().find(|s| s.name == name)
    }

    fn name_of(&self, index: u64) -> String {
        if index == 0 {
            return String::new();
        }
        self.sections
            .get(index as usize)
            .map_or(format!("#{index}"), |s| s.name.clone())
    }

    /// The file range of the build-id descriptor.
    /// The file range of the build-id descriptor: only a well-formed GNU build-id note
    /// (name "GNU\0", type NT_GNU_BUILD_ID) whose descriptor lies inside its own section, so
    /// a crafted size cannot blank other bytes.
    fn build_id_desc(&self) -> Option<(usize, usize)> {
        let s = self.section(".note.gnu.build-id")?;
        let namesz = rd(self.data, s.offset, 4).ok()?;
        let descsz = rd(self.data, s.offset + 4, 4).ok()?;
        let typ = rd(self.data, s.offset + 8, 4).ok()?;
        let name = self
            .data
            .get((s.offset + 12) as usize..(s.offset + 16) as usize)?;
        if namesz != 4 || name != b"GNU\0" || typ != NT_GNU_BUILD_ID {
            return None;
        }
        let start = s.offset + 16;
        let end = start.checked_add(descsz)?;
        (end <= s.offset + s.size && end as usize <= self.data.len())
            .then_some((start as usize, end as usize))
    }

    /// (file offset of st_shndx, st_shndx) of each `.dynsym` entry.
    fn dynsym_shndx(&self) -> Vec<(usize, u16)> {
        let Some(s) = self.section(".dynsym") else {
            return Vec::new();
        };
        let (esz, at) = if self.is64 { (24, 6) } else { (16, 14) };
        (0..s.size / esz)
            .filter_map(|i| {
                let off = s.offset + i * esz + at;
                rd(self.data, off, 2).ok().map(|v| (off as usize, v as u16))
            })
            .collect()
    }
}

/// A program header: (type, file offset, file size) and its raw bytes.
type Phdr<'a> = ((u32, u64, u64), &'a [u8]);

fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    a.iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .or((a.len() != b.len()).then(|| a.len().min(b.len())))
}

/// The pieces compared and every difference between the load image of `copy` and that of
/// `reference` under the rules of this module. An empty difference list accepts the copy.
pub fn load_image_differences(reference: &[u8], copy: &[u8]) -> Result<(Vec<String>, Vec<String>)> {
    let (r, c) = (RawElf::parse(reference)?, RawElf::parse(copy)?);
    let mut compared = vec!["elf_header".to_string(), "program_headers".to_string()];
    let mut diffs = Vec::new();
    if r.is64 != c.is64 {
        diffs.push("ELF class".into());
        return Ok((compared, diffs));
    }
    for (name, _, _) in header_fields(r.is64) {
        if !HEADER_EXEMPT.contains(&name) && r.header_field(name) != c.header_field(name) {
            diffs.push(format!("ELF header field {name}"));
        }
    }
    let (rp, cp) = (r.phdrs()?, c.phdrs()?);
    if rp.len() != cp.len() {
        diffs.push(format!("program header count {} vs {}", rp.len(), cp.len()));
    }
    for (i, (x, y)) in rp.iter().zip(&cp).enumerate() {
        if x.1 != y.1 {
            diffs.push(format!("program header {i}"));
        }
    }

    // .dynsym entry by entry: st_shndx by section name, special indices as they are
    let (rs, cs) = (r.dynsym_shndx(), c.dynsym_shndx());
    if rs.len() != cs.len() {
        diffs.push(format!(".dynsym entries {} vs {}", rs.len(), cs.len()));
    }
    for (i, (&(_, a), &(_, b))) in rs.iter().zip(&cs).enumerate() {
        let normal = |v: u16| (1..SHN_LORESERVE).contains(&v);
        let same = match (normal(a), normal(b)) {
            (true, true) => r.name_of(u64::from(a)) == c.name_of(u64::from(b)),
            (false, false) => a == b,
            _ => false,
        };
        if !same {
            diffs.push(format!(".dynsym entry {i}: st_shndx names another section"));
        }
    }
    let normalize = |e: &RawElf, shndx: &[(usize, u16)]| -> Vec<u8> {
        let mut d = e.data.to_vec();
        // the exempt header fields lie in the first PT_LOAD too
        for (name, off, n) in header_fields(e.is64) {
            if HEADER_EXEMPT.contains(&name) {
                d[off as usize..off as usize + n].fill(0);
            }
        }
        if let Some((a, b)) = e.build_id_desc() {
            if let Some(s) = d.get_mut(a..b) {
                s.fill(0);
            }
        }
        for &(off, _) in shndx {
            if let Some(s) = d.get_mut(off..off + 2) {
                s.fill(0);
            }
        }
        d
    };
    let (rn, cn) = (normalize(&r, &rs), normalize(&c, &cs));
    for (i, ((t, off, size), _)) in rp.iter().enumerate() {
        if !matches!(*t, PT_LOAD | PT_DYNAMIC | PT_NOTE | PT_TLS | PT_GNU_RELRO) {
            continue;
        }
        let (a, b) = (*off as usize, (*off + *size) as usize);
        let kind = match *t {
            PT_LOAD => "PT_LOAD",
            PT_DYNAMIC => "PT_DYNAMIC",
            PT_NOTE => "PT_NOTE",
            PT_TLS => "PT_TLS",
            _ => "PT_GNU_RELRO",
        };
        compared.push(format!("{kind}[{i}] {:#x}..{:#x}", a, b));
        match (rn.get(a..b), cn.get(a..b)) {
            (Some(x), Some(y)) => {
                if let Some(at) = first_difference(x, y) {
                    diffs.push(format!(
                        "{kind} of program header {i}: bytes differ at file offset {:#x}",
                        a + at
                    ));
                }
            }
            _ => diffs.push(format!("{kind} of program header {i}: outside the file")),
        }
    }

    // allocated sections by name: the non-empty ones on both sides, alike; two sections of
    // one name are the first and the second of that name, in index order
    let alloc = |e: &RawElf| -> BTreeMap<String, Shdr> {
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        e.sections
            .iter()
            .filter(|s| s.flags & SHF_ALLOC != 0 && s.size > 0)
            .map(|s| {
                let n = seen.entry(s.name.as_str()).or_insert(0);
                *n += 1;
                let key = if *n == 1 {
                    s.name.clone()
                } else {
                    format!("{} (#{n})", s.name)
                };
                (key, s.clone())
            })
            .collect()
    };
    let (ra, ca) = (alloc(&r), alloc(&c));
    for n in ra.keys().chain(ca.keys()) {
        if !ra.contains_key(n) {
            diffs.push(format!(
                "section {n}: allocated and non-empty in the copy only"
            ));
        } else if !ca.contains_key(n) {
            diffs.push(format!(
                "section {n}: allocated and non-empty in the reference only"
            ));
        }
    }
    for (n, x) in &ra {
        let Some(y) = ca.get(n) else { continue };
        compared.push(format!("section {n}"));
        let info_is_index =
            |s: &Shdr| s.flags & SHF_INFO_LINK != 0 || matches!(s.typ, SHT_REL | SHT_RELA);
        let info = |e: &RawElf, s: &Shdr| {
            if info_is_index(s) {
                e.name_of(u64::from(s.info))
            } else {
                s.info.to_string()
            }
        };
        let mut what = Vec::new();
        if x.typ != y.typ {
            what.push("type");
        }
        if x.flags != y.flags {
            what.push("flags");
        }
        if x.addr != y.addr {
            what.push("addr");
        }
        if x.size != y.size {
            what.push("size");
        }
        if x.addralign != y.addralign {
            what.push("addralign");
        }
        if x.entsize != y.entsize {
            what.push("entsize");
        }
        if r.name_of(u64::from(x.link)) != c.name_of(u64::from(y.link)) {
            what.push("sh_link");
        }
        if info(&r, x) != info(&c, y) {
            what.push("sh_info");
        }
        // NOBITS has no bytes; for the rest the PT_LOAD ranges above hold them, but a section
        // outside every range is compared here
        if x.typ != SHT_NOBITS {
            let in_file = |e: &RawElf, s: &Shdr| (s.offset + s.size) as usize <= e.data.len();
            let (bx, by) = (in_file(&r, x), in_file(&c, y));
            let (nx, ny) = (
                rn.get(x.offset as usize..(x.offset + x.size) as usize),
                cn.get(y.offset as usize..(y.offset + y.size) as usize),
            );
            if !bx || !by || nx != ny {
                what.push("contents");
            }
        }
        if !what.is_empty() {
            diffs.push(format!("section {n}: {}", what.join(", ")));
        }
    }
    Ok((compared, diffs))
}

/// `.symtab` of the relocation copy against M1's unstripped file: every M1 symbol (name, value,
/// size, type, bind, defined) must be in the copy as often. The copy may add only what names
/// nothing a tool is scored on:
/// - section symbols;
/// - local NOTYPE or OBJECT symbols of size 0 in a section that is empty or that the M1 file
///   does not have (crtbegin's `__TMC_LIST__` in the empty `.tm_clone_table` that
///   `--emit-relocs` keeps, measured on a real M1 rebuild);
/// - local NOTYPE or OBJECT `.L...` labels the relocations need (clang's `.L.str`);
/// - undefined WEAK symbols (a weak reference the plain link dropped: crtbegin's
///   `_ITM_registerTMCloneTable`).
///
/// A function, a global or an undefined non-weak symbol only in the copy is refused.
pub fn symtab_differences(m1: &[u8], copy: &[u8]) -> Result<Vec<String>> {
    use object::{Object, ObjectSection, ObjectSymbol, ObjectSymbolTable};
    type Key = (String, u64, u64, u8, u8, bool);
    /// a symbol's key, and (name, size) of its section in its file
    type Entry = (Key, Option<(String, u64)>);
    let entries = |d: &[u8]| -> Result<Vec<Entry>> {
        let f = object::File::parse(d)?;
        let mut out = Vec::new();
        if let Some(t) = f.symbol_table() {
            for s in t.symbols() {
                if s.index().0 == 0 {
                    continue;
                }
                let (typ, bind) = match s.flags() {
                    object::SymbolFlags::Elf { st_info, .. } => (st_info.0 & 0xf, st_info.0 >> 4),
                    _ => (0, 0),
                };
                let sec = s
                    .section_index()
                    .and_then(|i| f.section_by_index(i).ok())
                    .map(|x| (x.name().unwrap_or("").to_string(), x.size()));
                let k = (
                    s.name().unwrap_or("").to_string(),
                    s.address(),
                    s.size(),
                    typ,
                    bind,
                    s.is_undefined(),
                );
                out.push((k, sec));
            }
        }
        Ok(out)
    };
    let (ea, eb) = (entries(m1)?, entries(copy)?);
    let m1_sections: Vec<String> = object::File::parse(m1)?
        .sections()
        .map(|x| x.name().unwrap_or("").to_string())
        .collect();
    let count = |e: &[Entry]| {
        let mut m: BTreeMap<Key, u32> = BTreeMap::new();
        for (k, _) in e {
            *m.entry(k.clone()).or_insert(0) += 1;
        }
        m
    };
    let (a, b) = (count(&ea), count(&eb));
    let mut diffs = Vec::new();
    for (k, &n) in &a {
        let m = b.get(k).copied().unwrap_or(0);
        if m < n {
            diffs.push(format!(
                ".symtab: {} ({:#x}, {}) missing in the copy",
                k.0, k.1, k.2
            ));
        }
    }
    let mut extra = a.clone();
    for (k, sec) in &eb {
        // the copy's symbols beyond M1's, one by one
        if let Some(n) = extra.get_mut(k) {
            if *n > 0 {
                *n -= 1;
                continue;
            }
        }
        let (name, _, size, typ, bind, undefined) = k;
        let local_data = *bind == STB_LOCAL && matches!(*typ, STT_NOTYPE | STT_OBJECT);
        let allowed = if *undefined {
            *bind == STB_WEAK
        } else if (*bind == STB_LOCAL && *typ == STT_SECTION)
            || (local_data && name.starts_with(".L"))
        {
            true
        } else if local_data && *size == 0 {
            // in an empty section, or one the M1 file does not have
            sec.as_ref()
                .is_some_and(|(n, sz)| *sz == 0 || !m1_sections.contains(n))
        } else {
            false
        };
        if !allowed {
            diffs.push(format!(
                ".symtab: {name} ({:#x}, {}, type {typ}, bind {bind}) only in the copy",
                k.1, k.2
            ));
        }
    }
    Ok(diffs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!(
            "{}/tests/fixtures/re_truth/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    fn diffs(a: &[u8], b: &[u8]) -> Vec<String> {
        load_image_differences(a, b).unwrap().1
    }

    /// A copy with one byte changed at `off`.
    fn poke(d: &[u8], off: usize, v: u8) -> Vec<u8> {
        let mut x = d.to_vec();
        x[off] = v;
        x
    }

    fn section<'a>(e: &'a RawElf, name: &str) -> &'a Shdr {
        e.section(name).unwrap()
    }

    #[test]
    fn the_relocation_copies_of_the_fixture_are_accepted() {
        // the gcc-* ones link GCC's crtbegin.o: the copy keeps an empty .tm_clone_table and
        // its local __TMC_LIST__, which the plain link drops
        for arch in [
            "x86_64",
            "i686",
            "aarch64",
            "armv7",
            "gcc-x86_64",
            "gcc-aarch64",
            "gcc-armv7",
        ] {
            let (p, c) = (
                fixture(&format!("{arch}.plain.elf")),
                fixture(&format!("{arch}.elf")),
            );
            assert_eq!(diffs(&p, &c), Vec::<String>::new(), "{arch}");
            assert_eq!(
                symtab_differences(&p, &c).unwrap(),
                Vec::<String>::new(),
                "{arch}"
            );
        }
    }

    /// The AArch64 PIE case: a `.dynsym` section symbol whose st_shndx moved with the inserted
    /// `.rela.*` headers. Accepted, and only because the index is compared by name.
    #[test]
    fn a_st_shndx_only_shift_is_accepted() {
        let (p, c) = (fixture("aarch64.plain.elf"), fixture("aarch64.elf"));
        let (rp, rc) = (RawElf::parse(&p).unwrap(), RawElf::parse(&c).unwrap());
        let (sp, sc) = (rp.dynsym_shndx(), rc.dynsym_shndx());
        assert!(
            sp.iter().zip(&sc).any(|(a, b)| a.1 != b.1),
            "the fixture's .dynsym indices differ"
        );
        assert!(diffs(&p, &c).is_empty());
        // the same entry pointed at another section is refused
        let (off, v) = *sc
            .iter()
            .find(|(_, v)| (1..SHN_LORESERVE).contains(v))
            .unwrap();
        let other = poke(&c, off, (v as u8).wrapping_sub(1));
        assert!(
            diffs(&p, &other)
                .iter()
                .any(|d| d.starts_with(".dynsym entry")),
            "{:?}",
            diffs(&p, &other)
        );
    }

    #[test]
    fn a_dynsym_value_difference_is_refused() {
        let (p, c) = (fixture("aarch64.plain.elf"), fixture("aarch64.elf"));
        let s = section(&RawElf::parse(&c).unwrap(), ".dynsym").clone();
        // entry 1's st_value (offset 8 in an Elf64_Sym)
        let off = (s.offset + 24 + 8) as usize;
        let d = diffs(&p, &poke(&c, off, c[off] ^ 1));
        assert!(d.iter().any(|x| x.contains("bytes differ")), "{d:?}");
    }

    #[test]
    fn a_build_id_only_difference_is_accepted() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        let (a, _) = e.build_id_desc().expect("the fixture has a build id");
        assert!(diffs(&p, &poke(&p, a, p[a] ^ 0xff)).is_empty());
        // the note's header is compared as it is
        let s = section(&e, ".note.gnu.build-id").offset as usize;
        assert!(!diffs(&p, &poke(&p, s + 4, p[s + 4] ^ 1)).is_empty());
    }

    #[test]
    fn a_header_field_other_than_the_section_header_ones_is_refused() {
        let p = fixture("x86_64.plain.elf");
        // e_flags (offset 48 on ELF64)
        let d = diffs(&p, &poke(&p, 48, 1));
        assert!(d.contains(&"ELF header field e_flags".to_string()), "{d:?}");
        // e_entry
        assert!(
            diffs(&p, &poke(&p, 24, p[24] ^ 1)).contains(&"ELF header field e_entry".to_string())
        );
        // e_shoff / e_shnum / e_shstrndx are not compared
        let c = fixture("x86_64.elf");
        assert_ne!(p[40..48], c[40..48]);
    }

    #[test]
    fn a_program_header_difference_is_refused() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        // p_align of the first program header
        let off = (e.phoff + 48) as usize;
        let d = diffs(&p, &poke(&p, off, p[off] ^ 0x10));
        assert!(d.contains(&"program header 0".to_string()), "{d:?}");
    }

    #[test]
    fn a_gap_byte_inside_a_load_segment_is_refused() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        // a byte inside a PT_LOAD range that no allocated section covers
        let loads: Vec<(u64, u64)> = e
            .phdrs()
            .unwrap()
            .iter()
            .filter(|((t, _, _), _)| *t == PT_LOAD)
            .map(|((_, o, s), _)| (*o, *o + *s))
            .collect();
        let covered = |x: u64| {
            x < 64
                || (x >= e.phoff && x < e.phoff + e.phentsize * e.phnum)
                || e.sections.iter().any(|s| {
                    s.flags & SHF_ALLOC != 0
                        && s.typ != SHT_NOBITS
                        && s.offset <= x
                        && x < s.offset + s.size
                })
        };
        let gap = loads
            .iter()
            .flat_map(|&(a, b)| a..b)
            .find(|&x| !covered(x))
            .expect("the fixture has gap bytes in a PT_LOAD");
        let d = diffs(&p, &poke(&p, gap as usize, p[gap as usize] ^ 0xff));
        assert!(d.iter().any(|x| x.starts_with("PT_LOAD")), "{d:?}");
    }

    #[test]
    fn an_allocated_section_attribute_is_refused() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        let i = e.sections.iter().position(|s| s.name == ".text").unwrap();
        // sh_addralign of .text (offset 48 in an Elf64_Shdr)
        let shoff = rd(&p, 40, 8).unwrap();
        let off = (shoff + i as u64 * 64 + 48) as usize;
        let d = diffs(&p, &poke(&p, off, p[off] ^ 0x20));
        assert_eq!(d, vec!["section .text: addralign"]);
    }

    /// An empty allocated section on one side only (crtbegin's `.tm_clone_table` kept by
    /// `--emit-relocs`) is accepted; a non-empty one is not.
    #[test]
    fn only_empty_extra_allocated_sections_are_accepted() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        // rename the (empty) section header of .comment's neighbour: take an empty alloc
        // section if the fixture has one, else make .comment allocated with size 0
        let shoff = rd(&p, 40, 8).unwrap() as usize;
        let i = e
            .sections
            .iter()
            .position(|s| s.name == ".comment")
            .unwrap();
        let mut extra = p.clone();
        let flags = shoff + i * 64 + 8;
        extra[flags] |= SHF_ALLOC as u8;
        let size = shoff + i * 64 + 32;
        extra[size..size + 8].fill(0);
        assert!(diffs(&p, &extra).is_empty(), "{:?}", diffs(&p, &extra));
        let mut nonempty = p.clone();
        nonempty[flags] |= SHF_ALLOC as u8;
        let d = diffs(&p, &nonempty);
        assert!(d.iter().any(|x| x.starts_with("section .comment")), "{d:?}");
    }

    /// The plain link with section headers `i` and `j` swapped and every
    /// section index that names them renamed: the same sections, at other
    /// indices (as `--emit-relocs` moves them).
    fn swap_headers(d: &[u8], i: usize, j: usize) -> Vec<u8> {
        let mut x = d.to_vec();
        let shoff = rd(d, 40, 8).unwrap() as usize;
        let shnum = rd(d, 60, 2).unwrap() as usize;
        let (a, b) = (shoff + i * 64, shoff + j * 64);
        let (hi, hj) = (d[a..a + 64].to_vec(), d[b..b + 64].to_vec());
        x[a..a + 64].copy_from_slice(&hj);
        x[b..b + 64].copy_from_slice(&hi);
        let swap = |v: u32| -> u32 {
            if v as usize == i {
                j as u32
            } else if v as usize == j {
                i as u32
            } else {
                v
            }
        };
        for k in 0..shnum {
            let h = shoff + k * 64;
            let link = u32::from_le_bytes(x[h + 40..h + 44].try_into().unwrap());
            x[h + 40..h + 44].copy_from_slice(&swap(link).to_le_bytes());
            let typ = u32::from_le_bytes(x[h + 4..h + 8].try_into().unwrap());
            let flags = u64::from_le_bytes(x[h + 8..h + 16].try_into().unwrap());
            if flags & SHF_INFO_LINK != 0 || matches!(typ, SHT_REL | SHT_RELA) {
                let info = u32::from_le_bytes(x[h + 44..h + 48].try_into().unwrap());
                x[h + 44..h + 48].copy_from_slice(&swap(info).to_le_bytes());
            }
        }
        let strndx = u16::from_le_bytes([x[62], x[63]]) as u32;
        x[62..64].copy_from_slice(&(swap(strndx) as u16).to_le_bytes());
        x
    }

    /// `sh_link` and `sh_info` name sections: compared by the name, not the index.
    #[test]
    fn section_links_are_compared_by_name() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        let pos = |n: &str| e.sections.iter().position(|s| s.name == n).unwrap();
        let moved = swap_headers(&p, pos(".dynstr"), pos(".comment"));
        let m = RawElf::parse(&moved).unwrap();
        assert_ne!(
            section(&e, ".dynsym").link,
            section(&m, ".dynsym").link,
            "the link's index moved"
        );
        assert_eq!(diffs(&p, &moved), Vec::<String>::new());
        // a link to another section is refused
        let other = swap_headers(&p, pos(".dynstr"), pos(".comment"));
        let mut other = other;
        let shoff = rd(&other, 40, 8).unwrap() as usize;
        let dynsym = m.sections.iter().position(|s| s.name == ".dynsym").unwrap();
        let at = shoff + dynsym * 64 + 40;
        other[at..at + 4].copy_from_slice(&(pos(".comment") as u32 + 100).to_le_bytes());
        assert!(diffs(&p, &other).iter().any(|d| d.contains("sh_link")));
    }

    /// File offset of the 64-bit `.symtab` entry named `name`.
    fn sym_entry(d: &[u8], name: &str) -> usize {
        let e = RawElf::parse(d).unwrap();
        let st = section(&e, ".symtab").clone();
        let strtab = &e.sections[st.link as usize];
        (1..st.size / 24)
            .map(|i| (st.offset + i * 24) as usize)
            .find(|&o| {
                let n = (strtab.offset + rd(d, o as u64, 4).unwrap()) as usize;
                d[n..].starts_with(name.as_bytes()) && d[n + name.len()] == 0
            })
            .unwrap_or_else(|| panic!("no symbol {name}"))
    }

    /// The copy may add crtbegin's `__TMC_LIST__` (local, size 0, in the empty
    /// `.tm_clone_table`) and weak undefined references; not a size-0 local
    /// function, not a size-0 local in a section M1 has with bytes, not an
    /// undefined global.
    #[test]
    fn only_symbols_that_name_nothing_may_be_added() {
        let (p, c) = (fixture("gcc-x86_64.plain.elf"), fixture("gcc-x86_64.elf"));
        let tmc = sym_entry(&c, "__TMC_LIST__");
        assert_eq!(
            c[tmc + 4] & 0xf,
            STT_OBJECT,
            "the real shape: a local object"
        );
        assert!(symtab_differences(&p, &c).unwrap().is_empty());
        // a size-0 local function at main
        let main = sym_entry(&c, "main");
        let mut f = c.clone();
        f[tmc + 4] = STT_FUNC_LOCAL;
        let v = f[main + 8..main + 16].to_vec();
        f[tmc + 8..tmc + 16].copy_from_slice(&v);
        let d = symtab_differences(&p, &f).unwrap();
        assert!(d.iter().any(|x| x.contains("__TMC_LIST__")), "{d:?}");
        // a size-0 local object moved into .text, which M1 has with bytes
        let text = RawElf::parse(&c)
            .unwrap()
            .sections
            .iter()
            .position(|s| s.name == ".text")
            .unwrap() as u16;
        let mut t = c.clone();
        t[tmc + 6..tmc + 8].copy_from_slice(&text.to_le_bytes());
        let d = symtab_differences(&p, &t).unwrap();
        assert!(d.iter().any(|x| x.contains("__TMC_LIST__")), "{d:?}");
        // an undefined weak extra made global
        let itm = sym_entry(&c, "_ITM_registerTMCloneTable");
        assert_eq!(c[itm + 4] >> 4, STB_WEAK);
        let mut g = c.clone();
        g[itm + 4] = (1 << 4) | (c[itm + 4] & 0xf);
        let d = symtab_differences(&p, &g).unwrap();
        assert!(
            d.iter().any(|x| x.contains("_ITM_registerTMCloneTable")),
            "{d:?}"
        );
    }

    /// A build-id note's descriptor is zeroed only when the note is a GNU
    /// build-id inside its own section: a crafted size reaching .text in both
    /// files hides nothing.
    #[test]
    fn a_crafted_build_id_size_does_not_blank_code() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        let note = section(&e, ".note.gnu.build-id").offset as usize;
        let text = section(&e, ".text").offset as usize;
        assert!(note < text);
        // descsz up to past the first byte of .text, in both files
        let mut crafted = p.clone();
        let descsz = (text + 16 - (note + 16)) as u32;
        crafted[note + 4..note + 8].copy_from_slice(&descsz.to_le_bytes());
        let mut changed = crafted.clone();
        changed[text + 1] ^= 0xff;
        let d = diffs(&crafted, &changed);
        assert!(!d.is_empty(), "a .text change hidden by the build-id note");
        // and a note that is not GNU's build id is compared as it is
        let mut other = p.clone();
        other[note + 8] = 4;
        assert!(RawElf::parse(&other).unwrap().build_id_desc().is_none());
    }

    /// Two allocated sections of one name are both compared (not only the last).
    #[test]
    fn duplicate_section_names_are_all_compared() {
        let p = fixture("x86_64.plain.elf");
        let e = RawElf::parse(&p).unwrap();
        let shoff = rd(&p, 40, 8).unwrap() as usize;
        let pos = |n: &str| e.sections.iter().position(|s| s.name == n).unwrap();
        let (plt, text) = (pos(".plt"), pos(".text"));
        assert!(plt < text);
        // name .plt ".text" in both files
        let rename = |d: &[u8]| {
            let mut x = d.to_vec();
            let name = d[shoff + text * 64..shoff + text * 64 + 4].to_vec();
            x[shoff + plt * 64..shoff + plt * 64 + 4].copy_from_slice(&name);
            x
        };
        let (r, mut c) = (rename(&p), rename(&p));
        assert!(diffs(&r, &c).is_empty());
        // the first ".text" (the old .plt) gets another alignment in the copy
        let at = shoff + plt * 64 + 48;
        c[at] ^= 0x40;
        let d = diffs(&r, &c);
        assert!(
            d.iter()
                .any(|x| x.starts_with("section .text") && x.contains("addralign")),
            "{d:?}"
        );
    }

    #[test]
    fn a_symtab_difference_is_refused() {
        let p = fixture("x86_64.plain.elf");
        let c = fixture("x86_64.elf");
        // the copy's value of one function symbol
        let e = RawElf::parse(&c).unwrap();
        let st = section(&e, ".symtab").clone();
        let strtab = &e.sections[st.link as usize];
        let target = (1..st.size / 24)
            .find(|i| {
                let o = st.offset + i * 24;
                let name = rd(&c, o, 4).unwrap();
                let s = (strtab.offset + name) as usize;
                c[s..].starts_with(b"classify\0")
            })
            .unwrap();
        let off = (st.offset + target * 24 + 8) as usize;
        let d = symtab_differences(&p, &poke(&c, off, c[off] ^ 1)).unwrap();
        // M1's classify is not in the copy, and the copy has a global it may not add
        assert!(
            d.iter()
                .any(|x| x.contains("classify") && x.contains("missing in the copy")),
            "{d:?}"
        );
        assert!(
            d.iter()
                .any(|x| x.contains("classify") && x.contains("only in the copy")),
            "{d:?}"
        );
    }
}
