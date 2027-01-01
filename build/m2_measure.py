#!/usr/bin/env python3
"""The large-repository budget measurement of the M2 rules (docs/rfc-m2-corpus.md M2-D23: budgets and
output caps "are set per language from one measured build of a candidate in the top size band, before
the rule is fixed. Budgets bound runner time only and never enter a score").

Not a qualification. Nothing here plans a window, decides, or writes or reads `qualification.jsonl`;
a rule need not be decided. Each language's own driver (build/m2_qualify.py for C and C++,
m2_qualify_go.py, m2_qualify_rust.py, m2_zig_qualify.py, m2_swift.py) runs its own `screen` and
`build` commands in this process, unchanged, with the same confined `docker run` and the same pinned
image as its qualify-m2-<lang> workflow. Two things differ, both only for the duration of the run:
  * timers wrap the driver's steps (`steps`), so each fetch, clone, gate, build (compiler x config x
    arch), count, snapshot and strip is recorded with its wall seconds and, where it writes files, the
    bytes and files it left; a thread samples the disk;
  * `m2_qualify.effective_rule` returns the rule with every budget raised to a hosted job's limit and
    the output caps raised (`raise_budgets`), so a slow step is measured rather than cut. The workflow's
    step timeouts end a run that would pass the job's 6 hours; a step it cut is a lower bound.
A verdict in a measurement is what the driver returned under the raised budgets: never qualification
evidence.

Targets (`largest`), mechanical, never hand-picked: per language, the `--tries` candidates with the
largest `size_kb` of the committed open snapshot, among the rows inside each band's pinned prefix
(the rule's `pin_prefix` plus the snapshot's checked `extend` records, `m2_qualify.load_candidates`)
that carry a commit; ties by the selection hash, ascending. All of them are screened, and the first
`--top` in that order that pass are built (`gather`): qualification builds only what passes the
screen, so the budgets must hold for the largest of those. `--order selection` takes instead the
first `--tries` candidates of the rule's first qualification window (`m2_qualify.window`: hash order,
the bands in turn): it shows what a qualification will meet, and its maxima never lower a budget.

Commands (each one step of .github/workflows/measure-m2-budgets.yml):
  plan    <language|all> [--top N] [--tries M] [--order size|selection] [--pins ci/pins.env]
          [--out plan.json] [--summary file.md]
          the targets, rule, images and runners of each language; a language whose image is not pinned
          by digest in ci/pins.env is refused (alone: the command fails; under `all`: reported)
  screen  <lang> <index> <dir>          the driver's screen; <dir>/measurement.json, screen/, tree/
  build   <lang> <index> <arch> <dir> <tree.tar.gz> <screen.json>
                                        the driver's build of one arch; <dir>/measurement.json, q/
  pack    <dir>                         the qualify workflows' pack of <dir>/q/snap, timed, then deleted
  finish  <dir> --t0 <epoch> [--image-step-s N] [--lang L --kind K --index I [--arch A]]
                                        the job's elapsed time and its overhead
  gather  <pieces-dir> <plan.json>      the build matrix: the first `top` screened targets (the
                                        driver's `passed`) in size order, on every arch of the rule
  summary <pieces-dir> <plan.json> <builds.json> <out-dir>
                                        per language: the maximum per step, the implied budgets
                                        (1.5 x, rounded up to 300 s), whether the jobs fit 6 hours;
                                        <out-dir>/budget-measurement-<lang>.json and Markdown on stdout
Every command refuses to start while FRESHBENCH_SENTRY, FISSION_SENTRY or SENTRY_DSN is set.
"""
import contextlib, functools, importlib, inspect, io, json, math, os, re, shutil, signal, subprocess, sys
import tempfile, threading, time, traceback

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import m2_qualify as mq  # noqa: E402

SCHEMA = "m2-budget-measurement/1"
NOTE = ("a budget measurement under raised budgets (M2-D23), not a qualification: its verdict is never "
        "qualification evidence and nothing here enters qualification.jsonl")
HOSTED_JOB_LIMIT_S = 6 * 3600
RAISED_OUTPUT_BYTES = 1 << 40  # the runner's disk is the bound: the caps are measured, not applied
RAISED_OUTPUT_FILES = 1 << 30
RAISED = ("budget_s", "max_build_output_bytes", "max_build_output_files")
MARGIN, ROUND_S = 1.5, 300
GIB = 1 << 30
MAX_TOP, MAX_TRIES = 64, 200  # per language; one run also holds at most MAX_JOBS screens and as many builds
MAX_JOBS = 256  # GitHub's limit for one matrix
SELECTION = ("the {tries} candidate(s) with the largest `size_kb` pinned in the committed open snapshot, among "
             "the rows inside each band's pinned prefix (the rule's pin_prefix plus the snapshot's checked "
             "extend records) that carry a commit, ties by the selection hash, ascending, are screened; the "
             "first {top} in that order that pass are built")
IN_ORDER = ("the first {tries} candidate(s) of the rule's first qualification window (hash order inside each band's "
            "pinned prefix, the bands taking one candidate each in turn) are screened; the first {top} in that "
            "order that pass are built")
ORDERS = {"size": SELECTION, "selection": IN_ORDER}
ORDER_NOTE = ("The targets are in selection order, not the largest: a maximum here can raise a budget and must never "
              "lower a budget.")
MARGIN_TEXT = f"implied budget = max(300 s, measured maximum x {MARGIN}, rounded up to a multiple of {ROUND_S} s)"
TELEMETRY = ("FRESHBENCH_SENTRY", "FISSION_SENTRY", "SENTRY_DSN")
LOG_TAIL = 4000  # characters kept of a failed build's log: the qualify workflows keep the whole log, a measurement none
PACK_TIMEOUT_S = 1080  # inside the workflow's 20-minute pack step

# the image of each language, read from ci/pins.env as its qualify-m2-<lang> workflow reads it
IMAGE_RE = {
    "BUILD_IMAGE_LANG": (r"ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}", "image-lang.yml"),
    "BUILD_IMAGE_CPP_R2": (r"ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}", "image-lang.yml"),
    "BUILD_IMAGE_M2C": (r"ghcr\.io/fission-systems/freshbench-build-c@sha256:[0-9a-f]{64}", "image-c.yml"),
    "BUILD_IMAGE_GO": (r"ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}", "image-lang.yml"),
    "BUILD_IMAGE_RUST": (r"ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}", "image-lang.yml"),
    "BUILD_IMAGE_ZIG": (r"ghcr\.io/fission-systems/freshbench-build-lang@sha256:[0-9a-f]{64}", "image-lang.yml"),
    "BUILD_IMAGE_SWIFT_X86_64": (r"ghcr\.io/fission-systems/freshbench-build-swift@sha256:[0-9a-f]{64}", "image-swift.yml"),
    "BUILD_IMAGE_SWIFT_AARCH64": (r"ghcr\.io/fission-systems/freshbench-build-swift@sha256:[0-9a-f]{64}", "image-swift.yml"),
}

