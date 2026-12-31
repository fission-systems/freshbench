# shellcheck shell=bash
# shellcheck disable=SC2154 # common.sh defines the shared variables
# A container on this machine, reached over SSH on a loopback port. Free, but it
# shares this machine's CPU and memory.

# x86-64 matches CI and the cloud VMs. On Apple silicon it runs under emulation.
PLATFORM=${FRESHBENCH_ENV_PLATFORM:-linux/amd64}
# One image per platform, so building one does not replace the other.
IMAGE=$NAME_PREFIX-base:$(printf %s "${PLATFORM#linux/}" | tr / -)
# Coding agents sign in once into this volume (agent-login.sh), and every
# container mounts it. destroy never removes it.
AUTH_VOLUME=$NAME_PREFIX-agent-auth
AUTH_DIR=/home/orca/.agent-auth

p_preflight() {
  need docker
  docker info >/dev/null 2>&1 || die "Docker is not running (OrbStack: orbctl start)"
}

p_image_exists() { docker image inspect "$IMAGE" >/dev/null 2>&1; }

p_exists() { docker container inspect "$1" >/dev/null 2>&1; }

p_create() { # NAME
  docker run -d --name "$1" --label owner=orca-freshbench --platform "$PLATFORM" \
    --cpus "${FRESHBENCH_ENV_CPUS:-4}" --memory "${FRESHBENCH_ENV_MEMORY:-8g}" \
    -v "$AUTH_VOLUME:$AUTH_DIR" \
    -p 127.0.0.1::22 -e "ORCA_SSH_PUBLIC_KEY=$(cat "$SSH_KEY.pub")" \
    "$IMAGE" >/dev/null
}

p_start() { docker start "$1" >/dev/null; }

p_stop() { docker stop "$1" >/dev/null; }

p_delete() {
  p_exists "$1" || return 0
  [ "$(docker container inspect -f '{{index .Config.Labels "owner"}}' "$1")" = orca-freshbench ] ||
    die "container $1 is not labelled owner=orca-freshbench; leaving it alone"
  docker rm -f "$1" >/dev/null
}

# Trust the container's host key, read with docker exec, and wait for sshd.
p_connect() {
  local port hostkey="" i=0
  port=$(docker port "$1" 22/tcp | head -n1 | sed 's/.*://')
  [ -n "$port" ] || die "$1 publishes no SSH port; see: docker logs $1"
  while [ -z "$hostkey" ]; do
    [ "$i" -lt 30 ] || die "$1 has no host key; see: docker logs $1"
    hostkey=$(docker exec "$1" cat /etc/ssh/ssh_host_ed25519_key.pub 2>/dev/null | cut -d' ' -f1,2 || true)
    [ -n "$hostkey" ] || sleep 1
    i=$((i + 1))
  done
  ENV_HOST=127.0.0.1
  ENV_PORT=$port
  trust_host "$ENV_HOST" "$ENV_PORT" "$hostkey"
  wait_for_ssh "$ENV_HOST" "$ENV_PORT"
}

# Without --no-cache a rebuild reuses the layer that cloned main, and the image
# would keep the old checkout and toolchain.
p_build_base() {
  docker build --pull --no-cache --platform "$PLATFORM" -t "$IMAGE" \
    -f "$SCRIPT_DIR/docker/Dockerfile" "$SCRIPT_DIR"
}
