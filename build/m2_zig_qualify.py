#!/usr/bin/env python3
"""Qualification of the candidates of `m2-zig` (selection/m2-zig/rule.json, proposed; docs/rfc-m2-corpus.md
6.5, section 8.0 (the candidate scope of 2026-12-21), M2-D13, M2-D21 to M2-D24).

What is not Zig is build/m2_qualify.py's, called, not copied: the rule check and its effective budgets
(`check_rule`, `effective_rule`), the candidates (`load_candidates`: the open snapshot directory
selection/m2-zig, audited against the rule, fail closed, with each band's pinned prefix), the window
per popularity band (`plan`), the uncommitted-run check (`stale`), the build matrix (`passed`), the
root-commit fetch, the confined clone, the licence gate (`license_refused`, `project_licences`) and
the dependency gate (`dependency_licenses`), the tree packing, the confined `docker run`, the reads that
never follow a candidate's link, the strip verification and the verdict folding per band (`decide`).
<candidates> is the snapshot directory (or its `candidates.json` header). Steps, each one job of
.github/workflows/qualify-m2-zig.yml:

  toolchain <rule> <out-dir>
         the rule's Zig tarballs from ziglang.org, size and sha256 checked against the rule, written to
         <out-dir>/zig-<version>.tar.xz (one download per window; the screen jobs take them as an artifact).
  screen <rule> <candidates> <index> <out> <tree-dir> [<licence-dir>]   (FB_ZIG_TOOLCHAINS: that directory)
         no image: m2_qualify's open-rule screen (the licence GitHub detected one of the rule's OSI ids,
         `license_not_osi`; no cutoff, the creation and root-commit dates recorded; the clone; a fetch
         or clone that runs out of the screen budget is `budget_exceeded`); a `build.zig` at the root
         (`no_build_zig`); the one pinned release the candidate gets (`release_for`, "Zig version"
         below; `zig_version_mismatch` when its `build.zig.zon` asks for a newer one than all of them);
         a Zig source outside vendored and
         generated directories defining `main` (`no_main`); the packages of the manifest fetched with
         that release (`zig build --fetch=all`, which fetches and exits before the build script is
         compiled: nothing of the candidate runs) into `zig-pkg/`, the package directory of Zig 0.16
         and later (0.15's packages are moved there from its global cache; a
         fetch that runs out of the screen budget is `budget_exceeded` too); a licence file of the
         project's own (`no_license_text`), then `dependency_licenses` over every package
         `zig-pkg/<hash>` with `within="zig-pkg"`: a licence file each (`dependency_license_missing`,
         `dependency_license_record`). No licence file is read. Writes <out>/screen.json, the licence files to <licence-dir>
         and the tree, packages included, to <tree-dir>/src.tar.gz.
  build  <rule> <candidates> <index> <arch> <out> <tree.tar.gz> <screen.json>
         every mode of one architecture in the pinned image, offline and confined: `zig build install
         -Dtarget=<target> -Doptimize=<mode>` and nothing else imposed (M2-D13 (c), see below); the
         installed executables, the mode and target each was compiled with (from `--verbose`), and
         the measurements of build/m2_zig_measure.py (run in the image); the strip verification.
  decide <rule> <candidates> <verdict-dir> --out <dir> --window <window.json> [--prior q.jsonl]
         m2_qualify's decide (per popularity band), keeping the Zig screen measurements in each
         candidate's record.
  smoke  <rule> <project-dir>
         the image check of image-lang.yml: the image's Zigs are the rule's, and a tiny project builds
         with each of them in every mode on every architecture with the qualification's own steps.
  plan, stale, passed: exactly m2_qualify's.

Build control (M2-D13). `zig build` runs the project's build.zig; its build runner spawns the
compiler by its own path (a `zig` wrapper on PATH is called once, for `zig build`, and never for a
`build-exe`: measured with 0.17.1) and adds `-fllvm`, `--emit-relocs` or `-ffunction-sections` only
when build.zig asks (lib/compiler/Maker/Step/Compile.zig). So the gate imposes only what a project
declares itself through `standardTargetOptions` and `standardOptimizeOption`, edits nothing and
wraps nothing, and checks that it took: every installed executable must have been compiled with
`-O<mode>` and `-target <target>` (`--verbose` prints each compiler command) and be an ELF of the
architecture. A project that does not declare the options, hard-codes another mode or target, or
installs a file it did not compile fails with `flags_not_applicable`. The backend, the linker and
`.rela.text` are recorded per build, not imposed.

Zig version (M2-D27). The rule pins one release of each series it covers (`zig.releases`), because a
project written for one series rarely builds with another. Each candidate gets exactly one of them,
chosen before anything is fetched or built, from its own pinned tree and the snapshot and never from
a build's outcome (`release_for`): the oldest pinned release that is not below its manifest's
`minimum_zig_version`; without a readable minimum, the newest pinned series already released on the
pinned commit's date, or the oldest one when the commit predates them all. A manifest asking for a
newer Zig than every pinned one fails at the screen; a build script that does not compile or run with
the chosen release fails with `build_script_failed`, project code that does not compile with
`build_failed`. No candidate is tried with a second release. Releases before 0.15 are not pinned: they
have no `--fetch=all`, so a lazy package could only be fetched by running the candidate's build script
on the runner. What differs between the releases' command lines is `CLI`, measured per release.

Verdicts of the candidate: no_build_zig, zig_version_mismatch, no_main, dependency_unavailable,
dependency_license_missing, flags_not_applicable, build_script_failed,
build_failed, build_timeout, no_exe_artifact, no_dwarf, too_few_functions, output_too_large,
strip_failed, and m2_qualify's screen verdicts (budget_exceeded among them). Infrastructure
(retried, then infrastructure_failed_twice): m2_qualify's, plus dependency_fetch_failed (a network
failure fetching a package), measure_failed and toolchain_failed. Environment: m2_qualify's, plus
FB_ZIG_TOOLCHAINS (screen).
"""
import json, os, re, shutil, subprocess, sys, tarfile, time, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import m2_qualify as mq  # noqa: E402

