"""m2-zig: the proposed rule, the candidate snapshot and the qualification (build/m2_zig_qualify.py).

Everything runs offline, as ci/test_m2_qualify.py does: repositories are local git repositories
served over file://, the Zig toolchain of the screen is a stub inside a tarball whose size and sha256
stand in for the rule's, and the image is a stub `docker` that prints what Zig 0.17.1's `zig build
--verbose` prints (the fragments below were captured from the real toolchain on 2026-12-21, those of 0.15.2
and 0.16.0 on 2026-12-22).
The screen runs under the open rule as build/m2_qualify.py reads it (#289): its effective budgets,
no cutoff, the licence GitHub detected, a licence file for every package in `zig-pkg/`.
"""
import collections
import copy
import importlib.util
import io
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEL = ROOT / "selection" / "m2-zig"
RULE = json.loads((SEL / "rule.json").read_text())


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sys.path.insert(0, str(ROOT / "build"))
mz = load(ROOT / "build" / "m2_zig_qualify.py", "m2_zig_qualify")
mq = mz.mq
measure_mod = load(ROOT / "build" / "m2_zig_measure.py", "m2_zig_measure")
tq = load(ROOT / "ci" / "test_m2_qualify.py", "test_m2_qualify_helpers")  # its repo and env helpers
te = load(ROOT / "ci" / "test_enumerate_created.py", "zig_test_enumerate_created")  # search stub
en = tq.en

MIT = tq.MIT
GPL = tq.GPL
MAIN = 'const std = @import("std");\n\npub fn main() void {\n    std.debug.print("hi\\n", .{});\n}\n'
BUILD_ZIG = 'const std = @import("std");\npub fn build(b: *std.Build) void {\n    _ = b;\n}\n'
ZON = '.{\n    .name = .t,\n    .version = "0.0.0",\n    .minimum_zig_version = "%s", // a comment\n' \
      '    .dependencies = .{ .d = .{ .url = "https://example.invalid//x.tar.gz", .hash = "N-x" } },\n}\n'

# measured with Zig 0.17.1 (aarch64-linux, in a container): what --verbose and the errors look like
LOG_OK = """info(verbose): /opt/zig/zig build-exe --cache-dir /out/.zig-local-cache --global-cache-dir /out/.zig-global-cache --build-root . --zig-lib-dir /opt/zig/lib --name configurer -fsingle-threaded --dep @build --dep @dependencies -Mroot=/opt/zig/lib/compiler/configurer.zig --listen=-
info(verbose): /opt/zig/zig build-exe -Odebug -target x86_64-linux-gnu -mcpu baseline --dep p1 -Mroot=src/main.zig -target x86_64-linux-gnu -mcpu baseline -Mp1=src/root.zig --cache-dir /out/.zig-local-cache --global-cache-dir /out/.zig-global-cache --build-root . --name p1 --zig-lib-dir /opt/zig/lib/ --listen=-
info(verbose): install -C /out/.zig-local-cache/o/11839d644bb80a2d17b4cb20e1584a62/p1 /out/prefix/bin/p1
"""
LOG_INVALID = """error: invalid option: "optimize"
error: invalid option: "target"
info: to access the help menu: zig build -h
error: configure command exited with code 1: /out/.zig-local-cache/o/d664/configurer --zig /opt/zig/zig --build-root /src -Dtarget=x86_64-linux-gnu -Doptimize=fast
"""
LOG_SCRIPT = """build.zig:3:51: error: no field named 'root_source_file' in struct 'Build.ExecutableOptions'
    const exe = b.addExecutable(.{ .name = "p4", .root_source_file = b.path("src/main.zig") });
/opt/zig/lib/std/Build.zig:559:31: note: struct declared here
"""
LOG_PANIC = """panic: unable to find module "dep1"
error: configure command terminated with signal ABRT: /out/.zig-local-cache/o/03a2/configurer --zig /opt/zig/zig
"""
# measured with Zig 0.15.2 and 0.16.0 (2026-12-22): no `info(verbose): `, the old mode names, a tree on failure
LOG_OK_015 = """/opt/zig-0.15.2/zig build-exe -ODebug -target aarch64-linux-gnu -mcpu baseline --dep tiny -Mroot=/src/src/main.zig -Mtiny=/out/.zig-global-cache/p/N-V-x/pkg.zig --cache-dir /out/.zig-local-cache --global-cache-dir /out/.zig-global-cache --name p1 --zig-lib-dir /opt/zig-0.15.2/lib/ --listen=-
install -C /out/.zig-local-cache/o/fe046c057ff0539af81563be3ced57c1/p1 /out/prefix/bin/p1
"""
LOG_FAILED_016 = """/opt/zig-0.16.0/zig build-exe -ODebug -target aarch64-linux-gnu -mcpu baseline -Mroot=/src/src/main.zig --name p1 --listen=-
install
+- install p1
   +- compile exe p1 Debug aarch64-linux-gnu 1 errors
src/main.zig:12:12: error: use of undeclared identifier 'aa'
error: 1 compilation errors
failed command: /opt/zig-0.16.0/zig build-exe -ODebug -target aarch64-linux-gnu --name p1 --listen=-
error: the following build command failed with exit code 1:
/out/.zig-local-cache/o/c350/build /opt/zig-0.16.0/zig /opt/zig-0.16.0/lib /src --seed 0 install
"""
LOG_INVALID_016 = """error: invalid option: -Doptimize
error:   access the help menu with 'zig build -h'
error: the following build command failed with exit code 1:
"""
LOG_PANIC_016 = """thread 42 panic: no dependency named 'nodep' in '/src/build.zig.zon'. All packages used in build.zig must be declared in this file
error: the following build command crashed:
"""
LOG_SRC = """install
+- install p4
   +- compile exe p4 fast x86_64-linux-gnu 1 errors
src/main.zig:1:37: error: expected type 'u32', found '*const [1:0]u8'
error: 1 compilation errors
"""
FETCH_404 = "./build.zig.zon:1:105: error: bad HTTP response code: '404 Not Found'\n"
FETCH_HASH = "./build.zig.zon:1:204: error: hash mismatch: manifest declares N-V-a but the fetched package has N-V-b\n"
FETCH_NET = "./build.zig.zon:1:105: error: server connection failed: UnknownHostName\n"
FETCH_503 = "./build.zig.zon:1:105: error: bad HTTP response code: '503 Service Unavailable'\n"


def cand(index, name, commit, **kw):
    return tq.cand(index, name, commit, **kw)


# ---- the stub Zig of the screen (a fetch), inside a tarball the test rule pins -------------------------

