#!/usr/bin/env python3
"""Drive the multi-language pilot builds on one Linux host with Docker (run on the build VM).

The pilot corpora are RAW: pinned sources, unstripped and stripped binaries, build logs, a
toolchain record, licences and a manifest. Nothing here selects functions or writes truth.

  lang_pilot.py fetch <lang> <owner/repo@sha>   clone at the pin, vendor dependencies (the only
                                                step with a network), record dependency licences
  lang_pilot.py build <lang> <slug>             every (compiler, config) build, --network none
  lang_pilot.py post  <lang> <slug>             strip, verify, count functions (DWARF)

Layout under $FB_ROOT (default ~/fb/work):
  src/<lang>/<slug>/            the tree that is built (git checkout + vendor/), read-only mounted
  out/<lang>/<slug>/<build>/    build.json, build.log, bin/, stripped/, i/ (preprocessed), postbuild.json
  meta/<lang>/<slug>.json       repo, commit, licence, vendoring and dependency-licence evidence
Builds: cpp  gcc|clang x O0|O2|Os      (x86-64)
        go   gc x Nl|default           (x86-64; stripped as-built and stripped-no-pclntab)
        rust rustc x O0|O2|Os          (x86-64)
"""
import json, os, re, subprocess, sys

ROOT = os.environ.get("FB_ROOT", os.path.expanduser("~/fb/work"))
IMG = os.environ.get("FB_IMAGE", "fb-lang")
MATRIX = {"cpp": [("gcc", c) for c in ("O0", "O2", "Os")] + [("clang", c) for c in ("O0", "O2", "Os")],
          "go": [("gc", c) for c in ("Nl", "default")],
          "rust": [("rustc", c) for c in ("O0", "O2", "Os")]}
BUILDER = {"cpp": "build_project", "go": "build_go", "rust": "build_rust"}
PERMISSIVE = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unlicense", "0BSD",
              "BSL-1.0", "MIT-0", "Unicode-3.0", "Unicode-DFS-2016", "CC0-1.0", "BSD-3-Clause-Clear",
              "NCSA", "Python-2.0", "CC-BY-4.0"}
PERMISSIVE_EXCEPTIONS = {"LLVM-exception"}  # `Apache-2.0 WITH LLVM-exception`; any other exception fails


class ShError(RuntimeError):
    """A command failed; the message ends with the tail of its stderr."""


def sh(cmd, **kw):
    check = kw.pop("check", True)
    if check and "stderr" not in kw and "capture_output" not in kw:
        kw["stderr"] = subprocess.PIPE
        kw["text"] = True
    r = subprocess.run(cmd, shell=isinstance(cmd, str), check=False, **kw)
    if check and r.returncode != 0:
        tail = (r.stderr or "")[-1500:] if isinstance(r.stderr, str) else ""
        c = cmd if isinstance(cmd, str) else " ".join(cmd)
        raise ShError(f"exit {r.returncode}: {c[:200]}\n--stderr--\n{tail}")
    return r


def docker(args, network="none", mounts=(), env=(), cwd=None):
    cmd = ["docker", "run", "--rm", f"--network={network}"]
    for m in mounts:
        cmd += ["-v", m]
    for e in env:
        cmd += ["-e", e]
    return cmd + [IMG] + list(args)


def own(path):
    """Containers run as root; hand their output back to the invoking user."""
    sh(docker(["chown", "-R", f"{os.getuid()}:{os.getgid()}", "/out"], mounts=[f"{path}:/out"]))


_SPDX_TOKEN = re.compile(r"\s*(\(|\)|/|[A-Za-z0-9][A-Za-z0-9.\-]*\+?)")


