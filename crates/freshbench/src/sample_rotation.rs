//! L3 and L4 of the sample tiers: the rotating sample and the holdout
//! (`docs/sample-set.md`, "Sample tiers").
//!
//! The pinned sample (L2) is public and fixed, so a tool can be tuned to it
//! without anyone meaning to. Two more draws from the same corpus answer "am I
//! fitting L2?":
//!
//! * **Rotating (L3).** The same selection rule as the pinned sample, drawn
//!   again for a *period* (`2026-W51`, `2026-12`): the period is part of both
//!   hashes, so every period is a new, reproducible and equally tool-blind
//!   draw. It is kept **disjoint from the samples it names**: no binary of
//!   them is chosen, and no function (project, source file, name) of them is
//!   kept in any build. A gain on L2 that is not on the period's draw is
//!   fitting.
//! * **Holdout (L4).** The same draw with a *secret salt* in place of a
//!   period, so nobody who lacks the salt can say which functions it holds,
//!   and so it can be kept out of every tuning loop. What is public is a
//!   *commitment*: a domain-separated hash of the salt, and the hash of the
//!   holdout file. It says, afterwards, that the set a release was checked
//!   against was fixed beforehand and was not edited to fit a result. It does
//!   not say which functions are in it.
//!
//! Neither reads a tool's output or score: the selection is
//! [`crate::sample::generate_with`], whose default is byte for byte the pinned
//! rule. Both files are sample files, run by the same commands with the same
//! scorer, and never published. A holdout is a result for a *release check*:
//! `sample run` refuses it without `--release-check`, and the per-function
//! views (`sample diff`, `dev log add`, `dev report`) refuse a run directory
//! marked as one, because a per-function view of the holdout is the list of
//! what to tune.
//!
//! NON_SCORING: the sample files and the checks around them.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::manifest::sha256_bytes;
use crate::sample::{BinaryId, Identity, Inputs, Sample, Selection};

/// The `kind` of a rotating sample.
pub const ROTATING: &str = "rotating";
/// The `kind` of a holdout.
pub const HOLDOUT: &str = "holdout";
/// Format tag of a public holdout commitment.
pub const COMMITMENT_FORMAT: &str = "freshbench-holdout-commitment/1";
/// A salt shorter than this is a word, not a secret.
pub const MIN_SALT_BYTES: usize = 32;

/// A sample this one was kept disjoint from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excluded {
    /// the file's name as given (not its path)
    pub name: String,
    /// sha256 of the file's text
    pub sha256: String,
    pub rows: usize,
    pub binaries: usize,
}

/// What a rotating sample or a holdout says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Derivation {
    /// `rotating` or `holdout`
    pub kind: String,
    /// rotating: the period whose draw this is
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<String>,
    /// holdout: the commitment to the salt (never the salt)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commitment: Option<String>,
    /// the samples it is disjoint from, in the order given
    pub disjoint_from: Vec<Excluded>,
    /// builds in which every eligible binary was taken, so none is drawn
    #[serde(default)]
    pub builds_left_out: Vec<String>,
}

impl Derivation {
    pub fn is_holdout(&self) -> bool {
        self.kind == HOLDOUT
    }

    /// "rotating sample (2026-W51)" or "holdout".
    pub fn what(&self) -> String {
        match &self.period {
            Some(p) => format!("{} sample ({p})", self.kind),
            None => self.kind.clone(),
        }
    }

    /// What its ranking is.
    pub fn caveat(&self) -> &'static str {
        if self.is_holdout() {
            "a release check, never tuned against, not the leaderboard"
        } else {
            "a check for fitting the pinned sample, not the leaderboard"
        }
    }
}

/// Shape of a derivation header that needs no other file.
pub fn check_shape(h: &crate::sample::Header) -> Result<()> {
    let Some(d) = &h.derivation else {
        return Ok(());
    };
    ensure!(
        h.tier.is_none(),
        "a file is a tier or a rotating sample or a holdout, not several"
    );
    match d.kind.as_str() {
        ROTATING => ensure!(
            d.period.is_some() && d.commitment.is_none(),
            "a rotating sample names its period and has no commitment"
        ),
        HOLDOUT => ensure!(
            d.commitment.is_some() && d.period.is_none(),
            "a holdout carries the commitment to its salt and no period"
        ),
        other => bail!("unknown sample derivation {other}"),
    }
    if let Some(p) = &d.period {
        check_period(p)?;
    }
    ensure!(
        !d.disjoint_from.is_empty(),
        "a {} is kept apart from at least the pinned sample",
        d.kind
    );
    Ok(())
}