# workflow: the qualify-m2-<workflow>.yml whose driver, image and steps this language reuses
LANGUAGES = {
    "c": {"corpus": "m2-c", "workflow": "c", "driver": "m2_qualify", "image": {"*": "BUILD_IMAGE_M2C"},
          "freshbench": True, "screen_image": False, "toolchain": False},
    "cpp-r2": {"corpus": "m2-cpp-r2", "workflow": "cpp-r2", "driver": "m2_qualify", "image": {"*": "BUILD_IMAGE_CPP_R2"},
               "freshbench": True, "screen_image": False, "toolchain": False},
    "go": {"corpus": "m2-go", "workflow": "go", "driver": "m2_qualify_go", "image": {"*": "BUILD_IMAGE_GO"},
           "freshbench": True, "screen_image": True, "toolchain": False},
    "rust": {"corpus": "m2-rust", "workflow": "rust", "driver": "m2_qualify_rust", "image": {"*": "BUILD_IMAGE_RUST"},
             "freshbench": True, "screen_image": True, "toolchain": False},
    "zig": {"corpus": "m2-zig", "workflow": "zig", "driver": "m2_zig_qualify", "image": {"*": "BUILD_IMAGE_ZIG"},
            "freshbench": False, "screen_image": False, "toolchain": True},
    "swift": {"corpus": "m2-swift", "workflow": "swift", "driver": "m2_swift",
              "image": {"x86_64": "BUILD_IMAGE_SWIFT_X86_64", "aarch64": "BUILD_IMAGE_SWIFT_AARCH64"},
              "freshbench": False, "screen_image": False, "toolchain": False},
}
for _lang, _spec in LANGUAGES.items():
    _spec.setdefault("rule", f"selection/{_spec['corpus']}/rule.json")
    _spec.setdefault("snapshot", f"selection/{_spec['corpus']}")

# ---- the timed steps ------------------------------------------------------------------------------
# (module, function, step, label parameter, output) where module is "driver" (the language's driver),
# or "mq" (build/m2_qualify.py); the label is the basename of that parameter's value (a build's
# name); output names what the step left: ("dir", p) the files under p,
# ("file", p) the file p, ("build_out", d, n) the build's /out d/n, ("mount_out", m) the /out mount.
# A step named "container" (Swift's run_container) takes its name from the label: `manifest`, an
# analysis's container or a build.
COMMON = [
    ("mq", "fetch_roots", "root_fetch", None, None),
    ("mq", "clone_detail", "clone", None, ("dir", "dest")),
    ("mq", "license_texts", "license_texts", None, None),
    ("mq", "project_licences", "license_gate", None, None),
    ("mq", "dependency_licenses", "dependency_licenses", None, None),
    ("mq", "pack_tree", "pack_tree", None, ("file", "dest")),
    ("mq", "unpack_tree", "unpack_tree", None, ("dir", "dest")),
    ("mq", "snapshot", "snapshot", "snap", ("dir", "snap")),
    ("mq", "strip_and_verify", "strip", "snap", None),
]
BUILD_OUT = ("build_out", "builds_dir", "name")
DRIVER_STEPS = {
    "m2_qualify": [
        ("driver", "screen", "screen", None, None), ("driver", "has_main", "main", None, None),
        ("driver", "build", "build_all", None, None), ("driver", "run_build", "build", "name", BUILD_OUT),
        ("driver", "eligible", "count", "snap", None), ("driver", "eligible_prepare", "count", "snap", None)],
    "m2_qualify_go": [
        ("driver", "screen", "screen", None, None), ("driver", "has_main", "main", None, None),
        ("driver", "module_gates", "module_gates", None, None), ("driver", "pull", "pull", None, None),
        ("driver", "vendor", "vendor", None, None), ("driver", "dependency_gate", "dependency_gate", None, None),
        ("driver", "build", "build_all", None, None), ("driver", "run_build", "build", "name", BUILD_OUT),
        ("driver", "eligible", "count", "snap", None), ("driver", "strip_and_verify", "strip", "snap", None)],
    "m2_qualify_rust": [
        ("driver", "screen", "screen", None, None), ("driver", "has_main", "main", None, None),
        ("driver", "cargo_gates", "cargo_gates", None, None), ("driver", "pull", "pull", None, None),
        ("driver", "vendor", "vendor", None, None), ("driver", "resolved", "cargo_metadata", None, None),
        ("driver", "leave_out_unused", "leave_out_unused", None, None),
        ("driver", "dependency_gate", "dependency_gate", None, None),
        ("driver", "upstream_licences", "upstream_licences", None, None),
        ("driver", "build", "build_all", None, None), ("driver", "run_build", "build", "name", BUILD_OUT),
        ("driver", "copy_dir_under", "snapshot_mir", "dest", None), ("driver", "eligible", "count", "snap", None)],
    "m2_zig_qualify": [
        ("driver", "toolchain", "toolchain", None, None), ("driver", "screen", "screen", None, None),
        ("driver", "has_main", "main", None, None), ("driver", "unpack_zig", "unpack_zig", None, None),
        ("driver", "fetch_packages", "fetch", None, None), ("driver", "package_licenses", "package_licenses", None, None),
        ("driver", "build", "build_all", None, None), ("driver", "image_zig_version", "image_check", None, None),
        ("driver", "run_zig_build", "build", "name", BUILD_OUT), ("driver", "installed_exes", "installed_exes", "d", None),
        ("driver", "measure", "measure", "name", None)],
    "m2_swift": [
        ("driver", "screen", "screen", None, None), ("driver", "fetch_dependency", "fetch_dependency", "url", ("dir", "dest")),
        ("driver", "measure_sources", "measure_sources", None, None), ("driver", "build", "build_all", None, None),
        ("driver", "run_container", "container", "name", ("mount_out", "mounts")),
        ("driver", "analyze", "count", "snap", None)],
}
OUTPUTS = ("dir", "file", "build_out", "mount_out")
# the step whose per-call (per-job for screen) maximum a budget of `budget_s` is implied from
BUDGET_SOURCE = {"screen": "screen", "pull": "pull", "fetch": "fetch", "build": "build", "count": "count",
                 "measure": "measure", "manifest": "manifest", "strip": "strip", "pack": "pack",
                 "build_job_overhead": "overhead"}
# the steps a budget bounds per call: the rest of a build job is its overhead
CALL_STEPS = {"build": ("build", "count", "strip", "measure", "manifest"), "screen": ("screen", "toolchain")}
CUT = ("KeyboardInterrupt",)  # a step the step timeout or SIGTERM ended: a lower bound


def steps(lang):
    return COMMON + DRIVER_STEPS[LANGUAGES[lang]["driver"]]


def step_names(lang):
    names = {s for _, _, s, _, _ in steps(lang)}
    if "container" in names:
        names = (names - {"container"}) | {"manifest", "build", "analyze_container"}
    return names


def classify(step, label):
    if step != "container":
        return step
    if label == "manifest":
        return "manifest"
    return "analyze_container" if (label or "").startswith("analyze-") else "build"


def driver(lang):
    return importlib.import_module(LANGUAGES[lang]["driver"])


