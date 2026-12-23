#!/usr/bin/env python3
"""Qualification of the candidates of the M2 Go corpus `m2-go` (docs/rfc-m2-corpus.md 6.2, 12).

The rule is `selection/m2-go/rule.json`, an open rule (the candidate scope of 2026-12-21: popularity
strata, no cutoff, `license_gate` github-osi); <candidates> is the snapshot directory `selection/m2-go`
(or its header `candidates.json`), read with build/m2_qualify.py's `load_candidates`, which refuses it
unless `audit_open` finds it to be the rule's. Every step that reads the rule takes it through
`rule_and_candidates` (`check_rule`, then `effective_rule`: M2-D23's large-repository budgets in
place of `budget_s`). The steps and their arguments are `build/m2_qualify.py`'s, each one job of
`.github/workflows/qualify-m2-go.yml`:

  plan   <rule> <candidates> <count> [--prior q.jsonl]
         as m2_qualify (per popularity band, inside each band's pinned prefix), and refused while the
         rule's `status` is not "decided" (a verdict fixes the rule) or while FB_IMAGE is an image
         whose `build_go` cannot target arm64.
  stale  <q.jsonl or -> <runs.json>           as m2_qualify
  screen <rule> <candidates> <index> <out> <tree-dir> [<licence-dir>]
         no build: the rule re-checks (the licence GitHub detected, m2_qualify `license_refused`; a
         cutoff only when the rule names one), the root commits (CPP-2's fetch; their dates recorded),
         the clone at the pin with submodules, the module gates (a root `go.mod` whose `go` line the
         pinned Go can build, a `package main`), the licence files of the project's own tree
         (m2_qualify `project_licences`: at least one, none read), then the only step with a network:
         `go mod vendor` and `go mod verify` in the pinned image, and the dependency gates on what was
         vendored (M2-D30: a module may be replaced only by a module at a version or by a directory of
         the repository; then m2_qualify `dependency_licenses` with `within="vendor"`: a licence file
         for every vendored module a package of the build comes from, none read). A fetch, clone or
         vendoring that uses up the screen budget of an open rule is the candidate's `budget_exceeded`
         (M2-D23). Writes <out>/screen.json; every licence file, the vendored modules' too, goes to
         <licence-dir>; a candidate that passes leaves the vendored tree in <tree-dir>/src.tar.gz.
  passed <screen-dir>                          as m2_qualify
  build  <rule> <candidates> <index> <arch> <out> <tree.tar.gz> <screen.json>
         the builds (`gc` with `-N -l` and with its defaults) of one architecture in the pinned image
         with `build_go` (offline, confined; FB_GO_ARCH selects arm64), the Nl eligibility count with
         `freshbench pilot count-go` (the selection `prepare-go` runs), then the pinned llvm-strip
         (`fb_postbuild --go`: as-built and no-pclntab) and its verification. Writes <out>/verdict.json.
  decide <rule> <candidates> <verdict-dir> --out <dir> --window <window.json> [--prior q.jsonl]
         as m2_qualify (the same fold, the same walk of each band in hash order, the same
         infrastructure cap).
  smoke  <rule> <project-dir>
         the image check of image-lang.yml for Go: a tiny module through every configuration on every
         architecture with the same confined `docker run`, the architecture check and the strip.

build/m2_qualify.py is imported, not changed: the rule and snapshot checks, git, the root-commit
fetch, the clone, the licence gates (`dependency_licenses` for the vendored modules), the confined
`docker run`, the no-follow snapshot and the plan and decide machinery are its own. What is Go's is
here. The infrastructure results this adds (`vendor_fetch_failed`, `image_mismatch`) join
m2_qualify's INFRASTRUCTURE for this process, so they are retried and capped like its own.

Execution. On the runner nothing the candidate built is executed. `go mod vendor` and `go mod
verify` run no code of the candidate's (`go generate` is never run). In the build container
(`--network none`) only the Go toolchain runs: cgo is off, so no C compiler runs, and Go has no
build scripts. Go's internal linker writes no relocation section, so `.rela.text` is not required
(R1-R3 are `not_measured` for Go, RFC 6.2). Environment: m2_qualify's, plus FB_VENDOR_NETWORK (the
vendoring container's docker network, default `bridge`).
"""
import json, os, re, shutil, struct, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import m2_qualify as mq  # noqa: E402

