//! Decode images in the background; the main thread only creates the texture.

use crate::i18n::tr;
use gtk::gdk_pixbuf::Pixbuf;
use gtk::{gdk, glib, prelude::*};
use std::path::Path;

/// Fully decoded pixels – may move between threads.
pub struct Decoded {
    bytes: glib::Bytes,
    width: i32,
    height: i32,
    stride: usize,
    alpha: bool,
    /// Size of the original file (before scaling down).
    pub original: (i32, i32),
}

impl Decoded {
    pub fn from_pixbuf(p: &Pixbuf, original: (i32, i32)) -> Decoded {
        Decoded {
            bytes: p.read_pixel_bytes(),
            width: p.width(),
            height: p.height(),
            stride: p.rowstride() as usize,
            alpha: p.has_alpha(),
            original,
        }
    }

    pub fn to_pixbuf(&self) -> Pixbuf {
        Pixbuf::from_bytes(
            &self.bytes,
            gtk::gdk_pixbuf::Colorspace::Rgb,
            self.alpha,
            8,
            self.width,
            self.height,
            self.stride as i32,
        )
    }

    pub fn texture(&self) -> gdk::Texture {
        let format = if self.alpha {
            gdk::MemoryFormat::R8g8b8a8
        } else {
            gdk::MemoryFormat::R8g8b8
        };
        gdk::MemoryTexture::new(self.width, self.height, format, &self.bytes, self.stride).upcast()
    }
}

/// Loads an image with a longest edge of at most `max` pixels, never enlarged, rotated per EXIF.
pub fn decode_scaled(path: &Path, max: i32) -> Result<Decoded, String> {
    let (_, w, h) = Pixbuf::file_info(path).ok_or(tr("Image format not recognized"))?;
    let pixbuf = if w <= max && h <= max {
        Pixbuf::from_file(path)
    } else {
        Pixbuf::from_file_at_scale(path, max, max, true)
    }
    .map_err(|e| e.message().to_string())?;
    let pixbuf = pixbuf.apply_embedded_orientation().unwrap_or(pixbuf);
    Ok(Decoded::from_pixbuf(&pixbuf, (w, h)))
}
