//! The data-flow (D1) and declared-type-layout (D2) diagnostics, base against
//! head, over many functions.
//!
//! D1 and D2 are experiments that compare *one explicitly supplied pair*: a
//! source and a tool's output (D1), a binary and a tool's claim about the layout
//! of its first pointer argument (D2). Nothing in them aggregates, and nothing
//! in them is a score. This module does not change that: it runs the same
//! `compare` functions on the base output and on the head output of each pair a
//! manifest lists, and says per pair whether the head found more or fewer of the
//! facts the source (or the DWARF) has, than the base did.
//!
//! * **It re-implements nothing.** The facts, their eligibility rules and
//!   their `unknown` / `not_applicable` states are the pilots' own. The
//!   definitions (with the hash of the pilot's source) are recorded, and a delta
//!   of a pilot that changed is a different delta.
//! * **Unknown is never a pass.** A pair measured on the base and unknown on the
//!   head (the output no longer parses, the evidence is gone) is a *regression of
//!   evidence*, like a type score that is lost; unknown to measured is an
//!   improvement. A pair that is not applicable is counted apart and never
//!   enters a verdict.
//! * **Every number stays a number of facts.** Recall and precision are compared
//!   as exact integer fractions of true and false positives; a metric that
//!   cannot be compared (no observed fact on a side) is not claimed either way.
//!   Nothing is combined with a CFG or a type score, and no composite exists.
//! * **It is a sample result.** The delta is marked `sample`; the publication
//!   gate refuses it. It adds no aggregate score to a pilot, no tool ranking and
//!   no row format: the pilots' JSON is unchanged.
//!
//! NON_SCORING: reads the pilots' reports, writes a view.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::metric_delta::{Counts, V};

pub const FORMAT: &str = "freshbench-diagnostics-delta/1";
pub const PAIRS_FORMAT: &str = "freshbench-diagnostics-pairs/1";
/// pairs in one manifest
const MAX_PAIRS: usize = 5000;

// ---- the manifest ---------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pairs {
    pub format: String,
    /// the tool the outputs are of (checked against the dashboard's diff)
    #[serde(default)]
    pub tool: Option<String>,
    pub pairs: Vec<Pair>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    /// what the pair is called on the page (a function, a build): unique
    pub id: String,
    #[serde(default)]
    pub data_flow: Option<DataFlowPair>,
    #[serde(default)]
    pub type_layout: Option<LayoutPair>,
    #[serde(default)]
    pub semantic: Option<SemanticPair>,
    #[serde(default)]
    pub readability: Option<ReadabilityPair>,
}

/// Readability of the C a tool printed, against the source function of the
/// same name (`crate::readability`): a source file (a translation unit) and
/// the base and head output of the function; a null output is no output.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadabilityPair {
    pub source: PathBuf,
    pub function: String,
    #[serde(default)]
    pub base: Option<PathBuf>,
    #[serde(default)]
    pub head: Option<PathBuf>,
}

/// D5: one function of an unstripped ELF (its DWARF says the signature) and the
/// output of the base and of the head, compiled exactly as printed with `gcc`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticPair {
    pub binary: PathBuf,
    pub function: String,
    /// the C++ rules of the verifier (a C++ function of the same machine-state model)
    #[serde(default)]
    pub cpp: bool,
    /// an absolute path; the default is `/usr/bin/gcc`
    #[serde(default)]
    pub gcc: Option<PathBuf>,
    #[serde(default)]
    pub base: Option<PathBuf>,
    #[serde(default)]
    pub head: Option<PathBuf>,
}

/// D1: one isolated source definition and the output of the base and the head
/// (a path, or null for "the tool produced none").
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataFlowPair {
    pub source: PathBuf,
    #[serde(default)]
    pub base: Option<PathBuf>,
    #[serde(default)]
    pub head: Option<PathBuf>,
}

/// D2: an unstripped ELF and the entry of a function, with the output and the
/// layout claim (the pilot's evidence file) of the base and of the head.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutPair {
    pub binary: PathBuf,
    pub entry: u64,
    pub base: Output,
    pub head: Output,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    #[serde(default)]
    pub output: Option<PathBuf>,
    #[serde(default)]
    pub evidence: Option<PathBuf>,
}

