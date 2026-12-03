# RFC: a separate track for AI (LLM / neural) decompilers

Status: **Deferred.** On 2026-12-03 the owner decided D1 = (b): no AI track for now ("Not
now, (b)"). D2-D15 are not decided; they are moot until D1 is revisited, and their analysis and
recommendations are kept as written for that time. **Revisit when** either condition holds:

* a second model family becomes registrable under D14 (pinned weights, a published template, an
  input FreshBench's registered non-LLM tools can produce, and a licence the owner accepts); or
* a registrable model's declared domain contains post-release rows (functions first published
  after the model's weights), which M1's sample does not have for LLM4Decompile (section 7.1).

Nothing was implemented. This RFC changes no scoring code, adapter, registry entry or workflow,
and the existing refusals of `"llm": true` tools stay as they are. Repository facts are as of `origin/main` at `0e63c8b`
(2026-12-03). Facts about external models were read on 2026-12-03 from Hugging Face model
cards, the Hugging Face API, arXiv abstract pages, Zenodo records and the GitHub API. A claim
that was **not** verified is marked "from memory; verify". **Nothing was run**: no model
weights or datasets were downloaded and no model was executed. Every time and cost figure in
[section 9](#9-compute-and-cost) is a paper estimate.

Revision 2 follows a review of revision 1. Row counts, scope, costs, limits, scorer impact,
licensing and anonymization were corrected after re-checking each review point against the
code and data.

Related: [`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) (#95, accepted; its roster rule in
section 10 says "maintained in the last 365 days, non-LLM") and
[`rfc-multilang-corpus.md`](rfc-multilang-corpus.md) (#96, accepted except D4). Both stand
unchanged. This RFC adds a track beside them and reopens none of their decisions.

## Contents

1. [Summary](#1-summary)
2. [Standing rules this RFC respects](#2-standing-rules-this-rfc-respects)
3. [What every tool gets today](#3-what-every-tool-gets-today)
4. [Scope: what counts as an AI tool](#4-scope-what-counts-as-an-ai-tool)
5. [Fairness: inputs, boundaries and attribution](#5-fairness-inputs-boundaries-and-attribution)
6. [Reproducibility, pinning and licences](#6-reproducibility-pinning-and-licences)
7. [Contamination](#7-contamination)
8. [Metrics and the scorer](#8-metrics-and-the-scorer)
9. [Compute and cost](#9-compute-and-cost)
10. [Publication](#10-publication)
11. [Precedent: DecBench's LLM decompilers](#11-precedent-decbenchs-llm-decompilers)
12. [Decisions](#12-decisions)
13. [Implementation order and what stays out](#13-implementation-order-and-what-stays-out)
14. [What was not verified](#14-what-was-not-verified)

## 1. Summary

* **The owner's two positions are kept as hard rules.** AI tools never enter the decompiler
  ranking, the boundary table or the RE tracks (#95 section 10, `policy.rs`, the gate).
  `policy.rs` already says LLM results "would need their own track with its own contamination
  controls". A `ci/tools.json` entry may already carry `"llm": true`. The publication gate
  (`ci/leaderboard_gate.py`: `validate_rows`, `validate_boundaries`), the sweep planner
  (`ci/sweep_plan.py`: `tools_for`) and `policy::publishable` already refuse such entries.
  `/sample/` does not refuse them yet (`ci/sample_others.py`, `registered_tools`). That gap
  is in the plan.
* **Today the track is one model family on 77 rows.** Only LLM4Decompile can run on
  FreshBench's registered tools as published (section 4). It declares "Linux x86_64 binaries
  only" and GCC O0-O3. Inside that domain, the sample set has **77 rows from four projects**:
  conserver, libretro-fceumm, simavr and razer. Their GitHub repositories were created
  between 2012 and 2018 (GitHub API `created_at`; that is when the repository was created,
  not how old the code is). The family's repository had its last commit on 2026-02-12, so
  under the 365-day rule it stops qualifying around **2027-02-12** (D1, D14).
* **"Fresh" barely helps inside that domain.** M1 avoids DecBench and the corpora that
  decompilers are tuned on. It was not selected for code written after any model's release:
  projects qualify by "pushed on or after 2024-11-22" (`selection/enumerate.py` `CUTOFF`).
  The only sample projects whose repositories were created after every LLM4Decompile release
  are HANCORE-linux/OmaQ (created 2026-08-18) and kakahuote1/TinyPKI (created 2025-12-16).
  Their x86-64 rows are OmaQ gcc-Os (20) and TinyPKI clang-O2 (18), and both builds are
  **outside** the declared domain. So the post-release stratum has about **0 rows in the
  declared domain**, and at most 38 x86-64 rows (114 across all four architectures) from two
  projects. Contamination reporting therefore defaults to one label per model (D8(b)).
* **The line-mapping rule blocks the track as the scorer stands.** An output with no line
  that maps to an instruction of the function is `Unscored` / `no_line_mappings`. That is
  `fail` on every metric (`dataset.rs`, `rows.rs`). A model has no honest line mappings, and
  an adapter may not derive them. Lifting the gate needs a separate scoring profile. That
  moves the C scorer id once (D10). It also removes the only check that the printed C belongs
  to the requested function (section 8.4).
* **Inputs stay equal, and the binary is renamed.** Every decompiler gets the stripped binary,
  the ELF base and the start addresses of the selected functions. The stripped copy keeps its
  original file name (`prepare.rs`), which often names the project
  (`simavr__obj-x86_64-linux-gnu__libsimavr.so.1`, `fceumm_libretro.so`). An AI adapter must
  give the model a renamed copy and nothing else from the job's tree (section 5.1). An
  end-to-end model's function range comes from a named non-LLM tool's boundary-track output
  (D3).
* **A refiner's score is never the model's alone.** It is "model M on base tool B@version",
  shown next to B's own row. M's reuse key includes the hash of B's output (D4).
* **Pin everything that can be pinned and exclude what cannot.** Hosted APIs and agentic CLIs
  are excluded because they cannot be pinned (D7).
* **Cost decides the scope.** At 8-bit (D6), a 6.7B model is estimated (not run) at about
  150-400 s per function on the 4-vCPU runners. That is 3-9 runner-hours for the 77 in-domain
  rows and 9.5-25 h for the 228 x86-64 sample rows. All x86-64 M1 rows (71,472) would take
  3-8 days of the whole 40-job cap, and all of M1 (285,875) 12-33 days. Recommend the
  **x86-64 sample rows only**, with the 77 declared-domain rows as the headline (D11).

## 2. Standing rules this RFC respects

| rule | where it lives | how the RFC honours it |
|---|---|---|
| LLM-based decompilers are not ranked | root `AGENTS.md`, README "Publication", `policy.rs`, `leaderboard_gate.py`, #95 section 10 | AI tools carry `"llm": true`, and the existing refusals stay as they are. The AI track is a separate page with its own gate, and `/sample/` gains the same refusal (section 10). |
| Static only: no corpus binary is executed; the owner rejected differential execution | root `AGENTS.md`, README "Static only" | No metric runs anything. Inference reads text and writes text, and nothing built from an output is executed. Recompilation compiles and compares instructions, as today. |
| No fixups | README "No fixups", `adapters/AGENTS.md` | Output is scored exactly as printed. The adapter does not repair, truncate, re-prompt on failure or post-process model output. |
| No favouritism | root `AGENTS.md` "Independence" | Same inputs as other tools (section 5). Upstream prompts are used verbatim, with no prompt engineering or tuning by FreshBench. Review rules are in D15. |
| One scorer id per table | `load_table`, `leaderboard_gate.py` ("expected one scorer ID") | The AI table has its own scorer id. Reference rows for conventional tools in it are rescored by the same profile (section 8.3). |
| Honest dedup | README "Deduplicated views", `clones.rs`, #96 rule 2 | AI rows are deduplicated exactly as other rows. The sample set already sets renamed-clone copies aside. |
| Missing, crash, timeout and unsupported results stay distinguishable | root `AGENTS.md` "Evaluation population" | Context overflow, truncation, timeouts and base-tool failures are named (section 6.4) and never dropped. |
| Partial evaluations are reported as partial | root `AGENTS.md` | The track is scoped to a fixed subset and says so on every page. |

## 3. What every tool gets today

Read from `crates/freshbench/src/adapters.rs`, `prepare.rs`, `dataset.rs`, `taxonomy.rs`,
`adapters/README.md`, `adapters/AGENTS.md`, `.github/workflows/evaluate.yml` and
`ci/tools.json`:

| question | answer today | where |
|---|---|---|
| What binary does a tool see? | The **stripped** copy (`stripped/`), under its **original file name**. `prepare.rs` writes it to `stripped/<bin>`, and the names carry the project (sample examples: `conserver__conserver`, `fceumm_libretro.so`, `tests__omaq_test`). Only the ghidra and reko adapters copy it to `target.elf` before use. | `prepare.rs` (the strip loop), `adapters/ghidra/run`, `adapters/reko/run` |
| What else is on the runner? | The job unpacks the qualification artifact `prep.tar` into the working tree. Per build, it holds the **unstripped** binaries (`binaries/`), the stripped ones (`stripped/`) and `manifest.json` with the selected functions (names, source files, addresses). The preprocessed **sources** are under `sources/<project>/`. The tool runs next to them. Only adapter review keeps an adapter from reading them. | `prepare.rs`, `qualify-arch.yml` (`tar ... prep`), `evaluate.yml` |
| Does FreshBench give function addresses? | **Decompile mode: starts only.** `--addresses` gives one ELF virtual address per line (`address \| 1` for Thumb), plus `--elf-base`. No ends, sizes or names. **The boundary track and RE tracks get no addresses at all** (`--list-functions`). | `adapters/README.md`, `adapters.rs` |
| Who chooses which functions are decompiled? | FreshBench's corpus selection: up to 300 functions per (project, build), in sha256(`project/source/name`) order (`corpus/m1/README.md`). The sample set takes about 20 of them per binary under rule `m1-sample-v1` (`sample.rs`). No tool output is read. | `truth/<build>/<project>/targets.json`, `corpus/m1/sample.jsonl` |
| Where do the starts come from? | From the grading truth, as the entries of the selected functions. Every tool gets the same list, "as any user who knows a function's address would give it". An adapter may create a function at a given start (Ghidra, angr) and nothing more. | `adapters/README.md` |
| Limits | 300 s per call per function and 1,800 s per whole-binary call (defaults of `decompile`, `main.rs`). A binary's total budget is 2 × 1,800 s (`BINARY_BUDGET_FACTOR`). Each job has a 290-minute tool deadline inside a 350-minute job, and a 14 GB memory cap on a 4-vCPU / 16 GB runner. | `main.rs`, `adapters.rs`, `evaluate.yml`, `ci/capped.sh` |
| How a failed row is recorded | A row with no output carries a failure kind from `taxonomy.rs` `failure_kind`: `timeout`, `missing`, `adapter`, `oom`, `crash` or `tool_error`. `dataset.rs` adds `no_record` and `empty`. An output that is not scored carries a tag: `no_line_mappings`, `output_unparsable` or `output_has_no_function`. All of these are `fail`. FreshBench's own failures (`no_instruction_index`, `scorer_panic`, `job_deadline`, #99) are `infrastructure_error`. A truth gap (`source_missing`) is `not_measured`. | `taxonomy.rs`, `dataset.rs`, `rows.rs` status table |
| Which function in the output is scored | "the function with the source's name, else the only function defined in the output". | README "No fixups" |
| Concurrency | One cap of 40 concurrent evaluate jobs across a sweep (`TOTAL_PARALLEL = 40`). | `ci/sweep_plan.py` |
| Retention | `eval-*` and `bound-*` artifacts are kept 90 days (`retention-days: 90`). | `evaluate.yml` |

The sample set (`corpus/m1/sample.jsonl`, rule `m1-sample-v1`) has 910 rows, 786 distinct
functions (784 after clone dedup), 48 binaries (one per build) and 18 projects. Counted from
the checked-in file:

* By architecture: x86-64 228 (12 binaries; gcc 117, clang 111), i686 231, AArch64 226,
  ARMv7 225.
* x86-64 with GCC at O0-O3: **77 rows**. These are conserver gcc-O3 (20), libretro-fceumm
  gcc-O1 (20), simavr gcc-O0 (19) and razer gcc-O2 (18).
* By size band: straight-line 96, 3-5 192, 6-20 288, 21-50 192, 51-100 88, >100 54.

The sample over-weights large functions relative to M1 (README "Biases"), which matters for
token budgets (section 9). In all of M1 there are 285,875 rows (`EXPECTED_TARGETS`,
`corpus/m1/README.md`), 71,472 of them on x86-64. The x86-64 GCC O0-O3 builds hold 23,727
rows (6,000 + 5,948 + 5,903 + 5,876, from the per-build table in `corpus/m1/README.md`).

## 4. Scope: what counts as an AI tool

An **AI tool** is any tool whose printed output for a function is produced or rewritten by a
trained neural model, such as a language model or another learned generator. It is
registered with `"llm": true` and never appears outside the AI track. A conventional
decompiler with a learned component whose output reaches the printed C (for example a learned
name suggester) is also an AI tool for this purpose (D1).

### 4.1 Classes

| class | input | output | examples (state read 2026-12-03) |
|---|---|---|---|
| **E. End-to-end** | disassembly of one function | C | LLM4Decompile-End |
| **R. Refiner** | another decompiler's output for the function | C | LLM4Decompile-Ref (Ghidra), DeGPT (hosted GPT), SK2Decompile (IDA pseudo-code) |
| **N. Name/type recovery** | a decompiler's output, sometimes with context | names and types for that output | ReSym, GenNm, Idioms (joint code and types) |
| **H. Hosted general models** | anything | anything | GPT, Claude or Gemini through an API; agentic CLIs (Codex, Claude Code, Kimi Code) |

### 4.2 Models, as checked

**LLM4Decompile-End v1.5** (`LLM4Binary/llm4decompile-{1.3b,6.7b}-v1.5`), class E.
Verified from the HF card, `config.json`, `LICENSE` and the HF API.
* Sizes: 1.3B and 6.7B. A 33B model is in the card's table, but I found no repository for it
  in the org listing. The 6.7B `config.json` has `_name_or_path` `deepseek-ai/deepseek-coder-6.7b-base`,
  `LlamaForCausalLM`, bf16 and `max_position_embeddings` 8192.
* Licence: the card metadata says `mit`. The repository's `LICENSE` file is the **DeepSeek
  License Agreement** v1.0, which has an Attachment A of use restrictions.
* Input: GNU-style `objdump -d` of one function compiled with `gcc -O{0..3}`. The function is
  cut from the `<func0>:` label to the next blank line, and the bytes column and comments are
  stripped. Template: `"# This is the assembly code:\n" + asm + "\n# What is the source code?\n"`.
  Trained at 4,096 tokens on 15B tokens. The example uses `max_new_tokens=4000`. No sampling
  settings are given.
* State: uploaded 2024-05-10. The 6.7B repository was last modified 2024-06-20 (commit
  `618bfcc`). It holds three safetensors shards of 4.94, 4.95 and 3.59 GB with LFS sha256
  (first shard `3b19e7a9...`). There is no GGUF in the repository.

**LLM4Decompile-Ref v2** (`...-{1.3b,6.7b}-v2`, `9b-v2`, `22b-v2`), class R. Verified from
HF cards, `config.json`, the HF API and the GitHub README.
* Sizes: 1.3B, 6.7B, 9B and 22B. The GitHub README says the 9B is from Yi-Coder-9B. The 22B
  `config.json` is `MistralForCausalLM` with a 32,768 vocabulary and 32,768 positions. The
  repository ships `convert_mistral_weights_to_hf-22B.py`.
* Licence: the cards say `mit`. The 22B repository's `LICENSE` file is **0 bytes**. Its
  architecture, size and conversion script suggest a Codestral-22B derivative, which would
  carry the Mistral AI Non-Production License (from memory; verify). The bases of 1.3B and
  6.7B are not checked (from memory: DeepSeek-Coder).
* Input: **Ghidra 11.0.3** headless pseudo-code of one function (`func0`), comments removed,
  using the same template text. Trained on 2B tokens at 4,096. The example uses
  `max_new_tokens=2048` and says input plus output should stay within 4,096. The
  `decompile.py` helper the card cites is not on the card.
* State: uploaded 2024-06-18 to 2024-09-23.

**LLM4Decompile v1.6** (`...-{1.3b,6.7b}-v1.6`), presumably class E. Verified from the HF
card. Sizes 1.3B and 6.7B; card says `mit`. The input is **not stated**: the card says only
"trained on 10% of Decompile-Bench", with no template and no input format. Uploaded
2025-05-21 and 2025-06-29.

**SK2Decompile** (`sk2decompile-{struct,ident}-6.7b`), classes R and N. Verified from the HF
card. 6.7B, two phases; card says `mit`. Input is **IDA** pseudo-code (or dogbolt.org output)
normalised by `normalize_pseudo.py`, with no template on the card. Uploaded 2025-10-02.

**LLM4Decompile repository** (`albertan017/LLM4Decompile`). Verified from the GitHub API and
README: MIT licence; "Linux x86_64 binaries only", GCC O0-O3; last commit **2026-02-12**
(rechecked 2026-12-03).

**DeGPT** (NDSS 2024; `PeiweiHu/DeGPT`), class R. Verified from the NDSS page and the GitHub
API. It calls a hosted OpenAI-style API; third-party slides say GPT-3.5 and GPT-4, which I
could not verify. The GitHub API detects **no licence**. Input is Ghidra (and IDA) output.
Last commit 2024-09-08, which fails the 365-day rule.

**ReSym** (CCS 2024; `lt-asset/resym`), class N. Verified from the GitHub page and API and
from Zenodo.
* Two fine-tuned models, VarDecoder and FieldDecoder, each a 4.8 GB zip on Zenodo 13923982
  (CC BY 4.0). The base model is not stated on the pages read (from memory: StarCoder
  family).
* Repository licence BSD-3-Clause.
* Input: decompiled code of a stripped binary (from memory: IDA Pro Hex-Rays).
* Last commit 2025-04-10, which fails the 365-day rule.

**GenNm** (arXiv 2306.02546, v4 2024-12-09), class N. Verified from the arXiv abstract. Fine-tunes
CodeGemma-2B, CodeLlama-7B and CodeLlama-34B on decompiled functions (the abstract page
does not name the decompiler). No licence is stated, and a GitHub search found no public
model or code release.

**Idioms** (arXiv 2502.04536; NDSS 2026 per the NDSS site), classes N and R (code plus
user-defined types). Verified from the arXiv HTML, Zenodo and the GitHub API.
* Fine-tunes of CodeQwen2.5 0.5B, LLM4Decompile 1.3B, CodeGemma 2B and 7B and CodeLlama 7B,
  with QLoRA above 1B.
* Licence: the repository `squaresLab/idioms` has **no licence detected**, and the Zenodo
  record shows none.
* Input: **Hex-Rays** output. The main variant adds callers and callees as context, up to
  3,072 input tokens.
* State: weights in `models.tar` (10.1 GB) on Zenodo 15683630. Last commit 2025-12-03,
  exactly 365 days before 2026-12-03.

Consequences:

* **Only LLM4Decompile can run as published on FreshBench's tools today.** End v1.5 takes
  `objdump` text. Ref v2 takes Ghidra output; Ghidra is registered, but pinned at **12.2**
  (`ci/pins.env`), not the 11.0.3 the model was trained on. Of the rest:
  * SK2Decompile, ReSym and Idioms need IDA Pro as trained, which #95 10.1 found
    unregistrable;
  * DeGPT needs a hosted API;
  * GenNm has no release;
  * v1.6 has no template;
  * Idioms and GenNm have no licence.

  The track is a **one-family track** unless that changes (D1).
* **Name/type models have no metric here.** FreshBench has no identifier-name metric. The
  types metric reads `variables` evidence, keyed by ABI position and stack slot, from the tool
  that printed the code. A name model's output is keyed to its base decompiler's variables, so
  turning it into evidence would be new adapter analysis. Class N waits for its own metric RFC
  (D2).
* **Licences need review before registration** (section 6.7, D14).

### 4.3 Hosted models (class H)

A hosted model (GPT, Claude or Gemini, or an agentic CLI on top of one) is a separate
question, because nothing about it can be pinned (section 6.5). DecBench's experience with
exactly these tools is in section 11.

## 5. Fairness: inputs, boundaries and attribution

### 5.1 Same inputs as every tool, and anonymized

An AI tool gets what a conventional decompiler gets, through the same adapter contract
(`run --binary --addresses --elf-base --out`, one JSON line per address): the stripped binary,
`--elf-base` and the starts of the requested functions. The adapter additionally must:

* **Rename before use.** It copies the stripped binary to a fixed name (for example
  `target.bin`) in a fresh empty directory. The model never sees the original file name, the
  path, the project, the build label or a function name. A conventional decompiler also sees
  the path, but cannot recall a program from it. DecBench had to discard a run because
  agents identified programs from the file name and `strings` (section 11).
* **Not read the job's tree.** The runner holds the unstripped binaries, the preprocessed
  sources and `manifest.json` with function names (section 3). Today only adapter review
  keeps an adapter from reading them. For AI adapters, the review checklist names this
  explicitly. The adapter's own inputs are the renamed binary, the addresses and the base
  tool's output (refiners), and nothing else. Running inference in a directory that holds
  only those files is cheap and recommended. Whether the workflow can mount only them was not
  checked.
* **Audit identifying text in its inputs.** For every function, record whether the text given
  to the model contains the project name, a source file name or a binary name, as strings or
  as `<sym@plt>` labels. This is reported as a flag per row and never removed. Removing or
  encrypting strings (an idea raised in DecBench's issue) would change the binary every other
  tool sees, so it is rejected as unequal input.
* **No web or tool access** during inference. There is no agent loop (section 6.5).

### 5.2 Where a model's function boundaries and disassembly come from

An end-to-end model needs the instructions of one function. FreshBench gives a start and no
end.

| option | what it means | verdict |
|---|---|---|
| (a) truth end (DWARF `high_pc`, `STT_FUNC` size) | the grader's answer | **rejected**: ground truth others do not get |
| (b) the next requested start | the next address in `--addresses` | **rejected**: it is not an analysis, and the requested list is a subset, so the range would swallow unrequested neighbours |
| (c) the model's own published pipeline | LLM4Decompile cuts `objdump -d` at the `<func0>:` label, which needs **symbols** | **cannot run as published** on a stripped binary; any adaptation is FreshBench's own analysis |
| (d) a new FreshBench boundary rule applied to every model | e.g. a linear sweep to a heuristic end | an unmeasured analysis inside the harness; not recommended |
| (e) **the boundary track's output of a named tool** | take the end of the function that starts at the requested address in tool B's `--list-functions` output for the same stripped binary (stored in `found/*.jsonl`, #104); then disassemble `[start, end)` with one pinned disassembler | **recommended** |

Under (e):

* B is a registered non-LLM tool whose boundary accuracy is already measured and published.
  The AI row is labelled "on B@version boundaries".
* If B has no function at that start, or reports `end: null`, the row is the pipeline's
  `fail`, with its own category `no_base_boundary`.
* The disassembler is **GNU objdump** from the pinned build image's binutils (2.44-3,
  `corpus/m1/dpkg-versions.txt`). The model's card uses `objdump -d` on Linux, and the
  `<func0>:` label it parses is GNU objdump's format. The card does not name the binutils
  version, so the version difference is a disclosed shift.
* The cleaning rules are taken verbatim from the card: drop the bytes column and the
  comments.
* The choice of B is not neutral, because a better boundary tool helps the model. That is
  why B is part of the label and fixed in the registry before any result. A sensible default
  is Ghidra list mode (`FreshBenchFunctions.java`): the Ref models use Ghidra anyway, and one
  base keeps the two classes comparable.

### 5.3 Refiners: "model on top of base tool", never the model alone

A refiner's output depends on its base tool's output (D4).

* **Naming.** The row's tool name is the pair, for example
  `llm4decompile-ref-6.7b-v2 on ghidra 12.2 sha256:...`.
* **Reuse key.** M's version includes B's pinned version string. M's reuse key must also
  cover the **hash of B's output** for that binary, not just B's version (section 8.5 says how
  that could be done).
* **Which base output.** M reads the **stored output of B's own run**, the one B's row was
  scored from, named in provenance. M sees exactly the text that was scored as B's row.
* **Retention.** B's outputs live in Actions artifacts that expire after 90 days. To keep
  "M on B" rerunnable, the B outputs M used must be archived with their sha256 in the HF
  results dataset at a pinned revision. Otherwise the row cannot be reproduced after expiry.
* **Presentation.** The table shows B's own row on the same functions next to "M on B", with
  the per-row change, scored by the same profile (section 8.3).
* **When B failed.** The row is `fail` with category `base_failed` and B's own failure kind,
  and stays in the denominator. It is never `not_applicable`, because that would let a
  refiner shed B's hard rows.
* **Distribution shift is disclosed, not corrected.** The model was trained on Ghidra 11.0.3
  headless output. FreshBench runs Ghidra 12.2 through the FreshBench adapter's token
  printer.

### 5.4 No double counting

A model registered on two bases is two rows, each labelled, and nothing sums them. A model
in the AI track is never counted in any decompiler or RE table.

## 6. Reproducibility, pinning and licences

### 6.1 What is pinned (registry and `ci/pins.env`)

Each AI entry carries `"llm": true` and an `ai` block. Every value in the block is part of the
version string and of the reuse key (`reuse.rs` already keys on tool, version, adapter and
environment):

| item | how it is pinned |
|---|---|
| weights | Hugging Face repository and **commit**, plus the sha256 of every weight file (the Hub's LFS sha256) |
| tokenizer | sha256 of `tokenizer.json`, `tokenizer_config.json` and `special_tokens_map.json` at that commit |
| quantization | the converted file's sha256 and the converter's commit and command line |
| prompt | the model's **published template, verbatim**, with no FreshBench wording; a model with no published template is not registrable |
| decoding | greedy (temperature 0 / top-k 1), no repetition penalty unless the upstream example uses one, the upstream example's `max_new_tokens` (End v1.5: 4000; Ref v2: 2048), stop on EOS |
| context | the model's position limit (End v1.5 6.7B: 8,192 in `config.json`), or a smaller total the card states (Ref v2: 4,096); the input limit is that window minus `max_new_tokens` |
| seed | fixed and recorded, even under greedy decoding |
| engine | one CPU inference engine (llama.cpp class) at a pinned release, built from a pinned source hash; build flags and thread count recorded |
| input recipe | boundary tool B and its version, the disassembler and its version, the cleaning rules (5.2) |
| base output (refiners) | the sha256 of B's stored output per binary (5.3) |
| limits | the per-function and per-binary limits and the memory cap (6.4) |

### 6.2 Quantization and memory

A 6.7B model in bf16 is 13.5 GB of weights (the three shards above). With a context's KV
cache added, that does not fit the 14 GB memory cap, so a 6.7B model must be quantized on
these runners. Approximate sizes (arithmetic, not measured):

| model | 8-bit | other |
|---|---|---|
| 1.3B | | 2.7 GB in bf16, which fits as is |
| 6.7B | about 7.1 GB, which fits | |
| 9B | about 9.5 GB, which fits | |
| 22B | about 23 GB, which does not fit | about 12.4 GB at 4-bit, too tight with a KV cache |

**D6(a) therefore excludes the 22B Ref model.** Quantization changes the model, so the
measured subject is "model + quantization file", named in the table. Whether 8-bit and 16-bit
code-model output differ in quality is from memory, not measured here.

### 6.3 Determinism on CPU

Greedy decoding with one engine build, one thread count and one batch size is expected to
repeat on one CPU model. It is **not** guaranteed across CPU models or SIMD paths: float
reductions in a different order can flip an argmax at a near-tie and change the rest of the
output (from knowledge of llama.cpp-class engines; not run). GitHub's runner fleet is not
one CPU model by contract.

FreshBench's determinism rule covers rows given an output, and that stays true. Mixing CPUs
across runners is **disclosed, not prevented**:

* The CPU model string and SIMD level are recorded in the job's `tool-env.txt`. That file is
  part of the reuse key, so an output is not reused under a different CPU. A table can still
  hold rows produced on different CPUs, and the page lists them.
* A fixed **repeatability check**: decode the same 20 functions twice on one runner and once
  on a second runner, and publish the share of byte-identical outputs next to the table. Not
  run.

### 6.4 Limits, truncation and statuses

| situation | status | name |
|---|---|---|
| input longer than the context minus `max_new_tokens` | `fail` (the tool cannot take the function) | new failure kind `context_overflow` |
| generation stopped at `max_new_tokens` before EOS | output kept and scored as printed, usually `output_unparsable` or `output_has_no_function` → `fail` | new row field `truncated` |
| per-function or per-binary limit hit | `fail` | `timeout` |
| killed at the memory cap | `fail` if the binary ran alone (`reuse.rs` rules) | `oom` |
| the CI job's own deadline (#99) | `infrastructure_error`, refused by the gate | `job_deadline` |
| base tool failed (refiner), or no base boundary (end-to-end) | `fail` | new failure kinds `base_failed`, `no_base_boundary` |

The adapter never retries with a shorter input, another prompt or sampling. A retry loop is a
fixup.

Today's limits do not fit a 6.7B model:

* An AI adapter decodes the functions of one call one after another. Today's 1,800 s
  whole-binary limit therefore cuts any binary whose functions need more than 30 minutes in
  total. At 8-bit that is most sample binaries (18-20 rows × 150-400 s = 45-133 min).
* After the cut, bisection spends the rest of the 2 × 1,800 s budget.
* A per-function limit with no per-binary limit can overrun the job: 20 × 900 s = 300
  minutes, past the 290-minute tool deadline. The overrun ends as `job_deadline`, an
  `infrastructure_error` the gate refuses.

D12 proposes limits that fit one binary per job inside the deadline.

The upstream `max_new_tokens` and the time limit also interact. A full 4,000-token
generation at the estimated 2.1-5.4 tokens/s of a 6.7B 8-bit model takes 12-32 minutes. Under
any practical per-function limit, such rows end as `timeout`, not as `truncated`. Section
9.4 shows the case, and the page reports both counts.

### 6.5 Hosted APIs and agentic CLIs cannot be pinned

The line the RFC draws is **pinning**, not determinism. Pinned open models can vary across
CPUs too (6.3), but every input to them can be named by a hash and rerun by anyone. A
hosted model's weights, system prompt, sampling and serving stack change without notice, and
a model name is a label, not a hash. Agentic CLIs add the CLI's version, its default tools and
its reasoning-effort settings. DecBench recorded the CLI version but installed the CLIs
unversioned and inherited effort settings from the host (section 11).

FreshBench's rule is that anyone can rerun a pinned tool, and a hosted run cannot be rerun.
Options are in D7.

### 6.6 Sending corpus code to a third party

M1's sources, binaries and truth are already public on Hugging Face, so the dataset itself
already pairs source with binaries. Sending prompts to a provider adds little contamination
beyond that. At most it adds the provider's own retained prompt and response pairs. That is a
weak argument and is not the reason for D7. The remaining questions are each provider's
data-handling terms (retention, training on inputs, region), which differ by provider and plan
and would have to be read and recorded per run. They were not checked here.

### 6.7 Licences

* **Weights FreshBench converts.** Publishing a quantized file distributes a derivative of the
  weights. For a DeepSeek-License model (End v1.5 6.7B), that means including the licence,
  passing on the Attachment A use restrictions and marking the modification. The alternative
  is to publish the conversion recipe and the resulting sha256 only, with each runner
  converting from the pinned original. That avoids distribution at the cost of a conversion
  per job (or a cache inside Actions). Recommend the recipe-only route unless the owner
  accepts the licence duties.
* **Outputs.** Model outputs uploaded as Actions artifacts, and later to the HF results
  dataset, are subject to the model licence's terms on outputs. These were not reviewed here.
  The owner reviews them before the first upload.
* **Bases.** Check the actual base licence of each registered size: the 22B Ref repository's
  `LICENSE` is empty, and its base may be non-production licensed (section 4.2). The 22B is
  excluded by memory anyway (6.2).
* **No licence.** Idioms and GenNm show no licence and DeGPT's repository has none detected.
  Without one, they are not registrable.

## 7. Contamination

### 7.1 What "fresh" means for M1, and what it does not

M1 excludes DecBench's functions by fingerprint. It picks projects with 50-3000 stars that
were pushed on or after 2024-11-22 (`selection/enumerate.py`, `CUTOFF`). That keeps it out of
the corpora **decompilers** are tuned on. It does not keep it out of **LLM pretraining**,
which takes public GitHub broadly: a project pushed in 2026 can hold code written in 2012.
`selection/candidates.json` (snapshot 2026-11-22) records `pushed_at` per repository but no
creation date, and nothing in the repository records when a function first appeared.

Repository creation dates read from the GitHub API on 2026-12-03 (`created_at`; that is
repository creation, and code can be older, for example after an import):

| project | created | x86-64 sample rows | in LLM4Decompile's declared domain (x86-64, GCC O0-O3) |
|---|---|---:|---:|
| buserror/simavr | 2012-05-14 | 38 (gcc-O0 19, clang-O0 19) | 19 |
| mbuesch/razer | 2013-07-30 | 36 (gcc-O2 18, clang-Os 18) | 18 |
| libretro/libretro-fceumm | 2014-03-30 | 40 (gcc-O1 20, clang-O3 20) | 20 |
| bstansell/conserver | 2018-03-13 | 20 (gcc-O3) | 20 |
| kakahuote1/TinyPKI | **2025-12-16** | 18 (clang-O2) | 0 |
| HANCORE-linux/OmaQ | **2026-08-18** | 20 (gcc-Os) | 0 |
| lcgamboa/picsim, aliyun/iotkit-embedded, i-rinat/apulse | 2014-2017 | 56 | 0 |

Every LLM4Decompile release is dated 2024-05-10 to 2025-10-02 (section 4.2). So:

* **in the declared domain, the post-release stratum is about 0 rows**, and all 77 rows come
  from repositories created 2012-2018;
* **overall**, at most 38 x86-64 rows (114 across all four architectures) from two projects
  could be post-release. Those rows are also outside the declared domain, so any contrast
  between strata is confounded with domain shift.

### 7.2 Per-model record (the floor)

Every AI entry states, from its card or paper:

* the base model and its stated training-data cutoff, if any;
* the fine-tuning datasets and their stated collection dates, if any;
* the **first upload date** of the pinned weights' commit on the Hub. This is an upper bound
  on any cutoff: the model cannot have trained on what was published after its weights
  existed. Verified dates: End v1.5 2024-05-10; Ref v2 2024-06-18 (9B 2024-09-23, 22B
  2024-06-23); v1.6 2025-05-21 and 2025-06-29; SK2Decompile 2025-10-02. None of the cards
  read states a cutoff. DeepSeek-Coder's pretraining data was collected in early 2023 (from
  memory; verify).
* For refiners, the base tool's view is **inherited**: the refiner sees whatever the base tool
  printed. Contamination signals are reported for the pair.
* The repository creation dates of the projects behind the model's rows (7.1), and the
  resulting label: "all rows possibly seen" for LLM4Decompile on the declared domain.

### 7.3 Per-row first-appearance date (later work; not built)

The intended measure is, for each source function, the date its **current body** first
appeared in the project's public history. That is more work than revision 1 said:

* `clones.rs` fingerprints definitions in the **preprocessed** text, which differs per
  architecture. Upstream history is **raw** source. The measure needs either a raw-source
  fingerprint of the definition (a new tree-sitter pass on unpreprocessed files, which macros
  and `#ifdef` make imperfect) or preprocessing of every historical revision (each revision's
  build configuration, which is heavy and often impossible).
* An exact-body match overstates freshness: a one-token edit makes an old function look new.
  A similarity threshold (for example token edit distance) is needed, and choosing it is a
  decision of its own.
* It needs clones of the 20 upstream repositories at the pinned commits, with full history. It
  reads text only and executes nothing.
* A body copied from another project earlier is older than its first commit here, and history
  can be rewritten.

With about 0 in-domain post-release rows today (7.1), this work would not change what the page
says for the only registrable family. Recommend deferring it until a model is registered whose
domain contains post-release rows, or until a corpus is selected after a model's release (D8).

### 7.4 Static recall indicators (proposal)

Two signals that need no execution and no tool-specific parsing:

* **True name printed.** The output defines the function under its real source name although
  the stripped binary has no symbol of that name (in neither `.dynsym` nor the exports). The
  scorer's function-choice rule already finds it.
* **Comment or identifier echo.** The output contains a source comment, or a set of local
  identifiers, that appears verbatim in the source function and nowhere in the stripped
  binary's strings. This is a count per row, reported and not scored.

Neither proves contamination nor its absence. DecBench saw one agent name a program from raw
assembly in three tool calls (section 11). They are shown so a reader can judge.

## 8. Metrics and the scorer

### 8.1 What applies

| metric | applies to AI rows? | why |
|---|---|---|
| GED (FreshBench CFG) | yes | reads the C as printed |
| Joern GED | yes | same |
| strict | yes | GED 0 from output parsed without error recovery |
| recompile | yes, as is | compiles the output as printed with the binary's flags and compares instructions, including every constant, displacement and register (`recompile.rs`); the strongest static check against fluent but wrong output that FreshBench has |
| recovery: constants and strings | yes, recall and precision | `recovery.rs`; **precision** catches invented constants and strings |
| recovery: imported calls, call arguments, member accesses | recall only, as today | **calls have no precision by design** (`report.rs`, `render_recovery`): at -O1 and above, an inlined callee brings its calls into the caller's machine code but not into the caller's source, so every tool prints imported calls the source lacks |
| types | **no** | types are scored only from the tool's `variables` evidence, by ABI position and stack slot, never from C text. A model has no such evidence. The column is omitted from the AI table with that reason, not shown as 0 % |
| line mappings | **not available** | section 8.4 |
| call sites (`freshbench callsites`) | yes, as a CLI check | not in rows today, so not in the table |
| identifier names | no metric exists | class N waits for its own metric RFC |

### 8.2 GED alone is not allowed

GED is structural: it sees graph shape, not meaning. An LLM is the worst case for that blind
spot. It can print fluent C whose shape matches the source because it recalls the source, or a
plausible shape with wrong conditions, constants and calls. Rules (D9):

* GED (mean, median, perfect) is never shown without, on the same rows, the **recompile** pass
  rate, the **strict** rate and **constants and strings precision**.
* There is no composite and no Union-style headline for the AI table. A Union counts a row as
  perfect if any metric is, so one recalled structure would carry the row.
* Precision for invented calls would catch exactly the "invented call" failure. It does not
  exist, for the reason in 8.1. Making it a metric only at O0, or only for calls the binary
  does not import, is a new-metric decision (D9 option (d)), not part of this track.
* Differential execution stays out. The recompile byte match is the static stand-in, with its
  existing caveat that a byte match is not proof of correctness.

### 8.3 The scorer path and every hashed file it touches

Today `dataset.rs` marks an output with no mapped line `Unscored` / `no_line_mappings`. Under
today's rule every AI row would be `fail`, and the track would be empty.

An AI profile is a **second axis beside language**, not a language. Recommended design (D10):

* **Scorer files.** `scoring_files.rs` gains an `AI_SCORING` list, and `build.rs` computes an
  AI id from the core plus that list, as it does per language. `scorer_identity.rs` gains the
  matching test.
* **Shared files that change, so the C id moves.** Reaching the post-gate scoring step from a
  new module needs edits to `dataset.rs` and `score.rs` (both SCORING): the profile skips the
  line-mapping gate, records `evidence: null` and drops types. The new failure kinds
  (`context_overflow`, `base_failed`, `no_base_boundary`) and the `truncated` field land in
  `taxonomy.rs` and `rows.rs` (both SCORING).
* **All of these must ship in one PR**, or the C id moves a second time.
  `ci/leaderboard_runs.json` is still `[]`, so no published table carries an id yet and the
  one-time move costs no rescore. This is the same argument #96 D14 made for the language
  seam.
* **After that PR**, AI changes move only the AI id.
* **One scorer id per table.** Every row in the AI table, **including the reference rows of
  conventional tools** shown beside an AI row (B's row for a refiner), is rescored from stored
  outputs by the AI profile, as `sample run --others` rescores other tools today. A
  conventional tool's AI-profile row differs from its decompiler-table row only where the gate
  or types would have mattered, and the page says so.

### 8.4 What lifting the line-mapping gate gives up

The gate does more than demand evidence. The mapped addresses must be instruction starts
inside the requested function (`evidence::validate`). It is the **only check that the printed C
belongs to the requested function at all**. Without it, the scorer picks the function by name,
or else the only function defined, and nothing ties the text to the binary. An output for the
wrong function, or a recalled function from elsewhere, is scored as if it were the requested
one.

No substitute is recommended in this RFC. The page states the gap in the table header. One
possible substitute, which would be a new metric needing its own decision: a binary-grounded
anchor check, meaning the share of the output's non-trivial constants and string literals that
the requested function's own instructions reference.

### 8.5 Delivering B's output to M, and the harness hash

`reuse.rs` keys every output on `harness_sha256()`, a hash of `adapters.rs`, `boundaries.rs`,
`evidence.rs` and `reuse.rs` (`HARNESS`). Options for giving a refiner M the base output of B:

* **Through the harness** (a new adapter argument in `adapters.rs`, B's output hash in
  `reuse.rs`'s key parts). This is clean and keyed, but it edits HARNESS files, which forces a
  cold re-run of every tool unless it is batched into a window that invalidates reuse anyway
  (#95 D5).
* **Out of band.** The AI workflow fetches B's stored outputs itself and passes them as a file
  the adapter reads. The harness is untouched. B's output is then **outside M's reuse key**
  unless the job writes its digest into `tool-env.txt`, which `reuse-context --env-file` hashes
  into `env_sha256`. That covers the job's whole set of B outputs, not one binary's, so a change
  in any B output re-runs the job. Checked in code: `reuse-context` reads the env file and keys
  on its sha256 (`main.rs`, `env_sha256`; `reuse.rs` `base()`).

Recommend the out-of-band route with the env-file digest for the first refiner. Move to the
harness route only inside a cold-sweep window that happens for another reason.

## 9. Compute and cost

### 9.1 Constraints

* Sweeps run only on GitHub-hosted `ubuntu-24.04` runners: 4 vCPU, 16 GB, CPU only
  (`evaluate.yml`), a 14 GB memory cap and 290 minutes of tool time per job.
* The concurrency cap stays at 40 jobs (`TOTAL_PARALLEL`). No larger, self-hosted or GPU
  runners for sweeps.
* Azure VMs are CPU (`D4as_v4`, 4 vCPU), with a small student budget of about 24 VM-hours.
* No model weights or datasets were downloaded for this RFC. **Everything below is a paper
  estimate and was not run.**

### 9.2 Published CPU throughput and the assumptions on top

The one published, like-for-like set of numbers found is `llama-bench` of llama 7B Q4_0 at 4
threads, llama.cpp build `e3af5563` (mgroeber.de, "Benchmarking llama.cpp on legacy hardware",
read 2026-12-03):

| CPU (4 threads) | prompt processing pp512 (tokens/s) | generation tg128 (tokens/s) |
|---|---:|---:|
| Intel Core i7-8550U (laptop, 4 cores / 8 threads, 2017) | 13.40 | 5.64 |
| AMD Ryzen AI 7 350 (laptop, 8 cores / 16 threads, 2025) | 31.37 | 10.49 |
| Intel Core i5-3470T / i7-2640M (2011-2013) | 2.0-2.3 | 1.9-2.5 |

Assumptions (stated so they can be checked by the calibration step):

* **Cores.** GitHub's public Linux runners and `D4as_v4` give 4 vCPUs that are 2 physical cores
  with SMT, on AMD EPYC server parts (from memory; verify). The published 4-thread rows ran on
  4 or more physical cores, so the runners may be up to about 2× slower than the range below.
  The estimate does **not** apply that factor. It is the main risk in this section.
* **Prefill** (reading the input) is compute-bound and scales with parameter count, and is
  taken as the same for 4-bit and 8-bit: **10-30 tokens/s for 6.7B**, so 50-150 tokens/s for
  1.3B.
* **Generation** is memory-bandwidth bound and scales with weight bytes. 6.7B at 4-bit
  (about 3.8 GB) generates at **4-10 tokens/s**, an effective 15-38 GB/s. At that bandwidth:
  * 6.7B at 8-bit (about 7.1 GB): 2.1-5.4 tokens/s;
  * 1.3B in bf16 (about 2.7 GB): 5.6-14 tokens/s.

### 9.3 Tokens per function

Not measured on M1. Assumptions:

* An end-to-end input is the cleaned `objdump` text of one function at roughly 8-12 tokens per
  instruction. A function of a few hundred instructions is 1-3 K tokens.
* The reply is 300-1,000 tokens of C.
* Central case used below: **1,500 tokens in, 500 out**. A Ref input (Ghidra pseudo-C) is of
  the same order.

The sample's large bands (51-100 nodes: 88 rows; >100 nodes: 54 rows) may exceed the
4,096-token training length, which would make them `context_overflow`, `truncated` or
`timeout`.

### 9.4 Per function

| model and format | prefill 1,500 tokens | generate 500 tokens | per function |
|---|---:|---:|---:|
| **6.7B, 8-bit (D6 default)** | 50-150 s | 93-238 s | **about 150-400 s** |
| 6.7B, 4-bit (for comparison) | 50-150 s | 50-125 s | about 100-275 s |
| **1.3B, bf16 (D6 default)** | 10-30 s | 36-89 s | **about 46-119 s** |
| worst case, End v1.5 6.7B 8-bit: 4,192 in (8,192 window − 4,000), 4,000 out | 140-420 s | 740-1,900 s | **15-39 min → `timeout` under D12** |

Add a model load per process (seconds to tens of seconds from local disk; not measured), and a
weights download of 2.7-7.1 GB per job unless cached. With the recipe-only licence route
(6.7), also add a conversion per job.

### 9.5 Totals in runner-hours (one model process per 4-vCPU runner)

| rows | 6.7B 8-bit | 6.7B 4-bit | 1.3B bf16 |
|---|---:|---:|---:|
| sample set, declared domain (x86-64 GCC O0-O3): 77 | 3.2-8.6 h | 2.1-5.9 h | 1.0-2.5 h |
| sample set, x86-64: 228 | 9.5-25 h | 6.3-17 h | 2.9-7.5 h |
| sample set, all: 910 | 38-101 h | 25-70 h | 12-30 h |
| M1, declared domain: 23,727 | 990-2,640 h | 660-1,810 h | 300-780 h |
| M1, x86-64: 71,472 | 2,980-7,940 h | 1,990-5,460 h | 910-2,360 h |
| M1, all: 285,875 | 11,900-31,800 h | 7,940-21,800 h | 3,650-9,450 h |

Wall time at the full cap of 40 jobs with nothing else running, per model:

| rows | 6.7B 8-bit | 6.7B 4-bit | 1.3B bf16 |
|---|---:|---:|---:|
| M1 x86-64 | 3.1-8.3 days | 2.1-5.7 days | 1.0-2.5 days |
| all of M1 | 12-33 days | 8.3-23 days | 3.8-9.8 days |

Other sizes:

* Per sample job (one x86-64 binary of 18-20 rows): 45-133 min at 6.7B 8-bit and 14-40 min at
  1.3B bf16.
* The Azure budget of 24 VM-hours covers about 220-580 functions at 6.7B 8-bit, or 730-1,880
  at 1.3B bf16.
* For a refiner, add the base tool's cost. That is zero when its stored outputs are reused
  (5.3).

GitHub-hosted minutes on a public repository cost no money (from memory; verify), but they
occupy the shared cap of 40 that every sweep uses.

### 9.6 Scope that follows

M1-wide runs are out of reach and are not proposed. The x86-64 sample rows fit: 12 binaries,
one per job, each 45-133 minutes at 6.7B 8-bit. That is inside the 290-minute deadline under
D12's per-binary limit. Recommend (D11): **run the 228 x86-64 sample rows, with the 77
declared-domain rows as the headline**. The other 151 rows are shown apart as "outside the
model's declared domain". They hold the only possibly post-release rows (OmaQ, TinyPKI), so
the domain shift and contamination are confounded there, and the page says so. The first
implementation step replaces this section's estimates with a measured calibration: 20
functions, one runner, one model.

## 10. Publication

* **A section of its own, `/ai/`, built like `/sample/`.**
  * It is built by a manually dispatched workflow, with no schedule and no pull-request
    trigger.
  * Official deploys copy it in the way `ci/fetch_sample_section.py` copies `/sample/`, with
    the same checks on workflow, branch, event and artifact contents.
  * The heading reads "AI decompilers (sample set, x86-64: N rows, M distinct functions; one
    model family): not a ranking".
* **Never mixed into the decompiler ranking**, its Pareto chart, the dedup view, the boundary
  table or the RE track tables. Tools are listed alphabetically. A class-R tool is listed as
  "M on B", next to B's own row. The table header states that rows are not tied to
  instructions (8.4).
* **Gate rules that already apply, unchanged.**
  * `"llm": true` tools are refused by `validate_rows` ("LLM tool in M1 ranking"),
    `validate_boundaries` and `policy::publishable`, and skipped by `sweep_plan.tools_for`.
  * `refuse_sample` and `freshbench report` refuse sample data.
  * The AI page is produced from sample-marked results, so the leaderboard path cannot pick it
    up by accident.
* **A gap to close first.** `ci/sample_others.py` `registered_tools` takes every tool that
  sweeps and decompiles, with no `llm` check. An LLM entry with default flags would be imported
  into `/sample/`. Add the refusal before any AI entry is registered.
* **Checks the AI page needs, in its own gate:**
  * one scorer id across all its rows, the AI profile's (8.3);
  * every AI tool registered with `"llm": true`, its `ai` pins present, and every weight file's
    sha256 in its provenance equal to the pin;
  * provenance present for every job, including the base tool's run for refiners
    (`validate_provenance_present`, `require_one_sweep` for the base outputs), and the archived
    B outputs' sha256 (5.3);
  * the maintained rule (D14), applied to the model's upstream repository;
  * PARTIAL when any declared cell is missing, as `/sample/` does;
  * the contamination label (7.2), the identifying-text flags (5.1) and the recall indicators
    (7.4) present, or a statement that they were not computed;
  * GED columns present only together with the recompile, strict and constants/strings
    precision columns (8.2);
  * no `infrastructure_error` rows.
* If the owner chooses D7(b), hosted or agentic results go to an appendix on that page headed
  "not reproducible, not comparable", with no table shared with pinned models.

## 11. Precedent: DecBench's LLM decompilers

DecBench (`Noelo-Lab/decbench`), whose metric design FreshBench follows, ran LLM decompilers in
2026. I read the pull requests and issues below on 2026-12-03 (their text, plus the diff of PR
25 for the pinning details). Quoted numbers are theirs and were not reproduced. References of
the form `DB#N` in this section are DecBench's own pull requests and issues, not FreshBench's.

| item | what DecBench did |
|---|---|
| tools (DB#25, DB#29) | Codex CLI (`gpt-5.6-sol`), Claude Code (`claude-opus-4-8`) and Kimi Code CLI (`kimi-code/k3`), driven as "manual decompilers": one agent call per function and one shared prompt that bans decompilers. The prompt allows `objdump`, `readelf`, `nm`, `strings`, `xxd`, `file`, `size` and `c++filt`. The agent received the whole stripped binary, the function's address and a short disassembly hint, and could run those tools and a compiler. |
| pinning | The model name is part of the version label, and the CLI's `--version` is recorded (DB#29: "kimi-code/k3 (0.29.0)"). Not pinned: the container installs `@openai/codex @anthropic-ai/claude-code` without versions on a tag-pinned `node:22-bookworm-slim`; authentication is the host's login; DB#29's smoke test found the reasoning effort ("thinkingEffort: high") inherited from the host's config; the hosted weights cannot be pinned. Limits: 900 s per function, at most 8 functions per binary. |
| scope and placement | Run on the 250-function sample set only, for cost (DB#25). Shown **only on the sample-set view, in the same table as the conventional decompilers** (`sample_set_only`). There DB#25 reported Codex leading ("Union 54 %"; "only backend with perfect recompiles"). |
| anonymization (DB#26, DB#27) | The first Codex run saw the binary's real file name, and the agents used `strings` to identify the program, "letting an LLM recall the original source from memory". All of it was discarded. Both agents were re-run with the binary as `target.bin`, the function as `sub_<addr>` and the agents' decompiler skills removed, and traces were kept for audit. Results after the redo: Codex covered 243/250 with byte match 51.3 %; Claude Code covered 240/250 with 47.0 %. |
| cost and time (DB#32) | For about 250 functions: Claude Code averaged 206 s per function (median 108 s), 14.0 h in all, about $0.78 per function and about $191 total. Codex averaged 159 s (median 135 s), 10.8 h, about $0.68 per function and about $167 total. Kimi's single-function smoke test took 71 s. |
| bias (DB#43, open) | The concern raised: every DecBench project is in LLM training data. The maintainer's investigation found a Claude Code trace that named the target as bzip2's `fallbackSort`, with its version, after three `objdump` calls and nothing else. A commenter showed output identical to the source "including the comments and all variable names". Mitigations discussed: stripping and anonymizing (done), encrypting strings, asking the model whether it recognises the target, giving only the isolated function's disassembly instead of the whole binary, and **separate leaderboards** for LLM and non-LLM tools. |

What FreshBench takes from it, and what it does not copy:

* **Take:** anonymize the binary's name and everything else a model sees (5.1); audit inputs
  for identifying text; keep LLM rows off the main views; record traces or inputs for audit;
  cost-gate to the sample set; give the model only the isolated function, which DecBench
  discussed as a mitigation and which the end-to-end recipe of 5.2 does by construction.
* **Do not copy:**
  * LLM rows in the same table as conventional decompilers, even on a sample view (FreshBench
    uses a separate page);
  * unversioned CLIs and host-inherited settings;
  * a Union headline;
  * a hosted, unpinned run counted as a version of a tool;
  * string encryption (it changes the input other tools see).
* **Extrapolated from DB#32 (arithmetic, not a quote):** at $0.68-0.78 and 159-206 s per
  function, the 910-row sample set would cost about $620-710 and 40-52 agent-hours per model.
  All of M1 (285,875 rows) would cost about $194,000-223,000.

## 12. Decisions

Decided 2026-12-03 (owner): **D1 = (b)**. D2-D15: not decided (moot until D1 is revisited).

Each item gives the options, then a recommendation.

**D1. A separate AI track at all, and where it lives.**
* (a) A separate track on the sample set, with its own page `/ai/`, unranked and never in any
  other table.
* (b) No AI track for now. Revisit when a second registrable family exists, or when a model's
  declared domain contains post-release rows.
* (c) AI tools in the main ranking. This is forbidden by the standing rule and listed only for
  completeness.

*Recommend (a) as a labelled pilot.* The page must say what it is: one model family
(LLM4Decompile), 77 declared-domain rows from four projects created 2012-2018, and all rows
possibly seen (7.1). Because D14 applies at each publication, the page lapses by itself if the
upstream repository has no commit after about 2027-02-12. If the owner wants a track that says
more than that, (b) is the honest alternative. A tool counts as AI when a learned model
produces or rewrites any text it prints for a function.

**Decided 2026-12-03 (owner): (b)**, "Not now, (b)". There is no AI track for now. Revisit when
a second model family becomes registrable under D14, or when a registrable model's declared
domain contains post-release rows. Until then the standing rule stays as it is: LLM-based
decompilers are not ranked or published. `"llm": true` entries are refused by the gate
(`validate_rows`, `validate_boundaries`), skipped by `sweep_plan.tools_for` and left out by
`policy::publishable`. The `/sample/` import (`ci/sample_others.py`, `registered_tools`) has no
such refusal yet. That matters only if an `"llm": true` entry is ever registered, and no
registration follows from this RFC.

**D2. Which classes first.**
*Status: not decided (moot until D1 is revisited).*
* (a) End-to-end (LLM4Decompile-End v1.5) first, then refiners on a registered base tool
  (Ref v2 on Ghidra 12.2). Name/type models (class N) wait for their own metric RFC, and
  hosted models (class H) follow D7.
* (b) All open classes at once.
* (c) End-to-end only.

*Recommend (a).* Only LLM4Decompile has a published template, weights and an input that
FreshBench's registered tools can produce.

**D3. Where an end-to-end model's function range and disassembly come from.**
*Status: not decided (moot until D1 is revisited).*
* (a) The boundary-track output of one named, registered, non-LLM tool B, fixed per AI tool
  before results, plus pinned GNU objdump (binutils 2.44-3) over `[start, end)`. The row is
  labelled "on B@version boundaries", and no boundary from B is `no_base_boundary` → `fail`.
* (b) A new FreshBench boundary rule.
* (c) The next requested start.
* (d) Truth ends.

*Recommend (a)*, with Ghidra list mode as the default B.

**D4. Refiner attribution.**
*Status: not decided (moot until D1 is revisited).*
* (a) "M on B@version". B's pinned version is in M's version, and the hash of B's output is in
  M's key (8.5). M reads B's stored output from the run its row was scored on, archived beyond
  the 90-day artifact retention. B's row is shown beside M's. If B failed, M's row is `fail`
  (`base_failed`) and stays in the denominator.
* (b) The model's name alone.
* (c) Drop rows where B failed.

*Recommend (a).*

**D5. Pinning contract.**
*Status: not decided (moot until D1 is revisited).*
* (a) Everything in 6.1, in the version string and the reuse key: the upstream template
  verbatim, the upstream `max_new_tokens`, the model's own context window, greedy decoding.
* (b) Pin weights and engine only.

*Recommend (a).*

**D6. Quantization.**
*Status: not decided (moot until D1 is revisited).*
* (a) bf16 where it fits the cap (1.3B); otherwise one fixed 8-bit format, published by recipe
  and sha256. This excludes the 22B Ref model (about 23 GB at 8-bit).
* (b) 4-bit everywhere. It is cheaper (9.4) but measures the quantizer as much as the model.
* (c) Each model's best format.

*Recommend (a).* All cost figures in the summary and in D11 are at (a).

**D7. Hosted APIs and agentic CLIs.**
*Status: not decided (moot until D1 is revisited).*
* (a) Exclude them from every table and page.
* (b) An unranked appendix on `/ai/`, "not reproducible, not comparable". Only after the owner
  reviews the provider's data-handling terms, with anonymized inputs and recorded CLI version,
  settings and cost, and never in a table with pinned models.
* (c) Treat them like pinned models.

*Recommend (a) now.* The line is **pinning**: no input of a hosted run can be named by a hash
or rerun by a third party. Determinism is not the line, since pinned models on mixed CPUs are
not bit-stable either (6.3). Contamination is a weak argument here, because M1 is already
public with its sources and truth (6.6).

**D8. Contamination reporting.**
*Status: not decided (moot until D1 is revisited).*
* (a) Per-row first-appearance dates of function bodies (7.3), every metric split into
  post-release and possibly-seen strata, and the recall indicators (7.4).
* (b) The per-model record of 7.2 as the floor: base, datasets, first upload date, repository
  creation dates of the projects, and a label per model. Plus the recall indicators (7.4) and
  the identifying-text flags (5.1), which are cheap.
* (c) Nothing beyond the README's caveat.

*Recommend (b) now.* For LLM4Decompile, the declared-domain post-release stratum is about 0
rows, and 38 rows at most overall, outside the domain. (a)'s cost (a raw-source fingerprint or
per-revision preprocessing, a similarity threshold, 20 upstream clones) buys nothing for the
only registrable family. Do (a) when a model's domain contains post-release rows.

**D9. Metrics shown and required pairing.**
*Status: not decided (moot until D1 is revisited).*
* (a) GED, Joern GED, strict, recompile, constants and strings recall and precision, and calls
  and member-access recall. Types are omitted with the reason. GED is never shown without
  recompile, strict and constants/strings precision on the same rows. No composite, no Union
  headline, no ranking.
* (b) GED only.
* (c) Add an identifier-name metric now.
* (d) Add call precision as a new metric, restricted to where inlining cannot explain an extra
  call (for example O0, or calls the binary does not import). This is a separate new-metric
  decision.

*Recommend (a)*, with (d) left for its own RFC. Static only; differential execution stays out.

**D10. Scorer path for outputs without line mappings.**
*Status: not decided (moot until D1 is revisited).*
* (a) An `AI_SCORING` axis in `scoring_files.rs` and `build.rs`. One PR carries the
  `dataset.rs` and `score.rs` refactor, the new failure kinds and the `truncated` field in
  `taxonomy.rs` and `rows.rs`. That moves the C id **once**, and it lands before M1's first
  publication. B's outputs are delivered out of band with an env-file digest (8.5), and the
  harness is not touched.
* (b) A flag inside `dataset.rs`, so every later AI change moves the C id.
* (c) Keep the gate, so every AI row fails.

*Recommend (a).* The loss of the function-ownership check (8.4) is disclosed on the page.

**D11. Scope of rows.**
*Status: not decided (moot until D1 is revisited).*
* (a) x86-64 sample rows (228). The headline is the 77 rows inside the model's declared domain
  (architecture, compiler and optimization from its card: x86-64, GCC, O0-O3). The other 151
  are shown apart as "outside the declared domain". A domain is declared from the card before
  results, never chosen after.
* (b) The declared domain only (77 rows), with nothing else run.
* (c) All 910 rows, with out-of-domain architectures as `fail`.
* (d) M1-wide. At 6.7B 8-bit that is 3-8 days of the whole cap for x86-64 and 12-33 days for all
  of M1.

*Recommend (a)* (9.5-25 runner-hours at 6.7B 8-bit). The 77-row headline has wide intervals, and
the page reports them. (b) is the cheaper fallback (3-9 h).

**D12. Limits and failures.**
*Status: not decided (moot until D1 is revisited).*
* (a) AI-track limits declared before any result:
  * 600 s per function;
  * a per-binary limit of (requested functions × 600 s), capped at 270 minutes, with one binary
    per job, so a sample binary of 20 functions (200 min) finishes inside the 290-minute
    deadline;
  * the upstream `max_new_tokens` and the model's own context window (D5).

  Context overflow, truncation and timeout are `fail` with their own names, and the job
  deadline stays `infrastructure_error`. Long generations hit the time limit before the token
  limit (9.4), and the page reports both counts.
* (b) Today's limits (300 s per function, 1,800 s per binary). These cut most 6.7B sample
  binaries (6.4).
* (c) 1,200 s per function, with the sample's functions split across several jobs per binary.
  This is new code in the request path. Whether it touches HARNESS files was not checked.

*Recommend (a).* The limits are part of the AI table's definition and of its reuse key.

**D13. Where it runs.**
*Status: not decided (moot until D1 is revisited).*
* (a) GitHub-hosted 4-vCPU runners, through a manually dispatched workflow, never inside a
  sweep, with `max-parallel` small enough to leave the shared cap of 40 for sweeps.
* (b) Azure `D4as_v4`, for the calibration only.
* (c) GPU or self-hosted runners.

*Recommend (a).* (b) stays unused unless GitHub runners prove unusable. (c) is excluded by the
standing constraint.

**D14. Roster rule for AI tools.**
*Status: not decided (moot until D1 is revisited).*
* (a) The same rule as every tool: registered in `ci/tools.json` (with `"llm": true`) and an
  upstream commit in the last 365 days at publication. In addition: weights downloadable at
  the pinned commit, a published prompt template, and licence terms reviewed by the owner
  before registration (section 6.7: DeepSeek License Attachment A, output terms, the empty
  22B licence).
* (b) Drop the 365-day rule for weights, on the grounds that a pinned file does not rot.

*Recommend (a), with no special treatment.* Consequence, stated plainly: today only
LLM4Decompile passes (last commit 2026-02-12). It stops passing around **2027-02-12** unless
upstream commits again. ReSym (2025-04-10) and DeGPT (2024-09-08) fail now. Idioms is at exactly
365 days and has no licence. Together with D7 (no hosted models) and no IDA, the track has one
family for its whole first life (D1).

**D15. Who writes and reviews the AI adapters.**
*Status: not decided (moot until D1 is revisited).*
#95 D15 required that Fission's track adapters be authored or reviewed by someone other than the
Fission maintainers, and no mechanism has been chosen. Inherited as is, that rule can block a
project with one maintainer indefinitely. Its conflict-of-interest rationale only partly applies
here. Fission is not an AI tool and has no row in the AI table. A biased AI adapter could still
flatter or hurt AI tools relative to the conventional reference rows, so some check is
warranted.
* (a) An independent author or reviewer is required before publication (it may block).
* (b) No independent reviewer is required. Instead:
  * the adapter's inputs, template and settings are fixed by D5 (verbatim upstream, nothing
    chosen by FreshBench);
  * the exact text given to the model for every row is published next to its output, so anyone
    can audit it;
  * the model's upstream authors are invited to review the adapter;
  * no setting changes after any sample result exists.
* (c) No extra rule.

*Recommend (b).* It replaces a reviewer who may not exist with inputs that anyone can check.

## 13. Implementation order and what stays out

Deferred with D1 = (b): this order applies only if D1 is revisited.

| step | content | changes scorer ids? |
|---|---|---|
| 0 | owner answers D1-D15 | no |
| 1 | `ci/sample_others.py` refuses `"llm": true` tools; registry `ai` block for `"llm": true` entries (pins, template, base tool, boundary tool, declared domain); the other gate and sweep refusals already exist | no |
| 2 | owner licence review (6.7) for End v1.5 1.3B and 6.7B and Ref v2 1.3B and 6.7B | no |
| 3 | AI scoring profile in one PR: `AI_SCORING` in `scoring_files.rs` and `build.rs`, the `dataset.rs` and `score.rs` refactor, the new failure kinds and `truncated` in `taxonomy.rs` and `rows.rs`, the identity test; before M1's first publication (D10) | C id once; afterwards AI changes move only the AI id |
| 4 | calibration: LLM4Decompile-End 1.3B v1.5, 20 functions, one runner. Publish measured time per function, tokens, repeatability (6.3) and the identifying-text flags (5.1), and replace section 9's estimates | no |
| 5 | End v1.5 (1.3B, then 6.7B) on the 228 x86-64 sample rows; `/ai/` page and its gate; contamination record (7.2) and recall indicators (7.4) | no |
| 6 | Ref v2 (1.3B, 6.7B) on Ghidra 12.2's stored and archived outputs, delivered out of band (8.5) | no |
| 7 | further models only through D14's rule; first-appearance dates (7.3) only when a registered model's domain has post-release rows | no |

**Stays out:**

* AI tools in the decompiler ranking, the boundary table, the RE tracks or any composite;
* hosted APIs and agentic CLIs, unless D7(b) is chosen later;
* differential execution, or running any output or corpus binary;
* GPU, larger or self-hosted runners;
* M1-wide AI runs;
* name/type models until a metric for them is agreed;
* any tool that needs IDA Pro (#95 10.1);
* the 22B Ref model (memory cap);
* string encryption or any other change to the binaries a model sees;
* fine-tuning, prompt tuning or few-shot examples drawn from FreshBench data, by anyone acting
  for FreshBench;
* fixups of model output: no re-prompting, truncation repair or declaration injection.

## 14. What was not verified

* **Nothing was run.** No weights or datasets were downloaded and no model was executed. All
  times, token counts, memory figures and costs in section 9 are estimates, based on the one
  published benchmark table quoted and on the stated assumptions. The runners may be up to
  about 2× slower than assumed (2 physical cores).
* The CPU models behind GitHub's public runners and `D4as_v4` (from memory).
* Whether GitHub-hosted minutes on public repositories are free (from memory).
* Project ages: the dates in 7.1 are GitHub repository creation dates (`created_at`, read from
  the API), not the age of the code. Code may be older, for example after an import. No
  per-function date exists.
* LLM4Decompile:
  * the 33B End model's repository (none found) and the 1.3B and 6.7B Ref bases;
  * the 9B base, for which only the GitHub README says Yi-Coder-9B;
  * whether the 22B Ref model is Codestral-derived (architecture, size and conversion script
    suggest it) and so under a non-production licence;
  * training-data sources and dates beyond "15B tokens", "2B tokens" and "10% of
    Decompile-Bench";
  * whether the card's MIT metadata or the DeepSeek License file governs, and the licence's
    terms on outputs;
  * which objdump version the training data used.
* ReSym's base model and input decompiler (from memory: StarCoder family and IDA Hex-Rays).
* GenNm's venue (from memory: NDSS 2025) and any release.
* DeGPT's model (third-party slides say GPT-3.5 and GPT-4).
* DeepSeek-Coder's pretraining cutoff (from memory: early 2023).
* Whether the evaluate workflow can confine an adapter to its own input files (5.1).
* Whether splitting one binary's requests across jobs (D12(c)) touches HARNESS files.
* Output quality of 8-bit vs 16-bit weights for code models (from memory).
* DecBench's numbers are quoted from its issues and pull requests, not reproduced.
