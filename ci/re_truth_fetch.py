#!/usr/bin/env python3
"""Fetch the M1 files one RE-truth rebuild job reads, and check each against the manifest.

usage: re_truth_fetch.py <manifest.jsonl.gz> <revision> <project> <arch> <dest>

Writes <dest>/binaries/<build>/<project>/<binary> and <dest>/stripped/... for every binary the
manifest lists under the project and architecture, downloaded from the dataset at the pinned
revision (read only, no token, standard library only) and refused unless its sha256 is the
manifest's. Nothing fetched is executed.
"""
import gzip
import hashlib
import json
import os
import sys
import time
import urllib.request

DATASET = "sjkim1127/freshbench-v2"
SUBTREE = "m1"


def wanted(manifest_lines, project, arch):
    """(path, sha256) of every unstripped and stripped binary of the project on arch."""
    out = []
    for line in manifest_lines:
        if not line.strip():
            continue
        e = json.loads(line)
        if e.get("project") != project or e.get("arch") != arch:
            continue
        path = e["path"]
        parts = path.split("/")
        # <top>/<build>/<project>/<binary>, nothing that leaves <dest> (an absolute path has an
        # empty first part)
        if (len(parts) != 4 or "\\" in path
                or any(p in ("", ".", "..") for p in parts) or parts[2] != project):
            continue
        if (parts[0], e.get("kind")) in (("binaries", "binary"), ("stripped", "stripped")):
            out.append((path, e["sha256"]))
    return sorted(out)


def url(revision, path):
    return f"https://huggingface.co/datasets/{DATASET}/resolve/{revision}/{SUBTREE}/{path}"


def fetch(revision, path, sha256, dest, tries=5):
    target = os.path.join(dest, path)
    if os.path.isfile(target):
        with open(target, "rb") as f:
            if hashlib.sha256(f.read()).hexdigest() == sha256:
                return
    os.makedirs(os.path.dirname(target), exist_ok=True)
    for attempt in range(tries):
        try:
            with urllib.request.urlopen(url(revision, path), timeout=120) as r:
                data = r.read()
            break
        except OSError:
            if attempt == tries - 1:
                raise
            time.sleep(15 * (attempt + 1))
    got = hashlib.sha256(data).hexdigest()
    if got != sha256:
        raise SystemExit(f"{path}: sha256 {got}, the manifest says {sha256}")
    with open(target, "wb") as f:
        f.write(data)


def main(argv):
    manifest, revision, project, arch, dest = argv[1:6]
    with gzip.open(manifest, "rt") as f:
        files = wanted(f, project, arch)
    if not files:
        raise SystemExit(f"the manifest lists no binary of {project} on {arch}")
    for path, sha in files:
        fetch(revision, path, sha, dest)
    print(f"{len(files)} files of {project} on {arch} fetched and checked")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
