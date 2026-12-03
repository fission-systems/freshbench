#!/usr/bin/env python3
"""Qualification of the candidates of an M2 C++ corpus (docs/rfc-m2-corpus.md, CPP-1 to CPP-7).

The rule is `selection/<corpus>/rule.json`; the ordered, pinned candidates are
`selection/<corpus>/candidates.json` (selection/enumerate_created.py). Steps, each one job of
`.github/workflows/qualify-m2-cpp.yml`:

  plan   <rule> <candidates> <count> [--prior q.jsonl]
         the next window: the first <count> candidates, in hash order, that have no verdict yet.
         Refuses when the prior verdicts already decide the corpus (CPP-1).
  passed <screen-dir>
         the indexes whose screen.json says `screened` (the build matrix).
  screen <rule> <candidates> <index> <out>
         no image: the root-commit check (CPP-2), a clone at the pin with submodules, a `main`,
         the repository licence and the fail-closed licence scan of every licence file (CPP-7). Writes <out>/screen.json
         and copies every licence text to <out>/license/.
  build  <rule> <candidates> <index> <arch> <out>
         the six builds of one architecture in the pinned image, --network none (CPP-3, CPP-4 4);
         the O0 eligibility count with `freshbench pilot count` (CPP-4 5); `.rela.text` in every
         unstripped binary, then the pinned llvm-strip and its verification (CPP-6). Writes
         <out>/verdict.json and keeps the builds under <out>/builds/<build>/.
  decide <rule> <candidates> <verdict-dir> --out <dir> [--prior q.jsonl]
         merges every verdict, prior ones included, into <dir>/qualification.jsonl and decides
         (<dir>/decision.json): `complete` (the first 30 qualifiers in hash order, every earlier
         candidate has a verdict), `needs_more` (the next window starts at `next_start`) or
         `exhausted` (every candidate has a verdict; the shortfall is stated).

A verdict is the first gate a candidate fails, or `qualifies`. A job that did not finish leaves
no verdict, and the candidate is tried again in the next window; it is never skipped. Nothing
here runs a built binary. Environment: FB_GIT_BASE (default https://github.com), FB_IMAGE (the
build image, pinned by digest), FB_DOCKER (default docker), FRESHBENCH_BIN (a Linux freshbench).
"""
import datetime, json, os, re, shutil, struct, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import lang_pilot  # noqa: E402  (has_main: the C++ pilot's gate)

DIGEST_IMAGE = re.compile(r"^[a-z0-9.-]+(/[a-z0-9._-]+)+@sha256:[0-9a-f]{64}$")
BUILD_TIMEOUT = 1800  # seconds per build, as ci/qualify_arch.sh
# Licence files (CPP-7). Not the pilot's prefix match, which read any file whose name starts with
# LICENSE/COPYING (`LicenseManager.cpp`) as an unclassifiable licence text and failed the candidate:
# a licence-file name with an optional `-`/`.` suffix (LICENSE-MIT, LICENSE.APACHE, COPYING.LIB,
# LICENSE.txt), and every file under a REUSE `LICENSES/` directory; never a source file.
LICENSE_NAME = re.compile(r"^(LICEN[CS]E|COPYING|UNLICEN[CS]E|NOTICE)([-.][A-Za-z0-9._+-]*)?$", re.I)
SOURCE_EXT = (".c", ".cc", ".cpp", ".cxx", ".c++", ".cp", ".h", ".hh", ".hpp", ".hxx", ".h++", ".ipp",
              ".inl", ".tcc", ".ixx", ".cppm", ".m", ".mm", ".s", ".asm", ".py", ".go", ".rs", ".zig",
              ".java", ".kt", ".js", ".ts", ".cs", ".swift", ".sh", ".cmake", ".in", ".json", ".yml",
              ".yaml", ".xml", ".html", ".htm", ".css")


def load(path):
    with open(path) as f:
        return json.load(f)


