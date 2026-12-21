//! Translations. English is the source language: every user-visible text is written in English in
//! the code and wrapped in `tr("…")` (or `trf("… {name} …", &[("name", &value)])` when it has
//! placeholders). Other languages are gettext-style `.po` files. A missing translation simply
//! shows the English text.
//!
//! **Adding a language needs no rebuild.** Take the template `po/yotun-files.pot` (all English
//! texts with empty translations), translate every `msgstr` – by hand or with an AI model, keeping
//! every `{placeholder}` – and save it as `<code>.po` (e.g. `fr.po`, `pt_BR.po`) in a languages
//! folder. On the next start the language appears under Settings → Language & Region. Folders
//! searched, first match per language wins:
//! 1. `~/.local/share/yotun-files/languages/` (or `$XDG_DATA_HOME/yotun-files/languages/`)
//! 2. `yotun-files/languages/` in every `$XDG_DATA_DIRS` entry (e.g. `/usr/share`)
//! 3. `languages/` next to the program, and `po/` of the source tree in development builds
//! 4. German, built into the program as a fallback
//!
//! Entries whose placeholders differ from the English text are ignored on loading (the English
//! text is shown instead), so a half-finished or slightly broken file still works. The display
//! name comes from the header line `Language-Name: Français`, otherwise from a small table.
//!
//! "System" follows LANGUAGE / LC_ALL / LC_MESSAGES / LANG. Changing the language rebuilds the
//! windows at once (see `set_language`); language files added while running appear after a restart.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};

static CATALOG: RwLock<Option<HashMap<&'static str, &'static str>>> = RwLock::new(None);
static LANGUAGE: RwLock<&'static str> = RwLock::new("en");
/// Catalogues loaded so far (a language switched to twice is read only once).
static LOADED: RwLock<Vec<(&'static str, &'static HashMap<&'static str, &'static str>)>> = RwLock::new(Vec::new());
static AVAILABLE: OnceLock<Vec<Language>> = OnceLock::new();

/// German ships inside the program so it works without any files next to it.
const BUILTIN: [(&str, &str); 1] = [("de", include_str!("../po/de.po"))];

#[derive(Clone)]
enum Source {
    Builtin(&'static str),
    File(PathBuf),
}

#[derive(Clone)]
struct Language {
    code: &'static str,
    name: &'static str,
    source: Option<Source>,
}

/// Names of common languages in their own language (used when a file has no Language-Name).
const NAMES: [(&str, &str); 24] = [
    ("en", "English"),
    ("de", "Deutsch"),
    ("fr", "Français"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("nl", "Nederlands"),
    ("pt", "Português"),
    ("pt_BR", "Português (Brasil)"),
    ("pl", "Polski"),
    ("da", "Dansk"),
    ("sv", "Svenska"),
    ("nb", "Norsk bokmål"),
    ("fi", "Suomi"),
    ("cs", "Čeština"),
    ("tr", "Türkçe"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("el", "Ελληνικά"),
    ("hu", "Magyar"),
    ("ro", "Română"),
    ("ja", "日本語"),
    ("zh_CN", "中文（简体）"),
    ("ko", "한국어"),
    ("ar", "العربية"),
];

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// The user's own languages folder (created by "Open languages folder" in the settings).
pub fn user_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    base.join("yotun-files").join("languages")
}

/// All folders that may hold language files, highest priority first.
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![user_dir()];
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for d in system.split(':').filter(|d| !d.is_empty()) {
        dirs.push(PathBuf::from(d).join("yotun-files").join("languages"));
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        dirs.push(exe_dir.join("languages"));
    }
    // development build: the po/ folder of the source tree
    if let Some(source) = crate::platform::source_dir() {
        dirs.push(source.join("po"));
    }
    dirs
}

fn discover() -> Vec<Language> {
    let mut found: Vec<Language> = vec![Language { code: "en", name: "English", source: None }];
    let mut add = |code: String, source: Source, header_text: Option<&str>| {
        if code == "en" || found.iter().any(|l| l.code == code) {
            return;
        }
        let name = header_text
            .and_then(|t| header_value(t, "Language-Name"))
            .or_else(|| NAMES.iter().find(|(c, _)| *c == code).map(|(_, n)| n.to_string()))
            .unwrap_or_else(|| code.clone());
        found.push(Language { code: leak(code), name: leak(name), source: Some(source) });
    };
    for dir in search_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "po")).collect();
        files.sort();
        for path in files {
            let Some(code) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
            let head = std::fs::read_to_string(&path).ok();
            add(code, Source::File(path), head.as_deref());
        }
    }
    for (code, text) in BUILTIN {
        add(code.to_string(), Source::Builtin(text), Some(text));
    }
    found
}

fn available_list() -> &'static [Language] {
    AVAILABLE.get_or_init(discover)
}

/// Languages to choose from: (code, name in that language), English first.
pub fn languages() -> Vec<(&'static str, &'static str)> {
    available_list().iter().map(|l| (l.code, l.name)).collect()
}

