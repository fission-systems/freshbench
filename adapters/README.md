# Tool adapters

`freshbench decompile --tool <name> --adapter adapters/<name>/run` calls one of
these once per binary (and once per function after a failed call):

    run --binary <stripped ELF> --addresses <file> --elf-base 0x... --out <jsonl>

* `--addresses`: one `0x...` per line, ELF virtual addresses. On ARM, a Thumb
  function is given as `address | 1` (the ELF-for-ARM convention).
* `--elf-base`: the lowest PT_LOAD address, page-aligned, so an adapter whose
  tool rebases the image can translate addresses.
* `--out`: one JSON line per requested address, with the address written
  exactly as requested:

  ```json
  {"address": "0x...", "code": "<C text>" | null, "error": null | "...",
   "line_mappings": [{"line_number": 3, "addresses": [4198400, "0x401004"]}],
   "variables": [{"name": "p", "type": "char *", "kind": "arg|stack|register",
                  "arg_index": 0 | null, "stack_offset": -16 | null, "size": 8,
                  "addresses": [4198400]}],
   "return_type": "int" | null, "timed_out": true}
  ```

On an ARM binary, an answer at a requested Thumb address with bit 0 cleared answers that
request (bit 0 is the Thumb state, not part of the address).
The harness rejects duplicate or unrequested addresses and retries the call
by bisection; neither can overwrite another function's answer. Captured
result files and stderr have a uniform 256 MiB per-file limit. Script adapter
stdout is discarded (results belong in `--out`); oversized or unreadable
results are infrastructure failures, not tool scores.

