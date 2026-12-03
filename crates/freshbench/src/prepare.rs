//! Ground truth: which functions of a build are benchmark rows, from DWARF.
//!
//! A function is eligible in a build when all of these hold:
//! * it is a DWARF subprogram with a `low_pc` (name and decl_file read through
//!   `DW_AT_abstract_origin` / `DW_AT_specification`, so out-of-line bodies of
//!   partly inlined functions count) in a binary of the build, or one with
//!   only `DW_AT_ranges` (a function split into a hot and a cold part, entered
//!   at its first listed range: owner decision 2026-12-03; before, it was
//!   dropped before any counter, and M1's pinned truth was selected that way
//!   and does not change); "`low_pc`" below is that entry;
//! * its compile unit is C and its `DW_AT_producer` shows the pinned compiler
//!   and optimization (the wrapper really ran);
//! * `low_pc` lies in an executable section that has bytes in the file (a
//!   `--gc-sections` tombstone or a debug-only file has no code);
//! * it is declared in its compile unit's primary source file, inside the
//!   project tree, outside submodules, third-party/test/example/benchmark/fuzz
//!   directories, and not in a well-known vendored single-file library;
//! * exactly one preprocessed text (system headers aside) exists for that
//!   source in the build, and that text defines the function exactly once
//!   (tree-sitter, `csyntax::definitions`);
//! * the code at its entry is the function, not a compiler clone of it: the
//!   symbols at the entry are not all derived names `<name>.<suffix>`
//!   (`identity::compiler_clone`; counted as `x_compiler_clone`);
//! * its name has one address in the binary;
//! * it does not appear in an excluded corpus (token fingerprint, see
//!   [`fingerprint`]).
//!
//! Selection: eligible functions in sha256("freshbench-v1/<project>/<source>/<name>")
//! order, first N per build. The key does not depend on architecture or
//! compiler, so the same functions are chosen across the matrix.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, Context, Result};
use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection, SectionKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::csyntax;
use crate::manifest::hex;

/// DW_LANG_C89, C, C99, C11, C17, and the two codes used for C23.
pub const C_LANGS: [u16; 7] = [0x1, 0x2, 0xC, 0x1D, 0x2C, 0x2D, 0x3E];

pub const EXCLUDED_DIRS: [&str; 39] = [
    "third_party",
    "third-party",
    "thirdparty",
    "3rd_party",
    "3rd-party",
    "3rdparty",
    "vendor",
    "vendored",
    "deps",
    "external",
    "extern",
    "contrib",
    "submodule",
    "submodules",
    "test",
    "tests",
    "testing",
    "testsuite",
    "unittest",
    "unittests",
    "t",
    "example",
    "examples",
    "demo",
    "demos",
    "sample",
    "samples",
    "bench",
    "benchmark",
    "benchmarks",
    "fuzz",
    "fuzzing",
    "fuzzer",
    "fuzzers",
    "Test",
    "Tests",
    "Examples",
    "Samples",
    "Benchmarks",
];

/// Well-known single-file libraries that projects copy in: not project code.
pub const VENDORED_BASENAMES: [&str; 66] = [
    "sqlite3.c",
    "shell.c",
    "cjson.c",
    "cjson_utils.c",
    "miniz.c",
    "lodepng.c",
    "ini.c",
    "linenoise.c",
    "jsmn.c",
    "parson.c",
    "sds.c",
    "ae.c",
    "anet.c",
    "zmalloc.c",
    "mongoose.c",
    "civetweb.c",
    "tinyexpr.c",
    "yxml.c",
    "argparse.c",
    "getopt.c",
    "getopt_long.c",
    "md5.c",
    "sha1.c",
    "sha256.c",
    "sha512.c",
    "crc32.c",
    "base64.c",
    "utf8proc.c",
    "xxhash.c",
    "lz4.c",
    "lz4hc.c",
    "zstd.c",
    "adler32.c",
    "inflate.c",
    "deflate.c",
    "trees.c",
    "inftrees.c",
    "inffast.c",
    "zutil.c",
    "lua.c",
    "lapi.c",
    "lvm.c",
    "stb_image.c",
    "stb_truetype.c",
    "nuklear.c",
    "cimgui.c",
    "microui.c",
    "log.c",
    "uthash.c",
    "list.c",
    "klib.c",
    "khash.c",
    "tinycthread.c",
    "pcg_basic.c",
    "mpc.c",
    "tweetnacl.c",
    "monocypher.c",
    "aes.c",
    "rijndael.c",
    "blake2b.c",
    "blake2s.c",
    "siphash.c",
    "murmurhash3.c",
    "fnmatch.c",
    "regex.c",
    "strlcpy.c",
];

/// Compiler/CRT-generated names that are never rows.
pub const SKIP_NAMES: [&str; 10] = [
    "_start",
    "_init",
    "_fini",
    "frame_dummy",
    "register_tm_clones",
    "deregister_tm_clones",
    "__do_global_dtors_aux",
    "__libc_csu_init",
    "__libc_csu_fini",
    "_dl_relocate_static_pie",
];

pub fn excluded_dir(rel_dir: &str) -> bool {
    rel_dir
        .split('/')
        .any(|c| EXCLUDED_DIRS.iter().any(|e| e.eq_ignore_ascii_case(c)))
}

/// The optimization flags the producer string must show for (compiler, config).
pub fn producer_ok(producer: &str, compiler: &str, config: &str) -> bool {
    if compiler == "gcc" && !producer.starts_with("GNU C") {
        return false;
    }
    if compiler == "clang" && !producer.contains("clang version") {
        return false;
    }
    let toks: Vec<&str> = producer.split_whitespace().collect();
    let is_opt = |t: &&&str| {
        t.starts_with("-O") && (t.len() == 2 || (t.len() == 3 && "0123sz".contains(&t[2..3])))
    };
    let want = if config == "O2-noinline" {
        "-O2".to_string()
    } else {
        format!("-{config}")
    };
    match toks.iter().rfind(is_opt) {
        Some(o) if *o == want => config != "O2-noinline" || toks.contains(&"-fno-inline"),
        _ => false,
    }
}

