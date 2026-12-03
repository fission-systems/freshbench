"""How a child process ended, in the words FreshBench writes for the calls it runs.

`freshbench` appends `[signal: 9 (SIGKILL)]` or `[exit status: N]` to the text of
every failed call it ran itself (crates/freshbench/src/adapters.rs `run_measured`).
An adapter that runs the tool as a child and catches its death must say it the
same way, because the harness decides from that text whether a kill at the job's
memory cap (SIGKILL) is the tool's own result (`adapters::is_oom_kill`): an
adapter that writes `exited -9` under exit status 0 would otherwise pass for the
tool's own failure.
"""
import signal


def ended(returncode):
    """`[signal: 9 (SIGKILL)]` for a child killed by a signal (subprocess gives a
    negative return code), `[exit status: N]` for a nonzero exit, `` for success
    or no return code."""
    if returncode is None or returncode == 0:
        return ""
    if returncode < 0:
        try:
            name = signal.Signals(-returncode).name
        except ValueError:
            name = f"signal {-returncode}"
        return f"[signal: {-returncode} ({name})]"
    return f"[exit status: {returncode}]"
