"""m2-swift qualification (docs/rfc-m2-swift.md, sections 4 and 5; build/m2_swift.py).

Offline, like ci/test_m2_qualify.py: the repositories (the candidate and its dependencies) are local
git repositories served over file://, and the image is a stub program that stands in for
swift_build, swift_analyze and fb_postbuild. The in-image programs themselves run only in the image
(image-swift.yml's smoke); the parts of them that need no toolchain are tested here.
"""
import importlib.util
import json
import os
import re
import stat
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RULE = json.loads((ROOT / "selection" / "m2-swift" / "rule.json").read_text())
FIX = ROOT / "ci" / "fixtures" / "m2_licenses"


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sys.path.insert(0, str(ROOT / "build"))
ms = load(ROOT / "build" / "m2_swift.py", "m2_swift")
mq = ms.mq  # the build/m2_qualify.py m2_swift runs on
en = load(ROOT / "selection" / "enumerate_created.py", "enumerate_created")
# the open snapshot fixture and the osi-v1 licence texts of the shared driver's tests
top = load(ROOT / "ci" / "test_m2_qualify_open.py", "swift_test_m2_qualify_open")
tos = top.tos
# the rule as the driver applies it: checked, with the large-repository budgets in place (#289)
ERULE = mq.effective_rule(mq.check_rule(json.loads(json.dumps(RULE))))
# an open rule small enough to plan and decide on disk: the shared tests' strata, licences and
# snapshot, with m2-swift's qualification keys
SWIFT_KEYS = ("arches", "runners", "compilers", "configs", "toolchain", "swiftpm", "min_tools_version",
              "onone_min_project_functions", "max_rows_per_project_build", "require_rela_text",
              "apple_only_modules", "max_infrastructure_attempts", "budget_s", "container",
              "max_build_output_bytes", "max_build_output_files", "max_dependencies")
OPEN = {**json.loads(json.dumps(top.RULE)), **{k: json.loads(json.dumps(RULE[k])) for k in SWIFT_KEYS}}

GIT_ID = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false",
          "-c", "init.defaultBranch=main"]
MIT = (FIX / "MIT.txt").read_text()
GPL = "GNU GENERAL PUBLIC LICENSE Version 3\n"
MANIFEST = "// swift-tools-version:5.9\nimport PackageDescription\nlet package = Package(name: \"p\")\n"
MAIN = "print(\"hi\")\n"


def git(cwd, *args, date=None):
    env = dict(os.environ)
    if date:
        env.update(GIT_AUTHOR_DATE=date, GIT_COMMITTER_DATE=date)
    r = subprocess.run(["git", *GIT_ID, *args], cwd=cwd, env=env, capture_output=True, text=True)
    if r.returncode:
        raise AssertionError(r.stderr)
    return r.stdout.strip()


def make_repo(base, name, files, date="2026-02-01T00:00:00+00:00"):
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
    return git(d, "rev-parse", "HEAD")


def cand(index, name, commit, created="2026-01-15T00:00:00Z", lic="MIT"):
    return {"index": index, "full_name": f"owner/{name}", "hash": f"{index:064x}", "license": lic,
            "stars": 100, "created_at": created, "commit": commit}


def resolved(pins, version=2):
    if version == 1:
        return json.dumps({"object": {"pins": [{"package": p["identity"], "repositoryURL": p["location"],
                                                "state": {"revision": p["revision"], "version": "1.0.0"}}
                                               for p in pins]}, "version": 1})
    return json.dumps({"pins": [{"identity": p["identity"], "kind": p.get("kind", "remoteSourceControl"),
                                 "location": p["location"], "state": {"revision": p["revision"], "version": "1.0.0"}}
                                for p in pins], "version": version})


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


