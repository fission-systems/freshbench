#!/usr/bin/env python3
"""Assemble m2-go's raw corpus from its qualification's artifacts, for `freshbench pilot prepare-go`.

usage: m2_assemble_go.py qualifiers <rule> <snapshot> <qualification.jsonl>
         the corpus's projects as JSON: each popularity band's first share of qualifiers, with the
         run that holds their artifacts. Refused while the qualification needs another window.
       m2_assemble_go.py assemble <rule> <qualifiers.json> <artifacts-dir> <out-dir>
         <artifacts-dir>/<index>/{screen/screen.json, license/, src/src.tar.gz,
         tree-<arch>/snap.tar.zst} are that run's artifacts of the candidate. Writes the raw layout
         and its manifest to <out-dir> and prints the sha256 of the uncompressed manifest (the pin).
       m2_assemble_go.py summary <preparation-summary.json>
         what `pilot prepare-go` printed, with the number of refusals in place of their list.

Nothing is selected here and no project file is run. `projects/<project>/` holds the licence files,
the screen's dependency record and the build scripts; with `sources/<project>.tar.zst`, the tree
that was built (vendored modules included), that is the corresponding source (M2-D24).
"""
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile

import m2_qualify as mq

BUILD_DIR = Path(__file__).resolve().parent
SCRIPTS = ("build_go.py", "fb_postbuild.py", "Dockerfile.lang")
# a snapshot's directory and the raw corpus's directory it becomes
KINDS = (("bin", "binaries"), ("stripped", "stripped"), ("stripped-no-pclntab", "stripped-no-pclntab"))
MANIFEST_KINDS = {"binaries": "binary", "stripped": "stripped", "stripped-no-pclntab": "stripped_no_pclntab",
                  "sources": "source_archive", "projects": "license", "builds": "build_record"}


def slug(repo):
    return repo.lower().replace("/", "__")


def qualifiers(rule, cands, verdicts):
    """decide's qualifiers with the run that qualified each."""
    d = mq.decide_bands(rule, cands, verdicts)
    if d["state"] not in ("complete", "exhausted"):
        raise SystemExit(f"the qualification is not finished: {d['state']}")
    return [{**q, "run_id": verdicts[q["index"]]["attempts"][-1]["run_id"]} for q in d["qualifiers"]]


def need(path, what):
    if not mq.regular(str(path)):
        raise SystemExit(f"{what}: {path} is missing or not a regular file")
    return path


def copy(src, dest, what):
    need(src, what)
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(src, dest, follow_symlinks=False)


def copy_tree(src, dest, what):
    """Every file of `src`; a link or a special file is refused."""
    for root, dirs, files in os.walk(src, followlinks=False):
        dirs.sort()
        for name in sorted(files) + [d for d in dirs if os.path.islink(os.path.join(root, d))]:
            p = Path(root) / name
            copy(p, dest / p.relative_to(src), what)


def unpack_snapshot(archive, dest):
    """`snap.tar.zst` of a build job, through tarfile's `data` filter."""
    need(archive, "snapshot")
    with tempfile.TemporaryDirectory() as tmp:
        tar = os.path.join(tmp, "snap.tar")
        subprocess.run(["zstd", "-q", "-d", str(archive), "-o", tar], check=True)
        with tarfile.open(tar) as t:
            try:
                t.extractall(dest, filter="data")
            except tarfile.FilterError as e:
                raise SystemExit(f"{archive}: not a regular file tree: {e}")


def recompress(tar_gz, out):
    """The screened tree's tar, zstd in place of gzip."""
    out.parent.mkdir(parents=True, exist_ok=True)
    z = subprocess.Popen(["zstd", "-q", "-10", "-T0", "-f", "-o", str(out)], stdin=subprocess.PIPE)
    with gzip.open(tar_gz, "rb") as source:
        shutil.copyfileobj(source, z.stdin, 1 << 20)
    z.stdin.close()
    if z.wait() != 0:
        raise SystemExit(f"zstd failed on {tar_gz}")


