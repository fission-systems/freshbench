"""Developer-only GitHub orchestration. Explicit internal-only mutations, never publication."""
import argparse
from collections import Counter
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from ci import archive_sweep, corpora, fetch_artifacts, performance_qualify as q
from ci import language_qualification, production_sweep, sweep_plan, sweep_weights

REPO = "fission-systems/freshbench"
API = f"repos/{REPO}/actions"
SHA = re.compile(r"[0-9a-f]{40}")
RID = re.compile(r"[1-9][0-9]*")
SWEEP = re.compile(r"[0-9a-f]{9}-[1-9][0-9]*")
DEAD = {"failure", "cancelled", "timed_out"}


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True, timeout=90)


def api(path, *args):
    return gh("api", path, *args)


def get(path):
    return q.strict_json(api(path))


def emit(doc):
    print(json.dumps(doc, indent=2, allow_nan=False))


def require_id(value):
    value = str(value)
    q.require(RID.fullmatch(value), "invalid run ID")
    return value


def run(rid):
    rid = require_id(rid)
    doc = get(f"{API}/runs/{rid}")
    q.require(str(doc["id"]) == rid and doc["repository"]["full_name"] == REPO
              and doc["head_repository"]["full_name"] == REPO, "wrong run/repository identity")
    return doc


def brief(doc):
    return {k: doc.get(k) for k in ("id", "name", "display_title", "status", "conclusion",
                                    "head_sha", "head_branch", "run_attempt", "html_url")}


def matrix(corpus, parallel, tools=None):
    corpora.check_distinct()
    meta = corpora.load(corpus)
    registry = q.strict_json(Path("ci/tools.json").read_text())
    registry = language_qualification.eligible(meta, registry)
    tracks = sweep_plan.TRACKS if meta["language"] == "c" else ("decompile",)
    pop = sweep_plan.population(corpora.directory(corpus) / "manifest.jsonl.gz")
    q.require(not tools or len(tools) == len(set(tools)), "duplicate selected tools")
    slices = sweep_plan.plan(pop, registry, meta["split"], parallel,
                             only_tools=tools or None, arches=tuple(meta["arches"]), tracks=tracks)
    q.require(all(meta["language"] in registry[t].get("languages", ["c"])
                  for s in slices for t in s["tools"]), "workflow matrix contains unsupported language/tool pairs")
    return meta, slices


def mode_counts(slices, mode):
    return {"dispatch_jobs": 1, "evaluate_runs": len(slices),
            "build_jobs": len(slices),
            "truth_prepare_jobs": sum(len(s["projects"]) for s in slices
                                      if mode == "auto" and s["track"] == "decompile"),
            "matrix_jobs": sum(sweep_plan.jobs_of(s) for s in slices)}


def signature(s):
    return (s["arch"], s["track"], *(tuple(sorted(s[k])) for k in
                                    ("projects", "tools", "builds", "shards")))


def estimate(slices, corpus, mode, history=None):
    """Match observed successful, unreused, first-attempt jobs of the same mode."""
    counts = mode_counts(slices, mode)
    result = {"counts": counts, "history": str(history) if history else None,
              "historical_sha": None, "matched_jobs": 0, "missing_jobs": sum(
                  counts[k] for k in ("dispatch_jobs", "build_jobs", "truth_prepare_jobs", "matrix_jobs")),
              "observed_matched_runner_minutes": None, "estimated_runner_minutes": None,
              "note": "Historical runner-active minutes, not billing-rounded minutes or wall time."}
    if history is None:
        return result
    old = production_sweep.read(history / "sweep.json")
    q.require(old["corpus"] == corpus and old.get("truth_mode") == mode
              and old.get("internal") is True and old.get("qualification") is True
              and not old.get("reuse_runs") and SHA.fullmatch(old["sha"]),
              "history must be an internal, unreused qualification of the same corpus/mode")
    report, _ = production_sweep.audit(history, corpus, corpora.CORPORA)
    q.require(report["status"] == "complete", "historical audit is not complete")
    old_slices = {}
    for s in old["slices"]:
        jobs, _ = production_sweep.planned([s])
        old_slices[frozenset(jobs)] = s
    values, overhead = {}, {}
    for r in production_sweep.read(history / "runs.json"):
        match = production_sweep.TITLE.fullmatch(r["display_title"])
        q.require(match, "history run title missing")
        group = match.groups()[:2]
        jobs = production_sweep.read(history / "jobs" / (str(r["id"]) + ".json"))["jobs"]
        keys = frozenset((*group, j["name"]) for j in jobs if j["name"].startswith("run ("))
        for j in jobs:
            if j.get("conclusion") != "success":
                continue
            d = sweep_weights.minutes(j)
            if d is None or d <= 0:
                continue
            if j["name"].startswith("run ("):
                values[(*group, j["name"])] = d
            elif keys in old_slices and (j["name"] == "build" or j["name"].startswith("truth_prepare (")):
                overhead.setdefault(signature(old_slices[keys]), {})[j["name"]] = d
    planned, _ = production_sweep.planned(slices)
    known = [values[k] for k in planned if k in values]
    for s in slices:
        observed = overhead.get(signature(s), {})
        if "build" in observed:
            known.append(observed["build"])
        if mode == "auto" and s["track"] == "decompile":
            known.extend(observed[k] for p in s["projects"]
                         if (k := f"truth_prepare ({p})") in observed)
    dispatch = production_sweep.read(history / "dispatch-jobs.json")["jobs"]
    if len(dispatch) == 1 and dispatch[0].get("conclusion") == "success":
        d = sweep_weights.minutes(dispatch[0])
        if d is not None and d > 0:
            known.append(d)
    result.update(historical_sha=old["sha"], matched_jobs=len(known),
                  missing_jobs=result["missing_jobs"] - len(known),
                  observed_matched_runner_minutes=round(sum(known), 2) if known else None)
    if result["missing_jobs"] == 0:
        result["estimated_runner_minutes"] = result["observed_matched_runner_minutes"]
    return result


