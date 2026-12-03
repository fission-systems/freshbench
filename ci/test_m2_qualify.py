"""m2-cpp candidate enumeration and qualification (docs/rfc-m2-corpus.md, CPP-1 to CPP-7).

Everything runs offline: GitHub is a stub (enumeration), the repositories are local git
repositories served over file:// (root commits, clone, main, licence scan), and the image and
freshbench are stub programs (builds, the O0 count, .rela.text, strip verification).
"""
import importlib.util
import json
import os
import stat
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RULE = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


mq = load(ROOT / "build" / "m2_qualify.py", "m2_qualify")
en = load(ROOT / "selection" / "enumerate_created.py", "enumerate_created")

GIT_ID = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false",
          "-c", "init.defaultBranch=main"]


def git(cwd, *args, date=None):
    env = dict(os.environ)
    if date:
        env.update(GIT_AUTHOR_DATE=date, GIT_COMMITTER_DATE=date)
    r = subprocess.run(["git", *GIT_ID, *args], cwd=cwd, env=env, capture_output=True, text=True)
    if r.returncode:
        raise AssertionError(r.stderr)
    return r.stdout.strip()


def make_repo(base, name, files, date="2026-02-01T00:00:00+00:00", extra_root_date=None):
    """A repository `owner/<name>` under `base` with one commit of `files`; with
    `extra_root_date`, a second, unrelated root merged in (two root commits). Returns the head."""
    d = base / "owner" / name
    d.mkdir(parents=True)
    git(d, "init", "-q")
    git(d, "config", "uploadpack.allowFilter", "true")
    git(d, "config", "uploadpack.allowAnySHA1InWant", "true")
    for rel, text in files.items():
        p = d / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)
    git(d, "add", "-A")
    git(d, "commit", "-q", "-m", "first", date=date)
    if extra_root_date:
        git(d, "checkout", "-q", "--orphan", "other")
        git(d, "rm", "-q", "-rf", ".")
        (d / "imported.txt").write_text("old history\n")
        git(d, "add", "-A")
        git(d, "commit", "-q", "-m", "imported", date=extra_root_date)
        git(d, "checkout", "-q", "main")
        git(d, "merge", "-q", "--allow-unrelated-histories", "-m", "merge", "other", date=date)
    return git(d, "rev-parse", "HEAD")


MIT = "Permission is hereby granted, free of charge, to any person obtaining a copy\n"
GPL = "GNU GENERAL PUBLIC LICENSE Version 3\n"
MAIN = "int main(int argc, char **argv) { return 0; }\n"


def cand(index, name, commit, created="2026-01-15T00:00:00Z", lic="MIT"):
    return {"index": index, "full_name": f"owner/{name}", "hash": f"{index:064x}", "license": lic,
            "stars": 100, "created_at": created, "commit": commit}


class RepoCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.base = Path(self.tmp.name) / "server"
        self.work = Path(self.tmp.name) / "work"
        self.out = Path(self.tmp.name) / "out"
        self.env = mock_env(FB_GIT_BASE="file://" + str(self.base))
        self.env.__enter__()

    def tearDown(self):
        self.env.__exit__(None, None, None)
        self.tmp.cleanup()


class mock_env:
    def __init__(self, **kv):
        self.kv, self.old = kv, {}

    def __enter__(self):
        for k, v in self.kv.items():
            self.old[k] = os.environ.get(k)
            os.environ[k] = v

    def __exit__(self, *a):
        for k, v in self.old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


class RootCommitTest(RepoCase):
    def test_a_root_date_is_compared_in_utc(self):
        cut = RULE["root_commit_on_or_after"]
        # 2026-01-01T08:00+09:00 is 2025-12-31T23:00Z: before the cutoff, whatever its local date
        self.assertEqual(mq.root_verdict([("a", "2026-01-01T08:00:00+09:00")], cut),
                         (False, "2025-12-31T23:00:00Z"))
        self.assertEqual(mq.root_verdict([("a", "2025-12-31T20:00:00-05:00")], cut),
                         (True, "2026-01-01T01:00:00Z"))
        # every root must pass, and no root at all is not a pass
        self.assertFalse(mq.root_verdict([("a", "2026-03-01T00:00:00Z"), ("b", "2024-05-01T00:00:00Z")], cut)[0])
        self.assertEqual(mq.root_verdict([], cut), (False, None))

    def test_the_commit_only_fetch_finds_every_root(self):
        head = make_repo(self.base, "two", {"main.cpp": MAIN, "LICENSE": MIT},
                         extra_root_date="2023-06-01T00:00:00+00:00")
        flt, roots = mq.fetch_roots("owner/two", head, str(self.work))
        self.assertEqual(flt, "tree:0")
        self.assertEqual(len(roots), 2)
        self.assertEqual(sorted(d[:10] for _, d in roots), ["2023-06-01", "2026-02-01"])
        # an imported history is a root before the cutoff: the candidate fails CPP-2
        v = mq.screen(RULE, cand(0, "two", head), str(self.out), str(self.work))
        self.assertEqual(v["result"], "root_commit_before_cutoff")
        self.assertEqual(v["root_commit_at"], "2023-06-01T00:00:00Z")
        self.assertEqual(len(v["root_commits"]), 2)


