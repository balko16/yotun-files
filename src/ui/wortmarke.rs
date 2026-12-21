//! Wordmark “YØTUN FILES” in the line style of the Yotun wordmark:
//! an upside-down Y, an Ø whose stroke reaches out on both sides, rounded line ends. “FILES” follows
//! in the same style with a slightly lighter line. Drawn with cairo in the current text colour, so
//! it follows light/dark and every colour scheme without any image file.

use gtk::{cairo, prelude::*};

/// Width and height of the drawing in its own units (the original wordmark uses a 400 × 80 box per word).
const WIDTH: f64 = 736.0;
const HEIGHT: f64 = 80.0;

/// A drawing area showing the wordmark at the given height in pixels.
pub fn wordmark(height: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    let scale = height as f64 / HEIGHT;
    area.set_content_height(height);
    area.set_content_width((WIDTH * scale).ceil() as i32);
    area.add_css_class("wortmarke");
    area.set_tooltip_text(Some("Yotun Files"));
    area.set_draw_func(move |area, cr, _w, _h| {
        let c = area.color();
        cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, c.alpha() as f64);
        cr.scale(scale, scale);
        draw(cr);
    });
    area
}

fn line(cr: &cairo::Context, x1: f64, y1: f64, x2: f64, y2: f64) {
    cr.move_to(x1, y1);
    cr.line_to(x2, y2);
}

/// Quadratic curve (as in the SVG) from the current point via `c` to `p`.
fn quad(cr: &cairo::Context, cx: f64, cy: f64, px: f64, py: f64) {
    let (x0, y0) = cr.current_point().unwrap_or((cx, cy));
    cr.curve_to(
        x0 + 2.0 / 3.0 * (cx - x0),
        y0 + 2.0 / 3.0 * (cy - y0),
        px + 2.0 / 3.0 * (cx - px),
        py + 2.0 / 3.0 * (cy - py),
        px,
        py,
    );
}

fn draw(cr: &cairo::Context) {
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.translate(4.0, 8.0);

    // ---- YØTUN, exactly as in the original wordmark ----
    cr.set_line_width(5.5);
    // Y upside down
    line(cr, 32.0, 4.0, 32.0, 34.0);
    line(cr, 32.0, 34.0, 4.0, 64.0);
    line(cr, 32.0, 34.0, 60.0, 64.0);
    // Ø: the stroke reaches out on both sides
    cr.new_sub_path();
    cr.arc(76.0 + 32.0, 32.0, 29.0, 0.0, std::f64::consts::TAU);
    line(cr, 76.0 + 2.0, 62.0, 76.0 + 62.0, 2.0);
    // T
    line(cr, 152.0 + 4.0, 4.0, 152.0 + 60.0, 4.0);
    line(cr, 152.0 + 32.0, 4.0, 152.0 + 32.0, 64.0);
    // U
    let u = 228.0;
    line(cr, u + 4.0, 4.0, u + 4.0, 44.0);
    cr.move_to(u + 4.0, 44.0);
    quad(cr, u + 4.0, 64.0, u + 32.0, 64.0);
    quad(cr, u + 60.0, 64.0, u + 60.0, 44.0);
    line(cr, u + 60.0, 44.0, u + 60.0, 4.0);
    // N
    let n = 304.0;
    line(cr, n + 4.0, 64.0, n + 4.0, 4.0);
    cr.move_to(n + 4.0, 4.0);
    quad(cr, n + 32.0, 34.0, n + 60.0, 64.0);
    line(cr, n + 60.0, 4.0, n + 60.0, 64.0);
    let _ = cr.stroke();

    // ---- FILES, same style, a slightly lighter line ----
    cr.set_line_width(4.5);
    let f = 404.0;
    line(cr, f + 4.0, 4.0, f + 4.0, 64.0);
    line(cr, f + 4.0, 4.0, f + 52.0, 4.0);
    line(cr, f + 4.0, 34.0, f + 42.0, 34.0);
    let i = 472.0;
    line(cr, i + 4.0, 4.0, i + 4.0, 64.0);
    let l = 500.0;
    line(cr, l + 4.0, 4.0, l + 4.0, 64.0);
    line(cr, l + 4.0, 64.0, l + 50.0, 64.0);
    let e = 572.0;
    line(cr, e + 4.0, 4.0, e + 4.0, 64.0);
    line(cr, e + 4.0, 4.0, e + 54.0, 4.0);
    line(cr, e + 4.0, 34.0, e + 44.0, 34.0);
    line(cr, e + 4.0, 64.0, e + 54.0, 64.0);
    let s = 648.0;
    cr.move_to(s + 58.0, 12.0);
    quad(cr, s + 54.0, 4.0, s + 32.0, 4.0);
    quad(cr, s + 4.0, 4.0, s + 4.0, 19.0);
    quad(cr, s + 4.0, 34.0, s + 32.0, 34.0);
    quad(cr, s + 60.0, 34.0, s + 60.0, 49.0);
    quad(cr, s + 60.0, 64.0, s + 32.0, 64.0);
    quad(cr, s + 8.0, 64.0, s + 4.0, 56.0);
    let _ = cr.stroke();
}
