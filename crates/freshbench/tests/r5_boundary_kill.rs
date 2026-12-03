//! A list-mode call killed at the memory cap after its adapter wrote a long
//! stderr keeps the kill in the boundary row's error text (`r5::clip_error`):
//! the row's 300 characters used to cut off `run_measured`'s `[signal: 9
//! (SIGKILL)]`, and the kill read as a crash. Through the real binary:
//! `freshbench boundaries` with a fake adapter, at J=1 (the tool's `oom`) and
//! J=2 (not charged: the boundary track has no solo rerun yet).
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

const ADAPTER: &str = r#"#!/bin/sh
# run --list-functions --binary B --elf-base E --out O
i=0
while [ $i -lt 30 ]; do echo "a line of the tool's own diagnostics, long enough to fill the row" >&2; i=$((i+1)); done
kill -9 $$
"#;

fn corpus(d: &Path) {
    let root = d.join("root");
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/radare2/mini-x86_64.stripped");
    let stripped = root.join("stripped/gcc-O0/p");
    let unstripped = root.join("binaries/gcc-O0/p");
    std::fs::create_dir_all(&stripped).unwrap();
    std::fs::create_dir_all(&unstripped).unwrap();
    let sha = freshbench::manifest::sha256_file(&fixture).unwrap();
    let mut binaries = serde_json::Map::new();
    for name in ["a", "b"] {
        std::fs::copy(&fixture, stripped.join(name)).unwrap();
        std::fs::copy(&fixture, unstripped.join(name)).unwrap();
        binaries.insert(
            name.into(),
            serde_json::json!({"sha256": sha, "stripped_sha256": "", "strip_tool": "",
                "functions": [{"name": format!("f_{name}"), "source": "s.c", "address": 0x1000,
                    "high_pc": null, "selection_key": "", "tu_sha256": "", "source_path": ""}]}),
        );
    }
    let truth = root.join("truth/gcc-O0/p");
    std::fs::create_dir_all(&truth).unwrap();
    std::fs::write(
        truth.join("targets.json"),
        serde_json::json!({"project": "p", "arch": "x86_64", "compiler": "gcc", "config": "O0",
            "flags": "", "compiler_version": "", "binaries": binaries})
        .to_string(),
    )
    .unwrap();
    let script = d.join("run");
    std::fs::write(&script, ADAPTER).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        d.join("ctx.json"),
        r#"{"tool":"fake","tool_version":"v","adapter_sha256":"x","env_sha256":"y"}"#,
    )
    .unwrap();
}

#[test]
fn a_kill_after_a_long_stderr_is_a_kill_in_the_boundary_row() {
    for (jobs, alone) in [("1", true), ("2", false)] {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let out = d.path().join("boundaries/fake-as-built.jsonl");
        let found = d.path().join("found/fake-as-built.jsonl");
        let o = Command::new(env!("CARGO_BIN_EXE_freshbench"))
            .arg("boundaries")
            .arg(d.path().join("root"))
            .args(["--tool", "fake", "--jobs", jobs, "--out"])
            .arg(&out)
            .arg("--reuse-context")
            .arg(d.path().join("ctx.json"))
            .arg("--found-out")
            .arg(&found)
            .arg("--adapter")
            .arg(d.path().join("run"))
            .env_remove("FRESHBENCH_SENTRY")
            .env_remove("FISSION_SENTRY")
            .env_remove("SENTRY_DSN")
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let rows = freshbench::boundaries::load(&[&out]).unwrap();
        assert_eq!(rows.len(), 2);
        for r in &rows {
            let e = r.error.as_deref().unwrap();
            // the stderr filled the row's 300 characters; the kill is kept
            assert!(
                e.starts_with("adapter failed: a line of") && e.contains('\u{2026}'),
                "{e}"
            );
            assert_eq!(
                freshbench::taxonomy::failure_kind(e),
                "oom",
                "J={jobs}: {e}"
            );
            let (status, reason) = freshbench::r5::listing_status(r, false);
            if alone {
                assert_eq!(status, freshbench::r5::Status::Oom);
            } else {
                assert_eq!(
                    (status, reason),
                    (
                        freshbench::r5::Status::InfrastructureError,
                        Some(freshbench::r5::KILL_BESIDE_OTHERS)
                    )
                );
            }
        }
        // the reuse record reads the same text: a kill alone is the tool's
        // result and is reused, one beside others never is
        for line in std::fs::read_to_string(&found).unwrap().lines() {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(v["entry"]["reusable"], alone, "J={jobs}: {line}");
        }
    }
}