def modules(lang):
    """The modules the language's driver calls: itself and its m2_qualify."""
    d = driver(lang)
    m = getattr(d, "mq", d)
    return {"driver": d, "mq": m}


# ---- recording ------------------------------------------------------------------------------------

def dir_stats(path):
    """Bytes and counts under `path`, never following a link (the candidate wrote some of it)."""
    if not path or not os.path.isdir(path) or os.path.islink(path):
        return None
    total = files = entries = 0
    for r, ds, fs in os.walk(path, followlinks=False):
        entries += len(ds) + len(fs)
        for f in fs:
            try:
                st = os.lstat(os.path.join(r, f))
            except OSError:
                continue
            if not os.path.islink(os.path.join(r, f)) and st.st_mode & 0o170000 == 0o100000:
                files += 1
                total += st.st_size
    out = {"bytes": total, "files": files, "entries": entries}
    i = os.path.join(path, "i")
    if os.path.isdir(i) and not os.path.islink(i):
        out["i_entries"] = len(os.listdir(i))
    return out


def outputs(post, args):
    kind = post[0]
    try:
        if kind == "dir":
            return dir_stats(args.get(post[1]))
        if kind == "file":
            p = args.get(post[1])
            return {"bytes": os.lstat(p).st_size} if p and os.path.isfile(p) and not os.path.islink(p) else None
        if kind == "build_out":
            return dir_stats(os.path.join(args[post[1]], args[post[2]]))
        if kind == "mount_out":
            for m in args.get(post[1]) or []:
                if m.endswith(":/out"):
                    return dir_stats(m[:-len(":/out")])
    except (OSError, KeyError, TypeError):
        return None
    return None


class Recorder:
    """measurement.json, rewritten whole after every step and on every disk sample (a heartbeat), so
    a job the step timeout ends leaves every finished step and, for an open one, a lower bound."""

    def __init__(self, path, meta):
        self.path, self.lock, self._stop = path, threading.RLock(), threading.Event()
        now = time.time()
        self.data = {"schema": SCHEMA, "note": NOTE, **meta, "started_at": now, "heartbeat_at": now,
                     "steps": [], "open": [], "budgets": {}, "disk": {}, "result": None, "exit": None,
                     "job_timing": None}
        self.thread = None

    def save(self):
        if not self.path:
            return
        with self.lock:
            tmp = self.path + ".tmp"
            with open(tmp, "w") as f:
                json.dump(self.data, f, indent=1, sort_keys=True)
            os.replace(tmp, self.path)

    def begin(self, step, label):
        with self.lock:
            e = {"step": step, "label": label, "start_s": round(time.time() - self.data["started_at"], 3)}
            self.data["open"].append(e)
            self.save()
            return e

    def end(self, e, seconds, error=None, output=None):
        with self.lock:
            self.data["open"] = [o for o in self.data["open"] if o is not e]
            done = {**e, "seconds": round(seconds, 3)}
            if error:
                done["error"] = error
            if output:
                done["output"] = output
            self.data["steps"].append(done)
            self.save()

    def sample(self, path):
        with self.lock:
            try:
                u = shutil.disk_usage(path)
            except OSError:
                return
            d = self.data["disk"]
            d.setdefault("path", path)
            d.setdefault("total_bytes", u.total)
            d.setdefault("start_used_bytes", u.used)
            d["peak_used_bytes"] = max(d.get("peak_used_bytes", 0), u.used)
            d["min_free_bytes"] = min(d.get("min_free_bytes", u.free), u.free)
            d["samples"] = d.get("samples", 0) + 1
            self.data["heartbeat_at"] = time.time()
            self.save()

    def start_sampler(self, path, interval=None):
        interval = float(interval or os.environ.get("FB_MEASURE_SAMPLE_S", "10"))
        self.sample(path)

        def loop():
            while not self._stop.wait(interval):
                self.sample(path)

        self.thread = threading.Thread(target=loop, daemon=True)
        self.thread.start()

    def stop_sampler(self, path):
        self._stop.set()
        if self.thread:
            self.thread.join(timeout=30)
        self.sample(path)


def timed(f, step, label, post, rec):
    """`f` with its wall seconds, label and outputs recorded in `rec`; it returns and raises as `f`."""
    try:
        sig = inspect.signature(f)
    except (TypeError, ValueError):
        sig = None

    @functools.wraps(f)
    def wrapper(*a, **kw):
        args = {}
        if sig is not None and (label or post):
            try:
                args = dict(sig.bind_partial(*a, **kw).arguments)
            except TypeError:
                args = {}
        lab = os.path.basename(str(args[label]).rstrip("/")) if label and args.get(label) is not None else None
        e = rec.begin(classify(step, lab), lab)
        err, t = None, time.monotonic()
        try:
            return f(*a, **kw)
        except BaseException as x:
            err = type(x).__name__
            raise
        finally:
            secs = time.monotonic() - t
            rec.end(e, secs, err, outputs(post, args) if post else None)
    return wrapper


def raise_budgets(rule):
    """A copy of `rule` with every budget at least a hosted job's limit and the output caps raised;
    nothing else changes."""
    out = dict(rule)
    out["budget_s"] = {k: max(v, HOSTED_JOB_LIMIT_S) for k, v in rule["budget_s"].items()}
    out["max_build_output_bytes"] = max(rule["max_build_output_bytes"], RAISED_OUTPUT_BYTES)
    out["max_build_output_files"] = max(rule["max_build_output_files"], RAISED_OUTPUT_FILES)
    return out


@contextlib.contextmanager
def instrumented(lang, rec):
    """The language's driver with its steps timed and the raised budgets, restored afterwards."""
    mods = modules(lang)
    saved = []
    try:
        for mod, attr, step, label, post in steps(lang):
            m = mods[mod]
            f = getattr(m, attr)
            saved.append((m, attr, f))
            setattr(m, attr, timed(f, step, label, post, rec))
        m = mods["mq"]
        orig = m.effective_rule
        saved.append((m, "effective_rule", orig))

        def effective(rule):
            r = orig(rule)
            raised = raise_budgets(r)
            rec.data["budgets"] = {
                "rule": dict(r["budget_s"]), "applied": dict(raised["budget_s"]),
                "output_caps": {"rule": {k: r[k] for k in RAISED[1:]}, "applied": {k: raised[k] for k in RAISED[1:]}}}
            return raised
        m.effective_rule = effective
        yield
    finally:
        for m, attr, f in reversed(saved):
            setattr(m, attr, f)


@contextlib.contextmanager
def environ(**kv):
    old = {k: os.environ.get(k) for k in kv}
    os.environ.update(kv)
    try:
        yield
    finally:
        for k, v in old.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v


def refuse_telemetry(env=None):
    env = os.environ if env is None else env
    bad = [k for k in TELEMETRY if env.get(k)]
    if bad:
        raise SystemExit(f"refusing to run while {', '.join(bad)} is set: a measurement sends no telemetry")


# ---- targets, pins, plan ---------------------------------------------------------------------------