FAKE_ZIG = r'''#!/usr/bin/env python3
import os, sys
VERSION = "@VERSION@"
assert sys.argv[1:] == ["build", "--fetch=all", "--color", "off"], sys.argv
calls = os.environ.get("FAKE_ZIG_CALLS")
if calls:
    open(calls, "a").write(f"fetch {VERSION}\n")
for k in ("ZIG_GLOBAL_CACHE_DIR", "ZIG_LOCAL_CACHE_DIR"):
    assert not os.environ[k].startswith(os.getcwd()), "a cache inside the tree"
assert "ZIG_LOCAL_PKG_DIR" not in os.environ
mode = os.environ.get("FAKE_FETCH", "ok")
if mode == "slow":
    import time
    time.sleep(60)
msgs = {"404": "./build.zig.zon:1:105: error: bad HTTP response code: '404 Not Found'",
        "hash": "./build.zig.zon:1:204: error: hash mismatch: manifest declares N-V-a but the fetched package has N-V-b",
        "net": "./build.zig.zon:1:105: error: server connection failed: UnknownHostName",
        "503": "./build.zig.zon:1:105: error: bad HTTP response code: '503 Service Unavailable'"}
if mode == "zip":  # measured: 0.16.0 saves a .zip package in the global cache's tmp/ without creating it
    if VERSION == "0.16.0" and not os.path.isdir(os.path.join(os.environ["ZIG_GLOBAL_CACHE_DIR"], "tmp")):
        print("./build.zig.zon:8:42: error: failed to create temporary zip file: FileNotFound", file=sys.stderr)
        sys.exit(1)
    mode = "ok"
if mode in msgs:
    print(msgs[mode], file=sys.stderr)
    sys.exit(1)
# 0.15 keeps the packages in the global cache's p/, 0.16 and later in the build root's zig-pkg/
top = os.path.join(os.environ["ZIG_GLOBAL_CACHE_DIR"], "p") if VERSION.startswith("0.15.") else "zig-pkg"
pkg = os.path.join(top, "N-V-__8AApkg")
os.makedirs(pkg, exist_ok=True)
open(os.path.join(pkg, "build.zig"), "w").write("// package\n")
if mode == "ok":
    open(os.path.join(pkg, "LICENSE"), "w").write(open(os.environ["FAKE_MIT"]).read())
elif mode == "odd":
    open(os.path.join(pkg, "COPYING"), "w").write("no known licence text\n")
elif mode == "stray":
    open(os.path.join(pkg, "LICENSE"), "w").write(open(os.environ["FAKE_MIT"]).read())
    open(os.path.join(top, "LICENSE"), "w").write(open(os.environ["FAKE_MIT"]).read())
'''


def zig_tarball(path, version="0.17.1"):
    data = FAKE_ZIG.replace("@VERSION@", version).encode()
    with tarfile.open(path, "w:xz") as t:
        ti = tarfile.TarInfo(f"zig-x86_64-linux-{version}/zig")
        ti.size, ti.mode = len(data), 0o755
        t.addfile(ti, io.BytesIO(data))
    return path


class ZigCase(tq.RepoCase):
    def setUp(self):
        super().setUp()
        t = Path(self.tmp.name)
        self.toolchains = t / "toolchains"
        self.toolchains.mkdir()
        # the rule as the driver runs it: checked, with its effective (large-repository) budgets
        self.rule = mq.effective_rule(mq.check_rule(copy.deepcopy(RULE)))
        for r in self.rule["zig"]["releases"]:
            p = zig_tarball(self.toolchains / f"zig-{r['version']}.tar.xz", r["version"])
            r.update(size=os.path.getsize(p), sha256=mq.sha256_file(p))
        (t / "MIT.txt").write_text(MIT)
        self.calls = t / "zig-calls"
        self.env3 = tq.mock_env(FAKE_MIT=str(t / "MIT.txt"), FAKE_ZIG_CALLS=str(self.calls))
        self.env3.__enter__()

    def tearDown(self):
        self.env3.__exit__(None, None, None)
        os.environ.pop("FAKE_FETCH", None)
        super().tearDown()

    def screen(self, name, files, fetch="ok", toolchains=None, rule=None, date="2026-02-01T00:00:00+00:00",
               commit_date="2026-12-01T00:00:00Z", **kw):
        os.environ["FAKE_FETCH"] = fetch
        head = tq.make_repo(self.base, name, files, date=date)
        c = {**cand(0, name, head, **kw), "band": "50-499", "band_index": 0, "commit_date": commit_date}
        return mz.screen(rule or self.rule, c, str(self.out / name), str(self.work / name),
                         str(self.out / f"{name}-tree"), str(toolchains or self.toolchains))


def project(zon="0.17.0", **extra):
    files = {"build.zig": BUILD_ZIG, "src/main.zig": MAIN, "LICENSE": MIT}
    if zon is not None:
        files["build.zig.zon"] = ZON % zon
    files.update(extra)
    return files


