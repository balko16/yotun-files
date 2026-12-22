//! One column of the multi-column window, with tabs. Every tab is a complete view
//! (`Pane`) with its own folder, view, sorting and preview.
//! The tab bar is always visible (design proposal), with “+” next to it.

use crate::i18n::tr;
use crate::kern::collections::Collections;
use crate::kern::settings::Settings;
use crate::ui::pane::{Location, Pane};
use gtk::{glib, pango, prelude::*};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

#[derive(Clone)]
pub struct Half(Rc<Inner>);

struct Inner {
    /// "links" or "rechts" – prefix of the settings keys.
    side: &'static str,
    notebook: gtk::Notebook,
    collections: Rc<RefCell<Collections>>,
    /// Attaches the main window's callbacks to every new tab.
    wire: Box<dyn Fn(&Pane)>,
    panes: RefCell<Vec<Pane>>,
    /// Tabs switched on (Settings → Window layout → Tabs). Off: no tab bar, “new tab” opens in place.
    tabs_on: std::cell::Cell<bool>,
}

impl Half {
    pub fn new(side: &'static str, collections: Rc<RefCell<Collections>>, wire: impl Fn(&Pane) + 'static) -> Half {
        let notebook = gtk::Notebook::builder().scrollable(true).show_border(false).build();
        notebook.add_css_class("reiter");
        notebook.add_css_class(side);
        notebook.set_hexpand(true);
        // “+” to the right of the tabs (design proposal)
        let plus = gtk::Button::from_icon_name("list-add-symbolic");
        plus.add_css_class("flat");
        plus.add_css_class("reiter-neu");
        plus.set_tooltip_text(Some(tr("New tab (Ctrl+T)")));
        plus.set_valign(gtk::Align::Center);
        plus.set_focus_on_click(false);
        notebook.set_action_widget(&plus, gtk::PackType::End);
        let half = Half(Rc::new(Inner {
            side,
            notebook,
            collections,
            wire: Box::new(wire),
            panes: RefCell::new(Vec::new()),
            tabs_on: std::cell::Cell::new(true),
        }));

        let w = Rc::downgrade(&half.0);
        plus.connect_clicked(move |_| {
            if let Some(inner) = w.upgrade() {
                Half(inner).new_tab(None);
            }
        });

        // A click on the tab bar – also on the tab that is already open there – makes this column
        // the active one (title, highlighting) and puts the keyboard into its list. Switching to
        // another tab is handled below; clicking the open tab does not switch, so it needs this.
        let w = Rc::downgrade(&half.0);
        let click = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
        click.connect_pressed(move |g, _, x, y| {
            let Some(inner) = w.upgrade() else { return };
            // only the tab bar itself, not the list or the address field below it
            let nb = inner.notebook.clone();
            let mut hit = nb.pick(x, y, gtk::PickFlags::DEFAULT);
            let mut on_tabs = false;
            while let Some(widget) = hit {
                if widget == nb {
                    break;
                }
                if widget.css_name() == "header" && widget.parent().as_ref() == Some(nb.upcast_ref()) {
                    on_tabs = true;
                    break;
                }
                hit = widget.parent();
            }
            if !on_tabs {
                return;
            }
            let _ = g;
            let half = Half(inner);
            if let Some(pane) = half.try_current() {
                pane.activate_here();
                glib::idle_add_local_once(move || pane.focus_view());
            }
        });
        half.0.notebook.add_controller(click);

        // When switching tabs, continue working in that tab's list right away
        let w = Rc::downgrade(&half.0);
        half.0.notebook.connect_switch_page(move |_, page, _| {
            let (Some(inner), page) = (w.upgrade(), page.clone()) else { return };
            glib::idle_add_local_once(move || {
                let half = Half(inner);
                if let Some(pane) = half.pane_of(&page) {
                    pane.focus_view();
                }
            });
        });
        half
    }

    pub fn root(&self) -> gtk::Notebook {
        self.0.notebook.clone()
    }