def dispatch_argv(workflow, inputs):
    return ["workflow", "run", workflow, "-R", REPO, "--ref", "main",
            *itertools.chain.from_iterable(("-f", f"{k}={v}") for k, v in inputs.items())]


def preflight(expected):
    q.require(expected and SHA.fullmatch(expected), "--execute needs --expected-sha (full remote main SHA)")
    actual = get(f"repos/{REPO}/branches/main")["commit"]["sha"]
    local = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    dirty = subprocess.check_output(["git", "status", "--porcelain", "--untracked-files=no"], text=True)
    q.require(actual == expected == local and not dirty,
              "remote main, expected SHA and clean local HEAD must agree; refresh checkout first")
    return actual


def dispatch(args):
    meta, slices = matrix(args.corpus, args.total_parallel, args.tools)
    if args.execute and not args.tools:
        q.require(meta["language"] == "c", "non-C full A/B requires archived historical qualification evidence")
    inputs = {"corpus": args.corpus, "split": "", "tools": json.dumps(args.tools) if args.tools else "",
              "total_parallel": args.total_parallel, "qualification": "false" if args.tools else "true",
              "truth_mode": args.truth_mode, "reuse": "none"}
    plan = {"internal": True, "publishable": False, "ref": "main",
            "corpus_revision": meta["revision"], "expected_sha": args.expected_sha,
            "estimate": estimate(slices, args.corpus, args.truth_mode, args.history),
            "argv": ["gh", *dispatch_argv("sweep.yml", inputs)]}
    if args.execute:
        preflight(args.expected_sha)
        q.require(args.accept_jobs == plan["estimate"]["counts"]["matrix_jobs"],
                  "--accept-jobs must equal preview matrix job count")
        require_idle()
        # Do not retry an ambiguous mutation; the request might have succeeded.
        plan["dispatch_response"] = gh(*dispatch_argv("sweep.yml", inputs)).strip()
    emit(plan)
    return 0


def smoke(args):
    meta = corpora.load(args.corpus)
    pop = sweep_plan.population(corpora.directory(args.corpus) / "manifest.jsonl.gz")
    tools = q.strict_json(Path("ci/tools.json").read_text())
    q.require(args.arch in pop and args.project in pop[args.arch]
              and args.build in pop[args.arch][args.project], "project/build not in pinned corpus")
    q.require(args.tool in tools and tools[args.tool].get("decompile", True)
              and meta["language"] in tools[args.tool].get("languages", ["c"]), "unsupported decompile tool")
    q.require(sweep_plan.shards_of(tools, args.tool, args.arch) == 1,
              "sharded tools require a reviewed sweep; smoke is one unsharded job")
    inputs = {"corpus": args.corpus, "qualify_run": meta["qualify_run"], "projects": json.dumps([args.project]),
              "arch": args.arch, "tools": json.dumps([args.tool]), "builds": json.dumps([args.build]),
              "shards": '[""]', "track": "decompile", "max_parallel": "1", "internal": "true",
              "truth_mode": args.truth_mode, "reuse_runs": "[]"}
    argv = dispatch_argv("evaluate.yml", inputs)
    plan = {"internal": True, "publishable": False, "expected_sha": args.expected_sha,
            "corpus_revision": meta["revision"], "matrix_jobs": 1,
            "build_jobs": 1, "truth_prepare_jobs": int(args.truth_mode == "auto"), "argv": ["gh", *argv]}
    if args.execute:
        preflight(args.expected_sha)
        require_idle()
        plan["dispatch_response"] = gh(*argv).strip()
    emit(plan)
    return 0


