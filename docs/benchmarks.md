# Micro-benchmarks of the scoring path

`crates/freshbench/benches/scoring.rs` measures how fast the per-function scoring path runs. It
complements `docs/performance-baseline.md`, which profiles a whole `rescore` run. Nothing here
changes a row, a score or a scorer id, and no benchmark is a benchmark *result* of a tool.

## What is measured

Each group runs over generated functions of 4, 16, 64 and 256 statement groups:

| group | what one iteration does |
|---|---|
| `parse` | `csyntax::parse` of the source translation unit (tree-sitter C) |
| `cfg_build` | `cfg::build` of the source function (FreshBench's own CFG) |
| `joern_source_cfgs` | `joern::source_cfgs` of the source translation unit (the vendored Joern port) |
| `ged_distance` | `ged::distance_with_budget` between the source and the output CFG at `ged::DEFAULT_BUDGET` |
| `ged_identical` | the same call on the source CFG and a copy of it: the path of a perfect row |
| `score` | the whole `score::score` call: both parses, both CFGs, GED, features and tags |

Before timing, `ged_distance` and `ged_identical` print, for each size, the graph sizes, the
distance, whether it is exact and how many search states were expanded. These values are not part
of a benchmark's id, so a baseline stays comparable when a change alters them. With the generated
pairs, `ged_distance` exhausts the budget at every size (an approximate distance), and
`ged_identical` is decided by the isomorphism check without a search. A change to either path
shows up in its own group.

The profile of a real M1 rescore put the source parse, the Joern source CFG and GED at the top
(#94); these groups isolate them.

## Inputs

The inputs are generated in the benchmark file, not read from a corpus:
- The source function cycles through `if`/`else`, `while`, `for` and `switch`.
- The output function is a decompiler-shaped rewrite of it: loops become labels and `goto`s,
  `else` becomes a negated test, and `switch` becomes a chain of tests. So the two graphs differ,
  as they do when a decompiler's output is scored.

The inputs are identical on every machine. A different number therefore comes from the code,
the toolchain or the machine, never from the data. No corpus file is read and nothing is
executed.

The generated functions are synthetic. They show how a stage scales and whether a change made
it faster or slower; they do not predict the time of a corpus run, whose functions have a
different mix of sizes and shapes.

## Running

```bash
cargo bench -p freshbench --bench scoring                       # everything
cargo bench -p freshbench --bench scoring -- ged_distance       # one group
cargo bench -p freshbench --bench scoring -- --save-baseline main
# ... change the code ...
cargo bench -p freshbench --bench scoring -- --baseline main     # compare
```

Criterion stores results under `target/criterion/`. Benchmarks are compiled in CI (`cargo
clippy --all-targets`) but not run there: shared runners are too noisy for timing.

## Reporting a speed change

A speed claim needs all of these:
- the command;
- the machine (CPU, cores, OS);
- `rustc --version`;
- both commits;
- Criterion's before/after estimates with their confidence intervals.

A change inside Criterion's noise threshold is not an improvement. A speed change that also
changes a row is not a speed change: it needs the scorer-identity review of
`crates/freshbench/AGENTS.md`.
