//! D5 local static verifier. Exact symbolic equality is a sufficient proof,
//! unequal expressions are not evidence of inequivalence without a witness.
use std::{collections::BTreeMap, path::Path, process::Command};

use anyhow::{Context, Result};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, OpKind, Register};
use object::{Object, ObjectSection, ObjectSymbol};
use serde::Serialize;

use crate::{
    data_flow::{self, Expr},
    manifest::sha256_bytes,
};

const MAX_CODE: usize = 512;
const MAX_INSNS: usize = 64;
const ARGS: [Register; 6] = [
    Register::EDI,
    Register::ESI,
    Register::EDX,
    Register::ECX,
    Register::R8D,
    Register::R9D,
];
const GCC_FLAGS: &[&str] = &[
    "-m64",
    "-O2",
    "-c",
    "-w",
    "-std=gnu17",
    "-fno-builtin",
    "-fdiagnostics-color=never",
    "-fpermissive",
];

fn allowed(r: Register) -> bool {
    matches!(
        r,
        Register::EAX
            | Register::ECX
            | Register::EDX
            | Register::ESI
            | Register::EDI
            | Register::R8D
            | Register::R9D
            | Register::R10D
            | Register::R11D
    )
}
fn low32(r: Register) -> Option<Register> {
    let r = match r {
        Register::RAX => Register::EAX,
        Register::RCX => Register::ECX,
        Register::RDX => Register::EDX,
        Register::RSI => Register::ESI,
        Register::RDI => Register::EDI,
        Register::R8 => Register::R8D,
        Register::R9 => Register::R9D,
        Register::R10 => Register::R10D,
        Register::R11 => Register::R11D,
        _ => r,
    };
    allowed(r).then_some(r)
}

/// Independent, closed ISA subset. No flags are consumed by any accepted
/// instruction, no callee-saved registers or stack accessed except final RET.
#[derive(Clone, Copy, Debug)]
enum Value {
    Reg(Register),
    Imm(u32),
}
#[derive(Clone, Copy, Debug)]
enum Step {
    Move(Register, Value),
    Bin(char, Register, Value),
    Lea(Register, Option<Register>, Option<Register>, u32, u32),
    Ret,
}

const ENDBR64: [u8; 4] = [0xf3, 0x0f, 0x1e, 0xfa];

fn decode(bytes: &[u8]) -> Option<Vec<Step>> {
    if bytes.is_empty() || bytes.len() > MAX_CODE {
        return None;
    }
    let mut d = Decoder::new(64, bytes, DecoderOptions::NONE);
    let mut steps = Vec::new();
    // A CET landing pad at entry changes no register or memory, so it is not
    // part of the modeled behavior. Anywhere else it stays unsupported.
    if bytes.starts_with(&ENDBR64) {
        let _ = d.decode();
    }
    while d.can_decode() {
        let i = d.decode();
        if i.is_invalid()
            || i.has_lock_prefix()
            || i.has_rep_prefix()
            || i.has_repne_prefix()
            || i.segment_prefix() != Register::None
            || steps.len() == MAX_INSNS
        {
            return None;
        }
        let code = i.code();
        if code == Code::Retnq && i.len() == 1 && !d.can_decode() {
            steps.push(Step::Ret);
            return Some(steps);
        }
        if i.op0_kind() != OpKind::Register || !allowed(i.op0_register()) {
            return None;
        }
        let dst = i.op0_register();
        let s = match code {
            Code::Mov_r32_rm32
            | Code::Mov_rm32_r32
            | Code::Mov_r32_imm32
            | Code::Mov_rm32_imm32 => Step::Move(dst, operand(&i)?),
            Code::Lea_r32_m => {
                // Low 32 bits of the effective address; upper halves are not
                // needed, no memory read. Exclude RIP and other registers.
                let base = if i.memory_base() == Register::None {
                    None
                } else {
                    Some(low32(i.memory_base())?)
                };
                let index = if i.memory_index() == Register::None {
                    None
                } else {
                    Some(low32(i.memory_index())?)
                };
                Step::Lea(
                    dst,
                    base,
                    index,
                    i.memory_index_scale(),
                    i.memory_displacement64() as u32,
                )
            }
            _ => {
                let op = match code {
                    Code::Add_rm32_r32
                    | Code::Add_r32_rm32
                    | Code::Add_rm32_imm8
                    | Code::Add_rm32_imm32
                    | Code::Add_EAX_imm32 => '+',
                    Code::Sub_rm32_r32
                    | Code::Sub_r32_rm32
                    | Code::Sub_rm32_imm8
                    | Code::Sub_rm32_imm32
                    | Code::Sub_EAX_imm32 => '-',
                    Code::And_rm32_r32
                    | Code::And_r32_rm32
                    | Code::And_rm32_imm8
                    | Code::And_rm32_imm32
                    | Code::And_EAX_imm32 => '&',
                    Code::Or_rm32_r32
                    | Code::Or_r32_rm32
                    | Code::Or_rm32_imm8
                    | Code::Or_rm32_imm32
                    | Code::Or_EAX_imm32 => '|',
                    Code::Xor_rm32_r32
                    | Code::Xor_r32_rm32
                    | Code::Xor_rm32_imm8
                    | Code::Xor_rm32_imm32
                    | Code::Xor_EAX_imm32 => '^',
                    Code::Imul_r32_rm32 => '*',
                    _ => return None,
                };
                Step::Bin(op, dst, operand(&i)?)
            }
        };
        steps.push(s);
    }
    None // no final return
}