def project(rule, q, job, out):
    """One qualifier; returns its provenance and each build's."""
    name = slug(q["repo"])
    screen = mq.read_record(str(need(job / "screen/screen.json", "screen record")), dict, root=str(job))
    if not screen or (screen.get("index"), screen.get("repo"), screen.get("commit"), screen.get("result")) != (
            q["index"], q["repo"], q["commit"], "screened"):
        raise SystemExit(f"{name}: the screen record is not of this qualifier at {q['commit']}")
    tree = need(job / "src/src.tar.gz", "screened tree")
    if mq.sha256_file(str(tree)) != screen.get("tree_sha256"):
        raise SystemExit(f"{name}: the archive is not the screened tree")
    recompress(tree, out / "sources" / f"{name}.tar.zst")
    home = out / "projects" / name
    copy_tree(job / "license", home, "licence file")
    for script in SCRIPTS:
        copy(BUILD_DIR / script, home / "build" / script, "build script")
    mq.write_json(str(home / "build/rule.json"), rule)
    mq.write_json(str(home / "dependencies.json"), {
        "lang": "go", "repo": q["repo"], "commit": q["commit"], "license_gate": rule["license_gate"],
        "license": screen["license"], "license_files": screen["license_files"],
        "dependency_license_record": screen["dependency_license_record"]})
    builds = {}
    for arch in rule["arches"]:
        with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
            unpack_snapshot(job / f"tree-{arch}" / "snap.tar.zst", tmp)
            for build, _, _ in mq.build_names(rule, arch):
                snap = Path(tmp) / "snap" / build
                if not snap.is_dir():
                    raise SystemExit(f"{name}: no {build} build in its snapshot")
                record = out / "builds" / build / name
                copy(snap / "build.json", record / "build.json", "build record")
                copy(snap / "postbuild.json", record / "postbuild.json", "strip record")
                meta = json.loads((record / "build.json").read_text())
                for source, kind in KINDS:
                    for binary in meta["binaries"]:
                        file = binary["file"]
                        if os.path.basename(file) != file:
                            raise SystemExit(f"{name}: unsafe binary name {file!r}")
                        copy(snap / source / file, out / kind / build / name / file, f"{build} {source}")
                builds[build] = {"compiler_version": meta["go_version"], "flags": meta["flags"]}
    prov = {"source_commit": q["commit"], "source_repo": f"https://github.com/{q['repo']}",
            "license": screen["license"]}
    return prov, builds


def manifest(out, provenance):
    """path, size, sha256, kind and provenance of every file, sorted; the uncompressed sha256."""
    entries = []
    for path in sorted(p for p in out.rglob("*") if p.is_file()):
        rel = path.relative_to(out).as_posix()
        parts = rel.split("/")
        entry = {"path": rel, "sha256": mq.sha256_file(str(path)), "size": path.stat().st_size,
                 "kind": MANIFEST_KINDS[parts[0]]}
        name = parts[1].removesuffix(".tar.zst") if parts[0] in ("sources", "projects") else parts[2]
        prov, builds = provenance[name]
        entry.update(project=name, **prov)
        if parts[0] not in ("sources", "projects"):
            entry.update(builds[parts[1]], build=parts[1])
        entries.append(entry)
    text = "".join(json.dumps(e, sort_keys=True) + "\n" for e in sorted(entries, key=lambda e: e["path"]))
    with open(out / "manifest.jsonl.gz", "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as z:
            z.write(text.encode())
    return hashlib.sha256(text.encode()).hexdigest()


def assemble(rule, chosen, artifacts, out):
    out = Path(out)
    out.mkdir(parents=True)
    provenance = {}
    for q in sorted(chosen, key=lambda q: q["index"]):
        name = slug(q["repo"])
        if name in provenance:
            raise SystemExit(f"two qualifiers are the project {name}")
        provenance[name] = project(rule, q, Path(artifacts) / str(q["index"]), out)
    if not provenance:
        raise SystemExit("no qualifier to assemble")
    return manifest(out, provenance)


def summary(path):
    """What `prepare-go` printed, without its refusal list: gigabytes on large projects, so it is
    read line by line and never parsed. `refused` is the summary's last key."""
    head = []
    with open(path) as f:
        for line in f:
            if line.startswith('  "refused": ['):
                break
            head.append(line)
        else:
            raise SystemExit(f"{path}: not a preparation summary: no refusal list")
        refused = sum(1 for entry in f if entry.startswith("    {"))
    return {**json.loads("".join(head).rstrip().rstrip(",") + "}"), "refused": refused}


def main(argv):
    if argv[:1] == ["qualifiers"] and len(argv) == 4:
        rule, cands = mq.rule_and_candidates(argv[1], argv[2])
        print(json.dumps(qualifiers(rule, cands, mq.prior_verdicts(argv[3], cands))))
    elif argv[:1] == ["assemble"] and len(argv) == 5:
        with open(argv[2]) as f:
            chosen = json.load(f)
        print(assemble(mq.load(argv[1]), chosen, argv[3], argv[4]))
    elif argv[:1] == ["summary"] and len(argv) == 2:
        print(json.dumps(summary(argv[1])))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