GO_INFRA = {"vendor_fetch_failed", "image_mismatch"}
mq.INFRASTRUCTURE = mq.INFRASTRUCTURE | GO_INFRA
# the language build image pinned before build_go.py took FB_GO_ARCH: it builds amd64 only
PRE_ARM64_IMAGES = {
    "ghcr.io/fission-systems/freshbench-build-lang@sha256:"
    "a6329a7bd3fa2eb82c9851108b0656fb111c24c46adb458214a15fcfcbecc155",
}
MAIN_RE = re.compile(r"^package\s+main\b", re.M)
MACHINE = {"x86_64": 0x3E, "aarch64": 0xB7}
GO_LINE = re.compile(r"^go\s+(\S+)\s*(?://.*)?$", re.M)
GO_VERSION = re.compile(r"^(\d+)\.(\d+)(?:\.(\d+))?((?:rc|beta)\d+)?$")
# the go command's own words for a failed transfer; anything else is the candidate's (a module the
# proxy does not have, a checksum mismatch, a go.sum that does not match go.mod)
NETWORK = re.compile(
    r"dial tcp|i/o timeout|connection (?:refused|reset|timed out)|no such host|tls handshake timeout"
    r"|temporary failure in name resolution|network is unreachable|client\.timeout exceeded"
    r"|request canceled|unexpected eof|\b(?:429|500|502|503|504)\b [a-z ]*(?:too many requests|"
    r"internal server error|bad gateway|service unavailable|gateway time-?out)", re.I)
SHA1 = re.compile(r"[0-9a-f]{40}")
SKIP_DIRS = {"vendor", "testdata"}


# ---- the module -------------------------------------------------------------------------------

MODULE_VERSION = re.compile(r"^v\d+\.\d+\.\d+\S*$")  # a pseudo-version too; never a branch


def go_version(v):
    """A `go` line's version as a comparable tuple (a pre-release sorts before its release), or
    None when it is not one."""
    m = GO_VERSION.match(v.strip()) if isinstance(v, str) else None
    if not m:
        return None
    return (int(m.group(1)), int(m.group(2)), int(m.group(3) or 0) if not m.group(4) else -1)


def has_main(src):
    """A `package main` clause in a regular, non-test `.go` file outside vendor/, testdata/ and the
    directories the go command ignores (a name starting with `.` or `_`), never through a link. A
    `main` the build does not list (`//go:build ignore`) passes here and leaves no binary."""
    for r, ds, fs in os.walk(src, followlinks=False):
        ds[:] = [d for d in ds if d not in SKIP_DIRS and not d.startswith((".", "_"))
                 and not os.path.islink(os.path.join(r, d))]
        for f in fs:
            p = os.path.join(r, f)
            if not f.endswith(".go") or f.endswith("_test.go") or f.startswith((".", "_")) or not mq.regular(p):
                continue
            try:
                with open(p, errors="replace") as fh:
                    if MAIN_RE.search(fh.read()):
                        return True
            except OSError:
                continue
    return False


def module_gates(rule, src):
    """The module gates of the screen, in order; (verdict or None, what was recorded)."""
    rec = {}
    try:
        text = mq.read_under(src, "go.mod", 4 << 20).decode("utf-8")
    except FileNotFoundError:
        return "no_root_go_mod", rec
    except (OSError, UnicodeDecodeError) as e:
        return "go_mod_invalid", {"why": str(e)[-500:]}
    lines = GO_LINE.findall(text)
    if len(lines) > 1:
        return "go_mod_invalid", {"why": "more than one go line"}
    if lines:
        rec["go_directive"] = lines[0]
        want, have = go_version(lines[0]), go_version(rule["go_release"])
        if want is None:
            return "go_mod_invalid", {**rec, "why": f"go {lines[0]}"}
        if want > have:
            return "go_version_unsupported", rec
    if not has_main(src):
        return "no_main", rec
    return None, rec


