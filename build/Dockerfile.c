# FreshBench build image of the m2-c corpus (docs/rfc-m2-corpus.md 6.1; selection/m2-c/rule.json).
#
# The pinned M1 cross image (BASE: the same digest as BUILD_IMAGE_CROSS, so the same GCC 16.2.0 and
# Clang 23.1.6 for x86_64, i686, aarch64 and armv7, the same glibc, sysroots and llvm-strip, and the
# same compilers that built M1) with three of this repository's scripts:
#
# * fbcc.py replaces /usr/local/bin/fbcc (fbcc-* and fbcxx-* are links to it). FB_C_RELOC_TRUTH=1,
#   set below, gives C -ffunction-sections and -Wl,--emit-relocs (M2-D9 a, the flags C++ gets);
#   everything else on the C path is M1's. `fbcc-<cc> --fb-version` ends in `c_reloc_truth=1`, so
#   every build.json records the switch.
# * build_project.py replaces /usr/local/bin/build_project, M1's builder: the same steps and flags,
#   and FB_STEP_TIMEOUT, so a command is cut by the rule's build budget and not after 1,500 s
#   (M2-D29).
# * fb_postbuild.py, the strip and its verification qualify-m2-c runs (build/m2_qualify.py); it reads
#   ELF32 (i686, armv7) as well as ELF64.
#
# No toolchain is added or changed. Nothing this file adds runs a built binary. A project's own
# build in this image does run what its build system runs (configure tests, CMake try_run checks,
# code generators, and in a native x86-64 build the test programs configure compiles), inside the
# container and offline; nothing built is run outside the container. Built and pushed by
# .github/workflows/image-c.yml; pinned by digest as BUILD_IMAGE_M2C in ci/pins.env.
ARG BASE=ghcr.io/fission-systems/freshbench-build-cross@sha256:83f041f7a522f4012b7fe756a22c26000a424791a29ebac9dcf0af3df3ec3407
FROM ${BASE}
COPY fbcc.py /usr/local/bin/fbcc
COPY build_project.py /usr/local/bin/build_project
COPY fb_postbuild.py /usr/local/bin/
RUN chmod +x /usr/local/bin/fbcc /usr/local/bin/build_project /usr/local/bin/fb_postbuild.py \
    && ln -sf fb_postbuild.py /usr/local/bin/fb_postbuild
ENV FB_C_RELOC_TRUTH=1
