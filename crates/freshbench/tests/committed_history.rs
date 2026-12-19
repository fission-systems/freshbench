//! The committed sample history (`history/m1-sample.history.json`) still reads, is marked as a
//! sample, has a mean GED for every ranked tool, and renders with every chart.

use std::path::Path;

use freshbench::history;

fn committed() -> history::History {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../history/m1-sample.history.json");
    history::read(&path).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()))
}

#[test]
fn the_committed_history_reads_and_every_ranked_tool_has_a_mean_ged() {
    let h = committed();
    assert!(h.sample, "the committed history must be marked as a sample");
    assert!(h.snapshots.len() >= 3, "{} snapshots", h.snapshots.len());
    let mut labels: Vec<&str> = h.snapshots.iter().map(|s| s.label.as_str()).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), h.snapshots.len(), "a label is used once");
    for s in &h.snapshots {
        assert!(!s.tools.is_empty(), "{}: no ranked tool", s.label);
        for e in &s.tools {
            assert!(e.rank >= 1, "{} {}", s.label, e.tool);
            assert!(
                e.mean_ged.is_some_and(|g| g > 0.0),
                "{} {}: no mean GED (a real page writes it as an interval)",
                s.label,
                e.tool
            );
        }
    }
}

#[test]
fn the_committed_history_renders_every_chart_without_script() {
    let html = history::render(&committed(), "Sample ranking by version");
    assert!(html.contains("Rank by version") && html.contains("Mean GED by version"));
    assert!(!html.contains("No tool has a mean GED"));
    assert!(!html.contains("<script"));
}