# Zig's infrastructure results join m2_qualify's set in this process only (kind() reads it)
ZIG_INFRASTRUCTURE = {"dependency_fetch_failed", "measure_failed", "toolchain_failed"}
mq.INFRASTRUCTURE.update(ZIG_INFRASTRUCTURE)
# what the screen measured, kept in the candidate's record by decide
SCREEN_KEYS = ("build_zig", "zon", "zig_release", "packages")  # m2_qualify keeps license_files and dependency_license_record
MEASURE = os.path.join(HERE, "m2_zig_measure.py")
PKG_DIR = "zig-pkg"  # a project's packages: where `zig build --fetch` puts them since Zig 0.16
OLD_MODES = {"debug": "Debug", "safe": "ReleaseSafe", "fast": "ReleaseFast", "small": "ReleaseSmall"}
# What a release's `zig build` calls things, measured with that release (corpus/m2-zig/README.md):
# `modes` its -Doptimize names for the rule's modes, `seed` the fixed step order, `global_packages`
# whether it reads packages from the global cache's p/ and not from the build root's zig-pkg/. A
# release without an entry is refused by `check_rule`.
CLI = {
    "0.15.2": {"modes": OLD_MODES, "seed": ["--seed", "0"], "global_packages": True},
    "0.16.0": {"modes": OLD_MODES, "seed": ["--seed", "0"], "global_packages": False},
    # 0.17.1 refuses `--seed 0`, whatever its help says
    "0.17.1": {"modes": {m: m for m in OLD_MODES}, "seed": ["--seed=0"], "global_packages": False},
}
MACHINE = {"x86_64": "EM_X86_64", "aarch64": "EM_AARCH64"}
MAIN_RE = re.compile(r"\b(?:pub|export)\s+fn\s+main\s*\(")
SKIP_DIRS = ("vendor", "third_party", "thirdparty", "external", "deps", PKG_DIR, ".zig-cache", "zig-cache",
             "zig-out", ".git")
VERSION = re.compile(r"^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.+-]+))?$")
LOG_LIMIT = 64 << 20
# a package fetch that failed on the network, not on what the manifest declares
TRANSIENT = re.compile(r"server connection failed|bad HTTP response code: '(?:408|429|5\d\d)|timed out|"
                       r"Timeout|ConnectionReset|NetworkUnreachable|NameServerFailure|UnknownHostName|"
                       r"TlsInitializationFailed|EndOfStream", re.I)
ZON_ERROR = re.compile(r"build\.zig\.zon:\d+:\d+: error: (.*)")
# a build script that does not compile, or (0.17: "configure command", before: "crashed") that panics
BUILD_SCRIPT_ERROR = re.compile(r"(?:^|/)build\.zig:\d+:\d+: error: |^error: configure command |"
                                r"^error: the following build command crashed", re.M)
INVALID_OPTION = re.compile(r'^error: invalid option: (?:"(?:target|optimize)"|-D(?:target|optimize)\b)', re.M)
ERROR_LINE = re.compile(r"^.*\berror: .*$", re.M)
# a command `--verbose` prints: after `info(verbose): ` in 0.17, bare before it
VERBOSE = re.compile(r"^(?:info\(verbose\): (.*)|(/opt/zig-[0-9.]+/zig build-(?:exe|obj|lib) .*|install -C .*))$", re.M)


def load(path):
    return mq.load(path)


def sha256_file(path):
    return mq.sha256_file(path)


# ---- Zig version and build.zig.zon ---------------------------------------------------------------

def version_key(v):
    """A semantic version as a sortable tuple (a pre-release sorts before its release); None if v is
    not one."""
    m = VERSION.match((v or "").strip())
    if not m:
        return None
    pre = m.group(4)
    return (int(m.group(1)), int(m.group(2)), int(m.group(3)), 0 if pre else 1, pre or "")


def strip_comments(text):
    """A .zon file without its `//` comments; strings (which hold URLs) are kept whole."""
    out, i, n, in_str = [], 0, len(text), False
    while i < n:
        ch = text[i]
        if in_str:
            out.append(ch)
            if ch == "\\" and i + 1 < n:
                out.append(text[i + 1])
                i += 2
                continue
            if ch == '"' or ch == "\n":
                in_str = False
        elif ch == '"':
            in_str = True
            out.append(ch)
        elif text.startswith("//", i):
            while i < n and text[i] != "\n":
                i += 1
            continue
        else:
            out.append(ch)
        i += 1
    return "".join(out)


