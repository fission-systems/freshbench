//! Running decompilers: one call per binary, restricted to the selected functions.
//!
//! Every tool sees only the stripped binary and the list of function start
//! addresses (ELF virtual addresses). A tool that rebases the image is given
//! the ELF base so its adapter can translate. Contract for external adapters
//! (`adapters/<tool>/run`):
//!
//! ```text
//! run --binary <stripped> --addresses <file: one 0x... per line> --elf-base 0x... --out <jsonl>
//! ```
//! writing one JSON line per address: `{"address": "0x...", "code": "...", "error": null}`.
//!
//! A call that fails (non-zero exit, timeout, unreadable output) is retried one
//! function at a time, so one bad function costs only itself. What each tool
//! printed is recorded as-is; scoring happens later (`rescore`).

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use object::{Object, ObjectSegment};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub enum Tool {
    /// `fission_cli decomp --json --addresses-file`, run in `cwd` with an optional resource root.
    Fission {
        cli: PathBuf,
        resource_root: Option<PathBuf>,
        function_timeout_ms: u64,
        /// RAYON_NUM_THREADS for each fission_cli (when several run at once)
        rayon_threads: Option<usize>,
        /// Extra environment for each fission_cli process (KB ablation variants).
        env: Vec<(String, String)>,
        /// Environment removed from each fission_cli process before `env`.
        env_remove: Vec<String>,
    },
    /// Any adapter following the script contract.
    Script { name: String, command: Vec<String> },
}

impl Tool {
    pub fn name(&self) -> &str {
        match self {
            Tool::Fission { .. } => "fission",
            Tool::Script { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub binary: String,
    pub function: String,
    pub address: u64,
    pub code: Option<String>,
    pub error: Option<String>,
    /// the tool's own line mappings and variables (required to be scored)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<crate::evidence::Evidence>,
    /// The function name the tool printed/restored, when it reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Structured knowledge provenance emitted for this function, when the
    /// tool reports it. Optional; normal benchmark rows do not require it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge_provenance: Option<Vec<crate::knowledge::KnowledgeRecord>>,
}

/// One function's output: its text, evidence, name and optional provenance.
#[derive(Clone, Debug)]
pub struct Got {
    pub code: String,
    pub evidence: Option<crate::evidence::Evidence>,
    pub name: Option<String>,
    pub knowledge_provenance: Option<Vec<crate::knowledge::KnowledgeRecord>>,
}

/// Lowest PT_LOAD virtual address, page-aligned down (0 for a typical PIE).
pub fn elf_base(data: &[u8]) -> Result<u64> {
    let f = object::File::parse(data)?;
    let lo = f.segments().map(|s| s.address()).min().unwrap_or(0);
    Ok(lo & !0xfff)
}

fn hex_list(addrs: &[u64]) -> String {
    addrs.iter().map(|a| format!("{a:#x}\n")).collect()
}

/// SIGKILL every process of the group `pgid` (the child and whatever it
/// spawned: a shell adapter's JVM or Python stays behind otherwise).
fn kill_group(pgid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{pgid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    let _ = pgid;
}

/// What one tool process (and the processes it waited for) cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub wall_s: f64,
    /// user + system CPU time of the process tree
    pub cpu_s: f64,
    /// peak resident set size, the largest process of the tree
    pub max_rss_mb: f64,
}

impl Usage {
    /// Costs of two calls for the same binary, one after the other.
    pub fn add(&mut self, o: &Usage) {
        self.wall_s += o.wall_s;
        self.cpu_s += o.cpu_s;
        self.max_rss_mb = self.max_rss_mb.max(o.max_rss_mb);
    }
}

/// Reap `pid` if it has exited (`block`: wait for it), with its resource usage.
#[cfg(unix)]
fn reap(pid: u32, block: bool) -> Option<(std::process::ExitStatus, f64, f64)> {
    use std::os::unix::process::ExitStatusExt;
    let mut status = 0;
    // SAFETY: wait4 writes into the two out-parameters, which are valid for the call.
    let (r, ru) = unsafe {
        let mut ru: libc::rusage = std::mem::zeroed();
        let r = libc::wait4(
            pid as libc::pid_t,
            &mut status,
            if block { 0 } else { libc::WNOHANG },
            &mut ru,
        );
        (r, ru)
    };
    if r != pid as libc::pid_t {
        return None;
    }
    let secs = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    // ru_maxrss is kilobytes on Linux and bytes on macOS
    let rss_mb = ru.ru_maxrss as f64
        / if cfg!(target_os = "macos") {
            1048576.0
        } else {
            1024.0
        };
    Some((
        std::process::ExitStatus::from_raw(status),
        secs(ru.ru_utime) + secs(ru.ru_stime),
        rss_mb,
    ))
}

/// Out of memory, the kernel kills the tool (and what it spawns), not the
/// harness: the tool's processes start with the highest `oom_score_adj`.
/// Under a memory cap with equal scores, a run lost FreshBench itself after the
/// tool, and with it every row of the job.
#[cfg(target_os = "linux")]
fn prefer_as_oom_victim(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: open, write and close are async-signal-safe and allocate nothing;
    // a failure leaves the inherited score.
    unsafe {
        cmd.pre_exec(|| {
            let fd = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY);
            if fd >= 0 {
                libc::write(fd, b"1000".as_ptr().cast(), 4);
                libc::close(fd);
            }
            Ok(())
        });
    }
}

/// Run `cmd` in its own process group, killing the whole group after
/// `timeout` (and any leftovers once it exits). Returns (exit ok, stdout,
/// stderr tail).
pub fn run_with_timeout(cmd: Command, timeout: Duration) -> Result<(bool, Vec<u8>, String)> {
    run_measured(cmd, timeout).map(|(ok, out, err, _)| (ok, out, err))
}

/// [`run_with_timeout`] with the wall time, CPU time and peak memory of the
/// process tree (CPU and memory on Unix; elsewhere wall time only).
pub fn run_measured(cmd: Command, timeout: Duration) -> Result<(bool, Vec<u8>, String, Usage)> {
    run_timed(cmd, timeout).map(|(ok, out, err, usage, _)| (ok, out, err, usage))
}

/// Uniform per-file limit for captured tool results and diagnostics.
const MAX_OUTPUT_BYTES: u64 = 256 * 1024 * 1024;

fn read_output(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut out)?;
    if out.len() as u64 > limit {
        bail!("{NOT_JSON}: output exceeds {limit} bytes");
    }
    Ok(out)
}

/// [`run_measured`], plus whether the harness stopped the process at its timeout.
fn run_timed(cmd: Command, timeout: Duration) -> Result<(bool, Vec<u8>, String, Usage, bool)> {
    run_captured(cmd, timeout, None, MAX_OUTPUT_BYTES)
}

/// Script adapters return their result in --out, not stdout. Monitor that
/// file too, and do not keep their incidental stdout. Polling limits disk
/// growth (not a hard disk quota); bounded reads enforce the memory limit.
fn run_captured(
    mut cmd: Command,
    timeout: Duration,
    extra: Option<&Path>,
    limit: u64,
) -> Result<(bool, Vec<u8>, String, Usage, bool)> {
    let dir = tempfile::tempdir()?;
    let (out_p, err_p) = (dir.path().join("out"), dir.path().join("err"));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(target_os = "linux")]
    prefer_as_oom_victim(&mut cmd);
    let stdout = if extra.is_some() {
        Stdio::null()
    } else {
        Stdio::from(std::fs::File::create(&out_p)?)
    };
    let oversized = || {
        [Some(out_p.as_path()), Some(err_p.as_path()), extra]
            .into_iter()
            .flatten()
            .any(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > limit))
    };
    let mut exceeded = false;
    #[allow(unused_mut)]
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(std::fs::File::create(&err_p)?)
        .spawn()
        .context("spawn")?;
    let start = Instant::now();
    let mut usage = Usage::default();
    #[cfg(unix)]
    let status = loop {
        if let Some((s, cpu, rss)) = reap(child.id(), false) {
            kill_group(child.id());
            (usage.cpu_s, usage.max_rss_mb) = (cpu, rss);
            break Some(s);
        }
        exceeded = oversized();
        if exceeded || start.elapsed() > timeout {
            kill_group(child.id());
            if let Some((_, cpu, rss)) = reap(child.id(), true) {
                (usage.cpu_s, usage.max_rss_mb) = (cpu, rss);
            }
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    #[cfg(not(unix))]
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        exceeded = oversized();
        if exceeded || start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    usage.wall_s = start.elapsed().as_secs_f64();
    if exceeded || oversized() {
        return Ok((
            false,
            vec![],
            format!("{NOT_JSON}: output exceeds {limit} bytes"),
            usage,
            false,
        ));
    }
    let out = if extra.is_some() {
        vec![]
    } else {
        read_output(&out_p, limit)?
    };
    let mut file = std::fs::File::open(&err_p)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(8000)))?;
    let mut bytes = Vec::new();
    file.take(8000).read_to_end(&mut bytes)?;
    let err = String::from_utf8_lossy(&bytes);
    let tail = err
        .chars()
        .rev()
        .take(2000)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    match status {
        // the way the process ended goes into the text: a call the kernel killed
        // at the memory cap has no other mark (`signal: 9 (SIGKILL)`), and a
        // wrapper that reports its child's death as `exit status: 137` shows it
        Some(s) if !s.success() => Ok((false, out, format!("{tail}\n[{s}]"), usage, false)),
        Some(s) => Ok((s.success(), out, tail, usage, false)),
        None => Ok((
            false,
            out,
            format!("{TIMEOUT} {}s", timeout.as_secs()),
            usage,
            true,
        )),
    }
}

