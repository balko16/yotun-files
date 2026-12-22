#!/bin/sh
# Installs Yotun Files for the current user from the latest GitHub release.
# Read it first if you like: https://github.com/balko16/yotun-files/blob/main/install.sh
#
# Everything happens inside main(), which is only called on the very last line: if the download of
# this script breaks off half-way, nothing runs at all.
set -eu

REPO="balko16/yotun-files"
ID="io.github.balko16.yotun-files"
BIN="$HOME/.local/bin/yotun-files"
APPS="$HOME/.local/share/applications"
ICONS="$HOME/.local/share/icons/hicolor"
DBUS="$HOME/.local/share/dbus-1/services/org.freedesktop.FileManager1.service"
AUTOSTART="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/$ID-show-in-folder.desktop"
BACKUP="$HOME/.config/yotun-files/sicherung-standard"

usage() {
  cat <<'HELP'
Installs Yotun Files for the current user (no root rights needed).

  curl -fsSL https://raw.githubusercontent.com/balko16/yotun-files/main/install.sh | sh
  curl -fsSL https://raw.githubusercontent.com/balko16/yotun-files/main/install.sh | sh -s -- --flatpak
  curl -fsSL https://raw.githubusercontent.com/balko16/yotun-files/main/install.sh | sh -s -- --uninstall

Default: the AppImage goes to ~/.local/bin/yotun-files, with a launcher and icons.
--flatpak:   installs the Flatpak bundle for your user; the GNOME runtime comes from Flathub
             (added as a source for your user if it is missing).
--uninstall: removes both, and gives the default file manager back to the system if it was
             Yotun Files. Your settings stay.
Running the same line again updates. Every download is checked against SHA256SUMS of the release.
HELP
}

say() { printf '%s\n' "$*"; }
need() { command -v "$1" >/dev/null 2>&1 || { say "Needs '$1' – please install it first."; exit 1; }; }

# If Yotun Files is the default file manager, hand that back: the previous one from the backup of
# packaging/als-standard.sh, otherwise the system's own default. Only our own entries are touched.
give_back_default() {
  MIMEAPPS="${XDG_CONFIG_HOME:-$HOME/.config}/mimeapps.list"
  if [ -f "$MIMEAPPS" ] && grep -q "^inode/directory=$ID\.desktop" "$MIMEAPPS"; then
    sed -i "/^inode\/directory=$ID\.desktop;\{0,1\}\$/d" "$MIMEAPPS"
    BEFORE=$(cat "$BACKUP/inode-directory.txt" 2>/dev/null || true)
    if [ -n "$BEFORE" ] && command -v xdg-mime >/dev/null 2>&1; then
      xdg-mime default "$BEFORE" inode/directory || true
    fi
    say "Folders open in your previous file manager again."
  fi
  if [ -f "$DBUS" ] && grep -q "yotun-files" "$DBUS"; then
    if [ -f "$BACKUP/org.freedesktop.FileManager1.service" ]; then
      cp "$BACKUP/org.freedesktop.FileManager1.service" "$DBUS"
    else
      rm -f "$DBUS"
    fi
    say "\"Show in folder\" goes to your previous file manager again (after logging out and in)."
  fi
  # the windowless start at login for "Show in folder"
  rm -f "$AUTOSTART"
}

uninstall() {
  rm -f "$BIN" "$APPS/$ID.desktop"
  for s in 32 48 64 128 256; do rm -f "$ICONS/${s}x${s}/apps/$ID.png"; done
  rm -f "$ICONS/scalable/apps/$ID.svg" "$ICONS"/scalable/actions/yotun-*-symbolic.svg
  WHERE="~/.config/yotun-files"
  if command -v flatpak >/dev/null 2>&1 && flatpak info --user "$ID" >/dev/null 2>&1; then
    flatpak uninstall --user -y --noninteractive "$ID"
    WHERE="$WHERE (Flatpak: ~/.var/app/$ID)"
  fi
  give_back_default
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" 2>/dev/null || true
  say "Yotun Files removed. Your settings stay in $WHERE."
}

