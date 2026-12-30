#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Start hook for cloud agent sessions: set the commit identity and install what
# the builds and tests need. Does nothing in local sessions and never fails.
if [ "${CLAUDE_CODE_REMOTE:-}" != "true" ]; then
  exit 0
fi

cd "${CLAUDE_PROJECT_DIR:-$(cd "$(dirname "$0")/../.." && pwd)}" || exit 0

git config user.name 'Desktop Development'
git config user.email 'trackcraft@users.noreply.github.com'

packages="xvfb xauth xdotool ffmpeg libsdl2-dev libasound2-dev libgl-dev libegl-dev libfontconfig1-dev libfreetype-dev fonts-dejavu-core ladspa-sdk pkg-config clang dbus"
missing=""
for package in $packages; do
  dpkg -s "$package" >/dev/null 2>&1 || missing="$missing $package"
done
if [ -n "$missing" ]; then
  if [ "$(id -u)" = 0 ]; then run=""; else run="sudo -n"; fi
  echo "Installing system packages:$missing"
  $run apt-get update -qq >/dev/null 2>&1
  # shellcheck disable=SC2086
  DEBIAN_FRONTEND=noninteractive $run apt-get install -y -qq --no-install-recommends $missing >/dev/null 2>&1 ||
    echo "WARNING: could not install:$missing (install them yourself; see CLAUDE.md)" >&2
fi

if ! command -v cargo >/dev/null 2>&1 && [ ! -x "$HOME/.cargo/bin/cargo" ]; then
  echo "Installing the Rust toolchain with rustup"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -c clippy >/dev/null 2>&1 ||
    echo "WARNING: could not install Rust (install it yourself; see CLAUDE.md)" >&2
fi
if [ -n "${CLAUDE_ENV_FILE:-}" ] && [ -d "$HOME/.cargo/bin" ]; then
  echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> "$CLAUDE_ENV_FILE"
fi

exit 0
