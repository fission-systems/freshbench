#!/usr/bin/env python3
"""Assemble one pilot corpus tree from lang_pilot.py's output (run on the build VM).

usage: lang_assemble.py <lang> <slug,slug,...> <dest-dir>
Writes <dest>/ in the layout of the README it generates and a manifest.jsonl.gz with path, size,
sha256, kind and provenance for every file but itself. Nothing is selected or scored.
"""
import collections, gzip, hashlib, json, os, re, shutil, subprocess, sys

lang, slugs, dest = sys.argv[1], sys.argv[2].split(","), sys.argv[3]
ROOT = os.environ.get("FB_ROOT", os.path.expanduser("~/fb/work"))
os.makedirs(dest, exist_ok=True)


def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def tar_zst(srcdir, out, exclude=()):
    os.makedirs(os.path.dirname(out), exist_ok=True)
    ex = " ".join(f"--exclude={e}" for e in exclude)
    subprocess.run(f"tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner {ex} -C {srcdir} -cf - . "
                   f"| zstd -q -19 -T4 -o {out} -f", shell=True, check=True)


sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pilot_notes
LICENSES = pilot_notes.licenses_from_qualification(f"{dest}/selection/qualification.jsonl")
entries, dedup = [], collections.OrderedDict()
prov = {}
for slug in slugs:
    meta = json.load(open(f"{ROOT}/meta/{lang}/{slug}.json"))
    lic = LICENSES.get(meta["repo"])
    assert lic, f"no licence recorded in selection/qualification.jsonl for {meta['repo']}"
    prov[slug] = {"source_repo": f"https://github.com/{meta['repo']}", "source_commit": meta["commit"],
                  "license": lic}
    pdir = f"{dest}/projects/{slug}"
    os.makedirs(pdir, exist_ok=True)
    src = f"{ROOT}/src/{lang}/{slug}"
    for f in meta["license_files"]:
        if os.path.isdir(f"{src}/{f}"):
            shutil.copytree(f"{src}/{f}", f"{pdir}/{f}", dirs_exist_ok=True)
        else:
            shutil.copy(f"{src}/{f}", pdir)
    json.dump(meta, open(f"{pdir}/dependencies.json", "w"), indent=1, sort_keys=True)
    for rel in meta.get("bundled_license_files", []):  # in-tree third-party licence texts (C++)
        if "/" in rel:
            os.makedirs(os.path.dirname(f"{pdir}/bundled/{rel}"), exist_ok=True)
            shutil.copy(f"{src}/{rel}", f"{pdir}/bundled/{rel}")
    # the tree that was built (checkout + vendor/), deterministic
    tar_zst(src, f"{dest}/sources/{slug}.tar.zst")
    for b in sorted(os.listdir(f"{ROOT}/out/{lang}/{slug}")):
        o = f"{ROOT}/out/{lang}/{slug}/{b}"
        if not os.path.isdir(f"{o}/bin"):
            continue
        bd = f"{dest}/builds/{b}/{slug}"
        os.makedirs(bd, exist_ok=True)
        for f in ("build.json", "build.log", "tu_log.jsonl", "postbuild.json"):
            if os.path.exists(f"{o}/{f}"):
                shutil.copy(f"{o}/{f}", bd)
        for kind, sub in (("binaries", "bin"), ("stripped", "stripped"), ("stripped-no-pclntab", "stripped-no-pclntab")):
            if os.path.isdir(f"{o}/{sub}"):
                td = f"{dest}/{kind}/{b}/{slug}"
                os.makedirs(td, exist_ok=True)
                for f in sorted(os.listdir(f"{o}/{sub}")):
                    shutil.copy(f"{o}/{sub}/{f}", td)
        if os.path.isdir(f"{o}/i") and os.listdir(f"{o}/i"):
            tar_zst(f"{o}/i", f"{dest}/preprocessed/{b}/{slug}.tar.zst")
        if lang == "rust" and os.path.isdir(f"{o}/mir") and os.listdir(f"{o}/mir"):
            tar_zst(f"{o}/mir", f"{dest}/mir/{b}/{slug}.tar.zst")
        if os.path.exists(f"{o}/analysis.json"):
            os.makedirs(f"{dest}/analysis/{b}", exist_ok=True)
            shutil.copy(f"{o}/analysis.json", f"{dest}/analysis/{b}/{slug}.json")
            an = json.load(open(f"{o}/analysis.json"))
            d = dedup.setdefault(b, {"binaries": 0, "project_owned_dies": 0, "distinct_per_binary_sum": 0,
                                     "sites_with_several_instances": 0, "instances_in_those_sites": 0,
                                     "tombstoned": 0, "dies_with_code": 0, "no_declaration_site": 0, "_union": set(), "_per_slug": {}})
            for a in an:
                if "functions" not in a:
                    continue
                d["binaries"] += 1
                d["project_owned_dies"] += a["project_owned_dies"]
                d["distinct_per_binary_sum"] += a["distinct_source_functions"]
                d["sites_with_several_instances"] += a["sites_with_several_instances"]
                d["instances_in_those_sites"] += a["instances_in_those_sites"]
                d["tombstoned"] += a["tombstoned"]
                d["dies_with_code"] += a["dies_with_code"]
                d["no_declaration_site"] += a["no_declaration_site"]
                d["_union"].update((slug, x) for x in a["functions"])
                ps = d["_per_slug"].setdefault(slug, {"binaries": 0, "distinct_sum": 0, "union": set()})
                ps["binaries"] += 1; ps["distinct_sum"] += a["distinct_source_functions"]; ps["union"].update(a["functions"])
