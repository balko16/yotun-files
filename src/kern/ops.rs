//! Copying and moving. Runs in its own thread, reports progress and asks when names
//! collide (conflict dialog):
//!
//! - **Replace** (file against file only): the new one is first written completely next to the
//!   old one, then the old one goes to the trash and the new one takes its place.
//!   If copying is aborted, the old one stays untouched.
//! - **Merge** (folder against folder only): the contents are copied in; conflicts inside are
//!   asked about again one by one. Replacing a whole folder deliberately does not exist.
//! - **Replace if newer** (file against file only): replaces only when the new one was modified
//!   later than the existing one, otherwise skips it.
//! - **Keep both / rename**: the new one gets the name typed in the dialog, or "Name (2)".
//! - **Skip**, **Cancel** (stops the whole job).
//! - "For all": applies to all further conflicts of the same kind (files or folders).

use crate::i18n::{tr, trf};
use std::fs;
use std::hash::Hasher;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Modification time of a file (none if unreadable).
pub fn modified(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Copy,
    Move,
}

pub enum Progress {
    Step { done: u64, total: u64, current: String },
    /// `placed`: what ended up where (source, target) – for "Undo".
    Finished { errors: Vec<String>, skipped: usize, cancelled: bool, placed: Vec<(PathBuf, PathBuf)> },
}

#[derive(Clone, Debug)]
pub struct Conflict {
    pub source: PathBuf,
    pub existing: PathBuf,
    pub source_is_dir: bool,
    pub existing_is_dir: bool,
}

impl Conflict {
    pub fn both_dirs(&self) -> bool {
        self.source_is_dir && self.existing_is_dir
    }
    pub fn both_files(&self) -> bool {
        !self.source_is_dir && !self.existing_is_dir
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Replace,
    /// Replace only if the new file was modified later than the existing one, otherwise skip.
    ReplaceIfNewer,
    Merge,
    KeepBoth,
    Skip,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub decision: Decision,
    pub for_all: bool,
    /// "Keep both": the name the user typed for the new one (none = "Name (2)" automatically).
    pub name: Option<String>,
}

impl Answer {
    pub fn new(decision: Decision, for_all: bool) -> Answer {
        Answer { decision, for_all, name: None }
    }
}

pub struct Options {
    /// Put replaced files in the trash (otherwise overwrite for good; only for tests).
    pub trash_replaced: bool,
    /// After copying, read every file at the target again and compare it with the original.
    pub verify: bool,
    /// Pause, resume, cancel – from the UI while the job is running.
    pub control: Arc<Control>,
}

/// Control of a running job (shared between the UI and the copy thread).
#[derive(Default)]
pub struct Control(AtomicU8);

impl Control {
    const RUN: u8 = 0;
    const PAUSE: u8 = 1;
    const CANCEL: u8 = 2;

    pub fn pause(&self) {
        let _ = self.0.compare_exchange(Self::RUN, Self::PAUSE, Ordering::SeqCst, Ordering::SeqCst);
    }
    pub fn resume(&self) {
        let _ = self.0.compare_exchange(Self::PAUSE, Self::RUN, Ordering::SeqCst, Ordering::SeqCst);
    }
    pub fn cancel(&self) {
        self.0.store(Self::CANCEL, Ordering::SeqCst);
    }
    pub fn is_paused(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::PAUSE
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::CANCEL
    }
    /// Waits as long as paused. `false` means: cancelled.
    fn checkpoint(&self) -> bool {
        while self.is_paused() {
            std::thread::sleep(Duration::from_millis(100));
        }
        !self.is_cancelled()
    }
}

fn cancelled_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, tr("cancelled"))
}

/// Free target name: "bericht.pdf" → "bericht (2).pdf" → "bericht (3).pdf" …
pub fn unique_target(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2u32..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| fs::symlink_metadata(p).is_err())
        .expect("free name")
}

