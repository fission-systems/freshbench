#!/usr/bin/env python3
"""Enumerate the candidates of an M2 corpus by creation date (docs/rfc-m2-corpus.md, CPP-2).

usage: enumerate_created.py <selection/<corpus>/rule.json> <out-dir>
       enumerate_created.py recheck <rule.json> <dir>   (re-apply the rule to a snapshot, no API)
       enumerate_created.py extend <dir> <band> <to>    (open rules: pin a band up to index <to>)
       enumerate_created.py verify <dir> [<rule.json>]  (open rules: check the files against the header,
                                                         and the rows against the rule)

A rule with `popularity_strata` (the open M2 rules: no cutoff, no star cap) is enumerated by
`build_open`; see the comment above `check_strata`. What follows describes the cutoff rules.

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
import datetime, hashlib, json, os, re, subprocess, sys, tempfile, time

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


def rule_reason(rule, it, check_license=True):
    """Why a search result is outside the window, re-checked on the item itself; None if inside.
    A rule without `created_on_or_after` has no creation cutoff, and a `stars` upper bound of None
    none (the open M2 rules, docs/rfc-m2-corpus.md 8.0). `check_license=False` applies every other
    check, for the per-band count of candidates under any licence."""
    c = rule["candidates"]
    lic = (it.get("license") or {}).get("spdx_id")
    if check_license and lic not in c["licenses"].values():
        return f"license:{lic}"
    if it.get("size", 0) > c["max_size_kb"]:
        return f"size:{it.get('size')}KB"
    if "created_on_or_after" in c and (not it.get("created_at") or it["created_at"] < c["created_on_or_after"]):
        return f"created:{it.get('created_at')}"
    for flag in ("fork", "archived", "is_template"):
        if it.get(flag):
            return flag.replace("is_", "")
    lo, hi = c["stars"]
    stars = it.get("stargazers_count", -1)
    if not lo <= stars or (hi is not None and stars > hi):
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


# ---- Open rules: no cutoff, no star cap, popularity strata (docs/rfc-m2-corpus.md 8.0, M2-D22) ----
#
# A rule with a `popularity_strata` section is enumerated differently, and only such a rule:
#   * one search per slice WITHOUT a licence qualifier; the licence is checked on each result
#     against `candidates.licenses` (fail closed), so the snapshot can also count, per band, the
#     candidates under any licence;
#   * slices are star ranges, split at the geometric mean, and, where one star count holds more
#     than the search API's 1,000 results, creation-date ranges (`created:A..B`); a slice whose
#     pages hold fewer distinct results than its `total_count` (ties in the star order across pages)
#     is split again until it fits one page, and any shortfall left is recorded, never hidden;
#   * every candidate gets its band (by the stars of the search result, pinned in the snapshot) and
#     its index within the band in hash order; only the first `pin_prefix.per_band[band]` of each
#     band are pinned (GraphQL, as `pin`). A later candidate is reached only by `extend`, which pins
#     the next ones and records the extension in the snapshot;
#   * the snapshot is compact: candidates.json is a header (counts, per-band counts, the sha256 of
#     each file); the rows are gzipped JSON lines (candidates, excluded, queries), written
#     byte-for-byte reproducibly (mtime 0, sorted keys).

GITHUB_FIRST_DAY = "2007-01-01"  # before GitHub's first repository: the lower end of a date split
PAGE_ITEMS, SEARCH_WINDOW = 100, 1000


def check_strata(rule):
    """The popularity strata of `rule`, checked fail closed: the bands are ordered, contiguous and
    cover exactly the rule's star window, and every band has a share and a pin prefix."""
    s, c = rule["popularity_strata"], rule["candidates"]
    if "created_on_or_after" in c:
        raise SystemExit("popularity strata are for rules without a creation cutoff")
    bands = s["bands"]
    lo, hi = c["stars"]
    if bands[0]["stars"][0] != lo or bands[-1]["stars"][1] != hi:
        raise SystemExit(f"the bands {bands} do not cover the star window {c['stars']}")
    for a, b in zip(bands, bands[1:]):
        if a["stars"][1] is None or a["stars"][1] + 1 != b["stars"][0]:
            raise SystemExit(f"bands {a['name']} and {b['name']} are not contiguous")
    for b in bands:
        if b["stars"][1] is not None and b["stars"][1] < b["stars"][0]:
            raise SystemExit(f"band {b['name']} is empty")
    names = [b["name"] for b in bands]
    if len(set(names)) != len(names):
        raise SystemExit("band names repeat")
    for key in ("share", "pin_prefix"):
        per = s[key]["per_band"]
        if sorted(per) != sorted(names) or not all(isinstance(per[n], int) and per[n] >= 0 for n in names):
            raise SystemExit(f"popularity_strata.{key}.per_band must give every band a count")
    if sum(s["share"]["per_band"].values()) != rule["projects"]:
        raise SystemExit("the band shares do not add up to the project target")
    return bands


