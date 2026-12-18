//! The dynamic track's B1 scorer on the RFC probe's real records: a shadow-stack
//! plugin's truth and what GDB, LLDB and GDB without `.eh_frame` reported at the
//! same stops (`tests/fixtures/dynamic/README.md`). Nothing is executed.
//!
//! The expected counts were computed independently of `dynamic.rs`, by a plain
//! script that truncates the truth at the first frame in `main`, shifts each run's
//! library addresses by its own base, and compares the integer lists.

use std::path::PathBuf;

use freshbench::dynamic::{
    mark_perturbed, normalize_b1, score_b1, B1Tool, B1Truth, Cut, Module, ModuleMap, Quality,
    Workload,
};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/dynamic")
            .join(name),
    )
    .unwrap()
}

/// `(stop pc, hit, sp, frames)` of every `S` line.
fn parse(text: &str) -> Vec<(u64, u32, Option<u64>, Vec<u64>)> {
    let hex = |s: &str| u64::from_str_radix(s, 16).unwrap();
    text.lines()
        .filter(|l| l.starts_with("S "))
        .map(|l| {
            let mut pc = 0;
            let mut hit = 0;
            let mut sp = None;
            let mut frames = Vec::new();
            for field in l[2..].split(' ') {
                let (k, v) = field.split_once('=').unwrap();
                match k {
                    "pc" => pc = hex(v),
                    "hit" => hit = v.parse().unwrap(),
                    "sp" => sp = Some(hex(v)),
                    "frames" => frames = v.split(',').filter(|x| !x.is_empty()).map(hex).collect(),
                    other => panic!("unknown field {other}"),
                }
            }
            (pc, hit, sp, frames)
        })
        .collect()
}

const LIB_SPAN: u64 = 0x200000;
const TRUTH_LIB: u64 = 0xfffff5b00000;
const IS_LIB: u64 = 0xfffff0000000;

/// The module map of a run: the corpus binary at its link address, one library
/// region, and the run's own library base (`shift` from the truth run's).
fn map(shift: i64) -> ModuleMap {
    ModuleMap {
        initial_sp: 0xfffff6600000,
        thumb: false,
        modules: vec![
            Module {
                name: "bin".into(),
                start: 0x400000,
                end: 0x410000,
            },
            Module {
                name: "lib".into(),
                start: (TRUTH_LIB as i64 + shift) as u64,
                end: (TRUTH_LIB as i64 + shift) as u64 + LIB_SPAN,
            },
        ],
    }
}

/// `main` of the probe program: `[0x4010a0, 0x401184)` (its symbol table, `mainr.txt`).
fn cut() -> Cut {
    Cut {
        module: "bin".into(),
        main: Some((0xa0 + 0x1000, 0x184 + 0x1000)),
    }
}

struct Run {
    truth: Vec<B1Truth>,
    tool: Vec<B1Tool>,
}

fn run(tool_file: &str) -> Run {
    let truth_lines = parse(&fixture("truth.x86_64"));
    let tool_lines = parse(&fixture(tool_file));
    let truth_map = map(0);
    // the first library frame of one stop calibrates this run's library base
    let first = |lines: &[(u64, u32, Option<u64>, Vec<u64>)]| {
        lines
            .iter()
            .find(|l| l.0 == 0x401280 && l.1 == 1)
            .unwrap()
            .3[1]
    };
    assert!(first(&truth_lines) >= IS_LIB);
    let shift = first(&tool_lines) as i64 - first(&truth_lines) as i64;
    let tool_map = map(shift);
    let truth = truth_lines
        .iter()
        .map(|(pc, hit, sp, frames)| {
            let t = normalize_b1(&truth_map, *pc, *hit, frames).unwrap();
            B1Truth {
                key: t.key,
                frames: t.frames,
                sp: truth_map.sp(sp.unwrap()),
                quality: Quality::Audited,
            }
        })
        .collect();
    let tool = tool_lines
        .iter()
        .map(|(pc, hit, _, frames)| normalize_b1(&tool_map, *pc, *hit, frames).unwrap())
        .collect();
    Run { truth, tool }
}

#[test]
fn gdb_with_eh_frame_matches_the_shadow_stack_except_one_stop() {
    let r = run("gdb.x86_64");
    let rep = score_b1(Workload::Measured, &cut(), &r.truth, &r.tool).unwrap();
    assert_eq!(rep.stops.len(), 38);
    assert_eq!(
        (rep.tally.pass, rep.tally.fail, rep.tally.unknown),
        (37, 1, 0)
    );
    assert_eq!(rep.extra, 0);
    // the one wrong stop (0x401290, first activation): GDB reported two
    // library frames the shadow stack did not record
    let wrong: Vec<_> = rep
        .stops
        .iter()
        .filter(|s| s.status == freshbench::dynamic::StopStatus::Fail)
        .collect();
    assert_eq!(wrong.len(), 1);
    assert_eq!((wrong[0].key.at.offset, wrong[0].key.hit), (0x1290, 1));
}

#[test]
fn lldb_stops_short_of_main_on_half_of_the_stops() {
    let r = run("lldb.x86_64");
    let rep = score_b1(Workload::Measured, &cut(), &r.truth, &r.tool).unwrap();
    assert_eq!(
        (rep.tally.pass, rep.tally.fail, rep.tally.unknown),
        (20, 18, 0)
    );
    assert!(rep.tally.exact().unwrap() < 0.6);
    // a failing stop still has a longest correct prefix: the secondary number
    assert!(rep.prefix_rate().unwrap() > rep.tally.exact().unwrap());
}

#[test]
fn gdb_without_eh_frame_is_worse_than_with_it() {
    let with = run("gdb.x86_64");
    let without = run("gdbnoeh.x86_64");
    let a = score_b1(Workload::Measured, &cut(), &with.truth, &with.tool).unwrap();
    let b = score_b1(Workload::Measured, &cut(), &without.truth, &without.tool).unwrap();
    assert_eq!((b.tally.pass, b.tally.fail), (25, 13));
    assert!(b.tally.exact().unwrap() < a.tally.exact().unwrap());
}

/// Negative control: the same tool lines compared against a truth of another stop
/// order must not pass, and a tool that answers nothing is `unknown`, never a pass.
#[test]
fn a_silent_tool_and_a_wrong_pairing_do_not_pass() {
    let r = run("gdb.x86_64");
    let silent = score_b1(Workload::Measured, &cut(), &r.truth, &[]).unwrap();
    assert_eq!((silent.tally.pass, silent.tally.unknown), (0, 38));
    assert_eq!(silent.tally.exact(), Some(0.0));

    let mut shifted = r.tool.clone();
    for t in &mut shifted {
        t.key.hit += 100; // no truth stop at these keys
    }
    let rep = score_b1(Workload::Measured, &cut(), &r.truth, &shifted).unwrap();
    assert_eq!((rep.tally.pass, rep.tally.unknown, rep.extra), (0, 38, 38));
}

/// The truth of a run the debugger perturbed is not the tool's failure.
#[test]
fn a_perturbed_run_is_reported_not_scored() {
    let r = run("gdb.x86_64");
    let mut perturbed = r.truth.clone();
    let mut reference = r.truth.clone();
    // the reference run lacks one stop and records another SP at a second
    reference.remove(0);
    reference[0].sp -= 16;
    mark_perturbed(&reference, &mut perturbed);
    let rep = score_b1(Workload::Measured, &cut(), &perturbed, &r.tool).unwrap();
    assert_eq!(rep.tally.perturbed, 2);
    assert_eq!(rep.tally.scored(), 36);
}
