#!/usr/bin/env python3
"""Qualification of the candidates of an M2 C++ corpus (docs/rfc-m2-corpus.md, CPP-1 to CPP-7).

The rule is `selection/<corpus>/rule.json`; the ordered, pinned candidates are
`selection/<corpus>/candidates.json` (selection/enumerate_created.py). Steps, each one job of
`.github/workflows/qualify-m2-cpp.yml`:

  plan   <rule> <candidates> <count> [--prior q.jsonl]
         the next window: the first <count> candidates, in hash order, without a final verdict.
         Refuses when the prior verdicts already decide the corpus (CPP-1).
  stale  <q.jsonl or -> <runs.json>
         refuses (exit 1) when a finished run left a `qualification` artifact whose run id is in
         no attempt of the committed file: its results were never committed.
  screen <rule> <candidates> <index> <out> <tree-dir>
         no image: the root-commit check (CPP-2), a clone at the pin with submodules, a `main`,
         the repository licence and the fail-closed licence gate (CPP-7, build/m2_license.py).
         Writes <out>/screen.json, copies every licence file to <out>/license/ and, when the
         candidate passes, the checked-out tree to <tree-dir>/src.tar.gz for the build jobs.
  passed <screen-dir>
         the indexes whose screen passed (the build matrix).
  build  <rule> <candidates> <index> <arch> <out> <tree.tar.gz> <screen.json>
         the six builds of one architecture in the pinned image, offline and confined
         (CPP-3, CPP-4 4); the O0 eligibility count with `freshbench pilot count` (CPP-4 5);
         `.rela.text` in every unstripped binary, then the pinned llvm-strip and its verification
         (CPP-6). Writes <out>/verdict.json and keeps the builds under <out>/builds/<build>/.
  decide <rule> <candidates> <verdict-dir> --out <dir> --window <window.json> [--prior q.jsonl]
         merges this run's attempts with the committed ones into <dir>/qualification.jsonl and
         decides (<dir>/decision.json): `complete`, `needs_more` (with `next_start`) or
         `exhausted` (with the shortfall).
  smoke  <rule> <project-dir>
         the image check of image-lang.yml: a tiny project through every compiler at O0 on every
         architecture with the same confined `docker run`, `.rela.text` and strip verification.

Verdicts. A result is the candidate's own (a gate it fails, or `qualifies`) or an infrastructure
failure (`INFRASTRUCTURE`: a fetch, the count, docker, a missing tree, a crash, a job that did not
finish). Every attempt is recorded with its run id. An infrastructure failure is retried in the
next window; after `max_infrastructure_attempts` of them (rule.json, fixed before any run) the
final verdict is `infrastructure_failed_twice`. So a candidate is never skipped and never decided
by hand, and one that always crashes cannot hold the corpus back.

Execution. On the runner, nothing the candidate built is executed. Inside the build container
(`--network none`, no capabilities, a non-root user, memory and process limits) the project's own
build system runs, and with it whatever it runs: configure tests, try_run checks, code generators,
and on x86-64 test programs it builds for its own configure checks. Environment: FB_GIT_BASE
(default https://github.com), FB_GIT_PROTOCOL (default https; the only protocol git may use),
FB_IMAGE (the build image, pinned by digest), FB_DOCKER (default docker), FRESHBENCH_BIN (a Linux
freshbench), FB_RETRY_SLEEP (seconds between network retries, default 15).
"""
import datetime, hashlib, json, os, re, shutil, struct, subprocess, sys, tarfile, time, traceback

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import m2_license  # noqa: E402

DIGEST_IMAGE = re.compile(r"^[a-z0-9.-]+(/[a-z0-9._-]+)+@sha256:[0-9a-f]{64}$")
# results that are not the candidate's: retried, at most max_infrastructure_attempts times
INFRASTRUCTURE = {"root_fetch_failed", "clone_failed", "count_failed", "docker_error", "strip_error",
                  "tree_missing", "infrastructure_error", "unfinished"}
FINAL_INFRA = "infrastructure_failed_twice"
PASS = {"screened", "qualifies"}
# has_main: the C++ pilot's rule (lang_pilot.qualify), on regular files only
MAIN_RE = re.compile(r"\bmain\s*\(", re.M)
MAIN_EXT = (".cc", ".cpp", ".cxx", ".c++")
MAIN_SKIP = ("vendor", "third_party", "thirdparty", "external", "deps", "test", "tests")


