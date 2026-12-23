"""m2-cpp candidate enumeration and qualification (docs/rfc-m2-corpus.md, CPP-1 to CPP-7).

Everything runs offline: GitHub is a stub (enumeration), the repositories are local git
repositories served over file:// (root commits, clone, main, licence files), and the image and
freshbench are stub programs (builds, the O0 count, .rela.text, strip verification). The licence
classifier itself is ci/test_m2_license.py.
"""
import hashlib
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
RULE = json.loads((ROOT / "selection" / "m2-cpp" / "rule.json").read_text())
FIX = ROOT / "ci" / "fixtures" / "m2_licenses"


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sys.path.insert(0, str(ROOT / "build"))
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


def make_repo(base, name, files, date="2026-02-01T00:00:00+00:00", extra_root_date=None, links=()):
    """A repository `owner/<name>` under `base` with one commit of `files` (and symlinks `links`:
    (path, target)); with `extra_root_date`, a second, unrelated root merged in. Returns the head."""
    d = base / "owner" / name
    d.mkdir(parents=True)
    git(d, "init", "-q")
    git(d, "config", "uploadpack.allowFilter", "true")
    git(d, "config", "uploadpack.allowAnySHA1InWant", "true")
    for rel, text in files.items():
        p = d / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text)
    for rel, target in links:
        (d / rel).parent.mkdir(parents=True, exist_ok=True)
        os.symlink(target, d / rel)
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


MIT = (FIX / "MIT.txt").read_text()
GPL = "GNU GENERAL PUBLIC LICENSE Version 3\n"
MAIN = "int main(int argc, char **argv) { return 0; }\n"


def cand(index, name, commit, created="2026-01-15T00:00:00Z", lic="MIT"):
    return {"index": index, "full_name": f"owner/{name}", "hash": f"{index:064x}", "license": lic,
            "stars": 100, "created_at": created, "commit": commit}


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

    def deadline(self):
        return mq.Deadline(600)


class RootCommitTest(RepoCase):
    def test_a_root_date_is_compared_in_utc(self):
        cut = RULE["root_commit_on_or_after"]
        # 2026-01-01T08:00+09:00 is 2025-12-31T23:00Z: before the cutoff, whatever its local date
        self.assertEqual(mq.root_verdict([("a", "2026-01-01T08:00:00+09:00")], cut),
                         (False, "2025-12-31T23:00:00Z"))
        self.assertEqual(mq.root_verdict([("a", "2025-12-31T20:00:00-05:00")], cut),
                         (True, "2026-01-01T01:00:00Z"))
        self.assertFalse(mq.root_verdict([("a", "2026-03-01T00:00:00Z"), ("b", "2024-05-01T00:00:00Z")], cut)[0])
        self.assertEqual(mq.root_verdict([], cut), (False, None))

    def test_the_commit_only_fetch_finds_every_root(self):
        head = make_repo(self.base, "two", {"main.cpp": MAIN, "LICENSE": MIT},
                         extra_root_date="2023-06-01T00:00:00+00:00")
        flt, roots = mq.fetch_roots("owner/two", head, str(self.work), self.deadline())
        self.assertEqual(flt, "tree:0")
        self.assertEqual(sorted(d[:10] for _, d in roots), ["2023-06-01", "2026-02-01"])
        v = mq.screen(RULE, cand(0, "two", head), str(self.out), str(self.work))
        self.assertEqual(v["result"], "root_commit_before_cutoff")
        self.assertEqual(v["root_commit_at"], "2023-06-01T00:00:00Z")
        self.assertEqual(len(v["root_commits"]), 2)

    def test_git_may_use_one_protocol_only(self):
        head = make_repo(self.base, "proto", {"main.cpp": MAIN, "LICENSE": MIT})
        with mock_env(FB_GIT_PROTOCOL="https"):  # file:// is now forbidden
            with self.assertRaises(RuntimeError):
                mq.fetch_roots("owner/proto", head, str(self.work), self.deadline())
        self.assertIn("protocol.allow=never", mq.git_config())

    def test_git_starts_no_background_maintenance(self):
        # the m2-cpp audit: in r1, `git fetch` (git 2.56 on the runner) started a detached
        # `git maintenance run --auto` that rewrote .git/modules/*/objects/pack while pack_tree
        # read the tree, and two candidates crashed twice (FileNotFoundError on a .tmp-*-pack-*.rev)
        sub_head = make_repo(self.base, "sub", {"lib.cpp": "int f() { return 1; }\n"})
        head = make_repo(self.base, "withsub", {"main.cpp": MAIN, "LICENSE": MIT})
        repo = self.base / "owner" / "withsub"
        git(repo, "-c", "protocol.file.allow=always", "submodule", "add", "-q",
            "file://" + str(self.base / "owner" / "sub"), "lib/sub")
        git(repo, "commit", "-q", "-m", "sub")
        head = git(repo, "rev-parse", "HEAD")
        trace = Path(self.tmp.name) / "trace.txt"
        with mock_env(GIT_TRACE=str(trace)):
            ok, subs, why = mq.clone("owner/withsub", head, str(self.work / "src"), self.deadline())
            mq.fetch_roots("owner/withsub", head, str(self.work), self.deadline())
        self.assertTrue(ok, why)
        self.assertEqual(subs, ["lib/sub"])
        self.assertTrue(sub_head)
        commands = trace.read_text()
        self.assertIn("fetch", commands)
        background = re.findall(r"run_command: git (?:maintenance run|gc)[^\n]*", commands)
        self.assertEqual(background, [])


