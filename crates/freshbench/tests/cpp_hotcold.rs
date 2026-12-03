//! The entry address of a function split into a hot and a cold part
//! (`tests/fixtures/cpp/README.md`: a real gcc -O2 binary).
//!
//! `cpp_select` reads the DWARF a second time (for qualified names and
//! declaration sites), so the entry it records must be the one
//! `dwarf::subprograms` reads for the same DIE: `low_pc`, else `entry_pc`,
//! else the first range *listed*. Reading the sorted ranges instead gives the
//! cold part's address, a function the binary does not enter there.

use freshbench::lang::cpp_select::read_dies;

#[test]
fn a_split_function_has_the_entry_dwarf_rs_reads() {
    let bin = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/cpp/hotcold-x86_64.elf"
    ))
    .unwrap();
    let dies = read_dies(&bin).unwrap();
    let subs = freshbench::dwarf::subprograms(&bin).unwrap();
    let mut split = 0;
    for d in dies.dies.iter().filter(|d| d.code.is_some()) {
        let code = d.code.as_ref().unwrap();
        let s = subs
            .iter()
            .find(|s| s.die_offset == d.offset)
            .unwrap_or_else(|| panic!("{:?} is not in dwarf::subprograms", d.name));
        assert_eq!(s.entry, code.entry, "{:?}", d.name);
        if code.ranges.len() > 1 && code.entry != code.ranges[0].0 {
            split += 1;
        }
    }
    // the fixture is what it says: a function whose entry is not its lowest address
    assert!(split >= 1, "no hot/cold split function in the fixture");
}