/// A period label: letters, digits, dot, dash, underscore; 1 to 32 characters,
/// starting with a letter or digit. It goes into a hash and a file header.
pub fn check_period(p: &str) -> Result<()> {
    let ok = !p.is_empty()
        && p.len() <= 32
        && p.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    ensure!(
        ok,
        "a period is 1 to 32 letters, digits, '.', '-' or '_', starting with a letter or digit (like 2026-W51), not {p:?}"
    );
    Ok(())
}

/// The public commitment to a salt. Domain-separated, so it is not the string
/// the draw's hashes are made of: knowing it tells nothing of the draw.
pub fn commit_to(salt: &str) -> String {
    sha256_bytes(format!("{COMMITMENT_FORMAT}\0{salt}").as_bytes())
}

/// Read a salt file: its text with the trailing newline removed, at least
/// [`MIN_SALT_BYTES`] long.
pub fn read_salt(path: &Path) -> Result<String> {
    let t = std::fs::read_to_string(path)
        .with_context(|| format!("read the salt file {}", path.display()))?;
    let t = t.trim_end_matches(['\n', '\r']).to_string();
    ensure!(
        t.len() >= MIN_SALT_BYTES,
        "the salt is {} bytes; a holdout needs at least {MIN_SALT_BYTES} (try `openssl rand -hex 32`)",
        t.len()
    );
    ensure!(
        !t.contains(['\n', '\r', '/']),
        "the salt must be one line without '/'"
    );
    Ok(t)
}

/// One sample to keep the new one apart from: (name, file text).
pub type Other<'a> = (&'a str, &'a str);

fn selection_for(
    salt: String,
    others: &[Other],
) -> Result<(Selection, Vec<Excluded>, Vec<Sample>)> {
    ensure!(
        !others.is_empty(),
        "name at least the pinned sample to keep the draw apart from"
    );
    let mut sel = Selection {
        salt: Some(salt),
        ..Selection::default()
    };
    let mut named = Vec::new();
    let mut parsed = Vec::new();
    for (name, text) in others {
        let s = Sample::parse(text).with_context(|| (*name).to_string())?;
        let bins: BTreeSet<BinaryId> = s
            .rows
            .iter()
            .map(|r| (r.build(), r.project.clone(), r.binary.clone()))
            .collect();
        for r in &s.rows {
            sel.exclude_functions.insert(r.identity());
        }
        named.push(Excluded {
            name: (*name).to_string(),
            sha256: sha256_bytes(text.as_bytes()),
            rows: s.rows.len(),
            binaries: bins.len(),
        });
        sel.exclude_binaries.extend(bins);
        parsed.push(s);
    }
    Ok((sel, named, parsed))
}

fn same_corpus(s: &Sample, others: &[Sample], names: &[Excluded]) -> Result<()> {
    for (o, n) in others.iter().zip(names) {
        ensure!(
            o.header.rule == s.header.rule && o.header.corpus == s.header.corpus,
            "{} is a {} sample of {}, the corpus draws {} of {}: not the same rule",
            n.name,
            o.header.rule,
            o.header.corpus,
            s.header.rule,
            s.header.corpus
        );
        ensure!(
            o.header.corpus_revision == s.header.corpus_revision,
            "{} is of corpus revision {}, the corpus given is {}",
            n.name,
            o.header.corpus_revision,
            s.header.corpus_revision
        );
    }
    Ok(())
}

fn finish(
    inp: &Inputs,
    sel: &Selection,
    names: Vec<Excluded>,
    parsed: Vec<Sample>,
    kind: &str,
    period: Option<String>,
    commitment: Option<String>,
) -> Result<Sample> {
    let (mut s, left_out) = crate::sample::generate_with(inp, sel)?;
    same_corpus(&s, &parsed, &names)?;
    s.header.derivation = Some(Derivation {
        kind: kind.to_string(),
        period,
        commitment,
        disjoint_from: names,
        builds_left_out: left_out,
    });
    // the derivation must be what it says
    for o in &parsed {
        let d = overlap(&s, o);
        ensure!(
            d.is_disjoint(),
            "internal error: the draw shares {} binaries and {} functions with a sample it was to avoid",
            d.binaries.len(),
            d.functions.len()
        );
    }
    s.validate()?;
    Ok(s)
}

/// The rotating sample of `period`, disjoint from `others`.
pub fn rotate(inp: &Inputs, period: &str, others: &[Other]) -> Result<Sample> {
    check_period(period)?;
    let (sel, names, parsed) = selection_for(format!("rotating/{period}"), others)?;
    finish(
        inp,
        &sel,
        names,
        parsed,
        ROTATING,
        Some(period.to_string()),
        None,
    )
}

