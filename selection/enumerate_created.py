#!/usr/bin/env python3
"""Enumerate the candidates of an M2 corpus by creation date (docs/rfc-m2-corpus.md, CPP-2).

usage: enumerate_created.py <selection/<corpus>/rule.json> <out-dir>
       enumerate_created.py recheck <rule.json> <dir>   (re-apply the rule to a snapshot, no API)

`enumerate_lang.py` with one change the RFC decides: the window is `created:>=<cutoff>`, not
`pushed:`. Everything else is the same rule: the primary language, one query per permissive
licence (GitHub cannot OR the licence qualifier, so the results are unioned), stars, not a
fork/archive/template, the size cap, and the order sha256("freshbench-v1/" + full_name.lower()).
Every query carries the RFC appendix's qualifiers verbatim, so its `total_count` can be compared
with the RFC's measured counts.

After the search the list goes through, in this order and with every drop recorded:
  1. the rule re-checked on each result, fail closed (licence, size, creation date, fork, archive,
     template): a result GitHub returned outside the window is dropped, never kept;
  2. `selection/exclude.py`, unchanged (DecBench and the well-known names);
  3. the repositories of M1 (`selection/m1/m1.json`), by name.
Each kept candidate is then pinned: GitHub's GraphQL API gives the head commit of its default
branch at the snapshot (metadata only; nothing is cloned). A repository with no default branch
keeps `commit: null`; qualification records it as `no_head`, so every candidate still gets a
verdict.

Writes <out-dir>/candidates.json (ordered, pinned), <out-dir>/excluded.json (every drop with its
reason) and <out-dir>/queries.json (each exact query, its page count and total_count).
"""
import datetime, hashlib, json, os, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
HASH_PREFIX = "freshbench-v1/"


def read(path):
    with open(path) as f:
        return json.load(f)


def selection_hash(full_name):
    return hashlib.sha256((HASH_PREFIX + full_name.lower()).encode()).hexdigest()


def gh_search(q, page):
    """One page of `search/repositories`, with the rate-limit back-off of enumerate_lang.py."""
    for attempt in range(8):
        p = subprocess.run(
            ["gh", "api", "-X", "GET", "search/repositories", "-f", f"q={q}",
             "-f", "per_page=100", "-f", f"page={page}", "-f", "sort=stars", "-f", "order=desc"],
            capture_output=True, text=True)
        if p.returncode == 0:
            time.sleep(2.1)  # search API: 30 requests/minute
            return json.loads(p.stdout)
        if "rate limit" in p.stderr.lower() or "secondary" in p.stderr.lower() or "403" in p.stderr:
            time.sleep(30 * (attempt + 1)); continue
        if "422" in p.stderr:
            return {"total_count": 0, "items": [], "incomplete_results": False}
        time.sleep(5)
    raise SystemExit(f"search failed: {q} p{page}: {p.stderr}")


def query(rule, lic, lo, hi):
    c = rule["candidates"]
    return (f'language:"{c["github_language"]}" stars:{lo}..{hi} '
            f'created:>={c["created_on_or_after"][:10]} {c["qualifiers"]} '
            f'size:<={c["max_size_kb"]} license:{lic}')


def slices(rule, lic, lo, hi, search):
    """Star ranges whose result sets fit the search API's 1,000-result window."""
    q = query(rule, lic, lo, hi)
    n = search(q, 1)["total_count"]
    if n <= 1000:
        return [q] if n else []
    if lo == hi:
        raise SystemExit(f"{q}: {n} results at one star count; the 1,000-result window cannot hold them")
    mid = (lo + hi) // 2
    return slices(rule, lic, lo, mid, search) + slices(rule, lic, mid + 1, hi, search)


def collect(rule, search):
    """Every search result, keyed by full_name, and the record of every query that produced it."""
    repos, log = {}, []
    lo, hi = rule["candidates"]["stars"]
    for lic in rule["candidates"]["licenses"]:
        total = search(query(rule, lic, lo, hi), 1)
        log.append({"query": query(rule, lic, lo, hi), "total_count": total["total_count"],
                    "incomplete_results": total.get("incomplete_results", False), "role": "count"})
        for q in slices(rule, lic, lo, hi, search):
            page = 1
            while True:
                r = search(q, page)
                for it in r["items"]:
                    repos[it["full_name"]] = it
                log.append({"query": q, "page": page, "items": len(r["items"]),
                            "total_count": r["total_count"],
                            "incomplete_results": r.get("incomplete_results", False), "role": "page"})
                if len(r["items"]) < 100 or page == 10:
                    break
                page += 1
    return repos, log


