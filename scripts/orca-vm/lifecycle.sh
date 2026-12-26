#!/usr/bin/env bash
# The orca.yaml recipe steps: lifecycle.sh create|suspend|resume|destroy PROVIDER
# A provider (providers/*.sh) defines the p_* functions used here.
set -euo pipefail
exec 3>&1 1>&2 # only emit_result writes to the real stdout

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/orca-vm/common.sh
. "$SCRIPT_DIR/common.sh"

[ $# -eq 2 ] || die "usage: $0 create|suspend|resume|destroy PROVIDER"
verb=$1
load_provider "$2"
need jq
need ssh
need curl

case "$verb" in
  create)
    p_preflight
    p_image_exists ||
      die "no image; build it: scripts/orca-vm/image.sh $PROVIDER build (scripts/orca-vm/README.md)"
    name=$(resource_name)
    ensure_key
    created=""
    # In a subshell: a die inside p_delete must not swallow the warning.
    trap '[ -z "$created" ] || (p_delete "$name") || log "could not delete $name; delete it by hand"' EXIT
    if p_exists "$name"; then
      p_start "$name"
    else
      created=1
      p_create "$name" base
    fi
    p_connect "$name"
    sync_repo "$ENV_HOST" "$ENV_PORT"
    check_forwarding
    emit_result "$name"
    created=""
    ;;
  suspend)
    name=$(resource_name "$(lifecycle_payload)")
    p_preflight
    p_exists "$name" || die "$name does not exist"
    p_stop "$name"
    ;;
  resume)
    payload=$(lifecycle_payload)
    name=$(resource_name "$payload")
    p_preflight
    p_exists "$name" || die "$name does not exist"
    ensure_key
    # The port or address may change over a restart; drop the old entry.
    forget_recorded "$payload"
    p_start "$name"
    p_connect "$name" # also re-opens SSH if this machine's address changed
    check_forwarding
    emit_result "$name"
    ;;
  destroy)
    payload=$(lifecycle_payload)
    name=$(resource_name "$payload")
    p_preflight
    if p_exists "$name"; then
      p_delete "$name"
    else
      log "$name is already gone"
    fi
    [ -z "$payload" ] || forget_recorded "$payload"
    ;;
  *) die "unknown step '$verb'" ;;
esac
