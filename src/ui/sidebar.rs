//! Sidebar: favorites, collections, places, drives, recently visited folders.
//!
//! Collections: a heading of their own; below each collection only how many folders
//! and files it holds. Clicking either = combined view. Managed via right-click.

use crate::i18n::{tr, trf};
use crate::kern::collections::Collections;
use crate::kern::settings::Recent;
use crate::platform::{self, Place};
use crate::ui::dialogs::ask_text;
use gtk::{glib, pango, prelude::*};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// Which sections the sidebar shows (Settings → Window layout → Sidebar).
#[derive(Clone)]
pub struct SidebarOptions {
    pub favorites: bool,
    pub collections: bool,
    pub places: bool,
    pub trash: bool,
    pub drives: bool,
    pub servers: bool,
    pub recent: bool,
    pub recent_count: usize,
}

impl Default for SidebarOptions {
    fn default() -> Self {
        SidebarOptions { favorites: true, collections: true, places: true, trash: true, drives: true, servers: true, recent: true, recent_count: 12 }
    }
}

/// What the sidebar can trigger in the main window.
pub struct SidebarActions {
    pub open: Rc<dyn Fn(PathBuf)>,
    pub open_collection: Rc<dyn Fn(String)>,
    pub open_trash: Rc<dyn Fn()>,
    pub open_settings: Rc<dyn Fn()>,
    pub connect_server: Rc<dyn Fn()>,
    /// A server of the “Servers” section: connect if needed and open it.
    pub open_server: Rc<dyn Fn(String)>,
    /// Favorite removed: update the stars in the address bars
    pub favorites_changed: Rc<dyn Fn()>,
    /// Folder of the active column (None if a collection is open there).
    pub current_dir: Rc<dyn Fn() -> Option<PathBuf>>,
    pub say: Rc<dyn Fn(String)>,
    /// Collections changed; on rename (old, new).
    pub collections_changed: Rc<dyn Fn(Option<(String, String)>)>,
}

#[derive(Clone, PartialEq, Eq)]
enum Target {
    /// Heading of a section (its id): a click collapses/expands it
    Section(String),
    /// “Connect to server …”
    Connect,
    None,
    Dir(PathBuf),
    Collection(String),
    NewCollection,
    /// A server (its address): connect and open
    Server(String),
    Trash,
}

