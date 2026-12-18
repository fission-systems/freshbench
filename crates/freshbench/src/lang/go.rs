//! Go source reference. The output side remains C, as for every language.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use crate::dataset::{SourceFn, Target, TuTruth};
use crate::lang::go_cfg;

/// Go can score independently prepared corpora; qualification is separate.
pub const SUPPORTED: bool = true;

/// A declaration must match the exact compiler-owned file, line and
/// package/receiver/function name. Closures, generated wrappers, init and
/// generic instantiations are not guessed from compiler spelling.
pub(crate) fn function(
    source: &str,
    file: &str,
    line: u32,
    symbol: &str,
) -> Result<SourceFn, String> {
    if source.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("//line ")
            || l.starts_with("/*line ")
            || (l.starts_with("// Code generated ") && l.contains("DO NOT EDIT."))
    }) || source.contains("/*line ")
    {
        return Err("generated_or_line_directive".into());
    }
    let tree = go_cfg::parse(source).map_err(|e| e.0)?;
    let root = tree.root_node();
    if root.has_error() {
        return Err("parse_error".into());
    }
    let pkg = root
        .named_children(&mut root.walk())
        .find(|n| n.kind() == "package_clause")
        .and_then(|n| n.named_child(0))
        .and_then(|n| source.get(n.byte_range()))
        .ok_or("missing_package")?;
    let prefix = if pkg == "main" {
        "main"
    } else {
        file.rsplit_once('/')
            .map(|(p, _)| p)
            .ok_or("missing_import_path")?
    };
    let defs: Vec<_> = go_cfg::definitions(&tree)
        .into_iter()
        .filter(|n| n.kind() != "func_literal")
        .filter(|n| {
            n.start_position().row + 1 == line as usize
                || n.child_by_field_name("name")
                    .is_some_and(|name| name.start_position().row + 1 == line as usize)
        })
        .collect();
    let [def] = defs.as_slice() else {
        return Err(if defs.is_empty() {
            "no_declaration_at_site"
        } else {
            "ambiguous_declaration_site"
        }
        .into());
    };
    let name = def
        .child_by_field_name("name")
        .and_then(|n| source.get(n.byte_range()))
        .ok_or("missing_name")?;
    if name == "init" || def.child_by_field_name("type_parameters").is_some() {
        return Err("generic_or_init".into());
    }
    let expected = if def.kind() == "method_declaration" {
        let receiver = def
            .child_by_field_name("receiver")
            .ok_or("missing_receiver")?;
        let params: Vec<_> = receiver
            .named_children(&mut receiver.walk())
            .filter(|n| n.kind() == "parameter_declaration")
            .collect();
        let [param] = params.as_slice() else {
            return Err("unsupported_receiver".into());
        };
        let ty = param
            .child_by_field_name("type")
            .ok_or("missing_receiver_type")?;
        let receiver = match ty.kind() {
            "type_identifier" => source
                .get(ty.byte_range())
                .ok_or("receiver_text")?
                .to_owned(),
            "pointer_type" => {
                let n = ty
                    .named_child(0)
                    .filter(|n| n.kind() == "type_identifier")
                    .ok_or("generic_receiver")?;
                format!("(*{})", source.get(n.byte_range()).ok_or("receiver_text")?)
            }
            _ => return Err("unsupported_receiver".into()),
        };
        format!("{prefix}.{receiver}.{name}")
    } else {
        format!("{prefix}.{name}")
    };
    if symbol != expected {
        return Err("name_or_receiver_mismatch".into());
    }
    // No independent binding map yet: go_cfg refuses any ambiguous panic call.
    let graph = go_cfg::build(*def, source, &BTreeSet::new())
        .map_err(|e| format!("unsupported_cfg:{}", e.0))?;
    // These counts are diagnostic only, not recovery evidence. Skip opaque
    // nested function literals, as the graph builder does.
    let mut features = crate::csyntax::Features::default();
    let mut stack = vec![*def];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "func_literal" => continue,
            "goto_statement" => features.goto += 1,
            "labeled_statement" => features.labels += 1,
            "return_statement" => features.returns += 1,
            "if_statement" => features.ifs += 1,
            "for_statement" => features.loops += 1,
            "expression_switch_statement" | "type_switch_statement" => features.switches += 1,
            "expression_case" | "type_case" => features.cases += 1,
            "binary_expression" => match n.child_by_field_name("operator").map(|o| o.kind()) {
                Some("&&") => features.logical_and += 1,
                Some("||") => features.logical_or += 1,
                _ => {}
            },
            "call_expression" => {
                if let Some(callee) = n.child_by_field_name("function") {
                    if let Some(name) = source.get(callee.byte_range()) {
                        *features.calls.entry(name.to_owned()).or_default() += 1;
                    }
                }
            }
            _ => {}
        }
        stack.extend(n.named_children(&mut n.walk()));
    }
    Ok((graph, features, crate::prepare::fingerprint(*def, source)))
}