def read_zon(src, pinned):
    """What the screen records of build.zig.zon, or None when there is none. `fit` is `newer` when the
    manifest's minimum_zig_version is above the pinned Zig, `ok` when it is not, `unparsable` or
    `undeclared`."""
    path = os.path.join(src, "build.zig.zon")
    if not mq.regular(path):
        return None
    try:
        text = mq.read_under(src, "build.zig.zon", 1 << 20).decode("utf-8", "replace")
    except OSError as e:
        return {"error": str(e)[:200], "fit": "unparsable", "minimum_zig_version": None}
    t = strip_comments(text)
    m = re.search(r'\.minimum_zig_version\s*=\s*"([^"]*)"', t)
    want = m.group(1) if m else None
    if want is None:
        fit = "undeclared"
    elif version_key(want) is None:
        fit = "unparsable"
    else:
        fit = "newer" if version_key(want) > version_key(pinned) else "ok"
    return {"minimum_zig_version": want, "fit": fit,
            "url_dependencies": len(re.findall(r"\.url\s*=", t)),
            "path_dependencies": len(re.findall(r"\.path\s*=", t)),
            "lazy_dependencies": len(re.findall(r"\.lazy\s*=\s*true", t))}


def release_for(rule, zon, commit_date):
    """The pinned release a candidate gets, and what chose it: (release or None, reason). See "Zig
    version" in the module comment. `zon` is `read_zon`'s record, `commit_date` the snapshot's."""
    releases = rule["zig"]["releases"]  # oldest first (check_rule)
    want = version_key((zon or {}).get("minimum_zig_version"))
    if want is not None:
        fits = [r for r in releases if version_key(r["version"]) >= want]
        return (fits[0] if fits else None), "minimum_zig_version"
    out = [r for r in releases if r["series_since"] <= commit_date[:10]]
    return (out[-1] if out else releases[0]), "commit_date"


def newest(rule):
    return rule["zig"]["releases"][-1]["version"]


def zig_in_image(release):
    return f"/opt/zig-{release['version']}/zig"


def has_main(src):
    """A Zig source outside vendored and generated directories defines `main` (`pub fn main(` or
    `export fn main(`), reading regular files only."""
    for r, ds, fs in os.walk(src, followlinks=False):
        ds[:] = [d for d in ds if d not in SKIP_DIRS and not os.path.islink(os.path.join(r, d))]
        for f in fs:
            p = os.path.join(r, f)
            if not f.endswith(".zig") or not mq.regular(p):
                continue
            try:
                with open(p, errors="replace") as fh:
                    if MAIN_RE.search(fh.read()):
                        return True
            except OSError:
                continue
    return False


# ---- the toolchain on the runner (screen only: fetching packages) -------------------------------------

def download(url, dest, tries=3):
    last = None
    for i in range(tries):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "freshbench-m2-zig"}),
                                        timeout=300) as r, open(dest, "wb") as f:
                shutil.copyfileobj(r, f, 1 << 20)
            return
        except OSError as e:
            last = e
            time.sleep(float(os.environ.get("FB_RETRY_SLEEP", "15")) * (2 ** i))
    raise RuntimeError(f"download {url}: {last}")


def check_tarball(release, path):
    """None if `path` is that release's Zig tarball (size and sha256), else why not."""
    if not mq.regular(path):
        return f"{path}: not a regular file"
    if os.path.getsize(path) != release["size"]:
        return f"size {os.path.getsize(path)} is not {release['size']}"
    got = sha256_file(path)
    return None if got == release["sha256"] else f"sha256 {got} is not {release['sha256']}"


def tarball_name(release):
    return f"zig-{release['version']}.tar.xz"


def toolchain(rule, out):
    os.makedirs(out, exist_ok=True)
    for r in rule["zig"]["releases"]:
        dest = os.path.join(out, tarball_name(r))
        download(r["tarball"], dest)
        why = check_tarball(r, dest)
        if why:
            os.unlink(dest)
            raise SystemExit(f"the Zig {r['version']} tarball is not the rule's: {why}")
    return out


def unpack_zig(release, toolchains, work):
    """The release's checked tarball, of the directory `toolchains`, unpacked under `work`; the path
    of its `zig`. Raises RuntimeError."""
    tarball = os.path.join(toolchains or "", tarball_name(release))
    why = check_tarball(release, tarball)
    if why:
        raise RuntimeError(why)
    dest = os.path.join(work, "zig")
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    with tarfile.open(tarball, "r:xz") as t:
        t.extractall(dest, filter="data")
    tops = os.listdir(dest)
    exe = os.path.join(dest, tops[0], "zig") if len(tops) == 1 else ""
    if not mq.regular(exe):
        raise RuntimeError("no zig in the tarball")
    return exe


