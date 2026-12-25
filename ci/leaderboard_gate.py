#!/usr/bin/env python3
"""Validate one corpus's target population and result completeness before publication.

A published table is of one frozen corpus (`--corpus-id`, M1 is `m1`) and is
never pooled with another's. Everything the gate expects of the population is
read from that corpus's pinned files (`corpus/<id>/corpus.json` and
`manifest.jsonl.gz`, see ci/corpora.py), never from constants:
- the manifest is the one the metadata pins (its uncompressed sha256);
- the truth files are `truth_files` in number, every one of the metadata's
  builds (arches x compilers x configs) and no other, of `projects` projects,
  of the corpus's language, and hold `targets` targets;
- every row is a target of that corpus (a name key, and its identity: the
  binary's sha256 and address), so rows of two corpora cannot share a table
  even where scorer and language agree (M1 and a later C corpus);
- every job's `provenance.json` names the corpus (absent: written before
  corpora, so M1), the manifest it pins and the corpus's qualify-arch run: a
  table whose jobs name two corpora, or another corpus than the run list's,
  is refused;
- a corpus whose metadata says `"recompile": false` (owner decision M2-D20)
  has no recompile column: any recompile side file is refused.
"""
import argparse
from collections import Counter
import gzip
import hashlib
import itertools
import json
import math
from pathlib import Path

try:
    from ci import corpora, language_qualification
except ImportError:  # run as a script: ci/ is the script's directory
    import corpora
    import language_qualification

KEY_FIELDS = ("project", "arch", "compiler", "config", "binary", "function")
# The stable identity a row carries from row schema 2, in its `function_id`
# field (crates/freshbench/src/identity.rs):
# the unstripped binary's sha256, the entry address and, once known, the DIE.
IDENTITY_MAP_FORMAT = "freshbench-identity-map/1"


def require(condition, message):
    if not condition:
        raise ValueError(message)


BINARY_FIELDS = KEY_FIELDS[:5]
# Every tag crates/freshbench/src/dataset.rs puts on a row it does not score,
# by whose failure it is (ci/test_leaderboard_gate.py parses dataset.rs and
# requires exactly these):
# - FreshBench's own: refused, never published as the tool's;
OUR_FAILURES = {"no_instruction_index": "without an instruction index",
                "scorer_panic": "where the scorer panicked",
                "job_deadline": "cut off by the CI job's own deadline"}
# - a truth gap that is the same for every tool: the row has no source graph,
#   so it is out of every tool's distance and coverage (`compiler_clone`: the
#   target's entry holds a compiler clone, not the source function);
TRUTH_GAPS = {"source_missing", "compiler_clone"}
# - the tool's: the output cannot be scored.
TOOL_FAILURES = {"no_line_mappings", "output_unparsable", "output_has_no_function"}
VARIANTS = ("as-built", "no-unwind")


def sha256_text(text):
    return hashlib.sha256(text.encode()).hexdigest()


def identity_key(identity):
    """`<sha256>:<entry>:<die offset>` (`FunctionIdentity::key`), None without a DIE."""
    if identity.get("die_offset") is None:
        return None
    return f"{identity['binary_sha256']}:{identity['entry']:#x}:{identity['die_offset']:#x}"


def base_key(identity):
    """`<sha256>:<entry>`: what the truth alone says. Aliases and folded functions
    share it, so it checks an identity and never joins one."""
    return f"{identity['binary_sha256']}:{identity['entry']:#x}"


class Identities:
    """The identity of every target of the corpus, by name key: from the truth (binary
    sha256 and address, plus the DIE where the truth records it), completed by
    an identity map when one is given. The map is generated from the same
    truth and the binaries' DWARF (`freshbench identity-map generate`)."""

    def __init__(self, bases):
        self.by_name = {name: dict(i) for name, i in bases.items()}
        self._index()

    def _index(self):
        self.by_identity = {}
        self.by_base = {}
        for name, i in sorted(self.by_name.items()):
            self.by_base.setdefault(base_key(i), []).append(name)
            key = identity_key(i)
            if key is not None:
                require(key not in self.by_identity,
                        f"identity {key} is claimed by {self.by_identity.get(key)} and {name}")
                self.by_identity[key] = name

    def with_map(self, entries):
        """Complete the identities from map entries (name key -> identity
        fields and `ranges`); the map must say what the truth says about
        every target: sha256, address, a DIE if the truth records one, and
        the range of the function (the entry address lies in a range that
        starts there, and covers the truth's `high_pc`)."""
        for name, i in entries.items():
            have = self.by_name.get(name)
            require(have is not None, f"identity map names an unknown target: {name}")
            require(base_key(have) == base_key(i),
                    f"identity map disagrees with the truth about {name}: {base_key(i)} is not {base_key(have)}")
            for field in ("die_offset", "cu_offset"):
                require(have.get(field) in (None, i.get(field)),
                        f"identity map disagrees with the truth about {field} of {name}")
            ranges = [tuple(r) for r in i.get("ranges", [])]
            hit = [r for r in ranges if r[0] == have["entry"]]
            require(len(hit) == 1 and (have.get("high_pc") is None or hit[0][1] >= have["high_pc"]),
                    f"identity map's ranges of {name} do not start at the truth's address "
                    f"and cover its high_pc")
            have.update({f: i[f] for f in ("die_offset", "cu_offset") if i.get(f) is not None})
        self._index()

    def resolve(self, row):
        """The name key a row is about, whichever way it is keyed, and how it was
        keyed ("name", "identity"). A row with both must agree with itself; two
        different identities are never one name."""
        name = tuple(row[f] for f in KEY_FIELDS) if all(f in row for f in KEY_FIELDS) else None
        ident = row.get("function_id")
        if ident is not None:
            for field in ("binary_sha256", "entry"):
                require(field in ident, f"row function_id without {field}: {name}")
        if name is None:
            require(ident is not None, "row with neither a name key nor a function_id")
            key = identity_key(ident)
            if key is not None:
                found = self.by_identity.get(key)
                require(found is not None, f"unexpected identity: {key}")
                return found, "identity"
            names = self.by_base.get(base_key(ident), [])
            require(len(names) == 1,
                    f"identity {base_key(ident)} without a DIE names {len(names)} targets")
            return names[0], "identity"
        require(name in self.by_name, f"unexpected target: {name}")
        if ident is not None:
            truth = self.by_name[name]
            require(base_key(ident) == base_key(truth),
                    f"row identity {base_key(ident)} is not the truth's {base_key(truth)} for {name}")
            # where the truth (or the map) has the DIE, the row has the same one
            for field in ("die_offset", "cu_offset"):
                if truth.get(field) is not None:
                    require(ident.get(field) == truth[field],
                            f"row identity {field} {ident.get(field)} is not the truth's "
                            f"{truth[field]:#x} for {name}")
        return name, "name"


