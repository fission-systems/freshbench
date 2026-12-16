//! How fast each tool is: wall time, CPU time and peak memory per binary.
//!
//! `decompile` writes one line per binary to
//! `results/<tool>/<build>/<project>/timing.jsonl`, and the boundary track
//! carries the same figures in its rows. Wall time depends on how many
//! binaries ran at once and on the machine; CPU time (user + system of the
//! tool's process tree) is the figure to compare across tools. Peak memory is
//! the largest process of the tree.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::adapters::Usage;

/// One binary through one tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    pub tool: String,
    /// `decompile`, or `boundaries as-built` / `boundaries no-unwind`
    pub track: String,
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binary: String,
    /// functions asked for (decompile) or found (boundaries)
    pub functions: u64,
    pub calls: u32,
    pub failed_calls: u32,
    /// binaries the harness ran at once when this was measured
    pub jobs: u32,
    #[serde(flatten)]
    pub usage: Usage,
    /// the evaluate run that measured this, when the job reused its output
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reused_from: Option<String>,
    /// the binary ran beside others first, timed out or was killed, and was
    /// decompiled again alone (`adapters::solo_rerun`): that first run. The
    /// figures above (and `jobs`, 1) are the solo run's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solo_rerun: Option<crate::adapters::SoloRerun>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Speed {
    pub binaries: u64,
    pub functions: u64,
    pub wall_s: f64,
    pub cpu_s: f64,
    /// CPU milliseconds per function
    pub cpu_ms_per_function: f64,
    pub wall_ms_per_function: f64,
    pub median_cpu_s_per_binary: f64,
    pub p90_cpu_s_per_binary: f64,
    pub max_cpu_s_per_binary: f64,
    pub median_rss_mb: f64,
    pub max_rss_mb: f64,
    pub failed_calls: u64,
    #[serde(skip)]
    cpu: Vec<f64>,
    #[serde(skip)]
    rss: Vec<f64>,
}

impl Speed {
    /// One binary: what getting its result cost the tool, the first run of
    /// a binary run again alone included (`Timing::solo_rerun`): that run's
    /// time was spent by the tool too, and leaving it out would make a tool
    /// that timed out beside others look cheaper than it was.
    fn add(&mut self, t: &Timing) {
        let mut u = t.usage;
        let mut failed = u64::from(t.failed_calls);
        if let Some(first) = &t.solo_rerun {
            u.add(&first.first_usage);
            failed += u64::from(first.first_failed_calls);
        }
        self.binaries += 1;
        self.functions += t.functions;
        self.wall_s += u.wall_s;
        self.cpu_s += u.cpu_s;
        self.failed_calls += failed;
        self.cpu.push(u.cpu_s);
        self.rss.push(u.max_rss_mb);
    }