class ScreenTest(ZigCase):
    def test_a_project_and_its_packages_are_screened_and_packed(self):
        v = self.screen("ok", project())
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["zon"], {"minimum_zig_version": "0.17.0", "fit": "ok", "url_dependencies": 1,
                                    "path_dependencies": 0, "lazy_dependencies": 0})
        self.assertEqual(v["packages"], ["N-V-__8AApkg"])
        self.assertEqual((v["band"], v["band_index"]), ("50-499", 0))
        # every package's licence files are recorded through dependency_licenses, unread
        dep = v["dependency_license_record"]
        self.assertEqual(dep["dependencies"]["N-V-__8AApkg"]["dir"], "zig-pkg/N-V-__8AApkg")
        self.assertEqual(dep["dependencies"]["N-V-__8AApkg"]["files"], ["zig-pkg/N-V-__8AApkg/LICENSE"])
        self.assertEqual(dep["outside_every_dependency"], [])
        self.assertNotIn("package_licenses", v)
        self.assertIn("zig-pkg/N-V-__8AApkg/LICENSE", v["license_files"])
        # the build jobs get the tree with the packages in Zig's own place, zig-pkg/
        dest = self.work / "unpacked"
        self.assertTrue(mq.unpack_tree(str(self.out / "ok-tree" / "src.tar.gz"), v["tree_sha256"], str(dest)))
        self.assertTrue((dest / "zig-pkg" / "N-V-__8AApkg" / "build.zig").is_file())

    def test_package_failures(self):
        v = self.screen("nolic", project(), fetch="nolicense")
        self.assertEqual((v["result"], v["why"]), ("dependency_license_missing", ["N-V-__8AApkg"]))
        # a package's licence text is not read: an unclassifiable one passes, is recorded and ships
        v = self.screen("odd", project(), fetch="odd")
        self.assertEqual(v["result"], "screened", v)
        dep = v["dependency_license_record"]
        self.assertEqual(dep["dependencies"]["N-V-__8AApkg"]["files"], ["zig-pkg/N-V-__8AApkg/COPYING"])
        self.assertTrue((self.out / "odd" / "zig-pkg" / "N-V-__8AApkg" / "COPYING").is_file())
        # a licence file in zig-pkg/ that is no package's is recorded
        v = self.screen("stray", project(), fetch="stray")
        self.assertEqual((v["result"], v["dependency_license_record"]["outside_every_dependency"]),
                         ("screened", ["zig-pkg/LICENSE"]))
        # what Zig attributes to the manifest is the candidate's, decided at once
        for mode, msg in (("404", FETCH_404), ("hash", FETCH_HASH)):
            self.calls.write_text("")
            v = self.screen(f"dep{mode}", project(), fetch=mode)
            self.assertEqual((v["result"], mq.kind(v["result"])), ("dependency_unavailable", "candidate"))
            self.assertEqual(v["why"], [msg.split(": error: ")[1].strip()])
            self.assertEqual(self.calls.read_text().count("fetch"), 1)
        # a network failure is retried, then infrastructure
        for mode in ("net", "503"):
            self.calls.write_text("")
            v = self.screen(f"dep{mode}", project(), fetch=mode)
            self.assertEqual((v["result"], mq.kind(v["result"])), ("dependency_fetch_failed", "infrastructure"))
            self.assertEqual(self.calls.read_text().count("fetch"), 3)

    def test_zig_gates(self):
        self.assertEqual(self.screen("newer", project(zon="0.18.0-dev.1926+f34eb1057"))["result"],
                         "zig_version_mismatch")
        self.assertEqual(self.screen("same", project(zon="0.17.1"))["result"], "screened")
        self.assertEqual(self.screen("older", project(zon="0.15.2"))["zon"]["fit"], "ok")
        files = project()
        del files["build.zig"]
        self.assertEqual(self.screen("nobuild", files)["result"], "no_build_zig")
        lib = project(**{"src/main.zig": "pub fn add(a: u32, b: u32) u32 { return a + b; }\n",
                         "vendor/x/main.zig": MAIN, "zig-pkg/y/main.zig": MAIN})
        self.assertEqual(self.screen("lib", lib)["result"], "no_main")
        self.assertEqual(self.screen("cabi", project(**{"src/main.zig": "export fn main() c_int { return 0; }\n"}))["result"],
                         "screened")
        # no build.zig.zon: no package to fetch, the toolchain is not even unpacked
        self.calls.write_text("")
        v = self.screen("nozon", project(zon=None), toolchains=self.work / "absent")
        self.assertEqual((v["result"], v["zon"], v["packages"]), ("screened", None, []))
        self.assertEqual(self.calls.read_text(), "")

    def test_the_open_scope_no_cutoff_and_the_osi_keys(self):
        # created and root-committed long before the superseded 2026-01-01 cutoff: screened, dated
        v = self.screen("old", project(), date="2010-03-01T00:00:00+00:00", created="2009-12-01T00:00:00Z")
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["repo_created_at"], v["root_commit_at"]), ("2009-12-01T00:00:00Z", "2010-03-01T00:00:00Z"))
        # a GitHub licence that is not one of the rule's OSI ids, or one GitHub did not identify
        self.assertEqual(self.screen("cc0", project(), lic="CC0-1.0")["result"], "license_not_osi")
        self.assertEqual(self.screen("other", project(), lic="NOASSERTION")["result"], "license_not_osi")
        # a copyleft project passes; a project without a licence file does not, whatever its packages hold
        self.assertEqual(self.screen("gplproj", project(LICENSE=GPL), lic="GPL-3.0")["result"], "screened")
        files = project()
        del files["LICENSE"]
        self.assertEqual(self.screen("nolicence", files)["result"], "no_license_text")

    def test_a_package_fetch_over_the_screen_budget_is_the_candidates_verdict(self):
        # M2-D23: the fetch ran out of the screen budget (the clone took far less than it)
        rule = copy.deepcopy(self.rule)
        rule["budget_s"].update(screen=3, fetch=1)
        v = self.screen("slow", project(), fetch="slow", rule=rule)
        self.assertEqual((v["result"], mq.kind(v["result"]), v["budget"], v["stage"]),
                         ("budget_exceeded", "candidate", "screen", "package_fetch"))
        # inside the budget, a network failure stays infrastructure (test_package_failures)

    def test_the_toolchain_must_be_the_rules(self):
        release = self.rule["zig"]["releases"][-1]
        good = self.toolchains / "zig-0.17.1.tar.xz"
        self.assertIsNone(mz.check_tarball(release, str(good)))
        with open(good, "ab") as f:
            f.write(b"\0")
        v = self.screen("tc", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("toolchain_failed", "infrastructure"))
        self.assertIn("size", v["why"])
        # only the release the candidate gets is unpacked
        self.assertEqual(self.screen("tc16", project(zon="0.16.0"))["result"], "screened")

    def test_a_candidate_gets_one_release_from_its_own_manifest(self):
        for zon, want in (("0.17.0", "0.17.1"), ("0.17.1", "0.17.1"), ("0.17.0-dev.857+2b2b85c5f", "0.17.1"),
                          ("0.16.0", "0.16.0"), ("0.16.0-dev.2535+b5bd49460", "0.16.0"), ("0.15.1", "0.15.2"),
                          ("0.14.0", "0.15.2")):
            self.calls.write_text("")
            v = self.screen("z" + re.sub(r"\W", "_", zon), project(zon=zon))
            self.assertEqual((v["result"], v["zig_release"]), ("screened", {"version": want, "by": "minimum_zig_version"}), zon)
            self.assertEqual(self.calls.read_text(), f"fetch {want}\n")  # that release alone, once
            self.assertEqual(v["packages"], ["N-V-__8AApkg"])
        # no minimum: the commit date of the pin decides, read from the snapshot
        v = self.screen("nomin", project(zon=None), commit_date="2026-05-01T00:00:00Z")
        self.assertEqual((v["result"], v["zig_release"]), ("screened", {"version": "0.16.0", "by": "commit_date"}))

    def test_a_zip_package_is_fetched_with_every_release(self):
        for zon in ("0.15.2", "0.16.0", "0.17.1"):
            v = self.screen("zip" + zon.replace(".", ""), project(zon=zon), fetch="zip")
            self.assertEqual((v["result"], v["packages"]), ("screened", ["N-V-__8AApkg"]), v)

    def test_the_packages_of_0_15_travel_in_zig_pkg_like_the_others(self):
        v = self.screen("p15", project(zon="0.15.2"))
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["dependency_license_record"]["dependencies"]["N-V-__8AApkg"]["files"],
                         ["zig-pkg/N-V-__8AApkg/LICENSE"])
        dest = self.work / "unpacked15"
        self.assertTrue(mq.unpack_tree(str(self.out / "p15-tree" / "src.tar.gz"), v["tree_sha256"], str(dest)))
        self.assertTrue((dest / "zig-pkg" / "N-V-__8AApkg" / "build.zig").is_file())
        # a zig-pkg/ of the project's own is never overwritten
        v = self.screen("own15", project(zon="0.15.2", **{"zig-pkg/mine.txt": "x\n"}))
        self.assertEqual(v["result"], "dependency_unavailable")

    def open_snapshot(self, d, heads):
        """An open snapshot of three Zig repositories, one per band, written as enumerate_created.py
        writes one, each pinned to the local repository's head `heads[name]`."""
        repos = []
        for i, (name, stars) in enumerate((("owner/small", 60), ("owner/mid", 600), ("owner/big", 6000))):
            repos.append({"full_name": name, "stargazers_count": stars, "license": {"key": "mit", "spdx_id": "MIT"},
                          "created_at": "2012-01-01T00:00:00Z", "pushed_at": "2026-11-01T00:00:00Z", "size": 1000,
                          "default_branch": "main", "language": "Zig", "html_url": "https://github.com/x",
                          "fork": False, "archived": False, "is_template": False})

        def lookup(names):
            return {n: {"nameWithOwner": n, "defaultBranchRef": {"name": "main", "target": {
                "oid": heads.get(n, "0" * 40), "committedDate": "2026-12-01T00:00:00Z"}}} for n in names}

        now = "2026-12-21T00:00:00Z"
        final, excluded, log, counts, per = en.build_open(copy.deepcopy(self.rule), te.Search(repos), lookup, te.M1, now)
        head = {"corpus": self.rule["corpus"], "snapshot": now, "rule": "selection/m2-zig/rule.json",
                "window": self.rule["candidates"], "popularity_strata": self.rule["popularity_strata"], "api": "stub",
                "counts": counts, "bands": per}
        en.write_open(str(d), head, final, excluded, log)

    def test_the_commands_read_the_audited_snapshot_and_decide_keeps_the_zig_measurements(self):
        head = tq.make_repo(self.base, "small", project())
        d = Path(self.tmp.name)
        self.open_snapshot(d / "snap", {"owner/small": head})
        (d / "rule.json").write_text(json.dumps(self.rule))
        env = dict(os.environ, GITHUB_RUN_ID="11", FB_WORK=str(self.work / "w"), FB_ZIG_TOOLCHAINS=str(self.toolchains),
                   FAKE_FETCH="ok")

        def run(*a):
            return subprocess.run([sys.executable, str(ROOT / "build" / "m2_zig_qualify.py"), *a],
                                  capture_output=True, text=True, env=env)

        i = next(r["index"] for r in mq.load_candidates(str(d / "snap"), self.rule)["repos"] if r["full_name"] == "owner/small")
        # a candidate list that is not the rule's audited open snapshot is refused (fail closed)
        (d / "c.json").write_text(json.dumps({"repos": [cand(0, "small", head)]}))
        p = run("screen", str(d / "rule.json"), str(d / "c.json"), "0", str(d / "v" / "screen-0"), str(d / "tree"))
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("not an open snapshot", p.stderr)
        p = run("screen", str(d / "rule.json"), str(d / "snap"), str(i), str(d / "v" / f"screen-{i}"), str(d / "tree"))
        self.assertEqual(p.returncode, 0, p.stderr)
        s = json.loads((d / "v" / f"screen-{i}" / "screen.json").read_text())
        self.assertEqual((s["result"], s["band"]), ("screened", "50-499"), s)
        (d / "w.json").write_text(json.dumps([{"index": i, "repo": "owner/small", "band": "50-499"}]))
        p = run("decide", str(d / "rule.json"), str(d / "snap"), str(d / "v"), "--out", str(d / "o"),
                "--window", str(d / "w.json"))
        self.assertEqual(p.returncode, 0, p.stderr)
        rec = json.loads((d / "o" / "qualification.jsonl").read_text())
        # screened, no build record of this run: an unfinished build is infrastructure, retried
        self.assertEqual((rec["final"], rec["attempts"][0]["result"]), (False, "unfinished"))
        self.assertEqual((rec["band"], rec["band_index"]), ("50-499", 0))
        self.assertEqual(rec["zon"]["minimum_zig_version"], "0.17.0")
        self.assertEqual(rec["zig_release"], {"version": "0.17.1", "by": "minimum_zig_version"})
        self.assertEqual(rec["packages"], ["N-V-__8AApkg"])
        self.assertTrue(rec["build_zig"])
        self.assertIn("N-V-__8AApkg", rec["dependency_license_record"]["dependencies"])
        dec = json.loads((d / "o" / "decision.json").read_text())
        self.assertEqual((dec["state"], list(dec["bands"])), ("needs_more", ["50-499", "500-4999", ">=5000"]))
        # plan is the shared driver's: a proposed rule opens no window
        p = run("plan", str(d / "rule.json"), str(d / "snap"), "3")
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("proposed", p.stderr)


