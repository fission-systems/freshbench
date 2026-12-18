//! Is a base/head comparison evidence of anything? (`freshbench sample diff
//! --base-provenance .. --head-provenance ..`, the tool-CI action.)
//!
//! A per-row diff can only show a regression if head is a different build from
//! base. When the two sides ran one tool binary (a shared target directory, a
//! cache hit, a change outside the binary) every row is equal and the check passes
//! whatever the pull request did. The action used to *warn* about it; a check
//! that cannot fail must not report a pass, so the comparison is now:
//!
//! | relation | meaning | comparison |
//! |---|---|---|
//! | `distinct` | the tool binary or a fingerprinted input (resources, plugins, config) differs | conclusive |
//! | `identical_source_changed` | same binary and inputs, but the two sides' versions differ: the change may not be in what ran | inconclusive |
//! | `identical_same_version` | same binary and inputs, same version: a build compared with itself | inconclusive |
//! | `unrecorded` | a side has no tool binary hash, or only one side has an input fingerprint: it cannot be told | inconclusive |
//!
//! An inconclusive comparison fails the check (exit 3 of `sample diff`) unless it
//! is accepted on purpose: `allow_identical` accepts the two `identical_*`
//! relations (a test of the action, a documented dogfood), `accept_inconclusive`
//! accepts any. An accepted comparison is compared normally and says so; it is
//! never silent.
//!
//! The fingerprint is the action's `fingerprint` input: the files and directories
//! (resources, plugins, configuration) the tool reads, hashed by relative path
//! and content, so a change there counts as a different build although the
//! binary is the same.
//!
//! It reads two provenance files and computes no score. NON_SCORING.

use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// What one side's `provenance.json` says about what ran.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideEvidence {
    /// the build's name (a commit); empty when not given
    pub version: String,
    /// sha256 of the tool binary; None when not recorded
    pub tool_sha256: Option<String>,
    /// sha256 of the fingerprinted inputs; None when none were named
    pub inputs_sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Distinct,
    IdenticalSourceChanged,
    IdenticalSameVersion,
    Unrecorded,
}

impl Relation {
    pub fn is_identical(self) -> bool {
        matches!(
            self,
            Relation::IdenticalSourceChanged | Relation::IdenticalSameVersion
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    /// the two sides are different builds: a regression can show
    Conclusive,
    /// it is not evidence, and it was accepted on purpose
    Accepted,
    /// it is not evidence: the check does not pass
    Inconclusive,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub base: SideEvidence,
    pub head: SideEvidence,
    pub relation: Relation,
    pub comparison: Comparison,
    /// one line: why
    pub reason: String,
}

fn hex64(v: &serde_json::Value, key: &str, what: &str) -> Result<Option<String>> {
    match v.get(key).and_then(|x| x.as_str()).map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(Some(s.to_ascii_lowercase()))
        }
        // a malformed hash is a broken record, not "not recorded"
        Some(_) => bail!("{what}: `{key}` is not a sha256"),
    }
}

/// Read one side of a tool-CI `provenance.json`. Returns the side and the tool
/// name it records (the caller checks it against the rows').
pub fn read_side(path: &Path) -> Result<(SideEvidence, String)> {
    let v: serde_json::Value = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("{}: not JSON", path.display()))?;
    let what = path.display().to_string();
    if v.get("sample") != Some(&serde_json::Value::Bool(true)) {
        bail!("{what}: not a sample provenance (no `\"sample\": true`)");
    }
    let tool = v
        .get("tool")
        .and_then(|x| x.as_str())
        .with_context(|| format!("{what}: no `tool`"))?
        .to_string();
    Ok((
        SideEvidence {
            version: v
                .get("version")
                .and_then(|x| x.as_str())
                .unwrap_or_default()
                .trim()
                .to_string(),
            tool_sha256: hex64(&v, "tool_sha256", &what)?,
            inputs_sha256: hex64(&v, "inputs_sha256", &what)?,
        },
        tool,
    ))
}

