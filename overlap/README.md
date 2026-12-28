# Excluded corpora

`decbench_token_fingerprints.json`: token fingerprints (`freshbench fingerprints`,
sha256 of each function definition's tree-sitter token stream) of every function
defined in the preprocessed sources of the DecBench dataset
(`noelo-lab/decbench-dataset` revision `815eb96f130b6d2ef7fa600e04669bf20139bf27`,
5,404 files, 33,391 distinct fingerprints). A FreshBench function whose fingerprint
is in this list is not selected, so no function a decompiler may have been tuned on
through DecBench enters FreshBench. Only hashes are stored, no code.

Regenerate: `freshbench fingerprints <decbench-dataset>/sources --out decbench_token_fingerprints.json`.


`m1_renamed_fingerprints.json` (required before `m2-c` is prepared; docs/rfc-m2-corpus.md 6.1
and 8.3): the renamed fingerprints of every function defined in M1's preprocessed sources, the
`sources/` tree of `sjkim1127/freshbench-v2` at the revision `corpus/m1/README.md` pins (11,231
files, all four architectures, 29,613 distinct fingerprints). A renamed fingerprint is the clone audit's level `renamed`: every
identifier replaced by its first-occurrence index, so a consistently renamed copy has the same
one. `freshbench prepare --rule ... --exclude-renamed` leaves a function with a listed fingerprint
out of the rows. Short functions match by form alone: in M1 itself, 106 of the 7,810 x86-64
functions have a renamed twin in another project, 99 of them under 20 tokens and none of 50 or
more (`corpus/m1/duplicates-x86_64.json`). Only hashes are stored, no code.

Regenerate, with M1's `sources/` checked by `freshbench manifest verify`:
`freshbench fingerprints --renamed <m1>/sources --out m1_renamed_fingerprints.json`.
