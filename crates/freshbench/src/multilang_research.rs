//! Unranked non-C extension of D1, D2 and D5. Local diagnostic only.
use std::{borrow::Cow, path::Path};

use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection};

use anyhow::{ensure, Result};
use serde_json::{json, Value};

use crate::{
    data_flow, dwarf,
    lang::rust_abi::{self, Pin, Target},
    language::Language,
    manifest::sha256_bytes,
    semantic_equivalence, type_layout,
};

fn unsupported(reason: &str) -> Value {
    json!({"status": "not_applicable", "reason": reason})
}

/// Verify the language of the independently selected concrete DIE. A
/// C++ implicit object parameter makes positional D1 comparison unsound.
fn cu_matches(binary: &[u8], sub: &dwarf::Subprogram, language: Language) -> Result<bool> {
    let file = object::File::parse(binary)?;
    let sections =
        gimli::DwarfSections::load(
            |id: gimli::SectionId| match file.section_by_name(id.name()) {
                Some(section) => section.uncompressed_data(),
                None => Ok(Cow::Borrowed(&[][..])),
            },
        )?;
    let dwarf = sections.borrow(|s| EndianSlice::new(s, RunTimeEndian::Little));
    if !file.is_little_endian()
        || file.format() != object::BinaryFormat::Elf
        || file.architecture() != object::Architecture::X86_64
        || !matches!(
            file.kind(),
            object::ObjectKind::Executable | object::ObjectKind::Dynamic
        )
    {
        return Ok(false);
    }
    let mut headers = dwarf.units();
    while let Some(header) = headers.next()? {
        if header.offset().0 as u64 != sub.cu_offset {
            continue;
        }
        let unit = dwarf.unit(header)?;
        let mut cursor = unit.entries();
        let Some(root) = cursor.next_dfs()? else {
            return Ok(false);
        };
        let valid = match language {
            Language::Cpp => matches!(
                root.attr_value(gimli::DW_AT_language),
                Some(AttributeValue::Language(
                    gimli::DW_LANG_C_plus_plus
                        | gimli::DW_LANG_C_plus_plus_03
                        | gimli::DW_LANG_C_plus_plus_11
                        | gimli::DW_LANG_C_plus_plus_14
                ))
            ),
            Language::Go => matches!(
                root.attr_value(gimli::DW_AT_language),
                Some(AttributeValue::Language(gimli::DW_LANG_Go))
            ),
            Language::Rust => matches!(
                root.attr_value(gimli::DW_AT_language),
                Some(AttributeValue::Language(gimli::DW_LANG_Rust))
            ),
            Language::C => false,
        };
        if !valid {
            return Ok(false);
        }
        if language == Language::Cpp {
            let Some(off) = sub.die_offset.checked_sub(sub.cu_offset) else {
                return Ok(false);
            };
            let mut tree = unit.entries_tree(Some(gimli::UnitOffset(usize::try_from(off)?)))?;
            let mut children = tree.root()?.children();
            while let Some(child) = children.next()? {
                let d = child.entry();
                if d.tag() == gimli::DW_TAG_formal_parameter
                    && d.attr_value(gimli::DW_AT_artificial).is_some()
                {
                    return Ok(false);
                }
            }
        }
        return Ok(true);
    }
    Ok(false)
}

/// A failed DWARF read, compiler or I/O stays in the report, per metric.
fn infrastructure(error: anyhow::Error) -> Value {
    json!({"status": "infrastructure_error", "reason": format!("{error:#}")})
}

fn metric<T: serde::Serialize>(result: Result<T>) -> Value {
    result
        .and_then(|report| Ok(serde_json::to_value(report)?))
        .unwrap_or_else(infrastructure)
}

