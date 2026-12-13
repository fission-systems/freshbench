import unittest

from ci.research_coverage import coverage


def target(language="go", entry=1):
    return {"language": language, "binary_sha256": "a" * 64, "entry": entry,
            "die_offset": entry, "cu_offset": 0, "source_sha256": "b" * 64,
            "compiler_record_sha256": "c" * 64,
            "function_selector": "f" if language == "rust" else None}


def report(row):
    return {**row, "schema": "freshbench-multilang-research-v1", "ranked": False,
            "qualification": "local_unqualified", "data_flow": {"status": "measured"},
            "type_layout": {"status": "Unknown"},
            "semantic_equivalence": {"status": "not_applicable"}}


class ResearchCoverage(unittest.TestCase):
    def test_independent_population_missing_and_language_split(self):
        go, rust, cpp = target(), target("rust"), target("cpp")
        results = coverage([go, rust, cpp], [report(go)])["languages"]
        self.assertEqual(results["go"]["statuses"]["type_layout"], {"unknown": 1})
        self.assertEqual(results["rust"]["statuses"]["data_flow"], {"missing_report": 1})
        self.assertEqual(results["cpp"]["targets"], 1)

    def test_invalid_duplicate_foreign_stale_and_ranked(self):
        row = target()
        for rows, reports in [
            ([row, row], []),
            ([row, {**row, "source_sha256": "d" * 64}], []), ([row], [report(row), report(row)]),
            ([row], [report(target(entry=2))]),
            ([row], [{**report(row), "source_sha256": "d" * 64}]),
            ([row], [{**report(row), "ranked": True}]),
            ([row], [{**report(row), "semantic_equivalence": {"status": "measured"}}]),
        ]:
            with self.subTest(rows=rows, reports=reports), self.assertRaises(ValueError):
                coverage(rows, reports)

    def test_a_refused_target_is_counted_not_fatal(self):
        # the tool found no unique concrete DIE, so it cannot name one
        go, other = target(), target(entry=2)
        refused = {**report(go), "die_offset": None, "cu_offset": None,
                   **{m: {"status": "not_applicable"} for m in ("data_flow", "type_layout")}}
        got = coverage([go, other], [refused])["languages"]["go"]
        self.assertEqual(got["targets"], 2)
        self.assertEqual(got["statuses"]["data_flow"], {"missing_report": 1, "not_applicable": 1})
        for rows, reports in [
            ([go], [refused, refused]),
            ([go], [report(go), refused]),
            ([go], [{**refused, "data_flow": {"status": "measured"}}]),
            ([go], [{**refused, "cu_offset": 0}]),
            ([go], [{**refused, "entry": 3}]),
            ([{**go, "die_offset": None, "cu_offset": None}], []),
        ]:
            with self.subTest(rows=rows, reports=reports), self.assertRaises(ValueError):
                coverage(rows, reports)

    def test_no_reports_is_not_perfect(self):
        result = coverage([target()], [])
        self.assertFalse(result["ranked"])
        self.assertEqual(result["languages"]["go"]["statuses"]["data_flow"],
                         {"missing_report": 1})


if __name__ == "__main__":
    unittest.main()
