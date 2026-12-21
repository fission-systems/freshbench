//! Rust corpus preparation from compiler-input-recorded, externally pinned
//! raw builds. Independent of decompiler output; qualification is diagnostic.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

use anyhow::{ensure, Context, Result};
use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection};
use serde::{Deserialize, Serialize};
use syn::visit::Visit;

use super::{rust_abi, rust_cfg, rust_mir};
use crate::manifest::{self, sha256_bytes};
use crate::prepare::{PreparedBinary, PreparedBuild, SelectedFunction};
use crate::{dataset, language::Language};

const RULE: &[u8] = include_bytes!("../../../../selection/m2-rust/rule.json");
const PRODUCER: &str = "clang LLVM (rustc version 1.100.1 (20ddd0171 2026-11-25))";

#[derive(Deserialize)]
struct Build {
    input_schema: u32,
    language: String,
    compiler: String,
    arch: String,
    config: String,
    flags: String,
    rustflags: String,
    linker: String,
    linker_sha256: String,
    linker_version: String,
    diagnostic_linker: bool,
    fixed_args: String,
    target: String,
    rustc_version: String,
    cargo_version: String,
    success: bool,
    work_dir: String,
    cargo_lock_sha256: String,
    vendor_sha256: String,
    cargo_config_sha256: String,
    profile: BTreeMap<String, String>,
    binaries: Vec<Binary>,
    mir_reference: Capture,
}
#[derive(Deserialize)]
struct Binary {
    file: String,
    sha256: String,
    size: u64,
}
#[derive(Deserialize)]
struct Capture {
    opt_level: String,
    status: String,
    missing_binary_targets: Vec<String>,
    cargo_metadata_sha256: String,
    records: Vec<Index>,
}
#[derive(Deserialize)]
struct Index {
    path: String,
    sha256: String,
    mir_sha256: String,
}
#[derive(Deserialize)]
struct Record {
    source: String,
    source_sha256: String,
    manifest: String,
    manifest_sha256: String,
    crate_types: Vec<String>,
    binary_target: Option<String>,
    target: String,
    rustc_version: String,
    cargo_lock_sha256: String,
    project_inputs: BTreeMap<String, String>,
    mir_sha256: String,
    span_sha256: String,
    dep_info_sha256: String,
    span_dep_sha256: String,
    rustc_args: Vec<String>,
    reference_args: Vec<String>,
    span_args: Vec<String>,
}

/// Full compiler output and source inputs for one captured invocation.
#[derive(Serialize, Deserialize)]
pub struct Reference {
    version: String,
    work_dir: String,
    crate_root: String,
    record_sha256: String,
    mir: String,
    spans: String,
    sources: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Decl {
    name: String,
    line: u32,
    end: u32,
}
#[derive(Default)]
struct Decls(Vec<Decl>);
impl Decls {
    fn add(&mut self, sig: &syn::Signature) {
        use syn::spanned::Spanned;
        let line = sig.fn_token.span.start().line as u32;
        self.0.push(Decl {
            name: sig.ident.to_string(),
            line,
            end: sig.span().end().line as u32,
        });
    }
}
impl<'ast> Visit<'ast> for Decls {
    fn visit_item_fn(&mut self, f: &'ast syn::ItemFn) {
        self.add(&f.sig);
        syn::visit::visit_item_fn(self, f);
    }
    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        self.add(&f.sig);
        syn::visit::visit_impl_item_fn(self, f);
    }
    fn visit_trait_item_fn(&mut self, f: &'ast syn::TraitItemFn) {
        if f.default.is_some() {
            self.add(&f.sig);
            syn::visit::visit_trait_item_fn(self, f);
        }
    }
}

fn safe_rel(s: &str) -> bool {
    !s.is_empty()
        && !s.contains('\\')
        && !s.contains('\n')
        && Path::new(s)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}
fn filename(s: &str) -> bool {
    safe_rel(s) && !s.contains('/')
}
fn project_path(work: &str, path: &str) -> Option<String> {
    let p = Path::new(path);
    let p = if p.is_absolute() {
        p.strip_prefix(work).ok()?
    } else {
        p
    };
    let s = crate::prepare::normalize(p).to_str()?.to_owned();
    (safe_rel(&s) && !s.starts_with("vendor/") && !crate::prepare::excluded_dir(&s)).then_some(s)
}
fn leaf(name: &str) -> &str {
    // MIR impl paths contain angle brackets at the start; the final segment
    // is the source function name. DWARF generic arguments are diagnostic.
    name.rsplit("::")
        .next()
        .unwrap_or(name)
        .split('<')
        .next()
        .unwrap_or(name)
}
fn dwarf_leaf(name: &str) -> &str {
    // DW_AT_name in the pinned rustc is unqualified, e.g. f<foo::Bar>.
    name.split('<').next().unwrap_or(name)
}
fn span_site(s: &str, work: &str) -> Option<(String, u32)> {
    let (start, _) = s.rsplit_once(": ")?;
    let (file_line, _) = start.rsplit_once(':')?;
    let (file, line) = file_line.rsplit_once(':')?;
    Some((project_path(work, file)?, line.parse().ok()?))
}

struct Parsed {
    bodies: Vec<rust_mir::Body>,
    spans: BTreeMap<String, Option<(String, u32)>>,
    declarations: BTreeMap<String, Vec<Decl>>,
}

impl Reference {
    fn parse(&self) -> Result<Parsed> {
        let bodies = rust_mir::parse(&self.mir, &self.version).map_err(anyhow::Error::msg)?;
        // Verify every non-comment line of the diagnostic replay is the
        // ordinary replay's exact line, with at most an appended comment.
        // Enabling compiler-internal span diagnostics must not change MIR.
        let meaningful = |l: &&str| !l.trim().is_empty() && !l.trim_start().starts_with("//");
        let plain = self.mir.lines().filter(meaningful).collect::<Vec<_>>();
        let spanned = self.spans.lines().filter(meaningful).collect::<Vec<_>>();
        ensure!(
            plain.len() == spanned.len()
                && plain.iter().zip(spanned).all(|(a, b)| {
                    let a = a.trim_end();
                    let b = b.trim_end();
                    a == b
                        || b.strip_prefix(a)
                            .is_some_and(|s| s.starts_with(' ') && s.trim_start().starts_with("//"))
                }),
            "span replay changed MIR content"
        );
        // Exact ordered headers, excluding CTFE duplicates; a second replay
        // cannot silently add or substitute a reference function.
        let expected: Vec<_> = bodies
            .iter()
            .filter(|b| b.kind == rust_mir::BodyKind::Function)
            .map(|b| b.signature.as_str())
            .collect();
        let mut headers = Vec::new();
        let mut spans = BTreeMap::new();
        let mut current = None;
        let mut ctfe = false;
        for l in self.spans.lines() {
            if l == "// MIR FOR CTFE" {
                ctfe = true;
            } else if l.starts_with("fn ") {
                if ctfe {
                    ctfe = false;
                    current = None;
                } else {
                    headers.push(l);
                    current = Some(l);
                    ensure!(
                        spans.insert(l.to_owned(), None).is_none(),
                        "duplicate span body"
                    );
                }
            } else if l == "}" {
                current = None;
            } else if let Some(h) = current {
                if l.trim_start().starts_with("let mut _0:") {
                    if let Some((_, span)) = l.split_once("// return place in scope 0 at ") {
                        spans.insert(h.to_owned(), span_site(span, &self.work_dir));
                    }
                }
            }
        }
        ensure!(
            headers == expected,
            "MIR and source-span replay headers differ"
        );
        let mut declarations = BTreeMap::new();
        for (path, text) in &self.sources {
            // If the syntax is not understood, no source identity is invented.
            if let Ok(file) = syn::parse_file(text) {
                let mut v = Decls::default();
                v.visit_file(&file);
                declarations.insert(path.clone(), v.0);
            }
        }
        Ok(Parsed {
            bodies,
            spans,
            declarations,
        })
    }
}
impl Parsed {
    fn find(&self, source: &str, line: u32, name: &str) -> Result<&rust_mir::Body, &'static str> {
        if name.contains("{closure") || name.contains("{{closure") {
            return Err("closure");
        }
        let name = dwarf_leaf(name);
        let mut decls = self
            .declarations
            .get(source)
            .ok_or("missing_source")?
            .iter()
            .filter(|d| d.line == line && d.name == name);
        let d = decls.next().ok_or("generated_or_unmapped_declaration")?;
        if decls.next().is_some() {
            return Err("ambiguous_declaration");
        }
        let mut bodies = self.bodies.iter().filter(|b| {
            b.kind == rust_mir::BodyKind::Function
                && !b.name.contains("::{closure#")
                && leaf(&b.name) == name
                && self
                    .spans
                    .get(&b.signature)
                    .and_then(Option::as_ref)
                    .is_some_and(|(p, l)| p == source && *l >= d.line && *l <= d.end)
        });
        let b = bodies.next().ok_or("missing_mir_source_span")?;
        if bodies.next().is_some() {
            return Err("ambiguous_mir");
        }
        Ok(b)
    }
}

