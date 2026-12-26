//! One column of the multi-column window. Each column has its own view, sorting and filter,
//! and remembers them separately .

use crate::i18n::{tr, trf};
use crate::kern::collections::Collections;
use crate::kern::entry::{self, Entry};
use crate::kern::settings::Settings;
use crate::kern::{format, sort};
use crate::platform;
use crate::ui::icon_button;
use crate::ui::preview::Preview;
use crate::ui::thumbs::Thumbs;
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::cell::{Cell, Ref, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

pub struct Item {
    pub entry: Entry,
    pub content_type: String,
    /// For folders: the size has been computed (it is then in `entry.size`).
    pub sized: bool,
    /// Precomputed in the background so sorting large folders does not stall.
    pub sort_key: sort::NaturalKey,
    /// In the trash: where the file was before.
    pub origin: Option<PathBuf>,
    /// In a Git project: state of the file (for folders: what is inside).
    pub git: Option<crate::kern::git::State>,
    /// In a collection's combined view: the folder the entry really lies in (“~/…”), shown as a
    /// second line under the name.
    pub place: Option<String>,
}

thread_local! {
    /// Debug timing: when the last navigation started (YOTUN_FILES_DEBUG).
    static NAV_START: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Nothing visible changed (then the row can stay as it is).
fn same_item(a: &Item, b: &Item) -> bool {
    let (x, y) = (&a.entry, &b.entry);
    x.name == y.name
        && x.is_dir == y.is_dir
        && x.is_link == y.is_link
        && x.size == y.size
        && x.modified == y.modified
        && x.hidden == y.hidden
        && x.mode == y.mode
        && a.content_type == b.content_type
        && a.git == b.git
        && a.origin == b.origin
        && a.place == b.place
        && a.sized == b.sized
}

/// A path for display: the home folder as “~”.
pub fn tilde(path: &Path) -> String {
    let home = glib::home_dir();
    match path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

pub fn item_of(obj: &glib::Object) -> Ref<'_, Item> {
    obj.downcast_ref::<glib::BoxedAnyObject>()
        .expect("list item")
        .borrow::<Item>()
}

/// Zoom levels: icon size in the icon view and in the list.
const ZOOM_GRID: [i32; 6] = [32, 48, 64, 96, 128, 192];
const ZOOM_LIST: [i32; 6] = [16, 16, 16, 24, 32, 48];
const ZOOM_DEFAULT: usize = 2;

/// Columns in the order of the sort selection.
const SORT_KEYS: [&str; 4] = ["name", "groesse", "geaendert", "art"];

/// What a column shows: a folder or the combined view of a collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Location {
    Dir(PathBuf),
    Collection(String),
    /// Trash of the home folder: view, restore, delete permanently.
    Trash,
}

#[derive(Clone)]
pub struct Pane(Rc<State>);

pub struct State {
    root: gtk::Box,
    location: RefCell<Location>,
    back: RefCell<Vec<Location>>,
    /// Forward (after “Back”); every new navigation clears it.
    forward: RefCell<Vec<Location>>,
    btn_back: gtk::Button,
    btn_forward: gtk::Button,
    btn_up: gtk::Button,
    collections: Rc<RefCell<Collections>>,
    /// Column “Location”, only visible in the combined view of a collection (and in the trash).
    place_col: gtk::ColumnViewColumn,
    store: gio::ListStore,
    filtered: gtk::FilterListModel,
    sorted: gtk::SortListModel,
    filter: gtk::CustomFilter,
    filter_text: Rc<RefCell<String>>,
    show_hidden: Rc<Cell<bool>>,
    selection: gtk::MultiSelection,
    /// Tree view: the same entries, folders expandable (children filtered and sorted as above)
    tree: gtk::TreeListModel,
    tree_on: Rc<Cell<bool>>,
    /// Folders to expand again after reloading
    tree_wanted: Rc<RefCell<HashSet<PathBuf>>>,
    /// Git state of the location (read on reload) – also used for expanded subfolders
    tree_repos: Rc<RefCell<std::sync::Arc<Vec<crate::kern::git::Repo>>>>,
    last_filled: RefCell<Option<Location>>,
    btn_tree: gtk::ToggleButton,
    column_view: gtk::ColumnView,
    columns: Vec<gtk::ColumnViewColumn>,
    grid: gtk::GridView,
    stack: gtk::Stack,
    /// “This folder is empty” over the list
    empty_hint: gtk::Label,
    /// The folder could not be read (the hint then says so instead of “empty”).
    no_access: Cell<bool>,
    path_entry: gtk::Entry,
    /// Path bar: one button per folder (“knoepfe”) or an entry field (“eingabe”).
    path_stack: gtk::Stack,
    /// Scroll area around the path buttons (its width decides what is shown)
    crumbs_scroll: gtk::ScrolledWindow,
    /// Path segments (separator + button, the first without separator) with their widths
    crumb_segs: RefCell<Vec<CrumbSeg>>,
    /// “…” segment after the first one: stands for the folders left out in the middle
    crumb_more: RefCell<Option<CrumbSeg>>,
    crumbs: gtk::Box,
    filter_entry: gtk::SearchEntry,
    /// Funnel button and the revealer around the filter field
    filter_btn: gtk::ToggleButton,
    filter_box: gtk::Revealer,
    sort_drop: gtk::DropDown,
    sort_desc: gtk::ToggleButton,
    btn_grid: gtk::ToggleButton,
    btn_list: gtk::ToggleButton,
    btn_hidden: gtk::ToggleButton,
    status: gtk::Label,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    ticket: Cell<u64>,
    reload_pending: Cell<bool>,
    syncing: Cell<bool>,
    on_focus: RefCell<Option<Rc<dyn Fn()>>>,
    on_navigated: RefCell<Option<Rc<dyn Fn(PathBuf)>>>,
    /// Selection has settled (debounced) – for the preview column and quick look.
    on_current: RefCell<Option<Rc<dyn Fn()>>>,
    /// Selection changed (for the arrows of the middle bar)
    on_selection: RefCell<Option<Rc<dyn Fn()>>>,
    /// Space pressed.
    on_quicklook: RefCell<Option<Rc<dyn Fn()>>>,
    /// Location changed (folder or collection) – for the tab label.
    on_location: RefCell<Vec<Rc<dyn Fn(&Location)>>>,
    on_new_tab: RefCell<Option<Rc<dyn Fn()>>>,
    on_favorites: RefCell<Option<Rc<dyn Fn()>>>,
    /// Star in the address bar: the folder is a favorite (filled) or not
    star: gtk::Button,
    /// Tab color (“keine”, “rot”, …), also shown at the top of the column.
    color: RefCell<String>,
    on_color: RefCell<Option<Rc<dyn Fn(&str)>>>,
    /// Right-click: (widget, x, y) – the main window builds the menu for the selection.
    on_context: RefCell<Option<Rc<dyn Fn(&gtk::Widget, f64, f64)>>>,
    /// Dropped: (copy?, sources, target folder) – the main window carries it out.
    on_drop: RefCell<Option<Rc<dyn Fn(bool, Vec<PathBuf>, PathBuf)>>>,
    preview: Preview,
    btn_preview: gtk::ToggleButton,
    git_states: RefCell<std::collections::HashMap<PathBuf, crate::kern::git::State>>,
    /// Settings: Git signs, thumbnails (local / on network drives)
    opt_git: Cell<bool>,
    /// What one click opens (setting “klick_oeffnet”); everything else needs a double click
    click_opens: Cell<ClickOpens>,
    /// After deleting: select the entry at this place (see `remember_position`)
    select_pos: Cell<Option<u32>>,
    /// When a single click last opened something: the second click of a habitual double click
    /// must not open what then lies under the pointer in the new folder
    single_opened: Cell<Option<std::time::Instant>>,
    opt_thumbs: Cell<bool>,
    opt_thumbs_remote: Cell<bool>,
    /// “Branch main · 2 modified” – in the status line.
    git_summary: RefCell<Option<String>>,
    /// Zoom level (index into ZOOM_GRID/ZOOM_LIST).
    zoom: Cell<usize>,
    /// Slider for the icon size, on the right of the status line
    zoom_scale: gtk::Scale,
    context_hook: RefCell<Option<ContextHook>>,
    /// Trash: file in the trash → original location.
    origins: RefCell<std::collections::HashMap<PathBuf, PathBuf>>,
    /// Computed folder sizes of this location (discarded when the folder changes).
    dir_sizes: RefCell<std::collections::HashMap<PathBuf, u64>>,
    /// Typing jumps to the file (otherwise: typing filters).
    type_jump: Cell<bool>,
    typed: RefCell<String>,
    typed_at: Cell<Option<std::time::Instant>>,
    size_ticket: std::sync::Arc<std::sync::atomic::AtomicU64>,
    thumbs: Rc<Thumbs>,
    current_pending: Cell<bool>,
}

impl Pane {
    pub fn new(collections: Rc<RefCell<Collections>>) -> Pane {
        // ---- Data: folder contents → filter → sorting → selection ----
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let show_hidden = Rc::new(Cell::new(false));
        let filter_text = Rc::new(RefCell::new(String::new()));
        let filter = {
            let (show_hidden, filter_text) = (show_hidden.clone(), filter_text.clone());
            gtk::CustomFilter::new(move |obj| {
                let item = item_of(obj);
                if item.entry.hidden && !show_hidden.get() {
                    return false;
                }
                let needle = filter_text.borrow();
                let visible = needle.is_empty() || item.entry.name.to_lowercase().contains(needle.as_str());
                visible
            })
        };
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let sorters = gtk::MultiSorter::new();
        sorters.append(gtk::CustomSorter::new(|a, b| {
            // folders always first
            let order = item_of(b).entry.is_dir.cmp(&item_of(a).entry.is_dir);
            order.into()
        }));
        // Filter and sort incrementally: the UI stays usable with very large folders.
        // Because items are presorted in the background, the order is still right immediately.
        filtered.set_incremental(true);
        let filtered_model = filtered.clone();
        let sorted = gtk::SortListModel::new(Some(filtered), Some(sorters.clone()));
        sorted.set_incremental(true);
        let selection = gtk::MultiSelection::new(Some(sorted.clone()));

        // ---- Tree view: folders expand indented; filter and sorting apply on every level ----
        let tree_on = Rc::new(Cell::new(false));
        let tree_wanted: Rc<RefCell<HashSet<PathBuf>>> = Rc::new(RefCell::new(HashSet::new()));
        let tree_repos: Rc<RefCell<std::sync::Arc<Vec<crate::kern::git::Repo>>>> = Rc::default();
        let tree = {
            let (filter, sorters, repos) = (filter.clone(), sorters.clone(), tree_repos.clone());
            gtk::TreeListModel::new(sorted.clone(), true, false, move |obj| {
                let (dir, is_dir) = {
                    let item = item_of(obj);
                    (item.entry.path.clone(), item.entry.is_dir)
                };
                if !is_dir {
                    return None;
                }
                let store = gio::ListStore::new::<glib::BoxedAnyObject>();
                load_children(&store, dir, repos.borrow().clone());
                let filtered = gtk::FilterListModel::new(Some(store), Some(filter.clone()));
                let sorted = gtk::SortListModel::new(Some(filtered), Some(sorters.clone()));
                Some(sorted.upcast())
            })
        };
        {
            // expand remembered folders again as soon as they are back (after reloading)
            let wanted = tree_wanted.clone();
            tree.connect_items_changed(move |tree, pos, _, added| {
                if added == 0 || wanted.borrow().is_empty() {
                    return;
                }
                let (tree, wanted) = (tree.clone(), wanted.clone());
                glib::idle_add_local_once(move || {
                    // from the back, so expanding does not shift the rows still to be checked
                    for i in (pos..pos + added).rev() {
                        let Some(row) = tree.row(i) else { continue };
                        let Some(obj) = row.item() else { continue };
                        let path = item_of(&obj).entry.path.clone();
                        if wanted.borrow_mut().remove(&path) {
                            row.set_expanded(true);
                        }
                    }
                });
            });
        }

        // ---- List view ----
        let column_view = gtk::ColumnView::new(Some(selection.clone()));
        column_view.add_css_class("liste");
        column_view.set_enable_rubberband(true);
        column_view.set_reorderable(true);

        let tree_cells = Some((tree.clone(), tree_on.clone()));
        let name_col = gtk::ColumnViewColumn::new(Some(tr("Name")), Some(icon_label_factory(16, false, tree_cells.clone())));
        name_col.set_expand(true);
        name_col.set_fixed_width(220); // never make the name unreadably narrow; rather scroll horizontally
        name_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let order = item_of(a).sort_key.cmp(&item_of(b).sort_key);
            order.into()
        })));

        let size_col = text_column(tr("Size"), 1.0, 84, |it| {
            if it.entry.is_dir && !it.sized { "—".into() } else { format::size(it.entry.size) }
        });
        size_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let (a, b) = (item_of(a), item_of(b));
            let order = a.entry.size.cmp(&b.entry.size).then_with(|| a.sort_key.cmp(&b.sort_key));
            order.into()
        })));

        let date_col = text_column(tr("Modified"), 0.0, 136, |it| format_date(it.entry.modified));
        date_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let order = item_of(a).entry.modified.cmp(&item_of(b).entry.modified);
            order.into()
        })));

        let kind_col = text_column(tr("Type"), 0.0, 140, |it| {
            gio::content_type_get_description(&it.content_type).to_string()
        });
        kind_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let (a, b) = (item_of(a), item_of(b));
            let order = a.content_type.cmp(&b.content_type).then_with(|| a.sort_key.cmp(&b.sort_key));
            order.into()
        })));

        let place_col = text_column(tr("Location"), 0.0, 150, |it| {
            it.origin
                .as_deref()
                .unwrap_or(&it.entry.path)
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        place_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let (a, b) = (item_of(a), item_of(b));
            let order = a.entry.path.parent().cmp(&b.entry.path.parent())
                .then_with(|| a.sort_key.cmp(&b.sort_key));
            order.into()
        })));
        place_col.set_visible(false);
        place_col.set_resizable(true);

        let columns = vec![name_col, size_col, date_col, kind_col];
        for (col, key) in columns.iter().zip(SORT_KEYS) {
            col.set_id(Some(key));
            col.set_resizable(true);
            column_view.append_column(col);
        }
        column_view.insert_column(1, &place_col);
        place_col.set_id(Some("ort"));

        // extra columns, hidden by default (right-clicking a column header shows them)
        let created_col = text_column(tr("Created"), 0.0, 136, |it| format_date(it.entry.created));
        created_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let order = item_of(a).entry.created.cmp(&item_of(b).entry.created);
            order.into()
        })));
        let rights_col = text_column(tr("Permissions"), 0.0, 96, |it| {
            it.entry.mode.map(platform::mode_text).unwrap_or_default()
        });
        rights_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let order = item_of(a).entry.mode.cmp(&item_of(b).entry.mode);
            order.into()
        })));
        let owner_col = text_column(tr("Owner"), 0.0, 100, |it| {
            it.entry.owner.map(platform::owner_name).unwrap_or_default()
        });
        owner_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let name = |o: &gtk::glib::Object| item_of(o).entry.owner.map(platform::owner_name);
            let order = name(a).cmp(&name(b));
            order.into()
        })));
        // image dimensions are only read for visible rows, hence no sorting
        let dims_col = text_column(tr("Dimensions"), 1.0, 110, |it| {
            image_size(&it.entry.path, &it.content_type)
                .map(|(w, h)| format!("{w} × {h}"))
                .unwrap_or_default()
        });
        // type as an abbreviation (DIR, PDF, JPG …), from the second design mockup
        let type_col = text_column(tr("Ext."), 0.0, 64, |it| type_short(&it.entry));
        type_col.set_sorter(Some(&gtk::CustomSorter::new(|a, b| {
            let order = type_short(&item_of(a).entry).cmp(&type_short(&item_of(b).entry));
            order.into()
        })));
        for (col, id) in [(&created_col, "erstellt"), (&rights_col, "rechte"), (&owner_col, "besitzer"), (&dims_col, "masse"), (&type_col, "typ")] {
            col.set_id(Some(id));
            col.set_resizable(true);
            col.set_visible(false);
            column_view.append_column(col);
        }
        let extra_cols = [created_col, rights_col, owner_col, dims_col, type_col];
        setup_column_menu(&column_view, &columns, &extra_cols, &place_col);
        link_neighbour_widths(&column_view);
        if let Some(column_sorter) = column_view.sorter() {
            sorters.append(column_sorter);
        }
        column_view.sort_by_column(Some(&columns[0]), gtk::SortType::Ascending);

        // ---- Icon view (shares selection and sorting with the list) ----
        let thumbs = Thumbs::new();
        let grid = gtk::GridView::new(Some(selection.clone()), Some(grid_factory(thumbs.clone())));
        grid.add_css_class("symbole");
        grid.set_max_columns(40);
        grid.set_enable_rubberband(true);

        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        stack.add_named(&gtk::ScrolledWindow::builder().child(&column_view).build(), Some("liste"));
        stack.add_named(&gtk::ScrolledWindow::builder().child(&grid).build(), Some("symbole"));

        // ---- Toolbars ----
        // Address bar following the design proposal: Back, Forward, path (starts with the house), star, “⋮”.
        // “Parent folder” stays on Alt+↑ and Backspace; the path is clickable.
        let back = icon_button("go-previous-symbolic", tr("Back (Alt+←)"));
        let forward = icon_button("go-next-symbolic", tr("Forward (Alt+→)"));
        // one folder up
        let up = icon_button("go-up-symbolic", tr("Up one folder (Alt+↑ or Backspace)"));
        back.set_sensitive(false);
        forward.set_sensitive(false);
        let path_entry = gtk::Entry::builder().hexpand(true).build();
        path_entry.add_css_class("pfad");
        let crumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let crumbs_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::External)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            // reports the full path as wish width: with the filter open the path keeps its room
            // as long as there is space, and only then gets shortened from the front
            .propagate_natural_width(true)
            // in narrow columns at least the current folder stays readable next to the filter
            .min_content_width(90)
            .child(&crumbs)
            .build();
        // long paths: always scrolled to the end so the current folder is visible
        // (only after size allocation – if set directly in the signal, GTK resets the value)
        crumbs_scroll.hadjustment().connect_changed(|adj| {
            let adj = adj.clone();
            glib::idle_add_local_once(move || adj.set_value(adj.upper() - adj.page_size()));
        });
        let path_stack = gtk::Stack::new();
        path_stack.set_hexpand(true);
        path_stack.add_named(&crumbs_scroll, Some("knoepfe"));
        path_stack.add_named(&path_entry, Some("eingabe"));
        path_stack.set_visible_child_name("knoepfe");
        let star = icon_button("non-starred-symbolic", tr("Add to favorites (Ctrl+D)"));
        star.add_css_class("flat");
        star.add_css_class("stern");
        let row1 = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row1.add_css_class("adresszeile");
        row1.append(&back);
        row1.append(&forward);
        row1.append(&up);

        let filter_entry = gtk::SearchEntry::builder()
            .placeholder_text(tr("Filter files (Ctrl+F)"))
            .hexpand(true)
            .build();
        filter_entry.set_key_capture_widget(Some(&stack));
        let sort_drop = gtk::DropDown::from_strings(&[tr("Name"), tr("Size"), tr("Modified"), tr("Type")]);
        sort_drop.set_tooltip_text(Some(tr("Sort by")));
        let sort_desc = gtk::ToggleButton::builder()
            .icon_name("view-sort-descending-symbolic")
            .tooltip_text(tr("Sort descending"))
            .build();
        let btn_list = gtk::ToggleButton::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text(tr("List (Ctrl+1)"))
            .active(true)
            .build();
        let btn_grid = gtk::ToggleButton::builder()
            .icon_name("view-grid-symbolic")
            .tooltip_text(tr("Icons (Ctrl+2)"))
            .build();
        btn_grid.set_group(Some(&btn_list));
        let btn_tree = gtk::ToggleButton::builder()
            .icon_name("view-list-tree-symbolic")
            .tooltip_text(tr("Tree: expand folders (Ctrl+3) – right/left arrow expands/collapses"))
            .build();
        // some themes lack this icon: then use an indented list icon
        if !gtk::IconTheme::for_display(&gdk::Display::default().expect("display")).has_icon("view-list-tree-symbolic") {
            btn_tree.set_icon_name("format-indent-more-symbolic");
        }
        btn_tree.set_group(Some(&btn_list));
        // One button for the view: shows the chosen one, clicking opens List / Tree / Icons
        let views = gtk::Box::new(gtk::Orientation::Vertical, 2);
        views.add_css_class("menuspalte");
        let view_icons: Vec<String> = [&btn_list, &btn_tree, &btn_grid].iter().map(|b| b.icon_name().unwrap_or_default().to_string()).collect();
        for ((b, text, keys), icon) in [(&btn_list, tr("List"), tr("Ctrl+1")), (&btn_tree, tr("Tree"), tr("Ctrl+3")), (&btn_grid, tr("Icons"), tr("Ctrl+2"))].into_iter().zip(&view_icons) {
            labeled(b.upcast_ref(), icon, text, keys);
            views.append(b);
        }
        // Sorting is done on the column headers only (sort_drop/sort_desc are not shown; they keep
        // the sort state in step with the headers, also for the icon view).
        let view_popover = gtk::Popover::builder().child(&views).build();
        view_popover.add_css_class("menu");
        let view_button = gtk::MenuButton::builder()
            .icon_name("view-list-symbolic")
            .tooltip_text(tr("View: list, tree or icons"))
            .popover(&view_popover)
            .build();
        for (b, icon) in [&btn_list, &btn_tree, &btn_grid].into_iter().zip(view_icons) {
            let (vb, po) = (view_button.clone(), view_popover.clone());
            b.connect_toggled(move |b| {
                if b.is_active() {
                    vb.set_icon_name(&icon);
                    po.popdown();
                }
            });
        }
        let btn_hidden = gtk::ToggleButton::builder()
            .icon_name("view-reveal-symbolic")
            .tooltip_text(tr("Show hidden files (Ctrl+H)"))
            .build();
        let btn_sizes = icon_button("drive-harddisk-symbolic", tr("Compute folder sizes (Alt+Shift+Enter)"));
        let btn_preview = gtk::ToggleButton::builder()
            .icon_name("sidebar-show-right-symbolic")
            .tooltip_text(tr("Preview column (Ctrl+I) – quick look with Space"))
            .build();
        // View button on the left, next to it a funnel: the filter field only opens when the funnel
        // is clicked (or with Ctrl+F / typing in filter mode); otherwise just the two buttons.
        let theme = gtk::IconTheme::for_display(&gdk::Display::default().expect("display"));
        let funnel = ["funnel-symbolic", "view-filter-symbolic", "filter-symbolic", "edit-find-symbolic"]
            .into_iter()
            .find(|n| theme.has_icon(n))
            .unwrap_or("edit-find-symbolic");
        let filter_btn = gtk::ToggleButton::builder().icon_name(funnel).tooltip_text(tr("Filter (Ctrl+F)")).build();
        filter_btn.add_css_class("trichter");
        // The filter lives inside the address field, right after the last folder of the path –
        // it narrows down exactly that folder: "… › folder › [filter]".
        let filter_row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let filter_sep = gtk::Label::new(Some("›"));
        filter_sep.add_css_class("filtertrenner");
        filter_row.append(&filter_sep);
        filter_entry.set_hexpand(true);
        filter_entry.set_width_chars(8);
        // × at the right end of the field: empties the filter and closes the field (like Esc).
        // Entry and × sit together in one framed box that looks like the field – no negative
        // margins or zero-sized icons (those made GTK report negative sizes and crash)
        let filter_close = gtk::Button::from_icon_name("window-close-symbolic");
        filter_close.add_css_class("flat");
        filter_close.add_css_class("filter-zu");
        filter_close.set_tooltip_text(Some(tr("Close filter (Esc)")));
        filter_close.set_focus_on_click(false);
        filter_close.set_valign(gtk::Align::Center);
        let filter_field = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        filter_field.add_css_class("filterfeld");
        filter_field.set_hexpand(true);
        filter_field.append(&filter_entry);
        filter_field.append(&filter_close);
        filter_row.append(&filter_field);
        let filter_btn_for_close = filter_btn.clone();
        filter_close.connect_clicked(move |_| filter_btn_for_close.set_active(false));
        let filter_box = gtk::Revealer::builder()
            .transition_type(gtk::RevealerTransitionType::SlideRight)
            .transition_duration(120)
            .child(&filter_row)
            .build();
        filter_btn.add_css_class("flat");
        // Address field: path, then (when open) the filter, at the right end funnel and star
        let address = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        address.add_css_class("adressfeld");
        address.add_css_class("pfadknoepfe");
        address.set_hexpand(true);
        address.append(&path_stack);
        address.append(&filter_box);
        address.append(&filter_btn);
        address.append(&star);
        row1.append(&address);
        row1.append(&view_button);
        // the buttons keep their own (small) height instead of stretching to the address field
        for b in [back.upcast_ref::<gtk::Widget>(), forward.upcast_ref(), up.upcast_ref(), view_button.upcast_ref()] {
            b.set_valign(gtk::Align::Center);
        }

        // The column's “⋮” menu: less frequently used commands, with shortcuts
        let new_tab = gtk::Button::new();
        let edit_path = gtk::Button::new();
        labeled(new_tab.upcast_ref(), "tab-new-symbolic", tr("New tab"), tr("Ctrl+T"));
        labeled(edit_path.upcast_ref(), "document-edit-symbolic", tr("Enter path"), tr("Ctrl+L"));
        labeled(btn_hidden.upcast_ref(), "view-reveal-symbolic", tr("Hidden files"), tr("Ctrl+H"));
        labeled(btn_preview.upcast_ref(), "sidebar-show-right-symbolic", tr("Preview column"), tr("Ctrl+I"));
        labeled(btn_sizes.upcast_ref(), "drive-harddisk-symbolic", tr("Compute folder sizes"), tr("Alt+Shift+Enter"));
        let more_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        more_box.add_css_class("menuspalte");
        more_box.append(&new_tab);
        more_box.append(&edit_path);
        more_box.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        more_box.append(&btn_hidden);
        more_box.append(&btn_preview);
        more_box.append(&btn_sizes);
        let more_popover = gtk::Popover::builder().child(&more_box).build();
        more_popover.add_css_class("menu");
        let more = gtk::MenuButton::builder()
            .tooltip_text(tr("More commands"))
            .popover(&more_popover)
            .build();
        // vertical dots as in the design proposal (not every icon theme has them)
        let dots = gtk::Label::new(Some("⋮"));
        dots.add_css_class("punkte");
        more.set_child(Some(&dots));
        more.set_valign(gtk::Align::Center);
        row1.append(&more);
        for b in [&new_tab, &edit_path, &btn_sizes] {
            let po = more_popover.clone();
            b.connect_clicked(move |_| po.popdown());
        }

        // one row per column: back, forward, address field (path, filter, funnel, star), view, ⋮
        let tools = gtk::Box::new(gtk::Orientation::Vertical, 6);
        tools.add_css_class("werkzeuge");
        tools.append(&row1);

        let status = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).hexpand(true).build();
        // Status line: information on the left, icon size slider on the right (like Finder)
        let zoom_scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, (ZOOM_GRID.len() - 1) as f64, 1.0);
        zoom_scale.set_draw_value(false);
        zoom_scale.set_round_digits(0);
        zoom_scale.set_value(ZOOM_DEFAULT as f64);
        zoom_scale.set_size_request(110, -1);
        zoom_scale.set_valign(gtk::Align::Center);
        zoom_scale.set_tooltip_text(Some(tr("Icon size (Ctrl+mouse wheel, Ctrl+Plus/Minus, Ctrl+0)")));
        zoom_scale.add_css_class("groesse");
        let small = gtk::Image::from_icon_name("zoom-out-symbolic");
        let large = gtk::Image::from_icon_name("zoom-in-symbolic");
        small.add_css_class("dim-label");
        large.add_css_class("dim-label");
        let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        status_row.add_css_class("status");
        status_row.append(&status);
        status_row.append(&small);
        status_row.append(&zoom_scale);
        status_row.append(&large);

        let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
        root.add_css_class("haelfte");
        root.set_hexpand(true);
        let preview = Preview::new(false);
        let preview_root = preview.root();
        preview_root.set_visible(false);
        preview_root.set_size_request(200, -1);
        preview_root.add_css_class("vorschauspalte");
        // Movable divider: the preview gets its width from here, not from its content –
        // otherwise a wide video would squeeze the list.
        let content = gtk::Paned::new(gtk::Orientation::Horizontal);
        content.set_vexpand(true);
        // an empty folder says so – otherwise it looks as if the click went wrong
        let empty_hint = gtk::Label::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .margin_top(60)
            .justify(gtk::Justification::Center)
            .wrap(true)
            .can_target(false)
            .visible(false)
            .build();
        empty_hint.add_css_class("leer-hinweis");
        let view_overlay = gtk::Overlay::new();
        view_overlay.set_child(Some(&stack));
        view_overlay.add_overlay(&empty_hint);
        content.set_start_child(Some(&view_overlay));
        // small × in the top right corner closes the preview column
        let preview_frame = gtk::Overlay::new();
        preview_frame.set_child(Some(&preview_root));
        let close_preview = gtk::Button::from_icon_name("window-close-symbolic");
        close_preview.add_css_class("flat");
        close_preview.add_css_class("vorschau-zu");
        close_preview.set_tooltip_text(Some(tr("Close the preview column (Ctrl+I)")));
        close_preview.set_halign(gtk::Align::End);
        close_preview.set_valign(gtk::Align::Start);
        close_preview.set_focus_on_click(false);
        {
            let b = btn_preview.clone();
            close_preview.connect_clicked(move |_| b.set_active(false));
        }
        preview_frame.add_overlay(&close_preview);
        // Test run: YOTUN_FILES_TEST_VORSCHAU_ZU=1 clicks the × after 1.5 s
        if std::env::var_os("YOTUN_FILES_TEST_VORSCHAU_ZU").is_some() {
            let c = close_preview.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || c.emit_clicked());
        }
        preview_root.bind_property("visible", &preview_frame, "visible").sync_create().build();
        content.set_end_child(Some(&preview_frame));
        content.set_resize_end_child(false);
        content.set_shrink_end_child(false);
        content.set_shrink_start_child(false);
        stack.set_size_request(220, -1);
        let placed = Cell::new(false);
        content.connect_max_position_notify(move |paned| {
            // once: preview 300 pixels wide
            if !placed.get() && paned.max_position() > 600 {
                placed.set(true);
                paned.set_position(paned.max_position() - 300);
            }
        });

        root.append(&tools);
        root.append(&content);
        root.append(&status_row);

        let pane = Pane(Rc::new(State {
            root,
            location: RefCell::new(Location::Dir(PathBuf::new())),
            back: RefCell::new(Vec::new()),
            forward: RefCell::new(Vec::new()),
            btn_back: back.clone(),
            btn_forward: forward.clone(),
            btn_up: up.clone(),
            collections,
            place_col,
            store,
            filtered: filtered_model,
            sorted,
            filter,
            filter_text,
            show_hidden,
            selection,
            column_view,
            columns,
            grid,
            stack,
            empty_hint,
            no_access: Cell::new(false),
            path_entry,
            path_stack,
            crumbs_scroll: crumbs_scroll.clone(),
            crumb_segs: RefCell::default(),
            crumb_more: RefCell::default(),
            crumbs,
            filter_entry,
            filter_btn: filter_btn.clone(),
            filter_box: filter_box.clone(),
            sort_drop,
            sort_desc,
            btn_grid,
            btn_list,
            btn_tree,
            tree,
            tree_on,
            tree_wanted,
            tree_repos,
            last_filled: RefCell::new(None),
            btn_hidden,
            status,
            monitors: RefCell::new(Vec::new()),
            ticket: Cell::new(0),
            reload_pending: Cell::new(false),
            syncing: Cell::new(false),
            on_focus: RefCell::new(None),
            on_navigated: RefCell::new(None),
            on_current: RefCell::new(None),
            on_selection: RefCell::new(None),
            on_quicklook: RefCell::new(None),
            on_location: RefCell::new(Vec::new()),
            on_new_tab: RefCell::new(None),
            on_favorites: RefCell::new(None),
            star,
            color: RefCell::new("keine".into()),
            on_color: RefCell::new(None),
            on_context: RefCell::new(None),
            on_drop: RefCell::new(None),
            preview,
            btn_preview,
            dir_sizes: RefCell::default(),
            origins: RefCell::default(),
            zoom: Cell::new(ZOOM_DEFAULT),
            zoom_scale: zoom_scale.clone(),
            git_states: RefCell::default(),
            opt_git: Cell::new(true),
            click_opens: Cell::new(ClickOpens::Folders),
            select_pos: Cell::new(None),
            single_opened: Cell::new(None),
            opt_thumbs: Cell::new(true),
            opt_thumbs_remote: Cell::new(false),
            git_summary: RefCell::new(None),
            context_hook: RefCell::new(None),
            type_jump: Cell::new(false),
            typed: RefCell::default(),
            typed_at: Cell::new(None),
            size_ticket: std::sync::Arc::default(),
            thumbs,
            current_pending: Cell::new(false),
        }));
        pane.wire(&back, &forward);
        edit_path.connect_clicked(with(&Rc::downgrade(&pane.0), |p| p.focus_path()));
        btn_sizes.connect_clicked(with(&Rc::downgrade(&pane.0), |p| p.compute_folder_sizes()));

        // Right-click on an entry (every column and the icon view) or on empty space
        let hook: ContextHook = {
            let w = Rc::downgrade(&pane.0);
            Rc::new(move |pos, widget, x, y| {
                if let Some(p) = upgrade(&w) {
                    p.context_at(pos, &widget, x, y);
                }
            })
        };
        let s = &pane.0;
        let mut factories: Vec<gtk::ListItemFactory> =
            s.columns.iter().chain(std::iter::once(&s.place_col)).filter_map(|c| c.factory()).collect();
        factories.extend(s.grid.factory());
        *s.context_hook.borrow_mut() = Some(hook.clone());
        for factory in factories {
            if let Some(f) = factory.downcast_ref::<gtk::SignalListItemFactory>() {
                pane.decorate(f);
            }
        }
        // Ctrl + mouse wheel: icon size
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        let wz = Rc::downgrade(&pane.0);
        scroll.connect_scroll(move |c, _, dy| {
            if !c.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            if let Some(p) = upgrade(&wz) {
                p.zoom_by(if dy < 0.0 { 1 } else { -1 });
            }
            glib::Propagation::Stop
        });
        s.stack.add_controller(scroll);
        // Dropping on empty space: into the column's folder
        s.stack.add_controller(drop_target(Rc::downgrade(&pane.0), None));
        let empty = gtk::GestureClick::builder().button(3).build();
        let (h, st) = (hook.clone(), s.stack.clone());
        empty.connect_pressed(move |_, _, x, y| h(None, st.clone().upcast(), x, y));
        s.stack.add_controller(empty);
        let w = Rc::downgrade(&pane.0);
        zoom_scale.connect_value_changed(move |sc| {
            if let Some(p) = upgrade(&w) {
                let level = sc.value().round() as usize;
                if level != p.0.zoom.get() {
                    p.set_zoom(level);
                }
            }
        });
        let w = Rc::downgrade(&pane.0);
        pane.0.star.connect_clicked(move |_| {
            if let Some(p) = upgrade(&w) {
                p.toggle_favorite();
            }
        });
        let w = Rc::downgrade(&pane.0);
        new_tab.connect_clicked(move |_| {
            if let Some(p) = upgrade(&w) {
                let callback = p.0.on_new_tab.borrow().clone();
                if let Some(f) = callback {
                    f();
                }
            }
        });
        pane
    }

    /// Wires up the signals; all callbacks hold the column only weakly.
    fn wire(&self, back: &gtk::Button, forward: &gtk::Button) {
        let s = &self.0;
        let w = Rc::downgrade(&self.0);

        back.connect_clicked(with(&w, |p| p.go_back()));
        forward.connect_clicked(with(&w, |p| p.go_forward()));
        s.btn_up.connect_clicked(with(&w, |p| p.go_up()));

        let wc = w.clone();
        s.path_entry.connect_activate(move |e| {
            if let Some(p) = upgrade(&wc) {
                let text = e.text().to_string();
                // same prefix as written by open_location()
                if text.starts_with(tr("Collection: ")) {
                    return;
                }
                let path = match text.strip_prefix('~') {
                    Some(rest) => PathBuf::from(format!("{}{rest}", glib::home_dir().display())),
                    None => PathBuf::from(text),
                };
                p.navigate(path, true, None);
                p.focus_view();
            }
        });

        // Leaving the entry (Esc, focus lost): back to the button bar
        let esc = gtk::EventControllerKey::new();
        let wc = w.clone();
        esc.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                if let Some(p) = upgrade(&wc) {
                    p.show_crumbs();
                    p.focus_view();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        s.path_entry.add_controller(esc);
        let leave = gtk::EventControllerFocus::new();
        let wc = w.clone();
        leave.connect_leave(move |_| {
            if let Some(p) = upgrade(&wc) {
                p.show_crumbs();
            }
        });
        s.path_entry.add_controller(leave);

        // nothing to show (empty folder, only hidden files, filter without matches): say so
        let wc = w.clone();
        s.selection.connect_items_changed(move |_, _, _, _| {
            if let Some(p) = upgrade(&wc) {
                p.update_empty_hint();
            }
        });
        // incremental filtering/sorting may end without the count changing
        for f in [s.filtered.upcast_ref::<glib::Object>(), s.sorted.upcast_ref::<glib::Object>()] {
            let wc = w.clone();
            f.connect_notify_local(Some("pending"), move |_, _| {
                if let Some(p) = upgrade(&wc) {
                    p.update_empty_hint();
                }
            });
        }

        // path field resized (window, divider, filter opened): decide again what fits
        let wc = w.clone();
        s.crumbs_scroll.hadjustment().connect_changed(move |_| {
            if let Some(p) = upgrade(&wc) {
                p.fit_crumbs();
            }
        });
        let wc = w.clone();
        s.filter_btn.connect_toggled(move |b| {
            if let Some(p) = upgrade(&wc) {
                p.0.filter_box.set_reveal_child(b.is_active());
                // open: the path takes only the room it needs, the filter follows right after it
                p.0.path_stack.set_hexpand(!b.is_active());
                p.0.filter_box.set_hexpand(b.is_active());
                if b.is_active() {
                    p.0.filter_entry.grab_focus();
                } else {
                    if !p.0.filter_entry.text().is_empty() {
                        p.0.filter_entry.set_text("");
                    }
                    p.focus_view();
                }
            }
        });
        let wc = w.clone();
        s.filter_entry.connect_search_changed(move |e| {
            if let Some(p) = upgrade(&wc) {
                // typing in filter mode opens the field by itself
                if !e.text().is_empty() && !p.0.filter_btn.is_active() {
                    p.0.filter_btn.set_active(true);
                }
                *p.0.filter_text.borrow_mut() = e.text().to_lowercase();
                p.0.filter.changed(gtk::FilterChange::Different);
                p.update_status();
            }
        });
        let wc = w.clone();
        s.filter_entry.connect_stop_search(move |e| {
            e.set_text("");
            if let Some(p) = upgrade(&wc) {
                p.0.filter_btn.set_active(false); // Esc closes the field again
                p.focus_view();
            }
        });
        s.filter_entry.connect_activate(with_arg(&w, |p| p.focus_view()));

        let wc = w.clone();
        s.btn_list.connect_toggled(move |b| {
            if let (true, Some(p)) = (b.is_active(), upgrade(&wc)) {
                p.use_tree(false);
                p.0.stack.set_visible_child_name("liste");
            }
        });
        let wc = w.clone();
        s.btn_tree.connect_toggled(move |b| {
            if let (true, Some(p)) = (b.is_active(), upgrade(&wc)) {
                p.use_tree(true);
                p.0.stack.set_visible_child_name("liste");
            }
        });
        let wc = w.clone();
        s.btn_grid.connect_toggled(move |b| {
            if let (true, Some(p)) = (b.is_active(), upgrade(&wc)) {
                p.use_tree(false);
                p.0.stack.set_visible_child_name("symbole");
            }
        });
        let wc = w.clone();
        s.btn_hidden.connect_toggled(move |b| {
            if let Some(p) = upgrade(&wc) {
                p.0.show_hidden.set(b.is_active());
                p.0.filter.changed(gtk::FilterChange::Different);
                p.update_status();
            }
        });

        // Keep sort selection ↔ column headers in sync in both directions
        s.sort_drop.connect_selected_notify(with_arg(&w, |p| p.apply_sort()));
        s.sort_desc.connect_toggled(with_arg(&w, |p| p.apply_sort()));
        if let Some(sorter) = s.column_view.sorter() {
            let wc = w.clone();
            sorter.connect_changed(move |_, _| {
                if let Some(p) = upgrade(&wc) {
                    p.sync_sort_widgets();
                }
            });
        }

        let wc = w.clone();
        s.column_view.connect_activate(move |_, pos| {
            if let Some(p) = upgrade(&wc) {
                if !p.just_opened_by_click() {
                    p.activate_position(pos);
                }
            }
        });
        let wc = w.clone();
        s.grid.connect_activate(move |_, pos| {
            if let Some(p) = upgrade(&wc) {
                if !p.just_opened_by_click() {
                    p.activate_position(pos);
                }
            }
        });

        let wc = w.clone();
        s.selection.connect_selection_changed(move |_, _, _| {
            if let Some(p) = upgrade(&wc) {
                p.update_status();
                p.schedule_current();
                p.selection_hook();
            }
        });
        let wc = w.clone();
        s.btn_preview.connect_toggled(move |b| {
            if let Some(p) = upgrade(&wc) {
                p.0.preview.root().set_visible(b.is_active());
                if b.is_active() {
                    p.0.preview.show(p.current_item());
                } else {
                    p.0.preview.stop();
                }
            }
        });
        let wc = w.clone();
        s.selection.connect_items_changed(move |_, _, _, _| {
            if let Some(p) = upgrade(&wc) {
                p.update_status();
                p.selection_hook();
            }
        });

        let keys = gtk::EventControllerKey::new();
        // before the list and before the filter field (which would otherwise get Space and Backspace)
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let wc = w.clone();
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(p) = upgrade(&wc) else { return glib::Propagation::Proceed };
            // Jump while typing: letters (also upper case) lead to the matching file
            if p.0.type_jump.get() && (mods - gdk::ModifierType::SHIFT_MASK).is_empty() {
                if let Some(ch) = key.to_unicode().filter(|c| !c.is_control() && *c != ' ') {
                    p.type_ahead(ch);
                    return glib::Propagation::Stop;
                }
            }
            if !mods.is_empty() {
                return glib::Propagation::Proceed;
            }
            if key == gdk::Key::BackSpace {
                p.go_up();
                return glib::Propagation::Stop;
            }
            if (key == gdk::Key::Right || key == gdk::Key::Left) && p.tree_key(key == gdk::Key::Right) {
                return glib::Propagation::Stop;
            }
            if key == gdk::Key::space {
                let callback = p.0.on_quicklook.borrow().clone();
                if let Some(f) = callback {
                    f();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        s.stack.add_controller(keys);

        let w2 = w.clone();
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(move |_| {
            if let Some(p) = upgrade(&w) {
                let callback = p.0.on_focus.borrow().clone();
                if let Some(f) = callback {
                    f();
                }
            }
        });
        s.root.add_controller(focus);
        // a click anywhere in the column (also on empty space or in the icon view, which do not
        // always take the keyboard focus) makes it the active column; the click itself goes on
        let click = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
        click.connect_pressed(move |_, _, _, _| {
            if let Some(p) = upgrade(&w2) {
                let callback = p.0.on_focus.borrow().clone();
                if let Some(f) = callback {
                    f();
                }
            }
        });
        s.root.add_controller(click);
    }

    // ---- public interface ----

    pub fn root(&self) -> gtk::Box {
        self.0.root.clone()
    }

    pub fn location(&self) -> Location {
        self.0.location.borrow().clone()
    }

    pub fn collection_name(&self) -> Option<String> {
        match self.location() {
            Location::Collection(name) => Some(name),
            _ => None,
        }
    }

    pub fn is_trash(&self) -> bool {
        self.location() == Location::Trash
    }

    /// Where new things go (F5/F6 from the other column, F7): the folder or the main folder
    /// of the collection. `None` if the collection has no folder yet.
    pub fn target_dir(&self) -> Option<PathBuf> {
        match self.location() {
            Location::Dir(p) => Some(p),
            Location::Collection(name) => self.0.collections.borrow().get(&name).and_then(|c| c.target_dir()),
            Location::Trash => None, // things are deleted into the trash, not copied
        }
    }

    /// Folders currently shown (one, or all of the collection).
    fn shown_dirs(&self) -> Vec<PathBuf> {
        match self.location() {
            Location::Dir(p) => vec![p],
            Location::Collection(name) => {
                self.0.collections.borrow().get(&name).map(|c| c.folders.clone()).unwrap_or_default()
            }
            Location::Trash => vec![platform::trash_dir().join("files")],
        }
    }

    pub fn connect_focus(&self, f: impl Fn() + 'static) {
        *self.0.on_focus.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_navigated(&self, f: impl Fn(PathBuf) + 'static) {
        *self.0.on_navigated.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_selection(&self, f: impl Fn() + 'static) {
        *self.0.on_selection.borrow_mut() = Some(Rc::new(f));
    }

    fn selection_hook(&self) {
        let callback = self.0.on_selection.borrow().clone();
        if let Some(f) = callback {
            f();
        }
    }

    /// Number of selected entries (without fetching them one by one).
    pub fn selected_count(&self) -> u32 {
        self.0.selection.selection().size() as u32
    }

    pub fn connect_current(&self, f: impl Fn() + 'static) {
        *self.0.on_current.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_quicklook(&self, f: impl Fn() + 'static) {
        *self.0.on_quicklook.borrow_mut() = Some(Rc::new(f));
    }

    pub fn connect_location(&self, f: impl Fn(&Location) + 'static) {
        self.0.on_location.borrow_mut().push(Rc::new(f));
    }


    pub fn connect_favorites(&self, f: impl Fn() + 'static) {
        *self.0.on_favorites.borrow_mut() = Some(Rc::new(f));
    }

    /// Star matching the folder: filled if it is a favorite; only visible for real folders.
    pub fn update_star(&self) {
        let s = &self.0;
        let Location::Dir(dir) = self.location() else {
            s.star.set_visible(false);
            return;
        };
        let fav = platform::bookmarks().iter().any(|b| b.path == dir);
        s.star.set_visible(true);
        // Favorite: filled golden star (some icon themes draw “starred” only as an outline)
        if fav {
            s.star.set_label("★");
        } else {
            s.star.set_icon_name("non-starred-symbolic");
        }
        s.star.set_tooltip_text(Some(if fav { tr("Remove from favorites") } else { tr("Add to favorites (Ctrl+D)") }));
        if fav {
            s.star.add_css_class("favorit");
        } else {
            s.star.remove_css_class("favorit");
        }
    }

    fn toggle_favorite(&self) {
        let Location::Dir(dir) = self.location() else { return };
        let fav = platform::bookmarks().iter().any(|b| b.path == dir);
        let result = if fav { platform::remove_bookmark(&dir) } else { platform::add_bookmark(&dir) };
        match result {
            Ok(()) => {
                let callback = self.0.on_favorites.borrow().clone();
                if let Some(f) = callback {
                    f();
                }
            }
            Err(e) => self.message(&trf("Favorite not changed: {error}", &[("error", &e)])),
        }
    }

    pub fn connect_new_tab(&self, f: impl Fn() + 'static) {
        *self.0.on_new_tab.borrow_mut() = Some(Rc::new(f));
    }

    /// Apply settings (from the settings window). Reloads if something about
    /// Git signs or thumbnails has changed.
    pub fn apply_options(&self, git: bool, thumbs: bool, thumbs_remote: bool, click_opens: ClickOpens) {
        let s = &self.0;
        let changed = s.opt_git.replace(git) != git
            | (s.opt_thumbs.replace(thumbs) != thumbs)
            | (s.opt_thumbs_remote.replace(thumbs_remote) != thumbs_remote);
        // single clicks are handled by our own gesture on the cells (see add_open_click), so
        // folders and files can differ; the lists themselves always activate on double click
        s.click_opens.set(click_opens);
        if changed && !s.location.borrow().eq(&Location::Dir(PathBuf::new())) {
            s.thumbs.forget();
            self.reload();
        }
    }

    pub fn set_zoom_level(&self, level: usize) {
        self.set_zoom(level);
    }

    /// Redraw icons (switch colorful ↔ system theme): rebuild the cells.
    pub fn redraw_icons(&self) {
        let s = &self.0;
        self.rebuild_name_cells();
        let grid = grid_factory_sized(s.thumbs.clone(), ZOOM_GRID[s.zoom.get()]);
        self.decorate(&grid);
        s.grid.set_factory(Some(&grid));
    }

    /// Attach right-click and drag and drop to a (new) cell factory.
    fn decorate(&self, f: &gtk::SignalListItemFactory) {
        let hook = self.0.context_hook.borrow().clone();
        if let Some(h) = hook {
            add_context_gesture(f, h);
        }
        add_open_click(f, Rc::downgrade(&self.0));
        add_drag_and_drop(f, Rc::downgrade(&self.0));
    }

    /// Icon size one step larger (+1) or smaller (−1); 0 = default.
    pub fn zoom_by(&self, step: i32) {
        let s = &self.0;
        let level = if step == 0 {
            ZOOM_DEFAULT
        } else {
            (s.zoom.get() as i32 + step).clamp(0, ZOOM_GRID.len() as i32 - 1) as usize
        };
        self.set_zoom(level);
    }

    fn set_zoom(&self, level: usize) {
        let s = &self.0;
        let level = level.min(ZOOM_GRID.len() - 1);
        let changed = s.zoom.replace(level) != level;
        if s.zoom_scale.value().round() as usize != level {
            s.zoom_scale.set_value(level as f64);
        }
        if !changed && level == ZOOM_DEFAULT {
            return;
        }
        // new cells with the new size (the view rebuilds them in the process)
        self.rebuild_name_cells();
        let grid = grid_factory_sized(s.thumbs.clone(), ZOOM_GRID[level]);
        self.decorate(&grid);
        s.grid.set_factory(Some(&grid));
        self.message(&trf("Icon size {px} pixels", &[("px", &ZOOM_GRID[level])]));
    }

    pub fn connect_drop(&self, f: impl Fn(bool, Vec<PathBuf>, PathBuf) + 'static) {
        *self.0.on_drop.borrow_mut() = Some(Rc::new(f));
    }

    /// Drag starts: as in Finder you drag the selection; an unselected entry is
    /// selected on its own first.
    fn drag_content(&self, pos: u32) -> Option<gdk::ContentProvider> {
        let s = &self.0;
        if !s.selection.is_selected(pos) {
            s.selection.select_item(pos, true);
        }
        let files: Vec<gio::File> = self.selected_paths().iter().map(gio::File::for_path).collect();
        if files.is_empty() {
            return None;
        }
        Some(gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value()))
    }

    pub fn connect_context(&self, f: impl Fn(&gtk::Widget, f64, f64) + 'static) {
        *self.0.on_context.borrow_mut() = Some(Rc::new(f));
    }

    /// As in Finder: right-clicking an unselected entry selects only that one;
    /// on a selected one the multiple selection stays; on empty space the selection is cleared.
    fn context_at(&self, pos: Option<u32>, widget: &gtk::Widget, x: f64, y: f64) {
        let s = &self.0;
        match pos {
            Some(p) if !s.selection.is_selected(p) => {
                s.selection.select_item(p, true);
            }
            Some(_) => {}
            None => {
                s.selection.unselect_all();
            }
        }
        self.focus_view();
        // The menu hangs on the column, never on the clicked row: renaming or sorting takes that
        // row out of the list, and GTK crashes when a menu (and the focus in it) goes with it.
        let root = s.root.upcast_ref::<gtk::Widget>();
        let at = widget
            .compute_point(root, &gtk::graphene::Point::new(x as f32, y as f32))
            .map_or((x, y), |p| (f64::from(p.x()), f64::from(p.y())));
        let callback = s.on_context.borrow().clone();
        if let Some(f) = callback {
            f(root, at.0, at.1);
        }
    }

    pub fn connect_color(&self, f: impl Fn(&str) + 'static) {
        *self.0.on_color.borrow_mut() = Some(Rc::new(f));
    }

    pub fn color(&self) -> String {
        self.0.color.borrow().clone()
    }

    /// Set the tab color (“keine” removes it).
    pub fn set_color(&self, color: &str) {
        let s = &self.0;
        let old = s.color.replace(color.to_string());
        s.root.remove_css_class(&format!("farbe-{old}"));
        if color != "keine" {
            s.root.add_css_class(&format!("farbe-{color}"));
        }
        let callback = s.on_color.borrow().clone();
        if let Some(f) = callback {
            f(color);
        }
    }

    /// The same column (not just the same folder)?
    pub fn same(&self, other: &Pane) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// A new tab takes over view, sorting and toggles of the previous one (as in Finder).
    pub fn copy_view_from(&self, other: &Pane) {
        let (s, o) = (&self.0, &other.0);
        s.btn_hidden.set_active(o.btn_hidden.is_active());
        self.set_view(o.stack.visible_child_name().as_deref().unwrap_or("liste"));
        s.sort_drop.set_selected(o.sort_drop.selected());
        s.sort_desc.set_active(o.sort_desc.is_active());
        s.btn_preview.set_active(o.btn_preview.is_active());
    }

    /// When the tab closes: stop video, end monitoring.
    pub fn shutdown(&self) {
        self.0.preview.stop();
        self.0.monitors.borrow_mut().clear();
        self.0.ticket.set(self.0.ticket.get() + 1);
    }

    pub fn toggle_preview(&self) {
        let b = &self.0.btn_preview;
        b.set_active(!b.is_active());
    }

    /// The item that is “current”: the first selected one.
    pub fn current_item(&self) -> Option<(Entry, String)> {
        let s = &self.0;
        let bits = s.selection.selection();
        if bits.is_empty() {
            return None;
        }
        let obj = s.selection.item(bits.minimum())?;
        let item = item_of(&obj);
        let current = (item.entry.clone(), item.content_type.clone());
        Some(current)
    }

    /// Holding an arrow key changes the selection quickly – only load after a short pause.
    fn schedule_current(&self) {
        let s = &self.0;
        if s.current_pending.replace(true) {
            return;
        }
        let w = Rc::downgrade(&self.0);
        glib::timeout_add_local_once(Duration::from_millis(90), move || {
            let Some(p) = upgrade(&w) else { return };
            p.0.current_pending.set(false);
            if p.0.btn_preview.is_active() {
                p.0.preview.show(p.current_item());
            }
            let callback = p.0.on_current.borrow().clone();
            if let Some(f) = callback {
                f();
            }
        });
    }

    pub fn set_active(&self, active: bool) {
        if active {
            self.0.root.add_css_class("aktiv");
        } else {
            self.0.root.remove_css_class("aktiv");
        }
    }

    /// Make this tab's column the one you work in (as a click into it does).
    pub fn activate_here(&self) {
        let callback = self.0.on_focus.borrow().clone();
        if let Some(f) = callback {
            f();
        }
    }

    pub fn focus_view(&self) {
        if self.0.stack.visible_child_name().as_deref() == Some("symbole") {
            self.0.grid.grab_focus();
        } else {
            self.0.column_view.grab_focus();
        }
    }

    /// Type a path: the button bar becomes an entry field (Ctrl+L or click on the empty space).
    pub fn focus_path(&self) {
        let s = &self.0;
        s.path_stack.set_visible_child_name("eingabe");
        s.path_entry.grab_focus();
        s.path_entry.select_region(0, -1);
    }

    fn show_crumbs(&self) {
        self.0.path_stack.set_visible_child_name("knoepfe");
    }

    /// One button per folder in the path; inside the home folder the bar starts with the house.
    /// One button of the path bar.
    fn crumb_button(&self, label: &str, icon: Option<&str>, target: Option<PathBuf>, last: bool) -> gtk::Button {
        {
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            if let Some(i) = icon {
                content.append(&gtk::Image::from_icon_name(i));
            }
            if !label.is_empty() {
                // A name may shorten with “…”. The path field keeps its own small minimum width,
                // and the field hands its contents at least its full width: when the path is still
                // too wide after leaving out middle folders, the names get shorter instead of the
                // field scrolling and cutting off the first letters (“rojects”).
                let l = gtk::Label::new(Some(label));
                l.set_ellipsize(gtk::pango::EllipsizeMode::End);
                content.append(&l);
            }
            let b = gtk::Button::builder().child(&content).build();
            b.add_css_class("flat");
            b.add_css_class("pfadknopf");
            if last {
                b.add_css_class("aktuell");
            }
            if let Some(path) = target {
                b.set_tooltip_text(Some(&path.to_string_lossy()));
                let w = Rc::downgrade(&self.0);
                b.connect_clicked(move |_| {
                    if let Some(p) = upgrade(&w) {
                        p.navigate(path.clone(), true, None);
                        p.focus_view();
                    }
                });
            }
            b
        }
    }

    /// The first segment of a folder path: a network/archive root, the home folder or “/”.
    fn crumb_root(path: &std::path::Path) -> (PathBuf, String, &'static str) {
        if let Some((root, name, archive)) = platform::gvfs_root(path) {
            (root, name, if archive { "package-x-generic-symbolic" } else { "folder-remote-symbolic" })
        } else {
            let home = glib::home_dir();
            if path.starts_with(&home) {
                (home, String::new(), "user-home-symbolic")
            } else {
                (PathBuf::from("/"), String::new(), "drive-harddisk-symbolic")
            }
        }
    }

    /// Into a subfolder or back up: the buttons of the shared beginning of the path stay as they
    /// are, only the differing end is built anew (rebuilding and measuring every button made each
    /// folder change noticeably slower). False: not possible, build everything.
    fn reuse_crumbs(&self, path: &std::path::Path) -> bool {
        let s = &self.0;
        if s.crumb_more.borrow().is_none() {
            return false;
        }
        let (root, _, _) = Self::crumb_root(path);
        let mut wanted = vec![root.clone()];
        let mut acc = root.clone();
        let rest: Vec<_> = match path.strip_prefix(&root) {
            Ok(r) => r.components().collect(),
            Err(_) => return false,
        };
        for part in &rest {
            acc.push(part);
            wanted.push(acc.clone());
        }
        let mut segs = s.crumb_segs.borrow_mut();
        let mut keep = segs.iter().zip(&wanted).take_while(|(seg, w)| seg.path.as_ref() == Some(*w)).count();
        // the current folder is in bold: a kept button that gains or loses the bold is built anew
        // (a changed class is only measured correctly after the next frame)
        if keep > 0 {
            let was_current = segs[keep - 1].widgets.last().is_some_and(|b| b.has_css_class("aktuell"));
            if was_current != (wanted.len() == keep) {
                keep -= 1;
            }
        }
        if keep == 0 {
            return false;
        }
        let Some(edit) = s.crumbs.last_child().filter(|w| w.has_css_class("pfadfrei")) else {
            return false;
        };
        s.crumbs.remove(&edit);
        for seg in segs.drain(keep..) {
            for w in seg.widgets {
                s.crumbs.remove(&w);
            }
        }
        let count = wanted.len();
        for (i, target) in wanted.into_iter().enumerate().skip(keep) {
            let sep = gtk::Label::new(Some("›"));
            sep.add_css_class("pfadtrenner");
            s.crumbs.append(&sep);
            let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let b = self.crumb_button(&name, None, Some(target.clone()), i + 1 == count);
            s.crumbs.append(&b);
            let mut seg = CrumbSeg { widgets: vec![sep.upcast(), b.upcast()], width: 0, path: Some(target), name };
            seg.width = seg.widgets.iter().map(|w| w.measure(gtk::Orientation::Horizontal, -1).1).sum();
            segs.push(seg);
        }
        s.crumbs.append(&edit);
        drop(segs);
        // decide again what fits (the field's size did not change, so nothing else triggers it)
        self.fit_crumbs();
        true
    }

    fn rebuild_crumbs(&self, location: &Location) {
        let s = &self.0;
        if let Location::Dir(path) = location {
            if self.reuse_crumbs(path) {
                return;
            }
        }
        while let Some(child) = s.crumbs.first_child() {
            s.crumbs.remove(&child);
        }
        let crumb = |label: &str, icon: Option<&str>, target: Option<PathBuf>, last: bool| self.crumb_button(label, icon, target, last);
        match location {
            Location::Dir(path) => {
                let home = glib::home_dir();
                let gvfs = platform::gvfs_root(path);
                let (mut acc, first) = if let Some((root, name, archive)) = gvfs {
                    let icon = if archive { "package-x-generic-symbolic" } else { "folder-remote-symbolic" };
                    let last = *path == root;
                    (root.clone(), crumb(&name, Some(icon), Some(root), last))
                } else if path.starts_with(&home) {
                    (home.clone(), crumb("", Some("user-home-symbolic"), Some(home.clone()), *path == home))
                } else {
                    (PathBuf::from("/"), crumb("", Some("drive-harddisk-symbolic"), Some("/".into()), path.as_os_str() == "/"))
                };
                s.crumbs.append(&first);
                let mut segs = vec![CrumbSeg { widgets: vec![first.clone().upcast()], width: 0, path: Some(acc.clone()), name: String::new() }];
                let rest: Vec<_> = path.strip_prefix(&acc).map(|r| r.components().collect()).unwrap_or_default();
                let count = rest.len();
                for (i, part) in rest.into_iter().enumerate() {
                    acc.push(part);
                    let sep = gtk::Label::new(Some("›"));
                    sep.add_css_class("pfadtrenner");
                    s.crumbs.append(&sep);
                    let name = part.as_os_str().to_string_lossy().into_owned();
                    let b = crumb(&name, None, Some(acc.clone()), i + 1 == count);
                    s.crumbs.append(&b);
                    segs.push(CrumbSeg { widgets: vec![sep.upcast(), b.upcast()], width: 0, path: Some(acc.clone()), name });
                }
                // “…” after the first segment, shown when folders in the middle have to be left out
                let more_sep = gtk::Label::new(Some("›"));
                more_sep.add_css_class("pfadtrenner");
                let more_btn = gtk::Button::with_label("…");
                more_btn.add_css_class("flat");
                more_btn.add_css_class("pfadknopf");
                more_btn.set_tooltip_text(Some(tr("Folders in between")));
                s.crumbs.insert_child_after(&more_sep, Some(&first));
                s.crumbs.insert_child_after(&more_btn, Some(&more_sep));
                let w = Rc::downgrade(&self.0);
                more_btn.connect_clicked(move |b| {
                    if let Some(p) = upgrade(&w) {
                        p.crumb_more_menu(b);
                    }
                });
                let mut more = CrumbSeg { widgets: vec![more_sep.upcast(), more_btn.upcast()], width: 0, path: None, name: String::new() };
                // widths while everything is visible (a hidden widget would measure 0)
                for seg in segs.iter_mut().chain(std::iter::once(&mut more)) {
                    seg.width = seg.widgets.iter().map(|w| w.measure(gtk::Orientation::Horizontal, -1).1).sum();
                }
                *s.crumb_segs.borrow_mut() = segs;
                *s.crumb_more.borrow_mut() = Some(more);
            }
            Location::Collection(name) => {
                // only the name: the collection symbol in front already says what it is, and in a
                // narrow column the name stays readable (“Collection: …” used to shrink to “C…”)
                let b = crumb(&name, Some("folder-saved-search-symbolic"), None, true);
                b.set_tooltip_text(Some(&trf("Collection “{name}” – click: open one of its folders", &[("name", &name)])));
                // ▾: the way back into the real folders, right here in the address bar
                if let Some(content) = b.child().and_downcast::<gtk::Box>() {
                    content.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
                }
                let (w, n) = (Rc::downgrade(&self.0), name.clone());
                b.connect_clicked(move |btn| {
                    if let Some(p) = upgrade(&w) {
                        p.collection_folders_menu(btn, &n);
                    }
                });
                s.crumbs.append(&b);
                s.crumb_segs.borrow_mut().clear();
                *s.crumb_more.borrow_mut() = None;
            }
            Location::Trash => {
                s.crumbs.append(&crumb(tr("Trash"), Some("user-trash-symbolic"), None, true));
                s.crumb_segs.borrow_mut().clear();
                *s.crumb_more.borrow_mut() = None;
            }
        }
        // empty space behind it: click = type a path
        let edit = gtk::Button::builder().hexpand(true).tooltip_text(tr("Enter path (Ctrl+L)")).build();
        edit.add_css_class("flat");
        edit.add_css_class("pfadfrei");
        let w = Rc::downgrade(&self.0);
        edit.connect_clicked(move |_| {
            if let Some(p) = upgrade(&w) {
                p.focus_path();
            }
        });
        s.crumbs.append(&edit);
    }

    /// Path too long for its field: the first segment (home/drive) and the end of the path stay
    /// whole, folders in the middle are left out behind “…” – nothing is ever cut in half.
    /// Decided from the stored widths only, so showing/hiding cannot loop.
    fn fit_crumbs(&self) {
        let s = &self.0;
        // widths measured before the window was shown are 0: measure again while still visible
        {
            let mut segs = s.crumb_segs.borrow_mut();
            let mut more = s.crumb_more.borrow_mut();
            for seg in segs.iter_mut().chain(more.iter_mut()) {
                if seg.width <= 0 && seg.widgets.iter().all(|w| w.is_visible() || w.has_css_class("pfadtrenner") || w.has_css_class("pfadknopf")) {
                    seg.width = seg.widgets.iter().map(|w| w.measure(gtk::Orientation::Horizontal, -1).1).sum();
                }
            }
        }
        let segs = s.crumb_segs.borrow();
        let more = s.crumb_more.borrow();
        let (Some(more), false) = (more.as_ref(), segs.is_empty()) else { return };
        if segs.iter().any(|g| g.width <= 0) {
            return; // not measurable yet (no style before the window is shown)
        }
        // the free click area behind the path (type a path) needs 40 px; when the path is shortened
        // it gives up its room (typing a path stays on Ctrl+L and in the “⋮” menu)
        let page = s.crumbs_scroll.hadjustment().page_size() as i32;
        let total_all: i32 = segs.iter().map(|g| g.width).sum();
        let roomy = total_all + 44 <= page;
        if let Some(free) = s.crumbs.last_child().filter(|w| w.has_css_class("pfadfrei")) {
            if free.is_visible() != roomy {
                free.set_visible(roomy);
            }
        }
        let avail = if roomy { page - 44 } else { page - 6 };
        if avail <= 0 {
            return; // not allocated yet
        }
        let total: i32 = segs.iter().map(|g| g.width).sum();
        let last = segs.len() - 1;
        let mut visible = vec![true; segs.len()];
        let mut show_more = false;
        if total > avail {
            visible = vec![false; segs.len()];
            visible[0] = true;
            visible[last] = true;
            let mut used = segs[0].width + segs[last].width + more.width;
            for i in (1..last).rev() {
                if used + segs[i].width > avail {
                    break;
                }
                used += segs[i].width;
                visible[i] = true;
            }
            // with a single segment (top of an archive or drive) there is nothing in between
            show_more = last > 1 && visible[1..last].iter().any(|v| !v);
            if used > avail && last > 0 {
                // not even home + … + current folder fit: only the current folder
                visible[0] = false;
                show_more = false;
            }
        }
        let first_shown = visible.iter().position(|v| *v).unwrap_or(0);
        for (i, (seg, on)) in segs.iter().zip(&visible).enumerate() {
            for (j, w) in seg.widgets.iter().enumerate() {
                // no leading “›” when the path starts directly with the current folder
                let want = *on && !(i == first_shown && i > 0 && j == 0);
                if w.is_visible() != want {
                    w.set_visible(want);
                }
            }
        }
        for w in &more.widgets {
            if w.is_visible() != show_more {
                w.set_visible(show_more);
            }
        }
    }

    /// “…” in the path: the folders left out, to jump to one of them.
    /// ▾ at the collection's name: its folders (for a single file: the folder it lies in) and the
    /// home folder – a click opens the real folder in this tab.
    fn collection_folders_menu(&self, anchor: &gtk::Button, name: &str) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
        column.add_css_class("menuspalte");
        let popover = gtk::Popover::builder().child(&column).build();
        popover.add_css_class("menu");
        let heading = gtk::Label::builder().label(tr("Folders of this collection")).xalign(0.0).build();
        heading.add_css_class("abschnitt");
        column.append(&heading);
        let mut folders: Vec<PathBuf> = Vec::new();
        for p in self.0.collections.borrow().get(name).map(|c| c.folders.clone()).unwrap_or_default() {
            let dir = if p.is_file() { p.parent().map(|d| d.to_path_buf()) } else { Some(p) };
            if let Some(d) = dir {
                if !folders.contains(&d) {
                    folders.push(d);
                }
            }
        }
        let entry = |icon: &str, label: &str, path: PathBuf| {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.append(&gtk::Image::from_icon_name(icon));
            row.append(&gtk::Label::builder().label(label).xalign(0.0).hexpand(true).build());
            let b = gtk::Button::builder().child(&row).build();
            b.add_css_class("flat");
            b.set_tooltip_text(Some(&tilde(&path)));
            let (w, po) = (Rc::downgrade(&self.0), popover.clone());
            b.connect_clicked(move |_| {
                po.popdown();
                // only after the menu has let go of its button: navigating rebuilds the address
                // bar and removes that button (doing it right away crashed)
                let (w, path) = (w.clone(), path.clone());
                glib::idle_add_local_once(move || {
                    if let Some(p) = upgrade(&w) {
                        p.navigate(path, true, None);
                        p.focus_view();
                    }
                });
            });
            b
        };
        if folders.is_empty() {
            let l = gtk::Label::builder().label(tr("(still empty)")).xalign(0.0).build();
            l.add_css_class("dim-label");
            column.append(&l);
        }
        for f in folders {
            let label = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tilde(&f));
            column.append(&entry("folder-symbolic", &label, f));
        }
        column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        column.append(&entry("user-home-symbolic", tr("Home folder"), glib::home_dir()));
        popover.set_parent(anchor);
        popover.connect_closed(crate::ui::unparent_later);
        popover.popup();
    }

    fn crumb_more_menu(&self, anchor: &gtk::Button) {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
        column.add_css_class("menuspalte");
        let popover = gtk::Popover::builder().child(&column).build();
        popover.add_css_class("menu");
        for seg in self.0.crumb_segs.borrow().iter().skip(1) {
            if seg.widgets.iter().all(|w| w.is_visible()) {
                continue;
            }
            let Some(path) = seg.path.clone() else { continue };
            let b = gtk::Button::with_label(&seg.name);
            b.add_css_class("flat");
            b.set_tooltip_text(Some(&path.to_string_lossy()));
            let (w, po) = (Rc::downgrade(&self.0), popover.clone());
            b.connect_clicked(move |_| {
                po.popdown();
                let (w, path) = (w.clone(), path.clone());
                glib::idle_add_local_once(move || {
                    if let Some(p) = upgrade(&w) {
                        p.navigate(path, true, None);
                        p.focus_view();
                    }
                });
            });
            column.append(&b);
        }
        popover.set_parent(anchor);
        popover.connect_closed(crate::ui::unparent_later);
        popover.popup();
    }

    /// Test runs: open the filter and type this text.
    pub fn test_filter(&self, text: &str) {
        self.focus_filter();
        self.0.filter_entry.set_text(text);
    }

    pub fn focus_filter(&self) {
        self.0.filter_btn.set_active(true);
        self.0.filter_entry.grab_focus();
    }

    pub fn set_view(&self, name: &str) {
        match name {
            "symbole" => self.0.btn_grid.set_active(true),
            "baum" => self.0.btn_tree.set_active(true),
            _ => self.0.btn_list.set_active(true),
        }
    }

    /// Name column with fresh cells: needed after zooming and after switching list ↔ tree
    /// (otherwise the same entries would keep their old indentation and old triangles).
    fn rebuild_name_cells(&self) {
        let s = &self.0;
        let list = icon_label_factory(ZOOM_LIST[s.zoom.get()], false, Some((s.tree.clone(), s.tree_on.clone())));
        self.decorate(&list);
        s.columns[0].set_factory(Some(&list));
    }

    /// Tree view on/off: the selection then works on the expandable rows.
    fn use_tree(&self, on: bool) {
        let s = &self.0;
        if s.tree_on.get() == on {
            return;
        }
        s.tree_on.set(on); // before switching the model: the cells query it when redrawing
        if on {
            s.selection.set_model(Some(&s.tree));
        } else {
            s.selection.set_model(Some(&s.sorted));
        }
        self.rebuild_name_cells();
        self.update_status();
    }

    /// Right/left arrow in the tree view: expand/collapse a folder; left on a child goes to the parent folder.
    fn tree_key(&self, right: bool) -> bool {
        let s = &self.0;
        if !s.tree_on.get() {
            return false;
        }
        let bits = s.selection.selection();
        if bits.size() != 1 {
            return false;
        }
        let pos = bits.minimum();
        let Some(row) = s.tree.row(pos) else { return false };
        if right {
            if row.is_expandable() && !row.is_expanded() {
                row.set_expanded(true);
            } else if row.is_expanded() && pos + 1 < s.selection.n_items() {
                self.scroll_to(pos + 1, true); // into the first child
            }
        } else if row.is_expanded() {
            row.set_expanded(false);
        } else if let Some(parent) = row.parent() {
            for i in (0..pos).rev() {
                if s.tree.row(i).as_ref() == Some(&parent) {
                    self.scroll_to(i, true);
                    break;
                }
            }
        }
        true
    }

    pub fn toggle_hidden(&self) {
        let b = &self.0.btn_hidden;
        b.set_active(!b.is_active());
    }

    pub fn message(&self, text: &str) {
        self.0.status.set_text(text);
    }

    pub fn selected_items(&self) -> Vec<Entry> {
        let s = &self.0;
        let bits = s.selection.selection();
        let mut out = Vec::new();
        for i in 0..bits.size() {
            if let Some(obj) = s.selection.item(bits.nth(i as u32)) {
                let entry = item_of(&obj).entry.clone();
                out.push(entry);
            }
        }
        out
    }

    /// Typing: jump to the file (default) or filter the list.
    /// Navigating and searching are two different things – filtering is then on Ctrl+F.
    pub fn set_type_jump(&self, jump: bool) {
        let s = &self.0;
        s.type_jump.set(jump);
        if jump {
            s.filter_entry.set_key_capture_widget(None::<&gtk::Widget>);
            s.filter_entry.set_placeholder_text(Some(tr("Filter (Ctrl+F)")));
        } else {
            s.filter_entry.set_key_capture_widget(Some(&s.stack));
            s.filter_entry.set_placeholder_text(Some(tr("Filter – just start typing")));
        }
    }

    /// Jumps to the first entry whose name starts with what was typed (otherwise: contains it).
    /// What is typed within one second belongs together.
    fn type_ahead(&self, ch: char) {
        let s = &self.0;
        let now = std::time::Instant::now();
        let fresh = s.typed_at.get().is_none_or(|t| now.duration_since(t).as_millis() > 1000);
        s.typed_at.set(Some(now));
        if fresh {
            s.typed.borrow_mut().clear();
        }
        s.typed.borrow_mut().extend(ch.to_lowercase());
        let wanted = s.typed.borrow().clone();
        let n = s.selection.n_items();
        let names: Vec<String> = (0..n)
            .map(|i| {
                s.selection
                    .item(i)
                    .map(|o| {
                        let name = item_of(&o).entry.name.to_lowercase();
                        name
                    })
                    .unwrap_or_default()
            })
            .collect();
        let hit = names
            .iter()
            .position(|name| name.starts_with(&wanted))
            .or_else(|| names.iter().position(|name| name.contains(&wanted)));
        match hit {
            Some(i) => {
                s.selection.select_item(i as u32, true);
                self.scroll_to(i as u32, false);
                self.message(&trf("Jumping to “{text}”", &[("text", &wanted)]));
            }
            None => self.message(&trf("No name with “{text}”", &[("text", &wanted)])),
        }
    }

    /// Selects all entries whose name matches the pattern (in addition to the current selection).
    pub fn select_pattern(&self, pattern: &str) -> usize {
        let s = &self.0;
        let mut hits = 0;
        for i in 0..s.selection.n_items() {
            let Some(obj) = s.selection.item(i) else { continue };
            let hit = sort::glob_match(pattern, &item_of(&obj).entry.name);
            if hit {
                s.selection.select_item(i, false);
                hits += 1;
            }
        }
        hits
    }

    pub fn invert_selection(&self) {
        let s = &self.0;
        let n = s.selection.n_items();
        let current = s.selection.selection();
        let inverted = gtk::Bitset::new_range(0, n);
        inverted.difference(&current);
        s.selection.set_selection(&inverted, &gtk::Bitset::new_range(0, n));
    }

    pub fn select_all(&self) {
        self.0.selection.select_all();
    }

    /// Compute the size of all folders in this view in the background and fill them in one by one.
    pub fn compute_folder_sizes(&self) {
        use std::sync::atomic::Ordering;
        let s = &self.0;
        let ticket = s.size_ticket.fetch_add(1, Ordering::SeqCst) + 1;
        let mut index = std::collections::HashMap::new();
        let mut dirs = Vec::new();
        for i in 0..s.store.n_items() {
            let Some(obj) = s.store.item(i) else { continue };
            let item = item_of(&obj);
            if item.entry.is_dir && !item.sized {
                index.insert(item.entry.path.clone(), i);
                dirs.push(item.entry.path.clone());
            }
        }
        if dirs.is_empty() {
            return;
        }
        let total = dirs.len();
        let (tx, rx) = async_channel::unbounded::<(PathBuf, u64)>();
        let current = s.size_ticket.clone();
        std::thread::spawn(move || {
            for dir in dirs {
                if current.load(Ordering::SeqCst) != ticket {
                    return; // folder changed
                }
                let size = crate::kern::ops::total_size(&dir);
                if tx.send_blocking((dir, size)).is_err() {
                    return;
                }
            }
        });
        let w = Rc::downgrade(&self.0);
        glib::spawn_future_local(async move {
            let mut done = 0;
            while let Ok((dir, size)) = rx.recv().await {
                let Some(p) = upgrade(&w) else { return };
                if p.0.size_ticket.load(Ordering::SeqCst) != ticket {
                    return;
                }
                done += 1;
                p.0.dir_sizes.borrow_mut().insert(dir.clone(), size);
                if let Some(&i) = index.get(&dir) {
                    if let Some(obj) = p.0.store.item(i).and_downcast::<glib::BoxedAnyObject>() {
                        // only if the same folder is still there (the folder may have been re-read;
                        // then reading takes the size from the cache)
                        let same = obj.borrow::<Item>().entry.path == dir;
                        if same {
                            {
                                let mut item = obj.borrow_mut::<Item>();
                                item.entry.size = size;
                                item.sized = true;
                            }
                            p.0.store.items_changed(i, 1, 1); // redraw and re-sort
                        }
                    }
                }
                p.message(&trf("Folder sizes: {done} of {total} computed", &[("done", &done), ("total", &total)]));
            }
            if let Some(p) = upgrade(&w) {
                p.update_status();
            }
        });
    }

    /// Selection together with the content type.
    pub fn selected_typed(&self) -> Vec<(Entry, String)> {
        let s = &self.0;
        let bits = s.selection.selection();
        let mut out = Vec::new();
        for i in 0..bits.size() {
            if let Some(obj) = s.selection.item(bits.nth(i as u32)) {
                let item = item_of(&obj);
                let pair = (item.entry.clone(), item.content_type.clone());
                out.push(pair);
            }
        }
        out
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_items().into_iter().map(|e| e.path).collect()
    }

    pub fn navigate(&self, path: PathBuf, record: bool, select: Option<String>) {
        if !path.is_dir() {
            self.message(&trf("Folder not found: {path}", &[("path", &path.display())]));
            return;
        }
        let select = select.map(|name| path.join(name));
        self.open_location(Location::Dir(path), record, select.into_iter().collect());
    }

    /// Combined view: all files from all folders of the collection.
    pub fn open_collection(&self, name: String, record: bool) {
        if self.0.collections.borrow().get(&name).is_none() {
            self.message(&trf("Collection “{name}” no longer exists.", &[("name", &name)]));
            return;
        }
        self.open_location(Location::Collection(name), record, vec![]);
    }

    pub fn open_location(&self, location: Location, record: bool, select: Vec<PathBuf>) {
        let s = &self.0;
        let t0 = std::time::Instant::now();
        NAV_START.with(|n| n.set(Some(t0)));
        let current = self.location();
        let empty = current == Location::Dir(PathBuf::new());
        if record && current != location && !empty {
            s.back.borrow_mut().push(current);
            s.forward.borrow_mut().clear();
        }
        *s.location.borrow_mut() = location.clone();
        match &location {
            Location::Dir(p) => s.path_entry.set_text(&p.to_string_lossy()),
            Location::Collection(name) => s.path_entry.set_text(&format!("{}{name}", tr("Collection: "))),
            Location::Trash => s.path_entry.set_text(tr("Trash")),
        }
        let t_start = t0.elapsed();
        self.rebuild_crumbs(&location);
        self.show_crumbs();
        let t_crumbs = t0.elapsed();
        self.update_history_buttons();
        self.update_star();
        let t_star = t0.elapsed();
        // the trash shows where things came from in the “Location” column; a collection shows
        // the real folder as a second line under the name instead
        s.place_col.set_visible(matches!(location, Location::Trash));
        s.columns[2].set_title(Some(if location == Location::Trash { tr("Deleted") } else { tr("Modified") }));
        if !s.filter_entry.text().is_empty() {
            s.filter_entry.set_text("");
        }
        s.filter_btn.set_active(false); // a new folder starts unfiltered, field closed
        let t_before_watch = t0.elapsed();
        self.watch();
        let t_watch = t0.elapsed();
        s.thumbs.forget();
        s.dir_sizes.borrow_mut().clear();
        s.size_ticket.fetch_add(1, std::sync::atomic::Ordering::SeqCst); // discard a running computation
        self.load(select, true);
        let t_load = t0.elapsed();
        let callbacks = s.on_location.borrow().clone();
        for f in callbacks {
            f(&location);
        }
        let t_cb = t0.elapsed();
        if let Location::Dir(path) = location {
            let callback = s.on_navigated.borrow().clone();
            if let Some(f) = callback {
                f(path);
            }
        }
        if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
            eprintln!(
                "Navigate: before reading {} ms (path bar {} ms, star {} ms, watching {} ms), location callbacks {} ms, navigated callback {} ms",
                t_load.as_millis(),
                (t_crumbs - t_start).as_millis(),
                (t_star - t_crumbs).as_millis(),
                (t_watch - t_before_watch).as_millis(),
                (t_cb - t_load).as_millis(),
                (t0.elapsed() - t_cb).as_millis()
            );
        }
    }

    pub fn go_up(&self) {
        let Location::Dir(current) = self.location() else { return };
        if let Some(parent) = current.parent() {
            let came_from = current.file_name().map(|n| n.to_string_lossy().into_owned());
            self.navigate(parent.to_path_buf(), true, came_from);
        }
    }

    pub fn go_back(&self) {
        let previous = self.0.back.borrow_mut().pop();
        if let Some(location) = previous {
            let here = self.location();
            self.0.forward.borrow_mut().push(here);
            self.open_location(location, false, vec![]);
        }
    }

    pub fn go_forward(&self) {
        let next = self.0.forward.borrow_mut().pop();
        if let Some(location) = next {
            let here = self.location();
            self.0.back.borrow_mut().push(here);
            self.open_location(location, false, vec![]);
        }
    }

    fn update_history_buttons(&self) {
        let s = &self.0;
        s.btn_back.set_sensitive(!s.back.borrow().is_empty());
        s.btn_forward.set_sensitive(!s.forward.borrow().is_empty());
        // up only where there is a parent folder (not at “/”, not in a collection or the trash)
        let has_parent = matches!(&*s.location.borrow(), Location::Dir(p) if p.parent().is_some());
        s.btn_up.set_sensitive(has_parent);
    }

    /// Re-read, keep the selection.
    pub fn reload(&self) {
        let paths = self.selected_paths();
        self.load(paths, false);
    }

    /// Before deleting the selection: afterwards the entry that moves up into the place of the
    /// first deleted one is selected (as in Finder and Explorer).
    pub fn remember_position(&self) {
        let bits = self.0.selection.selection();
        if bits.size() > 0 {
            self.0.select_pos.set(Some(bits.minimum()));
        }
    }

    /// After deleting: read again; the entry at the remembered place gets the selection.
    pub fn reload_after_removal(&self) {
        self.load(Vec::new(), false);
    }

    /// Re-read and then select exactly this entry.
    pub fn reload_select(&self, path: PathBuf) {
        self.load(vec![path], false);
    }

    /// Opens the first selected item (folder: go into it, file: with the default application).
    pub fn open_selected(&self) {
        if let Some(e) = self.selected_items().into_iter().next() {
            self.open_entry(&e.path, e.is_dir);
        }
    }

    // ---- Settings per column ----

    /// `prefix`: e.g. “links” for the first tab, “links.2” for the second.
    pub fn save(&self, settings: &mut Settings, prefix: &str) {
        let s = &self.0;
        let key = |k: &str| format!("{prefix}.{k}");
        match self.location() {
            Location::Dir(p) => {
                settings.set(&key("pfad"), p.to_string_lossy());
                settings.set(&key("sammlung"), "");
            }
            Location::Collection(name) => settings.set(&key("sammlung"), name),
            Location::Trash => settings.set(&key("sammlung"), ""),
        }
        settings.set(&key("ort"), if self.is_trash() { "papierkorb" } else { "" });
        let view = if s.tree_on.get() {
            "baum".to_string()
        } else {
            s.stack.visible_child_name().map(|n| n.to_string()).unwrap_or_default()
        };
        settings.set(&key("ansicht"), view);
        settings.set(&key("versteckt"), if s.btn_hidden.is_active() { "1" } else { "0" });
        settings.set(&key("sortierung"), SORT_KEYS[s.sort_drop.selected() as usize % SORT_KEYS.len()]);
        settings.set(&key("absteigend"), if s.sort_desc.is_active() { "1" } else { "0" });
        settings.set(&key("vorschau"), if s.btn_preview.is_active() { "1" } else { "0" });
        settings.set(&key("farbe"), self.color());
        settings.set(&key("zoom"), s.zoom.get().to_string());
        // Columns: order after “name” (“-” = hidden) and widths
        let mut order = Vec::new();
        let mut widths = Vec::new();
        let cols = s.column_view.columns();
        for i in 0..cols.n_items() {
            let Some(col) = cols.item(i).and_downcast::<gtk::ColumnViewColumn>() else { continue };
            let id = col.id().map(|g| g.to_string()).unwrap_or_default();
            if col.fixed_width() > 0 {
                widths.push(format!("{id}:{}", col.fixed_width()));
            }
            if id == "name" {
                continue;
            }
            // “ort” (location) is shown by the view itself (collection, trash)
            let hidden = id != "ort" && !col.is_visible();
            order.push(if hidden { format!("-{id}") } else { id });
        }
        settings.set(&key("spalten"), order.join(","));
        settings.set(&key("breiten"), widths.join(","));
    }

    pub fn restore(&self, settings: &Settings, prefix: &str, fallback: PathBuf) {
        let s = &self.0;
        let key = |k: &str| format!("{prefix}.{k}");
        if let Some(order) = settings.get(&key("spalten")) {
            apply_column_order(&s.column_view, order);
        }
        if let (true, Some(names)) = (prefix == "links", std::env::var("YOTUN_FILES_TEST_BAUM").ok()) {
            // Test run: YOTUN_FILES_TEST_BAUM=a/b expands folders, YOTUN_FILES_TEST_DANACH=liste/baum switches the view afterwards
            let tree = s.tree.clone();
            let mut n = 0u64;
            for name in names.split('/').map(String::from) {
                let tree = tree.clone();
                glib::timeout_add_local_once(Duration::from_millis(1200 + 800 * n), move || {
                    for i in 0..tree.n_items() {
                        let Some(row) = tree.row(i) else { continue };
                        if row.item().map(|o| item_of(&o).entry.name == name).unwrap_or(false) {
                            row.set_expanded(true);
                            break;
                        }
                    }
                });
                n += 1;
            }
            if let Ok(view) = std::env::var("YOTUN_FILES_TEST_DANACH") {
                let w = Rc::downgrade(&self.0);
                glib::timeout_add_local_once(Duration::from_millis(1200 + 800 * n), move || {
                    if let Some(p) = upgrade(&w) {
                        p.set_view(&view);
                    }
                });
            }
        }
        if let Some(widths) = settings.get(&key("breiten")) {
            for part in widths.split(',') {
                let Some((id, w)) = part.split_once(':') else { continue };
                if let (Some(col), Ok(w)) = (column_by_id(&s.column_view, id), w.parse::<i32>()) {
                    col.set_fixed_width(w.max(40));
                }
            }
        }
        s.btn_hidden.set_active(settings.get(&key("versteckt")) == Some("1"));
        self.set_view(settings.get(&key("ansicht")).unwrap_or("liste"));
        if let Some(i) = settings
            .get(&key("sortierung"))
            .and_then(|k| SORT_KEYS.iter().position(|x| *x == k))
        {
            s.sort_drop.set_selected(i as u32);
        }
        s.sort_desc.set_active(settings.get(&key("absteigend")) == Some("1"));
        s.btn_preview.set_active(settings.get(&key("vorschau")) == Some("1"));
        self.set_color(settings.get(&key("farbe")).unwrap_or("keine"));
        if let Some(z) = settings.get(&key("zoom")).and_then(|z| z.parse::<usize>().ok()) {
            if z != ZOOM_DEFAULT {
                self.set_zoom(z);
            }
        }
        if settings.get(&key("ort")) == Some("papierkorb") {
            self.open_location(Location::Trash, false, vec![]);
            return;
        }
        let collection = settings
            .get(&key("sammlung"))
            .filter(|n| !n.is_empty() && s.collections.borrow().get(n).is_some());
        if let Some(name) = collection {
            self.open_collection(name.to_string(), false);
            return;
        }
        let path = settings
            .get(&key("pfad"))
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or(fallback);
        self.navigate(path, false, None);
    }

    // ---- internal ----

    /// One click on an entry: opens it if the setting allows that for its kind.
    fn single_click(&self, pos: u32) {
        let Some(obj) = self.0.selection.item(pos) else { return };
        let is_dir = item_of(&obj).entry.is_dir;
        if self.0.click_opens.get().opens(is_dir) {
            self.0.single_opened.set(Some(std::time::Instant::now()));
            self.activate_position(pos);
        }
    }

    /// True right after a single click opened something (within the double-click time).
    fn just_opened_by_click(&self) -> bool {
        let Some(at) = self.0.single_opened.get() else { return false };
        let ms = gtk::Settings::default().map(|s| s.gtk_double_click_time()).unwrap_or(400).max(250) as u128;
        at.elapsed().as_millis() <= ms + 100
    }

    fn activate_position(&self, pos: u32) {
        let Some(obj) = self.0.selection.item(pos) else { return };
        let (path, is_dir) = {
            let item = item_of(&obj);
            (item.entry.path.clone(), item.entry.is_dir)
        };
        self.open_entry(&path, is_dir);
    }

    fn open_entry(&self, path: &Path, is_dir: bool) {
        let archive = path.file_name().is_some_and(|n| crate::kern::archive::kind_of(&n.to_string_lossy()).is_some());
        if is_dir {
            self.navigate(path.to_path_buf(), true, None);
        } else if archive {
            // an archive opens like a folder: look inside first, unpack later (right-click)
            let Some(window) = self.root().root().and_downcast::<gtk::Window>() else { return };
            let me = self.clone();
            platform::open_archive_as_folder(path, &window, move |result| match result {
                Ok(inside) => me.navigate(inside, true, None),
                Err(e) => me.message(&e),
            });
        } else if let Err(e) = platform::open_default(path) {
            self.message(&trf("Opening failed: {error}", &[("error", &e)]));
        }
    }

    fn apply_sort(&self) {
        let s = &self.0;
        if s.syncing.get() {
            return;
        }
        let col = &s.columns[s.sort_drop.selected() as usize % s.columns.len()];
        let order = if s.sort_desc.is_active() {
            gtk::SortType::Descending
        } else {
            gtk::SortType::Ascending
        };
        s.syncing.set(true);
        s.column_view.sort_by_column(Some(col), order);
        s.syncing.set(false);
    }

    fn sync_sort_widgets(&self) {
        let s = &self.0;
        if s.syncing.get() {
            return;
        }
        let Some(sorter) = s.column_view.sorter().and_downcast::<gtk::ColumnViewSorter>() else {
            return;
        };
        let Some(col) = sorter.primary_sort_column() else { return };
        let Some(i) = s.columns.iter().position(|c| *c == col) else { return };
        s.syncing.set(true);
        s.sort_drop.set_selected(i as u32);
        s.sort_desc.set_active(sorter.primary_sort_order() == gtk::SortType::Descending);
        s.syncing.set(false);
    }

    fn watch(&self) {
        let s = &self.0;
        let mut monitors = Vec::new();
        for dir in self.shown_dirs() {
            let Ok(monitor) = gio::File::for_path(&dir).monitor(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
            else {
                continue;
            };
            let w = Rc::downgrade(&self.0);
            monitor.connect_changed(move |_, _, _, _| {
                if let Some(p) = upgrade(&w) {
                    p.schedule_reload();
                }
            });
            monitors.push(monitor);
        }
        *s.monitors.borrow_mut() = monitors;
    }

    /// Reload changes in the folder in batches (at most every 250 ms).
    fn schedule_reload(&self) {
        let s = &self.0;
        if s.reload_pending.replace(true) {
            return;
        }
        let w = Rc::downgrade(&self.0);
        glib::timeout_add_local_once(Duration::from_millis(250), move || {
            if let Some(p) = upgrade(&w) {
                p.0.reload_pending.set(false);
                p.reload();
            }
        });
    }

    /// Reads the folder in a background thread so slow network drives do not block.
    fn load(&self, select: Vec<PathBuf>, scroll_top: bool) {
        let s = &self.0;
        let ticket = s.ticket.get() + 1;
        s.ticket.set(ticket);
        let dirs = self.shown_dirs();
        let in_trash = self.is_trash();
        let with_git = s.opt_git.get();
        let started = std::time::Instant::now();
        // Establish the view's order already in the background: the UI then sorts an already
        // sorted list in one pass instead of with millions of single comparisons.
        let sort_by = SORT_KEYS[s.sort_drop.selected() as usize % SORT_KEYS.len()];
        let descending = s.sort_desc.is_active();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            // network drive: do not read file contents, go by the name only
            let remote = dirs.iter().any(|d| platform::is_remote(d));
            // For a collection, whatever is readable counts; an error only if nothing worked at all.
            let mut items = Vec::new();
            let mut errors = Vec::new();
            let mut origins = std::collections::HashMap::new();
            // Git signs (local only, not in the trash)
            let repos: Vec<crate::kern::git::Repo> = if remote || in_trash || !with_git {
                Vec::new()
            } else {
                let mut seen = Vec::new();
                dirs.iter()
                    .filter_map(|d| crate::kern::git::status(d))
                    .filter(|r| {
                        let new = !seen.contains(&r.root);
                        seen.push(r.root.clone());
                        new
                    })
                    .collect()
            };
            if in_trash {
                match crate::kern::trash::list(&platform::trash_dir()) {
                    Ok(list) => {
                        for t in list {
                            let Ok(mut e) = entry::stat(&t.file) else { continue };
                            // the original name is shown
                            if let Some(name) = t.origin.as_ref().and_then(|o| o.file_name()) {
                                e.name = name.to_string_lossy().into_owned();
                            }
                            // in the trash the date column shows the deletion date
                            if let Some(d) = t.deleted.as_deref().and_then(|d| {
                                glib::DateTime::from_iso8601(d, Some(&glib::TimeZone::local())).ok()
                            }) {
                                e.modified = Some(d.to_unix());
                            }
                            let content_type = if e.is_dir {
                                "inode/directory".to_string()
                            } else {
                                platform::content_type_ext(&e.path, e.size, true)
                            };
                            if let Some(o) = t.origin {
                                origins.insert(e.path.clone(), o);
                            }
                            let key = sort::NaturalKey::new(&e.name);
                            items.push((e, content_type, key));
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // nothing deleted yet
                    Err(e) => errors.push(trf("Trash: {error}", &[("error", &e)])),
                }
            }
            for dir in dirs.iter().filter(|_| !in_trash) {
                // a single file in a collection: the file itself
                if dir.is_file() {
                    if let Ok(e) = entry::stat(dir) {
                        let content_type = platform::content_type_ext(&e.path, e.size, !remote);
                        let key = sort::NaturalKey::new(&e.name);
                        items.push((e, content_type, key));
                    }
                    continue;
                }
                match entry::read_dir(dir) {
                    Ok(list) => items.extend(list.into_iter().map(|e| {
                        let content_type = if e.is_dir {
                            "inode/directory".to_string()
                        } else {
                            platform::content_type_ext(&e.path, e.size, !remote)
                        };
                        let key = sort::NaturalKey::new(&e.name);
                        (e, content_type, key)
                    })),
                    Err(e) => errors.push(format!("{}: {e}", dir.display())),
                }
            }
            items.sort_by(|a, b| {
                let column = presort(a, b, sort_by);
                b.0.is_dir.cmp(&a.0.is_dir).then(if descending { column.reverse() } else { column })
            });
            let result = if items.is_empty() && !errors.is_empty() {
                Err(errors.join(" · "))
            } else {
                let mut git = std::collections::HashMap::new();
                for (e, _, _) in &items {
                    if let Some(st) = repos.iter().find(|r| e.path.starts_with(&r.root)).and_then(|r| r.state_of(&e.path, e.is_dir)) {
                        git.insert(e.path.clone(), st);
                    }
                }
                let summary = (repos.len() == 1).then(|| repos[0].summary());
                Ok((items, remote, origins, git, summary, std::sync::Arc::new(repos)))
            };
            let _ = tx.send_blocking(result);
        });
        let w = Rc::downgrade(&self.0);
        glib::spawn_future_local(async move {
            let Ok(result) = rx.recv().await else { return };
            let Some(p) = upgrade(&w) else { return };
            if p.0.ticket.get() != ticket {
                return; // moved somewhere else in the meantime
            }
            let read = started.elapsed();
            match result {
                Ok((items, remote, origins, git, summary, repos)) => {
                    *p.0.tree_repos.borrow_mut() = repos;
                    *p.0.origins.borrow_mut() = origins;
                    *p.0.git_states.borrow_mut() = git;
                    *p.0.git_summary.borrow_mut() = summary;
                    // no thumbnails over the network – they would download every file
                    let thumbs = if remote { p.0.opt_thumbs_remote.get() } else { p.0.opt_thumbs.get() };
                    p.0.thumbs.set_enabled(thumbs);
                    let count = items.len();
                    p.fill(items, select, scroll_top);
                    if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
                        // the time until the next frame has been painted completely
                        if let Some(clock) = p.0.column_view.frame_clock() {
                            let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
                            let h2 = handler.clone();
                            let c2 = clock.clone();
                            *handler.borrow_mut() = Some(clock.connect_after_paint(move |_| {
                                if let Some(t) = NAV_START.with(|n| n.take()) {
                                    eprintln!("  painted after navigating: {} ms", t.elapsed().as_millis());
                                }
                                if let Some(id) = h2.borrow_mut().take() {
                                    c2.disconnect(id);
                                }
                            }));
                        }
                        eprintln!(
                            "Folder read: {count} entries, reading {} ms, displaying {} ms",
                            read.as_millis(),
                            (started.elapsed() - read).as_millis()
                        );
                    }
                }
                Err(e) => {
                    p.0.no_access.set(true);
                    p.0.store.remove_all();
                    p.message(&trf("No access: {error}", &[("error", &e)]));
                    p.update_empty_hint();
                }
            }
        });
    }

    fn fill(&self, items: Vec<(Entry, String, sort::NaturalKey)>, select: Vec<PathBuf>, scroll_top: bool) {
        let s = &self.0;
        s.no_access.set(false);
        let in_collection = self.collection_name().is_some();
        let objects: Vec<glib::BoxedAnyObject> = items
            .into_iter()
            .map(|(mut entry, content_type, sort_key)| {
                let place = if in_collection { entry.path.parent().map(tilde) } else { None };
                let known = if entry.is_dir { s.dir_sizes.borrow().get(&entry.path).copied() } else { None };
                if let Some(size) = known {
                    entry.size = size;
                }
                let origin = s.origins.borrow().get(&entry.path).cloned();
                let git = s.git_states.borrow().get(&entry.path).copied();
                glib::BoxedAnyObject::new(Item { entry, content_type, sized: known.is_some(), sort_key, origin, git, place })
            })
            .collect();
        // Tree view: when reloading the same location, remember the expanded folders and open them again
        let here = self.location();
        let same = s.last_filled.borrow().as_ref() == Some(&here);
        {
            let mut wanted = s.tree_wanted.borrow_mut();
            wanted.clear();
            if same && s.tree_on.get() {
                for i in 0..s.tree.n_items() {
                    let Some(row) = s.tree.row(i) else { continue };
                    if row.is_expanded() {
                        if let Some(obj) = row.item() {
                            wanted.insert(item_of(&obj).entry.path.clone());
                        }
                    }
                }
            }
        }
        *s.last_filled.borrow_mut() = Some(here);
        // Same place read again (after deleting, renaming, a change on disk): only reconcile –
        // gone entries leave, new ones come, changed ones are replaced; everything else stays
        // where it is (no redraw of the whole list, scroll position and selection stay)
        if same && s.store.n_items() > 0 {
            let mut fresh: std::collections::HashMap<PathBuf, glib::BoxedAnyObject> =
                objects
                    .into_iter()
                    .map(|o| {
                        let path = o.borrow::<Item>().entry.path.clone();
                        (path, o)
                    })
                    .collect();
            let mut i = s.store.n_items();
            while i > 0 {
                i -= 1;
                let Some(old) = s.store.item(i) else { continue };
                let path = item_of(&old).entry.path.clone();
                match fresh.remove(&path) {
                    None => s.store.remove(i),
                    Some(new) => {
                        if !same_item(&item_of(&old), &new.borrow::<Item>()) {
                            s.store.splice(i, 1, &[new]);
                        }
                    }
                }
            }
            if !fresh.is_empty() {
                let rest: Vec<glib::BoxedAnyObject> = fresh.into_values().collect();
                s.store.splice(s.store.n_items(), 0, &rest);
            }
            self.select_when_ready(select, false);
            return;
        }
        let t_objects = std::time::Instant::now();
        s.store.splice(0, s.store.n_items(), &objects);
        if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
            eprintln!("  inserting (filter, sort, draw): {} ms", t_objects.elapsed().as_millis());
        }

        let wanted: HashSet<PathBuf> = select.into_iter().collect();
        // Filtering and sorting run incrementally – select only once the list is complete
        if s.filtered.pending() > 0 || s.sorted.pending() > 0 {
            let w = Rc::downgrade(&self.0);
            let wanted: Vec<PathBuf> = wanted.into_iter().collect();
            glib::timeout_add_local_once(Duration::from_millis(30), move || {
                if let Some(p) = upgrade(&w) {
                    p.select_when_ready(wanted, scroll_top);
                }
            });
            self.update_status();
            return;
        }
        self.select_when_ready(wanted.into_iter().collect(), scroll_top);
    }

    fn select_when_ready(&self, select: Vec<PathBuf>, scroll_top: bool) {
        let s = &self.0;
        if s.filtered.pending() > 0 || s.sorted.pending() > 0 {
            let w = Rc::downgrade(&self.0);
            glib::timeout_add_local_once(Duration::from_millis(30), move || {
                if let Some(p) = upgrade(&w) {
                    p.select_when_ready(select, scroll_top);
                }
            });
            return;
        }
        let wanted: HashSet<PathBuf> = select.into_iter().collect();
        let mut first = None;
        // after deleting: the entry that now stands where the first deleted one was
        if let Some(pos) = s.select_pos.take() {
            let n = s.selection.n_items();
            if wanted.is_empty() && n > 0 {
                let pos = pos.min(n - 1);
                s.selection.select_item(pos, true);
                self.scroll_to(pos, false);
                self.update_status();
                return;
            }
        }
        if !wanted.is_empty() {
            s.selection.unselect_all();
            for i in 0..s.selection.n_items() {
                let Some(obj) = s.selection.item(i) else { continue };
                let hit = wanted.contains(&item_of(&obj).entry.path);
                if hit {
                    s.selection.select_item(i, false);
                    first.get_or_insert(i);
                }
            }
        }
        match first {
            Some(i) => self.scroll_to(i, false),
            None if scroll_top && s.selection.n_items() > 0 => self.scroll_to(0, true),
            None => {}
        }
        self.update_status();
    }

    fn scroll_to(&self, pos: u32, select: bool) {
        let s = &self.0;
        let flags = if select {
            gtk::ListScrollFlags::FOCUS | gtk::ListScrollFlags::SELECT
        } else {
            gtk::ListScrollFlags::FOCUS
        };
        s.column_view.scroll_to(pos, None::<&gtk::ColumnViewColumn>, flags, None);
        s.grid.scroll_to(pos, flags, None);
    }

    /// Shown when the list has nothing to show: empty folder, only hidden files, nothing matches
    /// the filter, no access.
    fn update_empty_hint(&self) {
        let s = &self.0;
        let shown = s.selection.n_items();
        if shown > 0 || s.filtered.pending() > 0 || s.sorted.pending() > 0 {
            s.empty_hint.set_visible(false);
            return;
        }
        let text = if s.no_access.get() {
            tr("This folder cannot be read.")
        } else if s.store.n_items() == 0 {
            match self.location() {
                Location::Trash => tr("The trash is empty."),
                Location::Collection(_) => tr("This collection is empty."),
                Location::Dir(_) => tr("This folder is empty."),
            }
        } else if !s.filter_entry.text().is_empty() {
            tr("Nothing matches the filter.")
        } else {
            tr("Only hidden files here – Ctrl+H shows them.")
        };
        s.empty_hint.set_text(text);
        s.empty_hint.set_visible(true);
    }

    fn update_status(&self) {
        let s = &self.0;
        let count = s.selection.n_items();
        let bits = s.selection.selection();
        let selected = bits.size();
        let empty_collection = self.collection_name().is_some() && self.shown_dirs().is_empty();
        let text = if empty_collection {
            tr("Collection without folders – right-click the collection in the sidebar to add one").to_string()
        } else if selected == 0 {
            trf("{count} items", &[("count", &count)])
        } else {
            let mut bytes = 0;
            for i in 0..selected {
                if let Some(obj) = s.selection.item(bits.nth(i as u32)) {
                    let item = item_of(&obj);
                    if !item.entry.is_dir || item.sized {
                        bytes += item.entry.size;
                    }
                }
            }
            trf("{selected} of {count} selected · {size}", &[("selected", &selected), ("count", &count), ("size", &format::size(bytes))])
        };
        let text = match s.git_summary.borrow().as_ref() {
            Some(g) => format!("{text}   ·   Git: {g}"),
            None => text,
        };
        s.status.set_text(&text);
    }
}

