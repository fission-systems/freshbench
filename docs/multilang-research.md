# Multilingual recovery research (issue #164)

**Unranked, local pilots only.** This extends the existing D1, D2 and D5
experiments; it neither adds a metric family nor changes C/M1 scoring, row
formats, frozen corpus, qualification, sweeps or publication. The pilot
depends on #147, #148, #149 and #155–#163; their open branches are not
qualification evidence. No corpus has been promoted by this change.

| Dimension | C++ | Go | Rust |
| --- | --- | --- | --- |
| D1 | isolated closed unsigned-int definition, no implicit receiver | single-line explicitly typed uint32, explicit semicolons, no untyped constants | pinned rustc MIR, selected unique u32 function, single ordinary block, scalar copy/move/constant/operations |
| D2 | first pointer argument, nonoverlapping integer DWARF record | go1.27.4 regabi, exactly one thin pointer input and no result, integer DWARF record | existing pinned Rust thin-pointer physical record comparison from #161 |
| D5 | independently confirmed normal x86-64 SysV, same closed instruction model as D5 | not applicable: Go register ABI effects unmodeled | not applicable: Rust ABI effects unmodeled |

For C++ the accepted source subset is deliberately smaller than C++: no
templates, overload resolution, implicit object arguments, references,
constructors, virtual dispatch, inheritance, exceptions, memory accesses or
unmodeled operations. For D2 the DIE reader does not model class/inheritance,
bitfields or dynamic layouts. Go D2 is a *pointee* layout, not recovery of a
by-value aggregate or split register slots; missing/ambiguous input/result
markers, other versions or producers without `regabi`, unsupported DIE references or noninteger fields
are ineligible. Rust D2 retains its own physical-field definition
(including explicit alignment) rather than pretending the different field
definition is interchangeable with C/Go/C++.

D1 uses the existing canonical input-position and operator-subexpression
facts and precision/recall; Go precedence is language-specific. Go's
predeclared uint32 must actually resolve to the builtin type in the
independently compiled source. No rewriting of decompiler output; all tools
must supply the same isolated closed-fragment C output. Rust accepts only
compiler-produced well-typed MIR from the exact existing pin, no projections,
casts, checked/unchecked variants, branch, unwind, call, memory or
uninitialized reads. A `move` of a `u32` local reads the same value as a
`copy` and is accepted. Equality of D1 facts is not evidence of equivalence.
D5 compiles exactly the printed C output and uses the existing independent
symbolic machine model; only a verified differing return witness proves a
difference, and unequal expressions without a witness stay unknown.
No binary is executed, including compiler fixtures.

## Local command

```sh
freshbench research-compare original.elf --entry 4198400 --language cpp \
  --source isolated.cpp --compiler-record build-version.txt \
  --output printed.c --evidence claim.json --sysv
```

For Go use `--language go`, independently recorded `go1.27.4` in the
compiler record for D2; other versions abstain from D2. For Rust use
`--language rust --function qualified_mir_body`, the complete pinned MIR
artifact as `--source` and independently captured `rustc -vV` as
`--compiler-record`. For C++ only, pass `--sysv` **only** after independently
establishing the original function uses the normal SysV ABI. Without it
D5 abstains. The pilot requires little-endian linked x86-64 ELF with one
concrete non-origin subprogram DIE, and verifies the CU language. In
particular, the binary digest, entry and DIE/CU offsets are identity, not
proof of source association. The caller must independently establish that
the selected source/MIR corresponds to that exact target and build before
interpreting any results. A name match is not sufficient to do so.

D2 C++/Go claims use the D2 JSON schema; Rust uses the #161 Rust shape
schema. Both bind exact binary and printed code hashes and require valid
address/line/argument evidence. Claims are tool observations, not truth.
Missing outputs do not make an eligible target disappear. Unsupported
original source/ABI/layout is not applicable; unsupported/missing tool
evidence on eligible originals is unknown; unavailable instruction indices
are not measured. Malformed data or read/decoder I/O errors must be retained
as infrastructure failures, never as successful reports.

## Coverage

Prepare a JSONL population separately from all tool files, with
`language`, `binary_sha256`, `entry`, `die_offset`, `cu_offset`,
`source_sha256`, and `compiler_record_sha256` for every selected target;
the last two bind the independently verified source and build records.
For Rust also record the independently selected exact `function_selector`
(MIR body); for other languages omit it or keep it null.
One output JSON object per target (compact to one line) in a separate JSONL
per tool/run. Then:

```sh
python ci/research_coverage.py independent-population.jsonl tool-reports.jsonl
python -m unittest ci.test_research_coverage
```

A report without a unique concrete DIE has null `die_offset` and `cu_offset`.
It is counted against one unreported target matching in every other field, and
may only state `not_applicable` or `infrastructure_error`.

The coverage reader rejects stale, foreign, duplicate or ranked reports,
keeps missing reports in the population and counts statuses per metric and
language. It does not rank, pool or turn missing results into perfect
results. No real tool reports are included; the tests are tool-independent
synthetic fixtures. Coverage counts are not a metric-family composite.

## Promotion requirements and remaining gaps

Before promotion: merge and qualify the independent C++/Go/Rust corpora,
establish audited source–binary/MIR provenance, validate against multiple
registered tools under the same language population and report coverage
including refusals/failures. Review actual claims and counterexamples and
obtain owner approval of versioned definitions and any promotion criteria.
Go/Rust D5 require an independent ABI-aware machine semantics model before
even an experimental proof. C++ non-static methods, general Go arguments /
aggregate ABI, Rust projections and general MIR CFG, memory, aliasing and
side effects remain unsupported. No new metric family, cross-language
composite or M1 re-sweep is authorized.
