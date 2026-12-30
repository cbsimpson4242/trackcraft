#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Run at the repository root. See README for prerequisites.
set -eu
runtime=$(realpath "${1:?pass the pinned x86_64 AppImage runtime}")
printf '%s  %s\n' 617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46 "$runtime" | sha256sum -c -
target=${CARGO_TARGET_DIR:-skia-studio/target}/release
mkdir -p dist
stage=$(mktemp -d dist/.skia.XXXXXXXX)
trap 'rm -rf -- "$stage"' EXIT
app=$stage/AppDir
mkdir -p "$app/src/desktop" "$app/src/skia-studio" "$app/src/native"
install -m755 "$target/trackcraft-skia" trackcraft install-linux "$app/"
cp -r assets "$app/"
cat > "$app/AppRun" <<'RUN'
#!/bin/sh
set -eu
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
if [ "${1:-}" = --install ]; then exec "$base/install-linux"; fi
exec "$base/trackcraft-skia" "$@"
RUN
chmod 755 "$app/AppRun"
install -m644 assets/trackcraft.svg "$app/trackcraft.svg"
ln -s trackcraft.svg "$app/.DirIcon"
install -m644 LICENSE skia-studio/README.md "$app/"
set -- "$target"/build/skia-bindings-*/out/skia/LICENSE_SKIA
install -m644 "$1" "$app/LICENSE_SKIA"
cp -r desktop/src "$app/src/desktop/"
mkdir -p "$app/src/tests"
cp -r tests/plugins "$app/src/tests/"
cp -r native/src native/tests native/Cargo.* "$app/src/native/"
cp -r skia-studio/src skia-studio/Cargo.* skia-studio/README.md skia-studio/appimage.sh "$app/src/skia-studio/"
cp -r assets LICENSE trackcraft install-linux "$app/src/"
cat > "$app/trackcraft-skia.desktop" <<'ENTRY'
[Desktop Entry]
Type=Application
Name=TrackCraft
Exec=trackcraft-skia %f
Icon=trackcraft
Categories=AudioVideo;Audio;Sequencer;
Terminal=false
StartupWMClass=trackcraft-skia
ENTRY
mksquashfs "$app" "$stage/root.sqfs" -processors 2 -all-root -noappend -no-progress -comp gzip
cat "$runtime" "$stage/root.sqfs" > "$stage/app"
chmod 755 "$stage/app"
version=$(awk -F '"' '/^version = / { print $2; exit }' skia-studio/Cargo.toml)
mv "$stage/app" "dist/TrackCraft-$version-x86_64.AppImage"
