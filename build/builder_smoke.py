#!/usr/bin/env python3
"""Check the C and C++ builder of an image before the image is pushed (docs/rfc-m2-corpus.md M2-D31).

usage, inside the image: python3 builder_smoke.py [build_project]

Builds tiny projects of its own with the image's builder, wrapper, compilers and autoconf on every
cross architecture: every <triplet>-<name> compiler, output, arguments and names that are not UTF-8,
and an autogen.sh that runs ./configure itself. One line per problem, exit 1 on any. Nothing built
is run by this script.
"""
import concurrent.futures
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

BUILDER = sys.argv[1] if len(sys.argv) > 1 else "build_project"
TRIPLETS = {"i686": "i686-linux-gnu", "aarch64": "aarch64-linux-gnu", "armv7": "arm-linux-gnueabihf"}
DWARFDUMP = "/opt/llvm/bin/llvm-dwarfdump"

NAMES_CONFIGURE = """#!/bin/sh
set -e
host=
for a in "$@"; do case $a in --host=*) host=${a#--host=} ;; esac; done
for n in gcc cc clang; do
  echo 'int main(void){return 0;}' > "c-$n.c"
  "$host-$n" "c-$n.c" -o "p-$n"
done
for n in g++ c++ clang++; do
  printf '#include <string>\\nint main(){std::string s("x");return (int)s.size()-1;}\\n' > "x-$n.cpp"
  "$host-$n" "x-$n.cpp" -o "p-$n"
done
echo 'all:' > Makefile
"""

# a byte that is not UTF-8 in: what the build prints, a compiler argument, a source file name, a
# binary name and a section name (added by objcopy: clang refuses one in the source)
BYTES_C = b"int main(void){return 0;}\n"
BYTES_MAKEFILE = (b"all:\n"
                  b"\t@printf 'J\\366rg\\n'; printf 'J\\366rg\\n' >&2\n"
                  b"\t$(CC) -DAUTHOR='\"J\xf6rg\"' main.c \"$$(printf 'n\\366.c')\" -o \"$$(printf 'pr\\366g')\"\n"
                  b"\t/opt/llvm/bin/llvm-objcopy --add-section \"$$(printf 's\\377')=main.c\" \"$$(printf 'pr\\366g')\"\n")

CONFIGURE_AC = """AC_INIT([p],[1])
AC_CANONICAL_HOST
AM_INIT_AUTOMAKE([foreign])
AC_PROG_CC
AS_IF([test -z "$host_alias"], [AC_MSG_ERROR([not told the target])])
AC_CONFIG_FILES([Makefile])
AC_OUTPUT
"""
AUTOGEN = """#!/bin/sh
autoreconf -fi && ./configure "$@"
"""


def write(src, files):
    src.mkdir(parents=True)
    for name, data in files.items():
        p = os.path.join(os.fsencode(src), name if isinstance(name, bytes) else name.encode())
        with open(p, "wb") as f:
            f.write(data if isinstance(data, bytes) else data.encode())
        os.chmod(p, 0o755)


def build(t, label, files, fam, arch):
    """(build.json or None, out dir): one build by the image's builder."""
    src, out = t / label / "src", t / label / "out"
    write(src, files)
    env = dict(os.environ, FB_PROJECT_WORK_ROOT=str(t / label / "work"))
    p = subprocess.run([BUILDER, str(src), fam, "O0", str(out), arch], env=env, capture_output=True, timeout=600)
    try:
        return json.loads((out / "build.json").read_bytes().decode("utf-8")), out
    except (OSError, ValueError) as e:
        sys.stderr.write(p.stderr.decode(errors="replace")[-3000:])
        print(f"{label}: no readable build.json (exit {p.returncode}): {e}")
        return None, out


def why(bj):
    return "; ".join(f"{s.get('cmd')} rc={s.get('rc')}: {(s.get('tail') or '')[-600:]}"
                     for s in bj["steps"] if s.get("rc") and not s.get("superseded"))


def units(binary):
    """{source name: (producer, language)} of the binary's compile units."""
    text = subprocess.run([DWARFDUMP, "--debug-info", "--recurse-depth=0", str(binary)], capture_output=True,
                          encoding="utf-8", errors="replace", check=True, timeout=120).stdout
    out = {}
    for unit in text.split("DW_TAG_compile_unit")[1:]:
        at = {}
        for line in unit.splitlines():
            key, _, value = line.strip().partition("\t")
            if key.startswith("DW_AT_"):
                at.setdefault(key, value.strip("()").strip('"'))
        out[os.path.basename(at.get("DW_AT_name", ""))] = (at.get("DW_AT_producer", ""), at.get("DW_AT_language", ""))
    return out