def write_json(path, obj):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w") as f:
        json.dump(obj, f, indent=1, sort_keys=True)
        f.write("\n")


def utc(ts):
    """An ISO-8601 time (git's %cI carries the committer's offset) as an aware UTC datetime."""
    return datetime.datetime.fromisoformat(ts.replace("Z", "+00:00")).astimezone(datetime.timezone.utc)


def build_names(rule, arch):
    """The M1 build names of one architecture: gcc-O0 ... (x86_64), aarch64-gcc-O0 ... (others)."""
    pre = "" if arch == "x86_64" else f"{arch}-"
    return [(f"{pre}{c}-{o}", c, o) for c in rule["compilers"] for o in rule["configs"]]


def git(*args, cwd=None, timeout=900):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, timeout=timeout)


def repo_url(repo):
    return f"{os.environ.get('FB_GIT_BASE', 'https://github.com').rstrip('/')}/{repo}"


# ---- CPP-2: root commits -------------------------------------------------------------------

def fetch_roots(repo, pin, work):
    """The root commits reachable from `pin` and each one's committer date, fetching commits only.

    `git fetch --filter=tree:0` needs a promisor remote, so the remote is configured first. If the
    server refuses that filter, `--filter=blob:none` (larger, also no file contents) is the
    fallback the RFC names. Returns (filter used, [(root, committer date ISO)]) or raises."""
    meta = os.path.join(work, "meta")
    shutil.rmtree(meta, ignore_errors=True)
    os.makedirs(meta)
    for args in (["init", "-q"], ["remote", "add", "origin", repo_url(repo)],
                 ["config", "remote.origin.promisor", "true"]):
        r = git(*args, cwd=meta)
        if r.returncode:
            raise RuntimeError(r.stderr[-500:])
    last = ""
    for flt in ("tree:0", "blob:none"):
        git("config", "remote.origin.partialclonefilter", flt, cwd=meta)
        r = git("fetch", "-q", f"--filter={flt}", "origin", pin, cwd=meta)
        if r.returncode == 0:
            break
        last = r.stderr[-500:]
    else:
        raise RuntimeError(last)
    roots = git("rev-list", "--max-parents=0", pin, cwd=meta)
    if roots.returncode:
        raise RuntimeError(roots.stderr[-500:])
    out = []
    for root in sorted(roots.stdout.split()):
        d = git("log", "-1", "--format=%cI", root, cwd=meta)
        if d.returncode:
            raise RuntimeError(d.stderr[-500:])
        out.append((root, d.stdout.strip()))
    shutil.rmtree(meta, ignore_errors=True)
    return flt, out


def root_verdict(roots, cutoff):
    """(passes, earliest root date as UTC ISO). Every root must be on or after the cutoff."""
    if not roots:
        return False, None
    dates = [utc(d) for _, d in roots]
    first = min(dates)
    return all(d >= utc(cutoff) for d in dates), first.strftime("%Y-%m-%dT%H:%M:%SZ")


# ---- clone ------------------------------------------------------------------------------------

def clone(repo, pin, dest):
    """Clone at the pin with submodules (depth 1, as ci/qualify_arch.sh). Returns (ok, submodules, why)."""
    shutil.rmtree(dest, ignore_errors=True)
    os.makedirs(dest)
    steps = [["init", "-q"], ["fetch", "-q", "--depth", "1", repo_url(repo), pin],
             ["checkout", "-q", "FETCH_HEAD"],
             ["submodule", "update", "-q", "--init", "--recursive", "--depth", "1"]]
    for s in steps:
        r = git(*s, cwd=dest, timeout=1800)
        if r.returncode:
            return False, [], f"git {s[0]}: {r.stderr[-500:]}"
    head = git("rev-parse", "HEAD", cwd=dest).stdout.strip()
    if head != pin:
        return False, [], f"HEAD {head} is not the pin"
    subs = git("config", "--file", ".gitmodules", "--get-regexp", "path", cwd=dest).stdout.split()[1::2]
    return True, subs, None