/// Renames, also when only the upper/lower case changes on a drive that ignores it (the target
/// "exists" there because it is the same file): then via a temporary name in between.
pub fn rename_item(from: &Path, to: &Path) -> io::Result<()> {
    if is_case_variant(from, to) {
        let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let temp = to.with_file_name(format!(".{name}.yotun-umbenennen"));
        fs::rename(from, &temp)?;
        fs::rename(&temp, to).inspect_err(|_| {
            let _ = fs::rename(&temp, from);
        })?;
        // two names of one file (hard links): the system leaves the temporary name in place
        if fs::symlink_metadata(&temp).is_ok() && crate::platform::same_entry(&temp, to) {
            let _ = fs::remove_file(&temp);
        }
        return Ok(());
    }
    fs::rename(from, to)
}

/// Is `to` only another upper/lower case of `from`, and does the drive treat both as the same file?
/// (Hard links also share a file, but have different names – they are not meant here.)
pub fn is_case_variant(from: &Path, to: &Path) -> bool {
    let lower = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    from != to && from.parent() == to.parent() && lower(from) == lower(to) && crate::platform::same_entry(from, to)
}

/// Total size (folders recursively, links not followed).
pub fn total_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if meta.is_dir() {
        fs::read_dir(path)
            .map(|rd| rd.flatten().map(|e| total_size(&e.path())).sum())
            .unwrap_or(0)
    } else {
        meta.len()
    }
}

/// Runs a job. `report` receives the progress, `ask` is asked on every name conflict
/// (blocks until the answer is there). Always ends with `Finished`.
pub fn run(
    kind: Kind,
    sources: &[PathBuf],
    target_dir: &Path,
    options: Options,
    report: &mut dyn FnMut(Progress),
    ask: &mut dyn FnMut(&Conflict) -> Answer,
) {
    let total: u64 = sources.iter().map(|s| total_size(s)).sum();
    let mut job = Job {
        kind,
        options,
        total,
        done: 0,
        skipped: 0,
        cancelled: false,
        errors: Vec::new(),
        placed: Vec::new(),
        remembered_files: None,
        remembered_dirs: None,
        report,
        ask,
    };
    for src in sources {
        if job.cancelled || job.options.control.is_cancelled() {
            job.cancelled = true;
            break;
        }
        // also through symlinks: compared as the real paths (a target inside the source would
        // copy itself again and again)
        let real = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if target_dir.starts_with(src) || (!is_symlink(src) && real(target_dir).starts_with(real(src))) {
            job.errors.push(trf("{path}: the target lies inside this folder itself", &[("path", &src.display())]));
            continue;
        }
        if kind == Kind::Move && src.parent() == Some(target_dir) {
            continue; // already there
        }
        let Some(name) = src.file_name() else { continue };
        let result = job.place(src, &target_dir.join(name));
        job.note(src, result);
    }
    let (skipped, cancelled, errors) = (job.skipped, job.cancelled, std::mem::take(&mut job.errors));
    let placed = std::mem::take(&mut job.placed);
    (job.report)(Progress::Finished { errors, skipped, cancelled, placed });
}

struct Job<'a> {
    kind: Kind,
    options: Options,
    total: u64,
    done: u64,
    skipped: usize,
    cancelled: bool,
    /// Errors per file ("path: reason"); an error never aborts the whole job.
    errors: Vec<String>,
    placed: Vec<(PathBuf, PathBuf)>,
    remembered_files: Option<Decision>,
    remembered_dirs: Option<Decision>,
    report: &'a mut dyn FnMut(Progress),
    ask: &'a mut dyn FnMut(&Conflict) -> Answer,
}

