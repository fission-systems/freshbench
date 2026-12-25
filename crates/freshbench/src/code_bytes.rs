//! Project code bytes of a binary (`docs/rfc-stratification.md` 6.1): the
//! address-range lengths of every `DW_TAG_subprogram` with code whose
//! declaration file is one of the project's. It is read to set the size-band
//! boundaries of a corpus rule. It reads DWARF only, selects nothing, and is in
//! no scorer id.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use gimli::{AttributeValue, EndianSlice, RunTimeEndian};
use object::{Object, ObjectSection};
use serde::{Deserialize, Serialize};

/// A binary whose unresolved bytes are more than this share of its function
/// bytes is unbanded (6.1).
const MAX_UNRESOLVED_PERCENT: u64 = 10;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct CodeBytes {
    pub project_code_bytes: u64,
    /// declared outside the project: runtime, standard library, dependencies
    pub outside_code_bytes: u64,
    /// no declaration file could be resolved
    pub unresolved_code_bytes: u64,
    pub project_functions: u64,
    /// the whole `.text`, information only
    pub text_bytes: u64,
    /// false: the binary takes no size band
    pub banded: bool,
}

/// One binary of a build.
#[derive(Debug, Serialize)]
pub struct Measured {
    pub file: String,
    #[serde(flatten)]
    pub code: CodeBytes,
}

/// What a subprogram entry says about where it is declared: its own file, or
/// the entry it is an instance or definition of.
struct Declaration {
    file: Option<String>,
    origin: Option<u64>,
}

/// Every subprogram entry, with code or without, by its `.debug_info` offset.
fn declarations(
    dwarf: &gimli::Dwarf<EndianSlice<'_, RunTimeEndian>>,
) -> Result<HashMap<u64, Declaration>> {
    let mut out = HashMap::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next()? {
        let unit = dwarf.unit(header)?;
        let u = unit.unit_ref(dwarf);
        let cu = unit.header.offset().0 as u64;
        let text =
            |v| -> Option<String> { Some(u.attr_string(v?).ok()?.to_string_lossy().into_owned()) };
        let mut cursor = unit.entries();
        let mut comp_dir = None;
        while let Some(die) = cursor.next_dfs()? {
            let comp_dir: &String = comp_dir.get_or_insert_with(|| {
                text(die.attr_value(gimli::DW_AT_comp_dir)).unwrap_or_default()
            });
            if die.tag() != gimli::DW_TAG_subprogram {
                continue;
            }
            let file = match (die.attr_value(gimli::DW_AT_decl_file), &unit.line_program) {
                (Some(AttributeValue::FileIndex(i)), Some(lines)) => {
                    let header = lines.header();
                    header.file(i).and_then(|f| {
                        let name = text(Some(f.path_name()))?;
                        let folder = text(f.directory(header)).unwrap_or_default();
                        let path = Path::new(comp_dir).join(folder).join(name);
                        crate::prepare::normalize(&path).to_str().map(str::to_owned)
                    })
                }
                _ => None,
            };
            let origin = match die
                .attr_value(gimli::DW_AT_abstract_origin)
                .or_else(|| die.attr_value(gimli::DW_AT_specification))
            {
                Some(AttributeValue::UnitRef(o)) => Some(cu + o.0 as u64),
                Some(AttributeValue::DebugInfoRef(o)) => Some(o.0 as u64),
                _ => None,
            };
            out.insert(cu + die.offset().0 as u64, Declaration { file, origin });
        }
    }
    Ok(out)
}

fn declared_in(all: &HashMap<u64, Declaration>, mut die: u64) -> Option<&str> {
    // bounded: a malformed origin chain may loop
    for _ in 0..8 {
        let d = all.get(&die)?;
        if let Some(file) = &d.file {
            return Some(file);
        }
        die = d.origin?;
    }
    None
}