def spdx_ok(expr):
    """True only if the SPDX license expression can be satisfied with permissive licences alone.

    Grammar (SPDX 2.3 Annex D, plus cargo's legacy `/` as OR):
        expr := and ("OR" and)*     and := with ("AND" with)*
        with := atom ("WITH" exception-id)?     atom := license-id "+"? | "(" expr ")"
    OR is satisfied by any operand, AND by all. Fails closed: an unknown license id, an exception
    other than PERMISSIVE_EXCEPTIONS, a LicenseRef, a lower-case operator, empty input, trailing
    tokens or unbalanced parentheses all return False."""
    if not isinstance(expr, str):
        return False
    toks, pos = [], 0
    expr = expr.strip()
    while pos < len(expr):
        m = _SPDX_TOKEN.match(expr, pos)
        if not m:
            return False
        toks.append(m.group(1))
        pos = m.end()
    i = 0

    def peek():
        return toks[i] if i < len(toks) else None

    def take():
        nonlocal i
        i += 1
        return toks[i - 1]

    def p_or():
        v = p_and()
        while peek() in ("OR", "/"):
            take()
            r = p_and()
            v = v or r
        return v

    def p_and():
        v = p_with()
        while peek() == "AND":
            take()
            r = p_with()
            v = v and r
        return v

    def p_with():
        v = p_atom()
        if peek() == "WITH":
            take()
            exc = peek()
            if exc is None or exc in ("(", ")", "/", "AND", "OR", "WITH"):
                raise ValueError("exception id expected")
            take()
            v = v and exc in PERMISSIVE_EXCEPTIONS
        return v

    def p_atom():
        t = peek()
        if t is None or t in (")", "/", "AND", "OR", "WITH"):
            raise ValueError("license expected")
        take()
        if t == "(":
            v = p_or()
            if peek() != ")":
                raise ValueError("missing )")
            take()
            return v
        base = t[:-1] if t.endswith("+") else t
        return base in PERMISSIVE

    try:
        v = p_or()
        if i != len(toks):
            return False
        return bool(v)
    except ValueError:
        return False


# `go mod vendor` and `go mod verify` must both succeed. The one tolerated vendor message is
# "no dependencies to vendor" (a module without dependencies has no vendor/; go reports it).
GO_VENDOR_SCRIPT = """cd /src || exit 1
out=$(go mod vendor 2>&1); rc=$?
printf '%s\\n' "$out" >&2
if [ $rc -ne 0 ] && ! printf '%s' "$out" | grep -q 'no dependencies to vendor'; then exit $rc; fi
go mod verify >&2 || exit $?
exit 0
"""


