//! Settings (gear at the bottom left): the sections on the left, the switches on the right.
//! Every change takes effect at once and is saved; the main window applies it via
//! `changed(key)`.

use crate::i18n::tr;
use crate::kern::settings::Settings;
use gtk::{glib, prelude::*};
use std::cell::RefCell;
use std::rc::Rc;

/// The entries of the context menu: (key, display text, group). A separator sits between
/// groups. Visibility and order are stored in the settings.
pub const MENU: [(&str, &str, u8); 25] = [
    ("oeffnen", "Open", 1),
    ("neuer_reiter", "Open in new tab", 1),
    ("oeffnen_mit", "Open with", 1),
    ("terminal", "Open terminal here", 1),
    ("ausschneiden", "Cut (icon)", 2),
    ("kopieren", "Copy (icon)", 2),
    ("einfuegen", "Paste (icon)", 2),
    ("kopieren_nach", "Copy to", 2),
    ("verschieben_nach", "Move to", 2),
    ("verknuepfung", "Create link", 2),
    ("pfad", "Copy path", 2),
    ("rueckgaengig", "Undo", 2),
    ("entpacken", "Extract here", 3),
    ("als_ordner", "Open archive as folder", 3),
    ("zip", "Compress as ZIP", 3),
    ("favorit", "Add to favorites (icon)", 4),
    ("sammlung", "Add to collection", 4),
    ("umbenennen", "Rename", 5),
    ("stapel", "Multiple actions", 5),
    ("drucken", "Print", 5),
    ("neuer_ordner", "New folder", 5),
    ("auswahl", "Selection", 5),
    ("ordnergroessen", "Calculate folder sizes", 5),
    ("informationen", "Properties", 5),
    ("papierkorb", "Move to trash (icon)", 6),
];

/// Order of the menu entries: the saved order, missing ones appended at the end.
pub fn menu_order(settings: &Settings) -> Vec<&'static str> {
    let mut order: Vec<&'static str> = settings
        .get("menue_reihenfolge")
        .unwrap_or("")
        .split(',')
        .filter_map(|id| MENU.iter().find(|(m, _, _)| *m == id).map(|(m, _, _)| *m))
        .collect();
    for (id, _, _) in MENU {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    order
}

pub fn menu_hidden(settings: &Settings) -> Vec<String> {
    settings.get("menue_aus").unwrap_or("").split(',').filter(|s| !s.is_empty()).map(String::from).collect()
}

pub struct Hooks {
    pub settings: Rc<RefCell<Settings>>,
    /// After every change, with the key.
    pub changed: Rc<dyn Fn(&str)>,
    /// Keyboard shortcuts for the overview: (key, effect).
    pub shortcuts: Vec<(&'static str, &'static str)>,
    /// Default file manager: (command to switch, way back).
    pub make_default: Rc<dyn Fn(bool) -> String>,
    pub current_default: Rc<dyn Fn() -> String>,
    /// Section to open first (e.g. "sprache" after switching the language); empty = the first one.
    pub start_page: &'static str,
}

