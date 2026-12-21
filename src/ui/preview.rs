//! Preview panel: shows an image, PDF page, video/audio or text, with the file details below.
//! Used twice: small as the preview column of each column, large as quick look (Space).

use crate::i18n::{tr, trf};
use crate::kern::entry::Entry;
use crate::kern::preview::{self, Kind};
use crate::kern::format;
use crate::platform;
use crate::ui::image::decode_scaled;
use gtk::{gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone)]
pub struct Preview(Rc<Inner>);

struct Inner {
    root: gtk::Box,
    stack: gtk::Stack,
    picture: gtk::Picture,
    video: gtk::Video,
    text: gtk::TextView,
    icon: gtk::Image,
    title: gtk::Label,
    info: gtk::Grid,
    info_rows: Cell<i32>,
    ticket: Cell<u64>,
    shown: RefCell<Option<(PathBuf, Option<i64>)>>,
    large: bool,
}

impl Preview {
    pub fn new(large: bool) -> Preview {
        let picture = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .build();
        let video = gtk::Video::new();
        video.set_autoplay(large); // in quick look it plays right away, as on the Mac
        let text = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .monospace(true)
            .wrap_mode(gtk::WrapMode::None)
            .left_margin(8)
            .top_margin(6)
            .build();
        let icon = gtk::Image::builder().pixel_size(if large { 192 } else { 96 }).build();
        let empty = gtk::Label::new(Some(tr("No selection")));
        empty.add_css_class("dim-label");

        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        // size follows the visible content, not the largest of all possible ones
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);
        stack.add_named(&picture, Some("bild"));
        stack.add_named(&video, Some("video"));
        stack.add_named(&gtk::ScrolledWindow::builder().child(&text).build(), Some("text"));
        stack.add_named(&icon, Some("symbol"));
        stack.add_named(&empty, Some("leer"));
        stack.set_visible_child_name("leer");

        let title = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .xalign(if large { 0.5 } else { 0.0 })
            .justify(if large { gtk::Justification::Center } else { gtk::Justification::Left })
            .selectable(true)
            .build();
        title.add_css_class("titel");
        title.set_can_focus(false); // do not select everything when opening
        let info = gtk::Grid::builder().column_spacing(12).row_spacing(2).build();
        info.add_css_class("angaben");
        if large {
            info.set_halign(gtk::Align::Center);
        }

        let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
        root.add_css_class("vorschau");
        root.append(&stack);
        root.append(&title);
        root.append(&info);

