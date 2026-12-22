"""The M2 licence gate `osi-v1` (build/m2_license_osi.py): every OSI licence, fail closed, and
CPP-7's gate (`cpp7`, m2-cpp r1) unchanged beside it.

Each false rejection the gate fixes has a fixture here that CPP-7's gate (`m2_license.scan`, the
gate of m2-cpp, whose r1 verdicts are final) rejects and keeps rejecting, and that `osi-v1` passes. Each fail-closed case has one that `osi-v1` still
rejects. Licence texts come from ci/fixtures/m2_licenses/ and from the pinned SPDX data
(build/m2_licenses/spdx-osi-v1.json), rendered with its own original variable text. Nothing here
touches the network.
"""
import copy
import gzip
import hashlib
import importlib.util
import io
import json
import re
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FIX = ROOT / "ci" / "fixtures" / "m2_licenses"
RULE = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sys.path.insert(0, str(ROOT / "build"))
L = load(ROOT / "build" / "m2_license.py", "m2_license")
O = load(ROOT / "build" / "m2_license_osi.py", "m2_license_osi")
IMPORT = load(ROOT / "build" / "m2_spdx_import.py", "m2_spdx_import")
TEXT = {p.stem: p.read_text() for p in FIX.glob("*.txt")}

OSI_RULE = copy.deepcopy(RULE)
OSI_RULE["license_gate"] = "osi-v1"
OSI_RULE["candidates"]["licenses"] = dict(O.GITHUB_OSI_LICENSES)


def _var(m):
    """A template variable as a project fills it: its original, with a real copyright holder where
    the original is a placeholder (`<year> <name of author>`)."""
    if m.group("name") is None:
        return ""
    o = m.group("orig")
    if m.group("name") == "copyright" and re.search(r"[<\[]|yyyy|name of", o, re.I):
        return "Copyright (c) 2026 Example Author" if o.lower().lstrip().startswith("copyright") else "2026 Example Author"
    return o


def render(template):
    return O.TOKEN.sub(_var, template)


def lic(ident, kind="template"):
    return render(O.DATA["licenses"][ident][kind])


def exc(ident):
    return render(O.DATA["exceptions"][ident]["template"])


APACHE = TEXT["Apache-2.0"]
APACHE_NO_APPENDIX = APACHE[:APACHE.index("APPENDIX")].rstrip() + "\n"
# spf13/cobra and other Go modules: the terms only, ending at section 9 (no END OF TERMS line)
APACHE_TERMS_ONLY = APACHE[:APACHE.index("END OF TERMS")].rstrip() + "\n"

# golang.org/x/* and most Go modules: BSD-3-Clause naming "Google LLC" (or "Google Inc.") in
# clause 3, the holder of the copyright line being "The Go Authors" (Go PR #283: 53 such texts)
GO_BSD3 = """Copyright 2009 The Go Authors.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google LLC nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
"""
# google/uuid: a year list without a space ("2009,2014"), the holder named in clause 3
GO_UUID = GO_BSD3.replace("Copyright 2009 The Go Authors.", "Copyright (c) 2009,2014 Google Inc. All rights reserved.") \
    .replace("Google LLC", "Google Inc.")
MIT_BODY = TEXT["MIT"].split("\n", 1)[1]
MIT_PAREN = "Copyright (c) 2025 Example Author (example-handle)\n" + MIT_BODY
MIT_LIST = "Copyright (c) 2024 Alice Example, Bob Example, Carol Example\n" + MIT_BODY
MIT_PORTIONS = TEXT["MIT"] + "\nPortions Copyright (c) 2020 Example Corp.\n"
LLVM = ("==============================================================================\n"
        "The LLVM Project is under the Apache License v2.0 with LLVM Exceptions:\n"
        "==============================================================================\n\n"
        + APACHE + "\n\n---- LLVM Exceptions to the Apache 2.0 License ----\n\n"
        + exc("LLVM-exception").split("----\n", 2)[-1].lstrip())
SWIFT = APACHE + "\n\n## Runtime Library Exception to the Apache 2.0 License: ##\n\n" \
    + exc("Swift-exception").split("##\n", 2)[-1].lstrip()
DUAL = ("Licensed under either of\n\n"
        " * Apache License, Version 2.0 (LICENSE-APACHE or http://www.apache.org/licenses/LICENSE-2.0)\n"
        " * MIT license (LICENSE-MIT or http://opensource.org/licenses/MIT)\n\nat your option.\n")
GPL3 = lic("GPL-3.0-only")
GPL2_OLD_ADDRESS = lic("GPL-2.0-only").replace("51 Franklin Street, Fifth Floor, Boston, MA 02110-1301, USA",
                                                "59 Temple Place, Suite 330, Boston, MA 02111-1307 USA")
GPL2_ADDRESS_PERIOD = lic("GPL-2.0-only").replace("USA .", "USA.")
NOTICE_APPLE = ("\n                            The Example Project\n                            ===================\n\n"
                "Please visit the Example web site for more information:\n\n  * https://example.org\n\n"
                "Copyright (c) 2026 Example Inc. and the Example project authors\n\n"
                "The Example Project licenses this file to you under the Apache License,\n"
                "version 2.0 (the \"License\"); you may not use this file except in compliance\n"
                "with the License. You may obtain a copy of the License at:\n\n"
                "  https://www.apache.org/licenses/LICENSE-2.0\n\n"
                "Unless required by applicable law or agreed to in writing, software\n"
                "distributed under the License is distributed on an \"AS IS\" BASIS, WITHOUT\n"
                "WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied. See the\n"
                "License for the specific language governing permissions and limitations\n"
                "under the License.\n\n"
                "Also, please refer to each LICENSE.<component>.txt file, which is located in\n"
                "the 'license' directory of the distribution file, for the license terms of the\n"
                "components that this product depends on.\n")