/// A call FreshBench stopped at its own time limit (the per-call limit of
/// [`bisect`]); the text is the one every such call has always had. Told apart
/// from the tool's failures by type, not by text: what a tool prints (its own
/// per-function timeout, whatever its wording) never reads as one.
#[derive(Debug)]
struct HarnessTimeout(String);

impl std::fmt::Display for HarnessTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HarnessTimeout {}

/// Reject ambiguous or foreign answers before they can enter a bisection's
/// shared result map. The contract allows exactly one answer per address.
fn insert_answer(
    m: &mut BTreeMap<u64, Result<Got, String>>,
    addrs: &[u64],
    a: u64,
    answer: Result<Got, String>,
) -> Result<()> {
    if addrs.binary_search(&a).is_err() {
        bail!("{NOT_JSON}: unrequested address {a:#x}");
    }
    if m.insert(a, answer).is_some() {
        bail!("{NOT_JSON}: duplicate address {a:#x}");
    }
    Ok(())
}

/// address -> (code or error) for one call of the tool on `addrs`.
fn call(
    tool: &Tool,
    binary: &Path,
    addrs: &[u64],
    base: u64,
    timeout: Duration,
    stats: &mut CallStats,
) -> Result<BTreeMap<u64, Result<Got, String>>> {
    let dir = tempfile::tempdir()?;
    let af = dir.path().join("addrs.txt");
    std::fs::write(&af, hex_list(addrs))?;
    match tool {
        Tool::Fission {
            cli,
            resource_root,
            function_timeout_ms,
            rayon_threads,
            env,
            env_remove,
        } => {
            let mut c = Command::new(cli);
            for key in env_remove {
                c.env_remove(key);
            }
            if let Some(n) = rayon_threads {
                c.env("RAYON_NUM_THREADS", n.to_string());
            }
            c.arg("--no-db").arg("decomp").arg(binary).args([
                "--json",
                "--no-header",
                "--no-warnings",
            ]);
            c.arg("--addresses-file")
                .arg(&af)
                .arg("--timeout-ms")
                .arg(function_timeout_ms.to_string());
            if let Some(r) = resource_root {
                c.arg("--resource-root").arg(r);
            }
            c.env("FISSION_BENCHMARK_NO_CACHE", "1");
            for (key, value) in env {
                c.env(key, value);
            }
            let (ok, out, err, u, timed_out) = run_timed(c, timeout)?;
            stats.usage.add(&u);
            if timed_out {
                return Err(HarnessTimeout(format!("{FISSION_FAILED}: {err}")).into());
            }
            if !ok {
                bail!("{FISSION_FAILED}: {err}");
            }
            let v: serde_json::Value =
                serde_json::from_slice(&out).context(format!("fission_cli {NOT_JSON}"))?;
            let items = match v {
                serde_json::Value::Array(a) => a,
                serde_json::Value::Object(mut o) => {
                    match o.remove("functions").or_else(|| o.remove("results")) {
                        Some(serde_json::Value::Array(a)) => a,
                        _ => bail!("fission_cli {NOT_JSON}: missing results array"),
                    }
                }
                _ => bail!("fission_cli {NOT_JSON}: expected results array"),
            };
            let mut m = BTreeMap::new();
            for it in items {
                let Some(a) = it
                    .get("address")
                    .and_then(|a| a.as_str())
                    .and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok())
                else {
                    bail!("fission_cli {NOT_JSON}: invalid address");
                };
                let name = it.get("name").and_then(|v| v.as_str()).map(str::to_owned);
                let knowledge_provenance = match it.get("knowledge_provenance") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(value) => Some(
                        serde_json::from_value::<Vec<crate::knowledge::KnowledgeRecord>>(
                            value.clone(),
                        )
                        .context(format!(
                            "fission_cli {NOT_JSON}: invalid knowledge_provenance"
                        ))?,
                    ),
                };
                let answer = match it.get("code").and_then(|c| c.as_str()) {
                    Some(code) => Ok(Got {
                        code: code.to_string(),
                        evidence: crate::evidence::Evidence::from_json(&it),
                        name,
                        knowledge_provenance,
                    }),
                    None => Err(it
                        .get("error")
                        .map(|e| e.to_string())
                        .unwrap_or_else(|| "no code".into())),
                };
                insert_answer(&mut m, addrs, a, answer)?;
            }
            Ok(m)
        }
        Tool::Script { command, .. } => {
            let outf = dir.path().join("out.jsonl");
            let mut c = Command::new(&command[0]);
            c.args(&command[1..])
                .arg("--binary")
                .arg(binary)
                .arg("--addresses")
                .arg(&af);
            c.arg("--elf-base")
                .arg(format!("{base:#x}"))
                .arg("--out")
                .arg(&outf);
            let (ok, _, err, u, timed_out) =
                run_captured(c, timeout, Some(&outf), MAX_OUTPUT_BYTES)?;
            stats.usage.add(&u);
            if timed_out {
                return Err(HarnessTimeout(format!("{ADAPTER_FAILED}: {err}")).into());
            }
            if !ok {
                bail!("{ADAPTER_FAILED}: {err}");
            }
            #[derive(Deserialize)]
            struct Line {
                address: String,
                code: Option<String>,
                error: Option<String>,
                /// the function stopped at a time limit the adapter set from
                /// FreshBench's settings (`adapters/README.md`), as the tool
                /// signalled it: FreshBench's limit, enforced by the tool
                #[serde(default)]
                timed_out: bool,
            }
            let mut m = BTreeMap::new();
            let bytes = read_output(&outf, MAX_OUTPUT_BYTES).context(NO_OUTPUT)?;
            let text = std::str::from_utf8(&bytes).context(NOT_JSON)?;
            let mut timeouts = 0;
            for line in text.lines() {
                if line.trim().is_empty() {
                    continue;
                }
                let raw: serde_json::Value = serde_json::from_str(line).context(NOT_JSON)?;
                let l: Line = serde_json::from_value(raw.clone()).context(NOT_JSON)?;
                let a = u64::from_str_radix(l.address.trim_start_matches("0x"), 16)
                    .context(NOT_JSON)?;
                let no_code = l.code.as_deref().is_none_or(|c| c.trim().is_empty());
                if l.timed_out && no_code {
                    timeouts += 1;
                }
                insert_answer(
                    &mut m,
                    addrs,
                    a,
                    match l.code {
                        Some(c) if !c.trim().is_empty() => Ok(Got {
                            code: c,
                            evidence: crate::evidence::Evidence::from_json(&raw),
                            name: None,
                            knowledge_provenance: None,
                        }),
                        _ => Err(l.error.unwrap_or_else(|| "no code".into())),
                    },
                )?;
            }
            stats.timeouts += timeouts;
            Ok(m)
        }
    }
}

/// What happened while one binary was decompiled.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CallStats {
    /// tool invocations (1 when the whole binary went through at once)
    pub calls: u32,
    /// invocations that crashed or timed out
    pub failed_calls: u32,
    /// wall time, CPU time and peak memory of all invocations
    #[serde(default)]
    pub usage: Usage,
    /// FreshBench's time limits the binary ran into: calls the harness
    /// stopped at their limit and the binary's budget once spent (from the
    /// harness's clock), and functions an adapter marks `timed_out` (a limit
    /// it set from FreshBench's settings, from the tool's own structured
    /// signal). Never the job's deadline, never a tool's own text
    /// ([`needs_solo_rerun`]).
    #[serde(default)]
    pub timeouts: u32,
}

/// A job's deadline given as Unix seconds (`--deadline`), as an instant and
/// the time that was left when the job read it; `None` without one.
pub fn job_deadline(unix_s: Option<u64>) -> Option<(std::time::Instant, Duration)> {
    let end = std::time::UNIX_EPOCH + Duration::from_secs(unix_s?);
    let left = end
        .duration_since(std::time::SystemTime::now())
        .unwrap_or(Duration::ZERO);
    Some((std::time::Instant::now() + left, left))
}

/// The time limit for one call within a job's deadline: `limit`, or less when
/// the job ends sooner; `Err` with the timeout text once the job's time is spent.
pub fn within_job(
    limit: Duration,
    job: Option<(std::time::Instant, Duration)>,
) -> std::result::Result<Duration, String> {
    let Some((end, len)) = job else {
        return Ok(limit);
    };
    let left = end.saturating_duration_since(std::time::Instant::now());
    if left.is_zero() {
        Err(format!(
            "{TIMEOUT} {}s: the job's time budget is spent",
            len.as_secs()
        ))
    } else {
        Ok(limit.min(left))
    }
}

