//! Color scheme (Settings → Appearance → Colors).
//!
//! - "Design": own color world following the design proposal – light, calm surfaces, one
//!   accent color (orange by default), subtle selection in the accent color. Light or dark
//!   following the system or chosen explicitly.
//! - "Gray": all colors come from the system theme.
//!
//! Implemented as a separate style provider above Yotun Files styles: it redefines the theme's
//! named colors (`@theme_…`) so that all existing rules pick them up, and adds the rules from
//! `design.css`. With the "Gray" scheme it is empty.

use crate::kern::settings::Settings;
use gtk::prelude::*;
use std::cell::RefCell;

thread_local! {
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Receives the style provider once at start (it sits above Yotun Files styles).
pub fn set_provider(p: gtk::CssProvider) {
    PROVIDER.with(|cell| *cell.borrow_mut() = Some(p));
}

/// Selectable accent colors: (settings value, display name – wrap with tr() when shown, light color, dark color).
pub const ACCENTS: [(&str, &str, &str, &str); 6] = [
    ("orange", "Orange", "#ef7d31", "#f28c45"),
    ("gruen", "Green", "#2e9b5f", "#3bb273"),
    ("blau", "Blue", "#2f7ae5", "#4a90ee"),
    ("lila", "Purple", "#8a4fc7", "#a06ad8"),
    ("rot", "Red", "#df4b4f", "#ea6064"),
    ("grau", "Graphite", "#5f6368", "#9aa0a6"),
];

/// Is the system currently dark? (Theme name containing "dark" or an explicit dark preference.)
fn system_dark() -> bool {
    let Some(s) = gtk::Settings::default() else { return false };
    if s.is_gtk_application_prefer_dark_theme() {
        return true;
    }
    s.gtk_theme_name().is_some_and(|n| n.to_lowercase().contains("dark"))
}

/// Is the design scheme active? (For places in the program that need to know.)
pub fn is_design(settings: &Settings) -> bool {
    settings.get("farbschema").unwrap_or("design") == "design"
}

/// Reads the settings and applies the colors. Returns whether dark colors are used.
pub fn apply(settings: &Settings, window: &gtk::Window) -> bool {
    let design = is_design(settings);
    let dark = design
        && match settings.get("helligkeit").unwrap_or("system") {
            "hell" => false,
            "dunkel" => true,
            _ => system_dark(),
        };
    for c in ["schema-design", "schema-grau", "dunkel"] {
        window.remove_css_class(c);
    }
    window.add_css_class(if design { "schema-design" } else { "schema-grau" });
    if dark {
        window.add_css_class("dunkel");
    }
    let css = if design { css(settings.get("akzent").unwrap_or("orange"), dark) } else { String::new() };
    PROVIDER.with(|cell| {
        if let Some(p) = cell.borrow().as_ref() {
            p.load_from_string(&css);
        }
    });
    dark
}

fn css(accent: &str, dark: bool) -> String {
    let (_, _, light_hex, dark_hex) = ACCENTS.iter().find(|(id, ..)| *id == accent).copied().unwrap_or(ACCENTS[0]);
    let akzent = if dark { dark_hex } else { light_hex };
    // Surfaces: window/sidebar, bars, lists, text
    let (fenster, leiste, liste, text, zart) = if dark {
        ("#232326", "#2b2b2f", "#1c1c1f", "#ececee", "0.30")
    } else {
        ("#f4f3f1", "#f8f7f5", "#ffffff", "#1f1f21", "0.20")
    };
    let mut out = format!(
        "@define-color ex_akzent {akzent};\n\
         @define-color ex_fenster {fenster};\n\
         @define-color ex_leiste {leiste};\n\
         @define-color ex_liste {liste};\n\
         @define-color ex_text {text};\n\
         @define-color ex_markierung mix(@ex_liste, @ex_akzent, {zart});\n\
         @define-color ex_linie alpha(@ex_text, 0.09);\n\
         @define-color theme_bg_color @ex_fenster;\n\
         @define-color theme_fg_color @ex_text;\n\
         @define-color theme_base_color @ex_liste;\n\
         @define-color theme_text_color @ex_text;\n\
         @define-color theme_selected_bg_color @ex_akzent;\n\
         @define-color theme_selected_fg_color #ffffff;\n\
         @define-color window_bg_color @ex_fenster;\n\
         @define-color window_fg_color @ex_text;\n\
         @define-color view_bg_color @ex_liste;\n\
         @define-color view_fg_color @ex_text;\n\
         @define-color accent_color @ex_akzent;\n\
         @define-color accent_bg_color @ex_akzent;\n\
         @define-color accent_fg_color #ffffff;\n\
         @define-color headerbar_bg_color @ex_fenster;\n\
         @define-color headerbar_fg_color @ex_text;\n\
         @define-color popover_bg_color @ex_liste;\n\
         @define-color popover_fg_color @ex_text;\n"
    );
    out.push_str(include_str!("design.css"));
    out
}
