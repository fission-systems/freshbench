"""m2-rust candidate snapshot and qualification (docs/rfc-m2-corpus.md 6.3 and 12; build/m2_qualify_rust.py).

Everything runs offline: the repositories are local git repositories served over file://, and the
image (vendoring, builds, strip) and freshbench are stub programs. What build/m2_qualify.py does
itself (root commits, clone, the licence classifier, the snapshot, decide) is ci/test_m2_qualify.py's
and ci/test_m2_license.py's; this file tests what the Rust qualifier adds and how it uses them.
"""
import importlib.util, tomllib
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
ODD = "no known licence text\n"  # a licence file's text is never read
MAIN_RS = "fn main() {\n    println!(\"hi\");\n}\n"
CARGO = '[package]\nname = "p"\nversion = "0.1.0"\nedition = "2021"\n'
IMAGE = "ghcr.io/fission-systems/freshbench-build-lang@sha256:" + "a" * 64


def decided(**kw):
    """The committed (open, github-osi) rule as the driver reads it once decided: checked, with its
    effective budgets (build/m2_qualify.py `check_rule`, `effective_rule`)."""
    r = json.loads(json.dumps(RULE))
    r["status"] = "decided"
    r.update(kw)
    return mq.effective_rule(mq.check_rule(r))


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
            "stars": 100, "created_at": created, "commit": commit, "band": "50-499", "band_index": index}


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
def write_metadata(src, pkgs):
    """`cargo metadata`'s packages and resolve graph. FAKE_EDGES is {package: [[dependency, kind]]}
    (kind null, "build" or "dev"); without it every package is a normal dependency of the members."""
    ids = {p["name"]: p["name"] + "@" + p["version"] for p in pkgs}
    members = [p["name"] for p in pkgs if not p["manifest_path"].startswith("/src/vendor/")]
    edges = json.loads(os.environ.get("FAKE_EDGES") or "null")
    if edges is None:
        edges = {m: [[n, None] for n in ids if n != m] for m in members}
    meta = {"packages": [dict(p, id=ids[p["name"]]) for p in pkgs],
            "workspace_members": [ids[m] for m in members],
            "resolve": {"nodes": [{"id": ids[n], "deps": [{"pkg": ids[d], "dep_kinds": [{"kind": k, "target": None}]}
                                                        for d, k in edges.get(n, []) if d in ids]}
                                   for n in ids]}}
    if os.environ.get("FAKE_NO_RESOLVE"):
        del meta["resolve"]
    json.dump(meta, open(os.path.join(src, ".fb-metadata.json"), "w"))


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
    if os.environ.get("FAKE_VENDOR_BYTES"):
        sys.stderr.buffer.write(b"error: d\xf6: invalid manifest\n")
        sys.exit(101)
    fail = os.environ.get("FAKE_VENDOR_FAIL")
    if fail:
        sys.stderr.write(fail)
        sys.exit(101)
    # what `cargo vendor` writes: {path under vendor/: text}; by default one crate with the MIT text
    for rel, text in json.loads(open(os.environ["FAKE_VENDOR_FILES"]).read()).items():
        p = os.path.join(src, "vendor", rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        open(p, "w").write(text)
    os.makedirs(os.path.join(src, ".cargo"), exist_ok=True)
    open(os.path.join(src, ".cargo", "config.toml"), "w").write('[source.vendored-sources]\ndirectory = "vendor"\n')
    write_metadata(src, json.loads(os.environ.get("FAKE_PACKAGES", "[]")))
    sys.exit(0)
if "resolve" in a and a[0] == "env" and "sh" in a:  # the same resolution, over the stubs
    if os.environ.get("FAKE_RESOLVE_FAIL"):
        sys.stderr.write("error: failed to parse manifest")
        sys.exit(101)
    pkgs = json.loads(os.environ.get("FAKE_PACKAGES_AFTER") or os.environ.get("FAKE_PACKAGES", "[]"))
    write_metadata(mounts["/src"], pkgs)
    sys.exit(0)
if a[:1] == ["timeout"] and "build_rust" in a:
    target = [x for x in a if x.startswith("FB_RUST_TARGET=")][0].split("=", 1)[1]
    cfg = a[-2]
    d = mounts["/out"]
    name = os.path.basename(d)
    arch = "x86_64" if target.startswith("x86_64") else "aarch64"
    if name == os.environ.get("FAKE_CRASH"):
        sys.exit(70)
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
        self.vendor_files({"dep/Cargo.toml": "[package]\n", "dep/LICENSE-MIT": MIT})
        self.env = mock_env(FB_GIT_BASE="file://" + str(self.base), FB_GIT_PROTOCOL="file", FB_RETRY_SLEEP="0",
                            FB_DOCKER=str(t / "docker"), FRESHBENCH_BIN=str(t / "freshbench"), FB_IMAGE=IMAGE,
                            FAKE_LOG=str(self.log), FAKE_ELF_x86_64=str(t / "x86.elf"),
                            FAKE_ELF_aarch64=str(t / "a64.elf"), FAKE_ROWS="80")
        self.env.__enter__()

    def vendor_files(self, files):
        """The tree the fake `cargo vendor` writes under vendor/ ({path: text})."""
        (self.t / "vendor.json").write_text(json.dumps(files))
        os.environ["FAKE_VENDOR_FILES"] = str(self.t / "vendor.json")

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
        # M2-D21 is superseded (2026-12-21): a manifest's licence is never read, so the
        # rule no longer carries the root manifest's permissive list
        self.assertNotIn("manifest_license", RULE)
        self.assertNotIn("permissive", RULE)
        self.assertEqual(RULE["targets"], {"x86_64": "x86_64-unknown-linux-gnu",
                                           "aarch64": "aarch64-unknown-linux-gnu"})
        self.assertIn('include_bytes!("../../../../selection/m2-rust/rule.json")',
                      (ROOT / "crates/freshbench/src/lang/rust_prepare.rs").read_text())

    def test_the_dependency_gate_is_shared_and_preparation_reads_its_record(self):
        # the vendored crates go through the shared step (build/m2_qualify.py dependency_licenses), so
        # the rule no longer carries the pilot's id list
        self.assertEqual(RULE["license_gate"], "github-osi")
        self.assertNotIn("dependency_licenses", RULE)
        self.assertNotIn("dependency_license_exceptions", RULE)
        mq.check_rule(RULE)
        mr.check_rust_rule(RULE)
        # owner decision 2026-12-22: preparation keeps no licence list of its own; it reads the
        # qualification's records of the tree it prepares (`licence_evidence`), so a crate
        # qualification admits never fails prepare on its licence, and a crate with
        # no licence file stays discarded (a declared Cargo.toml `license` is never a text)
        src = (ROOT / "crates/freshbench/src/lang/rust_prepare.rs").read_text()
        self.assertNotIn("fn permissive(", src)
        self.assertNotIn('p["license"]', src)  # no declared crate expression is read
        for word in ("fn licence_evidence(", "dependency_license_record", "license_files", "candidates"):
            self.assertIn(word, src)
        note = RULE["open_decisions"]["dependency_licenses"]
        for word in ("licence_evidence", "M2-D24", "M2-D33", "dependency_license_missing", "declared",
                     "dev-dependencies", "freshbench-upstream-license", "upstream_fetch_failed"):
            self.assertIn(word, note)
        self.assertNotIn("rust_prepare::permissive", note)

    def test_only_the_github_osi_gate_and_no_manifest_licence(self):
        # the only licence gate this driver has is github-osi; M2-D21's manifest licence is refused
        cpp7 = {k: v for k, v in RULE.items() if k != "license_gate"}
        with self.assertRaises(SystemExit) as e:
            mr.check_rust_rule(cpp7)
        self.assertIn("github-osi", str(e.exception))
        with tempfile.TemporaryDirectory() as d:
            bad = dict(RULE, status="decided", manifest_license=["NOASSERTION"])
            (Path(d) / "r.json").write_text(json.dumps(bad))
            for cmd in (["screen", str(Path(d) / "r.json"), str(ROOT / "selection" / "m2-rust"), "0", d],
                        ["plan", str(Path(d) / "r.json"), str(ROOT / "selection" / "m2-rust"), "1"]):
                p = subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify_rust.py"), *cmd],
                                   capture_output=True, text=True)
                self.assertNotEqual(p.returncode, 0, cmd)
                self.assertIn("M2-D21", p.stderr, cmd)
                self.assertFalse((Path(d) / "screen.json").exists())

    def test_the_jobs_fit_their_timeouts(self):
        # the driver runs under the effective budgets (large_repository_budgets, M2-D23), so the
        # workflow's timeouts hold those, and a hosted job's 6 hours
        import yaml
        wf = yaml.safe_load(WORKFLOW.read_text())
        for rule in (RULE, mq.effective_rule(RULE)):
            b = rule["budget_s"]
            n = len(rule["configs"])
            build = n * (b["build"] + 120) + b["count"] + n * b["strip"] + b["pack"] + b["build_job_overhead"]
            self.assertEqual(mr.build_job_seconds(rule), build)
            self.assertLessEqual(build, wf["jobs"]["build"]["timeout-minutes"] * 60)
            screen = b["screen"] + 3 * (b["pull"] + 10) + 600
            self.assertEqual(mr.screen_job_seconds(rule), screen)
            self.assertLessEqual(screen, wf["jobs"]["screen"]["timeout-minutes"] * 60)
            # the build job's image step: three attempts of budget_s.pull, held by the job's overhead
            self.assertEqual(b["pull"], 600)
            self.assertLessEqual(3 * (b["pull"] + 10), b["build_job_overhead"])
            image = next(s for s in wf["jobs"]["build"]["steps"] if s.get("name") == "image")
            self.assertIn(f"timeout {b['pull']} docker pull", image["run"])
        for job in wf["jobs"].values():
            self.assertLessEqual(job.get("timeout-minutes", 360), 360)
        self.assertEqual(mq.effective_rule(RULE)["budget_s"], RULE["large_repository_budgets"]["budget_s"])


