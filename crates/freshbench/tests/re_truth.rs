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

const GCC: [&str; 3] = ["gcc-x86_64", "gcc-aarch64", "gcc-armv7"];

#[test]
fn golden_truth_per_architecture() {
    for arch in ARCHES.into_iter().chain(GCC) {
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

/// Kinds: on x86 the opcode before the relocated field (`e8` call, `e9`/`0f 8x`
/// jump) tells a call from a tail call; the AArch64 and ARM relocation types
/// do (JUMP26, THM_JUMP24: `tail`); DWARF's DW_AT_call_tail_call marks tail
/// calls everywhere it exists.
#[test]
fn edge_kinds_come_from_relocations_and_dwarf() {
    for arch in ARCHES {
        let data = elf(arch);
        let only = retruth::relocation_edges(&data).unwrap();
        let t = audited(arch);
        let find = |from: &str, to: &str| {
            let (f, g) = (entry(&t, from), entry(&t, to));
            only.iter()
                .find(|e| e.from == f && e.to.as_deref() == Some(g.as_str()))
                .cloned()
                .unwrap_or_else(|| panic!("{arch}: {from} -> {to}"))
        };
        let tail = find("tail_add", "add");
        // i686 clang called add here instead of jumping to it
        let want = if arch == "i686" { "call" } else { "tail" };
        assert_eq!(
            tail.kind, want,
            "{arch}: tail_add -> add from relocations alone"
        );
        assert_eq!(tail.evidence, vec!["reloc"]);
        assert_eq!(find("_start", "classify").kind, "call", "{arch}");
    }
    // with DWARF: the call site marks the tail call too
    for arch in ["x86_64", "aarch64", "armv7"] {
        let t = audited(arch);
        assert_eq!(edge(&t, "tail_add", "add").unwrap().kind, "tail", "{arch}");
    }
}

/// GCC and GNU as: main (.text.startup) calls the static helper (.text)
/// through a PC32 against the .text section symbol on x86-64; the call
/// opcode makes it an edge, not an address-taken function.
#[test]
fn a_gcc_call_through_a_section_symbol_is_an_edge() {
    let t = audited("gcc-x86_64");
    let e = edge(&t, "main", "helper").expect("main -> helper");
    assert_eq!(e.kind, "call");
    let helper = entry(&t, "helper");
    assert!(!t.callgraph.address_taken.contains(&helper));
    assert!(!t.xrefs.refs.iter().any(|r| r.to == helper));
}

/// GCC's section anchors (AArch64 `.bss+0`, ARM `.LANCHOR0`): touch_far reaches
/// a_far at the anchor plus a displacement in a later instruction; the
/// reference is ambiguous, never the block's first object.
#[test]
fn gcc_section_anchor_references_are_ambiguous() {
    for arch in ["gcc-aarch64", "gcc-armv7"] {
        let t = audited(arch);
        let f = entry(&t, "touch_far");
        assert!(
            t.xrefs
                .ambiguous
                .iter()
                .any(|a| a.from == f && a.reason == "section_anchor"),
            "{arch}: {:?}",
            t.xrefs.ambiguous
        );
        assert!(
            !t.xrefs
                .refs
                .iter()
                .any(|r| r.from == f && r.kind == "object"),
            "{arch}: touch_far given an object"
        );
        let fo = t.functions.iter().find(|x| x.entry == f).unwrap();
        assert!(fo.truth_incomplete.contains(&"xrefs".to_string()));
    }
    // clang does not anchor: its ARM references stay placed
    let t = audited("armv7");
    assert!(t
        .xrefs
        .ambiguous
        .iter()
        .all(|a| a.reason != "section_anchor"));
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
        // s_count is the last object of .bss: on x86-64 its four candidates
        // run past its end, so the reference is ambiguous (the documented rule)
        let o0 = entry(&t, "o0_caller");
        if arch == "x86_64" {
            assert!(!has(&o0, "s_count"));
            assert!(t
                .xrefs
                .ambiguous
                .iter()
                .any(|a| a.from == o0 && a.reason == "pc_bias"));
        } else {
            assert!(has(&o0, "s_count"), "{arch}");
        }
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

// ---- the corpus path: identity by two links --------------------------------

/// A real strip (llvm-strip, as `freshbench prepare` runs it), or None when
/// none is installed and FRESHBENCH_REQUIRE_TOOLCHAIN is not set.
fn strip_tool() -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("llvm-strip"))
                .collect()
        })
        .unwrap_or_default();
    for v in (14..=30).rev() {
        cands.push(PathBuf::from(format!("/usr/bin/llvm-strip-{v}")));
        cands.push(PathBuf::from(format!("/usr/lib/llvm-{v}/bin/llvm-strip")));
    }
    cands.push(PathBuf::from("/opt/homebrew/opt/llvm/bin/llvm-strip"));
    let found = cands.into_iter().find(|p| p.is_file());
    if found.is_none() {
        assert!(
            std::env::var_os("FRESHBENCH_REQUIRE_TOOLCHAIN").is_none(),
            "llvm-strip not found and FRESHBENCH_REQUIRE_TOOLCHAIN is set"
        );
        eprintln!(
            "SKIPPED: llvm-strip not found (set FRESHBENCH_REQUIRE_TOOLCHAIN to fail instead)"
        );
    }
    found
}

