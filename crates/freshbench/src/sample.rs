//! The sample sets: a small, pinned, tool-blind subset of a corpus that one
//! tool can be run on in minutes, before a full sweep.
//!
//! Its ranking is the sample's, never M1's. The selection never reads a
//! tool's output or score;
//! it reads the corpus truth (`truth/*/targets.json`), the source of the
//! chosen binaries' translation units (for the source CFG size band) and the
//! clone audit checked in next to the manifest. Scores of a sample run come
//! from the normal scorer (`dataset::rescore`) over a corpus-shaped root that
//! holds only the sample's targets, so a row is byte-identical to the row a
//! full run gives for the same target.
//!
//! Rule `m1-sample-v1`:
//!
//! 1. A binary is eligible when it has at least [`MIN_BINARY_FUNCTIONS`]
//!    selected functions (per-binary start-up cost dominates some tools).
//! 2. Every build (arch x compiler x level, 48 in M1) gets exactly one binary:
//!    candidate (build, project) pairs are ordered by
//!    sha256(`m1-sample-v1/unit/<build>/<project>`) and taken greedily while
//!    the build is unfilled and the project is used fewer than
//!    [`PROJECT_CAP`] times; the project's binary with the most selected
//!    functions (then by name) is the one.
//! 3. In a chosen binary, functions that are not the first member of a
//!    renamed-clone group are set aside, the rest are put in the source CFG
//!    size bands of `bands.rs`, and each band keeps its [`QUOTA`] functions
//!    with the smallest sha256(`m1-sample-v1/function/<build>/<project>/<source>/<name>`).
//!
//! Rule `m2-cpp-sample-v1` (RFC M2, CPP-8) is the same rule with the prefix
//! `m2-cpp-sample-v1` in both hashes, for the C++ corpus `m2-cpp`. Its size
//! bands are read from the C++ source CFG (`lang::cpp`), the graph the C++
//! scorer builds for the same function; a function `lang::cpp` cannot build
//! a graph for is unbanded, as an unreadable C definition is in M1.
//!
//! Rule `m2-go-sample-v2` (`docs/rfc-stratification.md` 6.6) is stratified by
//! size band and matched across configurations:
//!
//! 1. A unit is an (arch, compiler, project, binary) whose binary is banded in
//!    the corpus rule's reference build (project code bytes of
//!    `provenance/code-bytes.json`) and has at least [`MIN_BINARY_FUNCTIONS`]
//!    selected functions in the reference configuration of its arch.
//! 2. There is one slot per (size band, arch, compiler), filled in the rule's
//!    order. Its candidates are ordered by
//!    sha256(`m2-go-sample-v2/unit/<arch>-<compiler>/<project>/<binary>`); a
//!    project already taken in the band is skipped while another is left, and
//!    no project takes more than [`PROJECT_CAP`] slots.
//! 3. The binary is used at every configuration, with the quotas of v1 and the
//!    hash sha256(`m2-go-sample-v2/function/<project>/<source>/<name>`), which
//!    names no build: the same functions where they exist.
//! 4. A slot without a candidate, or a configuration in which the binary has
//!    no row, is listed in the header and never filled from another.
//!
//! Rule `m2-c-sample-v2` is the same rule with its own name in both hashes, for
//! the C corpus `m2-c`: the size bands of its functions come from the C source
//! CFG, as in M1, and renamed clones are set aside, so it needs the clone audit
//! of every architecture of the corpus rule.
//!
//! The rule is chosen by the language of the corpus truth
//! ([`Rule::for_language`]), never by a flag: a language without a rule here
//! has no sample set, and a corpus that mixes languages is refused. C has two
//! corpora with a rule: the corpus rule passed to [`generate`] says which, and
//! without one it is M1's, which has none ([`Rule::for_corpus`]).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::bands::BANDS;
use crate::clones::{Level, Report};
use crate::corpus::{units, Unit};
use crate::i18n::{sample as tx, Lang, Place};
use crate::language::Language;
use crate::manifest::sha256_bytes;
use crate::prepare::PreparedBuild;
use crate::rows::{Outcome, Row, RowKey, Table};

/// A sample rule: its name, which is also the prefix of both of its hashes,
/// and the one corpus and language it is defined for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub name: &'static str,
    /// the `corpus` a sample file of this rule names in its header
    pub corpus: &'static str,
    pub language: Language,
}

pub const M1: Rule = Rule {
    name: "m1-sample-v1",
    corpus: "M1",
    language: Language::C,
};
pub const M2_CPP: Rule = Rule {
    name: "m2-cpp-sample-v1",
    corpus: "m2-cpp",
    language: Language::Cpp,
};
pub const M2_GO: Rule = Rule {
    name: "m2-go-sample-v2",
    corpus: "m2-go",
    language: Language::Go,
};
pub const M2_C: Rule = Rule {
    name: "m2-c-sample-v2",
    corpus: "m2-c",
    language: Language::C,
};
/// The first rule of a language is the one its rows have without a corpus rule.
pub const RULES: [Rule; 4] = [M1, M2_CPP, M2_GO, M2_C];
/// The M1 rule's name.
pub const RULE: &str = M1.name;

impl Rule {
    /// The `*-v2` rules of `docs/rfc-stratification.md` 6.6.
    fn stratified(&self) -> bool {
        self.name.ends_with("-v2")
    }

    pub fn named(name: &str) -> Result<Rule> {
        RULES
            .into_iter()
            .find(|r| r.name == name)
            .with_context(|| format!("unknown sample rule {name}"))
    }

    /// The rule of a corpus of language `l`, by its language alone. C is M1's.
    pub fn for_language(l: Language) -> Result<Rule> {
        RULES
            .into_iter()
            .find(|r| r.language == l)
            .with_context(|| format!("no sample rule is defined for language {l}"))
    }

    /// The rule of the corpus at `root` whose language rule is `self`: another
    /// rule of the same language if the corpus rule at `rule` names its corpus.
    /// A C corpus with project code bytes is not M1, so it needs that file.
    fn for_corpus(self, root: &Path, rule: Option<&Path>) -> Result<Rule> {
        #[derive(Deserialize)]
        struct Named {
            corpus: String,
        }
        let Some(path) = rule else {
            anyhow::ensure!(
                self != M1 || !root.join(CODE_BYTES).exists(),
                "a C corpus with {CODE_BYTES} is not M1: its sample needs the corpus rule"
            );
            return Ok(self);
        };
        let named: Named = serde_json::from_slice(
            &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
        )
        .with_context(|| format!("parse {}", path.display()))?;
        let found = RULES
            .into_iter()
            .find(|r| r.language == self.language && r.corpus == named.corpus);
        // a `*-v2` rule refuses another corpus's file itself; M1 has no such file
        anyhow::ensure!(
            found.is_some() || self != M1,
            "no C sample rule is defined for corpus {}",
            named.corpus
        );
        Ok(found.unwrap_or(self))
    }

    /// The one language of `langs`; none or several is an error.
    fn of_languages(langs: impl IntoIterator<Item = Language>, what: &str) -> Result<Rule> {
        let set: BTreeSet<Language> = langs.into_iter().collect();
        anyhow::ensure!(
            set.len() == 1,
            "{what} must all be of one language, found {}",
            if set.is_empty() {
                "none".to_string()
            } else {
                set.iter()
                    .map(|l| l.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        );
        let one = set.into_iter().next().context("one language")?;
        Rule::for_language(one)
    }
}
pub const MIN_BINARY_FUNCTIONS: usize = 60;
pub const PROJECT_CAP: usize = 3;
/// Functions kept per size band, in `bands::BANDS` order.
pub const QUOTA: [usize; 6] = [2, 4, 6, 4, 2, 2];
/// Marker file in a sample root and in a run directory; the publication gate
/// refuses anything next to one.
pub const MARKER: &str = "SAMPLE.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub rule: String,
    pub corpus: String,
    pub corpus_revision: String,
    /// sha256 of the uncompressed corpus manifest the truth was verified against
    pub manifest_sha256: String,
    pub min_binary_functions: usize,
    pub project_cap: usize,
    pub quota: BTreeMap<String, usize>,
    pub builds: usize,
    pub binaries: usize,
    pub projects: usize,
    pub rows: usize,
    /// distinct (project, source file, function) of the rows
    pub distinct_functions: usize,
    /// the same after dropping identities that are a renamed-clone copy in
    /// any architecture's audit. Copies are never selected for their own
    /// architecture's rows, but one can be a copy in another architecture's
    /// audit, so this can be below `distinct_functions` (786 vs 784 in v1)
    pub distinct_functions_after_clone_dedup: usize,
    /// functions of the chosen binaries with no readable source definition
    pub unbanded_functions: usize,
    /// set when this file is a tier derived from a sample file
    /// (`sample_tier`), absent in the sample set itself
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<crate::sample_tier::Tier>,
    /// set when this file is a rotating sample or a holdout
    /// (`sample_rotation`): drawn from the corpus with a salt, and kept
    /// disjoint from the samples it names. Absent in the sample set itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derivation: Option<crate::sample_rotation::Derivation>,
    /// the cells of a `*-v2` rule; absent in every other sample file
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stratified: Option<Stratified>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stratified {
    /// (name, lowest, highest) project code bytes, as the corpus rule has them
    pub size_bands: Vec<(String, u64, Option<u64>)>,
    /// the binary of every filled slot
    pub binaries: Vec<StratifiedBinary>,
    /// `<size band>/<arch>-<compiler>` without a binary, `<size band>/<build>`
    /// where the slot's binary has no row
    pub short_cells: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StratifiedBinary {
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub binary: String,
    pub size_band: String,
    pub project_code_bytes: u64,
}

#[derive(Serialize, Deserialize)]
struct HeaderLine {
    sample_set: Header,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SampleRow {
    pub project: String,
    pub arch: String,
    pub compiler: String,
    pub config: String,
    pub binary: String,
    pub function: String,
    pub source: String,
    pub band: String,
    pub source_nodes: u32,
}

impl SampleRow {
    pub fn key(&self) -> RowKey {
        RowKey {
            project: self.project.clone(),
            arch: self.arch.clone(),
            compiler: self.compiler.clone(),
            config: self.config.clone(),
            binary: self.binary.clone(),
            function: self.function.clone(),
        }
    }
    pub fn build(&self) -> String {
        crate::rows::build_name(&self.arch, &self.compiler, &self.config)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub header: Header,
    pub rows: Vec<SampleRow>,
}

impl Sample {
    pub fn render(&self) -> Result<String> {
        let mut s = serde_json::to_string(&HeaderLine {
            sample_set: self.header.clone(),
        })?;
        s.push('\n');
        for r in &self.rows {
            s.push_str(&serde_json::to_string(r)?);
            s.push('\n');
        }
        Ok(s)
    }

    pub fn parse(text: &str) -> Result<Sample> {
        let mut lines = text.lines().filter(|l| !l.trim().is_empty());
        let head: HeaderLine =
            serde_json::from_str(lines.next().context("empty sample file")?).context("header")?;
        let rows: Vec<SampleRow> = lines
            .map(|l| serde_json::from_str(l).context("sample row"))
            .collect::<Result<_>>()?;
        let s = Sample {
            header: head.sample_set,
            rows,
        };
        s.validate()?;
        Ok(s)
    }

    pub fn read(path: &Path) -> Result<Sample> {
        Sample::parse(&std::fs::read_to_string(path).with_context(|| path.display().to_string())?)
    }

    /// Internal consistency: sorted, no duplicates, counts match the header.
    pub fn validate(&self) -> Result<()> {
        let h = &self.header;
        let rule = Rule::named(&h.rule)?;
        crate::sample_tier::check_shape(h)?;
        crate::sample_rotation::check_shape(h)?;
        anyhow::ensure!(
            h.corpus == rule.corpus,
            "sample rule {} is defined for corpus {}, not {}",
            rule.name,
            rule.corpus,
            h.corpus
        );
        anyhow::ensure!(
            self.rows.windows(2).all(|w| w[0].key() < w[1].key()),
            "sample rows are not sorted by key or repeat a row"
        );
        anyhow::ensure!(self.rows.len() == h.rows, "header says {} rows", h.rows);
        let bins: BTreeSet<_> = self
            .rows
            .iter()
            .map(|r| (r.build(), &r.project, &r.binary))
            .collect();
        anyhow::ensure!(bins.len() == h.binaries, "header binary count differs");
        let builds: BTreeSet<_> = self.rows.iter().map(|r| r.build()).collect();
        anyhow::ensure!(builds.len() == h.builds, "header build count differs");
        let ids: BTreeSet<_> = self.rows.iter().map(|r| r.identity()).collect();
        anyhow::ensure!(
            ids.len() == h.distinct_functions,
            "header distinct function count differs"
        );
        for r in &self.rows {
            anyhow::ensure!(
                crate::bands::band(Some(r.source_nodes)) == r.band,
                "band of {} does not match its {} nodes",
                r.function,
                r.source_nodes
            );
        }
        Ok(())
    }

    /// (build, project) units the sample touches.
    pub fn units(&self) -> BTreeSet<(String, String)> {
        self.rows
            .iter()
            .map(|r| (r.build(), r.project.clone()))
            .collect()
    }

    pub fn label(&self) -> String {
        if let Some(d) = &self.header.derivation {
            return format!(
                "{} of the sample set, {} rows, {} distinct functions \u{2014} {}",
                d.what(),
                self.header.rows,
                self.header.distinct_functions,
                d.caveat()
            );
        }
        if let Some(t) = &self.header.tier {
            return format!(
                "{} tier of the sample set, {} rows, {} distinct functions \u{2014} a smoke signal, not the leaderboard",
                t.rule.trim_end_matches("-v1"),
                self.header.rows,
                self.header.distinct_functions
            );
        }
        format!(
            "sample set, {} rows, {} distinct functions \u{2014} not the leaderboard",
            self.header.rows, self.header.distinct_functions
        )
    }
}

impl SampleRow {
    pub fn identity(&self) -> (String, String, String) {
        (
            self.project.clone(),
            self.source.clone(),
            self.function.clone(),
        )
    }
}

fn h(s: String) -> String {
    sha256_bytes(s.as_bytes())
}

/// Identities (project, source, name) that are not the first member of a
/// renamed-clone group, per architecture.
/// (project, source file, function name)
pub type Identity = (String, String, String);

pub fn clone_copies(reports: &[Report]) -> Result<BTreeMap<String, HashSet<Identity>>> {
    let mut out: BTreeMap<String, HashSet<_>> = BTreeMap::new();
    for r in reports {
        let arch = r
            .arch
            .clone()
            .context("a clone audit must name its architecture")?;
        let l = r
            .levels
            .iter()
            .find(|l| l.level == Level::Renamed)
            .context("no renamed level in a clone audit")?;
        anyhow::ensure!(
            l.top.len() == l.groups,
            "clone audit lists {} of {} groups",
            l.top.len(),
            l.groups
        );
        let set = out.entry(arch).or_default();
        for f in l.top.iter().flat_map(|g| g.members.iter().skip(1)) {
            set.insert((f.project.clone(), f.source.clone(), f.name.clone()));
        }
    }
    Ok(out)
}

/// A binary: (build, project, binary name).
pub type BinaryId = (String, String, String);

/// What makes a derived sample (rotating, holdout) differ from the pinned one.
/// The default is the pinned rule, byte for byte.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// `rotating/<period>` or `holdout/<salt>`: put after the rule's name in
    /// both hashes, so another salt is another, equally tool-blind draw
    pub salt: Option<String>,
    /// binaries another sample took: never chosen
    pub exclude_binaries: BTreeSet<BinaryId>,
    /// functions (project, source, name) another sample has, in any build:
    /// never kept
    pub exclude_functions: BTreeSet<Identity>,
}

impl Selection {
    /// The prefix of both hashes.
    fn prefix(&self, rule: Rule) -> String {
        match &self.salt {
            Some(s) => format!("{}/{s}", rule.name),
            None => rule.name.to_string(),
        }
    }

    /// A derived draw may leave a build without a binary (the others are
    /// taken); the pinned sample must not.
    fn derived(&self) -> bool {
        self.salt.is_some() || !self.exclude_binaries.is_empty()
    }
}

/// build -> (project, binary)
type Chosen = BTreeMap<String, (String, String)>;

/// Pick one (project, binary) per build, and the builds left without one (only
/// a derived draw may leave one). Pure function of the pool.
fn choose_binaries(us: &[Unit], rule: Rule, sel: &Selection) -> Result<(Chosen, Vec<String>)> {
    let prefix = sel.prefix(rule);
    let mut pairs: Vec<(String, String, String, String)> = Vec::new();
    let mut builds = BTreeSet::new();
    for u in us {
        builds.insert(u.build.clone());
        let best = u
            .targets
            .binaries
            .iter()
            .map(|(n, b)| {
                // Functions another sample already holds do not count: a
                // binary they emptied would otherwise be chosen and give no
                // rows. Nothing is excluded in the pinned selection, so its
                // count (and so its choice) is the plain function count.
                let left = b
                    .functions
                    .iter()
                    .filter(|f| {
                        !sel.exclude_functions.contains(&(
                            u.targets.project.clone(),
                            f.source.clone(),
                            f.name.clone(),
                        ))
                    })
                    .count();
                (left, n)
            })
            .filter(|(c, _)| *c >= MIN_BINARY_FUNCTIONS)
            .filter(|(_, n)| {
                !sel.exclude_binaries.contains(&(
                    u.build.clone(),
                    u.targets.project.clone(),
                    (*n).clone(),
                ))
            })
            .min_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        if let Some((_, bin)) = best {
            pairs.push((
                h(format!("{prefix}/unit/{}/{}", u.build, u.targets.project)),
                u.build.clone(),
                u.targets.project.clone(),
                bin.clone(),
            ));
        }
    }
    pairs.sort();
    let mut chosen: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    for (_, build, project, bin) in pairs {
        if chosen.contains_key(&build) || used.get(&project).copied().unwrap_or(0) >= PROJECT_CAP {
            continue;
        }
        *used.entry(project.clone()).or_default() += 1;
        chosen.insert(build, (project, bin));
    }
    let mut left_out = Vec::new();
    for b in &builds {
        if chosen.contains_key(b) {
            continue;
        }
        anyhow::ensure!(
            sel.derived(),
            "no eligible binary left for build {b} (cap {PROJECT_CAP} per project)"
        );
        left_out.push(b.clone());
    }
    anyhow::ensure!(
        !chosen.is_empty(),
        "no eligible binary is left in any build after leaving out the binaries of the other samples"
    );
    Ok((chosen, left_out))
}

/// Source CFG node count of every function of `binary`, by (translation unit
/// file, name): two statics of one name in two TUs have their own counts.
/// None when the definition cannot be read or has no graph in the language's
/// source CFG; a TU file that cannot be read at all is an error.
fn source_nodes(
    root: &Path,
    pb: &PreparedBuild,
    binary: &str,
    language: Language,
) -> Result<BTreeMap<(String, String), Option<u32>>> {
    let mut out = BTreeMap::new();
    let mut by_tu: BTreeMap<&str, Vec<&crate::prepare::SelectedFunction>> = BTreeMap::new();
    for f in &pb.binaries[binary].functions {
        by_tu.entry(&f.source_path).or_default().push(f);
    }
    for (sp, fs) in by_tu {
        let p = root.join(sp);
        let text = std::fs::read(&p)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .with_context(|| {
                format!(
                    "source {} of a chosen binary is needed to place its functions in size bands",
                    p.display()
                )
            })?;
        match language {
            Language::C => {
                let tree = crate::csyntax::parse(&text).ok();
                let defs = tree
                    .as_ref()
                    .map(|t| crate::csyntax::definitions(t, &text))
                    .unwrap_or_default();
                for f in fs {
                    let nodes = defs
                        .get(f.name.as_str())
                        .copied()
                        .flatten()
                        .map(|d| crate::cfg::build(d, &text).nodes() as u32);
                    out.insert((sp.to_string(), f.name.clone()), nodes);
                }
            }
            Language::Cpp => {
                // the C++ scorer's own lookup (`lang::cpp::tu_truth`): the
                // declaration site and the qualified name, never the name alone
                let tu = crate::lang::cpp::Tu::from_text(text);
                for f in fs {
                    let nodes = tu.as_ref().and_then(|tu| {
                        let name = f.qualified_name.as_deref().unwrap_or(&f.name);
                        crate::lang::cpp::function(tu, &f.source, f.line?, name)
                            .ok()
                            .map(|found| found.graph.nodes() as u32)
                    });
                    out.insert((sp.to_string(), f.name.clone()), nodes);
                }
            }
            Language::Go => {
                for f in fs {
                    let nodes = f.line.and_then(|line| {
                        let name = f.qualified_name.as_deref().unwrap_or(&f.name);
                        crate::lang::go::function(&text, &f.source, line, name)
                            .ok()
                            .map(|(graph, ..)| graph.nodes() as u32)
                    });
                    out.insert((sp.to_string(), f.name.clone()), nodes);
                }
            }
            other => bail!("no sample size bands for language {other}"),
        }
    }
    Ok(out)
}

pub struct Inputs<'a> {
    pub root: &'a Path,
    /// the pinned manifest; the truth files are checked against it
    pub manifest: Option<&'a Path>,
    pub revision: &'a str,
    pub clone_audits: &'a [Report],
    /// `selection/<corpus>/rule.json`, which a `*-v2` sample rule reads its
    /// size bands, reference build and configurations from
    pub rule: Option<&'a Path>,
}

pub fn generate(inp: &Inputs) -> Result<Sample> {
    Ok(generate_with(inp, &Selection::default())?.0)
}

/// [`generate`] with a [`Selection`], and the builds a derived draw left out.
pub fn generate_with(inp: &Inputs, sel: &Selection) -> Result<(Sample, Vec<String>)> {
    let mut manifest_sha = String::new();
    if let Some(m) = inp.manifest {
        let entries = crate::manifest::read(m)?;
        let mut raw = Vec::new();
        {
            use std::io::Read;
            let f = std::fs::File::open(m)?;
            if m.extension().is_some_and(|e| e == "gz") {
                flate2::read::GzDecoder::new(f).read_to_end(&mut raw)?;
            } else {
                std::io::BufReader::new(f).read_to_end(&mut raw)?;
            }
        }
        manifest_sha = sha256_bytes(&raw);
        let mut n = 0;
        for e in entries.iter().filter(|e| e.path.starts_with("truth/")) {
            let got = crate::manifest::sha256_file(&inp.root.join(&e.path))
                .with_context(|| format!("truth file {} of the manifest", e.path))?;
            anyhow::ensure!(
                got == e.sha256,
                "truth file {} differs from the manifest",
                e.path
            );
            n += 1;
        }
        anyhow::ensure!(n > 0, "the manifest lists no truth files");
    }
    let copies = clone_copies(inp.clone_audits)?;
    let us = units(inp.root)?;
    anyhow::ensure!(!us.is_empty(), "no truth under {}", inp.root.display());
    let rule = Rule::of_languages(us.iter().map(|u| u.targets.language), "the corpus builds")?
        .for_corpus(inp.root, inp.rule)?;
    if rule.stratified() {
        anyhow::ensure!(
            !sel.derived(),
            "rotating samples and holdouts are not defined for rule {}",
            rule.name
        );
        let s = generate_stratified(inp, rule, &us, &copies, manifest_sha)?;
        return Ok((s, Vec::new()));
    }
    let (picked, left_out) = choose_binaries(&us, rule, sel)?;
    let prefix = sel.prefix(rule);
    let by_unit: BTreeMap<(&str, &str), &Unit> = us
        .iter()
        .map(|u| ((u.build.as_str(), u.targets.project.as_str()), u))
        .collect();
    let work: Vec<(&String, &(String, String))> = picked.iter().collect();
    let pool = crate::dataset::big_stack_pool()?;
    use rayon::prelude::*;
    let per: Vec<Result<(Vec<SampleRow>, usize)>> = pool.install(|| {
        work.par_iter()
            .map(|(build, (project, bin))| {
                let u = by_unit[&(build.as_str(), project.as_str())];
                let pb = &u.targets;
                binary_rows(
                    inp.root,
                    pb,
                    bin,
                    rule.language,
                    &copies,
                    &sel.exclude_functions,
                    |f| {
                        format!(
                            "{prefix}/function/{build}/{}/{}/{}",
                            pb.project, f.source, f.name
                        )
                    },
                )
            })
            .collect()
    });
    let mut rows = Vec::new();
    let mut unbanded = 0;
    let mut chosen: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut left_out = left_out;
    for ((build, pick), p) in work.iter().zip(per) {
        let (r, u) = p?;
        // A derived draw may come up empty (its functions all unbanded, copies
        // or held by another sample): the build is left out, as when it has no
        // eligible binary. The pinned sample never does, and `validate` says so.
        if r.is_empty() && sel.derived() {
            left_out.push((*build).clone());
            continue;
        }
        chosen.insert((*build).clone(), (*pick).clone());
        rows.extend(r);
        unbanded += u;
    }
    left_out.sort();
    anyhow::ensure!(
        !chosen.is_empty() || !sel.derived(),
        "no function is left in any chosen binary after leaving out the other samples"
    );
    rows.sort_by_key(|r| r.key());
    let ids: BTreeSet<_> = rows.iter().map(|r| r.identity()).collect();
    let after: BTreeSet<_> = ids
        .iter()
        .filter(|(p, s, n)| {
            !copies
                .values()
                .any(|set| set.contains(&(p.clone(), s.clone(), n.clone())))
        })
        .collect();
    let header = Header {
        rule: rule.name.into(),
        corpus: rule.corpus.into(),
        corpus_revision: inp.revision.into(),
        manifest_sha256: manifest_sha,
        min_binary_functions: MIN_BINARY_FUNCTIONS,
        project_cap: PROJECT_CAP,
        quota: BANDS
            .iter()
            .zip(QUOTA)
            .map(|(b, q)| (b.0.to_string(), q))
            .collect(),
        builds: chosen.len(),
        binaries: chosen.len(),
        projects: chosen.values().map(|c| &c.0).collect::<BTreeSet<_>>().len(),
        rows: rows.len(),
        distinct_functions: ids.len(),
        distinct_functions_after_clone_dedup: after.len(),
        unbanded_functions: unbanded,
        tier: None,
        derivation: None,
        stratified: None,
    };
    let s = Sample { header, rows };
    s.validate()?;
    Ok((s, left_out))
}

/// The sample rows of one binary of one build, and the functions of it without
/// a source CFG: clones and `exclude` set aside, the rest put in the source
/// CFG size bands, each band keeping its [`QUOTA`] smallest hashes of `key`.
fn binary_rows(
    root: &Path,
    pb: &PreparedBuild,
    bin: &str,
    language: Language,
    copies: &BTreeMap<String, HashSet<Identity>>,
    exclude: &BTreeSet<Identity>,
    key: impl Fn(&crate::prepare::SelectedFunction) -> String,
) -> Result<(Vec<SampleRow>, usize)> {
    let nodes = source_nodes(root, pb, bin, language)?;
    let mut unbanded = 0;
    let mut bands: Vec<Vec<(String, SampleRow)>> = vec![Vec::new(); BANDS.len()];
    for f in &pb.binaries[bin].functions {
        let Some(Some(n)) = nodes.get(&(f.source_path.clone(), f.name.clone())) else {
            unbanded += 1;
            continue;
        };
        let identity = (pb.project.clone(), f.source.clone(), f.name.clone());
        if copies.get(&pb.arch).is_some_and(|s| s.contains(&identity))
            || exclude.contains(&identity)
        {
            continue;
        }
        let label = crate::bands::band(Some(*n));
        let bi = BANDS.iter().position(|b| b.0 == label).unwrap_or(0);
        bands[bi].push((
            h(key(f)),
            SampleRow {
                project: pb.project.clone(),
                arch: pb.arch.clone(),
                compiler: pb.compiler.clone(),
                config: pb.config.clone(),
                binary: bin.to_string(),
                function: f.name.clone(),
                source: f.source.clone(),
                band: label.to_string(),
                source_nodes: *n,
            },
        ));
    }
    let mut rows = Vec::new();
    for (bi, mut c) in bands.into_iter().enumerate() {
        c.sort_by(|a, b| a.0.cmp(&b.0));
        rows.extend(c.into_iter().take(QUOTA[bi]).map(|(_, r)| r));
    }
    Ok((rows, unbanded))
}

/// The parts of `selection/<corpus>/rule.json` a `*-v2` sample rule reads.
#[derive(Deserialize)]
struct CorpusRule {
    corpus: String,
    arches: Vec<String>,
    compilers: Vec<String>,
    configs: Vec<String>,
    strata: CorpusStrata,
}

#[derive(Deserialize)]
struct CorpusStrata {
    reference_build: ReferenceBuild,
    size_bands: Vec<(String, u64, Option<u64>)>,
}

#[derive(Deserialize)]
struct ReferenceBuild {
    config: String,
    arch: String,
    compiler: String,
}

/// One entry of `provenance/code-bytes.json`, as preparation writes it.
#[derive(Deserialize)]
struct CodeSize {
    build: String,
    project: String,
    file: String,
    project_code_bytes: u64,
    banded: bool,
}

const CODE_BYTES: &str = "provenance/code-bytes.json";

fn generate_stratified(
    inp: &Inputs,
    rule: Rule,
    us: &[Unit],
    copies: &BTreeMap<String, HashSet<Identity>>,
    manifest_sha: String,
) -> Result<Sample> {
    let path = inp
        .rule
        .with_context(|| format!("sample rule {} needs the corpus rule", rule.name))?;
    let corpus: CorpusRule = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )
    .with_context(|| format!("parse {}", path.display()))?;
    anyhow::ensure!(
        corpus.corpus == rule.corpus,
        "sample rule {} is defined for corpus {}, not {}",
        rule.name,
        rule.corpus,
        corpus.corpus
    );
    if rule.language == Language::C {
        // a missing audit would let renamed clones into the sample unseen
        for arch in &corpus.arches {
            anyhow::ensure!(
                copies.contains_key(arch),
                "sample rule {} needs the clone audit of {arch}",
                rule.name
            );
        }
    }
    let sizes = inp.root.join(CODE_BYTES);
    let bytes = std::fs::read(&sizes).with_context(|| format!("read {}", sizes.display()))?;
    if let Some(m) = inp.manifest {
        let listed = crate::manifest::read(m)?
            .into_iter()
            .find(|e| e.path == CODE_BYTES)
            .with_context(|| format!("the manifest does not list {CODE_BYTES}"))?;
        anyhow::ensure!(
            listed.sha256 == sha256_bytes(&bytes),
            "{CODE_BYTES} differs from the manifest"
        );
    }
    let reference = &corpus.strata.reference_build;
    let reference_build =
        crate::rows::build_name(&reference.arch, &reference.compiler, &reference.config);
    // (project, binary) -> project code bytes in the reference build
    let code: BTreeMap<(String, String), u64> = serde_json::from_slice::<Vec<CodeSize>>(&bytes)
        .with_context(|| format!("parse {}", sizes.display()))?
        .into_iter()
        .filter(|c| c.banded && c.build == reference_build)
        .map(|c| ((c.project, c.file), c.project_code_bytes))
        .collect();
    let by_unit: BTreeMap<(&str, &str), &Unit> = us
        .iter()
        .map(|u| ((u.build.as_str(), u.targets.project.as_str()), u))
        .collect();

    let mut used: BTreeMap<String, usize> = BTreeMap::new();
    let mut slots = Vec::new();
    let mut short = Vec::new();
    let mut rows = Vec::new();
    let mut unbanded = 0;
    for (band, lowest, highest) in &corpus.strata.size_bands {
        let mut in_band: BTreeSet<String> = BTreeSet::new();
        for arch in &corpus.arches {
            for compiler in &corpus.compilers {
                let build = crate::rows::build_name(arch, compiler, &reference.config);
                let mut candidates: Vec<(String, &str, &str, u64)> = Vec::new();
                for u in us.iter().filter(|u| u.build == build) {
                    let project = u.targets.project.as_str();
                    for (binary, b) in &u.targets.binaries {
                        let Some(&bytes) = code.get(&(project.to_string(), binary.clone())) else {
                            continue;
                        };
                        if bytes < *lowest
                            || highest.is_some_and(|h| bytes > h)
                            || b.functions.len() < MIN_BINARY_FUNCTIONS
                            || used.get(project).copied().unwrap_or(0) >= PROJECT_CAP
                        {
                            continue;
                        }
                        let order = h(format!(
                            "{}/unit/{arch}-{compiler}/{project}/{binary}",
                            rule.name
                        ));
                        candidates.push((order, project, binary, bytes));
                    }
                }
                candidates.sort();
                let chosen = candidates
                    .iter()
                    .find(|c| !in_band.contains(c.1))
                    .or(candidates.first());
                let Some(&(_, project, binary, bytes)) = chosen else {
                    short.push(format!("{band}/{arch}-{compiler}"));
                    continue;
                };
                *used.entry(project.to_string()).or_default() += 1;
                in_band.insert(project.to_string());
                slots.push(StratifiedBinary {
                    project: project.to_string(),
                    arch: arch.clone(),
                    compiler: compiler.clone(),
                    binary: binary.to_string(),
                    size_band: band.clone(),
                    project_code_bytes: bytes,
                });
                for config in &corpus.configs {
                    let build = crate::rows::build_name(arch, compiler, config);
                    let found = by_unit
                        .get(&(build.as_str(), project))
                        .filter(|u| u.targets.binaries.contains_key(binary));
                    let drawn = match found {
                        Some(u) => binary_rows(
                            inp.root,
                            &u.targets,
                            binary,
                            rule.language,
                            copies,
                            &BTreeSet::new(),
                            |f| format!("{}/function/{project}/{}/{}", rule.name, f.source, f.name),
                        )?,
                        None => (Vec::new(), 0),
                    };
                    if drawn.0.is_empty() {
                        short.push(format!("{band}/{build}"));
                    }
                    rows.extend(drawn.0);
                    unbanded += drawn.1;
                }
            }
        }
    }
    anyhow::ensure!(!rows.is_empty(), "no size band has an eligible binary");
    rows.sort_by_key(|r| r.key());
    let ids: BTreeSet<_> = rows.iter().map(|r| r.identity()).collect();
    let after = ids
        .iter()
        .filter(|id| !copies.values().any(|set| set.contains(*id)))
        .count();
    let builds: BTreeSet<_> = rows.iter().map(|r| r.build()).collect();
    let binaries: BTreeSet<_> = rows
        .iter()
        .map(|r| (r.build(), &r.project, &r.binary))
        .collect();
    let header = Header {
        rule: rule.name.into(),
        corpus: rule.corpus.into(),
        corpus_revision: inp.revision.into(),
        manifest_sha256: manifest_sha,
        min_binary_functions: MIN_BINARY_FUNCTIONS,
        project_cap: PROJECT_CAP,
        quota: BANDS
            .iter()
            .zip(QUOTA)
            .map(|(b, q)| (b.0.to_string(), q))
            .collect(),
        builds: builds.len(),
        binaries: binaries.len(),
        projects: rows
            .iter()
            .map(|r| &r.project)
            .collect::<BTreeSet<_>>()
            .len(),
        rows: rows.len(),
        distinct_functions: ids.len(),
        distinct_functions_after_clone_dedup: after,
        unbanded_functions: unbanded,
        tier: None,
        derivation: None,
        stratified: Some(Stratified {
            size_bands: corpus.strata.size_bands,
            binaries: slots,
            short_cells: short,
        }),
    };
    let s = Sample { header, rows };
    s.validate()?;
    Ok(s)
}

/// Corpus-relative files a sample run needs. Without `root`, the truth,
/// stripped and unstripped binaries (derivable from the sample alone); with a
/// root that has the truth, also the source files of the chosen functions.
pub fn needed_files(s: &Sample, root: Option<&Path>) -> Result<Vec<String>> {
    let mut out = BTreeSet::new();
    for r in &s.rows {
        let b = r.build();
        out.insert(format!("truth/{b}/{}/targets.json", r.project));
        out.insert(format!("stripped/{b}/{}/{}", r.project, r.binary));
        out.insert(format!("binaries/{b}/{}/{}", r.project, r.binary));
    }
    if let Some(root) = root {
        for (_, wanted) in filtered_truth(root, s)? {
            for f in wanted.binaries.values().flat_map(|b| &b.functions) {
                out.insert(f.source_path.clone());
            }
        }
    }
    Ok(out.into_iter().collect())
}

fn read_truth(root: &Path, build: &str, project: &str) -> Result<PreparedBuild> {
    let p = root
        .join("truth")
        .join(build)
        .join(project)
        .join("targets.json");
    serde_json::from_slice(&std::fs::read(&p).with_context(|| format!("read {}", p.display()))?)
        .with_context(|| format!("parse {}", p.display()))
}

/// For each unit of the sample: (its full truth's identity, the truth cut to
/// the sample's functions). A sample function the truth lacks is an error: the
/// corpus is not the one the sample was generated on.
fn filtered_truth(root: &Path, s: &Sample) -> Result<Vec<(PreparedBuild, PreparedBuild)>> {
    let mut out = Vec::new();
    for (build, project) in s.units() {
        let full = read_truth(root, &build, &project)?;
        let mut cut: PreparedBuild = serde_json::from_value(serde_json::to_value(&full)?)?;
        let wanted: BTreeSet<(&str, &str)> = s
            .rows
            .iter()
            .filter(|r| r.build() == build && r.project == project)
            .map(|r| (r.binary.as_str(), r.function.as_str()))
            .collect();
        for (bin, b) in cut.binaries.iter_mut() {
            b.functions
                .retain(|f| wanted.contains(&(bin.as_str(), f.name.as_str())));
        }
        cut.binaries.retain(|_, b| !b.functions.is_empty());
        let found: usize = cut.binaries.values().map(|b| b.functions.len()).sum();
        anyhow::ensure!(
            found == wanted.len(),
            "{build}/{project}: the truth has {found} of the sample's {} functions; \
             this is not the corpus the sample was generated on",
            wanted.len()
        );
        // a function name occurring twice in a binary would be ambiguous
        out.push((full, cut));
    }
    Ok(out)
}

fn put(src: &Path, dst: &Path) -> Result<()> {
    if let (Ok(a), Ok(b)) = (std::fs::metadata(src), std::fs::metadata(dst)) {
        if a.len() == b.len() {
            return Ok(());
        }
    }
    std::fs::create_dir_all(dst.parent().unwrap())?;
    std::fs::copy(src, dst).with_context(|| format!("copy {}", src.display()))?;
    Ok(())
}

/// Build a corpus-shaped root holding only the sample's targets. `decompile`,
/// `rescore`, `sweep run` and `report --corpus` work on it as on the corpus.
pub fn prepare(corpus: &Path, s: &Sample, out: &Path) -> Result<()> {
    // outputs left by an earlier run or import are never rescored silently
    let old = out.join("results");
    if old.is_dir() {
        std::fs::remove_dir_all(&old)?;
    }
    for (_, cut) in filtered_truth(corpus, s)? {
        let build = crate::rows::build_name(&cut.arch, &cut.compiler, &cut.config);
        let dir = out.join("truth").join(&build).join(&cut.project);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("targets.json"), serde_json::to_vec_pretty(&cut)?)?;
        for (bin, b) in &cut.binaries {
            for kind in ["stripped", "binaries"] {
                let rel = format!("{kind}/{build}/{}/{bin}", cut.project);
                put(&corpus.join(&rel), &out.join(&rel))?;
            }
            for f in &b.functions {
                put(&corpus.join(&f.source_path), &out.join(&f.source_path))?;
            }
        }
    }
    std::fs::write(
        out.join(MARKER),
        serde_json::to_vec_pretty(&serde_json::json!({
            "sample": true,
            "label": s.label(),
            "header": s.header,
        }))?,
    )?;
    Ok(())
}

/// Where an imported tool's outputs came from: read from the `provenance.json`
/// of each artifact that supplied them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    pub tool_version: String,
    /// evaluate runs of the artifacts, sorted
    pub evaluate_runs: BTreeSet<String>,
    pub freshbench_commits: BTreeSet<String>,
    /// date (UTC) of the newest provenance file: a file date, which is the
    /// download time when the artifact was fetched with `gh run download`
    pub provenance_date: String,
    pub units: BTreeSet<(String, String)>,
}

