//! Read-only diagnostics on scored rows and independently pinned corpus truth.
//! Neither diagnostic changes any metric, scorer cache, or publication ranking.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{ensure, Context, Result};
use serde::Serialize;

use crate::dataset::Target;
use crate::rows::{MetricStatus, Outcome, RowKey, Statuses, Table};

#[derive(Debug, Default, Serialize)]
pub struct ProvenanceCoverage {
    pub functions: u64,
    pub measured: u64,
    pub truth_gap: u64,
    pub no_output: u64,
    pub indexed_instructions: u64,
    pub mapped_instructions: u64,
    /// None when there is no eligible instruction population.
    pub coverage: Option<f64>,
}

impl ProvenanceCoverage {
    fn add(&mut self, total: Option<u64>, mapped: u64, no_output: bool) -> Result<()> {
        self.functions += 1;
        let Some(total) = total else {
            self.truth_gap += 1;
            return Ok(());
        };
        ensure!(
            mapped <= total,
            "mapped instructions exceed the pinned index"
        );
        self.measured += 1;
        self.no_output += u64::from(no_output);
        self.indexed_instructions += total;
        self.mapped_instructions += mapped;
        Ok(())
    }

    fn finish(&mut self) {
        self.coverage = (self.indexed_instructions > 0)
            .then(|| self.mapped_instructions as f64 / self.indexed_instructions as f64);
    }
}

/// One status per comparable source function across all pinned builds.
#[derive(Debug, Default, Serialize)]
pub struct BuildRobustness {
    pub all_pass: u64,
    pub all_fail: u64,
    pub mixed: u64,
    pub unresolved: u64,
}