main() {
  MODE="appimage"
  for arg in "$@"; do
    case "$arg" in
      --flatpak) MODE="flatpak" ;;
      --uninstall) MODE="uninstall" ;;
      -h|--help) usage; exit 0 ;;
      *) say "unknown option: $arg" >&2; usage >&2; exit 2 ;;
    esac
  done

  if [ "$MODE" = "uninstall" ]; then
    uninstall
    exit 0
  fi

  [ "$(uname -m)" = "x86_64" ] || { say "Yotun Files is available for x86_64 only."; exit 1; }
  need curl
  need sha256sum
  [ "$MODE" = "flatpak" ] && need flatpak
  WORK=$(mktemp -d)
  trap 'rm -rf "$WORK"' EXIT

  # YOTUN_FILES_FROM=<folder>: take the files from a local folder instead (for testing a build)
  fetch() {
    if [ -n "${YOTUN_FILES_FROM:-}" ]; then
      cp "$YOTUN_FILES_FROM/$1" "$WORK/$1"
    else
      curl -fsSL -o "$WORK/$1" "https://github.com/$REPO/releases/latest/download/$1"
    fi
  }

  say "Downloading checksums …"
  fetch SHA256SUMS
  if [ "$MODE" = "flatpak" ]; then
    FILE=$(awk '/\.flatpak$/ {print $2}' "$WORK/SHA256SUMS" | sed 's|.*/||' | head -n1)
  else
    FILE=$(awk '/x86_64\.AppImage$/ {print $2}' "$WORK/SHA256SUMS" | sed 's|.*/||' | head -n1)
  fi
  [ -n "$FILE" ] || { say "No matching file in the latest release."; exit 1; }

  say "Downloading $FILE …"
  fetch "$FILE"
  WANT=$(awk -v f="$FILE" '{n=$2; sub(".*/", "", n)} n == f {print $1}' "$WORK/SHA256SUMS")
  HAVE=$(sha256sum "$WORK/$FILE" | cut -d' ' -f1)
  [ "$WANT" = "$HAVE" ] || { say "Checksum does not match – aborted, nothing installed."; exit 1; }
  say "Checksum ok."

  if [ "$MODE" = "flatpak" ]; then
    if ! flatpak remotes --user --columns=name 2>/dev/null | grep -qx flathub; then
      say "Adding Flathub as a source for your user (for the GNOME runtime) …"
      flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    fi
    # a bundle cannot be installed over itself: remove the old version first (settings stay)
    if flatpak info --user "$ID" >/dev/null 2>&1; then
      say "Replacing the installed version …"
      flatpak uninstall --user -y --noninteractive "$ID" >/dev/null
    fi
    flatpak install --user -y --noninteractive "$WORK/$FILE"
    say "Installed. Start it from your applications menu or with: flatpak run $ID"
    exit 0
  fi

  mkdir -p "$(dirname "$BIN")" "$APPS" "$ICONS/256x256/apps"
  install -m 755 "$WORK/$FILE" "$BIN"
  # icons from the AppImage itself
  ( cd "$WORK" && "$BIN" --appimage-extract "usr/share/icons/*" >/dev/null 2>&1 ) || true
  if [ -d "$WORK/squashfs-root/usr/share/icons/hicolor" ]; then
    cp -r "$WORK/squashfs-root/usr/share/icons/hicolor/." "$ICONS/"
  fi
  # The AppImage mounts itself with fusermount (part of FUSE, present on most systems). Without it, it
  # can still run by unpacking itself on every start – a little slower.
  EXEC="\"$BIN\""
  if ! command -v fusermount3 >/dev/null 2>&1 && ! command -v fusermount >/dev/null 2>&1; then
    EXEC="env APPIMAGE_EXTRACT_AND_RUN=1 \"$BIN\""
    say "Note: FUSE (fusermount) is missing – Yotun Files starts a little slower. Installing 'fuse3' fixes that."
  fi
  cat > "$APPS/$ID.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=yotun files
GenericName=File Manager
Comment=Manage files – multiple columns, tabs, preview
Exec=$EXEC %U
Icon=$ID
Terminal=false
Categories=System;FileTools;FileManager;
MimeType=inode/directory;
StartupNotify=true
StartupWMClass=$ID
DESKTOP
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" 2>/dev/null || true
  [ -f "$ICONS/icon-theme.cache" ] && command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t -q "$ICONS" 2>/dev/null || true
  say "Installed: $BIN"
  say "Start it from your applications menu or with: yotun-files"
  case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) say "(Add ~/.local/bin to your PATH to start it by name.)" ;; esac
}

main "$@"
