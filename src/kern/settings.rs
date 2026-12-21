//! Settings and "Recently visited" as plain text files in the config directory.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::PathBuf;

/// key=value, one line per entry.
pub struct Settings {
    path: PathBuf,
    values: BTreeMap<String, String>,
}

impl Settings {
    pub fn load(path: PathBuf) -> Self {
        let values = fs::read_to_string(&path)
            .map(|text| {
                text.lines()
                    .filter_map(|l| l.split_once('='))
                    .map(|(k, v)| (k.trim().to_string(), v.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        Settings { path, values }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        if !value.contains('\n') {
            self.values.insert(key.to_string(), value);
        }
    }

    /// Switch: "1" = on, "0" = off, missing = `default`.
    pub fn flag(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Some("1") => true,
            Some("0") => false,
            _ => default,
        }
    }

    pub fn set_flag(&mut self, key: &str, on: bool) {
        self.set(key, if on { "1" } else { "0" });
    }

    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
    }

    /// All entries whose key matches one of the prefixes: exactly `p` or `p.…`.
    pub fn entries_with_prefix(&self, prefixes: &[&str]) -> Vec<(String, String)> {
        self.values
            .iter()
            .filter(|(k, _)| matches_prefix(k, prefixes))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    pub fn remove_with_prefix(&mut self, prefixes: &[&str]) {
        self.values.retain(|k, _| !matches_prefix(k, prefixes));
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text: String = self
            .values
            .iter()
            .map(|(k, v)| format!("{k}={v}\n"))
            .collect();
        fs::write(&self.path, text)
    }
}

fn matches_prefix(key: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| key == *p || key.strip_prefix(p).is_some_and(|rest| rest.starts_with('.') || rest.starts_with('|')))
}

/// Recently visited folders, newest first.
pub struct Recent {
    path: PathBuf,
    items: Vec<PathBuf>,
}

impl Recent {
    const MAX: usize = 12;

    pub fn load(path: PathBuf) -> Self {
        let items = fs::read_to_string(&path)
            .map(|t| t.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect())
            .unwrap_or_default();
        Recent { path, items }
    }

    pub fn items(&self) -> &[PathBuf] {
        &self.items
    }

    pub fn push(&mut self, dir: PathBuf) {
        self.items.retain(|p| p != &dir);
        self.items.insert(0, dir);
        self.items.truncate(Self::MAX);
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text: String = self
            .items
            .iter()
            .map(|p| p.to_string_lossy())
            .filter(|p| !p.contains('\n'))
            .map(|p| format!("{p}\n"))
            .collect();
        fs::write(&self.path, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zuletzt_ohne_doppelte_neueste_vorn() {
        let mut r = Recent { path: PathBuf::new(), items: vec![] };
        r.push("/a".into());
        r.push("/b".into());
        r.push("/a".into());
        assert_eq!(r.items(), [PathBuf::from("/a"), PathBuf::from("/b")]);
        for i in 0..20 {
            r.push(format!("/x{i}").into());
        }
        assert_eq!(r.items().len(), Recent::MAX);
    }
}
