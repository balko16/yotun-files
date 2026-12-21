//! Batch actions on several selected items: rename by a pattern and sort into folders.
//!
//! Everything is computed as a *plan* first (the preview in the dialog shows it, with its problems),
//! and only an unproblematic plan is carried out. Carrying out is reversible: it returns the pairs
//! (old place, new place) and the folders it created, for "Undo".

use crate::i18n::tr;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// One line of a plan: this item goes there. `to == from` means: stays as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub from: PathBuf,
    pub to: PathBuf,
    pub problem: Option<Problem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The new name is empty.
    Empty,
    /// The new name contains "/" (or is "." / "..").
    Invalid,
    /// Two items would get the same name.
    Duplicate,
    /// Something not taking part already has this name.
    Exists,
}

impl Problem {
    pub fn describe(self) -> &'static str {
        match self {
            Problem::Empty => tr("empty name"),
            Problem::Invalid => tr("invalid name"),
            Problem::Duplicate => tr("same name twice"),
            Problem::Exists => tr("already exists"),
        }
    }
}

/// Whether the plan can be carried out (no line with a problem, at least one change).
pub fn ready(plan: &[Step]) -> bool {
    plan.iter().all(|s| s.problem.is_none()) && plan.iter().any(|s| s.from != s.to)
}

// ---- Renaming ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Keep,
    Lower,
    Upper,
    /// First letter of every word upper case.
    Title,
}

#[derive(Clone, Debug)]
pub struct RenameOptions {
    /// For the name without extension: text with the building blocks [Name], [Counter], [Date],
    /// [Taken], [Folder]. The extension stays unless the pattern contains [Ext].
    pub pattern: String,
    pub find: String,
    pub replace: String,
    pub ignore_case: bool,
    pub case: Case,
    pub spaces_to_underscores: bool,
    pub start: u64,
    pub step: u64,
    pub digits: usize,
}

impl Default for RenameOptions {
    fn default() -> Self {
        RenameOptions {
            pattern: "[Name]".into(),
            find: String::new(),
            replace: String::new(),
            ignore_case: true,
            case: Case::Keep,
            spaces_to_underscores: false,
            start: 1,
            step: 1,
            digits: 3,
        }
    }
}

/// "Foto.JPG" → ("Foto", "JPG"); folders and ".bashrc" have no extension.
fn split_name(path: &Path) -> (String, String) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if path.is_dir() {
        return (name, String::new());
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i + 1..].to_string()),
        _ => (name, String::new()),
    }
}

pub fn plan_rename(items: &[PathBuf], o: &RenameOptions) -> Vec<Step> {
    let mut plan = Vec::new();
    for (i, path) in items.iter().enumerate() {
        let (stem, ext) = split_name(path);
        let counter = o.start + (i as u64) * o.step.max(1);
        let folder = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut name = o.pattern.clone();
        if name.contains("[Date]") {
            name = name.replace("[Date]", &date_string(modified_date(path)));
        }
        if name.contains("[Taken]") {
            name = name.replace("[Taken]", &date_string(taken_date(path).or_else(|| modified_date(path))));
        }
        name = name
            .replace("[Name]", &stem)
            .replace("[Counter]", &format!("{counter:0width$}", width = o.digits.min(12)))
            .replace("[Folder]", &folder);
        let with_ext = name.contains("[Ext]");
        name = name.replace("[Ext]", &ext);
        if !o.find.is_empty() {
            name = replace_text(&name, &o.find, &o.replace, o.ignore_case);
        }
        name = match o.case {
            Case::Keep => name,
            Case::Lower => name.to_lowercase(),
            Case::Upper => name.to_uppercase(),
            Case::Title => title_case(&name),
        };
        if o.spaces_to_underscores {
            name = name.replace(' ', "_");
        }
        let name = name.trim().to_string();
        let full = if with_ext || ext.is_empty() || name.is_empty() { name } else { format!("{name}.{ext}") };
        let problem = if full.is_empty() {
            Some(Problem::Empty)
        } else if full.contains('/') || full == "." || full == ".." || full.contains('\0') {
            Some(Problem::Invalid)
        } else {
            None
        };
        let to = path.with_file_name(&full);
        plan.push(Step { from: path.clone(), to, problem });
    }
    mark_collisions(&mut plan);
    plan
}

