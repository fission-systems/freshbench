import re
import unittest
from collections import Counter

from ci import site_i18n as i18n

TABLE = i18n.load()


def placeholders(s):
    return sorted(set(re.findall(r"\{(\d+)\}", s)))


def tags(s):
    return Counter(re.findall(r"<[^>]+>", s))


class StringTable(unittest.TestCase):
    def test_every_language_has_every_key_and_no_empty_string(self):
        keys = set(TABLE["en"])
        for lang in i18n.CODES:
            self.assertEqual(set(TABLE[lang]), keys, lang)
            for k, v in TABLE[lang].items():
                self.assertTrue(v.strip(), f"{lang}.{k} is empty")

    def test_placeholders_and_markup_are_the_same_in_every_language(self):
        for k, en in TABLE["en"].items():
            for lang in ("ko", "zh"):
                self.assertEqual(placeholders(TABLE[lang][k]), placeholders(en), f"{lang}.{k}")
                self.assertEqual(tags(TABLE[lang][k]), tags(en), f"{lang}.{k}")

    def test_a_missing_key_is_an_error_not_an_empty_string(self):
        with self.assertRaises(KeyError):
            i18n.t(TABLE, "ko", "no_such_key")
        with self.assertRaises(KeyError):
            i18n.t(TABLE, "fr", "title")

    def test_policy_words_keep_their_force(self):
        self.assertIn("순위 아님", TABLE["ko"]["sample_link"])
        self.assertIn("不是排名", TABLE["zh"]["sample_link"])
        self.assertIn("공식 순위 없음", TABLE["ko"]["status_line"])
        self.assertIn("尚无官方排名", TABLE["zh"]["status_line"])

    def test_every_template_key_is_in_the_table_and_every_key_is_used(self):
        template = (i18n.ROOT / "site-bootstrap" / "index.template.html").read_text()
        used = set(re.findall(r"\{\{([a-z_]+)\}\}", template))
        nav_keys = {"sample_link", "tracks_link", "in_english", "population", "all_rows", "deduplicated", "speed",
                    "language", "corpus_switcher"}
        self.assertEqual(used | nav_keys, set(TABLE["en"]) - {"language"} | nav_keys)


class Links(unittest.TestCase):
    def test_the_mirror_scheme(self):
        self.assertEqual(i18n.href("en", "", "ko", "index.html"), "ko/index.html")
        self.assertEqual(i18n.href("ko", "", "en", "index.html"), "../index.html")
        self.assertEqual(i18n.href("zh", "dedup", "ko", "index.html"), "../../ko/dedup/index.html")
        self.assertEqual(i18n.shared("en", "dedup", "summary.json"), "summary.json")
        self.assertEqual(i18n.shared("ko", "dedup", "summary.json"), "../../dedup/summary.json")
        self.assertEqual(i18n.page_path("zh", "sample", "index.html"), "zh/sample/index.html")

    def test_the_switcher_matches_the_report_pages(self):
        # crates/freshbench/src/i18n.rs writes the same markup (its test pins these links)
        s = i18n.switcher(TABLE, "zh", "sample", "index.html")
        self.assertIn('<a href="../../sample/index.html" hreflang=en lang=en>English</a>', s)
        self.assertIn("hreflang=zh-Hans lang=zh-Hans aria-current=page>简体中文</a>", s)


if __name__ == "__main__":
    unittest.main()