for b, d in dedup.items():
    u = d.pop("_union")
    d["distinct_source_functions_across_binaries"] = len(u)
    d["source_to_binary_duplicates"] = d["distinct_per_binary_sum"] - len(u)  # same source function in 2+ binaries
    d["per_project"] = {s: {"binaries": v["binaries"], "distinct_per_binary_sum": v["distinct_sum"],
                            "distinct": len(v["union"]),
                            "source_to_binary_duplicates": v["distinct_sum"] - len(v["union"])}
                        for s, v in d.pop("_per_slug").items()}
os.makedirs(f"{dest}/analysis", exist_ok=True)
json.dump(dedup, open(f"{dest}/analysis/dedup.json", "w"), indent=1)

# README and toolchain record
LANGNAME = {"cpp": "C++", "go": "Go", "rust": "Rust"}[lang]
TOOLS = {
    "cpp": "g++ 16.2.0 and clang++ 23.1.6 of the M1 build image (the same image digest); x86-64 only; "
           "`fbcxx-gcc` / `fbcxx-clang` pin the flags (see `build/fbcc.py`): `-g -fno-builtin`, "
           "`-O0|-O2|-Os`, `-std=gnu++17` when the project names no `-std`, `-ffunction-sections`, "
           "`-Wl,--emit-relocs` (relocation truth; docs/rfc-re-tool-tracks.md 7.3), plus "
           "`-grecord-command-line` for clang. Preprocessed `.ii` translation units are kept.",
    "go": "gc, go1.27.4 linux/amd64 (https://go.dev/dl/, archive sha256 "
          "`7226736c2339719cda28fbf3a54d71aa63bcefe376e98cef00034268dab24840`); `CGO_ENABLED=0 "
          "GOOS=linux GOARCH=amd64 GOFLAGS= GOPROXY=off GOTOOLCHAIN=local`, `-mod=vendor -trimpath "
          "-buildmode=exe`, no `-ldflags` (symbols and DWARF kept). Configs: `gc-Nl` = "
          "`-gcflags=all=-N -l`, `gc-default`. No gccgo. No `--emit-relocs` equivalent exists, so "
          "relocation-based truth is `not_measured` for Go (RFC 10.1).",
    "rust": "rustc 1.100.1 (20ddd0171 2026-11-25, LLVM 23.1.5), cargo 1.100.1, x86_64-unknown-linux-gnu "
            "(standalone installer sha256 `cf0d1dc00dbccc0bc63ec0bdb3da8bafe3e969cb3fbfa36dc5e6205467a50fea`); "
            "`cargo build --release --bins --workspace --offline --locked --target x86_64-unknown-linux-gnu` "
            "with `CARGO_PROFILE_RELEASE_*` pinned (opt-level 0|2|s, codegen-units=1, lto=off, debug=2, "
            "strip=none, incremental=false, panic=unwind, debug-assertions=false, overflow-checks=false) and "
            "`RUSTFLAGS=-C linker=/usr/local/bin/gcc -C link-arg=-Wl,--emit-relocs`; linker is the image's GCC 16.2.0.",
}
BUILDS = sorted(dedup)
rows_proj = []
for slug in slugs:
    m = json.load(open(f"{ROOT}/meta/{lang}/{slug}.json"))
    deps = m.get("dependency_licenses") or []
    bundled = [r for r in m.get("bundled_license_files", []) if "/" in r]
    rows_proj.append((slug, prov[slug]["license"], m["commit"],
                      len({d.get("package") or d.get("module") for d in deps}), bundled))
