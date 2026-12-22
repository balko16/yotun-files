//! Main window: sidebar, two columns, function key bar like in Total Commander.

use crate::i18n::{tr, trf};
use crate::kern::collections::Collections;
use crate::kern::format;
use crate::kern::ops::{self, Kind};
use crate::kern::settings::{Recent, Settings};
use crate::kern::workspaces::Workspaces;
use crate::platform;
use crate::ui::conflict;
use crate::ui::dialogs::ask_text;
use crate::ui::icon_button;
use crate::ui::half::Half;
use crate::ui::{info, print};
use crate::ui::pane::{Location, Pane};
use crate::ui::preview::Preview;
use crate::ui::sidebar::{Sidebar, SidebarActions};
use gtk::{gdk, gio, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

/// A step that can be undone (Ctrl+Z).
enum Undo {
    /// Copied/moved: (source, target) per item.
    Placed { kind: Kind, pairs: Vec<(PathBuf, PathBuf)> },
    Renamed { from: PathBuf, to: PathBuf },
    /// Newly created (folder, link) – undo means: move to the trash.
    Created(Vec<PathBuf>),
    /// Moved to the trash – undo means: restore.
    Trashed(Vec<PathBuf>),
    /// Multiple actions (renamed / sorted into folders) – undo means: everything back.
    Batch(crate::kern::batch::Done),
}

impl Undo {
    fn describe(&self) -> String {
        let n = |v: usize| if v == 1 { tr("1 item").to_string() } else { trf("{n} items", &[("n", &v)]) };
        match self {
            Undo::Placed { kind: Kind::Copy, pairs } => trf("Copy ({items})", &[("items", &n(pairs.len()))]),
            Undo::Placed { kind: Kind::Move, pairs } => trf("Move ({items})", &[("items", &n(pairs.len()))]),
            Undo::Renamed { to, .. } => {
                let name = to.file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                trf("Rename to “{name}”", &[("name", &name)])
            }
            Undo::Created(p) => trf("Create ({items})", &[("items", &n(p.len()))]),
            Undo::Trashed(p) => trf("Trash ({items})", &[("items", &n(p.len()))]),
            Undo::Batch(d) => trf("Multiple actions ({items})", &[("items", &n(d.moved.len()))]),
        }
    }
}

struct Ctx {
    window: gtk::ApplicationWindow,
    header: gtk::HeaderBar,
    /// Font grows with the window: own style with the font size in percent
    font_css: gtk::CssProvider,
    font_percent: Cell<i32>,
    settings: Rc<RefCell<Settings>>,
    collections: Rc<RefCell<Collections>>,
    /// Up to three columns side by side (at most three);
    /// the third is only visible when switched on.
    halves: [Half; 3],
    active: Cell<usize>,
    recent: Rc<RefCell<Recent>>,
    /// Only record "recently visited" after restoring.
    ready: Cell<bool>,
    /// Single column: index of the visible column; `None` = two columns.
    single: Cell<Option<usize>>,
    columns_button: gtk::ToggleButton,
    fkeys: gtk::Box,
    /// What only makes sense with two columns (F5/F6 buttons, swap sides) – hidden in single-column mode.
    dual_only: RefCell<Vec<gtk::Widget>>,
    swap_button: gtk::Button,
    /// Vertical pill in the middle of the divider: shows that it can be dragged
    /// Divider between the two columns (ratio is saved, per workspace)
    halves_split: gtk::Paned,
    /// Workspaces: header row at the top left, stored in the file `arbeitsbereiche`
    workspaces: RefCell<Workspaces>,
    ws_bar: gtk::Box,
    /// Middle bars between the columns (1|2 and 2|3): arrows, copy, move, swap.
    middles: [gtk::Box; 2],
    /// Without the middle bar: a vertical pill in the middle of each divider to grab it
    grips: [gtk::Box; 2],
    /// per bar → » ← « in this order (enabled and disabled depending on the selection)
    mid_buttons: RefCell<Vec<Vec<gtk::Button>>>,
    /// Small group headings in the middle bars (switchable: “mittelleiste_titel”).
    mid_titles: RefCell<Vec<gtk::Label>>,
    /// Own clipboard for files: (paths, cut?)
    clip: RefCell<Option<(Vec<PathBuf>, bool)>>,
    /// Jobs waiting until the running one is done (one after the other – otherwise they slow
    /// each other down).
    queue: RefCell<std::collections::VecDeque<(Kind, Vec<PathBuf>, PathBuf)>>,
    control: RefCell<Option<std::sync::Arc<ops::Control>>>,
    /// Bar of the running job: progress, pause, cancel, queue.
    job_box: gtk::Box,
    pause_button: gtk::Button,
    queue_label: gtk::Label,
    log_button: gtk::Button,
    last_log: RefCell<Option<PathBuf>>,
    /// Verify copies (checksum)?
    verify: Cell<bool>,
    /// Undo history, newest step last (at most 30).
    undo: RefCell<Vec<Undo>>,
    /// Typing jumps to the file (true) or filters (false) – applies to all tabs.
    type_jump: Cell<bool>,
    /// "text" (F-key + label), "symbol" (icon + F-key), "beides" (both).
    fkey_style: RefCell<String>,
    /// Function keys "fenster" (one bar across the full width) or "haelften" (one per column)
    fkey_place: RefCell<String>,
    /// Per column: container (tabs + own function keys) and the function key row
    half_boxes: [gtk::Box; 3],
    half_keys: [gtk::Box; 3],
    /// Divider between the second and third column
    inner_split: gtk::Paned,
    /// Third column on?
    third: Cell<bool>,
    /// Column button at the top left: shows 1/2/3 columns with + or −, next to it ▾ for a direct choice
    /// Column choice ▯ │ ▯▯ │ ▯▯▯ in the workspace row
    layout_toggles: RefCell<Vec<gtk::ToggleButton>>,
    /// Row above the lists: workspaces on the left, column choice on the right
    ws_row: gtk::Box,
    /// Symbol + workspace pills (moves between the row and the title bar)
    ws_lead: gtk::Box,
    /// Column choice ▯ │ ▯▯ │ ▯▯▯ (moves along with the workspaces)
    ws_chooser: gtk::Box,
    /// Where the workspaces sit now: "zeile" (own row) or "titelleiste" (title bar)
    ws_place: RefCell<String>,
    /// Most recently used other column: target of F5/F6 when three are open
    previous: Cell<usize>,
    /// bottom bar (function keys for the window, messages, running jobs)
    bottom_bar: gtk::Box,
    /// last checked widths of the function keys per column (only re-measure on change)
    fit_seen: Cell<(i32, i32)>,
    sidebar: RefCell<Option<Sidebar>>,
    message: gtk::Label,
    progress: gtk::ProgressBar,
    /// The running job also in the title bar (bar and “x of y · z left · about t”), and its
    /// percentage in front of the window title – visible in the task bar while the window is in
    /// the background.
    head_job: gtk::Box,
    head_bar: gtk::ProgressBar,
    head_text: gtk::Label,
    title_label: gtk::Label,
    base_title: RefCell<String>,
    job_percent: Cell<Option<u32>>,
    busy: Cell<bool>,
    /// Quick look (Space): lies over the columns, the keyboard stays in the list.
    quicklook: Preview,
    quicklook_frame: gtk::Box,
}

pub fn build(app: &gtk::Application, settings: Rc<RefCell<Settings>>) {
    // after a language switch the rebuilt window keeps the size of the old one
    let (width, height, maximized) = RESTORE_GEOMETRY.with(|g| g.take()).unwrap_or((1440, 880, false));
    let first_build = FIRST_BUILD.with(|f| f.replace(false));
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Yotun Files")
        .default_width(width)
        .default_height(height)
        .maximized(maximized)
        .build();
    window.add_css_class("explorer");

    let message = gtk::Label::builder()
        .xalign(0.0)
        .max_width_chars(48)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    message.add_css_class("meldung");
    let progress = gtk::ProgressBar::builder().show_text(true).hexpand(true).visible(false).build();

    let collections = Rc::new(RefCell::new(Collections::load(platform::config_dir().join("sammlungen"))));
    let recent = Rc::new(RefCell::new(Recent::load(platform::config_dir().join("zuletzt"))));
    let ctx = Rc::new_cyclic(|weak: &std::rc::Weak<Ctx>| Ctx {
        window: window.clone(),
        header: gtk::HeaderBar::new(),
        font_css: gtk::CssProvider::new(),
        font_percent: Cell::new(100),
        settings: settings.clone(),
        collections: collections.clone(),
        halves: [
            Half::new("links", collections.clone(), wire(weak.clone(), 0)),
            Half::new("rechts", collections.clone(), wire(weak.clone(), 1)),
            Half::new("dritte", collections.clone(), wire(weak.clone(), 2)),
        ],
        active: Cell::new(0),
        recent: recent.clone(),
        ready: Cell::new(false),
        sidebar: RefCell::new(None),
        message,
        progress,
        head_job: gtk::Box::new(gtk::Orientation::Horizontal, 8),
        head_bar: gtk::ProgressBar::new(),
        head_text: gtk::Label::new(None),
        title_label: gtk::Label::new(Some("yotun files")),
        base_title: RefCell::new("yotun files".into()),
        job_percent: Cell::new(None),
        busy: Cell::new(false),
        single: Cell::new(None),
        columns_button: gtk::ToggleButton::builder()
            .child(&panel_icon(1, '+'))
            .tooltip_text(tr("Two columns on/off (Ctrl+#)"))
            .active(true)
            .build(),
        fkeys: gtk::Box::new(gtk::Orientation::Horizontal, 8),
        dual_only: RefCell::new(Vec::new()),
        swap_button: icon_button("yotun-tauschen-symbolic", tr("Swap sides (Ctrl+U)")),
        halves_split: gtk::Paned::new(gtk::Orientation::Horizontal),
        workspaces: RefCell::new(Workspaces::load(platform::config_dir().join("arbeitsbereiche"))),
        ws_bar: gtk::Box::new(gtk::Orientation::Horizontal, 4),
        middles: std::array::from_fn(|_| gtk::Box::new(gtk::Orientation::Vertical, 2)),
        grips: std::array::from_fn(|_| gtk::Box::new(gtk::Orientation::Vertical, 0)),
        mid_buttons: RefCell::new(Vec::new()),
        mid_titles: RefCell::new(Vec::new()),
        clip: RefCell::new(None),
        queue: RefCell::new(std::collections::VecDeque::new()),
        control: RefCell::new(None),
        job_box: gtk::Box::new(gtk::Orientation::Horizontal, 6),
        pause_button: gtk::Button::builder().icon_name("media-playback-pause-symbolic").tooltip_text(tr("Pause")).build(),
        queue_label: gtk::Label::new(None),
        log_button: gtk::Button::with_label(tr("Error log")),
        last_log: RefCell::new(None),
        verify: Cell::new(false),
        undo: RefCell::new(Vec::new()),
        type_jump: Cell::new(settings.borrow().get("tippen") != Some("filtern")),
        fkey_style: RefCell::new("text".into()),
        fkey_place: RefCell::new(settings.borrow().get("funktionstasten-ort").unwrap_or("fenster").to_string()),
        half_boxes: std::array::from_fn(|_| gtk::Box::new(gtk::Orientation::Vertical, 0)),
        half_keys: std::array::from_fn(|_| gtk::Box::new(gtk::Orientation::Horizontal, 4)),
        inner_split: gtk::Paned::new(gtk::Orientation::Horizontal),
        third: Cell::new(false),
        layout_toggles: RefCell::new(Vec::new()),
        ws_row: gtk::Box::new(gtk::Orientation::Horizontal, 8),
        ws_lead: gtk::Box::new(gtk::Orientation::Horizontal, 8),
        ws_chooser: gtk::Box::new(gtk::Orientation::Horizontal, 0),
        ws_place: RefCell::new(String::new()),
        previous: Cell::new(1),
        bottom_bar: gtk::Box::new(gtk::Orientation::Horizontal, 6),
        fit_seen: Cell::new((0, 0)),
        quicklook: Preview::new(true),
        quicklook_frame: gtk::Box::new(gtk::Orientation::Vertical, 6),
    });

    // ---- Sidebar ----
    let open: Rc<dyn Fn(PathBuf)> = {
        let c = Rc::downgrade(&ctx);
        Rc::new(move |path| {
            if let Some(c) = c.upgrade() {
                let pane = c.active_pane();
                pane.navigate(path, true, None);
                pane.focus_view();
            }
        })
    };
    let say: Rc<dyn Fn(String)> = {
        let c = Rc::downgrade(&ctx);
        Rc::new(move |text| {
            if let Some(c) = c.upgrade() {
                c.say(&text);
            }
        })
    };
    let open_collection: Rc<dyn Fn(String)> = {
        let c = Rc::downgrade(&ctx);
        Rc::new(move |name| {
            if let Some(c) = c.upgrade() {
                let pane = c.active_pane();
                pane.open_collection(name, true);
                pane.focus_view();
            }
        })
    };
    let current_dir: Rc<dyn Fn() -> Option<PathBuf>> = {
        let c = Rc::downgrade(&ctx);
        Rc::new(move || match c.upgrade()?.active_pane().location() {
            Location::Dir(p) => Some(p),
            _ => None,
        })
    };
    let collections_changed: Rc<dyn Fn(Option<(String, String)>)> = {
        let c = Rc::downgrade(&ctx);
        Rc::new(move |renamed| {
            if let Some(c) = c.upgrade() {
                c.collections_changed(renamed);
            }
        })
    };
    let open_trash: Rc<dyn Fn()> = {
        let c = Rc::downgrade(&ctx);
        Rc::new(move || {
            if let Some(c) = c.upgrade() {
                let pane = c.active_pane();
                pane.open_location(Location::Trash, true, vec![]);
                pane.focus_view();
            }
        })
    };
    let sidebar = Sidebar::new(
        recent.clone(),
        collections,
        SidebarActions {
            open,
            open_collection,
            open_trash,
            connect_server: {
                let c = Rc::downgrade(&ctx);
                Rc::new(move || {
                    if let Some(c) = c.upgrade() {
                        c.connect_server();
                    }
                })
            },
            open_server: {
                let c = Rc::downgrade(&ctx);
                Rc::new(move |uri| {
                    if let Some(c) = c.upgrade() {
                        c.open_server(uri, false);
                    }
                })
            },
            favorites_changed: {
                let c = Rc::downgrade(&ctx);
                Rc::new(move || {
                    if let Some(c) = c.upgrade() {
                        for p in c.all_panes() {
                            p.update_star();
                        }
                    }
                })
            },
            open_settings: {
                let c = Rc::downgrade(&ctx);
                Rc::new(move || {
                    if let Some(c) = c.upgrade() {
                        c.open_settings();
                    }
                })
            },
            current_dir,
            say,
            collections_changed,
        },
    );
    *ctx.sidebar.borrow_mut() = Some(sidebar.clone());

    // ---- Header bar: window buttons on the left like on the Mac ----
    let header = ctx.header.clone();
    let menu = gio::Menu::new();
    menu.append(Some(tr("Mac look")), Some("app.mac-optik"));
    let keys_menu = gio::Menu::new();
    keys_menu.append(Some(tr("F-key and label")), Some("win.funktionstasten::text"));
    keys_menu.append(Some(tr("Icon and F-key")), Some("win.funktionstasten::symbol"));
    keys_menu.append(Some(tr("Icon, F-key and label")), Some("win.funktionstasten::beides"));
    menu.append_section(Some(tr("Function keys at the bottom")), &keys_menu);
    let copy_menu = gio::Menu::new();
    copy_menu.append(Some(tr("Verify copies (checksum)")), Some("win.pruefen"));
    let typing_menu = gio::Menu::new();
    typing_menu.append(Some(tr("Typing jumps to the file")), Some("win.tippen::springen"));
    typing_menu.append(Some(tr("Typing filters the list")), Some("win.tippen::filtern"));
    menu.append_section(Some(tr("Typing in the list")), &typing_menu);
    menu.append_section(Some(tr("Copy")), &copy_menu);
    let menu_button = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .tooltip_text(tr("Menu"))
        .build();
    let _ = &menu_button; // settings are now reached via the gear at the bottom left
    // The header bar only carries the title and window buttons. The other buttons sit where they
    // belong: swap sides between the columns, one/two columns in the
    // sidebar, favorite as a star in the address bar, connect to server next to the drives.
    // title in the middle, the running job right next to it
    let title_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    ctx.title_label.add_css_class("title");
    ctx.title_label.set_ellipsize(pango::EllipsizeMode::End);
    title_box.append(&ctx.title_label);
    ctx.head_job.add_css_class("kopfauftrag");
    ctx.head_job.set_visible(false);
    ctx.head_bar.set_valign(gtk::Align::Center);
    ctx.head_bar.set_size_request(120, -1);
    ctx.head_text.add_css_class("kopfauftrag-text");
    ctx.head_job.append(&ctx.head_bar);
    ctx.head_job.append(&ctx.head_text);
    title_box.append(&ctx.head_job);
    header.set_title_widget(Some(&title_box));
    window.set_titlebar(Some(&header));
    // Workspaces: own row above the lists, to the right of the sidebar. The title bar keeps only
    // the title (no program icon at the top left) – a selector is to go there later.
    let swap_button = ctx.swap_button.clone();
    swap_button.add_css_class("tauschen");
    swap_button.set_halign(gtk::Align::Center);
    swap_button.set_valign(gtk::Align::Center);
    // Number of columns: three-step choice ▯ │ ▯▯ │ ▯▯▯ at the right end of the workspace row
    // (that row is about the layout of the window anyway; each workspace keeps its column count)
    {
        let chooser = ctx.ws_chooser.clone();
        chooser.add_css_class("linked");
        chooser.add_css_class("spaltenwahl");
        chooser.add_css_class("arbeitsbereiche");
        chooser.set_valign(gtk::Align::Center);
        // stays at the right end even when the workspaces are switched off
        chooser.set_hexpand(true);
        chooser.set_halign(gtk::Align::End);
        let mut toggles: Vec<gtk::ToggleButton> = Vec::new();
        for (n, tip) in [(1usize, "One column"), (2, "Two columns"), (3, "Three columns")] {
            let b = gtk::ToggleButton::new();
            b.set_child(Some(&panel_icon(n, ' ')));
            b.set_tooltip_text(Some(tr(tip)));
            b.set_focus_on_click(false);
            if let Some(first) = toggles.first() {
                b.set_group(Some(first));
            }
            let c = Rc::downgrade(&ctx);
            b.connect_toggled(move |b| {
                if let (true, Some(c)) = (b.is_active(), c.upgrade()) {
                    if c.visible_halves().len() != n {
                        c.set_layout(n);
                    }
                }
            });
            chooser.append(&b);
            toggles.push(b);
        }
        *ctx.layout_toggles.borrow_mut() = toggles;
        ctx.ws_bar.set_hexpand(true);
        ctx.ws_row.add_css_class("bereichszeile");
        ctx.ws_lead.add_css_class("arbeitsbereiche");
        // small symbol in front: this row holds workspaces (saved views of all columns)
        let ws_icon = gtk::Image::from_icon_name("focus-windows-symbolic");
        ws_icon.add_css_class("bereichssymbol");
        ws_icon.set_tooltip_text(Some(tr("Workspaces: saved views of all columns with their tabs")));
        ws_icon.set_valign(gtk::Align::Center);
        ctx.ws_lead.append(&ws_icon);
        ctx.ws_lead.append(&ctx.ws_bar);
        ctx.ws_lead.set_hexpand(true);
        ctx.ws_row.append(&ctx.ws_lead);
        ctx.ws_row.append(&chooser);
    }
    swap_button.connect_clicked(action(&ctx, Ctx::swap));
    {
        let c = Rc::downgrade(&ctx);
        ctx.columns_button.connect_toggled(move |b| {
            if let Some(c) = c.upgrade() {
                c.set_columns(b.is_active());
            }
        });
    }
    let style_action = gio::SimpleAction::new_stateful(
        "funktionstasten",
        Some(glib::VariantTy::STRING),
        &"text".to_variant(),
    );
    {
        let c = Rc::downgrade(&ctx);
        style_action.connect_activate(move |a, param| {
            let Some(style) = param.and_then(|v| v.get::<String>()) else { return };
            a.set_state(&style.to_variant());
            if let Some(c) = c.upgrade() {
                c.build_fkeys(&style);
            }
        });
    }
    window.add_action(&style_action);
    let verify_on = settings.borrow().get("pruefsumme") == Some("1");
    ctx.verify.set(verify_on);
    let verify_action = gio::SimpleAction::new_stateful("pruefen", None, &verify_on.to_variant());
    {
        let c = Rc::downgrade(&ctx);
        verify_action.connect_activate(move |a, _| {
            let now = !a.state().and_then(|v| v.get::<bool>()).unwrap_or(false);
            a.set_state(&now.to_variant());
            if let Some(c) = c.upgrade() {
                c.verify.set(now);
            }
        });
    }
    window.add_action(&verify_action);
    let typing_state = if ctx.type_jump.get() { "springen" } else { "filtern" };
    let typing_action = gio::SimpleAction::new_stateful("tippen", Some(glib::VariantTy::STRING), &typing_state.to_variant());
    {
        let c = Rc::downgrade(&ctx);
        typing_action.connect_activate(move |a, param| {
            let Some(mode) = param.and_then(|v| v.get::<String>()) else { return };
            a.set_state(&mode.to_variant());
            if let Some(c) = c.upgrade() {
                c.type_jump.set(mode == "springen");
                for pane in c.all_panes() {
                    pane.set_type_jump(mode == "springen");
                }
            }
        });
    }
    window.add_action(&typing_action);

    // ---- Columns ----
    // Movable divider: dragging it makes one column as much larger as the other one gets
    // smaller. The ratio is saved.
    let split = ctx.halves_split.clone();
    let halves_split = split.clone();
    let inner = ctx.inner_split.clone();
    for p in [&split, &inner] {
        p.add_css_class("teilung");
        p.set_vexpand(true);
        p.set_resize_start_child(true);
        p.set_resize_end_child(true);
        p.set_shrink_start_child(false);
        p.set_shrink_end_child(false);
        p.set_wide_handle(true);
    }
    // per column: tabs, below them (optionally) own function keys
    for i in 0..3 {
        let hb = &ctx.half_boxes[i];
        hb.append(&ctx.halves[i].root());
        ctx.halves[i].root().set_vexpand(true);
        let keys = &ctx.half_keys[i];
        keys.add_css_class("tasten");
        // not equally wide: short words ("Open") give room to long ones
        keys.set_homogeneous(false);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.add_css_class("funktionsleiste");
        row.add_css_class("haelftentasten");
        keys.set_hexpand(true);
        row.append(keys);
        hb.append(&row);
    }
    // 1 | (2 | 3): the third column sits on the right and is off by default
    inner.set_start_child(Some(&ctx.half_boxes[1]));
    inner.set_end_child(Some(&ctx.half_boxes[2]));
    ctx.half_boxes[2].set_visible(false);
    split.set_start_child(Some(&ctx.half_boxes[0]));
    split.set_end_child(Some(&inner));
    let ratio = settings
        .borrow()
        .get("teilung")
        .and_then(|r| r.parse::<f64>().ok())
        .filter(|r| (0.1..=0.9).contains(r))
        .unwrap_or(0.5);
    // only set once the width is known (first frame with a real size)
    split.add_tick_callback(move |paned, _| {
        let width = paned.width();
        if width < 400 {
            return glib::ControlFlow::Continue;
        }
        paned.set_position((width as f64 * ratio).round() as i32);
        glib::ControlFlow::Break
    });
    ctx.halves[0].root().add_css_class("seite-links");
    ctx.halves[1].root().add_css_class("seite-rechts");
    ctx.halves[2].root().add_css_class("seite-dritte");
    // Middle bars (design proposal): on the wide dividers between the
    // columns. → / ← move one selected entry in the arrow's direction, » / « several;
    // below them copy in the arrow's direction and swap sides. Every bar acts only on the two
    // columns right next to it (with three columns: never across to the far one). A separate
    // “move” button is gone – the arrows already move.
    // The bar itself can be dragged like the divider. The first one used to carry the
    // switch for the third column at the top.
    let halves = gtk::Overlay::new();
    halves.set_child(Some(&split));
    let mut all_buttons = Vec::new();
    for k in 0..2 {
        let bar = ctx.middles[k].clone();
        bar.add_css_class("mittelleiste");
        bar.set_valign(gtk::Align::Center);
        bar.set_cursor_from_name(Some("col-resize"));
        let gap = || {
            let g = gtk::Box::new(gtk::Orientation::Vertical, 0);
            g.add_css_class("abstand");
            g
        };
        // Groups (top to bottom), each in its own colour so they cannot be mixed up:
        // move (orange), copy (blue), swap (grey). Move and copy look alike: a symbol above a
        // small arrow. One arrow pair works on everything that is selected – one entry or many.
        // (ZIP and “same folder” left the bar on 21.12.2026: right-click “Pack as ZIP …” and
        // Ctrl+Shift+→/← remain.)
        let icon_arrow = |icon: &str, text: &str, tip: &str, group: &str| {
            let b = gtk::Button::new();
            let inner = gtk::Box::new(gtk::Orientation::Vertical, 0);
            inner.append(&gtk::Image::from_icon_name(icon));
            let l = gtk::Label::new(Some(text));
            l.add_css_class("richtung");
            inner.append(&l);
            b.set_child(Some(&inner));
            b.set_tooltip_text(Some(tip));
            b.set_focus_on_click(false);
            b.add_css_class("kopierpfeil");
            b.add_css_class(group);
            b.set_cursor_from_name(Some("default"));
            b
        };
        let to_right = icon_arrow("edit-cut-symbolic", "→", tr("Move the selection to the right"), "gruppe-verschieben");
        let to_left = icon_arrow("edit-cut-symbolic", "←", tr("Move the selection to the left"), "gruppe-verschieben");
        for (b, from, to) in [(&to_right, k, k + 1), (&to_left, k + 1, k)] {
            let c = Rc::downgrade(&ctx);
            b.connect_clicked(move |_| {
                if let Some(c) = c.upgrade() {
                    c.across(Kind::Move, from, to);
                }
            });
        }
        let copy_right = icon_arrow("edit-copy-symbolic", "→", tr("Copy the selection to the right"), "gruppe-kopieren");
        let copy_left = icon_arrow("edit-copy-symbolic", "←", tr("Copy the selection to the left"), "gruppe-kopieren");
        for (b, from, to) in [(&copy_right, k, k + 1), (&copy_left, k + 1, k)] {
            let c = Rc::downgrade(&ctx);
            b.connect_clicked(move |_| {
                if let Some(c) = c.upgrade() {
                    c.across(Kind::Copy, from, to);
                }
            });
        }
        let swap_btn = if k == 0 {
            swap_button.clone()
        } else {
            let b = icon_button("yotun-tauschen-symbolic", tr("Swap these two sides"));
            b.add_css_class("tauschen");
            b
        };
        swap_btn.add_css_class("gruppe-tauschen");
        swap_btn.set_cursor_from_name(Some("default"));
        swap_btn.set_focus_on_click(false);
        if k == 1 {
            let c = Rc::downgrade(&ctx);
            swap_btn.connect_clicked(move |_| {
                if let Some(c) = c.upgrade() {
                    c.swap_pair(1, 2);
                }
            });
        }
        // small headings (switchable in the settings) and fine lines between the groups
        let show_titles = ctx.settings.borrow().flag("mittelleiste_titel", false);
        let heading = |text: &str| {
            let l = gtk::Label::new(Some(text));
            l.add_css_class("leistentitel");
            l.set_visible(show_titles);
            ctx.mid_titles.borrow_mut().push(l.clone());
            l
        };
        let line = || {
            let s = gtk::Separator::new(gtk::Orientation::Horizontal);
            s.add_css_class("leistenlinie");
            s
        };
        bar.append(&heading(tr("move")));
        bar.append(&to_right);
        bar.append(&to_left);
        bar.append(&line());
        bar.append(&heading(tr("copy")));
        bar.append(&copy_right);
        bar.append(&copy_left);
        bar.append(&line());
        bar.append(&heading(tr("swap")));
        bar.append(&swap_btn);
        let _ = gap;
        // no drag pill: the bar itself can be dragged, the cursor shows it
        all_buttons.push(vec![to_right, to_left, copy_right, copy_left]);
        halves.add_overlay(&bar);
        let paned = if k == 0 { split.clone() } else { inner.clone() };
        drag_divider(bar.upcast_ref(), &paned);
        // the grip pill (shown when the bar is switched off) drags the same divider
        let grip = ctx.grips[k].clone();
        grip.add_css_class("griff");
        grip.set_cursor_from_name(Some("col-resize"));
        grip.set_tooltip_text(Some(tr("Drag to change the width of the columns")));
        drag_divider(grip.upcast_ref(), &paned);
        halves.add_overlay(&grip);
    }
    *ctx.mid_buttons.borrow_mut() = all_buttons;
    {
        let c = Rc::downgrade(&ctx);
        halves.connect_get_child_position(move |overlay, widget| {
            let c = c.upgrade()?;
            let (_, natural) = widget.preferred_size();
            let (w, h) = (natural.width(), natural.height());
            // middle between the column left and the one right of the bar
            let k = if widget == c.middles[1].upcast_ref::<gtk::Widget>() || widget == c.grips[1].upcast_ref::<gtk::Widget>() {
                1
            } else {
                0
            };
            let left = c.half_boxes[k].compute_bounds(overlay)?;
            let right = c.half_boxes[k + 1].compute_bounds(overlay)?;
            let x = ((left.x() + left.width() + right.x()) / 2.0).round() as i32;
            let y = overlay.height() / 2;
            Some(gdk::Rectangle::new(x - w / 2, y - h / 2, w, h))
        });
        for p in [&split, &inner] {
            let o = halves.clone();
            let cw = Rc::downgrade(&ctx);
            p.connect_position_notify(move |_| {
                o.queue_allocate();
                if let Some(c) = cw.upgrade() {
                    glib::idle_add_local_once(move || c.fit_half_keys());
                }
            });
        }
    }

    // ---- Function key bar ----
    let fkeys = ctx.bottom_bar.clone();
    fkeys.add_css_class("funktionsleiste");
    ctx.fkeys.add_css_class("tasten");
    // equally wide buttons across the full width (design proposal)
    ctx.fkeys.set_homogeneous(true);
    ctx.fkeys.set_hexpand(true);
    fkeys.append(&ctx.fkeys);
    fkeys.append(&ctx.message);
    fkeys.append(&ctx.log_button);
    ctx.log_button.add_css_class("flat");
    ctx.log_button.set_visible(false);
    ctx.log_button.connect_clicked(action(&ctx, |c| {
        let log = c.last_log.borrow().clone();
        if let Some(path) = log {
            if let Err(e) = platform::open_default(&path) {
                c.say(&e);
            }
        }
    }));
    let jb = &ctx.job_box;
    jb.add_css_class("auftrag");
    jb.set_visible(false);
    jb.append(&ctx.progress);
    ctx.progress.set_visible(true);
    ctx.pause_button.add_css_class("flat");
    ctx.pause_button.connect_clicked(action(&ctx, Ctx::toggle_pause));
    jb.append(&ctx.pause_button);
    let cancel = icon_button("process-stop-symbolic", tr("Cancel – finished items stay, partial ones are removed"));
    cancel.add_css_class("flat");
    cancel.connect_clicked(action(&ctx, |c| {
        if let Some(ctl) = c.control.borrow().as_ref() {
            ctl.cancel();
        }
        c.queue.borrow_mut().clear();
    }));
    jb.append(&cancel);
    ctx.queue_label.add_css_class("dim-label");
    jb.append(&ctx.queue_label);
    fkeys.append(jb);
    for w in [ctx.message.upcast_ref::<gtk::Widget>(), ctx.job_box.upcast_ref(), ctx.log_button.upcast_ref()] {
        let c = Rc::downgrade(&ctx);
        let refresh = move || {
            if let Some(c) = c.upgrade() {
                c.update_bottom_bar();
            }
        };
        let r = refresh.clone();
        w.connect_visible_notify(move |_| r());
        if let Some(label) = w.downcast_ref::<gtk::Label>() {
            label.connect_label_notify(move |_| refresh());
        }
    }
    let style = settings.borrow().get("funktionstasten").unwrap_or("text").to_string();
    style_action.set_state(&style.to_variant());
    ctx.build_fkeys(&style);

    let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
    main.append(&ctx.ws_row);
    main.append(&halves);
    main.append(&fkeys);

    // Quick look as a layer above everything to the right of the sidebar
    let ql = &ctx.quicklook_frame;
    ql.add_css_class("schnellansicht");
    ql.set_visible(false);
    // Not "fill": that way the layer limits the quick look to the space in the window
    // instead of giving it the full image size.
    ql.set_valign(gtk::Align::Center);
    ql.set_halign(gtk::Align::Center);
    ql.set_size_request(640, 460);
    ql.set_margin_top(36);
    ql.set_margin_bottom(56);
    ql.set_margin_start(70);
    ql.set_margin_end(70);
    let ql_close = icon_button("window-close-symbolic", tr("Close (Space or Esc)"));
    ql_close.add_css_class("flat");
    ql_close.set_halign(gtk::Align::End);
    ql_close.set_focus_on_click(false);
    ql_close.connect_clicked(action(&ctx, Ctx::close_quicklook));
    ql.append(&ql_close);
    let ql_content = ctx.quicklook.root();
    ql_content.set_vexpand(true);
    ql.append(&ql_content);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&main));
    overlay.add_overlay(ql);

    let split = gtk::Paned::new(gtk::Orientation::Horizontal);
    split.add_css_class("inhalt");
    split.set_start_child(Some(&sidebar.root()));
    split.set_end_child(Some(&overlay));
    split.set_position(210);
    split.set_resize_start_child(false);
    split.set_shrink_start_child(false);
    window.set_child(Some(&split));

    install_shortcuts(&ctx);
    CURRENT.with(|w| *w.borrow_mut() = Rc::downgrade(&ctx));

    // ---- Restore the state, only then record "recently visited" ----
    let home = glib::home_dir();
    let downloads = glib::user_special_dir(glib::UserDirectory::Downloads).unwrap_or_else(|| home.clone());
    ctx.halves[0].restore(&settings.borrow(), home);
    ctx.halves[1].restore(&settings.borrow(), downloads);
    ctx.halves[2].restore(&settings.borrow(), glib::home_dir());
    ctx.ready.set(true);
    ctx.apply_all();
    if settings.borrow().get("seitenleiste") == Some("ordner") {
        sidebar.show_tree(true);
    }
    if settings.borrow().get("dreispaltig") == Some("1") {
        ctx.set_third(true);
        let ratio2 = settings.borrow().get("teilung2").and_then(|r| r.parse::<f64>().ok()).filter(|r| (0.1..=0.9).contains(r)).unwrap_or(0.5);
        ctx.inner_split.add_tick_callback(move |paned, _| {
            let width = paned.width();
            if width < 300 {
                return glib::ControlFlow::Continue;
            }
            paned.set_position((width as f64 * ratio2).round() as i32);
            glib::ControlFlow::Break
        });
    }
    if settings.borrow().get("zweispaltig") == Some("0") {
        let side = settings.borrow().get("einspaltig.seite").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        ctx.active.set(side.min(2));
        ctx.columns_button.set_active(false);
    }

    // Workspaces: on the first start, one from the current view
    if ctx.workspaces.borrow().ids().is_empty() {
        let mut w = ctx.workspaces.borrow_mut();
        let id = w.add("Default", &settings.borrow()); // stored in English, shown translated
        w.set_active(id);
        let _ = w.save();
    }
    ctx.rebuild_ws_bar();

    let c = ctx.clone();
    let _ = &halves_split;
    window.connect_close_request(move |_| {
        c.save_state();
        glib::Propagation::Proceed
    });

    ctx.set_active(0);
    // Font grows with the window (setting): above all other styles, only for the main window
    window.add_css_class("hauptfenster");
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &ctx.font_css, gtk::STYLE_PROVIDER_PRIORITY_USER + 3);
    }
    {
        let c = Rc::downgrade(&ctx);
        window.connect_realize(move |w| {
            let Some(surface) = w.surface() else { return };
            let c = c.clone();
            surface.connect_layout(move |_, _, _| {
                if let Some(c) = c.upgrade() {
                    c.scale_font();
                    let c2 = c.clone();
                    glib::idle_add_local_once(move || c2.fit_half_keys());
                }
            });
        });
    }
    // Color scheme "like the system": recolor when the theme or light/dark changes
    if let Some(gs) = gtk::Settings::default() {
        for prop in ["gtk-theme-name", "gtk-application-prefer-dark-theme"] {
            let c = Rc::downgrade(&ctx);
            gs.connect_notify_local(Some(prop), move |_, _| {
                if let Some(c) = c.upgrade() {
                    crate::ui::farben::apply(&c.settings.borrow(), c.window.upcast_ref());
                }
            });
        }
    }
    window.present();
    // Test run: YOTUN_FILES_TEST_DATEI=<file> selects it on the left and opens the preview column,
    // YOTUN_FILES_TEST_SCHNELL=1 additionally the quick look, YOTUN_FILES_TEST_SYMBOLE=<folder> on the right as icons.
    if let Some(file) = std::env::var_os("YOTUN_FILES_TEST_DATEI").map(PathBuf::from).filter(|_| first_build) {
        let c = ctx.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
            if let (Some(dir), Some(name)) = (file.parent(), file.file_name()) {
                c.halves[0].current().navigate(dir.to_path_buf(), false, Some(name.to_string_lossy().into_owned()));
                // YOTUN_FILES_TEST_OHNE_VORSCHAU=1: select only, keep the preview column closed
                if std::env::var_os("YOTUN_FILES_TEST_OHNE_VORSCHAU").is_none() {
                    c.halves[0].current().toggle_preview();
                }
            }
            if let Some(dir) = std::env::var_os("YOTUN_FILES_TEST_SYMBOLE") {
                c.halves[1].current().navigate(PathBuf::from(dir), false, None);
                c.halves[1].current().set_view("symbole");
            }
            // YOTUN_FILES_TEST_KONFLIKT=<source>:<existing> shows the conflict dialog (only prints the answer)
            if let Some(pair) = std::env::var("YOTUN_FILES_TEST_KONFLIKT").ok() {
                if let Some((a, b)) = pair.split_once(':') {
                    let conflict = ops::Conflict {
                        source: a.into(),
                        existing: b.into(),
                        source_is_dir: std::path::Path::new(a).is_dir(),
                        existing_is_dir: std::path::Path::new(b).is_dir(),
                    };
                    conflict::ask(&c.window, &conflict, |answer| eprintln!("Answer: {answer:?}"));
                }
            }
            if let Some(name) = std::env::var_os("YOTUN_FILES_TEST_SAMMLUNG") {
                c.halves[1].current().open_collection(name.to_string_lossy().into_owned(), false);
            }
            // YOTUN_FILES_TEST_MENUE=1: context menu, YOTUN_FILES_TEST_INFO=1: properties,
            // YOTUN_FILES_TEST_KOPIEREN=1: selected file to the clipboard
            if std::env::var_os("YOTUN_FILES_TEST_ARCHIV").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                    c2.set_active(0);
                    c2.open_archive()
                });
            }
            if std::env::var_os("YOTUN_FILES_TEST_GROESSEN").is_some() {
                c.halves[0].current().compute_folder_sizes();
            }
            if std::env::var_os("YOTUN_FILES_TEST_KOPIEREN").is_some() {
                c.copy_files(false);
            }
            if std::env::var_os("YOTUN_FILES_TEST_MENUE").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                    c2.set_active(0);
                    c2.menu_by_keyboard()
                });
            }
            if std::env::var_os("YOTUN_FILES_TEST_DRUCK_PDF").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || c2.print_selected());
            }
            if std::env::var_os("YOTUN_FILES_TEST_EINSTELLUNGEN").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || c2.open_settings());
            }
            if std::env::var_os("YOTUN_FILES_TEST_OEFFNENMIT").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                    c2.set_active(0);
                    c2.open_with_chooser()
                });
            }
            if std::env::var_os("YOTUN_FILES_TEST_INFO").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || c2.show_info());
            }
            // YOTUN_FILES_TEST_BEREICH_NEU=<name>: save the current view as a workspace,
            // YOTUN_FILES_TEST_BEREICH_ORDNER=<folder>: then go there on the left,
            // YOTUN_FILES_TEST_BEREICH_WECHSEL=<name>: then switch to this workspace
            if let Some(name) = std::env::var("YOTUN_FILES_TEST_BEREICH_NEU").ok() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || c2.save_as_workspace(&name));
            }
            if let Some(dir) = std::env::var_os("YOTUN_FILES_TEST_BEREICH_ORDNER") {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1400), move || {
                    c2.halves[0].current().navigate(PathBuf::from(dir), true, None);
                });
            }
            if let Some(name) = std::env::var("YOTUN_FILES_TEST_BEREICH_WECHSEL").ok() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(2000), move || {
                    let id = {
                        let w = c2.workspaces.borrow();
                        w.ids().into_iter().find(|i| w.name(*i) == name)
                    };
                    match id {
                        Some(id) => c2.switch_workspace(id),
                        None => eprintln!("Workspace {name} is missing"),
                    }
                });
            }
            // YOTUN_FILES_TEST_DRITTE=<folder>: switch on the third column and show this folder there
            if let Some(dir) = std::env::var_os("YOTUN_FILES_TEST_DRITTE") {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || {
                    c2.set_layout(3);
                    c2.halves[2].current().navigate(PathBuf::from(dir), false, None);
                });
            }
            // YOTUN_FILES_TEST_SPALTEN=<1|2|3>: then choose this number of columns (like in the ▾ menu)
            if let Some(n) = std::env::var("YOTUN_FILES_TEST_SPALTEN").ok().and_then(|v| v.parse::<usize>().ok()) {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1600), move || c2.set_layout(n));
            }
            // YOTUN_FILES_TEST_SPRACHE=<code>: switch the language while running (as in the settings)
            if let Some(code) = std::env::var("YOTUN_FILES_TEST_SPRACHE").ok() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                    c2.settings.borrow_mut().set("language", code);
                    c2.apply_setting("language");
                });
            }
            // YOTUN_FILES_TEST_RUECKFRAGE=1: show the trash confirmation (does nothing on "yes");
            // =eingabe: the input dialog (rename workspace) instead
            if let Ok(which) = std::env::var("YOTUN_FILES_TEST_RUECKFRAGE") {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                    if which == "eingabe" {
                        ask_text(&c2.window, tr("Rename workspace"), tr("New name:"), "Default", false, |_| {});
                        return;
                    }
                    crate::ui::dialogs::confirm(
                        &c2.window,
                        tr("Move to trash?"),
                        &trf("Move {n} item(s) to the trash? Everything can be restored from there.", &[("n", &3)]),
                        tr("Move to trash"),
                        || {},
                    );
                });
            }
            // YOTUN_FILES_TEST_PASSWORT=1: show the password dialog of a server connection
            // (as GVfs asks for it; nothing is connected)
            if std::env::var_os("YOTUN_FILES_TEST_PASSWORT").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || {
                    let op = crate::ui::dialogs::mount_operation(c2.window.upcast_ref());
                    let flags = gio::AskPasswordFlags::NEED_USERNAME
                        | gio::AskPasswordFlags::NEED_PASSWORD
                        | gio::AskPasswordFlags::SAVING_SUPPORTED
                        | gio::AskPasswordFlags::ANONYMOUS_SUPPORTED;
                    op.emit_by_name::<()>("ask-password", &[&"Enter password for ftp on example.org", &"alex", &"", &flags]);
                });
            }
            // YOTUN_FILES_TEST_BEREICHMENUE_BILD=<png>: open the menu of the first workspace pill
            if std::env::var_os("YOTUN_FILES_TEST_BEREICHMENUE_BILD").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
                    let mut child = c2.ws_bar.first_child();
                    while let Some(w) = child {
                        if let Ok(pill) = w.clone().downcast::<gtk::ToggleButton>() {
                            if let Some(id) = c2.workspaces.borrow().ids().first().copied() {
                                c2.workspace_menu(id, &pill);
                            }
                            break;
                        }
                        child = w.next_sibling();
                    }
                });
            }
            // YOTUN_FILES_TEST_STAPEL=1|sortieren: select everything on the left and open “Multiple actions”
            if std::env::var_os("YOTUN_FILES_TEST_STAPEL").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1300), move || {
                    c2.set_active(0);
                    c2.active_pane().select_all();
                    c2.batch();
                });
            }
            // YOTUN_FILES_TEST_FILTER=<text>: open the filter of the left column and filter by it
            if let Some(text) = std::env::var("YOTUN_FILES_TEST_FILTER").ok() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || c2.halves[0].current().test_filter(&text));
            }
            // YOTUN_FILES_TEST_PFEIL=1: arrow "→" of the middle bar (selection on the left to the right)
            if std::env::var_os("YOTUN_FILES_TEST_PFEIL").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                    // the value picks the button of the first bar: 0/1 move →/←, 2/3 copy →/←
                    let i = std::env::var("YOTUN_FILES_TEST_PFEIL").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    let b = c2.mid_buttons.borrow().first().and_then(|v| v.get(i).cloned());
                    if let Some(b) = b {
                        eprintln!("Middle button {i} usable: {}", b.is_sensitive());
                        b.emit_clicked();
                    }
                });
            }
            if std::env::var_os("YOTUN_FILES_TEST_SCHNELL").is_some() {
                let c2 = c.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || c2.toggle_quicklook());
            }
        });
    }
    // Test run: YOTUN_FILES_TEST_BILD=<file.png> – the program draws its own window into a picture
    // (after YOTUN_FILES_TEST_BILD_MS, default 3500 ms). No screen capture: nothing of other
    // windows on the screen can end up in it.
    if let Some(file) = std::env::var_os("YOTUN_FILES_TEST_BILD").map(PathBuf::from).filter(|_| first_build) {
        let ms = std::env::var("YOTUN_FILES_TEST_BILD_MS").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(3500);
        glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
            // YOTUN_FILES_TEST_BILD_FENSTER=einstellungen: draw the settings window instead
            let which = std::env::var("YOTUN_FILES_TEST_BILD_FENSTER").unwrap_or_default();
            let other = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Window>().ok())
                .find(|w| !which.is_empty() && w.has_css_class(&which));
            if let Some(w) = other {
                save_widget_png(w.upcast_ref(), &file);
            } else if let Some(c) = CURRENT.with(|w| w.borrow().upgrade()) {
                save_widget_png(c.window.upcast_ref(), &file);
            }
        });
    }
    // Test run: YOTUN_FILES_TEST_BEENDEN=<ms> closes the window normally (with saving)
    if let Some(ms) = std::env::var("YOTUN_FILES_TEST_BEENDEN").ok().and_then(|v| v.parse::<u64>().ok()).filter(|_| first_build) {
        // the window that is open then (a language switch replaces it)
        glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
            if let Some(c) = CURRENT.with(|w| w.borrow().upgrade()) {
                c.window.close();
            }
        });
    }
    if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
        let h = header.clone();
        let c = ctx.clone();
        glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
            dump(h.upcast_ref(), 0);
            dump(c.quicklook_frame.upcast_ref(), 0);
        });
    }
    // Only after the tab switches of the restore (they also run when idle):
    // otherwise the right column would end up active.
    let c = ctx.clone();
    glib::idle_add_local_once(move || {
        let side = c.single.get().unwrap_or(0);
        c.set_active(side);
        c.halves[side].current().focus_view();
    });
}