pub fn open(parent: &impl IsA<gtk::Window>, hooks: Hooks) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .destroy_with_parent(true)
        .title(tr("Settings"))
        .default_width(860)
        .default_height(620)
        .build();
    crate::ui::mark_window(&window);
    window.add_css_class("einstellungen");
    let header = gtk::HeaderBar::new();
    header.set_decoration_layout(crate::ui::button_layout(false).as_deref());
    window.set_titlebar(Some(&header));

    let hooks = Rc::new(hooks);
    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_hexpand(true);
    let nav = gtk::ListBox::new();
    nav.add_css_class("navigation-sidebar");
    nav.add_css_class("bereiche");
    nav.set_size_request(200, -1);

    let pages: Vec<(&str, &str, gtk::Box)> = vec![
        // ordered by where a setting acts: how it looks, how the window is built, what the
        // list shows, how it is used
        ("darstellung", tr("Appearance"), page_look(&hooks)),
        ("aufbau", tr("Window layout"), page_layout(&hooks)),
        ("liste", tr("File list"), page_list(&hooks)),
        ("bedienung", tr("Behavior"), page_use(&hooks)),
        ("menue", tr("Context menu"), page_menu(&hooks)),
        ("sprache", tr("Language & Region"), page_region(&hooks)),
        ("tasten", tr("Keyboard shortcuts"), page_keys(&hooks)),
        ("standard", tr("Default file manager"), page_default(&hooks)),
        ("info", tr("About Yotun Files"), page_about()),
    ];
    for (id, title, page) in pages {
        let scroll = gtk::ScrolledWindow::builder().child(&page).hscrollbar_policy(gtk::PolicyType::Never).build();
        stack.add_titled(&scroll, Some(id), title);
        let label = gtk::Label::builder().label(title).xalign(0.0).build();
        let row = gtk::ListBoxRow::builder().child(&label).build();
        row.set_widget_name(id);
        nav.append(&row);
    }
    let st = stack.clone();
    nav.connect_row_selected(move |_, row| {
        if let Some(r) = row {
            st.set_visible_child_name(&r.widget_name());
        }
    });
    // Test run: YOTUN_FILES_TEST_EINSTELLUNGEN=<section> opens that section right away
    let start = std::env::var("YOTUN_FILES_TEST_EINSTELLUNGEN").unwrap_or_else(|_| hooks.start_page.to_string());
    // pages that were merged into others
    let start = match start.as_str() {
        "funktionen" | "leiste" => "aufbau".to_string(),
        "kopieren" => "bedienung".to_string(),
        _ => start,
    };
    let mut i = 0;
    let mut chosen = nav.row_at_index(0);
    while let Some(r) = nav.row_at_index(i) {
        if r.widget_name() == start.as_str() {
            chosen = Some(r);
        }
        i += 1;
    }
    nav.select_row(chosen.as_ref());
    // Test run: YOTUN_FILES_TEST_LIZENZ=1 opens the licence window as well
    if std::env::var_os("YOTUN_FILES_TEST_LIZENZ").is_some() {
        let w = window.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || licence_window(&w));
    }

    // left column: the sections
    nav.set_vexpand(true);
    let nav_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    nav_column.add_css_class("bereiche");
    nav_column.append(&nav);
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.append(&nav_column);
    body.append(&stack);
    window.set_child(Some(&body));
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    window.add_controller(keys);
    window.present();
}

// ---- Building blocks ----

fn page(title: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 6);
    b.add_css_class("seite");
    let t = gtk::Label::builder().label(title).xalign(0.0).build();
    t.add_css_class("seitentitel");
    b.append(&t);
    b
}

fn group(page: &gtk::Box, title: &str) -> gtk::Box {
    if !title.is_empty() {
        let t = gtk::Label::builder().label(title).xalign(0.0).build();
        t.add_css_class("gruppentitel");
        page.append(&t);
    }
    let g = gtk::Box::new(gtk::Orientation::Vertical, 0);
    g.add_css_class("gruppe");
    page.append(&g);
    g
}

/// Row: title and explanation on the left, the control on the right.
fn row(group: &gtk::Box, title: &str, hint: &str, control: &impl IsA<gtk::Widget>) {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    r.add_css_class("zeile");
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&gtk::Label::builder().label(title).xalign(0.0).wrap(true).build());
    if !hint.is_empty() {
        let h = gtk::Label::builder().label(hint).xalign(0.0).wrap(true).build();
        h.add_css_class("erklaerung");
        text.append(&h);
    }
    r.append(&text);
    let c = control.clone().upcast::<gtk::Widget>();
    c.set_valign(gtk::Align::Center);
    r.append(&c);
    group.append(&r);
}

fn switch(hooks: &Rc<Hooks>, group: &gtk::Box, title: &str, hint: &str, key: &'static str, default: bool) -> gtk::Switch {
    let sw = gtk::Switch::new();
    sw.set_active(hooks.settings.borrow().flag(key, default));
    let h = hooks.clone();
    sw.connect_active_notify(move |s| {
        h.settings.borrow_mut().set_flag(key, s.is_active());
        (h.changed)(key);
    });
    row(group, title, hint, &sw);
    sw
}

fn choice(hooks: &Rc<Hooks>, group: &gtk::Box, title: &str, hint: &str, key: &'static str, options: &[(&'static str, &str)], default: &str) {
    let labels: Vec<&str> = options.iter().map(|(_, l)| *l).collect();
    let dd = gtk::DropDown::from_strings(&labels);
    let current = hooks.settings.borrow().get(key).unwrap_or(default).to_string();
    if let Some(i) = options.iter().position(|(v, _)| *v == current) {
        dd.set_selected(i as u32);
    }
    let values: Vec<&'static str> = options.iter().map(|(v, _)| *v).collect();
    let h = hooks.clone();
    dd.connect_selected_notify(move |d| {
        if let Some(v) = values.get(d.selected() as usize) {
            h.settings.borrow_mut().set(key, *v);
            (h.changed)(key);
        }
    });
    row(group, title, hint, &dd);
}