// ---- Helpers ----

/// The same comparisons as the column sorters (for presorting in the background).
fn presort(a: &(Entry, String, sort::NaturalKey), b: &(Entry, String, sort::NaturalKey), by: &str) -> std::cmp::Ordering {
    match by {
        "groesse" => a.0.size.cmp(&b.0.size).then_with(|| a.2.cmp(&b.2)),
        "geaendert" => a.0.modified.cmp(&b.0.modified),
        "art" => a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)),
        _ => a.2.cmp(&b.2),
    }
}

type ContextHook = Rc<dyn Fn(Option<u32>, gtk::Widget, f64, f64)>;

/// Drag from every cell; dropping on a folder puts things into it.
fn add_drag_and_drop(factory: &gtk::SignalListItemFactory, pane: Weak<State>) {
    factory.connect_setup(move |_, li| {
        let Some(li) = li.downcast_ref::<gtk::ListItem>() else { return };
        let Some(cell) = li.child() else { return };
        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
        // Before the list's rubber band: dragging on an entry always drags the entry;
        // the rubber band is still available on empty space (as in Finder).
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (item, w) = (li.downgrade(), pane.clone());
        drag.connect_prepare(move |_, _, _| {
            let (li, p) = (item.upgrade()?, upgrade(&w)?);
            let pos = li.position();
            if pos == gtk::INVALID_LIST_POSITION {
                return None;
            }
            p.drag_content(pos)
        });
        cell.add_controller(drag);
        cell.add_controller(drop_target(pane.clone(), Some(li.downgrade())));
    });
}

