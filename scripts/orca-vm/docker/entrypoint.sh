#!/bin/sh
# Host keys are made on a container's first start, never baked into an image.
set -eu
ssh-keygen -A
mkdir -p /run/sshd
# The shared agent volume may predate a directory the image now expects.
for dir in claude gemini opencode; do
  install -d -m 0700 -o orca -g orca "/home/orca/.agent-auth/$dir"
done
if [ -n "${ORCA_SSH_PUBLIC_KEY:-}" ]; then
  install -d -m 0700 -o orca -g orca /home/orca/.ssh
  printf '%s\n' "$ORCA_SSH_PUBLIC_KEY" > /home/orca/.ssh/authorized_keys
  chown orca:orca /home/orca/.ssh/authorized_keys
  chmod 0600 /home/orca/.ssh/authorized_keys
fi
exec /usr/sbin/sshd -D -e