// ---- Pages ----

fn page_look(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("Appearance"));
    let g = group(&p, tr("Colors"));
    choice(
        hooks,
        &g,
        tr("Color scheme"),
        tr("Design: calm colors of its own with one accent color, looks the same on every Linux. Gray: all colors from your system theme."),
        "farbschema",
        &[("design", tr("Design")), ("grau", tr("Gray (system theme)"))],
        "design",
    );
    let accents: Vec<(&'static str, &str)> = crate::ui::farben::ACCENTS.iter().map(|(id, name, ..)| (*id, tr(*name))).collect();
    choice(hooks, &g, tr("Accent color"), tr("For selection, the active tab and highlights (design scheme only)."), "akzent", &accents, "orange");
    choice(
        hooks,
        &g,
        tr("Light or dark"),
        tr("“As system” follows your theme (design scheme only)."),
        "helligkeit",
        &[("system", tr("As system")), ("hell", tr("Light")), ("dunkel", tr("Dark"))],
        "system",
    );
    let g = group(&p, tr("Window"));
    switch(hooks, &g, tr("Mac look"), tr("Traffic-light buttons, round shapes, calm bars. Off: entirely in the style of the system theme."), "mac-optik", true);
    choice(
        hooks,
        &g,
        tr("Window buttons"),
        tr("Close, minimize, maximize. “As system” follows the setting of your desktop."),
        "fensterknoepfe",
        &[("system", tr("As system")), ("links", tr("Left (like Mac)")), ("rechts", tr("Right"))],
        "system",
    );
    choice(
        hooks,
        &g,
        tr("Shape of the window buttons"),
        tr("Plain: the symbols – □ × without color, as in the terminal and other system programs. Traffic lights: colored circles like on the Mac, gray while the window is in the background."),
        "knopfform",
        &[("schlicht", tr("Plain")), ("ampel", tr("Traffic lights (Mac)"))],
        "schlicht",
    );
    let g = group(&p, tr("Font"));
    let font_switch = switch(
        hooks,
        &g,
        tr("Font grows with the window"),
        tr("If you make the window larger, the font gets larger, and vice versa (80–170 %). The starting point is the window width when switched on."),
        "schrift-mit-fenster",
        false,
    );
    // Back to the system font: the current window width becomes the new starting point (100 %).
    let reset = gtk::Button::with_label(tr("Reset"));
    reset.set_sensitive(font_switch.is_active());
    font_switch.bind_property("active", &reset, "sensitive").build();
    let h = hooks.clone();
    reset.connect_clicked(move |_| {
        h.settings.borrow_mut().set("schrift-bezug", "");
        (h.changed)("schrift-bezug");
    });
    if std::env::var_os("YOTUN_FILES_TEST_SCHRIFT_ZURUECK").is_some() {
        let r = reset.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(700), move || {
            r.emit_clicked();
            if let Some(w) = r.root().and_downcast::<gtk::Window>() {
                w.close(); // main window free again for the screenshot
            }
        });
    }
    row(&g, tr("Font at system size"), tr("Resets the font to the size of your system. From the current window size on it grows along again."), &reset);
    let g = group(&p, tr("Custom styling"));
    let b = gtk::Button::with_label(tr("Open style file"));
    b.connect_clicked(|_| {
        let file = crate::platform::config_dir().join("style.css");
        if !file.exists() {
            let _ = std::fs::create_dir_all(crate::platform::config_dir());
            let _ = std::fs::write(
                &file,
                "/* Custom styling for Yotun Files (GTK CSS). Takes effect after a restart.\n   Example: */\n/* .haelfte columnview.liste > listview > row > cell { padding: 6px 10px; } */\n",
            );
        }
        let _ = crate::platform::open_default(&file);
    });
    row(&g, tr("Custom style file"), tr("For everything that cannot be set here. Takes effect after a restart."), &b);
    p
}