impl BuildRobustness {
    fn add(&mut self, statuses: &[MetricStatus]) {
        if statuses.iter().all(|s| *s == MetricStatus::Pass) {
            self.all_pass += 1;
        } else if statuses.iter().all(|s| *s == MetricStatus::Fail) {
            self.all_fail += 1;
        } else if statuses
            .iter()
            .all(|s| matches!(s, MetricStatus::Pass | MetricStatus::Fail))
        {
            self.mixed += 1;
        } else {
            self.unresolved += 1;
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct BuildRate {
    pub functions: u64,
    pub scored: u64,
    pub ged_pass: u64,
    pub ged_fail: u64,
    pub ged_unresolved: u64,
}

#[derive(Debug, Default, Serialize)]
pub struct ToolDiagnostics {
    pub provenance: ProvenanceCoverage,
    pub provenance_by_build: BTreeMap<String, ProvenanceCoverage>,
    pub ged_cross_build: BuildRobustness,
    pub matched_builds: BTreeMap<String, BuildRate>,
}

#[derive(Debug, Serialize)]
pub struct Diagnostics {
    pub definition: String,
    pub scorer: String,
    pub manifest_sha256: String,
    pub targets: usize,
    pub excluded_compiler_clones: usize,
    pub builds: BTreeSet<String>,
    pub matched_source_functions: usize,
    pub incomplete_source_groups: usize,
    pub ambiguous_source_groups: usize,
    pub tools: BTreeMap<String, ToolDiagnostics>,
}

/// Only complete DWARF range lists are eligible. The scorer may fall back to
/// indexing the rest of a section when ranges are missing; that is sufficient
/// for its address gate, but is not a defensible function denominator here.
fn indexed_counts(root: &Path, targets: &[Target]) -> Result<BTreeMap<RowKey, u64>> {
    let mut by_bin: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
    for t in targets {
        if let Some(path) = &t.binary_path {
            by_bin.entry(path).or_default().push(t);
        }
    }
    let mut out = BTreeMap::new();
    for (path, ts) in by_bin {
        let data = std::fs::read(root.join(path)).with_context(|| format!("read {path}"))?;
        let ranges = crate::dwarf::ranges(&data).with_context(|| format!("DWARF {path}"))?;
        for t in ts {
            let Some(entry) = t.address else { continue };
            let Some(parts) = ranges.get(&entry) else {
                continue;
            };
            let Some(index) = crate::evidence::starts_in(&data, &t.key.arch, entry, Some(parts))
            else {
                continue;
            };
            if index.parts() == parts.as_slice() && !index.addresses().is_empty() {
                out.insert(t.key.clone(), index.addresses().len() as u64);
            }
        }
    }
    Ok(out)
}

/// Strictly local diagnostic; intentionally does not publish a leaderboard.
/// A complete checked corpus and current rows are required.
pub fn run(root: &Path, rows: &Path, manifest: &Path) -> Result<Diagnostics> {
    crate::sample::refuse_sample_input(rows)?;
    crate::internal::refuse_internal_input(rows)?;
    let entries = crate::manifest::read(manifest)?;
    let problems = crate::manifest::verify(root, &entries)?;
    ensure!(
        problems.is_empty(),
        "corpus manifest mismatch: {:?}",
        problems.get(..problems.len().min(5))
    );
    let manifest_files: BTreeMap<_, _> = entries
        .iter()
        .map(|e| (e.path.as_str(), e.sha256.as_str()))
        .collect();
    ensure!(
        manifest_files.len() == entries.len(),
        "duplicate entries in corpus manifest"
    );
    let targets = crate::dataset::targets(root)?;
    for t in &targets {
        ensure!(
            t.binary_path
                .as_deref()
                .and_then(|p| manifest_files.get(p).copied())
                == Some(t.binary_sha256.as_str()),
            "target binary identity disagrees with manifest: {}",
            t.key
        );
    }
    ensure!(
        targets.iter().all(|t| t.language.is_c()),
        "quality diagnostics v1 supports C only"
    );
    let builds = crate::corpus::units(root)?
        .into_iter()
        .map(|u| u.build)
        .collect();
    let clones: BTreeSet<_> = crate::dataset::compiler_clones(root, &targets)?
        .into_keys()
        .collect();
    let (table, claimed_clones) = crate::rows::load_table_and_clones(rows)?;
    ensure!(
        claimed_clones == clones,
        "row compiler-clone exclusions disagree with corpus truth"
    );
    let counts = indexed_counts(root, &targets)?;
    summarize(
        &targets,
        &clones,
        builds,
        &table,
        &counts,
        crate::manifest::sha256_file(manifest)?,
    )
}

fn summarize(
    targets: &[Target],
    clones: &BTreeSet<RowKey>,
    builds: BTreeSet<String>,
    table: &Table,
    counts: &BTreeMap<RowKey, u64>,
    manifest_sha256: String,
) -> Result<Diagnostics> {
    let expected: BTreeSet<_> = targets
        .iter()
        .filter(|t| !clones.contains(&t.key))
        .map(|t| &t.key)
        .collect();
    ensure!(
        table.keys().collect::<BTreeSet<_>>() == expected,
        "rows do not cover exactly the corpus targets after clone exclusion"
    );
    let tools: BTreeSet<_> = table.values().flat_map(|per| per.keys().cloned()).collect();
    ensure!(!tools.is_empty(), "no tool rows");
    let mut out = Diagnostics {
        definition: format!(
            "quality-diagnostics/1+{}",
            crate::manifest::sha256_bytes(include_bytes!("quality.rs"))
        ),
        scorer: String::new(),
        manifest_sha256,
        targets: expected.len(),
        excluded_compiler_clones: clones.len(),
        builds,
        matched_source_functions: 0,
        incomplete_source_groups: 0,
        ambiguous_source_groups: 0,
        tools: tools
            .iter()
            .map(|t| (t.clone(), ToolDiagnostics::default()))
            .collect(),
    };
    // Source identity comes from the pinned corpus, not a tool's text. C
    // variants with multiple instances in one build cannot be paired safely.
    let mut groups: BTreeMap<_, BTreeMap<String, Vec<&RowKey>>> = BTreeMap::new();
    for t in targets.iter().filter(|t| !clones.contains(&t.key)) {
        let key = &t.key;
        let per = &table[key];
        ensure!(
            per.keys().cloned().collect::<BTreeSet<_>>() == tools,
            "incomplete tool rows: {key}"
        );
        for (tool, row) in per {
            let core = crate::score::scorer_of(t.language);
            ensure!(
                row.scorer
                    .strip_prefix(&format!("{core} ged-budget="))
                    .is_some_and(|s| s.parse::<u64>().is_ok()),
                "rescore with this build before diagnostics: {key}"
            );
            if out.scorer.is_empty() {
                out.scorer.clone_from(&row.scorer);
            }
            ensure!(
                row.scorer == out.scorer
                    && row.language == t.language
                    && row.address == t.address
                    && row.function_id.as_ref().is_some_and(
                        |i| i.binary_sha256 == t.binary_sha256 && Some(i.entry) == t.address
                    ),
                "row identity/scorer disagrees with corpus: {tool} {key}"
            );
            let status = Statuses::derive(row);
            ensure!(
                row.status().ged == status.ged
                    && !status
                        .all()
                        .iter()
                        .any(|(_, s)| *s == MetricStatus::InfrastructureError)
                    && !matches!(row.failure.as_deref(), Some("adapter" | "no_record")),
                "inconsistent or infrastructure-error row: {tool} {key}"
            );
            let no_output = row.code_sha256.is_none();
            let mapped = match &row.evidence {
                Some(e) => u64::from(e.mapped_instructions),
                None if no_output => 0,
                None => anyhow::bail!("output without checked evidence: {tool} {key}"),
            };
            ensure!(
                !no_output || (mapped == 0 && row.outcome != Outcome::Scored),
                "missing output with mappings: {key}"
            );
            let total = counts.get(key).copied();
            let d = out.tools.get_mut(tool).context("unknown tool")?;
            d.provenance.add(total, mapped, no_output)?;
            d.provenance_by_build
                .entry(key.build())
                .or_default()
                .add(total, mapped, no_output)?;
        }
        groups
            .entry((&key.project, &t.source, &key.function))
            .or_default()
            .entry(key.build())
            .or_default()
            .push(key);
    }
    // A single build is not a cross-build comparison.
    for ((_, source, _), group) in groups {
        if source.is_empty() || group.values().any(|v| v.len() != 1) {
            out.ambiguous_source_groups += 1;
            continue;
        }
        if out.builds.len() < 2
            || group.keys().collect::<BTreeSet<_>>() != out.builds.iter().collect()
        {
            out.incomplete_source_groups += 1;
            continue;
        }
        out.matched_source_functions += 1;
        for (tool, d) in &mut out.tools {
            let mut statuses = Vec::new();
            for (build, keys) in &group {
                let row = &table[keys[0]][tool];
                let status = Statuses::derive(row).ged;
                statuses.push(status);
                let rate = d.matched_builds.entry(build.clone()).or_default();
                rate.functions += 1;
                rate.scored += u64::from(row.outcome == Outcome::Scored);
                match status {
                    MetricStatus::Pass => rate.ged_pass += 1,
                    MetricStatus::Fail => rate.ged_fail += 1,
                    _ => rate.ged_unresolved += 1,
                }
            }
            d.ged_cross_build.add(&statuses);
        }
    }
    for d in out.tools.values_mut() {
        d.provenance.finish();
        d.provenance_by_build
            .values_mut()
            .for_each(ProvenanceCoverage::finish);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(config: &str, name: &str, binary: &str) -> Target {
        Target {
            key: RowKey {
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: config.into(),
                binary: binary.into(),
                function: name.into(),
            },
            address: Some(0x1000),
            source_path: "p.i".into(),
            source: "p.c".into(),
            binary_path: None,
            flags: String::new(),
            binary_sha256: "abc".into(),
            truth_die: None,
            language: Default::default(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        }
    }

    fn row(t: &Target, tool: &str, mapped: Option<u32>) -> crate::rows::Row {
        let mut value = serde_json::to_value(&t.key).unwrap();
        let r = value.as_object_mut().unwrap();
        r.extend(serde_json::json!({
            "tool": tool, "scorer": crate::score::scorer_id(t.language, 10),
            "address": t.address, "function_id": {"binary_sha256": t.binary_sha256, "entry": t.address},
            "outcome": if mapped.is_some() { "scored" } else { "no_output" },
            "code_sha256": mapped.map(|_| "code"),
            "ged": mapped.map(|_| serde_json::json!({"value": 0, "exact": true})),
            "evidence": mapped.map(|n| serde_json::json!({
                "mapped_lines": 1, "valid_addresses": n, "dropped_addresses": 0, "mapped_instructions": n
            }))
        }).as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn corpus_denominators_and_matching_do_not_depend_on_tool_success() {
        let targets = vec![
            target("O0", "f", "b"),
            target("O2", "f", "b"),
            target("O0", "g", "b"), // unavailable in the other build
            target("O0", "h", "b"),
            target("O0", "h", "c"),
            target("O2", "h", "b"),
        ];
        let counts = targets.iter().map(|t| (t.key.clone(), 10)).collect();
        let mut table: Table = targets
            .iter()
            .map(|t| {
                (
                    t.key.clone(),
                    [
                        ("a".into(), row(t, "a", Some(5))),
                        ("b".into(), row(t, "b", None)),
                    ]
                    .into(),
                )
            })
            .collect();
        let builds = ["gcc-O0".into(), "gcc-O2".into()].into();
        let result = summarize(
            &targets,
            &BTreeSet::new(),
            builds,
            &table,
            &counts,
            "manifest".into(),
        )
        .unwrap();
        assert_eq!(
            (
                result.matched_source_functions,
                result.incomplete_source_groups,
                result.ambiguous_source_groups
            ),
            (1, 1, 1)
        );
        assert_eq!(result.tools["a"].ged_cross_build.all_pass, 1);
        assert_eq!(result.tools["b"].ged_cross_build.all_fail, 1);
        assert_eq!(result.tools["a"].provenance.coverage, Some(0.5));
        assert_eq!(result.tools["b"].provenance.coverage, Some(0.0));
        table.get_mut(&targets[0].key).unwrap().remove("b");
        assert!(summarize(
            &targets,
            &BTreeSet::new(),
            result.builds,
            &table,
            &counts,
            "manifest".into()
        )
        .is_err());
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn pinned_elf_corpus_diagnostics_and_manifest_refusal() {
        use object::{Object, ObjectSymbol};
        let d = tempfile::tempdir().unwrap();
        let corpus = d.path().join("corpus");
        let rows_dir = d.path().join("rows");
        std::fs::create_dir_all(&rows_dir).unwrap();
        let source = d.path().join("f.c");
        std::fs::write(
            &source,
            "int f(int x) { return x+1; } int main(void) { return f(2); }",
        )
        .unwrap();
        let mut result_rows = String::new();
        for config in ["O0", "O2"] {
            let build = format!("gcc-{config}");
            let binary_dir = corpus.join("binaries").join(&build).join("p");
            let truth_dir = corpus.join("truth").join(&build).join("p");
            std::fs::create_dir_all(&binary_dir).unwrap();
            std::fs::create_dir_all(&truth_dir).unwrap();
            let binary = binary_dir.join("b");
            assert!(std::process::Command::new("cc")
                .args(["-g", "-fno-inline", &format!("-{config}"), "-no-pie"])
                .arg(&source)
                .arg("-o")
                .arg(&binary)
                .status()
                .unwrap()
                .success());
            let bytes = std::fs::read(&binary).unwrap();
            let sha = crate::manifest::sha256_bytes(&bytes);
            let obj = object::File::parse(bytes.as_slice()).unwrap();
            let entry = obj
                .symbols()
                .find(|s| s.name().ok() == Some("f"))
                .unwrap()
                .address();
            let mut t = target(config, "f", "b");
            t.address = Some(entry);
            t.binary_path = Some(format!("binaries/{build}/p/b"));
            t.binary_sha256.clone_from(&sha);
            std::fs::write(
                truth_dir.join("targets.json"),
                serde_json::to_vec(&serde_json::json!({
                    "project": "p", "arch": "x86_64", "compiler": "gcc", "config": config,
                    "flags": "", "compiler_version": "test", "binaries": {"b": {
                        "sha256": sha, "stripped_sha256": "", "strip_tool": "", "functions": [{
                            "name": "f", "source": "p.c", "address": entry, "high_pc": null,
                            "selection_key": "", "tu_sha256": "", "source_path": "p.i"
                        }]
                    }}
                }))
                .unwrap(),
            )
            .unwrap();
            result_rows += &serde_json::to_string(&row(&t, "a", Some(1))).unwrap();
            result_rows.push('\n');
        }
        std::fs::write(rows_dir.join("rows.jsonl"), result_rows).unwrap();
        let manifest = d.path().join("manifest.jsonl");
        crate::manifest::write(
            &crate::manifest::build(&corpus, &Default::default()).unwrap(),
            &manifest,
        )
        .unwrap();
        let report = run(&corpus, &rows_dir, &manifest).unwrap();
        assert_eq!(report.matched_source_functions, 1);
        assert_eq!(report.tools["a"].ged_cross_build.all_pass, 1);
        let p = &report.tools["a"].provenance;
        assert_eq!((p.measured, p.mapped_instructions), (2, 2));
        assert!(p.indexed_instructions >= 2);
        // The diagnostic cannot silently continue with a damaged corpus.
        std::fs::write(corpus.join("binaries/gcc-O0/p/b"), "changed").unwrap();
        assert!(run(&corpus, &rows_dir, &manifest)
            .unwrap_err()
            .to_string()
            .contains("manifest mismatch"));
    }

    #[test]
    fn provenance_does_not_reward_missing_output_or_truth() {
        let mut p = ProvenanceCoverage::default();
        p.add(Some(10), 5, false).unwrap();
        p.add(Some(10), 0, true).unwrap();
        p.add(None, 17, false).unwrap();
        p.finish();
        assert_eq!(p.coverage, Some(0.25));
        assert_eq!((p.measured, p.truth_gap, p.no_output), (2, 1, 1));
        assert!(p.add(Some(2), 3, false).is_err());
        let mut empty = ProvenanceCoverage::default();
        empty.add(None, 0, true).unwrap();
        empty.finish();
        assert_eq!(empty.coverage, None);
    }

    #[test]
    fn unresolved_is_neither_a_failure_pair_nor_a_perfect_pair() {
        use MetricStatus::*;
        let mut b = BuildRobustness::default();
        for s in [
            [Pass, Pass],
            [Fail, Fail],
            [Pass, Fail],
            [Pass, Unknown],
            [NotMeasured, Fail],
        ] {
            b.add(&s);
        }
        assert_eq!(
            (b.all_pass, b.all_fail, b.mixed, b.unresolved),
            (1, 1, 1, 2)
        );
    }
}
