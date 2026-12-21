"""The m2-cpp licence gate (build/m2_license.py; docs/rfc-m2-corpus.md, CPP-7), fail closed.

Licence texts are the fixtures of ci/fixtures/m2_licenses/ (each licence's canonical text as
projects ship it). Nothing here touches the network.
"""
import importlib.util
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIX = ROOT / "ci" / "fixtures" / "m2_licenses"
RULE = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())
TEN = set(RULE["candidates"]["licenses"].values())


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sys.path.insert(0, str(ROOT / "build"))
L = load(ROOT / "build" / "m2_license.py", "m2_license")
lp = load(ROOT / "build" / "lang_pilot.py", "lang_pilot")
TEXT = {p.stem: p.read_text() for p in FIX.glob("*.txt")}

GPL3 = ("                    GNU GENERAL PUBLIC LICENSE\n                       Version 3, 29 June 2007\n\n"
        " Copyright (C) 2007 Free Software Foundation, Inc. <https://fsf.org/>\n\n"
        "  The GNU General Public License is a free, copyleft license for\nsoftware and other kinds of works.\n")
GPL2 = ("                    GNU GENERAL PUBLIC LICENSE\n                       Version 2, June 1991\n\n"
        "  The licenses for most software are designed to take away your\nfreedom to share and change it.\n")
AGPL = ("                    GNU AFFERO GENERAL PUBLIC LICENSE\n                       Version 3, 19 November 2007\n\n"
        "  The GNU Affero General Public License is a free, copyleft license for\nsoftware\n")
LGPL = "                   GNU LESSER GENERAL PUBLIC LICENSE\n                       Version 2.1, February 1999\n"
MPL_NO_EXHIBIT = ("Mozilla Public License Version 2.0\n==================================\n\n1. Definitions\n"
                  "--------------\n\n1.1. \"Contributor\"\n    means each individual or legal entity that creates,\n")
CC0 = ("Creative Commons Legal Code\n\nCC0 1.0 Universal\n\n    CREATIVE COMMONS CORPORATION IS NOT A LAW FIRM AND "
       "DOES NOT PROVIDE\n    LEGAL SERVICES.\n\nStatement of Purpose\n\nThe laws of most jurisdictions throughout "
       "the world automatically confer\nexclusive Copyright and Related Rights\n")
BUSL = ("Business Source License 1.1\n\nParameters\n\nLicensor:             Example Inc.\n"
        "Licensed Work:        Example 1.0\nChange Date:          2030-01-01\n"
        "Change License:       Apache License, Version 2.0\n\n" + TEXT["Apache-2.0"])
COMMONS = ("\n\"Commons Clause\" License Condition v1.0\n\nThe Software is provided to you by the Licensor "
           "under the License, as defined below, subject to the following condition.\n")


def scan(files):
    with tempfile.TemporaryDirectory() as d:
        for rel, text in files.items():
            (Path(d) / rel).parent.mkdir(parents=True, exist_ok=True)
            (Path(d) / rel).write_text(text)
        return L.scan(d, sorted(files), TEN)


def named(text):
    return L.classify(text)[0]


