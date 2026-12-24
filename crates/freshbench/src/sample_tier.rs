//! Sample tiers: smaller, tool-blind subsets derived from the pinned sample
//! set, for the inner loop of a developer.
//!
//! | tier  | what                                  | size (M1)      | use |
//! |-------|---------------------------------------|----------------|-----|
//! | L0    | unit tests and fixtures               | seconds        | every save |
//! | L1    | **micro** (this module)               | ~80 rows       | every change |
//! | L2    | the pinned sample (`sample.jsonl`)    | 910 rows       | before a PR |
//! | L3    | rotating sample (`sample_rotation`)   | per period     | catches overfitting to L2 |
//! | L4    | holdout (`sample_rotation`, private)  | kept private   | release check only |
//! | L5    | the full corpus                       | the leaderboard| publication |
//!
//! Rule `micro-v1` (derived from the sample file, never from a tool):
//!
//! 1. [`MICRO_BUILDS`] of the parent's builds are chosen greedily. A build's
//!    facets are its architecture, compiler, optimisation level and project;
//!    a facet is worth 1/(1 + chosen builds that already have it), so a new
//!    one counts most and a balanced choice beats a repeat of the commonest.
//!    The build with the most points is taken, ties broken by the smallest
//!    sha256(`micro-v1/build/<build>`).
//! 2. In a chosen build, each size band keeps [`MICRO_QUOTA`] rows, the ones
//!    with the smallest sha256(`micro-v1/row/<build>/<project>/<source>/<name>`).
//!
//! A micro file is a sample file: same row type, same rule name as its parent
//! (the scorer and the truth are the parent's), and the same validation. Its
//! header says so in `tier`, which also pins the parent file by hash, so a
//! micro file that is not the derivation of the sample it names is detected
//! by [`check_against_parent`]. The two counts that come from the clone audit
//! of the whole sample (`distinct_functions_after_clone_dedup`,
//! `unbanded_functions`) are 0 in a tier: the audit is not read again.
//!
//! The ranking of a micro run is a smoke signal, not a measurement: with
//! ~80 rows a per-band or per-arch difference is mostly noise. It is never
//! published (the sample marker applies as for any sample run), and a gate
//! that must hold is run on the full sample.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::bands::BANDS;
use crate::manifest::sha256_bytes;
use crate::sample::{Header, Sample, SampleRow};

/// Name of the micro tier rule.
pub const MICRO: &str = "micro-v1";
/// Builds a micro sample covers.
pub const MICRO_BUILDS: usize = 8;
/// Rows kept per size band in a chosen build, in `bands::BANDS` order.
pub const MICRO_QUOTA: [usize; 6] = [1, 2, 3, 2, 1, 1];

/// What a derived sample file says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tier {
    /// the tier rule, `micro-v1`
    pub rule: String,
    /// rule of the sample file this one was derived from
    pub parent_rule: String,
    /// sha256 of that file's text
    pub parent_sha256: String,
    pub parent_rows: usize,
    /// rows kept per size band
    pub quota: BTreeMap<String, usize>,
}

fn h(s: String) -> String {
    sha256_bytes(s.as_bytes())
}

/// The micro subset of `parent`, whose file text is `parent_text` (it pins the
/// parent). A parent that is itself a tier is refused: tiers do not stack.
pub fn micro(parent: &Sample, parent_text: &str) -> Result<Sample> {
    ensure!(
        parent.header.tier.is_none(),
        "{} is already a tier; derive from the pinned sample",
        parent.header.rule
    );
    ensure!(
        parent.header.derivation.is_none(),
        "{} is a rotating sample or a holdout; the micro tier is derived from the pinned sample",
        parent.header.rule
    );
    let rule = &parent.header.rule;
    let mut by_build: BTreeMap<String, Vec<&SampleRow>> = BTreeMap::new();
    for r in &parent.rows {
        by_build.entry(r.build()).or_default().push(r);
    }
    ensure!(
        by_build.len() >= MICRO_BUILDS,
        "the sample has {} builds, fewer than the {MICRO_BUILDS} a micro sample needs",
        by_build.len()
    );
    let chosen = choose_builds(&by_build);

    let mut rows: Vec<SampleRow> = Vec::new();
    for b in &chosen {
        for (band, quota) in BANDS.iter().map(|b| b.0).zip(MICRO_QUOTA) {
            let mut in_band: Vec<&&SampleRow> =
                by_build[b].iter().filter(|r| r.band == band).collect();
            in_band.sort_by_key(|r| {
                (
                    h(format!(
                        "{MICRO}/row/{b}/{}/{}/{}",
                        r.project, r.source, r.function
                    )),
                    r.key(),
                )
            });
            rows.extend(in_band.into_iter().take(quota).map(|r| (*r).clone()));
        }
    }
    rows.sort_by_key(|r| r.key());

    let header = Header {
        rule: rule.clone(),
        builds: chosen.len(),
        binaries: rows
            .iter()
            .map(|r| (r.build(), &r.project, &r.binary))
            .collect::<BTreeSet<_>>()
            .len(),
        projects: rows
            .iter()
            .map(|r| &r.project)
            .collect::<BTreeSet<_>>()
            .len(),
        rows: rows.len(),
        distinct_functions: rows
            .iter()
            .map(|r| (&r.project, &r.source, &r.function))
            .collect::<BTreeSet<_>>()
            .len(),
        distinct_functions_after_clone_dedup: 0,
        unbanded_functions: 0,
        stratified: None,
        tier: Some(Tier {
            rule: MICRO.into(),
            parent_rule: rule.clone(),
            parent_sha256: sha256_bytes(parent_text.as_bytes()),
            parent_rows: parent.rows.len(),
            quota: BANDS
                .iter()
                .zip(MICRO_QUOTA)
                .map(|(b, q)| (b.0.to_string(), q))
                .collect(),
        }),
        ..parent.header.clone()
    };
    let s = Sample { header, rows };
    s.validate()?;
    Ok(s)
}

