//! Opt-in measurement of FreshBench's own time and memory (`FRESHBENCH_PROFILE`).
//!
//! Off by default: a span is then one relaxed atomic load and nothing is
//! recorded, so a run without the variable is not slowed down measurably.
//! With `FRESHBENCH_PROFILE=1` the process writes a JSON-lines file, named by
//! `FRESHBENCH_PROFILE_OUT` (default `freshbench-profile.jsonl`, appended to).
//! That file is separate from every result row: this module never touches a
//! row, a score or a cache key, and rows are byte-identical with and without
//! it (`dataset::tests::profiling_does_not_change_rows`).
//!
//! Two kinds of record:
//! * `phase`: a serial section of the run, wall time plus the process peak RSS
//!   when it ended (`VmHWM` on Linux, `ru_maxrss` on macOS; a high-water mark,
//!   so it can only grow from one phase to the next).
//! * `agg`: a stage that runs once per function or file on many threads. Its
//!   `busy_ns` is the sum of the time spent in it over all threads (thread
//!   time, not wall time), with the call count and the longest single call (`max_ns`
//!   wall, which includes waiting for a core; `max_cpu_ns` thread CPU).
//!
//! Tool execution is not measured here; `timing.jsonl` already has it.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;

/// The stages the baseline reports on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Stage {
    /// targets (truth manifests) and the tool's records
    CorpusLoad,
    /// the whole instruction-index phase, which includes `DwarfRanges`
    InstructionIndex,
    /// DWARF line/range reading of one unstripped binary
    DwarfRanges,
    /// DWARF signatures of one unstripped binary (types ground truth)
    DwarfSignatures,
    /// imported function names of one binary
    BinaryImports,
    /// stable function identities (DIE of every target, from DWARF)
    Identities,
    /// parse of a source translation unit
    SourceParse,
    /// FreshBench CFG and features of a source function
    SourceCfg,
    /// Joern CFGs of a whole source translation unit
    JoernSourceCfg,
    /// line-mapping validation against the instruction index
    Evidence,
    /// cache key (graph hashing) and lookup
    CacheKey,
    /// parse of a decompiler output and function lookup
    OutputParse,
    /// FreshBench CFG and features of an output function
    OutputCfg,
    /// Joern CFG of an output function
    JoernOutputCfg,
    /// graph edit distance of the FreshBench CFGs
    Ged,
    /// graph edit distance of the Joern CFGs
    JoernGed,
    /// type comparison and text recovery
    Types,
    /// the parallel scoring section as a whole (wall)
    ScoreParallel,
    /// score cache load and save
    CacheIo,
    /// row serialisation and writing
    RowsWrite,
    /// reading a truth artifact (`rescore --truth`, `report --truth`)
    TruthLoad,
    /// `truth build`, the whole command
    TruthBuild,
    /// report/aggregation commands
    Report,
}

const N: usize = Stage::Report as usize + 1;

const NAMES: [&str; N] = [
    "corpus_load",
    "instruction_index",
    "dwarf_ranges",
    "dwarf_signatures",
    "binary_imports",
    "identities",
    "source_parse",
    "source_cfg",
    "joern_source_cfg",
    "evidence",
    "cache_key",
    "output_parse",
    "output_cfg",
    "joern_output_cfg",
    "ged",
    "joern_ged",
    "types",
    "score_parallel",
    "cache_io",
    "rows_write",
    "truth_load",
    "truth_build",
    "report",
];

impl Stage {
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }
}

static ON: AtomicBool = AtomicBool::new(false);
static COUNT: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static BUSY_NS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static MAX_NS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static MAX_CPU_NS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];
static CPU_NS: [AtomicU64; N] = [const { AtomicU64::new(0) }; N];

