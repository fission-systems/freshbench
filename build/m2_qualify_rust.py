#!/usr/bin/env python3
"""Qualification of the candidates of the M2 Rust corpus `m2-rust` (docs/rfc-m2-corpus.md 6.3, 12).

The rule is `selection/m2-rust/rule.json`, an open rule (the candidate scope of 2026-12-21:
popularity strata, no cutoff, `license_gate: "github-osi"`); <candidates> is its snapshot directory
`selection/m2-rust` (or the header `candidates.json`), read and audited by `build/m2_qualify.py`
`load_candidates`. plan, screen, build and decide read the rule through `m2_qualify.check_rule` (M2-D21's
`manifest_license` is refused under github-osi) and `effective_rule` (`large_repository_budgets`, M2-D23,
in place of `budget_s`), and this driver's `check_rust_rule` (github-osi is the only gate it
has). The steps and their arguments are `build/m2_qualify.py`'s, each one job of
`.github/workflows/qualify-m2-rust.yml`:

  plan   <rule> <candidates> <count> [--prior q.jsonl]
         as m2_qualify (per popularity band, inside each band's pinned prefix), and refused while
         the rule's `status` is not "decided": a proposed rule never gets a verdict (a verdict fixes
         the rule).
  stale  <q.jsonl or -> <runs.json>           as m2_qualify
  screen <rule> <candidates> <index> <out> <tree-dir> [<licence-dir>]
         no build: the rule re-checks (the licence GitHub detected is one of the rule's OSI ids,
         `license_not_osi` otherwise, `other` included), the root commits (CPP-2's fetch; their dates recorded, no
         cutoff), the clone at the pin with submodules, the Cargo gates (a root `Cargo.toml`, a
         committed `Cargo.lock` (M2-D14), `rust-version` the pinned rustc can build, a `fn main`), the
         project's own licence files (at least one, none read, as the shared screen), then the only step with a network: `cargo vendor --locked` in the pinned
         image, a stub in place of every crate no target of the rule uses (`leave_out`), and
         `m2_qualify.dependency_licenses` on the crate directories (`within="vendor"`). Writes <out>/screen.json; every licence file, the vendored crates' too,
         goes to <licence-dir>; a candidate that passes leaves the vendored tree in
         <tree-dir>/src.tar.gz. A fetch or clone that uses up the screen budget is the candidate's
         `budget_exceeded` (M2-D23), as in the shared screen.
  passed <screen-dir>                          as m2_qualify
  build  <rule> <candidates> <index> <arch> <out> <tree.tar.gz> <screen.json>
         the three builds (`rustc` at O0, O2, Os) of one architecture in the pinned image with
         `build_rust` (offline, confined), `.rela.text`, the O0 eligibility count with
         `freshbench pilot count-rust` (the selection `rust-prepare` runs), then the pinned
         llvm-strip and its verification. Writes <out>/verdict.json.
  decide <rule> <candidates> <verdict-dir> --out <dir> --window <window.json> [--prior q.jsonl]
         as m2_qualify (the same fold, the same walk per band, the same infrastructure cap).

build/m2_qualify.py is imported, not changed: git, the root-commit fetch, the clone, the licence gate,
the dependency licence gate, the confined `docker run`, the no-follow snapshot, the strip verification
and the plan/decide machinery are its own. What is Rust's is here. The infrastructure results this adds
(`vendor_fetch_failed`, `image_mismatch`, `crate_stub_failed`, `upstream_fetch_failed`) join m2_qualify's INFRASTRUCTURE
for this process, so they are retried and capped like its own.

Dependency licences (`m2_qualify.dependency_licenses`; docs/rfc-m2-corpus.md M2-D26, M2-D33). `cargo
vendor` writes every platform's crates. The ones the builds compile must each hold a licence file
(`dependency_license_missing` otherwise: a crate's Cargo.toml `license` field is not one): what the
workspace members reach over normal and build dependencies in the resolve graph of `cargo metadata` for
the rule's targets (`--filter-platform`, all of them in one call, so a build-time path that mixes two
targets counts). The others (Windows, macOS, unused optional ones, and what only dev-dependencies reach,
which `cargo build --bins` compiles nothing of) are not in the builds: their files are removed from the
tree and are not held to the gate. cargo still needs each locked package's name, version, features and
dependencies, so `leave_out` puts a stub of FreshBench's own there: those facts, a `compile_error!` in
place of the source, so that a build that did use one fails instead of passing unnoticed, and
FreshBench's LICENSE. `excluded_crates` names them; a second `cargo metadata`, offline, must resolve the
same packages as before (`crate_stub_failed`, infrastructure, otherwise).

A registry crate without a licence file may have one in its repository (`upstream_licences`): at the
commit cargo recorded when the crate was published (`.cargo_vcs_info.json`, which the crate's checksum
pins), in the crate's directory there or the nearest one above it, of the GitHub repository its
Cargo.toml names. Those files are added to the crate under `freshbench-upstream-license/`, and the record
has where they are from (`upstream`). A repository or commit that is not there leaves the crate without
one; one that cannot be fetched is `upstream_fetch_failed` (infrastructure). The crate's link to that
repository and commit is its publisher's own statement and is not verified.

No licence file is read, so a crate's licence is not known. The record (`dependency_license_record`) has
each directory's licence files, which ship with the corpus. A package whose manifest is outside the tree
is still refused (`dependency_outside_tree`).

Execution. On the runner nothing the candidate built is executed. `cargo vendor` and `cargo metadata`
run no build script; the project's own `.cargo/config*` is removed before them (it could name a
rustc or a wrapper) and replaced by the vendoring source configuration, as the Rust pilot did. In
the build container (`--network none`) the project's build scripts and proc-macros run, as cargo
runs them. Environment: m2_qualify's, plus FB_VENDOR_NETWORK (the vendoring container's docker
network, default `bridge`).
"""
import json, os, re, shutil, struct, subprocess, sys, tempfile, time, tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
OUR_LICENSE = os.path.join(os.path.dirname(HERE), "LICENSE")
sys.path.insert(0, HERE)
import m2_qualify as mq  # noqa: E402

