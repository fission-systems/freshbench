//! The dynamic track's scorer (pilot): B1 backtrace exactness and B3 step and
//! `finish`, per stop. `docs/rfc-dynamic-analysis.md` sections 4.3, 4.7 and 5.
//!
//! This module scores; it executes nothing. The program under test runs only
//! in the dynamic sandbox (a `"execution": "sandboxed"` corpus, `AGENTS.md`
//! Independence), and the emulator plugin that records the shadow call stack is
//! not part of this crate. What arrives here is already a record: the truth
//! the emulator wrote for a stop, and the answer a debugger gave at the same
//! stop. A debugger is measured, never truth.
//!
//! Three rules of the RFC are the shape of the code:
//!
//! * **Module-relative.** A host's address-space layout is not an input. A
//!   frame is `(module, offset)` and a stack value is relative to the initial
//!   stack pointer ([`ModuleMap`]); the truth and the tool are normalised with
//!   the map of the run the debugger was attached to.
//! * **Distinguishable outcomes.** A stop is `pass`, `fail`, `not_applicable`,
//!   `not_measured`, `unknown`, `infrastructure_error`, `truth_conflict` or
//!   `perturbed` ([`StopStatus`]). A tool that says nothing at a stop is
//!   `unknown` and stays in the denominator: a missing answer is never a
//!   perfect one. A truth that failed its audit and a stop the debugger
//!   perturbed are reported and never scored as a tool's failure.
//! * **Statuses live here.** `rows::MetricStatus` (a SCORING file) and every
//!   static scorer id are unchanged; this file is NON_SCORING.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// The only value of `corpus.json`'s `"execution"`; only the corpus `d1` may
/// declare it (`ci/corpora.py` enforces both).
pub const EXECUTION_SANDBOXED: &str = "sandboxed";

/// Why a workload, or one of its stops, is `not_measured` (RFC 4.2, 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotMeasured {
    /// the guest created a thread (`clone`): host threads have no ordering guarantee
    Threads,
    /// the guest installed a signal handler (`rt_sigaction` with a handler)
    SignalHandler,
    /// the guest read time or randomness that is not pinned
    UnpinnedSource,
    /// the guest used a network syscall
    Network,
    /// the guest instruction budget ran out
    BudgetExhausted,
    /// signal frames, `setcontext` or hand-written stack manipulation
    UnmodelledStack,
}

/// The outcome of one stop for one tool (RFC 4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopStatus {
    Pass,
    Fail,
    NotApplicable,
    NotMeasured,
    /// the tool gave no answer at this stop
    Unknown,
    /// the harness, not the tool, failed
    InfrastructureError,
    /// the truth trace failed its audit; never a tool's failure
    TruthConflict,
    /// the debugger changed the program's trace; never a tool's failure
    Perturbed,
}

/// A code address as `(module, offset)`. An address in no mapped module is
/// `<unmapped>` with the raw address as its offset, so it never equals a truth
/// frame.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Frame {
    pub module: String,
    pub offset: u64,
}

pub const UNMAPPED: &str = "<unmapped>";

/// One mapped module of a run: `[start, end)` in the guest's address space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Module {
    pub name: String,
    pub start: u64,
    pub end: u64,
}

/// The module map and initial stack pointer of one run, as the plugin built
/// them from `openat`/`mmap`. `thumb`: clear bit 0 of every code address
/// (ARMv7 return addresses carry the Thumb bit).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleMap {
    pub initial_sp: u64,
    pub thumb: bool,
    pub modules: Vec<Module>,
}

impl ModuleMap {
    /// A code address of this run as a [`Frame`].
    pub fn frame(&self, addr: u64) -> Frame {
        let a = if self.thumb { addr & !1 } else { addr };
        match self.modules.iter().find(|m| m.start <= a && a < m.end) {
            Some(m) => Frame {
                module: m.name.clone(),
                offset: a - m.start,
            },
            None => Frame {
                module: UNMAPPED.into(),
                offset: a,
            },
        }
    }

    /// A stack pointer relative to the initial one (negative: the stack has grown).
    pub fn sp(&self, sp: u64) -> i64 {
        (i128::from(sp) - i128::from(self.initial_sp)) as i64
    }