struct State {
    out: std::path::PathBuf,
    t0: Instant,
    command: String,
    phases: Vec<Phase>,
    notes: Vec<(String, serde_json::Value)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

#[derive(Serialize)]
struct Phase {
    kind: &'static str,
    stage: &'static str,
    /// start, nanoseconds after the run began
    start_ns: u64,
    wall_ns: u64,
    rss_hwm_kib: Option<u64>,
}

pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Turn profiling on if `FRESHBENCH_PROFILE` is set to anything but `0` or
/// empty. Called once from `main`; library code never reads the environment.
pub fn init_from_env(command: &str) {
    let on = std::env::var("FRESHBENCH_PROFILE").is_ok_and(|v| !v.is_empty() && v != "0");
    if on {
        let out = std::env::var_os("FRESHBENCH_PROFILE_OUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| "freshbench-profile.jsonl".into());
        start(&out, command);
    }
}

/// Start recording into `out` (appended to). Resets all counters.
pub fn start(out: &std::path::Path, command: &str) {
    for i in 0..N {
        COUNT[i].store(0, Ordering::Relaxed);
        BUSY_NS[i].store(0, Ordering::Relaxed);
        MAX_NS[i].store(0, Ordering::Relaxed);
        CPU_NS[i].store(0, Ordering::Relaxed);
        MAX_CPU_NS[i].store(0, Ordering::Relaxed);
    }
    if let Ok(mut s) = STATE.lock() {
        *s = Some(State {
            out: out.to_path_buf(),
            t0: Instant::now(),
            command: command.to_string(),
            phases: Vec::new(),
            notes: Vec::new(),
        });
    }
    ON.store(true, Ordering::Relaxed);
}

/// Attach a fact about the run (`ged_budget`, `jobs`, ...) to its metadata record.
pub fn note(key: &str, value: impl Serialize) {
    if !enabled() {
        return;
    }
    if let (Ok(mut s), Ok(v)) = (STATE.lock(), serde_json::to_value(value)) {
        if let Some(s) = s.as_mut() {
            s.notes.retain(|(k, _)| k != key);
            s.notes.push((key.to_string(), v));
        }
    }
}

/// Time a stage that runs many times, possibly on many threads.
pub fn span(stage: Stage) -> Span {
    Span(enabled().then(|| (stage, Instant::now(), thread_cpu_ns())))
}

/// Time a serial section and record it with the process peak RSS.
pub fn phase(stage: Stage) -> Phase_ {
    Phase_(enabled().then(|| (stage, Instant::now(), thread_cpu_ns())))
}

pub struct Span(Option<(Stage, Instant, u64)>);

impl Drop for Span {
    fn drop(&mut self) {
        if let Some((s, t, c)) = self.0.take() {
            add(
                s,
                t.elapsed().as_nanos() as u64,
                thread_cpu_ns().saturating_sub(c),
            );
        }
    }
}

pub struct Phase_(Option<(Stage, Instant, u64)>);

impl Drop for Phase_ {
    fn drop(&mut self) {
        let Some((s, t, c)) = self.0.take() else {
            return;
        };
        let wall = t.elapsed().as_nanos() as u64;
        add(s, wall, thread_cpu_ns().saturating_sub(c));
        if let Ok(mut st) = STATE.lock() {
            if let Some(st) = st.as_mut() {
                let end = st.t0.elapsed().as_nanos() as u64;
                st.phases.push(Phase {
                    kind: "phase",
                    stage: s.name(),
                    start_ns: end.saturating_sub(wall),
                    wall_ns: wall,
                    rss_hwm_kib: peak_rss_kib(),
                });
            }
        }
    }
}

/// CPU time of the calling thread, nanoseconds: what a span cost the machine,
/// not how long it waited for a core.
fn thread_cpu_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: clock_gettime fills the timespec it is given.
    if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) } != 0 {
        return 0;
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

fn add(s: Stage, ns: u64, cpu: u64) {
    let i = s as usize;
    CPU_NS[i].fetch_add(cpu, Ordering::Relaxed);
    MAX_CPU_NS[i].fetch_max(cpu, Ordering::Relaxed);
    COUNT[i].fetch_add(1, Ordering::Relaxed);
    BUSY_NS[i].fetch_add(ns, Ordering::Relaxed);
    MAX_NS[i].fetch_max(ns, Ordering::Relaxed);
}

/// Write the metadata, phase and aggregate records and stop recording.
/// Without profiling this does nothing.
pub fn finish() {
    if !ON.swap(false, Ordering::Relaxed) {
        return;
    }
    let Some(st) = STATE.lock().ok().and_then(|mut s| s.take()) else {
        return;
    };
    let mut lines = Vec::new();
    let mut meta = run_metadata(&st.command);
    for (k, v) in &st.notes {
        meta[k] = v.clone();
    }
    meta["total_wall_ns"] = (st.t0.elapsed().as_nanos() as u64).into();
    meta["peak_rss_kib"] = peak_rss_kib().into();
    meta["cpu_s"] = cpu_seconds().into();
    meta["load_avg_1m_at_end"] = load_avg_1m().into();
    lines.push(meta);
    for p in &st.phases {
        lines.push(serde_json::to_value(p).unwrap_or_default());
    }
    for i in 0..N {
        let c = COUNT[i].load(Ordering::Relaxed);
        if c > 0 {
            lines.push(serde_json::json!({
                "kind": "agg", "stage": NAMES[i], "count": c,
                "busy_ns": BUSY_NS[i].load(Ordering::Relaxed),
                "cpu_ns": CPU_NS[i].load(Ordering::Relaxed),
                "max_ns": MAX_NS[i].load(Ordering::Relaxed),
                "max_cpu_ns": MAX_CPU_NS[i].load(Ordering::Relaxed),
            }));
        }
    }
    use std::io::Write;
    let w = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&st.out);
    match w {
        Ok(mut f) => {
            // one write call for the whole log, so two processes appending to
            // one file cannot interleave inside a line
            let mut buf = String::new();
            for l in lines {
                buf.push_str(&l.to_string());
                buf.push('\n');
            }
            let _ = f.write_all(buf.as_bytes());
        }
        // profiling must never fail a run
        Err(e) => eprintln!("profile: cannot write {}: {e}", st.out.display()),
    }
}