/// The refusal reason recorded for a function whose reference graph is not
/// built. An async fn is named apart: it is a whole class of source functions,
/// not an unsupported MIR shape.
fn cfg_refusal(e: rust_cfg::Ineligible) -> &'static str {
    match e {
        rust_cfg::Ineligible::CoroutineFunction => "coroutine_function",
        _ => "unsupported_cfg",
    }
}

/// Reuse the same builder for prepare and the existing language truth seam.
pub fn tu_truth(root: &Path, sp: &str, ts: &[&dataset::Target]) -> dataset::TuTruth {
    let mut out = dataset::TuTruth {
        labels_fp: dataset::labels_fingerprint(&BTreeMap::new()),
        ..Default::default()
    };
    let r = std::fs::read(root.join(sp))
        .ok()
        .and_then(|b| serde_json::from_slice::<Reference>(&b).ok());
    let parsed = r.as_ref().and_then(|r| r.parse().ok());
    for t in ts {
        let source = (|| {
            let r = r.as_ref()?;
            let b = parsed
                .as_ref()?
                .find(&t.source, t.line?, t.qualified_name.as_deref()?)
                .ok()?;
            let graph = rust_cfg::build(rust_cfg::SourceAssociation::Unique(b)).ok()?;
            let fp = sha256_bytes(
                &serde_json::to_vec(&(&r.record_sha256, &t.source, t.line, &b.signature, &r.mir))
                    .ok()?,
            );
            Some((graph, crate::csyntax::Features::default(), fp))
        })();
        out.src.insert(t.key.function.clone(), source);
    }
    out
}

#[derive(Clone)]
struct Site {
    source: String,
    line: u32,
    crate_root: String,
}
fn sites(data: &[u8], work: &str) -> Result<(BTreeMap<u64, Site>, u64)> {
    let obj = object::File::parse(data)?;
    let owned = gimli::DwarfSections::load(|id| {
        obj.section_by_name(id.name())
            .map(|s| s.uncompressed_data())
            .unwrap_or(Ok(std::borrow::Cow::Borrowed(&[])))
    })?;
    let dwarf = owned.borrow(|s| EndianSlice::new(s, RunTimeEndian::Little));
    let mut out = BTreeMap::new();
    let mut inlined = 0;
    let mut headers = dwarf.units();
    while let Some(h) = headers.next()? {
        let unit = dwarf.unit(h)?;
        let u = unit.unit_ref(&dwarf);
        let cu = unit.header.offset().0 as u64;
        let attr =
            |v| -> Option<String> { Some(u.attr_string(v?).ok()?.to_string_lossy().into_owned()) };
        let mut cursor = unit.entries();
        let Some(root) = cursor.next_dfs()? else {
            continue;
        };
        if root.attr_value(gimli::DW_AT_language)
            != Some(AttributeValue::Language(gimli::DW_LANG_Rust))
            || attr(root.attr_value(gimli::DW_AT_producer)).as_deref() != Some(PRODUCER)
        {
            continue;
        }
        let dir = attr(root.attr_value(gimli::DW_AT_comp_dir)).unwrap_or_default();
        let Some(cu_name) = attr(root.attr_value(gimli::DW_AT_name)) else {
            continue;
        };
        let Some((cu_path, _)) = cu_name.split_once("/@/") else {
            continue;
        };
        let Some(crate_root) = project_path(work, &Path::new(&dir).join(cu_path).to_string_lossy())
        else {
            continue;
        };
        let Some(lp) = unit.line_program.as_ref() else {
            continue;
        };
        let header = lp.header();
        while let Some(d) = cursor.next_dfs()? {
            if d.tag() == gimli::DW_TAG_inlined_subroutine {
                inlined += 1;
            }
            if d.tag() != gimli::DW_TAG_subprogram
                || d.attr_value(gimli::DW_AT_abstract_origin).is_some()
                || d.attr_value(gimli::DW_AT_artificial) == Some(AttributeValue::Flag(true))
            {
                continue;
            }
            // rustc emits method declarations in their type DIE and a
            // concrete definition that references that exact declaration.
            // Follow only a direct same-CU specification; never inline
            // origins or recursive/cross-unit guesses.
            let declaration = match d.attr_value(gimli::DW_AT_specification) {
                None => None,
                Some(AttributeValue::UnitRef(o)) => {
                    let decl = unit.entry(o)?;
                    if decl.tag() != gimli::DW_TAG_subprogram
                        || decl.attr_value(gimli::DW_AT_declaration)
                            != Some(AttributeValue::Flag(true))
                        || decl.attr_value(gimli::DW_AT_abstract_origin).is_some()
                        || decl.attr_value(gimli::DW_AT_specification).is_some()
                        || decl.attr_value(gimli::DW_AT_artificial)
                            == Some(AttributeValue::Flag(true))
                    {
                        continue;
                    }
                    if [
                        gimli::DW_AT_decl_file,
                        gimli::DW_AT_decl_line,
                        gimli::DW_AT_name,
                    ]
                    .iter()
                    .any(|a| d.attr_value(*a).is_some() && d.attr_value(*a) != decl.attr_value(*a))
                    {
                        continue;
                    }
                    Some(decl)
                }
                _ => continue,
            };
            let site = declaration.as_ref().unwrap_or(d);
            let Some(AttributeValue::FileIndex(i)) = site.attr_value(gimli::DW_AT_decl_file) else {
                continue;
            };
            let Some(line) = site
                .attr_value(gimli::DW_AT_decl_line)
                .and_then(|v| v.udata_value())
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
            else {
                continue;
            };
            let Some(f) = header.file(i) else { continue };
            let Some(name) = attr(Some(f.path_name())) else {
                continue;
            };
            let folder = attr(f.directory(header)).unwrap_or_default();
            let absolute = Path::new(&dir).join(folder).join(name);
            let Some(source) = project_path(work, &absolute.to_string_lossy()) else {
                continue;
            };
            out.insert(
                cu + d.offset().0 as u64,
                Site {
                    source,
                    line,
                    crate_root: crate_root.clone(),
                },
            );
        }
    }
    Ok((out, inlined))
}

