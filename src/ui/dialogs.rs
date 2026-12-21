use crate::i18n::tr;
use gtk::{glib, prelude::*};
use std::rc::Rc;

/// Small input dialog (new folder, rename, connect to server).
/// `select_stem`: when renaming, select only the name without the extension, as on the Mac.
pub fn ask_text(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    prompt: &str,
    initial: &str,
    select_stem: bool,
    on_ok: impl Fn(String) + 'static,
) {
    let dialog = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(440)
        .resizable(false)
        .build();
    // like the confirmation: heading, the one input line, buttons below – no title bar of its own,
    // so it takes the application's look; the prompt is the entry's placeholder (one line, not two)
    dialog.add_css_class("eingabe");
    dialog.add_css_class("rueckfrage");
    crate::ui::mark_window(&dialog);
    dialog.set_titlebar(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));

    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_top(20);
    body.set_margin_bottom(16);
    body.set_margin_start(20);
    body.set_margin_end(20);
    let heading = gtk::Label::builder().label(title).xalign(0.0).wrap(true).build();
    heading.add_css_class("frage-titel");
    body.append(&heading);
    let entry = gtk::Entry::builder()
        .text(initial)
        .placeholder_text(prompt.trim_end_matches(':').trim_end())
        .build();
    entry.set_tooltip_text(Some(prompt.trim_end_matches(':').trim_end()));
    body.append(&entry);
    let cancel = gtk::Button::with_label(tr("Cancel"));
    let ok = gtk::Button::with_label(tr("OK"));
    ok.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    buttons.set_margin_top(8);
    buttons.append(&cancel);
    buttons.append(&ok);
    body.append(&buttons);
    dialog.set_child(Some(&body));

    let on_ok: Rc<dyn Fn(String)> = Rc::new(on_ok);
    let submit: Rc<dyn Fn()> = {
        let (dialog, entry) = (dialog.clone(), entry.clone());
        Rc::new(move || {
            let text = entry.text().trim().to_string();
            if text.is_empty() {
                return;
            }
            dialog.close();
            on_ok(text);
        })
    };
    let s = submit.clone();
    ok.connect_clicked(move |_| s());
    entry.connect_activate(move |_| submit());
    let d = dialog.clone();
    cancel.connect_clicked(move |_| d.close());

    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    dialog.add_controller(keys);

    dialog.present();
    entry.grab_focus();
    if select_stem {
        let stem = match initial.rfind('.') {
            Some(i) if i > 0 => initial[..i].chars().count(),
            _ => initial.chars().count(),
        };
        entry.select_region(0, stem as i32);
    }
}

/// Confirmation before something irreversible: heading and text first, the buttons below them
/// (Cancel, then the red button that names what happens). No title bar of its own, so the
/// dialog takes the look of the application, not of the system theme's title bar. Esc cancels.
pub fn confirm(parent: &impl IsA<gtk::Window>, title: &str, text: &str, action: &str, on_yes: impl Fn() + 'static) {
    let dialog = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(420)
        .resizable(false)
        .build();
    dialog.add_css_class("eingabe");
    dialog.add_css_class("rueckfrage");
    crate::ui::mark_window(&dialog);
    dialog.set_titlebar(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));

    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_top(20);
    body.set_margin_bottom(16);
    body.set_margin_start(20);
    body.set_margin_end(20);
    let heading = gtk::Label::builder().label(title).xalign(0.0).wrap(true).build();
    heading.add_css_class("frage-titel");
    body.append(&heading);
    let label = gtk::Label::builder().label(text).wrap(true).xalign(0.0).build();
    body.append(&label);

    let cancel = gtk::Button::with_label(tr("Cancel"));
    let yes = gtk::Button::with_label(action);
    yes.add_css_class("destructive-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    buttons.set_margin_top(8);
    buttons.append(&cancel);
    buttons.append(&yes);
    body.append(&buttons);
    dialog.set_child(Some(&body));

    let d = dialog.clone();
    cancel.connect_clicked(move |_| d.close());
    let d = dialog.clone();
    yes.connect_clicked(move |_| {
        d.close();
        on_yes();
    });
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    dialog.add_controller(keys);
    dialog.present();
    cancel.grab_focus(); // Enter cancels – nothing irreversible by accident
}

