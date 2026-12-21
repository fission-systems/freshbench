# RFC: a dynamic-analysis track for debuggers

Status: **proposal, not implemented, and it conflicts with a hard invariant.** `AGENTS.md`
says: "No corpus binary is executed. The benchmark is static analysis only." `SECURITY.md`
builds its threat model on the same rule. This RFC proposes an exception for one separate
track and corpus. Nothing in it may be built until the owner decides D1 (whether FreshBench
executes programs at all) and approves the replacement wording in section 6. This RFC changes
no scoring code, adapter, registry entry, workflow, `AGENTS.md` or `SECURITY.md` text.
Repository facts are as of `origin/main` at `da222e6` (2026-12-16).

Update (2026-12-21): `AGENTS.md` now carries the dynamic track's rules and `dynamic.rs` scores
B1 and B3. The B1 instrument is in `ci/dynamic/` (its README), with the drivers
`adapters/gdb/dyn` and `adapters/lldb/dyn` and the command `freshbench dynamic b1`. Where the
probe settled a question differently from this text: `getrandom` and x86's `rdtsc` are pinned
by QEMU patches (`ci/dynamic/qemu/`), because a plugin that wrote the guest's buffer would
break the read-only plugin of 4.3; `time`, `gettimeofday` and `clock_gettime` stay
`not_measured`; the static audit checks each stop's program frames against the DWARF call
sites of the unstripped twin; addresses follow D8 (a), with host address randomisation on; the budget is the
plugin's own instruction count; AArch64 runs on `cortex-a57`, without pointer authentication.
The corpus `d1`, its two-host gate, a page and B3 are not built.

Update (2026-12-21, later): the two-host gate is built (`ci/dynamic/qualify.py`,
`.github/workflows/qualify-d1.yml`, the rule `selection/d1/rule.json`); the corpus `d1` is
written from its first run. Stops follow 4.4 as `0xV@K` (the plugin records only the chosen
activations; a count run gives `h`; `freshbench dynamic stops` orders the boundary track's
function starts by SHA-256 of `"<binary sha256> 0x<start>"`). A survey of M1 found that most
programs need arguments or inputs; the first wave's rule therefore runs every M1 program with
no argument and no input, and D9's N is 8 and the budget 2,000,000,000 instructions for every
workload. Workloads with arguments, inputs or a driver need their own rule.

Related: [`rfc-debug-tracks.md`](rfc-debug-tracks.md), the companion RFC in a separate pull
request, measures without executing anything the analyses a debugger relies on (unwind
information and variable locations). This RFC measures the debuggers themselves, which requires
running the program they debug. [`rfc-re-tool-tracks.md`](rfc-re-tool-tracks.md) section 2
("Differential execution is not proposed") stays true for the static tracks.

## Contents