# ---- the stub image of the builds ---------------------------------------------------------------------

FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, sys, time
a = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps(a) + "\n")
if a[:2] == ["rm", "-f"]:
    sys.exit(0)
assert a[:2] == ["run", "--rm"], a
a = a[2:]
mounts, ro, i = {}, set(), 0
while a[i].startswith("-"):
    if a[i] == "-v":
        parts = a[i + 1].split(":")
        mounts[parts[1]] = parts[0]
        if parts[2:] == ["ro"]:
            ro.add(parts[1])
    i += 2
image, a = a[i], a[i + 1:]
E = os.environ.get
def elf(machine):
    head = bytearray(64)
    head[:4] = b"\x7fELF"; head[4] = 2; head[5] = 1
    head[16:18] = (2).to_bytes(2, "little"); head[18:20] = machine.to_bytes(2, "little")
    return bytes(head) + b"code"
OPT = "/opt/zig-"
LINK = '[ ! -d /src/zig-pkg ] || { mkdir -p /out/.zig-global-cache && ln -s /src/zig-pkg /out/.zig-global-cache/p; } && '
if len(a) == 2 and a[0].startswith(OPT) and a[1] == "version":
    print(E("FAKE_ZIG_VERSION", a[0][len(OPT):-len("/zig")]))
elif a[:2] == ["sh", "-c"] and a[2].endswith('cd /src && exec "$@"'):
    assert "/src" in ro, "the tree must be read-only"
    zig = a[9]
    version = zig[len(OPT):-len("/zig")]
    old = not version.startswith("0.17.")
    assert a[2] == (LINK if version.startswith("0.15.") else "") + 'cd /src && exec "$@"', a
    t = a[4:]
    assert t[0] == "env" and t[3] == "timeout" and t[5:8] == [zig, "build", "install"], t
    target = t[8][len("-Dtarget="):]
    said = t[9][len("-Doptimize="):]
    names = {"Debug": "debug", "ReleaseSafe": "safe", "ReleaseFast": "fast"} if old else {m: m for m in ("debug", "safe", "fast")}
    mode = names[said]
    seed = ["--seed", "0"] if old else ["--seed=0"]
    assert t[10:] == ["--prefix", "/out/prefix", *seed, "--verbose", "--color", "off", "--summary", "none"], t
    info = "" if old else "info(verbose): "
    out = mounts["/out"]
    arch = target.split("-")[0]
    key = f"{arch}-{mode}"
    if key == E("FAKE_SLEEP"):
        time.sleep(30)
    if key == E("FAKE_RC"):
        sys.exit(int(E("FAKE_RC_CODE")))
    logs = {"FAKE_NOOPT": """error: invalid option: "optimize"\nerror: configure command exited with code 1: x\n""",
            "FAKE_SCRIPT": """build.zig:3:51: error: no field named 'root_source_file' in struct 'Build.ExecutableOptions'\n""",
            "FAKE_SRCERR": """src/main.zig:1:37: error: expected type 'u32', found '*const [1:0]u8'\nerror: 1 compilation errors\n"""}
    for k, text in logs.items():
        if key == E(k):
            sys.stdout.write(text)
            sys.exit(1)
    o = ("-OReleaseSmall" if old else "-Osmall") if key == E("FAKE_HARDMODE") else f"-O{said}"
    tgt = [] if key == E("FAKE_HOST") else ["-target", target, "-mcpu", "baseline"]
    print(f"{info}{zig} build-exe --cache-dir /out/.zig-local-cache --name configurer --listen=-")
    print(f"{info}{zig} build-exe " + " ".join([o, *tgt, "-Mroot=src/main.zig", "--name", "prog", "--listen=-"]))
    if key == E("FAKE_NOEXE"):
        sys.exit(0)
    src = "/src/prebuilt/prog" if key == E("FAKE_PREBUILT") else "/out/.zig-local-cache/o/abc/prog"
    print(f"{info}install -C {src} /out/prefix/bin/prog")
    os.makedirs(out + "/prefix/bin", exist_ok=True)
    if key == E("FAKE_BINLINK"):
        os.symlink(E("FAKE_RUNNER_FILE"), out + "/prefix/bin/prog")
    else:
        wrong = key == E("FAKE_WRONGARCH")
        m = 62 if (arch == "x86_64") != wrong else 183
        open(out + "/prefix/bin/prog", "wb").write(elf(m) + (b"\0" * 4096 if key == E("FAKE_BIG") else b""))
    open(out + "/prefix/bin/README", "w").write("not an executable\n")