type MenuEntries = Vec<(&'static str, Rc<dyn Fn()>)>;

#[derive(Clone)]
pub struct Sidebar(Rc<Inner>);

struct Inner {
    /// Switch “Places | Folders” above the list or the folder tree.
    outer: gtk::Box,
    places_btn: gtk::ToggleButton,
    tree_btn: gtk::ToggleButton,
    stack: gtk::Stack,
    tree: crate::ui::tree::FolderTree,
    root: gtk::ScrolledWindow,
    list: gtk::ListBox,
    /// Target per row, same order as the rows.
    targets: RefCell<Vec<Target>>,
    rows: RefCell<Vec<gtk::ListBoxRow>>,
    /// Location of the active column – the matching row is highlighted (as in Finder).
    marked: RefCell<Target>,
    recent: Rc<RefCell<Recent>>,
    collections: Rc<RefCell<Collections>>,
    actions: SidebarActions,
    mounts: RefCell<Option<platform::MountWatch>>,
    options: RefCell<SidebarOptions>,
    /// Collapsed sections by id (saved in `~/.config/yotun-files/seitenleiste-zu`)
    collapsed: RefCell<Vec<String>>,
    /// Index of the first row of “Recently visited” (it is the last section): a folder change
    /// renews only these rows instead of the whole sidebar.
    recent_from: std::cell::Cell<usize>,
    /// The folders shown there – unchanged means nothing to do.
    recent_shown: RefCell<Vec<PathBuf>>,
    /// A renewal of “Recently visited” is already scheduled.
    recent_pending: std::cell::Cell<bool>,
}

impl Sidebar {
    pub fn new(
        recent: Rc<RefCell<Recent>>,
        collections: Rc<RefCell<Collections>>,
        actions: SidebarActions,
    ) -> Sidebar {
        let list = gtk::ListBox::new();
        list.add_css_class("navigation-sidebar");
        list.set_selection_mode(gtk::SelectionMode::None);
        let root = gtk::ScrolledWindow::builder()
            .child(&list)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(190)
            .build();
        root.add_css_class("seitenleiste");
        root.set_vexpand(true);

        let tree = crate::ui::tree::FolderTree::new(actions.open.clone());
        let stack = gtk::Stack::new();
        stack.add_named(&root, Some("orte"));
        stack.add_named(&tree.widget(), Some("ordner"));
        // Places | folder tree: rarely switched, so a small icon switch at the bottom next to the
        // settings instead of a row at the top (the sidebar starts directly with the favorites)
        // own pair of icons with the same outer size (the theme's list and tree icons differ a lot
        // in how much of their area they fill)
        let places_btn = gtk::ToggleButton::builder().icon_name("yotun-orte-symbolic").active(true).tooltip_text(tr("Places")).build();
        let tree_icon = "yotun-baum-symbolic";
        let tree_btn = gtk::ToggleButton::builder().icon_name(tree_icon).tooltip_text(tr("Folder tree (F9)")).build();
        tree_btn.set_group(Some(&places_btn));
        let switch = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        switch.add_css_class("linked");
        switch.add_css_class("leistenwahl");
        switch.set_valign(gtk::Align::Center);
        switch.append(&places_btn);
        switch.append(&tree_btn);
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        outer.add_css_class("seitenleiste");
        outer.append(&stack);
        // bottom left: settings
        // settings: only the gear, the word is in the tooltip
        let gear = gtk::Button::builder().icon_name("emblem-system-symbolic").tooltip_text(tr("Settings (Ctrl+,)")).build();
        gear.add_css_class("flat");
        gear.add_css_class("zahnrad");
        let open_settings = actions.open_settings.clone();
        gear.connect_clicked(move |_| open_settings());
        gear.set_halign(gtk::Align::Start);
        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bottom.add_css_class("leistenfuss");
        bottom.append(&gear);
        bottom.append(&spacer);
        bottom.append(&switch);
        outer.append(&bottom);
        let st = stack.clone();
        places_btn.connect_toggled(move |b| {
            if b.is_active() {
                st.set_visible_child_name("orte");
            }
        });

        let sidebar = Sidebar(Rc::new(Inner {
            outer,
            places_btn: places_btn.clone(),
            tree_btn: tree_btn.clone(),
            stack,
            tree,
            root,
            list,
            targets: RefCell::new(Vec::new()),
            rows: RefCell::new(Vec::new()),
            recent_from: std::cell::Cell::new(0),
            recent_shown: RefCell::new(Vec::new()),
            recent_pending: std::cell::Cell::new(false),
            marked: RefCell::new(Target::None),
            recent,
            collections,
            actions,
            mounts: RefCell::new(None),
            options: RefCell::new(SidebarOptions::default()),
            collapsed: RefCell::new(
                std::fs::read_to_string(platform::config_dir().join("seitenleiste-zu"))
                    .map(|t| t.lines().map(String::from).collect())
                    .unwrap_or_default(),
            ),
        }));

        let w = Rc::downgrade(&sidebar.0);
        tree_btn.connect_toggled(move |b| {
            if let (true, Some(inner)) = (b.is_active(), w.upgrade()) {
                inner.stack.set_visible_child_name("ordner");
                Sidebar(inner).apply_mark();
            }
        });
        let w = Rc::downgrade(&sidebar.0);
        sidebar.0.list.connect_row_activated(move |_, row| {
            let Some(inner) = w.upgrade() else { return };
            let target = inner.targets.borrow().get(row.index() as usize).cloned();
            // Opening rebuilds the sidebar (“Recently visited”) – so only after the click.
            glib::idle_add_local_once(move || {
                let sidebar = Sidebar(inner);
                match target {
                    Some(Target::Dir(path)) => (sidebar.0.actions.open)(path),
                    Some(Target::Collection(name)) => (sidebar.0.actions.open_collection)(name),
                    Some(Target::NewCollection) => sidebar.new_collection(),
                    Some(Target::Trash) => (sidebar.0.actions.open_trash)(),
                    Some(Target::Section(name)) => sidebar.toggle_section(&name),
                    Some(Target::Connect) => (sidebar.0.actions.connect_server)(),
                    Some(Target::Server(uri)) => (sidebar.0.actions.open_server)(uri),
                    _ => {}
                }
            });
        });

        let w = Rc::downgrade(&sidebar.0);
        let watch = platform::watch_mounts(move || {
            if let Some(inner) = w.upgrade() {
                Sidebar(inner).refresh();
            }
        });
        *sidebar.0.mounts.borrow_mut() = Some(watch);

        sidebar.refresh();
        sidebar
    }

    pub fn root(&self) -> gtk::Box {
        self.0.outer.clone()
    }

    pub fn set_options(&self, options: SidebarOptions) {
        *self.0.options.borrow_mut() = options;
        self.refresh();
    }

    pub fn tree_visible(&self) -> bool {
        self.0.stack.visible_child_name().as_deref() == Some("ordner")
    }

    /// Switch between places and the folder tree.
    pub fn show_tree(&self, on: bool) {
        if on {
            self.0.tree_btn.set_active(true);
        } else {
            self.0.places_btn.set_active(true);
        }
    }


    pub fn refresh(&self) {
        let s = &self.0;
        while let Some(child) = s.list.first_child() {
            s.list.remove(&child);
        }
        s.targets.borrow_mut().clear();
        s.rows.borrow_mut().clear();

        let opt = s.options.borrow().clone();
        let favorites = if opt.favorites { platform::bookmarks() } else { Vec::new() };
        let favorites = if opt.favorites && self.section("Favoriten", tr("Favorites")) { favorites } else { Vec::new() };
        if opt.favorites && favorites.is_empty() && !self.is_collapsed("Favoriten") {
            self.hint(tr("Add folders with Ctrl+D"));
        }
        for place in &favorites {
            let row = self.row(place, Target::Dir(place.path.clone()), false);
            let (sb, path, name) = (self.clone(), place.path.clone(), place.name.clone());
            self.context_menu(
                &row,
                vec![(tr("Remove from favorites"), Rc::new(move || {
                    match platform::remove_bookmark(&path) {
                        Ok(()) => sb.say(trf("“{name}” removed from favorites.", &[("name", &name)])),
                        Err(e) => sb.say(trf("Removing failed: {error}", &[("error", &e)])),
                    }
                    let changed = sb.0.actions.favorites_changed.clone();
                    glib::idle_add_local_once(move || changed());
                }))],
            );
        }

        if opt.collections {
            self.collections_section();
        }

        let places_open = (opt.places || opt.trash) && self.section("Orte", tr("Places"));
        if opt.places && places_open {
            for place in &platform::places() {
                self.row(place, Target::Dir(place.path.clone()), false);
            }
        }
        if opt.trash && places_open {
            let trash = Place { name: tr("Trash").into(), path: PathBuf::new(), icon: "user-trash-symbolic" };
            self.row(&trash, Target::Trash, false);
        }

        // YOTUN_FILES_DEMO: screenshots show no drives of the machine they are taken on (servers come
        // from the home folder used for them)
        let demo = std::env::var_os("YOTUN_FILES_DEMO").is_some();
        // servers come from the (demo) home's ~/.ssh/config and the saved list – no real machine
        let servers = if opt.servers { self.servers() } else { Vec::new() };
        // connected servers show in “Servers”, not a second time under “Drives”
        let server_paths: Vec<PathBuf> = servers.iter().filter_map(|s| platform::server_mount_path(&s.uri)).collect();
        let mounts: Vec<Place> = if opt.drives && !demo {
            platform::mounts().into_iter().filter(|m| !server_paths.contains(&m.path)).collect()
        } else {
            Vec::new()
        };
        let drives_open = opt.drives && self.section("Laufwerke", tr("Drives"));
        if drives_open {
            for place in &mounts {
                let row = self.row(place, Target::Dir(place.path.clone()), false);
                // eject button on the right of the row
                if let Some(cell) = row.child().and_downcast::<gtk::Box>() {
                    let eject = gtk::Button::from_icon_name("media-eject-symbolic");
                    eject.add_css_class("flat");
                    eject.add_css_class("auswerfen");
                    eject.set_tooltip_text(Some(tr("Eject or disconnect")));
                    eject.set_hexpand(true);
                    eject.set_halign(gtk::Align::End);
                    let (sb, path, name) = (self.clone(), place.path.clone(), place.name.clone());
                    eject.connect_clicked(move |_| {
                        let Some(window) = sb.window() else { return };
                        let sb2 = sb.clone();
                        let name = name.clone();
                        platform::eject(&path, &window, move |result| {
                            match result {
                                Ok(()) => sb2.say(trf("“{name}” can be removed now.", &[("name", &name)])),
                                Err(e) => sb2.say(trf("Eject failed: {error}", &[("error", &e)])),
                            }
                            sb2.refresh_later();
                        });
                    });
                    cell.append(&eject);
                }
            }
        }

        if opt.servers {
            self.servers_section(&servers);
        } else if drives_open {
            let connect = Place { name: tr("Connect to server …").into(), path: PathBuf::new(), icon: "list-add-symbolic" };
            let row = self.row(&connect, Target::Connect, false);
            row.add_css_class("neu");
            row.set_tooltip_text(Some(tr("smb://, sftp://, ftp://, dav:// (Ctrl+K)")));
        }

        self.recent_section();
        self.apply_mark();
    }

    /// “Recently visited” – always the last section, so it can be renewed on its own.
    fn recent_section(&self) {
        let s = &self.0;
        let opt = s.options.borrow().clone();
        s.recent_from.set(s.rows.borrow().len());
        let recent: Vec<PathBuf> = if opt.recent {
            s.recent.borrow().items().iter().take(opt.recent_count).cloned().collect()
        } else {
            Vec::new()
        };
        *s.recent_shown.borrow_mut() = recent.clone();
        if !recent.is_empty() && self.section("Zuletzt besucht", tr("Recently visited")) {
            for path in recent {
                let place = Place { name: dir_name(&path), path: path.clone(), icon: "document-open-recent-symbolic" };
                self.row(&place, Target::Dir(path), false);
            }
        }
    }

    /// After a folder change: renew only “Recently visited”, a moment later and once for several
    /// quick changes – the file list does not wait for the sidebar.
    pub fn refresh_recent_later(&self) {
        let s = &self.0;
        if s.recent_pending.replace(true) {
            return;
        }
        let sb = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
            sb.0.recent_pending.set(false);
            sb.refresh_recent();
        });
    }

    fn refresh_recent(&self) {
        let s = &self.0;
        let opt = s.options.borrow().clone();
        let now: Vec<PathBuf> = if opt.recent {
            s.recent.borrow().items().iter().take(opt.recent_count).cloned().collect()
        } else {
            Vec::new()
        };
        if *s.recent_shown.borrow() == now {
            return;
        }
        let from = s.recent_from.get().min(s.rows.borrow().len());
        let old: Vec<gtk::ListBoxRow> = s.rows.borrow_mut().drain(from..).collect();
        s.targets.borrow_mut().truncate(from);
        for row in old {
            s.list.remove(&row);
        }
        self.recent_section();
        self.apply_mark();
    }

    fn servers(&self) -> Vec<crate::kern::servers::Server> {
        let ssh = std::fs::read_to_string(glib::home_dir().join(".ssh/config")).unwrap_or_default();
        crate::kern::servers::Servers::load(platform::config_dir().join("server")).list(&ssh)
    }

    /// “Servers”: saved ones and the short names from ~/.ssh/config. A click connects and opens;
    /// connected ones get a disconnect button. Right-click: remove (saved) or hide (ssh).
    fn servers_section(&self, servers: &[crate::kern::servers::Server]) {
        let open = self.section("Server", tr("Servers"));
        if let Some(head) = self.0.rows.borrow().last().cloned() {
            let hidden = crate::kern::servers::Servers::load(platform::config_dir().join("server")).hidden.len();
            if hidden > 0 {
                let sb = self.clone();
                self.context_menu(
                    &head,
                    vec![(tr("Show hidden servers again"), Rc::new(move || {
                        let mut s = crate::kern::servers::Servers::load(platform::config_dir().join("server"));
                        s.hidden.clear();
                        let _ = s.save();
                        sb.refresh();
                    }))],
                );
            }
        }
        if !open {
            return;
        }
        for server in servers {
            let connected = platform::server_mount_path(&server.uri);
            let place = Place {
                name: server.name.clone(),
                path: PathBuf::new(),
                icon: if connected.is_some() { "folder-remote-symbolic" } else { "network-server-symbolic" },
            };
            let row = self.row(&place, Target::Server(server.uri.clone()), false);
            row.set_tooltip_text(Some(&if connected.is_some() {
                trf("{uri} · connected", &[("uri", &server.uri)])
            } else {
                trf("{uri} · click to connect", &[("uri", &server.uri)])
            }));
            if connected.is_some() {
                row.add_css_class("verbunden");
                if let Some(cell) = row.child().and_downcast::<gtk::Box>() {
                    let off = gtk::Button::from_icon_name("media-eject-symbolic");
                    off.add_css_class("flat");
                    off.add_css_class("auswerfen");
                    off.set_tooltip_text(Some(tr("Disconnect")));
                    off.set_hexpand(true);
                    off.set_halign(gtk::Align::End);
                    let (sb, uri) = (self.clone(), server.uri.clone());
                    off.connect_clicked(move |_| sb.disconnect(&uri));
                    cell.append(&off);
                }
            }
            let mut menu: MenuEntries = Vec::new();
            if connected.is_some() {
                let (sb, uri) = (self.clone(), server.uri.clone());
                menu.push((tr("Disconnect"), Rc::new(move || sb.disconnect(&uri))));
            }
            let (sb, uri, name, from_ssh) = (self.clone(), server.uri.clone(), server.name.clone(), server.from_ssh);
            menu.push((
                if from_ssh { tr("Hide (stays in ~/.ssh/config)") } else { tr("Remove from the list") },
                Rc::new(move || {
                    let mut s = crate::kern::servers::Servers::load(platform::config_dir().join("server"));
                    if from_ssh {
                        s.hide(&name);
                    } else {
                        s.remove(&uri);
                    }
                    let _ = s.save();
                    sb.refresh();
                }),
            ));
            self.context_menu(&row, menu);
        }
        let connect = Place { name: tr("Connect to server …").into(), path: PathBuf::new(), icon: "list-add-symbolic" };
        let row = self.row(&connect, Target::Connect, false);
        row.add_css_class("neu");
        row.set_tooltip_text(Some(tr("smb://, sftp://, ftp://, dav:// (Ctrl+K) – the server is added to this list")));
    }

    fn disconnect(&self, uri: &str) {
        let (sb, shown) = (self.clone(), crate::kern::servers::name_for(uri));
        platform::disconnect_server(uri, move |result| {
            match result {
                Ok(()) => sb.say(trf("“{name}” disconnected.", &[("name", &shown)])),
                Err(e) => sb.say(trf("Disconnecting failed: {error}", &[("error", &e)])),
            }
            sb.refresh_later();
        });
    }

    /// Highlights the row matching the location of the active column (the first one if several match).
    pub fn mark(&self, location: &crate::ui::pane::Location) {
        let target = match location {
            crate::ui::pane::Location::Dir(p) => Target::Dir(p.clone()),
            crate::ui::pane::Location::Collection(n) => Target::Collection(n.clone()),
            crate::ui::pane::Location::Trash => Target::Trash,
        };
        *self.0.marked.borrow_mut() = target;
        self.apply_mark();
    }

    fn apply_mark(&self) {
        let s = &self.0;
        let marked = s.marked.borrow().clone();
        if let (Target::Dir(path), true) = (&marked, self.tree_visible()) {
            s.tree.reveal(path);
        }
        let mut done = false;
        for (row, target) in s.rows.borrow().iter().zip(s.targets.borrow().iter()) {
            if !done && *target == marked && marked != Target::None {
                row.add_css_class("aktuell");
                done = true;
            } else {
                row.remove_css_class("aktuell");
            }
        }
    }

    fn collections_section(&self) {
        if !self.section("Sammlungen", tr("Collections")) {
            return;
        }
        let items = self.0.collections.borrow().items.clone();
        for collection in items {
            let name = collection.name.clone();
            let head = Place { name: name.clone(), path: PathBuf::new(), icon: "folder-saved-search-symbolic" };
            let row = self.row(&head, Target::Collection(name.clone()), false);
            row.add_css_class("sammlung");

            // the members are not listed: beneath the name, smaller and muted, only how many
            // folders and files it holds
            let files = collection.folders.iter().filter(|f| f.is_file()).count();
            let folders = collection.folders.len() - files;
            if let Some(cell) = row.child().and_downcast::<gtk::Box>() {
                if let Some(label) = cell.last_child() {
                    cell.remove(&label);
                    let texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
                    texts.set_valign(gtk::Align::Center);
                    texts.append(&label);
                    let count = gtk::Label::builder()
                        .label(member_count(folders, files).as_str())
                        .xalign(0.0)
                        .ellipsize(pango::EllipsizeMode::End)
                        .build();
                    count.add_css_class("anzahl");
                    texts.append(&count);
                    cell.append(&texts);
                }
                // × on the right, visible on hover: delete (asks first)
                let remove = gtk::Button::from_icon_name("window-close-symbolic");
                remove.add_css_class("flat");
                remove.add_css_class("entfernen");
                remove.set_tooltip_text(Some(tr("Delete collection …")));
                remove.set_hexpand(true);
                remove.set_halign(gtk::Align::End);
                remove.set_valign(gtk::Align::Center);
                let (sb, n) = (self.clone(), name.clone());
                remove.connect_clicked(move |_| sb.delete_collection(&n));
                // only there while the pointer is on the row – otherwise it would take the name's room
                remove.set_visible(false);
                let hover = gtk::EventControllerMotion::new();
                let (shown, hidden) = (remove.clone(), remove.clone());
                hover.connect_enter(move |_, _, _| shown.set_visible(true));
                hover.connect_leave(move |_| hidden.set_visible(false));
                row.add_controller(hover);
                cell.append(&remove);
            }
            let target = collection.target_dir();
            let mut tip = vec![tr("Click: all files of this collection · Right-click: edit").to_string()];
            tip.extend(collection.folders.iter().map(|f| {
                let shown = f.display().to_string();
                if target.as_ref() == Some(f) {
                    trf("{path} (main folder)", &[("path", &shown)])
                } else {
                    shown
                }
            }));
            row.set_tooltip_text(Some(&tip.join("\n")));
            self.context_menu(&row, self.collection_menu(&name));
        }
        let add = Place { name: tr("New collection …").into(), path: PathBuf::new(), icon: "list-add-symbolic" };
        let row = self.row(&add, Target::NewCollection, false);
        row.add_css_class("neu");
        row.set_tooltip_text(Some(tr("Creates a collection and adds the current folder right away")));
    }

    fn collection_menu(&self, name: &str) -> MenuEntries {
        let mut menu: MenuEntries = Vec::new();
        let (sb, n) = (self.clone(), name.to_string());
        menu.push((tr("Add current folder"), Rc::new(move || {
            let Some(dir) = (sb.0.actions.current_dir)() else {
                sb.say(tr("A collection is open in the active column – please open a folder first.").into());
                return;
            };
            let shown = dir.display().to_string();
            sb.change(None, |c| c.add_folder(&n, &dir).map(|_| trf("{folder} now belongs to “{collection}”.", &[("folder", &shown), ("collection", &n)])));
        })));
        let (sb, n) = (self.clone(), name.to_string());
        menu.push((tr("Remove current folder"), Rc::new(move || {
            let Some(dir) = (sb.0.actions.current_dir)() else {
                sb.say(tr("A collection is open in the active column – please open a folder first.").into());
                return;
            };
            let shown = dir_name(&dir);
            let member = sb.0.collections.borrow().get(&n).is_some_and(|c| c.folders.contains(&dir));
            if !member {
                sb.say(trf("{folder} does not belong to “{collection}”.", &[("folder", &shown), ("collection", &n)]));
                return;
            }
            sb.change(None, |c| c.remove_folder(&n, &dir).map(|_| trf("{folder} removed from “{collection}” – the folder itself remains.", &[("folder", &shown), ("collection", &n)])));
        })));
        let (sb, n) = (self.clone(), name.to_string());
        menu.push((tr("Make current folder the main folder"), Rc::new(move || {
            let Some(dir) = (sb.0.actions.current_dir)() else {
                sb.say(tr("A collection is open in the active column – please open a folder first.").into());
                return;
            };
            let shown = dir_name(&dir);
            sb.change(None, |c| c.set_target(&n, &dir).map(|_| trf("New items in “{collection}” now land in {folder}.", &[("collection", &n), ("folder", &shown)])));
        })));
        let (sb, n) = (self.clone(), name.to_string());
        menu.push((tr("Rename …"), Rc::new(move || {
            let Some(window) = sb.window() else { return };
            let (sb2, old) = (sb.clone(), n.clone());
            ask_text(&window, tr("Rename collection"), tr("New name"), &n, false, move |new| {
                let renamed = Some((old.clone(), new.trim().to_string()));
                let old2 = old.clone();
                sb2.change(renamed, move |c| c.rename(&old2, &new).map(|_| trf("The collection is now called “{name}”.", &[("name", &new.trim())])));
            });
        })));
        let (sb, n) = (self.clone(), name.to_string());
        menu.push((tr("Delete collection …"), Rc::new(move || sb.delete_collection(&n))));
        menu
    }

    /// Asks first; only the collection disappears, never its folders and files.
    fn delete_collection(&self, name: &str) {
        let Some(window) = self.window() else { return };
        let (sb, n) = (self.clone(), name.to_string());
        crate::ui::dialogs::confirm(
            &window,
            tr("Delete collection"),
            &trf("Delete collection “{name}”? Only the collection disappears – its folders and files stay where they are.", &[("name", &name)]),
            tr("Delete"),
            move || {
                sb.change(None, |c| {
                    c.remove(&n);
                    Ok(trf("Collection “{name}” deleted – the folders and files remain untouched.", &[("name", &n)]))
                });
            },
        );
    }

    fn new_collection(&self) {
        let Some(window) = self.window() else { return };
        let sb = self.clone();
        ask_text(&window, tr("New collection"), tr("Collection name"), "", false, move |name| {
            let current = (sb.0.actions.current_dir)();
            let name = name.trim().to_string();
            let n = name.clone();
            sb.change(None, move |c| {
                c.create(&n)?;
                match current {
                    Some(dir) => {
                        c.add_folder(&n, &dir)?;
                        Ok(trf("Collection “{name}” created, with {folder}.", &[("name", &n), ("folder", &dir.display())]))
                    }
                    None => Ok(trf("Collection “{name}” created.", &[("name", &n)])),
                }
            });
            let created = sb.0.collections.borrow().get(&name).is_some();
            if created {
                (sb.0.actions.open_collection)(name);
            }
        });
    }

    /// Change, save, report, then update the columns and the sidebar.
    fn change(
        &self,
        renamed: Option<(String, String)>,
        f: impl FnOnce(&mut Collections) -> Result<String, String>,
    ) {
        let result = {
            let mut c = self.0.collections.borrow_mut();
            f(&mut c).and_then(|msg| c.save().map(|_| msg).map_err(|e| trf("Not saved: {error}", &[("error", &e)])))
        };
        match result {
            Ok(msg) => {
                self.say(msg);
                (self.0.actions.collections_changed)(renamed);
                self.refresh_later();
            }
            Err(e) => self.say(e),
        }
    }

    fn say(&self, text: String) {
        (self.0.actions.say)(text);
    }

    /// Rebuild only after the click – the clicked row is still in use.
    fn refresh_later(&self) {
        let sb = self.clone();
        glib::idle_add_local_once(move || sb.refresh());
    }

    fn window(&self) -> Option<gtk::Window> {
        self.0.root.root().and_downcast::<gtk::Window>()
    }

    /// Heading with an arrow; a click collapses or expands the section.
    /// `id` is stored in the collapsed list (kept stable across languages), `title` is shown.
    /// Returns whether the section is open (then its rows follow).
    fn section(&self, id: &str, title: &str) -> bool {
        let open = !self.is_collapsed(id);
        let cell = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let label = gtk::Label::builder().label(title).xalign(0.0).hexpand(true).build();
        label.add_css_class("ueberschrift");
        cell.append(&label);
        let arrow = gtk::Image::from_icon_name(if open { "pan-down-symbolic" } else { "pan-end-symbolic" });
        arrow.add_css_class("klappe");
        cell.append(&arrow);
        let row = gtk::ListBoxRow::builder().child(&cell).selectable(false).build();
        row.add_css_class("abschnittskopf");
        if !open {
            row.add_css_class("zu"); // collapsed: arrow always visible
        }
        row.set_tooltip_text(Some(if open { tr("Collapse") } else { tr("Expand") }));
        self.0.list.append(&row);
        self.0.targets.borrow_mut().push(Target::Section(id.to_string()));
        self.0.rows.borrow_mut().push(row);
        open
    }

    fn is_collapsed(&self, id: &str) -> bool {
        self.0.collapsed.borrow().iter().any(|c| c == id)
    }

    fn toggle_section(&self, id: &str) {
        {
            let mut c = self.0.collapsed.borrow_mut();
            if c.iter().any(|x| x == id) {
                c.retain(|x| x != id);
            } else {
                c.push(id.to_string());
            }
            let _ = std::fs::create_dir_all(platform::config_dir());
            let _ = std::fs::write(platform::config_dir().join("seitenleiste-zu"), c.join("\n"));
        }
        self.refresh();
    }

    fn hint(&self, text: &str) {
        let label = gtk::Label::builder().label(text).xalign(0.0).build();
        label.add_css_class("hinweis");
        self.append_static(&label);
    }

    fn append_static(&self, child: &impl IsA<gtk::Widget>) {
        let row = gtk::ListBoxRow::builder().child(child).activatable(false).selectable(false).build();
        self.0.list.append(&row);
        self.0.targets.borrow_mut().push(Target::None);
        self.0.rows.borrow_mut().push(row);
    }

    fn row(&self, place: &Place, target: Target, indented: bool) -> gtk::ListBoxRow {
        let cell = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if indented {
            cell.set_margin_start(18);
        }
        cell.append(&gtk::Image::from_icon_name(place.icon));
        cell.append(
            &gtk::Label::builder()
                .label(place.name.as_str())
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .build(),
        );
        let row = gtk::ListBoxRow::builder().child(&cell).build();
        if !place.path.as_os_str().is_empty() {
            row.set_tooltip_text(Some(&place.path.to_string_lossy()));
        }
        self.0.list.append(&row);
        self.0.targets.borrow_mut().push(target);
        self.0.rows.borrow_mut().push(row.clone());
        row
    }

    /// Context menu on a row.
    fn context_menu(&self, row: &gtk::ListBoxRow, entries: MenuEntries) {
        let click = gtk::GestureClick::builder().button(3).build();
        let anchor = row.clone();
        let entries = Rc::new(entries);
        click.connect_pressed(move |_, _, _, _| {
            let popover = gtk::Popover::new();
            popover.add_css_class("menu");
            let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
            for (label, action) in entries.iter() {
                let button = gtk::Button::with_label(label);
                button.add_css_class("flat");
                if let Some(l) = button.child().and_downcast::<gtk::Label>() {
                    l.set_xalign(0.0);
                }
                let (p, action) = (popover.clone(), action.clone());
                button.connect_clicked(move |_| {
                    p.popdown();
                    action();
                });
                column.append(&button);
            }
            popover.set_child(Some(&column));
            popover.set_parent(&anchor);
            popover.connect_closed(|p| {
                let p = p.clone();
                glib::idle_add_local_once(move || p.unparent());
            });
            popover.popup();
        });
        row.add_controller(click);
    }
}

/// “3 folders, 2 files” – only the parts that occur; nothing at all: “Empty”.
fn member_count(folders: usize, files: usize) -> String {
    let mut parts = Vec::new();
    if folders > 0 {
        parts.push(if folders == 1 { tr("1 folder").to_string() } else { trf("{n} folders", &[("n", &folders)]) });
    }
    if files > 0 {
        parts.push(if files == 1 { tr("1 file").to_string() } else { trf("{n} files", &[("n", &files)]) });
    }
    if parts.is_empty() {
        return tr("Empty").to_string();
    }
    parts.join(", ")
}

fn dir_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| platform::pretty_component(&n.to_string_lossy()))
        .unwrap_or_else(|| path.display().to_string())
}