def band_of(bands, stars):
    for b in bands:
        lo, hi = b["stars"]
        if stars >= lo and (hi is None or stars <= hi):
            return b["name"]
    return None


def query_open(rule, lo, hi, created=None):
    c = rule["candidates"]
    stars = f"stars:>={lo}" if hi is None else f"stars:{lo}..{hi}"
    when = f" created:{created[0]}..{created[1]}" if created else ""
    return (f'language:"{c["github_language"]}" {stars}{when} {c["qualifiers"]} '
            f'size:<={c["max_size_kb"]}')


def _day(s):
    return datetime.date.fromisoformat(s)


def collect_open(rule, search, today):
    """Every search result of the open window, keyed by full_name, and the record of every query.
    `today` (YYYY-MM-DD) is the upper end of a creation-date split."""
    lo, hi = rule["candidates"]["stars"]
    repos, log, cache = {}, [], {}

    def fetch(q, page):
        if (q, page) not in cache:
            r = search(q, page)
            for _ in range(2):  # a timed-out search is retried, and recorded if it stays incomplete
                if not r.get("incomplete_results"):
                    break
                r = search(q, page)
            cache[(q, page)] = r
            log.append({"query": q, "page": page, "items": len(r["items"]), "total_count": r["total_count"],
                        "incomplete_results": r.get("incomplete_results", False)})
        return cache[(q, page)]

    def split_created(created):
        a, b = (_day(created[0]), _day(created[1])) if created else (_day(GITHUB_FIRST_DAY), _day(today))
        if a >= b:
            return None
        m = a + (b - a) // 2
        return (a.isoformat(), m.isoformat()), ((m + datetime.timedelta(days=1)).isoformat(), b.isoformat())

    def walk(lo, hi, created):
        q = query_open(rule, lo, hi, created)
        first = fetch(q, 1)
        n = first["total_count"]
        if n == 0:
            return
        top = first["items"][0]["stargazers_count"] if first["items"] else lo
        span = top if hi is None else hi
        got = None
        if n <= SEARCH_WINDOW:
            got = {}
            for page in range(1, 11):
                r = fetch(q, page)
                for it in r["items"]:
                    got[it["full_name"]] = it
                if len(r["items"]) < PAGE_ITEMS:
                    break
            if len(got) >= n or n <= PAGE_ITEMS:
                repos.update(got)
                log.append({"query": q, "leaf": True, "total_count": n, "unique": len(got),
                            "shortfall": max(0, n - len(got))})
                return
        if span > lo:  # split the star range at its geometric mean; an open top stays open
            mid = min(max(lo, int((lo * span) ** 0.5)), span - 1)
            walk(lo, mid, created)
            walk(mid + 1, hi, created)
            return
        halves = split_created(created)
        if halves is None:  # one star count, one day: nothing left to split
            if got is None:
                raise SystemExit(f"{q}: {n} results in one star count and one day")
            repos.update(got)
            log.append({"query": q, "leaf": True, "total_count": n, "unique": len(got),
                        "shortfall": max(0, n - len(got))})
            return
        for h in halves:
            walk(lo, hi, h)

    walk(lo, hi, None)
    return repos, log


