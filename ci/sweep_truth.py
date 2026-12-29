#!/usr/bin/env python3
"""Build one verified, project/architecture-scoped truth artifact per evaluate run."""
import argparse
import json
from pathlib import Path
import subprocess

try:
    from ci import corpora, production_qualify as pq, performance_qualify as q, truth_pack
except ImportError:
    import sys
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
    from ci import corpora, production_qualify as pq, performance_qualify as q, truth_pack


def verify_project(root, corpus, project, arch, corpora_dir=corpora.CORPORA, build=""):
    """Verify job inputs; return the full project scope expected in its Pack."""
    meta, entries, truth = pq.load_parent(corpus, corpora_dir)
    q.require(arch in meta["arches"], "unregistered architecture")
    prefix = "" if arch == "x86_64" else arch + "-"
    builds = {f"{prefix}{cc}-{cfg}" for cc in meta["compilers"] for cfg in meta["configs"]}
    units = sorted(u for u in truth if u.rsplit("/", 1)[1] == project
                   and u.rsplit("/", 1)[0] in builds)
    q.require(units, "no registered project/architecture units")
    full_units = units
    if build:
        q.require(corpora.inputs(meta) == "dataset" and f"{build}/{project}" in units,
                  "unregistered dataset build")
        units = [f"{build}/{project}"]
    actual = {p.relative_to(root).as_posix() for p in root.glob("truth/*/*/targets.json")}
    q.require(actual == {truth[u] for u in units}, "prepared unit population differs from parent")
    # Check the immutable truth bytes before following any referenced path.
    def check(rel):
        p = root / rel
        q.require(p.is_file() and p.resolve().is_relative_to(root.resolve())
                  and not any(x.is_symlink() for x in [p, *p.parents] if x.is_relative_to(root))
                  and p.stat().st_size == entries[rel]["size"]
                  and q.sha(p) == entries[rel]["sha256"], f"parent hash/size mismatch: {rel}")
    for unit in units:
        check(truth[unit])
    paths = pq.expected_paths(root, meta, entries, truth, units, False)
    for rel in sorted(paths - actual):
        if not rel.startswith("projects/"):
            check(rel)
    return meta, full_units


def header_for(fb, pack):
    return q.strict_json(subprocess.check_output([str(fb), "truth", "show", str(pack)], text=True))


def check_pack(header, meta, units, pin=None):
    q.require(header["manifest_sha256"] == meta["manifest_sha256"]
              and header.get("language", "c") == meta["language"], "wrong truth pack parent/language")
    want = {tuple(u.split("/", 1)) for u in units}
    all_keys = [(p["build"], p["project"]) for p in header["packs"]]
    q.require(len(set(all_keys)) == len(all_keys), "duplicate truth pack")
    if pin:
        q.require(header["digest"] == pin["digest"] and header["complete"] is True
                  and want <= set(all_keys), "reviewed truth pack incomplete or changed")
    else:
        q.require(set(all_keys) == want, "generated pack population differs from project scope")
    return header["digest"]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("action", choices=["build", "check"])
    for name in ("corpus", "project", "arch"):
        p.add_argument("--" + name, required=True)
    for name in ("root", "pack", "fb"):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--build", default="", help="check one split job of a dataset-input corpus against a full project Pack")
    args = p.parse_args()
    q.require(not args.build or args.action == "check", "Pack build requires whole project")
    meta, units = verify_project(args.root, args.corpus, args.project, args.arch, build=args.build)
    folder = corpora.directory(args.corpus)
    manifest = folder / "manifest.jsonl.gz"
    pin = truth_pack.pin_of(folder / "truth-pack.json", meta)
    if args.action == "build":
        if pin:
            # Use the owner-reviewed immutable artifact, scoped to this job.
            import tempfile
            import shutil
            with tempfile.TemporaryDirectory(dir=args.pack.parent) as tmp:
                args.out, args.build = Path(tmp), ""
                truth_pack.fetch(args, meta, pin)
                shutil.move(str(args.out / pin["subtree"]), args.pack)
        else:
            subprocess.run([str(args.fb), "truth", "build", str(args.root), str(args.pack),
                            "--manifest", str(manifest)], check=True, stdout=subprocess.DEVNULL)
    header = header_for(args.fb, args.pack)
    digest = check_pack(header, meta, units, pin)
    # For the generated artifact verify all pack records as well as the header.
    # For the reviewed full header only selected files are present; rescore
    # validates their content, identities, scorer and input hashes itself.
    if args.action == "build" and not pin:
        subprocess.run([str(args.fb), "truth", "verify", str(args.pack), "--manifest",
                        str(manifest), "--digest", digest], check=True, stdout=subprocess.DEVNULL)
    print(digest)


if __name__ == "__main__":
    main()