fn pinned(v: &str) -> bool {
    v.lines()
        .any(|l| l == format!("release: {}", rust_mir::RELEASE))
        && v.lines()
            .any(|l| l == format!("commit-hash: {}", rust_mir::COMMIT))
}
fn build_valid(b: &Build, build: &str) -> Result<()> {
    let opt = match b.config.as_str() {
        "O0" => "0",
        "O2" => "2",
        "Os" => "s",
        _ => "",
    };
    let expected = BTreeMap::from([
        ("OPT_LEVEL", opt),
        ("CODEGEN_UNITS", "1"),
        ("LTO", "off"),
        ("DEBUG", "2"),
        ("STRIP", "none"),
        ("INCREMENTAL", "false"),
        ("PANIC", "unwind"),
        ("DEBUG_ASSERTIONS", "false"),
        ("OVERFLOW_CHECKS", "false"),
    ]);
    let profile = b
        .profile
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect::<BTreeMap<_, _>>();
    ensure!(
        b.input_schema == 2
            && b.language == "rust"
            && b.compiler == "rustc"
            && matches!(
                (b.arch.as_str(), b.target.as_str()),
                ("x86_64", "x86_64-unknown-linux-gnu") | ("aarch64", "aarch64-unknown-linux-gnu")
            )
            && !opt.is_empty()
            && b.success
            && !b.binaries.is_empty()
            && pinned(&b.rustc_version)
            && b.cargo_version.starts_with("cargo 1.100.1 ")
            && build == crate::rows::build_name(&b.arch, &b.compiler, &b.config)
            && profile == expected
            && b.rustflags == format!("-C linker={} -C link-arg=-Wl,--emit-relocs", b.linker)
            && Path::new(&b.linker).is_absolute()
            && !b.linker.chars().any(char::is_whitespace)
            && b.linker_sha256.len() == 64
            && b.linker_sha256.bytes().all(|c| c.is_ascii_hexdigit())
            && !b.linker_version.is_empty()
            && b.diagnostic_linker
                == (b.linker
                    != if b.arch == "aarch64" {
                        "/opt/gcc-cross/bin/aarch64-linux-gnu-gcc"
                    } else {
                        "/usr/local/bin/gcc"
                    })
            && b.fixed_args
                == format!(
                    "cargo build --release --bins --workspace --offline --locked --target {}",
                    b.target
                )
            && b.mir_reference.opt_level == "0"
            && b.mir_reference.status == "complete"
            && b.mir_reference.missing_binary_targets.is_empty(),
        "unsupported or incomplete pinned Rust build"
    );
    Ok(())
}

fn checked(root: &Path, rel: &str, hash: &str) -> Result<Vec<u8>> {
    ensure!(safe_rel(rel), "unsafe archive path {rel}");
    let path = root.join(rel).canonicalize()?;
    ensure!(
        path.starts_with(root.canonicalize()?),
        "archive path escapes root: {rel}"
    );
    let data = std::fs::read(path)?;
    ensure!(sha256_bytes(&data) == hash, "input digest mismatch: {rel}");
    Ok(data)
}
fn vendor_hash(root: &Path) -> Result<String> {
    fn walk(root: &Path, dir: &Path, rows: &mut Vec<String>) -> Result<()> {
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            let t = e.file_type()?;
            let path = e.path();
            ensure!(!t.is_symlink(), "symlink in vendor archive");
            if t.is_dir() {
                walk(root, &path, rows)?;
            } else {
                ensure!(t.is_file(), "non-file vendor entry");
                let rel = path
                    .strip_prefix(root)?
                    .to_str()
                    .context("non-UTF-8 vendor path")?;
                ensure!(safe_rel(rel), "invalid vendor path");
                rows.push(format!("{rel} {}\n", manifest::sha256_file(&path)?));
            }
        }
        Ok(())
    }
    let mut rows = vec![];
    if root.exists() {
        ensure!(
            !root.symlink_metadata()?.file_type().is_symlink(),
            "symlink vendor root"
        );
        walk(root, root, &mut rows)?;
    }
    rows.sort();
    Ok(sha256_bytes(rows.concat().as_bytes()))
}

// A deliberately conservative subset of the existing SPDX gate: every
// alternative must be permissive here. The pinned licence audit also has
// to report no failures. Unsupported expressions require qualification.
fn permissive(license: &str) -> bool {
    fn atom(tokens: &[&str], i: &mut usize, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        let Some(word) = tokens.get(*i).copied() else {
            return false;
        };
        *i += 1;
        if word == "(" {
            if !expr(tokens, i, depth + 1) || tokens.get(*i) != Some(&")") {
                return false;
            }
            *i += 1;
            return true;
        }
        if !matches!(
            word,
            "MIT"
                | "Apache-2.0"
                | "BSD-2-Clause"
                | "BSD-3-Clause"
                | "ISC"
                | "Zlib"
                | "Unlicense"
                | "0BSD"
                | "BSL-1.0"
                | "MIT-0"
                | "CC0-1.0"
                | "Unicode-3.0"
                | "Unicode-DFS-2016"
                | "BSD-3-Clause-Clear"
                | "NCSA"
                | "Python-2.0"
                | "CC-BY-4.0"
        ) {
            return false;
        }
        if tokens.get(*i) == Some(&"WITH") {
            *i += 1;
            if word != "Apache-2.0" || tokens.get(*i) != Some(&"LLVM-exception") {
                return false;
            }
            *i += 1;
        }
        true
    }
    fn expr(tokens: &[&str], i: &mut usize, depth: usize) -> bool {
        if !atom(tokens, i, depth) {
            return false;
        }
        while matches!(tokens.get(*i), Some(&"AND" | &"OR" | &"/")) {
            *i += 1;
            if !atom(tokens, i, depth) {
                return false;
            }
        }
        true
    }
    let s = license
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " / ");
    let tokens = s.split_whitespace().collect::<Vec<_>>();
    let mut i = 0;
    expr(&tokens, &mut i, 0) && i == tokens.len()
}

fn value_args(args: &[String], flag: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, v) in args.iter().enumerate() {
        if v == flag {
            if let Some(next) = args.get(i + 1) {
                out.push(next.clone());
            }
        } else if let Some(v) = v.strip_prefix(&format!("{flag}=")) {
            out.push(v.to_owned());
        }
    }
    out
}

fn references(b: &Build, dir: &Path, tree: &Path) -> Result<Vec<(Reference, Option<String>)>> {
    checked(tree, "Cargo.lock", &b.cargo_lock_sha256)?;
    checked(tree, ".cargo/config.toml", &b.cargo_config_sha256)?;
    ensure!(
        vendor_hash(&tree.join("vendor"))? == b.vendor_sha256,
        "vendor inventory differs"
    );
    let metadata: serde_json::Value = serde_json::from_slice(&checked(
        dir,
        "cargo-metadata.json",
        &b.mir_reference.cargo_metadata_sha256,
    )?)?;
    for p in metadata["packages"]
        .as_array()
        .context("missing cargo package metadata")?
    {
        let manifest = p["manifest_path"]
            .as_str()
            .context("missing package manifest")?;
        let rel = Path::new(manifest)
            .strip_prefix(&b.work_dir)
            .context("external cargo package")?;
        if rel.starts_with("vendor") {
            ensure!(
                p["license"].as_str().is_some_and(permissive),
                "unsupported dependency licence in cargo metadata"
            );
        } else {
            ensure!(
                rel.to_str().is_some_and(safe_rel),
                "unsafe cargo package path"
            );
        }
    }
    let mut out = Vec::new();
    let mut indices = BTreeSet::new();
    let mut binary_targets = BTreeSet::new();
    for i in &b.mir_reference.records {
        let rel = i.path.strip_prefix("mir/").context("bad MIR index path")?;
        ensure!(
            safe_rel(rel) && indices.insert(rel),
            "duplicate/unsafe MIR index"
        );
        let sub = rel
            .strip_suffix("/record.json")
            .context("bad MIR record filename")?;
        ensure!(
            filename(sub) && sub.len() == 64 && sub.bytes().all(|c| c.is_ascii_hexdigit()),
            "bad MIR invocation key"
        );
        let r: Record = serde_json::from_slice(&checked(dir, rel, &i.sha256)?)?;
        ensure!(
            r.rustc_version.trim() == b.rustc_version.trim()
                && r.target == b.target
                && r.cargo_lock_sha256 == b.cargo_lock_sha256
                && r.mir_sha256 == i.mir_sha256
                && value_args(&r.rustc_args, "--target") == [b.target.clone()]
                && value_args(&r.reference_args, "--target") == [b.target.clone()]
                && value_args(&r.span_args, "--target") == [b.target.clone()]
                && value_args(&r.rustc_args, "--cfg") == value_args(&r.reference_args, "--cfg")
                && value_args(&r.rustc_args, "--cfg") == value_args(&r.span_args, "--cfg")
                && r.reference_args.iter().any(|a| a == "opt-level=0")
                && r.span_args.iter().any(|a| a == "-Zmir-include-spans=yes")
                && r.project_inputs.get(&r.source) == Some(&r.source_sha256),
            "MIR invocation provenance differs"
        );
        let codegen = value_args(&r.rustc_args, "-C");
        let extra = r
            .rustc_args
            .iter()
            .filter_map(|arg| arg.strip_prefix("-C").filter(|v| !v.is_empty()));
        let codegen = codegen
            .iter()
            .map(String::as_str)
            .chain(extra)
            .collect::<Vec<_>>();
        let opt = match b.config.as_str() {
            "O0" => "0",
            "O2" => "2",
            "Os" => "s",
            _ => "",
        };
        let actual_opt = codegen
            .iter()
            .filter_map(|x| x.strip_prefix("opt-level="))
            .collect::<Vec<_>>();
        ensure!(
            actual_opt == [opt] || (opt == "0" && actual_opt.is_empty()),
            "wrong production MIR optimization"
        );
        ensure!(
            codegen.contains(&format!("linker={}", b.linker).as_str())
                && codegen.contains(&"link-arg=-Wl,--emit-relocs")
                && codegen.contains(&"debuginfo=2"),
            "captured rustc flags differ from build record"
        );
        checked(tree, &r.manifest, &r.manifest_sha256)?;
        checked(dir, &format!("{sub}/inputs.d"), &r.dep_info_sha256)?;
        checked(dir, &format!("{sub}/spans.d"), &r.span_dep_sha256)?;
        let mut sources = BTreeMap::new();
        for (p, hash) in &r.project_inputs {
            let bytes = checked(tree, p, hash)?;
            if p.ends_with(".rs") {
                sources.insert(p.clone(), String::from_utf8(bytes)?);
            }
        }
        let reference = Reference {
            version: r.rustc_version,
            work_dir: b.work_dir.clone(),
            crate_root: r.source,
            record_sha256: i.sha256.clone(),
            mir: String::from_utf8(checked(dir, &format!("{sub}/body.mir"), &r.mir_sha256)?)?,
            spans: String::from_utf8(checked(dir, &format!("{sub}/spans.mir"), &r.span_sha256)?)?,
            sources,
        };
        let binary = if r.crate_types.contains(&"bin".into()) {
            let name = r.binary_target.context("binary capture has no target")?;
            ensure!(
                binary_targets.insert(name.clone()),
                "ambiguous binary capture"
            );
            Some(name)
        } else {
            None
        };
        out.push((reference, binary));
    }
    ensure!(
        b.binaries.iter().all(|b| binary_targets.contains(&b.file)),
        "binary has no exact MIR target"
    );
    Ok(out)
}