/// Peak resident set size of this process so far, KiB.
pub fn peak_rss_kib() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/self/status").ok()?;
        let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
        l.split_whitespace().nth(1)?.parse().ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        // SAFETY: getrusage fills a zeroed rusage for the calling process.
        let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) } != 0 {
            return None;
        }
        let v = ru.ru_maxrss as u64;
        // bytes on macOS, KiB on the other Unixes
        Some(if cfg!(target_os = "macos") {
            v / 1024
        } else {
            v
        })
    }
}

/// User + system CPU time of this process, seconds. Unlike wall time it does
/// not grow when other processes compete for the cores.
pub fn cpu_seconds() -> Option<f64> {
    // SAFETY: getrusage fills a zeroed rusage for the calling process.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) } != 0 {
        return None;
    }
    let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    Some(tv(ru.ru_utime) + tv(ru.ru_stime))
}

/// One-minute load average of the machine: a run measured under a load above
/// the core count has wall times that say nothing about FreshBench.
pub fn load_avg_1m() -> Option<f64> {
    let mut l = [0f64; 1];
    // SAFETY: getloadavg writes at most one double.
    (unsafe { libc::getloadavg(l.as_mut_ptr(), 1) } == 1).then_some(l[0])
}

fn cmd_out(cmd: &str, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new(cmd).args(args).output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

fn cpu_model() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/cpuinfo").ok()?;
        let l = s.lines().find(|l| l.starts_with("model name"))?;
        Some(l.split_once(':')?.1.trim().to_string())
    }
    #[cfg(target_os = "macos")]
    {
        cmd_out("sysctl", &["-n", "machdep.cpu.brand_string"])
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

fn memory_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let s = std::fs::read_to_string("/proc/meminfo").ok()?;
        let l = s.lines().find(|l| l.starts_with("MemTotal:"))?;
        Some(l.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024)
    }
    #[cfg(target_os = "macos")]
    {
        cmd_out("sysctl", &["-n", "hw.memsize"])?.parse().ok()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// The run-metadata record: what produced these numbers. Values the binary
/// cannot know come from the environment (`FRESHBENCH_COMMIT`,
/// `FRESHBENCH_CORPUS_REVISION`) or are `null`.
pub fn run_metadata(command: &str) -> serde_json::Value {
    let commit = std::env::var("FRESHBENCH_COMMIT")
        .ok()
        .or_else(|| cmd_out("git", &["rev-parse", "HEAD"]));
    serde_json::json!({
        "kind": "meta",
        "command": command,
        "commit": commit,
        "rustc": env!("FRESHBENCH_RUSTC"),
        "cargo_lock_sha256": env!("FRESHBENCH_LOCK_SHA256"),
        "build_profile": env!("FRESHBENCH_BUILD_PROFILE"),
        "corpus_revision": std::env::var("FRESHBENCH_CORPUS_REVISION").ok(),
        "scorer": crate::score::SCORER,
        "cpu_model": cpu_model(),
        "cores": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "memory_bytes": memory_bytes(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "os_version": cmd_out("uname", &["-sr"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_rss_is_measurable() {
        assert!(peak_rss_kib().is_some_and(|k| k > 0));
    }
}