def fetch_packages(rule, src, work, zig, deadline, global_packages=False):
    """`zig build --fetch=all` in the clone: every package of the manifest, lazy ones included, into
    `<src>/zig-pkg/` (`global_packages`: moved there from the global cache, where Zig 0.15 keeps them;
    a project that has a `zig-pkg/` of its own is then refused). Zig exits after the fetch, before it
    compiles build.zig. A failure Zig attributes to the manifest (a 404, a hash mismatch, an invalid manifest) is the candidate's
    (`dependency_unavailable`); a network failure is retried, then `dependency_fetch_failed`.
    Returns None or the failure's record."""
    # no ZIG_* variable of the runner's (ZIG_LOCAL_PKG_DIR would move the packages out of the tree);
    # both caches outside the tree, which is packed for the builds
    env = {k: v for k, v in os.environ.items() if not k.startswith("ZIG_")}
    env.update(HOME=os.path.join(work, "home"), ZIG_GLOBAL_CACHE_DIR=os.path.join(work, "zig-global-cache"),
               ZIG_LOCAL_CACHE_DIR=os.path.join(work, "zig-local-cache"))
    os.makedirs(env["HOME"], exist_ok=True)
    # Zig 0.16.0 saves a .zip package in the global cache's tmp/ and fails when that is not there yet
    # (measured; 0.15.2 and 0.17.1 create it), which it reports as the manifest's error
    os.makedirs(os.path.join(env["ZIG_GLOBAL_CACHE_DIR"], "tmp"), exist_ok=True)
    dest = os.path.join(src, PKG_DIR)
    if global_packages and os.path.lexists(dest):
        return {"result": "dependency_unavailable", "why": [f"the project has its own {PKG_DIR}"]}
    pause = float(os.environ.get("FB_RETRY_SLEEP", "15"))
    tail = ""
    for i in range(3):
        try:
            p = subprocess.run([zig, "build", "--fetch=all", "--color", "off"], cwd=src, env=env,
                               capture_output=True, text=True, errors="replace",
                               timeout=deadline.left(rule["budget_s"]["fetch"]))
        except subprocess.TimeoutExpired:
            tail = "timeout: zig build --fetch"
        else:
            if p.returncode == 0:
                fetched = os.path.join(env["ZIG_GLOBAL_CACHE_DIR"], "p")
                if global_packages and os.path.isdir(fetched):
                    shutil.move(fetched, dest)
                return None
            tail = p.stderr[-2000:]
            errs = ZON_ERROR.findall(p.stderr)
            if errs and not any(TRANSIENT.search(e) for e in errs):
                return {"result": "dependency_unavailable", "why": errs[:5]}
        if i < 2:
            deadline.sleep(pause * (2 ** i))
    return {"result": "dependency_fetch_failed", "why": tail[-500:]}


def packages(src):
    d = os.path.join(src, PKG_DIR)
    if not os.path.isdir(d) or os.path.islink(d):
        return []
    return sorted(e for e in os.listdir(d) if os.path.isdir(os.path.join(d, e)) and not os.path.islink(os.path.join(d, e)))


# ---- screen -------------------------------------------------------------------------------------------

