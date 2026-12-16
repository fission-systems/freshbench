//! Which functions of a C++ build are rows, and what the source says about each.
//!
//! RFC `docs/rfc-multilang-corpus.md`, section 4 and decision D6: **a row is a
//! source function**, keyed by (project, declaration file, declaration line,
//! qualified name). A build can hold several instances of it (a template
//! instantiated for several types, a constructor's variants, the same inline
//! function in several programs): one is selected, the one with the smallest
//! sha256 of the instance's own key, so the choice depends on no tool and no
//! output. Functions declared in a project header are admitted (47 % of a C++
//! binary's DIEs at `-O0` are), and lambdas, compiler-generated members and
//! anything with no declaration site are counted as ineligible, not dropped
//! silently.
//!
//! The source side of a selected function is its definition in the TU the
//! compiler read (`cpp::function`): found by (file, line), never by name, and
//! built into a graph at selection time, so that a function the builder has no
//! rule for is never a row. Everything here is read from the unstripped
//! binary's DWARF and the preprocessed TUs; nothing comes from a tool and
//! nothing is executed.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection, SectionKind};
use sha2::{Digest, Sha256};

use crate::lang::cpp::{self, Fail, Tu};
use crate::lang::cpp_syntax::Joined;
use crate::prepare::{excluded_dir, normalize, producer_ok, tu_identity};

type R<'a> = EndianSlice<'a, RunTimeEndian>;

/// `DW_LANG_C_plus_plus` and its 03, 11, 14, 17 and 20 versions.
pub const CPP_LANGS: [u16; 6] = [0x4, 0x19, 0x1a, 0x21, 0x2a, 0x2b];

/// One DIE of the binary, with what a function needs of it.
#[derive(Clone, Debug, Default)]
pub struct Die {
    /// offset in `.debug_info` (the `Subprogram::die_offset` of `dwarf.rs`)
    pub offset: u64,
    /// offset of the DIE's unit
    pub cu: u64,
    pub tag: u16,
    pub parent: Option<usize>,
    pub name: Option<String>,
    pub linkage: Option<String>,
    /// `DW_AT_specification`, else `DW_AT_abstract_origin`, as a `.debug_info` offset
    pub origin: Option<u64>,
    pub decl_file: Option<PathBuf>,
    pub decl_line: Option<u32>,
    pub decl_column: Option<u32>,
    /// the DIE has template parameters (a template instance, or a class of one)
    pub templated: bool,
    pub artificial: bool,
    pub declaration: bool,
    /// the function's code, when the DIE has some
    pub code: Option<Code>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub entry: u64,
    pub high_pc: Option<u64>,
    pub ranges: Vec<(u64, u64)>,
    /// the DIE has no `DW_AT_low_pc`, only `DW_AT_ranges`: a function split
    /// into a hot and a cold part
    pub ranges_only: bool,
}

#[derive(Clone, Debug)]
pub struct UnitInfo {
    /// the unit's primary source file, normalized
    pub source: PathBuf,
    pub producer: String,
    pub cpp: bool,
}

/// The DIEs of a binary, and per unit what is known of it.
#[derive(Default)]
pub struct Dies {
    pub dies: Vec<Die>,
    /// `.debug_info` offset -> index into `dies`
    pub by_offset: HashMap<u64, usize>,
    pub units: BTreeMap<u64, UnitInfo>,
    /// executable sections: [start, end)
    pub exec: Vec<(u64, u64)>,
    /// the symbol table's function names by address
    /// (`identity::function_symbols`)
    pub symbols: HashMap<u64, Vec<String>>,
}

const TAG_NAMESPACE: u16 = gimli::DW_TAG_namespace.0;
const TAG_CLASS: u16 = gimli::DW_TAG_class_type.0;
const TAG_STRUCT: u16 = gimli::DW_TAG_structure_type.0;
const TAG_UNION: u16 = gimli::DW_TAG_union_type.0;
const TAG_SUBPROGRAM: u16 = gimli::DW_TAG_subprogram.0;

fn attr_str<'a>(u: &gimli::UnitRef<R<'a>>, v: Option<AttributeValue<R<'a>>>) -> Option<String> {
    let s = u.attr_string(v?).ok()?.to_string_lossy().into_owned();
    (!s.is_empty()).then_some(s)
}

