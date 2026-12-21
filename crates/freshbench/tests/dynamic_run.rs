//! The dynamic track's run records (`ci/dynamic/plugin/shadow.c` and
//! `adapters/common/dyn_driver.py`) read into the B1 scorer. Nothing is executed:
//! the records here are written by hand in the plugin's and the driver's formats.

use std::process::Command;

use freshbench::dynamic::{Frame, NotMeasured, Quality, StopStatus, Workload};
use freshbench::dynamic_run::{parse_record, parse_tool, score_b1_run, ToolEnd};

/// A complete x86_64 record: the program at 0x400000, libc above it, two stops.
const RUN: &str = "\
V freshbench-shadow 1
A x86_64
I 7fff0000
S 401250 1 7ffeff00 401250,4012a0,7f0000123,401400
S 401250 2 7ffefe00 401250,4012b0,401400
X prog 400000 404000
X libc.so.6 7f0000000 7f0200000
E 98377 0
";

fn frame(module: &str, offset: u64) -> Frame {
    Frame {
        module: module.into(),
        offset,
    }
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
    assert_eq!(s.key.at, frame("prog", 0x1250));
    assert_eq!(s.key.hit, 1);
    assert_eq!(s.sp, -0x100);
    assert_eq!(
        s.frames,
        vec![
            frame("prog", 0x1250),
            frame("prog", 0x12a0),
            frame("libc.so.6", 0x123),
            frame("prog", 0x1400),
        ]
    );
    assert_eq!(s.quality, Quality::Audited);
    assert_eq!(r.stops[1].key.hit, 2);
}

#[test]
fn an_arm_record_clears_the_thumb_bit() {
    let text = RUN.replace("A x86_64", "A arm").replace("4012a0", "4012a1");
    let r = parse_record(&text).unwrap();
    assert!(r.map.thumb);
    assert_eq!(r.stops[0].frames[1], frame("prog", 0x12a0));
}

