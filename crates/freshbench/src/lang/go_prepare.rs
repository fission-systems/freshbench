//! Diagnostic Go corpus preparation from a pinned, compiler-input-recorded
//! raw pilot. Selection never reads the stripped/decompiler outputs.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection};
use serde::{Deserialize, Serialize};

use crate::language::Language;
use crate::manifest::{self, sha256_bytes};
use crate::prepare::{PreparedBinary, PreparedBuild, SelectedFunction};

#[derive(Deserialize)]
struct Build {
    input_schema: u32,
    language: String,
    compiler: String,
    arch: String,
    config: String,
    flags: String,
    go_version: String,
    success: bool,
    env: BTreeMap<String, String>,
    fixed_args: String,
    build_tags: Vec<String>,
    binaries: Vec<Binary>,
}
#[derive(Deserialize)]
struct Binary {
    file: String,
    import_path: String,
    compilation_inputs: Vec<Package>,
}
#[derive(Deserialize)]
struct Package {
    import_path: String,
    name: String,
    project_owned: bool,
    module: Option<String>,
    version: Option<String>,
    replacement: Option<serde_json::Value>,
    files: Vec<InputFile>,
}
#[derive(Deserialize)]
struct InputFile {
    path: String,
    sha256: String,
}

#[derive(Debug, Serialize)]
struct Refusal {
    binary: String,
    die: u64,
    entry: u64,
    name: Option<String>,
    reason: String,
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub raw_manifest_sha256: String,
    pub stats: BTreeMap<String, u64>,
    pub units: Vec<Unit>,
    refused: Vec<Refusal>,
}

/// The rows of one (project, build), before and after the row cap.
#[derive(Debug, Serialize)]
pub struct Unit {
    pub build: String,
    pub project: String,
    pub eligible_rows: u64,
    pub rows: u64,
    /// by function band of the source CFG (`bands.rs`)
    pub bands: BTreeMap<String, Band>,
}

#[derive(Debug, Default, Serialize)]
pub struct Band {
    pub eligible: u64,
    pub kept: u64,
}

/// The row cap of a corpus rule, for one (project, build).
#[derive(Debug, Clone, Copy)]
pub struct RowCap {
    pub rows: usize,
    /// `strata.row_cap_by_function_band` (`docs/rfc-stratification.md` 6.5)
    pub by_function_band: bool,
}

impl RowCap {
    pub fn from_rule(rule: &[u8]) -> Result<Self> {
        let rows = crate::pilot::rule_row_cap(rule)?;
        let value: serde_json::Value = serde_json::from_slice(rule).context("parse the rule")?;
        let by_function_band = match value.pointer("/strata/row_cap_by_function_band") {
            None => false,
            Some(v) => v
                .as_bool()
                .context("strata.row_cap_by_function_band is not a boolean")?,
        };
        Ok(Self {
            rows,
            by_function_band,
        })
    }
}

/// The indices, ascending, of the rows `cap` keeps; a row is its source CFG
/// size and its row key. By function band, each band first takes an equal
/// share of the cap in key order; the places left (a short band, the
/// remainder of the division) go to all other rows in key order. The key and
/// the source CFG depend on the source alone, so every build of a project
/// keeps the same functions as far as it has them.
fn capped(rows: &[(Option<u32>, &str)], cap: RowCap) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&i| (rows[i].1, i));
    let share = if cap.by_function_band {
        cap.rows / crate::bands::BANDS.len()
    } else {
        0
    };
    let mut keep = vec![false; rows.len()];
    let mut left = cap.rows;
    let mut taken: BTreeMap<&str, usize> = BTreeMap::new();
    for &i in &order {
        let Some(nodes) = rows[i].0 else { continue };
        let count = taken.entry(crate::bands::band(Some(nodes))).or_default();
        if *count < share {
            *count += 1;
            keep[i] = true;
            left -= 1;
        }
    }
    for &i in &order {
        if left > 0 && !keep[i] {
            keep[i] = true;
            left -= 1;
        }
    }
    (0..rows.len()).filter(|&i| keep[i]).collect()
}

#[derive(Serialize)]
struct CodeSize {
    build: String,
    project: String,
    #[serde(flatten)]
    binary: crate::code_bytes::Measured,
}

fn safe_rel(p: &str) -> bool {
    !p.is_empty()
        && Path::new(p)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}
fn filename(p: &str) -> bool {
    safe_rel(p) && !p.contains('/') && !p.contains('\\')
}

/// The GOARCH and its level variable of each architecture a Go build may
/// target (`build/build_go.py`, `FB_GO_ARCH`).
fn goarch(arch: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match arch {
        "x86_64" => Some(("amd64", "GOAMD64", "v1")),
        "aarch64" => Some(("arm64", "GOARM64", "v8.0")),
        _ => None,
    }
}

fn validate_build(b: &Build, build: &str) -> Result<()> {
    let (arch, level, value) = goarch(&b.arch).context("not a supported Go architecture")?;
    ensure!(
        b.input_schema == 1
            && b.language == "go"
            && b.compiler == "gc"
            && b.success
            && !b.binaries.is_empty()
            && b.build_tags.is_empty()
            && b.go_version.starts_with("go version go")
            && build == crate::rows::build_name(&b.arch, &b.compiler, &b.config)
            && matches!(
                (&*b.config, &*b.flags),
                ("Nl", "-gcflags=all=-N -l") | ("default", "(defaults)")
            )
            && matches!(
                b.fixed_args.as_str(),
                "-mod=vendor -trimpath -buildmode=exe -buildvcs=false"
            ),
        "not a supported compiler-input-recorded Go build"
    );
    for (k, v) in [
        ("CGO_ENABLED", "0"),
        ("GOOS", "linux"),
        ("GOARCH", arch),
        (level, value),
        ("GOFLAGS", ""),
        ("GOPROXY", "off"),
        ("GOTOOLCHAIN", "local"),
        ("GOWORK", "off"),
        ("GOEXPERIMENT", ""),
        ("GOSUMDB", "off"),
        ("GOENV", "off"),
        ("GOPRIVATE", ""),
        ("GONOPROXY", "none"),
    ] {
        ensure!(
            b.env.get(k).map(String::as_str) == Some(v),
            "unrecorded or wrong Go build env {k}"
        );
    }
    Ok(())
}