class NamesTest(unittest.TestCase):
    def test_licence_file_names(self):
        for rel in ("LICENSE", "license", "LICENCE", "COPYING", "UNLICENSE", "NOTICE", "LICENSE.txt",
                    "License.md", "LICENSE.rst", "LICENSE-MIT", "LICENSE.APACHE", "COPYING.LIB",
                    "COPYING3", "COPYINGv2", "LICENSE_GPL.txt", "LICENSE_CC0", "LICENSE_1_0.txt",
                    "LICENSE.html", "COPYING.in", "COPYRIGHT", "COPYRIGHT.txt", "gpl-3.0.txt", "LGPL.txt",
                    "MPL-2.0.txt", "CC0", "a/b/LICENSE-MIT.txt", "LICENSES/MIT.txt", "x/licenses/Custom.txt",
                    "third_party/Licenses/Apache-2.0.txt", "LICENSE.json", "license/GNU-GPL-3.txt",
                    "licence/gnu_gpl.txt", "LEGAL", "LEGAL.txt", "EULA.txt", "docs/GPL.texi"):
            self.assertTrue(L.is_license_file(rel), rel)
        for rel in ("LicenseManager.cpp", "license.h", "LICENSE.cpp", "src/licenses.cc", "LicenseCheck",
                    "COPYINGHELPER", "Copyrights.txt", "README.md", "LICENSES/check.py", "notice_board.cpp",
                    "LICENSE.hpp", "licenses/view.ts", "mitigate.txt", "isc_parser.txt"):
            self.assertFalse(L.is_license_file(rel), rel)

    def test_source_files_and_images_named_like_licences_are_not_licence_files(self):
        # the m2-cpp audit (selection/m2-cpp/audit-2026-12-21.md): r1 scanned these as licence
        # texts and failed candidates on them (LLVM IR and Fortran tests, icons)
        for rel in ("llvm/test/Transforms/IROutliner/legal-debug.ll",
                    "llvm/test/Transforms/IROutliner/legal-indirect-calls.ll",
                    "flang/test/Semantics/OpenMP/copying.f90", "kernels/license.cu", "shaders/notice.glsl",
                    "icons/png/16x16/copyright.png", "icons/svg/copyright.svg", "LICENSES/logo.png"):
            self.assertFalse(L.is_license_file(rel), rel)
        # documents of any format stay licence files: an unreadable or unknown one still fails
        for rel in ("COPYING.LGPLv2.1", "LICENSE.json", "LICENSE.html", "LICENSE.rtf", "LICENSE.pdf",
                    "linux/LICENSES/preferred/LGPL-2.1", "license.xml"):
            self.assertTrue(L.is_license_file(rel), rel)

    def test_the_scan_rejects_everything_the_pilot_rejects(self):
        # the review's fixture: MIT at the root, copyleft and CC0 texts under names the first
        # name rule missed; whatever the pilot's scan rejects, this one rejects too
        files = {"LICENSE": TEXT["MIT"], "third_party/a/COPYING3": GPL3, "third_party/b/COPYINGv2": GPL2,
                 "third_party/c/LICENSE_GPL.txt": GPL3, "third_party/d/LICENSE_CC0": CC0,
                 "third_party/e/LICENSE_1_0.txt": AGPL, "third_party/f/licenses/terms.txt": AGPL,
                 "third_party/g/LICENSE.html": GPL2, "third_party/h/COPYING.in": LGPL,
                 "third_party/i/gpl-3.0.txt": GPL3, "third_party/j/LGPL.txt": LGPL,
                 "third_party/k/MPL-2.0.txt": MPL_NO_EXHIBIT, "third_party/l/COPYRIGHT": CC0}
        with tempfile.TemporaryDirectory() as d:
            for rel, text in files.items():
                (Path(d) / rel).parent.mkdir(parents=True, exist_ok=True)
                (Path(d) / rel).write_text(text)
            pilot = {b.rsplit(":", 1)[0] for b in lp.scan_license_files(d, True)}
            texts = sorted(r for r in files if L.is_license_file(r))
            ours = {b.rsplit(":", 1)[0] for b in L.scan(d, texts, TEN)}
        self.assertGreaterEqual(len(pilot), 6)
        self.assertLessEqual(pilot, ours)
        # a COPYRIGHT file holding the CC0 text is read as a licence text, and CC0 is not one of the ten
        self.assertEqual(ours, set(files) - {"LICENSE"})


