//! Windows counterpart of `linux.rs`. Prepared (decision 20.12.2026), but not yet
//! built and not tested – the Windows port has not been commissioned yet.

use super::{common, Place};
use crate::i18n::{tr, trf};
use gtk::glib;
use std::path::{Path, PathBuf};

pub fn is_hidden(name: &str, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0 || name.starts_with('.')
}

/// Windows has no shared bookmarks file; the favorites are kept by Yotun Files itself.
fn bookmarks_file() -> PathBuf {
    common::config_dir().join("favoriten")
}

pub fn bookmarks() -> Vec<Place> {
    common::read_bookmarks(&bookmarks_file())
}

pub fn add_bookmark(dir: &Path) -> Result<(), String> {
    common::add_bookmark_to(&bookmarks_file(), dir)
}

pub fn remove_bookmark(dir: &Path) -> Result<(), String> {
    common::remove_bookmark_from(&bookmarks_file(), dir)
}

pub fn places() -> Vec<Place> {
    let home = glib::home_dir();
    let mut out = vec![Place { name: tr("Home").into(), path: home.clone(), icon: "user-home-symbolic" }];
    for kind in [
        glib::UserDirectory::Desktop,
        glib::UserDirectory::Documents,
        glib::UserDirectory::Downloads,
        glib::UserDirectory::Pictures,
    ] {
        if let Some(path) = glib::user_special_dir(kind) {
            if path != home && path.is_dir() {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                out.push(Place { name, path, icon: "folder-symbolic" });
            }
        }
    }
    for letter in b'A'..=b'Z' {
        let path = PathBuf::from(format!("{}:\\", letter as char));
        if path.exists() {
            out.push(Place { name: trf("Drive {letter}:", &[("letter", &(letter as char))]), path, icon: "drive-harddisk-symbolic" });
        }
    }
    out
}

pub fn copy_symlink(_src: &Path, _dst: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        tr("Links are not copied on Windows yet"),
    ))
}

pub fn permissions_text(meta: &std::fs::Metadata) -> Option<String> {
    Some(if meta.permissions().readonly() { tr("read only").into() } else { tr("read and write").into() })
}

/// Are both on the same drive? (Compare the drive letter.)
pub fn same_device(a: &Path, b: &Path) -> bool {
    a.components().next() == b.components().next()
}

/// Do both paths name the very same file? (Windows ignores upper/lower case.)
pub fn same_entry(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x.to_string_lossy().to_lowercase() == y.to_string_lossy().to_lowercase(),
        _ => false,
    }
}

/// Network drive? (UNC paths \\server\share; mapped drives follow with the Windows port.)
pub fn is_remote(path: &Path) -> bool {
    path.to_string_lossy().starts_with("\\\\")
}

pub fn make_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

pub struct Rights {
    pub mode: u32,
    pub owner: String,
    pub group: String,
    pub mine: bool,
}

/// Windows has no rwx permissions; the information window only shows "read only" there.
pub fn rights(_meta: &std::fs::Metadata) -> Option<Rights> {
    None
}

pub fn set_mode(_path: &Path, _mode: u32) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, tr("not available on Windows")))
}

pub fn mode_of(_meta: &std::fs::Metadata) -> Option<u32> {
    None
}

pub fn owner_of(_meta: &std::fs::Metadata) -> Option<u32> {
    None
}

pub fn mode_text(_mode: u32) -> String {
    String::new()
}

pub fn owner_name(_uid: u32) -> String {
    String::new()
}
