//! RE-track truth (`freshbench re-truth`, docs/re-truth.md): the golden
//! fixture of RFC 6.5 and the rules it is built by.
//!
//! `tests/fixtures/re_truth/<arch>.elf` are small `--emit-relocs` executables
//! (x86-64 PIE, i686, AArch64 PIE, ARMv7 Thumb-2) built by `build.sh` from
//! `o2.c`, `o0.c` and `stub.c`; `<arch>.objdump.txt` is `llvm-objdump -d
//! --no-show-raw-insn` of each (the audit's input) and `<arch>.truth.json` the
//! expected truth. Nothing is executed. `FRESHBENCH_WRITE_RE_TRUTH_GOLDEN=1`
//! rewrites the golden files from the ELF files (review the diff: a change is a
//! change of the extraction rules, RFC 6.5 step 4).

use std::path::{Path, PathBuf};

use freshbench::manifest::sha256_bytes;
use freshbench::retruth::{self, BinaryId, BinaryStatus, Truth};

const ARCHES: [&str; 4] = ["x86_64", "i686", "aarch64", "armv7"];

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/re_truth")
}

fn elf(arch: &str) -> Vec<u8> {
    std::fs::read(dir().join(format!("{arch}.elf"))).unwrap()
}

fn objdump(arch: &str) -> String {
    std::fs::read_to_string(dir().join(format!("{arch}.objdump.txt"))).unwrap()
}

fn id(arch: &str, data: &[u8]) -> BinaryId {
    let sha = sha256_bytes(data);
    BinaryId {
        binary: format!("{arch}.elf"),
        binary_sha256: sha.clone(),
        unstripped_sha256: sha,
    }
}

fn truth(arch: &str, audit: Option<&str>) -> Truth {
    let data = elf(arch);
    retruth::binary_truth(
        &data,
        &id(arch, &data),
        audit.map(|text| retruth::AuditInput { text }),
    )
    .unwrap()
}

fn audited(arch: &str) -> Truth {
    truth(arch, Some(&objdump(arch)))
}

/// entry of the function the symbol table names `name`
fn entry(t: &Truth, name: &str) -> String {
    t.functions
        .iter()
        .find(|f| f.names.iter().any(|n| n == name))
        .unwrap_or_else(|| panic!("no function {name}"))
        .entry
        .clone()
}

fn edge<'a>(t: &'a Truth, from: &str, to: &str) -> Option<&'a retruth::EdgeOut> {
    let (f, g) = (entry(t, from), entry(t, to));
    t.callgraph
        .edges
        .iter()
        .find(|e| e.from == f && e.to.as_deref() == Some(g.as_str()))
}

#[test]
fn golden_truth_per_architecture() {
    for arch in ARCHES {
        let got = retruth::canonical_json(&audited(arch), true).unwrap();
        let path = dir().join(format!("{arch}.truth.json"));
        if std::env::var_os("FRESHBENCH_WRITE_RE_TRUTH_GOLDEN").is_some() {
            std::fs::write(&path, &got).unwrap();
            continue;
        }
        let want = std::fs::read(&path).unwrap();
        assert!(
            got == want,
            "{arch}: the truth differs from {} (a change of the extraction rules: \
             regenerate with FRESHBENCH_WRITE_RE_TRUTH_GOLDEN=1 and review)",
            path.display()
        );
    }
}