def screen(rule, c, lic_dir, work, tree_dir=None, toolchains=None):
    """m2_qualify's screen (its open-rule path: no cutoff unless the rule has one, the dates recorded,
    `budget_exceeded`) with the Zig steps between the clone and the licence files: the project's,
    then `package_licenses` over every package in `zig-pkg/`. The first failure is the verdict."""
    v = mq.base_record(c)
    cut = rule["candidates"].get("created_on_or_after")  # an open rule has no cutoff (RFC 8.0)
    root_cut = rule.get("root_commit_on_or_after")
    refused = mq.license_refused(rule, c)
    if refused:
        return {**v, "result": refused}
    if not c["commit"]:
        return {**v, "result": "no_head"}
    if cut is not None and mq.utc(c["created_at"]) < mq.utc(cut):
        return {**v, "result": "created_before_cutoff"}
    deadline = mq.Deadline(rule["budget_s"]["screen"])

    def over_budget(stage, why):
        """M2-D23: an open rule's candidate that used up the screen budget gets a verdict."""
        if mq.is_open(rule) and deadline.expired():
            return {**v, "result": "budget_exceeded", "budget": "screen", "stage": stage, "why": str(why)[-500:]}
        return None

    try:
        flt, roots = mq.fetch_roots(c["full_name"], c["commit"], work, deadline)
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        return over_budget("root_fetch", e) or {**v, "result": "root_fetch_failed", "why": str(e)[-500:]}
    if root_cut is None:  # recorded as metadata, never a gate
        if not roots:
            return {**v, "result": "root_fetch_failed", "why": f"no root commit reachable from {c['commit']}"}
        ok, first = True, mq.earliest_root(roots)
    else:
        ok, first = mq.root_verdict(roots, root_cut)
    v.update(root_commits=[r for r, _ in roots], root_commit_dates=[d for _, d in roots],
             root_commit_at=first, root_fetch_filter=flt)
    if not ok:
        return {**v, "result": "root_commit_before_cutoff"}
    src = os.path.join(work, "src")
    ok, subs, why = mq.clone(c["full_name"], c["commit"], src, deadline)
    if not ok:
        return over_budget("clone", why) or {**v, "result": "clone_failed", "why": why}
    v["submodules"] = subs
    v["build_zig"] = mq.regular(os.path.join(src, "build.zig"))
    if not v["build_zig"]:
        return {**v, "result": "no_build_zig"}
    zon = read_zon(src, newest(rule))
    v["zon"] = zon
    release, by = release_for(rule, zon, c["commit_date"])
    if release is None:
        return {**v, "result": "zig_version_mismatch"}
    v["zig_release"] = {"version": release["version"], "by": by}
    if not has_main(src):
        return {**v, "result": "no_main"}
    if zon is not None:
        try:
            zig = unpack_zig(release, toolchains, work)
        except (RuntimeError, OSError, tarfile.TarError) as e:
            return {**v, "result": "toolchain_failed", "why": str(e)[-500:]}
        bad = fetch_packages(rule, src, work, zig, deadline, CLI[release["version"]]["global_packages"])
        v["packages"] = packages(src)
        if bad:
            if bad["result"] == "dependency_fetch_failed":
                return over_budget("package_fetch", bad["why"]) or {**v, **bad}
            return {**v, **bad}
    else:
        v["packages"] = packages(src)
    texts = mq.license_texts(src)
    v["license_files"] = texts
    for rel in texts:  # licence files ship with the corpus, the packages' included
        dst = os.path.join(lic_dir, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(os.path.join(src, rel), dst, follow_symlinks=False)
    # a package's licence file is never the project's; the packages' are the dependency gate's
    own = [t for t in texts if not t.startswith(f"{PKG_DIR}/")]
    result, _ = mq.project_licences(rule, src, own)
    if result:
        return {**v, "result": result}
    result, bad = package_licenses(rule, src, v)
    if result:
        return {**v, "result": result, "why": bad[:20]}
    if tree_dir:
        v["tree_sha256"] = mq.pack_tree(src, os.path.join(tree_dir, "src.tar.gz"))
    return {**v, "result": "screened"}


def package_licenses(rule, src, v):
    """A licence file for every fetched package: m2_qualify's `dependency_licenses` with each package's
    directory `zig-pkg/<hash>` and `within="zig-pkg"` (where `fetch_packages` leaves every package,
    whatever the release). The record is the screen's
    `dependency_license_record`. Returns (result or None, the packages without one):
    `dependency_license_missing`."""
    deps = {p: f"{PKG_DIR}/{p}" for p in v["packages"]}
    result, bad, record = mq.dependency_licenses(rule, src, deps, within=PKG_DIR)
    v["dependency_license_record"] = record
    return result, bad


def check_rule(rule):
    """m2_qualify's `check_rule`, and the github-osi gate: the packages Zig fetches have no licence step
    under any other, so a rule naming another is refused, never half applied. The pinned releases are
    oldest first, one per series, each with a measured command line (`CLI`)."""
    mq.check_rule(rule)
    versions = [r["version"] for r in rule["zig"]["releases"]]
    unknown = [v for v in versions if v not in CLI]
    if not versions or unknown:
        raise SystemExit(f"zig.releases: no measured command line for {unknown or 'any release'}")
    series = [version_key(v)[:2] for v in versions]
    since = [r["series_since"] for r in rule["zig"]["releases"]]
    if series != sorted(set(series)) or since != sorted(set(since)):
        raise SystemExit("zig.releases: not one release per series, oldest first")
    mq.require_github_osi(rule, "the Zig screen")
    return rule


def rule_and_candidates(rule_path, cands_path):
    """The rule (checked, with its effective budgets) and its audited candidates (`load_candidates`)."""
    rule = mq.effective_rule(check_rule(load(rule_path)))
    return rule, mq.load_candidates(cands_path, rule)


# ---- build --------------------------------------------------------------------------------------------

def build_name(arch, mode):
    """`zig-debug` (x86_64), `aarch64-zig-debug` (others), as m2_qualify names its builds."""
    return f"{'' if arch == 'x86_64' else arch + '-'}zig-{mode}"


def zig_cmd(release, target, mode, budget):
    """The command a build container runs: the candidate's release in the source root, with the target
    and the mode as the project's own -D options, the caches and the install prefix in /out, the build
    runner's step order fixed and every compiler command printed (`--verbose`). A release that reads
    its packages from the global cache (0.15) finds the tree's zig-pkg/ linked there."""
    cli = CLI[release["version"]]
    inner = ["env", "ZIG_GLOBAL_CACHE_DIR=/out/.zig-global-cache", "ZIG_LOCAL_CACHE_DIR=/out/.zig-local-cache",
             "timeout", str(budget), zig_in_image(release), "build", "install", f"-Dtarget={target}",
             f"-Doptimize={cli['modes'][mode]}", "--prefix", "/out/prefix", *cli["seed"], "--verbose", "--color",
             "off", "--summary", "none"]
    link = f"[ ! -d /src/{PKG_DIR} ] || {{ mkdir -p /out/.zig-global-cache && " \
           f"ln -s /src/{PKG_DIR} /out/.zig-global-cache/p; }} && " if cli["global_packages"] else ""
    return ["sh", "-c", link + 'cd /src && exec "$@"', "sh", *inner]


def run_zig_build(rule, release, image, src, builds_dir, name, target, mode, logs):
    """One `zig build` in the image, with a fresh `builds_dir/name` of its own as /out and its log
    outside every mount. Returns (status, seconds): `ok`, `failed`, `timeout` or `docker_error`."""
    os.makedirs(builds_dir, exist_ok=True)
    d = mq.fresh_dir(os.path.join(builds_dir, name))
    os.makedirs(logs, exist_ok=True)
    budget = rule["budget_s"]["build"]
    cname = f"m2z-{os.getpid()}-{name}"
    fd = os.open(os.path.join(logs, f"{name}.log"), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644)
    t0 = time.monotonic()
    with os.fdopen(fd, "w") as log:
        try:
            p = subprocess.run(mq.docker_cmd(rule, image, [f"{src}:/src:ro", f"{d}:/out"],
                                             zig_cmd(release, target, mode, budget), cname),
                               stdout=log, stderr=subprocess.STDOUT, timeout=budget + 120)
        except subprocess.TimeoutExpired:
            mq.docker_kill(cname)
            return "timeout", round(time.monotonic() - t0)
    secs = round(time.monotonic() - t0)
    if p.returncode == 0:
        return "ok", secs
    if p.returncode == 124:
        return "timeout", secs
    if p.returncode in (125, 126, 127):
        return "docker_error", secs
    return "failed", secs


def read_log(logs, name):
    """The tail of a build's log (the runner wrote it from the container's output)."""
    path = os.path.join(logs, f"{name}.log")
    with open(path, "rb") as f:
        f.seek(max(0, os.path.getsize(path) - LOG_LIMIT))
        return f.read().decode("utf-8", "replace")


def failure(log):
    """The candidate's verdict for a `zig build` that exited non-zero, and its first error lines."""
    errs = [e.strip()[:300] for e in ERROR_LINE.findall(log)][:10]
    if INVALID_OPTION.search(log):
        return "flags_not_applicable", errs
    if BUILD_SCRIPT_ERROR.search(log):
        return "build_script_failed", errs
    return "build_failed", errs


def verbose_lines(log):
    return [(a or b).split() for a, b in VERBOSE.findall(log)]


def installs(log):
    """{installed path: source path} from the `install -C <source> <dest>` lines of `--verbose`."""
    out = {}
    for t in verbose_lines(log):
        if len(t) == 4 and t[0] == "install" and t[1] == "-C":
            out[t[3]] = t[2]
    return out


def compile_flags(log, name):
    """The `-O` and `-target` values of every compiler command whose `--name` is `name`: a list of
    ({"O": [...], "target": [...]}), one per command. A module without `-O` is compiled in the
    compiler's default mode (debug); a command without `-target` builds for the host."""
    out = []
    for t in verbose_lines(log):
        if len(t) < 2 or t[1] not in ("build-exe", "build-obj", "build-lib"):
            continue
        if not any(t[i] == "--name" and i + 1 < len(t) and t[i + 1] == name for i in range(len(t))):
            continue
        o, tgt = [], []
        for i, a in enumerate(t):
            if a.startswith("-O") and len(a) > 2:
                o.append(a[2:])
            elif a == "-O" and i + 1 < len(t):
                o.append(t[i + 1])
            elif a == "-target" and i + 1 < len(t):
                tgt.append(t[i + 1])
        out.append({"O": o, "target": tgt})
    return out


def elf_kind(head):
    """(machine, type) names of an ELF header, None if `head` is not a little-endian ELF."""
    if len(head) < 20 or head[:4] != b"\x7fELF" or head[5] != 1:
        return None
    e_type = int.from_bytes(head[16:18], "little")
    e_machine = int.from_bytes(head[18:20], "little")
    return ({62: "EM_X86_64", 183: "EM_AARCH64"}.get(e_machine, f"EM_{e_machine}"),
            {2: "ET_EXEC", 3: "ET_DYN"}.get(e_type, f"ET_{e_type}"))


def installed_exes(d, limit):
    """The ELF executables in <build>/prefix/bin, read without following a link: [(name, bytes)].
    Raises mq.TooLarge past `limit` bytes in all."""
    try:
        fd = mq.open_under(d, "prefix/bin", mq.DIR_FLAGS)
    except OSError:
        return []
    try:
        with os.scandir(fd) as it:
            names = sorted(e.name for e in it)
    finally:
        os.close(fd)
    out, total = [], 0
    for n in names:
        try:
            data = mq.read_under(d, f"prefix/bin/{n}", limit - total)
        except mq.TooLarge:
            raise
        except OSError:
            continue  # a link, a directory or a FIFO is not an installed executable
        k = elf_kind(data[:64])
        if k and k[1] in ("ET_EXEC", "ET_DYN"):
            total += len(data)
            out.append((n, data))
    return out


def measure(rule, image, binsdir, names, name):
    """build/m2_zig_measure.py in the image on a read-only mount of the runner's copies; its record,
    or raises RuntimeError."""
    cname = f"m2z-{os.getpid()}-measure-{name}"
    cmd = mq.docker_cmd(rule, image, [f"{binsdir}:/in:ro", f"{MEASURE}:/fb/m2_zig_measure.py:ro"],
                        ["timeout", str(rule["budget_s"]["measure"]), "python3", "-I", "/fb/m2_zig_measure.py",
                         "/src", f"/src/{PKG_DIR}", "--", *[f"/in/{n}" for n in names]], cname)
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=rule["budget_s"]["measure"] + 120)
    except subprocess.TimeoutExpired:
        mq.docker_kill(cname)
        raise RuntimeError("measure: timeout")
    if p.returncode or len(p.stdout) > LOG_LIMIT:
        raise RuntimeError(f"measure: exit {p.returncode}: {p.stderr[-300:]!r}")
    rec = json.loads(p.stdout)
    bins = rec.get("binaries") if isinstance(rec, dict) else None
    if not isinstance(bins, list) or sorted(b.get("file") for b in bins) != sorted(names):
        raise RuntimeError("measure: not one record per binary")
    bad = [b for b in bins if b.get("error")]
    if bad:
        raise RuntimeError(f"measure: {bad[0]['file']}: {bad[0]['error']}")
    return bins