thread_local! {
    /// Size and maximized state for the next `build` (language switch).
    static RESTORE_GEOMETRY: Cell<Option<(i32, i32, bool)>> = const { Cell::new(None) };
    /// Test hooks (YOTUN_FILES_TEST_*) act only on the first window, not on rebuilt ones.
    static FIRST_BUILD: Cell<bool> = const { Cell::new(true) };
}

thread_local! {
    /// The open main window – for requests from outside (arguments, "Show in folder").
    static CURRENT: RefCell<std::rc::Weak<Ctx>> = RefCell::new(std::rc::Weak::new());
}

/// Opens paths from outside: folders in a new tab of the active column; for files
/// (or `select`) their folder, with the file selected.
pub fn open_paths(paths: &[PathBuf], select: bool) {
    let Some(c) = CURRENT.with(|w| w.borrow().upgrade()) else { return };
    // into the column that is shown: in single-column mode the active one is only set when idle
    // after the window is built – a request arriving right then would otherwise land in a hidden column
    let side = c.single.get().unwrap_or(c.active.get());
    if side != c.active.get() {
        c.set_active(side);
    }
    for path in paths {
        let half = &c.halves[side];
        if path.is_dir() && !select {
            half.new_tab(Some(Location::Dir(path.clone())));
        } else if let Some(dir) = path.parent() {
            half.new_tab(Some(Location::Dir(dir.to_path_buf())));
            half.current().reload_select(path.clone());
        }
    }
    // title, sidebar mark and active tab follow the opened tab right away – also when the request
    // comes from another program and the window does not have the focus
    c.set_active(c.active.get());
    c.window.present();
}

