#!/usr/bin/env bash
# Turn an Ubuntu 24.04 machine into a FreshBench workspace environment. Run as
# root. The Docker image and every cloud VM run this, so the toolchain is
# defined once. Expects orca-git-ssh next to this file.
#   provision.sh USER [vm]
set -euo pipefail

ENV_USER=${1:?usage: provision.sh USER [vm]}
MACHINE_KIND=${2:-container}
REPO_URL=https://github.com/fission-systems/freshbench

# Keep these in step with .github/workflows/test.yml.
RUST_VERSION=1.100.1 # the CI runner's stable, and the ABI fixture pin
GO_VERSION=1.25.5
PYYAML_VERSION=6.0.3
CARGO_DENY_VERSION=0.20.2
CARGO_MACHETE_VERSION=0.9.2
# Tools for the environment only.
NODE_VERSION=24.24.0
CLAUDE_VERSION=2.1.358
GEMINI_VERSION=0.74.1
OPENCODE_VERSION=2.6.7
ORCA_VERSION=1.4.320 # keep near the desktop app's version
DEV_DEBUG=line-tables-only
here=$(cd "$(dirname "$0")" && pwd)

case "$(uname -m)" in
  x86_64)
    rust_host=x86_64-unknown-linux-gnu
    cross_packages=()
    go_arch=amd64 go_sha=9e9b755d63b36acf30c12a9a3fc379243714c1c6d3dd72861da637f336ebb35b
    node_arch=x64 node_sha=e18f625c59096773a08eabc889e41a9b44a265478ca3ad36441b66f8216dde17
    orca_arch=x64 orca_sha=a5978ee988f7ee8d1604d9f41aab8b773cfbff0ab03c5053dc051f76d3823213
    opencode_arch=x64-baseline
    opencode_sha=528ca8f31e1260ac12e3a1898227637fec5254fd0286f0b56dbe740b8ba87217
    deny_arch=x86_64-unknown-linux-musl
    deny_sha=9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f
    machete_arch=x86_64-unknown-linux-musl
    machete_sha=48200087f54c55aabcd4db4af1e25742b49846c02a1b1bfa134711945b35b2e9
    ;;
  aarch64)
    rust_host=aarch64-unknown-linux-gnu
    # some CI tests link x86-64 binaries (never run them)
    cross_packages=(gcc-x86-64-linux-gnu libc6-dev-amd64-cross)
    go_arch=arm64 go_sha=b00b694903d126c588c378e72d3545549935d3982635ba3f7a964c9fa23fe3b9
    node_arch=arm64 node_sha=1d72b6c0f94bed300f455af7a57c373b1b899cf6768c51176b336a200db5de31
    orca_arch=arm64 orca_sha=bc49f74cdf6031dedfcf7ad876896be344163caa8d82912bc25dab8074ae5f5b
    opencode_arch=arm64
    opencode_sha=0dfa90d9c80b232d017b6d14432306e47ed491eb9e99efdf2a8c2b4e261ee184
    deny_arch=aarch64-unknown-linux-musl
    deny_sha=995c82be0defc7a025cae49a2aa2644ce8245c9a3318fc4103907c6a285e8c7d
    machete_arch=aarch64-unknown-linux-gnu
    machete_sha=6f96c3e6026a5bdd241b6ae600c6fb86c9197c6e189a894f91371baa01fd10f5
    ;;
  *)
    echo "provision: unsupported machine $(uname -m)" >&2
    exit 1
    ;;
esac

export DEBIAN_FRONTEND=noninteractive
# A fresh cloud VM may still be running its own apt jobs.
command -v cloud-init >/dev/null 2>&1 && cloud-init status --wait >/dev/null 2>&1 || true
apt-get -o DPkg::Lock::Timeout=300 update
# clang, lld and llvm (llvm-strip) are what the tests require; libssl-dev is
# for the optional Sentry feature.
apt-get -o DPkg::Lock::Timeout=300 install -y --no-install-recommends \
  openssh-server openssh-client git curl ca-certificates sudo \
  build-essential pkg-config libssl-dev clang lld llvm file \
  python3 python3-pip python-is-python3 jq ripgrep xz-utils zstd unzip less \
  "${cross_packages[@]}"
pip install --quiet --break-system-packages "pyyaml==$PYYAML_VERSION"

