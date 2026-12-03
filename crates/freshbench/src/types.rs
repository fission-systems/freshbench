//! Type recovery: the function's signature and locals against DWARF.
//!
//! Types are compared as classes, not names, because a stripped binary keeps no
//! type names and every decompiler spells types its own way:
//!
//! | class | DWARF | decompiler spelling |
//! |---|---|---|
//! | `int<N>` | base type, integer encoding, N bytes (signedness dropped) | `char` `short` `int` `long` `uint64_t` `int4` `undefined4` `generic32_t` `r2sleigh_word_u32` ... |
//! | `float<N>` | base type, float encoding | `float` `double` `float8` `float64_t` |
//! | `bool` | boolean encoding | `bool` `_Bool` |
//! | `ptr` | pointer / reference | a declarator whose outermost part is `*`, `&` or `&&` |
//! | `array` | array type | a declarator whose outermost part is `[]` |
//! | `struct` | struct / union / class | `struct X` / `union X` / `class X` |
//! | `void` | no type | `void` |
//! | `enum` -> `int<N>` | enumeration of N bytes | |
//!
//! Typedefs, `const`, `volatile`, `restrict` and `_Atomic` are looked through.
//!
//! One rule serves every tool; nothing is keyed by tool. A name gets a class
//! in one of two ways:
//!
//! * **Kind vocabulary**: C and C++ names (`std::` read through),
//!   `<stdint.h>` and compiler builtins, and names that state a kind and a
//!   width (`int4`, `uint8`, `float10`, `number32_t`, `u64`). A width that
//!   reads as bytes in one dialect and as bits in another (`int8`: 8 bytes to
//!   Ghidra, 1 byte as `int8_t`) is decided by the size the tool reported for
//!   the variable, and is `unknown` without one (a return type carries no
//!   size).
//! * **Width-only placeholders** (owner decision 2026-12-03: option A, credit
//!   every one by one criterion): a name whose only content is a width is an
//!   integer of that width (a float with the unit letter `f`). The criterion
//!   (`class_of_width_only`): after an optional trailing `_t`, the last
//!   `_`-separated part is `<letters><digits>`; a single letter counts only as
//!   a unit (`u`/`i`/`s`: integer bits, `f`: float bits); no other part, and
//!   not the letters, is a C type or kind word ([`KIND_WORDS`]); the number is
//!   bits after `_t` or a unit letter, otherwise bytes. So `undefined8`,
//!   `xunknown8`, `generic64_t` and `r2sleigh_word_u64` are `int8`;
//!   `r2sleigh_unread_f64` is `float8`; `off64_t` is `int8` too. A width no C
//!   scalar has (`undefined6`, `generic512_t`) is `unknown`. Rejected:
//!   `fission_agg16` (`agg` is a kind), `struct_8`, `pointer_or_number64_t`
//!   (a pointer or a number is not one class), `st_2440_2` and `__m128` (no
//!   letters, or a letter that is no unit). Bare `undefined` states no width
//!   and is `unknown`.
//!
//! Any other name (a typedef or struct tag printed without `struct`, such as
//! `stat` or `time_t`, a qualified C++ name) maps to no class, is `unknown`
//! and never matches: a bare identifier does not say whether it names a
//! struct or a scalar typedef, and resolving it would mean the scorer
//! supplying the tool's type library.
//!
//! Per function, from the tool's evidence (`compare_evidence`), never the C text:
//! * parameters: classes by ABI position (`arg_index`), plus arity;
//! * stack locals: classes by stack slot, after one calibration shift between
//!   the tool's frame convention and DWARF's frame base;
//! * return: the reported return class, where the tool reports one.
//!
//! `perfect` = right arity, every parameter class right, every stack-slot local
//! class right. Register locals have no slot to match and are coverage only
//! (at -O2 most locals live there). The return class is not part of `perfect`:
//! most tools export no machine-readable return type, so requiring it would
//! score the export, not the recovery. It is reported as a signature part.
//! `compare` (C text) is the legacy path: arity, parameters and return.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tree_sitter::Node;

use crate::csyntax::text;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TypeClass {
    Int(u8),
    Float(u8),
    Bool,
    Ptr,
    Array,
    Struct,
    Void,
    Unknown,
}

impl std::fmt::Display for TypeClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TypeClass::Int(n) => write!(f, "int{n}"),
            TypeClass::Float(n) => write!(f, "float{n}"),
            TypeClass::Bool => write!(f, "bool"),
            TypeClass::Ptr => write!(f, "ptr"),
            TypeClass::Array => write!(f, "array"),
            TypeClass::Struct => write!(f, "struct"),
            TypeClass::Void => write!(f, "void"),
            TypeClass::Unknown => write!(f, "unknown"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Signature {
    pub ret: Option<TypeClass>,
    pub params: Vec<TypeClass>,
    pub locals: Vec<TypeClass>,
    /// locals that live in one stack slot: (frame-base offset, class), sorted
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_slots: Vec<(i64, TypeClass)>,
}

impl Signature {
    /// Whether the type metric applies: DWARF gives a parameter or a
    /// stack-slot local of a known class to check. Decided by the ground truth
    /// alone, never by what a tool reported, so a tool that reports nothing is
    /// scored (and not perfect) wherever another tool is.
    pub fn type_checkable(&self) -> bool {
        !self.params.is_empty()
            || self
                .local_slots
                .iter()
                .any(|(_, c)| *c != TypeClass::Unknown)
    }
}

/// Data model of the target: pointer, `long` and `long double` storage size
/// (what DWARF's `DW_AT_byte_size` says on that target).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataModel {
    pub long: u8,
    pub ptr: u8,
    pub long_double: u8,
}