/// "Properties" for the first path (FileManager1.ShowItemProperties).
pub fn show_info_for(paths: &[PathBuf]) {
    let Some(c) = CURRENT.with(|w| w.borrow().upgrade()) else { return };
    if let Some(entry) = paths.first().and_then(|p| crate::kern::entry::stat(p).ok()) {
        let content_type = if entry.is_dir {
            "inode/directory".to_string()
        } else {
            platform::content_type(&entry.path, entry.size)
        };
        info::show(&c.window, &entry, &content_type);
    }
}

/// Attaches the main window's callbacks to a tab of column `i`.
fn wire(weak: std::rc::Weak<Ctx>, i: usize) -> impl Fn(&Pane) + 'static {
    move |pane: &Pane| {
        // Ctx may still be under construction for the very first tab – then the default "springen" (jump)
        let jump = weak.upgrade().map(|c| c.type_jump.get()).unwrap_or(true);
        pane.set_type_jump(jump);
        if let Some(c) = weak.upgrade() {
            c.apply_pane_options(pane);
        }
        let c = weak.clone();
        pane.connect_focus(move || {
            if let Some(c) = c.upgrade() {
                c.set_active(i);
            }
        });
        let c = weak.clone();
        pane.connect_quicklook(move || {
            if let Some(c) = c.upgrade() {
                c.toggle_quicklook();
            }
        });
        let c = weak.clone();
        {
            let c = weak.clone();
            pane.connect_selection(move || {
                if let Some(c) = c.upgrade() {
                    c.update_middle();
                }
            });
        }
        pane.connect_current(move || {
            if let Some(c) = c.upgrade() {
                if c.active.get() == i && c.quicklook_frame.is_visible() {
                    c.quicklook.show(c.halves[i].current().current_item());
                }
            }
        });
        let c = weak.clone();
        pane.connect_favorites(move || {
            if let Some(c) = c.upgrade() {
                c.favorites_changed();
            }
        });
        let c = weak.clone();
        pane.connect_drop(move |copy, sources, target| {
            if let Some(c) = c.upgrade() {
                c.run_transfer(if copy { Kind::Copy } else { Kind::Move }, sources, target);
            }
        });
        let c = weak.clone();
        pane.connect_context(move |widget, x, y| {
            if let Some(c) = c.upgrade() {
                c.context_menu(widget, x, y);
            }
        });
        let c = weak.clone();
        pane.connect_location(move |_| {
            if let Some(c) = c.upgrade() {
                c.mark_sidebar();
            }
        });
        let c = weak.clone();
        pane.connect_navigated(move |path| {
            if let Some(c) = c.upgrade() {
                c.remember(path);
            }
        });
    }
}

fn action(ctx: &Rc<Ctx>, f: fn(&Rc<Ctx>)) -> impl Fn(&gtk::Button) + 'static {
    let c = Rc::downgrade(ctx);
    move |_| {
        if let Some(c) = c.upgrade() {
            f(&c);
        }
    }
}

fn install_shortcuts(ctx: &Rc<Ctx>) {
    let controller = gtk::ShortcutController::new();
    // Intercept before the input fields so that Tab and the function keys work everywhere.
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);

    // (key, only outside of text fields?, action)
    // Esc closes the quick look – otherwise Esc stays with the filter field (clear filter).
    let c = Rc::downgrade(ctx);
    controller.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::CallbackAction::new(move |_, _| match c.upgrade() {
            Some(c) if c.quicklook_frame.is_visible() => {
                c.close_quicklook();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        })),
    ));

    let list: [(&str, bool, fn(&Rc<Ctx>)); 54] = [
        ("<Control>t", false, Ctx::new_tab),
        ("<Control>comma", false, Ctx::open_settings),
        ("F9", false, |c| {
            if let Some(s) = c.sidebar() {
                s.show_tree(!s.tree_visible());
            }
        }),
        ("<Control>z", true, Ctx::undo),
        ("<Shift>F4", false, Ctx::open_terminal),
        ("<Control><Shift>F5", false, Ctx::make_links),
        ("KP_Add", true, Ctx::select_by_pattern),
        ("<Control>plus", false, |c| c.active_pane().zoom_by(1)),
        ("<Control>equal", false, |c| c.active_pane().zoom_by(1)),
        ("<Control>minus", false, |c| c.active_pane().zoom_by(-1)),
        ("<Control>0", false, |c| c.active_pane().zoom_by(0)),
        ("KP_Multiply", true, |c| c.active_pane().invert_selection()),
        ("<Alt><Shift>Return", false, |c| c.active_pane().compute_folder_sizes()),
        ("<Control>c", true, |c| c.copy_files(false)),
        ("<Control>x", true, |c| c.copy_files(true)),
        ("<Control>v", true, Ctx::paste),
        ("<Control>p", false, Ctx::print_selected),
        ("<Alt>Return", false, Ctx::show_info),
        ("Menu", true, Ctx::menu_by_keyboard),
        ("<Shift>F10", true, Ctx::menu_by_keyboard),
        ("<Control>numbersign", false, Ctx::toggle_columns),
        ("<Control>w", false, |c| c.halves[c.active.get()].close_current()),
        ("<Control>Tab", false, |c| c.halves[c.active.get()].step(1)),
        ("<Control>Page_Down", false, |c| c.halves[c.active.get()].step(1)),
        ("<Control><Shift>Tab", false, |c| c.halves[c.active.get()].step(-1)),
        ("<Control><Shift>ISO_Left_Tab", false, |c| c.halves[c.active.get()].step(-1)),
        ("<Control>Page_Up", false, |c| c.halves[c.active.get()].step(-1)),
        ("<Control>Return", true, Ctx::open_in_new_tab),
        ("Tab", false, Ctx::switch_pane),
        ("F2", false, Ctx::rename),
        ("<Control>m", false, Ctx::batch),
        ("<Control><Shift>Right", true, |c| c.same_folder_to(true)),
        ("<Control><Shift>Left", true, |c| c.same_folder_to(false)),
        ("F3", false, Ctx::open),
        ("F5", false, |c| c.transfer(Kind::Copy)),
        ("F6", false, |c| c.transfer(Kind::Move)),
        ("F7", false, Ctx::mkdir),
        ("F8", false, Ctx::trash),
        ("Delete", true, Ctx::trash),
        ("<Alt>Up", false, |c| c.active_pane().go_up()),
        ("<Alt>Left", false, |c| c.active_pane().go_back()),
        ("<Alt>Right", false, |c| c.active_pane().go_forward()),
        ("<Control>h", false, |c| c.active_pane().toggle_hidden()),
        ("<Control>i", false, |c| c.active_pane().toggle_preview()),
        ("<Control>1", false, |c| c.active_pane().set_view("liste")),
        ("<Control>2", false, |c| c.active_pane().set_view("symbole")),
        ("<Control>3", false, |c| c.active_pane().set_view("baum")),
        ("<Control>d", false, Ctx::add_favorite),
        ("<Control>l", false, |c| c.active_pane().focus_path()),
        ("<Control>f", false, |c| c.active_pane().focus_filter()),
        ("<Control>r", false, |c| c.active_pane().reload()),
        ("<Control>u", false, Ctx::swap),
        ("<Control>k", false, Ctx::connect_server),
        ("<Control>q", false, |c| c.window.close()),
    ];
    for (trigger, outside_text, f) in list {
        let c = Rc::downgrade(ctx);
        let callback = gtk::CallbackAction::new(move |_, _| {
            let Some(c) = c.upgrade() else { return glib::Propagation::Proceed };
            if outside_text && gtk::prelude::GtkWindowExt::focus(&c.window).is_some_and(|w| w.is::<gtk::Text>()) {
                return glib::Propagation::Proceed;
            }
            f(&c);
            glib::Propagation::Stop
        });
        controller.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string(trigger),
            Some(callback),
        ));
    }
    ctx.window.add_controller(controller);
}


/// Dragging `handle` (middle bar or grip pill) moves the divider of `paned`. The handle moves along
/// while dragging, so the pointer is measured in the paned's coordinates, not the handle's –
/// otherwise the divider follows the mouse only half as far.
fn drag_divider(handle: &gtk::Widget, paned: &gtk::Paned) {
    let drag = gtk::GestureDrag::new();
    let grab = Rc::new(Cell::new(0.0f64));
    let (h, p, g) = (handle.downgrade(), paned.downgrade(), grab.clone());
    drag.connect_drag_begin(move |_, x, y| {
        let (Some(h), Some(p)) = (h.upgrade(), p.upgrade()) else { return };
        if let Some(pt) = h.compute_point(&p, &gtk::graphene::Point::new(x as f32, y as f32)) {
            g.set(pt.x() as f64 - p.position() as f64);
        }
    });
    let (h, p) = (handle.downgrade(), paned.downgrade());
    drag.connect_drag_update(move |d, dx, dy| {
        let (Some(h), Some(p), Some((sx, sy))) = (h.upgrade(), p.upgrade(), d.start_point()) else { return };
        if let Some(pt) = h.compute_point(&p, &gtk::graphene::Point::new((sx + dx) as f32, (sy + dy) as f32)) {
            p.set_position((pt.x() as f64 - grab.get()).round() as i32);
        }
    });
    handle.add_controller(drag);
}

impl Ctx {
    fn active_pane(&self) -> Pane {
        self.halves[self.active.get()].current()
    }

    fn other_pane(&self) -> Pane {
        self.halves[self.other_index()].current()
    }

    /// Target of F5/F6: with two columns the other column, with three the most recently used other one.
    fn other_index(&self) -> usize {
        let a = self.active.get();
        let vis = self.visible_halves();
        let p = self.previous.get();
        if p != a && vis.contains(&p) {
            return p;
        }
        vis.iter().copied().find(|i| *i != a).unwrap_or(if a == 0 { 1 } else { 0 })
    }

    fn all_panes(&self) -> Vec<Pane> {
        self.halves.iter().flat_map(|h| h.panes()).collect()
    }

    fn remember(&self, path: PathBuf) {
        if !self.ready.get() {
            return;
        }
        self.recent.borrow_mut().push(path);
        let _ = self.recent.borrow().save();
        // only “Recently visited” changes – renewed a moment later, the list does not wait for it
        if let Some(s) = self.sidebar() {
            s.refresh_recent_later();
        }
    }

    fn new_tab(self: &Rc<Self>) {
        self.halves[self.active.get()].new_tab(None);
    }

    /// Ctrl+Enter: open the selected folder in a new tab.
    fn open_in_new_tab(self: &Rc<Self>) {
        let folder = self.active_pane().selected_items().into_iter().find(|e| e.is_dir);
        match folder {
            Some(e) => self.halves[self.active.get()].new_tab(Some(Location::Dir(e.path))),
            None => self.say(tr("Select a folder for a new tab.")),
        }
    }

    fn set_active(&self, i: usize) {
        let before = self.active.replace(i);
        if before != i {
            self.previous.set(before);
        }
        self.update_middle(); // the arrows follow the column you work in
        for (h, half) in self.halves.iter().enumerate() {
            half.set_active(h == i);
            let current = half.current();
            for pane in half.panes() {
                pane.set_active(h == i && pane.same(&current));
            }
        }
        if self.quicklook_frame.is_visible() {
            self.quicklook.show(self.halves[i].current().current_item());
        }
        self.mark_sidebar();
    }

    /// Mark the sidebar and set the window title: both follow the folder of the active column
    /// (title: program name and folder name).
    fn mark_sidebar(&self) {
        let location = self.active_pane().location();
        if let Some(s) = self.sidebar() {
            s.mark(&location);
        }
        // window title: program name first, then the folder of the active column
        let (name, _) = crate::ui::half::tab_title(&location);
        // the program name in the window title in lower case
        let title = if name.is_empty() { "yotun files".to_string() } else { format!("yotun files – {name}") };
        *self.base_title.borrow_mut() = title;
        self.update_window_title();
    }

    /// Title bar and window title; while copying the window title starts with the percentage
    /// (the task bar shows it even when the window is in the background).
    fn update_window_title(&self) {
        let base = self.base_title.borrow().clone();
        self.title_label.set_text(&base);
        let full = match self.job_percent.get() {
            Some(p) => format!("{p} % · {base}"),
            None => base,
        };
        self.window.set_title(Some(&full));
    }

    fn toggle_quicklook(self: &Rc<Self>) {
        if self.quicklook_frame.is_visible() {
            self.close_quicklook();
            return;
        }
        match self.active_pane().current_item() {
            Some(item) => {
                self.quicklook.show(Some(item));
                self.quicklook_frame.set_visible(true);
            }
            None => self.say(tr("Nothing selected.")),
        }
    }

    fn close_quicklook(self: &Rc<Self>) {
        self.quicklook_frame.set_visible(false);
        self.quicklook.stop();
        self.active_pane().focus_view();
    }

    fn say(&self, text: &str) {
        self.message.set_text(text);
        // Function keys per column: the bottom bar only carries the message – gone again after a while
        if *self.fkey_place.borrow() == "haelften" && !text.is_empty() {
            let (m, t) = (self.message.clone(), text.to_string());
            glib::timeout_add_local_once(std::time::Duration::from_secs(6), move || {
                if m.text() == t {
                    m.set_text("");
                }
            });
        }
    }

    fn sidebar(&self) -> Option<Sidebar> {
        self.sidebar.borrow().clone()
    }

    /// Two columns or one. With one column the currently active column stays visible, with all
    /// its tabs; the other is only hidden and comes back unchanged.
    fn set_columns(self: &Rc<Self>, dual: bool) {
        let visible = self.active.get();
        self.single.set(if dual { None } else { Some(visible) });
        self.show_halves();
        self.halves[visible].current().focus_view();
        self.update_context();
    }

    /// Visible columns: in single-column mode only the active one, otherwise 1 and 2, with the third also 3.
    fn visible_halves(&self) -> Vec<usize> {
        match self.single.get() {
            Some(side) => vec![side],
            None if self.third.get() => vec![0, 1, 2],
            None => vec![0, 1],
        }
    }

    fn show_halves(&self) {
        let vis = self.visible_halves();
        for i in 0..self.halves.len() {
            self.half_boxes[i].set_visible(vis.contains(&i));
        }
        // the inner divider carries column 2 (and 3): with only the left column it stays hidden entirely
        self.inner_split.set_visible(vis.contains(&1) || vis.contains(&2));
    }

    /// Third column on/off (at most three). Off: whoever worked there ends up in the second.
    fn set_third(self: &Rc<Self>, on: bool) {
        if self.third.replace(on) == on {
            return;
        }
        self.show_halves();
        if on {
            self.set_active(2);
            self.halves[2].current().focus_view();
        } else if self.active.get() == 2 {
            self.set_active(1);
            self.halves[1].current().focus_view();
        }
        self.update_context();
    }

