# RFC: a separate track for AI (LLM / neural) decompilers

Status: **proposal, not implemented.** No scoring code, adapter, registry entry or workflow
changes with this RFC. Owner approval of the Decisions section (section 10) is required before
anything is built. Facts about the repository are as of `origin/main` at `0e63c8b`
(2026-12-03). Facts about external models were read on 2026-12-03 from Hugging Face model
cards, the Hugging Face API, arXiv abstract pages, Zenodo records and the GitHub API; each is
marked where it was **not** verified ("from memory; verify"). **Nothing was run**: no model
weights or datasets were downloaded, no model was executed, and every time and cost figure in
section 8 is a paper estimate.

Related: [`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) (#95, accepted: its roster rule in
section 10 says "maintained in the last 365 days, non-LLM") and
[`rfc-multilang-corpus.md`](rfc-multilang-corpus.md) (#96, accepted except D4). Both stand
unchanged; this RFC adds a track beside them and does not reopen any of their decisions.

## Contents

1. [Summary](#1-summary)
2. [Standing rules this RFC respects](#2-standing-rules-this-rfc-respects)
3. [What every tool gets today](#3-what-every-tool-gets-today)
4. [Scope: what counts as an AI tool](#4-scope-what-counts-as-an-ai-tool)
5. [Fairness: inputs, boundaries and attribution](#5-fairness-inputs-boundaries-and-attribution)
6. [Reproducibility and pinning](#6-reproducibility-and-pinning)
7. [Contamination](#7-contamination)
8. [Metrics](#8-metrics)
9. [Compute and cost](#9-compute-and-cost)
10. [Publication](#10-publication)
11. [Precedent: DecBench's LLM decompilers](#11-precedent-decbenchs-llm-decompilers)
12. [Decisions](#12-decisions)
13. [Implementation order and what stays out](#13-implementation-order-and-what-stays-out)
14. [What was not verified](#14-what-was-not-verified)

## 1. Summary

* **The owner's two positions are kept as hard rules.** AI tools never enter the decompiler
  ranking, the boundary table or the RE tracks (#95 section 10, `policy.rs`, the gate). A
  separate track is built only on the terms below. The code already anticipates this:
  `policy.rs` says LLM results "would need their own track with its own contamination controls",
  and `ci/tools.json` entries may carry `"llm": true`, which the publication gate
  (`ci/leaderboard_gate.py`, `validate_rows` and `validate_boundaries`), the sweep planner
  (`ci/sweep_plan.py`, `tools_for`) and `policy::publishable` already refuse.
* **"Fresh" is weaker against LLMs than it sounds.** M1 was chosen to lie outside DecBench and
  the corpora decompilers are tuned on (README: this "lowers the chance ... it does not prove
  it"). It was not chosen for post-cutoff code: projects qualify by "pushed within two years",
  and `selection/candidates.json` records `pushed_at`, not creation dates. Several M1 projects
  are long-lived public code (from memory; verify: openbox, simavr, monkey, conserver), so
  most M1 functions existed on GitHub before every open decompilation model's release. The
  contamination advantage is real only for functions whose body first appeared after a
  model's release. Section 7 proposes measuring exactly that, per row, from the pinned
  upstream history, and reporting every number split by it.
* **The line-mapping rule blocks the track as the scorer stands.** An output without a line
  that maps to an instruction of the function is `Unscored` / `no_line_mappings` and `fail` on
  every metric (`dataset.rs`, the `mapped_lines == 0` branch; `rows.rs` status table). A model
  that prints C from text has no honest line mappings, and an adapter may not derive them
  (`adapters/AGENTS.md`). So an AI track needs its own scoring profile with that one gate
  lifted and the types metric dropped, in its own hash domain like the per-language ids of
  #96 (section 8.3, D10).
* **Inputs stay equal.** Every decompiler gets the stripped binary, the ELF base and the start
  addresses of the selected functions, nothing else (`adapters.rs` module docs,
  `adapters/README.md`). An end-to-end model also needs the function's instruction range.
  Recommendation: the range comes from the **boundary-track output of a named, registered,
  non-LLM tool**, disassembled by one pinned open disassembler, and the row is labelled with
  both (D3). Truth ends (DWARF, symbols) are never given.
* **A refiner's score is never the model's alone.** It is "model M on base tool B@version",
  shown next to B's own row on the same functions (D4).
* **Pin everything that can be pinned; exclude what cannot.** Weights by sha256, tokenizer,
  quantization file and its recipe, verbatim upstream prompt template, greedy decoding,
  token limits, seed, inference engine build. Hosted APIs and agentic CLIs cannot be pinned
  and send corpus code to a third party; recommend excluding them from every table (D7).
* **Cost decides the scope.** On the 4-vCPU CPU runners, a 6.7B model is estimated (not run)
  at about 100-275 s per function at 4-bit and about 150-400 s at 8-bit; the 910-row sample set
  is tens of runner-hours, the full C set (214,650 rows per tool) is thousands to tens of
  thousands. Recommend the **sample set only**, x86-64 rows first (228 rows) because the only
  maintained open end-to-end model family declares Linux x86-64 only (D11).
* **Publication** is a section of its own like `/sample/` (`/ai/`), unranked, alphabetical, with
  GED never shown without recompile and recovery precision for the same rows; no composite
  (D9, D12).

## 2. Standing rules this RFC respects

| rule | where it lives | how the RFC honours it |
|---|---|---|
| LLM-based decompilers are not ranked | root `AGENTS.md`, README "Publication", `policy.rs`, `leaderboard_gate.py`, #95 section 10 | AI tools carry `"llm": true`; the existing refusals stay as they are; the AI track is a separate page with its own gate (section 10). |
| Static only; no corpus binary is executed; differential execution was rejected by the owner | root `AGENTS.md`, README "Static only" | No metric runs anything. Model inference reads text and writes text; nothing built from an output is executed. Recompilation compiles and compares instructions, as today. |
| No fixups | README "No fixups", `adapters/AGENTS.md` | Output is scored exactly as printed. An adapter translates; it does not repair, truncate, re-prompt on failure or post-process model output. |
| No favouritism | root `AGENTS.md` "Independence" | Same inputs as other tools (section 5); verbatim upstream prompts; no prompt engineering or tuning by FreshBench; the AI adapters are reviewed by someone other than the Fission maintainers (#95 D15 applies by analogy, D15 here). |
| One scorer id per table | `load_table`, `leaderboard_gate.py` (`expected one scorer ID`) | The AI table has its own scorer id; reference rows for conventional tools in it are rescored by the same profile (section 8.3). |
| Honest dedup | README "Deduplicated views", `clones.rs`, #96 rule 2 | AI rows are deduplicated exactly as other rows; the sample set already sets renamed-clone copies aside. |
| Missing, crash, timeout, unsupported stay distinguishable | root `AGENTS.md` "Evaluation population" | Context overflow, token-limit truncation and timeouts are named failure kinds (section 6.4), never dropped. |
| Partial evaluations are reported as partial | root `AGENTS.md` | The track is scoped to a fixed subset (sample set) and says so on every page. |

## 3. What every tool gets today

Read from `crates/freshbench/src/adapters.rs`, `adapters/README.md`, `adapters/AGENTS.md`,
`.github/workflows/evaluate.yml` and `ci/tools.json`:

| question | answer today | where |
|---|---|---|
| What binary does a tool see? | The **stripped** copy only (`stripped/` in the dataset). The unstripped binary, DWARF, symbols and sources are for grading. | README "Stripped input only"; `adapters.rs` module docs: "Every tool sees only the stripped binary and the list of function start addresses". |
| Does FreshBench give function addresses? | **Decompile mode: yes, starts only** (`--addresses`, one ELF virtual address per line, `address \| 1` for Thumb) plus `--elf-base`. No ends, no sizes, no names. **Boundary track and RE tracks: no addresses at all** (`--list-functions`). | `adapters/README.md`; `adapters.rs` `decompile_binary_until` and the list-mode runner. |
| Who chooses which functions are decompiled? | FreshBench's corpus selection: up to 300 functions per (project, build) in sha256(`project/source/name`) order (`corpus/m1/README.md`); the sample set picks about 20 of them per binary by the `m1-sample-v1` rule (`sample.rs`). No tool output is read. | `truth/<build>/<project>/targets.json`, `corpus/m1/sample.jsonl`. |
| Where do the starts come from? | The grading truth (the selected functions' entries). Every tool gets the same list, "as any user who knows a function's address would give it"; an adapter may create a function at a given start (Ghidra, angr), nothing more. | `adapters/README.md`. |
| Limits | Per function 300 s, per binary 1,800 s (defaults of `decompile`, `main.rs`), a binary's total budget 2 x 1,800 s (`BINARY_BUDGET_FACTOR`), the CI job's own deadline 290 min of a 350-min job; memory cap 14 GB on a 4-vCPU / 16 GB runner (`ci/capped.sh`). | `main.rs`, `adapters.rs`, `evaluate.yml`. |
| Failure statuses | Tool's: `no_output`, `no_line_mappings`, `output_unparsable`, `output_has_no_function`, timeout, crash, `oom` → `fail`. FreshBench's: `no_instruction_index`, `scorer_panic`, `job_deadline` (#99) → `infrastructure_error`. Truth gap: `source_missing` → `not_measured`. | `rows.rs` status table, `taxonomy.rs` `failure_kind`, `dataset.rs`. |
| Function chosen in the output | "the function with the source's name, else the only function defined in the output". | README "No fixups". |
| Concurrency | One cap of 40 concurrent evaluate jobs across a sweep (`TOTAL_PARALLEL = 40`). | `ci/sweep_plan.py`. |

The sample set (`corpus/m1/sample.jsonl`, rule `m1-sample-v1`): 910 rows, 786 distinct
functions (784 after clone dedup), 48 binaries (one per build), 18 projects. Rows per
architecture: x86-64 228 (12 binaries; gcc 117, clang 111), i686 231, AArch64 226, ARMv7 225.
Rows per size band: straight-line 96, 3-5 192, 6-20 288, 21-50 192, 51-100 88, >100 54
(counted from the checked-in file). It over-weights large functions relative to M1 (README
"Biases"), which matters for token budgets (section 9).

## 4. Scope: what counts as an AI tool

An **AI tool** is any tool whose printed output for a function is produced or rewritten by a
trained neural model (a language model or any other learned generator). It is registered with
`"llm": true` and never appears outside the AI track. A conventional decompiler with a small
learned component (for example a learned type or name suggester whose output reaches the C)
is also an AI tool for this purpose; a tool that only uses learned models for internal
heuristics that do not print text (none known in `ci/tools.json`) is a judgement call for
the owner (D1).

### 4.1 Classes

| class | input | output | examples (state read 2026-12-03) |
|---|---|---|---|
| **E. End-to-end** | disassembly of one function | C | LLM4Decompile-End |
| **R. Refiner** | another decompiler's output for the function | C | LLM4Decompile-Ref (Ghidra), DeGPT (hosted GPT), SK2Decompile (IDA pseudo-code) |
| **N. Name/type recovery** | a decompiler's output, sometimes with context | names and types for that output | ReSym, GenNm, Idioms (joint code + types) |
| **H. Hosted general models** | anything | anything | GPT, Claude, Gemini through an API; agentic CLIs (Codex, Claude Code, Kimi Code) |

### 4.2 Models, as checked

| model | class | sizes / base | license | input format | state | verified from |
|---|---|---|---|---|---|---|
| LLM4Decompile-End v1.5 (`LLM4Binary/llm4decompile-{1.3b,6.7b}-v1.5`) | E | 1.3B, 6.7B (33B in the table, no repository found in the org listing); 6.7B `config.json` `_name_or_path` is `deepseek-ai/deepseek-coder-6.7b-base`, `LlamaForCausalLM`, bf16, `max_position_embeddings` 8192 | card metadata `mit`; the repository's `LICENSE` file is the **DeepSeek License Agreement** v1.0 with an Attachment A of use restrictions | `objdump -d` of one function compiled with `gcc -O{0..3}`; extracted from the `<func0>:` label to the next blank line, bytes column and comments stripped. Template: `"# This is the assembly code:\n" + asm + "\n# What is the source code?\n"`. Trained at 4,096 tokens on 15B tokens; example `max_new_tokens=4000`; no sampling settings given | uploaded 2024-05-10; 6.7B last modified 2024-06-20 (commit `618bfcc`); three safetensors shards of 4.94 + 4.95 + 3.59 GB with LFS sha256 (first shard `3b19e7a9...`); no GGUF in the repository | HF card, `config.json`, `LICENSE`, HF API |
| LLM4Decompile-Ref v2 (`...-{1.3b,6.7b,22b}-v2`, `9b-v2`) | R | 1.3B, 6.7B, 9B (card of the GitHub repository: from Yi-Coder-9B), 22B | card `mit`; base-model licences not checked per size (from memory; verify: 6.7B from DeepSeek-Coder, 9B from Yi-Coder, Apache-2.0) | **Ghidra 11.0.3** headless pseudo-code of one function (`func0`), comments removed, same template text; trained on 2B tokens at 4,096; example `max_new_tokens=2048`; the `decompile.py` helper the card cites is not on the card | uploaded 2024-06-18 to 2024-09-23 | HF cards, HF API, GitHub README |
| LLM4Decompile v1.6 (`...-{1.3b,6.7b}-v1.6`) | E (presumed) | 1.3B, 6.7B | card `mit` | **not stated**: the card says only "trained on 10% of Decompile-Bench"; no template, no input format | uploaded 2025-05-21 / 2025-06-29 | HF card |
| SK2Decompile (`sk2decompile-{struct,ident}-6.7b`) | R + N | 6.7B, two phases | card `mit` | **IDA** pseudo-code (or dogbolt.org output), normalised by `normalize_pseudo.py`; no template on the card | uploaded 2025-10-02 | HF card |
| LLM4Decompile repository (`albertan017/LLM4Decompile`) | | | MIT (GitHub API) | the README: "Linux x86_64 binaries only", GCC O0-O3 | last commit **2026-02-12** (inside 365 days) | GitHub API, README |
| DeGPT (NDSS 2024; `PeiweiHu/DeGPT`) | R | hosted OpenAI-style API (third-party slides say GPT-3.5/GPT-4; not verified) | **no licence detected** by the GitHub API | Ghidra (and IDA) output | last commit 2024-09-08 (fails the 365-day rule) | NDSS page, GitHub API |
| ReSym (CCS 2024; `lt-asset/resym`) | N | two fine-tuned models, VarDecoder and FieldDecoder, 4.8 GB zip each on Zenodo 13923982 (CC BY 4.0); base model not stated on the pages read (from memory; verify: StarCoder family) | repository BSD-3-Clause | decompiled code of a stripped binary (from memory; verify: IDA Pro Hex-Rays) | last commit 2025-04-10 (fails the 365-day rule) | GitHub page and API, Zenodo |
| GenNm (arXiv 2306.02546, v4 2024-12-09) | N | CodeGemma-2B, CodeLlama-7B, CodeLlama-34B | not stated | decompiled functions (decompiler not named on the abstract page) | no public model or code release found (GitHub search returned nothing) | arXiv abstract |
| Idioms (arXiv 2502.04536; NDSS 2026 per the NDSS site) | N + R (code and user-defined types) | fine-tunes of CodeQwen2.5 0.5B, LLM4Decompile 1.3B, CodeGemma 2B and 7B, CodeLlama 7B; QLoRA above 1B | repository `squaresLab/idioms`: **no licence detected**; Zenodo data record shows no licence | **Hex-Rays** output; the main variant adds callers and callees as context (up to 3,072 input tokens) | weights in `models.tar` (10.1 GB) on Zenodo 15683630; last commit 2025-12-03 (exactly 365 days on 2026-12-03) | arXiv HTML, Zenodo, GitHub API |

Consequences for FreshBench:

* **Only one family can run as published on FreshBench's tools today: LLM4Decompile.** End v1.5
  takes disassembly (any disassembler can produce it); Ref v2 takes Ghidra output, and Ghidra
  is registered (pinned at **12.2**, `ci/pins.env`), though not at the 11.0.3 the model was
  trained on. Everything else needs IDA Pro (SK2Decompile, ReSym and Idioms as trained),
  which #95 10.1 found unregistrable, or a hosted API (DeGPT), or has no release (GenNm) or no
  template (v1.6).
* **Name/type models have no metric here.** FreshBench has no identifier-name metric, and the
  types metric reads `variables` evidence keyed by ABI position and stack slot from the tool
  that printed the code (`adapters/README.md`). A name model's output is keyed to its base
  decompiler's variables; turning it into evidence is new adapter analysis. Recommend
  deferring class N until a separate metric RFC exists (D2).
* **Licence.** "MIT" on the 6.7B v1.5 card and the DeepSeek License in the same repository
  disagree; the effective terms (use restrictions, attribution) for running and publishing
  numbers need owner review before registration (D14).

### 4.3 Hosted models (class H)

A hosted model (GPT, Claude, Gemini, or an agentic CLI on top of one) is a separate question
because nothing about it can be pinned (section 6.5) and because using it sends corpus code to
a third party (section 6.6). DecBench's experience with exactly these tools is in section 11.

## 5. Fairness: inputs, boundaries and attribution

### 5.1 Same inputs as every tool

An AI tool gets what a conventional decompiler gets: the stripped binary, `--elf-base` and the
starts of the requested functions, through the same adapter contract (`run --binary
--addresses --elf-base --out`, one JSON line per address). It does not get:

* the unstripped binary, DWARF, symbols, the source, the function's name, its end or size;
* the **file name or path of the binary**. Conventional decompilers see the path, and it does
  not help them. M1 binary names carry project names (sample rows include
  `tests__omaq_test` of `HANCORE-linux__OmaQ`), and DecBench showed an agent identifying the
  program from its name (section 11). The adapter hands the model text it built from the
  binary's contents only, never a path, a file name, a project or build label;
* any web or tool access during inference (no agent loop; section 6.5).

### 5.2 Where a model's function boundaries and disassembly may come from

An end-to-end model needs the instructions of one function. FreshBench gives a start and no
end. Options:

| option | what it means | verdict |
|---|---|---|
| (a) truth end (DWARF `high_pc`, `STT_FUNC` size) | the grader's answer | **rejected**: ground truth others do not get |
| (b) the next requested start | the next address in `--addresses` | **rejected**: it is not an analysis (adapters add no analysis), and the requested list is a subset of the functions, so the range would swallow unrequested neighbours |
| (c) the model's own published pipeline | LLM4Decompile's pipeline cuts `objdump -d` at the `<func0>:` label, i.e. it needs **symbols** | **cannot run as published** on a stripped binary; any adaptation is FreshBench's own analysis |
| (d) one fixed open disassembler and boundary method, applied identically to every AI tool | e.g. a linear sweep from the start to the end found by one method, for every model alike | acceptable only if the boundary method is an existing measured tool's (option e); a new FreshBench boundary heuristic would be a second, unmeasured analysis |
| (e) **the boundary track's own output of a named tool** | the end of the function that starts at the requested address in tool B's `--list-functions` output for the same stripped binary (`found/*.jsonl` is stored, #104), then one pinned disassembler (`llvm-objdump` from the pinned build image, or the same tool's own listing) over `[start, end)` | **recommended**. B is a registered, non-LLM tool whose boundary accuracy is already measured and published; the AI row is labelled "on B@version boundaries"; if B has no function at that start or reports `end: null`, the row is the pipeline's `fail` with its own category (`no_base_boundary`) |

Recommendation (D3): (e), with B fixed per AI tool in its registry entry before any result,
the disassembler pinned, and the cleaning rules (dropping the byte column, comments) taken
verbatim from the model's published pipeline. The choice of B is not neutral (a better
boundary tool helps the model), which is why it is part of the label and fixed in advance.
A sensible default is Ghidra list mode (`FreshBenchFunctions.java`), since the Ref models use
Ghidra anyway and one base keeps the two classes comparable.

### 5.3 Refiners: "model on top of base tool", never the model alone

A refiner's output depends on its base tool's output. Rules (D4):

* The row's tool name is the pair: `llm4decompile-ref-6.7b-v2 on ghidra 12.2 sha256:...`. The
  base tool's pinned version string (from its `ci/tools.json` `version` template) is part of
  the AI tool's version and of its reuse key.
* The base output is the **stored output of the base tool's own run** (the sweep's `eval-*`
  artifact or `sample run` result the base row was scored from, named in provenance), not a new
  run with other settings. The refiner sees exactly the text that was scored as B's row.
* The table shows B's own row on the same functions next to "M on B" and the per-row change,
  scored by the same profile (section 8.3). A reader sees what the model added, not a number
  that silently includes B's work.
* B failed on a function: the pipeline has nothing to refine. The row is `fail` with the
  category `base_failed` and B's own failure kind, kept in the denominator; it is never
  `not_applicable`, because that would let a refiner shed the base tool's hard rows.
* Distribution shift is disclosed, not corrected: LLM4Decompile-Ref was trained on Ghidra
  11.0.3 headless output; FreshBench's Ghidra is 12.2 rendered by the FreshBench adapter's
  token printer.

### 5.4 One model, many tracks: no double counting

A model registered once on two bases (for example Ref on Ghidra and Ref on ghidra-rs) is two
rows, each labelled; nothing sums or averages them. A model counted in the AI track is never
counted again in any decompiler or RE table.

## 6. Reproducibility and pinning

### 6.1 What is pinned (registry and `ci/pins.env`)

Each AI tool's registry entry carries `"llm": true` and an `ai` block whose every value is part
of its version string and of its reuse key (`reuse.rs` keys on tool, version, adapter and
environment already):

| item | how it is pinned |
|---|---|
| weights | Hugging Face repository and **commit** (for example `618bfccdc6166ac2d7648f3554033844724c1e89`), plus the sha256 of every weight file (the Hub's LFS sha256) |
| tokenizer | `tokenizer.json`, `tokenizer_config.json`, `special_tokens_map.json` sha256 at the same commit |
| quantization | the converted file's sha256, the converter's version or commit and command line; a file FreshBench converts is FreshBench's artifact and its recipe is published; a third party's GGUF is used only if its sha256 and source commit are recorded |
| prompt | the model's **published template, verbatim**, stored in the adapter; no system prompt or wording of FreshBench's own; a model with no published template is not registrable |
| decoding | greedy (temperature 0 / top-k 1), no repetition penalty unless the upstream example uses one, `max_new_tokens`, context length, stop strings (EOS; the upstream example's slicing) |
| seed | fixed; recorded even under greedy decoding |
| engine | one inference engine at a pinned release built from a pinned source hash (llama.cpp-class for CPU), its build flags, thread count |
| input recipe | the boundary tool B and its version, the disassembler and version, the cleaning rules (5.2) |
| limits | per-function and per-binary time limits, memory cap (6.4) |

### 6.2 Quantization

A 6.7B model in bf16 is 13.5 GB of weights (the three shards above), which does not fit the
14 GB memory cap with a context's KV cache added. On these runners a 6.7B model must be
quantized; a 1.3B model fits in bf16. Quantization changes the model: the measured subject is
"model + quantization file", named in the table. Options (D6): one fixed format for every
model (8-bit, closest to the weights; arithmetic: about 7 GB for 6.7B), per-model best, or 4-bit
everywhere for cost. The difference between 8-bit and 16-bit output quality for code models is
from memory, not measured here.

### 6.3 Determinism on CPU

Greedy decoding with one engine build, one thread count and one batch size is expected to be
repeatable on one CPU model. It is **not** guaranteed across CPU models or SIMD paths: float
reductions in a different order can flip an argmax at a near-tie and change the rest of the
output (from knowledge of llama.cpp-class engines; not run). GitHub's runner fleet is not one
CPU model by contract. FreshBench's determinism rule covers rows given an output ("identical
inputs give byte-identical rows"), which stays true; the tool's output may vary, like any
tool's. Proposal:

* record the CPU model string and SIMD level in the job's environment (`tool-env.txt`), which
  is already part of the reuse key, so outputs from different CPUs are not silently mixed;
* a fixed **repeatability check**: the same 20 functions decoded twice on one runner and once on
  a second runner; publish the share of byte-identical outputs next to the table. Not run.

### 6.4 Limits, truncation and statuses

| situation | status | failure kind |
|---|---|---|
| input longer than the context minus `max_new_tokens` | `fail` (the tool's: it cannot take the function) | `context_overflow` (new name, same `fail`) |
| generation stopped at `max_new_tokens` before EOS | output kept and scored as printed; usually `output_unparsable` or `output_has_no_function` → `fail` | `truncated` recorded beside the parse outcome |
| per-function or per-binary limit hit | `fail` | `timeout` |
| killed at the memory cap | `fail` if the binary ran alone (`reuse.rs` rules) | `oom` |
| the CI job's own deadline (#99) | `infrastructure_error`, refused by the gate | `job_deadline` |
| base tool failed (refiner) or no base boundary (end-to-end) | `fail` | `base_failed`, `no_base_boundary` |

The adapter never retries with a shorter input, a different prompt or sampling: a retry loop
is a fixup. Today's per-function limit (300 s) is tight for a 6.7B model on four vCPUs
(section 9); either the AI track declares its own limits before any result (D12) or it uses the
same limits and reports the timeouts.

### 6.5 Hosted APIs and agentic CLIs cannot be pinned

A hosted model's weights, system prompt, sampling and serving stack change without notice; a
model name is a label, not a hash. Agentic CLIs add the CLI's own version, its default tools
and its reasoning-effort settings (section 11: DecBench recorded the CLI version but installed
the CLIs unversioned and inherited effort settings from the host). FreshBench's rule is that
anyone can rerun a pinned tool; a hosted run cannot be rerun. Options in D7.

### 6.6 Sending corpus code to a third party

M1's sources and binaries are already public on Hugging Face, so licence is not the main
issue (GPL binaries ship with their sources already). Two other things are:

* **Contamination of FreshBench itself.** Disassembly or pseudo-code of every sample function,
  sent to a provider, may enter that provider's training data under its terms, which makes the
  corpus less fresh for the next model. That is the one asset this track depends on.
* **Data-handling terms** (retention, training on inputs, region) differ per provider and plan,
  and would have to be read and recorded per run. Not checked here.

## 7. Contamination

### 7.1 What "fresh" means for M1, and what it does not

M1 excludes DecBench's functions by fingerprint and picks projects pushed within two years
with 50-3000 stars (`selection/AGENTS.md`). That keeps it out of the corpora **decompilers**
are tuned on. It does not keep it out of **LLM pretraining**, which takes public GitHub
broadly: a project pushed in 2026 can hold code written in 2010. `selection/candidates.json`
(snapshot 2026-11-22) has `pushed_at` per repository but no creation date, and nothing in the
repository records when a function first appeared.

The decision that makes the track meaningful is therefore to measure contamination per row,
not to assume freshness.

### 7.2 Per-model record

Every AI tool's entry states, from its card or paper:

* base model and its stated training-data cutoff, if any;
* fine-tuning datasets and their stated collection dates, if any;
* the **first upload date** of the pinned weights' commit on the Hub (an upper bound on any
  cutoff: the model cannot have trained on what was published after its weights existed).
  Verified dates: End v1.5 2024-05-10, Ref v2 2024-06-18 (9B 2024-09-23), v1.6 2025-05-21 /
  2025-06-29, SK2Decompile 2025-10-02. Stated cutoffs: none found on the cards read. From
  memory; verify: DeepSeek-Coder's pretraining data was collected in early 2023.
* For refiners, the **base tool's view is inherited**: the refiner sees whatever the base tool
  printed (strings, constants, recovered names from dynamic symbols), so contamination signals
  are reported for the pair.

### 7.3 Per-row first-appearance date (proposal; not built)

For each M1 source function, the date at which its **current body** (the exact-token
fingerprint `clones.rs` already computes) first appeared in the project's public history,
found by walking the upstream repository's history back from the pinned commit. This is truth
data built from the pinned `repo@commit` list (`selection/m1/m1.json`); it reads git history
and source text only, executes nothing, and lives in a non-scoring file. Limits to state: a
body copied from another project earlier is older than its first commit here (clone
detection across projects is out of scope); history can be rewritten; a body changed by
whitespace keeps its fingerprint.

Each AI row is then in one of two strata for its model:

* **post-release**: the body first appeared after the model's first upload date. The model
  cannot have trained on it.
* **possibly seen**: everything else.

Every AI metric is reported for both strata, with n and the 95% interval (`intervals.rs`). The
post-release stratum will be small for 2024 models on M1 (not counted here); a small n is
reported as small, never padded. A model released after M1's own first public dataset revision
may have trained on M1 itself, sources included: every row is "possibly seen" for it.

### 7.4 A static recall indicator (proposal)

Two signals that need no execution and no tool-specific parsing:

* **True-name printed**: the output defines the function under its real source name although
  the stripped binary has no symbol of that name (neither `.dynsym` nor exported). The scorer's
  function-choice rule already finds it. A stripped static function cannot have its name
  recovered from the binary; printing it is recall.
* **Comment or identifier echo**: the output contains a source comment, or a local identifier
  set, that appears verbatim in the source function and nowhere in the stripped binary's
  strings. A count per row, reported, not scored.

Neither proves contamination and neither proves its absence (section 11: one agent identified a
project from raw assembly in three tool calls); they are shown so a reader can judge.

## 8. Metrics

### 8.1 What applies

| metric | applies to AI rows? | why |
|---|---|---|
| GED (FreshBench CFG) | yes | reads the C as printed |
| Joern GED | yes | same |
| strict | yes | GED 0 from output parsed without error recovery |
| recompile | yes, as is | compiles the output as printed with the binary's flags and compares instructions with every constant, displacement and register (`recompile.rs`); the strongest static check against fluent but wrong output that FreshBench has |
| recovery (constants, strings, imported calls, member accesses) | yes | recall and precision against the source (`recovery.rs`); **precision** catches invented constants and calls |
| types | **no** | types are scored only from the tool's `variables` evidence by ABI position and stack slot, never from C text (README, `adapters/AGENTS.md`). A model has no such evidence; reading types from its C would be the text-derived scoring FreshBench forbids. The column is omitted for the AI table with that sentence, not shown as 0 % |
| line mappings | **not available** | a model has no instruction provenance per line; see 8.3 |
| call sites (`freshbench callsites`) | yes, as a CLI check | calls printed vs direct calls in the binary; not in rows today, so not in the table |
| identifier names | no metric exists | class N waits for its own metric RFC |

### 8.2 GED alone is not allowed

GED is structural: it sees graph shape, not semantics (README "Not measured: correctness"). An
LLM is the worst case for that blind spot: it can print fluent C whose shape matches the source
because it recalls the source, or a plausible shape with wrong conditions, constants and
calls. Rules (D9):

* GED (mean, median, perfect) is never shown without, on the same rows: the **recompile** pass
  rate, the **strict** rate, and **recovery precision** (constants and calls the source does not
  have).
* No composite and no Union-style headline for the AI table: a Union counts a row perfect if
  any metric is, so one recalled structure would carry the row.
* Differential execution stays out; it was rejected by the owner and nothing here depends on
  it. The recompile byte match is the static stand-in, with its existing caveat that a byte
  match is not proof of correctness.

### 8.3 The line-mapping gate and the scorer id

Today `dataset.rs` marks an output with no mapped line `Unscored` / `no_line_mappings`, and
`rows.rs` maps that to `fail` on every metric. The gate also ties an output to the binary: the
mapped addresses must be instruction starts inside the function. An AI output has no mappings;
under today's rule every AI row would be `fail` and the track would be empty.

Options (D10):

* (a) **An AI scoring profile in its own hash domain**, like `LANG_SCORING` (#96, now in
  `scoring_files.rs`): the AI table's scorer id hashes the core plus an `AI_SCORING` file list.
  The profile skips the line-mapping gate, records `evidence: null`, and drops types. Reaching
  the post-gate scoring step from a new module needs one refactor of `dataset.rs` (a SCORING
  file), which moves the C id **once**. `ci/leaderboard_runs.json` is still `[]`, so no
  published table carries an id yet and the one-time move costs no rescore, the same argument
  #96 D14 made for the language seam. After that, AI changes move only the AI id.
* (b) A flag inside `dataset.rs`: every later AI change moves the C id. Rejected.
* (c) Keep the gate: AI rows are all `fail`. Honest but pointless.

Recommend (a). One scorer id per table then holds: every row in the AI table, **including the
reference rows of conventional tools** shown beside an AI row (B's row for a refiner), is
rescored from stored outputs by the AI profile, as `sample run --others` rescores other tools
today. A conventional tool's AI-profile row differs from its decompiler-table row only where the
gate or types would have mattered; the page says so.

## 9. Compute and cost

### 9.1 Constraints

* Sweeps run only on GitHub-hosted `ubuntu-24.04` runners: 4 vCPU, 16 GB, CPU only
  (`evaluate.yml`), memory cap 14 GB, 290 minutes of tool time per job.
* The concurrency cap stays 40 jobs (`TOTAL_PARALLEL`); no larger, self-hosted or GPU
  runners for sweeps.
* Azure VMs are CPU (`D4as_v4`, 4 vCPU), with a small student budget of about 24 VM-hours.
* No model weights or datasets were downloaded for this RFC. **Everything below is a paper
  estimate and was not run.**

### 9.2 Published CPU throughput

The one published, like-for-like set of numbers found: `llama-bench` of llama 7B Q4_0 at 4
threads, llama.cpp build `e3af5563` (mgroeber.de, "Benchmarking llama.cpp on legacy hardware",
read 2026-12-03):

| CPU (4 threads) | prompt processing pp512 (tokens/s) | generation tg128 (tokens/s) |
|---|---:|---:|
| Intel Core i7-8550U (laptop, 2017) | 13.40 | 5.64 |
| AMD Ryzen AI 7 350 (laptop, 2025) | 31.37 | 10.49 |
| Intel Core i5-3470T / i7-2640M (2011-2013) | 2.0-2.3 | 1.9-2.5 |

The runner and the Azure VM are server parts whose 4 vCPUs are 2 physical cores with SMT (from
memory; verify: GitHub's public Linux runners are AMD EPYC 7763 based, `D4as_v4` is AMD EPYC
7452). The estimate below assumes **pp 10-30 and tg 4-10 tokens/s for a 6.7B model at 4-bit**,
the middle of the table. Assumptions on scaling (arithmetic, not measured): generation is
memory-bandwidth bound, so 8-bit (about 7 GB) generates at roughly 60 % of 4-bit's rate (about
3.8 GB); a 1.3B model runs about five times faster than 6.7B.

### 9.3 Tokens per function

Not measured on M1. Assumptions: an end-to-end input is the cleaned `objdump` text of one
function at roughly 8-12 tokens per instruction, so a function of a few hundred instructions is
1-3 K tokens; the reply is 300-1,000 tokens of C. Central case used below: **1,500 tokens in,
500 tokens out**. The sample set's large bands (51-100 nodes: 88 rows; >100 nodes: 54 rows) are
likely to exceed the 4,096-token training context, which makes them `context_overflow` or
`truncated` failures. A Ref input (Ghidra pseudo-C) is of the same order.

### 9.4 Per function

| model, format | prefill 1,500 tokens | generate 500 tokens | per function |
|---|---:|---:|---:|
| 6.7B, 4-bit | 50-150 s | 50-125 s | **100-275 s** |
| 6.7B, 8-bit | 60-180 s | 85-210 s | **150-400 s** |
| 1.3B, 8-bit or bf16 | 10-30 s | 12-33 s | **22-63 s** |
| worst case 6.7B 4-bit: 4,096 in, 2,048 out | 135-410 s | 205-510 s | **6-15 min** |

Plus a model load per process (seconds to tens of seconds from local disk; not measured) and a
download of 1.4-7 GB of weights per job unless cached; the weights download is the same order as
the existing `ghidra` and `revng` distributions.

### 9.5 Totals, in runner-hours (one model process per 4-vCPU runner)

| rows | 6.7B 4-bit | 6.7B 8-bit | 1.3B |
|---|---:|---:|---:|
| sample set, x86-64 rows (228) | 6.3-17.4 h | 9.5-25 h | 1.4-4.0 h |
| sample set (910) | 25-70 h | 38-101 h | 5.6-16 h |
| full C set, **214,650 rows** per tool (the figure given for this RFC; the gate's M1 target count is 285,875, so multiply by 1.33 for that) | 5,960-16,400 h | 8,940-23,850 h | 1,310-3,760 h |

At the full cap of 40 concurrent jobs and nothing else running, the full C set at 6.7B 4-bit is
149-410 hours of wall time (6-17 days) **per model**; at 1.3B, 33-94 hours. The Azure budget of
24 VM-hours covers about 310-860 functions at 6.7B 4-bit, or 1,370-3,900 at 1.3B. For a refiner
add the base tool's cost, which is zero when its stored sweep outputs are reused (5.3).

GitHub-hosted minutes on a public repository cost no money (from memory; verify) but the
runner-hours occupy the shared cap of 40 that every sweep uses. A hosted model costs money per
call; DecBench's measured numbers are in section 11.

### 9.6 Scope that follows

Full M1 per model is out of reach on CPU runners and is not proposed. The sample set fits:
the x86-64 rows (12 binaries, about 19 rows each) are 12 jobs of 0.5-2 hours each at 6.7B,
well inside the 290-minute job deadline even at the slow end, and could share the cap with no
sweep running. Recommend (D11): **sample-set x86-64 rows first**, because LLM4Decompile declares
"Linux x86_64 binaries only"; the full 910 only for a model that declares all four
architectures; never M1-wide. The first implementation step replaces this section's estimates
with a measured calibration (20 functions, one runner, one model) before any sample-set run.

## 10. Publication

* **A section of its own, `/ai/`**, built like `/sample/`: a manually dispatched workflow, no
  schedule, no pull-request trigger; the page is copied into official deploys the way
  `ci/fetch_sample_section.py` copies `/sample/`, with the same checks on workflow, branch,
  event and artifact contents. Headed "AI decompilers (sample set: N rows, M distinct
  functions): not a ranking".
* **Never mixed into the decompiler ranking**, its Pareto chart, the dedup view, the boundary
  table or the RE track tables. Tools are listed alphabetically. A tool whose class is R is
  listed as "M on B", next to B's own row.
* **Gate rules that already apply, unchanged:** `"llm": true` tools are refused by
  `validate_rows` ("LLM tool in M1 ranking"), `validate_boundaries` and
  `policy::publishable`, and skipped by `sweep_plan.tools_for`; sample data is refused by
  `refuse_sample` and by `freshbench report`. The AI page is produced from sample-marked results,
  so the leaderboard path cannot pick it up by accident.
* **Checks the AI page needs (new, in its own gate):**
  * one scorer id across all its rows, the AI profile's (8.3);
  * every AI tool registered with `"llm": true`, its `ai` pins present, and every weight file's
    sha256 equal to the pin in its provenance;
  * provenance present for every job, including the base tool's run for refiners
    (`validate_provenance_present`, `require_one_sweep` for the base outputs);
  * the maintained rule (D14), applied to the model's upstream repository;
  * PARTIAL when any declared (tool, architecture) cell is missing, as `/sample/` does;
  * the contamination strata (7.3) and the recall indicators (7.4) present, or the page says
    they were not computed;
  * GED columns present only with the recompile, strict and recovery-precision columns (8.2);
  * no `infrastructure_error` rows.
* Hosted or agentic results, if the owner chooses D7(b), go to an appendix on that page headed
  "not reproducible, not comparable", with no table shared with pinned models.

## 11. Precedent: DecBench's LLM decompilers

DecBench (`Noelo-Lab/decbench`), whose metric design FreshBench follows, ran LLM decompilers in
2026. Read on 2026-12-03 from the pull requests and issues below (text, plus the diff of PR 25
for the pinning details); quoted numbers are theirs and were not reproduced. References of the
form `DB#N` in this section are DecBench's own pull requests and issues, not FreshBench's.

| item | what DecBench did |
|---|---|
| tools (DB#25, DB#29) | Codex CLI (`gpt-5.6-sol`), Claude Code (`claude-opus-4-8`), Kimi Code CLI (`kimi-code/k3`) driven as "manual decompilers": one agent call per function, one shared prompt that bans decompilers and allows `objdump`, `readelf`, `nm`, `strings`, `xxd`, `file`, `size`, `c++filt`. The agent received the whole stripped binary, the function's address and a short disassembly hint, and could run those tools and a compiler. |
| pinning | The model name is part of the version label and the CLI's `--version` is recorded (DB#29: "kimi-code/k3 (0.29.0)"). Not pinned: the container installs `@openai/codex @anthropic-ai/claude-code` without versions on a tag-pinned `node:22-bookworm-slim`; authentication is the host's login; DB#29's smoke test found the reasoning effort ("thinkingEffort: high") inherited from the host's config; the hosted weights cannot be pinned. Limits: 900 s per function, at most 8 functions per binary. |
| scope and placement | Run on the 250-function sample set only, for cost (DB#25). Shown **only on the sample-set view, in the same table as the conventional decompilers** (`sample_set_only`), where DB#25 reported Codex leading ("Union 54 %"; "only backend with perfect recompiles"). |
| anonymization (DB#26, DB#27) | The first Codex run saw the binary's real file name and the agents used `strings` to identify the program, "letting an LLM recall the original source from memory". All of it was discarded and both agents were re-run with the binary as `target.bin`, the function as `sub_<addr>`, and the agents' decompiler skills removed; traces were kept for audit. Results after the redo: Codex 243/250 covered, byte match 51.3 %; Claude Code 240/250, 47.0 %. |
| cost and time (DB#32) | For about 250 functions: Claude Code mean 206 s per function (median 108 s), 14.0 h in all, about $0.78 per function, about $191; Codex mean 159 s (median 135 s), 10.8 h, about $0.68 per function, about $167. Kimi's single-function smoke test: 71 s. |
| bias (DB#43, open) | Reported concern: every DecBench project is in LLM training data. The maintainer's investigation found a Claude Code trace that named the target as bzip2's `fallbackSort`, with its version, after three `objdump` calls and nothing else, and a commenter showed output identical to the source "including the comments and all variable names". Mitigations discussed: strip and anonymize (done), encrypted strings, asking the model whether it recognises the target, giving only the isolated function's disassembly instead of the whole binary, and **separate leaderboards** for LLM and non-LLM tools. |

What FreshBench takes from it, and what it does not copy:

* **Take:** anonymize everything a model sees (5.1); keep LLM rows off the main views; record
  traces or inputs for audit; cost-gate to the sample set; the observation that whole-binary
  access plus `strings` is how recall gets in.
* **Do not copy:** putting LLM rows in the same table as conventional decompilers, even on a
  sample view (FreshBench uses a separate page, section 10); unversioned CLIs and host-inherited
  settings (section 6); a Union headline (8.2); counting a hosted, unpinned run as a version of a
  tool.
* **Extrapolated from DB#32 (arithmetic, not a quote):** at $0.68-0.78 and 159-206 s per
  function, the 910-row sample set would be about $620-710 and 40-52 agent-hours per model; the
  full C set at 214,650 rows about $146,000-167,000.

## 12. Decisions

Each item: options, then a recommendation. Numbered for reference in review.

**D1. A separate AI track at all, and where it lives.**
(a) A separate track: sample set, its own page `/ai/`, unranked, never in any other table.
(b) No AI track. (c) AI tools in the main ranking (forbidden by the standing rule; listed for
completeness).
*Recommend (a).* Also: a tool counts as AI when a learned model produces or rewrites any text it
prints for a function.

**D2. Which classes first.**
(a) End-to-end (LLM4Decompile-End v1.5) first, then refiners on a registered base tool
(LLM4Decompile-Ref v2 on Ghidra 12.2); name/type models (class N) wait for their own metric RFC;
hosted (class H) per D7. (b) All open classes at once. (c) End-to-end only.
*Recommend (a).* Only LLM4Decompile has a published template, weights and an input FreshBench's
registered tools can produce; ReSym, SK2Decompile and Idioms were trained on IDA output, GenNm has
no release found, v1.6 has no template.

**D3. Where an end-to-end model's function range and disassembly come from.**
(a) The boundary-track output of one named, registered non-LLM tool B, fixed per AI tool before
results, plus one pinned disassembler over `[start, end)`; labelled "on B@version boundaries"; no
boundary from B at the start is `fail` (`no_base_boundary`). (b) A new FreshBench boundary rule
applied to every model. (c) The next requested start. (d) Truth ends.
*Recommend (a)*, with Ghidra list mode as the default B. (c) and (d) are rejected (5.2); (b) is an
unmeasured analysis inside the harness.

**D4. Refiner attribution.**
(a) "M on B@version": B's pinned version in M's version and reuse key; B's stored output from the
run its row was scored on; B's row shown beside M's on the same functions; B failed → M's row
`fail` (`base_failed`), in the denominator. (b) The model's name alone. (c) Drop rows where B
failed.
*Recommend (a).* (b) credits the model with B's work; (c) lets a refiner shed hard rows.

**D5. Pinning contract.**
(a) Everything in 6.1 pinned and in the version string and reuse key; the upstream template
verbatim; no FreshBench prompt wording; greedy decoding. (b) Pin weights and engine only.
*Recommend (a).*

**D6. Quantization.**
(a) One fixed 8-bit format for every model whose bf16 does not fit the cap, bf16 where it fits;
the converted file's sha256 and recipe published. (b) 4-bit everywhere (cheaper; 9.4). (c) Each
model's best format.
*Recommend (a).* (c) is a per-model choice that invites tuning; (b) measures the quantizer as much
as the model.

**D7. Hosted APIs and agentic CLIs.**
(a) Exclude from every table and page. (b) An unranked appendix on `/ai/`, "not reproducible, not
comparable", only after the owner reviews the provider's data-handling terms, with anonymized
inputs, recorded CLI version, settings and cost, and never in a table with pinned models. (c)
Treat like pinned models.
*Recommend (a)* now; (b) only on a later, explicit owner decision per provider. Sending the
corpus to a provider risks making it training data (6.6), and a hosted run cannot be rerun.
DecBench's own maintainer called the bias problem hard to quantify and left the issue open (DecBench issue 43).

**D8. Contamination reporting.**
(a) Per-model record (7.2), per-row first-appearance date of the function body (7.3), every metric
split into "post-release" and "possibly seen" with n and intervals, plus the static recall
indicators (7.4). (b) One label per model ("possibly contaminated"), no per-row split. (c) Nothing
beyond the README's caveat.
*Recommend (a)*, with (b) as the floor that the first page must show if the dates are not built
yet. The README's claim of freshness is about decompiler corpora; for LLMs it must be measured.

**D9. Metrics shown and required pairing.**
(a) GED, Joern GED, strict, recompile, recovery recall and precision; types omitted with the
reason; GED never shown without recompile, strict and recovery precision on the same rows; no
composite, no Union headline, no ranking. (b) GED only. (c) Add an identifier-name metric now.
*Recommend (a).* Static only; differential execution stays out.

**D10. Scorer path for outputs without line mappings.**
(a) An AI profile in its own hash domain (`AI_SCORING`, like `LANG_SCORING`), after a one-time
`dataset.rs` refactor landed before M1's first publication; every row of the AI table, reference
rows included, scored by it. (b) A flag inside `dataset.rs`. (c) Keep the gate (every AI row
fails).
*Recommend (a).* Same reasoning and timing as #96 D14: `ci/leaderboard_runs.json` is still `[]`.

**D11. Scope of rows.**
(a) Sample set, x86-64 rows (228) for models that declare x86-64 only; all 910 only for a model
that declares all four architectures; architectures are declared per tool before results, and an
undeclared architecture is `not_applicable` in the capability matrix (as #95 D9, #96 10.2). (b) All
910 rows for every model, out-of-distribution architectures as `fail`. (c) A fixed larger subset.
(d) Full M1.
*Recommend (a).* (d) is 6-17 days of the whole cap per 6.7B model (9.5).

**D12. Limits and failures.**
(a) AI-track limits declared before any result (proposed: 900 s per function, `max_new_tokens`
2,048, the model's training context), recorded in the reuse key; context overflow, truncation and
timeout as `fail` with their own categories; the job deadline stays `infrastructure_error`. (b)
Today's decompiler limits (300 s per function, 1,800 s per binary).
*Recommend (a).* The table is separate, so its limits are part of its definition; (b) would turn a
large share of 6.7B rows into timeouts that say more about the runner than the model.

**D13. Where it runs.**
(a) GitHub-hosted 4-vCPU runners through a manually dispatched workflow, never inside a sweep, with
`max-parallel` small enough to leave the shared cap of 40 for sweeps. (b) Azure `D4as_v4` VMs
(24 VM-hours: a few hundred 6.7B functions) for the calibration only. (c) GPU or self-hosted
runners.
*Recommend (a)*, (b) unused unless GitHub runners prove unusable; (c) excluded by the standing
constraint.

**D14. Roster rule for AI tools.**
(a) The same rule as every tool: registered in `ci/tools.json` (here with `"llm": true`), upstream
repository with a commit in the last 365 days at publication, plus: weights downloadable at the
pinned commit, a published prompt template, and licence terms (including use-restriction
attachments such as the DeepSeek License's) reviewed by the owner before registration. (b) Drop the
365-day rule for weights (a pinned file does not rot).
*Recommend (a).* No special treatment. Today LLM4Decompile passes (last commit 2026-02-12); ReSym
(2025-04-10) and DeGPT (2024-09-08) would not; Idioms sits at exactly 365 days.

**D15. Who writes and reviews the AI adapters.**
Require that the AI adapters (input recipe, template use, output extraction) are authored or
reviewed by someone other than the Fission maintainers, and that no prompt or setting is chosen by
looking at sample-set results. *Recommend yes*, as #95 D15.

## 13. Implementation order and what stays out

| step | content | changes scorer ids? |
|---|---|---|
| 0 | owner answers D1-D15 | no |
| 1 | registry: `ai` block for `"llm": true` entries (pins, template path, base tool, boundary tool, architectures); gate and sweep refusals already exist | no |
| 2 | AI scoring profile: one `dataset.rs` refactor plus `AI_SCORING` domain, before M1's first publication (D10) | C id once, then never for AI changes |
| 3 | calibration: one model (LLM4Decompile-End 1.3B v1.5, the smallest), 20 functions, one runner; publish measured time per function, tokens, repeatability (6.3); replace section 9's estimates | no |
| 4 | first-appearance dates and recall indicators (7.3, 7.4), non-scoring files | no |
| 5 | End v1.5 (1.3B, then 6.7B) on the x86-64 sample rows; `/ai/` page with its gate | no |
| 6 | Ref v2 on Ghidra 12.2's stored outputs | no |
| 7 | further models only through D14's rule | no |

**Stays out:**

* AI tools in the decompiler ranking, the boundary table, the RE tracks or any composite;
* hosted APIs and agentic CLIs (unless D7(b) is chosen later);
* differential execution or running any output or corpus binary;
* GPU, larger or self-hosted runners;
* full-M1 AI runs;
* name/type models until a metric for them is agreed;
* any tool that needs IDA Pro (#95 10.1);
* fine-tuning, prompt tuning or few-shot examples drawn from FreshBench data, by anyone acting
  for FreshBench;
* fixups of model output (no re-prompting, truncation repair, declaration injection).

## 14. What was not verified

* **Nothing was run.** No weights or datasets were downloaded; no model was executed; all times,
  token counts, memory figures and costs in section 9 are estimates from the one published
  benchmark table quoted and from stated assumptions.
* The CPU models behind GitHub's public runners and `D4as_v4` (from memory).
* Whether GitHub-hosted minutes on public repositories are free (from memory).
* LLM4Decompile: the 33B End and 22B Ref licences and bases; the 9B base (only the GitHub README
  says Yi-Coder-9B); training-data sources and dates beyond "15B tokens", "2B tokens" and "10% of
  Decompile-Bench"; whether the MIT card metadata or the DeepSeek License file governs.
* ReSym's base model and input decompiler (from memory: StarCoder family, IDA Hex-Rays); the
  Zenodo licence (CC BY 4.0) was read, the repository licence is BSD-3-Clause.
* GenNm's venue (from memory: NDSS 2025) and any release.
* Idioms' artifact licence (none shown).
* DeGPT's model (third-party slides: GPT-3.5 and GPT-4; not in the sources read).
* DeepSeek-Coder's pretraining cutoff (from memory: early 2023).
* Which M1 projects are long-lived (from memory: openbox, simavr, monkey, conserver); the per-row
  first-appearance dates of section 7.3 do not exist yet.
* The full C set size of 214,650 rows per tool was given for this RFC and not re-derived here; the
  publication gate's M1 target count is 285,875 (`EXPECTED_TARGETS`).
* Output quality of 8-bit vs 16-bit weights for code models (from memory).
* DecBench numbers are quoted from its issues and pull requests, not reproduced.