1. [Summary](#1-summary)
2. [Standing rules: kept and changed](#2-standing-rules-kept-and-changed)
3. [Scope](#3-scope)
4. [Design](#4-design)
5. [Metrics](#5-metrics)
6. [Proposed `AGENTS.md` changes](#6-proposed-agentsmd-changes)
7. [Feasibility probe](#7-feasibility-probe)
8. [Other files affected](#8-other-files-affected)
9. [Risks](#9-risks)
10. [Decisions requested](#10-decisions-requested)
11. [Appendix: files](#appendix-files)

## 1. Summary

The track would measure how well a debugger works on a stripped binary: whether its backtrace
is right, and whether `finish` and stepping over a call stop where the program actually goes.
The design keeps the static benchmark untouched and keeps truth independent of every debugger.

* **Separate corpus and track.** A dynamic corpus (`d1`) pins (binary sha256, driver, argv,
  inputs) tuples. Its results never enter a static table, and no static metric reads them.
* **One substrate for all four architectures.** Programs run under a pinned qemu-user build on
  an x86_64 runner, inside the confinement `ci/qualify_arch.sh` uses for untrusted build code (no
  network, no capabilities), with every result written outside anything the program can reach.
* **Truth from the emulator, not a debugger.** A FreshBench-owned, read-only QEMU TCG plugin
  records a shadow call stack from executed calls and returns, in the same run as the debugger.
  A debugger-free reference run must give the same normalised trace. Calls inside the corpus
  binary are audited against static truth; a disagreement is a reported truth conflict, never a
  score.
* **Metrics:** B1 backtrace exactness (headline) and B3 step and `finish` correctness. B2
  breakpoint by name and variable values are secondary or pilot.
* **First tools:** GDB and LLDB, attached to qemu-user's gdbstub and driven through their APIs
  (GDB Python, LLDB SB API). Tools that need native ptrace or host instrumentation (Frida,
  DynamoRIO, Pin, Valgrind) cannot run on this substrate and are a later, separate decision.

A probe (section 7) ran a 32-line C program written for it under qemu-user 11.1.4 on all four
architectures, on one macOS arm64 host. The plugin's shadow stack agreed with GDB's backtrace,
up to `main`, on 37 of 38 stops on x86-64, i686 and AArch64; the one disagreement is a
signal-handler stop the plugin does not model.

## 2. Standing rules: kept and changed

| rule | this RFC |
|---|---|
| No corpus binary is executed; static analysis only (`AGENTS.md`, `SECURITY.md`) | **Changed** for the dynamic track only: workloads pinned in a dynamic corpus run under the pinned emulator inside the sandbox. Every static corpus and track keeps the rule (wording in section 6). |
| Identical inputs give byte-identical rows on any machine | **Kept**, with conditions: rows store module-relative addresses and SP-relative stack values; a guest instruction count bounds a run; threads, asynchronous signals, unpinned time and randomness make a workload `not_measured`; a workload enters only after two host architectures give the same normalised truth. |
| Truth is independent of tool output; no tool is an oracle | **Kept.** Truth is the emulator's record of executed instructions, evaluated by FreshBench code. GDB and LLDB are measured, never truth. |
| Missing, crash, timeout and unsupported stay distinguishable | **Kept.** Per-stop statuses in a dynamic module of their own (section 4.7), not in `rows.rs`. |
| All tools are compared on the same rows | **Kept.** Stops are chosen from the corpus and the reference trace before any tool runs. |
| Every published number carries provenance | **Kept.** A row names the workload tuple, emulator, plugin, sysroot and image digests and the tool version. |
| No decompiler-specific paths; never favour Fission | **Kept.** One driver contract for every debugger. |
| Telemetry: instrumented runs refused | **Kept and extended**: the dynamic command refuses to start while `FRESHBENCH_SENTRY`, `FISSION_SENTRY` or `SENTRY_DSN` is set. |

## 3. Scope

**In scope (first wave):** debuggers that can attach to a gdbstub: GDB and LLDB, later radare2,
Rizin and others whose gdb-remote support works on all four architectures (unverified per
tool). Each needs a full registry entry and pins, like any registered tool.

**Out of scope here:**

* Tools that need a native process: Frida, DynamoRIO, Pin, Valgrind, rr. qemu-user does not
  emulate `ptrace`, and these tools would instrument the host QEMU process instead of the guest.
  Native runs need an arm64 runner for AArch64 (and possibly ARMv7), a native truth tracer and
  proof that the native path matches the emulated one (glibc ifunc and CPUID dispatch differ).
  rr cannot run on hosted runners at all: they expose no PMU.
* Commercial debuggers (licence and publication terms, as for commercial decompilers).
* Coverage tools (drcov and similar): a second wave, only for tools on the same substrate.

**What the track measures, stated on its page:** "a debugger attached to qemu-user's gdbstub",
not native ptrace debugging.

## 4. Design

### 4.1 Corpus `d1`

* `d1` has its own `corpus.json` declaring `"execution": "sandboxed"`; no other corpus may
  declare it. A row is a workload: (binary sha256, driver, argv, input files, stop set).
* Binaries are M1 binaries, byte-identical, as-built stripped. M1 binaries are executed only as
  part of a `d1` workload, never as part of M1. A second condition with unwind tables removed
  is D11: `boundaries.rs` builds that variant "for static analysis only" (its comment at line
  141), and running it needs its own qualification; the probe did not run it (section 7).
* M1 has 20 projects. Most executables need inputs or devices (audio files, a display, a
  network, USB, a terminal; judged from the project names, not run). Libraries need a driver: a
  separate program, built in the pinned image, that links the unchanged M1 shared object. A
  driver may be a project's own test program or a fuzz-harness `main` fed one pinned seed.
* **Qualification gate.** A workload enters `d1` only if it exits 0 offline, stays
  single-threaded, installs no signal handler, uses no unpinned time or randomness (section
  4.2), stays under the guest instruction budget and gives identical normalised truth traces on
  `ubuntu-24.04` x86_64 and `ubuntu-24.04-arm`. A failed qualification is kept as evidence, as
  for corpus candidates today.
* Licences: running GPL code is unrestricted; distributing a driver linked to a GPL library
  makes the combination GPL. Seed corpora carry their own licences.

### 4.2 Substrate

* qemu-user, pinned by version and built from source with plugins in a pinned image, with a
  pinned guest sysroot (B1 unwinds through libc). One linux-user target per architecture.
* Pinned per run: `-cpu`, `-seed` (`AT_RANDOM`), an `env -i` environment, argv, working
  directory, pipes instead of a terminal, read-only inputs. The probe found that one added
  environment variable moves SP by 16 bytes.
* **Time and randomness.** `-seed` covers only `AT_RANDOM`. `time`, `gettimeofday`,
  `clock_gettime` and `getrandom` are answered with fixed values by the plugin's syscall filter
  (QEMU plugin API; unverified in practice), and `/dev/urandom` is absent from the guest view. A
  workload that reads the time stamp counter or another unpinned source is `not_measured`.
* **Address randomisation.** In the probe without `setarch -R`, 32-bit guests gave identical
  truth across runs and 64-bit guests did not (they inherit host ASLR). Two options (D8):
  (a) store every address as (module, offset) from a module map the plugin builds from
  `openat`/`mmap`, and SP relative to the initial SP: needs no host change and works under
  gVisor, but the probe did not test it with randomisation on; (b) disable randomisation with
  `setarch -R`, which needs a seccomp profile that also allows `personality(ADDR_NO_RANDOMIZE)`
  (the probe's `seccomp-norand.json`; Docker's default profile refuses it). The probe's
  comparison runs used (b).
* Budget: a guest instruction count (QEMU's `stoptrigger` plugin), never wall time. An exhausted
  budget is `not_measured`. A wall-clock timeout exists only as an infrastructure guard; hitting
  it is `infrastructure_error`.
* Refused at run time, making the workload `not_measured` with the reason: `clone` (QEMU runs
  guest threads as host threads with no ordering guarantee), `rt_sigaction` with a handler,
  network syscalls.

### 4.3 Truth

* The plugin is FreshBench code, read-only by contract: QEMU's plugin API can write registers,
  memory and the PC, and review must check it never does.
* **Classification is by instruction bytes**, per architecture: x86 `call` (relative and
  indirect) and `ret`/`ret imm16`; AArch64 `bl`, `blr` and `ret`; ARM and Thumb `bl`, `blx`
  (immediate and register) and returns (`bx lr`, `pop`/`ldm` with `pc`). A call is taken when
  the next executed instruction is its target (for a conditional ARM `bl`, when it is not the
  fall-through). The plugin decodes with QEMU's own decoder; that makes the decoder part of the
  instrument, so it is pinned with QEMU and audited (below).
* **Shadow stack.** On a taken call, push (return address, SP after the call). After every
  executed instruction (the plugin runs with `-one-insn-per-tb`, so per instruction): on a
  return-class instruction, the next PC must equal the top return address, which is then popped;
  and every frame whose recorded SP lies below the current SP is popped (the stack grows down on
  all four architectures). This handles tail calls and
  `longjmp`; both were confirmed in the probe. A return to any other address is
  `truth_conflict`.
* **Snapshots** at stop PCs: registers, and the memory the metrics need.
* **Same run plus reference run.** Truth is recorded in the run the debugger is attached to. A
  debugger-free reference run must give the same normalised trace; a difference marks the stop
  `perturbed` for that tool (the debugger changed the program).
* **Audit, limited to the corpus binary.** Each taken call whose call instruction lies in the
  corpus binary is checked: a direct call against the per-site call truth that
  [`rfc-debug-tracks.md`](rfc-debug-tracks.md) section 7 adds to the re-truth pack (so `d1`
  depends on the re-truth rebuild, which has not been dispatched); an indirect call against "the
  unstripped twin has an indirect call instruction at this address" (the twin's disassembly,
  used as an audit only). A failed check is `truth_conflict`. Calls inside libraries and
  `ld.so` are not audited; frames they push are compared by (module, offset) and counted
  separately in the report.
* **Not modelled:** signal frames, `setcontext`, hand-written assembly that manipulates the
  stack. The qualification gate keeps signal handlers out; workloads using the others are
  `not_measured`.
* **Inlining:** a stripped binary has physical frames only, so only physical frames are scored.
* **Integrity.** qemu-user is not a security boundary: the guest's file system calls reach the
  host directly. The plugin therefore writes truth to a file descriptor the harness opens before
  the guest starts (a pipe to a process outside the guest's container), the guest sees a
  read-only root plus a private scratch directory, and the debugger's output goes to its own
  container. Nothing the program can write is read back as a result. The probe did not do this
  (it wrote truth into the guest's working directory).

### 4.4 Stops

Chosen before any tool runs, from the corpus and the reference trace only, and pinned in the
manifest:

1. Order the binary's truth function starts by SHA-256 of (binary sha256, start address in hex).
2. Walk that order and keep the first N functions the reference trace enters (N pinned per
   workload, D9).
3. For each, stop at its first activation and at activation `ceil(h / 2)`, where `h` is its
   activation count in the reference trace.
4. For B3, also stop at the first executed direct call instruction inside each kept function.

A debugger is told a stop as an address (and for B2 as an exported name), never through symbol
files.

### 4.5 Tool contract

A driver adapter (`adapters/<tool>/dyn`) starts the tool against the gdbstub port with the
stripped file that is being executed, sets the given stops, and at each stop writes one JSON
line: the frames the tool reports (PC per frame), and for B3 the PC and SP after `finish` and
after stepping over the call at the stop. It adds no analysis, as decompiler adapters today.
Driving is through each tool's API: GDB's Python API (GDB/MI is documented as "still under
construction"), LLDB's SB API.

### 4.6 Sandbox

* The confinement of `ci/qualify_arch.sh`: `--network none --cap-drop ALL
  --security-opt no-new-privileges`, PID and memory limits, a timeout, plus the integrity rules
  of section 4.3. Running a built program under qemu-user is the same trust class as running its
  build scripts; qemu-user is not a security boundary, so the container is.
* Runners: `ubuntu-24.04` pinned (`ubuntu-latest` moved to 26.04), x86_64 for runs, plus
  `ubuntu-24.04-arm` for the determinism gate.

### 4.7 Statuses and identity

Dynamic rows and their statuses live in a module of their own (for example `dynamic.rs`, in
`NON_SCORING`), so `MetricStatus` in `rows.rs` (a `SCORING` file) and every static scorer id
stay unchanged. Per stop: `pass`, `fail`, `not_applicable`, `not_measured`, `unknown`,
`infrastructure_error`, plus `truth_conflict` (the trace failed its audit) and `perturbed` (the
debugger changed the program's trace). The last two are reported and never scored as a tool's
failure.

## 5. Metrics

Each metric has its own table; there is no composite. B1 and B3 count discrete events against
exact truth, so they carry no bounds.

| metric | definition | status |
|---|---|---|
| **B1 backtrace (headline)** | Per stop, the frame list is the stop PC followed by each caller's return address, Thumb bit cleared, each as (module, offset). The tool's list must equal the shadow stack's, compared up to a pre-registered cut (D5; recommended: the first frame in `main` or, failing that, the outermost frame in the corpus binary). Per workload: exact stops over scored stops. Secondary: longest correct prefix over truth depth. | exact |
| **B3 step and `finish`** | At a stop on a direct call instruction: after stepping over it, the next stop is that call's return address with the SP the shadow stack records at the return event. After `finish` at a stop inside an activation: the next stop is the instruction after that activation returns, with the SP observed at its return event (this covers callee-popped arguments such as i386 struct returns). If the activation exits, `longjmp`s out or does not return within the budget, the stop is `not_applicable`. | exact |
| B2 breakpoint by name | Stops on an exported name correspond one-to-one, in order, to the activations the trace records. Under a gdbstub QEMU implements breakpoints, so this mostly tests name resolution and prologue skipping. | secondary |
| Variable values | Values a tool shows, compared with the unstripped twin's DWARF locations evaluated by FreshBench (gimli) on the snapshot. DWARF can be wrong, so this is "compiler-claimed" truth, not exact truth. | pilot only (D7) |
| Coverage | Executed blocks per module against the plugin's record. | second wave |

## 6. Proposed `AGENTS.md` changes

Only if D1 is accepted. The static rule stays in force for everything else.

**Independence**, replacing "No corpus binary is executed. The benchmark is static analysis
only.":

> The static benchmark (decompilation, boundary and RE-track rows, and every corpus whose
> `corpus.json` does not declare `"execution": "sandboxed"`) executes no corpus binary. Only the
> dynamic track (`docs/rfc-dynamic-analysis.md`) executes programs, and only the workloads pinned
> in a dynamic corpus manifest, under the pinned emulator, inside the dynamic sandbox (no
> network, no capabilities, read-only inputs, results written outside the program's reach,
> memory, process and guest-instruction limits). A binary from another corpus runs only as part
> of such a workload. Dynamic results are never mixed into a static table, and no static metric
> reads them.

**Determinism**, added:

> Dynamic rows record module-relative addresses and SP-relative stack values, never
> host-dependent absolute addresses. A workload enters a dynamic corpus only after runs on two
> host architectures give identical normalised truth traces. A guest instruction count, not
> wall time, bounds a workload. A thread, a signal handler, an unpinned time or randomness
> source or an exhausted budget makes the workload `not_measured` with its reason.

**Ground truth**, added:

> Dynamic truth is the emulator's record of executed instructions (shadow call stack, register
> and memory snapshots), evaluated by FreshBench's own code. It never comes from a debugger's
> output, including GDB and LLDB. The emulator, its plugin and the guest sysroot are a pinned
> measuring instrument; calls in the corpus binary are audited against static truth, and an
> inconsistency is a reported truth conflict, never a score.

**Telemetry**: add the dynamic command to the commands that refuse to start under the Sentry
variables (`adapters::refuse_instrumented_run`).

## 7. Feasibility probe

Run in Docker on one macOS arm64 host: QEMU 11.1.4 built from source (four linux-user targets,
plugins on), Debian trixie with `gdb-multiarch` 16.3 and LLDB 19.1.7. The program is
[`src/t.c`](rfc-assets/dynamic/src/t.c) (32 lines: tail calls, `longjmp`, a `qsort` callback, a
signal handler, recursion), written for the probe, built `-O2 -g -no-pie` with Debian's cross
GCC, dynamically linked and stripped, for the four architectures. No corpus binary was used.
The plugin is [`src/shadow.c`](rfc-assets/dynamic/src/shadow.c); it classifies calls by
mnemonic and checks pops at block starts, a simpler rule than section 4.3. 38 stops per
architecture.

**Not recorded or not reproducible from the assets:** the exact `docker run` lines (the
container ran with `--network none --cap-drop ALL --security-opt no-new-privileges`; the runs
with `setarch -R` needed `seccomp-norand.json`), how `syms.txt` and `mainr.txt` were produced
(`run1.sh` writes `syms.txt` from `nm` of the unstripped probe build), and the image itself, which is
**not pinned** (it installs Debian packages at build time, and its `contrib-plugins` step ends in
`|| true`). The probe shows mechanics only.

**Backtraces** up to the first frame in `main`, recomputed from the stored outputs with
[`probe/cmp_main.py`](rfc-assets/dynamic/probe/cmp_main.py). Frames outside the executable
(shared libraries, whose absolute addresses move when the gdbstub attaches on 64-bit guests)
compare as one token, so library frames are compared by count only; that makes the 17
`qsort`-callback stops lenient.

| condition | x86_64 | i686 | aarch64 | armv7 |
|---|---|---|---|---|
| GDB, stripped | 37/38 | 37/38 | 37/38 | 19/38 |
| GDB, `.eh_frame` removed from the copy given to GDB | 25/38 | 0/38 | 0/38 | 19/38 |
| LLDB, stripped | 20/38 | 20/38 | 0/38 | 0/38 |

* The miss in GDB's x86_64, i686 and AArch64 rows is the signal-handler stop, where the
  plugin's truth is wrong, not GDB.
* In the "`.eh_frame` removed" row, the program executed was the stripped file and GDB was given
  an `objcopy -R .eh_frame -R .eh_frame_hdr` copy. That differs from section 4.5 (the file
  executed is the file given).
* On ARMv7, GDB stops after two frames in Thumb leaf code: GCC emits no unwind tables for C on
  armhf (`.ARM.exidx` is 8 bytes). The truth is right (`mid` pushes `{r3, lr}`).

**Determinism** (`results/determinism/`):

* Without `setarch -R` (`run1.sh`, two runs each): i686 and ARMv7 truth identical, x86_64 and
  AArch64 different.
* With `setarch -R` (`run2.sh`): x86_64 and AArch64 identical. `-R` (reserved address space)
  failed on x86_64. Truth with and without `-one-insn-per-tb` was identical. One added
  environment variable moved SP by 16 bytes.
* With GDB attached against without (`run3.sh`, `setarch -R`): raw truth identical on i686 and
  ARMv7, different on x86_64 and AArch64 (`results/run3.out`). After library frames are
  normalised, frames and SP are equal on all 38 stops of all four architectures
  ([`probe/cmp_attach.py`](rfc-assets/dynamic/probe/cmp_attach.py)).
* Cross-host determinism was not tested: everything ran on one host.

These are toy numbers from distribution builds of the debuggers. They are not a comparison of
GDB and LLDB; they show that the two methods agree where they should and that failures are
measurable.

## 8. Other files affected

If D1 is accepted, the same PR that changes `AGENTS.md` updates:

* `SECURITY.md` (line 37: FreshBench "never executes corpus binaries"), and its threat model.
* `README.md`, `README.ko.md` and `README.zh-CN.md`, which say the benchmark is static only.
* `corpus/m1/README.md` (line 234) and the `boundaries.rs` comment at line 141, if D11 runs the
  unwind-less variant.
* `docs/rfc-re-tool-tracks.md` section 2 and `docs/rfc-recovery-semantics.md`, reworded to
  name the static tracks.
* `adapters/AGENTS.md` and `adapters/README.md`: the driver contract.
* `ci/tools.json` and `ci/pins.env`: registry entries and pins for each debugger, and a dynamic
  capability declaration.
* `.github/AGENTS.md`: the new workflow's role and confinement.

## 9. Risks

* **The emulator is the instrument.** A QEMU bug affects truth and tool alike, and call and
  return classification can be wrong. Mitigation: the audit of corpus-binary calls and
  `truth_conflict`.
* **Unaudited library frames.** Calls inside libc and `ld.so` are not audited; their frames are
  reported separately.
* **Gdbstub, not native.** Debugger behaviour over gdb-remote can differ from native ptrace.
  LLDB has a `qemu-user` platform plugin that may behave better than plain `gdb-remote`
  (unverified).
* **Cross-host determinism** was not tested at all; Azure and AWS hosted runners differ.
* **Workload cost.** Few M1 executables run offline as built; drivers must be written and
  reviewed.
* **Runtime cost** was not measured.

## 10. Decisions requested

**D1. Execution at all.** Allow program execution in FreshBench for this track, or run it as a
separate project. Recommended: allow it, only for a separate corpus and track, with the
section 6 wording.

**D2. Binaries.** Reuse M1 binaries byte-identically with drivers (recommended), or build a
separate runnable corpus.

**D3. Emulator pinning.** Build QEMU from source in a pinned image with a pinned guest sysroot
(recommended), or use distribution packages.

**D4. Truth run.** Same-run truth plus a debugger-free reference run (recommended), or a
separate truth run only.

**D5. Backtrace cut and headline.** Recommended: B1 to the first frame in `main` or the
outermost corpus frame, as the headline.

**D6. Roster.** Recommended: GDB and LLDB first; others after per-architecture gdb-remote checks;
native-only and commercial tools by later decision.

**D7. Variable values.** Recommended: pilot only, labelled "compiler-claimed".

**D8. Address randomisation.** (a) module-relative addresses only, or (b) `setarch -R` with a
custom seccomp profile. Recommended: (a) as the row format in every case, after a probe run with
randomisation on confirms it; (b) only if that probe fails.

**D9. Budget and stop count.** A pinned guest instruction count and stop count N per workload,
set from the qualification runs.

**D10. Publication.** Recommended: a separate, unranked page, like the sample page.

**D11. Unwind-less condition.** Run the variant without unwind tables as a second condition
(it then needs its own qualification and changes the `boundaries.rs` comment), or keep the
as-built stripped file only. Recommended: as-built only in the first wave.

## Appendix: files

| file | purpose |
|---|---|
| `docs/rfc-assets/dynamic/src/t.c` | probe program |
| `docs/rfc-assets/dynamic/src/shadow.c` | probe TCG plugin (shadow stack, snapshots) |
| `docs/rfc-assets/dynamic/probe/Dockerfile` | probe image (QEMU 11.1.4 from source; not pinned) |
| `docs/rfc-assets/dynamic/probe/build.sh` | build the plugin and the four probe binaries |
| `docs/rfc-assets/dynamic/probe/run1.sh`, `run2.sh`, `run3.sh` | determinism without and with `setarch -R`; GDB, GDB without `.eh_frame`, LLDB |
| `docs/rfc-assets/dynamic/probe/gdbdrive.py`, `lldbdrive.py` | debugger drivers |
| `docs/rfc-assets/dynamic/probe/seccomp-norand.json` | Docker's default seccomp profile (moby, Apache-2.0), modified to also allow `personality(ADDR_NO_RANDOMIZE)` |
| `docs/rfc-assets/dynamic/probe/cmp_main.py`, `cmp_attach.py` | the comparisons in section 7 |
| `docs/rfc-assets/dynamic/results/` | stored truth and debugger outputs, `syms.txt`, `mainr.txt`, `run3.out` |
| `docs/rfc-assets/dynamic/results/determinism/` | run-to-run, `setarch`, environment, `-one-insn-per-tb` and gdbstub-attached truth files |
