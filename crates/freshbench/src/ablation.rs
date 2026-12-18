//! Four-way knowledge-base ablation on one corpus.
//!
//! ```text
//! freshbench ablation ROOT --cli PATH --repo PATH --label NAME \
//!     --legacy-resource-root DIR --fkb-generation DIR
//! ```
//!
//! The four variants use the same corpus, CLI, function set, jobs, scorer and
//! timeouts:
//! * `baseline`    - clean resource root (no legacy databases, no FKB)
//! * `legacy`      - legacy FunctionDB/TypeDB only
//! * `fkb`         - verified FKB generation only
//! * `combined`    - legacy resources plus the FKB generation
//!
//! `combined-prov-off` is an additional control with provenance collection
//! disabled; it measures provenance overhead and checks that turning
//! provenance off does not change outputs or scores.
//!
//! This is an ablation/diagnostic command, not a ranked leaderboard row:
//! knowledge metrics come from the tool's structured `knowledge_provenance`
//! field and never change the FreshBench score.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::adapters::Record;
use crate::csyntax;
use crate::knowledge::KnowledgeRecord;
use crate::rows::{self, Row, RowKey};
use crate::sweep;
use tree_sitter::Node;

pub const LEGACY_RESOURCE_DIRS: [&str; 2] = ["functions", "types"];

pub struct AblationArgs {
    pub root: PathBuf,
    pub cli: PathBuf,
    pub repo: PathBuf,
    pub label: String,
    pub runs: PathBuf,
    pub legacy_resource_root: PathBuf,
    pub fkb_generation: PathBuf,
    pub jobs: usize,
    pub builds: Vec<String>,
    pub only: Option<String>,
    pub binary_timeout_s: u64,
    pub function_timeout_s: u64,
    pub budget: u64,
    pub force: bool,
    pub provenance_overhead: bool,
}

const CLEAN_ENV_REMOVE: &[&str] = &[
    "FISSION_RESOURCE_ROOT",
    "FISSION_SIGNATURE_PATH",
    "FISSION_ROOT",
    "FISSION_SLEIGH_SPEC_DIR",
    "FISSION_GHIDRA_DATA_DIR",
    "FISSION_CONFIG",
    "FISSION_FKB_GENERATION",
    "FISSION_KNOWLEDGE_PROVENANCE",
    "FISSION_KNOWLEDGE_PROVENANCE_LEGACY",
];

#[derive(Clone, Debug)]
struct VariantDef {
    name: &'static str,
    legacy: bool,
    fkb: bool,
    provenance: bool,
}

const VARIANTS: &[VariantDef] = &[
    VariantDef {
        name: "baseline",
        legacy: false,
        fkb: false,
        provenance: true,
    },
    VariantDef {
        name: "legacy",
        legacy: true,
        fkb: false,
        provenance: true,
    },
    VariantDef {
        name: "fkb",
        legacy: false,
        fkb: true,
        provenance: true,
    },
    VariantDef {
        name: "combined",
        legacy: true,
        fkb: true,
        provenance: true,
    },
];