/// How many `binary_timeout`s one binary may take in all, bisection included.
pub const BINARY_BUDGET_FACTOR: u32 = 2;

/// Decompile `addrs` in one call; a call that crashes or times out is bisected
/// until the failing function is alone, so one bad function costs that
/// function and never the rest of the binary. A function is blamed only when
/// it fails by itself. A subset's time limit is `function_timeout` per
/// function, at most `binary_timeout`.
///
/// All calls for one binary share `deadline`. A tool whose fixed cost per call
/// (loading the binary, recovering its whole CFG) exceeds the limit times out
/// on every subset, and bisecting it makes about two calls per function: one
/// armv7 binary held a CI job for five hours that way. Once the deadline has
/// passed, every function not yet decompiled is a timeout, with the deadline's
/// own reason (`deadline.1`).
#[allow(clippy::too_many_arguments)]
fn bisect(
    tool: &Tool,
    binary: &Path,
    addrs: &[u64],
    base: u64,
    (binary_timeout, function_timeout): (Duration, Duration),
    deadline: (std::time::Instant, &str, bool),
    stats: &mut CallStats,
    out: &mut BTreeMap<u64, Result<Got, String>>,
) {
    let left = deadline
        .0
        .saturating_duration_since(std::time::Instant::now());
    if left.is_zero() {
        for a in addrs {
            out.insert(*a, Err(deadline.1.to_string()));
        }
        // the binary's own budget is FreshBench's limit; the job's deadline is not
        if !deadline.2 {
            stats.timeouts += 1;
        }
        return;
    }
    let wanted = function_timeout
        .saturating_mul(addrs.len() as u32)
        .min(binary_timeout)
        .max(function_timeout);
    let limit = wanted.min(left);
    // a call whose limit the deadline cut short and that ran into it was
    // stopped by the deadline, not by the tool's own limit
    let clipped = left < wanted;
    stats.calls += 1;
    match call(tool, binary, addrs, base, limit, stats) {
        Ok(m) => out.extend(m),
        Err(e) => {
            stats.failed_calls += 1;
            // stopped at its own limit, or at the binary's budget that cut it
            // short; a limit the job's deadline cut short is the deadline's
            if e.downcast_ref::<HarnessTimeout>().is_some() && !(clipped && deadline.2) {
                stats.timeouts += 1;
            }
            let text = format!("{e:#}");
            if addrs.len() == 1 {
                let why = if clipped && failure_kind(&text) == "timeout" {
                    deadline.1.to_string()
                } else {
                    text
                };
                out.insert(addrs[0], Err(why));
            } else {
                let (l, r) = addrs.split_at(addrs.len() / 2);
                bisect(
                    tool,
                    binary,
                    l,
                    base,
                    (binary_timeout, function_timeout),
                    deadline,
                    stats,
                    out,
                );
                bisect(
                    tool,
                    binary,
                    r,
                    base,
                    (binary_timeout, function_timeout),
                    deadline,
                    stats,
                    out,
                );
            }
        }
    }
}

/// Decompile `funcs` (address -> name) of one binary; a failed call is bisected.
pub fn decompile_binary(
    tool: &Tool,
    binary: &Path,
    binary_name: &str,
    funcs: &BTreeMap<u64, String>,
    binary_timeout: Duration,
    function_timeout: Duration,
) -> Result<Vec<Record>> {
    decompile_binary_stats(
        tool,
        binary,
        binary_name,
        funcs,
        binary_timeout,
        function_timeout,
    )
    .map(|(r, _)| r)
}

/// [`decompile_binary`] with the number of tool calls it took.
pub fn decompile_binary_stats(
    tool: &Tool,
    binary: &Path,
    binary_name: &str,
    funcs: &BTreeMap<u64, String>,
    binary_timeout: Duration,
    function_timeout: Duration,
) -> Result<(Vec<Record>, CallStats)> {
    decompile_binary_until(
        tool,
        binary,
        binary_name,
        funcs,
        binary_timeout,
        function_timeout,
        None,
    )
}

/// [`decompile_binary_stats`] within a job's deadline `(when, its length)`:
/// a binary never runs past it, and every function not decompiled by then
/// is a timeout. A CI job has a hard time limit; without this, the binaries
/// still running when it is reached leave no record at all, and a tool that
/// is slow on a whole build loses its rows instead of being charged for them.
pub fn decompile_binary_until(
    tool: &Tool,
    binary: &Path,
    binary_name: &str,
    funcs: &BTreeMap<u64, String>,
    binary_timeout: Duration,
    function_timeout: Duration,
    job: Option<(std::time::Instant, Duration)>,
) -> Result<(Vec<Record>, CallStats)> {
    let data = std::fs::read(binary)?;
    let base = elf_base(&data)?;
    let addrs: Vec<u64> = funcs.keys().copied().collect();
    let mut got = BTreeMap::new();
    let mut stats = CallStats::default();
    if !addrs.is_empty() {
        let budget = binary_timeout.saturating_mul(BINARY_BUDGET_FACTOR);
        let own = std::time::Instant::now() + budget;
        let (when, why, the_job) = match job {
            Some((end, len)) if end < own => (
                end,
                format!(
                    "{TIMEOUT} {}s: the job's time budget is spent",
                    len.as_secs()
                ),
                true,
            ),
            _ => (
                own,
                format!(
                    "{TIMEOUT} {}s: the binary's time budget is spent",
                    budget.as_secs()
                ),
                false,
            ),
        };
        bisect(
            tool,
            binary,
            &addrs,
            base,
            (binary_timeout, function_timeout),
            (when, &why, the_job),
            &mut stats,
            &mut got,
        );
    }
    let recs = funcs
        .iter()
        .map(|(a, name)| {
            let r = got.remove(a).unwrap_or_else(|| Err(MISSING.into()));
            let (code, error, evidence, got_name, knowledge_provenance) = match r {
                Ok(got) => (
                    Some(got.code),
                    None,
                    got.evidence,
                    got.name,
                    got.knowledge_provenance,
                ),
                Err(e) => (None, Some(e), None, None, None),
            };
            Record {
                binary: binary_name.to_string(),
                function: name.clone(),
                address: *a,
                code,
                error,
                evidence,
                name: got_name,
                knowledge_provenance,
            }
        })
        .collect();
    Ok((recs, stats))
}

/// The text of a function whose deadline was the job's, not the tool's
/// (`dataset::is_job_deadline` reads it).
const JOB_SPENT: &str = "the job's time budget is spent";

/// Whether a binary decompiled while `jobs - 1` others ran beside it must be
/// decompiled again alone before its result is the tool's (owner decision of
/// 2026-12-03; DecBench #20/#22/#79). Beside other binaries a timeout depends
/// on what shared the runner's CPUs, and a kill at the memory cap on which
/// call the kernel chose: neither is the tool's own result until it happens
/// alone. The rule is the same for every tool and reads no tool's wording:
///
/// * a time limit of FreshBench's ran out (`stats.timeouts`): a call the
///   harness stopped at its limit or the binary's budget spent (from the
///   harness's clock), or a function an adapter marks `timed_out` because
///   it stopped at the per-function limit the adapter set from FreshBench's
///   settings (Ghidra's `GHIDRA_FUNCTION_TIMEOUT` via `isTimedOut()`,
///   ghidra-rs's `GHIDRA_RS_FUNCTION_TIMEOUT`). A timeout FreshBench did not
///   configure, or one a tool reports only in text (fission_cli's
///   `--timeout-ms` has no structured field), is the tool's answer;
/// * a function killed at the cap: SIGKILL as `run_measured` saw it, or as an
///   adapter reports its child's death (`adapters/common/exitnote.py`, the
///   one documented form, [`is_oom_kill`]);
/// * once the job's cap killed anything (`kills`, the cgroup's count while
///   the binaries ran), a crash, which is how a wrapper that hides its
///   child's death reports a kill (the fallback `reuse::mark_after_kills`
///   uses).
///
/// The job's deadline is never a trigger: it is FreshBench's failure either
/// way. Never at `jobs <= 1`: the binary already ran alone (D1: such a kill is
/// the tool's and is reused).
pub fn needs_solo_rerun(records: &[Record], stats: &CallStats, jobs: usize, kills: u64) -> bool {
    jobs > 1
        && (stats.timeouts > 0
            || records
                .iter()
                .filter_map(|r| r.error.as_deref())
                .any(|e| match failure_kind(e) {
                    "oom" => true,
                    "crash" => kills > 0,
                    _ => false,
                }))
}