# A build can outgrow a small VM's memory.
if [ "$MACHINE_KIND" = vm ] && [ -z "$(swapon --noheadings --show)" ] && [ ! -e /swapfile ]; then
  fallocate -l 4G /swapfile
  chmod 600 /swapfile
  mkswap /swapfile
  swapon /swapfile
  echo '/swapfile none swap sw 0 0' >>/etc/fstab
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fetch() { # URL SHA256 FILE
  curl -fsSL --retry 5 --retry-delay 5 --retry-all-errors -o "$3" "$1"
  echo "$2  $3" | sha256sum -c --quiet -
}

# Node: Claude Code, Gemini CLI and Orca's SSH relay run on it.
fetch "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-linux-$node_arch.tar.xz" \
  "$node_sha" "$work/node.tar.xz"
tar -xJf "$work/node.tar.xz" -C /usr/local --strip-components=1 --no-same-owner
# Claude Code's postinstall puts the native binary in place; npm blocks unlisted
# ones.
npm install -g --no-fund --no-audit --allow-scripts=@anthropic-ai/claude-code \
  "@anthropic-ai/claude-code@$CLAUDE_VERSION" "@google/gemini-cli@$GEMINI_VERSION"

fetch "https://opencode.ai/files/bin/$OPENCODE_VERSION/opencode-linux-$opencode_arch.tar.gz" \
  "$opencode_sha" "$work/opencode.tar.gz"
tar -xzf "$work/opencode.tar.gz" -C "$work" opencode
install -m 0755 "$work/opencode" /usr/local/bin/opencode

# Headless Orca, for `orca vm env doctor` inside the environment.
fetch "https://github.com/stablyai/orca/releases/download/v$ORCA_VERSION/orca-server-linux-$orca_arch.tar.gz" \
  "$orca_sha" "$work/orca.tar.gz"
mkdir -p /opt/orca-server
tar -xzf "$work/orca.tar.gz" -C /opt/orca-server --strip-components=1 --no-same-owner
ln -sf /opt/orca-server/bin/orca-ide /usr/local/bin/orca

fetch "https://go.dev/dl/go$GO_VERSION.linux-$go_arch.tar.gz" "$go_sha" "$work/go.tar.gz"
rm -rf /usr/local/go
tar -xzf "$work/go.tar.gz" -C /usr/local --no-same-owner

fetch "https://github.com/EmbarkStudios/cargo-deny/releases/download/$CARGO_DENY_VERSION/cargo-deny-$CARGO_DENY_VERSION-$deny_arch.tar.gz" \
  "$deny_sha" "$work/cargo-deny.tar.gz"
fetch "https://github.com/bnjbvr/cargo-machete/releases/download/v$CARGO_MACHETE_VERSION/cargo-machete-v$CARGO_MACHETE_VERSION-$machete_arch.tar.gz" \
  "$machete_sha" "$work/cargo-machete.tar.gz"
for tool in cargo-deny cargo-machete; do
  mkdir "$work/$tool"
  tar -xzf "$work/$tool.tar.gz" -C "$work/$tool" --strip-components=1
  install -m 0755 "$work/$tool/$tool" "/usr/local/bin/$tool"
done

# A container gets a fixed uid, so the shared agent volume keeps its owner
# across image rebuilds. A cloud VM already has the user.
id "$ENV_USER" >/dev/null 2>&1 || useradd --create-home --shell /bin/bash --uid 1500 "$ENV_USER"
home=$(getent passwd "$ENV_USER" | cut -d: -f6)
install -d -m 0700 -o "$ENV_USER" -g "$ENV_USER" "$home/.agent-auth" \
  "$home/.agent-auth/claude" "$home/.agent-auth/gemini" "$home/.agent-auth/opencode"

