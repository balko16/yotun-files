//! Servers in the sidebar: the ones you connected to via “Connect to server …” (saved) and the
//! short names from `~/.ssh/config` (each one becomes `sftp://name/`, so ssh uses its key and
//! settings – no password). Short names can be hidden (e.g. a production server you must not
//! browse); hidden ones stay hidden until you show them again.
//!
//! Stored as a text file, one entry per line:
//! ```text
//! server	Office share	smb://nas/office
//! hidden	production
//! ```

use std::fs;
use std::io;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub uri: String,
    /// From `~/.ssh/config` (can be hidden) rather than saved by you (can be removed).
    pub from_ssh: bool,
}

pub struct Servers {
    path: PathBuf,
    pub saved: Vec<(String, String)>,
    pub hidden: Vec<String>,
}

impl Servers {
    pub fn load(path: PathBuf) -> Self {
        let text = fs::read_to_string(&path).unwrap_or_default();
        let (saved, hidden) = parse(&text);
        // addresses saved by an older version may still carry a password: never keep or show it
        let had_password = saved.iter().any(|(_, uri)| without_password(uri) != *uri);
        let saved = saved.into_iter().map(|(name, uri)| (name, without_password(&uri))).collect();
        let servers = Servers { path, saved, hidden };
        if had_password {
            let _ = servers.save(); // and remove it from the file
        }
        servers
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&self.path, serialize(&self.saved, &self.hidden))
    }

    /// Saved servers first, then the ssh short names that are not hidden and not saved already.
    pub fn list(&self, ssh_config: &str) -> Vec<Server> {
        let mut out: Vec<Server> = self
            .saved
            .iter()
            .map(|(name, uri)| Server { name: name.clone(), uri: uri.clone(), from_ssh: false })
            .collect();
        for host in ssh_hosts(ssh_config) {
            let uri = format!("sftp://{host}/");
            if self.hidden.contains(&host) || out.iter().any(|s| s.uri == uri) {
                continue;
            }
            out.push(Server { name: host, uri, from_ssh: true });
        }
        out
    }

    /// Remember a server you connected to (once; the address decides).
    pub fn add(&mut self, name: &str, uri: &str) {
        // a password typed into the address is never written down (the keyring keeps it)
        let uri = without_password(uri);
        if !self.saved.iter().any(|(_, u)| *u == uri) {
            self.saved.push((name.to_string(), uri));
        }
    }

    pub fn remove(&mut self, uri: &str) {
        self.saved.retain(|(_, u)| u != uri);
    }

    pub fn hide(&mut self, host: &str) {
        if !self.hidden.iter().any(|h| h == host) {
            self.hidden.push(host.to_string());
        }
    }
}

/// The address without a password: “ftp://bob:secret@host/x” → “ftp://bob@host/x”. For saving and
/// showing – connecting keeps the full address, GVfs then remembers the password in the keyring.
pub fn without_password(uri: &str) -> String {
    let Some((scheme, rest)) = uri.split_once("://") else { return uri.to_string() };
    let end = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    match authority.rsplit_once('@') {
        Some((userinfo, host)) => {
            let user = userinfo.split_once(':').map(|(u, _)| u).unwrap_or(userinfo);
            format!("{scheme}://{user}@{host}{path}")
        }
        None => uri.to_string(),
    }
}

/// Short display name for an address: “sftp://alice@server/home/x” → “server/home/x”.
pub fn name_for(uri: &str) -> String {
    let rest = uri.split_once("://").map(|(_, r)| r).unwrap_or(uri);
    let rest = rest.rsplit_once('@').map(|(_, r)| r).unwrap_or(rest);
    rest.trim_end_matches('/').to_string()
}

/// The `Host` names of an ssh config, without patterns (`*`, `?`, `!`).
pub fn ssh_hosts(config: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in config.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Host ").or_else(|| line.strip_prefix("Host\t")) else { continue };
        for name in rest.split_whitespace() {
            if name.contains(['*', '?', '!']) || out.iter().any(|n| n == name) {
                continue;
            }
            out.push(name.to_string());
        }
    }
    out
}

fn parse(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let (mut saved, mut hidden) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let mut parts = line.split('\t');
        match (parts.next(), parts.next(), parts.next()) {
            (Some("server"), Some(name), Some(uri)) if !uri.is_empty() => saved.push((name.to_string(), uri.to_string())),
            (Some("hidden"), Some(host), _) if !host.is_empty() => hidden.push(host.to_string()),
            _ => {}
        }
    }
    (saved, hidden)
}

fn serialize(saved: &[(String, String)], hidden: &[String]) -> String {
    let mut out = String::new();
    for (name, uri) in saved {
        out.push_str(&format!("server\t{name}\t{uri}\n"));
    }
    for h in hidden {
        out.push_str(&format!("hidden\t{h}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwort_wird_nie_gespeichert() {
        assert_eq!(without_password("ftp://bob:secret@example.org/pub"), "ftp://bob@example.org/pub");
        assert_eq!(without_password("sftp://alice@host/"), "sftp://alice@host/");
        assert_eq!(without_password("smb://nas/office"), "smb://nas/office");
        assert_eq!(without_password("dav://u:p%40ss@h"), "dav://u@h");
        let mut s = Servers { path: PathBuf::from("/nonexistent"), saved: vec![], hidden: vec![] };
        s.add("x", "ftp://bob:secret@example.org/");
        assert_eq!(s.saved[0].1, "ftp://bob@example.org/");
    }

    const CONFIG: &str = "Host pi\n    HostName 10.0.0.2\nHost web web-alt\n  User x\nHost *\n  ServerAliveInterval 30\nHost !bad ok?\n";

    #[test]
    fn kurznamen_aus_ssh_config() {
        assert_eq!(ssh_hosts(CONFIG), vec!["pi", "web", "web-alt"]);
    }

    #[test]
    fn liste_gespeichert_ausgeblendet() {
        let dir = std::env::temp_dir().join(format!("yotun-server-test-{}", std::process::id()));
        let mut s = Servers::load(dir.join("server"));
        s.add("Office", "smb://nas/office");
        s.add("Office again", "smb://nas/office");
        s.add("Pi", "sftp://pi/");
        s.hide("web");
        s.save().unwrap();
        let s = Servers::load(dir.join("server"));
        let names: Vec<String> = s.list(CONFIG).into_iter().map(|x| x.name).collect();
        // saved first, the ssh "pi" is already saved, "web" is hidden
        assert_eq!(names, vec!["Office", "Pi", "web-alt"]);
        assert_eq!(name_for("sftp://alice@server/home/x/"), "server/home/x");
        let _ = std::fs::remove_dir_all(dir);
    }
}