/// Asks for user and password (and answers questions such as an unknown host key) when a server
/// is connected – in the application's own look, not the system's dialog. “Remember password”
/// stores it in the system keyring (never in a file of Yotun Files).
pub fn mount_operation(parent: &gtk::Window) -> gtk::gio::MountOperation {
    use gtk::gio;
    let op = gio::MountOperation::new();
    let p = parent.clone();
    op.connect_ask_password(move |op, message, default_user, default_domain, flags| {
        let dialog = small_dialog(&p, tr("Connect to server"));
        let body = dialog_body(&dialog, message.lines().next().unwrap_or(message));
        let field = |label: &str, text: &str, secret: bool| {
            let e = gtk::Entry::builder().text(text).placeholder_text(label).visibility(!secret).build();
            e.set_tooltip_text(Some(label));
            if secret {
                e.set_input_purpose(gtk::InputPurpose::Password);
            }
            body.append(&e);
            e
        };
        let anonymous = flags.contains(gio::AskPasswordFlags::ANONYMOUS_SUPPORTED).then(|| {
            let c = gtk::CheckButton::with_label(tr("Connect anonymously"));
            body.append(&c);
            c
        });
        let user = flags.contains(gio::AskPasswordFlags::NEED_USERNAME).then(|| field(tr("User name"), default_user, false));
        let domain = flags.contains(gio::AskPasswordFlags::NEED_DOMAIN).then(|| field(tr("Domain"), default_domain, false));
        let password = flags.contains(gio::AskPasswordFlags::NEED_PASSWORD).then(|| field(tr("Password"), "", true));
        let remember = flags.contains(gio::AskPasswordFlags::SAVING_SUPPORTED).then(|| {
            let c = gtk::CheckButton::with_label(tr("Remember password (system keyring)"));
            body.append(&c);
            c
        });
        if let Some(a) = &anonymous {
            let fields: Vec<gtk::Entry> = [&user, &domain, &password].into_iter().flatten().cloned().collect();
            a.connect_toggled(move |a| fields.iter().for_each(|f| f.set_sensitive(!a.is_active())));
        }
        let ok = buttons(&body, &dialog, tr("Connect"), false);
        let answered = std::rc::Rc::new(std::cell::Cell::new(false));
        let (op2, d, a2) = (op.clone(), dialog.clone(), answered.clone());
        let submit = std::rc::Rc::new(move || {
            a2.set(true);
            if anonymous.as_ref().is_some_and(|a| a.is_active()) {
                op2.set_anonymous(true);
            } else {
                if let Some(u) = &user {
                    op2.set_username(Some(&u.text()));
                }
                if let Some(dm) = &domain {
                    op2.set_domain(Some(&dm.text()));
                }
                if let Some(pw) = &password {
                    op2.set_password(Some(&pw.text()));
                }
            }
            op2.set_password_save(if remember.as_ref().is_some_and(|r| r.is_active()) {
                gio::PasswordSave::Permanently
            } else {
                gio::PasswordSave::Never
            });
            op2.reply(gio::MountOperationResult::Handled);
            d.close();
        });
        let s = submit.clone();
        ok.connect_clicked(move |_| s());
        if let Some(pw) = &password_entry_of(&body) {
            let s = submit.clone();
            pw.connect_activate(move |_| s());
        }
        let op3 = op.clone();
        dialog.connect_close_request(move |_| {
            if !answered.get() {
                op3.reply(gio::MountOperationResult::Aborted);
            }
            glib::Propagation::Proceed
        });
        dialog.present();
    });
    let p = parent.clone();
    // (no typed binding for this signal: connected by name)
    op.connect_local("ask-question", false, move |args| {
        let op: gio::MountOperation = args[0].get().ok()?;
        let message: String = args[1].get().ok()?;
        let choices: Vec<String> = args[2].get::<glib::StrV>().ok()?.iter().map(|s| s.to_string()).collect();
        let message = message.as_str();
        let dialog = small_dialog(&p, tr("Connect to server"));
        let mut lines = message.lines();
        let body = dialog_body(&dialog, lines.next().unwrap_or(message));
        let rest: Vec<&str> = lines.collect();
        if !rest.is_empty() {
            body.append(&gtk::Label::builder().label(rest.join("\n")).wrap(true).xalign(0.0).build());
        }
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::End);
        row.set_margin_top(8);
        let answered = std::rc::Rc::new(std::cell::Cell::new(false));
        for (i, choice) in choices.iter().enumerate() {
            let b = gtk::Button::with_label(choice);
            if i + 1 == choices.len() {
                b.add_css_class("suggested-action");
            }
            let (op2, d, a) = (op.clone(), dialog.clone(), answered.clone());
            b.connect_clicked(move |_| {
                a.set(true);
                op2.set_choice(i as i32);
                op2.reply(gio::MountOperationResult::Handled);
                d.close();
            });
            row.append(&b);
        }
        body.append(&row);
        let op3 = op.clone();
        dialog.connect_close_request(move |_| {
            if !answered.get() {
                op3.reply(gio::MountOperationResult::Aborted);
            }
            glib::Propagation::Proceed
        });
        dialog.present();
        None
    });
    op
}

