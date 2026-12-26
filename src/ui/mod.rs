pub mod conflict;
pub mod dialogs;
pub mod farben;
pub mod filemanager1;
pub mod half;
pub mod image;
pub mod info;
pub mod openwith;
pub mod pane;
pub mod preview;
pub mod print;
pub mod settings_window;
pub mod sidebar;
pub mod symbole;
pub mod thumbs;
pub mod tree;
pub mod window;
pub mod batch;
pub mod wortmarke;

pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).build()
}

thread_local! {
    /// Window buttons: "system" (default), "links" (left, Mac) or "rechts" (right).
    static BUTTON_SIDE: std::cell::RefCell<String> = std::cell::RefCell::new("system".into());
}

pub fn set_button_side(side: &str) {
    BUTTON_SIDE.with(|b| *b.borrow_mut() = side.to_string());
}

/// Window button layout for a header bar. `full`: main window (all three buttons),
/// otherwise a dialog (close only). `None` = as configured in the system.
pub fn button_layout(full: bool) -> Option<String> {
    let side = BUTTON_SIDE.with(|b| b.borrow().clone());
    match (side.as_str(), full) {
        ("links", true) => Some("close,minimize,maximize:".into()),
        ("links", false) => Some("close:".into()),
        ("rechts", true) => Some(":minimize,maximize,close".into()),
        ("rechts", false) => Some(":close".into()),
        (_, true) => None,
        // Dialogs: close button on the side where the system has it
        (_, false) => {
            let system = gtk::Settings::default()
                .and_then(|s| s.gtk_decoration_layout())
                .map(|g| g.to_string())
                .unwrap_or_default();
            let right = system.split(':').nth(1).is_some_and(|r| r.contains("close"));
            Some(if right { ":close".into() } else { "close:".into() })
        }
    }
}

thread_local! {
    /// Window buttons as traffic lights (Mac) instead of plain as in the design proposal.
    static AMPEL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn set_traffic_lights(on: bool) {
    AMPEL.with(|a| a.set(on));
}

/// Style classes shared by all explorer windows (Mac look, shape of the window buttons).
pub fn mark_window(w: &impl gtk::prelude::IsA<gtk::Widget>) {
    use gtk::prelude::WidgetExt;
    w.add_css_class("explorer");
    if AMPEL.with(|a| a.get()) {
        w.add_css_class("ampel");
    } else {
        w.remove_css_class("ampel");
    }
}

/// Takes a closed menu off its parent – a moment later, not at once: right after closing, GTK
/// still counts the pointer as being inside the menu and crashes if its surface is gone when the
/// next frame is painted. The parent is kept alive until then.
pub fn unparent_later(popover: &gtk::Popover) {
    use gtk::prelude::WidgetExt;
    let (popover, parent) = (popover.clone(), popover.parent());
    gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
        if popover.parent().is_some() {
            popover.unparent();
        }
        drop(parent);
    });
}
