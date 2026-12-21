//! The dynamic track's run records, read into [`crate::dynamic`]: the truth the
//! emulator plugin wrote (`ci/dynamic/plugin/shadow.c`) and the answers a
//! debugger driver wrote (`adapters/common/dyn_driver.py`), for one run of one
//! workload. `docs/rfc-dynamic-analysis.md` sections 4.3 to 4.7.
//!
//! This module reads files; it executes nothing. `ci/dynamic/run.py` runs the
//! workload in the sandbox and leaves the two files behind.
//!
//! * The record is the only truth. A record without its end line, or one in
//!   which the guest reached the record's descriptor, is refused: a truncated
//!   truth is not a short one.
//! * A return the shadow stack did not predict (`K`) makes that stop and every
//!   later one a truth conflict: the stack the plugin holds after it is not
//!   audited.
//! * Every address is normalised with the module map of the run it came from.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::dynamic::{
    mark_perturbed, normalize_b1, score_b1, B1Tool, B1Truth, Cut, Module, ModuleMap, NotMeasured,
    Quality, Report, StopKey, Workload,
};

/// The record format `shadow.c` writes (`V freshbench-shadow 1`).
pub const RECORD_VERSION: &str = "freshbench-shadow 1";

/// One run's truth, normalised with its own module map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// the plugin's architecture name: `x86_64`, `i386`, `aarch64` or `arm`
    pub arch: String,
    /// the module the corpus binary is (the record's first `X` line)
    pub program: String,
    pub map: ModuleMap,
    /// in the order the plugin wrote them
    pub stops: Vec<B1Truth>,
    pub workload: Workload,
    /// guest instructions executed
    pub icount: u64,
}

fn hex(s: &str) -> Result<u64> {
    u64::from_str_radix(s, 16).map_err(|_| anyhow!("not a hexadecimal address: {s:?}"))
}

fn not_measured(reason: &str) -> Result<NotMeasured> {
    Ok(match reason {
        "threads" => NotMeasured::Threads,
        "signal_handler" => NotMeasured::SignalHandler,
        "unpinned_source" => NotMeasured::UnpinnedSource,
        "network" => NotMeasured::Network,
        "budget_exhausted" => NotMeasured::BudgetExhausted,
        _ => bail!("unknown not_measured reason {reason:?}"),
    })
}

struct RawStop {
    pc: u64,
    hit: u32,
    sp: u64,
    frames: Vec<u64>,
    /// the first unpredicted return before this stop, raw: (pc, next, want)
    conflict: Option<(u64, u64, u64)>,
}