fn verify_strip(data: &[u8], stripped: &[u8], arch: &str) -> Result<()> {
    let machine = if arch == "aarch64" {
        object::Architecture::Aarch64
    } else {
        object::Architecture::X86_64
    };
    let a = object::File::parse(data)?;
    let b = object::File::parse(stripped)?;
    ensure!(
        a.format() == object::BinaryFormat::Elf
            && b.format() == a.format()
            && a.architecture() == machine
            && b.architecture() == a.architecture()
            && a.is_little_endian()
            && b.is_little_endian()
            && a.entry() == b.entry(),
        "stripped ELF identity differs"
    );
    for s in a.sections() {
        let name = s.name()?;
        if matches!(s.flags(), object::SectionFlags::Elf { sh_flags, .. } if sh_flags.0 & object::elf::SHF_ALLOC.0 != 0)
            && name != ".note.gnu.build-id"
        {
            let other = b
                .section_by_name(name)
                .context("stripped copy lost allocated section")?;
            ensure!(
                s.address() == other.address()
                    && s.size() == other.size()
                    && s.data()? == other.data()?,
                "stripped copy changed {name}"
            );
        }
    }
    for s in b.sections() {
        let n = s.name()?;
        // rustc's allocated debugger-script stub is not DWARF. It must be
        // byte-identical to the original (checked above).
        if n == ".debug_gdb_scripts" {
            let original = a.section_by_name(n).context("unexpected GDB script stub")?;
            ensure!(
                original.data()? == s.data()? && original.address() == s.address(),
                "GDB script stub differs"
            );
        } else {
            ensure!(
                !n.starts_with(".debug")
                    && !n.starts_with(".zdebug")
                    && n != ".symtab"
                    && n != ".strtab",
                "stripped binary contains {n}"
            );
        }
    }
    ensure!(b.symbols().next().is_none(), "stripped binary has symbols");
    Ok(())
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    raw_manifest_sha256: String,
    rule_sha256: String,
    scorer: String,
    stats: BTreeMap<String, u64>,
    units: BTreeMap<String, BTreeMap<String, u64>>,
    refused: Vec<Refused>,
}
#[derive(Debug, Serialize)]
struct Refused {
    build: String,
    project: String,
    binary: String,
    entry: u64,
    die: u64,
    reason: String,
}

#[derive(Serialize, Deserialize)]
struct RowTruth {
    binary: String,
    function: String,
    entry: u64,
    die: u64,
    source: String,
    line: u32,
    mir_record_sha256: String,
    graph: crate::truth::GraphRec,
    abi: Option<rust_abi::SignatureLayout>,
    abi_error: Option<String>,
}

struct Chosen {
    binary: String,
    selected: SelectedFunction,
    reference: usize,
    graph: crate::cfg::Graph,
    rank: String,
}
fn add(stats: &mut BTreeMap<String, u64>, reason: &str) {
    *stats.entry(reason.to_owned()).or_default() += 1;
}
fn write(path: &Path, data: &[u8]) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("missing parent")?)?;
    if path.exists() {
        ensure!(
            std::fs::read(path)? == data,
            "conflicting output {}",
            path.display()
        );
    } else {
        std::fs::write(path, data)?;
    }
    Ok(())
}
fn copy(root: &Path, out: &Path, rel: &str) -> Result<()> {
    ensure!(safe_rel(rel), "unsafe corpus path");
    let source = root.join(rel).canonicalize()?;
    ensure!(
        source.starts_with(root.canonicalize()?),
        "corpus path escapes root"
    );
    let dest = out.join(rel);
    std::fs::create_dir_all(dest.parent().context("missing parent")?)?;
    std::fs::copy(source, dest)?;
    Ok(())
}

/// The references of one build (`references`), their parses and the corpus
/// path of each: what the selection of every binary of the build reads.
struct Inputs {
    refs: Vec<(Reference, Option<String>)>,
    parsed: Vec<Result<Parsed>>,
    paths: Vec<(String, String, Vec<u8>)>,
}

fn inputs(b: &Build, project: &str, mir_dir: &Path, tree: &Path) -> Result<Inputs> {
    let refs = references(b, mir_dir, tree)?;
    let parsed = refs.iter().map(|(r, _)| r.parse()).collect::<Vec<_>>();
    let mut paths = Vec::new();
    for (r, _) in &refs {
        let bytes = serde_json::to_vec(r)?;
        let sha = sha256_bytes(&bytes);
        paths.push((
            format!("sources/{}/{project}/{sha}.rust.json", b.arch),
            sha,
            bytes,
        ));
    }
    Ok(Inputs {
        refs,
        parsed,
        paths,
    })
}

