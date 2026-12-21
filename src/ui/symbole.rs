//! Colorful file and folder icons following the design proposal, drawn by the
//! program itself: they look the same on every Linux, independent of the icon theme.
//!
//! - Folders: yellow, with an emblem matching the name (gear for "config", flask for "tests" …).
//! - Files: colored badge with an abbreviation (PDF red, spreadsheets green, archives purple …),
//!   images with mountains and sun, videos with a play sign, text as a sheet with lines.
//!
//! Can be switched off (Settings → File list → "File icons"): then the system theme's icons are used again.

use crate::kern::entry::Entry;
use gtk::{cairo, gdk, gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f64::consts::PI;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(true) };
    static CACHE: RefCell<HashMap<(String, i32), gdk::Texture>> = RefCell::new(HashMap::new());
}

pub fn set_enabled(on: bool) {
    ON.with(|c| c.set(on));
}

pub fn enabled() -> bool {
    ON.with(|c| c.get())
}

/// Sets the icon of an entry (colorful or from the system theme).
pub fn apply(image: &gtk::Image, entry: &Entry, content_type: &str, size: i32) {
    if !enabled() {
        image.set_from_gicon(&gio::content_type_get_icon(content_type));
        return;
    }
    let kind = if entry.is_dir { Kind::Folder(emblem_for(&entry.name)) } else { file_kind(&entry.name, content_type) };
    image.set_paintable(Some(&texture(&kind, size)));
}

// ---- Kinds ----

#[derive(Clone, Copy, PartialEq, Debug)]
enum Emblem {
    None,
    Gear,
    Database,
    Doc,
    Image,
    Code,
    Git,
    Download,
    Cloud,
    Flask,
    Wrench,
    Hammer,
    Globe,
    Clock,
    Note,
    Play,
    Cube,
    Lock,
    Pencil,
    Chart,
    Terminal,
    Monitor,
    Star,
    Person,
    Home,
    List,
}