    /// The column is in use: active tab in the accent color.
    pub fn set_active(&self, active: bool) {
        if active {
            self.0.notebook.add_css_class("aktiv");
        } else {
            self.0.notebook.remove_css_class("aktiv");
        }
    }

    /// All tabs in the order of the tab bar.
    pub fn panes(&self) -> Vec<Pane> {
        let nb = &self.0.notebook;
        (0..nb.n_pages())
            .filter_map(|i| nb.nth_page(Some(i)))
            .filter_map(|w| self.pane_of(&w))
            .collect()
    }

    pub fn current(&self) -> Pane {
        let nb = &self.0.notebook;
        nb.nth_page(nb.current_page())
            .and_then(|w| self.pane_of(&w))
            .or_else(|| self.0.panes.borrow().first().cloned())
            .expect("at least one tab")
    }

    /// Like `current`, but empty as long as the column has no tab yet (at start).
    pub fn try_current(&self) -> Option<Pane> {
        let nb = &self.0.notebook;
        nb.nth_page(nb.current_page())
            .and_then(|w| self.pane_of(&w))
            .or_else(|| self.0.panes.borrow().first().cloned())
    }

    fn pane_of(&self, page: &gtk::Widget) -> Option<Pane> {
        self.0.panes.borrow().iter().find(|p| p.root().upcast_ref::<gtk::Widget>() == page).cloned()
    }

    /// New, empty tab (no location yet): to the right of the current one or at the very end.
    fn add_tab(&self, next_to_current: bool) -> Pane {
        let s = &self.0;
        let pane = Pane::new(s.collections.clone());
        (s.wire)(&pane);

        let icon = gtk::Image::from_icon_name("folder-symbolic");
        let label = gtk::Label::builder()
            .ellipsize(pango::EllipsizeMode::Middle)
            .width_chars(12)
            .max_width_chars(22)
            .hexpand(true)
            .build();
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.add_css_class("reiter-schliessen");
        close.set_tooltip_text(Some(tr("Close tab (Ctrl+W)")));
        close.set_focus_on_click(false);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("farbpunkt");
        dot.set_valign(gtk::Align::Center);
        dot.set_visible(false);
        let tab = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        tab.add_css_class("reiterkopf");
        tab.append(&dot);
        tab.append(&icon);
        tab.append(&label);
        tab.append(&close);
        tab.set_tooltip_text(Some(tr("Right-click: choose color")));

        let (t, d) = (tab.clone(), dot.clone());
        pane.connect_color(move |color| {
            for c in COLORS.iter().map(|(c, _)| *c) {
                t.remove_css_class(&format!("farbe-{c}"));
                d.remove_css_class(&format!("farbe-{c}"));
            }
            d.set_visible(color != "keine");
            if color != "keine" {
                t.add_css_class(&format!("farbe-{color}"));
                d.add_css_class(&format!("farbe-{color}"));
            }
        });
        // Right-click on the tab: color, new tab, close
        let right = gtk::GestureClick::builder().button(3).build();
        let (w, p, anchor) = (Rc::downgrade(&self.0), pane.clone(), tab.clone());
        right.connect_pressed(move |_, _, _, _| {
            if let Some(inner) = w.upgrade() {
                Half(inner).tab_menu(&p, &anchor);
            }
        });
        tab.add_controller(right);

        let (l, i) = (label.clone(), icon.clone());
        pane.connect_location(move |location| {
            let (text, icon) = tab_title(location);
            l.set_text(&text);
            l.set_tooltip_text(Some(&text));
            i.set_icon_name(Some(icon));
        });
        let w = Rc::downgrade(&self.0);
        let p = pane.clone();
        close.connect_clicked(move |_| {
            if let Some(inner) = w.upgrade() {
                Half(inner).close(&p);
            }
        });
        // Middle-click on the tab closes it (as in a browser)
        let middle = gtk::GestureClick::builder().button(2).build();
        let (w, p) = (Rc::downgrade(&self.0), pane.clone());
        middle.connect_pressed(move |_, _, _, _| {
            if let Some(inner) = w.upgrade() {
                Half(inner).close(&p);
            }
        });
        tab.add_controller(middle);

        let w: Weak<Inner> = Rc::downgrade(&self.0);
        pane.connect_new_tab(move || {
            if let Some(inner) = w.upgrade() {
                Half(inner).new_tab(None);
            }
        });

        let position = if next_to_current { s.notebook.current_page().map(|p| p + 1) } else { None };
        let root = pane.root();
        s.notebook.insert_page(&root, Some(&tab), position);
        s.notebook.set_tab_reorderable(&root, true);
        s.notebook.page(&root).set_tab_expand(false); // fixed width as in the design proposal
        s.panes.borrow_mut().push(pane.clone());
        self.update_bar();
        pane
    }

