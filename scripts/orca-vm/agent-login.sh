#!/usr/bin/env bash
# Run by hand, in your own terminal: sign a coding agent in once for the
# docker-ssh environments. The credential stays in the Docker volume that every
# container mounts; no script reads or copies it. Cloud VMs have no shared
# volume: sign in inside the workspace there.
#   agent-login.sh claude|gemini|opencode|status
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/orca-vm/common.sh
. "$SCRIPT_DIR/common.sh"

usage="usage: $0 claude|gemini|opencode|status"
[ $# -eq 1 ] || die "$usage"
load_provider docker
p_preflight
p_image_exists || die "no image; build it: scripts/orca-vm/image.sh docker build"

# in_image FLAGS COMMAND...: COMMAND as the environment user, with the
# environment's /etc/environment and the shared agent volume.
in_image() {
  local flags=$1
  shift
  # shellcheck disable=SC2016 # expands in the container
  docker run --rm "$flags" --platform "$PLATFORM" --user "$ENV_USER" \
    -v "$AUTH_VOLUME:$AUTH_DIR" --workdir "$PROJECT_ROOT" --entrypoint bash \
    "$IMAGE" -c 'set -a; . /etc/environment; set +a; exec "$@"' _ "$@"
}

case "$1" in
  claude) in_image -it claude auth login ;;
  # Choose "Sign in with Google", paste the code back, then /quit.
  gemini) in_image -it env NO_BROWSER=true gemini ;;
  opencode) in_image -it opencode auth login ;;
  status)
    # shellcheck disable=SC2016 # expands in the container
    in_image -i sh -c '
      claude auth status >/dev/null 2>&1 && echo "claude: signed in" || echo "claude: not signed in"
      test -s "$GEMINI_CLI_HOME/.gemini/oauth_creds.json" && echo "gemini: signed in" || echo "gemini: not signed in"
      echo "opencode:"; opencode auth list'
    ;;
  *) die "$usage" ;;
esac
