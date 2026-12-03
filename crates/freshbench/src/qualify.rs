//! The qualification run of a tool for a language (RFC D8): before a tool is
//! declared for a language in `ci/tools.json` (`languages`), a run of the
//! language's sample set must show that it returns code with valid line
//! mappings for enough of the rows.
//!
//! "Enough" is the owner's: no threshold is set. The command measures and
//! reports; with `--min-share` it also says whether the share reaches it. A
//! tool that is not declared is `not_applicable` for the language, never 0 %,
//! and a qualification result is the evidence for the PR that declares it, not
//! a declaration.

use std::collections::BTreeSet;

use anyhow::{ensure, Result};
use serde::Serialize;

use crate::language::Language;
use crate::rows::{Outcome, RowKey, Table};

#[derive(Debug, Serialize, PartialEq)]
pub struct Qualification {
    pub tool: String,
    pub language: Language,
    /// functions of the corpus (the denominator is the corpus, not the rows
    /// the tool happened to produce)
    pub rows: u64,
    /// rows the tool returned code for
    pub with_code: u64,
    /// rows whose code has at least one output line mapped to an instruction
    /// of the function (the line-mapping contract: such a row can be scored)
    pub with_valid_line_mappings: u64,
    /// rows scored (valid line mappings and a source function)
    pub scored: u64,
    /// `with_valid_line_mappings / rows`
    pub share: f64,
    /// the owner's minimum share; None while it is not set
    pub threshold: Option<f64>,
    /// `threshold_unset` (measured only), `meets_threshold`, `below_threshold`
    pub verdict: &'static str,
}

/// Measure `tool` over `corpus` (every function of the corpus, in `table`'s
/// keys or not).
pub fn qualify(
    table: &Table,
    corpus: &BTreeSet<RowKey>,
    tool: &str,
    language: Language,
    threshold: Option<f64>,
) -> Result<Qualification> {
    ensure!(!corpus.is_empty(), "the corpus has no function");
    let mut q = Qualification {
        tool: tool.to_string(),
        language,
        rows: corpus.len() as u64,
        with_code: 0,
        with_valid_line_mappings: 0,
        scored: 0,
        share: 0.0,
        threshold,
        verdict: "threshold_unset",
    };
    for key in corpus {
        let Some(r) = table.get(key).and_then(|per| per.get(tool)) else {
            continue;
        };
        ensure!(
            r.language == language,
            "{key}: the row is {} but the qualification is for {language}",
            r.language
        );
        if r.code_sha256.is_some() {
            q.with_code += 1;
        }
        if r.evidence.as_ref().is_some_and(|e| e.mapped_lines > 0) {
            q.with_valid_line_mappings += 1;
        }
        if r.outcome == Outcome::Scored {
            q.scored += 1;
        }
    }
    q.share = q.with_valid_line_mappings as f64 / q.rows as f64;
    q.verdict = match threshold {
        None => "threshold_unset",
        Some(t) if q.share >= t => "meets_threshold",
        Some(_) => "below_threshold",
    };
    Ok(q)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{parse_row, Row};

    fn row(f: &str, outcome: &str, mapped: Option<u32>, language: &str) -> Row {
        let mut v = serde_json::json!({"project":"p","arch":"x86_64","compiler":"gcc","config":"O0",
            "binary":"b","function":f,"tool":"t","outcome":outcome,"scorer":"s"});
        if language != "c" {
            v["language"] = language.into();
        }
        if let Some(m) = mapped {
            v["code_sha256"] = "ab".into();
            v["evidence"] = serde_json::json!({"mapped_lines": m, "code_lines": 5,
                "valid_addresses": m, "dropped_addresses": 0});
        }
        parse_row(&v.to_string()).unwrap()
    }

    fn key(f: &str) -> RowKey {
        row(f, "no_output", None, "c").key
    }

    fn table(rows: Vec<Row>) -> Table {
        let mut t = Table::new();
        for r in rows {
            t.entry(r.key.clone())
                .or_default()
                .insert(r.tool.clone(), r);
        }
        t
    }

    #[test]
    fn the_denominator_is_the_corpus_and_a_missing_row_is_not_a_mapped_one() {
        let corpus: BTreeSet<RowKey> = ["a", "b", "c", "d"].into_iter().map(key).collect();
        let t = table(vec![
            row("a", "scored", Some(3), "cpp"),
            row("b", "unscored", Some(0), "cpp"),
            row("c", "no_output", None, "cpp"),
            // d: the run produced nothing for it at all
        ]);
        // rows are C++ rows: the key has no language, the rows carry it
        let q = qualify(&t, &corpus, "t", Language::Cpp, None).unwrap();
        assert_eq!(
            (q.rows, q.with_code, q.with_valid_line_mappings, q.scored),
            (4, 2, 1, 1)
        );
        assert_eq!(q.share, 0.25);
        assert_eq!((q.threshold, q.verdict), (None, "threshold_unset"));
        // the owner's threshold, when there is one
        assert_eq!(
            qualify(&t, &corpus, "t", Language::Cpp, Some(0.25))
                .unwrap()
                .verdict,
            "meets_threshold"
        );
        assert_eq!(
            qualify(&t, &corpus, "t", Language::Cpp, Some(0.5))
                .unwrap()
                .verdict,
            "below_threshold"
        );
        // another tool has no row anywhere: 0 of 4 measured, never a pass
        let none = qualify(&t, &corpus, "other", Language::Cpp, Some(0.1)).unwrap();
        assert_eq!((none.share, none.verdict), (0.0, "below_threshold"));
    }

    #[test]
    fn rows_of_another_language_are_refused() {
        let corpus: BTreeSet<RowKey> = ["a"].into_iter().map(key).collect();
        let t = table(vec![row("a", "scored", Some(1), "c")]);
        let e = qualify(&t, &corpus, "t", Language::Cpp, None)
            .unwrap_err()
            .to_string();
        assert!(e.contains("qualification is for cpp"), "{e}");
    }
}
