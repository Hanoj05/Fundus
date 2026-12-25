//! „Im Ordner anzeigen“ aus anderen Apps: der D-Bus-Dienst, den sonst GNOME Dateien stellt.

use crate::app::app;
use crate::dialogs::show_properties;
use crate::util::*;
use gtk::glib;

pub const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";
const XML: &str = r#"<node><interface name="org.freedesktop.FileManager1">
    <method name="ShowFolders"><arg type="as" direction="in"/><arg type="s" direction="in"/></method>
    <method name="ShowItems"><arg type="as" direction="in"/><arg type="s" direction="in"/></method>
    <method name="ShowItemProperties"><arg type="as" direction="in"/><arg type="s" direction="in"/></method>
</interface></node>"#;

pub fn start(bus: &gio::DBusConnection) -> Result<(), glib::Error> {
    let interface = gio::DBusNodeInfo::for_xml(XML)?.lookup_interface(NAME).unwrap();
    // GDBus prüft die Argumente anhand der XML-Beschreibung, bevor der Aufruf hier ankommt
    bus.register_object(PATH, &interface).method_call(|_, _, _, _, method, arguments, call| {
        let (uris, token): (Vec<String>, String) = arguments.get().unwrap();
        let files: Vec<_> = uris.iter().map(|uri| gio::File::for_uri(uri)).collect();
        if !files.is_empty() {
            show(method, files, &token);
        }
        call.return_value(None);
    }).build()?;
    // Läuft GNOME Dateien gerade, bekommt Fundus den Namen, sobald es sich beendet
    gio::bus_own_name_on_connection(bus, NAME, gio::BusNameOwnerFlags::NONE, |_, _| (), |_, _| ());
    Ok(())
}

fn show(method: &str, files: Vec<gio::File>, token: &str) {
    if method == "ShowFolders" {
        app().show(files.into_iter().map(|f| (f, vec![])).collect(), token);
        return;
    }
    let window = app().show_marked(&files, token);
    if method == "ShowItemProperties" {
        background(move || files.iter().map(query).collect::<Result<Vec<_>, _>>(), move |infos| match infos {
            Ok(infos) => show_properties(&window, &infos),
            Err(e) => window.report(&e),
        });
    }
}