def rule_path_of(lang, rule_path=None):
    return rule_path or os.path.join(REPO, LANGUAGES[lang]["rule"])


_LOADED = {}


def rule_and_candidates(lang, rule_path=None, snapshot=None):
    """The rule (checked, effective budgets) and its audited snapshot, as the language's driver loads
    them; read once per process for the same files (the audit of a large snapshot takes seconds)."""
    rp = os.path.abspath(rule_path_of(lang, rule_path))
    sp = os.path.abspath(snapshot or os.path.join(REPO, LANGUAGES[lang]["snapshot"]))
    head = os.path.join(sp, "candidates.json") if os.path.isdir(sp) else sp
    key = (lang, rp, sp, os.stat(rp).st_mtime_ns, os.stat(head).st_mtime_ns)
    if key not in _LOADED:
        d = driver(lang)
        rac = getattr(d, "rule_and_candidates", modules(lang)["mq"].rule_and_candidates)
        _LOADED[key] = rac(rp, sp)
    return _LOADED[key]


def largest(cands, top):
    prefix = cands.get("prefix")
    if prefix is None:
        raise SystemExit("the snapshot has no pinned prefix: only an open rule's snapshot is measured")
    rows = [r for r in cands["repos"] if r.get("commit") and r["band_index"] < prefix[r["band"]]]
    rows.sort(key=lambda r: (-r["size_kb"], r["hash"]))
    return ranked(rows[:top])


def in_order(rule, cands, top):
    """The first `top` candidates `plan` of the qualification would open a window on."""
    return ranked([cands["repos"][i] for i in mq.window(cands, {}, top, mq.decide_bands(rule, cands, {}))])


def ranked(rows):
    return [{"rank": k + 1, "index": r["index"], "repo": r["full_name"], "hash": r["hash"], "commit": r["commit"],
             "size_kb": r["size_kb"], "band": r["band"], "band_index": r["band_index"], "stars": r["stars"],
             "license": r["license"]} for k, r in enumerate(rows)]


def targets(lang, top=3, rule_path=None, snapshot=None, order="size"):
    rule, cands = rule_and_candidates(lang, rule_path, snapshot)
    return in_order(rule, cands, top) if order == "selection" else largest(cands, top)


def read_pins(path):
    out = {}
    with open(path) as f:
        for line in f:
            m = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)=(.*)$", line.rstrip("\n"))
            if m:
                out[m.group(1)] = m.group(2).strip()
    return out


def images(lang, pins, arches=None):
    """({arch: image}, None), or (None, why) when an image the language needs is not pinned by digest."""
    if arches is None:
        with open(rule_path_of(lang)) as f:
            arches = json.load(f)["arches"]
    spec, out = LANGUAGES[lang]["image"], {}
    for arch in arches:
        var = spec.get(arch, spec.get("*"))
        if var is None:
            return None, f"{lang}: no image variable for {arch}"
        pattern, wf = IMAGE_RE[var]
        val = pins.get(var)
        if not val:
            return None, (f"{var} is not in ci/pins.env: {lang} is refused until {wf} builds its image and a "
                          "reviewed change pins its digest")
        if not re.fullmatch(pattern, val):
            return None, f"{var} in ci/pins.env is not pinned by digest to {pattern.split('@')[0]}: {val!r}"
        out[arch] = val
    return out, None


def sha256_of(path):
    return mq.sha256_file(path)


def rel(path):
    p = os.path.abspath(path)
    return os.path.relpath(p, REPO) if p.startswith(REPO + os.sep) else p


def plan(language, top, pins, rule_paths=None, tries=None, order="size"):
    if order not in ORDERS:
        raise SystemExit(f"order {order!r} is not one of {', '.join(ORDERS)}")
    if language != "all" and language not in LANGUAGES:
        raise SystemExit(f"language {language!r} is not one of all, {', '.join(LANGUAGES)}")
    if not isinstance(top, int) or not 1 <= top <= MAX_TOP:
        raise SystemExit(f"top must be 1-{MAX_TOP}")
    tries = top if tries is None else tries
    if not isinstance(tries, int) or not top <= tries <= MAX_TRIES:
        raise SystemExit(f"tries must be from top ({top}) to {MAX_TRIES}")
    out = {"language": language, "top": top, "tries": tries, "order": order,
           "selection": ORDERS[order].format(top=top, tries=tries), "margin": MARGIN_TEXT,
           "hosted_job_limit_s": HOSTED_JOB_LIMIT_S, "languages": {}, "refused": {}, "screens": []}
    for lang in (LANGUAGES if language == "all" else [language]):
        spec = LANGUAGES[lang]
        rp = rule_path_of(lang, (rule_paths or {}).get(lang))
        rule, cands = rule_and_candidates(lang, rp)
        imgs, why = images(lang, pins, rule["arches"])
        if why:
            if language != "all":
                raise SystemExit(why)
            out["refused"][lang] = why
            continue
        ts = in_order(rule, cands, tries) if order == "selection" else largest(cands, tries)
        out["languages"][lang] = {
            "corpus": rule["corpus"], "rule": rel(rp), "rule_sha256": sha256_of(rp), "status": rule.get("status"),
            "driver": f"build/{spec['driver']}.py", "arches": rule["arches"],
            "runners": {a: (rule.get("runners") or {}).get(a, "ubuntu-24.04") for a in rule["arches"]},
            "images": imgs, "freshbench": spec["freshbench"], "targets": ts, "budgets": dict(rule["budget_s"]),
            "output_caps": {k: rule[k] for k in RAISED[1:]}}
        for t in ts:
            out["screens"].append({"lang": lang, "index": t["index"], "rank": t["rank"], "repo": t["repo"],
                                   "size_kb": t["size_kb"],
                                   "screen_image": imgs[rule["arches"][0]] if spec["screen_image"] else ""})
    builds = top * sum(len(L["arches"]) for L in out["languages"].values())
    for n, what, arg in ((len(out["screens"]), "screen", "tries"), (builds, "build", "top")):
        if n > MAX_JOBS:
            raise SystemExit(f"{n} {what} jobs: one matrix holds {MAX_JOBS}; lower {arg} or measure one language")
    out["freshbench"] = any(L["freshbench"] for L in out["languages"].values())
    return out


def plan_markdown(p):
    lines = ["## M2 budget measurement (M2-D23): targets", "",
             "Not a qualification: no verdict here is qualification evidence, nothing is committed.",
             f"Targets per language: {p['selection']}.",
             f"Every budget of the rule is raised to {HOSTED_JOB_LIMIT_S} s for the run; {p['margin']}.", ""]
    if p["order"] == "selection":
        lines += [ORDER_NOTE, ""]
    for lang, why in p["refused"].items():
        lines.append(f"* **{lang} refused**: {why}")
    for lang, L in p["languages"].items():
        imgs = ", ".join(f"{a}: `{i}`" for a, i in L["images"].items())
        lines += ["", f"### {lang} (`{L['corpus']}`)", "",
                  f"rule `{L['rule']}` (sha256 `{L['rule_sha256']}`, status `{L['status']}`), driver `{L['driver']}`",
                  f"arches {', '.join(L['arches'])}; images {imgs}",
                  f"budgets of the rule (s): `{json.dumps(L['budgets'], sort_keys=True)}`", "",
                  "| rank | index | repository | size_kb | band / index | commit |", "|---|---|---|---|---|---|"]
        for t in L["targets"]:
            lines.append(f"| {t['rank']} | {t['index']} | {t['repo']} | {t['size_kb']} | {t['band']} / {t['band_index']} "
                         f"| `{t['commit']}` |")
    return "\n".join(lines) + "\n"