def truth_digest(manifest_entries):
    """The digest an identity map states (`MapHeader::truth_sha256`): sha256
    of the sorted `<path> <sha256>` lines of the truth files, joined by newlines."""
    return sha256_text("\n".join(sorted(
        f"{e['path']} {e['sha256']}" for e in manifest_entries
        if e["path"].startswith("truth/") and e["path"].endswith("/targets.json"))))


def load_identity_map(path, expected, digest=None):
    """Entries of an identity map by name key. A map is complete (every target
    has its DIE), of exactly the expected targets, and (given `digest`, see
    `truth_digest`) generated from this truth, or it is refused."""
    opener = gzip.open if str(path).endswith(".gz") else open
    with opener(path, "rt") as source:
        header = json.loads(source.readline())
        require(header.get("format") == IDENTITY_MAP_FORMAT,
                f"identity map format {header.get('format')!r}, expected {IDENTITY_MAP_FORMAT}")
        require(header.get("complete") is True, "identity map is not complete")
        require(digest is None or header.get("truth_sha256") == digest,
                "identity map was generated from another truth")
        entries = {}
        for line in source:
            if not line.strip():
                continue
            e = json.loads(line)
            name = tuple(e[f] for f in KEY_FIELDS)
            require(name not in entries, f"identity map names a target twice: {name}")
            require(e.get("die_offset") is not None, f"identity map entry without a DIE: {name}")
            entries[name] = {f: e[f] for f in ("binary_sha256", "entry", "die_offset", "cu_offset",
                                               "ranges") if f in e}
    require(header.get("targets") == len(entries), "identity map header and entries disagree")
    require(set(entries) == set(expected), "identity map is not of the corpus's targets")
    return entries


def truth_facts(unit, record):
    """What a reuse key of this binary must say about it: the stripped file and
    the functions requested (`crates/freshbench/src/reuse.rs`: the address with
    the Thumb bit, then the name, in address order)."""
    funcs = {f["address"] | int(bool(f.get("thumb"))): f["name"] for f in record["functions"]}
    return {"stripped_sha256": record.get("stripped_sha256"),
            "functions": len(funcs),
            "requests_sha256": sha256_text("".join(f"{a:#x} {funcs[a]}\n" for a in sorted(funcs)))}


def load_population(root, manifest, corpus):
    """(every target, every binary, reuse facts of each binary by (build,
    project, binary), the truth's identity of every target by name key, the
    truth digest) of `corpus` (its metadata, ci/corpora.py) from the pinned
    truth files, checked against what the metadata says the population is."""
    expected = set()
    binaries = set()
    facts = {}
    bases = {}
    name = corpus["id"]
    require(corpora.manifest_sha256(manifest) == corpus["manifest_sha256"],
            f"{manifest} is not the manifest corpus {name} pins")
    with gzip.open(manifest, "rt") as source:
        entries = [json.loads(line) for line in source if line.strip()]
    truth = {entry["path"]: entry for entry in entries
             if entry["path"].startswith("truth/") and entry["path"].endswith("/targets.json")}
    require(len(truth) == corpus["truth_files"],
            f"expected {corpus['truth_files']} {name} truth files, got {len(truth)}")
    actual = {p.relative_to(root).as_posix() for p in (root / "truth").rglob("targets.json")}
    require(actual == set(truth), "downloaded truth file set differs from pinned manifest")
    builds, projects = set(), set()
    for rel, entry in sorted(truth.items()):
        data = (root / rel).read_bytes()
        require(len(data) == entry["size"] and hashlib.sha256(data).hexdigest() == entry["sha256"],
                f"truth digest mismatch: {rel}")
        unit = json.loads(data)
        build = (unit["arch"], unit["compiler"], unit["config"])
        require(build[0] in corpus["arches"] and build[1] in corpus["compilers"] and build[2] in corpus["configs"],
                f"{rel}: build {'/'.join(build)} is not one of corpus {name}'s")
        require(all(entry.get(f) in (None, unit[f]) for f in ("project", "arch", "compiler", "config")),
                f"{rel}: the manifest and the truth file disagree about its build")
        require(unit.get("language", "c") == corpus["language"],
                f"{rel}: a {unit.get('language', 'c')} unit in the {corpus['language']} corpus {name}")
        builds.add(build)
        projects.add(unit["project"])
        for binary, record in unit["binaries"].items():
            binaries.add((unit["project"], unit["arch"], unit["compiler"], unit["config"], binary))
            facts[(rel.split("/")[1], unit["project"], binary)] = truth_facts(unit, record)
            for function in record["functions"]:
                key = (unit["project"], unit["arch"], unit["compiler"], unit["config"],
                       binary, function["name"])
                require(key not in expected, f"duplicate target: {key}")
                expected.add(key)
                identity = {"binary_sha256": record["sha256"], "entry": function["address"]}
                if function.get("high_pc") is not None:
                    identity["high_pc"] = function["high_pc"]
                for field in ("die_offset", "cu_offset"):
                    if function.get(field) is not None:
                        identity[field] = function[field]
                bases[key] = identity
    grid = set(itertools.product(corpus["arches"], corpus["compilers"], corpus["configs"]))
    require(builds == grid, f"corpus {name} has truth for {len(builds)} of its {len(grid)} builds; "
                            f"missing {sorted(grid - builds)[:3]}")
    require(len(projects) == corpus["projects"],
            f"expected {corpus['projects']} {name} projects, got {len(projects)}")
    require(len(expected) == corpus["targets"], f"unexpected {name} row count: {len(expected)}")
    return expected, binaries, facts, bases, truth_digest(entries)