/// RFC 5.2, D3(a): the disassembler may only take a caller out of precision.
/// Whatever it decodes, the edges, the address-taken set, the tables and the
/// cross-references are those of the metadata alone.
#[test]
fn the_audit_never_adds_an_edge() {
    for arch in ARCHES {
        let plain = truth(arch, None);
        let real = audited(arch);
        // a disassembly in which every function calls every other one and an
        // import nobody calls
        let mut noise = String::new();
        let entries: Vec<u64> = plain
            .functions
            .iter()
            .map(|f| u64::from_str_radix(f.entry.trim_start_matches("0x"), 16).unwrap())
            .collect();
        for (i, &a) in entries.iter().enumerate() {
            noise.push_str(&format!("{a:016x} <f{i}>:\n"));
            for (j, &b) in entries.iter().enumerate() {
                noise.push_str(&format!("  {:x}:\tbl\t{b:#x} <f{j}>\n", a + j as u64));
            }
            noise.push_str(&format!("  {:x}:\tcallq\t0x10 <never_called@plt>\n", a + 1));
        }
        let noisy = truth(arch, Some(&noise));
        for t in [&real, &noisy] {
            assert_eq!(
                t.callgraph, plain.callgraph,
                "{arch}: the audit changed the call graph"
            );
            assert_eq!(t.jumptables, plain.jumptables, "{arch}");
            assert_eq!(t.xrefs, plain.xrefs, "{arch}");
            assert_eq!(t.functions.len(), plain.functions.len());
            for (f, g) in t.functions.iter().zip(&plain.functions) {
                let mut f = f.clone();
                f.truth_incomplete.retain(|x| x != "callgraph");
                assert_eq!(
                    &f, g,
                    "{arch}: the audit changed more than truth_incomplete"
                );
            }
        }
        assert_eq!(plain.audit.status, "not_run");
        assert_eq!(real.audit.status, "done");
        // and it does take callers out: every function calls something unknown
        assert_eq!(
            noisy.audit.truth_incomplete.len(),
            plain.functions.len(),
            "{arch}"
        );
    }
}

/// A call to a static function in the same section has no relocation, and at
/// -O0 no call-site DIE: o0_caller -> s_helper is in no metadata. The audit
/// sees it and marks o0_caller; the edge is still not in the truth.
#[test]
fn a_static_call_without_relocation_is_found_by_the_audit_only() {
    for arch in ARCHES {
        let t = audited(arch);
        assert!(edge(&t, "o0_caller", "s_helper").is_none(), "{arch}");
        let caller = entry(&t, "o0_caller");
        let f = t.functions.iter().find(|f| f.entry == caller).unwrap();
        assert!(
            f.truth_incomplete.contains(&"callgraph".to_string()),
            "{arch}"
        );
        let flagged = t
            .audit
            .truth_incomplete
            .iter()
            .find(|i| i.function == caller)
            .unwrap();
        assert_eq!(flagged.missing, vec![entry(&t, "s_helper")], "{arch}");
        // at -O0 the unit has no call-site DIEs: indirect sites not measured
        assert_eq!(f.indirect_call_sites, None, "{arch}");
    }
}

/// The same kind of call at -O2 (classify -> twice) is restored by
/// DW_TAG_call_site on x86 and AArch64, but not on Thumb (RFC 9.2).
#[test]
fn dwarf_call_sites_restore_static_calls_except_on_thumb() {
    for arch in ["x86_64", "i686", "aarch64"] {
        let t = audited(arch);
        let e = edge(&t, "classify", "twice").unwrap_or_else(|| panic!("{arch}"));
        assert_eq!(e.evidence, vec!["dwarf_call_site"], "{arch}");
        assert_eq!(e.kind, "call");
        let f = t
            .functions
            .iter()
            .find(|f| f.entry == entry(&t, "classify"))
            .unwrap();
        assert!(
            !f.truth_incomplete.contains(&"callgraph".to_string()),
            "{arch}: {:?}",
            f.truth_incomplete
        );
    }
    let t = audited("armv7");
    assert!(edge(&t, "classify", "twice").is_none());
    let classify = entry(&t, "classify");
    assert!(t
        .audit
        .truth_incomplete
        .iter()
        .any(|i| i.function == classify && i.missing == vec![entry(&t, "twice")]));
}