/// One binary of the made-up corpus: the plain link and its relocation copy.
struct Bin {
    name: &'static str,
    plain: Vec<u8>,
    copy: Option<Vec<u8>>,
    /// the manifest's stripped sha256 (None: the real strip's of `plain`)
    stripped: Option<String>,
}

struct Corpus {
    _dir: tempfile::TempDir,
    root: PathBuf,
    strip: PathBuf,
}

const WORK: &str = "/tmp/fbwork/gcc-O2";

/// A corpus of `bins` in build gcc-O2 of project `proj` on `arch`: the
/// manifest (with a source, a truth file and a licence line, which are not
/// binaries), the M1 tree (unstripped = the plain link, stripped = the real
/// strip of it), and the rebuild laid out as build_project and
/// ci/re_truth_fbcc.py leave it.
fn corpus(arch: &str, bins: Vec<Bin>) -> Option<Corpus> {
    let strip = strip_tool()?;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let build = if arch == "x86_64" {
        "gcc-O2".to_string()
    } else {
        format!("{arch}-gcc-O2")
    };
    let line = |path: &str, kind: &str, sha: &str| {
        format!(
            "{{\"path\":\"{path}\",\"sha256\":\"{sha}\",\"size\":1,\"kind\":\"{kind}\",\
             \"project\":\"proj\",\"arch\":\"{arch}\",\"compiler\":\"gcc\",\"config\":\"O2\"}}\n"
        )
    };
    let mut m = String::new();
    m.push_str(&format!(
        "{{\"path\":\"sources/{arch}/proj/a.c\",\"sha256\":\"{}\",\"size\":1,\"kind\":\"source\",\"project\":\"proj\",\"arch\":\"{arch}\"}}\n",
        "1".repeat(64)
    ));
    m.push_str(&line(
        &format!("truth/{build}/proj/targets.json"),
        "ground_truth",
        &"2".repeat(64),
    ));
    m.push_str(&format!(
        "{{\"path\":\"projects/proj/LICENSE\",\"sha256\":\"{}\",\"size\":1,\"kind\":\"license\",\"project\":\"proj\"}}\n",
        "3".repeat(64)
    ));
    let cfg = root.join("builds/gcc-O2");
    std::fs::create_dir_all(cfg.join("bin")).unwrap();
    std::fs::create_dir_all(cfg.join("relocs")).unwrap();
    std::fs::create_dir_all(root.join(format!("m1/binaries/{build}/proj"))).unwrap();
    std::fs::create_dir_all(root.join(format!("m1/stripped/{build}/proj"))).unwrap();
    let mut listed = Vec::new();
    for b in &bins {
        let stripped = retruth::strip_like_m1(&strip, &b.plain).unwrap();
        let ssha = b
            .stripped
            .clone()
            .unwrap_or_else(|| sha256_bytes(&stripped));
        m.push_str(&line(
            &format!("binaries/{build}/proj/{}", b.name),
            "binary",
            &sha256_bytes(&b.plain),
        ));
        m.push_str(&line(
            &format!("stripped/{build}/proj/{}", b.name),
            "stripped",
            &ssha,
        ));
        std::fs::write(
            root.join(format!("m1/binaries/{build}/proj/{}", b.name)),
            &b.plain,
        )
        .unwrap();
        std::fs::write(
            root.join(format!("m1/stripped/{build}/proj/{}", b.name)),
            &stripped,
        )
        .unwrap();
        std::fs::write(cfg.join("bin").join(b.name), &b.plain).unwrap();
        let rel = format!("src/{}", b.name);
        if let Some(c) = &b.copy {
            std::fs::write(
                cfg.join("relocs")
                    .join(retruth::relocs_key(&format!("{WORK}/{rel}"))),
                c,
            )
            .unwrap();
        }
        listed.push(serde_json::json!({"rel": rel, "file": b.name}));
    }
    std::fs::write(
        cfg.join("build.json"),
        serde_json::to_vec(&serde_json::json!({"work_dir": WORK, "binaries": listed})).unwrap(),
    )
    .unwrap();
    std::fs::write(root.join("manifest.jsonl"), m).unwrap();
    Some(Corpus {
        _dir: dir,
        root,
        strip,
    })
}