def validate_corpus_provenance(dirs, corpus):
    """Every job of the table ran on `corpus`: its provenance names the
    corpus, the manifest the corpus pins and the corpus's qualify-arch run.
    A provenance written before corpora existed names neither and is M1's
    (`corpora.LEGACY`); it can never be another corpus's. Jobs naming two
    corpora are a mixed table, refused whatever their rows look like.
    Returns the number of provenance files."""
    seen, problems, n = {}, [], 0
    for d in dirs:
        for prov in sorted(Path(d).rglob("provenance.json")):
            n += 1
            doc = json.loads(prov.read_text())
            named = doc.get("corpus")
            sha = doc.get("corpus_manifest_sha256")
            if named is None:
                require(sha is None, f"{prov}: a manifest without its corpus")
                named = corpora.LEGACY
            elif sha != corpus["manifest_sha256"]:
                problems.append(f"{prov}: corpus manifest {sha} is not {corpus['id']}'s")
            seen.setdefault(named, []).append(str(prov))
            if str(doc.get("qualify_run")) != corpus["qualify_run"]:
                problems.append(f"{prov}: qualify-arch run {doc.get('qualify_run')} is not "
                                f"{corpus['id']}'s {corpus['qualify_run']}")
    require(len(seen) <= 1, "a table mixes corpora: " + "; ".join(
        f"{c} ({len(p)} jobs, e.g. {p[0]})" for c, p in sorted(seen.items())))
    other = sorted(set(seen) - {corpus["id"]})
    require(not other, f"runs of corpus {', '.join(other)} listed for corpus {corpus['id']}: "
                       f"{seen[other[0]][0] if other else ''}")
    require(not problems, f"jobs not run on corpus {corpus['id']}: " + "; ".join(problems[:5]))
    return n


def validate_rows(rows, expected, registry, count_files=False, identities=None, language="c",
                  recompile_outputs=None):
    """Every row is one of the expected targets, whichever way it is keyed.

    A row is keyed by its name key (rows before schema 2), by name key and
    `identity` (schema 2), or by `identity` alone. With `identities` (an
    `Identities`) an identity is checked against the truth and an
    identity-only row is resolved through it; without it the name key joins
    and identities are only checked for agreement across rows. Either way:
    - one name never carries two identities (all of a name's rows agree on the
      whole identity, a DIE-less one included: the rule `load_table` applies),
      and one identity never two names;
    - a target is counted once per tool, whichever way its rows are keyed;
    - every row is of one language, the table's (`language`, C for M1): a C row
      has no `language` key (`crates/freshbench/src/language.rs`), and a table
      is never built from the rows of another language.
    If recompile_outputs is supplied, collect each non-clone output hash
    for the subsequent side-file completeness check."""
    seen = {}
    scorers = set()
    files = 0
    claimed = {}
    owner = {}
    keyed = {}
    for file in sorted(rows.glob("*.jsonl")):
        if file.name.endswith(".recompile.jsonl"):
            continue
        files += 1
        with file.open() as source:
            for line in source:
                if not line.strip():
                    continue
                row = json.loads(line)
                tool = row["tool"]
                require(row.get("failure") != "adapter",
                        f"{file}: unreadable adapter output for {tool}")
                require(tool in registry, f"unknown tool: {tool}")
                require(not registry[tool].get("llm", False), f"LLM tool in a ranking: {tool}")
                require(row.get("language", "c") == language,
                        f"row of language {row.get('language', 'c')} in a {language} table: {tool}")
                if identities is None:
                    # no identities to check against: the name key joins, and a
                    # row has to have one
                    require(all(f in row for f in KEY_FIELDS),
                            f"row without a name key needs the identities: {tool}")
                    key = tuple(row[field] for field in KEY_FIELDS)
                    require(key in expected, f"unexpected target: {key}")
                    how = "name"
                else:
                    key, how = identities.resolve(row)
                ident = row.get("function_id")
                if ident is not None:
                    for field in ("binary_sha256", "entry"):
                        require(field in ident, f"row function_id without {field}: {tool} {key}")
                    id_key = identity_key(ident)
                    # exactly `load_table`: the rows of a name carry one identity,
                    # so a base identity next to a DIE identity is a conflict
                    mine = tuple(ident.get(f) for f in ("binary_sha256", "entry", "die_offset", "cu_offset"))
                    require(claimed.setdefault(key, mine) == mine,
                            f"two different identities under one name: {key}")
                    if id_key is not None:
                        require(owner.setdefault(id_key, key) == key,
                                f"one identity under two names: {id_key}")
                # one target, one count: its rows of a tool are keyed one way
                require(keyed.setdefault((tool, key), how) == how,
                        f"target counted twice, keyed by name and by identity: {tool} {key}")
                require(bool(row["scorer"]), "empty scorer ID")
                scorers.add(row["scorer"])
                # a failure of FreshBench, not the tool: no instruction index
                # for the target (infrastructure or truth), or a panic of the
                # scorer itself. Either would be charged to the tool as an
                # unscored row, so it is never published.
                for tag, what in OUR_FAILURES.items():
                    require(tag not in row.get("tags", []), f"row {what}: {tool} {key}")
                # rows from schema 1 say it per metric (`row_schema`, `status`);
                # the tag check above stays for rows from before it
                broken = sorted(m for m, v in (row.get("status") or {}).items()
                                if v == "infrastructure_error")
                require(not broken,
                        f"row with an infrastructure error on {', '.join(broken)}: {tool} {key}")
                # The Rust row reader validates the entire stored status against
                # Statuses::derive. Reject this impossible outcome here too, so
                # the sweep gate cannot approve a no-output row claiming success.
                if row.get("outcome") == "no_output":
                    require("pass" not in (row.get("status") or {}).values(),
                            f"pass without output: {tool} {key}")
                # Recompilation uses every nonempty output, not just scored ones.
                # Compiler clones are intentionally excluded by recompile_all.
                if (recompile_outputs is not None and row.get("code_sha256")
                        and "compiler_clone" not in row.get("tags", [])):
                    digest = row["code_sha256"]
                    require(recompile_outputs.setdefault((tool, key), digest) == digest,
                            f"conflicting output hashes: {tool} {key}")
                seen.setdefault(tool, set()).add(key)
    require(len(scorers) == 1, f"expected one scorer ID, got {scorers}")
    require(len(seen) >= 2, "at least two tools with results are required for a leaderboard")
    incomplete = []
    for tool, keys in sorted(seen.items()):
        missing = len(expected - keys)
        print(f"{tool}: {len(keys)}/{len(expected)} rows ({missing} missing)")
        if missing:
            incomplete.append(tool)
    require(not incomplete, f"incomplete result sets: {', '.join(incomplete)}")
    return files if count_files else set(seen)


