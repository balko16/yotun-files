use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// An entry in a folder, as the list needs it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_link: bool,
    /// Size in bytes; 0 for folders (folder size is only computed on request).
    pub size: u64,
    /// Modification time in seconds since 1970.
    pub modified: Option<i64>,
    /// Creation time in seconds since 1970 (not every file system has it).
    pub created: Option<i64>,
    /// Permissions (Unix bits 0o777); none on Windows.
    pub mode: Option<u32>,
    /// Owner id; `platform::owner_name` provides the name.
    pub owner: Option<u32>,
    pub hidden: bool,
}

fn secs(t: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
}

/// Reads a folder. Entries that vanish while reading are skipped silently.
pub fn read_dir(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(link_meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let is_link = link_meta.file_type().is_symlink();
        // Links show the details of their target; if the target is gone, those of the link.
        let meta = if is_link {
            std::fs::metadata(&path).unwrap_or_else(|_| link_meta.clone())
        } else {
            link_meta
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        let is_dir = meta.is_dir();
        out.push(Entry {
            hidden: crate::platform::is_hidden(&name, &meta),
            name,
            path,
            is_dir,
            is_link,
            size: if is_dir { 0 } else { meta.len() },
            modified,
            created: secs(meta.created()),
            mode: crate::platform::mode_of(&meta),
            owner: crate::platform::owner_of(&meta),
        });
    }
    Ok(out)
}

/// A single path as an entry (e.g. "Information" on the current folder).
pub fn stat(path: &Path) -> std::io::Result<Entry> {
    let link_meta = std::fs::symlink_metadata(path)?;
    let is_link = link_meta.file_type().is_symlink();
    let meta = if is_link { std::fs::metadata(path).unwrap_or(link_meta) } else { link_meta };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64);
    Ok(Entry {
        hidden: crate::platform::is_hidden(&name, &meta),
        name,
        path: path.to_path_buf(),
        is_dir: meta.is_dir(),
        is_link,
        size: if meta.is_dir() { 0 } else { meta.len() },
        modified,
        created: secs(meta.created()),
        mode: crate::platform::mode_of(&meta),
        owner: crate::platform::owner_of(&meta),
    })
}