/// The caller supplies an independently selected source or MIR artifact and
/// compiler record. The binary/entry/DIE key alone does not prove that source
/// correspondence; a qualified corpus must establish that independently.
#[allow(clippy::too_many_arguments)]
pub fn compare(
    language: Language,
    binary: &[u8],
    entry: u64,
    source: &str,
    compiler_record: &str,
    function: Option<&str>,
    output: Option<&str>,
    evidence: Option<&[u8]>,
    sysv: bool,
    gcc: &Path,
) -> Result<Value> {
    ensure!(
        language != Language::C,
        "use the existing C research commands"
    );
    ensure!(
        !compiler_record.trim().is_empty(),
        "missing compiler record"
    );
    let (subs, unreadable) = match dwarf::subprograms(binary) {
        Ok(subs) => (subs, None),
        Err(error) => (Vec::new(), Some(infrastructure(error))),
    };
    let mut at = subs.iter().filter(|sub| sub.entry == entry);
    let sub = at
        .next()
        .filter(|sub| sub.origin.is_none() && at.next().is_none());
    let mut data_flow =
        unreadable.unwrap_or_else(|| unsupported("missing_or_ambiguous_concrete_die"));
    let mut layout = data_flow.clone();
    let mut semantics = data_flow.clone();

    let mut matching = false;
    if let Some(sub) = sub {
        let refused = match cu_matches(binary, sub, language) {
            Ok(true) => {
                matching = true;
                None
            }
            Ok(false) => Some(unsupported("unsupported_cu_language_or_implicit_receiver")),
            Err(error) => Some(infrastructure(error)),
        };
        if let Some(value) = refused {
            data_flow = value;
            layout = data_flow.clone();
            semantics = data_flow.clone();
        }
    }
    if let Some(sub) = sub.filter(|_| matching) {
        data_flow = if language == Language::Rust && function.is_none() {
            unsupported("missing_mir_identity")
        } else {
            serde_json::to_value(data_flow::compare_native(
                language,
                source,
                output,
                function,
                Some(compiler_record),
            ))?
        };
        match language {
            Language::Cpp => {
                layout = metric(type_layout::compare_cpp(binary, entry, output, evidence));
                // Never infer an ABI from the decompiled code. The original
                // verifier checks concrete DWARF, exact symbol range, and
                // normal SysV integer state; the caller establishes SysV.
                semantics = if !sysv {
                    unsupported("sysv_abi_not_confirmed")
                } else if let Some(symbol) = sub.linkage_name.as_deref().or(sub.name.as_deref()) {
                    match semantic_equivalence::verify_cpp(binary, symbol, output, gcc) {
                        Ok(report) if report.entry == Some(entry) => serde_json::to_value(report)?,
                        Ok(_) => unsupported("symbol_entry_mismatch"),
                        Err(error) => infrastructure(error),
                    }
                } else {
                    unsupported("missing_original_symbol")
                };
            }
            Language::Go => {
                layout = metric(type_layout::compare_go(
                    binary,
                    entry,
                    output,
                    evidence,
                    compiler_record.trim(),
                ));
                semantics = unsupported("go_register_abi_semantics_unmodeled");
            }
            Language::Rust => {
                layout = match rust_abi::compare(
                    binary,
                    entry,
                    Pin {
                        rustc_version: compiler_record,
                        target: Target::X86_64,
                    },
                    0,
                    output,
                    evidence,
                ) {
                    Ok(report) => {
                        let mut value = serde_json::to_value(&report)?;
                        value["status"] = json!(match report.status {
                            rust_abi::LayoutStatus::NotApplicable => "not_applicable",
                            rust_abi::LayoutStatus::Unknown => "unknown",
                            rust_abi::LayoutStatus::NotMeasured => "not_measured",
                            rust_abi::LayoutStatus::Measured => "measured",
                        });
                        if let (Some(tp), Some(fp), Some(fnm)) = (
                            report.matching_fields,
                            report.extra_fields,
                            report.missing_fields,
                        ) {
                            value["precision"] =
                                json!((tp + fp != 0).then(|| tp as f64 / (tp + fp) as f64));
                            value["recall"] =
                                json!((tp + fnm != 0).then(|| tp as f64 / (tp + fnm) as f64));
                        }
                        value
                    }
                    Err(error) => json!({
                        "status": if matches!(&error, rust_abi::RecoveryError::Malformed(_)) {
                            "infrastructure_error"
                        } else {
                            "not_applicable"
                        },
                        "reason": format!("{error:?}"),
                    }),
                };
                semantics = unsupported("rust_abi_semantics_unmodeled");
            }
            Language::C => unreachable!(),
        }
    }

    Ok(json!({
        "schema": "freshbench-multilang-research-v1",
        "definition": format!("multilang-research-v1+{}",
            &sha256_bytes(include_bytes!("multilang_research.rs"))[..16]),
        "ranked": false,
        "qualification": "local_unqualified",
        "language": language.as_str(),
        "binary_sha256": sha256_bytes(binary),
        "entry": entry,
        "die_offset": sub.map(|s| s.die_offset),
        "cu_offset": sub.map(|s| s.cu_offset),
        "source_sha256": sha256_bytes(source.as_bytes()),
        "compiler_record_sha256": sha256_bytes(compiler_record.as_bytes()),
        "output_sha256": output.map(|o| sha256_bytes(o.as_bytes())),
        "evidence_sha256": evidence.map(sha256_bytes),
        "function_selector": function,
        "sysv_confirmed": sysv,
        "data_flow": data_flow,
        "type_layout": layout,
        "semantic_equivalence": semantics,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn a_broken_compiler_or_binary_is_an_infrastructure_error_not_a_lost_report() -> Result<()> {
        let code = "unsigned int f(unsigned int a,unsigned int b){return a-b;}";
        let run = |binary: &[u8]| {
            compare(
                Language::Cpp,
                binary,
                crate::type_layout::fixtures::ENTRY,
                code,
                "clang",
                None,
                Some(code),
                None,
                true,
                Path::new("/nonexistent/gcc"),
            )
        };
        let report = run(&crate::type_layout::fixtures::cpp_sub())?;
        assert_eq!(report["data_flow"]["status"], "measured");
        assert_eq!(report["type_layout"]["status"], "not_applicable");
        assert_eq!(
            report["semantic_equivalence"]["status"],
            "infrastructure_error"
        );
        let report = run(b"not an ELF")?;
        for metric in ["data_flow", "type_layout", "semantic_equivalence"] {
            assert_eq!(report[metric]["status"], "infrastructure_error", "{metric}");
        }
        assert!(report["die_offset"].is_null());
        Ok(())
    }

    #[test]
    fn compiled_cpp_fixture_is_never_executed() -> Result<()> {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("fixture.cpp");
        let elf = dir.path().join("fixture");
        let compiler = Path::new("/usr/bin/g++");
        if !compiler.exists() {
            ensure!(
                std::env::var_os("FRESHBENCH_REQUIRE_TOOLCHAIN").is_none(),
                "g++ required"
            );
            eprintln!("SKIPPED: g++ unavailable");
            return Ok(());
        }
        let code = "unsigned int f(unsigned int a,unsigned int b){return a-b;}";
        std::fs::write(
            &source,
            format!(
                "extern \"C\" {code}\nstruct Record {{ unsigned int a; unsigned int b; }};\n\
             extern \"C\" unsigned int layout(Record *p) {{ return p->a; }}\n\
             int main() {{ return 0; }}"
            ),
        )?;
        ensure!(
            Command::new(compiler)
                .args(["-g", "-gdwarf-4", "-O2", "-std=c++14"])
                .arg(&source)
                .arg("-o")
                .arg(&elf)
                .status()?
                .success(),
            "compile fixture"
        );
        let data = std::fs::read(elf)?;
        let subs = dwarf::subprograms(&data)?;
        let f = subs
            .iter()
            .find(|s| s.name.as_deref() == Some("f"))
            .unwrap();
        let layout = subs
            .iter()
            .find(|s| s.name.as_deref() == Some("layout"))
            .unwrap();
        let out = "unsigned int g(unsigned int a,unsigned int b){return a-b;}";
        let gcc = Path::new("/usr/bin/gcc");
        let correct = compare(
            Language::Cpp,
            &data,
            f.entry,
            code,
            "g++ fixture",
            None,
            Some(out),
            None,
            true,
            gcc,
        )?;
        assert_eq!(correct["data_flow"]["status"], "measured");
        assert_eq!(correct["semantic_equivalence"]["status"], "equivalent");
        let wrong = "unsigned int g(unsigned int a,unsigned int b){return b-a;}";
        let incorrect = compare(
            Language::Cpp,
            &data,
            f.entry,
            code,
            "g++ fixture",
            None,
            Some(wrong),
            None,
            true,
            gcc,
        )?;
        assert_eq!(incorrect["semantic_equivalence"]["status"], "different");
        assert!(incorrect["semantic_equivalence"]["witness"].is_object());
        let before_output = compare(
            Language::Cpp,
            &data,
            layout.entry,
            "unsupported",
            "g++ fixture",
            None,
            None,
            None,
            false,
            gcc,
        )?;
        assert_eq!(before_output["type_layout"]["status"], "unknown");
        assert!(before_output["type_layout"]["truth"].is_object());
        let mismatched = compare(
            Language::Go,
            &data,
            f.entry,
            code,
            "go1.27.4",
            None,
            Some(out),
            None,
            false,
            gcc,
        )?;
        assert_eq!(mismatched["data_flow"]["status"], "not_applicable");
        Ok(())
    }
}
