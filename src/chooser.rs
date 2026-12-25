//! Die Fenster zum Öffnen und Speichern in anderen Apps (XDG-Portal „FileChooser“).
//! Laufen als eigener Prozess: `fundus --auswahl`.

use crate::browser::Browser;
use crate::dialogs::confirm;
use crate::ffi;
use crate::ops::{file_type, name_of, split_name, unique};
use crate::util::*;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib::{self, Variant, VariantDict, VariantTy};
use gtk::pango;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

const NAME: &str = "org.freedesktop.impl.portal.desktop.fundus";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";
const XML: &str = r#"<node>
  <interface name="org.freedesktop.impl.portal.FileChooser">
    <method name="OpenFile"><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="s" direction="in"/><arg type="a{sv}" direction="in"/>
      <arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <method name="SaveFile"><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="s" direction="in"/><arg type="a{sv}" direction="in"/>
      <arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <method name="SaveFiles"><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
      <arg type="s" direction="in"/><arg type="a{sv}" direction="in"/>
      <arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
  </interface>
  <interface name="org.freedesktop.impl.portal.Request"><method name="Close"/></interface>
</node>"#;

/// Antworten laut Portal
const DONE: u32 = 0;
const CANCELLED: u32 = 1;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Open,
    Folder,
    Save,
    /// Mehrere Dateien mit festen Namen in einen Ordner
    SaveMany,
}

/// Leiste unter den Dateien samt der Anfrage, die sie beantwortet.
pub struct Chooser {
    pub widget: gtk::Box,
    kind: Kind,
    multiple: bool,
    name: gtk::Entry,
    accept: gtk::Button,
    filters: Vec<gtk::FileFilter>,
    filter: gtk::DropDown,
    /// Zusatzfragen der App: Kennung und jetzige Antwort
    choices: Vec<(String, Box<dyn Fn() -> String>)>,
    files: Vec<PathBuf>,
    /// Zuletzt markierte Datei, damit ihr Name nicht Getipptes überschreibt
    marked: RefCell<Option<glib::GString>>,
    name_first: Cell<bool>,
    call: RefCell<Option<(gio::DBusMethodInvocation, gio::DBusConnection, Option<gio::RegistrationId>)>>,
}

pub fn start(bus: &gio::DBusConnection) -> Result<(), glib::Error> {
    let interface = gio::DBusNodeInfo::for_xml(XML)?.lookup_interface(INTERFACE).unwrap();
    bus.register_object(PATH, &interface).method_call(|bus, _, _, _, method, arguments, call| {
        if let Err(e) = open(bus, method, &arguments, call) {
            eprintln!("Auswahl: {e}");
        }
    }).build()?;
    gio::bus_own_name_on_connection(bus, NAME, gio::BusNameOwnerFlags::NONE, |_, _| (), |_, _| ());
    Ok(())
}

/// Pfade kommen als Bytes mit einer Null am Ende.
fn to_path(value: &Variant) -> Option<PathBuf> {
    let mut bytes: Vec<u8> = value.get()?;
    bytes.truncate(bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len()));
    (!bytes.is_empty()).then(|| OsString::from_vec(bytes).into())
}

/// Hier liegt der zuletzt benutzte Ordner, für Apps, die keinen vorschlagen.
fn last_folder() -> PathBuf {
    glib::user_state_dir().join("fundus-auswahl")
}