impl Imported {
    pub fn describe(&self, tool: &str) -> String {
        format!(
            "{tool} {} (evaluate run {}, freshbench {}, artifact files dated {})",
            self.tool_version,
            self.evaluate_runs
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join("+"),
            self.freshbench_commits
                .iter()
                .map(|c| c.chars().take(9).collect::<String>())
                .collect::<Vec<_>>()
                .join("+"),
            self.provenance_date
        )
    }
}

/// UTC calendar date of a Unix time.
fn civil_date(secs: u64) -> String {
    let z = (secs / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The artifact root of a `records.jsonl.gz` under `results/`: the directory
/// that holds `results/` and its `provenance.json`.
fn artifact_root(records: &Path) -> Option<PathBuf> {
    records.ancestors().nth(5).map(Path::to_path_buf)
}

/// Copy other tools' outputs from downloaded `eval-*` artifacts into the
/// sample root for the units of the sample, and record where each tool's
/// outputs came from. Two versions of one tool are refused: a table must not
/// mix them. An artifact without a provenance file is refused too.
pub fn import_outputs(
    artifacts: &[PathBuf],
    s: &Sample,
    root: &Path,
    skip_tool: &str,
) -> Result<BTreeMap<String, Imported>> {
    let wanted = s.units();
    let mut got: BTreeMap<String, Imported> = BTreeMap::new();
    for a in artifacts {
        let mut files = Vec::new();
        crate::rows::walk_sorted(a, &mut |p| {
            if p.file_name().is_some_and(|n| n == "records.jsonl.gz") {
                files.push(p.to_path_buf());
            }
        })?;
        for f in files {
            let c: Vec<_> = f
                .components()
                .rev()
                .skip(1)
                .take(4)
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            // project, build, tool, "results"
            if c.len() < 4 || c[3] != "results" {
                continue;
            }
            let (project, build, tool) = (c[0].clone(), c[1].clone(), c[2].clone());
            if tool == skip_tool || !wanted.contains(&(build.clone(), project.clone())) {
                continue;
            }
            let prov_path = artifact_root(&f)
                .map(|r| r.join("provenance.json"))
                .filter(|p| p.is_file())
                .with_context(|| format!("{}: no provenance.json beside results/", f.display()))?;
            let prov: serde_json::Value = serde_json::from_slice(&std::fs::read(&prov_path)?)
                .with_context(|| prov_path.display().to_string())?;
            let field = |k: &str| {
                prov.get(k)
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .with_context(|| format!("{}: no {k}", prov_path.display()))
            };
            anyhow::ensure!(
                field("tool")? == tool,
                "{}: provenance names another tool than {tool}",
                prov_path.display()
            );
            let version = field("tool_version")?;
            let run = field("evaluate_run")?;
            let commit = field("freshbench_commit")?;
            let date = std::fs::metadata(&prov_path)?
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| civil_date(d.as_secs()))
                .unwrap_or_default();
            let e = got.entry(tool.clone()).or_insert_with(|| Imported {
                tool_version: version.clone(),
                evaluate_runs: BTreeSet::new(),
                freshbench_commits: BTreeSet::new(),
                provenance_date: String::new(),
                units: BTreeSet::new(),
            });
            anyhow::ensure!(
                e.tool_version == version,
                "the artifacts hold two versions of {tool} ({} and {version}); \
                 download the artifacts of one sweep only",
                e.tool_version
            );
            e.evaluate_runs.insert(run);
            e.freshbench_commits.insert(commit);
            if date > e.provenance_date {
                e.provenance_date = date;
            }
            let dst = root
                .join("results")
                .join(&tool)
                .join(&build)
                .join(&project)
                .join("records.jsonl.gz");
            if dst.exists() && std::fs::read(&dst)? != std::fs::read(&f)? {
                // a tool run in shards of binaries (ci/tools.json) has one
                // artifact per shard for the same build and project: their
                // records are disjoint and are joined; two different records
                // of one function are still refused
                merge_records(&dst, &f).with_context(|| {
                    format!("two artifacts hold different {tool} outputs for {build}/{project}")
                })?;
            } else {
                put(&f, &dst)?;
            }
            e.units.insert((build, project));
        }
    }
    Ok(got)
}

/// Join the records of `src` into `dst` (both `records.jsonl.gz`): the union,
/// in order of first appearance. A function present in both with different
/// contents is an error.
fn merge_records(dst: &Path, src: &Path) -> Result<()> {
    use std::io::{BufRead, Write};
    let read = |p: &Path| -> Result<Vec<String>> {
        std::io::BufReader::new(flate2::read::GzDecoder::new(std::fs::File::open(p)?))
            .lines()
            .map(|l| Ok(l?))
            .filter(|l: &Result<String>| l.as_ref().map_or(true, |s| !s.trim().is_empty()))
            .collect()
    };
    let key = |line: &str| -> Result<String> {
        let v: serde_json::Value = serde_json::from_str(line)?;
        let f = |k: &str| v.get(k).map(|x| x.to_string()).unwrap_or_default();
        Ok(format!(
            "{}\0{}\0{}",
            f("binary"),
            f("function"),
            f("address")
        ))
    };
    let mut lines = read(dst)?;
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for l in &lines {
        seen.insert(key(l)?, l.clone());
    }
    for l in read(src)? {
        match seen.get(&key(&l)?) {
            Some(old) if *old != l => bail!("the same function has two different records"),
            Some(_) => {}
            None => {
                seen.insert(key(&l)?, l.clone());
                lines.push(l);
            }
        }
    }
    let mut w =
        flate2::write::GzEncoder::new(std::fs::File::create(dst)?, flate2::Compression::default());
    for l in &lines {
        writeln!(w, "{l}")?;
    }
    w.finish()?;
    Ok(())
}

/// Rescore every tool under `root/results` with the normal scorer; one rows
/// file per tool in `rows_dir`.
pub fn rescore_all(root: &Path, rows_dir: &Path) -> Result<Vec<String>> {
    use std::io::Write;
    std::fs::create_dir_all(rows_dir)?;
    let mut tools = Vec::new();
    for e in std::fs::read_dir(root.join("results"))? {
        let e = e?;
        if e.file_type()?.is_dir() {
            tools.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    tools.sort();
    let cache = crate::dataset::ScoreCache::default();
    for t in &tools {
        let rows = crate::dataset::rescore(root, t, None, crate::ged::DEFAULT_BUDGET, &cache, &[])?;
        let mut w =
            std::io::BufWriter::new(std::fs::File::create(rows_dir.join(format!("{t}.jsonl")))?);
        for r in &rows {
            serde_json::to_writer(&mut w, r)?;
            w.write_all(b"\n")?;
        }
        w.flush()?;
    }
    Ok(tools)
}

/// Keep only the rows of units every tool has an output for. Returns the
/// number of rows left out.
pub fn restrict_to_common_units(
    table: &mut Table,
    covered: &BTreeMap<String, BTreeSet<(String, String)>>,
) -> usize {
    let before = table.len();
    table.retain(|k, per| {
        let u = (k.build(), k.project.clone());
        per.keys()
            .all(|t| covered.get(t).is_none_or(|c| c.contains(&u)))
    });
    before - table.len()
}

/// Baseline of one tool's sample rows, for `check`.
#[derive(Debug, Serialize, Deserialize)]
pub struct Baseline {
    pub sample_rule: String,
    pub tool: String,
    pub scorer: String,
    pub rows: usize,
    pub scored: usize,
    pub perfect: usize,
    pub total_distance: f64,
    /// row key -> GED value of a scored row
    pub ged: BTreeMap<String, f64>,
}

fn key_string(k: &RowKey) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}",
        k.project, k.arch, k.compiler, k.config, k.binary, k.function
    )
}

pub fn baseline_of(rows: &[Row], tool: &str) -> Result<Baseline> {
    anyhow::ensure!(!rows.is_empty(), "no rows");
    let scorers: BTreeSet<_> = rows.iter().map(|r| r.scorer.clone()).collect();
    anyhow::ensure!(scorers.len() == 1, "rows from several scorers");
    let rule = Rule::of_languages(rows.iter().map(|r| r.language), "the rows")?;
    let mut ged = BTreeMap::new();
    for r in rows {
        if let (Outcome::Scored, Some(g)) = (r.outcome, &r.ged) {
            ged.insert(key_string(&r.key), g.value);
        }
    }
    Ok(Baseline {
        sample_rule: rule.name.into(),
        tool: tool.into(),
        scorer: scorers.into_iter().next().unwrap_or_default(),
        rows: rows.len(),
        scored: ged.len(),
        perfect: ged.values().filter(|v| **v == 0.0).count(),
        total_distance: ged.values().sum(),
        ged,
    })
}

/// Compare a run with a baseline. Ok(report) when no worse; Err(report) when
/// the perfect count or the number of scored rows dropped. The total distance
/// over the rows both scored is always shown next to the perfect count.
pub fn check(base: &Baseline, now: &Baseline) -> std::result::Result<String, String> {
    let mut out = String::new();
    if base.sample_rule != now.sample_rule {
        return Err(format!(
            "sample rule changed ({} -> {}): a baseline is only compared with rows of its own sample\n",
            base.sample_rule, now.sample_rule
        ));
    }
    if base.scorer != now.scorer {
        return Err(format!(
            "scorer changed ({} -> {}): rebuild the baseline with `sample baseline`\n",
            base.scorer, now.scorer
        ));
    }
    if base.rows != now.rows {
        return Err(format!(
            "sample has {} rows, baseline {}\n",
            now.rows, base.rows
        ));
    }
    let both: Vec<_> = now
        .ged
        .iter()
        .filter_map(|(k, v)| base.ged.get(k).map(|b| (*b, *v)))
        .collect();
    let (db, dn): (f64, f64) = both.iter().fold((0.0, 0.0), |a, (b, n)| (a.0 + b, a.1 + n));
    let lost = now
        .ged
        .iter()
        .filter(|(k, v)| **v != 0.0 && base.ged.get(*k) == Some(&0.0))
        .count();
    let gained = now
        .ged
        .iter()
        .filter(|(k, v)| **v == 0.0 && base.ged.get(*k).is_some_and(|b| *b != 0.0))
        .count();
    out.push_str(&format!(
        "perfect {} -> {} ({lost} lost, {gained} gained)\nscored {} -> {}\ntotal distance on the {} rows both scored {db} -> {dn}\n",
        base.perfect, now.perfect, base.scored, now.scored, both.len()
    ));
    if now.perfect < base.perfect || now.scored < base.scored {
        Err(out)
    } else {
        Ok(out)
    }
}

/// What the report says of itself.
/// The corpus and language are the sample rule's, never assumed to be M1's.
pub fn meta(s: &Sample, tool_note: &str, extra: Vec<String>) -> Result<crate::report::Meta> {
    let rule = Rule::named(&s.header.rule)?;
    let mut notes = vec![
        format!("{}. Rows are a pinned subset chosen without any tool's score ({}); a ranking here is the sample's, never M1's.", s.label(), s.header.rule),
        format!(
            "{} binaries in {} builds from {} projects; band quotas {:?}.",
            s.header.binaries,
            s.header.builds,
            s.header.projects,
            // a tier keeps fewer rows per band than its parent: say its own
            s.header.tier.as_ref().map_or(&s.header.quota, |t| &t.quota)
        ),
        tool_note.to_string(),
    ];
    notes.extend(extra);
    Ok(crate::report::Meta {
        title: format!("FreshBench {} {}", rule.corpus, s.label()),
        corpus: format!(
            "{} sample set (dataset {})",
            rule.corpus, s.header.corpus_revision
        ),
        pins: BTreeMap::new(),
        notes,
        language: rule.language,
    })
}

// ---------------------------------------------------------------------------
// The sample section of the site (`/sample/`).
//
// Everything below is a one-way route: sample results are read from a sample
// work directory and written to a directory of their own. Nothing here is
// reachable from the official `report` path, and that path refuses sample data
// (`refuse_sample_input`), so a sample row cannot be rendered in, ranked in or
// counted by the leaderboard.
// ---------------------------------------------------------------------------

/// The README text the section links to for what the sample is biased towards.
pub const BIAS_URL: &str =
    "https://github.com/fission-systems/freshbench/blob/main/README.md#sample-biases";
pub const README_URL: &str =
    "https://github.com/fission-systems/freshbench/blob/main/README.md#sample-set";

/// Refuse an input directory of the official report that is, holds or sits in
/// a sample run: a `SAMPLE.json` marker in it, its parent or grandparent, or
/// anywhere below it, or a `provenance.json` that says `"sample": true`.
/// `ci/leaderboard_gate.py::refuse_sample` is the same rule for the
/// publication gate; the official `report` command applies it too, so the
/// table cannot be built from sample rows even without the gate.
pub fn refuse_sample_input(dir: &Path) -> Result<()> {
    let abs = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let mut found: Option<PathBuf> = None;
    for d in abs.ancestors().take(3) {
        let m = d.join(MARKER);
        if m.is_file() {
            found = Some(m);
            break;
        }
    }
    if found.is_none() && abs.is_dir() {
        crate::rows::walk_sorted(&abs, &mut |p| {
            if found.is_some() {
                return;
            }
            match p.file_name().and_then(|n| n.to_str()) {
                Some(MARKER) => found = Some(p.to_path_buf()),
                Some("provenance.json") => {
                    let says_sample = std::fs::read(p)
                        .ok()
                        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                        .and_then(|v| v.get("sample").and_then(|s| s.as_bool()))
                        .unwrap_or(false);
                    if says_sample {
                        found = Some(p.to_path_buf());
                    }
                }
                _ => {}
            }
        })?;
    }
    match found {
        Some(f) => bail!(
            "sample-set results are never part of the official report: {}",
            f.display()
        ),
        None => Ok(()),
    }
}