def row_open(it, bands):
    r = row(it)
    r.pop("html_url")
    r["license_key"] = (it.get("license") or {}).get("key")
    r["band"] = band_of(bands, it["stargazers_count"])
    return r


def build_open(rule, search, lookup, m1_path, now):
    """The open-rule pipeline; returns (candidates, excluded, queries, counts, bands)."""
    bands = check_strata(rule)
    strata = rule["popularity_strata"]
    found, log = collect_open(rule, search, now[:10])
    names = [b["name"] for b in bands]
    per = {n: {"search_unique": 0, "any_licence": 0, "after_rule": 0, "after_exclude_py": 0,
               "candidates": 0, "over_200mb": 0, "license_other": 0, "share": strata["share"]["per_band"][n],
               "pin_prefix": strata["pin_prefix"]["per_band"][n], "pinned": 0, "no_default_branch": 0}
           for n in names}
    counts = {"search_unique": len(found)}
    inside, excluded = [], []
    for fn in sorted(found):
        it = found[fn]
        band = band_of(bands, it.get("stargazers_count", -1))
        if band:
            per[band]["search_unique"] += 1
            if rule_reason(rule, it, check_license=False) is None:
                per[band]["any_licence"] += 1
        why = rule_reason(rule, it)
        if why:
            excluded.append({"full_name": fn, "stage": "rule", "reason": why,
                             "stars": it.get("stargazers_count"), "band": band})
        else:
            inside.append(row_open(it, bands))
            per[band]["after_rule"] += 1
    counts["after_rule"] = len(inside)
    keep, drop = run_exclude(inside, now[:10])
    stars = {r["full_name"]: (r["stars"], r["band"]) for r in inside}
    excluded += [{"full_name": d["full_name"], "stage": "exclude.py", "reason": d["reason"],
                  "stars": stars[d["full_name"]][0], "band": stars[d["full_name"]][1]} for d in drop]
    counts["after_exclude_py"] = len(keep)
    for r in keep:
        per[r["band"]]["after_exclude_py"] += 1
    m1 = m1_names(m1_path)
    final = []
    for r in keep:
        if r["full_name"].lower() in m1:
            excluded.append({"full_name": r["full_name"], "stage": "m1", "reason": "m1",
                             "stars": r["stars"], "band": r["band"]})
        else:
            final.append(r)
    counts["after_m1"] = len(final)
    final.sort(key=lambda r: r["hash"])
    seen = {n: 0 for n in names}
    for i, r in enumerate(final):
        r["index"] = i
        r["band_index"] = seen[r["band"]]
        seen[r["band"]] += 1
    head = [r for r in final if r["band_index"] < per[r["band"]]["pin_prefix"]]
    pinned = {r["full_name"]: r for r in pin(head, lookup)}
    final = [pinned.get(r["full_name"], r) for r in final]
    for r in final:
        b = per[r["band"]]
        b["candidates"] += 1
        b["over_200mb"] += r["size_kb"] > 204800
        b["license_other"] += r["license"] == "NOASSERTION"
        if r["full_name"] in pinned:
            b["pinned"] += r["commit"] is not None
            b["no_default_branch"] += r["commit"] is None
    counts["pinned"] = sum(b["pinned"] for b in per.values())
    counts["no_default_branch"] = sum(b["no_default_branch"] for b in per.values())
    counts["search_shortfall"] = sum(e.get("shortfall", 0) for e in log if e.get("leaf"))
    counts["incomplete_results"] = sum(1 for e in log if e.get("incomplete_results"))
    excluded.sort(key=lambda e: (e["stage"], e["full_name"]))
    return final, excluded, log, counts, {n: per[n] for n in names}