/// The code of `data`, split by whether `is_project` accepts the declaration
/// file (normalised, as DWARF names it) of the function.
pub fn measure(data: &[u8], is_project: impl Fn(&str) -> bool) -> Result<CodeBytes> {
    let obj = object::File::parse(data)?;
    let (declared, subprograms) = crate::dwarf::with_dwarf(&obj, |dwarf| {
        Ok((declarations(dwarf)?, crate::dwarf::subprograms_from(dwarf)?))
    })?;
    let mut out = CodeBytes {
        text_bytes: obj.section_by_name(".text").map_or(0, |s| s.size()),
        ..CodeBytes::default()
    };
    for sub in subprograms {
        let bytes: u64 = sub.ranges.iter().map(|(a, b)| b - a).sum();
        match declared_in(&declared, sub.die_offset) {
            Some(file) if is_project(file) => {
                out.project_code_bytes += bytes;
                out.project_functions += 1;
            }
            Some(_) => out.outside_code_bytes += bytes,
            None => out.unresolved_code_bytes += bytes,
        }
    }
    let all = out.project_code_bytes + out.outside_code_bytes + out.unresolved_code_bytes;
    // never a band from a partial count, nor from a file match that found nothing
    out.banded = out.project_functions > 0
        && out.unresolved_code_bytes * 100 <= all * MAX_UNRESOLVED_PERCENT;
    Ok(out)
}

#[derive(Deserialize)]
struct Record {
    binaries: Vec<Binary>,
}

#[derive(Deserialize)]
struct Binary {
    file: String,
    compilation_inputs: Option<Vec<Package>>,
}

#[derive(Deserialize)]
struct Package {
    import_path: String,
    project_owned: bool,
    files: Vec<Input>,
}

#[derive(Deserialize)]
struct Input {
    path: String,
}

/// Every binary of one raw Go build (`build.json` and the directory holding its
/// binaries). The project's files are the compiler inputs of the packages the
/// build record marks `project_owned`, the ones `prepare-go` makes rows from.
/// With `module` (for a record made before compiler inputs were recorded, such
/// as `pilot-go`'s) they are the files of that module outside its `vendor/`.
pub fn go_build(record: &Path, bin_dir: &Path, module: Option<&str>) -> Result<Vec<Measured>> {
    let bytes = std::fs::read(record).with_context(|| format!("read {}", record.display()))?;
    let meta: Record = serde_json::from_slice(&bytes)
        .with_context(|| format!("{} is not a Go build record", record.display()))?;
    let mut out = Vec::new();
    for bin in meta.binaries {
        let name = Path::new(&bin.file);
        ensure!(
            name.file_name() == Some(name.as_os_str()),
            "unsafe binary name {:?}",
            bin.file
        );
        // trimpath names a file `<import path>/<file name>`
        let project: std::collections::BTreeSet<String> = match (module, &bin.compilation_inputs) {
            (Some(_), _) => Default::default(),
            (None, Some(inputs)) => inputs
                .iter()
                .filter(|p| p.project_owned)
                .flat_map(|p| {
                    p.files.iter().filter_map(|f| {
                        let base = Path::new(&f.path).file_name()?.to_str()?;
                        Some(format!("{}/{base}", p.import_path))
                    })
                })
                .collect(),
            (None, None) => bail!(
                "{}: no compiler inputs for {:?}; name the module with --module",
                record.display(),
                bin.file
            ),
        };
        let path = bin_dir.join(name);
        let data = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let code = measure(&data, |f| match module {
            Some(m) => in_module(f, m),
            None => project.contains(f),
        })
        .with_context(|| format!("code bytes of {}", path.display()))?;
        out.push(Measured {
            file: bin.file,
            code,
        });
    }
    Ok(out)
}

