#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Start hook for cloud agent sessions: set the commit identity and install what
# the builds and tests need. Does nothing in local sessions and never fails.
if [ "${CLAUDE_CODE_REMOTE:-}" != "true" ]; then
  exit 0
fi

cd "${CLAUDE_PROJECT_DIR:-$(cd "$(dirname "$0")/../.." && pwd)}" || exit 0

warn() { echo "WARNING: $* (see CLAUDE.md)" >&2; }

git config user.name 'Desktop Development'
git config user.email 'trackcraft@users.noreply.github.com'
# The environment can overrule the settings, so ask git what it would write.
for who in GIT_AUTHOR_IDENT GIT_COMMITTER_IDENT; do
  case "$(git var "$who" 2>/dev/null)" in
    'Desktop Development <trackcraft@users.noreply.github.com> '*) ;;
    *) warn "$who is not the project identity; do not commit before this is put right" ;;
  esac
done

# The workflow's prepare action reads this line too.
packages="xvfb xauth xdotool ffmpeg libsdl2-dev libasound2-dev libgl-dev libegl-dev libfontconfig1-dev libfreetype-dev fonts-dejavu-core ladspa-sdk pkg-config clang"
missing=""
for package in $packages; do
  [ "$(dpkg-query -W -f '${db:Status-Status}' "$package" 2>/dev/null)" = installed ] || missing="$missing $package"
done
if [ -n "$missing" ]; then
  if [ "$(id -u)" = 0 ]; then run="env"; else run="sudo -n"; fi
  echo "Installing system packages:$missing"
  # The time limits leave room for the toolchain within the hook's own limit.
  timeout 90 $run apt-get -o DPkg::Lock::Timeout=60 update -qq >/dev/null 2>&1
  # shellcheck disable=SC2086
  timeout 240 $run DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 \
    install -y -qq --no-install-recommends $missing >/dev/null 2>&1 ||
    warn "could not install:$missing; install them yourself"
fi

export PATH="$HOME/.cargo/bin:$PATH"
# Use the version that the merge gate uses, so that clippy says the same here.
version="$(sed -n 's/^  RUST_TOOLCHAIN: *//p' .github/workflows/checks.yml 2>/dev/null | head -n 1)"
version="${version:-stable}"
if ! command -v rustup >/dev/null 2>&1; then
  echo "Installing the Rust toolchain $version with rustup"
  curl --proto '=https' --tlsv1.2 -sSf --max-time 60 https://sh.rustup.rs 2>/dev/null |
    timeout 180 sh -s -- -y --profile minimal -c clippy --default-toolchain "$version" >/dev/null 2>&1
elif [ "$version" != stable ] && [ "$(rustc -V 2>/dev/null | cut -d ' ' -f 2)" != "$version" ]; then
  echo "Installing the Rust toolchain $version"
  timeout 180 rustup toolchain install "$version" --profile minimal -c clippy --no-self-update >/dev/null 2>&1 &&
    rustup default "$version" >/dev/null 2>&1
fi
if command -v rustup >/dev/null 2>&1 && ! cargo clippy -V >/dev/null 2>&1; then
  timeout 60 rustup component add clippy >/dev/null 2>&1
fi
cargo clippy -V >/dev/null 2>&1 || warn "Rust or clippy is missing; install it yourself with rustup"
found="$(rustc -V 2>/dev/null | cut -d ' ' -f 2)"
[ "$version" = stable ] || [ "$found" = "$version" ] ||
  warn "Rust is ${found:-missing}, but the merge gate uses $version"

if [ -n "${CLAUDE_ENV_FILE:-}" ] && [ -d "$HOME/.cargo/bin" ]; then
  echo 'export PATH="$HOME/.cargo/bin:$PATH"' >> "$CLAUDE_ENV_FILE"
fi

exit 0
