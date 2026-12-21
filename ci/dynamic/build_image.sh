#!/usr/bin/env bash
# ci/dynamic/build_image.sh TAG : build the dynamic track's image (ci/dynamic/Dockerfile)
# for the host's architecture from the pins in ci/pins.env. The tag is local; a run
# records the image id and the image's manifest.txt, not the tag.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=/dev/null
source "$here/../pins.env"
args=()
for k in DYN_BASE_IMAGE DYN_SNAPSHOT DYN_QEMU_VERSION DYN_QEMU_URL DYN_QEMU_SHA256 \
         DYN_CAPSTONE_VERSION DYN_GDB_VERSION DYN_LLDB_VERSION DYN_GLIBC_CROSS_VERSION \
         DYN_GCC_CROSS_VERSION; do
  args+=(--build-arg "$k=${!k}")
done
docker build "${args[@]}" -t "${1:?usage: build_image.sh TAG}" "$here"