SUMMARY = ("file", "sha256", "size", "machine", "type", "interp", "rela_text", "comment", "dwarf_cus", "languages",
           "backend", "project_zig_functions", "project_other_functions", "owner_by_comp_dir",
           "functions_without_declaration")


def one_build(rule, release, image, src, dirs, arch, mode, count):
    """One mode of one architecture with one release: (failure or None, record, the snapshot dir).
    `count` applies the function minimum. `dirs`: builds, snap and logs directories."""
    bdir, sdir, ldir = dirs
    name, target = build_name(arch, mode), rule["targets"][arch]
    status, secs = run_zig_build(rule, release, image, src, bdir, name, target, mode, ldir)
    rec = {"mode": mode, "target": target, "status": status, "seconds": secs, "success": status == "ok"}
    if status == "docker_error":
        return "docker_error", rec, None
    if status == "timeout":
        return "build_timeout", rec, None
    log = read_log(ldir, name)
    if status == "failed":
        why, rec["errors"] = failure(log)
        return why, rec, None
    d = os.path.join(bdir, name)
    try:
        exes = installed_exes(d, rule["max_build_output_bytes"])
    except mq.TooLarge:
        return "output_too_large", rec, None
    rec["binaries"] = [n for n, _ in exes]
    if not exes:
        return "no_exe_artifact", rec, None
    ins = installs(log)
    names = CLI[release["version"]]["modes"]
    flags = {}
    for n, _ in exes:
        srcpath = ins.get(f"/out/prefix/bin/{n}")
        # an installed file the build compiled comes from its cache (`.../o/<hash>/<artifact>`)
        art = os.path.basename(srcpath) if srcpath and "/.zig-local-cache/o/" in srcpath else None
        cmds = compile_flags(log, art) if art else []
        flags[n] = {"artifact": art, "commands": cmds}
        took = bool(cmds) and all(set(c["O"] or [names["debug"]]) == {names[mode]} and set(c["target"]) == {target}
                                  for c in cmds)
        if not took:
            rec["flags"] = flags
            return "flags_not_applicable", rec, None
    rec["flags"] = flags
    snap = os.path.join(sdir, name)
    mq.fresh_dir(snap)
    os.mkdir(os.path.join(snap, "bin"))
    for n, data in exes:
        with open(os.path.join(snap, "bin", n), "xb") as f:
            f.write(data)
    try:
        bins = measure(rule, image, os.path.join(snap, "bin"), [n for n, _ in exes], name)
    except (RuntimeError, ValueError, subprocess.SubprocessError) as e:
        rec["why"] = str(e)[-500:]
        return "measure_failed", rec, None
    sites = sorted({s for b in bins for s in b.get("sites", [])})
    mq.write_json(os.path.join(snap, "build.json"), {"mode": mode, "target": target, "flags": flags,
                                                     "binaries": [{"file": n} for n, _ in exes], "success": True})
    mq.write_json(os.path.join(snap, "measure.json"), bins)
    rec["measure"] = [{k: b.get(k) for k in SUMMARY} for b in bins]
    rec["project_zig_functions"] = len(sites)
    if any(b.get("machine") != MACHINE[arch] for b in bins):
        return "flags_not_applicable", rec, None
    if rule["require_dwarf"] and any(not b.get("dwarf_cus") for b in bins):
        return "no_dwarf", rec, None
    if rule["require_rela_text"] and any(not b.get("rela_text") for b in bins):
        return "no_rela_text", rec, None
    if count and len(sites) < rule["min_project_functions"]:
        return "too_few_functions", rec, None
    return None, rec, snap