impl Job<'_> {
    /// Records the result of a file or folder: remembers a cancel, logs errors.
    fn note(&mut self, path: &Path, result: io::Result<()>) {
        match result {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => self.cancelled = true,
            Err(e) => self.errors.push(format!("{}: {e}", path.display())),
        }
    }

    /// Places `src` under the name `dst`; asks if the name already exists.
    fn place(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        if self.cancelled {
            return Ok(());
        }
        let Ok(existing) = fs::symlink_metadata(dst) else {
            return self.plain_noted(src, dst);
        };
        let parent = dst.parent().unwrap_or(Path::new("/")).to_path_buf();
        let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Copied into the same folder: not a conflict but a duplicate (as on the Mac).
        if same_file(src, dst) {
            return self.plain_noted(src, &unique_target(&parent, &name));
        }
        let conflict = Conflict {
            source: src.to_path_buf(),
            existing: dst.to_path_buf(),
            source_is_dir: fs::symlink_metadata(src)?.is_dir(),
            existing_is_dir: existing.is_dir(),
        };
        let (decision, chosen_name) = self.decide(&conflict);
        // "only if newer": decided here per file, then it is a replace or a skip
        let decision = match decision {
            Decision::ReplaceIfNewer if conflict.both_files() => {
                if modified(src) > modified(dst) { Decision::Replace } else { Decision::Skip }
            }
            Decision::ReplaceIfNewer => Decision::Skip,
            d => d,
        };
        match decision {
            Decision::Skip => {
                self.skipped += 1;
                self.done += total_size(src);
                self.step(src);
                Ok(())
            }
            Decision::Cancel => Ok(()),
            Decision::Replace if conflict.both_files() => self.replace(src, dst),
            Decision::Merge if conflict.both_dirs() => {
                for child in fs::read_dir(src)? {
                    let child = child?;
                    let result = self.place(&child.path(), &dst.join(child.file_name()));
                    self.note(&child.path(), result);
                    if self.cancelled {
                        return Ok(());
                    }
                }
                if self.kind == Kind::Move {
                    let _ = fs::remove_dir(src); // only if empty – skipped items stay
                }
                Ok(())
            }
            // "Keep both" (under the typed name, if free) – and every answer that does not fit
            _ => {
                let wanted = chosen_name.filter(|n| !n.is_empty() && !n.contains('/')).unwrap_or(name);
                self.plain_noted(src, &unique_target(&parent, &wanted))
            }
        }
    }

    fn decide(&mut self, c: &Conflict) -> (Decision, Option<String>) {
        let remembered = if c.both_dirs() {
            self.remembered_dirs
        } else if c.both_files() {
            self.remembered_files
        } else {
            // file against folder: only answers that make sense there
            self.remembered_files.filter(|d| matches!(d, Decision::Skip | Decision::KeepBoth))
        };
        if let Some(d) = remembered {
            return (d, None);
        }
        let answer = (self.ask)(c);
        if answer.for_all {
            if c.both_dirs() {
                self.remembered_dirs = Some(answer.decision);
            } else {
                self.remembered_files = Some(answer.decision);
            }
        }
        if answer.decision == Decision::Cancel {
            self.cancelled = true;
        }
        // a typed name only holds for this one conflict, never "for all"
        (answer.decision, if answer.for_all { None } else { answer.name })
    }

    /// Like `plain`, but remembers what ended up where (for "Undo"). Replaced files are not
    /// remembered: the original is in the trash, no longer at its old place.
    fn plain_noted(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        let result = self.plain(src, dst);
        if result.is_ok() {
            self.placed.push((src.to_path_buf(), dst.to_path_buf()));
        }
        result
    }

    fn plain(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        match self.kind {
            Kind::Copy => self.copy_tree(src, dst, false),
            Kind::Move => self.move_item(src, dst),
        }
    }

    /// First write the new one completely next to it, then replace the old one.
    fn replace(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let tmp = dst.with_file_name(format!(".{name}.explorer-neu"));
        let _ = fs::remove_file(&tmp);
        if let Err(e) = self.plain(src, &tmp) {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        if self.options.trash_replaced {
            // if the trash does not work (e.g. network drive), the rename overwrites
            let _ = crate::platform::trash(dst);
        }
        fs::rename(&tmp, dst).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }

    fn step(&mut self, path: &Path) {
        let current = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        (self.report)(Progress::Step { done: self.done, total: self.total, current });
    }

    /// Copies a file or folder. Errors of single files in the folder are logged, the rest
    /// carries on. `remove_source` (move to another drive): each file is removed at the source
    /// only after a successful copy, a folder only if it is empty afterwards.
    fn copy_tree(&mut self, src: &Path, dst: &Path, remove_source: bool) -> io::Result<()> {
        if !self.options.control.checkpoint() {
            return Err(cancelled_error());
        }
        let meta = fs::symlink_metadata(src)?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            crate::platform::copy_symlink(src, dst)?;
            if remove_source {
                fs::remove_file(src)?;
            }
            return Ok(());
        }
        if ft.is_dir() {
            fs::create_dir(dst)?;
            for item in fs::read_dir(src)? {
                let item = match item {
                    Ok(i) => i,
                    Err(e) => {
                        self.errors.push(format!("{}: {e}", src.display()));
                        continue;
                    }
                };
                let result = self.copy_tree(&item.path(), &dst.join(item.file_name()), remove_source);
                self.note(&item.path(), result);
                if self.cancelled {
                    return Err(cancelled_error());
                }
            }
            let _ = fs::set_permissions(dst, meta.permissions());
            if remove_source {
                let _ = fs::remove_dir(src); // only if empty – failed items stay at the source
            }
            return Ok(());
        }
        // pipes, sockets and device files are not copied: opening a pipe would wait forever
        if !ft.is_file() {
            return Err(io::Error::other(tr("special file (pipe, socket or device) – not copied")));
        }
        let result = self.copy_file(src, dst);
        if result.is_err() {
            let _ = fs::remove_file(dst); // leave no half file behind
        } else if remove_source {
            fs::remove_file(src)?;
        }
        result
    }

    fn copy_file(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        let mut reader = fs::File::open(src)?;
        let meta = reader.metadata()?;
        let mut writer = fs::File::create_new(dst)?;
        let mut buf = vec![0u8; 1 << 20];
        let mut since_report = 0u64;
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        loop {
            if !self.options.control.checkpoint() {
                return Err(cancelled_error());
            }
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
            if self.options.verify {
                hash.write(&buf[..n]);
            }
            self.done += n as u64;
            since_report += n as u64;
            if since_report >= 8 << 20 {
                since_report = 0;
                self.step(src);
            }
        }
        writer.flush()?;
        // drives without Unix permissions (FAT/exFAT sticks, some network drives) refuse this:
        // the copy itself is fine, so that is no error
        let _ = writer.set_permissions(meta.permissions());
        if let Ok(modified) = meta.modified() {
            let _ = writer.set_modified(modified); // modification date stays as in the original
        }
        drop(writer);
        if self.options.verify && hash_file(dst)? != hash.finish() {
            return Err(io::Error::other(tr("Checksum mismatch – the copy differs from the original")));
        }
        self.step(src);
        Ok(())
    }

    fn move_item(&mut self, src: &Path, dst: &Path) -> io::Result<()> {
        match fs::rename(src, dst) {
            Ok(()) => {
                self.done += total_size(dst);
                self.step(dst);
                Ok(())
            }
            // Other drive: copy, remove the source file by file only after success.
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => self.copy_tree(src, dst, true),
            Err(e) => Err(e),
        }
    }
}

