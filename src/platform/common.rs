use super::Place;
use crate::i18n::{tr, trf};
use gtk::{gio, glib, prelude::*};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Running inside a Flatpak sandbox?
pub fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// The source tree the program runs from in development (`<source>/target/<profile>/yotun-files`),
/// found from the program's own path. Packages (AppImage, Flatpak, installed) never have one – and
/// no build path is compiled into the program.
pub fn source_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.parent()?.parent()?;
    (dir.join("Cargo.toml").is_file() && dir.join("packaging").is_dir()).then(|| dir.to_path_buf())
}

/// An external program of the system (git, pdftoppm, ffprobe, unzip …). Inside the Flatpak the
/// sandbox does not contain them: they are started on the host via `flatpak-spawn --host`, so the
/// previews, Git markers and archives work there too.
pub fn host_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    if in_flatpak() {
        let mut c = std::process::Command::new("flatpak-spawn");
        c.arg("--host").arg(program);
        c
    } else {
        std::process::Command::new(program)
    }
}

pub fn config_dir() -> PathBuf {
    // YOTUN_FILES_KONFIG: own directory for test runs, so that "Recently visited" stays clean
    match std::env::var_os("YOTUN_FILES_KONFIG") {
        Some(dir) => PathBuf::from(dir),
        None => glib::user_config_dir().join("yotun-files"),
    }
}

/// Moves to the system trash (restorable).
pub fn trash(path: &Path) -> Result<(), String> {
    gio::File::for_path(path)
        .trash(gio::Cancellable::NONE)
        .map_err(|e| e.message().to_string())
}

/// Opens with the default application.
pub fn open_default(path: &Path) -> Result<(), String> {
    let uri = gio::File::for_path(path).uri();
    gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
        .map_err(|e| e.message().to_string())
}

/// Mounted drives: USB, second disks, connected network drives.
pub fn mounts() -> Vec<Place> {
    gio::VolumeMonitor::get()
        .mounts()
        .into_iter()
        .filter_map(|m| {
            let path = m.root().path()?;
            let remote = path.to_string_lossy().contains("/gvfs/");
            Some(Place {
                name: m.name().to_string(),
                path,
                icon: if remote { "folder-remote-symbolic" } else { "drive-removable-media-symbolic" },
            })
        })
        .collect()
}

pub type MountWatch = gio::VolumeMonitor;

/// Calls `changed` as soon as a drive comes or goes. The return value must be kept.
pub fn watch_mounts(changed: impl Fn() + 'static) -> MountWatch {
    let monitor = gio::VolumeMonitor::get();
    let changed = Rc::new(changed);
    let c = changed.clone();
    monitor.connect_mount_added(move |_, _| c());
    let c = changed.clone();
    monitor.connect_mount_removed(move |_, _| c());
    monitor.connect_mount_changed(move |_, _| changed());
    monitor
}

/// Connects a network drive (smb://, sftp://, ftp://, dav://) and returns the local path.
/// `operation` asks for user and password (the application's own dialog). For a bare server
/// address (“sftp://name/”) the server's home folder is opened rather than its root.
pub fn connect_server(
    uri: &str,
    operation: &gio::MountOperation,
    done: impl FnOnce(Result<PathBuf, String>) + 'static,
) {
    let file = gio::File::for_uri(uri);
    let bare = file.path_segments_empty();
    let target = file.clone();
    file.mount_enclosing_volume(
        gio::MountMountFlags::NONE,
        Some(operation),
        gio::Cancellable::NONE,
        move |result| {
            let ok = match result {
                Ok(()) => true,
                Err(e) if e.matches(gio::IOErrorEnum::AlreadyMounted) => true,
                Err(e) => {
                    done(Err(trf("Connection failed: {error}", &[("error", &e.message())])));
                    return;
                }
            };
            if ok {
                // bare address: the home folder the server reports (sftp), otherwise its root
                let home = if bare {
                    target
                        .find_enclosing_mount(gio::Cancellable::NONE)
                        .ok()
                        .and_then(|m| m.default_location().path())
                } else {
                    None
                };
                match home.or_else(|| target.path()) {
                    Some(path) => done(Ok(path)),
                    None => done(Err(
                        tr("Connected, but without a local path (gvfs-fuse service missing?)").into(),
                    )),
                }
            }
        },
    );
}

