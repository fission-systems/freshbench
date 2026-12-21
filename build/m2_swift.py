#!/usr/bin/env python3
"""Qualification of the candidates of the proposed Swift corpus `m2-swift` (docs/rfc-m2-swift.md,
sections 4 and 5). The C++ qualification (build/m2_qualify.py) with Swift's screen and build; the
window, the attempts, the retry of infrastructure failures and the decision are its own, reused.

The rule is `selection/m2-swift/rule.json`; the ordered, pinned candidates are
`selection/m2-swift/candidates.json` (selection/enumerate_created.py). Steps, each one job of
`.github/workflows/qualify-m2-swift.yml`:

  plan | stale | passed     as build/m2_qualify.py (delegated to it unchanged).
  screen <rule> <candidates> <index> <out> <tree-dir> [<licence-dir>]
         no image, no candidate code run: the root-commit check, a clone at the pin with
         submodules, the manifest (`Package.swift`, or the version-specific manifest SwiftPM
         would pick) and its swift-tools-version, Package.resolved and a fetch of every pinned
         dependency at its pinned revision, the licence gate (build/m2_license.py) on the package
         and on every dependency. Measures the sources and their imports of Apple-only modules.
         Writes <out>/screen.json and, when the candidate passes, the tree (package and
         dependencies) to <tree-dir>/src.tar.gz.
  build  <rule> <candidates> <index> <arch> <out> <tree.tar.gz> <screen.json>
         on a runner of that architecture (native builds only, no emulation), in the image of
         that architecture pinned by digest, offline and confined: the manifest
         (`swift package dump-package`) and its executables, then one build per configuration
         with the rule's flags (`swift build`, SwiftPM's own), `.rela.text` in every binary, the
         DWARF, relocation and linkage measurements (swift_analyze), the -Onone minimum, then the
         strip and its verification (fb_postbuild). Writes <out>/verdict.json.
  decide <rule> <candidates> <verdict-dir> --out <dir> --window <window.json> [--prior q.jsonl]
         as build/m2_qualify.py, keeping Swift's measurements in every attempt.
  smoke  <rule> <package-dir> <arch>
         the image check of image-swift.yml: the package through every configuration on <arch>
         with the qualification's own docker invocation, snapshot, analysis and strip.

Verdicts. The candidate's own: every gate of build/m2_qualify.py that applies (`no_head`,
`created_before_cutoff`, `root_commit_before_cutoff`, `license_scan_failed`, `no_license_text`,
`build_failed`, `build_timeout`, `no_binaries`, `no_rela_text`, `bad_binary_record`,
`output_too_large`, `too_few_functions`, `strip_failed`) and Swift's (`SWIFT_VERDICTS`). An
infrastructure failure is one of build/m2_qualify.py's INFRASTRUCTURE results: a dependency that
cannot be fetched is `clone_failed`, a failed analysis is `count_failed`.

Execution. On the runner nothing the candidate wrote is executed. Inside the build container
(`--network none`, no capabilities, a non-root user, memory and process limits) SwiftPM runs the
manifest (a Swift program) and the package's build-tool plugins. Environment as build/m2_qualify.py:
FB_GIT_BASE, FB_GIT_PROTOCOL (also the only scheme a dependency location may have), FB_IMAGE,
FB_DOCKER, FB_RETRY_SLEEP.
"""
import json, os, platform, re, shutil, subprocess, sys, urllib.parse

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import m2_license  # noqa: E402
import m2_qualify as mq  # noqa: E402

