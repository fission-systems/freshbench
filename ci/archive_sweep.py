#!/usr/bin/env python3
"""Archive read-only, fully paginated GitHub run/job metadata for sweep audits."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import sys

if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from ci import performance_qualify as q


def write(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def api(endpoint, *args):
    return subprocess.check_output(["gh", "api", endpoint, *args], text=True)


def job_pages(raw):
    # gh 2.46 (and newer versions) emits consecutive JSON objects with
    # --paginate. Decode the full stream; do not assume one line per page.
    decoder = json.JSONDecoder(object_pairs_hook=q.unique_object)
    pages = []
    while raw.strip():
        item, end = decoder.raw_decode(raw.lstrip())
        raw = raw.lstrip()[end:]
        pages.append(item)
    q.require(pages and all(isinstance(p, dict) for p in pages), "no paginated job response")
    total = pages[0]["total_count"]
    q.require(type(total) is int and total >= 0 and all(p["total_count"] == total for p in pages),
              "job count changed during pagination")
    jobs = [j for p in pages for j in p["jobs"]]
    q.require(len(jobs) == total and len({j["id"] for j in jobs}) == total,
              "incomplete or duplicate paginated jobs")
    return dict(total_count=total, jobs=jobs)


def archive(repo, manifest, out, fetch=api):
    sweep = q.strict_json(manifest.read_text())
    q.require(re.fullmatch("[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repo)
              and re.fullmatch("[0-9a-f]{40}", sweep["sha"])
              and re.fullmatch("[0-9a-f]{9}-[0-9]+", sweep["id"])
              and sweep["id"].startswith(sweep["sha"][:9] + "-"), "invalid sweep identity")
    ids = [str(x) for x in sweep["runs"]]
    dispatch = sweep["id"].split("-", 1)[1]
    q.require(ids and len(set(ids)) == len(ids) and all(x.isdigit() for x in ids)
              and dispatch not in ids, "invalid run ids")
    q.require(not out.exists(), "archive directory must be new")
    (out / "jobs").mkdir(parents=True)
    (out / "sweep.json").write_bytes(manifest.read_bytes())
    runs = []
    for rid in [dispatch, *ids]:
        url = f"repos/{repo}/actions/runs/{rid}"
        run = q.strict_json(fetch(url))
        q.require(str(run["id"]) == rid and run["head_sha"] == sweep["sha"], "wrong run identity")
        attempt = run["run_attempt"]
        q.require(type(attempt) is int and attempt >= 1, "invalid run attempt")
        jobs = job_pages(fetch(f"{url}/attempts/{attempt}/jobs?per_page=100", "--paginate"))
        if rid == dispatch:
            write(out / "dispatch.json", run)
            write(out / "dispatch-jobs.json", jobs)
        else:
            runs.append(run)
            write(out / "jobs" / f"{rid}.json", jobs)
    write(out / "runs.json", runs)
    registry = fetch(f"repos/{repo}/contents/ci/tools.json?ref={sweep['sha']}",
                     "-H", "Accept: application/vnd.github.raw+json")
    q.require(isinstance(q.strict_json(registry), dict), "invalid archived registry")
    (out / "tools.json").write_text(registry)
    return len(runs)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--repo", required=True)
    p.add_argument("--manifest", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    try:
        print(f"archived {archive(args.repo, args.manifest, args.out)} evaluate runs")
        return 0
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as e:
        print(f"archive failed: {e}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