pub fn tu_truth(root: &Path, sp: &str, ts: &[&Target]) -> TuTruth {
    let text = std::fs::read_to_string(root.join(sp)).ok();
    let mut src = HashMap::new();
    for t in ts {
        let key = &t.key.function;
        let built = (|| {
            if t.qualified_name.as_deref()? != key || t.truth_die.is_none() {
                return None;
            }
            function(text.as_deref()?, &t.source, t.line?, key).ok()
        })();
        src.insert(key.clone(), built);
    }
    let labels = BTreeMap::new();
    TuTruth {
        labels_fp: crate::dataset::labels_fingerprint(&labels),
        labels,
        joern: BTreeMap::new(),
        src,
    }
}

/// Tests only: make the hook say "not applicable". A process-global flag: the
/// only test that sets it (`a_language_that_says_not_applicable_...`) resets
/// it, and no other test scores a corpus of this language.
#[cfg(test)]
pub static REJECT_TYPES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// RFC D15: only a scalar ABI signature is applicable. The shared DWARF
/// reader reports multi-result and unsupported ABI signatures as Unknown.
pub fn types_applicable(sig: &crate::types::Signature) -> bool {
    use crate::types::TypeClass;
    #[cfg(test)]
    if REJECT_TYPES.load(std::sync::atomic::Ordering::SeqCst) {
        return false;
    }
    let scalar = |c: &TypeClass| {
        matches!(
            c,
            TypeClass::Int(1 | 2 | 4 | 8)
                | TypeClass::Float(4 | 8)
                | TypeClass::Bool
                | TypeClass::Ptr
        )
    };
    sig.params.iter().all(scalar)
        && sig
            .ret
            .as_ref()
            .is_some_and(|r| *r == TypeClass::Void || scalar(r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::{write_records, Record};
    use crate::dataset::{self, ScoreCache};
    use crate::evidence::{Evidence, LineMap};
    use crate::rows::MetricStatus;
    use std::process::Command;

    /// `dataset`'s test of a corpus of an unsupported language loops over the
    /// languages that are not supported;
    /// Go remains supported, so that loop must still have one: Rust.
    #[test]
    fn the_unsupported_language_loop_is_not_empty() {
        use crate::language::Language;
        let unsupported: Vec<Language> = Language::ALL
            .into_iter()
            .filter(|l| !l.supported())
            .collect();
        assert_eq!(unsupported, [Language::Rust]);
    }

    #[test]
    fn exact_site_and_receiver_are_required() {
        let src = "package p\ntype T int\nfunc (r *T) M() int { return 1 }\nfunc (r T) N() int { return 2 }\nfunc F() int { return 3 }\n";
        let file = "example.org/p/f.go";
        assert!(function(src, file, 3, "example.org/p.(*T).M").is_ok());
        assert!(function(src, file, 4, "example.org/p.T.N").is_ok());
        assert!(function(src, file, 5, "example.org/p.F").is_ok());
        assert!(function(src, file, 3, "example.org/p.T.M").is_err());
        assert!(function(src, file, 5, "other/p.F").is_err());
        assert!(function(src, file, 3, "example.org/p.(*T).M.func1").is_err());
        assert!(function(src, file, 4, "example.org/p.F").is_err());
        assert!(function(
            "package p\n//line fake.go:2\nfunc F() {}",
            file,
            3,
            "example.org/p.F"
        )
        .is_err());
        assert!(function(
            "package p\nfunc F[T any](t T) {}",
            file,
            2,
            "example.org/p.F[int]"
        )
        .is_err());
    }

    #[test]
    fn a_language_that_says_not_applicable_gives_a_row_without_types() {
        let Some(go) = std::env::var_os("FRESHBENCH_GO") else {
            eprintln!("SKIPPED: set FRESHBENCH_GO to Go 1.25.5");
            return;
        };
        let d = tempfile::tempdir().unwrap();
        let w = std::fs::canonicalize(d.path()).unwrap();
        std::fs::write(w.join("f.go"),
            "package main\nfunc f(a, b bool) int {\n if a && b {return 1}; return 0\n}\nfunc main() { _ = f(true, false) }\n").unwrap();
        let output = Command::new(go)
            .env("CGO_ENABLED", "0")
            .env("GOOS", "linux")
            .env("GOARCH", "amd64")
            .env("GOTOOLCHAIN", "local")
            .env("GOPROXY", "off")
            .env("GOWORK", "off")
            .args(["build", "-gcflags=all=-N -l", "-o", "f.elf", "f.go"])
            .current_dir(&w)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let elf = std::fs::read(w.join("f.elf")).unwrap();
        let sub = crate::dwarf::subprograms(&elf)
            .unwrap()
            .into_iter()
            .find(|s| s.name.as_deref() == Some("main.f"))
            .unwrap();
        let root = w.join("corpus");
        let dir = |p: &str| {
            let x = root.join(p);
            std::fs::create_dir_all(&x).unwrap();
            x
        };
        std::fs::write(dir("binaries/gc-Nl/p").join("bin"), &elf).unwrap();
        std::fs::copy(w.join("f.go"), dir("sources/x86_64/p").join("abcd.f.go")).unwrap();
        let pb = serde_json::json!({
            "language": "go", "project": "p", "arch": "x86_64", "compiler": "gc",
            "config": "Nl", "flags": "", "compiler_version": "",
            "binaries": {"bin": {"sha256": crate::manifest::sha256_bytes(&elf),
                "stripped_sha256": "", "strip_tool": "", "functions": [{
                "name": "main.f", "source": "command-line-arguments/f.go", "line": 2, "qualified_name": "main.f", "address": sub.entry, "selection_key": "",
                "tu_sha256": "", "source_path": "sources/x86_64/p/abcd.f.go",
                "die_offset": sub.die_offset, "cu_offset": sub.cu_offset}]}},
        });
        std::fs::write(
            dir("truth/gc-Nl/p").join("targets.json"),
            serde_json::to_vec(&pb).unwrap(),
        )
        .unwrap();
        write_records(
            &root.join("results/t/gc-Nl/p/records.jsonl.gz"),
            &[Record {
                binary: "bin".into(),
                function: "main.f".into(),
                address: sub.entry,
                code: Some(
                    "int FUN_1(int a, int b)\n{\n  if (a && b) return 1;\n  return 0;\n}\n".into(),
                ),
                error: None,
                name: None,
                knowledge_provenance: None,
                evidence: Some(Evidence {
                    line_mappings: vec![LineMap {
                        line: 3,
                        addresses: vec![sub.entry],
                    }],
                    ..Default::default()
                }),
            }],
        )
        .unwrap();
        let score =
            || dataset::rescore(&root, "t", None, 200_000, &ScoreCache::default(), &[]).unwrap();
        let types_rows = |rows: &[crate::rows::Row]| {
            let mut t = crate::rows::Table::new();
            for r in rows {
                t.entry(r.key.clone())
                    .or_default()
                    .insert(r.tool.clone(), r.clone());
            }
            crate::report::summarize(&t, 20).overall["t"].types_rows
        };
        // the language says yes: the signature is checked
        REJECT_TYPES.store(false, std::sync::atomic::Ordering::SeqCst);
        let rows = score();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].types.is_some(), "{:?}", rows[0].tags);
        assert_ne!(rows[0].status().types, MetricStatus::NotApplicable);
        assert_eq!(types_rows(&rows), 1);
        // the language says no: no score, not applicable, not in `types_rows`
        REJECT_TYPES.store(true, std::sync::atomic::Ordering::SeqCst);
        let rows = score();
        REJECT_TYPES.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(rows[0].types.is_none());
        assert_eq!(rows[0].status().types, MetricStatus::NotApplicable);
        assert_eq!(types_rows(&rows), 0);
        assert!(!rows[0].types_perfect(), "never perfect");
        // the rest of the row is untouched
        assert_eq!(rows[0].outcome, crate::rows::Outcome::Scored);
    }
}