# the candidate's own results that only Swift has (every result outside mq.INFRASTRUCTURE and
# mq.PASS is the candidate's: mq.kind)
SWIFT_VERDICTS = (
    "no_package_swift",                 # no Package.swift at the repository root
    "swift_tools_version_unsupported",  # outside [rule min_tools_version, the pinned toolchain]
    "bad_package_resolved",             # Package.resolved is not a pin list SwiftPM writes
    "too_many_dependencies",            # more pins than rule max_dependencies
    "unsupported_dependency_kind",      # a registry pin: no offline mirror exists for it
    "unsupported_dependency_url",       # a pin whose location is not fetchable over FB_GIT_PROTOCOL
    "unsupported_dependency_submodules",  # a pinned dependency has submodules: no offline mirror for them
    "manifest_failed",                  # SwiftPM could not evaluate the manifest in the image
    "no_executable_product",            # the root package declares no executable
    "no_package_resolved",              # remote dependencies but no Package.resolved
    "package_resolved_out_of_date",     # on Linux the package graph needs a pin Package.resolved
                                        # lacks (typically an `#if os(Linux)` dependency)
    "binary_target",                    # the package graph has a binary target: a prebuilt artifact,
                                        # downloaded at build time, never built from source
    "apple_only_framework",             # the build failed on an Apple-only module (rule list)
    "no_dwarf",                         # a built binary has no .debug_info
    "analysis_failed",                  # swift_analyze could not read a built binary
)
PKG_ROOT = "/work/pkg"  # where swift_build puts the package inside the container
NAME = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9_.+-]{0,127}$")
REV = re.compile(r"^[0-9a-f]{40}$")
IDENTITY = re.compile(r"^[a-z0-9_][a-z0-9_.-]{0,99}$")
MIRROR_NAME = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}$")
TOOLS_LINE = re.compile(r"^//\s*swift-tools-version\s*:\s*(\d+)(?:\.(\d+))?(?:\.(\d+))?", re.I)
VERSIONED = re.compile(r"^Package@swift-(\d+)(?:\.(\d+))?(?:\.(\d+))?\.swift$")
IMPORT = re.compile(r"^\s*(?:@[A-Za-z_]+(?:\([^)]*\))?\s+)*import\s+"
                    r"(?:(?:struct|class|enum|protocol|typealias|func|let|var)\s+)?([A-Za-z_][A-Za-z0-9_]*)", re.M)
GUARD = re.compile(r"#if\s[^\n]*\b(?:canImport|os)\s*\(")
NO_MODULE = re.compile(r"error: no such module '([^'\n]{1,128})'")
NO_HEADER = re.compile(r"fatal error: '([^'\n]{1,128})' file not found")
OUT_OF_DATE = re.compile(r"error: an out-of-date resolved file was detected")
BINARY_TARGET = re.compile(r"required by binary target '([^'\n]{1,128})'")
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")  # SwiftPM colours its diagnostics even into a file
SKIP_DIRS = {".git", ".build", ".swiftpm"}
SOURCE_KINDS = {".swift": "swift", ".c": "c", ".h": "c_header", ".cc": "cpp", ".cpp": "cpp", ".cxx": "cpp",
                ".m": "objc", ".mm": "objc", ".s": "asm", ".S": "asm"}


def version(parts):
    """(major, minor, patch) from regex groups; missing components are 0."""
    return tuple(int(p) if p else 0 for p in parts)


def vstr(v):
    return ".".join(map(str, v))


def host_arch():
    m = platform.machine().lower()
    return {"amd64": "x86_64", "arm64": "aarch64"}.get(m, m)


# ---- screen: the manifest, without running it ----------------------------------------------------

def manifest_file(src, toolchain):
    """The manifest SwiftPM would read: the version-specific `Package@swift-X[.Y[.Z]].swift` with
    the highest version not above the toolchain's, else `Package.swift`; None when there is no
    `Package.swift` (SwiftPM needs it even beside version-specific ones)."""
    if not mq.regular(os.path.join(src, "Package.swift")):
        return None
    top = version(toolchain.split("."))
    best = None
    for f in sorted(os.listdir(src)):
        m = VERSIONED.match(f)
        if m and mq.regular(os.path.join(src, f)):
            v = version(m.groups())
            if v <= top and (best is None or v > best[0]):
                best = (v, f)
    return best[1] if best else "Package.swift"


def tools_version(path):
    """The swift-tools-version of a manifest's first non-empty line, or None."""
    try:
        with open(path, errors="replace") as f:
            for line in f.read(1 << 16).lstrip("\ufeff").splitlines():
                if line.strip():
                    m = TOOLS_LINE.match(line.strip())
                    return version(m.groups()) if m else None
    except OSError:
        return None
    return None


def walk_files(src):
    """Regular files of the tree (relative paths, sorted), never a symlink, never .git/.build."""
    out = []
    for r, ds, fs in os.walk(src, followlinks=False):
        ds[:] = sorted(d for d in ds if d not in SKIP_DIRS and not os.path.islink(os.path.join(r, d)))
        for f in sorted(fs):
            p = os.path.join(r, f)
            if mq.regular(p):
                out.append(os.path.relpath(p, src))
    return out