enum Kind {
    Folder(Emblem),
    /// Colored badge with an abbreviation
    Badge(&'static str, String),
    Picture,
    Video,
    Audio,
    Text,
    Plain(String),
}

impl Kind {
    fn key(&self) -> String {
        match self {
            Kind::Folder(e) => format!("ordner-{e:?}"),
            Kind::Badge(c, t) => format!("marke-{c}-{t}"),
            Kind::Picture => "bild".into(),
            Kind::Video => "video".into(),
            Kind::Audio => "audio".into(),
            Kind::Text => "text".into(),
            Kind::Plain(t) => format!("blatt-{t}"),
        }
    }
}

/// Emblem by folder name. First the whole name, then its word parts (bilder-eingang → bilder).
fn emblem_for(name: &str) -> Emblem {
    let lower = name.to_lowercase();
    let lower = lower.trim_start_matches('.');
    let by_word = |w: &str| -> Emblem {
        match w {
            "config" | "configs" | "conf" | "settings" | "einstellungen" | "etc" | "konfig" => Emblem::Gear,
            "database" | "databases" | "db" | "data" | "daten" | "sql" | "migrations" | "storage" => Emblem::Database,
            "docs" | "doc" | "documentation" | "dokumente" | "documents" | "dokumentation" | "notes" | "notizen" | "texte" => Emblem::Doc,
            "bilder" | "images" | "img" | "pictures" | "photos" | "fotos" | "assets" | "icons" | "screenshots" => Emblem::Image,
            "src" | "source" | "sources" | "code" | "lib" | "libs" | "include" => Emblem::Code,
            "git" | "github" | "gitlab" => Emblem::Git,
            "downloads" | "download" => Emblem::Download,
            "deploy" | "upload" | "uploads" | "cloud" | "release" | "releases" | "dist" | "nextcloud" | "dropbox" => Emblem::Cloud,
            "tests" | "test" | "spec" | "specs" | "testdateien" | "testdaten" => Emblem::Flask,
            "tools" | "werkzeuge" | "utils" | "helpers" => Emblem::Wrench,
            "build" | "target" | "out" | "bauen" => Emblem::Hammer,
            "public" | "web" | "www" | "html" | "site" | "static" | "static-export" => Emblem::Globe,
            "tmp" | "temp" | "cache" | "caches" => Emblem::Clock,
            "musik" | "music" | "audio" | "sounds" | "podcasts" => Emblem::Note,
            "videos" | "video" | "filme" | "movies" | "demo" | "demos" => Emblem::Play,
            "node_modules" | "vendor" | "packages" | "pakete" | "app" | "apps" | "bootstrap" | "resources" | "modules" => Emblem::Cube,
            "ssh" | "secrets" | "private" | "privat" | "keys" | "gnupg" | "audits" | "audit" | "security" => Emblem::Lock,
            "design" | "entwürfe" | "entwuerfe" | "drafts" | "sketches" | "vorlagen" | "templates" => Emblem::Pencil,
            "output" | "reports" | "berichte" | "stats" | "statistik" | "graphify-out" | "auswertung" => Emblem::Chart,
            "bin" | "scripts" | "skripte" | "script" | "shell" | "routes" => Emblem::Terminal,
            "desktop" | "schreibtisch" => Emblem::Monitor,
            "favoriten" | "favorites" | "ai" | "ki" | "ai_review" => Emblem::Star,
            "arbeiten" | "users" | "team" | "kunden" | "kontakte" | "contacts" => Emblem::Person,
            "home" | "zuhause" => Emblem::Home,
            "logging" | "logs" | "log" | "lang" | "listen" => Emblem::List,
            _ => Emblem::None,
        }
    };
    let whole = by_word(lower);
    if whole != Emblem::None {
        return whole;
    }
    lower
        .split(|c: char| c == '-' || c == '_' || c == ' ' || c == '.')
        .map(by_word)
        .find(|e| *e != Emblem::None)
        .unwrap_or(Emblem::None)
}

fn file_kind(name: &str, content_type: &str) -> Kind {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let label = || ext.to_uppercase().chars().take(4).collect::<String>();
    match ext.as_str() {
        "pdf" => return Kind::Badge("rot", "PDF".into()),
        "csv" | "tsv" => return Kind::Badge("gruen", "CSV".into()),
        "xls" | "xlsx" | "ods" | "numbers" => return Kind::Badge("gruen", "XLS".into()),
        "doc" | "docx" | "odt" | "rtf" | "pages" => return Kind::Badge("blau", "DOC".into()),
        "ppt" | "pptx" | "odp" | "key" => return Kind::Badge("orange", "PPT".into()),
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "rar" | "zst" => return Kind::Badge("lila", label()),
        "exe" | "msi" | "deb" | "rpm" | "appimage" | "flatpak" | "apk" | "dmg" | "pkg" => return Kind::Badge("schiefer", label()),
        "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "php" | "c" | "h" | "cpp" | "hpp" | "go" | "java" | "kt" | "rb" | "sh" | "bash"
        | "html" | "css" | "scss" | "json" | "toml" | "yaml" | "yml" | "xml" | "sql" | "lua" | "swift" | "vue" => {
            return Kind::Badge("petrol", label())
        }
        "ttf" | "otf" | "woff" | "woff2" => return Kind::Badge("rosa", "Aa".into()),
        "iso" | "img" => return Kind::Badge("schiefer", label()),
        _ => {}
    }
    if content_type.starts_with("image/") {
        Kind::Picture
    } else if content_type.starts_with("video/") {
        Kind::Video
    } else if content_type.starts_with("audio/") {
        Kind::Audio
    } else if content_type.starts_with("text/") || matches!(ext.as_str(), "md" | "txt" | "log" | "ini" | "cfg" | "conf") {
        Kind::Text
    } else {
        Kind::Plain(label())
    }
}

fn badge_color(name: &str) -> (f64, f64, f64) {
    match name {
        "rot" => rgb(0xe0, 0x3e, 0x3e),
        "gruen" => rgb(0x2e, 0xa0, 0x5c),
        "blau" => rgb(0x2f, 0x6f, 0xd8),
        "orange" => rgb(0xea, 0x7a, 0x2a),
        "lila" => rgb(0x8b, 0x4f, 0xd0),
        "petrol" => rgb(0x1f, 0x8a, 0x9a),
        "rosa" => rgb(0xd9, 0x4f, 0x8f),
        _ => rgb(0x5b, 0x67, 0x78),
    }
}

fn rgb(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0)
}

// ---- Drawing ----

fn texture(kind: &Kind, size: i32) -> gdk::Texture {
    let key = (kind.key(), size);
    if let Some(t) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return t;
    }
    // draw at twice the displayed resolution: sharp on high-resolution screens too
    let px = (size * 2).max(16);
    let t = draw(kind, px);
    CACHE.with(|c| c.borrow_mut().insert(key, t.clone()));
    t
}