        Preview(Rc::new(Inner {
            root,
            stack,
            picture,
            video,
            text,
            icon,
            title,
            info,
            info_rows: Cell::new(0),
            ticket: Cell::new(0),
            shown: RefCell::new(None),
            large,
        }))
    }

    pub fn root(&self) -> gtk::Box {
        self.0.root.clone()
    }

    /// Stop video/audio and release the file (when hidden).
    pub fn stop(&self) {
        self.0.video.set_file(None::<&gio::File>);
        *self.0.shown.borrow_mut() = None;
    }

    pub fn show(&self, item: Option<(Entry, String)>) {
        let s = &self.0;
        let key = item.as_ref().map(|(e, _)| (e.path.clone(), e.modified));
        if *s.shown.borrow() == key && key.is_some() {
            return; // already shown (e.g. after the folder was reloaded)
        }
        *s.shown.borrow_mut() = key;
        s.ticket.set(s.ticket.get() + 1);
        s.video.set_file(None::<&gio::File>);
        s.picture.set_paintable(None::<&gtk::gdk::Paintable>);
        self.clear_info();

        let Some((entry, content_type)) = item else {
            s.title.set_text("");
            s.stack.set_visible_child_name("leer");
            return;
        };

        s.title.set_text(&entry.name);
        crate::ui::symbole::apply(&s.icon, &entry, &content_type, s.icon.pixel_size().max(64));
        s.stack.set_visible_child_name("symbol");
        self.basic_info(&entry, &content_type);

        let is_text = gio::content_type_is_a(&content_type, "text/plain");
        let path = entry.path.clone();
        let max = if s.large { 2400 } else { 900 };
        // archives: the table of contents, without unpacking
        if !entry.is_dir && crate::kern::archive::kind_of(&entry.name).is_some() {
            self.spawn(
                move || crate::kern::archive::list(&path),
                |p, result| match result {
                    Ok(list) => {
                        let files = list.iter().filter(|e| !e.is_dir).count();
                        // many ZIP files list no folder entries: count the folders from the paths too
                        let mut dirs: std::collections::HashSet<&str> =
                            list.iter().filter(|e| e.is_dir).map(|e| e.path.as_str()).collect();
                        for e in &list {
                            let mut p = e.path.as_str();
                            while let Some(i) = p.rfind('/') {
                                p = &p[..i];
                                dirs.insert(p);
                            }
                        }
                        let folders = dirs.len();
                        let unpacked: u64 = list.iter().filter_map(|e| e.size).sum();
                        p.add_info(tr("Contents"), &trf("{files} files, {folders} folders", &[("files", &files), ("folders", &folders)]));
                        p.add_info(
                            tr("Unpacked"),
                            &trf("{size} ({bytes} bytes)", &[("size", &format::size(unpacked)), ("bytes", &preview::thousands(unpacked))]),
                        );
                        let mut text = String::new();
                        for e in list.iter().take(2000) {
                            // the name first (it matters most in a narrow column), the size behind it
                            if e.is_dir {
                                text.push_str(&format!("{}/\n", e.path));
                            } else {
                                let size = e.size.map(format::size).unwrap_or_default();
                                text.push_str(&format!("{}   {size}\n", e.path));
                            }
                        }
                        if list.len() > 2000 {
                            text.push_str(&trf("… and {n} more", &[("n", &(list.len() - 2000))]));
                        }
                        p.0.text.buffer().set_text(&text);
                        p.0.stack.set_visible_child_name("text");
                    }
                    Err(e) => p.add_info(tr("Contents"), &trf("cannot be read: {error}", &[("error", &e)])),
                },
            );
            return;
        }
        match preview::classify(&content_type, is_text, entry.is_dir) {
            Kind::Image => self.spawn(
                move || decode_scaled(&path, max),
                |p, result| {
                    if let Ok(d) = result {
                        p.0.picture.set_paintable(Some(&d.texture()));
                        p.0.stack.set_visible_child_name("bild");
                        p.add_info(tr("Dimensions"), &trf("{width} × {height} pixels", &[("width", &d.original.0), ("height", &d.original.1)]));
                    }
                },
            ),
            Kind::Pdf => self.spawn(
                move || {
                    let dir = platform::cache_dir().join("pdf-seiten");
                    let _ = std::fs::create_dir_all(&dir);
                    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
                    let png = dir.join(format!("vorschau-{}-{stamp}.png", std::process::id()));
                    let image = platform::render_pdf_page(&path, &png, max as u32)
                        .and_then(|_| decode_scaled(&png, max));
                    let _ = std::fs::remove_file(&png);
                    let details = platform::pdf_info(&path).map(|o| preview::pdf_details(&o)).unwrap_or_default();
                    (image, details)
                },
                |p, (image, details)| {
                    if let Ok(d) = image {
                        p.0.picture.set_paintable(Some(&d.texture()));
                        p.0.stack.set_visible_child_name("bild");
                    }
                    for (k, v) in details {
                        p.add_info(&k, &v);
                    }
                },
            ),
            Kind::Video | Kind::Audio => {
                s.video.set_file(Some(&gio::File::for_path(&entry.path)));
                s.stack.set_visible_child_name("video");
                self.spawn(
                    move || platform::media_info(&path).map(|o| preview::media_details(&o)).unwrap_or_default(),
                    |p, details| {
                        for (k, v) in details {
                            p.add_info(&k, &v);
                        }
                    },
                );
            }
            Kind::Text => self.spawn(
                move || preview::read_text_head(&path, 256 * 1024).ok().flatten(),
                |p, text| {
                    if let Some((text, truncated)) = text {
                        p.0.text.buffer().set_text(&text);
                        p.0.stack.set_visible_child_name("text");
                        if truncated {
                            p.add_info(tr("Note"), tr("only the beginning (256 kB)"));
                        }
                    }
                },
            ),
            Kind::Folder => {
                let large = s.large;
                self.spawn(
                    move || {
                        let count = std::fs::read_dir(&path).map(|rd| rd.count()).ok();
                        // total size only in the large window – can take a while for big folders
                        let total = large.then(|| crate::kern::ops::total_size(&path));
                        (count, total)
                    },
                    |p, (count, total)| {
                        if let Some(n) = count {
                            p.add_info(tr("Contents"), &trf("{n} items", &[("n", &n)]));
                        }
                        if let Some(bytes) = total {
                            p.add_info(
                                tr("Total size"),
                                &trf("{size} ({bytes} bytes)", &[("size", &format::size(bytes)), ("bytes", &preview::thousands(bytes))]),
                            );
                        }
                    },
                );
            }
            Kind::Other => {}
        }
    }

    fn basic_info(&self, entry: &Entry, content_type: &str) {
        self.add_info(tr("Type"), &gio::content_type_get_description(content_type));
        if !entry.is_dir {
            self.add_info(
                tr("Size"),
                &trf("{size} ({bytes} bytes)", &[("size", &format::size(entry.size)), ("bytes", &preview::thousands(entry.size))]),
            );
        }
        let meta = std::fs::metadata(&entry.path).ok();
        if let Some(t) = entry.modified {
            self.add_info(tr("Modified"), &date(t));
        }
        if let Some(created) = meta
            .as_ref()
            .and_then(|m| m.created().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        {
            self.add_info(tr("Created"), &date(created.as_secs() as i64));
        }
        if let Some(rights) = meta.as_ref().and_then(platform::permissions_text) {
            self.add_info(tr("Permissions"), &rights);
        }
        if entry.is_link {
            if let Ok(target) = std::fs::read_link(&entry.path) {
                self.add_info(tr("Links to"), &target.to_string_lossy());
            }
        }
        if let Some(parent) = entry.path.parent() {
            // inside the home folder as ~/…: shorter, and screenshots show no user name
            let home = gtk::glib::home_dir();
            let shown = match parent.strip_prefix(&home) {
                Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
                Ok(rest) => format!("~/{}", rest.display()),
                Err(_) => parent.to_string_lossy().into_owned(),
            };
            self.add_info(tr("Location"), &shown);
        }
    }

    fn add_info(&self, key: &str, value: &str) {
        let s = &self.0;
        let row = s.info_rows.get();
        let k = gtk::Label::builder().label(key).xalign(1.0).yalign(0.0).build();
        k.add_css_class("dim-label");
        let v = gtk::Label::builder()
            .label(value)
            .xalign(0.0)
            .selectable(true)
            .tooltip_text(value)
            .build();
        v.set_can_focus(false); // selectable with the mouse, but not preselected when opening
        if s.large {
            v.set_wrap(true);
            v.set_wrap_mode(pango::WrapMode::WordChar);
            v.set_max_width_chars(60);
        } else {
            // narrow column: ellipsize instead of wrapping (wrapping made the window grow taller)
            // ellipsize paths in the middle (start and folder name stay readable), otherwise at the end
            let middle = key == tr("Location") || key == tr("Links to");
            v.set_ellipsize(if middle { pango::EllipsizeMode::Middle } else { pango::EllipsizeMode::End });
            v.set_hexpand(true);
        }
        s.info.attach(&k, 0, row, 1, 1);
        s.info.attach(&v, 1, row, 1, 1);
        s.info_rows.set(row + 1);
    }

    fn clear_info(&self) {
        let s = &self.0;
        while let Some(child) = s.info.first_child() {
            s.info.remove(&child);
        }
        s.info_rows.set(0);
    }

    /// Background work; the result only counts if nothing else has been selected in the meantime.
    fn spawn<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Preview, T) + 'static,
    ) {
        let ticket = self.0.ticket.get();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(work());
        });
        let weak = Rc::downgrade(&self.0);
        glib::spawn_future_local(async move {
            let Ok(value) = rx.recv().await else { return };
            let Some(inner) = weak.upgrade() else { return };
            if inner.ticket.get() == ticket {
                done(&Preview(inner), value);
            }
        });
    }
}

fn date(secs: i64) -> String {
    glib::DateTime::from_unix_local(secs)
        .ok()
        .and_then(|d| d.format(&crate::kern::format::date_time_pattern(", ")).ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}
