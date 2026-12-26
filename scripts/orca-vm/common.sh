# shellcheck shell=bash
# shellcheck disable=SC2034 # variables are read by the sourcing scripts
# Shared by lifecycle.sh, image.sh and agent-login.sh, which run on the desktop.
# Sourced, not executed; macOS /bin/bash 3.2 must be able to run it. Recipe
# steps reserve stdout for the result JSON, which emit_result writes to fd 3.

export LC_COLLATE=C

CONFIG_DIR="$HOME/.config/orca-freshbench"
# Per-machine settings (FRESHBENCH_ENV_*, VULTR_API_KEY). Orca started from the
# Dock does not see shell exports, so this file is how to set them. You write
# it; no script does.
if [ -f "$CONFIG_DIR/env" ]; then
  # shellcheck disable=SC1091
  . "$CONFIG_DIR/env"
fi
export PATH="$PATH:/opt/homebrew/bin:/usr/local/bin"

SSH_KEY="$CONFIG_DIR/id_ed25519"
REPO_URL=https://github.com/fission-systems/freshbench
REPO_REF=${FRESHBENCH_ENV_REF:-main}
ENV_USER=orca
PROJECT_ROOT=/home/orca/freshbench
NAME_PREFIX=orca-freshbench
BUILD_NAME=$NAME_PREFIX-build

log() { echo "orca-vm: $*" >&2; }
die() { log "$*"; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "$1 is not on PATH"; }

load_provider() {
  case "$1" in
    docker | azure | gcp | vultr) ;;
    *) die "unknown provider '$1' (docker, azure, gcp, vultr)" ;;
  esac
  PROVIDER=$1
  # An SSH config alias, so that Orca can read ForwardAgent for the target.
  CONFIG_HOST=$NAME_PREFIX-$1
  # shellcheck disable=SC1090
  . "$SCRIPT_DIR/providers/$1.sh"
}

# The desktop's own key for reaching environments. It is made here, stays on
# this machine, and only its public half is sent anywhere.
ensure_key() {
  [ -f "$SSH_KEY" ] && return 0
  mkdir -p "$CONFIG_DIR"
  chmod 700 "$CONFIG_DIR"
  ssh-keygen -q -t ed25519 -N '' -C orca-freshbench-env -f "$SSH_KEY"
}

lifecycle_payload() { if [ -t 0 ]; then :; else cat; fi; }

# The name of this workspace's resource: from the lifecycle payload when there
# is one, else from the instance id (create, or destroy after a failed create).
resource_name() {
  local payload=${1:-} name="" instance=${ORCA_VM_INSTANCE_ID:-}
  if [ -n "$payload" ]; then
    name=$(jq -r '.recipeResult.userData.resourceId // empty' <<<"$payload")
    [ -n "$instance" ] || instance=$(jq -r '.instanceId // empty' <<<"$payload")
  fi
  if [ -z "$name" ]; then
    [ -n "$instance" ] || die "no resource id and no instance id"
    # Google Cloud is the strictest: lowercase letters, digits and '-', 63 long.
    instance=$(printf %s "$instance" | LC_ALL=C tr '[:upper:]' '[:lower:]' | LC_ALL=C tr -c 'a-z0-9' '-')
    instance=${instance#orca-}
    name="$NAME_PREFIX-$(printf %s "$instance" | cut -c1-36 | sed 's/-*$//')"
  fi
  case "$name" in
    "$BUILD_NAME") die "resource name $name is reserved" ;;
    "$NAME_PREFIX"-*[!a-z0-9-]*) die "unsafe resource name" ;;
    "$NAME_PREFIX"-?*) printf '%s\n' "$name" ;;
    *) die "resource name $name is not one of ours" ;;
  esac
}

