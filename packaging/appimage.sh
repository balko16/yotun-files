#!/bin/bash
# Builds the AppImage: packaging/appimage.sh  →  dist/yotun-files-<version>-x86_64.AppImage
#
# Needs the linuxdeploy tools in $TOOLS (default ~/.cache/yotun-files-build/tools):
#   linuxdeploy-x86_64.AppImage, linuxdeploy-plugin-appimage-x86_64.AppImage, linuxdeploy-plugin-gtk.sh
#   from github.com/linuxdeploy. They are checked against the checksums below before every build, so a
#   changed or tampered tool never ends up in the AppImage. New tool versions: check them, then update
#   the checksums here.
#
# The AppImage runs where the glibc is at least as new as on the build machine. README and release
# notes promise MAX_GLIBC; the build stops if the result needs a newer one.
set -euo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
TOOLS=${TOOLS:-$HOME/.cache/yotun-files-build/tools}
WORK=${WORK:-$HOME/.cache/yotun-files-build}
MAX_GLIBC=2.39
VERSION=$(grep -m1 '^version' "$HERE/Cargo.toml" | cut -d'"' -f2)
OUT="$HERE/dist/yotun-files-$VERSION-x86_64.AppImage"
LOG="$WORK/appimage-build.log"
mkdir -p "$WORK"
trap 'echo "AppImage build failed – details in $LOG" >&2' ERR

# 1. tools, checked (linuxdeploy 1-alpha, commit 07333c6, built 2026-12-01)
while read -r sum file; do
  [ -f "$TOOLS/$file" ] || { echo "Missing tool: $TOOLS/$file (see the top of this script)" >&2; exit 1; }
  echo "$sum  $TOOLS/$file" | sha256sum -c --quiet - || { echo "Tool differs from the checked version: $file" >&2; exit 1; }
done <<'SUMS'
36afdc02a991409fc418c110ecc23b1d0e89b792b437551d64a165c585efb0a1 linuxdeploy-x86_64.AppImage
31e9f25d8f6169cd27cf443facf36232f95a47dd890b007adcda375cacc1b098 linuxdeploy-plugin-appimage-x86_64.AppImage
b0f4cbc684a0103a9651f0955b635eaea0096b3a66c0f5a2c2aa337960375171 linuxdeploy-plugin-gtk.sh
SUMS
export PATH="$TOOLS:$PATH" APPIMAGE_EXTRACT_AND_RUN=1 DEPLOY_GTK_VERSION=4 ARCH=x86_64

# 2. the program; Rust 1.91 from the distribution (rustc-1.91/cargo-1.91) if there is one
if [ -z "${CARGO:-}" ] && command -v cargo-1.91 >/dev/null 2>&1; then
  CARGO=cargo-1.91
  RUSTC=${RUSTC:-rustc-1.91}
fi
cd "$HERE"
# no paths of the build machine in the program (they would show the builder's user name in
# panic messages): the home folder and the source folder are written as neutral prefixes
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build-home --remap-path-prefix=$HERE=/build"
RUSTC=${RUSTC:-rustc} "${CARGO:-cargo}" build --release -q
APPDIR="$WORK/AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/share/icons/hicolor"
cp -r data/icons/hicolor/* "$APPDIR/usr/share/icons/hicolor/"

# 3. collect the program, GTK 4 and its libraries
linuxdeploy-x86_64.AppImage --appdir "$APPDIR" -e target/release/yotun-files \
  -d packaging/io.github.balko16.yotun-files.desktop \
  -i data/icons/hicolor/256x256/apps/io.github.balko16.yotun-files.png --plugin gtk > "$LOG" 2>&1

# 4. the GTK plugin forces the Adwaita theme ("custom themes are broken"). Yotun Files is meant to
#    follow the user's theme, so only an explicit APPIMAGE_GTK_THEME sets one. The X11 backend stays
#    the default (under Wayland via XWayland; native Wayland is not tested yet) but can be overridden
#    with GDK_BACKEND=wayland.
HOOK="$APPDIR/apprun-hooks/linuxdeploy-plugin-gtk.sh"
sed -i 's|^APPIMAGE_GTK_THEME=.*|# theme: the user'"'"'s own (APPIMAGE_GTK_THEME overrides it)|' "$HOOK"
sed -i 's|^export GTK_THEME="$APPIMAGE_GTK_THEME".*|[ -n "${APPIMAGE_GTK_THEME:-}" ] \&\& export GTK_THEME="$APPIMAGE_GTK_THEME"|' "$HOOK"
sed -i 's|^export GDK_BACKEND=x11.*|export GDK_BACKEND="${GDK_BACKEND:-x11}"|' "$HOOK"
grep -q 'APPIMAGE_GTK_THEME:-}" ] && export GTK_THEME' "$HOOK" || { echo "theme patch failed – check $HOOK" >&2; exit 1; }

# 5. newest glibc the program and its libraries need – must not exceed what README promises
NEED=$(find "$APPDIR" -type f \( -name '*.so*' -o -path '*/usr/bin/*' \) -exec objdump -T {} \; 2>/dev/null \
  | grep -o 'GLIBC_[0-9][0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -n1)
if [ "$(printf '%s\n%s\n' "$NEED" "$MAX_GLIBC" | sort -V | tail -n1)" != "$MAX_GLIBC" ]; then
  echo "The AppImage needs glibc $NEED, but README promises $MAX_GLIBC – build on an older system or update README." >&2
  exit 1
fi

# 6. pack
mkdir -p "$HERE/dist"
LDAI_OUTPUT="$OUT" linuxdeploy-plugin-appimage-x86_64.AppImage --appdir "$APPDIR" >> "$LOG" 2>&1
echo "$OUT (needs glibc $NEED or newer)"