/// Language and region formats. "System" follows the locale of the desktop; the language takes
/// effect after a restart, the formats at once.
fn page_region(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("Language & Region"));
    let g = group(&p, tr("Language"));
    let mut languages: Vec<(&'static str, &str)> = vec![("system", tr("As system"))];
    languages.extend(crate::i18n::languages());
    choice(
        hooks,
        &g,
        tr("Language"),
        tr("Language of menus, buttons and messages. Takes effect at once."),
        "language",
        &languages,
        "system",
    );
    // Own languages: a translated copy of po/yotun-files.pot as <code>.po in this folder
    let folder = crate::i18n::user_dir();
    let open = gtk::Button::with_label(tr("Open languages folder"));
    let f = folder.clone();
    // opens the folder right here in Yotun Files: new tab in the main window, the settings window
    // closes so the folder is visible (before, it went to the system's default file manager – that
    // is Yotun Files itself, whose new tab then lay hidden behind the settings)
    open.connect_clicked(move |b| {
        let _ = std::fs::create_dir_all(&f);
        // the translation template goes into the folder as well (always the current one of this version)
        let _ = std::fs::write(f.join("yotun-files.pot"), include_str!("../../po/yotun-files.pot"));
        if let Some(w) = b.root().and_downcast::<gtk::Window>() {
            w.close();
        }
        crate::ui::window::open_paths(std::slice::from_ref(&f), false);
        if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
            eprintln!("languages folder opened: {}", f.display());
        }
    });
    // Test run: YOTUN_FILES_TEST_SPRACHORDNER=1 clicks the button
    if std::env::var_os("YOTUN_FILES_TEST_SPRACHORDNER").is_some() {
        let o = open.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || o.emit_clicked());
    }
    row(
        &g,
        tr("Add a language"),
        &crate::i18n::trf(
            "The button opens {folder} and puts the template yotun-files.pot in it. Translate the template (for example with an AI model, keeping every {placeholder}), save it there as <code>.po (fr.po, es.po …) and restart Yotun Files.",
            // inside the home folder shown as ~/… (shorter, and no user name on screen)
            &[("folder", &crate::ui::pane::tilde(&folder))],
        ),
        &open,
    );
    let g = group(&p, tr("Formats"));
    choice(
        hooks,
        &g,
        tr("Decimal separator"),
        tr("For sizes such as 1.2 MB."),
        "decimal_separator",
        &[("system", tr("As system")), ("point", tr("Point (1.2)")), ("comma", tr("Comma (1,2)"))],
        "system",
    );
    choice(
        hooks,
        &g,
        tr("Thousands separator"),
        tr("For exact byte counts such as 1,234,567."),
        "thousands_separator",
        &[
            ("system", tr("As system")),
            ("comma", tr("Comma (1,234,567)")),
            ("point", tr("Point (1.234.567)")),
            ("space", tr("Space (1 234 567)")),
            ("apostrophe", tr("Apostrophe (1'234'567)")),
            ("none", tr("None (1234567)")),
        ],
        "system",
    );
    choice(
        hooks,
        &g,
        tr("Date format"),
        "",
        "date_format",
        &[
            ("system", tr("As system")),
            ("dmy_dots", "31.12.2026"),
            ("dmy_slash", "31/12/2026"),
            ("mdy_slash", "12/31/2026"),
            ("iso", "2026-12-31"),
        ],
        "system",
    );
    choice(
        hooks,
        &g,
        tr("Time format"),
        "",
        "time_format",
        &[("system", tr("As system")), ("24", tr("24 hours (14:05)")), ("12", tr("12 hours (2:05 PM)"))],
        "system",
    );
    choice(
        hooks,
        &g,
        tr("Size units"),
        tr("Steps of 1000 as on macOS and in most file managers, or steps of 1024 as on Windows."),
        "size_units",
        &[("decimal", tr("1000 (kB, MB, GB)")), ("binary", tr("1024 (KiB, MiB, GiB)"))],
        "decimal",
    );
    p
}