/// Kinds: x86 relocations cannot tell a call from a jump (`unknown`); the
/// AArch64 and ARM types can (JUMP26, THM_JUMP24: `tail`); DWARF's
/// DW_AT_call_tail_call marks tail calls everywhere it exists.
#[test]
fn edge_kinds_come_from_relocation_types_and_dwarf() {
    for (arch, kind) in [
        ("x86_64", "unknown"),
        ("i686", "unknown"),
        ("aarch64", "tail"),
        ("armv7", "tail"),
    ] {
        let data = elf(arch);
        let only = retruth::relocation_edges(&data).unwrap();
        let t = audited(arch);
        let (f, g) = (entry(&t, "tail_add"), entry(&t, "add"));
        let e = only
            .iter()
            .find(|e| e.from == f && e.to.as_deref() == Some(g.as_str()))
            .unwrap_or_else(|| panic!("{arch}"));
        assert_eq!(
            e.kind, kind,
            "{arch}: tail_add -> add from relocations alone"
        );
        assert_eq!(e.evidence, vec!["reloc"]);
        let (s, c) = (entry(&t, "_start"), entry(&t, "classify"));
        let call = only
            .iter()
            .find(|e| e.from == s && e.to.as_deref() == Some(c.as_str()))
            .unwrap();
        let want = if arch.starts_with('x') || arch == "i686" {
            "unknown"
        } else {
            "call"
        };
        assert_eq!(
            call.kind, want,
            "{arch}: _start -> classify from relocations alone"
        );
    }
    // with DWARF: the x86-64 and AArch64 tail call is marked by the call site
    for arch in ["x86_64", "aarch64", "armv7"] {
        let t = audited(arch);
        assert_eq!(edge(&t, "tail_add", "add").unwrap().kind, "tail", "{arch}");
    }
}

/// Imports: a relocation against an undefined symbol is an edge to its name,
/// and `.rela.plt` / `.rel.plt` JUMP_SLOT names it as a tool sees it.
#[test]
fn imports_are_edges_by_name_with_the_jump_slot() {
    for arch in ARCHES {
        let t = audited(arch);
        let imports: Vec<&retruth::EdgeOut> = t
            .callgraph
            .edges
            .iter()
            .filter(|e| e.import.is_some())
            .collect();
        assert!(imports.len() >= 4, "{arch}: {imports:?}");
        for e in &imports {
            assert!(e.to.is_none());
            assert!(["ext_put", "ext_exit"].contains(&e.import.as_deref().unwrap()));
            assert!(
                e.evidence.contains(&"plt_jump_slot".to_string()),
                "{arch}: {e:?}"
            );
            assert!(e.evidence.contains(&"reloc".to_string()), "{arch}: {e:?}");
        }
        let o0 = entry(&t, "o0_caller");
        assert!(imports
            .iter()
            .any(|e| e.from == o0 && e.import.as_deref() == Some("ext_put")));
    }
}

/// R2 on x86: the switch of `classify` is one table of 8 entries from the
/// relocations in .rodata (PC-relative entries on x86-64 PIE, absolute on
/// i686), matched by .llvm_jump_table_sizes; AArch64 and ARM: not measured.
#[test]
fn x86_jump_tables_come_from_rodata_relocations() {
    for arch in ["x86_64", "i686"] {
        let t = audited(arch);
        assert_eq!(t.jumptables.status, "measured");
        assert_eq!(t.jumptables.tables.len(), 1, "{arch}");
        let tab = &t.jumptables.tables[0];
        assert_eq!(tab.entries, 8, "{arch}");
        assert_eq!(tab.targets.len(), 8, "{arch}");
        let classify = entry(&t, "classify");
        assert_eq!(tab.functions, vec![classify.clone()]);
        assert_eq!(tab.evidence, vec!["reloc", "llvm_jt_sizes"]);
        let f = t.functions.iter().find(|f| f.entry == classify).unwrap();
        let (lo, hi) = (
            u64::from_str_radix(f.parts[0][0].trim_start_matches("0x"), 16).unwrap(),
            u64::from_str_radix(f.parts[0][1].trim_start_matches("0x"), 16).unwrap(),
        );
        for x in &tab.targets {
            let a = u64::from_str_radix(x.trim_start_matches("0x"), 16).unwrap();
            assert!(lo < a && a < hi, "{arch}: {x} outside classify");
        }
        assert!(t.audit.jt_sizes_mismatches.is_empty());
        // the code's reference to the table is to the table, not to "data"
        assert!(t
            .xrefs
            .refs
            .iter()
            .any(|r| r.from == classify && r.to == tab.table && r.kind == "jump_table"));
    }
    for arch in ["aarch64", "armv7"] {
        let t = audited(arch);
        assert_eq!(t.jumptables.status, "not_measured", "{arch}");
        assert!(t.jumptables.tables.is_empty());
        assert!(t.jumptables.reason.is_some());
    }
}