/// Drop target. With `row`: only folders accept (dropping into them), otherwise the whole column.
/// As in Finder: same drive = move, different drive = copy; Ctrl forces copying,
/// Shift forces moving.
fn drop_target(pane: Weak<State>, row: Option<glib::WeakRef<gtk::ListItem>>) -> gtk::DropTarget {
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY | gdk::DragAction::MOVE);
    target.set_preload(true);
    let dir_of = {
        let (pane, row) = (pane.clone(), row.clone());
        Rc::new(move || -> Option<PathBuf> {
            match &row {
                Some(r) => {
                    let li = r.upgrade()?;
                    let obj = li.item()?;
                    let item = item_of(&obj);
                    let dir = item.entry.is_dir.then(|| item.entry.path.clone());
                    dir
                }
                None => upgrade(&pane)?.target_dir(),
            }
        })
    };
    let d = dir_of.clone();
    target.connect_accept(move |_, _| d().is_some());

    let sources_of = |t: &gtk::DropTarget| -> Vec<PathBuf> {
        t.value()
            .and_then(|v| v.get::<gdk::FileList>().ok())
            .map(|l| l.files().iter().filter_map(|f| f.path()).collect())
            .unwrap_or_default()
    };
    let d = dir_of.clone();
    target.connect_motion(move |t, _, _| {
        let Some(dir) = d() else { return gdk::DragAction::empty() };
        let sources = sources_of(t);
        // onto itself or back into its own folder: do nothing
        if sources.iter().any(|s| *s == dir || s.parent() == Some(dir.as_path())) {
            return gdk::DragAction::empty();
        }
        let mods = t.current_event_state();
        if mods.contains(gdk::ModifierType::CONTROL_MASK) {
            gdk::DragAction::COPY
        } else if mods.contains(gdk::ModifierType::SHIFT_MASK) {
            gdk::DragAction::MOVE
        } else if sources.first().is_some_and(|s| platform::same_device(s, &dir)) {
            gdk::DragAction::MOVE
        } else {
            gdk::DragAction::COPY
        }
    });
    let d = dir_of;
    target.connect_drop(move |t, value, _, _| {
        let (Some(dir), Some(p)) = (d(), upgrade(&pane)) else { return false };
        let Ok(list) = value.get::<gdk::FileList>() else { return false };
        let sources: Vec<PathBuf> = list.files().iter().filter_map(|f| f.path()).collect();
        if sources.is_empty() || sources.iter().any(|s| *s == dir || s.parent() == Some(dir.as_path())) {
            return false;
        }
        let mods = t.current_event_state();
        let copy = if mods.contains(gdk::ModifierType::CONTROL_MASK) {
            true
        } else if mods.contains(gdk::ModifierType::SHIFT_MASK) {
            false
        } else {
            !platform::same_device(&sources[0], &dir)
        };
        let callback = p.0.on_drop.borrow().clone();
        if let Some(f) = callback {
            f(copy, sources, dir);
        }
        true
    });
    target
}