class SnapshotTest(unittest.TestCase):
    def test_the_candidate_scope_of_2026_12_21(self):
        # owner, second set (docs/rfc-m2-corpus.md 8.0, M2-D22): no cutoff, no star cap, every OSI
        # licence and other, 2 GiB, star bands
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


# ---- the Cargo gates ------------------------------------------------------------------------

class CargoGateTest(unittest.TestCase):
    def gate(self, files, lic="MIT", rule=None):
        with tempfile.TemporaryDirectory() as d:
            for rel, text in files.items():
                if text is None:
                    continue
                p = Path(d) / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(text)
            return mr.cargo_gates(rule or decided(), cand(0, "p", "c" * 40, lic=lic), d)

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

    def test_no_gate_reads_the_manifests_licence(self):
        # M2-D21 (b) is superseded: no candidate is held to its root Cargo.toml's declared
        # licence, and nothing is recorded from it
        for toml in (CARGO, CARGO + 'license = "MIT OR GPL-3.0"\n', CARGO + 'license-file = "LICENSE"\n',
                     CARGO + 'license = "LicenseRef-Proprietary"\n'):
            self.assertEqual(self.gate(project(**{"Cargo.toml": toml})), (None, {}), toml)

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


def crate(name, version="1.0.0", manifest="", **files):
    """What `cargo vendor` writes for one crate, without a licence file."""
    return {f"{name}/Cargo.toml": f'[package]\nname = "{name}"\nversion = "{version}"\nlicense = "MIT"\n{manifest}',
            f"{name}/.cargo-checksum.json": json.dumps({"files": {"src/lib.rs": "ab"}, "package": "c" * 64}),
            f"{name}/src/lib.rs": "pub fn theirs() {}\n", **{f"{name}/{k}": v for k, v in files.items()}}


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
        self.assertEqual((v["vendored_crates"], v["resolved_crates"], v["vendor_attempts"], v["license_files"]),
                         (1, 1, 1, ["LICENSE"]))
        self.assertEqual(v["vendored_license_files"], 1)
        # every vendored crate's licence files are recorded, unread
        dep = v["dependency_license_record"]
        self.assertEqual(dep["outside_every_dependency"], [])
        self.assertEqual(dep["dependencies"]["dep"]["dir"], "vendor/dep")
        self.assertEqual(dep["dependencies"]["dep"]["files"], ["vendor/dep/LICENSE-MIT"])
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
        # a GitHub licence outside the rule's OSI list, or one GitHub did not identify
        self.assertEqual(self.screen("cc0", project(), lic="CC0-1.0")["result"], "license_not_osi")
        self.assertEqual(self.screen("other", project(), lic="NOASSERTION")["result"], "license_not_osi")
        self.assertEqual(self.calls(), [])

    def test_no_cutoff_but_the_dates_are_recorded(self):
        # the open rule has no creation or root-commit cutoff: both dates stay metadata
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD)
        head = make_repo(self.base, "old", project(), date="2015-06-01T00:00:00+00:00")
        v = mr.screen(decided(), cand(0, "old", head, created="2014-01-01T00:00:00Z"), str(self.out / "old"),
                      str(self.work / "old"))
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["repo_created_at"], v["root_commit_at"]), ("2014-01-01T00:00:00Z", "2015-06-01T00:00:00Z"))
        self.assertEqual((v["band"], v["band_index"]), ("50-499", 0))

    def test_no_licence_text_is_read(self):
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD)
        self.vendor_files({"dep/Cargo.toml": "[package]\n", "dep/COPYING": ODD})
        v = self.screen("odd", project(LICENSE=ODD), lic="GPL-3.0")
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual(v["dependency_license_record"]["dependencies"]["dep"]["files"], ["vendor/dep/COPYING"])
        self.assertEqual((self.out / "odd" / "vendor" / "dep" / "COPYING").read_text(), ODD)

    def test_a_candidate_over_its_screen_budget_gets_a_verdict(self):
        # M2-D23: under the open rule, a fetch or clone that uses up the screen budget is the
        # candidate's budget_exceeded, never a silent drop; one that fails inside it stays infrastructure
        make_repo(self.base, "slow", project())
        rule = decided()
        rule["budget_s"]["screen"] = 0
        v = mr.screen(rule, cand(0, "slow", "f" * 40), str(self.out / "slow"), str(self.work / "slow"))
        self.assertEqual((v["result"], mq.kind(v["result"]), v["budget"]), ("budget_exceeded", "candidate", "screen"))
        v = mr.screen(decided(), cand(0, "slow", "f" * 40), str(self.out / "slow2"), str(self.work / "slow2"))
        self.assertEqual((v["result"], mq.kind(v["result"])), ("root_fetch_failed", "infrastructure"))

    def test_vendoring_output_that_is_not_utf8_is_still_the_candidates(self):
        os.environ["FAKE_VENDOR_BYTES"] = "1"
        v = self.screen("bytes", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("vendor_failed", "candidate"), v)
        self.assertIn("d\ufffd", v["why"])

    def test_a_committed_vendor_directory_is_replaced(self):
        # cargo vendor writes vendor/ anew; what the repository committed there never ships
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD)
        v = self.screen("cv", project(**{"vendor/old/LICENSE": ODD, "vendor/old/Cargo.toml": "[package]\n"}))
        self.assertEqual(v["result"], "screened", v)
        self.assertTrue(v["committed_vendor_replaced"])
        self.assertEqual(sorted(v["dependency_license_record"]["dependencies"]), ["dep"])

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

    def test_every_crate_a_target_uses_needs_a_licence_file(self):
        dep = {"dep/Cargo.toml": "[package]\n", "dep/LICENSE-MIT": MIT}
        for extra, want, why in (
                # a crate with no licence file: its Cargo.toml `license` is not one
                (crate("n"), "dependency_license_missing", ["n"]),
                (crate("n", NOTICE="Example\n"), "dependency_license_missing", ["n"]),
                # a licence file outside every crate directory is recorded, and a text is never read
                ({"LICENSE.stray": MIT, **crate("n", LICENSE=ODD)}, "screened", None)):
            os.environ["FAKE_PACKAGES"] = json.dumps(GOOD + [pkg("n", "/src/vendor/n/Cargo.toml", "MIT")])
            self.vendor_files({**dep, **extra})
            name = f"dep{len(self.calls())}"
            v = self.screen(name, project())
            self.assertEqual((v["result"], v.get("why")), (want, why), extra)
            self.assertEqual(mq.kind(v["result"]), "pass" if want == "screened" else "candidate")
            self.assertIn("dependency_license_record", v)
            self.assertEqual(v["excluded_crates"], [])
            self.assertEqual("tree_sha256" in v, want == "screened")
        self.assertEqual(v["dependency_license_record"]["outside_every_dependency"], ["vendor/LICENSE.stray"])
        self.assertTrue((self.out / name / "vendor" / "n" / "LICENSE").is_file())  # ships with the corpus

    def test_a_crate_no_target_uses_is_left_out_and_not_held_to_the_licence_gate(self):
        # owner, 2026-12-22: only the crates of the Linux builds are held to a licence file. cargo
        # needs every locked package's name, features and dependencies, so a stub of our own stays
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD)
        win = crate("win", "0.3.1", """description = "their words"
links = "win"
build = "build.rs"
[features]
default = ["a"]
a = ["dep:other"]
bench = ["unused/nightly"]
[dependencies.other]
version = "1"
optional = true
[dev-dependencies.unused]
version = "9"
[target.'cfg(windows)'.dependencies."od\\"d"]
version = "2"
default-features = false
""", COPYRIGHT="theirs\n")
        self.vendor_files({"dep/Cargo.toml": "[package]\n", "dep/LICENSE-MIT": MIT, **win})
        v = self.screen("win", project())
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["excluded_crates"], v["vendored_crates"], v["resolved_crates"]), (["win"], 2, 1))
        dest = self.work / "unpacked"
        self.assertTrue(mq.unpack_tree(str(self.out / "win-tree" / "src.tar.gz"), v["tree_sha256"], str(dest)))
        stub = dest / "vendor" / "win"
        self.assertEqual(sorted(str(p.relative_to(stub)) for p in stub.rglob("*") if p.is_file()),
                         [".cargo-checksum.json", "Cargo.toml", "LICENSE", "src/lib.rs"])
        self.assertEqual(tomllib.loads((stub / "Cargo.toml").read_text()), {
            "package": {"name": "win", "version": "0.3.1"},
            "features": {"default": ["a"], "a": ["dep:other"], "bench": ["unused/nightly"]},
            # a feature may name a dev-dependency (bumpalo's does): cargo refuses the manifest without it
            "dev-dependencies": {"unused": {"version": "9"}},
            "dependencies": {"other": {"version": "1", "optional": True}},
            "target": {"cfg(windows)": {"dependencies": {'od"d': {"version": "2", "default-features": False}}}}})
        self.assertEqual(json.loads((stub / ".cargo-checksum.json").read_text()), {"files": {}, "package": "c" * 64})
        self.assertIn("compile_error!", (stub / "src" / "lib.rs").read_text())  # never compiled unnoticed
        self.assertEqual((stub / "LICENSE").read_bytes(), (ROOT / "LICENSE").read_bytes())
        # the crate a target uses is untouched, and none of the left-out crate's files ships
        self.assertEqual((dest / "vendor" / "dep" / "LICENSE-MIT").read_text(), MIT)
        self.assertFalse((self.out / "win" / "vendor" / "win" / "COPYRIGHT").exists())
        # the record covers every directory of vendor/, as preparation checks it
        self.assertEqual(sorted(v["dependency_license_record"]["dependencies"]), ["dep", "win"])
        self.assertFalse(list(dest.glob(".fb-metadata*")))
        # the second resolution has no network
        runs = [" ".join(c) for c in self.calls() if c[0] == "run"]
        self.assertEqual(len(runs), 2)
        self.assertIn("--network bridge", runs[0])
        self.assertIn("--network none", runs[1])

    def vendored(self, edges, licensed=(), bare=()):
        """A project `p` whose vendored crates are `licensed` and `bare` (no licence file), with `edges`."""
        os.environ["FAKE_PACKAGES"] = json.dumps(
            [GOOD[0]] + [pkg(n, f"/src/vendor/{n}/Cargo.toml", "MIT") for n in (*licensed, *bare)])
        os.environ["FAKE_EDGES"] = json.dumps(edges)
        files = {}
        for n in licensed:
            files.update(crate(n, LICENSE=MIT))
        for n in bare:
            files.update(crate(n))
        self.vendor_files(files)

    def test_a_crate_only_dev_dependencies_reach_is_left_out_like_an_unused_one(self):
        # owner, 2026-12-24: `cargo build --bins` compiles no dev-dependency, so neither such a crate nor
        # what only it needs is in a binary
        self.vendored({"p": [["dep", None], ["devonly", "dev"]], "devonly": [["behind", None]]},
                      licensed=["dep"], bare=["devonly", "behind"])
        v = self.screen("dev", project())
        self.assertEqual(v["result"], "screened", v)
        self.assertEqual((v["excluded_crates"], v["resolved_crates"]), (["behind", "devonly"], 3))
        self.assertEqual(sorted(v["dependency_license_record"]["dependencies"]), ["behind", "dep", "devonly"])
        self.assertIn("compile_error!", (self.work / "dev" / "src" / "vendor" / "devonly" / "src" / "lib.rs").read_text())

    def test_build_dependencies_and_crates_also_used_by_the_build_are_held(self):
        self.vendored({"p": [["dep", None], ["b", "build"], ["both", "dev"]], "dep": [["both", None]]},
                      licensed=["dep"], bare=["b", "both"])
        v = self.screen("held", project())
        self.assertEqual((v["result"], v["why"], v["excluded_crates"]),
                         ("dependency_license_missing", ["b", "both"], []), v)

    def test_metadata_without_a_resolve_graph_is_infrastructure(self):
        os.environ.update(FAKE_PACKAGES=json.dumps(GOOD), FAKE_NO_RESOLVE="1")
        v = self.screen("nograph", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("infrastructure_error", "infrastructure"), v)

    def test_stubs_cargo_resolves_differently_are_infrastructure_never_the_candidates(self):
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD)
        self.vendor_files({"dep/Cargo.toml": "[package]\n", "dep/LICENSE-MIT": MIT, **crate("win")})
        os.environ["FAKE_PACKAGES_AFTER"] = json.dumps(GOOD[:1])
        v = self.screen("differs", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("crate_stub_failed", "infrastructure"), v)
        os.environ["FAKE_RESOLVE_FAIL"] = "1"
        v = self.screen("refused", project())
        self.assertEqual((v["result"], mq.kind(v["result"])), ("crate_stub_failed", "infrastructure"), v)
        self.assertIn("failed to parse manifest", v["why"])

    def test_the_verdict_keeps_which_crates_were_left_out(self):
        c = cand(0, "x", "c" * 40)
        rec = mq.fold(decided(), None, 0, {"run_id": "1", "result": "qualifies", "kind": "pass"},
                      {"excluded_crates": ["win"]}, {"repos": [c]})
        self.assertEqual(rec["excluded_crates"], ["win"])

    def test_a_package_outside_the_tree_is_refused(self):
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD + [pkg("o", "/elsewhere/o/Cargo.toml", "MIT")])
        v = self.screen("out", project())
        self.assertEqual((v["result"], v["why"]), ("dependency_outside_tree", ["o@1.0.0"]))
        # a workspace member is the project's own: its files are the project's licence files
        os.environ["FAKE_PACKAGES"] = json.dumps(GOOD + [pkg("m", "/src/crates/m/Cargo.toml", "AGPL-3.0-only")])
        v = self.screen("member", project())
        self.assertEqual((v["result"], v["resolved_crates"]), ("screened", 1))


