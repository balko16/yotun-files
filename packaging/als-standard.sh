#!/bin/bash
# Makes Yotun Files the default file manager of the current user (nothing system-wide), for a build
# from the source code:
#   1. Launcher in the application menu
#   2. Folders open in Yotun Files (xdg-mime for inode/directory)
#   3. "Show in folder" from other programs (D-Bus org.freedesktop.FileManager1), with a login entry
#      that starts Yotun Files without a window – so it holds this role before another file manager
#      (e.g. an open Dolphin window, which keeps the role until it is closed) can take it
# The previous state is backed up first.
#
#   packaging/als-standard.sh          switch to Yotun Files
#   packaging/als-standard.sh --undo   back to the previous file manager (from the backup)
#
# Works from any checkout: the program is expected in target/release of this repository.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
BIN="$ROOT/target/release/yotun-files"
ID="io.github.balko16.yotun-files"
APPS="$HOME/.local/share/applications"
DBUS_DIR="$HOME/.local/share/dbus-1/services"
DBUS="$DBUS_DIR/org.freedesktop.FileManager1.service"
AUTOSTART="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/io.github.balko16.yotun-files-show-in-folder.desktop"
BACKUP="$HOME/.config/yotun-files/sicherung-standard"
MIMEAPPS="${XDG_CONFIG_HOME:-$HOME/.config}/mimeapps.list"

command -v xdg-mime >/dev/null 2>&1 || { echo "Needs 'xdg-mime' (package xdg-utils) – please install it first."; exit 1; }

# Let the session bus read the service files again, so "Show in folder" changes without logging out
# (unless another file manager is already running in the background and holds the name).
reload_bus() {
  if command -v gdbus >/dev/null 2>&1; then
    gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
      --method org.freedesktop.DBus.ReloadConfig >/dev/null 2>&1 || true
  fi
}

# Current default for folders, read from the user's own file (xdg-mime query misses it when the
# home folder contains spaces); falls back to xdg-mime.
current_default() {
  local line
  line=$(grep -m1 "^inode/directory=" "$MIMEAPPS" 2>/dev/null || true)
  if [ -n "$line" ]; then
    line=${line#inode/directory=}
    echo "${line%%;*}"
  else
    xdg-mime query default inode/directory 2>/dev/null || true
  fi
}

if [ "${1:-}" = "--undo" ]; then
  if [ "$(current_default)" = "$ID.desktop" ]; then
    [ -f "$MIMEAPPS" ] && sed -i "/^inode\/directory=$ID\.desktop;\{0,1\}\$/d" "$MIMEAPPS"
    BEFORE=$(cat "$BACKUP/inode-directory.txt" 2>/dev/null || true)
    [ -n "$BEFORE" ] && xdg-mime default "$BEFORE" inode/directory
  fi
  if [ -f "$DBUS" ] && grep -q "yotun-files" "$DBUS"; then
    if [ -f "$BACKUP/org.freedesktop.FileManager1.service" ]; then
      cp "$BACKUP/org.freedesktop.FileManager1.service" "$DBUS"
    else
      rm -f "$DBUS"
    fi
  fi
  rm -f "$AUTOSTART"
  reload_bus
  echo "Default file manager: $(current_default)"
  echo "\"Show in folder\" goes back to it after logging out and in again (often right away)."
  exit 0
fi

[ -x "$BIN" ] || { echo "Build first: cd \"$ROOT\" && cargo build --release"; exit 1; }
mkdir -p "$APPS" "$DBUS_DIR" "$BACKUP"

# back up the previous state (for the way back) – but only if it is not already Yotun Files, so that
# running this script twice never loses the real previous file manager
BEFORE="$(current_default)"
case "$BEFORE" in
  "$ID.desktop") ;;
  *) echo "$BEFORE" > "$BACKUP/inode-directory.txt" ;;
esac
if [ -f "$DBUS" ] && ! grep -q "yotun-files" "$DBUS"; then
  cp "$DBUS" "$BACKUP/"
fi

# program icon into the user's icon theme
for d in "$ROOT"/data/icons/hicolor/*/apps; do
  size=$(basename "$(dirname "$d")")
  mkdir -p "$HOME/.local/share/icons/hicolor/$size/apps"
  cp "$d/$ID".* "$HOME/.local/share/icons/hicolor/$size/apps/"
done
# own symbolic icons (sidebar switch)
mkdir -p "$HOME/.local/share/icons/hicolor/scalable/actions"
cp "$ROOT"/data/icons/hicolor/scalable/actions/yotun-*-symbolic.svg "$HOME/.local/share/icons/hicolor/scalable/actions/"
# refresh the icon index if one exists (otherwise the desktop trusts the old index and misses the icon)
[ -f "$HOME/.local/share/icons/hicolor/icon-theme.cache" ] && gtk-update-icon-cache -f -t -q "$HOME/.local/share/icons/hicolor" 2>/dev/null || true

# launcher with the absolute path of this checkout's program (quoted: the path may contain spaces)
awk -v exec="Exec=\"$BIN\" %U" '/^Exec=/ { print exec; next } { print }' "$HERE/$ID.desktop" > "$APPS/$ID.desktop"
update-desktop-database "$APPS" 2>/dev/null || true
xdg-mime default "$ID.desktop" inode/directory
cat > "$DBUS" <<SERVICE
[D-BUS Service]
# Written by Yotun Files
Name=org.freedesktop.FileManager1
Exec="$BIN" --dateimanager
SERVICE
mkdir -p "$(dirname "$AUTOSTART")"
cat > "$AUTOSTART" <<ENTRY
[Desktop Entry]
# Written by Yotun Files
Type=Application
Name=Yotun Files – Show in folder
Comment=Answers "Show in folder" from other programs, without opening a window
Exec="$BIN" --dateimanager
Terminal=false
NoDisplay=true
X-GNOME-Autostart-enabled=true
ENTRY
reload_bus

echo "Default file manager: $(current_default)"
echo "Takes effect for newly started programs. \"Show in folder\" right away – unless another file manager"
echo "is open right now: it keeps that role until it is closed. From the next login on, Yotun Files has it first."
echo "Way back: packaging/als-standard.sh --undo"
