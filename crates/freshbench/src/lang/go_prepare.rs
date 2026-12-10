//! Diagnostic Go corpus preparation from a pinned, compiler-input-recorded
//! raw pilot. Selection never reads the stripped/decompiler outputs.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path};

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
    refused: Vec<Refusal>,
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

fn validate_build(b: &Build, build: &str) -> Result<()> {
    ensure!(
        b.input_schema == 1
            && b.language == "go"
            && b.compiler == "gc"
            && b.arch == "x86_64"
            && b.success
            && !b.binaries.is_empty()
            && b.build_tags.is_empty()
            && b.go_version.starts_with("go version go")
            && build == format!("gc-{}", b.config)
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
        ("GOARCH", "amd64"),
        ("GOAMD64", "v1"),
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

/// Prepare all selected units into a new assembled corpus, retaining explicit
/// refusal reasons and the exact raw build records. No milestone publication.
pub fn prepare(
    pilot: &crate::pilot::Opened,
    out: &Path,
    only: &[String],
    zstd: &str,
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
            license.get("commit").and_then(|v| v.as_str()) == Some(commit)
                && license.get("lang").and_then(|v| v.as_str()) == Some("go")
                && license
                    .get("dependency_licenses")
                    .and_then(|v| v.as_array())
                    .is_some()
                && license
                    .get("dependency_license_bad")
                    .and_then(|v| v.as_array())
                    .is_some_and(Vec::is_empty),
            "dependency licence gate missing or failed"
        );
        let licensed: BTreeSet<_> = license["dependency_licenses"]
            .as_array()
            .context("dependency list missing")?
            .iter()
            .filter_map(|d| {
                let spdx = d.get("license")?.as_str()?;
                if !matches!(
                    spdx,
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
                    return None;
                }
                Some((d.get("module")?.as_str()?, d.get("version")?.as_str()?))
            })
            .collect();
        for b in &meta.binaries {
            for p in &b.compilation_inputs {
                if !p.project_owned {
                    if let Some(m) = p.module.as_deref() {
                        ensure!(
                            p.replacement.is_none()
                                && p.version
                                    .as_deref()
                                    .is_some_and(|v| licensed.contains(&(m, v))),
                            "unlicensed or replaced compiled dependency {m}"
                        );
                    }
                }
            }
        }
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
        let tree = work.path().join(&project);
        if !tree.exists() {
            crate::pilot::extract(zstd, &pilot.root.join(&archive), &tree)?;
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
        let mut chosen: BTreeMap<(String, u32, String), (String, SelectedFunction, String)> =
            BTreeMap::new();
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
            let sources = sources(&tree, bin)?;
            let sites = sites(&data)?;
            let subs = crate::dwarf::subprograms(&data)?;
            let mut addr_count = BTreeMap::new();
            let mut name_count = BTreeMap::new();
            for sub in &subs {
                *addr_count.entry(sub.entry).or_insert(0) += 1;
                if let Some(n) = &sub.name {
                    *name_count.entry(n.clone()).or_insert(0) += 1;
                }
            }
            let symbols = crate::identity::function_symbols(&data)?;
            for sub in subs {
                add(&mut summary.stats, "dies_with_code");
                let result = (|| -> Result<(SelectedFunction, String), String> {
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
                    crate::lang::go::function(&src.text, path, *line, name)?;
                    let source_path = format!(
                        "sources/x86_64/{project}/{}.{}.go",
                        src.hash,
                        sha256_bytes(path.as_bytes())
                    );
                    let f = SelectedFunction {
                        name: name.clone(),
                        source: path.clone(),
                        address: sub.entry,
                        high_pc: Some(sub.ranges[0].1),
                        selection_key: crate::prepare::selection_key(
                            &project,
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
                    Ok((f, src.text.clone()))
                })();
                match result {
                    Ok((f, text)) => {
                        add(&mut summary.stats, "eligible_instances");
                        let key = (
                            f.source.clone(),
                            f.line.context("missing selected line")?,
                            f.name.clone(),
                        );
                        let hash = sha256_bytes(
                            format!("{}\0{}\0{}", bin.file, f.address, sub.die_offset).as_bytes(),
                        );
                        write(&root.join(&f.source_path), text.as_bytes())?;
                        let replace = chosen.get(&key).is_none_or(|(old, _, _)| hash < *old);
                        if replace {
                            chosen.insert(key, (hash, f, bin.file.clone()));
                        }
                    }
                    Err(reason) => {
                        add(&mut summary.stats, &reason);
                        summary.refused.push(Refusal {
                            binary: format!("{build}/{project}/{}", bin.file),
                            die: sub.die_offset,
                            entry: sub.entry,
                            name: sub.name,
                            reason,
                        });
                    }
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
        for (_, f, bin) in chosen.into_values() {
            prepared
                .binaries
                .get_mut(&bin)
                .context("chosen binary missing")?
                .functions
                .push(f);
            add(&mut summary.stats, "rows");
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
        summary.stats["eligible_instances"] - summary.stats["rows"],
    );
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
}
