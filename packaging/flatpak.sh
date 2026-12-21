#!/bin/bash
# Builds the Flatpak bundle: packaging/flatpak.sh  →  dist/yotun-files-<version>.flatpak
# Needs flatpak-builder and, from Flathub, org.gnome.Sdk//51 and
# org.freedesktop.Sdk.Extension.rust-stable//26.08 (installed per user).
# Install the result with:  flatpak install --user dist/yotun-files-<version>.flatpak
set -euo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
WORK=${WORK:-$HOME/.cache/yotun-files-build/flatpak}
VERSION=$(grep -m1 '^version' "$HERE/Cargo.toml" | cut -d'"' -f2)
OUT="$HERE/dist/yotun-files-$VERSION.flatpak"
mkdir -p "$WORK" "$HERE/dist"
cd "$HERE/packaging/flatpak"
flatpak-builder --user --force-clean --repo="$WORK/repo" --state-dir="$WORK/state" \
  "$WORK/build" io.github.balko16.yotun-files.yml > "$WORK/build.log" 2>&1 || { tail -30 "$WORK/build.log"; exit 1; }
flatpak build-bundle "$WORK/repo" "$OUT" io.github.balko16.yotun-files \
  --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
echo "$OUT"
