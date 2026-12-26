//! FreshBench: a decompiler benchmark with its own ground truth and metrics.
//!
//! Independent of DecBench (no DecBench code is used); its metric families
//! follow DecBench's design, which the README credits. See README for what is
//! and is not measured.

// Index loops over parallel per-node arrays read better than zipped iterators here.
#![allow(clippy::needless_range_loop)]

pub mod about;
pub mod adapters;
pub mod bands;
pub mod boundaries;
pub mod c_rows;
pub mod callsites;
pub mod cfg;
pub mod clones;
pub mod code_bytes;
pub mod comparison_evidence;
pub mod corpus;
pub mod csyntax;
pub mod dashboard;
pub mod data_flow;
pub mod dataset;
pub mod dwarf;
pub mod evidence;
pub mod export;
pub mod ged;
pub mod glance;
pub mod headroom;
/// The site's strings in English, Korean and Simplified Chinese.
pub mod i18n;
pub mod identity;
pub mod internal;
pub mod intervals;
pub mod joern;
/// The per-language source references (`language.rs`). Their code is outside
/// the C scorer id: see `scoring_files.rs`.
pub mod lang {
    pub mod cpp;
    pub mod cpp_cfg;
    pub mod cpp_prepare;
    pub mod cpp_select;
    pub mod cpp_syntax;
    pub mod go;
    pub mod go_cfg;
    pub mod go_prepare;
    pub mod rust;
    pub mod rust_abi;
    pub mod rust_cfg;
    pub mod rust_mir;
    pub mod rust_prepare;
}
pub mod build_heatmap;
pub mod cells;
pub mod cfg_breakdown;
pub mod dev_dashboard;
pub mod diagnostics_delta;
pub mod diagnostics_view;
pub mod diff_view;
/// The dynamic track's scorer (pilot): B1 backtrace and B3 step/finish per stop.
/// Scores records; executes nothing (docs/rfc-dynamic-analysis.md).
pub mod dynamic;
pub mod dynamic_run;
pub mod history;
pub mod inspector;
pub mod language;
pub mod manifest;
pub mod metric_delta;
pub mod multilang_research;
pub mod pilot;
pub mod policy;
pub mod prepare;
pub mod profile;
pub mod provenance;
pub mod qualify;
pub mod quality;
pub mod quality_log;
pub mod quality_view;
/// RE tool track R5 (robustness and cost) and the tracks page.
pub mod r5;
pub mod re_track_delta;
pub mod re_track_view;
pub mod readability;
pub mod recompile;
pub mod recovery;
pub mod report;
pub mod retruth;
pub mod retruth_image;
pub mod reuse;
pub mod rows;
pub mod sample;
pub mod sample_diff;
pub mod sample_rotation;
pub mod sample_tier;
pub mod score;
pub mod semantic_equivalence;
pub mod shard;
pub mod speed;
pub mod sweep;
pub mod taxonomy;
pub mod truth;
pub mod type_layout;
pub mod types;
/// RE track R6 (unwind at direct call sites, pilot): truth and scorer.
pub mod unwind;
/// RE track R7 (variable location by PC, pilot): truth and scorer.
pub mod varloc;
pub mod viewkit;
