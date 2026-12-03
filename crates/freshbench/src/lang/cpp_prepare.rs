//! A C++ build as a prepared tree: the rows `cpp_select` chose, the binaries
//! they are in (unstripped for grading, stripped for the tool) and the
//! preprocessed TU each was read in.
//!
//! The tree is the layout `prepare.rs` writes for C and `corpus::assemble`
//! merges into a corpus (`<build>/{binaries,stripped,manifest.json}` and
//! `sources/<project>/`), with `language: cpp` and, per function, its
//! declaration line, qualified name and linkage name. Which functions are rows
//! is decided here and in `cpp_select`, and nowhere else, so this file is part
//! of the cpp scorer id.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::lang::cpp_select::{self, Selection};
use crate::language::Language;
use crate::manifest::sha256_bytes;
use crate::prepare::{
    selection_key, verify_strip, PreparedBinary, PreparedBuild, SelectedFunction,
};
use crate::rows::build_name;

/// One build of one project, as the pilot holds it.
pub struct Input<'a> {
    pub project: &'a str,
    pub arch: &'a str,
    pub compiler: &'a str,
    pub config: &'a str,
    pub flags: &'a str,
    pub compiler_version: &'a str,
    /// the directory the build ran in (the prefix of every source path in DWARF)
    pub work_dir: &'a str,
    /// (binary file name, unstripped, stripped)
    pub binaries: Vec<(String, PathBuf, PathBuf)>,
    /// `tu_log.jsonl` of the build and the directory of its `.ii` files
    pub tu_log: &'a str,
    pub ii_dir: &'a Path,
    /// the command that stripped the binaries (provenance only)
    pub strip_tool: &'a str,
}

/// Select the rows of the build and write `<out>/<build>/` and the TUs the
/// rows were read in under `<out>/sources/<project>/`.
pub fn prepare_build(inp: &Input, out: &Path) -> Result<Selection> {
    let mut unstripped: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, path, _) in &inp.binaries {
        unstripped.push((
            name.clone(),
            std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
        ));
    }
    let tus = cpp_select::read_tus(inp.tu_log, inp.ii_dir);
    let sel = cpp_select::select(&unstripped, &tus, inp.work_dir, inp.compiler, inp.config)?;
    let build = build_name(inp.arch, inp.compiler, inp.config);
    let odir = out.join(&build);
    let srcdir = out.join("sources").join(inp.project);
    std::fs::create_dir_all(odir.join("binaries"))?;
    std::fs::create_dir_all(odir.join("stripped"))?;
    std::fs::create_dir_all(&srcdir)?;
    let mut pb = PreparedBuild {
        language: Language::Cpp,
        project: inp.project.to_string(),
        arch: inp.arch.to_string(),
        compiler: inp.compiler.to_string(),
        config: inp.config.to_string(),
        flags: inp.flags.to_string(),
        compiler_version: inp.compiler_version.to_string(),
        binaries: BTreeMap::new(),
    };
    for (name, original, stripped_path) in &inp.binaries {
        let rows: Vec<_> = sel.rows.iter().filter(|r| &r.inst.binary == name).collect();
        if rows.is_empty() {
            continue;
        }
        let data = &unstripped.iter().find(|(n, _)| n == name).unwrap().1;
        let stripped = std::fs::read(stripped_path)
            .with_context(|| format!("read {}", stripped_path.display()))?;
        // the stripped file must be the unstripped one with symbols and debug
        // information gone and every code byte kept
        verify_strip(data, &stripped).with_context(|| format!("{build}/{name}"))?;
        std::fs::write(odir.join("binaries").join(name), data)?;
        std::fs::write(odir.join("stripped").join(name), &stripped)?;
        let mut functions = Vec::new();
        for r in rows {
            let text = std::fs::read(&r.tu).with_context(|| format!("read {}", r.tu.display()))?;
            let stem = r
                .inst
                .unit_source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("tu");
            // named by the bytes, so the file is exactly what was read
            let rel = format!(
                "sources/{}/{}.{stem}.ii",
                inp.project,
                &sha256_bytes(&text)[..16]
            );
            let dst = out.join(&rel);
            if !dst.exists() {
                std::fs::write(&dst, &text)?;
            }
            functions.push(SelectedFunction {
                name: r.function.clone(),
                source: r.inst.source.clone(),
                address: r.inst.entry,
                high_pc: r.inst.high_pc,
                selection_key: selection_key(inp.project, &r.inst.source, &r.function),
                thumb: false,
                tu_sha256: r.tu_sha256.clone(),
                source_path: rel,
                die_offset: Some(r.inst.die),
                cu_offset: Some(r.inst.cu),
                ranges: r.inst.ranges.clone(),
                line: Some(r.inst.line),
                qualified_name: Some(r.inst.qualified.clone()),
                linkage_name: r.inst.linkage.clone(),
            });
        }
        functions.sort_by(|a, b| (a.address, &a.name).cmp(&(b.address, &b.name)));
        pb.binaries.insert(
            name.clone(),
            PreparedBinary {
                sha256: sha256_bytes(data),
                stripped_sha256: sha256_bytes(&stripped),
                strip_tool: inp.strip_tool.to_string(),
                functions,
            },
        );
        let _ = original;
    }
    if pb.binaries.is_empty() {
        bail!("{build}: no function of {} is a row", inp.project);
    }
    std::fs::write(odir.join("manifest.json"), serde_json::to_vec_pretty(&pb)?)?;
    Ok(sel)
}