    fn tab_menu(&self, pane: &Pane, anchor: &gtk::Box) {
        let popover = gtk::Popover::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        column.set_margin_top(6);
        column.set_margin_bottom(6);
        column.set_margin_start(6);
        column.set_margin_end(6);
        let heading = gtk::Label::builder().label(tr("Tab color")).xalign(0.0).build();
        heading.add_css_class("dim-label");
        column.append(&heading);
        let colors = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        colors.add_css_class("farbwahl");
        for (color, name) in COLORS {
            let b = gtk::Button::new();
            b.add_css_class("flat");
            b.set_tooltip_text(Some(tr(name)));
            let swatch = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            swatch.add_css_class("farbpunkt");
            swatch.add_css_class(&format!("farbe-{color}"));
            swatch.set_size_request(14, 14);
            b.set_child(Some(&swatch));
            if pane.color() == color {
                b.add_css_class("raised");
            }
            let (p, po) = (pane.clone(), popover.clone());
            b.connect_clicked(move |_| {
                p.set_color(color);
                po.popdown();
            });
            colors.append(&b);
        }
        column.append(&colors);
        for (label, close) in [(tr("New tab"), false), (tr("Close tab"), true)] {
            let b = gtk::Button::with_label(label);
            b.add_css_class("flat");
            let (half, p, po) = (self.clone(), pane.clone(), popover.clone());
            b.connect_clicked(move |_| {
                po.popdown();
                if close {
                    half.close(&p);
                } else {
                    half.new_tab(None);
                }
            });
            column.append(&b);
        }
        popover.set_child(Some(&column));
        popover.set_parent(anchor);
        popover.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        popover.popup();
    }

    /// New tab with the view of the current one; location: `location` or the same as the current one.
    pub fn new_tab(&self, location: Option<Location>) {
        let current = self.current();
        if !self.0.tabs_on.get() {
            // tabs switched off: open in the current tab instead
            if let Some(l) = location {
                current.open_location(l, true, vec![]);
            }
            return;
        }
        let pane = self.add_tab(true);
        pane.copy_view_from(&current);
        // make the new tab the current one first: whoever follows the location (window title,
        // sidebar mark) then already sees the new tab, even without focus (window in the background)
        let n = self.0.notebook.page_num(&pane.root());
        self.0.notebook.set_current_page(n);
        pane.open_location(location.unwrap_or_else(|| current.location()), false, vec![]);
    }

    /// Closes a tab; the last one always stays open.
    pub fn close(&self, pane: &Pane) {
        let s = &self.0;
        if s.panes.borrow().len() <= 1 {
            return;
        }
        if let Some(n) = s.notebook.page_num(&pane.root()) {
            s.notebook.remove_page(Some(n));
        }
        s.panes.borrow_mut().retain(|p| !p.same(pane));
        pane.shutdown();
        self.update_bar();
    }

    pub fn close_current(&self) {
        self.close(&self.current());
    }

    pub fn step(&self, delta: i32) {
        if !self.0.tabs_on.get() {
            return;
        }
        let nb = &self.0.notebook;
        let n = nb.n_pages() as i32;
        if n < 2 {
            return;
        }
        let current = nb.current_page().unwrap_or(0) as i32;
        nb.set_current_page(Some(((current + delta).rem_euclid(n)) as u32));
    }