// ---- the delta ------------------------------------------------------------

/// What one side found of the facts of a pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    pub found: usize,
    pub extra: usize,
    pub missed: usize,
}

impl Tally {
    /// facts the truth has
    pub fn truth(&self) -> usize {
        self.found + self.missed
    }
    /// facts the output claims
    pub fn observed(&self) -> usize {
        self.found + self.extra
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    /// the pilot's own state: measured, unknown, not_applicable, not_measured
    pub status: String,
    /// why it is not measured, in the pilot's words
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_sha256: Option<String>,
    /// fact set -> what was found (measured pairs only)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tallies: BTreeMap<String, Tally>,
    /// D2: the declared total size agrees
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_match: Option<bool>,
    /// D5: the counterexample, in words (the inputs and what each side returned)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PairDelta {
    pub id: String,
    pub base: Side,
    pub head: Side,
    /// the worst verdict over the metrics
    pub verdict: V,
    /// regressed on one metric and improved on another
    pub mixed: bool,
    /// every metric that did not stay unchanged
    pub metrics: BTreeMap<String, V>,
    /// the pilot could not run on the pair (an unreadable ELF): not a tool result
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// the pilot's definition and the hash of its source
    pub definition: String,
    /// pairs the pilot can judge (their source or DWARF is eligible)
    pub compared: usize,
    /// pairs outside the pilot's closed fragment: never in a verdict
    pub not_applicable: usize,
    /// pairs the pilot could not run on
    pub errors: usize,
    /// metric -> row counts of its verdicts
    pub metrics: BTreeMap<String, Counts>,
    /// D5 only: what the verifier decided for every pair it judged, on each side
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcomes: Option<Outcomes>,
    /// pairs with a metric that did not stay unchanged, worst first
    pub pairs: Vec<PairDelta>,
}

/// What the D5 verifier decided over the pairs it judged. `unknown` is every
/// pair that was eligible and not decided (no output, an output that does not
/// compile or is outside the fragment, a proof the normal form could not make):
/// it stays in every denominator and is never counted as either answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decided {
    pub equivalent: usize,
    pub different: usize,
    pub unknown: usize,
}