def paginated(path, key):
    raw = api(path, "--paginate")
    decoder = json.JSONDecoder(object_pairs_hook=q.unique_object)
    pages = []
    while raw.strip():
        item, end = decoder.raw_decode(raw.lstrip())
        raw = raw.lstrip()[end:]
        pages.append(item)
    q.require(pages and all(p["total_count"] == pages[0]["total_count"] for p in pages),
              "pagination changed")
    items = [i for p in pages for i in p[key]]
    q.require(len(items) == pages[0]["total_count"] and len({i["id"] for i in items}) == len(items),
              "pagination incomplete or duplicate IDs")
    return items


def require_idle():
    for wf in ("sweep.yml", "evaluate.yml"):
        for status in ("queued", "in_progress", "waiting", "requested", "pending"):
            q.require(get(f"{API}/workflows/{wf}/runs?status={status}&per_page=1")["total_count"] == 0,
                      f"{wf} has {status} runs; wait before dispatch/retry")


def token():
    return os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN") or gh("auth", "token").strip()


def verified_manifest(sid, folder, auth):
    q.require(SWEEP.fullmatch(sid), "expected sweep ID <sha9>-<dispatch run ID>")
    rid = sid.split("-", 1)[1]
    fetch_artifacts.fetch_run(REPO, rid, folder, [f"sweep-{sid}"], [], auth, workers=1)
    path = folder / f"sweep-{sid}" / "sweep.json"
    s = production_sweep.read(path)
    q.require(s["id"] == sid and SHA.fullmatch(s["sha"]) and sid.startswith(s["sha"][:9] + "-")
              and s["internal"] is True and s["tag"] == f"internal/{sid}", "not a verified internal sweep")
    ids = [require_id(x) for x in s["runs"]]
    q.require(ids and len(ids) == len(set(ids)) == len(s["slices"]) and rid not in ids,
              "manifest has missing/duplicate runs")
    return path, s


def sweep_runs(s):
    docs = [run(rid) for rid in s["runs"]]
    for r in docs:
        match = production_sweep.TITLE.fullmatch(r["display_title"])
        q.require(match and match[3] == s["id"] and r["head_sha"] == s["sha"]
                  and r["event"] == "workflow_dispatch" and r["path"] == ".github/workflows/evaluate.yml"
                  and r["head_branch"] == s["tag"], "evaluate run identity does not match internal sweep")
    return docs


def artifact_map(slices, arch, track):
    result = {}
    for s in slices:
        if (s["arch"], s["track"]) != (arch, track):
            continue
        for p, t, b, sh in itertools.product(*(s[k] for k in ("projects", "tools", "builds", "shards"))):
            name = "run (" + ", ".join(x for x in (p, t, b, sh) if x) + ")"
            pref = "bound" if track == "boundaries" else "eval"
            result[name] = f"{pref}-{p}-{arch}-{t}" + (f"-{b}" if b else "") + (f"-s{sh}" if sh else "")
    return result


def attempt_jobs(r, attempt):
    return archive_sweep.job_pages(api(f"{API}/runs/{r['id']}/attempts/{attempt}/jobs?per_page=100",
                                       "--paginate"))


def run_jobs(r):
    # A failed-job retry exposes only rerun jobs in its attempt listing.
    # Preserve successful jobs from the earlier attempt, replacing a job only
    # when the same name occurs in a later attempt.
    q.require(type(r["run_attempt"]) is int and 1 <= r["run_attempt"] <= 2,
              "only first attempt and one failed-job retry are supported")
    latest = {}
    for attempt in range(1, r["run_attempt"] + 1):
        jobs = attempt_jobs(r, attempt)["jobs"]
        q.require(len({j["name"] for j in jobs}) == len(jobs), "duplicate job name in attempt")
        for j in jobs:
            q.require(str(j.get("run_id", r["id"])) == str(r["id"]), "job belongs to another run")
            latest[j["name"]] = j
    return list(latest.values())