def rule_reason(rule, it):
    """Why a search result is outside the window, re-checked on the item itself; None if inside."""
    c = rule["candidates"]
    lic = (it.get("license") or {}).get("spdx_id")
    if lic not in c["licenses"].values():
        return f"license:{lic}"
    if it.get("size", 0) > c["max_size_kb"]:
        return f"size:{it.get('size')}KB"
    if not it.get("created_at") or it["created_at"] < c["created_on_or_after"]:
        return f"created:{it.get('created_at')}"
    for flag in ("fork", "archived", "is_template"):
        if it.get(flag):
            return flag.replace("is_", "")
    lo, hi = c["stars"]
    if not lo <= it.get("stargazers_count", -1) <= hi:
        return f"stars:{it.get('stargazers_count')}"
    # GitHub's language: qualifier can return a repository whose primary language is now null
    if it.get("language") != c["github_language"]:
        return f"language:{it.get('language')}"
    return None


def recheck(rule, cands, excluded, when):
    """Apply `rule_reason` to the rows a snapshot already holds (no API call: the same rows, the
    same order), drop what it refuses at the `rule` stage, renumber and adjust the counts. Used
    when a rule check is added after the snapshot was taken; the snapshot itself is unchanged."""
    keep, dropped = [], []
    for r in cands["repos"]:
        it = {"license": {"spdx_id": r["license"]}, "size": r["size_kb"], "created_at": r["created_at"],
              "stargazers_count": r["stars"], "language": r.get("language")}
        why = rule_reason(rule, it)
        if why:
            dropped.append({"full_name": r["full_name"], "stage": "rule", "reason": why})
        else:
            keep.append(r)
    for i, r in enumerate(keep):
        r["index"] = i
    n = len(dropped)
    counts = dict(cands["counts"])
    for k in ("after_rule", "after_exclude_py", "after_m1", "pinned"):
        counts[k] -= n
    note = {"at": when, "dropped": [d["full_name"] for d in dropped]}
    cands = {**cands, "counts": counts, "count": len(keep), "repos": keep,
             "rechecks": cands.get("rechecks", []) + [note]}
    rows = sorted(excluded["repos"] + dropped, key=lambda e: (e["stage"], e["full_name"]))
    excluded = {**excluded, "counts": counts, "count": len(rows), "repos": rows,
                "rechecks": excluded.get("rechecks", []) + [note]}
    return cands, excluded


def row(it):
    return {
        "full_name": it["full_name"], "stars": it["stargazers_count"],
        "license": (it.get("license") or {}).get("spdx_id"), "created_at": it["created_at"],
        "pushed_at": it["pushed_at"], "size_kb": it["size"], "default_branch": it["default_branch"],
        "language": it.get("language"), "html_url": it["html_url"],
        "hash": selection_hash(it["full_name"]),
    }


def run_exclude(rows, snapshot):
    """`selection/exclude.py` exactly as M1 ran it, on the rows that passed the rule."""
    with tempfile.TemporaryDirectory() as d:
        raw = os.path.join(d, "raw.json")
        with open(raw, "w") as f:
            json.dump({"snapshot": snapshot, "repos": [{**r, "rule_excluded": None} for r in rows]}, f)
        subprocess.run([sys.executable, os.path.join(HERE, "exclude.py"), raw,
                        os.path.join(d, "keep.json"), os.path.join(d, "drop.json")],
                       check=True, capture_output=True, text=True)
        keep = read(os.path.join(d, "keep.json"))["repos"]
        drop = read(os.path.join(d, "drop.json"))["repos"]
    for r in keep:
        r.pop("rule_excluded", None)
    return keep, drop


def m1_names(path):
    return {s.split("@", 1)[0].lower() for s in read(path)}


GRAPHQL_FIELDS = ("nameWithOwner createdAt isFork isArchived isTemplate "
                  "defaultBranchRef { name target { oid ... on Commit { committedDate } } }")