# ---- vendoring --------------------------------------------------------------------------------

def pull(rule, image):
    """Pull the pinned image (bounded attempts, as the build job's pull); False when every attempt
    failed."""
    for _ in range(3):
        try:
            r = subprocess.run([os.environ.get("FB_DOCKER", "docker"), "pull", "-q", image],
                               capture_output=True, text=True, timeout=rule["budget_s"]["pull"])
            if r.returncode == 0:
                return True
        except subprocess.TimeoutExpired:
            pass
        time.sleep(min(10.0, float(os.environ.get("FB_RETRY_SLEEP", "15"))))
    return False


# `go mod vendor` and `go mod verify` must both succeed; the one tolerated vendor message is the
# Go pilot's: "no dependencies to vendor" (a module without dependencies has no vendor/)
VENDOR_SCRIPT = """cd /src || exit 1
out=$(go mod vendor 2>&1); rc=$?
printf '%s\\n' "$out" >&2
if [ $rc -ne 0 ] && ! printf '%s' "$out" | grep -q 'no dependencies to vendor'; then exit $rc; fi
go mod verify >&2 || exit $?
exit 0
"""


def vendor_cmd(rule, image, src, name):
    """`docker run` with the network (vendoring), otherwise confined like m2_qualify.docker_cmd."""
    cmd = mq.docker_cmd(rule, image, [f"{src}:/src"],
                        ["env", "GOFLAGS=-mod=mod", "GOCACHE=/tmp/gocache", "GOPATH=/tmp/gopath",
                         f"GOPROXY={rule['goproxy']}", "GONOSUMDB=", "GOPRIVATE=", "GOTOOLCHAIN=local",
                         "GOWORK=off", "CGO_ENABLED=0", "sh", "-c", VENDOR_SCRIPT], name)
    i = cmd.index("--network")
    cmd[i + 1] = os.environ.get("FB_VENDOR_NETWORK", "bridge")
    return cmd


def vendor(rule, image, src, deadline):
    """`go mod vendor` and `go mod verify`, retried with backoff when the failure is a transfer's.
    Returns (result or None, record)."""
    pause = float(os.environ.get("FB_RETRY_SLEEP", "15"))
    last = ""
    for i in range(rule["vendor_attempts"]):
        name = f"m2q-{os.getpid()}-vendor-{i}"
        try:
            p = subprocess.run(vendor_cmd(rule, image, src, name), capture_output=True, encoding="utf-8",
                               errors="replace", timeout=deadline.left(rule["budget_s"]["screen"]))
        except subprocess.TimeoutExpired:
            mq.docker_kill(name)
            return "vendor_fetch_failed", {"why": "vendoring ran past the screen budget"}
        if p.returncode in (125, 126, 127):
            return "docker_error", {"why": p.stderr[-1500:]}
        if p.returncode == 0:
            return None, {"vendor_attempts": i + 1}
        last = (p.stdout[-500:] + "\n" + p.stderr[-2500:]).strip()
        if not NETWORK.search(last):  # the candidate's
            return "vendor_failed", {"vendor_attempts": i + 1, "why": last[-1500:]}
        if i + 1 < rule["vendor_attempts"]:
            deadline.sleep(pause * (2 ** i))
    return "vendor_fetch_failed", {"vendor_attempts": rule["vendor_attempts"], "why": last[-1500:]}