/// The rows of a sample work directory restricted to the units every tool has
/// an output for, and how many rows that left out.
///
/// `policy` decides which of the tools present may be shown (the
/// leaderboard's publication policy: registered, maintained, not LLM-based)
/// and returns one note per tool left out. Tools it drops take no part in the
/// restriction. `None` shows every tool.
pub fn load_common(
    work: &Path,
    s: &Sample,
    policy: Option<PolicyFn>,
) -> Result<(Table, usize, Vec<String>)> {
    let root = work.join("root");
    let mut table = crate::rows::load_table(&work.join("rows"))?;
    let mut notes = Vec::new();
    if let Some(policy) = policy {
        let present: BTreeSet<String> = table.values().flat_map(|m| m.keys().cloned()).collect();
        let (keep, n) = policy(&present)?;
        notes = n;
        for m in table.values_mut() {
            m.retain(|t, _| keep.contains(t));
        }
        table.retain(|_, m| !m.is_empty());
    }
    let mut covered: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
    for t in table
        .values()
        .flat_map(|m| m.keys())
        .collect::<BTreeSet<_>>()
    {
        for (build, project) in s.units() {
            if root
                .join("results")
                .join(t)
                .join(&build)
                .join(&project)
                .join("records.jsonl.gz")
                .is_file()
            {
                covered
                    .entry(t.clone())
                    .or_default()
                    .insert((build, project));
            }
        }
    }
    let left_out = restrict_to_common_units(&mut table, &covered);
    anyhow::ensure!(
        !table.is_empty(),
        "no sample row has an output from every tool"
    );
    Ok((table, left_out, notes))
}

/// Everything `freshbench sample site` shows, read from a sample run's work
/// directory: the decompile rows of the units every tool has an output for
/// ([`load_common`]), and the other tracks ([`SiteExtras`]).
pub struct SiteInputs {
    pub table: Table,
    /// rows left out because some tool had no output for their unit
    pub left_out: usize,
    /// why tools were left out by the publication rule
    pub notes: Vec<String>,
    pub extras: SiteExtras,
}

/// [`SiteInputs`] of `work`: boundary rows under `bound/<tool>/boundaries/`,
/// timing lines under `root/results/` and `bound/`, the memory-cap kills
/// (`oom-kills.txt`) and, from them, R5; each extra is `None` when the run
/// has none of its inputs. `publish` (the leaderboard's publication rule)
/// decides once, over the tools of every track, which tools the page shows:
/// a tool it leaves out is in none of the tables, boundaries, cost and R5
/// included. R5 reads every decompile row of the run, not only the common
/// units, so a run's outcome never depends on another tool's output.
pub fn site_inputs(
    work: &Path,
    s: &Sample,
    publish: Option<PolicyFn>,
    registry: &BTreeMap<String, crate::policy::ToolInfo>,
) -> Result<SiteInputs> {
    let bound = work.join("bound");
    let mut brows = if bound.is_dir() {
        crate::boundaries::load(&[&bound])?
    } else {
        Vec::new()
    };
    let dirs: Vec<PathBuf> = [work.join("root").join("results"), bound]
        .into_iter()
        .filter(|d| d.is_dir())
        .collect();
    let mut trows = crate::speed::load(&dirs)?;
    let mut full = crate::rows::load_table(&work.join("rows"))?;
    let present: BTreeSet<String> = full
        .values()
        .flat_map(|m| m.keys().cloned())
        .chain(brows.iter().map(|r| r.tool.clone()))
        .chain(trows.iter().map(|r| r.tool.clone()))
        .collect();
    let (keep, notes) = match publish {
        Some(p) => p(&present)?,
        None => (present, Vec::new()),
    };
    for m in full.values_mut() {
        m.retain(|t, _| keep.contains(t));
    }
    full.retain(|_, m| !m.is_empty());
    brows.retain(|r| keep.contains(&r.tool));
    trows.retain(|r| keep.contains(&r.tool));
    let shown = |p: &BTreeSet<String>| -> Result<(BTreeSet<String>, Vec<String>)> {
        Ok((p.intersection(&keep).cloned().collect(), Vec::new()))
    };
    let (table, left_out, _) = load_common(work, s, Some(&shown))?;

    let r5 = if trows.is_empty() && brows.is_empty() {
        None
    } else {
        let outcomes = crate::r5::outcomes(&full);
        let killed = crate::r5::killed_runs(&dirs)?;
        let tools: BTreeSet<String> = full
            .values()
            .flat_map(|m| m.keys().cloned())
            .chain(brows.iter().map(|r| r.tool.clone()))
            .chain(trows.iter().map(|r| r.tool.clone()))
            .collect();
        let (r5, entries) = crate::r5::summarize(&crate::r5::Inputs {
            timings: &trows,
            outcomes: &outcomes,
            boundaries: &brows,
            killed: &killed,
            registry,
            tools: &tools,
            language: crate::language::Language::C,
        });
        Some(match crate::r5::refusal(&entries) {
            Some(why) => Err(why),
            None => Ok(r5),
        })
    };
    // the boundary table's tools, as the leaderboard's (an engine another
    // entry already counts is left out of the table; its runs stay in R5)
    let (in_table, _) =
        crate::policy::boundary_tools(&brows.iter().map(|r| r.tool.clone()).collect(), registry);
    brows.retain(|r| in_table.contains(&r.tool));
    let extras = SiteExtras {
        boundaries: (!brows.is_empty()).then(|| crate::boundaries::summarize(&brows)),
        speed: (!trows.is_empty()).then(|| crate::speed::summarize(&trows)),
        r5,
    };
    Ok(SiteInputs {
        table,
        left_out,
        notes,
        extras,
    })
}

/// See [`load_common`]: (tools present) -> (tools to show, notes on the others).
pub type PolicyFn<'a> = &'a dyn Fn(&BTreeSet<String>) -> Result<(BTreeSet<String>, Vec<String>)>;

/// A tool the workflow ran on the sample itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rerun {
    /// the version provenance records for the tool (Fission: its commit)
    pub version: String,
}

/// What the page says about this run of the sample, from the workflow that
/// made it (`freshbench sample site --info`). Dates are given, never read
/// from the clock, so the page is a function of its inputs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SiteInfo {
    /// the workflow run that produced the section
    pub run_id: String,
    /// UTC date of that run
    pub run_date: String,
    /// the freshbench commit that built and scored it
    pub freshbench_commit: String,
    /// the sweep whose artifacts the other tools' outputs came from
    #[serde(default)]
    pub sweep: Option<String>,
    /// tools run on the sample, by name
    #[serde(default)]
    pub rerun: BTreeMap<String, Rerun>,
    /// UTC creation date of each evaluate run that supplied an imported
    /// output (the date of the output), by run id
    #[serde(default)]
    pub evaluate_run_dates: BTreeMap<String, String>,
    /// how the other tools' outputs were (not) obtained
    #[serde(default)]
    pub others: OthersStatus,
    /// registered, non-LLM decompilers the run did not start, each with why:
    /// [`NOT_RUN_SAMPLE_FALSE`] or [`NOT_RUN_NOT_NAMED`] (`ci/sample_tools.py info`)
    #[serde(default)]
    pub not_run: BTreeMap<String, String>,
}

/// What the sample run measured besides the decompile rows: the function
/// boundaries of every tool that lists functions, what each run cost
/// (`timing.jsonl` and the boundary rows' usage), and R5 (robustness and
/// cost per run) with the capability matrix. `None` when not measured.
#[derive(Clone, Debug, Default)]
pub struct SiteExtras {
    pub boundaries: Option<crate::boundaries::Summary>,
    pub speed: Option<crate::speed::Summary>,
    /// R5, or why its table is not shown (`r5::refusal`)
    pub r5: Option<std::result::Result<crate::r5::Summary, String>>,
}

/// The registry leaves the tool out of the sample's default list (`"sample": false`).
pub const NOT_RUN_SAMPLE_FALSE: &str = "sample_false";
/// The run named a list of tools without it.
pub const NOT_RUN_NOT_NAMED: &str = "not_named";

/// What `ci/sample_sweep.py` found for the other tools' outputs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OthersStatus {
    /// "complete" (every run of the sweep succeeded), "partial" (an explicit
    /// sweep with failed runs: only its successful runs were used) or "none"
    /// (nothing usable, or the download failed); empty when not stated
    #[serde(default)]
    pub status: String,
    /// why there are none, or what was skipped
    #[serde(default)]
    pub reason: String,
    /// arch/track runs of a partial sweep that did not succeed
    #[serde(default)]
    pub missing: Vec<String>,
    /// newer sweeps passed over because not every run succeeded
    #[serde(default)]
    pub skipped: Vec<String>,
}

/// The default sample tool set a published section must cover, and why
/// registered tools are outside it. Derived from the tool registry exactly as
/// `ci/sample_publish.py::tool_policy` does; the publication gate checks the
/// record against the registry before the section reaches the site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSet {
    pub complete: bool,
    pub required: Vec<String>,
    pub evaluated: Vec<String>,
    pub missing: Vec<String>,
    pub excluded: BTreeMap<String, String>,
}

/// The tool set record: actual tools, required tools and exclusion reasons.
pub fn tool_set(
    evaluated: &BTreeSet<String>,
    registry: &BTreeMap<String, crate::policy::ToolInfo>,
) -> ToolSet {
    let (mut required, mut excluded) = (Vec::new(), BTreeMap::new());
    for (tool, info) in registry {
        let mut why = Vec::new();
        if info.llm {
            why.push("LLM-based, not in the sample");
        }
        if !info.decompile {
            why.push("has no decompilation rows (decompile: false)");
        }
        if !info.sample {
            why.push("excluded from the sample (sample: false)");
        }
        if why.is_empty() {
            required.push(tool.clone());
        } else {
            excluded.insert(tool.clone(), why.join("; "));
        }
    }
    required.sort();
    let required_set: BTreeSet<&String> = required.iter().collect();
    let missing: Vec<String> = required
        .iter()
        .filter(|t| !evaluated.contains(*t))
        .cloned()
        .collect();
    let extra = evaluated.iter().any(|t| !required_set.contains(t));
    ToolSet {
        complete: missing.is_empty() && !extra,
        required,
        evaluated: evaluated.iter().cloned().collect(),
        missing,
        excluded,
    }
}

/// A version string for a table cell: no digest hashes, long pinned commits
/// shortened to nine characters, the leading tool name and a `tool_` version
/// prefix removed (the tool name is the cell's heading).
fn short_version(tool: &str, version: &str) -> String {
    let mut tokens: Vec<String> = version
        .split_whitespace()
        .filter(|tok| {
            let lower = tok.to_ascii_lowercase();
            !(lower.starts_with("sha256:")
                || lower.starts_with("sha512:")
                || lower.starts_with("sha1:"))
                && *tok != "lock"
        })
        .map(|tok| {
            if tok.len() >= 12 && tok.chars().all(|c| c.is_ascii_hexdigit()) {
                tok.chars().take(9).collect()
            } else {
                tok.to_string()
            }
        })
        .collect();
    if tokens.first().is_some_and(|t| t == tool) {
        tokens.remove(0);
    }
    let prefix = format!("{tool}_");
    if let Some(first) = tokens.first_mut() {
        if let Some(rest) = first.strip_prefix(&prefix) {
            *first = rest.replace('_', " ");
        }
    }
    let out = tokens.join(" ");
    if out.is_empty() {
        version.to_owned()
    } else {
        out
    }
}

/// "Sample set (m1-sample-v1: 910 rows, 786 distinct functions, 48 builds) — ranked on the sample, not M1's ranking"
pub fn banner(s: &Sample) -> String {
    banner_in(s, Lang::En)
}

/// [`banner`] in language `l` (the page's heading; the JSON files keep the
/// English one).
pub fn banner_in(s: &Sample, l: Lang) -> String {
    tx::BANNER.fill(
        l,
        &[
            &s.header.rule,
            &s.header.rows.to_string(),
            &s.header.distinct_functions.to_string(),
            &s.header.builds.to_string(),
        ],
    )
}

/// Where the sample section is published, relative to the site root: its
/// translations are `ko/sample/` and `zh/sample/` (`crate::i18n`).
/// `ci/fetch_sample_section.py` puts them there.
pub const SECTION_DIR: &str = "sample";

fn interval_pct(i: Option<crate::intervals::Interval>) -> String {
    match i {
        Some(i) => format!(
            "{:.1}% <span class=mute>[{:.1}\u{2013}{:.1}]</span>",
            100.0 * i.est,
            100.0 * i.lo,
            100.0 * i.hi
        ),
        None => "-".into(),
    }
}

fn interval_num(i: Option<crate::intervals::Interval>) -> String {
    match i {
        Some(i) => format!(
            "{:.1} <span class=mute>[{:.1}\u{2013}{:.1}]</span>",
            i.est, i.lo, i.hi
        ),
        None => "-".into(),
    }
}