/// The selection `prepare` runs on one binary `bin` (its unstripped bytes
/// `data`) of one build: every concrete DIE is either an eligible instance,
/// kept in `chosen` when it has the lowest rank of its source function, or a
/// refusal counted in `stats` (and listed in `refused` when it is a project
/// site). `prepare` and `count` share it, so qualification counts exactly
/// the population preparation selects from.
#[allow(clippy::too_many_arguments)]
fn select_binary(
    b: &Build,
    build: &str,
    project: &str,
    bin: &str,
    data: &[u8],
    inputs: &Inputs,
    stats: &mut BTreeMap<String, u64>,
    refused: &mut Vec<Refused>,
    chosen: &mut BTreeMap<(String, u32, String), Chosen>,
) -> Result<()> {
    let (sites, inlined) = sites(data, &b.work_dir)?;
    *stats.entry("inlined_dies_not_targets".into()).or_default() += inlined;
    let subs = crate::dwarf::subprograms(data)?;
    let mut entries = BTreeMap::<u64, usize>::new();
    for s in &subs {
        *entries.entry(s.entry).or_default() += 1;
    }
    for s in subs {
        add(stats, "concrete_dies");
        let result: Result<_, &'static str> = (|| {
            let site = sites
                .get(&s.die_offset)
                .ok_or("outside_project_or_inlined")?;
            let name = s.name.as_deref().ok_or("missing_dwarf_name")?;
            if entries[&s.entry] != 1 || s.entry == 0 {
                return Err("ambiguous_entry");
            }
            let possible = inputs
                .refs
                .iter()
                .enumerate()
                .filter(|(_, (r, target))| {
                    r.crate_root == site.crate_root
                        && r.sources.contains_key(&site.source)
                        && target.as_ref().is_none_or(|t| t == bin)
                })
                .collect::<Vec<_>>();
            if possible.len() != 1 {
                return Err("missing_or_ambiguous_crate");
            }
            let idx = possible[0].0;
            let p = inputs.parsed[idx].as_ref().map_err(|_| "unsupported_mir")?;
            let body = p.find(&site.source, site.line, name)?;
            let graph =
                rust_cfg::build(rust_cfg::SourceAssociation::Unique(body)).map_err(cfg_refusal)?;
            let starts = crate::evidence::starts_in(data, &b.arch, s.entry, Some(&s.ranges))
                .ok_or("missing_instruction_index")?;
            if starts.parts() != s.ranges || starts.addresses().is_empty() {
                return Err("incomplete_instruction_index");
            }
            Ok((site, idx, graph, name))
        })();
        let (site, idx, graph, name) = match result {
            Ok(v) => v,
            Err(reason) => {
                add(stats, reason);
                if sites.contains_key(&s.die_offset) {
                    refused.push(Refused {
                        build: build.to_owned(),
                        project: project.to_owned(),
                        binary: bin.to_owned(),
                        entry: s.entry,
                        die: s.die_offset,
                        reason: reason.into(),
                    });
                }
                continue;
            }
        };
        add(stats, "eligible_instances");
        let key = (site.source.clone(), site.line, dwarf_leaf(name).to_owned());
        let selection_key = sha256_bytes(&serde_json::to_vec(&(&project, &key))?);
        let rank = sha256_bytes(&serde_json::to_vec(&(
            &selection_key,
            &bin,
            s.entry,
            s.die_offset,
        ))?);
        let selected = SelectedFunction {
            name: format!("{name}@{:x}", s.entry),
            source: site.source.clone(),
            address: s.entry,
            high_pc: s.ranges.last().map(|r| r.1),
            selection_key,
            thumb: false,
            tu_sha256: inputs.paths[idx].1.clone(),
            source_path: inputs.paths[idx].0.clone(),
            die_offset: Some(s.die_offset),
            cu_offset: Some(s.cu_offset),
            ranges: s.ranges,
            line: Some(site.line),
            qualified_name: Some(name.into()),
            linkage_name: s.linkage_name,
        };
        if chosen.get(&key).is_none_or(|c| rank < c.rank) {
            chosen.insert(
                key,
                Chosen {
                    binary: bin.to_owned(),
                    selected,
                    reference: idx,
                    graph,
                    rank,
                },
            );
        }
    }
    Ok(())
}

/// Validate path identities before the shared pilot verifier reads inputs.
pub fn open(root: &Path, pin: &str) -> Result<crate::pilot::Opened> {
    let path = root.join(crate::pilot::MANIFEST);
    ensure!(
        crate::truth::manifest_sha256(&path)? == pin,
        "raw Rust manifest pin mismatch"
    );
    let entries = manifest::read(&path)?;
    let mut paths = BTreeSet::new();
    for e in entries {
        ensure!(
            safe_rel(&e.path) && paths.insert(e.path.clone()),
            "unsafe or duplicate raw manifest path"
        );
        let p = root.join(&e.path);
        ensure!(
            p.canonicalize()?.starts_with(root.canonicalize()?),
            "raw manifest path escapes root"
        );
    }
    crate::pilot::open(root, pin)
}