/// Exact declaration file/line from Go CU subprograms, indexed by DIE offset.
/// Concrete instances lacking a direct declaration are refused rather than
/// assigning an inlined range to the wrong source body.
fn sites(data: &[u8]) -> Result<BTreeMap<u64, (String, u32)>> {
    let obj = object::File::parse(data)?;
    let owned = gimli::DwarfSections::load(|id| {
        obj.section_by_name(id.name())
            .map(|s| s.uncompressed_data())
            .unwrap_or(Ok(std::borrow::Cow::Borrowed(&[])))
    })?;
    let endian = if obj.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let dwarf = owned.borrow(|s| EndianSlice::new(s, endian));
    let mut out = BTreeMap::new();
    let mut units = dwarf.units();
    while let Some(h) = units.next()? {
        let unit = dwarf.unit(h)?;
        let u = unit.unit_ref(&dwarf);
        let cu = unit.header.offset().0 as u64;
        let attr =
            |v| -> Option<String> { Some(u.attr_string(v?).ok()?.to_string_lossy().into_owned()) };
        let mut cursor = unit.entries();
        let Some(root) = cursor.next_dfs()? else {
            continue;
        };
        if !matches!(
            root.attr_value(gimli::DW_AT_language),
            Some(AttributeValue::Language(gimli::DW_LANG_Go))
        ) {
            continue;
        }
        let dir = attr(root.attr_value(gimli::DW_AT_comp_dir)).unwrap_or_default();
        let Some(lp) = unit.line_program.as_ref() else {
            continue;
        };
        let header = lp.header();
        while let Some(die) = cursor.next_dfs()? {
            if die.tag() != gimli::DW_TAG_subprogram
                || die.attr_value(gimli::DW_AT_abstract_origin).is_some()
                || die.attr_value(gimli::DW_AT_specification).is_some()
                || matches!(
                    die.attr_value(gimli::DW_AT_artificial),
                    Some(AttributeValue::Flag(true))
                )
            {
                continue;
            }
            let Some(AttributeValue::FileIndex(i)) = die.attr_value(gimli::DW_AT_decl_file) else {
                continue;
            };
            let Some(line) = die
                .attr_value(gimli::DW_AT_decl_line)
                .and_then(|v| v.udata_value())
                .and_then(|n| u32::try_from(n).ok())
            else {
                continue;
            };
            let Some(file) = header.file(i) else { continue };
            let Some(name) = attr(Some(file.path_name())) else {
                continue;
            };
            let folder = attr(file.directory(header)).unwrap_or_default();
            let path = crate::prepare::normalize(&Path::new(&dir).join(folder).join(name));
            if let Some(p) = path.to_str() {
                out.insert(cu + die.offset().0 as u64, (p.to_owned(), line));
            }
        }
    }
    Ok(out)
}

/// D10: only zero the pclntab bytes and set its ELF64 LE section type to
/// SHT_NULL. Reject any other changed byte, including executable code.
pub fn verify_no_pclntab(stripped: &[u8], variant: &[u8]) -> Result<()> {
    ensure!(
        stripped.len() == variant.len() && stripped.starts_with(b"\x7fELF\x02\x01"),
        "wrong boundary variant format"
    );
    let obj = object::File::parse(stripped)?;
    let sec = obj.section_by_name(".gopclntab").context("no .gopclntab")?;
    let (off, size) = sec.file_range().context("no pclntab file range")?;
    ensure!(size > 0, "empty pclntab");
    let read = |off: usize, len: usize| stripped.get(off..off + len).context("short ELF header");
    let shoff = u64::from_le_bytes(read(40, 8)?.try_into()?);
    let entsize = u16::from_le_bytes(read(58, 2)?.try_into()?) as u64;
    ensure!(entsize == 64, "wrong ELF section header size");
    let tyoff = shoff
        .checked_add(
            (sec.index().0 as u64)
                .checked_mul(entsize)
                .context("section index overflow")?,
        )
        .and_then(|v| v.checked_add(4))
        .context("section header overflow")?;
    let mut expected = stripped.to_vec();
    expected
        .get_mut(
            usize::try_from(off)?
                ..usize::try_from(off.checked_add(size).context("section range overflow")?)?,
        )
        .context("pclntab outside ELF")?
        .fill(0);
    expected
        .get_mut(
            usize::try_from(tyoff)?
                ..usize::try_from(tyoff.checked_add(4).context("header range overflow")?)?,
        )
        .context("section header outside ELF")?
        .fill(0);
    ensure!(
        variant == expected,
        "no-pclntab variant differs outside D10 mutation"
    );
    Ok(())
}

struct Source {
    text: String,
    hash: String,
}