# What `freshbench recompile` writes beside the rows (crates/freshbench/src/rows.rs
# `RecompileLine`): the recompile id is `<scorer>.recompile+<hash>`
# (`recompile::recompile_id`), and the toolchain of a line measured with the
# build image's compilers starts with their wrapper's name (`recompile::identify`).
RECOMPILE_ID_SEPARATOR = ".recompile+"
IMAGE_TOOLCHAIN_PREFIX = "fbcc-"


def table_scorer(rows):
    """The scorer of the first row under `rows` (`validate_rows` requires one
    for the whole table), without its GED budget: the scorer id a recompile id
    is made of."""
    for file in sorted(rows.glob("*.jsonl")):
        if file.name.endswith(".recompile.jsonl"):
            continue
        with file.open() as source:
            for line in source:
                if line.strip():
                    return json.loads(line)["scorer"].split(" ")[0]
    return None


def refuse_recompile(rows, corpus):
    """A corpus without a recompile column (`"recompile": false`, owner
    decision M2-D20) publishes no recompile result: a side file beside its
    rows is refused, not ignored."""
    if corpus["recompile"]:
        return
    found = sorted(Path(rows).rglob("*.recompile.jsonl"))
    require(not found, f"corpus {corpus['id']} publishes no recompile column, "
                       f"but recompile lines are beside its rows: {found[0] if found else ''}")


def validate_recompile(rows, expected, registry, required_outputs=None):
    """Every recompile side file beside the rows (`*.recompile.jsonl`) is of
    this table and of one measurement (DecBench #69, #127): `load_table`'s rule,
    plus what a published table needs.
    - every line names a target of the corpus and a registered, non-LLM tool, and the
      output text it compiled (`code_sha256`);
    - every line carries a recompile id; the table has one, made by the rows'
      scorer, so a result of an older metric definition is never mixed in;
    - every line names the build image's compiler wrapper as its build's
      toolchain, one per build (arch, compiler), so a local LLVM run is never
      published;
    - a line without a score is read by its typed class (`not_measured_class`,
      crates/freshbench/src/rows.rs `NotMeasuredClass`), never by its text
      (owner decisions 2026-12-03, ci/AGENTS.md): a `coverage` line (the run
      had no toolchain for the build) is refused, fail-closed; a `truth_gap`
      line (the target has no `high_pc`: nothing to compare with, for any
      tool) is published as not measured, and no tool may have a score for
      that target.
    When required_outputs is supplied, every eligible output must have a
    side line with its exact code hash. No-output and compiler-clone rows
    are not eligible. Returns the number of lines."""
    scorer = table_scorer(rows)
    ids, toolchains, n = set(), {}, 0
    gaps, scored = set(), set()
    covered = set()
    for file in sorted(rows.glob("*.recompile.jsonl")):
        with file.open() as source:
            for i, line in enumerate(source, 1):
                if not line.strip():
                    continue
                n += 1
                at = f"{file}:{i}"
                rec = json.loads(line)
                key = tuple(rec.get(f) for f in KEY_FIELDS)
                require(key in expected, f"{at}: recompile line of an unexpected target {key}")
                tool = rec.get("tool")
                require(tool in registry and not registry[tool].get("llm", False),
                        f"{at}: recompile line of an unregistered or LLM tool: {tool}")
                require(bool(rec.get("code_sha256")), f"{at}: recompile line without its output's hash")
                if required_outputs is not None:
                    pair = (tool, key)
                    require(pair in required_outputs, f"{at}: recompile line without an eligible output")
                    require(rec["code_sha256"] == required_outputs[pair],
                            f"{at}: recompile output hash disagrees with row")
                    covered.add(pair)
                rid = rec.get("recompile_id")
                require(bool(rid), f"{at}: recompile line without a recompile id")
                ids.add(rid)
                cls = rec.get("not_measured_class")
                if rec.get("not_measured") is None and cls is None:
                    require(rec.get("recompile") is not None, f"{at}: recompile line without a score")
                    scored.add(key)
                else:
                    require(rec.get("recompile") is None and rec.get("not_measured") is not None,
                            f"{at}: recompile line with a score and a reason it was not measured")
                    require(cls == "truth_gap",
                            f"{at}: recompile line that was not measured ({cls}): {rec.get('not_measured')}")
                    gaps.add(key)
                toolchain = rec.get("toolchain") or ""
                require(toolchain.startswith(IMAGE_TOOLCHAIN_PREFIX),
                        f"{at}: recompile line not measured by the build image's compilers: {toolchain!r}")
                build = (rec["arch"], rec["compiler"])
                require(toolchains.setdefault(build, toolchain) == toolchain,
                        f"recompile lines of two toolchains for the {build[0]} {build[1]} build: "
                        f"{toolchains[build]!r} and {toolchain!r}")
    if required_outputs is not None:
        missing = required_outputs.keys() - covered
        require(not missing, f"missing recompile results for {len(missing)} outputs: "
                             f"{sorted(missing)[:3]}")
    both = sorted(gaps & scored)
    require(not both, f"a truth gap of one tool's recompile line is scored for another: {both[:3]}")
    require(len(ids) <= 1, f"recompile lines of different recompile definitions: {sorted(ids)}")
    for rid in ids:
        require(rid.rsplit(RECOMPILE_ID_SEPARATOR, 1)[0] == scorer and RECOMPILE_ID_SEPARATOR in rid,
                f"recompile lines of {rid} beside rows of the scorer {scorer}")
    if n:
        print(f"recompile: {n} lines, one definition, toolchains {sorted(set(toolchains.values()))}")
    return n