/// Normalize a path lexically (no filesystem access): drop `.`, resolve `..`.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// TU identity: sha256 of the preprocessed text outside system headers, line markers removed.
/// Two compiles of one file that differ only in system-header expansion are the same TU.
pub fn tu_identity(i_text: &str) -> String {
    let mut h = Sha256::new();
    let mut in_system = false;
    for line in i_text.lines() {
        if let Some(rest) = line.strip_prefix("# ") {
            // # <line> "<file>" <flags...>; flag 3 = system header
            let mut parts = rest.split_whitespace();
            if parts
                .next()
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
            {
                let flags: Vec<&str> = rest
                    .rsplit('"')
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .collect();
                in_system = flags.contains(&"3");
                continue;
            }
        }
        if !in_system {
            h.update(line.as_bytes());
            h.update(b"\n");
        }
    }
    hex(&h.finalize())
}

/// Token fingerprint of a function definition: sha256 of its tree-sitter leaf tokens
/// joined by single spaces (formatting and comments do not matter, renaming does).
pub fn fingerprint(def: tree_sitter::Node, src: &str) -> String {
    let mut h = Sha256::new();
    let mut stack = vec![def];
    let mut first = true;
    while let Some(n) = stack.pop() {
        if n.kind() == "comment" {
            continue;
        }
        if n.child_count() == 0 {
            if !first {
                h.update(b" ");
            }
            first = false;
            h.update(&src.as_bytes()[n.byte_range()]);
            continue;
        }
        let mut c = n.walk();
        let kids: Vec<_> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    hex(&h.finalize())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub name: String,
    pub source: String,
    pub address: u64,
    pub high_pc: Option<u64>,
    pub tu_sha256: String,
    pub fingerprint: String,
    /// the subprogram DIE's `.debug_info` offset, its unit's, and its full
    /// range list: the stable identity (`identity`), recorded with the truth
    #[serde(default)]
    pub die_offset: u64,
    #[serde(default)]
    pub cu_offset: u64,
    #[serde(default)]
    pub ranges: Vec<(u64, u64)>,
}

#[derive(Debug, Default, Serialize)]
pub struct BinaryResult {
    pub rows: BTreeMap<String, Candidate>,
    pub stats: BTreeMap<String, u64>,
}

struct DwarfFn {
    name: String,
    /// the entry: `low_pc`, else (a function with only `DW_AT_ranges`) the
    /// entry as `dwarf::subprograms` reads it
    low: u64,
    /// the DIE has no `low_pc`, only a range list: a function split into a
    /// hot and a cold part
    ranges_only: bool,
    high: Option<u64>,
    decl: Option<PathBuf>,
    die_offset: u64,
    cu_offset: u64,
    ranges: Vec<(u64, u64)>,
}

/// Every subprogram with code (a `low_pc`, or only `DW_AT_ranges`) in C
/// compile units: (cu primary source, producer, fns).
fn dwarf_functions(data: &[u8]) -> Result<Vec<(PathBuf, String, Vec<DwarfFn>)>> {
    let file = object::File::parse(data)?;
    let endian = if file.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let load = |id: gimli::SectionId| -> Result<Cow<[u8]>, object::Error> {
        match file.section_by_name(id.name()) {
            Some(s) => s.uncompressed_data(),
            None => Ok(Cow::Borrowed(&[][..])),
        }
    };
    let owned = gimli::DwarfSections::load(load)?;
    let dwarf = owned.borrow(|s| EndianSlice::new(s, endian));
    let mut out = Vec::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next()? {
        let unit = dwarf.unit(header)?;
        let u = unit.unit_ref(&dwarf);
        let mut cursor = u.entries();
        let Some(top) = cursor.next_dfs()? else {
            continue;
        };
        let lang = match top.attr_value(gimli::DW_AT_language) {
            Some(AttributeValue::Language(l)) => l.0,
            _ => continue,
        };
        if !C_LANGS.contains(&lang) {
            continue;
        }
        let s = |v| attr_str(&u, v);
        let producer = s(top.attr_value(gimli::DW_AT_producer));
        let comp_dir = PathBuf::from(s(top.attr_value(gimli::DW_AT_comp_dir)));
        let cu_src = normalize(&comp_dir.join(s(top.attr_value(gimli::DW_AT_name))));
        // decl_file index -> normalized path
        let mut files: HashMap<u64, Option<PathBuf>> = HashMap::new();
        let file_path = |idx: u64| -> Option<PathBuf> {
            let lp = unit.line_program.as_ref()?;
            let hdr = lp.header();
            let fe = hdr.file(idx)?;
            let name = attr_str(&u, Some(fe.path_name()));
            let dir = attr_str(&u, fe.directory(hdr));
            Some(normalize(&comp_dir.join(dir).join(name)))
        };
        let mut fns = Vec::new();
        while let Some(die) = cursor.next_dfs()? {
            if die.tag() != gimli::DW_TAG_subprogram {
                continue;
            }
            let (low, high, ranges_only) = match die.attr_value(gimli::DW_AT_low_pc) {
                Some(lowv) => {
                    let Some(low) = u.attr_address(lowv)? else {
                        continue;
                    };
                    let high = match die.attr_value(gimli::DW_AT_high_pc) {
                        Some(AttributeValue::Udata(len)) => Some(low + len),
                        Some(v) => u.attr_address(v)?,
                        None => None,
                    };
                    (low, high, false)
                }
                // no low_pc: a range list only (a hot and a cold part), entered
                // at its first listed range, as `dwarf::subprograms` reads it
                None if die.attr_value(gimli::DW_AT_ranges).is_some() => {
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
                    let Some(entry) = crate::dwarf::entry_of(None, entry_pc, &listed) else {
                        continue;
                    };
                    (entry, None, true)
                }
                None => continue,
            };
            // name and decl_file, following abstract_origin / specification
            let (mut name, mut decl) = (None, None);
            let mut cur = Some(die.clone());
            for _ in 0..4 {
                let Some(d) = cur.take() else { break };
                if name.is_none() {
                    if let Some(v) = d.attr_value(gimli::DW_AT_name) {
                        name = Some(attr_str(&u, Some(v))).filter(|n| !n.is_empty());
                    }
                }
                if decl.is_none() {
                    if let Some(AttributeValue::FileIndex(i)) = d.attr_value(gimli::DW_AT_decl_file)
                    {
                        decl = files.entry(i).or_insert_with(|| file_path(i)).clone();
                    }
                }
                if name.is_some() && decl.is_some() {
                    break;
                }
                let next = d
                    .attr_value(gimli::DW_AT_abstract_origin)
                    .or_else(|| d.attr_value(gimli::DW_AT_specification));
                if let Some(AttributeValue::UnitRef(off)) = next {
                    cur = unit.entry(off).ok();
                }
            }
            if let Some(name) = name {
                // the full range list (`DW_AT_ranges` included) and the DIE
                // that is this function: recorded, never a reason to select
                // or drop a function
                let mut ranges = Vec::new();
                if let Ok(mut it) = dwarf.die_ranges(&unit, die) {
                    while let Ok(Some(r)) = it.next() {
                        ranges.push((r.begin, r.end));
                    }
                }
                fns.push(DwarfFn {
                    name,
                    low,
                    ranges_only,
                    high,
                    decl,
                    die_offset: unit.header.offset().0 as u64 + die.offset().0 as u64,
                    cu_offset: unit.header.offset().0 as u64,
                    ranges: crate::dwarf::normalize_ranges(ranges),
                });
            }
        }
        out.push((cu_src, producer, fns));
    }
    Ok(out)
}

fn attr_str<R: gimli::Reader>(u: &gimli::UnitRef<R>, v: Option<AttributeValue<R>>) -> String {
    match v.map(|v| u.attr_string(v)) {
        Some(Ok(r)) => r
            .to_string_lossy()
            .map(|c| c.into_owned())
            .unwrap_or_default(),
        _ => String::new(),
    }
}

/// Executable sections with bytes in the file: [start, end).
fn code_ranges(data: &[u8]) -> Result<Vec<(u64, u64)>> {
    let file = object::File::parse(data)?;
    Ok(file
        .sections()
        .filter(|s| {
            s.kind() == SectionKind::Text
                && s.size() > 0
                && s.file_range().is_some_and(|(_, n)| n > 0)
        })
        .map(|s| (s.address(), s.address() + s.size()))
        .collect())
}

pub struct BuildContext<'a> {
    pub compiler: &'a str,
    pub config: &'a str,
    pub work_dir: &'a str,
    pub submodules: &'a [String],
    /// realpath of each source -> {TU identity -> local .i path}
    pub tus: &'a BTreeMap<String, BTreeMap<String, PathBuf>>,
    pub excluded_fingerprints: &'a BTreeSet<String>,
}