/// A binary decompiled again alone ([`needs_solo_rerun`]): what its first
/// run beside other binaries gave, kept beside the solo result's cost in
/// `timing.jsonl` (`speed::Timing::solo_rerun`), so an auditor sees that the
/// rerun happened and what it replaced. The records are the solo run's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoloRerun {
    /// binaries that ran at once in the first run
    pub first_jobs: u32,
    /// the first run's functions by outcome: `code`, or the failure kind
    /// ([`failure_kind`])
    pub first: BTreeMap<String, u64>,
    pub first_calls: u32,
    pub first_failed_calls: u32,
    pub first_usage: Usage,
    /// processes the job's memory cap had killed when the rerun was decided
    pub kills: u64,
    /// `ran`: the records are the solo run's own result; `job_deadline`: the
    /// job's deadline left no time for it or cut it, and every function of
    /// the binary carries the deadline's text (an infrastructure error, never
    /// the tool's failure)
    pub outcome: String,
}

impl SoloRerun {
    fn first(records: &[Record], stats: &CallStats, jobs: usize, kills: u64) -> SoloRerun {
        let mut first = BTreeMap::new();
        for r in records {
            let k = match r.error.as_deref() {
                _ if r.code.is_some() => "code",
                Some(e) => failure_kind(e),
                None => "empty",
            };
            *first.entry(k.to_string()).or_insert(0) += 1;
        }
        SoloRerun {
            first_jobs: jobs as u32,
            first,
            first_calls: stats.calls,
            first_failed_calls: stats.failed_calls,
            first_usage: stats.usage,
            kills,
            outcome: String::new(),
        }
    }
}

/// Decompile `funcs` of one binary again, alone (nothing else may run in the
/// job meanwhile), under the same limits as its first run and within the
/// job's deadline `job`. `first` is that first run, beside `first_jobs - 1`
/// other binaries, and `kills` the job's count of kills at the cap
/// ([`needs_solo_rerun`]). The result is the solo run's records, unless the
/// deadline left no time for it or cut it: then every function of the binary
/// is the job deadline's (rerun with the job), never the tool's failure.
#[allow(clippy::too_many_arguments)]
pub fn solo_rerun(
    tool: &Tool,
    binary: &Path,
    binary_name: &str,
    funcs: &BTreeMap<u64, String>,
    (binary_timeout, function_timeout): (Duration, Duration),
    job: Option<(std::time::Instant, Duration)>,
    first: (&[Record], &CallStats),
    (first_jobs, kills): (usize, u64),
) -> Result<(Vec<Record>, CallStats, SoloRerun)> {
    let mut solo = SoloRerun::first(first.0, first.1, first_jobs, kills);
    // with no time left this makes no call: every function is the deadline's
    let (records, stats) = decompile_binary_until(
        tool,
        binary,
        binary_name,
        funcs,
        binary_timeout,
        function_timeout,
        job,
    )?;
    let len = job.map_or(Duration::ZERO, |(_, len)| len);
    let (records, cut) = solo_verdict(records, len);
    solo.outcome = if cut { "job_deadline" } else { "ran" }.into();
    Ok((records, stats, solo))
}

/// A solo rerun's records as the binary's result: as they are, or, when the
/// job's deadline (of length `len`) cut any of its functions, every function
/// the deadline's, those the run finished included (`true`). Only a complete
/// solo run is the tool's result; a cut one is rerun with its job.
pub fn solo_verdict(records: Vec<Record>, len: Duration) -> (Vec<Record>, bool) {
    if !records
        .iter()
        .any(|r| r.error.as_deref().is_some_and(|e| e.contains(JOB_SPENT)))
    {
        return (records, false);
    }
    let text = format!(
        "{TIMEOUT} {}s: {JOB_SPENT} before the binary's solo rerun ended",
        len.as_secs()
    );
    let cut = records
        .into_iter()
        .map(|r| Record {
            code: None,
            error: Some(text.clone()),
            evidence: None,
            name: None,
            knowledge_provenance: None,
            ..r
        })
        .collect();
    (cut, true)
}

/// Processes the kernel killed at the memory cap of this process's cgroup so
/// far (`oom_kill` of its `memory.events`, the count `ci/capped.sh` reads at
/// the end); 0 where there is none to read (not Linux, no cgroup v2).
pub fn cgroup_oom_kills() -> u64 {
    #[cfg(target_os = "linux")]
    {
        let read = || -> Option<u64> {
            let cg = std::fs::read_to_string("/proc/self/cgroup").ok()?;
            let path = cg.lines().find_map(|l| l.strip_prefix("0::"))?;
            oom_kills_of(
                &std::fs::read_to_string(format!("/sys/fs/cgroup{path}/memory.events")).ok()?,
            )
        };
        read().unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    0
}

/// The `oom_kill` count of a cgroup's `memory.events` text.
pub fn oom_kills_of(events: &str) -> Option<u64> {
    events.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        (w.next()? == "oom_kill").then(|| w.next()?.parse().ok())?
    })
}

/// The functions `tool`'s own analysis finds in `binary`, no addresses given
/// (`adapters/README.md`, list mode): `(start, end)` with `end` when known.
pub fn list_functions(
    tool: &Tool,
    binary: &Path,
    timeout: Duration,
) -> Result<Vec<(u64, Option<u64>)>> {
    list_functions_measured(tool, binary, timeout).map(|(f, _)| f)
}

/// Function starts with their ends where the tool gave one.
pub type Found = Vec<(u64, Option<u64>)>;

/// [`list_functions`] with what the run cost.
pub fn list_functions_measured(
    tool: &Tool,
    binary: &Path,
    timeout: Duration,
) -> Result<(Found, Usage)> {
    list_functions_export(tool, binary, timeout).map(|l| (l.found, l.usage))
}

/// What one list-mode call gave: the functions, what the tool exported beside
/// them, what it cost, and the adapter's output as written (`raw`) so a stored
/// listing can be read again by the reader of the day (`reuse::Listed`).
#[derive(Clone, Debug)]
pub struct Listing {
    pub found: Found,
    pub export: crate::export::Export,
    pub usage: Usage,
    /// the adapter's `--out` file; none for a tool that is not an adapter
    pub raw: Option<String>,
}

/// [`list_functions_measured`] with what the tool exported beside its list
/// (`export.rs`: per-function attributes and the tracks it declares, from
/// the same call). Fission's list is its own output, not an adapter's, and
/// exports nothing here.
pub fn list_functions_export(tool: &Tool, binary: &Path, timeout: Duration) -> Result<Listing> {
    let hex = |s: &str| u64::from_str_radix(s.trim().trim_start_matches("0x"), 16);
    match tool {
        Tool::Fission {
            cli,
            resource_root,
            env,
            env_remove,
            ..
        } => {
            let mut c = Command::new(cli);
            for key in env_remove {
                c.env_remove(key);
            }
            c.arg("--no-db").arg("list").arg(binary).arg("--json");
            if let Some(r) = resource_root {
                c.arg("--resource-root").arg(r);
            }
            for (key, value) in env {
                c.env(key, value);
            }
            let (ok, out, err, usage) = run_measured(c, timeout)?;
            if !ok {
                bail!("{FISSION_FAILED}: {err}");
            }
            let v: Vec<serde_json::Value> =
                serde_json::from_slice(&out).context(format!("fission_cli {NOT_JSON}"))?;
            let mut found = Vec::new();
            for it in v {
                let flag = |k: &str| it.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
                // imports and thunks are not functions of the binary
                if flag("is_import") || flag("is_thunk_like") {
                    continue;
                }
                let Some(a) = it.get("address").and_then(|a| a.as_str()) else {
                    continue;
                };
                let start = hex(a).context(format!("fission_cli {NOT_JSON} (bad address)"))?;
                let size = it.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
                found.push((start, (size > 0).then(|| start + size)));
            }
            Ok(Listing {
                found,
                export: crate::export::Export::default(),
                usage,
                raw: None,
            })
        }
        Tool::Script { command, .. } => {
            let dir = tempfile::tempdir()?;
            let outf = dir.path().join("functions.jsonl");
            let data = std::fs::read(binary)?;
            let mut c = Command::new(&command[0]);
            c.args(&command[1..])
                .arg("--list-functions")
                .arg("--binary")
                .arg(binary)
                .arg("--elf-base")
                .arg(format!("{:#x}", elf_base(&data)?))
                .arg("--out")
                .arg(&outf);
            let (ok, _, err, usage, _) = run_captured(c, timeout, Some(&outf), MAX_OUTPUT_BYTES)?;
            if !ok {
                bail!("{ADAPTER_FAILED}: {err}");
            }
            let text = String::from_utf8(read_output(&outf, MAX_OUTPUT_BYTES).context(NO_OUTPUT)?)
                .context(NOT_JSON)?;
            // a line of the function list that does not parse is output the
            // harness cannot read: never the tool's result, never reused
            let (found, export) = crate::export::parse_listing(&text)
                .map_err(|e| anyhow::anyhow!("adapter {NOT_JSON} (function list): {e:#}"))?;
            Ok(Listing {
                found,
                export,
                usage,
                raw: Some(text),
            })
        }
    }
}

pub use crate::taxonomy::{failure_kind, is_oom_kill};
// the phrases `failure_kind` sorts on are defined next to it
use crate::taxonomy::{ADAPTER_FAILED, FISSION_FAILED, MISSING, NOT_JSON, NO_OUTPUT, TIMEOUT};

