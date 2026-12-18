//! Ground truth as a pinned artifact.
//!
//! Scoring needs, for every target, the source function's two CFGs, its
//! features, the DWARF signature, the binary's imports, the unit's assembler
//! names and the function's identity. They depend on the corpus alone, never on
//! a tool, yet every scoring run used to rebuild them (per tool, per artifact)
//! and keep them only on result rows, so a function no tool had a row for had
//! none. `freshbench truth build` computes them once over the pinned corpus and
//! writes one content-addressed [`Record`] per target; `rescore --truth` reads
//! them instead of rebuilding, and `report --corpus --truth` takes the
//! denominator's source graphs from them.
//!
//! # Layout (`freshbench-truth/2`)
//!
//! ```text
//! TRUTH.json                          header: Header (pretty JSON, sorted)
//! packs/<build>/<project>.jsonl.gz    one pack per (build, project)
//! ```
//!
//! A pack is JSON lines, gzip without a timestamp. Line 1 is the
//! [`PackHeader`] (what the pack's records share: per binary its sha256 and
//! imports, per translation unit its sha256 and assembler names). Every other
//! line is `{"id": "<sha256>", "record": {...}}`, sorted by name key; `id` is
//! the sha256 of the record's JSON as [`serde_json`] writes it, so a record
//! is its own address and any edit shows.
//!
//! The header's pack entries hold the sha256 of each pack's *uncompressed*
//! bytes (the gzip bytes may differ between zlib builds), and `digest` is the
//! sha256 of the header with `digest` empty: the one value to pin with the
//! corpus.
//!
//! # Rules
//!
//! * Built only from the corpus (truth files, translation units, unstripped
//!   binaries); no tool's output is read. Every input is hashed, and with
//!   `--manifest` checked against the corpus manifest.
//! * Deterministic: the same corpus and scorer give the same bytes, whatever
//!   `--jobs`.
//! * Immutable and atomic: written to a staging directory and renamed into
//!   place; an existing artifact is never overwritten.
//! * Bound to the scorer: the graphs are what this scorer's parsers build, so
//!   the header's `scorer` must be the reader's [`score::SCORER`]. Another
//!   scorer is refused, never read as if it matched.
//! * Scoring never rebuilds silently: a target the artifact lacks, or whose
//!   binary or source differs from the record, is an error.
//!
//! The instruction-start index is recorded as a digest only: the scoring type
//! (`evidence::Starts`) is not serialisable, so scoring still decodes the
//! function's bytes from the binary. The digest lets `truth verify --corpus`
//! prove the index has not changed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cfg::{Graph, Label};
use crate::csyntax::Features;
use crate::dataset::{self, Target, TuTruth};
use crate::identity::{FunctionIdentity, Resolved};
use crate::manifest::sha256_bytes;
use crate::profile::{self, Stage};
use crate::recovery::TextScore;
use crate::rows::{RowKey, SourceGraph};
use crate::types::{DataModel, Signature};
use crate::{bands, score};

/// Format tag of `TRUTH.json` and of every pack's first line.
pub const FORMAT: &str = "freshbench-truth/2";
/// The header file of an artifact.
pub const HEADER_FILE: &str = "TRUTH.json";

/// `TRUTH.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub format: String,
    /// the language of the corpus the artifact is for; a C artifact has no
    /// such key (`language::Language`)
    #[serde(default, skip_serializing_if = "crate::language::Language::is_c")]
    pub language: crate::language::Language,
    /// [`score::scorer_of`] its language, of the build that wrote the artifact
    pub scorer: String,
    /// [`dataset::METRICS_REV`] of that build
    pub metrics_rev: String,
    /// sha256 over the corpus's truth files (path and sha256, sorted)
    pub corpus_truth_sha256: String,
    /// sha256 of the uncompressed corpus manifest the inputs were checked
    /// against (`--manifest`), if one was given
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_sha256: Option<String>,
    /// every (build, project) of the corpus is in the artifact
    pub complete: bool,
    /// the builds the artifact covers, sorted
    pub builds: Vec<String>,
    pub targets: usize,
    /// how many of them are compiler clones ([`Record::compiler_clone`])
    #[serde(default, skip_serializing_if = "is_zero")]
    pub compiler_clones: usize,
    /// sorted by path
    pub packs: Vec<PackEntry>,
    /// sha256 of this header with `digest` empty: what to pin
    pub digest: String,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackEntry {
    pub build: String,
    pub project: String,
    /// relative to the artifact
    pub path: String,
    pub records: usize,
    /// how many of them are compiler clones ([`Record::compiler_clone`])
    #[serde(default, skip_serializing_if = "is_zero")]
    pub compiler_clones: usize,
    /// sha256 of the uncompressed pack
    pub content_sha256: String,
    /// the corpus truth file the pack's targets are from, and its sha256
    pub truth_file: String,
    pub truth_sha256: String,
}