/// Language code from the environment (first available one), English if none fits.
pub fn system_language() -> &'static str {
    let list = available_list();
    for var in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
        let Ok(value) = std::env::var(var) else { continue };
        for part in value.split(':') {
            let full = part.split(['.', '@']).next().unwrap_or("");
            let short = full.split('_').next().unwrap_or("");
            for want in [full, short] {
                if let Some(l) = list.iter().find(|l| l.code == want) {
                    return l.code;
                }
            }
        }
        if !value.is_empty() {
            break; // the first set variable decides, as in gettext
        }
    }
    "en"
}

/// Call at start, before any window is built.
pub fn init(setting: &str) {
    set_language(setting);
}

/// Switches the language ("system", "en", "de", …). Texts already shown keep their language –
/// the caller rebuilds the windows (the main window does that in `switch_language`).
pub fn set_language(setting: &str) {
    let list = available_list();
    let code: &'static str = match setting {
        "system" | "" => system_language(),
        other => list.iter().find(|l| l.code == other).map(|l| l.code).unwrap_or("en"),
    };
    if let Ok(mut l) = LANGUAGE.write() {
        *l = code;
    }
    let cached = LOADED.read().ok().and_then(|v| v.iter().find(|(c, _)| *c == code).map(|(_, m)| *m));
    let map: &'static HashMap<&'static str, &'static str> = match cached {
        Some(m) => m,
        None => {
            let m: &'static HashMap<_, _> = Box::leak(Box::new(load(code, list)));
            if let Ok(mut v) = LOADED.write() {
                v.push((code, m));
            }
            m
        }
    };
    if let Ok(mut c) = CATALOG.write() {
        *c = Some(map.clone());
    }
}

fn load(code: &'static str, list: &[Language]) -> HashMap<&'static str, &'static str> {
    let text: Option<&'static str> = match list.iter().find(|l| l.code == code).and_then(|l| l.source.clone()) {
        Some(Source::Builtin(t)) => Some(t),
        Some(Source::File(path)) => match std::fs::read_to_string(&path) {
            Ok(t) => Some(leak(t)),
            Err(e) => {
                eprintln!("Language file {} not readable: {e}", path.display());
                None
            }
        },
        None => None,
    };
    text.map(|t| checked(parse_po(t), code)).unwrap_or_default()
}

/// Drops entries whose {placeholders} differ from the English text (they would break messages).
fn checked(map: HashMap<&'static str, &'static str>, code: &str) -> HashMap<&'static str, &'static str> {
    let total = map.len();
    let good: HashMap<_, _> = map.into_iter().filter(|(id, msg)| placeholders(id) == placeholders(msg)).collect();
    if good.len() < total {
        eprintln!("Language {code}: {} entries ignored because their placeholders differ from the English text", total - good.len());
    }
    good
}

fn placeholders(text: &str) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if close > 0 && after[..close].chars().all(|c| c.is_alphanumeric() || c == '_') => {
                out.insert(&after[..close]);
                rest = &after[close + 1..];
            }
            _ => rest = after,
        }
    }
    out
}

