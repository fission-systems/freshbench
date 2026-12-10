"""Production sweep truth input and pack population gates."""

from ci import sweep_truth as st
from ci import test_production_qualify


class SweepTruth(test_production_qualify.ProductionScope):
    # Reuse the frozen two-project fixture; only one project's units belong to a job.
    def test_verified_project(self):
        scope = self.args.out
        from ci import production_qualify
        production_qualify.stage(self.args)
        meta, units = st.verify_project(scope / "data", self.c.id, "p", "x86_64", self.c.pins)
        self.assertEqual(units, ["gcc-O0/p"])
        pack = dict(manifest_sha256=meta["manifest_sha256"], digest="a" * 64,
                    complete=False, packs=[dict(build="gcc-O0", project="p")])
        self.assertEqual(st.check_pack(pack, meta, units), "a" * 64)
        with self.assertRaisesRegex(ValueError, "population"):
            st.check_pack({**pack, "packs": []}, meta, units)
        with self.assertRaisesRegex(ValueError, "duplicate"):
            st.check_pack({**pack, "packs": pack["packs"] * 2}, meta, units)
        with self.assertRaisesRegex(ValueError, "parent"):
            st.check_pack({**pack, "manifest_sha256": "bad"}, meta, units)
        with self.assertRaisesRegex(ValueError, "reviewed"):
            st.check_pack(pack, meta, units, {"digest": pack["digest"]})
        path = scope / "data/stripped/gcc-O0/p/bin"
        path.write_bytes(b"tampered")
        with self.assertRaisesRegex(ValueError, "hash/size"):
            st.verify_project(scope / "data", self.c.id, "p", "x86_64", self.c.pins)

    def test_extra_project_rejected(self):
        with self.assertRaisesRegex(ValueError, "population"):
            st.verify_project(self.c.data, self.c.id, "p", "x86_64", self.c.pins)