# what `adapters::within_job` writes on a call the job's deadline cut off
JOB_BUDGET_TEXT = "the job's time budget is spent"
SAMPLE_MARKER = "SAMPLE.json"


def refuse_sample(*dirs):
    """A sample-set run (`freshbench sample run`) is never published: refuse any
    result directory that is, holds or sits in a run directory marked
    `SAMPLE.json`, or whose provenance says `"sample": true`. (Its rows are
    also a small part of M1, so `validate_rows` refuses them as incomplete;
    this names the reason.)"""
    for d in dirs:
        d = Path(d)
        marks = [d / SAMPLE_MARKER, d.parent / SAMPLE_MARKER, d.parent.parent / SAMPLE_MARKER]
        if d.is_dir():
            marks += list(d.rglob(SAMPLE_MARKER))
            for prov in d.rglob("provenance.json"):
                if json.loads(prov.read_text()).get("sample"):
                    marks.append(prov)
        found = [m for m in marks if m.is_file()]
        require(not found, f"sample-set results are never published: {found[0] if found else ''}")


INTERNAL_MARKER = "INTERNAL.json"


def internal_provenance(path):
    """Whether a provenance.json makes its run internal. Fails closed, the same
    rule as `freshbench::internal`: a file that does not parse, or an `internal`
    that is anything but the boolean `false`, counts as internal."""
    try:
        doc = json.loads(Path(path).read_text())
    except (OSError, ValueError):
        return True
    if not isinstance(doc, dict):
        return True
    return "internal" in doc and doc["internal"] is not False


def refuse_internal(*dirs):
    """An internal comparison run (`ci/internal_carry.py`: one tool re-measured,
    the others carried from an earlier sweep) is never published, because its
    table mixes sweeps: the leaderboard takes every tool from one. Refuse any
    result directory that is, holds or sits in a run marked `INTERNAL.json`
    (itself, its parent or grandparent, or anything below it), or whose
    provenance says `"internal": true` there (or cannot be read). The official
    `report` applies the same rule (`freshbench::internal::refuse_internal_input`)."""
    for d in dirs:
        d = Path(d)
        near = [d, d.parent, d.parent.parent]
        marks = [x / INTERNAL_MARKER for x in near] + [x / "provenance.json" for x in near]
        if d.is_dir():
            marks += list(d.rglob(INTERNAL_MARKER)) + list(d.rglob("provenance.json"))
        for m in marks:
            if not m.is_file():
                continue
            if m.name == INTERNAL_MARKER or internal_provenance(m):
                raise ValueError(f"internal comparison runs mix sweeps and are never published: {m}")


def require_one_sweep(*dirs):
    """Every run of a published table belongs to ONE sweep started by
    `sweep.yml`, none of them an internal run: each job's provenance records the
    sweep it ran for and whether it was internal. An internal Fission-only run
    listed beside an older sweep's runs (pages dispatched by hand, or
    ci/leaderboard_runs.json) is refused here, whatever else they agree on. A
    provenance without a sweep (a run started by hand, or before sweeps were
    recorded) cannot be shown to belong to one."""
    sweeps, problems = {}, []
    for d in dirs:
        for prov in sorted(Path(d).rglob("provenance.json")):
            try:
                doc = json.loads(prov.read_text())
            except (OSError, ValueError):
                problems.append(f"{prov}: unreadable")
                continue
            if internal_provenance(prov):
                problems.append(f"{prov}: an internal run")
            sweep = doc.get("sweep") if isinstance(doc, dict) else None
            if not sweep:
                problems.append(f"{prov}: no sweep recorded")
            else:
                sweeps.setdefault(sweep, []).append(str(prov))
    require(not problems, "the runs are not all of one non-internal sweep: " + "; ".join(problems[:5]))
    require(len(sweeps) <= 1, f"the runs come from {len(sweeps)} sweeps ({', '.join(sorted(sweeps))}): "
                              "a table takes every tool from one sweep")