**`timed_out`** (optional; only with `"code": null`): the function stopped at
a per-function time limit **this adapter sets for FreshBench** (Ghidra's
`GHIDRA_FUNCTION_TIMEOUT`, read from `DecompileResults.isTimedOut()`;
ghidra-rs's `GHIDRA_RS_FUNCTION_TIMEOUT`, from its own clock), taken from the
tool's structured state, never from its message. FreshBench treats it like a
call its own clock stopped: a binary with one, run beside other binaries, is
decompiled again alone before the tool is charged
(`adapters::needs_solo_rerun`). A timeout the adapter did not configure is not
marked; it is the tool's answer. The field never changes a row.

**Line mappings are required** (DecBench's native line-mapping contract,
Noelo-Lab/decbench#129). `line_mappings` say which instructions (ELF virtual
addresses) each 1-based line of `code` came from, as the tool itself recorded
them while printing; never derive them from the text, from source positions or
from address ranges. FreshBench keeps only addresses that are instruction
starts inside the function (x86 decoded, ARM aligned), in any of its address
ranges: a function the compiler split into a hot and a cold part (`f` and
`f.cold`, one DWARF subprogram) has both. **An output with no line that maps to
such an instruction is not scored at all** (`no_line_mappings`).

Types are scored only from `variables` and `return_type`, never from the C
text: parameters by `arg_index` (the ABI position, not the order the tool lists
them in), locals by `stack_offset` (any constant frame convention; one shift is
calibrated per function). A tool that reports no variables has no type score.

An adapter only translates between FreshBench and the tool. It adds no analysis
of its own, except that it creates a function at a requested address when the
tool's own analysis did not (Ghidra, angr). Every decompiler gets the same list
of function starts, as any user who knows a function's address would give it.

| tool | adapter | needs |
|---|---|---|
| ghidra | `ghidra/run` + `FreshBenchDecompile.java` (the C is rendered from Ghidra's token lines, so line N carries its tokens' addresses; variables from the HighFunction's symbols; list mode: `FreshBenchFunctions.java`) | `GHIDRA_INSTALL_DIR`, JDK 25 (`JAVA_VERSION`; `ci/ghidra_jdk_check.sh`) |
| kuna | `kuna/run` (`common/kuna_family.py`: `decompile-all --json` with the given starts, which carries Kuna's own line mappings and variables; `decompile --addr --json` for the rest) | `KUNA_BIN` |
| angr | `angr/run` (line mappings from the codegen position map, arguments from `cfunc.arg_list`, locals with stack offsets) | Python with `angr` |
| unlace | `unlace/run` (the same `common/kuna_family.py`; list mode: `unlace functions --json`) | `UNLACE_BIN`, `UNLACE_SPECS`; built from the pinned commit, no binary releases |
| borer | `borer/run` (`export --c --library --records`: the records file borer writes beside the C, checked against it by size and FNV-1a hash, gives per definition the lines borer printed from one basic block with that block's instruction starts, and the variables with their parameter position and home, a register or a stack slot from the CFA; lines are block-granular and a line no single block spells has no mapping; no return type; functions the export cut are decompiled alone and carry no records; list mode: `borer functions --include-end` pages, whose `end` column is the exclusive end `borer function` gives; a page without that column is an error) | `BORER_BIN` |
| zword | `zword/run` (the zword CLI with a fresh store per call: `define-function --from` with every given start (Thumb bit 0 kept, which selects Thumb), then per start `decompile --evidence --detail full --no-debug-info --no-pdb --no-types` (annotations on: they hold the defined starts), refused when the reply's `function.address` is not the start; line N carries the instructions zword's evidence gives for it: `source` (the lowest-address instruction the line cites), `call_sites` and `control_address`; parameters from its function summary (`read-semantic-document ssa`, `summary.params`, the convention's argument registers or stack slots in order, earlier unused ones included, so the list position is `arg_index`; none when System V AMD64 or AAPCS64 mixes integer and floating-point classes, whose order zword does not state), types only where zword states one (`read-decompilation`'s `library_types`); an untyped value prints as `uintN_t`, which zword documents as a width, so its type is empty; no stack locals (zword prints SSA values); return type `void` when the summary says no return leaves a value, else `library_types.returns` or null; list mode: `sweep-prepare` in a fresh store and `functions --sweep-id`, PLT stubs (`elf_plt_stub`) left out, ends null) | `ZWORD_BIN`; the pinned release archive |
| manifold | `manifold/run` (Manifold prints no instruction address on any line of its C and takes no function starts, so its decompiled output is not scored; it takes part in the boundary track. One whole-program call per binary with `--dump-ir --dump-recovered-types`; definitions are tied to starts only by addresses Manifold printed (`FUN_<hex>`, the `.asm` dump's `;; ---- name (0x..) ----` headers, `.types.json`); variables from `--dump-recovered-types` (rbp-relative frame locals). List mode: the `.asm` headers (its `func_entry`), ends null) | `MANIFOLD_BIN`; built from the pinned commit with `adapters/manifold/Cargo.lock`, Rust 1.98.0 and the pinned Z3 zip |
| fission | built in (`--fission-cli`) | `fission_cli` |
| ghidra-rs | `ghidra-rs/run` + `ghidra-rs/src/main.rs` (koute/ghidra-decompiler, a pure-Rust port of Ghidra 12.2's C++ decompiler, used as a library; the printer's markup calls go to a token sink, so `code` and line N's addresses come from the same token lines as the ghidra adapter's, and a function whose token rendering differs from the library's plain text gets an `error`; variables from the function's local scope, types in the C++ decompiler's own names such as `int4`; ARM: TMode set at each requested start; list mode: `discover_functions()`, `end` from the library's own flow) | `GHIDRA_RS_BIN`; its own Cargo project (not in the workspace, so the scorer identity does not depend on it), crate pinned in its `Cargo.lock` |
| revng | `revng/run` (`revng project init`, then `artifact emit-c`: every C fragment rev.ng lifts from machine code carries `/instruction/<fn>/<block>/<insn>` in its PTML `data-action-context-location`, so line N carries the instructions of the fragments printed on it; parameters from the prototype's `/cabi-argument/<proto>/<index>` spans (raw register prototypes have no ABI position and are left out), return type from `/return-value/`, stack locals from the stack-frame struct's `/struct-field/<type>/<offset>` spans; a requested start rev.ng did not find is added to the model and its analysis rerun; a dynamic object is loaded at rev.ng's base and translated back; list mode: the model's `Functions`, ends from `emit-cfg`; on 32-bit ARM a failed `project init`, which takes no addresses, is reported once for every requested function instead of exiting non-zero to be bisected) | `REVNG_BIN`, PyYAML; the pinned binary distribution (no releases) |
| r2sleigh | `r2sleigh/run` (`r2s` once per binary, commands on stdin: `pddj` for r2sleigh's own line mappings and variables, `pdd` for the definition shown to a user, with `pddj`'s line numbers moved up by its translation-unit prelude as r2s does; r2sleigh renders C for x86-64 and AArch64 only and refuses x86 32-bit and ARM 32-bit, recorded as the error; no return type outside the signature text; list mode: `aaa; aflj`, `sym.imp.*` left out, ends from `afb`) | `R2S_BIN`; built from the pinned commit, no binary releases |
| r2dec | `r2dec/run` (radare2 once per binary with the r2dec plugin loaded, a command script: `aaa`, `af` at every given start (`afr` where `aaa` absorbed it into another function), then per start `pddj`: r2dec's own JSON lines, each with the address of the instruction it printed the line for, so `code` is `pdd`'s text and line N carries its line's address; variables from radare2's `afvj` (what r2dec declares from): register parameters by their register's position in `afcrj`'s argument registers, stack-passed parameters (all of i686) left out, stack locals with radare2's frame offsets; no return type outside the signature text; ARM: `ahb 16`/`ahb 32` at each given start; list mode: `aaa; aflj`, `sym.imp.*` left out, ends from `maxaddr`) | `R2_BIN`, `R2DEC_PLUGIN`; radare2 from its pinned release .deb, the plugin built from the pinned r2dec release source against it |
| radare2 | `radare2/run` (the radare2 core as an analysis-only tool, `"decompile": false, "boundaries": false`: its boundary rows are r2dec's analysis again and are not in the boundary table, the engine is counted once (D12); the owner may later move that participation from r2dec to radare2. Counted once for the radare2 engine: r2dec and r2sleigh declare no tracks. One radare2 session per binary, `aaa` then `aflj`, `axlj` and `fj`; function lines as the r2dec adapter lists them plus radare2's own `type` as `kind` and its `noreturn`; tracks `callgraph`, `jumptables` and `xrefs` translate `axlj` (its `CALL`, `CODE`, `DATA` and `STRN` references) and the `case.0x<jump>.<n>` flags; no indirect call sites. A radare2 that dies, stops early or prints unreadable JSON is a non-zero exit, never an empty track. Decompile mode answers every address with an error) | `R2_BIN`; radare2 from the same pinned release .deb as r2dec |
| reko | `reko/run` (Reko prints no instruction address on any statement of its C output and no machine-readable signatures, so its decompiled output is not scored; it takes part in the boundary track. Decompile: a `.dcproject` declares the given starts as user procedures; on 32-bit ARM Thumb starts cannot be declared (Reko decodes user procedures as A32), so only Thumb procedures Reko found itself are answered. List mode: `disassemble`, Reko's default scan, the `proc` headers of its `.asm`; ends from the `.dis` blocks) | `REKO_DIR` (pinned CmdLine zip), `REKO_DOTNET` (pinned .NET 8 runtime) |
| b2r2 | `b2r2/run` + `b2r2/Program.fs` (B2R2 used as a library; it has no C decompiler, so it takes part in the boundary track only, and a decompile call answers every address with an error. List mode: the pipeline of B2R2's front end BinExplore: `ExceptionInfo`, the function identification B2R2 picks for the binary (its symbols when they name every function, otherwise the one for its ISA: the file's function symbols, `.init`/`.fini` and their arrays, exception frames, entry point and what a stripped binary of that ISA keeps) and `CFGRecovery(isa, CFGRecoveryOptions.Default)`; no address given; functions B2R2 marks external (import stubs) left out; `end` is one past the highest byte of the function's blocks. A run that stops using CPU (B2R2 0.10.1 deadlocked on AArch64) fails after one to two minutes) | `B2R2_ADAPTER` (published from the packages in `b2r2/packages.lock.json` with the SDK in `b2r2/global.json`), `B2R2_DOTNET` (pinned .NET 11 runtime) |

## Function boundaries (`freshbench boundaries`)

The boundary track gives a tool **no addresses**: it must find the functions
of a stripped binary itself. The same adapter is called in list mode:

    run --list-functions --binary <stripped ELF> --elf-base 0x... --out <jsonl>

* `--out`: one JSON line per function the tool found, ELF virtual addresses:
  `{"start": "0x...", "end": "0x..." | null}`. `end` is one past the last byte
  of the function's body (the highest address of any of its blocks), or null
  when the tool does not know it. A Thumb start may carry bit 0; it is
  cleared before scoring.
* Report what the tool's own analysis found, as a user would see it in its
  function list: no FreshBench hints, no symbol files, no `--define-function`.
  Leave out what the tool itself marks as not a function of the binary
  (PLT stubs, imported/external symbols, SimProcedures, alignment padding).
* Exit non-zero only when the tool could not analyze the binary at all.

Found starts inside PLT sections are not scored for any tool (some tools
list PLT stubs, others filter them). Kuna's `size` reaches to the next entry,
padding included, so its ends count as padded, rarely exact.

Ground truth comes from the unstripped binary: every `STT_FUNC` symbol with a
size in an executable section, and every DWARF subprogram with a range
(`boundaries.rs`).

## Analysis export (tracks)

`docs/rfc-re-tool-tracks.md` measures what a tool recovers under its decompiler
in tracks of their own (R1 call graph, R2 jump tables, R3 cross-references; R4
disassembly is a pilot; R5 robustness and cost needs no export). A tool declares
the tracks it exports in `ci/tools.json` (`"tracks": [...]`) **before** any
result of the track exists, and a declaration changes only by a reviewed PR. A
tool that declares nothing is `not_applicable` for the track (outside its
denominator), never a failure; a tool that declares a track and prints none is
`fail`. Fission's tracks are not declared yet (RFC D15: its adapters need an
author or reviewer other than its maintainers).

A tool starts its tracks from the one list-mode call (`--list-functions`): one
startup per binary, whatever it declares. Its `--out` holds the function lines
above, which may add `"kind": "function" | "thunk" | "fragment"` and
`"noreturn": true | false` (what the tool itself says; leave them out when it
does not), then one *track line* per declared track. Addresses are `"0x..."`
strings. The truth for each track is compiler and linker metadata only
(relocations, DWARF, symbols), never another tool.

```json
{"track": "callgraph",
 "edges": [{"site": "0x401010", "to": "0x401100", "kind": "call"},
           {"site": "0x401030", "import": "puts", "kind": "call"},
           {"site": "0x401050", "from": "0x401040", "to": "0x401100", "kind": "tail"}],
 "indirect_sites": [{"site": "0x401060", "targets": ["0x401100"]}]}
{"track": "jumptables", "tables": [{"jump": "0x401020", "targets": ["0x401030", "0x401034"], "table": "0x402000"}]}
{"track": "xrefs", "refs": [{"from": "0x401012", "to": "0x602000", "kind": "data"}]}
{"track": "disasm", "instructions": ["0x401000"], "data_ranges": [{"start": "0x401080", "end": "0x401090"}]}
```

* An edge has `site` (the call instruction; the scorer maps it into the true
  function that holds it) and/or `from` (the caller's entry), and exactly one of
  `to` (the callee's entry) and `import` (an imported name). `kind` is `call`,
  `tail` or `unknown` (the default).
* A table lists the targets the tool resolved for one indirect jump; `function`
  and `table` are optional.
* A ref's `kind` is `data`, `string` or `code`.
* A track line the harness cannot read (bad hex, an edge without a callee, a
  track written twice, an unknown track) is that track's `fail`; the function
  list is read as before. The export is kept for the as-built input only and is
  stored with the function list (`found/*.jsonl`), together with the adapter's raw
  output: a later sweep reads that raw text again with the reader of the day, so a
  fix of `export.rs` (which is not part of the harness hash) reaches reused outputs.
* Report what the tool's own analysis found. An adapter translates; it adds no
  analysis (see `AGENTS.md`).

The reader is `crates/freshbench/src/export.rs`.

## Dynamic track drivers (`dyn`)

`adapters/<tool>/dyn` drives a debugger for the dynamic track
(`docs/rfc-dynamic-analysis.md`, `ci/dynamic/README.md`); `adapters/common/dyn_driver.py`
holds the contract. `ci/dynamic/run.py` starts it in its own container beside the program:

```
dyn --port P --binary B --sysroot S --stops 0xV[@K],... --out FILE
```

The driver attaches the pinned debugger to qemu-user's gdbstub, takes the load address of
`B` from the debugger, sets a breakpoint at each stop address (`0xV@K`: activation K only,
the others skipped with the debugger's own ignore count) and writes one line per stop,
`{"pc": "0x..", "hit": N, "frames": ["0x..", ...]}` (the debugger's count of the
breakpoint's activations, and the PC of every frame the debugger reports, innermost first), then `{"end": "exited"}` or `{"end": "error", "detail": "..."}`. It adds
no analysis and never repairs a backtrace. GDB (`gdb/dyn`) and LLDB (`lldb/dyn`) are the
first wave; they enter `ci/tools.json` together with the corpus `d1`.