class ClassifyTest(unittest.TestCase):
    def test_every_permitted_id_is_a_positive_full_text_match(self):
        self.assertEqual(set(TEXT), TEN)
        for spdx, text in TEXT.items():
            self.assertEqual(L.classify(text), (spdx, None), spdx)
            self.assertEqual(L.markers(text), [], spdx)

    def test_near_twins_are_told_apart(self):
        self.assertEqual((named(TEXT["MIT"]), named(TEXT["MIT-0"])), ("MIT", "MIT-0"))
        self.assertEqual((named(TEXT["ISC"]), named(TEXT["0BSD"])), ("ISC", "0BSD"))
        self.assertEqual((named(TEXT["BSD-2-Clause"]), named(TEXT["BSD-3-Clause"])), ("BSD-2-Clause", "BSD-3-Clause"))

    def test_only_formatting_and_the_copyright_line_may_vary(self):
        # curly quotes, dashes, case, wrapping and comment decoration are the same text
        mit = TEXT["MIT"].replace('"AS IS"', "“AS IS”").replace("(the \"Software\")", "(the “Software”)")
        self.assertEqual(named(mit), "MIT")
        self.assertEqual(named(" ".join(TEXT["MIT"].split()).lower()), "MIT")
        self.assertEqual(named("/*\n" + "".join(" * " + l + "\n" for l in TEXT["MIT"].splitlines()) + " */\n"), "MIT")
        self.assertEqual(named("# MIT License\n\nCopyright (c) 2025 A. Person <a@example.org>\n"
                               "Copyright (c) 2026 B. Person\n\n" + TEXT["MIT"].split("\n\n", 1)[1]), "MIT")
        # a missing final full stop
        self.assertEqual(named(TEXT["MIT"].rstrip().rstrip(".")), "MIT")

    def test_a_title_in_the_british_spelling_is_a_title(self):
        # the m2-cpp audit found "The MIT Licence." failing seven MIT texts in r1
        mit = TEXT["MIT"].split("\n\n", 1)[1]
        self.assertEqual(named("The MIT Licence.\n\n" + mit), "MIT")
        bsd = TEXT["BSD-3-Clause"].split("\n\n", 1)[1]
        self.assertEqual(named("BSD 3-Clause Licence\n\n" + bsd), "BSD-3-Clause")
        # a title still names only its own text
        self.assertIsNone(named("The MIT Licence.\n\n" + bsd))
        self.assertIsNone(named("The Licence.\n\n" + mit))

    def test_extra_operative_text_fails(self):
        cases = {
            "BUSL naming Apache-2.0 as its change licence": BUSL,
            "MIT, then a GPL subdirectory": TEXT["MIT"] + "\nFiles in src/codec/ are licensed under the GNU GPL version 3.\n",
            "MIT, then GPLv3 or later": TEXT["MIT"] + "\nThe optional plugin is GPLv3 or later.\n",
            "MIT, then the CC0 text": TEXT["MIT"] + "\n" + CC0,
            "MIT with the Commons Clause": TEXT["MIT"] + COMMONS,
            "MIT, then MPL-2.0 without Exhibit A": TEXT["MIT"] + "\n" + MPL_NO_EXHIBIT,
            "MIT, then unknown prose": TEXT["MIT"] + "\nThe logo may only be used with written permission.\n",
            "Apache-2.0 and MIT in one file": TEXT["Apache-2.0"] + "\n" + TEXT["MIT"],
        }
        for what, text in cases.items():
            with self.subTest(what):
                self.assertIsNone(named(text))
                self.assertTrue(scan({"LICENSE": text}), what)

    def test_a_restriction_inside_the_text_is_not_a_leftover(self):
        # the shape of MIT-0, BSD-2 and ISC with a restriction added is none of them
        nc = TEXT["MIT-0"].replace("to do so.", "to do so, for non-commercial purposes only.")
        self.assertIsNone(named(nc))
        bsd = TEXT["BSD-2-Clause"].replace("with or without\nmodification, are permitted",
                                           "with or without\nmodification, for non-commercial use only, are permitted")
        self.assertNotEqual(bsd, TEXT["BSD-2-Clause"])
        self.assertIsNone(named(bsd))
        bsd4 = TEXT["BSD-3-Clause"].replace("THIS SOFTWARE IS PROVIDED",
                                            "4. All advertising materials mentioning features or use of this software\n"
                                            "   must display the following acknowledgement.\n\nTHIS SOFTWARE IS PROVIDED")
        self.assertIsNone(named(bsd4))
        for apostrophe in ("'", "’"):
            clear = TEXT["BSD-3-Clause"].replace("THIS SOFTWARE IS PROVIDED",
                                                 f"NO EXPRESS OR IMPLIED LICENSES TO ANY PARTY{apostrophe}S PATENT RIGHTS "
                                                 "ARE GRANTED BY THIS LICENSE. THIS SOFTWARE IS PROVIDED")
            self.assertIsNone(named(clear), apostrophe)

    def test_a_name_slot_or_copyright_line_cannot_carry_a_condition(self):
        slot = TEXT["MIT"].replace("THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE",
                                   "THE AUTHORS, WHO PROHIBIT COMMERCIAL USE, BE LIABLE")
        self.assertNotEqual(slot, TEXT["MIT"])
        self.assertIsNone(named(slot))
        self.assertIsNone(named("Copyright (c) 2026 Example; not for commercial use\n\n" + TEXT["MIT"].split("\n\n", 1)[1]))
        self.assertIsNone(named(TEXT["CC0"] if "CC0" in TEXT else CC0))

    def test_the_pilot_classifier_is_unchanged(self):
        for spdx in ("MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Unlicense"):
            self.assertEqual(lp.classify(TEXT[spdx]), spdx)
        self.assertEqual(lp.classify(TEXT["BSL-1.0"]), "MIT")  # the pilot's first-match order
        self.assertEqual(lp.classify(TEXT["Zlib"]), "UNCLASSIFIED")