# ---- one measured job ------------------------------------------------------------------------------

KEEP = ("result", "kind", "failed_build", "why", "stage", "budget", "builds", "manifest", "vendor_attempts")


def verdict_of(path):
    v = mq.read_record(path, dict) if os.path.exists(path) else None
    if v is None:
        return None
    out = {k: v[k] for k in KEEP if k in v}
    if isinstance(out.get("why"), str):
        out["why"] = out["why"][-1000:]
    elif isinstance(out.get("why"), list):
        out["why"] = out["why"][:10]
    for k in ("license_files", "submodules"):
        if isinstance(v.get(k), list):
            out[f"{k}_count"] = len(v[k])
    return out


def failed_log(qdir, result):
    """The end of the log of the build that ended this job's verdict, or None. A log is the runner's own
    file, outside every mount (`run_build`)."""
    name = (result or {}).get("failed_build")
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_.+-]+", name):
        return None
    path = os.path.join(qdir, "logs", f"{name}.log")
    if not mq.regular(path):
        return None
    with open(path, "rb") as f:
        f.seek(max(0, os.path.getsize(path) - LOG_TAIL))
        return f.read(LOG_TAIL).decode("utf-8", "replace")


def failed_steps(qdir, result):
    """The last failed commands of that build, as its builder recorded them (`steps` of build.json), each
    with the end of its output. The C, C++, Go and Rust builders print one line to the log and keep a
    command's output there. The candidate's container could have written the file: it is read without
    following a link and only its shape is trusted."""
    name = (result or {}).get("failed_build")
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_.+-]+", name):
        return []
    path = os.path.join(qdir, "builds", name, "build.json")
    rec = mq.read_record(path, dict) if os.path.lexists(path) else None
    steps_ = (rec or {}).get("steps")
    bad = [s for s in steps_ if isinstance(s, dict) and s.get("rc") != 0 and not s.get("superseded")] \
        if isinstance(steps_, list) else []
    num = lambda x: x if isinstance(x, (int, float)) else None  # noqa: E731
    return [{"cmd": str(s.get("cmd"))[:500], "rc": num(s.get("rc")), "secs": num(s.get("secs")),
             "tail": str(s.get("tail") or "")[-LOG_TAIL:]} for s in bad[-3:]]


def meta(lang, kind, c, rule_path, arch=None, image=None):
    return {"language": lang, "corpus": LANGUAGES[lang]["corpus"], "kind": kind, "index": c["index"],
            "repo": c["full_name"], "commit": c.get("commit"), "hash": c["hash"], "size_kb": c.get("size_kb"),
            "band": c.get("band"), "band_index": c.get("band_index"), "arch": arch, "image": image,
            "rule": rel(rule_path), "rule_sha256": sha256_of(rule_path), "driver": f"build/{LANGUAGES[lang]['driver']}.py",
            "run": {k: os.environ.get(v) for k, v in (("run_id", "GITHUB_RUN_ID"), ("run_attempt", "GITHUB_RUN_ATTEMPT"),
                                                     ("runner_os", "RUNNER_OS"), ("runner_arch", "RUNNER_ARCH"))}}


def _run(lang, rec, argvs, env, result_path, disk_path):
    d = driver(lang)
    code = 0
    rec.start_sampler(disk_path)
    try:
        with environ(**env), instrumented(lang, rec):
            try:
                for argv in argvs:
                    d.main(argv)
            except SystemExit as e:
                if e.code not in (None, 0):
                    rec.data["exit"] = str(e.code)[-2000:]
                    code = 1
            except KeyboardInterrupt:
                rec.data["exit"] = "interrupted (the step timeout or a cancellation): open steps are lower bounds"
                code = 1
            except Exception:  # noqa: BLE001 - the record must say what ended the run
                rec.data["exit"] = traceback.format_exc()[-2000:]
                code = 1
    finally:
        rec.stop_sampler(disk_path)
        rec.data["result"] = verdict_of(result_path)
        rec.data["failed_build_log"] = failed_log(os.path.dirname(result_path), rec.data["result"])
        rec.data["failed_build_steps"] = failed_steps(os.path.dirname(result_path), rec.data["result"])
        rec.save()
    return code


def _job(lang, kind, index, mdir, rule_path, snapshot, arch=None):
    refuse_telemetry()
    rp = rule_path_of(lang, rule_path)
    snap = snapshot or os.path.join(REPO, LANGUAGES[lang]["snapshot"])
    _, cands = rule_and_candidates(lang, rp, snap)
    c = modules(lang)["mq"].candidate(cands, index)
    os.makedirs(mdir, exist_ok=True)
    rec = Recorder(os.path.join(mdir, "measurement.json"), meta(lang, kind, c, rp, arch, os.environ.get("FB_IMAGE")))
    rec.save()
    return rp, snap, rec


def run_screen(lang, index, mdir, rule_path=None, snapshot=None):
    """The driver's own `screen` of one target, timed, under the raised budgets."""
    mdir = os.path.abspath(mdir)
    rp, snap, rec = _job(lang, "screen", index, mdir, rule_path, snapshot)
    env = {"FB_WORK": os.path.join(mdir, "work")}
    argvs = []
    if LANGUAGES[lang]["toolchain"]:  # Zig: the qualify workflow's toolchain job, here in the screen job
        argvs.append(["toolchain", rp, os.path.join(mdir, "zig")])
        env["FB_ZIG_TOOLCHAINS"] = os.path.join(mdir, "zig")
    argvs.append(["screen", rp, snap, str(index), os.path.join(mdir, "screen"), os.path.join(mdir, "tree"),
                  os.path.join(mdir, "license")])
    return _run(lang, rec, argvs, env, os.path.join(mdir, "screen", "screen.json"), mdir)


def run_build(lang, index, arch, mdir, tree, screen_json, rule_path=None, snapshot=None):
    """The driver's own `build` of one target on one arch, timed, under the raised budgets."""
    mdir = os.path.abspath(mdir)
    rp, snap, rec = _job(lang, "build", index, mdir, rule_path, snapshot, arch)
    argv = ["build", rp, snap, str(index), arch, os.path.join(mdir, "q"), os.path.abspath(tree), os.path.abspath(screen_json)]
    return _run(lang, rec, [argv], {"FB_WORK": os.path.join(mdir, "work")}, os.path.join(mdir, "q", "verdict.json"), mdir)