class ManifestTest(unittest.TestCase):
    def test_the_manifest_swiftpm_would_read(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            self.assertIsNone(ms.manifest_file(str(d), "6.4.4"))
            (d / "Package@swift-5.9.swift").write_text(MANIFEST)
            self.assertIsNone(ms.manifest_file(str(d), "6.4.4"))  # SwiftPM needs Package.swift too
            (d / "Package.swift").write_text(MANIFEST)
            self.assertEqual(ms.manifest_file(str(d), "6.4.4"), "Package@swift-5.9.swift")
            (d / "Package@swift-6.swift").write_text(MANIFEST)
            (d / "Package@swift-6.4.4.swift").write_text(MANIFEST)
            (d / "Package@swift-6.5.swift").write_text(MANIFEST)  # newer than the toolchain: never
            self.assertEqual(ms.manifest_file(str(d), "6.4.4"), "Package@swift-6.4.4.swift")
            self.assertEqual(ms.manifest_file(str(d), "6.4.3"), "Package@swift-6.swift")
            os.remove(d / "Package.swift")
            os.symlink("Package@swift-6.swift", d / "Package.swift")  # a link is not a manifest here
            self.assertIsNone(ms.manifest_file(str(d), "6.4.4"))

    def test_tools_version_lines(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "Package.swift"
            for text, want in (("// swift-tools-version:5.9\n", (5, 9, 0)),
                               ("// swift-tools-version: 6.0.3\n", (6, 0, 3)),
                               ("\ufeff\n\n//Swift-Tools-Version:6\n", (6, 0, 0)),
                               ("// swift-tools-version:5.7; (experimentalFeatures)\n", (5, 7, 0)),
                               ("import PackageDescription\n// swift-tools-version:5.9\n", None),
                               ("", None)):
                p.write_text(text)
                self.assertEqual(ms.tools_version(str(p)), want, text)
            self.assertIsNone(ms.tools_version(str(Path(d) / "missing.swift")))

    def test_package_resolved_formats(self):
        rev = "a" * 40
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "Package.resolved"
            self.assertEqual(ms.resolved_pins(d), (None, None))
            for v in (1, 2, 3):
                p.write_text(resolved([{"identity": "dep", "location": "https://example.invalid/dep.git", "revision": rev}], v))
                pins, why = ms.resolved_pins(d)
                self.assertIsNone(why)
                self.assertEqual([(x["identity"], x["kind"], x["revision"]) for x in pins],
                                 [("dep", "remoteSourceControl", rev)], v)
            # format 1 has no identity: SwiftPM's is the URL's last component, lowercased, without .git
            # (its "package" field is the manifest name, which SwiftPM does not use as the identity)
            p.write_text(json.dumps({"object": {"pins": [{"package": "Swift-Dep", "repositoryURL": "https://example.invalid/o/Swift-Dep.git",
                                                          "state": {"revision": rev}}]}, "version": 1}))
            self.assertEqual(ms.resolved_pins(d)[0][0]["identity"], "swift-dep")
            self.assertEqual(ms.url_identity("git@example.invalid:o/x.git"), "x")
            # a checkout keeps the URL's own spelling, which by-name target dependencies resolve
            # against; a location that does not spell the identity falls back to the identity
            self.assertEqual(ms.mirror_name({"identity": "yams", "location": "https://example.invalid/jpsim/Yams.git"}), "Yams")
            self.assertEqual(ms.mirror_name({"identity": "yams", "location": "https://example.invalid/jpsim/Other"}), "yams")
            self.assertEqual(ms.mirror_name({"identity": "x", "location": "https://example.invalid/o/x y"}), "x")
            for bad in ("{", "[]", json.dumps({"version": 9, "pins": []}), json.dumps({"version": 2, "pins": [1]})):
                p.write_text(bad)
                self.assertIsNotNone(ms.resolved_pins(d)[1], bad)
            p.unlink()
            os.symlink("/etc/hosts", p)
            self.assertEqual(ms.resolved_pins(d), (None, "not a regular file"))

    def test_executables_and_remote_dependencies_of_a_dumped_manifest(self):
        pkg = {"products": [{"name": "cli", "type": {"executable": None}}, {"name": "Lib", "type": {"library": ["automatic"]}},
                            {"name": "../evil", "type": {"executable": None}}],
               "targets": [{"name": "tool", "type": "executable"}, {"name": "Lib", "type": "regular"},
                           {"name": "cli", "type": "executable"}, {"name": "Macros", "type": "macro"}],
               "dependencies": [{"sourceControl": [{"identity": "a", "location": {"remote": [{"urlString": "u"}]}}]},
                                {"fileSystem": [{"identity": "b", "path": "/x"}]},
                                {"registry": [{"identity": "c.d"}]}]}
        self.assertEqual(ms.executables(pkg), (["cli", "tool"], ["../evil"]))
        self.assertEqual(ms.remote_dependencies(pkg), 2)
        self.assertEqual(ms.executables({}), ([], []))

    def test_missing_modules_are_names_only(self):
        log = "x\nerror: no such module 'UIKit'\nerror: no such module 'a b'\nerror: no such module 'Glibc'\n"
        self.assertEqual(ms.missing_modules(log), ["Glibc", "UIKit"])
        # SwiftPM colours its diagnostics even when its output is a file (measured with 6.4.4)
        coloured = ("/work/pkg/Sources/A/a.swift:1:8: \x1b[1;31merror: \x1b[1;39mno such module 'AppKit'\x1b[0;0m\n"
                    "\x1b[1m/work/pkg/Sources/C/b.c:31:10: \x1b[0m\x1b[0;1;31mfatal error: \x1b[0m\x1b[1m'xlocale.h' file not found\x1b[0m\n")
        self.assertEqual(ms.missing_modules(coloured), ["AppKit"])
        self.assertEqual(ms.missing_headers(coloured), ["xlocale.h"])


class RepoCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.base = Path(self.tmp.name) / "server"
        self.work = Path(self.tmp.name) / "work"
        self.out = Path(self.tmp.name) / "out"
        self.env = mock_env(FB_GIT_BASE="file://" + str(self.base), FB_GIT_PROTOCOL="file", FB_RETRY_SLEEP="0")
        self.env.__enter__()

    def tearDown(self):
        self.env.__exit__(None, None, None)
        self.tmp.cleanup()


class ScreenTest(RepoCase):
    def screen(self, name, files, rule=ERULE, **kw):
        head = make_repo(self.base, name, files)
        return ms.screen(rule, cand(0, name, head, **kw), str(self.out / name / "lic"), str(self.work / name),
                         str(self.out / name / "tree"))

    def dep(self, name, files=None):
        head = make_repo(self.base, name, files or {"Sources/D/d.swift": "public let d = 1\n", "LICENSE": MIT})
        return {"identity": name, "location": f"file://{self.base}/owner/{name}", "revision": head}

    def test_a_package_and_its_dependency_are_screened_kept_and_packed(self):
        dep = self.dep("dep")
        v = self.screen("ok", {"Package.swift": MANIFEST, "Sources/app/main.swift": "import Foundation\n" + MAIN,
                               "Sources/ui/View.swift": "#if canImport(SwiftUI)\nimport SwiftUI\n#endif\n",
                               "LICENSE": MIT, "Package.resolved": resolved([dep])})
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["manifest_file"], v["tools_version"], v["package_resolved"]), ("Package.swift", "5.9.0", True))
        self.assertEqual(v["sources"], {"swift": 3})  # Package.swift is Swift too
        self.assertEqual(v["apple_imports"], {"SwiftUI": {"files": 1, "guarded_files": 1}})
        # osi-v1 on the package (its record) and on every fetched dependency (#289's shared gate,
        # over the screened tree's deps/, the checkouts SwiftPM is mirrored to)
        self.assertEqual(v["license_record"]["ids"], ["MIT"])
        rec = v["dependency_license_record"]
        self.assertEqual(rec["dependencies"]["dep"]["dir"], "deps/000/dep")
        self.assertEqual(rec["dependencies"]["dep"]["files"], ["deps/000/dep/LICENSE"])
        self.assertEqual((rec["copyleft"], rec["copyleft_dependencies"]), ([], []))
        self.assertNotIn("dependency_license_files", v)  # the pre-osi-v1 record, superseded
        self.assertTrue((self.out / "ok" / "lic" / "package" / "LICENSE").is_file())
        self.assertTrue((self.out / "ok" / "lic" / "dependencies" / "000" / "dep" / "LICENSE").is_file())
        dest = self.work / "unpacked"
        self.assertTrue(mq.unpack_tree(str(self.out / "ok" / "tree" / "src.tar.gz"), v["tree_sha256"], str(dest)))
        self.assertEqual(json.loads((dest / "deps.json").read_text()),
                         [{"identity": "dep", "location": dep["location"], "dir": "000/dep"}])
        self.assertEqual(git(dest / "deps" / "000" / "dep", "rev-parse", "HEAD"), dep["revision"])
        self.assertTrue((dest / "src" / "Package.swift").is_file())

    def test_no_cutoff_but_the_dates_are_recorded(self):
        # the candidate scope of 2026-12-21: neither the creation date nor the root commit gates
        v = self.screen("old", {"Package.swift": MANIFEST, "LICENSE": MIT}, created="2015-06-01T00:00:00Z")
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["repo_created_at"], v["root_commit_at"]), ("2015-06-01T00:00:00Z", "2026-02-01T00:00:00Z"))
        # a rule that keeps a cutoff still applies it (the shared screen's rule keys)
        cut = json.loads(json.dumps(ERULE))
        cut["candidates"]["created_on_or_after"] = "2026-01-01T00:00:00Z"
        v = self.screen("old-cut", {"Package.swift": MANIFEST, "LICENSE": MIT}, rule=cut, created="2015-06-01T00:00:00Z")
        self.assertEqual(v["result"], "created_before_cutoff")
        cut = {**ERULE, "root_commit_on_or_after": "2026-03-01T00:00:00Z"}
        self.assertEqual(self.screen("root-cut", {"Package.swift": MANIFEST, "LICENSE": MIT}, rule=cut)["result"],
                         "root_commit_before_cutoff")

    def test_each_screen_gate_is_the_verdict_it_names(self):
        base = {"Sources/app/main.swift": MAIN, "LICENSE": MIT}
        self.assertEqual(self.screen("nopkg", base)["result"], "no_package_swift")
        for n, line in (("old", "// swift-tools-version:3.1\n"), ("new", "// swift-tools-version:6.5\n"),
                        ("none", "import PackageDescription\n")):
            v = self.screen(n, {**base, "Package.swift": line})
            self.assertEqual(v["result"], "swift_tools_version_unsupported", n)
        self.assertEqual(self.screen("lowest", {**base, "Package.swift": "// swift-tools-version:4.0\n"})["result"], "screened")
        self.assertEqual(self.screen("highest", {**base, "Package.swift": "// swift-tools-version:6.4.4\n"})["result"], "screened")
        pkg = {**base, "Package.swift": MANIFEST}
        reg = {"identity": "a.b", "kind": "registry", "location": "a.b", "revision": "a" * 40}
        self.assertEqual(self.screen("reg", {**pkg, "Package.resolved": resolved([reg])})["result"],
                         "unsupported_dependency_kind")
        https = {"identity": "x", "location": "https://example.invalid/x.git", "revision": "a" * 40}
        self.assertEqual(self.screen("https", {**pkg, "Package.resolved": resolved([https])})["result"],
                         "unsupported_dependency_url")  # the tests' only protocol is file
        scp = {"identity": "x", "location": "git@example.invalid:x/x.git", "revision": "a" * 40}
        self.assertEqual(self.screen("scp", {**pkg, "Package.resolved": resolved([scp])})["result"],
                         "unsupported_dependency_url")
        norev = {"identity": "x", "location": f"file://{self.base}/owner/x", "revision": "1.0.0"}
        self.assertEqual(self.screen("norev", {**pkg, "Package.resolved": resolved([norev])})["result"],
                         "bad_package_resolved")
        self.assertEqual(self.screen("badres", {**pkg, "Package.resolved": "{"})["result"], "bad_package_resolved")
        # a dependency is checked out under its identity (SwiftPM names a mirror by its last path
        # component), so an identity that is not a plain directory name is refused
        for n, ident in enumerate(("..", "a/b", "Up", "")):
            odd = {"identity": ident, "location": f"file://{self.base}/owner/x", "revision": "a" * 40}
            v = self.screen(f"odd{n}", {**pkg, "Package.resolved": resolved([odd])})
            self.assertEqual(v["result"], "bad_package_resolved", ident)
        dep = self.dep("d1")
        # one identity pinned twice would be one dependency to the licence gate: refused, never merged
        v = self.screen("twice", {**pkg, "Package.resolved": resolved([dep, dep])})
        self.assertEqual((v["result"], v["why"]), ("bad_package_resolved", "identity d1 pinned twice"))
        self.assertEqual(self.screen("many", {**pkg, "Package.resolved": resolved([dep])},
                                     rule={**ERULE, "max_dependencies": 0})["result"], "too_many_dependencies")
        self.assertEqual(self.screen("bare", {"Package.swift": MANIFEST})["result"], "no_license_text")
        # the repository's licence: every OSI id and `other` (osi-v1), so copyleft is a candidate
        self.assertEqual(self.screen("gpl", pkg, lic="GPL-3.0")["result"], "screened")
        self.assertEqual(self.screen("cc0", pkg, lic="CC0-1.0")["result"], "license_not_osi")

    def test_only_the_osi_v1_gate(self):
        # m2-swift's dependency gate is #289's osi-v1 one; a rule under another gate is refused, never
        # screened with a gate that does not hold its dependencies
        cpp7 = {k: v for k, v in ERULE.items() if k != "license_gate"}
        with self.assertRaises(SystemExit):
            self.screen("cpp7", {"Package.swift": MANIFEST, "LICENSE": MIT}, rule=cpp7)

    def test_every_dependency_is_held_to_osi_v1(self):
        # copyleft passes and is recorded (M2-D24: its source ships with the corpus)
        gpl = self.dep("gpldep", {"Sources/D/d.swift": "public let d = 1\n", "COPYING": tos.GPL3})
        v = self.screen("gpl", {"Package.swift": MANIFEST, "LICENSE": MIT, "Package.resolved": resolved([gpl])})
        self.assertEqual(v["result"], "screened", v)
        rec = v["dependency_license_record"]
        self.assertEqual((rec["copyleft"], rec["copyleft_dependencies"]), (["GPL-3.0-only", "GPL-3.0-or-later"], ["gpldep"]))
        # a dependency licence outside OSI fails, with the dependency and the file named
        sspl = self.dep("sspldep", {"Sources/D/d.swift": "public let d = 1\n",
                                    "LICENSE": "Server Side Public License\nVERSION 1, OCTOBER 16, 2018\n"})
        v = self.screen("sspl", {"Package.swift": MANIFEST, "LICENSE": MIT, "Package.resolved": resolved([sspl])})
        self.assertEqual((v["result"], v["why"]), ("dependency_license_failed", ["sspldep:deps/000/sspldep/LICENSE:not_osi-SSPL"]))
        self.assertEqual(mq.kind(v["result"]), "candidate")
        self.assertIn("dependency_license_record", v)
        # a dependency without a licence text
        none = self.dep("nolicdep", {"Sources/D/d.swift": "public let d = 1\n"})
        v = self.screen("nolic", {"Package.swift": MANIFEST, "LICENSE": MIT, "Package.resolved": resolved([gpl, none])})
        self.assertEqual((v["result"], v["why"]), ("dependency_license_missing", ["nolicdep"]))
        # the package's own gate comes first: a package without a licence text is its own verdict
        v = self.screen("both", {"Package.swift": MANIFEST, "Package.resolved": resolved([none])})
        self.assertEqual(v["result"], "no_license_text")

    def test_a_dependency_fetch_over_the_screen_budget_is_the_candidates(self):
        # M2-D23: an open rule's candidate that used up the screen budget gets a verdict, here while
        # its dependencies are fetched; a fetch that fails inside the budget stays infrastructure
        dep = self.dep("slowdep")
        real = ms.fetch_dependency

        def slow(url, rev, dest, deadline):
            deadline.end = 0  # the budget runs out during this fetch
            raise subprocess.TimeoutExpired("budget", 0)
        ms.fetch_dependency = slow
        try:
            v = self.screen("slow", {"Package.swift": MANIFEST, "LICENSE": MIT, "Package.resolved": resolved([dep])})
        finally:
            ms.fetch_dependency = real
        self.assertEqual((v["result"], mq.kind(v["result"]), v["budget"], v["stage"]),
                         ("budget_exceeded", "candidate", "screen", "dependency_fetch"))

    def test_a_dependency_with_submodules_is_its_own_verdict(self):
        sub = self.dep("subdep", {"Sources/D/d.swift": "public let d = 1\n", "LICENSE": MIT,
                                  ".gitmodules": '[submodule "x"]\n\tpath = x\n\turl = https://example.invalid/x\n'})
        v = self.screen("sub", {"Package.swift": MANIFEST, "LICENSE": MIT, "Package.resolved": resolved([sub])})
        self.assertEqual((v["result"], mq.kind(v["result"])), ("unsupported_dependency_submodules", "candidate"))

    def test_a_dependency_that_cannot_be_fetched_is_infrastructure(self):
        gone = {"identity": "gone", "location": f"file://{self.base}/owner/gone", "revision": "f" * 40}
        v = self.screen("gone", {"Package.swift": MANIFEST, "LICENSE": MIT, "Package.resolved": resolved([gone])})
        self.assertEqual((v["result"], mq.kind(v["result"])), ("clone_failed", "infrastructure"))
        self.assertTrue(v["why"].startswith("dependency gone:"))

    def test_swift_verdicts_are_the_candidates(self):
        for r in ms.SWIFT_VERDICTS:
            self.assertEqual(mq.kind(r), "candidate", r)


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
    eh = ident + struct.pack("<HHIQQQIHHHHHH", 2, 0xB7, 1, 0, 0, shoff, 0, 64, 0, 0, 64, len(hdrs), len(hdrs) - 1)
    return eh + names + b"".join(hdrs)


FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, shutil, sys, time
a = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps(a) + "\n")
if a[:2] == ["rm", "-f"]:
    sys.exit(0)
assert a[:2] == ["run", "--rm"], a
a = a[2:]
mounts, i = {}, 0
while a[i].startswith("-"):
    if a[i] == "-v":
        host, ctr = a[i + 1].split(":")[:2]
        mounts[ctr] = host
    i += 2
image, a = a[i], a[i + 1:]
if a[0] == "timeout":  # every step but the strip (build/m2_qualify.py's) runs under timeout
    a = a[2:]
out = mounts["/out"]
name = os.path.basename(out)
env = os.environ.get
if name == env("FAKE_SLEEP"):
    time.sleep(30)
if name == env("FAKE_RC"):
    sys.exit(int(env("FAKE_RC_CODE", "125")))
if a[:2] == ["swift_build", "manifest"]:
    assert os.path.isfile(mounts["/src"] + "/src/Package.swift")
    if env("FAKE_MANIFEST_FAIL"):
        sys.exit(1)
    pkg = json.loads(env("FAKE_PKG") or json.dumps({"products": [{"name": "app", "type": {"executable": None}}],
                                                    "targets": [{"name": "app", "type": "executable"}],
                                                    "dependencies": []}))
    json.dump(pkg, open(out + "/package.json", "w"))
    json.dump({"ok": True, "tools_version": "5.9.0"}, open(out + "/manifest.json", "w"))