def vendored_modules(src):
    """[(module, version, replacement or None, packages)] of vendor/modules.txt, in its order; []
    when the module has nothing vendored. Raises ValueError when the file is not one."""
    try:
        text = mq.read_under(src, "vendor/modules.txt", 16 << 20).decode("utf-8")
    except FileNotFoundError:
        return []
    except (OSError, UnicodeDecodeError) as e:
        raise ValueError(f"vendor/modules.txt: {e}") from e
    mods, cur = [], None
    for line in text.splitlines():
        if line.startswith("# "):
            head, _, repl = line[2:].partition(" => ")
            parts = head.split()
            if not parts:
                raise ValueError(f"vendor/modules.txt: {line!r}")
            cur = [parts[0], parts[1] if len(parts) > 1 else "", repl.strip() or None, 0]
            mods.append(cur)
        elif line.startswith("## ") or not line.strip():
            continue
        elif cur is not None:
            cur[3] += 1
        else:
            raise ValueError(f"vendor/modules.txt: a package before any module: {line!r}")
    return [tuple(m) for m in mods]


def replacement(src, text):
    """What `text`, the right side of a `=>` in vendor/modules.txt, names, as build_go records it
    ({"Path", "Version"}): a module at a fixed version, which `go mod verify` checked against go.sum, or
    (Version None) a directory of the repository, which the pinned commit fixes. None for anything
    else: a path that leaves the repository, a link, a file."""
    if text.startswith((".", "/")):  # go: a directory path starts with ./ or ../, or is absolute
        rel = os.path.normpath(text)
        root = os.path.realpath(src)
        p = os.path.join(root, rel)
        if os.path.isabs(text) or rel.split(os.sep)[0] == ".." or os.path.realpath(p) != os.path.normpath(p) \
                or not os.path.isdir(p):
            return None
        return {"Path": text, "Version": None}
    parts = text.split()
    if len(parts) != 2 or not MODULE_VERSION.match(parts[1]):
        return None
    return {"Path": parts[0], "Version": parts[1]}


def repository_licences(src, rel, texts):
    """The licence files that cover the directory `rel` of the repository: those of the nearest
    directory, from `rel` up, that has any. Never past the root of a submodule, which is another
    repository. `texts` are the tree's licence files outside vendor/."""
    rel = "" if rel == "." else rel
    while True:
        own = [t for t in texts if os.path.dirname(t) == rel]
        if own or not rel or os.path.lexists(os.path.join(src, rel, ".git")):
            return own
        rel = os.path.dirname(rel)


def dependency_gate(rule, src):
    """The vendored modules a build can link (those with a package in vendor/modules.txt). One may be
    replaced only by what the pinned commit and go.sum fix (`replacement`; M2-D30), else
    `dependency_replaced`. Then m2_qualify `dependency_licenses` on them, each module `<path>@<version>`
    owning its directory `vendor/<path>`, which holds the replacement's files (a nested module's licence
    is never its parent's): one without a licence file is `dependency_license_missing`. A directory of the
    repository without one of its own is the repository's code, under the licence files nearest above
    it (`repository_files`). Returns (result or None, problems, record)."""
    try:
        mods = [m for m in vendored_modules(src) if m[3]]
    except ValueError as e:
        return "vendor_failed", str(e)[-500:], {}
    rec = {"vendored_modules": len(mods)}
    repl = {f"{m}@{v}": replacement(src, r) for m, v, r, _ in mods if r}
    refused = sorted(f"{m}@{v} => {r}" for m, v, r, _ in mods if r and repl[f"{m}@{v}"] is None)
    if refused:
        return "dependency_replaced", refused[:20], rec
    deps = {f"{m}@{v}": f"vendor/{m}" for m, v, _, _ in mods}
    _, bad, record = mq.dependency_licenses(rule, src, deps, within="vendor")
    texts = [t for t in mq.license_texts(src) if not t.startswith("vendor/")] if repl else []
    for name, r in repl.items():
        d = record["dependencies"][name]
        d["replacement"] = r
        if name in bad and r["Version"] is None:
            d["repository_files"] = repository_licences(src, os.path.normpath(r["Path"]), texts)
            if d["repository_files"]:
                bad.remove(name)
    rec["dependency_license_record"] = record
    return ("dependency_license_missing" if bad else None), bad[:20], rec


# ---- screen -----------------------------------------------------------------------------------

