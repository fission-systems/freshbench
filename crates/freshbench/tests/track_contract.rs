//! The tool-side contract of the RE tracks (`docs/rfc-re-tool-tracks.md`):
//! the export a tool prints, the declaration in `ci/tools.json`, and what a
//! row or a track says when a tool fails. No scorer of a track exists yet; this
//! fixes what they will read.

use std::collections::BTreeMap;
use std::path::PathBuf;

use freshbench::export::{parse_listing, standing, Export, Language, Standing, Track};
use freshbench::policy::ToolInfo;
use freshbench::rows::{MetricStatus, Row};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn registry() -> BTreeMap<String, ToolInfo> {
    let text = std::fs::read_to_string(repo().join("ci/tools.json")).unwrap();
    serde_json::from_str(&text).expect("ci/tools.json is a registry of typed tools")
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/radare2")
            .join(name),
    )
    .unwrap()
}

/// What the radare2 adapter wrote for the probe binary (real radare2 output,
/// `ci/test_radare2_adapter.py` proves the adapter writes exactly this) is
/// read by the harness's reader, track by track.
#[test]
fn the_radare2_adapters_listing_is_read_by_the_harness() {
    let (found, export) = parse_listing(&fixture("expected.jsonl")).unwrap();
    assert_eq!(found.len(), 18);
    assert!(found.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(found[0], (0x201240, Some(0x201252)));
    // radare2's own kind and noreturn flag, per function
    assert_eq!(export.functions.len(), 18);
    assert_eq!(
        export
            .functions
            .iter()
            .filter(|f| f.kind == Some(freshbench::export::FunctionKind::Fragment))
            .count(),
        4
    );
    assert!(export.errors.is_empty());
    let tables = &export.jumptables.as_ref().unwrap().tables;
    let sizes: Vec<(u64, usize)> = tables.iter().map(|t| (t.jump, t.targets.len())).collect();
    assert_eq!(sizes, [(0x2012db, 4), (0x201307, 9), (0x201398, 7)]);
    let cg = export.callgraph.as_ref().unwrap();
    // one edge per call site (and per cross-function jump)
    assert_eq!(cg.edges.len(), 33);
    assert!(cg
        .edges
        .iter()
        .any(|e| e.kind == freshbench::export::EdgeKind::Tail));
    assert!(cg.indirect_sites.is_empty());
    assert!(export.xrefs.as_ref().unwrap().refs.len() > 10);
    assert!(!export.has(Track::Disasm));
    // every track of the registry's radare2 entry came out
    let reg = registry();
    for t in &reg["radare2"].tracks {
        assert_eq!(standing(true, None, Some(&export), *t), Standing::Delivered);
    }
}

/// The export is stored beside the function list and read back unchanged by
/// the next sweep.
#[test]
fn the_envelope_round_trips_through_its_stored_form() {
    let (_, export) = parse_listing(&fixture("expected.jsonl")).unwrap();
    let text = serde_json::to_string(&export).unwrap();
    let back: Export = serde_json::from_str(&text).unwrap();
    assert_eq!(back, export);
    assert_eq!(serde_json::to_string(&back).unwrap(), text);
}

/// D6 and D9: the declaration is typed and pre-registered, and the tools that
/// have no export have none.
#[test]
fn the_tracks_declaration_schema_and_who_declares_what() {
    let reg = registry();
    // radare2 core is the one entry of its engine (D12): r2dec and r2sleigh declare nothing
    assert_eq!(
        reg["radare2"].tracks,
        [Track::Callgraph, Track::Jumptables, Track::Xrefs]
    );
    assert_eq!(reg["radare2"].languages, [Language::C]);
    // its boundary rows are r2dec's analysis again: not in the boundary table
    assert!(!reg["radare2"].boundaries && reg["r2dec"].boundaries);
    assert!(reg.iter().filter(|(_, i)| !i.boundaries).count() == 1);
    for t in ["r2dec", "r2sleigh"] {
        assert!(reg[t].tracks.is_empty(), "{t}");
    }
    // Fission's declaration waits for D15 (its adapters need an author or a
    // reviewer who is not its maintainer): a change here is that decision
    assert!(reg["fission"].tracks.is_empty());
    for (tool, info) in &reg {
        let mut seen = info.tracks.clone();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), info.tracks.len(), "{tool}: a track twice");
        // a declaration is a promise of an adapter that prints it
        if !info.tracks.is_empty() {
            assert!(
                repo().join("adapters").join(tool).join("run").is_file(),
                "{tool}"
            );
        }
        // absent `languages` is C only
        assert!(!info.languages.is_empty(), "{tool}");
    }
    // the typed reader refuses a track nobody defined and a language of no corpus
    let bad = |s: &str| serde_json::from_str::<BTreeMap<String, ToolInfo>>(s).is_err();
    assert!(bad(r#"{"x":{"repo":"o/x","tracks":["call_graph"]}}"#));
    assert!(bad(r#"{"x":{"repo":"o/x","languages":["cobol"]}}"#));
    let ok: BTreeMap<String, ToolInfo> = serde_json::from_str(
        r#"{"x":{"repo":"o/x","tracks":["xrefs"],"languages":["c","cpp"]},"y":{"repo":"o/y"}}"#,
    )
    .unwrap();
    assert!(ok["x"].declares(Track::Xrefs) && !ok["x"].declares(Track::Callgraph));
    assert_eq!(ok["x"].languages, [Language::C, Language::Cpp]);
    assert!(ok["y"].tracks.is_empty() && ok["y"].languages == [Language::C]);
}

/// D9: a tool without a declaration is `not_applicable` on that track and
/// leaves its denominator, whatever it printed or however its call ended.
#[test]
fn a_tool_without_a_declaration_is_not_applicable() {
    let reg = registry();
    let (_, printed) = parse_listing(&fixture("expected.jsonl")).unwrap();
    for (tool, info) in &reg {
        for track in Track::ALL {
            if info.declares(track) {
                continue;
            }
            for (err, ex) in [
                (None, Some(&printed)),
                (None, None),
                (Some("adapter failed: timeout after 1800s"), None),
                (
                    Some("timeout after 17400s: the job's time budget is spent"),
                    None,
                ),
            ] {
                let s = standing(info.declares(track), err, ex, track);
                assert_eq!(
                    s.status(),
                    Some(MetricStatus::NotApplicable),
                    "{tool} {track:?}"
                );
            }
        }
    }
    // declared and delivered nothing is the tool's failure, never not_applicable
    assert_eq!(
        standing(true, None, None, Track::Xrefs).status(),
        Some(MetricStatus::Fail)
    );
}

fn no_output_row(failure: &str) -> Row {
    serde_json::from_value(serde_json::json!({
        "project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O2",
        "binary": "b", "function": "f", "tool": "t", "outcome": "no_output",
        "failure": failure, "tags": [], "scorer": "s"
    }))
    .unwrap()
}

/// The failure text a call leaves, the kind `failure_kind` gives it and the
/// status of every metric of the row: an `oom` kill under the memory cap is
/// the tool's (the cap is the same for every tool), like a crash or a timeout.
#[test]
fn failure_kinds_map_to_row_statuses() {
    use freshbench::taxonomy::failure_kind;
    for (text, kind) in [
        (
            "adapter failed: revng project init failed: exit status -9",
            "oom",
        ),
        ("adapter failed: timeout after 300s", "timeout"),
        ("adapter failed: Segmentation fault", "crash"),
        ("missing from output", "missing"),
        ("no function at address", "tool_error"),
    ] {
        assert_eq!(failure_kind(text), kind);
        let s = no_output_row(kind).status();
        for m in [s.ged, s.joern_ged, s.types, s.recompile, s.strict] {
            assert_eq!(m, MetricStatus::Fail, "{kind}");
        }
    }
}
