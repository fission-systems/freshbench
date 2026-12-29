#!/usr/bin/env python3
"""Fetch exactly one evaluation job's inputs from the frozen dataset.
Do not trust transient qualification artifacts (which can expire or be pilot
layouts); the corpus manifest is the authority. Static analysis only.
"""
import argparse
import gzip
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import shutil
import sys
import time

try:
    from ci import corpora
except ImportError:
    import corpora


def require(ok, message):
    if not ok:
        raise ValueError(message)


def entries_for(corpus, manifest, project, arch, build):
    require(corpora.inputs(corpus) == "dataset", "this corpus's inputs are its qualify run's artifacts")
    require(arch in corpus["arches"], "architecture not in corpus")
    require(re.fullmatch(r"[0-9a-f]{40}", corpus["revision"]), "dataset revision is not pinned")
    require(project and "/" not in project and project not in (".", ".."), "invalid project")
    builds = {f"{'' if arch == 'x86_64' else arch + '-'}{c}-{cfg}"
              for c in corpus["compilers"] for cfg in corpus["configs"]}
    if build:
        require(build in builds, "build not in corpus")
        builds = {build}
    found = {}
    with gzip.open(manifest, "rt") as f:
        for line in f:
            e = json.loads(line)
            path = PurePosixPath(e["path"])
            parts = path.parts
            require(not path.is_absolute() and ".." not in parts and str(path) == e["path"],
                    "unsafe manifest path")
            if len(parts) < 4 or parts[2] != project:
                continue
            if (parts[0] == "sources" and parts[1] == arch) or (
                parts[0] in ("truth", "binaries", "stripped") and parts[1] in builds
            ):
                require(e["path"] not in found, "duplicate manifest path")
                found[e["path"]] = e
    require({p for p in found if p.startswith("truth/") and p.endswith("/targets.json")} ==
            {f"truth/{b}/{project}/targets.json" for b in builds},
            "incomplete project/build population")
    return found


def verify(root, entries, corpus, project, arch):
    root = Path(root)
    for rel, entry in sorted(entries.items()):
        p = root / rel
        require(p.is_file() and not p.is_symlink() and p.stat().st_size == entry["size"],
                f"missing or wrong-size input: {rel}")
        with p.open("rb") as f:
            require(hashlib.file_digest(f, "sha256").hexdigest() == entry["sha256"],
                    f"input digest mismatch: {rel}")
        if rel.startswith("truth/") and rel.endswith("/targets.json"):
            unit = json.loads(p.read_text())
            # a C unit carries no `language` key (crates/freshbench/src/language.rs)
            require(unit.get("language", "c") == corpus["language"] and unit["project"] == project
                    and unit["arch"] == arch, "wrong truth identity")
            build = rel.split("/")[1]
            expected_build = f"{'' if arch == 'x86_64' else arch + '-'}{unit['compiler']}-{unit['config']}"
            require(build == expected_build, "wrong truth build")
            for binary, record in unit["binaries"].items():
                for kind, field in (("binaries", "sha256"), ("stripped", "stripped_sha256")):
                    path = f"{kind}/{build}/{project}/{binary}"
                    require(path in entries and record[field] == entries[path]["sha256"],
                            f"binary not pinned by truth and manifest: {path}")
                for func in record["functions"]:
                    path = func["source_path"]
                    require(path.startswith(f"sources/{arch}/{project}/") and path in entries,
                            f"source not pinned by manifest: {path}")
    # File list and hashes are pinned by the corpus; this digest identifies
    # the exact subset downloaded for the job.
    return entries_digest(entries)


def entries_digest(entries):
    payload = json.dumps(entries, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(payload).hexdigest()


# The Hub limits a runner's IP (429, five-minute windows; an anonymous window holds
# 500 requests for small files), and a failed download loses the job's rows. A C
# job can take more than 700 files and runners can share an address, so the waits
# together outlast six windows.
WAITS = (30, 60, 120, 240, 300, 300, 300, 300, 300)


def download(snapshot_download, sleep=time.sleep, **kwargs):
    """`snapshot_download(**kwargs)`, again after a network error (every Hub
    client error is an OSError). Files already fetched are not fetched again,
    and `verify` checks every byte either way."""
    for wait in WAITS:
        try:
            return snapshot_download(**kwargs)
        except OSError as e:
            print(f"download failed, again in {wait} s: {e}", file=sys.stderr)
            sleep(wait)
    return snapshot_download(**kwargs)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--corpus", required=True)
    p.add_argument("--project", required=True)
    p.add_argument("--arch", required=True)
    p.add_argument("--build", default="")
    p.add_argument("--out", type=Path, required=True)
    args = p.parse_args()
    c = corpora.load(args.corpus)
    entries = entries_for(c, corpora.directory(args.corpus) / "manifest.jsonl.gz",
                          args.project, args.arch, args.build)
    require(not args.out.exists(), "input destination must be new")
    from huggingface_hub import snapshot_download
    snapshot = Path(download(snapshot_download, repo_id=c["dataset"], repo_type="dataset", revision=c["revision"],
                             allow_patterns=[f"{c['subtree']}/{path}" for path in sorted(entries)]))
    for path in sorted(entries):
        target = args.out / path
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(snapshot / c["subtree"] / path, target)
    print(verify(args.out, entries, c, args.project, args.arch))


if __name__ == "__main__":
    main()
