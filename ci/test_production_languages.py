import tempfile
import unittest
from pathlib import Path
import json

from ci import corpora, production_languages as p


class LanguageInventory(unittest.TestCase):
    def test_current_pins_are_checked_without_promotion(self):
        registry = json.loads((corpora.ROOT / "ci/tools.json").read_text())
        result = p.inventory(corpora.CORPORA, registry)
        self.assertFalse(result["publishable"])
        for lang in ("cpp", "go", "rust"):
            row = result["languages"][lang]
            pilot = row["raw_pilot"]
            self.assertEqual(len(pilot["probe_paths"]), 3)
            self.assertFalse(pilot["probe_verified"])
            # Raw data alone can never establish production qualification.
            self.assertNotEqual(row["status"], "qualified")

    def test_probe_rejects_wrong_revision_before_network(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "assets"
            with self.assertRaisesRegex(ValueError, "reviewed pilot"):
                p.inventory(corpora.CORPORA, {}, out, "0"*40,
                            "sjkim1127/freshbench-v2", 10**9)
            self.assertFalse(out.exists())

    def test_missing_debug_peer_rejected(self):
        _, entries = p.pilot_entries(corpora.CORPORA / "pilot-cpp")
        paths = p.probe_paths(entries)
        entries.pop(next(x for x in paths if x.startswith("binaries/")))
        with self.assertRaisesRegex(ValueError, "debug peer"):
            p.probe_paths(entries)