elif a[:2] == ["swift_build", "build"]:
    names = a[4].split(",")
    assert a[5] == "--"
    if name == env("FAKE_FAIL"):
        print("x.swift:1:8: \x1b[1;31merror: \x1b[1;39mno such module '%s'\x1b[0;0m" % env("FAKE_MISSING", "Glibcx"))
        if env("FAKE_OUTDATED"):  # as SwiftPM 6.4.4 reports a pin the resolved file lacks (measured)
            print("\x1b[1;31merror: \x1b[0man out-of-date resolved file was detected at /work/pkg/Package.resolved, "
                  "which is not allowed when automatic dependency resolution is disabled")
        if env("FAKE_BINARY"):  # as SwiftPM 6.4.4 reports an artifact it cannot download (measured)
            print("\x1b[1;31merror: \x1b[0mfailed downloading 'https://example.invalid/a.zip' which is required by "
                  "binary target '%s': Could not resolve host: example.invalid" % env("FAKE_BINARY"))
        json.dump({"success": False, "binaries": []}, open(out + "/build.json", "w"))
        sys.exit(1)
    os.makedirs(out + "/bin")
    for n in names:
        shutil.copy(env("FAKE_ELF_NORELA") if name == env("FAKE_NORELA") else env("FAKE_ELF"), out + "/bin/" + n)
    json.dump({"success": True, "binaries": [{"file": n} for n in names], "args": a[6:]}, open(out + "/build.json", "w"))
elif a[0] == "swift_analyze":
    assert a[1:] == ["/out", "/work/pkg"], a
    b = name[len("analyze-"):]
    if b == env("FAKE_ANALYZE_FAIL"):
        sys.exit(1)
    rows = int(env("FAKE_ROWS_" + b.replace("-", "_"), env("FAKE_ROWS", "80")))
    rep = []
    for f in sorted(os.listdir(out + "/bin")):
        if b == env("FAKE_ANALYZE_ERROR"):
            rep.append({"file": f, "error": "ELFError: bad"})
            continue
        dw = None if b == env("FAKE_NODWARF") else {"project_functions": rows, "project_kinds": {"other_swift": rows},
                                                    "versions": {"4": 1}}
        rep.append({"file": f, "dwarf": dw, "relocations": {"rela_text": 3}, "linkage": {"swift_runtime": "dynamic"}})
    json.dump(rep, open(out + "/analysis.json", "w"))
elif a[0] == "fb_postbuild":
    b = name[len("strip-"):]
    os.makedirs(out + "/stripped", exist_ok=True)
    for f in os.listdir(out + "/bin"):
        shutil.copy(out + "/bin/" + f, out + "/stripped/" + f)
    json.dump([{"file": f, "problems": ["still has .symtab"] if b == env("FAKE_STRIPBAD") else []}
               for f in os.listdir(out + "/bin")], open(out + "/postbuild.json", "w"))
else:
    sys.exit("unknown command %r" % a)