fn page_use(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("Behavior"));
    let g = group(&p, "");
    let old_single = hooks.settings.borrow().get("einfachklick") == Some("1");
    choice(
        hooks,
        &g,
        tr("Single click opens"),
        tr("What opens with one click. Everything else opens with a double click or Enter."),
        "klick_oeffnet",
        &[
            ("ordner", tr("Folders only")),
            ("dateien", tr("Files only")),
            ("beides", tr("Folders and files")),
            ("doppelklick", tr("Nothing (always double click)")),
        ],
        if old_single { "beides" } else { "ordner" },
    );
    choice(
        hooks,
        &g,
        tr("Typing in the list"),
        tr("Jump goes to the matching file, filter hides everything else (filter otherwise with Ctrl+F)."),
        "tippen",
        &[("springen", tr("Jumps to the file")), ("filtern", tr("Filters the list"))],
        "springen",
    );
    switch(hooks, &g, tr("Ask before moving to trash"), tr("Items in the trash can be restored; the question is only an extra safety net."), "rueckfrage_papierkorb", false);
    let g = group(&p, tr("Copying and moving"));
    switch(hooks, &g, tr("Verify copies (checksum)"), tr("Every file is read again at the destination and compared with the original. Safer, takes a little longer."), "pruefsumme", false);
    switch(hooks, &g, tr("Replaced files to trash"), tr("When replacing, the old file goes to the trash instead of being lost. Off: overwrite permanently."), "ersetzte_papierkorb", true);
    p
}

fn page_menu(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("Context menu"));
    let hint = gtk::Label::builder()
        .label(tr("Show and hide entries and reorder them with the arrows. The menu still only shows what fits the selection."))
        .xalign(0.0)
        .wrap(true)
        .build();
    hint.add_css_class("erklaerung");
    p.append(&hint);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.add_css_class("gruppe");
    p.append(&list);
    let rebuild: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::default();
    let build: Rc<dyn Fn()> = {
        let (hooks, list, rebuild) = (hooks.clone(), list.clone(), rebuild.clone());
        Rc::new(move || {
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let order = menu_order(&hooks.settings.borrow());
            let hidden = menu_hidden(&hooks.settings.borrow());
            for (i, id) in order.iter().enumerate() {
                let label = MENU.iter().find(|(m, _, _)| m == id).map(|(_, l, _)| tr(*l)).unwrap_or(id);
                let r = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                r.add_css_class("zeile");
                let sw = gtk::Switch::new();
                sw.set_active(!hidden.iter().any(|h| h == id));
                sw.set_valign(gtk::Align::Center);
                r.append(&sw);
                r.append(&gtk::Label::builder().label(label).xalign(0.0).hexpand(true).build());
                for (icon, delta) in [("go-up-symbolic", -1i32), ("go-down-symbolic", 1)] {
                    let b = gtk::Button::from_icon_name(icon);
                    b.add_css_class("flat");
                    let target = i as i32 + delta;
                    b.set_sensitive(target >= 0 && (target as usize) < order.len());
                    let (h, rb, order) = (hooks.clone(), rebuild.clone(), order.clone());
                    b.connect_clicked(move |_| {
                        let mut o = order.clone();
                        o.swap(i, target as usize);
                        h.settings.borrow_mut().set("menue_reihenfolge", o.join(","));
                        (h.changed)("menue_reihenfolge");
                        let again = rb.borrow().clone();
                        if let Some(f) = again {
                            glib::idle_add_local_once(move || f());
                        }
                    });
                    r.append(&b);
                }
                let (h, id) = (hooks.clone(), id.to_string());
                sw.connect_active_notify(move |s| {
                    let mut hidden = menu_hidden(&h.settings.borrow());
                    hidden.retain(|x| *x != id);
                    if !s.is_active() {
                        hidden.push(id.clone());
                    }
                    h.settings.borrow_mut().set("menue_aus", hidden.join(","));
                    (h.changed)("menue_aus");
                });
                list.append(&r);
            }
        })
    };
    *rebuild.borrow_mut() = Some(build.clone());
    build();
    let reset = gtk::Button::with_label(tr("Restore defaults"));
    reset.set_halign(gtk::Align::Start);
    reset.set_margin_top(10);
    let (h, b) = (hooks.clone(), build.clone());
    reset.connect_clicked(move |_| {
        h.settings.borrow_mut().set("menue_reihenfolge", "");
        h.settings.borrow_mut().set("menue_aus", "");
        (h.changed)("menue_aus");
        b();
    });
    p.append(&reset);
    p
}