def verify_sweep_runs(prov_dirs, manifests):
    """Each job's `evaluate_run` is one of the runs its sweep started: it is
    listed in the `runs` of the sweep's manifest (artifact `sweep-<id>`,
    uploaded by the sweep.yml run). `sweep` and `internal` are free inputs of
    evaluate.yml, so a provenance alone proves nothing: a Fission-only run
    dispatched by hand with `sweep=<a public sweep's id>` records that sweep and
    `internal: false`. Fails closed: no manifest, an unreadable one, an internal
    one, or a run it does not list is a refusal."""
    manifests = Path(manifests)
    cache, problems = {}, []
    for d in prov_dirs:
        for prov in sorted(Path(d).rglob("provenance.json")):
            doc = json.loads(prov.read_text())
            sweep, run = doc.get("sweep"), str(doc.get("evaluate_run"))
            if sweep not in cache:
                f = manifests / f"sweep-{sweep}" / "sweep.json"
                try:
                    m = json.loads(f.read_text())
                    cache[sweep] = (m, None) if isinstance(m, dict) and isinstance(m.get("runs"), list) \
                        else (None, f"{f}: no list of runs")
                except (OSError, ValueError) as e:
                    cache[sweep] = (None, f"no readable manifest for sweep {sweep} ({type(e).__name__})")
            m, why = cache[sweep]
            if why:
                problems.append(why)
            elif m.get("internal") not in (None, False):
                problems.append(f"sweep {sweep} is an internal run")
            elif run not in {str(r) for r in m["runs"]}:
                problems.append(f"{prov}: run {run} is not one of sweep {sweep}'s runs")
    require(not problems, "runs that cannot be shown to belong to their sweep: "
            + "; ".join(sorted(set(problems))[:5]))


def validate_boundaries(dirs, binaries, registry):
    """Every tool with boundary rows has one for every binary of the corpus in both
    variants. A binary without a row is not counted as found or missed by
    the summary, so a tool whose job was cancelled would be scored on fewer
    binaries than the others; an explicit failure (`error`) is a row."""
    seen = {}
    for d in dirs:
        for file in sorted(Path(d).rglob("*.jsonl")):
            if file.parent.name != "boundaries":
                continue
            with file.open() as source:
                for n, line in enumerate(source, 1):
                    if not line.strip():
                        continue
                    row = json.loads(line)
                    tool, variant = row["tool"], row["variant"]
                    require(tool in registry, f"unknown tool in boundary rows: {tool}")
                    # the job's own deadline, not the tool's limit: FreshBench's failure
                    require(JOB_BUDGET_TEXT not in (row.get("error") or ""),
                            f"{file}:{n}: boundary row cut off by the CI job's own deadline: {tool} {variant}")
                    require(not registry[tool].get("llm", False), f"LLM tool in boundaries: {tool}")
                    # an engine another entry counts (`"boundaries": false`, D12) runs
                    # the job to export its tracks; its rows are never published, so
                    # their completeness gates nothing
                    if registry[tool].get("boundaries", True) is False:
                        continue
                    require(not any(marker in (row.get("error") or "") for marker in
                                    ("output is not JSON", "adapter wrote no output")),
                            f"{file}:{n}: unreadable adapter output for {tool} {variant}")
                    require(variant in VARIANTS, f"{file}:{n}: unknown variant {variant}")
                    key = tuple(row[field] for field in BINARY_FIELDS)
                    require(key in binaries, f"{file}:{n}: unexpected binary {key}")
                    mine = seen.setdefault((tool, variant), {})
                    require(key not in mine or mine[key] == row,
                            f"boundary rows disagree: {tool} {variant} {key}")
                    mine[key] = row
    incomplete = []
    for tool in sorted({t for t, _ in seen}):
        for variant in VARIANTS:
            have = seen.get((tool, variant), {})
            missing = len(binaries - set(have))
            print(f"{tool} {variant}: {len(have)}/{len(binaries)} binaries ({missing} missing)")
            if missing:
                incomplete.append(f"{tool} {variant}")
    require(not incomplete, f"incomplete boundary results: {', '.join(incomplete)}")
    return {t for t, _ in seen}


def validate_timing_coverage(dirs, facts):
    """Speed is measured on every pinned binary, not the subset with timing
    files. Counts are the actual unique requested addresses (Thumb included)."""
    tools = set()
    for d in dirs:
        for res, files in result_dirs(d).items():
            if res.name == "rows" and any(not f.name.endswith(".recompile.jsonl") for f in files):
                job = json.loads((res.parent / "provenance.json").read_text())
                require(job.get("track") == "decompile", f"{res}: rows of a non-decompile job")
                tools.add(job["tool"])
    seen = {}
    for d in dirs:
        for file in sorted(Path(d).rglob("timing.jsonl")):
            origin = next((p / "provenance.json" for p in file.parents
                           if (p / "provenance.json").is_file()), None)
            require(origin is not None, f"{file}: timing without provenance")
            job = json.loads(origin.read_text())
            with file.open() as source:
                for n, line in enumerate(source, 1):
                    if not line.strip():
                        continue
                    t = json.loads(line)
                    where = f"{file}:{n}"
                    tool = t["tool"]
                    require(t["track"] == job["track"] == "decompile" and
                            tool == job["tool"] and tool in tools and t["project"] == job["project"],
                            f"{where}: timing of another tool, project or track")
                    build = f"{t['compiler']}-{t['config']}"
                    if t["arch"] != "x86_64":
                        build = f"{t['arch']}-{build}"
                    # a job over all of a project's builds records `all` (provenance write)
                    require(job.get("build", "all") in ("all", "", build), f"{where}: timing of another build")
                    key = (build, t["project"], t["binary"])
                    require(key in facts, f"{where}: timing of an unexpected binary {key}")
                    require(type(t["functions"]) is int and t["functions"] == facts[key]["functions"],
                            f"{where}: timing function count differs from pinned requests")
                    for measure in ("wall_s", "cpu_s", "max_rss_mb"):
                        v = t.get(measure)
                        require(type(v) in (int, float) and math.isfinite(v) and v >= 0,
                                f"{where}: invalid timing {measure}")
                    for count in ("jobs", "calls", "failed_calls"):
                        require(type(t.get(count)) is int and t[count] >= 0,
                                f"{where}: invalid timing {count}")
                    require(t["jobs"] > 0 and t["failed_calls"] <= t["calls"],
                            f"{where}: inconsistent timing counters")
                    k = (tool, key)
                    require(k not in seen or seen[k] == t, f"{where}: conflicting timing {k}")
                    seen[k] = t
    for tool in sorted(tools):
        missing = set(facts) - {key for t, key in seen if t == tool}
        require(not missing, f"incomplete timing for {tool}: {len(missing)} missing binaries, "
                             f"e.g. {sorted(missing)[:3]}")


