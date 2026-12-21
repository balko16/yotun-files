//! "Information" window (right-click or Alt+Enter): large preview with all details, for folders
//! also the total size, plus the full path to copy.

use crate::i18n::{tr, trf};
use crate::kern::entry::Entry;
use crate::ui::preview::Preview;
use gtk::prelude::*;

pub fn show(parent: &impl IsA<gtk::Window>, entry: &Entry, content_type: &str) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .title(trf("Information – {name}", &[("name", &entry.name)]))
        .default_width(520)
        .default_height(560)
        .build();
    crate::ui::mark_window(&window);
    window.add_css_class("info");
    let header = gtk::HeaderBar::new();
    header.set_decoration_layout(crate::ui::button_layout(false).as_deref());
    window.set_titlebar(Some(&header));

    let preview = Preview::new(true);
    preview.show(Some((entry.clone(), content_type.to_string())));
    let content = preview.root();
    content.set_vexpand(true);

    let path = gtk::Label::builder()
        .label(entry.path.to_string_lossy())
        .selectable(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::Char)
        .xalign(0.0)
        .build();
    path.add_css_class("pfadangabe");
    let copy = gtk::Button::with_label(tr("Copy path"));
    let text = entry.path.to_string_lossy().into_owned();
    let w = window.clone();
    let copy_btn = copy.clone();
    copy_btn.connect_clicked(move |b| {
        w.clipboard().set_text(&text);
        b.set_label(tr("Copied"));
    });
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    path.set_hexpand(true);
    row.append(&path);
    row.append(&copy);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(14);
    body.set_margin_bottom(16);
    body.set_margin_start(18);
    body.set_margin_end(18);
    // The image size must not stretch the window: a frame that does not report its size outwards
    let frame = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::External)
        .vexpand(true)
        .child(&content)
        .build();
    body.append(&frame);
    if let Some(rights) = std::fs::metadata(&entry.path).ok().as_ref().and_then(crate::platform::rights) {
        body.append(&rights_grid(&entry.path, entry.is_dir, &rights));
    }
    body.append(&row);
    window.set_child(Some(&body));

    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    window.add_controller(keys);
    let p = preview.clone();
    window.connect_close_request(move |_| {
        p.stop();
        gtk::glib::Propagation::Proceed
    });
    window.present();
    copy.grab_focus(); // otherwise the window selects the whole name when it opens
}

/// Permissions as checkboxes: owner, group, others × read, write, execute (or open for folders).
/// Every change applies immediately. Only the owner can change them; otherwise everything is grayed out.
fn rights_grid(path: &std::path::Path, is_dir: bool, rights: &crate::platform::Rights) -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 6);
    outer.add_css_class("rechte");
    let title = gtk::Label::builder()
        .label(trf("Permissions · Owner {owner} · Group {group}", &[("owner", &rights.owner), ("group", &rights.group)]))
        .xalign(0.0)
        .build();
    title.add_css_class("dim-label");
    outer.append(&title);
    let grid = gtk::Grid::builder().column_spacing(14).row_spacing(2).build();
    let third = if is_dir { tr("Open") } else { tr("Execute") };
    for (col, head) in [tr("Read"), tr("Write"), third].iter().enumerate() {
        let l = gtk::Label::new(Some(head));
        l.add_css_class("dim-label");
        grid.attach(&l, col as i32 + 1, 0, 1, 1);
    }
    let mode = std::rc::Rc::new(std::cell::Cell::new(rights.mode));
    let status = gtk::Label::builder().xalign(0.0).build();
    status.add_css_class("dim-label");
    for (row, (who, shift)) in [(tr("Owner"), 6), (tr("Group"), 3), (tr("Others"), 0)].into_iter().enumerate() {
        grid.attach(&gtk::Label::builder().label(who).xalign(0.0).build(), 0, row as i32 + 1, 1, 1);
        for (col, bit) in [4u32, 2, 1].into_iter().enumerate() {
            let flag = bit << shift;
            let check = gtk::CheckButton::new();
            check.set_active(rights.mode & flag != 0);
            check.set_sensitive(rights.mine);
            check.set_halign(gtk::Align::Center);
            let (mode, path, status) = (mode.clone(), path.to_path_buf(), status.clone());
            check.connect_toggled(move |c| {
                let new = if c.is_active() { mode.get() | flag } else { mode.get() & !flag };
                match crate::platform::set_mode(&path, new) {
                    Ok(()) => {
                        mode.set(new);
                        status.set_text(tr("Saved."));
                    }
                    Err(e) => status.set_text(&trf("Not changed: {error}", &[("error", &e)])),
                }
            });
            grid.attach(&check, col as i32 + 1, row as i32 + 1, 1, 1);
        }
    }
    outer.append(&grid);
    if !rights.mine {
        status.set_text(tr("Only the owner can change the permissions."));
    }
    outer.append(&status);
    outer
}