def load(path):
    with open(path) as f:
        return json.load(f)


def write_json(path, obj):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w") as f:
        json.dump(obj, f, indent=1, sort_keys=True)
        f.write("\n")


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def utc(ts):
    """An ISO-8601 time (git's %cI carries the committer's offset) as an aware UTC datetime."""
    return datetime.datetime.fromisoformat(ts.replace("Z", "+00:00")).astimezone(datetime.timezone.utc)


def kind(result):
    return "pass" if result in PASS else "infrastructure" if result in INFRASTRUCTURE else "candidate"


def run_info(job):
    return {"run_id": os.environ.get("GITHUB_RUN_ID", "local"),
            "run_attempt": os.environ.get("GITHUB_RUN_ATTEMPT", "1"), "job": job}


def build_names(rule, arch):
    """The M1 build names of one architecture: gcc-O0 ... (x86_64), aarch64-gcc-O0 ... (others)."""
    pre = "" if arch == "x86_64" else f"{arch}-"
    return [(f"{pre}{c}-{o}", c, o) for c in rule["compilers"] for o in rule["configs"]]


class Deadline:
    def __init__(self, seconds):
        self.end = time.monotonic() + seconds

    def left(self, cap):
        left = self.end - time.monotonic()
        if left <= 0:
            raise subprocess.TimeoutExpired("budget", 0)
        return min(cap, left)

    def sleep(self, s):
        time.sleep(min(s, max(0.0, self.end - time.monotonic())))


# ---- git, confined ----------------------------------------------------------------------------

def git_config():
    proto = os.environ.get("FB_GIT_PROTOCOL", "https")
    return ["-c", "protocol.allow=never", "-c", f"protocol.{proto}.allow=always",
            "-c", "core.symlinks=false", "-c", "credential.helper="]


def git(*args, cwd=None, timeout=600):
    env = dict(os.environ, GIT_LFS_SKIP_SMUDGE="1", GIT_TERMINAL_PROMPT="0")
    return subprocess.run(["git", *git_config(), *args], cwd=cwd, capture_output=True, text=True,
                          timeout=timeout, env=env)


def git_retry(args, cwd, deadline, tries=3):
    """A network git command, retried with backoff inside the deadline. Raises RuntimeError."""
    last = ""
    pause = float(os.environ.get("FB_RETRY_SLEEP", "15"))
    for i in range(tries):
        try:
            r = git(*args, cwd=cwd, timeout=deadline.left(600))
            if r.returncode == 0:
                return r
            last = r.stderr[-500:]
        except subprocess.TimeoutExpired:
            last = f"timeout: git {args[0]}"
        if i + 1 < tries:
            deadline.sleep(pause * (2 ** i))
    raise RuntimeError(last)


def repo_url(repo):
    return f"{os.environ.get('FB_GIT_BASE', 'https://github.com').rstrip('/')}/{repo}"


# ---- CPP-2: root commits -------------------------------------------------------------------

def fetch_roots(repo, pin, work, deadline):
    """The root commits reachable from `pin` and each one's committer date, fetching commits only.

    `git fetch --filter=tree:0` needs a promisor remote, so the remote is configured first. If the
    server refuses that filter, `--filter=blob:none` (larger, also no file contents) is the
    fallback the RFC names. Returns (filter used, [(root, committer date ISO)]) or raises."""
    meta = os.path.join(work, "meta")
    shutil.rmtree(meta, ignore_errors=True)
    os.makedirs(meta)
    for args in (["init", "-q"], ["remote", "add", "origin", repo_url(repo)],
                 ["config", "remote.origin.promisor", "true"]):
        r = git(*args, cwd=meta)
        if r.returncode:
            raise RuntimeError(r.stderr[-500:])
    last = ""
    for flt in ("tree:0", "blob:none"):
        git("config", "remote.origin.partialclonefilter", flt, cwd=meta)
        try:
            git_retry(["fetch", "-q", f"--filter={flt}", "origin", pin], meta, deadline)
            break
        except RuntimeError as e:
            last = str(e)
    else:
        raise RuntimeError(last)
    roots = git("rev-list", "--max-parents=0", pin, cwd=meta)
    if roots.returncode:
        raise RuntimeError(roots.stderr[-500:])
    out = []
    for root in sorted(roots.stdout.split()):
        d = git("log", "-1", "--format=%cI", root, cwd=meta)
        if d.returncode:
            raise RuntimeError(d.stderr[-500:])
        out.append((root, d.stdout.strip()))
    shutil.rmtree(meta, ignore_errors=True)
    return flt, out


