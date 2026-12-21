#!/usr/bin/env python3
"""Qualification of the d1 candidates (docs/rfc-dynamic-analysis.md 4.1 and 4.4), under the
rule in selection/d1/rule.json. No candidate is picked by hand: every M1 stripped binary of
the rule's builds that is a program is tried, in the rule's hash order, with the rule's argv
and inputs, and every verdict is kept.

    qualify.py run --rule R --arch A --compiler C --host H --image IMG --freshbench FB
                   --data DIR --out DIR [--jobs N] [--limit K]
    qualify.py decide --rule R --freshbench FB --out DIR HOSTDIR...

`--limit K` tries only the first K candidates, on any host: a local trial, never a
qualification (its rows say "partial", and `decide` refuses them).

`run` is one host's half of the gate for one (arch, compiler): it fetches each candidate and
its unstripped twin from the pinned revision (refused unless the sha256 is the manifest's),
then for each program

  1. a count run (`run.py --count`) with a stop at every function start of the twin
     (`freshbench dynamic starts`): the program must exit 0 under the budget, offline,
     single-threaded, with no signal handler and no unpinned source;
  2. the stops (`freshbench dynamic stops`, RFC 4.4, N from the rule);
  3. the reference run with those stops, held to the same gates.

It writes DIR/host.jsonl (one row per candidate, its verdict and, when it passed, its stops)
and both records of every program it ran. `decide` reads the hosts' directories and admits a
workload only when every host of the rule measured it, chose the same stops and wrote the same
normalised truth (`freshbench dynamic same-truth`) in both runs. It writes
DIR/qualification.jsonl (every candidate, its verdict) and DIR/workloads.jsonl (the qualified
workloads, the input of the d1 manifest).

Refuses to start while FRESHBENCH_SENTRY, FISSION_SENTRY or SENTRY_DSN is set (run.py
executes the workloads).
"""
import argparse
import concurrent.futures
import gzip
import hashlib
import importlib.machinery
import importlib.util
import json
import os
import struct
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))


def _load(name, path):
    spec = importlib.util.spec_from_loader(name, importlib.machinery.SourceFileLoader(name, path))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


runner = _load("fb_dynamic_runner", os.path.join(HERE, "run.py"))
fetcher = _load("fb_re_truth_fetch", os.path.join(ROOT, "ci", "re_truth_fetch.py"))


def order_key(sha256):
    return hashlib.sha256(("freshbench-d1/" + sha256).encode()).hexdigest()


def candidates(rule, manifest, arch, compiler):
    """The rule's candidates on one (arch, compiler): stripped binaries of its configs with
    their unstripped twins, in hash order."""
    by_path = {e["path"]: e for e in manifest if "path" in e}
    out = []
    for e in manifest:
        if (e.get("kind") != "stripped" or e.get("arch") != arch or e.get("compiler") != compiler
                or e.get("config") not in rule["configs"]):
            continue
        twin = "binaries/" + e["path"].split("/", 1)[1]
        t = by_path.get(twin)
        if t is None or t.get("kind") != "binary":
            raise SystemExit(f"{e['path']}: the manifest has no unstripped twin {twin}")
        k = order_key(e["sha256"])
        out.append({"key": k[:16], "stripped": e["path"], "sha256": e["sha256"], "twin": twin,
                    "twin_sha256": t["sha256"], "arch": arch, "compiler": compiler,
                    "config": e["config"], "project": e.get("project"), "_order": k})
    out.sort(key=lambda c: c["_order"])
    for c in out:
        del c["_order"]
    return out


def is_program(path):
    """An ELF file the loader runs: ET_EXEC, or anything with a PT_INTERP."""
    with open(path, "rb") as f:
        h = f.read(20)
    if h[:4] != b"\x7fELF" or h[5] != 1:
        return False
    return struct.unpack_from("<H", h, 16)[0] == 2 or runner.elf_interp(path) is not None


def host_verdict(run, record):
    """The first gate one run failed, or "measured"."""
    if run.get("timed_out") or run.get("program_exit") is None:
        return "timed_out"
    lines = record.splitlines()
    if not lines or not lines[-1].startswith("E "):
        return "incomplete_record"
    for line in lines:
        f = line.split(" ")
        if f[0] == "G":
            return "untrusted:" + (f[1] if len(f) > 1 else "")
        if f[0] == "N":
            return "not_measured:" + (f[1] if len(f) > 1 else "")
    if run["program_exit"] != 0:
        return "exit:%d" % run["program_exit"]
    return "measured"


