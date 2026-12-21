//! Packing and unpacking archives with the system tools (zip/unzip, tar, 7z).
//! Runs in a background thread; the result is a text for the status bar.

use crate::i18n::tr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Zip,
    Tar,
    SevenZip,
}

/// Archive kind by name (also .tar.gz, .tgz, .tar.xz …).
pub fn kind_of(name: &str) -> Option<Kind> {
    let n = name.to_lowercase();
    if n.ends_with(".zip") || n.ends_with(".jar") {
        Some(Kind::Zip)
    } else if [".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tar.xz", ".txz", ".tar.zst"]
        .iter()
        .any(|e| n.ends_with(e))
    {
        Some(Kind::Tar)
    } else if [".7z", ".rar"].iter().any(|e| n.ends_with(e)) {
        Some(Kind::SevenZip)
    } else {
        None
    }
}

/// Folder name without the archive extension: "fotos.tar.gz" → "fotos".
pub fn stem(name: &str) -> String {
    let lower = name.to_lowercase();
    for ext in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz", ".tbz2", ".txz", ".tar", ".zip", ".jar", ".7z", ".rar"] {
        if lower.ends_with(ext) {
            return name[..name.len() - ext.len()].to_string();
        }
    }
    name.to_string()
}

/// One entry of an archive's table of contents: path inside the archive, size (if known),
/// whether it is a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub path: String,
    pub size: Option<u64>,
    pub is_dir: bool,
}

/// Reads the table of contents without unpacking (unzip -l, tar -tv, 7z l -slt).
pub fn list(archive: &Path) -> io::Result<Vec<Listed>> {
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = kind_of(&name).ok_or_else(|| io::Error::other(tr("not a known archive")))?;
    let mut cmd = match kind {
        Kind::Zip => {
            let mut c = crate::platform::host_command("unzip");
            c.arg("-l").arg("-qq").arg(archive);
            c
        }
        Kind::Tar => {
            let mut c = crate::platform::host_command("tar");
            c.arg("-tvf").arg(archive);
            c
        }
        Kind::SevenZip => {
            let mut c = crate::platform::host_command("7z");
            c.arg("l").arg("-slt").arg("-ba").arg(archive);
            c
        }
    };
    let out = cmd.output().map_err(|e| io::Error::other(format!("{}: {e}", cmd.get_program().to_string_lossy())))?;
    if !out.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(match kind {
        Kind::Zip => parse_unzip(&text),
        Kind::Tar => parse_tar(&text),
        Kind::SevenZip => parse_7z(&text),
    })
}

/// The rest of a line after `n` whitespace-separated fields (names may contain spaces).
fn after_fields(line: &str, n: usize) -> Option<(Vec<&str>, &str)> {
    let mut fields = Vec::new();
    let mut rest = line.trim_start();
    for _ in 0..n {
        let end = rest.find(char::is_whitespace)?;
        fields.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    Some((fields, rest))
}

/// "   1234  2026-12-20 17:34   folder/name.txt"
fn parse_unzip(text: &str) -> Vec<Listed> {
    text.lines()
        .filter_map(|l| after_fields(l, 3))
        .filter(|(_, name)| !name.is_empty())
        .map(|(f, name)| Listed {
            path: name.trim_end_matches('/').to_string(),
            size: f[0].parse().ok(),
            is_dir: name.ends_with('/'),
        })
        .collect()
}

/// "-rw-r--r-- user/group 1234 2026-12-20 17:34 folder/name.txt"
fn parse_tar(text: &str) -> Vec<Listed> {
    text.lines()
        .filter_map(|l| after_fields(l, 5))
        .filter(|(_, name)| !name.is_empty())
        .map(|(f, name)| Listed {
            // symbolic links: "name -> target"
            path: name.split(" -> ").next().unwrap_or(name).trim_end_matches('/').to_string(),
            size: f[2].parse().ok(),
            is_dir: f[0].starts_with('d'),
        })
        .collect()
}

/// Blocks of "Path = …", "Size = …", "Folder = +/-" (or "Attributes = D…").
fn parse_7z(text: &str) -> Vec<Listed> {
    let mut out = Vec::new();
    let mut cur: Option<Listed> = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("Path = ") {
            if let Some(done) = cur.take() {
                out.push(done);
            }
            cur = Some(Listed { path: p.to_string(), size: None, is_dir: false });
        } else if let Some(c) = cur.as_mut() {
            if let Some(s) = line.strip_prefix("Size = ") {
                c.size = s.trim().parse().ok();
            } else if line == "Folder = +" || line.strip_prefix("Attributes = ").is_some_and(|a| a.starts_with('D')) {
                c.is_dir = true;
            }
        }
    }
    out.extend(cur);
    out
}

