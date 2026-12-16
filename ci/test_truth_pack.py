import json
import tempfile
import unittest
from pathlib import Path

from ci.truth_pack import pin_of, wanted_packs

CORPUS = {"manifest_sha256": "a" * 64, "language": "c", "arches": ["x86_64", "armv7"],
          "compilers": ["gcc"], "configs": ["O0", "O2"]}
PIN = {"revision": "b" * 40, "digest": "c" * 64, "subtree": "m1-truth",
       "manifest_sha256": CORPUS["manifest_sha256"]}


class TruthPackTest(unittest.TestCase):
    def test_absent_pin_is_legacy_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertIsNone(pin_of(Path(tmp) / "pin", CORPUS))

    def test_full_immutable_pin(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "pin"
            path.write_text(json.dumps(PIN))
            self.assertEqual(pin_of(path, CORPUS), PIN)
            for update in ({"revision": "main"}, {"subtree": "../x"},
                           {"digest": "bad"}, {"manifest_sha256": "d" * 64}):
                path.write_text(json.dumps({**PIN, **update}))
                with self.assertRaises(ValueError):
                    pin_of(path, CORPUS)

    def header(self):
        packs = [{"build": b, "project": p, "path": f"packs/{b}/{p}.jsonl.gz"}
                 for b in ("gcc-O0", "gcc-O2", "armv7-gcc-O0") for p in ("p", "q")]
        return {"digest": PIN["digest"], "manifest_sha256": PIN["manifest_sha256"],
                "complete": True, "packs": packs}

    def test_scope_project_arch_and_build(self):
        h = self.header()
        self.assertEqual(wanted_packs(h, PIN, CORPUS, "p", "x86_64", ""),
                         ["packs/gcc-O0/p.jsonl.gz", "packs/gcc-O2/p.jsonl.gz"])
        self.assertEqual(wanted_packs(h, PIN, CORPUS, "q", "armv7", "armv7-gcc-O0"),
                         ["packs/armv7-gcc-O0/q.jsonl.gz"])

    def test_stale_partial_and_untrusted_pack_refused(self):
        for update in ({"digest": "wrong"}, {"complete": False}, {"language": "go"},
                       {"manifest_sha256": "wrong"}):
            with self.assertRaises(ValueError):
                wanted_packs({**self.header(), **update}, PIN, CORPUS, "p", "x86_64", "")
        h = self.header()
        h["packs"][0]["path"] = "../bad"
        with self.assertRaises(ValueError):
            wanted_packs(h, PIN, CORPUS, "p", "x86_64", "")
        with self.assertRaises(ValueError):
            wanted_packs(self.header(), PIN, CORPUS, "unknown", "x86_64", "")