/// Window in the look of the confirmation: no title bar of its own, Esc closes.
fn small_dialog(parent: &gtk::Window, title: &str) -> gtk::Window {
    let dialog = gtk::Window::builder().transient_for(parent).modal(true).title(title).default_width(420).resizable(false).build();
    dialog.add_css_class("eingabe");
    dialog.add_css_class("rueckfrage");
    crate::ui::mark_window(&dialog);
    dialog.set_titlebar(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    dialog.add_controller(keys);
    dialog
}

/// Body with the heading; returns the box to append to.
fn dialog_body(dialog: &gtk::Window, heading: &str) -> gtk::Box {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_top(20);
    body.set_margin_bottom(16);
    body.set_margin_start(20);
    body.set_margin_end(20);
    let h = gtk::Label::builder().label(heading).xalign(0.0).wrap(true).build();
    h.add_css_class("frage-titel");
    body.append(&h);
    dialog.set_child(Some(&body));
    body
}

/// “Cancel” and the main button at the bottom right; returns the main button.
fn buttons(body: &gtk::Box, dialog: &gtk::Window, main: &str, destructive: bool) -> gtk::Button {
    let cancel = gtk::Button::with_label(tr("Cancel"));
    let ok = gtk::Button::with_label(main);
    ok.add_css_class(if destructive { "destructive-action" } else { "suggested-action" });
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.set_halign(gtk::Align::End);
    row.set_margin_top(8);
    row.append(&cancel);
    row.append(&ok);
    body.append(&row);
    let d = dialog.clone();
    cancel.connect_clicked(move |_| d.close());
    ok
}

/// The password field of a dialog body (to submit with Enter).
fn password_entry_of(body: &gtk::Box) -> Option<gtk::Entry> {
    let mut c = body.first_child();
    while let Some(w) = c {
        if let Some(e) = w.downcast_ref::<gtk::Entry>() {
            if !e.is_visibility_on() {
                return Some(e.clone());
            }
        }
        c = w.next_sibling();
    }
    None
}

trait VisibleText {
    fn is_visibility_on(&self) -> bool;
}

impl VisibleText for gtk::Entry {
    fn is_visibility_on(&self) -> bool {
        self.property::<bool>("visibility")
    }
}
