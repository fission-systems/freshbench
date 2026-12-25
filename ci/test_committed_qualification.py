"""The certificates committed with a corpus and the registry agree: a pinned
certificate is the file's bytes, and a tool takes part in the corpus's language
exactly when its certificate meets the threshold. Version staleness is not
checked here: that refuses a sweep, not a pin bump."""
import json
import unittest
from pathlib import Path

from ci import corpora, language_qualification as q

ROOT = Path(__file__).resolve().parent.parent


class CommittedQualificationTest(unittest.TestCase):
    def test_declarations_and_certificates_agree(self):
        registry = json.loads((ROOT / "ci" / "tools.json").read_text())
        rule = q.read_rule()
        pinned = set()
        for cid in corpora.available():
            corpus = corpora.load(cid, check_manifest=False)
            if corpus["language"] == "c":
                continue
            for tool, info in registry.items():
                declared = corpus["language"] in info.get("languages", ["c"])
                if cid not in info.get("qualification", {}):
                    self.assertFalse(declared, f"{tool} takes part in {cid} without a certificate")
                    continue
                doc = q.read_certificate(corpus, tool, info, corpora.CORPORA, rule)
                pinned.add(corpora.directory(cid) / "qualification" / f"{tool}.json")
                self.assertEqual(declared, doc["summary"]["verdict"] == "meets_threshold", f"{tool} on {cid}")
                if declared:
                    self.assertTrue(q.maintained(doc.get("maintenance"), info.get("repo")), tool)
        committed = set(corpora.CORPORA.glob("*/qualification/*.json"))
        self.assertEqual(committed, pinned, "a certificate no registry entry pins")
        self.assertTrue(pinned, "m2-go has certificates")


if __name__ == "__main__":
    unittest.main()
