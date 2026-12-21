//! The dynamic track's run records (`ci/dynamic/plugin/shadow.c` and
//! `adapters/common/dyn_driver.py`) read into the B1 scorer. Nothing is executed:
//! the records here are written by hand in the plugin's and the driver's formats,
//! for the program `tests/fixtures/re_truth/gcc-x86_64.plain.elf` (its unstripped
//! twin), whose DWARF has these call sites (return addresses, from
//! `llvm-dwarfdump`): 0x4003ed, 0x4003f2, 0x4003f9, 0x400402 (all in `main`,
//! [0x4003e0, 0x40040d)), 0x40057d, 0x4005aa, 0x4005b4, 0x4005d0 and 0x4005d7.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use freshbench::dynamic::{Frame, NotMeasured, Quality, StopStatus, Workload};
use freshbench::dynamic_run::{
    parse_record, parse_tool, score_b1_run, select_stops, static_truth, truth_difference,
    StaticTruth, ToolEnd,
};
use sha2::{Digest, Sha256};

/// A complete x86_64 record: the program at 0x400000, libc above it, two stops.
const RUN: &str = "\
V freshbench-shadow 1
A x86_64
I 7fff0000
S 4005c0 1 7ffeff00 4005c0,4005d0,7f0000123,4003ed
S 4005c0 2 7ffefe00 4005c0,4005d7,4003f2
C 4003ed
C 4003f2
C 4005d0
C 4005d7
X prog 400000 404000
X libc.so.6 7f0000000 7f0200000
E 98377 0
";