class ScreenTest(RepoCase):
    def screen(self, name, files, **kw):
        head = make_repo(self.base, name, files)
        return mq.screen(RULE, cand(0, name, head, **kw), str(self.out / name), str(self.work))

    def test_a_clean_tree_is_screened_and_its_licence_texts_kept(self):
        v = self.screen("ok", {"src/main.cpp": MAIN, "LICENSE": MIT, "third_party/x/LICENSE.txt": MIT})
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["license_files"], ["LICENSE", "third_party/x/LICENSE.txt"])
        self.assertEqual(v["root_commit_at"], "2026-02-01T00:00:00Z")
        self.assertTrue((self.out / "ok" / "license" / "third_party" / "x" / "LICENSE.txt").is_file())

    def test_a_copyleft_or_unclassified_text_anywhere_fails_closed(self):
        v = self.screen("gpl", {"main.cpp": MAIN, "LICENSE": MIT, "external/lib/COPYING": GPL})
        self.assertEqual(v["result"], "license_scan_failed")
        self.assertEqual(v["why"], ["external/lib/COPYING:GPL-family"])
        v = self.screen("odd", {"main.cpp": MAIN, "LICENSE": MIT, "deps/y/LICENSE": "all rights reserved\n"})
        self.assertEqual(v["result"], "license_scan_failed")

    def test_no_main_no_licence_text_and_rule_rechecks(self):
        self.assertEqual(self.screen("lib", {"lib.cpp": "int f() { return 1; }\n", "LICENSE": MIT})["result"],
                         "no_main")
        self.assertEqual(self.screen("bare", {"main.cpp": MAIN})["result"], "no_license_text")
        self.assertEqual(self.screen("old", {"main.cpp": MAIN}, created="2025-12-31T23:59:59Z")["result"],
                         "created_before_cutoff")
        self.assertEqual(self.screen("lic", {"main.cpp": MAIN}, lic="GPL-3.0")["result"],
                         "license_not_permissive")
        v = mq.screen(RULE, cand(0, "none", None), str(self.out), str(self.work))
        self.assertEqual(v["result"], "no_head")

    def test_a_pin_the_server_does_not_have_is_a_fetch_failure(self):
        make_repo(self.base, "gone", {"main.cpp": MAIN, "LICENSE": MIT})
        v = mq.screen(RULE, cand(0, "gone", "f" * 40), str(self.out), str(self.work))
        self.assertEqual(v["result"], "root_fetch_failed")

    def test_only_licence_files_are_scanned(self):
        apache = "Apache License\nVersion 2.0, January 2004\n"
        v = self.screen("files", {
            "main.cpp": MAIN, "LICENSE": MIT,
            # a source file whose name starts with "License" is not a licence text
            "src/LicenseManager.cpp": "int check_license() { return 1; }\n",
            "include/license.h": "int check_license();\n",
            "third_party/a/LICENSE-APACHE": apache,
            "LICENSES/MIT.txt": MIT,
            "NOTICE": "This product includes software developed by Example.\n",
        })
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["license_files"], ["LICENSE", "LICENSES/MIT.txt", "NOTICE",
                                              "third_party/a/LICENSE-APACHE"])
        # each of those is read: a copyleft text there fails the candidate
        for n, rel in enumerate(("third_party/a/LICENSE-APACHE", "LICENSES/MIT.txt", "vendor/x/LICENSE.APACHE",
                                 "deps/y/COPYING.LIB", "UNLICENSE.md")):
            with self.subTest(rel=rel):
                v = self.screen(f"gpl{n}", {"main.cpp": MAIN, "LICENSE": MIT, rel: GPL})
                self.assertEqual((v["result"], v["why"]), ("license_scan_failed", [f"{rel}:GPL-family"]))
        # an unclassifiable text under LICENSES/ fails closed too
        v = self.screen("reuse", {"main.cpp": MAIN, "LICENSE": MIT, "LICENSES/Custom.txt": "use it nicely\n"})
        self.assertEqual(v["why"], ["LICENSES/Custom.txt:UNCLASSIFIED"])
        # a NOTICE is an attribution: it fails only when it names a copyleft licence, and alone it
        # is not a licence text
        v = self.screen("notice", {"main.cpp": MAIN, "LICENSE": MIT, "NOTICE": "Parts are under the " + GPL})
        self.assertEqual(v["why"], ["NOTICE:GPL-family"])
        self.assertEqual(self.screen("onlynotice", {"main.cpp": MAIN, "NOTICE": "Copyright Example.\n"})["result"],
                         "no_license_text")

    def test_licence_file_names(self):
        for rel in ("LICENSE", "license", "LICENCE", "COPYING", "UNLICENSE", "NOTICE", "LICENSE.txt",
                    "License.md", "LICENSE.rst", "LICENSE-MIT", "LICENSE.APACHE", "COPYING.LIB",
                    "a/b/LICENSE-MIT.txt", "LICENSES/MIT.txt", "x/LICENSES/Apache-2.0.txt"):
            self.assertTrue(mq.is_license_file(rel), rel)
        for rel in ("LicenseManager.cpp", "license.h", "LICENSE.cpp", "src/licenses.cc", "COPYINGHELPER",
                    "LicenseCheck", "README.md", "LICENSES/check.py", "notice_board.cpp", "LICENSE.hpp"):
            self.assertFalse(mq.is_license_file(rel), rel)