def names(t, fam, arch):
    bj, out = build(t, f"names-{fam}-{arch}", {"configure": NAMES_CONFIGURE}, fam, arch)
    if bj is None:
        return 1
    if not bj["success"]:
        print(f"names {fam} {arch}: {why(bj)}")
        return 1
    bad = 0
    for name in ("gcc", "cc", "clang", "g++", "c++", "clang++"):
        cxx = name.endswith("++")
        source = f"x-{name}.cpp" if cxx else f"c-{name}.c"
        producer, language = units(out / "bin" / f"p-{name}").get(source, ("", ""))
        if fam == "gcc":
            family = producer.startswith("GNU C++" if cxx else "GNU C1")
        else:
            family = producer.startswith("clang version ")
        if not family or ("C_plus_plus" in language) != cxx:
            print(f"names {fam} {arch}: {TRIPLETS[arch]}-{name} compiled {source} as {language!r} by {producer[:60]!r}")
            bad += 1
    return bad


def other_bytes(t, fam, arch):
    label = f"bytes-{fam}-{arch}"
    bj, out = build(t, label, {"Makefile": BYTES_MAKEFILE, "main.c": BYTES_C, b"n\xf6.c": b"int n(void){return 1;}\n"},
                    fam, arch)
    if bj is None:
        return 1
    if not bj["success"] or len(bj["binaries"]) != 1:
        print(f"{label}: success={bj['success']} binaries={len(bj['binaries'])}: {why(bj)}")
        return 1
    try:
        lines = [json.loads(l) for l in (out / "tu_log.jsonl").read_bytes().decode("utf-8").splitlines()]
        for s in [bj["binaries"][0]["file"], bj["binaries"][0]["rel"],
                  *(x for l in lines for x in (l["cwd"], l["src"], l["i"], *l["args"]))]:
            s.encode("utf-8")  # no lone surrogate
    except ValueError as e:
        print(f"{label}: a record is not UTF-8: {e}")
        return 1
    if len(lines) != 2 or not all(os.path.isfile(l["i"]) for l in lines):
        print(f"{label}: {len(lines)} translation units recorded, 2 compiled")
        return 1
    p = subprocess.run(["fb_postbuild", str(out)], capture_output=True, encoding="utf-8", errors="replace",
                       timeout=300)
    try:
        post = json.loads((out / "postbuild.json").read_text())
    except (OSError, ValueError):
        print(f"{label}: fb_postbuild wrote no record: {p.stderr[-600:]}")
        return 1
    problems = [x for e in post for x in (e.get("problems") or [e.get("error")]) if x]
    if problems:
        print(f"{label}: strip: {problems}")
        return 1
    return 0


def autogen(t, fam, arch):
    label = f"autogen-{fam}-{arch}"
    files = {"configure.ac": CONFIGURE_AC, "autogen.sh": AUTOGEN,
             "Makefile.am": "bin_PROGRAMS = p\np_SOURCES = p.c\n", "p.c": "int main(void){return 0;}\n"}
    bj, _ = build(t, label, files, fam, arch)
    if bj is None:
        return 1
    if not bj["success"] or [b["file"] for b in bj["binaries"]] != ["p"]:
        print(f"{label}: success={bj['success']} binaries={[b['file'] for b in bj['binaries']]}: {why(bj)}")
        return 1
    if not bj["steps"][0].get("superseded"):
        print(f"{label}: the first autogen.sh did not fail, so the retry was not exercised")
        return 1
    return 0


def main():
    jobs = [(check, fam, arch) for check in (names, other_bytes, autogen) for fam in ("gcc", "clang")
            for arch in TRIPLETS]
    # each build is its own tree; a build itself runs make -j4
    with tempfile.TemporaryDirectory() as d, concurrent.futures.ThreadPoolExecutor(4) as pool:
        bad = sum(pool.map(lambda j: j[0](Path(d), j[1], j[2]), jobs))
    print(f"builder smoke: {bad} problem(s) in {len(jobs)} builds")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
