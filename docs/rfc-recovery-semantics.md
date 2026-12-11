# RFC: data-flow, layout and semantic recovery tracks

Status: **Proposed**, not implemented. Review of the metric contracts below is
requested before assigning scores or publishing a new ranking. The existing
DecBench-inspired metrics (the README credits DecBench), the RE-tool tracks
R1–R5 (#95), and the language-specific ground-truth rules are unchanged.

## 1. Motivation and non-goals

A zero graph edit distance proves graph-shape agreement under the graph model,
not correct computation. Type-class agreement does not prove layout; matching
instructions on recompilation is a strong static signal, not a general
equivalence theorem. These are distinct questions and should stay distinct.

Add five complementary diagnostic tracks, provisionally named D1–D5 below.
They are not new components of Union, Intersection or the ranked GED column.
Instruction-provenance coverage and cross-build robustness are orthogonal,
read-only diagnostics and can ship independently. No synthetic weighted score
or cross-tool normalization against the best tool is proposed.

No corpus binary may be executed (including during oracle construction).
No tool-specific text repair, prelude, declarations, rewritten types, guessed
addresses or reference decompiler. Fission, Kuna, Ghidra and every other tool
receive the same inputs and cannot be their own ground truth. The original
compiler, independently pinned metadata and explicitly validated semantics
provide the references. A tool's evidence is never accepted merely because
it claims to be native.

## 2. Common contract (before any pilot)

- Pilot on C and one pinned build/architecture first, using a tool-blind
  selection from pinned corpus identities and a separate hand-authored,
  licensed adversarial fixture set. Expand language/architecture coverage only
  after checking the oracle there.
- Key the target by the existing name key and stable binary/entry/DIE identity
  (`identity.rs`). Join source definitions via the existing language-specific
  rules, not decompiler names. Compiler clones are excluded by corpus truth.
- Precompute applicability and the eligible fact set from truth **before**
  reading any tool outputs. Optimizations can remove a source fact, change a
  representation, or leave ambiguous correspondence; do not count unknown
  ground truth as a negative fact. Record the reason and report excluded
  population counts for everyone. A source-derived resemblance metric and a
  binary-derived fidelity metric must not be mixed in the same denominator.
- A supported, eligible case without tool output or required evidence is a
  miss, not `not_applicable`. A predeclared unsupported capability, unknown
  ground truth, bounded search, malformed artifact and harness failure remain
  distinguishable. Use the existing status vocabulary where it applies
  (`rows.rs`); for proof outcomes see section 7. Do not accept a tool's own
  declaration of applicability for an individual row.
- Keep native evidence and independently parsed output distinct. Map
  instructions using the existing validated line mapping contract
  (`evidence.rs`); it certifies addresses, not the relationship. User names
  are not variable identities. Require independent checks for ambiguous
  correspondence; abstain rather than choose the match maximizing a score.
- For finite fact sets, report true positives, false positives, false negatives,
  recall and precision independently (null for zero denominators), and
  per-function and micro-aggregates. Precision is only defined for a region
  of complete negative truth; otherwise publish recall of known positives
  without a false-positive claim. Show tool output/fact coverage and counts
  alongside rates. Empty output never earns a perfect score.
- Sidecar track artifacts, not a change to `Row` or `Statuses` initially:
  versioned definition ID, truth digest/corpus manifest digest, tool run and
  version, adapter/harness/environment identities, target identity,
  `code_sha256` and evidence digest. Include all semantic dependencies, data
  model, oracle version and budget in cache keys. Deterministic work budgets
  and stable ordering; no wall-clock-dependent choice of score.
- Validate exactly one comparable result per eligible target/tool, deduplicate
  identical records and reject contradictions, missing expected rows, stale
  code/evidence hashes, mixed truth/track definitions or infrastructure errors.
  Keep per-track publication and capabilities separate as in the RE track
  RFC. Keep old rows readable; do not publish an unmeasured track as complete.

## 3. D1 — Data-flow recovery (first research implementation)

**Question:** does the printed computation preserve dependencies, not merely
the shape of control flow?

### Pilot definition

Build a shared, independently specified source/output expression and SSA
lowering of a small C subset: integer arguments, local non-address-taken
variables, assignment, supported arithmetic/bitwise expressions, and return.
Start with straight-line functions without volatile/atomic accesses, calls,
memory aliasing, floats or undefined operations. Use a fixed architecture
data model (width and signedness). Require a defined semantics for integer
promotions, overflow, shifts and division; otherwise leave unsupported cases
unmeasured. Do not infer a variable's type from its invented name.

Construct def-use facts between ordered ABI input positions, SSA operation
nodes and observable sinks (return slots initially). Distinguish data
dependency from control dependency and potential (may) from proven (must)
dependency. Canonicalize alpha-renaming, copies and explicitly justified
commutativity; retain operator, width, signedness and operand roles. Compare
input-to-sink dependencies separately from operator-labeled graph recovery.
A graph-size penalty alone cannot detect a swapped noncommutative operand.

For source-oriented results label the metric **source-data-flow fidelity**:
an optimization that removes an internal source node can legitimately lower
the resemblance score, not prove a decompiler failed. For a binary-grounded
subset, require compiler instrumentation / validated SSA correspondence in
a truth-only rebuild whose load image matches the original, following the
identity rule in `docs/re-truth.md`; prove correspondence on fixtures before
using it on optimized corpus rows. Never promote a reference decompiler's
data-flow graph to truth. Graph edit distance is optional later; it needs an
explicit cost model, deterministic cap and bound/exactness fields as in GED.

### Acceptance

- Alpha-renamed/copy-propagated equivalents retain the dependency projection.
- `a-b` versus `b-a` and `a+b` versus `a-b` share CFG shape but differ in
  operand/operator facts. A dead source variable removed by the compiler is
  not a binary false negative.
- A constant return cannot receive full marks by omitting dependencies; a
  true constant return has no applicable input-dependency facts. Test two
  independent outputs with same CFG, different dependencies.
- Width/sign extension and truncation are preserved where modeled.
- At least one compiler/optimization pair is audited against independently
  generated truth; report applicability and unsupported cases before scaling.

## 4. D2 — Type layout fidelity

**Question:** are object layouts recovered, beyond the existing DWARF type
classes and ABI-position/stack-slot correspondence (`dwarf.rs`, `types.rs`)?

Extend native type evidence with structured object type IDs and fields
(offset in bits, size in bits, kind, element/rank/count for arrays, signedness,
and referenced type). Use compiler DWARF DIEs independently for truth,
including typedef resolution and recursion via DIE identity; do not guess
type layouts from printed C. Anchor a recovered type to an already matched
ABI argument/local or other independently identified object. Compare layout
facts by offsets and dimensions, not field names or tool-specific struct IDs.

Begin with fixed-size non-overlapping struct fields, known integer width and
signedness, and fixed-size arrays under LP64/ILP32. Explicitly exclude
unsupported dynamic layouts, incomplete declarations, ambiguous union
members, flexible arrays and bit-field representations until independently
audited. Do not demand padding field names or treat inferred padding as
source members. A field is eligible only if truth says its layout and
selection policy establishes that the object is part of the benchmark; publish
declared layout recovery separately from layout facts observable in the code.

Acceptance: fixtures for same-width signed/unsigned, wrong field offset,
reordered fields, explicit/implicit padding, nested layout, typedef chains,
array dimension, 32/64-bit ABI differences, unmatched objects and unknown
DWARF fields. No type read from text; a tool without structured layout
evidence must not invent it. Report object coverage plus eligible fact
precision/recall and retain the old type metric unchanged.

## 5. D3 — Memory semantics recovery

**Question:** are observable memory effects and address computations correctly
recovered? This is not D2's declared layout and not R3's data-object xrefs.

Define a memory access fact as (operation kind, address relation/region,
access bit width, order constraint when proven). Initial fragment:
non-volatile integer loads/stores into an independently identified argument
object at a statically known byte offset; no arbitrary pointers, atomics,
library side effects or alias assumptions. Normalize equivalent forms of
address arithmetic only under proved bounds/width rules. Do not treat local
register spills, prologue/epilogue traffic or folded-away source accesses as
required printed operations. Unsupported aliases/ordering are unknown, not
independence.

Ground truth for a binary fidelity track needs independently audited machine
instruction semantics or compiler-produced memory-effect witnesses with
verified mapping to the exact binary. DWARF alone establishes layout, not
dynamic memory effects; relocations establish references, not reads/writes.
Use independently validated opcode semantics, never the evaluated tool's
memory IR as the oracle. Source-level memory resemblance, if useful, remains
a separately named diagnostic.

Acceptance: changed load/store widths, wrong offset, load vs store, extra
observable store, same arithmetic pointer in two expressions, legal
load/store elimination, unknown alias and endian/ABI cases. No metric for
unknown negative truth. Publish only supported witnessed facts and coverage;
memory footprint/alias equivalence beyond the pilot remains research.

## 6. D4 — Control-flow semantic fidelity

**Question:** among comparable branches, was the condition recovered as well
as the CFG topology? This differs from GED and from R2 jump-table targets.

Start with the D1 expression fragment over uniquely paired source/output
conditional sites. Build a branch descriptor (predicate, corresponding
successor role, operand width/sign, observable return/dependency). Permit
inverted conditions with swapped destinations, and proved-equivalent
expressions, not arbitrary negation. Cases with ambiguous CFG correspondence,
short-circuit side effects, unmodeled arithmetic or optimized-away conditions
are not binary comparisons unless an independent witness exists. Compare
switch case values only when the source/binary correspondence and case
representation are established; target resolution already belongs to R2.

Use bounded bit-vector equivalence checks for eligible predicates under
explicit domain constraints; solver unknown is unresolved. Keep source
predicate resemblance and binary predicate fidelity separated. Report
paired-site coverage, verified matches, counterexamples and unresolved
eligible sites, not the percentage of only solved predicates.

Acceptance: same CFG with a wrong constant, signed vs unsigned comparison,
off-by-one loop bound, inverted predicate with swapped successors, true
equivalence and ambiguous mapping. A graph isomorphism alone may not assert
any semantic match. Test deterministic pairing and budget accounting.

## 7. D5 — Static semantic equivalence (long-term research)

**Question:** on a declared supported fragment, is the decompiled computation
observationally equivalent to the original binary under an explicit initial
state relationship?

### Initial scope

Start on an independently audited x86-64 integer ABI fragment, leaf
straight-line functions, fixed-width integer parameters and return, no
external calls, no memory side effects other than modeled ABI stack, no
undefined/trapping operations unless explicitly supported. Use original
machine code and output compiled **exactly as printed** using the existing
recompilation rules (`recompile.rs`), including toolchain identity. No
repair/prelude or execution of either binary. Compile failure is not proof
of difference; record it as a tool-output limitation. Use independent ISA
semantics and validate the lifter against published specifications and
hand-derived known-result fixtures. A compiler's optimization and a
decompiler's shared lifter cannot be the proof oracle. No comparison by
byte equality alone.

Translate each implementation into a proof obligation over equal abstract
ABI inputs in a well-defined domain. Prove both sides' domain/termination
requirements and agreement of observable return bits and declared effects;
later extend to bounded memory, external calls and loops only with reviewed
state relations, invariants or explicit bounds. Prove that no satisfying
input violates agreement. An UNSAT result establishes equivalence only in
the supported model and proven domain, and only if the obligation faithfully
models both sides. An empty or contradictory precondition must never produce
a pass. A satisfying witness must be checked independently against the
modeled semantics and retained as a reproducible, non-executable artifact.
No corpus programs are run, including for witness checking.

### Outcomes and denominators

| Outcome | Definition |
|---|---|
| equivalent | Independently validated obligation proved; declared scope attached |
| different | Validated counterexample in the declared input domain |
| unknown | Eligible but proof inconclusive, deterministic budget exhausted or unsupported output |
| not_applicable | Excluded from the predefined modeled target fragment, equally for every tool |
| not_measured | Oracle/truth gap or proof step not performed (partial track) |
| infrastructure_error | Verification machinery failed (refused for publication) |

Report counts and equivalent/different/unknown rates over the independently
eligible target population, including compile failures/no output as unresolved
with separate reasons. Do not collapse unknown into equivalent or different.
Report proof coverage and the entire corpus applicability fraction separately.
Bounded equivalence must be labeled with the exact bounds; it cannot be
advertised as an unrestricted theorem. No equivalence is assumed when the
decompiler changes calling convention, code lacks a valid signature, inputs
are not related, or the lifter is incomplete.

### Acceptance

- Independent known-result obligations for addition, subtraction, bitwise ops,
  width changes, swapped arguments and signed/unsigned differences.
- False-positive controls: unsatisfiable precondition, missing return path,
  unsupported instruction, erased store, undefined shift/overflow and
  malicious/truncated proof artifact.
- Distinguish proof timeout/unknown from a concrete counterexample. Validate
  SAT witnesses without executing a program. Confirm deterministic work
  budgeting (solver/version/options/resources pinned; use work-count limits
  where available and report infrastructure timeouts separately).
- Review independent ISA fidelity, solver trust boundary and proof scope
  before any public score. Compare two independent validation paths on small
  fixtures before extending to memory/branches/calls.

## 8. Rollout and decision gates

1. Land the provenance/cross-build read-only diagnostic first, without changing
   scoring or adapters. Measure cost on a pinned sample before adding a
   reporting path to the full sweep.
2. D1 pure expression/data-flow pilot and D2 structured DWARF layout pilot in
   separate implementation PRs. Each must preregister supported facts and
   negative/positive truth, add regressions and report coverage with no claim
   of semantic equivalence.
3. D3 memory and D4 predicate pilots after the expression/mapping and
   independent binary witness contracts. Do not publish source-derived facts
   as machine-code facts.
4. D5 standalone verifier pilot with independent ISA semantics, reviewed
   proof obligations and a dedicated track ID. Start with tiny static
   fixtures; only then a fixed corpus sample. No full-sweep activation
   before cost, coverage, soundness and unknown rates are measured.
5. Review each track's publication gate, artifact size and reproducibility
   before enabling site output. Changes that affect legacy scorer rows must
   follow the scorer identity contract; separate auxiliary tracks otherwise.

No row schema, adapter capabilities, corpus pins, workflow or leaderboard
definition changes in this RFC. No pilot benchmark results are claimed.

## Prior work and repository references

- [DecBench](https://github.com/Noelo-Lab/decbench): inspiration for structural,
  type and recompilation recovery metrics; keep the existing attribution.
- [Decompile-Bench (NeurIPS 2025)](https://papers.nips.cc/paper_files/paper/2025/file/079cf13ae174c31f148207d94d213bdc-Paper-Datasets_and_Benchmarks_Track.pdf):
  finite-test re-executability is related but is not a proof and is not
  proposed as a corpus execution track here.
- [Benchmarking Binary Type Inference Techniques in Decompilers (2025)](https://doi.org/10.1145/3733822.3764675):
  type recovery coverage and accuracy are complementary; D2 is a specific
  layout-fact proposal, not a claim to invent type inference benchmarking.
- [Existing RE tracks](rfc-re-tool-tracks.md) and [truth-only rebuild](re-truth.md):
  preserve their independently audited truth and publication rules.
