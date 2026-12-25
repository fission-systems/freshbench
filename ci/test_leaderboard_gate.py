import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from ci.leaderboard_gate import (BINARY_FIELDS, IDENTITY_MAP_FORMAT, KEY_FIELDS, OUR_FAILURES,
                                 TOOL_FAILURES, TRUTH_GAPS, Identities, identity_key,
                                 load_identity_map, refuse_internal, refuse_sample, require_one_sweep, verify_sweep_runs, reuse_key, truth_digest,
                                 truth_facts, validate_boundaries,
                                 validate_provenance_present, validate_recompile, validate_reuse,
                                 validate_rows, validate_timing_coverage)


class LeaderboardGateTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.rows = Path(self.tmp.name)
        self.keys = {("p", "x86_64", "gcc", "O0", "b", f) for f in ("f", "g")}
        self.registry = {"a": {}, "b": {}, "llm": {"llm": True}}

    def write(self, tool, keys, scorer="test", tags=(), status=None):
        rows = [dict(zip(KEY_FIELDS, key), tool=tool, scorer=scorer,
                     outcome="no_output", tags=list(tags),
                     **({"row_schema": 1, "status": status} if status else {}))
                for key in sorted(keys)]
        (self.rows / f"{tool}.jsonl").write_text(
            "".join(json.dumps(row) + "\n" for row in rows))

    def test_complete_rows_including_failures(self):
        self.write("a", self.keys)
        self.write("b", self.keys)
        self.assertEqual(validate_rows(self.rows, self.keys, self.registry), {"a", "b"})

    def test_missing_row(self):
        self.write("a", self.keys)
        self.write("b", {min(self.keys)})
        with self.assertRaisesRegex(ValueError, "incomplete"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_mixed_scorers(self):
        self.write("a", self.keys)
        self.write("b", self.keys, scorer="different")
        with self.assertRaisesRegex(ValueError, "scorer"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_a_table_is_one_language_and_a_c_row_has_no_language_key(self):
        # the rows written by `write` carry no `language`: they are C rows
        self.write("a", self.keys)
        self.write("b", self.keys)
        self.assertEqual(validate_rows(self.rows, self.keys, self.registry), {"a", "b"})
        rows = [json.loads(line) for line in (self.rows / "b.jsonl").read_text().splitlines()]
        rows[0]["language"] = "cpp"
        (self.rows / "b.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
        with self.assertRaisesRegex(ValueError, "row of language cpp in a c table"):
            validate_rows(self.rows, self.keys, self.registry)
        # a C++ table takes C++ rows only, so a C row in it is refused the same way
        with self.assertRaisesRegex(ValueError, "row of language c in a cpp table"):
            validate_rows(self.rows, self.keys, self.registry, language="cpp")

    def test_stray_row(self):
        self.write("a", self.keys)
        self.write("b", self.keys | {("p", "x86_64", "gcc", "O0", "b", "stray")})
        with self.assertRaisesRegex(ValueError, "unexpected target"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_only_one_tool(self):
        self.write("a", self.keys)
        with self.assertRaisesRegex(ValueError, "at least two"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_our_own_failures_are_never_published_as_the_tools(self):
        # an unscored row is charged to the tool; these two are FreshBench's
        for tag, what in (("scorer_panic", "scorer panicked"),
                          ("job_deadline", "job's own deadline"),
                          ("no_instruction_index", "instruction index")):
            self.write("a", self.keys)
            self.write("b", self.keys, tags=[tag])
            with self.assertRaisesRegex(ValueError, what):
                validate_rows(self.rows, self.keys, self.registry)
        # the tool's own failure tags still pass
        self.write("b", self.keys, tags=["no_line_mappings"])
        self.assertEqual(validate_rows(self.rows, self.keys, self.registry), {"a", "b"})

    def test_an_infrastructure_error_status_is_never_published(self):
        ok = dict(ged="fail", joern_ged="fail", types="fail", recompile="fail", strict="fail")
        self.write("a", self.keys)
        self.write("b", self.keys, status=ok)
        self.assertEqual(validate_rows(self.rows, self.keys, self.registry), {"a", "b"})
        # not_measured is a truth gap, equal for every tool: published (partial)
        self.write("b", self.keys, status=dict(ok, types="not_measured"))
        self.assertEqual(validate_rows(self.rows, self.keys, self.registry), {"a", "b"})
        self.write("b", self.keys, status=dict(ok, joern_ged="infrastructure_error"))
        with self.assertRaisesRegex(ValueError, "infrastructure error on joern_ged"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_no_output_cannot_claim_perfect_metrics(self):
        self.write("a", self.keys)
        self.write("b", self.keys, status=dict(ged="pass", joern_ged="fail",
                                               types="fail", recompile="fail", strict="fail"))
        with self.assertRaisesRegex(ValueError, "pass without"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_recompile_population_uses_output_not_scoring_success(self):
        self.write("a", self.keys)
        self.write("b", self.keys)
        path = self.rows / "a.jsonl"
        rows = [json.loads(line) for line in path.read_text().splitlines()]
        rows[0].update(outcome="unscored", code_sha256="c")
        rows[1].update(outcome="unscored", code_sha256="clone", tags=["compiler_clone"])
        path.write_text("".join(json.dumps(row) + "\n" for row in rows))
        required = {}
        validate_rows(self.rows, self.keys, self.registry, recompile_outputs=required)
        self.assertEqual(required, {("a", min(self.keys)): "c"})

    def test_llm_excluded(self):
        self.write("a", self.keys)
        self.write("llm", self.keys)
        with self.assertRaisesRegex(ValueError, "LLM tool"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_unreadable_adapter_output_is_not_a_tool_score(self):
        self.write("a", self.keys)
        self.write("b", self.keys)
        path = self.rows / "b.jsonl"
        records = [json.loads(line) for line in path.read_text().splitlines()]
        records[0]["failure"] = "adapter"
        path.write_text("".join(json.dumps(row) + "\n" for row in records))
        with self.assertRaisesRegex(ValueError, "unreadable adapter output"):
            validate_rows(self.rows, self.keys, self.registry)

SHA = "ab" * 32


class RecompileGateTest(unittest.TestCase):
    """DecBench #69/#127: the gate skipped `*.recompile.jsonl`, so a side file
    of another metric definition or another compiler could be published."""
    GCC = "fbcc-gcc: gcc (GCC) 16.2.0 target=x86_64-linux-gnu; objdump: LLVM version 23.1.6"

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.rows = Path(self.tmp.name)
        self.keys = {("p", "x86_64", "gcc", "O0", "b", f) for f in ("f", "g")}
        self.registry = {"a": {}, "b": {}, "llm": {"llm": True}}
        for tool in ("a", "b"):
            (self.rows / f"{tool}.jsonl").write_text("".join(
                json.dumps(dict(zip(KEY_FIELDS, k), tool=tool, scorer="core+1 ged-budget=9",
                                outcome="scored")) + "\n" for k in sorted(self.keys)))

    def side(self, name="a", **change):
        lines = []
        for k in sorted(self.keys):
            line = dict(zip(KEY_FIELDS, k), tool="a", code_sha256="c",
                        recompile_id="core+1.recompile+abcd", toolchain=self.GCC,
                        recompile={"compiles": True, "similarity": 1.0, "exact": True,
                                   "original_insns": 3, "recompiled_insns": 3})
            line.update(change)
            lines.append({k2: v for k2, v in line.items() if v is not None})
        (self.rows / f"{name}.recompile.jsonl").write_text(
            "".join(json.dumps(x) + "\n" for x in lines))

    def check(self):
        return validate_recompile(self.rows, self.keys, self.registry)

    def test_no_side_file_and_a_good_one_pass(self):
        self.assertEqual(self.check(), 0)
        self.side()
        self.assertEqual(self.check(), 2)

    def test_a_line_without_an_id_or_of_another_definition_or_scorer_is_refused(self):
        self.side(recompile_id=None)
        with self.assertRaisesRegex(ValueError, "without a recompile id"):
            self.check()
        self.side()
        self.side(name="b", recompile_id="core+1.recompile+ffff")
        with self.assertRaisesRegex(ValueError, "different recompile definitions"):
            self.check()
        (self.rows / "b.recompile.jsonl").unlink()
        self.side(recompile_id="core+0.recompile+abcd")
        with self.assertRaisesRegex(ValueError, "beside rows of the scorer core\\+1"):
            self.check()

    def test_a_local_toolchain_two_toolchains_or_an_unmeasured_line_is_refused(self):
        self.side(toolchain="clang --target=x86_64-linux-gnu: clang version 22.1.8; objdump: LLVM version 22.1.8")
        with self.assertRaisesRegex(ValueError, "build image"):
            self.check()
        self.side()
        self.side(name="b", toolchain=self.GCC.replace("16.2.0", "16.1.0"))
        with self.assertRaisesRegex(ValueError, "two toolchains for the x86_64 gcc build"):
            self.check()
        (self.rows / "b.recompile.jsonl").unlink()
        # a valid image toolchain, so only the not-measured check can refuse it
        self.side(recompile=None, not_measured="no toolchain", not_measured_class="coverage")
        with self.assertRaisesRegex(ValueError, r"line that was not measured \(coverage\): no toolchain"):
            self.check()
        # the class decides, never the text: a truth-gap reason marked coverage is refused
        self.side(recompile=None, not_measured="no high_pc in DWARF", not_measured_class="coverage")
        with self.assertRaisesRegex(ValueError, r"not measured \(coverage\)"):
            self.check()
        # a reason without a class is refused too
        self.side(recompile=None, not_measured="no high_pc in DWARF")
        with self.assertRaisesRegex(ValueError, r"not measured \(None\)"):
            self.check()

    def test_a_truth_gap_line_is_published_and_no_tool_is_scored_on_its_target(self):
        # owner decision 2026-12-03: a target property, the same for every tool
        gap = dict(recompile=None, not_measured="no high_pc in DWARF: the original function's range is unknown",
                   not_measured_class="truth_gap")
        self.side(**gap)
        self.side(name="b", tool="b", **gap)
        self.assertEqual(self.check(), 4)
        # then no tool has a score for that target
        self.side(name="b", tool="b")
        with self.assertRaisesRegex(ValueError, "truth gap of one tool's recompile line is scored"):
            self.check()
        # and a truth-gap line still names the build image's toolchain
        self.side(name="b", tool="b", **gap)
        self.side(toolchain="clang --target=x86_64-linux-gnu: clang version 22.1.8", **gap)
        with self.assertRaisesRegex(ValueError, "build image"):
            self.check()

    def test_a_compiler_clone_has_no_line_and_the_table_is_accepted(self):
        # owner decision 2026-12-03: a compiler clone is in no metric, so
        # `recompile_all` writes no line for it; its rows stay (the gate's
        # completeness) and carry the truth-gap tag for every tool
        clone = max(self.keys)
        for tool in ("a", "b"):
            (self.rows / f"{tool}.jsonl").write_text("".join(
                json.dumps(dict(zip(KEY_FIELDS, k), tool=tool, scorer="core+1 ged-budget=9",
                                **({"outcome": "unscored", "tags": ["compiler_clone"]} if k == clone
                                   else {"outcome": "scored"}))) + "\n" for k in sorted(self.keys)))
        others = self.keys - {clone}
        keys, self.keys = self.keys, others
        self.side()
        self.side(name="b", tool="b")
        self.keys = keys
        self.assertEqual(validate_rows(self.rows, self.keys, self.registry), {"a", "b"})
        self.assertEqual(self.check(), 2 * len(others))
        self.assertIn("compiler_clone", TRUTH_GAPS)

    def test_a_line_of_another_target_or_tool_is_refused(self):
        self.side(function="stray")
        with self.assertRaisesRegex(ValueError, "unexpected target"):
            self.check()
        self.side(tool="llm")
        with self.assertRaisesRegex(ValueError, "LLM tool"):
            self.check()
        self.side(code_sha256=None)
        with self.assertRaisesRegex(ValueError, "output's hash"):
            self.check()

    def test_required_recompile_coverage_and_output_hash(self):
        # Only actual non-clone outputs need side files, including outputs
        # that failed source scoring. A missing file is not a truth gap.
        required = {("a", k): "c" for k in self.keys}
        with self.assertRaisesRegex(ValueError, "missing recompile"):
            validate_recompile(self.rows, self.keys, self.registry, required_outputs=required)
        self.side()
        self.assertEqual(validate_recompile(self.rows, self.keys, self.registry,
                                            required_outputs=required), 2)
        path = self.rows / "a.recompile.jsonl"
        lines = path.read_text().splitlines()
        path.write_text(lines[0] + "\n")
        with self.assertRaisesRegex(ValueError, "missing recompile"):
            validate_recompile(self.rows, self.keys, self.registry, required_outputs=required)
        self.side(code_sha256="stale")
        with self.assertRaisesRegex(ValueError, "output hash"):
            validate_recompile(self.rows, self.keys, self.registry, required_outputs=required)

    def test_the_gate_calls_it(self):
        main = (Path(__file__).parent / "leaderboard_gate.py").read_text().split("def main():")[1]
        self.assertIn("validate_recompile(args.rows", main)


class IdentityGateTest(unittest.TestCase):
    """Rows keyed by name, by name and identity, or by identity alone (#43)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.rows = Path(self.tmp.name)
        self.registry = {"a": {}, "b": {}}
        self.f, self.g, self.h = (("p", "x86_64", "gcc", "O0", "b", n) for n in ("f", "g", "h"))
        self.keys = {self.f, self.g, self.h}
        # g and h are folded to one address: one (sha256, entry), two DIEs
        self.bases = {self.f: {"binary_sha256": SHA, "entry": 0x1000},
                      self.g: {"binary_sha256": SHA, "entry": 0x2000},
                      self.h: {"binary_sha256": SHA, "entry": 0x2000}}
        self.dies = {self.f: 0x30, self.g: 0x60, self.h: 0x90}

    def identity(self, key, die=True):
        base = self.bases[key]
        return dict(base, **({"die_offset": self.dies[key], "cu_offset": 0xb} if die else {}))

    def write(self, tool, name="name", identity=True, only=None, mutate=None):
        out = []
        for key in sorted(only or self.keys):
            row = {"tool": tool, "scorer": "s", "outcome": "no_output", "tags": []}
            if name == "name":
                row.update(dict(zip(KEY_FIELDS, key)))
            if identity:
                row["function_id"] = self.identity(key)
            if mutate:
                mutate(key, row)
            out.append(row)
        (self.rows / f"{tool}.jsonl").write_text("".join(json.dumps(r) + "\n" for r in out))

    def validate(self, identities="truth"):
        ids = Identities(self.bases) if identities == "truth" else identities
        return validate_rows(self.rows, self.keys, self.registry, identities=ids)

    def mapped(self, key):
        """A map entry: the identity and the function's range."""
        entry = self.bases[key]["entry"]
        return dict(self.identity(key), ranges=[[entry, entry + 0x20]])

    def full_ids(self):
        ids = Identities(self.bases)
        ids.with_map({k: self.mapped(k) for k in self.keys})
        return ids

    def test_old_rows_new_rows_and_identity_only_rows_in_one_table(self):
        self.write("a", identity=False)             # before schema 2: name key only
        self.write("b", name="identity")            # keyed by identity alone
        self.assertEqual(self.validate(self.full_ids()), {"a", "b"})
        self.write("b", name="name")                # both
        self.assertEqual(self.validate(self.full_ids()), {"a", "b"})

    def test_identity_alone_without_identities_cannot_be_joined(self):
        self.write("a", name="identity")
        self.write("b", name="identity")
        with self.assertRaisesRegex(ValueError, "needs the identities"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_one_name_never_carries_two_identities(self):
        def other_entry(key, row):
            if key == self.f:
                row["function_id"]["entry"] = 0x1004
        self.write("a")
        self.write("b", mutate=other_entry)
        with self.assertRaisesRegex(ValueError, "is not the truth's"):
            self.validate()
        # the truth cannot catch it (no identities given): two tools disagree
        def other_die(key, row):
            if key == self.f:
                row["function_id"]["die_offset"] = 0x31
        self.write("b", mutate=other_die)
        with self.assertRaisesRegex(ValueError, "two different identities under one name"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_a_row_with_the_wrong_die_is_refused_against_the_map(self):
        def other_die(key, row):
            if key == self.g:
                row["function_id"]["die_offset"] = self.dies[self.h]  # h's DIE under g's name
        self.write("a")
        self.write("b", mutate=other_die)
        with self.assertRaisesRegex(ValueError, "die_offset .* is not the truth's"):
            self.validate(self.full_ids())

    def test_one_identity_never_two_names(self):
        def g_claims_h(key, row):
            if key == self.g:
                row["function_id"] = self.identity(self.h)
        self.write("a", identity=False)
        self.write("b", mutate=g_claims_h)
        with self.assertRaisesRegex(ValueError, "one identity under two names"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_a_target_is_not_counted_twice_by_its_two_keys(self):
        self.write("a")
        self.write("b")
        # tool a again, this time keyed by identity alone
        row = {"tool": "a", "scorer": "s", "outcome": "no_output", "tags": [],
               "function_id": self.identity(self.f)}
        (self.rows / "a2.jsonl").write_text(json.dumps(row) + "\n")
        with self.assertRaisesRegex(ValueError, "counted twice"):
            self.validate(self.full_ids())
        # the same row twice, keyed the same way, is kept once as before
        (self.rows / "a2.jsonl").write_text(
            json.dumps(dict(zip(KEY_FIELDS, self.f), tool="a", scorer="s", outcome="no_output",
                            tags=[], function_id=self.identity(self.f))) + "\n")
        self.assertEqual(self.validate(self.full_ids()), {"a", "b"})

    def test_folded_functions_share_sha256_and_entry_and_are_two_targets(self):
        # (sha256, entry) alone cannot tell g from h
        self.assertEqual(identity_key(self.identity(self.g)) != identity_key(self.identity(self.h)), True)
        row = {"tool": "a", "scorer": "s", "outcome": "no_output", "tags": [],
               "function_id": self.identity(self.g, die=False)}
        self.write("b")
        (self.rows / "a.jsonl").write_text(json.dumps(row) + "\n")
        with self.assertRaisesRegex(ValueError, "without a DIE names 2 targets"):
            self.validate(self.full_ids())
        # with the DIE it is g
        row["function_id"] = self.identity(self.g)
        (self.rows / "a.jsonl").write_text(json.dumps(row) + "\n")
        with self.assertRaisesRegex(ValueError, "incomplete"):
            self.validate(self.full_ids())  # only g: f and h are missing

    def test_the_truth_cannot_name_one_identity_twice(self):
        bases = dict(self.bases)
        bases[self.h] = dict(bases[self.g])
        bases[self.g]["die_offset"] = bases[self.h]["die_offset"] = 0x60
        with self.assertRaisesRegex(ValueError, "is claimed by"):
            Identities(bases)

    def map_file(self, entries=None, **header):
        entries = entries if entries is not None else {k: self.mapped(k) for k in sorted(self.keys)}
        head = dict(format=IDENTITY_MAP_FORMAT, truth_sha256="", targets=len(entries),
                    resolved={}, complete=True)
        head.update(header)
        path = self.rows / "map.jsonl"
        lines = [json.dumps(head)] + [json.dumps(dict(zip(KEY_FIELDS, k), **i, resolved="name"))
                                      for k, i in sorted(entries.items())]
        path.write_text("\n".join(lines) + "\n")
        return path

    def test_the_identity_map_must_be_complete_and_of_the_targets(self):
        self.assertEqual(set(load_identity_map(self.map_file(), self.keys)), self.keys)
        with self.assertRaisesRegex(ValueError, "not complete"):
            load_identity_map(self.map_file(complete=False), self.keys)
        with self.assertRaisesRegex(ValueError, "format"):
            load_identity_map(self.map_file(format="other/2"), self.keys)
        part = {k: self.mapped(k) for k in (self.f, self.g)}
        with self.assertRaisesRegex(ValueError, "not of the corpus's targets"):
            load_identity_map(self.map_file(part), self.keys)
        nodie = {k: dict(self.mapped(k), **({} if k != self.f else {"die_offset": None}))
                 for k in self.keys}
        with self.assertRaisesRegex(ValueError, "without a DIE"):
            load_identity_map(self.map_file(nodie), self.keys)

    def test_a_base_identity_next_to_a_die_identity_is_the_rust_conflict(self):
        """`load_table` refuses two identities under one name, a DIE-less one
        next to one with a DIE included; the gate must refuse it too."""
        def base_only(key, row):
            if key == self.f:
                row["function_id"] = self.identity(key, die=False)
        self.write("a", mutate=base_only)
        self.write("b")
        for ids in (None, Identities(self.bases)):
            with self.assertRaisesRegex(ValueError, "two different identities under one name"):
                validate_rows(self.rows, self.keys, self.registry, identities=ids)
        # with a map that has the DIE, a row without it is not the map's identity either
        self.write("a", mutate=base_only)
        with self.assertRaisesRegex(ValueError, "die_offset None is not the truth's"):
            self.validate(self.full_ids())

    def test_a_fabricated_map_is_refused(self):
        digest = "d" * 64
        good = self.map_file(truth_sha256=digest)
        self.assertEqual(set(load_identity_map(good, self.keys, digest)), self.keys)
        # a map of another truth, however complete
        with self.assertRaisesRegex(ValueError, "another truth"):
            load_identity_map(good, self.keys, "e" * 64)
        # the digest is the one the corpus manifest gives
        manifest = [{"path": "truth/gcc-O0/p/targets.json", "sha256": "11" * 32},
                    {"path": "truth/clang-O0/p/targets.json", "sha256": "22" * 32},
                    {"path": "binaries/x", "sha256": "33" * 32}]
        self.assertEqual(truth_digest(manifest), truth_digest(list(reversed(manifest))))
        self.assertNotEqual(truth_digest(manifest), truth_digest(manifest[:2][:1]))
        # a range that is not the function the truth selected (starts elsewhere,
        # or ends before the truth's high_pc)
        bases = {k: dict(v, high_pc=v["entry"] + 0x20) for k, v in self.bases.items()}
        shifted = {k: self.mapped(k) for k in self.keys}
        shifted[self.f] = dict(shifted[self.f], ranges=[[0x1004, 0x1024]])
        with self.assertRaisesRegex(ValueError, "ranges of .* do not start"):
            Identities(bases).with_map(shifted)
        short = {k: self.mapped(k) for k in self.keys}
        short[self.g] = dict(short[self.g], ranges=[[0x2000, 0x2010]])
        with self.assertRaisesRegex(ValueError, "do not start"):
            Identities(bases).with_map(short)
        Identities(bases).with_map({k: self.mapped(k) for k in self.keys})

    def test_a_map_that_disagrees_with_the_truth_is_refused(self):
        moved = {k: self.mapped(k) for k in self.keys}
        moved[self.f] = dict(moved[self.f], entry=0x1004)
        with self.assertRaisesRegex(ValueError, "disagrees with the truth"):
            Identities(self.bases).with_map(moved)
        # a truth that records a DIE and a map that says another
        bases = {k: dict(v, die_offset=self.dies[k]) for k, v in self.bases.items()}
        wrong = {k: self.mapped(k) for k in self.keys}
        wrong[self.f] = dict(wrong[self.f], die_offset=0x99)
        with self.assertRaisesRegex(ValueError, "die_offset"):
            Identities(bases).with_map(wrong)


class SampleSetIsNeverPublishedTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.work = Path(self.tmp.name)
        self.rows = self.work / "rows"
        self.rows.mkdir()
        self.keys = {("p", "x86_64", "gcc", "O0", "b", f"f{i}") for i in range(10)}
        self.registry = {"a": {}, "b": {}}

    def write(self, tool, keys):
        (self.rows / f"{tool}.jsonl").write_text("".join(
            json.dumps(dict(zip(KEY_FIELDS, k), tool=tool, scorer="s", outcome="no_output")) + "\n"
            for k in sorted(keys)))

    def test_a_sample_sized_row_set_is_incomplete_for_the_full_population(self):
        # what `sample run` leaves: every tool has every SAMPLE row, a small part of M1
        sample = set(sorted(self.keys)[:3])
        self.write("a", sample)
        self.write("b", sample)
        with self.assertRaisesRegex(ValueError, "incomplete result sets"):
            validate_rows(self.rows, self.keys, self.registry)

    def test_the_marker_refuses_rows_beside_and_below_it(self):
        refuse_sample(self.rows)  # no marker: nothing to refuse
        (self.work / "SAMPLE.json").write_text("{}")
        with self.assertRaisesRegex(ValueError, "never published"):
            refuse_sample(self.rows)
        with self.assertRaisesRegex(ValueError, "never published"):
            refuse_sample(self.work)

    def test_a_provenance_that_says_sample_is_refused(self):
        other = self.work / "dl" / "eval-x"
        other.mkdir(parents=True)
        (other / "provenance.json").write_text(json.dumps({"tool": "a", "sample": True}))
        with self.assertRaisesRegex(ValueError, "never published"):
            refuse_sample(self.work / "dl")


class ToolCiResultsAreNeverPublishedTest(unittest.TestCase):
    """The tool-CI action (.github/actions/tool-ci) uploads two sample runs of one tool and their
    per-row diff. Each is marked twice, by `SAMPLE.json` and by a provenance that says
    `"sample": true`, so the gate refuses the artifact wherever it is put."""

    ACTION = Path(__file__).resolve().parent.parent / ".github" / "actions" / "tool-ci" / "action.yml"
    PREFIX = re.compile(r"\$\{\{ runner\.temp \}\}/freshbench-tool-ci/(\S+)$")

    def uploaded(self):
        """The paths the action's upload step names, relative to its work directory."""
        text = self.ACTION.read_text()
        step = text[text.index("actions/upload-artifact@"):]
        step = step[:step.index("\n    - ")]
        return [m.group(1) for m in (self.PREFIX.search(l.strip()) for l in step.splitlines()) if m]

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dl = Path(self.tmp.name) / "dl"
        self.art = self.dl / "freshbench-sample-diff-t"
        row = json.dumps(dict(zip(KEY_FIELDS, ("p", "x86_64", "gcc", "O0", "b", "f")),
                              tool="t", scorer="s", outcome="no_output")) + "\n"
        for rel in self.uploaded():
            p = self.art / rel
            if rel.endswith("/rows"):
                p.mkdir(parents=True)
                (p / "t.jsonl").write_text(row)
            elif rel.endswith("SAMPLE.json"):  # what `sample run` writes
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(json.dumps({"sample": True, "label": "sample set"}))
            elif rel.endswith("provenance.json"):  # what the action writes
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(json.dumps({"sample": True, "tool_ci": "freshbench-tool-ci/1", "tool": "t"}))
            elif rel == "diff":  # what `sample diff --out` writes
                p.mkdir(parents=True)
                (p / "diff.json").write_text(json.dumps({"sample": True, "rows": []}))
                (p / "SAMPLE.json").write_text(json.dumps({"sample": True, "diff": "freshbench-sample-diff/1"}))
            else:
                self.fail(f"the test does not know the uploaded path {rel}")

    def test_every_uploaded_rows_directory_has_both_marks_beside_it(self):
        paths = self.uploaded()
        sides = [p[: -len("/rows")] for p in paths if p.endswith("/rows")]
        self.assertEqual(sorted(sides), ["base", "head"])
        for side in sides:
            self.assertIn(f"{side}/SAMPLE.json", paths)
            self.assertIn(f"{side}/provenance.json", paths)
        self.assertIn("diff", paths)

    def test_the_artifact_is_refused_wherever_the_gate_looks(self):
        for d in (self.art / "head" / "rows", self.art / "base" / "rows", self.art / "diff", self.art, self.dl):
            with self.subTest(d=d), self.assertRaisesRegex(ValueError, "never published"):
                refuse_sample(d)

    def test_the_sample_marker_alone_refuses_it_at_every_level(self):
        for side in ("base", "head"):
            (self.art / side / "provenance.json").unlink()
        for d in (self.art / "head" / "rows", self.art / "base" / "rows", self.art / "diff", self.art, self.dl):
            with self.subTest(d=d), self.assertRaisesRegex(ValueError, "never published"):
                refuse_sample(d)

    def test_the_provenance_alone_refuses_it_where_the_gate_reads_provenance(self):
        for side in ("base", "head"):
            (self.art / side / "SAMPLE.json").unlink()
        (self.art / "diff" / "SAMPLE.json").unlink()
        # the gate is given the downloaded artifacts (`--provenance dl`) and searches below them;
        # a rows directory alone has no provenance beside it to read, which is why both marks are kept
        for d in (self.art / "head", self.art, self.dl):
            with self.subTest(d=d), self.assertRaisesRegex(ValueError, "never published"):
                refuse_sample(d)
        for side in ("base", "head"):
            (self.art / side / "provenance.json").unlink()
        # nothing marked is not refused: the marks are what the gate reads
        refuse_sample(self.dl)


class InternalRunsAreNeverPublishedTest(unittest.TestCase):
    """A run that carries one tool over from another sweep is an internal comparison."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.run = Path(self.tmp.name) / "internal-run"
        self.art = self.run / "dl" / "eval-a"
        self.rows = self.art / "rows"
        self.rows.mkdir(parents=True)
        (self.rows / "a.jsonl").write_text("{}\n")

    def refused(self, *dirs):
        with self.assertRaisesRegex(ValueError, "mix sweeps and are never published"):
            refuse_internal(*dirs)

    def test_nothing_marked_is_not_refused(self):
        refuse_internal(self.rows, self.run, Path(self.tmp.name) / "elsewhere")
        (self.art / "provenance.json").write_text(json.dumps({"tool": "a", "internal": False}))
        refuse_internal(self.rows, self.run)

    def test_the_marker_beside_above_and_below_the_input(self):
        for marker_dir, inp, place in ((self.rows, self.rows, "beside"), (self.art, self.rows, "parent"),
                                       (self.run / "dl", self.rows, "grandparent"),
                                       (self.rows, self.run, "below")):
            marker = marker_dir / "INTERNAL.json"
            marker.write_text("{}")
            with self.subTest(place):
                self.refused(inp)
            marker.unlink()
        # a marker further up than the grandparent is not this input's
        (self.run / "INTERNAL.json").write_text("{}")
        refuse_internal(self.rows)
        self.refused(self.run)

    def test_a_provenance_that_says_internal_is_refused_beside_and_below(self):
        (self.art / "provenance.json").write_text(json.dumps({"tool": "a", "internal": True}))
        self.refused(self.rows)
        self.refused(self.run)
        self.refused(self.run / "dl")

    def test_it_fails_closed_on_a_provenance_it_cannot_read_or_a_flag_that_is_not_false(self):
        for text in ("{not json", "", "[]", '{"internal": "false"}', '{"internal": 0}', '{"internal": null}'):
            (self.art / "provenance.json").write_text(text)
            with self.subTest(text):
                self.refused(self.rows)
        for text in ('{"tool": "a"}', '{"tool": "a", "internal": false}'):
            (self.art / "provenance.json").write_text(text)
            refuse_internal(self.rows)

    def test_the_gate_runs_it_on_every_input_before_anything_else(self):
        src = (Path(__file__).parent / "leaderboard_gate.py").read_text()
        self.assertIn("refuse_internal(args.rows, *args.boundaries, *args.provenance)", src)
        self.assertLess(src.index("refuse_sample(args.rows"), src.index("refuse_internal(args.rows"))


class OneSweepTest(unittest.TestCase):
    """Every run of a published table belongs to one sweep, none of them internal:
    the evaluate jobs record both, so an internal Fission run set beside an older
    sweep's runs is refused by the gate however the run list was made up."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dl = Path(self.tmp.name) / "dl"

    def prov(self, run, name, **doc):
        d = self.dl / run / name
        d.mkdir(parents=True)
        (d / "provenance.json").write_text(json.dumps({"tool": "t", "evaluate_run": run, **doc}))

    def test_one_sweep_passes(self):
        self.prov("1", "eval-a", sweep="abc-9")
        self.prov("2", "bound-a", sweep="abc-9")
        require_one_sweep(self.dl)

    def test_two_sweeps_are_refused(self):
        self.prov("1", "eval-a", sweep="abc-9")
        self.prov("2", "eval-b", sweep="def-7")
        with self.assertRaisesRegex(ValueError, "2 sweeps"):
            require_one_sweep(self.dl)

    def test_an_internal_run_beside_an_older_sweep_is_refused_even_without_any_marker(self):
        # what pages dispatched by hand would see: no INTERNAL.json anywhere
        self.prov("1", "eval-a", sweep="abc-9")
        self.prov("900", "eval-fission", sweep="fff-8", internal=True)
        with self.assertRaisesRegex(ValueError, "internal run"):
            require_one_sweep(self.dl)
        with self.assertRaisesRegex(ValueError, "never published"):
            refuse_internal(self.dl)

    def test_a_run_without_a_sweep_or_with_an_unreadable_provenance_is_refused(self):
        self.prov("1", "eval-a")
        with self.assertRaisesRegex(ValueError, "no sweep recorded"):
            require_one_sweep(self.dl)
        (self.dl / "1" / "eval-a" / "provenance.json").write_text("{bad")
        with self.assertRaisesRegex(ValueError, "unreadable"):
            require_one_sweep(self.dl)

    def test_the_gate_calls_it(self):
        src = (Path(__file__).parent / "leaderboard_gate.py").read_text()
        self.assertIn("require_one_sweep(*args.provenance)", src)
        self.assertIn("verify_sweep_runs(args.provenance, args.sweep_manifests)", src)


class SweepManifestTest(unittest.TestCase):
    """`sweep` and `internal` are free inputs of evaluate.yml; the sweep's own
    manifest says which runs it started."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.dl, self.man = self.root / "dl", self.root / "man"

    def prov(self, run, name="eval-a", sweep="abc123def-77", **doc):
        d = self.dl / str(run) / name
        d.mkdir(parents=True, exist_ok=True)
        (d / "provenance.json").write_text(json.dumps({"tool": "t", "evaluate_run": str(run), "sweep": sweep, **doc}))

    def manifest(self, sweep="abc123def-77", **doc):
        d = self.man / f"sweep-{sweep}"
        d.mkdir(parents=True, exist_ok=True)
        (d / "sweep.json").write_text(json.dumps({"id": sweep, "runs": [101, 102], **doc}))

    def refused(self, pattern):
        with self.assertRaisesRegex(ValueError, pattern):
            verify_sweep_runs([self.dl], self.man)

    def test_runs_listed_in_their_sweep_pass(self):
        self.prov(101)
        self.prov(102, "bound-a")
        self.manifest()
        verify_sweep_runs([self.dl], self.man)

    def test_a_forged_sweep_id_is_refused(self):
        # a Fission-only run dispatched by hand under a real sweep's id: it records that sweep
        # and internal=false, and passes require_one_sweep beside the sweep's other runs
        self.prov(101)
        self.prov(999, "eval-fission")
        self.manifest()
        require_one_sweep(self.dl)
        self.refused("run 999 is not one of sweep abc123def-77's runs")

    def test_a_missing_or_unreadable_manifest_fails_closed(self):
        self.prov(101)
        self.refused("no readable manifest")
        d = self.man / "sweep-abc123def-77"
        d.mkdir(parents=True)
        (d / "sweep.json").write_text("{bad")
        self.refused("no readable manifest")
        (d / "sweep.json").write_text(json.dumps({"id": "x"}))
        self.refused("no list of runs")

    def test_a_manifest_of_an_internal_run_is_refused(self):
        self.prov(101)
        self.manifest(internal=True)
        self.refused("internal run")

    def test_an_evaluate_rerun_of_a_listed_run_is_still_that_run(self):
        # sweep-collect reruns failed jobs: same run id, another attempt
        self.prov(101)
        self.prov(101, "eval-b")
        self.manifest()
        verify_sweep_runs([self.dl], self.man)


class SampleSectionIsKeptApartTest(unittest.TestCase):
    """Sample results (sample.yml) never reach the leaderboard's inputs, and no
    deploy publishes a sample section."""

    ROOT = Path(__file__).resolve().parent.parent

    def test_the_published_section_is_refused_wherever_the_gate_looks(self):
        with tempfile.TemporaryDirectory() as tmp:
            # the files `freshbench sample site` writes, fed in as official inputs
            section = Path(tmp) / "dl" / "sample-site"
            section.mkdir(parents=True)
            (section / "SAMPLE.json").write_text('{"sample": true}')
            (section / "results.json").write_text('{"sample": true, "tools": []}')
            (section / "index.html").write_text("<!doctype html>")
            refuse_sample(Path(tmp) / "elsewhere")  # nothing there: nothing to refuse
            with self.assertRaisesRegex(ValueError, "never published"):
                refuse_sample(Path(tmp) / "dl")
            with self.assertRaisesRegex(ValueError, "never published"):
                refuse_sample(section)

    @staticmethod
    def load(name):
        import yaml
        return yaml.safe_load((SampleSectionIsKeptApartTest.ROOT / ".github" / "workflows" / name).read_text())

    def test_pages_fetches_the_section_after_the_gate_straight_into_the_site(self):
        steps = self.load("pages.yml")["jobs"]["build"]["steps"]
        runs = [s.get("run", "") for s in steps]
        index = lambda needle: next(i for i, r in enumerate(runs) if needle in r)
        gate, fetch, report = index("ci/collect_runs.sh"), index("fetch_sample_section"), index("ci/corpus_pages.py report")
        self.assertLess(gate, fetch)
        self.assertLess(fetch, report)
        # the fetch writes into site/sample/ and nowhere else
        self.assertEqual(runs[fetch].strip(), "python3 ci/fetch_sample_section.py site/sample")
        for r in runs:
            if "fetch_sample_section" not in r:
                self.assertNotIn("site/sample", r.replace("Path(\"site/sample/index.html\")", ""))
        # the gate's and the report's inputs never name the section (the
        # report of every corpus is ci/corpus_pages.py's `report`)
        self.assertNotIn("sample", (self.ROOT / "ci" / "collect_runs.sh").read_text())
        pages = (self.ROOT / "ci" / "corpus_pages.py").read_text()
        self.assertNotIn("sample", pages[pages.index("def report("):pages.index("def main(")])
        for r in runs:
            if "freshbench report" in r:
                self.assertNotIn("site/sample", "\n".join(l for l in r.splitlines() if "freshbench report" in l))

    def test_both_deploy_paths_carry_the_section_and_nothing_else_deploys_it(self):
        pages = self.load("pages.yml")
        for name in ("bootstrap", "build"):
            runs = " ".join(s.get("run", "") for s in pages["jobs"][name]["steps"])
            self.assertIn("fetch_sample_section.py", runs, name)
        self.assertEqual(pages["concurrency"]["group"], "pages")
        # no sample-only deploy: the section reaches the site only with a pages.yml deploy
        self.assertFalse((self.ROOT / ".github" / "workflows" / "sample-deploy.yml").exists())

    def test_sample_yml_only_uploads_a_preview(self):
        wf = self.load("sample.yml")
        self.assertEqual(set(wf["jobs"]), {"build", "run", "bound", "site"})
        trigger = wf[True] if True in wf else wf["on"]  # PyYAML reads `on` as True
        self.assertEqual(set(trigger["workflow_dispatch"]["inputs"]), {"tools", "publish"})
        self.assertIs(trigger["workflow_dispatch"]["inputs"]["publish"]["default"], False)
        jobs = json.dumps(wf["jobs"])  # no comments
        for forbidden in ("pages.yml", "gh workflow run", "pages\": \"write", "deploy-pages", "id-token",
                          "upload-pages-artifact", "--others"):
            self.assertNotIn(forbidden, jobs, forbidden)
        uploads = {job: [s["with"]["name"] for s in wf["jobs"][job]["steps"] if "upload-artifact" in s.get("uses", "")]
                   for job in wf["jobs"]}
        self.assertEqual(uploads["site"], ["sample-preview", "sample-site"])
        # the section pages.yml takes is uploaded only by a publishing run whose
        # publication gate passed, after every tool's job
        steps = wf["jobs"]["site"]["steps"]
        gate = next(i for i, s in enumerate(steps) if "sample_publish.py check" in s.get("run", ""))
        site = next(i for i, s in enumerate(steps) if s.get("with", {}).get("name") == "sample-site")
        self.assertLess(gate, site)
        self.assertEqual(steps[site]["if"], "inputs.publish && steps.pub.outputs.ok == 'true'")
        self.assertEqual(steps[site]["with"]["path"], "sample-site")
        refuse = next(s for s in steps if s.get("name") == "refuse to publish a partial sample")
        self.assertEqual(refuse["if"], "inputs.publish && steps.pub.outputs.ok != 'true'")
        self.assertEqual(uploads["run"], ["sample-out-${{ matrix.tool }}"])
        self.assertEqual(uploads["bound"], ["sample-bound-${{ matrix.tool }}"])
        self.assertEqual(sorted(uploads["build"]), ["bins", "revng-dist", "sample-data"])
        # corpus files and outputs named after a `.O__...` binary must survive the hand-over between jobs
        for job, name in (("build", "sample-data"), ("run", "sample-out-${{ matrix.tool }}")):
            step = next(s for s in wf["jobs"][job]["steps"] if s.get("with", {}).get("name") == name)
            self.assertIs(step["with"].get("include-hidden-files"), True, name)

    def test_publish_of_a_retired_corpus_is_refused_before_any_tool_runs(self):
        # owner decision 2026-12-21: M1 is retired, so its sample never publishes;
        # the dispatch fails at once instead of after hours of tool runs
        steps = self.load("sample.yml")["jobs"]["build"]["steps"]
        i = next(i for i, s in enumerate(steps) if s.get("name") == "refuse to publish the sample of a retired corpus")
        self.assertEqual(steps[i]["if"], "inputs.publish")
        self.assertIn('if [ "$(python3 ci/corpora.py retired m1)" != false ]; then', steps[i]["run"])
        self.assertIn("exit 1", steps[i]["run"])
        self.assertEqual([s.get("uses", "").split("@")[0] for s in steps[:i]], ["actions/checkout"])
        r = subprocess.run([sys.executable, "ci/corpora.py", "retired", "m1"], cwd=self.ROOT, capture_output=True,
                           text=True)
        self.assertEqual(r.stdout, "true\n", r.stderr)

    def test_every_tool_runs_the_same_way_and_the_page_needs_all_of_them(self):
        wf = self.load("sample.yml")
        run, site = wf["jobs"]["run"], wf["jobs"]["site"]
        self.assertEqual(run["strategy"]["matrix"], {"tool": "${{ fromJSON(needs.build.outputs.tools) }}"})
        self.assertFalse(run["strategy"]["fail-fast"])
        # the page is written only after every tool's job succeeded: its `if:` lets no
        # failure through, only a boundary track with no lister to run
        # (test_a_run_without_listers_still_makes_a_page_and_any_failure_stops_it)
        self.assertEqual(site["needs"], ["build", "run", "bound"])
        self.assertNotIn("failure()", site["if"])
        self.assertNotIn("always()", site["if"])
        step = next(s for s in run["steps"] if s.get("name") == "the tool on the sample")["run"]
        # one command for every tool, the sample's addresses only; Fission differs only in how it is started
        self.assertEqual(step.count("sample run data/m1 --sample corpus/m1/sample.jsonl --work sample-run --tool"), 2)
        self.assertNotIn("--others", step)
        info = next(s for s in site["steps"] if "sample_tools.py info" in s.get("run", ""))
        self.assertIn('--tools "$TOOLS" --bound-tools "$BOUND"', info["run"])
        self.assertEqual(site["env"]["TOOLS"], "${{ needs.build.outputs.tools }}")
        self.assertEqual(site["env"]["BOUND"], "${{ needs.build.outputs.bound }}")

    def test_the_boundary_track_runs_as_evaluate_runs_it(self):
        wf, ev = self.load("sample.yml"), self.load("evaluate.yml")
        bound, ev_run = wf["jobs"]["bound"], ev["jobs"]["run"]
        self.assertEqual(bound["strategy"]["matrix"], {"tool": "${{ fromJSON(needs.build.outputs.bound) }}"})
        self.assertFalse(bound["strategy"]["fail-fast"])
        self.assertEqual(bound["timeout-minutes"], ev_run["timeout-minutes"])
        # the same deadline and memory cap as an evaluate job of the track
        for name in ("job deadline", "memory cap"):
            self.assertEqual(next(s for s in ev_run["steps"] if s.get("name") == name),
                             next(s for s in bound["steps"] if s.get("name") == name), name)
        step = next(s for s in bound["steps"] if s.get("name") == "function boundaries")
        ev_step = next(s for s in ev_run["steps"] if s.get("name") == "function boundaries")
        # the same environment (none since borer lists ends in one call, borer#35)
        self.assertEqual(step.get("env"), ev_step.get("env"))
        # one command per variant for every tool; Fission differs only in how it is started
        self.assertIn("for v in as-built no-unwind; do", step["run"])
        self.assertEqual(step["run"].count('boundaries "$RUNNER_TEMP/root" --jobs $J --deadline "$FB_DEADLINE" --variant $v --out "$o" --tool'), 2)
        self.assertIn('sample prepare data/m1 --sample corpus/m1/sample.jsonl', step["run"])
        # kills where R5 reads them, above the boundary rows
        self.assertIn('"$O/oom-kills.txt"', step["run"])

    def test_a_run_without_listers_still_makes_a_page_and_any_failure_stops_it(self):
        # naming only rev.ng (no lister) leaves the boundary matrix empty: the job is
        # skipped, not failed, and the page is still made; a failed or cancelled job
        # of either track stops it (fail closed)
        jobs = self.load("sample.yml")["jobs"]
        self.assertEqual(jobs["bound"]["if"], "needs.build.outputs.bound != '[]'")
        self.assertEqual(jobs["site"]["if"], "${{ !cancelled() && needs.run.result == 'success' && "
                                             "(needs.bound.result == 'success' || needs.bound.result == 'skipped') }}")

    def test_recompilation_runs_in_the_pinned_image_offline_and_without_capabilities(self):
        run = self.load("sample.yml")["jobs"]["run"]
        step = next(s for s in run["steps"] if s.get("name") == "recompile the tool's outputs")["run"]
        self.assertIn("source ci/pins.env", step)
        for flag in ("--network none", "--cap-drop ALL", "--security-opt no-new-privileges", "--memory 12g"):
            self.assertIn(flag, step)
        self.assertIn('"$BUILD_IMAGE_CROSS" freshbench recompile /root-in --tool "$MATRIX_TOOL"', step)
        # the corpus and outputs are mounted read-only
        self.assertIn('sample-run/root:/root-in:ro', step)
        self.assertIn('sample-run/rows/$MATRIX_TOOL.recompile.jsonl', step)
        # inside the run job's 350 minutes, after the 290-minute decompile deadline
        self.assertEqual(next(s for s in run["steps"] if s.get("name") == "recompile the tool's outputs")["timeout-minutes"], 45)

    def test_the_tools_are_built_exactly_as_evaluate_builds_them(self):
        # same pinned inputs, same cache keys: a tool on the sample is the tool of the sweep
        ev, sa = self.load("evaluate.yml")["jobs"]["build"]["steps"], self.load("sample.yml")["jobs"]["build"]["steps"]
        ids = ("fc", "uc", "grc", "rc", "r2c", "b2c", "rvc")

        def after(steps, cache_id, n):
            i = next(i for i, s in enumerate(steps) if s.get("id") == cache_id)
            return steps[i:i + n]

        for cache_id in ids:
            n = 3 if cache_id == "rvc" else 2  # revng also uploads its archive
            with self.subTest(cache=cache_id):
                for e, s in zip(after(ev, cache_id, n), after(sa, cache_id, n)):
                    self.assertEqual({k: v for k, v in e.items() if k != "if"}, {k: v for k, v in s.items() if k != "if"})
                    if "if" in e:
                        self.assertEqual(e["if"].replace("contains(inputs.tools,", "contains(fromJSON(steps.tools.outputs.all),"),
                                         s["if"])
        ev_run = self.load("evaluate.yml")["jobs"]["run"]["steps"]
        sa_run = self.load("sample.yml")["jobs"]["run"]["steps"]
        for name in ("memory cap",):
            self.assertEqual(next(s for s in ev_run if s.get("name") == name), next(s for s in sa_run if s.get("name") == name))
        self.assertIn({"run": 'ci/setup_tool.sh "$MATRIX_TOOL"'}, sa_run)

    def test_the_sample_job_is_guarded_to_main_and_a_trusted_trigger(self):
        wf = self.load("sample.yml")
        self.assertEqual(wf["jobs"]["build"]["if"], "github.ref == 'refs/heads/main'")
        self.assertEqual(wf["permissions"], {})
        for job in wf["jobs"].values():
            self.assertEqual(job["permissions"], {"contents": "read"})
        trigger = wf[True] if True in wf else wf["on"]  # PyYAML reads `on` as True
        self.assertEqual(set(trigger), {"workflow_dispatch"})
        # inputs reach a shell only through env, never expanded into a script
        for job in wf["jobs"].values():
            for step in job["steps"]:
                self.assertNotIn("${{", step.get("run", ""))
        # the input that picks the tools is validated by ci/sample_tools.py, not interpolated
        steps = wf["jobs"]["build"]["steps"]
        step = next(s for s in steps if "inputs.tools" in json.dumps(s))
        self.assertEqual(step["env"], {"WANT": "${{ inputs.tools }}"})
        self.assertIn("sample_tools.py matrix", step["run"])
        self.assertEqual(json.dumps(wf["jobs"]).count("inputs.tools"), 1)

    def test_the_bootstrap_history_check_counts_push_triggered_deploys_too(self):
        steps = self.load("pages.yml")["jobs"]["bootstrap"]["steps"]
        guard = next(s for s in steps if s.get("id") == "guard")["run"]
        self.assertIn("workflows/pages.yml/runs?", guard)
        self.assertNotIn("event=", guard)  # a push-triggered run is a deploy too
        self.assertIn("filter=all", guard)  # and so is an earlier attempt of a re-run


class BoundaryGateTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.bins = {("p", "x86_64", "gcc", "O0", b) for b in ("b1", "b2")}
        self.registry = {"a": {}, "b": {}, "llm": {"llm": True}}

    def write(self, run, tool, variant, bins, **extra):
        d = self.root / run / f"bound-{tool}" / "boundaries"
        d.mkdir(parents=True, exist_ok=True)
        rows = [dict(zip(BINARY_FIELDS, key), tool=tool, variant=variant, truth=1, **extra)
                for key in sorted(bins)]
        with (d / f"{tool}-{variant}.jsonl").open("a") as f:
            f.write("".join(json.dumps(r) + "\n" for r in rows))
        (d / "summary.json").write_text("{}")

    def both(self, tool, bins, run="1"):
        self.write(run, tool, "as-built", bins)
        self.write(run, tool, "no-unwind", bins)

    def test_complete_including_explicit_failures(self):
        self.both("a", self.bins)
        self.write("1", "b", "as-built", self.bins, error="timeout after 60s")
        self.write("1", "b", "no-unwind", self.bins)
        self.assertEqual(validate_boundaries([self.root], self.bins, self.registry), {"a", "b"})

    def test_a_row_cut_off_by_the_job_deadline_is_refused_but_the_tools_limits_are_not(self):
        self.both("a", self.bins)
        for tool_limit in ("timeout after 60s", "timeout after 3600s: the binary's time budget is spent"):
            self.write("1", "b", "as-built", self.bins, error=tool_limit)
            self.write("1", "b", "no-unwind", self.bins)
            self.assertEqual(validate_boundaries([self.root], self.bins, self.registry), {"a", "b"})
            (self.root / "1" / "bound-b" / "boundaries" / "b-as-built.jsonl").unlink()
        self.write("1", "b", "as-built", {min(self.bins)}, error="timeout after 17400s: the job's time budget is spent")
        self.write("1", "b", "as-built", self.bins - {min(self.bins)})
        with self.assertRaisesRegex(ValueError, "job's own deadline"):
            validate_boundaries([self.root], self.bins, self.registry)

    def test_unreadable_boundary_output_is_not_a_tool_score(self):
        self.both("a", self.bins)
        self.write("1", "b", "as-built", self.bins,
                   error="adapter failed: output is not JSON: output exceeds limit")
        self.write("1", "b", "no-unwind", self.bins)
        with self.assertRaisesRegex(ValueError, "unreadable adapter output"):
            validate_boundaries([self.root], self.bins, self.registry)

    def test_a_cancelled_job_leaves_a_tool_incomplete(self):
        self.both("a", self.bins)
        self.both("b", {min(self.bins)})
        with self.assertRaisesRegex(ValueError, "incomplete boundary results: b as-built, b no-unwind"):
            validate_boundaries([self.root], self.bins, self.registry)

    def test_an_opted_out_engine_never_blocks_the_gate(self):
        """radare2 runs the boundary job to export its tracks (`"boundaries": false`);
        its rows are not published, so an incomplete or lost job of it gates nothing,
        and it is not among the tools the boundary table has."""
        registry = {**self.registry, "e": {"boundaries": False}}
        self.both("a", self.bins)
        self.both("e", {min(self.bins)})
        self.assertEqual(validate_boundaries([self.root], self.bins, registry), {"a"})
        # the same job of a tool that did not opt out is incomplete
        with self.assertRaisesRegex(ValueError, "e as-built"):
            validate_boundaries([self.root], self.bins, {**registry, "e": {}})
        # an opted-out tool is still a registered tool
        self.both("zz", self.bins)
        with self.assertRaisesRegex(ValueError, "unknown tool"):
            validate_boundaries([self.root], self.bins, registry)

    def test_one_variant_missing(self):
        self.both("a", self.bins)
        self.write("1", "b", "as-built", self.bins)
        with self.assertRaisesRegex(ValueError, "b no-unwind"):
            validate_boundaries([self.root], self.bins, self.registry)

    def test_same_row_twice_is_kept_once_but_two_versions_are_refused(self):
        self.both("a", self.bins, run="1")
        self.both("a", self.bins, run="2")
        validate_boundaries([self.root], self.bins, self.registry)
        self.write("3", "a", "as-built", {min(self.bins)}, error="different")
        with self.assertRaisesRegex(ValueError, "disagree"):
            validate_boundaries([self.root], self.bins, self.registry)

    def test_stray_binary_and_llm_tool(self):
        self.both("a", self.bins | {("p", "x86_64", "gcc", "O0", "stray")})
        with self.assertRaisesRegex(ValueError, "unexpected binary"):
            validate_boundaries([self.root], self.bins, self.registry)

    def test_llm_tool_refused(self):
        self.both("llm", self.bins)
        with self.assertRaisesRegex(ValueError, "LLM tool"):
            validate_boundaries([self.root], self.bins, self.registry)

    def test_no_boundary_rows_is_allowed(self):
        self.assertEqual(validate_boundaries([], self.bins, self.registry), set())


class ReuseGateTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        record = {"stripped_sha256": "s", "functions": [
            {"address": 0x21, "name": "g"}, {"address": 0x10, "name": "f", "thumb": True}]}
        self.facts = {("armv7-gcc-O0", "p", "b"): truth_facts({}, record)}
        self.registry = {"ghidra": {}, "angr": {}, "fission": {}}
        self.parts = {"schema": "1", "track": "decompile", "tool": "ghidra", "tool_version": "ghidra 1",
                      "adapter_sha256": "a", "env_sha256": "e", "harness_sha256": "h",
                      "build": "armv7-gcc-O0", "project": "p", "binary": "b", "stripped_sha256": "s",
                      "binary_timeout_s": "1800", "function_timeout_s": "300", "jobs": "3",
                      **self.facts[("armv7-gcc-O0", "p", "b")]}

    def entry(self, reused_from="41", **change):
        parts = dict(self.parts, **change)
        e = {"parts": parts, "key": reuse_key(parts), "reusable": True}
        if reused_from:
            e.update(reused_from=reused_from, source_key=e["key"])
        return e

    def run_gate(self, *entries, tool="ghidra", job=0):
        d = self.root / "dl" / f"{job}"
        d.mkdir(parents=True, exist_ok=True)
        (d / "provenance.json").write_text(json.dumps(
            {"tool": tool, "tool_version": f"{tool} 1", "track": "decompile", "project": "p",
             "reuse": list(entries)}))
        return validate_reuse([self.root / "dl"], self.facts, self.registry)

    def refused(self, pattern, entry, **kw):
        with self.assertRaisesRegex(ValueError, pattern):
            self.run_gate(entry, **kw)

    def test_key_and_requests_match_the_harness(self):
        # reuse.rs: requests are "<addr with thumb bit> <name>" in address order
        self.assertEqual(self.parts["requests_sha256"],
                         __import__("hashlib").sha256(b"0x11 f\n0x21 g\n").hexdigest())
        # reuse.rs the_key_is_the_hash_of_sorted_compact_json
        self.assertEqual(reuse_key({"b": "2\n\"\u00e9", "a": "1"}),
                         __import__("hashlib").sha256(
                             '{"a":"1","b":"2\\n\\"\u00e9"}'.encode()).hexdigest())

    def test_fresh_and_exactly_matching_reuse_pass(self):
        self.assertEqual(self.run_gate(self.entry(reused_from=None), self.entry()), (2, 1))
        # jobs without reuse records (older runs) are not refused
        self.assertEqual(validate_reuse([], self.facts, self.registry), (0, 0))

    def test_reused_key_that_does_not_match_is_refused(self):
        e = self.entry()
        e["source_key"] = reuse_key(dict(self.parts, env_sha256="other"))
        self.refused("does not match", e)
        e = self.entry()
        del e["source_key"]
        self.refused("does not match", e)

    def test_key_must_be_the_hash_of_its_parts(self):
        e = self.entry()
        e["parts"]["env_sha256"] = "edited"
        self.refused("not the hash", e)

    def test_parts_must_describe_this_job_and_corpus(self):
        for change, pattern in [
            ({"tool": "angr"}, "another tool"), ({"tool_version": "ghidra 2"}, "another tool version"),
            ({"track": "boundaries"}, "another track"), ({"project": "q"}, "another project"),
            ({"binary": "c"}, "not a binary of the corpus"), ({"stripped_sha256": "x"}, "another binary file"),
            ({"requests_sha256": "x"}, "other requested functions"),
        ]:
            with self.subTest(change=change):
                self.refused(pattern, self.entry(**change))

    def test_fission_and_unusable_outputs_are_never_reused(self):
        self.refused("fission output was reused",
                     self.entry(tool="fission", tool_version="fission 1"), tool="fission")
        e = self.entry()
        e["reusable"] = False
        self.refused("marked unusable", e)
        self.refused("from no run", self.entry(reused_from="not-a-run"))

    def test_one_tool_one_environment(self):
        self.run_gate(self.entry(reused_from=None), job=0)
        with self.assertRaisesRegex(ValueError, "two environments"):
            self.run_gate(self.entry(reused_from=None, env_sha256="different"), job=1)

    def test_one_tool_one_adapter_and_harness(self):
        for field in ("adapter_sha256", "harness_sha256"):
            with self.subTest(field=field):
                self.run_gate(self.entry(), job=0)
                with self.assertRaisesRegex(ValueError, "two versions, adapters or harnesses"):
                    self.run_gate(self.entry(**{field: "other"}), job=1)
                (self.root / "dl" / "1" / "provenance.json").unlink()


if __name__ == "__main__":
    unittest.main()


class ProvenancePresentTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dl = Path(self.tmp.name) / "dl"
        self.entry = {"key": "k", "reusable": True, "parts": {"binary": "b"}}

    def job(self, name, sub="rows", tool="a", rows_tool=None, provenance=True, reuse=None,
            oom=False, took=(), nested=False, track="decompile", timing=True):
        d = self.dl / "41" / name
        where = d / sub / "x" if nested else d / sub
        where.mkdir(parents=True)
        (where / "t.jsonl").write_text(json.dumps({"tool": rows_tool or tool}) + "\n")
        if provenance:
            (d / "provenance.json").write_text(json.dumps(
                {"tool": tool, "track": track, "reuse": [self.entry] if reuse is None else reuse}))
        if oom:
            (d / "oom-kills.txt").write_text("1\n")
        if track == "decompile" and timing:
            t = d / "results" / tool / "gcc-O0" / "p"
            t.mkdir(parents=True)
            (t / "timing.jsonl").write_text("".join(
                json.dumps({"binary": b, "reused_from": "40"}) + "\n" for b in took)
                + json.dumps({"binary": "fresh"}) + "\n")

    def refused(self, pattern, row_files=None):
        with self.assertRaisesRegex(ValueError, pattern):
            validate_provenance_present([self.dl], row_files)

    def test_every_job_with_results_has_provenance(self):
        self.job("eval-p-x86_64-a")
        self.job("bound-p-x86_64-a", "boundaries")
        self.job("eval-p-x86_64-fission", tool="fission", reuse=[])
        self.assertEqual(validate_provenance_present([self.dl], 2), 3)

    def test_no_job_at_all_is_refused(self):
        # rglob on a directory that is not there finds nothing
        self.refused("no job with results")

    def test_rows_without_provenance_are_refused(self):
        self.job("eval-p-x86_64-a")
        self.job("eval-p-x86_64-b", tool="b", provenance=False)
        self.refused("1 problems in the provenance of 2 jobs")

    def test_boundaries_without_provenance_are_refused(self):
        self.job("bound-p-x86_64-b", "boundaries", provenance=False)
        self.refused("1 problems")

    def test_nested_row_files_count_like_collect_runs_finds_them(self):
        # ci/collect_runs.sh copies */rows/*.jsonl, nested ones included
        self.job("eval-p-x86_64-b", tool="b", provenance=False, nested=True)
        self.refused("1 problems")

    def test_provenance_of_another_tool_is_refused(self):
        self.job("eval-p-x86_64-a", tool="a", rows_tool="b")
        self.refused("1 problems")

    def test_a_reusable_tool_must_list_its_outputs(self):
        self.job("eval-p-x86_64-a", reuse=[])
        self.refused("1 problems")

    def test_an_oom_job_may_list_none_unless_it_took_outputs(self):
        self.job("eval-p-x86_64-a", reuse=[], oom=True, took=[])
        self.assertEqual(validate_provenance_present([self.dl]), 1)
        self.job("eval-q-x86_64-a", reuse=[], oom=True, took=["b"])
        self.refused("1 problems")

    def test_the_oom_exception_needs_a_decompile_timing(self):
        # a boundary job records reuse nowhere but its list: nothing to check
        self.job("bound-p-x86_64-a", "boundaries", reuse=[], oom=True, track="boundaries")
        self.refused("1 problems")

    def test_the_oom_exception_needs_the_timing_itself(self):
        self.job("eval-p-x86_64-a", reuse=[], oom=True, timing=False)
        self.refused("1 problems")

    def test_rows_taken_from_earlier_runs_must_be_listed(self):
        self.job("eval-p-x86_64-a", took=["b"])
        self.refused("1 problems")
        self.entry = dict(self.entry, reused_from="40", source_key="k")
        self.job("eval-q-x86_64-a", took=["b"])
        (self.dl / "41" / "eval-p-x86_64-a" / "provenance.json").unlink()
        (self.dl / "41" / "eval-p-x86_64-a" / "rows" / "t.jsonl").unlink()
        self.assertEqual(validate_provenance_present([self.dl]), 1)

    def test_scored_row_files_must_all_come_from_jobs(self):
        self.job("eval-p-x86_64-a")
        self.refused("2 row files scored, 1 found", row_files=2)


def unscored_tags(src):
    """Every tag dataset.rs puts on a row it does not score: the string
    literals and `&str` constants in `row.tags = vec![..]`, `tags: vec![..]`
    and `unscored("..")`, outside its tests."""
    src = src.split("#[cfg(test)]")[0]
    consts = dict(re.findall(r'pub const (\w+): &str = "([^"]+)";', src))
    tags = set(re.findall(r'unscored\("([^"]+)"\)', src))
    for body in re.findall(r'tags(?: =|:) vec!\[([^\]]*)\]', src):
        for item in re.findall(r'"([^"]+)"\.into\(\)|\b([A-Z_]+)\.into\(\)', body):
            tags.add(item[0] or consts[item[1]])
    return tags


class TimingCoverageTest(unittest.TestCase):
    """`evaluate.yml` runs an ordinary project as one job over all its builds,
    and `provenance write` records such a job's build as `all`."""

    FACTS = {("gc-Nl", "p", "b"): {"functions": 2}, ("aarch64-gc-default", "p", "b"): {"functions": 2}}

    def job(self, build):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        d = Path(tmp.name)
        (d / "rows").mkdir()
        (d / "rows" / "kuna.jsonl").write_text("{}\n")
        (d / "provenance.json").write_text(json.dumps(
            {"tool": "kuna", "track": "decompile", "project": "p", "build": build}))
        lines = [{"tool": "kuna", "track": "decompile", "project": "p", "binary": "b", "arch": arch,
                  "compiler": "gc", "config": config, "functions": 2, "jobs": 1, "calls": 1,
                  "failed_calls": 0, "wall_s": 1.0, "cpu_s": 1.0, "max_rss_mb": 1.0}
                 for arch, config in (("x86_64", "Nl"), ("aarch64", "default"))]
        (d / "timing.jsonl").write_text("".join(json.dumps(t) + "\n" for t in lines))
        return d

    def test_a_job_over_all_builds_may_time_any_build(self):
        validate_timing_coverage([self.job("all")], self.FACTS)

    def test_a_job_of_one_build_times_only_that_build(self):
        with self.assertRaisesRegex(ValueError, "timing of another build"):
            validate_timing_coverage([self.job("gc-Nl")], self.FACTS)


class OurFailuresTest(unittest.TestCase):
    DATASET = Path(__file__).parent.parent / "crates/freshbench/src/dataset.rs"

    def test_every_unscored_tag_is_classified_exactly_once(self):
        # a new tag in dataset.rs fails here until the gate says whose
        # failure it is; a renamed one fails here too
        classes = [set(OUR_FAILURES), TRUTH_GAPS, TOOL_FAILURES]
        self.assertEqual(sum(map(len, classes)), len(set().union(*classes)), "a tag in two classes")
        self.assertEqual(unscored_tags(self.DATASET.read_text()), set().union(*classes))
        # a compiler clone at the entry is the truth's gap, never the tool's
        self.assertEqual(TRUTH_GAPS, {"source_missing", "compiler_clone"})

    def test_a_new_tag_is_noticed(self):
        src = self.DATASET.read_text()
        for added in ('row.tags = vec!["truth_was_late".into()];\n',
                      'return unscored("adapter_was_late");\n',
                      'pub const LATE: &str = "late";\nrow.tags = vec![LATE.into()];\n'):
            new = unscored_tags(added + src) - unscored_tags(src)
            self.assertEqual(len(new), 1, added)