def root_verdict(roots, cutoff):
    """(passes, earliest root date as UTC ISO). Every root must be on or after the cutoff."""
    if not roots:
        return False, None
    dates = [utc(d) for _, d in roots]
    first = min(dates)
    return all(d >= utc(cutoff) for d in dates), first.strftime("%Y-%m-%dT%H:%M:%SZ")


# ---- clone ------------------------------------------------------------------------------------

def clone(repo, pin, dest, deadline):
    """Clone at the pin with submodules (depth 1, as ci/qualify_arch.sh), git confined to one
    protocol, symlinks checked out as plain files, no LFS. Returns (ok, submodules, why)."""
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    try:
        r = git("init", "-q", cwd=dest)
        if r.returncode:
            return False, [], r.stderr[-500:]
        git_retry(["fetch", "-q", "--depth", "1", repo_url(repo), pin], dest, deadline)
        r = git("checkout", "-q", "FETCH_HEAD", cwd=dest, timeout=deadline.left(600))
        if r.returncode:
            return False, [], f"git checkout: {r.stderr[-500:]}"
        git_retry(["submodule", "update", "-q", "--init", "--recursive", "--depth", "1"], dest, deadline)
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        return False, [], str(e)[-500:]
    head = git("rev-parse", "HEAD", cwd=dest).stdout.strip()
    if head != pin:
        return False, [], f"HEAD {head} is not the pin"
    subs = git("config", "--file", ".gitmodules", "--get-regexp", "path", cwd=dest).stdout.split()[1::2]
    return True, subs, None


def regular(path):
    """A regular file that is not a symlink."""
    try:
        return os.path.isfile(path) and not os.path.islink(path)
    except OSError:
        return False


def has_main(src):
    """The pilot's `main` gate (a C++ source outside vendored and test directories defines main),
    reading regular files only: a dangling or looping symlink is skipped, never followed."""
    for r, ds, fs in os.walk(src, followlinks=False):
        ds[:] = [d for d in ds if d not in MAIN_SKIP and not os.path.islink(os.path.join(r, d))]
        for f in fs:
            p = os.path.join(r, f)
            if not f.endswith(MAIN_EXT) or not regular(p):
                continue
            try:
                with open(p, errors="replace") as fh:
                    if MAIN_RE.search(fh.read()):
                        return True
            except OSError:
                continue
    return False


def license_texts(src):
    """Every licence file of the tree, submodules and vendored directories included, relative to
    it: regular files only, never a symlink, never a path outside the tree."""
    root = os.path.realpath(src)
    out = []
    for r, ds, fs in os.walk(src, followlinks=False):
        ds[:] = sorted(d for d in ds if d != ".git" and not os.path.islink(os.path.join(r, d)))
        for f in sorted(fs):
            p = os.path.join(r, f)
            rel = os.path.relpath(p, src)
            if regular(p) and os.path.realpath(p).startswith(root + os.sep) and m2_license.is_license_file(rel):
                out.append(rel)
    return sorted(out)


def pack_tree(src, dest):
    """The checked-out tree as a deterministic tar.gz (sorted, owner 0, mtime 0); its sha256."""
    os.makedirs(os.path.dirname(dest), exist_ok=True)

    def norm(ti):
        ti.uid = ti.gid = 0
        ti.uname = ti.gname = ""
        ti.mtime = 0
        return ti

    with tarfile.open(dest, "w:gz", compresslevel=6) as t:
        for r, ds, fs in os.walk(src, followlinks=False):
            ds.sort()
            for name in sorted(fs) + [d for d in ds if os.path.islink(os.path.join(r, d))]:
                p = os.path.join(r, name)
                t.add(p, arcname=os.path.relpath(p, src), recursive=False, filter=norm)
            for d in ds:
                if not os.path.islink(os.path.join(r, d)):
                    p = os.path.join(r, d)
                    t.add(p, arcname=os.path.relpath(p, src), recursive=False, filter=norm)
    return sha256_file(dest)


def unpack_tree(archive, want_sha, dest):
    """Extract the screened tree after checking its sha256 (tarfile's `data` filter: no absolute
    paths, no links out of the tree). False when it is missing or not the screened one."""
    if not regular(archive) or sha256_file(archive) != want_sha:
        return False
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    with tarfile.open(archive, "r:gz") as t:
        t.extractall(dest, filter="data")
    return True