/// Attaches a right-click to every cell that passes on the entry's position.
fn add_context_gesture(factory: &gtk::SignalListItemFactory, hook: ContextHook) {
    factory.connect_setup(move |_, li| {
        let Some(li) = li.downcast_ref::<gtk::ListItem>() else { return };
        let Some(cell) = li.child() else { return };
        let click = gtk::GestureClick::builder().button(3).build();
        let (hook, item, target) = (hook.clone(), li.downgrade(), cell.downgrade());
        click.connect_pressed(move |g, _, x, y| {
            let (Some(li), Some(cell)) = (item.upgrade(), target.upgrade()) else { return };
            let pos = li.position();
            if pos == gtk::INVALID_LIST_POSITION {
                return;
            }
            g.set_state(gtk::EventSequenceState::Claimed); // not the empty space as well
            hook(Some(pos), cell, x, y);
        });
        cell.add_controller(click);
    });
}

/// What a single click opens; everything else opens with a double click (or Enter).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClickOpens {
    Nothing,
    Folders,
    Files,
    Both,
}

impl ClickOpens {
    /// From the stored setting; an old “einfachklick=1” counts as “both”.
    pub fn from_setting(value: Option<&str>, old_single_click: bool) -> Self {
        match value {
            Some("doppelklick") => Self::Nothing,
            Some("ordner") => Self::Folders,
            Some("dateien") => Self::Files,
            Some("beides") => Self::Both,
            _ if old_single_click => Self::Both,
            _ => Self::Folders,
        }
    }