/// Read the DIEs of `data` (an unstripped ELF) that a function needs: units,
/// namespaces, types (as scopes) and subprograms.
pub fn read_dies(data: &[u8]) -> Result<Dies> {
    let file = object::File::parse(data)?;
    let endian = if file.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let exec: Vec<(u64, u64)> = file
        .sections()
        .filter(|s| s.kind() == SectionKind::Text && s.size() > 0)
        .map(|s| (s.address(), s.address() + s.size()))
        .collect();
    let load = |id: gimli::SectionId| -> Result<std::borrow::Cow<[u8]>, object::Error> {
        match file.section_by_name(id.name()) {
            Some(s) => s.uncompressed_data(),
            None => Ok(std::borrow::Cow::Borrowed(&[][..])),
        }
    };
    let owned = gimli::DwarfSections::load(load)?;
    let dwarf = owned.borrow(|s| EndianSlice::new(s, endian));
    let mut out = Dies {
        exec,
        symbols: crate::identity::function_symbols(data)?,
        ..Default::default()
    };
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        let unit = dwarf.unit(header)?;
        let u = unit.unit_ref(&dwarf);
        let cu = unit.header.offset().0 as u64;
        let mut cursor = unit.entries();
        // the index (into `out.dies`) of each open DIE, usize::MAX for one we
        // do not keep
        let mut stack: Vec<usize> = Vec::new();
        let mut comp_dir = PathBuf::new();
        let mut files: HashMap<u64, Option<PathBuf>> = HashMap::new();
        let mut unit_cpp = false;
        while let Some(die) = cursor.next_dfs()? {
            let depth = die.depth().max(0) as usize;
            stack.truncate(depth);
            let parent = stack.last().copied().filter(|&p| p != usize::MAX);
            let offset = cu + die.offset().0 as u64;
            let tag = die.tag().0;
            if depth == 0 {
                let lang = match die.attr_value(gimli::DW_AT_language) {
                    Some(AttributeValue::Language(l)) => l.0,
                    _ => 0,
                };
                unit_cpp = CPP_LANGS.contains(&lang);
                comp_dir = PathBuf::from(
                    attr_str(&u, die.attr_value(gimli::DW_AT_comp_dir)).unwrap_or_default(),
                );
                let name = attr_str(&u, die.attr_value(gimli::DW_AT_name)).unwrap_or_default();
                out.units.insert(
                    cu,
                    UnitInfo {
                        source: normalize(&comp_dir.join(name)),
                        producer: attr_str(&u, die.attr_value(gimli::DW_AT_producer))
                            .unwrap_or_default(),
                        cpp: unit_cpp,
                    },
                );
                stack.push(usize::MAX);
                continue;
            }
            // template parameters: `DW_TAG_template_type_parameter` (0x2f),
            // `..._value_parameter` (0x30), and the GNU extensions both
            // compilers write for a template template parameter (0x4106) and
            // a parameter pack (0x4107: `template <class... T>` has no 0x2f of
            // its own in the instance). The DIE they are in is an instance of
            // a template.
            if unit_cpp && matches!(tag, 0x2f | 0x30 | 0x4106 | 0x4107) {
                if let Some(p) = parent {
                    out.dies[p].templated = true;
                }
                stack.push(usize::MAX);
                continue;
            }
            let keep = unit_cpp
                && matches!(
                    tag,
                    TAG_NAMESPACE | TAG_CLASS | TAG_STRUCT | TAG_UNION | TAG_SUBPROGRAM
                );
            if !keep {
                stack.push(usize::MAX);
                continue;
            }
            let origin = match die
                .attr_value(gimli::DW_AT_specification)
                .or_else(|| die.attr_value(gimli::DW_AT_abstract_origin))
            {
                Some(AttributeValue::UnitRef(o)) => Some(cu + o.0 as u64),
                Some(AttributeValue::DebugInfoRef(o)) => Some(o.0 as u64),
                _ => None,
            };
            let mut rec = Die {
                offset,
                cu,
                tag,
                parent,
                name: attr_str(&u, die.attr_value(gimli::DW_AT_name)),
                linkage: attr_str(&u, die.attr_value(gimli::DW_AT_linkage_name))
                    .or_else(|| attr_str(&u, die.attr_value(gimli::DW_AT_MIPS_linkage_name))),
                origin,
                decl_line: match die.attr_value(gimli::DW_AT_decl_line) {
                    Some(AttributeValue::Udata(n)) => u32::try_from(n).ok(),
                    Some(AttributeValue::Data1(n)) => Some(n as u32),
                    Some(AttributeValue::Data2(n)) => Some(n as u32),
                    Some(AttributeValue::Data4(n)) => Some(n),
                    _ => None,
                },
                decl_column: match die.attr_value(gimli::DW_AT_decl_column) {
                    Some(AttributeValue::Udata(n)) => u32::try_from(n).ok(),
                    Some(AttributeValue::Data1(n)) => Some(n as u32),
                    Some(AttributeValue::Data2(n)) => Some(n as u32),
                    Some(AttributeValue::Data4(n)) => Some(n),
                    _ => None,
                },
                artificial: matches!(
                    die.attr_value(gimli::DW_AT_artificial),
                    Some(AttributeValue::Flag(true))
                ),
                declaration: matches!(
                    die.attr_value(gimli::DW_AT_declaration),
                    Some(AttributeValue::Flag(true))
                ),
                ..Default::default()
            };
            if let Some(AttributeValue::FileIndex(i)) = die.attr_value(gimli::DW_AT_decl_file) {
                rec.decl_file = files
                    .entry(i)
                    .or_insert_with(|| {
                        let lp = unit.line_program.as_ref()?;
                        let hdr = lp.header();
                        let fe = hdr.file(i)?;
                        let name = attr_str(&u, Some(fe.path_name())).unwrap_or_default();
                        let dir = attr_str(&u, fe.directory(hdr)).unwrap_or_default();
                        Some(normalize(&comp_dir.join(dir).join(name)))
                    })
                    .clone();
            }
            if tag == TAG_SUBPROGRAM
                && (die.attr_value(gimli::DW_AT_low_pc).is_some()
                    || die.attr_value(gimli::DW_AT_ranges).is_some())
            {
                let low = match die.attr_value(gimli::DW_AT_low_pc) {
                    Some(v) => u.attr_address(v).ok().flatten(),
                    None => None,
                };
                let high = match die.attr_value(gimli::DW_AT_high_pc) {
                    Some(AttributeValue::Udata(len)) => low.map(|l| l + len),
                    Some(v) => u.attr_address(v).ok().flatten(),
                    None => None,
                };
                let mut listed = Vec::new();
                if let Ok(mut it) = dwarf.die_ranges(&unit, die) {
                    while let Ok(Some(r)) = it.next() {
                        listed.push((r.begin, r.end));
                    }
                }
                let entry_pc = match die.attr_value(gimli::DW_AT_entry_pc) {
                    Some(v @ AttributeValue::Addr(_))
                    | Some(v @ AttributeValue::DebugAddrIndex(_)) => {
                        u.attr_address(v).ok().flatten()
                    }
                    _ => None,
                };
                let entry = entry_of(low, entry_pc, &listed);
                let ranges = crate::dwarf::normalize_ranges(listed);
                if let Some(entry) = entry {
                    rec.code = Some(Code {
                        entry,
                        high_pc: high,
                        ranges,
                        ranges_only: low.is_none(),
                    });
                }
            }
            out.dies.push(rec);
            let idx = out.dies.len() - 1;
            out.by_offset.insert(offset, idx);
            stack.push(idx);
        }
    }
    Ok(out)
}

impl Dies {
    /// An attribute of a DIE through its origin chain (specification, abstract
    /// origin), at most 4 hops: the first DIE of the chain that has it, and
    /// which one it was.
    fn chase<T>(&self, i: usize, get: impl Fn(&Die) -> Option<T>) -> Option<(T, usize)> {
        let mut cur = i;
        for _ in 0..4 {
            let d = &self.dies[cur];
            if let Some(v) = get(d) {
                return Some((v, cur));
            }
            cur = *self.by_offset.get(&d.origin?)?;
        }
        None
    }

    /// Whether the function is an instance of a template or a member of one:
    /// a template parameter on the DIE, on the DIE that carries its name, or
    /// on a class around it.
    pub fn templated(&self, i: usize) -> bool {
        if self.dies[i].templated {
            return true;
        }
        let Some((_, holder)) = self.chase(i, |d| d.name.clone()) else {
            return false;
        };
        let mut cur = Some(holder);
        while let Some(c) = cur {
            if self.dies[c].templated {
                return true;
            }
            cur = self.dies[c].parent;
        }
        false
    }

    /// A closure type's call operator as clang writes it: `operator()` or the
    /// conversion thunk `__invoke` of an *unnamed* `DW_TAG_class_type`. clang
    /// leaves the closure without a name and makes it a class; an unnamed
    /// functor written by hand (`struct { int operator()(int) const; } fn;`)
    /// is a `DW_TAG_structure_type` (or union) and is a function like any
    /// other. gcc names its closure `{lambda(int)#1}` (caught by name) and
    /// marks the closure's `operator()` and `_FUN` `DW_AT_artificial`, so they
    /// are counted as compiler-generated before they get here.
    pub fn is_closure_call(&self, i: usize) -> bool {
        let Some((name, holder)) = self.chase(i, |d| d.name.clone()) else {
            return false;
        };
        if name != "operator()" && name != "__invoke" {
            return false;
        }
        self.dies[holder].parent.is_some_and(|p| {
            let d = &self.dies[p];
            d.tag == TAG_CLASS && d.name.is_none()
        })
    }