RUST_INFRA = {"vendor_fetch_failed", "image_mismatch", "crate_stub_failed", "upstream_fetch_failed"}
mq.INFRASTRUCTURE = mq.INFRASTRUCTURE | RUST_INFRA
MAIN_RE = re.compile(r"\bfn\s+main\s*\(")
MAIN_SKIP = {"vendor", "target", "tests", "test", "benches", "examples", "third_party", "thirdparty"}
MACHINE = {"x86_64": 0x3E, "aarch64": 0xB7}
# cargo's own words for a failed transfer (curl, the registry, git); anything else is the candidate's
NETWORK = re.compile(
    r"spurious network error|could(?:n't| not) resolve host|timeout was reached|could(?:n't| not) connect"
    r"|connection (?:refused|reset|timed out|closed)|operation timed out|network is unreachable"
    r"|temporary failure in name resolution|ssl|tls handshake|failed to get 200 response .* got (?:5\d\d|429)"
    r"|http2 framing layer|recv failure|send failure|early eof", re.I)
SHA1 = re.compile(r"[0-9a-f]{40}")
SEMVER = re.compile(r"^(\d+)(?:\.(\d+))?(?:\.(\d+))?$")


# ---- Cargo manifests --------------------------------------------------------------------------

def read_toml(src, rel):
    """The parsed TOML at `rel` of the tree (a regular file reached without a link), or None if it
    is absent; raises ValueError when it does not parse."""
    try:
        data = mq.read_under(src, rel, 16 << 20)
    except FileNotFoundError:
        return None
    except OSError as e:
        raise ValueError(f"{rel}: {e}") from e
    try:
        return tomllib.loads(data.decode("utf-8"))
    except (UnicodeDecodeError, tomllib.TOMLDecodeError) as e:
        raise ValueError(f"{rel}: {e}") from e


def package_field(manifest, key):
    """`package.<key>`, following `{ workspace = true }` to `workspace.package.<key>`; for a virtual
    manifest, `workspace.package.<key>`. None when absent."""
    pkg = manifest.get("package")
    ws = (manifest.get("workspace") or {}).get("package") or {}
    if isinstance(pkg, dict):
        v = pkg.get(key)
        if isinstance(v, dict) and v.get("workspace") is True:
            return ws.get(key)
        return v
    return ws.get(key)


def version_tuple(v):
    m = SEMVER.match(v.strip()) if isinstance(v, str) else None
    return tuple(int(x or 0) for x in m.groups()) if m else None


def has_main(src):
    """A `fn main(` in a regular `.rs` file outside vendored, target, test, bench and example
    directories (the Rust pilot's gate; `cargo build --bins` builds no example), never through a
    link."""
    for r, ds, fs in os.walk(src, followlinks=False):
        ds[:] = [d for d in ds if d not in MAIN_SKIP and not d.startswith(".")
                 and not os.path.islink(os.path.join(r, d))]
        for f in fs:
            p = os.path.join(r, f)
            if not f.endswith(".rs") or not mq.regular(p):
                continue
            try:
                with open(p, errors="replace") as fh:
                    if MAIN_RE.search(fh.read()):
                        return True
            except OSError:
                continue
    return False


def cargo_gates(rule, c, src):
    """The Cargo gates of the screen, in order; (verdict or None, what was recorded)."""
    rec = {}
    try:
        manifest = read_toml(src, "Cargo.toml")
    except ValueError as e:
        return "cargo_toml_invalid", {"why": str(e)[-500:]}
    if manifest is None:
        return "no_root_cargo_toml", rec
    if rule.get("require_cargo_lock") and not mq.regular(os.path.join(src, "Cargo.lock")):
        return "no_cargo_lock", rec
    rv = package_field(manifest, "rust-version")
    if rv is not None:
        rec["rust_version"] = rv
        want, have = version_tuple(rv), version_tuple(rule["rustc_release"])
        if want is None or want > have:
            return "rust_version_unsupported", rec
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


