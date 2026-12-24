#!/usr/bin/env bash
# ci/ghidra_jdk_check.sh GHIDRA_DIR : fail unless Ghidra would run on $JAVA_HOME.
#
# Ghidra's launcher runs on the JDK its LaunchSupport picks: JAVA_HOME when
# Ghidra supports that version (application.java.min), otherwise, with only a
# warning, any supported JDK it finds on the machine (on ubuntu-24.04 runners,
# the image's own JDK 25 under /usr/lib/jvm). The job sets JAVA_HOME to
# ci/pins.env's JAVA_VERSION (ci/setup_jdk.sh in evaluate.yml), and ci/setup_tool.sh records that JDK in the
# tool's environment (part of the reuse key), so a fallback would run Ghidra on
# an unpinned JVM that no record names. This asks LaunchSupport itself, with
# the same arguments as Ghidra's launch.sh but without -save.
set -euo pipefail
g="$1"
: "${JAVA_HOME:?JAVA_HOME is not set}"
# LaunchSupport exits 1 when no JDK on the machine is supported: that is a
# refusal too, and the reason below must still be printed
picked=$("$JAVA_HOME/bin/java" -cp "$g/support/LaunchSupport.jar" LaunchSupport "$g" -jdk_home 2>&1 | tail -1 || true)
want=$(readlink -f "$JAVA_HOME")
if [ -z "$picked" ] || [ ! -d "$picked" ] || [ "$(readlink -f "$picked")" != "$want" ]; then
  min=$(sed -n 's/^application\.java\.min=//p' "$g/Ghidra/application.properties" 2>/dev/null || true)
  echo "Ghidra would not run on JAVA_HOME=$JAVA_HOME (the pinned JAVA_VERSION): LaunchSupport answered '$picked'; Ghidra needs Java ${min:-?} or later" >&2
  exit 1
fi
echo "Ghidra runs on $want"