/// A value from the header (the msgstr of the empty msgid), e.g. "Language-Name".
fn header_value(text: &str, key: &str) -> Option<String> {
    let marker = format!("{key}:");
    for line in text.lines().take(40) {
        let line = line.trim().trim_matches('"');
        if let Some(rest) = line.strip_prefix(&marker) {
            let value = rest.trim().trim_end_matches("\\n").trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Translated text (the English original if there is no translation).
pub fn tr(text: &'static str) -> &'static str {
    CATALOG.read().ok().and_then(|c| c.as_ref().and_then(|m| m.get(text).copied())).unwrap_or(text)
}

/// Translated text with placeholders: `trf("Copied {n} item(s)", &[("n", &3)])`.
pub fn trf(text: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = tr(text).to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), &value.to_string());
    }
    out
}

/// Reads msgid/msgstr pairs of a .po file (multi-line strings and the usual escapes).
fn parse_po(text: &'static str) -> HashMap<&'static str, &'static str> {
    let mut map = HashMap::new();
    let mut id: Option<String> = None;
    let mut msg: Option<String> = None;
    let mut target = 0; // 1 = msgid, 2 = msgstr
    let mut flush = |id: &mut Option<String>, msg: &mut Option<String>| {
        if let (Some(i), Some(m)) = (id.take(), msg.take()) {
            if !i.is_empty() && !m.is_empty() {
                map.insert(&*Box::leak(i.into_boxed_str()), &*Box::leak(m.into_boxed_str()));
            }
        }
    };
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("msgid ") {
            flush(&mut id, &mut msg);
            id = Some(unquote(rest));
            target = 1;
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            msg = Some(unquote(rest));
            target = 2;
        } else if line.starts_with('"') {
            let piece = unquote(line);
            match target {
                1 => id.get_or_insert_with(String::new).push_str(&piece),
                2 => msg.get_or_insert_with(String::new).push_str(&piece),
                _ => {}
            }
        } else if line.is_empty() || line.starts_with('#') {
            target = if line.is_empty() { 0 } else { target };
        }
    }
    flush(&mut id, &mut msg);
    map
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    let inner = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn po_lesen() {
        let po: &'static str = "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain\\n\"\n\n#: x\nmsgid \"Open\"\nmsgstr \"Öffnen\"\n\nmsgid \"Say \\\"hi\\\"\"\nmsgstr \"\"\n\"Sag \"\n\"\\\"hallo\\\"\"\n";
        let map = parse_po(po);
        assert_eq!(map.get("Open"), Some(&"Öffnen"));
        assert_eq!(map.get("Say \"hi\""), Some(&"Sag \"hallo\""));
        assert_eq!(map.len(), 2);
    }

    /// All literal texts passed to tr()/trf() anywhere in the sources.
    fn source_texts() -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        let mut stack = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("i18n.rs") {
                    out.extend(extract(&std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        out
    }

    /// Every text wrapped in tr()/trf() in the sources has a German translation.
    #[test]
    fn deutsch_vollstaendig() {
        let catalogue = parse_po(include_str!("../po/de.po"));
        let missing: Vec<String> = source_texts().into_iter().filter(|k| !catalogue.contains_key(k.as_str())).collect();
        assert!(missing.is_empty(), "missing German translations:\n{}", missing.join("\n"));
    }

    /// The German catalogue keeps every placeholder of the English text.
    #[test]
    fn deutsch_platzhalter() {
        let catalogue = parse_po(include_str!("../po/de.po"));
        let wrong: Vec<&str> = catalogue.iter().filter(|(id, msg)| placeholders(id) != placeholders(msg)).map(|(id, _)| *id).collect();
        assert!(wrong.is_empty(), "placeholders differ:\n{}", wrong.join("\n"));
    }

    #[test]
    fn platzhalter_pruefung() {
        let mut m = HashMap::new();
        m.insert("Copied {n} item(s)", "{n} kopiert");
        m.insert("Folder {name}", "Ordner {nom}");
        m.insert("Open", "Öffnen");
        let good = checked(m, "test");
        assert_eq!(good.len(), 2);
        assert!(!good.contains_key("Folder {name}"));
        assert_eq!(placeholders("a {x} b {y_1} {} {not ok}"), ["x", "y_1"].into_iter().collect());
        assert_eq!(header_value("msgid \"\"\nmsgstr \"\"\n\"Language-Name: Français\\n\"\n", "Language-Name").as_deref(), Some("Français"));
    }

    /// The translator template po/yotun-files.pot lists every text (from the sources and from the
    /// tables, which the German catalogue covers). Run with UPDATE_TEMPLATE=1 to rewrite it.
    #[test]
    fn vorlage_aktuell() {
        let mut ids = source_texts();
        ids.extend(parse_po(include_str!("../po/de.po")).keys().map(|k| k.to_string()));
        let mut pot = String::from(TEMPLATE_HEADER);
        for id in &ids {
            pot.push_str(&format!("msgid {}\nmsgstr \"\"\n\n", quote(id)));
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("po/yotun-files.pot");
        if std::env::var_os("UPDATE_TEMPLATE").is_some() {
            std::fs::write(&path, &pot).unwrap();
        }
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(current == pot, "po/yotun-files.pot is out of date: run `UPDATE_TEMPLATE=1 cargo test vorlage_aktuell`");
    }

    fn quote(s: &str) -> String {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
    }

    const TEMPLATE_HEADER: &str = "# Translation template for Yotun Files.
#
# How to add a language (no rebuild needed):
#  1. Copy this file to <code>.po, e.g. fr.po or pt_BR.po.
#  2. Fill in every msgstr with the translation of its msgid. Keep every {placeholder} exactly as
#     it is (it is replaced by a number or a name at runtime), keep leading/trailing spaces, and use
#     the usual names of keys in that language (Ctrl, Shift, Enter …). An empty msgstr shows English.
#  3. Set Language and Language-Name below (Language-Name is shown in the language list).
#  4. Put the file into ~/.local/share/yotun-files/languages/ (Settings → Language & Region →
#     Open languages folder) and restart Yotun Files; choose the language in the same place.
#     Entries whose placeholders differ from the English text are ignored.
# Prompt for an AI model: \"Translate every msgstr of this gettext file into <language>. Keep the
# msgid lines unchanged, keep all {placeholders}, return the complete file.\"
msgid \"\"
msgstr \"\"
\"Content-Type: text/plain; charset=UTF-8\\n\"
\"Language: xx\\n\"
\"Language-Name: Name of the language in that language\\n\"

";

    /// String literals passed directly to tr(" / trf(".
    pub(super) fn extract(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for marker in ["tr(\"", "trf(\""] {
            let mut rest = text;
            while let Some(pos) = rest.find(marker) {
                // not part of a longer name (e.g. "attr(")
                let before = rest[..pos].chars().last();
                rest = &rest[pos + marker.len()..];
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let mut lit = String::new();
                let mut chars = rest.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => match chars.next() {
                            Some('n') => lit.push('\n'),
                            Some(o) => lit.push(o),
                            None => {}
                        },
                        '"' => break,
                        c => lit.push(c),
                    }
                }
                out.push(lit);
            }
        }
        out
    }
}
