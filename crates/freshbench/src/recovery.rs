//! What the source function prints and the output keeps: integer and
//! character constants, string literals, calls to the binary's imported
//! functions with their argument counts, and member accesses.
//!
//! Both sides are counted by the same parser and the same rules
//! ([`crate::csyntax::features`]), so a difference in a count is a difference
//! in the text. The source side is ground truth: it is recorded on every row
//! whose source function exists, whatever the tool did, so a tool that prints
//! nothing is charged what it did not recover.
//!
//! What each count leaves out, for every tool alike:
//! * constants: -1, 0 and 1, which loops, comparisons and flags print
//!   everywhere and which say nothing about recovering the source's values;
//!   a value printed in another form (`0xffffffff` for `-1`, `x << 2` for
//!   `x * 4`) is a different value in the text and does not match;
//! * calls: only callees the binary imports (its undefined dynamic function
//!   symbols). A call to a function of the program has no name in a stripped
//!   binary, and a source call the compiler inlined or folded is not in the
//!   machine code; an imported callee keeps its name in every build;
//! * members: counted, not matched by offset: `matched` is the smaller of the
//!   two counts, so a tool that prints a member access the source does not
//!   have gains nothing beyond the source's count.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::csyntax::Features;

/// How many the source has (`truth`), how many the output has (`output`, of
/// the same kind and filter), and how many of the source's the output has
/// (`matched`: multiset intersection, never more than either).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recovery {
    pub truth: u32,
    pub output: u32,
    pub matched: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextScore {
    pub constants: Recovery,
    pub strings: Recovery,
    /// calls to imported functions, by callee
    pub calls: Recovery,
    /// the same calls by (callee, argument count)
    pub call_args: Recovery,
    pub members: Recovery,
}

impl TextScore {
    /// The source's counts only: what a row without a scored output was not
    /// given.
    pub fn truth_only(source: &Features, names: &Names) -> TextScore {
        score(source, &Features::default(), names)
    }

    /// This score with the output side cleared: the source's counts alone.
    pub fn truth_only_from(t: &TextScore) -> TextScore {
        let only = |r: Recovery| Recovery {
            truth: r.truth,
            output: 0,
            matched: 0,
        };
        TextScore {
            constants: only(t.constants),
            strings: only(t.strings),
            calls: only(t.calls),
            call_args: only(t.call_args),
            members: only(t.members),
        }
    }

    /// The source-side counts, which every row of one function carries alike.
    pub fn truth(&self) -> [u32; 5] {
        [
            self.constants.truth,
            self.strings.truth,
            self.calls.truth,
            self.call_args.truth,
            self.members.truth,
        ]
    }
}

/// A constant that says something about the source: not -1, 0 or 1.
pub fn significant(v: &i128) -> bool {
    v.abs() > 1
}

fn multiset<K: Ord>(
    src: &BTreeMap<K, u32>,
    out: &BTreeMap<K, u32>,
    keep: impl Fn(&K) -> bool,
) -> Recovery {
    let sum = |m: &BTreeMap<K, u32>| m.iter().filter(|(k, _)| keep(k)).map(|(_, n)| *n).sum();
    Recovery {
        truth: sum(src),
        output: sum(out),
        matched: src
            .iter()
            .filter(|(k, _)| keep(k))
            .map(|(k, n)| (*n).min(out.get(k).copied().unwrap_or(0)))
            .sum(),
    }
}

/// What a callee name stands for in one translation unit of one binary.
#[derive(Clone, Debug, Default)]
pub struct Names {
    /// the binary's imported functions ([`imports`])
    pub imports: BTreeSet<String>,
    /// the TU's assembler names (`csyntax::asm_labels`): a call to `sscanf`
    /// is a call to `__isoc23_sscanf` there, whichever of the two a text prints
    pub labels: BTreeMap<String, String>,
}

impl Names {
    fn symbol<'a>(&'a self, name: &'a str) -> &'a str {
        self.labels.get(name).map_or(name, String::as_str)
    }
}

fn by_symbol(names: &Names, calls: &BTreeMap<String, u32>) -> BTreeMap<String, u32> {
    let mut m = BTreeMap::new();
    for (n, c) in calls {
        *m.entry(names.symbol(n).to_string()).or_default() += c;
    }
    m
}

fn args_by_symbol(
    names: &Names,
    calls: &BTreeMap<(String, u32), u32>,
) -> BTreeMap<(String, u32), u32> {
    let mut m = BTreeMap::new();
    for ((n, a), c) in calls {
        *m.entry((names.symbol(n).to_string(), *a)).or_default() += c;
    }
    m
}

pub fn score(source: &Features, output: &Features, names: &Names) -> TextScore {
    let imported = |n: &String| names.imports.contains(n);
    TextScore {
        constants: multiset(&source.int_constants, &output.int_constants, significant),
        strings: multiset(&source.strings, &output.strings, |_| true),
        calls: multiset(
            &by_symbol(names, &source.calls),
            &by_symbol(names, &output.calls),
            imported,
        ),
        call_args: multiset(
            &args_by_symbol(names, &source.call_args),
            &args_by_symbol(names, &output.call_args),
            |(n, _)| imported(n),
        ),
        members: Recovery {
            truth: source.members,
            output: output.members,
            matched: source.members.min(output.members),
        },
    }
}