EPL2_MD = lic("EPL-2.0").replace("a)", "a\\)").replace("b)", "b\\)")
APACHE_BRACES = APACHE.replace("[yyyy] [name of copyright owner]", "{yyyy} {name of copyright owner}")

# (file name, text, r1's reasons, the osi-v1 record's ids)
RECOVERED = {
    "go_bsd3_google_llc": ("LICENSE", GO_BSD3, ["LICENSE:extra_text-BSD-3-Clause"], ["BSD-3-Clause"]),
    "parenthetical_holder": ("LICENSE", MIT_PAREN, ["LICENSE:extra_text-MIT"], ["MIT"]),
    "portions_copyright": ("LICENSE", MIT_PORTIONS, ["LICENSE:extra_text-MIT"], ["MIT"]),
    "apache_with_llvm_exception": ("LICENSE.TXT", LLVM, ["LICENSE.TXT:nonpermissive-GPL"],
                                   ["Apache-2.0", "LLVM-exception"]),
    "apache_with_swift_exception": ("LICENSE.txt", SWIFT, ["LICENSE.txt:extra_text-Apache-2.0"],
                                    ["Apache-2.0", "Swift-exception"]),
    "apache_terms_only": ("LICENSE.txt", APACHE_TERMS_ONLY, ["LICENSE.txt:UNCLASSIFIED"], ["Apache-2.0"]),
    "gpl3_copyleft": ("COPYING", GPL3, ["COPYING:nonpermissive-AGPL,GPL,LGPL"], ["GPL-3.0-only", "GPL-3.0-or-later"]),
    "gpl2_old_fsf_address": ("COPYING", GPL2_OLD_ADDRESS, ["COPYING:nonpermissive-GPL,LGPL"],
                             ["GPL-2.0-only", "GPL-2.0-or-later"]),
    "gpl2_address_full_stop": ("COPYING", GPL2_ADDRESS_PERIOD, ["COPYING:nonpermissive-GPL,LGPL"],
                               ["GPL-2.0-only", "GPL-2.0-or-later"]),
    "epl2_markdown_escapes": ("LICENSE.md", EPL2_MD, ["LICENSE.md:nonpermissive-EPL,GPL"], ["EPL-2.0"]),
}


def write(d, files):
    for rel, text in files.items():
        (Path(d) / rel).parent.mkdir(parents=True, exist_ok=True)
        (Path(d) / rel).write_text(text)


def both(files):
    """(r1's problems, osi-v1's problems, osi-v1's record) for the files."""
    with tempfile.TemporaryDirectory() as d:
        write(d, files)
        texts = sorted(files)
        r1 = L.scan(d, texts, set(RULE["candidates"]["licenses"].values()))
        bad, rec = O.scan(d, texts)
        return r1, bad, rec


def osi(text, name="LICENSE"):
    return both({name: text})[1]


class RecoveredTest(unittest.TestCase):
    """False rejections of CPP-7 that osi-v1 passes; CPP-7 keeps rejecting them."""

    def test_each_false_rejection_is_cpp7s_and_osi_v1_passes_it(self):
        for case, (name, text, r1_why, ids) in RECOVERED.items():
            with self.subTest(case):
                r1, bad, rec = both({name: text})
                self.assertEqual(r1, r1_why)
                self.assertEqual(bad, [])
                self.assertEqual(rec["ids"], ids)

    def test_texts_r1_passes_still_pass(self):
        # holder lists and google/uuid's year list: CPP-7 itself reads them since #280
        for case, text in (("apache_without_appendix", APACHE_NO_APPENDIX), ("apache_braces", APACHE_BRACES),
                           ("mit", TEXT["MIT"]), ("bsd3", TEXT["BSD-3-Clause"]), ("holder_list", MIT_LIST),
                           ("year_list_without_space", GO_UUID)):
            with self.subTest(case):
                r1, bad, _ = both({"LICENSE": text})
                self.assertEqual((r1, bad), ([], []))

    def test_the_record_names_expressions_and_copyleft(self):
        _, bad, rec = both({"LICENSE.TXT": LLVM, "COPYING": GPL3, "LICENSE-MIT": TEXT["MIT"]})
        self.assertEqual(bad, [])
        self.assertEqual(rec["expressions"], {"COPYING": ["(GPL-3.0-only | GPL-3.0-or-later)"],
                                              "LICENSE-MIT": ["MIT"],
                                              "LICENSE.TXT": ["Apache-2.0 WITH LLVM-exception"]})
        self.assertEqual(rec["copyleft"], ["GPL-3.0-only", "GPL-3.0-or-later"])
        self.assertEqual(both({"LICENSE": TEXT["MIT"]})[2]["copyleft"], [])
        # MPL-2.0's text is also MPL-2.0-no-copyleft-exception's (Exhibit B is a notice, not the text)
        self.assertEqual(both({"LICENSE": lic("MPL-2.0")})[2]["copyleft"], ["MPL-2.0", "MPL-2.0-no-copyleft-exception"])

    def test_a_wrapped_holder_list_names_the_holders(self):
        # #280 review: `Copyright 2026 Acme,` + `Jane Doe, John Roe`, and clause 3 names Jane Doe
        bsd = TEXT["BSD-3-Clause"].replace("Copyright (c) 2026, Example Author", "Copyright 2026 Acme,\nJane Doe, John Roe") \
            .replace("the copyright holder nor", "Jane Doe nor")
        self.assertEqual(osi(bsd), [])

    def test_dual_licence_statement_with_its_texts(self):
        files = {"LICENSE": DUAL, "LICENSE-MIT": TEXT["MIT"], "LICENSE-APACHE": APACHE}
        r1, bad, rec = both(files)
        self.assertEqual(r1, ["LICENSE:UNCLASSIFIED"])
        self.assertEqual(bad, [])
        self.assertEqual(rec["ids"], ["Apache-2.0", "MIT"])

    def test_a_notice_with_the_apache_header_and_component_pointer(self):
        r1, bad, rec = both({"LICENSE.txt": APACHE, "NOTICE.txt": NOTICE_APPLE})
        self.assertEqual(r1, ["NOTICE.txt:attribution_with_terms"])
        self.assertEqual(bad, [])

    def test_common_licences_match_their_own_canonical_text(self):
        for ident in ("MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "BSL-1.0", "0BSD",
                      "MIT-0", "Unlicense", "GPL-2.0-only", "GPL-3.0-only", "LGPL-2.1-only", "LGPL-3.0-only",
                      "AGPL-3.0-only", "MPL-2.0", "EPL-2.0", "Artistic-2.0", "NCSA", "UPL-1.0"):
            with self.subTest(ident):
                parts, why = O.classify(lic(ident))
                self.assertIsNone(why)
                self.assertIn(ident, [i for p in parts for i in p[1]])
        for ident in TEXT:  # the m2-cpp fixtures
            with self.subTest(ident):
                self.assertEqual(osi(TEXT[ident]), [])

    def test_standard_headers(self):
        for ident in ("Apache-2.0", "GPL-2.0-only", "GPL-3.0-only", "LGPL-2.1-only", "AGPL-3.0-only"):
            with self.subTest(ident):
                parts, why = O.classify(lic(ident, "header"))
                self.assertIsNone(why)
                self.assertIn(ident, [i for p in parts for i in p[1]])