def fetch(lang, spec):
    repo, sha = spec.split("@")
    slug = repo.replace("/", "__")
    src = f"{ROOT}/src/{lang}/{slug}"
    os.makedirs(f"{ROOT}/meta/{lang}", exist_ok=True)
    sh(f"rm -rf {src} && mkdir -p {src} && git init -q {src} && git -C {src} fetch -q --depth 1 "
       f"https://github.com/{repo} {sha} && git -C {src} checkout -q FETCH_HEAD && "
       f"git -C {src} submodule update -q --init --recursive --depth 1")
    commit = sh(["git", "-C", src, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    assert commit == sha, (commit, sha)
    meta = {"repo": repo, "commit": commit, "slug": slug, "lang": lang, "vendoring": []}
    sh(f"rm -rf {src}/.git")  # sources only; the pin is recorded
    m = [f"{src}:/src"]
    if lang == "rust":
        sh(docker(["sh", "-c", "set -e; cd /src && ls Cargo.lock && mkdir -p .cargo && "
                   "cargo vendor --locked vendor > /tmp/vcfg 2> /tmp/vlog || { cat /tmp/vlog; exit 1; }; tail -5 /tmp/vlog; "
                   "printf '%s\\n' \"$(cat /tmp/vcfg)\" > .cargo/config.toml; "
                   "T=x86_64-unknown-linux-gnu; "
                   "cargo tree --offline --locked --workspace --target $T -e normal --prefix none -f '{p}|{l}' "
                   "> /src/.fb-linked.txt; "
                   "cargo tree --offline --locked --workspace --target $T -e build --prefix none -f '{p}|{l}' "
                   "> /src/.fb-buildtime.txt"],
                  network="bridge", mounts=m, env=["CARGO_HOME=/tmp/ch"]))
        own(src)
        def rd(fn, kind):
            seen, out = set(), []
            for l in open(f"{src}/{fn}"):
                l = l.strip()
                if not l or l.endswith("(*)") and "|" not in l:
                    continue
                pkg, _, lic = l.replace(" (*)", "").partition("|")
                lic = lic.strip() or None
                local = "(/src" in pkg
                key = (pkg.split(" (")[0], kind)
                if key in seen:
                    continue
                seen.add(key)
                out.append({"package": pkg.split(" (")[0], "license": lic, "local": local, "role": kind})
            os.remove(f"{src}/{fn}")
            return out
        deps = rd(".fb-linked.txt", "linked") + rd(".fb-buildtime.txt", "build-time")
        meta["dependency_licenses"] = deps
        meta["dependency_license_bad"] = [d for d in deps if not d["local"] and
                                          not (d["license"] and spdx_ok(d["license"]))]
    elif lang == "go":
        sh(docker(["sh", "-c", GO_VENDOR_SCRIPT],
                  network="bridge", mounts=m, env=["GOFLAGS=-mod=mod", "GOCACHE=/tmp/gc", "GOPATH=/tmp/gp",
                                                   "GOPROXY=https://proxy.golang.org", "GONOSUMDB=", "GOTOOLCHAIN=local"]))
        own(src)
        # licence texts of every vendored module, classified by distinctive phrases
        meta["dependency_licenses"] = go_licenses(src)
        meta["dependency_license_bad"] = [d for d in meta["dependency_licenses"] if d["license"] is None
                                          or not d["license"] in PERMISSIVE]
    else:
        meta["dependency_licenses"] = []
        meta["note"] = "C++: dependencies are those inside the tree; scan of third-party directories below"
        meta["bundled_license_files"] = sorted(
            os.path.relpath(os.path.join(r, f), src) for r, _, fs in os.walk(src) for f in fs
            if re.match(r"(LICEN[CS]E|COPYING|NOTICE)", f, re.I))[:200]
    lic = sorted(f for f in os.listdir(src) if re.match(r"(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)", f, re.I))
    meta["license_files"] = lic
    json.dump(meta, open(f"{ROOT}/meta/{lang}/{slug}.json", "w"), indent=1)
    print(json.dumps({k: (v if not isinstance(v, list) or len(v) < 8 else f"[{len(v)} items]")
                      for k, v in meta.items()}))


def go_licenses(src):
    mods = {}
    if not os.path.exists(f"{src}/vendor/modules.txt"):
        return []  # a module with no dependencies has nothing to vendor
    mt = open(f"{src}/vendor/modules.txt").read().splitlines()
    cur = None
    for l in mt:
        if l.startswith("# "):
            cur = l[2:].split()[0]; mods[cur] = {"module": cur, "version": l[2:].split()[1] if len(l[2:].split()) > 1 else "",
                                                 "packages": 0}
        elif cur and not l.startswith("#") and l.strip():
            mods[cur]["packages"] += 1
    out = []
    for m, d in mods.items():
        if not d["packages"]:  # listed in go.mod but no package of it is built: not linked
            continue
        p = f"{src}/vendor/{m}"
        texts = []
        if os.path.isdir(p):
            for f in os.listdir(p):
                if re.match(r"(LICEN[CS]E|COPYING|UNLICENSE)", f, re.I) and os.path.isfile(f"{p}/{f}"):
                    texts.append(open(f"{p}/{f}", errors="replace").read())
        lic = classify("\n".join(texts)) if texts else None
        out.append({**d, "license": lic, "license_files": bool(texts)})
    return out


def classify(t):
    """Name a licence text by distinctive phrases, first match wins: a text that quotes both a
    permissive and a copyleft licence is named by the permissive one, so the copyleft check in
    scan_license_files only sees what classify() reports. The order is the one the pilots were
    qualified with, except BSL-1.0, which was added afterwards ahead of MPL and the GPL family;
    it can only turn a copyleft or UNCLASSIFIED verdict into BSL-1.0, never the reverse."""
    tl = " ".join(t.lower().split())
    if "apache license" in tl and "version 2.0" in tl:
        return "Apache-2.0"
    if "permission is hereby granted, free of charge" in tl:
        return "MIT"
    if "redistribution and use in source and binary forms" in tl:
        if "neither the name" in tl or "may be used to endorse" in tl:
            return "BSD-3-Clause"
        return "BSD-2-Clause"
    if "permission to use, copy, modify, and/or distribute" in tl or "permission to use, copy, modify, and distribute this software for any purpose with or without fee" in tl:
        return "ISC"
    if "boost software license" in tl:
        return "BSL-1.0"
    if "this is free and unencumbered software" in tl:
        return "Unlicense"
    if "mozilla public license" in tl:
        return "MPL-2.0"
    if "gnu general public license" in tl or "gnu lesser general public license" in tl or "affero" in tl:
        return "GPL-family"
    return "UNCLASSIFIED"


def scan_license_files(src, strict):
    """Classify every LICENSE/COPYING file under `src`. Returns the problems as "path:class".
    Copyleft (GPL family, MPL-2.0) is always a problem; with `strict` (C++, whose dependencies
    are in-tree texts and have no declared SPDX field) so is any text that classify() cannot
    place in PERMISSIVE: fail closed, as Go does."""
    bad = []
    for r, _, fs in os.walk(src):
        for f in fs:
            if re.match(r"(LICEN[CS]E|COPYING)", f, re.I):
                with open(os.path.join(r, f), errors="replace") as fh:
                    c = classify(fh.read())
                if c in ("GPL-family", "MPL-2.0") or (strict and c not in PERMISSIVE):
                    bad.append(os.path.relpath(os.path.join(r, f), src) + ":" + c)
    return bad


def build(lang, slug, only=None):
    src = f"{ROOT}/src/{lang}/{slug}"
    for fam, cfg in MATRIX[lang]:
        if only and f"{fam}-{cfg}" not in only.split(","):
            continue
        o = f"{ROOT}/out/{lang}/{slug}/{fam}-{cfg}"
        sh(f"rm -rf {o} && mkdir -p {o}")
        args = ["timeout", "5400"] + ([BUILDER[lang], "/src", fam, cfg, "/out/b"] if lang == "cpp"
                                     else [BUILDER[lang], "/src", cfg, "/out/b"])
        log = open(f"{o}/build.log", "w")
        r = sh(docker(args, mounts=[f"{src}:/src:ro", f"{o}:/out"]), check=False, stdout=log,
               stderr=subprocess.STDOUT)
        own(o)
        # builders write /out/b/{bin,build.json,i,tu_log.jsonl}; hoist
        sh(f"mv {o}/b/* {o}/ && rmdir {o}/b", check=False)
        print(fam, cfg, "rc", r.returncode, open(f"{o}/build.log").read()[-200:].strip())


def post(lang, slug, only=None):
    for fam, cfg in MATRIX[lang]:
        if only and f"{fam}-{cfg}" not in only.split(","):
            continue
        o = f"{ROOT}/out/{lang}/{slug}/{fam}-{cfg}"
        if not os.path.isdir(f"{o}/bin"):
            continue
        meta = json.load(open(f"{ROOT}/meta/{lang}/{slug}.json"))
        r = sh(docker(["fb_postbuild", "/out"] + (["--go"] if lang == "go" else []), mounts=[f"{o}:/out"]),
               check=False, capture_output=True, text=True)
        own(o)
        print(fam, cfg, "postbuild", r.stdout.strip(), r.stderr.strip()[-300:])
        bj = json.load(open(f"{o}/build.json"))
        owner = bj["work_dir"] if lang != "go" else None
        if lang == "go":
            owner = next(l.split()[1].strip('"') for l in open(f"{ROOT}/src/go/{slug}/go.mod")
                         if l.startswith("module "))
        reports = []
        an = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fb_analyze.py")
        for fn in sorted(os.listdir(f"{o}/bin")):
            # report-only DWARF counts, run on the host (needs pyelftools in this interpreter)
            p = subprocess.run([sys.executable, an, f"{o}/bin/{fn}", lang, owner], capture_output=True, text=True)
            try:
                reports.append(json.loads(p.stdout))
            except Exception:
                reports.append({"binary": fn, "error": (p.stderr or p.stdout)[-300:]})
        json.dump(reports, open(f"{o}/analysis.json", "w"))


QUAL = {"cpp": "gcc-O0,clang-O0", "go": "gc-Nl", "rust": "rustc-O0"}
MAIN_RE = {"cpp": r"\bmain\s*\(", "go": r"^package main\b", "rust": r"\bfn main\s*\("}
SRC_EXT = {"cpp": (".cc", ".cpp", ".cxx", ".c++"), "go": (".go",), "rust": (".rs",)}


def has_main(src, lang):
    """True if a source file of the language outside vendored and test directories defines main."""
    for r, ds, fs in os.walk(src):
        ds[:] = [d for d in ds if d not in ("vendor", "third_party", "thirdparty", "external", "deps", "test", "tests")]
        for f in fs:
            if f.endswith(SRC_EXT[lang]) and re.search(MAIN_RE[lang], open(f"{r}/{f}", errors="replace").read(), re.M):
                return True
    return False


def qualify(lang, spec, need="50", cap="100000"):
    """Objective gate, fixed before any candidate is tried (selection/AGENTS.md):
    the repository clones; it has a source file that defines main; its pinned tree carries no
    copyleft licence text; the O0 build(s) succeed offline in the image; and each O0 binary set
    has at least `need` distinct project-owned source functions (the DWARF count of fb_analyze).
    Prints one JSON line with the verdict and the reason."""
    repo = spec.split("@")[0]
    slug = repo.replace("/", "__")
    v = {"repo": repo, "need": int(need), "cap": int(cap)}
    try:
        fetch(lang, spec)
    except Exception as e:  # clone, vendoring (missing Cargo.lock / go.mod) ...
        v.update(result="fails_fetch", why=str(e)[-1500:]); print("VERDICT " + json.dumps(v)); return
    src = f"{ROOT}/src/{lang}/{slug}"
    meta = json.load(open(f"{ROOT}/meta/{lang}/{slug}.json"))
    if lang == "go" and not os.path.exists(f"{src}/go.mod"):
        v.update(result="no_root_go_mod"); print("VERDICT " + json.dumps(v)); return
    if lang == "rust" and not os.path.exists(f"{src}/Cargo.toml"):
        v.update(result="no_root_cargo_toml"); print("VERDICT " + json.dumps(v)); return
    if not has_main(src, lang):
        v.update(result="no_main"); print("VERDICT " + json.dumps(v)); return
    bad = meta.get("dependency_license_bad") or []
    if bad:
        v.update(result="dependency_license", why=bad[:5]); print("VERDICT " + json.dumps(v)); return
    cl = scan_license_files(src, strict=(lang == "cpp"))
    if cl:
        v.update(result="bundled_copyleft", why=cl[:5]); print("VERDICT " + json.dumps(v)); return
    build(lang, slug, QUAL[lang])
    post(lang, slug, QUAL[lang])
    counts = {}
    for b in QUAL[lang].split(","):
        a = f"{ROOT}/out/{lang}/{slug}/{b}/analysis.json"
        ok = os.path.exists(a) and json.load(open(f"{ROOT}/out/{lang}/{slug}/{b}/build.json")).get("success")
        counts[b] = sum(x.get("distinct_source_functions", 0) for x in json.load(open(a))) if ok else None
    v["counts"] = counts
    v["commit"] = meta["commit"]
    if any(c is None for c in counts.values()):
        v["result"] = "build_failed"
    elif min(counts.values()) < int(need):
        v["result"] = "too_few_functions"
    elif max(counts.values()) > int(cap):
        v["result"] = "too_many_functions"  # pilot size: one project must not be the whole pilot
    else:
        v["result"] = "qualifies"
    print("VERDICT " + json.dumps(v))


if __name__ == "__main__":
    cmd = sys.argv[1]
    {"fetch": fetch, "build": build, "post": post, "qualify": qualify}[cmd](*sys.argv[2:])