/// The local path of a connected server (None if it is not connected).
pub fn server_mount_path(uri: &str) -> Option<PathBuf> {
    let root = server_root(uri);
    gio::VolumeMonitor::get()
        .mounts()
        .into_iter()
        .find(|m| server_root(&m.root().uri()) == root)
        .and_then(|m| m.root().path())
}

/// Disconnects a server.
pub fn disconnect_server(uri: &str, done: impl FnOnce(Result<(), String>) + 'static) {
    let root = server_root(uri);
    let Some(mount) = gio::VolumeMonitor::get().mounts().into_iter().find(|m| server_root(&m.root().uri()) == root) else {
        done(Ok(()));
        return;
    };
    mount.unmount_with_operation(gio::MountUnmountFlags::NONE, gio::MountOperation::NONE, gio::Cancellable::NONE, move |r| {
        done(r.map_err(|e| e.message().to_string()))
    });
}

/// “sftp://user@host:22/some/path” → “sftp://host” (what identifies a connection).
fn server_root(uri: &str) -> String {
    let (scheme, rest) = uri.split_once("://").unwrap_or(("", uri));
    let host = rest.split('/').next().unwrap_or("");
    let host = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    format!("{}://{}", scheme.to_lowercase(), host.to_lowercase())
}

trait PathSegments {
    fn path_segments_empty(&self) -> bool;
}

impl PathSegments for gio::File {
    /// “sftp://name/” or “sftp://name” – no folder given.
    fn path_segments_empty(&self) -> bool {
        let uri = self.uri();
        let rest = uri.split_once("://").map(|(_, r)| r.to_string()).unwrap_or_default();
        rest.split_once('/').map(|(_, p)| p.trim_matches('/').is_empty()).unwrap_or(true)
    }
}

// ---- Favorites file: one line per folder, "file:///path display name" ----

pub(super) fn read_bookmarks(file: &Path) -> Vec<Place> {
    let Ok(text) = std::fs::read_to_string(file) else { return vec![] };
    text.lines()
        .filter_map(|line| {
            let (uri, label) = match line.split_once(' ') {
                Some((u, l)) => (u, Some(l)),
                None => (line, None),
            };
            if !uri.starts_with("file://") {
                return None; // network bookmarks come later
            }
            let path = glib::filename_from_uri(uri).ok()?.0;
            let name = label
                .map(str::to_string)
                .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| path.display().to_string());
            Some(Place { name, path, icon: "folder-symbolic" })
        })
        .collect()
}

pub(super) fn add_bookmark_to(file: &Path, dir: &Path) -> Result<(), String> {
    if read_bookmarks(file).iter().any(|p| p.path == dir) {
        return Ok(());
    }
    let uri = glib::filename_to_uri(dir, None).map_err(|e| e.message().to_string())?;
    let mut text = std::fs::read_to_string(file).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&uri);
    text.push('\n');
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(file, text).map_err(|e| e.to_string())
}

pub(super) fn remove_bookmark_from(file: &Path, dir: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let kept: String = text
        .lines()
        .filter(|line| {
            let uri = line.split(' ').next().unwrap_or("");
            glib::filename_from_uri(uri).map(|(p, _)| p != dir).unwrap_or(true)
        })
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(file, kept).map_err(|e| e.to_string())
}

// ---- Preview via system tools ----

pub fn cache_dir() -> PathBuf {
    glib::user_cache_dir().join("yotun-files")
}