/// Prepare a new immutable diagnostic corpus, never the published raw pilot.
/// No production score or ranking can be generated while Rust is unsupported.
pub fn prepare(pilot: &crate::pilot::Opened, out: &Path, zstd: &str) -> Result<Summary> {
    ensure!(!out.exists(), "output already exists");
    let entries = manifest::read(&pilot.root.join(crate::pilot::MANIFEST))?;
    let pins: BTreeMap<_, _> = entries.iter().map(|e| (e.path.as_str(), e)).collect();
    ensure!(
        pins.len() == entries.len() && pins.keys().all(|p| safe_rel(p)),
        "duplicate/unsafe manifest paths"
    );
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let stage = tempfile::tempdir_in(parent)?;
    let root = stage.path().join("corpus");
    std::fs::create_dir(&root)?;
    let work = tempfile::tempdir()?;
    let mut summary = Summary {
        raw_manifest_sha256: pilot.manifest_sha256.clone(),
        rule_sha256: sha256_bytes(RULE),
        scorer: crate::score::scorer_of(Language::Rust),
        ..Default::default()
    };
    let cap = crate::pilot::rule_row_cap(RULE)?;
    let mut provenance = manifest::Provenance::default();
    let units = pilot.units()?;
    ensure!(!units.is_empty(), "no Rust build records");
    for (build, project) in units {
        ensure!(
            filename(&build) && filename(&project),
            "unsafe build/project"
        );
        let mut stats = BTreeMap::new();
        let build_path = format!("builds/{build}/{project}/build.json");
        let get = |path: &str| -> Result<Vec<u8>> {
            let pin = pins
                .get(path)
                .with_context(|| format!("unlisted input {path}"))?;
            checked(&pilot.root, path, &pin.sha256)
        };
        let record = get(&build_path)?;
        let b: Build = serde_json::from_slice(&record)
            .context("old raw Rust pilot: rebuild with compiler input schema 2")?;
        build_valid(&b, &build)?;
        if b.diagnostic_linker {
            add(&mut stats, "diagnostic_linker");
        }
        let source_archive = format!("sources/{project}.tar.zst");
        let source_pin = pins
            .get(source_archive.as_str())
            .context("unpinned source archive")?;
        let commit = source_pin
            .extra
            .get("source_commit")
            .and_then(|v| v.as_str())
            .context("missing source commit")?;
        let repo = source_pin
            .extra
            .get("source_repo")
            .and_then(|v| v.as_str())
            .context("missing source repository")?;
        ensure!(
            commit.len() == 40
                && commit.bytes().all(|c| c.is_ascii_hexdigit())
                && repo.starts_with("https://github.com/")
                && source_pin
                    .extra
                    .get("license")
                    .and_then(|v| v.as_str())
                    .is_some_and(permissive),
            "invalid project provenance"
        );
        let license: serde_json::Value =
            serde_json::from_slice(&get(&format!("projects/{project}/dependencies.json"))?)?;
        ensure!(
            license["commit"].as_str() == Some(commit)
                && license["lang"].as_str() == Some("rust")
                && license["repo"]
                    .as_str()
                    .is_some_and(|r| repo == format!("https://github.com/{r}"))
                && license["dependency_licenses"].as_array().is_some()
                && license["dependency_license_bad"]
                    .as_array()
                    .is_some_and(Vec::is_empty),
            "dependency licence audit missing or failed"
        );
        let licence_prefix = format!("projects/{project}/");
        ensure!(
            entries
                .iter()
                .any(|e| e.path.starts_with(&licence_prefix) && e.kind == "license"),
            "no pinned licence text"
        );
        for e in &entries {
            if e.path.starts_with(&licence_prefix) {
                copy(&pilot.root, &root, &e.path)?;
            }
        }
        provenance
            .projects
            .insert(project.clone(), source_pin.extra.clone());
        provenance.builds.insert(
            (project.clone(), build.clone()),
            BTreeMap::from([
                ("compiler_version".into(), b.rustc_version.clone().into()),
                ("target".into(), b.target.clone().into()),
                ("flags".into(), b.flags.clone().into()),
            ]),
        );
        write(&root.join("provenance").join(&build_path), &record)?;
        let tree = work.path().join("tree").join(&project);
        if !tree.exists() {
            crate::pilot::extract(zstd, &pilot.root.join(&source_archive), &tree)?;
        }
        let mir_archive = format!("mir/{build}/{project}.tar.zst");
        ensure!(
            pins.contains_key(mir_archive.as_str()),
            "MIR archive is not pinned"
        );
        let mir_dir = work.path().join("mir").join(&build).join(&project);
        crate::pilot::extract(zstd, &pilot.root.join(&mir_archive), &mir_dir)?;
        let inputs = inputs(&b, &project, &mir_dir, &tree)?;
        let mut chosen: BTreeMap<(String, u32, String), Chosen> = BTreeMap::new();
        let mut pb = PreparedBuild {
            project: project.clone(),
            arch: b.arch.clone(),
            compiler: b.compiler.clone(),
            config: b.config.clone(),
            flags: b.flags.clone(),
            compiler_version: b.rustc_version.clone(),
            binaries: BTreeMap::new(),
            language: Language::Rust,
        };
        for bin in &b.binaries {
            ensure!(
                filename(&bin.file) && !pb.binaries.contains_key(&bin.file),
                "duplicate/unsafe binary name"
            );
            let rel = format!("binaries/{build}/{project}/{}", bin.file);
            let stripped_rel = format!("stripped/{build}/{project}/{}", bin.file);
            let data = get(&rel)?;
            let stripped = get(&stripped_rel)?;
            ensure!(
                sha256_bytes(&data) == bin.sha256 && data.len() as u64 == bin.size,
                "binary build record differs"
            );
            verify_strip(&data, &stripped, &b.arch)?;
            select_binary(
                &b,
                &build,
                &project,
                &bin.file,
                &data,
                &inputs,
                &mut stats,
                &mut summary.refused,
                &mut chosen,
            )?;
            copy(&pilot.root, &root, &rel)?;
            copy(&pilot.root, &root, &stripped_rel)?;
            pb.binaries.insert(
                bin.file.clone(),
                PreparedBinary {
                    sha256: bin.sha256.clone(),
                    stripped_sha256: sha256_bytes(&stripped),
                    strip_tool: "verified raw pilot strip".into(),
                    functions: vec![],
                },
            );
        }
        stats.insert("eligible_source_functions".into(), chosen.len() as u64);
        let mut chosen = chosen.into_values().collect::<Vec<_>>();
        chosen.sort_by(|a, b| a.selected.selection_key.cmp(&b.selected.selection_key));
        let mut rows = Vec::new();
        let mut selected = chosen.into_iter().take(cap).collect::<Vec<_>>();
        selected
            .sort_by(|a, b| (&a.binary, a.selected.address).cmp(&(&b.binary, b.selected.address)));
        let mut binary_data = Vec::new();
        let mut binary_name = String::new();
        for c in selected {
            let f = c.selected;
            if binary_name != c.binary {
                binary_name = c.binary.clone();
                binary_data =
                    std::fs::read(root.join(format!("binaries/{build}/{project}/{}", c.binary)))?;
            }
            let abi = match rust_abi::Target::qualified(&b.arch) {
                None => Err(rust_abi::RecoveryError::UnsupportedTarget),
                Some(target) => rust_abi::recover(
                    &binary_data,
                    f.address,
                    rust_abi::Pin {
                        rustc_version: &b.rustc_version,
                        target,
                    },
                ),
            };
            let (abi, abi_error) = match abi {
                Ok(a) => {
                    add(
                        &mut stats,
                        if a.applicability == rust_abi::Applicability::Applicable {
                            "abi_applicable"
                        } else {
                            "abi_not_applicable"
                        },
                    );
                    (Some(a), None)
                }
                Err(e) => {
                    add(&mut stats, "abi_unavailable");
                    (None, Some(format!("{e:?}")))
                }
            };
            let (path, _, bytes) = &inputs.paths[c.reference];
            write(&root.join(path), bytes)?;
            rows.push(RowTruth {
                binary: c.binary.clone(),
                function: f.name.clone(),
                entry: f.address,
                die: f.die_offset.context("selected DIE absent")?,
                source: f.source.clone(),
                line: f.line.context("selected line absent")?,
                mir_record_sha256: inputs.refs[c.reference].0.record_sha256.clone(),
                graph: crate::truth::GraphRec::of(&c.graph),
                abi,
                abi_error,
            });
            pb.binaries
                .get_mut(&c.binary)
                .context("selected binary absent")?
                .functions
                .push(f);
            add(&mut stats, "rows");
        }
        let truth = root.join(format!("truth/{build}/{project}"));
        write(
            &truth.join("targets.json"),
            &serde_json::to_vec_pretty(&pb)?,
        )?;
        write(
            &truth.join("rust-reference.json"),
            &serde_json::to_vec_pretty(&rows)?,
        )?;
        // Keep the exact build inputs and compiler captures for independent
        // reconstruction, not just the selected/reference subset.
        let archive_dest = root.join("provenance").join(&source_archive);
        if !archive_dest.exists() {
            write(&archive_dest, &get(&source_archive)?)?;
        }
        write(
            &root.join("provenance").join(&mir_archive),
            &get(&mir_archive)?,
        )?;
        for (k, v) in &stats {
            *summary.stats.entry(k.clone()).or_default() += v;
        }
        summary.units.insert(format!("{build}/{project}"), stats);
    }
    write(
        &root.join("qualification.json"),
        &serde_json::to_vec_pretty(&summary)?,
    )?;
    write(&root.join("provenance/rule.json"), RULE)?;
    let entries = manifest::build(&root, &provenance)?;
    let manifest_path = root.join(crate::pilot::MANIFEST);
    manifest::write(&entries, &manifest_path)?;
    let mut errors = manifest::verify(&root, &entries)?;
    errors.retain(|e| e != &format!("unlisted {}", crate::pilot::MANIFEST));
    ensure!(
        errors.is_empty(),
        "prepared manifest verification failed: {errors:?}"
    );
    std::fs::rename(&root, out)?;
    Ok(summary)
}

/// What `count` reports for one raw build directory.
#[derive(Debug, Serialize)]
pub struct Count {
    pub build: String,
    pub arch: String,
    pub config: String,
    pub binaries: usize,
    /// distinct eligible source functions: the population `prepare` selects from
    pub eligible_source_functions: u64,
    /// the rows `prepare` would write: the population, capped by the rule
    pub rows: u64,
    pub stats: BTreeMap<String, u64>,
    pub refused: usize,
}

/// Count the eligible source functions of one raw Rust build directory
/// (`build.json`, `bin/`, `mir/`, as `build_rust.py` writes it and a
/// qualification job snapshots it) against `tree`, the source tree it was
/// built from (with `vendor/`, `Cargo.lock`, `.cargo/config.toml`). It runs
/// the selection `prepare` runs (`select_binary`), on the same validated
/// build record and references, so a qualification minimum is a minimum on
/// what preparation selects from. Nothing is written and nothing is run.
pub fn count(build_dir: &Path, tree: &Path) -> Result<Count> {
    let record = std::fs::read(build_dir.join("build.json"))
        .with_context(|| format!("read {}/build.json", build_dir.display()))?;
    let b: Build = serde_json::from_slice(&record).context("not a schema-2 Rust build record")?;
    let build = crate::rows::build_name(&b.arch, &b.compiler, &b.config);
    build_valid(&b, &build)?;
    let project = "count";
    let inputs = inputs(&b, project, &build_dir.join("mir"), tree)?;
    let mut stats = BTreeMap::new();
    let mut refused = Vec::new();
    let mut chosen = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for bin in &b.binaries {
        ensure!(
            filename(&bin.file) && seen.insert(&bin.file),
            "duplicate/unsafe binary name"
        );
        let data = std::fs::read(build_dir.join("bin").join(&bin.file))
            .with_context(|| format!("read bin/{}", bin.file))?;
        ensure!(
            sha256_bytes(&data) == bin.sha256 && data.len() as u64 == bin.size,
            "binary build record differs"
        );
        select_binary(
            &b,
            &build,
            project,
            &bin.file,
            &data,
            &inputs,
            &mut stats,
            &mut refused,
            &mut chosen,
        )?;
    }
    let eligible = chosen.len() as u64;
    let cap = crate::pilot::rule_row_cap(RULE)? as u64;
    Ok(Count {
        build,
        arch: b.arch,
        config: b.config,
        binaries: b.binaries.len(),
        eligible_source_functions: eligible,
        rows: eligible.min(cap),
        stats,
        refused: refused.len(),
    })
}