impl Decided {
    /// pairs the verifier could have decided
    pub fn eligible(&self) -> usize {
        self.equivalent + self.different + self.unknown
    }
    /// pairs with an answer, either one
    pub fn decided(&self) -> usize {
        self.equivalent + self.different
    }
    fn add(&mut self, status: &str) {
        match status {
            "equivalent" => self.equivalent += 1,
            "different" => self.different += 1,
            _ => self.unknown += 1,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcomes {
    pub base: Decided,
    pub head: Decided,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsDelta {
    pub format: String,
    /// always true: a sample result, never published
    pub sample: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_flow: Option<Track>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_layout: Option<Track>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic: Option<Track>,
    /// readability counts: diagnostics in their own words (less, more), never a
    /// verdict and never a score
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readability: Option<crate::readability::Track>,
}

// ---- judging ---------------------------------------------------------------

/// Higher is better; equal is unchanged.
fn up_is_better(b: bool, h: bool) -> V {
    match (b, h) {
        (false, true) => V::Improved,
        (true, false) => V::Regressed,
        _ => V::Unchanged,
    }
}

/// Recall: the facts of the truth are the same on both sides, so it is the
/// number found that is compared. A pair whose truth differs is not comparable.
pub fn recall_verdict(b: &Tally, h: &Tally) -> V {
    if b.truth() != h.truth() {
        return V::Unmeasured;
    }
    match h.found.cmp(&b.found) {
        std::cmp::Ordering::Greater => V::Improved,
        std::cmp::Ordering::Less => V::Regressed,
        std::cmp::Ordering::Equal => V::Unchanged,
    }
}

/// Precision, as the exact fractions `found / observed` (cross-multiplied, no
/// float). With no observed fact on a side it is undefined and not claimed.
pub fn precision_verdict(b: &Tally, h: &Tally) -> V {
    if b.observed() == 0 || h.observed() == 0 {
        return V::Unmeasured;
    }
    let l = h.found as u128 * b.observed() as u128;
    let r = b.found as u128 * h.observed() as u128;
    match l.cmp(&r) {
        std::cmp::Ordering::Greater => V::Improved,
        std::cmp::Ordering::Less => V::Regressed,
        std::cmp::Ordering::Equal => V::Unchanged,
    }
}

/// What became of the evidence itself: a pair that was measured and is now
/// unknown lost what the head's output used to show.
pub fn evidence_verdict(b: &str, h: &str) -> V {
    match (b, h) {
        (x, y) if x == y => V::Unchanged,
        ("measured", "unknown") => V::Regressed,
        ("unknown", "measured") => V::Improved,
        _ => V::Unmeasured,
    }
}

/// The verdicts of one pair, every metric apart, and the metrics' own names.
pub fn judge(b: &Side, h: &Side) -> BTreeMap<String, V> {
    let mut m = BTreeMap::new();
    m.insert(
        "evidence".to_string(),
        evidence_verdict(&b.status, &h.status),
    );
    if b.status == "measured" && h.status == "measured" {
        let names: BTreeSet<&String> = b.tallies.keys().chain(h.tallies.keys()).collect();
        for n in names {
            match (b.tallies.get(n), h.tallies.get(n)) {
                (Some(x), Some(y)) => {
                    m.insert(format!("{n}.recall"), recall_verdict(x, y));
                    m.insert(format!("{n}.precision"), precision_verdict(x, y));
                }
                _ => {
                    m.insert(format!("{n}.recall"), V::Unmeasured);
                }
            }
        }
        if let (Some(x), Some(y)) = (b.size_match, h.size_match) {
            m.insert("total_size".to_string(), up_is_better(x, y));
        }
    }
    m
}

/// What became of one function's D5 answer. A counterexample is the one proof
/// of a fault there is, so a function that gains one regressed whatever it was
/// before; one that loses a proof of agreement without gaining a counterexample
/// is unproven, not wrong; and a counterexample that goes away without a proof
/// in its place claims nothing.
pub fn semantic_verdict(b: &str, h: &str) -> V {
    match (b, h) {
        (x, y) if x == y => V::Unchanged,
        ("equivalent" | "unknown", "different") => V::Regressed,
        ("different" | "unknown", "equivalent") => V::Improved,
        ("equivalent", "unknown") => V::Uncertain,
        _ => V::Unmeasured,
    }
}

/// The verdicts of one D5 pair: one metric, the answer itself.
pub fn judge_semantic(b: &Side, h: &Side) -> BTreeMap<String, V> {
    BTreeMap::from([(
        "equivalence".to_string(),
        semantic_verdict(&b.status, &h.status),
    )])
}

// ---- running the pilots -----------------------------------------------------

fn tally(c: &crate::data_flow::Counts) -> Tally {
    Tally {
        found: c.true_positive,
        extra: c.false_positive,
        missed: c.false_negative,
    }
}

fn data_flow_side(source: &str, output: Option<&str>) -> (Side, String) {
    let r = crate::data_flow::compare(source, output);
    let mut tallies = BTreeMap::new();
    if let Some(c) = &r.input_dependencies {
        tallies.insert("input_dependencies".to_string(), tally(c));
    }
    if let Some(c) = &r.operator_subexpressions {
        tallies.insert("operator_subexpressions".to_string(), tally(c));
    }
    (
        Side {
            status: r.status.to_string(),
            reason: r.reason.map(str::to_string),
            output_sha256: r.output_sha256,
            tallies,
            size_match: None,
            detail: None,
        },
        r.definition,
    )
}

fn layout_side(
    binary: &[u8],
    entry: u64,
    output: Option<&str>,
    evidence: Option<&[u8]>,
) -> Result<(Side, String)> {
    let r = crate::type_layout::compare(binary, entry, output, evidence)?;
    let mut tallies = BTreeMap::new();
    if let (Some(f), Some(e), Some(m)) = (r.true_positive, r.false_positive, r.false_negative) {
        tallies.insert(
            "layout_fields".to_string(),
            Tally {
                found: f,
                extra: e,
                missed: m,
            },
        );
    }
    Ok((
        Side {
            status: r.status.to_string(),
            reason: r.reason.map(str::to_string),
            output_sha256: r.code_sha256,
            tallies,
            size_match: r.total_size_match,
            detail: None,
        },
        r.definition,
    ))
}

fn semantic_side(
    binary: &[u8],
    function: &str,
    output: Option<&str>,
    gcc: &Path,
    cpp: bool,
) -> Result<(Side, String)> {
    let r = if cpp {
        crate::semantic_equivalence::verify_cpp(binary, function, output, gcc)?
    } else {
        crate::semantic_equivalence::verify(binary, function, output, gcc)?
    };
    Ok((
        Side {
            status: r.status.to_string(),
            reason: r.reason.map(str::to_string),
            output_sha256: r.output_sha256,
            tallies: BTreeMap::new(),
            size_match: None,
            detail: r.witness.map(|w| {
                format!(
                    "inputs {:?}: the original returns {}, the output {}",
                    w.inputs, w.original_return, w.recompiled_return
                )
            }),
        },
        r.definition,
    ))
}

fn read_text(dir: &Path, p: &Option<PathBuf>) -> Result<Option<String>> {
    p.as_ref()
        .map(|p| {
            let p = dir.join(p);
            std::fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))
        })
        .transpose()
}

fn read_bytes(dir: &Path, p: &Option<PathBuf>) -> Result<Option<Vec<u8>>> {
    p.as_ref()
        .map(|p| {
            let p = dir.join(p);
            std::fs::read(&p).with_context(|| format!("read {}", p.display()))
        })
        .transpose()
}

fn finish_pair(id: &str, base: Side, head: Side, error: Option<String>) -> PairDelta {
    let all = judge(&base, &head);
    package(id, base, head, error, all)
}

fn finish_semantic(id: &str, base: Side, head: Side, error: Option<String>) -> PairDelta {
    let all = judge_semantic(&base, &head);
    package(id, base, head, error, all)
}

fn package(
    id: &str,
    base: Side,
    head: Side,
    error: Option<String>,
    all: BTreeMap<String, V>,
) -> PairDelta {
    // what a pair "did" is what was decided: a metric with no claim (nothing
    // observed to take a precision of) is counted in the metric's row of the
    // table and is not a verdict of the pair
    let metrics: BTreeMap<String, V> = all
        .into_iter()
        .filter(|(_, v)| matches!(v, V::Regressed | V::Improved | V::Uncertain))
        .collect();
    let has = |v: V| metrics.values().any(|x| *x == v);
    let (reg, imp) = (has(V::Regressed), has(V::Improved));
    PairDelta {
        id: id.to_string(),
        base,
        head,
        verdict: metrics.values().copied().min().unwrap_or(V::Unchanged),
        mixed: reg && imp,
        metrics,
        error,
    }
}

/// Fold judged pairs into a track: the counts per metric, and the pairs that
/// moved, worst first.
fn fold(definition: String, judged: Vec<(PairDelta, BTreeMap<String, V>)>, na: usize) -> Track {
    let mut t = Track {
        definition,
        not_applicable: na,
        ..Track::default()
    };
    for (p, all) in judged {
        t.compared += 1;
        t.errors += p.error.is_some() as usize;
        for (name, v) in all {
            t.metrics.entry(name).or_default().add(v);
        }
        if !p.metrics.is_empty() || p.error.is_some() || p.base.status != p.head.status {
            t.pairs.push(p);
        }
    }
    for c in t.metrics.values_mut() {
        *c = std::mem::take(c).finish();
    }
    t.pairs
        .sort_by(|a, b| (a.verdict, &a.id).cmp(&(b.verdict, &b.id)));
    t
}

/// Read a manifest and run both pilots on every pair of it.
pub fn compute(manifest: &Path) -> Result<DiagnosticsDelta> {
    let dir = manifest.parent().unwrap_or(Path::new("."));
    let m: Pairs = serde_json::from_slice(
        &std::fs::read(manifest).with_context(|| format!("read {}", manifest.display()))?,
    )
    .with_context(|| format!("{}: not a diagnostics pairs file", manifest.display()))?;
    ensure!(
        m.format == PAIRS_FORMAT,
        "{}: format {} is not {PAIRS_FORMAT}",
        manifest.display(),
        m.format
    );
    ensure!(!m.pairs.is_empty(), "the manifest lists no pair");
    ensure!(m.pairs.len() <= MAX_PAIRS, "more than {MAX_PAIRS} pairs");
    let mut ids = BTreeSet::new();
    for p in &m.pairs {
        ensure!(
            !p.id.trim().is_empty() && p.id.chars().count() <= 200,
            "a pair needs an id of 1 to 200 characters"
        );
        ensure!(ids.insert(p.id.as_str()), "pair {} is there twice", p.id);
        ensure!(
            p.data_flow.is_some()
                || p.type_layout.is_some()
                || p.semantic.is_some()
                || p.readability.is_some(),
            "pair {} has none of data_flow, type_layout, semantic and readability",
            p.id
        );
    }

    let mut flow: Vec<(PairDelta, BTreeMap<String, V>)> = Vec::new();
    let (mut flow_def, mut flow_na) = (String::new(), 0usize);
    let mut layout: Vec<(PairDelta, BTreeMap<String, V>)> = Vec::new();
    let (mut layout_def, mut layout_na) = (String::new(), 0usize);
    let mut sem: Vec<(PairDelta, BTreeMap<String, V>)> = Vec::new();
    let (mut sem_def, mut sem_na) = (String::new(), 0usize);
    let mut outcomes = Outcomes::default();
    let mut read: Vec<(String, Option<crate::readability::Measured>)> = Vec::new();
    let mut binaries: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();

    for p in &m.pairs {
        if let Some(d) = &p.data_flow {
            let src = dir.join(&d.source);
            let source = std::fs::read_to_string(&src)
                .with_context(|| format!("pair {}: read {}", p.id, src.display()))?;
            let (bo, ho) = (
                read_text(dir, &d.base).with_context(|| format!("pair {}", p.id))?,
                read_text(dir, &d.head).with_context(|| format!("pair {}", p.id))?,
            );
            let (b, def) = data_flow_side(&source, bo.as_deref());
            let (h, _) = data_flow_side(&source, ho.as_deref());
            flow_def = def;
            if b.status == "not_applicable" {
                flow_na += 1;
            } else {
                let pd = finish_pair(&p.id, b, h, None);
                let all = judge(&pd.base, &pd.head);
                flow.push((pd, all));
            }
        }
        if let Some(d) = &p.type_layout {
            let path = dir.join(&d.binary);
            if !binaries.contains_key(&path) {
                let bytes = std::fs::read(&path)
                    .with_context(|| format!("pair {}: read {}", p.id, path.display()))?;
                binaries.insert(path.clone(), bytes);
            }
            let data = &binaries[&path];
            let side = |o: &Output| -> Result<Result<(Side, String)>> {
                let out = read_text(dir, &o.output)?;
                let ev = read_bytes(dir, &o.evidence)?;
                Ok(layout_side(data, d.entry, out.as_deref(), ev.as_deref()))
            };
            let (b, h) = (
                side(&d.base).with_context(|| format!("pair {}", p.id))?,
                side(&d.head).with_context(|| format!("pair {}", p.id))?,
            );
            match (b, h) {
                (Ok((b, def)), Ok((h, _))) => {
                    layout_def = def;
                    if b.status == "not_applicable" {
                        layout_na += 1;
                    } else {
                        let pd = finish_pair(&p.id, b, h, None);
                        let all = judge(&pd.base, &pd.head);
                        layout.push((pd, all));
                    }
                }
                (b, h) => {
                    // the pilot could not read the binary: not a tool's result
                    let why = [b.err(), h.err()]
                        .into_iter()
                        .flatten()
                        .map(|e| format!("{e:#}"))
                        .next()
                        .unwrap_or_default();
                    let empty = Side {
                        status: "not_measured".into(),
                        reason: Some("pilot_error".into()),
                        output_sha256: None,
                        tallies: BTreeMap::new(),
                        size_match: None,
                        detail: None,
                    };
                    let mut pd = finish_pair(&p.id, empty.clone(), empty, Some(why));
                    pd.verdict = V::Unmeasured;
                    let all = BTreeMap::from([("evidence".to_string(), V::Unmeasured)]);
                    layout.push((pd, all));
                }
            }
        }
        if let Some(d) = &p.readability {
            let src = dir.join(&d.source);
            let source = std::fs::read_to_string(&src)
                .with_context(|| format!("pair {}: read {}", p.id, src.display()))?;
            let (bo, ho) = (
                read_text(dir, &d.base).with_context(|| format!("pair {}", p.id))?,
                read_text(dir, &d.head).with_context(|| format!("pair {}", p.id))?,
            );
            read.push((
                p.id.clone(),
                crate::readability::measure(&source, &d.function, bo.as_deref(), ho.as_deref()),
            ));
        }
        if let Some(d) = &p.semantic {
            let path = dir.join(&d.binary);
            if !binaries.contains_key(&path) {
                let bytes = std::fs::read(&path)
                    .with_context(|| format!("pair {}: read {}", p.id, path.display()))?;
                binaries.insert(path.clone(), bytes);
            }
            let data = &binaries[&path];
            let gcc = d
                .gcc
                .clone()
                .unwrap_or_else(|| PathBuf::from("/usr/bin/gcc"));
            let side = |o: &Option<PathBuf>| -> Result<Result<(Side, String)>> {
                let out = read_text(dir, o)?;
                Ok(semantic_side(
                    data,
                    &d.function,
                    out.as_deref(),
                    &gcc,
                    d.cpp,
                ))
            };
            let (b, h) = (
                side(&d.base).with_context(|| format!("pair {}", p.id))?,
                side(&d.head).with_context(|| format!("pair {}", p.id))?,
            );
            match (b, h) {
                (Ok((b, def)), Ok((h, _))) => {
                    sem_def = def;
                    if b.status == "not_applicable" {
                        sem_na += 1;
                    } else {
                        outcomes.base.add(&b.status);
                        outcomes.head.add(&h.status);
                        let pd = finish_semantic(&p.id, b, h, None);
                        let all = judge_semantic(&pd.base, &pd.head);
                        sem.push((pd, all));
                    }
                }
                (b, h) => {
                    // the verifier could not run (no compiler, an unreadable ELF)
                    let why = [b.err(), h.err()]
                        .into_iter()
                        .flatten()
                        .map(|e| format!("{e:#}"))
                        .next()
                        .unwrap_or_default();
                    let empty = Side {
                        status: "not_measured".into(),
                        reason: Some("pilot_error".into()),
                        output_sha256: None,
                        tallies: BTreeMap::new(),
                        size_match: None,
                        detail: None,
                    };
                    let mut pd = finish_semantic(&p.id, empty.clone(), empty, Some(why));
                    pd.verdict = V::Unmeasured;
                    let all = BTreeMap::from([("equivalence".to_string(), V::Unmeasured)]);
                    sem.push((pd, all));
                }
            }
        }
    }
    let track = |def: String, j: Vec<(PairDelta, BTreeMap<String, V>)>, na: usize| {
        (!j.is_empty() || na > 0).then(|| fold(def, j, na))
    };
    let delta = DiagnosticsDelta {
        format: FORMAT.to_string(),
        sample: true,
        tool: m.tool,
        data_flow: track(flow_def, flow, flow_na),
        type_layout: track(layout_def, layout, layout_na),
        semantic: track(sem_def, sem, sem_na).map(|mut t| {
            t.outcomes = Some(outcomes);
            t
        }),
        readability: (!read.is_empty()).then(|| crate::readability::fold(read)),
    };
    if delta.data_flow.is_none()
        && delta.type_layout.is_none()
        && delta.semantic.is_none()
        && delta.readability.is_none()
    {
        bail!("no pair could be judged");
    }
    Ok(delta)
}

pub fn read(path: &Path) -> Result<DiagnosticsDelta> {
    let d: DiagnosticsDelta = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("{}: not a diagnostics delta", path.display()))?;
    ensure!(
        d.format == FORMAT,
        "{}: format {} is not {FORMAT}",
        path.display(),
        d.format
    );
    ensure!(d.sample, "{}: not a sample result", path.display());
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(found: usize, extra: usize, missed: usize) -> Tally {
        Tally {
            found,
            extra,
            missed,
        }
    }

    #[test]
    fn recall_compares_what_was_found_and_nothing_else_when_the_truth_is_the_same() {
        assert_eq!(recall_verdict(&t(3, 0, 1), &t(1, 0, 3)), V::Regressed);
        assert_eq!(recall_verdict(&t(1, 5, 3), &t(3, 0, 1)), V::Improved);
        assert_eq!(recall_verdict(&t(2, 0, 2), &t(2, 9, 2)), V::Unchanged);
        assert_eq!(recall_verdict(&t(2, 0, 2), &t(2, 0, 3)), V::Unmeasured);
    }

    #[test]
    fn precision_is_an_exact_fraction_not_a_float() {
        // 1/3 against 2/6: the same fraction
        assert_eq!(precision_verdict(&t(1, 2, 0), &t(2, 4, 0)), V::Unchanged);
        // 2/3 against 3/5
        assert_eq!(precision_verdict(&t(2, 1, 0), &t(3, 2, 0)), V::Regressed);
        assert_eq!(precision_verdict(&t(3, 2, 0), &t(2, 1, 0)), V::Improved);
        // nothing observed: no claim either way
        assert_eq!(precision_verdict(&t(0, 0, 4), &t(1, 1, 3)), V::Unmeasured);
    }

    #[test]
    fn measured_to_unknown_is_a_lost_evidence_never_a_pass() {
        assert_eq!(evidence_verdict("measured", "unknown"), V::Regressed);
        assert_eq!(evidence_verdict("unknown", "measured"), V::Improved);
        assert_eq!(evidence_verdict("unknown", "unknown"), V::Unchanged);
        assert_eq!(evidence_verdict("measured", "not_measured"), V::Unmeasured);
    }

    fn flow(source: &str, out: Option<&str>) -> Side {
        data_flow_side(source, out).0
    }

    const SRC: &str = "unsigned int f(unsigned int a,unsigned int b){return a+b;}";

    #[test]
    fn the_pilots_own_facts_are_compared_and_a_lost_output_is_a_regression() {
        let good = flow(
            SRC,
            Some("unsigned int g(unsigned int x,unsigned int y){return y+x;}"),
        );
        let worse = flow(
            SRC,
            Some("unsigned int g(unsigned int x,unsigned int y){return x;}"),
        );
        let none = flow(SRC, None);
        assert_eq!(good.status, "measured");
        let m = judge(&good, &worse);
        assert_eq!(m["input_dependencies.recall"], V::Regressed);
        assert_eq!(m["operator_subexpressions.recall"], V::Regressed);
        let lost = judge(&good, &none);
        assert_eq!(lost["evidence"], V::Regressed);
        assert!(
            !lost.contains_key("input_dependencies.recall"),
            "an unknown output is not compared fact by fact"
        );
        let same = judge(&good, &good);
        assert!(same.values().all(|v| *v == V::Unchanged));
    }

    #[test]
    fn a_function_outside_the_fragment_is_not_applicable_and_never_in_a_verdict() {
        let s = flow("int f(int a){return a>>1;}", Some(SRC));
        assert_eq!(s.status, "not_applicable");
    }

    #[test]
    fn a_pair_that_improved_one_fact_set_and_lost_another_is_mixed_and_regressed() {
        let side = |inputs: Tally, ops: Tally| Side {
            status: "measured".into(),
            reason: None,
            output_sha256: None,
            tallies: BTreeMap::from([
                ("input_dependencies".to_string(), inputs),
                ("operator_subexpressions".to_string(), ops),
            ]),
            size_match: None,
            detail: None,
        };
        let b = side(t(1, 0, 1), t(2, 0, 0));
        let h = side(t(2, 0, 0), t(1, 0, 1));
        let p = finish_pair("p", b, h, None);
        assert_eq!(p.metrics["input_dependencies.recall"], V::Improved);
        assert_eq!(p.metrics["operator_subexpressions.recall"], V::Regressed);
        assert!(p.mixed, "both are said, never netted");
        assert_eq!(p.verdict, V::Regressed, "the worse one names the pair");
    }

    #[test]
    fn a_metric_with_no_claim_is_counted_but_is_not_a_verdict_of_the_pair() {
        // base observes nothing of the operators, head observes one that is wrong
        let b = flow(
            SRC,
            Some("unsigned int g(unsigned int x,unsigned int y){return x;}"),
        );
        let h = flow(
            SRC,
            Some("unsigned int g(unsigned int x,unsigned int y){return x*y;}"),
        );
        let all = judge(&b, &h);
        assert_eq!(all["operator_subexpressions.precision"], V::Unmeasured);
        let p = finish_pair("p", b, h, None);
        assert!(!p.metrics.contains_key("operator_subexpressions.precision"));
        assert_eq!(p.metrics["input_dependencies.recall"], V::Improved);
        assert_eq!(p.verdict, V::Improved);
        assert!(!p.mixed);
    }

    #[test]
    fn a_total_size_that_stopped_agreeing_is_a_regression_of_its_own() {
        let side = |ok: bool| Side {
            status: "measured".into(),
            reason: None,
            output_sha256: None,
            tallies: BTreeMap::from([("layout_fields".to_string(), t(2, 0, 0))]),
            size_match: Some(ok),
            detail: None,
        };
        let m = judge(&side(true), &side(false));
        assert_eq!(m["total_size"], V::Regressed);
        assert_eq!(m["layout_fields.recall"], V::Unchanged);
        assert_eq!(judge(&side(false), &side(true))["total_size"], V::Improved);
    }

    #[test]
    fn a_counterexample_is_the_one_proof_of_a_fault_and_a_lost_proof_is_only_unproven() {
        let v = semantic_verdict;
        assert_eq!(v("equivalent", "different"), V::Regressed);
        assert_eq!(v("unknown", "different"), V::Regressed);
        assert_eq!(v("different", "equivalent"), V::Improved);
        assert_eq!(v("unknown", "equivalent"), V::Improved);
        // a proof that is gone is not a fault found
        assert_eq!(v("equivalent", "unknown"), V::Uncertain);
        // a counterexample that is gone proved nothing in its place
        assert_eq!(v("different", "unknown"), V::Unmeasured);
        for s in ["equivalent", "different", "unknown"] {
            assert_eq!(v(s, s), V::Unchanged);
        }
        // anything else is not a claim
        assert_eq!(v("equivalent", "not_measured"), V::Unmeasured);
    }

    #[test]
    fn the_shares_keep_unknown_in_the_denominator() {
        let mut d = Decided::default();
        for s in [
            "equivalent",
            "equivalent",
            "different",
            "unknown",
            "compile_failed",
        ] {
            d.add(s);
        }
        assert_eq!((d.equivalent, d.different, d.unknown), (2, 1, 2));
        assert_eq!((d.eligible(), d.decided()), (5, 3));
    }

    #[test]
    fn a_binary_the_pilot_cannot_read_is_an_error_of_the_pair_not_a_tool_result() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("not-an-elf"), b"hello").unwrap();
        std::fs::write(
            dir.path().join("pairs.json"),
            serde_json::to_vec(&serde_json::json!({
                "format": PAIRS_FORMAT,
                "pairs": [{"id": "p", "type_layout": {
                    "binary": "not-an-elf", "entry": 16, "base": {}, "head": {}}}]
            }))
            .unwrap(),
        )
        .unwrap();
        let d = compute(&dir.path().join("pairs.json")).unwrap();
        let t = d.type_layout.unwrap();
        assert_eq!((t.compared, t.errors), (1, 1));
        assert!(t.pairs[0].error.is_some());
        assert_eq!(t.pairs[0].verdict, V::Unmeasured);
        assert_eq!(t.metrics["evidence"].unmeasured, 1);
        assert_eq!(t.metrics["evidence"].regressed, 0, "nothing the tool did");
    }

    #[test]
    fn a_function_without_declared_c_layout_is_not_applicable() {
        // a Go image has no C layout truth: outside the C pilot's fragment
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("f.elf"),
            crate::type_layout::fixtures::go("Go cmd/compile go1.22", false),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("pairs.json"),
            serde_json::to_vec(&serde_json::json!({
                "format": PAIRS_FORMAT,
                "pairs": [{"id": "p", "type_layout": {
                    "binary": "f.elf", "entry": crate::type_layout::fixtures::ENTRY,
                    "base": {}, "head": {}}}]
            }))
            .unwrap(),
        )
        .unwrap();
        let t = compute(&dir.path().join("pairs.json"))
            .unwrap()
            .type_layout
            .unwrap();
        assert_eq!((t.compared, t.not_applicable), (0, 1));
    }
}