def is_license_file(rel):
    """True for a licence file at `rel` (a path relative to the tree)."""
    parts = rel.replace(os.sep, "/").split("/")
    name = parts[-1]
    if name.lower().endswith(SOURCE_EXT):
        return False
    return bool(LICENSE_NAME.match(name)) or "LICENSES" in parts[:-1]


def is_notice(rel):
    return os.path.basename(rel).upper().startswith("NOTICE")


def license_texts(src):
    """Every licence file of the tree, submodules and vendored directories included, relative to it."""
    out = []
    for r, ds, fs in os.walk(src):
        ds[:] = sorted(d for d in ds if d != ".git")
        for f in sorted(fs):
            rel = os.path.relpath(os.path.join(r, f), src)
            if os.path.isfile(os.path.join(r, f)) and is_license_file(rel):
                out.append(rel)
    return sorted(out)


COPYLEFT = ("GPL-family", "MPL-2.0")


def classify(t):
    """Name a licence text by distinctive phrases, first match wins (the order of the pilot's
    `lang_pilot.classify`, which this extends and leaves unchanged so the pilots' verdicts stay
    reproducible, except that BSL-1.0 is read before MIT's grant). It names each of CPP-7's ten ids from the text, including the three the pilot's
    classifier cannot (Zlib, 0BSD, MIT-0), and tells the near twins apart:
      MIT-0 is MIT's grant without the condition that the notice be included in all copies;
      0BSD is ISC's grant without the condition that the notice appear in all copies;
      BSD-4-Clause (the advertising clause) and BSD-3-Clause-Clear (the patent sentence) are named,
      not read as BSD-3-Clause.
    Anything else, a permissive licence outside the ten included (CC0-1.0, ...), is UNCLASSIFIED."""
    tl = " ".join(t.lower().split())
    if "apache license" in tl and "version 2.0" in tl:
        return "Apache-2.0"
    # BSL-1.0 opens with MIT's grant ("Permission is hereby granted, free of charge, to any person
    # or organization"); the pilot's order names it MIT, so it is read first here
    if "boost software license" in tl:
        return "BSL-1.0"
    if "permission is hereby granted, free of charge" in tl:
        if "shall be included in all copies or substantial portions of the software" in tl:
            return "MIT"
        return "MIT-0"
    if "redistribution and use in source and binary forms" in tl:
        if "all advertising materials mentioning features or use of this software" in tl:
            return "BSD-4-Clause"
        if "no express or implied licenses to any party's patent rights" in tl:
            return "BSD-3-Clause-Clear"
        if "neither the name" in tl or "may be used to endorse" in tl:
            return "BSD-3-Clause"
        return "BSD-2-Clause"
    if "permission to use, copy, modify, and/or distribute" in tl or "permission to use, copy, modify, and distribute this software for any purpose with or without fee" in tl:
        if "permission notice appear in all copies" in tl:
            return "ISC"
        return "0BSD"
    if "the origin of this software must not be misrepresented" in tl and \
            "altered source versions must be plainly marked as such" in tl:
        return "Zlib"
    if "this is free and unencumbered software" in tl:
        return "Unlicense"
    if "mozilla public license" in tl:
        return "MPL-2.0"
    if "gnu general public license" in tl or "gnu lesser general public license" in tl or "affero" in tl:
        return "GPL-family"
    return "UNCLASSIFIED"


