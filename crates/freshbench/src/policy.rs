//! Which tools a published page may show.
//!
//! * Only decompilers listed in the tool registry (`ci/tools.json`), each with
//!   its upstream repository.
//! * Only maintained ones: the last commit on the upstream default branch is
//!   at most `max_idle_days` old at publication. An unmaintained project's
//!   numbers stay in the raw results but are not published, since nobody can
//!   act on them.
//! * No LLM-based decompilers in the ranking. The corpus is public, so a model
//!   may have seen it; LLM results would need their own track with its own
//!   contamination controls.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolInfo {
    /// upstream repository, `owner/name` on GitHub
    pub repo: String,
    /// the decompiler is (or uses) a large language model
    #[serde(default)]
    pub llm: bool,
    /// how provenance names the version a job ran: `{KEY}` is the pin `KEY`
    /// of `ci/pins.env` (see `provenance::tool_version`)
    #[serde(default)]
    pub version: Option<String>,
    /// The analysis tracks the tool exports (RFC `rfc-re-tool-tracks.md`, D6):
    /// declared before any result of the track exists and changed only by a
    /// reviewed PR. A track not listed is `not_applicable` for the tool: it
    /// is out of that track's denominator and is never scored as a failure.
    #[serde(default)]
    pub tracks: Vec<crate::export::Track>,
    /// The languages the tool takes part in (`rfc-multilang-corpus.md`);
    /// absent means C only.
    #[serde(default = "crate::export::default_languages")]
    pub languages: Vec<crate::export::Language>,
    /// Whether the tool's rows are in the published boundary table. `false`
    /// for an engine another entry already counts there (D12: radare2 core
    /// runs the boundary track only to export its tracks; r2dec's boundary rows
    /// are the same radare2 analysis, so the engine is counted once). The
    /// boundary job still runs and its rows are kept.
    #[serde(default = "yes")]
    pub boundaries: bool,
    /// Whether the tool decompiles. `false` for an analysis-only tool (reko,
    /// radare2 core, manifold, b2r2): it takes part in the boundary track and
    /// in the analysis tracks only, is marked "analysis only" in their tables
    /// and never appears in the decompilation ranking (RFC D11).
    #[serde(default = "yes")]
    pub decompile: bool,
    /// Whether the tool is in `sample.yml`'s default sample list. `false`
    /// leaves it out of the required set of a published sample (rev.ng).
    #[serde(default = "yes")]
    pub sample: bool,
    /// The registered tool whose engine this tool's list mode runs (r2dec:
    /// radare2, whose `aaa; aflj` r2dec's adapter lists). R5 counts that
    /// analysis once, under the engine's own entry (RFC D12, owner decision
    /// 2026-12-04): this tool's list-mode runs are not R5 entries, and the
    /// engine's entry is never filled with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
}

fn yes() -> bool {
    true
}

impl ToolInfo {
    /// Whether the tool declared `language` (absent in the registry: C only).
    pub fn takes_part_in(&self, language: crate::language::Language) -> bool {
        self.languages.contains(&language)
    }

    /// Whether the tool declared `track`.
    pub fn declares(&self, track: crate::export::Track) -> bool {
        self.tracks.contains(&track)
    }
}

/// The registry this build was made with (`ci/tools.json`), for what a command
/// must know whether or not it was given a registry file.
pub fn embedded_registry() -> BTreeMap<String, ToolInfo> {
    serde_json::from_str(include_str!("../../../ci/tools.json"))
        .expect("ci/tools.json is a registry of typed tools (tests/track_contract.rs)")
}

/// The boundary rows of `tools` that the table publishes: those of tools that
/// do not opt out in the registry (`ToolInfo::boundaries`), and, with the
/// tools that did, one note each.
pub fn boundary_tools(
    tools: &BTreeSet<String>,
    registry: &BTreeMap<String, ToolInfo>,
) -> (BTreeSet<String>, Vec<String>) {
    let mut notes = Vec::new();
    let keep = tools
        .iter()
        .filter(|t| {
            let out = registry.get(*t).is_some_and(|i| !i.boundaries);
            if out {
                notes.push(format!(
                    "{t}: its boundary rows are the same engine as another entry's and are not in the boundary table"
                ));
            }
            !out
        })
        .cloned()
        .collect();
    (keep, notes)
}