'''

IMAGE = "ghcr.io/fission-systems/freshbench-build-swift@sha256:" + "a" * 64


class BuildBase(RepoCase):
    def setUp(self):
        super().setUp()
        t = Path(self.tmp.name)
        (t / "docker").write_text(FAKE_DOCKER)
        (t / "docker").chmod(0o755)
        (t / "rela.elf").write_bytes(elf64([".text", ".rela.text"]))
        (t / "norela.elf").write_bytes(elf64([".text"]))
        self.log = t / "docker.log"
        self.tree, self.sha = self.make_tree(t, {"Package.swift": MANIFEST})
        self.env2 = mock_env(FB_DOCKER=str(t / "docker"), FB_IMAGE=IMAGE, FAKE_LOG=str(self.log),
                             FAKE_ELF=str(t / "rela.elf"), FAKE_ELF_NORELA=str(t / "norela.elf"))
        self.env2.__enter__()
        self.host = ms.host_arch
        ms.host_arch = lambda: "aarch64"

    def make_tree(self, t, files, name="tree"):
        src = t / f"{name}-src"
        for rel, text in files.items():
            (src / "src" / rel).parent.mkdir(parents=True, exist_ok=True)
            (src / "src" / rel).write_text(text)
        (src / "deps.json").write_text("[]")
        tree = t / name / "src.tar.gz"
        return tree, mq.pack_tree(str(src), str(tree))

    def tearDown(self):
        ms.host_arch = self.host
        self.env2.__exit__(None, None, None)
        for k in list(os.environ):
            if k.startswith("FAKE_"):
                os.environ.pop(k, None)
        super().tearDown()

    def build(self, arch="aarch64", rule=ERULE, tree=None, sha=None):
        self.n = getattr(self, "n", 0) + 1
        out, work = self.out / f"job{self.n}", self.work / f"job{self.n}"
        return ms.build(rule, cand(0, "p", "c" * 40), arch, str(out), str(work), str(tree or self.tree), sha or self.sha)

    def calls(self):
        return [json.loads(l) for l in self.log.read_text().splitlines()]


class BuildTest(BuildBase):
    def test_every_configuration_offline_confined_with_the_rules_flags(self):
        v = self.build()
        self.assertEqual(v["result"], "qualifies", v)
        self.assertEqual(list(v["builds"]), [f"aarch64-swiftc-{c}" for c in ("Onone", "O", "Osize")])
        self.assertEqual(v["manifest"]["executables"], ["app"])
        self.assertEqual(v["builds"]["aarch64-swiftc-Onone"]["analysis"]["project_functions"], 80)
        runs = [c for c in self.calls() if c[0] == "run"]
        for c in runs:
            j = " ".join(c)
            for flag in ("--network none", "--cap-drop ALL", "--security-opt no-new-privileges",
                         f"--user {os.getuid()}:{os.getgid()}", "--pids-limit 4096", "--memory 12g", IMAGE):
                self.assertIn(flag, j)
        builds = [c for c in runs if "swift_build" in c and "build" in c[c.index("swift_build") + 1:][:1]]
        self.assertEqual(len(builds), 3)
        for c, cfg in zip(builds, ("Onone", "O", "Osize")):
            args = c[c.index("--") + 1:]
            self.assertEqual(args, ms.build_args(RULE, cfg))
            self.assertEqual(args[:2], ["-c", "release"])
            self.assertIn("--emit-relocs", args)
            self.assertIn(f"-{cfg}", args)
        # the tree is mounted read-only; each build writes only its own fresh /out
        self.assertTrue(all(any(m.endswith(":/src:ro") for m in c) for c in builds))
        self.assertEqual(len([c for c in runs if "fb_postbuild" in c]), 3)
        self.assertEqual(len([c for c in runs if "swift_analyze" in c]), 3)

    def test_the_architecture_is_native_and_the_image_pinned(self):
        with self.assertRaises(SystemExit):
            self.build(arch="x86_64")  # this host is aarch64: no emulation
        with self.assertRaises(SystemExit):
            self.build(arch="armv7")
        os.environ["FB_IMAGE"] = "swift:6.4.4-noble"
        with self.assertRaises(SystemExit):
            self.build()
        os.environ["FB_IMAGE"] = IMAGE
        self.assertEqual(self.build(sha="0" * 64)["result"], "tree_missing")

    def test_the_manifest_gates(self):
        os.environ["FAKE_MANIFEST_FAIL"] = "1"
        self.assertEqual(self.build()["result"], "manifest_failed")
        del os.environ["FAKE_MANIFEST_FAIL"]
        os.environ["FAKE_PKG"] = json.dumps({"products": [{"name": "L", "type": {"library": ["automatic"]}}],
                                             "targets": [{"name": "L", "type": "regular"}]})
        self.assertEqual(self.build()["result"], "no_executable_product")
        remote = {"products": [], "targets": [{"name": "app", "type": "executable"}],
                  "dependencies": [{"sourceControl": [{"identity": "a", "location": {"remote": [{"urlString": "u"}]}}]}]}
        os.environ["FAKE_PKG"] = json.dumps(remote)
        v = self.build()
        self.assertEqual((v["result"], v["manifest"]["remote_dependencies"]), ("no_package_resolved", 1))
        t = Path(self.tmp.name)
        tree, sha = self.make_tree(t, {"Package.swift": MANIFEST, "Package.resolved": "{}"}, name="withres")
        self.assertEqual(self.build(tree=tree, sha=sha)["result"], "qualifies")
        self.assertEqual(self.build(tree=tree, sha=sha)["manifest"]["remote_dependencies"], 1)

    def test_each_build_gate_is_the_verdict_it_names(self):
        for env, val, want in (("FAKE_FAIL", "aarch64-swiftc-O", "build_failed"),
                               ("FAKE_NORELA", "aarch64-swiftc-Osize", "no_rela_text"),
                               ("FAKE_NODWARF", "aarch64-swiftc-O", "no_dwarf"),
                               ("FAKE_ANALYZE_ERROR", "aarch64-swiftc-Osize", "analysis_failed"),
                               ("FAKE_STRIPBAD", "aarch64-swiftc-Osize", "strip_failed"),
                               ("FAKE_ANALYZE_FAIL", "aarch64-swiftc-O", "count_failed"),
                               ("FAKE_RC", "aarch64-swiftc-Onone", "docker_error")):
            os.environ[env] = val
            v = self.build()
            self.assertEqual((v["result"], v["failed_build"]), (want, val), env)
            os.environ.pop(env)
        self.assertEqual(mq.kind("count_failed"), "infrastructure")
        os.environ.update(FAKE_FAIL="aarch64-swiftc-Onone", FAKE_MISSING="UIKit")
        self.log.write_text("")
        v = self.build()
        self.assertEqual((v["result"], v["missing_modules"]), ("apple_only_framework", ["UIKit"]))
        self.assertFalse([c for c in self.calls() if "-O" in c and "swift_build" in c])  # stopped at -Onone
        os.environ["FAKE_MISSING"] = "Glibcx"
        v = self.build()
        self.assertEqual((v["result"], v["missing_modules"]), ("build_failed", ["Glibcx"]))
        # a prebuilt artifact in the package graph is never built from source: its own verdict
        os.environ["FAKE_BINARY"] = "Sparkle"
        v = self.build()
        self.assertEqual((v["result"], v["binary_targets"]), ("binary_target", ["Sparkle"]))
        self.assertEqual(mq.kind("binary_target"), "candidate")
        os.environ.pop("FAKE_BINARY")
        os.environ["FAKE_OUTDATED"] = "1"
        self.assertEqual(self.build()["result"], "package_resolved_out_of_date")
        os.environ.pop("FAKE_OUTDATED")
        # a build that exits 1 without a record is the candidate's failure, not docker's
        os.environ.pop("FAKE_FAIL")
        os.environ.update(FAKE_RC="aarch64-swiftc-Onone", FAKE_RC_CODE="1")
        self.assertEqual(self.build()["result"], "build_failed")

    def test_the_onone_minimum_is_inclusive_and_read_at_onone_only(self):
        os.environ["FAKE_ROWS"] = str(RULE["onone_min_project_functions"])
        os.environ["FAKE_ROWS_aarch64_swiftc_O"] = "0"
        self.assertEqual(self.build()["result"], "qualifies")
        os.environ["FAKE_ROWS"] = str(RULE["onone_min_project_functions"] - 1)
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("too_few_functions", "aarch64-swiftc-Onone"))

    def test_a_build_over_budget_is_killed_and_is_the_candidates(self):
        rule = json.loads(json.dumps(RULE))
        rule["budget_s"]["build"] = -118  # the outer timeout is budget + 120 s: 2 s
        os.environ["FAKE_SLEEP"] = "aarch64-swiftc-Onone"
        v = self.build(rule=rule)
        self.assertEqual((v["result"], v["failed_build"]), ("build_timeout", "aarch64-swiftc-Onone"))
        self.assertIn(["rm", "-f"], [c[:2] for c in self.calls()])

    def test_the_build_job_fits_its_timeout(self):
        # the budgets the driver applies: the large-repository ones (M2-D23) when the rule has them
        import yaml
        wf = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-swift.yml").read_text())
        self.assertIn("large_repository_budgets", RULE)
        for rule in (ERULE, RULE):
            b = rule["budget_s"]
            n = len(rule["compilers"]) * len(rule["configs"])
            worst = (b["manifest"] + 120) + n * (b["build"] + 120) + n * (b["count"] + 120) + n * b["strip"] \
                + b["pack"] + b["build_job_overhead"]
            self.assertLessEqual(worst, wf["jobs"]["build"]["timeout-minutes"] * 60)
            self.assertLessEqual(mq.screen_job_seconds(rule), wf["jobs"]["screen"]["timeout-minutes"] * 60)
        for job in wf["jobs"].values():
            self.assertLessEqual(job.get("timeout-minutes", 360), 360)  # a hosted job's 6 hours
        pack = next(s for s in wf["jobs"]["build"]["steps"] if s.get("name") == "pack")["run"]
        self.assertIn(f"timeout {ERULE['budget_s']['pack']}", pack)
        self.assertIn("snap", pack)


def cands(n):
    return {"repos": [cand(i, f"r{i}", "c" * 40) for i in range(n)]}


def write_screen(d, c, result, run="7", **extra):
    p = Path(d) / f"screen-{c['index']}"
    p.mkdir(parents=True)
    rec = {**mq.base_record(c), "result": result, "run": {"run_id": run}}
    rec.update(extra)
    (p / "screen.json").write_text(json.dumps(rec))


def write_build(d, c, arch, result, run="7", **extra):
    p = Path(d) / f"build-{c['index']}-{arch}"
    p.mkdir(parents=True)
    (p / "verdict.json").write_text(json.dumps({**mq.base_record(c), "arch": arch,
                                                "result": result, "run": {"run_id": run}, **extra}))


class DecideTest(unittest.TestCase):
    """Plan and decide of the open rule: the shared driver's popularity bands (#289)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.snap = Path(self.tmp.name) / "snap"
        top.write_snapshot(self.snap, OPEN)
        self.rule = mq.effective_rule(mq.check_rule(json.loads(json.dumps(OPEN))))
        self.cands = mq.load_candidates(str(self.snap), self.rule)

    def tearDown(self):
        self.tmp.cleanup()

    def first(self, band, n):
        return [r for r in self.cands["repos"] if r["band"] == band][:n]

    def test_measurements_are_kept_in_the_attempts_and_the_record(self):
        c0, c1, c2 = self.first("50-499", 3)
        with tempfile.TemporaryDirectory() as d:
            write_screen(d, c0, "no_package_swift", sources={"swift": 3})
            write_screen(d, c1, "screened", tree_sha256="ab", tools_version="6.0.0", dependencies=[],
                         apple_imports={"UIKit": {"files": 1, "guarded_files": 0}},
                         dependency_license_record={"dependencies": {}, "copyleft": [], "copyleft_dependencies": []})
            write_build(d, c1, "x86_64", "apple_only_framework", missing_modules=["UIKit"],
                        manifest={"executables": ["app"]})
            write_build(d, c1, "aarch64", "apple_only_framework", missing_modules=["UIKit"],
                        manifest={"executables": ["app"]})
            win = {c0["index"], c1["index"], c2["index"]}
            allv, dec = ms.decide_run(self.rule, self.cands, d, win, {}, "7")
        r0, r1 = allv[c0["index"]], allv[c1["index"]]
        self.assertEqual((r0["result"], r0["sources"], r0["band"]), ("no_package_swift", {"swift": 3}, "50-499"))
        self.assertEqual((r1["result"], r1["final"], r1["tools_version"]), ("apple_only_framework", True, "6.0.0"))
        self.assertEqual(r1["dependency_license_record"]["copyleft"], [])
        a = r1["attempts"][0]
        self.assertEqual(a["arches"]["aarch64"]["missing_modules"], ["UIKit"])
        self.assertEqual(a["arches"]["x86_64"]["manifest"], {"executables": ["app"]})
        self.assertEqual(dec["unfinished"], [c2["index"]])
        # the decision is the shared one, per band
        self.assertEqual(dec["state"], "needs_more")
        self.assertEqual((dec["bands"]["50-499"]["next_start"], dec["bands"]["50-499"]["next_index"]), (2, c2["index"]))

    def test_the_shared_decision_and_swifts_records_agree(self):
        # the Swift decide is the shared one with Swift's measurements added: the same verdicts, the
        # same decision
        c0, c1 = self.first("500-4999", 2)
        with tempfile.TemporaryDirectory() as d:
            write_screen(d, c0, "screened", tree_sha256="ab", tools_version="5.9.0")
            for arch in self.rule["arches"]:
                write_build(d, c0, arch, "qualifies", manifest={"executables": ["app"]})
            write_screen(d, c1, "dependency_license_missing", why=["x"])
            win = {c0["index"], c1["index"]}
            allv, dec = ms.decide_run(self.rule, self.cands, d, win, {}, "7")
            sv, sd = mq.decide_run(self.rule, self.cands, d, win, {}, "7")
        self.assertEqual(dec, sd)
        for i in win:
            self.assertEqual({k: allv[i][k] for k in sv[i] if k != "attempts"}, {k: v for k, v in sv[i].items() if k != "attempts"})
        self.assertEqual(allv[c0["index"]]["tools_version"], "5.9.0")
        self.assertNotIn("tools_version", sv[c0["index"]])
        self.assertEqual((allv[c1["index"]]["result"], allv[c1["index"]]["final"]), ("dependency_license_missing", True))

    def test_plan_and_decide_on_disk_with_the_snapshot_directory(self):
        d = Path(self.tmp.name)
        (d / "rule.json").write_text(json.dumps({**OPEN, "status": "proposed"}))

        def run(*a, rid="7"):
            return subprocess.run([sys.executable, str(ROOT / "build" / "m2_swift.py"), *a],
                                  capture_output=True, text=True, env=dict(os.environ, GITHUB_RUN_ID=rid))

        p = run("plan", str(d / "rule.json"), str(self.snap), "3")
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("proposed", p.stderr)  # a proposed rule never opens a window
        (d / "rule.json").write_text(json.dumps(OPEN))
        p = run("plan", str(d / "rule.json"), str(self.snap), "3")
        self.assertEqual(p.returncode, 0, p.stderr)
        w = json.loads(p.stdout)
        self.assertEqual([x["band"] for x in w], ["50-499", "500-4999", ">=5000"])
        (d / "w.json").write_text(p.stdout)
        c0, c1 = (self.cands["repos"][x["index"]] for x in w[:2])
        write_screen(d / "v", c0, "no_package_swift")
        write_screen(d / "v", c1, "screened", tree_sha256="ab")
        for arch in OPEN["arches"]:
            write_build(d / "v", c1, arch, "qualifies")
        p = run("passed", str(d / "v"))
        self.assertEqual(json.loads(p.stdout), [c1["index"]])
        p = run("decide", str(d / "rule.json"), str(self.snap), str(d / "v"), "--out", str(d / "o"),
                "--window", str(d / "w.json"))
        self.assertEqual(p.returncode, 0, p.stderr)
        dec = json.loads((d / "o" / "decision.json").read_text())
        self.assertEqual((dec["state"], dec["unfinished"]), ("needs_more", [w[2]["index"]]))
        self.assertEqual(dec["bands"]["500-4999"]["qualifiers"], 1)
        lines = [json.loads(l) for l in (d / "o" / "qualification.jsonl").read_text().splitlines()]
        self.assertTrue(all("band" in l and "band_index" in l for l in lines))
        # a plain candidate list is not the open rule's snapshot: refused before any window
        (d / "c.json").write_text(json.dumps(cands(2)))
        p = run("plan", str(d / "rule.json"), str(d / "c.json"), "2")
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("not an open snapshot", p.stderr)

    def test_every_step_reads_the_audited_snapshot_and_its_pinned_prefix(self):
        # screen, build and decide load the candidates as plan does (load_candidates with the rule):
        # a candidate past its band's pinned prefix is refused before anything is fetched
        d = Path(self.tmp.name)
        (d / "rule.json").write_text(json.dumps(OPEN))
        past = next(r for r in self.cands["repos"] if r["band_index"] >= self.cands["prefix"][r["band"]])
        for cmd in (["screen", str(d / "rule.json"), str(self.snap), str(past["index"]), str(d / "s"), str(d / "t")],
                    ["build", str(d / "rule.json"), str(self.snap), str(past["index"]), "x86_64", str(d / "b"),
                     str(d / "t" / "src.tar.gz"), str(d / "s" / "screen.json")]):
            p = subprocess.run([sys.executable, str(ROOT / "build" / "m2_swift.py"), *cmd], capture_output=True, text=True)
            self.assertNotEqual(p.returncode, 0, cmd[0])
            self.assertIn("pinned prefix", p.stderr, cmd[0])
        # a snapshot whose files do not match the rule's is refused (audit_open, fail closed)
        bad = {**OPEN, "corpus": "m2-other"}
        (d / "bad.json").write_text(json.dumps(bad))
        p = subprocess.run([sys.executable, str(ROOT / "build" / "m2_swift.py"), "screen", str(d / "bad.json"),
                            str(self.snap), "0", str(d / "s2")], capture_output=True, text=True)
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("is not m2-other's snapshot", p.stderr)


class RuleTest(unittest.TestCase):
    def test_the_rule_is_proposed_and_complete(self):
        self.assertEqual((RULE["corpus"], RULE["status"], RULE["decided"]), ("m2-swift", "proposed", None))
        self.assertEqual(RULE["language"], "Swift")
        self.assertEqual(RULE["candidates"]["github_language"], "Swift")
        self.assertEqual(RULE["arches"], ["x86_64", "aarch64"])
        self.assertEqual(set(RULE["runners"]), set(RULE["arches"]))
        self.assertEqual(RULE["configs"][0], "Onone")  # the minimum is read on the first build
        self.assertEqual(set(RULE["swiftpm"]["per_config"]), set(RULE["configs"]))
        self.assertEqual(RULE["compilers"], ["swiftc"])
        self.assertIs(RULE["swiftpm"]["static_swift_stdlib"], False)
        self.assertNotIn("--static-swift-stdlib", ms.build_args(RULE, "O"))
        lo = ms.version(RULE["min_tools_version"].split("."))
        hi = ms.version(RULE["toolchain"]["swift"].split("."))
        self.assertLess(lo, hi)
        self.assertEqual(RULE["apple_only_modules"], sorted(set(RULE["apple_only_modules"]), key=str.lower))
        for m in ("Foundation", "Dispatch", "Glibc", "XCTest", "FoundationNetworking"):
            self.assertNotIn(m, RULE["apple_only_modules"])  # these exist on Linux
        self.assertTrue(isinstance(RULE["onone_min_project_functions"], int) and RULE["onone_min_project_functions"] > 0)
        self.assertEqual(RULE["max_rows_per_project_build"], 150)

    def test_the_toolchain_pin_is_one_digest_everywhere(self):
        t = RULE["toolchain"]
        self.assertRegex(t["base_image"], r"^swift:6\.4\.4-noble@sha256:[0-9a-f]{64}$")
        self.assertEqual(t["tag"], f"swift-{t['swift']}-RELEASE")
        docker = (ROOT / "build" / "Dockerfile.swift").read_text()
        self.assertIn(f"ARG BASE={t['base_image']}\n", docker)
        for digest in t["base_image_platforms"].values():
            self.assertRegex(digest, r"^sha256:[0-9a-f]{64}$")

    def test_the_candidate_scope_of_2026_12_21(self):
        # owner, second set (docs/rfc-m2-corpus.md 8.0, M2-D22): no cutoff, no star cap, every OSI
        # licence and other, 2 GiB, star bands
        c = RULE["candidates"]
        self.assertNotIn("created_on_or_after", c)
        self.assertNotIn("root_commit_on_or_after", RULE)
        self.assertEqual((c["stars"], c["max_size_kb"], RULE["license_gate"]), ([50, None], 2097152, "osi-v1"))
        self.assertEqual(len(c["licenses"]), 39)
        self.assertEqual(c["licenses"]["other"], "NOASSERTION")
        self.assertIn("gpl-3.0", c["licenses"])
        self.assertNotIn("cc0-1.0", c["licenses"])  # not OSI-approved
        s = RULE["popularity_strata"]
        self.assertEqual([b["stars"] for b in s["bands"]], [[50, 499], [500, 4999], [5000, None]])
        en.check_strata(RULE)
        self.assertEqual(s["share"]["per_band"], {'50-499': 10, '500-4999': 10, '>=5000': 10})
        self.assertEqual(s["pin_prefix"]["per_band"], {k: s["pin_prefix"]["multiple"] * v
                                                       for k, v in s["share"]["per_band"].items()})
        self.assertEqual(RULE["strata"]["reference_build"], {'config': 'Onone', 'arch': 'x86_64', 'compiler': 'swiftc'})
        self.assertIn("not decided", RULE["strata"]["status"])

    def test_the_committed_snapshot_is_the_rules_window(self):
        # the open rule: no cutoff, OSI licences and other, star bands, a pinned prefix per band
        sel = str(ROOT / "selection" / "m2-swift")
        self.assertEqual(en.audit_open(RULE, sel), [])
        head, rows = en.load_open(sel)
        self.assertEqual(head["corpus"], "m2-swift")
        self.assertEqual(RULE["snapshot"]["files"], {k: v["sha256"] for k, v in head["files"].items()})
        self.assertEqual((RULE["snapshot"]["taken"], RULE["snapshot"]["candidates"]), (head["snapshot"], head["count"]))
        self.assertTrue(all(r["language"] == "Swift" for r in rows["candidates.jsonl.gz"]))
        self.assertEqual(head["counts"]["incomplete_results"], 0)
        # a slice whose pages held fewer results than its total_count is recorded, never hidden
        leaves = [q for q in rows["queries.jsonl.gz"] if q.get("leaf")]
        self.assertEqual(head["counts"]["search_shortfall"], sum(q["shortfall"] for q in leaves))
        self.assertFalse(os.path.exists(os.path.join(sel, "qualification.jsonl")))  # no verdict yet
        # and as every step of the driver loads them (#289): checked, effective, audited, prefixed
        rule, cands = mq.rule_and_candidates(str(ROOT / "selection" / "m2-swift" / "rule.json"), sel)
        self.assertEqual(rule["budget_s"], RULE["large_repository_budgets"]["budget_s"])
        self.assertEqual(len(cands["repos"]), RULE["snapshot"]["candidates"])
        self.assertEqual(cands["prefix"], RULE["popularity_strata"]["pin_prefix"]["per_band"])


class WorkflowTest(unittest.TestCase):
    def setUp(self):
        import yaml
        self.text = (ROOT / ".github" / "workflows" / "qualify-m2-swift.yml").read_text()
        self.wf = yaml.safe_load(self.text)
        self.jobs = self.wf["jobs"]

    def test_manual_only_one_window_at_a_time(self):
        self.assertEqual(list(self.wf[True]), ["workflow_dispatch"])
        # the one lock of every qualify-m2-* workflow (#289; ci/test_m2_qualify_open.py checks the
        # plan guard over all of them)
        self.assertEqual(self.wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})
        self.assertEqual(self.wf["permissions"], {"contents": "read"})

    def test_every_step_reads_the_snapshot_directory(self):
        # the open snapshot (header and compressed files), audited by load_candidates in every step
        self.assertEqual(self.wf["env"]["SNAPSHOT"], "selection/m2-swift")
        self.assertNotIn("CANDIDATES", self.text)
        for cmd in ("plan", "screen", "build", "decide"):
            self.assertRegex(self.text, rf'build/m2_swift\.py {cmd} "\$RULE" "\$SNAPSHOT"')

    def test_plan_refuses_unpinned_images_a_running_sweep_and_uncommitted_results(self):
        run = self.jobs["plan"]["steps"][-1]["run"]
        self.assertIn("freshbench-build-swift@sha256:[0-9a-f]{64}", run)
        for arch in RULE["arches"]:
            self.assertIn(f"BUILD_IMAGE_SWIFT_{arch.upper()}", run)
        for wf in ("sweep.yml", "evaluate.yml"):
            self.assertIn(wf, run)
        self.assertIn("build/m2_swift.py stale ", run)

    def test_every_step_runs_the_swift_driver_on_its_own_architecture(self):
        for cmd in ("plan", "stale", "screen", "passed", "build", "decide"):
            self.assertIn(f"build/m2_swift.py {cmd} ", self.text)
        self.assertNotIn("python3 build/m2_qualify.py", self.text)
        build = self.jobs["build"]
        self.assertEqual(build["runs-on"], "${{ fromJSON(needs.plan.outputs.runners)[matrix.arch] }}")
        self.assertEqual(build["strategy"]["matrix"]["arch"], "${{ fromJSON(needs.plan.outputs.arches) }}")
        self.assertIn("fromJSON(needs.plan.outputs.images)[matrix.arch]", self.text)
        self.assertIn("!cancelled()", self.jobs["decide"]["if"])

    def test_a_sweep_refuses_to_start_during_qualification_and_the_image_is_smoked(self):
        # sweep.yml's guard covers every qualify-m2-*.yml, this one included (#289)
        sweep = (ROOT / ".github" / "workflows" / "sweep.yml").read_text()
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", sweep)
        self.assertTrue((ROOT / ".github" / "workflows" / "qualify-m2-swift.yml").is_file())
        image = (ROOT / ".github" / "workflows" / "image-swift.yml").read_text()
        self.assertIn("build/m2_swift.py smoke", image)
        self.assertLess(image.index("m2_swift.py smoke"), image.index('docker push "$img"'))
        self.assertIn("build/Dockerfile.swift", image)
        test = (ROOT / ".github" / "workflows" / "test.yml").read_text()
        self.assertIn("ci.test_m2_swift", test)


class InImageScriptsTest(unittest.TestCase):
    """What can be checked of the in-image programs without the toolchain."""

    def test_the_analyzer_classifies_by_demangled_text(self):
        try:
            import elftools  # noqa: F401
        except ImportError:
            self.skipTest("pyelftools is installed in the image only")
        sa = load(ROOT / "build" / "swift_analyze.py", "swift_analyze")
        self.assertEqual(sa.kind_of("closure #1 in f()", "$s1a1fyyFyyXEfU_"), "closure")
        self.assertEqual(sa.kind_of("protocol witness for P.f() in conformance S", "$s1a1SVAA1PA2aDP1fyyFTW"), "witness")
        self.assertEqual(sa.kind_of("x", "main"), "not_swift")

    def test_every_spelling_of_a_dependency_url_is_mirrored(self):
        sb = load(ROOT / "build" / "swift_build.py", "swift_build")
        want = ["https://github.com/Apple/swift-crypto", "https://github.com/Apple/swift-crypto.git",
                "https://github.com/apple/swift-crypto", "https://github.com/apple/swift-crypto.git"]
        self.assertEqual(sb.spellings("https://github.com/Apple/swift-crypto.git"), want)
        self.assertEqual(sb.spellings("https://github.com/Apple/swift-crypto"), want)

    def test_ownership_excludes_build_and_vendored_paths(self):
        src = (ROOT / "build" / "swift_analyze.py").read_text()
        self.assertIn('root + ".build/"', src)
        self.assertIn('"/vendor/"', src)
        self.assertEqual(ms.PKG_ROOT, "/work/pkg")
        self.assertIn('PKG = "/work/pkg"', (ROOT / "build" / "swift_build.py").read_text())


if __name__ == "__main__":
    unittest.main()
