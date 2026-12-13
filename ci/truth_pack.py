#!/usr/bin/env python3
"""Resolve a reviewed immutable corpus truth-pack pin and download only job packs."""
import argparse
import json
import re
import subprocess
from pathlib import Path

try:
    from ci import corpora
except ImportError:
    import corpora

HEX = re.compile(r"[0-9a-f]{64}")
REV = re.compile(r"[0-9a-f]{40}")
COMPONENT = re.compile(r"[A-Za-z0-9][A-Za-z0-9_.+-]*")


def pin_of(path, corpus):
    if not path.exists():
        return None
    pin = json.loads(path.read_text())
    if not isinstance(pin, dict) or set(pin) != {"revision", "subtree", "digest", "manifest_sha256"}:
        raise ValueError("invalid truth pack pin schema")
    if (not isinstance(pin["revision"], str) or not REV.fullmatch(pin["revision"])
            or not isinstance(pin["subtree"], str)
            or not COMPONENT.fullmatch(pin["subtree"])
            or not isinstance(pin["digest"], str) or not HEX.fullmatch(pin["digest"])
            or pin["manifest_sha256"] != corpus["manifest_sha256"]):
        raise ValueError("invalid or stale truth pack pin")
    return pin


def wanted_packs(header, pin, corpus, project, arch, build):
    if (header.get("digest") != pin["digest"]
            or header.get("manifest_sha256") != corpus["manifest_sha256"]
            or header.get("language", "c") != corpus["language"]
            or header.get("complete") is not True):
        raise ValueError("truth pack header differs from the reviewed complete corpus pin")
    if arch not in corpus["arches"] or not COMPONENT.fullmatch(project):
        raise ValueError("invalid job project or architecture")
    prefix = "" if arch == "x86_64" else arch + "-"
    builds = {f"{prefix}{cc}-{cfg}" for cc in corpus["compilers"] for cfg in corpus["configs"]}
    if build:
        if build not in builds:
            raise ValueError("build does not belong to the job architecture")
        builds = {build}
    selected = {}
    for pack in header["packs"]:
        b, p = pack["build"], pack["project"]
        if p != project or b not in builds:
            continue
        filename = f"packs/{b}/{project}.jsonl.gz"
        if pack["path"] != filename or b in selected:
            raise ValueError("unexpected or duplicate truth pack path")
        selected[b] = filename
    if not selected:
        raise ValueError("no truth pack for the job")
    return sorted(selected.values())


def fetch(args, corpus, pin):
    from huggingface_hub import hf_hub_download, snapshot_download

    folder = args.out / pin["subtree"]
    kwargs = dict(repo_id=corpus["dataset"], repo_type="dataset",
                  revision=pin["revision"], local_dir=args.out)
    hf_hub_download(filename=f"{pin['subtree']}/TRUTH.json", **kwargs)
    # Rust checks the canonical header digest before any pack path is used.
    header = json.loads(subprocess.check_output(
        [str(args.fb), "truth", "show", str(folder)], text=True))
    paths = wanted_packs(header, pin, corpus, args.project, args.arch, args.build)
    snapshot_download(allow_patterns=[f"{pin['subtree']}/{p}" for p in paths], **kwargs)
    # Store::open_for_targets verifies the pin and each pack's content and
    # record ids; Store::check_inputs checks binaries and source hashes.
    return ["--truth", str(folder), "--truth-digest", pin["digest"]]


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--corpus", required=True)
    ap.add_argument("--project", required=True)
    ap.add_argument("--arch", required=True)
    ap.add_argument("--build", default="")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--fb", type=Path, required=True)
    args = ap.parse_args()
    folder = corpora.directory(args.corpus)
    # No pin means unchanged scoring and no network dependency.
    if not (folder / "truth-pack.json").exists():
        return
    corpus = corpora.load(args.corpus)
    pin = pin_of(folder / "truth-pack.json", corpus)
    for arg in fetch(args, corpus, pin):
        print(arg)


if __name__ == "__main__":
    main()