impl DataModel {
    /// The Linux ELF ABIs of M1: LP64 with a 16-byte `long double` (x86-64:
    /// x87 extended in 16 bytes; AArch64: IEEE quad), ILP32 with 12 bytes on
    /// i686 (x87 extended) and 8 on ARMv7 (`long double` is `double`).
    pub fn for_arch(arch: &str) -> DataModel {
        let (long, ptr, long_double) = match arch {
            "i686" => (4, 4, 12),
            "armv7" => (4, 4, 8),
            _ => (8, 8, 16),
        };
        DataModel {
            long,
            ptr,
            long_double,
        }
    }
}

/// How the number in a width-suffixed type name reads.
#[derive(Clone, Copy)]
enum Unit {
    Bits,
    Bytes,
    /// a byte count in one dialect (Ghidra's `int8`, 8 bytes) and a bit
    /// count in another (`int8` as `int8_t`, 1 byte): only the reading(s)
    /// that give a real width count
    Either,
}

/// Kind-bearing width names: (stem, suffix after the number, unit, float).
/// Each stem states a kind as well as a width: C/C++ `<stdint.h>` and
/// GCC/MSVC builtins (`int32_t`, `__int128_t`, `__int64`, `_Float64`), the
/// kernel/Rust style (`u8`, `i64`), Ghidra's C++ decompiler's core and
/// generic names (`int4`, `uint8`, `float10`, `unkint3`) and rev.ng's
/// `number<bits>_t` (an integer of either signedness). Names that state only
/// a width are not listed: [`class_of_width_only`] reads them.
const WIDTH_NAMES: &[(&str, &str, Unit, bool)] = &[
    ("number", "_t", Unit::Bits, false),
    ("__uint", "_t", Unit::Bits, false),
    ("__int", "_t", Unit::Bits, false),
    ("uint", "_t", Unit::Bits, false),
    ("int", "_t", Unit::Bits, false),
    ("float", "_t", Unit::Bits, true),
    ("_Float", "", Unit::Bits, true),
    ("__int", "", Unit::Bits, false),
    ("i", "", Unit::Bits, false),
    ("u", "", Unit::Bits, false),
    ("s", "", Unit::Bits, false),
    ("unkuint", "", Unit::Bytes, false),
    ("unkint", "", Unit::Bytes, false),
    ("uint", "", Unit::Either, false),
    ("int", "", Unit::Either, false),
    ("float", "", Unit::Either, true),
];

/// The class of a scalar of `bytes` bytes, None for a width no C integer
/// (or float) has.
fn width_class(bytes: u32, float: bool, dm: DataModel) -> Option<TypeClass> {
    if float {
        match bytes {
            // x87 extended: stored as `long double` is on this target
            10 => Some(TypeClass::Float(dm.long_double)),
            2 | 4 | 8 | 12 | 16 => Some(TypeClass::Float(bytes as u8)),
            _ => None,
        }
    } else {
        [1, 2, 4, 8, 16]
            .contains(&bytes)
            .then_some(TypeClass::Int(bytes as u8))
    }
}