class ScreenTest(RepoCase):
    def screen(self, name, files, links=(), **kw):
        head = make_repo(self.base, name, files, links=links)
        return mq.screen(RULE, cand(0, name, head, **kw), str(self.out / name), str(self.work),
                         str(self.out / f"{name}-tree"))

    def test_a_clean_tree_is_screened_its_licences_kept_and_its_tree_packed(self):
        v = self.screen("ok", {"src/main.cpp": MAIN, "LICENSE": MIT, "third_party/x/COPYING3": MIT})
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["license_files"], ["LICENSE", "third_party/x/COPYING3"])
        self.assertTrue((self.out / "ok" / "third_party" / "x" / "COPYING3").is_file())
        tree = self.out / "ok-tree" / "src.tar.gz"
        self.assertEqual(v["tree_sha256"], mq.sha256_file(tree))
        dest = self.work / "unpacked"
        self.assertTrue(mq.unpack_tree(str(tree), v["tree_sha256"], str(dest)))
        self.assertEqual((dest / "src" / "main.cpp").read_text(), MAIN)
        # a tree that is not the screened one is refused
        self.assertFalse(mq.unpack_tree(str(tree), "0" * 64, str(dest)))
        self.assertFalse(mq.unpack_tree(str(tree) + ".missing", v["tree_sha256"], str(dest)))

    def test_licence_failures(self):
        v = self.screen("gpl", {"main.cpp": MAIN, "LICENSE": MIT, "external/lib/COPYING": GPL})
        self.assertEqual(v["result"], "license_scan_failed")
        self.assertEqual(v["why"], ["external/lib/COPYING:nonpermissive-GPL"])
        self.assertEqual(self.screen("bare", {"main.cpp": MAIN})["result"], "no_license_text")
        self.assertEqual(self.screen("onlynotice", {"main.cpp": MAIN, "NOTICE": "Copyright Example.\n"})["result"],
                         "no_license_text")
        # a COPYRIGHT holder list is attribution: it passes beside a licence, and alone it is none
        self.assertEqual(self.screen("onlycopyright", {"main.cpp": MAIN, "COPYRIGHT": "Copyright 2026 Example.\n"})["result"],
                         "no_license_text")
        # a COPYRIGHT that is the licence text itself is a licence text
        self.assertEqual(self.screen("copyrightmit", {"main.cpp": MAIN, "COPYRIGHT": MIT})["result"], "screened")
        v = self.screen("withcopyright", {"main.cpp": MAIN, "LICENSE": MIT, "COPYRIGHT": "Copyright 2026 Example.\n"})
        self.assertEqual((v["result"], v["license_files"]), ("screened", ["COPYRIGHT", "LICENSE"]))

    def test_a_sha256_repository_is_fetched_in_its_own_object_format(self):
        # a SHA-256 repository's pin is 64 hex digits (m2-c's snapshot has one); fetched into a SHA-1
        # repository it was `root_fetch_failed`, an infrastructure failure for a property of the candidate
        d = self.base / "owner" / "s256"
        d.mkdir(parents=True)
        git(d, "init", "-q", "--object-format=sha256")
        for k in ("uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"):
            git(d, "config", k, "true")
        (d / "main.cpp").write_text(MAIN)
        (d / "LICENSE").write_text(MIT)
        git(d, "add", "-A")
        git(d, "commit", "-q", "-m", "first", date="2026-02-01T00:00:00+00:00")
        head = git(d, "rev-parse", "HEAD")
        self.assertEqual(len(head), 64)
        v = mq.screen(RULE, cand(0, "s256", head), str(self.out / "s256"), str(self.work), str(self.out / "s256-tree"))
        self.assertEqual((v["result"], v["root_commits"]), ("screened", [head]), v)

    def test_symlinks_are_checked_out_as_files_and_never_followed(self):
        # core.symlinks=false: a link to a file outside the tree is a plain file holding its target
        v = self.screen("links", {"main.cpp": MAIN, "LICENSE": MIT},
                        links=[("third_party/LICENSE", "/etc/passwd"), ("src/gone.cpp", "missing.cpp")])
        self.assertEqual(v["result"], "license_scan_failed", v)
        self.assertEqual(v["why"], ["third_party/LICENSE:UNCLASSIFIED"])
        copied = self.out / "links" / "third_party" / "LICENSE"
        self.assertEqual(copied.read_text(), "/etc/passwd")

    def test_has_main_and_license_texts_skip_symlinks(self):
        d = self.work / "t"
        (d / "src").mkdir(parents=True)
        os.symlink("nowhere.cpp", d / "src" / "dangling.cpp")
        os.symlink("loop.cpp", d / "src" / "loop.cpp")
        self.assertFalse(mq.has_main(str(d)))
        (d / "src" / "m.cpp").write_text(MAIN)
        self.assertTrue(mq.has_main(str(d)))
        # a link to a file outside the tree that defines main is not read
        outside = self.work / "outside.cpp"
        outside.write_text(MAIN)
        e = self.work / "e"
        e.mkdir()
        os.symlink(str(outside), e / "link.cpp")
        self.assertFalse(mq.has_main(str(e)))
        # an unreadable file is skipped, not a crash
        u = self.work / "u"
        u.mkdir()
        (u / "locked.cpp").write_text(MAIN)
        (u / "locked.cpp").chmod(0)
        try:
            self.assertFalse(mq.has_main(str(u)))
        finally:
            (u / "locked.cpp").chmod(0o644)
        os.symlink("/etc/hosts", d / "LICENSE")
        (d / "COPYING").write_text(MIT)
        self.assertEqual(mq.license_texts(str(d)), ["COPYING"])

    def test_rule_rechecks_and_a_fetch_failure_is_infrastructure(self):
        self.assertEqual(self.screen("lib", {"lib.cpp": "int f() { return 1; }\n", "LICENSE": MIT})["result"], "no_main")
        self.assertEqual(self.screen("old", {"main.cpp": MAIN}, created="2025-12-31T23:59:59Z")["result"],
                         "created_before_cutoff")
        self.assertEqual(self.screen("lic", {"main.cpp": MAIN}, lic="GPL-3.0")["result"], "license_not_permissive")
        self.assertEqual(mq.screen(RULE, cand(0, "none", None), str(self.out), str(self.work))["result"], "no_head")
        make_repo(self.base, "gone", {"main.cpp": MAIN, "LICENSE": MIT})
        v = mq.screen(RULE, cand(0, "gone", "f" * 40), str(self.out), str(self.work))
        self.assertEqual((v["result"], mq.kind(v["result"])), ("root_fetch_failed", "infrastructure"))

    def test_a_crash_leaves_an_infrastructure_record(self):
        def boom():
            raise FileNotFoundError("dangling")
        v = mq.guarded("screen-0", boom)
        self.assertEqual((v["result"], v["kind"]), ("infrastructure_error", "infrastructure"))
        self.assertIn("FileNotFoundError", v["why"])
        self.assertEqual(v["run"]["job"], "screen-0")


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