elif a[:3] == ["timeout", a[1], "python3"] and a[4] == "/fb/m2_zig_measure.py":
    assert "/in" in ro and "/fb/m2_zig_measure.py" in ro
    binsdir = mounts["/in"]
    if "/snap/" not in binsdir:
        sys.exit("measured a directory the candidate wrote")
    name = os.path.basename(os.path.dirname(binsdir)).replace("aarch64-", "aarch64-")
    arch = "aarch64" if name.startswith("aarch64-") else "x86_64"
    mode = name.rsplit("-", 1)[1]
    key = f"{arch}-{mode}"
    if key == E("FAKE_MEASURE_ERR"):
        sys.exit(2)
    sep = a.index("--")
    bins = []
    for p in a[sep + 1:]:
        data = open(os.path.join(binsdir, os.path.basename(p)), "rb").read()
        m = int.from_bytes(data[18:20], "little")
        n = int(E("FAKE_FUNCS_" + key.replace("-", "_"), E("FAKE_FUNCS", "80")))
        bins.append({"file": os.path.basename(p), "machine": {62: "EM_X86_64", 183: "EM_AARCH64"}[m],
                     "type": "ET_EXEC", "dwarf_cus": 0 if key == E("FAKE_NODWARF") else 2, "rela_text": False,
                     "backend": "llvm", "sites": [f"/src/src/main.zig:{k}:f{k}" for k in range(n)]})
    print(json.dumps({"binaries": bins}))
elif a[0] == "fb_postbuild":
    d = mounts["/out"]
    os.makedirs(d + "/stripped", exist_ok=True)
    for f in os.listdir(d + "/bin"):
        open(d + "/stripped/" + f, "wb").write(open(d + "/bin/" + f, "rb").read())
    json.dump([{"file": f, "problems": []} for f in os.listdir(d + "/bin")], open(d + "/postbuild.json", "w"))
else:
    sys.exit(f"unexpected command {a}")