def decide_one(hosts, rows, same):
    """The verdict of one candidate from every host's row. `same(a, b)` compares two
    records' normalised truth and returns None or the first difference."""
    for h in hosts:
        if h not in rows:
            return "infrastructure:no_result_from_" + h
    for h in hosts:
        if rows[h]["verdict"] != "measured":
            return "%s:%s" % (h, rows[h]["verdict"])
    first = rows[hosts[0]]
    for h in hosts[1:]:
        if rows[h]["stops"] != first["stops"]:
            return "hosts_disagree:stops"
        for run in ("count", "reference"):
            d = same(first[run], rows[h][run])
            if d is not None:
                return "hosts_disagree:%s:%s" % (run, d)
    return "qualified"


BASE = ("key", "stripped", "sha256", "twin", "twin_sha256", "arch", "compiler", "config", "project")


def decide_rows(hosts, cands, rows, same):
    """A verdict for every candidate of the rule, in its order: the denominator is the rule's
    candidates, never the results that came back. `rows` maps key -> host -> row."""
    known = {c["key"] for c in cands}
    stray = sorted(set(rows) - known)
    if stray:
        raise SystemExit(f"results for candidates the rule does not have: {stray[:5]}")
    out = []
    for c in cands:
        per = rows.get(c["key"], {})
        verdict = decide_one(hosts, per, same)
        r = dict({k: c[k] for k in BASE if k in c}, verdict=verdict,
                 hosts={h: per[h]["verdict"] for h in sorted(per)})
        if verdict == "qualified":
            r["stops"] = per[hosts[0]]["stops"]
            r["icount"] = per[hosts[0]]["icount"]
        out.append(r)
    return out


def _read(path):
    with open(path, "r", errors="replace") as f:
        return f.read()


def _run_once(a, c, stops, out, count):
    cmd = [sys.executable, os.path.join(HERE, "run.py"), "--image", a.image,
           "--binary", os.path.join(a.data, c["stripped"]), "--arch", c["arch"],
           "--stops", stops, "--budget", str(a.rule["budget"]), "--out", out,
           "--wall-timeout", str(a.rule["wall_timeout_s"])]
    for i in a.rule["inputs"]:
        cmd += ["--input", i]
    if count:
        cmd.append("--count")
    r = subprocess.run(cmd + ["--", *a.rule["argv"]], stdout=subprocess.PIPE,
                       stderr=subprocess.STDOUT, text=True)
    if r.returncode != 0 or not os.path.exists(os.path.join(out, "run.json")):
        return "infrastructure:run.py " + " ".join(r.stdout.strip().splitlines()[-1:])[:200]
    return host_verdict(json.loads(_read(os.path.join(out, "run.json"))),
                        _read(os.path.join(out, "truth.rec")))


