# Dynamic-track probe fixtures

`truth.x86_64`, `gdb.x86_64`, `lldb.x86_64` and `gdbnoeh.x86_64` are byte copies of
`docs/rfc-assets/dynamic/results/` of the dynamic-analysis RFC probe (branch
`docs/rfc-dynamic-analysis`, commit 934e5b28fadcc799dd47d4ea1fa4fe953001a326): a
qemu-user shadow-stack plugin's record and what GDB and LLDB reported at the same
stops, for the RFC's x86-64 probe program. They are inputs of `tests/dynamic.rs`
only. Nothing here is executed by FreshBench, and the program they were recorded
from is not in the repository.

Line format: `S pc=<stop> hit=<n> [sp=<sp>] frames=<pc>,<pc>,...` (hex, innermost
first). `E depth=<n>` closes a truth file. `gdbnoeh` is GDB on the same program
linked without `.eh_frame`.

The probe's runs were separate processes, so their shared libraries sit at different
bases; the test normalises each run with its own module map. In the real track the
truth and the tool come from one run and share the map.
