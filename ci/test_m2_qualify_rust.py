"""m2-rust candidate snapshot and qualification (docs/rfc-m2-corpus.md 6.3 and 12; build/m2_qualify_rust.py).

Everything runs offline: the repositories are local git repositories served over file://, and the
image (vendoring, builds, strip) and freshbench are stub programs. What build/m2_qualify.py does
itself (root commits, clone, the licence classifier, the snapshot, decide) is ci/test_m2_qualify.py's
and ci/test_m2_license.py's; this file tests what the Rust qualifier adds and how it uses them.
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
RULE_PATH = ROOT / "selection" / "m2-rust" / "rule.json"
RULE = json.loads(RULE_PATH.read_text())


def pre_scope(rule):
    """The rule with the window values the owner's candidate-scope decisions of 2026-12-21 superseded
    (kept in the rule under `superseded`). The qualification code does not read the open rule yet (no
    cutoff keys, licence gate osi-v1, the compressed snapshot, the band-aware plan: the follow-ups in
    corpus/m2-rust/README.md), so its screen is exercised with these values."""
    old = rule["superseded"]["values"]
    r = json.loads(json.dumps(rule))
    r["candidates"]["created_on_or_after"] = old["candidates.created_on_or_after"]
    r["candidates"]["licenses"] = {v.lower(): v for v in old["candidates.licenses"]}
    r["root_commit_on_or_after"] = old["root_commit_on_or_after"]
    r["permissive"], r["manifest_license"] = old["permissive"], old["manifest_license"]
    return r


PRE = pre_scope(RULE)
FIX = ROOT / "ci" / "fixtures" / "m2_licenses"
WORKFLOW = ROOT / ".github" / "workflows" / "qualify-m2-rust.yml"


def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


sys.path.insert(0, str(ROOT / "build"))
mr = load(ROOT / "build" / "m2_qualify_rust.py", "m2_qualify_rust")
mq = mr.mq
en = load(ROOT / "selection" / "enumerate_created.py", "enumerate_created")

GIT_ID = ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false",
          "-c", "init.defaultBranch=main"]
MIT = (FIX / "MIT.txt").read_text()
MAIN_RS = "fn main() {\n    println!(\"hi\");\n}\n"
CARGO = '[package]\nname = "p"\nversion = "0.1.0"\nedition = "2021"\n'
IMAGE = "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "a" * 64


def decided(**kw):
    r = pre_scope(RULE)  # the superseded window values the code still reads
    r["status"] = "decided"
    r.update(kw)
    return r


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


def project(**extra):
    files = {"Cargo.toml": CARGO, "Cargo.lock": "version = 4\n", "src/main.rs": MAIN_RS, "LICENSE": MIT}
    files.update(extra)
    return {k: v for k, v in files.items() if v is not None}


def elf64(machine, sections=(".text", ".rela.text")):
    sections = list(sections)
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
    eh = ident + struct.pack("<HHIQQQIHHHHHH", 2, machine, 1, 0, 0, shoff, 0, 64, 0, 0, 64,
                             len(hdrs), len(hdrs) - 1)
    return eh + names + b"".join(hdrs)


FAKE_DOCKER = r'''#!/usr/bin/env python3
import json, os, shutil, sys
a = sys.argv[1:]
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(json.dumps(a) + "\n")
if a[:2] == ["rm", "-f"]:
    sys.exit(0)
if a[0] == "pull":
    sys.exit(1 if os.environ.get("FAKE_PULL_FAIL") else 0)
assert a[:2] == ["run", "--rm"], a
a = a[2:]
mounts, i = {}, 0
while a[i].startswith("-"):
    if a[i] == "-v":
        host, ctr = a[i + 1].split(":")[:2]
        mounts[ctr] = host
    i += 2
image, a = a[i], a[i + 1:]
if "vendor" in a and a[0] == "env" and "sh" in a:  # the vendoring container
    triples = a[a.index("vendor") + 1:]
    src = mounts["/src"]
    for p in (".cargo/config", ".cargo/config.toml"):
        assert not os.path.exists(os.path.join(src, p)), "the project's cargo config was not removed"
    n = os.environ.get("FAKE_VENDOR_COUNT")
    if n is not None:
        c = int(open(n).read() or 0) + 1 if os.path.exists(n) else 1
        open(n, "w").write(str(c))
    fail = os.environ.get("FAKE_VENDOR_FAIL")
    if fail:
        sys.stderr.write(fail)
        sys.exit(101)
    os.makedirs(os.path.join(src, "vendor", "dep"), exist_ok=True)
    open(os.path.join(src, "vendor", "dep", "Cargo.toml"), "w").write("[package]\n")
    open(os.path.join(src, "vendor", "dep", "LICENSE-MIT"), "w").write("MIT\n")
    os.makedirs(os.path.join(src, ".cargo"), exist_ok=True)
    open(os.path.join(src, ".cargo", "config.toml"), "w").write('[source.vendored-sources]\ndirectory = "vendor"\n')
    pkgs = json.loads(os.environ.get("FAKE_PACKAGES", "[]"))
    for t in triples:
        json.dump({"packages": pkgs}, open(os.path.join(src, f".fb-metadata-{t}.json"), "w"))
    sys.exit(0)
if a[:1] == ["timeout"] and "build_rust" in a:
    target = [x for x in a if x.startswith("FB_RUST_TARGET=")][0].split("=", 1)[1]
    cfg = a[-2]
    d = mounts["/out"]
    name = os.path.basename(d)
    arch = "x86_64" if target.startswith("x86_64") else "aarch64"
    if name == os.environ.get("FAKE_FAIL"):
        json.dump({"success": False, "binaries": []}, open(d + "/build.json", "w"))
        sys.exit(0)
    os.makedirs(d + "/bin")
    elf = os.environ["FAKE_ELF_" + ("aarch64" if name == os.environ.get("FAKE_WRONGARCH") else arch)]
    shutil.copy(elf, d + "/bin/prog")
    os.makedirs(d + "/mir/" + "c" * 64)
    open(d + "/mir/cargo-metadata.json", "w").write("{}")
    open(d + "/mir/" + "c" * 64 + "/record.json", "w").write("{}")
    os.symlink("/etc/hosts", d + "/mir/" + "c" * 64 + "/body.mir")
    rec = {"success": True, "arch": arch, "target": target, "config": cfg, "diagnostic_linker": False,
           "binaries": [{"file": "prog", "rel": "prog"}]}
    if name == os.environ.get("FAKE_DIAGNOSTIC"):
        rec["diagnostic_linker"] = True
    json.dump(rec, open(d + "/build.json", "w"))
    sys.exit(0)
if a[0] == "fb_postbuild":
    d = mounts["/out"]
    os.makedirs(d + "/stripped", exist_ok=True)
    shutil.copy(d + "/bin/prog", d + "/stripped/prog")
    json.dump([{"file": "prog", "problems": []}], open(d + "/postbuild.json", "w"))
    sys.exit(0)
sys.exit("unexpected docker call: %r" % a)
'''

FAKE_FRESHBENCH = r'''#!/usr/bin/env python3
import json, os, sys
a = sys.argv[1:]
assert a[:2] == ["pilot", "count-rust"] and a[3] == "--tree", a
snap, tree = a[2], a[4]
if "/snap/" not in snap:
    sys.exit("counted a build directory the candidate wrote")
assert os.path.isfile(os.path.join(snap, "mir", "cargo-metadata.json")), "mir/ not in the snapshot"
assert not os.path.lexists(os.path.join(snap, "mir", "c" * 64, "body.mir")), "a link entered the snapshot"
assert os.path.isfile(os.path.join(tree, "Cargo.lock")), "the count needs the screened tree"
if os.environ.get("FAKE_COUNT_FAIL"):
    sys.exit("refused")
n = int(os.environ.get("FAKE_ROWS_" + os.path.basename(snap).replace("-", "_"), os.environ["FAKE_ROWS"]))
print(json.dumps({"eligible_source_functions": n, "rows": min(n, 150), "stats": {}}))
'''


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


class Case(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        t = Path(self.tmp.name)
        self.t, self.base, self.work, self.out = t, t / "server", t / "work", t / "out"
        for name, text in (("docker", FAKE_DOCKER), ("freshbench", FAKE_FRESHBENCH)):
            (t / name).write_text(text)
            (t / name).chmod((t / name).stat().st_mode | stat.S_IEXEC)
        (t / "x86.elf").write_bytes(elf64(0x3E))
        (t / "a64.elf").write_bytes(elf64(0xB7))
        self.log = t / "docker.log"
        self.env = mock_env(FB_GIT_BASE="file://" + str(self.base), FB_GIT_PROTOCOL="file", FB_RETRY_SLEEP="0",
                            FB_DOCKER=str(t / "docker"), FRESHBENCH_BIN=str(t / "freshbench"), FB_IMAGE=IMAGE,
                            FAKE_LOG=str(self.log), FAKE_ELF_x86_64=str(t / "x86.elf"),
                            FAKE_ELF_aarch64=str(t / "a64.elf"), FAKE_ROWS="80")
        self.env.__enter__()

    def tearDown(self):
        self.env.__exit__(None, None, None)
        for k in list(os.environ):
            if k.startswith("FAKE_") and k not in ("FAKE_LOG",):
                os.environ.pop(k, None)
        self.tmp.cleanup()

    def calls(self):
        if not self.log.exists():
            return []
        return [json.loads(l) for l in self.log.read_text().splitlines()]


# ---- the rule and the snapshot ----------------------------------------------------------------

def rust_permissive_ids():
    """The ids `rust_prepare::permissive` accepts, read from its source."""
    src = (ROOT / "crates/freshbench/src/lang/rust_prepare.rs").read_text()
    body = src[src.index("fn permissive("):]
    body = body[body.index("if !matches!("):body.index(") {\n            return false;")]
    return set(re.findall(r'"([A-Za-z0-9.\-]+)"', body))


class RuleTest(unittest.TestCase):
    def test_the_rule_is_proposed_and_a_window_is_refused_until_decided(self):
        self.assertEqual(RULE["status"], "proposed")
        self.assertEqual(RULE["corpus"], "m2-rust")
        with self.assertRaises(SystemExit) as e:
            mr.plan_allowed(RULE)
        self.assertIn("not \"decided\"", str(e.exception))
        mr.plan_allowed(decided())
        for key in ("projects", "arches", "require_cargo_lock", "o0_min_eligible_functions", "license_gate",
                    "popularity_strata.pin_prefix", "strata", "large_repository_budgets"):
            self.assertIn(key, RULE["open_decisions"])

    def test_the_rule_matches_the_rfc_recommendations_and_the_scorer(self):
        self.assertEqual((RULE["projects"], RULE["arches"], RULE["configs"]),
                         (30, ["x86_64", "aarch64"], ["O0", "O2", "Os"]))
        self.assertEqual((RULE["o0_min_eligible_functions"], RULE["max_rows_per_project_build"]), (50, 150))
        # M2-D21 is superseded (2026-12-21): license:other is enumerated and osi-v1 decides on the licence
        # files, so the rule no longer carries the root manifest's permissive list
        self.assertNotIn("manifest_license", RULE)
        self.assertNotIn("permissive", RULE)
        # the dependency gate is the scorer's own: what qualification admits, prepare admits
        self.assertEqual(set(RULE["dependency_licenses"]), rust_permissive_ids())
        self.assertEqual(RULE["targets"], {"x86_64": "x86_64-unknown-linux-gnu",
                                           "aarch64": "aarch64-unknown-linux-gnu"})
        self.assertIn('include_bytes!("../../../../selection/m2-rust/rule.json")',
                      (ROOT / "crates/freshbench/src/lang/rust_prepare.rs").read_text())

    def test_the_jobs_fit_their_timeouts(self):
        import yaml
        wf = yaml.safe_load(WORKFLOW.read_text())
        b = RULE["budget_s"]
        n = len(RULE["configs"])
        build = n * (b["build"] + 120) + b["count"] + n * b["strip"] + b["pack"] + b["build_job_overhead"]
        self.assertLessEqual(build, wf["jobs"]["build"]["timeout-minutes"] * 60)
        self.assertLessEqual(wf["jobs"]["build"]["timeout-minutes"], 360)
        screen = b["screen"] + 3 * (b["pull"] + 10) + 600
        self.assertLessEqual(screen, wf["jobs"]["screen"]["timeout-minutes"] * 60)


class SnapshotTest(unittest.TestCase):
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
        self.assertEqual(RULE["strata"]["reference_build"], {'config': 'O0', 'arch': 'x86_64', 'compiler': 'rustc'})
        self.assertIn("not decided", RULE["strata"]["status"])

    def test_the_committed_snapshot_is_rust_in_hash_order_and_its_counts_add_up(self):
        # the open rule: no cutoff, OSI licences and other, star bands, a pinned prefix per band
        sel = str(ROOT / "selection" / "m2-rust")
        self.assertEqual(en.audit_open(RULE, sel), [])
        head, rows = en.load_open(sel)
        self.assertEqual(head["corpus"], "m2-rust")
        self.assertEqual(RULE["snapshot"]["files"], {k: v["sha256"] for k, v in head["files"].items()})
        self.assertEqual((RULE["snapshot"]["taken"], RULE["snapshot"]["candidates"]), (head["snapshot"], head["count"]))
        self.assertTrue(all(r["language"] == "Rust" for r in rows["candidates.jsonl.gz"]))
        self.assertEqual(head["counts"]["incomplete_results"], 0)
        # a slice whose pages held fewer results than its total_count is recorded, never hidden
        leaves = [q for q in rows["queries.jsonl.gz"] if q.get("leaf")]
        self.assertEqual(head["counts"]["search_shortfall"], sum(q["shortfall"] for q in leaves))
        self.assertFalse(os.path.exists(os.path.join(sel, "qualification.jsonl")))  # no verdict yet


# ---- SPDX and the Cargo gates -----------------------------------------------------------------

class SpdxTest(unittest.TestCase):
    def test_every_licence_must_be_allowed_whatever_the_operator(self):
        ids = set(RULE["dependency_licenses"])
        exc = set(RULE["dependency_license_exceptions"])
        for ok in ("MIT", "MIT OR Apache-2.0", "MIT/Apache-2.0", "(MIT OR Apache-2.0) AND BSD-3-Clause",
                   "Apache-2.0 WITH LLVM-exception", "Unicode-3.0"):
            self.assertTrue(mr.spdx_all(ok, ids, exc), ok)
        # the same cases rust_prepare's own test refuses
        for bad in ("MIT OR", "MIT GPL-2.0-only", "MIT WITH LLVM-exception", "MIT OR GPL-3.0", "(MIT", "OR MIT",
                    "", None, "mit", "MIT or Apache-2.0", "LicenseRef-foo", "GPL-2.0+", "Apache-2.0 WITH Foo",
                    "MIT OR Apache-2.0 OR LGPL-2.1-or-later", "(" * 40 + "MIT" + ")" * 40):
            self.assertFalse(mr.spdx_all(bad, ids, exc), bad)
        # the repository's own manifest is held to the ten, without exceptions
        ten = set(PRE["permissive"])
        self.assertTrue(mr.spdx_all("MIT OR Apache-2.0", ten))
        self.assertFalse(mr.spdx_all("Apache-2.0 WITH LLVM-exception", ten))
        self.assertFalse(mr.spdx_all("CC0-1.0", ten))


class CargoGateTest(unittest.TestCase):
    def gate(self, files, lic="MIT", rule=PRE):
        with tempfile.TemporaryDirectory() as d:
            for rel, text in files.items():
                if text is None:
                    continue
                p = Path(d) / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(text)
            return mr.cargo_gates(rule, cand(0, "p", "c" * 40, lic=lic), d)

    def test_each_gate_is_the_verdict_it_names(self):
        self.assertEqual(self.gate(project()), (None, {}))
        self.assertEqual(self.gate(project(**{"Cargo.toml": None}))[0], "no_root_cargo_toml")
        self.assertEqual(self.gate(project(**{"Cargo.toml": "[package\n"}))[0], "cargo_toml_invalid")
        self.assertEqual(self.gate(project(**{"Cargo.lock": None}))[0], "no_cargo_lock")
        lib = project(**{"src/main.rs": None, "src/lib.rs": "pub fn f() {}\n",
                         "examples/demo.rs": MAIN_RS, "tests/t.rs": MAIN_RS, "vendor/x/src/main.rs": MAIN_RS})
        self.assertEqual(self.gate(lib)[0], "no_main")
        self.assertIsNone(self.gate(project(**{"src/main.rs": None, "src/bin/tool.rs": MAIN_RS}))[0])

    def test_rust_version_is_the_pinned_release_or_older(self):
        for rv, want in (("1.100.1", None), ("1.100", None), ("1.85", None), ("1.100.2", "rust_version_unsupported"),
                         ("1.101", "rust_version_unsupported"), ("nightly", "rust_version_unsupported")):
            got = self.gate(project(**{"Cargo.toml": CARGO + f'rust-version = "{rv}"\n'}))
            self.assertEqual(got[0], want, rv)
            self.assertEqual(got[1]["rust_version"], rv)
        ws = ('[workspace]\nmembers = ["a"]\n[workspace.package]\nrust-version = "1.200"\n'
              '[package]\nname = "p"\nversion = "0.1.0"\nrust-version = { workspace = true }\n')
        self.assertEqual(self.gate(project(**{"Cargo.toml": ws}))[0], "rust_version_unsupported")

    def test_license_other_needs_a_permissive_root_manifest(self):
        dual = CARGO + 'license = "MIT OR Apache-2.0"\n'
        got = self.gate(project(**{"Cargo.toml": dual}), lic="NOASSERTION")
        self.assertEqual(got, (None, {"manifest_license": "MIT OR Apache-2.0"}))
        for toml in (CARGO, CARGO + 'license = "MIT OR GPL-3.0"\n', CARGO + 'license-file = "LICENSE"\n'):
            self.assertEqual(self.gate(project(**{"Cargo.toml": toml}), lic="NOASSERTION")[0],
                             "license_not_permissive", toml)
        virtual = '[workspace]\nmembers = ["a"]\n[workspace.package]\nlicense = "Apache-2.0"\n'
        self.assertEqual(self.gate(project(**{"Cargo.toml": virtual}), lic="NOASSERTION")[1]["manifest_license"],
                         "Apache-2.0")
        inherited = ('[workspace]\n[workspace.package]\nlicense = "GPL-3.0-only"\n'
                     '[package]\nname = "p"\nversion = "0.1.0"\nlicense.workspace = true\n')
        self.assertEqual(self.gate(project(**{"Cargo.toml": inherited}), lic="NOASSERTION")[0],
                         "license_not_permissive")
        # a candidate GitHub reads as one of the ten is not asked for its manifest's licence
        self.assertIsNone(self.gate(project(), lic="MIT")[0])

    def test_has_main_reads_no_link(self):
        with tempfile.TemporaryDirectory() as d:
            outside = Path(d) / "outside.rs"
            outside.write_text(MAIN_RS)
            (Path(d) / "t" / "src").mkdir(parents=True)
            os.symlink(outside, Path(d) / "t" / "src" / "main.rs")
            self.assertFalse(mr.has_main(str(Path(d) / "t")))


# ---- screen: vendoring and the dependency gate ------------------------------------------------

def pkg(name, path, lic):
    return {"name": name, "version": "1.0.0", "manifest_path": path, "license": lic}


GOOD = [pkg("p", "/src/Cargo.toml", None), pkg("dep", "/src/vendor/dep/Cargo.toml", "MIT OR Apache-2.0")]


class ScreenTest(Case):
    def screen(self, name, files, rule=None, **kw):
        head = make_repo(self.base, name, files)
        return mr.screen(rule or decided(), cand(0, name, head, **kw), str(self.out / name), str(self.work / name),
                         str(self.out / f"{name}-tree"))

    def test_a_clean_candidate_is_vendored_checked_and_packed(self):
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD)
        v = self.screen("ok", project(**{".cargo/config.toml": '[build]\nrustc = "./evil.sh"\n'}))
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["cargo_config_replaced"], [".cargo/config.toml"])
        self.assertEqual((v["vendored_crates"], v["vendor_attempts"], v["license_files"]), (1, 1, ["LICENSE"]))
        self.assertEqual(v["vendored_license_files"], 1)
        self.assertTrue((self.out / "ok" / "vendor" / "dep" / "LICENSE-MIT").is_file())
        dest = self.work / "unpacked"
        self.assertTrue(mq.unpack_tree(str(self.out / "ok-tree" / "src.tar.gz"), v["tree_sha256"], str(dest)))
        self.assertTrue((dest / "vendor" / "dep" / "Cargo.toml").is_file())
        self.assertIn("vendored-sources", (dest / ".cargo" / "config.toml").read_text())
        self.assertFalse(list(dest.glob(".fb-metadata-*")))
        runs = [c for c in self.calls() if c[0] == "run"]
        self.assertEqual(len(runs), 1)
        j = " ".join(runs[0])
        self.assertIn("--network bridge", j)  # the only container with a network
        for flag in ("--cap-drop ALL", "--security-opt no-new-privileges", f"--user {os.getuid()}:{os.getgid()}",
                     "--pids-limit 4096", "--memory 12g"):
            self.assertIn(flag, j)
        self.assertEqual(runs[0][-2:], list(RULE["targets"].values()))
        self.assertIn(["pull", "-q", IMAGE], self.calls())

    def test_gates_before_the_network_pull_no_image(self):
        self.assertEqual(self.screen("nolock", project(**{"Cargo.lock": None}))["result"], "no_cargo_lock")
        self.assertEqual(self.screen("bare", project(LICENSE=None))["result"], "no_license_text")
        gpl = "GNU GENERAL PUBLIC LICENSE Version 3\n"
        self.assertEqual(self.screen("gpl", project(**{"third_party/COPYING": gpl}))["result"], "license_scan_failed")
        old = make_repo(self.base, "old", project(), date="2025-06-01T00:00:00+00:00")
        v = mr.screen(decided(), cand(0, "old", old), str(self.out / "old"), str(self.work / "old"))
        self.assertEqual(v["result"], "root_commit_before_cutoff")
        self.assertEqual(self.calls(), [])

    def test_a_sha256_repository_is_a_final_verdict_not_a_retry(self):
        v = mr.screen(decided(), cand(0, "s", "e" * 64), str(self.out / "s"), str(self.work / "s"))
        self.assertEqual((v["result"], mq.kind(v["result"])), ("unsupported_object_format", "candidate"))
        self.assertEqual(self.calls(), [])

    def test_a_failed_pull_is_infrastructure(self):
        os.environ["FAKE_PULL_FAIL"] = "1"
        v = self.screen("pull", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("docker_error", "infrastructure"))

    def test_a_network_failure_is_retried_then_infrastructure_a_candidate_failure_is_not(self):
        counter = self.t / "vendor-count"
        os.environ.update(FAKE_VENDOR_COUNT=str(counter),
                          FAKE_VENDOR_FAIL="warning: spurious network error (2 tries remaining): [28] Timeout was reached")
        v = self.screen("net", project())
        self.assertEqual((v["result"], mq.kind(v["result"]), v["vendor_attempts"]),
                         ("vendor_fetch_failed", "infrastructure", RULE["vendor_attempts"]))
        self.assertEqual(counter.read_text(), str(RULE["vendor_attempts"]))
        counter.unlink()
        os.environ["FAKE_VENDOR_FAIL"] = ("error: the lock file /src/Cargo.lock needs to be updated but --locked "
                                          "was passed to prevent this")
        v = self.screen("stale", project())
        self.assertEqual((v["result"], mq.kind(v["result"]), v["vendor_attempts"]),
                         ("vendor_failed", "candidate", 1))
        self.assertIn("--locked", v["why"])

    def test_the_dependency_gate_is_the_scorers(self):
        for pkgs, want in (
                (GOOD + [pkg("g", "/src/vendor/g/Cargo.toml", "MIT OR GPL-3.0")], "dependency_license_failed"),
                (GOOD + [pkg("n", "/src/vendor/n/Cargo.toml", None)], "dependency_license_failed"),
                (GOOD + [pkg("m", "/src/crates/m/Cargo.toml", "AGPL-3.0-only")], "dependency_license_failed"),
                (GOOD + [pkg("o", "/elsewhere/o/Cargo.toml", "MIT")], "dependency_outside_tree"),
                (GOOD + [pkg("m", "/src/crates/m/Cargo.toml", None)], "screened")):
            os.environ["FAKE_PACKAGES"] = json.dumps(pkgs)
            name = f"dep{len(self.calls())}"
            v = self.screen(name, project())
            self.assertEqual(v["result"], want, (pkgs[-1], v))
            self.assertEqual(mq.kind(v["result"]), "pass" if want == "screened" else "candidate")


# ---- build ------------------------------------------------------------------------------------

class BuildTest(Case):
    def setUp(self):
        super().setUp()
        src = self.t / "tree-src"
        for rel, text in project(**{"vendor/dep/Cargo.toml": "[package]\n"}).items():
            p = src / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        self.tree = self.t / "tree" / "src.tar.gz"
        self.sha = mq.pack_tree(str(src), str(self.tree))

    def build(self, arch="aarch64", rule=None, sha=None):
        self.n = getattr(self, "n", 0) + 1
        return mr.build(rule or decided(), cand(0, "p", "c" * 40), arch, str(self.out / f"j{self.n}"),
                        str(self.work / f"j{self.n}"), str(self.tree), sha or self.sha)

    def test_three_builds_per_arch_offline_confined_counted_and_stripped(self):
        for arch, triple in RULE["targets"].items():
            v = self.build(arch)
            self.assertEqual(v["result"], "qualifies", v)
            pre = "" if arch == "x86_64" else "aarch64-"
            self.assertEqual(sorted(v["builds"]), sorted(f"{pre}rustc-{c}" for c in RULE["configs"]))
            self.assertEqual(v["builds"][f"{pre}rustc-O0"]["eligible"], 80)
            self.assertNotIn("eligible", v["builds"][f"{pre}rustc-O2"])
            builds = [c for c in self.calls() if "build_rust" in c]
            self.assertEqual(builds[0][-2], "O0")  # the O0 gate first
            self.assertTrue(all(f"FB_RUST_TARGET={triple}" in c for c in builds))
            for c in builds:
                self.assertIn("--network none", " ".join(c))
                self.assertIn("/src:ro", " ".join(c))
            self.assertEqual(len([c for c in self.calls() if "fb_postbuild" in c]), len(RULE["configs"]))
            self.log.unlink()

    def test_the_o0_minimum_is_inclusive_and_counted_on_the_snapshot(self):
        os.environ["FAKE_ROWS"] = "50"
        self.assertEqual(self.build()["result"], "qualifies")
        os.environ["FAKE_ROWS"] = "49"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"]), ("too_few_functions", "aarch64-rustc-O0"))

    def test_gates_and_their_kinds(self):
        os.environ["FAKE_FAIL"] = "aarch64-rustc-Os"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"], mq.kind(v["result"])),
                         ("build_failed", "aarch64-rustc-Os", "candidate"))
        os.environ.pop("FAKE_FAIL")
        os.environ["FAKE_COUNT_FAIL"] = "1"
        v = self.build()
        self.assertEqual((v["result"], mq.kind(v["result"])), ("count_failed", "infrastructure"))
        os.environ.pop("FAKE_COUNT_FAIL")
        self.assertEqual(self.build(sha="0" * 64)["result"], "tree_missing")

    def test_a_build_the_image_did_not_make_for_the_arch_is_infrastructure(self):
        os.environ["FAKE_WRONGARCH"] = "rustc-O2"
        v = self.build("x86_64")
        self.assertEqual((v["result"], v["failed_build"], mq.kind(v["result"])),
                         ("image_mismatch", "rustc-O2", "infrastructure"))
        self.assertIn("not an x86_64 ELF", v["why"])
        os.environ.pop("FAKE_WRONGARCH")
        os.environ["FAKE_DIAGNOSTIC"] = "rustc-O0"
        self.assertEqual(self.build("x86_64")["result"], "image_mismatch")

    def test_an_unpinned_image_or_an_unknown_arch_stops(self):
        with self.assertRaises(SystemExit):
            self.build("armv7")
        os.environ["FB_IMAGE"] = "ghcr.io/fission-systems/freshbench-build-lang:latest"
        with self.assertRaises(SystemExit):
            self.build()


# ---- decide (m2_qualify's) with the Rust results ----------------------------------------------

class DecideTest(unittest.TestCase):
    def test_rust_infrastructure_results_are_retried_and_capped(self):
        for r in ("vendor_fetch_failed", "image_mismatch", "docker_error", "count_failed", "unfinished"):
            self.assertEqual(mq.kind(r), "infrastructure", r)
        for r in ("vendor_failed", "dependency_license_failed", "no_cargo_lock", "rust_version_unsupported",
                  "dependency_outside_tree", "cargo_toml_invalid", "no_root_cargo_toml"):
            self.assertEqual(mq.kind(r), "candidate", r)
        cands = {"repos": [cand(0, "p", "c" * 40) | {"full_name": "owner/p"}]}
        rec = None
        for run in ("1", "2"):
            a = {"run_id": run, "result": "vendor_fetch_failed", "kind": "infrastructure", "stage": "screen"}
            rec = mq.fold(decided(), rec, 0, a, None, cands)
        self.assertEqual((rec["result"], rec["final"], len(rec["attempts"])), ("infrastructure_failed_twice", True, 2))

    def test_plan_through_the_rust_driver(self):
        with tempfile.TemporaryDirectory() as d:
            c = {"repos": [cand(i, f"p{i}", "c" * 40) for i in range(3)]}
            (Path(d) / "c.json").write_text(json.dumps(c))
            (Path(d) / "r.json").write_text(json.dumps(decided(projects=2)))
            (Path(d) / "p.json").write_text(json.dumps(RULE))
            drv = [sys.executable, str(ROOT / "build" / "m2_qualify_rust.py")]
            p = subprocess.run(drv + ["plan", str(Path(d) / "r.json"), str(Path(d) / "c.json"), "2"],
                               capture_output=True, text=True)
            self.assertEqual(p.returncode, 0, p.stderr)
            self.assertEqual([w["index"] for w in json.loads(p.stdout)], [0, 1])
            p = subprocess.run(drv + ["plan", str(Path(d) / "p.json"), str(Path(d) / "c.json"), "2"],
                               capture_output=True, text=True)
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("proposed", p.stderr)


# ---- the workflows ----------------------------------------------------------------------------

class WorkflowTest(unittest.TestCase):
    def test_manual_one_window_at_a_time_and_every_step_runs_the_rust_driver(self):
        import yaml
        text = WORKFLOW.read_text()
        wf = yaml.safe_load(text)
        self.assertEqual(list(wf[True]), ["workflow_dispatch"])
        self.assertEqual(wf["concurrency"]["group"], "qualify-m2-rust")
        self.assertEqual(wf["env"], {"RULE": "selection/m2-rust/rule.json",
                                     "CANDIDATES": "selection/m2-rust/candidates.json",
                                     "PRIOR": "selection/m2-rust/qualification.jsonl"})
        for cmd in ("stale", "plan", "screen", "passed", "build", "decide"):
            self.assertIn(f"python3 build/m2_qualify_rust.py {cmd}", text)
        self.assertNotIn("build/m2_qualify.py ", text)
        self.assertNotIn("m2-cpp", text)
        self.assertIn("actions/workflows/qualify-m2-rust.yml/runs", text)
        screen = wf["jobs"]["screen"]
        self.assertEqual(screen["permissions"], {"contents": "read", "packages": "read"})
        steps = [s.get("name") for s in screen["steps"]]
        self.assertLess(steps.index("registry login"), steps.index("screen"))
        self.assertLess(steps.index("screen"), steps.index("registry logout"))

    def test_a_sweep_refuses_to_start_during_rust_qualification(self):
        sweep = (ROOT / ".github" / "workflows" / "sweep.yml").read_text()
        self.assertIn("--workflow qualify-m2-rust.yml", sweep)
        self.assertIn("--workflow qualify-m2-cpp.yml", sweep)


if __name__ == "__main__":
    unittest.main()
