# Performance: coalesced artifact collection (#94, phase 4)

The publication gate and pages build use `ci/fetch_artifacts.py` to read selected
members of GitHub Actions ZIP artifacts, skipping decompiler text. Previously
each selected member independently requested its local header and compressed
payload, including a 512-byte allowance, even when the directory tail had
already downloaded those bytes.

The collector now groups adjacent selected local records in directory order
into one range of at most 4 MiB per artifact worker. A skipped member or
directory ends a batch; a large record, padded gap or nonmonotonic directory
uses the individual reader. Normal local record boundaries come from the next
local header or the start of the central directory. A cached 256 KiB ZIP tail
serves later bounded reads (including partial overlaps); a large individual
read uses the original path rather than allocating another large buffer.
The initial directory tail can still contain skipped bytes as before.

Every selected member still passes the same decompression, size and CRC
checks. The extraction order, path checks including skipped names, manifest
provenance, status/refusal decisions, file names and skip patterns are
unchanged. The collector does not modify any scorer, benchmark target,
evaluation timeout, metric, cache/provenance or publication eligibility.

## Local reproducible measurement (2026-12-10)

From a checkout with this change:

```sh
git show 57988b46570b16643585d3eaf61a4386357abe66:ci/fetch_artifacts.py > /tmp/fetch_artifacts_before.py
python -m ci.bench_fetch_artifacts --baseline /tmp/fetch_artifacts_before.py --repeats 5 --delay-ms 5
python -m ci.bench_fetch_artifacts --baseline /tmp/fetch_artifacts_before.py --layout sparse --repeats 3 --delay-ms 5
python -m unittest ci.test_fetch_artifacts
```

The benchmark uses a local HTTP range server, a fixed PRNG seed (94),
one worker, 256 selected 4 KiB members and 2 MiB of skipped payload. The
dense layout has two contiguous runs separated by one skipped member; the
sparse layout alternates every selected member with a skipped member.
Both variants extract into fresh directories and compare every extracted
file SHA-256 to the independent fixture. The request count includes the
one-byte storage size probe; the collector's byte total excludes that probe
as before. Process CPU time includes the local server and client. Runs
alternate baseline/head order. Python 3.12.16, Linux x86-64, AMD EPYC 9V74,
5 ms artificial delay per blob request.

| Layout | Version | Median wall (s) | Median CPU (s) | Blob requests | Fetched bytes |
| --- | --- | ---: | ---: | ---: | ---: |
| Dense (5 runs) | Base | 1.7546 | 0.3393 | 258 | 1,455,780 |
| Dense | Head | 0.0358 | 0.0159 | 4 | 1,079,462 |
| Sparse (3 runs) | Base | 1.7004 | 0.3625 | 258 | 1,454,226 |
| Sparse | Head | 1.4299 | 0.1918 | 240 | 1,248,544 |

Dense wall samples: base 4.3732, 1.7503, 1.7698, 1.6532, 1.7546 s;
head 0.0644, 0.0526, 0.0330, 0.0318, 0.0358 s.
Sparse wall samples: base 1.7004, 1.7230, 1.6947 s;
head 1.4011, 1.5822, 1.4299 s.

Every selected file was byte-identical to the fixture in both variants.
The request-count regression tests fail on the baseline (83 versus at most
5 for the coalescing test, 4 versus 2 for the tail test); all 35 artifact
collection tests pass on head, including existing sweep provenance,
failure/refusal and shell integration tests.

These are **synthetic collector-only measurements**, not real GitHub
egress, full-sweep, scorer, peak RSS or runner-minute measurements. The
dense case is intentionally favorable to coalescing; the sparse case shows
the constrained benefit when skipped members forbid coalescing. Actual
runner savings require the same pinned sweep/artifact set measured on CI;
no new official sweep or publication is triggered by this change.