/// Per-executable compiler-selected project files only. Exact normalized
/// trimpath paths, never a basename search across the source tree.
fn sources(tree: &Path, binary: &Binary) -> Result<BTreeMap<String, Source>> {
    let mut out = BTreeMap::new();
    let mut pkgs = BTreeSet::new();
    let canonical = tree.canonicalize()?;
    ensure!(
        binary
            .compilation_inputs
            .iter()
            .any(|p| p.import_path == binary.import_path && p.name == "main" && p.project_owned),
        "main package absent from compiler inputs"
    );
    for pkg in &binary.compilation_inputs {
        ensure!(pkgs.insert(&pkg.import_path), "duplicate compiler package");
        ensure!(safe_rel(&pkg.import_path), "unsafe package path");
        if !pkg.project_owned {
            // Standard-library inputs are in the pinned compiler image;
            // vendored module inputs must also match the pinned archive.
            if pkg.module.is_some() {
                for f in &pkg.files {
                    ensure!(filename(&f.path), "unsupported vendor compiler input");
                    let path = tree
                        .join("vendor")
                        .join(&pkg.import_path)
                        .join(&f.path)
                        .canonicalize()?;
                    ensure!(path.starts_with(&canonical), "vendor input outside archive");
                    ensure!(
                        manifest::sha256_file(&path)? == f.sha256,
                        "vendor input hash mismatch: {}/{}",
                        pkg.import_path,
                        f.path
                    );
                }
            }
            continue;
        }
        for f in &pkg.files {
            ensure!(
                safe_rel(&f.path) && f.path.ends_with(".go") && !f.path.starts_with("vendor/"),
                "unsafe project compiler input"
            );
            let path = tree.join(&f.path).canonicalize()?;
            ensure!(
                path.starts_with(&canonical),
                "compiler input outside archive"
            );
            let bytes = std::fs::read(&path)?;
            ensure!(
                sha256_bytes(&bytes) == f.sha256,
                "compiler input hash mismatch {}",
                f.path
            );
            let name = Path::new(&f.path)
                .file_name()
                .and_then(|v| v.to_str())
                .context("invalid file name")?;
            let dwarf_path = format!("{}/{name}", pkg.import_path);
            ensure!(
                out.insert(
                    dwarf_path,
                    Source {
                        text: String::from_utf8(bytes)?,
                        hash: f.sha256.clone()
                    }
                )
                .is_none(),
                "ambiguous compiler input file"
            );
        }
    }
    ensure!(!out.is_empty(), "no compiler-selected project files");
    Ok(out)
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("missing parent")?)?;
    if path.exists() {
        ensure!(
            std::fs::read(path)? == bytes,
            "conflicting output {}",
            path.display()
        );
    } else {
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

fn add(stats: &mut BTreeMap<String, u64>, key: &str) {
    *stats.entry(key.to_owned()).or_default() += 1;
}

/// One eligible instance: its one-instance key (source, line, name), its
/// rank among the instances of that key, the selected function, the text of
/// its compiler-selected source file and the nodes of its source CFG.
type Instance = ((String, u32, String), String, SelectedFunction, String, u32);

/// The selection `prepare` runs on one binary `bin` (its unstripped bytes
/// `data`) of one build: every DIE with code is an eligible instance or a
/// refusal counted in `stats` and listed in `refused`. `prepare` and `count`
/// share it, so qualification counts the population preparation selects
/// from.
#[allow(clippy::too_many_arguments)]
fn select_binary(
    project: &str,
    build: &str,
    arch: &str,
    bin: &Binary,
    data: &[u8],
    tree: &Path,
    stats: &mut BTreeMap<String, u64>,
    refused: &mut Vec<Refusal>,
) -> Result<Vec<Instance>> {
    let sources = sources(tree, bin)?;
    let sites = sites(data)?;
    let subs = crate::dwarf::subprograms(data)?;
    let mut addr_count = BTreeMap::new();
    let mut name_count = BTreeMap::new();
    for sub in &subs {
        *addr_count.entry(sub.entry).or_insert(0) += 1;
        if let Some(n) = &sub.name {
            *name_count.entry(n.clone()).or_insert(0) += 1;
        }
    }
    let symbols = crate::identity::function_symbols(data)?;
    let mut out = Vec::new();
    for sub in subs {
        add(stats, "dies_with_code");
        let result = (|| -> Result<(SelectedFunction, String, u32), String> {
            let (path, line) = sites.get(&sub.die_offset).ok_or("no_direct_declaration")?;
            let src = sources
                .get(path)
                .ok_or("not_compiler_selected_project_file")?;
            let name = sub.name.as_ref().ok_or("no_name")?;
            if addr_count[&sub.entry] != 1 || name_count[name] != 1 || sub.entry == 0 {
                return Err("ambiguous_entry_or_name".into());
            }
            if !symbols.get(&sub.entry).is_some_and(|v| v.contains(name)) {
                return Err("no_exact_entry_symbol".into());
            }
            if sub.ranges.len() != 1 || sub.ranges[0].0 != sub.entry {
                return Err("split_or_non_entry_range".into());
            }
            let (graph, ..) = crate::lang::go::function(&src.text, path, *line, name)?;
            let source_path = format!(
                "sources/{arch}/{project}/{}.{}.go",
                src.hash,
                sha256_bytes(path.as_bytes())
            );
            let f = SelectedFunction {
                name: name.clone(),
                source: path.clone(),
                address: sub.entry,
                high_pc: Some(sub.ranges[0].1),
                selection_key: crate::prepare::selection_key(
                    project,
                    path,
                    &format!("{line}:{name}"),
                ),
                thumb: false,
                tu_sha256: src.hash.clone(),
                source_path,
                die_offset: Some(sub.die_offset),
                cu_offset: Some(sub.cu_offset),
                ranges: sub.ranges.clone(),
                line: Some(*line),
                qualified_name: Some(name.clone()),
                linkage_name: sub.linkage_name.clone(),
            };
            Ok((f, src.text.clone(), graph.nodes() as u32))
        })();
        match result {
            Ok((f, text, nodes)) => {
                add(stats, "eligible_instances");
                let key = (
                    f.source.clone(),
                    f.line.context("missing selected line")?,
                    f.name.clone(),
                );
                let hash = sha256_bytes(
                    format!("{}\0{}\0{}", bin.file, f.address, sub.die_offset).as_bytes(),
                );
                out.push((key, hash, f, text, nodes));
            }
            Err(reason) => {
                add(stats, &reason);
                refused.push(Refusal {
                    binary: format!("{build}/{project}/{}", bin.file),
                    die: sub.die_offset,
                    entry: sub.entry,
                    name: sub.name,
                    reason,
                });
            }
        }
    }
    Ok(out)
}

/// The instance of a source function that becomes its row: its rank, the
/// function, its binary and the nodes of its source CFG.
type Chosen = (String, SelectedFunction, String, u32);

/// The directory of the repository a `replace` path names, relative to its
/// root: read by its text alone, it must never leave the repository.
fn repository_dir(path: &str) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for c in Path::new(path).components() {
        match c {
            Component::CurDir => {}
            Component::Normal(n) => out.push(n),
            Component::ParentDir if out.pop() => {}
            _ => bail!("replacement {path:?} leaves the repository"),
        }
    }
    Ok(out)
}

