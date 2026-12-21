"""Enumeration of an open M2 rule: no cutoff, no star cap, popularity strata
(selection/enumerate_created.py `build_open`; docs/rfc-m2-corpus.md 8.0 and M2-D22).

GitHub is a stub that answers search queries from a fixed universe of repositories, with the
search API's limits: 100 results per page, at most 10 pages, results in star order. The cutoff
path of the same script is tested in ci/test_m2_qualify.py.
"""
import datetime
import gzip
import importlib.util
import json
import os
import re
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
M1 = str(ROOT / "selection" / "m1" / "m1.json")


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


en = load(ROOT / "selection" / "enumerate_created.py", "enumerate_created")

RULE = {
    "corpus": "m2-test",
    "projects": 6,
    "candidates": {
        "github_language": "C",
        "licenses": {"mit": "MIT", "gpl-3.0": "GPL-3.0", "other": "NOASSERTION"},
        "stars": [50, None],
        "max_size_kb": 2097152,
        "qualifiers": "fork:false archived:false template:false",
    },
    "popularity_strata": {
        "bands": [{"name": "50-499", "stars": [50, 499]}, {"name": "500-4999", "stars": [500, 4999]},
                  {"name": ">=5000", "stars": [5000, None]}],
        "share": {"per_band": {"50-499": 2, "500-4999": 2, ">=5000": 2}},
        "pin_prefix": {"per_band": {"50-499": 5, "500-4999": 5, ">=5000": 5}},
    },
}
LICS = [("mit", "MIT"), ("gpl-3.0", "GPL-3.0"), (None, None), ("cc0-1.0", "CC0-1.0"), ("other", "NOASSERTION")]


def repo(i, stars, created, lic=0, size=1000, name=None):
    key, spdx = LICS[lic]
    return {"full_name": name or f"o{i % 37}/r{i}", "stargazers_count": stars,
            "license": None if key is None else {"key": key, "spdx_id": spdx},
            "created_at": created, "pushed_at": "2026-11-01T00:00:00Z", "size": size,
            "default_branch": "main", "language": "C", "html_url": "https://github.com/x",
            "fork": False, "archived": False, "is_template": False}


def universe():
    """1,300 repositories at exactly 50 stars (more than one search window: the date split), a
    spread up to 90,000 stars, and the rows each check must refuse."""
    day0 = datetime.date(2010, 1, 1)
    rs = []
    for i in range(1300):
        rs.append(repo(i, 50, (day0 + datetime.timedelta(days=i * 4)).isoformat() + "T00:00:00Z", lic=i % 5))
    for i in range(1300, 2600):
        stars = int(51 * 1.0068 ** (i - 1300))  # 51 .. about 340,000, geometric
        rs.append(repo(i, min(stars, 90000), "2015-06-01T00:00:00Z", lic=i % 5))
    rs.append(repo(9001, 120, "2016-01-01T00:00:00Z", size=2097153, name="big/over-cap"))
    rs.append(repo(9002, 700, "2016-01-01T00:00:00Z", size=300000, name="big/over-200mb"))
    rs.append(repo(9003, 80, "2016-01-01T00:00:00Z", name="buserror/simavr"))  # M1
    rs.append(repo(9004, 90, "2016-01-01T00:00:00Z", name="someone/sqlite-port"))  # exclude.py
    return rs


class Search:
    """The search API over `repos`: the query's stars, created and size qualifiers, star order,
    100 per page, 10 pages. `ties` makes pages of a query with more than one page overlap, as an
    unstable order of equal stars does."""

    def __init__(self, repos, ties=False):
        self.repos, self.ties, self.queries = repos, ties, []

    def __call__(self, q, page):
        self.queries.append((q, page))
        assert "license:" not in q, q
        m = re.search(r"stars:(?:>=(\d+)|(\d+)\.\.(\d+))", q)
        lo = int(m.group(1) or m.group(2))
        hi = int(m.group(3)) if m.group(3) else None
        c = re.search(r"created:(\S+)\.\.(\S+)", q)
        size = int(re.search(r"size:<=(\d+)", q).group(1))
        got = [r for r in self.repos if r["stargazers_count"] >= lo
               and (hi is None or r["stargazers_count"] <= hi) and r["size"] <= size
               and (not c or c.group(1) <= r["created_at"][:10] <= c.group(2))]
        got.sort(key=lambda r: (-r["stargazers_count"], r["full_name"]))
        start = (page - 1) * 100
        if self.ties and page > 1 and len(got) > 100:
            start -= 7  # the next page repeats seven results and so misses seven
        return {"total_count": len(got), "items": got[start:start + 100] if page <= 10 else [],
                "incomplete_results": False}


