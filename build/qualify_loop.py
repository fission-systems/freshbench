#!/usr/bin/env python3
"""Walk an ordered candidate list (selection/enumerate_lang.py + exclude.py) and qualify projects.

usage: qualify_loop.py <lang> <candidates.json> <first-index> <want> <min-functions> <max-functions> [max-size-kb]
Candidates are tried strictly in list (sha256) order; the first `want` that pass
`lang_pilot.py qualify` are kept. A candidate larger than max-size-kb (default 51200 = 50 MB, a
pilot-only build-time cap fixed before the first try) is recorded as skipped, not tried.
Appends one JSON line per candidate to <out>/qualification-<lang>.jsonl. Static only.
"""
import json, os, subprocess, sys

lang, cand, first, want, need, fmax = sys.argv[1:7]
cap = int(sys.argv[7]) if len(sys.argv) > 7 else 51200
root = os.environ.get("FB_ROOT", os.path.expanduser("~/fb/work"))
log = f"{root}/qualification-{lang}.jsonl"
repos = json.load(open(cand))["repos"]
got = 0
for i, r in enumerate(repos[int(first):], int(first)):
    if got >= int(want):
        break
    rec = {"index": i, "repo": r["full_name"], "hash": r["hash"], "license": r["license"], "stars": r["stars"]}
    if r["size_kb"] > cap:
        rec["result"] = "skipped_size"; rec["size_kb"] = r["size_kb"]
    else:
        sha = subprocess.run(["git", "ls-remote", f"https://github.com/{r['full_name']}", "HEAD"],
                             capture_output=True, text=True).stdout.split("\t")[0]
        if not sha:
            rec["result"] = "no_head"
        else:
            p = subprocess.run([sys.executable, os.path.join(os.path.dirname(__file__), "lang_pilot.py"),
                                "qualify", lang, f"{r['full_name']}@{sha}", need, fmax],
                               capture_output=True, text=True, timeout=7200)
            line = [l for l in p.stdout.splitlines() if l.startswith("VERDICT ")]
            rec.update(json.loads(line[-1][8:]) if line else {"result": "crash", "why": (p.stderr or p.stdout)[-300:]})
    open(log, "a").write(json.dumps(rec) + "\n")
    print(json.dumps(rec), flush=True)
    if rec.get("result") == "qualifies":
        got += 1
    else:  # keep the disk bounded: only qualified trees stay
        slug = r["full_name"].replace("/", "__")
        subprocess.run(f"rm -rf {root}/src/{lang}/{slug} {root}/out/{lang}/{slug}", shell=True)
