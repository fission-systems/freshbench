# FreshBench build image of the proposed Swift corpus `m2-swift` (docs/rfc-m2-swift.md, section 3).
#
# The official Swift image, pinned by its index digest (selection/m2-swift/rule.json, `toolchain`):
# swift:6.4.4-noble, docker-library/official-images `library/swift` at GitCommit
# 0a868d6d7fe17a6d7b4fcd64c1f2425fee3edc98, built from swiftlang/swift-docker
# 6.4/ubuntu/24.04/Dockerfile, which downloads swift-6.4.4-RELEASE-ubuntu24.04[-aarch64].tar.gz from
# download.swift.org and verifies its GPG signature (key 52BB7E3DE28A71BE22EC05FFEF80A866B47A981F)
# before unpacking. Swift 6.4.4 (2026-12-14) is the newest stable release in
# https://www.swift.org/api/v1/install/releases.json on 2026-12-21. The index covers linux/amd64
# and linux/arm64; image-swift.yml builds this file natively on each (no emulation, no cross SDK),
# so each architecture gets its own image digest.
#
# Added on top, nothing else changed:
# * python3 (minimal) and pyelftools from the Ubuntu noble archive, each pinned by version. Ubuntu
#   keeps only the newest version of a package in -updates/-security, so a superseded pin makes the
#   image build fail; it never silently installs another version. The installed versions are
#   printed by image-swift.yml. (snapshot.ubuntu.com has no ports archive, so arm64 cannot be
#   pinned by snapshot timestamp; versions are the same on both architectures.)
# * /opt/llvm/bin/llvm-strip: the toolchain's own llvm-objcopy under its strip name (LLVM's
#   objcopy acts as strip when called so), the path build/fb_postbuild.py runs.
# * swift_build (build/swift_build.py): evaluates the manifest and builds one configuration with
#   the flags the runner passes from rule.json; swift_analyze (build/swift_analyze.py): DWARF,
#   relocation and linkage measurements of the built binaries; fb_postbuild (build/fb_postbuild.py):
#   strip and its verification, unchanged.
# Nothing this file adds runs a built binary. A project's own build does run what SwiftPM runs:
# the manifest (Package.swift is a Swift program) and build-tool plugins, inside the container
# and offline; nothing built is run outside the container.
ARG BASE=swift:6.4.4-noble@sha256:bebbd782deedca01bba833c13bc9c59fdedfe021d6ef297d257e2ea316998a64
FROM ${BASE}
ARG PY_VER=3.12.3-0ubuntu2.1
ARG PY312_VER=3.12.3-1ubuntu0.19
ARG PYELFTOOLS_VER=0.30-1
RUN export DEBIAN_FRONTEND=noninteractive \
    && apt-get -o Acquire::Retries=5 -q update \
    && apt-get -o Acquire::Retries=5 -q install -y --no-install-recommends \
         "python3-minimal=${PY_VER}" "python3=${PY_VER}" "libpython3-stdlib=${PY_VER}" \
         "python3.12-minimal=${PY312_VER}" "python3.12=${PY312_VER}" \
         "libpython3.12-minimal=${PY312_VER}" "libpython3.12-stdlib=${PY312_VER}" \
         "libpython3.12t64=${PY312_VER}" "libpython3.12-dev=${PY312_VER}" \
         "python3-pyelftools=${PYELFTOOLS_VER}" \
    && rm -rf /var/lib/apt/lists/* \
    && python3 -c "import elftools; print('pyelftools', elftools.__version__)"
RUN mkdir -p /opt/llvm/bin && ln -s /usr/bin/llvm-objcopy /opt/llvm/bin/llvm-strip \
    && /opt/llvm/bin/llvm-strip --version | head -2 \
    && mkdir -m 1777 /work
COPY swift_build.py swift_analyze.py fb_postbuild.py /usr/local/bin/
RUN chmod 0755 /usr/local/bin/swift_build.py /usr/local/bin/swift_analyze.py /usr/local/bin/fb_postbuild.py \
    && ln -s swift_build.py /usr/local/bin/swift_build \
    && ln -s swift_analyze.py /usr/local/bin/swift_analyze \
    && ln -s fb_postbuild.py /usr/local/bin/fb_postbuild \
    && swift --version
