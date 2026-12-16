//! Benchmarks of the per-function scoring path: parsing, the two CFG builders, GED and the
//! whole `score::score` call, each over functions of growing size.
//!
//! Run with `cargo bench -p freshbench --bench scoring` (see docs/benchmarks.md). The inputs
//! are generated, not taken from a corpus: the same source on every machine, so a change in
//! the numbers comes from the code or the machine, never from the data. No corpus binary is
//! read or executed.
//!
//! The output side is a decompiler-shaped rewrite of the source function: every loop becomes
//! labels and `goto`s, and every `else` a negated test, so the graphs differ in shape, as they
//! do when a real decompiler's output is scored. GED runs at the production budget
//! (`ged::DEFAULT_BUDGET`).

use std::fmt::Write as _;
use std::hint::black_box;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use freshbench::{cfg, csyntax, ged, joern, score};

/// Statement groups per function; each adds about four CFG nodes.
const SIZES: [usize; 4] = [4, 16, 64, 256];

/// A translation unit holding `f`: `n` statement groups cycling through `if`/`else`,
/// `while`, `for` and `switch`, as a C compiler's input would be written.
fn source_tu(n: usize) -> String {
    let mut s = String::from("int g(int);\nint f(int a, int b)\n{\n  int x = 0;\n");
    for i in 0..n {
        match i % 4 {
            0 => writeln!(s, "  if (a > {i}) x += g(a); else x -= b;"),
            1 => writeln!(s, "  while (x < {i}) x = x + g(x);"),
            2 => writeln!(s, "  for (int k = 0; k < b; k++) x ^= g(k + {i});"),
            _ => writeln!(
                s,
                "  switch (x & 3) {{ case 0: x += {i}; break; case 1: x -= a; break; default: x = g(x); }}"
            ),
        }
        .unwrap();
    }
    s.push_str("  return x;\n}\n");
    s
}

/// The same function as a decompiler tends to print it: loops as labels and gotos, `else`
/// as a negated test, and `switch` as a chain of tests.
fn output_fn(n: usize) -> String {
    let mut s = String::from("int f(int param_1, int param_2)\n{\n  int iVar1;\n  iVar1 = 0;\n");
    for i in 0..n {
        match i % 4 {
            0 => writeln!(
                s,
                "  if ({i} < param_1) {{ iVar1 = iVar1 + g(param_1); }}\n  if (param_1 <= {i}) {{ iVar1 = iVar1 - param_2; }}"
            ),
            1 => writeln!(
                s,
                "LAB_w{i}:\n  if ({i} <= iVar1) goto LAB_e{i};\n  iVar1 = iVar1 + g(iVar1);\n  goto LAB_w{i};\nLAB_e{i}:"
            ),
            2 => writeln!(
                s,
                "  int iVar{i};\n  iVar{i} = 0;\nLAB_f{i}:\n  if (param_2 <= iVar{i}) goto LAB_g{i};\n  iVar1 = iVar1 ^ g(iVar{i} + {i});\n  iVar{i} = iVar{i} + 1;\n  goto LAB_f{i};\nLAB_g{i}:"
            ),
            _ => writeln!(
                s,
                "  if ((iVar1 & 3) == 0) {{ iVar1 = iVar1 + {i}; }}\n  else if ((iVar1 & 3) == 1) {{ iVar1 = iVar1 - param_1; }}\n  else {{ iVar1 = g(iVar1); }}"
            ),
        }
        .unwrap();
    }
    s.push_str("  return iVar1;\n}\n");
    s
}

/// The freshbench CFG of `f` in `text`.
fn graph(text: &str) -> cfg::Graph {
    let tree = csyntax::parse(text).expect("generated C parses");
    let def = csyntax::output_function(&tree, text, "f").expect("generated C defines f");
    cfg::build(def, text)
}

fn parse(c: &mut Criterion) {
    let mut group = c.benchmark_group("parse");
    for n in SIZES {
        let tu = source_tu(n);
        group.throughput(Throughput::Bytes(tu.len() as u64));
        group.bench_with_input(BenchmarkId::from_parameter(n), &tu, |b, tu| {
            b.iter(|| csyntax::parse(black_box(tu)).unwrap())
        });
    }
    group.finish();
}