/// The tools of `tools` that take part in `language`'s table, and one note per
/// tool left out. A tool that never declared the language is `not_applicable`
/// there (RFC D8): it is not run, is not in the denominator and is never
/// scored 0 %. Declaring a language is a reviewed change to `ci/tools.json`
/// after a qualification run (`freshbench qualify-language`).
pub fn declared_in(
    tools: &BTreeSet<String>,
    registry: &BTreeMap<String, ToolInfo>,
    language: crate::language::Language,
) -> (BTreeSet<String>, Vec<String>) {
    let mut notes = Vec::new();
    let keep = tools
        .iter()
        .filter(|t| {
            let ok = registry.get(*t).is_some_and(|i| i.takes_part_in(language));
            if !ok {
                notes.push(format!(
                    "{t}: not declared for {language} in the tool registry: not applicable here, not scored"
                ));
            }
            ok
        })
        .cloned()
        .collect();
    (keep, notes)
}

/// Days since 1970-01-01 of a date that starts with `YYYY-MM-DD`.
pub fn days(date: &str) -> Result<i64> {
    let d = date
        .get(..10)
        .with_context(|| format!("{date}: not a date"))?;
    let p: Vec<i64> = d
        .split('-')
        .map(|x| x.parse::<i64>())
        .collect::<Result<_, _>>()
        .with_context(|| format!("{date}: not YYYY-MM-DD"))?;
    let [y, m, dd] = p[..] else {
        bail!("{date}: not YYYY-MM-DD");
    };
    // days from civil (Howard Hinnant's algorithm)
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + dd - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Ok(era * 146097 + doe - 719468)
}

