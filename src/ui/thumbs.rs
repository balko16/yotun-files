//! Thumbnails for the icon view.
//!
//! Uses the shared thumbnail cache (freedesktop, `~/.cache/thumbnails`): what other file managers
//! have already created is reused, and what we create is used by the others.

use crate::kern::entry::Entry;
use crate::platform;
use crate::ui::image::{decode_scaled, Decoded};
use gtk::gdk_pixbuf::Pixbuf;
use gtk::{gdk, glib, prelude::*};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Image,
    Pdf,
    Video,
}

type Request = (PathBuf, i64, Source);

pub struct Thumbs {
    enabled: std::cell::Cell<bool>,
    cache: RefCell<HashMap<PathBuf, gdk::Texture>>,
    failed: RefCell<HashSet<PathBuf>>,
    targets: RefCell<HashMap<PathBuf, glib::WeakRef<gtk::Image>>>,
    wanted: Arc<Mutex<HashSet<PathBuf>>>,
    queue: async_channel::Sender<Request>,
}

/// Which file types have thumbnails.
fn supported(content_type: &str) -> Option<Source> {
    if content_type == "application/pdf" {
        Some(Source::Pdf)
    } else if content_type.starts_with("image/") {
        Some(Source::Image)
    } else if content_type.starts_with("video/") {
        Some(Source::Video)
    } else {
        None
    }
}

impl Thumbs {
    pub fn new() -> Rc<Thumbs> {
        let (queue, requests) = async_channel::unbounded::<Request>();
        let (done_tx, done_rx) = async_channel::unbounded::<(PathBuf, Option<Decoded>)>();
        let wanted: Arc<Mutex<HashSet<PathBuf>>> = Arc::default();

        let still_wanted = wanted.clone();
        std::thread::spawn(move || {
            while let Ok((path, mtime, source)) = requests.recv_blocking() {
                if !still_wanted.lock().map(|w| w.contains(&path)).unwrap_or(false) {
                    continue; // scrolled away or folder changed in the meantime
                }
                let result = match thumbnail(&path, mtime, source) {
                    Ok(d) => Some(d),
                    Err(e) => {
                        if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
                            eprintln!("Thumbnail {}: {e}", path.display());
                        }
                        None
                    }
                };
                if done_tx.send_blocking((path, result)).is_err() {
                    break;
                }
            }
        });

        let thumbs = Rc::new(Thumbs {
            enabled: std::cell::Cell::new(true),
            cache: RefCell::default(),
            failed: RefCell::default(),
            targets: RefCell::default(),
            wanted,
            queue,
        });
        let weak = Rc::downgrade(&thumbs);
        glib::spawn_future_local(async move {
            while let Ok((path, decoded)) = done_rx.recv().await {
                let Some(t) = weak.upgrade() else { break };
                if let Ok(mut w) = t.wanted.lock() {
                    w.remove(&path);
                }
                match decoded {
                    Some(d) => {
                        let texture = d.texture();
                        let target = t.targets.borrow().get(&path).and_then(|w| w.upgrade());
                        if let Some(image) = target {
                            image.set_paintable(Some(&texture));
                        }
                        t.cache.borrow_mut().insert(path, texture);
                    }
                    None => {
                        t.failed.borrow_mut().insert(path);
                    }
                }
            }
        });
        thumbs
    }

    /// Sets the file type icon first, then – once ready – the thumbnail.
    pub fn bind(&self, image: &gtk::Image, entry: &Entry, content_type: &str) {
        crate::ui::symbole::apply(image, entry, content_type, image.pixel_size());
        if !self.enabled.get() {
            return;
        }
        let Some(source) = supported(content_type) else { return };
        if let Some(texture) = self.cache.borrow().get(&entry.path) {
            image.set_paintable(Some(texture));
            return;
        }
        if self.failed.borrow().contains(&entry.path) {
            return;
        }
        self.targets.borrow_mut().insert(entry.path.clone(), image.downgrade());
        let fresh = self.wanted.lock().map(|mut w| w.insert(entry.path.clone())).unwrap_or(false);
        if fresh {
            let _ = self.queue.try_send((entry.path.clone(), entry.modified.unwrap_or(0), source));
        }
    }

    /// Off on network drives.
    pub fn set_enabled(&self, on: bool) {
        self.enabled.set(on);
    }

    pub fn unbind(&self, path: &Path) {
        self.targets.borrow_mut().remove(path);
        if let Ok(mut w) = self.wanted.lock() {
            w.remove(path);
        }
    }

    /// On folder change: drop pending requests, free memory.
    pub fn forget(&self) {
        self.targets.borrow_mut().clear();
        self.cache.borrow_mut().clear();
        self.failed.borrow_mut().clear();
        if let Ok(mut w) = self.wanted.lock() {
            w.clear();
        }
    }
}

/// Runs in the background: fetch from the shared cache, or create anew and store it there.
fn thumbnail(path: &Path, mtime: i64, source: Source) -> Result<Decoded, String> {
    let uri = glib::filename_to_uri(path, None).map_err(|e| e.message().to_string())?;
    let md5 = glib::compute_checksum_for_string(glib::ChecksumType::Md5, &uri).ok_or("md5")?;
    let base = glib::user_cache_dir().join("thumbnails");
    let mtime = mtime.to_string();

    for size in ["large", "x-large", "normal"] {
        let file = base.join(size).join(format!("{md5}.png"));
        if let Ok(p) = Pixbuf::from_file(&file) {
            if p.option("tEXt::Thumb::MTime").as_deref() == Some(mtime.as_str()) {
                return Ok(Decoded::from_pixbuf(&p, (p.width(), p.height())));
            }
        }
    }

    let decoded = match source {
        Source::Image => decode_scaled(path, 256)?,
        Source::Pdf | Source::Video => {
            let dir = platform::cache_dir().join("standbilder");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let png = dir.join(format!("{md5}.png"));
            if source == Source::Pdf {
                platform::render_pdf_page(path, &png, 256)?;
            } else {
                platform::render_video_frame(path, &png, 256)?;
            }
            let d = decode_scaled(&png, 256);
            let _ = std::fs::remove_file(&png);
            d?
        }
    };

    // store in the shared cache (specification: PNG with Thumb::URI and Thumb::MTime)
    let dir = base.join("large");
    if std::fs::create_dir_all(&dir).is_ok() {
        let pixbuf = decoded_to_pixbuf(&decoded);
        let tmp = dir.join(format!("{md5}.png.{}", std::process::id()));
        let saved = pixbuf.savev(
            &tmp,
            "png",
            &[("tEXt::Thumb::URI", uri.as_str()), ("tEXt::Thumb::MTime", mtime.as_str())],
        );
        if saved.is_ok() {
            let _ = std::fs::rename(&tmp, dir.join(format!("{md5}.png")));
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    Ok(decoded)
}

fn decoded_to_pixbuf(d: &Decoded) -> Pixbuf {
    d.to_pixbuf()
}

#[cfg(test)]
mod tests {
    /// Only runs with YOTUN_FILES_TESTBILD=<image>: creates its thumbnail.
    #[test]
    fn vorschaubild_erzeugen() {
        let Some(path) = std::env::var_os("YOTUN_FILES_TESTBILD") else { return };
        let path = std::path::PathBuf::from(path);
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap()
            .duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        if let Err(e) = super::thumbnail(&path, mtime, super::Source::Image) {
            panic!("Thumbnail failed: {e}");
        }
    }
}
