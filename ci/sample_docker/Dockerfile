# syntax=docker/dockerfile:1
# check=skip=FromPlatformFlagConstDisallowed
# The environment `ci/sample_docker/run.sh` runs every registered decompiler on
# the sample set in (docs/sample-set.md, "Every tool, in Docker"). It stands in
# for evaluate.yml's `ubuntu-24.04` runner: the same OS release, Python and the
# JVM at the versions ci/pins.env names, and Rust for the build job's source
# builds. The tools themselves are not in the image: `inside.sh` builds and
# installs them from the pins with ci/setup_tool.sh, unchanged, at run time.
#
# Build context: this directory, plus `ci` as a named context for pins.env:
#   docker build --platform linux/amd64 --build-context ci=ci -t freshbench-sample ci/sample_docker
#
# linux/amd64 because every pinned tool distribution is x86-64 Linux (kuna,
# borer, rev.ng, the radare2 .deb). On Apple Silicon this runs under emulation.

# ubuntu:24.04, the multi-platform index; FROM picks its linux/amd64 image
ARG BASE=ubuntu:24.04@sha256:168a88cc61bdd95c8f871e3903d4e0a525e340c2b28a70dadd6d1503ecc7c391
FROM --platform=linux/amd64 ${BASE}

# Not in ci/pins.env: GitHub's runner image brings its own. Pinned here so two
# builds of this image are the same environment.
ARG UV_VERSION=0.13.13
ARG UV_SHA256=f5721ccf97321af0b405ca7d615a830a332848e3dfb293bcd93e95c829ab37a9
ARG RUSTUP_VERSION=1.29.3
ARG RUSTUP_SHA256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
ARG RUST_VERSION=1.100.1
# the Temurin build of ci/pins.env's JAVA_VERSION (25.0.5+8.0.LTS)
ARG JDK_URL=https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25.0.5%2B8/OpenJDK25U-jdk_x64_linux_hotspot_25.0.5_8.tar.gz
ARG JDK_SHA256=68982529869257d0ee6b824ec5aa270ff8b118bb438670da0b97ebdab178d7fb

ENV DEBIAN_FRONTEND=noninteractive LANG=C.UTF-8 LC_ALL=C.UTF-8
# What the build job and ci/setup_tool.sh call: compilers for the source builds
# (Fission, Unlace, ghidra-rs, r2sleigh with Sleigh, r2dec with meson), unzip/xz
# for the tool archives, sudo for setup_tool.sh's `sudo apt-get` (root here).
RUN apt-get update -q \
 && apt-get install -y -q --no-install-recommends \
      ca-certificates curl git jq sudo unzip xz-utils zstd file \
      build-essential pkg-config cmake clang libclang-dev meson ninja-build \
 && rm -rf /var/lib/apt/lists/*

COPY --from=ci pins.env /etc/freshbench/pins.env

# Python at ci/pins.env's PYTHON_VERSION, from uv's pinned build list (the CI
# runner's comes from actions/python-versions; the version is the same)
RUN set -eu; . /etc/freshbench/pins.env \
 && curl -fsSL -o /tmp/uv.tgz "https://github.com/astral-sh/uv/releases/download/${UV_VERSION}/uv-x86_64-unknown-linux-gnu.tar.gz" \
 && echo "${UV_SHA256}  /tmp/uv.tgz" | sha256sum -c - \
 && tar -xzf /tmp/uv.tgz -C /usr/local/bin --strip-components=1 && rm /tmp/uv.tgz \
 && UV_PYTHON_INSTALL_DIR=/opt/python uv python install "${PYTHON_VERSION}" \
 && ln -s "$(UV_PYTHON_INSTALL_DIR=/opt/python uv python find "${PYTHON_VERSION}")" /usr/local/bin/python-pinned \
 && python-pinned --version

# The JVM Ghidra runs on, and the only one in the image: ci/ghidra_jdk_check.sh
# (called by setup_tool.sh) refuses Ghidra on any other
RUN set -eu \
 && curl -fsSL -o /tmp/jdk.tgz "${JDK_URL}" \
 && echo "${JDK_SHA256}  /tmp/jdk.tgz" | sha256sum -c - \
 && mkdir -p /opt/java && tar -xzf /tmp/jdk.tgz -C /opt/java --strip-components=1 && rm /tmp/jdk.tgz \
 && /opt/java/bin/java -version
ENV JAVA_HOME=/opt/java

# Rust; a checkout with its own rust-toolchain.toml (r2sleigh) installs that one
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo
RUN set -eu \
 && curl -fsSL -o /tmp/rustup-init "https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/x86_64-unknown-linux-gnu/rustup-init" \
 && echo "${RUSTUP_SHA256}  /tmp/rustup-init" | sha256sum -c - \
 && chmod +x /tmp/rustup-init && /tmp/rustup-init -y -q --no-modify-path --profile minimal --default-toolchain "${RUST_VERSION}" \
 && rm /tmp/rustup-init && chmod -R a+rwX /opt/rustup /opt/cargo
ENV PATH=/opt/cargo/bin:/opt/java/bin:$PATH

WORKDIR /fb
ENTRYPOINT ["bash", "/fb/ci/sample_docker/inside.sh"]
