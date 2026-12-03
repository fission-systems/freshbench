//! The names a row's text and failures are given.
//!
//! Shape tags of one scored row: what the output prints compared with the
//! source. Tags describe the text, not correctness. Node tags come from the
//! two CFGs (same builder); the rest from the same syntax counts on both sides.
//!
//! Failure kinds: why a function has no code ([`failure_kind`]). The category
//! is stored on a no-output row (`rows::Row::failure`), so it is part of what a
//! row contains and lives here, with the scorer's other vocabularies, and not
//! in `adapters.rs` (a harness file that only runs tools).

use crate::csyntax::Features;

pub const TAGS: [&str; 9] = [
    "over_noded",
    "under_noded",
    "extra_goto",
    "extra_return",
    "lost_logical",
    "extra_ternary",
    "extra_calls",
    "missing_calls",
    "lost_switch",
];

/// Whether a tool call died of SIGKILL, which under the job's memory cap
/// (`ci/capped.sh`, `prefer_as_oom_victim`) is the kernel killing the tool at
/// the cap: nothing else sends it a SIGKILL (a timeout has its own text).
pub fn is_oom_kill(error: &str) -> bool {
    error.contains("exit status -9") || error.contains("signal: 9") || error.contains("Killed")
}

/// Why a function has no code, from the error text `adapters.rs` and the
/// adapters write: `timeout`, `oom` (killed at the memory cap), `crash` (the
/// tool exited non-zero), `missing` (the tool returned nothing for the
/// address), `adapter` (unreadable output) or `tool_error` (the tool reported
/// an error for the function).
pub fn failure_kind(error: &str) -> &'static str {
    if error.contains("timeout after") {
        "timeout"
    } else if is_oom_kill(error) {
        "oom"
    } else if error.contains("missing from output") {
        "missing"
    } else if error.contains("adapter wrote no output") || error.contains("output is not JSON") {
        "adapter"
    } else if error.starts_with("adapter failed") || error.starts_with("fission_cli failed") {
        "crash"
    } else {
        "tool_error"
    }
}

pub fn tags(
    source_nodes: Option<u32>,
    output_nodes: Option<u32>,
    src: Option<&Features>,
    out: Option<&Features>,
) -> Vec<String> {
    let mut t: Vec<&str> = Vec::new();
    if let (Some(s), Some(o)) = (source_nodes, output_nodes) {
        if o > s {
            t.push("over_noded");
        } else if o < s {
            t.push("under_noded");
        }
    }
    if let (Some(s), Some(o)) = (src, out) {
        if o.goto > s.goto {
            t.push("extra_goto");
        }
        if o.returns > s.returns {
            t.push("extra_return");
        }
        if o.logical_and + o.logical_or < s.logical_and + s.logical_or {
            t.push("lost_logical");
        }
        if o.ternary > s.ternary {
            t.push("extra_ternary");
        }
        if o.n_calls() > s.n_calls() {
            t.push("extra_calls");
        } else if o.n_calls() < s.n_calls() {
            t.push("missing_calls");
        }
        if s.switches > 0 && o.switches == 0 {
            t.push("lost_switch");
        }
    }
    TAGS.iter()
        .filter(|x| t.contains(x))
        .map(|x| x.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csyntax::{features, output_function, parse};

    fn f(code: &str) -> Features {
        let t = parse(code).unwrap();
        features(output_function(&t, code, "f").unwrap(), code)
    }

    #[test]
    fn failure_kinds() {
        assert_eq!(
            failure_kind("adapter failed: timeout after 300s"),
            "timeout"
        );
        assert_eq!(
            failure_kind("adapter failed: Segmentation fault (whole-binary call: x)"),
            "crash"
        );
        assert_eq!(failure_kind("missing from output"), "missing");
        assert_eq!(failure_kind("fission_cli output is not JSON"), "adapter");
        assert_eq!(failure_kind("no function at address"), "tool_error");
        // a kill at the memory cap is its own kind, and a timeout is not one
        assert_eq!(
            failure_kind("adapter failed: revng project init failed: exit status -9"),
            "oom"
        );
        assert!(is_oom_kill("adapter failed: signal: 9 (SIGKILL)"));
        assert!(!is_oom_kill("adapter failed: timeout after 300s"));
        assert_eq!(
            failure_kind("adapter failed: timeout after 300s, Killed"),
            "timeout"
        );
    }

    #[test]
    fn all_tags() {
        let src = f("int f(int a){ if (a && a > 2) return g(a); switch (a) { case 1: return 1; } return 0; }");
        let out = f("int f(int a){ if (a) { if (a > 2) goto L; } L: g(a); g(a); return a; return 0; return 1; return 2; x = a ? 1 : 2; }");
        assert_eq!(
            tags(Some(5), Some(7), Some(&src), Some(&out)),
            [
                "over_noded",
                "extra_goto",
                "extra_return",
                "lost_logical",
                "extra_ternary",
                "extra_calls",
                "lost_switch"
            ]
        );
        assert_eq!(tags(Some(9), Some(4), None, None), ["under_noded"]);
        assert!(tags(Some(4), Some(4), Some(&src), Some(&src)).is_empty());
    }
}
