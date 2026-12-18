import copy
import json
import unittest

from ci import tool_catalog as tc


def entry(**kw):
    e = {"id": "x", "name": "X", "category": "a", "role": "r", "evidence": "candidate_url",
         "flags": [], "status": "planned_unmeasured"}
    e.update(kw)
    return e


def tiny(*entries):
    return {"schema": tc.SCHEMA, "tracks": [{"id": "t"}],
            "categories": [{"id": "a", "tracks": ["t"], "count": len(entries)}],
            "entries": list(entries)}


class CommittedCatalog(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.data = tc.load()

    def test_population_and_evidence_match_the_source(self):
        # 189 entries and 46/76/7/60 are the figures the source catalog states after its
        # same-day metadata supplement; a transcription slip changes at least one of them.
        evidence = tc.validate(self.data)
        self.assertEqual(len(self.data["entries"]), 189)
        self.assertEqual(dict(evidence), {"github_metadata": 46, "github_discovery": 76,
                                          "official_docs": 7, "candidate_url": 60})
        self.assertEqual([c["count"] for c in self.data["categories"]],
                         [18, 17, 19, 16, 24, 11, 28, 14, 17, 15, 10])

    def test_markdown_is_the_rendering_of_the_json(self):
        self.assertEqual(tc.MD_PATH.read_text(encoding="utf-8"), tc.render(self.data))

    def test_everything_is_unmeasured_and_nothing_is_registered(self):
        registry = json.loads((tc.ROOT / "ci" / "tools.json").read_text(encoding="utf-8"))
        ids = {e["id"] for e in self.data["entries"]}
        self.assertEqual(ids & set(registry), set())
        self.assertEqual({e["status"] for e in self.data["entries"]}, {"planned_unmeasured"})

    def test_supplement_rows_carry_their_repository(self):
        by = {e["name"]: e for e in self.data["entries"]}
        self.assertEqual(by["gem5"]["repo"], "gem5/gem5")
        self.assertEqual(by["Ghidriff"]["repo"], "clearbluejar/ghidriff")
        self.assertEqual(by["Z3"]["license"], {"state": "noassertion", "spdx": None})
        self.assertEqual(by["Kaitai Struct"]["license"], {"state": "unknown", "spdx": None})
        self.assertEqual(sum(1 for e in self.data["entries"] if e.get("repo")), 24)
        self.assertIn("ida-pro-mcp", by["Ghidra MCP / IDA MCP"]["note"])

    def test_static_only_policy_is_stated(self):
        self.assertTrue(any("static-only" in p and "no corpus binary is executed" in p
                            for p in self.data["policy"]))


class Rejections(unittest.TestCase):
    def rejects(self, data, text):
        with self.assertRaisesRegex(ValueError, text):
            tc.validate(data)

    def test_baseline_is_valid(self):
        tc.validate(tiny(entry()))

    def test_duplicate_id(self):
        self.rejects(tiny(entry(), entry(name="Y")), "duplicate id")

    def test_status_must_be_an_allowed_one(self):
        self.rejects(tiny(entry(status="measured")), "not an allowed status")

    def test_a_rank_or_registration_field_is_refused(self):
        for key in ("ranked", "score", "registered", "adapter"):
            with self.subTest(key=key):
                self.rejects(tiny(entry(**{key: True})), "unknown field")

    def test_unread_metadata_cannot_carry_facts(self):
        self.rejects(tiny(entry(license={"state": "spdx", "spdx": "MIT"})), "without metadata evidence")
        self.rejects(tiny(entry(pushed="2026-12-16")), "without metadata evidence")

    def test_metadata_entry_needs_its_fields_and_a_coherent_license(self):
        base = dict(evidence="github_metadata", language="C", pushed="2026-12-16", archived=False)
        self.rejects(tiny(entry(**base)), "without license")
        self.rejects(tiny(entry(**base, license={"state": "spdx", "spdx": None})), "invalid license")
        self.rejects(tiny(entry(**base, license={"state": "unverified", "spdx": "MIT"})),
                     "invalid license")
        self.rejects(tiny(entry(**{**base, "pushed": "yesterday"},
                               license={"state": "unverified", "spdx": None})), "pushed date")
        self.rejects(tiny(entry(**{**base, "archived": True},
                               license={"state": "unverified", "spdx": None})), "archived")
        tc.validate(tiny(entry(**base, license={"state": "unverified", "spdx": None})))

    def test_unknown_category_flag_and_evidence(self):
        self.rejects(tiny(entry(category="zz")), "unknown category")
        self.rejects(tiny(entry(flags=["ranked"])), "invalid flags")
        self.rejects(tiny(entry(flags=["legacy", "legacy"])), "invalid flags")
        self.rejects(tiny(entry(evidence="measured")), "unknown evidence")

    def test_category_count_must_match(self):
        data = tiny(entry())
        data["categories"][0]["count"] = 2
        self.rejects(data, "declares 2")

    def test_render_refuses_an_invalid_catalog(self):
        data = copy.deepcopy(tc.load())
        data["entries"][1]["id"] = data["entries"][0]["id"]
        with self.assertRaises(ValueError):
            tc.render(data)


if __name__ == "__main__":
    unittest.main()
