# Compiler clones and a hot/cold split

`clones-x86_64.elf` (C) and `clones-cpp-x86_64.elf` (C++): x86-64 ELF with DWARF 5, built from `clones.c`
(same directory; the C++ binary from a copy named `clones.cpp`). Never run: freestanding, `-nostdlib`, entry
`main`.

| function | what GCC emits | symbols |
|---|---|---|
| `scale` | only a constant-propagated clone, branch-free, for a source function with a branch | `scale.constprop.0` |
| `both` | the function and a constant-propagated clone (`-fipa-cp-clone`) | `both`, `both.constprop.0` |
| `split` | one function in a hot and a cold part: its DIE has `DW_AT_ranges` and no `DW_AT_low_pc` | `split`, `split.cold` |

Each clone is a concrete DIE whose `DW_AT_abstract_origin` is the source function, so it has the source
function's name (C++: its linkage name, `_ZL5scaleii`); the symbol table names it `<name>.constprop.0`.

Compiler: `gcc (GCC) 16.2.0` / `g++ (GCC) 16.2.0`, the `gcc:16.2.0-trixie` image (linux/amd64, Docker), no
other package:

```
F='-g -O2 -fipa-cp-clone -ffreestanding -nostdlib -static -fno-asynchronous-unwind-tables -fno-stack-protector -Wl,-e,main'
cp clones.c clones.cpp
docker run --rm --platform linux/amd64 -v "$PWD":/w -w /w gcc:16.2.0-trixie sh -c \
  "gcc $F -o clones-x86_64.elf clones.c && g++ -std=c++17 -fno-exceptions -fno-rtti $F -o clones-cpp-x86_64.elf clones.cpp"
rm clones.cpp; chmod 644 *.elf
```

`-fipa-cp-clone` (on by default at `-O3`) makes GCC keep `both` beside its clone; `scale` is a clone only at
plain `-O2` too. The build directory is `/w`, the `DW_AT_comp_dir` the tests use as the work directory.

Used by `prepare.rs`, `truth.rs` and `dwarf.rs` tests and `tests/cpp_clones.rs`. Source and binaries are the
project's own test input (MIT/Apache-2.0 with this repository); no third-party code.
