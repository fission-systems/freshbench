#!/usr/bin/env python3
"""Two links per linking command, for the RE-truth rebuild of M1 (docs/re-truth.md).

ci/re_truth_rebuild.sh mounts this file over the pinned build image's /usr/local/bin/fbcc, which
every compiler name of the image resolves to (fbcc-gcc, fbcc-clang, fbcxx-*, and the
<triplet>-gcc/-cc/-clang/-g++/-c++/-clang++ symlinks build_project creates for cross builds).
The image's own wrapper is mounted read-only at /usr/local/lib/fbretruth/fbcc with a symlink per
name in NAMES beside it, and runs unchanged under the name it was called by (it reads its
compiler family from that name).

Every invocation runs the image's wrapper exactly as given: the plain link is M1's own link.
An invocation that links then runs once more, the same command with -Wl,--emit-relocs and the
output redirected to <dirname $FB_LOG>/relocs/<key of the output path> (relocs_key), without
FB_LOG/FB_IDIR so the second run logs and preprocesses nothing. Nothing is written beside the
build's own files, so the tree build_project collects is M1's. `freshbench re-truth build`
reads truth only from the relocation copy and accepts it only when its load image is the plain
link's (retruth::relocs_copy_differences).

`re_truth_fbcc.py --names` (host side) prints NAMES, the symlinks the rebuild script creates.
"""
import os
import subprocess
import sys

IMAGE_WRAPPER_DIR = "/usr/local/lib/fbretruth"
FLAG = "-Wl,--emit-relocs"
TRIPLETS = ("i686-linux-gnu", "aarch64-linux-gnu", "arm-linux-gnueabihf")
# every name the image's wrapper can be called by (build/Dockerfile, build_project.py)
NAMES = ["fbcc", "fbcc-gcc", "fbcc-clang", "fbcxx-gcc", "fbcxx-clang"] + [
    f"{t}-{n}" for t in TRIPLETS for n in ("gcc", "cc", "clang", "g++", "c++", "clang++")]
# any of these means the driver does not produce a linked file
NO_LINK = {"-c", "-S", "-E", "-M", "-MM", "-r", "-Wl,-r", "-Wl,--relocatable", "-v", "--version",
           "-dumpversion", "-dumpfullversion", "-dumpmachine", "-dumpspecs", "-###", "--fb-version",
           "--help", "-fsyntax-only"}


def is_link(args):
    """Whether a compiler-driver command line links."""
    if not args:
        return False
    return not any(a in NO_LINK or a.startswith("-print-") for a in args)


def image_wrapper(argv0):
    """The image's wrapper under the name this invocation was called by."""
    name = os.path.basename(argv0)
    if name not in NAMES:
        raise SystemExit(f"re_truth_fbcc: called as {name!r}, which is not in NAMES")
    return os.path.join(IMAGE_WRAPPER_DIR, name)


def command(argv0, args):
    """The plain command: the image's wrapper with the arguments unchanged."""
    return [sys.executable, image_wrapper(argv0)] + list(args)


def output_path(args):
    """The file the link writes: the last -o, else a.out."""
    out = "a.out"
    i = 0
    while i < len(args):
        a = args[i]
        if a == "-o" and i + 1 < len(args):
            out = args[i + 1]
            i += 1
        elif a.startswith("-o") and len(a) > 2:
            out = a[2:]
        i += 1
    return out


def relocs_key(path, cwd):
    """The name of a link output's relocation copy: its absolute path, / as __ (the key
    retruth::relocs_key computes from build.json's work_dir and rel)."""
    return os.path.normpath(os.path.join(cwd, path)).lstrip("/").replace("/", "__")


def relocs_command(argv0, args, relocs_dir, cwd):
    """The second link: same arguments, the output redirected, -Wl,--emit-relocs added."""
    target = os.path.join(relocs_dir, relocs_key(output_path(args), cwd))
    out, i, seen = [], 0, False
    while i < len(args):
        a = args[i]
        if a == "-o" and i + 1 < len(args):
            out += ["-o", target]
            seen = True
            i += 2
            continue
        if a.startswith("-o") and len(a) > 2:
            out.append("-o" + target)
            seen = True
        else:
            out.append(a)
        i += 1
    if not seen:
        out += ["-o", target]
    return [sys.executable, image_wrapper(argv0)] + out + [FLAG]


def main():
    args = sys.argv[1:]
    if args == ["--names"]:
        print("\n".join(NAMES))
        return 0
    rc = subprocess.call(command(sys.argv[0], args))
    log = os.environ.get("FB_LOG")
    if rc != 0 or not is_link(args) or not log:
        return rc
    relocs_dir = os.path.join(os.path.dirname(log), "relocs")
    os.makedirs(relocs_dir, exist_ok=True)
    env = {k: v for k, v in os.environ.items() if k not in ("FB_LOG", "FB_IDIR")}
    # a failed second link leaves no copy: the binary is refused, the build goes on
    subprocess.call(relocs_command(sys.argv[0], args, relocs_dir, os.getcwd()), env=env)
    return rc


if __name__ == "__main__":
    sys.exit(main())