def _gz_jsonl(path, rows):
    """Rows as gzipped JSON lines, byte-for-byte reproducible; returns the file's sha256."""
    import gzip, io
    buf = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=buf, mtime=0, compresslevel=9) as g:
        for r in rows:
            g.write((json.dumps(r, sort_keys=True, separators=(",", ":")) + "\n").encode())
    data = buf.getvalue()
    with open(path, "wb") as f:
        f.write(data)
    return hashlib.sha256(data).hexdigest()


OPEN_FILES = ("candidates.jsonl.gz", "excluded.jsonl.gz", "queries.jsonl.gz")


def write_open(out_dir, head, final, excluded, log):
    os.makedirs(out_dir, exist_ok=True)
    files = {}
    for name, rows in zip(OPEN_FILES, (final, excluded, log)):
        files[name] = {"rows": len(rows), "sha256": _gz_jsonl(os.path.join(out_dir, name), rows)}
    with open(os.path.join(out_dir, "candidates.json"), "w") as f:
        json.dump({**head, "count": len(final), "files": files}, f, indent=1)
        f.write("\n")


def load_open(d):
    """(header, candidate rows) of an open snapshot, after checking every file against the
    header's sha256 and row count: a snapshot that does not match its header is refused."""
    import gzip
    head = read(os.path.join(d, "candidates.json"))
    rows = {}
    for name, want in head["files"].items():
        with open(os.path.join(d, name), "rb") as f:
            data = f.read()
        if hashlib.sha256(data).hexdigest() != want["sha256"]:
            raise SystemExit(f"{name}: sha256 differs from candidates.json")
        rows[name] = [json.loads(l) for l in gzip.decompress(data).decode().splitlines()]
        if len(rows[name]) != want["rows"]:
            raise SystemExit(f"{name}: {len(rows[name])} rows, candidates.json says {want['rows']}")
    return head, rows


def audit_open(rule, d, m1_path=os.path.join(HERE, "m1", "m1.json")):
    """Every way the open snapshot in `d` departs from `rule`, as a list of strings ([] when it is the
    rule's): the files against the header, the header against the rule, and each row against the
    window, the hash order, its band and the pinned prefix (extensions included)."""
    head, rows = load_open(d)
    cands, bad = rows["candidates.jsonl.gz"], []
    c, s = rule["candidates"], rule["popularity_strata"]
    bands = check_strata(rule)
    if head["corpus"] != rule["corpus"]:
        bad.append(f"corpus {head['corpus']}")
    if head["window"] != c:
        bad.append("the header's window is not the rule's candidates")
    if head["popularity_strata"] != s:
        bad.append("the header's popularity_strata are not the rule's")
    m1 = m1_names(m1_path)
    prefix = {n: b["pin_prefix"] for n, b in head["bands"].items()}
    for n in prefix:
        if prefix[n] < s["pin_prefix"]["per_band"][n]:
            bad.append(f"band {n}: prefix {prefix[n]} below the rule's")
    seen = {b["name"]: 0 for b in bands}
    for i, r in enumerate(cands):
        it = {"license": {"spdx_id": r["license"]}, "size": r["size_kb"], "created_at": r["created_at"],
              "stargazers_count": r["stars"], "language": r.get("language")}
        why = rule_reason(rule, it)
        if why:
            bad.append(f"{r['full_name']}: {why}")
        if r["index"] != i or r["hash"] != selection_hash(r["full_name"]):
            bad.append(f"{r['full_name']}: index or hash")
        if i and cands[i - 1]["hash"] >= r["hash"]:
            bad.append(f"{r['full_name']}: not in hash order")
        if r["full_name"].lower() in m1:
            bad.append(f"{r['full_name']}: an M1 repository")
        band = band_of(bands, r["stars"])
        if r["band"] != band or r["band_index"] != seen.get(band):
            bad.append(f"{r['full_name']}: band {r['band']}/{r['band_index']}")
        if band in seen:
            seen[band] += 1
        pinned = "commit" in r
        if pinned != (r["band_index"] < prefix.get(r["band"], 0)):
            bad.append(f"{r['full_name']}: pinned {pinned} at band index {r['band_index']}")
        if pinned and r["commit"] is not None and not re.fullmatch(r"[0-9a-f]{40}|[0-9a-f]{64}", r["commit"]):
            bad.append(f"{r['full_name']}: commit {r['commit']!r}")
    for n, k in seen.items():
        b = head["bands"][n]
        if b["candidates"] != k:
            bad.append(f"band {n}: {k} rows, the header says {b['candidates']}")
        rs = [r for r in cands if r["band"] == n and "commit" in r]
        if (b["pinned"], b["no_default_branch"]) != (sum(r["commit"] is not None for r in rs),
                                                     sum(r["commit"] is None for r in rs)):
            bad.append(f"band {n}: pinned counts")
    if head["counts"]["after_m1"] != len(cands) or head["count"] != len(cands):
        bad.append("the header's counts")
    return bad


