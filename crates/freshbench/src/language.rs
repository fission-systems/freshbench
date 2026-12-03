//! The source language of a corpus, its rows and its ground truth.
//!
//! A corpus, a truth artifact and every row it yields have one language. C is
//! the default and is never written: a C row, a C `targets.json` and a C truth
//! header carry no `language` key, so everything written before this module
//! existed reads as C and is written back unchanged.
//!
//! What differs per language is the *source* side (how a function's reference
//! graph is built, `crate::lang`) and the scorer id (`score::scorer_of`). The
//! output side is C for every language: decompilers print C.
//!
//! This file is deliberately the only place that lists the languages. A new
//! language is a variant here and a module under `src/lang/`; nothing else in
//! the C scoring path changes, so a language's code never moves the C scorer id
//! (`scoring_files.rs`, `tests/scorer_identity.rs`).

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    C,
    Cpp,
    Go,
    Rust,
}

impl Language {
    pub const ALL: [Language; 4] = [Language::C, Language::Cpp, Language::Go, Language::Rust];

    /// The name rows, headers and ids carry.
    pub fn as_str(self) -> &'static str {
        match self {
            Language::C => "c",
            Language::Cpp => "cpp",
            Language::Go => "go",
            Language::Rust => "rust",
        }
    }

    pub fn parse(s: &str) -> Option<Language> {
        Language::ALL.into_iter().find(|l| l.as_str() == s)
    }

    /// `skip_serializing_if` of every `language` field: C is not written.
    pub fn is_c(&self) -> bool {
        *self == Language::C
    }

    /// Whether the recovery metric (`recovery.rs`: constants, strings, calls to
    /// imported functions and member accesses, counted in the source and in
    /// the output) is defined for the language. It is defined for C, where the
    /// names a source calls are the names the binary imports; for another
    /// language it is not, until that language has its own definition: its
    /// rows carry no `text` and the truth artifact no `text_truth`, so no
    /// number is invented from C's counting rules.
    pub fn has_text_truth(self) -> bool {
        self.is_c()
    }

    /// Whether the types metric is defined for a function with this DWARF
    /// signature (RFC D15). C and C++ keep the current definition. Rust and Go
    /// decide in their own module (aggregates flattened by the ABI): the hook
    /// is here so that adding that rule is a change under `src/lang/` and
    /// never a second move of the C scorer id. A signature the language says
    /// is not applicable has no types score, never a perfect one.
    pub fn types_applicable(self, sig: &crate::types::Signature) -> bool {
        match self {
            Language::C | Language::Cpp => true,
            Language::Go => crate::lang::go::types_applicable(sig),
            Language::Rust => crate::lang::rust::types_applicable(sig),
        }
    }

    /// Whether this build can build a source reference for the language. C is
    /// the built-in path; the others are modules of `crate::lang`.
    pub fn supported(self) -> bool {
        match self {
            Language::C => true,
            Language::Cpp => crate::lang::cpp::SUPPORTED,
            Language::Go => crate::lang::go::SUPPORTED,
            Language::Rust => crate::lang::rust::SUPPORTED,
        }
    }

    /// An error naming the language when this build has no source reference
    /// for it: a corpus of that language is never scored by guessing.
    pub fn ensure_supported(self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.supported(),
            "this build has no source reference for language {self}: its rows cannot be scored"
        );
        Ok(())
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_is_the_default_and_is_not_written() {
        assert_eq!(Language::default(), Language::C);
        #[derive(Serialize, Deserialize, Default, PartialEq, Debug)]
        struct Carrier {
            #[serde(default, skip_serializing_if = "Language::is_c")]
            language: Language,
        }
        assert_eq!(serde_json::to_string(&Carrier::default()).unwrap(), "{}");
        let cpp = Carrier {
            language: Language::Cpp,
        };
        let text = serde_json::to_string(&cpp).unwrap();
        assert_eq!(text, r#"{"language":"cpp"}"#);
        assert_eq!(serde_json::from_str::<Carrier>(&text).unwrap(), cpp);
        assert_eq!(
            serde_json::from_str::<Carrier>("{}").unwrap(),
            Carrier::default()
        );
    }

    #[test]
    fn names_roundtrip_and_unknown_ones_are_refused() {
        for l in Language::ALL {
            assert_eq!(Language::parse(l.as_str()), Some(l));
            assert_eq!(
                serde_json::to_string(&l).unwrap(),
                format!("\"{}\"", l.as_str())
            );
        }
        assert_eq!(Language::parse("C"), None);
        assert!(serde_json::from_str::<Language>("\"fortran\"").is_err());
    }

    #[test]
    fn only_c_has_the_recovery_metric() {
        assert!(Language::C.has_text_truth());
        assert!(Language::ALL
            .iter()
            .filter(|l| !l.is_c())
            .all(|l| !l.has_text_truth()));
    }

    #[test]
    fn c_is_always_supported() {
        assert!(Language::C.supported());
        assert!(Language::C.ensure_supported().is_ok());
    }
}
