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
//! * The shadow stack is audited against the program's static truth
//!   (`AGENTS.md`): a frame in the program, up to the cut, must be the return
//!   address of a `DW_TAG_call_site` in the unstripped twin's DWARF, or the stop
//!   is a truth conflict. A call the plugin saw that DWARF does not have is
//!   reported with the run.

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
    /// return addresses (program offsets) of the calls in the program the run
    /// executed, sorted
    pub calls: Vec<u64>,
    /// a count run's (`count=on`) activations of each stop address, keyed by
    /// the address as the stop was given (a virtual address of the program's
    /// ELF file)
    pub hits: BTreeMap<u64, u32>,
}

/// What the program's unstripped twin says, independently of any run: `main`
/// as `[start, end)` and the return address of every call site that returns,
/// as offsets from the program's first loadable page (the plugin's module start).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticTruth {
    pub main: Option<(u64, u64)>,
    pub call_returns: BTreeSet<u64>,
}

/// Read the static truth from the unstripped twin's symbol table and DWARF.
pub fn static_truth(data: &[u8]) -> Result<StaticTruth> {
    use gimli::{EndianSlice, RunTimeEndian};
    use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol};
    use std::borrow::Cow;
    let file = object::File::parse(data).context("the twin is not an object file")?;
    let base = file
        .segments()
        .map(|s| s.address() & !0xfff)
        .min()
        .ok_or_else(|| anyhow!("the twin has no loadable segment"))?;
    let thumb = file.architecture() == object::Architecture::Arm;
    let code = |a: u64| if thumb { a & !1 } else { a };
    let main = file
        .symbols()
        .find(|s| s.name() == Ok("main") && s.kind() == object::SymbolKind::Text && s.size() > 0)
        .map(|s| {
            let a = code(s.address()) - base;
            (a, a + s.size())
        });
    let load = |id: gimli::SectionId| -> Result<Cow<[u8]>, object::Error> {
        match file.section_by_name(id.name()) {
            Some(s) => s.uncompressed_data(),
            None => Ok(Cow::Borrowed(&[][..])),
        }
    };
    let endian = if file.is_little_endian() {
        RunTimeEndian::Little
    } else {
        RunTimeEndian::Big
    };
    let owned = gimli::DwarfSections::load(load)?;
    let dwarf = owned.borrow(|s| EndianSlice::new(s, endian));
    let mut call_returns = BTreeSet::new();
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        let unit = dwarf.unit(header)?;
        let u = unit.unit_ref(&dwarf);
        let mut cursor = unit.entries();
        while let Some(die) = cursor.next_dfs()? {
            let gnu = die.tag() == gimli::DW_TAG_GNU_call_site;
            if die.tag() != gimli::DW_TAG_call_site && !gnu {
                continue;
            }
            let flag = |a| crate::retruth::flag_value(die.attr_value(a));
            // a tail call jumps: nothing returns to the address after it
            if flag(gimli::DW_AT_call_tail_call) || flag(gimli::DW_AT_GNU_tail_call) {
                continue;
            }
            let attr = if gnu {
                gimli::DW_AT_low_pc
            } else {
                gimli::DW_AT_call_return_pc
            };
            if let Some(ret) = die
                .attr_value(attr)
                .and_then(|v| u.attr_address(v).ok().flatten())
            {
                call_returns.insert(code(ret) - base);
            }
        }
    }
    Ok(StaticTruth { main, call_returns })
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
    let mut raw_calls = Vec::new();
    let mut hits = BTreeMap::new();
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
            ("C", 2) => raw_calls.push(hex(f[1]).with_context(at)?),
            ("H", 3) => {
                let a = hex(f[1]).with_context(at)?;
                let h: u32 = f[2].parse().with_context(at)?;
                if hits.insert(a, h).is_some() {
                    bail!("{}: the stop address {a:x} is counted twice", at());
                }
            }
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
    let mut calls: Vec<u64> = raw_calls
        .into_iter()
        .map(|a| map.frame(a))
        .filter(|f| f.module == program)
        .map(|f| f.offset)
        .collect();
    calls.sort_unstable();
    calls.dedup();
    Ok(Record {
        arch,
        program,
        map,
        stops,
        workload,
        icount,
        calls,
        hits,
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
    hit: Option<u32>,
    frames: Option<Vec<String>>,
    end: Option<String>,
    detail: Option<String>,
}

fn hex0x(s: &str) -> Result<u64> {
    hex(s
        .strip_prefix("0x")
        .ok_or_else(|| anyhow!("not a 0x address: {s:?}"))?)
}

/// Read one driver's JSON lines. A stop's hit is the debugger's own
/// activation count when the driver reports one (`"hit"`: it skipped
/// activations), else its rank among the driver's stops at the same PC, in
/// the order the debugger stopped.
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
                match l.hit {
                    Some(h) if h <= *hit => bail!(
                        "{}: activation {h} at 0x{pc:x} after activation {}",
                        at(),
                        *hit
                    ),
                    Some(h) => *hit = h,
                    None => *hit += 1,
                }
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
/// against that truth, compared up to `main` (from the unstripped twin) or
/// else the outermost program frame. Both runs' truths are first audited
/// against the twin's call sites.
///
/// The reference's stops are the population: one the debugged run never
/// reached is `perturbed`, never dropped. A workload either run did not
/// measure is `not_measured`.
pub fn score_b1_run(
    reference: &Record,
    run: &Record,
    tool: &ToolAnswers,
    twin: &StaticTruth,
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
    let cut = Cut {
        module: run.program.clone(),
        main: twin.main,
    };
    let mut reference_stops = reference.stops.clone();
    audit(&mut reference_stops, &cut, twin);
    let mut truth = run.stops.clone();
    audit(&mut truth, &cut, twin);
    mark_perturbed(&reference_stops, &mut truth);
    let reached: BTreeSet<StopKey> = truth.iter().map(|t| t.key.clone()).collect();
    for r in &reference_stops {
        if !reached.contains(&r.key) {
            truth.push(B1Truth {
                quality: Quality::Perturbed,
                ..r.clone()
            });
        }
    }
    score_b1(workload, &cut, &truth, &tool.stops)
}

/// A stop whose compared frames hold a program address that is no call
/// site's return address is a truth conflict (the stop PC itself is frame 0
/// and is not a return address).
fn audit(stops: &mut [B1Truth], cut: &Cut, twin: &StaticTruth) {
    for t in stops.iter_mut() {
        if t.quality != Quality::Audited {
            continue;
        }
        let Some(depth) = cut.depth(&t.frames) else {
            continue;
        };
        if let Some(f) = t.frames[1..depth]
            .iter()
            .find(|f| f.module == cut.module && !twin.call_returns.contains(&f.offset))
        {
            t.quality = Quality::TruthConflict {
                reason: format!(
                    "the return address {}+0x{:x} is no call site in the program's DWARF",
                    f.module, f.offset
                ),
            };
        }
    }
}

/// What `freshbench dynamic b1` prints.
#[derive(Debug, Serialize)]
pub struct RunReport {
    pub program: String,
    pub arch: String,
    pub workload: Workload,
    pub tool_end: ToolEnd,
    /// calls in the program the run executed whose return address no DWARF
    /// call site has (program offsets): reported, a stop that shows one is a
    /// truth conflict
    pub calls_without_static_truth: Vec<String>,
    pub report: Report,
}

/// Read the three files of a debugged run and score it.
pub fn b1_files(
    reference: &std::path::Path,
    run: &std::path::Path,
    tool: &std::path::Path,
    twin: &std::path::Path,
) -> Result<RunReport> {
    let read = |p: &std::path::Path| {
        std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))
    };
    let reference = parse_record(&read(reference)?).context("the reference record")?;
    let run_rec = parse_record(&read(run)?).context("the run's record")?;
    let answers = parse_tool(&read(tool)?, &run_rec.map).context("the tool's answers")?;
    let twin =
        static_truth(&std::fs::read(twin).with_context(|| format!("reading {}", twin.display()))?)
            .context("the program's unstripped twin")?;
    let report = score_b1_run(&reference, &run_rec, &answers, &twin)?;
    let calls_without_static_truth = run_rec
        .calls
        .iter()
        .filter(|c| !twin.call_returns.contains(c))
        .map(|c| format!("0x{c:x}"))
        .collect();
    let workload = combined(&reference, &run_rec);
    Ok(RunReport {
        program: run_rec.program,
        arch: run_rec.arch,
        workload,
        tool_end: answers.end,
        calls_without_static_truth,
        report,
    })
}

