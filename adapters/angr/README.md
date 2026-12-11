# Local timeout diagnosis (issue #41)

For a local reproduction with the pinned angr environment, set
`FB_ANGR_PROFILE_DIR` to an existing writable directory before invoking this
adapter directly with the usual --binary, --addresses, --elf-base and --out.
Do not enable on official timing runs. Each process creates a separate
angr-*.jsonl file, with the binary path, PID, stage and exact requested address.
No source, decompiled text, or variable contents enter this log.

Project construction, CFGFast, Decompiler (including codegen text retrieval),
and evidence extraction are recorded separately. The latter has nested stages
for line mappings and get_unified_local_vars; their durations overlap the
parent and must not be summed with it. Each stage has a flushed begin marker
and an end marker with wall and process CPU nanoseconds and status. A begin
without a matching end indicates where an interrupted process stopped, not
proof of a tool bug. Use an external bounded timeout for the reproduction.
The output JSONL, limits, requested addresses, and error handling are unchanged.
No production timeout policy or tool pin changes. A missing/unwritable log
directory disables diagnostics rather than changing the result.