class RiderTest(unittest.TestCase):
    """Name slots and copyright lines take names only (review B)."""

    def test_a_slot_takes_a_name_only(self):
        holder = "THE AUTHORS OR COPYRIGHT HOLDERS"
        self.assertIn(holder, TEXT["MIT"])
        for rider in ("THE AUTHORS. SOURCE OF DERIVATIVE WORKS IS TO BE PUBLISHED IN FULL, AND THE AUTHORS",
                      "THE AUTHORS. NO MILITARY APPLICATIONS. THE AUTHORS",
                      "THE AUTHORS (PAYMENT OF 5 EUR PER COPY IS DUE TO THE AUTHORS) OR THE AUTHORS",
                      "THE AUTHORS AND THEIR MANY FRIENDS AND RELATIONS AND NEIGHBOURS IN THE TOWN",
                      "THE AUTHORS (EXAMPLE) OR THE AUTHORS",
                      "THE AUTHORS, RESALE DISALLOWED, AND THE AUTHORS", "THE HOBBYIST EDITION AUTHORS",
                      "PROPRIETARY CONFIDENTIAL AUTHORS"):
            with self.subTest(rider):
                self.assertIsNone(named(TEXT["MIT"].replace(holder, rider, 1)))
        bsd = TEXT["BSD-3-Clause"].replace("the copyright holder nor", "the copyright holder (for academic research only) nor")
        self.assertNotEqual(bsd, TEXT["BSD-3-Clause"])
        self.assertIsNone(named(bsd))
        # the holder of the file's own copyright line may stand in the slot
        for own in ("EXAMPLE AUTHOR", "EXAMPLE AUTHOR OR CONTRIBUTORS", "THE AUTHORS"):
            self.assertEqual(named(TEXT["MIT"].replace(holder, own, 1)), "MIT", own)
        self.assertIsNone(named(TEXT["MIT"].replace(holder, "SOMEONE ELSE", 1)))
        # the file's holder must be the whole slot, not a part of it
        self.assertIsNone(named(TEXT["MIT"].replace(holder, "EXAMPLE AUTHOR, RESALE DISALLOWED, AND EXAMPLE AUTHOR", 1)))

    def test_a_restriction_phrased_like_a_name_is_not_a_name(self):
        # the final review's riders (probe riders3.py): each place a name is accepted
        body = TEXT["MIT"].split("\n\n", 1)[1]
        holder = "THE AUTHORS OR COPYRIGHT HOLDERS"

        def mit(owner, slot):
            return named(f"Copyright (c) 2026 {owner}\n\n" + body.replace(holder, slot, 1))

        self.assertEqual(mit("Acme Foundation", "ACME FOUNDATION"), "MIT")  # the same shape, a real name
        for owner, slot in (("Acme Proprietary Confidential", "ACME PROPRIETARY CONFIDENTIAL"),
                            ("Resale Disallowed, Inc.", "RESALE DISALLOWED, INC."),
                            ("Acme, 2026 Redistribution Disallowed", "THE AUTHORS"),
                            ("The Copyleft Collective", "THE AUTHORS"),
                            ("Foo (resale-disallowed@x.com)", "THE AUTHORS"),
                            ("Foo <hobby_only@x.com>", "THE AUTHORS")):
            with self.subTest(owner):
                self.assertIsNone(mit(owner, slot))
        for name, text in (("NOTICE", "This product includes software developed by Resale Disallowed (https://x.com).\n"),
                           ("NOTICE", "Foo Proprietary Confidential Edition\nCopyright 2026 Foo\n"),
                           ("NOTICE", "Copyright 2026 Foo\n2026 Hobbyists Exclusively\n"),
                           ("NOTICE", "Copyright 2026 Foo and\nStrictly Confidential Proprietary Code\n"),
                           ("NOTICE", "Copyright 2026 Foo (resale-disallowed@x.com)\n"),
                           ("NOTICE", "Copyright 2026 Foo Evaluation Trial Edition\n"),
                           ("COPYRIGHT", "Copyright 2026 The Copyleft Collective\n")):
            with self.subTest(text[:40]):
                self.assertTrue(scan({"LICENSE": TEXT["MIT"], name: text}))
        self.assertEqual(scan({"LICENSE": TEXT["MIT"], "NOTICE": "Copyright 2026 Foo (jane.doe@x.com)\n"}), [])

    def test_a_copyright_line_takes_a_holder_only(self):
        body = TEXT["MIT"].split("\n\n", 1)[1]
        for line in ("Copyright (c) 2026 Foo. A fee of 100 USD per seat applies to companies.",
                     "Copyright (c) 2026 Foo. Copies for military purposes are forbidden.",
                     "Copyright (c) 2026 Foo (payment of 5 EUR per copy is due)",
                     "Copyright (c) 2026 Foo\nNo military applications.",
                     "Copyright (c) 2026 Foo\nResale Disallowed",
                     "Copyright (c) 2026 Foo. Bar Baz.",
                     "Copyright (c) 2026 Foo, no military use",
                     "Copyright (c) 2026 Foo, Proprietary and Confidential",
                     "Copyright (c) 2026 Foo (Resale Disallowed)",
                     "Copyright (c) 2026 Jane Doe (jdoe)",
                     "Copyright (c) 2026 Foo - Redistribution Disallowed Outside Acme"):
            with self.subTest(line):
                self.assertIsNone(named(line + "\n\n" + body))
        for line in ("Copyright (c) 2026 Example Inc. All rights reserved.",
                     "Copyright (c) 2017-present Example project and contributors. github.com/example",
                     "Copyright (c) 2026 Jane Doe <jd@example.org>,\n          Zo\u00eb M\u00fcller",
                     "Copyright (c) 2026 Jane Doe (jd@example.org)",
                     "Copyright (c) 2026, Example, Inc.",
                     "Copyright (c) 2016 - 2026 Jean-Luc Example",
                     "Copyright (c) 2026 \u5f20\u4e09"):
            with self.subTest(line):
                self.assertEqual(named(line + "\n\n" + body), "MIT")

    def test_a_list_of_holder_names_is_a_holder(self):
        # the m2-cpp audit: r1 failed MIT, BSD and Apache texts whose copyright line names several
        # holders separated by commas (the shapes of "Lua.org, PUC-Rio" and "CWI, TU Munich")
        body = TEXT["MIT"].split("\n\n", 1)[1]
        for line in ("Copyright (c) 1994-2026 Example.org, PUC-Example.",
                     "Copyright (c) 2018-2020, CWI, TU Example, FSU Example",
                     "Copyright (c) 2026 Jane Doe, John Roe, Zo\u00eb M\u00fcller",
                     "Copyright (c) 2025 Jane Doe, John Roe, and Max Mustermann",
                     "Copyright (c) 2026 Jane Doe and John Roe, and the Example contributors",
                     "Copyright (c) 2018-2025 Example Corporation, Jane Doe"):
            with self.subTest(line):
                self.assertEqual(named(line + "\n\n" + body), "MIT")
        # every item is held to the name rules: a list cannot carry a condition
        for line in ("Copyright (c) 2026 Foo, Resale Disallowed",
                     "Copyright (c) 2026 Foo, Bar, no military use",
                     "Copyright (c) 2026 Foo, Hobbyists Exclusively, Bar",
                     "Copyright (c) 2026 Foo, , Bar",
                     "Copyright (c) 2026 Foo, Bar (Baz)",
                     "Copyright (c) 2026 Foo, Bar. Commercial users pay a fee"):
            with self.subTest(line):
                self.assertIsNone(named(line + "\n\n" + body))
        # a name slot may take one name of the list, never a part of the list with a rider
        bsd = TEXT["BSD-3-Clause"].split("\n\n", 1)[1]
        own = "Copyright (c) 2026 Example Org, Jane Doe\n\n"
        self.assertEqual(named(own + bsd.replace("the copyright holder nor", "Example Org nor")), "BSD-3-Clause")
        self.assertIsNone(named(own + bsd.replace("the copyright holder nor", "Example Org, Resale Disallowed nor")))

    def test_a_wrapped_holder_list_names_each_holder(self):
        # #280 review: a list continued on the next line is a list too, so a name slot may take one
        # of its names
        bsd = TEXT["BSD-3-Clause"].split("\n\n", 1)[1]
        own = "Copyright 2026 Acme,\nJane Doe, John Roe\n\n"
        for name in ("Jane Doe", "John Roe", "Acme"):
            with self.subTest(name):
                self.assertEqual(named(own + bsd.replace("the copyright holder nor", f"{name} nor")), "BSD-3-Clause")
        self.assertIsNone(named(own + bsd.replace("the copyright holder nor", "Jane Doe, Resale Disallowed nor")))

    def test_a_copyright_line_is_at_most_160_characters(self):
        body = TEXT["MIT"].split("\n\n", 1)[1]
        holder = "The " + "Example " * 19 + "Foundation"
        line = f"Copyright (c) 2026 {holder}"
        self.assertGreater(len(line), 160)
        self.assertIsNone(named(line + "\n\n" + body))
        self.assertEqual(named("Copyright (c) 2026 The Example Foundation\n\n" + body), "MIT")

    def test_a_notice_follows_its_own_allow_list(self):
        apache = ("Apache Foo\nCopyright 2026 The Apache Software Foundation\n\nThis product includes software "
                  "developed at\nThe Apache Software Foundation (http://www.apache.org/).\n")
        for text in (apache, "Copyright 2026 Google LLC\n", "This product includes software developed by Foo, Inc.\n",
                     "Copyright 2026 The Foo Authors. See AUTHORS for the list.\n",
                     "Copyright 2026 Foo Contributors\nSPDX-License-Identifier: MIT\n"):
            with self.subTest(text[:30]):
                self.assertEqual(scan({"LICENSE": TEXT["MIT"], "NOTICE": text}), [])
        for text in ("Proprietary and Confidential\n", "Redistribution Disallowed\n", "Hobbyists Exclusively\n",
                     "Copyleft\n", "Share Alike\n", "Copyright 2026 Foo\nResale Disallowed\n",
                     "Proprietary and Confidential\nCopyright 2026 Foo\n",  # a title must share a word
                     "This product includes software developed by Foo, Resale Disallowed.\n",
                     "Copyright 2026 Foo Contributors\nSPDX-License-Identifier: GPL-3.0-only\n",
                     "2026 Resale Disallowed\n",  # a year-led line only continues a copyright block
                     "Copyright 2026 Foo\n\n2027 Resale Disallowed\n"):
            with self.subTest(text[:30]):
                self.assertTrue(scan({"LICENSE": TEXT["MIT"], "NOTICE": text}))

    def test_apache_notice_with_several_copyright_lines(self):
        notice = ("Copyright (c) 2016 A. Person\nCopyright (c) 2017 The Example &\n  Authors\n\n"
                  + TEXT["Apache-2.0"].split("Copyright [yyyy] [name of copyright owner]\n\n", 1)[1])
        self.assertEqual(named(notice), "Apache-2.0")
        self.assertEqual(named(notice.replace("Copyright (c) 2017 The Example &\n  Authors",
                                              "Copyright 2011 Example Inc.\n2013 Jane Doe")), "Apache-2.0")
        self.assertIsNone(named(notice.replace("Copyright (c) 2017 The Example &\n  Authors",
                                               "Copyright 2011 Example Inc.\nResale Disallowed")))
        self.assertIsNone(named(notice.replace("The Example", "The Example; no military use")))