class FailClosedTest(unittest.TestCase):
    """osi-v1 accepts OSI texts only: prose, riders, restrictions and non-OSI licences still fail."""

    def test_added_terms_fail(self):
        restricted = TEXT["MIT"] + "\nThis software may not be used for commercial purposes.\n"
        self.assertEqual(osi(restricted), ["LICENSE:extra_text-MIT"])
        gpl = GPL3 + "\nAdditional restriction: this program may not be used in weapons systems.\n"
        self.assertEqual(osi(gpl, "COPYING"), ["COPYING:extra_text-GPL-3.0-only"])
        prose = TEXT["MIT"] + "\nWe are a small team building tools for fun. Pull requests are welcome!\n"
        self.assertEqual(osi(prose), ["LICENSE:extra_text-MIT"])
        self.assertEqual(osi("All code here is free to use.\n"), ["LICENSE:UNCLASSIFIED"])

    def test_a_rider_in_a_name_fails(self):
        rider = TEXT["BSD-3-Clause"].replace(
            "Neither the name of the copyright holder nor",
            "Neither the name of Example Author, nor use for any military purpose, nor")
        self.assertEqual(osi(rider), ["LICENSE:UNCLASSIFIED"])

    def test_non_osi_families_fail_by_name(self):
        for family, text in (
                ("SSPL", "Server Side Public License\nVERSION 1, OCTOBER 16, 2018\n"),
                ("BUSL", "Business Source License 1.1\n\nLicensor: Example Inc.\n"),
                ("Commons-Clause", '"Commons Clause" License Condition v1.0\n\n' + TEXT["MIT"]),
                ("Elastic", "Elastic License 2.0 (ELv2)\n"),
                ("PolyForm", "PolyForm Noncommercial License 1.0.0\n"),
                ("CC-NC", "Creative Commons Attribution-NonCommercial 4.0 International\n"),
                ("CC-BY-SA", "Creative Commons Attribution-ShareAlike 4.0 International\n")):
            with self.subTest(family):
                self.assertEqual(len(osi(text)), 1)
                self.assertTrue(osi(text)[0].startswith("LICENSE:not_osi-"))
                self.assertIn(family, osi(text)[0])

    def test_non_osi_texts_fail(self):
        cc0 = ("Creative Commons Legal Code\n\nCC0 1.0 Universal\n\n    CREATIVE COMMONS CORPORATION IS NOT A LAW "
               "FIRM AND DOES NOT PROVIDE\n    LEGAL SERVICES.\n")
        self.assertEqual(osi(cc0), ["LICENSE:UNCLASSIFIED"])
        bsd4 = TEXT["BSD-3-Clause"].replace(
            "3. Neither", "3. All advertising materials mentioning features or use of this software must display "
                          "the following acknowledgement: This product includes software developed by Example.\n\n4. Neither")
        self.assertNotEqual(osi(bsd4), [])
        self.assertEqual(osi(TEXT["MIT"] + "\nThis project is licensed under the WTFPL.\n"), ["LICENSE:extra_text-MIT"])

    def test_spdx_lines_and_statements_name_osi_licences_only(self):
        self.assertEqual(osi("SPDX-License-Identifier: MIT\n\n" + TEXT["MIT"]), [])
        self.assertEqual(osi("SPDX-License-Identifier: Apache-2.0 WITH LLVM-exception\n\n" + APACHE), [])
        for line in ("SPDX-License-Identifier: LicenseRef-Proprietary", "SPDX-License-Identifier: MIT OR CC0-1.0",
                     "SPDX-License-Identifier: MIT WITH Apache-2.0", "SPDX-License-Identifier: MIT AND"):
            with self.subTest(line):
                self.assertEqual(osi(line + "\n\n" + TEXT["MIT"]), ["LICENSE:extra_text-MIT"])
        # a family name resolves only to a text of that family in the same file
        self.assertEqual(osi("This project is licensed under the GPL.\n\n" + TEXT["MIT"]),
                         ["LICENSE:extra_text-MIT"])
        self.assertEqual(osi("This project is licensed under the MIT license.\n\n" + TEXT["MIT"]), [])

    def test_a_title_naming_another_licence_fails(self):
        self.assertEqual(osi("Apache License\n\n" + TEXT["MIT"]), ["LICENSE:extra_text-MIT"])
        self.assertEqual(osi("MIT License\n\n" + TEXT["MIT"]), [])

    def test_attribution_files_are_read_fail_closed(self):
        ok = "Example Project\nCopyright 2026 Example Inc.\n\nThis product includes software developed at Example Inc.\n"
        self.assertEqual(both({"LICENSE": APACHE, "NOTICE": ok})[1], [])
        bad = ok + "\nThis software may not be used commercially without a separate licence.\n"
        self.assertEqual(both({"LICENSE": APACHE, "NOTICE": bad})[1], ["NOTICE:UNCLASSIFIED"])

    def test_a_short_restriction_is_not_a_heading(self):
        # #286 review: a short added line after the text was read as a heading, MIT recorded
        for line in ("Non-transferable", "Usage restricted", "Internal use only", "Not for resale",
                     "Evaluation copy", "Revocable", "No sublicensing"):
            with self.subTest(line):
                self.assertEqual(osi(TEXT["MIT"] + "\n" + line + "\n"), ["LICENSE:extra_text-MIT"])
                self.assertEqual(osi(TEXT["MIT"] + "\n\n" + line + "\n\n" + TEXT["ISC"]), ["LICENSE:extra_text-MIT"])
        # known non-terms after the text: the holders' signature, comment decoration
        zlib = TEXT["Zlib"].replace("Copyright (c) 2026 Example Author", "Copyright (C) 1995-2024 Jean-loup Gailly and Mark Adler")
        self.assertEqual(osi(zlib + "\n  Jean-loup Gailly        Mark Adler\n  jloup@gzip.org          madler@alumni.caltech.edu\n"), [])
        self.assertEqual(osi(zlib + "\n  Jean-loup Gailly        Mark Adler, non-transferable\n"), ["LICENSE:extra_text-Zlib"])
        self.assertEqual(osi(TEXT["MIT"] + "\n*/\n"), [])
        # a component label that heads a text still passes; one after the last text does not
        labelled = "miniz:\n\n" + TEXT["MIT"] + "\n\ngithub.com/example/lib\n\n" + TEXT["ISC"]
        self.assertEqual(osi(labelled), [])
        self.assertEqual(osi(TEXT["MIT"] + "\nminiz\n"), ["LICENSE:extra_text-MIT"])

    def test_confusable_text_fails(self):
        self.assertEqual(osi(TEXT["MIT"].replace("Permission", "Pеrmission")), ["LICENSE:confusable_text"])

    def test_a_family_named_inside_an_osi_text_is_not_a_rider(self):
        # EUPL-1.2 and CAL-1.0 list CC-BY-SA among compatible licences in their own text
        for ident in ("EUPL-1.2", "CAL-1.0"):
            self.assertIn("CC-BY-SA", L.markers(lic(ident)))
        self.assertEqual(osi(lic("EUPL-1.2")), [])
        self.assertEqual(osi(lic("EUPL-1.2") + "\nAlso available under CC-BY-SA-4.0.\n"), ["LICENSE:not_osi-CC-BY-SA"])
        for ident, d in O.DATA["licenses"].items():
            if not d["deprecated"] and O.classify(render(d["template"]))[0]:
                with self.subTest(ident):
                    self.assertEqual(osi(render(d["template"])), [])