    /// Workspaces (and the column choice) either in their own row above the tabs or in the title
    /// bar – a setting. The title bar variant saves one row of height.
    fn place_workspaces(&self, place: &str) {
        if *self.ws_place.borrow() == place {
            return;
        }
        let lead = self.ws_lead.clone();
        let chooser = self.ws_chooser.clone();
        // take both out of wherever they are
        for w in [lead.upcast_ref::<gtk::Widget>(), chooser.upcast_ref()] {
            if let Some(parent) = w.parent() {
                if let Some(b) = parent.downcast_ref::<gtk::Box>() {
                    b.remove(w);
                } else if parent.is_ancestor(&self.header) || parent == *self.header.upcast_ref::<gtk::Widget>() {
                    self.header.remove(w);
                }
            }
        }
        if place == "titelleiste" {
            lead.set_hexpand(false);
            chooser.set_hexpand(false);
            self.header.pack_start(&lead);
            self.header.pack_end(&chooser);
            self.ws_row.set_visible(false);
            self.window.add_css_class("bereiche-oben");
        } else {
            lead.set_hexpand(true);
            chooser.set_hexpand(true);
            self.ws_row.append(&lead);
            self.ws_row.append(&chooser);
            self.ws_row.set_visible(true);
            self.window.remove_css_class("bereiche-oben");
        }
        *self.ws_place.borrow_mut() = place.to_string();
    }

    /// The column choice shows the current number of columns.
    fn update_column_icons(&self) {
        let open = self.visible_halves().len();
        if let Some(b) = self.layout_toggles.borrow().get(open - 1) {
            if !b.is_active() {
                b.set_active(true);
            }
        }
    }

    /// One, two or three columns. When the third is opened, all three get the same width.
    fn set_layout(self: &Rc<Self>, n: usize) {
        let before = self.visible_halves().len();
        if n == 1 {
            self.set_third(false);
            self.columns_button.set_active(false);
            return;
        }
        self.columns_button.set_active(true);
        self.set_third(n == 3);
        if n == 3 && before != 3 {
            let (outer, inner) = (self.halves_split.clone(), self.inner_split.clone());
            glib::idle_add_local_once(move || {
                if outer.width() > 0 {
                    outer.set_position(outer.width() / 3);
                }
                glib::idle_add_local_once(move || {
                    if inner.width() > 0 {
                        inner.set_position(inner.width() / 2);
                    }
                });
            });
        }
    }

    /// Single-column mode hides what needs a second column (context-dependent instead of explained).
    fn update_context(&self) {
        let dual = self.single.get().is_none();
        // the bar between the columns is switchable (“mittelleiste”, off by default)
        let bar = self.settings.borrow().flag("mittelleiste", false);
        self.middles[0].set_visible(dual && bar);
        self.middles[1].set_visible(dual && bar && self.third.get());
        self.grips[0].set_visible(dual && !bar);
        self.grips[1].set_visible(dual && !bar && self.third.get());
        // without the bar the divider shrinks to a fine line
        for p in [&self.halves_split, &self.inner_split] {
            if bar {
                p.remove_css_class("ohne-leiste");
            } else {
                p.add_css_class("ohne-leiste");
            }
        }
        // edge lines only along the white list area: a column whose right neighbour is the bar
        // gets a line on its right as well (the left line every column draws itself)
        let next_visible = [true, self.third.get(), false];
        for i in 0..3 {
            let root = self.halves[i].root();
            if dual && bar && next_visible[i] {
                root.add_css_class("rand-rechts");
            } else {
                root.remove_css_class("rand-rechts");
            }
        }
        self.update_column_icons();
        for w in self.dual_only.borrow().iter() {
            w.set_visible(dual);
        }
        self.update_middle();
    }

    fn toggle_columns(self: &Rc<Self>) {
        let b = &self.columns_button;
        b.set_active(!b.is_active());
    }

    /// Builds the function keys in the given style ("text", "symbol" or "beides" = both): one bar
    /// for the whole window (acts on the active column) and one per column (acts on that column).
    /// What is visible is what was chosen in the settings.
    fn build_fkeys(self: &Rc<Self>, style: &str) {
        *self.fkey_style.borrow_mut() = style.to_string();
        self.dual_only.borrow_mut().clear();
        self.fill_keys(&self.fkeys, style, None);
        for i in 0..3 {
            self.fill_keys(&self.half_keys[i], style, Some(i));
        }
        self.place_fkeys();
        self.update_context();
    }