class UnicodeTest(unittest.TestCase):
    GPL_NOTICE = ("This program is free software: you can redistribute it under the terms of the GNU General "
                  "Public License as published by the Free Software Foundation.\n")

    def test_invisible_and_lookalike_letters_do_not_hide_text(self):
        for what, text in (("zero-width space", self.GPL_NOTICE.replace("General", "Gen\u200beral")),
                           ("soft hyphen", self.GPL_NOTICE.replace("General", "Gen\u00aderal")),
                           ("cyrillic e", self.GPL_NOTICE.replace("License", "Lic\u0435nse"))):
            for name in ("NOTICE", "COPYRIGHT", "LICENSE", "LICENSES/x.txt"):
                with self.subTest(what=what, name=name):
                    self.assertTrue(scan({"LICENSE.txt": TEXT["MIT"], name: text}))
        self.assertTrue(L.confusable("Lic\u0435nse"))
        self.assertEqual(scan({"LICENSE": TEXT["MIT"], "NOTICE": "Copyright 2026 J\u043ehn Doe\n"}),
                         ["NOTICE:confusable_text"])
        self.assertFalse(L.confusable("Zo\u00eb M\u00fcller \u5f20\u4e09"))
        # Japanese and Chinese names mix Han, Hiragana, Katakana and Latin; the micro sign is a u
        for name in ("\u682a\u5f0f\u4f1a\u793e\u30d5\u30a3\u30c3\u30af\u30b9\u30bf\u30fc\u30ba",
                     "Acme\u682a\u5f0f\u4f1a\u793e", "\u00b5Soft", "\u0395\u03bb\u03bb\u03b7\u03bd\u03b9\u03ba\u03ac",
                     "\u5c71\u7530\u592a\u90ce"):
            with self.subTest(name):
                self.assertFalse(L.confusable(name))
                self.assertEqual(named(f"Copyright (c) 2026 {name}\n\n" + TEXT["MIT"].split("\n\n", 1)[1]), "MIT")
        for mixed in ("Lic\u0435nse", "\u0391pache", "\u03bc\u0441"):  # Latin+Cyrillic, Greek+Latin, Greek+Cyrillic
            self.assertTrue(L.confusable(mixed), mixed)
        # a homoglyph inside a permitted text fails too
        self.assertTrue(scan({"LICENSE": TEXT["MIT"].replace("Software", "S\u043eftware", 1)}))
        self.assertEqual(scan({"LICENSE": TEXT["MIT"] + "\u200b\n"}), [])