METADATA = ".fb-metadata.json"
# every target in one call: a package reached through a build script's dependency of one target on
# the other's platform is in neither target's own graph
METADATA_SCRIPT = f"""set -eu
cd /src
for t in "$@"; do shift; set -- "$@" --filter-platform "$t"; done
cargo metadata --format-version 1 --offline --locked "$@" > {METADATA}
"""
VENDOR_SCRIPT = """set -eu
cd /src
cargo vendor --locked vendor > /tmp/vendor-config.toml
mkdir -p .cargo
cp /tmp/vendor-config.toml .cargo/config.toml
""" + METADATA_SCRIPT


def triples(rule):
    return [rule["targets"][a] for a in rule["arches"]]


def cargo_cmd(rule, image, src, name, script, label):
    return mq.docker_cmd(rule, image, [f"{src}:/src"],
                         ["env", "CARGO_HOME=/tmp/cargo-home", "CARGO_NET_RETRY=3", "sh", "-c", script,
                          label, *triples(rule)], name)


def vendor_cmd(rule, image, src, name):
    """`docker run` with the network (vendoring), otherwise confined like m2_qualify.docker_cmd."""
    cmd = cargo_cmd(rule, image, src, name, VENDOR_SCRIPT, "vendor")
    i = cmd.index("--network")
    cmd[i + 1] = os.environ.get("FB_VENDOR_NETWORK", "bridge")
    return cmd


def vendor(rule, image, src, deadline):
    """`cargo vendor --locked` and `cargo metadata` for the target triples of the rule, retried with
    backoff. Returns (result or None, record)."""
    rec = {"cargo_config_replaced": []}
    for rel in (".cargo/config", ".cargo/config.toml"):  # the project's own may name a rustc
        p = os.path.join(src, rel)
        if os.path.lexists(p):
            rec["cargo_config_replaced"].append(rel)
            if os.path.isdir(p) and not os.path.islink(p):
                shutil.rmtree(p)
            else:
                os.remove(p)
    pause = float(os.environ.get("FB_RETRY_SLEEP", "15"))
    last = ""
    for i in range(rule["vendor_attempts"]):
        name = f"m2q-{os.getpid()}-vendor-{i}"
        try:
            p = subprocess.run(vendor_cmd(rule, image, src, name), capture_output=True, encoding="utf-8",
                               errors="replace", timeout=deadline.left(rule["budget_s"]["screen"]))
        except subprocess.TimeoutExpired:
            mq.docker_kill(name)
            return "vendor_fetch_failed", {**rec, "why": "vendoring ran past the screen budget"}
        if p.returncode in (125, 126, 127):
            return "docker_error", {**rec, "why": p.stderr[-1500:]}
        if p.returncode == 0:
            rec["vendor_attempts"] = i + 1
            return None, rec
        last = (p.stdout[-500:] + "\n" + p.stderr[-2500:]).strip()
        if not NETWORK.search(last):  # the candidate's: a stale lock, a missing crate, a bad manifest
            return "vendor_failed", {**rec, "vendor_attempts": i + 1, "why": last[-1500:]}
        if i + 1 < rule["vendor_attempts"]:
            deadline.sleep(pause * (2 ** i))
    return "vendor_fetch_failed", {**rec, "vendor_attempts": rule["vendor_attempts"], "why": last[-1500:]}


def compiled(meta):
    """The manifest paths of the packages the builds compile: the workspace members and what they reach
    over normal and build dependencies (`cargo build --bins` compiles no dev-dependency)."""
    nodes = {n["id"]: n["deps"] for n in meta["resolve"]["nodes"]}
    seen, todo = set(), list(meta["workspace_members"])
    while todo:
        i = todo.pop()
        if i not in seen:
            seen.add(i)
            todo += [d["pkg"] for d in nodes[i] if any(k["kind"] in (None, "build") for k in d["dep_kinds"])]
    return {p.get("manifest_path") for p in meta["packages"] if p.get("id") in seen}


def resolved(src):
    """What `cargo metadata` resolved for the rule's targets: (result or None, record, {package: its
    directory name under `vendor/`, or None for the project's own}, the directory names of the crates the
    builds compile). A package whose manifest is outside the tree is refused (`dependency_outside_tree`,
    as rust_prepare refuses it). The metadata file is removed from the tree."""
    try:
        meta = json.loads(mq.read_under(src, METADATA, 256 << 20))
        built = compiled(meta)
    except (OSError, ValueError, KeyError, TypeError):
        return "infrastructure_error", {"why": f"{METADATA}: no metadata"}, {}, set()
    finally:
        if os.path.lexists(os.path.join(src, METADATA)):
            os.remove(os.path.join(src, METADATA))
    packages, outside = {}, set()
    for p in meta.get("packages", []):
        path, name = p.get("manifest_path") or "", f"{p.get('name')}@{p.get('version')}"
        if not path.startswith("/src/"):
            outside.add(name)
            continue
        parts = path[len("/src/"):].split("/")
        packages[path] = parts[1] if parts[0] == "vendor" and len(parts) > 2 else None
    rec = {"resolved_crates": sum(1 for d in packages.values() if d is not None)}
    used = {packages[p] for p in built if p in packages} - {None}
    if outside:
        return "dependency_outside_tree", {**rec, "why": sorted(outside)[:20]}, packages, used
    return None, rec, packages, used