def load_measurement(mdir):
    with open(os.path.join(mdir, "measurement.json")) as f:
        return json.load(f)


def save_measurement(mdir, data):
    tmp = os.path.join(mdir, "measurement.json.tmp")
    with open(tmp, "w") as f:
        json.dump(data, f, indent=1, sort_keys=True)
    os.replace(tmp, os.path.join(mdir, "measurement.json"))


def pack(mdir):
    """The qualify workflows' pack step (tar of q/snap through zstd -10) on this job's snapshot, timed
    and then deleted: a measurement keeps no snapshot."""
    data = load_measurement(mdir)
    q, outp = os.path.join(mdir, "q"), os.path.join(mdir, "pack.tar.zst")
    snap = os.path.join(q, "snap")
    rec = {"qualifies": (data.get("result") or {}).get("result") == "qualifies"}
    if not os.path.isdir(snap) or not os.listdir(snap):
        rec["skipped"] = "no snapshot"
    else:
        rec["snapshot"] = dir_stats(snap)
        t = time.monotonic()
        try:
            p = subprocess.run(["sh", "-c", 'tar -C "$1" -cf - snap | zstd -q -10 -T0 -o "$2"', "pack", q, outp],
                               capture_output=True, text=True, timeout=PACK_TIMEOUT_S)
            rec["seconds"] = round(time.monotonic() - t, 3)
            rec["exit"] = p.returncode
            rec["bytes"] = os.path.getsize(outp) if os.path.isfile(outp) else None
        except subprocess.TimeoutExpired:
            rec.update(seconds=round(time.monotonic() - t, 3), cut=True)
        finally:
            if os.path.exists(outp):
                os.remove(outp)
    data["job_timing"] = {**(data.get("job_timing") or {}), "pack": rec}
    save_measurement(mdir, data)
    return 0


def open_seconds(data, e):
    return max(0.0, data.get("heartbeat_at", data["started_at"]) - (data["started_at"] + e["start_s"]))


def finish(mdir, t0, image_step_s=None, stub=None):
    """The job's elapsed time since its first step (`t0`) and its overhead: what no budgeted step
    (`CALL_STEPS`) or the pack took. A job whose measure step left no record gets a stub saying so."""
    os.makedirs(mdir, exist_ok=True)
    try:
        data = load_measurement(mdir)
    except (OSError, ValueError):
        now = time.time()
        data = {"schema": SCHEMA, "note": NOTE, **(stub or {}), "started_at": now, "heartbeat_at": now, "steps": [],
                "open": [], "budgets": {}, "disk": {}, "result": None, "job_timing": None,
                "exit": "no measurement record: the measure step did not start or ended before its first record"}
    now = time.time()
    jt = dict(data.get("job_timing") or {})
    jt.update(t0=t0, finished_at=now, elapsed_s=round(now - t0, 3), image_step_s=image_step_s)
    kind = data.get("kind", "build")
    took = sum(e["seconds"] for e in data["steps"] if e["step"] in CALL_STEPS.get(kind, ()))
    took += sum(open_seconds(data, e) for e in data["open"] if e["step"] in CALL_STEPS.get(kind, ()))
    took += (jt.get("pack") or {}).get("seconds") or 0
    jt["overhead_s"] = round(max(0.0, jt["elapsed_s"] - took), 3)
    jt["overhead_approximate"] = bool(data["open"]) or bool(data.get("exit"))
    data["job_timing"] = jt
    save_measurement(mdir, data)
    return 0


# ---- the build matrix and the summary --------------------------------------------------------------

PIECE = re.compile(r"measure-piece-(.+)-([0-9]+)-(screen|[a-z0-9_]+)")


def gather(pieces_dir, p):
    """The build jobs: of the targets the driver's own `passed` finds screened, the first `top` in
    size order (their rank), on every arch of the rule."""
    tmp = tempfile.mkdtemp(prefix="m2-measure-gather-")
    try:
        for e in sorted(os.listdir(pieces_dir)):
            m = PIECE.fullmatch(e)
            if not m or m.group(3) != "screen" or m.group(1) not in p["languages"]:
                continue
            src = os.path.join(pieces_dir, e, "screen", "screen.json")
            if not mq.regular(src):
                continue
            d = os.path.join(tmp, m.group(1), f"screen-{int(m.group(2))}")
            os.makedirs(d)
            shutil.copyfile(src, os.path.join(d, "screen.json"))
        builds = []
        for lang, L in p["languages"].items():
            if not os.path.isdir(os.path.join(tmp, lang)):
                continue
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                driver(lang).main(["passed", os.path.join(tmp, lang)])
            passed = json.loads(buf.getvalue().strip().splitlines()[-1])
            by = {t["index"]: t for t in L["targets"]}
            for i in sorted((i for i in passed if i in by), key=lambda i: by[i]["rank"])[:p["top"]]:
                for arch in L["arches"]:
                    builds.append({"lang": lang, "index": i, "rank": by[i]["rank"], "repo": by[i]["repo"], "arch": arch,
                                   "runner": L["runners"][arch], "image": L["images"][arch], "freshbench": L["freshbench"]})
        return builds
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def implied(seconds):
    return max(ROUND_S, math.ceil(seconds * MARGIN / ROUND_S) * ROUND_S)


def worst_build_job(lang, rule, b):
    """The build job's worst case under budgets `b`, as the language's qualify workflow and tests sum it."""
    d = driver(lang)
    r = {**rule, "budget_s": b}
    if hasattr(d, "build_job_seconds"):  # m2_qualify (C, C++) and m2_qualify_rust
        return d.build_job_seconds(r)
    if lang == "go":
        n = len(rule["compilers"]) * len(rule["configs"])
        return n * (b["build"] + 120) + len(rule["count_configs"]) * b["count"] + n * b["strip"] + b["pack"] \
            + b["build_job_overhead"]
    if lang == "zig":
        n = len(rule["modes"])
        return n * (b["build"] + 120) + n * b["measure"] + n * b["strip"] + b["pack"] + b["build_job_overhead"]
    if lang == "swift":
        n = len(rule["compilers"]) * len(rule["configs"])
        return (b["manifest"] + 120) + n * (b["build"] + 120) + n * (b["count"] + 120) + n * b["strip"] + b["pack"] \
            + b["build_job_overhead"]
    raise SystemExit(f"no build job formula for {lang}")


def worst_screen_job(lang, b):
    """The screen job's worst case: the screen budget, checkout and uploads, and for Go and Rust the
    image pulls of the vendoring (three attempts)."""
    s = b["screen"] + 600
    return s + 3 * (b["pull"] + 10) if LANGUAGES[lang]["screen_image"] else s


def job_id(r):
    return f"screen {r['index']}" if r.get("kind") == "screen" else f"build {r['index']} {r.get('arch')}"


def failed_builds(r):
    """The builds of a job that ended without a result: how long a build took to fail says nothing of
    how long one takes. A build a timeout ended ran at least that long, so it stays a lower bound."""
    builds = (r.get("result") or {}).get("builds")
    return {n for n, b in (builds if isinstance(builds, dict) else {}).items()
            if isinstance(b, dict) and b.get("success") is False and b.get("status") != "timeout"}