def image_zig_version(rule, image, release):
    p = subprocess.run(mq.docker_cmd(rule, image, [], [zig_in_image(release), "version"], f"m2z-{os.getpid()}-version"),
                       capture_output=True, text=True, timeout=300)
    return p.stdout.strip() if p.returncode == 0 else None


def modes_in_order(rule):
    """The counted mode first: the cheapest way to fail."""
    first = rule["function_count_mode"]
    return [first] + [m for m in rule["modes"] if m != first]


def build(rule, c, arch, out, work, tree, tree_sha):
    image = os.environ.get("FB_IMAGE", "")
    if not mq.DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest, not {image!r}")
    if arch not in rule["arches"]:
        raise SystemExit(f"{arch} is not an architecture of {rule['corpus']}")
    if not mq.outside(MEASURE, [out, work]):
        raise SystemExit(f"{MEASURE} is inside a directory a build container can write")
    v = {**mq.base_record(c), "arch": arch, "image": image, "builds": {}}
    src = os.path.join(work, "src")
    if not tree_sha or not mq.unpack_tree(tree, tree_sha, src):
        return {**v, "result": "tree_missing"}
    # the release the screen chose, chosen again from the same tree and snapshot row
    release, _ = release_for(rule, read_zon(src, newest(rule)), c["commit_date"])
    if release is None:
        raise SystemExit("a candidate no pinned Zig fits reached a build")
    got = image_zig_version(rule, image, release)
    if got != release["version"]:
        raise SystemExit(f"the image's {zig_in_image(release)} is {got!r}, the rule's {release['version']}")
    v["zig"] = got
    dirs = tuple(os.path.join(out, n) for n in ("builds", "snap", "logs"))
    os.makedirs(dirs[1], exist_ok=True)
    snaps = []
    for mode in modes_in_order(rule):
        why, rec, snap = one_build(rule, release, image, src, dirs, arch, mode, mode == rule["function_count_mode"])
        name = build_name(arch, mode)
        v["builds"][name] = rec
        if why:
            return {**v, "result": why, "failed_build": name}
        snaps.append((name, snap))
    for name, snap in snaps:
        infra, problems = mq.strip_and_verify(rule, image, snap, os.path.join(work, "strip"))
        if infra:
            return {**v, "result": infra, "failed_build": name}
        if problems:
            return {**v, "result": "strip_failed", "failed_build": name, "why": problems[:10]}
        v["builds"][name]["stripped"] = True
    return {**v, "result": "qualifies"}