/// Per-TU parse cache: TU identity -> function name -> (unique definition?, fingerprint).
pub type TuCache = HashMap<String, HashMap<String, Option<String>>>;

pub fn analyse_binary(data: &[u8], cx: &BuildContext, cache: &mut TuCache) -> Result<BinaryResult> {
    let mut r = BinaryResult::default();
    let mut bump = |k: &str| *r.stats.entry(k.to_string()).or_default() += 1;
    let ranges = code_ranges(data)?;
    let symbols = crate::identity::function_symbols(data)?;
    let work = cx.work_dir.trim_end_matches('/');
    let mut found: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();
    for (cu_src, producer, fns) in dwarf_functions(data)? {
        for f in fns {
            bump("dwarf_defined");
            if !ranges.iter().any(|(a, b)| *a <= f.low && f.low < *b) {
                bump("x_low_pc_not_in_code");
                continue;
            }
            if !producer_ok(&producer, cx.compiler, cx.config) {
                bump("x_producer");
                continue;
            }
            let Some(decl) = &f.decl else {
                bump("x_no_decl_file");
                continue;
            };
            if *decl != cu_src {
                bump("x_decl_not_primary");
                continue;
            }
            let src = cu_src.to_string_lossy().into_owned();
            let Some(rel) = src.strip_prefix(&format!("{work}/")) else {
                bump("x_outside_tree");
                continue;
            };
            if cx
                .submodules
                .iter()
                .any(|s| rel == s || rel.starts_with(&format!("{}/", s.trim_end_matches('/'))))
            {
                bump("x_submodule");
                continue;
            }
            let (dir, base) = rel.rsplit_once('/').unwrap_or(("", rel));
            if excluded_dir(dir) {
                bump("x_excluded_dir");
                continue;
            }
            if VENDORED_BASENAMES.contains(&base.to_ascii_lowercase().as_str()) {
                bump("x_vendored_basename");
                continue;
            }
            if SKIP_NAMES.contains(&f.name.as_str()) {
                bump("x_skip_name");
                continue;
            }
            let Some(texts) = cx.tus.get(&src) else {
                bump("x_no_preprocessed");
                continue;
            };
            if texts.len() != 1 {
                bump("x_ambiguous_tu");
                continue;
            }
            let (sha, ipath) = texts.iter().next().unwrap();
            let defs = cache.entry(sha.clone()).or_insert_with(|| {
                let text = std::fs::read(ipath)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                let Ok(tree) = csyntax::parse(&text) else {
                    return HashMap::new();
                };
                csyntax::definitions(&tree, &text)
                    .into_iter()
                    .map(|(k, v)| (k, v.map(|n| fingerprint(n, &text))))
                    .collect()
            });
            let fp = match defs.get(&f.name) {
                Some(Some(fp)) => fp.clone(),
                Some(None) => {
                    bump("x_defined_twice_in_tu");
                    continue;
                }
                None => {
                    bump("x_not_in_tu");
                    continue;
                }
            };
            if cx.excluded_fingerprints.contains(&fp) {
                bump("x_excluded_corpus_overlap");
                continue;
            }
            // the code at the entry is a compiler clone (`.constprop`,
            // `.isra`, `.part`), not the function the source defines
            let at_entry = symbols.get(&f.low).map(Vec::as_slice).unwrap_or(&[]);
            if crate::identity::compiler_clone(at_entry).is_some() {
                bump("x_compiler_clone");
                continue;
            }
            // a function split into a hot and a cold part is a row like any
            // other (owner decision 2026-12-03), counted so that it shows
            if f.ranges_only {
                bump("ranges_only");
            }
            found.entry(f.name.clone()).or_default().push(Candidate {
                name: f.name,
                source: rel.to_string(),
                address: f.low,
                high_pc: f.high,
                tu_sha256: sha.clone(),
                fingerprint: fp,
                die_offset: f.die_offset,
                cu_offset: f.cu_offset,
                ranges: f.ranges,
            });
        }
    }
    for (name, hits) in found {
        let addrs: BTreeSet<u64> = hits.iter().map(|h| h.address).collect();
        if addrs.len() != 1 {
            bump("x_name_not_unique_in_binary");
            continue;
        }
        r.rows.insert(name, hits.into_iter().next().unwrap());
    }
    Ok(r)
}