UNICODE3 = lic("Unicode-3.0")
# the trailer a licence text may end with: attribution and copyright lines only (the form ICU4X's
# crates print after Unicode-3.0; names here are synthetic)
TRAILER = ("\nSPDX-License-Identifier: Unicode-3.0\n\n\u2014\n\n"
           "Portions of Example4X may have been adapted from ExampleC and/or ExampleJ.\n"
           "Example 1.8.1 to Example 57.1 \u00a9 1995-2016 Example Machines Corporation and others.\n")
# short statement files that only point at the licence texts beside them (synthetic, in the forms
# crates.io crates print)
CHOICE = ("This project is dual-licensed under the Unlicense and MIT licenses.\n\n"
          "You may use this code under the terms of either license.\n")
RUST_COPYRIGHT = (
    "Copyrights in the Example project are retained by their contributors. No\n"
    "copyright assignment is required to contribute to the Example project.\n\n"
    "For full authorship information, see the version control history.\n\n"
    "Except as otherwise noted (below and/or in individual files), Example is\n"
    "licensed under the Apache License, Version 2.0 <LICENSE-APACHE> or\n"
    "<http://www.apache.org/licenses/LICENSE-2.0> or the MIT license\n"
    "<LICENSE-MIT> or <http://opensource.org/licenses/MIT>, at your option.\n")
RUST_COPYRIGHT_LLVM = (
    "Short version for non-lawyers:\n\n"
    "`example` is triple-licensed under Apache 2.0 with the LLVM Exception,\nApache 2.0, and MIT terms.\n\n\n"
    "Longer version:\n\n"
    "Copyrights in the `example` project are retained by their contributors.\n"
    "No copyright assignment is required to contribute to the `example`\nproject.\n\n"
    "Some files include code derived from Rust's `libstd`; see the comments in\nthe code for details.\n\n"
    "Except as otherwise noted (below and/or in individual files), `example`\nis licensed under:\n\n"
    " - the Apache License, Version 2.0, with the LLVM Exception\n"
    "   <LICENSE-Apache-2.0_WITH_LLVM-exception> or\n   <http://llvm.org/foundation/relicensing/LICENSE.txt>\n"
    " - the Apache License, Version 2.0\n   <LICENSE-APACHE> or\n   <http://www.apache.org/licenses/LICENSE-2.0>,\n"
    " - or the MIT license\n   <LICENSE-MIT> or\n   <http://opensource.org/licenses/MIT>,\n\nat your option.\n")