    fn finish(&mut self) {
        let q = |v: &mut Vec<f64>, p: f64| {
            v.sort_by(f64::total_cmp);
            if v.is_empty() {
                0.0
            } else {
                v[((v.len() - 1) as f64 * p).round() as usize]
            }
        };
        self.median_cpu_s_per_binary = q(&mut self.cpu, 0.5);
        self.p90_cpu_s_per_binary = q(&mut self.cpu, 0.9);
        self.max_cpu_s_per_binary = q(&mut self.cpu, 1.0);
        self.median_rss_mb = q(&mut self.rss, 0.5);
        self.max_rss_mb = q(&mut self.rss, 1.0);
        let f = self.functions.max(1) as f64;
        self.cpu_ms_per_function = 1000.0 * self.cpu_s / f;
        self.wall_ms_per_function = 1000.0 * self.wall_s / f;
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    /// track -> tool
    pub overall: BTreeMap<String, BTreeMap<String, Speed>>,
    /// track -> arch -> tool
    pub by_arch: BTreeMap<String, BTreeMap<String, BTreeMap<String, Speed>>>,
}

pub fn summarize(rows: &[Timing]) -> Summary {
    let mut s = Summary::default();
    for t in rows {
        s.overall
            .entry(t.track.clone())
            .or_default()
            .entry(t.tool.clone())
            .or_default()
            .add(t);
        s.by_arch
            .entry(t.track.clone())
            .or_default()
            .entry(t.arch.clone())
            .or_default()
            .entry(t.tool.clone())
            .or_default()
            .add(t);
    }
    for m in s.overall.values_mut() {
        m.values_mut().for_each(Speed::finish);
    }
    for a in s.by_arch.values_mut() {
        for m in a.values_mut() {
            m.values_mut().for_each(Speed::finish);
        }
    }
    s
}

/// A boundary row can be a real failure with no resource measurement.
/// Keep the quality result, but omit the whole variant from the comparative
/// speed table if one of its binaries has no matching timing.
pub fn summarize_for_report(
    rows: &[Timing],
    boundaries: &[crate::boundaries::Row],
) -> (Summary, Vec<String>) {
    let measured: BTreeSet<_> = rows
        .iter()
        .map(|t| {
            (
                t.track.as_str(),
                t.tool.as_str(),
                t.project.as_str(),
                t.arch.as_str(),
                t.compiler.as_str(),
                t.config.as_str(),
                t.binary.as_str(),
            )
        })
        .collect();
    // The public decompile timing gate has checked the pinned population.
    // Include boundary-only engines in this comparison too, even when their
    // quality rows are not part of the published boundary table.
    let binary = |t: &Timing| {
        (
            t.project.clone(),
            t.arch.clone(),
            t.compiler.clone(),
            t.config.clone(),
            t.binary.clone(),
        )
    };
    let population: BTreeSet<_> = rows
        .iter()
        .filter(|t| t.track == "decompile")
        .map(binary)
        .collect();
    let mut by_boundary = BTreeMap::<_, BTreeSet<_>>::new();
    for t in rows.iter().filter(|t| t.track.starts_with("boundaries ")) {
        by_boundary
            .entry((&t.track, &t.tool))
            .or_default()
            .insert(binary(t));
    }
    let mut incomplete = BTreeSet::new();
    for ((track, _), have) in by_boundary {
        if !population.is_empty() && have != population {
            incomplete.insert(track.clone());
        }
    }
    for b in boundaries {
        let track = format!("boundaries {}", b.variant);
        if b.usage.is_none_or(|u| {
            [u.wall_s, u.cpu_s, u.max_rss_mb]
                .iter()
                .any(|v| !v.is_finite() || *v < 0.0)
        }) || !measured.contains(&(
            track.as_str(),
            b.tool.as_str(),
            b.project.as_str(),
            b.arch.as_str(),
            b.compiler.as_str(),
            b.config.as_str(),
            b.binary.as_str(),
        )) {
            incomplete.insert(track);
        }
    }
    let complete: Vec<_> = rows
        .iter()
        .filter(|t| !incomplete.contains(&t.track))
        .cloned()
        .collect();
    let notes = incomplete
        .into_iter()
        .map(|track| format!("speed: {track} not reported (incomplete resource measurements)"))
        .collect();
    (summarize(&complete), notes)
}

/// Timing lines from every `timing.jsonl` and boundary row (with its usage)
/// under the given directories, and from the files given (a boundary file is
/// one in a `boundaries` directory; any other file is read as timings). The
/// kind of a file comes from its path, never from whether a line happens to
/// parse: every line must parse as that kind, so a damaged file is an error,
/// not a shorter list. A binary's timing found twice with the same content is
/// kept once; twice with different content (two runs mixed, or a run resumed
/// with `--force`) is an error, since adding them would count it twice.
pub fn load(paths: &[impl AsRef<Path>]) -> Result<Vec<Timing>> {
    let mut files = Vec::new();
    for p in paths {
        let p = p.as_ref();
        if p.is_dir() {
            crate::rows::walk_sorted(p, &mut |f| {
                if f.file_name().is_some_and(|n| n == "timing.jsonl")
                    || crate::boundaries::is_boundary_file(f)
                {
                    files.push(f.to_path_buf())
                }
            })?;
        } else {
            files.push(p.to_path_buf());
        }
    }
    type Key = (String, String, String, String, String, String, String);
    let mut out: BTreeMap<Key, Timing> = BTreeMap::new();
    let mut conflicts = Vec::new();
    let mut put = |t: Timing| {
        let k = (
            t.tool.clone(),
            t.track.clone(),
            t.project.clone(),
            t.arch.clone(),
            t.compiler.clone(),
            t.config.clone(),
            t.binary.clone(),
        );
        match out.get(&k) {
            Some(old) if *old != t => conflicts.push(format!("{k:?}")),
            Some(_) => {}
            None => {
                out.insert(k, t);
            }
        }
    };
    for f in files {
        if crate::boundaries::is_boundary_file(&f) {
            for b in crate::boundaries::load(&[&f])? {
                if let Some(usage) = b.usage {
                    put(Timing {
                        tool: b.tool,
                        track: format!("boundaries {}", b.variant),
                        project: b.project,
                        arch: b.arch,
                        compiler: b.compiler,
                        config: b.config,
                        binary: b.binary,
                        functions: b.counts.found,
                        calls: 1,
                        failed_calls: u32::from(b.error.is_some()),
                        jobs: b.jobs,
                        usage,
                        reused_from: None,
                        solo_rerun: None,
                    });
                }
            }
            continue;
        }
        let text = std::fs::read_to_string(&f).with_context(|| format!("read {}", f.display()))?;
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let t: Timing = serde_json::from_str(line)
                .with_context(|| format!("{}:{}: not a timing line", f.display(), i + 1))?;
            put(t);
        }
    }
    if !conflicts.is_empty() {
        anyhow::bail!(
            "{} timings occur twice with different content, e.g. {}",
            conflicts.len(),
            conflicts[0]
        );
    }
    Ok(out.into_values().collect())
}

