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

    def test_a_c_corpus_splits_by_build_only_when_its_inputs_are_the_datasets(self):
        from unittest.mock import patch
        from ci import production_qualify as pq
        pq.stage(self.args)
        root = self.args.out / "data"
        meta, entries, units = pq.load_parent(self.c.id, self.c.pins)
        with patch.object(st.pq, "load_parent", return_value=(meta, entries, units)):
            with self.assertRaisesRegex(ValueError, "unregistered dataset build"):
                st.verify_project(root, self.c.id, "p", "x86_64", self.c.pins, build="gcc-O0")
        with patch.object(st.pq, "load_parent", return_value=({**meta, "inputs": "dataset"}, entries, units)):
            _, full = st.verify_project(root, self.c.id, "p", "x86_64", self.c.pins, build="gcc-O0")
            self.assertEqual(full, ["gcc-O0/p"])

    def test_non_c_split_checks_subset_and_full_pack_scope(self):
        import json
        from unittest.mock import patch
        from ci import production_qualify as pq, performance_qualify as q
        pq.stage(self.args)
        root = self.args.out / "data"
        meta, entries, units = pq.load_parent(self.c.id, self.c.pins)
        meta = {**meta, "language": "cpp", "configs": ["O0", "O2"]}
        rel = units["gcc-O0/p"]
        path = root / rel
        doc = json.loads(path.read_text())
        doc["language"] = "cpp"
        path.write_text(json.dumps(doc))
        entries[rel] = {**entries[rel], "size": path.stat().st_size, "sha256": q.sha(path)}
        units["gcc-O2/p"] = "truth/gcc-O2/p/targets.json"
        with patch.object(st.pq, "load_parent", return_value=(meta, entries, units)):
            got, full = st.verify_project(root, self.c.id, "p", "x86_64", self.c.pins, build="gcc-O0")
            self.assertEqual(full, ["gcc-O0/p", "gcc-O2/p"])
            header = dict(manifest_sha256=meta["manifest_sha256"], language="cpp",
                          digest="a"*64, complete=False, packs=[dict(build="gcc-O0", project="p")])
            with self.assertRaisesRegex(ValueError, "population"):
                st.check_pack(header, got, full)
            header["packs"].append(dict(build="gcc-O2", project="p"))
            self.assertEqual(st.check_pack(header, got, full), "a"*64)
            with self.assertRaisesRegex(ValueError, "unregistered"):
                st.verify_project(root, self.c.id, "p", "x86_64", self.c.pins, build="gcc-Os")
            with self.assertRaisesRegex(ValueError, "population"):
                st.verify_project(root, self.c.id, "p", "x86_64", self.c.pins)