/// The holdout of `salt`, disjoint from `others` (the pinned sample and every
/// rotating sample drawn so far).
pub fn holdout(inp: &Inputs, salt: &str, others: &[Other]) -> Result<Sample> {
    ensure!(
        salt.len() >= MIN_SALT_BYTES,
        "a holdout needs a salt of at least {MIN_SALT_BYTES} bytes"
    );
    let (sel, names, parsed) = selection_for(format!("holdout/{salt}"), others)?;
    finish(
        inp,
        &sel,
        names,
        parsed,
        HOLDOUT,
        None,
        Some(commit_to(salt)),
    )
}

// ---- what two samples share --------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overlap {
    /// binaries both have rows of
    pub binaries: Vec<BinaryId>,
    /// functions (project, source, name) both have, in any build
    pub functions: Vec<Identity>,
}

impl Overlap {
    pub fn is_disjoint(&self) -> bool {
        self.binaries.is_empty() && self.functions.is_empty()
    }
}

/// What `a` and `b` share, by binary and by function identity.
pub fn overlap(a: &Sample, b: &Sample) -> Overlap {
    let bins = |s: &Sample| -> BTreeSet<BinaryId> {
        s.rows
            .iter()
            .map(|r| (r.build(), r.project.clone(), r.binary.clone()))
            .collect()
    };
    let ids = |s: &Sample| -> BTreeSet<Identity> { s.rows.iter().map(|r| r.identity()).collect() };
    Overlap {
        binaries: bins(a).intersection(&bins(b)).cloned().collect(),
        functions: ids(a).intersection(&ids(b)).cloned().collect(),
    }
}

// ---- the public commitment ---------------------------------------------------

/// What is published of a holdout: that it was fixed, not what is in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commitment {
    pub format: String,
    pub corpus: String,
    pub corpus_revision: String,
    pub rule: String,
    /// [`commit_to`] of the salt
    pub commitment: String,
    /// sha256 of the holdout file's text
    pub sample_sha256: String,
    pub rows: usize,
    pub binaries: usize,
    pub builds: usize,
    /// the samples it was kept disjoint from (name, sha256)
    pub disjoint_from: Vec<Excluded>,
}

/// The commitment of a holdout file whose text is `text`.
pub fn commitment_of(s: &Sample, text: &str) -> Result<Commitment> {
    let d = s
        .header
        .derivation
        .as_ref()
        .filter(|d| d.is_holdout())
        .context("not a holdout file")?;
    Ok(Commitment {
        format: COMMITMENT_FORMAT.into(),
        corpus: s.header.corpus.clone(),
        corpus_revision: s.header.corpus_revision.clone(),
        rule: s.header.rule.clone(),
        commitment: d
            .commitment
            .clone()
            .context("a holdout without a commitment")?,
        sample_sha256: sha256_bytes(text.as_bytes()),
        rows: s.rows.len(),
        binaries: s.header.binaries,
        builds: s.header.builds,
        disjoint_from: d.disjoint_from.clone(),
    })
}

/// Check a holdout file against its commitment: the file is the one committed
/// to, and, with the salt, the salt is the one committed to.
pub fn verify(text: &str, commitment_json: &str, salt: Option<&str>) -> Result<()> {
    let s = Sample::parse(text)?;
    let c: Commitment =
        serde_json::from_str(commitment_json).context("not a holdout commitment")?;
    ensure!(
        c.format == COMMITMENT_FORMAT,
        "commitment format {} is not {COMMITMENT_FORMAT}",
        c.format
    );
    let want = commitment_of(&s, text)?;
    ensure!(
        c.sample_sha256 == want.sample_sha256,
        "the file is not the one the commitment names (sha256 differs)"
    );
    ensure!(
        c == want,
        "the commitment and the file's own header disagree"
    );
    if let Some(salt) = salt {
        if commit_to(salt) != c.commitment {
            bail!("the salt is not the one committed to");
        }
    }
    Ok(())
}

// ---- the guard ---------------------------------------------------------------

/// Whether `dir` or a directory above it (a rows file's work directory) holds
/// a sample marker that says it is the run of a holdout.
pub fn is_holdout_run(path: &Path) -> bool {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    abs.ancestors().take(5).any(|d| {
        std::fs::read(d.join(crate::sample::MARKER))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v.get("holdout").and_then(|h| h.as_bool()))
            .unwrap_or(false)
    })
}

