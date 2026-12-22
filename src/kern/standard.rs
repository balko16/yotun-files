//! The user's default file manager for folders, as written in `mimeapps.list` (freedesktop).
//! Only the entry of Yotun Files itself is ever removed; everything else stays as it is.

/// Desktop id of Yotun Files.
pub const ID: &str = "io.github.balko16.yotun-files.desktop";

/// Marker line in the files Yotun Files writes for "Show in folder" (D-Bus service, autostart).
pub const MARK: &str = "# Written by Yotun Files";

/// File name of the login entry that starts Yotun Files without a window, so that it holds
/// "Show in folder" before another file manager (e.g. a Dolphin window) can take it.
pub const AUTOSTART: &str = "io.github.balko16.yotun-files-show-in-folder.desktop";

/// Command line for a desktop or D-Bus file: the program in double quotes (it may contain spaces),
/// then `--dateimanager`. With `extract_and_run` (AppImage without FUSE) it is started through env.
pub fn exec_line(program: &str, extract_and_run: bool) -> String {
    let quoted = format!("\"{}\"", program.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`"));
    if extract_and_run {
        format!("/usr/bin/env APPIMAGE_EXTRACT_AND_RUN=1 {quoted} --dateimanager")
    } else {
        format!("{quoted} --dateimanager")
    }
}

/// The user's D-Bus service file for "org.freedesktop.FileManager1", pointing to Yotun Files.
pub fn bus_service(exec: &str) -> String {
    format!("[D-BUS Service]\n{MARK}\nName=org.freedesktop.FileManager1\nExec={exec}\n")
}

/// The login entry (freedesktop autostart) for the windowless start.
pub fn autostart_entry(exec: &str) -> String {
    format!(
        "[Desktop Entry]\n{MARK}\nType=Application\nName=Yotun Files – Show in folder\n\
         Comment=Answers \"Show in folder\" from other programs, without opening a window\n\
         Exec={exec}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"
    )
}

/// Was this file (service or autostart) written for Yotun Files – by the program, by
/// packaging/als-standard.sh or by hand with the installed program?
pub fn is_own(text: &str) -> bool {
    text.contains(MARK) || text.contains("yotun-files")
}

/// The first default for folders (`inode/directory=…`) in the text of a `mimeapps.list`.
pub fn folder_default(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("inode/directory="))
        .map(|v| v.split(';').next().unwrap_or("").trim().to_string())
        .filter(|v| !v.is_empty())
}

/// The text without the folder entries that name Yotun Files alone (`inode/directory=<id>` with or
/// without `;`). Entries of other programs are kept.
pub fn without_own_entry(text: &str) -> String {
    let own = format!("inode/directory={ID}");
    let mut out: String = text
        .lines()
        .filter(|l| {
            let l = l.trim_end();
            l != own && l != format!("{own};")
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "[Default Applications]\ninode/directory=io.github.balko16.yotun-files.desktop\ntext/plain=org.gnome.TextEditor.desktop\n\n[Added Associations]\ninode/directory=io.github.balko16.yotun-files.desktop;\n";

    #[test]
    fn standard_wird_gelesen() {
        assert_eq!(folder_default(FILE).as_deref(), Some(ID));
        assert_eq!(folder_default("inode/directory=nemo.desktop;org.gnome.Nautilus.desktop;").as_deref(), Some("nemo.desktop"));
        assert_eq!(folder_default("[Default Applications]\n"), None);
    }

    #[test]
    fn dateien_fuer_im_ordner_anzeigen() {
        let exec = exec_line("/home/a b/Apps/Yotun_Files.AppImage", false);
        assert_eq!(exec, "\"/home/a b/Apps/Yotun_Files.AppImage\" --dateimanager");
        assert_eq!(exec_line("/x/a\"b$c", true), "/usr/bin/env APPIMAGE_EXTRACT_AND_RUN=1 \"/x/a\\\"b\\$c\" --dateimanager");
        let service = bus_service(&exec);
        assert!(service.starts_with("[D-BUS Service]\n"));
        assert!(service.contains("\nName=org.freedesktop.FileManager1\n"));
        assert!(service.contains(&format!("\nExec={exec}\n")));
        let entry = autostart_entry(&exec);
        assert!(entry.starts_with("[Desktop Entry]\n") && entry.contains("\nNoDisplay=true\n"));
        // own files are recognised, also older ones without the marker; foreign ones are not
        assert!(is_own(&service) && is_own(&entry));
        assert!(is_own("[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=\"/home/u/.local/bin/yotun-files\" --dateimanager\n"));
        assert!(!is_own("[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/bin/dolphin --daemon\n"));
    }

    #[test]
    fn nur_der_eigene_eintrag_geht() {
        let out = without_own_entry(FILE);
        assert_eq!(out, "[Default Applications]\ntext/plain=org.gnome.TextEditor.desktop\n\n[Added Associations]\n");
        // a foreign default stays untouched
        let foreign = "[Default Applications]\ninode/directory=org.kde.dolphin.desktop\n";
        assert_eq!(without_own_entry(foreign), foreign);
    }
}