fn run(cmd: &mut Command) -> io::Result<()> {
    let out = cmd.output().map_err(|e| io::Error::other(format!("{}: {e}", cmd.get_program().to_string_lossy())))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(String::from_utf8_lossy(&out.stderr).trim().to_string()))
    }
}

/// Extracts into a new folder next to the archive (named like the archive, with "(2)" if needed).
pub fn extract(archive: &Path) -> io::Result<PathBuf> {
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let kind = kind_of(&name).ok_or_else(|| io::Error::other(tr("not a known archive")))?;
    let dir = archive.parent().ok_or_else(|| io::Error::other(tr("no folder")))?;
    let target = crate::kern::ops::unique_target(dir, &stem(&name));
    std::fs::create_dir(&target)?;
    let result = match kind {
        Kind::Zip => run(crate::platform::host_command("unzip").arg("-q").arg(archive).arg("-d").arg(&target)),
        Kind::Tar => run(crate::platform::host_command("tar").arg("-xf").arg(archive).arg("-C").arg(&target)),
        Kind::SevenZip => run(crate::platform::host_command("7z").arg("x").arg("-y").arg(archive).arg(format!("-o{}", target.display()))),
    };
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&target);
    }
    result.map(|_| target)
}

/// Packs the sources (from one common folder) into a ZIP in the same folder.
pub fn pack_zip(sources: &[PathBuf], zip_name: &str) -> io::Result<PathBuf> {
    let dir = sources.first().and_then(|s| s.parent()).ok_or_else(|| io::Error::other(tr("nothing selected")))?;
    pack_zip_into(sources, dir, zip_name)
}

/// Suggested archive name: one item → its name ("Fotos" for "Fotos/", "Bericht" for "Bericht.pdf"),
/// several → the name of the folder they are in.
pub fn suggested_name(sources: &[PathBuf]) -> String {
    match sources {
        [one] => {
            let name = one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if one.is_dir() {
                name
            } else {
                stem(&name).rsplit_once('.').map(|(s, _)| s.to_string()).filter(|s| !s.is_empty()).unwrap_or(stem(&name))
            }
        }
        _ => sources
            .first()
            .and_then(|s| s.parent())
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| tr("Archive").to_string()),
    }
}