fn run_tool(program: &str, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let out = host_command(program)
        .args(args)
        .output()
        .map_err(|e| trf("{program} not available: {error}", &[("program", &program), ("error", &e)]))?;
    if !out.status.success() {
        return Err(format!("{program}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// First PDF page as PNG (`pdftoppm`), longest edge `size` pixels.
pub fn render_pdf_page(pdf: &Path, png: &Path, size: u32) -> Result<(), String> {
    let prefix = png.with_extension("");
    let size = size.to_string();
    run_tool(
        "pdftoppm",
        &["-png".as_ref(), "-singlefile".as_ref(), "-f".as_ref(), "1".as_ref(), "-l".as_ref(), "1".as_ref(),
          "-scale-to".as_ref(), size.as_ref(), pdf.as_os_str(), prefix.as_os_str()],
    )?;
    Ok(())
}

/// Raw output of `pdfinfo` (pages, title, author …).
pub fn pdf_info(pdf: &Path) -> Result<String, String> {
    run_tool("pdfinfo", &[pdf.as_os_str()])
}

/// Raw output of `ffprobe` (duration, resolution, codecs).
pub fn media_info(file: &Path) -> Result<String, String> {
    run_tool(
        "ffprobe",
        &["-v".as_ref(), "error".as_ref(), "-show_entries".as_ref(),
          "format=duration:stream=codec_type,codec_name,width,height".as_ref(),
          "-of".as_ref(), "default=noprint_wrappers=1".as_ref(), file.as_os_str()],
    )
}

/// File type (MIME type). First by name; if that is uncertain, the system looks into the first
/// 4 kB. (Without content, GIO otherwise reports "empty file" for uncertain extensions.)
pub fn content_type(path: &Path, size: u64) -> String {
    content_type_ext(path, size, true)
}

/// Like `content_type`, but `look_inside = false` only guesses by name (for network drives).
pub fn content_type_ext(path: &Path, size: u64, look_inside: bool) -> String {
    let (by_name, uncertain) = gio::content_type_guess(Some(path), &[]);
    if !look_inside {
        return if by_name == "application/x-zerosize" && size > 0 {
            "application/octet-stream".into()
        } else {
            by_name.to_string()
        };
    }
    let zero = by_name == "application/x-zerosize";
    if size == 0 || !(uncertain || zero) {
        return if zero && size > 0 { "application/octet-stream".into() } else { by_name.to_string() };
    }
    let mut head = vec![0u8; 4096];
    let n = std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
        .unwrap_or(0);
    if n == 0 {
        return "application/octet-stream".into();
    }
    gio::content_type_guess(Some(path), &head[..n]).0.to_string()
}

/// All PDF pages as PNG (`pdftoppm`) with `dpi` dots per inch: `<prefix>-01.png` …
pub fn render_pdf_pages(pdf: &Path, prefix: &Path, dpi: u32) -> Result<(), String> {
    let dpi = dpi.to_string();
    run_tool(
        "pdftoppm",
        &["-png".as_ref(), "-r".as_ref(), dpi.as_ref(), pdf.as_os_str(), prefix.as_os_str()],
    )?;
    Ok(())
}

// ---- Open with, terminal, link ----

/// Applications that fit this file type (recommended ones first).
pub fn apps_for(content_type: &str) -> Vec<gio::AppInfo> {
    // the same application with two launchers (e.g. own launcher next to the system one) only once
    let mut apps: Vec<gio::AppInfo> = Vec::new();
    for app in gio::AppInfo::recommended_for_type(content_type).into_iter().chain(gio::AppInfo::all_for_type(content_type)) {
        if !apps.iter().any(|a| a.id() == app.id() || a.display_name() == app.display_name()) {
            apps.push(app);
        }
    }
    apps
}

pub fn launch_with(app: &gio::AppInfo, paths: &[PathBuf]) -> Result<(), String> {
    let files: Vec<gio::File> = paths.iter().map(gio::File::for_path).collect();
    app.launch(&files, None::<&gio::AppLaunchContext>).map_err(|e| e.message().to_string())
}

/// Opens a terminal in the folder: first $TERMINAL, then common terminals.
pub fn open_terminal(dir: &Path) -> Result<(), String> {
    let d = dir.to_string_lossy().into_owned();
    let mut tries: Vec<(String, Vec<String>)> = Vec::new();
    if let Ok(t) = std::env::var("TERMINAL") {
        tries.push((t, vec![]));
    }
    tries.extend([
        ("gnome-terminal".into(), vec![format!("--working-directory={d}")]),
        ("kgx".into(), vec![format!("--working-directory={d}")]),
        ("ptyxis".into(), vec!["--working-directory".into(), d.clone()]),
        ("konsole".into(), vec!["--workdir".into(), d.clone()]),
        ("xfce4-terminal".into(), vec![format!("--working-directory={d}")]),
        ("x-terminal-emulator".into(), vec![]),
    ]);
    for (program, args) in tries {
        if host_command(&program).args(&args).current_dir(dir).spawn().is_ok() {
            return Ok(());
        }
    }
    Err(tr("No terminal found.").into())
}

/// Trash of the home folder.
pub fn trash_dir() -> PathBuf {
    glib::user_data_dir().join("Trash")
}

/// Ejects a drive (USB stick) or unmounts it (network drive, second disk).
pub fn eject(path: &Path, parent: &gtk::Window, done: impl FnOnce(Result<(), String>) + 'static) {
    let mount = gio::VolumeMonitor::get()
        .mounts()
        .into_iter()
        .find(|m| m.root().path().as_deref() == Some(path));
    let Some(mount) = mount else {
        done(Err(tr("Drive not found.").into()));
        return;
    };
    let operation = gtk::MountOperation::new(Some(parent));
    let finish = move |r: Result<(), glib::Error>| done(r.map_err(|e| e.message().to_string()));
    if mount.can_eject() {
        mount.eject_with_operation(gio::MountUnmountFlags::NONE, Some(&operation), gio::Cancellable::NONE, finish);
    } else {
        mount.unmount_with_operation(gio::MountUnmountFlags::NONE, Some(&operation), gio::Cancellable::NONE, finish);
    }
}

/// Mounts an archive as a folder (GVfs "archive://") and returns the local path.
pub fn open_archive_as_folder(archive: &Path, parent: &gtk::Window, done: impl FnOnce(Result<PathBuf, String>) + 'static) {
    let uri = gio::File::for_path(archive).uri();
    let escaped = glib::Uri::escape_string(&uri, None, false);
    let file = gio::File::for_uri(&format!("archive://{escaped}/"));
    if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
        eprintln!("Archive: {} → {}", archive.display(), file.uri());
    }
    let operation = gtk::MountOperation::new(Some(parent));
    let target = file.clone();
    file.mount_enclosing_volume(gio::MountMountFlags::NONE, Some(&operation), gio::Cancellable::NONE, move |result| {
        if let Err(e) = result {
            if !e.matches(gio::IOErrorEnum::AlreadyMounted) {
                done(Err(trf("The archive cannot be opened: {error}", &[("error", &e.message())])));
                return;
            }
        }
        // GVfs only gives the local path for the double-encoded form of the address
        // (that is how it appears in the mount folder: "archive:host=file%253A…").
        let double = glib::Uri::escape_string(&escaped, None, false);
        let path = gio::File::for_uri(&format!("archive://{double}/"))
            .path()
            .or_else(|| target.find_enclosing_mount(gio::Cancellable::NONE).ok().and_then(|m| m.root().path()));
        match path {
            Some(p) => done(Ok(p)),
            None => done(Err(tr("Archive mounted, but without a local path (gvfs-fuse missing?)").into())),
        }
    });
}

/// Readable name for a GVfs mount folder: "archive:host=file%253A…probe.zip" → "probe.zip",
/// "smb-share:server=nas,share=fotos" → "fotos on nas". Otherwise unchanged.
pub fn pretty_component(name: &str) -> String {
    let decode = |s: &str| glib::Uri::unescape_string(s, None::<&str>).map(|g| g.to_string()).unwrap_or_else(|| s.to_string());
    if let Some(host) = name.strip_prefix("archive:host=") {
        // the archive address is encoded several times over (the file name in it once more):
        // decode until nothing changes, then take the file name
        let mut inner = host.to_string();
        for _ in 0..4 {
            let next = decode(&inner);
            if next == inner {
                break;
            }
            inner = next;
        }
        return inner.rsplit('/').next().unwrap_or(&inner).to_string();
    }
    if name.contains(":server=") {
        let field = |k: &str| name.split(',').find_map(|p| p.split_once('=').filter(|(a, _)| a.ends_with(k)).map(|(_, v)| v.to_string()));
        let server = field("server").unwrap_or_default();
        return match field("share") {
            Some(share) => trf("{share} on {server}", &[("share", &share), ("server", &server)]),
            None => server,
        };
    }
    name.to_string()
}

/// Readable name of a GVfs mount folder: “sftp:host=nas,user=alex” → “nas”, archives and
/// Windows shares as `pretty_component` names them.
fn mount_name(raw: &str) -> String {
    if !raw.starts_with("archive:") {
        if let Some(host) = raw.split(',').find_map(|p| p.split_once(":host=").map(|(_, h)| h)) {
            return host.to_string();
        }
    }
    pretty_component(raw)
}

/// Is the path inside a GVfs mount folder? Then: (mount folder, readable name, archive?)
pub fn gvfs_root(path: &Path) -> Option<(PathBuf, String, bool)> {
    let comps: Vec<_> = path.components().collect();
    // /run/user/<uid>/gvfs/<mount>/…
    if comps.len() >= 6 && comps[1].as_os_str() == "run" && comps[2].as_os_str() == "user" && comps[4].as_os_str() == "gvfs" {
        let root: PathBuf = comps[..6].iter().collect();
        let raw = comps[5].as_os_str().to_string_lossy().into_owned();
        return Some((root, mount_name(&raw), raw.starts_with("archive:")));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::pretty_component;

    #[test]
    fn lesbare_namen() {
        assert_eq!(
            pretty_component("archive:host=file%253A%252F%252F%252Fhome%252Fuser%252Fprobe.zip"),
            "probe.zip"
        );
        assert_eq!(pretty_component("smb-share:server=nas,share=fotos"), "fotos on nas");
        assert_eq!(pretty_component("sftp:host=server,user=alice"), "sftp:host=server,user=alice");
        assert_eq!(pretty_component("Dokumente"), "Dokumente");
        assert_eq!(super::mount_name("sftp:host=nas"), "nas");
        assert_eq!(super::mount_name("ftp:host=example.org,port=2121,user=bob"), "example.org");
        assert_eq!(super::mount_name("smb-share:server=nas,share=fotos"), "fotos on nas");
    }
}

/// A still image from a video (`ffmpeg`), width `width` pixels. First at 3 s, for short
/// videos from the start.
pub fn render_video_frame(video: &Path, png: &Path, width: u32) -> Result<(), String> {
    let scale = format!("scale={width}:-2");
    for at in ["3", "0"] {
        let ok = host_command("ffmpeg")
            .args(["-v", "error", "-y", "-ss", at, "-i"])
            .arg(video)
            .args(["-frames:v", "1", "-vf", &scale])
            .arg(png)
            .status()
            .map_err(|e| trf("{program} not available: {error}", &[("program", &"ffmpeg"), ("error", &e)]))?
            .success();
        if ok && png.metadata().map(|m| m.len() > 0).unwrap_or(false) {
            return Ok(());
        }
    }
    Err(tr("No still image from the video").into())
}