# Git: fetch over HTTPS (public repo, no credential), push over SSH with the
# desktop's forwarded ssh-agent. Nothing secret is stored here.
install -m 0755 "$here/orca-git-ssh" /usr/local/bin/orca-git-ssh
git config --system core.sshCommand /usr/local/bin/orca-git-ssh
git config --system 'url.git@github.com:.pushInsteadOf' https://github.com/
# GitHub's published host keys (https://api.github.com/meta).
cat >/etc/ssh/ssh_known_hosts <<'KEYS'
github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl
github.com ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBEmKSENjQEezOmxkZMy7opKgwFB9nkt5YRrYMjNuG5N87uRgg6CLrbo5wAdT/y6v0mKV0U2w0WZ2YB/++Tpockg=
github.com ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQCj7ndNxQowgcQnjshcLrqPEiiphnt+VTTvDP6mHBL9j1aNUkY4Ue1gvwnGLVlOhGeYrnZaMgRK6+PKCUXaDbC7qtbW8gIkhL7aGCsOr/C56SJMy/BCZfxd1nWzAOxSDPgVsmerOBYfNqltV9/hWCqBywINIR+5dIg6JTJ72pcEpEjcYgXkE2YEFXV1JHnsKgbLWNlhScqb2UmyRkQyytRLtL+38TGxkxCflmO+5Z8CSSNY7GidjMIZ7Q4zMjA2n1nGrlTDkzwDCsw+wqFPGQA179cnfGWOWRVruj16z6XyvxvjJwbz0wQZ75XK5tKSb7FNyeIEs4TT4jk+S4dhPeAUC5y+bDYirYgM4GC7uEnztnZyaVWQ7B381AK4Qdrwt51ZqExKbQpTUNn+EjqoTwvqNj4kqx5QUCI0ThS/YkOxJCXmPUWZbhjpCg56i+2aB6CmK2JGhn57K5mj0MNdBXA4/WnwH6XoPWJzK5Nyu2zB3nAZp+S5hpQs+p1vN1/wsjk=
KEYS

printf 'PasswordAuthentication no\nPermitRootLogin no\n' >/etc/ssh/sshd_config.d/10-orca.conf

# Rust, a clone of the repository, and a first build of what the tests need.
# Line tables keep backtraces at a fraction of full debuginfo's size; the
# environment sets the same profile, so this build is reused. Incremental state
# is left out of the image.
su - "$ENV_USER" -c "
  set -euo pipefail
  curl -fsSL https://sh.rustup.rs | sh -s -- -y --no-modify-path --profile minimal \
    --default-toolchain $RUST_VERSION -c clippy -c rustfmt
  export PATH='$home/.cargo/bin:/usr/local/go/bin':\$PATH CARGO_BUILD_JOBS=4
  export CARGO_PROFILE_DEV_DEBUG=$DEV_DEBUG CARGO_INCREMENTAL=0
  rustup target add x86_64-unknown-linux-gnu i686-unknown-linux-gnu aarch64-unknown-linux-gnu
  git clone $REPO_URL '$home/freshbench'
  cd '$home/freshbench'
  cargo fetch --locked
  cargo test --locked -p freshbench --no-run
  cargo clippy --locked -p freshbench --all-targets
  (cd crates/freshbench/tests/go-cfg-oracle && GOTOOLCHAIN=local go mod download)
"

# The radare2 adapter's end-to-end test wants the release CI pins (amd64 only).
if [ "$node_arch" = x64 ]; then
  # shellcheck source=/dev/null
  . "$home/freshbench/ci/pins.env"
  fetch "$RADARE2_DEB_URL" "$RADARE2_DEB_SHA256" "$work/radare2.deb"
  apt-get -o DPkg::Lock::Timeout=300 install -y "$work/radare2.deb"
fi

# /etc/environment is read for every SSH session, login shell or not. The pinned
# Claude Code is root-owned, so it must not try to update itself. The agent
# directories are under .agent-auth, which the docker recipe keeps in a volume.
cat >/etc/environment <<ENV
PATH="$home/.cargo/bin:/usr/local/go/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
DISABLE_AUTOUPDATER=1
CARGO_PROFILE_DEV_DEBUG=$DEV_DEBUG
CLAUDE_CONFIG_DIR=$home/.agent-auth/claude
GEMINI_CLI_HOME=$home/.agent-auth/gemini
OPENCODE_DB=$home/.agent-auth/opencode/opencode.db
FRESHBENCH_REQUIRE_TOOLCHAIN=1
FRESHBENCH_GO=/usr/local/go/bin/go
FRESHBENCH_LLVM_STRIP=/usr/bin/llvm-strip
FRESHBENCH_RUSTC_ABI=$home/.rustup/toolchains/$RUST_VERSION-$rust_host/bin/rustc
ENV
if [ "$rust_host" = aarch64-unknown-linux-gnu ]; then
  echo 'CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc' >>/etc/environment
fi
