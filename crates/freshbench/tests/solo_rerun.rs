//! A binary that times out or is killed at the memory cap while other
//! binaries run beside it (J>1) is decompiled again alone, under the same
//! limits, before the tool is charged (owner decision of 2026-12-03). Through
//! the real binary: `freshbench decompile --jobs N` with a fake adapter whose
//! behaviour depends on how often it was called, then `reuse-mark-kills`.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;

use freshbench::adapters::{failure_kind, Record};
use freshbench::dataset::is_job_deadline;

const ADAPTER: &str = r#"#!/bin/sh
# run MODE DIR --binary B --addresses A --elf-base E --out O
mode=$1; dir=$2; shift 2
list=0
while [ $# -gt 0 ]; do case "$1" in --list-functions) list=1; shift; continue;; --binary) B="$2";; --addresses) A="$2";; --out) O="$2";; esac; shift 2; done
name=$(basename "$B")
echo "$name" >> "$dir/calls"
n=$(grep -cx "$name" "$dir/calls")
# list mode (boundary track): this tool finds no function
if [ "$list" = 1 ]; then : > "$O"; exit 0; fi
out() { while read -r a; do echo "{\"address\":\"$a\",\"code\":\"int f(void){return 1;}\",\"error\":null}"; done < "$A" > "$O"; }
if [ "$name" = b ]; then
  [ "$mode" = no-time ] && sleep 40
  out; exit 0
fi
case "$mode" in
  kill-once) [ "$n" -eq 1 ] && kill -9 $$ ;;
  kill-always|no-time) kill -9 $$ ;;
  kill-then-hang) [ "$n" -eq 1 ] && kill -9 $$; sleep 60 ;;
  slow-once) [ "$n" -eq 1 ] && sleep 60 ;;
  crash-always) exit 3 ;;
  own-timeout)
    # a tool's own per-function timeout, as ghidra-rs and Fission word theirs
    while read -r a; do echo "{\"address\":\"$a\",\"code\":null,\"error\":\"$OWN\"}"; done < "$A" > "$O"
    exit 0 ;;
  marked-once)
    # the first time, the function stops at the limit the adapter set, and
    # the adapter says so in `timed_out` (as the Ghidra and ghidra-rs adapters do)
    if [ "$n" -eq 1 ]; then
      while read -r a; do echo "{\"address\":\"$a\",\"code\":null,\"error\":\"$OWN\",\"timed_out\":true}"; done < "$A" > "$O"
      exit 0
    fi ;;
esac
out
"#;

struct Job {
    _dir: tempfile::TempDir,
    root: PathBuf,
    calls: PathBuf,
}

/// A prepared corpus of one build with two binaries, `a` and `b`, of one
/// selected function each.
fn corpus() -> Job {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("root");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/radare2/mini-x86_64.stripped");
    let stripped = root.join("stripped/gcc-O0/p");
    let unstripped = root.join("binaries/gcc-O0/p");
    std::fs::create_dir_all(&stripped).unwrap();
    std::fs::create_dir_all(&unstripped).unwrap();
    let sha = freshbench::manifest::sha256_file(&fixture).unwrap();
    let f = |name: &str| {
        serde_json::json!({"sha256": sha, "stripped_sha256": "", "strip_tool": "",
            "functions": [{"name": format!("f_{name}"), "source": "s.c", "address": 0x1000,
                "high_pc": null, "selection_key": "", "tu_sha256": "", "source_path": ""}]})
    };
    let mut binaries = serde_json::Map::new();
    for name in ["a", "b"] {
        std::fs::copy(&fixture, stripped.join(name)).unwrap();
        std::fs::copy(&fixture, unstripped.join(name)).unwrap();
        binaries.insert(name.into(), f(name));
    }
    let truth = root.join("truth/gcc-O0/p");
    std::fs::create_dir_all(&truth).unwrap();
    std::fs::write(
        truth.join("targets.json"),
        serde_json::json!({"project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O0",
            "flags": "", "compiler_version": "", "binaries": binaries})
        .to_string(),
    )
    .unwrap();
    let script = d.path().join("run");
    std::fs::write(&script, ADAPTER).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        d.path().join("ctx.json"),
        r#"{"tool":"fake","tool_version":"v","adapter_sha256":"x","env_sha256":"y"}"#,
    )
    .unwrap();
    let calls = d.path().join("calls");
    Job {
        _dir: d,
        root,
        calls,
    }
}