/// The two stops' answers, right up to `main`.
const RIGHT: &str = "\
{\"pc\": \"0x4005c0\", \"frames\": [\"0x4005c0\", \"0x4005d0\", \"0x7f0000123\", \"0x4003ed\", \"0x9\"]}
{\"pc\": \"0x4005c0\", \"frames\": [\"0x4005c0\", \"0x4005d7\", \"0x4003f2\"]}
{\"end\": \"exited\"}
";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn twin() -> StaticTruth {
    static_truth(&std::fs::read(fixture("re_truth/gcc-x86_64.plain.elf")).unwrap()).unwrap()
}

fn frame(module: &str, offset: u64) -> Frame {
    Frame {
        module: module.into(),
        offset,
    }
}

#[test]
fn the_static_truth_is_the_twins_dwarf_call_sites_and_main() {
    let t = twin();
    assert_eq!(t.main, Some((0x3e0, 0x40d)));
    let want: BTreeSet<u64> = [
        0x3ed, 0x3f2, 0x3f9, 0x402, 0x57d, 0x5aa, 0x5b4, 0x5d0, 0x5d7,
    ]
    .into_iter()
    .collect();
    assert_eq!(t.call_returns, want);
}

#[test]
fn a_tail_call_site_returns_nowhere() {
    // the ARM fixture's only call sites are tail calls
    let t = static_truth(&std::fs::read(fixture("re_truth/armv7.plain.elf")).unwrap()).unwrap();
    assert!(t.call_returns.is_empty());
}

#[test]
fn a_record_is_normalised_with_its_own_module_map() {
    let r = parse_record(RUN).unwrap();
    assert_eq!(r.program, "prog");
    assert_eq!(r.workload, Workload::Measured);
    assert!(!r.map.thumb);
    assert_eq!(r.map.initial_sp, 0x7fff0000);
    assert_eq!(r.stops.len(), 2);
    let s = &r.stops[0];
    assert_eq!(s.key.at, frame("prog", 0x5c0));
    assert_eq!(s.key.hit, 1);
    assert_eq!(s.sp, -0x100);
    assert_eq!(
        s.frames,
        vec![
            frame("prog", 0x5c0),
            frame("prog", 0x5d0),
            frame("libc.so.6", 0x123),
            frame("prog", 0x3ed),
        ]
    );
    assert_eq!(s.quality, Quality::Audited);
    assert_eq!(r.stops[1].key.hit, 2);
    assert_eq!(r.calls, vec![0x3ed, 0x3f2, 0x5d0, 0x5d7]);
}

#[test]
fn an_arm_record_clears_the_thumb_bit() {
    let text = RUN
        .replace("A x86_64", "A arm")
        .replace("4005d0,", "4005d1,");
    let r = parse_record(&text).unwrap();
    assert!(r.map.thumb);
    assert_eq!(r.stops[0].frames[1], frame("prog", 0x5d0));
}

#[test]
fn a_return_to_another_address_makes_every_later_stop_a_truth_conflict() {
    let text = RUN.replace("S 4005c0 2", "K 401300 7f0000500 4012c0\nS 4005c0 2");
    let r = parse_record(&text).unwrap();
    assert_eq!(r.stops[0].quality, Quality::Audited);
    match &r.stops[1].quality {
        Quality::TruthConflict { reason } => {
            assert!(reason.contains("libc.so.6+0x500"), "{reason}");
            assert!(reason.contains("prog+0x12c0"), "{reason}");
        }
        q => panic!("{q:?}"),
    }
}

#[test]
fn a_not_measured_line_is_the_workload_status() {
    let text = RUN.replace("X prog", "N unpinned_source 318\nX prog");
    let r = parse_record(&text).unwrap();
    assert_eq!(
        r.workload,
        Workload::NotMeasured(NotMeasured::UnpinnedSource)
    );
    let text = RUN.replace("X prog", "N budget_exhausted\nX prog");
    let r = parse_record(&text).unwrap();
    assert_eq!(
        r.workload,
        Workload::NotMeasured(NotMeasured::BudgetExhausted)
    );
}

#[test]
fn an_incomplete_or_unsound_record_is_refused() {
    let no_end = RUN.replace("E 98377 0\n", "");
    assert!(parse_record(&no_end)
        .unwrap_err()
        .to_string()
        .contains("incomplete"));
    for g in [
        "guest_used_record_fd 1003",
        "guest_opened_record 257",
        "io_uring 425",
    ] {
        let reached = RUN.replace("X prog", &format!("G {g}\nX prog"));
        let reason = g.split(' ').next().unwrap();
        assert!(parse_record(&reached)
            .unwrap_err()
            .to_string()
            .contains(reason));
    }
    let version = RUN.replace("freshbench-shadow 1", "freshbench-shadow 9");
    assert!(parse_record(&version).is_err());
    let unknown = RUN.replace("X prog", "Q what\nX prog");
    assert!(parse_record(&unknown).is_err());
    let reason = RUN.replace("X prog", "N sunspots\nX prog");
    assert!(parse_record(&reason).is_err());
    let no_modules: String = RUN
        .lines()
        .filter(|l| !l.starts_with("X "))
        .map(|l| format!("{l}\n"))
        .collect();
    assert!(parse_record(&no_modules).is_err());
}

#[test]
fn tool_answers_take_hits_in_the_order_the_debugger_stopped() {
    let map = parse_record(RUN).unwrap().map;
    let t = parse_tool(RIGHT, &map).unwrap();
    assert_eq!(t.end, ToolEnd::Exited);
    assert_eq!(t.stops.len(), 2);
    assert_eq!(t.stops[0].key.hit, 1);
    assert_eq!(t.stops[1].key.hit, 2);
    assert_eq!(t.stops[1].frames[1], frame("prog", 0x5d7));

    let crashed = "{\"pc\": \"0x4005c0\", \"frames\": [\"0x4005c0\"]}\n\
                   {\"end\": \"error\", \"detail\": \"lost the connection\"}\n";
    let t = parse_tool(crashed, &map).unwrap();
    assert_eq!(t.end, ToolEnd::Error("lost the connection".into()));
    let cut_short = "{\"pc\": \"0x4005c0\", \"frames\": [\"0x4005c0\"]}\n";
    assert_eq!(parse_tool(cut_short, &map).unwrap().end, ToolEnd::Missing);
    assert!(parse_tool("{\"pc\": 4198992}\n", &map).is_err());
    assert!(parse_tool("not json\n", &map).is_err());
}

#[test]
fn a_run_is_scored_against_its_reference_and_cut_at_main() {
    let reference = parse_record(RUN).unwrap();
    let run = parse_record(RUN).unwrap();
    // the first stop answered right up to main, then a frame beyond the cut
    let first: String = RIGHT.lines().take(1).map(|l| format!("{l}\n")).collect();
    let tool = parse_tool(&first, &run.map).unwrap();
    let report = score_b1_run(&reference, &run, &tool, &twin()).unwrap();
    assert_eq!(report.tally.pass, 1);
    // the second stop got no answer: unknown, still in the denominator
    assert_eq!(report.tally.unknown, 1);
    assert_eq!(report.tally.scored(), 2);
}

#[test]
fn a_program_frame_that_is_no_dwarf_call_site_is_a_truth_conflict() {
    // 0x4005d1 is inside the program but no call returns there
    let text = RUN.replace("4005c0,4005d0,", "4005c0,4005d1,");
    let reference = parse_record(&text).unwrap();
    let run = parse_record(&text).unwrap();
    let tool = parse_tool(RIGHT, &run.map).unwrap();
    let report = score_b1_run(&reference, &run, &tool, &twin()).unwrap();
    assert_eq!(report.tally.truth_conflict, 1);
    assert_eq!(report.tally.pass, 1);
    let conflict = report
        .stops
        .iter()
        .find(|s| s.status == StopStatus::TruthConflict)
        .unwrap();
    assert_eq!(conflict.key.hit, 1);
}

#[test]
fn frames_beyond_the_cut_are_not_audited() {
    // the second stop's outermost frame lies past main and is no call site
    let text = RUN.replace("4005d7,4003f2\n", "4005d7,4003f2,400123\n");
    let reference = parse_record(&text).unwrap();
    let run = parse_record(&text).unwrap();
    let tool = parse_tool(RIGHT, &run.map).unwrap();
    let report = score_b1_run(&reference, &run, &tool, &twin()).unwrap();
    assert_eq!(report.tally.pass, 2);
}

#[test]
fn a_reference_stop_the_debugged_run_never_reached_is_perturbed() {
    let reference = parse_record(RUN).unwrap();
    let only_first: String = RUN
        .lines()
        .filter(|l| !l.starts_with("S 4005c0 2"))
        .map(|l| format!("{l}\n"))
        .collect();
    let run = parse_record(&only_first).unwrap();
    let tool = parse_tool("{\"end\": \"exited\"}\n", &run.map).unwrap();
    let report = score_b1_run(&reference, &run, &tool, &twin()).unwrap();
    assert_eq!(report.tally.perturbed, 1);
    assert_eq!(report.tally.unknown, 1);
    let perturbed = report
        .stops
        .iter()
        .find(|s| s.status == StopStatus::Perturbed)
        .unwrap();
    assert_eq!(perturbed.key.hit, 2);
}

#[test]
fn a_workload_either_run_did_not_measure_is_not_measured() {
    let reference = parse_record(&RUN.replace("X prog", "N threads 56\nX prog")).unwrap();
    let run = parse_record(RUN).unwrap();
    let tool = parse_tool("{\"end\": \"exited\"}\n", &run.map).unwrap();
    let report = score_b1_run(&reference, &run, &tool, &twin()).unwrap();
    assert_eq!(report.tally.not_measured, 2);
    assert_eq!(report.tally.scored(), 0);
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fb-dynrun-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(dir: &std::path::Path, run: &str) -> Command {
    std::fs::write(dir.join("ref.rec"), RUN).unwrap();
    std::fs::write(dir.join("run.rec"), run).unwrap();
    std::fs::write(dir.join("tool.jsonl"), RIGHT).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_freshbench"));
    c.args(["dynamic", "b1", "--reference"])
        .arg(dir.join("ref.rec"))
        .arg("--run")
        .arg(dir.join("run.rec"))
        .arg("--tool")
        .arg(dir.join("tool.jsonl"))
        .arg("--twin")
        .arg(fixture("re_truth/gcc-x86_64.plain.elf"))
        .env_remove("FRESHBENCH_SENTRY")
        .env_remove("FISSION_SENTRY")
        .env_remove("SENTRY_DSN");
    c
}

#[test]
fn the_cli_prints_a_deterministic_report() {
    let d = scratch("cli");
    let a = cli(&d, RUN).output().unwrap();
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    let b = cli(&d, RUN).output().unwrap();
    assert_eq!(a.stdout, b.stdout);
    let v: serde_json::Value = serde_json::from_slice(&a.stdout).unwrap();
    assert_eq!(v["workload"], "measured");
    assert_eq!(v["tool_end"], "exited");
    assert_eq!(v["report"]["tally"]["pass"], 2);
    assert_eq!(v["calls_without_static_truth"], serde_json::json!([]));
}

#[test]
fn the_cli_reports_calls_the_static_truth_does_not_have() {
    let d = scratch("calls");
    // _start's call into libc: crt1.o carries no DWARF
    let run = RUN.replace("C 4005d7\n", "C 4005d7\nC 400500\n");
    let out = cli(&d, &run).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        v["calls_without_static_truth"],
        serde_json::json!(["0x500"])
    );
}

#[test]
fn the_cli_refuses_to_run_with_telemetry_on() {
    let d = scratch("sentry");
    for var in ["FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN"] {
        let out = cli(&d, RUN).env(var, "1").output().unwrap();
        assert!(!out.status.success(), "{var}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(var),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// A count run (`count=on`): no stops, each stop address's activations.
const COUNT: &str = "\
V freshbench-shadow 1
A x86_64
I 7fff0000
H 400500 5
H 400520 0
H 400530 1
H 400540 2
X prog 400000 404000
E 98377 0
";

#[test]
fn a_count_record_has_each_stop_addresss_activations() {
    let r = parse_record(COUNT).unwrap();
    assert!(r.stops.is_empty());
    let want: BTreeMap<u64, u32> = [(0x400500, 5), (0x400520, 0), (0x400530, 1), (0x400540, 2)]
        .into_iter()
        .collect();
    assert_eq!(r.hits, want);
    // an address counted twice is no count
    let twice = COUNT.replace("H 400530 1\n", "H 400530 1\nH 400530 1\n");
    assert!(parse_record(&twice).is_err());
}

#[test]
fn stops_are_the_first_n_entered_functions_in_the_pinned_order() {
    let sha = "a8265e10ede6cc2b316ed1646e03221493b7029246d7cbddff6cf77975f55a70";
    let starts = [0x400500u64, 0x400520, 0x400530, 0x400540, 0x400570];
    let hits = parse_record(COUNT).unwrap().hits;
    // RFC 4.4: the order is SHA-256 of the binary's sha256 and the start in hex
    let mut order = starts.to_vec();
    order.sort_by_key(|a| Sha256::digest(format!("{sha} 0x{a:x}")).to_vec());
    let entered: Vec<u64> = order
        .iter()
        .copied()
        .filter(|a| hits.get(a).copied().unwrap_or(0) > 0)
        .collect();
    let mut want = Vec::new();
    for &a in &entered[..2] {
        let h = hits[&a];
        want.push((a, 1));
        if h.div_ceil(2) > 1 {
            want.push((a, h.div_ceil(2)));
        }
    }
    assert_eq!(select_stops(sha, &starts, &hits, 2), want);
    // a function the count run did not count or never entered is never kept
    assert!(select_stops(sha, &starts, &hits, 10)
        .iter()
        .all(|(a, _)| *a != 0x400520 && *a != 0x400570));
    // h = 5 stops at activations 1 and 3; h = 2 and h = 1 only at the first
    let all = select_stops(sha, &starts, &hits, 10);
    let of = |a: u64| -> Vec<u32> { all.iter().filter(|s| s.0 == a).map(|s| s.1).collect() };
    assert_eq!(of(0x400500), vec![1, 3]);
    assert_eq!(of(0x400540), vec![1]);
    assert_eq!(of(0x400530), vec![1]);
}

#[test]
fn two_hosts_agree_when_only_absolute_addresses_differ() {
    let a = parse_record(RUN).unwrap();
    // the same run on another host: the stack and the modules elsewhere
    let moved = RUN
        .replace("I 7fff0000", "I 7ffa0000")
        .replace(" 7ffeff00 ", " 7ff9ff00 ")
        .replace(" 7ffefe00 ", " 7ff9fe00 ")
        .replace("7f0000123", "7e0000123")
        .replace(
            "X libc.so.6 7f0000000 7f0200000",
            "X libc.so.6 7e0000000 7e0200000",
        );
    let b = parse_record(&moved).unwrap();
    assert_eq!(truth_difference(&a, &b), None);

    let longer = parse_record(&RUN.replace("E 98377 0", "E 98378 0")).unwrap();
    assert!(truth_difference(&a, &longer)
        .unwrap()
        .contains("instructions"));
    let other_stack = parse_record(&RUN.replace(",4005d7,", ",4005d0,")).unwrap();
    assert!(truth_difference(&a, &other_stack)
        .unwrap()
        .contains("stop 2"));
    let fewer_calls = parse_record(&RUN.replace("C 4005d7\n", "")).unwrap();
    assert!(truth_difference(&a, &fewer_calls)
        .unwrap()
        .contains("calls"));
    let counted = parse_record(COUNT).unwrap();
    let recounted = parse_record(&COUNT.replace("H 400500 5", "H 400500 6")).unwrap();
    assert!(truth_difference(&counted, &recounted)
        .unwrap()
        .contains("activations"));
}

#[test]
fn a_debugger_may_report_its_own_activation_count() {
    let map = parse_record(RUN).unwrap().map;
    let skipped = "{\"pc\": \"0x4005c0\", \"hit\": 1, \"frames\": [\"0x4005c0\"]}\n\
                   {\"pc\": \"0x4005c0\", \"hit\": 3, \"frames\": [\"0x4005c0\"]}\n\
                   {\"end\": \"exited\"}\n";
    let t = parse_tool(skipped, &map).unwrap();
    assert_eq!(
        t.stops.iter().map(|s| s.key.hit).collect::<Vec<_>>(),
        vec![1, 3]
    );
    // a count that does not grow is no activation count
    let back = skipped.replace("\"hit\": 3", "\"hit\": 1");
    assert!(parse_tool(&back, &map).is_err());
    let zero = skipped.replace("\"hit\": 1,", "\"hit\": 0,");
    assert!(parse_tool(&zero, &map).is_err());
}

fn freshbench(args: &[&std::ffi::OsStr]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_freshbench"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn the_cli_lists_the_twins_function_starts() {
    // the boundary track's truth: sized function symbols in code (the crt
    // helpers have size 0 and no DWARF)
    let twin = fixture("re_truth/gcc-x86_64.plain.elf");
    let out = freshbench(&[
        "dynamic".as_ref(),
        "starts".as_ref(),
        "--twin".as_ref(),
        twin.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let starts = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        starts.trim(),
        "0x4003e0,0x400500,0x400520,0x400530,0x400540,0x400570,0x4005c0"
    );
}

#[test]
fn the_cli_selects_stops_from_a_count_run() {
    let d = scratch("stops");
    let twin = fixture("re_truth/gcc-x86_64.plain.elf");
    // every start of the twin counted: main and _start once, checked never
    let full = COUNT.replace(
        "H 400500 5\n",
        "H 4003e0 1\nH 400500 5\nH 400570 0\nH 4005c0 1\n",
    );
    std::fs::write(d.join("count.rec"), &full).unwrap();
    std::fs::write(d.join("partial.rec"), COUNT).unwrap();
    let run = |n: &str| {
        freshbench(&[
            "dynamic".as_ref(),
            "stops".as_ref(),
            "--count".as_ref(),
            d.join("count.rec").as_os_str(),
            "--twin".as_ref(),
            twin.as_os_str(),
            "--binary".as_ref(),
            twin.as_os_str(),
            "--n".as_ref(),
            n.as_ref(),
        ])
    };
    let out = run("10");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let sha = freshbench::manifest::sha256_bytes(&std::fs::read(&twin).unwrap());
    assert_eq!(v["binary_sha256"], sha);
    assert_eq!(v["functions_entered"], 5);
    let stops: Vec<String> = v["stops"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect();
    let hits = parse_record(&full).unwrap().hits;
    let starts = [
        0x4003e0u64,
        0x400500,
        0x400520,
        0x400530,
        0x400540,
        0x400570,
        0x4005c0,
    ];
    let want: Vec<String> = select_stops(&sha, &starts, &hits, 10)
        .into_iter()
        .map(|(a, k)| format!("0x{a:x}@{k}"))
        .collect();
    assert_eq!(stops, want);
    // fewer entered functions than asked for is said, not padded
    assert_eq!(v["functions_asked"], 10);
    // a count run that did not count every start chooses nothing
    std::fs::copy(d.join("partial.rec"), d.join("count.rec")).unwrap();
    let out = run("10");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("0x4003e0"));
}

#[test]
fn the_cli_compares_two_hosts_truth() {
    let d = scratch("same");
    std::fs::write(d.join("a.rec"), RUN).unwrap();
    std::fs::write(
        d.join("b.rec"),
        RUN.replace("I 7fff0000", "I 7ffa0000")
            .replace(" 7ffeff00 ", " 7ff9ff00 ")
            .replace(" 7ffefe00 ", " 7ff9fe00 "),
    )
    .unwrap();
    std::fs::write(d.join("c.rec"), RUN.replace("E 98377 0", "E 98378 0")).unwrap();
    let same = |x: &str| {
        freshbench(&[
            "dynamic".as_ref(),
            "same-truth".as_ref(),
            d.join("a.rec").as_os_str(),
            d.join(x).as_os_str(),
        ])
    };
    let out = same("b.rec");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = same("c.rec");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("instructions"));
}