/// [`list_functions_measured`] within a job's deadline: the call's limit is
/// `asked`, or less when the job ends sooner, and a call the deadline cut
/// short that ran into it carries the job's text, not a tool timeout.
pub fn list_functions_within(
    tool: &Tool,
    binary: &Path,
    asked: Duration,
    job: Option<(std::time::Instant, Duration)>,
) -> Result<(Found, Usage)> {
    list_functions_within_export(tool, binary, asked, job).map(|l| (l.found, l.usage))
}

/// [`list_functions_within`] with what the tool exported beside its list.
pub fn list_functions_within_export(
    tool: &Tool,
    binary: &Path,
    asked: Duration,
    job: Option<(std::time::Instant, Duration)>,
) -> Result<Listing> {
    let limit = within_job(asked, job).map_err(anyhow::Error::msg)?;
    list_functions_export(tool, binary, limit).map_err(|e| match job {
        Some((_, len)) if limit < asked && failure_kind(&format!("{e:#}")) == "timeout" => {
            anyhow::anyhow!(
                "{TIMEOUT} {}s: the job's time budget is spent",
                len.as_secs()
            )
        }
        _ => e,
    })
}

/// Variables that turn on error reporting in FreshBench (`FRESHBENCH_SENTRY`),
/// in Fission (`FISSION_SENTRY`), or in any tool built with a Sentry SDK that
/// reads `SENTRY_DSN` on its own. A measured tool inherits FreshBench's
/// environment, so any of them would instrument the run being measured.
pub const TELEMETRY_ENV: [&str; 3] = ["FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN"];

/// The [`TELEMETRY_ENV`] variables `lookup` reports as set: non-empty, and for
/// the opt-in flags anything but `0`.
pub fn telemetry_env_set(lookup: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    TELEMETRY_ENV
        .into_iter()
        .filter(|key| {
            lookup(key).is_some_and(|v| {
                let v = v.trim();
                !v.is_empty() && (*key == "SENTRY_DSN" || v != "0")
            })
        })
        .collect()
}

/// Refuse to start a measurement (`decompile`, `boundaries`, `sweep run`)
/// while telemetry is enabled. Measurements run uninstrumented, so that
/// timings and outputs never depend on error reporting; an instrumented run
/// is a separate debugging session. The error names the variables, never
/// their values.
pub fn refuse_instrumented_run(command: &str) -> Result<()> {
    let set = telemetry_env_set(|key| std::env::var(key).ok());
    if !set.is_empty() {
        bail!(
            "{command} is a measurement and runs with telemetry off, but {} {} set; \
             unset {} and run again",
            set.join(", "),
            if set.len() == 1 { "is" } else { "are" },
            if set.len() == 1 { "it" } else { "them" },
        );
    }
    Ok(())
}

