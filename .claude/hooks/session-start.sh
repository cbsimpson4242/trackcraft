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

if [ "$(id -u)" = 0 ]; then run=""; else run="sudo -n"; fi

# zip, unzip and gzip: without them some tests pass without testing anything.
packages="xvfb xauth xdotool ffmpeg libsdl2-dev libasound2-dev libgl-dev libegl-dev libgl1-mesa-dri libfontconfig1-dev libfreetype-dev fonts-dejavu-core ladspa-sdk pkg-config clang zip unzip gzip dbus sway wayland-protocols libwayland-dev libwayland-bin"
missing_packages() {
  for package in $packages; do
    [ "$(dpkg-query -W -f='${Status}' "$package" 2>/dev/null)" = "install ok installed" ] || printf ' %s' "$package"
  done
}
missing=$(missing_packages)
if [ -n "$missing" ]; then
  echo "Installing system packages:$missing"
  # A stalled download is given up; the installation itself is never cut off.
  fetch="-qq -o Acquire::Retries=2 -o Acquire::http::Timeout=20"
  for try in 1 2; do
    # shellcheck disable=SC2086
    $run timeout 60 apt-get update $fetch >/dev/null 2>&1
    # shellcheck disable=SC2086
    $run timeout 120 apt-get install -y --no-install-recommends --download-only $fetch $missing >/dev/null 2>&1 &&
      $run env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends $missing >/dev/null 2>&1
    missing=$(missing_packages)
    [ -z "$missing" ] && break
  done
fi

# The Rust version of the merge gate, so that clippy says the same here and
# there. The installer comes from the host that also serves the toolchains.
export PATH="$HOME/.cargo/bin:$PATH"
rust=$(sed -n 's/^ *RUST_VERSION: *\([0-9.]*\) *$/\1/p' .github/workflows/checks.yml 2>/dev/null | head -n 1)
rust=${rust:-stable}
if ! command -v rustup >/dev/null 2>&1; then
  echo "Installing rustup"
  # The program looks at its own name, so it has to be called rustup-init.
  folder=$(mktemp -d)
  curl --proto '=https' --tlsv1.2 -sSfL --retry 3 -o "$folder/rustup-init" \
    "https://static.rust-lang.org/rustup/dist/$(uname -m)-unknown-linux-gnu/rustup-init" 2>/dev/null &&
    chmod +x "$folder/rustup-init" &&
    "$folder/rustup-init" -y --profile minimal --default-toolchain none --no-modify-path >/dev/null 2>&1
  rm -rf "$folder"
fi
if command -v rustup >/dev/null 2>&1; then
  case "$(rustc --version 2>/dev/null)" in
    "rustc $rust "*) ;;
    *)
      echo "Installing Rust $rust"
      rustup toolchain install "$rust" --profile minimal --component clippy --no-self-update >/dev/null 2>&1 &&
        rustup default "$rust" >/dev/null 2>&1
      ;;
  esac
  cargo clippy --version >/dev/null 2>&1 || rustup component add clippy >/dev/null 2>&1
fi
if [ -n "${CLAUDE_ENV_FILE:-}" ]; then
  line='export PATH="$HOME/.cargo/bin:$PATH"'
  grep -qxF "$line" "$CLAUDE_ENV_FILE" 2>/dev/null || echo "$line" >> "$CLAUDE_ENV_FILE"
fi

# Say what the session has, so that nobody has to look.
echo "Commits: $(git config user.name) <$(git config user.email)>"
echo "Tools: $(rustc --version 2>/dev/null || echo 'NO RUST'); $(cargo clippy --version 2>/dev/null || echo 'NO CLIPPY')"
command -v cargo-clippy >/dev/null 2>&1 || missing="$missing Rust-$rust-with-clippy"
[ -n "$missing" ] && echo "WARNING: could not install:$missing (install it yourself; see CLAUDE.md)"
exit 0