def result_dirs(d):
    """Every `rows/` or `boundaries/` directory under `d` that holds a result
    file at any depth, the way ci/collect_runs.sh finds row files
    (`*/rows/*.jsonl`, nested ones included), with those files."""
    found = {}
    for f in sorted(Path(d).rglob("*.jsonl")):
        parts = f.relative_to(d).parts[:-1]
        for i in range(len(parts) - 1, -1, -1):
            if parts[i] in ("rows", "boundaries"):
                found.setdefault(Path(d).joinpath(*parts[:i + 1]), []).append(f)
                break
    return found


def validate_provenance_present(dirs, row_files=None):
    """Every job that contributed rows or boundary rows left a
    `provenance.json` beside them that describes it. Reuse is checked from that
    file only, so a job without one, or with one that lists none of its
    outputs, would publish outputs whose reuse nobody checked.

    - at least one job: a missing or empty directory is a refusal, not a pass;
    - `row_files`, the number of row files the gate scored, matches the row
      files found here, so no row came from outside a job;
    - the provenance's tool is the tool of every row beside it;
    - a job of a reusable tool (not fission) lists its outputs; an empty list
      is accepted only from a decompile job the memory cap hit (before #77
      those jobs deleted their list) that has its timing, and never when that
      timing says it took a binary from an earlier run.
    Returns the number of jobs."""
    jobs, problems, rows_seen = 0, [], 0
    for d in dirs:
        for res, files in result_dirs(d).items():
            jobs += 1
            if res.name == "rows":
                rows_seen += sum(1 for f in files if not f.name.endswith(".recompile.jsonl"))
            prov_file = res.parent / "provenance.json"
            if not prov_file.is_file():
                problems.append(f"no provenance.json beside {res}")
                continue
            prov = json.loads(prov_file.read_text())
            tool = prov.get("tool")
            tools = set()
            for f in files:
                if f.name.endswith(".recompile.jsonl"):
                    continue
                with f.open() as source:
                    tools.update(json.loads(line)["tool"] for line in source if line.strip())
            if tools - {tool}:
                problems.append(f"{prov_file}: says {tool}, rows beside it are {sorted(tools)}")
            entries = prov.get("reuse") or []
            timings = sorted(res.parent.rglob("timing.jsonl"))
            # a decompile job's timing says per binary whether it was taken
            # from an earlier run, so an empty list can be checked against
            # it; a boundary job records reuse nowhere else, so its empty
            # list cannot be, and is refused
            legacy_oom = ((res.parent / "oom-kills.txt").is_file()
                          and prov.get("track") == "decompile" and bool(timings))
            if tool != "fission" and not entries and not legacy_oom:
                problems.append(f"{prov_file}: a {tool} job that lists no outputs")
            took = Counter()
            for t in timings:
                for line in t.read_text().splitlines():
                    if line.strip() and json.loads(line).get("reused_from") is not None:
                        took[json.loads(line)["binary"]] += 1
            listed = Counter(e["parts"]["binary"] for e in entries if e.get("reused_from") is not None)
            if took - listed:
                problems.append(f"{prov_file}: timing took {sorted((took - listed).elements())} "
                                "from earlier runs, the provenance does not list them")
    for p in problems:
        print(p)
    require(jobs > 0, "no job with results")
    require(not problems, f"{len(problems)} problems in the provenance of {jobs} jobs")
    if row_files is not None:
        require(row_files == rows_seen,
                f"{row_files} row files scored, {rows_seen} found in jobs with provenance")
    return jobs


def reuse_key(parts):
    """`reuse::key`: SHA-256 of the compact JSON with sorted names."""
    return sha256_text(json.dumps(parts, sort_keys=True, separators=(",", ":"), ensure_ascii=False))