fn open(
    bus: gio::DBusConnection, method: &str, arguments: &Variant, call: gio::DBusMethodInvocation,
) -> Result<(), glib::Error> {
    let text = |i| arguments.child_value(i).str().unwrap_or_default().to_string();
    let (handle, parent, title) = (text(0), text(2), text(3));
    let options = VariantDict::new(Some(&arguments.child_value(4)));
    let flag = |key: &str| options.lookup::<bool>(key).ok().flatten();
    let path = |key: &str| options.lookup_value(key, Some(VariantTy::BYTE_STRING)).and_then(|v| to_path(&v));
    let kind = match method {
        "SaveFile" => Kind::Save,
        "SaveFiles" => Kind::SaveMany,
        _ if flag("directory") == Some(true) => Kind::Folder,
        _ => Kind::Open,
    };

    let old = path("current_file").filter(|_| kind == Kind::Save);
    let name = old.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned())
        .or_else(|| options.lookup::<String>("current_name").ok().flatten()).unwrap_or_default();
    let usual = if matches!(kind, Kind::Save | Kind::SaveMany) { xdg_path(glib::UserDirectory::Downloads) } else { None };
    let folder = [
        old.as_deref().and_then(Path::parent).map(Path::to_owned), path("current_folder"),
        std::fs::read(last_folder()).ok().map(|bytes| OsString::from_vec(bytes).into()), usual,
    ].into_iter().flatten().find(|f| f.is_dir()).unwrap_or_else(glib::home_dir);

    let chooser = Chooser::new(kind, &title, &name, &options);
    let window = Window::with(Some(chooser.clone()));
    let request = gio::DBusNodeInfo::for_xml(XML)?.lookup_interface(REQUEST).unwrap();
    let close = glib::clone!(#[weak] window, move || window.widget.close());
    let id = bus.register_object(&handle, &request).method_call(move |_, _, _, _, _, _, call| {
        close();
        call.return_value(None);
    }).build().ok();
    chooser.call.replace(Some((call, bus, id)));

    window.add_marked_tab(&gio::File::for_path(folder), false, old.map(gio::File::for_path).into_iter().collect());
    if let Some(token) = options.lookup::<String>("activation_token").ok().flatten() {
        window.widget.set_startup_id(&token);
    }
    window.widget.set_modal(flag("modal").unwrap_or(true));
    WidgetExt::realize(&window.widget);
    // X11-Fenster lassen sich von einem Wayland-Fenster aus nicht als Eltern setzen; dann steht es für sich
    if let (Some(surface), Some(parent)) = (window.widget.surface(), parent.strip_prefix("wayland:")) {
        ffi::set_foreign_parent(&surface, parent);
    }
    window.widget.present();
    Ok(())
}

impl Chooser {
    fn new(kind: Kind, title: &str, name: &str, options: &VariantDict) -> Rc<Self> {
        let widget = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8)
            .css_classes(["chooser"]).build();
        let heading = gtk::Label::builder().label(title).css_classes(["heading"]).xalign(0.0).hexpand(true)
            .ellipsize(pango::EllipsizeMode::End).build();
        let entry = gtk::Entry::builder().text(name).hexpand(true).placeholder_text("Dateiname")
            .visible(kind == Kind::Save).build();
        entry.update_property(&[gtk::accessible::Property::Label("Dateiname")]);

        let mut filters: Vec<_> = options.lookup_value("filters", None).into_iter()
            .flat_map(|list| list.iter().collect::<Vec<_>>()).map(|f| gtk::FileFilter::from_gvariant(&f)).collect();
        let mut chosen = 0;
        if let Some(current) = options.lookup_value("current_filter", None) {
            let same = |f: &gtk::FileFilter| f.to_gvariant() == gtk::FileFilter::from_gvariant(&current).to_gvariant();
            chosen = filters.iter().position(same).unwrap_or_else(|| {
                filters.push(gtk::FileFilter::from_gvariant(&current));
                filters.len() - 1
            });
        }
        let names: Vec<_> = filters.iter().map(|f| f.name().unwrap_or_default()).collect();
        let filter = gtk::DropDown::from_strings(&names.iter().map(|n| n.as_str()).collect::<Vec<_>>());
        filter.set_visible(!filters.is_empty());
        filter.set_tooltip_text(Some("Dateityp"));
        filter.set_selected(chosen as u32);

        let label = options.lookup::<String>("accept_label").ok().flatten().filter(|l| !l.is_empty());
        let label = label.unwrap_or_else(|| match kind {
            Kind::Open => "Öffnen",
            Kind::Folder => "Auswählen",
            Kind::Save | Kind::SaveMany => "Speichern",
        }.into());
        let cancel = gtk::Button::builder().label("Abbrechen").action_name("window.close").build();
        let accept = gtk::Button::builder().label(label).use_underline(true).css_classes(["suggested-action"]).build();