class CrateFormsTest(unittest.TestCase):
    """Forms of ordinary crates.io crates (measured 2026-12-22 on FreshBench's own Cargo.lock): a
    whole Unicode-3.0 text with an attribution trailer, and short statement files that point at the
    licence texts in the same directory. Everything else stays fail closed."""

    def test_unicode_3_with_an_attribution_trailer(self):
        self.assertEqual(osi(UNICODE3), [])
        r1, bad, rec = both({"LICENSE": UNICODE3 + TRAILER})
        self.assertEqual((bad, rec["ids"]), ([], ["Unicode-3.0"]))
        self.assertNotEqual(r1, [])  # CPP-7 keeps rejecting it

    def test_a_trailer_with_terms_still_fails(self):
        for case, tail in (
                ("restriction", "This software may not be used for commercial purposes.\n"),
                ("restricting_portions", "Portions of Example4X may not be used commercially.\n"),
                ("proprietary_source", "Portions of Example4X may have been adapted from ExampleC under a proprietary license.\n"),
                ("rider_label", "Example 1.0 to Example 2.0 non-transferable \u00a9 2016 Example Corp.\n"),
                ("no_commercial_use", "Use restricted to non-commercial purposes.\n")):
            with self.subTest(case):
                self.assertEqual(osi(UNICODE3 + TRAILER + tail), ["LICENSE:extra_text-Unicode-3.0"])
        # the trailer forms are a text's trailer: alone, they are no licence file
        alone = "Portions of Example4X may have been adapted from ExampleC and/or ExampleJ.\n"
        self.assertEqual(osi(alone), ["LICENSE:UNCLASSIFIED"])
        # nor do they stand before a text
        self.assertEqual(osi(alone + "\n" + TEXT["MIT"]), ["LICENSE:extra_text-MIT"])

    def test_a_pointer_counts_only_beside_the_texts_it_names(self):
        texts = {"UNLICENSE": lic("Unlicense"), "LICENSE-MIT": TEXT["MIT"]}
        r1, bad, rec = both({"COPYING": CHOICE, **texts})
        self.assertEqual((bad, rec["ids"]), ([], ["MIT", "Unlicense"]))
        self.assertEqual(rec["expressions"]["COPYING"], ["MIT", "Unlicense"])
        self.assertEqual(osi_files({"COPYING": CHOICE, "LICENSE-MIT": TEXT["MIT"]}),
                         ["COPYING:pointer_text_missing-Unlicense"])
        self.assertEqual(osi_files({"COPYING": CHOICE}),
                         ["COPYING:pointer_text_missing-MIT", "COPYING:pointer_text_missing-Unlicense"])
        # the same directory only: texts elsewhere in the tree are another package's
        self.assertEqual(osi_files({"COPYING": CHOICE, "sub/UNLICENSE": lic("Unlicense"), "sub/LICENSE-MIT": TEXT["MIT"]}),
                         ["COPYING:pointer_text_missing-MIT", "COPYING:pointer_text_missing-Unlicense"])
        # a named text that fails is not there
        self.assertEqual(osi_files({"COPYING": CHOICE, "UNLICENSE": lic("Unlicense") + "\nNo commercial use.\n",
                                    "LICENSE-MIT": TEXT["MIT"]}),
                         ["COPYING:pointer_text_missing-Unlicense", "UNLICENSE:extra_text-Unlicense"])
        # a pointer that names a licence that is not OSI, or adds terms, fails as before
        self.assertEqual(osi_files({"COPYING": CHOICE.replace("Unlicense", "WTFPL"), **texts}), ["COPYING:UNCLASSIFIED"])
        self.assertEqual(osi_files({"COPYING": CHOICE + "You may not use this code for commercial purposes.\n", **texts}),
                         ["COPYING:UNCLASSIFIED"])

    def test_a_bare_spdx_expression_is_a_pointer(self):
        texts = {"LICENSE-MIT": TEXT["MIT"], "LICENSE-APACHE": APACHE}
        self.assertEqual(osi_files({"LICENSE": "MIT OR Apache-2.0\n", **texts}), [])
        self.assertEqual(osi_files({"LICENSE": "MIT OR Apache-2.0\n"}),
                         ["LICENSE:pointer_text_missing-Apache-2.0", "LICENSE:pointer_text_missing-MIT"])
        self.assertEqual(osi_files({"LICENSE": "MIT OR CC0-1.0\n", **texts}), ["LICENSE:UNCLASSIFIED"])
        self.assertEqual(osi_files({"LICENSE": "MIT OR Apache-2.0\nNo commercial use.\n", **texts}),
                         ["LICENSE:UNCLASSIFIED"])

    def test_the_rust_copyright_statement_is_a_pointer(self):
        texts = {"LICENSE-MIT": TEXT["MIT"], "LICENSE-APACHE": APACHE}
        self.assertEqual(osi_files({"COPYRIGHT": RUST_COPYRIGHT, **texts}), [])
        self.assertEqual(osi_files({"COPYRIGHT": RUST_COPYRIGHT, "LICENSE-MIT": TEXT["MIT"]}),
                         ["COPYRIGHT:pointer_text_missing-Apache-2.0"])
        llvm = {**texts, "LICENSE-Apache-2.0_WITH_LLVM-exception": LLVM}
        _, bad, rec = both({"COPYRIGHT": RUST_COPYRIGHT_LLVM, **llvm})
        self.assertEqual(bad, [])
        self.assertIn("LLVM-exception", rec["ids"])
        self.assertEqual(osi_files({"COPYRIGHT": RUST_COPYRIGHT_LLVM, **texts}),
                         ["COPYRIGHT:pointer_text_missing-LLVM-exception"])
        for case, text in (
                ("revocable", RUST_COPYRIGHT.replace("by their contributors.", "by their contributors, who may revoke it.")),
                ("other_terms", RUST_COPYRIGHT + "\nCommercial use requires a separate agreement.\n"),
                ("non_osi", RUST_COPYRIGHT.replace("the MIT license", "the CC0 1.0 Universal license"))):
            with self.subTest(case):
                self.assertEqual(osi_files({"COPYRIGHT": text, **texts}), ["COPYRIGHT:UNCLASSIFIED"])

    def test_a_long_file_is_not_a_pointer(self):
        long = CHOICE + "\n" + "\n".join(f"See the file NOTES-{i}.txt." for i in range(200)) + "\n"
        self.assertEqual(osi_files({"COPYING": long, "UNLICENSE": lic("Unlicense"), "LICENSE-MIT": TEXT["MIT"]}),
                         ["COPYING:UNCLASSIFIED"])
        # nor is a file with a text: the statement-file forms are no glue around one
        self.assertEqual(osi(TEXT["MIT"] + "\nYou may use this code under the terms of either license.\n"),
                         ["LICENSE:extra_text-MIT"])

    def test_a_gnu_text_is_both_of_its_versions(self):
        self.assertEqual(osi_files({"LICENSE": "GPL-2.0-or-later\n", "COPYING": lic("GPL-2.0-only")}), [])
        self.assertEqual(osi_files({"LICENSE": "GPL-2.0-or-later\n", "COPYING": GPL3}),
                         ["LICENSE:pointer_text_missing-GPL-2.0-or-later"])

    def test_statements_that_passed_before_are_unchanged(self):
        # a `licensed under` statement alone keeps passing the scan as before (#286: it is no licence
        # text, so the screen still needs a text): only the new pointer forms need the texts beside them
        self.assertEqual(osi(DUAL), [])
        self.assertEqual(osi("SPDX-License-Identifier: MIT\n"), [])
        # paragraphs the existing forms read are read by them first, not as a statement file's
        self.assertEqual(osi("Licensed under the MIT license.\n\n"
                             "This project is dual licensed under the MIT or Apache-2.0 licenses.\n"), [])


