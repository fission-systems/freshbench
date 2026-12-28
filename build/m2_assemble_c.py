#!/usr/bin/env python3
"""Assemble m2-c's qualification artifacts for `freshbench prepare --rule` and `freshbench assemble`.

usage: m2_assemble_c.py qualifiers <rule> <snapshot> <qualification.jsonl>
         the corpus's projects as JSON: each popularity band's first share of qualifiers, with the
         run that holds their artifacts. Refused while the qualification needs another window.
       m2_assemble_c.py stage <rule> <qualifier.json> <artifacts-dir> <out-dir>
         <artifacts-dir>/<index>/{screen/screen.json, license/, src/src.tar.gz,
         tree-<arch>/snap.tar.zst} are that run's artifacts of one qualifier.
         Verifies the screen record and source archive digest, writes corresponding-source and
         project metadata (M2-D24) under <out-dir>/corpus/, and unpacks each arch's six builds to
         <out-dir>/builds/<slug>/<arch>/<compiler>-<config> (the layout `freshbench prepare --rule`
         reads). Rejects links and special files.
       m2_assemble_c.py manifest <corpus-dir> <qualifiers.json> <code-bytes-glob-or-dir>
         collects provenance/code-bytes.json from per-(project, arch) code-bytes.json files and
         writes a deterministic sorted manifest.jsonl.gz; prints its uncompressed sha256.

Nothing is selected here and no project file is run.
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
SCRIPTS = ("fbcc.py", "build_project.py", "fb_postbuild.py", "Dockerfile.c")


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


def stage_project(rule, q, artifacts_dir, out_dir):
    """Verify and stage one qualifier's corresponding source, license files and per-arch builds."""
    name = slug(q["repo"])
    job = Path(artifacts_dir) / str(q["index"])
    out = Path(out_dir)
    screen = mq.read_record(str(need(job / "screen/screen.json", "screen record")), dict, root=str(job))
    if not screen or (screen.get("index"), screen.get("repo"), screen.get("commit"), screen.get("result")) != (
            q["index"], q["repo"], q["commit"], "screened"):
        raise SystemExit(f"{name}: the screen record is not of this qualifier at {q['commit']}")
    tree = need(job / "src/src.tar.gz", "screened tree")
    if mq.sha256_file(str(tree)) != screen.get("tree_sha256"):
        raise SystemExit(f"{name}: the archive is not the screened tree")

    # Corresponding source (M2-D24): archive, license files, build scripts, rule & metadata.
    recompress(tree, out / "corpus" / "corresponding-source" / f"{name}.tar.zst")
    home = out / "corpus" / "projects" / name
    if (job / "license").is_dir():
        copy_tree(job / "license", home, "licence file")
    for script in SCRIPTS:
        copy(BUILD_DIR / script, home / "build" / script, "build script")
    mq.write_json(str(home / "build/rule.json"), rule)
    mq.write_json(str(home / "dependencies.json"), {
        "lang": "c", "repo": q["repo"], "commit": q["commit"], "license_gate": rule["license_gate"],
        "license": screen["license"], "license_files": screen.get("license_files", []),
        "submodules": screen.get("submodules", [])})

    # Unpack each arch's snapshot into builds/<slug>/<arch>/<compiler>-<config> for `prepare --rule`.
    for arch in rule["arches"]:
        with tempfile.TemporaryDirectory(dir=out) as tmp:
            unpack_snapshot(job / f"tree-{arch}" / "snap.tar.zst", tmp)
            for build_name, comp, cfg in mq.build_names(rule, arch):
                snap = Path(tmp) / "snap" / build_name
                if not snap.is_dir():
                    raise SystemExit(f"{name}: no {build_name} build in its {arch} snapshot")
                dest = out / "builds" / name / arch / f"{comp}-{cfg}"
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.move(str(snap), str(dest))
    return {
        "project": name,
        "repo": q["repo"],
        "commit": q["commit"],
        "license": screen["license"],
        "submodules": screen.get("submodules", []),
    }


def merge_code_bytes(code_bytes_dir, out_file):
    """Merge per-(project, arch) code-bytes.json arrays sorted by (build, project, binary)."""
    entries = []
    for p in sorted(Path(code_bytes_dir).rglob("code-bytes.json")):
        entries.extend(json.loads(p.read_text()))
    entries.sort(key=lambda e: (e["build"], e["project"], e.get("binary", "")))
    out_file = Path(out_file)
    out_file.parent.mkdir(parents=True, exist_ok=True)
    out_file.write_text(json.dumps(entries, indent=2) + "\n")
    return len(entries)


def kind_of(rel):
    top = rel.split("/")[0]
    return {
        "binaries": "binary",
        "stripped": "stripped",
        "sources": "source",
        "truth": "truth",
        "projects": "license",
        "corresponding-source": "corresponding_source",
        "provenance": "provenance",
    }[top]


def write_manifest(corpus_dir, chosen):
    """Deterministic manifest.jsonl.gz over all regular files in corpus_dir; returns uncompressed sha256."""
    root = Path(corpus_dir)
    by_slug = {slug(q["repo"]): q for q in chosen}
    entries = []
    for p in sorted(x for x in root.rglob("*") if x.is_file()):
        rel = p.relative_to(root).as_posix()
        if rel == "manifest.jsonl.gz":
            continue
        parts = rel.split("/")
        entry = {
            "path": rel,
            "sha256": mq.sha256_file(str(p)),
            "size": p.stat().st_size,
            "kind": kind_of(rel),
        }
        proj = None
        if parts[0] == "corresponding-source" and len(parts) >= 2:
            proj = parts[1].removesuffix(".tar.zst")
        elif parts[0] == "projects" and len(parts) >= 2:
            proj = parts[1]
        elif parts[0] in ("binaries", "stripped", "truth", "sources") and len(parts) >= 3:
            proj = parts[2]
        if proj and proj in by_slug:
            q = by_slug[proj]
            entry.update(project=proj, source_commit=q["commit"], source_repo=f"https://github.com/{q['repo']}")
        entries.append(entry)
    text = "".join(json.dumps(e, sort_keys=True) + "\n" for e in entries)
    with open(root / "manifest.jsonl.gz", "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as z:
            z.write(text.encode())
    return hashlib.sha256(text.encode()).hexdigest(), len(entries)


def main(argv):
    if argv[:1] == ["qualifiers"] and len(argv) == 4:
        rule, cands = mq.rule_and_candidates(argv[1], argv[2])
        print(json.dumps(qualifiers(rule, cands, mq.prior_verdicts(argv[3], cands))))
    elif argv[:1] == ["stage"] and len(argv) == 5:
        rule = mq.load(argv[1])
        q = json.loads(Path(argv[2]).read_text()) if Path(argv[2]).is_file() else json.loads(argv[2])
        print(json.dumps(stage_project(rule, q, argv[3], argv[4])))
    elif argv[:1] == ["merge-code-bytes"] and len(argv) == 3:
        print(merge_code_bytes(argv[1], argv[2]))
    elif argv[:1] == ["manifest"] and len(argv) == 3:
        chosen = json.loads(Path(argv[2]).read_text())
        digest, count = write_manifest(argv[1], chosen)
        print(json.dumps({"sha256": digest, "entries": count}))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