/// Refuse a per-function view of a holdout run: what moved, function by
/// function, is the list of what to tune.
pub fn refuse_holdout_run(path: &Path, what: &str) -> Result<()> {
    ensure!(
        !is_holdout_run(path),
        "{} is a holdout run: {what} lists functions, and the holdout is never tuned against (docs/sample-set.md, \"The rotating sample and the holdout\")",
        path.display()
    );
    Ok(())
}

/// The files of a report of a holdout run: aggregates only. The per-tool
/// `gaps-*` pages and files name the functions a tool is worst at, which is
/// the list of what to tune; they are left out and the links to them removed
/// from the pages. Fails rather than leave a reference behind.
pub fn aggregate_only(files: Vec<(String, String)>) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for (name, body) in files {
        if name.starts_with("gaps-") {
            continue;
        }
        let body = if name.ends_with(".html") {
            unlink_gaps(&body)
        } else {
            body
        };
        ensure!(
            !body.contains("gaps-"),
            "{name} still refers to a per-function gaps page; a holdout report is aggregate-only"
        );
        out.push((name, body));
    }
    Ok(out)
}

/// `<a href="gaps-x.html">text</a>` becomes `text`.
fn unlink_gaps(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(i) = rest.find("<a href=\"gaps-") {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let Some(open_end) = after.find('>') else {
            out.push_str(after);
            return out;
        };
        let Some(close) = after[open_end..].find("</a>") else {
            out.push_str(after);
            return out;
        };
        out.push_str(&after[open_end + 1..open_end + close]);
        rest = &after[open_end + close + 4..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_holdout_report_keeps_no_gaps_page_and_no_link_to_one() {
        let files = vec![
            (
                "index.html".to_string(),
                "<td><a href=\"gaps-a.html\">a</a></td><td><a href=\"gaps-b_x_.html\">b/x</a></td><p>x</p>"
                    .to_string(),
            ),
            ("gaps-a.html".to_string(), "<p>f1</p>".to_string()),
            ("gaps-a.json".to_string(), "{}".to_string()),
            ("summary.json".to_string(), "{\"a\":1}".to_string()),
        ];
        let kept = aggregate_only(files).unwrap();
        let names: Vec<_> = kept.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, ["index.html", "summary.json"]);
        assert_eq!(kept[0].1, "<td>a</td><td>b/x</td><p>x</p>");
        // a reference that is not a link it knows how to remove is an error
        assert!(aggregate_only(vec![("x.json".into(), "gaps-a.json".into())]).is_err());
    }

    #[test]
    fn a_period_is_a_short_label() {
        for ok in ["2026-W51", "2026-12", "a", "r_1.2"] {
            assert!(check_period(ok).is_ok(), "{ok}");
        }
        for bad in ["", "-x", "a/b", "a b", "x\n", &"a".repeat(33)] {
            assert!(check_period(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_commitment_is_not_the_text_the_draw_is_made_of() {
        let salt = "s".repeat(MIN_SALT_BYTES);
        let c = commit_to(&salt);
        assert_eq!(c.len(), 64);
        assert_ne!(c, sha256_bytes(salt.as_bytes()), "domain separated");
        assert_ne!(c, commit_to(&"t".repeat(MIN_SALT_BYTES)));
        assert!(!c.contains(&salt));
    }

    #[test]
    fn a_short_salt_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("salt");
        std::fs::write(&p, "short\n").unwrap();
        assert!(read_salt(&p).is_err());
        std::fs::write(&p, format!("{}\n", "k".repeat(40))).unwrap();
        assert_eq!(read_salt(&p).unwrap(), "k".repeat(40));
        std::fs::write(&p, format!("{}/x", "k".repeat(40))).unwrap();
        assert!(read_salt(&p).is_err(), "no path separator in a salt");
    }

    #[test]
    fn a_marker_in_a_work_directory_marks_its_rows() {
        let d = tempfile::tempdir().unwrap();
        let rows = d.path().join("work").join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        let f = rows.join("t.jsonl");
        std::fs::write(&f, "").unwrap();
        assert!(!is_holdout_run(&f));
        std::fs::write(
            d.path().join("work").join(crate::sample::MARKER),
            r#"{"sample":true,"holdout":false}"#,
        )
        .unwrap();
        assert!(!is_holdout_run(&f), "a pinned sample run is not one");
        std::fs::write(
            d.path().join("work").join(crate::sample::MARKER),
            r#"{"sample":true,"holdout":true}"#,
        )
        .unwrap();
        assert!(is_holdout_run(&f));
        assert!(refuse_holdout_run(&f, "a diff").is_err());
        assert!(refuse_holdout_run(&d.path().join("elsewhere"), "a diff").is_ok());
    }
}