struct Out {
    /// binary -> its records
    records: BTreeMap<String, Vec<Record>>,
    /// binary -> its timing line
    timing: BTreeMap<String, serde_json::Value>,
    /// binary -> whether its output is offered for reuse
    reusable: BTreeMap<String, bool>,
    /// tool calls per binary
    calls: BTreeMap<String, usize>,
}

fn decompile(job: &Job, mode: &str, jobs: &str, extra: &[&str]) -> Out {
    decompile_with(job, mode, jobs, extra, "")
}

/// `own`: the text of the adapter's own per-function timeout (`own-timeout`)
fn decompile_with(job: &Job, mode: &str, jobs: &str, extra: &[&str], own: &str) -> Out {
    let dir = job.root.parent().unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .arg("decompile")
        .arg(&job.root)
        .args(["--tool", "fake", "--jobs", jobs])
        .arg("--reuse-context")
        .arg(dir.join("ctx.json"))
        .args(extra)
        .arg("--adapter")
        .arg(dir.join("run"))
        .arg(mode)
        .arg(dir)
        .env_remove("FRESHBENCH_SENTRY")
        .env_remove("FISSION_SENTRY")
        .env_remove("SENTRY_DSN")
        .env("OWN", own)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    read(job)
}

fn read(job: &Job) -> Out {
    let unit = job.root.join("results/fake/gcc-O0/p");
    let gz = std::fs::File::open(unit.join("records.jsonl.gz")).unwrap();
    let mut records: BTreeMap<String, Vec<Record>> = BTreeMap::new();
    for l in std::io::BufReader::new(flate2::read::GzDecoder::new(gz)).lines() {
        let r: Record = serde_json::from_str(&l.unwrap()).unwrap();
        records.entry(r.binary.clone()).or_default().push(r);
    }
    let lines = |f: &str| -> Vec<serde_json::Value> {
        std::fs::read_to_string(unit.join(f))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let timing = lines("timing.jsonl")
        .into_iter()
        .map(|t| (t["binary"].as_str().unwrap().to_string(), t))
        .collect();
    let reusable = lines("reuse.jsonl")
        .into_iter()
        .map(|e| {
            (
                e["parts"]["binary"].as_str().unwrap().to_string(),
                e["reusable"].as_bool().unwrap(),
            )
        })
        .collect();
    let mut calls = BTreeMap::new();
    for l in std::fs::read_to_string(&job.calls)
        .unwrap_or_default()
        .lines()
    {
        *calls.entry(l.to_string()).or_insert(0) += 1;
    }
    Out {
        records,
        timing,
        reusable,
        calls,
    }
}

fn error(o: &Out, bin: &str) -> String {
    o.records[bin][0].error.clone().unwrap_or_default()
}

#[test]
fn killed_beside_others_then_decompiled_alone_is_the_solo_result() {
    let job = corpus();
    let o = decompile(&job, "kill-once", "2", &[]);
    // scored like any output: the code the solo run printed
    assert_eq!(
        o.records["a"][0].code.as_deref(),
        Some("int f(void){return 1;}"),
        "{}",
        error(&o, "a")
    );
    assert_eq!(o.calls["a"], 2);
    // both outcomes on record: the solo run's cost, measured alone, and the first run
    let t = &o.timing["a"];
    assert_eq!(t["jobs"], 1);
    assert_eq!(t["solo_rerun"]["first_jobs"], 2);
    assert_eq!(t["solo_rerun"]["first"], serde_json::json!({"oom": 1}));
    assert_eq!(t["solo_rerun"]["outcome"], "ran");
    assert!(
        o.reusable["a"],
        "a solo result is a normal result for reuse"
    );
    // the other binary is untouched
    assert_eq!(o.calls["b"], 1);
    assert_eq!(o.timing["b"]["jobs"], 2);
    assert!(o.timing["b"].get("solo_rerun").is_none());
}

#[test]
fn a_timeout_beside_others_is_rerun_alone_under_the_same_limits() {
    let job = corpus();
    let limits = ["--binary-timeout-s", "12", "--function-timeout-s", "12"];
    let o = decompile(&job, "slow-once", "2", &limits);
    assert!(o.records["a"][0].code.is_some(), "{}", error(&o, "a"));
    let t = &o.timing["a"];
    assert_eq!(t["solo_rerun"]["first"], serde_json::json!({"timeout": 1}));
    assert_eq!(t["solo_rerun"]["outcome"], "ran");
}

#[test]
fn killed_beside_others_and_again_alone_is_the_tool_s_failure() {
    let job = corpus();
    let o = decompile(&job, "kill-always", "2", &[]);
    let e = error(&o, "a");
    assert_eq!(failure_kind(&e), "oom", "{e}");
    assert!(!is_job_deadline(&e), "{e}");
    assert_eq!(o.calls["a"], 2);
    assert_eq!(o.timing["a"]["jobs"], 1);
    assert_eq!(o.timing["a"]["solo_rerun"]["outcome"], "ran");
    // the solo kill is the tool's own, as at J=1 (D1): reused
    assert!(o.reusable["a"]);
    // and the job's fallback for hidden kills does not take that back
    let dir = job.root.join("results");
    let m = Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args([
            "reuse-mark-kills",
            dir.to_str().unwrap(),
            "--jobs",
            "2",
            "--kills",
            "2",
        ])
        .output()
        .unwrap();
    assert!(m.status.success(), "{}", String::from_utf8_lossy(&m.stderr));
    assert!(read(&job).reusable["a"]);
}

#[test]
fn no_time_left_for_the_solo_rerun_is_the_job_s_deadline() {
    let job = corpus();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    // `a` is killed at once; `b` runs into the deadline, so none is left after it
    let deadline = (now + 12).to_string();
    let o = decompile(&job, "no-time", "2", &["--deadline", &deadline]);
    let e = error(&o, "a");
    assert!(is_job_deadline(&e), "{e}");
    assert_eq!(o.calls["a"], 1, "never started again");
    assert_eq!(o.timing["a"]["solo_rerun"]["outcome"], "job_deadline");
    assert_eq!(
        o.timing["a"]["solo_rerun"]["first"],
        serde_json::json!({"oom": 1})
    );
    assert!(!o.reusable["a"]);
    assert!(is_job_deadline(&error(&o, "b")));
}

#[test]
fn a_solo_rerun_the_deadline_cuts_is_the_job_s_deadline() {
    let job = corpus();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let deadline = (now + 15).to_string();
    let o = decompile(&job, "kill-then-hang", "2", &["--deadline", &deadline]);
    let e = error(&o, "a");
    assert!(is_job_deadline(&e), "{e}");
    assert_eq!(o.calls["a"], 2, "started alone, then cut");
    assert_eq!(o.timing["a"]["solo_rerun"]["outcome"], "job_deadline");
    assert!(!o.reusable["a"]);
    assert!(o.records["b"][0].code.is_some());
}

#[test]
fn killed_alone_in_a_j1_job_is_unchanged() {
    let job = corpus();
    let o = decompile(&job, "kill-always", "1", &[]);
    let e = error(&o, "a");
    assert_eq!(failure_kind(&e), "oom", "{e}");
    assert_eq!(o.calls["a"], 1, "a J=1 binary already ran alone");
    assert_eq!(o.timing["a"]["jobs"], 1);
    assert!(o.timing["a"].get("solo_rerun").is_none());
    // D1: a kill at J=1 is the tool's result and is reused
    assert!(o.reusable["a"]);
}

#[test]
fn a_crash_beside_others_without_a_kill_at_the_cap_is_not_rerun() {
    let job = corpus();
    let o = decompile(&job, "crash-always", "2", &[]);
    assert_eq!(failure_kind(&error(&o, "a")), "crash");
    // no kill was counted in this process's cgroup, so the crash is the tool's
    if freshbench::adapters::cgroup_oom_kills() == 0 {
        assert_eq!(o.calls["a"], 1);
        assert!(o.timing["a"].get("solo_rerun").is_none());
    }
}

/// A tool's own per-function timeout is the tool's answer for that function,
/// whatever its wording: ghidra-rs prints "timeout after 300 s" (which reads
/// as a timeout in the rows), Fission's `--timeout-ms` "timed out after". Only
/// FreshBench's own time limits are run again alone, for every tool alike.
#[test]
fn a_tool_s_own_timeout_text_is_not_rerun_whatever_its_wording() {
    for own in [
        "timeout after 300 s",
        // fission_cli's own text (rust_decomp/workers.rs at the pinned Fission)
        "preview_timeout: Rust-Sleigh render timed out after 300000ms",
    ] {
        let job = corpus();
        let o = decompile_with(&job, "own-timeout", "2", &[], own);
        assert_eq!(error(&o, "a"), own);
        assert_eq!(o.calls["a"], 1, "{own}");
        assert!(o.timing["a"].get("solo_rerun").is_none(), "{own}");
    }
}

/// `decompile --shard` holds the binaries the pinned costs balance onto it
/// (`shard::balance`), not those a hash of the name picks: `a` and `b` hash
/// to the same half, and with equal costs (none recorded for this tool) the
/// balance puts one in each, in name order.
#[test]
fn a_shard_job_holds_the_binaries_balanced_onto_it() {
    let mut held = Vec::new();
    for shard in ["0of2", "1of2"] {
        let job = corpus();
        let o = decompile(&job, "ok", "1", &["--shard", shard]);
        held.push(o.records.keys().cloned().collect::<Vec<_>>());
    }
    assert_eq!(held, [["a"], ["b"]]);
    // `rescore --shard` of the job scores the same binaries
    let job = corpus();
    decompile(&job, "ok", "1", &[]);
    let mut scored = Vec::new();
    for shard in ["0of2", "1of2"] {
        let out = job.root.join(format!("rows-{shard}.jsonl"));
        let o = Command::new(env!("CARGO_BIN_EXE_freshbench"))
            .arg("rescore")
            .arg(&job.root)
            .args(["--tool", "fake", "--shard", shard, "--out"])
            .arg(&out)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let rows: Vec<String> = std::fs::read_to_string(&out)
            .unwrap()
            .lines()
            .map(|l| {
                serde_json::from_str::<serde_json::Value>(l).unwrap()["binary"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        scored.push(rows);
    }
    assert_eq!(scored, [["a"], ["b"]]);
}

/// A function an adapter marks `timed_out` stopped at the per-function limit
/// the adapter sets for FreshBench (Ghidra's `GHIDRA_FUNCTION_TIMEOUT` read
/// from `isTimedOut()`, ghidra-rs's `GHIDRA_RS_FUNCTION_TIMEOUT` from its own
/// clock): FreshBench's limit, enforced by the tool, so beside other binaries
/// it is run again alone exactly like a call the harness stopped. The marker
/// decides, not the wording: Ghidra's message and ghidra-rs's text alike.
#[test]
fn a_function_the_adapter_marks_timed_out_is_rerun_alone() {
    for (tool, own) in [
        ("ghidra", "Decompiler process died or timed out"),
        ("ghidra-rs", "timeout after 300 s"),
    ] {
        let job = corpus();
        let o = decompile_with(&job, "marked-once", "2", &[], own);
        assert!(
            o.records["a"][0].code.is_some(),
            "{tool}: {}",
            error(&o, "a")
        );
        assert_eq!(o.calls["a"], 2, "{tool}");
        let t = &o.timing["a"];
        assert_eq!(t["jobs"], 1, "{tool}");
        assert_eq!(t["solo_rerun"]["outcome"], "ran", "{tool}");
        // at J=1 the same marker is the tool's result: no rerun
        let job = corpus();
        let o = decompile_with(&job, "marked-once", "1", &[], own);
        assert_eq!(error(&o, "a"), own, "{tool}");
        assert_eq!(o.calls["a"], 1, "{tool}");
    }
}

/// `boundaries --shard` lists the binaries the pinned costs balance onto its
/// shard, as `decompile` and `rescore` do (one plan per job).
#[test]
fn a_boundary_shard_job_lists_the_binaries_balanced_onto_it() {
    let mut listed = Vec::new();
    for shard in ["0of2", "1of2"] {
        let job = corpus();
        let dir = job.root.parent().unwrap();
        let out = dir.join(format!("bound-{shard}.jsonl"));
        let o = Command::new(env!("CARGO_BIN_EXE_freshbench"))
            .arg("boundaries")
            .arg(&job.root)
            .args(["--tool", "fake", "--shard", shard, "--out"])
            .arg(&out)
            .arg("--adapter")
            .arg(dir.join("run"))
            .arg("ok")
            .arg(dir)
            .env_remove("FRESHBENCH_SENTRY")
            .env_remove("FISSION_SENTRY")
            .env_remove("SENTRY_DSN")
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let rows: Vec<String> = std::fs::read_to_string(&out)
            .unwrap()
            .lines()
            .map(|l| {
                serde_json::from_str::<serde_json::Value>(l).unwrap()["binary"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        listed.push(rows);
    }
    assert_eq!(listed, [["a"], ["b"]]);
}