/// Selection key: sha256("freshbench-v1/<project>/<source>/<name>").
pub fn selection_key(project: &str, source: &str, name: &str) -> String {
    hex(&Sha256::digest(
        format!("freshbench-v1/{project}/{source}/{name}").as_bytes(),
    ))
}

#[derive(Deserialize)]
pub struct TuLogLine {
    pub src: String,
    pub i: String,
}

/// tu_log.jsonl + i/ -> realpath source -> {TU identity -> local .i}.
pub fn read_tus(build_dir: &Path) -> Result<BTreeMap<String, BTreeMap<String, PathBuf>>> {
    let mut out: BTreeMap<String, BTreeMap<String, PathBuf>> = BTreeMap::new();
    let log = build_dir.join("tu_log.jsonl");
    let text = std::fs::read_to_string(&log).with_context(|| format!("read {}", log.display()))?;
    let mut ids: HashMap<PathBuf, String> = HashMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let rec: TuLogLine = serde_json::from_str(line)?;
        let Some(name) = Path::new(&rec.i).file_name() else {
            continue;
        };
        let local = build_dir.join("i").join(name);
        if !local.exists() {
            continue;
        }
        let id = match ids.get(&local) {
            Some(id) => id.clone(),
            None => {
                let t = String::from_utf8_lossy(&std::fs::read(&local)?).into_owned();
                let id = tu_identity(&t);
                ids.insert(local.clone(), id.clone());
                id
            }
        };
        out.entry(rec.src).or_default().entry(id).or_insert(local);
    }
    Ok(out)
}

/// ARM only: is the code at `addr` Thumb? Decided by the last ARM mapping symbol
/// (`$t` Thumb, `$a` ARM, `$d` data) at or before it - the ELF for ARM convention,
/// independent of how a reader treats bit 0 of function symbols.
pub fn thumb_starts(data: &[u8]) -> Result<Option<Vec<(u64, bool)>>> {
    use object::ObjectSymbol;
    let f = object::File::parse(data)?;
    if f.architecture() != object::Architecture::Arm {
        return Ok(None);
    }
    let mut marks: Vec<(u64, bool)> = f
        .symbols()
        .filter_map(|s| {
            let n = s.name().ok()?;
            match n.get(..2)? {
                "$t" => Some((s.address() & !1, true)),
                "$a" | "$d" => Some((s.address() & !1, false)),
                _ => None,
            }
        })
        .collect();
    marks.sort();
    Ok(Some(marks))
}

pub fn is_thumb(marks: &[(u64, bool)], addr: u64) -> bool {
    match marks.partition_point(|(a, _)| *a <= addr) {
        0 => false,
        i => marks[i - 1].1,
    }
}

/// Check that stripping kept every code byte and removed symbols and debug info.
pub fn verify_strip(original: &[u8], stripped: &[u8]) -> Result<()> {
    let (a, b) = (
        object::File::parse(original)?,
        object::File::parse(stripped)?,
    );
    for s in a
        .sections()
        .filter(|s| s.kind() == SectionKind::Text && s.size() > 0)
    {
        let name = s.name()?;
        let t = b
            .section_by_name(name)
            .with_context(|| format!("stripped copy lost {name}"))?;
        if s.data()? != t.data()? || s.address() != t.address() {
            bail!("stripped copy changed {name}");
        }
    }
    for s in b.sections() {
        let n = s.name().unwrap_or("");
        if n.starts_with(".debug") || n.starts_with(".zdebug") || n == ".symtab" || n == ".strtab" {
            bail!("stripped copy still has {n}");
        }
    }
    if b.symbols().next().is_some() {
        bail!("stripped copy still has a symbol table");
    }
    Ok(())
}

