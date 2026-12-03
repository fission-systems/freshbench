//! Recompilation: does the decompiled function compile back to the original code?
//!
//! For one function:
//! 1. The output is compiled **exactly as the decompiler printed it**, with the
//!    build's own compiler, target and optimization flags plus one fixed set of
//!    C flags (`-c -w -std=gnu17 -fno-builtin` and [`permissive_flags`]), the
//!    same for every tool. The permissive flags are each compiler's spelling of
//!    one rule: GCC's `-fpermissive` turns its C permerrors (implicit
//!    declarations and int, int/pointer and pointer/pointer conversions, a
//!    `return` that does not match its function) into warnings; Clang ignores
//!    `-fpermissive` and gets the `-Wno-error=` of the same diagnostics, so a
//!    text compiles under both compilers or under neither. The one exception:
//!    GCC's `-Wdeclaration-missing-parameter-type` (a prototype `void k(a);`)
//!    has no Clang flag, and Clang refuses that prototype whatever the flags.
//!    Nothing is added to or rewritten in the text: no prelude of
//!    pseudo-types, no declarations injected from compiler diagnostics, no
//!    repair loop. A decompiler whose output needs a type or declaration it
//!    did not print does not compile, and that is the measurement: such
//!    "fixups" score the fixer, and a fixer written around one decompiler's
//!    dialect favours that decompiler.
//! 2. The original function's bytes `[low_pc, high_pc)` and the recompiled
//!    function are disassembled with `llvm-objdump` and compared instruction
//!    by instruction with edit distance. Every constant, displacement and
//!    register must be equal. A branch inside the function is compared by
//!    its offset from the function's start. Only an instruction that carries
//!    a **relocation** in the recompiled object may differ, and only in the
//!    operand the linker fills in (`same_insn`): the object does not know
//!    that address yet, the linked original does.
//!
//! Scores: `compiles`, `similarity` (1 - edit distance / longer length, over
//! normalized instructions) and `exact` (identical sequences). A function that
//! does not compile has no similarity; its `error` is the compiler's first
//! diagnostic with no directory in it ([`first_diagnostic`]), so two runs
//! write the same bytes. This is recompilation equivalence of code shape, not
//! of meaning.
//!
//! A result is bound to what produced it: the metric's definition
//! ([`recompile_id`]) and the compiler and disassembler that ran
//! ([`identify`]). A toolchain that cannot rebuild a row's build the way the
//! corpus built it does not score the row ([`ToolchainSource::for_build`]).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

/// The recompile metric's definition: the C scorer id (in which `csyntax`
/// finds the function, `dataset` the targets and `dwarf` their ranges) and a
/// hash of the RECOMPILE files of `scoring_files.rs` (`build.rs`). A change to
/// either gives every recompile line a new id; `load_table` refuses a table
/// whose lines do not share one, or whose id names another scorer than its
/// rows. The toolchain is not in it: that is a fact of the run ([`identify`]),
/// recorded on every line.
pub fn recompile_id() -> String {
    format!(
        "{}.recompile+{}",
        crate::score::SCORER,
        env!("FRESHBENCH_RECOMPILE_SRC")
    )
}

#[derive(Clone, Debug)]
pub struct Toolchain {
    /// compiler command up to (not including) flags and files, e.g. ["clang", "--target=..."]
    pub cc: Vec<String>,
    /// environment for the compiler (the build image's fbcc wrapper reads FB_ARCH/FB_FLAGS)
    pub env: Vec<(String, String)>,
    /// the build's optimization flags, e.g. ["-O2", "-fno-inline"]
    pub flags: Vec<String>,
    pub objdump: PathBuf,
    /// x86_64, i686, aarch64 or armv7 (disassembly syntax)
    pub arch: String,
    /// the compiler family, `gcc` or `clang`: the spelling of the permissive
    /// flags it gets ([`permissive_flags`])
    pub compiler: String,
    /// the arguments after `cc[0]` that make it print its identity
    pub version_args: Vec<String>,
}

/// One rule, two spellings: what makes the compiler accept the C that GCC's
/// `-fpermissive` accepts. GCC 14 and later make these diagnostics errors in
/// C99 and later, and `-fpermissive` makes them warnings again; Clang makes
/// them errors by default, ignores `-fpermissive`, and takes `-Wno-error=` of
/// each. `return-type` and `incompatible-pointer-types` are the groups that
/// hold Clang's `return-mismatch` and `incompatible-function-pointer-types`,
/// and exist in every Clang. None: a compiler this file has no rule for.
pub fn permissive_flags(compiler: &str) -> Option<&'static [&'static str]> {
    match compiler {
        "gcc" => Some(&["-fpermissive"]),
        "clang" => Some(&[
            "-Wno-error=implicit-function-declaration",
            "-Wno-error=implicit-int",
            "-Wno-error=int-conversion",
            "-Wno-error=incompatible-pointer-types",
            "-Wno-error=return-type",
        ]),
        _ => None,
    }
}

/// Where the compilers come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolchainSource {
    /// the build image's `fbcc-<compiler>` wrappers: the compiler, target and
    /// base flags that built the corpus
    Image,
    /// an LLVM bin directory (`clang`, `llvm-objdump`) for local checks: it
    /// rebuilds x86-64 Clang builds only
    Llvm(PathBuf),
}

