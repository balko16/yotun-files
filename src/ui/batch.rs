//! “Multiple actions” window: rename several items by a pattern, or sort them into folders.
//! Left the actions, right their settings and a live preview “before → after”; nothing happens
//! before “Run”, and the whole run is one step for Undo.

use crate::i18n::{tr, trf};
use crate::kern::batch::{self, Case, RenameOptions, SortBy, Step};
use gtk::{glib, pango, prelude::*};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

struct State {
    items: Vec<PathBuf>,
    base: PathBuf,
    plan: RefCell<Vec<Step>>,
}

/// `items`: the selection; `base`: the folder where new folders are made when sorting;
/// `done`: called after a successful run with what was done (for Undo and reloading).
pub fn open(parent: &impl IsA<gtk::Window>, items: Vec<PathBuf>, base: PathBuf, done: impl Fn(batch::Done) + 'static) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(tr("Multiple actions"))
        .default_width(860)
        .default_height(600)
        .build();
    crate::ui::mark_window(&window);
    window.add_css_class("stapel");
    let header = gtk::HeaderBar::new();
    header.set_decoration_layout(crate::ui::button_layout(false).as_deref());
    window.set_titlebar(Some(&header));

    let state = Rc::new(State { items, base, plan: RefCell::new(Vec::new()) });

    // ---- left: the actions ----
    let nav = gtk::ListBox::new();
    nav.add_css_class("navigation-sidebar");
    nav.set_size_request(190, -1);
    for label in [tr("Rename"), tr("Sort into folders")] {
        let l = gtk::Label::builder().label(label).xalign(0.0).margin_start(6).margin_top(4).margin_bottom(4).build();
        nav.append(&l);
    }

    // ---- right: settings of the action ----
    let stack = gtk::Stack::new();
    stack.set_vhomogeneous(false);

    // Rename
    let rename = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let pattern = gtk::Entry::builder().text("[Name]").hexpand(true).build();
    rename.append(&labeled(tr("New name"), &pattern));
    let blocks = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(6).column_spacing(4).row_spacing(4).build();
    for (block, tip) in [
        ("[Name]", tr("The old name without extension")),
        ("[Counter]", tr("Running number, see below")),
        ("[Date]", tr("Modification date, 2026-07-14")),
        ("[Taken]", tr("Capture date of photos (otherwise the modification date)")),
        ("[Folder]", tr("Name of the folder the item is in")),
        ("[Ext]", tr("The extension – without it, the old extension is kept")),
    ] {
        let b = gtk::Button::with_label(block);
        b.add_css_class("baustein");
        b.set_tooltip_text(Some(tip));
        let p = pattern.clone();
        b.connect_clicked(move |_| {
            let mut pos = p.position();
            p.insert_text(block, &mut pos);
            p.set_position(pos);
            p.grab_focus_without_selecting();
        });
        blocks.insert(&b, -1);
    }
    rename.append(&blocks);
    let find = gtk::Entry::builder().hexpand(true).build();
    let replace = gtk::Entry::builder().hexpand(true).build();
    let ignore_case = gtk::CheckButton::builder().label(tr("Ignore case")).active(true).build();
    let find_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    find_row.append(&labeled(tr("Find"), &find));
    find_row.append(&labeled(tr("Replace with"), &replace));
    rename.append(&find_row);
    rename.append(&ignore_case);
    let case = gtk::DropDown::from_strings(&[tr("Keep as it is"), tr("lower case"), tr("UPPER CASE"), tr("Title Case")]);
    let underscores = gtk::CheckButton::builder().label(tr("Spaces → underscores")).build();
    let case_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    case_row.append(&labeled(tr("Upper/lower case"), &case));
    case_row.append(&underscores);
    underscores.set_valign(gtk::Align::End);
    rename.append(&case_row);
    let start = gtk::SpinButton::with_range(0.0, 999_999.0, 1.0);
    start.set_value(1.0);
    let step = gtk::SpinButton::with_range(1.0, 1000.0, 1.0);
    let digits = gtk::SpinButton::with_range(1.0, 8.0, 1.0);
    digits.set_value(3.0);
    let counter_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    counter_row.append(&labeled(tr("Counter starts at"), &start));
    counter_row.append(&labeled(tr("Step"), &step));
    counter_row.append(&labeled(tr("Digits"), &digits));
    rename.append(&counter_row);
    stack.add_named(&rename, Some("umbenennen"));

    // Sort into folders
    let sort = gtk::Box::new(gtk::Orientation::Vertical, 10);
    let by_date = gtk::CheckButton::with_label(tr("By date – year/month folders (capture date of photos, otherwise the modification date)"));
    let by_kind = gtk::CheckButton::with_label(tr("By kind – Images, Documents, Audio, Videos, Archives, Other"));
    let into_new = gtk::CheckButton::with_label(tr("All into a new folder:"));
    by_kind.set_group(Some(&by_date));
    into_new.set_group(Some(&by_date));
    by_date.set_active(true);
    let new_name = gtk::Entry::builder().text(tr("New folder")).hexpand(true).sensitive(false).build();
    let new_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    new_row.append(&into_new);
    new_row.append(&new_name);
    sort.append(&by_date);
    sort.append(&by_kind);
    sort.append(&new_row);
    let sort_hint = gtk::Label::builder()
        .label(tr("By date and kind, folders stay where they are. Names already taken in a target get “(2)”."))
        .xalign(0.0)
        .wrap(true)
        .build();
    sort_hint.add_css_class("erklaerung");
    sort.append(&sort_hint);
    stack.add_named(&sort, Some("sortieren"));

    // ---- preview and buttons ----
    let preview = gtk::ListBox::new();
    preview.set_selection_mode(gtk::SelectionMode::None);
    preview.add_css_class("vorschau-liste");
    let scroll = gtk::ScrolledWindow::builder().child(&preview).vexpand(true).min_content_height(220).build();
    scroll.add_css_class("vorschau-rahmen");
    let summary = gtk::Label::builder().xalign(0.0).build();
    summary.add_css_class("dim-label");
    let cancel = gtk::Button::with_label(tr("Cancel"));
    let run = gtk::Button::with_label(tr("Run"));
    run.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    buttons.append(&summary);
    buttons.append(&spacer);
    buttons.append(&cancel);
    buttons.append(&run);

    let right = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for m in [gtk::Box::set_margin_top, gtk::Box::set_margin_bottom, gtk::Box::set_margin_start, gtk::Box::set_margin_end] {
        m(&right, 16);
    }
    right.set_hexpand(true);
    right.append(&stack);
    let preview_title = gtk::Label::builder().label(tr("Preview")).xalign(0.0).build();
    preview_title.add_css_class("gruppentitel");
    right.append(&preview_title);
    right.append(&scroll);
    right.append(&buttons);
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.append(&nav);
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&right);
    window.set_child(Some(&body));

    // ---- recompute the plan on every change ----
    let refresh: Rc<dyn Fn()> = {
        let (state, stack, preview, summary, run) = (state.clone(), stack.clone(), preview.clone(), summary.clone(), run.clone());
        let (pattern, find, replace, ignore_case, case, underscores) =
            (pattern.clone(), find.clone(), replace.clone(), ignore_case.clone(), case.clone(), underscores.clone());
        let (start, step, digits) = (start.clone(), step.clone(), digits.clone());
        let (by_date, by_kind, new_name) = (by_date.clone(), by_kind.clone(), new_name.clone());
        Rc::new(move || {
            let plan = if stack.visible_child_name().as_deref() == Some("sortieren") {
                let by = if by_date.is_active() {
                    SortBy::Date
                } else if by_kind.is_active() {
                    SortBy::Kind
                } else {
                    SortBy::NewFolder(new_name.text().to_string())
                };
                batch::plan_sort(&state.items, &by, &state.base)
            } else {
                let o = RenameOptions {
                    pattern: pattern.text().to_string(),
                    find: find.text().to_string(),
                    replace: replace.text().to_string(),
                    ignore_case: ignore_case.is_active(),
                    case: match case.selected() {
                        1 => Case::Lower,
                        2 => Case::Upper,
                        3 => Case::Title,
                        _ => Case::Keep,
                    },
                    spaces_to_underscores: underscores.is_active(),
                    start: start.value() as u64,
                    step: step.value() as u64,
                    digits: digits.value() as usize,
                };
                batch::plan_rename(&state.items, &o)
            };
            show_plan(&preview, &plan, &state.base);
            let changes = plan.iter().filter(|s| s.from != s.to).count();
            let problems = plan.iter().filter(|s| s.problem.is_some()).count();
            summary.set_text(&if problems > 0 {
                trf("{n} changes · {p} problems", &[("n", &changes), ("p", &problems)])
            } else {
                trf("{n} changes", &[("n", &changes)])
            });
            run.set_sensitive(batch::ready(&plan));
            *state.plan.borrow_mut() = plan;
        })
    };
    for e in [&pattern, &find, &replace, &new_name] {
        let r = refresh.clone();
        e.connect_changed(move |_| r());
    }
    for c in [&ignore_case, &underscores, &by_date, &by_kind, &into_new] {
        let r = refresh.clone();
        c.connect_toggled(move |_| r());
    }
    {
        let (n, r) = (new_name.clone(), refresh.clone());
        into_new.connect_toggled(move |b| {
            n.set_sensitive(b.is_active());
            r();
        });
    }
    {
        let r = refresh.clone();
        case.connect_selected_notify(move |_| r());
    }
    for s in [&start, &step, &digits] {
        let r = refresh.clone();
        s.connect_value_changed(move |_| r());
    }
    {
        let (stack, r) = (stack.clone(), refresh.clone());
        nav.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                stack.set_visible_child_name(if row.index() == 1 { "sortieren" } else { "umbenennen" });
                r();
            }
        });
    }
    nav.select_row(nav.row_at_index(0).as_ref());
    // Test run: YOTUN_FILES_TEST_STAPEL_MUSTER=<pattern> fills in the pattern
    if let Ok(m) = std::env::var("YOTUN_FILES_TEST_STAPEL_MUSTER") {
        pattern.set_text(&m);
    }
    refresh();

    let w = window.clone();
    cancel.connect_clicked(move |_| w.close());
    {
        let (w, state, summary) = (window.clone(), state.clone(), summary.clone());
        let done = Rc::new(done);
        run.connect_clicked(move |_| {
            let plan = state.plan.borrow().clone();
            match batch::execute(&plan) {
                Ok(result) => {
                    done(result);
                    w.close();
                }
                Err(e) => summary.set_text(&trf("Nothing changed: {error}", &[("error", &e)])),
            }
        });
    }
    // Test run: YOTUN_FILES_TEST_STAPEL_AUSFUEHREN=1 presses “Run” after a second
    if std::env::var_os("YOTUN_FILES_TEST_STAPEL_AUSFUEHREN").is_some() {
        let r = run.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1000), move || r.emit_clicked());
    }
    // Test run: YOTUN_FILES_TEST_STAPEL=sortieren shows the sorting page
    if std::env::var("YOTUN_FILES_TEST_STAPEL").as_deref() == Ok("sortieren") {
        nav.select_row(nav.row_at_index(1).as_ref());
    }
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("Escape"), Some(gtk::NamedAction::new("window.close"))));
    window.add_controller(keys);
    window.present();
    pattern.grab_focus();
    pattern.select_region(0, -1);
}

