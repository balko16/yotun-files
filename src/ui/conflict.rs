//! Conflict dialog: the name already exists in the target – what now?

use crate::i18n::{tr, trf};
use crate::kern::format;
use crate::kern::ops::{Answer, Conflict, Decision};
use gtk::{gio, glib, pango, prelude::*};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

type Done = Rc<RefCell<Option<Box<dyn FnOnce(Answer)>>>>;

/// Copying/moving: all choices, including “Merge” for two folders.
pub fn ask(parent: &impl IsA<gtk::Window>, c: &Conflict, done: impl FnOnce(Answer) + 'static) {
    ask_with(parent, c, true, true, done)
}

/// `merge`: offer “Merge” for two folders; `for_all`: show “For all further conflicts”
/// (renaming a single item has neither).
pub fn ask_with(parent: &impl IsA<gtk::Window>, c: &Conflict, merge: bool, show_for_all: bool, done: impl FnOnce(Answer) + 'static) {
    let dialog = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(tr("Already exists"))
        .default_width(580)
        .resizable(false)
        .build();
    dialog.add_css_class("konflikt");
    crate::ui::mark_window(&dialog);
    let header = gtk::HeaderBar::new();
    header.set_decoration_layout(crate::ui::button_layout(false).as_deref());
    dialog.set_titlebar(Some(&header));

    let name = file_name(&c.existing);
    let folder = c.existing.parent().map(file_name).unwrap_or_default();
    let headline = if c.both_dirs() {
        trf("The folder “{name}” already exists in “{folder}”.", &[("name", &name), ("folder", &folder)])
    } else {
        trf("“{name}” already exists in “{folder}”.", &[("name", &name), ("folder", &folder)])
    };
    let hint = if c.both_dirs() {
        tr("Merge copies the contents into it. You will be asked about identical names inside one by one.")
    } else if c.both_files() {
        tr("Replace moves the existing file to the trash. “Replace if newer” only does so when the new file was modified later, otherwise it is skipped.")
    } else {
        tr("A folder and a file with the same name – replacing is not possible here.")
    };

    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(18);
    body.set_margin_bottom(18);
    body.set_margin_start(20);
    body.set_margin_end(20);
    let title = gtk::Label::builder().label(headline).wrap(true).xalign(0.0).build();
    title.add_css_class("titel");
    body.append(&title);
    let hint = gtk::Label::builder().label(hint).wrap(true).xalign(0.0).build();
    hint.add_css_class("dim-label");
    body.append(&hint);

    // Existing / new side by side, the newer and larger one marked
    let (old, new) = (Facts::of(&c.existing), Facts::of(&c.source));
    let cards = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    cards.set_homogeneous(true);
    cards.append(&card(tr("Existing"), &c.existing, &old, &new));
    cards.append(&card(tr("New"), &c.source, &new, &old));
    body.append(&cards);

    // the new one under another name in the target: suggested “Name (2)”, freely editable
    let folder_path = c.existing.parent().map(Path::to_path_buf).unwrap_or_default();
    let suggestion = crate::kern::ops::unique_target(&folder_path, &name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let rename_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let rename_label = gtk::Label::new(Some(tr("Rename the new one to")));
    rename_label.add_css_class("dim-label");
    let rename_entry = gtk::Entry::builder().text(&suggestion).hexpand(true).build();
    rename_row.append(&rename_label);
    rename_row.append(&rename_entry);
    body.append(&rename_row);

    let for_all = gtk::CheckButton::with_label(tr("For all further conflicts of this kind"));
    for_all.set_visible(show_for_all);
    body.append(&for_all);
    // “for all” renames automatically (“Name (2)”): a typed name only fits this one item
    {
        let entry = rename_entry.clone();
        for_all.connect_toggled(move |b| entry.set_sensitive(!b.is_active()));
    }

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    buttons.set_margin_top(6);
    body.append(&buttons);
    dialog.set_child(Some(&body));

    let done: Done = Rc::new(RefCell::new(Some(Box::new(done))));
    let finish = {
        let (done, dialog, for_all, entry) = (done.clone(), dialog.clone(), for_all.clone(), rename_entry.clone());
        Rc::new(move |decision: Decision| {
            let callback = done.borrow_mut().take();
            if let Some(f) = callback {
                let name = (decision == Decision::KeepBoth && !for_all.is_active()).then(|| entry.text().trim().to_string());
                f(Answer { decision, for_all: for_all.is_active(), name });
            }
            dialog.close();
        })
    };

    let mut choices = vec![
        (tr("Cancel"), Decision::Cancel, ""),
        (tr("Skip"), Decision::Skip, ""),
        (tr("Rename"), Decision::KeepBoth, "suggested-action"),
    ];
    if c.both_files() {
        choices.push((tr("Replace if newer"), Decision::ReplaceIfNewer, ""));
        choices.push((tr("Replace"), Decision::Replace, "destructive-action"));
    } else if c.both_dirs() && merge {
        choices.push((tr("Merge"), Decision::Merge, ""));
    }
    // Enter in the name field = “Rename”
    {
        let f = finish.clone();
        rename_entry.connect_activate(move |_| f(Decision::KeepBoth));
    }
    let mut default_button = None;
    for (label, decision, class) in choices {
        let b = gtk::Button::with_label(label);
        if !class.is_empty() {
            b.add_css_class(class);
        }
        let f = finish.clone();
        b.connect_clicked(move |_| f(decision));
        buttons.append(&b);
        if decision == Decision::KeepBoth {
            default_button = Some(b);
        }
    }
    // Enter = "Rename" (never destructive), Esc and close = cancel
    dialog.set_default_widget(default_button.as_ref());
    let f = finish.clone();
    dialog.connect_close_request(move |_| {
        f(Decision::Cancel);
        glib::Propagation::Proceed
    });
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    dialog.add_controller(keys);

    dialog.present();
    if let Some(b) = default_button {
        b.grab_focus();
    }
}

struct Facts {
    is_dir: bool,
    size: u64,
    modified: Option<std::time::SystemTime>,
    entries: Option<usize>,
}

impl Facts {
    fn of(path: &Path) -> Facts {
        let meta = std::fs::metadata(path).ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        Facts {
            is_dir,
            size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
            modified: meta.as_ref().and_then(|m| m.modified().ok()),
            entries: if is_dir { std::fs::read_dir(path).ok().map(|r| r.count()) } else { None },
        }
    }
}

fn card(heading: &str, path: &Path, me: &Facts, other: &Facts) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    b.add_css_class("karte");
    let h = gtk::Label::builder().label(heading).xalign(0.0).build();
    h.add_css_class("ueberschrift");
    b.append(&h);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let content_type = if me.is_dir {
        "inode/directory".to_string()
    } else {
        crate::platform::content_type(path, me.size)
    };
    let icon = gtk::Image::from_gicon(&gio::content_type_get_icon(&content_type));
    icon.set_pixel_size(48);
    row.append(&icon);

    let facts = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let name = gtk::Label::builder()
        .label(file_name(path))
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::Middle)
        .build();
    facts.append(&name);
    let size = match me.entries {
        Some(n) => trf("Folder with {n} items", &[("n", &n)]),
        None => {
            let bigger = !me.is_dir && !other.is_dir && me.size > other.size;
            format!("{}{}", format::size(me.size), if bigger { tr(" · larger") } else { "" })
        }
    };
    facts.append(&dim(&size));
    let newer = matches!((me.modified, other.modified), (Some(a), Some(b)) if a > b);
    let date = me
        .modified
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| glib::DateTime::from_unix_local(d.as_secs() as i64).ok())
        .and_then(|d| d.format(&crate::kern::format::date_time_pattern(", ")).ok())
        .map(|s| format!("{}{}", trf("modified {date}", &[("date", &s)]), if newer { tr(" · newer") } else { "" }))
        .unwrap_or_default();
    facts.append(&dim(&date));
    row.append(&facts);
    b.append(&row);
    b
}

fn dim(text: &str) -> gtk::Label {
    let l = gtk::Label::builder().label(text).xalign(0.0).build();
    l.add_css_class("dim-label");
    l
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}
