use serde_json::Value;
use std::{
    path::Path,
    process::{Command, Output},
};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(root())
        .args(args)
        .output()
        .unwrap()
}
fn plan(args: &[&str]) -> Value {
    let mut full = vec!["--dry-run", "--json"];
    full.extend(args);
    let out = invoke(&full);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn argv(step: &Value) -> Vec<&str> {
    step["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect()
}

#[test]
fn bounded_checks_preserve_cargo_rustc_separator() {
    let doc = plan(&["check", "--jobs", "2"]);
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["jobs"], 2);
    let steps = doc["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);
    for step in &steps[1..] {
        assert_eq!(step["program"], "cargo");
        let args = argv(step);
        assert!(args.windows(2).any(|w| w == ["--jobs", "2"]));
        assert!(args.ends_with(&["--", "-D", "warnings"]));
    }
}
#[test]
fn paths_and_adapter_arguments_remain_literal() {
    let doc = plan(&[
        "bench",
        "smoke",
        "data dir; echo unsafe",
        "--tool",
        "kuna",
        "--work",
        "run dir",
        "--jobs",
        "1",
        "--",
        "python3",
        "adapter path",
        "--flag",
    ]);
    let args = argv(&doc["steps"][0]);
    assert!(args.contains(&"data dir; echo unsafe"));
    assert!(args.windows(2).any(|w| w == ["--work", "run dir"]));
    assert!(args.ends_with(&["--adapter", "python3", "adapter path", "--flag"]));
    assert_eq!(args.iter().filter(|a| **a == "--jobs").count(), 2);
}
#[test]
fn sweep_only_invokes_canonical_planner() {
    let doc = plan(&["bench", "sweep", "--corpus", "m1", "--tools", "kuna,angr"]);
    let steps = doc["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0]["program"], "python3");
    assert_eq!(
        argv(&steps[0]),
        [
            "-m",
            "ci.sweep_plan",
            "--corpus",
            "m1",
            "--total-parallel",
            "40",
            "--tools",
            "[\"kuna\",\"angr\"]"
        ]
    );
}
#[test]
fn performance_comparison_uses_existing_mode_gate() {
    let doc = plan(&[
        "perf",
        "ab",
        "--corpus",
        "m1",
        "--baseline",
        "off",
        "--candidate",
        "auto",
        "--baseline-environment",
        "off.json",
        "--candidate-environment",
        "auto.json",
        "--out",
        "compare.json",
    ]);
    let args = argv(&doc["steps"][0]);
    assert!(args.starts_with(&["-m", "ci.production_sweep", "compare", "--mode-comparison"]));
}
#[test]
fn truth_build_requires_manifest_and_caps_workers() {
    assert!(!invoke(&["--dry-run", "truth", "build", "data", "pack"])
        .status
        .success());
    let doc = plan(&[
        "truth",
        "build",
        "data",
        "pack",
        "--manifest",
        "manifest.gz",
        "--jobs",
        "3",
    ]);
    let args = argv(&doc["steps"][0]);
    assert!(args.ends_with(&[
        "truth",
        "build",
        "data",
        "pack",
        "--manifest",
        "manifest.gz",
        "--jobs",
        "3"
    ]));
}
#[test]
fn rejects_invalid_limits_and_json_execution() {
    for args in [
        vec!["--jobs", "0", "check"],
        vec!["--jobs", "5", "check"],
        vec!["bench", "sweep", "--total-parallel", "41"],
        vec!["--json", "doctor"],
    ] {
        assert!(!invoke(&args).status.success(), "{args:?}");
    }
}
#[test]
fn execution_failure_is_not_success() {
    let out = invoke(&["bench", "sweep", "--corpus", "not-a-real-corpus"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("failed"));
}
#[test]
fn dry_run_does_not_start_child_even_with_invalid_corpus() {
    let doc = plan(&["bench", "sweep", "--corpus", "not-a-real-corpus"]);
    assert!(argv(&doc["steps"][0]).contains(&"not-a-real-corpus"));
}
#[test]
fn dry_run_from_subdirectory_resolves_checkout_root() {
    let out = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(root().join("xtask/src"))
        .args(["--dry-run", "--json", "doctor"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        Path::new(doc["cwd"].as_str().unwrap()),
        root().canonicalize().unwrap()
    );
}

#[test]
fn local_measure_requires_evidence_and_caps_worker_list() {
    let base = [
        "perf",
        "measure",
        "--root",
        "data",
        "--baseline",
        "old",
        "--candidate",
        "new",
        "--base-commit",
        "base",
        "--head-commit",
        "head",
        "--revision",
        "revision",
        "--tool",
        "kuna",
        "--language",
        "c",
        "--out",
        "report",
    ];
    assert!(!invoke(&[&["--dry-run"][..], &base].concat())
        .status
        .success());
    let doc = plan(
        &[
            &base[..],
            &[
                "--jobs",
                "2",
                "--manifest",
                "manifest.gz",
                "--manifest-digest",
                "digest",
            ],
        ]
        .concat(),
    );
    let args = argv(&doc["steps"][0]);
    assert!(args.starts_with(&["-m", "ci.performance_qualify"]));
    assert!(args.ends_with(&["--jobs", "1", "2"]));
    let doc = plan(&[&base[..], &["--jobs", "1", "--diagnostic"]].concat());
    assert!(argv(&doc["steps"][0]).ends_with(&["--jobs", "1", "--diagnostic"]));
}

#[test]
fn ci_plan_gcc_gate_is_linux_only() {
    let doc = plan(&["ci"]);
    let steps = doc["steps"].as_array().unwrap();
    let marker = steps
        .iter()
        .any(|s| s["required_output"] == "cc is gcc = true");
    assert_eq!(marker, cfg!(target_os = "linux"));
}

#[test]
fn smoke_refuses_existing_work_before_starting_scorer() {
    let out = invoke(&[
        "bench",
        "smoke",
        "nonexistent-corpus",
        "--tool",
        "kuna",
        "--work",
        ".",
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("output already exists"));
}

#[test]
fn remote_dry_run_forwards_literal_subcommand() {
    let doc = plan(&["remote", "--", "dispatch", "--corpus", "m1", "--execute"]);
    assert_eq!(doc["steps"][0]["program"], "python3");
    assert_eq!(
        argv(&doc["steps"][0]),
        [
            "-m",
            "ci.xtask_remote",
            "dispatch",
            "--corpus",
            "m1",
            "--execute"
        ]
    );
}