lines = [f"# FreshBench pilot corpus: {LANGNAME}", "",
         "**Pilot, unpublished, not a milestone.** This is a raw build of a few projects to measure what a "
         f"{LANGNAME} corpus costs (docs/rfc-multilang-corpus.md, D9 option c). It is not M1/M2/M3, no result "
         "is published from it, and it will be rebuilt, not edited, when the real corpus is defined. "
         "`m1/` is untouched.", "",
         "What is here: pinned sources (the exact tree that was built, vendored dependencies included), unstripped "
         "and stripped binaries, build logs, the toolchain record, licence files, and a manifest with sha256 per "
         "file. What is **not** here: function selection, truth (source graphs, identities), scoring. Those need "
         "the language seam, which is not written. Nothing built was ever executed; FreshBench is static-only.", "",
         "## Toolchain", "", TOOLS[lang], "",
         "Image: the pinned M1 cross image "
         "`ghcr.io/fission-systems/freshbench-build-cross@sha256:83f041f7a522f4012b7fe756a22c26000a424791a29ebac9dcf0af3df3ec3407` "
         "plus `build/Dockerfile.lang` (Go and Rust fixed by archive sha256), run with `--network none`. "
         "Strip: `llvm-strip --strip-all -R .comment -R .note.gnu.build-id` (llvm 23.1.6), exactly the "
         "command `freshbench prepare` uses for M1.", ""]
lines += ["## Projects", "", "| project | SPDX | commit | distinct dependency packages | in-tree third-party licence texts |",
          "|---|---|---|---:|---|"]
for slug, l, c, n, bl in rows_proj:
    lines.append(f"| `{slug}` | {l} | `{c[:12]}` | {n} | {', '.join('`'+x+'`' for x in bl) or '-'} |")
lines += ["", "Selection: `selection/` holds the ordered candidate list (sha256 of `freshbench-v1/<owner/repo lower>`), "
          "the exclusions, and every candidate that was tried in order with its verdict. Dependency licences "
          "(statically linked and build-time) are in `projects/<project>/dependencies.json`; a project with a "
          "non-permissive dependency licence is a verdict, not an exception.", "",
          "## Builds and counts", "",
          "Counts are DWARF measurements of the **unstripped** binaries (`analysis/`), reported to size the corpus. "
          "They select nothing and are not truth. A function is *project-owned* when its declaration file is in the "
          "project tree and not under a vendor/third-party directory; a *distinct source function* is a unique "
          "(declaration file, declaration line, qualified name). Lambdas, closures and Go function literals are "
          "counted and excluded (RFC 4, rule 4). `dup` is the number of distinct source functions that appear in "
          "more than one binary of the same build (the same source compiled into several programs); `multi` is "
          "the number of source functions with several instances in one binary (templates, generics, "
          "constructor variants) and the instances they produce.", "",
          "| build | binaries | project-owned DIEs | distinct per binary (sum) | distinct across binaries | dup | multi sites (instances) | gc-sections tombstones |",
          "|---|---:|---:|---:|---:|---:|---:|---:|"]
for b in BUILDS:
    d = dedup[b]
    lines.append(f"| `{b}` | {d['binaries']} | {d['project_owned_dies']} | {d['distinct_per_binary_sum']} | "
                 f"{d['distinct_source_functions_across_binaries']} | {d['source_to_binary_duplicates']} | "
                 f"{d['sites_with_several_instances']} ({d['instances_in_those_sites']}) | {d['tombstoned']} |")
lines += [""] + pilot_notes.addendum(lang) + ["## Layout", "",
          "```", "builds/<build>/<project>/        build.json (steps, flags, toolchain), build.log, postbuild.json, tu_log.jsonl",
          "binaries/<build>/<project>/      unstripped, with DWARF (grading input only)",
          "stripped/<build>/<project>/      llvm-strip --strip-all (decompiler input)"]
if lang == "go":
    lines.append("stripped-no-pclntab/<build>/..   as-built stripped with the .gopclntab bytes zeroed and its section header SHT_NULL (RFC 6.3, D10)")
if lang == "cpp":
    lines.append("preprocessed/<build>/<project>.tar.zst   the -E output of every translation unit (.ii) and tu_log.jsonl's index")
if lang == "rust" and os.path.isdir(f"{dest}/mir"):
    lines.append("mir/<build>/<project>.tar.zst   rustc O0 reference MIR, dependency inputs and capture records")