class ElfTest(unittest.TestCase):
    def test_section_names_are_read_and_malformed_files_are_not_a_crash(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "a"
            p.write_bytes(elf64([".text", ".rela.text"]))
            self.assertEqual(mq.elf_sections(p), ["", ".text", ".rela.text", ".shstrtab"])
            for bad in (b"#!/bin/sh\n", b"\x7fELF\x02", elf64([".text"])[:100],
                        elf64([".text"])[:0x3A] + b"\xff" * 6):
                p.write_bytes(bad)
                self.assertIn(mq.elf_sections(p), (None, []), bad[:8])


FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, shutil, sys, time
a = sys.argv[1:]
log = open(os.environ["FAKE_LOG"], "a")
log.write(json.dumps(a) + "\n")
log.close()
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
fail = os.environ.get("FAKE_FAIL", "")
if a == ["fbcc-gcc", "--fb-version"]:
    print("gcc (GCC) 16.2.0 target=x86_64-linux-gnu" + os.environ.get("FAKE_WRAPPER", ""))
    sys.exit(0)
if a[:1] == ["timeout"] and a[2] == "build_project":
    _, _, _, src, comp, cfg, out, arch = a
    d = mounts["/out"] + out[len("/out"):]
    name = os.path.basename(d)
    evil = os.environ.get("FAKE_EVIL")
    if evil:  # what a hostile build can do to whatever /out is: plant links to runner paths
        for n in ("gcc-O0", "clang-O0", "gcc-O2", "clang-O2", "gcc-Os", "clang-Os"):
            for p, t in ((f"aarch64-{n}.log", os.environ["FRESHBENCH_BIN"]), (f"aarch64-{n}", evil)):
                q = os.path.join(mounts["/out"], p)
                if not os.path.lexists(q):
                    os.symlink(t, q)
    if name == os.environ.get("FAKE_SLEEP"):
        time.sleep(30)
    if name == os.environ.get("FAKE_RC"):
        sys.exit(int(os.environ["FAKE_RC_CODE"]))
    os.makedirs(d + "/bin", exist_ok=True)
    shutil.copy(os.environ["FAKE_ELF_NORELA" if name == os.environ.get("FAKE_NORELA") else "FAKE_ELF"], d + "/bin/prog")
    rec = {"compiler": comp, "config": cfg, "arch": arch, "success": name != fail, "binaries": [{"file": "prog"}]}
    if os.environ.get("FAKE_PREBUILT"):  # build_project also collects the ELF files of the source tree
        for k, rel in enumerate(os.environ["FAKE_PREBUILT"].split(",")):
            shutil.copy(os.path.join(mounts["/src"], rel), d + f"/bin/pre{k}")
            rec["binaries"].append({"file": f"pre{k}"})
        if os.environ.get("FAKE_ONLY_PREBUILT"):
            rec["binaries"] = rec["binaries"][1:]
    if name == os.environ.get("FAKE_BADNAME"):
        rec["binaries"] = [{"file": "../../escape"}]
    if name == os.environ.get("FAKE_NOTDICT"):
        rec = ["not", "a", "record"]
    if name == os.environ.get("FAKE_BINLINK"):  # the binary is a link to a runner file
        os.remove(d + "/bin/prog")
        os.symlink(os.environ["FRESHBENCH_BIN"], d + "/bin/prog")
    if name == os.environ.get("FAKE_BIG"):
        with open(d + "/bin/prog", "ab") as f:
            f.write(b"\0" * 4096)
    os.makedirs(d + "/i", exist_ok=True)
    open(d + "/i/a.ii", "w").write("int f() { return 0; }\n")
    for k in range(int(os.environ.get("FAKE_MANYI", "0"))):
        open(d + f"/i/m{k}.ii", "w").close()
    if os.environ.get("FAKE_EVIL"):
        os.symlink("/etc/hosts", d + "/i/hosts.ii")
    json.dump(rec, open(d + "/build.json", "w"))
elif a[0] == "fb_postbuild":
    d = mounts["/out"]
    name = os.path.basename(d)
    name = name[len("strip-"):] if name.startswith("strip-") else name
    bad = name == os.environ.get("FAKE_STRIPBAD")
    os.makedirs(d + "/stripped", exist_ok=True)
    if name == os.environ.get("FAKE_STRIPEVIL"):  # a hostile ELF that took over llvm-strip
        open(d + "/bin/prog", "wb").close()
        os.symlink(os.environ["FRESHBENCH_BIN"], d + "/stripped/prog")
    else:
        shutil.copy(d + "/bin/prog", d + "/stripped/prog")
    json.dump([{"file": "prog", "problems": ["still has .symtab"] if bad else []}],
              open(d + "/postbuild.json", "w"))
'''

FAKE_FRESHBENCH = r'''#!/usr/bin/env python3
import json, os, sys
assert sys.argv[1:3] == ["pilot", "count"], sys.argv
if "/snap/" not in sys.argv[3]:  # the count must read the runner's snapshot, never the build's /out
    sys.exit("counted a build directory the candidate wrote")
n = int(os.environ.get("FAKE_ROWS_" + os.path.basename(sys.argv[3]).replace("-", "_"), os.environ["FAKE_ROWS"]))
print(json.dumps({"rows": n, "stats": {"rows": n}}))
'''

IMAGE = "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "a" * 64


class BuildBase(RepoCase):
    def setUp(self):
        super().setUp()
        t = Path(self.tmp.name)
        for name, text in (("docker", FAKE_DOCKER), ("freshbench", FAKE_FRESHBENCH)):
            (t / name).write_text(text)
            (t / name).chmod((t / name).stat().st_mode | stat.S_IEXEC)
        (t / "rela.elf").write_bytes(elf64([".text", ".rela.text"]))
        (t / "norela.elf").write_bytes(b"\x7fELF\x02")  # malformed: no crash, no .rela.text
        self.log = t / "docker.log"
        src = t / "tree-src"
        (src / "src").mkdir(parents=True)
        (src / "src" / "main.cpp").write_text(MAIN)
        (src / "lib").mkdir()  # committed by the project: ELF, no .rela.text
        (src / "lib" / "libpre.so").write_bytes(elf64([".text", ".dynsym"]))
        self.tree = t / "tree" / "src.tar.gz"
        self.sha = mq.pack_tree(str(src), str(self.tree))
        self.env2 = mock_env(FB_DOCKER=str(t / "docker"), FRESHBENCH_BIN=str(t / "freshbench"),
                             FB_IMAGE=IMAGE, FAKE_LOG=str(self.log), FAKE_ELF=str(t / "rela.elf"),
                             FAKE_ELF_NORELA=str(t / "norela.elf"), FAKE_ROWS="80", FAKE_RC_CODE="125")
        self.env2.__enter__()

    def tearDown(self):
        self.env2.__exit__(None, None, None)
        for k in list(os.environ):
            if k.startswith("FAKE_"):
                os.environ.pop(k, None)
        super().tearDown()

    def build(self, arch="aarch64", rule=RULE, sha=None):
        # each call is a new job: its own out and work directories, as on a runner
        self.n = getattr(self, "n", 0) + 1
        out, work = self.out / f"job{self.n}", self.work / f"job{self.n}"
        return mq.build(rule, cand(0, "p", "c" * 40), arch, str(out), str(work), str(self.tree), sha or self.sha)

    def calls(self):
        return [json.loads(l) for l in self.log.read_text().splitlines()]


class BuildTest(BuildBase):

    def test_all_six_builds_offline_confined_then_strip_verified(self):
        v = self.build()
        self.assertEqual(v["result"], "qualifies", v)
        self.assertEqual(sorted(v["builds"]), sorted(f"aarch64-{c}-{o}" for c in ("gcc", "clang")
                                                     for o in ("O0", "O2", "Os")))
        self.assertEqual(v["builds"]["aarch64-gcc-O0"]["eligible"], 80)
        runs = [c for c in self.calls() if c[0] == "run"]
        for c in runs:
            j = " ".join(c)
            for flag in ("--network none", "--cap-drop ALL", "--security-opt no-new-privileges",
                         f"--user {os.getuid()}:{os.getgid()}", "--pids-limit 4096", "--memory 12g"):
                self.assertIn(flag, j)
        builds = [c for c in runs if "build_project" in c]
        self.assertEqual([c[-3] for c in builds][:2], ["O0", "O0"])
        self.assertTrue(all(c[-1] == "aarch64" for c in builds))
        self.assertEqual(len([c for c in runs if "fb_postbuild" in c]), 6)
        self.assertIn("gcc-O0", self.build("x86_64")["builds"])

    def test_the_o0_minimum_is_inclusive(self):
        os.environ["FAKE_ROWS"] = "50"
        self.assertEqual(self.build()["result"], "qualifies")
        os.environ["FAKE_ROWS_aarch64_clang_O0"] = "49"
        self.log.write_text("")
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("too_few_functions", "aarch64-clang-O0"))
        self.assertFalse([c for c in self.calls() if "build_project" in c and c[-3] != "O0"])

    def test_each_gate_is_the_verdict_it_names(self):
        for env, want in (("FAKE_FAIL", "build_failed"), ("FAKE_NORELA", "no_rela_text"),
                          ("FAKE_STRIPBAD", "strip_failed"), ("FAKE_BADNAME", "bad_binary_record"),
                          ("FAKE_NOTDICT", "build_failed"), ("FAKE_RC", "docker_error"),
                          ("FAKE_BINLINK", "bad_binary_record")):
            os.environ[env] = "aarch64-gcc-Os"
            v = self.build()
            self.assertEqual((v["result"], v["failed_build"]), (want, "aarch64-gcc-Os"), env)
            os.environ.pop(env)
        self.assertEqual(mq.kind("docker_error"), "infrastructure")
        self.assertEqual(mq.kind("build_failed"), "candidate")
        # a build that exits 1 without a record is the candidate's failure, not docker's
        os.environ.update(FAKE_RC="aarch64-gcc-O0", FAKE_RC_CODE="1")
        self.assertEqual(self.build()["result"], "build_failed")
        # a builder that crashed is our defect (M2-D31), never the candidate's build
        os.environ["FAKE_RC_CODE"] = str(mq.BUILDER_CRASH)
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"], mq.kind(v["result"])),
                         ("infrastructure_error", "aarch64-gcc-O0", "infrastructure"))

    def test_a_prebuilt_elf_of_the_source_tree_is_not_build_output(self):
        # openvr, Ray, WickedEngine, chrono (run 51060180970): build_project collects every ELF left in
        # the tree, so one committed libdxcompiler.so without .rela.text rejected the whole project
        rule = {**RULE, "exclude_prebuilt": True}
        os.environ["FAKE_PREBUILT"] = "lib/libpre.so"
        v = self.build(rule=rule)
        self.assertEqual(v["result"], "qualifies", v)
        b = v["builds"]["aarch64-gcc-O0"]
        self.assertEqual((b["binaries"], b["prebuilt"]), (1, 1))
        snap = self.out / f"job{self.n}" / "snap" / "aarch64-gcc-O0"
        self.assertEqual(sorted(p.name for p in (snap / "bin").iterdir()), ["prog"])  # what is counted, stripped and packed
        bj = json.loads((snap / "build.json").read_text())
        self.assertEqual([x["file"] for x in bj["binaries"]], ["prog"])
        self.assertEqual([x["file"] for x in bj["prebuilt"]], ["pre0"])
        self.assertEqual(bj["prebuilt"][0]["sha256"], hashlib.sha256(elf64([".text", ".dynsym"])).hexdigest())

    def test_a_build_that_left_only_prebuilt_files_has_no_binaries(self):
        os.environ.update(FAKE_PREBUILT="lib/libpre.so", FAKE_ONLY_PREBUILT="1")
        v = self.build(rule={**RULE, "exclude_prebuilt": True})
        self.assertEqual((v["result"], v["failed_build"]), ("no_binaries", "aarch64-gcc-O0"))

    def test_a_built_binary_without_relocations_still_fails_beside_a_prebuilt_one(self):
        os.environ.update(FAKE_PREBUILT="lib/libpre.so", FAKE_NORELA="aarch64-gcc-O0")
        v = self.build(rule={**RULE, "exclude_prebuilt": True})
        self.assertEqual((v["result"], v["failed_build"]), ("no_rela_text", "aarch64-gcc-O0"))

    def test_without_the_key_a_prebuilt_file_counts_as_in_r1(self):
        os.environ["FAKE_PREBUILT"] = "lib/libpre.so"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("no_rela_text", "aarch64-gcc-O0"))
        self.assertNotIn("prebuilt", v["builds"]["aarch64-gcc-O0"])

    def test_only_a_regular_elf_file_of_the_tree_is_prebuilt(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d) / "t"
            (root / "a").mkdir(parents=True)
            elf = elf64([".text"])
            (root / "a" / "x.so").write_bytes(elf)
            (root / "a" / "script").write_text("#!/bin/sh\n")
            (root / "empty").write_bytes(b"")
            (Path(d) / "outside").write_bytes(elf64([".data"]))
            os.symlink(Path(d) / "outside", root / "link")
            os.symlink(Path(d), root / "dirlink")
            self.assertEqual(mq.source_elfs(str(root)), {hashlib.sha256(elf).hexdigest()})

    def test_c_relocations_reach_every_build_and_need_a_wrapper_that_has_them(self):
        # llama.cpp, MxEngine (run 51060180970): a C test program or a bundled C library linked by
        # fbcc-gcc had no .rela.text, so the C++ project failed on it
        rule = {**RULE, "c_relocations": True}
        os.environ["FAKE_WRAPPER"] = " c_reloc_truth=1"
        self.assertEqual(self.build(rule=rule)["result"], "qualifies")
        builds = [c for c in self.calls() if "build_project" in c]
        self.assertEqual(len(builds), 6)
        for c in builds:
            self.assertEqual(c[c.index("FB_C_RELOC_TRUTH=1") - 1], "-e")
        os.environ["FAKE_WRAPPER"] = ""  # an image whose wrapper ignores the switch
        self.log.write_text("")
        with self.assertRaisesRegex(SystemExit, "c_relocations"):
            self.build(rule=rule)
        self.assertFalse([c for c in self.calls() if "build_project" in c])
        self.log.write_text("")
        self.assertEqual(self.build()["result"], "qualifies")  # r1's rule: neither the switch nor the check
        self.assertFalse([c for c in self.calls() if "FB_C_RELOC_TRUTH=1" in c or "--fb-version" in c])

    def test_output_is_bounded(self):
        rule = json.loads(json.dumps(RULE))
        rule["max_build_output_bytes"] = 2048
        os.environ["FAKE_BIG"] = "aarch64-gcc-O0"
        v = self.build(rule=rule)
        self.assertEqual((v["result"], v["failed_build"]), ("output_too_large", "aarch64-gcc-O0"))

    def test_a_build_over_budget_is_killed_and_is_the_candidates(self):
        rule = json.loads(json.dumps(RULE))
        rule["budget_s"]["build"] = -118  # the outer timeout is budget + 120 s: 2 s
        os.environ["FAKE_SLEEP"] = "aarch64-gcc-O0"
        v = self.build(rule=rule)
        self.assertEqual((v["result"], v["failed_build"]), ("build_timeout", "aarch64-gcc-O0"))
        self.assertIn(["rm", "-f"], [c[:2] for c in self.calls()])

    def test_a_missing_or_other_tree_and_an_unpinned_image(self):
        self.assertEqual(self.build(sha="0" * 64)["result"], "tree_missing")
        os.environ["FB_IMAGE"] = "ghcr.io/fission-systems/freshbench-build-lang:latest"
        with self.assertRaises(SystemExit):
            self.build()

    def test_the_build_job_fits_its_timeout(self):
        import yaml
        wf = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-cpp.yml").read_text())
        b = RULE["budget_s"]
        builds = len(RULE["compilers"]) * len(RULE["configs"])
        worst = builds * (b["build"] + 120) + len(RULE["compilers"]) * b["count"] + builds * b["strip"] \
            + b["pack"] + b["build_job_overhead"]
        pack = next(s for s in wf["jobs"]["build"]["steps"] if s.get("name") == "pack")["run"]
        self.assertIn(f"timeout {b['pack']}", pack)  # the pack step is bounded by its budget
        self.assertIn("snap", pack)  # it packs the runner's snapshot, never /out
        self.assertLessEqual(worst, wf["jobs"]["build"]["timeout-minutes"] * 60)
        self.assertLessEqual(b["screen"] + 600, wf["jobs"]["screen"]["timeout-minutes"] * 60)


def cands(n):
    return {"repos": [cand(i, f"r{i}", "c" * 40) for i in range(n)]}


def final(i, result):
    return {"index": i, "repo": f"owner/r{i}", "commit": "c" * 40, "result": result, "final": True,
            "attempts": [{"run_id": "1", "result": result, "kind": mq.kind(result)}]}


def write_screen(d, i, result, run="7", **extra):
    p = Path(d) / f"screen-{i}"
    p.mkdir(parents=True)
    rec = {**mq.base_record(cand(i, f"r{i}", "c" * 40)), "result": result, "run": {"run_id": run}}
    rec.update(extra)
    (p / "screen.json").write_text(json.dumps(rec))


def write_build(d, i, arch, result, run="7"):
    p = Path(d) / f"build-{i}-{arch}"
    p.mkdir(parents=True)
    (p / "verdict.json").write_text(json.dumps({**mq.base_record(cand(i, f"r{i}", "c" * 40)), "arch": arch,
                                                "result": result, "run": {"run_id": run}}))


class HostileOutputTest(BuildBase):
    """Everything under a build's /out is the candidate's: it must not reach the runner (review D)."""

    def test_a_malicious_build_cannot_redirect_runner_writes(self):
        victim = Path(self.tmp.name) / "victim"
        victim.mkdir()
        fb = Path(os.environ["FRESHBENCH_BIN"])
        before = mq.sha256_file(fb)
        os.environ["FAKE_EVIL"] = str(victim)
        v = self.build()
        self.assertEqual(mq.sha256_file(fb), before)  # the runner's freshbench is untouched
        self.assertEqual(list(victim.iterdir()), [])  # nothing written through a planted link
        self.assertEqual(v["result"], "qualifies", v)
        # the runner's snapshot holds no link: i/hosts.ii (a link to /etc/hosts) was not copied
        snap = self.out / f"job{self.n}" / "snap"
        self.assertFalse([p for p in snap.rglob("*") if p.is_symlink()])
        self.assertFalse((snap / "aarch64-gcc-O0" / "i" / "hosts.ii").exists())
        self.assertTrue((snap / "aarch64-gcc-O0" / "i" / "a.ii").is_file())
        # logs are written outside every mount
        self.assertTrue((self.out / f"job{self.n}" / "logs" / "aarch64-gcc-O0.log").is_file())

    def test_the_strip_works_on_a_copy_and_only_regular_files_come_back(self):
        os.environ["FAKE_STRIPEVIL"] = "aarch64-gcc-O0"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("strip_failed", "aarch64-gcc-O0"), v)
        snap = self.out / f"job{self.n}" / "snap" / "aarch64-gcc-O0"
        # the snapshot's binary is the build's, untouched; nothing came back through a link
        self.assertEqual((snap / "bin" / "prog").read_bytes(), (Path(self.tmp.name) / "rela.elf").read_bytes())
        self.assertFalse([p for p in snap.rglob("*") if p.is_symlink()])
        os.environ.pop("FAKE_STRIPEVIL")
        v = self.build()
        snap = self.out / f"job{self.n}" / "snap" / "aarch64-gcc-O0"
        self.assertTrue((snap / "stripped" / "prog").is_file())
        self.assertTrue((snap / "postbuild.json").is_file())

    def test_snapshot_entries_and_time_are_bounded(self):
        rule = json.loads(json.dumps(RULE))
        rule["max_build_output_files"] = 3
        os.environ["FAKE_MANYI"] = "5"
        v = self.build(rule=rule)
        self.assertEqual((v["result"], v["failed_build"]), ("output_too_large", "aarch64-gcc-O0"))
        d = Path(self.tmp.name) / "snapdl"
        (d / "b" / "bin").mkdir(parents=True)
        (d / "b" / "bin" / "prog").write_bytes(b"x")
        spent = mq.Deadline(0)
        self.assertEqual(mq.snapshot(str(d / "b"), str(d / "s"), {"binaries": [{"file": "prog"}]}, 1 << 20,
                                     10, spent), "build_timeout")

    def test_runner_tools_must_live_outside_the_mounts(self):
        inside = self.out / "job9" / "freshbench"
        inside.parent.mkdir(parents=True)
        inside.write_text("")
        os.environ["FRESHBENCH_BIN"] = str(inside)
        with self.assertRaises(SystemExit):
            mq.build(RULE, cand(0, "p", "c" * 40), "aarch64", str(self.out / "job9"), str(self.work / "job9"),
                     str(self.tree), self.sha)

    def test_a_planted_build_dir_is_refused_not_written_through(self):
        victim = Path(self.tmp.name) / "victim"
        victim.mkdir()
        builds = self.out / "builds"
        builds.mkdir(parents=True)
        os.symlink(victim, builds / "aarch64-gcc-O0")
        with self.assertRaises(OSError):
            mq.run_build(RULE, IMAGE, str(self.work), str(builds), "aarch64-gcc-O0", "gcc", "O0", "aarch64")
        self.assertEqual(list(victim.iterdir()), [])

    def test_a_reused_build_dir_or_a_planted_log_is_refused(self):
        builds = self.out / "builds"
        (builds / "aarch64-gcc-O0").mkdir(parents=True)  # a plain directory: still not fresh
        with self.assertRaises(FileExistsError):
            mq.run_build(RULE, IMAGE, str(self.work), str(builds), "aarch64-gcc-O0", "gcc", "O0", "aarch64")
        victim = Path(self.tmp.name) / "victim.txt"
        victim.write_text("runner file\n")
        logs = self.out / "logs"
        logs.mkdir(parents=True)
        os.symlink(victim, logs / "aarch64-clang-O0.log")
        with self.assertRaises(OSError):
            mq.run_build(RULE, IMAGE, str(self.work), str(builds), "aarch64-clang-O0", "clang", "O0", "aarch64",
                         logs=str(logs))
        self.assertEqual(victim.read_text(), "runner file\n")

    def test_only_regular_files_enter_the_snapshot(self):
        d = Path(self.tmp.name) / "fifo"
        (d / "b" / "bin").mkdir(parents=True)
        (d / "b" / "i").mkdir()
        (d / "b" / "bin" / "prog").write_bytes(b"x")
        (d / "b" / "i" / "a.ii").write_text("int f();\n")
        os.mkfifo(d / "b" / "i" / "pipe.ii")
        (d / "b" / "i" / "sub.ii").mkdir()
        self.assertIsNone(mq.snapshot(str(d / "b"), str(d / "s"), {"binaries": [{"file": "prog"}]}, 1 << 20))
        self.assertEqual(sorted(p.name for p in (d / "s" / "i").iterdir()), ["a.ii"])

    def test_candidate_records_are_never_read_through_a_link(self):
        d = Path(self.tmp.name) / "rec"
        d.mkdir()
        (d / "clean.json").write_text("[]")
        os.symlink(d / "clean.json", d / "postbuild.json")
        self.assertIsNone(mq.read_record(str(d / "postbuild.json"), list))
        (d / "sub").mkdir()
        os.symlink(d / "sub", d / "linkdir")
        (d / "sub" / "build.json").write_text("{}")
        self.assertIsNone(mq.read_record(str(d / "linkdir" / "build.json"), dict, root=str(d)))


class ForgedArtifactTest(RepoCase):
    def test_a_licence_file_named_like_a_record_cannot_stop_decide(self):
        # the review's forge: a repository file LICENSES/verdict.json = {} sat in the screen artifact
        head = make_repo(self.base, "evil", {"main.cpp": MAIN, "LICENSE": MIT, "LICENSES/verdict.json": "{}\n",
                                             "LICENSES/screen.json": "{}\n"})
        c = {"repos": [cand(0, "evil", head)]}
        d = Path(self.tmp.name)
        (d / "c.json").write_text(json.dumps(c))
        (d / "w.json").write_text(json.dumps([{"index": 0}]))
        env = dict(os.environ, FB_WORK=str(d / "work"), GITHUB_RUN_ID="77")
        run = lambda *a: subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), *a],  # noqa: E731
                                        env=env, capture_output=True, text=True)
        rule = str(ROOT / "selection" / "m2-cpp" / "rule.json")
        r = run("screen", rule, str(d / "c.json"), "0", str(d / "art" / "screen-0"), str(d / "tree"))
        self.assertEqual(r.returncode, 0, r.stderr)
        # a forged record deeper in the artifact claims the candidate was screened
        forged = d / "art" / "screen-0" / "license" / "x" / "screen.json"
        forged.parent.mkdir(parents=True)
        forged.write_text(json.dumps({**mq.base_record(c["repos"][0]), "result": "screened", "tree_sha256": "ab",
                                      "run": {"run_id": "77"}}))
        r = run("passed", str(d / "art"))
        self.assertEqual((r.returncode, r.stdout.strip()), (0, "[]"), r.stderr)
        r = run("decide", rule, str(d / "c.json"), str(d / "art"), "--out", str(d / "q"), "--window", str(d / "w.json"))
        self.assertEqual(r.returncode, 0, r.stderr)
        rec = json.loads((d / "q" / "qualification.jsonl").read_text())
        # the candidate gets its own verdict: the {} files are unclassifiable licence texts
        self.assertEqual((rec["result"], rec["final"]), ("license_scan_failed", True))

    def test_passed_takes_a_record_only_at_its_own_index(self):
        d = Path(self.tmp.name) / "art"
        (d / "screen-3").mkdir(parents=True)
        (d / "screen-3" / "screen.json").write_text(json.dumps({"index": 4, "result": "screened", "tree_sha256": "ab"}))
        (d / "screen-5").mkdir()
        (d / "screen-5" / "screen.json").write_text(json.dumps({"index": 5, "result": "screened", "tree_sha256": "ab"}))
        r = subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), "passed", str(d)],
                           capture_output=True, text=True)
        self.assertEqual(r.stdout.strip(), "[5]", r.stderr)

    def test_a_malformed_record_of_this_run_is_an_infrastructure_attempt(self):
        c = cands(2)
        with tempfile.TemporaryDirectory() as d:
            write_screen(d, 0, "no_main", repo="owner/someone-else")  # names another repository
            p = Path(d) / "screen-1"
            p.mkdir()
            (p / "screen.json").write_text("[1, 2")  # not JSON
            allv, dec = mq.decide_run(RULE, c, d, {0, 1}, {}, "7")
        for i in (0, 1):
            self.assertEqual(allv[i]["attempts"][0]["result"], "infrastructure_error", allv[i])
            self.assertFalse(allv[i]["final"])
        self.assertEqual(dec["unfinished"], [0, 1])


class DecideTest(unittest.TestCase):
    rule = {**RULE, "projects": 2}

    def test_the_first_qualifiers_in_hash_order_whatever_finished_first(self):
        c = cands(6)
        vs = {i: final(i, r) for i, r in enumerate(["no_main", "qualifies", "build_failed", "qualifies", "qualifies"])}
        d = mq.decide(self.rule, c, vs)
        self.assertEqual((d["state"], d["last_index"]), ("complete", 3))
        self.assertEqual([q["index"] for q in d["qualifiers"]], [1, 3])
        vs[2] = {**vs[2], "final": False, "result": None}  # a pending retry is not a verdict
        d = mq.decide(self.rule, c, vs)
        self.assertEqual((d["state"], d["next_start"]), ("needs_more", 2))
        self.assertEqual(mq.window(c, vs, 2, d), [2, 5])

    def test_running_out_states_the_shortfall(self):
        c = cands(3)
        d = mq.decide(self.rule, c, {i: final(i, r) for i, r in enumerate(["qualifies", "no_main", "no_main"])})
        self.assertEqual((d["state"], d["shortfall"]), ("exhausted", 1))

    def test_one_architecture_failing_a_gate_decides_infrastructure_does_not(self):
        c = cands(1)
        s = {**mq.base_record(c["repos"][0]), "result": "screened"}
        run = {"run_id": "7"}
        a, _ = mq.attempt_of(RULE, c, 0, s, {"x86_64": {"result": "qualifies"}}, run)
        self.assertEqual((a["result"], a["kind"], a["failed_arch"]), ("unfinished", "infrastructure", "aarch64"))
        a, _ = mq.attempt_of(RULE, c, 0, s, {"x86_64": {"result": "count_failed"}, "aarch64": {"result": "no_rela_text"}}, run)
        self.assertEqual((a["result"], a["kind"], a["failed_arch"]), ("no_rela_text", "candidate", "aarch64"))
        a, _ = mq.attempt_of(RULE, c, 0, s, {"x86_64": {"result": "qualifies"}, "aarch64": {"result": "qualifies"}}, run)
        self.assertEqual((a["result"], a["kind"]), ("qualifies", "pass"))

    def test_two_infrastructure_failures_are_a_final_verdict_with_every_attempt(self):
        c = cands(1)
        infra = {"run_id": "7", "result": "clone_failed", "kind": "infrastructure", "stage": "screen"}
        r1 = mq.fold(RULE, None, 0, infra, None, c)
        self.assertEqual((r1["final"], r1["result"]), (False, None))
        r2 = mq.fold(RULE, r1, 0, {**infra, "run_id": "8", "result": "unfinished"}, None, c)
        self.assertEqual((r2["final"], r2["result"]), (True, "infrastructure_failed_twice"))
        self.assertEqual([a["run_id"] for a in r2["attempts"]], ["7", "8"])
        with self.assertRaises(SystemExit):  # a final verdict is never tried again
            mq.fold(RULE, r2, 0, infra, None, c)
        # a candidate verdict after one infrastructure failure is final at once
        r = mq.fold(RULE, r1, 0, {"run_id": "8", "result": "no_main", "kind": "candidate"}, None, c)
        self.assertEqual((r["final"], r["result"]), (True, "no_main"))

    def test_a_crashed_screen_is_unfinished_and_counted(self):
        c = cands(3)
        with tempfile.TemporaryDirectory() as d:
            write_screen(d, 0, "no_main")
            write_screen(d, 1, "screened", tree_sha256="ab")
            write_build(d, 1, "x86_64", "qualifies")
            # candidate 2's screen job crashed before writing anything; 1 lacks aarch64
            allv, dec = mq.decide_run(RULE, c, d, {0, 1, 2}, {}, "7")
        self.assertEqual(dec["unfinished"], [1, 2])
        self.assertEqual((allv[0]["result"], allv[0]["final"]), ("no_main", True))
        self.assertEqual(allv[2]["attempts"][0]["result"], "unfinished")
        self.assertEqual((dec["state"], dec["next_start"]), ("needs_more", 1))

    def test_records_are_checked_against_the_candidates_and_the_run(self):
        c = cands(2)
        with tempfile.TemporaryDirectory() as d:
            write_screen(d, 1, "no_main", run="8")  # another run's record at this run's path
            write_screen(d, 0, "no_main", commit="d" * 40)  # another commit
            allv, _ = mq.decide_run(RULE, c, d, {0, 1}, {}, "7")
        for i in (0, 1):
            self.assertEqual(allv[i]["attempts"][0]["result"], "infrastructure_error", allv[i])
        with tempfile.TemporaryDirectory() as d:
            write_screen(d, 1, "no_main")  # outside the window: never read
            allv, dec = mq.decide_run(RULE, c, d, {0}, {}, "7")
            self.assertEqual(sorted(allv), [0])
            self.assertEqual(allv[0]["attempts"][0]["result"], "unfinished")
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "q.jsonl"
            p.write_text(json.dumps({**final(0, "qualifies"), "repo": "someone/else"}) + "\n")
            with self.assertRaises(SystemExit):  # the review's case: another repository at index 0
                mq.prior_verdicts(str(p), c)
            p.write_text(json.dumps({**final(0, "qualifies"), "commit": "d" * 40}) + "\n")
            with self.assertRaises(SystemExit):
                mq.prior_verdicts(str(p), c)

    def test_uncommitted_runs_block_the_next_window(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "q.jsonl"
            p.write_text(json.dumps(final(0, "no_main")) + "\n")  # run 1 is committed
            runs = [{"id": 1, "has_qualification": True}, {"id": 2, "has_qualification": True},
                    {"id": 3, "has_qualification": False}]
            self.assertEqual([r["id"] for r in mq.stale(str(p), runs)], [2])
            self.assertEqual([r["id"] for r in mq.stale("-", runs[:1])], [1])

    def test_plan_decide_and_retry_on_disk(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            (d / "rule.json").write_text(json.dumps(self.rule))
            (d / "c.json").write_text(json.dumps(cands(3)))

            def run(*a, rid="7"):
                return subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify.py"), *a],
                                      capture_output=True, text=True, env=dict(os.environ, GITHUB_RUN_ID=rid))

            p = run("plan", str(d / "rule.json"), str(d / "c.json"), "3")
            self.assertEqual([w["index"] for w in json.loads(p.stdout)], [0, 1, 2])
            (d / "w.json").write_text(p.stdout)
            write_screen(d / "v", 0, "qualifies")
            write_screen(d / "v", 1, "no_main")
            # 2 crashed
            p = run("decide", str(d / "rule.json"), str(d / "c.json"), str(d / "v"), "--out", str(d / "o"),
                    "--window", str(d / "w.json"))
            self.assertEqual(p.returncode, 0, p.stderr)
            dec = json.loads((d / "o" / "decision.json").read_text())
            self.assertEqual((dec["state"], dec["unfinished"]), ("needs_more", [2]))
            p = run("plan", str(d / "rule.json"), str(d / "c.json"), "3", "--prior", str(d / "o" / "qualification.jsonl"))
            self.assertEqual(json.loads(p.stdout), [{"index": 2, "repo": "owner/r2"}])
            (d / "w2.json").write_text(p.stdout)
            (d / "v2").mkdir()
            # the second infrastructure failure is final: the corpus is no longer held back
            p = run("decide", str(d / "rule.json"), str(d / "c.json"), str(d / "v2"), "--out", str(d / "o2"),
                    "--window", str(d / "w2.json"), "--prior", str(d / "o" / "qualification.jsonl"), rid="8")
            self.assertEqual(p.returncode, 0, p.stderr)
            dec = json.loads((d / "o2" / "decision.json").read_text())
            self.assertEqual((dec["state"], dec["shortfall"], dec["results"]["infrastructure_failed_twice"]),
                             ("exhausted", 1, 1))
            p = run("plan", str(d / "rule.json"), str(d / "c.json"), "3", "--prior", str(d / "o2" / "qualification.jsonl"))
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("exhausted", p.stderr)


def item(name, created="2026-02-01T00:00:00Z", lic="MIT", stars=100, size=10, language="C++"):
    return {"full_name": name, "stargazers_count": stars, "license": {"spdx_id": lic},
            "created_at": created, "pushed_at": "2026-11-01T00:00:00Z", "size": size,
            "default_branch": "main", "language": language, "html_url": f"https://github.com/{name}",
            "fork": False, "archived": False, "is_template": False}


class EnumerateTest(unittest.TestCase):
    def test_the_window_exclusions_order_and_pins(self):
        items = {"mit": [item("a/keep1"), item("b/keep2"), item("c/old", created="2025-12-31T23:59:59Z"),
                         item("d/sqlite-port"), item("buserror/simavr"), item("e/huge", size=204801),
                         item("g/nolang", language=None)],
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

        final_, excluded, log, counts = en.build(RULE, search, lookup, str(ROOT / "selection" / "m1" / "m1.json"),
                                                 "2026-12-04T00:00:00Z")
        self.assertIn('language:"C++" stars:50..3000 created:>=2026-01-01 fork:false archived:false '
                      'template:false size:<=204800 license:mit', seen)
        self.assertEqual(len({q.split("license:")[1] for q in seen}), 10)
        self.assertEqual([r["full_name"] for r in final_],
                         sorted(["a/keep1", "b/keep2", "f/keep3"], key=en.selection_hash))
        why = {e["full_name"]: (e["stage"], e["reason"]) for e in excluded}
        self.assertEqual(why["c/old"], ("rule", "created:2025-12-31T23:59:59Z"))
        self.assertEqual(why["e/huge"], ("rule", "size:204801KB"))
        self.assertEqual(why["g/nolang"], ("rule", "language:None"))
        self.assertEqual(why["d/sqlite-port"], ("exclude.py", "name:sqlite"))
        self.assertEqual(why["buserror/simavr"], ("m1", "m1"))
        self.assertEqual(counts, {"search_unique": 8, "after_rule": 5, "after_exclude_py": 4, "after_m1": 3,
                                  "pinned": 2, "no_default_branch": 1})

    def test_the_committed_snapshot_has_only_cpp_and_its_counts_add_up(self):
        c = json.loads((ROOT / "selection" / "m2-cpp" / "candidates.json").read_text())
        self.assertTrue(all(r["language"] == "C++" for r in c["repos"]))
        self.assertEqual([r["index"] for r in c["repos"]], list(range(c["count"])))
        self.assertEqual(c["counts"]["pinned"], c["count"])
        self.assertEqual(c["rechecks"][-1]["dropped"], ["BluetufieBugado/SuperMarioWonderRecomp"])
        # re-applying the rule now changes nothing
        e = json.loads((ROOT / "selection" / "m2-cpp" / "excluded.json").read_text())
        c2, _ = en.recheck(RULE, json.loads(json.dumps(c)), e, "t")
        self.assertEqual(c2["repos"], c["repos"])


class RuleTest(unittest.TestCase):
    def test_the_row_cap_key_is_the_one_prepare_reads(self):
        # `freshbench pilot prepare --rule` reads a positive integer max_rows_per_project_build
        n = RULE["max_rows_per_project_build"]
        self.assertTrue(isinstance(n, int) and not isinstance(n, bool) and n > 0)
        self.assertEqual(n, 150)
        self.assertEqual(RULE["max_infrastructure_attempts"], 2)


class WorkflowTest(unittest.TestCase):
    """The structure of qualify-m2-cpp.yml that the rule depends on (PyYAML, as test.yml installs)."""

    def setUp(self):
        import yaml
        self.text = (ROOT / ".github" / "workflows" / "qualify-m2-cpp.yml").read_text()
        self.wf = yaml.safe_load(self.text)
        self.jobs = self.wf["jobs"]

    def test_manual_only_and_one_window_at_a_time(self):
        self.assertEqual(list(self.wf[True]), ["workflow_dispatch"])  # `on:` parses as True
        self.assertEqual(self.wf["concurrency"]["cancel-in-progress"], False)

    def test_plan_refuses_an_unpinned_image_a_running_sweep_and_uncommitted_results(self):
        run = self.jobs["plan"]["steps"][-1]["run"]
        self.assertIn("freshbench-build-lang@sha256:[0-9a-f]{64}", run)
        for wf in ("sweep.yml", "evaluate.yml"):
            self.assertIn(wf, run)
        self.assertIn("build/m2_qualify.py stale ", run)
        self.assertIn("-gt 30", run)
        self.assertIn("-gt 128", run)

    def test_every_step_runs_the_qualification_driver(self):
        for cmd in ("plan", "stale", "screen", "passed", "build", "decide"):
            self.assertIn(f"build/m2_qualify.py {cmd} ", self.text)
        self.assertEqual(self.jobs["build"]["strategy"]["matrix"]["arch"], "${{ fromJSON(needs.plan.outputs.arches) }}")
        decide = next(s for s in self.jobs["decide"]["steps"] if s.get("name") == "decide")["run"]
        self.assertIn("--window", decide)
        self.assertIn("!cancelled()", self.jobs["decide"]["if"])

    def test_the_build_job_logs_out_and_reuses_the_screened_tree(self):
        image = next(s for s in self.jobs["build"]["steps"] if s.get("name") == "image")["run"]
        self.assertIn("docker logout", image)
        # the cleanup is waited for before the build, and the pull's attempts fit the job overhead
        self.assertIn("wait \"$freeing\"", image)
        self.assertLess(image.index("docker logout"), image.index("[ \"$pulled\" = 1 ]"))
        attempts = re.search(r"for attempt in ([\d ]+); do", image).group(1).split()
        limit = int(re.search(r"timeout (\d+) docker pull", image).group(1))
        self.assertLess(len(attempts) * limit, RULE["budget_s"]["build_job_overhead"])
        qualify = next(s for s in self.jobs["build"]["steps"] if s.get("name") == "qualify")["run"]
        self.assertIn("src.tar.gz", qualify)
        self.assertIn("src-${{ matrix.index }}", self.text)

    def test_the_licence_artifact_keeps_files_under_hidden_directories(self):
        # the m2-cpp audit: r1's license-<i> artifacts lost the licence files the screen copied from
        # dot-directories (.claude/, .github/, .circleci/): upload-artifact leaves hidden files out
        # unless asked, and CPP-7 ships every licence file with the corpus
        upload = next(s for s in self.jobs["screen"]["steps"]
                      if str(s.get("with", {}).get("name", "")).startswith("license-"))
        self.assertIs(upload["with"].get("include-hidden-files"), True)

    def test_a_sweep_refuses_to_start_during_qualification(self):
        # every qualify-m2-*.yml, this one included (ci/test_m2_qualify_open.py checks the guard)
        sweep = (ROOT / ".github" / "workflows" / "sweep.yml").read_text()
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", sweep)
        self.assertTrue((ROOT / ".github" / "workflows" / "qualify-m2-cpp.yml").is_file())
        image = (ROOT / ".github" / "workflows" / "image-lang.yml").read_text()
        self.assertIn("build/m2_qualify.py smoke", image)
        self.assertLess(image.index("m2_qualify.py smoke"), image.index('docker push "$img"'))


if __name__ == "__main__":
    unittest.main()