/// Checksum of a file (same calculation as when copying).
fn hash_file(path: &Path) -> io::Result<u64> {
    let mut file = fs::File::open(path)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hash.finish());
        }
        hash.write(&buf[..n]);
    }
}

fn is_symlink(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yotun-files-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Runs and answers conflicts in order from `answers`; counts the questions.
    fn run_with(kind: Kind, src: &[PathBuf], dst: &Path, answers: &[Answer]) -> (Vec<String>, usize, bool, usize) {
        let (mut errors, mut skipped, mut cancelled) = (vec![], 0, false);
        let mut asked = 0;
        run(
            kind,
            src,
            dst,
            Options { trash_replaced: false, verify: true, control: Arc::default() },
            &mut |p| {
                if let Progress::Finished { errors: e, skipped: s, cancelled: c, .. } = p {
                    (errors, skipped, cancelled) = (e, s, c);
                }
            },
            &mut |_| {
                asked += 1;
                answers[(asked - 1).min(answers.len() - 1)].clone()
            },
        );
        (errors, skipped, cancelled, asked)
    }

    fn once(decision: Decision) -> Answer {
        Answer::new(decision, false)
    }

    fn all(decision: Decision) -> Answer {
        Answer::new(decision, true)
    }

    #[test]
    fn nicht_ueber_einen_link_in_sich_selbst() {
        let d = scratch("linkschleife");
        let q = d.join("quelle");
        fs::create_dir_all(q.join("sub")).unwrap();
        std::os::unix::fs::symlink(&q, d.join("verweis")).unwrap();
        // the target lies inside the source, reached through the link
        let (errors, _, _, _) = run_with(Kind::Copy, &[q.clone()], &d.join("verweis").join("sub"), &[once(Decision::Skip)]);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(fs::read_dir(q.join("sub")).unwrap().next().is_none(), "nothing copied into itself");
    }

    #[test]
    fn pipe_wird_nicht_geoeffnet() {
        let d = scratch("pipe");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        fs::write(q.join("datei.txt"), "x").unwrap();
        assert!(std::process::Command::new("mkfifo").arg(q.join("rohr")).status().unwrap().success());
        let (errors, _, cancelled, _) = run_with(Kind::Copy, &[q.clone()], &z, &[once(Decision::Skip)]);
        assert!(!cancelled);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(z.join("q").join("datei.txt").exists(), "the rest is copied");
    }

    #[test]
    fn nur_schreibweise_umbenennen_laesst_nichts_zurueck() {
        // on a case-sensitive disk the same situation is two hard links that differ only in case
        let d = scratch("schreibweise");
        fs::write(d.join("foto.jpg"), "x").unwrap();
        fs::hard_link(d.join("foto.jpg"), d.join("Foto.jpg")).unwrap();
        assert!(is_case_variant(&d.join("foto.jpg"), &d.join("Foto.jpg")));
        rename_item(&d.join("foto.jpg"), &d.join("Foto.jpg")).unwrap();
        let names: Vec<String> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["Foto.jpg"]);
        // other names of one file (hard links) are not a case variant
        fs::hard_link(d.join("Foto.jpg"), d.join("andere.jpg")).unwrap();
        assert!(!is_case_variant(&d.join("Foto.jpg"), &d.join("andere.jpg")));
    }

    #[test]
    fn nur_wenn_neuer_ersetzen() {
        let d = scratch("neuer");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        // alt.txt: the source is older than the target → stays; neu.txt: the source is newer → replaced
        fs::write(z.join("alt.txt"), "ziel").unwrap();
        fs::write(q.join("neu.txt"), "quelle").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(q.join("alt.txt"), "quelle").unwrap();
        fs::write(z.join("neu.txt"), "ziel").unwrap();
        // make the ages unambiguous: target alt.txt newer, target neu.txt older
        let now = std::time::SystemTime::now();
        fs::File::options().write(true).open(z.join("alt.txt")).unwrap().set_modified(now + Duration::from_secs(60)).unwrap();
        fs::File::options().write(true).open(z.join("neu.txt")).unwrap().set_modified(now - Duration::from_secs(60)).unwrap();
        let (errors, skipped, _, asked) =
            run_with(Kind::Copy, &[q.join("alt.txt"), q.join("neu.txt")], &z, &[all(Decision::ReplaceIfNewer)]);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(asked, 1);
        assert_eq!(skipped, 1);
        assert_eq!(fs::read_to_string(z.join("alt.txt")).unwrap(), "ziel");
        assert_eq!(fs::read_to_string(z.join("neu.txt")).unwrap(), "quelle");
    }

    #[test]
    fn umbenennen_mit_eigenem_namen() {
        let d = scratch("umbenennen");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        fs::write(q.join("a.txt"), "neu").unwrap();
        fs::write(z.join("a.txt"), "alt").unwrap();
        let answer = Answer { decision: Decision::KeepBoth, for_all: false, name: Some("a-kopie.txt".into()) };
        let (errors, _, _, _) = run_with(Kind::Copy, &[q.join("a.txt")], &z, &[answer]);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fs::read_to_string(z.join("a.txt")).unwrap(), "alt");
        assert_eq!(fs::read_to_string(z.join("a-kopie.txt")).unwrap(), "neu");
    }

    #[test]
    fn freier_name() {
        let d = scratch("name");
        fs::write(d.join("a.txt"), "1").unwrap();
        fs::write(d.join("a (2).txt"), "2").unwrap();
        assert_eq!(unique_target(&d, "a.txt"), d.join("a (3).txt"));
        assert_eq!(unique_target(&d, "neu.txt"), d.join("neu.txt"));
        fs::write(d.join(".bashrc"), "").unwrap();
        assert_eq!(unique_target(&d, ".bashrc"), d.join(".bashrc (2)"));
    }

    #[test]
    fn ordner_kopieren_ohne_konflikt() {
        let d = scratch("kopie");
        let src = d.join("quelle");
        fs::create_dir_all(src.join("unter")).unwrap();
        fs::write(src.join("eins.txt"), "eins").unwrap();
        fs::write(src.join("unter/zwei.txt"), "zwei").unwrap();
        let ziel = d.join("ziel");
        fs::create_dir(&ziel).unwrap();
        let (errors, _, _, asked) = run_with(Kind::Copy, &[src.clone()], &ziel, &[once(Decision::Cancel)]);
        assert!(errors.is_empty());
        assert_eq!(asked, 0, "no question without equal names");
        assert_eq!(fs::read_to_string(ziel.join("quelle/unter/zwei.txt")).unwrap(), "zwei");
        assert!(src.exists(), "original stays when copying");
    }

    #[test]
    fn ersetzen_ueberspringen_beide() {
        let d = scratch("konflikt");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        for n in ["a.txt", "b.txt", "c.txt"] {
            fs::write(q.join(n), format!("neu {n}")).unwrap();
            fs::write(z.join(n), format!("alt {n}")).unwrap();
        }
        let src: Vec<PathBuf> = ["a.txt", "b.txt", "c.txt"].iter().map(|n| q.join(n)).collect();
        let (errors, skipped, cancelled, asked) = run_with(
            Kind::Copy,
            &src,
            &z,
            &[once(Decision::Replace), once(Decision::Skip), once(Decision::KeepBoth)],
        );
        assert!(errors.is_empty() && !cancelled);
        assert_eq!((asked, skipped), (3, 1));
        assert_eq!(fs::read_to_string(z.join("a.txt")).unwrap(), "neu a.txt");
        assert_eq!(fs::read_to_string(z.join("b.txt")).unwrap(), "alt b.txt");
        assert_eq!(fs::read_to_string(z.join("c.txt")).unwrap(), "alt c.txt");
        assert_eq!(fs::read_to_string(z.join("c (2).txt")).unwrap(), "neu c.txt");
        assert!(!z.join(".a.txt.explorer-neu").exists(), "no temporary file left");
    }

    #[test]
    fn fuer_alle_fragt_nur_einmal() {
        let d = scratch("alle");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        let mut src = vec![];
        for i in 0..5 {
            let n = format!("{i}.txt");
            fs::write(q.join(&n), "neu").unwrap();
            fs::write(z.join(&n), "alt").unwrap();
            src.push(q.join(n));
        }
        let (_, skipped, _, asked) = run_with(Kind::Copy, &src, &z, &[all(Decision::Skip)]);
        assert_eq!((asked, skipped), (1, 5));
    }

    #[test]
    fn ordner_zusammenfuehren() {
        let d = scratch("merge");
        let (q, z) = (d.join("q/fotos"), d.join("z/fotos"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        fs::write(q.join("neu.jpg"), "n").unwrap();
        fs::write(q.join("gleich.jpg"), "neu").unwrap();
        fs::write(z.join("gleich.jpg"), "alt").unwrap();
        fs::write(z.join("nur-alt.jpg"), "a").unwrap();
        // folder: merge; the file inside: skip
        let (errors, skipped, _, asked) = run_with(
            Kind::Move,
            &[q.clone()],
            &d.join("z"),
            &[once(Decision::Merge), once(Decision::Skip)],
        );
        assert!(errors.is_empty());
        assert_eq!((asked, skipped), (2, 1));
        assert!(z.join("neu.jpg").exists() && z.join("nur-alt.jpg").exists());
        assert_eq!(fs::read_to_string(z.join("gleich.jpg")).unwrap(), "alt");
        assert!(q.join("gleich.jpg").exists(), "skipped items stay at the source when moving");
        assert!(!q.join("neu.jpg").exists());
    }

    #[test]
    fn ordner_ersetzen_gibt_es_nicht() {
        let d = scratch("ordner-ersetzen");
        let (q, z) = (d.join("q/x"), d.join("z/x"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        fs::write(z.join("wichtig.txt"), "bleibt").unwrap();
        run_with(Kind::Copy, &[q], &d.join("z"), &[once(Decision::Replace)]);
        assert!(z.join("wichtig.txt").exists(), "\"Replace\" on folders becomes \"Keep both\"");
        assert!(d.join("z/x (2)").exists());
    }

    #[test]
    fn abbrechen_stoppt_den_rest() {
        let d = scratch("abbruch");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        fs::write(q.join("1.txt"), "neu").unwrap();
        fs::write(z.join("1.txt"), "alt").unwrap();
        fs::write(q.join("2.txt"), "neu").unwrap();
        let (_, _, cancelled, _) = run_with(Kind::Copy, &[q.join("1.txt"), q.join("2.txt")], &z, &[once(Decision::Cancel)]);
        assert!(cancelled);
        assert!(!z.join("2.txt").exists(), "nothing copied after cancel");
        assert_eq!(fs::read_to_string(z.join("1.txt")).unwrap(), "alt");
    }

    #[test]
    fn duplizieren_im_selben_ordner() {
        let d = scratch("duplikat");
        fs::write(d.join("a.txt"), "x").unwrap();
        let (_, _, _, asked) = run_with(Kind::Copy, &[d.join("a.txt")], &d, &[once(Decision::Cancel)]);
        assert_eq!(asked, 0);
        assert!(d.join("a (2).txt").exists());
    }

    #[test]
    fn verschieben() {
        let d = scratch("verschieben");
        fs::write(d.join("datei.txt"), "x").unwrap();
        let ziel = d.join("ziel");
        fs::create_dir(&ziel).unwrap();
        let (errors, ..) = run_with(Kind::Move, &[d.join("datei.txt")], &ziel, &[once(Decision::Cancel)]);
        assert!(errors.is_empty());
        assert!(!d.join("datei.txt").exists());
        assert!(ziel.join("datei.txt").exists());
    }

    #[test]
    fn nicht_in_sich_selbst() {
        let d = scratch("selbst");
        let src = d.join("ordner");
        fs::create_dir_all(src.join("innen")).unwrap();
        let (errors, ..) = run_with(Kind::Copy, &[src.clone()], &src.join("innen"), &[once(Decision::Cancel)]);
        assert_eq!(errors.len(), 1);
        assert!(!src.join("innen/ordner").exists());
    }

    #[test]
    fn aenderungsdatum_bleibt() {
        let d = scratch("datum");
        let f = d.join("alt.txt");
        fs::write(&f, "x").unwrap();
        let alt = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options().write(true).open(&f).unwrap().set_modified(alt).unwrap();
        let ziel = d.join("ziel");
        fs::create_dir(&ziel).unwrap();
        run_with(Kind::Copy, &[f], &ziel, &[once(Decision::Cancel)]);
        assert_eq!(fs::metadata(ziel.join("alt.txt")).unwrap().modified().unwrap(), alt);
    }
    #[test]
    fn fehler_ueberspringen_statt_abbrechen() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc_geteuid() } == 0 {
            return; // as root there are no missing permissions
        }
        let d = scratch("fehler");
        let q = d.join("q");
        fs::create_dir_all(q.join("unter")).unwrap();
        fs::write(q.join("a.txt"), "a").unwrap();
        fs::write(q.join("gesperrt.txt"), "x").unwrap();
        fs::write(q.join("unter/b.txt"), "b").unwrap();
        fs::set_permissions(q.join("gesperrt.txt"), fs::Permissions::from_mode(0o000)).unwrap();
        let z = d.join("z");
        fs::create_dir(&z).unwrap();
        let (errors, ..) = run_with(Kind::Copy, &[q.clone()], &z, &[once(Decision::Cancel)]);
        fs::set_permissions(q.join("gesperrt.txt"), fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(errors.len(), 1, "exactly the locked file: {errors:?}");
        assert!(errors[0].contains("gesperrt.txt"));
        assert!(z.join("q/a.txt").exists() && z.join("q/unter/b.txt").exists(), "the rest is copied");
        assert!(!z.join("q/gesperrt.txt").exists(), "no half file");
    }

    #[test]
    fn abbrechen_von_aussen() {
        let d = scratch("stopp");
        fs::write(d.join("a.txt"), "a").unwrap();
        let z = d.join("z");
        fs::create_dir(&z).unwrap();
        let control: Arc<Control> = Arc::default();
        control.cancel();
        let mut cancelled = false;
        run(
            Kind::Copy,
            &[d.join("a.txt")],
            &z,
            Options { trash_replaced: false, verify: false, control },
            &mut |p| {
                if let Progress::Finished { cancelled: c, .. } = p {
                    cancelled = c;
                }
            },
            &mut |_| once(Decision::Cancel),
        );
        assert!(cancelled);
        assert!(!z.join("a.txt").exists());
    }

    #[test]
    fn pruefsumme_gleich_fuer_gleiche_inhalte() {
        let d = scratch("summe");
        fs::write(d.join("a"), "inhalt").unwrap();
        fs::write(d.join("b"), "inhalt").unwrap();
        fs::write(d.join("c"), "anders").unwrap();
        assert_eq!(hash_file(&d.join("a")).unwrap(), hash_file(&d.join("b")).unwrap());
        assert_ne!(hash_file(&d.join("a")).unwrap(), hash_file(&d.join("c")).unwrap());
    }

    extern "C" {
        #[link_name = "geteuid"]
        fn libc_geteuid() -> u32;
    }
    #[test]
    fn gemerkt_fuer_rueckgaengig() {
        let d = scratch("gemerkt");
        let (q, z) = (d.join("q"), d.join("z"));
        fs::create_dir_all(&q).unwrap();
        fs::create_dir_all(&z).unwrap();
        fs::write(q.join("a.txt"), "neu").unwrap();
        fs::write(z.join("a.txt"), "alt").unwrap();
        fs::write(q.join("b.txt"), "b").unwrap();
        let mut placed = vec![];
        run(
            Kind::Copy,
            &[q.join("a.txt"), q.join("b.txt")],
            &z,
            Options { trash_replaced: false, verify: false, control: Arc::default() },
            &mut |p| {
                if let Progress::Finished { placed: pl, .. } = p {
                    placed = pl;
                }
            },
            &mut |_| once(Decision::KeepBoth),
        );
        assert_eq!(placed, vec![(q.join("a.txt"), z.join("a (2).txt")), (q.join("b.txt"), z.join("b.txt"))]);
    }
}