pub fn render(s: &Summary) -> String {
    let mut out = String::new();
    for (track, tools) in &s.overall {
        out += &format!(
            "## {track}\n\n| tool | binaries | functions | CPU ms / function | CPU s (total) | wall s (total) | median CPU s / binary | p90 | max | median RSS MB | max RSS MB | failed calls |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n"
        );
        let mut order: Vec<_> = tools.iter().collect();
        order.sort_by(|a, b| {
            a.1.cpu_ms_per_function
                .total_cmp(&b.1.cpu_ms_per_function)
                .then(a.0.cmp(b.0))
        });
        for (tool, v) in order {
            out += &format!(
                "| {tool} | {} | {} | {:.1} | {:.0} | {:.0} | {:.1} | {:.1} | {:.1} | {:.0} | {:.0} | {} |\n",
                v.binaries,
                v.functions,
                v.cpu_ms_per_function,
                v.cpu_s,
                v.wall_s,
                v.median_cpu_s_per_binary,
                v.p90_cpu_s_per_binary,
                v.max_cpu_s_per_binary,
                v.median_rss_mb,
                v.max_rss_mb,
                v.failed_calls
            );
        }
        out.push('\n');
    }
    out += "CPU time is user + system of the tool's whole process tree and is the figure to compare; wall time depends on how many binaries ran at once.\n";
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(tool: &str, arch: &str, functions: u64, cpu: f64, rss: f64) -> Timing {
        Timing {
            tool: tool.into(),
            track: "decompile".into(),
            project: "p".into(),
            arch: arch.into(),
            compiler: "gcc".into(),
            config: "O2".into(),
            binary: "b".into(),
            functions,
            calls: 1,
            failed_calls: 0,
            jobs: 2,
            usage: Usage {
                wall_s: cpu / 2.0,
                cpu_s: cpu,
                max_rss_mb: rss,
            },
            reused_from: None,
            solo_rerun: None,
        }
    }

    #[test]
    fn per_function_cost_and_quantiles() {
        let rows = [
            t("a", "x86_64", 100, 10.0, 200.0),
            t("a", "x86_64", 300, 30.0, 900.0),
            t("a", "armv7", 100, 20.0, 300.0),
            t("b", "x86_64", 100, 1.0, 50.0),
        ];
        let s = summarize(&rows);
        let a = &s.overall["decompile"]["a"];
        assert_eq!((a.binaries, a.functions), (3, 500));
        assert_eq!(a.cpu_s, 60.0);
        assert_eq!(a.cpu_ms_per_function, 120.0);
        assert_eq!(a.wall_ms_per_function, 60.0);
        assert_eq!(a.median_cpu_s_per_binary, 20.0);
        assert_eq!(a.max_cpu_s_per_binary, 30.0);
        assert_eq!((a.median_rss_mb, a.max_rss_mb), (300.0, 900.0));
        assert_eq!(
            s.by_arch["decompile"]["armv7"]["a"].cpu_ms_per_function,
            200.0
        );
        // the faster tool is listed first
        let text = render(&s);
        assert!(text.find("| b |").unwrap() < text.find("| a |").unwrap());
        // a line round-trips through JSON with the usage fields flattened
        let line = serde_json::to_string(&rows[0]).unwrap();
        assert!(line.contains("\"cpu_s\":10.0") && !line.contains("\"usage\""));
        assert_eq!(serde_json::from_str::<Timing>(&line).unwrap(), rows[0]);
    }

    #[test]
    fn report_omits_incomplete_boundary_variant_not_quality_or_decompile() {
        let mut boundary = t("a", "x86_64", 3, 1.0, 1.0);
        boundary.track = "boundaries as-built".into();
        let row = crate::boundaries::Row {
            tool: "a".into(),
            variant: "as-built".into(),
            project: "p".into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O2".into(),
            binary: "b".into(),
            stripped_sha256: "s".into(),
            counts: Default::default(),
            error: None,
            usage: Some(boundary.usage),
            jobs: 1,
        };
        let timing = vec![boundary, t("a", "x86_64", 3, 1.0, 1.0)];
        let (summary, notes) = summarize_for_report(&timing, std::slice::from_ref(&row));
        assert!(summary.overall.contains_key("boundaries as-built"));
        assert!(notes.is_empty());
        let missing = crate::boundaries::Row {
            tool: "b".into(),
            usage: None,
            ..row.clone()
        };
        let (summary, notes) = summarize_for_report(&timing, &[row, missing]);
        assert!(!summary.overall.contains_key("boundaries as-built"));
        assert!(summary.overall.contains_key("decompile"));
        assert_eq!(notes.len(), 1);
        let mut extra = t("a", "x86_64", 1, 1.0, 1.0);
        extra.binary = "other".into();
        let mut timing = timing;
        timing.push(extra);
        let (summary, notes) = summarize_for_report(&timing, &[]);
        assert!(!summary.overall.contains_key("boundaries as-built"));
        assert_eq!(notes.len(), 1);
    }

    /// Silent data loss: a damaged timing or boundary line is an error, files
    /// are told apart by path (score rows are never read as timings), an
    /// artifact collected twice counts once and two runs mixed are refused.
    #[test]
    fn loading_is_strict_about_damage_and_duplicates() {
        let d = tempfile::tempdir().unwrap();
        let art = |name: &str| d.path().join(name);
        let timing = |binary: &str, cpu: f64| {
            serde_json::to_string(&Timing {
                tool: "t".into(),
                track: "decompile".into(),
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: "O0".into(),
                binary: binary.into(),
                functions: 3,
                calls: 1,
                failed_calls: 0,
                jobs: 1,
                usage: Usage {
                    wall_s: cpu,
                    cpu_s: cpu,
                    max_rss_mb: 1.0,
                },
                reused_from: None,
                solo_rerun: None,
            })
            .unwrap()
        };
        let put = |p: std::path::PathBuf, text: String| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        let tfile = |a: &str| art(a).join("results/t/gcc-O0/p/timing.jsonl");
        put(
            tfile("eval-1"),
            format!("{}\n{}\n", timing("a", 1.0), timing("b", 2.0)),
        );
        // a score row next to it: not a timing, skipped by path
        put(
            art("eval-1").join("rows/t.jsonl"),
            r#"{"project":"p","tool":"t","outcome":"scored"}"#.to_string() + "\n",
        );
        assert_eq!(load(&[d.path()]).unwrap().len(), 2);
        // the same artifact downloaded twice: counted once
        put(tfile("eval-2"), format!("{}\n", timing("a", 1.0)));
        assert_eq!(load(&[d.path()]).unwrap().len(), 2);
        // another run's numbers for the same binary: refused, not added
        put(tfile("eval-2"), format!("{}\n", timing("a", 9.0)));
        let e = format!("{:#}", load(&[d.path()]).unwrap_err());
        assert!(e.contains("twice"), "{e}");
        // a truncated line: an error naming the file and line, not one fewer
        put(
            tfile("eval-2"),
            format!("{}\n{{\"tool\":\"t\",\n", timing("c", 1.0)),
        );
        let e = format!("{:#}", load(&[d.path()]).unwrap_err());
        assert!(e.contains("timing.jsonl:2"), "{e}");
        std::fs::remove_file(tfile("eval-2")).unwrap();
        // a damaged boundary file is an error for both loaders
        put(
            art("bound-1").join("boundaries/t-as-built.jsonl"),
            "{not json\n".into(),
        );
        assert!(load(&[d.path()]).is_err());
        assert!(crate::boundaries::load(&[d.path()]).is_err());
    }

    /// A binary run again alone costs both runs: the first one's time, CPU
    /// and failed calls are the tool's too.
    #[test]
    fn a_solo_rerun_costs_both_runs() {
        let mut solo = t("revng", "x86_64", 3, 10.0, 100.0);
        let alone = summarize(std::slice::from_ref(&solo)).overall["decompile"]["revng"].clone();
        solo.solo_rerun = Some(crate::adapters::SoloRerun {
            first_jobs: 3,
            first: [("timeout".to_string(), 3)].into(),
            first_calls: 2,
            first_failed_calls: 2,
            first_usage: Usage {
                wall_s: 30.0,
                cpu_s: 25.0,
                max_rss_mb: 300.0,
            },
            kills: 0,
            outcome: "ran".into(),
        });
        let both = summarize(&[solo]).overall["decompile"]["revng"].clone();
        assert_eq!(both.cpu_s, alone.cpu_s + 25.0);
        assert_eq!(both.wall_s, alone.wall_s + 30.0);
        assert_eq!(both.failed_calls, alone.failed_calls + 2);
        assert_eq!(both.max_rss_mb, 300.0);
        assert_eq!(both.binaries, 1);
    }
}
