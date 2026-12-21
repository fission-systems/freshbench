# The dynamic track's instrument and tools (docs/rfc-dynamic-analysis.md 4.2):
# qemu-user built from source with plugins, FreshBench's shadow-stack plugin,
# the guest sysroots, GDB and LLDB. Every input is pinned in ci/pins.env and
# passed by ci/dynamic/build_image.sh: the base image by digest, every Debian
# package by version from one snapshot.debian.org timestamp, QEMU by the
# SHA-256 of its release tarball, plus FreshBench's patches in qemu/ (each one
# says why). The image runs no corpus binary itself;
# ci/dynamic/run.py runs workloads in it, inside the sandbox.
ARG DYN_BASE_IMAGE
FROM ${DYN_BASE_IMAGE} AS base
ARG DYN_SNAPSHOT
# one snapshot for every package; apt still checks the archive's signatures
RUN rm -f /etc/apt/sources.list.d/* \
 && printf 'deb [check-valid-until=no] http://snapshot.debian.org/archive/debian/%s sid main\n' \
      "$DYN_SNAPSHOT" > /etc/apt/sources.list \
 && apt-get -o Acquire::Retries=5 update

FROM base AS build
ARG DYN_QEMU_VERSION
ARG DYN_QEMU_URL
ARG DYN_QEMU_SHA256
ARG DYN_CAPSTONE_VERSION
RUN DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
      build-essential ca-certificates curl xz-utils ninja-build meson pkg-config \
      python3 python3-venv flex bison libglib2.0-dev \
      "libcapstone-dev=${DYN_CAPSTONE_VERSION}"
RUN curl -fsSL --retry 5 -o /qemu.tar.xz "$DYN_QEMU_URL" \
 && echo "$DYN_QEMU_SHA256  /qemu.tar.xz" | sha256sum -c - \
 && mkdir /qemu && tar -xJf /qemu.tar.xz -C /qemu --strip-components 1 \
 && grep -qx "$DYN_QEMU_VERSION" /qemu/VERSION
COPY qemu/*.patch /patches/
RUN cd /qemu && for p in /patches/*.patch; do patch -p1 --forward < "$p" || exit 1; done
RUN cd /qemu && ./configure --prefix=/opt/qemu \
      --target-list=x86_64-linux-user,i386-linux-user,aarch64-linux-user,arm-linux-user \
      --enable-plugins --enable-capstone --disable-docs --disable-werror \
 && make -j"$(nproc)" && make install
COPY plugin/shadow.c /src/shadow.c
RUN gcc -shared -fPIC -O2 -Wall -Wextra -Werror -Wno-unused-parameter \
      -I/opt/qemu/include $(pkg-config --cflags glib-2.0) \
      -o /opt/qemu/shadow.so /src/shadow.c $(pkg-config --libs glib-2.0)

FROM base
ARG DYN_GDB_VERSION
ARG DYN_LLDB_VERSION
ARG DYN_CAPSTONE_VERSION
ARG DYN_GLIBC_CROSS_VERSION
ARG DYN_GCC_CROSS_VERSION
RUN DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
      python3 libglib2.0-0t64 "libcapstone5=${DYN_CAPSTONE_VERSION}" \
      "gdb-multiarch=${DYN_GDB_VERSION}" \
      "lldb-23=${DYN_LLDB_VERSION}" "python3-lldb-23=${DYN_LLDB_VERSION}" \
      "libc6-amd64-cross=${DYN_GLIBC_CROSS_VERSION}" "libc6-i386-cross=${DYN_GLIBC_CROSS_VERSION}" \
      "libc6-arm64-cross=${DYN_GLIBC_CROSS_VERSION}" "libc6-armhf-cross=${DYN_GLIBC_CROSS_VERSION}" \
      "libgcc-s1-amd64-cross=${DYN_GCC_CROSS_VERSION}" "libgcc-s1-i386-cross=${DYN_GCC_CROSS_VERSION}" \
      "libgcc-s1-arm64-cross=${DYN_GCC_CROSS_VERSION}" "libgcc-s1-armhf-cross=${DYN_GCC_CROSS_VERSION}" \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /opt/qemu /opt/qemu
COPY --from=build /patches /opt/qemu/patches
# what the image holds, for each run's provenance
RUN { /opt/qemu/bin/qemu-x86_64 --version | head -1; \
      sha256sum /opt/qemu/shadow.so /opt/qemu/patches/*.patch; \
      dpkg-query -W -f '${Package} ${Version}\n' | LC_ALL=C sort; } > /opt/qemu/manifest.txt