    fn check(&self) -> Result<()> {
        for m in &self.modules {
            if m.start >= m.end {
                bail!("module {}: empty or reversed range", m.name);
            }
        }
        let mut sorted: Vec<&Module> = self.modules.iter().collect();
        sorted.sort_by_key(|m| m.start);
        if sorted.windows(2).any(|w| w[0].end > w[1].start) {
            bail!("module map: overlapping modules");
        }
        Ok(())
    }
}

/// A stop: the address it was set at (module-relative) and which activation of
/// it this is (1-based, in execution order).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct StopKey {
    pub at: Frame,
    pub hit: u32,
}

/// Where a backtrace is compared up to (RFC 5, D5): the first frame inside the
/// corpus binary's `main` (`main` is a `[start, end)` offset range in the
/// binary, known from the unstripped twin), or failing that the outermost frame
/// in the corpus binary. Pre-registered with the workload, never chosen after
/// seeing a tool's answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub module: String,
    pub main: Option<(u64, u64)>,
}

impl Cut {
    /// How many frames of `frames` are compared: up to and including the cut
    /// frame. `None` when no frame is in the corpus binary.
    pub fn depth(&self, frames: &[Frame]) -> Option<usize> {
        if let Some((s, e)) = self.main {
            if let Some(i) = frames
                .iter()
                .position(|f| f.module == self.module && s <= f.offset && f.offset < e)
            {
                return Some(i + 1);
            }
        }
        frames
            .iter()
            .rposition(|f| f.module == self.module)
            .map(|i| i + 1)
    }
}

/// Whether the truth of a stop may be scored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Audited,
    /// the trace failed its audit (a return to another address, a call the
    /// static truth does not have): reported, never scored
    TruthConflict {
        reason: String,
    },
    /// the debugger-free reference run and this run disagree on this stop
    Perturbed,
}

/// B1 truth at one stop: the shadow stack, innermost first, as the emulator
/// recorded it in the run the debugger was attached to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct B1Truth {
    pub key: StopKey,
    pub frames: Vec<Frame>,
    pub sp: i64,
    pub quality: Quality,
}

/// What a debugger reported at a stop: the PC of each frame, innermost first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct B1Tool {
    pub key: StopKey,
    pub frames: Vec<Frame>,
}

/// B3: what happens after the stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum B3Kind {
    /// step over the direct call at the stop
    StepOver,
    /// `finish` out of the activation the stop is in
    Finish,
}

/// Where the program is after a step or `finish`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landing {
    pub at: Frame,
    /// relative to the initial SP
    pub sp: i64,
}

