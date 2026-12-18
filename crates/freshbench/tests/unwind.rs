//! R6, unwind at direct call sites (`docs/rfc-debug-tracks.md` 5.2): the truth
//! read from the `re_truth` golden fixture's CFI, checked against an
//! independent decoder, and the scorer's rules.
//!
//! The fixture files are small `--emit-relocs` executables of four
//! architectures built by two compilers (`tests/fixtures/re_truth/build.sh`).
//! Nothing is executed. The oracle is `llvm-dwarfdump`'s own unwind table
//! (LLVM's decoder, not `gimli`); a test that needs it skips itself, loudly,
//! when it is not installed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use freshbench::export::{RaSlot, SavedSlot, Unwind, UnwindSite};
use freshbench::retruth::Arch;
use freshbench::unwind::{self, CfaOut, Outcome, RaOut};

const FIXTURES: [(&str, &str); 7] = [
    ("x86_64", "x86_64"),
    ("i686", "i686"),
    ("aarch64", "aarch64"),
    ("armv7", "armv7"),
    ("gcc-x86_64", "x86_64"),
    ("gcc-aarch64", "aarch64"),
    ("gcc-armv7", "armv7"),
];

fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/re_truth")
        .join(format!("{name}.elf"))
}

fn truth(name: &str) -> unwind::UnwindOut {
    unwind::truth(&std::fs::read(path(name)).unwrap()).unwrap()
}

fn arch(name: &str) -> Arch {
    match name {
        "x86_64" => Arch::X86_64,
        "i686" => Arch::I686,
        "aarch64" => Arch::Aarch64,
        _ => Arch::Armv7,
    }
}

fn addr(s: &str) -> u64 {
    u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap()
}

/// The ABI name of DWARF register `n` (the inverse of `register_number`).
fn reg_name(a: Arch, n: u16) -> String {
    let mut candidates: Vec<String> = [
        "rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp", "eax", "ecx", "edx", "ebx", "esp",
        "ebp", "esi", "edi", "lr", "sp", "fp",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for i in 0..=31 {
        candidates.push(format!("r{i}"));
        candidates.push(format!("x{i}"));
    }
    candidates
        .into_iter()
        .find(|c| unwind::register_number(a, c) == Some(n))
        .unwrap_or_else(|| panic!("no name for register {n} on {a:?}"))
}

/// A tool that answers exactly what the truth says, in the export's own units.
fn perfect(arch_name: &str, t: &unwind::UnwindOut) -> Unwind {
    let a = arch(arch_name);
    let c = unwind::entry_to_cfa(a);
    Unwind {
        sites: t
            .sites
            .iter()
            .map(|s| UnwindSite {
                site: addr(&s.site),
                // a tool cannot read a frame-pointer rule off the row; give it the
                // truth where the row is SP-based and a depth no row has elsewhere
                sp_depth: match s.cfa {
                    CfaOut::Sp { offset } => offset - c,
                    _ => 0,
                },
                saved: s
                    .saved
                    .iter()
                    .map(|r| SavedSlot {
                        reg: reg_name(a, r.register),
                        sp_offset: r.cfa_offset + c,
                    })
                    .collect(),
                ra: match &s.ra {
                    RaOut::Slot { cfa_offset } => Some(RaSlot {
                        sp_offset: cfa_offset + c,
                    }),
                    _ => None,
                },
            })
            .collect(),
    }
}

#[test]
fn every_fixture_has_truth_from_the_expected_section() {
    for (name, _) in FIXTURES {
        let t = truth(name);
        assert_eq!(t.status, "measured", "{name}");
        assert!(t.sites.len() >= 4, "{name}: {} sites", t.sites.len());
        assert!(!t.sections.is_empty(), "{name}");
        // sorted by address, once each
        let addrs: Vec<u64> = t.sites.iter().map(|s| addr(&s.site)).collect();
        let mut sorted = addrs.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(addrs, sorted, "{name}");
        // every site belongs to the function that is named as its caller
        for s in &t.sites {
            assert!(addr(&s.caller) <= addr(&s.site), "{name}: {s:?}");
        }
    }
}

/// `CFA=<reg>[+-]<n>` rows of `llvm-dwarfdump`'s unwind table: (pc, is_sp, offset)
fn llvm_rows(file: &Path, section: &str) -> Option<BTreeMap<u64, (String, i64)>> {
    let flag = match section {
        ".eh_frame" => "--eh-frame",
        _ => "--debug-frame",
    };
    let out = Command::new("llvm-dwarfdump")
        .arg(flag)
        .arg(file)
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut rows = BTreeMap::new();
    for line in text.lines() {
        let l = line.trim_start();
        let Some(rest) = l.strip_prefix("0x") else {
            continue;
        };
        let Some((pc, tail)) = rest.split_once(": CFA=") else {
            continue;
        };
        let Ok(pc) = u64::from_str_radix(pc, 16) else {
            continue;
        };
        let cfa = tail.split(':').next().unwrap();
        let split = cfa.find(['+', '-']).unwrap_or(cfa.len());
        let reg = cfa[..split].to_string();
        let off: i64 = cfa[split..].parse().unwrap_or(0);
        rows.insert(pc, (reg, off));
    }
    Some(rows)
}

#[test]
fn cfa_at_every_call_site_agrees_with_llvm_dwarfdump() {
    if Command::new("llvm-dwarfdump")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIPPED: llvm-dwarfdump is not installed");
        return;
    }
    let sp_names = ["RSP", "ESP", "WSP", "SP", "R13"];
    let mut compared = 0;
    for (name, _) in FIXTURES {
        let t = truth(name);
        // the oracle reads every section the truth used; rows of two sections are
        // merged by address (the sections cover different code)
        let mut rows = BTreeMap::new();
        for section in &t.sections {
            rows.extend(llvm_rows(&path(name), section).expect(name));
        }
        assert!(!rows.is_empty(), "{name}: the oracle printed no rows");
        for s in &t.sites {
            let site = addr(&s.site);
            // the row in force: the last one that starts at or before the site
            let (_, (reg, off)) = rows
                .range(..=site)
                .next_back()
                .unwrap_or_else(|| panic!("{name}: no oracle row at {site:#x}"));
            match &s.cfa {
                CfaOut::Sp { offset } => {
                    assert!(
                        sp_names.contains(&reg.as_str()),
                        "{name} {site:#x}: oracle {reg}"
                    );
                    assert_eq!(offset, off, "{name} {site:#x}");
                }
                CfaOut::Register { offset, .. } => {
                    assert!(
                        !sp_names.contains(&reg.as_str()),
                        "{name} {site:#x}: oracle {reg}"
                    );
                    assert_eq!(offset, off, "{name} {site:#x}");
                }
                CfaOut::Expression => {}
            }
            compared += 1;
        }
    }
    assert!(compared >= 40, "only {compared} sites compared");
}