def measured(r):
    """The job's record without the steps of its failed builds."""
    bad = failed_builds(r)
    return {**r, "steps": [e for e in r.get("steps", []) if not (e["step"] == "build" and e.get("label") in bad)]}


def step_maxima(jobs):
    """{step: {"seconds", "where", "lower_bound", "calls"}}: a step cut in any job makes its maximum a
    lower bound (it ran at least that long)."""
    out = {}
    for r in jobs:
        events = [(e, e["seconds"], e.get("error") in CUT) for e in r.get("steps", [])]
        events += [(e, open_seconds(r, e), True) for e in r.get("open", [])]
        for e, secs, cut in events:
            s = out.setdefault(e["step"], {"seconds": None, "where": None, "lower_bound": False, "calls": 0})
            s["calls"] += 1
            s["lower_bound"] = s["lower_bound"] or cut
            if s["seconds"] is None or secs > s["seconds"]:
                s["seconds"] = round(secs, 3)
                s["where"] = f"{job_id(r)}{' ' + e['label'] if e.get('label') else ''}"
    return out


def output_maxima(jobs):
    def mx(step, key):
        vals = [(e.get("output") or {}).get(key) for r in jobs for e in r.get("steps", []) if e["step"] == step]
        vals = [v for v in vals if isinstance(v, int)]
        return max(vals) if vals else None

    o = {"max_out_bytes": mx("build", "bytes"), "max_out_files": mx("build", "files"),
         "max_i_entries": mx("build", "i_entries"), "max_snapshot_bytes": mx("snapshot", "bytes"),
         "max_clone_bytes": mx("clone", "bytes"), "max_clone_files": mx("clone", "files"),
         "max_tree_archive_bytes": mx("pack_tree", "bytes")}
    src = o["max_snapshot_bytes"] if o["max_snapshot_bytes"] is not None else o["max_out_bytes"]
    o["implied_max_build_output_bytes"] = None if src is None else max(1, math.ceil(src * MARGIN / GIB)) * GIB
    o["implied_max_build_output_files"] = (None if o["max_i_entries"] is None
                                           else max(1, math.ceil(o["max_i_entries"] * MARGIN / 10000)) * 10000)
    o["implied_caps_from"] = "snapshot" if o["max_snapshot_bytes"] is not None else "build /out"
    return o


def summarize(pieces_dir, p, builds, out_dir):
    records = []
    for e in sorted(os.listdir(pieces_dir)) if os.path.isdir(pieces_dir) else []:
        f = os.path.join(pieces_dir, e, "measurement.json")
        if PIECE.fullmatch(e) and mq.regular(f):
            try:
                with open(f) as fh:
                    records.append(json.load(fh))
            except ValueError:
                continue
    os.makedirs(out_dir, exist_ok=True)
    summary = {}
    md = ["## M2 budget measurement (M2-D23)", "",
          f"Not a qualification. Budgets raised to {HOSTED_JOB_LIMIT_S} s per step for the run; {MARGIN_TEXT} "
          f"(margin {MARGIN}). A value marked `>=` is a lower bound: the step was cut. The proposed rule edits come "
          "in a later reviewed change; nothing here edits a rule.", ""]
    if p.get("order") == "selection":
        md += [ORDER_NOTE, ""]
    for lang in LANGUAGES:
        if lang in p["refused"]:
            s = {"language": lang, "refused": p["refused"][lang], "partial": True, "missing": [], "jobs": []}
            summary[lang] = s
            md += [f"### {lang}: refused", "", p["refused"][lang], ""]
        elif lang in p["languages"]:
            L = p["languages"][lang]
            jobs = [r for r in records if r.get("language") == lang]
            expected = [f"screen {t['index']}" for t in L["targets"]] + \
                [f"build {b['index']} {b['arch']}" for b in builds if b["lang"] == lang]
            have = {job_id(r) for r in jobs}
            missing = [x for x in expected if x not in have]
            built = len({b["index"] for b in builds if b["lang"] == lang})
            arches = {}
            for b in builds:
                if b["lang"] == lang:
                    arches.setdefault(b["index"], set()).add(b["arch"])
            whole = {(r["index"], r.get("arch")) for r in jobs if (r.get("result") or {}).get("result") == "qualifies"}
            qualified = sum(all((i, a) in whole for a in want) for i, want in arches.items())
            short = qualified < p["top"]  # too few candidates passed the screen, or their builds failed
            good = [measured(r) for r in jobs]
            failed = sorted(f"{job_id(r)} {n}" for r in jobs for n in failed_builds(r))
            st = step_maxima(good)
            bjobs = [r for r in jobs if r.get("kind") == "build" and r.get("job_timing")]
            budgets = {}
            for k, rule_s in L["budgets"].items():
                src = BUDGET_SOURCE.get(k)
                if src == "pack":
                    vals = [((r["job_timing"].get("pack") or {}).get("seconds"), job_id(r),
                             bool((r["job_timing"].get("pack") or {}).get("cut"))) for r in bjobs]
                elif src == "overhead":
                    vals = [(r["job_timing"].get("overhead_s"), job_id(r), False) for r in bjobs]
                else:
                    m = st.get(src)
                    vals = [(m["seconds"], m["where"], m["lower_bound"])] if m else []
                vals = [v for v in vals if v[0] is not None]
                top = max(vals, key=lambda v: v[0]) if vals else None
                budgets[k] = {"rule_s": rule_s, "source": src, "measured_s": top[0] if top else None,
                              "where": top[1] if top else None,
                              "lower_bound": bool(top) and (top[2] or any(v[2] for v in vals)),
                              "implied_s": implied(top[0]) if top else None}
            rule = mq.load(os.path.join(REPO, L["rule"])) if not os.path.isabs(L["rule"]) else mq.load(L["rule"])
            use = {k: (v["implied_s"] if v["implied_s"] is not None else v["rule_s"]) for k, v in budgets.items()}
            fit = {"unmeasured_budgets_at_rule_value": sorted(k for k, v in budgets.items() if v["implied_s"] is None),
                   "screen_job_worst_s": worst_screen_job(lang, use),
                   "build_job_worst_s": worst_build_job(lang, rule, use) if rule else None,
                   "measured_max_screen_job_s": max([r["job_timing"]["elapsed_s"] for r in jobs if r.get("kind") == "screen"
                                                     and (r.get("job_timing") or {}).get("elapsed_s") is not None] or [None],
                                                    key=lambda x: -1 if x is None else x),
                   "measured_max_build_job_s": max([r["job_timing"]["elapsed_s"] for r in bjobs
                                                    if r["job_timing"].get("elapsed_s") is not None] or [None],
                                                   key=lambda x: -1 if x is None else x),
                   "hosted_job_limit_s": HOSTED_JOB_LIMIT_S}
            # A cut step or a job without a record makes the worst case a lower bound: it can show that a
            # job does not fit, never that it fits (None = unknown).
            fit["lower_bound"] = bool(missing) or short or any(v["lower_bound"] for v in budgets.values())
            if fit["build_job_worst_s"] is None or "build" not in st:  # no build: the rule's values prove nothing
                fit["fits_hosted_job"] = None
            elif fit["build_job_worst_s"] > HOSTED_JOB_LIMIT_S or fit["screen_job_worst_s"] > HOSTED_JOB_LIMIT_S:
                fit["fits_hosted_job"] = False
            else:
                fit["fits_hosted_job"] = None if fit["lower_bound"] else True
            disk = [r.get("disk") or {} for r in jobs]
            peaks = [d["peak_used_bytes"] for d in disk if "peak_used_bytes" in d]
            frees = [d["min_free_bytes"] for d in disk if "min_free_bytes" in d]
            cut = [job_id(r) for r in jobs if r.get("open") or r.get("exit")]
            s = {"language": lang, "corpus": L["corpus"], "rule": L["rule"], "rule_sha256": L["rule_sha256"],
                 "status": L["status"], "targets": L["targets"], "order": p.get("order", "size"), "selection": p["selection"], "margin": MARGIN_TEXT,
                 "screened_targets": len(L["targets"]), "wanted_targets": p["top"], "built_targets": built,
                 "qualified_targets": qualified, "failed_builds": failed,
                 "partial": bool(missing) or short, "missing": missing, "cut_or_ended_early": cut,
                 "results": {job_id(r): (r.get("result") or {}).get("result") for r in jobs},
                 "steps": st, "budgets": budgets, "outputs": output_maxima(good),
                 "disk": {"peak_used_bytes": max(peaks) if peaks else None, "min_free_bytes": min(frees) if frees else None},
                 "fit": fit}
            summary[lang] = s
            md += section(lang, s)
        else:
            continue
        with open(os.path.join(out_dir, f"budget-measurement-{lang}.json"), "w") as f:
            json.dump({**summary[lang], "jobs": [r for r in records if r.get("language") == lang]}, f, indent=1,
                      sort_keys=True)
            f.write("\n")
    return summary, "\n".join(md) + "\n"