fn operand(i: &Instruction) -> Option<Value> {
    match i.op1_kind() {
        OpKind::Register if allowed(i.op1_register()) => Some(Value::Reg(i.op1_register())),
        OpKind::Immediate32 => Some(Value::Imm(i.immediate32())),
        OpKind::Immediate8to32 => Some(Value::Imm(i.immediate8to32() as u32)),
        _ => None,
    }
}

fn symbolic(steps: &[Step], arity: usize) -> Option<Expr> {
    if arity > ARGS.len() {
        return None;
    }
    let mut regs: BTreeMap<_, _> = ARGS
        .iter()
        .take(arity)
        .enumerate()
        .map(|(i, r)| (*r, Expr::Input(i as u8)))
        .collect();
    let value = |v: Value, r: &BTreeMap<Register, Expr>| match v {
        Value::Reg(reg) => r.get(&reg).cloned(),
        Value::Imm(v) => Some(Expr::Constant(v)),
    };
    for step in steps {
        let (dst, result) = match *step {
            Step::Ret => return regs.remove(&Register::EAX),
            Step::Move(dst, v) => (dst, value(v, &regs)?),
            Step::Bin('^' | '-', dst, Value::Reg(src)) if dst == src => (dst, Expr::Constant(0)),
            Step::Bin(op, dst, v) => (
                dst,
                Expr::binary(op, regs.get(&dst)?.clone(), value(v, &regs)?)?,
            ),
            Step::Lea(dst, base, index, scale, disp) => {
                let mut sum = if let Some(b) = base {
                    Some(regs.get(&b)?.clone())
                } else {
                    None
                };
                if let Some(i) = index {
                    let mut ix = regs.get(&i)?.clone();
                    if scale != 1 {
                        ix = Expr::binary('*', ix, Expr::Constant(scale))?;
                    }
                    sum = Some(if let Some(b) = sum {
                        Expr::binary('+', b, ix)?
                    } else {
                        ix
                    });
                }
                let out = match sum {
                    Some(s) if disp != 0 => Expr::binary('+', s, Expr::Constant(disp))?,
                    Some(s) => s,
                    None => Expr::Constant(disp),
                };
                (dst, out)
            }
        };
        regs.insert(dst, result);
    }
    None
}

// Concrete replay is independent of expression construction and
// canonicalization. It checks a witness without executing machine code.
fn replay(steps: &[Step], inputs: &[u32]) -> Option<u32> {
    let mut regs: BTreeMap<_, _> = ARGS.iter().copied().zip(inputs.iter().copied()).collect();
    let value = |v: Value, r: &BTreeMap<Register, u32>| match v {
        Value::Imm(n) => Some(n),
        Value::Reg(reg) => r.get(&reg).copied(),
    };
    for step in steps {
        let (dst, result) = match *step {
            Step::Ret => return regs.get(&Register::EAX).copied(),
            Step::Move(dst, v) => (dst, value(v, &regs)?),
            Step::Bin('^' | '-', dst, Value::Reg(src)) if dst == src => (dst, 0),
            Step::Bin(op, dst, v) => {
                let a = *regs.get(&dst)?;
                let b = value(v, &regs)?;
                (
                    dst,
                    match op {
                        '+' => a.wrapping_add(b),
                        '-' => a.wrapping_sub(b),
                        '*' => a.wrapping_mul(b),
                        '&' => a & b,
                        '|' => a | b,
                        '^' => a ^ b,
                        _ => return None,
                    },
                )
            }
            Step::Lea(dst, b, i, s, d) => {
                let base = match b {
                    Some(r) => *regs.get(&r)?,
                    None => 0,
                };
                let index = match i {
                    Some(r) => *regs.get(&r)?,
                    None => 0,
                };
                (
                    dst,
                    base.wrapping_add(index.wrapping_mul(s)).wrapping_add(d),
                )
            }
        };
        regs.insert(dst, result);
    }
    None
}