#[test]
fn a_perfect_answer_is_exact_where_comparable_and_the_rate_is_reported() {
    for (name, a) in FIXTURES {
        let t = truth(name);
        let s = unwind::score(a, &t, &perfect(a, &t)).unwrap();
        assert_eq!(s.scored as usize, t.sites.len(), "{name}");
        assert_eq!(s.depth_exact, s.comparable, "{name}");
        assert_eq!(
            (s.depth_wrong, s.depth_missing, s.extra),
            (0, 0, 0),
            "{name}"
        );
        assert_eq!(s.saved_match, s.saved_truth, "{name}");
        assert_eq!(s.saved_tool, s.saved_truth, "{name}");
        assert_eq!(s.ra_exact, s.ra_scored, "{name}");
        if s.comparable > 0 {
            assert_eq!(s.depth_exactness(), Some(1.0), "{name}");
            assert_eq!(s.outcome(), Outcome::Measured, "{name}");
        } else {
            // Clang AArch64 at every level: a frame-pointer CFA at every site
            assert_eq!(s.outcome(), Outcome::NotMeasured, "{name}");
            assert_eq!(s.depth_exactness(), None, "{name}");
        }
        assert!(s.comparable_rate().is_some(), "{name}");
    }
}

#[test]
fn some_fixture_is_comparable_and_some_site_saves_a_register() {
    let mut comparable = 0;
    let mut saved = 0;
    for (name, _) in FIXTURES {
        let t = truth(name);
        comparable += t
            .sites
            .iter()
            .filter(|s| matches!(s.cfa, CfaOut::Sp { .. }))
            .count();
        saved += t.sites.iter().map(|s| s.saved.len()).sum::<usize>();
    }
    assert!(
        comparable > 0 && saved > 0,
        "{comparable} comparable, {saved} saved"
    );
}

/// A fixture with comparable sites, and one comparable site of it.
fn comparable_fixture() -> (&'static str, &'static str, unwind::UnwindOut, usize) {
    for (name, a) in FIXTURES {
        let t = truth(name);
        if let Some(i) = t
            .sites
            .iter()
            .position(|s| matches!(s.cfa, CfaOut::Sp { .. }))
        {
            return (name, a, t, i);
        }
    }
    panic!("no fixture has a comparable site");
}

