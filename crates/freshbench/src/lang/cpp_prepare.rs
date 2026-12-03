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
    /// at most this many rows per (project, build), the corpus's own rule
    /// (`max_rows_per_project_build` of `selection/<corpus>/rule.json`: 150
    /// for `m2-cpp`, CPP-4); None: every eligible function is a row, as in the
    /// C++ pilot, which has no cap
    pub row_cap: Option<usize>,
}

/// Which of the selection's rows have a Joern graph, and why the others do
/// not. Every row is counted once: `rows = joern_joined + the sum of the
/// joern_* reasons` (`cpp::JoernMiss`). The reasons and rust-joern's error
/// text are for the run's summary; a row with no source Joern graph is
/// `not_measured` on the Joern metric for every tool and is nobody's failure.
pub fn joern_report(sel: &mut Selection) {
    joern_report_with(sel, &crate::lang::cpp::joern_options());
}

/// [`joern_report`] with other rust-joern options (tests only need them to
/// make rust-joern fail on real input).
pub fn joern_report_with(sel: &mut Selection, options: &rust_joern::graph::Options) {
    use crate::lang::cpp::{function, joern_cfgs_with, joern_join, JoernMiss, JoernMissRow, Tu};
    let mut by_tu: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
    for (i, r) in sel.rows.iter().enumerate() {
        by_tu.entry(r.tu.clone()).or_default().push(i);
    }
    let mut joined = 0u64;
    let mut counts: BTreeMap<&'static str, u64> = BTreeMap::new();
    for (path, idxs) in by_tu {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tu = Tu::read(&path);
        if tu.is_none() {
            sel.diagnostics.push(format!(
                "{name}: the TU the selection read could not be read again"
            ));
        }
        let joern = match &tu {
            Some(t) => joern_cfgs_with(&t.text, options),
            None => Err(String::new()),
        };
        if let (Some(_), Err(e)) = (&tu, &joern) {
            sel.diagnostics
                .push(format!("rust-joern could not read {name}: {e}"));
        }
        for i in idxs {
            let r = &sel.rows[i];
            let miss = match tu
                .as_ref()
                .map(|t| function(t, &r.inst.source, r.inst.line, &r.inst.name))
            {
                Some(Ok(f)) => joern_join(&joern, &f).err(),
                // The selection read this function in this TU, so this pass
                // reading it again cannot fail unless the file changed under
                // us: a FreshBench-side reason of its own, never rust-joern's
                // (`joern_parse_error`) and never "no function at the site".
                _ => Some(JoernMiss::JoernSourceNotRead),
            };
            match miss {
                None => joined += 1,
                Some(m) => {
                    *counts.entry(m.reason()).or_default() += 1;
                    sel.joern_misses.push(JoernMissRow {
                        source: r.inst.source.clone(),
                        line: r.inst.line,
                        qualified: r.inst.qualified.clone(),
                        miss: m,
                    });
                }
            }
        }
    }
    sel.stats.insert("joern_joined".into(), joined);
    for reason in JOERN_REASONS {
        sel.stats
            .insert(reason.into(), counts.get(reason).copied().unwrap_or(0));
    }
}

/// Every reason a row can have no Joern graph (`cpp::JoernMiss::reason`):
/// `rows = joern_joined + the sum of these`.
pub const JOERN_REASONS: [&str; 5] = [
    "joern_parse_error",
    "joern_source_not_read",
    "joern_no_function_at_site",
    "joern_name_mismatch",
    "joern_ambiguous_site",
];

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
    let mut sel = cpp_select::select(&unstripped, &tus, inp.work_dir, inp.compiler, inp.config)?;
    // the corpus's row cap (CPP-4), before anything else is read for the rows;
    // without one every row stays, and the counts are written all the same
    cpp_select::cap_rows(&mut sel, inp.project, inp.row_cap.unwrap_or(usize::MAX));
    joern_report(&mut sel);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::cpp_select::{Instance, Selected};

    /// A row whose TU cannot be read again is `joern_source_not_read` (a
    /// FreshBench-side reason, with a diagnostic naming the TU), not "no
    /// function at the site" and not a rust-joern error.
    #[test]
    fn a_tu_that_cannot_be_read_again_is_its_own_reason() {
        let row = |name: &str| Selected {
            inst: Instance {
                binary: "b".into(),
                die: 1,
                cu: 0,
                entry: 0x1000,
                high_pc: None,
                ranges: vec![],
                ranges_only: false,
                name: name.into(),
                qualified: name.into(),
                linkage: None,
                source: "src/a.cpp".into(),
                line: 1,
                column: 1,
                holder: 0,
                templated: false,
                unit_source: PathBuf::from("/w/src/a.cpp"),
            },
            function: name.into(),
            tu: PathBuf::from("/nonexistent/gone.ii"),
            tu_sha256: String::new(),
            fingerprint: String::new(),
            nodes: 2,
            edges: 1,
            how: crate::lang::cpp_syntax::Joined::NameLine,
        };
        let mut sel = Selection {
            rows: vec![row("f"), row("g")],
            ..Default::default()
        };
        joern_report(&mut sel);
        assert_eq!(sel.stats["joern_source_not_read"], 2, "{:?}", sel.stats);
        assert_eq!(sel.stats["joern_joined"], 0);
        for r in ["joern_parse_error", "joern_no_function_at_site"] {
            assert_eq!(sel.stats[r], 0, "{r}");
        }
        assert_eq!(sel.joern_misses.len(), 2);
        assert!(sel
            .joern_misses
            .iter()
            .all(|m| m.miss.reason() == "joern_source_not_read"));
        assert_eq!(sel.diagnostics.len(), 1, "{:?}", sel.diagnostics);
        assert!(
            sel.diagnostics[0].contains("gone.ii"),
            "{:?}",
            sel.diagnostics
        );
    }
}