def elf64(sections):
    """A minimal ELF64 little-endian file whose section headers name `sections`."""
    names = b"\0" + b"".join(s.encode() + b"\0" for s in sections + [".shstrtab"])
    shoff = 64 + len(names)
    hdrs = [b"\0" * 64]
    pos = 1
    for s in sections + [".shstrtab"]:
        off = 64 if s == ".shstrtab" else 0
        size = len(names) if s == ".shstrtab" else 0
        hdrs.append(struct.pack("<IIQQQQIIQQ", pos, 1, 0, 0, off, size, 0, 0, 1, 0))
        pos += len(s) + 1
    ident = b"\x7fELF" + bytes([2, 1, 1]) + b"\0" * 9
    eh = ident + struct.pack("<HHIQQQIHHHHHH", 2, 0x3E, 1, 0, 0, shoff, 0, 64, 0, 0, 64,
                             len(hdrs), len(hdrs) - 1)
    return eh + names + b"".join(hdrs)


# Canonical excerpts of each licence (SPDX license-list texts), hard-wrapped as LICENSE files are.
NO_WARRANTY = 'THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR\nIMPLIED.\n'
TEXTS = {
    "MIT": "Permission is hereby granted, free of charge, to any person obtaining a copy\n"
           "of this software and associated documentation files (the \"Software\"), to deal\n"
           "in the Software without restriction, subject to the following conditions:\n\n"
           "The above copyright notice and this permission notice shall be included in all\n"
           "copies or substantial portions of the Software.\n\n" + NO_WARRANTY,
    "MIT-0": "Permission is hereby granted, free of charge, to any person obtaining a copy of this\n"
             "software and associated documentation files (the \"Software\"), to deal in the Software\n"
             "without restriction, including without limitation the rights to use, copy, modify,\n"
             "merge, publish, distribute, sublicense, and/or sell copies of the Software, and to\n"
             "permit persons to whom the Software is furnished to do so.\n\n" + NO_WARRANTY,
    "Apache-2.0": "                                 Apache License\n"
                  "                           Version 2.0, January 2004\n"
                  "                        http://www.apache.org/licenses/\n",
    "BSD-2-Clause": "Redistribution and use in source and binary forms, with or without\n"
                    "modification, are permitted provided that the following conditions are met:\n\n"
                    "1. Redistributions of source code must retain the above copyright notice.\n",
    "BSD-3-Clause": "Redistribution and use in source and binary forms, with or without\n"
                    "modification, are permitted provided that the following conditions are met:\n"
                    "3. Neither the name of the copyright holder nor the names of its\n"
                    "   contributors may be used to endorse or promote products derived from\n"
                    "   this software without specific prior written permission.\n",
    "ISC": "Permission to use, copy, modify, and/or distribute this software for any\n"
           "purpose with or without fee is hereby granted, provided that the above\n"
           "copyright notice and this permission notice appear in all copies.\n\n"
           "THE SOFTWARE IS PROVIDED \"AS IS\" AND THE AUTHOR DISCLAIMS ALL WARRANTIES\n",
    "0BSD": "Permission to use, copy, modify, and/or distribute this software for any\n"
            "purpose with or without fee is hereby granted.\n\n"
            "THE SOFTWARE IS PROVIDED \"AS IS\" AND THE AUTHOR DISCLAIMS ALL WARRANTIES\n",
    "Zlib": "This software is provided 'as-is', without any express or implied\n"
            "warranty.  In no event will the authors be held liable for any damages\n"
            "arising from the use of this software.\n\n"
            "Permission is granted to anyone to use this software for any purpose,\n"
            "including commercial applications, and to alter it and redistribute it\n"
            "freely, subject to the following restrictions:\n\n"
            "1. The origin of this software must not be misrepresented; you must not\n"
            "   claim that you wrote the original software.\n"
            "2. Altered source versions must be plainly marked as such, and must not be\n"
            "   misrepresented as being the original software.\n"
            "3. This notice may not be removed or altered from any source distribution.\n",
    "BSL-1.0": "Boost Software License - Version 1.0 - August 17th, 2003\n\n"
               "Permission is hereby granted, free of charge, to any person or organization\n"
               "obtaining a copy of the software and accompanying documentation covered by\n"
               "this license (the \"Software\") to use, reproduce, display, distribute,\n",
    "Unlicense": "This is free and unencumbered software released into the public domain.\n\n"
                 "Anyone is free to copy, modify, publish, use, compile, sell, or\n"
                 "distribute this software, either in source code form or as a compiled\n",
}