/// The architectures the build image's `fbcc` wrapper builds for (`build/fbcc.py`).
const IMAGE_ARCHES: [&str; 4] = ["x86_64", "i686", "aarch64", "armv7"];

impl ToolchainSource {
    /// The toolchain that rebuilds the build (arch, compiler) with its `flags`
    /// the way the corpus was built, or why this source cannot. A row it
    /// cannot rebuild is not measured; it is never compiled with another
    /// compiler or for another target.
    pub fn for_build(&self, arch: &str, compiler: &str, flags: &str) -> Result<Toolchain, String> {
        match self {
            ToolchainSource::Image => {
                if permissive_flags(compiler).is_none() || !IMAGE_ARCHES.contains(&arch) {
                    return Err(format!(
                        "the build image has no {arch} {compiler} compiler wrapper"
                    ));
                }
                Ok(image_toolchain(arch, compiler, flags))
            }
            ToolchainSource::Llvm(dir) => {
                if arch != "x86_64" || compiler != "clang" {
                    return Err(format!(
                        "a local LLVM toolchain rebuilds x86_64 clang builds only, not {arch} {compiler}"
                    ));
                }
                Ok(Toolchain {
                    cc: vec![
                        dir.join("clang").display().to_string(),
                        "--target=x86_64-linux-gnu".into(),
                    ],
                    env: vec![],
                    flags: flags.split_whitespace().map(str::to_string).collect(),
                    objdump: dir.join("llvm-objdump"),
                    arch: arch.into(),
                    compiler: compiler.into(),
                    version_args: vec!["--version".into()],
                })
            }
        }
    }
}

/// The first line of `program args`'s standard output that `keep` accepts.
fn version_line(
    program: &Path,
    args: &[String],
    env: &[(String, String)],
    keep: impl Fn(&str) -> bool,
) -> Result<String> {
    let o = Command::new(program)
        .args(args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .envs(C_LOCALE)
        .output()
        .with_context(|| format!("run {}", program.display()))?;
    if !o.status.success() {
        bail!("{} {} failed", program.display(), args.join(" "));
    }
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && keep(l))
        .map(str::to_string)
        .with_context(|| format!("{} printed no version", program.display()))
}