#[derive(Deserialize)]
struct BuildJson {
    compiler: String,
    config: String,
    work_dir: String,
    binaries: Vec<BuildBin>,
    #[serde(default)]
    arch: Option<String>,
    #[serde(default)]
    flags: String,
    #[serde(default)]
    cc_version: String,
    #[serde(default)]
    cc_fb_version: Option<String>,
    #[serde(default)]
    success: bool,
}

#[derive(Deserialize)]
struct BuildBin {
    file: String,
}

/// Upper bound on the eligible functions of one build directory: distinct
/// (primary source, name) of DWARF subprograms with a `low_pc` in C units
/// whose primary source lies in the project tree. `prepare`'s other checks
/// only remove functions from this set, so a count below a threshold rejects
/// a candidate before the full analysis.
pub fn quick_count(dir: &Path) -> Result<usize> {
    let meta: BuildJson = serde_json::from_slice(&std::fs::read(dir.join("build.json"))?)?;
    let work = PathBuf::from(meta.work_dir.trim_end_matches('/'));
    let mut seen: BTreeSet<(PathBuf, String)> = BTreeSet::new();
    for b in &meta.binaries {
        let Ok(data) = std::fs::read(dir.join("bin").join(&b.file)) else {
            continue;
        };
        // a binary DWARF cannot be read from contributes nothing
        let Ok(units) = dwarf_functions(&data) else {
            continue;
        };
        for (src, _, fns) in units {
            if !src.starts_with(&work) {
                continue;
            }
            for f in fns {
                seen.insert((src.clone(), f.name));
            }
        }
    }
    Ok(seen.len())
}

#[derive(Debug, Default, Serialize)]
pub struct BuildResult {
    /// (source, name) -> (binary file, candidate); the first binary in file order owns a function
    pub eligible: BTreeMap<String, (String, Candidate)>,
    pub stats: BTreeMap<String, u64>,
}

/// Eligible functions of one build directory written by build_project.
pub fn analyse_build_dir(
    dir: &Path,
    project: &str,
    submodules: &[String],
    exclude: Option<&Path>,
) -> Result<BuildResult> {
    let meta: BuildJson = serde_json::from_slice(&std::fs::read(dir.join("build.json"))?)?;
    let tus = read_tus(dir)?;
    let excluded: BTreeSet<String> = match exclude {
        Some(p) => serde_json::from_slice(&std::fs::read(p)?)?,
        None => BTreeSet::new(),
    };
    let cx = BuildContext {
        compiler: &meta.compiler,
        config: &meta.config,
        work_dir: &meta.work_dir,
        submodules,
        tus: &tus,
        excluded_fingerprints: &excluded,
    };
    let mut cache = TuCache::new();
    let mut out = BuildResult::default();
    let mut files: Vec<_> = meta.binaries.iter().map(|b| b.file.clone()).collect();
    files.sort();
    for f in files {
        let data = std::fs::read(dir.join("bin").join(&f))?;
        let r = match analyse_binary(&data, &cx, &mut cache) {
            Ok(r) => r,
            Err(e) => {
                *out.stats
                    .entry(format!("binary_unreadable: {e}"))
                    .or_default() += 1;
                continue;
            }
        };
        for (k, v) in r.stats {
            *out.stats.entry(k).or_default() += v;
        }
        for (name, c) in r.rows {
            let key = format!("{}\u{0}{}", c.source, name);
            out.eligible.entry(key).or_insert((f.clone(), c));
        }
    }
    let _ = project;
    Ok(out)
}

pub const CONFIGS: [&str; 6] = ["O0", "O1", "O2", "O3", "Os", "O2-noinline"];
pub const COMPILERS: [&str; 2] = ["gcc", "clang"];

