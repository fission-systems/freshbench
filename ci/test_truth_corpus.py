import tempfile
import unittest
from unittest.mock import Mock

from ci import corpora, truth_corpus
from ci.test_corpora import Corpus


class TruthCorpusTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.cpp = Corpus(self.temp.name, "m2-cpp", language="cpp", recompile=False)
        self.cpp.write_meta(revision="a" * 40)
        self.meta = truth_corpus.metadata("m2-cpp", pins=self.cpp.pins)

    def test_download_uses_only_committed_corpus(self):
        download = Mock()
        truth_corpus.fetch(self.meta, "data", download)
        download.assert_called_once_with(
            repo_id=self.meta["dataset"], repo_type="dataset", revision="a"*40,
            local_dir="data", allow_patterns=["m2-cpp/truth/**", "m2-cpp/sources/**",
                                               "m2-cpp/binaries/**"])

    def test_wrong_revision_and_uncommitted_corpus_refused(self):
        with self.assertRaises(ValueError):
            truth_corpus.metadata("m2-cpp", "b"*40, self.cpp.pins)
        with self.assertRaises(ValueError):
            truth_corpus.metadata("pilot-cpp", pins=self.cpp.pins)
        self.cpp.write_meta(subtree="../m1")
        with self.assertRaises(ValueError):
            truth_corpus.metadata("m2-cpp", pins=self.cpp.pins)

    def test_header_must_match_full_population(self):
        h = dict(language="cpp", manifest_sha256=self.meta["manifest_sha256"],
                 complete=True, targets=self.meta["targets"], packs=[{}]*self.meta["truth_files"])
        truth_corpus.check_header(self.meta, h)
        for change in (dict(language="c"), dict(complete=False), dict(targets=0),
                       dict(packs=[]), dict(manifest_sha256="a"*64)):
            with self.subTest(change=change), self.assertRaises(ValueError):
                truth_corpus.check_header(self.meta, h | change)

    def test_m1_default_language_unchanged(self):
        meta = truth_corpus.metadata("m1")
        truth_corpus.check_header(meta, dict(manifest_sha256=meta["manifest_sha256"],
             complete=True, targets=meta["targets"], packs=[{}]*meta["truth_files"]))


if __name__ == "__main__":
    unittest.main()