def result_names(s, r, jobs):
    arch, track, _ = production_sweep.TITLE.fullmatch(r["display_title"]).groups()
    names = artifact_map(s["slices"], arch, track)
    observed = [j["name"] for j in jobs if j["name"].startswith("run (")]
    q.require(len(set(observed)) == len(observed) and all(n in names for n in observed),
              "run jobs do not match manifest matrix")
    candidates = [artifact_map([sl], arch, track) for sl in s["slices"]
                  if (sl["arch"], sl["track"]) == (arch, track)]
    exact = [m for m in candidates if set(m) == set(observed)]
    if len(exact) == 1:
        return exact[0]
    q.require(r["conclusion"] != "success", "successful run does not contain a complete single matrix slice")
    return {name: names[name] for name in observed}


def retry_preflight(s, r):
    jobs = run_jobs(r)
    names = result_names(s, r, jobs)
    arts = paginated(f"{API}/runs/{r['id']}/artifacts?per_page=100", "artifacts")
    existing = {a["name"] for a in arts}
    q.require(not any(a["expired"] for a in arts if a["name"] in {"bins", "revng-dist"}
                      or a["name"].startswith("truth-")), "retry dependency artifacts expired")
    conflicts = []
    for j in jobs:
        if j.get("conclusion") == "success":
            continue
        n = j["name"]
        if n in names and names[n] in existing:
            conflicts.append(names[n])
        elif n == "build" and existing & {"bins", "revng-dist"}:
            conflicts.append("build artifact")
        elif n.startswith("truth_prepare (") and "truth-" + n.removeprefix("truth_prepare (").removesuffix(")") in existing:
            conflicts.append("truth preparation artifact")
    q.require(not conflicts, f"retry may collide with immutable artifacts: {conflicts[:3]}; do not delete artifacts")


def sweep_operation(args):
    auth = token()
    q.require(auth, "GitHub authentication required")
    with tempfile.TemporaryDirectory(prefix="freshbench-internal-") as tmp:
        path, s = verified_manifest(args.sweep, Path(tmp), auth)
        docs = sweep_runs(s)
        report = {"sweep": s["id"], "sha": s["sha"], "corpus": s["corpus"],
                  "internal": True, "publishable": False, "runs": [brief(r) for r in docs],
                  "counts": dict(Counter(r.get("conclusion") or r["status"] for r in docs))}
        if args.command == "sweep-status":
            emit(report)
            return 0
        q.require(all(r["status"] == "completed" for r in docs), "wait for all evaluate runs to finish")
        if args.command == "resume":
            q.require(not s.get("qualification"), "qualification requires first-attempt evidence; start a new reviewed sweep")
            eligible = [str(r["id"]) for r in docs if r.get("conclusion") in DEAD and r["run_attempt"] == 1]
            report["candidate_failed_runs"] = eligible
            report["note"] = "Retry one failed run, once, only when no artifact collision; never redispatch sweep or delete artifacts."
            if args.run:
                q.require(args.run in eligible, "select a first-attempt failed run from the manifest")
                selected = next(r for r in docs if str(r["id"]) == args.run)
                retry_preflight(s, selected)
                report["retry_preflight"] = "passed"
            if args.execute:
                q.require(args.run in eligible, "--execute requires one eligible --run")
                require_idle()
                current = run(args.run)
                q.require(current["run_attempt"] == 1 and current["status"] == "completed"
                          and current["conclusion"] in DEAD, "run changed during preflight")
                report["retry_response"] = gh("run", "rerun", args.run, "--failed", "-R", REPO).strip()
            emit(report)
            return 0
        return collect(args, path, s, docs, auth, report)