    /// The tab bar is always visible, even with one tab: that is where “+” sits
    /// (design proposal). The last tab has no ×, it always stays open.
    /// Tabs on or off. Off hides the tab bar; tabs already open are kept (shown again when on).
    pub fn set_tabs_enabled(&self, on: bool) {
        self.0.tabs_on.set(on);
        self.update_bar();
    }

    fn update_bar(&self) {
        let nb = &self.0.notebook;
        nb.set_show_tabs(self.0.tabs_on.get());
        let single = nb.n_pages() <= 1;
        for i in 0..nb.n_pages() {
            let Some(page) = nb.nth_page(Some(i)) else { continue };
            let Some(tab) = nb.tab_label(&page) else { continue };
            let mut child = tab.first_child();
            while let Some(c) = child {
                if c.has_css_class("reiter-schliessen") {
                    c.set_visible(!single);
                }
                child = c.next_sibling();
            }
        }
    }

    // ---- Settings: "links.reiter", "links.aktiv", per tab "links", "links.2", … ----

    fn prefix(&self, index: usize) -> String {
        if index == 0 {
            self.0.side.to_string()
        } else {
            format!("{}.{}", self.0.side, index + 1)
        }
    }

    pub fn save(&self, settings: &mut Settings) {
        let panes = self.panes();
        for (i, pane) in panes.iter().enumerate() {
            pane.save(settings, &self.prefix(i));
        }
        let side = self.0.side;
        settings.set(&format!("{side}.reiter"), panes.len().to_string());
        let active = self.0.notebook.current_page().unwrap_or(0);
        settings.set(&format!("{side}.aktiv"), active.to_string());
    }

    /// Switch workspace: close all tabs and open the ones from the settings.
    pub fn replace_all(&self, settings: &Settings, fallback: PathBuf) {
        let old: Vec<Pane> = self.0.panes.borrow().clone();
        // new tabs first, so the column is never without a tab
        let nb = &self.0.notebook;
        let before = nb.n_pages();
        self.restore(settings, fallback);
        for _ in 0..before {
            nb.remove_page(Some(0));
        }
        self.0.panes.borrow_mut().retain(|p| !old.iter().any(|o| o.same(p)));
        for p in old {
            p.shutdown();
        }
        let active = settings
            .get(&format!("{}.aktiv", self.0.side))
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0)
            .min(nb.n_pages().saturating_sub(1));
        nb.set_current_page(Some(active));
        self.update_bar();
    }

    pub fn restore(&self, settings: &Settings, fallback: PathBuf) {
        let side = self.0.side;
        let count = settings
            .get(&format!("{side}.reiter"))
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, 30);
        for i in 0..count {
            let pane = self.add_tab(false);
            pane.restore(settings, &self.prefix(i), fallback.clone());
        }
        let active = settings
            .get(&format!("{side}.aktiv"))
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0)
            .min(count as u32 - 1);
        self.0.notebook.set_current_page(Some(active));
    }
}

/// Selectable tab colors (name in the settings, display text).
const COLORS: [(&str, &str); 8] = [
    ("keine", "No color"),
    ("rot", "Red"),
    ("orange", "Orange"),
    ("gelb", "Yellow"),
    ("gruen", "Green"),
    ("blau", "Blue"),
    ("lila", "Purple"),
    ("grau", "Gray"),
];

pub fn tab_title(location: &Location) -> (String, &'static str) {
    match location {
        Location::Dir(p) => {
            let name = p
                .file_name()
                .map(|n| crate::platform::pretty_component(&n.to_string_lossy()))
                .unwrap_or_else(|| p.display().to_string());
            let icon = match crate::platform::gvfs_root(p) {
                Some((_, _, true)) => "package-x-generic-symbolic",
                Some(_) => "folder-remote-symbolic",
                // a page symbol rather than a folder: the tab stands for a view, not a folder icon
                None => "view-paged-symbolic",
            };
            (name, icon)
        }
        Location::Collection(name) => (name.clone(), "folder-saved-search-symbolic"),
        Location::Trash => (tr("Trash").into(), "user-trash-symbolic"),
    }
}
