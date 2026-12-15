# Sample set: details

The README's [Sample set](../README.md#sample-set) section says what the sample is, how it is
chosen, what it is [biased towards](../README.md#sample-biases) and how to run one tool on it.
This page holds the rest, moved from the README: the measured cost of one run, the rescoring
of other tools, the sample page (`sample site`, not published) and the optional regression gate.

**It is never a ranking.** Nothing on this page changes that.

## Rules per corpus

The rule is chosen by the language of the corpus truth (`sample::Rule::for_language`), never by a
flag. A language without a rule has no sample set, and `sample generate` refuses a corpus whose
builds are of more than one language.

| rule | corpus | language | size bands from |
|---|---|---|---|
| `m1-sample-v1` | `M1` | C | the C source CFG (`csyntax`, `cfg`) |
| `m2-cpp-sample-v1` | `m2-cpp` | C++ | the C++ source CFG (`lang::cpp`): the function at its declaration line, checked by its qualified name, the graph the C++ scorer builds |

`m2-cpp-sample-v1` is `m1-sample-v1` with its name as the prefix of both hashes (RFC M2, CPP-8): one
binary per build, at most three binaries per project, at least 60 selected functions in a binary, and
the same band quotas (20 rows per binary at most). A C++ function with no declaration line, or one
`lang::cpp` cannot build a graph for, is unbanded and never sampled; it is never looked up by name
alone. A sample file whose header names a rule with another rule's corpus is refused, and
`sample check` refuses to compare a baseline with rows of another rule.

No `m2-cpp` sample exists yet: it is generated from the corpus truth once the corpus is qualified and
built (`corpus/m2-cpp/README.md`). `sample report` labels a report with its rule's corpus and
language. The sample page (`sample site`) is written for M1's sample and refuses another rule's
sample until it has its own text.

## Cost of one run

Measured once, Fission (quick-release build, `--jobs 2`) on the whole sample: 910
rows, 48 binaries, 26.5 minutes of wall time on a Mac that was running other
builds at a load average of ~150, 9.5 minutes of CPU (decompile 24 min, scoring 2.4
min). On an idle machine expect about the CPU time divided by `--jobs`.

## Next to other tools

Download the `eval-*` artifacts of the last sweep
(`gh run download <run> -p 'eval-*' -D sweep/`) and add `--others sweep/`: their
outputs for the sample's binaries are rescored by the same scorer (so every tool is
scored by one scorer id; rows are not copied) and shown beside yours with the
95% interval and sample size. The report names each imported tool's version,
evaluate run and artifact date (from the artifacts' `provenance.json`; the date is
the file's, so the download time) and says that their outputs came from full
address lists and yours from the sample's. Two versions of one tool in the
artifacts are refused. Outputs left in `sample-run/root/results` by an earlier
run are deleted when `run` starts. If the artifacts lack some binaries, the report is
restricted to the rows every tool has and says PARTIAL.

## Not on the site

The site has no sample section. One was published at `/sample/` from 2026-12-03, and it was taken
off because only Fission was run on the sample's addresses; every other tool was rescored from
sweep outputs that asked for every selected function of the binary (up to 300), so the two kinds
were not like for like. It returns only when every registered tool runs on the sample's
addresses the same way, in a change of its own. `ci/site_i18n.py` keeps `sample` reserved, so no
corpus can publish under that name in the meantime.

The page itself still exists as a preview. The manually dispatched
[sample](../../../actions/workflows/sample.yml) workflow (`sample run` and `sample site`; no
schedule, no pull-request trigger) uploads only the `sample-preview` artifact. It has no Pages
permission and never dispatches `pages.yml`, and no `pages.yml` deploy carries a sample section.
The page is never part of the leaderboard: tools are listed alphabetically, and `freshbench report`
refuses sample data (a `SAMPLE.json` marker or `"sample": true` provenance), as does the
publication gate (`refuse_sample`, unchanged). For each tool it shows its version, the run and date
its output is from, the scorer id, scored/rows and the perfect rate and mean GED with their 95%
intervals over unique functions (#84), and it separates two kinds of tool:

1. *run on the sample*: Fission, started by the workflow on the sample's addresses (about 20 per binary);
2. *rescored from sweep outputs*: the other tools, taken from the newest fully successful sweep's `eval-*`
   artifacts with `--others` and rescored by the same scorer. Their sweep jobs asked for every selected
   function of the binary (up to 300), so the two kinds are not like for like (see the README).

The other tools' outputs (`ci/sample_sweep.py`): `sweep=latest` takes the newest sweep whose evaluate runs
all succeeded. If there is none, or the artifacts cannot be downloaded (e.g. HTTP 503 egress limit), Fission
runs alone and the page says plainly why. `sweep=<id>` uses only that sweep's successful runs and is
labelled PARTIAL with the missing arch/track runs; there is never a silent fallback to another sweep.
Locally: `freshbench sample site sample-run --info info.json --out DIR`.

## A regression gate for your tool

Optional, and no baseline is checked in, since one would pin a tool version:
`sample baseline sample-run/rows/<tool>.jsonl --out base.json` on a good build, then
`sample check <rows> --baseline base.json` fails when the perfect count or the number of scored
rows drops, and prints the total distance on the rows both scored next to the perfect count.

For a decompiler's own pull requests there is a per-row version of this check:
[`docs/tool-ci.md`](tool-ci.md), a reusable GitHub action that runs the tool's base and head builds on
the sample in one job and fails when any row regressed (`freshbench sample diff`), even when as many
rows improved. Its results are sample results, refused by the gate like these.

`freshbench sweep run sample-run/root ...` also works on the sample root for the
Fission loop (resume, `sweep diff`).
