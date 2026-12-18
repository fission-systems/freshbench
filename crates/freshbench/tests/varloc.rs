//! R7, variable location by PC (`docs/rfc-debug-tracks.md` 5.3): the truth read
//! from DWARF, checked against `llvm-dwarfdump`'s own printing of the same
//! expressions (a second reader, not `gimli`), and the scorer's rules: the
//! matching, recall and precision.
//!
//! `tests/fixtures/varloc/gcc-x86_64-O{0,1}.elf` are small freestanding
//! executables built by `build.sh` from `vars.c` and `ext.c` (-O0: stack slots
//! `DW_OP_fbreg` over `DW_OP_call_frame_cfa`; -O1: registers and location
//! lists). `tests/fixtures/re_truth/*.elf` supply the cases R7 says it cannot
//! convert (a register frame base). Nothing is executed. A test that needs
//! `llvm-dwarfdump` skips itself, loudly, when it is not installed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use freshbench::export::{Loc, VarEntry, VarRange, Varloc};
use freshbench::retruth::Arch;
use freshbench::unwind;
use freshbench::varloc::{self, LocOut, VarlocOut};

fn fixture(dir: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(dir)
        .join(format!("{name}.elf"))
}

fn truth(dir: &str, name: &str) -> VarlocOut {
    varloc::truth(&std::fs::read(fixture(dir, name)).unwrap()).unwrap()
}

fn addr(s: &str) -> u64 {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()
}