def copy_licences(src, texts, lic_dir):
    for rel in texts:  # licence files ship with the corpus, the vendored modules' too
        dst = os.path.join(lic_dir, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(os.path.join(src, rel), dst, follow_symlinks=False)


def screen(rule, c, lic_dir, work, tree_dir=None):
    """m2_qualify's screen with Go's gates; the first failure is the verdict."""
    v = mq.base_record(c)
    mq.require_github_osi(rule, "the Go screen")
    cut = rule["candidates"].get("created_on_or_after")  # an open rule has no cutoff (RFC 8.0)
    root_cut = rule.get("root_commit_on_or_after")
    refused = mq.license_refused(rule, c)
    if refused:
        return {**v, "result": refused}
    if not c["commit"]:
        return {**v, "result": "no_head"}
    if cut is not None and mq.utc(c["created_at"]) < mq.utc(cut):
        return {**v, "result": "created_before_cutoff"}
    if not SHA1.fullmatch(c["commit"]):
        # a SHA-256 repository: m2_qualify's fetch and clone are SHA-1 only. Deterministic, so a
        # final verdict of its own, never an infrastructure retry
        return {**v, "result": "unsupported_object_format"}
    deadline = mq.Deadline(rule["budget_s"]["screen"])

    def over_budget(stage, why):
        """M2-D23, as m2_qualify's screen: an open rule's candidate that used up the screen budget
        gets a verdict; a failure inside the budget stays what it was."""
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
    res, rec = module_gates(rule, src)
    v.update(rec)
    if res:
        return {**v, "result": res}
    if os.path.lexists(os.path.join(src, "vendor")):  # `go mod vendor` writes it anew
        v["committed_vendor_replaced"] = True
        if os.path.isdir(os.path.join(src, "vendor")) and not os.path.islink(os.path.join(src, "vendor")):
            shutil.rmtree(os.path.join(src, "vendor"))
        else:
            os.remove(os.path.join(src, "vendor"))
    texts = mq.license_texts(src)
    v["license_files"] = texts
    copy_licences(src, texts, lic_dir)
    res, _ = mq.project_licences(rule, src, texts)
    if res:
        return {**v, "result": res}
    image = os.environ.get("FB_IMAGE", "")
    if not mq.DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest, not {image!r}")
    if not pull(rule, image):
        return {**v, "result": "docker_error", "why": "image pull failed"}
    res, rec = vendor(rule, image, src, deadline)
    v.update(rec)
    if res:
        return (over_budget("vendor", rec.get("why", "")) if res == "vendor_fetch_failed" else None) \
            or {**v, "result": res}
    vtexts = [t for t in mq.license_texts(src) if t.startswith("vendor/")]
    v["vendored_license_files"] = len(vtexts)
    copy_licences(src, vtexts, lic_dir)
    res, bad, rec = dependency_gate(rule, src)
    v.update(rec)
    if res:
        return {**v, "result": res, "why": bad}
    for rel in ("go.mod", "go.sum", "vendor/modules.txt"):
        if mq.regular(os.path.join(src, rel)):
            v[f"{os.path.basename(rel).replace('.', '_')}_sha256"] = mq.sha256_file(os.path.join(src, rel))
    if tree_dir:
        v["tree_sha256"] = mq.pack_tree(src, os.path.join(tree_dir, "src.tar.gz"))
    return {**v, "result": "screened"}


# ---- build ------------------------------------------------------------------------------------

def build_names(rule, arch):
    """rows::build_name: gc-Nl ... (x86_64), aarch64-gc-Nl ... (others)."""
    pre = "" if arch == "x86_64" else f"{arch}-"
    return [(f"{pre}{comp}-{cfg}", cfg) for comp in rule["compilers"] for cfg in rule["configs"]]


def run_build(rule, image, src, builds_dir, name, cfg, goarch, logs):
    """One `build_go` in the image, with a fresh `builds_dir/name` of its own as /out and its log
    outside every mount: (`ok`, `timeout`, `docker_error`, `builder_crash` or `no_record`, build.json)."""
    os.makedirs(builds_dir, exist_ok=True)
    d = mq.fresh_dir(os.path.join(builds_dir, name))
    os.makedirs(logs, exist_ok=True)
    budget = rule["budget_s"]["build"]
    cname = f"m2q-{os.getpid()}-{name}"
    fd = os.open(os.path.join(logs, f"{name}.log"), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644)
    with os.fdopen(fd, "w") as log:
        try:
            p = subprocess.run(mq.docker_cmd(rule, image, [f"{src}:/src:ro", f"{d}:/out"],
                                             ["timeout", str(budget), "env", f"FB_GO_ARCH={goarch}",
                                              "build_go", "/src", cfg, "/out"], cname),
                               stdout=log, stderr=subprocess.STDOUT, timeout=budget + 120)
        except subprocess.TimeoutExpired:
            mq.docker_kill(cname)
            return "timeout", None
    bj = mq.read_record(os.path.join(d, "build.json"), dict)
    if bj is not None:
        return ("timeout", None) if mq.step_cut(rule, image, bj) else ("ok", bj)
    if p.returncode == 124:
        return "timeout", None
    if p.returncode in (125, 126, 127):
        return "docker_error", None
    if p.returncode == mq.BUILDER_CRASH:
        return "builder_crash", None
    return "no_record", None


def elf_machine(path):
    try:
        with open(path, "rb") as f:
            h = f.read(20)
        return struct.unpack("<H", h[18:20])[0] if h[:4] == b"\x7fELF" and len(h) == 20 else None
    except OSError:
        return None


def image_problem(bj, snap, arch, goarch):
    """Why a successful build is not what the pinned image builds for `arch` (an infrastructure
    failure: the image or the runner, never the candidate), or None."""
    env = bj.get("env") if isinstance(bj.get("env"), dict) else {}
    if bj.get("arch") != arch or env.get("GOARCH") != goarch:
        return f"build.json is for {bj.get('arch')}/{env.get('GOARCH')}"
    for b in bj.get("binaries", []):
        if elf_machine(os.path.join(snap, "bin", b["file"])) != MACHINE[arch]:
            return f"{b['file']}: not an {arch} ELF"
    return None


def eligible(rule, snap, tree):
    """`freshbench pilot count-go` on one build's snapshot: (eligible source functions, record)."""
    p = subprocess.run([os.environ["FRESHBENCH_BIN"], "pilot", "count-go", snap, "--tree", tree],
                       capture_output=True, text=True, timeout=rule["budget_s"]["count"])
    if p.returncode:
        raise RuntimeError(f"pilot count-go {snap}: {p.stderr[-500:]}")
    rec = json.loads(p.stdout)
    return int(rec["eligible_source_functions"]), rec


def strip_and_verify(rule, image, snap, work):
    """`fb_postbuild --go` (the pinned llvm-strip, then the no-pclntab variant) on a fresh copy of
    the snapshot's binaries, as m2_qualify.strip_and_verify: what comes back is read without
    following a link, and only regular files (`stripped/<binary>`, `stripped-no-pclntab/<binary>`,
    `postbuild.json`) are repacked into the snapshot. Returns (infrastructure failure or None,
    problems)."""
    name = os.path.basename(snap)
    tmp = os.path.join(work, f"strip-{name}")
    os.makedirs(work, exist_ok=True)
    mq.fresh_dir(tmp)
    os.mkdir(os.path.join(tmp, "bin"))
    names = sorted(os.listdir(os.path.join(snap, "bin")))
    for f in names:
        shutil.copyfile(os.path.join(snap, "bin", f), os.path.join(tmp, "bin", f), follow_symlinks=False)
    cname = f"m2q-{os.getpid()}-strip-{name}"
    try:
        subprocess.run(mq.docker_cmd(rule, image, [f"{tmp}:/out"], ["fb_postbuild", "/out", "--go"], cname),
                       capture_output=True, text=True, timeout=rule["budget_s"]["strip"])
    except subprocess.TimeoutExpired:
        mq.docker_kill(cname)
        return "strip_error", []
    rep = mq.read_record(os.path.join(tmp, "postbuild.json"), list)
    if rep is None:
        return "strip_error", []
    for kind in ("stripped", "stripped-no-pclntab"):
        os.mkdir(os.path.join(snap, kind))
        for f in names:
            try:
                data = mq.read_under(tmp, f"{kind}/{f}", 1 << 34)
            except OSError:
                return None, [f"{f}: no regular {kind} file"]
            with open(os.path.join(snap, kind, f), "xb") as out:
                out.write(data)
    mq.write_json(os.path.join(snap, "postbuild.json"), rep)
    probs = []
    for e in rep:
        if not isinstance(e, dict):
            probs.append("malformed postbuild entry")
        elif e.get("error") or e.get("problems"):
            probs.append(f"{e.get('file')}: {e.get('error') or '; '.join(map(str, e['problems']))}")
    return None, probs


def build(rule, c, arch, out, work, tree, tree_sha):
    """The builds of one architecture on the screened (vendored) tree."""
    image = os.environ.get("FB_IMAGE", "")
    if not mq.DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest, not {image!r}")
    if arch not in rule["arches"]:
        raise SystemExit(f"{arch} is not an architecture of {rule['corpus']}")
    if not mq.outside(os.environ["FRESHBENCH_BIN"], [out, work]):
        raise SystemExit("freshbench is inside a directory a build container can write")
    goarch = rule["goarch"][arch]
    v = {**mq.base_record(c), "arch": arch, "image": image, "builds": {}}
    src = os.path.join(work, "src")
    if not tree_sha or not mq.unpack_tree(tree, tree_sha, src):
        return {**v, "result": "tree_missing"}
    bdir, sdir, ldir = (os.path.join(out, n) for n in ("builds", "snap", "logs"))
    os.makedirs(sdir, exist_ok=True)
    names = build_names(rule, arch)
    counted = set(rule["count_configs"])
    for name, cfg in sorted(names, key=lambda n: n[1] not in counted):  # the counted gate first
        deadline = mq.Deadline(rule["budget_s"]["build"] + 120)
        status, bj = run_build(rule, image, src, bdir, name, cfg, goarch, ldir)
        rec = {"success": bool(bj and bj.get("success") is True), "status": status}
        v["builds"][name] = rec
        if status == "docker_error":
            return {**v, "result": "docker_error", "failed_build": name}
        if status == "timeout":
            return {**v, "result": "build_timeout", "failed_build": name}
        if status == "builder_crash":
            return {**v, "result": "infrastructure_error", "failed_build": name, "why": "the builder crashed"}
        if bj is None or bj.get("success") is not True:
            return {**v, "result": "build_failed", "failed_build": name}
        snap = os.path.join(sdir, name)
        why = mq.snapshot(os.path.join(bdir, name), snap, bj, rule["max_build_output_bytes"],
                          rule["max_build_output_files"], deadline) \
            or mq.check_build(bj, snap, rule["require_rela_text"])
        if why:
            return {**v, "result": why, "failed_build": name}
        problem = image_problem(bj, snap, arch, goarch)
        if problem:
            return {**v, "result": "image_mismatch", "failed_build": name, "why": problem}
        rec["binaries"] = len(bj["binaries"])
        if cfg in counted:
            try:
                n, full = eligible(rule, snap, src)
            except (RuntimeError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as e:
                return {**v, "result": "count_failed", "failed_build": name, "why": str(e)[-500:]}
            rec["eligible"] = n
            rec["count_stats"] = full.get("stats", {})
            if n < rule["o0_min_eligible_functions"]:
                return {**v, "result": "too_few_functions", "failed_build": name}
    for name, _ in names:
        infra, problems = strip_and_verify(rule, image, os.path.join(sdir, name), os.path.join(work, "strip"))
        if infra:
            return {**v, "result": infra, "failed_build": name}
        if problems:
            return {**v, "result": "strip_failed", "failed_build": name, "why": problems[:10]}
        v["builds"][name]["stripped"] = True
    return {**v, "result": "qualifies"}


def smoke(rule, project):
    """Every configuration of a tiny module on every architecture, with the qualification's own
    docker invocation, snapshot, architecture check and strip; a list of problems ([] passes)."""
    image = os.environ.get("FB_IMAGE", "")
    out = os.path.join(os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp", "smoke-go")
    shutil.rmtree(out, ignore_errors=True)
    bdir, sdir, ldir = (os.path.join(out, n) for n in ("builds", "snap", "logs"))
    os.makedirs(sdir)
    probs = []
    for arch in rule["arches"]:
        goarch = rule["goarch"][arch]
        for name, cfg in build_names(rule, arch):
            status, bj = run_build(rule, image, os.path.abspath(project), bdir, name, cfg, goarch, ldir)
            snap = os.path.join(sdir, name)
            why = status if status != "ok" else (
                mq.limit_problem(rule, bj)
                or mq.snapshot(os.path.join(bdir, name), snap, bj, rule["max_build_output_bytes"],
                               rule["max_build_output_files"])
                or mq.check_build(bj, snap, rule["require_rela_text"])
                or image_problem(bj, snap, arch, goarch))
            if not why:
                infra, p = strip_and_verify(rule, image, snap, os.path.join(out, "strip"))
                why = infra or ("; ".join(p) if p else None)
            if why:
                probs.append(f"{name}: {why}")
    return probs


# ---- commands ---------------------------------------------------------------------------------

def plan_allowed(rule):
    """A window is planned only under a decided rule (a verdict fixes the rule it was made under)
    and with an image whose build_go can target every architecture of the rule."""
    if rule.get("status") != "decided":
        raise SystemExit(f"{rule['corpus']}: the rule is {rule.get('status')!r}, not \"decided\"; "
                         "no qualification window runs under an undecided rule")
    if os.environ.get("FB_IMAGE", "") in PRE_ARM64_IMAGES and "aarch64" in rule["arches"]:
        raise SystemExit("FB_IMAGE predates build_go's FB_GO_ARCH and builds amd64 only: rebuild the "
                         "language image (image-lang.yml) and pin its digest first")


def main(argv):
    cmd = argv[0]
    work = os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp"
    if cmd in ("stale", "passed", "decide"):
        return mq.main(argv)
    if cmd == "plan":
        plan_allowed(mq.load(argv[1]))
        return mq.main(argv)
    if cmd == "screen":
        (rule, cands), i, out = mq.rule_and_candidates(argv[1], argv[2]), int(argv[3]), argv[4]
        tree_dir = argv[5] if len(argv) > 5 else None
        lic_dir = argv[6] if len(argv) > 6 else os.path.join(out, "license")
        c = mq.candidate(cands, i)
        v = mq.guarded(f"screen-{i}", lambda: screen(rule, c, lic_dir, os.path.join(work, "screen"), tree_dir))
        v = {**mq.base_record(c), **v}
        mq.write_json(os.path.join(out, "screen.json"), v)
        print(json.dumps({"index": i, "result": v["result"]}))
    elif cmd == "build":
        (rule, cands), i, arch, out = mq.rule_and_candidates(argv[1], argv[2]), int(argv[3]), argv[4], argv[5]
        tree, screen_json = argv[6], argv[7]
        c = mq.candidate(cands, i)
        s = mq.read_record(screen_json, dict) or {}
        v = mq.guarded(f"build-{i}-{arch}", lambda: build(rule, c, arch, out, os.path.join(work, "build"),
                                                           tree, s.get("tree_sha256")))
        v = {**mq.base_record(c), "arch": arch, **v}
        mq.write_json(os.path.join(out, "verdict.json"), v)
        print(json.dumps({"index": i, "arch": arch, "result": v["result"]}))
    elif cmd == "smoke":
        probs = smoke(mq.effective_rule(mq.check_rule(mq.load(argv[1]))), argv[2])
        for p in probs:
            print(p)
        if probs:
            raise SystemExit(1)
        print("smoke: every Go build passed")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
