#!/usr/bin/env python3
"""Assemble m2-cpp-r2's raw corpus from its finished qualification artifacts, for
`freshbench pilot prepare --rule`.

usage: m2_assemble_cpp_r2.py qualifiers <rule> <snapshot> <qualification.jsonl>
         the corpus's projects as JSON: each popularity band's first share of qualifiers, with the
         run that holds their artifacts. Refused while the qualification needs another window.
       m2_assemble_cpp_r2.py assemble <rule> <qualifiers.json> <artifacts-dir> <out-dir>
         <artifacts-dir>/<index>/{screen/screen.json, license/, src/src.tar.gz,
         tree-<arch>/snap.tar.zst} are that run's artifacts of each qualifier. Writes the raw
         layout expected by `freshbench pilot prepare` and its manifest to <out-dir>, and prints
         the sha256 of the uncompressed raw manifest (the pin).
       m2_assemble_cpp_r2.py provenance <raw-dir>
         reads <raw-dir>/manifest.jsonl.gz and prints the `--provenance` JSON for
         `freshbench manifest build` on the prepared corpus.

Nothing is selected here and no project file is run. `projects/<project>/` holds the licence files,
the dependency record and the build scripts; with `sources/<project>.tar.zst` (copied to
`corresponding-source/` in the prepared corpus), that is the corresponding source (M2-D24).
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
SCRIPTS = ("fbcc.py", "build_project.py", "fb_postbuild.py", "Dockerfile.lang")
KINDS = (("bin", "binaries"), ("stripped", "stripped"))
MANIFEST_KINDS = {
    "binaries": "binary",
    "stripped": "stripped",
    "preprocessed": "preprocessed",
    "sources": "source_archive",
    "projects": "license",
    "builds": "build_record",
}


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


def pack_dir_zst(src_dir, out):
    """Pack a regular directory tree (such as `i/` preprocessed TUs) as `.tar.zst`."""
    out.parent.mkdir(parents=True, exist_ok=True)
    z = subprocess.Popen(["zstd", "-q", "-10", "-T0", "-f", "-o", str(out)], stdin=subprocess.PIPE)
    with tarfile.open(fileobj=z.stdin, mode="w|") as t:
        for root, dirs, files in os.walk(src_dir, followlinks=False):
            dirs.sort()
            for name in sorted(files) + [d for d in dirs if os.path.islink(os.path.join(root, d))]:
                p = Path(root) / name
                need(p, "preprocessed file")
                rel = p.relative_to(src_dir).as_posix()
                t.add(str(p), arcname=rel, recursive=False)
    z.stdin.close()
    if z.wait() != 0:
        raise SystemExit(f"zstd failed on {src_dir}")


def project(rule, q, job, out):
    """One qualifier; returns (project_provenance, builds_provenance)."""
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
    if (job / "license").is_dir():
        copy_tree(job / "license", home, "licence file")
    for script in SCRIPTS:
        copy(BUILD_DIR / script, home / "build" / script, "build script")
    mq.write_json(str(home / "build/rule.json"), rule)
    mq.write_json(str(home / "dependencies.json"), {
        "lang": "cpp",
        "repo": q["repo"],
        "commit": q["commit"],
        "license_gate": rule["license_gate"],
        "license": screen["license"],
        "license_files": screen.get("license_files", []),
        "submodules": screen.get("submodules", []),
    })
    builds = {}
    for arch in rule["arches"]:
        with tempfile.TemporaryDirectory(dir=out.parent) as tmp:
            unpack_snapshot(job / f"tree-{arch}" / "snap.tar.zst", tmp)
            for build, _, _ in mq.build_names(rule, arch):
                snap = Path(tmp) / "snap" / build
                if not snap.is_dir():
                    raise SystemExit(f"{name}: no {build} build in its {arch} snapshot")
                record = out / "builds" / build / name
                copy(snap / "build.json", record / "build.json", "build record")
                copy(snap / "tu_log.jsonl", record / "tu_log.jsonl", "TU log")
                copy(snap / "postbuild.json", record / "postbuild.json", "strip record")
                ii = snap / "i"
                if not ii.is_dir():
                    raise SystemExit(f"{name}: no preprocessed i/ dir in {build}")
                pack_dir_zst(ii, out / "preprocessed" / build / f"{name}.tar.zst")
                meta = json.loads((record / "build.json").read_text())
                for source, kind in KINDS:
                    for binary in meta["binaries"]:
                        file = binary["file"]
                        if os.path.basename(file) != file or file in ("", ".", ".."):
                            raise SystemExit(f"{name}: unsafe binary name {file!r}")
                        copy(snap / source / file, out / kind / build / name / file, f"{build} {source}")
                cc_ver = meta.get("cc_fb_version") or meta.get("cc_version", "")
                builds[build] = {"compiler_version": cc_ver, "flags": meta.get("flags", "")}
    prov = {
        "source_commit": q["commit"],
        "source_repo": f"https://github.com/{q['repo']}",
        "license": screen["license"],
    }
    return prov, builds


def manifest(out, provenance):
    """path, size, sha256, kind and provenance of every file, sorted; returns uncompressed sha256."""
    entries = []
    for path in sorted(p for p in out.rglob("*") if p.is_file()):
        rel = path.relative_to(out).as_posix()
        parts = rel.split("/")
        entry = {
            "path": rel,
            "sha256": mq.sha256_file(str(path)),
            "size": path.stat().st_size,
            "kind": MANIFEST_KINDS[parts[0]],
        }
        name = parts[1].removesuffix(".tar.zst") if parts[0] in ("sources", "projects") else (
            parts[2].removesuffix(".tar.zst") if parts[0] == "preprocessed" else parts[2]
        )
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


def provenance_from_manifest(raw_dir):
    """Build the `--provenance` JSON for `freshbench manifest build` from `<raw-dir>/manifest.jsonl.gz`."""
    projects, builds = {}, {}
    with gzip.open(Path(raw_dir) / "manifest.jsonl.gz", "rt") as f:
        for line in f:
            e = json.loads(line)
            p = e["project"]
            projects.setdefault(p, {
                "source_commit": e["source_commit"],
                "source_repo": e["source_repo"],
                "license": e["license"],
            })
            if "build" in e:
                builds.setdefault(f"{p}|{e['build']}", {
                    "compiler_version": e.get("compiler_version", ""),
                    "flags": e.get("flags", ""),
                })
    return {"projects": projects, "builds": builds}


def main(argv):
    if argv[:1] == ["qualifiers"] and len(argv) == 4:
        rule, cands = mq.rule_and_candidates(argv[1], argv[2])
        print(json.dumps(qualifiers(rule, cands, mq.prior_verdicts(argv[3], cands))))
    elif argv[:1] == ["assemble"] and len(argv) == 5:
        with open(argv[2]) as f:
            chosen = json.load(f)
        print(assemble(mq.load(argv[1]), chosen, argv[3], argv[4]))
    elif argv[:1] == ["provenance"] and len(argv) == 2:
        print(json.dumps(provenance_from_manifest(argv[1]), sort_keys=True))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
