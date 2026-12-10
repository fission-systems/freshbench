#!/usr/bin/env python3
"""Audit archived full-sweep run/job evidence, then compare compatible pairs.

Read-only and offline: no dispatch, retries, publication, or inferred timings.
"""
import argparse
from collections import Counter
from datetime import datetime
import hashlib
import itertools
import json
from pathlib import Path
import re
import sys

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci import corpora, performance_qualify as q, sweep_plan

TITLE = re.compile(r"^evaluate (\S+) (\S+) \[sweep ([^\]]+)\]$")
SHA = re.compile(r"[0-9a-f]{40}")


def read(path):
    return q.strict_json(path.read_text())


def planned(slices):
    jobs = set()
    groups = Counter()
    for s in slices:
        group = (s["arch"], s["track"])
        groups[group] += 1
        dimensions = [s["projects"], s["tools"], s["builds"], s["shards"]]
        q.require(all(isinstance(d, list) and d and all(isinstance(x, str) for x in d)
                      and len(set(d)) == len(d) for d in dimensions), "invalid matrix dimensions")
        for parts in itertools.product(*dimensions):
            # GitHub omits the empty build/shard matrix values from job names.
            name = "run (" + ", ".join(x for x in parts if x) + ")"
            key = (*group, name)
            q.require(key not in jobs, f"duplicate planned matrix job: {key}")
            jobs.add(key)
    q.require(jobs, "empty sweep matrix")
    return jobs, groups


def timestamp(value):
    t = datetime.fromisoformat(value.replace("Z", "+00:00"))
    q.require(t.tzinfo is not None, "timestamp without timezone")
    return t


def audit(directory, corpus, corpora_dir):
    meta = corpora.load(corpus, corpora_dir)
    sweep = read(directory / "sweep.json")
    runs = read(directory / "runs.json")
    q.require(sweep["corpus"] == corpus and str(sweep["qualify_run"]) == meta["qualify_run"]
              and SHA.fullmatch(sweep["sha"]), "sweep does not match registered corpus")
    q.require(type(sweep["internal"]) is bool and isinstance(sweep["reuse_runs"], list),
              "invalid sweep provenance")
    expected, groups = planned(sweep["slices"])
    ids = {str(x) for x in sweep["runs"]}
    q.require(ids and all(x.isdigit() for x in ids) and len(ids) == len(sweep["runs"]),
              "invalid/duplicate/empty sweep run ids")
    observed, run_groups = set(), Counter()
    issues = []
    outcomes = Counter()
    seen = set()
    matrix_intervals, all_intervals = [], []
    job_ids = set()
    evidence_hashes = {"sweep.json": q.sha(directory / "sweep.json"),
                       "runs.json": q.sha(directory / "runs.json")}
    for run in runs:
        rid = str(run["id"])
        q.require(rid in ids and rid not in seen, f"unlisted/duplicate run: {rid}")
        seen.add(rid)
        m = TITLE.fullmatch(run["display_title"])
        q.require(m and m[3] == sweep["id"] and run["head_sha"] == sweep["sha"],
                  f"wrong sweep run identity: {rid}")
        group = m[1], m[2]
        run_groups[group] += 1
        outcomes[run.get("conclusion") or run["status"]] += 1
        if run["status"] != "completed" or run.get("conclusion") != "success":
            issues.append(f"run {rid}: {run['status']}/{run.get('conclusion')}")
        if run.get("run_attempt") != 1:
            issues.append(f"run {rid}: retry history not included")
        path = directory / "jobs" / (rid + ".json")
        if not path.is_file():
            issues.append(f"run {rid}: no job evidence")
            continue
        evidence_hashes[f"jobs/{rid}.json"] = q.sha(path)
        listing = read(path)
        jobs = listing["jobs"]
        q.require(len(jobs) == listing["total_count"], f"run {rid}: job pagination incomplete")
        for j in jobs:
            jid = j["id"]
            q.require(jid not in job_ids, f"duplicate job id: {jid}")
            job_ids.add(jid)
            if j.get("run_id") is not None:
                q.require(str(j["run_id"]) == rid, f"job belongs to another run: {jid}")
            matrix = j["name"].startswith("run (")
            if matrix:
                key = (*group, j["name"])
                q.require(key in expected and key not in observed, f"unknown/duplicate matrix job: {key}")
                observed.add(key)
            if j["status"] != "completed" or j.get("conclusion") != "success":
                issues.append(f"job {jid}: {j['status']}/{j.get('conclusion')}")
                continue
            if not j.get("started_at") or not j.get("completed_at"):
                issues.append(f"job {jid}: missing timing")
                continue
            start, end = timestamp(j["started_at"]), timestamp(j["completed_at"])
            q.require(end >= start, f"negative job duration: {jid}")
            all_intervals.append((start, end))
            if matrix:
                matrix_intervals.append((start, end))
    if seen != ids:
        issues.append(f"{len(ids - seen)} missing evaluate runs")
    if run_groups != groups:
        issues.append("run-group counts differ from planned slices")
    if observed != expected:
        issues.append(f"{len(expected - observed)} missing planned matrix jobs")
    # No makespan or speed claim when the denominator is incomplete. Count
    # observed jobs so a cancelled sweep remains visibly incomplete.
    result = dict(corpus=corpus, revision=meta["revision"], manifest_sha256=meta["manifest_sha256"],
                  qualify_run=meta["qualify_run"], sweep=sweep["id"], commit=sweep["sha"],
                  internal=True, publishable=False, source_internal=sweep["internal"],
                  reuse_runs=sweep["reuse_runs"], status="blocked",
                  runs_expected=len(ids), runs_observed=len(seen), run_outcomes=dict(outcomes),
                  matrix_jobs_expected=len(expected), matrix_jobs_observed=len(observed),
                  evidence_sha256=evidence_hashes, issues=issues)
    # A successful subset is not necessarily a full sweep. Replay the
    # default registered plan using the registry archived at the run revision.
    registry_path = directory / "tools.json"
    result["full_plan_verified"] = False
    if registry_path.is_file():
        registry = read(registry_path)
        manifest = corpora.directory(corpus, corpora_dir) / "manifest.jsonl.gz"
        full, _ = planned(sweep_plan.plan(sweep_plan.population(manifest), registry,
                                           meta["split"], total=max(40, len(sweep["slices"])),
                                           arches=meta["arches"]))
        result["full_plan_verified"] = expected == full
        result["registry_sha256"] = q.sha(registry_path)
        result["registry_tools"] = sorted(set(sweep_plan.tools_for(registry, "boundaries")))
    if not result["full_plan_verified"]:
        issues.append("missing archived registry or matrix is not the full registered plan")
    if not issues:
        result["status"] = "complete"
        def minutes(items):
            return sum((b - a).total_seconds() for a, b in items) / 60
        result.update(matrix_runner_minutes=minutes(matrix_intervals),
                      all_job_runner_minutes=minutes(all_intervals),
                      job_span_seconds=(max(b for _, b in all_intervals) -
                                        min(a for a, _ in all_intervals)).total_seconds())
    return result, expected