    /// `ns::Class::name` of a function DIE: the name from its origin chain
    /// and the namespaces and classes around the DIE that carries the name.
    pub fn qualified_name(&self, i: usize) -> Option<String> {
        let (name, holder) = self.chase(i, |d| d.name.clone())?;
        let mut parts = vec![name];
        let mut p = self.dies[holder].parent;
        while let Some(pi) = p {
            let d = &self.dies[pi];
            if matches!(d.tag, TAG_NAMESPACE | TAG_CLASS | TAG_STRUCT | TAG_UNION) {
                parts.push(d.name.clone().unwrap_or_else(|| "{anon}".into()));
            }
            p = d.parent;
        }
        parts.reverse();
        Some(parts.join("::"))
    }
}

/// Why a DIE with code is not a candidate row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Out {
    /// the linker dropped it: its address is in no executable section
    Tombstone,
    /// the unit was not built as the build says (producer or optimization)
    Producer,
    /// compiler-generated (`DW_AT_artificial`): no source definition
    Artificial,
    /// no declaration file or line, or no name
    NoDeclaration,
    /// a lambda: a separate function whose source is inside another
    Lambda,
    /// declared outside the project (system and dependency headers)
    OutsideProject,
    /// under an excluded directory (vendor, third_party, tests, examples, ...)
    ExcludedDir,
    /// the code at the entry is a compiler clone of the function (`.constprop`,
    /// `.isra`, `.part`: `identity::compiler_clone`), not the function as written
    CompilerClone,
}

impl Out {
    pub fn as_str(self) -> &'static str {
        match self {
            Out::Tombstone => "x_tombstone",
            Out::Producer => "x_producer",
            Out::Artificial => "x_artificial",
            Out::NoDeclaration => "x_no_declaration_site",
            Out::Lambda => "x_lambda",
            Out::OutsideProject => "x_outside_project",
            Out::ExcludedDir => "x_excluded_dir",
            Out::CompilerClone => "x_compiler_clone",
        }
    }
}

/// One function of one binary, with everything the selection decides on.
#[derive(Clone, Debug)]
pub struct Instance {
    pub binary: String,
    pub die: u64,
    pub cu: u64,
    pub entry: u64,
    pub high_pc: Option<u64>,
    pub ranges: Vec<(u64, u64)>,
    /// only `DW_AT_ranges`, no `low_pc`: a function split into a hot and a
    /// cold part, admitted and indexed in every part (M2-D18)
    pub ranges_only: bool,
    /// `DW_AT_name`, through the origin chain
    pub name: String,
    pub qualified: String,
    pub linkage: Option<String>,
    /// declaration file relative to the build's work directory, and its line
    pub source: String,
    pub line: u32,
    /// `DW_AT_decl_column` (0 when the compiler wrote none)
    pub column: u32,
    /// the DIE that carries the function's name (its declaration, or itself),
    /// and whether the function is an instance of a template
    pub holder: u64,
    pub templated: bool,
    /// the unit's primary source (the TU the compiler read it in)
    pub unit_source: PathBuf,
}

impl Instance {
    /// What tells the instances of one source function apart (RFC section 4).
    pub fn key(&self) -> &str {
        self.linkage.as_deref().unwrap_or(&self.name)
    }

    /// The source function: (declaration file, line, qualified name).
    ///
    /// Every instance of a template shares its declaration, so the site is
    /// the declaration's file, line and column; the qualified name has its
    /// template arguments removed (`Box<int>::get` and `Box<double>::get` are
    /// one function), which also tells apart two functions of a line when the
    /// compiler wrote no column.
    pub fn site(&self) -> (String, u32, u32, String) {
        (
            self.source.clone(),
            self.line,
            self.column,
            strip_template_args(&self.qualified),
        )
    }
}

fn count(stats: &mut BTreeMap<String, u64>, key: &str) {
    *stats.entry(key.to_string()).or_default() += 1;
}

/// The candidate instances of one binary, counting what dropped the others.
pub fn instances(
    binary: &str,
    d: &Dies,
    work_dir: &str,
    compiler: &str,
    config: &str,
    stats: &mut BTreeMap<String, u64>,
) -> Vec<Instance> {
    let work = work_dir.trim_end_matches('/');
    let mut out = Vec::new();
    for (i, die) in d.dies.iter().enumerate() {
        let Some(code) = &die.code else { continue };
        let Some(unit) = d.units.get(&die.cu).filter(|u| u.cpp) else {
            continue;
        };
        count(stats, "dies_with_code");
        if !d
            .exec
            .iter()
            .any(|(a, b)| *a <= code.entry && code.entry < *b)
        {
            count(stats, Out::Tombstone.as_str());
            continue;
        }
        if !producer_ok(&unit.producer, compiler, config) {
            count(stats, Out::Producer.as_str());
            continue;
        }
        if d.chase(i, |x| x.artificial.then_some(())).is_some() {
            count(stats, Out::Artificial.as_str());
            continue;
        }
        let file = d.chase(i, |x| x.decl_file.clone()).map(|(f, _)| f);
        let line = d.chase(i, |x| x.decl_line).map(|(l, _)| l);
        let column = d.chase(i, |x| x.decl_column).map_or(0, |(c, _)| c);
        let (Some(file), Some(line), Some(qualified)) = (file, line, d.qualified_name(i)) else {
            count(stats, Out::NoDeclaration.as_str());
            continue;
        };
        if qualified.contains("lambda") || d.is_closure_call(i) {
            count(stats, Out::Lambda.as_str());
            continue;
        }
        let Some(rel) = file
            .to_str()
            .and_then(|f| f.strip_prefix(&format!("{work}/")))
            .map(String::from)
        else {
            count(stats, Out::OutsideProject.as_str());
            continue;
        };
        let dir = rel.rsplit_once('/').map_or("", |(d, _)| d);
        if excluded_dir(dir) || rel.starts_with("_fbbuild/") {
            count(stats, Out::ExcludedDir.as_str());
            continue;
        }
        // a clone shares the function's name, linkage name and declaration, so
        // it would be one more instance of the site, and the one with the
        // lower address won when the function itself was also emitted
        let at_entry = d.symbols.get(&code.entry).map(Vec::as_slice).unwrap_or(&[]);
        if crate::identity::compiler_clone(at_entry).is_some() {
            count(stats, Out::CompilerClone.as_str());
            continue;
        }
        count(stats, "candidates");
        out.push(Instance {
            binary: binary.to_string(),
            die: die.offset,
            cu: die.cu,
            entry: code.entry,
            high_pc: code.high_pc,
            ranges: code.ranges.clone(),
            ranges_only: code.ranges_only,
            name: d
                .chase(i, |x| x.name.clone())
                .map(|(n, _)| n)
                .unwrap_or_default(),
            qualified,
            linkage: d.chase(i, |x| x.linkage.clone()).map(|(l, _)| l),
            source: rel,
            line,
            column,
            holder: d
                .chase(i, |x| x.name.clone())
                .map_or(die.offset, |(_, h)| d.dies[h].offset),
            templated: d.templated(i),
            unit_source: unit.source.clone(),
        });
    }
    out
}