# Copyleft markers searched in the whole of every licence file, whatever names it first: the
# licences' own operative phrases (their text or their standard notice), never a bare "GPL", so a
# permissive text that mentions GPL compatibility or links the GPL FAQ does not trip them.
# Phrases are matched on the lower-cased text with whitespace collapsed.
COPYLEFT_MARKERS = {
    "GPL": ["gnu general public license as published by the free software foundation",
            "the gnu general public license is a free, copyleft license",
            "gnu general public license terms and conditions for copying, distribution and modification"],
    "LGPL": ["gnu lesser general public license as published by the free software foundation",
             "gnu library general public license as published by the free software foundation",
             "this version of the gnu lesser general public license incorporates",
             "gnu lesser general public license terms and conditions for copying, distribution and modification",
             "gnu library general public license terms and conditions for copying, distribution and modification"],
    "AGPL": ["gnu affero general public license as published by the free software foundation",
             "the gnu affero general public license is a free, copyleft license"],
    "MPL": ["subject to the terms of the mozilla public license",
            "are subject to the mozilla public license"],
    "EPL": ["under the terms of this eclipse public license",
            "under the terms of the eclipse public license"],
    "CDDL": ["common development and distribution license (cddl)",
             "subject to the terms of the common development and distribution license"],
    "EUPL": ["this european union public licence", "licensed under the eupl"],
    "OSL": ["this open software license", "licensed under the open software license"],
}


def copyleft_markers(text):
    """The copyleft families whose operative phrase appears anywhere in `text`, sorted."""
    tl = " ".join(text.lower().split())
    return sorted(f for f, phrases in COPYLEFT_MARKERS.items() if any(p in tl for p in phrases))


def scan_licenses(src, texts, allowed):
    """The problems as "path:class", fail closed (CPP-7): every licence text must be named by
    [`classify`] as one of `allowed`, the rule's ten SPDX ids; a copyleft text, a permissive one
    outside the ten and an unclassified one fail. A file in which any copyleft marker appears fails
    as `path:copyleft-<families>` whatever its first match named it: a permissive text followed by a
    copyleft one is not a pass. A NOTICE file is an attribution, not a licence text: it fails only
    when it names a copyleft licence."""
    bad = []
    for rel in texts:
        with open(os.path.join(src, rel), errors="replace") as fh:
            text = fh.read()
        fams = copyleft_markers(text)
        c = classify(text)
        if fams:
            bad.append(f"{rel}:copyleft-{','.join(fams)}")
        elif c in COPYLEFT or (not is_notice(rel) and c not in allowed):
            bad.append(f"{rel}:{c}")
    return bad


# ---- screen -----------------------------------------------------------------------------------

def candidate(cands, index):
    c = cands["repos"][index]
    if c["index"] != index:
        raise SystemExit(f"candidate list out of order at {index}")
    return c


def base_record(c):
    return {"index": c["index"], "repo": c["full_name"], "hash": c["hash"], "license": c["license"],
            "stars": c["stars"], "repo_created_at": c["created_at"], "commit": c["commit"]}