def osi_files(files):
    return both(files)[1]


class R1UnchangedTest(unittest.TestCase):
    """m2-cpp r1 ran CPP-7's gate; under its rule the screen's licence step is that gate, exactly."""

    def test_gate_values(self):
        self.assertEqual(O.gate(RULE), "cpp7")
        self.assertNotIn("license_gate", RULE)
        self.assertEqual(O.gate({"license_gate": "cpp7"}), "cpp7")
        self.assertEqual(O.gate(OSI_RULE), "osi-v1")
        for bad in ("osi", "OSI-v1", "osi-v2", ""):
            with self.subTest(bad), self.assertRaises(SystemExit):
                O.gate({"license_gate": bad})

    def test_every_rule_names_a_known_gate(self):
        # m2-c (proposed) names osi-v1, m2-cpp none (cpp7). A proposed rule may describe a gate not
        # yet built (m2-cpp-r2's D3 object); the screen refuses it, and plan refuses a proposed rule
        for path in sorted((ROOT / "selection").glob("*/rule.json")):
            rule = json.loads(path.read_text())
            with self.subTest(str(path.relative_to(ROOT))):
                if isinstance(rule.get("license_gate"), str) or rule.get("status") != "proposed":
                    self.assertIn(rule.get("license_gate", "cpp7"), O.GATES)
                else:
                    with self.assertRaises(SystemExit):
                        O.gate(rule)

    def test_cpp7_check_is_m2_license_scan(self):
        cases = {case: {name: text} for case, (name, text, _, _) in RECOVERED.items()}
        cases.update({"mit": {"LICENSE": TEXT["MIT"]}, "dual": {"LICENSE": DUAL, "LICENSE-MIT": TEXT["MIT"]},
                      "notice_only": {"NOTICE": "Copyright 2026 Example.\n"},
                      "apple_notice": {"LICENSE.txt": APACHE, "NOTICE.txt": NOTICE_APPLE}})
        allowed = set(RULE["candidates"]["licenses"].values())
        for case, files in cases.items():
            with self.subTest(case), tempfile.TemporaryDirectory() as d:
                write(d, files)
                texts = sorted(files)
                bad = L.scan(d, texts, allowed)
                result, why, record = O.check(RULE, d, texts)
                self.assertIsNone(record)
                if bad:
                    self.assertEqual((result, why), ("license_scan_failed", bad))
                elif not [t for t in texts if L.counts_as_license(d, t)]:
                    self.assertEqual((result, why), ("no_license_text", []))
                else:
                    self.assertEqual((result, why), (None, []))