    pub fn opens(self, is_dir: bool) -> bool {
        match self {
            Self::Nothing => false,
            Self::Folders => is_dir,
            Self::Files => !is_dir,
            Self::Both => true,
        }
    }
}

/// A plain left click on an entry (no Ctrl/Shift, not a double click, not on the tree's arrow)
/// passes its position on; whether that opens anything decides `Pane::single_click`.
fn add_open_click(factory: &gtk::SignalListItemFactory, pane: Weak<State>) {
    factory.connect_setup(move |_, li| {
        let Some(li) = li.downcast_ref::<gtk::ListItem>() else { return };
        let Some(cell) = li.child() else { return };
        let click = gtk::GestureClick::builder().button(1).build();
        let (pane, item, target) = (pane.clone(), li.downgrade(), cell.downgrade());
        click.connect_released(move |g, n_press, x, y| {
            if n_press != 1 {
                return;
            }
            let mods = g.current_event_state();
            if mods.intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK) {
                return;
            }
            let (Some(li), Some(cell)) = (item.upgrade(), target.upgrade()) else { return };
            // the arrow in front of a folder in the tree view only folds it open or shut
            let mut hit = cell.pick(x, y, gtk::PickFlags::DEFAULT);
            while let Some(w) = hit {
                if w.css_name() == "expander" {
                    return;
                }
                if w == cell {
                    break;
                }
                hit = w.parent();
            }
            let pos = li.position();
            if pos == gtk::INVALID_LIST_POSITION {
                return;
            }
            if let Some(p) = upgrade(&pane) {
                p.single_click(pos);
            }
        });
        cell.add_controller(click);
    });
}

