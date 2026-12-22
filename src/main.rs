// Yotun Files – a file manager for Linux.
// Copyright (C) 2026 balko16
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU General Public License as published by the Free Software Foundation, either version 3 of the
// License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
// even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
// General Public License for more details (file LICENSE). The name “Yotun Files”, its logo and
// wordmark are not covered by this license (GPLv3 section 7(e)) – see TRADEMARKS.md.

//! Yotun Files – a file manager for Linux.
//!
//! Structure:
//! - `kern`     – pure logic without UI: reading directories, sorting, copying, settings.
//! - `platform` – everything system-dependent (trash, favorites, drives, network). Linux and
//!                Windows each have their own module; the rest of the program only knows `platform::…`.
//! - `ui`       – GTK 4 user interface.

mod i18n;
mod kern;
mod platform;
mod ui;

use kern::settings::Settings;
use gtk::{gdk, gio, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};

pub const APP_ID: &str = "io.github.balko16.yotun-files";

/// Our styles sit just above the user priority: a system theme included via
/// ~/.config/gtk-4.0/gtk.css (as many desktop themes do) loads at the user priority and would otherwise
/// override the Mac shapes. The colours still come from the theme (@theme_…).
const PRIO_EXPLORER: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 1;
/// The user's own style file always wins.
const PRIO_EIGEN: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 2;

fn main() -> glib::ExitCode {
    // Window class = application id: the taskbar matches the window to io.github.balko16.yotun-files.desktop
    // and shows its icon (the program logo). With the default (the binary name "yotun-files") the
    // desktop would not find the launcher and fall back to another icon.
    glib::set_prgname(Some(APP_ID));
    // Folders/files as arguments: `yotun-files ~/Downloads` opens them in new tabs.
    let mut flags = gio::ApplicationFlags::HANDLES_OPEN;
    if std::env::var_os("YOTUN_FILES_KONFIG").is_some() {
        flags |= gio::ApplicationFlags::NON_UNIQUE; // test run alongside the open explorer
    }
    // --dateimanager: started by the system to serve "Show in folder" (D-Bus FileManager1)
    let mut args: Vec<String> = std::env::args().collect();
    let as_file_manager = args.iter().any(|a| a == "--dateimanager");
    args.retain(|a| a != "--dateimanager");

    let app = gtk::Application::builder().application_id(APP_ID).flags(flags).build();
    // --dateimanager (login entry or D-Bus start): no window of its own at first – one opens as soon
    // as another program asks to show a folder or file
    let quiet_start = Rc::new(std::cell::Cell::new(as_file_manager));
    app.connect_activate(move |app| {
        if quiet_start.replace(false) {
            return;
        }
        ensure_window(app);
    });
    app.connect_open(|app, files, _| {
        ensure_window(app);
        let paths: Vec<std::path::PathBuf> = files.iter().filter_map(|f| f.path()).collect();
        ui::window::open_paths(&paths, false);
    });
    // If Yotun Files is set up as the default, the running main instance takes the requests;
    // with --dateimanager the system starts it specifically for that.
    // Test runs (YOTUN_FILES_KONFIG) never take over the system role: otherwise they would take it
    // away from the running explorer and stay in the background after closing.
    let test_run = std::env::var_os("YOTUN_FILES_KONFIG").is_some();
    if as_file_manager || (ui::filemanager1::configured() && !test_run) {
        app.connect_startup(ui::filemanager1::own_name);
    }
    // Windowless start while Yotun Files already runs: that one holds the name already – leave
    // quietly instead of asking it for a window.
    if as_file_manager && app.register(gio::Cancellable::NONE).is_ok() && app.is_remote() {
        return glib::ExitCode::SUCCESS;
    }
    app.run_with_args(&args)
}

pub fn ensure_window(app: &gtk::Application) {
    if let Some(window) = app.active_window() {
        window.present();
        return;
    }
    let settings = Rc::new(RefCell::new(Settings::load(
        platform::config_dir().join("einstellungen"),
    )));
    // language (needs a restart to change) and region formats, before any text is shown
    i18n::init(settings.borrow().get("language").unwrap_or("system"));
    kern::format::set_prefs(kern::format::prefs_from(&settings.borrow()));
    install_style(app, &settings);
    ui::window::build(app, settings);
}

/// Loads the styles: `basis.css` always, `mac.css` switchable (menu "Mac look"),
/// then the user's own style file, if present.
fn install_style(app: &gtk::Application, settings: &Rc<RefCell<Settings>>) {
    let display = gdk::Display::default().expect("no display");

    // Program icon: from the source tree in development, otherwise from the icon
    // theme where packaging/als-standard.sh (or a package) installed it
    // YOTUN_FILES_DEMO (screenshots): neutral standard look – Adwaita icons and the GTK default
    // theme instead of the installed themes; with YOTUN_FILES_DEMO_ECHT the look stays as the
    // home folder's GTK settings give it
    if std::env::var_os("YOTUN_FILES_DEMO").is_some() && std::env::var_os("YOTUN_FILES_DEMO_ECHT").is_none() {
        if let Some(gs) = gtk::Settings::default() {
            gs.set_gtk_icon_theme_name(Some("Adwaita"));
            gs.set_gtk_theme_name(Some("Default"));
        }
    }
    let icons = gtk::IconTheme::for_display(&display);
    if let Some(source) = platform::source_dir() {
        icons.add_search_path(source.join("data/icons"));
    }
    if let Some(share) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("../share/icons"))) {
        icons.add_search_path(share);
    }
    gtk::Window::set_default_icon_name(APP_ID);

    let basis = gtk::CssProvider::new();
    basis.load_from_string(include_str!("ui/basis.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &basis,
        PRIO_EXPLORER,
    );

    let mac = gtk::CssProvider::new();
    mac.load_from_string(include_str!("ui/mac.css"));
    let mac_on = settings.borrow().get("mac-optik") != Some("0");
    if mac_on {
        gtk::style_context_add_provider_for_display(
            &display,
            &mac,
            PRIO_EXPLORER,
        );
    }

    // Colour scheme (Settings → Appearance → Colours): above the Yotun Files styles, below the
    // user's own style.css (same priority; the user's comes later and wins)
    let scheme = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(&display, &scheme, PRIO_EIGEN);
    ui::farben::set_provider(scheme);

    let user_css = platform::config_dir().join("style.css");
    if user_css.exists() {
        let own = gtk::CssProvider::new();
        own.load_from_path(&user_css);
        gtk::style_context_add_provider_for_display(
            &display,
            &own,
            PRIO_EIGEN,
        );
    }

    let action = gio::SimpleAction::new_stateful("mac-optik", None, &mac_on.to_variant());
    let settings = settings.clone();
    action.connect_activate(move |action, _| {
        let now = !action
            .state()
            .and_then(|v| v.get::<bool>())
            .unwrap_or(true);
        action.set_state(&now.to_variant());
        if now {
            gtk::style_context_add_provider_for_display(
                &display,
                &mac,
                PRIO_EXPLORER,
            );
        } else {
            gtk::style_context_remove_provider_for_display(&display, &mac);
        }
        let mut s = settings.borrow_mut();
        s.set("mac-optik", if now { "1" } else { "0" });
        let _ = s.save();
    });
    app.add_action(&action);
}

// vibecoded. hate it, use it ;)
