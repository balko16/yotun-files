use super::{common, Place};
use crate::i18n::tr;
use gtk::glib;
use std::path::{Path, PathBuf};

pub fn is_hidden(name: &str, _meta: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

/// The same file as the bookmarks of the GTK file dialogs ("Save as …"):
/// a favorite here also appears there and vice versa.
fn bookmarks_file() -> PathBuf {
    // inside the Flatpak the config directory is the app's own (~/.var/app/…): the favorites are
    // the system's, so read the user's real ~/.config there
    let config = if common::in_flatpak() { glib::home_dir().join(".config") } else { glib::user_config_dir() };
    config.join("gtk-3.0").join("bookmarks")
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
    let mut out = vec![Place {
        name: tr("Home").into(),
        path: home.clone(),
        icon: "user-home-symbolic",
    }];
    let special = [
        (glib::UserDirectory::Desktop, "user-desktop-symbolic"),
        (glib::UserDirectory::Documents, "folder-documents-symbolic"),
        (glib::UserDirectory::Downloads, "folder-download-symbolic"),
        (glib::UserDirectory::Pictures, "folder-pictures-symbolic"),
        (glib::UserDirectory::Music, "folder-music-symbolic"),
        (glib::UserDirectory::Videos, "folder-videos-symbolic"),
    ];
    for (kind, icon) in special {
        if let Some(path) = glib::user_special_dir(kind) {
            if path != home && path.is_dir() {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.push(Place { name, path, icon });
            }
        }
    }
    out.push(Place { name: tr("File System").into(), path: "/".into(), icon: "drive-harddisk-symbolic" });
    out
}

pub fn copy_symlink(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(std::fs::read_link(src)?, dst)
}

/// Permissions like `ls -l`: "rwxr-xr-x".
pub fn permissions_text(meta: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode();
    let mut s = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    Some(s)
}

/// Permission bits of a file (for the "Permissions" column).
pub fn mode_of(meta: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(meta.permissions().mode() & 0o777)
}

/// Owner id of a file (for the "Owner" column).
pub fn owner_of(meta: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    Some(meta.uid())
}

/// Permission bits as text like `ls -l`: "rwxr-xr-x".
pub fn mode_text(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    s
}

thread_local! {
    static OWNER_NAMES: std::cell::RefCell<std::collections::HashMap<u32, String>> = Default::default();
}

/// User name for the id (looked up once, then remembered).
pub fn owner_name(uid: u32) -> String {
    OWNER_NAMES.with(|m| {
        m.borrow_mut().entry(uid).or_insert_with(|| name_from("/etc/passwd", uid)).clone()
    })
}

/// Are both on the same drive? (Then dragging = moving, otherwise copying.)
pub fn same_device(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev(),
        _ => false,
    }
}

/// Do both paths name the very same file? (On drives that ignore upper/lower case, e.g. FAT
/// USB sticks or SMB shares, "foto.jpg" and "Foto.jpg" are one file.)
pub fn same_entry(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => false,
    }
}

/// Is the path on a network or remote drive (SMB, NFS, SFTP via GVfs/FUSE, …)?
/// There, files are not read into and no thumbnails are created.
pub fn is_remote(path: &Path) -> bool {
    std::fs::read_to_string("/proc/self/mounts")
        .map(|m| remote_in_mounts(&m, path))
        .unwrap_or(false)
}

fn remote_in_mounts(mounts: &str, path: &Path) -> bool {
    const REMOTE: [&str; 11] = [
        "nfs", "nfs4", "cifs", "smb3", "smbfs", "fuse.sshfs", "fuse.gvfsd-fuse", "fuse.rclone", "9p", "davfs", "fuse.s3fs",
    ];
    // the longest matching mount point decides
    mounts
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (_, point, fstype) = (f.next()?, f.next()?, f.next()?);
            let point = point.replace("\\040", " ");
            path.starts_with(&point).then_some((point.len(), fstype.to_string()))
        })
        .max_by_key(|(len, _)| *len)
        .is_some_and(|(_, fstype)| REMOTE.contains(&fstype.as_str()))
}

#[cfg(test)]
mod tests {
    use super::remote_in_mounts;
    use std::path::Path;

    #[test]
    fn netzlaufwerke_erkennen() {
        let m = "/dev/nvme0n1p2 / ext4 rw 0 0\n\
                 gvfsd-fuse /run/user/1000/gvfs fuse.gvfsd-fuse rw 0 0\n\
                 //nas/daten /mnt/nas cifs rw 0 0\n\
                 /dev/sdb1 /mnt/nas/usb ext4 rw 0 0\n";
        assert!(!remote_in_mounts(m, Path::new("/home/user")));
        assert!(remote_in_mounts(m, Path::new("/run/user/1000/gvfs/smb-share:server=x,share=y/a")));
        assert!(remote_in_mounts(m, Path::new("/mnt/nas/fotos")));
        assert!(!remote_in_mounts(m, Path::new("/mnt/nas/usb/bild.jpg")), "the longest mount point counts");
    }
}

pub fn make_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Permissions and ownership of a file, for the information window.
pub struct Rights {
    /// The nine permission bits (rwxrwxrwx).
    pub mode: u32,
    pub owner: String,
    pub group: String,
    /// May the logged-in user change the permissions (they are the owner)?
    pub mine: bool,
}

extern "C" {
    fn geteuid() -> u32;
}

fn name_from(file: &str, id: u32) -> String {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                let f: Vec<&str> = l.split(':').collect();
                (f.len() > 2 && f[2] == id.to_string()).then(|| f[0].to_string())
            })
        })
        .unwrap_or_else(|| id.to_string())
}

pub fn rights(meta: &std::fs::Metadata) -> Option<Rights> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let me = unsafe { geteuid() };
    Some(Rights {
        mode: meta.permissions().mode() & 0o777,
        owner: name_from("/etc/passwd", meta.uid()),
        group: name_from("/etc/group", meta.gid()),
        mine: meta.uid() == me,
    })
}

pub fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let current = std::fs::metadata(path)?.permissions().mode();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode((current & !0o777) | (mode & 0o777)))
}