/// How the window is built: workspaces and tabs, the bar between the columns, the function keys
/// and the sidebar.
fn page_layout(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("Window layout"));
    let g = group(&p, tr("Workspaces and tabs"));
    switch(hooks, &g, tr("Workspaces"), tr("Row above the lists with saved views of all columns. Off: the row only shows the column choice; saved workspaces are kept."), "arbeitsbereiche", true);
    choice(
        hooks,
        &g,
        tr("Show workspaces in"),
        tr("In their own row above the tabs, or in the title bar – that saves one row of height. The column choice moves along."),
        "arbeitsbereiche_ort",
        &[("zeile", tr("Own row above the tabs")), ("titelleiste", tr("Title bar"))],
        "zeile",
    );
    switch(hooks, &g, tr("Tabs"), tr("Several folders per column. Off: no tab bar, “open in new tab” opens in the current one; open tabs are kept and come back when switched on."), "reiter", true);
    let g = group(&p, tr("Between the columns"));
    switch(
        hooks,
        &g,
        tr("Bar between the columns"),
        tr("Buttons between the columns to move, copy and swap. Without it: F5, F6 and Ctrl+U."),
        "mittelleiste",
        false,
    );
    switch(
        hooks,
        &g,
        tr("Headings in the middle bar"),
        tr("Small labels above the button groups (move, copy, swap). The bar becomes wider."),
        "mittelleiste_titel",
        false,
    );
    let g = group(&p, tr("Function keys"));
    choice(
        hooks,
        &g,
        tr("Bar"),
        tr("One bar at the bottom across the whole window (acts on the column you are working in) or a separate one under each column (acts on that column)."),
        "funktionstasten-ort",
        &[("fenster", tr("Across the whole window")), ("haelften", tr("Under each column"))],
        "fenster",
    );
    choice(
        hooks,
        &g,
        tr("Button style"),
        "",
        "funktionstasten",
        &[("text", tr("F key and label")), ("symbol", tr("Icon and F key")), ("beides", tr("Icon, F key and label"))],
        "text",
    );
    // Places, drives and recently visited are always there; these three can be switched off
    let g = group(&p, tr("Sidebar"));
    switch(hooks, &g, tr("Favorites"), tr("Your bookmarked folders (Ctrl+D)."), "leiste_favoriten", true);
    switch(hooks, &g, tr("Collections"), tr("Headings of your own with folders and files, shown together in one combined view. Only a view: nothing is copied or moved, everything stays where it is – but deleting or renaming there changes the real file. Off: they disappear from the sidebar and menu; saved collections are kept."), "sammlungen", true);
    switch(hooks, &g, tr("Servers"), tr("Saved servers and the short names from ~/.ssh/config – a click connects (SFTP, FTP, SMB, WebDAV)"), "leiste_server", true);
    let always = gtk::Label::new(Some(tr("always shown")));
    always.add_css_class("dim-label");
    row(&g, tr("Places, Drives, Recently visited"), tr("Home folder, trash, USB sticks and disks, the folders you visited last."), &always);
    let spin = gtk::SpinButton::with_range(1.0, 30.0, 1.0);
    let current = hooks.settings.borrow().get("zuletzt_anzahl").and_then(|v| v.parse::<f64>().ok()).unwrap_or(12.0);
    spin.set_value(current);
    let h = hooks.clone();
    spin.connect_value_changed(move |s| {
        h.settings.borrow_mut().set("zuletzt_anzahl", (s.value() as usize).to_string());
        (h.changed)("zuletzt_anzahl");
    });
    row(&g, tr("Number of “Recently visited”"), "", &spin);
    p
}

/// What the file list shows.
fn page_list(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("File list"));
    let g = group(&p, tr("Rows and icons"));
    choice(hooks, &g, tr("Rows in the list"), "", "zeilen", &[("eng", tr("Compact")), ("normal", tr("Normal")), ("luftig", tr("Spacious"))], "eng");
    choice(
        hooks,
        &g,
        tr("Icon size"),
        tr("Applies to all tabs; can still be changed per tab with Ctrl+mouse wheel."),
        "zoom_standard",
        &[("0", tr("Very small")), ("1", tr("Small")), ("2", tr("Medium")), ("3", tr("Large")), ("4", tr("Very large")), ("5", tr("Huge"))],
        "2",
    );
    choice(
        hooks,
        &g,
        tr("File icons"),
        tr("Colorful: icons of its own as in the design proposal – colored badges for file types, folders with symbols (gear for “config” …). System: the icons of your theme."),
        "symbole",
        &[("bunt", tr("Colorful")), ("system", tr("System theme"))],
        "bunt",
    );
    let g = group(&p, tr("Additional information"));
    switch(hooks, &g, tr("Git markers"), tr("State of the files in Git projects (● changed, + new …) and the branch in the status bar."), "git", true);
    switch(hooks, &g, tr("Thumbnails"), tr("Photos, PDFs and videos show a picture in the icon view."), "vorschaubilder", true);
    switch(hooks, &g, tr("Thumbnails on network drives"), tr("Fetches every file over the network for this – better off with a slow connection."), "vorschaubilder_netz", false);
    p
}

