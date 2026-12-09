//! The `rust` source reference.
//!
//! MIR parsing and reference CFG lowering exist, but corpus preparation and
//! source association are not qualified: `SUPPORTED` is false, so a corpus of this
//! language is refused (`Language::ensure_supported`) before anything is scored.
//! This language's code is outside the
//! C scorer id's hash domain (`scoring_files.rs`: `LANG_SCORING`).

/// This build can score rows of this language.
pub const SUPPORTED: bool = false;

/// The ground truth of the TU at `root/sp` for `ts` (`dataset::tu_truth_of`).
/// Not reachable while [`SUPPORTED`] is false: `dataset::targets` refuses the
/// corpus first.
pub fn tu_truth(
    _root: &std::path::Path,
    _sp: &str,
    _ts: &[&crate::dataset::Target],
) -> crate::dataset::TuTruth {
    unreachable!("no source reference for this language in this build")
}

/// Coarse RFC D15 signature gate. Detailed pinned ABI evidence is required
/// before the future truth builder enables Rust scoring.
pub fn types_applicable(sig: &crate::types::Signature) -> bool {
    super::rust_abi::coarse_applicable(sig)
}
