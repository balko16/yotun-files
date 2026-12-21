//! Everything that depends on the operating system. The rest of the code only calls functions from this module.
//!
//! - `common`  – via GLib/GIO, which exists on Linux and Windows (trash, opening,
//!               drives, connecting to servers, config directory).
//! - `linux`   – hidden files, favorites (shared with the GTK file dialogs), places, links.
//! - `windows` – the same functions for Windows. Prepared, but not yet built or tested.

use std::path::PathBuf;

/// An entry of the sidebar.
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    pub icon: &'static str,
}

mod common;
pub use common::*;

#[cfg(unix)]
mod linux;
#[cfg(unix)]
pub use linux::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