def screen(rule, c, out, work):
    """CPP-2's root-commit check, then CPP-4 items 1-3 and CPP-7. The first failure is the verdict."""
    v = base_record(c)
    cut = rule["candidates"]["created_on_or_after"]
    if c["license"] not in rule["candidates"]["licenses"].values():
        return {**v, "result": "license_not_permissive"}
    if not c["commit"]:
        return {**v, "result": "no_head"}
    if utc(c["created_at"]) < utc(cut):
        return {**v, "result": "created_before_cutoff"}
    try:
        flt, roots = fetch_roots(c["full_name"], c["commit"], work)
    except (RuntimeError, subprocess.TimeoutExpired) as e:
        return {**v, "result": "root_fetch_failed", "why": str(e)[-500:]}
    ok, first = root_verdict(roots, rule["root_commit_on_or_after"])
    v.update(root_commits=[r for r, _ in roots], root_commit_dates=[d for _, d in roots],
             root_commit_at=first, root_fetch_filter=flt)
    if not ok:
        return {**v, "result": "root_commit_before_cutoff"}
    src = os.path.join(work, "src")
    ok, subs, why = clone(c["full_name"], c["commit"], src)
    if not ok:
        return {**v, "result": "clone_failed", "why": why}
    v["submodules"] = subs
    if not lang_pilot.has_main(src, "cpp"):
        return {**v, "result": "no_main"}
    texts = license_texts(src)
    v["license_files"] = texts
    for rel in texts:  # CPP-7: licence files ship with the corpus
        dst = os.path.join(out, "license", rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(os.path.join(src, rel), dst)
    bad = scan_licenses(src, texts, set(rule["candidates"]["licenses"].values()))
    if bad:
        return {**v, "result": "license_scan_failed", "why": bad[:20]}
    if not [t for t in texts if not is_notice(t)]:
        return {**v, "result": "no_license_text"}
    return {**v, "result": "screened"}


# ---- build ------------------------------------------------------------------------------------

def elf_sections(path):
    """Section names of a little-endian ELF (32- or 64-bit), or None if it is not one."""
    with open(path, "rb") as f:
        data = f.read()
    if data[:4] != b"\x7fELF" or data[5] != 1 or data[4] not in (1, 2):
        return None
    if data[4] == 2:
        shoff, = struct.unpack_from("<Q", data, 0x28)
        shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x3A)
        hdr = lambda o: struct.unpack_from("<IIQQQQ", data, o)  # noqa: E731
    else:
        shoff, = struct.unpack_from("<I", data, 0x20)
        shentsize, shnum, shstrndx = struct.unpack_from("<HHH", data, 0x2E)
        hdr = lambda o: struct.unpack_from("<IIIIII", data, o)  # noqa: E731
    if not shoff or shstrndx >= shnum:
        return []
    stroff = hdr(shoff + shstrndx * shentsize)[4]
    names = []
    for i in range(shnum):
        n = hdr(shoff + i * shentsize)[0]
        names.append(data[stroff + n:data.index(b"\0", stroff + n)].decode(errors="replace"))
    return names


def docker(image, mounts, args):
    cmd = [os.environ.get("FB_DOCKER", "docker"), "run", "--rm", "--network", "none"]
    for m in mounts:
        cmd += ["-v", m]
    return cmd + [image] + args


def run_build(image, src, builds_dir, name, comp, cfg, arch):
    """One build in the image, offline. Returns the parsed build.json or None."""
    os.makedirs(builds_dir, exist_ok=True)
    with open(os.path.join(builds_dir, f"{name}.log"), "w") as log:
        subprocess.run(docker(image, [f"{src}:/src:ro", f"{builds_dir}:/out"],
                              ["timeout", str(BUILD_TIMEOUT), "build_project", "/src", comp, cfg,
                               f"/out/{name}", arch]),
                       stdout=log, stderr=subprocess.STDOUT, timeout=BUILD_TIMEOUT + 300)
    bj = os.path.join(builds_dir, name, "build.json")
    return load(bj) if os.path.exists(bj) else None


def eligible(build_dir):
    """`freshbench pilot count` on one build: (rows, the whole count record)."""
    p = subprocess.run([os.environ["FRESHBENCH_BIN"], "pilot", "count", build_dir],
                       capture_output=True, text=True, timeout=3600)
    if p.returncode:
        raise RuntimeError(f"pilot count {build_dir}: {p.stderr[-500:]}")
    rec = json.loads(p.stdout)
    return rec["rows"], rec


def check_build(bj, build_dir, require_rela):
    """None if the build succeeded and left binaries that all carry .rela.text, else the reason."""
    if bj is None or not bj.get("success"):
        return "build_failed"
    if not bj.get("binaries"):
        return "no_binaries"
    if require_rela:
        for b in bj["binaries"]:
            names = elf_sections(os.path.join(build_dir, "bin", b["file"]))
            if names is None or ".rela.text" not in names:
                return "no_rela_text"
    return None


def strip_and_verify(image, build_dir):
    """The pinned llvm-strip on every binary and its verification (fb_postbuild); problems or []."""
    subprocess.run(docker(image, [f"{build_dir}:/out"], ["fb_postbuild", "/out"]),
                   capture_output=True, text=True, timeout=1800)
    pj = os.path.join(build_dir, "postbuild.json")
    if not os.path.exists(pj):
        return ["fb_postbuild wrote no postbuild.json"]
    return [f"{e['file']}: {e.get('error') or '; '.join(e['problems'])}" for e in load(pj)
            if e.get("error") or e.get("problems")]