class DataTest(unittest.TestCase):
    """The SPDX data is the pinned list's, and the shared constants agree with it."""

    def test_source_is_the_pin(self):
        pins = IMPORT.pins()
        src = O.DATA["source"]
        self.assertEqual(src["tag"], pins["SPDX_LICENSE_LIST_TAG"])
        self.assertEqual(src["commit"], pins["SPDX_LICENSE_LIST_COMMIT"])
        self.assertEqual(src["archive_sha256"], pins["SPDX_LICENSE_LIST_SHA256"])
        self.assertEqual(src["repository"], pins["SPDX_LICENSE_LIST_REPO"])
        self.assertEqual("v" + src["license_list_version"], pins["SPDX_LICENSE_LIST_TAG"])
        self.assertRegex(pins["SPDX_LICENSE_LIST_COMMIT"], r"^[0-9a-f]{40}$")
        self.assertIn(pins["SPDX_LICENSE_LIST_TAG"], pins["SPDX_LICENSE_LIST_URL"])
        raw = (ROOT / "build" / "m2_licenses" / "spdx-osi-v1.json").read_text(encoding="utf-8")
        self.assertEqual(raw, IMPORT.dump(json.loads(raw)))  # the generator's own serialisation

    def test_the_list_is_osi_only_with_the_owner_decisions(self):
        for ident in ("MIT", "Apache-2.0", "GPL-2.0-only", "GPL-3.0-or-later", "LGPL-2.1-only", "AGPL-3.0-only",
                      "MPL-2.0", "EPL-2.0", "GPL-2.0", "LGPL-2.1"):
            self.assertIn(ident, O.OSI)
        for ident in ("CC0-1.0", "CC-BY-4.0", "CC-BY-SA-4.0", "CC-BY-NC-4.0", "SSPL-1.0", "BUSL-1.1",
                      "Elastic-2.0", "PolyForm-Noncommercial-1.0.0", "BSD-4-Clause", "WTFPL", "JSON"):
            self.assertNotIn(ident, O.OSI)
        for ident in ("LLVM-exception", "Swift-exception", "Classpath-exception-2.0", "GCC-exception-3.1"):
            self.assertIn(ident, O.EXCEPTIONS)
        self.assertLessEqual(O.PERMISSIVE, O.OSI)
        for ident in ("GPL-3.0-only", "LGPL-2.1-only", "AGPL-3.0-only", "MPL-2.0", "EPL-2.0", "CDDL-1.0",
                      "EUPL-1.2", "OSL-3.0", "MS-RL"):
            self.assertNotIn(ident, O.PERMISSIVE)

    def test_github_keys(self):
        ids = set(O.GITHUB_OSI_LICENSES.values()) - {"NOASSERTION"}
        self.assertLessEqual(ids, O.OSI)
        self.assertEqual(O.GITHUB_OSI_LICENSES["other"], "NOASSERTION")
        self.assertFalse(set(O.GITHUB_OSI_LICENSES) & set(O.GITHUB_NOT_OSI))
        spdx = {"bsd-3-clause-clear": "BSD-3-Clause-Clear", "bsd-4-clause": "BSD-4-Clause", "cc-by-4.0": "CC-BY-4.0",
                "cc-by-sa-4.0": "CC-BY-SA-4.0", "cc0-1.0": "CC0-1.0", "gfdl-1.3": "GFDL-1.3", "odbl-1.0": "ODbL-1.0",
                "vim": "Vim", "wtfpl": "WTFPL"}
        self.assertEqual(sorted(spdx), sorted(O.GITHUB_NOT_OSI))
        self.assertFalse(set(spdx.values()) & O.OSI)
        # a rule's map is GitHub key -> the spdx_id the search API returns (enumerate_created.py)
        for key, ident in O.GITHUB_OSI_LICENSES.items():
            self.assertEqual(key, key.lower())
            self.assertRegex(ident, r"^[A-Za-z0-9.+-]+$")

    def test_generator_refuses_an_unpinned_archive_and_is_deterministic(self):
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:gz") as t:
            def add(name, obj):
                data = (obj if isinstance(obj, str) else json.dumps(obj)).encode()
                info = tarfile.TarInfo("license-list-data-3.29.0/" + name)
                info.size = len(data)
                t.addfile(info, io.BytesIO(data))
            add("json/licenses.json", {"licenseListVersion": "3.29.0", "licenses": [
                {"licenseId": "MIT", "isOsiApproved": True}, {"licenseId": "CC0-1.0", "isOsiApproved": False}]})
            add("json/details/MIT.json", {"name": "MIT License", "standardLicenseTemplate": "MIT text"})
            add("json/exceptions.json", {"exceptions": [{"licenseExceptionId": "LLVM-exception"}]})
            add("json/exceptions/LLVM-exception.json", {"name": "LLVM Exception", "licenseExceptionTemplate": "x"})
            add("website/equivalentwords.txt", "licence,license\n")
        data = buf.getvalue()
        pin = {"SPDX_LICENSE_LIST_REPO": "r", "SPDX_LICENSE_LIST_TAG": "v3.29.0", "SPDX_LICENSE_LIST_COMMIT": "c",
               "SPDX_LICENSE_LIST_SHA256": hashlib.sha256(data).hexdigest()}
        obj = IMPORT.build(data, pin)
        self.assertEqual(sorted(obj["licenses"]), ["MIT"])
        self.assertEqual(obj["equivalent_words"], [["licence", "license"]])
        self.assertEqual(IMPORT.dump(obj), IMPORT.dump(IMPORT.build(data, pin)))
        with self.assertRaises(SystemExit):
            IMPORT.build(data + b"\0", pin)
        with self.assertRaises(SystemExit):
            IMPORT.build(data, {**pin, "SPDX_LICENSE_LIST_TAG": "v3.30"})
        self.assertTrue(gzip.decompress(data))