/// Packs the sources (from one common folder) into a ZIP in `target_dir` (a free name: "(2)" if taken).
pub fn pack_zip_into(sources: &[PathBuf], target_dir: &Path, zip_name: &str) -> io::Result<PathBuf> {
    let dir = sources.first().and_then(|s| s.parent()).ok_or_else(|| io::Error::other(tr("nothing selected")))?;
    let name = if zip_name.to_lowercase().ends_with(".zip") { zip_name.to_string() } else { format!("{zip_name}.zip") };
    let target = crate::kern::ops::unique_target(target_dir, &name);
    let mut cmd = crate::platform::host_command("zip");
    cmd.arg("-r").arg("-q").arg("-y").arg(&target).current_dir(dir);
    for s in sources {
        if let Some(n) = s.file_name() {
            // "./name": a name starting with "-" must never be read as an option of zip
            cmd.arg(Path::new(".").join(n));
        }
    }
    run(&mut cmd).map(|_| target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inhaltsverzeichnisse_lesen() {
        let zip = "     1234  2026-12-20 17:34   Fotos/Mein Bild.jpg\n        0  2026-12-20 17:34   Fotos/\n";
        assert_eq!(
            parse_unzip(zip),
            vec![
                Listed { path: "Fotos/Mein Bild.jpg".into(), size: Some(1234), is_dir: false },
                Listed { path: "Fotos".into(), size: Some(0), is_dir: true },
            ]
        );
        let tar = "drwxr-xr-x a/b 0 2026-12-20 17:34 ordner/\n-rw-r--r-- a/b 77 2026-12-20 17:34 ordner/eine datei.txt\nlrwxrwxrwx a/b 0 2026-12-20 17:34 ordner/link -> ziel\n";
        let t = parse_tar(tar);
        assert_eq!(t.len(), 3);
        assert!(t[0].is_dir && t[0].path == "ordner");
        assert_eq!(t[1], Listed { path: "ordner/eine datei.txt".into(), size: Some(77), is_dir: false });
        assert_eq!(t[2].path, "ordner/link");
        let sz = "Path = a/b.txt\nFolder = -\nSize = 5\n\nPath = a\nFolder = +\nSize = 0\n";
        assert_eq!(parse_7z(sz), vec![
            Listed { path: "a/b.txt".into(), size: Some(5), is_dir: false },
            Listed { path: "a".into(), size: Some(0), is_dir: true },
        ]);
    }

    #[test]
    fn namen_mit_minus_sind_keine_optionen() {
        if crate::platform::host_command("zip").arg("-v").output().is_err() {
            return; // zip not installed here
        }
        let d = std::env::temp_dir().join(format!("yotun-zipminus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // zip would read these names as options (-T tests, --unzip-command runs a command)
        std::fs::write(d.join("-T"), "a").unwrap();
        std::fs::write(d.join("--unzip-command=touch geknackt"), "b").unwrap();
        let zip = pack_zip(&[d.join("-T"), d.join("--unzip-command=touch geknackt")], "paket").unwrap();
        assert!(!d.join("geknackt").exists(), "no command was run");
        let names: Vec<String> = list(&zip).unwrap().into_iter().map(|l| l.path).collect();
        assert!(names.iter().any(|n| n.ends_with("-T")), "{names:?}");
        assert!(names.iter().any(|n| n.contains("--unzip-command")), "{names:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn vorgeschlagener_name() {
        let d = std::env::temp_dir().join(format!("yotun-zipname-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Fotos")).unwrap();
        std::fs::write(d.join("Bericht.pdf"), "x").unwrap();
        assert_eq!(suggested_name(&[d.join("Bericht.pdf")]), "Bericht");
        assert_eq!(suggested_name(&[d.join("Fotos")]), "Fotos");
        let folder = d.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(suggested_name(&[d.join("Bericht.pdf"), d.join("Fotos")]), folder);
    }

    #[test]
    fn arten_und_namen() {
        assert_eq!(kind_of("Fotos.ZIP"), Some(Kind::Zip));
        assert_eq!(kind_of("a.tar.gz"), Some(Kind::Tar));
        assert_eq!(kind_of("a.7z"), Some(Kind::SevenZip));
        assert_eq!(kind_of("a.txt"), None);
        assert_eq!(stem("fotos.tar.gz"), "fotos");
        assert_eq!(stem("Bericht.zip"), "Bericht");
    }

    #[test]
    fn packen_und_entpacken() {
        if crate::platform::host_command("zip").arg("-v").output().is_err() || crate::platform::host_command("unzip").arg("-v").output().is_err() {
            return; // tools missing on this system
        }
        let d = std::env::temp_dir().join(format!("yotun-files-zip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("ordner")).unwrap();
        std::fs::write(d.join("ordner/a.txt"), "inhalt").unwrap();
        std::fs::write(d.join("b.txt"), "b").unwrap();
        let zip = pack_zip(&[d.join("ordner"), d.join("b.txt")], "paket").unwrap();
        assert_eq!(zip, d.join("paket.zip"));
        let out = extract(&zip).unwrap();
        assert_eq!(out, d.join("paket"));
        assert_eq!(std::fs::read_to_string(out.join("ordner/a.txt")).unwrap(), "inhalt");
        assert!(out.join("b.txt").exists());
    }
}