/// Every binary below `bin_dir`, in path order. The project's files are the ones
/// declared below `root`, the directory the sources were built in (M1's C
/// builds: `/tmp/fbwork`), so system and toolchain headers are outside. A file
/// that is not a binary is an error, never a silent skip.
pub fn tree_build(bin_dir: &Path, root: &str) -> Result<Vec<Measured>> {
    let mut files = Vec::new();
    let mut folders = vec![bin_dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in
            std::fs::read_dir(&folder).with_context(|| format!("read {}", folder.display()))?
        {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let data = std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let code = measure(&data, |f| Path::new(f).starts_with(root))
            .with_context(|| format!("code bytes of {}", path.display()))?;
        let file = path.strip_prefix(bin_dir)?.to_string_lossy().into_owned();
        out.push(Measured { file, code });
    }
    Ok(out)
}

/// Whether a trimpath file name belongs to `module` itself: under its path and
/// not in its `vendor/`.
fn in_module(path: &str, module: &str) -> bool {
    path.strip_prefix(module)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| !rest.starts_with("vendor/"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gimli::write::{
        Address, AttributeValue as V, DebugInfoRef, Dwarf, EndianVec, FileId, LineProgram,
        LineString, Sections, Unit, UnitEntryId, UnitId,
    };
    use gimli::{Encoding, Format, LineEncoding, RunTimeEndian};
    use object::write::{Object, StandardSection};

    /// A unit whose line table names `proj/a.go` and `lib/b.go`.
    fn unit(dwarf: &mut Dwarf) -> (UnitId, FileId, FileId) {
        let encoding = Encoding {
            format: Format::Dwarf32,
            version: 4,
            address_size: 8,
        };
        let s = |v: &str| LineString::String(v.as_bytes().to_vec());
        let mut lines = LineProgram::new(
            encoding,
            LineEncoding::default(),
            s("."),
            None,
            s("unit.go"),
            None,
        );
        let proj = lines.add_directory(s("proj"));
        let lib = lines.add_directory(s("lib"));
        let a = lines.add_file(s("a.go"), proj, None);
        let b = lines.add_file(s("b.go"), lib, None);
        let id = dwarf.units.add(Unit::new(encoding, lines));
        let u = dwarf.units.get_mut(id);
        let root = u.root();
        u.get_mut(root)
            .set(gimli::DW_AT_comp_dir, V::String(b".".to_vec()));
        u.get_mut(root)
            .set(gimli::DW_AT_stmt_list, V::LineProgramRef);
        (id, a, b)
    }

    fn function(
        dwarf: &mut Dwarf,
        unit: UnitId,
        code: Option<(u64, u64)>,
        file: Option<FileId>,
    ) -> UnitEntryId {
        let u = dwarf.units.get_mut(unit);
        let id = u.add(u.root(), gimli::DW_TAG_subprogram);
        let die = u.get_mut(id);
        if let Some((low, size)) = code {
            die.set(gimli::DW_AT_low_pc, V::Address(Address::Constant(low)));
            die.set(gimli::DW_AT_high_pc, V::Udata(size));
        }
        if let Some(f) = file {
            die.set(gimli::DW_AT_decl_file, V::FileIndex(Some(f)));
        }
        id
    }

    fn elf(mut dwarf: Dwarf) -> Vec<u8> {
        let mut object = Object::new(
            object::BinaryFormat::Elf,
            object::Architecture::X86_64,
            object::Endianness::Little,
        );
        let text = object.section_id(StandardSection::Text);
        object.append_section_data(text, &[0x90; 0x400], 16);
        let mut sections = Sections::new(EndianVec::new(RunTimeEndian::Little));
        dwarf.write(&mut sections).unwrap();
        sections
            .for_each(|id, data| -> Result<(), ()> {
                if !data.slice().is_empty() {
                    let s = object.add_section(
                        Vec::new(),
                        id.name().into(),
                        object::SectionKind::Debug,
                    );
                    object.append_section_data(s, data.slice(), 1);
                }
                Ok(())
            })
            .unwrap();
        let mut image = object.write().unwrap();
        // The writer only produces ET_REL; mark it ET_EXEC. Addresses are constants.
        image[16..18].copy_from_slice(&2u16.to_le_bytes());
        image
    }

    /// 100 bytes of `proj/a.go`, 200 of `lib/b.go`, 30 of a concrete instance
    /// whose declaration is an abstract entry of another unit (as Go writes an
    /// inlinable function), and `unresolved` bytes with no declaration.
    fn program(unresolved: u64) -> Vec<u8> {
        let mut d = Dwarf::new();
        let (one, a, b) = unit(&mut d);
        let (two, a2, _) = unit(&mut d);
        function(&mut d, one, Some((0x10, 100)), Some(a));
        function(&mut d, one, Some((0x100, 200)), Some(b));
        let declaration = function(&mut d, two, None, Some(a2));
        let instance = function(&mut d, one, Some((0x200, 30)), None);
        d.units.get_mut(one).get_mut(instance).set(
            gimli::DW_AT_abstract_origin,
            V::DebugInfoRef(DebugInfoRef::Entry(two, declaration)),
        );
        function(&mut d, one, Some((0x300, unresolved)), None);
        elf(d)
    }

    fn in_proj(path: &str) -> bool {
        path == "proj/a.go"
    }

    #[test]
    fn code_is_split_by_the_declaration_file_followed_through_its_origin() {
        let got = measure(&program(5), in_proj).unwrap();
        assert_eq!(
            got,
            CodeBytes {
                project_code_bytes: 130,
                outside_code_bytes: 200,
                unresolved_code_bytes: 5,
                project_functions: 2,
                text_bytes: 0x400,
                banded: true,
            }
        );
    }

    #[test]
    fn too_much_unresolved_code_leaves_a_binary_unbanded() {
        // 37 of 367 bytes is just over 10 %; 36 of 366 is just under
        assert!(!measure(&program(37), in_proj).unwrap().banded);
        assert!(measure(&program(36), in_proj).unwrap().banded);
    }

    #[test]
    fn a_binary_with_no_project_function_is_unbanded() {
        assert!(!measure(&program(5), |_| false).unwrap().banded);
    }

    #[test]
    fn a_go_build_counts_only_its_project_owned_packages() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("bin")).unwrap();
        std::fs::write(dir.path().join("bin/app"), program(5)).unwrap();
        let record = dir.path().join("build.json");
        let write = |name: &str| {
            let v = serde_json::json!({"binaries": [{"file": name, "compilation_inputs": [
                {"import_path": "proj", "project_owned": true, "files": [{"path": "cmd/a.go"}]},
                {"import_path": "lib", "project_owned": false, "files": [{"path": "b.go"}]},
            ]}]});
            std::fs::write(&record, v.to_string()).unwrap();
        };
        write("app");
        let got = go_build(&record, &dir.path().join("bin"), None).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].file, "app");
        assert_eq!(
            (
                got[0].code.project_code_bytes,
                got[0].code.outside_code_bytes
            ),
            (130, 200)
        );
        write("../bin/app");
        assert!(go_build(&record, &dir.path().join("bin"), None).is_err());
    }

    #[test]
    fn a_record_without_compiler_inputs_needs_the_module_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app"), program(5)).unwrap();
        let record = dir.path().join("build.json");
        std::fs::write(&record, r#"{"binaries": [{"file": "app"}]}"#).unwrap();
        let e = go_build(&record, dir.path(), None).unwrap_err().to_string();
        assert!(e.contains("--module"), "{e}");
        let got = go_build(&record, dir.path(), Some("proj")).unwrap();
        assert_eq!(
            (
                got[0].code.project_code_bytes,
                got[0].code.outside_code_bytes
            ),
            (130, 200)
        );
    }

    #[test]
    fn a_tree_of_binaries_counts_what_is_declared_under_the_root() {
        let dir = tempfile::tempdir().unwrap();
        for project in ["b", "a"] {
            std::fs::create_dir(dir.path().join(project)).unwrap();
            std::fs::write(dir.path().join(project).join("app"), program(5)).unwrap();
        }
        let got = tree_build(dir.path(), "proj").unwrap();
        let files: Vec<&str> = got.iter().map(|m| m.file.as_str()).collect();
        assert_eq!(files, ["a/app", "b/app"]);
        assert_eq!(
            (
                got[0].code.project_code_bytes,
                got[0].code.outside_code_bytes
            ),
            (130, 200)
        );
        // a directory prefix, not a string prefix
        assert_eq!(
            tree_build(dir.path(), "pro").unwrap()[0]
                .code
                .project_functions,
            0
        );
    }

    #[test]
    fn a_tree_with_a_file_that_is_no_binary_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "text").unwrap();
        let e = format!("{:#}", tree_build(dir.path(), "proj").unwrap_err());
        assert!(e.contains("notes.txt"), "{e}");
    }

    #[test]
    fn a_module_owns_its_files_but_not_what_it_vendors_or_a_longer_name() {
        assert!(in_module("example.com/m/pkg/a.go", "example.com/m"));
        assert!(!in_module("example.com/m/vendor/x/a.go", "example.com/m"));
        assert!(!in_module("example.com/mm/a.go", "example.com/m"));
        assert!(!in_module("runtime/proc.go", "example.com/m"));
    }
}