        let extra = gtk::Box::builder().spacing(14).build();
        let mut choices: Vec<(String, Box<dyn Fn() -> String>)> = vec![];
        type Choice = (String, String, Vec<(String, String)>, String);
        for (id, label, values, preset) in options.lookup::<Vec<Choice>>("choices").ok().flatten().unwrap_or_default() {
            if values.is_empty() {
                let check = gtk::CheckButton::builder().label(label).active(preset == "true").build();
                extra.append(&check);
                choices.push((id, Box::new(move || check.is_active().to_string())));
            } else {
                let drop = gtk::DropDown::from_strings(&values.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>());
                drop.set_selected(values.iter().position(|(v, _)| *v == preset).unwrap_or(0) as u32);
                drop.update_property(&[gtk::accessible::Property::Label(&label)]);
                extra.append(&gtk::Label::new(Some(&label)));
                extra.append(&drop);
                choices.push((id, Box::new(move || values[drop.selected() as usize].0.clone())));
            }
        }

        let row = gtk::Box::builder().spacing(8).build();
        if kind == Kind::Save {
            widget.append(&heading);
            row.append(&entry);
        } else {
            row.append(&heading);
        }
        row.append(&filter);
        row.append(&cancel);
        row.append(&accept);
        if !choices.is_empty() {
            widget.append(&extra);
        }
        widget.append(&row);