/// Same target twice → Duplicate; target occupied by something that does not move → Exists.
fn mark_collisions(plan: &mut [Step]) {
    let sources: HashSet<PathBuf> = plan.iter().map(|s| s.from.clone()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut twice: HashSet<String> = HashSet::new();
    for s in plan.iter() {
        // names compared as the file system does (Linux: exactly)
        let key = s.to.to_string_lossy().into_owned();
        if !seen.insert(key.clone()) {
            twice.insert(key);
        }
    }
    for s in plan.iter_mut() {
        if s.problem.is_some() {
            continue;
        }
        if twice.contains(&*s.to.to_string_lossy()) {
            s.problem = Some(Problem::Duplicate);
        } else if s.to != s.from
            && fs::symlink_metadata(&s.to).is_ok()
            && !sources.contains(&s.to)
            && !crate::kern::ops::is_case_variant(&s.from, &s.to)
        {
            // (the same file under another upper/lower case is no conflict: FAT sticks, SMB)
            s.problem = Some(Problem::Exists);
        }
    }
}

fn replace_text(text: &str, find: &str, with: &str, ignore_case: bool) -> String {
    if !ignore_case {
        return text.replace(find, with);
    }
    let lower = text.to_lowercase();
    let needle = find.to_lowercase();
    // lower-casing may change byte lengths for some letters: then fall back to the exact replace
    if lower.len() != text.len() || needle.is_empty() {
        return text.replace(find, with);
    }
    let mut out = String::new();
    let mut i = 0;
    while let Some(pos) = lower[i..].find(&needle) {
        out.push_str(&text[i..i + pos]);
        out.push_str(with);
        i += pos + needle.len();
    }
    out.push_str(&text[i..]);
    out
}

fn title_case(text: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    for c in text.chars() {
        if start {
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
        start = !c.is_alphanumeric();
    }
    out
}

// ---- Dates ----

/// (year, month, day)
type Ymd = (i32, u32, u32);

fn date_string(d: Option<Ymd>) -> String {
    d.map(|(y, m, day)| format!("{y:04}-{m:02}-{day:02}")).unwrap_or_default()
}

fn modified_date(path: &Path) -> Option<Ymd> {
    let t = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    let secs = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let dt = gtk::glib::DateTime::from_unix_local(secs).ok()?;
    Some((dt.year(), dt.month() as u32, dt.day_of_month() as u32))
}

thread_local! {
    /// Capture dates already read (path, modification time) – the preview recomputes on every key.
    static TAKEN: std::cell::RefCell<std::collections::HashMap<(PathBuf, Option<std::time::SystemTime>), Option<Ymd>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Capture date of a photo (EXIF DateTimeOriginal), if the file has one.
pub fn taken_date(path: &Path) -> Option<Ymd> {
    if path.is_dir() {
        return None;
    }
    let key = (path.to_path_buf(), fs::metadata(path).and_then(|m| m.modified()).ok());
    if let Some(hit) = TAKEN.with(|t| t.borrow().get(&key).copied()) {
        return hit;
    }
    let found = read_taken(path);
    TAKEN.with(|t| t.borrow_mut().insert(key, found));
    found
}

fn read_taken(path: &Path) -> Option<Ymd> {
    let file = fs::File::open(path).ok()?;
    let mut reader = io::BufReader::new(file);
    let exif = exif::Reader::new().read_from_container(&mut reader).ok()?;
    let field = exif
        .get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
        .or_else(|| exif.get_field(exif::Tag::DateTime, exif::In::PRIMARY))?;
    let text = field.display_value().to_string(); // "2026-07-14 10:22:33"
    let date = text.split([' ', 'T']).next()?;
    let mut parts = date.split(['-', ':']).map(|p| p.trim_matches('"').parse::<u32>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    (y > 1900 && (1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y as i32, m, d))
}

// ---- Sorting into folders ----

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SortBy {
    /// Year/month folders (capture date of photos, otherwise the modification date).
    Date,
    /// Folders by kind: images, documents, audio, video, archives, other.
    Kind,
    /// All selected items into one new folder of this name.
    NewFolder(String),
}

/// Folder name for the kind of a file (in the current language).
pub fn kind_folder(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp" | "svg" | "raw" | "cr2" | "nef" | "arw" | "dng" => tr("Images"),
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "xls" | "xlsx" | "ods" | "csv" | "ppt" | "pptx" | "odp" | "epub" => tr("Documents"),
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" | "aac" => tr("Audio"),
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" => tr("Videos"),
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "rar" | "zst" => tr("Archives"),
        _ => tr("Other"),
    }
}

/// `base`: the folder in which the new folders are made (the folder of the selection).
/// Folders themselves are only moved by "new folder"; by date or kind they stay where they are.
/// Taken names in a target get "(2)", "(3)" … right away, so a sort plan has no problems.
pub fn plan_sort(items: &[PathBuf], by: &SortBy, base: &Path) -> Vec<Step> {
    let mut taken: HashSet<PathBuf> = HashSet::new();
    let mut plan = Vec::new();
    if let SortBy::NewFolder(name) = by {
        let name = name.trim();
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            let problem = if name.is_empty() { Problem::Empty } else { Problem::Invalid };
            return items.iter().map(|p| Step { from: p.clone(), to: p.clone(), problem: Some(problem) }).collect();
        }
    }
    for path in items {
        let folder = match by {
            SortBy::NewFolder(name) => Some(base.join(name.trim())),
            _ if path.is_dir() => None,
            SortBy::Date => taken_date(path).or_else(|| modified_date(path)).map(|(y, m, _)| base.join(format!("{y:04}")).join(format!("{m:02}"))),
            SortBy::Kind => Some(base.join(kind_folder(path))),
        };
        let Some(folder) = folder else {
            plan.push(Step { from: path.clone(), to: path.clone(), problem: None });
            continue;
        };
        if path.parent() == Some(folder.as_path()) {
            plan.push(Step { from: path.clone(), to: path.clone(), problem: None });
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut to = folder.join(&name);
        let mut n = 2;
        while taken.contains(&to) || fs::symlink_metadata(&to).is_ok() {
            to = folder.join(numbered(&name, n, path.is_dir()));
            n += 1;
        }
        taken.insert(to.clone());
        plan.push(Step { from: path.clone(), to, problem: None });
    }
    plan
}

/// "Foto.jpg", 2 → "Foto (2).jpg"
fn numbered(name: &str, n: u32, is_dir: bool) -> String {
    match name.rfind('.') {
        Some(i) if i > 0 && !is_dir => format!("{} ({n}){}", &name[..i], &name[i..]),
        _ => format!("{name} ({n})"),
    }
}

// ---- Carrying out ----

/// What a carried-out plan did, for "Undo".
#[derive(Debug, Default)]
pub struct Done {
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub created_dirs: Vec<PathBuf>,
}

/// Carries out a plan without problems. Renames go via a temporary name first, so that swaps
/// (a → b, b → a) work. On an error everything done so far is turned back.
pub fn execute(plan: &[Step]) -> Result<Done, String> {
    if plan.iter().any(|s| s.problem.is_some()) {
        return Err(tr("The plan still has problems.").into());
    }
    let mut done = Done::default();
    // target folders first
    for s in plan.iter().filter(|s| s.from != s.to) {
        if let Some(dir) = s.to.parent() {
            let mut missing = Vec::new();
            let mut d = dir.to_path_buf();
            while fs::symlink_metadata(&d).is_err() {
                missing.push(d.clone());
                match d.parent() {
                    Some(p) => d = p.to_path_buf(),
                    None => break,
                }
            }
            for m in missing.into_iter().rev() {
                if let Err(e) = fs::create_dir(&m) {
                    remove_created(&done.created_dirs);
                    return Err(format!("{}: {e}", m.display()));
                }
                done.created_dirs.push(m);
            }
        }
    }
    // step 1: every changing item to a temporary name next to its target
    let mut parked: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::new(); // (from, temp, to)
    for (i, s) in plan.iter().enumerate().filter(|(_, s)| s.from != s.to) {
        let dir = s.to.parent().unwrap_or(Path::new("/"));
        let temp = dir.join(format!(".yotun-batch-{}-{i}", std::process::id()));
        if let Err(e) = fs::rename(&s.from, &temp) {
            for (from, temp, _) in parked.iter().rev() {
                let _ = fs::rename(temp, from);
            }
            remove_created(&done.created_dirs);
            return Err(format!("{}: {e}", s.from.display()));
        }
        parked.push((s.from.clone(), temp, s.to.clone()));
    }
    // step 2: from the temporary name to the target
    for (k, (_, temp, to)) in parked.iter().enumerate() {
        let failure = if fs::symlink_metadata(to).is_ok() {
            Some(tr("already exists").to_string()) // something appeared in the meantime
        } else {
            fs::rename(temp, to).err().map(|e| e.to_string())
        };
        if let Some(why) = failure {
            // take everything back: what reached its target, and everything still parked –
            // nothing may stay behind under a hidden temporary name
            for (f, _, t) in parked[..k].iter().rev() {
                let _ = fs::rename(t, f);
            }
            for (f, tmp, _) in parked[k..].iter() {
                let _ = fs::rename(tmp, f);
            }
            remove_created(&done.created_dirs);
            return Err(format!("{}: {why}", to.display()));
        }
    }
    done.moved = parked.into_iter().map(|(from, _, to)| (from, to)).collect();
    Ok(done)
}

/// Created folders back out (innermost first), only if they are empty.
pub fn remove_created(dirs: &[PathBuf]) {
    for d in dirs.iter().rev() {
        let _ = fs::remove_dir(d);
    }
}

/// Turns a carried-out plan back: every item to its old place (via temporary names, swaps
/// included), then the created folders if empty. Returns the problems.
pub fn undo(done: &Done) -> Vec<String> {
    let mut problems = Vec::new();
    let mut parked = Vec::new();
    for (i, (from, to)) in done.moved.iter().enumerate() {
        let dir = from.parent().unwrap_or(Path::new("/"));
        let temp = dir.join(format!(".yotun-undo-{}-{i}", std::process::id()));
        match fs::rename(to, &temp) {
            Ok(()) => parked.push((temp, from.clone(), to.clone())),
            Err(e) => problems.push(format!("{}: {e}", to.display())),
        }
    }
    for (temp, from, to) in parked {
        // the old name is taken now (or the move back fails): it stays where it was, visible –
        // never under the hidden temporary name
        let why = if fs::symlink_metadata(&from).is_ok() {
            Some(tr("already exists").to_string())
        } else {
            fs::rename(&temp, &from).err().map(|e| e.to_string())
        };
        if let Some(why) = why {
            let _ = fs::rename(&temp, &to);
            problems.push(format!("{}: {why}", from.display()));
        }
    }
    remove_created(&done.created_dirs);
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yotun-batch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn rueckgaengig_bei_belegtem_namen_bleibt_sichtbar() {
        let d = scratch("belegt");
        fs::write(d.join("a.jpg"), "alt").unwrap();
        let o = RenameOptions { pattern: "b".into(), ..Default::default() };
        let plan = plan_rename(&[d.join("a.jpg")], &o);
        let done = execute(&plan).unwrap();
        fs::write(d.join("a.jpg"), "neu").unwrap(); // the old name is taken in the meantime
        let problems = undo(&done);
        assert_eq!(problems.len(), 1);
        // nothing under a hidden temporary name: b.jpg stays where it was
        assert_eq!(names(&d), ["a.jpg", "b.jpg"]);
    }

    #[test]
    fn fehler_mitten_im_ausfuehren_dreht_alles_zurueck() {
        let d = scratch("fehler");
        for n in ["1.txt", "2.txt", "3.txt"] {
            fs::write(d.join(n), n).unwrap();
        }
        let items = vec![d.join("1.txt"), d.join("2.txt"), d.join("3.txt")];
        let o = RenameOptions { pattern: "x[Counter]".into(), digits: 1, start: 1, step: 1, ..Default::default() };
        let plan = plan_rename(&items, &o);
        // the second target appears while running (between plan and step 2): a folder with content
        fs::create_dir(d.join("x2.txt")).unwrap();
        fs::write(d.join("x2.txt").join("inhalt"), "x").unwrap();
        assert!(execute(&plan).is_err());
        let mut left = names(&d);
        left.retain(|n| n != "x2.txt");
        assert_eq!(left, ["1.txt", "2.txt", "3.txt"]);
    }

    #[test]
    fn muster_mit_zaehler_und_endung() {
        let d = scratch("muster");
        for n in ["b.JPG", "a.jpg", "notiz"] {
            fs::write(d.join(n), "x").unwrap();
        }
        let items = vec![d.join("a.jpg"), d.join("b.JPG"), d.join("notiz")];
        let o = RenameOptions { pattern: "Island_[Counter]".into(), digits: 2, start: 7, step: 2, ..Default::default() };
        let plan = plan_rename(&items, &o);
        let to: Vec<String> = plan.iter().map(|s| s.to.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(to, ["Island_07.jpg", "Island_09.JPG", "Island_11"]);
        assert!(ready(&plan));
        let done = execute(&plan).unwrap();
        assert_eq!(names(&d), ["Island_07.jpg", "Island_09.JPG", "Island_11"]);
        assert!(undo(&done).is_empty());
        assert_eq!(names(&d), ["a.jpg", "b.JPG", "notiz"]);
    }

    #[test]
    fn suchen_ersetzen_schreibweise_und_unterstriche() {
        let o = RenameOptions {
            find: "urlaub".into(),
            replace: "Reise".into(),
            case: Case::Lower,
            spaces_to_underscores: true,
            ..Default::default()
        };
        let plan = plan_rename(&[PathBuf::from("/nicht/da/Mein URLAUB 2026.PDF")], &o);
        assert_eq!(plan[0].to, PathBuf::from("/nicht/da/mein_reise_2026.PDF"));
    }

    #[test]
    fn tausch_und_konflikte() {
        let d = scratch("tausch");
        fs::write(d.join("a.txt"), "A").unwrap();
        fs::write(d.join("b.txt"), "B").unwrap();
        fs::write(d.join("fremd.txt"), "F").unwrap();
        // a ↔ b swapped: allowed, works through temporary names
        let plan = vec![
            Step { from: d.join("a.txt"), to: d.join("b.txt"), problem: None },
            Step { from: d.join("b.txt"), to: d.join("a.txt"), problem: None },
        ];
        execute(&plan).unwrap();
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "B");
        // same target twice, and a target held by an item that does not take part
        let o = RenameOptions { pattern: "gleich".into(), ..Default::default() };
        let plan = plan_rename(&[d.join("a.txt"), d.join("b.txt")], &o);
        assert!(plan.iter().all(|s| s.problem == Some(Problem::Duplicate)));
        let o = RenameOptions { pattern: "fremd".into(), ..Default::default() };
        let plan = plan_rename(&[d.join("a.txt")], &o);
        assert_eq!(plan[0].problem, Some(Problem::Exists));
        assert!(!ready(&plan));
        assert!(execute(&plan).is_err());
    }

    #[test]
    fn nach_art_und_in_neuen_ordner() {
        let d = scratch("sortieren");
        for n in ["foto.jpg", "brief.pdf", "lied.mp3", "x.unbekannt"] {
            fs::write(d.join(n), "x").unwrap();
        }
        fs::create_dir(d.join("ordner")).unwrap();
        fs::create_dir(d.join("Images")).unwrap();
        fs::write(d.join("Images").join("foto.jpg"), "alt").unwrap();
        let items: Vec<PathBuf> = ["foto.jpg", "brief.pdf", "lied.mp3", "x.unbekannt", "ordner"].iter().map(|n| d.join(n)).collect();
        let plan = plan_sort(&items, &SortBy::Kind, &d);
        assert!(ready(&plan));
        // the folder stays, the taken name gets "(2)"
        assert_eq!(plan[4].to, d.join("ordner"));
        assert_eq!(plan[0].to, d.join("Images").join("foto (2).jpg"));
        let done = execute(&plan).unwrap();
        assert!(d.join("Documents").join("brief.pdf").exists());
        assert!(d.join("Other").join("x.unbekannt").exists());
        assert!(undo(&done).is_empty());
        assert!(d.join("brief.pdf").exists() && !d.join("Documents").exists());
        assert!(d.join("Images").exists(), "existing folder must stay");
        // all into a new folder, the folder too
        let plan = plan_sort(&items, &SortBy::NewFolder("Neu".into()), &d);
        execute(&plan).unwrap();
        assert_eq!(names(&d.join("Neu")), ["brief.pdf", "foto.jpg", "lied.mp3", "ordner", "x.unbekannt"]);
        // an empty folder name is a problem
        assert!(!ready(&plan_sort(&items, &SortBy::NewFolder(" ".into()), &d)));
    }

    #[test]
    fn nach_datum_ohne_exif_nach_aenderungsdatum() {
        let d = scratch("datum");
        fs::write(d.join("a.txt"), "x").unwrap();
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_784_000_000); // July 2026
        fs::File::options().write(true).open(d.join("a.txt")).unwrap().set_modified(t).unwrap();
        let plan = plan_sort(&[d.join("a.txt")], &SortBy::Date, &d);
        assert_eq!(plan[0].to, d.join("2026").join("07").join("a.txt"));
    }
}
