#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Local build only. Supply the official AppImage/type2-runtime continuous
# runtime-x86_64 from fedfad51acc2860b2916a1eef32ba4a500ff31ef.
set -eu
runtime=$(realpath "${1:?provide the verified runtime-x86_64 path}")
cd "$(dirname "$0")/.."
printf '%s  %s\n' 617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46 "$runtime" | sha256sum -c -
mkdir -p dist
stage=$(mktemp -d dist/.desktop.XXXXXXXX)
trap 'rm -rf -- "$stage"' EXIT
app=$stage/AppDir
mkdir -p "$app/assets" "$app/src"
install -m755 "${CARGO_TARGET_DIR:-desktop/target}/release/trackcraft-desktop" "$app/trackcraft-desktop"
install -m755 trackcraft install-linux "$app/"
install -m644 assets/trackcraft.svg "$app/assets/"
install -m644 README.md LICENSE "$app/"
ln -s assets/trackcraft.svg "$app/trackcraft.svg"
ln -s trackcraft.svg "$app/.DirIcon"
# Ship corresponding Rust source, locks and release instructions with the app.
for crate in native desktop; do
    mkdir -p "$app/src/$crate"
    cp -r "$crate/src" "$crate/Cargo.toml" "$crate/Cargo.lock" "$app/src/$crate/"
done
cp -r native/tests "$app/src/native/"
cp desktop/appimage.sh desktop/README.md "$app/src/desktop/"
cp -r assets docs README.md LICENSE trackcraft install-linux "$app/src/"
cat > "$app/AppRun" <<'SH'
#!/bin/sh
set -eu
base=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
if [ "${1:-}" = --install ]; then exec "$base/install-linux" --classic; fi
exec "$base/trackcraft-desktop" "$@"
SH
chmod 755 "$app/AppRun"
cat > "$app/trackcraft.desktop" <<'ENTRY'
[Desktop Entry]
Type=Application
Name=TrackCraft Classic
Exec=trackcraft-desktop %f
Icon=trackcraft
Categories=AudioVideo;Audio;Sequencer;
Terminal=false
ENTRY
mksquashfs "$app" "$stage/root.sqfs" -processors 2 -all-root -noappend -no-progress -comp gzip
cat "$runtime" "$stage/root.sqfs" > "$stage/TrackCraft"
chmod 755 "$stage/TrackCraft"
mv "$stage/TrackCraft" dist/TrackCraft-0.3.0-alpha.4-x86_64.AppImage
