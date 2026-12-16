# Truth artifact (issue #42)

(The RE tracks' truth, call graph, jump tables and cross-references from relocations and DWARF, is a
separate artifact with its own builder and id: [`re-truth.md`](re-truth.md).)

Ground truth used to be rebuilt inside every scoring run, per tool and per artifact, and was
kept only on result rows. A function no tool had a row for therefore had no source graph and
read as "unmeasured". `freshbench truth build` computes it once over the pinned corpus and
writes one content-addressed record per target; `rescore --truth` reads it and
`report --corpus --truth` takes the denominator from it.

Nothing about a score changes: rows scored from the artifact are byte-identical to rows scored
without it (checked below). Without `--truth`, scoring behaves as before.

## Commands

```bash
# build (a path that does not exist; the artifact is staged and renamed into place)
freshbench truth build data/m1 truth-m1 --manifest corpus/m1/manifest.jsonl.gz [--jobs N]
# check it, alone / against the manifest / by rebuilding it from the corpus
freshbench truth verify truth-m1 [--digest <digest>]
freshbench truth verify truth-m1 --manifest corpus/m1/manifest.jsonl.gz
freshbench truth verify truth-m1 --manifest corpus/m1/manifest.jsonl.gz --corpus data/m1
freshbench truth show truth-m1

# use it
freshbench rescore data/m1 --tool ghidra --truth truth-m1 --truth-digest <digest> --out rows.jsonl [--builds ...]
freshbench report runs/ --corpus data/m1 --truth truth-m1 --truth-digest <digest> --out report
```

`build` reads every truth file, translation unit and unstripped binary of the corpus (about
11 GB for M1: `truth/`, `sources/`, `binaries/`; the stripped binaries are not needed), hashes
them and, with `--manifest`, refuses any whose sha256 is not the manifest's. Static only: no
corpus binary is executed. `--builds` writes a partial artifact (`complete: false`).

## Format `freshbench-truth/2`

```text
TRUTH.json                          Header, pretty JSON
packs/<build>/<project>.jsonl.gz    one pack per (build, project), gzip without a timestamp
```

`TRUTH.json`: `format`, `scorer` (`score::SCORER` of the build that wrote it), `metrics_rev`,
`corpus_truth_sha256` (path and sha256 of every truth file), `manifest_sha256` (uncompressed
manifest, if `--manifest`), `complete` (every unit of the corpus, and with a manifest every truth
file it lists), `builds`, `targets`, `packs` (path, record count, `content_sha256` of the
uncompressed pack, the truth file it came from and its sha256) and `digest`: the sha256 of the
header with `digest` empty. **`digest` is the one value to pin with the corpus.**

A pack's first line is its header: per binary the path, sha256 and imported functions; per
translation unit its sha256 and assembler names. Every other line is
`{"id": "<sha256>", "record": {...}}`, sorted by name key; `id` is the sha256 of the record's JSON,
so a record is its own address and an edit shows.

A record holds, for one target:

