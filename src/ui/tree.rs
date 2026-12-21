//! Folder tree (tree view) in the sidebar: expandable folders starting at the home folder and
//! at "/". A click opens the folder in the active column; conversely, the tree follows the
//! folder of the active column.

use crate::i18n::tr;
use crate::kern::sort::NaturalKey;
use gtk::{glib, pango, prelude::*};
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone)]
pub struct FolderTree {
    root: gtk::ScrolledWindow,
    model: gtk::TreeListModel,
    selection: gtk::SingleSelection,
    view: gtk::ListView,
}

fn path_of(obj: &glib::Object) -> PathBuf {
    obj.downcast_ref::<glib::BoxedAnyObject>()
        .map(|b| b.borrow::<PathBuf>().clone())
        .unwrap_or_default()
}

/// Subfolders (without hidden ones), naturally sorted. `None` if there are none – then the
/// tree shows no expander triangle.
fn subfolders(dir: &Path) -> Option<gtk::gio::ListModel> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false) || e.path().is_dir())
        .map(|e| e.path())
        .collect();
    if dirs.is_empty() {
        return None;
    }
    dirs.sort_by_cached_key(|p| NaturalKey::new(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    let store = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
    for d in dirs {
        store.append(&glib::BoxedAnyObject::new(d));
    }
    Some(store.upcast())
}

impl FolderTree {
    pub fn new(open: Rc<dyn Fn(PathBuf)>) -> FolderTree {
        let roots = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
        roots.append(&glib::BoxedAnyObject::new(glib::home_dir()));
        roots.append(&glib::BoxedAnyObject::new(PathBuf::from("/")));
        let model = gtk::TreeListModel::new(roots, false, false, |obj| subfolders(&path_of(obj)));
        let selection = gtk::SingleSelection::new(Some(model.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, li| {
            let expander = gtk::TreeExpander::new();
            let cell = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            cell.append(&gtk::Image::new());
            cell.append(&gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End).build());
            expander.set_child(Some(&cell));
            li.downcast_ref::<gtk::ListItem>().expect("ListItem").set_child(Some(&expander));
        });
        factory.connect_bind(|_, li| {
            let li = li.downcast_ref::<gtk::ListItem>().expect("ListItem");
            let (Some(row), Some(expander)) = (
                li.item().and_downcast::<gtk::TreeListRow>(),
                li.child().and_downcast::<gtk::TreeExpander>(),
            ) else {
                return;
            };
            expander.set_list_row(Some(&row));
            let Some(item) = row.item() else { return };
            let path = path_of(&item);
            let home = glib::home_dir();
            let (icon, name) = if path == home {
                ("user-home-symbolic", tr("Home").to_string())
            } else if path.as_os_str() == "/" {
                ("drive-harddisk-symbolic", tr("File system").to_string())
            } else {
                ("folder-symbolic", path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            };
            let Some(cell) = expander.child().and_downcast::<gtk::Box>() else { return };
            if let Some(image) = cell.first_child().and_downcast::<gtk::Image>() {
                image.set_icon_name(Some(icon));
                if let Some(label) = image.next_sibling().and_downcast::<gtk::Label>() {
                    label.set_text(&name);
                }
            }
            expander.set_tooltip_text(Some(&path.to_string_lossy()));
        });

        let view = gtk::ListView::new(Some(selection.clone()), Some(factory));
        view.add_css_class("navigation-sidebar");
        view.add_css_class("ordnerbaum");
        view.set_single_click_activate(true);
        let m = model.clone();
        view.connect_activate(move |_, pos| {
            if let Some(row) = m.row(pos) {
                if let Some(item) = row.item() {
                    open(path_of(&item));
                }
            }
        });
        let root = gtk::ScrolledWindow::builder()
            .child(&view)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        FolderTree { root, model, selection, view }
    }

    pub fn widget(&self) -> gtk::ScrolledWindow {
        self.root.clone()
    }

    /// Expands down to the folder and selects it (the best-matching starting point: home or "/").
    pub fn reveal(&self, target: &Path) {
        let m = &self.model;
        // starting row: the longest matching root path
        let mut best: Option<(u32, usize)> = None;
        for i in 0..m.n_items() {
            let Some(row) = m.row(i) else { continue };
            if row.depth() != 0 {
                continue;
            }
            let p = row.item().map(|o| path_of(&o)).unwrap_or_default();
            if target.starts_with(&p) && best.is_none_or(|(_, len)| p.as_os_str().len() > len) {
                best = Some((i, p.as_os_str().len()));
            }
        }
        let Some((mut pos, _)) = best else { return };
        loop {
            let Some(row) = m.row(pos) else { return };
            let here = row.item().map(|o| path_of(&o)).unwrap_or_default();
            if here == target {
                self.selection.set_selected(pos);
                // the row is laid out only after expanding – then scroll to it
                let view = self.view.clone();
                glib::idle_add_local_once(move || view.scroll_to(pos, gtk::ListScrollFlags::NONE, None));
                return;
            }
            row.set_expanded(true);
            // children are directly below, one level deeper
            let depth = row.depth();
            let mut next = None;
            let mut j = pos + 1;
            while let Some(child) = m.row(j) {
                if child.depth() <= depth {
                    break;
                }
                if child.depth() == depth + 1 {
                    let p = child.item().map(|o| path_of(&o)).unwrap_or_default();
                    if target.starts_with(&p) {
                        next = Some(j);
                        break;
                    }
                }
                j += 1;
            }
            match next {
                Some(n) => pos = n,
                None => {
                    // hidden or unreadable folder: stop at the nearest visible parent
                    self.selection.set_selected(pos);
                    return;
                }
            }
        }
    }
}