    fn fill_keys(self: &Rc<Self>, target: &gtk::Box, style: &str, side: Option<usize>) {
        while let Some(child) = target.first_child() {
            target.remove(&child);
        }
        let keys: [(&str, &str, &str, fn(&Rc<Ctx>)); 6] = [
            ("F2", "Rename", "document-edit-symbolic", Ctx::rename),
            ("F3", "Open", "document-open-symbolic", Ctx::open),
            ("F5", "Copy", "edit-copy-symbolic", |c| c.transfer(Kind::Copy)),
            ("F6", "Move", "edit-cut-symbolic", |c| c.transfer(Kind::Move)),
            ("F7", "New folder", "folder-new-symbolic", Ctx::mkdir),
            ("F8", "Trash", "user-trash-symbolic", Ctx::trash),
        ];
        for (key, text, icon, f) in keys {
            let text = tr(text);
            let content = gtk::Box::new(gtk::Orientation::Horizontal, if side.is_some() { 5 } else { 10 });
            content.set_halign(gtk::Align::Center);
            let image = gtk::Image::from_icon_name(icon);
            image.set_widget_name("symbol");
            image.set_visible(style != "text");
            content.append(&image);
            let key_label = gtk::Label::new(Some(key));
            key_label.add_css_class("taste");
            content.append(&key_label);
            let l = gtk::Label::new(Some(text));
            l.set_widget_name("wort");
            l.set_ellipsize(pango::EllipsizeMode::End);
            l.set_visible(style != "symbol");
            content.append(&l);
            let tip = match side {
                Some(0) => trf("{key} {label} – first column", &[("key", &key), ("label", &text)]),
                Some(1) => trf("{key} {label} – second column", &[("key", &key), ("label", &text)]),
                Some(_) => trf("{key} {label} – third column", &[("key", &key), ("label", &text)]),
                None => format!("{key} {text}"),
            };
            let b = gtk::Button::builder().child(&content).tooltip_text(tip).hexpand(side.is_some()).build();
            b.add_css_class("flat");
            b.set_focus_on_click(false);
            let c = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(c) = c.upgrade() {
                    if let Some(i) = side {
                        c.set_active(i); // a column's bar acts on that column
                    }
                    f(&c);
                }
            });
            target.append(&b);
            if matches!(key, "F5" | "F6") {
                self.dual_only.borrow_mut().push(b.upcast());
            }
        }
    }

    /// Which function key bar is visible; with "per column" the bottom bar only stays for
    /// messages and running jobs, and only when there is something to show.
    fn place_fkeys(&self) {
        let per_half = *self.fkey_place.borrow() == "haelften";
        self.fkeys.set_visible(!per_half);
        for k in &self.half_keys {
            if let Some(row) = k.parent() {
                row.set_visible(per_half);
            }
        }
        self.update_bottom_bar();
        self.fit_seen.set((0, 0)); // rebuilt: make sure to measure next time
        self.fit_half_keys();
    }

    /// Function keys per column: if the words don't fit into the column's width, the word is left
    /// out (it is in the tooltip) and the rest of the chosen style stays; with enough room the
    /// words come back.
    fn fit_half_keys(&self) {
        if *self.fkey_place.borrow() != "haelften" {
            return;
        }
        let style = self.fkey_style.borrow().clone();
        for keys in &self.half_keys {
            let avail = keys.width();
            if avail <= 0 {
                continue;
            }
            // also measure hidden parts (a hidden element would otherwise report 0)
            let natural = |w: &gtk::Widget| match w.downcast_ref::<gtk::Label>() {
                Some(l) => l.create_pango_layout(Some(&l.text())).pixel_size().0,
                None => 16,
            };
            let mut needed = 0;
            let mut buttons = Vec::new();
            let mut child = keys.first_child();
            while let Some(b) = child {
                child = b.next_sibling();
                let Some(content) = b.downcast_ref::<gtk::Button>().and_then(|b| b.child()) else { continue };
                if !b.is_visible() {
                    continue;
                }
                let mut parts = Vec::new();
                let mut c = content.first_child();
                while let Some(w) = c {
                    c = w.next_sibling();
                    parts.push(w);
                }
                // room with word (and icon, if chosen): parts, spacing, button padding
                needed += parts
                    .iter()
                    .filter(|w| w.widget_name() != "symbol" || style != "text")
                    .filter(|w| w.widget_name() != "wort" || style != "symbol")
                    .map(natural)
                    .sum::<i32>()
                    + 5 * 2
                    + 16;
                buttons.push(parts);
            }
            needed += 4 * (buttons.len() as i32 - 1).max(0);
            let narrow = needed > avail;
            // only switch when something changes (the measurement runs on every rebuild)
            let key = (avail, needed);
            let seen = self.fit_seen.get();
            if keys == &self.half_keys[0] && seen == key {
                continue;
            }
            if keys == &self.half_keys[0] {
                self.fit_seen.set(key);
            }
            // too narrow: only the word goes (it stays in the tooltip); the icon shows only if it
            // was chosen – otherwise every style looked the same in a narrow column (the middle
            // one of three)
            for parts in buttons {
                for w in parts {
                    match w.widget_name().as_str() {
                        "wort" => w.set_visible(style != "symbol" && !narrow),
                        "symbol" => w.set_visible(style != "text"),
                        _ => {}
                    }
                }
            }
        }
    }

    fn update_bottom_bar(&self) {
        let per_half = *self.fkey_place.borrow() == "haelften";
        let busy = self.job_box.is_visible() || self.log_button.is_visible() || !self.message.text().is_empty();
        self.bottom_bar.set_visible(!per_half || busy);
    }

    // ---- Clipboard for files (the format other file managers use too) ----

    fn copy_files(self: &Rc<Self>, cut: bool) {
        let paths = self.active_pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        let uris: Vec<String> = paths
            .iter()
            .filter_map(|p| glib::filename_to_uri(p, None).ok().map(|u| u.to_string()))
            .collect();
        let gnome = format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"));
        let uri_list: String = uris.iter().map(|u| format!("{u}\r\n")).collect();
        let text = paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
        let bytes = |s: String| glib::Bytes::from_owned(s.into_bytes());
        let mut providers = vec![
            gdk::ContentProvider::for_bytes("x-special/gnome-copied-files", &bytes(gnome)),
            gdk::ContentProvider::for_bytes("text/uri-list", &bytes(uri_list)),
            gdk::ContentProvider::for_bytes("text/plain;charset=utf-8", &bytes(text)),
        ];
        if cut {
            providers.push(gdk::ContentProvider::for_bytes("application/x-kde-cutselection", &bytes("1".into())));
        }
        let _ = self.window.clipboard().set_content(Some(&gdk::ContentProvider::new_union(&providers)));
        let n = paths.len();
        *self.clip.borrow_mut() = Some((paths, cut));
        self.say(&if cut { trf("{n} item(s) cut.", &[("n", &n)]) } else { trf("{n} item(s) copied.", &[("n", &n)]) });
    }

    fn clipboard_has_files(&self) -> bool {
        let formats = self.window.clipboard().formats();
        formats.contain_mime_type("text/uri-list") || formats.contain_mime_type("x-special/gnome-copied-files")
    }

    fn paste(self: &Rc<Self>) {
        let Some(target) = self.active_pane().target_dir() else { return };
        let clipboard = self.window.clipboard();
        if clipboard.is_local() {
            let own = self.clip.borrow().clone();
            if let Some((paths, cut)) = own {
                self.finish_paste(paths, cut, target);
                return;
            }
        }
        let c = self.clone();
        glib::spawn_future_local(async move {
            let read = clipboard
                .read_future(&["x-special/gnome-copied-files", "text/uri-list"], glib::Priority::DEFAULT)
                .await;
            let Ok((stream, mime)) = read else {
                c.say(tr("There are no files on the clipboard."));
                return;
            };
            let mut data = Vec::new();
            while let Ok(chunk) = stream.read_bytes_future(65536, glib::Priority::DEFAULT).await {
                if chunk.is_empty() {
                    break;
                }
                data.extend_from_slice(&chunk);
            }
            let text = String::from_utf8_lossy(&data);
            let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
            let cut = mime == "x-special/gnome-copied-files" && lines.next() == Some("cut");
            let paths: Vec<PathBuf> = lines.filter_map(|l| glib::filename_from_uri(l).ok().map(|(p, _)| p)).collect();
            if paths.is_empty() {
                c.say(tr("There are no files on the clipboard."));
            } else {
                c.finish_paste(paths, cut, target);
            }
        });
    }

    fn finish_paste(self: &Rc<Self>, paths: Vec<PathBuf>, cut: bool, target: PathBuf) {
        if cut {
            // what was cut is pasted only once
            *self.clip.borrow_mut() = None;
            let _ = self.window.clipboard().set_content(None::<&gdk::ContentProvider>);
        }
        self.run_transfer(if cut { Kind::Move } else { Kind::Copy }, paths, target);
    }

    fn copy_path(self: &Rc<Self>) {
        let items = self.active_pane().selected_paths();
        let text = if items.is_empty() {
            self.active_pane().target_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            items.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n")
        };
        if !text.is_empty() {
            self.window.clipboard().set_text(&text);
            *self.clip.borrow_mut() = None;
        }
    }

    // ---- Properties, printing ----

    /// First selected item, otherwise the column's folder.
    fn subject(&self) -> Option<(crate::kern::entry::Entry, String)> {
        let pane = self.active_pane();
        if let Some(first) = pane.selected_typed().into_iter().next() {
            return Some(first);
        }
        let dir = pane.target_dir()?;
        let entry = crate::kern::entry::stat(&dir).ok()?;
        Some((entry, "inode/directory".into()))
    }

    fn show_info(self: &Rc<Self>) {
        if let Some((entry, content_type)) = self.subject() {
            info::show(&self.window, &entry, &content_type);
        }
    }

    fn print_selected(self: &Rc<Self>) {
        let items = self.active_pane().selected_typed();
        let Some((entry, content_type)) = items.first() else { return };
        if !print::printable(entry, content_type) {
            self.say(tr("Yotun Files does not print this file type itself – open it in a suitable program."));
            return;
        }
        if let Err(e) = print::print(&self.window, entry, content_type) {
            self.say(&trf("Printing: {error}", &[("error", &e)]));
        }
    }

    // ---- Collections from the menu ----

    /// Right-click “Add to collection” on something already in it: take it out again.
    fn remove_paths_from_collection(self: &Rc<Self>, name: &str, paths: &[PathBuf]) {
        let result = {
            let mut c = self.collections.borrow_mut();
            let mut result = Ok(());
            for p in paths {
                result = c.remove_folder(name, p);
                if result.is_err() {
                    break;
                }
            }
            result.and_then(|_| c.save().map_err(|e| e.to_string()))
        };
        match result {
            Ok(()) => {
                let what = match paths {
                    [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    many => trf("{n} items", &[("n", &many.len())]),
                };
                self.say(&trf("{folder} removed from “{collection}” – the folder itself remains.", &[("folder", &what), ("collection", &name)]));
                self.collections_changed(None);
                if let Some(s) = self.sidebar() {
                    s.refresh();
                }
            }
            Err(e) => self.say(&e),
        }
    }

    /// Right-click “Add to collection”: the selected files and folders (those already in it are
    /// skipped quietly).
    fn add_paths_to_collection(self: &Rc<Self>, name: &str, paths: &[PathBuf]) {
        let result = {
            let mut c = self.collections.borrow_mut();
            let mut added = 0;
            for p in paths {
                if c.add_folder(name, p).is_ok() {
                    added += 1;
                }
            }
            c.save().map(|_| added).map_err(|e| e.to_string())
        };
        match result {
            Ok(added) => {
                self.say(&trf("{n} item(s) added to “{name}”.", &[("n", &added), ("name", &name)]));
                self.collections_changed(None);
                if let Some(s) = self.sidebar() {
                    s.refresh();
                }
            }
            Err(e) => self.say(&e),
        }
    }

    fn new_collection_with_paths(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let c = self.clone();
        ask_text(&self.window, tr("New collection"), tr("Name of the collection"), "", false, move |name| {
            let created = c.collections.borrow_mut().create(&name);
            match created {
                Ok(()) => c.add_paths_to_collection(name.trim(), &paths),
                Err(e) => c.say(&e),
            }
        });
    }

    // ---- Open with, terminal, link, selection ----

    fn open_with(self: &Rc<Self>, app: &gio::AppInfo) {
        let paths = self.active_pane().selected_paths();
        if let Err(e) = platform::launch_with(app, &paths) {
            self.say(&trf("Opening failed: {error}", &[("error", &e)]));
        }
    }

    /// Free choice of program: recommended, all installed, own command, "always open with this".
    fn open_with_chooser(self: &Rc<Self>) {
        let items = self.active_pane().selected_typed();
        let Some((_, content_type)) = items.first().cloned() else { return };
        let paths: Vec<PathBuf> = items.into_iter().map(|(e, _)| e.path).collect();
        let c = Rc::downgrade(self);
        let say: Rc<dyn Fn(String)> = Rc::new(move |t| {
            if let Some(c) = c.upgrade() {
                c.say(&t);
            }
        });
        crate::ui::openwith::choose(&self.window, paths, content_type, say);
    }

    /// "Copy/Move to → Other folder …": type in the target.
    fn transfer_ask(self: &Rc<Self>, kind: Kind) {
        let sources = self.active_pane().selected_paths();
        if sources.is_empty() {
            return;
        }
        let suggestion = self.other_pane().target_dir().unwrap_or_else(glib::home_dir);
        let title = if kind == Kind::Copy { tr("Copy to") } else { tr("Move to") };
        let c = self.clone();
        ask_text(&self.window, title, &trf("{n} item(s) – target folder:", &[("n", &sources.len())]), &suggestion.to_string_lossy(), false, move |dir| {
            let dir = PathBuf::from(dir);
            if dir.is_dir() {
                c.run_transfer(kind, sources.clone(), dir);
            } else {
                c.say(&trf("Folder not found: {path}", &[("path", &dir.display())]));
            }
        });
    }

    fn open_terminal(self: &Rc<Self>) {
        let pane = self.active_pane();
        let dir = match pane.selected_items().into_iter().find(|e| e.is_dir) {
            Some(e) if pane.selected_items().len() == 1 => Some(e.path),
            _ => pane.target_dir(),
        };
        if let Some(dir) = dir {
            if let Err(e) = platform::open_terminal(&dir) {
                self.say(&e);
            }
        }
    }

    /// Create link(s): with two columns in the other column (like in Total Commander),
    /// with one column in the same folder as "Name (link)".
    fn make_links(self: &Rc<Self>) {
        let pane = self.active_pane();
        let sources = pane.selected_paths();
        if sources.is_empty() {
            return;
        }
        let (dir, suffix) = match (self.single.get(), self.other_pane().target_dir()) {
            (None, Some(other)) => (other, false),
            _ => match pane.target_dir() {
                Some(d) => (d, true),
                None => return,
            },
        };
        let mut made = 0;
        for src in &sources {
            let Some(name) = src.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let name = if suffix { trf("{name} (link)", &[("name", &name)]) } else { name };
            let link = crate::kern::ops::unique_target(&dir, &name);
            match platform::make_symlink(src, &link) {
                Ok(()) => {
                    made += 1;
                    self.push_undo(Undo::Created(vec![link]));
                }
                Err(e) => self.say(&trf("Link not created: {error}", &[("error", &e)])),
            }
        }
        if made > 0 {
            self.say(&trf("{n} link(s) created in {dir}.", &[("n", &made), ("dir", &dir.display())]));
            for p in self.all_panes() {
                p.reload();
            }
        }
    }

    fn select_by_pattern(self: &Rc<Self>) {
        let c = self.clone();
        ask_text(&self.window, tr("Select by pattern"), tr("Pattern, e.g. *.jpg or *.pdf; *.txt"), "*.", false, move |pattern| {
            let n = c.active_pane().select_pattern(&pattern);
            c.say(&trf("{n} item(s) match “{pattern}”.", &[("n", &n), ("pattern", &pattern)]));
        });
    }

    // ---- Context menu ----

    fn menu_by_keyboard(self: &Rc<Self>) {
        let root = self.active_pane().root();
        let (x, y) = (root.width() as f64 / 3.0, root.height() as f64 / 3.0);
        self.context_menu(root.upcast_ref(), x, y);
    }

    /// Menu for the selection of the active column. It only shows what makes sense for this selection.
    /// Longer lists (programs, tabs, collections) are in submenus ("›").
    fn context_menu(self: &Rc<Self>, widget: &gtk::Widget, x: f64, y: f64) {
        let pane = self.active_pane();
        let items = pane.selected_typed();
        let target = pane.target_dir();
        let in_trash = pane.is_trash();

        let popover = gtk::Popover::new();
        popover.add_css_class("dateimenue");
        popover.add_css_class("menu");
        popover.set_has_arrow(false);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);

        // Header: the path, on a subtle background (one item, several, or the folder itself)
        let path_text = match items.len() {
            0 => match pane.location() {
                Location::Trash => tr("Trash").to_string(),
                _ => target.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            },
            1 => items[0].0.path.to_string_lossy().into_owned(),
            n => {
                let dir = items[0].0.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                trf("{n} items in {dir}", &[("n", &n), ("dir", &dir)])
            }
        };
        // always one line; too long: shortened at the front so the last folders stay visible
        let path_label = gtk::Label::builder()
            .label(path_text.as_str())
            .tooltip_text(path_text.as_str())
            .single_line_mode(true)
            .ellipsize(pango::EllipsizeMode::Start)
            .max_width_chars(46)
            .width_chars(30)
            .xalign(0.0)
            .build();
        path_label.add_css_class("pfadangabe");
        path_label.set_can_focus(false); // don't select it all on opening
        let head = gtk::Box::new(gtk::Orientation::Vertical, 0);
        head.add_css_class("menukopf");
        head.append(&path_label);
        column.append(&head);

        let main = popover.clone();
        let add = |column: &gtk::Box, item: MenuItem| column.append(&menu_button(item, &main));
        let sep = |column: &gtk::Box| column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let act = |f: fn(&Rc<Ctx>)| -> Rc<dyn Fn()> {
            let c = Rc::downgrade(self);
            Rc::new(move || {
                if let Some(c) = c.upgrade() {
                    f(&c);
                }
            })
        };
        let item = |label: &str, keys: &str, f: Rc<dyn Fn()>| MenuItem::new(label, keys, f);

        if in_trash {
            // In the trash there is only what makes sense here
            if !items.is_empty() {
                add(&column, item(tr("Restore"), "", act(Ctx::restore_from_trash)));
                add(&column, item(tr("Delete permanently …"), tr("Del"), act(Ctx::delete_forever)));
                sep(&column);
            }
            add(&column, item(tr("Empty trash …"), "", act(Ctx::empty_trash)));
            if items.len() <= 1 {
                add(&column, item(tr("Properties"), tr("Alt+Enter"), act(Ctx::show_info)));
            }
            show_popover(&popover, &column, widget, x, y);
            return;
        }

        // Collect the entries; order, on/off and separators come from the settings
        let mut put: Vec<(&'static str, gtk::Widget)> = Vec::new();
        // ---- Open ----
        if items.len() == 1 {
            put.push(("oeffnen", menu_button(item(tr("Open"), tr("Enter"), act(Ctx::open)), &main)));
            if items[0].0.is_dir {
                put.push(("neuer_reiter", menu_button(item(tr("Open in new tab"), tr("Ctrl+Enter"), act(Ctx::open_in_new_tab)), &main)));
            }
        }
        if !items.is_empty() {
            let mut apps: Vec<MenuItem> = platform::apps_for(&items[0].1)
                .into_iter()
                .take(6)
                .map(|app| {
                    let (c, a) = (Rc::downgrade(self), app.clone());
                    MenuItem::new(&app.display_name(), "", Rc::new(move || {
                        if let Some(c) = c.upgrade() {
                            c.open_with(&a);
                        }
                    }))
                })
                .collect();
            if !apps.is_empty() {
                apps.push(MenuItem::separator());
            }
            apps.push(MenuItem::new(tr("Choose another application …"), "", act(Ctx::open_with_chooser)).styled("neu"));
            put.push(("oeffnen_mit", submenu_button(tr("Open with"), apps, &main)));
        }
        if items.is_empty() || (items.len() == 1 && items[0].0.is_dir) {
            put.push(("terminal", menu_button(item(tr("Open terminal here"), tr("Shift+F4"), act(Ctx::open_terminal)), &main)));
        }

        // ---- Icon bar at the top: copy, cut, paste, favorite, collection, trash ----
        // (these as icons instead of text entries)
        let mut bar: Vec<(&'static str, gtk::Button)> = Vec::new();
        if !items.is_empty() {
            bar.push(("kopieren", icon_action("edit-copy-symbolic", tr("Copy (Ctrl+C)"), &main, act(|c| c.copy_files(false)))));
            bar.push((
                "ausschneiden",
                icon_action("edit-cut-symbolic", tr("Cut – to move, then paste (Ctrl+X)"), &main, act(|c| c.copy_files(true))),
            ));
        }
        if target.is_some() && self.clipboard_has_files() {
            bar.push(("einfuegen", icon_action("edit-paste-symbolic", tr("Paste (Ctrl+V)"), &main, act(Ctx::paste))));
        }
        // Copy / move to another tab (also of the other column)
        if !items.is_empty() {
            let current = pane.clone();
            let tabs: Vec<(String, PathBuf)> = self
                .halves
                .iter()
                .enumerate()
                .flat_map(|(h, half)| {
                    let side = if h == 0 { tr("left") } else { tr("right") };
                    half.panes().into_iter().map(move |p| (side, p))
                })
                .filter(|(_, p)| !p.same(&current))
                .filter_map(|(side, p)| p.target_dir().map(|dir| (format!("{side} · {}", tab_label(&p.location())), dir)))
                .collect();
            for (kind, title) in [(Kind::Copy, tr("Copy to")), (Kind::Move, tr("Move to"))] {
                let mut entries: Vec<MenuItem> = tabs
                    .iter()
                    .map(|(label, dir)| {
                        let (c, d) = (Rc::downgrade(self), dir.clone());
                        MenuItem::new(label, "", Rc::new(move || {
                            if let Some(c) = c.upgrade() {
                                let sources = c.active_pane().selected_paths();
                                c.run_transfer(kind, sources, d.clone());
                            }
                        }))
                        .tooltip(&dir.to_string_lossy())
                    })
                    .collect();
                if !entries.is_empty() {
                    entries.push(MenuItem::separator());
                }
                let c = Rc::downgrade(self);
                entries.push(
                    MenuItem::new(tr("Other folder …"), "", Rc::new(move || {
                        if let Some(c) = c.upgrade() {
                            c.transfer_ask(kind);
                        }
                    }))
                    .styled("neu"),
                );
                put.push((if kind == Kind::Copy { "kopieren_nach" } else { "verschieben_nach" }, submenu_button(title, entries, &main)));
            }
            put.push(("verknuepfung", menu_button(item(tr("Create link"), tr("Ctrl+Shift+F5"), act(Ctx::make_links)), &main)));
        }
        put.push(("pfad", menu_button(item(if items.len() > 1 { tr("Copy paths") } else { tr("Copy path") }, "", act(Ctx::copy_path)), &main)));
        let last = self.undo.borrow().last().map(|u| u.describe());
        if let Some(what) = last {
            put.push(("rueckgaengig", menu_button(item(&trf("Undo: {what}", &[("what", &what)]), tr("Ctrl+Z"), act(Ctx::undo)), &main)));
        }

        // ---- Archive ----
        let archives = items.iter().any(|(e, _)| crate::kern::archive::kind_of(&e.name).is_some());
        if !items.is_empty() {
            if archives {
                put.push(("entpacken", menu_button(item(tr("Extract here"), "", act(Ctx::extract_here)), &main)));
                if items.len() == 1 {
                    put.push(("als_ordner", menu_button(item(tr("Open as folder"), "", act(Ctx::open_archive)), &main)));
                }
            }
            put.push(("zip", menu_button(item(tr("Pack as ZIP …"), "", act(Ctx::pack_zip)), &main)));
        }

        // ---- Collections: “Add to collection ›” lists the collections; it adds exactly what is
        // selected (files and folders), with nothing selected the current folder ----
        let adding: Vec<PathBuf> = if items.is_empty() {
            match pane.location() {
                Location::Dir(p) => vec![p],
                _ => Vec::new(),
            }
        } else {
            items.iter().map(|(e, _)| e.path.clone()).collect()
        };
        if !adding.is_empty() {
            let what = match adding.as_slice() {
                [one] => trf("“{name}”", &[("name", &one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())]),
                many => trf("{n} items", &[("n", &many.len())]),
            };
            let mut entries = vec![MenuItem::heading(&what)];
            let collections: Vec<(String, bool)> = self
                .collections
                .borrow()
                .items
                .iter()
                .map(|c| (c.name.clone(), adding.iter().all(|p| c.folders.contains(p))))
                .collect();
            for (name, contained) in collections {
                if contained {
                    // already in it: a click takes it out again (the files themselves stay)
                    let (c, a, n) = (Rc::downgrade(self), adding.clone(), name.clone());
                    entries.push(
                        MenuItem::new(&name, tr("✓ included – click removes"), Rc::new(move || {
                            if let Some(c) = c.upgrade() {
                                c.remove_paths_from_collection(&n, &a);
                            }
                        }))
                        .styled("enthalten"),
                    );
                } else {
                    let (c, a, n) = (Rc::downgrade(self), adding.clone(), name.clone());
                    entries.push(MenuItem::new(&name, "", Rc::new(move || {
                        if let Some(c) = c.upgrade() {
                            c.add_paths_to_collection(&n, &a);
                        }
                    })));
                }
            }
            entries.push(MenuItem::separator());
            let (c, a) = (Rc::downgrade(self), adding.clone());
            entries.push(
                MenuItem::new(tr("New collection …"), "", Rc::new(move || {
                    if let Some(c) = c.upgrade() {
                        c.new_collection_with_paths(a.clone());
                    }
                }))
                .styled("neu"),
            );
            put.push(("sammlung", submenu_button(tr("Add to collection"), entries, &main)));
        }
        // ---- Favorite (star): the selected folder, otherwise the current folder ----
        let fav_folder = match items.first() {
            Some((e, _)) if e.is_dir && items.len() == 1 => Some(e.path.clone()),
            Some(_) => None,
            None => match pane.location() {
                Location::Dir(p) => Some(p),
                _ => None,
            },
        };
        if let Some(folder) = fav_folder {
            let shown = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // Favorite: star – filled if the folder is already a favorite (a click removes it)
            let is_fav = platform::bookmarks().iter().any(|b| b.path == folder);
            let (c, f) = (Rc::downgrade(self), folder.clone());
            bar.push((
                "favorit",
                icon_action(
                    if is_fav { "starred-symbolic" } else { "non-starred-symbolic" },
                    &if is_fav {
                        trf("Remove “{name}” from favorites", &[("name", &shown)])
                    } else {
                        trf("Add “{name}” to favorites", &[("name", &shown)])
                    },
                    &main,
                    Rc::new(move || {
                        let Some(c) = c.upgrade() else { return };
                        let result = if is_fav { platform::remove_bookmark(&f) } else { platform::add_bookmark(&f) };
                        match result {
                            Ok(()) => c.favorites_changed(),
                            Err(e) => c.say(&trf("Favorite not changed: {error}", &[("error", &e)])),
                        }
                    }),
                ),
            ));
            if is_fav {
                if let Some((_, b)) = bar.last() {
                    b.add_css_class("favorit");
                }
            }
        }

        // ---- More ----
        if items.len() >= 2 {
            put.push(("stapel", menu_button(item(tr("Multiple actions …"), tr("Ctrl+M"), act(Ctx::batch)), &main)));
        }
        if items.len() == 1 {
            put.push(("umbenennen", menu_button(item(tr("Rename …"), "F2", act(Ctx::rename)), &main)));
            if print::printable(&items[0].0, &items[0].1) {
                put.push(("drucken", menu_button(item(tr("Print …"), tr("Ctrl+P"), act(Ctx::print_selected)), &main)));
            }
        }
        if items.is_empty() && target.is_some() {
            put.push(("neuer_ordner", menu_button(item(tr("New folder …"), "F7", act(Ctx::mkdir)), &main)));
        }
        let mut selection = Vec::new();
        if items.is_empty() {
            selection.push(MenuItem::new(tr("Select all"), tr("Ctrl+A"), act(|c| c.active_pane().select_all())));
        }
        selection.push(MenuItem::new(tr("By pattern …"), "Num +", act(Ctx::select_by_pattern)));
        selection.push(MenuItem::new(tr("Invert"), "Num *", act(|c| c.active_pane().invert_selection())));
        put.push(("auswahl", submenu_button(tr("Selection"), selection, &main)));
        if items.is_empty() || items.iter().any(|(e, _)| e.is_dir) {
            put.push(("ordnergroessen", menu_button(item(tr("Calculate folder sizes"), tr("Alt+Shift+Enter"), act(|c| c.active_pane().compute_folder_sizes())), &main)));
        }
        if items.len() <= 1 {
            put.push(("informationen", menu_button(item(tr("Properties"), tr("Alt+Enter"), act(Ctx::show_info)), &main)));
        }
        if !items.is_empty() {
            let b = icon_action("user-trash-symbolic", tr("Move to trash (Del) – can be restored"), &main, act(Ctx::trash));
            b.add_css_class("gefahr");
            bar.push(("papierkorb", b));
        }


        // collections switched off → entry gone
        if !self.settings.borrow().flag("sammlungen", true) {
            put.retain(|(id, _)| *id != "sammlung");
            bar.retain(|(id, _)| *id != "sammlung");
        }
        let (order, hidden) = {
            let s = self.settings.borrow();
            (crate::ui::settings_window::menu_order(&s), crate::ui::settings_window::menu_hidden(&s))
        };
        put.retain(|(id, _)| !hidden.iter().any(|h| h == id));
        bar.retain(|(id, _)| !hidden.iter().any(|h| h == id));
        if !bar.is_empty() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            row.add_css_class("symbolleiste");
            row.set_homogeneous(true);
            for (_, b) in bar {
                row.append(&b);
            }
            column.append(&row);
        }
        put.sort_by_key(|(id, _)| order.iter().position(|o| o == id).unwrap_or(usize::MAX));
        let group_of = |id: &str| crate::ui::settings_window::MENU.iter().find(|(m, _, _)| *m == id).map(|(_, _, g)| *g).unwrap_or(0);
        let mut last_group = None;
        for (id, w) in put {
            let g = group_of(id);
            if last_group.is_some_and(|l| l != g) {
                column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
            }
            last_group = Some(g);
            column.append(&w);
        }
        show_popover(&popover, &column, widget, x, y);
    }

    fn switch_pane(self: &Rc<Self>) {
        if self.single.get().is_some() {
            return; // with one column there is no other column
        }
        let vis = self.visible_halves();
        let pos = vis.iter().position(|i| *i == self.active.get()).unwrap_or(0);
        let next = vis[(pos + 1) % vis.len()];
        self.set_active(next);
        self.halves[next].current().focus_view();
    }

    // ---- Workspaces ----

    /// Write the current view into the settings: tabs of all columns,
    /// one/two columns, divider position.
    fn save_layout(&self) {
        let mut s = self.settings.borrow_mut();
        for half in &self.halves {
            half.save(&mut s);
        }
        s.set("zweispaltig", if self.single.get().is_some() { "0" } else { "1" });
        if let Some(side) = self.single.get() {
            s.set("einspaltig.seite", side.to_string());
        }
        s.set("dreispaltig", if self.third.get() { "1" } else { "0" });
        let sp = &self.halves_split;
        if self.single.get().is_none() && sp.width() > 0 {
            let r = sp.position() as f64 / sp.width() as f64;
            s.set("teilung", format!("{r:.3}"));
        }
        let sp = &self.inner_split;
        if self.single.get().is_none() && self.third.get() && sp.width() > 0 {
            let r = sp.position() as f64 / sp.width() as f64;
            s.set("teilung2", format!("{r:.3}"));
        }
    }

    /// Record the latest state in the active workspace.
    fn store_workspace(&self) {
        let mut w = self.workspaces.borrow_mut();
        if let Some(id) = w.active() {
            w.snapshot(id, &self.settings.borrow());
        }
        if let Err(e) = w.save() {
            eprintln!("Workspaces not saved: {e}");
        }
    }

    fn switch_workspace(self: &Rc<Self>, id: u32) {
        if self.workspaces.borrow().active() == Some(id) {
            self.rebuild_ws_bar();
            return;
        }
        self.save_layout();
        self.store_workspace();
        {
            let mut w = self.workspaces.borrow_mut();
            w.apply(id, &mut self.settings.borrow_mut());
            w.set_active(id);
            let _ = w.save();
        }
        let _ = self.settings.borrow().save();
        self.load_layout();
        self.rebuild_ws_bar();
        let name = self.workspaces.borrow().name(id);
        self.say(&trf("Workspace “{name}”", &[("name", &name)]));
    }

    /// Build the view from the settings (after switching the workspace).
    fn load_layout(self: &Rc<Self>) {
        self.ready.set(false); // don't list the opening of the tabs under "recently visited"
        let home = glib::home_dir();
        let downloads = glib::user_special_dir(glib::UserDirectory::Downloads).unwrap_or_else(|| home.clone());
        {
            let s = self.settings.borrow();
            self.halves[0].replace_all(&s, home);
            self.halves[1].replace_all(&s, downloads);
            self.halves[2].replace_all(&s, glib::home_dir());
        }
        for p in self.all_panes() {
            self.apply_pane_options(&p);
        }
        let (dual, side, ratio) = {
            let s = self.settings.borrow();
            (
                s.get("zweispaltig") != Some("0"),
                s.get("einspaltig.seite").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(2),
                s.get("teilung").and_then(|r| r.parse::<f64>().ok()).filter(|r| (0.1..=0.9).contains(r)).unwrap_or(0.5),
            )
        };
        if !dual {
            self.active.set(side);
        }
        if self.columns_button.is_active() != dual {
            self.columns_button.set_active(dual);
        } else {
            self.set_columns(dual);
        }
        let sp = &self.halves_split;
        if sp.width() > 0 {
            sp.set_position((sp.width() as f64 * ratio).round() as i32);
        }
        let third = self.settings.borrow().get("dreispaltig") == Some("1");
        self.set_third(third);
        let ratio2 = self.settings.borrow().get("teilung2").and_then(|r| r.parse::<f64>().ok()).filter(|r| (0.1..=0.9).contains(r)).unwrap_or(0.5);
        let sp = self.inner_split.clone();
        glib::idle_add_local_once(move || {
            if sp.width() > 0 {
                sp.set_position((sp.width() as f64 * ratio2).round() as i32);
            }
        });
        self.ready.set(true);
        let c = self.clone();
        glib::idle_add_local_once(move || {
            let side = c.single.get().unwrap_or(0);
            c.set_active(side);
            c.halves[side].current().focus_view();
            c.update_middle();
        });
    }

    /// "+": save the current view under a name as a new workspace.
    fn new_workspace(self: &Rc<Self>) {
        let n = self.workspaces.borrow().ids().len() + 1;
        let c = self.clone();
        ask_text(
            &self.window,
            tr("Save workspace"),
            tr("Name for the current view (all columns with their tabs):"),
            &trf("Workspace {n}", &[("n", &n)]),
            false,
            move |name| c.save_as_workspace(&name),
        );
    }

    fn save_as_workspace(self: &Rc<Self>, name: &str) {
        self.save_layout();
        self.store_workspace(); // the previous one keeps its state
        let id = {
            let mut w = self.workspaces.borrow_mut();
            let id = w.add(name, &self.settings.borrow());
            w.set_active(id);
            let _ = w.save();
            id
        };
        self.rebuild_ws_bar();
        self.say(&trf("Workspace “{name}” saved", &[("name", &self.workspaces.borrow().name(id))]));
    }

    fn rebuild_ws_bar(self: &Rc<Self>) {
        let bar = &self.ws_bar;
        while let Some(child) = bar.first_child() {
            bar.remove(&child);
        }
        let (ids, active) = {
            let w = self.workspaces.borrow();
            (w.ids(), w.active())
        };
        let mut group: Option<gtk::ToggleButton> = None;
        for id in ids {
            let name = self.workspaces.borrow().name(id);
            let b = gtk::ToggleButton::with_label(&name);
            b.add_css_class("bereich");
            b.set_focus_on_click(false);
            b.set_tooltip_text(Some(tr("Workspace: all columns with their tabs – right-click: rename, delete")));
            if let Some(g) = &group {
                b.set_group(Some(g));
            } else {
                group = Some(b.clone());
            }
            b.set_active(active == Some(id));
            let c = Rc::downgrade(self);
            b.connect_toggled(move |b| {
                if b.is_active() {
                    if let Some(c) = c.upgrade() {
                        // after the buttons have switched, not in the middle of it
                        glib::idle_add_local_once(move || c.switch_workspace(id));
                    }
                }
            });
            let right = gtk::GestureClick::builder().button(3).build();
            let (c, anchor) = (Rc::downgrade(self), b.clone());
            right.connect_pressed(move |_, _, _, _| {
                if let Some(c) = c.upgrade() {
                    c.workspace_menu(id, &anchor);
                }
            });
            b.add_controller(right);
            bar.append(&b);
        }
        let plus = icon_button("list-add-symbolic", tr("Save the current view as a new workspace"));
        plus.add_css_class("flat");
        plus.add_css_class("bereich-neu");
        plus.set_focus_on_click(false);
        plus.connect_clicked(action(self, Ctx::new_workspace));
        bar.append(&plus);
    }

    fn workspace_menu(self: &Rc<Self>, id: u32, anchor: &gtk::ToggleButton) {
        let popover = gtk::Popover::new();
        popover.add_css_class("menu");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
        column.add_css_class("menuspalte");
        let count = self.workspaces.borrow().ids().len();
        let rename = gtk::Button::with_label(tr("Rename …"));
        rename.add_css_class("flat");
        let (c, po) = (self.clone(), popover.clone());
        rename.connect_clicked(move |_| {
            po.popdown();
            let old = c.workspaces.borrow().name(id);
            let c2 = c.clone();
            ask_text(&c.window, tr("Rename workspace"), tr("New name:"), &old, false, move |name| {
                {
                    let mut w = c2.workspaces.borrow_mut();
                    w.rename(id, &name);
                    let _ = w.save();
                }
                c2.rebuild_ws_bar();
            });
        });
        column.append(&rename);
        // the last workspace can be deleted too: “Default” with the current view takes its place
        let delete = gtk::Button::with_label(tr("Delete …"));
        delete.add_css_class("flat");
        delete.add_css_class("gefahr");
        let (c, po) = (self.clone(), popover.clone());
        delete.connect_clicked(move |_| {
            po.popdown();
            let name = c.workspaces.borrow().name(id);
            let c2 = c.clone();
            if count <= 1 {
                crate::ui::dialogs::confirm(
                    &c.window,
                    tr("Delete workspace"),
                    &trf("Delete workspace “{name}”? It is the last one: “Default” with the current view takes its place. Folders and files stay as they are.", &[("name", &name)]),
                    tr("Delete"),
                    move || {
                        c2.save_layout();
                        {
                            let mut w = c2.workspaces.borrow_mut();
                            w.remove(id);
                            let new = w.add("Default", &c2.settings.borrow());
                            w.set_active(new);
                            let _ = w.save();
                        }
                        c2.rebuild_ws_bar();
                        c2.say(&trf("Workspace “{name}” deleted.", &[("name", &name)]));
                    },
                );
                return;
            }
            crate::ui::dialogs::confirm(
                &c.window,
                tr("Delete workspace"),
                &trf("Delete workspace “{name}”? Only the saved view disappears – folders and files stay as they are.", &[("name", &name)]),
                tr("Delete"),
                move || {
                    let was_active = c2.workspaces.borrow().active() == Some(id);
                    let next = c2.workspaces.borrow().ids().into_iter().find(|i| *i != id);
                    if was_active {
                        if let Some(next) = next {
                            c2.switch_workspace(next);
                        }
                    }
                    {
                        let mut w = c2.workspaces.borrow_mut();
                        w.remove(id);
                        let _ = w.save();
                    }
                    c2.rebuild_ws_bar();
                },
            );
        });
        column.append(&delete);
        popover.set_child(Some(&column));
        // hung on the row, not on the pill: otherwise the menu inherits the pill's colours and the
        // hovered entry's text vanished into its background
        let holder: gtk::Widget = anchor.parent().unwrap_or_else(|| anchor.clone().upcast());
        popover.set_parent(&holder);
        if let Some(b) = anchor.compute_bounds(&holder) {
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(b.x() as i32, b.y() as i32, b.width() as i32, b.height() as i32)));
        }
        popover.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        popover.popup();
        // Test run: YOTUN_FILES_TEST_BEREICHMENUE_BILD=<png> saves the menu (entry hovered) as a picture
        if let Ok(file) = std::env::var("YOTUN_FILES_TEST_BEREICHMENUE_BILD") {
            let (col, ren) = (column.clone(), rename.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                ren.set_state_flags(gtk::StateFlags::PRELIGHT, false);
                glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
                    save_widget_png(col.upcast_ref(), std::path::Path::new(&file));
                });
            });
        }
    }

    /// Arrows of the middle bar: move the selected entries of column `from` into the folder of the
    /// other one (asking on name clashes, and undoable like F6).
    /// Middle bar and Ctrl+Shift+→/←: column `to` opens the folder (or collection) of column `from`.
    fn same_folder(self: &Rc<Self>, from: usize, to: usize) {
        let location = self.halves[from].current().location();
        self.halves[to].current().open_location(location, true, vec![]);
    }

    /// Ctrl+Shift+→ / ←: the column right / left of the active one opens its folder.
    fn same_folder_to(self: &Rc<Self>, right: bool) {
        let a = self.active.get();
        let to = if right { a + 1 } else { a.wrapping_sub(1) };
        if self.visible_halves().contains(&to) {
            self.same_folder(a, to);
        }
    }

    /// Middle bar: move or copy the selection of column `from` into the column right next to it.
    fn across(self: &Rc<Self>, kind: Kind, from: usize, to: usize) {
        let source = self.halves[from].current();
        let sources = source.selected_paths();
        if sources.is_empty() {
            self.say(tr("Nothing selected."));
            return;
        }
        let Some(target) = self.halves[to].current().target_dir() else {
            self.say(tr("The collection on the other side has no folder yet."));
            return;
        };
        self.run_transfer(kind, sources, target);
    }

    /// Every pair of the middle bar is usable as soon as its source column has a selection.
    fn update_middle(&self) {
        let bars = self.mid_buttons.borrow();
        for (k, buttons) in bars.iter().enumerate() {
            if buttons.len() < 4 {
                continue;
            }
            let (Some(l), Some(r)) = (self.halves[k].try_current(), self.halves[k + 1].try_current()) else { return };
            let (left, right) = (l.selected_count(), r.selected_count());
            // pairs (→, ←): move and copy act on the column you work in, so only the arrows
            // pointing away from it are usable, and only with a selection there. A selection that
            // stays behind in another column does not count (in the leftmost column “←” makes no
            // sense, in the rightmost “→”).
            let active = self.active.get();
            for pair in [0, 2] {
                if let (Some(r), Some(l)) = (buttons.get(pair), buttons.get(pair + 1)) {
                    r.set_sensitive(active == k && left > 0);
                    l.set_sensitive(active == k + 1 && right > 0);
                }
            }
        }
    }

    /// Ctrl+U and the button in the first bar: the active and the other column swap their folders
    /// (so with two columns, left and right).
    fn swap(self: &Rc<Self>) {
        let a = self.active.get();
        let b = self.other_index();
        self.swap_pair(a.min(b), a.max(b));
    }

    fn swap_pair(self: &Rc<Self>, i: usize, j: usize) {
        let (left, right) = (self.halves[i].current(), self.halves[j].current());
        let (a, b) = (left.location(), right.location());
        left.open_location(b, true, vec![]);
        right.open_location(a, true, vec![]);
    }

    /// After a change to the collections: reload combined views, follow renamed ones,
    /// leave deleted ones.
    fn collections_changed(&self, renamed: Option<(String, String)>) {
        for pane in self.all_panes() {
            let Some(name) = pane.collection_name() else { continue };
            let name = match &renamed {
                Some((old, new)) if *old == name => new.clone(),
                _ => name,
            };
            if self.collections.borrow().get(&name).is_some() {
                pane.open_collection(name, false);
            } else {
                pane.navigate(glib::home_dir(), false, None);
            }
        }
    }

    fn open(self: &Rc<Self>) {
        self.active_pane().open_selected();
    }

    fn transfer(self: &Rc<Self>, kind: Kind) {
        let sources = self.active_pane().selected_paths();
        if sources.is_empty() {
            self.say(tr("Nothing selected."));
            return;
        }
        if self.single.get().is_some() {
            // Single column: ask for the target, the folder of the hidden column is suggested
            let suggestion = self.other_pane().target_dir().unwrap_or_else(glib::home_dir);
            let title = if kind == Kind::Copy { tr("Copy to") } else { tr("Move to") };
            let prompt = trf("{n} item(s) – target folder:", &[("n", &sources.len())]);
            let c = self.clone();
            ask_text(&self.window, title, &prompt, &suggestion.to_string_lossy(), false, move |dir| {
                let dir = PathBuf::from(dir);
                if dir.is_dir() {
                    c.run_transfer(kind, sources.clone(), dir);
                } else {
                    c.say(&trf("Folder not found: {path}", &[("path", &dir.display())]));
                }
            });
            return;
        }
        let Some(target) = self.other_pane().target_dir() else {
            self.say(tr("The collection in the other column has no folder yet."));
            return;
        };
        self.run_transfer(kind, sources, target);
    }

    fn run_transfer(self: &Rc<Self>, kind: Kind, sources: Vec<PathBuf>, target: PathBuf) {
        let count = sources.len();
        if self.busy.get() {
            self.queue.borrow_mut().push_back((kind, sources, target));
            self.update_queue_label();
            return;
        }
        let args: [(&str, &dyn std::fmt::Display); 2] = [("n", &count), ("dir", &target.display())];
        let (start_text, done_text) = match kind {
            Kind::Copy => (
                trf("Copying {n} item(s) to {dir} …", &args),
                trf("Done: {n} item(s) copied.", &args),
            ),
            Kind::Move => (
                trf("Moving {n} item(s) to {dir} …", &args),
                trf("Done: {n} item(s) moved.", &args),
            ),
        };
        self.say(&start_text);
        self.log_button.set_visible(false);
        self.busy.set(true);
        self.progress.set_fraction(0.0);
        // the total size is counted first (big folders take a moment)
        self.progress.set_text(Some(tr("Calculating size …")));
        self.head_bar.set_fraction(0.0);
        self.head_text.set_text(tr("Calculating size …"));
        self.head_job.set_visible(true);
        self.job_percent.set(Some(0));
        self.update_window_title();
        self.job_box.set_visible(true);
        self.pause_button.set_icon_name("media-playback-pause-symbolic");
        self.pause_button.set_tooltip_text(Some(tr("Pause")));
        self.update_queue_label();
        let control = std::sync::Arc::new(ops::Control::default());
        *self.control.borrow_mut() = Some(control.clone());
        let verify = self.verify.get();
        let trash_replaced = self.settings.borrow().flag("ersetzte_papierkorb", true);
        let (job_sources, job_target) = (sources.clone(), target.clone());

        let (tx, rx) = async_channel::unbounded();
        // Conflicts: the copy thread sends the question over and waits for the answer.
        let (ask_tx, ask_rx) = async_channel::unbounded::<(ops::Conflict, async_channel::Sender<ops::Answer>)>();
        std::thread::spawn(move || {
            let cancel = ops::Answer::new(ops::Decision::Cancel, true);
            ops::run(
                kind,
                &sources,
                &target,
                ops::Options { trash_replaced, verify, control },
                &mut |p| {
                    let _ = tx.send_blocking(p);
                },
                &mut |conflict| {
                    let (reply_tx, reply_rx) = async_channel::bounded(1);
                    if ask_tx.send_blocking((conflict.clone(), reply_tx)).is_err() {
                        return cancel.clone();
                    }
                    reply_rx.recv_blocking().unwrap_or(cancel.clone())
                },
            );
        });
        let c = self.clone();
        glib::spawn_future_local(async move {
            while let Ok((conflict, reply)) = ask_rx.recv().await {
                let (answer_tx, answer_rx) = async_channel::bounded(1);
                conflict::ask(&c.window, &conflict, move |answer| {
                    let _ = answer_tx.send_blocking(answer);
                });
                let answer = answer_rx.recv().await.unwrap_or(ops::Answer::new(ops::Decision::Cancel, true));
                let _ = reply.send(answer).await;
            }
        });
        let c = self.clone();
        glib::spawn_future_local(async move {
            // speed as a moving average – more honest than the total time since the start
            let mut last = (std::time::Instant::now(), 0u64);
            let mut rate: Option<f64> = None;
            while let Ok(p) = rx.recv().await {
                match p {
                    ops::Progress::Step { done, total, current } => {
                        let fraction = if total == 0 { 1.0 } else { done as f64 / total as f64 };
                        c.progress.set_fraction(fraction.min(1.0));
                        let now = std::time::Instant::now();
                        let dt = now.duration_since(last.0).as_secs_f64();
                        if dt >= 0.5 {
                            let r = done.saturating_sub(last.1) as f64 / dt;
                            rate = Some(match rate {
                                Some(old) => old * 0.7 + r * 0.3,
                                None => r,
                            });
                            last = (now, done);
                        }
                        let left = total.saturating_sub(done);
                        let time = match rate {
                            Some(r) if r > 1.0 && done < total => Some((remaining_time(left as f64 / r), format::size(r as u64))),
                            _ => None,
                        };
                        // calculated size, size left, time left
                        let summary = match &time {
                            Some((t, _)) => trf("{done} of {total} · {left} left · about {time}", &[
                                ("done", &format::size(done)),
                                ("total", &format::size(total)),
                                ("left", &format::size(left)),
                                ("time", t),
                            ]),
                            None => trf("{done} of {total} · {left} left", &[
                                ("done", &format::size(done)),
                                ("total", &format::size(total)),
                                ("left", &format::size(left)),
                            ]),
                        };
                        let speed = time.as_ref().map(|(_, sp)| format!(" · {sp}/s")).unwrap_or_default();
                        c.progress.set_text(Some(&format!("{summary}{speed} · {current}")));
                        c.head_bar.set_fraction(fraction.min(1.0));
                        c.head_text.set_text(&summary);
                        let percent = (fraction.min(1.0) * 100.0).floor() as u32;
                        if c.job_percent.get() != Some(percent) {
                            c.job_percent.set(Some(percent));
                            c.update_window_title();
                        }
                    }
                    ops::Progress::Finished { errors, skipped, cancelled, placed } => {
                        if !placed.is_empty() {
                            c.push_undo(Undo::Placed { kind, pairs: placed });
                        }
                        c.job_box.set_visible(false);
                        c.head_job.set_visible(false);
                        c.job_percent.set(None);
                        c.update_window_title();
                        c.busy.set(false);
                        *c.control.borrow_mut() = None;
                        let mut text = if cancelled { tr("Cancelled.").to_string() } else { done_text.clone() };
                        if skipped > 0 {
                            text.push(' ');
                            text.push_str(&trf("{n} skipped.", &[("n", &skipped)]));
                        }
                        if !errors.is_empty() {
                            text.push(' ');
                            text.push_str(&trf("{n} error(s).", &[("n", &errors.len())]));
                            match write_log(kind, &job_sources, &job_target, &errors) {
                                Ok(path) => {
                                    *c.last_log.borrow_mut() = Some(path);
                                    c.log_button.set_visible(true);
                                }
                                Err(e) => {
                                    text.push(' ');
                                    text.push_str(&trf("(Log not written: {error})", &[("error", &e)]));
                                }
                            }
                        }
                        c.say(&text);
                        for pane in c.all_panes() {
                            pane.reload();
                        }
                        // next job from the queue
                        let next = c.queue.borrow_mut().pop_front();
                        if let Some((k, src, dst)) = next {
                            let c2 = c.clone();
                            glib::idle_add_local_once(move || c2.run_transfer(k, src, dst));
                        } else {
                            c.update_queue_label();
                        }
                        break;
                    }
                }
            }
        });
    }

    fn toggle_pause(self: &Rc<Self>) {
        let control = self.control.borrow().clone();
        let Some(ctl) = control else { return };
        if ctl.is_paused() {
            ctl.resume();
            self.pause_button.set_icon_name("media-playback-pause-symbolic");
            self.pause_button.set_tooltip_text(Some(tr("Pause")));
        } else {
            ctl.pause();
            self.pause_button.set_icon_name("media-playback-start-symbolic");
            self.pause_button.set_tooltip_text(Some(tr("Resume")));
        }
    }

    fn update_queue_label(&self) {
        let n = self.queue.borrow().len();
        self.queue_label.set_text(&if n == 0 { String::new() } else { trf("+{n} waiting", &[("n", &n)]) });
        self.queue_label.set_visible(n > 0);
    }

    /// Multiple actions (Ctrl+M, right-click from two selected items): rename or sort into folders.
    fn batch(self: &Rc<Self>) {
        let pane = self.active_pane();
        let items = pane.selected_paths();
        if items.len() < 2 {
            self.say(tr("Select at least two items for multiple actions."));
            return;
        }
        // new folders go where the selection is (in a combined collection view: next to the first item)
        let base = pane
            .target_dir()
            .filter(|d| items.iter().all(|p| p.parent() == Some(d.as_path())))
            .or_else(|| items[0].parent().map(std::path::Path::to_path_buf))
            .unwrap_or_default();
        let c = self.clone();
        crate::ui::batch::open(&self.window, items, base, move |done| {
            let n = done.moved.len();
            let first = done.moved.first().map(|(_, to)| to.clone());
            if n > 0 {
                c.push_undo(Undo::Batch(done));
            }
            c.say(&trf("{n} item(s) changed – Ctrl+Z undoes all of it.", &[("n", &n)]));
            match first {
                Some(p) => c.active_pane().reload_select(p),
                None => c.active_pane().reload(),
            }
        });
    }

    fn mkdir(self: &Rc<Self>) {
        let pane = self.active_pane();
        let Some(dir) = pane.target_dir() else {
            self.say(tr("The collection has no folder yet."));
            return;
        };
        let c = self.clone();
        ask_text(&self.window, tr("New folder"), tr("Name of the new folder"), tr("New folder"), false, move |name| {
            if name.contains('/') {
                c.say(tr("The name must not contain a slash."));
                return;
            }
            let target = dir.join(&name);
            if std::fs::symlink_metadata(&target).is_ok() {
                // never overwrite: point at what is already there
                c.say(&trf("“{name}” already exists here – it is selected.", &[("name", &name)]));
                pane.reload_select(target);
                pane.focus_view();
                return;
            }
            match std::fs::create_dir(&target) {
                Ok(()) => {
                    c.push_undo(Undo::Created(vec![target.clone()]));
                    pane.reload_select(target);
                    pane.focus_view();
                }
                Err(e) => c.say(&trf("Folder not created: {error}", &[("error", &e)])),
            }
        });
    }

    fn rename(self: &Rc<Self>) {
        let pane = self.active_pane();
        let selected = pane.selected_items();
        if selected.len() != 1 {
            self.say(tr("Select exactly one item to rename."));
            return;
        }
        let entry = selected[0].clone();
        let c = self.clone();
        ask_text(&self.window, tr("Rename"), tr("New name"), &entry.name, !entry.is_dir, move |name| {
            if name.contains('/') {
                c.say(tr("The name must not contain a slash."));
                return;
            }
            let target = entry.path.with_file_name(&name);
            let finish = {
                let (c, pane, from) = (c.clone(), pane.clone(), entry.path.clone());
                move |to: PathBuf| match ops::rename_item(&from, &to) {
                    Ok(()) => {
                        c.push_undo(Undo::Renamed { from: from.clone(), to: to.clone() });
                        pane.reload_select(to);
                        pane.focus_view();
                    }
                    Err(e) => c.say(&trf("Renaming failed: {error}", &[("error", &e)])),
                }
            };
            // free, or the same file under another upper/lower case (FAT stick, SMB share): just
            // rename – never the conflict dialog, whose “replace” would trash the file itself
            if target == entry.path || std::fs::symlink_metadata(&target).is_err() || ops::is_case_variant(&entry.path, &target) {
                finish(target);
                return;
            }
            // the name exists already: the same choices as when copying – replace (only if newer),
            // rename to another name, skip (no “merge”, no “for all” for a single item)
            let conflict = ops::Conflict {
                source: entry.path.clone(),
                existing: target.clone(),
                source_is_dir: entry.is_dir,
                existing_is_dir: target.is_dir(),
            };
            let c2 = c.clone();
            let shown = conflict.clone();
            conflict::ask_with(&c.window, &shown, false, false, move |answer| {
                let replace = match answer.decision {
                    ops::Decision::Replace => true,
                    ops::Decision::ReplaceIfNewer => {
                        let newer = ops::modified(&conflict.source) > ops::modified(&conflict.existing);
                        if !newer {
                            c2.say(&trf("“{name}” was kept: the existing file is not older.", &[("name", &name)]));
                        }
                        newer
                    }
                    ops::Decision::KeepBoth => {
                        let wanted = answer.name.filter(|n| !n.is_empty() && !n.contains('/')).unwrap_or(name.clone());
                        let folder = target.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
                        finish(ops::unique_target(&folder, &wanted));
                        return;
                    }
                    _ => return,
                };
                if replace && conflict.both_files() {
                    // the existing file goes to the trash first (restorable), then the rename
                    if let Err(e) = platform::trash(&target) {
                        c2.say(&trf("Renaming failed: {error}", &[("error", &e)]));
                        return;
                    }
                    finish(target.clone());
                }
            });
        });
    }

    fn trash(self: &Rc<Self>) {
        if self.active_pane().is_trash() {
            self.delete_forever();
            return;
        }
        if self.settings.borrow().flag("rueckfrage_papierkorb", false) {
            let n = self.active_pane().selected_paths().len();
            if n == 0 {
                return;
            }
            let c = self.clone();
            crate::ui::dialogs::confirm(
                &self.window,
                tr("Move to trash?"),
                &trf("Move {n} item(s) to the trash? Everything can be restored from there.", &[("n", &n)]),
                tr("Move to trash"),
                move || c.trash_now(),
            );
            return;
        }
        self.trash_now();
    }

    fn trash_now(self: &Rc<Self>) {
        let pane = self.active_pane();
        let paths = pane.selected_paths();
        if paths.is_empty() {
            self.say(tr("Nothing selected."));
            return;
        }
        pane.remember_position();
        let mut errors = Vec::new();
        let mut trashed = Vec::new();
        for path in &paths {
            match platform::trash(path) {
                Ok(()) => trashed.push(path.clone()),
                Err(e) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    errors.push(format!("{name}: {e}"));
                }
            }
        }
        if !trashed.is_empty() {
            self.push_undo(Undo::Trashed(trashed));
        }
        if errors.is_empty() {
            self.say(&trf("{n} item(s) moved to the trash.", &[("n", &paths.len())]));
        } else {
            self.say(&trf("{n} error(s): {list}", &[("n", &errors.len()), ("list", &errors.join(" · "))]));
        }
        pane.reload_after_removal();
    }

    // ---- Archive ----

    fn extract_here(self: &Rc<Self>) {
        let archives: Vec<PathBuf> = self
            .active_pane()
            .selected_paths()
            .into_iter()
            .filter(|p| p.file_name().is_some_and(|n| crate::kern::archive::kind_of(&n.to_string_lossy()).is_some()))
            .collect();
        if archives.is_empty() {
            return;
        }
        self.say(&trf("Extracting {n} archive(s) …", &[("n", &archives.len())]));
        let c = self.clone();
        self.background(
            move || archives.iter().map(|a| crate::kern::archive::extract(a).map_err(|e| format!("{}: {e}", a.display()))).collect::<Vec<_>>(),
            move |results| {
                let made: Vec<PathBuf> = results.iter().filter_map(|r| r.as_ref().ok().cloned()).collect();
                let errors: Vec<String> = results.into_iter().filter_map(|r| r.err()).collect();
                if !made.is_empty() {
                    c.push_undo(Undo::Created(made.clone()));
                }
                c.say(&if errors.is_empty() {
                    trf("Extracted to {names}.",
                        &[("names", &made.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", "))],
                    )
                } else {
                    errors.join(" · ")
                });
                c.active_pane().reload();
            },
        );
    }

    fn pack_zip(self: &Rc<Self>) {
        let sources = self.active_pane().selected_paths();
        if sources.is_empty() {
            return;
        }
        // one item → its name, several → the name of their folder
        let suggestion = crate::kern::archive::suggested_name(&sources);
        let c = self.clone();
        ask_text(&self.window, tr("Pack as ZIP"), tr("Name of the archive"), &suggestion, false, move |name| {
            let sources = sources.clone();
            c.say(tr("Packing …"));
            let c2 = c.clone();
            c.background(
                move || crate::kern::archive::pack_zip(&sources, &name).map_err(|e| e.to_string()),
                move |result| {
                    match result {
                        Ok(zip) => {
                            c2.push_undo(Undo::Created(vec![zip.clone()]));
                            c2.say(&trf("Packed: {path}", &[("path", &zip.display())]));
                            c2.active_pane().reload_select(zip);
                        }
                        Err(e) => c2.say(&trf("Packing failed: {error}", &[("error", &e)])),
                    }
                },
            );
        });
    }

    fn open_archive(self: &Rc<Self>) {
        let items = self.active_pane().selected_items();
        let Some(archive) = items
            .first()
            .filter(|e| !e.is_dir && crate::kern::archive::kind_of(&e.name).is_some())
            .map(|e| e.path.clone())
        else {
            return;
        };
        let c = self.clone();
        platform::open_archive_as_folder(&archive, self.window.upcast_ref(), move |result| match result {
            Ok(path) => c.halves[c.active.get()].new_tab(Some(Location::Dir(path))),
            Err(e) => {
                if std::env::var_os("YOTUN_FILES_DEBUG").is_some() {
                    eprintln!("Archive error: {e}");
                }
                c.say(&e)
            }
        });
    }

    /// Work in the background, result back in the UI.
    fn background<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(work());
        });
        glib::spawn_future_local(async move {
            if let Ok(v) = rx.recv().await {
                done(v);
            }
        });
    }

    // ---- Settings ----

    fn open_settings(self: &Rc<Self>) {
        self.open_settings_at("");
    }

    fn open_settings_at(self: &Rc<Self>, start_page: &'static str) {
        let c = Rc::downgrade(self);
        let hooks = crate::ui::settings_window::Hooks {
            settings: self.settings.clone(),
            changed: Rc::new(move |key| {
                if let Some(c) = c.upgrade() {
                    c.apply_setting(key);
                }
            }),
            shortcuts: SHORTCUTS.iter().map(|&(keys, what)| (tr(keys), tr(what))).collect(),
            make_default: Rc::new(switch_default),
            current_default: Rc::new(|| match current_folder_default() {
                Some(id) if id == crate::kern::standard::ID => "Yotun Files".to_string(),
                // the program's own name from its launcher, otherwise the launcher's id
                Some(other) => gio::DesktopAppInfo::new(&other)
                    .map(|app| app.display_name().to_string())
                    .unwrap_or_else(|| other.trim_end_matches(".desktop").to_string()),
                None => tr("unknown").into(),
            }),
            start_page,
        };
        crate::ui::settings_window::open(&self.window, hooks);
    }

    /// Writes everything that is kept between starts (also before a language switch).
    fn save_state(&self) {
        self.save_layout();
        self.store_workspace();
        let mut s = self.settings.borrow_mut();
        s.set("funktionstasten", self.fkey_style.borrow().clone());
        s.set("pruefsumme", if self.verify.get() { "1" } else { "0" });
        if let Some(sb) = self.sidebar() {
            s.set("seitenleiste", if sb.tree_visible() { "ordner" } else { "orte" });
        }
        s.set("tippen", if self.type_jump.get() { "springen" } else { "filtern" });
        if let Err(e) = s.save() {
            eprintln!("Settings not saved: {e}");
        }
    }

    /// Language chosen in the settings: the whole window is rebuilt in the new language at once –
    /// same folders, tabs, columns and size – and the settings reopen on the same page.
    /// During a running copy/move the switch waits until it is finished.
    fn switch_language(self: &Rc<Self>) {
        if self.busy.get() || !self.queue.borrow().is_empty() {
            let c = self.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || c.switch_language());
            return;
        }
        let setting = self.settings.borrow().get("language").unwrap_or("system").to_string();
        crate::i18n::set_language(&setting);
        let Some(app) = self.window.application() else { return };
        self.save_state();
        RESTORE_GEOMETRY.with(|g| g.set(Some((self.window.width(), self.window.height(), self.window.is_maximized()))));
        // the old window lets go of everything it watches and of its own style
        for p in self.all_panes() {
            p.shutdown();
        }
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&display, &self.font_css);
        }
        let old = self.window.clone();
        let dialogs: Vec<gtk::Window> = gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .filter(|w| w.transient_for().as_ref() == Some(old.upcast_ref::<gtk::Window>()))
            .collect();
        build(&app, self.settings.clone());
        for d in dialogs {
            d.destroy();
        }
        old.destroy();
        if let Some(new) = CURRENT.with(|w| w.borrow().upgrade()) {
            glib::idle_add_local_once(move || new.open_settings_at("sprache"));
        }
    }

    /// A setting has changed: save and apply it.
    fn apply_setting(self: &Rc<Self>, key: &str) {
        let _ = self.settings.borrow().save();
        match key {
            "mittelleiste" => self.update_context(),
            "mittelleiste_titel" => {
                let on = self.settings.borrow().flag("mittelleiste_titel", false);
                for l in self.mid_titles.borrow().iter() {
                    l.set_visible(on);
                }
            }
            "language" => {
                // after the settings window's own handler has finished
                let c = self.clone();
                glib::idle_add_local_once(move || c.switch_language());
            }
            "mac-optik" => {
                let want = self.settings.borrow().flag("mac-optik", true);
                if let Some(app) = self.window.application() {
                    let now = app
                        .lookup_action("mac-optik")
                        .and_then(|a| a.state())
                        .and_then(|v| v.get::<bool>())
                        .unwrap_or(true);
                    if now != want {
                        app.activate_action("mac-optik", None);
                    }
                }
            }
            "zoom_standard" => {
                let level = self.settings.borrow().get("zoom_standard").and_then(|v| v.parse::<usize>().ok()).unwrap_or(2);
                for p in self.all_panes() {
                    p.set_zoom_level(level);
                }
            }
            "sammlungen" => {
                self.apply_all();
                if !self.settings.borrow().flag("sammlungen", true) {
                    // leave open combined views
                    for p in self.all_panes() {
                        if p.collection_name().is_some() {
                            p.navigate(glib::home_dir(), false, None);
                        }
                    }
                }
            }
            _ => self.apply_all(),
        }
    }

    fn apply_pane_options(&self, pane: &Pane) {
        let s = self.settings.borrow();
        pane.apply_options(
            s.flag("git", true),
            s.flag("vorschaubilder", true),
            s.flag("vorschaubilder_netz", false),
            crate::ui::pane::ClickOpens::from_setting(s.get("klick_oeffnet"), s.flag("einfachklick", false)),
        );
    }

    /// Apply all settings (at start and after every change).
    fn apply_all(self: &Rc<Self>) {
        let (style, jump, verify, rows, sidebar_opts) = {
            let s = self.settings.borrow();
            let collections = s.flag("sammlungen", true);
            (
                s.get("funktionstasten").unwrap_or("text").to_string(),
                s.get("tippen") != Some("filtern"),
                s.flag("pruefsumme", false),
                s.get("zeilen").unwrap_or("eng").to_string(),
                crate::ui::sidebar::SidebarOptions {
                    favorites: s.flag("leiste_favoriten", true),
                    collections,
                    // always shown (not switchable any more)
                    places: true,
                    trash: true,
                    drives: true,
                    servers: s.flag("leiste_server", true),
                    recent: true,
                    recent_count: s.get("zuletzt_anzahl").and_then(|v| v.parse().ok()).unwrap_or(12),
                },
            )
        };
        let place = self.settings.borrow().get("funktionstasten-ort").unwrap_or("fenster").to_string();
        let place_changed = *self.fkey_place.borrow() != place;
        *self.fkey_place.borrow_mut() = place;
        if *self.fkey_style.borrow() != style {
            self.build_fkeys(&style);
        } else if place_changed {
            self.place_fkeys();
        }
        // Window buttons: as in the system (default), on the left like on the Mac, or on the right
        let side = self.settings.borrow().get("fensterknoepfe").unwrap_or("system").to_string();
        crate::ui::set_button_side(&side);
        self.header.set_decoration_layout(crate::ui::button_layout(true).as_deref());
        self.type_jump.set(jump);
        self.verify.set(verify);
        for p in self.all_panes() {
            p.set_type_jump(jump);
            self.apply_pane_options(&p);
        }
        for r in ["eng", "normal", "luftig"] {
            self.window.remove_css_class(&format!("zeilen-{r}"));
        }
        self.window.add_css_class(&format!("zeilen-{rows}"));
        if let Some(sb) = self.sidebar() {
            sb.set_options(sidebar_opts);
        }
        self.scale_font();
        // workspaces and tabs can be switched off (Settings → Window layout)
        let (workspaces_on, tabs_on) = {
            let s = self.settings.borrow();
            (s.flag("arbeitsbereiche", true), s.flag("reiter", true))
        };
        self.ws_lead.set_visible(workspaces_on);
        let place = self.settings.borrow().get("arbeitsbereiche_ort").unwrap_or("zeile").to_string();
        self.place_workspaces(&place);
        for half in &self.halves {
            half.set_tabs_enabled(tabs_on);
        }
        crate::ui::farben::apply(&self.settings.borrow(), self.window.upcast_ref());
        // region formats (numbers, dates, sizes): lists are refilled when they change
        let region = format::prefs_from(&self.settings.borrow());
        if region != format::prefs() {
            format::set_prefs(region);
            for p in self.all_panes() {
                p.reload();
            }
        }
        crate::ui::set_traffic_lights(self.settings.borrow().get("knopfform") == Some("ampel"));
        crate::ui::mark_window(&self.window);
        let colorful = self.settings.borrow().get("symbole").unwrap_or("bunt") == "bunt";
        if colorful != crate::ui::symbole::enabled() {
            crate::ui::symbole::set_enabled(colorful);
            for p in self.all_panes() {
                p.redraw_icons();
            }
        }
        // The "⋯" menu no longer exists – but the actions keep the state for saving
        for (name, value) in [("funktionstasten", style.to_variant()), ("tippen", (if jump { "springen" } else { "filtern" }).to_variant()), ("pruefen", verify.to_variant())] {
            if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_state(&value);
            }
        }
    }

    /// Font size relative to the window width (setting "Font grows with the window").
    /// The reference is the width when switching it on: there the font stays as it is (100 %).
    /// In 5 % steps from 80 to 170 %, so that not every pixel is re-applied while dragging.
    fn scale_font(&self) {
        let width = self.window.width();
        let percent = {
            let mut s = self.settings.borrow_mut();
            if !s.flag("schrift-mit-fenster", false) {
                if s.get("schrift-bezug").is_some_and(|b| !b.is_empty()) {
                    s.set("schrift-bezug", ""); // take it anew the next time it is switched on
                }
                100
            } else if width < 200 {
                return; // window not measured yet
            } else {
                let base = s.get("schrift-bezug").and_then(|b| b.parse::<i32>().ok()).filter(|b| *b >= 200);
                let base = match base {
                    Some(b) => b,
                    None => {
                        s.set("schrift-bezug", width.to_string());
                        let _ = s.save();
                        width
                    }
                };
                let raw = width as f64 / base as f64 * 100.0;
                ((raw / 5.0).round() as i32 * 5).clamp(80, 170)
            }
        };
        if self.font_percent.replace(percent) == percent {
            return;
        }
        let css = if percent == 100 {
            String::new()
        } else {
            format!("window.hauptfenster {{ font-size: {percent}%; }}")
        };
        self.font_css.load_from_string(&css);
    }

    // ---- Undo ----

    fn push_undo(&self, step: Undo) {
        let mut u = self.undo.borrow_mut();
        u.push(step);
        if u.len() > 30 {
            u.remove(0);
        }
    }

    /// Undoes the last step. Copies and new items go to the trash (nothing is deleted
    /// permanently), moved and renamed items return to their old place.
    fn undo(self: &Rc<Self>) {
        let Some(step) = self.undo.borrow_mut().pop() else {
            self.say(tr("Nothing to undo."));
            return;
        };
        let what = step.describe();
        let mut problems = Vec::new();
        match step {
            Undo::Placed { kind: Kind::Copy, pairs } => {
                for (_, dst) in pairs {
                    if let Err(e) = platform::trash(&dst) {
                        problems.push(format!("{}: {e}", dst.display()));
                    }
                }
            }
            Undo::Placed { kind: Kind::Move, pairs } => {
                for (src, dst) in pairs.into_iter().rev() {
                    if std::fs::symlink_metadata(&src).is_ok() {
                        problems.push(trf("{path}: something is already at the old place", &[("path", &src.display())]));
                        continue;
                    }
                    if let Some(parent) = src.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::rename(&dst, &src) {
                        Ok(()) => {}
                        // other drive: move it back as a job (with progress)
                        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
                            if let Some(parent) = src.parent() {
                                self.run_transfer(Kind::Move, vec![dst], parent.to_path_buf());
                            }
                        }
                        Err(e) => problems.push(format!("{}: {e}", dst.display())),
                    }
                }
            }
            Undo::Renamed { from, to } => {
                if std::fs::symlink_metadata(&from).is_ok() {
                    problems.push(trf("“{path}” exists again", &[("path", &from.display())]));
                } else if let Err(e) = std::fs::rename(&to, &from) {
                    problems.push(e.to_string());
                }
            }
            Undo::Created(paths) => {
                for p in paths {
                    if let Err(e) = platform::trash(&p) {
                        problems.push(format!("{}: {e}", p.display()));
                    }
                }
            }
            Undo::Trashed(paths) => {
                let trash = platform::trash_dir();
                let list = crate::kern::trash::list(&trash).unwrap_or_default();
                for p in paths {
                    // the most recent entry with this origin
                    let hit = list
                        .iter()
                        .filter(|t| t.origin.as_ref() == Some(&p))
                        .max_by(|a, b| a.deleted.cmp(&b.deleted));
                    match hit {
                        Some(t) => {
                            if let Err(e) = crate::kern::trash::restore(&trash, &t.file) {
                                problems.push(format!("{}: {e}", p.display()));
                            }
                        }
                        None => problems.push(trf("{path}: no longer in the trash", &[("path", &p.display())])),
                    }
                }
            }
            Undo::Batch(done) => problems.extend(crate::kern::batch::undo(&done)),
        }
        if problems.is_empty() {
            self.say(&trf("Undone: {what}.", &[("what", &what)]));
        } else {
            self.say(&trf("Undone: {what} – {n} problem(s): {list}",
                &[("what", &what), ("n", &problems.len()), ("list", &problems.join(" · "))],
            ));
        }
        for p in self.all_panes() {
            p.reload();
        }
    }

    // ---- Trash ----

    fn restore_from_trash(self: &Rc<Self>) {
        let paths = self.active_pane().selected_paths();
        let trash = platform::trash_dir();
        let (mut ok, mut errors) = (Vec::new(), Vec::new());
        for p in &paths {
            match crate::kern::trash::restore(&trash, p) {
                Ok(back) => ok.push(back),
                Err(e) => errors.push(format!("{}: {e}", p.display())),
            }
        }
        if errors.is_empty() {
            self.say(&trf("{n} item(s) restored.", &[("n", &ok.len())]));
        } else {
            self.say(&trf("{n} restored, {errors} error(s): {list}",
                &[("n", &ok.len()), ("errors", &errors.len()), ("list", &errors.join(" · "))],
            ));
        }
        for p in self.all_panes() {
            p.reload();
        }
    }

    /// Delete permanently (only in the trash) – with confirmation, because it cannot be reversed.
    fn delete_forever(self: &Rc<Self>) {
        let paths = self.active_pane().selected_paths();
        if paths.is_empty() {
            return;
        }
        let c = self.clone();
        crate::ui::dialogs::confirm(
            &self.window,
            tr("Delete permanently?"),
            &trf("{n} item(s) will be deleted permanently. This cannot be undone.", &[("n", &paths.len())]),
            tr("Delete permanently"),
            move || {
                let trash = platform::trash_dir();
                let failed: Vec<String> = paths
                    .iter()
                    .filter_map(|p| crate::kern::trash::delete(&trash, p).err().map(|e| format!("{}: {e}", p.display())))
                    .collect();
                c.say(&if failed.is_empty() { tr("Deleted permanently.").to_string() } else { failed.join(" · ") });
                c.active_pane().reload();
            },
        );
    }

    fn empty_trash(self: &Rc<Self>) {
        let trash = platform::trash_dir();
        let count = crate::kern::trash::list(&trash).map(|l| l.len()).unwrap_or(0);
        if count == 0 {
            self.say(tr("The trash is empty."));
            return;
        }
        let c = self.clone();
        crate::ui::dialogs::confirm(
            &self.window,
            tr("Empty trash?"),
            &trf("All {n} items in the trash will be deleted permanently. This cannot be undone.", &[("n", &count)]),
            tr("Empty trash"),
            move || {
                let trash = platform::trash_dir();
                let mut failed = 0;
                for t in crate::kern::trash::list(&trash).unwrap_or_default() {
                    if crate::kern::trash::delete(&trash, &t.file).is_err() {
                        failed += 1;
                    }
                }
                c.say(&if failed == 0 { tr("Trash emptied.").to_string() } else { trf("{n} item(s) not deleted.", &[("n", &failed)]) });
                for p in c.all_panes() {
                    if p.is_trash() {
                        p.reload();
                    }
                }
            },
        );
    }

    /// Favorites changed (star, Ctrl+D, sidebar): update the sidebar and all stars.
    fn favorites_changed(&self) {
        if let Some(s) = self.sidebar() {
            s.refresh();
        }
        for p in self.all_panes() {
            p.update_star();
        }
    }

    fn add_favorite(self: &Rc<Self>) {
        let Location::Dir(path) = self.active_pane().location() else {
            self.say(tr("Only folders can become favorites."));
            return;
        };
        match platform::add_bookmark(&path) {
            Ok(()) => {
                self.say(&trf("{path} is now a favorite.", &[("path", &path.display())]));
                self.favorites_changed();
            }
            Err(e) => self.say(&trf("Favorite not created: {error}", &[("error", &e)])),
        }
    }

    fn connect_server(self: &Rc<Self>) {
        let c = self.clone();
        ask_text(
            &self.window,
            tr("Connect to server"),
            tr("Address, e.g. smb://server/share or sftp://user@server/"),
            "smb://",
            false,
            move |uri| c.open_server(uri, true),
        );
    }

    /// Connects (if needed) and opens a server in the active column. `remember`: a new address
    /// from “Connect to server …” is added to the servers in the sidebar.
    fn open_server(self: &Rc<Self>, uri: String, remember: bool) {
        // already connected: open right away (bare address: its home folder is reported again
        // by connecting, which is instant for a connected server)
        // shown and saved without a password that may have been typed into the address
        let shown = crate::kern::servers::without_password(&uri);
        self.say(&trf("Connecting to {uri} …", &[("uri", &shown)]));
        let c = self.clone();
        let op = crate::ui::dialogs::mount_operation(self.window.upcast_ref());
        platform::connect_server(&uri, &op, move |result| match result {
            Ok(path) => {
                c.say(&trf("Connected: {uri}", &[("uri", &shown)]));
                if remember {
                    let mut s = crate::kern::servers::Servers::load(platform::config_dir().join("server"));
                    s.add(&crate::kern::servers::name_for(&shown), &shown);
                    let _ = s.save();
                }
                let pane = c.active_pane();
                pane.navigate(path, true, None);
                pane.focus_view();
                if let Some(s) = c.sidebar() {
                    s.refresh();
                }
            }
            Err(e) => c.say(&e),
        });
    }
}