/// R3: (function, data object) pairs, named objects exact on every
/// architecture; an x86-64 RIP-relative reference through `.bss` reaches two
/// adjacent objects (s_hits or g_total, by the unknown immediate size) and is
/// ambiguous, not added; i686, AArch64 and ARM place it exactly.
#[test]
fn cross_references_and_the_pc_bias() {
    for arch in ARCHES {
        let t = audited(arch);
        let classify = entry(&t, "classify");
        let has = |from: &str, name: &str| {
            t.xrefs
                .refs
                .iter()
                .any(|r| r.from == from && r.name.as_deref() == Some(name) && r.kind == "object")
        };
        assert!(has(&classify, "g_total"), "{arch}");
        assert!(has(&entry(&t, "apply"), "ops"), "{arch}");
        assert!(has(&entry(&t, "o0_caller"), "s_count"), "{arch}");
        // the function-pointer table makes add, sub, mul address-taken
        let mut taken: Vec<String> = ["add", "sub", "mul"].iter().map(|n| entry(&t, n)).collect();
        taken.sort_by_key(|a| u64::from_str_radix(a.trim_start_matches("0x"), 16).unwrap());
        assert_eq!(t.callgraph.address_taken, taken, "{arch}");
        let twice = entry(&t, "twice");
        if arch == "x86_64" {
            assert!(!has(&twice, "s_hits"));
            let a = t.xrefs.ambiguous.iter().find(|a| a.from == twice).unwrap();
            assert_eq!(a.reason, "pc_bias");
            let f = t.functions.iter().find(|f| f.entry == twice).unwrap();
            assert_eq!(f.truth_incomplete, vec!["xrefs"]);
        } else {
            assert!(has(&twice, "s_hits"), "{arch}");
            assert!(
                t.xrefs.ambiguous.is_empty(),
                "{arch}: {:?}",
                t.xrefs.ambiguous
            );
        }
        // mapping symbols name nothing
        assert!(t
            .xrefs
            .refs
            .iter()
            .all(|r| !r.name.as_deref().is_some_and(|n| n.starts_with('$'))));
    }
}

/// ARM: entries, edges and address-taken functions without the Thumb bit.
#[test]
fn thumb_bit_is_cleared() {
    let t = audited("armv7");
    let odd = |a: &str| u64::from_str_radix(a.trim_start_matches("0x"), 16).unwrap() & 1 == 1;
    assert!(t.functions.iter().all(|f| !odd(&f.entry)));
    assert!(t.callgraph.address_taken.iter().all(|a| !odd(a)));
    for e in &t.callgraph.edges {
        assert!(!odd(&e.from) && !e.to.as_deref().is_some_and(odd), "{e:?}");
    }
    // every function's DIE is found at the cleared entry
    assert!(t
        .functions
        .iter()
        .filter(|f| f.project)
        .all(|f| f.identity.is_some()));
}

// ---- the corpus path: identity by the stripped sha256 ---------------------

