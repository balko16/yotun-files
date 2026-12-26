**English** · [Deutsch](README.de.md)

<img src="data/icons/hicolor/256x256/apps/io.github.balko16.yotun-files.png" width="96" align="right" alt="">

# Yotun Files

File manager for Linux: up to three columns, colors from the system theme or its own design.
Rust + GTK 4 (without libadwaita, so that system themes apply). Runs on Wayland and X11.

![Yotun Files with three columns: a folder as a list, a collection that shows photos and a PDF from several folders together, and the same photos as icons](docs/screenshots/main-window.png)

## Install

One line in the terminal – installs the latest release for your user (no root), checks the download
against the release checksums ([read the script first](install.sh) if you like).

**Recommended** – the AppImage, for current distributions (glibc 2.39 or newer, e.g. Ubuntu 24.04+,
Fedora 40+, Debian 13); it uses your system theme, icons and fonts directly:

```bash
curl -fsSL https://raw.githubusercontent.com/balko16/yotun-files/main/install.sh | sh
```

**For older distributions, or if you prefer Flatpak** – brings its own libraries (the GNOME runtime
from Flathub, a larger download the first time; `flatpak` must be installed, and Flathub is added as a
source for your user if it is missing):

```bash
curl -fsSL https://raw.githubusercontent.com/balko16/yotun-files/main/install.sh | sh -s -- --flatpak
```

To update, run the same line again. Remove again: `… | sh -s -- --uninstall` – your settings stay; if
Yotun Files was your default file manager, the previous one takes over again. Help: `… | sh -s -- --help`.

**Wayland:** under Wayland the AppImage runs through XWayland (X11). With fractional scaling (e.g. 125 %)
text may look slightly blurry. Native Wayland is not tested yet, but you can try it:
`GDK_BACKEND=wayland yotun-files`. The Flatpak runs on Wayland directly.

## Download