def vendored_crates(src):
    """{directory name: `vendor/<name>`} for every directory `cargo vendor` wrote (one crate each,
    whatever platform it is for), never through a link."""
    root = os.path.join(src, "vendor")
    if not os.path.isdir(root) or os.path.islink(root):
        return {}
    with os.scandir(root) as it:
        return {e.name: f"vendor/{e.name}" for e in sorted(it, key=lambda e: e.name)
                if e.is_dir(follow_symlinks=False)}


def toml_value(v):
    """`v`, a value `tomllib` read, as TOML on one line."""
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, (int, float)):
        return repr(v)
    if isinstance(v, str):
        return json.dumps(v, ensure_ascii=False).replace("\x7f", "\\u007f")
    if isinstance(v, list):
        return "[" + ", ".join(toml_value(x) for x in v) + "]"
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{toml_value(k)} = {toml_value(x)}" for k, x in v.items()) + " }" if v else "{}"
    raise ValueError(f"no TOML for {type(v).__name__}")


# dev-dependencies too: cargo refuses a manifest whose feature names a dependency it does not list
DEP_TABLES = ("dependencies", "build-dependencies", "build_dependencies", "dev-dependencies", "dev_dependencies")
STUB_NOTE = ("# A stub by FreshBench (build/m2_qualify_rust.py leave_out), not the crate: no build of the corpus "
             "compiles it.\n# cargo needs the name, version, features and dependencies of every locked package.\n")
STUB_LIB = 'compile_error!("FreshBench left this crate out: no build of the corpus compiles it");\n'


def leave_out(src, name):
    """Replace the crate directory `vendor/<name>` with a stub of FreshBench's own: what cargo resolves the
    lock file with, no source that compiles, and FreshBench's licence."""
    rel = f"vendor/{name}"
    manifest = read_toml(src, f"{rel}/Cargo.toml")
    if manifest is None:
        raise ValueError(f"{rel}/Cargo.toml: absent")
    checksum = json.loads(mq.read_under(src, f"{rel}/.cargo-checksum.json", 64 << 20))
    keep = {"package": {k: manifest["package"][k] for k in ("name", "version")}}
    keep.update((k, manifest[k]) for k in ("features", *DEP_TABLES) if k in manifest)
    target = {cfg: {k: t[k] for k in DEP_TABLES if k in t} for cfg, t in (manifest.get("target") or {}).items()}
    target = {cfg: t for cfg, t in target.items() if t}
    if target:
        keep["target"] = target
    d = os.path.join(src, "vendor", name)
    text = STUB_NOTE + "".join(f"{k} = {toml_value(v)}\n" for k, v in keep.items())
    shutil.rmtree(d)
    os.makedirs(os.path.join(d, "src"))
    for f, body in (("Cargo.toml", text), ("src/lib.rs", STUB_LIB),
                    (".cargo-checksum.json", json.dumps({"files": {}, "package": checksum.get("package")}))):
        with open(os.path.join(d, f), "x", encoding="utf-8") as fh:
            fh.write(body)
    shutil.copyfile(OUR_LICENSE, os.path.join(d, "LICENSE"))


def leave_out_unused(rule, image, src, packages, used, deadline):
    """A stub for every crate directory the builds compile nothing of (`used`, `resolved`), then the same
    resolution, offline: it must give the same `packages`. Returns (result or None, record)."""
    unused = [n for n in vendored_crates(src) if n not in used]
    rec = {"excluded_crates": unused}
    if not unused:
        return None, rec
    try:
        for n in unused:
            leave_out(src, n)
    except (OSError, ValueError, KeyError, TypeError, AttributeError) as e:
        return "crate_stub_failed", {**rec, "why": f"{n}: {e!r}"[-1500:]}
    name = f"m2q-{os.getpid()}-resolve"
    try:
        p = subprocess.run(cargo_cmd(rule, image, src, name, METADATA_SCRIPT, "resolve"), capture_output=True,
                           encoding="utf-8", errors="replace", timeout=deadline.left(rule["budget_s"]["screen"]))
    except subprocess.TimeoutExpired:
        mq.docker_kill(name)
        return "crate_stub_failed", {**rec, "why": "the second resolution ran past the screen budget"}
    if p.returncode in (125, 126, 127):
        return "docker_error", {**rec, "why": p.stderr[-1500:]}
    if p.returncode:
        return "crate_stub_failed", {**rec, "why": p.stderr[-1500:]}
    res, _, again, _ = resolved(src)
    if res or again != packages:
        return "crate_stub_failed", {**rec, "why": f"resolved differently with the stubs: "
                                                   f"{sorted(set(packages) ^ set(again))[:20]}"}
    return None, rec