/// The shadow stack's record of a step or `finish` (RFC 5): the return address
/// and the SP observed at the return event, or why none applies (the
/// activation exits, `longjmp`s out, or does not return within the budget).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum B3Expect {
    Lands(Landing),
    NotApplicable { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct B3Truth {
    pub key: StopKey,
    pub kind: B3Kind,
    pub expect: B3Expect,
    pub quality: Quality,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct B3Tool {
    pub key: StopKey,
    pub kind: B3Kind,
    pub landed: Landing,
}

/// Whether the whole workload was measurable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Workload {
    Measured,
    NotMeasured(NotMeasured),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    pub pass: u64,
    pub fail: u64,
    pub not_applicable: u64,
    pub not_measured: u64,
    pub unknown: u64,
    pub infrastructure_error: u64,
    pub truth_conflict: u64,
    pub perturbed: u64,
}

impl Tally {
    fn add(&mut self, s: StopStatus) {
        let c = match s {
            StopStatus::Pass => &mut self.pass,
            StopStatus::Fail => &mut self.fail,
            StopStatus::NotApplicable => &mut self.not_applicable,
            StopStatus::NotMeasured => &mut self.not_measured,
            StopStatus::Unknown => &mut self.unknown,
            StopStatus::InfrastructureError => &mut self.infrastructure_error,
            StopStatus::TruthConflict => &mut self.truth_conflict,
            StopStatus::Perturbed => &mut self.perturbed,
        };
        *c += 1;
    }

    /// Stops that count: the tool was asked, the truth is sound, and an answer
    /// is right, wrong or missing. A missing answer stays in.
    pub fn scored(&self) -> u64 {
        self.pass + self.fail + self.unknown
    }

    /// `pass / scored`; `None` when nothing was scored (never a vacuous 1.0).
    pub fn exact(&self) -> Option<f64> {
        (self.scored() > 0).then(|| self.pass as f64 / self.scored() as f64)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopResult {
    pub key: StopKey,
    pub status: StopStatus,
    /// B1 only: frames correct from the innermost outwards, and the depth compared
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<(usize, usize)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub stops: Vec<StopResult>,
    pub tally: Tally,
    /// stops the tool answered that the truth has no stop for: reported, not scored
    pub extra: u64,
    /// the secondary B1 number: longest correct prefix over truth depth, summed
    pub prefix_correct: u64,
    pub prefix_depth: u64,
}

impl Report {
    pub fn prefix_rate(&self) -> Option<f64> {
        (self.prefix_depth > 0).then(|| self.prefix_correct as f64 / self.prefix_depth as f64)
    }

    fn push(&mut self, key: StopKey, status: StopStatus, prefix: Option<(usize, usize)>) {
        self.tally.add(status);
        if let Some((ok, depth)) = prefix {
            if status != StopStatus::NotApplicable {
                self.prefix_correct += ok as u64;
                self.prefix_depth += depth as u64;
            }
        }
        self.stops.push(StopResult {
            key,
            status,
            prefix,
        });
    }
}

fn unique<T>(
    items: &[T],
    key: impl Fn(&T) -> (StopKey, Option<B3Kind>),
) -> Result<BTreeMap<(StopKey, Option<B3Kind>), &T>> {
    let mut by = BTreeMap::new();
    for it in items {
        let k = key(it);
        if by.insert(k.clone(), it).is_some() {
            bail!("two records for stop {:?} at hit {}", k.0.at, k.0.hit);
        }
    }
    Ok(by)
}

/// The status a truth that is not `Audited` forces, or `None` to score it.
fn forced(workload: Workload, quality: &Quality) -> Option<StopStatus> {
    if let Workload::NotMeasured(_) = workload {
        return Some(StopStatus::NotMeasured);
    }
    match quality {
        Quality::Audited => None,
        Quality::TruthConflict { .. } => Some(StopStatus::TruthConflict),
        Quality::Perturbed => Some(StopStatus::Perturbed),
    }
}

/// B1: per stop, the tool's frames must equal the shadow stack's up to `cut`.
/// Truth stops are the population; a tool stop with no truth stop is `extra`.
pub fn score_b1(
    workload: Workload,
    cut: &Cut,
    truth: &[B1Truth],
    tool: &[B1Tool],
) -> Result<Report> {
    let truth_by = unique(truth, |t| (t.key.clone(), None))?;
    let tool_by = unique(tool, |t| (t.key.clone(), None))?;
    let mut r = Report::default();
    for ((key, _), t) in &truth_by {
        if let Some(s) = forced(workload, &t.quality) {
            r.push(key.clone(), s, None);
            continue;
        }
        let Some(depth) = cut.depth(&t.frames) else {
            // no frame of the corpus binary on the stack: nothing to compare to
            r.push(key.clone(), StopStatus::NotApplicable, None);
            continue;
        };
        let Some(got) = tool_by.get(&(key.clone(), None)) else {
            r.push(key.clone(), StopStatus::Unknown, Some((0, depth)));
            continue;
        };
        let want = &t.frames[..depth];
        let ok = got
            .frames
            .iter()
            .zip(want)
            .take_while(|(a, b)| a == b)
            .count();
        let status = if ok == depth {
            StopStatus::Pass
        } else {
            StopStatus::Fail
        };
        r.push(key.clone(), status, Some((ok, depth)));
    }
    let known: BTreeSet<&StopKey> = truth_by.keys().map(|(k, _)| k).collect();
    r.extra = tool_by.keys().filter(|(k, _)| !known.contains(k)).count() as u64;
    Ok(r)
}

/// B3: after the step or `finish`, the tool must be at the shadow stack's
/// landing address with its SP.
pub fn score_b3(workload: Workload, truth: &[B3Truth], tool: &[B3Tool]) -> Result<Report> {
    let truth_by = unique(truth, |t| (t.key.clone(), Some(t.kind)))?;
    let tool_by = unique(tool, |t| (t.key.clone(), Some(t.kind)))?;
    let mut r = Report::default();
    for (id, t) in &truth_by {
        if let Some(s) = forced(workload, &t.quality) {
            r.push(id.0.clone(), s, None);
            continue;
        }
        let want = match &t.expect {
            B3Expect::NotApplicable { .. } => {
                r.push(id.0.clone(), StopStatus::NotApplicable, None);
                continue;
            }
            B3Expect::Lands(l) => l,
        };
        let status = match tool_by.get(id) {
            None => StopStatus::Unknown,
            Some(got) if &got.landed == want => StopStatus::Pass,
            Some(_) => StopStatus::Fail,
        };
        r.push(id.0.clone(), status, None);
    }
    let known: BTreeSet<&(StopKey, Option<B3Kind>)> = truth_by.keys().collect();
    r.extra = tool_by.keys().filter(|k| !known.contains(k)).count() as u64;
    Ok(r)
}

/// Normalise one run's raw answers with its module map: absolute PCs to
/// module-relative frames.
pub fn normalize_b1(map: &ModuleMap, stop_pc: u64, hit: u32, frames: &[u64]) -> Result<B1Tool> {
    map.check()?;
    Ok(B1Tool {
        key: StopKey {
            at: map.frame(stop_pc),
            hit,
        },
        frames: frames.iter().map(|&a| map.frame(a)).collect(),
    })
}

/// A stop is `perturbed` when the debugger-free reference run does not have it
/// or recorded other frames or another SP there (RFC 4.3, same run plus
/// reference run). Only an `Audited` truth is changed; a conflict stays one.
pub fn mark_perturbed(reference: &[B1Truth], run: &mut [B1Truth]) {
    let by: BTreeMap<&StopKey, &B1Truth> = reference.iter().map(|t| (&t.key, t)).collect();
    for t in run.iter_mut() {
        if t.quality != Quality::Audited {
            continue;
        }
        let same = by
            .get(&t.key)
            .is_some_and(|r| r.frames == t.frames && r.sp == t.sp);
        if !same {
            t.quality = Quality::Perturbed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(module: &str, offset: u64) -> Frame {
        Frame {
            module: module.into(),
            offset,
        }
    }

    fn key(offset: u64, hit: u32) -> StopKey {
        StopKey {
            at: f("bin", offset),
            hit,
        }
    }

    fn cut() -> Cut {
        Cut {
            module: "bin".into(),
            main: Some((0x100, 0x200)),
        }
    }

    fn truth(frames: Vec<Frame>) -> B1Truth {
        B1Truth {
            key: key(0x10, 1),
            frames,
            sp: -64,
            quality: Quality::Audited,
        }
    }

    fn tool(frames: Vec<Frame>) -> B1Tool {
        B1Tool {
            key: key(0x10, 1),
            frames,
        }
    }

    fn stack() -> Vec<Frame> {
        vec![
            f("bin", 0x10),
            f("libc", 0x40),
            f("bin", 0x120),
            f("libc", 0x900),
        ]
    }

    #[test]
    fn the_cut_is_the_first_frame_in_main_or_the_outermost_in_the_binary() {
        assert_eq!(cut().depth(&stack()), Some(3));
        let no_main = Cut {
            module: "bin".into(),
            main: None,
        };
        assert_eq!(no_main.depth(&stack()), Some(3));
        let elsewhere = Cut {
            module: "bin".into(),
            main: Some((0x400, 0x500)),
        };
        // main is not on the stack: the outermost frame of the binary
        assert_eq!(elsewhere.depth(&stack()), Some(3));
        assert_eq!(cut().depth(&[f("libc", 1)]), None);
    }

    #[test]
    fn an_exact_backtrace_passes_and_frames_beyond_the_cut_are_not_compared() {
        let mut got = stack();
        got.truncate(3);
        got.push(f("libc", 0xdead)); // beyond the cut
        let r = score_b1(Workload::Measured, &cut(), &[truth(stack())], &[tool(got)]).unwrap();
        assert_eq!(r.tally.pass, 1);
        assert_eq!(r.tally.exact(), Some(1.0));
        assert_eq!(r.stops[0].prefix, Some((3, 3)));
    }

    #[test]
    fn a_short_or_wrong_backtrace_fails_with_its_correct_prefix() {
        let short = tool(stack()[..2].to_vec());
        let mut wrong = stack();
        wrong[1] = f("libc", 0x41);
        let rs = score_b1(Workload::Measured, &cut(), &[truth(stack())], &[short]).unwrap();
        assert_eq!((rs.tally.fail, rs.stops[0].prefix), (1, Some((2, 3))));
        let rw = score_b1(
            Workload::Measured,
            &cut(),
            &[truth(stack())],
            &[tool(wrong)],
        )
        .unwrap();
        assert_eq!((rw.tally.fail, rw.stops[0].prefix), (1, Some((1, 3))));
        assert_eq!(rw.prefix_rate(), Some(1.0 / 3.0));
    }

    #[test]
    fn an_unmapped_address_never_matches() {
        let map = ModuleMap {
            initial_sp: 0x7000,
            thumb: false,
            modules: vec![Module {
                name: "bin".into(),
                start: 0x400000,
                end: 0x401000,
            }],
        };
        assert_eq!(map.frame(0x400010), f("bin", 0x10));
        assert_eq!(map.frame(0x500010), f(UNMAPPED, 0x500010));
        assert_ne!(map.frame(0x500010), f("bin", 0x100010));
        assert_eq!(map.sp(0x6f00), -0x100);
    }

    #[test]
    fn the_thumb_bit_is_cleared_on_armv7_only() {
        let mut map = ModuleMap {
            initial_sp: 0,
            thumb: true,
            modules: vec![Module {
                name: "bin".into(),
                start: 0x10000,
                end: 0x20000,
            }],
        };
        assert_eq!(map.frame(0x10041), f("bin", 0x40));
        map.thumb = false;
        assert_eq!(map.frame(0x10041), f("bin", 0x41));
    }

    #[test]
    fn a_missing_answer_stays_in_the_denominator() {
        let r = score_b1(Workload::Measured, &cut(), &[truth(stack())], &[]).unwrap();
        assert_eq!(
            (r.tally.unknown, r.tally.scored(), r.tally.exact()),
            (1, 1, Some(0.0))
        );
        // nothing scored is no rate at all, never 1.0
        let r = score_b1(
            Workload::NotMeasured(NotMeasured::Threads),
            &cut(),
            &[truth(stack())],
            &[],
        )
        .unwrap();
        assert_eq!((r.tally.not_measured, r.tally.exact()), (1, None));
    }

    #[test]
    fn a_conflicting_or_perturbed_truth_is_never_the_tools_failure() {
        let mut conflict = truth(stack());
        conflict.quality = Quality::TruthConflict {
            reason: "return to 0x1".into(),
        };
        let mut perturbed = truth(stack());
        perturbed.key.hit = 2;
        perturbed.quality = Quality::Perturbed;
        let wrong = tool(vec![f("bin", 0x10)]);
        let mut wrong2 = wrong.clone();
        wrong2.key.hit = 2;
        let r = score_b1(
            Workload::Measured,
            &cut(),
            &[conflict, perturbed],
            &[wrong, wrong2],
        )
        .unwrap();
        assert_eq!(
            (r.tally.truth_conflict, r.tally.perturbed, r.tally.fail),
            (1, 1, 0)
        );
        assert_eq!(r.tally.exact(), None);
    }

    #[test]
    fn extra_and_duplicate_stops() {
        let mut other = tool(stack());
        other.key.hit = 9;
        let r = score_b1(
            Workload::Measured,
            &cut(),
            &[truth(stack())],
            &[tool(stack()), other],
        )
        .unwrap();
        assert_eq!((r.tally.pass, r.extra), (1, 1));
        assert!(score_b1(
            Workload::Measured,
            &cut(),
            &[truth(stack())],
            &[tool(stack()), tool(stack())]
        )
        .is_err());
        assert!(score_b1(
            Workload::Measured,
            &cut(),
            &[truth(stack()), truth(stack())],
            &[]
        )
        .is_err());
    }

    #[test]
    fn a_stop_whose_stack_has_no_frame_in_the_binary_is_not_applicable() {
        let t = truth(vec![f("libc", 1), f("libc", 2)]);
        let r = score_b1(Workload::Measured, &cut(), &[t], &[]).unwrap();
        assert_eq!((r.tally.not_applicable, r.tally.scored()), (1, 0));
        assert_eq!(r.prefix_depth, 0);
    }

    fn landing(offset: u64, sp: i64) -> Landing {
        Landing {
            at: f("bin", offset),
            sp,
        }
    }

    fn b3(kind: B3Kind, expect: B3Expect) -> B3Truth {
        B3Truth {
            key: key(0x10, 1),
            kind,
            expect,
            quality: Quality::Audited,
        }
    }

    #[test]
    fn step_and_finish_compare_the_landing_pc_and_sp() {
        let truth = [
            b3(B3Kind::StepOver, B3Expect::Lands(landing(0x15, -32))),
            b3(B3Kind::Finish, B3Expect::Lands(landing(0x90, -16))),
        ];
        let right = B3Tool {
            key: key(0x10, 1),
            kind: B3Kind::StepOver,
            landed: landing(0x15, -32),
        };
        // the right address with the wrong SP (a callee-popped argument not
        // accounted for) is wrong
        let wrong_sp = B3Tool {
            key: key(0x10, 1),
            kind: B3Kind::Finish,
            landed: landing(0x90, -20),
        };
        let r = score_b3(Workload::Measured, &truth, &[right, wrong_sp]).unwrap();
        assert_eq!((r.tally.pass, r.tally.fail), (1, 1));
        // the two kinds at one stop are different records, not duplicates
        assert_eq!(r.stops.len(), 2);
    }

    #[test]
    fn a_finish_out_of_an_activation_that_never_returns_is_not_applicable() {
        let truth = [b3(
            B3Kind::Finish,
            B3Expect::NotApplicable {
                reason: "longjmp".into(),
            },
        )];
        let r = score_b3(Workload::Measured, &truth, &[]).unwrap();
        assert_eq!(
            (r.tally.not_applicable, r.tally.unknown, r.tally.exact()),
            (1, 0, None)
        );
    }

    #[test]
    fn a_stop_the_reference_run_does_not_reproduce_is_perturbed() {
        let reference = vec![truth(stack())];
        let mut same = vec![truth(stack())];
        mark_perturbed(&reference, &mut same);
        assert_eq!(same[0].quality, Quality::Audited);

        let mut moved = vec![truth(stack())];
        moved[0].sp = -80;
        mark_perturbed(&reference, &mut moved);
        assert_eq!(moved[0].quality, Quality::Perturbed);

        let mut absent = vec![truth(stack())];
        absent[0].key.hit = 5;
        mark_perturbed(&reference, &mut absent);
        assert_eq!(absent[0].quality, Quality::Perturbed);

        // a conflict is not downgraded to a perturbation
        let mut conflict = vec![truth(stack())];
        conflict[0].quality = Quality::TruthConflict { reason: "x".into() };
        conflict[0].sp = -80;
        mark_perturbed(&reference, &mut conflict);
        assert!(matches!(conflict[0].quality, Quality::TruthConflict { .. }));
    }

    #[test]
    fn overlapping_modules_are_refused() {
        let map = ModuleMap {
            initial_sp: 0,
            thumb: false,
            modules: vec![
                Module {
                    name: "a".into(),
                    start: 0,
                    end: 10,
                },
                Module {
                    name: "b".into(),
                    start: 5,
                    end: 20,
                },
            ],
        };
        assert!(normalize_b1(&map, 1, 1, &[1]).is_err());
    }
}
