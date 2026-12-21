//! Git markers: state of each file in a Git project (modified, new, staged, conflict,
//! ignored) and the branch. Read-only – Yotun Files changes nothing in the project.

use crate::i18n::{tr, trf};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// deliberately not tracked (.gitignore)
    Ignored,
    /// not in any commit yet
    Untracked,
    /// staged for the next commit
    Staged,
    /// edited since the last commit
    Modified,
    /// two versions do not fit together
    Conflict,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Ignored => tr("ignored (not tracked)"),
            State::Untracked => tr("new (not committed yet)"),
            State::Staged => tr("staged for the next commit"),
            State::Modified => tr("modified, not committed yet"),
            State::Conflict => tr("Conflict"),
        }
    }
}

pub struct Repo {
    pub root: PathBuf,
    pub branch: Option<String>,
    states: HashMap<PathBuf, State>,
}

/// Is the folder inside a Git project? Then its root.
pub fn find_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

/// Reads the state via `git status`. `None` if there is no project or git is missing.
pub fn status(dir: &Path) -> Option<Repo> {
    let root = find_root(dir)?;
    let out = crate::platform::host_command("git")
        .arg("-C")
        .arg(&root)
        .args(["status", "--porcelain=v1", "-z", "--ignored=matching", "--untracked-files=normal"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let branch = crate::platform::host_command("git")
        .arg("-C")
        .arg(&root)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    Some(Repo { states: parse(&out.stdout, &root), root, branch })
}

/// `git status --porcelain=v1 -z`: "XY path\0"; on a rename the old path follows.
pub fn parse(raw: &[u8], root: &Path) -> HashMap<PathBuf, State> {
    let mut out = HashMap::new();
    let mut parts = raw.split(|b| *b == 0).filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        if entry.len() < 4 {
            continue;
        }
        let (x, y) = (entry[0] as char, entry[1] as char);
        let path = String::from_utf8_lossy(&entry[3..]).trim_end_matches('/').to_string();
        if x == 'R' || x == 'C' {
            parts.next(); // old name
        }
        let state = match (x, y) {
            ('?', '?') => State::Untracked,
            ('!', '!') => State::Ignored,
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => State::Conflict,
            (_, 'M') | (_, 'D') | (_, 'T') => State::Modified,
            _ => State::Staged,
        };
        out.insert(root.join(path), state);
    }
    out
}

impl Repo {
    /// State of a file; for folders the "most severe" state inside.
    pub fn state_of(&self, path: &Path, is_dir: bool) -> Option<State> {
        if let Some(s) = self.states.get(path) {
            return Some(*s);
        }
        // inside an ignored or new folder, that folder's state applies
        if let Some(s) = path.ancestors().skip(1).take_while(|a| a.starts_with(&self.root)).find_map(|a| self.states.get(a)) {
            if matches!(s, State::Ignored | State::Untracked) {
                return Some(*s);
            }
        }
        if is_dir {
            return self
                .states
                .iter()
                .filter(|(p, s)| p.starts_with(path) && **s != State::Ignored)
                .map(|(_, s)| *s)
                .max();
        }
        None
    }

    /// "Branch main · 2 modified · 1 new"
    pub fn summary(&self) -> String {
        let count = |st: State| self.states.values().filter(|s| **s == st).count();
        let mut parts = vec![trf("Branch {name}", &[("name", &self.branch.as_deref().unwrap_or("?"))])];
        for (st, text) in [(State::Conflict, "{n} conflicted"), (State::Modified, "{n} modified"), (State::Staged, "{n} staged"), (State::Untracked, "{n} new")] {
            let n = count(st);
            if n > 0 {
                parts.push(trf(text, &[("n", &n)]));
            }
        }
        if parts.len() == 1 {
            parts.push(tr("all committed").into());
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zustaende_lesen() {
        let root = Path::new("/p");
        let raw = b" M src/a.rs\0?? neu.txt\0A  dazu.rs\0R  neu-name.rs\0alt-name.rs\0!! target/\0UU knoten.rs\0";
        let st = parse(raw, root);
        assert_eq!(st[&root.join("src/a.rs")], State::Modified);
        assert_eq!(st[&root.join("neu.txt")], State::Untracked);
        assert_eq!(st[&root.join("dazu.rs")], State::Staged);
        assert_eq!(st[&root.join("neu-name.rs")], State::Staged);
        assert!(!st.contains_key(&root.join("alt-name.rs")));
        assert_eq!(st[&root.join("target")], State::Ignored);
        assert_eq!(st[&root.join("knoten.rs")], State::Conflict);
        let repo = Repo { root: root.into(), branch: Some("main".into()), states: st };
        assert_eq!(repo.state_of(&root.join("src"), true), Some(State::Modified));
        assert_eq!(repo.state_of(&root.join("target/release/x"), false), Some(State::Ignored));
        assert_eq!(repo.state_of(&root.join("sauber.rs"), false), None);
        assert!(repo.summary().starts_with("Branch main · 1 conflicted · 1 modified · 2 staged · 1 new"));
    }

    #[test]
    fn dieses_projekt() {
        // Yotun Files itself lives in a Git project
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let repo = status(here).expect("Git project");
        assert_eq!(repo.root, here);
        assert!(repo.branch.is_some());
        assert_eq!(repo.state_of(&here.join("target"), true), Some(State::Ignored));
    }
}