fn build_into(c: &Corpus, arch: &str, out: &str, objdump_of: &'static str) -> Vec<retruth::Pack> {
    let strip_path = c.strip.clone();
    let strip = move |d: &[u8]| retruth::strip_like_m1(&strip_path, d);
    // the audit reads the fixture's checked-in disassembly of the copy
    let disasm = move |_: &Path| -> anyhow::Result<String> { Ok(objdump(objdump_of)) };
    let tools = retruth::Tools {
        strip: &strip,
        objdump: &disasm,
        strip_tool: "llvm-strip (test)".into(),
        audit_tool: "fixture".into(),
    };
    retruth::build(&retruth::BuildOptions {
        manifest: &c.root.join("manifest.jsonl"),
        project: "proj",
        arch,
        builds: &c.root.join("builds"),
        out: &c.root.join(out),
        m1: &c.root.join("m1"),
        tools: &tools,
    })
    .unwrap()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(dir().join(name)).unwrap()
}

fn by_name(p: &retruth::Pack) -> std::collections::BTreeMap<&str, &retruth::BinaryTruth> {
    p.binaries.iter().map(|b| (b.binary.as_str(), b)).collect()
}

fn reason(b: &retruth::BinaryTruth) -> &str {
    b.refused.as_ref().map_or("", |r| r.reason.as_str())
}

/// The plain link is M1's link: one that does not strip to the manifest's
/// stripped sha256 is refused, whatever its relocation copy.
#[test]
fn a_plain_link_that_is_not_m1s_is_refused() {
    let bins = vec![
        Bin {
            name: "good",
            plain: fixture("x86_64.plain.elf"),
            copy: Some(fixture("x86_64.elf")),
            stripped: None,
        },
        Bin {
            name: "wrong",
            plain: fixture("x86_64.plain.elf"),
            copy: Some(fixture("x86_64.elf")),
            stripped: Some("0".repeat(64)),
        },
    ];
    let Some(c) = corpus("x86_64", bins) else {
        return;
    };
    let packs = build_into(&c, "x86_64", "out", "x86_64");
    assert_eq!(
        packs.len(),
        1,
        "sources, truth and licence lines are not packs"
    );
    let by = by_name(&packs[0]);
    assert_eq!(by["good"].status, BinaryStatus::Measured);
    assert_eq!(by["wrong"].status, BinaryStatus::Refused);
    assert_eq!(reason(by["wrong"]), "stripped_sha256_mismatch");
    assert!(by["wrong"].truth.is_none());
    // keyed by M1's stripped sha256; the plain link's own beside it
    assert_eq!(by["wrong"].binary_sha256, "0".repeat(64));
    assert_ne!(by["wrong"].plain_stripped_sha256, Some("0".repeat(64)));
}

/// The truth is read from the relocation copy: the plain link has no static
/// relocations, the measured truth has relocation edges and the copy's hash.
#[test]
fn the_truth_comes_from_the_relocation_copy() {
    let copy = fixture("x86_64.elf");
    let bins = vec![Bin {
        name: "b",
        plain: fixture("x86_64.plain.elf"),
        copy: Some(copy.clone()),
        stripped: None,
    }];
    let Some(c) = corpus("x86_64", bins) else {
        return;
    };
    let p = &build_into(&c, "x86_64", "out", "x86_64")[0];
    let b = by_name(p)["b"];
    assert_eq!(b.status, BinaryStatus::Measured, "{:?}", b.refused);
    assert_eq!(
        b.relocs_sha256.as_deref(),
        Some(sha256_bytes(&copy).as_str())
    );
    let t = b.truth.as_ref().unwrap();
    assert!(t
        .callgraph
        .edges
        .iter()
        .any(|e| e.evidence.contains(&"reloc".to_string())));
    assert!(
        b.compared.iter().any(|x| x.starts_with("PT_LOAD")),
        "{:?}",
        b.compared
    );
    assert!(b.compared.iter().any(|x| x == ".symtab (M1 unstripped)"));
    // identities name the M1 unstripped file
    assert!(t
        .functions
        .iter()
        .filter_map(|f| f.identity.as_deref())
        .all(|k| k.starts_with(&format!("{}:", b.unstripped_sha256))));
    assert!(retruth::relocation_edges(&fixture("x86_64.plain.elf")).is_err());
}