fn draw(kind: &Kind, px: i32) -> gdk::Texture {
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, px, px).expect("drawing surface");
    {
        let cr = cairo::Context::new(&surface).expect("Zeichner");
        cr.scale(px as f64, px as f64); // units 0..1
        match kind {
            Kind::Folder(emblem) => folder(&cr, *emblem, px),
            Kind::Badge(color, text) => badge(&cr, badge_color(color), text, px),
            Kind::Picture => picture(&cr),
            Kind::Video => {
                rounded(&cr, 0.12, 0.12, 0.76, 0.76, 0.16);
                cr.set_source_rgb(0.84, 0.29, 0.42);
                let _ = cr.fill();
                cr.set_source_rgb(1.0, 1.0, 1.0);
                play(&cr, 0.5, 0.5, 0.2);
            }
            Kind::Audio => {
                rounded(&cr, 0.12, 0.12, 0.76, 0.76, 0.16);
                cr.set_source_rgb(0.93, 0.45, 0.25);
                let _ = cr.fill();
                cr.set_source_rgb(1.0, 1.0, 1.0);
                note(&cr, 0.5, 0.5, 0.22);
            }
            Kind::Text => page(&cr, None, px),
            Kind::Plain(t) => page(&cr, Some(t), px),
        }
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.take_data().map(|d| d.to_vec()).unwrap_or_default();
    gdk::MemoryTexture::new(px, px, gdk::MemoryFormat::B8g8r8a8Premultiplied, &glib::Bytes::from_owned(data), stride).upcast()
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn text(cr: &cairo::Context, s: &str, cx: f64, cy: f64, height: f64, px: i32) {
    // set the font in pixels, then back to units
    cr.save().ok();
    cr.scale(1.0 / px as f64, 1.0 / px as f64);
    let layout = pangocairo::functions::create_layout(cr);
    let mut font = pango::FontDescription::from_string("Sans Bold");
    font.set_absolute_size(height * px as f64 * pango::SCALE as f64);
    layout.set_font_description(Some(&font));
    layout.set_text(s);
    let (_, logical) = layout.pixel_extents();
    let (w, h) = (logical.width() as f64, logical.height() as f64);
    // too wide: make it smaller
    let max = 0.76 * px as f64;
    if w > max {
        font.set_absolute_size(height * px as f64 * pango::SCALE as f64 * max / w);
        layout.set_font_description(Some(&font));
    }
    let (_, logical) = layout.pixel_extents();
    let (w2, h2) = (logical.width() as f64, logical.height() as f64);
    let _ = (w, h);
    cr.move_to(cx * px as f64 - w2 / 2.0, cy * px as f64 - h2 / 2.0);
    pangocairo::functions::show_layout(cr, &layout);
    cr.restore().ok();
}

fn badge(cr: &cairo::Context, (r, g, b): (f64, f64, f64), label: &str, px: i32) {
    rounded(cr, 0.06, 0.1, 0.88, 0.8, 0.16);
    let grad = cairo::LinearGradient::new(0.0, 0.1, 0.0, 0.9);
    grad.add_color_stop_rgb(0.0, (r * 1.08).min(1.0), (g * 1.08).min(1.0), (b * 1.08).min(1.0));
    grad.add_color_stop_rgb(1.0, r * 0.9, g * 0.9, b * 0.9);
    let _ = cr.set_source(&grad);
    let _ = cr.fill();
    cr.set_source_rgb(1.0, 1.0, 1.0);
    text(cr, label, 0.5, 0.5, 0.3, px);
}

fn picture(cr: &cairo::Context) {
    rounded(cr, 0.12, 0.16, 0.76, 0.68, 0.12);
    cr.set_source_rgb(0.18, 0.47, 0.87);
    let _ = cr.fill();
    // mountains
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.move_to(0.2, 0.74);
    cr.line_to(0.4, 0.46);
    cr.line_to(0.52, 0.6);
    cr.line_to(0.62, 0.5);
    cr.line_to(0.8, 0.74);
    cr.close_path();
    let _ = cr.fill();
    // sun
    cr.arc(0.66, 0.33, 0.065, 0.0, 2.0 * PI);
    let _ = cr.fill();
}

fn page(cr: &cairo::Context, label: Option<&str>, px: i32) {
    let (x, y, w, h, fold) = (0.2, 0.1, 0.6, 0.8, 0.18);
    cr.move_to(x + 0.05, y);
    cr.line_to(x + w - fold, y);
    cr.line_to(x + w, y + fold);
    cr.line_to(x + w, y + h - 0.05);
    cr.arc(x + w - 0.05, y + h - 0.05, 0.05, 0.0, PI / 2.0);
    cr.line_to(x + 0.05, y + h);
    cr.arc(x + 0.05, y + h - 0.05, 0.05, PI / 2.0, PI);
    cr.line_to(x, y + 0.05);
    cr.arc(x + 0.05, y + 0.05, 0.05, PI, 1.5 * PI);
    cr.close_path();
    cr.set_source_rgb(1.0, 1.0, 1.0);
    let _ = cr.fill_preserve();
    cr.set_source_rgb(0.62, 0.64, 0.67);
    cr.set_line_width(0.035);
    let _ = cr.stroke();
    // dog-ear
    cr.move_to(x + w - fold, y);
    cr.line_to(x + w - fold, y + fold);
    cr.line_to(x + w, y + fold);
    let _ = cr.stroke();
    match label {
        Some(t) if !t.is_empty() => {
            cr.set_source_rgb(0.42, 0.45, 0.5);
            text(cr, t, 0.5, 0.62, 0.16, px);
        }
        _ => {
            cr.set_source_rgb(0.7, 0.72, 0.75);
            cr.set_line_width(0.04);
            for i in 0..4 {
                let ly = 0.4 + i as f64 * 0.11;
                cr.move_to(x + 0.1, ly);
                cr.line_to(x + w - if i == 3 { 0.24 } else { 0.1 }, ly);
            }
            let _ = cr.stroke();
        }
    }
}

fn folder(cr: &cairo::Context, emblem: Emblem, px: i32) {
    // back wall with tab
    cr.move_to(0.08, 0.26);
    cr.arc(0.14, 0.22, 0.06, PI, 1.5 * PI);
    cr.line_to(0.38, 0.16);
    cr.line_to(0.46, 0.24);
    cr.line_to(0.86, 0.24);
    cr.arc(0.86, 0.3, 0.06, 1.5 * PI, 0.0);
    cr.line_to(0.92, 0.78);
    cr.line_to(0.08, 0.78);
    cr.close_path();
    cr.set_source_rgb(0.94, 0.66, 0.16);
    let _ = cr.fill();
    // front with a soft gradient
    rounded(cr, 0.06, 0.32, 0.88, 0.54, 0.07);
    let grad = cairo::LinearGradient::new(0.0, 0.32, 0.0, 0.86);
    grad.add_color_stop_rgb(0.0, 1.0, 0.83, 0.36);
    grad.add_color_stop_rgb(1.0, 0.98, 0.72, 0.2);
    let _ = cr.set_source(&grad);
    let _ = cr.fill();
    // fine edge at the top
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.45);
    cr.set_line_width(0.015);
    cr.move_to(0.12, 0.335);
    cr.line_to(0.88, 0.335);
    let _ = cr.stroke();
    if emblem != Emblem::None && px >= 24 {
        cr.set_source_rgba(0.66, 0.38, 0.02, 0.9);
        draw_emblem(cr, emblem, 0.5, 0.6, 0.15, px);
    }
}