/// Judge a comparison.
pub fn assess(
    base: SideEvidence,
    head: SideEvidence,
    allow_identical: bool,
    accept_inconclusive: bool,
) -> Evidence {
    let (relation, why) = match (&base.tool_sha256, &head.tool_sha256) {
        (Some(b), Some(h)) => {
            if base.inputs_sha256.is_some() != head.inputs_sha256.is_some() {
                (
                    Relation::Unrecorded,
                    "the input fingerprint is recorded on one side only, so the inputs cannot be compared",
                )
            } else if b != h {
                (Relation::Distinct, "the tool binaries differ")
            } else if base.inputs_sha256 != head.inputs_sha256 {
                (
                    Relation::Distinct,
                    "the binary is the same but a fingerprinted input (resources, plugins, config) differs",
                )
            } else if !base.version.is_empty()
                && !head.version.is_empty()
                && base.version != head.version
            {
                (
                    Relation::IdenticalSourceChanged,
                    "both sides ran one binary with the same inputs although their versions differ: \
                     the change is not in what ran, or the head was not built",
                )
            } else {
                (
                    Relation::IdenticalSameVersion,
                    "both sides ran one binary with the same inputs: a build compared with itself",
                )
            }
        }
        _ => (
            Relation::Unrecorded,
            "a side has no tool binary hash (`tool-binary`, `fission-cli`), so the comparison cannot \
             be told from a build against itself",
        ),
    };
    let comparison = match relation {
        Relation::Distinct => Comparison::Conclusive,
        r if r.is_identical() && allow_identical => Comparison::Accepted,
        _ if accept_inconclusive => Comparison::Accepted,
        _ => Comparison::Inconclusive,
    };
    Evidence {
        base,
        head,
        relation,
        comparison,
        reason: why.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn side(v: &str, tool: Option<&str>, inputs: Option<&str>) -> SideEvidence {
        SideEvidence {
            version: v.into(),
            tool_sha256: tool.map(Into::into),
            inputs_sha256: inputs.map(Into::into),
        }
    }

    fn rel(b: SideEvidence, h: SideEvidence) -> (Relation, Comparison) {
        let e = assess(b, h, false, false);
        (e.relation, e.comparison)
    }

    #[test]
    fn different_binaries_are_evidence() {
        assert_eq!(
            rel(side("1", Some(A), None), side("2", Some(B), None)),
            (Relation::Distinct, Comparison::Conclusive)
        );
    }

    #[test]
    fn one_binary_with_changed_sources_is_inconclusive_not_a_warning() {
        assert_eq!(
            rel(side("c1", Some(A), None), side("c2", Some(A), None)),
            (Relation::IdenticalSourceChanged, Comparison::Inconclusive)
        );
        // no version on a side: the same build compared with itself
        assert_eq!(
            rel(side("", Some(A), None), side("c2", Some(A), None)),
            (Relation::IdenticalSameVersion, Comparison::Inconclusive)
        );
        assert_eq!(
            rel(side("c1", Some(A), None), side("c1", Some(A), None)),
            (Relation::IdenticalSameVersion, Comparison::Inconclusive)
        );
    }

    #[test]
    fn a_changed_resource_or_plugin_makes_the_same_binary_a_different_build() {
        assert_eq!(
            rel(side("1", Some(A), Some(A)), side("2", Some(A), Some(B))),
            (Relation::Distinct, Comparison::Conclusive)
        );
        // the same inputs and the same binary are not
        assert_eq!(
            rel(side("1", Some(A), Some(B)), side("2", Some(A), Some(B))).1,
            Comparison::Inconclusive
        );
    }

    #[test]
    fn what_was_not_recorded_cannot_be_told_and_is_never_a_pass() {
        for (b, h) in [
            (side("1", None, None), side("2", Some(A), None)),
            (side("1", Some(A), None), side("2", None, None)),
            (side("1", None, None), side("2", None, None)),
            // a fingerprint on one side only
            (side("1", Some(A), Some(A)), side("2", Some(B), None)),
        ] {
            assert_eq!(rel(b, h), (Relation::Unrecorded, Comparison::Inconclusive));
        }
    }

    #[test]
    fn acceptance_is_explicit_and_narrow() {
        let (b, h) = (side("1", Some(A), None), side("2", Some(A), None));
        // allow_identical accepts an identical binary...
        assert_eq!(
            assess(b.clone(), h.clone(), true, false).comparison,
            Comparison::Accepted
        );
        // ...but not an unrecorded one
        let u = assess(side("1", None, None), side("2", Some(A), None), true, false);
        assert_eq!(u.comparison, Comparison::Inconclusive);
        // accept_inconclusive accepts both
        assert_eq!(assess(b, h, false, true).comparison, Comparison::Accepted);
        assert_eq!(
            assess(side("1", None, None), side("2", None, None), false, true).comparison,
            Comparison::Accepted
        );
        // and a distinct pair stays conclusive whatever the flags
        assert_eq!(
            assess(
                side("1", Some(A), None),
                side("2", Some(B), None),
                true,
                true
            )
            .comparison,
            Comparison::Conclusive
        );
    }

    #[test]
    fn a_provenance_is_read_strictly() {
        let d = tempfile::tempdir().unwrap();
        let w = |name: &str, v: serde_json::Value| {
            let p = d.path().join(name);
            std::fs::write(&p, v.to_string()).unwrap();
            p
        };
        let (s, tool) = read_side(&w(
            "ok.json",
            serde_json::json!({"sample": true, "tool": "t", "version": " c1 ", "tool_sha256": A.to_uppercase(), "inputs_sha256": ""}),
        ))
        .unwrap();
        assert_eq!((tool.as_str(), s.version.as_str()), ("t", "c1"));
        assert_eq!(s.tool_sha256.as_deref(), Some(A), "lower-cased");
        assert_eq!(s.inputs_sha256, None, "an empty hash is not recorded");
        // not recorded at all
        let (s, _) = read_side(&w(
            "n.json",
            serde_json::json!({"sample": true, "tool": "t"}),
        ))
        .unwrap();
        assert_eq!(s.tool_sha256, None);
        // refused: not a sample provenance, no tool, a malformed hash
        assert!(read_side(&w("a.json", serde_json::json!({"tool": "t"}))).is_err());
        assert!(read_side(&w("b.json", serde_json::json!({"sample": true}))).is_err());
        let e = read_side(&w(
            "c.json",
            serde_json::json!({"sample": true, "tool": "t", "tool_sha256": "zz"}),
        ))
        .unwrap_err();
        assert!(e.to_string().contains("not a sha256"), "{e}");
        assert!(read_side(&d.path().join("missing.json")).is_err());
    }
}