/// Rebuild the diagnostic corpus and compare every byte through its manifest.
pub fn verify(pilot: &crate::pilot::Opened, corpus: &Path, zstd: &str) -> Result<()> {
    let manifest_path = corpus.join(crate::pilot::MANIFEST);
    let entries = manifest::read(&manifest_path)?;
    let mut errors = manifest::verify(corpus, &entries)?;
    errors.retain(|e| e != &format!("unlisted {}", crate::pilot::MANIFEST));
    ensure!(
        errors.is_empty(),
        "prepared manifest verification failed: {errors:?}"
    );
    let tmp = tempfile::tempdir()?;
    let rebuilt = tmp.path().join("rebuilt");
    prepare(pilot, &rebuilt, zstd)?;
    ensure!(
        std::fs::read(manifest_path)? == std::fs::read(rebuilt.join(crate::pilot::MANIFEST))?,
        "Rust corpus rebuild differs"
    );
    Ok(())
}

/// An unpublished diagnostic result is deliberately not a ranked Row.
#[derive(Serialize)]
struct DiagnosticRow {
    build: String,
    project: String,
    binary: String,
    function: String,
    address: u64,
    outcome: String,
    reason: Option<String>,
    output_sha256: Option<String>,
    evidence: Option<crate::evidence::Checked>,
    score: Option<dataset::Cached>,
}

fn scalar_signature(abi: Option<&rust_abi::SignatureLayout>) -> Option<crate::types::Signature> {
    use crate::types::TypeClass as T;
    let a = abi.filter(|a| a.applicability == rust_abi::Applicability::Applicable)?;
    let class = |l: &rust_abi::Layout| match l.kind {
        rust_abi::Kind::Signed | rust_abi::Kind::Unsigned => {
            Some(T::Int(u8::try_from(l.bytes?).ok()?))
        }
        rust_abi::Kind::Float => Some(T::Float(u8::try_from(l.bytes?).ok()?)),
        rust_abi::Kind::Bool => Some(T::Bool),
        rust_abi::Kind::Pointer => Some(T::Ptr),
        rust_abi::Kind::Unit => Some(T::Void),
        _ => None,
    };
    Some(crate::types::Signature {
        ret: Some(class(&a.ret)?),
        params: a
            .params
            .iter()
            .map(|p| class(&p.layout))
            .collect::<Option<_>>()?,
        // Local-variable ABI semantics are not qualified in #161.
        ..Default::default()
    })
}

