use std::cmp::Ordering;

/// "Natural" order as in the Finder: "Bild 2" before "Bild 10", case-insensitive.
#[cfg_attr(not(test), allow(dead_code))]
pub fn natural(a: &str, b: &str) -> Ordering {
    let (ca, cb) = (chunks(a), chunks(b));
    for ((da, ta), (db, tb)) in ca.iter().zip(cb.iter()) {
        let ord = if *da && *db {
            let (x, y) = (ta.trim_start_matches('0'), tb.trim_start_matches('0'));
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        } else {
            ta.to_lowercase().cmp(&tb.to_lowercase())
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    ca.len().cmp(&cb.len()).then_with(|| a.cmp(b))
}

/// Splits into digit and text chunks: "a10b" → [a][10][b].
fn chunks(s: &str) -> Vec<(bool, String)> {
    let mut out: Vec<(bool, String)> = Vec::new();
    for c in s.chars() {
        let digit = c.is_ascii_digit();
        match out.last_mut() {
            Some((d, text)) if *d == digit => text.push(c),
            _ => out.push((digit, c.to_string())),
        }
    }
    out
}

/// Precomputed sort key for `natural` – comparisons without new strings.
/// With 100,000 files that is the difference between a second and an instant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NaturalKey {
    chunks: Vec<(bool, String)>,
    raw: String,
}

impl NaturalKey {
    pub fn new(s: &str) -> NaturalKey {
        let chunks = chunks(s)
            .into_iter()
            .map(|(digit, text)| {
                if digit {
                    (true, text.trim_start_matches('0').to_string())
                } else {
                    (false, text.to_lowercase())
                }
            })
            .collect();
        NaturalKey { chunks, raw: s.to_string() }
    }
}

impl Ord for NaturalKey {
    fn cmp(&self, other: &Self) -> Ordering {
        for ((da, ta), (db, tb)) in self.chunks.iter().zip(other.chunks.iter()) {
            let ord = if *da && *db { ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)) } else { ta.cmp(tb) };
            if ord != Ordering::Equal {
                return ord;
            }
        }
        self.chunks.len().cmp(&other.chunks.len()).then_with(|| self.raw.cmp(&other.raw))
    }
}

impl PartialOrd for NaturalKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::{natural, NaturalKey};
    use std::cmp::Ordering::*;

    #[test]
    fn zahlen_der_groesse_nach() {
        assert_eq!(natural("Bild 2.jpg", "Bild 10.jpg"), Less);
        assert_eq!(natural("Bild 010", "Bild 9"), Greater);
    }

    #[test]
    fn gross_klein_egal() {
        assert_eq!(natural("apfel", "Birne"), Less);
        assert_eq!(natural("Apfel", "birne"), Less);
    }

    #[test]
    fn schluessel_wie_natural() {
        let names = ["Bild 10.jpg", "bild 2.jpg", "Bild 2.jpg", "a10", "a2", "B1", "a1", "x007", "x7", "Zebra", "äpfel"];
        for a in names {
            for b in names {
                assert_eq!(NaturalKey::new(a).cmp(&NaturalKey::new(b)), natural(a, b), "{a} / {b}");
            }
        }
    }

    #[test]
    fn sortiert_liste() {
        let mut v = vec!["a10", "a2", "B1", "a1"];
        v.sort_by(|x, y| natural(x, y));
        assert_eq!(v, ["a1", "a2", "a10", "B1"]);
    }
}

/// Patterns like "*.jpg; bild-??.png": `*` any number, `?` one character, case-insensitive,
/// several patterns separated by `;` or `,`.
pub fn glob_match(patterns: &str, name: &str) -> bool {
    let name: Vec<char> = name.to_lowercase().chars().collect();
    patterns
        .split([';', ','])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .any(|p| {
            let p: Vec<char> = p.to_lowercase().chars().collect();
            glob(&p, &name)
        })
}

fn glob(p: &[char], s: &[char]) -> bool {
    // classic, with backtracking to the last star
    let (mut pi, mut si, mut star, mut mark) = (0, 0, None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod glob_tests {
    use super::glob_match;

    #[test]
    fn muster() {
        assert!(glob_match("*.jpg", "Urlaub.JPG"));
        assert!(!glob_match("*.jpg", "urlaub.jpeg"));
        assert!(glob_match("bild-??.png", "bild-07.png"));
        assert!(!glob_match("bild-??.png", "bild-7.png"));
        assert!(glob_match("*.pdf; *.txt", "a.txt"));
        assert!(glob_match("*", "alles"));
        assert!(glob_match("a*b*c", "axxbyyc"));
        assert!(!glob_match("a*b*c", "axxbyy"));
    }
}