# ---- screen -----------------------------------------------------------------------------------

def candidate(cands, index):
    c = cands["repos"][index]
    if c["index"] != index:
        raise SystemExit(f"candidate list out of order at {index}")
    return c


def base_record(c):
    return {"index": c["index"], "repo": c["full_name"], "hash": c["hash"], "license": c["license"],
            "stars": c["stars"], "repo_created_at": c["created_at"], "commit": c["commit"]}


def screen(rule, c, out, work, tree_dir=None):
    """CPP-2's root-commit check, then CPP-4 items 1-3 and CPP-7. The first failure is the verdict."""
    v = base_record(c)
    cut = rule["candidates"]["created_on_or_after"]
    if c["license"] not in rule["candidates"]["licenses"].values():
        return {**v, "result": "license_not_permissive"}
    if not c["commit"]:
        return {**v, "result": "no_head"}
    if utc(c["created_at"]) < utc(cut):
        return {**v, "result": "created_before_cutoff"}
    deadline = Deadline(rule["budget_s"]["screen"])
    try:
        flt, roots = fetch_roots(c["full_name"], c["commit"], work, deadline)
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        return {**v, "result": "root_fetch_failed", "why": str(e)[-500:]}
    ok, first = root_verdict(roots, rule["root_commit_on_or_after"])
    v.update(root_commits=[r for r, _ in roots], root_commit_dates=[d for _, d in roots],
             root_commit_at=first, root_fetch_filter=flt)
    if not ok:
        return {**v, "result": "root_commit_before_cutoff"}
    src = os.path.join(work, "src")
    ok, subs, why = clone(c["full_name"], c["commit"], src, deadline)
    if not ok:
        return {**v, "result": "clone_failed", "why": why}
    v["submodules"] = subs
    if not has_main(src):
        return {**v, "result": "no_main"}
    texts = license_texts(src)
    v["license_files"] = texts
    for rel in texts:  # CPP-7: licence files ship with the corpus
        dst = os.path.join(out, "license", rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(os.path.join(src, rel), dst, follow_symlinks=False)
    bad = m2_license.scan(src, texts, set(rule["candidates"]["licenses"].values()))
    if bad:
        return {**v, "result": "license_scan_failed", "why": bad[:20]}
    if not [t for t in texts if m2_license.counts_as_license(src, t)]:
        return {**v, "result": "no_license_text"}
    if tree_dir:
        v["tree_sha256"] = pack_tree(src, os.path.join(tree_dir, "src.tar.gz"))
    return {**v, "result": "screened"}


# ---- build ------------------------------------------------------------------------------------

def elf_sections(path):
    """Section names of a little-endian ELF (32- or 64-bit); None if it is not one or is malformed
    (the file comes from the candidate's build)."""
    try:
        with open(path, "rb") as f:
            data = f.read()
        if len(data) < 0x40 or data[:4] != b"\x7fELF" or data[5] != 1 or data[4] not in (1, 2):
            return None
        if data[4] == 2:
            shoff, = struct.unpack_from("<Q", data, 0x28)
            shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x3A)
            fmt = "<IIQQQQ"
        else:
            shoff, = struct.unpack_from("<I", data, 0x20)
            shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x2E)
            fmt = "<IIIIII"
        if not shoff or shstrndx >= shnum or shentsize < struct.calcsize(fmt):
            return []
        stroff = struct.unpack_from(fmt, data, shoff + shstrndx * shentsize)[4]
        names = []
        for i in range(shnum):
            n = struct.unpack_from(fmt, data, shoff + i * shentsize)[0]
            end = data.index(b"\0", stroff + n)
            names.append(data[stroff + n:end].decode(errors="replace"))
        return names
    except (OSError, struct.error, ValueError, IndexError):
        return None


def docker_cmd(rule, image, mounts, args, name):
    """`docker run`, offline and confined: no capabilities, no privilege gain, the runner's
    non-root user, memory and process limits."""
    lim = rule["container"]
    cmd = [os.environ.get("FB_DOCKER", "docker"), "run", "--rm", "--name", name, "--network", "none",
           "--pids-limit", str(lim["pids_limit"]), "--memory", lim["memory"], "--memory-swap", lim["memory"],
           "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
           "--user", f"{os.getuid()}:{os.getgid()}", "-e", "HOME=/tmp"]
    for m in mounts:
        cmd += ["-v", m]
    return cmd + [image] + args