#[test]
fn a_return_to_another_address_makes_every_later_stop_a_truth_conflict() {
    let text = RUN.replace("S 401250 2", "K 401300 7f0000500 4012c0\nS 401250 2");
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
    let reached = RUN.replace("X prog", "G guest_used_record_fd 1003\nX prog");
    assert!(parse_record(&reached)
        .unwrap_err()
        .to_string()
        .contains("guest_used_record_fd"));
    let version = RUN.replace("freshbench-shadow 1", "freshbench-shadow 9");
    assert!(parse_record(&version).is_err());
    let unknown = RUN.replace("N ", "Q ").replace("X prog", "Q what\nX prog");
    assert!(parse_record(&unknown).is_err());
    let reason = RUN.replace("X prog", "N sunspots\nX prog");
    assert!(parse_record(&reason).is_err());
    let no_modules = RUN
        .lines()
        .filter(|l| !l.starts_with("X "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(parse_record(&no_modules).is_err());
}

#[test]
fn tool_answers_take_hits_in_the_order_the_debugger_stopped() {
    let map = parse_record(RUN).unwrap().map;
    let text = "\
{\"pc\": \"0x401250\", \"frames\": [\"0x401250\", \"0x4012a0\"]}
{\"pc\": \"0x401250\", \"frames\": [\"0x401250\", \"0x4012b0\", \"0x401400\"]}
{\"end\": \"exited\"}
";
    let t = parse_tool(text, &map).unwrap();
    assert_eq!(t.end, ToolEnd::Exited);
    assert_eq!(t.stops.len(), 2);
    assert_eq!(t.stops[0].key.hit, 1);
    assert_eq!(t.stops[1].key.hit, 2);
    assert_eq!(t.stops[1].frames[1], frame("prog", 0x12b0));

    let crashed = "{\"pc\": \"0x401250\", \"frames\": [\"0x401250\"]}\n\
                   {\"end\": \"error\", \"detail\": \"lost the connection\"}\n";
    let t = parse_tool(crashed, &map).unwrap();
    assert_eq!(t.end, ToolEnd::Error("lost the connection".into()));
    let cut_short = "{\"pc\": \"0x401250\", \"frames\": [\"0x401250\"]}\n";
    assert_eq!(parse_tool(cut_short, &map).unwrap().end, ToolEnd::Missing);
    assert!(parse_tool("{\"pc\": 4198992}\n", &map).is_err());
    assert!(parse_tool("not json\n", &map).is_err());
}

#[test]
fn a_run_is_scored_against_its_reference_and_cut_at_main() {
    let reference = parse_record(RUN).unwrap();
    let run = parse_record(RUN).unwrap();
    // right up to main (prog+0x1400 is inside main), then a frame beyond the cut
    let tool = parse_tool(
        "{\"pc\": \"0x401250\", \"frames\": [\"0x401250\", \"0x4012a0\", \"0x7f0000123\", \"0x401400\", \"0x9\"]}\n\
         {\"end\": \"exited\"}\n",
        &run.map,
    )
    .unwrap();
    let report = score_b1_run(&reference, &run, &tool, Some((0x1380, 0x1500))).unwrap();
    assert_eq!(report.tally.pass, 1);
    // the second stop got no answer: unknown, still in the denominator
    assert_eq!(report.tally.unknown, 1);
    assert_eq!(report.tally.scored(), 2);
}

#[test]
fn a_reference_stop_the_debugged_run_never_reached_is_perturbed() {
    let reference = parse_record(RUN).unwrap();
    let only_first: String = RUN
        .lines()
        .filter(|l| !l.starts_with("S 401250 2"))
        .map(|l| format!("{l}\n"))
        .collect();
    let run = parse_record(&only_first).unwrap();
    let tool = parse_tool("{\"end\": \"exited\"}\n", &run.map).unwrap();
    let report = score_b1_run(&reference, &run, &tool, None).unwrap();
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
    let report = score_b1_run(&reference, &run, &tool, None).unwrap();
    assert_eq!(report.tally.not_measured, 2);
    assert_eq!(report.tally.scored(), 0);
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("fb-dynrun-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(dir: &std::path::Path) -> Command {
    std::fs::write(dir.join("ref.rec"), RUN).unwrap();
    std::fs::write(dir.join("run.rec"), RUN).unwrap();
    std::fs::write(
        dir.join("tool.jsonl"),
        "{\"pc\": \"0x401250\", \"frames\": [\"0x401250\", \"0x4012a0\", \"0x7f0000123\", \"0x401400\"]}\n{\"end\": \"exited\"}\n",
    )
    .unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_freshbench"));
    c.args(["dynamic", "b1", "--reference"])
        .arg(dir.join("ref.rec"))
        .arg("--run")
        .arg(dir.join("run.rec"))
        .arg("--tool")
        .arg(dir.join("tool.jsonl"))
        .args(["--main", "0x1380,0x1500"])
        .env_remove("FRESHBENCH_SENTRY")
        .env_remove("FISSION_SENTRY")
        .env_remove("SENTRY_DSN");
    c
}

#[test]
fn the_cli_prints_a_deterministic_report() {
    let d = scratch("cli");
    let a = cli(&d).output().unwrap();
    assert!(a.status.success(), "{}", String::from_utf8_lossy(&a.stderr));
    let b = cli(&d).output().unwrap();
    assert_eq!(a.stdout, b.stdout);
    let v: serde_json::Value = serde_json::from_slice(&a.stdout).unwrap();
    assert_eq!(v["workload"], "measured");
    assert_eq!(v["tool_end"], "exited");
    assert_eq!(v["report"]["tally"]["pass"], 1);
    assert_eq!(v["report"]["tally"]["unknown"], 1);
}

#[test]
fn the_cli_refuses_to_run_with_telemetry_on() {
    let d = scratch("sentry");
    for var in ["FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN"] {
        let out = cli(&d).env(var, "1").output().unwrap();
        assert!(!out.status.success(), "{var}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(var),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