def compare(base, head, corpus, corpora_dir, base_env, head_env):
    a, ap = audit(base, corpus, corpora_dir)
    b, bp = audit(head, corpus, corpora_dir)
    result = dict(internal=True, publishable=False, baseline=a, candidate=b, status="blocked")
    problems = []
    if a["status"] != "complete" or b["status"] != "complete":
        problems.append("both sweeps must account for every successful planned job")
    if not a["full_plan_verified"] or not b["full_plan_verified"]:
        problems.append("both sweeps need archived registries and the full registered matrix")
    if a.get("registry_tools") != b.get("registry_tools"):
        problems.append("registered sweep tools differ")
    if a["commit"] == b["commit"] or a["sweep"] == b["sweep"]:
        problems.append("distinct revisions and sweeps required")
    if ap != bp:
        problems.append("matrix job population differs")
    if a["reuse_runs"] or b["reuse_runs"]:
        problems.append("cold tool execution comparison requires no reused outputs")
    # Caller supplies reviewed environment evidence from actual job provenance
    # (tool versions/digests, runner image, limits and budget); matching bytes
    # do not imply that a fabricated file is genuine.
    if not base_env or not head_env:
        problems.append("reviewed environment evidence missing")
    else:
        ae, be = read(base_env), read(head_env)
        required = {"tool_identities", "runner_image", "timeout_policy", "ged_budget"}
        if not isinstance(ae, dict) or not isinstance(be, dict) or not required <= ae.keys() or ae != be:
            problems.append("environment evidence differs or is incomplete")
        elif (not isinstance(ae["tool_identities"], dict) or
              set(ae["tool_identities"]) != set(a.get("registry_tools", [])) or
              not all(ae[k] for k in required)):
            problems.append("environment does not identify every registered sweep tool")
        else:
            result["environment_sha256"] = hashlib.sha256(
                json.dumps(ae, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    if a["status"] == b["status"] == "complete" and any(
            x[k] <= 0 for x in (a, b) for k in ("job_span_seconds", "all_job_runner_minutes")):
        problems.append("zero sweep duration")
    if problems:
        result["issues"] = problems
    else:
        result["status"] = "complete_observed_comparison"
        result["job_span_ratio"] = a["job_span_seconds"] / b["job_span_seconds"]
        result["runner_minutes_ratio"] = a["all_job_runner_minutes"] / b["all_job_runner_minutes"]
    return result


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="command", required=True)
    a = sub.add_parser("audit")
    a.add_argument("--evidence", type=Path, required=True)
    c = sub.add_parser("compare")
    for name in ("baseline", "candidate"):
        c.add_argument("--" + name, type=Path, required=True)
        c.add_argument("--" + name + "-environment", type=Path)
    for s in (a, c):
        s.add_argument("--corpus", required=True)
        s.add_argument("--corpora", type=Path, default=corpora.CORPORA)
        s.add_argument("--out", type=Path, required=True)
    args = p.parse_args(argv)
    try:
        if args.command == "audit":
            result, _ = audit(args.evidence, args.corpus, args.corpora)
        else:
            result = compare(args.baseline, args.candidate, args.corpus, args.corpora,
                             args.baseline_environment, args.candidate_environment)
        with args.out.open("x") as f:
            json.dump(result, f, indent=2, allow_nan=False)
            f.write("\n")
        print(json.dumps({k: v for k, v in result.items() if k not in ("issues", "baseline", "candidate")}, indent=2))
        return int(result["status"] == "blocked")
    except (OSError, ValueError, KeyError, TypeError, ZeroDivisionError) as e:
        print(f"sweep qualification failed: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