/// `program` as `Command` finds it: a path, or the first match on `PATH`.
fn resolve(program: &Path) -> Option<PathBuf> {
    if program.components().count() > 1 {
        return Some(program.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(program))
        .find(|p| p.is_file())
}

/// What compiles and disassembles: `<compiler command>: <its version line>;
/// cc sha256: <16 hex>; objdump: <llvm-objdump's version line>`. The command
/// is the program's file name and its target arguments, never a directory,
/// so one toolchain reads the same on every machine; `fbcc-*` is the build
/// image's wrapper. The version line is the real compiler's (the wrapper
/// prints it with its target); the hash is of the file `cc[0]` names, links
/// followed: for the image that is `fbcc.py` itself, so the flags it adds
/// (`-g -fno-builtin`, the default `-std`, Clang's `-Wno-error`) are in the
/// identity, and for a local LLVM it is the compiler binary.
pub fn identify(tc: &Toolchain) -> Result<String> {
    let cc = Path::new(&tc.cc[0]);
    let version = version_line(cc, &tc.version_args, &tc.env, |_| true)?;
    let program = resolve(cc).with_context(|| format!("find {}", cc.display()))?;
    let bytes = std::fs::read(&program).with_context(|| format!("read {}", program.display()))?;
    let digest = crate::manifest::sha256_bytes(&bytes);
    // llvm-objdump prints a banner line before the one with the version
    let objdump = version_line(&tc.objdump, &["--version".into()], &[], |l| {
        l.contains("version")
    })?;
    let mut command = vec![cc
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()];
    command.extend(tc.cc[1..].iter().cloned());
    Ok(format!(
        "{}: {version}; cc sha256: {}; objdump: {objdump}",
        command.join(" "),
        &digest[..16]
    ))
}

/// The compiler's first diagnostic as a deterministic line: the first line
/// that is an error (`<file>:<line>:<col>: error: ...`, or a driver's
/// `<program>: error: ...`) with every directory removed. The file becomes
/// its name, and any of `dirs` (where the output was compiled) is cut out of
/// the message. A line that only contains the word (`f.c: In function
/// 'error_exit':`, `2 errors generated.`) is not a diagnostic. At most 300
/// characters; "compile failed" when there is none.
pub fn first_diagnostic(stderr: &str, dirs: &[&str]) -> String {
    for line in stderr.lines() {
        let Some(at) = [": error: ", ": fatal error: "]
            .iter()
            .filter_map(|m| line.find(m))
            .min()
        else {
            continue;
        };
        let location = &line[..at];
        let mut message = line[at + 2..].to_string();
        for d in dirs.iter().filter(|d| !d.is_empty()) {
            message = message.replace(&format!("{d}/"), "").replace(*d, "");
        }
        // `<file>:<line>:<col>`, `<file>:<line>` or a driver's program name
        let mut parts: Vec<&str> = location.rsplitn(3, ':').collect();
        parts.reverse();
        let numeric = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
        let (file, position) = match parts.as_slice() {
            [f, l, c] if numeric(l) && numeric(c) => (*f, format!(":{l}:{c}")),
            [f, l] if numeric(l) => (*f, format!(":{l}")),
            _ => (location, String::new()),
        };
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        return format!("{name}{position}: {message}")
            .chars()
            .take(300)
            .collect();
    }
    "compile failed".into()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecompileScore {
    pub compiles: bool,
    pub similarity: Option<f64>,
    pub exact: bool,
    pub original_insns: u32,
    pub recompiled_insns: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The environment every tool this file runs gets last, whatever the caller's
/// or the toolchain's: the C locale, so a diagnostic is the same bytes on every
/// machine (GCC quotes with `'` in C and with `‘’` in a UTF-8 locale) and no
/// message is translated.
const C_LOCALE: [(&str, &str); 3] = [("LC_ALL", "C"), ("LANG", "C"), ("LANGUAGE", "C")];

fn compile(tc: &Toolchain, src: &Path, obj: &Path) -> Result<(bool, String)> {
    let mut c = Command::new(&tc.cc[0]);
    c.envs(tc.env.iter().map(|(k, v)| (k, v))).envs(C_LOCALE);
    let permissive = permissive_flags(&tc.compiler)
        .with_context(|| format!("no permissive flags for the compiler {}", tc.compiler))?;
    c.args(&tc.cc[1..])
        .args(&tc.flags)
        .args([
            "-c",
            "-w",
            "-std=gnu17",
            "-fno-builtin",
            "-fdiagnostics-color=never",
        ])
        .args(permissive);
    c.arg(src).arg("-o").arg(obj);
    let o = c.output().with_context(|| format!("run {}", tc.cc[0]))?;
    Ok((
        o.status.success(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    ))
}

/// One disassembled instruction (or literal-pool word).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insn {
    /// mnemonic and operands as printed; constants kept; a code address with a
    /// `<sym+off>` annotation becomes `@+off` when it lies inside the function
    /// (so a branch is compared by where it goes) and `ADDR` otherwise
    pub text: String,
    /// the object file has a relocation in this instruction: its address
    /// operand is not known until link time
    pub reloc: bool,
    /// Symbol annotation of an out-of-function direct control transfer.
    pub external_target: Option<String>,
    /// Full relocation records, retaining type, symbol and addend.
    pub relocations: Vec<String>,
}

fn comment_start(arch: &str) -> &'static str {
    match arch {
        "aarch64" => "//",
        "armv7" => " @", // `#` is the immediate marker on ARM, not a comment
        _ => "#",        // x86 AT&T: immediates are `$n`
    }
}

/// Instructions from `llvm-objdump -d [-r] --no-show-raw-insn` text. Nothing a
/// compiler chose is dropped: immediates, displacements and registers stay.
pub fn parse_disassembly(text: &str, arch: &str) -> Vec<Insn> {
    let mut raw: Vec<(u64, String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let Some((addr, rest)) = line.split_once(':') else {
            continue;
        };
        let a = addr.trim();
        if a.is_empty() || !a.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let rest = rest.trim();
        if rest.starts_with("R_") {
            // a relocation line belongs to the instruction before it
            if let Some(last) = raw.last_mut() {
                last.2
                    .push(rest.split_whitespace().collect::<Vec<_>>().join(" "));
            }
            continue;
        }
        if rest.is_empty() || rest.starts_with('<') {
            continue;
        }
        let mut s = rest.to_string();
        if let Some(i) = s.find(comment_start(arch)) {
            s.truncate(i);
        }
        let Ok(addr) = u64::from_str_radix(a, 16) else {
            continue;
        };
        raw.push((
            addr,
            s.split_whitespace().collect::<Vec<_>>().join(" "),
            Vec::new(),
        ));
    }
    let (Some(first), Some(last)) = (raw.first().map(|r| r.0), raw.last().map(|r| r.0)) else {
        return vec![];
    };
    raw.into_iter()
        .map(|(_, s, relocations)| {
            let external_target = external_target(&s, first, last);
            Insn {
                text: relative_targets(&s, first, last),
                reloc: !relocations.is_empty(),
                external_target,
                relocations,
            }
        })
        .collect()
}

/// Identify direct branch/call annotations outside the function. Do not treat
/// an address inside the current function as a symbol reference.
fn external_target(s: &str, first: u64, last: u64) -> Option<String> {
    let (before, annotation) = s.split_once('<')?;
    let symbol = annotation.split_once('>')?.0;
    let address = before.split_whitespace().last()?.strip_prefix("0x")?;
    let address = u64::from_str_radix(address, 16).ok()?;
    (address < first || address > last).then(|| symbol.to_string())
}

fn control_transfer(text: &str) -> bool {
    let mnemonic = text.split_whitespace().next().unwrap_or("");
    mnemonic.starts_with("call")
        || mnemonic.starts_with('j')
        || matches!(
            mnemonic,
            "b" | "bl" | "blx" | "b.w" | "b.n" | "cbz" | "cbnz" | "tbz" | "tbnz"
        )
        || mnemonic.starts_with("b.")
        || matches!(
            mnemonic,
            "beq"
                | "bne"
                | "bgt"
                | "bge"
                | "blt"
                | "ble"
                | "bhi"
                | "bls"
                | "bcc"
                | "bcs"
                | "bmi"
                | "bpl"
                | "bvs"
                | "bvc"
        )
}

/// Accept only known direct-control relocation forms for linked originals.
/// x86 PC-relative calls use the conventional -4 addend; ARM direct call
/// relocations normally have no printed addend. Other forms are not proof.
fn direct_relocation_target(record: &str) -> Option<&str> {
    let (kind, target) = record.split_once(' ')?;
    match kind {
        "R_X86_64_PLT32" | "R_X86_64_PC32" => target.strip_suffix("-0x4"),
        "R_386_PC32" | "R_386_PLT32" | "R_AARCH64_CALL26" | "R_AARCH64_JUMP26" | "R_ARM_CALL"
        | "R_ARM_JUMP24" | "R_ARM_THM_CALL" | "R_ARM_THM_JUMP24" => {
            (!target.contains('+') && !target.contains('-')).then_some(target)
        }
        _ => None,
    }
}

/// `0x401136 <f+0x10>` -> `@+0x10` for a target inside `[first, last]`, else `ADDR`.
fn relative_targets(s: &str, first: u64, last: u64) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(lt) = rest.find('<') {
        let Some(gt) = rest[lt..].find('>') else {
            break;
        };
        let before = rest[..lt].trim_end();
        let tok_start = before
            .rfind(|c: char| !(c.is_ascii_alphanumeric()))
            .map_or(0, |i| i + 1);
        let tok = &before[tok_start..];
        match u64::from_str_radix(tok.trim_start_matches("0x"), 16) {
            Ok(t) if tok.starts_with("0x") => {
                out.push_str(&before[..tok_start]);
                if t >= first && t <= last {
                    out.push_str(&format!("@+{:#x}", t - first));
                } else {
                    out.push_str("ADDR");
                }
            }
            _ => out.push_str(before),
        }
        rest = &rest[lt + gt + 1..];
    }
    out.push_str(rest);
    out.trim_end().to_string()
}

/// `text` with its link-time operands replaced by `N`: address-like numbers
/// (`ADDR`, `@+off`, displacements, bare addresses) when `addresses`, else
/// `$n` / `#n` immediates. An elided zero displacement is the same as a
/// present one (`(%rip)` vs `0x2ecd(%rip)`, `[x8]` vs `[x8, #0xfc0]`).
fn mask(text: &str, addresses: bool) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if text[i..].starts_with("ADDR") || text[i..].starts_with("@+") {
            let mut j = i + if c == 'A' { 4 } else { 2 };
            while j < b.len() && (b[j] as char).is_ascii_alphanumeric() {
                j += 1;
            }
            out.push_str(if addresses { "N" } else { &text[i..j] });
            i = j;
            continue;
        }
        let prev = if i > 0 { b[i - 1] as char } else { ' ' };
        let starts_number = (c.is_ascii_digit()
            || (c == '-' && i + 1 < b.len() && (b[i + 1] as char).is_ascii_digit()))
            && !(prev.is_ascii_alphanumeric() || prev == '_' || prev == '%' || prev == '.');
        if starts_number {
            let mut j = i + usize::from(c == '-');
            while j < b.len() && (b[j] as char).is_ascii_alphanumeric() {
                j += 1;
            }
            let immediate = prev == '$' || prev == '#';
            out.push_str(if immediate != addresses {
                "N"
            } else {
                &text[i..j]
            });
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out.replace("N(", "(").replace(", #N]", "]")
}

fn has_address_operand(text: &str) -> bool {
    mask(text, true) != text || text.contains("(%")
}

/// Are the original instruction `a` and the recompiled `b` the same
/// instruction? Identical text, or - only when `b` carries a relocation -
/// identical up to the operand the linker fills in: the address operand when
/// either has one, else the `$`/`#` immediate (`add x0, x0, :lo12:sym`).
pub fn same_insn(a: &Insn, b: &Insn) -> bool {
    // Never discard a direct control-transfer target merely because both
    // addresses were normalized to ADDR or both objects contain placeholders.
    if control_transfer(&a.text) || control_transfer(&b.text) {
        if a.reloc || b.reloc {
            if a.reloc {
                if a.relocations != b.relocations || !b.reloc {
                    return false;
                }
            } else {
                let Some(target) = a.external_target.as_deref() else {
                    return false;
                };
                let target = target.strip_suffix("@plt").unwrap_or(target);
                if b.relocations.len() != 1
                    || direct_relocation_target(&b.relocations[0]) != Some(target)
                {
                    return false;
                }
            }
        } else if a.external_target != b.external_target {
            return false;
        }
    }
    if a.text == b.text {
        return true;
    }
    if !b.reloc {
        return false;
    }
    let addresses = has_address_operand(&a.text) || has_address_operand(&b.text);
    mask(&a.text, addresses) == mask(&b.text, addresses)
}

pub fn edit_distance(a: &[Insn], b: &[Insn]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = (prev[j + 1] + 1)
                .min(cur[j] + 1)
                .min(prev[j] + usize::from(!same_insn(x, y)));
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// `llvm-objdump -d` of `file` (`what` names it in an error). A failure is
/// stored in the row's side file, so its text names no path and no
/// machine-dependent message: only what failed and the exit status.
fn objdump(tc: &Toolchain, args: &[String], file: &Path, what: &str) -> Result<String> {
    let o = Command::new(&tc.objdump)
        .args(["-d", "--no-show-raw-insn"])
        .args(args)
        .arg(file)
        .envs(C_LOCALE)
        .output()
        .map_err(|_| anyhow::anyhow!("llvm-objdump could not be run on the {what}"))?;
    if !o.status.success() {
        bail!("llvm-objdump failed on the {what} ({})", o.status);
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// (section name, start, end) of a defined function symbol in an object file;
/// the Thumb bit is not part of the address.
fn symbol_range(obj: &Path, name: &str) -> Result<(String, u64, u64)> {
    use object::{Object, ObjectSection, ObjectSymbol};
    let data = std::fs::read(obj)?;
    let f = object::File::parse(&*data)?;
    let arm = matches!(f.architecture(), object::Architecture::Arm);
    let sym = f
        .symbols()
        .find(|s| s.name() == Ok(name) && s.size() > 0)
        .with_context(|| format!("no symbol {name} in the recompiled object"))?;
    let section = match sym.section() {
        object::SymbolSection::Section(i) => f.section_by_index(i)?.name()?.to_string(),
        _ => bail!("symbol {name} is not in a section"),
    };
    let lo = if arm {
        sym.address() & !1
    } else {
        sym.address()
    };
    Ok((section, lo, lo + sym.size()))
}

/// The name the output defines (what the recompiled object's symbol is called).
fn defined_name(output: &str, wanted: &str) -> Option<String> {
    let t = crate::csyntax::parse(output).ok()?;
    let d = crate::csyntax::output_function(&t, output, wanted)?;
    crate::csyntax::function_name(d, output).map(str::to_string)
}

/// Recompile `output` (the decompiler's text for `function`) and compare it with the
/// original function `[low, high)` of the unstripped `binary`.
pub fn score(
    tc: &Toolchain,
    output: &str,
    function: &str,
    binary: &Path,
    low: u64,
    high: u64,
) -> RecompileScore {
    let mut r = RecompileScore::default();
    let Some(name) = defined_name(output, function) else {
        r.error = Some("no function definition in the output".into());
        return r;
    };
    let dir = match tempfile::tempdir() {
        Ok(d) => d,
        Err(e) => {
            r.error = Some(e.to_string());
            return r;
        }
    };
    let (src, obj) = (dir.path().join("f.c"), dir.path().join("f.o"));
    if std::fs::write(&src, output).is_err() {
        r.error = Some("write failed".into());
        return r;
    }
    match compile(tc, &src, &obj) {
        Ok((true, _)) => r.compiles = true,
        Ok((false, err)) => {
            // the temporary directory, as given and as the compiler may print
            // it (macOS: /var is /private/var)
            let given = dir.path().display().to_string();
            let real = dir
                .path()
                .canonicalize()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            r.error = Some(first_diagnostic(&err, &[&real, &given]));
            return r;
        }
        Err(e) => {
            r.error = Some(e.to_string());
            return r;
        }
    }
    let original = objdump(
        tc,
        &[
            "-r".to_string(),
            format!("--start-address={low:#x}"),
            format!("--stop-address={high:#x}"),
        ],
        binary,
        "original",
    )
    .map(|t| parse_disassembly(&t, &tc.arch));
    // the recompiled function is cut the same way as the original, by its
    // address range (symbol value and size), so a literal pool inside the
    // function is on both sides or on neither
    let recompiled = symbol_range(&obj, &name).and_then(|(section, lo, hi)| {
        objdump(
            tc,
            &[
                "-r".to_string(),
                format!("--section={section}"),
                format!("--start-address={lo:#x}"),
                format!("--stop-address={hi:#x}"),
            ],
            &obj,
            "recompiled object",
        )
        .map(|t| parse_disassembly(&t, &tc.arch))
    });
    match (original, recompiled) {
        (Ok(a), Ok(b)) => {
            let d = edit_distance(&a, &b);
            let n = a.len().max(b.len()).max(1);
            r.similarity = Some(1.0 - d as f64 / n as f64);
            r.exact = !a.is_empty() && d == 0 && a.len() == b.len();
            r.original_insns = a.len() as u32;
            r.recompiled_insns = b.len() as u32;
        }
        (Err(e), _) | (_, Err(e)) => r.error = Some(e.to_string()),
    }
    r
}

/// The build image's toolchain for (arch, compiler): the fbcc wrapper that built the
/// corpus, so the recompile uses the same compiler, target and base flags.
pub fn image_toolchain(arch: &str, compiler: &str, flags: &str) -> Toolchain {
    Toolchain {
        cc: vec![format!("fbcc-{compiler}")],
        env: vec![
            ("FB_ARCH".into(), arch.into()),
            ("FB_FLAGS".into(), flags.into()),
        ],
        flags: vec![],
        objdump: PathBuf::from("/opt/llvm/bin/llvm-objdump"),
        arch: arch.to_string(),
        compiler: compiler.to_string(),
        // the wrapper prints the real compiler's first version line and its target
        version_args: vec!["--fb-version".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insns(text: &str, arch: &str) -> Vec<Insn> {
        parse_disassembly(text, arch)
    }

    #[test]
    fn constants_survive_and_only_relocations_are_wild() {
        // AArch64: `#` is an immediate, not a comment
        let a = insns(
            "0000000000000000 <f>:\n 0:\tmov\tw0, #0x1\n 4:\tret\n",
            "aarch64",
        );
        let b = insns(
            "0000000000000000 <f>:\n 0:\tmov\tw0, #0x2\n 4:\tret\n",
            "aarch64",
        );
        assert_eq!(a[0].text, "mov w0, #0x1");
        assert_eq!(edit_distance(&a, &b), 1);
        assert_eq!(edit_distance(&a, &a), 0);
        // x86: a hex immediate is a constant too
        let x = insns(" 0:\taddl\t$0x11, %eax\n", "x86_64");
        let y = insns(" 0:\taddl\t$0x12, %eax\n", "x86_64");
        assert!(!same_insn(&x[0], &y[0]));
    }

    #[test]
    fn external_calls_keep_symbol_identity() {
        let a = insns(" 1000: callq 0x2000 <foo@plt>\n", "x86_64");
        let b = insns(" 1000: callq 0x3000 <bar@plt>\n", "x86_64");
        assert_eq!(edit_distance(&a, &b), 1);
        let same = insns(
            " 0: callq 0x5 <f+0x5>\n 1: R_X86_64_PLT32 foo-0x4\n",
            "x86_64",
        );
        let wrong = insns(
            " 0: callq 0x5 <f+0x5>\n 1: R_X86_64_PLT32 bar-0x4\n",
            "x86_64",
        );
        assert_eq!(edit_distance(&a, &same), 0);
        assert_eq!(edit_distance(&a, &wrong), 1);
        assert_eq!(edit_distance(&same, &wrong), 1);
    }

    #[test]
    fn linked_original_against_relocatable_object() {
        // the linked original: resolved call and GOT load, a branch inside f
        let orig = insns(
            "0000000000401130 <f>:\n\
  401130:\tcmpl\t$0x4, %edi\n\
  401133:\tjl\t0x40114b <f+0x1b>\n\
  401135:\tcallq\t0x401030 <ext@plt>\n\
  40113a:\tmovq\t0x2e9f(%rip), %rcx            # 0x403fe0 <g>\n\
  401141:\tmovl\t$0x5, 0x2ec5(%rip)            # 0x404010 <h>\n\
  40114b:\tretq\n",
            "x86_64",
        );
        // the recompiled object: relocations, zero displacements
        let obj = "0000000000000000 <f>:\n\
       0:\tcmpl\t$0x4, %edi\n\
       3:\tjl\t0x1b <f+0x1b>\n\
       5:\tcallq\t0xa <f+0xa>\n\
\t\t0000000000000006:  R_X86_64_PLT32\text-0x4\n\
       a:\tmovq\t(%rip), %rcx            # 0x11 <f+0x11>\n\
\t\t000000000000000d:  R_X86_64_REX_GOTPCRELX\tg-0x4\n\
      11:\tmovl\t$0x5, (%rip)            # 0x1b <f+0x1b>\n\
\t\t0000000000000013:  R_X86_64_PC32\th-0x8\n\
      1b:\tretq\n";
        let rec = insns(obj, "x86_64");
        assert_eq!(rec.iter().filter(|i| i.reloc).count(), 3);
        assert_eq!(orig[1].text, "jl @+0x1b");
        assert_eq!(edit_distance(&orig, &rec), 0);
        // the stored constant is still compared on a relocated instruction
        let wrong = insns(&obj.replace("$0x5, (%rip)", "$0x6, (%rip)"), "x86_64");
        assert_eq!(edit_distance(&orig, &wrong), 1);
        // a branch to another place in the function is a different instruction
        let moved = insns(
            &obj.replace("jl\t0x1b <f+0x1b>", "jl\t0x11 <f+0x11>"),
            "x86_64",
        );
        assert_eq!(edit_distance(&orig, &moved), 1);
        // without a relocation nothing is wild
        let no_reloc = insns(
            &obj.replace("\t\t0000000000000006:  R_X86_64_PLT32\text-0x4\n", ""),
            "x86_64",
        );
        assert_eq!(no_reloc.iter().filter(|i| i.reloc).count(), 2);
        assert_eq!(edit_distance(&orig, &no_reloc), 1);
    }

    #[test]
    fn aarch64_page_and_lo12() {
        let orig = insns(
            "  400580:\tadrp\tx8, 0x411000 <g>\n  400584:\tldr\tx8, [x8, #0xfc0]\n  400588:\tadd\tw0, w8, #0x2\n  40058c:\tbl\t0x400460 <ext@plt>\n",
            "aarch64",
        );
        let obj =
            "       0:\tadrp\tx8, 0x0 <f>\n\t\t0000000000000000:  R_AARCH64_ADR_GOT_PAGE\tg\n\
       4:\tldr\tx8, [x8]\n\t\t0000000000000004:  R_AARCH64_LD64_GOT_LO12_NC\tg\n\
       8:\tadd\tw0, w8, #0x2\n\
       c:\tbl\t0xc <f+0xc>\n\t\t000000000000000c:  R_AARCH64_CALL26\text\n";
        assert_eq!(edit_distance(&orig, &insns(obj, "aarch64")), 0);
        let wrong = insns(
            &obj.replace("add\tw0, w8, #0x2", "add\tw0, w8, #0x3"),
            "aarch64",
        );
        assert_eq!(edit_distance(&orig, &wrong), 1);
        // ARM: `@` starts the comment
        let arm = insns(
            "       c:\tblt\t0x28 <f+0x28>           @ imm = #0x14\n      10:\tadd\tr0, r0, #17\n",
            "armv7",
        );
        assert_eq!(arm[1].text, "add r0, r0, #17");
        assert!(
            !arm[0].text.contains('@') || arm[0].text.contains("@+") || arm[0].text == "blt ADDR"
        );
    }

    /// Needs an LLVM with an x86-64 ELF target (Homebrew's or the build image's).
    #[test]
    fn recompile_roundtrip_when_llvm_present() {
        let llvm = [
            "/opt/llvm/bin",
            "/opt/homebrew/opt/llvm/bin",
            "/usr/lib/llvm-18/bin",
        ]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.join("clang").exists() && p.join("llvm-objdump").exists());
        let Some(llvm) = llvm else { return };
        let tc = Toolchain {
            cc: vec![
                llvm.join("clang").display().to_string(),
                "--target=x86_64-linux-gnu".into(),
            ],
            env: vec![],
            flags: vec!["-O2".into()],
            objdump: llvm.join("llvm-objdump"),
            arch: "x86_64".into(),
            compiler: "clang".into(),
            version_args: vec!["--version".into()],
        };
        let d = tempfile::tempdir().unwrap();
        // the "original": compile a source function to an object, use it as the binary
        let orig_src = d.path().join("o.c");
        std::fs::write(&orig_src, "int f(int a){ return a * 3 + 1; }\n").unwrap();
        let orig = d.path().join("o.o");
        assert!(Command::new(&tc.cc[0])
            .args(&tc.cc[1..])
            .args(["-O2", "-c"])
            .arg(&orig_src)
            .arg("-o")
            .arg(&orig)
            .status()
            .unwrap()
            .success());
        let data = std::fs::read(&orig).unwrap();
        let f = object::File::parse(&*data).unwrap();
        use object::{Object, ObjectSymbol};
        let sym = f.symbols().find(|s| s.name() == Ok("f")).unwrap();
        let (lo, hi) = (sym.address(), sym.address() + sym.size());
        let same = score(
            &tc,
            "int FUN_00001000(int param_1)\n{\n  return param_1 * 3 + 1;\n}\n",
            "f",
            &orig,
            lo,
            hi,
        );
        assert!(same.compiles && same.exact, "{same:?}");
        // a type the output uses but never defines is not supplied: no fixups
        for undefined in [
            "undefined4 f(uint a)\n{\n  return a * 3 + 1;\n}\n",
            "int f(int a)\n{\n  Foo x = 0;\n  return a * 3 + 1 + (int)x;\n}\n",
        ] {
            let r = score(&tc, undefined, "f", &orig, lo, hi);
            assert!(!r.compiles && r.error.is_some(), "{r:?}");
        }
        // what the decompiler defines itself is its own business
        let own = score(
            &tc,
            "typedef unsigned int uint;\nuint f(uint a)\n{\n  return a * 3 + 1;\n}\n",
            "f",
            &orig,
            lo,
            hi,
        );
        assert!(own.compiles, "{own:?}");
        let other = score(
            &tc,
            "int f(int a)\n{\n  return a * 7 - 2;\n}\n",
            "f",
            &orig,
            lo,
            hi,
        );
        assert!(other.compiles && !other.exact && other.similarity.unwrap() < 1.0);
        let broken = score(
            &tc,
            "int f(int a)\n{\n  return a->b;\n}\n",
            "f",
            &orig,
            lo,
            hi,
        );
        assert!(!broken.compiles && broken.error.is_some());
    }

    /// The review's case on every M1 ISA: a function recompiled with another
    /// constant is not instruction-identical, and one that calls and loads a
    /// global (relocations) is identical to itself.
    #[test]
    fn a_wrong_constant_is_never_exact_on_any_isa() {
        let Some(llvm) = ["/opt/llvm/bin", "/opt/homebrew/opt/llvm/bin"]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.join("clang").exists() && p.join("llvm-objdump").exists())
        else {
            return;
        };
        let src = |k: u32| {
            format!(
                "extern int ext(int); extern int g;\nint f(int a)\n{{\n  if (a > 3) g = ext(a) + 17;\n  return a * 3 + {k};\n}}\n"
            )
        };
        for (arch, target) in [
            ("x86_64", "x86_64-linux-gnu"),
            ("i686", "i686-linux-gnu"),
            ("aarch64", "aarch64-linux-gnu"),
            ("armv7", "armv7-linux-gnueabihf"),
        ] {
            let tc = Toolchain {
                cc: vec![
                    llvm.join("clang").display().to_string(),
                    format!("--target={target}"),
                ],
                env: vec![],
                flags: vec!["-O1".into(), "-fPIC".into()],
                objdump: llvm.join("llvm-objdump"),
                arch: arch.into(),
                compiler: "clang".into(),
                version_args: vec!["--version".into()],
            };
            let d = tempfile::tempdir().unwrap();
            let (c, o) = (d.path().join("o.c"), d.path().join("o.o"));
            std::fs::write(&c, src(1)).unwrap();
            assert!(Command::new(&tc.cc[0])
                .args(&tc.cc[1..])
                .args(["-O1", "-fPIC", "-c"])
                .arg(&c)
                .arg("-o")
                .arg(&o)
                .status()
                .unwrap()
                .success());
            let data = std::fs::read(&o).unwrap();
            let f = object::File::parse(&*data).unwrap();
            use object::{Object, ObjectSymbol};
            let sym = f.symbols().find(|s| s.name() == Ok("f")).unwrap();
            let (lo, hi) = (sym.address() & !1, (sym.address() & !1) + sym.size());
            let same = score(&tc, &src(1), "f", &o, lo, hi);
            assert!(same.compiles && same.exact, "{arch}: {same:?}");
            let wrong = score(&tc, &src(2), "f", &o, lo, hi);
            assert!(wrong.compiles && !wrong.exact, "{arch}: {wrong:?}");
            assert!(wrong.similarity.unwrap() < 1.0, "{arch}: {wrong:?}");
        }
    }

    /// The first candidate whose `--version` `is` accepts; with
    /// `FRESHBENCH_REQUIRE_TOOLCHAIN` set (CI) none fails the test instead of
    /// skipping it.
    fn find(what: &str, candidates: &[&str], is: impl Fn(&str) -> bool) -> Option<String> {
        let found = candidates.iter().find(|c| {
            Command::new(c)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success() && is(&String::from_utf8_lossy(&o.stdout)))
        });
        if found.is_none() {
            assert!(
                std::env::var_os("FRESHBENCH_REQUIRE_TOOLCHAIN").is_none(),
                "no {what} found and FRESHBENCH_REQUIRE_TOOLCHAIN is set"
            );
            eprintln!("SKIPPED: no {what} (set FRESHBENCH_REQUIRE_TOOLCHAIN to fail instead)");
        }
        found.map(|c| c.to_string())
    }

    fn clang() -> Option<Toolchain> {
        let cc = find(
            "clang",
            &[
                "/opt/llvm/bin/clang",
                "/opt/homebrew/opt/llvm/bin/clang",
                "/usr/lib/llvm-18/bin/clang",
                "clang",
            ],
            |v| v.contains("clang"),
        )?;
        Some(Toolchain {
            cc: vec![cc, "--target=x86_64-linux-gnu".into()],
            env: vec![],
            flags: vec!["-O2".into()],
            objdump: PathBuf::from("llvm-objdump"),
            arch: "x86_64".into(),
            compiler: "clang".into(),
            version_args: vec!["--version".into()],
        })
    }

    #[test]
    fn the_first_diagnostic_has_no_directory_and_skips_lines_that_only_say_error() {
        let run = |dir: &str| {
            format!(
                "{dir}/f.c: In function 'error_exit':\n\
                 {dir}/f.c:3:9: error: implicit declaration of function 'k' [-Wimplicit-function-declaration]\n\
                 {dir}/f.c:4:2: error: second one\n\
                 2 errors generated.\n"
            )
        };
        let a = first_diagnostic(&run("/tmp/.tmpAbC123"), &["/tmp/.tmpAbC123"]);
        let b = first_diagnostic(
            &run("/private/var/folders/x/.tmpZz9"),
            &["/var/folders/x/.tmpZz9"],
        );
        assert_eq!(a, b);
        assert_eq!(
            a,
            "f.c:3:9: error: implicit declaration of function 'k' [-Wimplicit-function-declaration]"
        );
        // a driver's error, and one that names the directory in its message
        assert_eq!(
            first_diagnostic("/opt/llvm/bin/clang: error: no input files\n", &[]),
            "clang: error: no input files"
        );
        assert_eq!(
            first_diagnostic(
                "f.c:1:10: fatal error: '/tmp/.tmpQ/x.h' file not found\n",
                &["/tmp/.tmpQ"]
            ),
            "f.c:1:10: fatal error: 'x.h' file not found"
        );
        assert_eq!(first_diagnostic("", &[]), "compile failed");
    }

    /// The identity names the program and its target, never its directory.
    #[test]
    fn the_toolchain_identity_has_no_directory() {
        let Some(mut tc) = clang() else { return };
        let Some(objdump) = [
            "/opt/llvm/bin/llvm-objdump",
            "/opt/homebrew/opt/llvm/bin/llvm-objdump",
            "/usr/lib/llvm-18/bin/llvm-objdump",
        ]
        .iter()
        .find(|p| Path::new(p).exists()) else {
            return;
        };
        tc.objdump = PathBuf::from(objdump);
        let id = identify(&tc).unwrap();
        assert!(id.starts_with("clang --target=x86_64-linux-gnu: "), "{id}");
        assert!(id.contains("; objdump: ") && id.contains("version"), "{id}");
        assert!(!id.contains("/opt/") && !id.contains("/usr/"), "{id}");
        assert_eq!(id, identify(&tc).unwrap());
    }
}