def smoke(rule, project):
    """The image's Zigs are the rule's, and the project builds with each of them in every mode on every
    architecture with the qualification's own steps (the function minimum is not applied); a list of
    problems."""
    image = os.environ.get("FB_IMAGE", "")
    top = os.path.join(os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp", "zig-smoke")
    shutil.rmtree(top, ignore_errors=True)
    probs = []
    for release in rule["zig"]["releases"]:
        version = release["version"]
        got = image_zig_version(rule, image, release)
        if got != version:
            probs.append(f"the image's {zig_in_image(release)} is {got!r}, the rule's {version}")
            continue
        out = os.path.join(top, version)
        dirs = tuple(os.path.join(out, n) for n in ("builds", "snap", "logs"))
        os.makedirs(dirs[1])
        for arch in rule["arches"]:
            for mode in rule["modes"]:
                why, rec, snap = one_build(rule, release, image, os.path.abspath(project), dirs, arch, mode, False)
                if not why:
                    infra, p = mq.strip_and_verify(rule, image, snap, os.path.join(out, "strip"))
                    why = infra or ("; ".join(p) if p else None)
                if why:
                    probs.append(f"{version} {build_name(arch, mode)}: {why} {json.dumps(rec, sort_keys=True)[:600]}")
    return probs


# ---- decide -------------------------------------------------------------------------------------------

def decide_run(rule, cands, vdir, window_idx, prior, run_id):
    """m2_qualify's decide, then the Zig screen measurements of this run's screen records copied into
    each candidate's record (m2_qualify keeps only its own screen keys)."""
    allv, d = mq.decide_run(rule, cands, vdir, window_idx, prior, run_id)
    for i in sorted(window_idx):
        s = mq.job_record(vdir, f"screen-{i}/screen.json", cands, i, run_id)
        if s and s.get("result") != "infrastructure_error":
            for k in SCREEN_KEYS:
                if k in s:
                    allv[i][k] = s[k]
    return allv, d


# ---- commands -----------------------------------------------------------------------------------------

def main(argv):
    cmd = argv[0]
    work = os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp"
    if cmd == "plan":
        check_rule(load(argv[1]))
    if cmd in ("plan", "stale", "passed"):
        return mq.main(argv)
    if cmd == "toolchain":
        print(toolchain(mq.effective_rule(check_rule(load(argv[1]))), argv[2]))
    elif cmd == "screen":
        (rule, cands), i, out = rule_and_candidates(argv[1], argv[2]), int(argv[3]), argv[4]
        tree_dir = argv[5] if len(argv) > 5 else None
        lic_dir = argv[6] if len(argv) > 6 else os.path.join(out, "license")
        c = mq.candidate(cands, i)
        toolchains = os.environ.get("FB_ZIG_TOOLCHAINS")
        v = mq.guarded(f"screen-{i}", lambda: screen(rule, c, lic_dir, os.path.join(work, "screen"), tree_dir, toolchains))
        v = {**mq.base_record(c), **v}
        mq.write_json(os.path.join(out, "screen.json"), v)
        print(json.dumps({"index": i, "result": v["result"]}))
    elif cmd == "build":
        (rule, cands), i, arch, out = rule_and_candidates(argv[1], argv[2]), int(argv[3]), argv[4], argv[5]
        tree, screen_json = argv[6], argv[7]
        c = mq.candidate(cands, i)
        s = mq.read_record(screen_json, dict) or {}
        v = mq.guarded(f"build-{i}-{arch}", lambda: build(rule, c, arch, out, os.path.join(work, "build"),
                                                           tree, s.get("tree_sha256")))
        v = {**mq.base_record(c), "arch": arch, **v}
        mq.write_json(os.path.join(out, "verdict.json"), v)
        print(json.dumps({"index": i, "arch": arch, "result": v["result"]}))
    elif cmd == "decide":
        (rule, cands), vdir = rule_and_candidates(argv[1], argv[2]), argv[3]
        opts = mq.opts_of(argv[4:])
        win = {w["index"] if isinstance(w, dict) else w for w in load(opts["--window"])}
        prior = mq.prior_verdicts(opts.get("--prior"), cands)
        run_id = opts.get("--run") or os.environ.get("GITHUB_RUN_ID", "local")
        allv, d = decide_run(rule, cands, vdir, win, prior, run_id)
        out = opts["--out"]
        os.makedirs(out, exist_ok=True)
        with open(os.path.join(out, "qualification.jsonl"), "w") as f:
            for i in sorted(allv):
                f.write(json.dumps(allv[i], sort_keys=True) + "\n")
        mq.write_json(os.path.join(out, "decision.json"), d)
        print(json.dumps({k: d[k] for k in d if k != "qualifiers"}))
    elif cmd == "smoke":
        probs = smoke(mq.effective_rule(check_rule(load(argv[1]))), argv[2])
        for p in probs:
            print(p)
        if probs:
            raise SystemExit(1)
        print("smoke: every release built every mode on every architecture")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