/// Read one plugin record.
pub fn parse_record(text: &str) -> Result<Record> {
    let mut lines = text.lines().enumerate();
    match lines.next() {
        Some((_, l)) if l.strip_prefix("V ") == Some(RECORD_VERSION) => {}
        other => bail!(
            "not a {RECORD_VERSION} record (first line {:?})",
            other.map(|(_, l)| l)
        ),
    }
    let mut arch = None;
    let mut initial_sp = None;
    let mut raw: Vec<RawStop> = Vec::new();
    let mut conflict = None;
    let mut workload = Workload::Measured;
    let mut modules = Vec::new();
    let mut end = None;
    for (n, line) in lines {
        let at = || format!("record line {}", n + 1);
        if end.is_some() {
            bail!("{}: a line after the end line", at());
        }
        let f: Vec<&str> = line.split(' ').collect();
        match (f[0], f.len()) {
            ("A", 2) => arch = Some(f[1].to_string()),
            ("I", 2) => initial_sp = Some(hex(f[1]).with_context(at)?),
            ("S", 5) => {
                let frames = f[4]
                    .split(',')
                    .map(hex)
                    .collect::<Result<Vec<_>>>()
                    .with_context(at)?;
                let pc = hex(f[1]).with_context(at)?;
                if frames.first() != Some(&pc) {
                    bail!("{}: the first frame is not the stop", at());
                }
                raw.push(RawStop {
                    pc,
                    hit: f[2].parse().with_context(at)?,
                    sp: hex(f[3]).with_context(at)?,
                    frames,
                    conflict,
                });
            }
            ("K", 4) => {
                if conflict.is_none() {
                    conflict = Some((
                        hex(f[1]).with_context(at)?,
                        hex(f[2]).with_context(at)?,
                        hex(f[3]).with_context(at)?,
                    ));
                }
            }
            ("N", 2 | 3) => {
                if workload != Workload::Measured {
                    bail!("{}: a second not_measured line", at());
                }
                workload = Workload::NotMeasured(not_measured(f[1]).with_context(at)?);
            }
            ("G", 2 | 3) => bail!("the record cannot be trusted: {}", f[1]),
            ("X", 4) => modules.push(Module {
                name: f[1].to_string(),
                start: hex(f[2]).with_context(at)?,
                end: hex(f[3]).with_context(at)?,
            }),
            ("E", 3) => end = Some(f[1].parse::<u64>().with_context(at)?),
            _ => bail!("{}: unknown line {line:?}", at()),
        }
    }
    let Some(icount) = end else {
        bail!("the record is incomplete: it has no end line");
    };
    let arch = arch.ok_or_else(|| anyhow!("the record names no architecture"))?;
    let initial_sp = initial_sp.ok_or_else(|| anyhow!("the record has no initial SP"))?;
    let program = modules
        .first()
        .map(|m| m.name.clone())
        .ok_or_else(|| anyhow!("the record has no module"))?;
    let map = ModuleMap {
        initial_sp,
        thumb: arch == "arm",
        modules,
    };
    let mut stops = Vec::with_capacity(raw.len());
    for s in raw {
        let t = normalize_b1(&map, s.pc, s.hit, &s.frames)?;
        let quality = match s.conflict {
            None => Quality::Audited,
            Some((pc, next, want)) => {
                let name = |a| {
                    let f = map.frame(a);
                    format!("{}+0x{:x}", f.module, f.offset)
                };
                Quality::TruthConflict {
                    reason: format!(
                        "the return at {} went to {}, the shadow stack had {}",
                        name(pc),
                        name(next),
                        name(want)
                    ),
                }
            }
        };
        stops.push(B1Truth {
            key: t.key,
            frames: t.frames,
            sp: map.sp(s.sp),
            quality,
        });
    }
    Ok(Record {
        arch,
        program,
        map,
        stops,
        workload,
        icount,
    })
}

/// How a driver's output ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolEnd {
    /// the program exited under the debugger
    Exited,
    /// the driver reported a failure
    Error(String),
    /// the output has no end line: the driver did not finish
    Missing,
}

/// A debugger's answers in one run, normalised with that run's module map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolAnswers {
    pub stops: Vec<B1Tool>,
    pub end: ToolEnd,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolLine {
    pc: Option<String>,
    frames: Option<Vec<String>>,
    end: Option<String>,
    detail: Option<String>,
}

fn hex0x(s: &str) -> Result<u64> {
    hex(s
        .strip_prefix("0x")
        .ok_or_else(|| anyhow!("not a 0x address: {s:?}"))?)
}

/// Read one driver's JSON lines. A stop's hit is its rank among the driver's
/// stops at the same PC, in the order the debugger stopped.
pub fn parse_tool(text: &str, map: &ModuleMap) -> Result<ToolAnswers> {
    let mut hits: BTreeMap<u64, u32> = BTreeMap::new();
    let mut stops = Vec::new();
    let mut end = ToolEnd::Missing;
    for (n, line) in text.lines().enumerate() {
        let at = || format!("tool line {}", n + 1);
        if end != ToolEnd::Missing {
            bail!("{}: a line after the end line", at());
        }
        let l: ToolLine = serde_json::from_str(line).with_context(at)?;
        match (l.pc, l.frames, l.end) {
            (Some(pc), Some(frames), None) => {
                let pc = hex0x(&pc).with_context(at)?;
                let frames = frames
                    .iter()
                    .map(|f| hex0x(f))
                    .collect::<Result<Vec<_>>>()
                    .with_context(at)?;
                let hit = hits.entry(pc).or_insert(0);
                *hit += 1;
                stops.push(normalize_b1(map, pc, *hit, &frames)?);
            }
            (None, None, Some(e)) if e == "exited" => end = ToolEnd::Exited,
            (None, None, Some(e)) if e == "error" => {
                end = ToolEnd::Error(l.detail.unwrap_or_default())
            }
            _ => bail!("{}: neither a stop nor an end line", at()),
        }
    }
    Ok(ToolAnswers { stops, end })
}