def lookup(names):
    return {n: (None if n.startswith("o3/") else {"nameWithOwner": n, "defaultBranchRef": {
        "name": "main", "target": {"oid": "1" * 40, "committedDate": "2026-12-01T00:00:00Z"}}}) for n in names}


class OpenEnumerationTest(unittest.TestCase):
    def setUp(self):
        self.repos = universe()

    def run_build(self, rule=RULE, ties=False):
        s = Search(self.repos, ties)
        out = en.build_open(json.loads(json.dumps(rule)), s, lookup, M1, "2026-12-21T00:00:00Z")
        return s, out

    def test_every_result_is_found_past_the_search_window(self):
        s, (final, excluded, log, counts, bands) = self.run_build()
        self.assertEqual(counts["search_unique"], len(self.repos) - 1)  # all but the one over the size cap
        self.assertEqual(counts["search_shortfall"], 0)
        # the 1,300 at 50 stars needed a creation-date split, and no query names a licence
        self.assertTrue(any("created:" in q and "stars:50..50" in q for q, _ in s.queries))
        self.assertTrue(all(e["total_count"] <= 1000 for e in log if e.get("leaf")))

    def test_ties_across_pages_are_split_until_complete(self):
        s, (final, excluded, log, counts, bands) = self.run_build(ties=True)
        self.assertEqual(counts["search_unique"], len(self.repos) - 1)
        self.assertEqual(counts["search_shortfall"], 0)

    def test_licences_bands_order_and_pin_prefix(self):
        _, (final, excluded, log, counts, bands) = self.run_build()
        why = {e["full_name"]: (e["stage"], e["reason"]) for e in excluded}
        self.assertEqual(why["buserror/simavr"], ("m1", "m1"))
        self.assertEqual(why["someone/sqlite-port"], ("exclude.py", "name:sqlite"))
        self.assertEqual({r for s, r in why.values() if s == "rule"}, {"license:None", "license:CC0-1.0"})
        self.assertEqual([r["full_name"] for r in final],
                         sorted((r["full_name"] for r in final), key=en.selection_hash))
        self.assertEqual([r["index"] for r in final], list(range(len(final))))
        self.assertEqual({r["license"] for r in final}, {"MIT", "GPL-3.0", "NOASSERTION"})
        for name, b in bands.items():
            mine = [r for r in final if r["band"] == name]
            self.assertEqual([r["band_index"] for r in mine], list(range(len(mine))))
            self.assertEqual(b["candidates"], len(mine))
            head = [r for r in mine if "commit" in r]
            self.assertEqual(head, mine[:5])  # exactly the prefix, in hash order within the band
            self.assertEqual(b["pinned"] + b["no_default_branch"], 5)
            self.assertEqual(b["no_default_branch"], sum(1 for r in head if r["commit"] is None))
            self.assertGreater(b["any_licence"], b["after_rule"])  # no licence and CC0 are counted, not kept
        self.assertEqual(bands["500-4999"]["over_200mb"], 1)
        self.assertEqual(sum(b["candidates"] for b in bands.values()), counts["after_m1"])
        for r in final:
            lo, hi = next(b["stars"] for b in RULE["popularity_strata"]["bands"] if b["name"] == r["band"])
            self.assertTrue(r["stars"] >= lo and (hi is None or r["stars"] <= hi))

    def test_files_are_reproducible_and_checked(self):
        _, (final, excluded, log, counts, bands) = self.run_build()
        with tempfile.TemporaryDirectory() as d:
            a, b = os.path.join(d, "a"), os.path.join(d, "b")
            for out in (a, b):
                en.write_open(out, {"counts": counts, "bands": bands}, final, excluded, log)
            for name in en.OPEN_FILES:
                self.assertEqual(Path(a, name).read_bytes(), Path(b, name).read_bytes())
            head, rows = en.load_open(a)
            self.assertEqual(rows["candidates.jsonl.gz"], json.loads(json.dumps(final)))
            # a changed row is refused
            p = Path(a, "candidates.jsonl.gz")
            lines = gzip.decompress(p.read_bytes()).decode().splitlines()
            lines[0] = lines[0].replace('"stars":', '"stars":1')
            p.write_bytes(gzip.compress(("\n".join(lines) + "\n").encode(), mtime=0))
            with self.assertRaises(SystemExit):
                en.load_open(a)

    def test_extend_pins_the_next_candidates_and_records_it(self):
        _, (final, excluded, log, counts, bands) = self.run_build()
        with tempfile.TemporaryDirectory() as d:
            en.write_open(d, {"counts": counts, "bands": bands}, final, excluded, log)
            head = en.extend(d, "50-499", 8, lookup, "2027-01-01T00:00:00Z")
            self.assertEqual(head["extensions"], [{"at": "2027-01-01T00:00:00Z", "band": "50-499", "from": 5,
                                                   "to": 8, "pinned": 3}])
            head, rows = en.load_open(d)
            mine = [r for r in rows["candidates.jsonl.gz"] if r["band"] == "50-499"]
            self.assertEqual([("commit" in r) for r in mine[:9]], [True] * 8 + [False])
            self.assertEqual(head["bands"]["50-499"]["pin_prefix"], 8)
            with self.assertRaises(SystemExit):
                en.extend(d, "50-499", 8, lookup, "2027-01-02T00:00:00Z")

    def test_audit_finds_every_departure_from_the_rule(self):
        _, (final, excluded, log, counts, bands) = self.run_build()
        head = {"corpus": RULE["corpus"], "window": RULE["candidates"], "popularity_strata": RULE["popularity_strata"],
                "counts": counts, "bands": bands}
        with tempfile.TemporaryDirectory() as d:
            en.write_open(d, head, final, excluded, log)
            self.assertEqual(en.audit_open(RULE, d, M1), [])
            en.extend(d, ">=5000", 9, lookup, "2027-01-01T00:00:00Z")
            self.assertEqual(en.audit_open(RULE, d, M1), [])  # an extension is part of the snapshot
            # rows rewritten with a consistent header are still checked against the rule
            rows = json.loads(json.dumps(final))
            rows[0]["band_index"] += 1
            rows[1]["stars"] = 10
            rows[2].pop("commit", None) if rows[2]["band_index"] < 5 else rows[2].update(commit="1" * 40)
            en.write_open(d, head, rows, excluded, log)
            bad = en.audit_open(RULE, d, M1)
            self.assertTrue(any(rows[0]["full_name"] in b and "band" in b for b in bad), bad)
            self.assertTrue(any(rows[1]["full_name"] in b and "stars:10" in b for b in bad), bad)
            self.assertTrue(any(rows[2]["full_name"] in b and "pinned" in b for b in bad), bad)
            other = json.loads(json.dumps(RULE))
            other["candidates"]["max_size_kb"] = 204800
            self.assertIn("the header's window is not the rule's candidates", en.audit_open(other, d, M1))

    def snapshot(self, d, final=None, excluded=None, log=None, counts=None, bands=None, **head):
        """Write an open snapshot of the stub build (or of the given parts) to `d` with a full header."""
        if final is None:
            _, (final, excluded, log, counts, bands) = self.run_build()
        h = {"corpus": RULE["corpus"], "snapshot": "2026-12-21T00:00:00Z", "window": RULE["candidates"],
             "popularity_strata": RULE["popularity_strata"], "counts": counts, "bands": bands, **head}
        en.write_open(d, json.loads(json.dumps(h)), final, excluded, log)
        return final, excluded, log, counts, bands

    def test_audit_reapplies_the_name_and_owner_exclusions(self):
        # Greptile on #285: a snapshot holding a name exclude.py drops still passed verify
        real = en.run_exclude
        try:
            en.run_exclude = lambda rows, snapshot: (rows, [])  # a snapshot made without exclude.py
            _, (final, excluded, log, counts, bands) = self.run_build()
        finally:
            en.run_exclude = real
        self.assertIn("someone/sqlite-port", [r["full_name"] for r in final])
        with tempfile.TemporaryDirectory() as d:
            self.snapshot(d, final, excluded, log, counts, bands)
            bad = en.audit_open(RULE, d, M1)
            self.assertTrue(any("someone/sqlite-port" in b and "exclude.py" in b for b in bad), bad)

    def test_audit_recomputes_every_published_count(self):
        # Greptile on #285: counts.pinned or a band's over_200mb could be changed and still pass
        def tampered(change):
            with tempfile.TemporaryDirectory() as d:
                final, excluded, log, counts, bands = self.snapshot(d)
                self.assertEqual(en.audit_open(RULE, d, M1), [])
                counts, bands = json.loads(json.dumps(counts)), json.loads(json.dumps(bands))
                change(counts, bands)
                self.snapshot(d, final, excluded, log, counts, bands)
                return en.audit_open(RULE, d, M1)
        for key in ("search_unique", "after_rule", "after_exclude_py", "after_m1", "pinned",
                    "no_default_branch", "search_shortfall", "incomplete_results"):
            bad = tampered(lambda c, b: c.__setitem__(key, c[key] + 1))
            self.assertTrue(any(f"counts.{key}" in x for x in bad), (key, bad))
        for key in ("search_unique", "any_licence", "after_rule", "after_exclude_py", "candidates",
                    "over_200mb", "license_other", "share", "pinned", "no_default_branch"):
            bad = tampered(lambda c, b: b["500-4999"].__setitem__(key, b["500-4999"][key] + 1))
            self.assertTrue(any(f"band 500-4999: {key}" in x for x in bad), (key, bad))
        # an excluded row whose recorded reason is not the rule's
        with tempfile.TemporaryDirectory() as d:
            final, excluded, log, counts, bands = self.snapshot(d)
            excluded = json.loads(json.dumps(excluded))
            e = next(x for x in excluded if x["stage"] == "rule")
            e["reason"] = "stars:1"
            self.snapshot(d, final, excluded, log, counts, bands)
            self.assertTrue(any(e["full_name"] in x for x in en.audit_open(RULE, d, M1)))

    def test_a_pin_prefix_needs_a_checked_extension_record(self):
        # Greptile on #285: any larger pin_prefix was accepted without looking at `extensions`
        with tempfile.TemporaryDirectory() as d:
            final, excluded, log, counts, bands = self.snapshot(d)
            final, bands = json.loads(json.dumps(final)), json.loads(json.dumps(bands))
            band = ">=5000"
            for r in final:  # pin 5..8 of the band, header consistent, but no extension recorded
                if r["band"] == band and 5 <= r["band_index"] < 9:
                    r.update(commit="2" * 40, commit_date="2026-12-01T00:00:00Z", pinned_branch="main",
                             graphql_name=r["full_name"])
                    bands[band]["pinned"] += 1
            bands[band]["pin_prefix"] = 9
            counts = {**counts, "pinned": sum(b["pinned"] for b in bands.values())}
            self.snapshot(d, final, excluded, log, counts, bands)
            bad = en.audit_open(RULE, d, M1)
            self.assertTrue(any(f"band {band}: pin_prefix 9" in b for b in bad), bad)
            ext = {"at": "2027-01-01T00:00:00Z", "band": band, "from": 5, "to": 9, "pinned": 4}
            self.snapshot(d, final, excluded, log, counts, bands, extensions=[ext])
            self.assertEqual(en.audit_open(RULE, d, M1), [])
            for forged in ({**ext, "from": 4}, {**ext, "pinned": 3}, {**ext, "band": "nope"},
                           {**ext, "to": 5}, {**ext, "at": "2026-12-20T00:00:00Z"}):
                self.snapshot(d, final, excluded, log, counts, bands, extensions=[forged])
                self.assertTrue(any("extension" in b for b in en.audit_open(RULE, d, M1)), forged)

    def test_an_interrupted_extend_leaves_a_consistent_snapshot(self):
        # Greptile on #285: extend rewrote the files before their header, so an interruption left new
        # bytes under old checksums
        def interrupt(target, after):
            real, calls = getattr(en, target), []

            def fail(*a, **k):
                calls.append(a)
                if len(calls) > after:
                    raise KeyboardInterrupt
                return real(*a, **k)
            return real, fail

        for target, after in (("_gz_jsonl", 1), ("_gz_jsonl", 2), ("_replace", 1), ("_replace", 3)):
            with tempfile.TemporaryDirectory() as d:
                self.snapshot(d)
                before = {n: Path(d, n).read_bytes() for n in os.listdir(d)}
                real, fail = interrupt(target, after) if hasattr(en, target) else (None, None)
                self.assertIsNotNone(real, f"no {target} to interrupt")
                setattr(en, target, fail)
                try:
                    with self.assertRaises(KeyboardInterrupt):
                        en.extend(d, "50-499", 8, lookup, "2027-01-01T00:00:00Z")
                finally:
                    setattr(en, target, real)
                if target == "_gz_jsonl":  # interrupted while staging: the committed files are untouched
                    en.load_open(d)
                    self.assertEqual({n: Path(d, n).read_bytes() for n in en.OPEN_FILES + ("candidates.json",)},
                                     {n: before[n] for n in en.OPEN_FILES + ("candidates.json",)})
                en.recover_open(d)  # what extend and the CLI do first
                head, rows = en.load_open(d)
                self.assertEqual(en.audit_open(RULE, d, M1), [], (target, after))
                done = head.get("extensions", [])
                if not done:  # not committed: the previous version, byte for byte, and nothing else
                    self.assertEqual({n: Path(d, n).read_bytes() for n in os.listdir(d)}, before, (target, after))
                else:
                    self.assertEqual(head["bands"]["50-499"]["pin_prefix"], 8)
                    self.assertEqual(sorted(os.listdir(d)), sorted(before))
                en.extend(d, "50-499", 9, lookup, "2027-01-02T00:00:00Z")  # and it extends again
                self.assertEqual(en.audit_open(RULE, d, M1), [])

    def test_exclude_py_runs_with_a_fixed_hash_seed(self):
        # exclude.py walks a set of names, and `git` and `git-lfs` both match `git-lfs-*`: under a
        # random hash seed the reason, and for the owner `git-lfs` the verdict, changed between runs
        rows = [{"full_name": n, "stars": 60} for n in
                ("git-lfs/lfs-test-server", "someone/git-lfs-ipfs", "lua/x", "a/zlib-ng", "a/b")]
        seen = set()
        saved = os.environ.get("PYTHONHASHSEED")
        try:
            for seed in ("1", "2", "3", "4", "5", "6", "7", "8"):
                os.environ["PYTHONHASHSEED"] = seed
                keep, drop = en.run_exclude(json.loads(json.dumps(rows)), "2026-12-21")
                seen.add(json.dumps([[r["full_name"] for r in keep], drop], sort_keys=True))
        finally:
            os.environ.pop("PYTHONHASHSEED", None) if saved is None else os.environ.__setitem__("PYTHONHASHSEED", saved)
        self.assertEqual(len(seen), 1, seen)

    def test_the_strata_are_checked_fail_closed(self):
        def bad(change):
            r = json.loads(json.dumps(RULE))
            change(r)
            with self.assertRaises(SystemExit):
                en.check_strata(r)
        bad(lambda r: r["popularity_strata"]["bands"][1]["stars"].__setitem__(0, 501))  # a gap
        bad(lambda r: r["popularity_strata"]["bands"][2]["stars"].__setitem__(1, 100000))  # a cap the window lacks
        bad(lambda r: r["popularity_strata"]["share"]["per_band"].pop(">=5000"))
        bad(lambda r: r.__setitem__("projects", 7))  # shares do not add up
        bad(lambda r: r["candidates"].__setitem__("created_on_or_after", "2026-01-01T00:00:00Z"))
        self.assertEqual(en.band_of(en.check_strata(RULE), 5000), ">=5000")
        self.assertEqual(en.band_of(en.check_strata(RULE), 49), None)

    def test_the_cutoff_rule_check_is_unchanged(self):
        cpp = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())
        it = repo(1, 100, "2025-12-31T23:59:59Z")
        self.assertEqual(en.rule_reason(cpp, it), "created:2025-12-31T23:59:59Z")
        self.assertEqual(en.rule_reason(cpp, {**it, "stargazers_count": 3001, "created_at": "2026-02-01T00:00:00Z"}),
                         "stars:3001")
        self.assertIsNone(en.rule_reason(RULE, {**it, "stargazers_count": 300000}))


if __name__ == "__main__":
    unittest.main()