#[test]
fn a_wrong_depth_is_wrong_a_missing_site_is_a_miss_and_an_extra_one_is_apart() {
    let (_, a, t, i) = comparable_fixture();
    let mut tool = perfect(a, &t);
    let base = unwind::score(a, &t, &tool).unwrap();

    tool.sites[i].sp_depth += 16;
    let wrong = unwind::score(a, &t, &tool).unwrap();
    assert_eq!(wrong.depth_wrong, 1);
    assert_eq!(wrong.depth_exact, base.depth_exact - 1);

    let removed = tool.sites.remove(i);
    let missing = unwind::score(a, &t, &tool).unwrap();
    assert_eq!(missing.depth_missing, 1);
    assert_eq!(missing.depth_exact, base.depth_exact - 1);
    // the headline counts a missing site as a miss: never the other way round
    assert!(missing.depth_exactness() < base.depth_exactness());

    tool.sites.push(UnwindSite {
        site: removed.site + 1,
        sp_depth: 0,
        saved: Vec::new(),
        ra: None,
    });
    let extra = unwind::score(a, &t, &tool).unwrap();
    assert_eq!(extra.extra, 1);
    assert_eq!(
        extra.depth_exact, missing.depth_exact,
        "an extra site never changes depth"
    );
}

#[test]
fn an_answer_that_lists_nothing_scores_zero_never_perfect() {
    let (_, a, t, _) = comparable_fixture();
    let s = unwind::score(a, &t, &Unwind::default()).unwrap();
    assert_eq!(s.depth_exact, 0);
    assert_eq!(s.depth_missing, s.comparable);
    assert_eq!(s.depth_exactness(), Some(0.0));
    assert_eq!(
        s.saved_precision(),
        None,
        "no claim: precision is undefined, not 1"
    );
    assert_eq!(s.saved_match, 0);
}

#[test]
fn a_register_the_table_does_not_hold_is_a_claim_that_cannot_match() {
    let (_, a, t, _) = comparable_fixture();
    let mut tool = perfect(a, &t);
    let before = unwind::score(a, &t, &tool).unwrap();
    tool.sites[0].saved.push(SavedSlot {
        reg: "no-such-register".into(),
        sp_offset: -8,
    });
    let s = unwind::score(a, &t, &tool).unwrap();
    assert_eq!(s.saved_unknown_register, 1);
    assert_eq!(s.saved_tool, before.saved_tool + 1);
    assert_eq!(s.saved_match, before.saved_match);
    assert!(s.saved_precision() < before.saved_precision());
}

#[test]
fn the_entry_constant_is_the_abi_one() {
    assert_eq!(unwind::entry_to_cfa(Arch::X86_64), 8);
    assert_eq!(unwind::entry_to_cfa(Arch::I686), 4);
    assert_eq!(unwind::entry_to_cfa(Arch::Aarch64), 0);
    assert_eq!(unwind::entry_to_cfa(Arch::Armv7), 0);
    // RFC 5.1's example: after `push rbp` on x86-64, depth 8 is CFA - SP 16, and
    // rbp's slot at sp_offset -8 is CFA - 16
    assert_eq!(8 + unwind::entry_to_cfa(Arch::X86_64), 16);
    assert_eq!(-8 - unwind::entry_to_cfa(Arch::X86_64), -16);
}

#[test]
fn register_names_map_to_dwarf_numbers() {
    assert_eq!(unwind::register_number(Arch::X86_64, "rbx"), Some(3));
    assert_eq!(unwind::register_number(Arch::X86_64, "R12"), Some(12));
    assert_eq!(unwind::register_number(Arch::X86_64, "r16"), None);
    assert_eq!(unwind::register_number(Arch::I686, "ebp"), Some(5));
    assert_eq!(unwind::register_number(Arch::Aarch64, "x29"), Some(29));
    assert_eq!(unwind::register_number(Arch::Aarch64, "lr"), Some(30));
    assert_eq!(unwind::register_number(Arch::Aarch64, "x31"), None);
    assert_eq!(unwind::register_number(Arch::Armv7, "r11"), Some(11));
    assert_eq!(unwind::register_number(Arch::Armv7, "lr"), Some(14));
    assert_eq!(unwind::register_number(Arch::Armv7, "eax"), None);
}

#[test]
fn a_site_listed_twice_is_refused() {
    let (_, a, t, _) = comparable_fixture();
    let mut tool = perfect(a, &t);
    let dup = tool.sites[0].clone();
    tool.sites.push(dup);
    assert!(unwind::score(a, &t, &tool).is_err());
}

#[test]
fn a_file_without_relocations_has_no_truth_to_invent() {
    // the plain link has no relocation in code: the call sites are not known
    let plain = std::fs::read(path("x86_64.plain")).unwrap();
    assert!(unwind::truth(&plain).is_err());
}
