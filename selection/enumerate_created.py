#!/usr/bin/env python3
"""Enumerate the candidates of an M2 corpus by creation date (docs/rfc-m2-corpus.md, CPP-2).

usage: enumerate_created.py <selection/<corpus>/rule.json> <out-dir>
       enumerate_created.py recheck <rule.json> <dir>   (re-apply the rule to a snapshot, no API)
       enumerate_created.py extend <dir> <band> <to>    (open rules: pin a band up to index <to>)
       enumerate_created.py verify <dir> [<rule.json>]  (open rules: check the files against the header;
                                                         with the rule, `audit_open`: every row, exclusion,
                                                         extension and count)
       enumerate_created.py recover <dir>               (open rules: finish or undo an interrupted write)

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
import datetime, hashlib, json, os, re, shutil, subprocess, sys, tempfile, time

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


EXCLUDE_HASH_SEED = "0"


def run_exclude(rows, snapshot):
    """`selection/exclude.py` exactly as M1 ran it, on the rows that passed the rule. It walks a set
    of names, and overlapping names (`git` and `git-lfs` both match `git-lfs-*`) make its reason, and
    for an owner its verdict, depend on the hash seed; the seed is fixed so that a snapshot and its
    audit get the same answer on any machine."""
    with tempfile.TemporaryDirectory() as d:
        raw = os.path.join(d, "raw.json")
        with open(raw, "w") as f:
            json.dump({"snapshot": snapshot, "repos": [{**r, "rule_excluded": None} for r in rows]}, f)
        subprocess.run([sys.executable, os.path.join(HERE, "exclude.py"), raw,
                        os.path.join(d, "keep.json"), os.path.join(d, "drop.json")],
                       check=True, capture_output=True, text=True,
                       env={**os.environ, "PYTHONHASHSEED": EXCLUDE_HASH_SEED})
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


def checked_fields(it):
    """The fields `rule_reason` reads, as a rule-excluded row of an open snapshot records them, so that
    `audit_open` can apply the rule again and recompute `any_licence`."""
    return {"license": (it.get("license") or {}).get("spdx_id"), "license_key": (it.get("license") or {}).get("key"),
            "size_kb": it.get("size"), "created_at": it.get("created_at"), "language": it.get("language"),
            "fork": bool(it.get("fork")), "archived": bool(it.get("archived")),
            "is_template": bool(it.get("is_template"))}


def item_of(r):
    """A snapshot row (candidate or rule-excluded) as the search item `rule_reason` reads."""
    return {"license": {"spdx_id": r.get("license")}, "size": r.get("size_kb", 0), "created_at": r.get("created_at"),
            "stargazers_count": -1 if r.get("stars") is None else r["stars"], "language": r.get("language"),
            "fork": r.get("fork", False), "archived": r.get("archived", False),
            "is_template": r.get("is_template", False)}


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
                             "stars": it.get("stargazers_count"), "band": band, **checked_fields(it)})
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
        f.flush()
        os.fsync(f.fileno())
    return hashlib.sha256(data).hexdigest()


OPEN_FILES = ("candidates.jsonl.gz", "excluded.jsonl.gz", "queries.jsonl.gz")
HEADER = "candidates.json"
STAGED, PREVIOUS = ".new", ".prev"


def _replace(src, dst):
    """`os.replace`, the one step of `write_open` that changes a committed name (a hook for tests)."""
    os.replace(src, dst)


def write_open(out_dir, head, final, excluded, log):
    """Write an open snapshot so that an interruption at any point leaves one consistent version.
    The new files are staged under `<name>.new`; the committed ones are kept as `<name>.prev` (hard
    links) until the header is replaced, which is the commit; `recover_open` finishes or undoes an
    interrupted write."""
    os.makedirs(out_dir, exist_ok=True)
    recover_open(out_dir)
    files = {}
    for name, rows in zip(OPEN_FILES, (final, excluded, log)):
        files[name] = {"rows": len(rows), "sha256": _gz_jsonl(os.path.join(out_dir, name + STAGED), rows)}
    with open(os.path.join(out_dir, HEADER + STAGED), "w") as f:
        json.dump({**head, "count": len(final), "files": files}, f, indent=1)
        f.write("\n")
        f.flush()
        os.fsync(f.fileno())
    for name in OPEN_FILES + (HEADER,):
        p = os.path.join(out_dir, name)
        if os.path.exists(p):
            try:
                os.link(p, p + PREVIOUS)
            except OSError:
                shutil.copyfile(p, p + PREVIOUS)
    for name in OPEN_FILES:
        _replace(os.path.join(out_dir, name + STAGED), os.path.join(out_dir, name))
    _replace(os.path.join(out_dir, HEADER + STAGED), os.path.join(out_dir, HEADER))  # the commit
    for name in OPEN_FILES + (HEADER,):
        if os.path.exists(os.path.join(out_dir, name + PREVIOUS)):
            os.remove(os.path.join(out_dir, name + PREVIOUS))


def _leftovers(d):
    return [n + x for n in OPEN_FILES + (HEADER,) for x in (STAGED, PREVIOUS) if os.path.exists(os.path.join(d, n + x))]


def _consistent(d):
    """True when the header names exactly the bytes of the files on disk."""
    try:
        head = read(os.path.join(d, HEADER))
        for name, want in head["files"].items():
            with open(os.path.join(d, name), "rb") as f:
                if hashlib.sha256(f.read()).hexdigest() != want["sha256"]:
                    return False
        return True
    except (OSError, ValueError, KeyError):
        return False


def recover_open(d):
    """Finish or undo an interrupted `write_open` in `d`: when the header names the files on disk
    (nothing replaced yet, or the header already committed) the leftovers go; otherwise the
    previous files come back from `<name>.prev`. Returns "clean", "kept" or "restored"."""
    left = _leftovers(d)
    if not left:
        return "clean"
    if _consistent(d):
        state = "kept"
    else:
        for name in OPEN_FILES + (HEADER,):
            prev = os.path.join(d, name + PREVIOUS)
            if os.path.exists(prev):
                os.replace(prev, os.path.join(d, name))
        if not _consistent(d):
            raise SystemExit(f"{d}: interrupted write, and the previous files do not match their header")
        state = "restored"
    for n in _leftovers(d):
        os.remove(os.path.join(d, n))
    return state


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
            hint = (f" (an interrupted write: enumerate_created.py recover {d})" if _leftovers(d) else "")
            raise SystemExit(f"{name}: sha256 differs from candidates.json{hint}")
        rows[name] = [json.loads(l) for l in gzip.decompress(data).decode().splitlines()]
        if len(rows[name]) != want["rows"]:
            raise SystemExit(f"{name}: {len(rows[name])} rows, candidates.json says {want['rows']}")
    return head, rows


BAND_COUNTS = ("search_unique", "any_licence", "after_rule", "after_exclude_py", "candidates", "over_200mb",
               "license_other", "share", "pin_prefix", "pinned", "no_default_branch")
COUNTS = ("search_unique", "after_rule", "after_exclude_py", "after_m1", "pinned", "no_default_branch",
          "search_shortfall", "incomplete_results")


def allowed_prefix(rule, head, cands, bad):
    """Each band's pin prefix: the rule's, then every extension record in order, each checked against
    the prefix before it and the rows it pinned. A record that does not check is reported and not
    applied."""
    prefix = dict(rule["popularity_strata"]["pin_prefix"]["per_band"])
    last = head.get("snapshot", "")
    for k, x in enumerate(head.get("extensions", [])):
        band = x.get("band")
        why = None
        if band not in prefix:
            why = f"band {band!r}"
        elif x.get("from") != prefix[band]:
            why = f"from {x.get('from')}, the prefix was {prefix[band]}"
        elif not isinstance(x.get("to"), int) or x["to"] <= x["from"]:
            why = f"to {x.get('to')}"
        elif not isinstance(x.get("at"), str) or x["at"] < last:
            why = f"at {x.get('at')!r} before {last!r}"
        else:
            n = sum(1 for r in cands if r["band"] == band and x["from"] <= r["band_index"] < x["to"])
            if x.get("pinned") != n:
                why = f"pinned {x.get('pinned')}, the band has {n} rows in [{x['from']}, {x['to']})"
        if why:
            bad.append(f"extension {k}: {why}")
            continue
        prefix[band], last = x["to"], x["at"]
    return prefix


def audit_open(rule, d, m1_path=os.path.join(HERE, "m1", "m1.json")):
    """Every way the open snapshot in `d` departs from `rule`, as a list of strings ([] when it is the
    rule's): the files against the header, the header against the rule, each row against the window,
    the hash order, its band and the pinned prefix (the rule's plus checked extensions), every
    exclusion re-applied (the rule, `exclude.py`, M1), and every published count recomputed from the
    candidate, exclusion and query files."""
    head, rows = load_open(d)
    cands, bad = rows["candidates.jsonl.gz"], []
    ex, log = rows["excluded.jsonl.gz"], rows["queries.jsonl.gz"]
    c, s = rule["candidates"], rule["popularity_strata"]
    bands = check_strata(rule)
    names = [b["name"] for b in bands]
    if head["corpus"] != rule["corpus"]:
        bad.append(f"corpus {head['corpus']}")
    if head["window"] != c:
        bad.append("the header's window is not the rule's candidates")
    if head["popularity_strata"] != s:
        bad.append("the header's popularity_strata are not the rule's")
    m1 = m1_names(m1_path)
    prefix = allowed_prefix(rule, head, cands, bad)
    seen = {n: 0 for n in names}
    for i, r in enumerate(cands):
        why = rule_reason(rule, item_of(r))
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

    # every exclusion again: the rule on the recorded fields, exclude.py's names and owners, M1
    names_seen, unchecked = set(), 0
    per = {n: dict.fromkeys(("rule", "rule_other_ok", "exclude.py", "m1"), 0) for n in names}
    for r in cands:
        if r["full_name"].lower() in names_seen:
            bad.append(f"{r['full_name']}: listed twice")
        names_seen.add(r["full_name"].lower())
    for e in ex:
        fn, stage, band = e["full_name"], e.get("stage"), e.get("band")
        if fn.lower() in names_seen:
            bad.append(f"{fn}: listed twice")
        names_seen.add(fn.lower())
        if band != band_of(bands, -1 if e.get("stars") is None else e["stars"]):
            bad.append(f"{fn}: excluded with band {band!r} for {e.get('stars')} stars")
            band = None
        if stage == "rule":
            if "size_kb" not in e:
                unchecked += 1
            else:
                why = rule_reason(rule, item_of(e))
                if why != e.get("reason"):
                    bad.append(f"{fn}: excluded by the rule as {e.get('reason')!r}, the rule says {why!r}")
                if band and rule_reason(rule, item_of(e), check_license=False) is None:
                    per[band]["rule_other_ok"] += 1
        elif stage == "m1":
            if fn.lower() not in m1:
                bad.append(f"{fn}: excluded as M1, not an M1 repository")
        elif stage != "exclude.py":
            bad.append(f"{fn}: unknown exclusion stage {stage!r}")
        if band and stage in per[band]:
            per[band][stage] += 1
    if unchecked:
        bad.append(f"{unchecked} rule exclusions do not record the fields the rule reads: their reasons and "
                   "any_licence cannot be recomputed")
    # exclude.py runs on what passed the rule: it must drop exactly the rows recorded as its own, with
    # their reasons, and keep every candidate and every M1 exclusion
    named = [e for e in ex if e.get("stage") in ("exclude.py", "m1")]
    keep, drop = run_exclude([{"full_name": r["full_name"], "stars": r.get("stars")} for r in cands + named],
                             head.get("snapshot", "")[:10])
    dropped = {x["full_name"]: x["reason"] for x in drop}
    for r in cands:
        if r["full_name"] in dropped:
            bad.append(f"{r['full_name']}: a candidate exclude.py drops ({dropped[r['full_name']]})")
    for e in named:
        got = dropped.get(e["full_name"])
        if e["stage"] == "exclude.py" and got != e.get("reason"):
            bad.append(f"{e['full_name']}: excluded by exclude.py as {e.get('reason')!r}, exclude.py says {got!r}")
        if e["stage"] == "m1" and got:
            bad.append(f"{e['full_name']}: excluded as M1, but exclude.py drops it first ({got})")

    # every published count, recomputed
    want = {}
    for n in names:
        mine = [r for r in cands if r["band"] == n]
        pinned = [r for r in mine if "commit" in r]
        k = {"candidates": len(mine), "over_200mb": sum(r["size_kb"] > 204800 for r in mine),
             "license_other": sum(r["license"] == "NOASSERTION" for r in mine),
             "pinned": sum(r["commit"] is not None for r in pinned),
             "no_default_branch": sum(r["commit"] is None for r in pinned),
             "share": s["share"]["per_band"][n], "pin_prefix": prefix[n]}
        k["after_exclude_py"] = k["candidates"] + per[n]["m1"]
        k["after_rule"] = k["after_exclude_py"] + per[n]["exclude.py"]
        k["search_unique"] = k["after_rule"] + per[n]["rule"]
        k["any_licence"] = None if unchecked else k["after_rule"] + per[n]["rule_other_ok"]
        want[n] = k
    if set(head["bands"]) != set(names):
        bad.append(f"the header's bands {sorted(head['bands'])} are not the rule's")
    for n in names:
        got = head["bands"].get(n, {})
        for key in BAND_COUNTS:
            if want[n][key] is None:
                bad.append(f"band {n}: {key} {got.get(key)} cannot be recomputed")
            elif got.get(key) != want[n][key]:
                bad.append(f"band {n}: {key} {got.get(key)}, recomputed {want[n][key]}")
        for key in set(got) - set(BAND_COUNTS):
            bad.append(f"band {n}: {key} is not a count the audit can recompute")
    stages = {x: sum(1 for e in ex if e.get("stage") == x) for x in ("rule", "exclude.py", "m1")}
    total = {"after_m1": len(cands), "after_exclude_py": len(cands) + stages["m1"],
             "after_rule": len(cands) + stages["m1"] + stages["exclude.py"], "search_unique": len(cands) + len(ex),
             "pinned": sum(w["pinned"] for w in want.values()),
             "no_default_branch": sum(w["no_default_branch"] for w in want.values()),
             "search_shortfall": sum(q.get("shortfall", 0) for q in log if q.get("leaf")),
             "incomplete_results": sum(1 for q in log if q.get("incomplete_results"))}
    for key in COUNTS:
        if head["counts"].get(key) != total[key]:
            bad.append(f"counts.{key} {head['counts'].get(key)}, recomputed {total[key]}")
    for key in set(head["counts"]) - set(COUNTS):
        bad.append(f"counts.{key} is not a count the audit can recompute")
    if head["count"] != len(cands):
        bad.append(f"count {head['count']}, {len(cands)} candidate rows")
    return bad


def extend(d, band, to, lookup, now):
    """Pin the candidates of `band` up to band index `to` (exclusive), and record the extension in
    the header. The rows, their order and their bands do not change; only pins are added."""
    recover_open(d)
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
    elif sys.argv[1] == "recover":  # recover <dir>: finish or undo an interrupted write_open
        print(recover_open(sys.argv[2]), file=sys.stderr)
    elif sys.argv[1] == "verify":  # verify <dir> [<rule.json>]: the files match the header (and the rule)
        h, rows = load_open(sys.argv[2])
        bad = audit_open(read(sys.argv[3]), sys.argv[2]) if len(sys.argv) > 3 else []
        print(json.dumps({k: v["rows"] for k, v in h["files"].items()}), *bad[:20], sep="\n", file=sys.stderr)
        sys.exit(1 if bad else 0)
    else:
        main(sys.argv[1], sys.argv[2])