/// The AArch64 PIE fixture: the copy strips to other bytes than the plain
/// link (a `.dynsym` st_shndx moved), and is accepted under rule (b).
#[test]
fn a_dynsym_index_shift_is_accepted_end_to_end() {
    let (plain, copy) = (fixture("aarch64.plain.elf"), fixture("aarch64.elf"));
    let bins = vec![Bin {
        name: "b",
        plain: plain.clone(),
        copy: Some(copy.clone()),
        stripped: None,
    }];
    let Some(c) = corpus("aarch64", bins) else {
        return;
    };
    let (sp, sc) = (
        retruth::strip_like_m1(&c.strip, &plain).unwrap(),
        retruth::strip_like_m1(&c.strip, &copy).unwrap(),
    );
    assert_ne!(sp, sc, "the copy strips to other bytes");
    let p = &build_into(&c, "aarch64", "out", "aarch64")[0];
    let b = by_name(p)["b"];
    assert_eq!(b.status, BinaryStatus::Measured, "{:?}", b.refused);
}

/// A relocation copy whose load image differs from the plain link is
/// refused with what differs; a missing one is refused too.
#[test]
fn a_relocation_copy_that_differs_or_is_missing_is_refused() {
    let plain = fixture("x86_64.plain.elf");
    let mut copy = fixture("x86_64.elf");
    // one byte of .text
    let text = {
        let f = object::File::parse(&*copy).unwrap();
        use object::{Object, ObjectSection};
        f.section_by_name(".text").unwrap().file_range().unwrap().0 as usize
    };
    copy[text + 1] ^= 0xff;
    let bins = vec![
        Bin {
            name: "differs",
            plain: plain.clone(),
            copy: Some(copy),
            stripped: None,
        },
        Bin {
            name: "missing",
            plain,
            copy: None,
            stripped: None,
        },
    ];
    let Some(c) = corpus("x86_64", bins) else {
        return;
    };
    let p = &build_into(&c, "x86_64", "out", "x86_64")[0];
    let by = by_name(p);
    assert_eq!(reason(by["differs"]), "relocs_copy_differs");
    let detail = &by["differs"].refused.as_ref().unwrap().detail;
    assert!(
        detail
            .iter()
            .any(|d| d.contains("PT_LOAD") || d.contains(".text")),
        "{detail:?}"
    );
    assert_eq!(reason(by["missing"]), "relocs_copy_missing");
}

/// The file range of a section.
fn section_range(d: &[u8], name: &str) -> std::ops::Range<usize> {
    use object::{Object, ObjectSection};
    let f = object::File::parse(d).unwrap();
    let (off, size) = f.section_by_name(name).unwrap().file_range().unwrap();
    off as usize..(off + size) as usize
}

/// The copy's `.symtab` is compared with M1's unstripped file, inside
/// `build`: a copy with one symbol value changed (the load image untouched)
/// is refused.
#[test]
fn a_copy_with_another_symbol_table_is_refused() {
    let plain = fixture("x86_64.plain.elf");
    let mut copy = fixture("x86_64.elf");
    // st_value of the first defined function symbol of .symtab (Elf64_Sym)
    let st = section_range(&copy, ".symtab");
    let entry = (st.start + 24..st.end)
        .step_by(24)
        .find(|&o| copy[o + 4] & 0xf == 2 && copy[o + 6..o + 8] != [0, 0])
        .unwrap();
    copy[entry + 8] ^= 1;
    let bins = vec![Bin {
        name: "b",
        plain,
        copy: Some(copy),
        stripped: None,
    }];
    let Some(c) = corpus("x86_64", bins) else {
        return;
    };
    let p = &build_into(&c, "x86_64", "out", "x86_64")[0];
    let b = by_name(p)["b"];
    assert_eq!(reason(b), "relocs_copy_differs");
    assert!(b
        .refused
        .as_ref()
        .unwrap()
        .detail
        .iter()
        .any(|d| d.starts_with(".symtab")));
}

/// The copy's identity DWARF is compared with M1's unstripped file: one
/// changed `.debug_info` byte (not loaded, so the load image is equal) is
/// refused as `dwarf_mismatch`.
#[test]
fn a_copy_with_other_identity_dwarf_is_refused() {
    let plain = fixture("x86_64.plain.elf");
    let mut copy = fixture("x86_64.elf");
    let info = section_range(&copy, ".debug_info");
    copy[info.start + 20] ^= 1;
    let bins = vec![Bin {
        name: "b",
        plain,
        copy: Some(copy),
        stripped: None,
    }];
    let Some(c) = corpus("x86_64", bins) else {
        return;
    };
    let p = &build_into(&c, "x86_64", "out", "x86_64")[0];
    let b = by_name(p)["b"];
    assert_eq!(reason(b), "dwarf_mismatch", "{:?}", b.refused);
}

