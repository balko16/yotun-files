//! Preview without UI: classify the file kind, read the start of a text, read tool outputs.

use crate::i18n::tr;
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Pdf,
    Video,
    Audio,
    Text,
    Other,
}

/// `is_text`: the system reports that the type is a kind of text (e.g. code, JSON, Markdown).
pub fn classify(content_type: &str, is_text: bool, is_dir: bool) -> Kind {
    if is_dir {
        Kind::Folder
    } else if content_type == "application/pdf" {
        Kind::Pdf
    } else if content_type.starts_with("image/") {
        Kind::Image
    } else if content_type.starts_with("video/") {
        Kind::Video
    } else if content_type.starts_with("audio/") {
        Kind::Audio
    } else if is_text || content_type.starts_with("text/") {
        Kind::Text
    } else {
        Kind::Other
    }
}

/// Reads at most `max` bytes as text. `None` if the file looks binary.
/// Second value: whether it was truncated.
pub fn read_text_head(path: &Path, max: usize) -> std::io::Result<Option<(String, bool)>> {
    let mut file = fs::File::open(path)?;
    let mut buf = Vec::with_capacity(max.min(1 << 20));
    file.by_ref().take(max as u64 + 1).read_to_end(&mut buf)?;
    let truncated = buf.len() > max;
    buf.truncate(max);
    if buf.contains(&0) {
        return Ok(None);
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if truncated {
        // do not end in the middle of a line
        if let Some(cut) = text.rfind('\n') {
            text.truncate(cut);
        }
    }
    Ok(Some((text, truncated)))
}

/// Splits lines "Key: value" (pdfinfo) or "key=value" (ffprobe) into pairs.
pub fn parse_pairs(output: &str, separator: char) -> Vec<(String, String)> {
    output
        .lines()
        .filter_map(|l| l.split_once(separator))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .filter(|(_, v)| !v.is_empty() && v != "N/A")
        .collect()
}

/// Details from `pdfinfo` for the preview.
pub fn pdf_details(output: &str) -> Vec<(String, String)> {
    let pairs = parse_pairs(output, ':');
    let mut out = Vec::new();
    for (key, label) in [("Pages", "Pages"), ("Title", "Title"), ("Author", "Author"), ("Creator", "Created with")] {
        if let Some((_, v)) = pairs.iter().find(|(k, _)| k == key) {
            out.push((tr(label).to_string(), v.clone()));
        }
    }
    out
}

/// Details from `ffprobe -show_entries format=duration:stream=codec_type,codec_name,width,height`.
pub fn media_details(output: &str) -> Vec<(String, String)> {
    let pairs = parse_pairs(output, '=');
    let mut out = Vec::new();
    if let Some(secs) = pairs
        .iter()
        .find(|(k, _)| k == "duration")
        .and_then(|(_, v)| v.parse::<f64>().ok())
    {
        out.push((tr("Duration").to_string(), duration(secs)));
    }
    let width = pairs.iter().find(|(k, _)| k == "width").map(|(_, v)| v.clone());
    let height = pairs.iter().find(|(k, _)| k == "height").map(|(_, v)| v.clone());
    if let (Some(w), Some(h)) = (width, height) {
        out.push((tr("Resolution").to_string(), format!("{w} × {h}")));
    }
    let codecs: Vec<String> = pairs
        .iter()
        .filter(|(k, _)| k == "codec_name")
        .map(|(_, v)| v.clone())
        .collect();
    if !codecs.is_empty() {
        out.push((tr("Codec").to_string(), codecs.join(", ")));
    }
    out
}

/// 3725.4 → "1:02:05", 75 → "1:15".
pub fn duration(secs: f64) -> String {
    let total = secs.round().max(0.0) as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// 1234567 → "1,234,567" (separator from the region settings).
pub fn thousands(n: u64) -> String {
    crate::kern::format::thousands(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn einordnen() {
        assert_eq!(classify("image/jpeg", false, false), Kind::Image);
        assert_eq!(classify("application/pdf", false, false), Kind::Pdf);
        assert_eq!(classify("application/json", true, false), Kind::Text);
        assert_eq!(classify("text/markdown", false, false), Kind::Text);
        assert_eq!(classify("video/mp4", false, false), Kind::Video);
        assert_eq!(classify("audio/mpeg", false, false), Kind::Audio);
        assert_eq!(classify("application/zip", false, false), Kind::Other);
        assert_eq!(classify("inode/directory", false, true), Kind::Folder);
    }

    #[test]
    fn text_und_binaer() {
        let dir = std::env::temp_dir().join(format!("yotun-files-vorschau-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let t = dir.join("a.txt");
        fs::write(&t, "zeile 1\nzeile 2\nzeile 3\n").unwrap();
        assert_eq!(read_text_head(&t, 1000).unwrap(), Some(("zeile 1\nzeile 2\nzeile 3\n".into(), false)));
        assert_eq!(read_text_head(&t, 10).unwrap(), Some(("zeile 1".into(), true)));
        let b = dir.join("b.bin");
        fs::write(&b, [1u8, 0, 2, 3]).unwrap();
        assert_eq!(read_text_head(&b, 1000).unwrap(), None);
    }

    #[test]
    fn pdfinfo_lesen() {
        let out = "Title:           Rechnung 4711\nAuthor:          \nPages:           3\nProducer:        x\n";
        assert_eq!(
            pdf_details(out),
            vec![("Pages".into(), "3".into()), ("Title".into(), "Rechnung 4711".into())]
        );
    }

    #[test]
    fn ffprobe_lesen() {
        let out = "codec_name=h264\ncodec_type=video\nwidth=1920\nheight=1080\ncodec_name=aac\ncodec_type=audio\nwidth=N/A\nduration=3725.4\n";
        let d = media_details(out);
        assert_eq!(d[0], ("Duration".into(), "1:02:05".into()));
        assert_eq!(d[1], ("Resolution".into(), "1920 × 1080".into()));
        assert_eq!(d[2], ("Codec".into(), "h264, aac".into()));
    }

    #[test]
    fn zahlen() {
        let de = crate::kern::format::defaults_for("de_DE.UTF-8");
        assert_eq!(crate::kern::format::thousands_with(0, &de), "0");
        assert_eq!(crate::kern::format::thousands_with(999, &de), "999");
        assert_eq!(crate::kern::format::thousands_with(1_234_567, &de), "1.234.567");
        assert_eq!(duration(75.0), "1:15");
    }
}
