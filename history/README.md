# history/

Version history of the **sample** ranking (`freshbench history`, see
[docs/sample-set.md](../docs/sample-set.md)). Sample results only: the files carry
`"sample": true`, never enter the leaderboard, and the publication gate refuses them. A rank in
them is the one the sample page of that run published (95% intervals overlap, so most orders are
not proven), and a mean GED is comparable only inside one scorer.

## `m1-sample.history.json`

Built with `freshbench history add` from the `sample-site/results.json` artifact of three
successful `sample.yml` runs on `main` (`workflow_dispatch`). A label is `main@<commit the run
built>`; the date is the day the run started (FreshBench never reads a clock).

| label | date | run | scorer |
|---|---|---|---|
| `main@6ef59d4` | 2026-12-17 | [50082499641](https://github.com/fission-systems/freshbench/actions/runs/50082499641) | `…+26c1ce78aa6e79f2` |
| `main@d8bae81` | 2026-12-17 | [50107850847](https://github.com/fission-systems/freshbench/actions/runs/50107850847) | `…+26c1ce78aa6e79f2` |
| `main@70a79d8` | 2026-12-18 | [50189072648](https://github.com/fission-systems/freshbench/actions/runs/50189072648) | `…+26c1ce78aa6e79f2` |

Left out, on purpose: runs `49675890198` and `50001777417` are earlier all-tools runs whose page
published no ranking (`not_a_ranking`), and `history add` refuses them ("results.json ranks no
tool"). Runs before `49567125672` are not all-tools runs (docs/sample-set.md, "Never the earlier
section"). The three snapshots share one scorer and one set of tool versions, so the ranks and
values do not move between them; the chart shows movement once a run differs.

To append a run (the artifact is retained for 90 days; `gh run download <run> -n sample-site --dir sample-site`):

```bash
freshbench history add history/m1-sample.history.json sample-site/results.json \
  --label main@<commit> --date <YYYY-MM-DD>
freshbench history render history/m1-sample.history.json --out history-view
```

`crates/freshbench/tests/committed_history.rs` checks that the file still reads, is marked as a
sample, has a mean GED for every ranked tool, and renders.
