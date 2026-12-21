//! The system interface "org.freedesktop.FileManager1" (D-Bus). Through it, other programs ask
//! the default file manager to show a folder or to select a file in it – e.g. "Show in folder"
//! in the browser after a download.
//!
//! The name is only taken over when Yotun Files was started with `--dateimanager`, i.e. when it
//! has explicitly been set up as the default (packaging/als-standard.sh).

use gtk::{gio, glib, prelude::*};
use std::path::PathBuf;

const XML: &str = r#"<node>
  <interface name="org.freedesktop.FileManager1">
    <method name="ShowFolders"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
    <method name="ShowItems"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
    <method name="ShowItemProperties"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
  </interface>
</node>"#;

/// Does the system's service file for "FileManager1" point to Yotun Files (or to its former name)?
pub fn configured() -> bool {
    let file = glib::user_data_dir().join("dbus-1/services/org.freedesktop.FileManager1.service");
    std::fs::read_to_string(file).is_ok_and(|t| t.contains("yotun-files"))
}

pub fn own_name(app: &gtk::Application) {
    let app = app.clone();
    let hold = app.hold(); // do not quit right away without a window
    gio::bus_own_name(
        gio::BusType::Session,
        "org.freedesktop.FileManager1",
        gio::BusNameOwnerFlags::REPLACE | gio::BusNameOwnerFlags::ALLOW_REPLACEMENT,
        move |connection, _| {
            let node = match gio::DBusNodeInfo::for_xml(XML) {
                Ok(n) => n,
                Err(e) => {
                    eprintln!("FileManager1: {e}");
                    return;
                }
            };
            let Some(iface) = node.lookup_interface("org.freedesktop.FileManager1") else { return };
            let app = app.clone();
            let registered = connection
                .register_object("/org/freedesktop/FileManager1", &iface)
                .method_call(move |_, _, _, _, method, params, invocation| {
                    let uris = params.get::<(Vec<String>, String)>().map(|(u, _)| u).unwrap_or_default();
                    let paths: Vec<PathBuf> =
                        uris.iter().filter_map(|u| glib::filename_from_uri(u).ok().map(|(p, _)| p)).collect();
                    // open a window if needed, then show the paths
                    app.activate();
                    if app.active_window().is_none() {
                        crate::ensure_window(&app);
                    }
                    match method {
                        "ShowFolders" => crate::ui::window::open_paths(&paths, false),
                        "ShowItems" => crate::ui::window::open_paths(&paths, true),
                        "ShowItemProperties" => {
                            crate::ui::window::open_paths(&paths, true);
                            crate::ui::window::show_info_for(&paths);
                        }
                        _ => {}
                    }
                    invocation.return_value(None);
                })
                .build();
            if let Err(e) = registered {
                eprintln!("FileManager1 not registered: {e}");
            }
        },
        |_, _| {},
        move |_, _| {
            let _ = &hold; // name lost (another file manager takes over): nothing else to do
        },
    );
}
