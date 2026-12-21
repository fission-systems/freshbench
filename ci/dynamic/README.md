# The dynamic track's instrument

`docs/rfc-dynamic-analysis.md` sections 4.2 to 4.7. These files run one workload of
the dynamic track in the sandbox and leave its records behind; `freshbench dynamic b1`
scores them. Nothing here runs outside `run.py`'s containers, and no static track
reads anything it writes.

| file | what it is |
|---|---|
| `Dockerfile`, `build_image.sh` | the image: qemu-user built from source with plugins, the plugin, the guest sysroots, GDB and LLDB. Every input is pinned in `ci/pins.env` (`DYN_*`): the base image by digest, every Debian package by version from one snapshot, QEMU by the SHA-256 of its release tarball. |
| `qemu/*.patch` | FreshBench's patches to QEMU; each one says why. `getrandom-seed.patch` answers a guest `getrandom(2)` from `-seed` instead of the host; `tsc-guest-count.patch` makes x86's time stamp counter count the guest's reads instead of host cycles. |
| `plugin/shadow.c` | the truth: a read-only TCG plugin that keeps a shadow call stack and writes the record. |
| `run.py` | one run in the sandbox: a count run, the reference run, or a run with a debugger. |
| `qualify.py` | the qualification of the corpus `d1` under `selection/d1/rule.json` (below); `.github/workflows/qualify-d1.yml` runs it on both hosts. |

## Build and run

```bash
ci/dynamic/build_image.sh freshbench-dyn:dev
# the stops (RFC 4.4): a count run with a stop at every function start, then the choice
ci/dynamic/run.py --image freshbench-dyn:dev --binary B --arch x86_64 --count \
    --stops "$(freshbench dynamic starts --twin B.unstripped)" --budget 2000000000 --out out/count
freshbench dynamic stops --count out/count/truth.rec --twin B.unstripped --binary B --n 8
# the debugger-free reference run, then one run per debugger, with those stops
ci/dynamic/run.py --image freshbench-dyn:dev --binary B --arch x86_64 \
    --stops 0x401250@1,0x401250@5,0x401240@1 --budget 2000000000 --out out/ref
ci/dynamic/run.py --image freshbench-dyn:dev --binary B --arch x86_64 \
    --stops 0x401250@1,0x401250@5,0x401240@1 --budget 2000000000 --tool gdb --out out/gdb
freshbench dynamic b1 --reference out/ref/truth.rec --run out/gdb/truth.rec \
    --tool out/gdb/tool/tool.jsonl --twin B.unstripped
```

`B` is the stripped file the debugger sees; the stops are virtual addresses of `B`'s ELF
file, chosen before any tool runs (RFC 4.4). `0xV@K` stops at activation K of the
address only, `0xV` at every activation. A debugger skips the other activations with its
own ignore count and reports its own count of the breakpoint's activations (`"hit"`),
which is compared with the plugin's. The program gets a read-only copy of `B` (files from
the corpus store carry no mode) and of each `--input` file, under `/w/in/`. `--twin` is the unstripped file of the same
build: its symbol table gives `main` (where a backtrace is cut) and its DWARF call sites
are the static truth the shadow stack is audited against (below). `run.py` and
`freshbench dynamic` refuse to start while `FRESHBENCH_SENTRY`, `FISSION_SENTRY` or `SENTRY_DSN` is set.

## What a run pins

* qemu-user with `-one-insn-per-tb`, a CPU model per architecture (`run.py` `ARCHES`;
  AArch64 runs on `cortex-a57`, a core without pointer authentication, because QEMU's
  gdbstub reports the PAC masks differently from a Linux kernel), `-seed 1` for
  `AT_RANDOM` and `getrandom(2)`, `env -i LD_BIND_NOW=1`, the program read-only, stdin
  from `/dev/null`. RDRAND, RDSEED and AArch64's RNDR come from QEMU's generator, which
  `-seed` pins; `rdtsc` counts the guest's reads (`tsc-guest-count.patch`).