/// Emblem in folder color, center (cx, cy), half size r.
fn draw_emblem(cr: &cairo::Context, e: Emblem, cx: f64, cy: f64, r: f64, px: i32) {
    cr.set_line_width(r * 0.28);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    match e {
        Emblem::None => {}
        Emblem::Gear => {
            for i in 0..8 {
                let a = i as f64 * PI / 4.0;
                cr.save().ok();
                cr.translate(cx, cy);
                cr.rotate(a);
                cr.rectangle(-r * 0.18, -r * 1.05, r * 0.36, r * 0.5);
                cr.restore().ok();
            }
            let _ = cr.fill();
            cr.arc(cx, cy, r * 0.72, 0.0, 2.0 * PI);
            cr.arc_negative(cx, cy, r * 0.3, 2.0 * PI, 0.0);
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            let _ = cr.fill();
            cr.set_fill_rule(cairo::FillRule::Winding);
        }
        Emblem::Database => {
            for i in 0..3 {
                let y = cy - r * 0.7 + i as f64 * r * 0.7;
                cr.save().ok();
                cr.translate(cx, y);
                cr.scale(1.0, 0.38);
                cr.arc(0.0, 0.0, r * 0.85, 0.0, 2.0 * PI);
                cr.restore().ok();
                let _ = cr.stroke();
            }
            cr.move_to(cx - r * 0.85, cy - r * 0.7);
            cr.line_to(cx - r * 0.85, cy + r * 0.7);
            cr.move_to(cx + r * 0.85, cy - r * 0.7);
            cr.line_to(cx + r * 0.85, cy + r * 0.7);
            let _ = cr.stroke();
        }
        Emblem::Doc | Emblem::List => {
            if e == Emblem::Doc {
                rounded(cr, cx - r * 0.7, cy - r, r * 1.4, r * 2.0, r * 0.2);
                let _ = cr.stroke();
            }
            for i in 0..3 {
                let y = cy - r * 0.45 + i as f64 * r * 0.45;
                let (x0, x1) = if e == Emblem::Doc { (cx - r * 0.35, cx + r * 0.35) } else { (cx - r * 0.45, cx + r * 0.9) };
                if e == Emblem::List {
                    cr.arc(cx - r * 0.85, y, r * 0.12, 0.0, 2.0 * PI);
                    let _ = cr.fill();
                }
                cr.move_to(x0, y);
                cr.line_to(x1, y);
                let _ = cr.stroke();
            }
        }
        Emblem::Image => {
            rounded(cr, cx - r, cy - r * 0.75, r * 2.0, r * 1.5, r * 0.2);
            let _ = cr.stroke();
            cr.move_to(cx - r * 0.65, cy + r * 0.45);
            cr.line_to(cx - r * 0.15, cy - r * 0.15);
            cr.line_to(cx + r * 0.2, cy + r * 0.2);
            cr.line_to(cx + r * 0.45, cy);
            cr.line_to(cx + r * 0.7, cy + r * 0.45);
            let _ = cr.stroke();
            cr.arc(cx + r * 0.4, cy - r * 0.35, r * 0.14, 0.0, 2.0 * PI);
            let _ = cr.fill();
        }
        Emblem::Code => text(cr, "</>", cx, cy, r * 1.25, px),
        Emblem::Terminal => {
            rounded(cr, cx - r, cy - r * 0.8, r * 2.0, r * 1.6, r * 0.2);
            let _ = cr.stroke();
            cr.move_to(cx - r * 0.55, cy - r * 0.3);
            cr.line_to(cx - r * 0.15, cy);
            cr.line_to(cx - r * 0.55, cy + r * 0.3);
            cr.move_to(cx + r * 0.05, cy + r * 0.35);
            cr.line_to(cx + r * 0.55, cy + r * 0.35);
            let _ = cr.stroke();
        }
        Emblem::Git => {
            cr.move_to(cx - r * 0.5, cy - r * 0.6);
            cr.line_to(cx - r * 0.5, cy + r * 0.6);
            cr.move_to(cx + r * 0.5, cy - r * 0.35);
            cr.curve_to(cx + r * 0.5, cy + r * 0.2, cx - r * 0.5, cy, cx - r * 0.5, cy + r * 0.45);
            let _ = cr.stroke();
            for (x, y) in [(cx - r * 0.5, cy - r * 0.8), (cx - r * 0.5, cy + r * 0.8), (cx + r * 0.5, cy - r * 0.55)] {
                cr.arc(x, y, r * 0.24, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }
        }
        Emblem::Download | Emblem::Cloud => {
            if e == Emblem::Cloud {
                cr.arc(cx - r * 0.45, cy + r * 0.1, r * 0.4, PI * 0.5, PI * 1.5);
                cr.arc(cx, cy - r * 0.2, r * 0.5, PI * 1.1, PI * 1.9);
                cr.arc(cx + r * 0.5, cy + r * 0.15, r * 0.35, PI * 1.5, PI * 0.5);
                cr.close_path();
                let _ = cr.stroke();
                cr.move_to(cx, cy + r * 0.95);
                cr.line_to(cx, cy + r * 0.1);
                cr.move_to(cx - r * 0.3, cy + r * 0.4);
                cr.line_to(cx, cy + r * 0.1);
                cr.line_to(cx + r * 0.3, cy + r * 0.4);
            } else {
                cr.move_to(cx, cy - r);
                cr.line_to(cx, cy + r * 0.35);
                cr.move_to(cx - r * 0.5, cy - r * 0.1);
                cr.line_to(cx, cy + r * 0.4);
                cr.line_to(cx + r * 0.5, cy - r * 0.1);
                cr.move_to(cx - r * 0.8, cy + r * 0.85);
                cr.line_to(cx + r * 0.8, cy + r * 0.85);
            }
            let _ = cr.stroke();
        }
        Emblem::Flask => {
            cr.move_to(cx - r * 0.3, cy - r);
            cr.line_to(cx - r * 0.3, cy - r * 0.2);
            cr.line_to(cx - r * 0.85, cy + r * 0.85);
            cr.line_to(cx + r * 0.85, cy + r * 0.85);
            cr.line_to(cx + r * 0.3, cy - r * 0.2);
            cr.line_to(cx + r * 0.3, cy - r);
            let _ = cr.stroke();
            cr.move_to(cx - r * 0.55, cy + r * 0.3);
            cr.line_to(cx + r * 0.55, cy + r * 0.3);
            cr.line_to(cx + r * 0.8, cy + r * 0.8);
            cr.line_to(cx - r * 0.8, cy + r * 0.8);
            cr.close_path();
            let _ = cr.fill();
        }
        Emblem::Wrench | Emblem::Hammer => {
            if e == Emblem::Hammer {
                cr.move_to(cx - r * 0.6, cy + r * 0.9);
                cr.line_to(cx + r * 0.25, cy - r * 0.1);
                let _ = cr.stroke();
                cr.save().ok();
                cr.translate(cx + r * 0.3, cy - r * 0.35);
                cr.rotate(-PI / 4.0);
                rounded(cr, -r * 0.75, -r * 0.28, r * 1.5, r * 0.56, r * 0.1);
                cr.restore().ok();
                let _ = cr.fill();
            } else {
                cr.move_to(cx - r * 0.75, cy + r * 0.75);
                cr.line_to(cx + r * 0.2, cy - r * 0.2);
                let _ = cr.stroke();
                cr.arc(cx + r * 0.4, cy - r * 0.4, r * 0.45, PI * 0.1, PI * 1.4);
                let _ = cr.stroke();
            }
        }
        Emblem::Globe => {
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.save().ok();
            cr.translate(cx, cy);
            cr.scale(0.45, 1.0);
            cr.arc(0.0, 0.0, r, 0.0, 2.0 * PI);
            cr.restore().ok();
            let _ = cr.stroke();
            cr.move_to(cx - r, cy);
            cr.line_to(cx + r, cy);
            let _ = cr.stroke();
        }
        Emblem::Clock => {
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            cr.move_to(cx, cy - r * 0.55);
            cr.line_to(cx, cy);
            cr.line_to(cx + r * 0.4, cy + r * 0.25);
            let _ = cr.stroke();
        }
        Emblem::Note => note(cr, cx, cy, r),
        Emblem::Play => {
            cr.arc(cx, cy, r, 0.0, 2.0 * PI);
            let _ = cr.stroke();
            play(cr, cx + r * 0.08, cy, r * 0.5);
        }
        Emblem::Cube => {
            let (t, m, b) = (cy - r, cy - r * 0.45, cy + r);
            cr.move_to(cx, t);
            cr.line_to(cx + r * 0.9, m);
            cr.line_to(cx + r * 0.9, cy + r * 0.45);
            cr.line_to(cx, b);
            cr.line_to(cx - r * 0.9, cy + r * 0.45);
            cr.line_to(cx - r * 0.9, m);
            cr.close_path();
            cr.move_to(cx - r * 0.9, m);
            cr.line_to(cx, cy + r * 0.05);
            cr.line_to(cx + r * 0.9, m);
            cr.move_to(cx, cy + r * 0.05);
            cr.line_to(cx, b);
            let _ = cr.stroke();
        }
        Emblem::Lock => {
            rounded(cr, cx - r * 0.8, cy - r * 0.15, r * 1.6, r * 1.15, r * 0.2);
            let _ = cr.fill();
            cr.arc(cx, cy - r * 0.2, r * 0.5, PI, 2.0 * PI);
            let _ = cr.stroke();
        }
        Emblem::Pencil => {
            cr.move_to(cx - r * 0.75, cy + r * 0.75);
            cr.line_to(cx + r * 0.55, cy - r * 0.55);
            cr.set_line_width(r * 0.45);
            let _ = cr.stroke();
            cr.move_to(cx - r * 0.95, cy + r * 0.95);
            cr.line_to(cx - r * 0.55, cy + r * 0.85);
            cr.line_to(cx - r * 0.85, cy + r * 0.55);
            cr.close_path();
            let _ = cr.fill();
        }
        Emblem::Chart => {
            for (i, h) in [0.7, 1.3, 1.0].iter().enumerate() {
                let x = cx - r * 0.85 + i as f64 * r * 0.65;
                cr.rectangle(x, cy + r - r * h, r * 0.45, r * h);
            }
            let _ = cr.fill();
        }
        Emblem::Monitor => {
            rounded(cr, cx - r, cy - r * 0.75, r * 2.0, r * 1.3, r * 0.15);
            let _ = cr.stroke();
            cr.move_to(cx - r * 0.4, cy + r * 0.95);
            cr.line_to(cx + r * 0.4, cy + r * 0.95);
            let _ = cr.stroke();
        }
        Emblem::Star => {
            for i in 0..10 {
                let a = -PI / 2.0 + i as f64 * PI / 5.0;
                let rr = if i % 2 == 0 { r } else { r * 0.45 };
                let (x, y) = (cx + rr * a.cos(), cy + rr * a.sin());
                if i == 0 {
                    cr.move_to(x, y);
                } else {
                    cr.line_to(x, y);
                }
            }
            cr.close_path();
            let _ = cr.fill();
        }
        Emblem::Person => {
            cr.arc(cx, cy - r * 0.4, r * 0.42, 0.0, 2.0 * PI);
            let _ = cr.fill();
            cr.arc(cx, cy + r * 1.0, r * 0.85, PI, 2.0 * PI);
            let _ = cr.fill();
        }
        Emblem::Home => {
            cr.move_to(cx - r, cy);
            cr.line_to(cx, cy - r * 0.9);
            cr.line_to(cx + r, cy);
            cr.move_to(cx - r * 0.7, cy - r * 0.2);
            cr.line_to(cx - r * 0.7, cy + r * 0.85);
            cr.line_to(cx + r * 0.7, cy + r * 0.85);
            cr.line_to(cx + r * 0.7, cy - r * 0.2);
            let _ = cr.stroke();
        }
    }
}

fn play(cr: &cairo::Context, cx: f64, cy: f64, r: f64) {
    cr.move_to(cx - r * 0.6, cy - r);
    cr.line_to(cx + r, cy);
    cr.line_to(cx - r * 0.6, cy + r);
    cr.close_path();
    let _ = cr.fill();
}

fn note(cr: &cairo::Context, cx: f64, cy: f64, r: f64) {
    cr.save().ok();
    cr.translate(cx - r * 0.35, cy + r * 0.6);
    cr.scale(1.25, 1.0);
    cr.arc(0.0, 0.0, r * 0.32, 0.0, 2.0 * PI);
    cr.restore().ok();
    let _ = cr.fill();
    cr.set_line_width(r * 0.2);
    cr.move_to(cx + r * 0.02, cy + r * 0.6);
    cr.line_to(cx + r * 0.02, cy - r * 0.9);
    cr.line_to(cx + r * 0.6, cy - r * 0.6);
    let _ = cr.stroke();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordnerzeichen_nach_namen() {
        assert_eq!(emblem_for("config"), Emblem::Gear);
        assert_eq!(emblem_for("bilder-eingang"), Emblem::Image);
        assert_eq!(emblem_for(".git"), Emblem::Git);
        assert_eq!(emblem_for("graphify-out"), Emblem::Chart);
        assert_eq!(emblem_for("node_modules"), Emblem::Cube);
        assert_eq!(emblem_for("Urlaub 2026"), Emblem::None);
    }

    #[test]
    fn dateiarten() {
        assert_eq!(file_kind("a.pdf", "application/pdf").key(), "marke-rot-PDF");
        assert_eq!(file_kind("b.JPG", "image/jpeg").key(), "bild");
        assert_eq!(file_kind("c.tar.gz", "application/gzip").key(), "marke-lila-GZ");
        assert_eq!(file_kind("notiz.txt", "text/plain").key(), "text");
    }
}