def measure_sources(src, apple):
    """The tree's source files by kind and, per Apple-only module, the Swift files importing it
    and how many of those carry an `#if canImport(...)`/`#if os(...)` (a measurement, not a gate:
    the build decides)."""
    kinds, imports, guarded = {}, {}, {}
    for rel in walk_files(src):
        ext = os.path.splitext(rel)[1]
        k = SOURCE_KINDS.get(ext) or SOURCE_KINDS.get(ext.lower())
        if not k:
            continue
        kinds[k] = kinds.get(k, 0) + 1
        if k != "swift":
            continue
        try:
            with open(os.path.join(src, rel), errors="replace") as f:
                text = f.read(1 << 20)
        except OSError:
            continue
        mods = {m for m in IMPORT.findall(text) if m in apple}
        for m in mods:
            imports[m] = imports.get(m, 0) + 1
            if GUARD.search(text):
                guarded[m] = guarded.get(m, 0) + 1
    return dict(sorted(kinds.items())), {m: {"files": imports[m], "guarded_files": guarded.get(m, 0)}
                                         for m in sorted(imports)}


def resolved_pins(src):
    """(pins, None) from Package.resolved (format 1, 2 or 3), (None, None) without one, or
    (None, why) when it is not a pin list. Each pin: identity, kind, location, revision, version."""
    path = os.path.join(src, "Package.resolved")
    if not os.path.lexists(path):
        return None, None
    if not mq.regular(path):
        return None, "not a regular file"
    try:
        with open(path) as f:
            doc = json.load(f)
    except (OSError, ValueError) as e:
        return None, f"unreadable: {str(e)[:200]}"
    if not isinstance(doc, dict) or doc.get("version") not in (1, 2, 3):
        return None, f"unknown format {doc.get('version') if isinstance(doc, dict) else type(doc).__name__}"
    raw = (doc.get("object") or {}).get("pins") if doc["version"] == 1 else doc.get("pins")
    if not isinstance(raw, list):
        return None, "no pin list"
    pins = []
    for p in raw:
        if not isinstance(p, dict) or not isinstance(p.get("state"), dict):
            return None, "malformed pin"
        if doc["version"] == 1:  # no identity field: SwiftPM's, the URL's last component
            loc, kind = p.get("repositoryURL"), "remoteSourceControl"
            ident = url_identity(loc) if isinstance(loc, str) else None
        else:
            loc, kind, ident = p.get("location"), p.get("kind"), p.get("identity")
        rev = p["state"].get("revision")
        if not isinstance(loc, str) or not isinstance(kind, str) or not isinstance(ident, str):
            return None, "malformed pin"
        pins.append({"identity": ident[:200], "kind": kind[:64], "location": loc[:500],
                     "revision": rev if isinstance(rev, str) else None,
                     "version": p["state"].get("version") if isinstance(p["state"].get("version"), str) else None})
    return pins, None


def url_name(url):
    """The last path component of a source-control URL, without a `.git` suffix, as written."""
    last = url.rstrip("/").rsplit("/", 1)[-1].rsplit(":", 1)[-1]
    return last[:-4] if last.lower().endswith(".git") else last


def url_identity(url):
    """SwiftPM's identity of a source-control URL: url_name, lowercased."""
    return url_name(url).lower()


def mirror_name(pin):
    """The directory name of a pin's checkout. SwiftPM takes a mirrored package's identity from
    the mirror's last path component, and resolves a by-name target dependency (`"Yams"`) against
    that component as written, so the directory is the URL's own last component when it spells
    the pin's identity (measured with 6.4.4: a checkout named `yams` for `.../Yams` fails with
    "requires explicit declaration"), and the identity otherwise."""
    name = url_name(pin["location"])
    return name if name.lower() == pin["identity"] and MIRROR_NAME.match(name) else pin["identity"]


def fetch_dependency(url, rev, dest, deadline):
    """A checkout of `url` at `rev` (depth 1, git confined as build/m2_qualify.py), the mirror
    SwiftPM clones from inside the container. Raises RuntimeError."""
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    r = mq.git("init", "-q", cwd=dest)
    if r.returncode:
        raise RuntimeError(r.stderr[-500:])
    mq.git_retry(["fetch", "-q", "--depth", "1", url, rev], dest, deadline)
    r = mq.git("checkout", "-q", "FETCH_HEAD", cwd=dest, timeout=deadline.left(600))
    if r.returncode:
        raise RuntimeError(f"git checkout: {r.stderr[-500:]}")
    head = mq.git("rev-parse", "HEAD", cwd=dest).stdout.strip()
    if head != rev:
        raise RuntimeError(f"HEAD {head} is not the pinned revision")