/// Dragging the border between two columns changes only these two: the left one grows by what
/// the right one loses (GTK would otherwise take it from the stretching name
/// column). The name column keeps its minimum and takes up the rest of the width; dragging its own
/// border changes the name and its right neighbour. The last column's right border has no
/// neighbour and behaves as before.
const NAME_MIN: i32 = 220;
const COLUMN_MIN: i32 = 40;

fn link_neighbour_widths(view: &gtk::ColumnView) {
    let pressed = Rc::new(Cell::new(false));
    let fresh = Rc::new(Cell::new(true));
    let legacy = gtk::EventControllerLegacy::new();
    legacy.set_propagation_phase(gtk::PropagationPhase::Capture);
    {
        let (pressed, fresh) = (pressed.clone(), fresh.clone());
        legacy.connect_event(move |_, ev| {
            match ev.event_type() {
                gtk::gdk::EventType::ButtonPress => {
                    pressed.set(true);
                    fresh.set(true);
                }
                gtk::gdk::EventType::ButtonRelease => pressed.set(false),
                _ => {}
            }
            glib::Propagation::Proceed
        });
    }
    view.add_controller(legacy);
    // last known width per column (for the name column: its displayed width during a drag)
    let known: Rc<RefCell<HashMap<String, i32>>> = Rc::default();
    let busy = Rc::new(Cell::new(false));
    // widths set here: GTK may report them only later (after the drag step), they must not count
    // as a drag of their own
    let expect: Rc<RefCell<HashMap<String, i32>>> = Rc::default();
    let cols = view.columns();
    for i in 0..cols.n_items() {
        let Some(col) = cols.item(i).and_downcast::<gtk::ColumnViewColumn>() else { continue };
        let id = col.id().map(|g| g.to_string()).unwrap_or_default();
        known.borrow_mut().insert(id.clone(), col.fixed_width());
        let (known, busy, pressed, fresh, weak) = (known.clone(), busy.clone(), pressed.clone(), fresh.clone(), view.downgrade());
        let expect = expect.clone();
        col.connect_fixed_width_notify(move |c| {
            let new = c.fixed_width();
            if expect.borrow().get(&id) == Some(&new) {
                expect.borrow_mut().remove(&id);
                return;
            }
            if busy.get() {
                return;
            }
            let Some(view) = weak.upgrade() else { return };
            if !pressed.get() {
                known.borrow_mut().insert(id.clone(), new);
                return;
            }
            let cols = view.columns();
            let order: Vec<gtk::ColumnViewColumn> = (0..cols.n_items())
                .filter_map(|i| cols.item(i).and_downcast::<gtk::ColumnViewColumn>())
                .filter(|c| c.is_visible())
                .collect();
            let Some(pos) = order.iter().position(|o| o == c) else { return };
            let Some(next) = order.get(pos + 1).cloned() else {
                known.borrow_mut().insert(id.clone(), new);
                return;
            };
            let is_name = c.expands();
            let old = if is_name {
                let stored = known.borrow().get(&id).copied();
                match (fresh.replace(false), stored) {
                    (false, Some(w)) => w,
                    // start of a drag: the name column is as wide as what the others leave free
                    _ => {
                        let others: i32 = order.iter().filter(|o| *o != c).map(|o| o.fixed_width().max(0)).sum();
                        (view.width() - others).max(NAME_MIN)
                    }
                }
            } else {
                known.borrow().get(&id).copied().unwrap_or(new)
            };
            let next_old = next.fixed_width();
            let mut delta = new - old;

            if next_old - delta < COLUMN_MIN {
                delta = next_old - COLUMN_MIN;
            }
            let min_self = if is_name { NAME_MIN } else { COLUMN_MIN };
            if old + delta < min_self {
                delta = min_self - old;
            }
            let next_id = next.id().map(|g| g.to_string()).unwrap_or_default();
            busy.set(true);
            expect.borrow_mut().insert(next_id.clone(), next_old - delta);
            next.set_fixed_width(next_old - delta);
            if is_name {
                // the name keeps stretching: its width is whatever the others leave free
                expect.borrow_mut().insert(id.clone(), NAME_MIN);
                c.set_fixed_width(NAME_MIN);
            } else if old + delta != new {
                expect.borrow_mut().insert(id.clone(), old + delta);
                c.set_fixed_width(old + delta);
            }
            busy.set(false);
            let mut k = known.borrow_mut();
            k.insert(next_id, next_old - delta);
            k.insert(id.clone(), old + delta);
        });
    }
}