lines += ["sources/<project>.tar.zst        the built tree (git checkout at the pinned commit + vendor/), sorted, mtime 0",
          "projects/<project>/              licence files, dependencies.json (repo, commit, dependency licences)",
          "analysis/<build>/<project>.json  per-binary DWARF counts, with the list of distinct source functions",
          "analysis/dedup.json              the table above, per project",
          "selection/                       candidate order, exclusions, qualification verdicts",
          "manifest.jsonl.gz                path, size, sha256, kind, provenance of every file", "```", ""]
notes = {
 "cpp": ["* Header-defined functions of the project are counted (RFC D6a); one row per source function is a selection rule for later.",
         "* `-Wl,--emit-relocs` leaves `.rela.*` in the **unstripped** binaries only; `postbuild.json` records that the stripped copies have none.",
         "* CMake's compiler-probe translation units appear in `tu_log.jsonl` and `preprocessed/`; they were not filtered."],
 "go": ["* `gc-Nl`: the runtime ignores `-N`; the DWARF producer of project units reads `-N -l regabi`, of `gc-default` `regabi`.",
        "* The default build keeps `.gopclntab`, so every tool can read function names from a stripped Go binary; `stripped-no-pclntab/` is the boundary-track variant."],
 "rust": ["* rustc's DWARF producer carries no opt-level; the effective flags are in `build.json`.",
          "* Most DIEs with code are gc-sections tombstones of std and dependency code that is not linked "
          "(`tombstoned` over `dies_with_code`: " + ", ".join(f"{b} {dedup[b]['tombstoned']}/{dedup[b]['dies_with_code']}" for b in BUILDS) + "); "
          "they are not rows (RFC 4).",
          "* `.debug_gdb_scripts` (an allocated stub, not DWARF) survives `llvm-strip --strip-all`, as for any Rust binary; `postbuild.json` does not treat it as debug info."],
}[lang]
lines += ["## Notes", ""] + notes + ["",
          "## Verify", "", "```bash", "hf download sjkim1127/freshbench-v2 --repo-type dataset --revision <revision> "
          f"--include \"pilot-{lang}/**\" --local-dir data", "```",
          f"then compare every file in `pilot-{lang}/manifest.jsonl.gz` (sha256, size). The revision is recorded in the freshbench repository (corpus/pilot-{lang}/README.md).", ""]
open(f"{dest}/README.md", "w").write("\n".join(lines))
# manifest
KINDS = [("binaries/", "binary"), ("stripped-no-pclntab/", "stripped_no_pclntab"), ("stripped/", "stripped"),
         ("sources/", "source_archive"), ("preprocessed/", "preprocessed_archive"), ("mir/", "mir_archive"), ("projects/", "license"),
         ("builds/", "build_record"), ("analysis/", "analysis"), ("selection/", "selection")]
rows = []
for r, _, fs in os.walk(dest):
    for f in fs:
        p = os.path.join(r, f)
        rel = os.path.relpath(p, dest)
        if rel in ("manifest.jsonl.gz",):
            continue
        kind = next((k for pre, k in KINDS if rel.startswith(pre)), "doc")
        if kind == "license" and f == "dependencies.json":
            kind = "dependency_licenses"
        e = {"path": rel, "sha256": sha(p), "size": os.path.getsize(p), "kind": kind}
        parts = rel.split("/")
        slug = next((s for s in slugs if s in parts or rel.endswith(f"/{s}.tar.zst") or f"/{s}/" in rel), None)
        if slug:
            e["project"] = slug
            e.update({k: v for k, v in prov[slug].items() if v})
        if kind in ("binary", "stripped", "stripped_no_pclntab", "build_record", "mir_archive") and len(parts) > 1:
            e["build"] = parts[1]
            bj = f"{ROOT}/out/{lang}/{slug}/{parts[1]}/build.json" if slug else None
            if bj and os.path.exists(bj):
                j = json.load(open(bj))
                e["flags"] = j.get("flags")
                if kind == "mir_archive":
                    e["reference_opt_level"] = "0"
                    e["target"] = j.get("target")
                e["compiler_version"] = (j.get("cc_fb_version") or j.get("go_version")
                                         or (j.get("rustc_version") or "").splitlines()[0:1] and j["rustc_version"].splitlines()[0])
        rows.append(e)
rows.sort(key=lambda e: e["path"])
with gzip.open(f"{dest}/manifest.jsonl.gz", "wt") as f:
    for e in rows:
        f.write(json.dumps(e, sort_keys=True) + "\n")
c = collections.Counter(e["kind"] for e in rows)
print(json.dumps({"files": len(rows), "bytes": sum(e["size"] for e in rows), "kinds": c}))