/// One bad binary refuses that binary (`unreadable`), never the pack.
#[test]
fn one_unreadable_binary_does_not_stop_the_pack() {
    let bins = vec![
        Bin {
            name: "good",
            plain: fixture("x86_64.plain.elf"),
            copy: Some(fixture("x86_64.elf")),
            stripped: None,
        },
        Bin {
            name: "bad",
            plain: fixture("x86_64.plain.elf"),
            copy: Some(fixture("x86_64.elf")),
            stripped: None,
        },
    ];
    let Some(c) = corpus("x86_64", bins) else {
        return;
    };
    // M1's unstripped `bad` is gone: reading it fails for that binary alone
    std::fs::remove_file(c.root.join("m1/binaries/gcc-O2/proj/bad")).unwrap();
    let p = &build_into(&c, "x86_64", "out", "x86_64")[0];
    let by = by_name(p);
    assert_eq!(by["good"].status, BinaryStatus::Measured);
    assert_eq!(reason(by["bad"]), "unreadable");
}

#[test]
fn packs_are_deterministic_gzip_with_sorted_keys() {
    let mk = || {
        vec![
            Bin {
                name: "good",
                plain: fixture("x86_64.plain.elf"),
                copy: Some(fixture("x86_64.elf")),
                stripped: None,
            },
            Bin {
                name: "gone",
                plain: fixture("x86_64.plain.elf"),
                copy: None,
                stripped: None,
            },
        ]
    };
    let Some(c) = corpus("x86_64", mk()) else {
        return;
    };
    build_into(&c, "x86_64", "a", "x86_64");
    build_into(&c, "x86_64", "b", "x86_64");
    let a = std::fs::read(c.root.join("a/gcc-O2/proj.json.gz")).unwrap();
    let b = std::fs::read(c.root.join("b/gcc-O2/proj.json.gz")).unwrap();
    assert_eq!(a, b);
    // gzip header: no mtime, no file name
    assert_eq!(&a[4..8], &[0, 0, 0, 0]);
    assert_eq!(a[3] & 0x08, 0);
    let p = retruth::read_pack(&c.root.join("a/gcc-O2/proj.json.gz")).unwrap();
    assert_eq!(p.format, retruth::FORMAT);
    assert_eq!(p.scorer_c, freshbench::score::SCORER);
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
    let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        build_into(&c, "x86_64", "a", "x86_64")
    }));
    assert!(again.is_err());
    // the report reads them, and counts a job that left no pack
    let entries = freshbench::manifest::read(&c.root.join("manifest.jsonl")).unwrap();
    let mut plan = retruth::plan(&entries).unwrap();
    let mut other = plan[0].clone();
    other.project = "other".into();
    plan.push(other);
    let rep = retruth::report(
        &[c.root.join("a")],
        Some(&retruth::Expected {
            plan: &plan,
            jobs: None,
        }),
    )
    .unwrap();
    let row = &rep.by_build["gcc-O2"];
    assert_eq!((row.packs, row.missing_packs), (1, 1));
    assert_eq!((row.binaries, row.measured), (4, 1));
    assert_eq!(row.refused["relocs_copy_missing"], 1);
    assert_eq!(row.refused["job_failed_or_no_pack"], 2);
}

/// The plan of the real M1 manifest: sources, truth and licence lines are not
/// binaries, and every (build, project) is one pack.
#[test]
fn the_m1_manifest_plans_960_packs() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/m1/manifest.jsonl.gz");
    let plan = retruth::plan(&freshbench::manifest::read(&path).unwrap()).unwrap();
    assert_eq!(plan.len(), 960);
    assert_eq!(plan.iter().map(|p| p.binaries.len()).sum::<usize>(), 8594);
    let jobs: std::collections::BTreeSet<(&str, &str)> = plan
        .iter()
        .map(|p| (p.project.as_str(), p.arch.as_str()))
        .collect();
    assert_eq!(jobs.len(), 80);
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
    assert!(non_scoring.contains("\"retruth_image.rs\""));
    let scoring = &lists[lists.find("pub const SCORING").unwrap()..];
    let scoring = &scoring[..scoring.find("];").unwrap()];
    assert!(!scoring.contains("retruth"));
    let reuse = std::fs::read_to_string(root.join("src/reuse.rs")).unwrap();
    let harness = &reuse[reuse.find("const HARNESS").unwrap()..];
    let harness = &harness[..harness.find("];").unwrap()];
    assert!(!harness.contains("retruth"));
}