'''

IMAGE = "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "b" * 64


class BuildCase(tq.RepoCase):
    def setUp(self):
        super().setUp()
        t = Path(self.tmp.name)
        (t / "docker").write_text(FAKE_DOCKER)
        (t / "docker").chmod(0o755)
        self.log = t / "docker.log"
        src = t / "tree-src"
        (src / "src").mkdir(parents=True)
        (src / "src" / "main.zig").write_text(MAIN)
        (src / "build.zig").write_text(BUILD_ZIG)
        self.tree = t / "tree" / "src.tar.gz"
        self.sha = mq.pack_tree(str(src), str(self.tree))
        (t / "runner-file").write_text("runner\n")
        self.env2 = tq.mock_env(FB_DOCKER=str(t / "docker"), FB_IMAGE=IMAGE, FAKE_LOG=str(self.log),
                                FAKE_RC_CODE="125", FAKE_RUNNER_FILE=str(t / "runner-file"))
        self.env2.__enter__()

    def tearDown(self):
        self.env2.__exit__(None, None, None)
        for k in list(os.environ):
            if k.startswith("FAKE_"):
                os.environ.pop(k, None)
        super().tearDown()

    def build(self, arch="aarch64", rule=RULE, sha=None, commit_date="2026-12-01T00:00:00Z"):
        self.n = getattr(self, "n", 0) + 1
        out, work = self.out / f"job{self.n}", self.work / f"job{self.n}"
        return mz.build(rule, {**cand(0, "p", "c" * 40), "commit_date": commit_date}, arch, str(out), str(work), str(self.tree), sha or self.sha)

    def calls(self):
        return [json.loads(l) for l in self.log.read_text().splitlines()]


class BuildTest(BuildCase):
    def test_every_mode_offline_confined_measured_and_strip_verified(self):
        v = self.build()
        self.assertEqual(v["result"], "qualifies", v)
        self.assertEqual(list(v["builds"]), ["aarch64-zig-debug", "aarch64-zig-safe", "aarch64-zig-fast"])
        self.assertEqual(v["zig"], "0.17.1")
        b = v["builds"]["aarch64-zig-debug"]
        self.assertEqual((b["project_zig_functions"], b["binaries"], b["stripped"]), (80, ["prog"], True))
        self.assertEqual(b["flags"]["prog"]["commands"], [{"O": ["debug"], "target": ["aarch64-linux-gnu"]}])
        self.assertEqual(b["measure"][0]["machine"], "EM_AARCH64")
        runs = [c for c in self.calls() if c[0] == "run"]
        for c in runs:
            j = " ".join(c)
            for flag in ("--network none", "--cap-drop ALL", "--security-opt no-new-privileges",
                         f"--user {os.getuid()}:{os.getgid()}", "--pids-limit 4096", "--memory 12g"):
                self.assertIn(flag, j)
        builds = [c for c in runs if "install" in c and "/opt/zig-0.17.1/zig" in c]
        self.assertEqual([next(a for a in c if a.startswith("-Doptimize=")) for c in builds],
                         ["-Doptimize=debug", "-Doptimize=safe", "-Doptimize=fast"])
        self.assertTrue(all("-Dtarget=aarch64-linux-gnu" in c for c in builds))
        self.assertEqual(len([c for c in runs if "fb_postbuild" in c]), 3)
        self.log.write_text("")
        x = self.build("x86_64")
        self.assertEqual((x["result"], list(x["builds"])[0]), ("qualifies", "zig-debug"))
        self.assertEqual(x["builds"]["zig-fast"]["measure"][0]["machine"], "EM_X86_64")
        builds = [c for c in self.calls() if "/opt/zig-0.17.1/zig" in c and "install" in c]
        self.assertEqual(len(builds), 3)
        self.assertTrue(all("-Dtarget=x86_64-linux-gnu" in c for c in builds))

    def test_each_release_builds_with_its_own_option_names(self):
        for version, date, names in (("0.16.0", "2026-05-01T00:00:00Z", ["Debug", "ReleaseSafe", "ReleaseFast"]),
                                     ("0.15.2", "2025-09-01T00:00:00Z", ["Debug", "ReleaseSafe", "ReleaseFast"])):
            self.log.write_text("")
            v = self.build(commit_date=date)
            self.assertEqual((v["result"], v["zig"]), ("qualifies", version), v)
            # the builds and their records keep the rule's mode names, whatever the release calls them
            self.assertEqual(list(v["builds"]), ["aarch64-zig-debug", "aarch64-zig-safe", "aarch64-zig-fast"])
            self.assertEqual([b["mode"] for b in v["builds"].values()], ["debug", "safe", "fast"])
            builds = [c for c in self.calls() if f"/opt/zig-{version}/zig" in c and "install" in c]
            self.assertEqual([next(a for a in c if a.startswith("-Doptimize=")) for c in builds],
                             [f"-Doptimize={n}" for n in names])
            self.assertFalse([c for c in self.calls() if any(a.startswith("/opt/zig-0.17") for a in c)])
            os.environ["FAKE_HARDMODE"] = "aarch64-debug"
            self.assertEqual(self.build(commit_date=date)["result"], "flags_not_applicable")
            os.environ.pop("FAKE_HARDMODE")

    def test_the_function_minimum_is_inclusive_and_counted_on_debug_only(self):
        os.environ["FAKE_FUNCS"] = "50"
        self.assertEqual(self.build()["result"], "qualifies")
        os.environ["FAKE_FUNCS_aarch64_debug"] = "49"
        self.log.write_text("")
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("too_few_functions", "aarch64-zig-debug"))
        self.assertFalse([c for c in self.calls() if "-Doptimize=safe" in c])
        # the other modes are measured, not counted
        os.environ.pop("FAKE_FUNCS_aarch64_debug")
        os.environ["FAKE_FUNCS_aarch64_fast"] = "0"
        self.assertEqual(self.build()["result"], "qualifies")

    def test_each_gate_is_the_verdict_it_names(self):
        for env, want in (("FAKE_NOOPT", "flags_not_applicable"), ("FAKE_HARDMODE", "flags_not_applicable"),
                          ("FAKE_HOST", "flags_not_applicable"), ("FAKE_PREBUILT", "flags_not_applicable"),
                          ("FAKE_WRONGARCH", "flags_not_applicable"), ("FAKE_SCRIPT", "build_script_failed"),
                          ("FAKE_SRCERR", "build_failed"), ("FAKE_NOEXE", "no_exe_artifact"),
                          ("FAKE_BINLINK", "no_exe_artifact"), ("FAKE_NODWARF", "no_dwarf"),
                          ("FAKE_RC", "docker_error"), ("FAKE_MEASURE_ERR", "measure_failed")):
            os.environ[env] = "aarch64-safe"
            v = self.build()
            self.assertEqual((v["result"], v["failed_build"]), (want, "aarch64-zig-safe"), env)
            os.environ.pop(env)
        self.assertEqual(mq.kind("measure_failed"), "infrastructure")
        self.assertEqual(mq.kind("flags_not_applicable"), "candidate")
        os.environ.update(FAKE_RC="aarch64-safe", FAKE_RC_CODE="1")
        self.assertEqual(self.build()["result"], "build_failed")

    def test_output_is_bounded_and_a_build_over_budget_is_killed(self):
        rule = json.loads(json.dumps(RULE))
        rule["max_build_output_bytes"] = 2048
        os.environ["FAKE_BIG"] = "aarch64-debug"
        self.assertEqual(self.build(rule=rule)["result"], "output_too_large")
        os.environ.pop("FAKE_BIG")
        rule = json.loads(json.dumps(RULE))
        rule["budget_s"]["build"] = -118
        os.environ["FAKE_SLEEP"] = "aarch64-debug"
        v = self.build(rule=rule)
        self.assertEqual((v["result"], v["failed_build"]), ("build_timeout", "aarch64-zig-debug"))
        self.assertIn(["rm", "-f"], [c[:2] for c in self.calls()])

    def test_the_image_tree_and_toolchain_must_be_the_pinned_ones(self):
        self.assertEqual(self.build(sha="0" * 64)["result"], "tree_missing")
        os.environ["FAKE_ZIG_VERSION"] = "0.16.0"
        with self.assertRaises(SystemExit):
            self.build()
        os.environ.pop("FAKE_ZIG_VERSION")
        os.environ["FB_IMAGE"] = "ghcr.io/fission-systems/freshbench-build-lang:latest"
        with self.assertRaises(SystemExit):
            self.build()

    def test_smoke_builds_every_mode_on_every_architecture(self):
        os.environ["FAKE_FUNCS"] = "1"
        with tq.mock_env(FB_WORK=str(self.work / "smoke")):
            self.assertEqual(mz.smoke(RULE, str(ROOT / "build" / "m2_zig_smoke")), [])
            built = {(a, b) for c in self.calls() for a in c for b in c
                     if a.startswith("/opt/zig-") and b.startswith(("-Doptimize=", "-Dtarget="))}
            self.assertEqual(len(built), 3 * (3 + 2))  # every release, in every mode, for both targets
            os.environ["FAKE_NODWARF"] = "x86_64-fast"
            probs = mz.smoke(RULE, str(ROOT / "build" / "m2_zig_smoke"))
        self.assertEqual([p.split(" no_dwarf")[0] for p in probs],
                         ["0.15.2 zig-fast:", "0.16.0 zig-fast:", "0.17.1 zig-fast:"], probs)


class LogTest(unittest.TestCase):
    def test_failures_are_read_from_zigs_own_messages(self):
        self.assertEqual(mz.failure(LOG_INVALID)[0], "flags_not_applicable")
        self.assertEqual(mz.failure(LOG_SCRIPT)[0], "build_script_failed")
        self.assertEqual(mz.failure(LOG_PANIC)[0], "build_script_failed")
        why, errs = mz.failure(LOG_SRC)
        self.assertEqual(why, "build_failed")
        self.assertEqual(errs[0], "src/main.zig:1:37: error: expected type 'u32', found '*const [1:0]u8'")

    def test_the_older_releases_messages(self):
        self.assertEqual(mz.failure(LOG_INVALID_016)[0], "flags_not_applicable")
        self.assertEqual(mz.failure(LOG_PANIC_016)[0], "build_script_failed")
        self.assertEqual(mz.failure(LOG_FAILED_016)[0], "build_failed")
        self.assertEqual(mz.installs(LOG_OK_015),
                         {"/out/prefix/bin/p1": "/out/.zig-local-cache/o/fe046c057ff0539af81563be3ced57c1/p1"})
        self.assertEqual(mz.compile_flags(LOG_OK_015, "p1"), [{"O": ["Debug"], "target": ["aarch64-linux-gnu"]}])
        # the command repeated after `failed command: ` is not a second compile
        self.assertEqual(len(mz.compile_flags(LOG_FAILED_016, "p1")), 1)

    def test_installed_files_and_the_flags_they_were_compiled_with(self):
        self.assertEqual(mz.installs(LOG_OK), {"/out/prefix/bin/p1": "/out/.zig-local-cache/o/11839d644bb80a2d17b4cb20e1584a62/p1"})
        self.assertEqual(mz.compile_flags(LOG_OK, "p1"),
                         [{"O": ["debug"], "target": ["x86_64-linux-gnu", "x86_64-linux-gnu"]}])
        self.assertEqual(mz.compile_flags(LOG_OK, "configurer"), [{"O": [], "target": []}])
        self.assertEqual(mz.compile_flags(LOG_OK, "absent"), [])
        old_style = "info(verbose): /opt/zig/zig build-exe -O ReleaseFast -Mroot=a.zig --name x\n"
        self.assertEqual(mz.compile_flags(old_style, "x"), [{"O": ["ReleaseFast"], "target": []}])


class ZonTest(unittest.TestCase):
    def test_versions_order_as_semver(self):
        k = mz.version_key
        self.assertLess(k("0.17.0"), k("0.17.1"))
        self.assertLess(k("0.17.1-dev.5+abc"), k("0.17.1"))
        self.assertGreater(k("0.18.0-dev.1926+f34eb1057"), k("0.17.1"))
        self.assertLess(k("0.9.9"), k("0.10.0"))
        self.assertIsNone(k("0.17"))
        self.assertIsNone(k(None))

    def test_comments_go_and_strings_stay(self):
        text = '.{ .url = "https://a//b", // c "x"\n .min = "1" }'
        self.assertEqual(mz.strip_comments(text), '.{ .url = "https://a//b", \n .min = "1" }')
        self.assertEqual(mz.strip_comments('"a\\"//b" //z'), '"a\\"//b" ')

    def test_the_manifest_record(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertIsNone(mz.read_zon(d, "0.17.1"))
            p = Path(d) / "build.zig.zon"
            for want, fit in (("0.17.1", "ok"), ("0.18.0", "newer"), ("zero", "unparsable")):
                p.write_text(ZON % want)
                self.assertEqual(mz.read_zon(d, "0.17.1")["fit"], fit)
            p.write_text('.{ .name = .x, // .minimum_zig_version = "9.0.0",\n .dependencies = .{ .a = .{ .path = "a", .lazy = true } } }')
            self.assertEqual(mz.read_zon(d, "0.17.1"), {"minimum_zig_version": None, "fit": "undeclared",
                                                        "url_dependencies": 0, "path_dependencies": 1,
                                                        "lazy_dependencies": 1})
            p.unlink()
            os.symlink("/etc/hosts", p)
            self.assertIsNone(mz.read_zon(d, "0.17.1"))


class ReleaseTest(unittest.TestCase):
    def pick(self, want, date="2026-12-01T00:00:00Z"):
        zon = None if want == "no manifest" else {"minimum_zig_version": want}
        r, by = mz.release_for(RULE, zon, date)
        return (r and r["version"], by)

    def test_the_oldest_release_that_meets_the_declared_minimum(self):
        by = "minimum_zig_version"
        for want, got in (("0.12.0", "0.15.2"), ("0.15.2", "0.15.2"), ("0.16.0", "0.16.0"), ("0.16.1", "0.17.1"),
                          ("0.17.1", "0.17.1"), ("0.17.2", None), ("0.18.0-dev.349+d924f83bf", None)):
            for date in ("2020-01-01T00:00:00Z", "2026-12-01T00:00:00Z"):  # the date never overrides it
                self.assertEqual(self.pick(want, date), (got, by), want)

    def test_without_a_minimum_the_release_of_the_commits_time(self):
        for date, got in (("2026-12-01T00:00:00Z", "0.17.1"), ("2026-10-01T00:00:00Z", "0.17.1"),
                          ("2026-09-30T23:59:59Z", "0.16.0"), ("2026-04-13T00:00:00Z", "0.16.0"),
                          ("2026-04-12T00:00:00Z", "0.15.2"), ("2025-08-19T00:00:00Z", "0.15.2"),
                          ("2023-01-01T00:00:00Z", "0.15.2")):  # before every pinned release: the oldest
            for want in ("no manifest", None, "zero"):
                self.assertEqual(self.pick(want, date), (got, "commit_date"), (want, date))


class MeasureTest(unittest.TestCase):
    def test_ownership_and_backend(self):
        owned = measure_mod.owned
        ex = ["/src/zig-pkg"]
        self.assertTrue(owned("/src/src/main.zig", "/src", ex))
        self.assertTrue(owned("/src", "/src", ex))  # a module at the root, by its compile unit
        for p in ("/src/zig-pkg/N-x/a.zig", "/src/vendor/a.zig", "/opt/zig/lib/std/mem.zig", "/srcx/a.zig", None):
            self.assertFalse(owned(p, "/src", ex), p)
        b = measure_mod.backend
        self.assertEqual(b({("0x27", "zig 0.17.1"): 3}), "self_hosted")
        self.assertEqual(b({("0xc", "zig 0.17.1"): 3}), "llvm")
        self.assertEqual(b({("0xc", "zig 0.17.1"): 3, ("0x27", "zig 0.17.1"): 1}), "mixed")
        self.assertEqual(b({("0x1d", "clang version 22"): 1}), "other")
        self.assertIsNone(b({}))

    def test_a_malformed_binary_is_reported_not_a_crash(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "bad"
            p.write_bytes(b"\x7fELF\x02\x01")
            r = subprocess.run([sys.executable, str(ROOT / "build" / "m2_zig_measure.py"), "/src", "--", str(p)],
                               capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stderr)
            rec = json.loads(r.stdout)["binaries"][0]
            self.assertEqual(rec["file"], "bad")
            self.assertIn("error", rec)


class RuleTest(unittest.TestCase):
    def test_the_rule_is_a_proposal(self):
        self.assertEqual(RULE["status"], "proposed")
        self.assertTrue(RULE["open_decisions"])
        wf = (ROOT / ".github" / "workflows" / "qualify-m2-zig.yml").read_text()
        self.assertIn('if [ "$(jq -r .status "$RULE")" != "decided" ]', wf)

    def test_the_candidate_scope_of_2026_12_21(self):
        # owner, second set (docs/rfc-m2-corpus.md 8.0, M2-D22): no cutoff, no star cap (the star floor
        # rises from the proposed 10 to the decided 50), every OSI licence and other, 2 GiB, star bands
        c = RULE["candidates"]
        self.assertNotIn("created_on_or_after", c)
        self.assertNotIn("root_commit_on_or_after", RULE)
        self.assertEqual((c["stars"], c["max_size_kb"], RULE["license_gate"]), ([50, None], 2097152, "github-osi"))
        self.assertEqual(len(c["licenses"]), 39)
        self.assertEqual(c["licenses"]["other"], "NOASSERTION")
        self.assertIn("gpl-3.0", c["licenses"])
        self.assertNotIn("cc0-1.0", c["licenses"])  # not OSI-approved
        s = RULE["popularity_strata"]
        self.assertEqual([b["stars"] for b in s["bands"]], [[50, 499], [500, 4999], [5000, None]])
        en.check_strata(RULE)
        self.assertEqual(s["share"]["per_band"], {"50-499": 7, "500-4999": 7, ">=5000": 6})
        self.assertEqual(s["pin_prefix"]["per_band"], {k: s["pin_prefix"]["multiple"] * v
                                                       for k, v in s["share"]["per_band"].items()})
        self.assertEqual(RULE["strata"]["reference_build"], {"config": "debug", "arch": "x86_64", "compiler": "zig"})
        self.assertIn("not decided", RULE["strata"]["status"])

    def test_the_pinned_zigs_are_the_images(self):
        df = (ROOT / "build" / "Dockerfile.lang").read_text()
        rel = RULE["zig"]["releases"]
        self.assertEqual(re.findall(r"\b(\d+\.\d+\.\d+)=([0-9a-f]{64})\b", df), [(z["version"], z["sha256"]) for z in rel])
        self.assertIn("sha256sum -c -", df[df.index("0.15.2="):])
        self.assertIn('"https://ziglang.org/download/$v/zig-x86_64-linux-$v.tar.xz"', df)
        self.assertIn("/opt/zig-$v", df)
        for z in rel:
            self.assertIn(f"{z['size']:,}", df)
            self.assertEqual(z["tarball"], f"https://ziglang.org/download/{z['version']}/zig-x86_64-linux-{z['version']}.tar.xz")
            self.assertEqual(mz.zig_in_image(z), f"/opt/zig-{z['version']}/zig")
            self.assertIn(z["version"], mz.CLI)  # its command line was measured
            self.assertEqual(sorted(mz.CLI[z["version"]]["modes"]), ["debug", "fast", "safe", "small"])
        self.assertEqual([z["version"] for z in rel], ["0.15.2", "0.16.0", "0.17.1"])
        self.assertEqual([z["series_since"] for z in rel], ["2025-08-19", "2026-04-13", "2026-10-01"])

    def test_a_rule_with_an_unmeasured_or_unordered_release_is_refused(self):
        rule = copy.deepcopy(RULE)
        rule["zig"]["releases"][0]["version"] = "0.14.1"
        with self.assertRaises(SystemExit):
            mz.check_rule(rule)
        rule = copy.deepcopy(RULE)
        rule["zig"]["releases"].reverse()
        with self.assertRaises(SystemExit):
            mz.check_rule(rule)
        mz.check_rule(copy.deepcopy(RULE))

    def test_modes_targets_and_limits(self):
        self.assertTrue(set(RULE["modes"]) <= {"debug", "safe", "fast", "small"})  # Zig 0.17's names
        self.assertIn(RULE["function_count_mode"], RULE["modes"])
        self.assertEqual(sorted(RULE["targets"]), sorted(RULE["arches"]))
        for arch, target in RULE["targets"].items():
            self.assertEqual(target, f"{arch}-linux-gnu")
        self.assertEqual(sorted(RULE["arches"]), ["aarch64", "x86_64"])
        n = RULE["max_rows_per_project_build"]
        self.assertTrue(isinstance(n, int) and not isinstance(n, bool) and n > 0)
        self.assertEqual(RULE["max_infrastructure_attempts"], 2)
        self.assertEqual(mz.modes_in_order(RULE)[0], RULE["function_count_mode"])

    def test_every_job_fits_its_timeout_under_the_effective_budgets(self):
        # the driver runs on mq.effective_rule(rule): large_repository_budgets (M2-D23) when the rule has them
        import yaml
        wf = yaml.safe_load((ROOT / ".github" / "workflows" / "qualify-m2-zig.yml").read_text())
        jobs = wf["jobs"]
        for rule in (RULE, mq.effective_rule(RULE)):
            b = rule["budget_s"]
            modes = len(rule["modes"])
            worst = modes * (b["build"] + 120) + modes * b["measure"] + modes * b["strip"] + b["pack"] \
                + b["build_job_overhead"]
            self.assertLessEqual(worst, jobs["build"]["timeout-minutes"] * 60)
            self.assertLessEqual(mq.screen_job_seconds(rule), jobs["screen"]["timeout-minutes"] * 60)
            self.assertLessEqual(b["fetch"] * 3, b["screen"])
        self.assertEqual(mq.effective_rule(RULE)["budget_s"]["screen"], RULE["large_repository_budgets"]["budget_s"]["screen"])
        for name, job in jobs.items():
            self.assertLessEqual(job["timeout-minutes"], 360, name)  # a hosted job's 6 hours

    def test_the_shared_driver_accepts_the_rule_and_its_snapshot(self):
        # #289: check_rule, effective_rule and the fail-closed audit of load_candidates
        rule = mq.effective_rule(mq.check_rule(json.loads(json.dumps(RULE))))
        cands = mq.load_candidates(str(SEL), rule)
        self.assertEqual(cands["prefix"], RULE["popularity_strata"]["pin_prefix"]["per_band"])
        self.assertEqual(collections.Counter(r["band"] for r in cands["repos"]),
                         {"50-499": 506, "500-4999": 85, ">=5000": 9})
        # the first window of 30 (plan, once the rule is decided): the bands take one candidate each
        # in turn, so the >=5000 band's nine are all in it
        d = mq.decide(rule, cands, {})
        w = mq.window(cands, {}, 30, d)
        self.assertEqual(collections.Counter(cands["repos"][i]["band"] for i in w),
                         {"50-499": 11, "500-4999": 10, ">=5000": 9})
        # the packages go through the shared dependency gate, in Zig's package directory
        self.assertEqual(mz.PKG_DIR, "zig-pkg")
        self.assertIn("dependency_licenses", RULE["open_decisions"]["ZIG-8 package licences"])


class SnapshotTest(unittest.TestCase):
    def test_the_snapshot_is_the_rules_window_in_hash_order(self):
        # the open rule: no cutoff, OSI licences and other, star bands, a pinned prefix per band
        self.assertEqual(en.audit_open(RULE, str(SEL)), [])
        head, rows = en.load_open(str(SEL))
        self.assertEqual(head["corpus"], "m2-zig")
        self.assertEqual(RULE["snapshot"]["files"], {k: v["sha256"] for k, v in head["files"].items()})
        self.assertEqual((RULE["snapshot"]["taken"], RULE["snapshot"]["candidates"]), (head["snapshot"], head["count"]))
        self.assertTrue(all(r["language"] == "Zig" for r in rows["candidates.jsonl.gz"]))
        self.assertEqual((head["counts"]["search_shortfall"], head["counts"]["incomplete_results"]), (0, 0))
        # every band is shorter than its pinned prefix, so every candidate is pinned
        self.assertEqual(head["counts"]["pinned"] + head["counts"]["no_default_branch"], head["count"])
        # no verdict yet
        self.assertFalse((SEL / "qualification.jsonl").exists())


class WorkflowTest(unittest.TestCase):
    def setUp(self):
        import yaml
        self.text = (ROOT / ".github" / "workflows" / "qualify-m2-zig.yml").read_text()
        self.wf = yaml.safe_load(self.text)
        self.jobs = self.wf["jobs"]

    def test_manual_one_window_at_a_time_and_its_own_image_pin(self):
        self.assertEqual(list(self.wf[True]), ["workflow_dispatch"])
        # the one lock of every qualify-m2-* workflow (ci/test_m2_qualify_open.py checks the plan's guard)
        self.assertEqual(self.wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})
        run = self.jobs["plan"]["steps"][-1]["run"]
        self.assertIn('"${BUILD_IMAGE_ZIG:-}" =~ ^ghcr\\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}$', run)
        for wf in ("sweep.yml", "evaluate.yml", "qualify-m2-zig.yml/runs"):
            self.assertIn(wf, run)

    def test_every_step_runs_the_zig_driver(self):
        for cmd in ("plan", "stale", "toolchain", "screen", "passed", "build", "decide"):
            self.assertIn(f"build/m2_zig_qualify.py {cmd} ", self.text)
        # the snapshot directory, read with load_candidates and audited against the rule
        self.assertEqual(self.wf["env"]["SNAPSHOT"], "selection/m2-zig")
        self.assertNotIn("CANDIDATES", self.text)
        for cmd in ("plan", "screen", "build", "decide"):
            self.assertRegex(self.text, rf'build/m2_zig_qualify\.py {cmd} "\$RULE" "\$SNAPSHOT"')
        lic = next(s for s in self.jobs["screen"]["steps"] if "license-" in str(s.get("with", {}).get("name")))
        self.assertTrue(lic["with"]["include-hidden-files"])
        self.assertNotIn("build/m2_qualify.py", self.text.replace("build/m2_qualify.py for", ""))
        self.assertEqual(self.jobs["screen"]["needs"], ["plan", "toolchain"])
        screen = next(s for s in self.jobs["screen"]["steps"] if s.get("name") == "screen")["run"]
        self.assertIn("FB_ZIG_TOOLCHAINS=", screen)
        image = next(s for s in self.jobs["build"]["steps"] if s.get("name") == "image")["run"]
        attempts = re.search(r"for attempt in ([\d ]+); do", image).group(1).split()
        limit = int(re.search(r"timeout (\d+) docker pull", image).group(1))
        self.assertLess(len(attempts) * limit, RULE["budget_s"]["build_job_overhead"])
        self.assertIn("!cancelled()", self.jobs["decide"]["if"])

    def test_the_image_is_smoked_for_zig_before_it_is_pushed(self):
        image = (ROOT / ".github" / "workflows" / "image-lang.yml").read_text()
        self.assertLess(image.index("m2_zig_qualify.py smoke selection/m2-zig/rule.json build/m2_zig_smoke"),
                        image.index('docker push "$img"'))
        self.assertIn("/opt/zig-*/zig", image)


if __name__ == "__main__":
    unittest.main()
