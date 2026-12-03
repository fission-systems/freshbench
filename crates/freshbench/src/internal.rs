//! Internal comparison runs: a Fission-only run beside other tools' results
//! carried forward from an earlier sweep.
//!
//! The published leaderboard takes every tool from one sweep. A run that
//! re-measures one tool and carries the rest from an earlier sweep is a useful
//! internal comparison (a Fission change costs one tool's jobs instead of a
//! sweep) but its table mixes runs of different dates, so it must never reach
//! the leaderboard. Such a run is marked: an `INTERNAL.json` in its directory,
//! and `"internal": true` in every provenance it carries
//! (`ci/internal_carry.py`). [`refuse_internal_input`] is the rule the official
//! `report` (and `provenance meta`, `speed`) apply, the same shape as
//! `sample::refuse_sample_input`; `ci/leaderboard_gate.py::refuse_internal`
//! is the same rule for the publication gate. [`compare`] is the only thing that
//! reads such a run, and writes text for the maintainers, never a site.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use crate::rows::Table;

pub const MARKER: &str = "INTERNAL.json";

/// Whether a `provenance.json` makes its run internal. Fails closed: a file
/// that cannot be read or parsed, or an `internal` that is anything but the
/// boolean `false`, counts as internal (the gate's Python side is the same
/// rule); a file that does not exist, or has no `internal`, does not.
fn says_internal(p: &Path) -> bool {
    if !p.is_file() {
        return false;
    }
    match std::fs::read(p)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    {
        None => true,
        Some(v) => match v.get("internal") {
            None => false,
            Some(serde_json::Value::Bool(false)) => false,
            Some(_) => true,
        },
    }
}

/// Refuse an input directory that is, holds or sits in an internal run: an
/// `INTERNAL.json` in it, its parent or grandparent, or anywhere below it, or a
/// `provenance.json` that says `"internal": true` in the same places.
pub fn refuse_internal_input(dir: &Path) -> Result<()> {
    let abs = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let mut found: Option<PathBuf> = None;
    for d in abs.ancestors().take(3) {
        let m = d.join(MARKER);
        let prov = d.join("provenance.json");
        if m.is_file() {
            found = Some(m);
            break;
        }
        // the job's provenance sits beside its rows/ directory
        if says_internal(&prov) {
            found = Some(prov);
            break;
        }
    }
    if found.is_none() && abs.is_dir() {
        crate::rows::walk_sorted(&abs, &mut |p| {
            if found.is_some() {
                return;
            }
            match p.file_name().and_then(|n| n.to_str()) {
                Some(MARKER) => found = Some(p.to_path_buf()),
                Some("provenance.json") if says_internal(p) => found = Some(p.to_path_buf()),
                _ => {}
            }
        })?;
    }
    match found {
        Some(f) => bail!(
            "internal comparison runs mix sweeps and are never part of the published report: {}",
            f.display()
        ),
        None => Ok(()),
    }
}

/// What one tool shows in an internal comparison.
#[derive(Debug, Default, PartialEq)]
pub struct ToolLine {
    pub rows: usize,
    pub scored: usize,
    pub perfect: usize,
    pub ged_sum: f64,
}

impl ToolLine {
    pub fn mean_ged(&self) -> Option<f64> {
        (self.scored > 0).then(|| self.ged_sum / self.scored as f64)
    }
}

pub fn lines(table: &Table) -> BTreeMap<String, ToolLine> {
    let mut out: BTreeMap<String, ToolLine> = BTreeMap::new();
    for per in table.values() {
        for (tool, r) in per {
            let l = out.entry(tool.clone()).or_default();
            l.rows += 1;
            if let Some(g) = r.scored_ged() {
                l.scored += 1;
                l.ged_sum += g;
            }
            if r.union_perfect() {
                l.perfect += 1;
            }
        }
    }
    out
}

/// The marker's own words, for the table's header.
pub fn marker_note(run: &Path) -> Result<serde_json::Value> {
    Ok(serde_json::from_slice(&std::fs::read(run.join(MARKER))?)?)
}