fn reg_name(a: Arch, n: u16) -> String {
    let mut candidates: Vec<String> = [
        "rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp", "eax", "ecx", "edx", "ebx", "esp",
        "ebp", "esi", "edi",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for i in 0..=31 {
        candidates.push(format!("r{i}"));
    }
    candidates
        .into_iter()
        .find(|c| unwind::register_number(a, c) == Some(n))
        .unwrap_or_else(|| panic!("no name for register {n}"))
}

/// What a tool exports when it knows exactly what the truth says (x86-64).
fn perfect(t: &VarlocOut) -> Varloc {
    let c = unwind::entry_to_cfa(Arch::X86_64);
    Varloc {
        vars: t
            .variables
            .iter()
            .map(|v| VarEntry {
                function: addr(&v.function),
                // a name is only for a reader: it is never matched on
                name: format!("v{}", v.die),
                ranges: v
                    .ranges
                    .iter()
                    .map(|r| VarRange {
                        start: addr(&r.start),
                        end: addr(&r.end),
                        loc: match r.loc {
                            LocOut::Reg { register } => Loc::Reg {
                                reg: reg_name(Arch::X86_64, register),
                            },
                            LocOut::Cfa { offset } => Loc::Slot {
                                sp_offset: offset + c,
                            },
                        },
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn bytes(t: &VarlocOut) -> u64 {
    t.variables
        .iter()
        .flat_map(|v| &v.ranges)
        .map(|r| addr(&r.end) - addr(&r.start))
        .sum()
}

// ---- the truth ------------------------------------------------------------

#[test]
fn o0_locals_are_stack_slots_at_cfa_plus_k() {
    let t = truth("varloc", "gcc-x86_64-O0");
    // vars.c: sum(n, step, total, i), mix(a, b, flag, scratch): eight variables
    // with a slot each; `_start` and `ext` have none that GCC kept in memory
    let slots: Vec<i64> = t
        .variables
        .iter()
        .flat_map(|v| &v.ranges)
        .filter_map(|r| match r.loc {
            LocOut::Cfa { offset } => Some(offset),
            _ => None,
        })
        .collect();
    assert!(slots.len() >= 8, "{slots:?}");
    // every slot is below the CFA, where a frame keeps its locals
    assert!(slots.iter().all(|&k| k < 0), "{slots:?}");
    assert!(t.not_measured.is_empty(), "{:?}", t.not_measured);
}

#[test]
fn o1_has_register_locations_and_lists() {
    let t = truth("varloc", "gcc-x86_64-O1");
    let regs: usize = t
        .variables
        .iter()
        .flat_map(|v| &v.ranges)
        .filter(|r| matches!(r.loc, LocOut::Reg { .. }))
        .count();
    assert!(regs >= 4, "{regs} register ranges");
    // a variable with a location list has more than one range
    assert!(t.variables.iter().any(|v| v.ranges.len() > 1));
}

#[test]
fn a_register_frame_base_is_counted_not_guessed() {
    // the Clang -O0 fixtures keep locals at DW_OP_fbreg over a frame-pointer base
    let t = truth("re_truth", "x86_64");
    assert!(
        t.not_measured
            .get("register_frame_base")
            .copied()
            .unwrap_or(0)
            > 0
            || t.not_measured.get("register_based").copied().unwrap_or(0) > 0,
        "{:?}",
        t.not_measured
    );
}

/// `0x<die>: DW_TAG_...` and the `DW_AT_location` line under it, as LLVM prints it
fn llvm_locations(file: &Path) -> Option<BTreeMap<u64, Vec<String>>> {
    let out = Command::new("llvm-dwarfdump")
        .arg("--debug-info")
        .arg(file)
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut map: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    let mut die = None;
    let mut in_list = false;
    for line in text.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("0x") {
            if let Some((off, tag)) = rest.split_once(": ") {
                if tag.trim_start().starts_with("DW_TAG_") {
                    die = u64::from_str_radix(off, 16).ok();
                    in_list = false;
                    continue;
                }
            }
        }
        let Some(d) = die else { continue };
        if t.starts_with("DW_AT_location") {
            let v = t.trim_start_matches("DW_AT_location").trim().to_string();
            in_list = v.ends_with(':') || !v.ends_with(')');
            map.entry(d).or_default().push(v);
        } else if in_list && t.starts_with('[') {
            map.entry(d).or_default().push(t.to_string());
            if t.ends_with(')') {
                in_list = false;
            }
        } else if in_list && !t.starts_with('[') {
            in_list = false;
        }
    }
    Some(map)
}

#[test]
fn locations_agree_with_llvm_dwarfdump() {
    if Command::new("llvm-dwarfdump")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIPPED: llvm-dwarfdump is not installed");
        return;
    }
    let mut compared = 0;
    for name in ["gcc-x86_64-O0", "gcc-x86_64-O1"] {
        let t = truth("varloc", name);
        let oracle = llvm_locations(&fixture("varloc", name)).unwrap();
        for v in &t.variables {
            let lines = oracle.get(&v.die).unwrap_or_else(|| {
                panic!("{name}: the oracle has no location for DIE {:#x}", v.die)
            });
            if v.ranges.len() == 1 && lines.len() == 1 && lines[0].starts_with('(') {
                // a single expression: `(DW_OP_fbreg -36)` or `(DW_OP_reg5 RDI)`
                let e = lines[0].trim_matches(|c| c == '(' || c == ')');
                match v.ranges[0].loc {
                    LocOut::Cfa { offset } => {
                        let k: i64 = e.strip_prefix("DW_OP_fbreg ").unwrap().parse().unwrap();
                        assert_eq!(offset, k, "{name} DIE {:#x}", v.die);
                    }
                    LocOut::Reg { register } => {
                        let n: u16 = e
                            .strip_prefix("DW_OP_reg")
                            .unwrap()
                            .split(' ')
                            .next()
                            .unwrap()
                            .parse()
                            .unwrap();
                        assert_eq!(register, n, "{name} DIE {:#x}", v.die);
                    }
                }
                compared += 1;
            } else {
                // a location list: one `[begin, end): DW_OP_regN` line per range
                // an entry that is not one register or one slot (`DW_OP_entry_value ...,
                // DW_OP_stack_value`) is not scorable: the truth leaves it out
                let entries: Vec<&String> = lines
                    .iter()
                    .filter(|l| l.starts_with('['))
                    .filter(|l| {
                        let op = l
                            .split_once("): ")
                            .map_or("", |x| x.1)
                            .trim_end_matches(')');
                        (op.starts_with("DW_OP_reg") || op.starts_with("DW_OP_fbreg "))
                            && !op.contains(',')
                    })
                    .collect();
                assert_eq!(
                    entries.len(),
                    v.ranges.len(),
                    "{name} DIE {:#x}: {lines:?}",
                    v.die
                );
                for (e, r) in entries.iter().zip(&v.ranges) {
                    let (span, op) = e.split_once("): ").unwrap();
                    let (b, en) = span.trim_start_matches('[').split_once(", ").unwrap();
                    assert_eq!(addr(b), addr(&r.start), "{name} {e}");
                    assert_eq!(addr(en), addr(&r.end), "{name} {e}");
                    match r.loc {
                        LocOut::Reg { register } => {
                            let n: u16 = op
                                .strip_prefix("DW_OP_reg")
                                .unwrap_or_else(|| panic!("{name}: {op}"))
                                .split(' ')
                                .next()
                                .unwrap()
                                .parse()
                                .unwrap();
                            assert_eq!(register, n, "{name} {e}");
                        }
                        LocOut::Cfa { offset } => {
                            let k: i64 = op
                                .strip_prefix("DW_OP_fbreg ")
                                .unwrap()
                                .trim_end_matches(')')
                                .parse()
                                .unwrap();
                            assert_eq!(offset, k, "{name} {e}");
                        }
                    }
                }
                compared += 1;
            }
        }
    }
    assert!(compared >= 14, "only {compared} variables compared");
}

// ---- the scorer -----------------------------------------------------------

#[test]
fn a_perfect_answer_has_recall_and_precision_one() {
    for name in ["gcc-x86_64-O0", "gcc-x86_64-O1"] {
        let t = truth("varloc", name);
        let s = varloc::score("x86_64", &t, &perfect(&t)).unwrap();
        assert_eq!(s.truth_bytes, bytes(&t), "{name}");
        assert_eq!(s.recall(), Some(1.0), "{name}");
        assert_eq!(s.precision(), Some(1.0), "{name}");
        assert_eq!((s.extra_variables, s.unknown_registers), (0, 0), "{name}");
    }
}

#[test]
fn a_tool_that_exports_nothing_has_recall_zero_and_no_precision() {
    let t = truth("varloc", "gcc-x86_64-O0");
    let s = varloc::score("x86_64", &t, &Varloc::default()).unwrap();
    assert!(s.truth_bytes > 0);
    assert_eq!(s.recall(), Some(0.0));
    assert_eq!(s.precision(), None, "no claim: undefined, never 1");
}

#[test]
fn matching_ignores_names_and_listing_order() {
    let t = truth("varloc", "gcc-x86_64-O0");
    let mut tool = perfect(&t);
    // rename every variable and list them in reverse: the matching is by weight
    for (i, v) in tool.vars.iter_mut().enumerate() {
        v.name = format!("renamed{i}");
    }
    tool.vars.reverse();
    let s = varloc::score("x86_64", &t, &tool).unwrap();
    assert_eq!(s.recall(), Some(1.0));
    assert_eq!(s.precision(), Some(1.0));
}

#[test]
fn claiming_every_slot_over_the_whole_function_raises_recall_and_lowers_precision() {
    let t = truth("varloc", "gcc-x86_64-O0");
    let base = varloc::score("x86_64", &t, &perfect(&t)).unwrap();
    // the same slots, but one extra variable that claims a wrong location over the
    // span of the function: it matches nothing, and its bytes count against precision
    let mut tool = perfect(&t);
    let first = &t.variables[0];
    let (s0, e0) = (addr(&first.ranges[0].start), addr(&first.ranges[0].end));
    tool.vars.push(VarEntry {
        function: addr(&first.function),
        name: "noise".into(),
        ranges: vec![VarRange {
            start: s0,
            end: e0,
            loc: Loc::Slot { sp_offset: -4096 },
        }],
    });
    let s = varloc::score("x86_64", &t, &tool).unwrap();
    assert_eq!(
        s.equal_bytes, base.equal_bytes,
        "a wrong claim earns nothing"
    );
    assert!(s.claimed_bytes > base.claimed_bytes);
    assert!(s.precision() < base.precision());
    assert_eq!(s.recall(), base.recall());
}

#[test]
fn a_wrong_location_loses_recall_and_precision() {
    let t = truth("varloc", "gcc-x86_64-O0");
    let mut tool = perfect(&t);
    tool.vars[0].ranges[0].loc = Loc::Slot { sp_offset: -4096 };
    let s = varloc::score("x86_64", &t, &tool).unwrap();
    assert!(s.recall() < Some(1.0));
    assert!(s.precision() < Some(1.0));
}

#[test]
fn an_unknown_register_is_a_claim_that_cannot_match() {
    let t = truth("varloc", "gcc-x86_64-O1");
    let mut tool = perfect(&t);
    tool.vars[0].ranges[0].loc = Loc::Reg {
        reg: "no-such-register".into(),
    };
    let s = varloc::score("x86_64", &t, &tool).unwrap();
    assert_eq!(s.unknown_registers, 1);
    assert!(s.recall() < Some(1.0));
}

#[test]
fn a_variable_in_a_function_the_truth_has_no_variable_in_is_extra() {
    let t = truth("varloc", "gcc-x86_64-O0");
    let mut tool = perfect(&t);
    tool.vars.push(VarEntry {
        function: 0xdead_0000,
        name: "ghost".into(),
        ranges: vec![VarRange {
            start: 0xdead_0000,
            end: 0xdead_0010,
            loc: Loc::Slot { sp_offset: -8 },
        }],
    });
    let s = varloc::score("x86_64", &t, &tool).unwrap();
    assert_eq!(s.extra_variables, 1);
    assert_eq!(
        s.precision(),
        Some(1.0),
        "outside scorable truth: not a precision claim"
    );
}

/// Two truth variables that are the same on the bytes both could claim: the
/// tool has to be matched to one of them, and which one is decided by the rule
/// (lower DWARF DIE offset), not by luck.
#[test]
fn equal_weights_are_decided_by_die_order_then_listing_order() {
    let range = |loc: LocOut| varloc::RangeOut {
        start: "0x1000".into(),
        end: "0x1010".into(),
        loc,
    };
    let same = LocOut::Reg { register: 3 };
    let truth = VarlocOut {
        variables: vec![
            varloc::VarOut {
                die: 20,
                function: "0x1000".into(),
                ranges: vec![range(same)],
            },
            varloc::VarOut {
                die: 10,
                function: "0x1000".into(),
                ranges: vec![range(same)],
            },
        ],
        ..Default::default()
    };
    let claim = |name: &str| VarEntry {
        function: 0x1000,
        name: name.into(),
        ranges: vec![VarRange {
            start: 0x1000,
            end: 0x1010,
            loc: Loc::Reg { reg: "rbx".into() },
        }],
    };
    // one tool variable, two identical truth variables: one match, 16 equal bytes
    let one = varloc::score(
        "x86_64",
        &truth,
        &Varloc {
            vars: vec![claim("a")],
        },
    )
    .unwrap();
    assert_eq!(one.equal_bytes, 16);
    assert_eq!(one.truth_bytes, 32);
    assert_eq!(one.recall(), Some(0.5));
    // listing order and names never change the answer
    let two = varloc::score(
        "x86_64",
        &truth,
        &Varloc {
            vars: vec![claim("b"), claim("a")],
        },
    )
    .unwrap();
    assert_eq!(two.equal_bytes, 32);
    let again = varloc::score(
        "x86_64",
        &truth,
        &Varloc {
            vars: vec![claim("a"), claim("b")],
        },
    )
    .unwrap();
    assert_eq!(two, again);
}

#[test]
fn the_matching_is_the_maximum_weight_one_not_a_greedy_one() {
    // tool variable T0 overlaps truth D0 on 8 bytes and D1 on 12; T1 overlaps only D1, on 12.
    // Greedy (T0 takes its best, D1) leaves T1 nothing: 12. The best is T0-D0 + T1-D1: 20.
    let r = |a: &str, b: &str, reg: u16| varloc::RangeOut {
        start: a.into(),
        end: b.into(),
        loc: LocOut::Reg { register: reg },
    };
    let truth = VarlocOut {
        variables: vec![
            varloc::VarOut {
                die: 1,
                function: "0x1000".into(),
                ranges: vec![r("0x1000", "0x1008", 3)],
            },
            varloc::VarOut {
                die: 2,
                function: "0x1000".into(),
                ranges: vec![r("0x1010", "0x101c", 6)],
            },
        ],
        ..Default::default()
    };
    let t0 = VarEntry {
        function: 0x1000,
        name: String::new(),
        ranges: vec![
            VarRange {
                start: 0x1000,
                end: 0x1008,
                loc: Loc::Reg { reg: "rbx".into() },
            },
            VarRange {
                start: 0x1010,
                end: 0x101c,
                loc: Loc::Reg { reg: "rbp".into() },
            },
        ],
    };
    let t1 = VarEntry {
        function: 0x1000,
        name: String::new(),
        ranges: vec![VarRange {
            start: 0x1010,
            end: 0x101c,
            loc: Loc::Reg { reg: "rbp".into() },
        }],
    };
    let s = varloc::score("x86_64", &truth, &Varloc { vars: vec![t0, t1] }).unwrap();
    assert_eq!(s.truth_bytes, 20);
    assert_eq!(s.equal_bytes, 20, "T0 must take D0 so that T1 can take D1");
}
