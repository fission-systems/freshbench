#!/usr/bin/env python3
"""Where the sample section's other tools' outputs come from.

    sample_sweep.py WANT --sample S --registry R --out DIR --status FILE

WANT is `latest` or a sweep id (`<9 hex>-<run id>`). Downloads into DIR the
`eval-*` artifacts of the sample's projects and architectures (ci/sample_others.py)
and writes FILE:

    {"status": "complete" | "partial" | "none", "sweep": id | null,
     "reason": text, "missing": [...], "skipped": [...]}

* `latest`: the newest sweep whose evaluate runs all succeeded ("complete").
  Newer sweeps that are not are listed in `skipped`. None: status "none".
* an explicit id: that sweep only, never another. Only its successful runs are
  used; the others are listed in `missing` (arch and track) and the status is
  "partial". No fallback to an older sweep.
* a sweep whose manifest artifact is absent or expired is passed over (`latest`)
  or "none" (explicit id); any *other* failure to list or download (the
  "Egress is over the account limit" 503 included) discards what was fetched and gives status "none" with the reason:
  the caller then runs the tool under test alone, and the page says why. It
  never uses a part of the outputs it could not fetch.
The exit status is 0 unless WANT is malformed.
"""
import argparse
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

# Run as `python3 ci/sample_sweep.py` (how the workflows call every ci script),
# sys.path[0] is ci/, not the repository root, so `ci.` imports need the root.
if __package__ in (None, ""):
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from ci.sample_others import registered_tools, select, wanted_pairs  # noqa: E402

SWEEP_ID = re.compile(r"[0-9a-f]{9}-[0-9]+")
TITLE = re.compile(r"^evaluate (\S+) (\S+)")


def run_label(run):
    m = TITLE.match(run.get("display_title") or "")
    what = f"{m.group(1)} {m.group(2)}" if m else f"run {run['id']}"
    return f"{what} (run {run['id']}, {run.get('conclusion') or run.get('status')})"


def inspect(repo, sweep, get, manifest):
    """(runs that succeeded, labels of those that did not) of a sweep; None without a manifest."""
    m = manifest(sweep)
    if not m:
        return None
    ok, bad = [], []
    for r in m["runs"]:
        if not re.fullmatch(r"[0-9]+", str(r)):
            raise ValueError(f"bad run id in the manifest of sweep {sweep}")
        run = get([f"repos/{repo}/actions/runs/{r}"])
        if run.get("conclusion") == "success":
            ok.append(str(r))
        else:
            bad.append(run_label(run))
    return ok, bad


def resolve(want, repo, get, manifest):
    """The sweep to use: {"status", "sweep", "runs", "reason", "missing", "skipped"}."""
    out = {"status": "none", "sweep": None, "runs": [], "reason": "", "missing": [], "skipped": []}
    if want == "latest":
        refs = get([f"repos/{repo}/git/matching-refs/tags/sweep/"])
        ids = sorted((r["ref"].removeprefix("refs/tags/sweep/") for r in refs
                      if SWEEP_ID.fullmatch(r["ref"].removeprefix("refs/tags/sweep/"))),
                     key=lambda i: int(i.split("-")[1]), reverse=True)
        for sweep in ids:
            got = inspect(repo, sweep, get, manifest)
            if got is None:
                out["skipped"].append(f"{sweep} (no manifest)")
            elif got[1]:
                out["skipped"].append(f"{sweep} (not every evaluate run succeeded)")
            else:
                out.update(status="complete", sweep=sweep, runs=got[0])
                return out
        out["reason"] = (f"no sweep has every evaluate run successful ({len(ids)} sweep(s) checked)")
        return out
    got = inspect(repo, want, get, manifest)
    if got is None:
        out["reason"] = f"sweep {want} has no manifest"
        return out
    ok, bad = got
    if not ok:
        out.update(sweep=want, missing=bad, reason=f"no evaluate run of sweep {want} succeeded")
        return out
    out.update(status="partial" if bad else "complete", sweep=want, runs=ok, missing=bad)
    return out