fn page_keys(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("Keyboard shortcuts"));
    let hint = gtk::Label::builder().label(tr("Overview of all keyboard shortcuts.")).xalign(0.0).build();
    hint.add_css_class("erklaerung");
    p.append(&hint);
    let g = group(&p, "");
    for (key, what) in &hooks.shortcuts {
        let k = gtk::Label::new(Some(tr(*key)));
        k.add_css_class("dim-label");
        row(&g, tr(*what), "", &k);
    }
    p
}

/// Legal notices as the GPL asks for in programs with a user interface: copyright, licence,
/// no warranty, where the source is – plus the note on name and logo.
fn page_about() -> gtk::Box {
    let p = page(tr("About Yotun Files"));
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    head.add_css_class("ueberkopf");
    let logo = gtk::Image::from_icon_name(crate::APP_ID);
    logo.set_pixel_size(80);
    head.append(&logo);
    let names = gtk::Box::new(gtk::Orientation::Vertical, 4);
    names.set_valign(gtk::Align::Center);
    // wordmark “YØTUN FILES” in the line style of the Yotun wordmark
    let title = crate::ui::wortmarke::wordmark(30);
    title.set_halign(gtk::Align::Start);
    title.set_margin_bottom(4);
    names.append(&title);
    names.append(&gtk::Label::builder().label(&crate::i18n::trf("Version {version}", &[("version", &env!("CARGO_PKG_VERSION"))])).xalign(0.0).build());
    names.append(&gtk::Label::builder().label(tr("A file manager for Linux: up to three columns with tabs, workspaces and quick look.")).xalign(0.0).wrap(true).build());
    head.append(&names);
    p.append(&head);
    let g = group(&p, tr("License"));
    let text = |t: &str| {
        let l = gtk::Label::builder().label(t).xalign(0.0).wrap(true).build();
        l.add_css_class("zeile");
        l
    };
    g.append(&text("Copyright © 2026 balko16"));
    g.append(&text(&crate::i18n::trf("This version of Yotun Files ({version}) is free software: you may use, study, share and change it under the terms of the GNU General Public License, version 3 or (at your option) any later version.", &[("version", &env!("CARGO_PKG_VERSION"))])));
    g.append(&text(tr("It comes with ABSOLUTELY NO WARRANTY – not even for merchantability or fitness for a particular purpose.")));
    g.append(&text(tr("The name “Yotun Files” and its logo belong to the author and are not covered by the license.")));
    let links = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    links.add_css_class("zeile");
    // say where the link leads: it opens the browser and leaves the program
    let source = gtk::LinkButton::with_label(env!("CARGO_PKG_REPOSITORY"), tr("Source code on GitHub"));
    source.set_tooltip_text(Some(&crate::i18n::trf("Opens {url} in your web browser", &[("url", &env!("CARGO_PKG_REPOSITORY"))])));
    links.append(&source);
    let licence = gtk::Button::with_label(tr("Show license"));
    licence.connect_clicked(|b| {
        if let Some(w) = b.root().and_downcast::<gtk::Window>() {
            licence_window(&w);
        }
    });
    links.append(&licence);
    g.append(&links);
    let url = gtk::Label::builder().label(env!("CARGO_PKG_REPOSITORY")).xalign(0.0).selectable(true).build();
    url.add_css_class("erklaerung");
    url.add_css_class("zeile");
    g.append(&url);

    // Feedback via GitHub: opens the issue form in the browser with the version filled in. Nothing is
    // sent by the program – the user reads and submits it on GitHub (a GitHub account is needed).
    let g = group(&p, tr("Feedback"));
    let hint = gtk::Label::builder()
        .label(tr("Opens the form on GitHub in your web browser, with the version already filled in. You need a GitHub account; nothing is sent until you submit it there."))
        .xalign(0.0)
        .wrap(true)
        .build();
    hint.add_css_class("erklaerung");
    hint.add_css_class("zeile");
    g.append(&hint);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.add_css_class("zeile");
    for (label, template) in [(tr("Suggest an improvement"), "feature.yml"), (tr("Report a problem"), "bug.yml")] {
        let b = gtk::Button::with_label(label);
        b.connect_clicked(move |_| {
            let url = format!(
                "{}/issues/new?template={template}&version={}&install={}",
                env!("CARGO_PKG_REPOSITORY"),
                gtk::glib::Uri::escape_string(env!("CARGO_PKG_VERSION"), None, false),
                gtk::glib::Uri::escape_string(install_kind(), None, false)
            );
            if let Err(e) = gtk::gio::AppInfo::launch_default_for_uri(&url, None::<&gtk::gio::AppLaunchContext>) {
                eprintln!("Cannot open {url}: {e}");
            }
        });
        row.append(&b);
    }
    g.append(&row);
    p
}