Or take the packages from the [releases page](https://github.com/balko16/yotun-files/releases) yourself:

- **AppImage** – one file, runs on most distributions (glibc 2.39 or newer, e.g. Ubuntu 24.04+):
  ```bash
  chmod +x yotun-files-1.1.1-x86_64.AppImage
  ./yotun-files-1.1.1-x86_64.AppImage
  ```
- **Flatpak** – installs into your user account; the GNOME runtime is fetched from Flathub:
  ```bash
  flatpak install --user yotun-files-1.1.1.flatpak
  flatpak run io.github.balko16.yotun-files
  ```
  The Flatpak has access to all your files (it is a file manager) and starts system programs such as
  `git`, `pdftoppm` or `unzip` on the host, so previews and Git markers work.
  It is therefore **not sandboxed**: it has the same rights as the AppImage.

Packages build with `packaging/appimage.sh` and `packaging/flatpak.sh`.

## Building and running

Requirements (Ubuntu/Zorin 24.04): `sudo apt install rustc-1.91 cargo-1.91 libgtk-4-dev`

```bash
RUSTC=rustc-1.91 cargo-1.91 run --release
```

Tests of the core (sorting, copying, settings):

```bash
RUSTC=rustc-1.91 cargo-1.91 test
```

Test run alongside the open Yotun Files (separate settings folder):

```bash
YOTUN_FILES_KONFIG=/tmp/yotun-files-test ./target/release/yotun-files
```

Structure of the source code:

- `src/kern/` – logic without UI (reading folders, natural sorting, copying/moving, settings)
- `src/platform/` – everything system-dependent; `linux.rs` and `windows.rs` (prepared, not built)
- `src/ui/` – GTK interface, `basis.css` (always) and `mac.css` (can be switched off)

## Usage

| Key | Effect |
|---|---|
| Tab | next column |
| Enter / double-click, F3 | open folder, or open file with its default application |
| Backspace, Alt+↑ | parent folder (the folder you left stays selected) |
| Alt+← | back |
| just start typing | jumps to the matching file (menu: "Typing filters the list" switches the behavior) |
| Ctrl+F | filter; Esc clears the filter |
| Alt+Shift+Enter | calculate folder sizes (also via button and right-click), then sortable by size |
| Space | quick look (image, PDF, video/audio, text, archive contents, folder); arrow keys move on, Space/Esc closes |
| Ctrl+I | preview column with details about the file (per column; divider can be moved) |
| F5 / F6 | copy / move to the other column; if the name already exists, the conflict dialog asks |
| F2 | rename |
| F7 | new folder |
| F8, Delete | move to trash |
| Ctrl+M | multiple actions: rename several selected items or sort them into folders (see below) |
| Ctrl+1 / Ctrl+2 / Ctrl+3 | list / icons / tree (separately per column); in the tree, right/left arrow expands and collapses folders, left on a child item jumps to the parent folder |
| Ctrl+T / Ctrl+W | new tab (same folder, same view) / close tab; also "+" in the path bar, middle-click on the tab |
| Ctrl+Tab, Ctrl+Page Down / Ctrl+Shift+Tab, Ctrl+Page Up | next / previous tab of the column in use |
| Ctrl+Enter | open the selected folder in a new tab |
| Ctrl+# | one / two columns (also the column choice ▯ │ ▯▯ │ ▯▯▯ above the lists); with one column the tabs remain. Anything that needs a second column (F5/F6 buttons, swap sides) is then hidden; the F5/F6 keys ask for the destination |
| Ctrl+H | hidden files (separately per column) |
| Ctrl+D | add the current folder to favorites (right-click in the sidebar removes it) |
| Ctrl+U | swap columns (also the "Swap sides" button in the middle bar) |
| Ctrl+K | connect to server (smb://, sftp://, ftp://, dav://) |
| Ctrl+L | enter a path |

## As the default file manager

Yotun Files accepts folders and files as arguments (`yotun-files ~/Downloads`; for files, their
folder is opened and the file selected) and provides the system interface for "Show in folder"
(D-Bus `org.freedesktop.FileManager1`).

To switch: Settings → Default file manager → **Yotun Files as default**. The previous file manager is
backed up; **Back to the previous** restores it, and so does `install.sh --uninstall`.

- **AppImage and source code:** Yotun Files takes over both – folders and "Show in folder" from
  other programs (such as the browser after a download). A login entry starts it without a window,
  so it holds "Show in folder" before another file manager can: an open Dolphin, for example, keeps
  that role until it is closed. A file manager that is open while you switch keeps it until it is
  closed; from the next login on, Yotun Files has it first.
- **Flatpak:** folders open in Yotun Files; "Show in folder" stays with the system's file manager
  (the sandbox cannot take it over).
- From the source code, the same in the terminal:

```bash
./packaging/als-standard.sh
./packaging/als-standard.sh --undo
```

## Copying: queue, pause, log

Jobs run one after another (further jobs wait, "+2 waiting"); pause and cancel sit next to the
progress, along with speed and remaining time. An error never aborts the whole job: the file is
skipped and ends up in the **error log** (button at the bottom, file under `~/.cache/yotun-files/protokolle`).
Optionally **verify copies** (menu or Settings → Behavior): every file is read back at the destination and compared.
Drag and drop: same drive moves, different drive copies; Ctrl copies, Shift moves.

**Progress in the title bar:** next to the title there is a bar with "done of total · left · about time left"; the window title starts with the percentage (visible in the task bar, even with the window in the background). At the bottom there are also speed, current file, pause and cancel.

## Multiple actions

<img src="docs/screenshots/multiple-actions.png" width="480" align="right" alt="Multiple actions: renaming photos with a pattern of name, date taken and counter, with a preview of every new name">

Select at least two items, then press Ctrl+M or right-click → "Multiple actions …". Before anything
runs, the window shows every change as a preview ("old → new"); problems such as a name that is
already taken are marked in red. Afterwards Ctrl+Z undoes all of it in one step.

- **Rename** by pattern: `[Name]` (old name), `[Counter]` (running number with start, step and
  digits), `[Date]` (modification date), `[Taken]` (capture date of photos), `[Folder]` (name of the
  folder), `[Ext]` (extension). Plus find and replace (optionally ignoring case), changing upper/lower
  case and spaces → underscores.
- **Sort into folders:** by date into year/month folders (photos by capture date), by kind (Images,
  Documents, Audio, Videos, Archives, Other) or all into a new folder. If a name is already taken in
  the target, the new one gets "(2)".

## Settings

Gear at the bottom left of the sidebar (or Ctrl+,). Every change takes effect immediately and is saved.

The pages are ordered by what a setting acts on:

- **Appearance:** color scheme, accent color, light/dark; place and shape of the window buttons; font grows with the window; custom style file, apply your own style
- **Window layout:** workspaces, tabs; bar between the columns with headings; function keys (place, style); sidebar: switch favorites, collections and servers on or off – places, drives and recently visited are always shown, number of recently visited folders
- **File list:** rows (compact/normal/spacious), icon size for all tabs, file icons; Git markers, thumbnails, thumbnails on network drives
- **Behavior:** single click opens, typing jumps or filters, confirmation before moving to trash; copying and moving: checksum, replaced files go to trash
- **Context menu:** show/hide and reorder every entry, "Restore defaults"
- **Language & Region:** language and formats (see below)
- **Keyboard shortcuts:** overview
- **Default file manager:** switch over and back (note: some theme or setup tools set their own default file manager whenever they run)
- **About Yotun Files:** version, license, source code, suggest an improvement, report a problem

## Language and region

- **English is the source language:** all texts in the source code and the user interface are written in English first.
- **UI language:** follows the system, or is chosen under Settings → Language & Region; the change takes effect at once – the window is rebuilt in the new language with the same folders, tabs and columns.
- **German** ships in `po/de.po` (gettext format). Further translations and improvements are welcome.
- **Adding a language – no rebuild needed:**
  1. Take the template `po/yotun-files.pot` (all English texts with empty translations).
  2. Translate every `msgstr` – by hand or with an AI model, e.g. *"Translate every msgstr of this gettext file into French. Keep the msgid lines unchanged, keep all {placeholders}, return the complete file."*
  3. Set `Language` and `Language-Name` in the header and save the file as `<code>.po` (`fr.po`, `pt_BR.po` …).
  4. Put it into `~/.local/share/yotun-files/languages/` (button *Open languages folder* under Settings → Language & Region) and restart Yotun Files. The language now shows up in the list.
  Entries whose `{placeholders}` differ from the English text are ignored and show English, so a half-finished file still works. Language files in `/usr/share/yotun-files/languages/` apply to all users. The template is kept up to date by a test (`UPDATE_TEMPLATE=1 cargo test vorlage_aktuell`).
- **Formats** on the same page: decimal and thousands separator, date format, time format and size units (steps of 1000 or 1024). Each setting defaults to the system locale.

## Everyday features

- **Open with …** (right-click: matching applications, "Other application …"), **Terminal here** (Shift+F4)
- **Undo** (Ctrl+Z): copy, move, rename, create, trash, extract/compress.
  Copies and newly created items go to the trash, never gone for good.
- **Trash** (sidebar → Places): view with original location and deletion date, restore;
  permanent deletion and emptying only after confirmation
- **Eject drives** (button in the sidebar)
- **Path bar** made of buttons; click into the empty area or press Ctrl+L to type
- **Archives:** extract here, compress as ZIP, open as folder (ZIP, TAR, 7z, RAR)
- **Thumbnails** for videos too
- **Change permissions** in the information window (only as owner)
- **Create link** (Ctrl+Shift+F5), **select by pattern** (Num+), **invert selection** (Num*)
- **Zoom** the icon size: Ctrl+mouse wheel, Ctrl+Plus/Minus/0 (per column)
- **Folder tree:** list/tree switch at the bottom of the sidebar (next to Settings) or F9; follows the folder of the active column
- **Git markers** in Git projects: ● modified, + new, ✓ staged, ! conflict, ignored files dimmed;
  branch and counts in the status bar (display only, changes nothing)

## Context menu

Right-click on a file, folder or empty area (also the Menu key or Shift+F10). The menu shows
only what fits the selection:

- **Path** at the top (for several items: count and folder), plus "Copy path"
- **Toolbar** below it: copy, cut (to move), paste, favorite (star; filled = already a favorite, click removes it), trash (red). Each one is explained in a tooltip; every icon can be hidden in the settings.
- Open; for folders "Open in new tab"
- **Cut / Copy / Paste** (Ctrl+X/C/V) – via the system clipboard, in the format used by
  other file managers (Nautilus, Nemo …): copy here, paste there and vice versa. "Paste" only appears
  when there are files on the clipboard.
- **Add to collection ›:** lists your collections and adds exactly the selection – files and folders
  (nothing selected: the current folder); collections that already contain it are marked
  "✓ included" – a click on it takes them out again; "New collection …" creates one
- Rename, **Print …** (Ctrl+P; the system print dialog; only for images, PDF and text),
  **Information** (Alt+Enter; window with preview, all details, total size for folders)
- Move to trash

The menu has its own, slightly darker tone (lighter in the dark theme) with a border and shadow, so it stands out from the window.

## Duplicate names when copying

If the name already exists at the destination, a dialog shows "Existing" and "New" side by side
(size, date, the larger and the newer one highlighted) and offers:

- **Replace** (file against file only): the new file is first written completely alongside,
  then the old file goes to the trash. On drives without a trash it is overwritten.
- **Replace if newer** (file against file only): replaces only if the new file was modified later,
  otherwise it is skipped.
- **Merge** (folder against folder only): the contents go inside, identical names within are asked about one by one.
  Replacing an entire folder is deliberately not offered.
- **Keep both** (Enter): the new item is named "Name (2)".
- **Skip**, **Cancel** (Esc, stops the rest of the job).
- **For all further conflicts of this kind** applies separately to files and to folders.
- Copying into the same folder creates a duplicate "Name (2)" without asking.

## Servers

A section of its own in the sidebar, for moving files to and from other machines (no terminal).

- **Saved servers:** every address you connect to with **Connect to server …** (Ctrl+K: `sftp://`,
  `ftp://`, `smb://`, `dav://`) is added to the list.
- **Short names from `~/.ssh/config`** appear by themselves as `sftp://name/` – ssh uses its key and
  settings, so a click connects without a password and opens the server's home folder.
- **Click:** connect (if needed) and open in the active column. Connected servers have a disconnect
  button; they no longer show a second time under Drives.
- **Right-click:** disconnect; remove a saved server; hide a short name (it stays in
  `~/.ssh/config`). Right-click on the heading shows hidden ones again.
- **Passwords** (FTP, SMB …) are asked for in a dialog of its own; "Remember password" stores them in
  the system keyring, never in a file of Yotun Files.
- The transfer itself is done by GVfs, the network service of the desktop. Stored in
  `~/.config/yotun-files/server`.

## Collections

A collection is a self-named heading in the sidebar for folders (and single files). Beneath it only the count is shown ("3 folders, 2 files"); hovering lists them one by one.
It is only a view: nothing is copied or moved, everything stays where it is. Deleting or renaming
in the combined view, however, changes the real file.

- **New collection …** (at the bottom of the section) creates one and immediately adds the folder of the column in use.
- **Clicking the heading** shows the combined view: all files of all folders together; under each
  name a small second line shows the folder it really lies in (in the icon view as a tooltip). Filter, sorting and preview apply across all folders.
- **Back to the real folders:** in the combined view the collection's name in the address bar has a ▾;
  it lists the collection's folders (for a single file: its folder) and the home folder – a click
  opens the real folder in the same tab.
- **Right-click on the collection:** add the current folder, remove the current folder, make the current folder
  the main folder, rename, delete (only the collection, never files). Deleting also works with the × that appears
  on the right of the collection on hover; it always asks first.
- **Main folder:** F5/F6 from another column and F7 go there when the combined view is open.
  If none is set, the first folder is used.
- Stored in `~/.config/yotun-files/sammlungen`.

## Columns and tabs

- **Column in use:** you can tell it by the light address field with a fine frame (in the accent color in the design scheme) and the colored selection; in the other columns the selection is gray. The sidebar highlights its location.
- **Divider** between the columns can be dragged. One column grows by as much as the other shrinks. The ratio is saved.
- **Size slider** at the bottom right of each column (icon size, also Ctrl+mouse wheel).
- **Tabs:** each column has tabs; each tab has its own folder or collection, view, sorting, hidden files and preview column. The tab bar is always shown; a single tab only lacks the ×. Tabs can be reordered with the mouse and get a color via **right-click** (red, orange, yellow, green, blue, purple, gray); it shows in the tab and as a stripe above the column. Everything is kept across restarts: `~/.config/yotun-files/einstellungen`.
- **List columns:** right-clicking a column header shows or hides Size, Modified and Kind; under "More columns" also Created, Permissions, Owner and Image size. The additional columns are off by default. Image sizes are only read for visible images, not on network drives, and cannot be sorted. "Restore defaults" resets order and widths.
  - The headers can be reordered by dragging.
  - **Name** always stays in first place; its width can be changed.
  - Dragging the border between two list columns changes only these two: one grows by as much as the other shrinks. Name fills the remaining room.
  - An empty folder says "This folder is empty.", likewise for only hidden files or a filter without matches.
  - Every tab remembers order, visibility and widths.

## Tree, font and preview

- **Tree view** (Ctrl+3): expanded subfolders are watched and update themselves, including Git markers. Whatever is expanded stays open. Network drives are not watched.
- **Font grows with the window** (Settings → Appearance, off by default): the starting point is the window width at the moment you switch it on. Dragging the window larger makes the font larger, smaller makes it smaller, in 5 % steps from 80 to 170 %. Switching it off resets the font to normal. The **Reset** button below it ("Font to system size") brings the font back to the system size without switching the setting off: from the current window width it then grows with the window again.
- **Previews** use what the system provides: images via gdk-pixbuf (including HEIC/WebP if the loaders are installed), PDF via `pdftoppm`/`pdfinfo` (poppler-utils), video/audio via GStreamer, media details via `ffprobe`. Thumbnails of the icon view are stored in the shared cache `~/.cache/thumbnails` (freedesktop) – shared with other file managers.

## Design, workspaces, middle bar

- **Color scheme** (Settings → Appearance → Colors): "Design" with calm surfaces and one accent color (orange, green, blue, purple, red, graphite), light or dark following the system or fixed. "Gray" takes all colors from the system theme.
- **Custom look:** `~/.config/yotun-files/style.css` (GTK CSS, loaded last).
- **File icons:** colorful and custom-drawn (colored badges per file type, folders with a symbol matching their name, e.g. a gear for "config") or those of the system theme.
- **Window buttons:** plain (– □ ×) or as traffic lights like on the Mac.
- **One row per column:** back, forward (Alt+→), up (Alt+↑), the address field, the view button (list, tree, icons) and the "⋮" menu (New tab, Enter path, Hidden files, Preview column, Folder sizes). The address field holds the clickable path, the funnel and the favorite star. The funnel (or Ctrl+F, or typing when typing filters) opens the filter right after the last folder of the path – "… › folder › filter", since it narrows down exactly that folder; Esc closes it. Sorting: click a column header (again for the opposite direction).
- **Color hierarchy:** the selected file is the only large dark element. The address field of the column in use is light with a fine frame (in the accent color in the design scheme), the others are muted; the active tab is white, inactive tabs muted; the active workspace is a light pill with a frame. This holds in the gray scheme, for every accent color and in dark mode.
- **Tabs** in each column are compact and always visible, with "+" next to them.
- **Workspaces** save the whole view under a name: all columns with their tabs, the number of columns and the split. They sit in their own row above the lists, marked by a small symbol in front; the active one is a light pill with a frame. Under Settings → Window layout they can be switched off (as can tabs) or moved into the title bar, which saves one row – the column choice moves along. The first one is called "Default" ("Standard" in German). Each workspace continuously remembers its latest state. "+" saves the current view as a new workspace; right-click renames or deletes after asking (only the saved view, never files). The last one can be deleted too: "Default" with the current view takes its place. Stored in: `~/.config/yotun-files/arbeitsbereiche`.
- **Middle bar** between the columns: → / ← move one selected entry in the direction of the arrow, » / « several. The buttons are only usable when the selection fits. Below them copy and move to the other side (like F5/F6) and swap sides. The bar can be dragged like the divider.
- **"Ext." list column** with short codes (DIR for folders, PDF, JPG …), off by default. The file-type column is called "Type".
- **Function keys:** Settings → Window layout → Function keys (or menu at the top right → "Function keys at the bottom"). Three variants: F-key and label, icon and F-key, or icon, F-key and label. "Bar": one bar across the whole window (acts on the active column) or a separate bar under each column (acts on that column). If a column is too narrow for the words, its bar shows icon and F-key; the word appears in the tooltip.
- **Columns** (three at most): the choice ▯ │ ▯▯ │ ▯▯▯ at the right end of the workspace row above the lists – one click for one, two or three columns; the current number is highlighted. When the third opens, all three get the same width; between the second and third sits a middle bar of its own. F5/F6 go to the most recently used other column with three columns; Tab cycles through them. Kept per workspace.
- **Long paths:** the first element (home or drive) and the end of the path always stay whole; folders in between are left out behind “…” (click: list of them). Nothing is cut in half; in very narrow columns only the current folder is shown.

## License

Copyright © 2026 balko16

This version of Yotun Files (1.1.1) is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version. It is distributed WITHOUT ANY WARRANTY – see
[LICENSE](LICENSE). In the program: Settings → About Yotun Files.

The license applies to each published version. Later versions may be released under a different
license. A version already published under the GPL remains usable under its terms.

The name “Yotun Files” and its logo belong to the author and are not covered
by the license – see [TRADEMARKS.md](TRADEMARKS.md).

## Contributing

Ideas and bug reports are welcome as issues. Code contributions (pull requests) are not accepted at
the moment – see [CONTRIBUTING.md](CONTRIBUTING.md).