def build(rule, c, arch, out, work):
    """CPP-3, CPP-4 items 4-5 and CPP-6 for one architecture."""
    image = os.environ.get("FB_IMAGE", "")
    if not DIGEST_IMAGE.match(image):
        raise SystemExit(f"FB_IMAGE must be pinned by digest (CPP-5), not {image!r}")
    if arch not in rule["arches"]:
        raise SystemExit(f"{arch} is not an architecture of {rule['corpus']}")
    v = {**base_record(c), "arch": arch, "image": image, "builds": {}}
    src = os.path.join(work, "src")
    ok, _, why = clone(c["full_name"], c["commit"], src)
    if not ok:
        return {**v, "result": "clone_failed", "why": why}
    bdir = os.path.join(out, "builds")
    names = build_names(rule, arch)
    o0 = [n for n in names if n[2] == "O0"]
    rest = [n for n in names if n[2] != "O0"]
    for name, comp, cfg in o0 + rest:  # the O0 gate first: the cheapest way to fail
        bj = run_build(image, src, bdir, name, comp, cfg, arch)
        d = os.path.join(bdir, name)
        rec = {"success": bool(bj and bj.get("success")), "binaries": len((bj or {}).get("binaries") or [])}
        v["builds"][name] = rec
        why = check_build(bj, d, rule["require_rela_text"])
        if why:
            return {**v, "result": why, "failed_build": name}
        if cfg == "O0":
            try:
                n, full = eligible(d)
            except (RuntimeError, ValueError, KeyError, subprocess.TimeoutExpired) as e:
                return {**v, "result": "count_failed", "failed_build": name, "why": str(e)[-500:]}
            rec["eligible"] = n
            rec["count_stats"] = full.get("stats", {})
            if n < rule["o0_min_eligible_functions"]:
                return {**v, "result": "too_few_functions", "failed_build": name}
    for name, _, _ in names:
        problems = strip_and_verify(image, os.path.join(bdir, name))
        if problems:
            return {**v, "result": "strip_failed", "failed_build": name, "why": problems[:10]}
        v["builds"][name]["stripped"] = True
    return {**v, "result": "qualifies"}


# ---- decide -----------------------------------------------------------------------------------

def read_jsonl(path):
    if not path or not os.path.exists(path):
        return []
    with open(path) as f:
        return [json.loads(l) for l in f if l.strip()]


def merge(rule, cands, screens, builds):
    """One verdict per candidate that has one: {index: record}. A candidate whose screen passed
    but whose architectures are not all reported has no verdict (its job did not finish)."""
    by_arch = {}
    for b in builds:
        by_arch.setdefault(b["index"], {})[b["arch"]] = b
    out = {}
    for s in screens:
        i = s["index"]
        if cands["repos"][i]["full_name"] != s["repo"]:
            raise SystemExit(f"verdict for {s['repo']} at index {i} is not that candidate")
        rec = dict(s)
        if s["result"] == "screened":
            arches = by_arch.get(i, {})
            if any(a not in arches for a in rule["arches"]):
                continue
            rec["arches"] = {a: {k: arches[a][k] for k in arches[a] if k not in base_record(cands["repos"][i])}
                             for a in rule["arches"]}
            failed = [a for a in rule["arches"] if arches[a]["result"] != "qualifies"]
            rec["result"] = arches[failed[0]]["result"] if failed else "qualifies"
            if failed:
                rec["failed_arch"] = failed[0]
        out[i] = rec
    return out


def decide(rule, cands, verdicts):
    """CPP-1: walk the candidates in hash order and take the first `projects` qualifiers."""
    want, got = rule["projects"], []
    n = len(cands["repos"])
    for i in range(n):
        if i not in verdicts:
            return {"state": "needs_more", "next_start": i, "qualifiers": got, "want": want}
        if verdicts[i]["result"] == "qualifies":
            got.append({"index": i, "repo": verdicts[i]["repo"], "commit": verdicts[i]["commit"]})
            if len(got) == want:
                return {"state": "complete", "last_index": i, "qualifiers": got, "want": want}
    return {"state": "exhausted", "qualifiers": got, "want": want, "shortfall": want - len(got),
            "candidates": n}


