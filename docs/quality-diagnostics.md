# Quality diagnostics (local, C pilot)

The opt-in command reads existing current-scorer rescore rows and the
complete corpus, verifying the supplied pinned manifest before calculating
anything. It does not run a corpus binary, change a score, or publish a site.

```sh
cargo build --release --locked -p freshbench
target/release/freshbench quality-diagnostics rows --corpus data/m1 \
  --manifest corpus/m1/manifest.jsonl.gz > quality.json
```

Use a clean corpus tree and keep the results and diagnostics output outside
it. Every non-clone target must have a row from each participating tool;
mixed scorers, conflicting rows, wrong binary identities, missing records
and infrastructure errors are refused. The JSON records its diagnostic
definition hash, scorer and manifest-file SHA-256.

## Indexed instruction provenance coverage

The numerator is the count of distinct valid instruction starts attributed
to nonblank output lines (the scorer's `evidence::Checked::mapped_instructions`).
A target with an output lacking valid mappings or a tool failure with no output
contributes zero. The denominator is the count of indexed instruction starts
inside all the function's DWARF ranges, using the same instruction index as the
scorer. Only nonempty, fully indexed ranges are eligible; the scorer's fallback
to the rest of the section is never used for this denominator. A missing range
or empty/truncated index is a truth gap for every tool. The JSON includes counts
of measured functions, truth gaps, no outputs among measured functions, and
numerator/denominator, overall and per build. A zero denominator is null.

This measures claimed mapping coverage, not whether a line actually performs
the instruction's computation. Optimizations and compiler scaffolding may
make complete mapping undesirable; ARM fixed-width indexing and x86 linear
decoding have the existing index model's limits. Do not call this instruction
recovery accuracy, semantic equivalence or a new ranking component.

## Cross-build GED robustness

Group pinned C source identities by (project, source file, function name).
Only one target in every build and at least two builds form an eligible group.
Exclude incomplete or ambiguous groups for all tools alike and report the
counts. Names printed by tools never participate in grouping. A shared source
identity can have different preprocessed definitions across builds; this is
consistency against each build's own source reference, not proof that binaries
are equivalent.

For every eligible group, count whether the existing GED status is pass in
all builds, fail in all builds, mixed pass/fail, or unresolved (some other
status). Per-build counts retain scored/pass/fail/unresolved over the same
matched population. A tool that fails everywhere cannot receive all-pass
credit; unresolved is not a pass. Report the counts rather than ranking
tools on just the solved subset. C++ overloads and other language-specific
identity models require their own audited matching policy.

Both are auxiliary diagnostics: no scoring file, adapter, corpus pin, existing
Union/Intersection definition, or publication gate changes. A full M1
diagnostic cost/coverage study and separate publication contract are needed
before wiring them into the Pages workflow.