# ---- the licence file of the upstream repository (M2-D33) --------------------------------------

UPSTREAM_DIR = "freshbench-upstream-license"
UPSTREAM_MAX_BYTES = 1 << 20  # of one licence file
GITHUB_REPO = re.compile(r"https?://(?:www\.)?github\.com/([\w.-]+)/([\w.-]+?)(?:\.git)?(?:[/#?].*)?", re.A)
PLAIN_NAME = re.compile(r"[\w.+-]+", re.A)
# git's words for a repository or a commit that is not there; every other failure is the network's
GONE = re.compile(r"repository not found|repository '[^']*' not found|not our ref|couldn't find remote ref"
                  r"|could not read username|repository access blocked|does not appear to be a git repository", re.I)


def upstream_source(src, name):
    """Where the registry crate `vendor/<name>` was published from: (owner/repository on GitHub, commit,
    directory in it, whether the publisher's tree was dirty), or None when the crate does not say. A git
    dependency has no registry checksum pinning these files and gives None."""
    rel = f"vendor/{name}"
    try:
        if not json.loads(mq.read_under(src, f"{rel}/.cargo-checksum.json", 64 << 20)).get("package"):
            return None
        info = json.loads(mq.read_under(src, f"{rel}/.cargo_vcs_info.json", 1 << 20))
        sha, sub = info["git"]["sha1"], info.get("path_in_vcs", "")
        dirty = info["git"].get("dirty") is True
        repo = GITHUB_REPO.fullmatch(read_toml(src, f"{rel}/Cargo.toml")["package"]["repository"])
    except (OSError, ValueError, KeyError, TypeError, AttributeError):
        return None
    parts = sub.split("/") if isinstance(sub, str) and sub else []
    if not (repo and isinstance(sha, str) and SHA1.fullmatch(sha) and isinstance(sub, str)):
        return None
    if any(not PLAIN_NAME.fullmatch(p) or p in (".", "..") for p in (*parts, *repo.groups())):
        return None
    return "/".join(repo.groups()), sha, "/".join(parts), dirty


def upstream_git(args, cwd, deadline, tries):
    """A git command that may use the network, retried inside the deadline: its output (bytes), or None
    when what it asks for is not there (`GONE`). Raises RuntimeError when it cannot be had."""
    pause = float(os.environ.get("FB_RETRY_SLEEP", "15"))
    env = dict(os.environ, GIT_LFS_SKIP_SMUDGE="1", GIT_TERMINAL_PROMPT="0")
    last = ""
    for i in range(tries):
        try:
            p = subprocess.run(["git", *mq.git_config(), *args], cwd=cwd, capture_output=True, env=env,
                               timeout=deadline.left(600))
        except subprocess.TimeoutExpired:
            last = f"timeout: git {args[0]}"
        else:
            if p.returncode == 0:
                return p.stdout
            last = p.stderr.decode("utf-8", "replace")[-500:]
            if GONE.search(last):
                return None
        if i + 1 < tries:
            deadline.sleep(pause * (2 ** i))
    raise RuntimeError(last)


def fetch_upstream(repo, sha, dest, deadline, tries):
    """`dest`, a new bare repository with the trees of commit `sha` of `repo` (a file is fetched when it
    is read), or None when the repository or the commit is not there."""
    os.makedirs(dest)
    for args in (["init", "-q", "--bare"], ["remote", "add", "origin", mq.repo_url(repo)],
                 ["config", "remote.origin.promisor", "true"],
                 ["config", "remote.origin.partialclonefilter", "blob:none"]):
        r = mq.git(*args, cwd=dest)
        if r.returncode:
            raise RuntimeError(r.stderr[-500:])
    out = upstream_git(["fetch", "-q", "--depth", "1", "--filter=blob:none", "origin", sha], dest, deadline, tries)
    return None if out is None else dest


def upstream_files(git_dir, sha, sub, deadline, tries):
    """(directory, {name: bytes}): the licence files of the nearest directory, from `sub` up to the root,
    that holds one at `sha` (attribution alone is passed over; links are not files); (None, {}) without one."""
    parts = sub.split("/") if sub else []
    for n in range(len(parts), -1, -1):
        d = "/".join(parts[:n])
        p = mq.git("ls-tree", "-z", f"{sha}:{d}" if d else sha, cwd=git_dir)
        if p.returncode:  # no such directory at this commit
            continue
        blobs = {}
        for entry in filter(None, p.stdout.split("\0")):
            meta, _, name = entry.partition("\t")
            mode, kind, oid = meta.split()
            if (kind == "blob" and mode.startswith("100") and PLAIN_NAME.fullmatch(name)
                    and mq.m2_license.is_license_file(name)):
                blobs[name] = oid
        if not mq.has_license_file(list(blobs)):
            continue
        files = {}
        for name, oid in blobs.items():
            size = upstream_git(["cat-file", "-s", oid], git_dir, deadline, tries)
            if size is not None and int(size) <= UPSTREAM_MAX_BYTES:
                data = upstream_git(["cat-file", "blob", oid], git_dir, deadline, tries)
                if data is not None:
                    files[name] = data
        if mq.has_license_file(list(files)):
            return d, files
    return None, {}


