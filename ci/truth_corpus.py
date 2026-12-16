"""Read-only truth input and artifact checks for a committed corpus."""
import json
import re
import sys
from pathlib import Path

try:
    from ci import corpora
except ImportError:
    import corpora


def metadata(corpus, revision="", pins=corpora.CORPORA):
    meta = corpora.load(corpus, pins)
    if not re.fullmatch(r"[0-9a-f]{40}", meta["revision"]):
        raise ValueError("corpus revision must be a full commit SHA")
    if revision and revision != meta["revision"]:
        raise ValueError("requested revision differs from the committed corpus pin")
    # These inputs also enter HF glob patterns and local paths.
    if not re.fullmatch(r"[A-Za-z0-9_-]+/[A-Za-z0-9_.-]+", meta["dataset"]):
        raise ValueError("invalid dataset repository")
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", meta["subtree"]):
        raise ValueError("invalid dataset subtree")
    return meta


def fetch(meta, destination, download):
    subtree = meta["subtree"]
    download(repo_id=meta["dataset"], repo_type="dataset",
             revision=meta["revision"], local_dir=destination,
             allow_patterns=[f"{subtree}/{kind}/**"
                             for kind in ("truth", "sources", "binaries")])


def check_header(meta, header):
    required = {"manifest_sha256": meta["manifest_sha256"],
                "complete": True, "targets": meta["targets"]}
    for field, expected in required.items():
        if header.get(field) != expected or type(header.get(field)) is not type(expected):
            raise ValueError(f"truth header {field} does not match corpus metadata")
    if header.get("language", "c") != meta["language"]:
        raise ValueError("truth header language does not match corpus")
    packs = header.get("packs")
    if not isinstance(packs, list) or len(packs) != meta["truth_files"]:
        raise ValueError("truth pack count does not match corpus")


def main(args):
    if len(args) == 4 and args[0] == "fetch":
        meta = metadata(args[1], args[2])
        from huggingface_hub import snapshot_download
        fetch(meta, args[3], snapshot_download)
    elif len(args) == 3 and args[0] == "check":
        check_header(metadata(args[1]), json.loads(Path(args[2]).read_text()))
    else:
        raise ValueError("usage: truth_corpus.py fetch CORPUS REVISION_OR_EMPTY DEST | check CORPUS HEADER")


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (ValueError, OSError) as err:
        sys.exit(f"error: {err}")