* The sandbox: no network, no capabilities, no privilege gain, a read-only root, an
  unprivileged user, PID and memory limits. The plugin writes the record to a FIFO it
  opens before the guest starts and then unlinks; a reader container streams it out,
  and a guest syscall that names the record's descriptor ends the run as untrusted.
* A guest instruction budget bounds the program; `--wall-timeout` only guards the
  infrastructure.
* Addresses are stored module-relative and stack values relative to the initial SP (RFC
  D8 (a)), so host address randomisation stays on.

## The record

One event per line; `plugin/shadow.c` documents the format (`V freshbench-shadow 1`).
`S` is a stop with the shadow stack, `H` a count run's activations of one stop address, `K` a return the shadow stack did not predict
(every later stop is a truth conflict), `N` a workload that is not measured (threads, a
signal handler, network, an unpinned time source, an exhausted budget), `G` a record that
cannot be trusted, `C` the return address of a call in the program, `X` the module map,
`E` the end. A record without `E` is incomplete and refused.

The record cannot be written from the guest unnoticed: a syscall that names its
descriptor (as any descriptor argument that can write: `write` and friends, `dup2`,
`dup3`, `tee`, `splice`, `copy_file_range`, `close_range`), `io_uring`, or an `open` that
returns the record's own pipe (`/proc/self/fd/N`) ends the run with `G`. Opening anything
under `/proc`, `/sys` or `/dev` other than `null`, `zero` and `full` is an unpinned source.

**Audit.** `freshbench dynamic b1` checks every program frame of a stop, up to the cut,
against the return addresses of the twin's `DW_TAG_call_site` entries (tail calls return
nowhere and are left out). A frame that is none of them makes the stop a truth conflict.
Calls the run executed that DWARF does not have (`_start`'s call into libc: `crt1.o` has
no DWARF) are listed in the report as `calls_without_static_truth`. A workload must be
built with `-g` at `-O1` or above, where GCC emits call sites; at `-O0` every stop
with a program frame below it is a truth conflict.

## Known limits

* `time`, `gettimeofday`, `clock_gettime`, the ARM generic timer and `rdpid` are not
  pinned: a workload that uses them is `not_measured`. `getrandom` and `rdtsc` are pinned,
  because glibc's start-up uses them in every program.
* On 32-bit ARM, glibc's `longjmp` returns through `bx lr` to `setjmp`'s caller, which
  the shadow stack cannot predict: the stops after it are truth conflicts.
* B3 (step and `finish`) is not driven yet: a `finish` can be cut short by another stop's
  breakpoint and needs its own design.
* Two of 84 LLDB runs of the probe on x86_64 stopped right after attaching, at the
  dynamic loader's entry, with a breakpoint reason although no FreshBench breakpoint is
  there. The driver ends such a run as an error (every stop `unknown`); it does not
  continue past it. The cause is not known.

## Qualification of `d1`

A workload enters the corpus `d1` only after runs on two host architectures give
identical normalised truth (`AGENTS.md`). `selection/d1/rule.json` is the rule, fixed
before any run: every M1 stripped binary that is a program, as built (D11), with the
rule's argv and inputs (none in the first wave), budget and N. No workload is picked by
hand. `qualify.py run` is one host's half for one (arch, compiler): for each candidate in
the rule's hash order, a count run, the stops, and the reference run, each held to the
gate (exit 0, measured, under the budget); `qualify.py decide` admits a workload when every
host of the rule measured it, chose the same stops and wrote the same normalised truth in
both runs (`freshbench dynamic same-truth`), and gives every candidate of the rule a
verdict, an infrastructure verdict for a job that left nothing. `--limit K` is a local
trial and is never decided. `qualify-d1.yml` (manual) runs both halves on
`ubuntu-24.04` and `ubuntu-24.04-arm` and leaves `qualification.jsonl` and
`workloads.jsonl` as an artifact; the corpus `d1` is written from them in a reviewed
change.