/// The greedy coverage choice of rule `micro-v1` step 1.
fn choose_builds(by_build: &BTreeMap<String, Vec<&SampleRow>>) -> Vec<String> {
    // what a build covers: "arch=…", "compiler=…", "config=…", "project=…"
    let facets = |b: &str| -> BTreeSet<String> {
        let rows = &by_build[b];
        let mut s = BTreeSet::new();
        for r in rows {
            s.insert(format!("arch={}", r.arch));
            s.insert(format!("compiler={}", r.compiler));
            s.insert(format!("config={}", r.config));
            s.insert(format!("project={}", r.project));
        }
        s
    };
    let facet_of: BTreeMap<&String, BTreeSet<String>> =
        by_build.keys().map(|b| (b, facets(b))).collect();
    // how many chosen builds already have each facet
    let mut seen: BTreeMap<String, u64> = BTreeMap::new();
    let mut chosen: Vec<String> = Vec::new();
    while chosen.len() < MICRO_BUILDS {
        let best = by_build
            .keys()
            .filter(|b| !chosen.contains(b))
            .map(|b| {
                // a facet is worth 1/(1 + builds that have it), in integers:
                // a new facet counts most and a balanced choice beats a
                // repeat of the most common one
                let gain: u64 = facet_of[b]
                    .iter()
                    .map(|f| 1_000_000 / (1 + seen.get(f).copied().unwrap_or(0)))
                    .sum();
                // most gain first, then the smallest hash
                (std::cmp::Reverse(gain), h(format!("{MICRO}/build/{b}")), b)
            })
            .min()
            .map(|(_, _, b)| b.clone())
            .expect("at least MICRO_BUILDS builds");
        for f in &facet_of[&best] {
            *seen.entry(f.clone()).or_insert(0) += 1;
        }
        chosen.push(best);
    }
    chosen.sort();
    chosen
}

/// Shape of a tier header that needs no parent: the rule is known, the quota
/// is the rule's, and the audit-derived counts are the zeros a tier carries.
pub fn check_shape(h: &Header) -> Result<()> {
    let Some(t) = &h.tier else { return Ok(()) };
    ensure!(t.rule == MICRO, "unknown sample tier {}", t.rule);
    ensure!(
        t.parent_rule == h.rule,
        "tier {} names parent rule {}, the header's is {}",
        t.rule,
        t.parent_rule,
        h.rule
    );
    ensure!(
        h.distinct_functions_after_clone_dedup == 0 && h.unbanded_functions == 0,
        "a tier does not carry the parent's clone-audit counts"
    );
    let want: BTreeMap<String, usize> = BANDS
        .iter()
        .zip(MICRO_QUOTA)
        .map(|(b, q)| (b.0.to_string(), q))
        .collect();
    ensure!(t.quota == want, "tier quota is not the {MICRO} quota");
    ensure!(
        h.builds <= MICRO_BUILDS,
        "{} builds in a {MICRO} sample, at most {MICRO_BUILDS}",
        h.builds
    );
    Ok(())
}

/// A tier file must be exactly the derivation of the parent it names.
pub fn check_against_parent(tier: &Sample, parent_text: &str) -> Result<()> {
    let t = tier.header.tier.as_ref().context("not a tier file")?;
    let parent = Sample::parse(parent_text).context("parent sample")?;
    ensure!(
        t.parent_sha256 == sha256_bytes(parent_text.as_bytes()),
        "the tier was derived from a different sample file (parent sha256 differs)"
    );
    let want = match t.rule.as_str() {
        MICRO => micro(&parent, parent_text)?,
        other => anyhow::bail!("unknown sample tier {other}"),
    };
    ensure!(
        want == *tier,
        "the tier is not the {} derivation of its parent; regenerate it with `freshbench sample subset`",
        t.rule
    );
    Ok(())
}