def upstream_licences(rule, src, names, deadline):
    """For each crate of `names` (directories under `vendor/` without a licence file) whose repository has
    one at the publish commit, add it under `vendor/<name>/freshbench-upstream-license/`. Returns (None or
    `upstream_fetch_failed`, why, {name: where its files are from})."""
    found, repos = {}, {}
    tries = rule["vendor_attempts"]
    with tempfile.TemporaryDirectory(dir=os.path.dirname(os.path.abspath(src))) as work:
        for name in names:
            source = upstream_source(src, name)
            if source is None:
                continue
            repo, sha, sub, dirty = source
            try:
                if (repo, sha) not in repos:
                    repos[repo, sha] = fetch_upstream(repo, sha, os.path.join(work, str(len(repos))), deadline, tries)
                if repos[repo, sha] is None:
                    continue
                d, files = upstream_files(repos[repo, sha], sha, sub, deadline, tries)
            except (RuntimeError, subprocess.TimeoutExpired) as e:
                return "upstream_fetch_failed", f"{name}: {repo}@{sha}: {e}"[-500:], {}
            if not files:
                continue
            dest = os.path.join(src, "vendor", name, UPSTREAM_DIR)
            try:
                os.mkdir(dest)
            except FileExistsError:  # the crate's own: nothing of ours goes into it
                continue
            for f, data in files.items():
                with open(os.path.join(dest, f), "xb") as fh:
                    fh.write(data)
            found[name] = {"repository": f"https://github.com/{repo}", "commit": sha, "path": d,
                           "files": sorted(files), **({"dirty": True} if dirty else {})}
    return None, None, found


def dependency_gate(rule, image, src, deadline):
    """`resolved`, the stubs of the crates the builds compile nothing of (`leave_out_unused`), then a
    licence file for every crate directory (`m2_qualify.dependency_licenses`, `within="vendor"`; a stub has
    FreshBench's), from the crate or else from its upstream repository (`upstream_licences`). Returns
    (result or None, record): `dependency_outside_tree`, `crate_stub_failed`, `upstream_fetch_failed`, or
    `dependency_license_missing` with the crates that have none in `why`; the shared step's record is
    `dependency_license_record`."""
    res, rec, packages, used = resolved(src)
    if res:
        return res, rec
    res, out = leave_out_unused(rule, image, src, packages, used, deadline)
    rec.update(out)
    if res:
        return res, rec
    deps = vendored_crates(src)
    res, bad, record = mq.dependency_licenses(rule, src, deps, within="vendor")
    if res:
        failed, why, found = upstream_licences(rule, src, bad, deadline)
        if failed:
            return failed, {**rec, "why": why}
        if found:
            res, bad, record = mq.dependency_licenses(rule, src, deps, within="vendor")
            for name, source in found.items():
                record["dependencies"][name]["upstream"] = source
    rec.update(vendored_crates=len(deps), dependency_license_record=record)
    if res:
        return res, {**rec, "why": bad[:20]}
    return None, rec


# ---- screen -----------------------------------------------------------------------------------

