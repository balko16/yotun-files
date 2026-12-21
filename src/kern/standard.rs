//! The user's default file manager for folders, as written in `mimeapps.list` (freedesktop).
//! Only the entry of Yotun Files itself is ever removed; everything else stays as it is.

/// Desktop id of Yotun Files.
pub const ID: &str = "io.github.balko16.yotun-files.desktop";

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
    fn nur_der_eigene_eintrag_geht() {
        let out = without_own_entry(FILE);
        assert_eq!(out, "[Default Applications]\ntext/plain=org.gnome.TextEditor.desktop\n\n[Added Associations]\n");
        // a foreign default stays untouched
        let foreign = "[Default Applications]\ninode/directory=org.kde.dolphin.desktop\n";
        assert_eq!(without_own_entry(foreign), foreign);
    }
}