# ---- the upstream repository's licence file (M2-D33) --------------------------------------------

UPSTREAM = "freshbench-upstream-license"


def published(name, sha, sub="", repository="https://github.com/owner/up", checksum="c" * 64, info=None, **files):
    """A crate as `cargo vendor` writes one from a registry, without a licence file: its repository and
    the commit cargo recorded when it was published."""
    manifest = f'repository = "{repository}"\n' if repository else ""
    if info is None:
        info = {"git": {"sha1": sha}, **({"path_in_vcs": sub} if sub else {})}
    out = crate(name, manifest=manifest, **files)
    out[f"{name}/.cargo-checksum.json"] = json.dumps({"files": {"src/lib.rs": "ab"}, "package": checksum})
    if info:
        out[f"{name}/.cargo_vcs_info.json"] = json.dumps(info)
    return out


class UpstreamTest(Case):
    def upstream(self, files, name="up"):
        files = {"README.md": "up\n", **files}
        return make_repo(self.base, name, files)

    def screen(self, name, vendor):
        os.environ["FAKE_PACKAGES"] = json.dumps([GOOD[0], pkg("n", "/src/vendor/n/Cargo.toml", "MIT")])
        self.vendor_files(vendor)
        head = make_repo(self.base, name, project())
        return mr.screen(decided(), cand(0, name, head), str(self.out / name), str(self.work / name),
                         str(self.out / f"{name}-tree"))

    def test_the_licence_file_of_the_publish_commit_is_added_to_the_crate(self):
        sha = self.upstream({"LICENSE": MIT})
        up = self.base / "owner" / "up"
        (up / "LICENSE").write_text("changed later\n")
        git(up, "commit", "-q", "-am", "later")
        v = self.screen("ok", published("n", sha))
        self.assertEqual(v["result"], "screened", v)
        rec = v["dependency_license_record"]["dependencies"]["n"]
        rel = f"vendor/n/{UPSTREAM}/LICENSE"
        self.assertEqual(rec["files"], [rel])
        self.assertEqual(rec["upstream"], {"repository": "https://github.com/owner/up", "commit": sha,
                                           "path": "", "files": ["LICENSE"]})
        self.assertEqual((self.out / "ok" / rel).read_text(), MIT)  # ships with the corpus
        dest = self.work / "unpacked"
        self.assertTrue(mq.unpack_tree(str(self.out / "ok-tree" / "src.tar.gz"), v["tree_sha256"], str(dest)))
        self.assertEqual((dest / rel).read_text(), MIT)

    def test_the_nearest_directory_with_a_licence_file_wins(self):
        sha = self.upstream({"LICENSE": MIT, "crates/n/COPYING": ODD, "crates/n/NOTICE": "n\n",
                             "crates/n/src/lib.rs": ""})
        v = self.screen("near", published("n", sha, "crates/n"))
        rec = v["dependency_license_record"]["dependencies"]["n"]
        self.assertEqual((v["result"], rec["upstream"]["path"], rec["upstream"]["files"]),
                         ("screened", "crates/n", ["COPYING", "NOTICE"]), v)

    def test_attribution_alone_is_passed_over_for_the_parent(self):
        sha = self.upstream({"LICENSE-APACHE": ODD, "crates/n/NOTICE": "n\n"})
        v = self.screen("parent", published("n", sha, "crates/n"))
        rec = v["dependency_license_record"]["dependencies"]["n"]
        self.assertEqual((v["result"], rec["upstream"]["path"], rec["files"]),
                         ("screened", "", [f"vendor/n/{UPSTREAM}/LICENSE-APACHE"]), v)

    def test_a_dirty_publish_is_recorded(self):
        sha = self.upstream({"LICENSE": MIT})
        v = self.screen("dirty", published("n", sha, info={"git": {"sha1": sha, "dirty": True}}))
        self.assertTrue(v["dependency_license_record"]["dependencies"]["n"]["upstream"]["dirty"], v)

    def test_a_crate_without_an_upstream_licence_file_is_still_missing(self):
        bare = self.upstream({"src/lib.rs": "", "NOTICE": "n\n"})
        good = self.upstream({"LICENSE": MIT, "crates/n/src/lib.rs": ""}, "good")
        repo = "https://github.com/owner/good"
        links = self.base / "owner" / "links"
        self.upstream({"real.txt": MIT}, "links")
        os.symlink("real.txt", links / "LICENSE")
        git(links, "add", "-A")
        git(links, "commit", "-q", "-m", "link")
        linked = git(links, "rev-parse", "HEAD")
        huge = self.upstream({"LICENSE": "x" * ((1 << 20) + 1)}, "huge")
        cases = {
            "no-licence": published("n", bare),
            "no-commit": published("n", "f" * 40, repository=repo),
            "no-repository": published("n", good, repository="https://github.com/owner/gone"),
            "no-vcs-info": published("n", good, repository=repo, info={}),
            "short-sha": published("n", good[:12], repository=repo),
            "not-github": published("n", good, repository="https://gitlab.com/owner/good"),
            "no-url": published("n", good, repository=""),
            "git-dependency": published("n", good, repository=repo, checksum=None),
            "traversal": published("n", good, "../..", repository=repo),
            "pathspec": published("n", good, ":(glob)**", repository=repo),
            "symlink": published("n", linked, repository="https://github.com/owner/links"),
            "too-large": published("n", huge, repository="https://github.com/owner/huge"),
        }
        for name, vendor in cases.items():
            with self.subTest(name):
                v = self.screen(name, vendor)
                self.assertEqual((v["result"], v.get("why"), mq.kind(v["result"])),
                                 ("dependency_license_missing", ["n"], "candidate"), v)
                self.assertNotIn("upstream", v["dependency_license_record"]["dependencies"]["n"])

    def test_an_upstream_that_cannot_be_reached_is_infrastructure(self):
        src = self.work / "net"
        for rel, text in published("n", "a" * 40).items():
            p = src / "vendor" / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        with mock_env(FB_GIT_BASE="https://127.0.0.1:1", FB_GIT_PROTOCOL="https"):
            res, why, found = mr.upstream_licences(decided(), str(src), ["n"], mq.Deadline(600))
        self.assertEqual((res, mq.kind(res), found), ("upstream_fetch_failed", "infrastructure", {}), why)
        self.assertFalse((src / "vendor" / "n" / UPSTREAM).exists())
        res, why, _ = mr.upstream_licences(decided(), str(src), ["n"], mq.Deadline(0))
        self.assertEqual(res, "upstream_fetch_failed", why)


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

    def test_a_builder_that_crashed_is_infrastructure(self):
        os.environ["FAKE_CRASH"] = "aarch64-rustc-Os"
        v = self.build()
        self.assertEqual((v["result"], v["failed_build"], mq.kind(v["result"])),
                         ("infrastructure_error", "aarch64-rustc-Os", "infrastructure"))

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
        for r in ("vendor_failed", "dependency_license_missing", "no_cargo_lock",
                  "rust_version_unsupported", "dependency_outside_tree", "cargo_toml_invalid", "no_root_cargo_toml",
                  "budget_exceeded", "license_not_osi", "unsupported_object_format"):
            self.assertEqual(mq.kind(r), "candidate", r)
        cands = {"repos": [cand(0, "p", "c" * 40) | {"full_name": "owner/p"}]}
        rec = None
        for run in ("1", "2"):
            a = {"run_id": run, "result": "vendor_fetch_failed", "kind": "infrastructure", "stage": "screen"}
            rec = mq.fold(decided(), rec, 0, a, None, cands)
        self.assertEqual((rec["result"], rec["final"], len(rec["attempts"])), ("infrastructure_failed_twice", True, 2))

    def test_plan_through_the_rust_driver_walks_the_bands_of_the_committed_snapshot(self):
        sel = ROOT / "selection" / "m2-rust"
        cands = mq.load_candidates(str(sel), RULE)
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "r.json").write_text(json.dumps(dict(RULE, status="decided")))
            drv = [sys.executable, str(ROOT / "build" / "m2_qualify_rust.py")]
            p = subprocess.run(drv + ["plan", str(Path(d) / "r.json"), str(sel), "4"], capture_output=True, text=True)
            self.assertEqual(p.returncode, 0, p.stderr)
            w = json.loads(p.stdout)
            # the bands in turn, each in hash order from its first candidate (build/m2_qualify.py plan)
            self.assertEqual([x["band"] for x in w], ["50-499", "500-4999", ">=5000", "50-499"])
            self.assertEqual([cands["repos"][x["index"]]["band_index"] for x in w], [0, 0, 0, 1])
            # the header file names the same snapshot
            p = subprocess.run(drv + ["plan", str(Path(d) / "r.json"), str(sel / "candidates.json"), "4"],
                               capture_output=True, text=True)
            self.assertEqual(json.loads(p.stdout), w)
            # a proposed rule opens no window
            p = subprocess.run(drv + ["plan", str(ROOT / "selection" / "m2-rust" / "rule.json"), str(sel), "2"],
                               capture_output=True, text=True)
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("proposed", p.stderr)
            # a plain candidate list is not the open rule's snapshot
            (Path(d) / "c.json").write_text(json.dumps({"repos": [cand(i, f"p{i}", "c" * 40) for i in range(3)]}))
            p = subprocess.run(drv + ["plan", str(Path(d) / "r.json"), str(Path(d) / "c.json"), "2"],
                               capture_output=True, text=True)
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("not an open snapshot", p.stderr)

    def test_screen_and_build_refuse_a_candidate_outside_its_bands_pinned_prefix(self):
        sel = ROOT / "selection" / "m2-rust"
        cands = mq.load_candidates(str(sel), RULE)
        out = next(c for c in cands["repos"] if "commit" not in c)
        with tempfile.TemporaryDirectory() as d:
            (Path(d) / "r.json").write_text(json.dumps(dict(RULE, status="decided")))
            for cmd in (["screen", str(Path(d) / "r.json"), str(sel), str(out["index"]), d],
                        ["build", str(Path(d) / "r.json"), str(sel), str(out["index"]), "x86_64", d, "t", "s"]):
                p = subprocess.run([sys.executable, str(ROOT / "build" / "m2_qualify_rust.py"), *cmd],
                                   capture_output=True, text=True, env=dict(os.environ, FB_WORK=d))
                self.assertNotEqual(p.returncode, 0, cmd)
                self.assertIn("pinned prefix", p.stderr, cmd)