def copy_licences(root, texts, dest):
    for rel in texts:
        dst = os.path.join(dest, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(os.path.join(root, rel), dst, follow_symlinks=False)


def screen(rule, c, lic_dir, work, tree_dir=None):
    """The first failure is the verdict (docs/rfc-m2-swift.md, 4.1 and 4.5)."""
    v = mq.base_record(c)
    cut = rule["candidates"]["created_on_or_after"]
    if c["license"] not in rule["candidates"]["licenses"].values():
        return {**v, "result": "license_not_permissive"}
    if not c["commit"]:
        return {**v, "result": "no_head"}
    if mq.utc(c["created_at"]) < mq.utc(cut):
        return {**v, "result": "created_before_cutoff"}
    deadline = mq.Deadline(rule["budget_s"]["screen"])
    try:
        flt, roots = mq.fetch_roots(c["full_name"], c["commit"], work, deadline)
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        return {**v, "result": "root_fetch_failed", "why": str(e)[-500:]}
    ok, first = mq.root_verdict(roots, rule["root_commit_on_or_after"])
    v.update(root_commits=[r for r, _ in roots], root_commit_dates=[d for _, d in roots],
             root_commit_at=first, root_fetch_filter=flt)
    if not ok:
        return {**v, "result": "root_commit_before_cutoff"}
    tree = os.path.join(work, "tree")
    shutil.rmtree(tree, ignore_errors=True)
    src = os.path.join(tree, "src")
    ok, subs, why = mq.clone(c["full_name"], c["commit"], src, deadline)
    if not ok:
        return {**v, "result": "clone_failed", "why": why}
    v["submodules"] = subs
    man = manifest_file(src, rule["toolchain"]["swift"])
    if man is None:
        return {**v, "result": "no_package_swift"}
    v["manifest_file"] = man
    tv = tools_version(os.path.join(src, man))
    v["tools_version"] = vstr(tv) if tv else None
    lo = version(rule["min_tools_version"].split("."))
    hi = version(rule["toolchain"]["swift"].split("."))
    v["sources"], v["apple_imports"] = measure_sources(src, set(rule["apple_only_modules"]))
    if tv is None or not lo <= tv <= hi:
        return {**v, "result": "swift_tools_version_unsupported"}
    pins, why = resolved_pins(src)
    v["package_resolved"] = pins is not None
    if why:
        return {**v, "result": "bad_package_resolved", "why": why}
    pins = pins or []
    v["dependencies"] = pins
    if len(pins) > rule["max_dependencies"]:
        return {**v, "result": "too_many_dependencies"}
    proto = os.environ.get("FB_GIT_PROTOCOL", "https")
    for p in pins:
        if p["kind"] == "registry":
            return {**v, "result": "unsupported_dependency_kind", "why": p["identity"]}
        if p["kind"] in ("localSourceControl", "fileSystem"):
            continue  # a path in the tree; nothing to fetch (a path outside it fails the build)
        if p["kind"] != "remoteSourceControl":
            return {**v, "result": "unsupported_dependency_kind", "why": p["identity"]}
        if urllib.parse.urlsplit(p["location"]).scheme != proto:
            return {**v, "result": "unsupported_dependency_url", "why": p["identity"]}
        if not p["revision"] or not REV.match(p["revision"]):
            return {**v, "result": "bad_package_resolved", "why": f"{p['identity']}: no revision"}
    deps = []
    for n, p in enumerate(q for q in pins if q["kind"] == "remoteSourceControl"):
        # SwiftPM names a mirrored package by its mirror's last path component, so the checkout's
        # directory must spell the pin's identity, or the resolved file no longer matches (mirror_name)
        if not IDENTITY.match(p["identity"]):
            return {**v, "result": "bad_package_resolved", "why": f"identity {p['identity'][:100]!r}"}
        d = f"{n:03d}/{mirror_name(p)}"
        try:
            fetch_dependency(p["location"], p["revision"], os.path.join(tree, "deps", d), deadline)
        except (RuntimeError, subprocess.TimeoutExpired) as e:
            return {**v, "result": "clone_failed", "why": f"dependency {p['identity']}: {str(e)[-400:]}"}
        # SwiftPM updates a dependency's submodules from their own URLs, which the offline build
        # cannot reach (measured with 6.4.4: "Couldn't update repository submodules")
        if os.path.lexists(os.path.join(tree, "deps", d, ".gitmodules")):
            return {**v, "result": "unsupported_dependency_submodules", "why": f"dependency {p['identity']}"}
        deps.append({"identity": p["identity"], "location": p["location"], "dir": d})
    texts = mq.license_texts(src)
    v["license_files"] = texts
    copy_licences(src, texts, os.path.join(lic_dir, "package"))
    allowed = set(rule["candidates"]["licenses"].values())
    bad = m2_license.scan(src, texts, allowed)
    dep_files = {}
    for d in deps:
        root = os.path.join(tree, "deps", d["dir"])
        dt = mq.license_texts(root)
        dep_files[d["identity"]] = dt
        copy_licences(root, dt, os.path.join(lic_dir, "dependencies", d["dir"]))
        bad += [f"dependencies/{d['identity']}/{b}" for b in m2_license.scan(root, dt, allowed)]
        if not [t for t in dt if m2_license.counts_as_license(root, t)]:
            bad.append(f"dependencies/{d['identity']}:no_license_text")
    v["dependency_license_files"] = dep_files
    if bad:
        return {**v, "result": "license_scan_failed", "why": bad[:20]}
    if not [t for t in texts if m2_license.counts_as_license(src, t)]:
        return {**v, "result": "no_license_text"}
    mq.write_json(os.path.join(tree, "deps.json"), deps)
    if tree_dir:
        v["tree_sha256"] = mq.pack_tree(tree, os.path.join(tree_dir, "src.tar.gz"))
    return {**v, "result": "screened"}


# ---- build ----------------------------------------------------------------------------------------

def run_container(rule, image, mounts, args, budget, name, log_path):
    """One confined `docker run` (mq.docker_cmd) with its output in `log_path`, a new file outside
    every mount. Returns `ok`, `failed`, `timeout` or `docker_error`."""
    cname = f"m2s-{os.getpid()}-{name}"
    os.makedirs(os.path.dirname(log_path), exist_ok=True)
    fd = os.open(log_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644)
    with os.fdopen(fd, "w") as log:
        try:
            p = subprocess.run(mq.docker_cmd(rule, image, mounts, ["timeout", str(budget), *args], cname),
                               stdout=log, stderr=subprocess.STDOUT, timeout=budget + 120)
        except subprocess.TimeoutExpired:
            mq.docker_kill(cname)
            return "timeout"
    if p.returncode == 124:
        return "timeout"
    if p.returncode in (125, 126, 127):
        return "docker_error"
    return "ok" if p.returncode == 0 else "failed"


def executables(pkg):
    """(names, refused): the root package's executable products and executable targets."""
    names, refused = set(), []
    for p in pkg.get("products") or []:
        if isinstance(p, dict) and isinstance(p.get("type"), dict) and "executable" in p["type"]:
            names.add(p.get("name"))
    for t in pkg.get("targets") or []:
        if isinstance(t, dict) and t.get("type") == "executable":
            names.add(t.get("name"))
    ok = sorted(n for n in names if isinstance(n, str) and NAME.match(n))
    refused = sorted(str(n)[:130] for n in names if not (isinstance(n, str) and NAME.match(n)))
    return ok, refused


def remote_dependencies(pkg):
    """How many of the manifest's dependencies need a fetch (source control by URL, registry)."""
    n = 0
    for d in pkg.get("dependencies") or []:
        if not isinstance(d, dict):
            continue
        if "registry" in d:
            n += 1
        for sc in d.get("sourceControl") or []:
            if isinstance(sc, dict) and "remote" in (sc.get("location") or {}):
                n += 1
    return n


def read_log(path, limit=8 << 20):
    """The tail of a runner-written log (the container's output), as text."""
    try:
        with open(path, "rb") as f:
            f.seek(max(0, os.fstat(f.fileno()).st_size - limit))
            return f.read().decode(errors="replace")
    except OSError:
        return ""


def missing_modules(log):
    """The modules the compiler could not find, by name (only names: the log is the candidate's)."""
    return sorted({m for m in NO_MODULE.findall(ANSI.sub("", log)) if NAME.match(m)})


def binary_targets(log):
    """The binary targets SwiftPM tried to download (offline, so it failed), by name."""
    return sorted({t for t in BINARY_TARGET.findall(ANSI.sub("", log)) if NAME.match(t)})


def missing_headers(log):
    """The C headers clang could not find (for example Darwin's xlocale.h), by path."""
    return sorted({h for h in NO_HEADER.findall(ANSI.sub("", log)) if re.fullmatch(r"[A-Za-z0-9_./+-]{1,128}", h)})


def build_args(rule, cfg):
    s = rule["swiftpm"]
    return ["-c", s["configuration"], *s["resolution"], *s["common"], *s["per_config"][cfg]]


def analyze(rule, image, snap, work):
    """swift_analyze on a copy of the snapshot's binaries (it reads hostile ELFs, so like the strip
    it gets a fresh copy as its only writable mount). Returns (infrastructure failure or None,
    the analysis), and keeps it as <snap>/analysis.json."""
    name = os.path.basename(snap)
    tmp = os.path.join(work, f"analyze-{name}")
    os.makedirs(work, exist_ok=True)
    mq.fresh_dir(tmp)
    os.mkdir(os.path.join(tmp, "bin"))
    for f in sorted(os.listdir(os.path.join(snap, "bin"))):
        shutil.copyfile(os.path.join(snap, "bin", f), os.path.join(tmp, "bin", f), follow_symlinks=False)
    st = run_container(rule, image, [f"{tmp}:/out"], ["swift_analyze", "/out", PKG_ROOT],
                       rule["budget_s"]["count"], f"analyze-{name}", os.path.join(work, "logs", f"analyze-{name}.log"))
    if st != "ok":
        return "count_failed", None
    rep = mq.read_record(os.path.join(tmp, "analysis.json"), list)
    if rep is None or not all(isinstance(e, dict) for e in rep):
        return "count_failed", None
    mq.write_json(os.path.join(snap, "analysis.json"), rep)
    return None, rep


def summary(rep):
    """What a verdict keeps of one build's analysis."""
    out = {"binaries": len(rep), "errors": sum(1 for e in rep if "error" in e)}
    dw = [e.get("dwarf") for e in rep if "error" not in e]
    out["without_dwarf"] = sum(1 for d in dw if not d)
    out["project_functions"] = sum((d or {}).get("project_functions", 0) for d in dw)
    kinds = {}
    for d in dw:
        for k, n in ((d or {}).get("project_kinds") or {}).items():
            kinds[k] = kinds.get(k, 0) + n
    out["project_kinds"] = dict(sorted(kinds.items()))
    out["dwarf_versions"] = sorted({k for d in dw for k in ((d or {}).get("versions") or {})})
    out["rela_text"] = sum((e.get("relocations") or {}).get("rela_text", 0) for e in rep)
    out["swift_runtime"] = sorted({(e.get("linkage") or {}).get("swift_runtime") for e in rep if "error" not in e} - {None})
    return out


def build(rule, c, arch, out, work, tree, tree_sha, pinned=True):
    """The build gates (docs/rfc-m2-swift.md, 4.3 to 5) for one architecture, on the screened tree,
    natively. `pinned=False` only for smoke, which checks a freshly built image under its local tag
    before it is pushed."""
    image = os.environ.get("FB_IMAGE", "")
    if pinned and not mq.DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest, not {image!r}")
    if arch not in rule["arches"]:
        raise SystemExit(f"{arch} is not an architecture of {rule['corpus']}")
    if host_arch() != arch:
        raise SystemExit(f"{arch} is built natively only; this host is {host_arch()}")
    v = {**mq.base_record(c), "arch": arch, "image": image, "builds": {}}
    tdir = os.path.join(work, "tree")
    if not tree_sha or not mq.unpack_tree(tree, tree_sha, tdir):
        return {**v, "result": "tree_missing"}
    bdir, sdir, ldir = (os.path.join(out, n) for n in ("builds", "snap", "logs"))
    os.makedirs(sdir, exist_ok=True)
    os.makedirs(bdir, exist_ok=True)
    # the manifest, evaluated by SwiftPM in the image
    mdir = mq.fresh_dir(os.path.join(bdir, "manifest"))
    st = run_container(rule, image, [f"{tdir}:/src:ro", f"{mdir}:/out"], ["swift_build", "manifest", "/src", "/out"],
                       rule["budget_s"]["manifest"], "manifest", os.path.join(ldir, "manifest.log"))
    if st == "docker_error":
        return {**v, "result": "docker_error", "failed_build": "manifest"}
    rec = mq.read_record(os.path.join(mdir, "manifest.json"), dict) or {}
    pkg = mq.read_record(os.path.join(mdir, "package.json"), dict)
    v["manifest"] = {"status": st, "tools_version": rec.get("tools_version") if isinstance(rec.get("tools_version"), str) else None}
    if st != "ok" or pkg is None:
        return {**v, "result": "manifest_failed"}
    exes, refused = executables(pkg)
    remote = remote_dependencies(pkg)
    v["manifest"].update(executables=exes, refused_names=refused, remote_dependencies=remote)
    if remote and not mq.regular(os.path.join(tdir, "src", "Package.resolved")):
        return {**v, "result": "no_package_resolved"}
    if not exes:
        return {**v, "result": "no_executable_product"}
    limit = rule["max_build_output_bytes"]
    names = mq.build_names(rule, arch)
    for name, _comp, cfg in names:  # the rule's order: -Onone, the cheapest way to fail, first
        deadline = mq.Deadline(rule["budget_s"]["build"] + 120)
        d = mq.fresh_dir(os.path.join(bdir, name))
        log = os.path.join(ldir, f"{name}.log")
        st = run_container(rule, image, [f"{tdir}:/src:ro", f"{d}:/out"],
                           ["swift_build", "build", "/src", "/out", ",".join(exes), "--", *build_args(rule, cfg)],
                           rule["budget_s"]["build"], name, log)
        bj = mq.read_record(os.path.join(d, "build.json"), dict)
        brec = {"status": st, "success": bool(bj and bj.get("success") is True)}
        v["builds"][name] = brec
        if st == "docker_error":
            return {**v, "result": "docker_error", "failed_build": name}
        if st == "timeout":
            return {**v, "result": "build_timeout", "failed_build": name}
        if bj is None or bj.get("success") is not True:
            text = read_log(log)
            mods = missing_modules(text)
            v["missing_modules"] = mods
            v["missing_headers"] = missing_headers(text)
            v["binary_targets"] = binary_targets(text)
            apple = [m for m in mods if m in rule["apple_only_modules"]]
            if OUT_OF_DATE.search(ANSI.sub("", text)):
                result = "package_resolved_out_of_date"
            elif v["binary_targets"]:
                result = "binary_target"
            else:
                result = "apple_only_framework" if apple else "build_failed"
            return {**v, "result": result, "failed_build": name}
        brec["not_built"] = [n for n in (bj.get("not_built") or []) if isinstance(n, str) and NAME.match(n)]
        snap = os.path.join(sdir, name)
        why = mq.snapshot(d, snap, bj, limit, rule["max_build_output_files"], deadline) \
            or mq.check_build(bj, snap, rule["require_rela_text"])
        if why:
            return {**v, "result": why, "failed_build": name}
        brec["binaries"] = len(bj["binaries"])
        infra, rep = analyze(rule, image, snap, os.path.join(work, "analyze"))
        if infra:
            return {**v, "result": infra, "failed_build": name}
        brec["analysis"] = summary(rep)
        if brec["analysis"]["errors"]:
            return {**v, "result": "analysis_failed", "failed_build": name,
                    "why": [str(e.get("error"))[:300] for e in rep if "error" in e][:5]}
        if brec["analysis"]["without_dwarf"]:
            return {**v, "result": "no_dwarf", "failed_build": name}
        if cfg == "Onone" and brec["analysis"]["project_functions"] < rule["onone_min_project_functions"]:
            return {**v, "result": "too_few_functions", "failed_build": name}
    for name, _, _ in names:
        infra, problems = mq.strip_and_verify(rule, image, os.path.join(sdir, name), os.path.join(work, "strip"))
        if infra:
            return {**v, "result": infra, "failed_build": name}
        if problems:
            return {**v, "result": "strip_failed", "failed_build": name, "why": problems[:10]}
        v["builds"][name]["stripped"] = True
    return {**v, "result": "qualifies"}


def smoke(rule, project, arch):
    """Every configuration of a tiny package on `arch`, through the qualification's own build();
    a list of problems ([] passes)."""
    base = os.path.join(os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp", "smoke-swift")
    shutil.rmtree(base, ignore_errors=True)
    tree = os.path.join(base, "tree-src")
    shutil.copytree(project, os.path.join(tree, "src"), symlinks=True)
    mq.write_json(os.path.join(tree, "deps.json"), [])
    sha = mq.pack_tree(tree, os.path.join(base, "tree", "src.tar.gz"))
    c = {"index": 0, "full_name": "smoke/m2_smoke_swift", "hash": "0" * 64, "license": None, "stars": 0,
         "created_at": None, "commit": None}
    smoke_rule = {**rule, "onone_min_project_functions": 1}
    v = build(smoke_rule, c, arch, os.path.join(base, "out"), os.path.join(base, "work"),
              os.path.join(base, "tree", "src.tar.gz"), sha, pinned=False)
    print(json.dumps(v, indent=1, sort_keys=True))
    return [] if v["result"] == "qualifies" else [f"{v.get('failed_build', '-')}: {v['result']}"]


# ---- decide -----------------------------------------------------------------------------------

ARCH_KEYS = ("manifest", "missing_modules", "missing_headers", "binary_targets")
SCREEN_KEYS = ("manifest_file", "tools_version", "sources", "apple_imports", "package_resolved",
               "dependencies", "dependency_license_files")


def attempt_of(rule, cands, index, screen_rec, arch_recs, run):
    a, s = mq.attempt_of(rule, cands, index, screen_rec, arch_recs, run)
    for arch, b in (arch_recs or {}).items():
        if arch in a.get("arches", {}):
            a["arches"][arch].update({k: b[k] for k in ARCH_KEYS if k in b})
    return a, s


def fold(rule, prior, index, attempt, screen_rec, cands):
    rec = mq.fold(rule, prior, index, attempt, screen_rec, cands)
    for k in SCREEN_KEYS:
        if screen_rec and k in screen_rec:
            rec[k] = screen_rec[k]
    return rec


def decide_run(rule, cands, vdir, window_idx, prior, run_id):
    """build/m2_qualify.py's decide_run with Swift's measurements kept."""
    screens, builds = {}, {}
    for i in sorted(window_idx):
        s = mq.job_record(vdir, f"screen-{i}/screen.json", cands, i, run_id)
        if s is not None:
            screens[i] = s
        for arch in rule["arches"]:
            b = mq.job_record(vdir, f"build-{i}-{arch}/verdict.json", cands, i, run_id, arch)
            if b is not None:
                builds.setdefault(i, {})[arch] = b
    allv = dict(prior)
    unfinished = []
    run = {"run_id": str(run_id), "run_attempt": os.environ.get("GITHUB_RUN_ATTEMPT", "1")}
    for i in sorted(window_idx):
        a, s = attempt_of(rule, cands, i, screens.get(i), builds.get(i, {}), run)
        if a["kind"] == "infrastructure":
            unfinished.append(i)
        allv[i] = fold(rule, prior.get(i), i, a, s, cands)
    d = mq.decide(rule, cands, allv)
    d["results"] = {}
    for v in allv.values():
        key = v["result"] if v.get("final") else "pending_retry"
        d["results"][key] = d["results"].get(key, 0) + 1
    d["verdicts"] = sum(1 for v in allv.values() if v.get("final"))
    d["unfinished"] = unfinished
    d["run_id"] = str(run_id)
    return allv, d


# ---- commands ---------------------------------------------------------------------------------

def main(argv):
    cmd = argv[0] if argv else ""
    work = os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp"
    if cmd in ("plan", "stale", "passed"):
        return mq.main(argv)
    if cmd == "screen":
        rule, cands, i, out = mq.load(argv[1]), mq.load(argv[2]), int(argv[3]), argv[4]
        tree_dir = argv[5] if len(argv) > 5 else None
        lic_dir = argv[6] if len(argv) > 6 else os.path.join(out, "license")
        c = mq.candidate(cands, i)
        v = mq.guarded(f"screen-{i}", lambda: screen(rule, c, lic_dir, os.path.join(work, "screen"), tree_dir))
        v = {**mq.base_record(c), **v}
        mq.write_json(os.path.join(out, "screen.json"), v)
        print(json.dumps({"index": i, "result": v["result"]}))
    elif cmd == "build":
        rule, cands, i, arch, out = mq.load(argv[1]), mq.load(argv[2]), int(argv[3]), argv[4], argv[5]
        tree, screen_json = argv[6], argv[7]
        c = mq.candidate(cands, i)
        s = mq.read_record(screen_json, dict) or {}
        v = mq.guarded(f"build-{i}-{arch}", lambda: build(rule, c, arch, out, os.path.join(work, "build"),
                                                           tree, s.get("tree_sha256")))
        v = {**mq.base_record(c), "arch": arch, **v}
        mq.write_json(os.path.join(out, "verdict.json"), v)
        print(json.dumps({"index": i, "arch": arch, "result": v["result"]}))
    elif cmd == "decide":
        rule, cands, vdir = mq.load(argv[1]), mq.load(argv[2]), argv[3]
        opts = mq.opts_of(argv[4:])
        win = {w["index"] if isinstance(w, dict) else w for w in mq.load(opts["--window"])}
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
        probs = smoke(mq.load(argv[1]), argv[2], argv[3])
        for p in probs:
            print(p)
        if probs:
            raise SystemExit(1)
        print("smoke: every configuration passed")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
