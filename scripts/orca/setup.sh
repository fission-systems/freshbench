#!/usr/bin/env bash
# orca.yaml scripts.setup: fetch what a new workspace needs before it can build,
# and enable the pre-commit format check AGENTS.md asks for. It does not build,
# so it is cheap on the developer's machine too.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

command -v cargo >/dev/null 2>&1 || {
  echo "setup: cargo is not on PATH; install Rust with rustup (https://rustup.rs)" >&2
  exit 1
}

cargo fetch --locked

# A hooks path you have already chosen is left alone.
git config --get core.hooksPath >/dev/null || git config core.hooksPath .githooks
