//! "Open with …": free choice of program. At the top the programs recommended for this file
//! type, below them all installed ones, with search; plus a custom command and optionally
//! "always open with it" for this file type.

use crate::i18n::{tr, trf};
use gtk::{gio, pango, prelude::*};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub fn choose(parent: &impl IsA<gtk::Window>, paths: Vec<PathBuf>, content_type: String, say: Rc<dyn Fn(String)>) {
    let kind = gio::content_type_get_description(&content_type).to_string();
    let dialog = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(tr("Open with"))
        .default_width(500)
        .default_height(600)
        .build();
    dialog.add_css_class("eingabe");
    crate::ui::mark_window(&dialog);
    let header = gtk::HeaderBar::new();
    header.set_show_title_buttons(false);
    let cancel = gtk::Button::with_label(tr("Cancel"));
    let open = gtk::Button::with_label(tr("Open"));
    open.add_css_class("suggested-action");
    open.set_sensitive(false);
    header.pack_start(&cancel);
    header.pack_end(&open);
    dialog.set_titlebar(Some(&header));

    let search = gtk::SearchEntry::builder().placeholder_text(tr("Search programs")).build();
    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.set_selection_mode(gtk::SelectionMode::Single);

    // Programs: recommended ones first, then all others (without duplicates), by name
    let mut recommended: Vec<gio::AppInfo> = Vec::new();
    for app in gio::AppInfo::recommended_for_type(&content_type) {
        if !recommended.iter().any(|r| r.display_name() == app.display_name()) {
            recommended.push(app);
        }
    }
    let mut others: Vec<gio::AppInfo> = Vec::new();
    for app in gio::AppInfo::all() {
        let dup = recommended.iter().chain(others.iter()).any(|r| r.id() == app.id() || r.display_name() == app.display_name());
        if app.should_show() && !dup {
            others.push(app);
        }
    }
    others.sort_by_key(|a| a.display_name().to_lowercase());
    let apps: Rc<RefCell<Vec<Option<gio::AppInfo>>>> = Rc::default();
    let heading = |text: &str| {
        let l = gtk::Label::builder().label(text).xalign(0.0).build();
        l.add_css_class("ueberschrift");
        let row = gtk::ListBoxRow::builder().child(&l).activatable(false).selectable(false).build();
        row.set_widget_name("ueberschrift");
        row
    };
    let app_row = |app: &gio::AppInfo| {
        let cell = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let icon = match app.icon() {
            Some(i) => gtk::Image::from_gicon(&i),
            None => gtk::Image::from_icon_name("application-x-executable"),
        };
        icon.set_pixel_size(24);
        cell.append(&icon);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.append(&gtk::Label::builder().label(app.display_name().as_str()).xalign(0.0).build());
        if let Some(d) = app.description() {
            let l = gtk::Label::builder().label(d.as_str()).xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
            l.add_css_class("dim-label");
            text.append(&l);
        }
        cell.append(&text);
        let row = gtk::ListBoxRow::builder().child(&cell).build();
        row.set_widget_name(&app.display_name().to_lowercase());
        row
    };
    if !recommended.is_empty() {
        list.append(&heading(&trf("Recommended for {kind}", &[("kind", &kind)])));
        apps.borrow_mut().push(None);
        for a in &recommended {
            list.append(&app_row(a));
            apps.borrow_mut().push(Some(a.clone()));
        }
    }
    list.append(&heading(tr("All programs")));
    apps.borrow_mut().push(None);
    for a in &others {
        list.append(&app_row(a));
        apps.borrow_mut().push(Some(a.clone()));
    }
    // Search filters by name; headings only without search text
    let s = search.clone();
    list.set_filter_func(move |row| {
        let needle = s.text().to_lowercase();
        if needle.is_empty() {
            return true;
        }
        row.widget_name() != "ueberschrift" && row.widget_name().contains(needle.as_str())
    });
    let l = list.clone();
    search.connect_search_changed(move |_| l.invalidate_filter());

    let command = gtk::Entry::builder().placeholder_text(tr("or a custom command, e.g. gimp")).hexpand(true).build();
    let remember = gtk::CheckButton::with_label(&trf("Always open with this program ({kind})", &[("kind", &kind)]));

    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_top(12);
    body.set_margin_bottom(14);
    body.set_margin_start(14);
    body.set_margin_end(14);
    body.append(&search);
    body.append(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build());
    body.append(&command);
    body.append(&remember);
    dialog.set_child(Some(&body));

    let o = open.clone();
    list.connect_row_selected(move |_, row| o.set_sensitive(row.is_some()));
    let o = open.clone();
    command.connect_changed(move |e| o.set_sensitive(!e.text().is_empty() || o.is_sensitive()));

    let launch: Rc<dyn Fn()> = {
        let (dialog, list, command, remember, apps) = (dialog.clone(), list.clone(), command.clone(), remember.clone(), apps.clone());
        Rc::new(move || {
            let cmd = command.text().trim().to_string();
            let app = if !cmd.is_empty() {
                match gio::AppInfo::create_from_commandline(&cmd, Some(tr("Custom command")), gio::AppInfoCreateFlags::NONE) {
                    Ok(a) => Some(a),
                    Err(e) => {
                        say(trf("Command not usable: {error}", &[("error", &e.message())]));
                        return;
                    }
                }
            } else {
                list.selected_row().and_then(|r| apps.borrow().get(r.index() as usize).cloned().flatten())
            };
            let Some(app) = app else { return };
            if remember.is_active() {
                if let Err(e) = app.set_as_default_for_type(&content_type) {
                    say(trf("Not saved as default: {error}", &[("error", &e.message())]));
                }
            }
            match crate::platform::launch_with(&app, &paths) {
                Ok(()) => say(trf("Opened with {app}.", &[("app", &app.display_name())])),
                Err(e) => say(trf("Opening failed: {error}", &[("error", &e)])),
            }
            dialog.close();
        })
    };
    let f = launch.clone();
    open.connect_clicked(move |_| f());
    let f = launch.clone();
    list.connect_row_activated(move |_, _| f());
    command.connect_activate(move |_| launch());
    let d = dialog.clone();
    cancel.connect_clicked(move |_| d.close());
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    dialog.add_controller(keys);
    dialog.present();
    search.grab_focus();
}