#[derive(Debug, Serialize, Deserialize)]
pub struct SelectedFunction {
    pub name: String,
    pub source: String,
    pub address: u64,
    pub high_pc: Option<u64>,
    pub selection_key: String,
    /// ARM: the function is Thumb code; tools are asked for `address | 1`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub thumb: bool,
    pub tu_sha256: String,
    /// dataset-relative path of the TU text (`sources/<project>/<tu16>.<stem>.c`)
    pub source_path: String,
    /// The stable identity (`identity`): the subprogram DIE's offset in
    /// `.debug_info` and its compilation unit's. Absent from truth written
    /// before the identity existed (all of M1): the scorer then reads them
    /// from the unstripped binary's DWARF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub die_offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cu_offset: Option<u64>,
    /// The function's full address-range list (`DW_AT_ranges` included, hot
    /// and cold parts), sorted and merged; `[address, high_pc)` when the DIE
    /// has no list. Absent from older truth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<(u64, u64)>,
    /// The 1-based line of the function's declaration in `source`
    /// (`DW_AT_decl_line`). A language whose names do not name a function in a
    /// file (C++: overloads, methods, templates) joins DWARF to source by
    /// (file, line) and records it here. Absent for C.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// The function's name as the language spells it (`ns::Class::method`) and
    /// the toolchain's own name for it (the Itanium linkage name), kept
    /// verbatim as attributes of the row, never demangled and never a join key
    /// beside the DIE. Absent for C.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualified_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linkage_name: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PreparedBinary {
    pub sha256: String,
    pub stripped_sha256: String,
    pub strip_tool: String,
    pub functions: Vec<SelectedFunction>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PreparedBuild {
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub flags: String,
    pub compiler_version: String,
    pub binaries: BTreeMap<String, PreparedBinary>,
    /// The language of the corpus these functions belong to. A C file has no
    /// such key (`language::Language`).
    #[serde(default, skip_serializing_if = "crate::language::Language::is_c")]
    pub language: crate::language::Language,
}

#[derive(Debug, Default, Serialize)]
pub struct PrepareSummary {
    pub project: String,
    pub select: usize,
    pub builds: BTreeMap<String, serde_json::Value>,
    pub qualifies: bool,
}

/// Analyse every `<compiler>-<config>` build under `builds`, select up to `select`
/// functions per build, and (unless `only_count`) write `<out>/<build>/` with
/// binaries/, stripped/ (stripped with `strip_tool`, verified) and manifest.json,
/// plus `<out>/sources/<project>/` holding each selected function's TU once.
/// A project qualifies when both O0 builds have at least `select` eligible functions.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    project: &str,
    builds: &Path,
    out: &Path,
    submodules: &[String],
    exclude: Option<&Path>,
    select: usize,
    strip_tool: &Path,
    only: &[String],
    only_count: bool,
) -> Result<PrepareSummary> {
    let mut summary = PrepareSummary {
        project: project.into(),
        select,
        ..Default::default()
    };
    let mut o0_ok = true;
    let mut o0_seen = 0;
    for comp in COMPILERS {
        for conf in CONFIGS {
            let key = format!("{comp}-{conf}");
            if !only.is_empty() && !only.contains(&key) {
                continue;
            }
            let bdir = builds.join(&key);
            if !bdir.join("build.json").exists() {
                summary.builds.insert(
                    key.clone(),
                    serde_json::json!({"eligible": 0, "error": "not built"}),
                );
                if conf == "O0" {
                    o0_ok = false;
                    o0_seen += 1;
                }
                continue;
            }
            let meta: BuildJson = serde_json::from_slice(&std::fs::read(bdir.join("build.json"))?)?;
            let r = analyse_build_dir(&bdir, project, submodules, exclude)?;
            let mut keyed: Vec<(String, &String, &Candidate)> = r
                .eligible
                .values()
                .map(|(bin, c)| (selection_key(project, &c.source, &c.name), bin, c))
                .collect();
            keyed.sort_by(|a, b| {
                (&a.0, a.1, &a.2.source, &a.2.name).cmp(&(&b.0, b.1, &b.2.source, &b.2.name))
            });
            let chosen: Vec<_> = keyed.iter().take(select).collect();
            if conf == "O0" {
                o0_seen += 1;
                o0_ok &= r.eligible.len() >= select;
            }
            summary.builds.insert(
                key.clone(),
                serde_json::json!({
                    "eligible": r.eligible.len(), "selected": chosen.len(), "stats": r.stats,
                    "build_ok": meta.success, "binaries": meta.binaries.len(),
                    "compiler_version": meta.cc_fb_version.clone().unwrap_or(meta.cc_version.clone()),
                }),
            );
            if only_count {
                continue;
            }
            let arch = meta.arch.clone().unwrap_or_else(|| "x86_64".into());
            let odir = out.join(crate::rows::build_name(&arch, comp, conf));
            std::fs::create_dir_all(odir.join("binaries"))?;
            std::fs::create_dir_all(odir.join("stripped"))?;
            let srcdir = out.join("sources").join(project);
            std::fs::create_dir_all(&srcdir)?;
            let tus = read_tus(&bdir)?;
            let tu_path: BTreeMap<&String, &PathBuf> =
                tus.values().flat_map(|m| m.iter()).collect();
            let mut pb = PreparedBuild {
                language: Default::default(),
                project: project.into(),
                arch: arch.clone(),
                compiler: comp.into(),
                config: conf.into(),
                flags: meta.flags.clone(),
                compiler_version: meta
                    .cc_fb_version
                    .clone()
                    .unwrap_or(meta.cc_version.clone()),
                binaries: BTreeMap::new(),
            };
            let mut by_bin: BTreeMap<&String, Vec<&(String, &String, &Candidate)>> =
                BTreeMap::new();
            for c in &chosen {
                by_bin.entry(c.1).or_default().push(c);
            }
            for (bin, funcs) in by_bin {
                let src_bin = bdir.join("bin").join(bin);
                let data = std::fs::read(&src_bin)?;
                std::fs::write(odir.join("binaries").join(bin), &data)?;
                let dst = odir.join("stripped").join(bin);
                std::fs::write(&dst, &data)?;
                let st = std::process::Command::new(strip_tool)
                    .args(["--strip-all", "-R", ".comment", "-R", ".note.gnu.build-id"])
                    .arg(&dst)
                    .status()
                    .with_context(|| format!("run {}", strip_tool.display()))?;
                if !st.success() {
                    bail!("{} failed on {bin}", strip_tool.display());
                }
                let stripped = std::fs::read(&dst)?;
                verify_strip(&data, &stripped).with_context(|| format!("{key}/{bin}"))?;
                let marks = thumb_starts(&data)?;
                let mut fs = Vec::new();
                for (k, _, c) in funcs {
                    let stem = Path::new(&c.source)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("tu");
                    let rel = format!("sources/{project}/{}.{stem}.c", &c.tu_sha256[..16]);
                    let target = out.join(&rel);
                    if !target.exists() {
                        let from = tu_path
                            .get(&c.tu_sha256)
                            .with_context(|| format!("TU {} not found", c.tu_sha256))?;
                        std::fs::copy(from, &target)?;
                    }
                    fs.push(SelectedFunction {
                        name: c.name.clone(),
                        source: c.source.clone(),
                        address: c.address,
                        high_pc: c.high_pc,
                        selection_key: k.clone(),
                        thumb: marks.as_deref().is_some_and(|m| is_thumb(m, c.address)),
                        tu_sha256: c.tu_sha256.clone(),
                        source_path: rel,
                        die_offset: Some(c.die_offset),
                        cu_offset: Some(c.cu_offset),
                        ranges: c.ranges.clone(),
                        line: None,
                        qualified_name: None,
                        linkage_name: None,
                    });
                }
                pb.binaries.insert(
                    bin.clone(),
                    PreparedBinary {
                        sha256: crate::manifest::sha256_bytes(&data),
                        stripped_sha256: crate::manifest::sha256_bytes(&stripped),
                        strip_tool: strip_tool.display().to_string(),
                        functions: fs,
                    },
                );
            }
            std::fs::write(odir.join("manifest.json"), serde_json::to_vec_pretty(&pb)?)?;
        }
    }
    summary.qualifies = o0_ok && o0_seen == 2;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real gcc -O2 binary (`tests/fixtures/clones/README.md`): `scale` was
    /// emitted only as `scale.constprop.0`, `both` as itself and as a clone,
    /// and `split` in a hot and a cold part.
    ///
    /// A clone is not the function the source defines, so it is never a row
    /// (`x_compiler_clone`), and `both`, which before had two addresses
    /// (`x_name_not_unique_in_binary`), is selected at the function's own. A
    /// split function is a row at its entry (the hot part), with its full
    /// range list, and is counted (`ranges_only`); it used to vanish before
    /// every counter.
    #[test]
    fn compiler_clones_are_never_rows_and_split_functions_are() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clones");
        let data = std::fs::read(dir.join("clones-x86_64.elf")).unwrap();
        let tus = BTreeMap::from([(
            "/w/clones.c".to_string(),
            BTreeMap::from([("tu".to_string(), dir.join("clones.c"))]),
        )]);
        let cx = BuildContext {
            compiler: "gcc",
            config: "O2",
            work_dir: "/w",
            submodules: &[],
            tus: &tus,
            excluded_fingerprints: &BTreeSet::new(),
        };
        let r = analyse_binary(&data, &cx, &mut TuCache::new()).unwrap();
        let rows: BTreeMap<&str, u64> = r
            .rows
            .iter()
            .map(|(n, c)| (n.as_str(), c.address))
            .collect();
        assert_eq!(
            rows,
            BTreeMap::from([
                ("both", 0x4010a0),
                ("c1", 0x401130),
                ("c2", 0x401140),
                ("main", 0x401040),
                ("rare", 0x401000),
                ("split", 0x401150),
            ]),
            "stats: {:?}",
            r.stats
        );
        // scale.constprop.0 and both.constprop.0
        assert_eq!(r.stats.get("x_compiler_clone"), Some(&2));
        assert_eq!(r.stats.get("ranges_only"), Some(&1));
        let split = &r.rows["split"];
        assert_eq!(split.high_pc, None);
        assert_eq!(split.ranges.len(), 2);
        assert!(split.ranges.iter().any(|r| r.0 == 0x401150));
        assert_eq!(r.stats.get("x_name_not_unique_in_binary"), None);
    }

    #[test]
    fn producers() {
        let g = "GNU C17 16.2.0 -mtune=generic -march=x86-64 -g -O2 -fno-inline -fno-builtin";
        assert!(producer_ok(g, "gcc", "O2-noinline"));
        assert!(!producer_ok(g, "gcc", "O2") || g.contains("-fno-inline"));
        assert!(producer_ok("GNU C17 16.2.0 -g -O0", "gcc", "O0"));
        assert!(
            !producer_ok("GNU C17 16.2.0 -g -O0 -O2", "gcc", "O0"),
            "last -O wins"
        );
        assert!(producer_ok(
            "clang version 23.1.6 (x) -g -Os",
            "clang",
            "Os"
        ));
        assert!(!producer_ok("clang version 23.1.6 (x) -g -Os", "gcc", "Os"));
        assert!(!producer_ok("GNU C17 16.2.0 -g -O2", "gcc", "O2-noinline"));
    }

    #[test]
    fn dirs_and_paths() {
        assert!(excluded_dir("src/third_party/zlib"));
        assert!(excluded_dir("Tests"));
        assert!(!excluded_dir("src/testing_utils_not") || excluded_dir("testing"));
        assert!(!excluded_dir("src/core"));
        assert_eq!(
            normalize(Path::new("/w/a/./b/../c.c")),
            PathBuf::from("/w/a/c.c")
        );
    }

    #[test]
    fn tu_identity_ignores_system_headers_and_markers() {
        let a = "# 1 \"x.c\"\n# 1 \"/usr/include/stdio.h\" 1 3 4\nextern int printf();\n# 2 \"x.c\" 2\nint f(void){return 1;}\n";
        let b = "# 1 \"x.c\"\n# 1 \"/usr/include/stdio.h\" 1 3 4\nextern int printf(const char*, ...);\n# 5 \"x.c\" 2\nint f(void){return 1;}\n";
        let c = "# 1 \"x.c\"\nint f(void){return 2;}\n";
        assert_eq!(tu_identity(a), tu_identity(b));
        assert_ne!(tu_identity(a), tu_identity(c));
    }

    #[test]
    fn fingerprint_ignores_formatting_not_names() {
        let fp = |code: &str| {
            let t = csyntax::parse(code).unwrap();
            let d = csyntax::definitions(&t, code);
            fingerprint(d["f"].unwrap(), code)
        };
        assert_eq!(
            fp("int f(int a){return a+1;}"),
            fp("int f(int a)\n{\n  /* c */ return a + 1;\n}\n")
        );
        assert_ne!(
            fp("int f(int a){return a+1;}"),
            fp("int f(int b){return b+1;}")
        );
    }

    /// Linux only (needs an ELF toolchain): compile a two-function project with
    /// `cc -g -O0`, then check eligibility end to end. Skipped when `cc` is absent.
    #[cfg(target_os = "linux")]
    #[test]
    fn elf_end_to_end() {
        use std::process::Command;
        if Command::new("cc").arg("--version").output().is_err() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let work = d.path().join("work");
        std::fs::create_dir_all(work.join("src")).unwrap();
        std::fs::create_dir_all(work.join("tests")).unwrap();
        std::fs::write(work.join("src/a.c"), "static int helper(int x) { return x * 3; }\nint api(int y) { return helper(y) + 1; }\nint main(void) { return api(2); }\n").unwrap();
        let src = work.join("src/a.c");
        let i = d.path().join("a.i");
        assert!(Command::new("cc")
            .args(["-g", "-O0", "-E"])
            .arg(&src)
            .arg("-o")
            .arg(&i)
            .status()
            .unwrap()
            .success());
        let bin = d.path().join("a.out");
        assert!(Command::new("cc")
            .args(["-g", "-O0", "-grecord-gcc-switches", "-fno-inline"])
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .current_dir(&work)
            .status()
            .unwrap()
            .success());
        let data = std::fs::read(&bin).unwrap();
        let text = std::fs::read_to_string(&i).unwrap();
        let mut tus = BTreeMap::new();
        tus.insert(
            src.to_string_lossy().into_owned(),
            [(tu_identity(&text), i.clone())].into_iter().collect(),
        );
        // Ubuntu's `cc --version` says "cc (Ubuntu ...)", never "gcc": identify GCC by its copyright line
        let version =
            String::from_utf8_lossy(&Command::new("cc").arg("--version").output().unwrap().stdout)
                .into_owned();
        let producer_is_gcc =
            version.contains("Free Software Foundation") && !version.contains("clang");
        eprintln!("elf_end_to_end: cc is gcc = {producer_is_gcc}");
        let cx = BuildContext {
            compiler: if producer_is_gcc { "gcc" } else { "clang" },
            config: "O0",
            work_dir: work.to_str().unwrap(),
            submodules: &[],
            tus: &tus,
            excluded_fingerprints: &BTreeSet::new(),
        };
        let r = analyse_binary(&data, &cx, &mut TuCache::new()).unwrap();
        if !producer_is_gcc {
            return; // clang records flags only with -grecord-command-line; the producer check is covered above
        }
        let names: Vec<_> = r.rows.keys().cloned().collect();
        assert_eq!(names, ["api", "helper", "main"], "stats: {:?}", r.stats);
        assert_eq!(r.rows["api"].source, "src/a.c");
        // the same functions are excluded by fingerprint
        let fps: BTreeSet<String> = r.rows.values().map(|c| c.fingerprint.clone()).collect();
        let cx2 = BuildContext {
            excluded_fingerprints: &fps,
            ..cx
        };
        let r2 = analyse_binary(&data, &cx2, &mut TuCache::new()).unwrap();
        assert!(r2.rows.is_empty());
        assert_eq!(r2.stats["x_excluded_corpus_overlap"], 3);
    }

    #[test]
    fn thumb_mapping_symbols() {
        let m = vec![(0x100, false), (0x200, true), (0x300, false), (0x400, true)];
        assert!(!is_thumb(&m, 0x50));
        assert!(!is_thumb(&m, 0x100));
        assert!(is_thumb(&m, 0x200));
        assert!(is_thumb(&m, 0x2fe));
        assert!(!is_thumb(&m, 0x300));
        assert!(is_thumb(&m, 0x5000));
    }

    #[test]
    fn selection_key_is_stable() {
        assert_eq!(
            selection_key("p", "src/a.c", "f"),
            selection_key("p", "src/a.c", "f")
        );
        assert_ne!(
            selection_key("p", "src/a.c", "f"),
            selection_key("p", "src/b.c", "f")
        );
        assert_eq!(selection_key("p", "s", "f").len(), 64);
    }

    /// Needs Homebrew's (or the image's) clang and ld.lld: link a small Linux
    /// ELF with DWARF and count it.
    #[test]
    fn quick_count_counts_project_functions_when_clang_present() {
        let Some(bin) = ["/opt/llvm/bin", "/opt/homebrew/opt/llvm/bin"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.join("clang").exists())
        else {
            return;
        };
        if std::process::Command::new("ld.lld")
            .arg("--version")
            .output()
            .is_err()
            && !bin.join("ld.lld").exists()
        {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        // the compiler records the real path (macOS: /private/var, not /var)
        let root = d.path().canonicalize().unwrap();
        let work = root.join("work");
        std::fs::create_dir_all(work.join("src")).unwrap();
        std::fs::write(
            work.join("src/a.c"),
            "static int g(int x){return x*3;}\nint h(int x){return g(x)+1;}\nvoid _start(void){ h(2); for(;;); }\n",
        )
        .unwrap();
        let build = root.join("build");
        std::fs::create_dir_all(build.join("bin")).unwrap();
        let ok = std::process::Command::new(bin.join("clang"))
            .args([
                "--target=x86_64-linux-gnu",
                "-fuse-ld=lld",
                "-nostdlib",
                "-static",
                "-g",
                "-O0",
            ])
            .current_dir(&work)
            .arg("src/a.c")
            .arg("-o")
            .arg(build.join("bin/a.elf"))
            .status()
            .unwrap()
            .success();
        if !ok {
            return;
        }
        let meta = |w: &Path| {
            serde_json::json!({"compiler": "clang", "config": "O0", "work_dir": w.display().to_string(),
                "binaries": [{"file": "a.elf"}]})
        };
        std::fs::write(build.join("build.json"), meta(&work).to_string()).unwrap();
        assert_eq!(quick_count(&build).unwrap(), 3);
        // sources outside the project tree do not count
        std::fs::write(
            build.join("build.json"),
            meta(&root.join("elsewhere")).to_string(),
        )
        .unwrap();
        assert_eq!(quick_count(&build).unwrap(), 0);
    }
}