fn labeled(label: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let l = gtk::Label::builder().label(label).xalign(0.0).build();
    l.add_css_class("dim-label");
    b.append(&l);
    b.append(widget);
    b.set_hexpand(true);
    b
}

/// One row per item: old name → new name (shown relative to `base` when it moves to another
/// folder), changed names in bold, problems in red.
fn show_plan(list: &gtk::ListBox, plan: &[Step], base: &Path) {
    while let Some(row) = list.first_child() {
        list.remove(&row);
    }
    // a long selection: the first 500 lines are enough to judge the pattern
    for s in plan.iter().take(500) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.add_css_class("plan-zeile");
        let old = gtk::Label::builder().label(file_name(&s.from)).xalign(0.0).ellipsize(pango::EllipsizeMode::Middle).hexpand(true).build();
        old.set_width_chars(20);
        let arrow = gtk::Label::new(Some("→"));
        arrow.add_css_class("dim-label");
        let shown = if s.to.parent() == s.from.parent() {
            file_name(&s.to)
        } else {
            s.to.strip_prefix(base).map(|p| p.display().to_string()).unwrap_or_else(|_| s.to.display().to_string())
        };
        let new = gtk::Label::builder().label(shown).xalign(0.0).ellipsize(pango::EllipsizeMode::Middle).hexpand(true).build();
        new.set_width_chars(20);
        if s.from != s.to {
            new.add_css_class("geaendert");
        } else {
            new.add_css_class("dim-label");
        }
        row.append(&old);
        row.append(&arrow);
        row.append(&new);
        if let Some(p) = s.problem {
            let warn = gtk::Label::new(Some(p.describe()));
            warn.add_css_class("problem");
            row.append(&warn);
        }
        list.append(&row);
    }
    if plan.len() > 500 {
        let more = gtk::Label::new(Some(&trf("… and {n} more", &[("n", &(plan.len() - 500))])));
        more.add_css_class("dim-label");
        list.append(&more);
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