/// Where a tool's rows on the page came from.
enum Origin<'a> {
    Rerun(&'a Rerun),
    Rescored(&'a Imported),
}

/// The boundaries section, ranked as on the leaderboard, then cost and R5,
/// alphabetical (cost is not ranked, there either); a section the run did not
/// measure says so.
fn tracks_sections(x: &SiteExtras, l: Lang) -> String {
    use crate::report::{esc, num};
    use std::fmt::Write as _;
    let mut b = String::new();
    let not_measured = |b: &mut String, id: &str, h: &str| {
        let _ = write!(
            b,
            "<h2 id={id}>{h}</h2><p class=mute>{}</p>",
            tx::NOT_MEASURED.get(l)
        );
    };
    // boundaries: the leaderboard's section, rank column included
    if x.boundaries.is_some() {
        let ex = crate::report::Extras {
            boundaries: x.boundaries.clone(),
            ..Default::default()
        };
        b += &crate::report::boundaries_section(&ex, l);
    } else {
        not_measured(
            &mut b,
            "boundaries",
            crate::i18n::report::BOUNDARIES_H.get(l),
        );
    }
    let _ = write!(b, "<p class=mute>{}</p>", tx::BOUND_SCOPE.get(l));
    // cost, per track, from the runs' own measurements
    match &x.speed {
        Some(sp) => {
            let _ = write!(
                b,
                "<h2 id=cost>{}</h2><p class=mute>{}</p>",
                tx::COST_H.get(l),
                tx::COST_P.get(l)
            );
            for (track, tools) in &sp.overall {
                let _ = write!(b, "<h3>{}</h3><table><tr>", esc(track));
                for h in [
                    tx::TH_TOOL,
                    tx::TH_BINARIES,
                    tx::TH_FUNCTIONS,
                    tx::TH_CPU_MS_FN,
                    tx::TH_MEDIAN_CPU_BIN,
                    tx::TH_MAX_CPU_BIN,
                    tx::TH_MEDIAN_RSS,
                    tx::TH_MAX_RSS,
                    tx::TH_FAILED_CALLS,
                ] {
                    let _ = write!(b, "<th>{}</th>", h.get(l));
                }
                b += "</tr>";
                // BTreeMap: alphabetical
                for (t, v) in tools {
                    let _ = write!(
                        b,
                        "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td><td>{:.0}</td><td>{:.0}</td><td>{}</td></tr>",
                        esc(t),
                        num(v.binaries),
                        num(v.functions),
                        v.cpu_ms_per_function,
                        v.median_cpu_s_per_binary,
                        v.max_cpu_s_per_binary,
                        v.median_rss_mb,
                        v.max_rss_mb,
                        num(v.failed_calls)
                    );
                }
                b += "</table>";
            }
        }
        None => not_measured(&mut b, "cost", tx::COST_H.get(l)),
    }
    // R5: failures and cost per run, and what each tool declares
    match &x.r5 {
        Some(Ok(r5)) => {
            let _ = write!(
                b,
                "<h2 id=r5>{}</h2><p class=mute>{}</p>",
                tx::R5_H.get(l),
                tx::R5_P.fill(l, &[&esc(&r5.track_scorer_id)])
            );
            for mode in crate::r5::Mode::ALL {
                let rows: Vec<(&String, &crate::r5::ModeSummary)> = r5
                    .tools
                    .iter()
                    .filter_map(|(t, s)| s.modes.get(&mode).map(|m| (t, m)))
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                let _ = write!(b, "<h3>{}</h3><table><tr>", esc(mode.as_str()));
                for h in [
                    tx::TH_TOOL,
                    tx::TH_RUNS,
                    tx::TH_FAILED_RUNS,
                    tx::TH_MEDIAN_CPU_BIN,
                    tx::TH_MAX_RSS,
                ] {
                    let _ = write!(b, "<th>{}</th>", h.get(l));
                }
                b += "</tr>";
                for (t, m) in rows {
                    let rate = match m.failure.rate {
                        Some(r) => format!(
                            "{:.1}% ({} of {})",
                            100.0 * r,
                            num(m.failure.failed),
                            num(m.failure.measured)
                        ),
                        None => "-".into(),
                    };
                    let opt = |v: Option<f64>, d: usize| {
                        v.map_or_else(|| "-".into(), |v| format!("{v:.d$}"))
                    };
                    let _ = write!(
                        b,
                        "<tr><td>{}</td><td>{}</td><td>{rate}</td><td>{}</td><td>{}</td></tr>",
                        esc(t),
                        num(m.runs),
                        opt(m.cost.median_cpu_s, 1),
                        opt(m.cost.max_rss_mb, 0),
                    );
                }
                b += "</table>";
            }
            // the capability matrix: what each tool's registry entry declares
            let _ = write!(
                b,
                "<h3>{}</h3><p class=mute>{}</p><table><tr><th>{}</th>",
                tx::CAPABILITY_H.get(l),
                tx::CAPABILITY_P.get(l),
                tx::TH_TOOL.get(l)
            );
            for t in crate::export::Track::ALL {
                let _ = write!(b, "<th>{}</th>", esc(t.as_str()));
            }
            b += "</tr>";
            for (t, row) in &r5.capability {
                let _ = write!(b, "<tr><td>{}</td>", esc(t));
                for tr in crate::export::Track::ALL {
                    let cell = match row.tracks.get(&tr) {
                        Some(crate::r5::Cell::Declared) => "declared",
                        _ => "-",
                    };
                    let _ = write!(b, "<td>{cell}</td>");
                }
                b += "</tr>";
            }
            b += "</table>";
        }
        Some(Err(why)) => {
            let _ = write!(
                b,
                "<h2 id=r5>{}</h2><p class=mute>{}</p>",
                tx::R5_H.get(l),
                tx::R5_REFUSED.fill(l, &[&esc(why)])
            );
        }
        None => not_measured(&mut b, "r5", tx::R5_H.get(l)),
    }
    b
}

/// The files of the sample section: `index.html`, `results.json` and the
/// `SAMPLE.json` marker. `table` is what [`load_common`] returns. The tool set
/// record is checked against the registry embedded in this build.
pub fn site(
    table: &Table,
    left_out: usize,
    policy_notes: &[String],
    s: &Sample,
    others: &BTreeMap<String, Imported>,
    info: &SiteInfo,
    extras: &SiteExtras,
) -> Result<BTreeMap<String, Vec<u8>>> {
    site_with_registry(
        table,
        left_out,
        policy_notes,
        s,
        others,
        info,
        extras,
        &crate::policy::embedded_registry(),
    )
}

/// [`site`] with an explicit tool registry (the workflow's `--tools` file).
#[allow(clippy::too_many_arguments)]
pub fn site_with_registry(
    table: &Table,
    left_out: usize,
    policy_notes: &[String],
    s: &Sample,
    others: &BTreeMap<String, Imported>,
    info: &SiteInfo,
    extras: &SiteExtras,
    registry: &BTreeMap<String, crate::policy::ToolInfo>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    use crate::report::{esc, num};
    use std::fmt::Write as _;

    // the section's text (i18n `SAMPLE_*`) describes M1's sample and compares it with M1;
    // another corpus's sample would be published under M1's words
    let rule = Rule::named(&s.header.rule)?;
    anyhow::ensure!(
        rule == M1,
        "the sample section is written for M1's sample only; {} has no section text yet",
        rule.name
    );
    let scorers: BTreeSet<&str> = table
        .values()
        .flat_map(|m| m.values())
        .map(|r| r.scorer.as_str())
        .collect();
    anyhow::ensure!(
        scorers.len() == 1,
        "the sample rows come from {} scorers",
        scorers.len()
    );
    let scorer = scorers.iter().next().copied().unwrap_or_default();
    let sum = crate::report::summarize(table, 2000);
    let mut tools = sum.tools.clone();
    tools.sort();
    let mut origins: BTreeMap<&str, Origin> = BTreeMap::new();
    for t in &tools {
        let origin = match (others.get(t), info.rerun.get(t)) {
            (Some(_), Some(_)) => bail!("{t} is both run on the sample and imported"),
            (Some(i), None) => Origin::Rescored(i),
            (None, Some(r)) => Origin::Rerun(r),
            (None, None) => bail!(
                "{t} has rows but neither an imported provenance (others.json) nor a re-run entry in the site info"
            ),
        };
        origins.insert(t.as_str(), origin);
    }
    for (t, why) in &info.not_run {
        anyhow::ensure!(
            !tools.contains(t),
            "{t} is said not to have run on the sample, but it has rows"
        );
        anyhow::ensure!(
            why == NOT_RUN_SAMPLE_FALSE || why == NOT_RUN_NOT_NAMED,
            "unknown reason why {t} did not run on the sample: {why}"
        );
    }
    match info.others.status.as_str() {
        "" | "complete" | "partial" | "none" => {}
        x => bail!("unknown status of the other tools' outputs: {x}"),
    }
    anyhow::ensure!(
        info.others.status != "none" || others.is_empty(),
        "the site info says no other tool's outputs were available, but some were imported"
    );
    anyhow::ensure!(
        !matches!(info.others.status.as_str(), "complete" | "partial") || !others.is_empty(),
        "the site info says outputs of a sweep were imported, but none were"
    );
    // the leaderboard's GED rank, over the tools run on the sample only: a
    // rescored tool's output answered other requests (not like for like)
    // and the same over the common rows, the page's second view
    use crate::report::RankBasis;
    let (ranks, ranks_common) = {
        let mut rerun_only = sum.clone();
        rerun_only
            .distance
            .retain(|t, _| matches!(origins.get(t.as_str()), Some(Origin::Rerun(_))));
        (
            crate::report::distance_ranks(&rerun_only),
            crate::report::distance_ranks_on(&rerun_only, RankBasis::Common),
        )
    };
    // the tools run on the sample by rank (a tool without one, which scored
    // nothing, last; ties by name), then the rescored ones, apart
    let mut reruns: Vec<&String> = tools
        .iter()
        .filter(|t| matches!(origins[t.as_str()], Origin::Rerun(_)))
        .collect();
    reruns.sort_by_key(|t| (ranks.get(*t).map_or(usize::MAX, |r| r.0), *t));
    let mut reruns_common = reruns.clone();
    reruns_common.sort_by_key(|t| (ranks_common.get(*t).map_or(usize::MAX, |r| r.0), *t));
    let rescored: Vec<&String> = tools
        .iter()
        .filter(|t| matches!(origins[t.as_str()], Origin::Rescored(_)))
        .collect();
    let label = banner(s);
    // the page in one language: the same cells in every language, only the
    // words around them differ (`crate::i18n`)
    let recompile_measured = sum.overall.values().any(|o| o.recompile_rows > 0);
    let page = |l: Lang| -> String {
        let mut b = String::new();
        // the leaderboard's layout: heading, the stat cards, a status line,
        // then the callouts that say what the page is not
        let _ = writeln!(
            b,
            "<header><p class=eyebrow>{} / <span class=rule>{}</span></p><h1 id=sample-label>{} <span class=tag>{}</span></h1><p class=sub>{}</p></header>",
            tx::EYEBROW.get(l),
            esc(&s.header.rule),
            tx::TITLE.get(l),
            tx::TAG.get(l),
            tx::LEDE.fill(
                l,
                &[
                    &num(s.header.rows as u64),
                    &num(s.header.binaries as u64),
                    &num(s.header.projects as u64),
                ]
            ),
        );
        b += "<div class=stats>";
        for (label, v) in [
            (tx::STAT_ROWS, num(table.len() as u64)),
            (
                tx::STAT_DISTINCT,
                // the header's count holds for the whole sample only
                if left_out == 0 {
                    num(s.header.distinct_functions as u64)
                } else {
                    "partial".into()
                },
            ),
            (
                tx::STAT_BUILDS,
                num(table
                    .keys()
                    .map(|k| k.build())
                    .collect::<BTreeSet<_>>()
                    .len() as u64),
            ),
            (tx::STAT_COMMON, num(sum.common_rows)),
        ] {
            let _ = write!(
                b,
                "<div class=stat><span>{}</span><strong>{v}</strong></div>",
                label.get(l)
            );
        }
        b += "</div>\n";
        // the tables below at a glance: the ranked tools only, each chart best
        // first
        {
            use crate::i18n::glance as gx;
            let chips = [
                gx::CHIP_RUN.fill(l, &[&esc(&info.run_id), &esc(&info.run_date)]),
                gx::CHIP_COMMIT.fill(
                    l,
                    &[&esc(&info
                        .freshbench_commit
                        .chars()
                        .take(9)
                        .collect::<String>())],
                ),
                gx::CHIP_SCORER.fill(l, &[&esc(scorer)]),
                gx::CHIP_TOOLS.fill(l, &[&num(tools.len() as u64)]),
            ];
            let _ = writeln!(
                b,
                "<section class=glance-block aria-labelledby=glance-h><h2 id=glance-h>{}</h2><p class=mute>{}</p><ul class=chips>{}</ul>{}{}</section>",
                gx::H.get(l),
                gx::P_SAMPLE.get(l),
                chips
                    .iter()
                    .map(|c| format!("<li>{c}</li>"))
                    .collect::<String>(),
                crate::report::basis_toggle(sum.common_rows, l),
                crate::report::glance_panels(
                    &sum,
                    extras.boundaries.as_ref(),
                    extras.speed.as_ref(),
                    &reruns,
                    &crate::report::GlanceOptions {
                        links: crate::report::GlanceLinks {
                            perfect: "#rerun",
                            ged: "#rerun",
                            types: "#metrics",
                            recompile: "#metrics",
                            boundaries: "#boundaries",
                            cost: Some("#cost"),
                        },
                        language: rule.language,
                        tables: crate::report::GlanceTables::Sample,
                    },
                    l,
                ),
            );
            b += &crate::report::metric_facets_block(&sum, &reruns, l);
        }
        let _ = writeln!(
            b,
            "<p class=statusline><span class=dot aria-hidden=true></span>{}</p>\n\
             <div class=callouts><div class=note role=note>{}</div>",
            tx::STATUS.get(l),
            tx::INTRO.fill(l, &[README_URL, BIAS_URL]),
        );
        if left_out > 0 {
            let _ = writeln!(
                b,
                "<div class=\"note plain\"><p>{}</p></div>",
                tx::PARTIAL.fill(
                    l,
                    &[
                        &num(left_out as u64),
                        &num(s.rows.len() as u64),
                        &num(table.len() as u64)
                    ]
                )
            );
        }
        if info.others.status == "partial" {
            let _ = writeln!(
                b,
                "<div class=\"note plain\"><p>{}</p></div>",
                tx::PARTIAL_SWEEP.fill(
                    l,
                    &[
                        &esc(info.sweep.as_deref().unwrap_or("-")),
                        &if info.others.missing.is_empty() {
                            "-".to_string()
                        } else {
                            esc(&info.others.missing.join("; "))
                        }
                    ]
                )
            );
        }
        let reason = || {
            if info.others.reason.is_empty() {
                tx::NO_REASON.get(l).to_string()
            } else {
                esc(&info.others.reason)
            }
        };
        // the sweeps passed over, collapsed: a list of run ids is provenance,
        // not the page's message
        let skipped = if info.others.skipped.is_empty() {
            String::new()
        } else {
            format!(
                "<details><summary>{}</summary><ul>{}</ul></details>",
                tx::SKIPPED.fill(l, &[&num(info.others.skipped.len() as u64)]),
                info.others
                    .skipped
                    .iter()
                    .map(|x| format!("<li>{}</li>", esc(x)))
                    .collect::<String>()
            )
        };
        if info.others.status == "none" {
            let _ = writeln!(
                b,
                "<div class=\"note plain\"><p>{}</p>{skipped}</div>",
                tx::NO_OTHERS.fill(l, &[&reason()])
            );
        } else if !skipped.is_empty() {
            let _ = writeln!(b, "<div class=\"note plain\">{skipped}</div>");
        }
        b += "</div>\n";
        for n in policy_notes {
            let _ = writeln!(b, "<p class=mute>{}</p>", esc(n));
        }
        if !info.not_run.is_empty() {
            let named: Vec<String> = info
                .not_run
                .iter()
                .map(|(t, why)| {
                    let why = if why == NOT_RUN_SAMPLE_FALSE {
                        tx::NOT_RUN_SAMPLE_FALSE
                    } else {
                        tx::NOT_RUN_NOT_NAMED
                    };
                    format!("{} ({})", esc(t), why.get(l))
                })
                .collect();
            let _ = writeln!(
                b,
                "<p class=mute>{}</p>",
                tx::NOT_RUN.fill(l, &[&named.join("; ")])
            );
        }
        let _ = writeln!(
            b,
            "<nav class=section-nav aria-label=\"{}\"><a href=#glance-h>{}</a><a href=#rerun>{}</a><a href=#rescored>{}</a><a href=#metrics>{}</a><a href=#recovery>{}</a><a href=#breakdowns>{}</a><a href=#boundaries>{}</a><a href=#cost>{}</a><a href=#r5>{}</a><a href=#biases>{}</a><a href=#provenance>{}</a><a href=#notation>{}</a><a href=about.html>{}</a><a href=summary.html>{}</a></nav>",
            tx::PAGE_SECTIONS.get(l),
            crate::i18n::glance::H.get(l),
            tx::RERUN_H.get(l),
            tx::RESCORED_H.get(l),
            tx::METRICS_H.get(l),
            crate::i18n::report::RECOVERY_H.get(l),
            tx::BREAKDOWNS_H.get(l),
            crate::i18n::report::BOUNDARIES_H.get(l),
            tx::COST_H.get(l),
            tx::R5_H.get(l),
            tx::BIASES_H.get(l),
            crate::i18n::common::PROVENANCE.get(l),
            tx::NOTATION_H.get(l),
            crate::i18n::common::PAGE_ABOUT.get(l),
            crate::i18n::common::PAGE_SUMMARY.get(l),
        );

        // text columns (tool, origin) read left to right; numbers stay
        // right-aligned in the theme's monospace; only the tools run on the
        // sample have a rank column. A tool's concise version sits under its
        // name, and the shared run/commit is in the provenance and glance
        // blocks instead of repeated in every row.
        let table_head = |ranked: bool, origin: bool| -> String {
            let mut head = String::from("<table><thead><tr>");
            if ranked {
                let _ = write!(
                    head,
                    "<th scope=col>{}</th>",
                    crate::i18n::report::RANK.get(l)
                );
            }
            let _ = write!(head, "<th scope=col>{}</th>", tx::TH_TOOL.get(l));
            if origin {
                let _ = write!(head, "<th scope=col class=ex>{}</th>", tx::TH_FROM.get(l));
            }
            for h in [
                tx::TH_SCORED,
                tx::TH_PERFECT,
                tx::TH_MEAN,
                tx::TH_MEDIAN,
                tx::TH_COMMON,
            ] {
                let _ = write!(head, "<th scope=col>{}</th>", h.get(l));
            }
            head += "</tr></thead><tbody>";
            head
        };
        let tool_cell = |t: &str, version: &str| -> String {
            let short = short_version(t, version);
            format!(
                "<td class=tool-cell><span class=tool-ident>{}<span class=tool-label>\
                 <span class=tool-name translate=no>{}</span>\
                 <span class=tool-version translate=no>{}</span>\
                 </span></span></td>",
                crate::report::tool_badge(t),
                esc(t),
                esc(&short),
            )
        };
        let tool_cells = |t: &str| -> String {
            let o = sum.overall.get(t).cloned().unwrap_or_default();
            let d = sum.distance.get(t).cloned().unwrap_or_default();
            let iv = sum.clustered.function.tools.get(t);
            format!(
                "<td>{}/{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td>",
                num(o.scored),
                num(o.rows),
                interval_pct(iv.and_then(|i| i.micro_perfect)),
                if d.scored > 0 {
                    interval_num(iv.and_then(|i| i.micro_mean))
                } else {
                    "-".into()
                },
                if d.scored > 0 {
                    format!("{:.0}", d.median)
                } else {
                    "-".into()
                },
                if d.scored > 0 && sum.common_rows > 0 {
                    format!("{:.1}", d.common_mean)
                } else {
                    "-".into()
                },
            )
        };
        let run_date = |run: &str, fallback: &str| -> String {
            match info.evaluate_run_dates.get(run) {
                Some(d) => esc(d),
                None => format!(
                    "{} <span class=mute>(artifact file date)</span>",
                    esc(fallback)
                ),
            }
        };

        // tools run on the sample
        let _ = write!(
            b,
            "<h2 id=rerun>{}</h2><!--about--><p class=mute>{}</p><!--/about-->",
            tx::RERUN_H.get(l),
            tx::RERUN_P.get(l)
        );
        if reruns.is_empty() {
            let _ = write!(b, "<p class=mute>{}</p>", tx::NO_RERUN.get(l));
        } else {
            // one view of the table: the tools in `order`, ranked by `rk`
            let view = |order: &[&String], rk: &BTreeMap<String, (usize, bool)>| -> String {
                let mut b = table_head(true, false);
                for t in order {
                    let Origin::Rerun(r) = &origins[t.as_str()] else {
                        continue;
                    };
                    let _ = write!(
                        b,
                        "<tr><td>{}</td>{}{}</tr>",
                        crate::report::distance_rank_cell(rk.get(*t), l),
                        tool_cell(t, &r.version),
                        tool_cells(t)
                    );
                }
                b + "</tbody></table>"
            };
            let scored = view(&reruns, &ranks);
            if sum.common_rows > 0 {
                b += &crate::report::basis_toggle(sum.common_rows, l);
                b += &crate::report::basis_view(RankBasis::Scored, &scored);
                b += &crate::report::basis_view(
                    RankBasis::Common,
                    &view(&reruns_common, &ranks_common),
                );
            } else {
                b += &scored;
            }
        }

        // outputs of an earlier sweep, rescored
        let _ = write!(b, "<h2 id=rescored>{}</h2>", tx::RESCORED_H.get(l));
        if rescored.is_empty() {
            let _ = write!(
                b,
                "<div class=empty><p><b>{}</b></p>",
                tx::NO_IMPORTED.get(l)
            );
            if info.others.status == "none" {
                let _ = write!(b, "<p>{}</p>", tx::WHY.fill(l, &[&reason()]));
            }
            b += "</div>";
        } else {
            let _ = write!(
                b,
                "<div class=note role=note>{}</div>",
                tx::RESCORED_P.get(l)
            );
            b += &table_head(false, true);
            for t in &rescored {
                let Origin::Rescored(i) = &origins[t.as_str()] else {
                    continue;
                };
                let runs: Vec<String> = i
                    .evaluate_runs
                    .iter()
                    .map(|r| format!("{} ({})", esc(r), run_date(r, &i.provenance_date)))
                    .collect();
                let _ = write!(
                    b,
                    "<tr>{}<td class=ex>sweep evaluate run{} {}<br><span class=mute>outputs for {} of the {} sample binaries; freshbench {}</span></td>{}</tr>",
                    tool_cell(t, &i.tool_version),
                    if i.evaluate_runs.len() == 1 { "" } else { "s" },
                    runs.join(", "),
                    num(i.units.len() as u64),
                    num(s.units().len() as u64),
                    esc(
                        &i.freshbench_commits
                            .iter()
                            .map(|c| c.chars().take(9).collect::<String>())
                            .collect::<Vec<_>>()
                            .join("+")
                    ),
                    tool_cells(t)
                );
            }
            b += "</tbody></table>";
        }
        let _ = write!(
            b,
            "<p class=mute>{}</p>",
            tx::INTERVALS.fill(
                l,
                &[
                    &num(sum.clustered.function.clusters),
                    &num(table.len() as u64),
                    &esc(scorer)
                ]
            )
        );

        // every other metric the rows carry, by the leaderboard's own
        // renderers (one definition, one denominator) in its order; the
        // sample has no gap pages to link
        {
            use crate::i18n::report as tr;
            let _ = write!(
                b,
                "<h2 id=metrics>{}</h2><p class=mute>{}</p>",
                tx::METRICS_H.get(l),
                if recompile_measured {
                    tx::METRICS_P_RECOMPILE
                } else {
                    tx::METRICS_P
                }
                .fill(l, &[&num(sum.rows)])
            );
            b += &crate::report::aux_panels(
                &sum,
                &crate::report::Extras::default(),
                Language::C,
                &reruns,
                l,
            );
            b += &crate::report::aux_table(
                &sum,
                &crate::report::Extras::default(),
                Language::C,
                l,
                crate::report::AuxOptions { gap_links: false },
            );
            b += &crate::report::render_partial(&sum, l);
            b += &crate::report::render_recovery(&sum, l, "results.json");
            let _ = write!(b, "<h2 id=breakdowns>{}</h2>", tx::BREAKDOWNS_H.get(l));
            let band_order: Vec<&str> = crate::bands::labels()
                .chain([crate::bands::UNKNOWN])
                .collect();
            for (h, dim, order) in [
                (tr::SIZE_H, "band", band_order.as_slice()),
                (
                    tr::BY_ARCHITECTURE,
                    "arch",
                    &["x86_64", "i686", "aarch64", "armv7"][..],
                ),
                (tr::BY_COMPILER, "compiler", &["gcc", "clang"][..]),
                (
                    tr::BY_OPTIMIZATION,
                    "config",
                    &["O0", "O1", "O2", "O3", "Os"][..],
                ),
            ] {
                let _ = write!(b, "<h3>{}</h3>", h.get(l));
                b += &crate::report::dim_table(&sum, dim, order, l);
            }
        }

        // the other tracks the run measured: boundaries, cost, R5
        b += &tracks_sections(extras, l);

        // what the sample over-weights, from its own rows
        let _ = write!(
            b,
            "<h2 id=biases>{}</h2><div class=\"note plain\" role=note>{}</div>\
             <table><thead><tr><th scope=col>{}</th><th scope=col>{}</th><th scope=col>{}</th></tr></thead><tbody>",
            tx::BIASES_H.get(l),
            tx::BIASES_P.fill(l, &[BIAS_URL]),
            tx::TH_BAND.get(l),
            tx::TH_SAMPLE_ROWS.get(l),
            tx::TH_SHARE.get(l)
        );
        let mut by_band: BTreeMap<&str, usize> = BTreeMap::new();
        for r in &s.rows {
            *by_band.entry(r.band.as_str()).or_default() += 1;
        }
        for band in crate::bands::labels().chain([crate::bands::UNKNOWN]) {
            let n = by_band.get(band).copied().unwrap_or(0);
            if n == 0 && band == crate::bands::UNKNOWN {
                continue;
            }
            let share = 100.0 * n as f64 / s.rows.len().max(1) as f64;
            let _ = write!(
                b,
                "<tr><td>{}</td><td>{}</td><td><span class=share><span class=bar aria-hidden=true><i style=\"width:{share:.1}%\"></i></span><span class=pct>{share:.1}%</span></span></td></tr>",
                esc(band),
                num(n as u64),
            );
        }
        b += "</tbody></table>";

        let h = &s.header;
        let _ = write!(
            b,
            "<h2 id=provenance>{prov}</h2><table>\
             <tr><td data-i18n>{}</td><td class=ex><code>{}</code>, {} binaries, {} projects, corpus {} at <code>{}</code></td></tr>\
             <tr><td data-i18n>{}</td><td class=ex><code>{}</code></td></tr>\
             <tr><td data-i18n>{}</td><td class=ex>workflow run {}, {}</td></tr>\
             <tr><td data-i18n>{}</td><td class=ex><code>{}</code></td></tr>\
             <tr><td data-i18n>{}</td><td class=ex><code>{}</code></td></tr>\
             <tr><td data-i18n>{}</td><td class=ex>{}</td></tr>\
             <tr><td data-i18n>{}</td><td class=ex>{versions}</td></tr></table>\n\
             <p><a href=\"../index.html\">{back}</a> \u{00b7} <a href=\"{results}\">results.json</a></p>",
            tx::P_RULE.get(l),
            esc(&h.rule),
            num(h.binaries as u64),
            num(h.projects as u64),
            esc(&h.corpus),
            esc(&h.corpus_revision),
            tx::P_MANIFEST.get(l),
            esc(&h.manifest_sha256),
            tx::P_RUN.get(l),
            esc(&info.run_id),
            esc(&info.run_date),
            tx::P_COMMIT.get(l),
            esc(&info.freshbench_commit),
            tx::P_SCORER.get(l),
            esc(scorer),
            tx::P_SWEEP.get(l),
            info.sweep
                .as_deref()
                .map(|x| format!("<code>{}</code>", esc(x)))
                .unwrap_or_else(|| "none".into()),
            tx::P_VERSIONS.get(l),
            // every tool the run started, the boundary-only ones included (BTreeMap: alphabetical)
            versions = info
                .rerun
                .iter()
                .map(|(t, r)| format!("<code>{}</code> {}", esc(t), esc(&r.version)))
                .collect::<Vec<_>>()
                .join(", "),
            prov = crate::i18n::common::PROVENANCE.get(l),
            back = tx::BACK.get(l),
            results = Place::new(l, SECTION_DIR).data("results.json"),
        );
        // the English words inside the cells, explained in the page's language
        let _ = write!(
            b,
            "\n<details class=note id=notation><summary>{}</summary><p>{}</p></details>",
            tx::NOTATION_H.get(l),
            tx::NOTATION.get(l)
        );
        b
    };
    // the ranking to copy: what the sample is not, both ranks of every tool
    // run on it, what is left out, and the run's provenance
    let summary = |l: Lang| -> String {
        use crate::about::plain;
        use crate::i18n::common;
        let mut m = format!("# {}\n\n", banner_in(s, l));
        let _ = write!(
            m,
            "{}\n\n{}\n\n",
            plain(&tx::LEDE.fill(
                l,
                &[
                    &num(s.header.rows as u64),
                    &num(s.header.binaries as u64),
                    &num(s.header.projects as u64),
                ]
            )),
            plain(tx::STATUS.get(l)),
        );
        for (label, v) in [
            (tx::STAT_ROWS, table.len() as u64),
            (tx::STAT_COMMON, sum.common_rows),
        ] {
            let _ = writeln!(m, "- {}: {}", label.get(l), num(v));
        }
        m += "\n";
        m += &crate::about::ranking_markdown(
            &sum,
            &crate::about::Ranking {
                order: &reruns,
                ranks: &ranks,
                ranks_common: &ranks_common,
            },
            l,
        );
        if left_out > 0 {
            let _ = writeln!(
                m,
                "\n{}",
                plain(&tx::PARTIAL.fill(
                    l,
                    &[
                        &num(left_out as u64),
                        &num(s.rows.len() as u64),
                        &num(table.len() as u64)
                    ]
                ))
            );
        }
        if !rescored.is_empty() {
            let names: Vec<&str> = rescored.iter().map(|t| t.as_str()).collect();
            let _ = writeln!(
                m,
                "\n{}",
                tx::SUMMARY_RESCORED.fill(l, &[&names.join(", ")])
            );
        }
        if !info.not_run.is_empty() {
            let names: Vec<&str> = info.not_run.keys().map(String::as_str).collect();
            let _ = writeln!(m, "\n{}", plain(&tx::NOT_RUN.fill(l, &[&names.join(", ")])));
        }
        let _ = write!(m, "\n## {}\n\n", common::PROVENANCE.get(l));
        for (k, v) in [
            (tx::P_RULE, s.header.rule.clone()),
            (tx::P_MANIFEST, s.header.manifest_sha256.clone()),
            (tx::P_RUN, format!("{} ({})", info.run_id, info.run_date)),
            (tx::P_COMMIT, info.freshbench_commit.clone()),
            (tx::P_SCORER, scorer.to_string()),
        ] {
            let _ = writeln!(m, "- {}: {v}", plain(k.get(l)));
        }
        // every tool the run started, one per line (BTreeMap: alphabetical)
        let _ = writeln!(m, "- {}:", plain(tx::P_VERSIONS.get(l)));
        for (t, r) in &info.rerun {
            let _ = writeln!(m, "  - {t}: {}", r.version);
        }
        m
    };
    let mut pages = BTreeMap::new();
    for l in Lang::ALL {
        use crate::i18n::common;
        let at = Place::new(l, SECTION_DIR);
        let path = |name: &str| {
            if l == Lang::En {
                name.to_string()
            } else {
                format!("{}/{name}", l.dir())
            }
        };
        let title = banner_in(s, l);
        let (body, parts) = crate::about::split_about(&page(l), l);
        let page_named = |name: &str, h: &str, body: &str| {
            let h = format!("{title}: {h}");
            crate::report::section_page_file(
                &h,
                &format!("<header><h1>{}</h1></header>{body}", esc(&h)),
                &at,
                tx::NAV.get(l),
                tx::FOOTER.get(l),
                name,
            )
        };
        pages.insert(
            path("index.html"),
            crate::report::section_page_at(&title, &body, &at),
        );
        pages.insert(
            path("about.html"),
            page_named(
                "about.html",
                common::PAGE_ABOUT.get(l),
                &crate::about::about_body(&parts, l),
            ),
        );
        let md = summary(l);
        pages.insert(
            path("summary.html"),
            page_named(
                "summary.html",
                common::PAGE_SUMMARY.get(l),
                &crate::about::summary_body(&md, "summary.md", l),
            ),
        );
        pages.insert(path("summary.md"), md);
    }

    // the same facts, machine-readable
    let per_tool: Vec<serde_json::Value> = tools
        .iter()
        .map(|t| {
            let o = sum.overall.get(t).cloned().unwrap_or_default();
            let d = sum.distance.get(t).cloned().unwrap_or_default();
            let iv = sum.clustered.function.tools.get(t);
            let (kind, version, runs): (&str, String, Vec<String>) = match &origins[t.as_str()] {
                Origin::Rerun(r) => ("rerun", r.version.clone(), vec![info.run_id.clone()]),
                Origin::Rescored(i) => (
                    "rescored",
                    i.tool_version.clone(),
                    i.evaluate_runs.iter().cloned().collect(),
                ),
            };
            let mut v = serde_json::json!({
                "tool": t,
                "kind": kind,
                // the rank of a tool run on the sample; null for a rescored one
                "rank": ranks.get(t).map(|r| r.0),
                "rank_overlaps": ranks.get(t).map(|r| r.1),
                "version": version,
                "runs": runs,
                "rows": o.rows,
                "scored": o.scored,
                "perfect": o.perfect,
                "perfect_rate": iv.and_then(|i| i.micro_perfect),
                "mean_ged": iv.and_then(|i| i.micro_mean),
                "median_ged": d.median,
                "mean_ged_common_rows": d.common_mean,
                // the other metric families, as counts over `rows` (the page's
                // "Every metric" and "Recovery" tables)
                "metrics": {
                    "joern_perfect": o.joern_perfect,
                    "types_perfect": o.types_perfect,
                    "types_rows": o.types_rows,
                    "locals_coverage": o.locals_coverage,
                    "union_perfect": o.union_perfect,
                    "intersection_perfect": o.intersection_perfect,
                    "strict_perfect": o.strict_perfect,
                    "recompile_rows": o.recompile_rows,
                    "recompile_compiles": o.recompile_compiles,
                    "recompile_exact": o.recompile_exact,
                    "no_output": o.no_output,
                    "missing": o.missing,
                    "unscored": o.unscored,
                    "recovery": o.recovery,
                    "arity_right": o.arity_right,
                    "params_right_all": o.params_right_all,
                    "return_rows": o.return_rows,
                    "return_right": o.return_right,
                    "abstain": o.abstain,
                    "upper_bound_only": o.upper_bound_only,
                    "parse_recovered": o.parse_recovered,
                    "cfg_agreement": o.cfg_agreement,
                    "branching_rows": o.branching_rows,
                    "branching_perfect": o.branching_perfect,
                    "branching_union_perfect": o.branching_union_perfect,
                    "failures": o.failures,
                },
            });
            // the same over the rows every tool scored (the page's other view)
            v["rank_common"] = serde_json::json!(ranks_common.get(t).map(|r| r.0));
            v["rank_common_overlaps"] = serde_json::json!(ranks_common.get(t).map(|r| r.1));
            v
        })
        .collect();
    let ts = tool_set(&tools.iter().cloned().collect(), registry);
    let json = serde_json::json!({
        "sample": true,
        "label": label,
        "ranking": {
            "scope": "sample",
            "metric": "mean GED over the rows each tool scored, as on the leaderboard",
            "ranked": "tools run on the sample; rescored tools are not ranked",
            "common": {
                "metric": "mean GED over the rows every tool scored (rank_common)",
                "rows": sum.common_rows,
            },
        },
        "header": s.header,
        "scorer": scorer,
        "rows": table.len(),
        "common_rows": sum.common_rows,
        "clusters": sum.clustered.function.clusters,
        "left_out_rows": left_out,
        "info": info,
        "boundaries": extras.boundaries,
        "speed": extras.speed,
        // a refused R5 keeps its reason; null only when the run measured no track
        "r5": match &extras.r5 {
            Some(Ok(r5)) => serde_json::to_value(r5)?,
            Some(Err(why)) => serde_json::json!({"refused": why}),
            None => serde_json::Value::Null,
        },
        "tools": per_tool,
        "tool_set": ts,
    });
    let marker = serde_json::json!({"sample": true, "label": label});
    let mut out = BTreeMap::new();
    for (path, html) in pages {
        out.insert(path, html.into_bytes());
    }
    out.insert(
        "results.json".to_string(),
        serde_json::to_vec_pretty(&json)?,
    );
    out.insert(MARKER.to_string(), serde_json::to_vec_pretty(&marker)?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pinned on the fixture of `corpus`: a change here is a change of the rule
    /// and needs a new rule version (and a regenerated sample.jsonl).
    const GOLDEN_PICKS: [&str; 4] = [
        "aarch64-clang-O2=a__a/big",
        "aarch64-gcc-O0=a__a/big",
        "clang-O2=b__b/big",
        "gcc-O0=c__c/big",
    ];
    const GOLDEN_ROWS: usize = 48;
    const GOLDEN_SHA: &str = "09aee4f19e6b45fb10257d3d273c5790185fb7d1c23ec1153412048fa1e16856";

    use crate::prepare::{PreparedBinary, SelectedFunction};

    /// A synthetic corpus: 2 archs x 2 builds, 3 projects, one big binary each.
    fn corpus(dir: &Path) {
        corpus_of(
            dir,
            &[
                ("x86_64", "gcc-O0"),
                ("x86_64", "clang-O2"),
                ("aarch64", "gcc-O0"),
                ("aarch64", "clang-O2"),
            ],
            &["a__a", "b__b", "c__c"],
            &[("big", 70), ("tiny", 0)],
        );
    }

    /// Every (arch, build) x project gets the binaries `bins` (name, number of
    /// selected functions); function `i` of a TU has 1, 2 or 4+ CFG nodes.
    fn corpus_of(dir: &Path, builds: &[(&str, &str)], projects: &[&str], bins: &[(&str, usize)]) {
        corpus_in(dir, builds, projects, bins, Language::C)
    }

    /// `corpus_of` in a language: C, or C++ (a preprocessed TU of `src/a.cpp`
    /// whose functions sit in a namespace and are found by line and qualified
    /// name, with a range-for and a try the C grammar cannot read).
    fn corpus_in(
        dir: &Path,
        builds: &[(&str, &str)],
        projects: &[&str],
        bins: &[(&str, usize)],
        language: Language,
    ) {
        let cpp = language == Language::Cpp;
        let go = language == Language::Go;
        for (arch, b) in builds {
            let (compiler, config) = b.split_once('-').unwrap();
            let bn = crate::rows::build_name(arch, compiler, config);
            for p in projects {
                let tu = if go {
                    format!("sources/{arch}/{p}/0123.main.go")
                } else if cpp {
                    format!("sources/{arch}/{p}/0123.a.ii")
                } else {
                    format!("sources/{arch}/{p}/0123.main.c")
                };
                let mut text = String::new();
                if go {
                    text.push_str("package main\n");
                }
                if cpp {
                    text.push_str("# 0 \"/w/src/a.cpp\"\n# 1 \"/w/src/a.cpp\"\nnamespace n {\n");
                }
                for i in 0..100 {
                    let body = match (i % 3, cpp) {
                        (0, _) => "return 1;".to_string(),
                        (1, _) => format!("if (x > {i}) {{ return 2; }} return 3;"),
                        (_, false) => {
                            "while (x) { if (x & 1) { x--; } else { x -= 2; } } return x;"
                                .to_string()
                        }
                        (_, true) => "for (int v : {1, 2}) { if (v == x) { return v; } } \
                                      try { return x; } catch (...) { return 0; }"
                            .to_string(),
                    };
                    if go {
                        let body = match i % 3 {
                            0 => "return 1".to_string(),
                            1 => format!("if x > {i} {{ return 2 }}; return 3"),
                            _ => "for x > 0 { if x&1 == 1 { x-- } else { x -= 2 } }; return x"
                                .to_string(),
                        };
                        text.push_str(&format!("func f{i}(x int) int {{ {body} }}\n"));
                    } else {
                        text.push_str(&format!("int f{i}(int x) {{ {body} }}\n"));
                    }
                }
                if cpp {
                    text.push_str("}\n");
                }
                // a C++ target's `name` is its linkage key, as `cpp_prepare` writes it
                // (`Instance::key`), never its qualified name: the lookup must use the latter
                let mangled = |i: usize| {
                    let f = format!("f{i}");
                    format!("_ZN1n{}{f}Ei", f.len())
                };
                let mk = |i: usize| SelectedFunction {
                    name: if cpp {
                        mangled(i)
                    } else if go {
                        format!("main.f{i}")
                    } else {
                        format!("f{i}")
                    },
                    source: if cpp {
                        "src/a.cpp"
                    } else if go {
                        "example.org/p/main.go"
                    } else {
                        "main.c"
                    }
                    .into(),
                    address: 0x1000 + i as u64 * 16,
                    high_pc: None,
                    selection_key: String::new(),
                    thumb: false,
                    tu_sha256: "ab".into(),
                    source_path: tu.clone(),
                    die_offset: None,
                    cu_offset: None,
                    ranges: Vec::new(),
                    // the definition of f<i> is on line i + 2 of src/a.cpp
                    line: (cpp || go).then_some(i as u32 + 2),
                    qualified_name: if go {
                        Some(format!("main.f{i}"))
                    } else {
                        cpp.then(|| format!("n::f{i}"))
                    },
                    linkage_name: cpp.then(|| mangled(i)),
                };
                std::fs::create_dir_all(dir.join(format!("sources/{arch}/{p}"))).unwrap();
                std::fs::write(dir.join(&tu), text).unwrap();
                let binaries = bins
                    .iter()
                    .map(|(name, n)| {
                        (
                            name.to_string(),
                            PreparedBinary {
                                sha256: "x".into(),
                                stripped_sha256: "y".into(),
                                strip_tool: "s".into(),
                                functions: (0..*n).map(mk).collect(),
                            },
                        )
                    })
                    .collect();
                let pb = PreparedBuild {
                    language,
                    project: p.to_string(),
                    arch: arch.to_string(),
                    compiler: compiler.into(),
                    config: config.into(),
                    flags: format!("-{config}"),
                    compiler_version: "x".into(),
                    binaries,
                };
                let d = dir.join("truth").join(&bn).join(p);
                std::fs::create_dir_all(&d).unwrap();
                std::fs::write(d.join("targets.json"), serde_json::to_vec(&pb).unwrap()).unwrap();
                for kind in ["stripped", "binaries"] {
                    let d = dir.join(kind).join(&bn).join(p);
                    std::fs::create_dir_all(&d).unwrap();
                    for (name, _) in bins {
                        std::fs::write(d.join(name), b"elf").unwrap();
                    }
                }
            }
        }
    }

    fn gen(dir: &Path) -> Sample {
        generate(&Inputs {
            root: dir,
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: None,
        })
        .unwrap()
    }

    #[test]
    fn selection_is_deterministic_stratified_and_roundtrips() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let a = gen(d.path());
        let b = gen(d.path());
        assert_eq!(a.render().unwrap(), b.render().unwrap());
        assert_eq!(Sample::parse(&a.render().unwrap()).unwrap(), a);
        // one binary per build, every build covered, project cap respected
        assert_eq!(a.header.builds, 4);
        assert_eq!(a.header.binaries, 4);
        let mut per_project: BTreeMap<&str, usize> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for r in &a.rows {
            if seen.insert((r.build(), r.project.clone())) {
                *per_project.entry(r.project.as_str()).or_default() += 1;
            }
        }
        assert!(per_project.values().all(|n| *n <= PROJECT_CAP));
        // band quotas are never exceeded and straight-line, branching bands are present
        for (bi, band) in BANDS.iter().enumerate() {
            for u in a.units() {
                let n = a
                    .rows
                    .iter()
                    .filter(|r| (r.build(), r.project.clone()) == u && r.band == band.0)
                    .count();
                assert!(n <= QUOTA[bi]);
            }
        }
        assert!(a.rows.iter().any(|r| r.band == "straight-line"));
        assert!(a.rows.iter().any(|r| r.band == "3-5"));
        assert!(a.rows.iter().any(|r| r.band == "6-20"));
    }

    #[test]
    fn selection_ignores_row_order_and_never_reads_results() {
        // the generator takes only truth and sources: results/ cannot matter
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let before = gen(d.path()).render().unwrap();
        std::fs::create_dir_all(d.path().join("results/tool/gcc-O0/a__a")).unwrap();
        std::fs::write(
            d.path().join("results/tool/gcc-O0/a__a/records.jsonl.gz"),
            b"junk",
        )
        .unwrap();
        assert_eq!(gen(d.path()).render().unwrap(), before);
    }

    #[test]
    fn clone_copies_are_not_selected() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let plain = gen(d.path());
        let victim = plain.rows[0].clone();
        let audit: Report = serde_json::from_value(serde_json::json!({
            "arch": victim.arch, "rows": 1, "functions": 2, "unreadable": 0,
            "levels": [{"level": "renamed", "groups": 1, "cross_project_groups": 0,
              "redundant_functions": 1, "redundant_rows": 1, "redundant_functions_50_tokens": 0,
              "top": [{"tokens": 9, "projects": 1, "members": [
                {"project": victim.project, "source": "main.c", "name": "other", "rows": 1, "tokens": 9},
                {"project": victim.project, "source": victim.source, "name": victim.function, "rows": 1, "tokens": 9}]}]}]
        })).unwrap();
        let s = generate(&Inputs {
            root: d.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[audit],
            rule: None,
        })
        .unwrap();
        assert!(!s
            .rows
            .iter()
            .any(|r| r.identity() == victim.identity() && r.arch == victim.arch));
    }

    #[test]
    fn prepared_root_has_only_the_samples_targets_and_the_same_truth() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let s = gen(d.path());
        let out = tempfile::tempdir().unwrap();
        prepare(d.path(), &s, out.path()).unwrap();
        let t = crate::dataset::targets(out.path()).unwrap();
        assert_eq!(t.len(), s.rows.len());
        assert!(out.path().join(MARKER).is_file());
        let full = crate::dataset::targets(d.path()).unwrap();
        for x in &t {
            let y = full.iter().find(|f| f.key == x.key).unwrap();
            assert_eq!(
                (x.address, &x.source_path, &x.flags),
                (y.address, &y.source_path, &y.flags)
            );
        }
        // files listed for download cover what prepare copied
        let files = needed_files(&s, Some(d.path())).unwrap();
        assert!(files.iter().all(|f| d.path().join(f).is_file()));
        // a truth that lacks a sample function is refused
        let mut bad = s.clone();
        bad.rows[0].function = "nope".into();
        assert!(prepare(d.path(), &bad, out.path()).is_err());
    }

    #[test]
    fn checked_in_sample_is_consistent() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/m1/sample.jsonl");
        let s = Sample::read(&p).unwrap();
        assert_eq!(s.render().unwrap(), std::fs::read_to_string(&p).unwrap());
        // every binary is a file of the pinned manifest
        let m = crate::manifest::read(&p.with_file_name("manifest.jsonl.gz")).unwrap();
        let paths: HashSet<_> = m.iter().map(|e| e.path.as_str()).collect();
        for f in needed_files(&s, None).unwrap() {
            assert!(paths.contains(f.as_str()), "{f} is not in the M1 manifest");
        }
    }

    /// Regenerates the checked-in file from the real corpus; set
    /// FRESHBENCH_M1_ROOT to a download of M1 (truth and the sources of the
    /// chosen binaries are enough).
    #[test]
    fn checked_in_sample_regenerates_byte_for_byte() {
        let Ok(root) = std::env::var("FRESHBENCH_M1_ROOT") else {
            eprintln!("skipped: FRESHBENCH_M1_ROOT is not set");
            return;
        };
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/m1");
        let audits: Vec<Report> = ["x86_64", "i686", "aarch64", "armv7"]
            .iter()
            .map(|a| {
                serde_json::from_slice(
                    &std::fs::read(dir.join(format!("duplicates-{a}.json"))).unwrap(),
                )
                .unwrap()
            })
            .collect();
        let want = Sample::read(&dir.join("sample.jsonl")).unwrap();
        let got = generate(&Inputs {
            root: Path::new(&root),
            manifest: Some(&dir.join("manifest.jsonl.gz")),
            revision: &want.header.corpus_revision,
            clone_audits: &audits,
            rule: None,
        })
        .unwrap();
        assert_eq!(
            got.render().unwrap(),
            std::fs::read_to_string(dir.join("sample.jsonl")).unwrap()
        );
    }

    fn chosen(s: &Sample) -> BTreeMap<String, (String, String)> {
        s.rows
            .iter()
            .map(|r| (r.build(), (r.project.clone(), r.binary.clone())))
            .collect()
    }

    /// `corpus` in C++.
    fn cpp_corpus(dir: &Path) {
        corpus_in(
            dir,
            &[
                ("x86_64", "gcc-O0"),
                ("x86_64", "clang-O2"),
                ("aarch64", "gcc-O0"),
                ("aarch64", "clang-O2"),
            ],
            &["a__a", "b__b", "c__c"],
            &[("big", 70), ("tiny", 0)],
            Language::Cpp,
        );
    }

    /// Pinned on `cpp_corpus` like `GOLDEN_PICKS` on `corpus`: a change is a
    /// change of `m2-cpp-sample-v1`. The picks differ from M1's on the same
    /// layout because the prefix of the hash is the rule's name.
    const GOLDEN_CPP_PICKS: [&str; 4] = [
        "aarch64-clang-O2=b__b/big",
        "aarch64-gcc-O0=a__a/big",
        "clang-O2=b__b/big",
        "gcc-O0=c__c/big",
    ];
    const GOLDEN_CPP_SHA: &str = "fcd0a3c2e282df7cf119e83c7ad903a77b73ea4c4fc9a9b2ca5dcd3f7241c6f3";

    /// i of the fixture's `_ZN1n<len>f<i>Ei`
    fn mangled_index(key: &str) -> u32 {
        let rest = key.strip_prefix("_ZN1n").unwrap();
        let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.strip_prefix('f')
            .and_then(|r| r.strip_suffix("Ei"))
            .unwrap()
            .parse()
            .unwrap()
    }

    #[test]
    fn a_cpp_corpus_gets_the_m2_cpp_rule_and_cpp_size_bands() {
        let d = tempfile::tempdir().unwrap();
        cpp_corpus(d.path());
        let s = gen(d.path());
        assert_eq!(s.header.rule, "m2-cpp-sample-v1");
        assert_eq!(s.header.corpus, "m2-cpp");
        assert_eq!(Sample::parse(&s.render().unwrap()).unwrap(), s);
        assert_eq!(gen(d.path()).render().unwrap(), s.render().unwrap());
        // every function was found by the C++ lookup and banded, including
        // the range-for and try bodies the C grammar has no rule for
        assert_eq!(s.header.unbanded_functions, 0);
        for band in ["straight-line", "3-5", "6-20"] {
            assert!(s.rows.iter().any(|r| r.band == band), "no row in {band}");
        }
        // rows are keyed by the linkage key, as the scorer's rows are
        assert!(s.rows.iter().all(|r| r.function.starts_with("_ZN1n")));
        // the same counts the C++ scorer's graph gives
        let tu =
            crate::lang::cpp::Tu::read(&d.path().join("sources/x86_64/a__a/0123.a.ii")).unwrap();
        for r in &s.rows {
            let i = mangled_index(&r.function);
            let g =
                crate::lang::cpp::function(&tu, "src/a.cpp", i + 2, &format!("n::f{i}")).unwrap();
            assert_eq!(r.source_nodes, g.graph.nodes() as u32);
        }
        let picks: Vec<String> = chosen(&s)
            .into_iter()
            .map(|(b, (p, bin))| format!("{b}={p}/{bin}"))
            .collect();
        assert_eq!(picks, GOLDEN_CPP_PICKS);
        assert_eq!(sha256_bytes(s.render().unwrap().as_bytes()), GOLDEN_CPP_SHA);
        // a report says which corpus and language it is of, never M1's by default
        let m = meta(&s, "", vec![]).unwrap();
        assert!(m.title.starts_with("FreshBench m2-cpp "), "{}", m.title);
        assert!(m.corpus.starts_with("m2-cpp sample set"), "{}", m.corpus);
        assert_eq!(m.language, Language::Cpp);
        // the site section's words are M1's: another rule's sample is refused
        let err = site(
            &Table::default(),
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &info(),
            &SiteExtras::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("M1's sample only"), "{err}");
    }

    #[test]
    fn a_cpp_function_without_a_declaration_line_is_unbanded_not_guessed() {
        let d = tempfile::tempdir().unwrap();
        cpp_corpus(d.path());
        // drop the line of every odd target: the C++ lookup never falls back
        // to the name, so those are unbanded and never sampled
        for u in units(d.path()).unwrap() {
            let p = d
                .path()
                .join("truth")
                .join(&u.build)
                .join(&u.targets.project)
                .join("targets.json");
            let mut pb = u.targets;
            for b in pb.binaries.values_mut() {
                for f in &mut b.functions {
                    if f.address / 16 % 2 == 1 {
                        f.line = None;
                    }
                }
            }
            std::fs::write(p, serde_json::to_vec(&pb).unwrap()).unwrap();
        }
        let s = gen(d.path());
        assert!(!s.rows.is_empty());
        assert!(s
            .rows
            .iter()
            .all(|r| mangled_index(&r.function).is_multiple_of(2)));
        // 35 of the 70 functions of each of the four chosen binaries
        assert_eq!(s.header.unbanded_functions, 4 * 35);
    }

    #[test]
    fn a_corpus_of_mixed_or_unruled_languages_has_no_sample() {
        let d = tempfile::tempdir().unwrap();
        corpus_in(
            d.path(),
            &[("x86_64", "gcc-O0")],
            &["a__a"],
            &[("big", 70)],
            Language::C,
        );
        corpus_in(
            d.path(),
            &[("x86_64", "clang-O2")],
            &["a__a"],
            &[("big", 70)],
            Language::Cpp,
        );
        let e = generate(&Inputs {
            root: d.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: None,
        })
        .unwrap_err()
        .to_string();
        assert!(e.contains("one language") && e.contains("c, cpp"), "{e}");

        let g = tempfile::tempdir().unwrap();
        corpus_in(
            g.path(),
            &[("x86_64", "gcc-O0")],
            &["a__a"],
            &[("big", 70)],
            Language::Rust,
        );
        let e = generate(&Inputs {
            root: g.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: None,
        })
        .unwrap_err()
        .to_string();
        assert!(
            e.contains("no sample rule is defined for language rust"),
            "{e}"
        );
    }

    #[test]
    fn a_sample_file_must_name_its_rules_corpus() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let mut s = gen(d.path());
        s.header.corpus = "m2-cpp".into();
        assert!(Sample::parse(&s.render().unwrap())
            .unwrap_err()
            .to_string()
            .contains("defined for corpus M1"));
        s.header.corpus = "M1".into();
        s.header.rule = "m2-c-sample-v1".into();
        assert!(Sample::parse(&s.render().unwrap())
            .unwrap_err()
            .to_string()
            .contains("unknown sample rule"));
    }

    #[test]
    fn golden_selection_on_a_small_fixture() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let s = gen(d.path());
        let picks: Vec<String> = chosen(&s)
            .into_iter()
            .map(|(b, (p, bin))| format!("{b}={p}/{bin}"))
            .collect();
        assert_eq!(picks, GOLDEN_PICKS);
        assert_eq!(s.rows.len(), GOLDEN_ROWS);
        assert_eq!(sha256_bytes(s.render().unwrap().as_bytes()), GOLDEN_SHA);
    }

    #[test]
    fn the_largest_eligible_binary_is_picked_and_ties_go_by_name() {
        let d = tempfile::tempdir().unwrap();
        corpus_of(
            d.path(),
            &[("x86_64", "gcc-O0")],
            &["a__a"],
            &[
                ("small", 65),
                ("large", 90),
                ("alsolarge", 90),
                ("under_floor", 59),
            ],
        );
        let s = gen(d.path());
        assert!(
            s.rows.iter().all(|r| r.binary == "alsolarge"),
            "{:?}",
            chosen(&s)
        );
        // a smaller binary wins nothing, and one under the floor is never eligible
        let d = tempfile::tempdir().unwrap();
        corpus_of(
            d.path(),
            &[("x86_64", "gcc-O0")],
            &["a__a"],
            &[("small", 65), ("large", 90), ("under_floor", 59)],
        );
        assert!(gen(d.path()).rows.iter().all(|r| r.binary == "large"));
        let d = tempfile::tempdir().unwrap();
        corpus_of(
            d.path(),
            &[("x86_64", "gcc-O0")],
            &["a__a"],
            &[("under_floor", 59)],
        );
        let e = generate(&Inputs {
            root: d.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: None,
        })
        .unwrap_err();
        assert!(e.to_string().contains("no eligible binary"), "{e}");
    }

    #[test]
    fn a_project_is_used_in_at_most_the_cap_many_builds() {
        let builds = [
            ("x86_64", "gcc-O0"),
            ("x86_64", "gcc-O1"),
            ("x86_64", "clang-O0"),
            ("x86_64", "clang-O1"),
        ];
        let d = tempfile::tempdir().unwrap();
        corpus_of(d.path(), &builds, &["a__a", "b__b"], &[("big", 70)]);
        let s = gen(d.path());
        assert_eq!(s.header.builds, 4);
        let mut per: BTreeMap<String, usize> = BTreeMap::new();
        for (p, _) in chosen(&s).values() {
            *per.entry(p.clone()).or_default() += 1;
        }
        assert_eq!(per.len(), 2, "both projects are needed to fill 4 builds");
        assert!(per.values().all(|n| *n <= PROJECT_CAP), "{per:?}");
        // one project cannot fill four builds under a cap of three
        let d = tempfile::tempdir().unwrap();
        corpus_of(d.path(), &builds, &["a__a"], &[("big", 70)]);
        let e = generate(&Inputs {
            root: d.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: None,
        })
        .unwrap_err();
        assert!(e.to_string().contains("no eligible binary left"), "{e}");
    }

    fn artifact(
        dir: &Path,
        name: &str,
        tool: &str,
        version: &str,
        run: &str,
        unit: &(String, String),
    ) {
        let a = dir.join(name);
        let d = a.join("results").join(tool).join(&unit.0).join(&unit.1);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("records.jsonl.gz"), format!("{tool}{run}")).unwrap();
        std::fs::write(
            a.join("provenance.json"),
            serde_json::to_vec(&serde_json::json!({
                "tool": tool, "tool_version": version, "evaluate_run": run,
                "freshbench_commit": "a3615ac00d154903d2ab1b94e254ddbc626889d2"
            }))
            .unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn imported_outputs_record_their_provenance_and_refuse_mixed_versions() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let s = gen(d.path());
        let units: Vec<_> = s.units().into_iter().collect();
        let art = tempfile::tempdir().unwrap();
        artifact(art.path(), "e1", "ghidra", "ghidra 12.2", "111", &units[0]);
        artifact(art.path(), "e2", "ghidra", "ghidra 12.2", "222", &units[1]);
        artifact(art.path(), "e3", "mine", "mine 1", "333", &units[0]);
        artifact(
            art.path(),
            "e4",
            "angr",
            "angr 9",
            "444",
            &("gcc-O0".into(), "not_in_the_sample".into()),
        );
        let root = tempfile::tempdir().unwrap();
        let got = import_outputs(&[art.path().to_path_buf()], &s, root.path(), "mine").unwrap();
        // the tool under test and units outside the sample are not imported
        assert_eq!(got.keys().collect::<Vec<_>>(), ["ghidra"]);
        let g = &got["ghidra"];
        assert_eq!(g.tool_version, "ghidra 12.2");
        assert_eq!(
            g.evaluate_runs,
            ["111".to_string(), "222".to_string()].into()
        );
        assert_eq!(g.units.len(), 2);
        assert!(
            g.describe("ghidra").contains("run 111+222"),
            "{}",
            g.describe("ghidra")
        );
        assert!(root
            .path()
            .join("results/ghidra")
            .join(&units[0].0)
            .join(&units[0].1)
            .join("records.jsonl.gz")
            .is_file());
        assert!(!root.path().join("results/mine").exists());
        // a second version of the same tool is refused, not mixed
        artifact(art.path(), "e5", "ghidra", "ghidra 12.3", "555", &units[2]);
        let root2 = tempfile::tempdir().unwrap();
        let e = import_outputs(&[art.path().to_path_buf()], &s, root2.path(), "mine").unwrap_err();
        assert!(e.to_string().contains("two versions of ghidra"), "{e}");
        // an artifact without provenance is refused
        let bare = tempfile::tempdir().unwrap();
        artifact(bare.path(), "x", "kuna", "kuna 1", "9", &units[0]);
        std::fs::remove_file(bare.path().join("x/provenance.json")).unwrap();
        assert!(import_outputs(&[bare.path().to_path_buf()], &s, root2.path(), "mine").is_err());
    }

    /// A tool run in shards of binaries leaves one artifact per shard for the
    /// same build and project: their records are joined, and a function with two
    /// different records is still refused.
    #[test]
    fn shard_artifacts_of_one_unit_are_joined() {
        use std::io::{BufRead, Write};
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let s = gen(d.path());
        let unit = s.units().into_iter().next().unwrap();
        let art = tempfile::tempdir().unwrap();
        let put = |name: &str, run: &str, lines: &[&str]| {
            artifact(art.path(), name, "revng", "revng 1", run, &unit);
            let f = art
                .path()
                .join(name)
                .join("results/revng")
                .join(&unit.0)
                .join(&unit.1)
                .join("records.jsonl.gz");
            let mut w = flate2::write::GzEncoder::new(
                std::fs::File::create(f).unwrap(),
                flate2::Compression::default(),
            );
            for l in lines {
                writeln!(w, "{l}").unwrap();
            }
            w.finish().unwrap();
        };
        let rec = |bin: &str, addr: u32, code: &str| {
            format!(r#"{{"binary":"{bin}","function":"f","address":"{addr}","code":"{code}"}}"#)
        };
        put(
            "eval-x-armv7-revng-s0of2",
            "1",
            &[&rec("b0", 16, "A"), &rec("b0", 32, "B")],
        );
        put("eval-x-armv7-revng-s1of2", "2", &[&rec("b1", 16, "C")]);
        let root = tempfile::tempdir().unwrap();
        let got = import_outputs(&[art.path().to_path_buf()], &s, root.path(), "mine").unwrap();
        assert_eq!(
            got["revng"].evaluate_runs,
            ["1".to_string(), "2".to_string()].into()
        );
        let f = root
            .path()
            .join("results/revng")
            .join(&unit.0)
            .join(&unit.1)
            .join("records.jsonl.gz");
        let lines: Vec<String> = std::io::BufReader::new(flate2::read::GzDecoder::new(
            std::fs::File::open(&f).unwrap(),
        ))
        .lines()
        .map(|l| l.unwrap())
        .collect();
        assert_eq!(lines.len(), 3, "{lines:?}");
        // a third artifact that disagrees about a function of the first
        put(
            "eval-x-armv7-revng-s2of2",
            "3",
            &[&rec("b0", 16, "DIFFERENT")],
        );
        let root2 = tempfile::tempdir().unwrap();
        let e = import_outputs(&[art.path().to_path_buf()], &s, root2.path(), "mine").unwrap_err();
        assert!(
            format!("{e:#}").contains("two artifacts hold different revng outputs"),
            "{e:#}"
        );
    }

    #[test]
    fn prepare_clears_outputs_left_by_an_earlier_run() {
        let d = tempfile::tempdir().unwrap();
        corpus(d.path());
        let s = gen(d.path());
        let out = tempfile::tempdir().unwrap();
        let stale = out.path().join("results/old_tool/gcc-O0/a__a");
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(stale.join("records.jsonl.gz"), b"x").unwrap();
        prepare(d.path(), &s, out.path()).unwrap();
        assert!(!out.path().join("results").exists());
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_date(0), "1970-01-01");
        assert_eq!(civil_date(1_785_000_000), "2026-07-25");
    }

    #[test]
    fn a_baseline_is_never_compared_across_sample_rules() {
        let a = base("t", &[("k", 0.0)], "s");
        let mut b = base("t", &[("k", 0.0)], "s");
        b.sample_rule = M2_CPP.name.into();
        assert!(check(&a, &b).unwrap_err().contains("sample rule changed"));
    }

    fn base(tool: &str, v: &[(&str, f64)], scorer: &str) -> Baseline {
        let ged: BTreeMap<String, f64> = v.iter().map(|(k, x)| (k.to_string(), *x)).collect();
        Baseline {
            sample_rule: RULE.into(),
            tool: tool.into(),
            scorer: scorer.into(),
            rows: 3,
            scored: ged.len(),
            perfect: ged.values().filter(|x| **x == 0.0).count(),
            total_distance: ged.values().sum(),
            ged,
        }
    }

    #[test]
    fn check_fails_on_fewer_perfect_or_scored_and_names_both() {
        let b = base("t", &[("a", 0.0), ("b", 4.0), ("c", 0.0)], "s");
        // same perfect count but more distance: passes, and says so
        let ok = check(&b, &base("t", &[("a", 0.0), ("b", 9.0), ("c", 0.0)], "s")).unwrap();
        assert!(ok.contains("4 -> 9"), "{ok}");
        // a perfect lost and another gained: the count is equal, so it passes
        assert!(check(&b, &base("t", &[("a", 0.0), ("b", 0.0), ("c", 3.0)], "s")).is_ok());
        let e = check(&b, &base("t", &[("a", 0.0), ("b", 4.0), ("c", 2.0)], "s")).unwrap_err();
        assert!(
            e.contains("perfect 2 -> 1") && e.contains("total distance"),
            "{e}"
        );
        assert!(check(&b, &base("t", &[("a", 0.0), ("b", 4.0)], "s")).is_err());
        assert!(check(
            &b,
            &base("t", &[("a", 0.0), ("b", 4.0), ("c", 0.0)], "other")
        )
        .unwrap_err()
        .contains("scorer"));
    }

    #[test]
    fn comparison_keeps_only_units_every_tool_has() {
        let mk = |p: &str| RowKey {
            project: p.into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O0".into(),
            binary: "b".into(),
            function: "f".into(),
        };
        let row = |p: &str, t: &str| {
            let mut r: Row = serde_json::from_value(serde_json::json!({
                "project": p, "arch": "x86_64", "compiler": "gcc", "config": "O0", "binary": "b",
                "function": "f", "tool": t, "outcome": "no_output", "scorer": "s"}))
            .unwrap();
            r.key = mk(p);
            r
        };
        let mut table = Table::new();
        for p in ["p1", "p2"] {
            for t in ["mine", "other"] {
                table
                    .entry(mk(p))
                    .or_default()
                    .insert(t.to_string(), row(p, t));
            }
        }
        let covered: BTreeMap<_, _> = [(
            "other".to_string(),
            [("gcc-O0".to_string(), "p1".to_string())].into(),
        )]
        .into();
        assert_eq!(restrict_to_common_units(&mut table, &covered), 1);
        assert_eq!(table.len(), 1);
    }

    // ---- the sample section of the site ----

    fn checked_in() -> Sample {
        Sample::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/m1/sample.jsonl"))
            .unwrap()
    }

    /// True when the ranked table view `v` has a row for `rank` and `tool`:
    /// the first cell is the rank, the second the tool cell, and the tool name
    /// is the untranslated span inside that row.
    fn ranked_row(v: &str, rank: usize, tool: &str) -> bool {
        let start = format!("<tr><td>{rank}</td><td class=tool-cell>");
        v.find(&start).is_some_and(|i| {
            v[i..].split("</tr>").next().is_some_and(|row| {
                row.contains(&format!("<span class=tool-name translate=no>{tool}</span>"))
            })
        })
    }

    /// Rows of the first `n` sample rows for `tools`; the first one scores 0.
    fn section_table(s: &Sample, tools: &[&str], n: usize) -> Table {
        let mut table = Table::new();
        for (i, sr) in s.rows.iter().take(n).enumerate() {
            for t in tools {
                let ged = if i % 2 == 0 { 0.0 } else { 3.0 };
                let r: Row = serde_json::from_value(serde_json::json!({
                    "project": sr.project, "arch": sr.arch, "compiler": sr.compiler,
                    "config": sr.config, "binary": sr.binary, "function": sr.function,
                    "tool": t, "outcome": "scored", "scorer": "scorer-under-test",
                    "ged": {"value": ged, "exact": true, "source_nodes": sr.source_nodes,
                            "source_edges": sr.source_nodes},
                    "source_graph": {"nodes": sr.source_nodes, "edges": sr.source_nodes}
                }))
                .unwrap();
                table.entry(sr.key()).or_default().insert(t.to_string(), r);
            }
        }
        table
    }

    fn imported(version: &str) -> Imported {
        Imported {
            tool_version: version.into(),
            evaluate_runs: ["111".to_string(), "222".to_string()].into(),
            freshbench_commits: ["0123456789abcdef".to_string()].into(),
            provenance_date: "2026-12-01".into(),
            units: [("gcc-O0".to_string(), "p".to_string())].into(),
        }
    }

    fn info() -> SiteInfo {
        SiteInfo {
            run_id: "999".into(),
            run_date: "2026-12-03".into(),
            freshbench_commit: "fedcba9876543210".into(),
            sweep: Some("abcdef012-555".into()),
            rerun: [(
                "alpha".to_string(),
                Rerun {
                    version: "24ecf5b2cff1".into(),
                },
            )]
            .into(),
            evaluate_run_dates: [("111".to_string(), "2026-11-20".to_string())].into(),
            others: OthersStatus::default(),
            not_run: BTreeMap::new(),
        }
    }

    /// A sample run's work directory: `tools`' rows on `rows` (sample row
    /// indices), with `covers[t]` the indices whose unit has `t`'s outputs
    /// (records and a decompile timing line for the binary).
    fn work_dir(d: &Path, s: &Sample, rows: &[usize], covers: &[(&str, &[usize])]) {
        let picked: Vec<&SampleRow> = rows.iter().map(|&i| &s.rows[i]).collect();
        let tools: Vec<&str> = covers.iter().map(|(t, _)| *t).collect();
        let table = section_table(
            &Sample {
                header: s.header.clone(),
                rows: picked.iter().map(|r| (*r).clone()).collect(),
            },
            &tools,
            picked.len(),
        );
        std::fs::create_dir_all(d.join("rows")).unwrap();
        for t in &tools {
            let lines: String = table
                .values()
                .filter_map(|m| m.get(*t))
                .map(|r| serde_json::to_string(r).unwrap() + "\n")
                .collect();
            std::fs::write(d.join("rows").join(format!("{t}.jsonl")), lines).unwrap();
        }
        for (t, idx) in covers {
            for &i in *idx {
                let sr = &s.rows[i];
                let unit = d
                    .join("root/results")
                    .join(t)
                    .join(sr.build())
                    .join(&sr.project);
                std::fs::create_dir_all(&unit).unwrap();
                std::fs::write(unit.join("records.jsonl.gz"), b"").unwrap();
                let timing = serde_json::json!({
                    "tool": t, "track": "decompile", "project": sr.project, "arch": sr.arch,
                    "compiler": sr.compiler, "config": sr.config, "binary": sr.binary,
                    "functions": 1, "calls": 1, "failed_calls": 0, "jobs": 1,
                    "wall_s": 1.0, "cpu_s": 1.0, "max_rss_mb": 10.0
                });
                std::fs::write(unit.join("timing.jsonl"), format!("{timing}\n")).unwrap();
            }
        }
    }

    /// Boundary rows of `tools` (tool, starts found of 10) on `sr`'s binary,
    /// both variants, where `sample site` reads them.
    fn bound_rows(d: &Path, sr: &SampleRow, tools: &[(&str, u64)]) {
        for &(t, found) in tools {
            let dir = d.join("bound").join(t).join("boundaries");
            std::fs::create_dir_all(&dir).unwrap();
            for v in ["as-built", "no-unwind"] {
                let row = crate::boundaries::Row {
                    tool: t.into(),
                    variant: v.into(),
                    project: sr.project.clone(),
                    arch: sr.arch.clone(),
                    compiler: sr.compiler.clone(),
                    config: sr.config.clone(),
                    binary: sr.binary.clone(),
                    stripped_sha256: "aa".into(),
                    counts: crate::boundaries::Counts {
                        truth: 10,
                        truth_project: 10,
                        found,
                        start_match: found,
                        start_match_project: found,
                        ..Default::default()
                    },
                    error: None,
                    usage: None,
                    jobs: 1,
                };
                std::fs::write(
                    dir.join(format!("{t}-{v}.jsonl")),
                    serde_json::to_string(&row).unwrap() + "\n",
                )
                .unwrap();
            }
        }
    }

    /// Two sample rows of different units.
    fn two_units(s: &Sample) -> [usize; 2] {
        let first = &s.rows[0];
        let other = s
            .rows
            .iter()
            .position(|r| (r.build(), &r.project) != (first.build(), &first.project))
            .unwrap();
        [0, other]
    }

    /// A tool the publication rule leaves out is in none of the page's tables:
    /// not the decompile rows, and not the cost or R5 tables of the other
    /// tracks either (the leaderboard filters every track the same way).
    #[test]
    fn the_publication_rule_covers_every_track() {
        let s = checked_in();
        let d = tempfile::tempdir().unwrap();
        let rows = two_units(&s);
        work_dir(d.path(), &s, &rows, &[("angr", &rows), ("ghidra", &rows)]);
        bound_rows(d.path(), &s.rows[rows[0]], &[("angr", 2), ("ghidra", 9)]);
        let only_angr = |p: &BTreeSet<String>| -> Result<(BTreeSet<String>, Vec<String>)> {
            assert!(p.contains("ghidra"));
            Ok((
                ["angr".to_string()].into(),
                vec!["ghidra: not maintained".into()],
            ))
        };
        let reg = crate::policy::embedded_registry();
        let i = site_inputs(d.path(), &s, Some(&only_angr), &reg).unwrap();
        assert!(i.table.values().all(|m| !m.contains_key("ghidra")));
        assert_eq!(i.notes, ["ghidra: not maintained"]);
        let speed = serde_json::to_value(i.extras.speed.unwrap()).unwrap();
        assert!(speed["overall"]["decompile"]["angr"].is_object());
        assert!(speed["overall"]["decompile"].get("ghidra").is_none());
        // the summary's entries are "<tool> <variant>"
        let bound = serde_json::to_value(i.extras.boundaries.unwrap())
            .unwrap()
            .to_string();
        assert!(bound.contains("\"angr as-built\""));
        assert!(!bound.contains("ghidra"));
        let r5 = i.extras.r5.unwrap().unwrap();
        assert!(r5.tools.contains_key("angr") && !r5.tools.contains_key("ghidra"));
        // ghidra's boundary runs are not R5's either
        assert!(r5.capability.keys().all(|t| t != "ghidra"));
    }

    /// R5 reads the run's own outcome on every binary, also where another tool
    /// had no output and the decompile tables keep only the common units: a
    /// run never becomes "not measured" because of someone else's output.
    #[test]
    fn r5_reads_every_decompile_row_not_only_the_common_units() {
        let s = checked_in();
        let d = tempfile::tempdir().unwrap();
        let rows = two_units(&s);
        // ghidra has outputs for the first unit only
        work_dir(
            d.path(),
            &s,
            &rows,
            &[("angr", &rows), ("ghidra", &rows[..1])],
        );
        let reg = crate::policy::embedded_registry();
        let i = site_inputs(d.path(), &s, None, &reg).unwrap();
        // the decompile tables keep the common unit
        assert_eq!(i.left_out, 1);
        let r5 = serde_json::to_value(i.extras.r5.unwrap().unwrap()).unwrap();
        // angr's run on the unit ghidra has no output for is still its own
        assert_eq!(
            r5["tools"]["angr"]["modes"]["decompile"]["statuses"],
            serde_json::json!({"ok": 2})
        );
    }

    /// Measured tracks as the page shows them: the boundary table ranked by
    /// start F1 as on the leaderboard (ghidra finds more starts than angr here,
    /// so it comes first), R5 alphabetical (cost is not ranked), the capability
    /// matrix, the boundary track's scope, and the version of every tool the
    /// run started, a boundary-only one included.
    #[test]
    fn boundaries_are_ranked_r5_is_alphabetical_and_every_started_tool_has_its_version() {
        let s = checked_in();
        let d = tempfile::tempdir().unwrap();
        let rows = two_units(&s);
        work_dir(d.path(), &s, &rows, &[("angr", &rows), ("ghidra", &rows)]);
        bound_rows(
            d.path(),
            &s.rows[rows[0]],
            &[("angr", 2), ("ghidra", 9), ("radare2", 5)],
        );
        let reg = crate::policy::embedded_registry();
        let i = site_inputs(d.path(), &s, None, &reg).unwrap();
        let mut inf = info();
        inf.rerun = ["angr", "ghidra", "radare2"]
            .iter()
            .map(|t| {
                (
                    t.to_string(),
                    Rerun {
                        version: format!("{t} v1"),
                    },
                )
            })
            .collect();
        let files = site(
            &i.table,
            i.left_out,
            &i.notes,
            &s,
            &BTreeMap::new(),
            &inf,
            &i.extras,
        )
        .unwrap();
        let html = html_of(&files);
        let b = &html[html.find("<h2 id=boundaries>").unwrap()..html.find("<h2 id=cost>").unwrap()];
        assert!(b.contains("<th>rank</th>"));
        assert!(b.find("<td>ghidra</td>").unwrap() < b.find("<td>angr</td>").unwrap());
        assert!(b.contains("not run here, whatever this run named"));
        let r5 = &html[html.find("<h2 id=r5>").unwrap()..html.find("<h2 id=biases>").unwrap()];
        assert!(r5.find("<td>angr</td>").unwrap() < r5.find("<td>ghidra</td>").unwrap());
        assert!(r5.contains("Analysis tracks each tool declares"));
        assert!(html.contains("<code>radare2</code> radare2 v1"));
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert!(json["r5"]["tools"]["angr"].is_object());
        assert!(json["boundaries"].is_object());
    }

    /// The other tracks: boundaries with the leaderboard's rank column, cost
    /// per track and R5 alphabetically (cost is not ranked), a refused R5 says
    /// why, and a track the run did not measure says so instead of disappearing.
    #[test]
    fn the_other_tracks_are_shown_or_said_to_be_unmeasured() {
        let s = checked_in();
        let table = section_table(&s, &["alpha"], 8);
        let none = html_of(
            &site(
                &table,
                0,
                &[],
                &s,
                &BTreeMap::new(),
                &info(),
                &SiteExtras::default(),
            )
            .unwrap(),
        );
        for id in ["boundaries", "cost", "r5"] {
            let at = none.find(&format!("<h2 id={id}>")).unwrap();
            assert!(none[at..].contains("Not measured in this run."), "{id}");
        }
        let timing = |tool: &str, cpu: f64| -> crate::speed::Timing {
            serde_json::from_value(serde_json::json!({
                "tool": tool, "track": "decompile", "project": "p", "arch": "x86_64",
                "compiler": "gcc", "config": "O0", "binary": "b", "functions": 20,
                "calls": 1, "failed_calls": 0, "jobs": 1,
                "wall_s": cpu, "cpu_s": cpu, "max_rss_mb": 100.0
            }))
            .unwrap()
        };
        let x = SiteExtras {
            boundaries: Some(crate::boundaries::Summary::default()),
            speed: Some(crate::speed::summarize(&[
                timing("zulu", 1.0),
                timing("alpha", 9.0),
            ])),
            r5: Some(Err("a run was an infrastructure_error".into())),
        };
        let files = site(&table, 0, &[], &s, &BTreeMap::new(), &info(), &x).unwrap();
        let html = html_of(&files);
        let b = &html[html.find("<h2 id=boundaries>").unwrap()..html.find("<h2 id=cost>").unwrap()];
        assert!(b.contains("<th>rank</th>") && !b.contains("not a ranking"));
        let cost = &html[html.find("<h2 id=cost>").unwrap()..html.find("<h2 id=r5>").unwrap()];
        // alphabetical, not by cost: alpha (9 s) before zulu (1 s)
        assert!(cost.find("<td>alpha</td>").unwrap() < cost.find("<td>zulu</td>").unwrap());
        assert!(cost.contains("not comparable with the leaderboard"));
        assert!(html.contains("Not shown: a run was an infrastructure_error"));
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert!(json["speed"]["overall"]["decompile"]["alpha"].is_object());
        // the refusal's reason is kept in the data file too
        assert_eq!(
            json["r5"],
            serde_json::json!({"refused": "a run was an infrastructure_error"})
        );
        let none: serde_json::Value = serde_json::from_slice(
            &site(
                &table,
                0,
                &[],
                &s,
                &BTreeMap::new(),
                &info(),
                &SiteExtras::default(),
            )
            .unwrap()["results.json"],
        )
        .unwrap();
        assert!(none["r5"].is_null());
        for n in ["ko/index.html", "zh/index.html"] {
            let p = String::from_utf8(files[n].clone()).unwrap();
            assert_eq!(
                crate::report::cells::data(&p),
                crate::report::cells::data(&html),
                "{n}"
            );
        }
    }

    /// A registered tool the run did not start is named on the page with why,
    /// never silently absent; a tool said not to have run cannot have rows,
    /// and an unknown reason is refused.
    #[test]
    fn tools_not_run_are_named_with_their_reason() {
        let s = checked_in();
        let table = section_table(&s, &["alpha"], 8);
        let mut i = info();
        i.sweep = None;
        i.evaluate_run_dates.clear();
        // an info.json written before `not_run` existed still reads
        let mut old = serde_json::to_value(&i).unwrap();
        old.as_object_mut().unwrap().remove("not_run");
        let old: SiteInfo = serde_json::from_value(old).unwrap();
        let html = html_of(
            &site(
                &table,
                0,
                &[],
                &s,
                &BTreeMap::new(),
                &old,
                &SiteExtras::default(),
            )
            .unwrap(),
        );
        assert!(!html.contains("not on this page"));
        i.not_run = [
            ("slow".to_string(), NOT_RUN_SAMPLE_FALSE.to_string()),
            ("other".to_string(), NOT_RUN_NOT_NAMED.to_string()),
        ]
        .into();
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &i,
            &SiteExtras::default(),
        )
        .unwrap();
        let html = html_of(&files);
        assert!(html.contains(
            "Registered tools this run did not start: other (not named in this run's tool list); \
             slow (left out of the sample's default tool list by the registry"
        ));
        assert!(html.contains("not a result of the tool"));
        let ko = String::from_utf8(files["ko/index.html"].clone()).unwrap();
        assert!(
            ko.contains("이번 실행에서 실행하지 않은 등록된 도구")
                && ko.contains("도구의 결과가 아님")
        );
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert_eq!(json["info"]["not_run"]["slow"], NOT_RUN_SAMPLE_FALSE);
        let mut bad = i.clone();
        bad.not_run.insert("alpha".into(), NOT_RUN_NOT_NAMED.into());
        assert!(site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &bad,
            &SiteExtras::default()
        )
        .is_err());
        let mut bad = i.clone();
        bad.not_run.insert("x".into(), "too slow".into());
        assert!(site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &bad,
            &SiteExtras::default()
        )
        .is_err());
    }

    #[test]
    fn the_section_says_whose_ranking_it_is_and_separates_rerun_from_rescored_tools() {
        let s = checked_in();
        let table = section_table(&s, &["alpha", "zulu", "beta"], 8);
        let others: BTreeMap<_, _> = [
            ("zulu".to_string(), imported("1.2.3")),
            ("beta".to_string(), imported("9.9")),
        ]
        .into();
        let files = site(&table, 0, &[], &s, &others, &info(), &SiteExtras::default()).unwrap();
        let html = String::from_utf8(files["index.html"].clone()).unwrap();
        // the label, built from the sample's header
        assert!(html.contains(
            "Sample set (m1-sample-v1: 910 rows, 786 distinct functions, 48 builds) \u{2014} ranked on the sample, not M1's ranking"
        ));
        assert!(html.contains(BIAS_URL) && html.contains("../index.html"));
        // re-run tools and rescored tools are in different tables, in this order
        let rerun = html.find("id=rerun").unwrap();
        let rescored = html.find("id=rescored").unwrap();
        assert!(rerun < rescored);
        let rerun_section = &html[rerun..rescored];
        assert!(rerun_section.contains("<span class=tool-name translate=no>alpha</span>"));
        let rescored_section = &html[rescored..];
        let beta = rescored_section.find("translate=no>beta<").unwrap();
        let zulu = rescored_section.find("translate=no>zulu<").unwrap();
        assert!(beta < zulu);
        // the difference in address lists is stated
        assert!(html.contains("Not like for like"));
        assert!(html.contains("up to 300"));
        // provenance: versions, runs, dates, scorer, sample size, intervals
        for needle in [
            "24ecf5b2cff1",
            "1.2.3",
            "111 (2026-11-20)",
            "222 (2026-12-01 <span class=mute>(artifact file date)",
            "workflow run 999, 2026-12-03",
            "scorer-under-test",
            "abcdef012-555",
            "[",
            "8/8",
        ] {
            assert!(html.contains(needle), "page lacks {needle}");
        }
        // no Pareto chart and no gap pages (the page from the top bar's end
        // on); the only charts are the at-a-glance block's
        let body = html
            .split("</style>")
            .nth(1)
            .unwrap()
            .split_once("</header>")
            .unwrap()
            .1
            .split("<script>")
            .next()
            .unwrap();
        for banned in ["id=pareto", "gaps-", "summary.json"] {
            assert!(!body.to_lowercase().contains(banned), "page has {banned}");
        }
        // the only drawings: the glance charts, not the leaderboard's Pareto chart
        assert_eq!(
            body.matches("<svg").count(),
            body.matches("<svg class=glance-svg").count()
        );
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert!(json.get("not_a_ranking").is_none());
        assert_eq!(json["ranking"]["scope"], "sample");
        assert_eq!(json["tools"][0]["tool"], "alpha");
        assert_eq!(json["tools"][0]["kind"], "rerun");
        assert_eq!(json["tools"][1]["kind"], "rescored");
        let marker: serde_json::Value = serde_json::from_slice(&files[MARKER]).unwrap();
        assert_eq!(marker["sample"], true);
        // deterministic
        assert_eq!(
            files,
            site(&table, 0, &[], &s, &others, &info(), &SiteExtras::default()).unwrap()
        );
    }

    /// `t`'s GED on every row of `table`, raised by `by`.
    fn raise_ged(table: &mut Table, t: &str, by: f64) {
        for m in table.values_mut() {
            let r = m.get_mut(t).unwrap();
            let mut v = serde_json::to_value(&*r).unwrap();
            let g = v["ged"]["value"].as_f64().unwrap() + by;
            v["ged"]["value"] = serde_json::json!(g);
            *r = serde_json::from_value(v).unwrap();
        }
    }

    /// The tools run on the sample are ranked as on the leaderboard (mean GED
    /// over the rows each scored, lower first), not alphabetically; a tool
    /// rescored from sweep outputs is not like for like and gets no rank, even
    /// with the lowest distance on the page.
    #[test]
    fn tools_run_on_the_sample_are_ranked_and_rescored_tools_are_not() {
        let s = checked_in();
        let mut table = section_table(&s, &["alpha", "mid", "zulu", "beta"], 8);
        raise_ged(&mut table, "alpha", 6.0);
        raise_ged(&mut table, "mid", 3.0);
        let others: BTreeMap<_, _> = [("beta".to_string(), imported("9.9"))].into();
        let mut i = info();
        for t in ["mid", "zulu"] {
            i.rerun.insert(
                t.into(),
                Rerun {
                    version: format!("{t} 1"),
                },
            );
        }
        let files = site(&table, 0, &[], &s, &others, &i, &SiteExtras::default()).unwrap();
        let html = html_of(&files);
        let rerun =
            &html[html.find("<h2 id=rerun>").unwrap()..html.find("<h2 id=rescored>").unwrap()];
        assert!(rerun.contains("<thead><tr><th scope=col>rank</th><th scope=col>tool</th>"));
        for (k, t) in [(1, "zulu"), (2, "mid"), (3, "alpha")] {
            assert!(ranked_row(rerun, k, t), "{t}");
        }
        let rescored =
            &html[html.find("<h2 id=rescored>").unwrap()..html.find("<h2 id=metrics>").unwrap()];
        assert!(
            rescored.contains("<tr><td class=tool-cell>")
                && !rescored.contains("<th scope=col>rank</th>")
        );
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        let rank = |t: &str| {
            json["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["tool"] == t)
                .unwrap()["rank"]
                .clone()
        };
        assert_eq!(
            [rank("zulu"), rank("mid"), rank("alpha"), rank("beta")],
            [1.into(), 2.into(), 3.into(), serde_json::Value::Null]
        );
        assert_eq!(json["ranking"]["scope"], "sample");
        // the same ranks in every language
        for n in ["ko/index.html", "zh/index.html"] {
            let p = String::from_utf8(files[n].clone()).unwrap();
            assert!(ranked_row(&p, 1, "zulu"), "{n}");
        }
    }

    /// The tools run on the sample are ranked on the common rows too: the page
    /// keeps the leaderboard's order and puts the common-rows order behind
    /// the toggle, and results.json records both ranks. `mid` fails every
    /// row where the others are far from the source, so it ranks first over
    /// the rows it scored and second over the rows every tool scored.
    #[test]
    fn the_sample_is_ranked_on_common_rows_too() {
        let s = checked_in();
        let mut table = section_table(&s, &["alpha", "mid", "zulu"], 8);
        raise_ged(&mut table, "alpha", 6.0);
        raise_ged(&mut table, "mid", 1.0);
        for m in table.values_mut() {
            let r = m.get_mut("mid").unwrap();
            if r.scored_ged() == Some(4.0) {
                r.outcome = crate::rows::Outcome::NoOutput;
            }
        }
        let mut i = info();
        for t in ["mid", "zulu"] {
            i.rerun.insert(
                t.into(),
                Rerun {
                    version: format!("{t} 1"),
                },
            );
        }
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &i,
            &SiteExtras::default(),
        )
        .unwrap();
        let html = html_of(&files);
        let rerun =
            &html[html.find("<h2 id=rerun>").unwrap()..html.find("<h2 id=rescored>").unwrap()];
        let toggle = rerun.find("data-basis-toggle").unwrap();
        let scored = rerun.find("<div data-basis=scored>").unwrap();
        let common = rerun.find("<div data-basis=common hidden>").unwrap();
        assert!(toggle < scored && scored < common);
        let (sv, cv) = (&rerun[scored..common], &rerun[common..]);
        assert!(
            ranked_row(sv, 1, "mid") && ranked_row(sv, 2, "zulu") && ranked_row(sv, 3, "alpha"),
            "{sv}"
        );
        assert!(
            ranked_row(cv, 1, "zulu") && ranked_row(cv, 2, "mid") && ranked_row(cv, 3, "alpha"),
            "{cv}"
        );
        // the glance block switches with it
        let block = &html[html.find("<section class=glance-block").unwrap()..];
        assert!(block[..block.find("</section>").unwrap()].contains("data-basis-toggle"));
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        let field = |t: &str, f: &str| {
            json["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|x| x["tool"] == t)
                .unwrap()[f]
                .clone()
        };
        assert_eq!(
            [
                field("mid", "rank"),
                field("mid", "rank_common"),
                field("zulu", "rank_common")
            ],
            [1, 2, 1].map(serde_json::Value::from)
        );
        assert_eq!(
            field("zulu", "rank_common_overlaps"),
            serde_json::Value::Bool(false)
        );
        assert_eq!(json["ranking"]["common"]["rows"], json["common_rows"]);
    }

    /// The sample page has the three-metric block after the glance block, with
    /// the tools run on the sample only and no 3D script.
    #[test]
    fn the_sample_page_has_the_metric_facets_after_the_glance_block() {
        let s = checked_in();
        let table = section_table(&s, &["alpha"], 8);
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &info(),
            &SiteExtras::default(),
        )
        .unwrap();
        let html = html_of(&files);
        let glance = html.find("<section class=glance-block").unwrap();
        let block = html.find("<section class=metric-facets-block").unwrap();
        assert!(glance < block && block < html.find("<h2 id=rerun>").unwrap());
        assert!(html[block..].contains("<span class=tool-name translate=no>alpha</span>"));
        assert!(!html.contains("scatter3d"));
    }

    /// The every-metric section draws the table's other columns as charts,
    /// for the tools run on the sample, above its table.
    #[test]
    fn the_metrics_section_has_its_charts_above_the_table() {
        let s = checked_in();
        let table = section_table(&s, &["alpha"], 8);
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &info(),
            &SiteExtras::default(),
        )
        .unwrap();
        let html = html_of(&files);
        let m = &html[html.find("<h2 id=metrics>").unwrap()..html.find("<h2 id=biases>").unwrap()];
        let chart = m.find("id=glance-aux-union>").unwrap();
        assert!(chart < m.find("<table").unwrap(), "{m}");
    }

    /// The page leads with the at-a-glance block, before the tables and right
    /// after the stat cards, with the tools run on the sample, each chart best
    /// first, and no rescored tool; the section nav points to it.
    #[test]
    fn glance_block_comes_first_and_follows_the_page_order() {
        let s = checked_in();
        let mut table = section_table(&s, &["alpha", "mid", "zulu", "beta"], 8);
        raise_ged(&mut table, "alpha", 6.0);
        raise_ged(&mut table, "mid", 3.0);
        let others: BTreeMap<_, _> = [("beta".to_string(), imported("9.9"))].into();
        let mut i = info();
        for t in ["mid", "zulu"] {
            i.rerun.insert(
                t.into(),
                Rerun {
                    version: format!("{t} 1"),
                },
            );
        }
        let files = site(&table, 0, &[], &s, &others, &i, &SiteExtras::default()).unwrap();
        let html = html_of(&files);
        let block = html.find("<section class=glance-block").unwrap();
        assert!(html.find("<div class=stats>").unwrap() < block);
        assert!(block < html.find("class=statusline").unwrap());
        assert!(block < html.find("<h2 id=rerun>").unwrap());
        let end = block + html[block..].find("</section>").unwrap();
        let glance = &html[block..end];
        // the default view's panels, each best first; the common-rows GED
        // panel behind the toggle has the same tools
        let (common, figures): (Vec<&str>, Vec<&str>) = glance
            .split("<figure")
            .skip(1)
            .partition(|f| f.starts_with(" class=glance-panel data-basis=common hidden"));
        assert_eq!((figures.len(), common.len()), (3, 1));
        assert!(common[0].contains(">zulu<") && !common[0].contains(">beta<"));
        // only the ranked tools: a rescored one is not like for like and
        // stays in its own table
        for f in &figures {
            assert!(f.contains(">zulu<") && !f.contains(">beta<"));
        }
        // mean GED, lower first: the rank order
        let ged = figures
            .iter()
            .find(|f| f.contains("id=glance-mean-ged>"))
            .unwrap();
        let at = |t: &str| ged.find(&format!(">{t}<")).unwrap();
        assert!(at("zulu") < at("mid") && at("mid") < at("alpha"));
        // the chips: run, commit, scorer, tool count
        for chip in [
            "999",
            "2026-12-03",
            "fedcba987",
            "scorer-under-test",
            "4 tools",
        ] {
            assert!(glance.contains(chip), "{chip}");
        }
        assert!(
            html.contains("aria-label=\"Sections of this page\"><a href=#glance-h>At a glance</a>")
        );
    }

    /// The block says in every language whose order it is and what n/a means.
    #[test]
    fn glance_says_whose_ranking_it_is() {
        let s = checked_in();
        let table = section_table(&s, &["alpha"], 8);
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &info(),
            &SiteExtras::default(),
        )
        .unwrap();
        for (n, l) in [
            ("index.html", Lang::En),
            ("ko/index.html", Lang::Ko),
            ("zh/index.html", Lang::Zh),
        ] {
            let p = String::from_utf8(files[n].clone()).unwrap();
            assert!(p.contains(crate::i18n::glance::P_SAMPLE.get(l)), "{n}");
            assert!(
                p.contains(&format!(
                    "<h2 id=glance-h>{}</h2>",
                    crate::i18n::glance::H.get(l)
                )),
                "{n}"
            );
        }
    }

    /// Every metric family the rows carry is on the page, from the
    /// leaderboard's renderers in the leaderboard's order (perfect rate, then
    /// name), without links to gap pages or Δ columns, recompilation shown as
    /// not measured, and the same counts in results.json.
    #[test]
    fn the_section_shows_every_metric_in_the_leaderboards_order() {
        let s = checked_in();
        let mut table = section_table(&s, &["zulu", "alpha"], 8);
        // alpha has type evidence on its first row and gets its types right
        let first = table.keys().next().unwrap().clone();
        let r = table.get_mut(&first).unwrap().get_mut("alpha").unwrap();
        let mut v = serde_json::to_value(&*r).unwrap();
        v["types"] = serde_json::json!({
            "params_truth": 1, "params_output": 1, "params_right": 1,
            "return_right": true, "return_reported": true, "return_truth": true,
            "locals_truth": 0, "locals_output": 0, "locals_matched": 0,
            "slots_truth": 0, "perfect": true
        });
        *r = serde_json::from_value(v).unwrap();
        let mut i = info();
        i.rerun.insert(
            "zulu".into(),
            Rerun {
                version: "z1".into(),
            },
        );
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &i,
            &SiteExtras::default(),
        )
        .unwrap();
        let html = String::from_utf8(files["index.html"].clone()).unwrap();
        let metrics =
            &html[html.find("<h2 id=metrics>").unwrap()..html.find("<h2 id=biases>").unwrap()];
        for needle in [
            "types perfect",
            "locals coverage",
            "strict",
            "Union",
            "<h2 id=recovery>",
            "constants recall",
            "return type",
            "<h2 id=breakdowns>",
            "By architecture",
            "By optimization",
            "not measured on the sample yet",
        ] {
            assert!(metrics.contains(needle), "metrics section lacks {needle}");
        }
        // equal perfect rates: by name; nothing links to a gap page
        assert!(metrics.find("<td>alpha</td>").unwrap() < metrics.find("<td>zulu</td>").unwrap());
        for banned in ["<th>rank</th>", "gaps-", "Δ", "summary.json"] {
            assert!(!metrics.contains(banned), "metrics section has {banned}");
        }
        // recompilation was not measured: its cells are "-", never a rate
        assert!(metrics.contains("<td>-</td><td>-</td>"));
        // results.json carries the same counts
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        let alpha = &json["tools"][0];
        assert_eq!(alpha["tool"], "alpha");
        assert_eq!(alpha["metrics"]["types_perfect"], 1);
        assert_eq!(json["tools"][1]["metrics"]["types_perfect"], 0);
        assert_eq!(alpha["metrics"]["recompile_rows"], 0);
        assert!(alpha["metrics"]["recovery"].is_object());
        // the same in every language, cell for cell
        let page = |n: &str| String::from_utf8(files[n].clone()).unwrap();
        for n in ["ko/index.html", "zh/index.html"] {
            let p = page(n);
            assert!(
                p.contains("<h2 id=metrics>") && p.contains("<h2 id=breakdowns>"),
                "{n}"
            );
            assert_eq!(
                crate::report::cells::data(&p),
                crate::report::cells::data(&html),
                "{n}"
            );
        }
        assert_eq!(
            files,
            site(
                &table,
                0,
                &[],
                &s,
                &BTreeMap::new(),
                &i,
                &SiteExtras::default()
            )
            .unwrap()
        );
    }

    /// The section in Korean and Chinese: the same cells as the English page,
    /// published at ko/sample/ and zh/sample/ (`SECTION_DIR`), linking to the
    /// one results.json and saying "not M1's ranking" in its own words.
    #[test]
    fn the_section_is_the_same_in_every_language() {
        let s = checked_in();
        let table = section_table(&s, &["alpha", "zulu", "beta"], 8);
        let others: BTreeMap<_, _> = [
            ("zulu".to_string(), imported("1.2.3")),
            ("beta".to_string(), imported("9.9")),
        ]
        .into();
        let files = site(
            &table,
            2,
            &["policy note".into()],
            &s,
            &others,
            &info(),
            &SiteExtras::default(),
        )
        .unwrap();
        let mut names: Vec<&str> = files.keys().map(|k| k.as_str()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                MARKER,
                "about.html",
                "index.html",
                "ko/about.html",
                "ko/index.html",
                "ko/summary.html",
                "ko/summary.md",
                "results.json",
                "summary.html",
                "summary.md",
                "zh/about.html",
                "zh/index.html",
                "zh/summary.html",
                "zh/summary.md"
            ]
        );
        let page = |n: &str| String::from_utf8(files[n].clone()).unwrap();
        let en = page("index.html");
        let data = crate::report::cells::data(&en);
        assert!(data.len() > 20, "{}", data.len());
        for (n, tag, words) in [
            ("ko/index.html", "ko", "M1의 순위가 아닙니다"),
            ("zh/index.html", "zh-Hans", "不是 M1 的排名"),
        ] {
            let p = page(n);
            assert_eq!(crate::report::cells::data(&p), data, "{n}");
            assert_eq!(
                crate::report::cells::label_numbers(&p),
                crate::report::cells::label_numbers(&en),
                "{n}"
            );
            assert!(
                p.contains(&format!("<html lang={tag}>")) && p.contains(words),
                "{n}"
            );
            assert!(p.contains("href=\"../../sample/results.json\""), "{n}");
            // the English notation inside the cells is explained in the page's language
            assert!(
                p.contains(tx::NOTATION.get(if tag == "ko" { Lang::Ko } else { Lang::Zh })),
                "{n}"
            );
            assert!(
                p.contains("href=\"../../sample/index.html\" hreflang=en"),
                "{n}"
            );
            // the official leaderboard of the same language, one level up
            assert!(p.contains("<a href=\"../index.html\">"), "{n}");
        }
        assert!(en.contains("href=\"../ko/sample/index.html\" hreflang=ko"));
        assert!(en.contains("href=\"results.json\""));
        // the JSON keeps the English label: it is data, not a page
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert_eq!(json["label"], banner(&s));
    }

    /// The text that explains the ranking is on the section's about page, in
    /// every language; the caveats stay on the dashboard. The summary to copy
    /// says what the sample is not, ranks only the tools run on it, names the
    /// rescored ones and the rows left out, and carries the run's provenance.
    #[test]
    fn the_section_has_an_about_page_and_a_summary_to_copy() {
        let s = checked_in();
        let table = section_table(&s, &["alpha", "zulu"], 8);
        let others: BTreeMap<_, _> = [("zulu".to_string(), imported("1.2.3"))].into();
        let files = site(&table, 2, &[], &s, &others, &info(), &SiteExtras::default()).unwrap();
        let page = |n: &str| String::from_utf8(files[n].clone()).unwrap();
        for (dir, l) in [("", Lang::En), ("ko/", Lang::Ko), ("zh/", Lang::Zh)] {
            let index = page(&format!("{dir}index.html"));
            let about = page(&format!("{dir}about.html"));
            assert!(!index.contains(tx::RERUN_P.get(l)) && about.contains(tx::RERUN_P.get(l)));
            assert!(
                index.contains("href=\"about.html#rerun\"") && index.contains("href=summary.html")
            );
            assert!(about.contains("<a href=\"index.html#rerun\">"));
            // the caveats do not move
            assert!(index.contains(crate::i18n::glance::P_SAMPLE.get(l)));
            assert!(index.contains(tx::NOTATION.get(l)));
            let md = page(&format!("{dir}summary.md"));
            assert!(md.contains(tx::STATUS.get(l)), "{md}");
            assert!(page(&format!("{dir}summary.html")).contains(&crate::report::esc(&md)));
        }
        let md = page("summary.md");
        assert!(
            md.contains("| 1 | alpha | 1.5 | 8/8 | 1 | 1.5 | 50.0% |"),
            "{md}"
        );
        assert!(!md.contains("| zulu |"), "{md}");
        assert!(md.contains("not ranked: zulu."), "{md}");
        assert!(
            md.contains("**Partial.**") || md.contains("Partial."),
            "{md}"
        );
        assert!(
            md.contains("scorer-under-test") && md.contains("999 (2026-12-03)"),
            "{md}"
        );
        assert!(md.contains("\n  - alpha: 24ecf5b2cff1\n"), "{md}");
    }

    /// The page wears the leaderboard's layout (the landing page's nav, stat
    /// cards first, a status line, callouts, tables with column headers) and
    /// still says every caveat: a ranking on the sample only, not M1's
    /// numbers, nothing enters the official table, rescored rows are not like
    /// for like and not ranked, and how to read the cells.
    #[test]
    fn the_section_has_the_leaderboard_layout_and_keeps_every_caveat() {
        let s = checked_in();
        let table = section_table(&s, &["alpha", "zulu"], 8);
        let others: BTreeMap<_, _> = [("zulu".to_string(), imported("1.2.3"))].into();
        let files = site(&table, 0, &[], &s, &others, &info(), &SiteExtras::default()).unwrap();
        let html = String::from_utf8(files["index.html"].clone()).unwrap();
        // the landing page's primary nav, this section current
        for link in [
            "<a href=\"../index.html\">Leaderboard</a>",
            "<a href=\"../index.html#corpus\">Corpus</a>",
            "<a href=\"../index.html#methodology\">Methodology</a>",
            "<a href=\"index.html\" aria-current=page>Sample set</a>",
        ] {
            assert!(html.contains(link), "nav lacks {link}");
        }
        let at = |needle: &str| {
            html.find(needle)
                .unwrap_or_else(|| panic!("page lacks {needle}"))
        };
        // a short heading that says whose ranking it is, the rule beside it
        assert!(html
            .contains("<h1 id=sample-label>Sample set <span class=tag>sample ranking</span></h1>"));
        assert!(html.contains("<span class=rule>m1-sample-v1</span>"));
        // heading, stat cards, status line, then the callout
        assert!(at("id=sample-label") < at("<div class=stats>"));
        assert!(at("<div class=stats>") < at("class=statusline"));
        assert!(at("class=statusline") < at("A ranking on the sample, not the leaderboard."));
        assert!(at("class=section-nav") < at("id=rerun"));
        // the tables have column headers; the tool cell carries its badge and
        // concise version, not a separate hash-filled version column
        assert!(html.contains(
            "<thead><tr><th scope=col>rank</th><th scope=col>tool</th><th scope=col>scored / rows</th>"
        ));
        assert!(html.contains(
            "<span class=tool-badge data-tone=gray aria-hidden=true translate=no>AL</span>"
        ));
        assert!(html.contains("<span class=tool-version translate=no>24ecf5b2c</span>"));
        // three-metric view, run on the sample (in both rank views), rescored,
        // size bands (provenance is a key/value table)
        assert_eq!(html.matches("<thead>").count(), 5);
        // every caveat, in callouts
        for caveat in [
            "ranked on the sample, not M1's ranking",
            "Tools rescored from sweep outputs are not like for like and are listed unranked.",
            "the sample's numbers are not M1's",
            "Nothing here enters the official table, its ranking or its Pareto chart.",
            "Rows are chosen without any tool's output or score, but not to resemble M1",
            "<div class=note role=note><p><b>Not like for like with the table above, and not ranked.</b>",
            "up to 300",
            "never read them as an estimate of M1",
            "Compare tools on the same rows, or one tool against its own earlier run.",
            "<details class=note id=notation><summary>How to read the table cells</summary>",
        ] {
            assert!(html.contains(caveat), "page lacks {caveat}");
        }
        assert!(html.contains(tx::NOTATION.get(Lang::En)));
        for (n, words) in [
            (
                "ko/index.html",
                ["샘플 순위", "순위 없이", "M1의 수치가 아닙니다"],
            ),
            (
                "zh/index.html",
                ["样本排名", "不参与排名", "不是 M1 的数字"],
            ),
        ] {
            let p = String::from_utf8(files[n].clone()).unwrap();
            for w in words {
                assert!(p.contains(w), "{n} lacks {w}");
            }
            assert!(p.contains("../index.html#corpus") && p.contains("class=statusline"));
        }
    }

    #[test]
    fn a_tool_without_provenance_is_refused_not_guessed() {
        let s = checked_in();
        let table = section_table(&s, &["alpha", "mystery"], 4);
        let err = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &info(),
            &SiteExtras::default(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("mystery"), "{err}");
        // a tool that is both run and imported is ambiguous
        let both: BTreeMap<_, _> = [("alpha".to_string(), imported("1"))].into();
        let table = section_table(&s, &["alpha"], 4);
        assert!(site(&table, 0, &[], &s, &both, &info(), &SiteExtras::default()).is_err());
    }

    #[test]
    fn sample_table_hides_digests_and_shows_tool_badges() {
        let s = checked_in();
        let table = section_table(&s, &["ghidra", "fission"], 4);
        let mut i = info();
        i.rerun = [
            (
                "ghidra".to_string(),
                Rerun {
                    version: "ghidra ghidra_12.2_PUBLIC sha256:2c2cd776db3c1f6a097ba418922378ac3649cadd5e844a6f5f088ae628a7be67".into(),
                },
            ),
            (
                "fission".to_string(),
                Rerun {
                    version: "fission cdd2764e4f99ec715188f23d609c14123b935066".into(),
                },
            ),
        ]
        .into();
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &i,
            &SiteExtras::default(),
        )
        .unwrap();
        let html = html_of(&files);
        let rerun =
            &html[html.find("<h2 id=rerun>").unwrap()..html.find("<h2 id=rescored>").unwrap()];
        assert!(!rerun.contains("sha256:"), "{rerun}");
        assert!(rerun.contains("tool-badge data-tool=\"ghidra\""), "{rerun}");
        assert!(
            rerun.contains("tool-badge data-tool=\"fission\""),
            "{rerun}"
        );
        assert!(rerun.contains(">12.2 PUBLIC</span>"), "{rerun}");
        assert!(rerun.contains(">cdd2764e4</span>"), "{rerun}");
        assert!(!rerun.contains("workflow run 999"), "{rerun}");
        assert!(
            rerun.contains("<span class=tool-name translate=no>ghidra</span>"),
            "{rerun}"
        );
        // the full provenance stays on the page below the tables
        assert!(html.contains("workflow run 999"));
        assert!(html.contains("2c2cd776db3c1f6a097ba418922378ac3649cadd5e844a6f5f088ae628a7be67"));
    }

    #[test]
    fn table_versions_drop_digests_and_shorten_commits() {
        assert_eq!(
            short_version("borer", "borer v0.3.2 sha256:ecd288194cdc541a5d068658dd2663fa0f019da566870109d25bff08facdcc76"),
            "v0.3.2"
        );
        assert_eq!(
            short_version(
                "fission",
                "fission cdd2764e4f99ec715188f23d609c14123b935066"
            ),
            "cdd2764e4"
        );
        assert_eq!(
            short_version("ghidra", "ghidra ghidra_12.2_PUBLIC sha256:2c2cd776db3c1f6a097ba418922378ac3649cadd5e844a6f5f088ae628a7be67"),
            "12.2 PUBLIC"
        );
        assert_eq!(
            short_version("r2dec", "r2dec 6.2.0 sha256:3bca1319f3cd4e60050c2bdc62061cae2739e8bc85f654eecb26f4e374837559 radare2 6.2.6 sha256:0dddf90e217e38a6a658881b9ec7e217198487c75b7f82a332b3cbd30834636f"),
            "6.2.0 radare2 6.2.6"
        );
    }

    #[test]
    fn the_tool_set_records_required_evaluated_missing_and_exclusion_reasons() {
        let reg: BTreeMap<String, crate::policy::ToolInfo> = serde_json::from_str(
            r#"{
                "alpha": {"repo": "o/a"},
                "beta": {"repo": "o/b"},
                "zulu": {"repo": "o/z"},
                "old": {"repo": "o/o", "sample": false},
                "analysis": {"repo": "o/x", "decompile": false},
                "both": {"repo": "o/m", "sample": false, "decompile": false},
                "llm": {"repo": "o/l", "llm": true}
            }"#,
        )
        .unwrap();
        let all: BTreeSet<String> = ["alpha", "beta", "zulu"].map(String::from).into();
        let ts = tool_set(&all, &reg);
        assert!(ts.complete);
        assert_eq!(ts.required, ["alpha", "beta", "zulu"]);
        assert_eq!(ts.evaluated, ["alpha", "beta", "zulu"]);
        assert!(ts.missing.is_empty());
        assert_eq!(
            ts.excluded["old"],
            "excluded from the sample (sample: false)"
        );
        assert_eq!(
            ts.excluded["analysis"],
            "has no decompilation rows (decompile: false)"
        );
        assert_eq!(
            ts.excluded["both"],
            "has no decompilation rows (decompile: false); excluded from the sample (sample: false)"
        );
        assert_eq!(ts.excluded["llm"], "LLM-based, not in the sample");

        let partial: BTreeSet<String> = ["alpha"].map(String::from).into();
        let ts = tool_set(&partial, &reg);
        assert!(!ts.complete);
        assert_eq!(ts.evaluated, ["alpha"]);
        assert_eq!(ts.missing, ["beta", "zulu"]);

        // the embedded registry is the default evaluation the Python gate checks
        let reg = crate::policy::embedded_registry();
        let ts = tool_set(&BTreeSet::new(), &reg);
        assert_eq!(
            ts.required,
            [
                "angr",
                "borer",
                "fission",
                "ghidra",
                "ghidra-rs",
                "kuna",
                "r2dec",
                "r2sleigh",
                "unlace",
                "zword"
            ]
        );
        let expected: BTreeMap<String, String> = [
            ("b2r2", "has no decompilation rows (decompile: false)"),
            ("manifold", "has no decompilation rows (decompile: false)"),
            ("radare2", "has no decompilation rows (decompile: false)"),
            ("reko", "has no decompilation rows (decompile: false)"),
            ("revng", "excluded from the sample (sample: false)"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        assert_eq!(ts.excluded, expected);
    }

    #[test]
    fn the_section_json_records_the_tool_set_checked_before_publication() {
        let s = checked_in();
        let reg: BTreeMap<String, crate::policy::ToolInfo> = serde_json::from_str(
            r#"{
                "alpha": {"repo": "o/a"},
                "beta": {"repo": "o/b"},
                "zulu": {"repo": "o/z"},
                "old": {"repo": "o/o", "sample": false}
            }"#,
        )
        .unwrap();
        let table = section_table(&s, &["alpha", "beta", "zulu"], 6);
        let others: BTreeMap<_, _> = [
            ("zulu".to_string(), imported("1.2.3")),
            ("beta".to_string(), imported("9.9")),
        ]
        .into();
        let mut info = info();
        info.others.status = "complete".into();
        let files = site_with_registry(
            &table,
            0,
            &[],
            &s,
            &others,
            &info,
            &SiteExtras::default(),
            &reg,
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert_eq!(json["tool_set"]["complete"], true);
        assert_eq!(
            json["tool_set"]["required"],
            serde_json::json!(["alpha", "beta", "zulu"])
        );
        assert_eq!(
            json["tool_set"]["evaluated"],
            serde_json::json!(["alpha", "beta", "zulu"])
        );
        assert_eq!(json["tool_set"]["missing"], serde_json::json!([]));
        assert_eq!(
            json["tool_set"]["excluded"]["old"],
            "excluded from the sample (sample: false)"
        );

        let partial = section_table(&s, &["alpha"], 6);
        let mut partial_info = info;
        partial_info.others.status = "none".into();
        let files = site_with_registry(
            &partial,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &partial_info,
            &SiteExtras::default(),
            &reg,
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert_eq!(json["tool_set"]["complete"], false);
        assert_eq!(json["tool_set"]["evaluated"], serde_json::json!(["alpha"]));
        assert_eq!(
            json["tool_set"]["missing"],
            serde_json::json!(["beta", "zulu"])
        );
    }

    #[test]
    fn sample_data_is_refused_by_the_official_report_input() {
        let d = tempfile::tempdir().unwrap();
        let work = d.path().join("sample-run");
        let rows = work.join("rows");
        std::fs::create_dir_all(&rows).unwrap();
        std::fs::write(rows.join("a.jsonl"), "{}\n").unwrap();
        // no marker: nothing to refuse
        refuse_sample_input(&rows).unwrap();
        // the marker `sample run` leaves next to rows/
        std::fs::write(work.join(MARKER), "{\"sample\":true}").unwrap();
        let e = refuse_sample_input(&rows).unwrap_err().to_string();
        assert!(e.contains("never part of the official report"), "{e}");
        assert!(refuse_sample_input(&work).is_err());
        // a marker below the directory, as in the downloaded section
        let site_dir = d.path().join("dl");
        std::fs::create_dir_all(site_dir.join("x")).unwrap();
        refuse_sample_input(&site_dir).unwrap();
        std::fs::write(site_dir.join("x").join(MARKER), "{}").unwrap();
        assert!(refuse_sample_input(&site_dir).is_err());
        // a provenance that says sample
        let prov = d.path().join("prov");
        std::fs::create_dir_all(&prov).unwrap();
        std::fs::write(prov.join("provenance.json"), "{\"sample\":false}").unwrap();
        refuse_sample_input(&prov).unwrap();
        std::fs::write(prov.join("provenance.json"), "{\"sample\":true}").unwrap();
        assert!(refuse_sample_input(&prov).is_err());
    }

    fn html_of(files: &BTreeMap<String, Vec<u8>>) -> String {
        let html = String::from_utf8(files["index.html"].clone()).unwrap();
        html.split("</style>")
            .nth(1)
            .unwrap()
            .split("<script>")
            .next()
            .unwrap()
            .to_string()
    }

    #[test]
    fn a_fission_only_page_says_plainly_why_there_are_no_other_tools() {
        let s = checked_in();
        let table = section_table(&s, &["alpha"], 6);
        let mut i = info();
        i.sweep = None;
        i.evaluate_run_dates.clear();
        i.others = OthersStatus {
            status: "none".into(),
            reason:
                "fetching the sweep's outputs failed: HTTP 503 Egress is over the account limit"
                    .into(),
            ..Default::default()
        };
        let files = site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &i,
            &SiteExtras::default(),
        )
        .unwrap();
        let body = html_of(&files);
        assert!(
            body.contains("No other tools&#39;")
                || body.contains("No other tools' outputs were available")
        );
        assert!(body.contains("Egress is over the account limit"));
        assert!(body.contains("only the tools run on the sample"));
        assert!(body.contains("No sweep outputs were imported"));
        assert!(body.contains("id=rerun") && body.contains("<td>alpha</td>"));
        // with no rescored tool there is nothing for the like-for-like caveat
        // to qualify: the section says it is empty instead
        assert!(!body.contains("Not like for like"));
        assert!(body.contains("<div class=empty><p><b>No sweep outputs were imported"));
        // the sweeps passed over are listed, collapsed beside the reason
        i.others.skipped = vec![
            "s1-1 (not every evaluate run succeeded)".into(),
            "s2-2 (x)".into(),
        ];
        let body = html_of(
            &site(
                &table,
                0,
                &[],
                &s,
                &BTreeMap::new(),
                &i,
                &SiteExtras::default(),
            )
            .unwrap(),
        );
        assert!(body.contains(
            "<details><summary>2 newer sweeps passed over</summary><ul><li>s1-1 (not every evaluate run succeeded)</li><li>s2-2 (x)</li></ul></details>"
        ));
        assert!(body.find("class=callouts").unwrap() < body.find("2 newer sweeps").unwrap());
        let json: serde_json::Value = serde_json::from_slice(&files["results.json"]).unwrap();
        assert_eq!(json["info"]["others"]["status"], "none");
        assert_eq!(json["tools"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_partial_sweep_is_labelled_with_the_missing_runs() {
        let s = checked_in();
        let table = section_table(&s, &["alpha", "zulu"], 6);
        let others: BTreeMap<_, _> = [("zulu".to_string(), imported("1.2.3"))].into();
        let mut i = info();
        i.others = OthersStatus {
            status: "partial".into(),
            missing: vec![
                "armv7 decompile (run 7, failure)".into(),
                "armv7 boundaries (run 8, cancelled)".into(),
            ],
            ..Default::default()
        };
        let body = html_of(&site(&table, 0, &[], &s, &others, &i, &SiteExtras::default()).unwrap());
        assert!(body.contains("PARTIAL sweep"));
        assert!(body.contains("armv7 decompile (run 7, failure)"));
        assert!(body.contains("armv7 boundaries (run 8, cancelled)"));
        assert!(body.contains("abcdef012-555"));
        // a complete sweep carries no such label
        i.others.status = "complete".into();
        i.others.missing.clear();
        assert!(
            !html_of(&site(&table, 0, &[], &s, &others, &i, &SiteExtras::default()).unwrap())
                .contains("PARTIAL sweep")
        );
    }

    #[test]
    fn the_status_of_the_other_tools_must_agree_with_what_was_imported() {
        let s = checked_in();
        let table = section_table(&s, &["alpha", "zulu"], 4);
        let others: BTreeMap<_, _> = [("zulu".to_string(), imported("1"))].into();
        let mut i = info();
        i.others.status = "none".into();
        assert!(site(&table, 0, &[], &s, &others, &i, &SiteExtras::default()).is_err());
        let table = section_table(&s, &["alpha"], 4);
        i.others.status = "complete".into();
        assert!(site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &i,
            &SiteExtras::default()
        )
        .is_err());
        i.others.status = "bogus".into();
        assert!(site(
            &table,
            0,
            &[],
            &s,
            &BTreeMap::new(),
            &i,
            &SiteExtras::default()
        )
        .is_err());
    }

    // ---- rotating sample and holdout (sample_rotation) -----------------------

    use crate::sample_rotation as rot;

    /// 4 builds x 3 projects, two eligible binaries each: the pinned draw takes
    /// the larger, a derived draw has the other to take.
    fn two_binaries(dir: &Path) {
        corpus_of(
            dir,
            &[
                ("x86_64", "gcc-O0"),
                ("x86_64", "clang-O2"),
                ("aarch64", "gcc-O0"),
                ("aarch64", "clang-O2"),
            ],
            &["a__a", "b__b", "c__c"],
            &[("big", 90), ("big2", 80), ("tiny", 0)],
        );
    }

    fn inputs(dir: &Path) -> Inputs<'_> {
        Inputs {
            root: dir,
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: None,
        }
    }

    fn salt(c: char) -> String {
        c.to_string().repeat(rot::MIN_SALT_BYTES)
    }

    #[test]
    fn a_rotating_sample_is_apart_from_the_pinned_one_by_binary_and_by_function() {
        let d = tempfile::tempdir().unwrap();
        two_binaries(d.path());
        let pinned = gen(d.path());
        let text = pinned.render().unwrap();
        let r = rot::rotate(&inputs(d.path()), "2026-W51", &[("sample.jsonl", &text)]).unwrap();
        assert!(!r.rows.is_empty());
        let o = rot::overlap(&r, &pinned);
        assert!(o.binaries.is_empty(), "{:?}", o.binaries);
        assert!(o.functions.is_empty(), "{:?}", o.functions);
        let der = r.header.derivation.as_ref().unwrap();
        assert_eq!(der.kind, "rotating");
        assert_eq!(der.period.as_deref(), Some("2026-W51"));
        assert_eq!(der.disjoint_from[0].name, "sample.jsonl");
        assert_eq!(der.disjoint_from[0].sha256, sha256_bytes(text.as_bytes()));
        assert!(der.builds_left_out.is_empty());
        // the pinned rule and corpus: the scorer and the truth are the pinned sample's
        assert_eq!(r.header.rule, pinned.header.rule);
        // a build's binary is a (project, binary): another project's counts
        assert_eq!(r.header.builds, pinned.header.builds);
        assert!(r.label().contains("rotating sample (2026-W51)"));
        // a sample file like the other: it parses back as itself
        assert_eq!(Sample::parse(&r.render().unwrap()).unwrap(), r);
    }

    #[test]
    fn every_period_is_its_own_reproducible_draw() {
        let d = tempfile::tempdir().unwrap();
        // three binaries a build can give, so a draw has a choice
        corpus_of(
            d.path(),
            &[("x86_64", "gcc-O0"), ("aarch64", "gcc-O0")],
            &["a__a", "b__b", "c__c", "d__d", "e__e"],
            &[("big", 90), ("m1", 80), ("m2", 79), ("m3", 78), ("m4", 77)],
        );
        let pinned = gen(d.path()).render().unwrap();
        let go = |p: &str| {
            rot::rotate(&inputs(d.path()), p, &[("sample.jsonl", &pinned)])
                .unwrap()
                .render()
                .unwrap()
        };
        assert_eq!(go("p1"), go("p1"), "same period, same bytes");
        let periods = ["p1", "p2", "p3", "p4", "p5", "p6"];
        let draws: BTreeSet<String> = periods.iter().map(|p| go(p)).collect();
        assert!(draws.len() > 1, "periods draw differently");
    }

    #[test]
    fn a_draw_with_nothing_left_to_take_is_an_error_not_an_empty_sample() {
        let d = tempfile::tempdir().unwrap();
        // one eligible binary per build, and the pinned draw has it
        corpus_of(
            d.path(),
            &[("x86_64", "gcc-O0"), ("aarch64", "gcc-O0")],
            &["a__a"],
            &[("big", 70), ("tiny", 0)],
        );
        let pinned = gen(d.path()).render().unwrap();
        let e = rot::rotate(&inputs(d.path()), "p", &[("sample.jsonl", &pinned)]).unwrap_err();
        assert!(
            format!("{e:#}").contains("no eligible binary is left"),
            "{e:#}"
        );
        // and the pinned rule itself still refuses a build it cannot fill
        assert!(rot::rotate(&inputs(d.path()), "p", &[]).is_err());
    }

    #[test]
    fn a_binary_whose_functions_are_all_held_elsewhere_is_not_chosen() {
        let d = tempfile::tempdir().unwrap();
        // eight builds, so a project's binary is the first of some build by
        // its hash: the project whose functions are all held must never be it
        corpus_of(
            d.path(),
            &[
                ("x86_64", "gcc-O0"),
                ("x86_64", "gcc-O2"),
                ("x86_64", "clang-O0"),
                ("x86_64", "clang-O2"),
                ("aarch64", "gcc-O0"),
                ("aarch64", "gcc-O2"),
                ("aarch64", "clang-O0"),
                ("aarch64", "clang-O2"),
            ],
            &["a__a", "b__b", "c__c", "d__d"],
            &[("big", 90)],
        );
        let held: BTreeSet<Identity> = (0..100)
            .map(|i| ("a__a".to_string(), "main.c".to_string(), format!("f{i}")))
            .collect();
        let sel = Selection {
            salt: Some("rotating/p".into()),
            exclude_functions: held,
            ..Selection::default()
        };
        let (s, left_out) = generate_with(&inputs(d.path()), &sel).unwrap();
        assert!(s.rows.iter().all(|r| r.project != "a__a"));
        // three projects with functions left can fill all eight builds (cap
        // three each): no build is given up for a binary with nothing in it
        assert!(left_out.is_empty(), "{left_out:?}");
        assert_eq!(s.header.builds, 8);
        assert_eq!(s.header.binaries, 8);
    }

    #[test]
    fn a_build_whose_binaries_are_taken_is_left_out_and_said_so() {
        let d = tempfile::tempdir().unwrap();
        // one build has two eligible binaries, the other only one
        corpus_of(
            d.path(),
            &[("x86_64", "gcc-O0")],
            &["a__a"],
            &[("big", 90), ("big2", 80)],
        );
        corpus_of(
            d.path(),
            &[("aarch64", "gcc-O0")],
            &["a__a"],
            &[("big", 90)],
        );
        let pinned = gen(d.path()).render().unwrap();
        let r = rot::rotate(&inputs(d.path()), "p", &[("sample.jsonl", &pinned)]).unwrap();
        assert_eq!(r.header.builds, 1);
        assert_eq!(
            r.header.derivation.as_ref().unwrap().builds_left_out,
            ["aarch64-gcc-O0"]
        );
    }

    #[test]
    fn a_holdout_is_apart_from_every_sample_named_and_is_committed_to_by_a_hash() {
        let d = tempfile::tempdir().unwrap();
        corpus_of(
            d.path(),
            &[("x86_64", "gcc-O0"), ("aarch64", "gcc-O0")],
            &["a__a", "b__b", "c__c", "d__d", "e__e", "f__f", "g__g"],
            &[("big", 90), ("m1", 80), ("m2", 79), ("m3", 78)],
        );
        let pinned = gen(d.path());
        let pinned_text = pinned.render().unwrap();
        let rotating =
            rot::rotate(&inputs(d.path()), "p1", &[("sample.jsonl", &pinned_text)]).unwrap();
        let rotating_text = rotating.render().unwrap();
        let s = salt('k');
        let h = rot::holdout(
            &inputs(d.path()),
            &s,
            &[
                ("sample.jsonl", &pinned_text),
                ("rotating.jsonl", &rotating_text),
            ],
        )
        .unwrap();
        assert!(rot::overlap(&h, &pinned).is_disjoint());
        assert!(rot::overlap(&h, &rotating).is_disjoint());
        let der = h.header.derivation.as_ref().unwrap();
        assert_eq!(der.commitment.as_deref(), Some(rot::commit_to(&s).as_str()));
        assert_eq!(der.disjoint_from.len(), 2);
        // the file does not hold the salt
        let text = h.render().unwrap();
        assert!(!text.contains(&s));
        // another salt is another draw
        let other = rot::holdout(
            &inputs(d.path()),
            &salt('z'),
            &[
                ("sample.jsonl", &pinned_text),
                ("rotating.jsonl", &rotating_text),
            ],
        )
        .unwrap();
        assert_ne!(other.render().unwrap(), text);
        // the commitment is checked against the file, and with the salt, against the salt
        let c = serde_json::to_string(&rot::commitment_of(&h, &text).unwrap()).unwrap();
        rot::verify(&text, &c, None).unwrap();
        rot::verify(&text, &c, Some(&s)).unwrap();
        assert!(
            rot::verify(&text, &c, Some(&salt('z'))).is_err(),
            "wrong salt"
        );
        let edited = text.replace("\"rows\":", "\"rows\" :");
        assert!(
            rot::verify(&edited, &c, None).is_err(),
            "an edited file is not the committed one"
        );
    }

    #[test]
    fn a_short_salt_and_a_draw_with_nothing_to_avoid_are_refused() {
        let d = tempfile::tempdir().unwrap();
        two_binaries(d.path());
        let pinned = gen(d.path()).render().unwrap();
        assert!(rot::holdout(&inputs(d.path()), "short", &[("s", &pinned)]).is_err());
        assert!(rot::holdout(&inputs(d.path()), &salt('k'), &[]).is_err());
        assert!(rot::rotate(&inputs(d.path()), "bad period", &[("s", &pinned)]).is_err());
    }

    #[test]
    fn a_sample_of_another_corpus_revision_is_not_one_to_stay_apart_from() {
        let d = tempfile::tempdir().unwrap();
        two_binaries(d.path());
        let mut pinned = gen(d.path());
        pinned.header.corpus_revision = "another".into();
        let text = pinned.render().unwrap();
        let e = rot::rotate(&inputs(d.path()), "p", &[("sample.jsonl", &text)]).unwrap_err();
        assert!(format!("{e:#}").contains("corpus revision"), "{e:#}");
    }

    #[test]
    fn a_derived_header_that_contradicts_itself_is_refused() {
        let d = tempfile::tempdir().unwrap();
        two_binaries(d.path());
        let pinned = gen(d.path());
        let text = pinned.render().unwrap();
        let r = rot::rotate(&inputs(d.path()), "p", &[("sample.jsonl", &text)]).unwrap();
        let reparse = |f: &dyn Fn(&mut Sample)| {
            let mut x = r.clone();
            f(&mut x);
            Sample::parse(&x.render().unwrap())
        };
        assert!(reparse(&|_| {}).is_ok());
        assert!(reparse(&|x| x.header.derivation.as_mut().unwrap().kind = "other".into()).is_err());
        assert!(reparse(&|x| x.header.derivation.as_mut().unwrap().period = None).is_err());
        assert!(
            reparse(&|x| x.header.derivation.as_mut().unwrap().commitment = Some("c".into()))
                .is_err()
        );
        assert!(reparse(&|x| x.header.derivation.as_mut().unwrap().disjoint_from.clear()).is_err());
        // a tier of a rotating sample is a tier of nothing the pinned set has
        let e = crate::sample_tier::micro(&r, &r.render().unwrap()).unwrap_err();
        assert!(
            format!("{e:#}").contains("rotating sample or a holdout"),
            "{e:#}"
        );
    }

    const GO_PROJECTS: [(&str, u64); 5] = [
        ("a__a", 1_000),
        ("b__b", 1_000),
        ("c__c", 70_000),
        ("d__d", 200_000),
        ("e__e", 300_000),
    ];
    const GO_BUILDS: [(&str, &str); 4] = [
        ("x86_64", "gc-Nl"),
        ("x86_64", "gc-default"),
        ("aarch64", "gc-Nl"),
        ("aarch64", "gc-default"),
    ];

    /// The parts of `selection/m2-go/rule.json` the sample rule reads.
    fn go_rule(dir: &Path) -> PathBuf {
        let path = dir.join("rule.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "corpus": "m2-go",
                "arches": ["x86_64", "aarch64"],
                "compilers": ["gc"],
                "configs": ["Nl", "default"],
                "strata": {
                    "reference_build": {"config": "Nl", "arch": "x86_64", "compiler": "gc"},
                    "size_bands": [
                        ["small", 0, 65535], ["medium", 65536, 131071],
                        ["large", 131072, 262143], ["huge", 262144, null]
                    ]
                }
            })
            .to_string(),
        )
        .unwrap();
        path
    }

    /// `provenance/code-bytes.json` as `prepare-go` writes it: every binary of
    /// every build; only the reference build's numbers may decide a band.
    fn code_bytes(dir: &Path, binaries: &[(&str, &str, u64, bool)]) {
        let mut all = Vec::new();
        for (arch, b) in GO_BUILDS {
            let (compiler, config) = b.split_once('-').unwrap();
            let build = crate::rows::build_name(arch, compiler, config);
            for (project, file, bytes, banded) in binaries {
                let bytes = if build == "gc-Nl" { *bytes } else { 1 };
                all.push(serde_json::json!({
                    "build": build, "project": project, "file": file,
                    "project_code_bytes": bytes, "banded": banded,
                }));
            }
        }
        std::fs::create_dir_all(dir.join("provenance")).unwrap();
        std::fs::write(
            dir.join("provenance/code-bytes.json"),
            serde_json::to_vec(&all).unwrap(),
        )
        .unwrap();
    }

    fn go_corpus(dir: &Path, projects: &[(&str, u64)]) {
        let names: Vec<&str> = projects.iter().map(|p| p.0).collect();
        corpus_in(dir, &GO_BUILDS, &names, &[("app", 70)], Language::Go);
        let sizes: Vec<_> = projects
            .iter()
            .map(|(p, b)| (*p, "app", *b, true))
            .collect();
        code_bytes(dir, &sizes);
    }

    fn go_sample(dir: &Path) -> Sample {
        let rule = go_rule(dir);
        generate(&Inputs {
            root: dir,
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: Some(&rule),
        })
        .unwrap()
    }

    /// (size band, arch) -> the projects that have rows there.
    fn go_slots(s: &Sample) -> BTreeMap<(String, String), BTreeSet<String>> {
        let strata = s.header.stratified.as_ref().unwrap();
        let mut out: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
        for b in &strata.binaries {
            out.entry((b.size_band.clone(), b.arch.clone()))
                .or_default()
                .insert(b.project.clone());
        }
        out
    }

    #[test]
    fn go_v2_takes_one_binary_per_size_band_and_arch_and_uses_it_in_every_config() {
        let d = tempfile::tempdir().unwrap();
        go_corpus(d.path(), &GO_PROJECTS);
        let s = go_sample(d.path());
        assert_eq!(s.header.rule, "m2-go-sample-v2");
        assert_eq!(s.header.corpus, "m2-go");
        let slots = go_slots(&s);
        assert_eq!(slots.len(), 8);
        assert!(slots.values().all(|p| p.len() == 1), "{slots:?}");
        // the two small projects: the second slot of the band takes the unused one
        let small: BTreeSet<&String> = slots
            .iter()
            .filter(|((band, _), _)| band == "small")
            .flat_map(|(_, p)| p)
            .collect();
        assert_eq!(small.len(), 2);
        // 2 straight-line + 4 of 3-5 + 6 of 6-20, per binary and build
        assert_eq!(s.rows.len(), 8 * 2 * 12);
        // the same functions at both configurations
        let at = |config: &str| -> BTreeSet<(String, String, String)> {
            s.rows
                .iter()
                .filter(|r| r.config == config)
                .map(|r| (r.arch.clone(), r.project.clone(), r.function.clone()))
                .collect()
        };
        assert_eq!(at("Nl"), at("default"));
        let strata = s.header.stratified.as_ref().unwrap();
        assert!(strata.short_cells.is_empty(), "{:?}", strata.short_cells);
        assert_eq!(go_sample(d.path()), s);
        assert_eq!(Sample::parse(&s.render().unwrap()).unwrap(), s);
        // a change here is a change of the rule and needs a new rule version
        assert_eq!(
            sha256_bytes(s.render().unwrap().as_bytes()),
            "6addef5602575f8d4d10fd84365d21a5a242d97b6832eb64bb4b65f8f3d91348"
        );
    }

    #[test]
    fn go_v2_lists_a_short_cell_and_never_fills_it_from_another() {
        let d = tempfile::tempdir().unwrap();
        go_corpus(d.path(), &GO_PROJECTS[..4]);
        std::fs::remove_file(d.path().join("truth/aarch64-gc-default/d__d/targets.json")).unwrap();
        let s = go_sample(d.path());
        assert_eq!(
            s.header.stratified.as_ref().unwrap().short_cells,
            [
                "large/aarch64-gc-default",
                "huge/x86_64-gc",
                "huge/aarch64-gc"
            ]
        );
        assert!(go_slots(&s).keys().all(|(band, _)| band != "huge"));
    }

    #[test]
    fn go_v2_takes_at_most_three_binaries_of_a_project() {
        let d = tempfile::tempdir().unwrap();
        let bins = [("s", 70), ("m", 70), ("l", 70), ("h", 70)];
        corpus_in(d.path(), &GO_BUILDS, &["a__a"], &bins, Language::Go);
        code_bytes(
            d.path(),
            &[
                ("a__a", "s", 1_000, true),
                ("a__a", "m", 70_000, true),
                ("a__a", "l", 200_000, true),
                ("a__a", "h", 300_000, true),
            ],
        );
        let s = go_sample(d.path());
        let strata = s.header.stratified.as_ref().unwrap();
        // slots fill by size band, then arch
        assert_eq!(
            go_slots(&s).keys().cloned().collect::<Vec<_>>(),
            [
                ("medium".to_string(), "x86_64".to_string()),
                ("small".to_string(), "aarch64".to_string()),
                ("small".to_string(), "x86_64".to_string()),
            ]
        );
        assert_eq!(strata.short_cells.len(), 5);
    }

    #[test]
    fn go_v2_takes_only_banded_binaries_with_enough_functions() {
        let d = tempfile::tempdir().unwrap();
        let names = ["a__a", "c__c"];
        corpus_in(
            d.path(),
            &GO_BUILDS,
            &names,
            &[("app", 70), ("few", 59)],
            Language::Go,
        );
        code_bytes(
            d.path(),
            &[
                ("a__a", "app", 1_000, true),
                ("a__a", "few", 200_000, true),
                ("c__c", "app", 70_000, false),
                ("c__c", "few", 300_000, true),
            ],
        );
        let s = go_sample(d.path());
        let chosen: BTreeSet<(String, String)> = s
            .header
            .stratified
            .unwrap()
            .binaries
            .into_iter()
            .map(|b| (b.project, b.binary))
            .collect();
        assert_eq!(chosen, BTreeSet::from([("a__a".into(), "app".into())]));
    }

    #[test]
    fn go_v2_needs_the_corpus_rule_and_the_code_bytes() {
        let d = tempfile::tempdir().unwrap();
        go_corpus(d.path(), &GO_PROJECTS);
        let none = generate(&Inputs {
            root: d.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: None,
        })
        .unwrap_err()
        .to_string();
        assert!(none.contains("needs the corpus rule"), "{none}");
        std::fs::remove_file(d.path().join("provenance/code-bytes.json")).unwrap();
        let rule = go_rule(d.path());
        let missing = generate(&Inputs {
            root: d.path(),
            manifest: None,
            revision: "rev",
            clone_audits: &[],
            rule: Some(&rule),
        })
        .unwrap_err()
        .to_string();
        assert!(missing.contains("code-bytes.json"), "{missing}");
    }

    const C_ARCHES: [&str; 2] = ["x86_64", "aarch64"];
    const C_BUILDS: [(&str, &str); 12] = [
        ("x86_64", "gcc-O0"),
        ("x86_64", "gcc-O2"),
        ("x86_64", "gcc-Os"),
        ("x86_64", "clang-O0"),
        ("x86_64", "clang-O2"),
        ("x86_64", "clang-Os"),
        ("aarch64", "gcc-O0"),
        ("aarch64", "gcc-O2"),
        ("aarch64", "gcc-Os"),
        ("aarch64", "clang-O0"),
        ("aarch64", "clang-O2"),
        ("aarch64", "clang-Os"),
    ];

    /// A C corpus of `projects` (project code bytes in the reference build), its
    /// code bytes and the parts of `selection/m2-c/rule.json` the rule reads,
    /// with two of the four architectures.
    fn c_corpus(dir: &Path, projects: &[(&str, u64)]) -> PathBuf {
        let names: Vec<&str> = projects.iter().map(|p| p.0).collect();
        corpus_in(dir, &C_BUILDS, &names, &[("app", 70)], Language::C);
        let mut sizes = Vec::new();
        for (arch, b) in C_BUILDS {
            let (compiler, config) = b.split_once('-').unwrap();
            let build = crate::rows::build_name(arch, compiler, config);
            for (project, bytes) in projects {
                // only the reference build's number may decide a band
                let bytes = if build == "gcc-O0" { *bytes } else { 1 };
                sizes.push(serde_json::json!({
                    "build": build, "project": project, "file": "app",
                    "project_code_bytes": bytes, "banded": true,
                }));
            }
        }
        std::fs::create_dir_all(dir.join("provenance")).unwrap();
        std::fs::write(dir.join(CODE_BYTES), serde_json::to_vec(&sizes).unwrap()).unwrap();
        let committed: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../../selection/m2-c/rule.json")).unwrap();
        let path = dir.join("rule.json");
        std::fs::write(
            &path,
            serde_json::json!({
                "corpus": committed["corpus"], "arches": C_ARCHES,
                "compilers": committed["compilers"], "configs": committed["configs"],
                "strata": committed["strata"],
            })
            .to_string(),
        )
        .unwrap();
        path
    }

    /// A clone audit of `arch` that found no renamed clone.
    fn no_clones(arch: &str) -> Report {
        serde_json::from_value(serde_json::json!({
            "arch": arch, "rows": 0, "functions": 0, "unreadable": 0,
            "levels": [{"level": "renamed", "groups": 0, "cross_project_groups": 0,
                        "redundant_functions": 0, "redundant_rows": 0,
                        "redundant_functions_50_tokens": 0, "top": []}],
        }))
        .unwrap()
    }

    fn c_generate(dir: &Path, rule: Option<&Path>, audits: &[Report]) -> Result<Sample> {
        generate(&Inputs {
            root: dir,
            manifest: None,
            revision: "rev",
            clone_audits: audits,
            rule,
        })
    }

    #[test]
    fn m2_c_v2_fills_a_slot_per_size_band_arch_and_compiler_and_matches_its_configs() {
        let d = tempfile::tempdir().unwrap();
        // two projects in each of the rule's bands (64, 128 and 512 KiB)
        let rule = c_corpus(
            d.path(),
            &[
                ("a__a", 1_000),
                ("b__b", 65_535),
                ("c__c", 65_536),
                ("d__d", 131_071),
                ("e__e", 131_072),
                ("f__f", 524_287),
                ("g__g", 524_288),
                ("h__h", 9_000_000),
            ],
        );
        let audits = C_ARCHES.map(no_clones);
        let s = c_generate(d.path(), Some(&rule), &audits).unwrap();
        assert_eq!(s.header.rule, "m2-c-sample-v2");
        assert_eq!(s.header.corpus, "m2-c");
        let strata = s.header.stratified.as_ref().unwrap();
        // 4 bands x 2 architectures x 2 compilers, each binary at 3 configurations
        assert_eq!(strata.binaries.len(), 16);
        assert!(strata.short_cells.is_empty(), "{:?}", strata.short_cells);
        assert_eq!(s.header.binaries, 16 * 3);
        assert_eq!(s.rows.len(), 16 * 3 * 12);
        for band in ["small", "medium", "large", "huge"] {
            let projects: BTreeSet<&str> = strata
                .binaries
                .iter()
                .filter(|b| b.size_band == band)
                .map(|b| b.project.as_str())
                .collect();
            assert_eq!(projects.len(), 2, "{band}: both projects are used");
        }
        let at = |config: &str| -> BTreeSet<(String, String, String, String)> {
            s.rows
                .iter()
                .filter(|r| r.config == config)
                .map(|r| {
                    (
                        r.arch.clone(),
                        r.compiler.clone(),
                        r.project.clone(),
                        r.function.clone(),
                    )
                })
                .collect()
        };
        assert_eq!(at("O0"), at("O2"));
        assert_eq!(at("O0"), at("Os"));
        assert_eq!(Sample::parse(&s.render().unwrap()).unwrap(), s);
    }

    #[test]
    fn a_c_corpus_is_m1s_only_without_code_bytes_and_needs_every_clone_audit() {
        let d = tempfile::tempdir().unwrap();
        let rule = c_corpus(d.path(), &[("a__a", 1_000), ("b__b", 70_000)]);
        let e = c_generate(d.path(), None, &[]).unwrap_err().to_string();
        assert!(e.contains("needs the corpus rule"), "{e}");
        let e = c_generate(d.path(), Some(&rule), &[no_clones("x86_64")])
            .unwrap_err()
            .to_string();
        assert!(e.contains("clone audit of aarch64"), "{e}");
        std::fs::write(&rule, r#"{"corpus": "m2-cpp"}"#).unwrap();
        let e = c_generate(d.path(), Some(&rule), &[])
            .unwrap_err()
            .to_string();
        assert!(e.contains("no C sample rule"), "{e}");
    }
}