def window(cands, verdicts, count, decision):
    """The next `count` candidates without a verdict, in hash order, from the decision's start."""
    if decision["state"] != "needs_more":
        return []
    return [r["index"] for r in cands["repos"][decision["next_start"]:]
            if r["index"] not in verdicts][:count]


def prior_verdicts(path):
    return {r["index"]: r for r in read_jsonl(path)}


# ---- commands ---------------------------------------------------------------------------------

def main(argv):
    cmd = argv[0]
    work = os.environ.get("FB_WORK") or os.environ.get("RUNNER_TEMP") or "/tmp"
    if cmd == "plan":
        rule, cands, count = load(argv[1]), load(argv[2]), int(argv[3])
        prior = prior_verdicts(argv[5] if len(argv) > 5 and argv[4] == "--prior" else None)
        d = decide(rule, cands, prior)
        idx = window(cands, prior, count, d)
        if not idx:
            raise SystemExit(f"nothing to qualify: {json.dumps({k: d[k] for k in d if k != 'qualifiers'})}")
        print(json.dumps([{"index": i, "repo": cands["repos"][i]["full_name"]} for i in idx]))
    elif cmd == "passed":  # the candidates of a screen artifact directory that go on to build
        idx = sorted(load(os.path.join(r, "screen.json"))["index"] for r, _, fs in os.walk(argv[1])
                     if "screen.json" in fs and load(os.path.join(r, "screen.json"))["result"] == "screened")
        print(json.dumps(idx))
    elif cmd == "screen":
        rule, cands, i, out = load(argv[1]), load(argv[2]), int(argv[3]), argv[4]
        v = screen(rule, candidate(cands, i), out, os.path.join(work, "screen"))
        write_json(os.path.join(out, "screen.json"), v)
        print(json.dumps({"index": i, "result": v["result"]}))
    elif cmd == "build":
        rule, cands, i, arch, out = load(argv[1]), load(argv[2]), int(argv[3]), argv[4], argv[5]
        v = build(rule, candidate(cands, i), arch, out, os.path.join(work, "build"))
        write_json(os.path.join(out, "verdict.json"), v)
        print(json.dumps({"index": i, "arch": arch, "result": v["result"]}))
    elif cmd == "decide":
        rule, cands, vdir = load(argv[1]), load(argv[2]), argv[3]
        opts = dict(zip(argv[4::2], argv[5::2]))
        screens, builds = [], []
        for r, _, fs in os.walk(vdir):
            for f in fs:
                if f == "screen.json":
                    screens.append(load(os.path.join(r, f)))
                elif f == "verdict.json":
                    builds.append(load(os.path.join(r, f)))
        new = merge(rule, cands, screens, builds)
        prior = prior_verdicts(opts.get("--prior"))
        clash = sorted(i for i in new if i in prior and prior[i] != new[i])
        if clash:
            raise SystemExit(f"candidates {clash[:10]} already have a different verdict")
        allv = {**prior, **new}
        d = decide(rule, cands, allv)
        d["results"] = {}
        for v in allv.values():
            d["results"][v["result"]] = d["results"].get(v["result"], 0) + 1
        d["verdicts"] = len(allv)
        d["unfinished"] = sorted({s["index"] for s in screens} - set(new))
        out = opts["--out"]
        os.makedirs(out, exist_ok=True)
        with open(os.path.join(out, "qualification.jsonl"), "w") as f:
            for i in sorted(allv):
                f.write(json.dumps(allv[i], sort_keys=True) + "\n")
        write_json(os.path.join(out, "decision.json"), d)
        print(json.dumps({k: d[k] for k in d if k != "qualifiers"}))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