/// The functions a binary imports: its undefined dynamic symbols that are
/// not data objects, without symbol versions. Empty for a static binary.
pub fn imports(data: &[u8]) -> anyhow::Result<BTreeSet<String>> {
    use object::{Object, ObjectSymbol, SymbolKind};
    let file = object::File::parse(data)?;
    Ok(file
        .dynamic_symbols()
        .filter(|s| s.is_undefined() && !matches!(s.kind(), SymbolKind::Data | SymbolKind::Tls))
        .filter_map(|s| s.name().ok())
        .map(|n| n.split('@').next().unwrap_or(n).to_string())
        .filter(|n| !n.is_empty())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feats(code: &str) -> Features {
        let t = crate::csyntax::parse(code).unwrap();
        let def = crate::csyntax::output_function(&t, code, "f").unwrap();
        crate::csyntax::features(def, code)
    }

    fn imports_of(names: &[&str]) -> Names {
        Names {
            imports: names.iter().map(|s| s.to_string()).collect(),
            labels: BTreeMap::new(),
        }
    }

    #[test]
    fn counts_and_matches() {
        let src = feats(
            r#"int f(struct s *p){ if (p->n > 100) puts("big"); printf("%d %d\n", p->n, 7); helper(3); return p->n * 4 + 1; }"#,
        );
        let out = feats(
            r#"int f(long param_1){ if (100 < *(int *)(param_1 + 8)) puts("big"); printf("%d %d\n", *(int *)(param_1 + 8)); FUN_1000(3); return *(int *)(param_1 + 8) << 2 | 1; }"#,
        );
        let s = score(&src, &out, &imports_of(&["puts", "printf"]));
        // 100, 7, 3, 4 in the source; 100, 8 x3, 3, 2 in the output (0 and 1 left out)
        assert_eq!(
            s.constants,
            Recovery {
                truth: 4,
                output: 6,
                matched: 2
            }
        );
        assert_eq!(
            s.strings,
            Recovery {
                truth: 2,
                output: 2,
                matched: 2
            }
        );
        // helper is the program's own function: not counted on either side
        assert_eq!(
            s.calls,
            Recovery {
                truth: 2,
                output: 2,
                matched: 2
            }
        );
        // printf lost an argument
        assert_eq!(
            s.call_args,
            Recovery {
                truth: 2,
                output: 2,
                matched: 1
            }
        );
        assert_eq!(
            s.members,
            Recovery {
                truth: 3,
                output: 0,
                matched: 0
            }
        );
    }

    #[test]
    fn an_assembler_name_is_the_same_callee() {
        // the source calls sscanf, the binary imports __isoc23_sscanf; one
        // tool prints the symbol, another the source name: both kept it
        let src = feats(r#"int f(const char *s){ int v; sscanf(s, "%d", &v); return v; }"#);
        let mut names = imports_of(&["__isoc23_sscanf"]);
        names
            .labels
            .insert("sscanf".into(), "__isoc23_sscanf".into());
        for out in [
            r#"int f(char *p){ int v; __isoc23_sscanf(p, "%d", &v); return v; }"#,
            r#"int f(char *p){ int v; sscanf(p, "%d", &v); return v; }"#,
        ] {
            let s = score(&src, &feats(out), &names);
            assert_eq!(
                s.calls,
                Recovery {
                    truth: 1,
                    output: 1,
                    matched: 1
                },
                "{out}"
            );
            assert_eq!(
                s.call_args,
                Recovery {
                    truth: 1,
                    output: 1,
                    matched: 1
                },
                "{out}"
            );
        }
        // without the label the source's call is to no imported function
        let s = score(&src, &src, &imports_of(&["__isoc23_sscanf"]));
        assert_eq!(s.calls.truth, 0);
    }

    #[test]
    fn a_row_without_output_is_charged_the_source() {
        let src = feats(r#"void f(void){ puts("x"); }"#);
        let t = TextScore::truth_only(&src, &imports_of(&["puts"]));
        assert_eq!(
            t.strings,
            Recovery {
                truth: 1,
                output: 0,
                matched: 0
            }
        );
        assert_eq!(
            t.calls,
            Recovery {
                truth: 1,
                output: 0,
                matched: 0
            }
        );
        assert_eq!(t.truth(), [0, 1, 1, 1, 0]);
    }

    /// Linux only: a dynamically linked program imports `puts`; `stdout` is
    /// data and `main` is defined, so neither is an imported function.
    #[cfg(target_os = "linux")]
    #[test]
    fn imports_from_elf() {
        use std::process::Command;
        if Command::new("cc").arg("--version").output().is_err() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.c");
        std::fs::write(
            &src,
            "#include <stdio.h>\nint main(int c, char **v) { fputs(v[0], stdout); puts(\"x\"); return c; }\n",
        )
        .unwrap();
        let bin = d.path().join("a.out");
        assert!(Command::new("cc")
            .args(["-O0", "-fno-builtin"])
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .status()
            .unwrap()
            .success());
        let names = imports(&std::fs::read(&bin).unwrap()).unwrap();
        assert!(
            names.contains("puts") && names.contains("fputs"),
            "{names:?}"
        );
        assert!(
            !names.contains("stdout") && !names.contains("main"),
            "{names:?}"
        );
    }

    #[test]
    fn extra_output_never_matches_more_than_the_source() {
        let src = feats("void f(struct s *p){ p->a = 5; }");
        let out = feats("void f(struct s *p){ p->a = 5; p->b = 5; q.c = 5; }");
        let s = score(&src, &out, &Names::default());
        assert_eq!(
            s.members,
            Recovery {
                truth: 1,
                output: 3,
                matched: 1
            }
        );
        assert_eq!(
            s.constants,
            Recovery {
                truth: 1,
                output: 3,
                matched: 1
            }
        );
    }
}