def evaluate(a, c):
    row = dict(c, host=a.host)
    d = os.path.join(a.out, c["key"])
    stripped = os.path.join(a.data, c["stripped"])
    if not is_program(stripped):
        return dict(row, verdict="not_a_program")
    r = subprocess.run([a.freshbench, "dynamic", "starts", "--twin", os.path.join(a.data, c["twin"])],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if r.returncode != 0:
        return dict(row, verdict="infrastructure:starts " + r.stderr.strip()[-200:])
    starts = r.stdout.strip()
    if not starts:
        return dict(row, verdict="no_function_start")
    v = _run_once(a, c, starts, os.path.join(d, "count"), True)
    if v != "measured":
        return dict(row, verdict=v)
    r = subprocess.run([a.freshbench, "dynamic", "stops", "--count", os.path.join(d, "count", "truth.rec"),
                        "--twin", os.path.join(a.data, c["twin"]), "--binary", stripped,
                        "--n", str(a.rule["n"])],
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if r.returncode != 0:
        return dict(row, verdict="infrastructure:stops " + r.stderr.strip()[-200:])
    sel = json.loads(r.stdout)
    if sel["functions_entered"] == 0:
        return dict(row, verdict="no_function_entered")
    stops = ",".join(sel["stops"])
    v = _run_once(a, c, stops, os.path.join(d, "reference"), False)
    if v != "measured":
        return dict(row, verdict="reference:" + v)
    end = _read(os.path.join(d, "reference", "truth.rec")).splitlines()[-1].split(" ")
    return dict(row, verdict="measured", stops=sel["stops"], functions_entered=sel["functions_entered"],
                icount=int(end[1]), count=os.path.join(c["key"], "count", "truth.rec"),
                reference=os.path.join(c["key"], "reference", "truth.rec"))


def load_rule(path):
    with open(path) as f:
        return json.load(f)


def cmd_run(a):
    runner.refuse_telemetry()
    a.rule = load_rule(a.rule)
    if a.host not in a.rule["hosts"] and a.limit is None:
        raise SystemExit(f"{a.host} is no host of the rule")
    with gzip.open(os.path.join(ROOT, a.rule["source"]["manifest"]), "rt") as f:
        manifest = [json.loads(line) for line in f if line.strip()]
    cs = candidates(a.rule, manifest, a.arch, a.compiler)
    if a.limit is not None:
        cs = cs[:a.limit]
    for c in cs:
        for p, sha in ((c["stripped"], c["sha256"]), (c["twin"], c["twin_sha256"])):
            fetcher.fetch(a.rule["source"]["revision"], p, sha, a.data)
    os.makedirs(a.out, exist_ok=True)
    with concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs) as pool:
        rows = list(pool.map(lambda c: evaluate(a, c), cs))
    if a.limit is not None:
        rows = [dict(r, partial=True) for r in rows]
    with open(os.path.join(a.out, "host.jsonl"), "w") as f:
        for row in rows:
            f.write(json.dumps(row, sort_keys=True) + "\n")
    tally = {}
    for row in rows:
        v = row["verdict"].split(":")[0]
        tally[v] = tally.get(v, 0) + 1
    print(json.dumps({"host": a.host, "arch": a.arch, "compiler": a.compiler, "candidates": len(rows),
                      "verdicts": tally}, sort_keys=True))
    return 0


def cmd_decide(a):
    rule = load_rule(a.rule)
    hosts = rule["hosts"]
    rows = {}
    for d in a.dirs:
        for line in _read(os.path.join(d, "host.jsonl")).splitlines():
            row = json.loads(line)
            if row.get("partial"):
                raise SystemExit(f"{d} is a trial run (--limit), not a qualification")
            for k in ("count", "reference"):
                if k in row:
                    row[k] = os.path.join(d, row[k])
            rows.setdefault(row["key"], {})[row["host"]] = row

    with gzip.open(os.path.join(ROOT, rule["source"]["manifest"]), "rt") as f:
        manifest = [json.loads(line) for line in f if line.strip()]
    cands = [c for arch in rule["arches"] for comp in rule["compilers"]
             for c in candidates(rule, manifest, arch, comp)]

    def same(x, y):
        r = subprocess.run([a.freshbench, "dynamic", "same-truth", x, y],
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        if r.returncode == 0:
            return None
        return (r.stdout.strip() or r.stderr.strip()).splitlines()[-1][:300]

    out = decide_rows(hosts, cands, rows, same)
    os.makedirs(a.out, exist_ok=True)
    run_id = os.environ.get("GITHUB_RUN_ID")
    tally = {}
    with open(os.path.join(a.out, "qualification.jsonl"), "w") as q, \
            open(os.path.join(a.out, "workloads.jsonl"), "w") as w:
        for r in out:
            q.write(json.dumps({k: v for k, v in dict(r, run_id=run_id).items()
                                if k not in ("stops", "icount")}, sort_keys=True) + "\n")
            v = r["verdict"].split(":")[0]
            tally[v] = tally.get(v, 0) + 1
            if r["verdict"] == "qualified":
                w.write(json.dumps({**{k: r[k] for k in BASE}, "argv": rule["argv"], "inputs": rule["inputs"],
                                    "budget": rule["budget"], "n": rule["n"], "stops": r["stops"],
                                    "icount": r["icount"]}, sort_keys=True) + "\n")
    print(json.dumps({"candidates": len(out), "verdicts": tally}, sort_keys=True))
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    for k in ("rule", "arch", "compiler", "host", "image", "freshbench", "data", "out"):
        r.add_argument("--" + k, required=True)
    r.add_argument("--jobs", type=int, default=2)
    r.add_argument("--limit", type=int, help="a local trial: only the first K candidates")
    d = sub.add_parser("decide")
    for k in ("rule", "freshbench", "out"):
        d.add_argument("--" + k, required=True)
    # none: no shard left a result; every candidate still gets a verdict
    d.add_argument("dirs", nargs="*")
    a = ap.parse_args(argv)
    return cmd_run(a) if a.cmd == "run" else cmd_decide(a)


if __name__ == "__main__":
    sys.exit(main())