        let files = options.lookup_value("files", None).into_iter().flat_map(|list| list.iter().collect::<Vec<_>>())
            // nur der Name zählt, eine App darf nicht aus dem gewählten Ordner herausführen
            .filter_map(|f| Some(to_path(&f)?.file_name()?.into())).collect();
        Rc::new(Self {
            widget, kind, multiple: options.lookup("multiple").ok().flatten().unwrap_or(false), name: entry, accept,
            filters, filter, choices, files, marked: RefCell::default(), name_first: Cell::new(kind == Kind::Save),
            call: RefCell::default(),
        })
    }

    pub fn connect(self: &Rc<Self>, window: &Rc<Window>) {
        self.accept.connect_clicked(glib::clone!(#[weak] window, #[weak(rename_to = this)] self, move |_| {
            this.accept(&window);
        }));
        self.name.connect_activate(glib::clone!(#[weak(rename_to = this)] self, move |_| this.accept.emit_clicked()));
        self.name.connect_changed(glib::clone!(#[weak] window, #[weak(rename_to = this)] self, move |_| {
            if let Some(browser) = window.browser() {
                this.update(&browser);
            }
        }));
        self.filter.connect_selected_notify(glib::clone!(#[weak] window, #[weak(rename_to = this)] self, move |_| {
            window.browsers().iter().for_each(|b| b.set_only(this.only()));
        }));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak] window, #[upgrade_or] glib::Propagation::Proceed, move |_, key, _, _| {
                if key != gtk::gdk::Key::Escape {
                    return glib::Propagation::Proceed;
                }
                window.widget.close();
                glib::Propagation::Stop
            }));
        window.widget.add_controller(keys);
    }

    pub fn only(&self) -> Option<gtk::FileFilter> {
        self.filters.get(self.filter.selected() as usize).cloned()
    }

    /// Setzt den Zeiger beim ersten Laden in den Dateinamen, vor die Endung; false, wenn er dort nicht hingehört.
    pub fn take_focus(&self) -> bool {
        let first = self.name_first.take();
        if first {
            self.name.grab_focus();
            self.name.select_region(0, split_name(&self.name.text(), false).0.chars().count() as i32);
        }
        first
    }

    /// Ordner, in dem gespeichert oder der gewählt wird: der markierte, sonst der offene.
    fn folder(&self, browser: &Browser, infos: &[gio::FileInfo]) -> Option<gio::File> {
        match infos {
            [] => Some(browser.here()).filter(|f| special(f).is_none()),
            [info] if is_dir(info) => Some(real_file(info)),
            _ => None,
        }
    }

    /// Passt Name und Knopf an Auswahl und Ordner an.
    pub fn update(&self, browser: &Rc<Browser>) {
        let infos = browser.selected();
        if let (Kind::Save, [info]) = (self.kind, &infos[..]) {
            let uri = info_file(info).uri();
            if !is_dir(info) && self.marked.borrow().as_ref() != Some(&uri) {
                self.marked.replace(Some(uri));
                self.name.set_text(&name_of(&info_file(info)));
            }
        }
        let count = infos.len() == 1 || (self.multiple && !infos.is_empty());
        self.accept.set_sensitive(match self.kind {
            Kind::Open => count && (infos.len() == 1 || !infos.iter().any(is_dir)),
            Kind::Folder => (count && infos.iter().all(is_dir)) || self.folder(browser, &infos).is_some(),
            Kind::Save => {
                let name = self.name.text();
                let valid = !name.trim().is_empty() && !name.contains('/') && name != "." && name != ".." && name.len() < 256;
                valid && browser.writable()
            }
            Kind::SaveMany => self.folder(browser, &infos).is_some(),
        });
    }

    /// Knopf, Eingabetaste oder Doppelklick.
    pub fn accept(self: &Rc<Self>, window: &Rc<Window>) {
        let Some(browser) = window.browser() else { return };
        self.update(&browser);
        let infos = browser.selected();
        if !self.accept.is_sensitive() {
            return;
        }
        match self.kind {
            Kind::Open => match &infos[..] {
                [folder] if is_dir(folder) => browser.go(&real_file(folder)),
                _ => self.finish(window, infos.iter().map(real_file).collect()),
            },
            Kind::Folder if infos.len() > 1 => self.finish(window, infos.iter().map(real_file).collect()),
            Kind::Folder => self.finish(window, self.folder(&browser, &infos).into_iter().collect()),
            Kind::Save => {
                let file = browser.here().child(self.name.text());
                match file_type(&file) {
                    Ok(Some(gio::FileType::Directory)) => browser.go(&file),
                    Ok(None) => self.finish(window, vec![file]),
                    Ok(Some(_)) => {
                        let heading = format!("„{}“ ersetzen?", name_of(&file));
                        let body = "Diese Datei gibt es hier schon. Ihr bisheriger Inhalt geht verloren.";
                        confirm(window, &heading, body, "Ersetzen", glib::clone!(
                            #[strong(rename_to = this)] self, #[weak] window, move || this.finish(&window, vec![file])));
                    }
                    Err(e) => window.report(&e),
                }
            }
            Kind::SaveMany => {
                let Some(folder) = self.folder(&browser, &infos) else { return };
                match self.files.iter().map(|name| unique(&folder.child(name), "", false)).collect() {
                    Ok(files) => self.finish(window, files),
                    Err(e) => window.report(&e),
                }
            }
        }
    }

    fn finish(&self, window: &Rc<Window>, files: Vec<gio::File>) {
        // Netzlaufwerke haben über gvfs auch einen Pfad; andere Adressen verstehen die Apps nicht
        let paths: Option<Vec<_>> = files.iter().map(|f| f.path()).collect();
        let Some(paths) = paths else {
            return window.toast("Das können andere Apps nicht öffnen. Kopiere es zuerst in einen Ordner", false);
        };
        if let Some(folder) = paths.first().and_then(|p| if self.kind == Kind::Folder { Some(&**p) } else { p.parent() }) {
            let _ = std::fs::create_dir_all(glib::user_state_dir())
                .and_then(|()| std::fs::write(last_folder(), folder.as_os_str().as_encoded_bytes()));
        }
        let uris: Vec<_> = paths.iter().filter_map(|p| glib::filename_to_uri(p, None).ok()).map(String::from).collect();
        let results = VariantDict::new(None);
        results.insert("uris", uris);
        results.insert("choices", self.choices.iter().map(|(id, value)| (id.clone(), value())).collect::<Vec<_>>());
        if let Some(filter) = self.only() {
            results.insert_value("current_filter", &filter.to_gvariant());
        }
        if self.kind == Kind::Open {
            results.insert("writable", true);
        }
        self.reply(DONE, results);
        window.widget.close();
    }

    /// Auch beim Schließen des Fensters; nur die erste Antwort zählt.
    pub fn cancel(&self) {
        self.reply(CANCELLED, VariantDict::new(None));
    }

    fn reply(&self, code: u32, results: VariantDict) {
        if let Some((call, bus, id)) = self.call.take() {
            call.return_value(Some(&Variant::tuple_from_iter([code.to_variant(), results.end()])));
            if let Some(id) = id {
                let _ = bus.unregister_object(id);
            }
        }
    }
}
