//! Printing via the system print dialog (GTK, on Linux via CUPS).
//! Yotun Files prints images, PDF and text itself; everything else is opened in the matching
//! program – for those, "Print" does not appear in the menu at all.

use crate::i18n::tr;
use crate::kern::entry::Entry;
use crate::kern::preview::{self, Kind};
use crate::platform;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::{gdk::prelude::GdkCairoContextExt, gio, pango, prelude::*};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

enum Doc {
    Image(Pixbuf),
    /// PDF: pages as images (150 dpi), plus the folder that can be removed afterwards.
    Pages(Vec<PathBuf>, PathBuf),
    Text(String),
}

pub fn printable(entry: &Entry, content_type: &str) -> bool {
    let is_text = gio::content_type_is_a(content_type, "text/plain");
    matches!(
        preview::classify(content_type, is_text, entry.is_dir),
        Kind::Image | Kind::Pdf | Kind::Text
    )
}

/// Opens the print dialog. Errors are returned as text.
pub fn print(parent: &impl IsA<gtk::Window>, entry: &Entry, content_type: &str) -> Result<(), String> {
    let is_text = gio::content_type_is_a(content_type, "text/plain");
    let doc = match preview::classify(content_type, is_text, entry.is_dir) {
        Kind::Image => {
            let p = Pixbuf::from_file(&entry.path).map_err(|e| e.message().to_string())?;
            Doc::Image(p.apply_embedded_orientation().unwrap_or(p))
        }
        Kind::Pdf => pdf_pages(&entry.path)?,
        Kind::Text => {
            let (text, _) = preview::read_text_head(&entry.path, 4 << 20)
                .map_err(|e| e.to_string())?
                .ok_or(tr("The file does not look like text."))?;
            Doc::Text(text)
        }
        _ => return Err(tr("Yotun Files does not print this file type itself.").into()),
    };

    let op = gtk::PrintOperation::new();
    op.set_job_name(&entry.name);
    op.set_embed_page_setup(true);
    let doc = Rc::new(doc);
    let text_pages: Rc<RefCell<Vec<String>>> = Rc::default();

    match doc.as_ref() {
        Doc::Image(_) => op.set_n_pages(1),
        Doc::Pages(pages, _) => op.set_n_pages(pages.len().max(1) as i32),
        Doc::Text(_) => {
            // determine the pages only once paper size and margins are known
            let (d, tp) = (doc.clone(), text_pages.clone());
            op.connect_begin_print(move |op, ctx| {
                if let Doc::Text(text) = d.as_ref() {
                    let layout = ctx.create_pango_layout();
                    layout.set_font_description(Some(&pango::FontDescription::from_string("Monospace 9")));
                    layout.set_text("Xg");
                    let line_height = layout.pixel_size().1.max(1) as f64;
                    let per_page = ((ctx.height() / line_height).floor() as usize).max(1);
                    let lines: Vec<&str> = text.lines().collect();
                    *tp.borrow_mut() = lines.chunks(per_page).map(|c| c.join("\n")).collect();
                    op.set_n_pages(tp.borrow().len().max(1) as i32);
                }
            });
        }
    }

    let (d, tp) = (doc.clone(), text_pages.clone());
    op.connect_draw_page(move |_, ctx, page| {
        let cr = ctx.cairo_context();
        let (w, h) = (ctx.width(), ctx.height());
        match d.as_ref() {
            Doc::Image(p) => draw_fitted(&cr, p, w, h),
            Doc::Pages(pages, _) => {
                if let Some(p) = pages.get(page as usize).and_then(|f| Pixbuf::from_file(f).ok()) {
                    draw_fitted(&cr, &p, w, h);
                }
            }
            Doc::Text(_) => {
                let layout = ctx.create_pango_layout();
                layout.set_font_description(Some(&pango::FontDescription::from_string("Monospace 9")));
                layout.set_width((w * pango::SCALE as f64) as i32);
                layout.set_ellipsize(pango::EllipsizeMode::End);
                layout.set_text(tp.borrow().get(page as usize).map(String::as_str).unwrap_or(""));
                pangocairo::functions::show_layout(&cr, &layout);
            }
        }
    });

    // Test run: YOTUN_FILES_TEST_DRUCK_PDF=<file> prints to a PDF file without a dialog
    let action = match std::env::var_os("YOTUN_FILES_TEST_DRUCK_PDF") {
        Some(out) => {
            op.set_export_filename(&out);
            gtk::PrintOperationAction::Export
        }
        None => gtk::PrintOperationAction::PrintDialog,
    };
    let result = op.run(action, Some(parent));
    if let Doc::Pages(_, dir) = doc.as_ref() {
        let _ = std::fs::remove_dir_all(dir);
    }
    result.map(|_| ()).map_err(|e| e.message().to_string())
}

/// Fit the image to the page, keeping the aspect ratio.
fn draw_fitted(cr: &gtk::cairo::Context, p: &Pixbuf, w: f64, h: f64) {
    let (pw, ph) = (p.width() as f64, p.height() as f64);
    let scale = (w / pw).min(h / ph);
    let _ = cr.save();
    cr.translate((w - pw * scale) / 2.0, 0.0);
    cr.scale(scale, scale);
    cr.set_source_pixbuf(p, 0.0, 0.0);
    let _ = cr.paint();
    let _ = cr.restore();
}

fn pdf_pages(pdf: &Path) -> Result<Doc, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = platform::cache_dir().join("druck").join(stamp.to_string());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    platform::render_pdf_pages(pdf, &dir.join("seite"), 150)?;
    let mut pages: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "png"))
        .collect();
    pages.sort(); // pdftoppm pads the numbers with zeros
    if pages.is_empty() {
        return Err(tr("The PDF could not be prepared.").into());
    }
    Ok(Doc::Pages(pages, dir))
}