const PROVIDENCE_OFF_VARIANT: VariantDef = VariantDef {
    name: "combined-prov-off",
    legacy: true,
    fkb: true,
    provenance: false,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceStage {
    pub root: String,
    pub files: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariantInput {
    pub label: String,
    pub resource_root: ResourceStage,
    pub legacy_resource_root: String,
    pub fkb_generation: String,
    pub fkb_generation_manifest_sha256: String,
    pub fkb_generation_id: String,
    pub env: BTreeMap<String, String>,
    pub env_remove: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusCounts {
    pub candidate: u64,
    pub eligible: u64,
    pub applied: u64,
    pub rejected: u64,
    pub ambiguous: u64,
    pub superseded: u64,
}

impl StatusCounts {
    fn add(&mut self, status: &str) {
        match status {
            "candidate" => self.candidate += 1,
            "eligible" => self.eligible += 1,
            "applied" => self.applied += 1,
            "rejected" => self.rejected += 1,
            "ambiguous" => self.ambiguous += 1,
            "superseded" => self.superseded += 1,
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct KnowledgeMetrics {
    pub functions: u64,
    pub functions_with_provenance: u64,
    pub functions_with_knowledge_events: u64,
    pub functions_with_applied: u64,
    pub events: u64,
    pub status: StatusCounts,
    pub by_source: BTreeMap<String, StatusCounts>,
    pub by_kind: BTreeMap<String, StatusCounts>,
    pub application_sites: u64,
    pub applications_by_location: BTreeMap<String, u64>,
    pub duplicate_events: u64,
    pub applied_checked: u64,
    pub applied_correct: u64,
    pub applied_unchecked: u64,
    pub eligible_items: u64,
    pub applied_correct_items: u64,
    pub attribution_verified: u64,
    pub trace_complete_records: u64,
    pub trace_complete_applied: u64,
    pub conflict_functions: u64,
    pub conflict_events: u64,
    pub knowledge_precision: Option<f64>,
    pub knowledge_recall: Option<f64>,
    pub application_rate: f64,
    pub attribution_accuracy: Option<f64>,
    pub conflict_rate: Option<f64>,
    pub conflict_event_rate: Option<f64>,
    pub trace_completeness: Option<f64>,
    pub trace_completeness_applied: Option<f64>,
    pub wrong_knowledge_rate: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct QualityMetrics {
    pub rows: u64,
    pub scored: u64,
    pub perfect: u64,
    pub perfect_rate: Option<f64>,
    pub branching_rows: u64,
    pub branching_perfect: u64,
    pub strict_perfect: u64,
    pub joern_perfect: u64,
    pub types_perfect: u64,
    pub types_perfect_rate: Option<f64>,
    pub distance: f64,
    pub unscored: u64,
    pub failures: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CostMetrics {
    pub decompile_wall_s: f64,
    pub decompile_cpu_s: f64,
    pub cpu_ms_per_function: f64,
    pub peak_rss_mb: f64,
    pub score_wall_s: f64,
    pub tool_calls: u64,
    pub failed_calls: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct VariantReport {
    pub label: String,
    pub cli_sha256: String,
    pub scorer: String,
    pub corpus_id: String,
    pub quality: QualityMetrics,
    pub cost: CostMetrics,
    pub knowledge: KnowledgeMetrics,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProvenanceOverhead {
    pub on_label: String,
    pub off_label: String,
    pub rows_compared: u64,
    pub rows_identical: bool,
    pub outputs_identical: bool,
    pub changed_outputs: u64,
    pub cpu_ms_per_function_on: f64,
    pub cpu_ms_per_function_off: f64,
    pub cpu_ms_per_function_delta: f64,
    pub cpu_overhead_pct: Option<f64>,
    pub wall_s_on: f64,
    pub wall_s_off: f64,
    pub wall_s_delta: f64,
    pub peak_rss_mb_on: f64,
    pub peak_rss_mb_off: f64,
    pub peak_rss_mb_delta: f64,
    pub provenance_events_on: u64,
    pub provenance_events_off: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct AblationReport {
    pub schema: String,
    pub label: String,
    pub corpus: String,
    pub corpus_id: String,
    pub cli: String,
    pub cli_sha256: String,
    pub repo_commit: String,
    pub repo_dirty: bool,
    pub scorer: String,
    pub budget: u64,
    pub jobs: usize,
    pub builds: Vec<String>,
    pub only: Option<String>,
    pub legacy_resource_root: String,
    pub legacy_resource_root_sha256: String,
    pub fkb_generation: String,
    pub fkb_generation_manifest_sha256: String,
    pub fkb_generation_id: String,
    pub variants: BTreeMap<String, VariantReport>,
    pub provenance_overhead: Option<ProvenanceOverhead>,
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn token_in_text(text: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let bytes = text.as_bytes();
    let token_bytes = token.as_bytes();
    let mut start = 0usize;
    while let Some(offset) = text[start..].find(token) {
        let index = start + offset;
        let before_ok = index == 0 || !is_ident(bytes[index - 1] as char);
        let after = index + token_bytes.len();
        let after_ok = after >= bytes.len() || !is_ident(bytes[after] as char);
        if before_ok && after_ok {
            return true;
        }
        start = index + 1;
        if start >= text.len() {
            break;
        }
    }
    false
}

fn status_add(counts: &mut StatusCounts, status: &str) {
    counts.add(status);
}

fn list_files(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("read_dir {}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            list_files(&path, base, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

fn dir_fingerprint(dir: &Path) -> Result<(u64, String)> {
    let mut files = Vec::new();
    list_files(dir, dir, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut text = String::new();
    for (rel, path) in &files {
        let sha = crate::manifest::sha256_file(path)?;
        text.push_str(rel);
        text.push('\0');
        text.push_str(&sha);
        text.push('\n');
    }
    Ok((
        files.len() as u64,
        crate::manifest::sha256_bytes(text.as_bytes()),
    ))
}

fn reset_dir(path: &Path) -> Result<()> {
    if path.exists() {
        std::fs::remove_dir_all(path).with_context(|| format!("remove {}", path.display()))?;
    }
    std::fs::create_dir_all(path).with_context(|| format!("create {}", path.display()))
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    let mut files = Vec::new();
    list_files(src, src, &mut files)?;
    for (rel, path) in files {
        let target = dst.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        std::fs::copy(&path, &target)
            .with_context(|| format!("copy {} -> {}", path.display(), target.display()))?;
    }
    Ok(())
}

fn stage_resource_root(root: &Path, legacy: Option<&Path>) -> Result<ResourceStage> {
    reset_dir(root)?;
    for dir in [
        root.join("databases/functions"),
        root.join("databases/types"),
        root.join("signatures/fid"),
    ] {
        std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    }
    if let Some(legacy) = legacy {
        for kind in LEGACY_RESOURCE_DIRS {
            let src = legacy.join("databases").join(kind);
            if src.is_dir() {
                copy_tree(&src, &root.join("databases").join(kind))?;
            }
        }
        let legacy_signatures = legacy.join("signatures");
        if legacy_signatures.is_dir() {
            reset_dir(&root.join("signatures"))?;
            copy_tree(&legacy_signatures, &root.join("signatures"))?;
            std::fs::create_dir_all(root.join("signatures/fid"))?;
        }
    }
    let (files, sha256) = dir_fingerprint(root)?;
    Ok(ResourceStage {
        root: std::fs::canonicalize(root)
            .unwrap_or_else(|_| root.to_path_buf())
            .display()
            .to_string(),
        files,
        sha256,
    })
}

fn clean_env_remove() -> Vec<String> {
    CLEAN_ENV_REMOVE.iter().map(|s| (*s).to_string()).collect()
}

fn variant_env(def: &VariantDef, fkb_generation: &str) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    if def.provenance {
        env.insert("FISSION_KNOWLEDGE_PROVENANCE".into(), "1".into());
        env.insert("FISSION_KNOWLEDGE_PROVENANCE_LEGACY".into(), "1".into());
    } else {
        env.insert("FISSION_KNOWLEDGE_PROVENANCE".into(), "0".into());
        env.insert("FISSION_KNOWLEDGE_PROVENANCE_LEGACY".into(), "0".into());
    }
    if def.fkb {
        env.insert("FISSION_FKB_GENERATION".into(), fkb_generation.to_string());
    }
    env
}

#[derive(Deserialize)]
struct CheckpointRecords {
    records: Vec<Record>,
}

fn run_records(run: &Path) -> Result<BTreeMap<RowKey, Record>> {
    let mut files = Vec::new();
    let bin = run.join("bin");
    if bin.is_dir() {
        rows::walk_sorted(&bin, &mut |path| {
            if path.extension().is_some_and(|ext| ext == "json") {
                files.push(path.to_path_buf());
            }
        })?;
    }
    let mut out = BTreeMap::new();
    for file in files {
        let rel = file.strip_prefix(&bin).unwrap_or(&file);
        let comps: Vec<_> = rel.components().collect();
        if comps.len() < 3 {
            continue;
        }
        let build = comps[0].as_os_str().to_string_lossy().into_owned();
        let project = comps[1].as_os_str().to_string_lossy().into_owned();
        let (arch, compiler, config) = rows::split_build(&build)?;
        let checkpoint: CheckpointRecords = serde_json::from_slice(
            &std::fs::read(&file).with_context(|| format!("read {}", file.display()))?,
        )
        .with_context(|| format!("parse {}", file.display()))?;
        for record in checkpoint.records {
            let key = RowKey {
                project: project.clone(),
                arch: arch.clone(),
                compiler: compiler.clone(),
                config: config.clone(),
                binary: record.binary.clone(),
                function: record.function.clone(),
            };
            out.insert(key, record);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SignatureParam {
    type_name: String,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SignatureInfo {
    return_type: String,
    params: Vec<SignatureParam>,
}

fn normalize_type(text: &str) -> String {
    let mut parts = Vec::new();
    let mut word = String::new();
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !word.is_empty() {
                parts.push(std::mem::take(&mut word));
            }
        } else if ch == '*' {
            if !word.is_empty() {
                parts.push(std::mem::take(&mut word));
            }
            parts.push("*".into());
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        parts.push(word);
    }
    let mut out = String::new();
    for part in parts {
        if part == "*" {
            out.push('*');
            continue;
        }
        if !out.is_empty() && !out.ends_with('*') && !out.ends_with('(') && !out.ends_with('[') {
            out.push(' ');
        }
        out.push_str(&part);
    }
    out
}

fn declarator_parts(node: Node<'_>, src: &str) -> (String, String) {
    match node.kind() {
        "identifier" => (csyntax::text(node, src).to_string(), String::new()),
        "pointer_declarator" | "abstract_pointer_declarator" => {
            let child = node
                .child_by_field_name("declarator")
                .or_else(|| node.named_child(0));
            let (name, suffix) = child.map(|n| declarator_parts(n, src)).unwrap_or_default();
            (name, format!("*{suffix}"))
        }
        "parenthesized_declarator" | "attributed_declarator" | "init_declarator" => {
            let child = node
                .child_by_field_name("declarator")
                .or_else(|| node.named_child(0));
            child.map(|n| declarator_parts(n, src)).unwrap_or_default()
        }
        "array_declarator" => {
            let child = node.child_by_field_name("declarator");
            let (name, _suffix) = child.map(|n| declarator_parts(n, src)).unwrap_or_default();
            (name, "*".to_string())
        }
        "function_declarator" => {
            let child = node.child_by_field_name("declarator");
            child.map(|n| declarator_parts(n, src)).unwrap_or_default()
        }
        _ => {
            let mut stack = vec![node];
            let mut found = String::new();
            while let Some(n) = stack.pop() {
                if n.kind() == "identifier" {
                    found = csyntax::text(n, src).to_string();
                }
                let mut cursor = n.walk();
                let children: Vec<_> = n.named_children(&mut cursor).collect();
                stack.extend(children.into_iter().rev());
            }
            (found, String::new())
        }
    }
}

fn signature_info(def: Node<'_>, src: &str) -> Option<SignatureInfo> {
    let mut declarator = def.child_by_field_name("declarator")?;
    let mut return_suffix = String::new();
    loop {
        match declarator.kind() {
            "pointer_declarator" => {
                return_suffix.push('*');
                declarator = declarator
                    .child_by_field_name("declarator")
                    .or_else(|| declarator.named_child(0))?;
            }
            "parenthesized_declarator" | "attributed_declarator" => {
                declarator = declarator
                    .child_by_field_name("declarator")
                    .or_else(|| declarator.named_child(0))?;
            }
            "function_declarator" => break,
            _ => return None,
        }
    }
    let type_node = def.child_by_field_name("type");
    let base = type_node.map(|n| csyntax::text(n, src)).unwrap_or("");
    let return_type = normalize_type(&format!("{base}{}", return_suffix));
    let params_node = declarator.child_by_field_name("parameters")?;
    let mut params = Vec::new();
    let mut cursor = params_node.walk();
    for child in params_node.named_children(&mut cursor) {
        if child.kind() != "parameter_declaration" {
            continue;
        }
        let ty = child.child_by_field_name("type")?;
        let decl = child.child_by_field_name("declarator");
        let ty_text = csyntax::text(ty, src);
        if decl.is_none() && ty_text.trim() == "void" {
            continue;
        }
        let (name, suffix) = decl
            .map(|node| declarator_parts(node, src))
            .unwrap_or_default();
        let type_name = normalize_type(&format!("{ty_text}{suffix}"));
        params.push(SignatureParam { type_name, name });
    }
    Some(SignatureInfo {
        return_type,
        params,
    })
}

fn output_signature(code: &str, function: &str) -> Option<SignatureInfo> {
    let tree = csyntax::parse(code).ok()?;
    let def = csyntax::output_function(&tree, code, function)?;
    signature_info(def, code)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TypeEquivalence {
    Equal,
    Different,
    Unknown,
}

fn split_type(type_name: &str) -> (String, usize) {
    let trimmed = type_name.trim_end();
    let stars = trimmed.chars().rev().take_while(|c| *c == '*').count();
    let base = trimmed[..trimmed.len() - stars].trim().to_string();
    (base, stars)
}

fn canonical_builtin_type(base: &str) -> Option<String> {
    let tokens: Vec<String> = base.split_whitespace().map(str::to_string).collect();
    const SPECIFIERS: &[&str] = &[
        "void", "char", "short", "int", "long", "signed", "unsigned", "float", "double", "_Bool",
        "bool", "const", "volatile", "restrict",
    ];
    if tokens.is_empty()
        || !tokens
            .iter()
            .all(|token| SPECIFIERS.contains(&token.as_str()))
    {
        return None;
    }
    let mut tokens = tokens;
    if tokens.len() > 1 && tokens.iter().any(|t| t == "int") {
        tokens.retain(|t| t != "int");
    }
    if tokens.len() > 1
        && tokens.iter().any(|t| t == "signed")
        && !tokens.iter().any(|t| t == "char")
    {
        tokens.retain(|t| t != "signed");
    }
    if tokens.is_empty() {
        return Some("int".into());
    }
    tokens.sort();
    Some(tokens.join(" "))
}

fn type_equivalence(left: &str, right: &str) -> TypeEquivalence {
    let (left_base, left_stars) = split_type(left);
    let (right_base, right_stars) = split_type(right);
    if left_base == right_base {
        return if left_stars == right_stars {
            TypeEquivalence::Equal
        } else {
            TypeEquivalence::Different
        };
    }
    match (
        canonical_builtin_type(&left_base),
        canonical_builtin_type(&right_base),
    ) {
        (Some(left_canonical), Some(right_canonical)) => {
            if left_canonical == right_canonical && left_stars == right_stars {
                TypeEquivalence::Equal
            } else {
                TypeEquivalence::Different
            }
        }
        _ => TypeEquivalence::Unknown,
    }
}

fn combine_equivalence(current: TypeEquivalence, next: TypeEquivalence) -> TypeEquivalence {
    use TypeEquivalence::*;
    match (current, next) {
        (Different, _) | (_, Different) => Different,
        (Unknown, _) | (_, Unknown) => Unknown,
        (Equal, Equal) => Equal,
    }
}

fn prototype_event_correct(
    event: &KnowledgeRecord,
    source: &SignatureInfo,
    output: &SignatureInfo,
) -> Option<bool> {
    let mut result = TypeEquivalence::Equal;
    let mut covered = BTreeSet::new();
    for application in &event.applications {
        match application.location.as_str() {
            "param_name" => {
                let Some(index) = application.parameter_index else {
                    return Some(false);
                };
                if index >= source.params.len() || index >= output.params.len() {
                    return Some(false);
                }
                let source_param = &source.params[index];
                let output_param = &output.params[index];
                let claimed = application.field_name.as_deref();
                if !source_param.name.is_empty() && claimed != Some(source_param.name.as_str()) {
                    return Some(false);
                }
                if !output_param.name.is_empty() && claimed != Some(output_param.name.as_str()) {
                    return Some(false);
                }
                covered.insert(index);
            }
            "param_type" => {
                let Some(index) = application.parameter_index else {
                    return Some(false);
                };
                if index >= source.params.len() || index >= output.params.len() {
                    return Some(false);
                }
                result = combine_equivalence(
                    result,
                    type_equivalence(
                        &source.params[index].type_name,
                        &output.params[index].type_name,
                    ),
                );
                covered.insert(index);
            }
            "return_type" => {
                result = combine_equivalence(
                    result,
                    type_equivalence(&source.return_type, &output.return_type),
                );
            }
            _ => return Some(false),
        }
    }
    if covered.len() != source.params.len() {
        return Some(false);
    }
    match result {
        TypeEquivalence::Equal => Some(true),
        TypeEquivalence::Different => Some(false),
        TypeEquivalence::Unknown => None,
    }
}

fn prototype_correct(
    event: &KnowledgeRecord,
    row: Option<&Row>,
    source_sig: Option<&SignatureInfo>,
    output_sig: Option<&SignatureInfo>,
) -> Option<bool> {
    if let (Some(source), Some(output)) = (source_sig, output_sig) {
        return prototype_event_correct(event, source, output);
    }
    // No source/output signature could be parsed (for example a macro-only
    // definition): fall back to arity when the row has a DWARF type score.
    let types = row?.types.as_ref()?;
    Some(types.params_output == types.params_truth)
}

fn applied_correctness(
    event: &KnowledgeRecord,
    record: &Record,
    row: Option<&Row>,
    source_sig: Option<&SignatureInfo>,
    output_sig: Option<&SignatureInfo>,
) -> Option<bool> {
    if event.kind == "function_name" {
        let claimed = event.name.as_deref().unwrap_or_default();
        let truth = record.function.as_str();
        let final_name = record.name.as_deref();
        return Some(claimed == truth && final_name.is_none_or(|name| name == claimed));
    }
    if event.kind == "prototype" {
        return prototype_correct(event, row, source_sig, output_sig);
    }
    if event.kind == "struct_fields" {
        let code = record.code.as_deref().unwrap_or_default();
        let fields: Vec<&str> = event
            .applications
            .iter()
            .filter_map(|app| app.field_name.as_deref())
            .collect();
        if fields.is_empty() {
            return None;
        }
        // A promoted layout reports every field of the aggregate, including
        // fields this function does not access; require the rendered output to
        // use at least one applied field name rather than all of them.
        return Some(fields.iter().any(|field| token_in_text(code, field)));
    }
    None
}

fn attribution_verified(event: &KnowledgeRecord, record: &Record) -> bool {
    if !matches!(
        event.kind.as_str(),
        "function_name" | "prototype" | "struct_fields"
    ) {
        return false;
    }
    let target_ok = event
        .target_address
        .is_none_or(|address| address == record.address);
    let source_ok = if event.is_fkb() {
        event.provenance.as_ref().is_some_and(|provenance| {
            !provenance.entity_id.is_empty()
                && !provenance.record_id.is_empty()
                && !provenance.claims.is_empty()
                && is_sha256(&provenance.generation_manifest_sha256)
        })
    } else {
        event.is_legacy()
    };
    let location_ok = event
        .location
        .as_deref()
        .is_some_and(|location| !location.is_empty());
    let name_ok = if event.kind == "function_name" {
        let claimed = event.name.as_deref();
        let final_name = record.name.as_deref();
        claimed.is_some() && final_name.is_some_and(|final_name| claimed == Some(final_name))
    } else {
        true
    };
    let applications_ok = if matches!(event.kind.as_str(), "prototype" | "struct_fields") {
        !event.applications.is_empty()
    } else {
        true
    };
    target_ok && source_ok && location_ok && name_ok && applications_ok
}

fn is_conflict_event(event: &KnowledgeRecord) -> bool {
    if event.status == "ambiguous" {
        return true;
    }
    if event.status == "superseded" || event.status == "rejected" {
        return event
            .reason
            .as_deref()
            .is_some_and(|reason| reason.to_ascii_lowercase().contains("conflict"));
    }
    false
}

fn rate(numerator: u64, denominator: u64) -> Option<f64> {
    (denominator > 0).then(|| numerator as f64 / denominator as f64)
}

fn knowledge_metrics(
    root: &Path,
    source_paths: &BTreeMap<RowKey, String>,
    records: &BTreeMap<RowKey, Record>,
    rows: &BTreeMap<RowKey, Row>,
) -> KnowledgeMetrics {
    let mut metrics = KnowledgeMetrics {
        functions: records.len() as u64,
        ..KnowledgeMetrics::default()
    };
    let mut needed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (key, record) in records {
        let has_applied_prototype = record.knowledge_provenance.as_ref().is_some_and(|events| {
            events
                .iter()
                .any(|event| event.status == "applied" && event.kind == "prototype")
        });
        if has_applied_prototype {
            if let Some(source_path) = source_paths.get(key) {
                needed
                    .entry(source_path.clone())
                    .or_default()
                    .insert(record.function.clone());
            }
        }
    }
    let mut source_signatures: BTreeMap<(String, String), Option<SignatureInfo>> = BTreeMap::new();
    for (source_path, functions) in needed {
        let text = std::fs::read_to_string(root.join(&source_path)).ok();
        let tree = text.as_deref().and_then(|text| csyntax::parse(text).ok());
        let defs = tree
            .as_ref()
            .zip(text.as_deref())
            .map(|(tree, text)| csyntax::definitions(tree, text));
        for function in functions {
            let signature = defs.as_ref().and_then(|defs| {
                let text = text.as_deref()?;
                let node = (*defs.get(&function)?)?;
                signature_info(node, text)
            });
            source_signatures.insert((source_path.clone(), function), signature);
        }
    }
    let mut output_signatures: BTreeMap<RowKey, Option<SignatureInfo>> = BTreeMap::new();
    let mut eligible_items: HashSet<(u64, String, String)> = HashSet::new();
    let mut applied_correct_items: HashSet<(u64, String, String)> = HashSet::new();
    let mut seen_events: HashSet<(u64, String, String, String, String, String)> = HashSet::new();
    for (key, record) in records {
        let Some(events) = record.knowledge_provenance.as_ref() else {
            continue;
        };
        if events.is_empty() {
            continue;
        }
        metrics.functions_with_provenance += 1;
        let mut any_event = false;
        let mut any_applied = false;
        let mut any_conflict = false;
        let source_sig = source_paths
            .get(key)
            .and_then(|path| source_signatures.get(&(path.clone(), record.function.clone())))
            .and_then(|sig| sig.as_ref());
        let output_sig = if events
            .iter()
            .any(|event| event.status == "applied" && event.kind == "prototype")
        {
            output_signatures
                .entry(key.clone())
                .or_insert_with(|| {
                    record
                        .code
                        .as_deref()
                        .and_then(|code| output_signature(code, &record.function))
                })
                .as_ref()
        } else {
            None
        };
        for event in events {
            any_event = true;
            metrics.events += 1;
            metrics.status.add(&event.status);
            status_add(
                metrics.by_source.entry(event.source.clone()).or_default(),
                &event.status,
            );
            status_add(
                metrics.by_kind.entry(event.kind.clone()).or_default(),
                &event.status,
            );
            let identity = (
                record.address,
                event.kind.clone(),
                event.status.clone(),
                event.source.clone(),
                event.name.clone().unwrap_or_default(),
                event
                    .provenance
                    .as_ref()
                    .map(|p| format!("{}:{}", p.entity_id, p.record_id))
                    .unwrap_or_default(),
            );
            if !seen_events.insert(identity) {
                metrics.duplicate_events += 1;
            }
            if event.trace_complete() {
                metrics.trace_complete_records += 1;
            }
            if is_conflict_event(event) {
                any_conflict = true;
                metrics.conflict_events += 1;
            }
            if event.status == "eligible" {
                eligible_items.insert((
                    record.address,
                    event.kind.clone(),
                    event.name.clone().unwrap_or_default(),
                ));
            }
            if event.status == "applied" {
                any_applied = true;
                metrics.application_sites += event.applications.len() as u64;
                for app in &event.applications {
                    *metrics
                        .applications_by_location
                        .entry(app.location.clone())
                        .or_default() += 1;
                }
                if event.trace_complete() {
                    metrics.trace_complete_applied += 1;
                }
                if attribution_verified(event, record) {
                    metrics.attribution_verified += 1;
                }
                let row = rows.get(key);
                match applied_correctness(event, record, row, source_sig, output_sig) {
                    Some(correct) => {
                        metrics.applied_checked += 1;
                        if correct {
                            metrics.applied_correct += 1;
                            applied_correct_items.insert((
                                record.address,
                                event.kind.clone(),
                                event.name.clone().unwrap_or_default(),
                            ));
                        }
                    }
                    None => metrics.applied_unchecked += 1,
                }
            }
        }
        if any_event {
            metrics.functions_with_knowledge_events += 1;
        }
        if any_applied {
            metrics.functions_with_applied += 1;
        }
        if any_conflict {
            metrics.conflict_functions += 1;
        }
    }
    metrics.eligible_items = eligible_items.len() as u64;
    metrics.applied_correct_items = applied_correct_items.len() as u64;
    metrics.knowledge_precision = rate(metrics.applied_correct, metrics.applied_checked);
    metrics.knowledge_recall = rate(metrics.applied_correct_items, metrics.eligible_items);
    metrics.application_rate = if metrics.functions > 0 {
        metrics.functions_with_applied as f64 / metrics.functions as f64
    } else {
        0.0
    };
    metrics.attribution_accuracy = rate(metrics.attribution_verified, metrics.status.applied);
    metrics.conflict_rate = rate(
        metrics.conflict_functions,
        metrics.functions_with_knowledge_events,
    );
    metrics.conflict_event_rate = rate(metrics.conflict_events, metrics.events);
    metrics.trace_completeness = rate(metrics.trace_complete_records, metrics.events);
    metrics.trace_completeness_applied =
        rate(metrics.trace_complete_applied, metrics.status.applied);
    metrics.wrong_knowledge_rate = metrics.knowledge_precision.map(|precision| 1.0 - precision);
    metrics
}

fn variant_report(
    root: &Path,
    source_paths: &BTreeMap<RowKey, String>,
    run: &Path,
    input: &VariantInput,
) -> Result<(VariantReport, BTreeMap<RowKey, Row>)> {
    let rep = sweep::report(run)?;
    let rows = sweep::read_rows(run)?;
    let records = run_records(run)?;
    let quality = QualityMetrics {
        rows: rep.overall.rows,
        scored: rep.overall.scored,
        perfect: rep.overall.perfect,
        perfect_rate: rate(rep.overall.perfect, rep.overall.rows),
        branching_rows: rep.overall.branching_rows,
        branching_perfect: rep.overall.branching_perfect,
        strict_perfect: rep.overall.strict_perfect,
        joern_perfect: rep.overall.joern_perfect,
        types_perfect: rep.overall.types_perfect,
        types_perfect_rate: rate(rep.overall.types_perfect, rep.overall.rows),
        distance: rep.overall.distance,
        unscored: rep.unscored,
        failures: rep.failures.clone(),
    };
    let cost = CostMetrics {
        decompile_wall_s: rep.timing.decompile_wall_s,
        decompile_cpu_s: rep.timing.decompile_cpu_s,
        cpu_ms_per_function: rep.timing.cpu_ms_per_function,
        peak_rss_mb: rep.timing.max_rss_mb,
        score_wall_s: rep.timing.score_wall_s,
        tool_calls: rep.timing.tool_calls,
        failed_calls: rep.timing.failed_calls,
    };
    let knowledge = knowledge_metrics(root, source_paths, &records, &rows);
    Ok((
        VariantReport {
            label: input.label.clone(),
            cli_sha256: rep.cli_sha256,
            scorer: rep.scorer,
            corpus_id: rep.corpus_id,
            quality,
            cost,
            knowledge,
        },
        rows,
    ))
}

fn outputs_identical(a: &BTreeMap<RowKey, Row>, b: &BTreeMap<RowKey, Row>) -> (bool, u64, u64) {
    let keys: BTreeSet<&RowKey> = a.keys().chain(b.keys()).collect();
    let mut changed = 0u64;
    for key in &keys {
        let same = match (a.get(*key), b.get(*key)) {
            (Some(left), Some(right)) => {
                left.outcome == right.outcome
                    && left.code_sha256 == right.code_sha256
                    && left.failure == right.failure
            }
            _ => false,
        };
        if !same {
            changed += 1;
        }
    }
    (changed == 0, keys.len() as u64, changed)
}

pub fn run(a: &AblationArgs) -> Result<PathBuf> {
    let base = a.runs.join(&a.label);
    std::fs::create_dir_all(&base)?;

    let fkb_manifest = a.fkb_generation.join("generation.json");
    if !fkb_manifest.is_file() {
        bail!(
            "FKB generation {} has no generation.json",
            a.fkb_generation.display()
        );
    }
    let fkb_generation =
        std::fs::canonicalize(&a.fkb_generation).unwrap_or_else(|_| a.fkb_generation.clone());
    let fkb_generation_str = fkb_generation.display().to_string();
    let fkb_manifest_sha = crate::manifest::sha256_file(&fkb_manifest)?;
    let generation_json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&fkb_manifest)?)?;
    let fkb_generation_id = generation_json
        .get("generation_id")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();

    let legacy_root = std::fs::canonicalize(&a.legacy_resource_root)
        .unwrap_or_else(|_| a.legacy_resource_root.clone());
    if !legacy_root.join("databases/functions").is_dir()
        && !legacy_root.join("databases/types").is_dir()
        && !legacy_root.join("signatures/functions").is_dir()
        && !legacy_root.join("signatures/types").is_dir()
    {
        bail!(
            "legacy resource root {} has no legacy databases/functions or databases/types",
            legacy_root.display()
        );
    }
    let legacy_sha = {
        let mut parts = Vec::new();
        for rel in [
            "databases/functions",
            "databases/types",
            "signatures/functions",
            "signatures/types",
        ] {
            let (files, sha) = dir_fingerprint(&legacy_root.join(rel))?;
            if files > 0 {
                parts.push(format!("{rel}:{files}:{sha}"));
            }
        }
        crate::manifest::sha256_bytes(parts.join("\n").as_bytes())
    };

    let empty_stage = stage_resource_root(&base.join("resources/empty"), None)?;
    let legacy_stage = stage_resource_root(&base.join("resources/legacy"), Some(&legacy_root))?;

    let mut defs: Vec<VariantDef> = VARIANTS.to_vec();
    if a.provenance_overhead {
        defs.push(PROVIDENCE_OFF_VARIANT);
    }

    let source_paths: BTreeMap<RowKey, String> = crate::dataset::targets(&a.root)?
        .into_iter()
        .map(|target| (target.key, target.source_path))
        .collect();
    let mut variants = BTreeMap::new();
    let mut all_rows: BTreeMap<String, BTreeMap<RowKey, Row>> = BTreeMap::new();
    let mut all_inputs: BTreeMap<String, VariantInput> = BTreeMap::new();
    let mut shared_meta: Option<(String, String, String)> = None;
    for def in &defs {
        let stage = if def.legacy {
            &legacy_stage
        } else {
            &empty_stage
        };
        let input = VariantInput {
            label: def.name.to_string(),
            resource_root: stage.clone(),
            legacy_resource_root: legacy_root.display().to_string(),
            fkb_generation: fkb_generation_str.clone(),
            fkb_generation_manifest_sha256: fkb_manifest_sha.clone(),
            fkb_generation_id: fkb_generation_id.clone(),
            env: variant_env(def, &fkb_generation_str),
            env_remove: clean_env_remove(),
        };
        let run_dir = base.join(def.name);
        let input_path = run_dir.join("input.json");
        if !a.force && input_path.is_file() {
            let old: VariantInput = serde_json::from_slice(&std::fs::read(&input_path)?)?;
            if old != input {
                bail!(
                    "ablation run {} was made with different resources or environment; \
                     use another --label or --force",
                    run_dir.display()
                );
            }
        }
        let sweep_args = sweep::RunArgs {
            root: a.root.clone(),
            cli: a.cli.clone(),
            repo: a.repo.clone(),
            label: def.name.to_string(),
            runs: base.clone(),
            resource_root: Some(stage.root.clone().into()),
            jobs: a.jobs,
            builds: a.builds.clone(),
            only: a.only.clone(),
            binary_timeout_s: a.binary_timeout_s,
            function_timeout_s: a.function_timeout_s,
            budget: a.budget,
            force: a.force,
            env: input
                .env
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            env_remove: input.env_remove.clone(),
        };
        let run = sweep::run(&sweep_args)?;
        if let Some(parent) = input_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&input_path, serde_json::to_vec_pretty(&input)?)?;
        let (variant, rows) = variant_report(&a.root, &source_paths, &run, &input)?;
        let meta_key = (
            variant.cli_sha256.clone(),
            variant.scorer.clone(),
            variant.corpus_id.clone(),
        );
        if let Some(existing) = &shared_meta {
            if existing != &meta_key {
                bail!(
                    "variant {} differs in cli/scorer/corpus identity from earlier variants",
                    def.name
                );
            }
        } else {
            shared_meta = Some(meta_key);
        }
        all_rows.insert(def.name.to_string(), rows);
        all_inputs.insert(def.name.to_string(), input);
        variants.insert(def.name.to_string(), variant);
    }

    let overhead = if a.provenance_overhead {
        let on = &variants["combined"];
        let off = &variants["combined-prov-off"];
        let rows_on = &all_rows["combined"];
        let rows_off = &all_rows["combined-prov-off"];
        let (outputs_identical, rows_compared, changed_outputs) =
            outputs_identical(rows_on, rows_off);
        let rows_identical = rows_on == rows_off;
        let cpu_delta = on.cost.cpu_ms_per_function - off.cost.cpu_ms_per_function;
        Some(ProvenanceOverhead {
            on_label: "combined".into(),
            off_label: "combined-prov-off".into(),
            rows_compared,
            rows_identical,
            outputs_identical,
            changed_outputs,
            cpu_ms_per_function_on: on.cost.cpu_ms_per_function,
            cpu_ms_per_function_off: off.cost.cpu_ms_per_function,
            cpu_ms_per_function_delta: cpu_delta,
            cpu_overhead_pct: (off.cost.cpu_ms_per_function > 0.0)
                .then(|| 100.0 * cpu_delta / off.cost.cpu_ms_per_function),
            wall_s_on: on.cost.decompile_wall_s,
            wall_s_off: off.cost.decompile_wall_s,
            wall_s_delta: on.cost.decompile_wall_s - off.cost.decompile_wall_s,
            peak_rss_mb_on: on.cost.peak_rss_mb,
            peak_rss_mb_off: off.cost.peak_rss_mb,
            peak_rss_mb_delta: on.cost.peak_rss_mb - off.cost.peak_rss_mb,
            provenance_events_on: on.knowledge.events,
            provenance_events_off: off.knowledge.events,
        })
    } else {
        None
    };

    let first_input = all_inputs
        .get("baseline")
        .context("missing baseline ablation input")?;
    let first_variant = variants
        .get("baseline")
        .context("missing baseline ablation report")?;
    let repo_git = sweep::git(&a.repo);
    let report = AblationReport {
        schema: "freshbench/kb-ablation/1".into(),
        label: a.label.clone(),
        corpus: a.root.display().to_string(),
        corpus_id: first_variant.corpus_id.clone(),
        cli: a.cli.display().to_string(),
        cli_sha256: first_variant.cli_sha256.clone(),
        repo_commit: repo_git.commit,
        repo_dirty: repo_git.dirty,
        scorer: first_variant.scorer.clone(),
        budget: a.budget,
        jobs: a.jobs,
        builds: a.builds.clone(),
        only: a.only.clone(),
        legacy_resource_root: first_input.legacy_resource_root.clone(),
        legacy_resource_root_sha256: legacy_sha,
        fkb_generation: first_input.fkb_generation.clone(),
        fkb_generation_manifest_sha256: first_input.fkb_generation_manifest_sha256.clone(),
        fkb_generation_id: first_input.fkb_generation_id.clone(),
        variants,
        provenance_overhead: overhead,
    };
    std::fs::write(
        base.join("ablation.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    std::fs::write(base.join("ablation.md"), render_report(&report))?;
    Ok(base)
}

fn opt_pct(value: Option<f64>) -> String {
    value.map_or_else(|| "-".into(), |v| format!("{:.1}%", 100.0 * v))
}
fn opt_ratio(value: Option<f64>) -> String {
    value.map_or_else(|| "-".into(), |v| format!("{v:.3}"))
}

pub fn render_report(r: &AblationReport) -> String {
    let mut s = format!(
        "# KB ablation {}\n\n- schema `{}`\n- corpus `{}` (`{}`)\n- fission_cli sha256 `{}` at `{}`{}\n- scorer `{}`, budget {}, {} job(s)\n- legacy resource root `{}` (sha256 `{}`)\n- FKB generation `{}` (`{}`, manifest `{}`)\n\n",
        r.label,
        r.schema,
        r.corpus,
        r.corpus_id,
        &r.cli_sha256[..16.min(r.cli_sha256.len())],
        r.repo_commit,
        if r.repo_dirty { " (dirty)" } else { "" },
        r.scorer,
        r.budget,
        r.jobs,
        r.legacy_resource_root,
        r.legacy_resource_root_sha256,
        r.fkb_generation_id,
        r.fkb_generation,
        &r.fkb_generation_manifest_sha256[..16.min(r.fkb_generation_manifest_sha256.len())],
    );
    s += "| variant | rows | scored | perfect | perfect % | types perfect % | mean GED | CPU ms/fn | peak RSS MB | app rate | precision | recall | attribution | conflict | trace | wrong KB |\n";
    s += "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n";
    for (name, v) in &r.variants {
        let k = &v.knowledge;
        let q = &v.quality;
        s += &format!(
            "| {name} | {} | {} | {} | {} | {} | {:.1} | {:.1} | {:.1} | {} | {} | {} | {} | {} | {} | {} |\n",
            q.rows,
            q.scored,
            q.perfect,
            opt_pct(q.perfect_rate),
            opt_pct(q.types_perfect_rate),
            if q.scored > 0 {
                q.distance / q.scored as f64
            } else {
                0.0
            },
            v.cost.cpu_ms_per_function,
            v.cost.peak_rss_mb,
            opt_pct(Some(k.application_rate)),
            opt_ratio(k.knowledge_precision),
            opt_ratio(k.knowledge_recall),
            opt_ratio(k.attribution_accuracy),
            opt_ratio(k.conflict_rate),
            opt_ratio(k.trace_completeness),
            opt_ratio(k.wrong_knowledge_rate),
        );
    }
    s += "\n## Knowledge events\n\n| variant | functions | with events | with applied | events | candidate | eligible | applied | rejected | ambiguous | superseded | application sites | duplicate events |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n";
    for (name, v) in &r.variants {
        let k = &v.knowledge;
        let st = &k.status;
        s += &format!(
            "| {name} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
            k.functions,
            k.functions_with_knowledge_events,
            k.functions_with_applied,
            k.events,
            st.candidate,
            st.eligible,
            st.applied,
            st.rejected,
            st.ambiguous,
            st.superseded,
            k.application_sites,
            k.duplicate_events,
        );
    }
    s += "\n## Events by source\n\n| variant | source | candidate | eligible | applied | rejected | ambiguous | superseded |\n|---|---|---:|---:|---:|---:|---:|---:|\n";
    for (name, v) in &r.variants {
        for (source, st) in &v.knowledge.by_source {
            s += &format!(
                "| {name} | {source} | {} | {} | {} | {} | {} | {} |\n",
                st.candidate, st.eligible, st.applied, st.rejected, st.ambiguous, st.superseded
            );
        }
    }
    if let Some(overhead) = &r.provenance_overhead {
        s += &format!(
            "\n## Provenance overhead\n\n- compared `{}` vs `{}`: {} rows, outputs identical: {}, rows identical: {}, changed outputs: {}\n- CPU ms/function: {:.1} on vs {:.1} off (delta {:+.1} ms, {}); wall: {:.2}s vs {:.2}s; peak RSS: {:.1} MB vs {:.1} MB\n- provenance events: {} on vs {} off\n",
            overhead.on_label,
            overhead.off_label,
            overhead.rows_compared,
            overhead.outputs_identical,
            overhead.rows_identical,
            overhead.changed_outputs,
            overhead.cpu_ms_per_function_on,
            overhead.cpu_ms_per_function_off,
            overhead.cpu_ms_per_function_delta,
            overhead
                .cpu_overhead_pct
                .map_or_else(|| "-".into(), |v| format!("{v:+.1}%")),
            overhead.wall_s_on,
            overhead.wall_s_off,
            overhead.peak_rss_mb_on,
            overhead.peak_rss_mb_off,
            overhead.provenance_events_on,
            overhead.provenance_events_off,
        );
    }
    s += "\nMetric definitions:\n- application rate: functions with at least one applied knowledge event / all functions\n- precision: correct checked applied events / checked applied events (names exact; prototypes against source signatures; struct fields rendered)\n- recall: distinct (address, kind, name) items correctly applied / distinct eligible items\n- attribution: applied events whose source/target/location/application sites verify / applied events\n- conflict rate: functions with an ambiguous or conflict-reason superseded/rejected event / functions with knowledge events\n- trace completeness: records with a complete provenance chain / all knowledge events\n- wrong knowledge rate: 1 - precision over checked applied events\n";
    s += "\nThis is an ablation diagnostic, not a ranked leaderboard result.\n";
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge::{
        KnowledgeApplication, KnowledgeClaimProvenance, KnowledgeProvenance, KnowledgeTrust,
    };

    fn sha() -> String {
        "a".repeat(64)
    }

    fn provenance(domain: &str, record_kind: &str) -> KnowledgeProvenance {
        KnowledgeProvenance {
            generation_id: "phase1/test".into(),
            generation_manifest_sha256: sha(),
            entity_id: format!("entity:{domain}:{record_kind}"),
            record_id: format!("record:{domain}:{record_kind}"),
            domain: domain.into(),
            record_kind: record_kind.into(),
            schema: "test".into(),
            sharing: "build_scoped".into(),
            claims: vec![KnowledgeClaimProvenance {
                dataset_id: "phase1/test/O2".into(),
                record_id: "record".into(),
                claim_sha256: sha(),
                record_sha256: sha(),
                attestation_refs: vec!["attestation:test".into()],
                shard_manifest_sha256: sha(),
            }],
            dataset_ids: vec!["phase1/test/O2".into()],
            build_refs: vec!["build:test".into()],
            target_context: vec![serde_json::json!({"architecture":"x86_64"})],
            evidence_refs: vec!["evidence:test".into()],
            attestation_refs: vec!["attestation:test".into()],
            trust: Some(KnowledgeTrust {
                verification: "tested".into(),
                consumer_policy: "strong_hint".into(),
                scope_id: Some("scope".into()),
                reason: None,
            }),
            language: Some("c".into()),
            library_ref: None,
        }
    }

    fn record(
        status: &str,
        source: &str,
        name: &str,
        provenance: Option<KnowledgeProvenance>,
        apps: Vec<KnowledgeApplication>,
    ) -> KnowledgeRecord {
        KnowledgeRecord {
            kind: "function_name".into(),
            status: status.into(),
            source: source.into(),
            name: Some(name.into()),
            target_address: Some(0x10),
            location: Some("function_name".into()),
            reason: None,
            provenance,
            structural_provenance: None,
            applications: apps,
        }
    }

    fn key(function: &str) -> RowKey {
        RowKey {
            project: "p".into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O2".into(),
            binary: "b".into(),
            function: function.into(),
        }
    }

    fn rec(function: &str, code: &str, name: &str, events: Vec<KnowledgeRecord>) -> Record {
        Record {
            binary: "b".into(),
            function: function.into(),
            address: 0x10,
            code: Some(code.into()),
            error: None,
            evidence: None,
            name: Some(name.into()),
            knowledge_provenance: Some(events),
        }
    }

    #[test]
    fn metrics_count_applied_eligible_conflicts_and_trace() {
        let mut records = BTreeMap::new();
        let mut rows = BTreeMap::new();
        records.insert(
            key("target"),
            rec(
                "target",
                "int target(int x) { return x; }",
                "target",
                vec![
                    record(
                        "candidate",
                        "fkb",
                        "target",
                        Some(provenance("function", "implementation")),
                        vec![],
                    ),
                    record(
                        "eligible",
                        "fkb",
                        "target",
                        Some(provenance("function", "implementation")),
                        vec![],
                    ),
                    record(
                        "applied",
                        "fkb",
                        "target",
                        Some(provenance("function", "implementation")),
                        vec![],
                    ),
                    record("superseded", "legacy_functiondb", "target", None, vec![]),
                ],
            ),
        );
        let p = path();
        rows.insert(key("target"), p);
        let metrics = knowledge_metrics(Path::new(""), &BTreeMap::new(), &records, &rows);
        assert_eq!(metrics.functions, 1);
        assert_eq!(metrics.functions_with_applied, 1);
        assert_eq!(metrics.status.applied, 1);
        assert_eq!(metrics.status.superseded, 1);
        assert_eq!(metrics.applied_checked, 1);
        assert_eq!(metrics.applied_correct, 1);
        assert_eq!(metrics.knowledge_precision, Some(1.0));
        assert_eq!(metrics.knowledge_recall, Some(1.0));
        assert_eq!(metrics.trace_completeness, Some(0.75));
        assert_eq!(metrics.conflict_rate, Some(0.0));
    }

    fn path() -> Row {
        use crate::rows::{Outcome, ROW_SCHEMA};
        Row {
            key: key("target"),
            tool: "fission".into(),
            outcome: Outcome::Scored,
            address: Some(0x10),
            code_sha256: Some(sha()),
            ged: None,
            joern_ged: None,
            types: None,
            recompile: None,
            tags: vec![],
            scorer: "test".into(),
            failure: None,
            source: None,
            evidence: None,
            source_graph: None,
            text: None,
            row_schema: Some(ROW_SCHEMA),
            status: None,
            function_id: None,
            language: Default::default(),
            qualified_name: None,
            linkage_name: None,
        }
    }

    #[test]
    fn staging_cleans_empty_and_copies_only_legacy_databases() {
        let d = tempfile::tempdir().unwrap();
        let legacy = d.path().join("legacy");
        std::fs::create_dir_all(legacy.join("databases/functions")).unwrap();
        std::fs::create_dir_all(legacy.join("databases/types")).unwrap();
        std::fs::write(legacy.join("databases/functions/a.fpk"), b"fn").unwrap();
        std::fs::write(legacy.join("databases/types/t.fpk"), b"ty").unwrap();
        let empty = stage_resource_root(&d.path().join("empty"), None).unwrap();
        assert_eq!(empty.files, 0);
        assert!(d.path().join("empty/databases/functions").is_dir());
        assert!(d.path().join("empty/databases/types").is_dir());
        assert!(d.path().join("empty/signatures/fid").is_dir());
        let staged = stage_resource_root(&d.path().join("staged"), Some(&legacy)).unwrap();
        assert_eq!(staged.files, 2);
        assert_eq!(
            std::fs::read(d.path().join("staged/databases/functions/a.fpk")).unwrap(),
            b"fn"
        );
        assert_eq!(
            std::fs::read(d.path().join("staged/databases/types/t.fpk")).unwrap(),
            b"ty"
        );
        assert!(d.path().join("staged/signatures/fid").is_dir());
    }

    #[test]
    fn wrong_name_and_missing_chain_reduce_precision_and_trace() {
        let mut records = BTreeMap::new();
        records.insert(
            key("target"),
            rec(
                "target",
                "int target(int x) { return x; }",
                "target",
                vec![
                    record(
                        "eligible",
                        "legacy_functiondb",
                        "target",
                        Some(provenance("function", "implementation")),
                        vec![],
                    ),
                    record("applied", "legacy_functiondb", "wrong", None, vec![]),
                    record(
                        "applied",
                        "fkb",
                        "target",
                        Some(provenance("function", "implementation")),
                        vec![],
                    ),
                ],
            ),
        );
        let rows = BTreeMap::new();
        let metrics = knowledge_metrics(Path::new(""), &BTreeMap::new(), &records, &rows);
        assert_eq!(metrics.applied_checked, 2);
        assert_eq!(metrics.applied_correct, 1);
        assert_eq!(metrics.knowledge_precision, Some(0.5));
        assert_eq!(metrics.wrong_knowledge_rate, Some(0.5));
        assert_eq!(metrics.attribution_verified, 1);
        assert_eq!(metrics.attribution_accuracy, Some(0.5));
        assert_eq!(metrics.trace_complete_records, 2);
        assert_eq!(metrics.events, 3);
    }
}
