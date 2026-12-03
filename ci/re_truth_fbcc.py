#!/usr/bin/env python3
"""Link-time --emit-relocs for the RE-truth rebuild of M1 (docs/re-truth.md).

ci/re_truth_rebuild.sh mounts this file over the pinned build image's /usr/local/bin/fbcc
(the fbcc-gcc, fbcc-clang, fbcxx-* names are symlinks to it) and the image's own wrapper,
unchanged, at /usr/local/lib/fbretruth/fbcc with the same symlink names beside it. Every
invocation is handed to the image's wrapper under the name it was called by; one that links
gets -Wl,--emit-relocs appended to its arguments. A compile, preprocess, partial link or
version query is passed through byte for byte, so the objects are M1's.
"""
import os
import sys

IMAGE_WRAPPER_DIR = "/usr/local/lib/fbretruth"
FLAG = "-Wl,--emit-relocs"
# any of these means the driver does not produce a linked file
NO_LINK = {"-c", "-S", "-E", "-M", "-MM", "-r", "-Wl,-r", "-Wl,--relocatable", "-v", "--version",
           "-dumpversion", "-dumpfullversion", "-dumpmachine", "-dumpspecs", "-###", "--fb-version",
           "--help", "-fsyntax-only"}


def is_link(args):
    """Whether a compiler-driver command line links."""
    if not args:
        return False
    return not any(a in NO_LINK or a.startswith("-print-") for a in args)


def command(argv0, args):
    """The image wrapper's command line for this invocation."""
    name = os.path.basename(argv0)
    extra = [FLAG] if is_link(args) and FLAG not in args else []
    return [sys.executable, os.path.join(IMAGE_WRAPPER_DIR, name)] + list(args) + extra


def main():
    cmd = command(sys.argv[0], sys.argv[1:])
    os.execv(cmd[0], cmd)


if __name__ == "__main__":
    main()
