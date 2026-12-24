#!/usr/bin/env bash
# ci/setup_jdk.sh [PINS] : install the pinned JDK for Ghidra and make it JAVA_HOME
# and the first `java` of the job's later steps.
#
# The file is the one ci/pins.env names (JAVA_URL), checked by JAVA_SHA256.
# actions/setup-java resolves even an exact version through api.adoptium.net,
# so an outage of that API failed every Ghidra job.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
# shellcheck source=/dev/null
source "${1:-$here/ci/pins.env}"
T="${RUNNER_TEMP:?}"
curl -fsSL --retry 5 --retry-delay 15 --retry-all-errors -o "$T/jdk.tar.gz" "$JAVA_URL"
echo "$JAVA_SHA256  $T/jdk.tar.gz" | sha256sum -c -
mkdir "$T/jdk"
tar -xzf "$T/jdk.tar.gz" -C "$T/jdk" --strip-components=1
"$T/jdk/bin/java" -version
echo "JAVA_HOME=$T/jdk" >> "$GITHUB_ENV"
echo "$T/jdk/bin" >> "$GITHUB_PATH"