/// The class of a kind-bearing width name ([`WIDTH_NAMES`]), None when
/// `name` is not one. A name whose number reads as bytes in one dialect and
/// as bits in another, both real widths (`int8`, `uint16`, `float16`), is
/// decided by the tool's own reported `size` (bytes) and is `unknown`
/// without one.
fn class_of_width_name(name: &str, size: Option<u32>, dm: DataModel) -> Option<TypeClass> {
    let class = |bytes: u32, float: bool| width_class(bytes, float, dm);
    for &(stem, suffix, unit, float) in WIDTH_NAMES {
        let Some(digits) = name.strip_prefix(stem).and_then(|r| r.strip_suffix(suffix)) else {
            continue;
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(n) = digits.parse::<u32>() else {
            return Some(TypeClass::Unknown);
        };
        let as_bits = (n % 8 == 0).then(|| class(n / 8, float)).flatten();
        let as_bytes = class(n, float);
        let readings: Vec<(u32, TypeClass)> = match unit {
            Unit::Bits => as_bits.map(|c| (n / 8, c)).into_iter().collect(),
            Unit::Bytes => as_bytes.map(|c| (n, c)).into_iter().collect(),
            Unit::Either => as_bytes
                .map(|c| (n, c))
                .into_iter()
                .chain(as_bits.map(|c| (n / 8, c)))
                .collect(),
        };
        return Some(match readings.as_slice() {
            [] => TypeClass::Unknown,
            [(_, c)] => c.clone(),
            _ => readings
                .iter()
                .find(|(bytes, _)| Some(*bytes) == size)
                .map(|(_, c)| c.clone())
                .unwrap_or(TypeClass::Unknown),
        });
    }
    None
}

/// Words that state a kind: a name containing one is not width-only.
pub const KIND_WORDS: &[&str] = &[
    "int", "uint", "char", "uchar", "short", "ushort", "long", "ulong", "float", "double", "bool",
    "boolean", "void", "struct", "union", "class", "enum", "ptr", "pointer", "array", "agg",
    "code", "func", "number", "wchar", "vec",
];

/// The class of a width-only placeholder (owner decision 2026-12-03, option
/// A), None when `name` is not one. After an optional trailing `_t`, the
/// last `_`-separated part must be `<letters><digits>`. A single letter
/// counts only as a unit (`u`, `i`, `s`: integer; `f`: float; the number in
/// bits). No other part, and not the letters, may be a kind word
/// ([`KIND_WORDS`], compared in lower case). The number is bits after `_t`
/// or a unit letter, otherwise bytes. A width no C scalar has is `unknown`.
fn class_of_width_only(name: &str, dm: DataModel) -> Option<TypeClass> {
    let (stem, bits_suffix) = match name.strip_suffix("_t") {
        Some(s) if !s.is_empty() => (s, true),
        _ => (name, false),
    };
    let mut parts: Vec<&str> = stem.split('_').filter(|p| !p.is_empty()).collect();
    let last = parts.pop()?;
    let digits_at = last.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = last.split_at(digits_at);
    if letters.is_empty()
        || !letters.bytes().all(|b| b.is_ascii_alphabetic())
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let unit = matches!(letters, "u" | "i" | "s" | "f");
    if letters.len() == 1 && !unit {
        return None;
    }
    if !unit {
        parts.push(letters);
    }
    let kind = |w: &str| KIND_WORDS.contains(&w.to_ascii_lowercase().as_str());
    if parts.iter().any(|p| kind(p)) {
        return None;
    }
    let Ok(n) = digits.parse::<u32>() else {
        return Some(TypeClass::Unknown);
    };
    let float = letters == "f";
    let bytes = if unit || bits_suffix {
        (n % 8 == 0).then_some(n / 8)
    } else {
        Some(n)
    };
    Some(
        bytes
            .and_then(|b| width_class(b, float, dm))
            .unwrap_or(TypeClass::Unknown),
    )
}

/// Class of a C type name as decompilers print it (no declarator).
pub fn class_of_name(name: &str, dm: DataModel) -> TypeClass {
    class_of_sized_name(name, None, dm)
}

/// [`class_of_name`] with the size in bytes the tool reported for the value,
/// which only decides a name whose width reads two ways (`int8`).
pub fn class_of_sized_name(name: &str, size: Option<u32>, dm: DataModel) -> TypeClass {
    let words: Vec<&str> = name
        .split_whitespace()
        .filter(|w| {
            !matches!(
                *w,
                "const"
                    | "volatile"
                    | "restrict"
                    | "__restrict"
                    | "__restrict__"
                    | "__const"
                    | "__volatile"
                    | "__volatile__"
                    | "static"
                    | "register"
                    | "extern"
                    | "_Atomic"
                    | "signed"
                    | "unsigned"
            )
        })
        .collect();
    let joined = words.join(" ");
    let unsigned_only = name
        .split_whitespace()
        .any(|w| w == "unsigned" || w == "signed")
        && words.is_empty();
    if unsigned_only {
        return TypeClass::Int(4);
    }
    if words
        .first()
        .is_some_and(|w| *w == "struct" || *w == "union" || *w == "class")
    {
        return TypeClass::Struct;
    }
    if words.first().is_some_and(|w| *w == "enum") {
        return TypeClass::Int(4);
    }
    // the standard library's names in C++ spelling (`std::size_t`,
    // `::uint8_t`); any other qualified name stays unknown
    let joined = joined.strip_prefix("::").unwrap_or(&joined);
    let joined = joined.strip_prefix("std::").unwrap_or(joined);
    if let Some(c) = class_of_width_name(joined, size, dm) {
        return c;
    }
    if let Some(c) = class_of_width_only(joined, dm) {
        return c;
    }
    let i = |n: u8| TypeClass::Int(n);
    match joined {
        "void" => TypeClass::Void,
        "bool" | "_Bool" | "boolean" => TypeClass::Bool,
        "char" | "uchar" | "byte" | "BYTE" | "CHAR" | "UCHAR" | "char8_t" => i(1),
        "short" | "short int" | "ushort" | "word" | "WORD" | "wchar16" | "wchar2" | "char16_t" => {
            i(2)
        }
        "int" | "uint" | "dword" | "DWORD" | "UINT" | "INT" | "wchar_t" | "wchar32" | "wchar4"
        | "char32_t" => i(4),
        "long long" | "long long int" | "ulonglong" | "longlong" | "qword" | "QWORD" => i(8),
        "long" | "long int" | "ulong" | "LONG" | "ULONG" => i(dm.long),
        "size_t" | "ssize_t" | "intptr_t" | "uintptr_t" | "ptrdiff_t" | "off_t" => i(dm.ptr),
        "float" => TypeClass::Float(4),
        "double" => TypeClass::Float(8),
        "long double" => TypeClass::Float(dm.long_double),
        "__float128" => TypeClass::Float(16),
        _ => TypeClass::Unknown,
    }
}

/// Type text and declarator of a declaration/parameter -> class (pointer/array from the declarator).
fn class_of_decl(ty: Node, decl: Option<Node>, src: &str, dm: DataModel) -> TypeClass {
    let mut d = decl;
    while let Some(n) = d {
        match n.kind() {
            "pointer_declarator" | "abstract_pointer_declarator" | "function_declarator" => {
                return TypeClass::Ptr
            }
            "array_declarator" | "abstract_array_declarator" => return TypeClass::Array,
            "init_declarator" | "parenthesized_declarator" | "attributed_declarator" => {
                d = n
                    .child_by_field_name("declarator")
                    .or_else(|| n.named_child(0));
            }
            _ => break,
        }
    }
    let t = text(ty, src);
    if matches!(ty.kind(), "struct_specifier" | "union_specifier") {
        return TypeClass::Struct;
    }
    if ty.kind() == "enum_specifier" {
        return TypeClass::Int(4);
    }
    class_of_name(t, dm)
}

/// Signature and local classes of a function definition in C text.
pub fn from_source(def: Node, src: &str, dm: DataModel) -> Signature {
    let mut sig = Signature::default();
    if let Some(ty) = def.child_by_field_name("type") {
        // a pointer return lives in the declarator: `T *f(...)`
        let mut d = def.child_by_field_name("declarator");
        let mut ptr = false;
        while let Some(n) = d {
            if n.kind() == "pointer_declarator" {
                ptr = true;
                break;
            }
            if n.kind() == "function_declarator" {
                break;
            }
            d = n.child_by_field_name("declarator");
        }
        sig.ret = Some(if ptr {
            TypeClass::Ptr
        } else {
            class_of_decl(ty, None, src, dm)
        });
    }
    // parameters of the function_declarator
    let mut d = def.child_by_field_name("declarator");
    while let Some(n) = d {
        if n.kind() == "function_declarator" {
            if let Some(pl) = n.child_by_field_name("parameters") {
                let mut c = pl.walk();
                for p in pl.named_children(&mut c) {
                    if p.kind() != "parameter_declaration" {
                        continue; // `...`
                    }
                    let Some(ty) = p.child_by_field_name("type") else {
                        continue;
                    };
                    let cls = class_of_decl(ty, p.child_by_field_name("declarator"), src, dm);
                    if cls == TypeClass::Void && p.child_by_field_name("declarator").is_none() {
                        continue; // f(void)
                    }
                    sig.params.push(cls);
                }
            }
            break;
        }
        d = n.child_by_field_name("declarator");
    }
    // local declarations in the body (not nested functions)
    if let Some(body) = def.child_by_field_name("body") {
        let mut stack = vec![body];
        while let Some(n) = stack.pop() {
            if n.kind() == "declaration" {
                if let Some(ty) = n.child_by_field_name("type") {
                    let is_static = {
                        let mut c = n.walk();
                        let r = n.children(&mut c).any(|ch| {
                            ch.kind() == "storage_class_specifier" && text(ch, src) == "static"
                        });
                        r
                    };
                    if !is_static {
                        let mut c = n.walk();
                        for dch in n.children_by_field_name("declarator", &mut c) {
                            sig.locals.push(class_of_decl(ty, Some(dch), src, dm));
                        }
                    }
                }
                continue;
            }
            let mut c = n.walk();
            let kids: Vec<_> = n.named_children(&mut c).collect();
            stack.extend(kids.into_iter().rev());
        }
    }
    sig.locals.sort();
    sig
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TypeScore {
    pub params_truth: u32,
    pub params_output: u32,
    pub params_right: u32,
    pub return_right: bool,
    pub locals_truth: u32,
    pub locals_output: u32,
    pub locals_matched: u32,
    /// DWARF locals in one stack slot (the ones evidence can be matched to)
    #[serde(default)]
    pub slots_truth: u32,
    /// the tool reported a return type (scored in `return_right` only then)
    #[serde(default)]
    pub return_reported: bool,
    /// DWARF gives the function a return type (`return_right` can hold only then)
    #[serde(default)]
    pub return_truth: bool,
    /// evidence: arity, every parameter class and every stack-slot local right
    /// (register locals have no slot to match and are left out, as in
    /// DecBench's type metric; the return type is not part of it, since most
    /// tools do not report one). Text (legacy): arity, parameters and return.
    pub perfect: bool,
}

/// Class of a type as a tool reports it in its evidence (`char *`,
/// `unsigned int`, `int[4]`, `struct s`, `const T &`): the declarator part
/// decides pointer and array, the rest is a type name. Only the reported type
/// string is read, never the output's C text.
pub fn class_of_type_string(t: &str, dm: DataModel) -> TypeClass {
    class_of_reported_type(t, None, dm)
}

/// [`class_of_type_string`] with the size in bytes the tool reported for the
/// value (evidence `size`); it only decides a bare name whose width reads two
/// ways (`int8`), never a declarator.
pub fn class_of_reported_type(t: &str, size: Option<u32>, dm: DataModel) -> TypeClass {
    // template arguments are not part of the declarator: `map<char *, int>`
    let mut plain = String::with_capacity(t.len());
    let mut depth = 0u32;
    for ch in t.trim().chars() {
        match ch {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => plain.push(ch),
            _ => {}
        }
    }
    let split = plain.find(['*', '&', '^', '(', '[']).unwrap_or(plain.len());
    let (base, decl) = plain.split_at(split);
    match declarator_class(decl) {
        Some(c) => c,
        None => class_of_sized_name(base, size, dm),
    }
}

/// Words that may stand inside a parenthesized declarator before its `*`
/// (`void (__cdecl *)(int)`), so the group is not read as a parameter list.
const CALLING_CONVENTIONS: &[&str] = &[
    "__cdecl",
    "__stdcall",
    "__fastcall",
    "__thiscall",
    "__vectorcall",
    "__pascal",
    "__clrcall",
    "_cdecl",
    "_stdcall",
    "_fastcall",
    "__ptr32",
    "__ptr64",
];

/// The outermost type constructor of an abstract declarator (`*`, `*const`,
/// `&&`, `[4]`, `(*)(int)`, `*[4]`, `(*)[4]`), None when it has none.
///
/// * A declarator that ends in `*`, `&` or `^` (qualifiers after it ignored:
///   `*restrict`, `* __restrict`, `*volatile`) is a pointer. In C only a
///   prefix-only declarator can end so; it also reads the postfix spelling
///   some tools print, where constructors follow the element in the order
///   they apply (`undefined1[16] *`, `code() *`), the last one outermost.
/// * Otherwise, as in C: a parenthesized nested declarator binds first, then
///   the suffix (`[]`: array; `()` alone: a function, which no value has, so
///   unknown), then the prefix (`*`, `&`, `&&`, `^`). In valid C a suffix
///   chain is all `[]` or one `()`, so any top-level `[` makes it an array.
fn declarator_class(d: &str) -> Option<TypeClass> {
    // a declarator whose parentheses or brackets do not pair is no type:
    // unknown, never its base name (`int (*` is not an `int`)
    let mut parens = 0i32;
    let mut brackets = 0i32;
    for c in d.bytes() {
        match c {
            b'(' => parens += 1,
            b')' => parens -= 1,
            b'[' => brackets += 1,
            b']' => brackets -= 1,
            _ => {}
        }
        if parens < 0 || brackets < 0 {
            return Some(TypeClass::Unknown);
        }
    }
    if parens != 0 || brackets != 0 {
        return Some(TypeClass::Unknown);
    }
    let tail = d
        .trim_end()
        .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c.is_whitespace());
    if tail.ends_with(['*', '&', '^']) {
        return Some(TypeClass::Ptr);
    }
    let b = d.as_bytes();
    let mut i = 0;
    let mut pointer = false;
    // prefix: pointer operators and qualifiers
    while i < b.len() {
        match b[i] {
            b'*' | b'&' | b'^' => pointer = true,
            c if c.is_ascii_alphanumeric() || c == b'_' || c.is_ascii_whitespace() => {}
            _ => break,
        }
        i += 1;
    }
    if b.get(i) == Some(&b'(') {
        let mut depth = 0u32;
        let mut end = None;
        for (k, c) in b.iter().enumerate().skip(i) {
            match c {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(k);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            return Some(TypeClass::Unknown);
        };
        let mut inner = d[i + 1..end].trim_start();
        while let Some(cc) = CALLING_CONVENTIONS.iter().find(|w| {
            inner.starts_with(**w)
                && !inner[w.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        }) {
            inner = inner[cc.len()..].trim_start();
        }
        // a nested declarator, not a parameter list
        if inner.starts_with(['*', '&', '^', '(', '[']) {
            if let Some(c) = declarator_class(inner) {
                return Some(c);
            }
            i = end + 1;
        }
    }
    let mut depth = 0u32;
    let mut function = false;
    for c in &b[i..] {
        match c {
            b'[' if depth == 0 => return Some(TypeClass::Array),
            b'(' => {
                function = true;
                depth += 1;
            }
            b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if function {
        Some(TypeClass::Unknown)
    } else {
        pointer.then_some(TypeClass::Ptr)
    }
}

/// Types scored from the tool's evidence: parameters matched to DWARF by ABI
/// position (`arg_index`), the return by the reported return type, locals by
/// stack slot after one calibration shift (the most common offset difference;
/// the tool's frame convention differs from DWARF's frame base). Register
/// locals are not matched (no slot to match on); they stay in `locals_truth`.
pub fn compare_evidence(
    truth: &Signature,
    ev: &crate::evidence::Evidence,
    dm: DataModel,
) -> TypeScore {
    let class = |t: &str| class_of_type_string(t, dm);
    let var_class =
        |v: &crate::evidence::Variable| class_of_reported_type(&v.type_name, v.size, dm);
    let mut by_arg: BTreeMap<u32, TypeClass> = BTreeMap::new();
    for v in &ev.variables {
        if let Some(i) = v.arg_index {
            by_arg.entry(i).or_insert_with(|| var_class(v));
        }
    }
    let params_right = truth
        .params
        .iter()
        .enumerate()
        .filter(|(i, c)| **c != TypeClass::Unknown && by_arg.get(&(*i as u32)) == Some(c))
        .count() as u32;
    let ret = ev.return_type.as_deref().map(class);
    let return_right = truth.ret.is_some() && truth.ret == ret && ret != Some(TypeClass::Unknown);
    let slots: Vec<(i64, TypeClass)> = ev
        .variables
        .iter()
        .filter(|v| v.arg_index.is_none())
        .filter_map(|v| Some((v.stack_offset?, var_class(v))))
        .collect();
    // the shift that lines up the most slots
    let mut votes: BTreeMap<i64, u32> = BTreeMap::new();
    for (t, _) in &truth.local_slots {
        for (o, _) in &slots {
            *votes.entry(t - o).or_default() += 1;
        }
    }
    let shift = votes
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.abs().cmp(&a.0.abs())))
        .map(|(s, _)| *s);
    let locals_matched = match shift {
        None => 0,
        Some(sh) => truth
            .local_slots
            .iter()
            .filter(|(t, c)| {
                *c != TypeClass::Unknown && slots.iter().any(|(o, oc)| o + sh == *t && oc == c)
            })
            .count() as u32,
    };
    let params_output = by_arg.len() as u32;
    let slots_truth = truth
        .local_slots
        .iter()
        .filter(|(_, c)| *c != TypeClass::Unknown)
        .count() as u32;
    TypeScore {
        params_truth: truth.params.len() as u32,
        params_output,
        params_right,
        return_right,
        locals_truth: truth.locals.len() as u32,
        locals_output: ev
            .variables
            .iter()
            .filter(|v| v.arg_index.is_none())
            .count() as u32,
        locals_matched,
        slots_truth,
        return_reported: ret.is_some(),
        return_truth: truth.ret.is_some(),
        perfect: params_output == truth.params.len() as u32
            && params_right == truth.params.len() as u32
            && locals_matched == slots_truth,
    }
}

pub fn compare(truth: &Signature, out: &Signature) -> TypeScore {
    let params_right = truth
        .params
        .iter()
        .zip(&out.params)
        .filter(|(a, b)| a == b && **a != TypeClass::Unknown)
        .count() as u32;
    let return_right =
        truth.ret.is_some() && truth.ret == out.ret && truth.ret != Some(TypeClass::Unknown);
    let mut t: BTreeMap<&TypeClass, u32> = BTreeMap::new();
    for c in &truth.locals {
        *t.entry(c).or_default() += 1;
    }
    let mut o: BTreeMap<&TypeClass, u32> = BTreeMap::new();
    for c in &out.locals {
        if *c != TypeClass::Unknown {
            *o.entry(c).or_default() += 1;
        }
    }
    let locals_matched = t
        .iter()
        .map(|(k, n)| (*n).min(o.get(k).copied().unwrap_or(0)))
        .sum();
    let arity = truth.params.len() == out.params.len();
    TypeScore {
        params_truth: truth.params.len() as u32,
        params_output: out.params.len() as u32,
        params_right,
        return_right,
        locals_truth: truth.locals.len() as u32,
        locals_output: out.locals.len() as u32,
        locals_matched,
        slots_truth: 0,
        return_reported: true,
        return_truth: truth.ret.is_some(),
        perfect: arity && params_right == truth.params.len() as u32 && return_right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csyntax::{output_function, parse};

    const LP64: DataModel = DataModel {
        long: 8,
        ptr: 8,
        long_double: 16,
    };

    fn sig(code: &str, dm: DataModel) -> Signature {
        let t = parse(code).unwrap();
        from_source(output_function(&t, code, "f").unwrap(), code, dm)
    }

    #[test]
    fn names_to_classes() {
        assert_eq!(class_of_name("unsigned long", LP64), TypeClass::Int(8));
        assert_eq!(
            class_of_name("unsigned long", DataModel::for_arch("armv7")),
            TypeClass::Int(4)
        );
        assert_eq!(class_of_name("const char", LP64), TypeClass::Int(1));
        assert_eq!(class_of_name("undefined4", LP64), TypeClass::Int(4));
        assert_eq!(class_of_name("unsigned", LP64), TypeClass::Int(4));
        assert_eq!(class_of_name("struct foo", LP64), TypeClass::Struct);
        assert_eq!(class_of_name("double", LP64), TypeClass::Float(8));
        assert_eq!(class_of_name("MyTypedef", LP64), TypeClass::Unknown);
    }

    #[test]
    fn source_signature_and_locals() {
        let s = sig("static unsigned long *f(const char *s, int n, struct st v, ...)\n{\n  int i = 0;\n  double d, e[4];\n  static int k;\n  char *p;\n  return 0;\n}\n", LP64);
        assert_eq!(s.ret, Some(TypeClass::Ptr));
        assert_eq!(
            s.params,
            [TypeClass::Ptr, TypeClass::Int(4), TypeClass::Struct]
        );
        assert_eq!(
            s.locals,
            [
                TypeClass::Int(4),
                TypeClass::Float(8),
                TypeClass::Ptr,
                TypeClass::Array
            ]
        );
        assert_eq!(sig("void f(void) {}", LP64).params, Vec::<TypeClass>::new());
    }

    #[test]
    fn scoring() {
        let truth = sig("long f(char *a, int b) { int x; char *y; return 0; }", LP64);
        let good = sig(
            "undefined8 f(byte *param_1, uint param_2) { int iVar1; long lVar2; return 0; }",
            LP64,
        );
        let s = compare(&truth, &good);
        assert!(s.perfect);
        assert_eq!(
            (
                s.params_right,
                s.locals_truth,
                s.locals_output,
                s.locals_matched
            ),
            (2, 2, 2, 1)
        );
        let bad = sig("void f(long a) { return; }", LP64);
        let b = compare(&truth, &bad);
        assert!(!b.perfect && !b.return_right);
        assert_eq!(b.params_right, 0);
        // unknown never matches
        let unk = sig("Foo f(Foo a, Foo b) { return 0; }", LP64);
        let u = compare(
            &Signature {
                ret: Some(TypeClass::Unknown),
                params: vec![TypeClass::Unknown; 2],
                locals: vec![],
                local_slots: vec![],
            },
            &unk,
        );
        assert!(!u.perfect);
    }

    /// DecBench #104: an ILP32 target must not be read with LP64 sizes.
    #[test]
    fn data_models_per_arch() {
        let (x64, i686, arm, a64) = (
            DataModel::for_arch("x86_64"),
            DataModel::for_arch("i686"),
            DataModel::for_arch("armv7"),
            DataModel::for_arch("aarch64"),
        );
        assert_eq!(class_of_name("long", x64), TypeClass::Int(8));
        assert_eq!(class_of_name("unsigned long", i686), TypeClass::Int(4));
        assert_eq!(class_of_name("long", arm), TypeClass::Int(4));
        assert_eq!(class_of_name("size_t", arm), TypeClass::Int(4));
        assert_eq!(class_of_name("size_t", a64), TypeClass::Int(8));
        assert_eq!(class_of_name("long long", arm), TypeClass::Int(8));
        assert_eq!(class_of_name("long double", x64), TypeClass::Float(16));
        assert_eq!(class_of_name("long double", i686), TypeClass::Float(12));
        assert_eq!(class_of_name("long double", arm), TypeClass::Float(8));
        assert_eq!(class_of_name("long double", a64), TypeClass::Float(16));
    }

    /// Types from evidence: parameters by ABI position, locals by stack slot
    /// after one shift, nothing read from the C text.
    #[test]
    fn types_from_evidence() {
        use crate::evidence::{Evidence, Variable};
        let truth = Signature {
            ret: Some(TypeClass::Int(4)),
            params: vec![TypeClass::Ptr, TypeClass::Int(8)],
            locals: vec![TypeClass::Int(4), TypeClass::Array, TypeClass::Int(8)],
            // frame-base offsets (CFA-relative); the third local is in a register
            local_slots: vec![(-36, TypeClass::Int(4)), (-32, TypeClass::Array)],
        };
        let var = |name: &str, ty: &str, arg: Option<u32>, slot: Option<i64>| Variable {
            name: name.into(),
            type_name: ty.into(),
            arg_index: arg,
            stack_offset: slot,
            ..Default::default()
        };
        // the tool's frame is 16 bytes off the CFA; it lists params out of order
        let ev = Evidence {
            variables: vec![
                var("b", "unsigned long", Some(1), None),
                var("a", "char *", Some(0), None),
                var("x", "int", None, Some(-20)),
                var("buf", "char[8]", None, Some(-16)),
                var("tmp", "long", None, None),
            ],
            ..Default::default()
        };
        let s = compare_evidence(&truth, &ev, DataModel::for_arch("x86_64"));
        assert_eq!((s.params_right, s.params_output), (2, 2));
        assert_eq!((s.locals_matched, s.slots_truth, s.locals_truth), (2, 2, 3));
        assert!(s.perfect && !s.return_reported);
        // on ILP32 `unsigned long` is 4 bytes: the second parameter is wrong
        let s32 = compare_evidence(&truth, &ev, DataModel::for_arch("i686"));
        assert!(!s32.perfect && s32.params_right == 1);
        // a missing parameter breaks arity; a wrong slot type breaks the locals
        let mut short = ev.clone();
        short.variables.remove(0);
        assert!(!compare_evidence(&truth, &short, DataModel::for_arch("x86_64")).perfect);
        let mut wrong = ev.clone();
        wrong.variables[2].type_name = "short".into();
        let w = compare_evidence(&truth, &wrong, DataModel::for_arch("x86_64"));
        assert!(!w.perfect && w.locals_matched == 1);
        // a reported return type is scored on its own
        let mut r = ev.clone();
        r.return_type = Some("int".into());
        let rr = compare_evidence(&truth, &r, DataModel::for_arch("x86_64"));
        assert!(rr.return_reported && rr.return_right);
    }

    #[test]
    fn type_strings_from_evidence() {
        let dm = DataModel::for_arch("x86_64");
        assert_eq!(class_of_type_string("char *", dm), TypeClass::Ptr);
        assert_eq!(class_of_type_string("long long * *", dm), TypeClass::Ptr);
        assert_eq!(class_of_type_string("void (*)(int)", dm), TypeClass::Ptr);
        assert_eq!(class_of_type_string("char[8]", dm), TypeClass::Array);
        assert_eq!(
            class_of_type_string("const unsigned int", dm),
            TypeClass::Int(4)
        );
        assert_eq!(class_of_type_string("struct pt", dm), TypeClass::Struct);
        assert_eq!(class_of_type_string("undefined8", dm), TypeClass::Int(8));
    }

    /// DecBench #2/#65/#98: one rule for every tool. The same recovery in
    /// another tool's spelling gets the same class, so no tool loses `types`
    /// to its spelling.
    #[test]
    fn every_dialect_of_a_width_gets_one_class() {
        let dm = DataModel::for_arch("x86_64");
        let same = |names: &[&str], class: TypeClass| {
            for n in names {
                assert_eq!(class_of_name(n, dm), class, "{n}");
            }
        };
        // C, <stdint.h>, Ghidra, Ghidra's C++ decompiler, rev.ng, kernel/Rust
        same(
            &[
                "char",
                "int8_t",
                "undefined1",
                "int1",
                "uint1",
                "xunknown1",
                "generic8_t",
                "number8_t",
                "u8",
                "__int8",
            ],
            TypeClass::Int(1),
        );
        same(
            &[
                "short",
                "int16_t",
                "int2",
                "uint2",
                "xunknown2",
                "generic16_t",
            ],
            TypeClass::Int(2),
        );
        same(
            &[
                "int",
                "uint32_t",
                "undefined4",
                "int4",
                "uint4",
                "xunknown4",
                "generic32_t",
                "number32_t",
                "int32",
                "wchar4",
            ],
            TypeClass::Int(4),
        );
        same(
            &[
                "long",
                "uint64_t",
                "undefined8",
                "xunknown8",
                "generic64_t",
                "int64",
                "__int64",
            ],
            TypeClass::Int(8),
        );
        same(
            &[
                "__int128",
                "__uint128_t",
                "uint128_t",
                "undefined16",
                "unkbyte16",
            ],
            TypeClass::Int(16),
        );
        same(
            &["float", "float4", "float32_t", "_Float32"],
            TypeClass::Float(4),
        );
        same(
            &["double", "float8", "float64_t", "_Float64"],
            TypeClass::Float(8),
        );
        same(
            &["long double", "float10", "float80_t", "float80"],
            TypeClass::Float(16),
        );
        same(&["float128_t", "__float128"], TypeClass::Float(16));
        // widths no C scalar has stay unknown, as `undefined6` always was
        same(
            &[
                "undefined6",
                "unkbyte6",
                "generic512_t",
                "uint256_t",
                "unkbyte10",
            ],
            TypeClass::Unknown,
        );
        // a bare tag/typedef name or a qualified name is not a class
        same(&["stat", "time_t", "ns::T"], TypeClass::Unknown);
    }

    /// Owner decision 2026-12-03, option A: every width-only placeholder is
    /// credited by one criterion, whichever tool prints it.
    #[test]
    fn width_only_placeholders_are_credited_by_one_criterion() {
        let dm = DataModel::for_arch("x86_64");
        for (n, want) in [
            // r2sleigh: a unit letter, the number in bits
            ("r2sleigh_word_u64", TypeClass::Int(8)),
            ("r2sleigh_word_u32", TypeClass::Int(4)),
            ("r2sleigh_word_u16", TypeClass::Int(2)),
            ("r2sleigh_word_u8", TypeClass::Int(1)),
            ("r2sleigh_unread_u64", TypeClass::Int(8)),
            ("r2sleigh_unproven_u64", TypeClass::Int(8)),
            ("r2sleigh_unread_f64", TypeClass::Float(8)),
            // Ghidra: bytes; rev.ng: bits after `_t`
            ("undefined8", TypeClass::Int(8)),
            ("xunknown4", TypeClass::Int(4)),
            ("unkbyte16", TypeClass::Int(16)),
            ("generic16_t", TypeClass::Int(2)),
            // a libc typedef that is only a width is credited too
            ("off64_t", TypeClass::Int(8)),
            ("__off64_t", TypeClass::Int(8)),
            // width-only, but no C scalar has the width
            ("undefined6", TypeClass::Unknown),
            ("generic512_t", TypeClass::Unknown),
        ] {
            assert_eq!(class_of_name(n, dm), want, "{n}");
        }
        for n in [
            // no letters before the number
            "st_2440_2",
            "struct_8",
            "struct_123",
            // a single letter that is no unit
            "__m128",
            "q8",
            // a kind word
            "fission_agg16",
            "pointer_or_number64_t",
            "vec_u32",
            // no width at all
            "undefined",
        ] {
            assert_eq!(class_of_name(n, dm), TypeClass::Unknown, "{n}");
        }
    }

    /// `int8` is 8 bytes to Ghidra and 1 byte as `int8_t`: only the size the
    /// tool reported decides it; without one it is unknown, never a guess.
    #[test]
    fn an_ambiguous_width_is_decided_by_the_reported_size() {
        let dm = DataModel::for_arch("x86_64");
        let sized = |n: &str, s: Option<u32>| class_of_reported_type(n, s, dm);
        assert_eq!(sized("int8", Some(8)), TypeClass::Int(8));
        assert_eq!(sized("int8", Some(1)), TypeClass::Int(1));
        assert_eq!(sized("uint16", Some(16)), TypeClass::Int(16));
        assert_eq!(sized("uint16", Some(2)), TypeClass::Int(2));
        assert_eq!(sized("float16", Some(16)), TypeClass::Float(16));
        assert_eq!(sized("float16", Some(2)), TypeClass::Float(2));
        for n in ["int8", "uint8", "int16", "float16"] {
            assert_eq!(sized(n, None), TypeClass::Unknown, "{n} without a size");
            assert_eq!(sized(n, Some(4)), TypeClass::Unknown, "{n} of 4 bytes");
        }
        // the size never overrides a name that reads one way, nor a declarator
        assert_eq!(sized("int", Some(8)), TypeClass::Int(4));
        assert_eq!(sized("int4", Some(8)), TypeClass::Int(4));
        assert_eq!(sized("int8 *", Some(8)), TypeClass::Ptr);
        assert_eq!(sized("int8 [2]", Some(16)), TypeClass::Array);
    }

    /// DecBench #60/#112: C++ and qualified declarators. A reference is a
    /// pointer (as DWARF reads `DW_TAG_reference_type`); a qualifier after
    /// `*` does not hide it; the outermost constructor decides.
    #[test]
    fn declarators_in_every_spelling() {
        let dm = DataModel::for_arch("x86_64");
        let c = |t: &str| class_of_type_string(t, dm);
        for t in [
            "int &",
            "const std::string &",
            "T&&",
            "char *restrict",
            "const char *__restrict",
            "char * __restrict__",
            "int *volatile",
            "int *const volatile",
            "void (*)(int)",
            "void ( * )(int)",
            "void (__cdecl *)(int, char *)",
            "char (*)[16]",
            "int (&)[4]",
            "char *(*)(void)",
            "std::map<char *, int> *",
            // postfix spellings: the element, then the constructors in order
            "undefined1[16] *",
            "xunknown1 [16] *",
            "code() *",
            "code() * *",
        ] {
            assert_eq!(c(t), TypeClass::Ptr, "{t}");
        }
        for t in [
            "char[8]",
            "char *[4]",
            "char * [2]",
            "int (*[4])(int)",
            "xunknown1 [16]",
            "int (32 bits)[2]",
        ] {
            assert_eq!(c(t), TypeClass::Array, "{t}");
        }
        // template arguments are not the declarator
        assert_eq!(c("std::map<char *, int>"), TypeClass::Unknown);
        assert_eq!(c("std::vector<int[4]>"), TypeClass::Unknown);
        // a malformed declarator is no type, never its base name
        for t in [
            "int (*",
            "int (",
            "int (*)(int",
            "char [4",
            "char *)",
            "int (32 bits)]",
        ] {
            assert_eq!(c(t), TypeClass::Unknown, "{t}");
        }
        // a function type is no value's type
        assert_eq!(c("code()"), TypeClass::Unknown);
        assert_eq!(c("int (int *)"), TypeClass::Unknown);
        // C++ spellings of standard names
        assert_eq!(c("std::size_t"), TypeClass::Int(8));
        assert_eq!(c("const std::uint8_t"), TypeClass::Int(1));
        assert_eq!(c("::int32_t"), TypeClass::Int(4));
        assert_eq!(c("char16_t"), TypeClass::Int(2));
        assert_eq!(c("class Foo"), TypeClass::Struct);
    }

    /// Scoring reads the evidence size: Ghidra's C++ names score like
    /// Ghidra's Java names for the same recovery.
    #[test]
    fn evidence_scores_each_dialect_alike() {
        use crate::evidence::{Evidence, Variable};
        let truth = Signature {
            ret: Some(TypeClass::Int(8)),
            params: vec![TypeClass::Int(8), TypeClass::Int(4), TypeClass::Ptr],
            locals: vec![TypeClass::Int(8)],
            local_slots: vec![(-24, TypeClass::Int(8))],
        };
        let ev = |names: [&str; 4], size: bool| Evidence {
            variables: names
                .iter()
                .enumerate()
                .map(|(i, t)| Variable {
                    type_name: t.to_string(),
                    arg_index: (i < 3).then_some(i as u32),
                    stack_offset: (i == 3).then_some(-24),
                    size: size.then_some([8, 4, 8, 8][i]),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let dm = DataModel::for_arch("x86_64");
        for (names, size) in [
            (["long", "int", "char *", "long"], false),
            (["undefined8", "undefined4", "char *", "undefined8"], true),
            (["int8", "int4", "xunknown1 *", "xunknown8"], true),
            (
                ["generic64_t", "generic32_t", "generic8_t *", "int64_t"],
                false,
            ),
        ] {
            let s = compare_evidence(&truth, &ev(names, size), dm);
            assert!(s.perfect, "{names:?}: {s:?}");
        }
        // `int8` without a size is not read as either width
        let s = compare_evidence(&truth, &ev(["int8", "int4", "char *", "int8"], false), dm);
        assert!(!s.perfect && s.params_right == 2 && s.locals_matched == 0);
    }

    /// #27: applicability is decided by DWARF alone.
    #[test]
    fn type_metric_applies_only_when_dwarf_has_something_to_check() {
        let nothing = Signature {
            ret: Some(TypeClass::Void),
            ..Default::default()
        };
        assert!(!nothing.type_checkable());
        // empty evidence against nothing to check would read as perfect
        let empty = crate::evidence::Evidence::default();
        assert!(compare_evidence(&nothing, &empty, DataModel::for_arch("x86_64")).perfect);
        let param = Signature {
            params: vec![TypeClass::Ptr],
            ..Default::default()
        };
        assert!(param.type_checkable());
        assert!(!compare_evidence(&param, &empty, DataModel::for_arch("x86_64")).perfect);
        let slot = Signature {
            local_slots: vec![(-8, TypeClass::Int(4))],
            ..Default::default()
        };
        assert!(slot.type_checkable());
        let unknown_slot = Signature {
            local_slots: vec![(-8, TypeClass::Unknown)],
            ..Default::default()
        };
        assert!(!unknown_slot.type_checkable());
    }
}