#[derive(Debug, Serialize)]
pub struct Witness {
    pub inputs: Vec<u32>,
    pub original_return: u32,
    pub recompiled_return: u32,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub definition: String,
    pub scope: &'static str,
    pub original_sha256: String,
    pub original_symbol: String,
    pub entry: Option<u64>,
    pub arity: Option<usize>,
    pub output_sha256: Option<String>,
    pub compiler_sha256: Option<String>,
    pub compiler_version: Option<String>,
    pub compiler_flags: &'static [&'static str],
    pub recompiled_sha256: Option<String>,
    pub status: &'static str,
    pub reason: Option<&'static str>,
    pub witness: Option<Witness>,
}

struct CodeSlice<'a> {
    entry: u64,
    bytes: &'a [u8],
}

fn function_bytes<'a>(data: &'a [u8], name: &str, original: bool) -> Option<CodeSlice<'a>> {
    let f = object::File::parse(data).ok()?;
    if f.format() != object::BinaryFormat::Elf
        || f.architecture() != object::Architecture::X86_64
        || !f.is_little_endian()
        || if original {
            !matches!(
                f.kind(),
                object::ObjectKind::Executable | object::ObjectKind::Dynamic
            )
        } else {
            f.kind() != object::ObjectKind::Relocatable
        }
    {
        return None;
    }
    let mut syms = f.symbols().filter(|s| {
        s.name() == Ok(name)
            && s.kind() == object::SymbolKind::Text
            && s.size() > 0
            && s.is_definition()
    });
    let sym = syms.next()?;
    if syms.next().is_some() || sym.size() > MAX_CODE as u64 {
        return None;
    }
    let entry = sym.address();
    let end = entry.checked_add(sym.size())?;
    let section = f.section_by_index(sym.section_index()?).ok()?;
    if section.kind() != object::SectionKind::Text {
        return None;
    }
    let lo = entry.checked_sub(section.address())?;
    let hi = lo.checked_add(sym.size())?;
    if section
        .relocations()
        .any(|(offset, _)| (lo..hi).contains(&offset))
        || f.dynamic_relocations()
            .is_some_and(|mut rs| rs.any(|(offset, _)| (entry..end).contains(&offset)))
    {
        return None;
    }
    Some(CodeSlice {
        entry,
        bytes: section
            .data()
            .ok()?
            .get(usize::try_from(lo).ok()?..usize::try_from(hi).ok()?)?,
    })
}

fn compare_steps(a: &[Step], b: &[Step], arity: usize) -> (&'static str, Option<Witness>) {
    let (Some(ae), Some(be)) = (symbolic(a, arity), symbolic(b, arity)) else {
        return ("unknown", None);
    };
    if ae == be {
        return ("equivalent", None);
    }
    // Fixed, small, deterministic witness search; failure is not a proof.
    let mut vectors = vec![
        vec![0; arity],
        vec![1; arity],
        vec![u32::MAX; arity],
        vec![0x80000000; arity],
    ];
    for i in 0..arity {
        for x in [1, 2, u32::MAX, 0x80000000] {
            let mut v = vec![0; arity];
            v[i] = x;
            vectors.push(v);
        }
    }
    let mut seed = 0x12345678u32;
    for _ in 0..64 {
        let v = (0..arity)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed
            })
            .collect();
        vectors.push(v);
    }
    for v in vectors {
        if let (Some(x), Some(y)) = (replay(a, &v), replay(b, &v)) {
            if x != y {
                return (
                    "different",
                    Some(Witness {
                        inputs: v,
                        original_return: x,
                        recompiled_return: y,
                    }),
                );
            }
        }
    }
    ("unknown", None)
}