def docker_kill(name):
    subprocess.run([os.environ.get("FB_DOCKER", "docker"), "rm", "-f", name], capture_output=True, timeout=120)


def read_record(path, want):
    """A JSON file the candidate's container could have written: the value if it has type
    `want`, else None."""
    try:
        v = load(path)
    except (OSError, ValueError):
        return None
    return v if isinstance(v, want) else None


def run_build(rule, image, src, builds_dir, name, comp, cfg, arch):
    """One build in the image. Returns (status, build.json): status `ok`, `timeout` (the
    candidate's build exceeded the budget), `docker_error` (docker itself failed) or `no_record`."""
    os.makedirs(builds_dir, exist_ok=True)
    budget = rule["budget_s"]["build"]
    cname = f"m2q-{os.getpid()}-{name}"
    with open(os.path.join(builds_dir, f"{name}.log"), "w") as log:
        try:
            p = subprocess.run(docker_cmd(rule, image, [f"{src}:/src:ro", f"{builds_dir}:/out"],
                                          ["timeout", str(budget), "build_project", "/src", comp, cfg,
                                           f"/out/{name}", arch], cname),
                               stdout=log, stderr=subprocess.STDOUT, timeout=budget + 120)
        except subprocess.TimeoutExpired:
            docker_kill(cname)
            return "timeout", None
    bj = read_record(os.path.join(builds_dir, name, "build.json"), dict)
    if bj is not None:
        return "ok", bj
    if p.returncode == 124:
        return "timeout", None
    if p.returncode in (125, 126, 127):
        return "docker_error", None
    return "no_record", None


def eligible(rule, build_dir):
    """`freshbench pilot count` on one build: (rows, the whole count record)."""
    p = subprocess.run([os.environ["FRESHBENCH_BIN"], "pilot", "count", build_dir],
                       capture_output=True, text=True, timeout=rule["budget_s"]["count"])
    if p.returncode:
        raise RuntimeError(f"pilot count {build_dir}: {p.stderr[-500:]}")
    rec = json.loads(p.stdout)
    return int(rec["rows"]), rec


def check_build(bj, build_dir, require_rela):
    """None if the build succeeded and left binaries that all carry .rela.text, else the reason.
    `build.json` is the candidate container's output: every name in it must be a plain file name
    of a regular file in bin/."""
    if bj is None or bj.get("success") is not True:
        return "build_failed"
    bins = bj.get("binaries")
    if not isinstance(bins, list) or not bins:
        return "no_binaries"
    for b in bins:
        f = b.get("file") if isinstance(b, dict) else None
        if not isinstance(f, str) or f in ("", ".", "..") or os.path.basename(f) != f \
                or not regular(os.path.join(build_dir, "bin", f)):
            return "bad_binary_record"
    if require_rela:
        for b in bins:
            names = elf_sections(os.path.join(build_dir, "bin", b["file"]))
            if names is None or ".rela.text" not in names:
                return "no_rela_text"
    return None


def strip_and_verify(rule, image, build_dir):
    """The pinned llvm-strip on every binary and its verification (fb_postbuild).
    Returns (infrastructure failure or None, problems)."""
    cname = f"m2q-{os.getpid()}-strip-{os.path.basename(build_dir)}"
    try:
        subprocess.run(docker_cmd(rule, image, [f"{build_dir}:/out"], ["fb_postbuild", "/out"], cname),
                       capture_output=True, text=True, timeout=rule["budget_s"]["strip"])
    except subprocess.TimeoutExpired:
        docker_kill(cname)
        return "strip_error", []
    rep = read_record(os.path.join(build_dir, "postbuild.json"), list)
    if rep is None:
        return "strip_error", []
    probs = []
    for e in rep:
        if not isinstance(e, dict):
            probs.append("malformed postbuild entry")
        elif e.get("error") or e.get("problems"):
            probs.append(f"{e.get('file')}: {e.get('error') or '; '.join(map(str, e['problems']))}")
    return None, probs


