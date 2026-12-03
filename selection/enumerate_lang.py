#!/usr/bin/env python3
"""Enumerate repositories for a new-language corpus (docs/rfc-multilang-corpus.md 6.1).

Same rule as enumerate.py with two changes, both from the RFC: the primary language is a
parameter, and only permissive licences qualify (D12). Window, size cap, fork/archive/template
rules and the ordering hash are unchanged:
  stars 50..3000, pushed on or after CUTOFF, not fork/archive/template, size <= 200 MB,
  order = sha256("freshbench-v1/" + full_name.lower()).
Queries are issued per licence (GitHub cannot OR the licence qualifier) and unioned.

usage: enumerate_lang.py <C++|Go|Rust> out.json
"""
import hashlib, json, subprocess, sys, time

SNAPSHOT = "2026-12-03"
CUTOFF = "2024-12-03"
PERMISSIVE = {  # GitHub license qualifier -> SPDX id
    "mit": "MIT", "apache-2.0": "Apache-2.0", "bsd-2-clause": "BSD-2-Clause",
    "bsd-3-clause": "BSD-3-Clause", "isc": "ISC", "zlib": "Zlib", "unlicense": "Unlicense",
    "0bsd": "0BSD", "bsl-1.0": "BSL-1.0", "mit-0": "MIT-0",
}
MAX_SIZE_KB = 200 * 1024
LANG = sys.argv[1]


def search(q, page):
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
            return {"total_count": 0, "items": []}
        time.sleep(5)
    raise SystemExit(f"search failed: {q} p{page}: {p.stderr}")


def base_q(lic, lo, hi):
    return (f'language:"{LANG}" license:{lic} stars:{lo}..{hi} pushed:>={CUTOFF} fork:false '
            f"archived:false template:false")


def slices(lic, lo, hi):
    r = search(base_q(lic, lo, hi), 1)
    n = r["total_count"]
    if n <= 1000 or lo == hi:
        if n > 1000:
            for y in range(2008, int(SNAPSHOT[:4]) + 1):
                yield f"{base_q(lic, lo, hi)} created:{y}-01-01..{y}-12-31"
            return
        if n:
            yield base_q(lic, lo, hi)
        return
    mid = (lo + hi) // 2
    yield from slices(lic, lo, mid)
    yield from slices(lic, mid + 1, hi)


def main(out):
    repos = {}
    for lic in PERMISSIVE:
        for q in slices(lic, 50, 3000):
            page = 1
            while True:
                r = search(q, page)
                for it in r["items"]:
                    repos[it["full_name"]] = it
                if len(r["items"]) < 100 or page == 10:
                    break
                page += 1
        print(f"{lic}: total so far {len(repos)}", file=sys.stderr)
    rows = []
    for fn, it in repos.items():
        lic = (it.get("license") or {}).get("spdx_id")
        reason = None
        if lic not in PERMISSIVE.values():
            reason = f"license:{lic}"
        elif it["size"] > MAX_SIZE_KB:
            reason = f"size:{it['size']}KB"
        elif it.get("is_template"):
            reason = "template"
        rows.append({
            "full_name": fn, "stars": it["stargazers_count"], "license": lic,
            "pushed_at": it["pushed_at"], "size_kb": it["size"],
            "default_branch": it["default_branch"], "description": it.get("description"),
            "topics": it.get("topics", []), "html_url": it["html_url"],
            "hash": hashlib.sha256(("freshbench-v1/" + fn.lower()).encode()).hexdigest(),
            "rule_excluded": reason,
        })
    rows.sort(key=lambda r: r["hash"])
    with open(out, "w") as f:
        json.dump({"snapshot": SNAPSHOT, "cutoff": CUTOFF, "language": LANG, "count": len(rows),
                   "repos": rows}, f, indent=1)
    print(f"wrote {len(rows)} repos, {sum(1 for r in rows if not r['rule_excluded'])} pass", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[2])