/// `ns::Box<int>::get<char>` -> `ns::Box::get`: the qualified name of the
/// source function, without the arguments of the instance. A segment that is
/// an operator is kept as written (`operator<` has no arguments).
pub fn strip_template_args(q: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    let mut i = 0;
    let b: Vec<char> = q.chars().collect();
    let mut seg_start = 0;
    while i < b.len() {
        let rest: String = b[i..].iter().collect();
        if depth == 0 && i == seg_start && rest.starts_with("operator") {
            out.push_str(&rest);
            break;
        }
        match b[i] {
            '<' => depth += 1,
            '>' => depth = (depth - 1).max(0),
            ':' if depth == 0 && b.get(i + 1) == Some(&':') => {
                out.push_str("::");
                i += 2;
                seg_start = i;
                continue;
            }
            c if depth == 0 => out.push(c),
            _ => {}
        }
        i += 1;
    }
    out
}

/// The entry address of a function as `dwarf::subprograms` reads it: `low_pc`,
/// else `DW_AT_entry_pc`, else the first range *listed*. A function split
/// into hot and cold parts lists the hot one first, which is not the lowest
/// address, so the sorted ranges are not where the entry is.
pub fn entry_of(low: Option<u64>, entry_pc: Option<u64>, listed: &[(u64, u64)]) -> Option<u64> {
    crate::dwarf::entry_of(low, entry_pc, listed)
}

fn key_hash(key: &str) -> [u8; 32] {
    Sha256::digest(key.as_bytes()).into()
}

/// A site that holds more than one function: not a row (see [`choose`]).
#[derive(Clone, Debug)]
pub struct AmbiguousSite {
    /// one of its instances (the one `choose` would have picked)
    pub example: Instance,
    /// how many distinct functions the site holds
    pub functions: usize,
    pub instances: usize,
}

/// How many distinct functions the instances of one site are. Instances of
/// templates are one function (that is what D6 means); the others are the same
/// function when they are in one binary and one declaration (a constructor's
/// variants), or have one linkage name (the function linked into two programs,
/// a `static inline` copied into two units). Two overloads on one line, or the
/// overloads one macro expansion writes at one line and column, are not.
fn distinct_functions(v: &[Instance]) -> usize {
    let nt: Vec<&Instance> = v.iter().filter(|i| !i.templated).collect();
    let mut parent: Vec<usize> = (0..nt.len()).collect();
    fn find(p: &mut [usize], x: usize) -> usize {
        let mut r = x;
        while p[r] != r {
            r = p[r];
        }
        let mut c = x;
        while p[c] != r {
            let n = p[c];
            p[c] = r;
            c = n;
        }
        r
    }
    for a in 0..nt.len() {
        for b in a + 1..nt.len() {
            let same_decl = nt[a].binary == nt[b].binary && nt[a].holder == nt[b].holder;
            if same_decl || nt[a].key() == nt[b].key() {
                let (x, y) = (find(&mut parent, a), find(&mut parent, b));
                parent[x] = y;
            }
        }
    }
    let comps: std::collections::BTreeSet<usize> =
        (0..nt.len()).map(|i| find(&mut parent, i)).collect();
    comps.len() + usize::from(v.iter().any(|i| i.templated))
}

/// The instance of each source function that is the row (RFC D6): of all the
/// instances of a site in the build (all its binaries), the one with the
/// smallest sha256 of its own key; equal keys (the same function linked into
/// two programs) by binary name, then entry address. Returns the chosen ones
/// ordered by site, how many instances were not chosen, and the sites that
/// hold more than one distinct function: those are refused whole (an
/// `ambiguous_site`), never reduced to one of their functions.
///
/// Two limits, both fail-safe (a source function is refused, never a wrong
/// one made a row). Different *templates* on one site (clang writes no
/// column) are not told apart here: they are one site and one "function", and
/// the join by line then refuses it (`x_ambiguous_line`), so the wording
/// "never reduced" holds for overloads and macro-written functions, not for
/// templates. And the variants of one constructor or destructor (`C1`/`C2`,
/// `D0`/`D1`/`D2`) are one function only when they are in one binary under
/// one declaration or share a linkage name; kept in different binaries or
/// units under different linkage names they look like two functions and the
/// site is refused. Linkage names are not normalised: a pattern on mangled
/// names that is wrong once refuses nothing, and is wrong silently.
pub fn choose(all: Vec<Instance>) -> (Vec<Instance>, u64, Vec<AmbiguousSite>) {
    let mut by_site: BTreeMap<(String, u32, u32, String), Vec<Instance>> = BTreeMap::new();
    for i in all {
        by_site.entry(i.site()).or_default().push(i);
    }
    let mut dropped = 0u64;
    let mut out = Vec::new();
    let mut ambiguous = Vec::new();
    for (_, mut v) in by_site {
        v.sort_by(|a, b| {
            (key_hash(a.key()), &a.binary, a.entry, a.die).cmp(&(
                key_hash(b.key()),
                &b.binary,
                b.entry,
                b.die,
            ))
        });
        let functions = distinct_functions(&v);
        if functions > 1 {
            ambiguous.push(AmbiguousSite {
                instances: v.len(),
                functions,
                example: v.swap_remove(0),
            });
            continue;
        }
        dropped += v.len() as u64 - 1;
        out.push(v.swap_remove(0));
    }
    (out, dropped, ambiguous)
}

/// The key the row cap of a corpus orders the rows of a (project, build) by
/// (CPP-4 of RFC #119, `docs/rfc-m2-corpus.md`, owner decision 2026-12-04:
/// at most `max_rows_per_project_build` of the corpus's selection rule, 150
/// for `m2-cpp`; no maximum on the eligible functions): sha256
/// of the source function's key, (project, declaration file, declaration
/// line, qualified name), the name without the template arguments of the
/// instance ([`Instance::site`]). It depends on the source only: on no tool,
/// no address and no binary, so one source function has one key in every
/// build of a project.
pub fn row_key(project: &str, inst: &Instance) -> String {
    let (file, line, _, qualified) = inst.site();
    crate::manifest::sha256_bytes(
        format!("freshbench-cpp/{project}/{file}/{line}/{qualified}").as_bytes(),
    )
}

