#!/usr/bin/env python3
"""Qualification of the candidates of an M2 corpus (docs/rfc-m2-corpus.md, CPP-1 to CPP-7).

The rule is `selection/<corpus>/rule.json`; the ordered, pinned candidates are
`selection/<corpus>/candidates.json` (selection/enumerate_created.py); <candidates> is that file or
its directory (an open rule's snapshot: "The candidate scope of 2026-12-21" below). Steps, each one
job of `.github/workflows/qualify-m2-cpp.yml` (C++) or `qualify-m2-c.yml` (C):

  plan   <rule> <candidates> <count> [--prior q.jsonl]
         the next window: the first <count> candidates, in hash order, without a final verdict.
         Refuses when the prior verdicts already decide the corpus (CPP-1).
  stale  <q.jsonl or -> <runs.json>
         refuses (exit 1) when a finished run left a `qualification` artifact whose run id is in
         no attempt of the committed file: its results were never committed.
  screen <rule> <candidates> <index> <out> <tree-dir> [<licence-dir>]
         no image: the repository's licence (`license_refused`, before anything is fetched), the
         root-commit check (CPP-2), a clone at the pin with submodules, a `main`, and the licence
         files under the gate the rule names (`license_gate`: absent or `cpp7`, CPP-7's fail-closed
         text gate, build/m2_license.py; `github-osi`, which only collects them).
         Writes <out>/screen.json, copies every licence file to <licence-dir> (a separate artifact;
         default <out>/license) and, when the candidate passes, the checked-out tree to
         <tree-dir>/src.tar.gz for the build jobs.
  passed <screen-dir>
         the indexes whose <screen-dir>/screen-<i>/screen.json passed (the build matrix).
  build  <rule> <candidates> <index> <arch> <out> <tree.tar.gz> <screen.json>
         the six builds of one architecture in the pinned image, offline and confined
         (CPP-3, CPP-4 4); the O0 eligibility count with `freshbench pilot count` (CPP-4 5);
         `.rela.text` in every unstripped binary, then the pinned llvm-strip and its verification
         (CPP-6). Writes <out>/verdict.json and keeps the builds under <out>/builds/<build>/.
  decide <rule> <candidates> <verdict-dir> --out <dir> --window <window.json> [--prior q.jsonl]
         reads only <verdict-dir>/screen-<i>/screen.json and <verdict-dir>/build-<i>-<arch>/verdict.json
         of the window's candidates, merges this run's attempts with the committed ones into
         <dir>/qualification.jsonl and decides (<dir>/decision.json): `complete`, `needs_more` (with `next_start`) or
         `exhausted` (with the shortfall).
  smoke  <rule> <project-dir>
         the image check of image-lang.yml: a tiny project through every compiler at O0 on every
         architecture with the same confined `docker run`, `.rela.text` and strip verification.

What a rule may change (each key absent means the C++ behaviour above; m2-c sets them, RFC 6.1):
  license_gate         "cpp7" (CPP-7, m2_license.scan; the default) or "github-osi" (owner,
                       2026-12-22): the licence GitHub detected for the repository, pinned in the
                       snapshot, is one of the rule's OSI ids; NOASSERTION is refused. No licence
                       text is read, so a non-OSI licence on code vendored in the repository or on a
                       dependency is not detected. The licence files are collected, never classified
  require_main         false: no `main` gate (M1 had none; a library's shared objects are binaries)
  main_extensions      the source extensions the `main` gate reads
  count                "pilot" (`freshbench pilot count`, C++) or "prepare" (`freshbench prepare
                       --count-only`, M1's C count, with the screen's submodules and the rule's
                       `exclude_fingerprints` left out)
  relocation_sections  the section every unstripped binary of an arch must carry (.rela.text;
                       ELF32 i686 and armv7 relocate with REL: .rel.text)
  exclude_prebuilt     true: a collected binary whose bytes are an ELF file of the candidate's own
                       source tree is not build output. build_project collects every ELF left in the
                       tree, committed ones included; such a file is dropped from the snapshot
                       before any gate, the count and the strip, and recorded (`prebuilt`)
  require_build_system true: a tree whose root has no file `build_project` builds from (BUILD_FILES, or
                       an executable `configure`) is `no_build_system` in the screen. Without the key
                       every architecture's build job finds that out (`build_failed`)
  c_relocations        true: the wrapper gives C the relocation-truth flags C++ always gets
                       (FB_C_RELOC_TRUTH, build/fbcc.py), so a C program or library of a C++ project
                       carries .rela.text too. Refused when the image's wrapper has no such switch
  infrastructure_retry_after_s  minimum seconds between an infrastructure attempt and the next retry
                       of the same candidate (measured from the attempt's `at` timestamp)
  repository_unavailable  true: when root_fetch fails, ask the GitHub API and record `api_status`;
                       two attempts at least `infrastructure_retry_after_s` apart that both answer
                       404/451 fold into the candidate verdict `repository_unavailable`. Any other
                       API status or error stays `root_fetch_failed` (fail closed)
  submodule_unavailable  true: deterministic submodule failures pinned by the tree (not found,
                       missing commit, dumb-HTTP shallow refusal, refused transport, auth required)
                       are the candidate verdict `submodule_unavailable` with a closed `failure_class`
  submodule_url_rewrite  mapping of SSH URL prefixes to HTTPS targets (e.g. git@github.com: ->
                       https://github.com/) passed via git `-c url.<to>.insteadOf=<from>`
  build_failure_record  when present (D5): on a failed build, write a sanitized copy of build.json
                       (bounded step tails) under <out>/failed/<build>-build.json and record a
                       closed-set `failure_class` in verdict.json / qualification.jsonl (no step
                       tails there)
  status               "proposed": `plan` refuses to open a window (nothing is dispatched before
                       the rule's decisions are taken); `smoke` and the other steps still run

The candidate scope of 2026-12-21 (docs/rfc-m2-corpus.md 8.0, M2-D21 to M2-D23). A rule with
`popularity_strata` (an "open" rule) reads an open snapshot: <candidates> is the snapshot directory
or its `candidates.json` header, read with `selection/enumerate_created.py` `load_open` and refused
unless `audit_open` finds it to be the rule's (`load_candidates`). Then:
  plan/decide          per band (M2-D22): the band's candidates in hash order (`band_index`), only
                       inside its pinned prefix (the rule's `pin_prefix` plus the snapshot's checked
                       `extend` records), the first `share` qualifiers of the band. A band whose
                       candidates all have a verdict and that has fewer qualifiers is short: it is
                       reported (`short_bands`) and never filled from another band unless the
                       rule's recorded `share_amendment` moves its places (m2-c). A band that
                       reaches the end of its prefix stops the corpus (`prefix_exhausted`) until a
                       committed `enumerate_created.py extend` record pins more; nothing extends by
                       itself. The window takes the bands that need more in turn. Every record
                       carries the candidate's `band` and `band_index`.
  screen               no cutoff unless the rule has one (`candidates.created_on_or_after`,
                       `root_commit_on_or_after`); `repo_created_at` and `root_commit_at` are still
                       recorded, and nothing selects on them. A fetch or clone that runs out of the
                       screen budget is the candidate's `budget_exceeded` (M2-D23: a verdict, never a
                       silent drop); one that fails inside it stays an infrastructure failure.
  large_repository_budgets  replaces `budget_s` and the output caps (`effective_rule`, M2-D23); the
                       workflows' `timeout-minutes` hold `screen_job_seconds` and `build_job_seconds`
                       (ci/test_m2_qualify_open.py fails when they drift).
  FB_STEP_TIMEOUT      every container gets the rule's build budget as the limit of one build command
                       (M2-D29); a command cut there is `build_timeout`, and an image whose builder
                       cut one at a limit of its own is refused (`step_cut`).
  github-osi           a rule may not keep M2-D21's `manifest_license` (superseded); a language's
                       fetched dependencies go through `dependency_licenses` (a licence file each).
A rule without `popularity_strata` (m2-cpp r1) plans and decides exactly as before.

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
import datetime, hashlib, json, os, re, shutil, stat, struct, subprocess, sys, tarfile, time, traceback
import urllib.error, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import m2_license  # noqa: E402

DIGEST_IMAGE = re.compile(r"^[a-z0-9.-]+(/[a-z0-9._-]+)+@sha256:[0-9a-f]{64}$")
# results that are not the candidate's: retried, at most max_infrastructure_attempts times
INFRASTRUCTURE = {"root_fetch_failed", "clone_failed", "count_failed", "docker_error", "strip_error",
                  "tree_missing", "infrastructure_error", "unfinished"}
# The exit status of an in-image builder that crashed (build_project.py, build_go.py, build_rust.py):
# our defect, so `infrastructure_error`, never the candidate's `build_failed` (M2-D31).
BUILDER_CRASH = 70
FINAL_INFRA = "infrastructure_failed_twice"
PASS = {"screened", "qualifies"}
# has_main: the C++ pilot's rule (lang_pilot.qualify), on regular files only
MAIN_RE = re.compile(r"\bmain\s*\(", re.M)
MAIN_EXT = (".cc", ".cpp", ".cxx", ".c++")
# what build_project.py detects in the root, `configure` (which must be executable) apart
BUILD_FILES = ("CMakeLists.txt", "meson.build", "configure.ac", "configure.in", "Makefile", "makefile", "GNUmakefile")
MAIN_SKIP = ("vendor", "third_party", "thirdparty", "external", "deps", "test", "tests")


def load(path):
    """A JSON file; a candidate snapshot (a directory, or an open snapshot's header) as
    `load_candidates` reads it, so a language's driver that loads its candidates here reads either."""
    if os.path.isdir(path):
        return load_candidates(path)
    with open(path) as f:
        obj = json.load(f)
    if isinstance(obj, dict) and isinstance(obj.get("files"), dict) and "candidates.jsonl.gz" in obj["files"]:
        return load_candidates(path)
    return obj


# ---- the licence gates ---------------------------------------------------------------------------

GATES = ("cpp7", "github-osi")
UNIDENTIFIED = "NOASSERTION"  # GitHub's `spdx_id` for a licence file it does not identify

# GitHub's licence keys (`license:<key>`, github/choosealicense.com `_licenses/` at 08dc3d0e) whose
# `spdx_id` is OSI-approved in SPDX license-list-data v3.29.0, and `other`, GitHub's key for a licence
# it does not identify. An open rule copies this map into `candidates.licenses`, and its snapshot
# lists `other` repositories too (the snapshots were taken for a gate that read their texts);
# `github-osi` refuses them.
# CC0-1.0, CC-BY-4.0, CC-BY-SA-4.0, BSD-4-Clause, GFDL-1.3, ODbL-1.0, Vim and WTFPL are not OSI.
GITHUB_OSI_LICENSES = {
    "0bsd": "0BSD", "afl-3.0": "AFL-3.0", "agpl-3.0": "AGPL-3.0", "apache-2.0": "Apache-2.0",
    "artistic-2.0": "Artistic-2.0", "blueoak-1.0.0": "BlueOak-1.0.0",
    "bsd-2-clause-patent": "BSD-2-Clause-Patent", "bsd-2-clause": "BSD-2-Clause",
    "bsd-3-clause": "BSD-3-Clause", "bsl-1.0": "BSL-1.0",
    "cecill-2.1": "CECILL-2.1", "cern-ohl-p-2.0": "CERN-OHL-P-2.0", "cern-ohl-s-2.0": "CERN-OHL-S-2.0",
    "cern-ohl-w-2.0": "CERN-OHL-W-2.0", "ecl-2.0": "ECL-2.0", "epl-1.0": "EPL-1.0", "epl-2.0": "EPL-2.0",
    "eupl-1.1": "EUPL-1.1", "eupl-1.2": "EUPL-1.2", "gpl-2.0": "GPL-2.0", "gpl-3.0": "GPL-3.0",
    "isc": "ISC", "lgpl-2.1": "LGPL-2.1", "lgpl-3.0": "LGPL-3.0", "lppl-1.3c": "LPPL-1.3c",
    "mit-0": "MIT-0", "mit": "MIT", "mpl-2.0": "MPL-2.0", "ms-pl": "MS-PL", "ms-rl": "MS-RL",
    "mulanpsl-2.0": "MulanPSL-2.0", "ncsa": "NCSA", "ofl-1.1": "OFL-1.1", "osl-3.0": "OSL-3.0",
    "postgresql": "PostgreSQL", "unlicense": "Unlicense", "upl-1.0": "UPL-1.0", "zlib": "Zlib",
    "other": "NOASSERTION",
}
# GitHub keys that are not OSI-approved, kept so that a test sees the whole key list is decided
GITHUB_NOT_OSI = ("bsd-3-clause-clear", "bsd-4-clause", "cc-by-4.0", "cc-by-sa-4.0", "cc0-1.0",
                  "gfdl-1.3", "odbl-1.0", "vim", "wtfpl")


def license_gate(rule):
    """The licence gate a rule names: `cpp7` (absent: CPP-7, m2-cpp r1) or `github-osi`."""
    g = rule.get("license_gate", "cpp7")
    if g not in GATES:
        raise SystemExit(f"unknown license_gate {g!r}: one of {', '.join(GATES)}")
    return g


def require_github_osi(rule, what):
    """Refuse a rule under another gate where only `github-osi` is implemented (`what`), so that a
    gate is never half applied."""
    if license_gate(rule) != "github-osi":
        raise SystemExit(f"{rule.get('corpus')}: {what} needs license_gate github-osi, not {license_gate(rule)}")


def license_refused(rule, c):
    """The verdict on the licence id pinned in the candidate's snapshot row (GitHub's detection), or
    None when it passes. It must be one of the rule's; under `github-osi` also an OSI id of
    `GITHUB_OSI_LICENSES`, which a licence GitHub did not identify is not. Checked before anything is
    fetched."""
    lic, listed = c["license"], rule["candidates"]["licenses"].values()
    if license_gate(rule) == "cpp7":
        return None if lic in listed else "license_not_permissive"
    known = lic != UNIDENTIFIED and lic in GITHUB_OSI_LICENSES.values()
    return None if known and lic in listed else "license_not_osi"


def has_license_file(texts):
    """Whether one of these licence files (`license_texts`) is more than attribution, by its name
    alone: a NOTICE or COPYRIGHT file is not a licence file."""
    return any(not m2_license.is_attribution(t) for t in texts)


def project_licences(rule, src, texts):
    """The licence-file step of the screen: (result or None when it passes, problems). `cpp7` is CPP-7's
    gate exactly as m2-cpp r1 ran it (`m2_license.scan` with the rule's ten ids, then
    `no_license_text`); `github-osi` asks only that the project has a licence file, for the corpus
    must ship it, and reads none."""
    if license_gate(rule) == "cpp7":
        bad = m2_license.scan(src, texts, set(rule["candidates"]["licenses"].values()))
        if bad:
            return "license_scan_failed", bad
        if not [t for t in texts if m2_license.counts_as_license(src, t)]:
            return "no_license_text", []
        return None, []
    return (None if has_license_file(texts) else "no_license_text"), []


# ---- the candidate scope of 2026-12-21: open rules ------------------------------------------------

MAX_SIZE_KB = 2097152  # M2-D23: 2 GiB
_EN = []


def enumerate_created():
    """selection/enumerate_created.py, loaded once (`load_open`, `audit_open`, `allowed_prefix`)."""
    if not _EN:
        import importlib.util
        path = os.path.join(HERE, "..", "selection", "enumerate_created.py")
        spec = importlib.util.spec_from_file_location("m2_enumerate_created", path)
        m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(m)
        _EN.append(m)
    return _EN[0]


def is_open(rule):
    """A rule of the candidate scope of 2026-12-21: popularity strata, no cutoff (M2-D22)."""
    return "popularity_strata" in rule


def shares(rule):
    """{band: the qualifiers it takes} under an open rule: `popularity_strata.share`, or the
    `share_amendment` that replaces it. An amendment is a top-level key because the snapshot header
    holds a copy of `popularity_strata`, which is never edited."""
    return rule.get("share_amendment", rule["popularity_strata"]["share"])["per_band"]


def check_share_amendment(rule):
    """An amendment gives every band a count and keeps the project target."""
    per = rule["share_amendment"]["per_band"]
    names = [b["name"] for b in rule["popularity_strata"]["bands"]]
    if sorted(per) != sorted(names) or not all(isinstance(n, int) and n >= 0 for n in per.values()):
        raise SystemExit(f"{rule.get('corpus')}: share_amendment.per_band must give every band a count")
    if sum(per.values()) != rule["projects"]:
        raise SystemExit(f"{rule.get('corpus')}: share_amendment does not add up to the project target")


def check_rule(rule):
    """Refuse a rule the driver cannot apply as written: an unknown licence gate; under github-osi,
    M2-D21's manifest licence (superseded: a manifest field is never a licence); an open rule whose
    strata do not check or whose size cap is past M2-D23's."""
    if license_gate(rule) == "github-osi" and "manifest_license" in rule:
        raise SystemExit(f"{rule.get('corpus')}: `manifest_license` is M2-D21's path, superseded on "
                         "2026-12-21; under github-osi the licence GitHub detected decides")
    if is_open(rule):
        enumerate_created().check_strata(rule)
        if "share_amendment" in rule:
            check_share_amendment(rule)
        if not 0 < rule["candidates"]["max_size_kb"] <= MAX_SIZE_KB:
            raise SystemExit(f"max_size_kb {rule['candidates']['max_size_kb']} is past M2-D23's {MAX_SIZE_KB}")
    return rule


def effective_rule(rule):
    """The rule with `large_repository_budgets` (M2-D23) in place of `budget_s` and the build output
    caps; the rule itself when it has none (m2-cpp r1). The large budgets must name exactly the
    rule's budgets: one that only one of them names is refused, never ignored or half applied."""
    big = rule.get("large_repository_budgets")
    if big is None:
        return rule
    if set(big["budget_s"]) != set(rule["budget_s"]):
        raise SystemExit(f"large_repository_budgets.budget_s names {sorted(big['budget_s'])}, budget_s "
                         f"{sorted(rule['budget_s'])}: they must name the same budgets")
    out = dict(rule)
    out["budget_s"] = dict(big["budget_s"])
    for k in ("max_build_output_bytes", "max_build_output_files"):
        out[k] = big[k]
    return out


def screen_job_seconds(rule):
    """The screen job's worst case: the screen budget, then checkout and uploads (600 s)."""
    return rule["budget_s"]["screen"] + 600


def build_job_seconds(rule):
    """The build job's worst case under `rule`'s budgets: every build of one arch with its outer
    120 s, the O0 count of each compiler, every strip, the pack and the job's overhead."""
    b = rule["budget_s"]
    builds = len(rule["compilers"]) * len(rule["configs"])
    return builds * (b["build"] + 120) + len(rule["compilers"]) * b["count"] + builds * b["strip"] \
        + b["pack"] + b["build_job_overhead"]


def load_candidates(path, rule=None):
    """The candidates of a snapshot as {"repos": [...]}: a cutoff rule's `candidates.json` as it is,
    or an open snapshot (a directory or its header) through `load_open`, with each band's pinned
    prefix. With `rule`, the snapshot must be of the rule's kind, and an open one must pass
    `audit_open` (the files, the window, every row, exclusion, extension and count): fail closed."""
    d = path if os.path.isdir(path) else os.path.dirname(os.path.abspath(path))
    header = os.path.join(path, "candidates.json") if os.path.isdir(path) else path
    with open(header) as f:
        obj = json.load(f)
    if not (isinstance(obj.get("files"), dict) and "candidates.jsonl.gz" in obj["files"]):
        if rule is not None and is_open(rule):
            raise SystemExit(f"{header} is not an open snapshot; {rule.get('corpus')} has popularity strata")
        return obj
    en = enumerate_created()
    head, files = en.load_open(d)
    rows = files["candidates.jsonl.gz"]
    for i, r in enumerate(rows):
        if r.get("index") != i:
            raise SystemExit(f"{d}: candidate rows out of order at {i}")
    out = {"repos": rows, "open": head, "dir": d}
    if rule is None:
        return out
    if not is_open(rule):
        raise SystemExit(f"{d} is an open snapshot; {rule.get('corpus')} has no popularity strata")
    bad = en.audit_open(rule, d)
    if bad:
        raise SystemExit(f"{d} is not {rule.get('corpus')}'s snapshot: " + "; ".join(bad[:10]))
    out["prefix"] = en.allowed_prefix(rule, head, rows, bad)
    return out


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


def now_utc():
    """Current UTC time, or FB_NOW when set (for deterministic tests)."""
    pinned = os.environ.get("FB_NOW")
    return utc(pinned) if pinned else datetime.datetime.now(datetime.timezone.utc)


def now_iso():
    return now_utc().strftime("%Y-%m-%dT%H:%M:%SZ")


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

    def expired(self):
        return time.monotonic() >= self.end


# ---- git, confined ----------------------------------------------------------------------------

def git_config(url_rewrites=None):
    """One protocol, no symlinks, no credentials, and no automatic maintenance: `git fetch` starts
    a detached `git maintenance run --auto`, which rewrote .git/modules/*/objects/pack while
    pack_tree read the tree (the m2-cpp audit: two r1 candidates crashed twice on a vanished
    .tmp-*-pack-*.rev). `-c` reaches every git that git starts (submodules included). With
    `url_rewrites` ({from_prefix: to_prefix}), matching submodule URLs are rewritten (D2)."""
    proto = os.environ.get("FB_GIT_PROTOCOL", "https")
    cfg = ["-c", "protocol.allow=never", "-c", f"protocol.{proto}.allow=always",
           "-c", "core.symlinks=false", "-c", "credential.helper=",
           "-c", "maintenance.auto=false", "-c", "gc.auto=0"]
    if url_rewrites:
        git_base = os.environ.get("FB_GIT_BASE", "https://github.com").rstrip("/") + "/"
        for src, dst in sorted(url_rewrites.items()):
            if src == "decision":
                continue
            target = git_base if dst.rstrip("/") == "https://github.com" else dst
            cfg += ["-c", f"url.{target}.insteadOf={src}"]
    return cfg


def git(*args, cwd=None, timeout=600, url_rewrites=None):
    env = dict(os.environ, GIT_LFS_SKIP_SMUDGE="1", GIT_TERMINAL_PROMPT="0")
    # what git prints of a candidate (a path, a message) need not be UTF-8
    return subprocess.run(["git", *git_config(url_rewrites=url_rewrites), *args],
                          cwd=cwd, capture_output=True, encoding="utf-8",
                          errors="replace", timeout=timeout, env=env)


def git_retry(args, cwd, deadline, tries=3, url_rewrites=None):
    """A network git command, retried with backoff inside the deadline. Raises RuntimeError."""
    last = ""
    pause = float(os.environ.get("FB_RETRY_SLEEP", "15"))
    for i in range(tries):
        try:
            r = git(*args, cwd=cwd, timeout=deadline.left(600), url_rewrites=url_rewrites)
            if r.returncode == 0:
                return r
            last = r.stderr[-500:]
        except subprocess.TimeoutExpired:
            last = f"timeout: git {args[0]}"
        if i + 1 < tries:
            deadline.sleep(pause * (2 ** i))
    raise RuntimeError(last)


def repo_api_status(repo):
    """Ask the repository API whether `repo` is definitively unavailable (HTTP 404 or 451).
    Returns (http_status_or_None, unavailable_bool). Fail closed: when FB_GIT_BASE points away
    from github.com and FB_REPO_API_BASE is unset, never call the real api.github.com."""
    api = os.environ.get("FB_REPO_API_BASE")
    if not api:
        git_base = os.environ.get("FB_GIT_BASE", "https://github.com").rstrip("/")
        if git_base != "https://github.com":
            return None, False
        api = "https://api.github.com"
    url = f"{api.rstrip('/')}/repos/{repo}"
    headers = {"User-Agent": "freshbench-m2-qualify", "Accept": "application/vnd.github+json"}
    tok = os.environ.get("FB_REPO_API_TOKEN") or os.environ.get("GH_TOKEN")
    if tok:
        headers["Authorization"] = f"Bearer {tok}"
    req = urllib.request.Request(url, headers=headers, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            return resp.status, False
    except urllib.error.HTTPError as e:
        return e.code, e.code in (404, 451)
    except (urllib.error.URLError, TimeoutError, OSError):
        return None, False


SUBMODULE_FAILURE_PATTERNS = (
    ("not_found", re.compile(r"\brepository\b.{0,80}\bnot found\b|\bdoes not appear to be a git repository\b|\bstatus\s+404\b", re.I)),
    ("commit_missing", re.compile(r"\bnot our ref\b|\breference is not a tree\b|\bneeded a single revision\b|\bcould not access submodule\b", re.I)),
    ("shallow_unsupported", re.compile(r"\bserver does not allow request for unadvertised object\b|\bdumb http transport does not support shallow\b|\bshallow\b.{0,40}\bnot supported\b", re.I)),
    ("transport_refused", re.compile(r"\bprotocol\b.{0,40}\bis not supported\b|\btransport\b.{0,40}\bnot allowed\b", re.I)),
    ("auth_required", re.compile(r"\bauthentication failed\b|\bcould not read username\b|\bterminal prompts disabled\b", re.I)),
)


def classify_submodule_error(msg):
    """Map a submodule-update stderr message to a closed failure class, or None if it may be transient."""
    text = msg or ""
    for cls, pat in SUBMODULE_FAILURE_PATTERNS:
        if pat.search(text):
            return cls
    return None


def repo_url(repo):
    return f"{os.environ.get('FB_GIT_BASE', 'https://github.com').rstrip('/')}/{repo}"


def init_args(pin):
    """`git init` for a repository whose commits are `pin`'s kind: a SHA-256 repository (a 64-digit
    pin) cannot be fetched into a SHA-1 one, and that is no infrastructure failure."""
    return ["init", "-q"] + (["--object-format=sha256"] if len(pin) == 64 else [])


# ---- CPP-2: root commits -------------------------------------------------------------------

def fetch_roots(repo, pin, work, deadline):
    """The root commits reachable from `pin` and each one's committer date, fetching commits only.

    `git fetch --filter=tree:0` needs a promisor remote, so the remote is configured first. If the
    server refuses that filter, `--filter=blob:none` (larger, also no file contents) is the
    fallback the RFC names. Returns (filter used, [(root, committer date ISO)]) or raises."""
    meta = os.path.join(work, "meta")
    shutil.rmtree(meta, ignore_errors=True)
    os.makedirs(meta)
    for args in (init_args(pin), ["remote", "add", "origin", repo_url(repo)],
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


def earliest_root(roots):
    """The earliest root commit date as UTC ISO."""
    return min(utc(d) for _, d in roots).strftime("%Y-%m-%dT%H:%M:%SZ")


def root_verdict(roots, cutoff):
    """(passes, earliest root date as UTC ISO). Every root must be on or after the cutoff."""
    if not roots:
        return False, None
    return all(utc(d) >= utc(cutoff) for _, d in roots), earliest_root(roots)


# ---- clone ------------------------------------------------------------------------------------

def clone_detail(repo, pin, dest, deadline, url_rewrites=None, classify_submodules=False):
    """Clone at the pin with submodules (depth 1, as ci/qualify_arch.sh), git confined to one
    protocol, symlinks checked out as plain files, no LFS.
    Returns (ok, submodules, why, failure_class)."""
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    try:
        r = git(*init_args(pin), cwd=dest, url_rewrites=url_rewrites)
        if r.returncode:
            return False, [], r.stderr[-500:], None
        git_retry(["fetch", "-q", "--depth", "1", repo_url(repo), pin], dest, deadline,
                  url_rewrites=url_rewrites)
        r = git("checkout", "-q", "FETCH_HEAD", cwd=dest, timeout=deadline.left(600),
                url_rewrites=url_rewrites)
        if r.returncode:
            return False, [], f"git checkout: {r.stderr[-500:]}", None
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        return False, [], str(e)[-500:], None
    try:
        git_retry(["submodule", "update", "-q", "--init", "--recursive", "--depth", "1"], dest, deadline,
                  url_rewrites=url_rewrites)
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        why = str(e)[-500:]
        cls = classify_submodule_error(why) if classify_submodules else None
        return False, [], why, cls
    head = git("rev-parse", "HEAD", cwd=dest).stdout.strip()
    if head != pin:
        return False, [], f"HEAD {head} is not the pin", None
    subs = git("config", "--file", ".gitmodules", "--get-regexp", "path", cwd=dest).stdout.split()[1::2]
    return True, subs, None, None


def clone(repo, pin, dest, deadline):
    """Clone at the pin with submodules (depth 1, as ci/qualify_arch.sh), git confined to one
    protocol, symlinks checked out as plain files, no LFS. Returns (ok, submodules, why)."""
    ok, subs, why, _ = clone_detail(repo, pin, dest, deadline)
    return ok, subs, why


def regular(path):
    """A regular file that is not a symlink."""
    try:
        return os.path.isfile(path) and not os.path.islink(path)
    except OSError:
        return False


def has_main(src, exts=MAIN_EXT):
    """The pilot's `main` gate (a C++ source outside vendored and test directories defines main),
    reading regular files only: a dangling or looping symlink is skipped, never followed. `exts` is
    the rule's `main_extensions` when it names them."""
    for r, ds, fs in os.walk(src, followlinks=False):
        ds[:] = [d for d in ds if d not in MAIN_SKIP and not os.path.islink(os.path.join(r, d))]
        for f in fs:
            p = os.path.join(r, f)
            if not f.endswith(tuple(exts)) or not regular(p):
                continue
            try:
                with open(p, errors="replace") as fh:
                    if MAIN_RE.search(fh.read()):
                        return True
            except OSError:
                continue
    return False


def has_build_system(src):
    """Whether build_project finds something to build in the root of `src`. A link counts, wherever it
    leads: only a tree the builder is certain to refuse is refused here."""
    if any(os.path.lexists(os.path.join(src, n)) for n in BUILD_FILES):
        return True
    p = os.path.join(src, "configure")
    return os.path.islink(p) or os.access(p, os.X_OK)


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
    prefix = cands.get("prefix")
    if prefix is not None and ("commit" not in c or c["band_index"] >= prefix[c["band"]]):
        raise SystemExit(f"candidate {index} is outside band {c['band']}'s pinned prefix "
                         f"({prefix[c['band']]}): it is never qualified before an `extend` record pins it")
    return c


def base_record(c):
    """The candidate's identity in every record; its popularity band when the snapshot has bands."""
    rec = {"index": c["index"], "repo": c["full_name"], "hash": c["hash"], "license": c["license"],
           "stars": c["stars"], "repo_created_at": c["created_at"], "commit": c["commit"]}
    if "band" in c:
        rec.update(band=c["band"], band_index=c["band_index"])
    return rec


def screen(rule, c, lic_dir, work, tree_dir=None):
    """CPP-2's root-commit check, then CPP-4 items 1-3 and CPP-7. The first failure is the verdict."""
    v = base_record(c)
    if rule.get("infrastructure_retry_after_s"):
        v["at"] = now_iso()
    cut = rule["candidates"].get("created_on_or_after")  # an open rule has no cutoff (RFC 8.0)
    root_cut = rule.get("root_commit_on_or_after")
    refused = license_refused(rule, c)
    if refused:
        return {**v, "result": refused}
    if not c["commit"]:
        return {**v, "result": "no_head"}
    if cut is not None and utc(c["created_at"]) < utc(cut):
        return {**v, "result": "created_before_cutoff"}
    deadline = Deadline(rule["budget_s"]["screen"])

    def over_budget(stage, e):
        """M2-D23: an open rule's candidate that used up the screen budget gets a verdict."""
        if is_open(rule) and deadline.expired():
            return {**v, "result": "budget_exceeded", "budget": "screen", "stage": stage, "why": str(e)[-500:]}
        return None

    try:
        flt, roots = fetch_roots(c["full_name"], c["commit"], work, deadline)
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        budget = over_budget("root_fetch", e)
        if budget:
            return budget
        if rule.get("repository_unavailable"):
            status, unavailable = repo_api_status(c["full_name"])
            rec = {**v, "result": "root_fetch_failed", "why": str(e)[-500:]}
            if status is not None:
                rec["api_status"] = status
            if unavailable:
                rec["repo_unavailable"] = True
            return rec
        return {**v, "result": "root_fetch_failed", "why": str(e)[-500:]}
    if root_cut is None:  # recorded as metadata, never a gate
        if not roots:
            return {**v, "result": "root_fetch_failed", "why": f"no root commit reachable from {c['commit']}"}
        ok, first = True, earliest_root(roots)
    else:
        ok, first = root_verdict(roots, root_cut)
    v.update(root_commits=[r for r, _ in roots], root_commit_dates=[d for _, d in roots],
             root_commit_at=first, root_fetch_filter=flt)
    if not ok:
        return {**v, "result": "root_commit_before_cutoff"}
    src = os.path.join(work, "src")
    ok, subs, why, sub_cls = clone_detail(
        c["full_name"], c["commit"], src, deadline,
        url_rewrites=rule.get("submodule_url_rewrite"),
        classify_submodules=bool(rule.get("submodule_unavailable")),
    )
    if not ok:
        budget = over_budget("clone", why)
        if budget:
            return budget
        if sub_cls is not None:
            return {**v, "result": "submodule_unavailable", "failure_class": sub_cls, "why": why}
        return {**v, "result": "clone_failed", "why": why}
    v["submodules"] = subs
    if rule.get("require_main", True) and not has_main(src, rule.get("main_extensions", MAIN_EXT)):
        return {**v, "result": "no_main"}
    if rule.get("require_build_system") and not has_build_system(src):
        return {**v, "result": "no_build_system"}
    texts = license_texts(src)
    v["license_files"] = texts
    for rel in texts:  # CPP-7: licence files ship with the corpus
        dst = os.path.join(lic_dir, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(os.path.join(src, rel), dst, follow_symlinks=False)
    result, bad = project_licences(rule, src, texts)
    if result == "license_scan_failed":
        return {**v, "result": result, "why": bad[:20]}
    if result:
        return {**v, "result": result}
    if tree_dir:
        v["tree_sha256"] = pack_tree(src, os.path.join(tree_dir, "src.tar.gz"))
    return {**v, "result": "screened"}


# ---- the fetched dependencies of a language -------------------------------------------------------

def dependency_texts(src, deps, within=None):
    """({dependency: its licence files}, the licence files under `within` that are no dependency's):
    every licence file under a dependency's directory (`deps`: {name: directory relative to `src`}),
    each given to the deepest dependency directory holding it, so a nested module's licence
    (`vendor/m/v2/LICENSE`) is never its parent's."""
    dirs = sorted(((n, d.strip("/")) for n, d in deps.items()), key=lambda x: -len(x[1]))
    out, stray = {n: [] for n in deps}, []
    for rel in license_texts(src):
        for n, d in dirs:
            if rel.startswith(d + "/"):
                out[n].append(rel)
                break
        else:
            if within is not None and rel.startswith(within.strip("/") + "/"):
                stray.append(rel)
    return out, stray


def dependency_licenses(rule, src, deps, within=None):
    """The licence files of a language's fetched dependencies (Go modules, Rust crates, Zig packages,
    Swift packages): each must have one (`has_license_file`; owner, 2026-12-22: a dependency without
    one is discarded, and a manifest's licence field is never accepted in its place). No file is
    read, so a dependency's licence is not known. Returns (result or None when it passes, the
    dependencies without one, record): the result is `dependency_license_missing`. The record has
    each dependency's directory and licence files, which ship with the corpus, and, with `within`
    (the directory the dependencies were fetched into, `vendor`), the licence files there that are
    no listed dependency's (`outside_every_dependency`)."""
    require_github_osi(rule, "dependency_licenses")
    texts, stray = dependency_texts(src, deps, within)
    out = {"dependencies": {n: {"dir": deps[n], "files": texts[n]} for n in sorted(deps)},
           "outside_every_dependency": stray}
    missing = [n for n in sorted(deps) if not has_license_file(texts[n])]
    return ("dependency_license_missing" if missing else None), missing, out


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
    if rule.get("c_relocations"):
        cmd += ["-e", "FB_C_RELOC_TRUTH=1"]
    if is_open(rule):
        cmd += ["-e", f"FB_STEP_TIMEOUT={rule['budget_s']['build']}"]
    for m in mounts:
        cmd += ["-v", m]
    return cmd + [image] + args


def check_wrapper(rule, image):
    """Refuse an image whose wrapper ignores the rule's `c_relocations`: every C link of a candidate
    would fail the relocation gate, and the verdict would blame the candidate."""
    if not rule.get("c_relocations"):
        return
    p = subprocess.run(docker_cmd(rule, image, [], ["fbcc-gcc", "--fb-version"], f"m2q-{os.getpid()}-wrapper"),
                       capture_output=True, text=True, timeout=rule["budget_s"]["build_job_overhead"])
    if p.returncode or "c_reloc_truth=1" not in p.stdout.split():
        raise SystemExit(f"{rule['corpus']} sets c_relocations, but the wrapper of {image} does not have "
                         f"FB_C_RELOC_TRUTH (exit {p.returncode}): {(p.stdout + p.stderr).strip()[-300:]}")


def step_cut(rule, image, bj):
    """Whether the builder cut a command of this build (rc -999), which is a timeout and no failure of
    the candidate's. Refuses an image whose builder cut it at a limit other than the rule's budget:
    the verdict would blame the candidate for the image. A rule without strata keeps its record."""
    steps = bj.get("steps")
    if not is_open(rule) or not isinstance(steps, list) or \
            not any(isinstance(s, dict) and s.get("rc") == -999 for s in steps):
        return False
    if bj.get("step_timeout_s") != rule["budget_s"]["build"]:
        raise SystemExit(f"{rule['corpus']}: the builder of {image} cut a command at its own limit "
                         f"({bj.get('step_timeout_s')}), not at the rule's {rule['budget_s']['build']} s: it does "
                         "not take FB_STEP_TIMEOUT")
    return True


def limit_problem(rule, bj):
    """Why the builder that wrote this record does not take the rule's limit for one command, or None."""
    if not is_open(rule) or bj.get("step_timeout_s") == rule["budget_s"]["build"]:
        return None
    return "build.json has no step_timeout_s of the rule's build budget: the builder does not take FB_STEP_TIMEOUT"


def docker_kill(name):
    subprocess.run([os.environ.get("FB_DOCKER", "docker"), "rm", "-f", name], capture_output=True, timeout=120)


# ---- what the candidate's container wrote ------------------------------------------------------
#
# Every path under a build's /out is the candidate's: a file there may be a symlink, a FIFO, a huge
# file or a directory where a file is expected. The runner never writes into it and never follows a
# link in it: each build gets a fresh directory of its own as /out (no build can reach another's),
# logs are written outside every mount, and what the runner needs (build.json, the binaries, the
# preprocessed TUs) is copied into a runner-only snapshot with O_NOFOLLOW on every path component.
# The count, .rela.text, the strip and the artifact all read the snapshot.

READ_FLAGS = os.O_RDONLY | os.O_NOFOLLOW | getattr(os, "O_NONBLOCK", 0) | getattr(os, "O_CLOEXEC", 0)
DIR_FLAGS = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | getattr(os, "O_CLOEXEC", 0)
RECORD_LIMIT = 64 << 20


def open_under(root, rel, flags=READ_FLAGS):
    """A file descriptor of `rel` under the directory `root`, every component opened without
    following a symlink. Raises OSError for a link, `..`, or (with READ_FLAGS) a non-regular file."""
    parts = [p for p in rel.replace(os.sep, "/").split("/") if p]
    if not parts or any(p in (".", "..") for p in parts):
        raise OSError(f"{rel!r}: not a plain relative path")
    dfd = os.open(root, DIR_FLAGS)
    try:
        for p in parts[:-1]:
            nfd = os.open(p, DIR_FLAGS, dir_fd=dfd)
            os.close(dfd)
            dfd = nfd
        fd = os.open(parts[-1], flags, dir_fd=dfd)
    finally:
        os.close(dfd)
    if flags is READ_FLAGS and not stat.S_ISREG(os.fstat(fd).st_mode):
        os.close(fd)
        raise OSError(f"{rel!r}: not a regular file")
    return fd


class TooLarge(OSError):
    pass


def read_under(root, rel, limit):
    fd = open_under(root, rel)
    try:
        if os.fstat(fd).st_size > limit:
            raise TooLarge(f"{rel!r}: larger than {limit} bytes")
        chunks = []
        while True:
            b = os.read(fd, 1 << 20)
            if not b:
                break
            chunks.append(b)
        return b"".join(chunks)
    finally:
        os.close(fd)


def read_record(path, want, root=None):
    """A JSON file the candidate's container (or a job's artifact) could have written: the value
    if it is a regular file, reached without a symlink, and holds a `want`; else None."""
    root = root or os.path.dirname(path)
    try:
        v = json.loads(read_under(root, os.path.relpath(path, root), RECORD_LIMIT))
    except (OSError, ValueError):
        return None
    return v if isinstance(v, want) else None


def fresh_dir(path):
    """Create `path`, which must not exist; refuse anything but a new directory."""
    os.mkdir(path)
    if not stat.S_ISDIR(os.lstat(path).st_mode):
        raise OSError(f"{path} is not a directory")
    return path


def outside(path, roots):
    """True if `path` (resolved) is under none of `roots` (resolved)."""
    p = os.path.realpath(path)
    return all(not (p == r or p.startswith(r + os.sep)) for r in map(os.path.realpath, roots))


def run_build(rule, image, src, builds_dir, name, comp, cfg, arch, logs=None):
    """One build in the image, with a fresh `builds_dir/name` of its own as /out and its log
    outside every mount. Returns (status, build.json): `ok`, `timeout`, `docker_error`,
    `builder_crash` or `no_record`."""
    os.makedirs(builds_dir, exist_ok=True)
    d = fresh_dir(os.path.join(builds_dir, name))
    logs = logs or os.path.join(os.path.dirname(os.path.abspath(builds_dir)), "logs")
    os.makedirs(logs, exist_ok=True)
    budget = rule["budget_s"]["build"]
    cname = f"m2q-{os.getpid()}-{name}"
    fd = os.open(os.path.join(logs, f"{name}.log"), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644)
    with os.fdopen(fd, "w") as log:
        try:
            p = subprocess.run(docker_cmd(rule, image, [f"{src}:/src:ro", f"{d}:/out"],
                                          ["timeout", str(budget), "build_project", "/src", comp, cfg, "/out", arch],
                                          cname),
                               stdout=log, stderr=subprocess.STDOUT, timeout=budget + 120)
        except subprocess.TimeoutExpired:
            docker_kill(cname)
            return "timeout", None
    bj = read_record(os.path.join(d, "build.json"), dict)
    if bj is not None:
        return ("timeout", None) if step_cut(rule, image, bj) else ("ok", bj)
    if p.returncode == 124:
        return "timeout", None
    if p.returncode in (125, 126, 127):
        return "docker_error", None
    if p.returncode == BUILDER_CRASH:
        return "builder_crash", None
    return "no_record", None


def binary_names(bj):
    """The binaries build.json lists, if every one is a plain file name; else None."""
    bins = bj.get("binaries")
    if not isinstance(bins, list):
        return None
    out = []
    for b in bins:
        f = b.get("file") if isinstance(b, dict) else None
        if not isinstance(f, str) or f in ("", ".", "..") or "/" in f or "\\" in f or "\0" in f:
            return None
        out.append(f)
    return out


def snapshot(build_dir, snap, bj, limit, max_files=1 << 62, deadline=None):
    """Copy what the runner reads of one build into `snap`, a fresh runner-only directory: build.json
    (as parsed), tu_log.jsonl, the listed binaries and the regular files of i/, each read without
    following a link. At most `limit` bytes and `max_files` entries of i/, inside the build's
    `deadline`. Returns None or the candidate's failure (`bad_binary_record`, `output_too_large`,
    `build_timeout`)."""
    fresh_dir(snap)
    os.mkdir(os.path.join(snap, "bin"))
    os.mkdir(os.path.join(snap, "i"))
    total = 0
    end = deadline.end if deadline else float("inf")

    def copy(rel, dest):
        nonlocal total
        if time.monotonic() > end:
            raise subprocess.TimeoutExpired("snapshot", 0)
        data = read_under(build_dir, rel, limit - total)
        total += len(data)
        with open(dest, "xb") as f:
            f.write(data)

    write_json(os.path.join(snap, "build.json"), bj)
    try:
        copy("tu_log.jsonl", os.path.join(snap, "tu_log.jsonl"))
    except TooLarge:
        return "output_too_large"
    except subprocess.TimeoutExpired:
        return "build_timeout"
    except OSError:
        open(os.path.join(snap, "tu_log.jsonl"), "x").close()  # no TU log: no source reference, no row
    names = binary_names(bj)
    if names is None:
        return "bad_binary_record"
    for f in names:
        try:
            copy(f"bin/{f}", os.path.join(snap, "bin", f))
        except TooLarge:
            return "output_too_large"
        except subprocess.TimeoutExpired:
            return "build_timeout"
        except OSError:
            return "bad_binary_record"
    try:
        ifd = open_under(build_dir, "i", DIR_FLAGS)
    except OSError:
        return None
    try:
        entries = []
        with os.scandir(ifd) as it:  # stops at the cap: a directory of millions is never listed whole
            for e in it:
                entries.append(e.name)
                if len(entries) > max_files:
                    return "output_too_large"
                if time.monotonic() > end:
                    return "build_timeout"
    finally:
        os.close(ifd)
    for e in sorted(entries):
        try:
            copy(f"i/{e}", os.path.join(snap, "i", e))
        except TooLarge:
            return "output_too_large"
        except subprocess.TimeoutExpired:
            return "build_timeout"
        except OSError:
            continue  # a link, a directory or a FIFO in i/ is not a TU
    return None


def source_elfs(src):
    """The sha256 of every regular ELF file of the screened tree. No link is followed."""
    out = set()
    for root, _, files in os.walk(src):
        for fn in files:
            try:
                fd = os.open(os.path.join(root, fn), READ_FLAGS)
            except OSError:  # a link
                continue
            with os.fdopen(fd, "rb") as f:
                if stat.S_ISREG(os.fstat(fd).st_mode) and f.read(4) == b"\x7fELF":
                    f.seek(0)
                    out.add(hashlib.file_digest(f, "sha256").hexdigest())
    return out


def drop_prebuilt(bj, snap, known):
    """Take the binaries whose bytes are in `known` (the source tree's own ELF files) out of the
    snapshot: bin/ and build.json, which the count, the strip and the artifact read. The path is not
    compared, so a copy the build installed elsewhere is found too. Returns the build record without
    them; `prebuilt` lists them."""
    keep, pre = [], []
    for b in bj["binaries"]:
        path = os.path.join(snap, "bin", b["file"])
        sha = sha256_file(path)
        if sha in known:
            os.remove(path)
            pre.append({"file": b["file"], "sha256": sha})
        else:
            keep.append(b)
    bj = {**bj, "binaries": keep, "prebuilt": pre}
    write_json(os.path.join(snap, "build.json"), bj)
    return bj


def eligible(rule, snap):
    """`freshbench pilot count` on one build's snapshot: (rows, the whole count record)."""
    p = subprocess.run([os.environ["FRESHBENCH_BIN"], "pilot", "count", snap],
                       capture_output=True, text=True, timeout=rule["budget_s"]["count"])
    if p.returncode:
        raise RuntimeError(f"pilot count {snap}: {p.stderr[-500:]}")
    rec = json.loads(p.stdout)
    return int(rec["rows"]), rec


REPO = os.path.dirname(HERE)


def exclusions(rule, dest):
    """The union of the rule's `exclude_fingerprints` (paths in this repository, e.g. DecBench's
    token fingerprints) as one sorted JSON list at `dest`; None when the rule names none."""
    fps = set()
    for rel in rule.get("exclude_fingerprints", []):
        v = load(os.path.join(REPO, rel))
        if not isinstance(v, list) or not all(isinstance(x, str) for x in v):
            raise RuntimeError(f"{rel} is not a list of fingerprints")
        fps.update(v)
    if not rule.get("exclude_fingerprints"):
        return None
    with open(dest, "w") as f:
        json.dump(sorted(fps), f)
    return dest


def eligible_prepare(rule, snap, comp, cfg, project, submodules, work):
    """M1's O0 count (`ci/qualify_arch.sh`'s precheck), for a rule with `"count": "prepare"`:
    `freshbench prepare --count-only` on one build's snapshot, which is the selection `prepare`
    runs (C's DWARF and TU rules, the candidate's submodules and the rule's fingerprint exclusions
    left out). (eligible, {"stats": ...}). The snapshot is linked in as `<comp>-<cfg>`, the name
    prepare reads; nothing is written beside it."""
    d = os.path.join(work, f"count-{os.path.basename(snap)}")
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(os.path.join(d, "builds"))
    key = f"{comp}-{cfg}"
    os.symlink(os.path.abspath(snap), os.path.join(d, "builds", key))
    cmd = [os.environ["FRESHBENCH_BIN"], "prepare", "--project", project, "--builds", os.path.join(d, "builds"),
           "--out", os.path.join(d, "out"), "--select", str(rule["o0_min_eligible_functions"]),
           "--only", key, "--count-only"]
    if submodules:
        cmd += ["--submodules", ",".join(submodules)]
    exc = exclusions(rule, os.path.join(d, "exclude.json"))
    if exc:
        cmd += ["--exclude", exc]
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=rule["budget_s"]["count"])
    if p.returncode:
        raise RuntimeError(f"prepare --count-only {snap}: {p.stderr[-500:]}")
    rec = (read_record(os.path.join(d, "out", "prepare_summary.json"), dict) or {}).get("builds", {}).get(key)
    if not isinstance(rec, dict) or "error" in rec or not isinstance(rec.get("eligible"), int):
        raise RuntimeError(f"prepare --count-only {snap}: no count for {key}: {rec!r}")
    return rec["eligible"], {"stats": rec.get("stats", {})}


def reloc_section(rule, arch):
    """The section every unstripped binary of `arch` must carry: `.rela.text`, or what the rule's
    `relocation_sections` names (ELF32 i686 and armv7 relocate with REL: `.rel.text`)."""
    names = rule.get("relocation_sections")
    if names is None:
        return ".rela.text"
    if arch not in names:
        raise SystemExit(f"relocation_sections of {rule['corpus']} names no section for {arch}")
    return names[arch]


def check_build(bj, snap, require_rela, section=".rela.text"):
    """None if the build succeeded and left binaries that all carry `section` (.rela.text; the
    rule's `relocation_sections` names the ELF32 targets' .rel.text), else the reason. Reads the
    snapshot."""
    if bj is None or bj.get("success") is not True:
        return "build_failed"
    names = binary_names(bj)
    if names is None:
        return "bad_binary_record"
    if not names:
        return "no_binaries"
    for f in names:
        if not regular(os.path.join(snap, "bin", f)):
            return "bad_binary_record"
    if require_rela:
        for f in names:
            secs = elf_sections(os.path.join(snap, "bin", f))
            if secs is None or section not in secs:
                return "no_rela_text"
    return None


def strip_and_verify(rule, image, snap, work):
    """The pinned llvm-strip on a copy of the snapshot's binaries and its verification
    (fb_postbuild). llvm-strip reads hostile ELFs, so it gets a fresh copy (`work`/strip-<name>) as
    its only writable mount; what comes back is read without following a link, and only regular
    files (`stripped/<binary>`, `postbuild.json`) are repacked into the snapshot.
    Returns (infrastructure failure or None, problems)."""
    name = os.path.basename(snap)
    tmp = os.path.join(work, f"strip-{name}")
    os.makedirs(work, exist_ok=True)
    fresh_dir(tmp)
    os.mkdir(os.path.join(tmp, "bin"))
    names = sorted(os.listdir(os.path.join(snap, "bin")))
    for f in names:
        shutil.copyfile(os.path.join(snap, "bin", f), os.path.join(tmp, "bin", f), follow_symlinks=False)
    cname = f"m2q-{os.getpid()}-strip-{name}"
    try:
        subprocess.run(docker_cmd(rule, image, [f"{tmp}:/out"], ["fb_postbuild", "/out"], cname),
                       capture_output=True, text=True, timeout=rule["budget_s"]["strip"])
    except subprocess.TimeoutExpired:
        docker_kill(cname)
        return "strip_error", []
    rep = read_record(os.path.join(tmp, "postbuild.json"), list)
    if rep is None:
        return "strip_error", []
    os.mkdir(os.path.join(snap, "stripped"))
    for f in names:
        try:
            data = read_under(tmp, f"stripped/{f}", 1 << 34)
        except OSError:
            return None, [f"{f}: no regular stripped file"]
        with open(os.path.join(snap, "stripped", f), "xb") as out:
            out.write(data)
    write_json(os.path.join(snap, "postbuild.json"), rep)
    probs = []
    for e in rep:
        if not isinstance(e, dict):
            probs.append("malformed postbuild entry")
        elif e.get("error") or e.get("problems"):
            probs.append(f"{e.get('file')}: {e.get('error') or '; '.join(map(str, e['problems']))}")
    return None, probs


FAILED_TAIL_LIMIT = 4000
MISSING_DEP_RE = re.compile(
    r"could not find a package configuration file|no package '|dependency\b.{0,40}\bnot found"
    r"|fatal error: [^:\n]+: no such file or directory|cannot find -l\S+|\bfind_package\b",
    re.I,
)
LINK_FAIL_RE = re.compile(
    r"undefined reference to|collect2: error: ld|\bld returned\b|cannot open output file",
    re.I,
)
COMPILE_FAIL_RE = re.compile(r"\berror:|\bfatal error:|compilation terminated", re.I)


def classify_build_failure(status, bj):
    """Map a failed build's status and build.json to a closed failure class (D5)."""
    if status == "timeout":
        return "timeout"
    if status == "builder_crash":
        return "builder_crash"
    if status == "docker_error":
        return "docker_error"
    if status == "no_record" or not isinstance(bj, dict):
        return "no_record"
    steps = [s for s in (bj.get("steps") or []) if isinstance(s, dict) and not s.get("superseded")]
    if not steps:
        return "no_build_system" if bj.get("system") in (None, "none", "") else "build_failed"
    fail = next((s for s in reversed(steps) if s.get("rc") != 0), steps[-1])
    cmd = str(fail.get("cmd") or "").lower()
    tail = str(fail.get("tail") or "")
    if MISSING_DEP_RE.search(tail):
        return "missing_dependency"
    if LINK_FAIL_RE.search(tail):
        return "link_failed"
    if any(tok in cmd for tok in ("cmake -s", "cmake -b", "meson setup", "./configure", "autoreconf", "autogen.sh")):
        if "cmake --build" not in cmd:
            return "configure_failed"
    if COMPILE_FAIL_RE.search(tail):
        return "compile_failed"
    return "build_failed"


def save_failed_build_record(bj, dest, failure_class):
    """Write a runner-sanitized copy of a failed build.json (bounded step tails) for logs.tgz (D5)."""
    if not isinstance(bj, dict):
        return
    steps = []
    for s in (bj.get("steps") or []):
        if not isinstance(s, dict):
            continue
        rec = {k: s[k] for k in ("cmd", "rc", "secs", "superseded") if k in s}
        if "tail" in s:
            rec["tail"] = str(s["tail"])[-FAILED_TAIL_LIMIT:]
        steps.append(rec)
    out = {k: bj[k] for k in ("system", "compiler", "config", "arch", "success", "step_timeout_s") if k in bj}
    out["failure_class"] = failure_class
    out["steps"] = steps
    write_json(dest, out)


def build(rule, c, arch, out, work, tree, tree_sha, submodules=()):
    """CPP-3, CPP-4 items 4-5 and CPP-6 for one architecture, on the screened tree. `submodules`
    (the screen's) are left out of a `"count": "prepare"` count, as M1's prepare left them out."""
    image = os.environ.get("FB_IMAGE", "")
    if not DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest (CPP-5), not {image!r}")
    if arch not in rule["arches"]:
        raise SystemExit(f"{arch} is not an architecture of {rule['corpus']}")
    counter = rule.get("count", "pilot")
    if counter not in ("pilot", "prepare"):
        raise SystemExit(f"unknown count {counter!r}")
    section = reloc_section(rule, arch)
    for tool in (os.environ["FRESHBENCH_BIN"],):  # runner tools live outside every mount
        if not outside(tool, [out, work]):
            raise SystemExit(f"{tool} is inside a directory a build container can write")
    v = {**base_record(c), "arch": arch, "image": image, "builds": {}}
    if rule.get("infrastructure_retry_after_s"):
        v["at"] = now_iso()
    record_failed = bool(rule.get("build_failure_record"))
    src = os.path.join(work, "src")
    if not tree_sha or not unpack_tree(tree, tree_sha, src):
        return {**v, "result": "tree_missing"}
    check_wrapper(rule, image)
    prebuilt = source_elfs(src) if rule.get("exclude_prebuilt") else None
    bdir, sdir, ldir = (os.path.join(out, n) for n in ("builds", "snap", "logs"))
    fdir = os.path.join(out, "failed")
    os.makedirs(sdir, exist_ok=True)
    limit = rule["max_build_output_bytes"]
    names = build_names(rule, arch)
    o0 = [n for n in names if n[2] == "O0"]
    rest = [n for n in names if n[2] != "O0"]
    for name, comp, cfg in o0 + rest:  # the O0 gate first: the cheapest way to fail
        deadline = Deadline(rule["budget_s"]["build"] + 120)  # the build and its snapshot
        status, bj = run_build(rule, image, src, bdir, name, comp, cfg, arch, logs=ldir)
        rec = {"success": bool(bj and bj.get("success") is True), "status": status}
        v["builds"][name] = rec
        if status == "docker_error":
            if record_failed:
                cls = "docker_error"
                rec["failure_class"] = cls
                return {**v, "result": "docker_error", "failed_build": name, "failure_class": cls}
            return {**v, "result": "docker_error", "failed_build": name}
        if status == "timeout":
            if record_failed:
                cls = "timeout"
                rec["failure_class"] = cls
                return {**v, "result": "build_timeout", "failed_build": name, "failure_class": cls}
            return {**v, "result": "build_timeout", "failed_build": name}
        if status == "builder_crash":
            if record_failed:
                cls = "builder_crash"
                rec["failure_class"] = cls
                return {**v, "result": "infrastructure_error", "failed_build": name,
                        "failure_class": cls, "why": "the builder crashed"}
            return {**v, "result": "infrastructure_error", "failed_build": name, "why": "the builder crashed"}
        if bj is None or bj.get("success") is not True:
            if record_failed:
                cls = classify_build_failure(status, bj)
                rec["failure_class"] = cls
                save_failed_build_record(bj, os.path.join(fdir, f"{name}-build.json"), cls)
                return {**v, "result": "build_failed", "failed_build": name, "failure_class": cls}
            return {**v, "result": "build_failed", "failed_build": name}
        snap = os.path.join(sdir, name)
        why = snapshot(os.path.join(bdir, name), snap, bj, limit, rule["max_build_output_files"], deadline)
        if not why and prebuilt is not None:
            bj = drop_prebuilt(bj, snap, prebuilt)
            rec["prebuilt"] = len(bj["prebuilt"])
        why = why or check_build(bj, snap, rule["require_rela_text"], section)
        if why:
            if record_failed:
                cls = "output_limit" if why == "output_too_large" else why
                rec["failure_class"] = cls
                return {**v, "result": why, "failed_build": name, "failure_class": cls}
            return {**v, "result": why, "failed_build": name}
        rec["binaries"] = len(bj["binaries"])
        if cfg == "O0":
            try:
                if counter == "prepare":
                    n, full = eligible_prepare(rule, snap, comp, cfg, c["full_name"].replace("/", "__"),
                                               list(submodules), os.path.join(work, "count"))
                else:
                    n, full = eligible(rule, snap)
            except (RuntimeError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as e:
                return {**v, "result": "count_failed", "failed_build": name, "why": str(e)[-500:]}
            rec["eligible"] = n
            rec["count_stats"] = full.get("stats", {})
            if n < rule["o0_min_eligible_functions"]:
                return {**v, "result": "too_few_functions", "failed_build": name}
    for name, _, _ in names:
        infra, problems = strip_and_verify(rule, image, os.path.join(sdir, name), os.path.join(work, "strip"))
        if infra:
            return {**v, "result": infra, "failed_build": name}
        if problems:
            return {**v, "result": "strip_failed", "failed_build": name, "why": problems[:10]}
        v["builds"][name]["stripped"] = True
    return {**v, "result": "qualifies"}


def smoke(rule, project):
    """Every compiler at O0 on every architecture of a tiny project, with the qualification's own
    docker invocation, snapshot and strip; a list of problems ([] passes)."""
    image = os.environ.get("FB_IMAGE", "")
    out = os.path.join(os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp", "smoke")
    shutil.rmtree(out, ignore_errors=True)
    bdir, sdir = os.path.join(out, "builds"), os.path.join(out, "snap")
    os.makedirs(sdir)
    check_wrapper(rule, image)
    probs = []
    for arch in rule["arches"]:
        for name, comp, cfg in build_names(rule, arch):
            if cfg != "O0":
                continue
            status, bj = run_build(rule, image, os.path.abspath(project), bdir, name, comp, cfg, arch)
            snap = os.path.join(sdir, name)
            why = status if status != "ok" else (limit_problem(rule, bj)
                                                 or snapshot(os.path.join(bdir, name), snap, bj, rule["max_build_output_bytes"],
                                                             rule["max_build_output_files"])
                                                 or check_build(bj, snap, True, reloc_section(rule, arch)))
            if not why:
                infra, p = strip_and_verify(rule, image, snap, os.path.join(out, "strip"))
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
    if rec.get("repo") != c["full_name"] or rec.get("commit") != c.get("commit"):
        raise SystemExit(f"{what}: index {i} names {rec.get('repo')}@{rec.get('commit')}, "
                         f"the candidate is {c['full_name']}@{c.get('commit')}")
    if "band" in c and (rec.get("band"), rec.get("band_index")) != (c["band"], c["band_index"]):
        raise SystemExit(f"{what}: index {i} is in band {rec.get('band')}[{rec.get('band_index')}], "
                         f"the candidate in {c['band']}[{c['band_index']}]")


def attempt_of(rule, cands, index, screen_rec, arch_recs, run):
    """This run's attempt at one candidate of the window, from what its jobs left."""
    if screen_rec is None:
        return {**run, "result": "unfinished", "kind": "infrastructure", "stage": "screen"}, None
    a = {**run, "result": screen_rec["result"], "kind": kind(screen_rec["result"]), "stage": "screen"}
    if "at" in screen_rec:
        a["at"] = screen_rec["at"]
    if screen_rec["result"] != "screened":
        if "budget" in screen_rec:  # M2-D23: which budget ran out, and in which screen step
            a.update(budget=screen_rec["budget"], budget_stage=screen_rec["stage"])
        for k in ("api_status", "repo_unavailable", "failure_class"):
            if k in screen_rec:
                a[k] = screen_rec[k]
        return a, screen_rec
    arches, cand_fail, infra = {}, None, None
    for arch in rule["arches"]:
        b = arch_recs.get(arch)
        r = b["result"] if b else "unfinished"
        arches[arch] = {k: b[k] for k in ("result", "builds", "failed_build", "failure_class", "why", "image")
                        if b and k in b} if b else {"result": "unfinished"}
        k = kind(r)
        if k == "candidate" and not cand_fail:
            cand_fail = (arch, r, b.get("failure_class") if b else None)
        elif k == "infrastructure" and not infra:
            infra = (arch, r, b.get("failure_class") if b else None)
    a["stage"] = "build"
    a["arches"] = arches
    if cand_fail:  # one architecture failing a gate decides, whatever the other did
        a.update(result=cand_fail[1], kind="candidate", failed_arch=cand_fail[0])
        if cand_fail[2] is not None:
            a["failure_class"] = cand_fail[2]
    elif infra:
        a.update(result=infra[1], kind="infrastructure", failed_arch=infra[0])
        if infra[2] is not None:
            a["failure_class"] = infra[2]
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
                  "license_files", "dependency_license_record", "excluded_crates", "api_status",
                  "failure_class", "why", "tree_sha256"):
            if k in screen_rec:
                rec[k] = screen_rec[k]
    if "failure_class" in attempt:
        rec["failure_class"] = attempt["failure_class"]
    infra = sum(1 for a in rec["attempts"] if a["kind"] == "infrastructure")
    retry_after = rule.get("infrastructure_retry_after_s") or 0
    if attempt["kind"] != "infrastructure":
        rec.update(result=attempt["result"], final=True)
    elif (rule.get("repository_unavailable")
          and attempt.get("result") == "root_fetch_failed"
          and attempt.get("api_status") in (404, 451)
          and len(rec["attempts"]) >= 2
          and any(prev.get("api_status") in (404, 451)
                  and prev.get("at") and attempt.get("at")
                  and (utc(attempt["at"]) - utc(prev["at"])).total_seconds() >= retry_after
                  for prev in rec["attempts"][:-1])):
        rec.update(result="repository_unavailable", final=True)
    elif infra >= rule["max_infrastructure_attempts"]:
        rec.update(result=FINAL_INFRA, final=True)
    else:
        rec.update(result=None, final=False)
    return rec


def decide(rule, cands, verdicts):
    """CPP-1: walk the candidates in hash order and take the first `projects` qualifiers.
    Only final verdicts count; a candidate without one stops the walk. An open rule's walk is per
    popularity band (`decide_bands`)."""
    if is_open(rule):
        return decide_bands(rule, cands, verdicts)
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


def band_rows(rule, cands):
    """{band: its candidates in hash order (band_index 0, 1, ...)}, in the rule's band order."""
    out = {b["name"]: [] for b in rule["popularity_strata"]["bands"]}
    for r in cands["repos"]:
        out[r["band"]].append(r)
    for name, rows in out.items():
        if [r["band_index"] for r in rows] != list(range(len(rows))):
            raise SystemExit(f"band {name}: band indexes are not 0..{len(rows) - 1} in hash order")
    return out


def decide_bands(rule, cands, verdicts):
    """M2-D22: each band of the rule walked on its own, in hash order, inside its pinned prefix,
    taking the band's share (`shares`). Per band: `complete` (its share), `needs_more` (`next_start`, a band
    index, and `next_index`), `prefix_exhausted` (the pinned prefix ran out first: the corpus stops
    there until a committed `extend` record pins more) or `exhausted` (every candidate of the band
    has a verdict: a short band). The corpus is `needs_more` while a band is, then
    `prefix_exhausted`, `complete` when every band is, else `exhausted`. A short band's places are
    never given to another band: a band's qualifiers past its share do not count."""
    if "prefix" not in cands:
        raise SystemExit("an open rule decides on an audited open snapshot (load_candidates with the rule)")
    share = shares(rule)
    bands, got_all = {}, []
    for name, rows in band_rows(rule, cands).items():
        want, pre, got, state, info, results = share[name], cands["prefix"][name], [], None, {}, {}
        for r in rows:
            v = verdicts.get(r["index"])
            if v:
                key = v["result"] if v.get("final") else "pending_retry"
                results[key] = results.get(key, 0) + 1
        if want == 0:
            state = "complete"
        for r in rows:
            if state:
                break
            if r["band_index"] >= pre:
                state = "prefix_exhausted"
                break
            v = verdicts.get(r["index"])
            if not v or not v.get("final"):
                state, info = "needs_more", {"next_start": r["band_index"], "next_index": r["index"]}
                break
            if v["result"] == "qualifies":
                got.append({"index": r["index"], "repo": v["repo"], "commit": v["commit"], "band": name})
                if len(got) == want:
                    state, info = "complete", {"last_index": r["index"], "last_band_index": r["band_index"]}
        state = state or "exhausted"
        b = {"state": state, "share": want, "qualifiers": len(got), "prefix": pre, "candidates": len(rows),
             "results": dict(sorted(results.items())), **info}
        if state in ("exhausted", "prefix_exhausted"):
            b["shortfall"] = want - len(got)
        bands[name] = b
        got_all += got
    states = [b["state"] for b in bands.values()]
    if "needs_more" in states:
        state = "needs_more"
    elif "prefix_exhausted" in states:
        state = "prefix_exhausted"
    elif all(s == "complete" for s in states):
        state = "complete"
    else:
        state = "exhausted"
    d = {"state": state, "want": rule["projects"], "qualifiers": sorted(got_all, key=lambda q: q["index"]),
         "bands": bands}
    short = {n: b["shortfall"] for n, b in bands.items() if b.get("shortfall")}
    if short:
        d["short_bands"] = short
    if state in ("exhausted", "prefix_exhausted"):
        d["shortfall"] = sum(short.values())
    return d


def retry_due(rule, verdict, now):
    """True when `verdict` is eligible for a window under `rule['infrastructure_retry_after_s']` (D2)."""
    interval = rule.get("infrastructure_retry_after_s") if rule else None
    if not interval or not verdict or now is None:
        return True
    attempts = verdict.get("attempts") or []
    if not attempts:
        return True
    last = attempts[-1]
    at = last.get("at")
    if not at:
        return True
    return (now - utc(at)).total_seconds() >= interval


def window(cands, verdicts, count, decision, rule=None, now=None):
    """The next `count` candidates without a final verdict, in hash order, from the decision's start.
    Under popularity bands: each band that needs more, from its `next_start` to the end of its
    pinned prefix, the bands taking one candidate each in turn (the rule's band order). Candidates
    waiting out `rule['infrastructure_retry_after_s']` after an infrastructure attempt are skipped until due."""
    if decision["state"] != "needs_more":
        return []
    eligible = lambda i: (not verdicts.get(i, {}).get("final")
                          and retry_due(rule, verdicts.get(i), now))
    if "bands" not in decision:
        return [r["index"] for r in cands["repos"][decision["next_start"]:]
                if eligible(r["index"])][:count]
    queues = []
    for name, b in decision["bands"].items():
        if b["state"] != "needs_more":
            continue
        queues.append([r["index"] for r in cands["repos"]
                       if r["band"] == name and b["next_start"] <= r["band_index"] < b["prefix"]
                       and eligible(r["index"])])
    out = []
    while len(out) < count and any(queues):
        for q in queues:
            if q and len(out) < count:
                out.append(q.pop(0))
    return out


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


def identity_problem(rec, cands, index, run_id, arch=None):
    """Why a record of this run is not the one its fixed path promises, or None."""
    c = cands["repos"][index]
    if rec.get("index") != index or rec.get("repo") != c["full_name"] or rec.get("commit") != c.get("commit"):
        return f"names {rec.get('repo')}@{rec.get('commit')} at {rec.get('index')}"
    if "band" in c and (rec.get("band"), rec.get("band_index")) != (c["band"], c["band_index"]):
        return f"is in band {rec.get('band')}[{rec.get('band_index')}]"
    if str((rec.get("run") or {}).get("run_id")) != str(run_id):
        return f"is from run {rec.get('run')}"
    if arch is not None and rec.get("arch") != arch:
        return f"is for {rec.get('arch')}"
    if not isinstance(rec.get("result"), str):
        return "has no result"
    return None


def job_record(vdir, rel, cands, index, run_id, arch=None):
    """The record a job of this run left at its fixed path (`screen-<i>/screen.json`,
    `build-<i>-<arch>/verdict.json`); None when it is absent. A record that cannot be read or is not
    the one its path promises is an infrastructure_error attempt, never a crash and never trusted."""
    path = os.path.join(vdir, rel)
    if not os.path.lexists(path):
        return None
    rec = read_record(path, dict, root=vdir)
    why = "unreadable" if rec is None else identity_problem(rec, cands, index, run_id, arch)
    if why:
        return {**base_record(cands["repos"][index]), "arch": arch, "result": "infrastructure_error",
                "why": f"{rel} {why}", "run": {"run_id": str(run_id)}}
    return rec


def decide_run(rule, cands, vdir, window_idx, prior, run_id):
    """Fold this run's jobs' records into the prior verdicts. Returns (all, decision). Only the
    fixed paths of the window's candidates are read; nothing else in `vdir` is looked at."""
    screens, builds = {}, {}
    for i in sorted(window_idx):
        s = job_record(vdir, f"screen-{i}/screen.json", cands, i, run_id)
        if s is not None:
            screens[i] = s
        for arch in rule["arches"]:
            b = job_record(vdir, f"build-{i}-{arch}/verdict.json", cands, i, run_id, arch)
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


def rule_and_candidates(rule_path, cands_path):
    """The rule (checked, with its effective budgets) and its candidates (`load_candidates`)."""
    rule = effective_rule(check_rule(load(rule_path)))
    return rule, load_candidates(cands_path, rule)


def window_entry(cands, i):
    c = cands["repos"][i]
    return {"index": i, "repo": c["full_name"], **({"band": c["band"]} if "band" in c else {})}


def main(argv):
    cmd = argv[0]
    work = os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp"
    if cmd == "plan":
        rule, count = load(argv[1]), int(argv[3])
        if rule.get("status") == "proposed":
            raise SystemExit(f"{argv[1]} is proposed, not decided: no window is opened")
        rule, cands = rule_and_candidates(argv[1], argv[2])
        prior = prior_verdicts(opts_of(argv[4:]).get("--prior"), cands)
        d = decide(rule, cands, prior)
        idx = window(cands, prior, count, d, rule=rule, now=now_utc())
        if not idx:
            hint = ("; a band ran out of its pinned prefix: only a committed `selection/enumerate_created.py "
                    "extend` record pins more" if d["state"] == "prefix_exhausted"
                    else "; pending candidates are waiting out infrastructure_retry_after_s"
                    if d["state"] == "needs_more" and rule.get("infrastructure_retry_after_s") else "")
            raise SystemExit(f"nothing to qualify: {json.dumps({k: d[k] for k in d if k != 'qualifiers'})}{hint}")
        print(json.dumps([window_entry(cands, i) for i in idx]))
    elif cmd == "stale":
        bad = stale(argv[1], load(argv[2]))
        if bad:
            raise SystemExit("runs whose qualification was never committed (commit their "
                             f"qualification.jsonl first): {[r['id'] for r in bad]}")
    elif cmd == "passed":  # passed <dir>: only <dir>/screen-<i>/screen.json is read
        idx = []
        for e in sorted(os.listdir(argv[1])):
            m = re.fullmatch(r"screen-([0-9]+)", e)
            if not m:
                continue
            rec = read_record(os.path.join(argv[1], e, "screen.json"), dict, root=argv[1]) or {}
            if rec.get("index") == int(m.group(1)) and rec.get("result") == "screened" and rec.get("tree_sha256"):
                idx.append(rec["index"])
        print(json.dumps(sorted(idx)))
    elif cmd == "screen":
        (rule, cands), i, out = rule_and_candidates(argv[1], argv[2]), int(argv[3]), argv[4]
        tree_dir = argv[5] if len(argv) > 5 else None
        lic_dir = argv[6] if len(argv) > 6 else os.path.join(out, "license")
        c = candidate(cands, i)
        v = guarded(f"screen-{i}", lambda: screen(rule, c, lic_dir, os.path.join(work, "screen"), tree_dir))
        v = {**base_record(c), **v}
        write_json(os.path.join(out, "screen.json"), v)
        print(json.dumps({"index": i, "result": v["result"]}))
    elif cmd == "build":
        (rule, cands), i, arch, out = rule_and_candidates(argv[1], argv[2]), int(argv[3]), argv[4], argv[5]
        tree, screen_json = argv[6], argv[7]
        c = candidate(cands, i)
        s = read_record(screen_json, dict) or {}
        v = guarded(f"build-{i}-{arch}", lambda: build(rule, c, arch, out, os.path.join(work, "build"),
                                                        tree, s.get("tree_sha256"), s.get("submodules") or []))
        v = {**base_record(c), "arch": arch, **v}
        write_json(os.path.join(out, "verdict.json"), v)
        print(json.dumps({"index": i, "arch": arch, "result": v["result"]}))
    elif cmd == "decide":
        (rule, cands), vdir = rule_and_candidates(argv[1], argv[2]), argv[3]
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
        probs = smoke(effective_rule(check_rule(load(argv[1]))), argv[2])
        for p in probs:
            print(p)
        if probs:
            raise SystemExit(1)
        print("smoke: every O0 build passed")
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