/// The program's function starts (virtual addresses of its ELF file), from
/// the unstripped twin: the boundary track's truth
/// ([`crate::boundaries::truth`]), so a stop is a function the static
/// benchmark also scores.
pub fn function_starts(twin: &[u8]) -> Result<Vec<u64>> {
    Ok(crate::boundaries::truth(twin)?
        .into_iter()
        .map(|f| f.start)
        .collect())
}

/// RFC 4.4: the stops of a workload, chosen from the corpus and the
/// reference trace only. The function starts are ordered by SHA-256 of
/// `"<binary sha256> 0x<start>"`; the first `n` that the count run entered
/// are kept, each with its first activation and activation `ceil(h / 2)`
/// (once when that is the first). Returns `(start, activation)` in that order.
pub fn select_stops(
    binary_sha256: &str,
    starts: &[u64],
    hits: &BTreeMap<u64, u32>,
    n: usize,
) -> Vec<(u64, u32)> {
    use sha2::{Digest, Sha256};
    let mut order: Vec<(Vec<u8>, u64)> = starts
        .iter()
        .map(|&a| {
            (
                Sha256::digest(format!("{binary_sha256} 0x{a:x}")).to_vec(),
                a,
            )
        })
        .collect();
    order.sort();
    order.dedup();
    let mut out = Vec::new();
    for (_, a) in order
        .into_iter()
        .filter(|(_, a)| hits.get(a).copied().unwrap_or(0) > 0)
        .take(n)
    {
        out.push((a, 1));
        let mid = hits[&a].div_ceil(2);
        if mid > 1 {
            out.push((a, mid));
        }
    }
    out
}