/// Keep at most `cap` rows of the selection, the ones with the smallest
/// [`row_key`] (ties, two functions of one line under one name, by the rest of
/// the site, then binary and entry), in their order before. `usize::MAX` keeps
/// every row (a corpus without a cap, such as the C++ pilot) and still counts. Counts the rows
/// before the cap (`eligible_rows`), those the cap left out (`x_over_cap`),
/// the rows after it (`rows`), and the split functions among the rows
/// (`rows_ranges_only`).
pub fn cap_rows(sel: &mut Selection, project: &str, cap: usize) {
    let mut order: Vec<usize> = (0..sel.rows.len()).collect();
    order.sort_by_cached_key(|&i| {
        let r = &sel.rows[i].inst;
        (row_key(project, r), r.site(), r.binary.clone(), r.entry, i)
    });
    let mut keep: Vec<usize> = order.into_iter().take(cap).collect();
    keep.sort_unstable();
    let eligible = sel.rows.len();
    let mut rows: Vec<Option<Selected>> = std::mem::take(&mut sel.rows)
        .into_iter()
        .map(Some)
        .collect();
    sel.rows = keep.into_iter().filter_map(|i| rows[i].take()).collect();
    sel.stats.insert("eligible_rows".into(), eligible as u64);
    sel.stats
        .insert("x_over_cap".into(), (eligible - sel.rows.len()) as u64);
    sel.stats.insert("rows".into(), sel.rows.len() as u64);
    sel.stats.insert(
        "rows_ranges_only".into(),
        sel.rows.iter().filter(|r| r.inst.ranges_only).count() as u64,
    );
}

/// A selected function with its source truth.
#[derive(Debug)]
pub struct Selected {
    pub inst: Instance,
    /// the row's function key within its binary: the linkage name, else the
    /// name; two of one binary that collide have their site appended
    pub function: String,
    /// the TU the function was read in and its identity
    pub tu: PathBuf,
    pub tu_sha256: String,
    pub fingerprint: String,
    pub nodes: u32,
    pub edges: u32,
    pub how: Joined,
}

/// The preprocessed TUs of a build by source file: tu_log's `src` and the
/// `.ii` it names, each TU once by identity.
pub fn read_tus(tu_log: &str, ii_dir: &Path) -> BTreeMap<PathBuf, BTreeMap<String, PathBuf>> {
    let mut out: BTreeMap<PathBuf, BTreeMap<String, PathBuf>> = BTreeMap::new();
    let mut ids: HashMap<PathBuf, String> = HashMap::new();
    for line in tu_log.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(rec) = serde_json::from_str::<crate::prepare::TuLogLine>(line) else {
            continue;
        };
        let Some(name) = Path::new(&rec.i).file_name() else {
            continue;
        };
        let local = ii_dir.join(name);
        let Ok(bytes) = std::fs::read(&local) else {
            continue;
        };
        let id = ids
            .entry(local.clone())
            .or_insert_with(|| tu_identity(&String::from_utf8_lossy(&bytes)))
            .clone();
        out.entry(normalize(Path::new(&rec.src)))
            .or_default()
            .entry(id)
            .or_insert(local);
    }
    out
}

type TuCache = HashMap<PathBuf, Option<Arc<Tu>>>;

/// The one TU that holds the function and what it says, or why none does.
fn read_function(
    inst: &Instance,
    cands: &BTreeMap<String, PathBuf>,
    cache: &mut TuCache,
) -> std::result::Result<(PathBuf, String, cpp::Found), Fail> {
    let mut found: Vec<(&String, &PathBuf, cpp::Found)> = Vec::new();
    let mut failed: Vec<Fail> = Vec::new();
    for (sha, path) in cands {
        let tu = cache
            .entry(path.clone())
            .or_insert_with(|| Tu::read(path).map(Arc::new))
            .clone();
        match tu {
            None => failed.push(Fail::NotInText),
            Some(tu) => match cpp::function(&tu, &inst.source, inst.line, &inst.name) {
                Ok(f) => found.push((sha, path, f)),
                Err(e) => failed.push(e),
            },
        }
    }
    match (found.len(), failed.len()) {
        (0, _) => Err(failed.swap_remove(0)),
        // some compiled copies of this file read the function and some do
        // not (or read it differently): which one the binary has is unknown
        (_, f) if f > 0 => Err(Fail::AmbiguousLine),
        _ => {
            let first = &found[0].2;
            if found
                .iter()
                .any(|(_, _, f)| f.fingerprint != first.fingerprint || f.graph != first.graph)
            {
                return Err(Fail::AmbiguousLine);
            }
            let (sha, path, f) = found.swap_remove(0);
            Ok((path.clone(), sha.clone(), f))
        }
    }
}

/// A source function that is not a row, and why.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Refused {
    pub source: String,
    pub line: u32,
    pub qualified: String,
    pub reason: String,
}

/// What [`select`] decided for one build.
#[derive(Debug, Default)]
pub struct Selection {
    /// the rows, in site order
    pub rows: Vec<Selected>,
    /// the count of every step and of every reason a DIE or a source function
    /// was left out
    pub stats: BTreeMap<String, u64>,
    /// the source functions whose chosen instance had no source reference
    pub refused: Vec<Refused>,
    /// rows with no Joern graph and why (`cpp_prepare::joern_report`); empty
    /// until that has run
    pub joern_misses: Vec<crate::lang::cpp::JoernMissRow>,
    /// run diagnostics that are not part of any row: rust-joern's error text
    /// per TU it could not read
    pub diagnostics: Vec<String>,
}