/// Text for the maintainers: the re-measured tool against its own earlier
/// numbers, and the carried tools beside it. Never HTML, never the site.
/// `run` is an internal run directory (`INTERNAL.json`, `dl/`, `baseline/`).
pub fn compare(run: &Path) -> Result<String> {
    let note = marker_note(run)?;
    let fresh_tool = note
        .get("fresh_tool")
        .and_then(|v| v.as_str())
        .unwrap_or("?")
        .to_string();
    let now = lines(&crate::rows::load_table(&run.join("dl"))?);
    let before = if run.join("baseline").is_dir() {
        lines(&crate::rows::load_table(&run.join("baseline"))?)
    } else {
        BTreeMap::new()
    };
    let mut s = String::new();
    s.push_str("INTERNAL COMPARISON - not a ranking, not published, never on the site.\n");
    s.push_str(&format!(
        "{fresh_tool} was re-measured in this run; every other tool is carried from sweep(s) {}.\n\n",
        note.get("carried_from")
            .map(|v| v.to_string())
            .unwrap_or_default()
    ));
    s.push_str("| tool | source | rows | scored | perfect | mean GED (scored) |\n|---|---|---|---|---|---|\n");
    let fmt = |l: &ToolLine| {
        format!(
            "{} | {} | {} | {}",
            l.rows,
            l.scored,
            l.perfect,
            l.mean_ged().map_or("-".into(), |g| format!("{g:.2}"))
        )
    };
    for (tool, l) in &now {
        let source = if *tool == fresh_tool {
            "this run"
        } else {
            "carried"
        };
        s.push_str(&format!("| {tool} | {source} | {} |\n", fmt(l)));
    }
    if let Some(b) = before.get(&fresh_tool) {
        s.push_str(&format!("| {fresh_tool} | earlier sweep | {} |\n", fmt(b)));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let run = d.path().join("internal-run");
        let rows = run.join("dl").join("eval-x").join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        std::fs::write(rows.join("a.jsonl"), "").unwrap();
        (d, run, rows)
    }

    #[test]
    fn an_unmarked_directory_is_not_refused() {
        let (_d, run, rows) = dirs();
        refuse_internal_input(&rows).unwrap();
        refuse_internal_input(&run).unwrap();
    }

    /// The marker beside the input, above it (parent and grandparent), and below it.
    #[test]
    fn the_marker_refuses_beside_above_and_below_the_input() {
        for (place, input) in [
            ("beside", "dl/eval-x/rows/a.jsonl.d"),
            ("parent", "dl/eval-x/rows"),
            ("grandparent", "dl/eval-x/rows"),
            ("below", "."),
        ] {
            let (_d, run, _rows) = dirs();
            let (marker_dir, input) = match place {
                "beside" => {
                    std::fs::create_dir_all(run.join(input)).unwrap();
                    (run.join(input), run.join(input))
                }
                "parent" => (run.join("dl/eval-x"), run.join(input)),
                "grandparent" => (run.join("dl"), run.join(input)),
                _ => (run.join("dl/eval-x/rows"), run.clone()),
            };
            refuse_internal_input(&input).unwrap();
            std::fs::write(marker_dir.join(MARKER), r#"{"internal":true}"#).unwrap();
            let e = refuse_internal_input(&input).unwrap_err().to_string();
            assert!(
                e.contains("never part of the published report"),
                "{place}: {e}"
            );
        }
    }

    /// Four levels up is not near enough to count: only a parent, a grandparent
    /// or anything below.
    #[test]
    fn a_marker_further_up_than_the_grandparent_is_not_this_inputs() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(MARKER), "{}").unwrap();
        let deep = d.path().join("a/b/c/rows");
        std::fs::create_dir_all(&deep).unwrap();
        refuse_internal_input(&deep).unwrap();
    }

    #[test]
    fn a_provenance_that_says_internal_is_refused_and_one_that_does_not_is_not() {
        let (_d, _run, rows) = dirs();
        let art = rows.parent().unwrap();
        for (text, refused) in [
            (r#"{"tool":"a"}"#, false),
            (r#"{"tool":"a","internal":false}"#, false),
            (r#"{"tool":"a","internal":true}"#, true),
            // fails closed: unreadable, or anything but the boolean false
            (r#"{"tool":"a","internal":"false"}"#, true),
            (r#"{"tool":"a","internal":0}"#, true),
            (r#"{"tool":"a","internal":null}"#, true),
            ("{not json", true),
            ("", true),
        ] {
            std::fs::write(art.join("provenance.json"), text).unwrap();
            assert_eq!(refuse_internal_input(&rows).is_err(), refused, "{text}");
            assert_eq!(refuse_internal_input(art).is_err(), refused, "{text}");
        }
    }

    #[test]
    fn compare_names_what_was_measured_and_what_was_carried() {
        let d = tempfile::tempdir().unwrap();
        let run = d.path();
        let row = |tool: &str, f: &str| {
            format!(
                r#"{{"project":"p","arch":"x86_64","compiler":"gcc","config":"O0","binary":"b","function":"{f}","tool":"{tool}","outcome":"no_output","scorer":"s","failure":"timeout"}}"#
            )
        };
        for (dir, tool) in [
            ("dl/eval-a/rows", "other"),
            ("dl/eval-f/rows", "fission"),
            ("baseline/eval-f/rows", "fission"),
        ] {
            let p = run.join(dir);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(
                p.join("t.jsonl"),
                format!("{}\n{}\n", row(tool, "f1"), row(tool, "f2")),
            )
            .unwrap();
        }
        std::fs::write(
            run.join(MARKER),
            r#"{"internal":true,"fresh_tool":"fission","carried_from":[111]}"#,
        )
        .unwrap();
        let text = compare(run).unwrap();
        assert!(
            text.starts_with("INTERNAL COMPARISON - not a ranking, not published"),
            "{text}"
        );
        assert!(text.contains("| other | carried | 2 |"), "{text}");
        assert!(text.contains("| fission | this run | 2 |"), "{text}");
        assert!(text.contains("| fission | earlier sweep | 2 |"), "{text}");
        assert!(text.contains("[111]"), "{text}");
    }
}