def collect(args, path, s, docs, auth, report):
    q.require(not args.out.exists() and not args.out.is_symlink(), "new output directory required")
    if not args.metadata_only:
        q.require(args.max_bytes is not None and args.max_bytes > 0, "--max-bytes required for result collection")
    q.require(all(type(r["run_attempt"]) is int and 1 <= r["run_attempt"] <= 2 for r in docs),
              "only first attempt and one retry are supported")
    chosen = []
    missing = [str(r["id"]) for r in docs if r["conclusion"] != "success"]
    if not args.metadata_only:
        for r in docs:
            rid = str(r["id"])
            arts = paginated(f"{API}/runs/{rid}/artifacts?per_page=100", "artifacts")
            results = [a for a in arts if a["name"].startswith(("eval-", "bound-"))]
            names = [a["name"] for a in results]
            q.require(len(set(names)) == len(names), "duplicate result artifact names")
            expected = set(result_names(s, r, run_jobs(r)).values())
            q.require(set(names) <= expected, "unexpected result artifact outside the run matrix")
            if set(names) != expected and rid not in missing:
                missing.append(rid)
            for a in results:
                q.require(re.fullmatch(r"[A-Za-z0-9_.-]+", a["name"]) and
                          not a["expired"] and type(a["size_in_bytes"]) is int and a["size_in_bytes"] >= 0,
                          "unsafe/expired result artifact")
                chosen.append((rid, a))
        size = sum(a["size_in_bytes"] for _, a in chosen)
        q.require(size <= args.max_bytes, f"compressed result artifacts {size} bytes exceed cap {args.max_bytes}")
    else:
        size = 0
    # Do not silently mix attempts if another maintainer changed a run while
    # the collection was being planned.
    for r in docs:
        current = run(r["id"])
        q.require(current["status"] == "completed" and current["run_attempt"] == r["run_attempt"],
                  "run changed during collection preflight")
    archive_sweep.archive(REPO, path, args.out)
    archived = production_sweep.read(args.out / "runs.json")
    q.require({str(r["id"]): r["run_attempt"] for r in archived} ==
              {str(r["id"]): r["run_attempt"] for r in docs}, "run attempt changed during archive")
    # Canonical qualification archives remain latest-attempt and reject
    # retries. Store each attempt separately for internal recovery evidence.
    for r in docs:
        if r["run_attempt"] > 1:
            q.require(r["run_attempt"] == 2, "only one retry is supported")
            folder = args.out / "attempts" / str(r["id"])
            folder.mkdir(parents=True)
            for attempt in (1, 2):
                (folder / f"{attempt}.json").write_text(json.dumps(attempt_jobs(r, attempt), indent=2) + "\n")
    report.update(metadata_only=args.metadata_only, compressed_artifact_bytes=size,
                  artifacts=len(chosen), incomplete_runs=missing, status="metadata_archived")
    if not args.metadata_only:
        report["status"] = "partial"
        (args.out / "collection.json").write_text(json.dumps(report, indent=2) + "\n")
        for rid, a in chosen:
            fetch_artifacts.fetch_one(fetch_artifacts.API, REPO, a, args.out / "results" / rid,
                                      ["*records.jsonl.gz"], auth)
        report["status"] = "partial" if missing else "artifacts_archived"
    (args.out / "collection.json").write_text(json.dumps(report, indent=2) + "\n")
    emit(report)
    return int(bool(missing))


def positive(value):
    n = int(value)
    if n <= 0:
        raise argparse.ArgumentTypeError("must be positive")
    return n


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="command", required=True)
    d = sub.add_parser("dispatch", help="preview internal sweep; execute with explicit SHA and job count")
    e = sub.add_parser("estimate", help="offline historical runner-minute estimate")
    for x in (d, e):
        x.add_argument("--corpus", default="m1")
        x.add_argument("--total-parallel", type=int, choices=range(1, 41), default=40)
        x.add_argument("--tools", nargs="+", default=[])
        x.add_argument("--truth-mode", choices=("auto", "off"), default="auto")
        x.add_argument("--history", type=Path)
    s = sub.add_parser("smoke", help="preview/dispatch one internal matrix job")
    for k in ("corpus", "project", "arch", "build", "tool"):
        s.add_argument("--" + k, required=True)
    s.add_argument("--truth-mode", choices=("auto", "off"), default="auto")
    for x in (d, s):
        x.add_argument("--execute", action="store_true")
        x.add_argument("--expected-sha")
    d.add_argument("--accept-jobs", type=positive)
    st = sub.add_parser("status", help="one run's live metadata")
    st.add_argument("--run", required=True)
    for name in ("sweep-status", "resume", "collect"):
        x = sub.add_parser(name)
        x.add_argument("--sweep", required=True)
        if name == "resume":
            x.add_argument("--run")
            x.add_argument("--execute", action="store_true")
        if name == "collect":
            x.add_argument("--out", type=Path, required=True)
            x.add_argument("--metadata-only", action="store_true")
            x.add_argument("--max-bytes", type=positive)
    args = p.parse_args(argv)
    try:
        if args.command == "dispatch":
            return dispatch(args)
        if args.command == "smoke":
            return smoke(args)
        if args.command == "estimate":
            _, slices = matrix(args.corpus, args.total_parallel, args.tools)
            emit(estimate(slices, args.corpus, args.truth_mode, args.history))
        elif args.command == "status":
            emit(brief(run(args.run)))
        else:
            return sweep_operation(args)
        return 0
    except (ValueError, KeyError, TypeError, OSError, subprocess.SubprocessError, fetch_artifacts.FetchError) as exc:
        print(f"remote task refused: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