def extend(d, band, to, lookup, now):
    """Pin the candidates of `band` up to band index `to` (exclusive), and record the extension in
    the header. The rows, their order and their bands do not change; only pins are added."""
    head, rows = load_open(d)
    cands = rows["candidates.jsonl.gz"]
    old = head["bands"][band]["pin_prefix"]
    if to <= old:
        raise SystemExit(f"band {band} is already pinned to {old}")
    new = [r for r in cands if r["band"] == band and old <= r["band_index"] < to]
    got = {r["full_name"]: r for r in pin(new, lookup)}
    cands = [got.get(r["full_name"], r) for r in cands]
    b = dict(head["bands"][band])
    b["pin_prefix"] = to
    b["pinned"] += sum(1 for r in got.values() if r["commit"])
    b["no_default_branch"] += sum(1 for r in got.values() if not r["commit"])
    head = {**head, "bands": {**head["bands"], band: b},
            "extensions": head.get("extensions", []) + [{"at": now, "band": band, "from": old, "to": to,
                                                          "pinned": len(got)}]}
    head["counts"] = {**head["counts"], "pinned": sum(x["pinned"] for x in head["bands"].values()),
                      "no_default_branch": sum(x["no_default_branch"] for x in head["bands"].values())}
    head.pop("files"), head.pop("count")
    write_open(d, head, cands, rows["excluded.jsonl.gz"], rows["queries.jsonl.gz"])
    return head


def main_open(rule_path, out_dir, rule, now):
    final, excluded, log, counts, per = build_open(rule, gh_search, gh_graphql,
                                                   os.path.join(HERE, "m1", "m1.json"), now)
    head = {"corpus": rule["corpus"], "snapshot": now, "rule": os.path.relpath(rule_path),
            "window": rule["candidates"], "popularity_strata": rule["popularity_strata"],
            "api": "gh api -X GET search/repositories -f q=<query> -f per_page=100 -f page=<n> "
                   "-f sort=stars -f order=desc", "counts": counts, "bands": per}
    write_open(out_dir, head, final, excluded, log)
    print(json.dumps({"counts": counts, "bands": per}), file=sys.stderr)


def main(rule_path, out_dir):
    rule = read(rule_path)
    if "popularity_strata" in rule:
        now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        return main_open(rule_path, out_dir, rule, now)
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
    elif sys.argv[1] == "extend":  # extend <dir> <band> <to>: pin a band further, recorded
        now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        h = extend(sys.argv[2], sys.argv[3], int(sys.argv[4]), gh_graphql, now)
        print(json.dumps(h["extensions"][-1]), file=sys.stderr)
    elif sys.argv[1] == "verify":  # verify <dir> [<rule.json>]: the files match the header (and the rule)
        h, rows = load_open(sys.argv[2])
        bad = audit_open(read(sys.argv[3]), sys.argv[2]) if len(sys.argv) > 3 else []
        print(json.dumps({k: v["rows"] for k, v in h["files"].items()}), *bad[:20], sep="\n", file=sys.stderr)
        sys.exit(1 if bad else 0)
    else:
        main(sys.argv[1], sys.argv[2])
