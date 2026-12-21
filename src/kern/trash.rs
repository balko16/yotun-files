//! Trash following the freedesktop rules (`~/.local/share/Trash`): `files/` holds the files,
//! `info/<name>.trashinfo` the original location and the deletion date.
//! The trash of the home folder is shown; trash folders on USB sticks
//! (`.Trash-1000`) will be added later.

use crate::i18n::tr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Trashed {
    /// The file in the trash.
    pub file: PathBuf,
    /// Where it was before (including the name).
    pub origin: Option<PathBuf>,
    pub deleted: Option<String>,
}

pub fn list(trash: &Path) -> io::Result<Vec<Trashed>> {
    let mut out = Vec::new();
    for item in fs::read_dir(trash.join("files"))? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        let info = fs::read_to_string(trash.join("info").join(format!("{name}.trashinfo"))).unwrap_or_default();
        let (origin, deleted) = parse_info(&info);
        out.push(Trashed { file: item.path(), origin, deleted });
    }
    Ok(out)
}

/// `Path=` is URL-encoded (spaces as %20 etc.).
pub fn parse_info(text: &str) -> (Option<PathBuf>, Option<String>) {
    let mut origin = None;
    let mut deleted = None;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Path=") {
            origin = Some(PathBuf::from(percent_decode(v)));
        } else if let Some(v) = line.strip_prefix("DeletionDate=") {
            deleted = Some(v.to_string());
        }
    }
    (origin, deleted)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // on bytes, not on the text: a raw non-ASCII letter after "%" must not split a character
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn info_file(trash: &Path, file: &Path) -> PathBuf {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    trash.join("info").join(format!("{name}.trashinfo"))
}

/// Puts it back at the old location (missing folders are created; if the name is taken there,
/// the file is called "Name (2)"). Returns the new path.
pub fn restore(trash: &Path, file: &Path) -> io::Result<PathBuf> {
    let info = fs::read_to_string(info_file(trash, file)).unwrap_or_default();
    let (origin, _) = parse_info(&info);
    let origin = origin.ok_or_else(|| io::Error::other(tr("original location unknown")))?;
    let dir = origin.parent().ok_or_else(|| io::Error::other(tr("original location unknown")))?;
    fs::create_dir_all(dir)?;
    let name = origin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let target = crate::kern::ops::unique_target(dir, &name);
    fs::rename(file, &target)?;
    let _ = fs::remove_file(info_file(trash, file));
    Ok(target)
}

/// Delete for good – cannot be restored.
pub fn delete(trash: &Path, file: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(file)?;
    if meta.is_dir() {
        fs::remove_dir_all(file)?;
    } else {
        fs::remove_file(file)?;
    }
    let _ = fs::remove_file(info_file(trash, file));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kaputte_info_stuerzt_nicht_ab() {
        // unescaped non-ASCII right after "%", "%" at the very end, and a broken escape
        let (o, _) = parse_info("Path=/home/u/50%ä.txt");
        assert_eq!(o, Some(PathBuf::from("/home/u/50%ä.txt")));
        let (o, _) = parse_info("Path=/a%");
        assert_eq!(o, Some(PathBuf::from("/a%")));
        let (o, _) = parse_info("Path=/a%zz%41");
        assert_eq!(o, Some(PathBuf::from("/a%zzA")));
    }

    #[test]
    fn info_lesen() {
        let (o, d) = parse_info("[Trash Info]\nPath=/home/user/My%20Folder/a%C3%A4.txt\nDeletionDate=2026-12-20T13:00:00\n");
        assert_eq!(o, Some(PathBuf::from("/home/user/My Folder/aä.txt")));
        assert_eq!(d.as_deref(), Some("2026-12-20T13:00:00"));
    }

    #[test]
    fn wiederherstellen_und_loeschen() {
        let base = std::env::temp_dir().join(format!("yotun-files-trash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let trash = base.join("Trash");
        fs::create_dir_all(trash.join("files")).unwrap();
        fs::create_dir_all(trash.join("info")).unwrap();
        let origin = base.join("weg/unter/datei.txt");
        fs::write(trash.join("files/datei.txt"), "x").unwrap();
        fs::write(
            trash.join("info/datei.txt.trashinfo"),
            format!("[Trash Info]\nPath={}\nDeletionDate=2026-12-20T13:00:00\n", origin.display()),
        )
        .unwrap();
        fs::write(trash.join("files/weg.txt"), "y").unwrap();
        assert_eq!(list(&trash).unwrap().len(), 2);
        let back = restore(&trash, &trash.join("files/datei.txt")).unwrap();
        assert_eq!(back, origin);
        assert!(origin.exists(), "folder created again, file back");
        assert!(!trash.join("info/datei.txt.trashinfo").exists());
        delete(&trash, &trash.join("files/weg.txt")).unwrap();
        assert!(list(&trash).unwrap().is_empty());
    }
}