def copy_texts(src, texts, lic_dir):
    """The licence files ship with the corpus (CPP-7), in an artifact decide never reads."""
    for rel in texts:
        dst = os.path.join(lic_dir, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(os.path.join(src, rel), dst, follow_symlinks=False)


def screen(rule, c, lic_dir, work, tree_dir=None):
    """The first failure is the verdict. The cutoffs (none under the open rule), the licence step and
    the budget verdict are the shared screen's (build/m2_qualify.py `screen`); the object format, the
    Cargo gates, the vendoring and the dependency gate are Rust's."""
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
    if not SHA1.fullmatch(c["commit"]):
        # a SHA-256 repository: m2_qualify's fetch and clone and the corpus manifest
        # (`source_commit`, 40 hex digits in rust_prepare) are SHA-1 only. Deterministic, so a final
        # verdict of its own, never an infrastructure retry.
        return {**v, "result": "unsupported_object_format"}
    deadline = mq.Deadline(rule["budget_s"]["screen"])

    def over_budget(stage, e):
        """M2-D23: an open rule's candidate that used up the screen budget gets a verdict."""
        if mq.is_open(rule) and deadline.expired():
            return {**v, "result": "budget_exceeded", "budget": "screen", "stage": stage, "why": str(e)[-500:]}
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
    res, rec = cargo_gates(rule, c, src)
    v.update(rec)
    if res:
        return {**v, "result": res}
    # the project's own licence files; vendor/ is replaced by cargo vendor and checked by the
    # dependency gate
    texts = [t for t in mq.license_texts(src) if not t.startswith("vendor/")]
    v["license_files"] = texts
    copy_texts(src, texts, lic_dir)
    res, _ = mq.project_licences(rule, src, texts)
    if res:
        return {**v, "result": res}
    image = os.environ.get("FB_IMAGE", "")
    if not mq.DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest, not {image!r}")
    if not pull(rule, image):
        return {**v, "result": "docker_error", "why": "image pull failed"}
    committed = os.path.join(src, "vendor")
    if os.path.lexists(committed):  # cargo vendor writes it anew
        v["committed_vendor_replaced"] = True
        if os.path.isdir(committed) and not os.path.islink(committed):
            shutil.rmtree(committed)
        else:
            os.remove(committed)
    res, rec = vendor(rule, image, src, deadline)
    v.update(rec)
    if res:
        return {**v, "result": res}
    res, rec = dependency_gate(rule, image, src, deadline)
    v.update(rec)
    vtexts = [t for t in mq.license_texts(src) if t.startswith("vendor/")]
    v["vendored_license_files"] = len(vtexts)
    copy_texts(src, vtexts, lic_dir)  # the vendored crates' licence texts ship with the corpus too
    if res:
        return {**v, "result": res}
    v["cargo_lock_sha256"] = mq.sha256_file(os.path.join(src, "Cargo.lock"))
    if tree_dir:
        v["tree_sha256"] = mq.pack_tree(src, os.path.join(tree_dir, "src.tar.gz"))
    return {**v, "result": "screened"}


# ---- build ------------------------------------------------------------------------------------

def build_names(rule, arch):
    """rows::build_name: rustc-O0 ... (x86_64), aarch64-rustc-O0 ... (others)."""
    pre = "" if arch == "x86_64" else f"{arch}-"
    return [(f"{pre}{comp}-{cfg}", cfg) for comp in rule["compilers"] for cfg in rule["configs"]]


def run_build(rule, image, src, builds_dir, name, cfg, triple, logs):
    """One `build_rust` in the image, with a fresh `builds_dir/name` of its own as /out and its log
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
                                             ["timeout", str(budget), "env", f"FB_RUST_TARGET={triple}",
                                              "build_rust", "/src", cfg, "/out"], cname),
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


def used(path):
    n = 0
    for r, _, fs in os.walk(path):
        n += sum(os.lstat(os.path.join(r, f)).st_size for f in fs)
    return n


def copy_dir_under(root, rel, dest, limit, max_files, deadline):
    """Copy the regular files of the directory `rel` under `root` (recursively) to `dest`, every
    path component opened without following a link; links, FIFOs and devices are skipped. At most
    `limit` bytes and `max_files` entries. None, or `output_too_large` / `build_timeout`."""
    total, count = 0, 0
    stack = [rel]
    while stack:
        d = stack.pop()
        try:
            dfd = mq.open_under(root, d, mq.DIR_FLAGS)
        except OSError:
            continue
        try:
            with os.scandir(dfd) as it:
                entries = []
                for e in it:
                    entries.append((e.name, e.is_dir(follow_symlinks=False), e.is_file(follow_symlinks=False)))
                    count += 1
                    if count > max_files:
                        return "output_too_large"
        finally:
            os.close(dfd)
        os.makedirs(os.path.join(dest, d), exist_ok=True)
        for n, is_dir, is_file in sorted(entries):
            if time.monotonic() > deadline.end:
                return "build_timeout"
            if is_dir:
                stack.append(f"{d}/{n}")
            elif is_file:
                try:
                    data = mq.read_under(root, f"{d}/{n}", limit - total)
                except mq.TooLarge:
                    return "output_too_large"
                except OSError:
                    continue
                total += len(data)
                with open(os.path.join(dest, d, n), "xb") as f:
                    f.write(data)
    return None


def elf_machine(path):
    try:
        with open(path, "rb") as f:
            h = f.read(20)
        return struct.unpack("<H", h[18:20])[0] if h[:4] == b"\x7fELF" and len(h) == 20 else None
    except OSError:
        return None


def image_problem(bj, snap, arch, triple):
    """Why a successful build is not what the pinned image builds for `arch` (an infrastructure
    failure: the image or the runner, never the candidate), or None."""
    if bj.get("arch") != arch or bj.get("target") != triple:
        return f"build.json is for {bj.get('arch')}/{bj.get('target')}"
    if bj.get("diagnostic_linker") is not False:
        return "not the image's pinned linker"
    for b in bj.get("binaries", []):
        if elf_machine(os.path.join(snap, "bin", b["file"])) != MACHINE[arch]:
            return f"{b['file']}: not an {arch} ELF"
    return None


def eligible(rule, snap, tree):
    """`freshbench pilot count-rust` on one build's snapshot: (eligible source functions, record)."""
    p = subprocess.run([os.environ["FRESHBENCH_BIN"], "pilot", "count-rust", snap, "--tree", tree],
                       capture_output=True, text=True, timeout=rule["budget_s"]["count"])
    if p.returncode:
        raise RuntimeError(f"pilot count-rust {snap}: {p.stderr[-500:]}")
    rec = json.loads(p.stdout)
    return int(rec["eligible_source_functions"]), rec


def build(rule, c, arch, out, work, tree, tree_sha):
    """The builds of one architecture on the screened (vendored) tree."""
    image = os.environ.get("FB_IMAGE", "")
    if not mq.DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest, not {image!r}")
    if arch not in rule["arches"]:
        raise SystemExit(f"{arch} is not an architecture of {rule['corpus']}")
    if not mq.outside(os.environ["FRESHBENCH_BIN"], [out, work]):
        raise SystemExit("freshbench is inside a directory a build container can write")
    triple = rule["targets"][arch]
    v = {**mq.base_record(c), "arch": arch, "image": image, "builds": {}}
    src = os.path.join(work, "src")
    if not tree_sha or not mq.unpack_tree(tree, tree_sha, src):
        return {**v, "result": "tree_missing"}
    bdir, sdir, ldir = (os.path.join(out, n) for n in ("builds", "snap", "logs"))
    os.makedirs(sdir, exist_ok=True)
    limit = rule["max_build_output_bytes"]
    names = build_names(rule, arch)
    for name, cfg in sorted(names, key=lambda n: n[1] != "O0"):  # the O0 gate first
        deadline = mq.Deadline(rule["budget_s"]["build"] + 120)
        status, bj = run_build(rule, image, src, bdir, name, cfg, triple, ldir)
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
        why = mq.snapshot(os.path.join(bdir, name), snap, bj, limit, rule["max_build_output_files"], deadline)
        if not why:
            why = copy_dir_under(os.path.join(bdir, name), "mir", snap, limit - used(snap),
                                 rule["max_build_output_files"], deadline)
        why = why or mq.check_build(bj, snap, rule["require_rela_text"])
        if why:
            return {**v, "result": why, "failed_build": name}
        problem = image_problem(bj, snap, arch, triple)
        if problem:
            return {**v, "result": "image_mismatch", "failed_build": name, "why": problem}
        rec["binaries"] = len(bj["binaries"])
        if cfg == "O0":
            try:
                n, full = eligible(rule, snap, src)
            except (RuntimeError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as e:
                return {**v, "result": "count_failed", "failed_build": name, "why": str(e)[-500:]}
            rec["eligible"] = n
            rec["rows"] = full.get("rows")
            rec["count_stats"] = full.get("stats", {})
            if n < rule["o0_min_eligible_functions"]:
                return {**v, "result": "too_few_functions", "failed_build": name}
    for name, _ in names:
        infra, problems = mq.strip_and_verify(rule, image, os.path.join(sdir, name), os.path.join(work, "strip"))
        if infra:
            return {**v, "result": infra, "failed_build": name}
        if problems:
            return {**v, "result": "strip_failed", "failed_build": name, "why": problems[:10]}
        v["builds"][name]["stripped"] = True
    return {**v, "result": "qualifies"}


# ---- commands ---------------------------------------------------------------------------------

def plan_allowed(rule):
    """A window is planned only under a decided rule: a verdict fixes the rule it was made under."""
    if rule.get("status") != "decided":
        raise SystemExit(f"{rule['corpus']}: the rule is {rule.get('status')!r}, not \"decided\"; "
                         "no qualification window runs under an undecided rule")


def check_rust_rule(rule):
    """The vendored crates' only licence step here is github-osi's (`m2_qualify.dependency_licenses`):
    a rule under another gate is refused before any step, never screened with a gate half applied."""
    mq.require_github_osi(rule, "build/m2_qualify_rust.py")
    return rule


def rule_and_candidates(rule_path, cands_path):
    """m2_qualify's (`check_rule`, `effective_rule`, `load_candidates` with its audit), then
    `check_rust_rule`."""
    rule, cands = mq.rule_and_candidates(rule_path, cands_path)
    return check_rust_rule(rule), cands


def screen_job_seconds(rule):
    """The screen job's worst case: m2_qualify's (the screen budget, checkout and uploads) plus the
    image pull of the vendoring, at most three attempts of `budget_s.pull` with their pauses."""
    return mq.screen_job_seconds(rule) + 3 * (rule["budget_s"]["pull"] + 10)


def build_job_seconds(rule):
    """The build job's worst case: m2_qualify's sum (every build of one arch with its outer 120 s, the
    O0 count, every strip, the pack and the job's overhead, which holds the image pull)."""
    return mq.build_job_seconds(rule)


def main(argv):
    cmd = argv[0]
    work = os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp"
    if cmd in ("stale", "passed"):
        return mq.main(argv)
    if cmd in ("plan", "decide"):
        if cmd == "plan":
            plan_allowed(mq.load(argv[1]))
        check_rust_rule(mq.check_rule(mq.load(argv[1])))
        return mq.main(argv)
    if cmd == "screen":
        (rule, cands), i, out = rule_and_candidates(argv[1], argv[2]), int(argv[3]), argv[4]
        tree_dir = argv[5] if len(argv) > 5 else None
        lic_dir = argv[6] if len(argv) > 6 else os.path.join(out, "license")
        c = mq.candidate(cands, i)
        v = mq.guarded(f"screen-{i}", lambda: screen(rule, c, lic_dir, os.path.join(work, "screen"), tree_dir))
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
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
