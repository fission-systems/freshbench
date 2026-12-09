"""The proposed selection rule is fixed before qualification; never skip a candidate."""
import importlib.util
import hashlib
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("decide", ROOT / "selection/m3-rust/decide.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


class RustMilestone(unittest.TestCase):
    def setUp(self):
        self.rule = json.loads((ROOT / "selection/m3-rust/rule.json").read_text())
        names = sorted(["one/a", "two/b"], key=lambda n: hashlib.sha256(("freshbench-v1/"+n).encode()).hexdigest())
        self.candidates = {"repos": [dict(index=i, full_name=n, hash=hashlib.sha256(("freshbench-v1/"+n).encode()).hexdigest(), commit="1"*40) for i,n in enumerate(names)]}

    def verdict(self, i):
        row = self.candidates["repos"][i]
        return dict(index=i, repo=row["full_name"], commit=row["commit"], result="qualifies",
                    offline=True, reproducible=True, dependency_licenses_ok=True,
                    build_image_digest=self.rule["build_image_digest"],
                    builds={f"{a}/rustc-{c}": dict(eligible_source_functions=40, rows=40,
                        raw_manifest_sha256="2"*64, prepared_manifest_sha256="3"*64,
                        truth_digest="4"*64, diagnostic_linker=False)
                            for a in self.rule["arches"] for c in self.rule["configs"]})

    def test_no_image_no_qualification(self):
        with self.assertRaisesRegex(ValueError, "pinned Rust"):
            mod.decide(self.rule, self.candidates, [])

    def test_pending_never_skipped(self):
        self.rule["build_image_digest"] = "sha256:" + "5"*64
        self.rule["projects"] = 1
        self.assertEqual(mod.decide(self.rule, self.candidates, [self.verdict(1)])["next_start"], 0)
        self.assertEqual(mod.decide(self.rule, self.candidates, [self.verdict(0)])["state"], "complete")

    def test_architecture_and_diagnostic_gates(self):
        self.rule["build_image_digest"] = "sha256:" + "5"*64
        v = self.verdict(0)
        v["builds"].pop("aarch64/rustc-O0")
        with self.assertRaisesRegex(ValueError, "architecture"):
            mod.decide(self.rule, self.candidates, [v])
        v = self.verdict(0)
        v["builds"]["x86_64/rustc-O0"]["diagnostic_linker"] = True
        with self.assertRaisesRegex(ValueError, "diagnostic"):
            mod.decide(self.rule, self.candidates, [v])

    def test_capped_rows_and_identity(self):
        self.rule["build_image_digest"] = "sha256:" + "5"*64
        v = self.verdict(0)
        v["builds"]["x86_64/rustc-O0"]["rows"] = 1
        with self.assertRaisesRegex(ValueError, "row count"):
            mod.decide(self.rule, self.candidates, [v])
        v = self.verdict(0)
        v["commit"] = "2"*40
        with self.assertRaisesRegex(ValueError, "identity"):
            mod.decide(self.rule, self.candidates, [v])


if __name__ == "__main__":
    unittest.main()