/// A workload either run did not measure is not measured (the reference's
/// reason first).
fn combined(reference: &Record, run: &Record) -> Workload {
    match (reference.workload, run.workload) {
        (Workload::NotMeasured(r), _) | (_, Workload::NotMeasured(r)) => Workload::NotMeasured(r),
        _ => Workload::Measured,
    }
}

/// Score one debugged run (RFC 4.3, 4.7): its truth audited against the
/// debugger-free reference run of the same workload, the debugger's answers
/// against that truth, compared up to `main` (`[start, end)` offsets in the
/// program, from the unstripped twin) or else the outermost program frame.
///
/// The reference's stops are the population: one the debugged run never
/// reached is `perturbed`, never dropped. A workload either run did not
/// measure is `not_measured`.
pub fn score_b1_run(
    reference: &Record,
    run: &Record,
    tool: &ToolAnswers,
    main: Option<(u64, u64)>,
) -> Result<Report> {
    if reference.program != run.program || reference.arch != run.arch {
        bail!(
            "the reference ran {} ({}) and the run {} ({})",
            reference.program,
            reference.arch,
            run.program,
            run.arch
        );
    }
    let workload = combined(reference, run);
    let mut truth = run.stops.clone();
    mark_perturbed(&reference.stops, &mut truth);
    let reached: BTreeSet<StopKey> = truth.iter().map(|t| t.key.clone()).collect();
    for r in &reference.stops {
        if !reached.contains(&r.key) {
            truth.push(B1Truth {
                quality: Quality::Perturbed,
                ..r.clone()
            });
        }
    }
    let cut = Cut {
        module: run.program.clone(),
        main,
    };
    score_b1(workload, &cut, &truth, &tool.stops)
}

/// What `freshbench dynamic b1` prints.
#[derive(Debug, Serialize)]
pub struct RunReport {
    pub program: String,
    pub arch: String,
    pub workload: Workload,
    pub tool_end: ToolEnd,
    pub report: Report,
}

/// Read the three files of a debugged run and score it.
pub fn b1_files(
    reference: &std::path::Path,
    run: &std::path::Path,
    tool: &std::path::Path,
    main: Option<(u64, u64)>,
) -> Result<RunReport> {
    let read = |p: &std::path::Path| {
        std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))
    };
    let reference = parse_record(&read(reference)?).context("the reference record")?;
    let run_rec = parse_record(&read(run)?).context("the run's record")?;
    let answers = parse_tool(&read(tool)?, &run_rec.map).context("the tool's answers")?;
    let report = score_b1_run(&reference, &run_rec, &answers, main)?;
    let workload = combined(&reference, &run_rec);
    Ok(RunReport {
        program: run_rec.program,
        arch: run_rec.arch,
        workload,
        tool_end: answers.end,
        report,
    })
}

/// `START,END` as `0x` offsets.
pub fn parse_main(s: &str) -> Result<(u64, u64)> {
    let (a, b) = s
        .split_once(',')
        .ok_or_else(|| anyhow!("--main takes START,END, got {s:?}"))?;
    let (a, b) = (hex0x(a.trim())?, hex0x(b.trim())?);
    if a >= b {
        bail!("--main: an empty range {s:?}");
    }
    Ok((a, b))
}