/// Write records as gzip JSON lines.
pub fn write_records(path: &Path, recs: &[Record]) -> Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let f = std::fs::File::create(path)?;
    let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
    for r in recs {
        serde_json::to_writer(&mut gz, r)?;
        gz.write_all(b"\n")?;
    }
    gz.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn measurements_refuse_telemetry_variables() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert!(telemetry_env_set(env(&[])).is_empty());
        assert!(telemetry_env_set(env(&[
            ("FRESHBENCH_SENTRY", "0"),
            ("FISSION_SENTRY", " "),
            ("SENTRY_DSN", "")
        ]))
        .is_empty());
        assert_eq!(
            telemetry_env_set(env(&[("FRESHBENCH_SENTRY", "1")])),
            ["FRESHBENCH_SENTRY"]
        );
        assert_eq!(
            telemetry_env_set(env(&[("FISSION_SENTRY", "1")])),
            ["FISSION_SENTRY"]
        );
        // a DSN alone is refused: a tool's Sentry SDK may read it without an opt-in flag
        assert_eq!(
            telemetry_env_set(env(&[("SENTRY_DSN", "https://k@o1.ingest.sentry.io/2")])),
            ["SENTRY_DSN"]
        );
        assert_eq!(
            telemetry_env_set(env(&[("SENTRY_DSN", "0")])),
            ["SENTRY_DSN"]
        );
    }

    use super::*;

    /// The tool and the processes it spawns are the first the kernel kills
    /// when memory runs out; the harness keeps its own score.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_tool_is_the_out_of_memory_victim() {
        let own = std::fs::read_to_string("/proc/self/oom_score_adj").unwrap();
        let mut c = Command::new("sh");
        c.args([
            "-c",
            "cat /proc/self/oom_score_adj; sh -c 'cat /proc/self/oom_score_adj'",
        ]);
        let (ok, out, err) = run_with_timeout(c, Duration::from_secs(10)).unwrap();
        assert!(ok, "{err}");
        assert_eq!(String::from_utf8(out).unwrap(), "1000\n1000\n");
        assert_eq!(
            std::fs::read_to_string("/proc/self/oom_score_adj").unwrap(),
            own
        );
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_the_whole_process_group() {
        let d = tempfile::tempdir().unwrap();
        let pidf = d.path().join("pid");
        let mut c = Command::new("sh");
        // a grandchild the shell does not wait for, like an adapter's JVM
        c.arg("-c")
            .arg(format!("sleep 30 & echo $! > {}; wait", pidf.display()));
        let (ok, _, err) = run_with_timeout(c, Duration::from_millis(500)).unwrap();
        assert!(!ok && err.starts_with("timeout"));
        let pid = std::fs::read_to_string(&pidf).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(!alive, "grandchild {} survived the timeout", pid.trim());
    }

    #[test]
    fn timeout_kills() {
        let mut c = Command::new("sh");
        c.args(["-c", "echo hi; sleep 5"]);
        let t = Instant::now();
        let (ok, out, err) = run_with_timeout(c, Duration::from_millis(300)).unwrap();
        assert!(!ok && err.starts_with("timeout"));
        assert_eq!(out, b"hi\n");
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[cfg(unix)]
    #[test]
    fn malformed_address_sets_never_become_answers() {
        for lines in [
            r#"{"address":"0x10","code":"first"}
{"address":"0x10","code":"last"}"#,
            r#"{"address":"0x10","code":null,"timed_out":true}
{"address":"0x20","code":"foreign"}"#,
        ] {
            let tool = Tool::Script {
                name: "fake".into(),
                command: vec!["sh".into(), "-c".into(),
                    format!("while [ $# -gt 0 ]; do if [ \"$1\" = --out ]; then printf '%s\\n' '{lines}' > \"$2\"; fi; shift 2; done"),
                    "adapter".into()],
            };
            let mut stats = CallStats::default();
            let error = call(
                &tool,
                Path::new("unused"),
                &[0x10],
                0,
                Duration::from_secs(5),
                &mut stats,
            )
            .unwrap_err();
            assert!(format!("{error:#}").contains(NOT_JSON));
            assert_eq!(stats.timeouts, 0);
        }
    }

    #[cfg(unix)]
    #[test]
    fn output_limits_stop_processes_and_bound_reads() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("answers");
        let mut c = Command::new("sh");
        c.args(["-c", "printf 123456789 > \"$1\"; sleep 10", "adapter"])
            .arg(&p);
        let (ok, out, err, usage, timed_out) =
            run_captured(c, Duration::from_secs(5), Some(&p), 8).unwrap();
        assert!(!ok && !timed_out && out.is_empty());
        assert!(err.contains(NOT_JSON));
        assert!(usage.wall_s < 5.0);
        assert!(read_output(&p, 8).is_err());
        assert_eq!(read_output(&p, 9).unwrap(), b"123456789");
        let mut c = Command::new("sh");
        c.args(["-c", "printf 123456789"]);
        let (ok, _, err, _, timed_out) = run_captured(c, Duration::from_secs(5), None, 8).unwrap();
        assert!(!ok && !timed_out && err.contains(NOT_JSON));
    }

    #[test]
    fn script_contract_and_per_function_retry() {
        // a fake adapter: fails when given more than one address, else echoes a function
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("run");
        std::fs::write(
            &script,
            r#"#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in --addresses) A="$2"; shift 2;; --out) O="$2"; shift 2;; *) shift 2;; esac; done
n=$(wc -l < "$A")
[ "$n" -gt 1 ] && exit 3
a=$(cat "$A")
if [ "$a" = "0x20" ]; then echo "{\"address\":\"$a\",\"code\":null,\"error\":\"boom\"}" > "$O";
else echo "{\"address\":\"$a\",\"code\":\"int f(void){return 1;}\",\"error\":null}" > "$O"; fi
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // any ELF-or-not file: elf_base needs a parsable object, so use this test binary itself
        let me = std::env::current_exe().unwrap();
        let tool = Tool::Script {
            name: "fake".into(),
            command: vec![script.to_string_lossy().into_owned()],
        };
        let funcs: BTreeMap<u64, String> =
            [(0x10, "a".to_string()), (0x20, "b".to_string())].into();
        let recs = decompile_binary(
            &tool,
            &me,
            "me",
            &funcs,
            Duration::from_secs(10),
            Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].code.as_deref(), Some("int f(void){return 1;}"));
        assert_eq!(recs[1].code, None);
        assert_eq!(recs[1].error.as_deref(), Some("boom"));
    }

    /// A tool whose every call outlives the limit, however few functions it
    /// is given (a whole-binary CFG per call): bisection stops at the binary's
    /// budget instead of making two calls per function.
    #[cfg(unix)]
    #[test]
    fn bisection_stops_at_the_binary_budget() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("run");
        std::fs::write(&script, "#!/bin/sh\nsleep 5\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let me = std::env::current_exe().unwrap();
        let tool = Tool::Script {
            name: "slow".into(),
            command: vec![script.to_string_lossy().into_owned()],
        };
        let funcs: BTreeMap<u64, String> =
            (0..16u64).map(|i| (0x10 + i, format!("f{i}"))).collect();
        let t = std::time::Instant::now();
        let (recs, stats) = decompile_binary_stats(
            &tool,
            &me,
            "me",
            &funcs,
            Duration::from_millis(400),
            Duration::from_millis(400),
        )
        .unwrap();
        // without the budget: 31 calls of 0.4 s each
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        assert!(stats.calls <= 3, "{} calls", stats.calls);
        assert_eq!(recs.len(), 16);
        assert!(recs
            .iter()
            .all(|r| r.code.is_none() && failure_kind(r.error.as_deref().unwrap()) == "timeout"));
    }

    /// A job deadline that ends before the binary's own budget stops the
    /// binary there, and every function is recorded as a timeout, so a slow
    /// tool is charged for the rest of the build instead of the CI job's hard
    /// limit cancelling it with no records at all. Once the deadline has
    /// passed, a binary is not started.
    #[cfg(unix)]
    #[test]
    fn the_job_deadline_stops_a_binary_and_records_timeouts() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("run");
        std::fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let me = std::env::current_exe().unwrap();
        let tool = Tool::Script {
            name: "slow".into(),
            command: vec![script.to_string_lossy().into_owned()],
        };
        let funcs: BTreeMap<u64, String> = (0..8u64).map(|i| (0x10 + i, format!("f{i}"))).collect();
        let job = Some((
            std::time::Instant::now() + Duration::from_millis(600),
            Duration::from_millis(600),
        ));
        let t = std::time::Instant::now();
        // binary budget 2 x 60 s; the job ends in 0.6 s
        let (recs, _) = decompile_binary_until(
            &tool,
            &me,
            "me",
            &funcs,
            Duration::from_secs(60),
            Duration::from_secs(60),
            job,
        )
        .unwrap();
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        assert_eq!(recs.len(), 8);
        assert!(recs.iter().all(|r| r.code.is_none()
            && failure_kind(r.error.as_deref().unwrap()) == "timeout"
            && r.error.as_deref().unwrap().contains("job's time budget")));
        // the deadline has passed: no call at all
        let (recs, stats) = decompile_binary_until(
            &tool,
            &me,
            "me",
            &funcs,
            Duration::from_secs(60),
            Duration::from_secs(60),
            job,
        )
        .unwrap();
        assert_eq!(stats.calls, 0);
        assert!(recs
            .iter()
            .all(|r| failure_kind(r.error.as_deref().unwrap()) == "timeout"));
    }

    /// A call the job's deadline cut short, that ran into it, is the job's
    /// failure; the same call timing out under the tool's own limit is the
    /// tool's.
    #[cfg(unix)]
    #[test]
    fn a_call_stopped_by_the_deadline_is_told_from_one_stopped_by_the_tools_limit() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("run");
        std::fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let me = std::env::current_exe().unwrap();
        let tool = Tool::Script {
            name: "slow".into(),
            command: vec![script.to_string_lossy().into_owned()],
        };
        let funcs: BTreeMap<u64, String> = [(0x10, "f".to_string())].into();
        let one = |function_s: u64, job_ms: u64| {
            let job = Some((
                std::time::Instant::now() + Duration::from_millis(job_ms),
                Duration::from_millis(job_ms),
            ));
            let (recs, _) = decompile_binary_until(
                &tool,
                &me,
                "me",
                &funcs,
                Duration::from_secs(60),
                Duration::from_secs(function_s),
                job,
            )
            .unwrap();
            recs[0].error.clone().unwrap()
        };
        // the deadline (0.6 s) comes long before the tool's limit (60 s)
        let cut = one(60, 600);
        assert!(cut.contains("the job's time budget is spent"), "{cut}");
        // the tool's limit (1 s) comes long before the deadline (600 s)
        let own = one(1, 600_000);
        assert!(own.contains("timeout after"), "{own}");
        assert!(!own.contains("job's time budget"), "{own}");
        assert_eq!(failure_kind(&own), "timeout");
    }

    /// The words that make a call "killed at the memory cap" are the signal's
    /// own, nothing a message can merely contain, and the harness's own
    /// failures outrank them.
    #[test]
    fn only_a_sigkill_is_an_oom_kill() {
        for yes in [
            "adapter failed: revng project init failed: exit status -9",
            "adapter failed: exit status -9\n",
            "adapter failed: signal: 9 (SIGKILL)",
        ] {
            assert!(is_oom_kill(yes), "{yes}");
            assert_eq!(failure_kind(yes), "oom", "{yes}");
        }
        for no in [
            "adapter failed: Killed",
            "tool_error: function Killed_Bill has no body",
            "adapter failed: the process was Killed by the user",
            "adapter failed: exit status -90",
            "adapter failed: exit status -1",
            "adapter failed: signal: 11 (SIGSEGV)",
            "adapter failed: timeout after 300s",
        ] {
            assert!(!is_oom_kill(no), "{no}");
            assert_ne!(failure_kind(no), "oom", "{no}");
        }
        // unreadable output outranks a kill in the same text, and a timeout outranks both
        assert_eq!(
            failure_kind("adapter wrote no output: exit status -9"),
            "adapter"
        );
        assert_eq!(
            failure_kind("output is not JSON, signal: 9 (SIGKILL)"),
            "adapter"
        );
        assert_eq!(failure_kind("timeout after 5s exit status -9"), "timeout");
    }

    /// A real adapter process prints function lines and track lines in one
    /// file: the harness reads both from the one call, a track line it cannot
    /// read costs that track only, and a tool that prints a plain list exports
    /// nothing.
    #[cfg(unix)]
    #[test]
    fn list_mode_carries_the_export_beside_the_functions() {
        let d = tempfile::tempdir().unwrap();
        let me = std::env::current_exe().unwrap();
        let run = |lines: &str| {
            let script = d.path().join("run");
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = --out ] && out=$2; shift; done\ncat > \"$out\" <<'EOF'\n{lines}EOF\n"
                ),
            )
            .unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            let tool = Tool::Script {
                name: "t".into(),
                command: vec![script.to_string_lossy().into_owned()],
            };
            list_functions_export(&tool, &me, Duration::from_secs(20))
        };
        let Listing { found, export, .. } = run(concat!(
            "{\"start\":\"0x10\",\"end\":\"0x20\",\"kind\":\"function\"}\n",
            "{\"track\":\"xrefs\",\"refs\":[{\"from\":\"0x11\",\"to\":\"0x90\",\"kind\":\"data\"}]}\n",
            "{\"track\":\"callgraph\",\"edges\":[{\"site\":\"0x12\"}]}\n",
        ))
        .unwrap();
        assert_eq!(found, vec![(0x10, Some(0x20))]);
        assert_eq!(export.xrefs.unwrap().refs.len(), 1);
        assert!(export.callgraph.is_none() && export.errors.contains_key("callgraph"));
        assert_eq!(export.functions.len(), 1);
        // the list-only readers see the same functions
        let Listing { found, export, .. } = run("{\"start\":\"0x10\",\"end\":null}\n").unwrap();
        assert_eq!(found, vec![(0x10, None)]);
        assert!(export.is_empty());
    }

    /// Fission's list is its own CLI output, not an adapter's: it exports
    /// nothing and has no raw listing to store.
    #[cfg(unix)]
    #[test]
    fn fissions_list_exports_nothing() {
        let d = tempfile::tempdir().unwrap();
        let cli = d.path().join("fission_cli");
        std::fs::write(
            &cli,
            "#!/bin/sh\necho '[{\"address\":\"0x10\",\"size\":16},{\"address\":\"0x40\",\"size\":0,\"is_import\":true}]'\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tool = Tool::Fission {
            cli,
            resource_root: None,
            function_timeout_ms: 0,
            rayon_threads: None,
            env: Vec::new(),
            env_remove: Vec::new(),
        };
        let me = std::env::current_exe().unwrap();
        let l = list_functions_export(&tool, &me, Duration::from_secs(20)).unwrap();
        assert_eq!(l.found, vec![(0x10, Some(0x20))]);
        assert!(l.export.is_empty() && l.raw.is_none());
    }

    /// Fission's per-run environment and optional structured provenance are
    /// forwarded/parsed without disturbing the normal record contract.
    #[cfg(unix)]
    #[test]
    fn fission_env_and_knowledge_provenance_are_forwarded() {
        let d = tempfile::tempdir().unwrap();
        let cli = d.path().join("fission_cli");
        std::fs::write(
            &cli,
            r#"#!/bin/sh
[ "$KB_TEST_ENV" = "set" ] || exit 81
while [ $# -gt 0 ]; do
  case "$1" in --addresses-file) A="$2"; shift 2;; *) shift;; esac
done
a=$(head -1 "$A")
cat <<EOF
[{"address":"$a","code":"int restored(void){return 0;}","name":"restored",
  "knowledge_provenance":[{"kind":"function_name","status":"applied","source":"fkb",
    "name":"restored","target_address":16,"location":"function_name",
    "provenance":{"generation_id":"g","generation_manifest_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "entity_id":"e","record_id":"r","claims":[{"dataset_id":"d","record_id":"r",
      "claim_sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
      "record_sha256":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
      "attestation_refs":["a"],"shard_manifest_sha256":"dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"}],
      "evidence_refs":["e"],"attestation_refs":["a"],"target_context":[{}],
      "trust":{"verification":"tested","consumer_policy":"strong_hint"}}}]}]