| field | |
|---|---|
| `key`, `identity`, `resolved` | the name key; `function_id` (`<binary sha256>:<entry>:<DIE offset>`, #89) and how the DIE was found |
| `source`, `source_path`, `source_truth.fingerprint` | the function's file, the TU scored from, the token fingerprint of its definition |
| `source_graph` | node and edge counts of the FreshBench and Joern source graphs (the size band is derived from the node count when read, `Record::band`, not stored: `bands.rs` is policy, not truth) |
| `source_truth.graph`, `joern_graph` | the two source CFGs (labels and sorted edges) |
| `source_truth.features`, `text_truth` | the features scoring uses and the source-side text counts |
| `signature` | the DWARF signature at the target's address |
| `binary` | sha256, entry as the truth records it, the DIE's full range list |
| `instruction_starts` | digest, count, end, exact parts and addresses of the instruction-start index (see below); `other_parts`, the function's other indexed ranges (the cold part of a function split into a hot and a cold part, M2-D18), absent for a contiguous function |
| `arch`, `data_model` | architecture and LP64/ILP32 sizes |
| `scorer`, `metrics_rev` | what built the record |

## Rules

* **Independent of tools.** Built from the corpus only; no result row or output is read.
* **Deterministic.** The same corpus and scorer give the same bytes whatever `--jobs`
  (checked: `--jobs 3` and the default give identical files).
* **Immutable, atomic.** `build` writes into a staging directory beside `<out>` and renames it;
  it never overwrites an existing path.
* **Bound to the scorer.** The graphs are what this scorer's parsers build. `Store::open` refuses
  an artifact whose `scorer` or `metrics_rev` is not the running build's. After any change to a
  SCORING file the artifact must be rebuilt (and republished); a stale one is an error, never read.
* **No silent rebuild, and nothing the plain path refuses is accepted.** With `--truth`, a target
  the artifact lacks, or whose binary sha256, address or source differs from the corpus's truth,
  stops the run. So does a binary or translation unit on disk whose sha256 is not the one the
  artifact was built from (checked before any binary is decoded, as the plain scorer refuses a
  swapped binary), a record that does not decode (an artifact fault, never a `source_missing`
  row), and records of one function of one TU that disagree (no "last record wins").
* **Pinned digest.** Records, ids, content hashes and the header's `digest` can all be rewritten
  consistently, so nothing inside an artifact proves which artifact it is. `--truth-digest` (a
  pin, required with `--truth` on `rescore` and `report`) is checked in `Store::open`; its value
  is the `digest` recorded in `corpus/m1/README.md` next to the dataset revision, never one read
  from the artifact itself.
* **Instruction starts are persisted in format 2.** The same binary-derived
  index carries exact sorted ranges and addresses as well as the summary
  digest/count/end. Only a Store opened with an external pin can reuse it,
  after the same input hash and target checks. Rehydration checks sorted,
  disjoint ranges, unique in-range addresses, and agreement with the summary;
  deep verification rebuilds and compares the decoder result. An unpinned
  Store continues to decode the binaries. A missing index stays a truth gap,
  not a perfect mapping. Format 1 packs must be rebuilt and freshly pinned;
  evidence code changes the scorer identity as usual. No scores or corpus
  are published automatically.

## Publishing and pinning (owner step)

This repository does not publish the artifact. To pin it with the corpus:

1. Build on a machine with the M1 `truth/`, `sources/` and `binaries/` (the
   [truth workflow](../.github/workflows/truth.yml) does this on a runner with enough disk and
   uploads the result as a workflow artifact for review), then run
   `truth verify truth-m1 --manifest corpus/m1/manifest.jsonl.gz --corpus data/m1`.
2. Upload `truth-m1/` to the dataset repository beside `m1/` (for example `m1-truth/`), as a new
   dataset revision.
3. Record in `corpus/m1/README.md`: the dataset revision, the artifact's `digest`, `scorer` and
   `manifest_sha256`. Fetch and check with
   `hf download ... --include "m1-truth/**"` then `freshbench truth verify --digest <digest>`.
   Every `--truth` use takes that digest as `--truth-digest`.
4. Rebuild and re-pin whenever the scorer id changes.

## Evidence (real M1 data, 2026-12-02)

Slice: 6 builds (x86-64 gcc/clang O0 and O2, i686 gcc O2, AArch64 gcc O2), all 20 projects,
35,659 targets, binaries and sources from the pinned revision; revng outputs for two projects
(2,400 records, 1,276 scored). Machine: Apple M4 Pro, 14 cores, **heavily loaded by other
sessions** (one-minute load average 10 to 38 throughout), so wall times are inflated and noisy;
CPU time is the usable number.

* **Byte identity.** `rescore` with and without `--truth`: all 35,659 rows identical (`cmp`) in
  3 runs of the final build (sha256 `34096cf7...`). Run on the first commit's build and not
  repeated on this one (the later changes add checks and do not touch scoring): the same rows
  from main's binary (before this change) differ only in the `scorer` field, and a 113-row
  subset of the pinned sample set (the part whose files were local) is identical as well.
  `report --corpus`: unmeasured functions 33,259 without `--truth`, 0 with it.
* **Build** (`truth build`, with and without `--manifest`; first commit's build): 24 to 40 s wall,
  about 250 s CPU, peak RSS 1.4 to 1.5 GB, artifact 12 MB. `verify --manifest --corpus --digest`
  on the final build: 0 problems (every input hash equals the pinned manifest).
* **Scoring** (`rescore`, one tool, 3 alternating repetitions of the final build, which now also
  hashes every binary and TU): without the artifact 28 to 37 s wall, 282 to 299 s CPU; with it
  5.3 to 7.5 s wall, 36 to 38 s CPU. Peak RSS (first commit's build) 1.5 GB against 1.0 GB. With `FRESHBENCH_PROFILE=1` the saved time is source parse (94 s) and Joern source CFG
  (146 s) of 4,222 TUs; what remains is GED, output parse and the instruction index.
* What this does not show: M1 tool decompile time, or a speed-up of a whole sweep. The saving is
  per scoring run of one tool on the same corpus: truth is built once (about 250 CPU-s on this
  slice) and each later run saves about 245 CPU-s, so it pays for itself on the second tool.

## Evaluation CI reuse (performance roadmap #94)

After the owner publishes and deep-verifies a complete artifact, add
`corpus/<id>/truth-pack.json` in a reviewed PR. Its four fields are
`revision` (40-hex dataset commit), `subtree` (one dataset directory
component, e.g. `m1-truth`), `digest` (64-hex artifact header pin), and
`manifest_sha256` (the committed corpus manifest digest). The dataset
repository is inherited from that corpus's metadata. No pin is shipped
by this change; a missing pin preserves the existing no-truth path.

Evaluate fetches the pinned header, checks its canonical digest using
`freshbench truth show`, compares the external pin, manifest, language and
completeness, and fetches only the job's project/architecture/build packs.
Rescore opens only the (build, project) pairs of the prepared targets,
while report and truth verify retain full-artifact behavior. Selected
pack contents, record IDs, scorer, target correspondence, binary and TU
hashes are checked through the existing scoring path. A present but stale,
unavailable, malformed or mismatched pin fails the job, not a silent
fallback to rebuilding. A missing selected record also fails.

No results, pin, dataset or sweep are published here. The historical
35,659-target evidence above concerns truth-backed scoring, not this CI
download integration. Its live download overhead and runner-minute savings
need a qualified pin and an explicitly controlled before/after run.

### Production sweep sharing

The manual `sweep.yml` / `evaluate.yml` input `truth_mode=auto` stages one
project/architecture artifact per decompile evaluate dispatch, before the
tool matrix. All tools (and build/shard jobs in that dispatch) use that
artifact; boundary jobs do not need it. A reviewed complete HF pin, if
present, is preferred; otherwise the producer builds a **partial** artifact
with the exact same scorer executable as the consumers. It uses the
qualify-arch artifact assembled into the frozen corpus layout: the exact
project/architecture unit population, truth bytes, source bytes and both
binary hashes must agree with the registered manifest. No new corpus or HF
pin is produced. The generated pack is verified against that manifest; its
digest and mode are recorded in `truth-use.json` in the evaluate artifact.
A corrupt, stale, missing or incomplete input stops the job, not a fallback
or a row omission. A failure in preparation prevents the tool matrix from
running.

`truth_mode=off` explicitly uses ordinary truth construction (A/B baseline).
Both modes score the same assembled layout. The shared producer is subject
to the dispatch's parallelism cap; its setup, time and downloads must be
counted in full-sweep measurements, not just the faster scorer time. Split
and sharded dispatches can rebuild a project, so this is sharing within a
dispatch, not a claim of one build per entire sweep. No automatic official
sweep is triggered by this change.
