//! Structured knowledge-base provenance emitted by a decompiler.
//!
//! The ranked benchmark does not require this field. The KB ablation command
//! reads it to distinguish candidate / eligible / applied / rejected /
//! ambiguous / superseded knowledge and to measure traceability and cost.
//! Unknown fields are ignored so the harness can read newer generators.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeClaimProvenance {
    #[serde(default)]
    pub dataset_id: String,
    #[serde(default)]
    pub record_id: String,
    #[serde(default)]
    pub claim_sha256: String,
    #[serde(default)]
    pub record_sha256: String,
    #[serde(default)]
    pub attestation_refs: Vec<String>,
    #[serde(default)]
    pub shard_manifest_sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeTrust {
    #[serde(default)]
    pub verification: String,
    #[serde(default)]
    pub consumer_policy: String,
    #[serde(default)]
    pub scope_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeProvenance {
    #[serde(default)]
    pub generation_id: String,
    #[serde(default)]
    pub generation_manifest_sha256: String,
    #[serde(default)]
    pub entity_id: String,
    #[serde(default)]
    pub record_id: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub record_kind: String,
    #[serde(default)]
    pub schema: String,
    #[serde(default)]
    pub sharing: String,
    #[serde(default)]
    pub claims: Vec<KnowledgeClaimProvenance>,
    #[serde(default)]
    pub dataset_ids: Vec<String>,
    #[serde(default)]
    pub build_refs: Vec<String>,
    #[serde(default)]
    pub target_context: Vec<serde_json::Value>,
    #[serde(default)]
    pub evidence_refs: Vec<String>,
    #[serde(default)]
    pub attestation_refs: Vec<String>,
    #[serde(default)]
    pub trust: Option<KnowledgeTrust>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub library_ref: Option<String>,
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

impl KnowledgeProvenance {
    /// Whether the generation, entity, original shard claim and trust chain is
    /// present. This is the chain Phase 1-C promises for every FKB record.
    pub fn trace_complete(&self) -> bool {
        if self.generation_id.trim().is_empty()
            || !is_sha256(&self.generation_manifest_sha256)
            || self.entity_id.trim().is_empty()
            || self.record_id.trim().is_empty()
            || self.claims.is_empty()
            || self.evidence_refs.is_empty()
            || self.target_context.is_empty()
            || self.trust.as_ref().is_none_or(|trust| {
                trust.verification.trim().is_empty() || trust.consumer_policy.trim().is_empty()
            })
        {
            return false;
        }
        let claims_complete = self.claims.iter().all(|claim| {
            !claim.dataset_id.trim().is_empty()
                && !claim.record_id.trim().is_empty()
                && is_sha256(&claim.claim_sha256)
                && is_sha256(&claim.record_sha256)
                && is_sha256(&claim.shard_manifest_sha256)
                && !claim.attestation_refs.is_empty()
        });
        let attestations_present = !self.attestation_refs.is_empty()
            || self.claims.iter().any(|c| !c.attestation_refs.is_empty());
        claims_complete && attestations_present
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeApplication {
    pub location: String,
    #[serde(default)]
    pub parameter_index: Option<usize>,
    #[serde(default)]
    pub field_name: Option<String>,
    #[serde(default)]
    pub field_offset: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeRecord {
    pub kind: String,
    pub status: String,
    pub source: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub target_address: Option<u64>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub provenance: Option<KnowledgeProvenance>,
    #[serde(default)]
    pub structural_provenance: Option<KnowledgeProvenance>,
    #[serde(default)]
    pub applications: Vec<KnowledgeApplication>,
}

impl KnowledgeRecord {
    /// Whether this record's source attribution is backed by a complete
    /// provenance chain (and structural claim where the kind requires one).
    pub fn trace_complete(&self) -> bool {
        let Some(provenance) = &self.provenance else {
            return false;
        };
        if !provenance.trace_complete() {
            return false;
        }
        if self.status == "applied" && matches!(self.kind.as_str(), "prototype" | "struct_fields") {
            return self
                .structural_provenance
                .as_ref()
                .is_some_and(KnowledgeProvenance::trace_complete);
        }
        true
    }

    pub fn is_legacy(&self) -> bool {
        self.source.starts_with("legacy_")
    }

    pub fn is_fkb(&self) -> bool {
        self.source == "fkb"
    }
}