fn upgrade(w: &Weak<State>) -> Option<Pane> {
    w.upgrade().map(Pane)
}

fn with(w: &Weak<State>, f: impl Fn(Pane) + 'static) -> impl Fn(&gtk::Button) + 'static {
    let w = w.clone();
    move |_| {
        if let Some(p) = upgrade(&w) {
            f(p)
        }
    }
}

fn with_arg<T>(w: &Weak<State>, f: impl Fn(Pane) + 'static) -> impl Fn(&T) + 'static {
    let w = w.clone();
    move |_| {
        if let Some(p) = upgrade(&w) {
            f(p)
        }
    }
}

fn format_date(secs: Option<i64>) -> String {
    secs.and_then(|s| glib::DateTime::from_unix_local(s).ok())
        .and_then(|d| d.format(&format::date_time_pattern("  ")).ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Cell with icon and name – for the name column (small) and the icon view (large).
/// For the name column: tree model and “tree view on?” – then an expander triangle precedes the name.
type TreeCells = Option<(gtk::TreeListModel, Rc<Cell<bool>>)>;

/// The cell with icon and name – in the name column possibly wrapped in an expander.
fn name_cell(li: &gtk::ListItem) -> Option<gtk::Box> {
    let child = li.child()?;
    if let Some(expander) = child.downcast_ref::<gtk::TreeExpander>() {
        return expander.child().and_downcast::<gtk::Box>();
    }
    child.downcast::<gtk::Box>().ok()
}

fn icon_label_factory(icon_size: i32, vertical: bool, tree: TreeCells) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let with_tree = tree.is_some();
    factory.connect_setup(move |_, li| {
        let orientation = if vertical { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal };
        let cell = gtk::Box::new(orientation, if vertical { 4 } else { 8 });
        let image = gtk::Image::new();
        image.set_pixel_size(icon_size);
        let label = gtk::Label::builder().ellipsize(pango::EllipsizeMode::Middle).build();
        if vertical {
            cell.set_size_request((icon_size + 48).max(96), -1);
            label.set_wrap(true);
            label.set_wrap_mode(pango::WrapMode::WordChar);
            label.set_lines(2);
            label.set_justify(gtk::Justification::Center);
            label.set_max_width_chars(14);
        } else {
            label.set_xalign(0.0);
        }
        cell.append(&image);
        // name, below it (only in a collection's combined view, list and tree) the real folder
        let texts = gtk::Box::new(gtk::Orientation::Vertical, 0);
        texts.set_valign(gtk::Align::Center);
        texts.set_hexpand(!vertical);
        texts.append(&label);
        let place = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::Start).build();
        place.add_css_class("herkunft");
        place.set_visible(false);
        if !vertical {
            texts.append(&place);
        }
        cell.append(&texts);
        // Git sign after the name (only visible in Git projects)
        let badge = gtk::Label::new(None);
        badge.add_css_class("gitzeichen");
        badge.set_visible(false);
        cell.append(&badge);
        let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
        if with_tree {
            let expander = gtk::TreeExpander::new();
            expander.set_child(Some(&cell));
            li.set_child(Some(&expander));
        } else {
            li.set_child(Some(&cell));
        }
    });
    factory.connect_bind(move |_, li| {
        let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
        if let (Some((model, on)), Some(expander)) = (&tree, li.child().and_downcast::<gtk::TreeExpander>()) {
            // only in the tree view: row with depth and triangle; otherwise flat without indent
            let row = if on.get() { model.row(li.position()) } else { None };
            expander.set_indent_for_icon(row.is_some());
            expander.set_list_row(row.as_ref());
        }
        let (Some(obj), Some(cell)) = (li.item(), name_cell(li)) else {
            return;
        };
        let Some(image) = cell.first_child().and_downcast::<gtk::Image>() else { return };
        let Some(texts) = image.next_sibling().and_downcast::<gtk::Box>() else { return };
        let Some(label) = texts.first_child().and_downcast::<gtk::Label>() else { return };
        let item = item_of(&obj);
        crate::ui::symbole::apply(&image, &item.entry, &item.content_type, icon_size);
        label.set_text(&item.entry.name);
        if let Some(place) = label.next_sibling().and_downcast::<gtk::Label>() {
            place.set_visible(item.place.is_some());
            place.set_text(item.place.as_deref().unwrap_or(""));
        }
        // icon view (no second line): the real folder as tooltip
        cell.set_tooltip_text(if vertical { item.place.as_deref() } else { None });
        if let Some(badge) = texts.next_sibling().and_downcast::<gtk::Label>() {
            use crate::kern::git::State;
            for c in ["git-geaendert", "git-neu", "git-vorgemerkt", "git-konflikt"] {
                badge.remove_css_class(c);
            }
            let shown = match item.git {
                Some(State::Modified) => Some(("●", "git-geaendert")),
                Some(State::Untracked) => Some(("+", "git-neu")),
                Some(State::Staged) => Some(("✓", "git-vorgemerkt")),
                Some(State::Conflict) => Some(("!", "git-konflikt")),
                _ => None,
            };
            badge.set_visible(shown.is_some());
            if let Some((sign, class)) = shown {
                badge.set_text(sign);
                badge.add_css_class(class);
                let what = item.git.map(|g| g.label()).unwrap_or_default();
                badge.set_tooltip_text(Some(&if item.entry.is_dir { trf("contains: {what}", &[("what", &what)]) } else { what.to_string() }));
            }
        }
        let ignored = item.git == Some(crate::kern::git::State::Ignored);
        for (class, on) in [("versteckt", item.entry.hidden || ignored), ("verknuepfung", item.entry.is_link)] {
            if on {
                cell.add_css_class(class);
            } else {
                cell.remove_css_class(class);
            }
        }
    });
    factory
}

/// Icon view: like `icon_label_factory`, but with thumbnails for photos and PDFs.
fn grid_factory(thumbs: Rc<Thumbs>) -> gtk::SignalListItemFactory {
    grid_factory_sized(thumbs, ZOOM_GRID[ZOOM_DEFAULT])
}

fn grid_factory_sized(thumbs: Rc<Thumbs>, size: i32) -> gtk::SignalListItemFactory {
    let factory = icon_label_factory(size, true, None);
    let t = thumbs.clone();
    factory.connect_bind(move |_, li| {
        let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let (Some(obj), Some(cell)) = (li.item(), li.child().and_downcast::<gtk::Box>()) else {
            return;
        };
        let Some(image) = cell.first_child().and_downcast::<gtk::Image>() else { return };
        let item = item_of(&obj);
        t.bind(&image, &item.entry, &item.content_type);
    });
    factory.connect_unbind(move |_, li| {
        let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
        if let Some(obj) = li.item() {
            let path = item_of(&obj).entry.path.clone();
            thumbs.unbind(&path);
        }
    });
    factory
}

fn text_column(
    title: &str,
    xalign: f32,
    width: i32,
    text: impl Fn(&Item) -> String + 'static,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, li| {
        let label = gtk::Label::builder().xalign(xalign).ellipsize(pango::EllipsizeMode::End).build();
        label.add_css_class("dim-label");
        li.downcast_ref::<gtk::ListItem>().expect("ListItem").set_child(Some(&label));
    });
    factory.connect_bind(move |_, li| {
        let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
        let (Some(obj), Some(label)) = (li.item(), li.child().and_downcast::<gtk::Label>()) else {
            return;
        };
        let value = text(&item_of(&obj));
        label.set_text(&value);
    });
    let col = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    col.set_fixed_width(width);
    col
}