EOF
"#,
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let binary = d.path().join("bin");
        std::fs::write(&binary, crate::evidence::test_elf(0x10, &[0xc3])).unwrap();
        let tool = Tool::Fission {
            cli,
            resource_root: None,
            function_timeout_ms: 1000,
            rayon_threads: None,
            env: vec![("KB_TEST_ENV".into(), "set".into())],
            env_remove: Vec::new(),
        };
        let funcs: BTreeMap<u64, String> = [(0x10, "restored".to_string())].into();
        let recs = decompile_binary(
            &tool,
            &binary,
            "bin",
            &funcs,
            Duration::from_secs(10),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].name.as_deref(), Some("restored"));
        let records = recs[0]
            .knowledge_provenance
            .as_ref()
            .expect("provenance parsed");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].source, "fkb");
        assert_eq!(records[0].status, "applied");
        assert!(records[0].trace_complete());
    }

    /// A function list the harness cannot read (a malformed line, a bad
    /// address) is unreadable output, never the tool's result.
    #[cfg(unix)]
    #[test]
    fn a_malformed_function_list_is_unreadable_output() {
        let d = tempfile::tempdir().unwrap();
        let me = std::env::current_exe().unwrap();
        let tool_with = |lines: &str| {
            let script = d.path().join("run");
            // the adapter's list mode: write the lines to the --out file
            std::fs::write(
                &script,
                format!(
                    "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = --out ] && out=$2; shift; done\ncat > \"$out\" <<'EOF'\n{lines}EOF\n"
                ),
            )
            .unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            Tool::Script {
                name: "t".into(),
                command: vec![script.to_string_lossy().into_owned()],
            }
        };
        let list =
            |lines: &str| list_functions_measured(&tool_with(lines), &me, Duration::from_secs(20));
        let good = list("{\"start\":\"0x10\",\"end\":\"0x20\"}\n").unwrap().0;
        assert_eq!(good, vec![(0x10, Some(0x20))]);
        for bad in [
            "{not json\n",
            "{\"start\":\"zz\"}\n",
            "{\"start\":\"0x10\",\"end\":\"qq\"}\n",
        ] {
            let e = format!("{:#}", list(bad).unwrap_err());
            assert_eq!(failure_kind(&e), "adapter", "{bad}: {e}");
            assert!(!crate::reuse::listing_reusable(Some(&e), 1), "{bad}: {e}");
        }
    }

    /// The boundary track's deadline rewrite lives in `list_functions_within`
    /// (the `boundaries` command calls it): a listing the deadline cut short is
    /// the job's failure; one stopped by the tool's own limit is the tool's.
    #[cfg(unix)]
    #[test]
    fn a_listing_stopped_by_the_deadline_is_told_from_one_stopped_by_the_tools_limit() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("run");
        std::fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let me = std::env::current_exe().unwrap();
        let tool = Tool::Script {
            name: "slow".into(),
            command: vec![script.to_string_lossy().into_owned()],
        };
        let job = |ms: u64| {
            Some((
                std::time::Instant::now() + Duration::from_millis(ms),
                Duration::from_millis(ms),
            ))
        };
        // the deadline (0.6 s) comes long before the tool's limit (60 s)
        let cut = list_functions_within(&tool, &me, Duration::from_secs(60), job(600)).unwrap_err();
        let cut = format!("{cut:#}");
        assert!(cut.contains("the job's time budget is spent"), "{cut}");
        // the tool's limit (1 s) comes before the deadline (10 min)
        let own =
            list_functions_within(&tool, &me, Duration::from_secs(1), job(600_000)).unwrap_err();
        let own = format!("{own:#}");
        assert_eq!(failure_kind(&own), "timeout", "{own}");
        assert!(!own.contains("job's time budget"), "{own}");
        // without a deadline nothing is rewritten
        let none = list_functions_within(&tool, &me, Duration::from_secs(1), None).unwrap_err();
        assert!(!format!("{none:#}").contains("job's time budget"));
    }

    /// A failed call's text carries how the process ended: a real child killed
    /// with SIGKILL says `signal: 9 (SIGKILL)` (nothing else marked a kill at
    /// the memory cap), a wrapper reporting its child's death says
    /// `exit status: 137`, and an ordinary failure says neither.
    #[cfg(unix)]
    #[test]
    fn a_failed_calls_text_says_how_the_process_ended() {
        let run = |script: &str| {
            let mut c = Command::new("sh");
            c.args(["-c", script]);
            let (ok, _, err) = run_with_timeout(c, Duration::from_secs(10)).unwrap();
            assert!(!ok);
            format!("adapter failed: {err}")
        };
        let killed = run("kill -9 $$");
        assert!(killed.contains("signal: 9 (SIGKILL)"), "{killed}");
        assert!(is_oom_kill(&killed));
        assert_eq!(failure_kind(&killed), "oom");
        let wrapped = run("echo child died >&2; exit 137");
        assert!(wrapped.contains("exit status: 137"), "{wrapped}");
        assert!(is_oom_kill(&wrapped));
        for (script, why) in [
            ("exit 1", "exit status: 1"),
            ("exit 13", "exit status: 13"),
            ("kill -11 $$", "signal: 11"),
        ] {
            let t = run(script);
            assert!(t.contains(why), "{t}");
            assert!(!is_oom_kill(&t), "{t}");
            assert_eq!(failure_kind(&t), "crash", "{t}");
        }
        // a status that merely starts with 137 is not it
        assert!(!is_oom_kill("adapter failed: exit status: 1370"));
    }

    /// The adapters that run the tool as a child and catch its death themselves
    /// (the kuna family: kuna and unlace, borer and zword) write a per-function error
    /// under exit status 0. A child killed with SIGKILL, which at the memory
    /// cap is the kernel's kill, must read as one (`oom`), as a call FreshBench
    /// ran itself does; an ordinary failure must not. Real adapters, a real
    /// child that kills itself.
    #[cfg(unix)]
    #[test]
    fn an_adapter_that_catches_its_childs_death_says_how_it_ended() {
        if Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let elf = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/dwarf/gcc16_lto_aarch64.elf");
        let funcs: BTreeMap<u64, String> = [(0x10000u64, "f".to_string())].into();
        use std::os::unix::fs::PermissionsExt;
        let exec = |p: &Path, text: &str| {
            std::fs::write(p, text).unwrap();
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        for (adapter, var) in [
            ("kuna", "KUNA_BIN"),
            ("unlace", "UNLACE_BIN"),
            ("borer", "BORER_BIN"),
            ("zword", "ZWORD_BIN"),
        ] {
            let d = tempfile::tempdir().unwrap();
            let run_with = |child: &str| -> Vec<Record> {
                let fake = d.path().join("fake");
                exec(&fake, &format!("#!/bin/sh\n{child}\n"));
                let wrapper = d.path().join("run");
                exec(
                    &wrapper,
                    &format!(
                        "#!/bin/sh\n{var}={} exec python3 {} \"$@\"\n",
                        fake.display(),
                        repo.join("adapters").join(adapter).join("run").display()
                    ),
                );
                let tool = Tool::Script {
                    name: adapter.into(),
                    command: vec![wrapper.to_string_lossy().into_owned()],
                };
                decompile_binary_until(
                    &tool,
                    &elf,
                    "elf",
                    &funcs,
                    Duration::from_secs(60),
                    Duration::from_secs(60),
                    None,
                )
                .unwrap()
                .0
            };
            let killed = run_with("kill -9 $$");
            assert!(!killed.is_empty());
            for r in &killed {
                let e = r.error.as_deref().unwrap_or_default();
                assert!(is_oom_kill(e), "{adapter}: {e}");
                assert_eq!(failure_kind(e), "oom", "{adapter}: {e}");
            }
            // alone, the kill is the tool's result; beside others it is not
            assert!(crate::reuse::reusable(&killed, 1), "{adapter}");
            assert!(!crate::reuse::reusable(&killed, 4), "{adapter}");
            // an ordinary failure of the child is not a kill
            for r in &run_with("exit 3") {
                let e = r.error.as_deref().unwrap_or_default();
                assert!(!is_oom_kill(e), "{adapter}: {e}");
                assert!(e.contains("[exit status: 3]"), "{adapter}: {e}");
            }
        }
    }

    #[test]
    fn job_deadlines() {
        assert!(job_deadline(None).is_none());
        // a deadline in the past leaves nothing
        let (_, left) = job_deadline(Some(1)).unwrap();
        assert_eq!(left, Duration::ZERO);
        let e = within_job(Duration::from_secs(9), job_deadline(Some(1))).unwrap_err();
        assert_eq!(failure_kind(&e), "timeout");
        let soon = Some((
            std::time::Instant::now() + Duration::from_secs(5),
            Duration::from_secs(5),
        ));
        assert!(within_job(Duration::from_secs(60), soon).unwrap() <= Duration::from_secs(5));
        assert_eq!(
            within_job(Duration::from_secs(2), soon).unwrap(),
            Duration::from_secs(2)
        );
        assert_eq!(
            within_job(Duration::from_secs(60), None).unwrap(),
            Duration::from_secs(60)
        );
    }

    /// One function crashes the tool whenever it is in the batch: bisection
    /// names it and every other function keeps its output.
    #[cfg(unix)]
    #[test]
    fn a_crashing_function_is_bisected_out() {
        let d = tempfile::tempdir().unwrap();
        let script = d.path().join("run");
        std::fs::write(
            &script,
            r#"#!/bin/sh
while [ $# -gt 0 ]; do case "$1" in --addresses) A="$2"; shift 2;; --out) O="$2"; shift 2;; *) shift 2;; esac; done
grep -qx 0x50 "$A" && { echo "Segmentation fault" >&2; exit 139; }
: > "$O"; while read a; do echo "{\"address\":\"$a\",\"code\":\"int f(void){return 1;}\",\"error\":null}" >> "$O"; done < "$A"
"#,
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let tool = Tool::Script {
            name: "fake".into(),
            command: vec![script.to_string_lossy().into_owned()],
        };
        let funcs: BTreeMap<u64, String> =
            (1..=16u64).map(|i| (i * 0x10, format!("f{i}"))).collect();
        let (recs, stats) = decompile_binary_stats(
            &tool,
            &std::env::current_exe().unwrap(),
            "me",
            &funcs,
            Duration::from_secs(20),
            Duration::from_secs(5),
        )
        .unwrap();
        let failed: Vec<_> = recs.iter().filter(|r| r.code.is_none()).collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].address, 0x50);
        assert_eq!(failure_kind(failed[0].error.as_deref().unwrap()), "crash");
        assert_eq!(recs.iter().filter(|r| r.code.is_some()).count(), 15);
        // 16 functions, one culprit: one failing call per level, not 16 retries
        assert_eq!(stats.failed_calls, 5);
        assert!(stats.calls <= 9, "{stats:?}");
    }

    /// Which first results beside other binaries are run again alone: one
    /// that ran into FreshBench's own time limit (counted by the harness),
    /// a kill at the cap, a crash once the cap killed something; never the
    /// job's deadline, never at J=1, and never a tool's own timeout text.
    #[test]
    fn solo_rerun_triggers() {
        let rec = |error: Option<&str>| Record {
            binary: "b".into(),
            function: "f".into(),
            address: 0x10,
            code: error.is_none().then(|| "int f(void){}".to_string()),
            error: error.map(str::to_string),
            evidence: None,
            name: None,
            knowledge_provenance: None,
        };
        let none = CallStats::default();
        let harness = CallStats {
            timeouts: 1,
            ..CallStats::default()
        };
        let ok = rec(None);
        // FreshBench's own timeout: the stats say so, whatever the records read
        let timed = [ok.clone(), rec(Some("adapter failed: timeout after 300s"))];
        assert!(needs_solo_rerun(&timed, &harness, 2, 0));
        assert!(needs_solo_rerun(std::slice::from_ref(&ok), &harness, 4, 0));
        assert!(!needs_solo_rerun(&timed, &harness, 1, 0), "J=1");
        // the same text without the harness's count is not one
        assert!(!needs_solo_rerun(&timed, &none, 2, 0));
        // tools' own per-function timeouts, as each prints it (ghidra-rs,
        // Fission's --timeout-ms, Ghidra's decompiler): the tool's answer
        for own in [
            "timeout after 300 s",
            "preview_timeout: Rust-Sleigh render timed out after 300000ms",
            "Decompiler process died or timed out",
        ] {
            assert!(!needs_solo_rerun(&[rec(Some(own))], &none, 3, 5), "{own}");
        }
        let kill = rec(Some("adapter failed: x\n[signal: 9 (SIGKILL)]"));
        let reported = rec(Some(
            "adapter failed: revng project init failed: exit status -9",
        ));
        for k in [&kill, &reported] {
            assert!(
                needs_solo_rerun(std::slice::from_ref(k), &none, 2, 0),
                "{:?}",
                k.error
            );
            assert!(
                !needs_solo_rerun(std::slice::from_ref(k), &none, 1, 3),
                "J=1"
            );
        }
        let crash = rec(Some("adapter failed: x\n[exit status: 1]"));
        assert!(!needs_solo_rerun(std::slice::from_ref(&crash), &none, 3, 0));
        assert!(needs_solo_rerun(std::slice::from_ref(&crash), &none, 3, 1));
        assert!(!needs_solo_rerun(&[crash], &none, 1, 1));
        let deadline = rec(Some("timeout after 17400s: the job's time budget is spent"));
        for r in [ok, deadline, rec(Some("no function at address"))] {
            assert!(
                !needs_solo_rerun(std::slice::from_ref(&r), &none, 3, 5),
                "{:?}",
                r.error
            );
        }
    }

    /// The harness counts its own time limits: a call it stopped at its
    /// limit, and a binary whose budget ran out. A tool that reports a
    /// timeout of its own in its output (exit 0) is not counted.
    #[cfg(unix)]
    #[test]
    fn the_harness_counts_its_own_timeouts_and_no_tool_text() {
        let d = tempfile::tempdir().unwrap();
        let me = std::env::current_exe().unwrap();
        let tool = |name: &str, body: &str| {
            let script = d.path().join(name);
            std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            Tool::Script {
                name: name.into(),
                command: vec![script.to_string_lossy().into_owned()],
            }
        };
        let funcs: BTreeMap<u64, String> = [(0x10, "a".to_string())].into();
        let run = |t: &Tool| {
            decompile_binary_until(
                t,
                &me,
                "me",
                &funcs,
                Duration::from_secs(10),
                Duration::from_secs(5),
                None,
            )
            .unwrap()
        };
        let (recs, stats) = run(&tool("slow", "sleep 60"));
        assert!(stats.timeouts >= 1, "{stats:?}");
        assert_eq!(failure_kind(recs[0].error.as_deref().unwrap()), "timeout");
        let own = r#"while [ $# -gt 0 ]; do [ "$1" = --out ] && out=$2; shift; done
echo '{"address":"0x10","code":null,"error":"timeout after 300 s"}' > "$out""#;
        let (recs, stats) = run(&tool("own", own));
        assert_eq!(stats.timeouts, 0, "{stats:?}");
        assert_eq!(recs[0].error.as_deref(), Some("timeout after 300 s"));
    }

    /// A solo rerun the deadline cut anywhere is the deadline's on every
    /// function, the ones it finished included; a complete one is unchanged.
    #[test]
    fn a_cut_solo_rerun_is_the_deadline_s_on_every_function() {
        let rec = |a: u64, code: Option<&str>, error: Option<&str>| Record {
            binary: "b".into(),
            function: format!("f{a}"),
            address: a,
            code: code.map(str::to_string),
            error: error.map(str::to_string),
            evidence: None,
            name: None,
            knowledge_provenance: None,
        };
        let done = rec(0x10, Some("int f(void){}"), None);
        let own = rec(0x20, None, Some("adapter failed: timeout after 300s"));
        let cut = rec(
            0x30,
            None,
            Some("timeout after 17400s: the job's time budget is spent"),
        );
        let whole = vec![done.clone(), own.clone()];
        assert_eq!(
            solo_verdict(whole.clone(), Duration::from_secs(17400)),
            (whole, false)
        );
        let (out, was_cut) = solo_verdict(vec![done, own, cut], Duration::from_secs(17400));
        assert!(was_cut);
        assert_eq!(
            out.iter().map(|r| r.address).collect::<Vec<_>>(),
            [0x10, 0x20, 0x30]
        );
        for r in &out {
            let e = r.error.as_deref().unwrap();
            assert!(
                r.code.is_none() && crate::dataset::is_job_deadline(e),
                "{e}"
            );
            assert_eq!(failure_kind(e), "timeout");
        }
    }

    #[test]
    fn oom_kill_count_of_memory_events() {
        let events = "low 0\nhigh 0\nmax 12\noom 3\noom_kill 2\noom_group_kill 0\n";
        assert_eq!(oom_kills_of(events), Some(2));
        assert_eq!(oom_kills_of("oom_group_kill 4\n"), None);
        assert_eq!(oom_kills_of(""), None);
    }
}