struct Corpus {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

/// A manifest with three x86-64 binaries of build gcc-O2: `good` (its
/// stripped sha256 is the strip stand-in's), `wrong` (another stripped
/// sha256), `gone` (not rebuilt).
fn corpus() -> Corpus {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let data = elf("x86_64");
    let sha = sha256_bytes(&data);
    let line = |top: &str, kind: &str, bin: &str, sha: &str| {
        format!(
            "{{\"path\":\"{top}/gcc-O2/proj/{bin}\",\"sha256\":\"{sha}\",\"size\":1,\"kind\":\"{kind}\",\
             \"project\":\"proj\",\"arch\":\"x86_64\",\"compiler\":\"gcc\",\"config\":\"O2\"}}\n"
        )
    };
    let mut m = String::new();
    for bin in ["good", "wrong", "gone"] {
        m.push_str(&line("binaries", "binary", bin, &sha));
        let s = if bin == "wrong" {
            "0".repeat(64)
        } else {
            sha.clone()
        };
        m.push_str(&line("stripped", "stripped", bin, &s));
    }
    std::fs::write(root.join("manifest.jsonl"), m).unwrap();
    let bin = root.join("builds/gcc-O2/bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("good"), &data).unwrap();
    std::fs::write(bin.join("wrong"), &data).unwrap();
    Corpus { _dir: dir, root }
}

fn build_into(c: &Corpus, out: &str, m1: Option<&Path>) -> Vec<retruth::Pack> {
    // stand-ins: "stripping" leaves the bytes, the audit reads the fixture's text
    let strip = |d: &[u8]| -> anyhow::Result<Vec<u8>> { Ok(d.to_vec()) };
    let disasm = |_: &Path| -> anyhow::Result<String> { Ok(objdump("x86_64")) };
    let tools = retruth::Tools {
        strip: &strip,
        objdump: &disasm,
        strip_tool: "identity".into(),
        audit_tool: "fixture".into(),
    };
    retruth::build(&retruth::BuildOptions {
        manifest: &c.root.join("manifest.jsonl"),
        project: "proj",
        arch: "x86_64",
        builds: &c.root.join("builds"),
        out: &c.root.join(out),
        m1,
        tools: &tools,
    })
    .unwrap()
}

#[test]
fn a_binary_whose_stripped_sha256_differs_is_refused_never_rekeyed() {
    let c = corpus();
    let packs = build_into(&c, "out", None);
    assert_eq!(packs.len(), 1);
    let p = &packs[0];
    assert_eq!((p.build.as_str(), p.project.as_str()), ("gcc-O2", "proj"));
    assert_eq!(p.track_truth_id, retruth::track_truth_id());
    let by: std::collections::BTreeMap<&str, &retruth::BinaryTruth> =
        p.binaries.iter().map(|b| (b.binary.as_str(), b)).collect();
    assert_eq!(by["good"].status, BinaryStatus::Measured);
    assert!(by["good"].truth.is_some());
    let wrong = by["wrong"];
    assert_eq!(wrong.status, BinaryStatus::Refused);
    assert!(wrong.truth.is_none());
    assert_eq!(
        wrong.refused.as_ref().unwrap().reason,
        "stripped_sha256_mismatch"
    );
    // keyed by M1's stripped sha256, the rebuild's own beside it
    assert_eq!(wrong.binary_sha256, "0".repeat(64));
    assert_ne!(
        wrong.rebuilt_stripped_sha256.as_deref(),
        Some(wrong.binary_sha256.as_str())
    );
    assert_eq!(by["gone"].refused.as_ref().unwrap().reason, "not_rebuilt");
    // the measured binary's identities use the M1 unstripped sha256
    let t = by["good"].truth.as_ref().unwrap();
    assert!(t
        .functions
        .iter()
        .filter_map(|f| f.identity.as_deref())
        .all(|k| k.starts_with(&format!("{}:", by["good"].unstripped_sha256))));
}

#[test]
fn identity_dwarf_must_be_m1s() {
    let c = corpus();
    // an "M1 tree" whose unstripped good is another file with other DWARF
    let m1 = c.root.join("m1");
    let other = elf("i686");
    std::fs::create_dir_all(m1.join("binaries/gcc-O2/proj")).unwrap();
    std::fs::write(m1.join("binaries/gcc-O2/proj/good"), &other).unwrap();
    std::fs::write(m1.join("binaries/gcc-O2/proj/wrong"), &other).unwrap();
    let manifest = std::fs::read_to_string(c.root.join("manifest.jsonl"))
        .unwrap()
        .replace(
            &format!(
                "\"binaries/gcc-O2/proj/good\",\"sha256\":\"{}\"",
                sha256_bytes(&elf("x86_64"))
            ),
            &format!(
                "\"binaries/gcc-O2/proj/good\",\"sha256\":\"{}\"",
                sha256_bytes(&other)
            ),
        );
    std::fs::write(c.root.join("manifest.jsonl"), manifest).unwrap();
    let packs = build_into(&c, "out", Some(&m1));
    let good = packs[0]
        .binaries
        .iter()
        .find(|b| b.binary == "good")
        .unwrap();
    assert_eq!(good.status, BinaryStatus::Refused);
    let r = good.refused.as_ref().unwrap();
    assert_eq!(r.reason, "dwarf_mismatch");
    assert!(
        r.detail.iter().any(|d| d.starts_with(".debug_info")),
        "{:?}",
        r.detail
    );
    assert!(packs[0].inputs.m1_compared);
}

#[test]
fn packs_are_deterministic_gzip_with_sorted_keys() {
    let c = corpus();
    build_into(&c, "a", None);
    build_into(&c, "b", None);
    let a = std::fs::read(c.root.join("a/gcc-O2/proj.json.gz")).unwrap();
    let b = std::fs::read(c.root.join("b/gcc-O2/proj.json.gz")).unwrap();
    assert_eq!(a, b);
    // gzip header: no mtime, no file name
    assert_eq!(&a[4..8], &[0, 0, 0, 0]);
    assert_eq!(a[3] & 0x08, 0);
    let p = retruth::read_pack(&c.root.join("a/gcc-O2/proj.json.gz")).unwrap();
    assert_eq!(p.format, retruth::FORMAT);
    // the bytes are the canonical (sorted-key) JSON of what they decode to
    let mut raw = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&a[..]), &mut raw).unwrap();
    assert_eq!(
        raw.as_bytes(),
        retruth::canonical_json(&p, false).unwrap().as_slice()
    );
    // keys in order as written (parsing into a Value would sort them again):
    // the first key of the pack and of a binary is alphabetically first
    assert!(
        raw.starts_with("{\"arch\":\"x86_64\",\"binaries\":[{\"binary\":"),
        "{}",
        &raw[..80]
    );
    // never overwritten
    let again =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build_into(&c, "a", None)));
    assert!(again.is_err());
    // and the report reads them
    let rep = retruth::report(&[c.root.join("a")]).unwrap();
    let row = &rep.by_build["gcc-O2"];
    assert_eq!((row.binaries, row.measured), (3, 1));
    assert_eq!(row.refused["stripped_sha256_mismatch"], 1);
    assert_eq!(row.refused["not_rebuilt"], 1);
    assert_eq!(row.callgraph_truth_incomplete, 1);
}

/// D14: the truth builder is NON_SCORING and not a harness file, so neither
/// the scorer id nor the reuse keys move with it.
#[test]
fn the_truth_builder_is_outside_the_scorer_and_the_harness() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lists = std::fs::read_to_string(root.join("scoring_files.rs")).unwrap();
    let non_scoring = &lists[lists.find("pub const NON_SCORING").unwrap()..];
    let non_scoring = &non_scoring[..non_scoring.find("];").unwrap()];
    assert!(non_scoring.contains("\"retruth.rs\""));
    let scoring = &lists[lists.find("pub const SCORING").unwrap()..];
    let scoring = &scoring[..scoring.find("];").unwrap()];
    assert!(!scoring.contains("retruth"));
    let reuse = std::fs::read_to_string(root.join("src/reuse.rs")).unwrap();
    let harness = &reuse[reuse.find("const HARNESS").unwrap()..];
    let harness = &harness[..harness.find("];").unwrap()];
    assert!(!harness.contains("retruth"));
}