/// Columns that can be shown and hidden. “Name” is always there, “Location” is shown by the view
/// itself (collection, trash). Titles are English and translated with tr() where they are displayed.
const OPTIONAL_COLUMNS: [(&str, &str); 8] = [
    ("groesse", "Size"),
    ("geaendert", "Modified"),
    ("art", "Type"),
    ("erstellt", "Created"),
    ("rechte", "Permissions"),
    ("besitzer", "Owner"),
    ("masse", "Dimensions"),
    ("typ", "Extension (short code)"),
];

/// Default: Name, (Location), Size, Modified, Kind; the extra columns hidden behind them.
const DEFAULT_COLUMNS: &str = "ort,groesse,geaendert,art,-erstellt,-rechte,-besitzer,-masse,-typ";

/// Short form of the type: “DIR” for folders (translated), otherwise the extension in upper case (at most 4 characters).
fn type_short(entry: &Entry) -> String {
    if entry.is_dir {
        return tr("DIR").into();
    }
    match entry.name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => ext.to_uppercase().chars().take(4).collect(),
        _ => "—".into(),
    }
}

thread_local! {
    /// Image dimensions per file (only the file header is read) and “is on a network drive” per folder.
    static IMAGE_SIZES: RefCell<std::collections::HashMap<PathBuf, Option<(i32, i32)>>> = Default::default();
    static REMOTE_DIRS: RefCell<std::collections::HashMap<PathBuf, bool>> = Default::default();
}

/// Width × height of an image; not on network drives (files are not read there).
fn image_size(path: &std::path::Path, content_type: &str) -> Option<(i32, i32)> {
    if !content_type.starts_with("image/") {
        return None;
    }
    let dir = path.parent()?.to_path_buf();
    let remote = REMOTE_DIRS.with(|m| *m.borrow_mut().entry(dir.clone()).or_insert_with(|| platform::is_remote(&dir)));
    if remote {
        return None;
    }
    IMAGE_SIZES.with(|m| {
        if let Some(v) = m.borrow().get(path) {
            return *v;
        }
        let v = gtk::gdk_pixbuf::Pixbuf::file_info(path).map(|(_, w, h)| (w, h)).filter(|(w, h)| *w > 0 && *h > 0);
        let mut m = m.borrow_mut();
        if m.len() > 20_000 {
            m.clear();
        }
        m.insert(path.to_path_buf(), v);
        v
    })
}

fn column_by_id(view: &gtk::ColumnView, id: &str) -> Option<gtk::ColumnViewColumn> {
    let cols = view.columns();
    (0..cols.n_items())
        .filter_map(|i| cols.item(i).and_downcast::<gtk::ColumnViewColumn>())
        .find(|c| c.id().as_deref() == Some(id))
}

/// Order and visibility from “groesse,-art,geaendert,ort” (name stays first).
fn apply_column_order(view: &gtk::ColumnView, order: &str) {
    let mut pos = 1;
    for part in order.split(',').filter(|p| !p.is_empty()) {
        let (id, hidden) = match part.strip_prefix('-') {
            Some(id) => (id, true),
            None => (part, false),
        };
        if id == "name" {
            continue;
        }
        let Some(col) = column_by_id(view, id) else { continue };
        view.insert_column(pos, &col);
        pos += 1;
        if OPTIONAL_COLUMNS.iter().any(|(k, _)| *k == id) {
            col.set_visible(!hidden); // the check mark in the menu follows via notify::visible
        }
    }
}

/// Right-click on a column header: show/hide columns, restore defaults.
/// Reordering works by dragging the headers; “Name” always jumps back to position 1.
fn setup_column_menu(
    view: &gtk::ColumnView,
    columns: &[gtk::ColumnViewColumn],
    extra: &[gtk::ColumnViewColumn],
    place: &gtk::ColumnViewColumn,
) {
    let group = gio::SimpleActionGroup::new();
    let menu = gio::Menu::new();
    let shown = gio::Menu::new();
    let more = gio::Menu::new();
    for (id, title) in OPTIONAL_COLUMNS {
        let Some(col) = columns.iter().chain(extra.iter()).find(|c| c.id().as_deref() == Some(id)).cloned() else {
            continue;
        };
        let action = gio::SimpleAction::new_stateful(id, None, &col.is_visible().to_variant());
        {
            let a = action.clone();
            col.connect_visible_notify(move |c| a.set_state(&c.is_visible().to_variant()));
        }
        action.connect_change_state(move |a, value| {
            let Some(on) = value.and_then(|v| v.get::<bool>()) else { return };
            a.set_state(&on.to_variant());
            col.set_visible(on);
        });
        group.add_action(&action);
        let target = if extra.iter().any(|c| c.id().as_deref() == Some(id)) { &more } else { &shown };
        target.append(Some(tr(title)), Some(&format!("spalten.{id}")));
    }
    menu.append_section(Some(tr("Show columns")), &shown);
    menu.append_section(Some(tr("More columns")), &more);
    let reset = gio::SimpleAction::new("standard", None);
    {
        let view = view.downgrade();
        reset.connect_activate(move |_, _| {
            if let Some(view) = view.upgrade() {
                apply_column_order(&view, DEFAULT_COLUMNS);
                for (id, w) in [("groesse", 84), ("geaendert", 136), ("art", 140), ("erstellt", 136), ("rechte", 96), ("besitzer", 100), ("masse", 110), ("typ", 64)] {
                    if let Some(c) = column_by_id(&view, id) {
                        c.set_fixed_width(w);
                    }
                }
            }
        });
    }
    group.add_action(&reset);
    let reset_menu = gio::Menu::new();
    reset_menu.append(Some(tr("Restore defaults")), Some("spalten.standard"));
    menu.append_section(None, &reset_menu);
    view.insert_action_group("spalten", Some(&group));
    for col in columns.iter().chain(extra.iter()).chain(std::iter::once(place)) {
        col.set_header_menu(Some(&menu));
    }

    // “Name” stays fixed in position 1: if something is dragged before it, Name moves back to the front at once.
    let name = columns[0].clone();
    let weak = view.downgrade();
    view.columns().connect_items_changed(move |cols, _, _, _| {
        let first = cols.item(0).and_downcast::<gtk::ColumnViewColumn>();
        if first.as_ref() == Some(&name) {
            return;
        }
        // Only in a visible window: when closing, GTK removes the columns – do not push anything back then
        let Some(view) = weak.upgrade() else { return };
        if !view.is_mapped() || name.column_view().as_ref() != Some(&view) {
            return;
        }
        let (weak, name) = (weak.clone(), name.clone());
        glib::idle_add_local_once(move || {
            let Some(view) = weak.upgrade() else { return };
            let first = view.columns().item(0).and_downcast::<gtk::ColumnViewColumn>();
            if view.is_mapped() && name.column_view().as_ref() == Some(&view) && first.as_ref() != Some(&name) {
                view.insert_column(0, &name);
            }
        });
    });
}


/// Read the contents of an expanded folder in the background and put them into `store`. Afterwards
/// the folder is watched: changes appear by themselves without collapsing expanded folders.
fn load_children(store: &gio::ListStore, dir: PathBuf, repos: std::sync::Arc<Vec<crate::kern::git::Repo>>) {
    let with_git = !repos.is_empty();
    read_children(store, dir.clone(), repos, false);
    if platform::is_remote(&dir) {
        return; // network drives often do not report changes reliably
    }
    let Ok(monitor) = gio::File::for_path(&dir).monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
    else {
        return;
    };
    let pending = Rc::new(Cell::new(false));
    let weak = store.downgrade();
    monitor.connect_changed(move |_, _, _, _| {
        if pending.replace(true) {
            return; // batched: many events at once → one re-read
        }
        let (pending, weak, dir) = (pending.clone(), weak.clone(), dir.clone());
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            pending.set(false);
            if let Some(store) = weak.upgrade() {
                read_children(&store, dir, std::sync::Arc::new(Vec::new()), with_git);
            }
        });
    });
    // The monitor lives as long as the expanded folder's list (collapsing frees both).
    unsafe {
        store.set_data("ordnerwaechter", monitor);
    }
}

/// Reads `dir` in the background. The first time the list is filled, afterwards only reconciled:
/// vanished entries out, new ones in, changed ones replaced – folders are updated in place
/// so they stay expanded. `fresh_git`: re-read the Git state.
fn read_children(
    store: &gio::ListStore,
    dir: PathBuf,
    repos: std::sync::Arc<Vec<crate::kern::git::Repo>>,
    fresh_git: bool,
) {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let remote = platform::is_remote(&dir);
        let fresh: Vec<crate::kern::git::Repo> = if fresh_git { crate::kern::git::status(&dir).into_iter().collect() } else { Vec::new() };
        let repos: &[crate::kern::git::Repo] = if fresh_git { &fresh } else { &repos };
        let items: Vec<(Entry, String, sort::NaturalKey, Option<crate::kern::git::State>)> = entry::read_dir(&dir)
            .map(|list| {
                list.into_iter()
                    .map(|e| {
                        let content_type = if e.is_dir {
                            "inode/directory".to_string()
                        } else {
                            platform::content_type_ext(&e.path, e.size, !remote)
                        };
                        let key = sort::NaturalKey::new(&e.name);
                        // Git signs from the state read on reload (no new query)
                        let git = repos
                            .iter()
                            .find(|r| e.path.starts_with(&r.root))
                            .and_then(|r| r.state_of(&e.path, e.is_dir));
                        (e, content_type, key, git)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let _ = tx.send_blocking(items);
    });
    let store = store.downgrade();
    glib::spawn_future_local(async move {
        let Ok(items) = rx.recv().await else { return };
        let Some(store) = store.upgrade() else { return };
        let make = |(entry, content_type, sort_key, git): (Entry, String, sort::NaturalKey, Option<crate::kern::git::State>)| {
            glib::BoxedAnyObject::new(Item { entry, content_type, sized: false, sort_key, origin: None, git, place: None })
        };
        if store.n_items() == 0 {
            let objects: Vec<glib::BoxedAnyObject> = items.into_iter().map(make).collect();
            store.splice(0, 0, &objects);
            return;
        }
        let mut fresh: std::collections::HashMap<PathBuf, _> = items.into_iter().map(|t| (t.0.path.clone(), t)).collect();
        let mut i = store.n_items();
        while i > 0 {
            i -= 1;
            let Some(obj) = store.item(i).and_downcast::<glib::BoxedAnyObject>() else { continue };
            let path = obj.borrow::<Item>().entry.path.clone();
            let Some(new) = fresh.remove(&path) else {
                store.remove(i);
                continue;
            };
            let (changed, is_dir) = {
                let old = obj.borrow::<Item>();
                let changed = old.entry.modified != new.0.modified
                    || old.entry.size != new.0.size
                    || old.git != new.3
                    || old.entry.is_dir != new.0.is_dir;
                (changed, old.entry.is_dir && new.0.is_dir)
            };
            if !changed {
                continue;
            }
            if is_dir {
                // in place: a replaced folder would collapse
                let mut item = obj.borrow_mut::<Item>();
                item.entry = new.0;
                item.git = new.3;
            } else {
                store.splice(i, 1, &[make(new)]);
            }
        }
        let added: Vec<glib::BoxedAnyObject> = fresh.into_values().map(make).collect();
        if !added.is_empty() {
            store.splice(store.n_items(), 0, &added);
        }
    });
}

/// Button as a menu row: icon, text, keyboard shortcut on the right.
fn labeled(button: &gtk::Button, icon: &str, text: &str, keys: &str) {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&gtk::Image::from_icon_name(icon));
    row.append(&gtk::Label::builder().label(text).xalign(0.0).hexpand(true).build());
    let k = gtk::Label::new(Some(keys));
    k.add_css_class("kuerzel");
    row.append(&k);
    button.set_child(Some(&row));
    button.add_css_class("flat");
    button.set_tooltip_text(None);
}

/// One piece of the path bar: separator and button (the first piece only the button).
struct CrumbSeg {
    widgets: Vec<gtk::Widget>,
    width: i32,
    path: Option<PathBuf>,
    name: String,
}