def build(rule, c, arch, out, work, tree, tree_sha):
    """CPP-3, CPP-4 items 4-5 and CPP-6 for one architecture, on the screened tree."""
    image = os.environ.get("FB_IMAGE", "")
    if not DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest (CPP-5), not {image!r}")
    if arch not in rule["arches"]:
        raise SystemExit(f"{arch} is not an architecture of {rule['corpus']}")
    v = {**base_record(c), "arch": arch, "image": image, "builds": {}}
    src = os.path.join(work, "src")
    if not tree_sha or not unpack_tree(tree, tree_sha, src):
        return {**v, "result": "tree_missing"}
    bdir = os.path.join(out, "builds")
    names = build_names(rule, arch)
    o0 = [n for n in names if n[2] == "O0"]
    rest = [n for n in names if n[2] != "O0"]
    for name, comp, cfg in o0 + rest:  # the O0 gate first: the cheapest way to fail
        status, bj = run_build(rule, image, src, bdir, name, comp, cfg, arch)
        d = os.path.join(bdir, name)
        rec = {"success": bool(bj and bj.get("success") is True), "status": status}
        v["builds"][name] = rec
        if status == "docker_error":
            return {**v, "result": "docker_error", "failed_build": name}
        if status == "timeout":
            return {**v, "result": "build_timeout", "failed_build": name}
        why = check_build(bj, d, rule["require_rela_text"])
        if why:
            return {**v, "result": why, "failed_build": name}
        rec["binaries"] = len(bj["binaries"])
        if cfg == "O0":
            try:
                n, full = eligible(rule, d)
            except (RuntimeError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as e:
                return {**v, "result": "count_failed", "failed_build": name, "why": str(e)[-500:]}
            rec["eligible"] = n
            rec["count_stats"] = full.get("stats", {})
            if n < rule["o0_min_eligible_functions"]:
                return {**v, "result": "too_few_functions", "failed_build": name}
    for name, _, _ in names:
        infra, problems = strip_and_verify(rule, image, os.path.join(bdir, name))
        if infra:
            return {**v, "result": infra, "failed_build": name}
        if problems:
            return {**v, "result": "strip_failed", "failed_build": name, "why": problems[:10]}
        v["builds"][name]["stripped"] = True
    return {**v, "result": "qualifies"}


def smoke(rule, project):
    """Every compiler at O0 on every architecture of a tiny project, with the qualification's own
    docker invocation; a list of problems ([] passes)."""
    image = os.environ.get("FB_IMAGE", "")
    out = os.path.join(os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp", "smoke")
    probs = []
    for arch in rule["arches"]:
        for name, comp, cfg in build_names(rule, arch):
            if cfg != "O0":
                continue
            status, bj = run_build(rule, image, os.path.abspath(project), out, name, comp, cfg, arch)
            why = status if status != "ok" else check_build(bj, os.path.join(out, name), True)
            if not why:
                infra, p = strip_and_verify(rule, image, os.path.join(out, name))
                why = infra or ("; ".join(p) if p else None)
            if why:
                probs.append(f"{name}: {why}")
    return probs


# ---- decide -----------------------------------------------------------------------------------

def read_jsonl(path):
    if not path or path == "-" or not os.path.exists(path):
        return []
    with open(path) as f:
        return [json.loads(l) for l in f if l.strip()]


def check_identity(rec, cands, what):
    """A verdict must name the candidate at its index: same repository, same pinned commit."""
    i = rec.get("index")
    if not isinstance(i, int) or not 0 <= i < len(cands["repos"]):
        raise SystemExit(f"{what}: index {i!r} is not a candidate")
    c = cands["repos"][i]
    if rec.get("repo") != c["full_name"] or rec.get("commit") != c["commit"]:
        raise SystemExit(f"{what}: index {i} names {rec.get('repo')}@{rec.get('commit')}, "
                         f"the candidate is {c['full_name']}@{c['commit']}")


def attempt_of(rule, cands, index, screen_rec, arch_recs, run):
    """This run's attempt at one candidate of the window, from what its jobs left."""
    if screen_rec is None:
        return {**run, "result": "unfinished", "kind": "infrastructure", "stage": "screen"}, None
    a = {**run, "result": screen_rec["result"], "kind": kind(screen_rec["result"]), "stage": "screen"}
    if screen_rec["result"] != "screened":
        return a, screen_rec
    arches, cand_fail, infra = {}, None, None
    for arch in rule["arches"]:
        b = arch_recs.get(arch)
        r = b["result"] if b else "unfinished"
        arches[arch] = {k: b[k] for k in ("result", "builds", "failed_build", "why", "image") if b and k in b} \
            if b else {"result": "unfinished"}
        k = kind(r)
        if k == "candidate" and not cand_fail:
            cand_fail = (arch, r)
        elif k == "infrastructure" and not infra:
            infra = (arch, r)
    a["stage"] = "build"
    a["arches"] = arches
    if cand_fail:  # one architecture failing a gate decides, whatever the other did
        a.update(result=cand_fail[1], kind="candidate", failed_arch=cand_fail[0])
    elif infra:
        a.update(result=infra[1], kind="infrastructure", failed_arch=infra[0])
    else:
        a.update(result="qualifies", kind="pass")
    return a, screen_rec


def fold(rule, prior, index, attempt, screen_rec, cands):
    """The candidate's record with one more attempt; final when the attempt decides it or when the
    infrastructure failures reach the rule's cap."""
    c = cands["repos"][index]
    rec = dict(prior) if prior else {**base_record(c), "attempts": []}
    if rec.get("final"):
        raise SystemExit(f"candidate {index} already has the final verdict {rec['result']}")
    rec["attempts"] = list(rec.get("attempts", [])) + [attempt]
    if screen_rec:
        for k in ("root_commits", "root_commit_dates", "root_commit_at", "root_fetch_filter", "submodules",
                  "license_files", "why", "tree_sha256"):
            if k in screen_rec:
                rec[k] = screen_rec[k]
    infra = sum(1 for a in rec["attempts"] if a["kind"] == "infrastructure")
    if attempt["kind"] != "infrastructure":
        rec.update(result=attempt["result"], final=True)
    elif infra >= rule["max_infrastructure_attempts"]:
        rec.update(result=FINAL_INFRA, final=True)
    else:
        rec.update(result=None, final=False)
    return rec


def decide(rule, cands, verdicts):
    """CPP-1: walk the candidates in hash order and take the first `projects` qualifiers.
    Only final verdicts count; a candidate without one stops the walk."""
    want, got = rule["projects"], []
    n = len(cands["repos"])
    for i in range(n):
        v = verdicts.get(i)
        if not v or not v.get("final"):
            return {"state": "needs_more", "next_start": i, "qualifiers": got, "want": want}
        if v["result"] == "qualifies":
            got.append({"index": i, "repo": v["repo"], "commit": v["commit"]})
            if len(got) == want:
                return {"state": "complete", "last_index": i, "qualifiers": got, "want": want}
    return {"state": "exhausted", "qualifiers": got, "want": want, "shortfall": want - len(got),
            "candidates": n}


def window(cands, verdicts, count, decision):
    """The next `count` candidates without a final verdict, in hash order, from the decision's start."""
    if decision["state"] != "needs_more":
        return []
    return [r["index"] for r in cands["repos"][decision["next_start"]:]
            if not verdicts.get(r["index"], {}).get("final")][:count]


def prior_verdicts(path, cands):
    out = {}
    for r in read_jsonl(path):
        check_identity(r, cands, "committed verdict")
        if r["index"] in out:
            raise SystemExit(f"candidate {r['index']} appears twice in {path}")
        out[r["index"]] = r
    return out


def stale(prior_path, runs):
    """Finished runs that left a `qualification` artifact and whose run id is in no committed
    attempt: their results were never committed, and a new window would redo them."""
    committed = {str(a.get("run_id")) for r in read_jsonl(prior_path) for a in r.get("attempts", [])}
    return [r for r in runs if r.get("has_qualification") and str(r["id"]) not in committed]


def decide_run(rule, cands, vdir, window_idx, prior, run_id):
    """Fold this run's jobs' records into the prior verdicts. Returns (all, decision)."""
    screens, builds = {}, {}
    for r, _, fs in os.walk(vdir):
        for f in fs:
            if f not in ("screen.json", "verdict.json"):
                continue
            rec = read_record(os.path.join(r, f), dict) or {}
            check_identity(rec, cands, f)
            if str(rec.get("run", {}).get("run_id")) != str(run_id):
                raise SystemExit(f"{f} of candidate {rec['index']} is from run {rec.get('run')}, not {run_id}")
            if rec["index"] not in window_idx:
                raise SystemExit(f"{f} of candidate {rec['index']} is outside this run's window")
            if f == "screen.json":
                screens[rec["index"]] = rec
            else:
                builds.setdefault(rec["index"], {})[rec["arch"]] = rec
    allv = dict(prior)
    unfinished = []
    run = {"run_id": str(run_id), "run_attempt": os.environ.get("GITHUB_RUN_ATTEMPT", "1")}
    for i in sorted(window_idx):
        a, s = attempt_of(rule, cands, i, screens.get(i), builds.get(i, {}), run)
        if a["kind"] == "infrastructure":
            unfinished.append(i)
        allv[i] = fold(rule, prior.get(i), i, a, s, cands)
    d = decide(rule, cands, allv)
    d["results"] = {}
    for v in allv.values():
        key = v["result"] if v.get("final") else "pending_retry"
        d["results"][key] = d["results"].get(key, 0) + 1
    d["verdicts"] = sum(1 for v in allv.values() if v.get("final"))
    d["unfinished"] = unfinished
    d["run_id"] = str(run_id)
    return allv, d


# ---- commands ---------------------------------------------------------------------------------

def opts_of(argv):
    return dict(zip(argv[0::2], argv[1::2]))


def guarded(job, fn):
    """Run one candidate's step; an exception is an infrastructure attempt, never a lost verdict."""
    try:
        v = fn()
    except Exception:  # noqa: BLE001 - every failure must leave a record
        v = {"result": "infrastructure_error", "why": traceback.format_exc()[-1500:]}
    v["run"] = run_info(job)
    v["kind"] = kind(v["result"])
    return v


def main(argv):
    cmd = argv[0]
    work = os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp"
    if cmd == "plan":
        rule, cands, count = load(argv[1]), load(argv[2]), int(argv[3])
        prior = prior_verdicts(opts_of(argv[4:]).get("--prior"), cands)
        d = decide(rule, cands, prior)
        idx = window(cands, prior, count, d)
        if not idx:
            raise SystemExit(f"nothing to qualify: {json.dumps({k: d[k] for k in d if k != 'qualifiers'})}")
        print(json.dumps([{"index": i, "repo": cands["repos"][i]["full_name"]} for i in idx]))
    elif cmd == "stale":
        bad = stale(argv[1], load(argv[2]))
        if bad:
            raise SystemExit("runs whose qualification was never committed (commit their "
                             f"qualification.jsonl first): {[r['id'] for r in bad]}")
    elif cmd == "passed":
        idx = []
        for r, _, fs in os.walk(argv[1]):
            if "screen.json" in fs:
                rec = read_record(os.path.join(r, "screen.json"), dict) or {}
                if rec.get("result") == "screened" and rec.get("tree_sha256"):
                    idx.append(rec["index"])
        print(json.dumps(sorted(idx)))
    elif cmd == "screen":
        rule, cands, i, out = load(argv[1]), load(argv[2]), int(argv[3]), argv[4]
        tree_dir = argv[5] if len(argv) > 5 else None
        c = candidate(cands, i)
        v = guarded(f"screen-{i}", lambda: screen(rule, c, out, os.path.join(work, "screen"), tree_dir))
        v = {**base_record(c), **v}
        write_json(os.path.join(out, "screen.json"), v)
        print(json.dumps({"index": i, "result": v["result"]}))
    elif cmd == "build":
        rule, cands, i, arch, out = load(argv[1]), load(argv[2]), int(argv[3]), argv[4], argv[5]
        tree, screen_json = argv[6], argv[7]
        c = candidate(cands, i)
        s = read_record(screen_json, dict) or {}
        v = guarded(f"build-{i}-{arch}", lambda: build(rule, c, arch, out, os.path.join(work, "build"),
                                                        tree, s.get("tree_sha256")))
        v = {**base_record(c), "arch": arch, **v}
        write_json(os.path.join(out, "verdict.json"), v)
        print(json.dumps({"index": i, "arch": arch, "result": v["result"]}))
    elif cmd == "decide":
        rule, cands, vdir = load(argv[1]), load(argv[2]), argv[3]
        opts = opts_of(argv[4:])
        win = {w["index"] if isinstance(w, dict) else w for w in load(opts["--window"])}
        prior = prior_verdicts(opts.get("--prior"), cands)
        run_id = opts.get("--run") or os.environ.get("GITHUB_RUN_ID", "local")
        allv, d = decide_run(rule, cands, vdir, win, prior, run_id)
        out = opts["--out"]
        os.makedirs(out, exist_ok=True)
        with open(os.path.join(out, "qualification.jsonl"), "w") as f:
            for i in sorted(allv):
                f.write(json.dumps(allv[i], sort_keys=True) + "\n")
        write_json(os.path.join(out, "decision.json"), d)
        print(json.dumps({k: d[k] for k in d if k != "qualifiers"}))
    elif cmd == "smoke":
        probs = smoke(load(argv[1]), argv[2])
        for p in probs:
            print(p)
        if probs:
            raise SystemExit(1)
        print("smoke: every O0 build passed")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