def section(lang, s):
    def secs(v, lb=False):
        return "not measured" if v is None else f"{'>= ' if lb else ''}{v:.0f}"

    md = [f"### {lang} (`{s['corpus']}`, `{s['rule']}`, {s['status']})", ""]
    if s["qualified_targets"] < s["wanted_targets"]:
        md += [f"**partial**: {s['qualified_targets']} of the {s['wanted_targets']} wanted targets built on every "
               f"architecture; of the {s['screened_targets']} screened, {s['built_targets']} went to the build jobs", ""]
    if s["failed_builds"]:
        md += [f"failed builds, whose times are not counted: {', '.join(s['failed_builds'])}", ""]
    if s["missing"]:
        md += [f"**partial**: no record of {', '.join(s['missing'])}", ""]
    if s["cut_or_ended_early"]:
        md += [f"cut or ended early (open steps are a lower bound): {', '.join(s['cut_or_ended_early'])}", ""]
    md += ["| budget | rule (s) | measured max (s) | where | implied (s) |", "|---|---|---|---|---|"]
    for k, b in s["budgets"].items():
        imp = "-" if b["implied_s"] is None else f"{'>= ' if b['lower_bound'] else ''}{b['implied_s']}"
        md.append(f"| {k} | {b['rule_s']} | {secs(b['measured_s'], b['lower_bound'])} | {b['where'] or '-'} | {imp} |")
    f = s["fit"]
    verdict = {True: "fits", False: "does NOT fit"}.get(
        f["fits_hosted_job"], "unknown (a cut step, a missing job or too few whole targets make it a lower bound)"
        if f.get("lower_bound") and f["build_job_worst_s"] is not None else "unknown")
    md += ["", f"Worst case under the implied budgets: build job {f['build_job_worst_s']} s, screen job "
           f"{f['screen_job_worst_s']} s: {verdict} in a hosted job's {HOSTED_JOB_LIMIT_S} s"
           + (f" (at the rule's value, unmeasured: {', '.join(f['unmeasured_budgets_at_rule_value'])})"
              if f["unmeasured_budgets_at_rule_value"] else "") + ".",
           f"Longest measured job: build {secs(f['measured_max_build_job_s'])} s, screen {secs(f['measured_max_screen_job_s'])} s.",
           f"Outputs: `{json.dumps(s['outputs'], sort_keys=True)}`; disk peak used {s['disk']['peak_used_bytes']} B, "
           f"least free {s['disk']['min_free_bytes']} B.",
           f"Results (under raised budgets, not verdicts): `{json.dumps(s['results'], sort_keys=True)}`", ""]
    return md


# ---- commands --------------------------------------------------------------------------------------

def opts(argv, names):
    out, rest, i = {}, [], 0
    while i < len(argv):
        if argv[i] in names:
            out[argv[i]] = argv[i + 1]
            i += 2
        else:
            rest.append(argv[i])
            i += 1
    return out, rest


def _term(*_):
    raise KeyboardInterrupt("SIGTERM")


def main(argv):
    refuse_telemetry()
    if not argv:
        raise SystemExit(__doc__)
    cmd = argv[0]
    if cmd == "plan":
        o, rest = opts(argv[1:], ("--top", "--tries", "--order", "--pins", "--out", "--summary"))
        p = plan(rest[0], int(o.get("--top", "3")), read_pins(o.get("--pins", os.path.join(REPO, "ci", "pins.env"))),
                 tries=int(o["--tries"]) if "--tries" in o else None, order=o.get("--order", "size"))
        text = json.dumps(p, sort_keys=True)
        if "--out" in o:
            with open(o["--out"], "w") as f:
                f.write(text + "\n")
        if "--summary" in o:
            with open(o["--summary"], "a") as f:
                f.write(plan_markdown(p))
        print(text)
        return 0
    if cmd in ("screen", "build"):
        signal.signal(signal.SIGTERM, _term)
        if cmd == "screen":
            return run_screen(argv[1], int(argv[2]), argv[3])
        return run_build(argv[1], int(argv[2]), argv[3], argv[4], argv[5], argv[6])
    if cmd == "pack":
        return pack(argv[1])
    if cmd == "finish":
        o, rest = opts(argv[1:], ("--t0", "--image-step-s", "--lang", "--kind", "--index", "--arch"))
        stub = {"language": o.get("--lang"), "kind": o.get("--kind"), "arch": o.get("--arch") or None,
                "index": int(o["--index"]) if o.get("--index") else None}
        img = o.get("--image-step-s")
        return finish(rest[0], float(o["--t0"]), float(img) if img else None, stub)
    if cmd == "gather":
        with open(argv[2]) as f:
            print(json.dumps(gather(argv[1], json.load(f))))
        return 0
    if cmd == "summary":
        with open(argv[2]) as f:
            p = json.load(f)
        with open(argv[3]) as f:
            builds = json.load(f)
        _, text = summarize(argv[1], p, builds, argv[4])
        print(text)
        return 0
    raise SystemExit(__doc__)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