/// Select the rows of one build and read the source truth of each.
///
/// `binaries`: (file name, unstripped bytes). `tus`: [`read_tus`].
pub fn select(
    binaries: &[(String, Vec<u8>)],
    tus: &BTreeMap<PathBuf, BTreeMap<String, PathBuf>>,
    work_dir: &str,
    compiler: &str,
    config: &str,
) -> Result<Selection> {
    let mut refused: Vec<Refused> = Vec::new();
    let mut stats: BTreeMap<String, u64> = BTreeMap::new();
    let mut all = Vec::new();
    for (name, data) in binaries {
        let dies = read_dies(data)?;
        all.extend(instances(
            name, &dies, work_dir, compiler, config, &mut stats,
        ));
    }
    // every candidate instance is in exactly one of: the instance chosen for a
    // source function, `instances_not_chosen`, `x_ambiguous_site_instances`
    stats.insert("instances".into(), all.len() as u64);
    let (chosen, dropped, ambiguous) = choose(all);
    stats.insert("source_functions".into(), chosen.len() as u64);
    stats.insert("instances_not_chosen".into(), dropped);
    // a site with more than one function is refused whole, and said so
    stats.insert("x_ambiguous_site".into(), ambiguous.len() as u64);
    stats.insert(
        "x_ambiguous_site_instances".into(),
        ambiguous.iter().map(|a| a.instances as u64).sum(),
    );
    for a in &ambiguous {
        refused.push(Refused {
            source: a.example.source.clone(),
            line: a.example.line,
            qualified: a.example.qualified.clone(),
            reason: format!("x_ambiguous_site:{}_functions", a.functions),
        });
    }
    let mut cache: TuCache = HashMap::new();
    let mut out: Vec<Selected> = Vec::new();
    for inst in chosen {
        let refuse = |why: String, inst: &Instance| Refused {
            source: inst.source.clone(),
            line: inst.line,
            qualified: inst.qualified.clone(),
            reason: why,
        };
        let Some(cands) = tus.get(&inst.unit_source) else {
            count(&mut stats, "x_no_tu");
            refused.push(refuse("x_no_tu".into(), &inst));
            continue;
        };
        match read_function(&inst, cands, &mut cache) {
            Ok((tu, tu_sha256, f)) => {
                count(
                    &mut stats,
                    match f.how {
                        Joined::NameLine => "joined_by_name_line",
                        Joined::Span => "joined_by_span",
                    },
                );
                out.push(Selected {
                    function: inst.key().to_string(),
                    nodes: f.graph.nodes() as u32,
                    edges: f.graph.edges.len() as u32,
                    fingerprint: f.fingerprint,
                    how: f.how,
                    tu,
                    tu_sha256,
                    inst,
                });
            }
            Err(e) => {
                count(&mut stats, e.reason());
                let why = match &e {
                    Fail::Unsupported(what) => {
                        count(&mut stats, &format!("x_unsupported_construct:{what}"));
                        format!("{}:{what}", e.reason())
                    }
                    _ => e.reason().to_string(),
                };
                refused.push(refuse(why, &inst));
            }
        }
    }
    // two rows of one binary with one key (internal-linkage functions of
    // two units share a mangled name): the site tells them apart
    let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
    for s in &out {
        *seen
            .entry((s.inst.binary.clone(), s.function.clone()))
            .or_default() += 1;
    }
    for s in &mut out {
        if seen[&(s.inst.binary.clone(), s.function.clone())] > 1 {
            s.function = format!("{}@{}:{}", s.function, s.inst.source, s.inst.line);
        }
    }
    stats.insert("rows".into(), out.len() as u64);
    // a function split into a hot and a cold part is a row like any other
    // (owner decision 2026-12-03, M2-D18), counted so that it shows, as C's
    // `prepare` counts it among its eligible functions
    stats.insert(
        "ranges_only".into(),
        out.iter().filter(|s| s.inst.ranges_only).count() as u64,
    );
    Ok(Selection {
        rows: out,
        stats,
        refused,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(binary: &str, linkage: Option<&str>, name: &str, site: (&str, u32, &str)) -> Instance {
        Instance {
            binary: binary.into(),
            die: 1,
            cu: 0,
            entry: 0x1000,
            high_pc: None,
            ranges: vec![],
            ranges_only: false,
            name: name.into(),
            qualified: site.2.into(),
            linkage: linkage.map(String::from),
            source: site.0.into(),
            line: site.1,
            column: 1,
            holder: 0,
            templated: false,
            unit_source: PathBuf::from("/w/a.cpp"),
        }
    }

    fn templ(mut i: Instance) -> Instance {
        i.templated = true;
        i
    }

    #[test]
    fn one_instance_of_a_source_function_is_the_row_by_the_hash_of_its_own_key() {
        let site = ("include/t.h", 10, "tmax");
        // a template instantiated for three types, in two programs
        let all = vec![
            templ(inst("p1", Some("_Z4tmaxIiET_S0_S0_"), "tmax<int>", site)),
            templ(inst("p1", Some("_Z4tmaxIdET_S0_S0_"), "tmax<double>", site)),
            templ(inst("p2", Some("_Z4tmaxIiET_S0_S0_"), "tmax<int>", site)),
            templ(inst("p2", Some("_Z4tmaxIlET_S0_S0_"), "tmax<long>", site)),
            // another source function
            inst("p1", Some("_Z3fooi"), "foo", ("src/a.cpp", 3, "foo")),
        ];
        let (chosen, dropped, _) = choose(all.clone());
        assert_eq!(chosen.len(), 2);
        assert_eq!(dropped, 3);
        let t = chosen.iter().find(|c| c.qualified == "tmax").unwrap();
        // the smallest sha256 of the key, whatever the order of the input
        let want = [
            "_Z4tmaxIiET_S0_S0_",
            "_Z4tmaxIdET_S0_S0_",
            "_Z4tmaxIlET_S0_S0_",
        ]
        .into_iter()
        .min_by_key(|k| key_hash(k))
        .unwrap();
        assert_eq!(t.linkage.as_deref(), Some(want));
        let mut rev = all;
        rev.reverse();
        let (again, _, _) = choose(rev);
        assert_eq!(
            chosen
                .iter()
                .map(|c| (&c.binary, &c.linkage))
                .collect::<Vec<_>>(),
            again
                .iter()
                .map(|c| (&c.binary, &c.linkage))
                .collect::<Vec<_>>(),
            "the choice does not depend on the order"
        );
        // the same key in two programs: the program name decides
        if t.linkage.as_deref() == Some("_Z4tmaxIiET_S0_S0_") {
            assert_eq!(t.binary, "p1");
        }
    }

    #[test]
    fn the_site_is_the_file_the_line_and_the_qualified_name() {
        let a = inst("p", Some("_ZN1A1fEv"), "f", ("src/a.cpp", 5, "A::f"));
        let b = inst("p", Some("_ZN1B1fEv"), "f", ("src/a.cpp", 5, "B::f"));
        let c = inst("p", Some("_ZN1A1fEi"), "f", ("src/a.cpp", 9, "A::f"));
        let (chosen, dropped, _) = choose(vec![a, b, c]);
        assert_eq!((chosen.len(), dropped), (3, 0));
    }

    #[test]
    fn a_key_without_a_linkage_name_is_the_plain_name() {
        let m = inst("p", None, "main", ("src/m.cpp", 1, "main"));
        assert_eq!(m.key(), "main");
        assert_eq!(inst("p", Some("_Z1fv"), "f", ("a", 1, "f")).key(), "_Z1fv");
    }

    #[test]
    fn qualified_names_walk_the_scopes_around_the_declaration() {
        // namespace ns { struct C { void m(); }; }  void ns::C::m() {...}
        let die = |tag, name: Option<&str>, parent, origin, off| Die {
            offset: off,
            tag,
            parent,
            name: name.map(String::from),
            origin,
            ..Default::default()
        };
        let mut d = Dies::default();
        d.dies = vec![
            die(TAG_NAMESPACE, Some("ns"), None, None, 10),
            die(TAG_STRUCT, Some("C"), Some(0), None, 20),
            die(TAG_SUBPROGRAM, Some("m"), Some(1), None, 30), // the declaration in the class
            die(TAG_SUBPROGRAM, None, None, Some(30), 40),     // the out-of-line definition
        ];
        d.by_offset = d
            .dies
            .iter()
            .enumerate()
            .map(|(i, x)| (x.offset, i))
            .collect();
        assert_eq!(d.qualified_name(3).as_deref(), Some("ns::C::m"));
        assert_eq!(d.qualified_name(2).as_deref(), Some("ns::C::m"));
        // an anonymous namespace
        d.dies[0].name = None;
        assert_eq!(d.qualified_name(3).as_deref(), Some("{anon}::C::m"));
    }

    const TU: &str = "# 0 \"/w/src/a.cpp\"\n# 1 \"/w/src/a.cpp\"\n# 1 \"/w/include/t.h\" 1\ntemplate <class T> T tmax(T a, T b) {\n  return a > b ? a : b;\n}\n# 2 \"/w/src/a.cpp\" 2\nint pick(int a, int b)\n{\n  for (int i : {1, 2}) { if (i == a) return tmax(a, b); }\n  try { return a && b; } catch (...) { return 0; }\n}\nint co(int a) { co_return a; }\n";

    fn tu_of(text: &str) -> Tu {
        Tu::from_text(text.to_string()).unwrap()
    }

    #[test]
    fn a_declaration_is_found_in_the_text_by_file_and_line_and_checked_by_name() {
        let tu = tu_of(TU);
        // a header template: file include/t.h line 1 (the name's line)
        let f = cpp::function(&tu, "include/t.h", 1, "tmax<int>").unwrap();
        assert_eq!(f.how, Joined::NameLine);
        assert_eq!(f.graph.nodes(), 5);
        // a .cpp function with a range-for and a try
        let f = cpp::function(&tu, "src/a.cpp", 2, "pick").unwrap();
        assert!(f.graph.nodes() > 4);
        // the wrong name at that line is refused, never read as the function
        assert_eq!(
            cpp::function(&tu, "src/a.cpp", 2, "other").err(),
            Some(Fail::NameMismatch)
        );
        // a line no definition has
        assert_eq!(
            cpp::function(&tu, "src/a.cpp", 40, "pick").err(),
            Some(Fail::NotInText)
        );
        // a file the TU does not include
        assert_eq!(
            cpp::function(&tu, "src/zzz.cpp", 2, "pick").err(),
            Some(Fail::NotInText)
        );
        // a coroutine is refused with its reason
        assert_eq!(
            cpp::function(&tu, "src/a.cpp", 7, "co").err(),
            Some(Fail::Unsupported("coroutine".into()))
        );
    }

    #[test]
    fn two_compiled_copies_of_a_file_that_read_a_function_alike_are_one_function() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.ii"), dir.path().join("b.ii"));
        std::fs::write(&a, TU).unwrap();
        // a second compile of the file that differs only outside the function
        std::fs::write(
            &b,
            TU.replace("int co(int a) { co_return a; }", "int other;"),
        )
        .unwrap();
        let cands: BTreeMap<String, PathBuf> =
            [("1".to_string(), a.clone()), ("2".to_string(), b.clone())].into();
        let mut i = inst("p", Some("_Z4pickii"), "pick", ("src/a.cpp", 2, "pick"));
        i.unit_source = PathBuf::from("/w/src/a.cpp");
        let mut cache = TuCache::new();
        let (path, sha, f) = read_function(&i, &cands, &mut cache).unwrap();
        assert_eq!((path, sha), (a.clone(), "1".to_string()));
        assert!(f.graph.nodes() > 2);
        // a copy that reads it differently (a #if arm): no one knows which the binary has
        std::fs::write(&b, TU.replace("return a && b;", "return a || b;")).unwrap();
        let mut cache = TuCache::new();
        assert_eq!(
            read_function(&i, &cands, &mut cache).err(),
            Some(Fail::AmbiguousLine)
        );
        // a copy that does not have the function at all
        std::fs::write(&b, "# 1 \"/w/src/a.cpp\"\nint nothing;\n").unwrap();
        let mut cache = TuCache::new();
        assert_eq!(
            read_function(&i, &cands, &mut cache).err(),
            Some(Fail::AmbiguousLine)
        );
    }

    #[test]
    fn template_arguments_are_not_part_of_the_source_function() {
        for (full, want) in [
            ("tmax<int>", "tmax"),
            ("ns::Box<int>::get", "ns::Box::get"),
            ("Box<std::pair<int, char>>::get<long>", "Box::get"),
            ("A<1>::operator<", "A::operator<"),
            ("operator<<", "operator<<"),
            ("main", "main"),
        ] {
            assert_eq!(strip_template_args(full), want, "{full}");
        }
        // instances of one declaration are one site, whatever their arguments
        let (a, b) = (
            templ(inst(
                "p1",
                Some("_Z4tmaxIiET_S0_S0_"),
                "tmax<int>",
                ("include/t.h", 10, "tmax<int>"),
            )),
            templ(inst(
                "p2",
                Some("_Z4tmaxIdET_S0_S0_"),
                "tmax<double>",
                ("include/t.h", 10, "tmax<double>"),
            )),
        );
        assert_eq!(a.site(), b.site());
        let (chosen, dropped, _) = choose(vec![a.clone(), b]);
        assert_eq!((chosen.len(), dropped), (1, 1));
        // two functions on one line are told apart by their column
        let mut c = a.clone();
        c.column = 40;
        c.qualified = "tmax<int>".into();
        assert_ne!(a.site(), c.site());
    }

    /// A function split into a hot and a cold part lists the hot range first,
    /// which is not the lowest address: its entry is not the sorted ranges'
    /// first (this test fails with `ranges.first()` after sorting).
    #[test]
    fn the_entry_is_the_first_listed_range_not_the_lowest() {
        let listed = [(0x2000, 0x2040), (0x1000, 0x1010)];
        assert_eq!(entry_of(None, None, &listed), Some(0x2000));
        assert_eq!(
            crate::dwarf::normalize_ranges(listed.to_vec())
                .first()
                .map(|r| r.0),
            Some(0x1000),
            "the sorted first is the cold part"
        );
        assert_eq!(entry_of(Some(0x3000), Some(0x2000), &listed), Some(0x3000));
        assert_eq!(entry_of(None, Some(0x2800), &listed), Some(0x2800));
        assert_eq!(entry_of(None, None, &[(5, 5)]), None);
    }

    fn row(i: Instance) -> Selected {
        Selected {
            function: i.key().to_string(),
            inst: i,
            tu: PathBuf::new(),
            tu_sha256: String::new(),
            fingerprint: String::new(),
            nodes: 2,
            edges: 1,
            how: Joined::NameLine,
        }
    }

    /// CPP-4: at most `cap` rows of a (project, build), the ones with the
    /// smallest sha256 of the source function key (project, file, line,
    /// qualified name), kept in their order; the rest are counted, not lost
    /// silently. The key is the source's: the project is part of it, the
    /// binary, address and template arguments are not.
    #[test]
    fn the_row_cap_keeps_the_smallest_source_keys() {
        let rows: Vec<Selected> = (0..10u32)
            .map(|n| row(inst("b", None, &format!("f{n}"), ("src/a.cpp", n + 1, "x"))))
            .collect();
        let quals: Vec<String> = (0..10).map(|n| format!("f{n}")).collect();
        let mut rows = rows;
        for (r, q) in rows.iter_mut().zip(&quals) {
            r.inst.qualified = q.clone();
        }
        let mut sel = Selection {
            rows,
            ..Default::default()
        };
        let mut want: Vec<(String, u32)> = sel
            .rows
            .iter()
            .map(|r| (row_key("p", &r.inst), r.inst.line))
            .collect();
        want.sort();
        let mut want: Vec<u32> = want.iter().take(4).map(|w| w.1).collect();
        want.sort();
        // the key is what the cap orders by, not the row's position
        assert_ne!(want, [1, 2, 3, 4]);
        cap_rows(&mut sel, "p", 4);
        let got: Vec<u32> = sel.rows.iter().map(|r| r.inst.line).collect();
        assert_eq!(got, want);
        assert_eq!(
            (
                sel.stats["eligible_rows"],
                sel.stats["x_over_cap"],
                sel.stats["rows"]
            ),
            (10, 6, 4)
        );
        // under the cap nothing is left out
        cap_rows(&mut sel, "p", 150);
        assert_eq!((sel.rows.len() as u64, sel.stats["x_over_cap"]), (4, 0));
        // the key: the project and the source function, not the instance
        let a = inst(
            "b1",
            Some("_Z3maxIiET_S0_"),
            "max<int>",
            ("h.h", 3, "max<int>"),
        );
        let b = inst(
            "b2",
            Some("_Z3maxIdET_S0_"),
            "max<double>",
            ("h.h", 3, "max<double>"),
        );
        assert_eq!(row_key("p", &a), row_key("p", &b));
        assert_ne!(row_key("p", &a), row_key("q", &a));
    }

    /// The cap orders by the source key alone, across the binaries of a
    /// build: the two rows with the smallest keys are in binary `z`, at the
    /// highest entries, and the others in binary `a`, so an order that puts
    /// the binary or the entry before the key keeps the wrong two.
    #[test]
    fn the_row_cap_orders_by_key_before_binary_and_entry() {
        let mut all: Vec<Instance> = (0..8u32)
            .map(|n| {
                let q = format!("g{n}");
                inst("a", None, &q, ("src/a.cpp", 10 + n, &q))
            })
            .collect();
        all.sort_by_key(|i| row_key("p", i));
        for (k, i) in all.iter_mut().enumerate() {
            if k < 2 {
                i.binary = "z".into();
                i.entry = 0x9000 + k as u64;
            } else {
                i.entry = 0x1000 + k as u64;
            }
        }
        let want: std::collections::BTreeSet<String> =
            all[..2].iter().map(|i| i.qualified.clone()).collect();
        all.reverse();
        let mut sel = Selection {
            rows: all.into_iter().map(row).collect(),
            ..Default::default()
        };
        cap_rows(&mut sel, "p", 2);
        let got: std::collections::BTreeSet<String> =
            sel.rows.iter().map(|r| r.inst.qualified.clone()).collect();
        assert_eq!(got, want);
        assert!(sel.rows.iter().all(|r| r.inst.binary == "z"));
        // no cap: every row, in its order, and counted
        let n = sel.rows.len();
        cap_rows(&mut sel, "p", usize::MAX);
        assert_eq!((sel.rows.len(), sel.stats["x_over_cap"]), (n, 0));
    }

    /// M2-D18: a split (`DW_AT_ranges`-only) function is a row and is counted
    /// (`ranges_only`, as C's `prepare` counts it), and among the rows the
    /// cap kept (`rows_ranges_only`). `f` of `tests/fixtures/cpp` is one.
    #[test]
    fn a_split_function_is_a_row_and_counted() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cpp");
        let bin = std::fs::read(dir.join("hotcold-x86_64.elf")).unwrap();
        let d = read_dies(&bin).unwrap();
        let split: Vec<&Die> = d
            .dies
            .iter()
            .filter(|x| x.code.as_ref().is_some_and(|c| c.ranges_only))
            .collect();
        assert_eq!(split.len(), 1, "the fixture has one split function");
        // the TU as the compiler read it: the source under its line marker
        let tmp = tempfile::tempdir().unwrap();
        let ii = tmp.path().join("hotcold.ii");
        let text = std::fs::read_to_string(dir.join("hotcold.cpp")).unwrap();
        std::fs::write(&ii, format!("# 1 \"/w/hotcold.cpp\"\n{text}")).unwrap();
        let tus = BTreeMap::from([(
            PathBuf::from("/w/hotcold.cpp"),
            BTreeMap::from([("tu".to_string(), ii)]),
        )]);
        let mut sel = select(&[("hotcold".into(), bin)], &tus, "/w", "gcc", "O2").unwrap();
        let rows: Vec<(&str, bool)> = sel
            .rows
            .iter()
            .map(|r| (r.inst.qualified.as_str(), r.inst.ranges_only))
            .collect();
        assert!(rows.contains(&("f", true)), "{rows:?} {:?}", sel.stats);
        assert_eq!(sel.stats["ranges_only"], 1, "{:?}", sel.stats);
        cap_rows(&mut sel, "p", 150);
        assert_eq!(sel.stats["rows_ranges_only"], 1);
    }

    #[test]
    fn distinct_functions_on_one_site_are_refused_whole_and_variants_are_not() {
        let site = ("src/a.cpp", 7, "ov");
        let f = |binary: &str, link: &str, holder: u64| {
            let mut i = inst(binary, Some(link), "ov", site);
            i.holder = holder;
            i
        };
        // two overloads on one line: two linkage names, two declarations
        let (chosen, dropped, amb) = choose(vec![f("p", "_Z2ovi", 10), f("p", "_Z2ovl", 20)]);
        assert_eq!((chosen.len(), dropped, amb.len()), (0, 0, 1));
        assert_eq!((amb[0].functions, amb[0].instances), (2, 2));
        // a constructor's variants: two linkage names, one declaration
        let (chosen, dropped, amb) = choose(vec![f("p", "_ZN1AC1Ev", 10), f("p", "_ZN1AC2Ev", 10)]);
        assert_eq!((chosen.len(), dropped, amb.len()), (1, 1, 0));
        // the same function in two programs: one linkage name, two DIEs
        let (chosen, _, amb) = choose(vec![f("p1", "_Z2ovi", 10), f("p2", "_Z2ovi", 99)]);
        assert_eq!((chosen.len(), amb.len()), (1, 0));
        // overloads are still told apart when each is in two programs
        let (_, _, amb) = choose(vec![
            f("p1", "_Z2ovi", 10),
            f("p2", "_Z2ovi", 99),
            f("p1", "_Z2ovl", 20),
            f("p2", "_Z2ovl", 98),
        ]);
        assert_eq!((amb.len(), amb[0].functions), (1, 2));
        // a template and a plain function on one site are two functions
        let mut t = f("p", "_Z2ovIiEvT_", 30);
        t.templated = true;
        let (_, _, amb) = choose(vec![f("p", "_Z2ovi", 10), t]);
        assert_eq!(amb.len(), 1);
    }
}