// Read exact unsigned width and parameter count rather than the ranked
// type classes (which intentionally discard signedness).
fn unsigned_arity(data: &[u8], sub: &crate::dwarf::Subprogram, cpp: bool) -> Result<Option<usize>> {
    use gimli::{AttributeValue as A, EndianSlice, RunTimeEndian, UnitOffset};
    let file = object::File::parse(data)?;
    let sections =
        gimli::DwarfSections::load(
            |id: gimli::SectionId| match file.section_by_name(id.name()) {
                Some(s) => s.uncompressed_data(),
                None => Ok(std::borrow::Cow::Borrowed(&[][..])),
            },
        )?;
    let dwarf = sections.borrow(|s| EndianSlice::new(s, RunTimeEndian::Little));
    let mut units = dwarf.units();
    while let Some(header) = units.next()? {
        if header.offset().0 as u64 != sub.cu_offset {
            continue;
        }
        if header.address_size() != 8 {
            return Ok(None);
        }
        let unit = dwarf.unit(header)?;
        let mut cursor = unit.entries();
        let Some(cu) = cursor.next_dfs()? else {
            return Ok(None);
        };
        let language = cu.attr_value(gimli::DW_AT_language);
        let supported = if cpp {
            matches!(
                language,
                Some(A::Language(
                    gimli::DW_LANG_C_plus_plus
                        | gimli::DW_LANG_C_plus_plus_03
                        | gimli::DW_LANG_C_plus_plus_11
                        | gimli::DW_LANG_C_plus_plus_14
                ))
            )
        } else {
            matches!(
                language,
                Some(A::Language(
                    gimli::DW_LANG_C | gimli::DW_LANG_C89 | gimli::DW_LANG_C99 | gimli::DW_LANG_C11
                ))
            )
        };
        if !supported {
            return Ok(None);
        }
        let off = UnitOffset(usize::try_from(sub.die_offset - sub.cu_offset)?);
        let d = unit.entry(off)?;
        if d.attr_value(gimli::DW_AT_abstract_origin).is_some()
            || d.attr_value(gimli::DW_AT_specification).is_some()
            || !matches!(
                d.attr_value(gimli::DW_AT_calling_convention),
                None | Some(A::CallingConvention(gimli::DW_CC_normal))
            )
            || (!cpp && !matches!(d.attr_value(gimli::DW_AT_prototyped), Some(A::Flag(true))))
        {
            return Ok(None);
        }
        let is_u32 = |mut ty: Option<A<_>>| {
            for _ in 0..8 {
                let Some(A::UnitRef(off)) = ty else {
                    return false;
                };
                let Ok(t) = unit.entry(off) else {
                    return false;
                };
                if matches!(t.tag(), gimli::DW_TAG_typedef | gimli::DW_TAG_const_type) {
                    ty = t.attr_value(gimli::DW_AT_type);
                    continue;
                }
                return t.tag() == gimli::DW_TAG_base_type
                    && matches!(
                        t.attr_value(gimli::DW_AT_encoding),
                        Some(A::Encoding(gimli::DW_ATE_unsigned))
                    )
                    && t.attr_value(gimli::DW_AT_byte_size)
                        .and_then(|n| n.udata_value())
                        == Some(4)
                    && t.attr_value(gimli::DW_AT_bit_size).is_none();
            }
            false
        };
        if !is_u32(d.attr_value(gimli::DW_AT_type)) {
            return Ok(None);
        }
        let mut tree = unit.entries_tree(Some(off))?;
        let mut children = tree.root()?.children();
        let mut arity = 0;
        while let Some(c) = children.next()? {
            let d = c.entry();
            if d.tag() == gimli::DW_TAG_unspecified_parameters {
                return Ok(None);
            }
            if d.tag() != gimli::DW_TAG_formal_parameter {
                continue;
            }
            if d.attr_value(gimli::DW_AT_artificial).is_some()
                || d.attr_value(gimli::DW_AT_abstract_origin).is_some()
                || !is_u32(d.attr_value(gimli::DW_AT_type))
                || arity == ARGS.len()
            {
                return Ok(None);
            }
            arity += 1;
        }
        return Ok(Some(arity));
    }
    Ok(None)
}

/// Local pilot using an independently selected original symbol/DWARF and
/// the explicitly declared SysV ABI. Compile only closed-fragment C output.
pub fn verify(original: &[u8], name: &str, output: Option<&str>, gcc: &Path) -> Result<Report> {
    verify_for(original, name, output, gcc, false)
}

/// Only C++ functions which satisfy the exact same SysV machine-state model.
pub fn verify_cpp(original: &[u8], name: &str, output: Option<&str>, gcc: &Path) -> Result<Report> {
    verify_for(original, name, output, gcc, true)
}