/// The licence decision is qualification's `github-osi` gate
/// (`build/m2_qualify_go.py`): the licence GitHub detected for the project, and
/// a licence file for every vendored module a build can link. No licence text
/// is read, there or here, so a non-OSI licence on vendored code is not
/// detected. Preparation checks that `deps` (`projects/<project>/
/// dependencies.json`, the screen's records) is that gate's record of this
/// very tree, and that every module the compiler read is in it
/// (`dependency_license_record`) with the replacement the build recorded. A
/// replaced module is admitted when what replaces it is fixed: a module at a
/// version (go.sum), or a directory of the repository (the pinned commit). Its
/// code is `vendor/<module>`, whose files `sources` checks. A directory of the
/// repository without a licence file of its own is covered by one above it
/// (`repository_files`).
fn licence_evidence(
    deps: &serde_json::Value,
    tree: &Path,
    project_license: &str,
    binaries: &[Binary],
) -> Result<()> {
    ensure!(
        deps["license_gate"].as_str() == Some("github-osi"),
        "not a github-osi qualification record"
    );
    ensure!(
        !project_license.is_empty()
            && project_license != "NOASSERTION"
            && deps["license"].as_str() == Some(project_license),
        "project licence {project_license:?} is not the one qualification admitted"
    );
    let in_tree =
        |f: &str| safe_rel(f) && tree.join(f).symlink_metadata().is_ok_and(|m| m.is_file());
    let files = |v: &serde_json::Value| -> Result<Vec<String>> {
        v.as_array()
            .context("no licence file list")?
            .iter()
            .map(|f| {
                let f = f.as_str().context("bad licence file name")?;
                ensure!(in_tree(f), "licence file {f} not in the tree");
                Ok(f.to_owned())
            })
            .collect()
    };
    ensure!(
        !files(&deps["license_files"])?.is_empty(),
        "no project licence files"
    );
    let record = deps["dependency_license_record"]["dependencies"]
        .as_object()
        .context("no dependency licence record")?;
    for p in binaries.iter().flat_map(|b| &b.compilation_inputs) {
        let Some(module) = p.module.as_deref().filter(|_| !p.project_owned) else {
            continue;
        };
        let name = format!("{module}@{}", p.version.as_deref().unwrap_or_default());
        let d = record
            .get(&name)
            .with_context(|| format!("compiled dependency {name} has no qualification record"))?;
        let dir = format!("vendor/{module}");
        ensure!(
            safe_rel(&dir) && d["dir"].as_str() == Some(dir.as_str()),
            "module directory of {name} differs"
        );
        let built = p.replacement.as_ref().unwrap_or(&serde_json::Value::Null);
        ensure!(
            d["replacement"] == *built,
            "{name}: the build and the qualification record differ on what replaces it"
        );
        let mut replaced_by = None;
        if !built.is_null() {
            let path = built["Path"].as_str().context("bad replacement")?;
            match built["Version"].as_str() {
                Some(v) if !v.is_empty() => {}
                _ => replaced_by = Some(repository_dir(path)?),
            }
        }
        let own = files(&d["files"])?;
        ensure!(
            own.iter().all(|f| f.starts_with(&format!("{dir}/"))),
            "{name}: licence file outside its module"
        );
        if !own.is_empty() {
            continue;
        }
        let replaced_by =
            replaced_by.with_context(|| format!("{name}: no licence file of its own"))?;
        let above = files(&d["repository_files"])?;
        ensure!(!above.is_empty(), "{name}: no licence file");
        ensure!(
            above.iter().all(|f| !f.starts_with("vendor/")
                && Path::new(f)
                    .parent()
                    .is_some_and(|d| replaced_by.starts_with(d))),
            "{name}: licence file not above its directory"
        );
    }
    Ok(())
}

/// What `count` reports for one raw Go build.
#[derive(Debug, Serialize)]
pub struct Count {
    pub build: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binaries: usize,
    /// distinct source functions (one instance each): the population
    /// `prepare` makes its rows from
    pub eligible_source_functions: u64,
    pub stats: BTreeMap<String, u64>,
    pub refused: usize,
}

/// Count the eligible source functions of one raw Go build directory
/// (`build.json`, `bin/`, as a qualification job snapshots it) built from
/// `tree` (the source tree with its `vendor/`), with the build checks and the
/// per-binary selection `prepare` runs. Reads only; writes nothing.
pub fn count(build_dir: &Path, tree: &Path) -> Result<Count> {
    let record = std::fs::read(build_dir.join("build.json"))
        .with_context(|| format!("read {}/build.json", build_dir.display()))?;
    let meta: Build = serde_json::from_slice(&record)
        .context("not a compiler-input-recorded Go build (input schema 1)")?;
    let build = crate::rows::build_name(&meta.arch, &meta.compiler, &meta.config);
    validate_build(&meta, &build)?;
    let project = "count";
    let mut stats = BTreeMap::new();
    let mut refused = Vec::new();
    let mut chosen: BTreeMap<(String, u32, String), String> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for bin in &meta.binaries {
        ensure!(
            filename(&bin.file) && seen.insert(&bin.file),
            "duplicate/unsafe binary name"
        );
        let path = build_dir.join("bin").join(&bin.file);
        let data = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        for (key, hash, ..) in select_binary(
            project,
            &build,
            &meta.arch,
            bin,
            &data,
            tree,
            &mut stats,
            &mut refused,
        )? {
            if chosen.get(&key).is_none_or(|old| hash < *old) {
                chosen.insert(key, hash);
            }
        }
    }
    let eligible = chosen.len() as u64;
    stats.insert("rows".into(), eligible);
    stats.insert(
        "duplicate_instances".into(),
        stats.get("eligible_instances").copied().unwrap_or(0) - eligible,
    );
    Ok(Count {
        build,
        arch: meta.arch,
        compiler: meta.compiler,
        config: meta.config,
        binaries: meta.binaries.len(),
        eligible_source_functions: eligible,
        stats,
        refused: refused.len(),
    })
}