# ---- the workflows ----------------------------------------------------------------------------

class WorkflowTest(unittest.TestCase):
    def test_manual_one_window_at_a_time_and_every_step_runs_the_rust_driver(self):
        import yaml
        text = WORKFLOW.read_text()
        wf = yaml.safe_load(text)
        self.assertEqual(list(wf[True]), ["workflow_dispatch"])
        # the one lock of every qualify-m2-* workflow (ci/test_m2_qualify_open.py checks the others)
        self.assertEqual(wf["concurrency"], {"group": "qualify-m2", "cancel-in-progress": False})
        self.assertEqual(wf["env"], {"RULE": "selection/m2-rust/rule.json", "SNAPSHOT": "selection/m2-rust",
                                     "PRIOR": "selection/m2-rust/qualification.jsonl"})
        self.assertNotIn("CANDIDATES", text)
        for cmd in ("stale", "plan", "screen", "passed", "build", "decide"):
            self.assertIn(f"python3 build/m2_qualify_rust.py {cmd}", text)
        for cmd in ("plan", "screen", "build", "decide"):
            self.assertRegex(text, rf'build/m2_qualify_rust\.py {cmd} "\$RULE" "\$SNAPSHOT"')
        self.assertNotIn("build/m2_qualify.py ", text)
        self.assertNotIn("m2-cpp", text)
        self.assertIn("actions/workflows/qualify-m2-rust.yml/runs", text)
        # plan refuses while any qualify-m2-* run is in progress, this workflow's older runs included
        plan = wf["jobs"]["plan"]["steps"][-1]["run"]
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", plan)
        self.assertIn("select(.databaseId != $GITHUB_RUN_ID)", plan)
        self.assertNotIn("&& continue", plan)
        screen = wf["jobs"]["screen"]
        self.assertEqual(screen["permissions"], {"contents": "read", "packages": "read"})
        steps = [s.get("name") for s in screen["steps"]]
        self.assertLess(steps.index("registry login"), steps.index("screen"))
        self.assertLess(steps.index("screen"), steps.index("registry logout"))

    def test_a_sweep_refuses_to_start_during_rust_qualification(self):
        # sweep.yml's guard globs every qualify-m2-*.yml, so this workflow is one of them
        sweep = (ROOT / ".github" / "workflows" / "sweep.yml").read_text()
        self.assertIn("for f in .github/workflows/qualify-m2-*.yml; do", sweep)
        self.assertTrue(WORKFLOW.match("qualify-m2-*.yml"))
        self.assertNotRegex(sweep, r"--workflow qualify-m2-[a-z0-9-]+\.yml")


if __name__ == "__main__":
    unittest.main()