fn verify_for(
    original: &[u8],
    name: &str,
    output: Option<&str>,
    gcc: &Path,
    cpp: bool,
) -> Result<Report> {
    let definition = if cpp {
        "d5-cpp-sysv-u32-v1"
    } else {
        "d5-sysv-u32-v1"
    };
    let mut r=Report {
        definition: format!("{definition}+{}.{}.{}",crate::score::SCORER,&sha256_bytes(include_bytes!("semantic_equivalence.rs"))[..16],&sha256_bytes(include_bytes!("data_flow.rs"))[..16]),
        scope:"x86-64 SysV, all 32-bit argument/return bit patterns; register-only leaf; normal ABI return",
        original_sha256:sha256_bytes(original),original_symbol:name.to_owned(),entry:None,arity:None,
        output_sha256:output.map(|o|sha256_bytes(o.as_bytes())),compiler_sha256:None,compiler_version:None,compiler_flags:GCC_FLAGS,recompiled_sha256:None,
        status:"not_applicable",reason:Some("unsupported_original"),witness:None,
    };
    let Some(a) = function_bytes(original, name, true) else {
        return Ok(r);
    };
    r.entry = Some(a.entry);
    let subs = crate::dwarf::subprograms(original)?;
    let mut matches = subs.iter().filter(|s| s.entry == a.entry);
    let Some(sub) = matches.next() else {
        r.reason = Some("missing_dwarf");
        return Ok(r);
    };
    if matches.next().is_some()
        || sub.origin.is_some()
        || sub.ranges != [(a.entry, a.entry + a.bytes.len() as u64)]
    {
        r.reason = Some("ambiguous_dwarf_range");
        return Ok(r);
    }
    let Some(arity) = unsigned_arity(original, sub, cpp)? else {
        r.reason = Some("unsupported_abi_signature");
        return Ok(r);
    };
    r.arity = Some(arity);
    let Some(asteps) = decode(a.bytes) else {
        return Ok(r);
    };
    if symbolic(&asteps, arity).is_none() {
        r.reason = Some("unsupported_original_state");
        return Ok(r);
    }
    r.status = "unknown";
    let Some(output) = output else {
        r.reason = Some("missing_output");
        return Ok(r);
    };
    let parsed = match data_flow::lower(output) {
        Ok(f) if usize::from(f.arity) == arity => f,
        _ => {
            r.reason = Some("unsupported_output_or_arity");
            return Ok(r);
        }
    };
    // Absolute path is required, and the same executable is hashed and used.
    anyhow::ensure!(
        gcc.is_absolute(),
        "--gcc must be an absolute executable path"
    );
    let compiler = std::fs::read(gcc).context("read compiler executable")?;
    r.compiler_sha256 = Some(sha256_bytes(&compiler));
    let version = Command::new(gcc)
        .arg("--version")
        .env("LC_ALL", "C")
        .output()
        .context("identify GCC")?;
    anyhow::ensure!(version.status.success(), "compiler identity failed");
    r.compiler_version = Some(
        String::from_utf8_lossy(&version.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .to_owned(),
    );
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("f.c");
    let obj = dir.path().join("f.o");
    std::fs::write(&src, output.as_bytes())?;
    let compiled = Command::new(gcc)
        .args(GCC_FLAGS)
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .env("LC_ALL", "C")
        .output()
        .context("compile exact printed C")?;
    if !compiled.status.success() {
        r.reason = Some("compile_failed");
        return Ok(r);
    }
    let data = std::fs::read(obj)?;
    r.recompiled_sha256 = Some(sha256_bytes(&data));
    let Some(b) = function_bytes(&data, &parsed.name, false) else {
        r.reason = Some("unsupported_recompiled_symbol");
        return Ok(r);
    };
    let Some(bsteps) = decode(b.bytes) else {
        r.reason = Some("unsupported_recompiled_instructions");
        return Ok(r);
    };
    let (status, witness) = compare_steps(&asteps, &bsteps, arity);
    r.status = status;
    r.reason = (status == "unknown").then_some("proof_inconclusive_or_unsupported_state");
    r.witness = witness;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_byte_fixtures() {
        // mov eax,edi; sub eax,esi; ret vs swapped order
        let a = decode(&[0x89, 0xf8, 0x29, 0xf0, 0xc3]).unwrap();
        let b = decode(&[0x89, 0xf0, 0x29, 0xf8, 0xc3]).unwrap();
        assert_eq!(replay(&a, &[0, 1]), Some(u32::MAX));
        assert_eq!(compare_steps(&a, &a, 2).0, "equivalent");
        let (status, w) = compare_steps(&a, &b, 2);
        assert_eq!(status, "different");
        assert!(w.is_some());
        // LEA eax,[rdi+rsi] vs MOV/ADD
        let c = decode(&[0x8d, 0x04, 0x37, 0xc3]).unwrap();
        let d = decode(&[0x89, 0xf8, 0x01, 0xf0, 0xc3]).unwrap();
        assert_eq!(compare_steps(&c, &d, 2).0, "equivalent");
        assert_eq!(replay(&c, &[u32::MAX, 2]), Some(1));
        // add 0: equivalent but not proved by the normal form.
        let e = decode(&[0x89, 0xf8, 0x83, 0xc0, 0x00, 0xc3]).unwrap();
        let f = decode(&[0x89, 0xf8, 0xc3]).unwrap();
        assert_eq!(compare_steps(&e, &f, 1).0, "unknown");
    }

    #[test]
    fn leading_endbr64_is_accepted_and_only_there() {
        // Distribution GCCs default to -fcf-protection: endbr64; mov eax,edi; sub eax,esi; ret
        let marked = decode(&[0xf3, 0x0f, 0x1e, 0xfa, 0x89, 0xf8, 0x29, 0xf0, 0xc3]).unwrap();
        let plain = decode(&[0x89, 0xf8, 0x29, 0xf0, 0xc3]).unwrap();
        assert_eq!(compare_steps(&marked, &plain, 2).0, "equivalent");
        for bytes in [
            // not first, twice, the 32-bit marker, and a rep-prefixed ordinary instruction
            &[0x89, 0xf8, 0xf3, 0x0f, 0x1e, 0xfa, 0xc3][..],
            &[0xf3, 0x0f, 0x1e, 0xfa, 0xf3, 0x0f, 0x1e, 0xfa, 0xc3][..],
            &[0xf3, 0x0f, 0x1e, 0xfb, 0x89, 0xf8, 0xc3][..],
            &[0xf3, 0x89, 0xf8, 0xc3][..],
        ] {
            assert!(decode(bytes).is_none(), "{bytes:?}");
        }
    }

    #[test]
    fn refuse_unsafe_and_uninitialized() {
        for bytes in [
            &[0x89, 0x07, 0xc3][..],
            &[0x89, 0xf8][..],
            &[0xc3, 0x90][..],
            &[0xeb, 0x00, 0xc3][..],
            &[0x89, 0xfb, 0xc3][..],
            &[0xc2, 0x10, 0x00][..],
            &[0xf0, 0x01, 0xf8, 0xc3][..],
        ] {
            assert!(decode(bytes).is_none(), "{bytes:?}");
        }
        let a = decode(&[0x89, 0xf0, 0xc3]).unwrap();
        assert!(symbolic(&a, 1).is_none());
    }

    #[test]
    fn compiled_gcc_fixture_never_executed() -> Result<()> {
        if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Ok(());
        }
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("f.c");
        let elf = dir.path().join("f");
        std::fs::write(
            &src,
            "unsigned int f(unsigned int a,unsigned int b){return a-b;} int signed_f(int a){return a;} unsigned int vararg(unsigned int a,...){return a;} int main(void){return 0;}",
        )?;
        let gcc = Path::new("/usr/bin/gcc");
        assert!(Command::new(gcc)
            .args(["-g", "-O2", "-std=c11"])
            .arg(&src)
            .arg("-o")
            .arg(&elf)
            .status()?
            .success());
        let data = std::fs::read(elf)?;
        let correct = verify(
            &data,
            "f",
            Some("unsigned int g(unsigned int x,unsigned int y){return x-y;}"),
            gcc,
        )?;
        assert_eq!(correct.status, "equivalent", "{correct:?}");
        let wrong = verify(
            &data,
            "f",
            Some("unsigned int g(unsigned int x,unsigned int y){return y-x;}"),
            gcc,
        )?;
        assert_eq!(wrong.status, "different", "{wrong:?}");
        assert_eq!(verify(&data, "f", None, gcc)?.status, "unknown");
        assert_eq!(
            verify(&data, "signed_f", None, gcc)?.status,
            "not_applicable"
        );
        assert_eq!(verify(&data, "vararg", None, gcc)?.status, "not_applicable");
        Ok(())
    }
}