# This machine's public address, the only one the cloud firewalls let in.
my_ip() {
  local ip=${FRESHBENCH_ENV_SSH_SOURCE_IP:-}
  if [ -z "$ip" ]; then
    ip=$(curl -fsS -4 --max-time 10 https://api.ipify.org) || die "cannot look up this machine's public IP"
  fi
  [[ "$ip" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "not an IPv4 address: $ip"
  printf '%s\n' "$ip"
}

known_hosts_entry() { # HOST PORT
  if [ "$2" = 22 ]; then printf '%s\n' "$1"; else printf '[%s]:%s\n' "$1" "$2"; fi
}

forget_host() { # HOST PORT
  ssh-keygen -R "$(known_hosts_entry "$1" "$2")" -f "$HOME/.ssh/known_hosts" >/dev/null 2>&1 || true
}

# Record a host key read over a channel other than the connection it protects.
# Sets ENV_KEY for emit_result.
trust_host() { # HOST PORT "ssh-ed25519 AAAA..."
  local file="$HOME/.ssh/known_hosts"
  ENV_KEY=$3
  mkdir -p "$HOME/.ssh"
  touch "$file"
  forget_host "$1" "$2"
  [ -z "$(tail -c1 "$file")" ] || echo >>"$file"
  printf '%s %s\n' "$(known_hosts_entry "$1" "$2")" "$3" >>"$file"
}

# Forget the endpoint a lifecycle payload recorded, but only while it still holds
# that environment's host key: a freed port or address may already be another's.
forget_recorded() { # PAYLOAD
  local host port key
  host=$(jq -r '.recipeResult.userData.host // empty' <<<"$1")
  port=$(jq -r '.recipeResult.userData.port // 22' <<<"$1")
  key=$(jq -r '.recipeResult.userData.hostKey // empty' <<<"$1")
  [ -n "$host" ] && [ -n "$key" ] || return 0
  ssh-keygen -F "$(known_hosts_entry "$host" "$port")" -f "$HOME/.ssh/known_hosts" 2>/dev/null |
    grep -qF -- "${key#* }" || return 0
  forget_host "$host" "$port"
}

remote_pipe() { # HOST PORT COMMAND... (stdin goes to the command)
  local host=$1 port=$2
  shift 2
  ssh -i "$SSH_KEY" -p "$port" -o IdentitiesOnly=yes -o BatchMode=yes \
    -o ForwardAgent=no -o StrictHostKeyChecking=yes -o ConnectTimeout=10 \
    -o ServerAliveInterval=15 "$ENV_USER@$host" "$@"
}

remote_ssh() { remote_pipe "$@" </dev/null; } # HOST PORT COMMAND...

wait_for_ssh() { # HOST PORT
  local i=0
  while [ "$i" -lt 60 ]; do
    remote_ssh "$1" "$2" true >/dev/null 2>&1 && return 0
    i=$((i + 1))
    sleep 3
  done
  die "ssh to $1:$2 did not come up (the firewall admits one address; did this machine's change?)"
}

# Bring the environment's clone to the requested ref and give it the desktop's
# Git identity (name and email only; no credential). `git var` rather than
# `git config`: without user.name, git takes the name from the OS account.
sync_repo() { # HOST PORT
  local ident name="" email="" script
  ident=$(git var GIT_AUTHOR_IDENT 2>/dev/null || true)
  if [ -n "$ident" ]; then
    name=${ident%% <*}
    email=${ident#*<}
    email=${email%%>*}
  fi
  # shellcheck disable=SC2016 # expands in the remote shell
  script='set -euo pipefail
    export GIT_TERMINAL_PROMPT=0
    [ -z "$name" ] || git config --global user.name "$name"
    [ -z "$email" ] || git config --global user.email "$email"
    cd "$root"
    git fetch --quiet origin "$ref"
    git checkout --quiet -B "$ref" FETCH_HEAD
    if git rev-parse --quiet --verify "origin/$ref" >/dev/null; then
      git branch --quiet --set-upstream-to "origin/$ref"
    fi'
  remote_ssh "$1" "$2" "$(printf 'name=%q email=%q root=%q ref=%q bash -c %q' \
    "$name" "$email" "$PROJECT_ROOT" "$REPO_REF" "$script")"
}

# Pushing from an environment needs the desktop's ssh-agent forwarded. A missing
# piece does not fail the recipe: the workspace still builds and fetches.
check_forwarding() {
  local resolved
  resolved=$(ssh -G "$CONFIG_HOST" 2>/dev/null || true)
  grep -qx 'forwardagent yes' <<<"$resolved" ||
    log "warning: no 'ForwardAgent yes' for $CONFIG_HOST in ~/.ssh/config; git push will fail there"
  ssh-add -l >/dev/null 2>&1 ||
    log "warning: ssh-agent holds no key (ssh-add); git push will fail there"
}

# emit_result NAME, after p_connect has set ENV_HOST, ENV_PORT and ENV_KEY.
emit_result() {
  jq -cn --arg label "FreshBench $PROVIDER ${1#"$NAME_PREFIX"-}" --arg config "$CONFIG_HOST" \
    --arg host "$ENV_HOST" --argjson port "$ENV_PORT" --arg id "$1" \
    --arg user "$ENV_USER" --arg key "$SSH_KEY" --arg root "$PROJECT_ROOT" \
    --arg hostkey "$ENV_KEY" \
    '{schemaVersion: 1,
      connection: {type: "ssh", projectRoot: $root,
        target: {label: $label, configHost: $config, host: $host, port: $port,
                 username: $user, identityFile: $key, identitiesOnly: true}},
      userData: {resourceId: $id, host: $host, port: $port, hostKey: $hostkey}}' >&3
}