/// Time left in words: “40 s”, “3 min”, “1 h 20 min”.
fn remaining_time(secs: f64) -> String {
    let secs = secs.round().max(1.0) as u64;
    if secs < 60 {
        trf("{n} s", &[("n", &secs)])
    } else if secs < 3600 {
        trf("{n} min", &[("n", &secs.div_ceil(60))])
    } else {
        trf("{h} h {m} min", &[("h", &(secs / 3600)), ("m", &(secs % 3600 / 60))])
    }
}

fn dump(w: &gtk::Widget, depth: usize) {
    let (min_h, nat_h, _, _) = w.measure(gtk::Orientation::Vertical, w.width().max(1));
    eprintln!("{}{} {:?} {}x{} visible={} height min/nat={}/{}", "  ".repeat(depth), w.css_name(), w.css_classes(), w.width(), w.height(), w.is_visible(), min_h, nat_h);
    let mut c = w.first_child();
    while let Some(ch) = c {
        dump(&ch, depth + 1);
        c = ch.next_sibling();
    }
}

/// Error log of a job as a text file (to read up on and pass on).
fn write_log(kind: Kind, sources: &[PathBuf], target: &std::path::Path, errors: &[String]) -> std::io::Result<PathBuf> {
    let dir = platform::cache_dir().join("protokolle");
    std::fs::create_dir_all(&dir)?;
    let now = glib::DateTime::now_local().map_err(|e| std::io::Error::other(e.to_string()))?;
    let stamp = now.format("%Y-%m-%d_%H-%M-%S").map(|s| s.to_string()).unwrap_or_default();
    let path = dir.join(format!("{}-{stamp}.txt", if kind == Kind::Copy { "kopieren" } else { "verschieben" }));
    let mut text = trf("{action} on {date}\nTarget: {target}\nSources:\n",
        &[
            ("action", &if kind == Kind::Copy { tr("Copy") } else { tr("Move") }),
            (
                "date",
                &now.format(&format!("{} {}", format::date_pattern(), format::time_pattern(true))).map(|s| s.to_string()).unwrap_or_default(),
            ),
            ("target", &target.display()),
        ],
    );
    for s in sources {
        text.push_str(&format!("  {}\n", s.display()));
    }
    text.push('\n');
    text.push_str(&trf("{n} error(s) (these files were not transferred, everything else was):", &[("n", &errors.len())]));
    text.push('\n');
    for e in errors {
        text.push_str(&format!("  {e}\n"));
    }
    std::fs::write(&path, text)?;
    Ok(path)
}