class ScreenTest(unittest.TestCase):
    """The screen under a rule that names osi-v1 (build/m2_qualify.py)."""

    def setUp(self):
        qt = load(ROOT / "ci" / "test_m2_qualify.py", "test_m2_qualify_for_osi")
        self.qt, self.mq = qt, qt.mq
        self.tmp = tempfile.TemporaryDirectory()
        self.base = Path(self.tmp.name) / "server"
        self.env = qt.mock_env(FB_GIT_BASE="file://" + str(self.base), FB_GIT_PROTOCOL="file", FB_RETRY_SLEEP="0")
        self.env.__enter__()

    def tearDown(self):
        self.env.__exit__(None, None, None)
        self.tmp.cleanup()

    def screen(self, rule, name, files, **kw):
        head = self.qt.make_repo(self.base, name, files)
        out = Path(self.tmp.name) / "out"
        return self.mq.screen(rule, self.qt.cand(0, name, head, **kw), str(out / name),
                              str(Path(self.tmp.name) / "work"), str(out / f"{name}-tree"))

    def test_osi_v1_screens_copyleft_and_records_it(self):
        files = {"main.cpp": self.qt.MAIN, "LICENSE.TXT": LLVM, "third_party/lib/COPYING": GPL3}
        v = self.screen(OSI_RULE, "copyleft", files, lic="NOASSERTION")
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["license_record"]["copyleft"], ["GPL-3.0-only", "GPL-3.0-or-later"])
        self.assertEqual(v["license_record"]["expressions"]["LICENSE.TXT"], ["Apache-2.0 WITH LLVM-exception"])
        # the same tree under r1's rule: CPP-7's verdict, and no record
        v = self.screen(RULE, "copyleft-r1", files)
        self.assertEqual((v["result"], v["why"]), ("license_scan_failed", ["LICENSE.TXT:nonpermissive-GPL",
                                                                           "third_party/lib/COPYING:nonpermissive-AGPL,GPL,LGPL"]))
        self.assertNotIn("license_record", v)

    def test_a_licence_text_in_an_attribution_file_counts_as_licence_text(self):
        # #278 review: a complete GPL text only in COPYRIGHT passed the scan, then the screen said
        # no_license_text, because the final check knew only CPP-7's ten templates
        v = self.screen(OSI_RULE, "copyright-gpl", {"main.cpp": self.qt.MAIN, "COPYRIGHT": GPL3}, lic="GPL-3.0")
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["license_record"]["expressions"], {"COPYRIGHT": ["(GPL-3.0-only | GPL-3.0-or-later)"]})
        v = self.screen(OSI_RULE, "notice-mpl", {"main.cpp": self.qt.MAIN, "NOTICE": lic("MPL-2.0")}, lic="MPL-2.0")
        self.assertEqual(v["result"], "screened", v)
        # a NOTICE of attribution lines alone is still no licence text
        v = self.screen(OSI_RULE, "notice-only", {"main.cpp": self.qt.MAIN, "NOTICE": NOTICE_APPLE.split("The Example Project licenses")[0]})
        self.assertEqual(v["result"], "no_license_text", v)

    def test_a_licence_name_without_a_licence_text_is_no_licence_text(self):
        # #286 review: an SPDX line, a statement or an exception alone passed as the tree's licence
        for case, files in (("spdx_line", {"LICENSE": "SPDX-License-Identifier: MIT\n"}),
                            ("statement", {"LICENSE": DUAL}),
                            ("exception", {"LICENSE": exc("LLVM-exception")}),
                            ("two_pointers", {"LICENSE": DUAL, "COPYING": "SPDX-License-Identifier: GPL-3.0-only\n"})):
            with self.subTest(case):
                v = self.screen(OSI_RULE, "ptr-" + case.replace("_", "-"), {"main.cpp": self.qt.MAIN, **files})
                self.assertEqual(v["result"], "no_license_text", v)
        # a pointer file beside the texts it points to passes
        v = self.screen(OSI_RULE, "ptr-dual", {"main.cpp": self.qt.MAIN, "LICENSE": DUAL,
                                               "LICENSE-MIT": TEXT["MIT"], "LICENSE-APACHE": APACHE})
        self.assertEqual(v["result"], "screened", v)

    def test_osi_v1_failures(self):
        v = self.screen(OSI_RULE, "cc0", {"main.cpp": self.qt.MAIN, "LICENSE": TEXT["MIT"]}, lic="CC0-1.0")
        self.assertEqual(v["result"], "license_not_osi")
        self.assertEqual(self.screen(RULE, "cc0-r1", {"main.cpp": self.qt.MAIN}, lic="CC0-1.0")["result"],
                         "license_not_permissive")
        v = self.screen(OSI_RULE, "sspl", {"main.cpp": self.qt.MAIN, "LICENSE": TEXT["MIT"],
                                           "vendor/db/LICENSE": "Server Side Public License\n"})
        self.assertEqual((v["result"], v["why"]), ("license_scan_failed", ["vendor/db/LICENSE:not_osi-SSPL"]))
        self.assertEqual(v["license_record"]["ids"], ["MIT"])
        v = self.screen(OSI_RULE, "bare", {"main.cpp": self.qt.MAIN, "NOTICE": "Copyright 2026 Example.\n"})
        self.assertEqual(v["result"], "no_license_text")


class WorkflowTest(unittest.TestCase):
    def test_ci_runs_this_suite(self):
        wf = (ROOT / ".github" / "workflows" / "test.yml").read_text()
        self.assertIn("ci.test_m2_license_osi", wf)

    def test_the_gate_needs_python_3_11(self):
        r = subprocess.run([sys.executable, "-c", "import sys; print(sys.version_info >= (3, 11))"],
                           capture_output=True, text=True)
        self.assertEqual(r.stdout.strip(), "True")


if __name__ == "__main__":
    unittest.main()