/// The tools that may be published, and one note per tool left out.
pub fn publishable(
    tools: &BTreeSet<String>,
    registry: &BTreeMap<String, ToolInfo>,
    last_commit: &BTreeMap<String, String>,
    now: &str,
    max_idle_days: i64,
) -> Result<(BTreeSet<String>, Vec<String>)> {
    let today = days(now)?;
    let (mut keep, mut notes) = (BTreeSet::new(), Vec::new());
    for t in tools {
        let Some(info) = registry.get(t) else {
            notes.push(format!("{t}: not in the tool registry, not published"));
            continue;
        };
        if info.llm {
            notes.push(format!("{t}: LLM-based, not in this ranking"));
            continue;
        }
        let Some(last) = last_commit.get(t) else {
            notes.push(format!(
                "{t}: last upstream commit unknown ({}), not published",
                info.repo
            ));
            continue;
        };
        let idle = today - days(last)?;
        if idle > max_idle_days {
            notes.push(format!(
                "{t}: last upstream commit {} ({idle} days before {now}), unmaintained, not published",
                &last[..10.min(last.len())]
            ));
            continue;
        }
        keep.insert(t.clone());
    }
    Ok((keep, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(days("1970-01-01").unwrap(), 0);
        assert_eq!(days("2000-03-01").unwrap(), 11017);
        assert_eq!(
            days("2026-11-25T01:28:13Z").unwrap() - days("2025-11-25").unwrap(),
            365
        );
        assert!(days("2026-13").is_err());
    }

    #[test]
    fn an_engine_counted_elsewhere_is_left_out_of_the_boundary_table() {
        let reg: BTreeMap<String, ToolInfo> =
            serde_json::from_str(r#"{"a":{"repo":"o/a"},"e":{"repo":"o/e","boundaries":false}}"#)
                .unwrap();
        let tools: BTreeSet<String> = ["a", "e", "unregistered"].map(String::from).into();
        let (keep, notes) = boundary_tools(&tools, &reg);
        assert_eq!(keep, ["a", "unregistered"].map(String::from).into());
        assert_eq!(notes.len(), 1);
        assert!(notes[0].starts_with("e: "));
    }

    #[test]
    fn maintained_registered_non_llm_only() {
        let reg: BTreeMap<String, ToolInfo> = [
            ("a", false),
            ("old", false),
            ("bot", true),
            ("nodate", false),
        ]
        .into_iter()
        .map(|(t, llm)| {
            (
                t.to_string(),
                ToolInfo {
                    repo: format!("o/{t}"),
                    llm,
                    version: None,
                    tracks: vec![],
                    languages: crate::export::default_languages(),
                    boundaries: true,
                    decompile: true,
                    sample: true,
                    engine: None,
                },
            )
        })
        .collect();
        let last: BTreeMap<String, String> = [
            ("a", "2026-11-20T10:00:00Z"),
            ("old", "2024-01-02T00:00:00Z"),
            ("bot", "2026-11-24T00:00:00Z"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let tools: BTreeSet<String> = ["a", "old", "bot", "nodate", "stranger"]
            .into_iter()
            .map(String::from)
            .collect();
        let (keep, notes) = publishable(&tools, &reg, &last, "2026-11-25", 365).unwrap();
        assert_eq!(keep.into_iter().collect::<Vec<_>>(), ["a"]);
        assert_eq!(notes.len(), 4);
        assert!(notes
            .iter()
            .any(|n| n.starts_with("old:") && n.contains("unmaintained")));
        assert!(notes
            .iter()
            .any(|n| n.starts_with("bot:") && n.contains("LLM")));
        assert!(notes
            .iter()
            .any(|n| n.starts_with("stranger:") && n.contains("registry")));
    }

    #[test]
    fn a_language_table_has_the_tools_that_declared_the_language() {
        use crate::language::Language;
        let reg: BTreeMap<String, ToolInfo> = serde_json::from_str(
            r#"{"a":{"repo":"o/a","languages":["c","cpp"]},"b":{"repo":"o/b"},"c":{"repo":"o/c","languages":["cpp"]}}"#,
        )
        .unwrap();
        // absent means C only (every entry that exists today)
        assert_eq!(reg["b"].languages, vec![Language::C]);
        let tools: BTreeSet<String> = ["a", "b", "c", "d"].map(String::from).into();
        let (keep, notes) = declared_in(&tools, &reg, Language::Cpp);
        assert_eq!(keep, ["a", "c"].map(String::from).into());
        // b did not declare it, d is not registered: not applicable, with a note each
        assert_eq!(notes.len(), 2);
        assert!(
            notes.iter().all(|n| n.contains("not applicable")),
            "{notes:?}"
        );
        // for C the declaration is the default
        let (keep, _) = declared_in(&tools, &reg, Language::C);
        assert_eq!(keep, ["a", "b"].map(String::from).into());
    }

    /// RFC D8: a tool joins a language only after a qualification run.
    /// Go: `qualify-language.yml` run 51728786801 on `m2-go` (evaluate runs of
    /// commit a180836), certificates in `corpus/m2-go/qualification/`. No tool
    /// has one for C++ or Rust.
    #[test]
    fn a_tool_is_declared_for_a_language_only_with_its_qualification_run() {
        use crate::language::Language;
        let registry = embedded_registry();
        for l in Language::ALL.into_iter().filter(|l| !l.is_c()) {
            let declared: Vec<&str> = registry
                .iter()
                .filter(|(_, info)| info.takes_part_in(l))
                .map(|(name, _)| name.as_str())
                .collect();
            let qualified: &[&str] = match l {
                Language::Go => &[
                    "angr",
                    "borer",
                    "fission",
                    "ghidra",
                    "ghidra-rs",
                    "kuna",
                    "r2dec",
                    "unlace",
                    "zword",
                ],
                _ => &[],
            };
            assert_eq!(
                declared, qualified,
                "{l}: a declaration comes with its qualification run, cited here"
            );
        }
    }
}