// ---- Building blocks of the context menu ----

#[derive(Clone)]
struct MenuItem {
    label: String,
    keys: String,
    class: Option<&'static str>,
    enabled: bool,
    tooltip: Option<String>,
    kind: u8, // 0 entry, 1 separator, 2 heading
    action: Rc<dyn Fn()>,
}

impl MenuItem {
    fn new(label: &str, keys: &str, action: Rc<dyn Fn()>) -> MenuItem {
        MenuItem { label: label.into(), keys: keys.into(), class: None, enabled: true, tooltip: None, kind: 0, action }
    }
    fn separator() -> MenuItem {
        MenuItem { kind: 1, ..MenuItem::new("", "", Rc::new(|| {})) }
    }
    fn heading(text: &str) -> MenuItem {
        MenuItem { kind: 2, ..MenuItem::new(text, "", Rc::new(|| {})) }
    }
    fn styled(mut self, class: &'static str) -> MenuItem {
        self.class = Some(class);
        self
    }
    #[allow(dead_code)]
    fn disabled(mut self) -> MenuItem {
        self.enabled = false;
        self
    }
    fn tooltip(mut self, text: &str) -> MenuItem {
        self.tooltip = Some(text.into());
        self
    }
}

/// A menu entry as a button: the text on the left, the shortcut on the right. Closes the main menu.
fn menu_button(item: MenuItem, main: &gtk::Popover) -> gtk::Widget {
    match item.kind {
        1 => return gtk::Separator::new(gtk::Orientation::Horizontal).upcast(),
        2 => {
            let l = gtk::Label::builder().label(&item.label).xalign(0.0).build();
            l.add_css_class("abschnitt");
            return l.upcast();
        }
        _ => {}
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    row.append(&gtk::Label::builder().label(&item.label).xalign(0.0).hexpand(true).build());
    if !item.keys.is_empty() {
        let k = gtk::Label::new(Some(&item.keys));
        k.add_css_class("kuerzel");
        row.append(&k);
    }
    let b = gtk::Button::builder().child(&row).sensitive(item.enabled).build();
    b.add_css_class("flat");
    if let Some(c) = item.class {
        b.add_css_class(c);
    }
    if let Some(t) = &item.tooltip {
        b.set_tooltip_text(Some(t));
    }
    let (p, f) = (main.clone(), item.action);
    b.connect_clicked(move |_| {
        p.popdown();
        f();
    });
    hover_closes_submenu(&b);
    b.upcast()
}

/// Hovering an ordinary entry (or icon) of the main menu closes an open submenu – after a moment,
/// so a diagonal path into the submenu does not close it; inside the submenu it stays open.
fn hover_closes_submenu(b: &gtk::Button) {
    let motion = gtk::EventControllerMotion::new();
    let me = b.downgrade();
    motion.connect_enter(move |_, _, _| {
        let Some(me) = me.upgrade() else { return };
        let ticket = SUB_TICKET.with(|t| {
            t.set(t.get() + 1);
            t.get()
        });
        let in_sub = SUB_OPEN.with(|s| {
            s.borrow().as_ref().is_some_and(|(_, sub)| me.is_ancestor(sub))
        });
        if in_sub {
            return;
        }
        glib::timeout_add_local_once(std::time::Duration::from_millis(250), move || {
            if SUB_TICKET.with(|t| t.get()) == ticket {
                close_submenu();
            }
        });
    });
    b.add_controller(motion);
}

thread_local! {
    /// The submenu that is open right now: its entry in the main menu and the submenu itself.
    static SUB_OPEN: RefCell<Option<(gtk::Widget, gtk::Popover)>> = const { RefCell::new(None) };
    /// Every hover bumps this; a delayed open/close only happens if nothing was hovered since.
    static SUB_TICKET: Cell<u64> = const { Cell::new(0) };
}

fn close_submenu() {
    let open = SUB_OPEN.with(|s| s.borrow_mut().take());
    if let Some((_, sub)) = open {
        sub.popdown();
    }
}

/// Entry with "›" that opens a submenu to its right.
fn submenu_button(label: &str, entries: Vec<MenuItem>, main: &gtk::Popover) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    row.append(&gtk::Label::builder().label(label).xalign(0.0).hexpand(true).build());
    let arrow = gtk::Label::new(Some("›"));
    arrow.add_css_class("kuerzel");
    row.append(&arrow);
    let b = gtk::Button::builder().child(&row).build();
    b.add_css_class("flat");
    b.add_css_class("untermenue");
    let entries = Rc::new(entries);
    // open (unless this one is open already): on click right away, on hover after a moment
    let open: Rc<dyn Fn(&gtk::Button)> = {
        let (entries, main) = (entries.clone(), main.clone());
        Rc::new(move |btn: &gtk::Button| {
            let already = SUB_OPEN.with(|s| s.borrow().as_ref().is_some_and(|(a, _)| a == btn.upcast_ref::<gtk::Widget>()));
            if already {
                return;
            }
            close_submenu();
            open_submenu(btn.upcast_ref(), (*entries).clone(), &main, gtk::PositionType::Right);
        })
    };
    let o = open.clone();
    b.connect_clicked(move |btn| o(btn));
    let motion = gtk::EventControllerMotion::new();
    let me = b.downgrade();
    motion.connect_enter(move |_, _, _| {
        let ticket = SUB_TICKET.with(|t| {
            t.set(t.get() + 1);
            t.get()
        });
        let (me, open) = (me.clone(), open.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(200), move || {
            if SUB_TICKET.with(|t| t.get()) != ticket {
                return;
            }
            if let Some(b) = me.upgrade() {
                if b.is_mapped() {
                    open(&b);
                }
            }
        });
    });
    b.add_controller(motion);
    b.upcast()
}

