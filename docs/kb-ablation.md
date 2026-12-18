# KB ablation (diagnostic)

`freshbench ablation` runs four knowledge-base configurations on the same
corpus, CLI, function set, jobs, scorer and timeouts:

| variant | resource root | FKB environment |
|---|---|---|
| `baseline` | clean staged root (empty Legacy FunctionDB/TypeDB/FID dirs) | unset |
| `legacy` | staged root with Legacy FunctionDB/TypeDB only | unset |
| `fkb` | clean staged root | `FISSION_FKB_GENERATION=<generation>` |
| `combined` | staged root with Legacy FunctionDB/TypeDB | `FISSION_FKB_GENERATION=<generation>` |
| `combined-prov-off` | same as `combined` | `FISSION_KNOWLEDGE_PROVENANCE=0` |

The last row is a control, not a fifth ablation arm. It measures provenance
overhead and verifies that disabling provenance leaves every output and score
unchanged.

```bash
freshbench ablation <corpus-root> \
  --cli <fission_cli> --repo <Fission checkout> \
  --label <name> --runs runs \
  --legacy-resource-root <fission-data checkout> \
  --fkb-generation <.../datasets/fkb/.../generation-dir> \
  [--builds ... --only ... --jobs ... --budget ... --force] \
  [--skip-provenance-overhead]
```

Each variant gets its own run directory (`<runs>/<label>/<variant>`) with
checkpoints, rows and timing. The staged resource roots live under
`<runs>/<label>/resources/`; ambient Fission resource environment variables
are removed from the child processes, and a variant is refused on resume when
its staged resources or environment change. Results are written to
`<runs>/<label>/ablation.json` and `ablation.md`.

## Metrics

Decompiler metrics come from the normal FreshBench sweep report: rows, scored
rows, perfect GED, type-perfect, mean GED, CPU ms/function, decompile wall time
and peak RSS.

Knowledge metrics come from an optional `knowledge_provenance` array on each
decompiled function record:

- **application rate**: functions with at least one `applied` event / all
  functions;
- **knowledge precision**: correct checked applied events / checked applied
  events. Function names are checked against the target function name and the
  printed name; prototypes are compared with the source definition signature
  (canonical C scalar spellings, parameter names/types and applied parameter
  indices; a differing typedef name leaves the event unchecked rather than
  counted wrong); struct fields require at least one applied field identifier
  to be rendered;
- **knowledge recall**: distinct `(address, kind, name)` items correctly
  applied / distinct eligible items;
- **attribution accuracy**: applied events whose source, target address,
  location, final name (function names) and NIR/HIR application sites resolve
  to the claimed source / applied events;
- **conflict rate**: functions with an `ambiguous` event or a
  conflict-reason `superseded`/`rejected` event / functions with knowledge
  events (the event-level rate is in `ablation.json`);
- **trace completeness**: records with a complete generation/entity/claim/
  evidence/attestation/target-context/trust chain / all knowledge events;
  applied prototype and struct events also require their structural claim;
- **wrong-knowledge rate**: `1 - precision` over checked applied events;
- **provenance overhead**: `combined` vs `combined-prov-off` CPU, wall time,
  peak RSS and output/score equality.

FreshBench's ranked type score deliberately does not resolve C typedefs. On a
library whose prototypes use typedef aliases, its `types perfect` percentage
can move when such aliases are printed; prototype precision therefore uses
the source definition signature instead of that ranked type score.

Legacy provenance is opt-in in Fission
(`FISSION_KNOWLEDGE_PROVENANCE_LEGACY=1`); the default legacy-only JSON shape
is unchanged. Legacy records carry source and application sites but no FKB
claim chain, so their trace completeness is expected to be lower than FKB's.

## Scope and limitations

This is a diagnostic command, never a ranked FreshBench table. A zlib 1.3.1
local corpus built from the same pinned source/toolchain as the KB is a
**contaminated** reproduction for pipeline/metric validation, not a KB-on
quality or cross-version generalization claim. FreshBench M1 evaluation data
is never imported into any KB.