class ClassifyTest(unittest.TestCase):
    TEN = set(RULE["candidates"]["licenses"].values())

    def test_every_permitted_id_is_named_from_its_text(self):
        self.assertEqual(set(TEXTS), self.TEN)
        for spdx, text in TEXTS.items():
            self.assertEqual(mq.classify(text), spdx, spdx)

    def test_near_twins_are_told_apart(self):
        # MIT-0 is MIT without the notice condition, 0BSD is ISC without it
        self.assertEqual((mq.classify(TEXTS["MIT"]), mq.classify(TEXTS["MIT-0"])), ("MIT", "MIT-0"))
        self.assertEqual((mq.classify(TEXTS["ISC"]), mq.classify(TEXTS["0BSD"])), ("ISC", "0BSD"))
        # the advertising clause and the patent sentence are not BSD-3-Clause
        bsd4 = TEXTS["BSD-3-Clause"] + ("3. All advertising materials mentioning features or use of this\n"
                                        "   software must display the following acknowledgement:\n")
        self.assertEqual(mq.classify(bsd4), "BSD-4-Clause")
        clear = TEXTS["BSD-3-Clause"] + ("NO EXPRESS OR IMPLIED LICENSES TO ANY PARTY'S PATENT RIGHTS ARE\n"
                                         "GRANTED BY THIS LICENSE.\n")
        self.assertEqual(mq.classify(clear), "BSD-3-Clause-Clear")

    def test_what_the_pilot_named_inside_the_ten_is_named_the_same(self):
        # the pilot's classifier is unchanged; on texts it names, this one agrees
        for spdx in ("MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Unlicense"):
            self.assertEqual(mq.lang_pilot.classify(TEXTS[spdx]), spdx)
            self.assertEqual(mq.classify(TEXTS[spdx]), spdx)
        # except BSL-1.0, which opens with MIT's grant: the pilot names it MIT (a pass either way)
        self.assertEqual((mq.lang_pilot.classify(TEXTS["BSL-1.0"]), mq.classify(TEXTS["BSL-1.0"])),
                         ("MIT", "BSL-1.0"))
        for text in (GPL, "Mozilla Public License Version 2.0\n"):
            self.assertEqual(mq.classify(text), mq.lang_pilot.classify(text))

    def test_outside_the_ten_fails_closed(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            files = {"LICENSE": TEXTS["Zlib"], "a/LICENSE": TEXTS["0BSD"], "LICENSES/MIT-0.txt": TEXTS["MIT-0"],
                     "LICENSES/CC0-1.0.txt": "Creative Commons Legal Code\n\nCC0 1.0 Universal\n",
                     "b/LICENSE": TEXTS["BSD-3-Clause"] + "All advertising materials mentioning features or "
                                                          "use of this software must display\n",
                     "c/COPYING": GPL}
            for rel, text in files.items():
                (d / rel).parent.mkdir(parents=True, exist_ok=True)
                (d / rel).write_text(text)
            bad = mq.scan_licenses(str(d), sorted(files), self.TEN)
            self.assertEqual(bad, ["LICENSES/CC0-1.0.txt:UNCLASSIFIED", "b/LICENSE:BSD-4-Clause",
                                   "c/COPYING:GPL-family"])


# Operative excerpts of each copyleft family: the licence's own text or its standard notice.
COPYLEFT = {
    "GPL": "                    GNU GENERAL PUBLIC LICENSE\n                       Version 3, 29 June 2007\n\n"
           "                            Preamble\n\n"
           "  The GNU General Public License is a free, copyleft license for\nsoftware and other kinds of works.\n",
    "LGPL": "                  GNU LESSER GENERAL PUBLIC LICENSE\n"
            "   TERMS AND CONDITIONS FOR COPYING, DISTRIBUTION AND MODIFICATION\n",
    "AGPL": "  The GNU Affero General Public License is a free, copyleft license for\nsoftware and other kinds of works,\n",
    "MPL": "This Source Code Form is subject to the terms of the Mozilla Public\n"
           "License, v. 2.0. If a copy of the MPL was not distributed with this\n",
    "EPL": "THE ACCOMPANYING PROGRAM IS PROVIDED UNDER THE TERMS OF THIS ECLIPSE\n"
           "PUBLIC LICENSE (\"AGREEMENT\"). ANY USE, REPRODUCTION OR DISTRIBUTION\n",
    "CDDL": "COMMON DEVELOPMENT AND DISTRIBUTION LICENSE (CDDL)\nVersion 1.0\n",
    "EUPL": "This European Union Public Licence (the 'EUPL') applies to the Work (as defined below)\n",
    "OSL": "This Open Software License (the \"License\") applies to any original work of\nauthorship\n",
}
GPL_NOTICE = ("This program is free software: you can redistribute it and/or modify\n"
              "it under the terms of the GNU General Public License as published by\n"
              "the Free Software Foundation, either version 3 of the License, or\n"
              "(at your option) any later version.\n")


class CopyleftMarkerTest(unittest.TestCase):
    TEN = set(RULE["candidates"]["licenses"].values())

    def scan(self, files):
        with tempfile.TemporaryDirectory() as d:
            for rel, text in files.items():
                (Path(d) / rel).parent.mkdir(parents=True, exist_ok=True)
                (Path(d) / rel).write_text(text)
            return mq.scan_licenses(d, sorted(files), self.TEN)

    def test_a_permissive_text_followed_by_a_copyleft_one_fails(self):
        # the first match names this file MIT; the GPL text after it fails it anyway
        self.assertEqual(mq.classify(TEXTS["MIT"] + "\n" + COPYLEFT["GPL"]), "MIT")
        self.assertEqual(self.scan({"LICENSE": TEXTS["MIT"] + "\n" + COPYLEFT["GPL"]}), ["LICENSE:copyleft-GPL"])
        self.assertEqual(self.scan({"LICENSE": TEXTS["MIT"]}), [])
        self.assertEqual(self.scan({"vendor/x/LICENSE": TEXTS["BSD-3-Clause"] + GPL_NOTICE}),
                         ["vendor/x/LICENSE:copyleft-GPL"])

    def test_every_family_is_found_after_any_permitted_text(self):
        for fam, text in COPYLEFT.items():
            self.assertEqual(mq.copyleft_markers(text), [fam], fam)
            for spdx in ("MIT", "Apache-2.0", "Zlib"):
                with self.subTest(fam=fam, first=spdx):
                    self.assertEqual(self.scan({"LICENSE": TEXTS[spdx] + "\n" + text}),
                                     [f"LICENSE:copyleft-{fam}"])
        self.assertEqual(mq.copyleft_markers(COPYLEFT["MPL"] + GPL_NOTICE), ["GPL", "MPL"])

    def test_a_mention_of_the_gpl_is_not_a_marker(self):
        for spdx, text in TEXTS.items():
            self.assertEqual(mq.copyleft_markers(text), [], spdx)
        mention = (TEXTS["MIT"] + "\nThis license is GPL-compatible; it is compatible with the GNU General\n"
                   "Public License. See https://www.gnu.org/licenses/gpl-faq.html and the\n"
                   "Mozilla Public License FAQ. Unlike the GPL, LGPL, AGPL, MPL, EPL, CDDL, EUPL\n"
                   "and OSL, it has no copyleft.\n")
        self.assertEqual(mq.copyleft_markers(mention), [])
        self.assertEqual(self.scan({"LICENSE": mention}), [])


class ElfTest(unittest.TestCase):
    def test_section_names_are_read(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "a"
            p.write_bytes(elf64([".text", ".rela.text"]))
            self.assertEqual(mq.elf_sections(p), ["", ".text", ".rela.text", ".shstrtab"])
            p.write_bytes(b"#!/bin/sh\n")
            self.assertIsNone(mq.elf_sections(p))


FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, shutil, sys
a = sys.argv[1:]
assert a[:4] == ["run", "--rm", "--network", "none"], a
a = a[4:]
mounts = {}
while a[0] == "-v":
    host, ctr = a[1].split(":")[:2]
    mounts[ctr] = host
    a = a[2:]
image, a = a[0], a[1:]
log = open(os.environ["FAKE_LOG"], "a")
log.write(json.dumps(a) + "\n")
fail = os.environ.get("FAKE_FAIL", "")
if a[:2] == ["timeout", "1800"] and a[2] == "build_project":
    _, _, _, src, comp, cfg, out, arch = a
    d = mounts["/out"] + out[len("/out"):]
    os.makedirs(d + "/bin", exist_ok=True)
    name = os.path.basename(out)
    ok = name != fail
    shutil.copy(os.environ["FAKE_ELF_NORELA" if name == os.environ.get("FAKE_NORELA") else "FAKE_ELF"], d + "/bin/prog")
    json.dump({"compiler": comp, "config": cfg, "arch": arch, "success": ok,
               "binaries": [{"file": "prog"}]}, open(d + "/build.json", "w"))
elif a[0] == "fb_postbuild":
    d = mounts["/out"]
    bad = os.path.basename(d) == os.environ.get("FAKE_STRIPBAD")
    json.dump([{"file": "prog", "problems": ["still has .symtab"] if bad else []}],
              open(d + "/postbuild.json", "w"))
'''

FAKE_FRESHBENCH = r'''#!/usr/bin/env python3
import json, os, sys
assert sys.argv[1:3] == ["pilot", "count"], sys.argv
n = int(os.environ.get("FAKE_ROWS_" + os.path.basename(sys.argv[3]).replace("-", "_"), os.environ["FAKE_ROWS"]))
print(json.dumps({"rows": n, "stats": {"rows": n}}))
'''

IMAGE = "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "a" * 64


class BuildTest(RepoCase):
    def setUp(self):
        super().setUp()
        t = Path(self.tmp.name)
        for name, text in (("docker", FAKE_DOCKER), ("freshbench", FAKE_FRESHBENCH)):
            (t / name).write_text(text)
            (t / name).chmod((t / name).stat().st_mode | stat.S_IEXEC)
        (t / "rela.elf").write_bytes(elf64([".text", ".rela.text"]))
        (t / "norela.elf").write_bytes(elf64([".text"]))
        self.log = t / "docker.log"
        self.head = make_repo(self.base, "p", {"main.cpp": MAIN, "LICENSE": MIT})
        self.env2 = mock_env(FB_DOCKER=str(t / "docker"), FRESHBENCH_BIN=str(t / "freshbench"),
                             FB_IMAGE=IMAGE, FAKE_LOG=str(self.log), FAKE_ELF=str(t / "rela.elf"),
                             FAKE_ELF_NORELA=str(t / "norela.elf"), FAKE_ROWS="80")
        self.env2.__enter__()

    def tearDown(self):
        self.env2.__exit__(None, None, None)
        for k in ("FAKE_FAIL", "FAKE_NORELA", "FAKE_STRIPBAD", "FAKE_ROWS_aarch64_clang_O0"):
            os.environ.pop(k, None)
        super().tearDown()

    def build(self, arch="aarch64"):
        return mq.build(RULE, cand(0, "p", self.head), arch, str(self.out), str(self.work))

    def calls(self):
        return [json.loads(l) for l in self.log.read_text().splitlines()]

    def test_all_six_builds_offline_then_strip_verified(self):
        v = self.build()
        self.assertEqual(v["result"], "qualifies", v)
        self.assertEqual(sorted(v["builds"]), sorted(f"aarch64-{c}-{o}" for c in ("gcc", "clang")
                                                     for o in ("O0", "O2", "Os")))
        self.assertEqual(v["builds"]["aarch64-gcc-O0"]["eligible"], 80)
        builds = [c for c in self.calls() if "build_project" in c]
        # both O0 builds come first, then O2 and Os; every one for the job's architecture
        self.assertEqual([c[5] for c in builds][:2], ["O0", "O0"])
        self.assertTrue(all(c[-1] == "aarch64" for c in builds))
        self.assertEqual(len([c for c in self.calls() if c[0] == "fb_postbuild"]), 6)
        self.assertTrue(all(b["stripped"] for b in v["builds"].values()))
        # x86-64 builds carry M1's unprefixed names
        self.assertIn("gcc-O0", self.build("x86_64")["builds"])

    def test_each_gate_is_the_verdict_it_names(self):
        os.environ["FAKE_ROWS_aarch64_clang_O0"] = "49"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("too_few_functions", "aarch64-clang-O0"))
        # failing the O0 gate builds nothing else
        self.assertFalse([c for c in self.calls() if "build_project" in c and c[5] != "O0"])
        os.environ.pop("FAKE_ROWS_aarch64_clang_O0")
        for env, want in (("FAKE_FAIL", "build_failed"), ("FAKE_NORELA", "no_rela_text"),
                          ("FAKE_STRIPBAD", "strip_failed")):
            os.environ[env] = "aarch64-gcc-Os"
            v = self.build()
            self.assertEqual((v["result"], v["failed_build"]), (want, "aarch64-gcc-Os"), env)
            os.environ.pop(env)

    def test_an_image_not_pinned_by_digest_is_refused(self):
        os.environ["FB_IMAGE"] = "ghcr.io/fission-systems/freshbench-build-lang:latest"
        with self.assertRaises(SystemExit):
            self.build()


def cands(n):
    return {"repos": [cand(i, f"r{i}", "c" * 40) for i in range(n)]}


def verdict(i, result):
    return {"index": i, "repo": f"owner/r{i}", "commit": "c" * 40, "result": result}


class DecideTest(unittest.TestCase):
    rule = {**RULE, "projects": 2}

    def test_the_first_qualifiers_in_hash_order_whatever_finished_first(self):
        c = cands(6)
        vs = {i: verdict(i, r) for i, r in enumerate(["no_main", "qualifies", "build_failed", "qualifies",
                                                      "qualifies"])}
        d = mq.decide(self.rule, c, vs)
        self.assertEqual((d["state"], d["last_index"]), ("complete", 3))
        self.assertEqual([q["index"] for q in d["qualifiers"]], [1, 3])
        # a gap before the second qualifier: index 4 qualifying does not count yet
        del vs[2]
        d = mq.decide(self.rule, c, vs)
        self.assertEqual((d["state"], d["next_start"]), ("needs_more", 2))
        self.assertEqual(mq.window(c, vs, 2, d), [2, 5])

    def test_running_out_states_the_shortfall(self):
        c = cands(3)
        d = mq.decide(self.rule, c, {i: verdict(i, r) for i, r in enumerate(["qualifies", "no_main", "no_main"])})
        self.assertEqual((d["state"], d["shortfall"]), ("exhausted", 1))
        self.assertEqual(mq.window(c, {}, 5, d), [])

    def test_a_screened_candidate_needs_every_architecture(self):
        c = cands(1)
        s = {**verdict(0, "screened"), "hash": "0" * 64, "license": "MIT", "stars": 100,
             "repo_created_at": "2026-01-15T00:00:00Z"}
        b = lambda arch, r: {**s, "arch": arch, "result": r}  # noqa: E731
        self.assertEqual(mq.merge(RULE, c, [s], [b("x86_64", "qualifies")]), {})
        m = mq.merge(RULE, c, [s], [b("x86_64", "qualifies"), b("aarch64", "no_rela_text")])
        self.assertEqual((m[0]["result"], m[0]["failed_arch"]), ("no_rela_text", "aarch64"))
        m = mq.merge(RULE, c, [s], [b("x86_64", "qualifies"), b("aarch64", "qualifies")])
        self.assertEqual(m[0]["result"], "qualifies")
        self.assertEqual(sorted(m[0]["arches"]), ["aarch64", "x86_64"])
        # a verdict that names another repository than the candidate at its index
        with self.assertRaises(SystemExit):
            mq.merge(RULE, c, [{**s, "repo": "owner/else"}], [])

    def test_plan_and_decide_on_disk(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            (d / "rule.json").write_text(json.dumps(self.rule))
            (d / "c.json").write_text(json.dumps(cands(4)))
            run = lambda *a: subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), *a],  # noqa: E731
                                            capture_output=True, text=True)
            p = run("plan", str(d / "rule.json"), str(d / "c.json"), "3")
            self.assertEqual([w["index"] for w in json.loads(p.stdout)], [0, 1, 2])
            for i, r in enumerate(["qualifies", "no_main", "qualifies"]):
                (d / "v" / str(i)).mkdir(parents=True)
                (d / "v" / str(i) / "screen.json").write_text(json.dumps(verdict(i, r)))
            p = run("decide", str(d / "rule.json"), str(d / "c.json"), str(d / "v"), "--out", str(d / "o"))
            self.assertEqual(p.returncode, 0, p.stderr)
            dec = json.loads((d / "o" / "decision.json").read_text())
            self.assertEqual((dec["state"], dec["verdicts"]), ("complete", 3))
            self.assertEqual(len((d / "o" / "qualification.jsonl").read_text().splitlines()), 3)
            # the corpus is decided: no further window
            p = run("plan", str(d / "rule.json"), str(d / "c.json"), "3", "--prior",
                    str(d / "o" / "qualification.jsonl"))
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("complete", p.stderr)


def item(name, created="2026-02-01T00:00:00Z", lic="MIT", stars=100, size=10):
    return {"full_name": name, "stargazers_count": stars, "license": {"spdx_id": lic},
            "created_at": created, "pushed_at": "2026-11-01T00:00:00Z", "size": size,
            "default_branch": "main", "language": "C++", "html_url": f"https://github.com/{name}",
            "fork": False, "archived": False, "is_template": False}


class EnumerateTest(unittest.TestCase):
    def test_the_window_exclusions_order_and_pins(self):
        items = {"mit": [item("a/keep1"), item("b/keep2"), item("c/old", created="2025-12-31T23:59:59Z"),
                         item("d/sqlite-port"), item("buserror/simavr"), item("e/huge", size=204801)],
                 "apache-2.0": [item("f/keep3", lic="Apache-2.0"), item("a/keep1")]}
        seen = []

        def search(q, page):
            seen.append(q)
            lic = q.split("license:")[1]
            got = items.get(lic, [])
            return {"total_count": len(got), "items": got if page == 1 else [], "incomplete_results": False}

        def lookup(names):
            return {n: (None if n == "b/keep2" else {"defaultBranchRef": {"name": "main", "target": {
                "oid": "1" * 40, "committedDate": "2026-11-01T00:00:00Z"}}}) for n in names}

        final, excluded, log, counts = en.build(RULE, search, lookup, str(ROOT / "selection" / "m1" / "m1.json"),
                                                "2026-12-04T00:00:00Z")
        self.assertIn('language:"C++" stars:50..3000 created:>=2026-01-01 fork:false archived:false '
                      'template:false size:<=204800 license:mit', seen)
        self.assertEqual(len({q.split("license:")[1] for q in seen}), 10)
        self.assertEqual([r["full_name"] for r in final],
                         sorted(["a/keep1", "b/keep2", "f/keep3"], key=en.selection_hash))
        self.assertEqual([r["index"] for r in final], [0, 1, 2])
        why = {e["full_name"]: (e["stage"], e["reason"]) for e in excluded}
        self.assertEqual(why["c/old"], ("rule", "created:2025-12-31T23:59:59Z"))
        self.assertEqual(why["e/huge"], ("rule", "size:204801KB"))
        self.assertEqual(why["d/sqlite-port"], ("exclude.py", "name:sqlite"))
        self.assertEqual(why["buserror/simavr"], ("m1", "m1"))
        self.assertEqual(counts, {"search_unique": 7, "after_rule": 5, "after_exclude_py": 4, "after_m1": 3,
                                  "pinned": 2, "no_default_branch": 1})
        self.assertIsNone(next(r for r in final if r["full_name"] == "b/keep2")["commit"])
        self.assertEqual(en.selection_hash("A/B"), en.selection_hash("a/b"))


class WorkflowTest(unittest.TestCase):
    """The structure of qualify-m2-cpp.yml that the rule depends on (PyYAML, as test.yml installs)."""

    def setUp(self):
        import yaml
        self.wf = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-cpp.yml").read_text())
        self.jobs = self.wf["jobs"]

    def test_manual_only_and_one_window_at_a_time(self):
        self.assertEqual(list(self.wf[True]), ["workflow_dispatch"])  # `on:` parses as True
        self.assertEqual(self.wf["concurrency"]["cancel-in-progress"], False)

    def test_plan_refuses_an_unpinned_image_and_a_running_sweep(self):
        run = self.jobs["plan"]["steps"][-1]["run"]
        self.assertIn("freshbench-build-lang@sha256:[0-9a-f]{64}", run)
        for wf in ("sweep.yml", "evaluate.yml"):
            self.assertIn(wf, run)
        self.assertIn("-gt 30", run)  # max_parallel below the 40-job cap
        self.assertIn("-gt 128", run)  # two arches: at most 256 build jobs, one matrix

    def test_every_step_runs_the_qualification_driver(self):
        text = (ROOT / ".github" / "workflows" / "qualify-m2-cpp.yml").read_text()
        for cmd in ("plan", "screen", "passed", "build", "decide"):
            self.assertIn(f"build/m2_qualify.py {cmd} ", text)
        self.assertEqual(self.jobs["build"]["strategy"]["matrix"]["arch"],
                         "${{ fromJSON(needs.plan.outputs.arches) }}")
        # decide runs after failed or skipped builds too: a crash leaves no verdict, never a gap
        self.assertIn("!cancelled()", self.jobs["decide"]["if"])


if __name__ == "__main__":
    unittest.main()
