//! Compiler clones in C++ selection (`tests/fixtures/clones/README.md`: a real
//! g++ -O2 binary).
//!
//! A clone (`_ZL5scaleii.constprop.0`) is a concrete DIE whose origin is the
//! source function, so it has the function's name, linkage name and
//! declaration site and was one more instance of the site. When the function
//! itself was not emitted the clone became the row, and when it was, the
//! instance with the lower address won the tie. Neither is the function as
//! written: a clone is refused (`x_compiler_clone`) before selection.

use std::collections::BTreeMap;

use freshbench::lang::cpp_select::{choose, instances, read_dies};

#[test]
fn a_compiler_clone_is_never_an_instance_of_its_function() {
    let bin = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/clones/clones-cpp-x86_64.elf"
    ))
    .unwrap();
    let dies = read_dies(&bin).unwrap();
    let mut stats = BTreeMap::new();
    let all = instances("clones", &dies, "/w", "gcc", "O2", &mut stats);
    // _ZL4bothii.constprop.0 and _ZL5scaleii.constprop.0
    assert_eq!(stats.get("x_compiler_clone"), Some(&2), "{stats:?}");
    let entries: Vec<(String, u64)> = all.iter().map(|i| (i.name.clone(), i.entry)).collect();
    assert!(
        !entries.iter().any(|(n, _)| n == "scale"),
        "scale exists only as a clone: {entries:?}"
    );
    let (chosen, _, ambiguous) = choose(all);
    assert!(ambiguous.is_empty());
    let both: Vec<u64> = chosen
        .iter()
        .filter(|i| i.name == "both")
        .map(|i| i.entry)
        .collect();
    // the function itself, not _ZL4bothii.constprop.0 at 0x4010f0
    assert_eq!(both, [0x4010a0]);
}