def gh_graphql(names):
    """{full_name: repository or None} for up to 50 names in one GraphQL request."""
    parts = []
    for i, n in enumerate(names):
        owner, name = n.split("/", 1)
        parts.append(f"r{i}: repository(owner: {json.dumps(owner)}, name: {json.dumps(name)}) "
                     f"{{ {GRAPHQL_FIELDS} }}")
    q = "query { " + " ".join(parts) + " }"
    for attempt in range(6):
        p = subprocess.run(["gh", "api", "graphql", "-f", f"query={q}"], capture_output=True, text=True)
        if p.stdout.strip():
            data = json.loads(p.stdout).get("data") or {}
            # a deleted or now-private repository is a null field plus a NOT_FOUND error
            return {n: data.get(f"r{i}") for i, n in enumerate(names)}
        time.sleep(10 * (attempt + 1))
    raise SystemExit(f"graphql failed: {p.stderr[-500:]}")


def pin(rows, lookup, batch=50):
    """Add the default branch's head commit to every row (None when there is none)."""
    out = []
    for i in range(0, len(rows), batch):
        chunk = rows[i:i + batch]
        got = lookup([r["full_name"] for r in chunk])
        for r in chunk:
            g = got.get(r["full_name"])
            ref = (g or {}).get("defaultBranchRef") or {}
            tgt = ref.get("target") or {}
            out.append({**r, "commit": tgt.get("oid"), "commit_date": tgt.get("committedDate"),
                        "pinned_branch": ref.get("name"),
                        "graphql_name": (g or {}).get("nameWithOwner")})
    return out


def build(rule, search, lookup, m1_path, now):
    """The whole pipeline; returns (candidates, excluded, queries, counts)."""
    found, log = collect(rule, search)
    counts = {"search_unique": len(found)}
    inside, excluded = [], []
    for fn in sorted(found):
        why = rule_reason(rule, found[fn])
        if why:
            excluded.append({"full_name": fn, "stage": "rule", "reason": why})
        else:
            inside.append(row(found[fn]))
    counts["after_rule"] = len(inside)
    snapshot = now[:10]
    keep, drop = run_exclude(inside, snapshot)
    excluded += [{"full_name": d["full_name"], "stage": "exclude.py", "reason": d["reason"]} for d in drop]
    counts["after_exclude_py"] = len(keep)
    m1 = m1_names(m1_path)
    final = []
    for r in keep:
        if r["full_name"].lower() in m1:
            excluded.append({"full_name": r["full_name"], "stage": "m1", "reason": "m1"})
        else:
            final.append(r)
    counts["after_m1"] = len(final)
    final.sort(key=lambda r: r["hash"])
    final = pin(final, lookup)
    for i, r in enumerate(final):
        r["index"] = i
    counts["pinned"] = sum(1 for r in final if r["commit"])
    counts["no_default_branch"] = sum(1 for r in final if not r["commit"])
    excluded.sort(key=lambda e: (e["stage"], e["full_name"]))
    return final, excluded, log, counts


def main(rule_path, out_dir):
    rule = read(rule_path)
    now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    final, excluded, log, counts = build(rule, gh_search, gh_graphql,
                                         os.path.join(HERE, "m1", "m1.json"), now)
    os.makedirs(out_dir, exist_ok=True)
    head = {"corpus": rule["corpus"], "snapshot": now, "rule": os.path.relpath(rule_path),
            "window": rule["candidates"], "counts": counts}
    with open(os.path.join(out_dir, "candidates.json"), "w") as f:
        json.dump({**head, "count": len(final), "repos": final}, f, indent=1)
    with open(os.path.join(out_dir, "excluded.json"), "w") as f:
        json.dump({**head, "count": len(excluded), "repos": excluded}, f, indent=1)
    with open(os.path.join(out_dir, "queries.json"), "w") as f:
        json.dump({"snapshot": now, "api": "gh api -X GET search/repositories -f q=<query> "
                   "-f per_page=100 -f page=<n> -f sort=stars -f order=desc", "queries": log}, f, indent=1)
    print(json.dumps(counts), file=sys.stderr)


if __name__ == "__main__":
    if sys.argv[1] == "recheck":  # recheck <rule.json> <dir>: re-apply the rule to a snapshot
        rule, d = read(sys.argv[2]), sys.argv[3]
        now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        c, e = recheck(rule, read(os.path.join(d, "candidates.json")), read(os.path.join(d, "excluded.json")), now)
        for name, obj in (("candidates.json", c), ("excluded.json", e)):
            with open(os.path.join(d, name), "w") as f:
                json.dump(obj, f, indent=1)
        print(json.dumps(c["counts"]), c["rechecks"][-1]["dropped"], file=sys.stderr)
    else:
        main(sys.argv[1], sys.argv[2])