def fetch(want, repo, sample_lines, registry, out_dir, get, manifest, download):
    """Resolve and download; the status record. Any failure gives status none."""
    try:
        plan = resolve(want, repo, get, manifest)
        if plan["status"] == "none":
            return plan
        arts = []
        for r in plan["runs"]:
            for a in get([f"repos/{repo}/actions/runs/{r}/artifacts?per_page=100"]).get("artifacts", []):
                if a["name"].startswith("eval-") and not a.get("expired"):
                    arts.append({"run": r, "name": a["name"]})
        wanted = select(arts, wanted_pairs(sample_lines), registered_tools(registry))
        if not wanted:
            plan.update(status="none", reason=f"sweep {plan['sweep']} has no output for the sample in its artifacts "
                                              "(expired, or the runs are not the decompile track)")
            return plan
        try:
            for run, name in wanted:
                download(run, repo, name, Path(out_dir) / name)
        except Exception:
            shutil.rmtree(out_dir, ignore_errors=True)
            raise
        return plan
    except Exception as e:  # a 503 "Egress is over the account limit" lands here
        shutil.rmtree(out_dir, ignore_errors=True)
        first = (getattr(e, "stderr", None) or str(e) or type(e).__name__).strip().splitlines()
        return {"status": "none", "sweep": None, "runs": [], "missing": [], "skipped": [],
                "reason": f"fetching the sweep's outputs failed: {first[0][:200] if first else type(e).__name__}"}


def gh_get(args):
    r = subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True)
    return json.loads(r.stdout)


def manifest_reader(repo, get, download):
    """`manifest(sweep)` for resolve(): the sweep's manifest, or None only when the
    artifact is genuinely gone (not listed, or listed as expired). Every other
    failure (503, network, auth, a download that fails or leaves no manifest)
    raises, so the run ends in status none with the reason and never mistakes
    "could not fetch" for "does not exist"."""
    import tempfile

    def manifest(sweep):
        name = f"sweep-{sweep}"
        listing = get([f"repos/{repo}/actions/runs/{sweep.split('-')[1]}/artifacts?name={name}"]).get("artifacts", [])
        if not any(a.get("name") == name and not a.get("expired") for a in listing):
            return None
        with tempfile.TemporaryDirectory() as tmp:
            download(sweep.split("-")[1], repo, name, tmp)
            f = Path(tmp) / "sweep.json"
            if not f.is_file():
                raise RuntimeError(f"the artifact {name} has no sweep.json")
            return json.loads(f.read_text())
    return manifest


def gh_download(run, repo, name, dest):
    for attempt in range(3):
        r = subprocess.run(["gh", "run", "download", str(run), "-R", repo, "-n", name, "-D", str(dest)],
                           capture_output=True, text=True)
        if r.returncode == 0:
            return
        if attempt == 2:
            raise subprocess.CalledProcessError(r.returncode, "gh run download", stderr=r.stderr)


def main(argv):
    import os
    ap = argparse.ArgumentParser()
    ap.add_argument("want")
    ap.add_argument("--sample", required=True)
    ap.add_argument("--registry", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--status", required=True)
    a = ap.parse_args(argv[1:])
    if a.want != "latest" and not SWEEP_ID.fullmatch(a.want):
        print("sweep: latest or a sweep id", file=sys.stderr)
        return 1
    repo = os.environ["GITHUB_REPOSITORY"]
    status = fetch(a.want, repo, Path(a.sample).read_text().splitlines(), json.loads(Path(a.registry).read_text()),
                   a.out, gh_get, manifest_reader(repo, gh_get, gh_download), gh_download)
    Path(a.status).write_text(json.dumps(status, indent=1, sort_keys=True) + "\n")
    print(f"other tools' outputs: {status['status']}"
          + (f" (sweep {status['sweep']})" if status["sweep"] else "") + (f": {status['reason']}" if status["reason"] else ""))
    for m in status["missing"]:
        print(f"  missing: {m}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