/// Own licence window instead of GTK's standard one: opaque like the other dialogs and with every
/// text in the language chosen in Yotun Files (GTK's window follows the system language). The licence
/// itself is shown in its binding English original – the FSF publishes no official translations.
fn licence_window(parent: &gtk::Window) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .title(tr("License"))
        .default_width(720)
        .default_height(640)
        .build();
    crate::ui::mark_window(&window);
    window.add_css_class("lizenz");
    let header = gtk::HeaderBar::new();
    header.set_decoration_layout(crate::ui::button_layout(false).as_deref());
    window.set_titlebar(Some(&header));
    let column = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for m in [gtk::Box::set_margin_top, gtk::Box::set_margin_bottom, gtk::Box::set_margin_start, gtk::Box::set_margin_end] {
        m(&column, 16);
    }
    let intro = gtk::Label::builder()
        .label(&crate::i18n::trf(
            "This version of Yotun Files ({version}) is licensed under the GNU General Public License, version 3 or later. It comes with ABSOLUTELY NO WARRANTY. The binding text of the license is the English original below.",
            &[("version", &env!("CARGO_PKG_VERSION"))],
        ))
        .xalign(0.0)
        .wrap(true)
        .build();
    column.append(&intro);
    let buffer = gtk::TextBuffer::new(None);
    buffer.set_text(include_str!("../../LICENSE"));
    let text = gtk::TextView::builder()
        .buffer(&buffer)
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .left_margin(12)
        .right_margin(12)
        .top_margin(8)
        .bottom_margin(8)
        .build();
    text.add_css_class("lizenztext");
    let scroll = gtk::ScrolledWindow::builder().child(&text).vexpand(true).build();
    column.append(&scroll);
    window.set_child(Some(&column));
    window.present();
}

fn page_default(hooks: &Rc<Hooks>) -> gtk::Box {
    let p = page(tr("Default file manager"));
    let g = group(&p, "");
    let current = gtk::Label::new(Some(&(hooks.current_default)()));
    current.add_css_class("dim-label");
    row(&g, tr("Current default"), tr("Opens folders from other programs. “Show in folder” too when set up from the source code."), &current);
    let result = gtk::Label::builder().xalign(0.0).wrap(true).build();
    result.add_css_class("erklaerung");
    let b = gtk::Button::with_label(tr("Yotun Files as default"));
    b.add_css_class("suggested-action");
    {
        let (h, current, result) = (hooks.clone(), current.clone(), result.clone());
        b.connect_clicked(move |_| {
            result.set_text(&(h.make_default)(true));
            current.set_text(&(h.current_default)());
        });
    }
    row(&g, tr("Switch"), tr("Makes Yotun Files the default; the previous file manager is backed up."), &b);
    let back = gtk::Button::with_label(tr("Back to the previous"));
    {
        let (h, current, result) = (hooks.clone(), current.clone(), result.clone());
        back.connect_clicked(move |_| {
            result.set_text(&(h.make_default)(false));
            current.set_text(&(h.current_default)());
        });
    }
    row(&g, tr("Way back"), tr("Restores the file manager that was the default before."), &back);
    let note = gtk::Label::builder()
        .label(tr("Note: some theme or setup tools set their own default file manager whenever they run. If the switch does not stick, check those tools."))
        .xalign(0.0)
        .wrap(true)
        .build();
    note.add_css_class("erklaerung");
    p.append(&note);
    p.append(&result);
    p
}

/// How this copy was installed, for the "Report a problem" form (not translated: the form is English).
fn install_kind() -> &'static str {
    if std::env::var_os("APPIMAGE").is_some() {
        "AppImage"
    } else if std::env::var_os("FLATPAK_ID").is_some() {
        "Flatpak"
    } else if crate::platform::source_dir().is_some() {
        "built from source"
    } else {
        "other"
    }
}