/// What a pack's records share.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PackHeader {
    pub format: String,
    pub build: String,
    pub project: String,
    /// by the binary's name in the truth
    pub binaries: BTreeMap<String, BinaryInfo>,
    /// by the TU's path under the corpus root
    pub tus: BTreeMap<String, TuInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BinaryInfo {
    /// path under the corpus root
    pub path: String,
    /// sha256 of the unstripped binary
    pub sha256: String,
    /// imported function names (`recovery::imports`)
    pub imports: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TuInfo {
    /// sha256 of the TU; None when it could not be read
    pub sha256: Option<String>,
    /// assembler names declared in the TU (`csyntax::asm_labels`)
    pub labels: BTreeMap<String, String>,
}

/// One target's ground truth.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// the name key
    pub key: RowKey,
    /// the stable identity (`<sha256>:<entry>:<DIE offset>` is its key)
    pub identity: FunctionIdentity,
    /// how the DIE was found
    pub resolved: Resolved,
    pub arch: String,
    pub data_model: DataModelRec,
    /// the function's source file in the project, and the TU scored from
    pub source: String,
    pub source_path: String,
    /// None: the TU has no single definition of the function (or no TU)
    pub source_truth: Option<SourceTruth>,
    /// node and edge counts of the FreshBench and Joern source graphs
    pub source_graph: Option<SourceGraph>,
    /// the Joern source CFG; None when Joern gave none for the name
    pub joern_graph: Option<GraphRec>,
    /// what the source prints: constants, strings, imported calls, members
    pub text_truth: Option<TextScore>,
    /// the DWARF signature at the target's address
    pub signature: Option<Signature>,
    pub binary: BinaryRec,
    /// None: the address is in no section of the binary
    pub instruction_starts: Option<StartsRec>,
    /// the code at the entry is a compiler clone of the function, not the
    /// function as written: the symbol that names it (`scale.constprop.0`,
    /// [`crate::identity::compiler_clone`]); absent for every other target
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compiler_clone: Option<String>,
    /// [`score::SCORER`] and [`dataset::METRICS_REV`] that built the record
    pub scorer: String,
    pub metrics_rev: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DataModelRec {
    pub long: u8,
    pub ptr: u8,
    pub long_double: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BinaryRec {
    pub sha256: String,
    /// the truth's address for the target (no Thumb bit is added or removed)
    pub entry: u64,
    /// the DIE's full address-range list; empty when no DIE was found
    pub ranges: Vec<(u64, u64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StartsRec {
    /// sha256 of the instruction starts of every indexed range (`[entry, end)`
    /// and `other_parts`), each as 8 bytes little endian, ascending
    pub digest: String,
    pub count: u32,
    /// the end of the indexed range that holds the entry: the DWARF range's
    /// end, else the end of the section
    pub end: u64,
    /// the function's other indexed ranges: the cold part of a function split
    /// into a hot and a cold part (`dwarf::ranges`, M2-D18); absent for a
    /// contiguous function, whose record is what it was before
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_parts: Vec<(u64, u64)>,
    /// Exact decoder result, not inferred from the summary or output.
    pub parts: Vec<(u64, u64)>,
    pub addresses: Vec<u64>,
}

impl StartsRec {
    fn decode(&self, entry: u64) -> Result<crate::evidence::Starts> {
        let starts =
            crate::evidence::Starts::from_index(self.parts.clone(), self.addresses.clone())
                .context("malformed instruction-start index")?;
        ensure!(
            starts_rec(&starts, entry) == *self,
            "instruction-start index differs from its summary"
        );
        Ok(starts)
    }
}

/// The FreshBench source function: fingerprint, graph and features.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceTruth {
    /// token fingerprint of the definition (`prepare::fingerprint`)
    pub fingerprint: String,
    pub graph: GraphRec,
    pub features: FeaturesRec,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphRec {
    /// 0 entry, 1 exit, 2 block
    pub labels: Vec<u8>,
    pub edges: Vec<(u32, u32)>,
}

impl GraphRec {
    pub fn of(g: &Graph) -> GraphRec {
        GraphRec {
            labels: g
                .labels
                .iter()
                .map(|l| match l {
                    Label::Entry => 0,
                    Label::Exit => 1,
                    Label::Block => 2,
                })
                .collect(),
            edges: g.edges.clone(),
        }
    }

    pub fn graph(&self) -> Result<Graph> {
        let labels = self
            .labels
            .iter()
            .map(|l| {
                Ok(match l {
                    0 => Label::Entry,
                    1 => Label::Exit,
                    2 => Label::Block,
                    n => bail!("graph label {n}"),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Graph {
            labels,
            edges: self.edges.clone(),
        })
    }
}

/// [`Features`] with every field written (the scorer's own serialisation
/// skips three of them), maps as sorted lists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeaturesRec {
    pub counts: [u32; 13],
    pub calls: Vec<(String, u32)>,
    /// integer and character literals: (decimal value, count)
    pub int_constants: Vec<(String, u32)>,
    /// string literals: (hex of the decoded bytes, count)
    pub strings: Vec<(String, u32)>,
    pub call_args: Vec<(String, u32, u32)>,
}

impl FeaturesRec {
    pub fn of(f: &Features) -> FeaturesRec {
        FeaturesRec {
            counts: [
                f.goto,
                f.labels,
                f.returns,
                f.ifs,
                f.loops,
                f.switches,
                f.cases,
                f.logical_and,
                f.logical_or,
                f.ternary,
                f.indirect_calls,
                f.parse_errors,
                f.members,
            ],
            calls: f.calls.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            int_constants: f
                .int_constants
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect(),
            strings: f
                .strings
                .iter()
                .map(|(k, v)| (crate::manifest::hex(k), *v))
                .collect(),
            call_args: f
                .call_args
                .iter()
                .map(|((n, a), v)| (n.clone(), *a, *v))
                .collect(),
        }
    }

    pub fn features(&self) -> Result<Features> {
        let c = self.counts;
        let unhex = |s: &str| -> Result<Vec<u8>> {
            ensure!(s.len().is_multiple_of(2), "odd hex string");
            (0..s.len() / 2)
                .map(|i| {
                    u8::from_str_radix(&s[2 * i..2 * i + 2], 16).context("hex digit in a string")
                })
                .collect()
        };
        Ok(Features {
            goto: c[0],
            labels: c[1],
            returns: c[2],
            ifs: c[3],
            loops: c[4],
            switches: c[5],
            cases: c[6],
            logical_and: c[7],
            logical_or: c[8],
            ternary: c[9],
            indirect_calls: c[10],
            parse_errors: c[11],
            members: c[12],
            calls: self.calls.iter().cloned().collect(),
            int_constants: self
                .int_constants
                .iter()
                .map(|(k, v)| Ok((k.parse::<i128>().context("integer constant")?, *v)))
                .collect::<Result<_>>()?,
            strings: self
                .strings
                .iter()
                .map(|(k, v)| Ok((unhex(k)?, *v)))
                .collect::<Result<_>>()?,
            call_args: self
                .call_args
                .iter()
                .map(|(n, a, v)| ((n.clone(), *a), *v))
                .collect(),
        })
    }
}

impl Record {
    /// The size band of the source graph. Derived when read, not stored: the
    /// band table (`bands.rs`) is aggregation policy, and truth does not
    /// depend on it.
    pub fn band(&self) -> &'static str {
        bands::band(self.source_graph.map(|g| g.nodes))
    }
}

/// The id of a record: sha256 of its JSON.
pub fn record_id(r: &Record) -> Result<String> {
    Ok(sha256_bytes(&serde_json::to_vec(r)?))
}

#[derive(Serialize)]
struct LineOut<'a> {
    id: &'a str,
    record: &'a Record,
}

#[derive(Deserialize)]
struct LineIn {
    id: String,
    record: Record,
}

fn gz(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut enc = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::default());
    enc.write_all(bytes)?;
    Ok(enc.finish()?)
}

/// A pack's uncompressed bytes: header line, then record lines.
fn pack_bytes(h: &PackHeader, records: &[Record]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    serde_json::to_writer(&mut out, h)?;
    out.push(b'\n');
    for r in records {
        let id = record_id(r)?;
        serde_json::to_writer(&mut out, &LineOut { id: &id, record: r })?;
        out.push(b'\n');
    }
    Ok(out)
}

/// A pack read back: the uncompressed sha256, header and records, every
/// record's id checked.
pub struct Pack {
    pub content_sha256: String,
    pub header: PackHeader,
    pub records: Vec<Record>,
}

pub fn read_pack(path: &Path) -> Result<Pack> {
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?,
    )
    .read_to_end(&mut raw)
    .with_context(|| format!("decompress {}", path.display()))?;
    let content_sha256 = sha256_bytes(&raw);
    let mut lines = raw.split(|b| *b == b'\n').filter(|l| !l.is_empty());
    let header: PackHeader = serde_json::from_slice(
        lines
            .next()
            .with_context(|| format!("{}: empty pack", path.display()))?,
    )
    .with_context(|| format!("{}: pack header", path.display()))?;
    ensure!(
        header.format == FORMAT,
        "{}: pack format {:?}, this reader reads {FORMAT}",
        path.display(),
        header.format
    );
    let mut records = Vec::new();
    for l in lines {
        let l: LineIn =
            serde_json::from_slice(l).with_context(|| format!("{}: record", path.display()))?;
        let id = record_id(&l.record)?;
        ensure!(
            id == l.id,
            "{}: record {} has id {} but its content is {id}",
            path.display(),
            l.record.key,
            l.id
        );
        records.push(l.record);
    }
    Ok(Pack {
        content_sha256,
        header,
        records,
    })
}

fn header_digest(h: &Header) -> Result<String> {
    let mut x = h.clone();
    x.digest.clear();
    Ok(sha256_bytes(&serde_json::to_vec(&x)?))
}

pub fn read_header(dir: &Path) -> Result<Header> {
    let p = dir.join(HEADER_FILE);
    let h: Header = serde_json::from_slice(
        &std::fs::read(&p).with_context(|| format!("read {}", p.display()))?,
    )
    .with_context(|| format!("parse {}", p.display()))?;
    ensure!(
        h.format == FORMAT,
        "{}: truth format {:?}, this reader reads {FORMAT}",
        p.display(),
        h.format
    );
    ensure!(
        header_digest(&h)? == h.digest,
        "{}: the header does not match its digest",
        p.display()
    );
    Ok(h)
}

// ---------------------------------------------------------------- reading

/// An artifact opened for scoring: the records of the wanted builds.
pub struct Store {
    pub header: Header,
    records: HashMap<RowKey, Record>,
    packs: HashMap<(String, String), PackHeader>,
    pinned: bool,
}

impl Store {
    /// Open the artifact at `dir`, reading the packs of `builds` (all when
    /// empty). Refused: another format, a header whose digest does not match,
    /// a scorer or metrics revision other than this build's, a pack whose
    /// content or record ids do not match the header.
    ///
    /// `pin` is the artifact's `digest` as the corpus pins it
    /// (`corpus/m1/README.md`). Everything inside an artifact can be rewritten
    /// consistently (ids, content hashes, the header's digest), so only a
    /// digest that comes from outside proves it is the published one; the CLI
    /// requires it.
    pub fn open(dir: &Path, builds: &[String], pin: Option<&str>) -> Result<Store> {
        Self::open_packs(dir, builds, pin, None)
    }

    /// Rescore only needs packs of the prepared tree's actual targets. The
    /// complete header and external pin remain unchanged; missing selected
    /// packs/records are still errors.
    pub fn open_for_targets(
        dir: &Path,
        builds: &[String],
        pin: Option<&str>,
        targets: &[Target],
    ) -> Result<Store> {
        let selected: BTreeSet<(String, String)> = targets
            .iter()
            .filter(|t| builds.is_empty() || builds.contains(&t.key.build()))
            .map(|t| (t.key.build(), t.key.project.clone()))
            .collect();
        Self::open_packs(dir, builds, pin, Some(&selected))
    }

    fn open_packs(
        dir: &Path,
        builds: &[String],
        pin: Option<&str>,
        selected: Option<&BTreeSet<(String, String)>>,
    ) -> Result<Store> {
        let _p = profile::phase(Stage::TruthLoad);
        let header = read_header(dir)?;
        if let Some(pin) = pin {
            ensure!(
                header.digest == pin,
                "the truth artifact at {} has digest {} but {pin} is pinned",
                dir.display(),
                header.digest
            );
        }
        ensure!(
            header.scorer == score::scorer_of(header.language),
            "the truth artifact at {} was built by scorer {} but this is {}: rebuild it \
             (`freshbench truth build`), a truth artifact is never read across scorers",
            dir.display(),
            header.scorer,
            score::scorer_of(header.language)
        );
        header.language.ensure_supported()?;
        ensure!(
            header.metrics_rev == dataset::METRICS_REV,
            "the truth artifact at {} has metrics revision {} but this is {}",
            dir.display(),
            header.metrics_rev,
            dataset::METRICS_REV
        );
        for b in builds {
            ensure!(
                header.builds.contains(b),
                "the truth artifact at {} does not cover build {b}",
                dir.display()
            );
        }
        let wanted: Vec<&PackEntry> = header
            .packs
            .iter()
            .filter(|p| builds.is_empty() || builds.contains(&p.build))
            .filter(|p| {
                selected.is_none_or(|keys| keys.contains(&(p.build.clone(), p.project.clone())))
            })
            .collect();
        let read: Vec<Result<Pack>> = wanted
            .par_iter()
            .map(|e| {
                let pack = read_pack(&dir.join(&e.path))?;
                ensure!(
                    pack.content_sha256 == e.content_sha256,
                    "{}: content sha256 {} but the header says {}",
                    e.path,
                    pack.content_sha256,
                    e.content_sha256
                );
                ensure!(
                    pack.records.len() == e.records
                        && pack.header.build == e.build
                        && pack.header.project == e.project,
                    "{}: does not describe the {} records of {}/{} the header lists",
                    e.path,
                    e.records,
                    e.build,
                    e.project
                );
                for r in &pack.records {
                    ensure!(
                        r.scorer == header.scorer && r.metrics_rev == header.metrics_rev,
                        "{}: record {} was built by another scorer",
                        e.path,
                        r.key
                    );
                }
                Ok(pack)
            })
            .collect();
        let mut records = HashMap::new();
        let mut packs = HashMap::new();
        for p in read {
            let p = p?;
            for r in p.records {
                if let Some(old) = records.insert(r.key.clone(), r) {
                    bail!("target {} is in two packs", old.key);
                }
            }
            packs.insert((p.header.build.clone(), p.header.project.clone()), p.header);
        }
        Ok(Store {
            header,
            records,
            packs,
            pinned: pin.is_some(),
        })
    }

    /// Only externally pinned packs can replace the binary decoder. Call
    /// after check/check_inputs; unpinned library callers use the old path.
    pub(crate) fn instruction_starts(
        &self,
        targets: &[Target],
    ) -> Result<Option<dataset::StartsMap>> {
        if !self.pinned {
            return Ok(None);
        }
        let mut out = dataset::StartsMap::new();
        for t in targets {
            let (Some(bin), Some(entry)) = (&t.binary_path, t.address) else {
                continue;
            };
            let record = self.records.get(&t.key).context("missing truth record")?;
            let Some(index) = &record.instruction_starts else {
                continue;
            };
            let value = index
                .decode(entry)
                .with_context(|| format!("{}: index", t.key))?;
            let key = (bin.clone(), entry);
            if let Some(old) = out.get(&key) {
                ensure!(
                    old.parts() == value.parts() && old.addresses() == value.addresses(),
                    "{}: conflicting instruction indexes at one entry",
                    t.key
                );
            } else {
                out.insert(key, value);
            }
        }
        Ok(Some(out))
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn record(&self, key: &RowKey) -> Option<&Record> {
        self.records.get(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &RowKey> {
        self.records.keys()
    }

    /// What scoring is about to use must be what the corpus in hand has: every
    /// target has a record, and the record names the same binary (sha256),
    /// address and source as the truth the scorer reads. Anything else is an
    /// error, never a silent rebuild.
    pub fn check(&self, targets: &[Target]) -> Result<()> {
        let mut problems = Vec::new();
        for t in targets {
            if t.language != self.header.language {
                problems.push(format!(
                    "{}: the corpus is {} but the artifact is {}",
                    t.key, t.language, self.header.language
                ));
                continue;
            }
            let Some(r) = self.records.get(&t.key) else {
                problems.push(format!("no record for {}", t.key));
                continue;
            };
            if r.binary.sha256 != t.binary_sha256 {
                problems.push(format!(
                    "{}: the record is for binary {} but the corpus's truth says {}",
                    t.key, r.binary.sha256, t.binary_sha256
                ));
            }
            if Some(r.binary.entry) != t.address
                || r.source != t.source
                || r.source_path != t.source_path
            {
                problems.push(format!(
                    "{}: address, source or source path differ from the corpus's truth",
                    t.key
                ));
            }
            if let (Some((die, cu)), Some(d)) = (t.truth_die, r.identity.die_offset) {
                if Some(die) != Some(d) || Some(cu) != r.identity.cu_offset {
                    problems.push(format!(
                        "{}: the record's DIE differs from the truth's",
                        t.key
                    ));
                }
            }
        }
        // a record that does not decode is an artifact fault, never a source
        // that is missing (a row `source_missing`, charged to the tool)
        let mut seen: HashMap<(&str, &str), &Record> = HashMap::new();
        for t in targets {
            let Some(r) = self.records.get(&t.key) else {
                continue;
            };
            if let Some(st) = &r.source_truth {
                if let Err(e) = st.graph.graph().and(st.features.features().map(|_| ())) {
                    problems.push(format!("{}: the record does not decode: {e:#}", t.key));
                }
            }
            if let Some(Err(e)) = r.joern_graph.as_ref().map(GraphRec::graph) {
                problems.push(format!("{}: the Joern graph does not decode: {e:#}", t.key));
            }
            // one function of one TU has one truth, whatever build it is in
            let name = (t.source_path.as_str(), t.key.function.as_str());
            if let Some(prev) = seen.insert(name, r) {
                // (not `text_truth`: it counts imports, which are the binary's)
                if prev.source_truth != r.source_truth || prev.joern_graph != r.joern_graph {
                    problems.push(format!(
                        "{}: {} has two different truths in {} (records of {} and {} disagree)",
                        t.source_path, t.key.function, t.source_path, prev.key, r.key
                    ));
                }
            }
            let pinned = self
                .packs
                .get(&(t.key.build(), t.key.project.clone()))
                .and_then(|p| p.binaries.get(&t.key.binary));
            if pinned.is_none_or(|b| b.sha256 != t.binary_sha256) {
                problems.push(format!(
                    "{}: the pack's binary entry is not the corpus's truth's",
                    t.key
                ));
            }
        }
        // one TU is one TU: its assembler names must agree across packs
        let mut tus: BTreeMap<&str, &BTreeMap<String, String>> = BTreeMap::new();
        for t in targets {
            let Some(pack) = self.packs.get(&(t.key.build(), t.key.project.clone())) else {
                continue;
            };
            if let Some(info) = pack.tus.get(&t.source_path) {
                if let Some(prev) = tus.insert(t.source_path.as_str(), &info.labels) {
                    if prev != &info.labels {
                        problems.push(format!(
                            "{}: packs disagree about the assembler names of the unit",
                            t.source_path
                        ));
                    }
                }
            }
        }
        if !problems.is_empty() {
            problems.sort();
            problems.dedup();
            let n = problems.len();
            problems.truncate(8);
            bail!(
                "the truth artifact does not match the corpus ({n} problems):\n  {}",
                problems.join("\n  ")
            );
        }
        Ok(())
    }

    /// What is on disk must be what the artifact was built from: every binary
    /// the targets name has the sha256 the corpus's truth and the artifact
    /// say, and every translation unit the artifact's. The plain scorer
    /// refuses a swapped binary (`dataset::identities`); with an artifact
    /// nothing else would, so this does, before any binary is decoded. A TU
    /// that changed would score against stale graphs.
    pub fn check_inputs(&self, root: &Path, targets: &[Target]) -> Result<()> {
        let mut bins: BTreeMap<&str, &str> = BTreeMap::new();
        let mut tus: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
        for t in targets {
            if let Some(b) = &t.binary_path {
                bins.insert(b.as_str(), t.binary_sha256.as_str());
            }
            tus.entry(t.source_path.as_str()).or_default().push(t);
        }
        let bins: Vec<(&str, &str)> = bins.into_iter().collect();
        let mut problems: Vec<String> = bins
            .par_iter()
            .filter_map(|(rel, want)| {
                match crate::manifest::sha256_file(&root.join(rel)) {
                    Ok(got) if got == *want => None,
                    Ok(got) => Some(format!(
                        "{rel}: sha256 {got}, the corpus's truth says {want}"
                    )),
                    // the plain scorer cannot read it either
                    Err(e) => Some(format!("{rel}: {e:#}")),
                }
            })
            .collect();
        let tus: Vec<(&str, Vec<&Target>)> = tus.into_iter().collect();
        let from_tus: Vec<String> = tus
            .par_iter()
            .flat_map_iter(|(sp, ts)| {
                let got = std::fs::read(root.join(sp)).ok().map(|b| sha256_bytes(&b));
                let mut out = Vec::new();
                let mut seen = BTreeSet::new();
                for t in ts {
                    let key = (t.key.build(), t.key.project.clone());
                    let Some(info) = self.packs.get(&key).and_then(|p| p.tus.get(*sp)) else {
                        out.push(format!("{sp}: no unit entry in the pack of {}", t.key));
                        continue;
                    };
                    if got != info.sha256 && seen.insert(key) {
                        out.push(format!(
                            "{sp}: sha256 {} but the artifact was built from {}",
                            got.as_deref().unwrap_or("(unreadable)"),
                            info.sha256.as_deref().unwrap_or("(unreadable)")
                        ));
                    }
                }
                out
            })
            .collect();
        problems.extend(from_tus);
        if !problems.is_empty() {
            problems.sort();
            problems.dedup();
            let n = problems.len();
            problems.truncate(8);
            bail!(
                "the corpus on disk is not the one the truth artifact was built from ({n} problems):\n  {}",
                problems.join("\n  ")
            );
        }
        Ok(())
    }

    /// The stable identity of every target, as the record has it.
    pub fn identities(&self, targets: &[Target]) -> HashMap<RowKey, FunctionIdentity> {
        targets
            .iter()
            .filter_map(|t| Some((t.key.clone(), self.records.get(&t.key)?.identity.clone())))
            .collect()
    }

    /// `dataset::binary_imports` from the packs.
    pub fn imports_map(&self, targets: &[Target]) -> dataset::ImportsMap {
        let mut out = dataset::ImportsMap::new();
        for t in targets {
            let Some(bin) = &t.binary_path else { continue };
            if out.contains_key(bin) {
                continue;
            }
            let info = self
                .packs
                .get(&(t.key.build(), t.key.project.clone()))
                .and_then(|p| p.binaries.get(&t.key.binary));
            if let Some(i) = info {
                let fp = dataset::imports_fingerprint(&i.imports);
                out.insert(bin.clone(), (i.imports.clone(), fp));
            }
        }
        out
    }

    pub fn signature(&self, key: &RowKey) -> Option<Signature> {
        self.records.get(key)?.signature.clone()
    }

    /// `dataset::compiler_clones` from the records.
    pub fn compiler_clones(&self, targets: &[Target]) -> HashMap<RowKey, String> {
        targets
            .iter()
            .filter_map(|t| {
                let c = self.records.get(&t.key)?.compiler_clone.clone()?;
                Some((t.key.clone(), c))
            })
            .collect()
    }

    /// `dataset::tu_truth` for the targets `ts` of one TU, from the records.
    pub fn tu_truth(&self, ts: &[&Target]) -> TuTruth {
        let mut tt = TuTruth::default();
        for (i, t) in ts.iter().enumerate() {
            let Some(r) = self.records.get(&t.key) else {
                continue;
            };
            if i == 0 {
                if let Some(info) = self
                    .packs
                    .get(&(t.key.build(), t.key.project.clone()))
                    .and_then(|p| p.tus.get(&t.source_path))
                {
                    tt.labels = info.labels.clone();
                    tt.labels_fp = dataset::labels_fingerprint(&tt.labels);
                }
            }
            let name = t.key.function.as_str();
            if tt.src.contains_key(name) {
                continue;
            }
            // `check` refused records that do not decode, so `ok()` here only
            // unwraps; a record cannot turn into a `source_missing` row
            let src = r.source_truth.as_ref().and_then(|s| {
                Some((
                    s.graph.graph().ok()?,
                    s.features.features().ok()?,
                    s.fingerprint.clone(),
                ))
            });
            tt.src.insert(name.to_string(), src);
            tt.joern.insert(
                name.to_string(),
                r.joern_graph.as_ref().and_then(|g| g.graph().ok()),
            );
        }
        tt
    }

    /// The truth a report's denominator needs, without the heavy parts. A
    /// compiler clone is in no denominator (`dataset::COMPILER_CLONE`): its
    /// row has no source graph, and neither has it here.
    pub fn corpus_truth(&self) -> Vec<(RowKey, SourceGraph, Option<TextScore>)> {
        let mut v: Vec<_> = self
            .records
            .values()
            .filter(|r| r.compiler_clone.is_none())
            .filter_map(|r| Some((r.key.clone(), r.source_graph?, r.text_truth)))
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }
}

// --------------------------------------------------------------- building

/// Where a unit's truth file is, relative to the corpus root (what the corpus
/// manifest names).
fn truth_rel(root: &Path, u: &crate::corpus::Unit) -> String {
    if root.join("truth").is_dir() {
        format!("truth/{}/{}/targets.json", u.build, u.targets.project)
    } else {
        let dir = u.binaries.strip_suffix("/binaries").unwrap_or(&u.binaries);
        format!("{dir}/manifest.json")
    }
}

/// sha256 of the uncompressed manifest.
pub fn manifest_sha256(path: &Path) -> Result<String> {
    let mut raw = Vec::new();
    let mut r = crate::rows::open_lines(path)?;
    r.read_to_end(&mut raw)?;
    Ok(sha256_bytes(&raw))
}

/// The manifest's sha256 by path, for checking the inputs.
struct Pins {
    by_path: HashMap<String, String>,
    /// the manifest's truth files: what a complete artifact has a pack for
    truth_files: BTreeSet<String>,
}

impl Pins {
    fn read(manifest: &Path) -> Result<Pins> {
        let entries = crate::manifest::read(manifest)?;
        Ok(Pins {
            truth_files: entries
                .iter()
                .filter(|e| e.kind == "ground_truth")
                .map(|e| e.path.clone())
                .collect(),
            by_path: entries.into_iter().map(|e| (e.path, e.sha256)).collect(),
        })
    }

    fn check(&self, rel: &str, got: &str) -> Result<()> {
        match self.by_path.get(rel) {
            None => bail!("{rel} is not in the corpus manifest"),
            Some(want) if want != got => {
                bail!("{rel}: sha256 {got} is not the manifest's {want}")
            }
            Some(_) => Ok(()),
        }
    }
}

struct BinaryTruth {
    info: BinaryInfo,
    per: Vec<PerTarget>,
}

/// The record of a function's instruction-start index: what `evidence::starts_in`
/// indexed, every range of it. An empty range at the entry ends at the entry.
fn starts_rec(st: &crate::evidence::Starts, entry: u64) -> StartsRec {
    let end = crate::dwarf::entry_part(entry, st.parts()).map_or(entry, |(_, end)| end);
    let mut bytes = Vec::new();
    for a in st.addresses() {
        bytes.extend_from_slice(&a.to_le_bytes());
    }
    StartsRec {
        digest: sha256_bytes(&bytes),
        count: st.addresses().len() as u32,
        end,
        other_parts: st
            .parts()
            .iter()
            .copied()
            .filter(|&(a, b)| !(a <= entry && entry < b))
            .collect(),
        parts: st.parts().to_vec(),
        addresses: st.addresses().to_vec(),
    }
}

/// What a binary says about one target.
struct PerTarget {
    key: RowKey,
    identity: FunctionIdentity,
    resolved: Resolved,
    ranges: Vec<(u64, u64)>,
    signature: Option<Signature>,
    starts: Option<StartsRec>,
    compiler_clone: Option<String>,
}

/// Everything the unstripped binary says about its targets, from one read.
fn binary_truth(root: &Path, rel: &str, ts: &[&Target]) -> Result<BinaryTruth> {
    let p = root.join(rel);
    let data = std::fs::read(&p).with_context(|| format!("truth: read {}", p.display()))?;
    let got = sha256_bytes(&data);
    if let Some(t) = ts.iter().find(|t| t.binary_sha256 != got) {
        bail!(
            "truth: {} has sha256 {got}, the corpus's truth says {}",
            p.display(),
            t.binary_sha256
        );
    }
    let file = crate::evidence::InstructionFile::new(&data)
        .with_context(|| format!("truth: DWARF subprograms of {}", p.display()))?;
    let (subs, sigs, ranges) = crate::dwarf::with_dwarf(file.file(), |dwarf| {
        let subs = crate::dwarf::subprograms_from(dwarf)
            .with_context(|| format!("truth: DWARF subprograms of {}", p.display()))?;
        let sigs = {
            let _s = profile::span(Stage::DwarfSignatures);
            crate::dwarf::signatures_from(dwarf, object::Object::architecture(file.file()))
                .unwrap_or_default()
        };
        let ranges = {
            let _s = profile::span(Stage::DwarfRanges);
            crate::dwarf::ranges_from(dwarf)
                .with_context(|| format!("truth: DWARF ranges of {}", p.display()))?
        };
        Ok((subs, sigs, ranges))
    })
    .with_context(|| format!("truth: DWARF of {}", p.display()))?;
    let imports = crate::recovery::imports(&data)
        .with_context(|| format!("truth: dynamic symbols of {}", p.display()))?;
    let symbols = crate::identity::function_symbols(&data)
        .with_context(|| format!("truth: symbols of {}", p.display()))?;
    let mut per = Vec::new();
    for t in ts {
        let address = t.address.unwrap_or(0);
        let (id, hit, how) = dataset::resolve_target(&subs, t, &p)?;
        let starts = t.address.and_then(|low| {
            let parts = ranges.get(&low).map(Vec::as_slice);
            let st = file.starts(&t.key.arch, low, parts)?;
            Some(starts_rec(&st, low))
        });
        // C and C++ symbols (`identity::compiler_clone`); no other language's
        let at_entry = symbols
            .get(&address)
            .filter(|_| crate::identity::clone_rule_applies(t.language))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        per.push(PerTarget {
            key: t.key.clone(),
            identity: id,
            resolved: how,
            ranges: hit.map(|s| s.ranges.clone()).unwrap_or_default(),
            signature: sigs.get(&address).cloned(),
            starts,
            compiler_clone: crate::identity::compiler_clone(at_entry).map(String::from),
        });
    }
    Ok(BinaryTruth {
        info: BinaryInfo {
            path: rel.to_string(),
            sha256: got,
            imports,
        },
        per,
    })
}

/// A TU's truth, built by the scorer's own code (`dataset::tu_truth`).
struct TuBuilt {
    sha256: Option<String>,
    truth: TuTruth,
}

/// Options of [`build`].
#[derive(Default)]
pub struct BuildOptions<'a> {
    /// only these arch-qualified builds (all when empty); the artifact then
    /// says it is not complete
    pub builds: &'a [String],
    /// check every input's sha256 against this corpus manifest
    pub manifest: Option<&'a Path>,
    /// worker threads (0: all cores); the bytes do not depend on it
    pub jobs: usize,
}

/// Build the artifact for the corpus at `root` into `out` (which must not
/// exist). Returns its header.
pub fn build(root: &Path, out: &Path, opts: &BuildOptions) -> Result<Header> {
    ensure!(
        !out.exists(),
        "{} exists: a truth artifact is immutable and never overwritten; write to a new path",
        out.display()
    );
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let stage = tempfile::Builder::new()
        .prefix(".truth-partial-")
        .tempdir_in(parent)
        .context("create the staging directory")?;
    let header = build_into(root, stage.path(), opts)?;
    // the staging directory becomes the artifact in one rename
    let kept = stage.keep();
    std::fs::rename(&kept, out).with_context(|| {
        format!(
            "move {} to {} (the staged artifact stays in the first)",
            kept.display(),
            out.display()
        )
    })?;
    Ok(header)
}

fn build_into(root: &Path, dir: &Path, opts: &BuildOptions) -> Result<Header> {
    let pins = match opts.manifest {
        Some(m) => Some(Pins::read(m)?),
        None => None,
    };
    let all_units = crate::corpus::units(root)?;
    let mut units: Vec<&crate::corpus::Unit> = all_units
        .iter()
        .filter(|u| opts.builds.is_empty() || opts.builds.contains(&u.build))
        .collect();
    ensure!(!units.is_empty(), "no unit of the corpus matches --builds");
    units.sort_by(|a, b| (&a.build, &a.targets.project).cmp(&(&b.build, &b.targets.project)));
    for b in opts.builds {
        ensure!(
            all_units.iter().any(|u| &u.build == b),
            "build {b} is not in the corpus"
        );
    }
    let mut targets = dataset::targets(root)?;
    if !opts.builds.is_empty() {
        targets.retain(|t| opts.builds.contains(&t.key.build()));
    }
    // the truth files as they are on disk (what the manifest records)
    let mut truth_files: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let mut truth_lines = Vec::new();
    for u in &all_units {
        let rel = truth_rel(root, u);
        let bytes = std::fs::read(root.join(&rel)).with_context(|| format!("read {rel}"))?;
        let sha = sha256_bytes(&bytes);
        if let Some(p) = &pins {
            p.check(&rel, &sha)?;
        }
        truth_lines.push(format!("{rel} {sha}"));
        truth_files.insert((u.build.clone(), u.targets.project.clone()), (rel, sha));
    }
    truth_lines.sort();
    let corpus_truth_sha256 = sha256_bytes(truth_lines.join("\n").as_bytes());

    // deep source nesting overflows a default thread stack (as in scoring)
    let pool = rayon::ThreadPoolBuilder::new()
        .stack_size(512 << 20)
        .num_threads(opts.jobs)
        .build()?;
    let _t = profile::phase(Stage::TruthBuild);

    // 1. every translation unit once, whatever builds share it
    let mut by_tu: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
    for t in &targets {
        by_tu.entry(t.source_path.as_str()).or_default().push(t);
    }
    let built: Vec<(&str, TuBuilt)> = pool.install(|| {
        by_tu
            .par_iter()
            .map(|(sp, ts)| {
                let sha256 = std::fs::read(root.join(sp)).ok().map(|b| sha256_bytes(&b));
                let mut truth = dataset::tu_truth_of(root, sp, ts);
                // the Joern graphs of the TU's other functions are not needed
                let wanted: BTreeSet<&str> = ts.iter().map(|t| t.key.function.as_str()).collect();
                truth.joern.retain(|k, _| wanted.contains(k.as_str()));
                (*sp, TuBuilt { sha256, truth })
            })
            .collect()
    });
    let tus: HashMap<&str, TuBuilt> = built.into_iter().collect();
    // an unreadable translation unit is a corpus that is not what the manifest
    // pins (and would make every function of it a gap): never recorded as one
    for (sp, t) in &tus {
        let Some(sha) = &t.sha256 else {
            bail!("truth: cannot read the translation unit {sp}");
        };
        if let Some(p) = &pins {
            p.check(sp, sha)?;
        }
    }

    // 2. one pack per (build, project)
    let mut by_pack: BTreeMap<(String, String), Vec<&Target>> = BTreeMap::new();
    for t in &targets {
        by_pack
            .entry((t.key.build(), t.key.project.clone()))
            .or_default()
            .push(t);
    }
    let language = targets.first().map(|t| t.language).unwrap_or_default();
    let scorer = score::scorer_of(language);
    let metrics_rev = dataset::METRICS_REV.to_string();
    let entries: Vec<Result<PackEntry>> = pool.install(|| {
        by_pack
            .par_iter()
            .map(|((build, project), ts)| {
                let mut by_bin: BTreeMap<&str, Vec<&Target>> = BTreeMap::new();
                for t in ts {
                    let Some(b) = &t.binary_path else {
                        bail!("{}: the target has no binary", t.key);
                    };
                    by_bin.entry(b.as_str()).or_default().push(t);
                }
                let mut binaries = BTreeMap::new();
                let mut per_target: HashMap<RowKey, _> = HashMap::new();
                for (rel, bts) in &by_bin {
                    let bt = binary_truth(root, rel, bts)?;
                    if let Some(p) = &pins {
                        p.check(rel, &bt.info.sha256)?;
                    }
                    binaries.insert(bts[0].key.binary.clone(), bt.info);
                    for x in bt.per {
                        per_target.insert(x.key.clone(), x);
                    }
                }
                let mut tu_info = BTreeMap::new();
                let mut records = Vec::new();
                for t in ts {
                    let tu = &tus[t.source_path.as_str()];
                    tu_info
                        .entry(t.source_path.clone())
                        .or_insert_with(|| TuInfo {
                            sha256: tu.sha256.clone(),
                            labels: tu.truth.labels.clone(),
                        });
                    let PerTarget {
                        identity: id,
                        resolved: how,
                        ranges,
                        signature,
                        starts,
                        compiler_clone,
                        ..
                    } = per_target
                        .remove(&t.key)
                        .with_context(|| format!("no binary truth for {}", t.key))?;
                    let name = t.key.function.as_str();
                    let src = tu.truth.src.get(name).and_then(|s| s.as_ref());
                    let jg = tu.truth.joern.get(name).and_then(|g| g.as_ref());
                    let info = &binaries[&t.key.binary];
                    let names = crate::recovery::Names {
                        imports: info.imports.clone(),
                        labels: tu.truth.labels.clone(),
                    };
                    let source_graph = src.map(|(sg, _, _)| SourceGraph {
                        nodes: sg.nodes() as u32,
                        edges: sg.edges.len() as u32,
                        joern_nodes: jg.map(|g| g.nodes() as u32),
                        joern_edges: jg.map(|g| g.edges.len() as u32),
                    });
                    let dm = DataModel::for_arch(&t.key.arch);
                    records.push(Record {
                        key: t.key.clone(),
                        identity: id,
                        resolved: how,
                        arch: t.key.arch.clone(),
                        data_model: DataModelRec {
                            long: dm.long,
                            ptr: dm.ptr,
                            long_double: dm.long_double,
                        },
                        source: t.source.clone(),
                        source_path: t.source_path.clone(),
                        source_truth: src.map(|(sg, sf, fp)| SourceTruth {
                            fingerprint: fp.clone(),
                            graph: GraphRec::of(sg),
                            features: FeaturesRec::of(sf),
                        }),
                        source_graph,
                        joern_graph: jg.map(GraphRec::of),
                        text_truth: src
                            .filter(|_| language.has_text_truth())
                            .map(|(_, sf, _)| TextScore::truth_only(sf, &names)),
                        signature,
                        binary: BinaryRec {
                            sha256: t.binary_sha256.clone(),
                            entry: t.address.unwrap_or(0),
                            ranges,
                        },
                        instruction_starts: starts,
                        compiler_clone,
                        scorer: scorer.clone(),
                        metrics_rev: metrics_rev.clone(),
                    });
                }
                records.sort_by(|a, b| a.key.cmp(&b.key));
                let header = PackHeader {
                    format: FORMAT.to_string(),
                    build: build.clone(),
                    project: project.clone(),
                    binaries,
                    tus: tu_info,
                };
                let bytes = pack_bytes(&header, &records)?;
                let path = format!("packs/{build}/{project}.jsonl.gz");
                let full = dir.join(&path);
                std::fs::create_dir_all(full.parent().unwrap())?;
                std::fs::write(&full, gz(&bytes)?)
                    .with_context(|| format!("write {}", full.display()))?;
                let (truth_file, truth_sha256) = truth_files
                    .get(&(build.clone(), project.clone()))
                    .cloned()
                    .with_context(|| format!("no truth file for {build}/{project}"))?;
                Ok(PackEntry {
                    build: build.clone(),
                    project: project.clone(),
                    path,
                    records: records.len(),
                    compiler_clones: records
                        .iter()
                        .filter(|r| r.compiler_clone.is_some())
                        .count(),
                    content_sha256: sha256_bytes(&bytes),
                    truth_file,
                    truth_sha256,
                })
            })
            .collect()
    });
    let mut packs = Vec::new();
    for e in entries {
        packs.push(e?);
    }
    packs.sort_by(|a, b| a.path.cmp(&b.path));
    let builds: Vec<String> = units
        .iter()
        .map(|u| u.build.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut header = Header {
        format: FORMAT.to_string(),
        language,
        scorer,
        metrics_rev,
        corpus_truth_sha256,
        manifest_sha256: opts.manifest.map(manifest_sha256).transpose()?,
        // every unit of the root, and with a manifest every truth file of the
        // corpus it pins (a partial download is not the corpus)
        complete: units.len() == all_units.len()
            && pins.as_ref().is_none_or(|p| {
                p.truth_files
                    == truth_files
                        .values()
                        .map(|(rel, _)| rel.clone())
                        .collect::<BTreeSet<_>>()
            }),
        builds,
        targets: packs.iter().map(|p| p.records).sum(),
        compiler_clones: packs.iter().map(|p| p.compiler_clones).sum(),
        packs,
        digest: String::new(),
    };
    header.digest = header_digest(&header)?;
    let mut text = serde_json::to_vec_pretty(&header)?;
    text.push(b'\n');
    std::fs::write(dir.join(HEADER_FILE), text)?;
    Ok(header)
}

// -------------------------------------------------------------- verifying

/// Check an artifact on its own and, as far as given, against the corpus
/// manifest and the corpus itself. Returns the problems, sorted; empty means
/// verified.
///
/// * always: the header's digest, every pack's content hash and record ids,
///   record counts, the scorer, no file that is not listed;
/// * `manifest`: every truth file, translation unit and binary the packs name
///   has the manifest's sha256, and a `complete` artifact has a pack for every
///   truth file of the manifest;
/// * `corpus`: the artifact is rebuilt from the corpus and must be identical
///   (the instruction-start digests included).
pub fn verify(
    dir: &Path,
    manifest: Option<&Path>,
    corpus: Option<&Path>,
    pin: Option<&str>,
) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let header = read_header(dir)?;
    if let Some(pin) = pin {
        if header.digest != pin {
            problems.push(format!("digest {} but {pin} is pinned", header.digest));
        }
    }
    if header.scorer != score::scorer_of(header.language) {
        problems.push(format!(
            "built by scorer {}, this is {} (still verified as written)",
            header.scorer,
            score::scorer_of(header.language)
        ));
    }
    let mut listed: BTreeSet<String> = BTreeSet::new();
    listed.insert(HEADER_FILE.to_string());
    let mut targets = 0;
    let mut clones = 0;
    let mut packs = Vec::new();
    for e in &header.packs {
        listed.insert(e.path.clone());
        let pack = match read_pack(&dir.join(&e.path)) {
            Ok(p) => p,
            Err(err) => {
                problems.push(format!("{}: {err:#}", e.path));
                continue;
            }
        };
        if pack.content_sha256 != e.content_sha256 {
            problems.push(format!(
                "{}: content sha256 differs from the header",
                e.path
            ));
        }
        if pack.records.len() != e.records {
            problems.push(format!(
                "{}: {} records, the header says {}",
                e.path,
                pack.records.len(),
                e.records
            ));
        }
        if pack.header.build != e.build || pack.header.project != e.project {
            problems.push(format!("{}: describes another build or project", e.path));
        }
        let flagged = pack
            .records
            .iter()
            .filter(|r| r.compiler_clone.is_some())
            .count();
        if flagged != e.compiler_clones {
            problems.push(format!(
                "{}: {flagged} compiler clones, the header says {}",
                e.path, e.compiler_clones
            ));
        }
        clones += flagged;
        let mut keys = BTreeSet::new();
        for r in &pack.records {
            if !keys.insert(&r.key) {
                problems.push(format!("{}: {} twice", e.path, r.key));
            }
            if r.key.build() != e.build || r.key.project != e.project {
                problems.push(format!("{}: {} belongs to another pack", e.path, r.key));
            }
            if r.scorer != header.scorer || r.metrics_rev != header.metrics_rev {
                problems.push(format!("{}: {} was built by another scorer", e.path, r.key));
            }
            if let Some(st) = &r.source_truth {
                if let Err(err) = st.features.features() {
                    problems.push(format!("{}: {} features: {err:#}", e.path, r.key));
                }
            }
            if let Some(Err(err)) = r.joern_graph.as_ref().map(GraphRec::graph) {
                problems.push(format!("{}: {} Joern graph: {err:#}", e.path, r.key));
            }
            // the redundant fields must agree with what they summarise
            if let Some(st) = &r.source_truth {
                match (st.graph.graph(), r.source_graph) {
                    (Ok(g), Some(sg))
                        if g.nodes() as u32 == sg.nodes && g.edges.len() as u32 == sg.edges => {}
                    _ => problems.push(format!(
                        "{}: {} counts differ from its graph",
                        e.path, r.key
                    )),
                }
            } else if r.source_graph.is_some() {
                problems.push(format!("{}: {} has counts without a graph", e.path, r.key));
            }
            if let Some(index) = &r.instruction_starts {
                if let Err(err) = index.decode(r.binary.entry) {
                    problems.push(format!("{}: {} instruction index: {err:#}", e.path, r.key));
                }
            }
            if r.identity.binary_sha256 != r.binary.sha256 {
                problems.push(format!(
                    "{}: {} identity is of another binary",
                    e.path, r.key
                ));
            }
        }
        targets += pack.records.len();
        packs.push((e, pack));
    }
    if targets != header.targets {
        problems.push(format!(
            "{targets} records, the header says {}",
            header.targets
        ));
    }
    if clones != header.compiler_clones {
        problems.push(format!(
            "{clones} compiler clones, the header says {}",
            header.compiler_clones
        ));
    }
    let mut files = Vec::new();
    crate::rows::walk_sorted(dir, &mut |p| files.push(p.to_path_buf()))?;
    for f in files {
        let rel = f
            .strip_prefix(dir)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        if !listed.contains(&rel) {
            problems.push(format!("unlisted {rel}"));
        }
    }
    if let Some(m) = manifest {
        let pins = Pins::read(m)?;
        let msha = manifest_sha256(m)?;
        if header.manifest_sha256.as_deref().is_some_and(|h| h != msha) {
            problems.push(format!(
                "built against manifest {}, this one is {msha}",
                header.manifest_sha256.as_deref().unwrap_or_default()
            ));
        }
        for (e, pack) in &packs {
            if let Err(err) = pins.check(&e.truth_file, &e.truth_sha256) {
                problems.push(format!("{}: {err:#}", e.path));
            }
            for b in pack.header.binaries.values() {
                if let Err(err) = pins.check(&b.path, &b.sha256) {
                    problems.push(format!("{}: {err:#}", e.path));
                }
            }
            for (sp, tu) in &pack.header.tus {
                match &tu.sha256 {
                    Some(sha) => {
                        if let Err(err) = pins.check(sp, sha) {
                            problems.push(format!("{}: {err:#}", e.path));
                        }
                    }
                    None => problems.push(format!("{}: unit {sp} was unreadable", e.path)),
                }
            }
        }
        let have: BTreeSet<&str> = header.packs.iter().map(|p| p.truth_file.as_str()).collect();
        let want: BTreeSet<&str> = pins.truth_files.iter().map(String::as_str).collect();
        for missing in want.difference(&have) {
            if header.complete {
                problems.push(format!("complete, but no pack for {missing}"));
            }
        }
        for extra in have.difference(&want) {
            problems.push(format!(
                "a pack for {extra}, which the manifest does not list"
            ));
        }
    }
    if let Some(root) = corpus {
        let tmp = tempfile::tempdir()?;
        let out = tmp.path().join("rebuilt");
        let builds = if header.complete {
            Vec::new()
        } else {
            header.builds.clone()
        };
        let again = build(
            root,
            &out,
            &BuildOptions {
                builds: &builds,
                manifest,
                jobs: 0,
            },
        )?;
        if again.digest != header.digest {
            for (a, b) in again.packs.iter().zip(&header.packs) {
                if a.content_sha256 != b.content_sha256 {
                    problems.push(format!(
                        "{}: differs from the pack rebuilt from the corpus",
                        a.path
                    ));
                }
            }
            problems.push(format!(
                "digest {} but the corpus gives {}",
                header.digest, again.digest
            ));
        }
    }
    problems.sort();
    problems.dedup();
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::tests::tree;
    use crate::dataset::{rescore, rescore_with_truth, ScoreCache};
    use std::path::PathBuf;

    #[test]
    fn graph_roundtrip_is_debug_identical() {
        let g = Graph {
            labels: vec![Label::Entry, Label::Block, Label::Exit],
            edges: vec![(0, 1), (1, 2)],
        };
        let back = GraphRec::of(&g).graph().unwrap();
        assert_eq!(format!("{g:?}"), format!("{back:?}"));
        assert!(GraphRec {
            labels: vec![9],
            edges: vec![]
        }
        .graph()
        .is_err());
    }

    #[test]
    fn features_roundtrip_keeps_the_fields_the_scorer_json_skips() {
        let mut f = Features {
            goto: 1,
            labels: 2,
            returns: 3,
            ifs: 4,
            loops: 5,
            switches: 6,
            cases: 7,
            logical_and: 8,
            logical_or: 9,
            ternary: 10,
            indirect_calls: 11,
            parse_errors: 12,
            members: 13,
            ..Default::default()
        };
        f.calls.insert("memcpy".into(), 2);
        f.int_constants.insert(-5, 1);
        f.int_constants.insert(i128::from(u64::MAX) + 7, 2);
        f.strings.insert(b"a\0\xffb".to_vec(), 3);
        f.call_args.insert(("memcpy".into(), 3), 2);
        let rec = FeaturesRec::of(&f);
        let json = serde_json::to_string(&rec).unwrap();
        let back = serde_json::from_str::<FeaturesRec>(&json)
            .unwrap()
            .features()
            .unwrap();
        assert_eq!(f, back);
        assert_eq!(format!("{f:?}"), format!("{back:?}"));
    }

    fn opts() -> BuildOptions<'static> {
        BuildOptions {
            builds: &[],
            manifest: None,
            jobs: 1,
        }
    }

    /// A fixture corpus and its artifact.
    fn built(d: &Path) -> (PathBuf, Header) {
        tree(d);
        let out = d.join("art");
        let h = build(d, &out, &opts()).unwrap();
        (out, h)
    }

    fn open(dir: &Path) -> Store {
        Store::open(dir, &[], None).unwrap()
    }

    fn score_with(d: &Path, s: &Store) -> Result<Vec<crate::rows::Row>> {
        rescore_with_truth(d, "t", None, 1000, &ScoreCache::default(), &[], s)
    }

    #[test]
    fn rescore_opens_only_selected_project_packs() {
        let d = tempfile::tempdir().unwrap();
        let (out, mut h) = built(d.path());
        let mut unrelated = h.packs[0].clone();
        unrelated.project = "unrelated".into();
        unrelated.path = format!("packs/{}/unrelated.jsonl.gz", unrelated.build);
        h.packs.push(unrelated);
        h.digest = header_digest(&h).unwrap();
        std::fs::write(
            out.join(HEADER_FILE),
            serde_json::to_vec_pretty(&h).unwrap(),
        )
        .unwrap();
        assert!(Store::open(&out, &[], Some(&h.digest)).is_err());
        let targets = dataset::targets(d.path()).unwrap();
        let scoped = Store::open_for_targets(&out, &[], Some(&h.digest), &targets).unwrap();
        scoped.check(&targets).unwrap();
        let plain = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let rows = score_with(d.path(), &scoped).unwrap();
        let bytes = |rows: &[crate::rows::Row]| serde_json::to_vec(rows).unwrap();
        assert_eq!(bytes(&plain), bytes(&rows));
    }

    #[test]
    fn pinned_index_matches_decoder_and_preserves_all_rows() {
        let d = tempfile::tempdir().unwrap();
        let (out, h) = built(d.path());
        let targets = dataset::targets(d.path()).unwrap();
        let store = Store::open(&out, &[], Some(&h.digest)).unwrap();
        store.check(&targets).unwrap();
        store.check_inputs(d.path(), &targets).unwrap();
        let cached = store.instruction_starts(&targets).unwrap().unwrap();
        let plain = dataset::instruction_starts(d.path(), &targets).unwrap();
        assert_eq!(cached.len(), plain.len());
        for (key, starts) in &plain {
            assert_eq!(cached[key].parts(), starts.parts());
            assert_eq!(cached[key].addresses(), starts.addresses());
        }
        let cold = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let warm = score_with(d.path(), &store).unwrap();
        assert_eq!(
            serde_json::to_vec(&cold).unwrap(),
            serde_json::to_vec(&warm).unwrap()
        );

        let forged = forge(&out, 0, |pack| {
            let rec = pack
                .records
                .iter_mut()
                .find_map(|r| r.instruction_starts.as_mut())
                .unwrap();
            rec.digest = "wrong".into();
        });
        assert!(Store::open(&out, &[], Some(&h.digest)).is_err());
        let corrupt = Store::open(&out, &[], Some(&forged)).unwrap();
        assert!(corrupt.instruction_starts(&targets).is_err());
    }

    /// Rewrite one pack and the header around it consistently: ids, content
    /// hash and digest all recomputed, as a forger would.
    fn forge(dir: &Path, which: usize, f: impl FnOnce(&mut Pack)) -> String {
        let mut h = read_header(dir).unwrap();
        let path = dir.join(&h.packs[which].path);
        let mut pack = read_pack(&path).unwrap();
        f(&mut pack);
        let bytes = pack_bytes(&pack.header, &pack.records).unwrap();
        std::fs::write(&path, gz(&bytes).unwrap()).unwrap();
        h.packs[which].content_sha256 = sha256_bytes(&bytes);
        h.digest = header_digest(&h).unwrap();
        std::fs::write(
            dir.join(HEADER_FILE),
            serde_json::to_vec_pretty(&h).unwrap(),
        )
        .unwrap();
        h.digest
    }

    /// The truth names a compiler clone at a target's entry and nothing at a
    /// function's own (`tests/fixtures/clones`: gcc emitted `scale` only as
    /// `scale.constprop.0`, and `both` as itself and as a clone). A split
    /// function (`split`, no `low_pc`) has its DWARF signature, and an index
    /// of its hot part (where `end` is) and of its cold part (`other_parts`).
    #[test]
    fn a_compiler_clone_is_recorded_with_the_symbol_that_names_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clones");
        let rel = "clones-x86_64.elf";
        let sha = sha256_bytes(&std::fs::read(root.join(rel)).unwrap());
        let target = |name: &str, address: u64| Target {
            key: RowKey {
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: "O2".into(),
                binary: "clones".into(),
                function: name.into(),
            },
            address: Some(address),
            source_path: "clones.c".into(),
            source: "clones.c".into(),
            binary_path: Some(rel.into()),
            flags: "-O2".into(),
            binary_sha256: sha.clone(),
            truth_die: None,
            language: Default::default(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let ts = [
            target("scale", 0x401120),
            target("both", 0x4010a0),
            target("split", 0x401150),
        ];
        let refs: Vec<&Target> = ts.iter().collect();
        let bt = binary_truth(&root, rel, &refs).unwrap();
        let by: BTreeMap<&str, &PerTarget> = bt
            .per
            .iter()
            .map(|p| (p.key.function.as_str(), p))
            .collect();
        assert_eq!(
            by["scale"].compiler_clone.as_deref(),
            Some("scale.constprop.0")
        );
        assert_eq!(by["scale"].resolved, Resolved::Name);
        assert_eq!(by["both"].compiler_clone, None);
        assert_eq!(by["split"].compiler_clone, None);
        assert!(by["split"].signature.is_some());
        let hot = by["split"].ranges.iter().find(|r| r.0 == 0x401150).unwrap();
        let st = by["split"].starts.as_ref().unwrap();
        assert_eq!(st.end, hot.1);
        // and its cold part is indexed too (M2-D18)
        let cold: Vec<(u64, u64)> = by["split"]
            .ranges
            .iter()
            .copied()
            .filter(|r| r != hot)
            .collect();
        assert_eq!(st.other_parts, cold);
        // a contiguous function's record has no other part
        assert!(by["both"].starts.as_ref().unwrap().other_parts.is_empty());
    }

    /// M2-D18: `split` of `tests/fixtures/clones` is one function in two
    /// parts, hot `[0x401150, 0x401167)` (the entry) and cold
    /// `[0x401009, 0x401036)`, with `main` and five more functions between
    /// them and `rare` before them. Both parts are indexed: an address in the
    /// cold part counts, and an output whose only evidence is there is scored.
    /// An address of a later function (`main`, `both`), of an earlier one
    /// (`rare`) or inside a cold instruction is still dropped, and an output
    /// with only those is not scored. The same rows with the truth artifact,
    /// whose record lists the cold part.
    #[test]
    fn evidence_in_the_cold_part_of_a_split_function_counts() {
        let code = "int split(int a, int b)\n{\n  g = a;\n  return a + b;\n}\n".to_string();
        // two cold-part starts; main, both, rare, the middle of a cold instruction
        let foreign = vec![0x401040, 0x4010a0, 0x401000, 0x40100a];
        let mut mapped = vec![0x401009, 0x401031];
        mapped.extend(&foreign);
        let rows = |mapped: Vec<u64>| {
            let d = tempfile::tempdir().unwrap();
            fixture_corpus(d.path(), &[("split", 0x401150, code.clone(), mapped)]);
            let plain = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
            let out = d.path().join("art");
            build(d.path(), &out, &opts()).unwrap();
            let store = open(&out);
            let with = score_with(d.path(), &store).unwrap();
            let bytes = |rows: &[crate::rows::Row]| {
                rows.iter()
                    .map(|r| serde_json::to_string(r).unwrap())
                    .collect::<Vec<_>>()
            };
            assert_eq!(bytes(&plain), bytes(&with));
            let rec = store.record(&plain[0].key).unwrap().clone();
            (plain.into_iter().next().unwrap(), rec)
        };
        let (row, rec) = rows(mapped);
        let ev = row.evidence.clone().unwrap();
        assert_eq!(
            (ev.mapped_lines, ev.valid_addresses, ev.dropped_addresses),
            (1, 2, 4)
        );
        assert_eq!(row.outcome, crate::rows::Outcome::Scored, "{:?}", row.tags);
        assert!(row.ged.is_some());
        let st = rec.instruction_starts.unwrap();
        assert_eq!(st.end, 0x401167);
        assert_eq!(st.other_parts, [(0x401009, 0x401036)]);
        // the index of both parts: 9 cold instructions, 6 hot ones
        assert_eq!(st.count, 15);
        // only addresses outside the function: nothing maps, nothing is scored
        let (row, _) = rows(foreign);
        assert_eq!(row.outcome, crate::rows::Outcome::Unscored);
        assert_eq!(row.tags, [crate::dataset::NO_LINE_MAPPINGS]);
        assert_eq!(row.evidence.unwrap().valid_addresses, 0);
    }

    /// A corpus whose binary is `tests/fixtures/clones`'s, with two targets:
    /// `scale` (only `scale.constprop.0` was emitted) and `both`; the tool
    /// printed a function for each, mapped to its entry.
    fn clone_corpus(root: &Path) {
        let code = |name: &str| {
            format!(
                "int {name}(int x, int k)\n{{\n  if (k > 2)\n    return x * k;\n  return -x;\n}}\n"
            )
        };
        fixture_corpus(
            root,
            &[
                ("scale", 0x401120, code("scale"), vec![0x401120]),
                ("both", 0x4010a0, code("both"), vec![0x4010a0]),
            ],
        );
    }

    /// A corpus whose binary is `tests/fixtures/clones`'s: one target per
    /// function (name, entry), and tool `t`'s output for it, whose line 3 maps
    /// to the addresses given.
    fn fixture_corpus(root: &Path, functions: &[(&str, u64, String, Vec<u64>)]) {
        use crate::adapters::{write_records, Record as ToolRecord};
        use crate::prepare::{PreparedBinary, PreparedBuild, SelectedFunction};
        let fx = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clones");
        let elf = std::fs::read(fx.join("clones-x86_64.elf")).unwrap();
        std::fs::create_dir_all(root.join("sources/p")).unwrap();
        std::fs::copy(fx.join("clones.c"), root.join("sources/p/0000.clones.c")).unwrap();
        let f = |name: &str, address: u64| SelectedFunction {
            name: name.into(),
            source: "clones.c".into(),
            address,
            high_pc: None,
            selection_key: String::new(),
            thumb: false,
            tu_sha256: "0000".into(),
            source_path: "sources/p/0000.clones.c".into(),
            die_offset: None,
            cu_offset: None,
            ranges: Vec::new(),
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let pb = PreparedBuild {
            language: Default::default(),
            project: "p".into(),
            arch: "x86_64".into(),
            compiler: "gcc".into(),
            config: "O2".into(),
            flags: String::new(),
            compiler_version: String::new(),
            binaries: [(
                "bin".to_string(),
                PreparedBinary {
                    sha256: sha256_bytes(&elf),
                    stripped_sha256: String::new(),
                    strip_tool: String::new(),
                    functions: functions.iter().map(|(n, a, _, _)| f(n, *a)).collect(),
                },
            )]
            .into(),
        };
        std::fs::create_dir_all(root.join("gcc-O2/binaries")).unwrap();
        std::fs::write(
            root.join("gcc-O2/manifest.json"),
            serde_json::to_vec(&pb).unwrap(),
        )
        .unwrap();
        std::fs::write(root.join("gcc-O2/binaries/bin"), &elf).unwrap();
        let records: Vec<ToolRecord> = functions
            .iter()
            .map(|(name, address, code, mapped)| ToolRecord {
                binary: "bin".into(),
                function: name.to_string(),
                address: *address,
                code: Some(code.clone()),
                error: None,
                name: None,
                knowledge_provenance: None,
                evidence: Some(crate::evidence::Evidence {
                    line_mappings: vec![crate::evidence::LineMap {
                        line: 3,
                        addresses: mapped.clone(),
                    }],
                    ..Default::default()
                }),
            })
            .collect();
        write_records(&root.join("results/t/gcc-O2/p/records.jsonl.gz"), &records).unwrap();
    }

    /// A target whose entry holds a compiler clone is a truth gap for every
    /// tool (`compiler_clone`): no source graph, nothing scored, whatever was
    /// printed; out of the report's denominator; and the same bytes with the
    /// truth artifact as without.
    #[test]
    fn a_compiler_clone_row_is_a_truth_gap_with_and_without_the_artifact() {
        let d = tempfile::tempdir().unwrap();
        clone_corpus(d.path());
        let plain = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let out = d.path().join("art");
        let h = build(d.path(), &out, &opts()).unwrap();
        assert_eq!((h.targets, h.compiler_clones), (2, 1));
        let store = open(&out);
        let with = score_with(d.path(), &store).unwrap();
        let bytes = |rows: &[crate::rows::Row]| {
            rows.iter()
                .map(|r| serde_json::to_string(r).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(bytes(&plain), bytes(&with));
        let by: BTreeMap<&str, &crate::rows::Row> =
            plain.iter().map(|r| (r.key.function.as_str(), r)).collect();
        let scale = by["scale"];
        assert_eq!(scale.tags, [crate::dataset::COMPILER_CLONE]);
        assert_eq!(scale.outcome, crate::rows::Outcome::Unscored);
        assert!(scale.source_graph.is_none() && scale.ged.is_none() && scale.types.is_none());
        assert!(scale.code_sha256.is_some());
        let st = crate::rows::Statuses::derive(scale);
        assert_eq!(st.ged, crate::rows::MetricStatus::NotMeasured);
        // the function itself is scored as any
        assert!(by["both"].source_graph.is_some());
        assert!(!by["both"].tags.iter().any(|t| t == "compiler_clone"));
        let denominator: Vec<String> = store
            .corpus_truth()
            .into_iter()
            .map(|(k, _, _)| k.function)
            .collect();
        assert_eq!(denominator, ["both"]);
    }

    /// The clone rule reads C and C++ symbols only: a Go function's symbol is
    /// a dotted name (`main.f`) by the language's own rule, which the same
    /// table read as C would call a clone. The truth and the scorer's clone
    /// set both leave it alone.
    #[test]
    fn a_dotted_symbol_of_another_language_is_no_compiler_clone() {
        use crate::identity::fixtures::{elf, Code, Die, Unit};
        use crate::language::Language;
        let (bin, offs) = elf(
            &[Unit {
                name: "main.go",
                dies: vec![Die {
                    label: "f",
                    name: Some("main.f"),
                    code: Code::Pc(0x1000, 0x20),
                    origin: None,
                }],
            }],
            &[("main.f", 0x1000)],
        );
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bin"), &bin).unwrap();
        let syms = crate::identity::function_symbols(&bin).unwrap();
        assert_eq!(
            crate::identity::compiler_clone(&syms[&0x1000]),
            Some("main.f")
        );
        let target = |language: Language| Target {
            key: RowKey {
                project: "p".into(),
                arch: "x86_64".into(),
                compiler: "gcc".into(),
                config: "O2".into(),
                binary: "bin".into(),
                function: "main.f".into(),
            },
            address: Some(0x1000),
            source_path: "main.go".into(),
            source: "main.go".into(),
            binary_path: Some("bin".into()),
            flags: String::new(),
            binary_sha256: sha256_bytes(&bin),
            truth_die: Some((offs[0][0].1, 0)),
            language,
            line: None,
            qualified_name: None,
            linkage_name: None,
        };
        let go = target(Language::Go);
        let bt = binary_truth(d.path(), "bin", &[&go]).unwrap();
        assert_eq!(bt.per[0].resolved, Resolved::Name);
        assert_eq!(bt.per[0].compiler_clone, None);
        assert!(
            dataset::compiler_clones(d.path(), std::slice::from_ref(&go))
                .unwrap()
                .is_empty()
        );
        // the same target read as C would be refused: the test can fail
        let c = target(Language::C);
        assert_eq!(dataset::compiler_clones(d.path(), &[c]).unwrap().len(), 1);
    }

    /// Owner decision 2026-12-03: a compiler clone is not recompiled, so no
    /// side-file line for it is written (a toolchain source that cannot
    /// rebuild the build still gives the function itself its line).
    #[test]
    fn a_compiler_clone_is_not_recompiled() {
        let d = tempfile::tempdir().unwrap();
        clone_corpus(d.path());
        // an LLVM directory rebuilds no gcc build: the function's line is a
        // `coverage` not-measured one, the clone's is none at all
        let tc = crate::recompile::ToolchainSource::Llvm("/nonexistent/llvm".into());
        let lines = dataset::recompile_all(d.path(), "t", &tc, None).unwrap();
        let names: Vec<&str> = lines.iter().map(|l| l.key.function.as_str()).collect();
        assert_eq!(names, ["both"]);
    }

    /// `verify` checks the clone counts against the records' flags: a pack
    /// or header count that disagrees is a problem, also when every hash was
    /// recomputed around it.
    #[test]
    fn verify_checks_the_compiler_clone_counts() {
        let d = tempfile::tempdir().unwrap();
        clone_corpus(d.path());
        let out = d.path().join("art");
        build(d.path(), &out, &opts()).unwrap();
        assert_eq!(
            verify(&out, None, None, None).unwrap(),
            Vec::<String>::new()
        );
        // a record that loses its flag: the pack's count no longer agrees
        forge(&out, 0, |p| {
            for r in &mut p.records {
                r.compiler_clone = None;
            }
        });
        let problems = verify(&out, None, None, None).unwrap();
        assert!(
            problems.iter().any(|p| p.starts_with("packs/")
                && p.ends_with(": 0 compiler clones, the header says 1")),
            "{problems:?}"
        );
        // and a header count without the packs' agreement
        let mut h = read_header(&out).unwrap();
        h.packs[0].compiler_clones = 0;
        h.compiler_clones = 5;
        h.digest = header_digest(&h).unwrap();
        std::fs::write(
            out.join(HEADER_FILE),
            serde_json::to_vec_pretty(&h).unwrap(),
        )
        .unwrap();
        let problems = verify(&out, None, None, None).unwrap();
        assert!(
            problems
                .iter()
                .any(|p| p == "0 compiler clones, the header says 5"),
            "{problems:?}"
        );
    }

    /// A binary that is not the truth's is refused by the plain scorer and
    /// so must be with an artifact, before it is decoded.
    #[test]
    fn a_swapped_binary_is_refused_with_and_without_the_artifact() {
        let d = tempfile::tempdir().unwrap();
        let (out, _) = built(d.path());
        let store = open(&out);
        let other = crate::evidence::test_elf(0x10, &[0x55, 0xb8, 2, 0, 0, 0, 0xc3]);
        std::fs::write(d.path().join("gcc-O2/binaries/bin"), other).unwrap();
        let plain = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]);
        assert!(plain.is_err(), "the plain scorer refuses it");
        let e = score_with(d.path(), &store).unwrap_err();
        assert!(
            format!("{e:#}").contains("the corpus's truth says"),
            "{e:#}"
        );
    }

    /// An edited translation unit scores against stale graphs: refused.
    #[test]
    fn a_stale_translation_unit_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let (out, _) = built(d.path());
        let store = open(&out);
        let tu = d.path().join("sources/p/0000.f.c");
        std::fs::write(
            &tu,
            "int g(int);\nint f(int a, int b)\n{\n  while (a) a--;\n  return b;\n}\n",
        )
        .unwrap();
        let plain = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let e = score_with(d.path(), &store).unwrap_err();
        assert!(
            format!("{e:#}").contains("the artifact was built from"),
            "{e:#}"
        );
        // the same edit read from the artifact would have given other rows
        assert!(plain.iter().any(|r| r.source_graph.is_some()));
        // and a TU that cannot be read is refused too, not a gap
        std::fs::remove_file(&tu).unwrap();
        assert!(score_with(d.path(), &store).is_err());
    }

    /// A record that does not decode is the artifact's fault: an error, never
    /// a `source_missing` row charged to a tool.
    #[test]
    fn a_record_that_does_not_decode_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let (out, _) = built(d.path());
        forge(&out, 0, |p| {
            p.records[0].source_truth.as_mut().unwrap().graph.labels[0] = 9;
        });
        let store = open(&out);
        let e = score_with(d.path(), &store).unwrap_err();
        assert!(format!("{e:#}").contains("does not decode"), "{e:#}");
        let problems = verify(&out, None, None, None).unwrap();
        assert!(!problems.is_empty());
        // the Joern graph and the features too
        let d2 = tempfile::tempdir().unwrap();
        let (out2, _) = built(d2.path());
        forge(&out2, 0, |p| {
            p.records[0]
                .source_truth
                .as_mut()
                .unwrap()
                .features
                .int_constants = vec![("not a number".into(), 1)];
        });
        assert!(score_with(d2.path(), &open(&out2)).is_err());
    }

    /// Records, ids, content hashes and the header's digest can all be
    /// rewritten consistently; only the digest the corpus pins tells.
    #[test]
    fn only_the_pinned_digest_catches_a_consistent_forgery() {
        let d = tempfile::tempdir().unwrap();
        let (out, h) = built(d.path());
        assert!(Store::open(&out, &[], Some(&h.digest)).is_ok());
        assert!(Store::open(&out, &[], Some(&"0".repeat(64))).is_err());
        let forged = forge(&out, 0, |p| {
            p.records[0]
                .source_truth
                .as_mut()
                .unwrap()
                .graph
                .edges
                .pop();
        });
        assert_ne!(forged, h.digest);
        // internally consistent: nothing inside it objects
        assert!(Store::open(&out, &[], None).is_ok());
        assert!(
            verify(&out, None, None, None).unwrap().is_empty()
                || verify(&out, None, None, None)
                    .unwrap()
                    .iter()
                    .all(|p| p.contains("counts"))
        );
        // the pin does
        let e = Store::open(&out, &[], Some(&h.digest)).err().unwrap();
        assert!(format!("{e:#}").contains("is pinned"), "{e:#}");
        let v = verify(&out, None, None, Some(&h.digest)).unwrap();
        assert!(v.iter().any(|p| p.contains("is pinned")), "{v:?}");
    }

    /// The band is not stored, so a change to `bands.rs` cannot make `verify`
    /// disagree with `open`.
    #[test]
    fn the_band_is_derived_not_stored() {
        let d = tempfile::tempdir().unwrap();
        let (out, _) = built(d.path());
        let pack = read_pack(
            &d.path()
                .join("art")
                .join(&read_header(&out).unwrap().packs[0].path),
        )
        .unwrap();
        let line = serde_json::to_string(&pack.records[0]).unwrap();
        assert!(!line.contains("\"band\""));
        assert_ne!(pack.records[0].band(), bands::UNKNOWN);
    }

    /// An unreadable translation unit is an error of the build.
    #[test]
    fn an_unreadable_translation_unit_stops_the_build() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        std::fs::remove_file(d.path().join("sources/p/0000.f.c")).unwrap();
        let e = build(d.path(), &d.path().join("art"), &opts()).unwrap_err();
        assert!(
            format!("{e:#}").contains("cannot read the translation unit"),
            "{e:#}"
        );
        assert!(!d.path().join("art").exists(), "nothing is left behind");
    }

    /// `check` compares the record with the corpus's truth, field by field.
    #[test]
    fn check_refuses_a_target_the_record_does_not_describe() {
        let d = tempfile::tempdir().unwrap();
        let (out, _) = built(d.path());
        let store = open(&out);
        let ts = dataset::targets(d.path()).unwrap();
        store.check(&ts).unwrap();
        let refused = |edit: &dyn Fn(&mut Target), what: &str| {
            let mut t = ts.clone();
            edit(&mut t[0]);
            let e = format!("{:#}", store.check(&t).unwrap_err());
            assert!(e.contains(what), "{e}");
        };
        refused(
            &|t| t.binary_sha256 = "0".repeat(64),
            "the record is for binary",
        );
        refused(
            &|t| t.address = Some(0x99),
            "address, source or source path",
        );
        refused(
            &|t| t.source = "other.c".into(),
            "address, source or source path",
        );
        refused(
            &|t| t.source_path = "sources/p/other.c".into(),
            "address, source or source path",
        );
        // a target with no record
        let mut t = ts.clone();
        t[0].key.function = "nope".into();
        assert!(format!("{:#}", store.check(&t).unwrap_err()).contains("no record for"));
    }

    /// One function of one TU has one truth: records that disagree are an
    /// error, not "the last one wins".
    #[test]
    fn records_of_one_function_must_agree() {
        let d = tempfile::tempdir().unwrap();
        let (out, _) = built(d.path());
        let mut store = open(&out);
        let ts = dataset::targets(d.path()).unwrap();
        store.check(&ts).unwrap();
        let k = ts[1].key.clone();
        store
            .records
            .get_mut(&k)
            .unwrap()
            .source_truth
            .as_mut()
            .unwrap()
            .fingerprint = "forged".into();
        let e = format!("{:#}", store.check(&ts).unwrap_err());
        assert!(e.contains("two different truths"), "{e}");
    }

    /// The unit's assembler names come from the artifact, and rows scored with
    /// them are the rows scored without.
    #[test]
    fn assembler_names_come_from_the_artifact() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        std::fs::write(
            d.path().join("sources/p/0000.f.c"),
            "int g(int) __asm__(\"g_asm\");\nint f(int a, int b)\n{\n  if (a && b) return g(a);\n  return 0;\n}\n",
        )
        .unwrap();
        let out = d.path().join("art");
        build(d.path(), &out, &opts()).unwrap();
        let store = open(&out);
        let ts = dataset::targets(d.path()).unwrap();
        let refs: Vec<&Target> = ts.iter().collect();
        let want = dataset::tu_truth(
            d.path(),
            &ts[0].source_path,
            ts.iter().map(|t| t.key.function.as_str()),
        );
        assert!(!want.labels.is_empty(), "the fixture declares an asm name");
        let got = store.tu_truth(&refs);
        assert_eq!(got.labels, want.labels);
        assert_eq!(got.labels_fp, want.labels_fp);
        let plain = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[]).unwrap();
        let from = score_with(d.path(), &store).unwrap();
        let j = |r: &[crate::rows::Row]| serde_json::to_string(r).unwrap();
        assert_eq!(j(&plain), j(&from));
    }

    /// A row's own source graph wins over the corpus truth.
    #[test]
    fn a_row_wins_over_the_corpus_truth() {
        let d = tempfile::tempdir().unwrap();
        tree(d.path());
        let mut row = rescore(d.path(), "t", None, 1000, &ScoreCache::default(), &[])
            .unwrap()
            .remove(0);
        row.key.project = "row-precedence".into();
        let g = |n| SourceGraph {
            nodes: n,
            ..Default::default()
        };
        row.source_graph = Some(g(3));
        let recovery = |n| crate::recovery::Recovery {
            truth: n,
            output: 0,
            matched: 0,
        };
        let text = |n| TextScore {
            members: recovery(n),
            ..Default::default()
        };
        row.text = Some(text(1));
        crate::rows::install_corpus_truth([(row.key.clone(), g(7), Some(text(5)))]);
        let per: BTreeMap<String, crate::rows::Row> = [("t".to_string(), row.clone())].into();
        assert_eq!(
            crate::rows::source_graph_for(&row.key, &per).map(|g| g.nodes),
            Some(3)
        );
        assert_eq!(
            crate::rows::text_truth_for(&row.key, &per).map(|t| t.members.truth),
            Some(1)
        );
        // without a row it is the corpus truth
        let none = BTreeMap::new();
        assert_eq!(
            crate::rows::source_graph_for(&row.key, &none).map(|g| g.nodes),
            Some(7)
        );
        assert_eq!(
            crate::rows::text_truth_for(&row.key, &none).map(|t| t.members.truth),
            Some(5)
        );
    }
}