def validate_reuse(dirs, facts, registry):
    """Check what every job's `provenance.json` says about reused outputs: each
    key is the hash of its parts, the parts describe this job's tool, version
    and track and this corpus's binary and requests, an output taken from an
    earlier run was recorded there under exactly the same key, fission is
    never reused, and one tool has one version, adapter, harness and
    execution environment in the whole table. Returns (entries, reused entries)."""
    seen = {}
    environments = {}
    total = reused = 0
    for d in dirs:
        for file in sorted(Path(d).rglob("provenance.json")):
            job = json.loads(file.read_text())
            for e in job.get("reuse", []):
                total += 1
                parts = e["parts"]
                tool = job["tool"]
                where = f"{file}: {tool} {parts.get('project')} {parts.get('binary')}"
                require(e["key"] == reuse_key(parts), f"{where}: key is not the hash of its parts")
                require(parts["tool"] == tool and tool in registry, f"{where}: key of another tool")
                require(parts["tool_version"] == job["tool_version"],
                        f"{where}: key of another tool version")
                require(parts["track"] == job["track"], f"{where}: key of another track")
                require(parts["project"] == job["project"], f"{where}: key of another project")
                truth = facts.get((parts["build"], parts["project"], parts["binary"]))
                require(truth is not None, f"{where}: not a binary of the corpus")
                require(parts["stripped_sha256"] == truth["stripped_sha256"],
                        f"{where}: key of another binary file")
                if parts["track"] == "decompile":
                    require(parts["requests_sha256"] == truth["requests_sha256"],
                            f"{where}: key of other requested functions")
                elif parts["variant"] == "as-built":
                    require(parts["input_sha256"] == truth["stripped_sha256"],
                            f"{where}: key of another input")
                if e.get("reused_from") is not None:
                    reused += 1
                    require(tool != "fission", f"{where}: a fission output was reused")
                    require(str(e["reused_from"]).isdigit(), f"{where}: reused from no run")
                    require(e.get("source_key") == e["key"],
                            f"{where}: reused output's key does not match")
                    require(e.get("reusable") is True, f"{where}: reused an output marked unusable")
                one = (parts["tool_version"], parts["adapter_sha256"], parts["harness_sha256"])
                env = parts.get("env_sha256")
                require(bool(env), f"{where}: missing environment hash")
                require(environments.setdefault(tool, env) == env,
                        f"{tool}: outputs of two environments in one table")
                require(seen.setdefault(tool, one) == one,
                        f"{tool}: outputs of two versions, adapters or harnesses in one table")
    print(f"reuse: {reused} of {total} recorded outputs taken from earlier runs")
    return total, reused


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--corpus-id", default=corpora.LEGACY,
                        help="the corpus of the table (corpus/<id>/corpus.json); default: m1")
    parser.add_argument("--corpora", type=Path, default=corpora.CORPORA,
                        help="the directory holding corpus/<id>/ (tests)")
    parser.add_argument("--corpus", type=Path, required=True,
                        help="the corpus's downloaded data (its truth/)")
    parser.add_argument("--manifest", type=Path, required=True)
    parser.add_argument("--identity-map", type=Path, default=None,
                        help="identity map (freshbench identity-map generate) of the corpus's targets: "
                             "rows' DIEs are checked against it")
    parser.add_argument("--rows", type=Path, required=True)
    parser.add_argument("--meta", type=Path, required=True)
    parser.add_argument("--registry", type=Path, required=True)
    parser.add_argument("--boundaries", type=Path, nargs="*", default=[],
                        help="directories holding the boundary track's boundaries/*.jsonl")
    parser.add_argument("--provenance", type=Path, nargs="*", default=[],
                        help="directories holding the jobs' provenance.json")
    parser.add_argument("--sweep-manifests", type=Path, required=True,
                        help="directory with sweep-<id>/sweep.json of every sweep the runs name")
    parser.add_argument("--qualification-rule", type=Path, default=language_qualification.RULE)
    parser.add_argument("--pins", type=Path, default=language_qualification.ROOT / "ci/pins.env")
    parser.add_argument("--qualification-out", type=Path)
    args = parser.parse_args()
    corpora.check_distinct(args.corpora)
    corpus = corpora.load(args.corpus_id, args.corpora)
    meta = json.loads(args.meta.read_text())
    require(meta["pins"]["corpus build (qualify-arch run)"] == corpus["qualify_run"],
            f"result provenance does not match {corpus['label']} qualification run")
    registry = json.loads(args.registry.read_text())
    refuse_sample(args.rows, *args.boundaries, *args.provenance)
    refuse_internal(args.rows, *args.boundaries, *args.provenance)
    require_one_sweep(*args.provenance)
    verify_sweep_runs(args.provenance, args.sweep_manifests)
    validate_corpus_provenance(args.provenance, corpus)
    targets, binaries, facts, bases, digest = load_population(args.corpus, args.manifest, corpus)
    identities = Identities(bases)
    if args.identity_map is not None:
        identities.with_map(load_identity_map(args.identity_map, targets, digest))
    # The evaluate workflow does not currently run recompilation. An entirely
    # absent optional track is unmeasured, not a partially measured track.
    # Once any side file exists, refuse a subset of eligible outputs.
    has_recompile = any(args.rows.glob("*.recompile.jsonl"))
    recompile_outputs = {} if corpus["recompile"] and has_recompile else None
    if corpus["recompile"] and not has_recompile:
        print("recompile: not measured (no side files)")
    row_files = validate_rows(args.rows, targets, registry, count_files=True,
                              identities=identities, language=corpus["language"],
                              recompile_outputs=recompile_outputs)
    refuse_recompile(args.rows, corpus)
    validate_recompile(args.rows, targets, registry, required_outputs=recompile_outputs)
    validate_boundaries(args.boundaries, binaries, registry)
    validate_provenance_present(args.provenance, row_files)
    validate_reuse(args.provenance, facts, registry)
    validate_timing_coverage(args.provenance, facts)
    if corpus["language"] != "c":
        audit = language_qualification.validate_publication(
            corpus, registry, args.corpora, args.pins,
            language_qualification.read_rule(args.qualification_rule),
            targets, identities, args.rows, args.provenance, binaries)
        if args.qualification_out:
            args.qualification_out.write_bytes(language_qualification.canonical(audit))
    print(f"{corpus['label']} publication gate passed: {corpus['revision']}")


if __name__ == "__main__":
    main()
