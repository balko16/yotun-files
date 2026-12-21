//! Workspaces: all columns with all their tabs, one or more columns
//! and the split – saved under a name of their own.
//!
//! Every workspace keeps remembering its latest state: whoever switches away and comes back
//! finds everything as they left it. In addition, the current view can be saved at any time
//! as a new workspace under a name.
//!
//! Storage: own file `arbeitsbereiche` (key=value). `reihenfolge=1,4,5`, `aktiv=4`,
//! per workspace `<id>.name` and the view as `<id>|<setting>`.

use crate::i18n::{tr, trf};
use crate::kern::settings::Settings;
use std::path::PathBuf;

/// What belongs to the view (settings keys and their sub-keys).
pub const LAYOUT: [&str; 8] = ["links", "rechts", "dritte", "zweispaltig", "dreispaltig", "einspaltig", "teilung", "teilung2"];

pub struct Workspaces {
    store: Settings,
}

impl Workspaces {
    pub fn load(path: PathBuf) -> Self {
        Workspaces { store: Settings::load(path) }
    }

    pub fn ids(&self) -> Vec<u32> {
        self.store
            .get("reihenfolge")
            .unwrap_or("")
            .split(',')
            .filter_map(|v| v.parse().ok())
            .collect()
    }

    fn set_ids(&mut self, ids: &[u32]) {
        let text: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
        self.store.set("reihenfolge", text.join(","));
    }

    pub fn name(&self, id: u32) -> String {
        // the first workspace is stored as "Default" (earlier "Standard") and shown in the current
        // language: Default / Standard
        match self.store.get(&format!("{id}.name")) {
            None => tr("Workspace").to_string(),
            Some("Default" | "Standard") => tr("Default").to_string(),
            Some(n) => n.to_string(),
        }
    }

    pub fn rename(&mut self, id: u32, name: &str) {
        let name = clean(name);
        if !name.is_empty() {
            self.store.set(&format!("{id}.name"), name);
        }
    }

    pub fn active(&self) -> Option<u32> {
        let ids = self.ids();
        let wanted = self.store.get("aktiv").and_then(|v| v.parse().ok());
        wanted.filter(|w| ids.contains(w)).or_else(|| ids.first().copied())
    }

    pub fn set_active(&mut self, id: u32) {
        self.store.set("aktiv", id.to_string());
    }

    /// New workspace from the current view; placed at the end.
    pub fn add(&mut self, name: &str, settings: &Settings) -> u32 {
        let mut ids = self.ids();
        let id = ids.iter().max().map_or(1, |m| m + 1);
        ids.push(id);
        self.set_ids(&ids);
        let name = clean(name);
        self.store.set(&format!("{id}.name"), if name.is_empty() { trf("Workspace {n}", &[("n", &id)]) } else { name });
        self.snapshot(id, settings);
        id
    }

    pub fn remove(&mut self, id: u32) {
        let ids: Vec<u32> = self.ids().into_iter().filter(|i| *i != id).collect();
        self.set_ids(&ids);
        let own = id.to_string();
        self.store.remove_with_prefix(&[own.as_str()]);
    }

    /// Records the view from the settings as the workspace's state.
    pub fn snapshot(&mut self, id: u32, settings: &Settings) {
        let own = id.to_string();
        // remove the old state (only the view, not the name)
        let old: Vec<String> = self
            .store
            .entries_with_prefix(&[own.as_str()])
            .into_iter()
            .map(|(k, _)| k)
            .filter(|k| k.starts_with(&format!("{own}|")))
            .collect();
        for k in old {
            self.store.remove(&k);
        }
        for (k, v) in settings.entries_with_prefix(&LAYOUT) {
            self.store.set(&format!("{own}|{k}"), v);
        }
    }

    /// Writes the workspace's state into the settings (replaces the current view).
    pub fn apply(&self, id: u32, settings: &mut Settings) {
        settings.remove_with_prefix(&LAYOUT);
        let head = format!("{id}|");
        for (k, v) in self.store.entries_with_prefix(&[id.to_string().as_str()]) {
            if let Some(key) = k.strip_prefix(&head) {
                settings.set(key, v);
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.store.save()
    }
}

fn clean(name: &str) -> String {
    name.replace(['\n', '\r', ','], " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("yotun-files-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn speichern_wechseln_zurueck() {
        let mut s = Settings::load(temp("einst-a"));
        s.set("links", "/home/a");
        s.set("links.reiter", "1");
        s.set("rechts", "/home/b");
        s.set("rechts.2", "/home/c");
        s.set("rechts.reiter", "2");
        s.set("zweispaltig", "1");
        s.set("mac-optik", "1");
        let mut w = Workspaces::load(temp("bereiche-a"));
        let a = w.add("Projekte", &s);
        // another view, saved as the second workspace
        s.remove_with_prefix(&LAYOUT);
        s.set("links", "/tmp");
        s.set("links.reiter", "1");
        let b = w.add("Fotos", &s);
        assert_eq!(w.ids(), vec![a, b]);
        // back to "Projekte": the second tab on the right is back, the "Fotos" folder gone
        w.apply(a, &mut s);
        assert_eq!(s.get("rechts.2"), Some("/home/c"));
        assert_eq!(s.get("links"), Some("/home/a"));
        assert_eq!(s.get("mac-optik"), Some("1"), "other settings stay");
        w.apply(b, &mut s);
        assert_eq!(s.get("links"), Some("/tmp"));
        assert_eq!(s.get("rechts.2"), None);
        w.remove(a);
        assert_eq!(w.ids(), vec![b]);
        assert_eq!(w.name(b), "Fotos");
        assert_eq!(w.active(), Some(b));
    }

    #[test]
    fn vorsilben_genau() {
        let mut s = Settings::load(temp("einst-b"));
        s.set("linksbuendig", "1");
        s.set("links.2.ordner", "/x");
        let found: Vec<String> = s.entries_with_prefix(&["links"]).into_iter().map(|(k, _)| k).collect();
        assert_eq!(found, vec!["links.2.ordner".to_string()]);
    }
}
