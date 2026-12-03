# C++ fixtures

`hotcold-x86_64.elf`: x86-64 ELF with DWARF, built from `hotcold.cpp` (same directory) to carry one real gcc
`-O2` hot/cold split function (`f`, with `f.cold`): its DIE has `DW_AT_ranges`, and its first listed range is
the hot part, which is **not** the lowest address. It is never run (freestanding, `-nostdlib`, entry `main`).

Compiler: `g++ (Alpine 13.2.1_git20240309) 13.2.1 20240309`, in `alpine:3.20` (linux/amd64, Docker), no
other package than `g++`:

```
docker run --rm --platform linux/amd64 -v "$PWD":/w -w /w alpine:3.20 sh -c \
  'apk add --no-cache g++ && g++ -O2 -g -std=c++17 -ffreestanding -nostdlib -static -fno-exceptions \
   -fno-rtti -fno-asynchronous-unwind-tables -fno-stack-protector -Wl,-e,main -o hotcold-x86_64.elf hotcold.cpp'
```

Used by `tests/cpp_hotcold.rs`. Source and binary are the project's own test input (MIT/Apache-2.0 with this
repository); no third-party code.