/// Prepare all selected units into a new assembled corpus, retaining explicit
/// refusal reasons and the exact raw build records. `cap`: the corpus rule's
/// row cap per (project, build); None keeps every eligible function, as in the
/// pilot. The project code bytes of every binary (size bands) and the built
/// source tree of every project (corresponding source, M2-D24) go into the
/// corpus. No milestone publication.
pub fn prepare(
    pilot: &crate::pilot::Opened,
    out: &Path,
    only: &[String],
    zstd: &str,
    cap: Option<RowCap>,
) -> Result<Summary> {
    ensure!(!out.exists(), "output already exists");
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let stage = tempfile::tempdir_in(parent)?;
    let root = &stage.path().join("corpus");
    std::fs::create_dir(root)?;
    let work = tempfile::tempdir()?;
    let mut summary = Summary {
        raw_manifest_sha256: pilot.manifest_sha256.clone(),
        ..Default::default()
    };
    let entries = manifest::read(&pilot.root.join(crate::pilot::MANIFEST))?;
    let by_path: BTreeMap<_, _> = entries.iter().map(|e| (e.path.as_str(), e)).collect();
    ensure!(
        by_path.len() == entries.len(),
        "duplicate raw manifest paths"
    );
    let mut provenance = manifest::Provenance::default();
    let mut units = 0;
    let mut sizes = Vec::new();
    for (build, project) in pilot.units()? {
        if !only.is_empty() && !only.contains(&build) {
            continue;
        }
        ensure!(
            filename(&build) && filename(&project),
            "unsafe build/project name"
        );
        let buildpath = format!("builds/{build}/{project}/build.json");
        let record = std::fs::read(pilot.root.join(&buildpath))?;
        let meta: Build = serde_json::from_slice(&record).context(
            "Go raw pilot lacks compiler input schema; rebuild, do not infer from source archive",
        )?;
        validate_build(&meta, &build)?;
        let archive = format!("sources/{project}.tar.zst");
        let pin = by_path
            .get(archive.as_str())
            .context("source archive not pinned")?;
        let commit = pin
            .extra
            .get("source_commit")
            .and_then(|v| v.as_str())
            .context("source commit not pinned")?;
        ensure!(
            commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid source commit"
        );
        for k in ["source_repo", "license"] {
            ensure!(
                pin.extra
                    .get(k)
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.is_empty()),
                "source provenance missing {k}"
            );
        }
        let licpath = format!("projects/{project}/dependencies.json");
        ensure!(
            by_path.contains_key(licpath.as_str()),
            "dependency licence evidence not pinned"
        );
        let license: serde_json::Value =
            serde_json::from_slice(&std::fs::read(pilot.root.join(&licpath))?)?;
        ensure!(
            license["commit"].as_str() == Some(commit) && license["lang"].as_str() == Some("go"),
            "dependency licence evidence is not this project's"
        );
        let tree = work.path().join(&project);
        if !tree.exists() {
            crate::pilot::extract(zstd, &pilot.root.join(&archive), &tree)?;
        }
        let project_license = pin.extra["license"].as_str().unwrap_or_default();
        licence_evidence(&license, &tree, project_license, &meta.binaries)?;
        provenance
            .projects
            .insert(project.clone(), pin.extra.clone());
        provenance.builds.insert(
            (project.clone(), build.clone()),
            BTreeMap::from([
                ("compiler_version".into(), meta.go_version.clone().into()),
                ("flags".into(), meta.flags.clone().into()),
            ]),
        );
        write(&root.join("provenance").join(&buildpath), &record)?;
        for e in &entries {
            if e.path.starts_with(&format!("projects/{project}/")) {
                ensure!(safe_rel(&e.path), "unsafe licence path");
                write(
                    &root.join(&e.path),
                    &std::fs::read(pilot.root.join(&e.path))?,
                )?;
            }
        }
        let mut prepared = PreparedBuild {
            language: Language::Go,
            project: project.clone(),
            arch: meta.arch,
            config: meta.config,
            compiler: meta.compiler,
            flags: meta.flags,
            compiler_version: meta.go_version,
            binaries: BTreeMap::new(),
        };
        // one instance per exact source definition, independent of binary order.
        let mut chosen: BTreeMap<(String, u32, String), Chosen> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for bin in &meta.binaries {
            ensure!(
                filename(&bin.file) && seen.insert(&bin.file),
                "duplicate/unsafe binary name"
            );
            let binarypath = |kind: &str| format!("{kind}/{build}/{project}/{}", bin.file);
            let origpath = binarypath("binaries");
            let bp = by_path
                .get(origpath.as_str())
                .context("binary not pinned")?;
            ensure!(
                bp.extra.get("source_commit").and_then(|v| v.as_str()) == Some(commit)
                    && bp.extra.get("compiler_version").and_then(|v| v.as_str())
                        == Some(prepared.compiler_version.as_str())
                    && bp.extra.get("flags").and_then(|v| v.as_str())
                        == Some(prepared.flags.as_str()),
                "binary provenance mismatch"
            );
            let data = std::fs::read(pilot.root.join(&origpath))?;
            let stripped = std::fs::read(pilot.root.join(binarypath("stripped")))?;
            let boundary = std::fs::read(pilot.root.join(binarypath("stripped-no-pclntab")))?;
            crate::prepare::verify_strip(&data, &stripped)?;
            let a = object::File::parse(data.as_slice())?;
            let b = object::File::parse(stripped.as_slice())?;
            let original_table = a
                .section_by_name(".gopclntab")
                .context("original pclntab missing")?;
            let stripped_table = b
                .section_by_name(".gopclntab")
                .context("as-built pclntab missing")?;
            ensure!(
                original_table.address() == stripped_table.address()
                    && original_table.data()? == stripped_table.data()?,
                "as-built stripping changed pclntab"
            );
            verify_no_pclntab(&stripped, &boundary)?;
            for (key, hash, f, text, nodes) in select_binary(
                &project,
                &build,
                &prepared.arch,
                bin,
                &data,
                &tree,
                &mut summary.stats,
                &mut summary.refused,
            )? {
                write(&root.join(&f.source_path), text.as_bytes())?;
                let replace = chosen.get(&key).is_none_or(|(old, ..)| hash < *old);
                if replace {
                    chosen.insert(key, (hash, f, bin.file.clone(), nodes));
                }
            }
            // Both variants are retained separately, never supplied to the truth builder as source.
            for (kind, bytes) in [
                ("binaries", &data),
                ("stripped", &stripped),
                ("stripped-no-pclntab", &boundary),
            ] {
                write(&root.join(binarypath(kind)), bytes)?;
            }
            prepared.binaries.insert(
                bin.file.clone(),
                PreparedBinary {
                    sha256: sha256_bytes(&data),
                    stripped_sha256: sha256_bytes(&stripped),
                    strip_tool: "pinned pilot postbuild".into(),
                    functions: Vec::new(),
                },
            );
        }
        let chosen: Vec<_> = chosen.into_values().collect();
        let keys: Vec<(Option<u32>, &str)> = chosen
            .iter()
            .map(|(_, f, _, nodes)| (Some(*nodes), f.selection_key.as_str()))
            .collect();
        let keep: BTreeSet<usize> = match cap {
            Some(cap) => capped(&keys, cap).into_iter().collect(),
            None => (0..chosen.len()).collect(),
        };
        let mut unit = Unit {
            build: build.clone(),
            project: project.clone(),
            eligible_rows: chosen.len() as u64,
            rows: keep.len() as u64,
            bands: BTreeMap::new(),
        };
        for (i, (_, f, bin, nodes)) in chosen.into_iter().enumerate() {
            let band = unit
                .bands
                .entry(crate::bands::band(Some(nodes)).to_owned())
                .or_default();
            band.eligible += 1;
            add(&mut summary.stats, "eligible_rows");
            if !keep.contains(&i) {
                continue;
            }
            band.kept += 1;
            prepared
                .binaries
                .get_mut(&bin)
                .context("chosen binary missing")?
                .functions
                .push(f);
            add(&mut summary.stats, "rows");
        }
        summary.units.push(unit);
        for binary in crate::code_bytes::go_build(
            &pilot.root.join(&buildpath),
            &pilot.root.join(format!("binaries/{build}/{project}")),
            None,
        )? {
            sizes.push(CodeSize {
                build: build.clone(),
                project: project.clone(),
                binary,
            });
        }
        let source = root.join(format!("corresponding-source/{project}.tar.zst"));
        if !source.exists() {
            std::fs::create_dir_all(source.parent().context("missing parent")?)?;
            std::fs::copy(pilot.root.join(&archive), &source)?;
        }
        for b in prepared.binaries.values_mut() {
            b.functions.sort_by_key(|f| f.address);
        }
        if prepared.binaries.values().all(|b| b.functions.is_empty()) {
            bail!("{build}/{project}: no eligible Go source functions");
        }
        // Keep every binary/variant in the verified manifest, but never
        // ask an adapter to decompile an empty target list.
        prepared.binaries.retain(|_, b| {
            if b.functions.is_empty() {
                add(&mut summary.stats, "binaries_without_targets");
                false
            } else {
                true
            }
        });
        write(
            &root.join(format!("truth/{build}/{project}/targets.json")),
            &serde_json::to_vec_pretty(&prepared)?,
        )?;
        units += 1;
    }
    ensure!(units > 0, "no Go units match requested builds");
    summary.stats.insert(
        "duplicate_instances".into(),
        summary.stats["eligible_instances"] - summary.stats["eligible_rows"],
    );
    summary.stats.insert(
        "x_over_cap".into(),
        summary.stats["eligible_rows"] - summary.stats["rows"],
    );
    write(
        &root.join("provenance/code-bytes.json"),
        &serde_json::to_vec_pretty(&sizes)?,
    )?;
    write(
        &root.join("provenance/preparation.json"),
        &serde_json::to_vec_pretty(&summary)?,
    )?;
    let manifest = manifest::build(root, &provenance)?;
    manifest::write(&manifest, &stage.path().join("manifest.jsonl.gz"))?;
    std::fs::rename(stage.keep(), out)?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_list_is_required_and_file_hashes_are_checked() {
        assert!(serde_json::from_str::<Binary>(r#"{"file":"main","import_path":"p"}"#).is_err());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("main.go"), "package main\n").unwrap();
        let mut b = Binary {
            file: "main".into(),
            import_path: "example.org/p".into(),
            compilation_inputs: vec![Package {
                import_path: "example.org/p".into(),
                name: "main".into(),
                project_owned: true,
                module: Some("example.org/p".into()),
                version: None,
                replacement: None,
                files: vec![InputFile {
                    path: "main.go".into(),
                    sha256: sha256_bytes(b"package main\n"),
                }],
            }],
        };
        assert!(sources(dir.path(), &b)
            .unwrap()
            .contains_key("example.org/p/main.go"));
        b.compilation_inputs[0].files[0].sha256 = "wrong".into();
        assert!(sources(dir.path(), &b).is_err());
        b.compilation_inputs[0].files[0].path = "../outside.go".into();
        assert!(sources(dir.path(), &b).is_err());
    }

    /// A screened tree, the qualification record the github-osi gate wrote for
    /// it, and a build that read one plain and three replaced modules.
    fn screened() -> (tempfile::TempDir, serde_json::Value, Vec<Binary>) {
        let tree = tempfile::tempdir().unwrap();
        for rel in [
            "LICENSE",
            "staging/COPYING",
            "staging/api/a.go",
            "vendor/a.org/x/LICENSE",
            "vendor/f.org/y/COPYING",
            "vendor/r.org/api/a.go",
            "vendor/r.org/own/LICENSE",
        ] {
            let p = tree.path().join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let record = serde_json::json!({
            "commit": "0".repeat(40), "lang": "go", "license": "GPL-3.0",
            "license_gate": "github-osi", "license_files": ["LICENSE", "staging/COPYING"],
            "dependency_license_record": {"dependencies": {
                "a.org/x@v1.0.0": {"dir": "vendor/a.org/x", "files": ["vendor/a.org/x/LICENSE"]},
                "f.org/y@v1.0.0": {"dir": "vendor/f.org/y", "files": ["vendor/f.org/y/COPYING"],
                                   "replacement": {"Path": "s.org/y", "Version": "v1.2.0"}},
                "r.org/api@v0.0.0": {"dir": "vendor/r.org/api", "files": [],
                                     "replacement": {"Path": "./staging/api", "Version": null},
                                     "repository_files": ["staging/COPYING"]},
                "r.org/own@v0.0.0": {"dir": "vendor/r.org/own", "files": ["vendor/r.org/own/LICENSE"],
                                     "replacement": {"Path": "./own", "Version": null}}
            }, "outside_every_dependency": []}
        });
        let pkg =
            |module: Option<&str>, version: Option<&str>, owned: bool, r: serde_json::Value| {
                serde_json::json!({
                    "import_path": module.unwrap_or("fmt"), "name": "n", "project_owned": owned,
                    "module": module, "version": version, "replacement": r, "files": []
                })
            };
        let null = serde_json::Value::Null;
        let build = serde_json::json!([{"file": "p", "import_path": "example.org/p", "compilation_inputs": [
            pkg(None, None, false, null.clone()),
            pkg(Some("example.org/p"), None, true, null.clone()),
            pkg(Some("a.org/x"), Some("v1.0.0"), false, null),
            pkg(Some("f.org/y"), Some("v1.0.0"), false, serde_json::json!({"Path": "s.org/y", "Version": "v1.2.0"})),
            pkg(Some("r.org/api"), Some("v0.0.0"), false, serde_json::json!({"Path": "./staging/api", "Version": null})),
            pkg(Some("r.org/own"), Some("v0.0.0"), false, serde_json::json!({"Path": "./own", "Version": null})),
        ]}]);
        (tree, record, serde_json::from_value(build).unwrap())
    }

    // M2-D25 and M2-D30: qualification decided the licences (copyleft
    // included) and which replaced modules are pinned; preparation holds the
    // build to that record, with no licence list of its own
    #[test]
    fn licence_and_replacements_follow_the_qualification_record() {
        let (tree, record, bins) = screened();
        licence_evidence(&record, tree.path(), "GPL-3.0", &bins).unwrap();
        for bad in ["NOASSERTION", "", "MIT"] {
            let e = licence_evidence(&record, tree.path(), bad, &bins).unwrap_err();
            assert!(format!("{e:#}").contains("project licence"), "{bad}: {e:#}");
        }
        let mut other = record.clone();
        other["license"] = "NOASSERTION".into();
        assert!(licence_evidence(&other, tree.path(), "NOASSERTION", &bins).is_err());
    }

    #[test]
    fn licence_evidence_must_be_this_trees_and_this_builds() {
        type Edit<'a> = &'a dyn Fn(&mut serde_json::Value);
        let refused = |edit: Edit, why: &str| {
            let (tree, mut record, bins) = screened();
            edit(&mut record);
            let e = licence_evidence(&record, tree.path(), "GPL-3.0", &bins).unwrap_err();
            assert!(format!("{e:#}").contains(why), "{why}: {e:#}");
        };
        fn dep<'a>(r: &'a mut serde_json::Value, name: &str) -> &'a mut serde_json::Value {
            &mut r["dependency_license_record"]["dependencies"][name]
        }
        // the pilot's format (classified texts) is no github-osi record
        refused(
            &|r| *r = serde_json::json!({"dependency_licenses": [], "dependency_license_bad": []}),
            "github-osi",
        );
        refused(&|r| r["license_gate"] = "cpp7".into(), "github-osi");
        refused(
            &|r| r["license_files"] = serde_json::json!([]),
            "no project licence files",
        );
        refused(
            &|r| r["license_files"] = serde_json::json!(["../LICENSE"]),
            "not in the tree",
        );
        refused(
            &|r| {
                r["dependency_license_record"]["dependencies"]
                    .as_object_mut()
                    .unwrap()
                    .remove("a.org/x@v1.0.0");
            },
            "no qualification record",
        );
        refused(
            &|r| dep(r, "a.org/x@v1.0.0")["dir"] = "vendor/f.org/y".into(),
            "module directory",
        );
        refused(
            &|r| dep(r, "a.org/x@v1.0.0")["files"] = serde_json::json!([]),
            "no licence file of its own",
        );
        refused(
            &|r| dep(r, "a.org/x@v1.0.0")["files"] = serde_json::json!(["LICENSE"]),
            "outside its module",
        );
        // a fork needs its own licence file: the project's never covers it
        refused(
            &|r| {
                let d = dep(r, "f.org/y@v1.0.0");
                d["files"] = serde_json::json!([]);
                d["repository_files"] = serde_json::json!(["LICENSE"]);
            },
            "no licence file of its own",
        );
        // what replaces a module is what qualification saw
        for r in [
            serde_json::Value::Null,
            serde_json::json!({"Path": "s.org/y", "Version": "v1.2.1"}),
        ] {
            refused(
                &|x| dep(x, "f.org/y@v1.0.0")["replacement"] = r.clone(),
                "what replaces it",
            );
        }
        refused(
            &|r| {
                dep(r, "a.org/x@v1.0.0")["replacement"] =
                    serde_json::json!({"Path": "./a", "Version": null})
            },
            "what replaces it",
        );
        // a repository directory: a licence file at or above it, in the tree
        for (files, why) in [
            (serde_json::json!([]), "no licence file"),
            (serde_json::json!(["vendor/a.org/x/LICENSE"]), "not above"),
            (
                serde_json::json!(["staging/api/COPYING"]),
                "not in the tree",
            ),
        ] {
            refused(
                &|r| dep(r, "r.org/api@v0.0.0")["repository_files"] = files.clone(),
                why,
            );
        }
    }

    #[test]
    fn a_replacement_directory_never_leaves_the_repository() {
        for (path, want) in [
            ("./staging/api", "staging/api"),
            ("./a/../b", "b"),
            ("./", ""),
        ] {
            assert_eq!(repository_dir(path).unwrap(), Path::new(want), "{path}");
        }
        for path in ["../x", "/etc", "./a/../../b", ".."] {
            assert!(repository_dir(path).is_err(), "{path}");
        }
        let (tree, mut record, mut bins) = screened();
        let out = serde_json::json!({"Path": "../own", "Version": null});
        record["dependency_license_record"]["dependencies"]["r.org/own@v0.0.0"]["replacement"] =
            out.clone();
        bins[0].compilation_inputs[5].replacement = Some(out);
        let e = licence_evidence(&record, tree.path(), "GPL-3.0", &bins).unwrap_err();
        assert!(format!("{e:#}").contains("leaves the repository"), "{e:#}");
    }

    fn record(arch: &str, goarch: &str, level: (&str, &str)) -> Build {
        let mut env = serde_json::json!({
            "CGO_ENABLED": "0", "GOOS": "linux", "GOARCH": goarch, "GOFLAGS": "",
            "GOPROXY": "off", "GOTOOLCHAIN": "local", "GOEXPERIMENT": "", "GOSUMDB": "off",
            "GOENV": "off", "GOWORK": "off", "GOPRIVATE": "", "GONOPROXY": "none"
        });
        env[level.0] = level.1.into();
        serde_json::from_value(serde_json::json!({
            "input_schema": 1, "language": "go", "compiler": "gc", "arch": arch,
            "config": "Nl", "flags": "-gcflags=all=-N -l", "go_version": "go version go1.27.4 linux/amd64",
            "success": true, "env": env,
            "fixed_args": "-mod=vendor -trimpath -buildmode=exe -buildvcs=false", "build_tags": [],
            "binaries": [{"file": "p", "import_path": "example.org/p", "compilation_inputs": []}]
        }))
        .unwrap()
    }

    #[test]
    fn a_go_build_record_names_its_architecture_and_its_environment_agrees() {
        let amd64 = record("x86_64", "amd64", ("GOAMD64", "v1"));
        assert!(validate_build(&amd64, "gc-Nl").is_ok());
        assert!(validate_build(&amd64, "aarch64-gc-Nl").is_err());
        let arm64 = record("aarch64", "arm64", ("GOARM64", "v8.0"));
        assert!(validate_build(&arm64, "aarch64-gc-Nl").is_ok());
        assert!(validate_build(&arm64, "gc-Nl").is_err());
        // an arm64 build recorded with amd64's level, or an architecture
        // FreshBench does not build Go for, is refused
        assert!(validate_build(
            &record("aarch64", "arm64", ("GOAMD64", "v1")),
            "aarch64-gc-Nl"
        )
        .is_err());
        assert!(validate_build(
            &record("aarch64", "amd64", ("GOARM64", "v8.0")),
            "aarch64-gc-Nl"
        )
        .is_err());
        assert!(validate_build(&record("i686", "386", ("GO386", "sse2")), "i686-gc-Nl").is_err());
    }

    #[test]
    fn go_build_name_and_variant_manifest_are_explicit() {
        assert_eq!(
            crate::rows::split_build("gc-Nl").unwrap(),
            ("x86_64".into(), "gc".into(), "Nl".into())
        );
        let entry = manifest::classify("stripped-no-pclntab/gc-Nl/p/bin");
        assert_eq!(entry.kind, "stripped_no_pclntab");
        assert_eq!(entry.project.as_deref(), Some("p"));
        assert!(verify_no_pclntab(b"non-elf", b"non-elf").is_err());
    }

    /// Rows as (source CFG nodes, row key); the kept indices, in order.
    fn kept(rows: &[(Option<u32>, String)], rows_cap: usize, by_band: bool) -> Vec<usize> {
        let refs: Vec<(Option<u32>, &str)> = rows.iter().map(|(n, k)| (*n, k.as_str())).collect();
        capped(
            &refs,
            RowCap {
                rows: rows_cap,
                by_function_band: by_band,
            },
        )
    }

    /// Five rows in each of the six function bands; the key orders them by
    /// band first, so a plain cap would take the first band only.
    fn six_bands() -> Vec<(Option<u32>, String)> {
        [2u32, 4, 10, 30, 60, 200]
            .iter()
            .enumerate()
            .flat_map(|(band, n)| (0..5).map(move |i| (Some(*n), format!("{band}{i}"))))
            .collect()
    }

    #[test]
    fn a_stratified_cap_gives_every_function_band_an_equal_share_in_key_order() {
        let rows = six_bands();
        assert_eq!(
            kept(&rows, 12, true),
            [0, 1, 5, 6, 10, 11, 15, 16, 20, 21, 25, 26]
        );
        // unstratified: the smallest keys
        assert_eq!(kept(&rows, 7, false), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn places_a_band_cannot_fill_and_the_remainder_go_to_the_rest_in_key_order() {
        let mut rows = six_bands();
        // the last band has one row: one of its two places is free
        rows.truncate(26);
        // 14 = 2 per band (11 rows kept) + the 3 smallest remaining keys
        assert_eq!(
            kept(&rows, 14, true),
            [0, 1, 2, 3, 4, 5, 6, 10, 11, 15, 16, 20, 21, 25]
        );
    }

    #[test]
    fn a_row_without_a_source_cfg_is_taken_only_from_the_shared_places() {
        let mut rows: Vec<(Option<u32>, String)> =
            "abcdefg".chars().map(|k| (None, k.to_string())).collect();
        rows.push((Some(2), "x".into()));
        rows.push((Some(4), "y".into()));
        // one place per band for x and y, the other four by key
        assert_eq!(kept(&rows, 6, true), [0, 1, 2, 3, 7, 8]);
    }

    #[test]
    fn the_rule_says_the_cap_and_whether_it_is_by_function_band() {
        let cap = |r: &str| RowCap::from_rule(r.as_bytes());
        let by_band = cap(
            r#"{"max_rows_per_project_build": 150, "strata": {"row_cap_by_function_band": true}}"#,
        )
        .unwrap();
        assert_eq!((by_band.rows, by_band.by_function_band), (150, true));
        let plain = cap(r#"{"max_rows_per_project_build": 150}"#).unwrap();
        assert_eq!((plain.rows, plain.by_function_band), (150, false));
        assert!(cap(r#"{"strata": {"row_cap_by_function_band": true}}"#).is_err());
        assert!(cap(
            r#"{"max_rows_per_project_build": 150, "strata": {"row_cap_by_function_band": "yes"}}"#
        )
        .is_err());
    }
}