fn cfg_build(c: &mut Criterion) {
    let mut group = c.benchmark_group("cfg_build");
    for n in SIZES {
        let tu = source_tu(n);
        let tree = csyntax::parse(&tu).unwrap();
        let def = csyntax::output_function(&tree, &tu, "f").unwrap();
        group.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, _| {
            b.iter(|| cfg::build(black_box(def), black_box(&tu)))
        });
    }
    group.finish();
}

fn joern_source_cfgs(c: &mut Criterion) {
    let mut group = c.benchmark_group("joern_source_cfgs");
    for n in SIZES {
        let tu = source_tu(n);
        assert!(
            matches!(joern::source_cfgs(&tu).get("f"), Some(Some(_))),
            "Joern builds f's CFG"
        );
        group.throughput(Throughput::Bytes(tu.len() as u64));
        group.bench_with_input(BenchmarkId::from_parameter(n), &tu, |b, tu| {
            b.iter(|| joern::source_cfgs(black_box(tu)))
        });
    }
    group.finish();
}

fn ged_distance(c: &mut Criterion) {
    let mut group = c.benchmark_group("ged_distance");
    group.sample_size(10);
    for n in SIZES {
        let (src, out) = (graph(&source_tu(n)), graph(&output_fn(n)));
        let d = ged::distance_with_budget(&src, &out, ged::DEFAULT_BUDGET);
        assert!(d.lower_bound <= d.value, "GED bound above its value");
        // what one iteration does; outside the id, so a baseline survives a change to it
        eprintln!(
            "ged_distance/{n}: {}+{} nodes, value {}, lower bound {}, exact {}, {} of {} states expanded",
            src.nodes(),
            out.nodes(),
            d.value,
            d.lower_bound,
            d.exact,
            d.expanded,
            ged::DEFAULT_BUDGET
        );
        group.bench_with_input(
            BenchmarkId::from_parameter(n),
            &(src, out),
            |b, (src, out)| {
                b.iter(|| {
                    ged::distance_with_budget(black_box(src), black_box(out), ged::DEFAULT_BUDGET)
                })
            },
        );
    }
    group.finish();
}

/// A pair with the same shape (the source graph against a copy of itself): the path of every
/// perfect row, which never reaches the search budget.
fn ged_identical(c: &mut Criterion) {
    let mut group = c.benchmark_group("ged_identical");
    for n in SIZES {
        let src = graph(&source_tu(n));
        let copy = src.clone();
        let d = ged::distance_with_budget(&src, &copy, ged::DEFAULT_BUDGET);
        assert!(
            d.exact && d.value == 0,
            "a graph is at distance 0 from itself"
        );
        eprintln!(
            "ged_identical/{n}: {} nodes, method {}, {} states expanded",
            src.nodes(),
            d.method,
            d.expanded
        );
        group.bench_with_input(
            BenchmarkId::from_parameter(n),
            &(src, copy),
            |b, (src, copy)| {
                b.iter(|| {
                    ged::distance_with_budget(black_box(src), black_box(copy), ged::DEFAULT_BUDGET)
                })
            },
        );
    }
    group.finish();
}

fn score_function(c: &mut Criterion) {
    let mut group = c.benchmark_group("score");
    group.sample_size(10);
    for n in SIZES {
        let (tu, out) = (source_tu(n), output_fn(n));
        score::score(&tu, &out, "f").expect("generated pair scores");
        group.bench_with_input(
            BenchmarkId::from_parameter(n),
            &(tu, out),
            |b, (tu, out)| b.iter(|| score::score(black_box(tu), black_box(out), "f").unwrap()),
        );
    }
    group.finish();
}

criterion_group!(
    benches,
    parse,
    cfg_build,
    joern_source_cfgs,
    ged_distance,
    ged_identical,
    score_function
);
criterion_main!(benches);
