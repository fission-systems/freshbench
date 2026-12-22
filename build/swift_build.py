#!/usr/bin/env python3
"""The in-image build step of the proposed Swift corpus (docs/rfc-m2-swift.md, section 4; build image
build/Dockerfile.swift). Runs inside the confined container of build/m2_swift.py, offline.

usage: swift_build manifest <tree> <out>
       swift_build build <tree> <out> <executables> -- <swift build arguments>

<tree> is the screened tree, read-only: <tree>/src is the package at its pin, <tree>/deps.json lists
the dependencies the screen fetched (`[{"identity", "location", "dir"}]`) and <tree>/deps/<dir> holds
each one, a git checkout at the revision Package.resolved pins. The package is copied to /work/pkg
(a fixed path, so DWARF names the same source paths on every architecture and in every run) and
every dependency location is mirrored to its local checkout (`swift package config set-mirror`), so
SwiftPM never reaches the network.

manifest: `swift package dump-package` and `swift package tools-version`. Writes <out>/package.json
          (the manifest as SwiftPM reads it) and <out>/manifest.json.
build:    `swift build <arguments>` exactly as given (the runner takes them from rule.json), then
          copies each of <executables> (comma-separated; the root package's executable products and
          targets) found in the bin directory to <out>/bin/. Writes <out>/build.json:
          {"success", "binaries": [{"file"}], "not_built": [...], "bin_path", "swift_version"}.
The build log is this program's standard output, which the runner writes outside every mount.
"""
import json, os, shutil, stat, subprocess, sys

PKG = "/work/pkg"


def swift_version():
    p = subprocess.run(["swift", "--version"], capture_output=True, text=True)
    return (p.stdout or p.stderr).strip().splitlines()[0] if (p.stdout or p.stderr).strip() else None


def write(path, obj):
    with open(path, "w") as f:
        json.dump(obj, f, indent=1, sort_keys=True)
        f.write("\n")


def prepare(tree):
    """Copy the package to PKG and mirror every dependency to its local checkout."""
    shutil.rmtree(PKG, ignore_errors=True)
    shutil.copytree(os.path.join(tree, "src"), PKG, symlinks=True)
    deps_json = os.path.join(tree, "deps.json")
    deps = []
    if os.path.isfile(deps_json):
        with open(deps_json) as f:
            deps = json.load(f)
    for d in deps:
        mirror = os.path.join(tree, "deps", d["dir"])
        for original in spellings(d["location"]):
            r = subprocess.run(["swift", "package", "--package-path", PKG, "config", "set-mirror",
                                "--original", original, "--mirror", mirror], text=True)
            if r.returncode:
                raise SystemExit(f"set-mirror {original}: exit {r.returncode}")
    return deps


def spellings(location):
    """The spellings of one repository URL a manifest in the graph may use: SwiftPM matches a
    mirror by the exact string, so a dependency that names `.../x` while Package.resolved pins
    `.../x.git` would otherwise not be mirrored (measured with 6.4.4: "dependencies were added")."""
    base = location[:-4] if location.endswith(".git") else location
    return sorted({location, base, base + ".git", base.lower(), base.lower() + ".git"})


def manifest(tree, out):
    prepare(tree)
    rec = {"swift_version": swift_version()}
    tv = subprocess.run(["swift", "package", "--package-path", PKG, "tools-version"],
                        capture_output=True, text=True)
    rec["tools_version"] = tv.stdout.strip() if tv.returncode == 0 else None
    sys.stdout.write(tv.stderr)
    p = subprocess.run(["swift", "package", "--package-path", PKG, "dump-package"],
                       capture_output=True, text=True)
    sys.stdout.write(p.stderr)
    rec["dump_package_exit"] = p.returncode
    if p.returncode == 0:
        try:
            pkg = json.loads(p.stdout)
        except ValueError:
            pkg = None
        if isinstance(pkg, dict):
            write(os.path.join(out, "package.json"), pkg)
    rec["ok"] = os.path.isfile(os.path.join(out, "package.json"))
    write(os.path.join(out, "manifest.json"), rec)
    return 0 if rec["ok"] else 1


def build(tree, out, names, args):
    prepare(tree)
    rec = {"success": False, "binaries": [], "not_built": [], "swift_version": swift_version(),
           "args": args}
    sys.stdout.flush()
    p = subprocess.run(["swift", "build", "--package-path", PKG, *args])
    rec["exit"] = p.returncode
    if p.returncode == 0:
        q = subprocess.run(["swift", "build", "--package-path", PKG, *args, "--show-bin-path"],
                           capture_output=True, text=True)
        bin_path = q.stdout.strip().splitlines()[-1] if q.returncode == 0 and q.stdout.strip() else None
        rec["bin_path"] = bin_path
        if bin_path:
            os.makedirs(os.path.join(out, "bin"), exist_ok=True)
            for n in names:
                src = os.path.join(bin_path, n)
                try:
                    st = os.lstat(src)
                except OSError:
                    rec["not_built"].append(n)
                    continue
                if not stat.S_ISREG(st.st_mode):
                    rec["not_built"].append(n)
                    continue
                shutil.copyfile(src, os.path.join(out, "bin", n), follow_symlinks=False)
                rec["binaries"].append({"file": n})
            rec["success"] = True
    write(os.path.join(out, "build.json"), rec)
    return 0 if rec["success"] else 1


def main(argv):
    if len(argv) >= 3 and argv[0] == "manifest":
        return manifest(argv[1], argv[2])
    if len(argv) >= 5 and argv[0] == "build" and argv[4] == "--":
        names = [n for n in argv[3].split(",") if n]
        return build(argv[1], argv[2], names, argv[5:])
    raise SystemExit(__doc__)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