/// Static diagnostic decompile -> rescore -> report using the shared adapter,
/// evidence and CFG scorer. Only a fully reverified corpus is accepted; this
/// path cannot create leaderboard rows or enable production Rust support.
pub struct DiagnosticOptions<'a> {
    pub adapter: &'a Path,
    pub tool: &'a str,
    pub version: &'a str,
    pub executable: &'a Path,
    pub zstd: &'a str,
}
pub fn evaluate(
    pilot: &crate::pilot::Opened,
    corpus: &Path,
    out: &Path,
    opts: &DiagnosticOptions<'_>,
) -> Result<()> {
    crate::adapters::refuse_instrumented_run("pilot rust-evaluate")?;
    ensure!(!out.exists(), "diagnostic output already exists");
    ensure!(
        !opts.tool.is_empty() && !opts.version.is_empty(),
        "tool identity required"
    );
    verify(pilot, corpus, opts.zstd)?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let stage = tempfile::tempdir_in(parent)?;
    let tool = crate::adapters::Tool::Script {
        name: opts.tool.into(),
        command: vec![opts
            .adapter
            .canonicalize()?
            .to_str()
            .context("invalid adapter path")?
            .into()],
    };
    let mut rows = Vec::new();
    let mut timings = BTreeMap::new();
    let mut counts = BTreeMap::new();
    let pool = dataset::big_stack_pool()?;
    const BUDGET: u64 = 100_000;
    for unit in crate::corpus::units(corpus)? {
        ensure!(
            unit.targets.language == Language::Rust,
            "mixed diagnostic corpus"
        );
        let project = &unit.targets.project;
        let build = &unit.build;
        let input: Vec<RowTruth> = serde_json::from_slice(&std::fs::read(
            corpus.join(format!("truth/{build}/{project}/rust-reference.json")),
        )?)?;
        let row_count: usize = unit
            .targets
            .binaries
            .values()
            .map(|b| b.functions.len())
            .sum();
        ensure!(
            row_count == input.len(),
            "diagnostic truth row count mismatch"
        );
        for (binary, b) in &unit.targets.binaries {
            let stripped = corpus.join(&unit.stripped).join(binary);
            let original = std::fs::read(corpus.join(&unit.binaries).join(binary))?;
            let requests = b
                .functions
                .iter()
                .map(|f| (f.address, f.name.clone()))
                .collect::<BTreeMap<_, _>>();
            let (records, stats) = crate::adapters::decompile_binary_stats(
                &tool,
                &stripped,
                binary,
                &requests,
                std::time::Duration::from_secs(60),
                std::time::Duration::from_secs(10),
            )?;
            crate::adapters::write_records(
                &stage
                    .path()
                    .join(format!("records/{build}/{project}/{binary}.jsonl.gz")),
                &records,
            )?;
            timings.insert(format!("{build}/{project}/{binary}"), stats);
            for f in &b.functions {
                let truth = input
                    .iter()
                    .find(|t| {
                        t.binary == *binary
                            && t.function == f.name
                            && t.entry == f.address
                            && Some(t.die) == f.die_offset
                    })
                    .context("missing prepared truth row")?;
                let target = dataset::Target {
                    key: crate::rows::RowKey {
                        project: project.clone(),
                        arch: unit.targets.arch.clone(),
                        compiler: unit.targets.compiler.clone(),
                        config: unit.targets.config.clone(),
                        binary: binary.clone(),
                        function: f.name.clone(),
                    },
                    address: Some(f.address),
                    source_path: f.source_path.clone(),
                    source: f.source.clone(),
                    binary_path: Some(format!("{}/{binary}", unit.binaries)),
                    flags: unit.targets.flags.clone(),
                    binary_sha256: b.sha256.clone(),
                    truth_die: f.die_offset.zip(f.cu_offset),
                    language: Language::Rust,
                    line: f.line,
                    qualified_name: f.qualified_name.clone(),
                    linkage_name: f.linkage_name.clone(),
                };
                // Reuse the language's source truth seam; assert the prepared
                // graph is what the same builder independently returns.
                let tu = super::rust::tu_truth(corpus, &target.source_path, &[&target]);
                let (sg, sf, _) = tu
                    .src
                    .get(&f.name)
                    .and_then(Option::as_ref)
                    .context("selected reference no longer builds")?;
                ensure!(
                    serde_json::to_vec(&crate::truth::GraphRec::of(sg))?
                        == serde_json::to_vec(&truth.graph)?,
                    "prepared graph differs from source truth seam"
                );
                let mut row = DiagnosticRow {
                    build: build.clone(),
                    project: project.clone(),
                    binary: binary.clone(),
                    function: f.name.clone(),
                    address: f.address,
                    outcome: "no_output".into(),
                    reason: Some("no_record".into()),
                    output_sha256: None,
                    evidence: None,
                    score: None,
                };
                add(&mut counts, "targets");
                if let Some(rec) = records
                    .iter()
                    .find(|r| r.address == f.address && r.function == f.name)
                {
                    let code = rec.code.as_deref().filter(|s| !s.trim().is_empty());
                    if let Some(code) = code {
                        row.output_sha256 = Some(sha256_bytes(code.as_bytes()));
                        row.outcome = "unscored".into();
                        let mut ev = rec.evidence.clone().unwrap_or_default();
                        if let Some(starts) = crate::evidence::starts_in(
                            &original,
                            &unit.targets.arch,
                            f.address,
                            Some(&f.ranges),
                        ) {
                            let checked = crate::evidence::validate(&mut ev, &starts, code);
                            row.reason = Some("no_valid_line_mappings".into());
                            if checked.mapped_lines > 0 {
                                let signature = scalar_signature(truth.abi.as_ref());
                                let scored = pool.install(|| {
                                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                        dataset::score_output(
                                            sg,
                                            sf,
                                            None,
                                            signature.as_ref(),
                                            crate::types::DataModel::for_arch(&unit.targets.arch),
                                            code,
                                            &f.name,
                                            BUDGET,
                                            &ev,
                                            None,
                                        )
                                    }))
                                });
                                match scored {
                                    Ok(score) => {
                                        row.outcome =
                                            if score.outcome == crate::rows::Outcome::Scored {
                                                "scored"
                                            } else {
                                                "unscored"
                                            }
                                            .into();
                                        row.reason = (score.outcome
                                            != crate::rows::Outcome::Scored)
                                            .then(|| score.tags.join(","));
                                        row.score = Some(score);
                                    }
                                    Err(_) => row.reason = Some("scorer_panic".into()),
                                }
                            }
                            row.evidence = Some(checked);
                        } else {
                            row.reason = Some("missing_instruction_index".into());
                        }
                    } else {
                        row.reason = Some(rec.error.clone().unwrap_or_else(|| "empty".into()));
                    }
                }
                add(&mut counts, &row.outcome);
                rows.push(row);
            }
        }
    }
    ensure!(!rows.is_empty(), "no diagnostic targets");
    let report = serde_json::json!({
        "status": "unpublished_diagnostic_not_qualified",
        "language": "rust", "tool": opts.tool, "tool_version": opts.version,
        "executable_sha256": manifest::sha256_file(opts.executable)?,
        "adapter_sha256": manifest::sha256_file(opts.adapter)?,
        "raw_manifest_sha256": pilot.manifest_sha256,
        "prepared_manifest_sha256": crate::truth::manifest_sha256(&corpus.join(crate::pilot::MANIFEST))?,
        "scorer": crate::score::scorer_of(Language::Rust),
        "metrics_rev": dataset::METRICS_REV,
        "ged_budget": BUDGET,
        "counts": counts, "timings": timings, "rows": rows
    });
    write(
        &stage.path().join("diagnostic-report.json"),
        &serde_json::to_vec_pretty(&report)?,
    )?;
    std::fs::rename(stage.keep(), out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference() -> Reference {
        let header = "// WARNING: This output format is intended for human consumers only\n// and is subject to change without notice. Knock yourself out.\n// HINT: See also -Z dump-mir for MIR at specific points during compilation.\n";
        let mir = format!("{header}fn foo(_1: u32) -> u32 {{\n    let mut _0: u32;\n    bb0: {{\n        _0 = copy _1;\n        return;\n    }}\n}}\n");
        Reference {
            version: format!(
                "release: {}\ncommit-hash: {}",
                rust_mir::RELEASE,
                rust_mir::COMMIT
            ),
            work_dir: "/build".into(),
            crate_root: "src/main.rs".into(),
            record_sha256: "fixture".into(),
            spans: mir.replace(
                "let mut _0: u32;",
                "let mut _0: u32; // return place in scope 0 at src/main.rs:1:19: 1:22",
            ),
            mir,
            sources: BTreeMap::from([(
                "src/main.rs".into(),
                "fn foo(x: u32) -> u32 { x }\n".into(),
            )]),
        }
    }

    #[test]
    fn source_site_not_short_name_and_span_content_checked() {
        let mut r = reference();
        let p = r.parse().unwrap();
        assert!(p.find("src/main.rs", 1, "foo<u32>").is_ok());
        assert_eq!(
            p.find("src/main.rs", 2, "foo"),
            Err("generated_or_unmapped_declaration")
        );
        assert_eq!(p.find("other.rs", 1, "foo"), Err("missing_source"));
        r.spans = r.spans.replace("copy _1", "const 0_u32");
        assert!(r.parse().is_err());
    }

    #[test]
    fn macro_body_is_not_source_declaration() {
        let mut r = reference();
        r.sources.insert(
            "src/main.rs".into(),
            "macro_rules! m { () => { fn foo(x: u32) -> u32 { x } } }".into(),
        );
        let p = r.parse().unwrap();
        assert_eq!(
            p.find("src/main.rs", 1, "foo"),
            Err("generated_or_unmapped_declaration")
        );
    }

    #[test]
    fn ambiguity_and_missing_spans_refused() {
        let mut r = reference();
        r.sources.insert(
            "src/main.rs".into(),
            "mod a { fn foo(x: u32) -> u32 { x } } mod b { fn foo(x: u32) -> u32 { x } }".into(),
        );
        assert_eq!(
            r.parse().unwrap().find("src/main.rs", 1, "foo"),
            Err("ambiguous_declaration")
        );
        let mut r = reference();
        r.spans = r.mir.clone();
        assert_eq!(
            r.parse().unwrap().find("src/main.rs", 1, "foo"),
            Err("missing_mir_source_span")
        );
    }

    // #198: an async fn is found by its declaration and then refused with
    // its own reason, never given the trivial graph of its MIR body.
    #[test]
    fn async_fn_is_found_then_refused_with_its_reason() {
        let mut r = reference();
        let sig = "fn foo(_1: u32) -> {async fn body of foo()} {";
        let body = "_0 = {coroutine@src/main.rs:1:29: 1:34 (#0)} { x: copy _1 };";
        r.mir = r
            .mir
            .replace("fn foo(_1: u32) -> u32 {", sig)
            .replace("let mut _0: u32;", "let mut _0: {async fn body of foo()};")
            .replace("_0 = copy _1;", body);
        r.spans = r.mir.replace(
            "let mut _0: {async fn body of foo()};",
            "let mut _0: {async fn body of foo()}; // return place in scope 0 at src/main.rs:1:25: 1:28",
        );
        r.sources.insert(
            "src/main.rs".into(),
            "async fn foo(x: u32) -> u32 { x }\n".into(),
        );
        let p = r.parse().unwrap();
        let found = p.find("src/main.rs", 1, "foo").unwrap();
        assert_eq!(found.signature, sig);
        let refused = rust_cfg::build(rust_cfg::SourceAssociation::Unique(found)).unwrap_err();
        assert_eq!(cfg_refusal(refused), "coroutine_function");
        assert_eq!(
            cfg_refusal(rust_cfg::Ineligible::Closure),
            "unsupported_cfg"
        );
    }

    #[test]
    fn strict_license_and_path_gates() {
        assert!(permissive("(MIT OR Apache-2.0) AND BSD-3-Clause"));
        assert!(permissive("Apache-2.0 WITH LLVM-exception"));
        for bad in [
            "MIT OR",
            "MIT GPL-2.0-only",
            "MIT WITH LLVM-exception",
            "MIT OR GPL-3.0",
            "(MIT",
            "OR MIT",
        ] {
            assert!(!permissive(bad), "{bad}");
        }
        assert!(project_path("/build", "/build/src/a.rs").is_some());
        assert!(project_path("/build", "/other/src/a.rs").is_none());
        assert!(project_path("/build", "/build/vendor/a.rs").is_none());
        assert!(!safe_rel("../a.rs"));
    }

    // the qualification count reads only a validated schema-2 record: an old
    // or unpinned record is an error, never a count of zero
    #[test]
    fn count_refuses_what_prepare_refuses() {
        let dir = tempfile::tempdir().unwrap();
        let tree = tempfile::tempdir().unwrap();
        assert!(count(dir.path(), tree.path()).is_err());
        std::fs::write(
            dir.path().join("build.json"),
            r#"{"input_schema": 1, "language": "rust"}"#,
        )
        .unwrap();
        let e = count(dir.path(), tree.path()).unwrap_err();
        assert!(format!("{e:#}").contains("schema-2"), "{e:#}");
    }
}
