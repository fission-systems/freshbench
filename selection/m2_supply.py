#!/usr/bin/env python3
"""Candidate supply of an M2 corpus at several cutoffs: GitHub search counts, nothing cloned.

usage: m2_supply.py <selection/<corpus>/rule.json> <out.json> <cutoff> [<cutoff> ...]

For every cutoff (YYYY-MM-DD) and every licence of the rule, the exact query that
`enumerate_created.py` would run with that cutoff (`enumerate_created.query`), with `per_page=1`,
and its `total_count`; plus the same query with `license:other` (GitHub's NOASSERTION and
unlisted licences, never a candidate) and with no licence qualifier at all. The sum over the rule's
licences is the supply before the rule re-check, `exclude.py` and M1's names; a repository GitHub
lists under two licence keys would be counted twice (none does: GitHub gives a repository one
licence). Written as measured, with the time of every query.
"""
import datetime, json, os, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import enumerate_created as en  # noqa: E402


def now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def gh_count(q):
    """total_count and incomplete_results of one search, with enumerate_created's back-off."""
    for attempt in range(8):
        p = subprocess.run(["gh", "api", "-X", "GET", "search/repositories", "-f", f"q={q}", "-f", "per_page=1"],
                           capture_output=True, text=True)
        if p.returncode == 0:
            time.sleep(2.1)  # search API: 30 requests/minute
            r = json.loads(p.stdout)
            return r["total_count"], r.get("incomplete_results", False)
        if "rate limit" in p.stderr.lower() or "secondary" in p.stderr.lower() or "403" in p.stderr:
            time.sleep(30 * (attempt + 1)); continue
        time.sleep(5)
    raise SystemExit(f"search failed: {q}: {p.stderr}")


def measure(rule, cutoffs, count=gh_count, clock=now):
    lo, hi = rule["candidates"]["stars"]
    out = {"rule": rule["corpus"], "api": "gh api -X GET search/repositories -f q=<query> -f per_page=1",
           "started": clock(), "cutoffs": {}}
    for cut in cutoffs:
        r = json.loads(json.dumps(rule))
        r["candidates"]["created_on_or_after"] = f"{cut}T00:00:00Z"
        rows = []
        for lic in list(rule["candidates"]["licenses"]) + ["other", None]:
            q = en.query(r, lic or "x", lo, hi)
            if lic is None:
                q = q.rsplit(" license:", 1)[0]
            n, inc = count(q)
            rows.append({"license": lic, "spdx": rule["candidates"]["licenses"].get(lic), "query": q,
                         "total_count": n, "incomplete_results": inc, "at": clock()})
        rule_sum = sum(x["total_count"] for x in rows if x["spdx"])
        out["cutoffs"][cut] = {"rule_licenses": rule_sum,
                               "other": next(x["total_count"] for x in rows if x["license"] == "other"),
                               "all": next(x["total_count"] for x in rows if x["license"] is None),
                               "queries": rows}
    out["finished"] = clock()
    return out


if __name__ == "__main__":
    rule = en.read(sys.argv[1])
    res = measure(rule, sys.argv[3:])
    with open(sys.argv[2], "w") as f:
        json.dump(res, f, indent=1)
        f.write("\n")
    print(json.dumps({c: {k: v for k, v in d.items() if k != "queries"} for c, d in res["cutoffs"].items()}),
          file=sys.stderr)
