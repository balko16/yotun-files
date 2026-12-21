//! Collections: a self-named heading with folders (and single files) below it.
//! A click on the heading shows the contents of all folders together ("combined view");
//! a file in the collection appears there itself.
//! New files in the combined view go into the collection's main folder.
//!
//! Stored as a text file:
//! ```text
//! [Holiday 2027]
//! ziel=/home/user/Pictures/Holiday 2027
//! /home/user/Pictures/Holiday 2027
//! /home/user/Downloads/Bookings
//! ```

use crate::i18n::{tr, trf};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub folders: Vec<PathBuf>,
    /// Main folder; if missing (or no longer in the collection), the first folder applies.
    pub target: Option<PathBuf>,
}

impl Collection {
    pub fn target_dir(&self) -> Option<PathBuf> {
        self.target
            .clone()
            .filter(|t| self.folders.contains(t))
            .or_else(|| self.folders.iter().find(|f| !f.is_file()).cloned())
    }
}

pub struct Collections {
    path: PathBuf,
    pub items: Vec<Collection>,
}

impl Collections {
    pub fn load(path: PathBuf) -> Self {
        let items = fs::read_to_string(&path).map(|t| parse(&t)).unwrap_or_default();
        Collections { path, items }
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&self.path, serialize(&self.items))
    }

    pub fn get(&self, name: &str) -> Option<&Collection> {
        self.items.iter().find(|c| c.name == name)
    }

    fn get_mut(&mut self, name: &str) -> Result<&mut Collection, String> {
        self.items
            .iter_mut()
            .find(|c| c.name == name)
            .ok_or_else(|| trf("Collection “{name}” does not exist.", &[("name", &name)]))
    }

    pub fn create(&mut self, name: &str) -> Result<(), String> {
        let name = valid_name(name)?;
        if self.get(&name).is_some() {
            return Err(trf("Collection “{name}” already exists.", &[("name", &name)]));
        }
        self.items.push(Collection { name, folders: vec![], target: None });
        Ok(())
    }

    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = valid_name(new)?;
        if new != old && self.get(&new).is_some() {
            return Err(trf("Collection “{name}” already exists.", &[("name", &new)]));
        }
        self.get_mut(old)?.name = new;
        Ok(())
    }

    pub fn remove(&mut self, name: &str) {
        self.items.retain(|c| c.name != name);
    }

    pub fn add_folder(&mut self, name: &str, dir: &Path) -> Result<(), String> {
        let c = self.get_mut(name)?;
        if c.folders.iter().any(|f| f == dir) {
            return Err(trf("{dir} is already in “{name}”.", &[("dir", &dir.display()), ("name", &name)]));
        }
        c.folders.push(dir.to_path_buf());
        Ok(())
    }

    pub fn remove_folder(&mut self, name: &str, dir: &Path) -> Result<(), String> {
        let c = self.get_mut(name)?;
        c.folders.retain(|f| f != dir);
        if c.target.as_deref() == Some(dir) {
            c.target = None;
        }
        Ok(())
    }

    pub fn set_target(&mut self, name: &str, dir: &Path) -> Result<(), String> {
        let c = self.get_mut(name)?;
        if !c.folders.iter().any(|f| f == dir) {
            return Err(trf("{dir} does not belong to “{name}”.", &[("dir", &dir.display()), ("name", &name)]));
        }
        c.target = Some(dir.to_path_buf());
        Ok(())
    }
}

fn valid_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(tr("The name must not be empty.").into());
    }
    if name.contains(['[', ']', '\n']) {
        return Err(tr("Square brackets are not allowed in the name.").into());
    }
    Ok(name.to_string())
}

pub fn parse(text: &str) -> Vec<Collection> {
    let mut out: Vec<Collection> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push(Collection { name: name.to_string(), folders: vec![], target: None });
        } else if let Some(current) = out.last_mut() {
            if let Some(t) = line.strip_prefix("ziel=") {
                current.target = Some(PathBuf::from(t));
            } else if !line.is_empty() {
                current.folders.push(PathBuf::from(line));
            }
        }
    }
    out
}

pub fn serialize(items: &[Collection]) -> String {
    let mut out = String::new();
    for c in items {
        out.push_str(&format!("[{}]\n", c.name));
        if let Some(t) = &c.target {
            out.push_str(&format!("ziel={}\n", t.display()));
        }
        for f in &c.folders {
            out.push_str(&format!("{}\n", f.display()));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leer() -> Collections {
        Collections { path: PathBuf::new(), items: vec![] }
    }

    #[test]
    fn anlegen_und_wieder_lesen() {
        let mut c = leer();
        c.create("Holiday 2027").unwrap();
        c.add_folder("Holiday 2027", Path::new("/a")).unwrap();
        c.add_folder("Holiday 2027", Path::new("/b")).unwrap();
        c.set_target("Holiday 2027", Path::new("/b")).unwrap();
        c.create("Fotos").unwrap();
        let text = serialize(&c.items);
        assert_eq!(parse(&text), c.items);
    }

    #[test]
    fn hauptordner() {
        let mut c = leer();
        c.create("S").unwrap();
        assert_eq!(c.get("S").unwrap().target_dir(), None);
        c.add_folder("S", Path::new("/a")).unwrap();
        c.add_folder("S", Path::new("/b")).unwrap();
        assert_eq!(c.get("S").unwrap().target_dir(), Some("/a".into()), "no choice: first folder");
        c.set_target("S", Path::new("/b")).unwrap();
        assert_eq!(c.get("S").unwrap().target_dir(), Some("/b".into()));
        c.remove_folder("S", Path::new("/b")).unwrap();
        assert_eq!(c.get("S").unwrap().target_dir(), Some("/a".into()), "removed: back to the first");
        assert!(c.set_target("S", Path::new("/fremd")).is_err());
    }

    #[test]
    fn namen_pruefen() {
        let mut c = leer();
        assert!(c.create("  ").is_err());
        assert!(c.create("a[b]").is_err());
        c.create("Eins").unwrap();
        assert!(c.create("Eins").is_err());
        c.create("Zwei").unwrap();
        assert!(c.rename("Zwei", "Eins").is_err());
        c.rename("Zwei", "Drei").unwrap();
        assert!(c.get("Drei").is_some());
        assert!(c.add_folder("Drei", Path::new("/x")).is_ok());
        assert!(c.add_folder("Drei", Path::new("/x")).is_err(), "no folder twice");
        c.remove("Drei");
        assert!(c.get("Drei").is_none());
    }
}