/// Submenu as its own popover at `anchor` (right of an entry, below an icon).
fn open_submenu(anchor: &gtk::Widget, list: Vec<MenuItem>, main: &gtk::Popover, position: gtk::PositionType) {
    let sub = gtk::Popover::new();
    sub.add_css_class("dateimenue");
    sub.add_css_class("menu");
    sub.set_has_arrow(false);
    sub.set_position(position);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for e in list {
        col.append(&menu_button(e, main));
    }
    sub.set_child(Some(&col));
    sub.set_parent(anchor);
    // the pointer arriving in the submenu cancels a pending close
    let motion = gtk::EventControllerMotion::new();
    motion.connect_enter(|_, _, _| SUB_TICKET.with(|t| t.set(t.get() + 1)));
    sub.add_controller(motion);
    sub.connect_closed(|p| {
        SUB_OPEN.with(|s| {
            let mut s = s.borrow_mut();
            if s.as_ref().is_some_and(|(_, open)| open == p) {
                *s = None;
            }
        });
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    SUB_OPEN.with(|s| *s.borrow_mut() = Some((anchor.clone(), sub.clone())));
    sub.popup();
}

/// An icon in the bar at the top of the context menu: action with an explanation as tooltip.
fn icon_action(icon: &str, tooltip: &str, main: &gtk::Popover, f: Rc<dyn Fn()>) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.add_css_class("flat");
    b.set_tooltip_text(Some(tooltip));
    hover_closes_submenu(&b);
    let p = main.clone();
    b.connect_clicked(move |_| {
        p.popdown();
        f();
    });
    b
}

fn show_popover(popover: &gtk::Popover, column: &gtk::Box, widget: &gtk::Widget, x: f64, y: f64) {
    popover.set_child(Some(column));
    popover.set_parent(widget);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    popover.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    popover.popup();
    // Test run: YOTUN_FILES_TEST_MENUEBILD=<file.png> saves the menu (and a submenu whose
    // title is in YOTUN_FILES_TEST_UNTERMENUE) as an image – without a screenshot
    if let Some(file) = std::env::var_os("YOTUN_FILES_TEST_MENUEBILD") {
        let col = column.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
            // the whole menu including the background (the popover), otherwise only the entries
            match col.parent() {
                Some(pop) => save_widget_png(&pop, std::path::Path::new(&file)),
                None => save_widget_png(col.upcast_ref(), std::path::Path::new(&file)),
            }
            let wanted = std::env::var("YOTUN_FILES_TEST_UNTERMENUE").unwrap_or_default();
            let mut child = col.first_child();
            while let Some(c) = child {
                if let Some(b) = c.downcast_ref::<gtk::Button>() {
                    let text = b.child().and_then(|r| r.first_child()).and_downcast::<gtk::Label>().map(|l| l.text().to_string());
                    if !wanted.is_empty() && text.as_deref() == Some(wanted.as_str()) {
                        b.emit_clicked();
                        let b = b.clone();
                        let out = std::path::PathBuf::from(&file).with_extension("unter.png");
                        glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
                            // the submenu hangs as a popover on the button
                            let mut ch = b.first_child();
                            while let Some(w) = ch {
                                if let Some(p) = w.downcast_ref::<gtk::Popover>() {
                                    if let Some(sub) = p.child() {
                                        save_widget_png(&sub, &out);
                                    }
                                }
                                ch = w.next_sibling();
                            }
                        });
                    }
                }
                child = c.next_sibling();
            }
        });
    }
}

/// Save a widget as PNG (for test runs).
fn save_widget_png(widget: &gtk::Widget, file: &std::path::Path) {
    let (w, h) = (widget.width(), widget.height());
    if w <= 0 || h <= 0 {
        return;
    }
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    // YOTUN_FILES_TEST_BILD_SKALA=2: drawn at twice the size (sharp text for zoomed screenshots)
    let scale = std::env::var("YOTUN_FILES_TEST_BILD_SKALA").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
    snapshot.scale(scale, scale);
    snapshot.append_color(&gdk::RGBA::new(0.97, 0.97, 0.97, 1.0), &gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32));
    paintable.snapshot(&snapshot, w as f64, h as f64);
    let (Some(node), Some(native)) = (snapshot.to_node(), widget.native()) else { return };
    let Some(renderer) = native.renderer() else { return };
    let texture = renderer.render_texture(node, None);
    let _ = texture.save_to_png(file);
}

/// Short name of a tab for the menu.
fn tab_label(location: &Location) -> String {
    match location {
        Location::Dir(p) => p
            .file_name()
            .map(|n| platform::pretty_component(&n.to_string_lossy()))
            .unwrap_or_else(|| p.display().to_string()),
        Location::Collection(n) => trf("Collection {name}", &[("name", &n)]),
        Location::Trash => tr("Trash").into(),
    }
}

/// Shortcuts for the overview in the settings. Both columns are English display texts,
/// translated with tr() where they are handed to the settings window.
const SHORTCUTS: [(&str, &str); 37] = [
    ("Tab", "Next column"),
    ("Enter / F3", "Open"),
    ("Backspace, Alt+↑", "Parent folder"),
    ("Alt+←", "Back"),
    ("Alt+→", "Forward"),
    ("Typing", "Jump to the file (or filter, see Controls)"),
    ("Ctrl+F", "Filter"),
    ("Space", "Quick look"),
    ("Ctrl+I", "Preview column"),
    ("Alt+Enter", "Properties"),
    ("F2", "Rename"),
    ("Ctrl+M", "Multiple actions (rename, sort into folders)"),
    ("Ctrl+Shift+→ / ←", "Open the same folder in the column to the right / left"),
    ("F5 / F6", "Copy / move to the other column"),
    ("F7", "New folder"),
    ("F8, Delete", "Move to trash"),
    ("Ctrl+Z", "Undo"),
    ("Ctrl+X / C / V", "Cut / copy / paste"),
    ("Ctrl+P", "Print"),
    ("Ctrl+T / Ctrl+W", "New tab / close tab"),
    ("Ctrl+Tab, Ctrl+Page↓/↑", "Next / previous tab"),
    ("Ctrl+Enter", "Folder in new tab"),
    ("Ctrl+1 / Ctrl+2 / Ctrl+3", "List / icons / tree (right/left arrow expands/collapses)"),
    ("Ctrl+H", "Hidden files"),
    ("Ctrl+mouse wheel, Ctrl+Plus/Minus/0", "Icon size"),
    ("Alt+Shift+Enter", "Calculate folder sizes"),
    ("Ctrl+#", "One / two columns"),
    ("Ctrl+U", "Swap columns"),
    ("Ctrl+D", "Add folder to favorites"),
    ("Ctrl+K", "Connect to server"),
    ("Ctrl+L", "Enter path"),
    ("Shift+F4", "Terminal here"),
    ("Ctrl+Shift+F5", "Create link"),
    ("Num+ / Num*", "Select by pattern / invert"),
    ("Menu key, Shift+F10", "Context menu"),
    ("F9", "Folder tree"),
    ("Ctrl+,", "Settings"),
];

/// Icon made of small columns (instead of the "book" icon): shows how many
/// columns are open right now, and with "+" or "−" what a click does. Drawn with borders in
/// the text color, so it adapts to light/dark.
fn panel_icon(n: usize, sign: char) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 1);
    b.add_css_class("spaltensymbol");
    b.set_halign(gtk::Align::Center);
    b.set_valign(gtk::Align::Center);
    for _ in 0..n {
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.add_css_class("spalte");
        col.set_valign(gtk::Align::Center);
        b.append(&col);
    }
    if sign != ' ' {
        let mark = gtk::Label::new(Some(&sign.to_string()));
        mark.add_css_class("zeichen");
        mark.set_valign(gtk::Align::Center);
        b.append(&mark);
    }
    b
}

// ---- Default file manager (Settings → Default file manager) ----

/// The user's own `mimeapps.list` and the backup folder of the previous default. Inside the Flatpak
/// the config folder of the sandbox is not the user's, so the real one under the home folder is used.
fn default_paths() -> (PathBuf, PathBuf) {
    let home = glib::home_dir();
    let config = if platform::in_flatpak() { home.join(".config") } else { glib::user_config_dir() };
    (config.join("mimeapps.list"), home.join(".config").join("yotun-files").join("sicherung-standard"))
}

/// Current default for folders: from the user's own file first, otherwise as the system reports it.
fn current_folder_default() -> Option<String> {
    let (mimeapps, _) = default_paths();
    std::fs::read_to_string(&mimeapps)
        .ok()
        .and_then(|t| crate::kern::standard::folder_default(&t))
        .or_else(|| {
            platform::host_command("xdg-mime")
                .args(["query", "default", "inode/directory"])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .filter(|id| !id.is_empty())
        })
}

/// Switches the default file manager to Yotun Files (`on`) or back to the previous one.
/// From the source tree, packaging/als-standard.sh does it; otherwise the program does it itself:
/// the default for folders and – except in the Flatpak – "Show in folder" from other programs
/// with the windowless start at login. The previous state is backed up first.
fn switch_default(on: bool) -> String {
    use crate::kern::standard;
    let script = platform::source_dir().map(|d| d.join("packaging").join("als-standard.sh")).filter(|p| p.is_file());
    if let Some(script) = script {
        let mut cmd = std::process::Command::new(&script);
        if !on {
            cmd.arg("--undo");
        }
        let out = match cmd.output() {
            Ok(o) => format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().to_string(),
            Err(e) => format!("{}: {e}", script.display()),
        };
        take_show_in_folder(on);
        return out;
    }
    let (mimeapps, backup) = default_paths();
    let current = current_folder_default().unwrap_or_default();
    let set = |id: &str| -> Result<(), String> {
        match platform::host_command("xdg-mime").args(["default", id, "inode/directory"]).status() {
            Ok(s) if s.success() => Ok(()),
            Ok(_) | Err(_) => Err(tr("Could not change the default file manager (xdg-mime is missing or failed).").to_string()),
        }
    };
    if on {
        if current != standard::ID {
            let _ = std::fs::create_dir_all(&backup);
            let _ = std::fs::write(backup.join("inode-directory.txt"), format!("{current}\n"));
        }
        if let Err(e) = set(standard::ID) {
            return e;
        }
        if show_in_folder_files(true) {
            take_show_in_folder(true);
            tr("Folders and “Show in folder” from other programs now open in Yotun Files. A file manager that is open right now keeps “Show in folder” until it is closed.").to_string()
        } else {
            tr("Folders now open in Yotun Files. “Show in folder” from other programs stays with the system's file manager in the Flatpak.").to_string()
        }
    } else {
        show_in_folder_files(false);
        take_show_in_folder(false);
        if current != standard::ID {
            return tr("Yotun Files is not the default file manager.").to_string();
        }
        if let Ok(text) = std::fs::read_to_string(&mimeapps) {
            let _ = std::fs::write(&mimeapps, standard::without_own_entry(&text));
        }
        let before = std::fs::read_to_string(backup.join("inode-directory.txt")).unwrap_or_default();
        let before = before.trim();
        if !before.is_empty() {
            if let Err(e) = set(before) {
                return e;
            }
        }
        tr("Folders open in the previous file manager again.").to_string()
    }
}

/// Writes (`on`) or removes the user's files for "Show in folder": the D-Bus service file that
/// points the system to Yotun Files, and the login entry that starts it without a window. A foreign
/// service file is backed up first and comes back on the way back. Not in the Flatpak: from inside
/// the sandbox the program can neither write these files for the host nor take the name.
/// Returns whether "Show in folder" is set up.
fn show_in_folder_files(on: bool) -> bool {
    use crate::kern::standard;
    if platform::in_flatpak() {
        return false;
    }
    let service = glib::user_data_dir().join("dbus-1/services/org.freedesktop.FileManager1.service");
    let autostart = glib::user_config_dir().join("autostart").join(standard::AUTOSTART);
    let saved = default_paths().1.join("org.freedesktop.FileManager1.service");
    let own = |p: &PathBuf| std::fs::read_to_string(p).ok().filter(|t| standard::is_own(t));
    let done = if on {
        // the AppImage under its own path, otherwise the installed program itself
        let program = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok());
        let Some(program) = program else { return false };
        let exec = standard::exec_line(&program.to_string_lossy(), std::env::var_os("APPIMAGE_EXTRACT_AND_RUN").is_some());
        if let Ok(old) = std::fs::read_to_string(&service) {
            if !standard::is_own(&old) {
                let _ = std::fs::create_dir_all(saved.parent().unwrap_or(&saved));
                let _ = std::fs::write(&saved, old);
            }
        }
        let write = |p: &PathBuf, text: String| {
            p.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(p, text).is_ok()
        };
        write(&service, standard::bus_service(&exec)) && write(&autostart, standard::autostart_entry(&exec))
    } else {
        if own(&service).is_some() {
            match std::fs::read_to_string(&saved) {
                Ok(old) => {
                    let _ = std::fs::write(&service, old);
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&service);
                }
            }
        }
        if own(&autostart).is_some() {
            let _ = std::fs::remove_file(&autostart);
        }
        true
    };
    // let the session bus read the service files again, so the change works without logging out
    if let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        bus.call(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ReloadConfig",
            None,
            None,
            gio::DBusCallFlags::NONE,
            -1,
            gio::Cancellable::NONE,
            |_| {},
        );
    }
    done
}

/// The running program takes the name "Show in folder" right away (`on`) or gives it back.
fn take_show_in_folder(on: bool) {
    if !on {
        crate::ui::filemanager1::release();
    } else if crate::ui::filemanager1::configured() {
        if let Some(app) = gio::Application::default().and_downcast::<gtk::Application>() {
            crate::ui::filemanager1::own_name(&app);
        }
    }
}