/// What `freshbench dynamic stops` prints.
#[derive(Debug, Serialize)]
pub struct StopSelection {
    pub binary_sha256: String,
    /// N, pinned per workload (D9)
    pub functions_asked: usize,
    /// how many functions were kept: fewer than asked when the run entered
    /// fewer
    pub functions_entered: usize,
    /// `0x<virtual address>@<activation>`, in the pinned order
    pub stops: Vec<String>,
}

/// Choose a workload's stops from its count run, the unstripped twin and
/// the executed (stripped) binary.
pub fn stops_files(
    count: &std::path::Path,
    twin: &std::path::Path,
    binary: &std::path::Path,
    n: usize,
) -> Result<StopSelection> {
    let rec = parse_record(
        &std::fs::read_to_string(count).with_context(|| format!("reading {}", count.display()))?,
    )
    .context("the count run's record")?;
    if rec.workload != Workload::Measured {
        bail!(
            "the count run did not measure the workload: {:?}",
            rec.workload
        );
    }
    let starts = function_starts(
        &std::fs::read(twin).with_context(|| format!("reading {}", twin.display()))?,
    )
    .context("the program's unstripped twin")?;
    if let Some(a) = starts.iter().find(|a| !rec.hits.contains_key(a)) {
        bail!("the count run did not count the function start 0x{a:x}");
    }
    let sha = crate::manifest::sha256_file(binary)?;
    let stops = select_stops(&sha, &starts, &rec.hits, n);
    let functions_entered = stops.iter().filter(|s| s.1 == 1).count();
    Ok(StopSelection {
        binary_sha256: sha,
        functions_asked: n,
        functions_entered,
        stops: stops
            .into_iter()
            .map(|(a, k)| format!("0x{a:x}@{k}"))
            .collect(),
    })
}

/// The first difference between two runs' normalised truth, or `None` when
/// they agree (the qualification gate's two-host check, RFC 4.1). Absolute
/// addresses (the initial SP, module placement) are not truth; everything
/// normalised is compared, the instruction count included.
pub fn truth_difference(a: &Record, b: &Record) -> Option<String> {
    if a.arch != b.arch || a.program != b.program {
        return Some(format!(
            "the program: {} ({}) and {} ({})",
            a.program, a.arch, b.program, b.arch
        ));
    }
    if a.workload != b.workload {
        return Some(format!(
            "the workload status: {:?} and {:?}",
            a.workload, b.workload
        ));
    }
    if a.icount != b.icount {
        return Some(format!("guest instructions: {} and {}", a.icount, b.icount));
    }
    if a.stops.len() != b.stops.len() {
        return Some(format!(
            "{} stops and {} stops",
            a.stops.len(),
            b.stops.len()
        ));
    }
    if let Some(i) = (0..a.stops.len()).find(|&i| a.stops[i] != b.stops[i]) {
        return Some(format!("stop {} differs", i + 1));
    }
    if a.calls != b.calls {
        return Some("the executed calls differ".into());
    }
    if a.hits.keys().ne(b.hits.keys()) {
        return Some("the counted stop addresses differ".into());
    }
    if let Some((x, _)) = a.hits.iter().find(|(x, h)| b.hits.get(x) != Some(h)) {
        return Some(format!("the activations of 0x{x:x} differ"));
    }
    None
}