class MarkerTest(unittest.TestCase):
    def test_every_family_by_name_id_or_operative_phrase(self):
        cases = {
            "GPL": ["GPL-3.0-or-later", "GPL-2.0-only", "GNU GPL", "GPLv3", GPL3, GPL2, "licensed under the GPL"],
            "LGPL": ["LGPL-2.1", "GNU LGPL", LGPL, "see the LGPL"],
            "AGPL": ["AGPL-3.0", AGPL, "under the AGPL"],
            "MPL": ["MPL-2.0", MPL_NO_EXHIBIT],
            "EPL": ["EPL-2.0", "Eclipse Public License"],
            "CDDL": ["CDDL-1.0", "Common Development and Distribution License"],
            "EUPL": ["EUPL-1.2", "European Union Public Licence"],
            "OSL": ["OSL-3.0", "Open Software License"],
            "SSPL": ["SSPL-1.0", "Server Side Public License"],
            "CC-BY-SA": ["CC-BY-SA-4.0", "Attribution-ShareAlike 4.0 International"],
            "CC-NC": ["CC-BY-NC-4.0", "Attribution-NonCommercial 4.0"],
            "BUSL": ["BUSL-1.1", BUSL],
            "Commons-Clause": [COMMONS],
            "Elastic": ["Elastic License 2.0 (ELv2)"],
            "PolyForm": ["PolyForm Noncommercial License 1.0.0"],
        }
        for fam, texts in cases.items():
            for t in texts:
                with self.subTest(fam=fam, text=t[:40]):
                    self.assertIn(fam, L.markers(t))

    def test_a_notice_is_an_attribution_that_fails_only_on_a_marker(self):
        self.assertEqual(scan({"LICENSE": TEXT["MIT"], "NOTICE": "This product includes software developed by Example.\n"}), [])
        # the review's case: one GPL sentence split across two attribution files
        bad = scan({"LICENSE": TEXT["MIT"], "NOTICE": "This program is free software under the terms of the GNU\n",
                    "COPYRIGHT": "Copyright 2026 Foo\nGeneral Public License as published by the FSF.\n"})
        self.assertEqual([b.split(":")[0] for b in bad], ["COPYRIGHT", "NOTICE"])
        for text in ("Portions are GPL-3.0-or-later.\n", "Images: CC-BY-SA-4.0.\n", "The server is SSPL.\n"):
            with self.subTest(text):
                bad = scan({"LICENSE": TEXT["MIT"], "NOTICE": text})
                self.assertEqual(len(bad), 1)
                self.assertTrue(bad[0].startswith("NOTICE:nonpermissive-"), bad)

    def test_a_copyright_file_is_attribution_like_a_notice(self):
        holders = ("Example Project\n===============\n\nCopyright (c) 2026 Example Author <a@example.org>\n"
                   "Copyright (c) 2025-2026 The Example Contributors. All rights reserved.\n"
                   "(c) 2026 Zo\u00eb M\u00fcller and\n    \u5f20\u4e09 (zhang.example.org)\n"
                   "Copyright 2026 Example, Inc.\n")
        for name in ("COPYRIGHT", "COPYRIGHT.md", "COPYRIGHT-MIT", "third_party/x/Copyright.txt"):
            with self.subTest(name):
                self.assertTrue(L.is_attribution(name))
                self.assertEqual(scan({"LICENSE": TEXT["MIT"], name: holders}), [])
        bad = scan({"LICENSE": TEXT["MIT"], "COPYRIGHT": "Copyright 2026 Example.\nThe codec is GPL-3.0-or-later.\n"})
        self.assertEqual(bad, ["COPYRIGHT:nonpermissive-GPL"])
        for name in ("Copyrights.txt", "COPYRIGHTS", "LICENSE", "copying"):
            self.assertFalse(L.is_attribution(name), name)
        # an attribution file holds names only: any sentence is a term, and fails (review A)
        for extra in ("Icons: CC0-1.0, see icons/.\n", "This software is for non-commercial use only.\n",
                      "Authors:\n  A. Person (aperson)\n", "Copyright 2026 Foo Ltd, Redistribution Disallowed\n",
                      "Copyright 2026 Foo (Resale Disallowed)\n", "Proprietary and Confidential\n",
                      "This project is a fork of Example; see AUTHORS for the full list.\n",
                      "Not for military use\n", "Parts are licensed under the GPL.\n"):
            with self.subTest(extra):
                self.assertTrue(scan({"LICENSE": TEXT["MIT"], "COPYRIGHT": holders + extra}))

    def test_a_full_licence_text_in_an_attribution_file_is_a_licence_text(self):
        # the ten-id rule does not depend on the file's name: CC0 in COPYRIGHT fails as in LICENSE
        self.assertEqual(scan({"LICENSE": TEXT["MIT"], "COPYRIGHT": CC0}), ["COPYRIGHT:UNCLASSIFIED"])
        self.assertEqual(scan({"LICENSE": TEXT["MIT"], "NOTICE.txt": CC0}), ["NOTICE.txt:UNCLASSIFIED"])
        # one of the ten, alone, passes and is a licence text; with attribution prose around it, it
        # is a licence text with extra prose and fails
        self.assertEqual(scan({"NOTICE": TEXT["Apache-2.0"]}), [])
        self.assertEqual(scan({"COPYRIGHT": "Parts by Example.\n\n" + TEXT["MIT"] + "\nThanks to all.\n"}),
                         ["COPYRIGHT:extra_text-MIT"])
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "COPYRIGHT").write_text(TEXT["Zlib"])
            (Path(d) / "NOTICE").write_text("Copyright 2026 Example.\n")
            self.assertTrue(L.counts_as_license(d, "COPYRIGHT"))
            self.assertFalse(L.counts_as_license(d, "NOTICE"))
        for text in (CC0, "Creative Commons Attribution 4.0 International Public License\n\nBy exercising"):
            self.assertTrue(L.full_license_text(text), text[:30])
        self.assertFalse(L.full_license_text("Copyright 2026 Example.\nIcons are CC0.\n"))

    def test_a_marker_fails_whatever_the_first_licence(self):
        for spdx in ("MIT", "Apache-2.0", "Zlib"):
            self.assertEqual(scan({"LICENSE": TEXT[spdx] + "\n" + GPL3}), ["LICENSE:nonpermissive-GPL"])
        self.assertEqual(scan({"LICENSE": TEXT["MIT"]}), [])


if __name__ == "__main__":
    unittest.main()
