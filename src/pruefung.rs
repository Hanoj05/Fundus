//! Oberflächentest: bedient die laufende App mit Maus und Tastatur, siehe `pruefen.sh`.
//! FUNDUS_PRUEFUNG nennt den Ablauf, der geöffnete Ordner ist eine Kopie der Beispieldateien.

use crate::app::app;
use crate::browser::Browser;
use crate::marks::{Key, plus, today};
use crate::ops::{Answer, Job, Work};
use crate::util::*;
use crate::window::Window;
use adw::prelude::*;
use gtk::{gdk, glib, graphene};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant, SystemTime};

pub fn start() {
    let Ok(name) = std::env::var("FUNDUS_PRUEFUNG") else { return };
    glib::spawn_future_local(async move {
        let run = async {
            wait(1200).await;
            if name == "auswahl" {
                return choosing(PathBuf::from(std::env::args().nth(2).unwrap())).await;
            }
            let window = app().windows().last().unwrap().clone();
            let browser = window.browser().unwrap();
            let t = Test { root: browser.here().path().unwrap_or_default(), w: window, b: browser, pointer: Pointer::new() };
            match name.as_str() {
                "maus" => t.mouse().await,
                "tasten" => t.keys().await,
                "dialoge" => t.dialogs().await,
                "besonderes" => t.unique().await,
                "modell" => t.model().await,
                "rest" => t.rest().await,
                "schmal" => t.narrow().await,
                "reiter" => t.tabs().await,
                "zeit" => t.time().await,
                "dienst" => t.service().await,
                "apps" => t.apps().await,
                "netz" => t.network().await,
                "schiene" => t.rail().await,
                "update" => t.update().await,
                "neustart" => t.restart().await,
                _ => panic!("unbekannter Ablauf {name}"),
            }
        };
        let limit = std::pin::pin!(glib::timeout_future(Duration::from_secs(55)));
        let code = match futures_util::future::select(std::pin::pin!(run), limit).await {
            futures_util::future::Either::Left(_) => "FERTIG",
            _ => "FAIL Zeit abgelaufen",
        };
        println!("{code}");
        std::process::exit(0);
    });
}

type Answered = Rc<std::cell::RefCell<Option<(u32, glib::VariantDict)>>>;

/// Fragt über das Portal nach Dateien, wie es andere Apps tun. Liefert die spätere Antwort und das neue Fenster.
async fn ask(root: &Path, method: &str, options: &[(&str, glib::Variant)]) -> (Answered, Option<Test>) {
    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    let bus = gio::bus_get_future(gio::BusType::Session).await.unwrap();
    let answer = Answered::default();
    let dict = glib::VariantDict::new(None);
    options.iter().for_each(|(key, value)| dict.insert_value(key, value));
    if !dict.contains("current_folder") {
        let mut folder = root.to_str().unwrap().as_bytes().to_vec();
        folder.push(0);
        dict.insert_value("current_folder", &folder.to_variant());
    }
    let arguments = glib::Variant::tuple_from_iter(["".to_variant(), "Testfrage".to_variant(), dict.end()]);
    let result = bus.call_future(Some(PORTAL), "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser", method, Some(&arguments), None, gio::DBusCallFlags::NONE, 9000).await;
    let Ok(handle) = result else {
        println!("FAIL {method}: {result:?}");
        return (answer, None);
    };
    let path = handle.child_value(0).str().unwrap().to_string();
    let slot = answer.clone();
    let subscription = bus.subscribe_to_signal(Some(PORTAL), Some("org.freedesktop.portal.Request"), Some("Response"),
        Some(&path), None, gio::DBusSignalFlags::NONE, move |signal| {
            let results = glib::VariantDict::new(Some(&signal.parameters.child_value(1)));
            slot.replace(Some((signal.parameters.child_value(0).get().unwrap(), results)));
        });
    std::mem::forget(subscription);
    // das erste Fenster braucht unter Last länger
    for _ in 0..50 {
        wait(100).await;
        if app().windows().first().and_then(|w| w.browser()).is_some_and(|b| !b.names().is_empty()) {
            break;
        }
    }
    wait(600).await;
    let window = app().windows().first().cloned();
    let test = window.map(|w| Test { root: root.into(), b: w.browser().unwrap(), w, pointer: Pointer::new() });
    (answer, test)
}

fn uris(answer: &Answered) -> Vec<String> {
    answer.borrow().as_ref().and_then(|(_, d)| d.lookup::<Vec<String>>("uris").ok().flatten()).unwrap_or_default()
}

fn code(answer: &Answered) -> Option<u32> {
    answer.borrow().as_ref().map(|(code, _)| *code)
}

/// Die Fenster zum Öffnen und Speichern in anderen Apps.
async fn choosing(root: PathBuf) {
    let uri = |name: &str| glib::filename_to_uri(root.join(name), None).unwrap().to_string();
    let button = |t: &Test, label: &str| find_all(t.w.widget.upcast_ref(), &|w| {
        w.is_mapped() && w.downcast_ref::<gtk::Button>().is_some_and(|b| b.label().as_deref() == Some(label))
    }).pop().and_downcast::<gtk::Button>();
    let enabled = |t: &Test, label: &str| button(t, label).is_some_and(|b| b.is_sensitive());
    let press = async |t: &Test, label: &str| {
        if let Some(button) = button(t, label) { button.emit_clicked() }
        wait(700).await;
    };
    let bytes = |text: &str| [text.as_bytes(), &[0]].concat().to_variant();
    let focused_text = |t: &Test| gtk::prelude::GtkWindowExt::focus(&t.w.widget).and_downcast::<gtk::Text>();

    let filters = vec![("Bilder", vec![(1u32, "image/*")]), ("Texte", vec![(0u32, "*.txt")])].to_variant();
    let choices = vec![("klein", "Verkleinern", Vec::<(&str, &str)>::new(), "true"),
        ("art", "Art", vec![("a", "Erste"), ("b", "Zweite")], "b")].to_variant();
    let (answer, t) = ask(&root, "OpenFile", &[("filters", filters.clone()), ("choices", choices)]).await;
    let Some(t) = t else { return println!("FAIL kein Fenster") };
    let folders = ["Link", "Musik", "Projekte", "Rechnungen", "Urlaub"];
    let photos = ["Foto 1.jpg", "Foto 2.jpg", "Foto 3.jpg", "Foto 10.jpg"];
    let wanted = [&folders[..], &photos[..]].concat();
    // unter Last sortiert GTK noch, wenn das Fenster schon steht
    for _ in 0..30 {
        if t.all() == wanted {
            break;
        }
        wait(100).await;
    }
    check("Filter zeigt nur Bilder und Ordner", t.all() == wanted, t.all());
    check("ohne Auswahl kein Öffnen", !enabled(&t, "Öffnen"), ());
    t.select(&["Foto 1.jpg", "Foto 2.jpg"]).await;
    check("nur eine Datei erlaubt", !enabled(&t, "Öffnen"), ());
    t.select(&["Foto 2.jpg"]).await;
    picture(&t.w.widget, "auswahl-oeffnen");
    press(&t, "Öffnen").await;
    check("Datei geöffnet", code(&answer) == Some(0) && uris(&answer) == [uri("Foto 2.jpg")], uris(&answer));
    let chosen = answer.borrow().as_ref().and_then(|(_, d)| d.lookup::<Vec<(String, String)>>("choices").ok().flatten());
    let wanted = vec![("klein".to_string(), "true".to_string()), ("art".into(), "b".into())];
    check("Zusatzfragen beantwortet", chosen.as_ref() == Some(&wanted), chosen);
    check("Fenster ist zu", app().windows().is_empty(), app().windows().len());

    let (answer, t) = ask(&root, "OpenFile", &[("multiple", true.to_variant())]).await;
    let t = t.unwrap();
    t.select(&["Urlaub"]).await;
    press(&t, "Öffnen").await;
    check("Ordner wird betreten statt gewählt", t.here() == "Urlaub" && code(&answer).is_none(), t.here());
    t.go(&t.file("")).await;
    t.select(&["Brief.pdf", "Ton.ogg"]).await;
    t.act("open").await;
    check("mehrere per Doppelklick", uris(&answer) == [uri("Brief.pdf"), uri("Ton.ogg")], uris(&answer));

    let (answer, t) = ask(&root, "OpenFile", &[("directory", true.to_variant())]).await;
    let t = t.unwrap();
    t.select(&["Brief.pdf"]).await;
    check("Datei ist kein Ordner", !enabled(&t, "Auswählen"), ());
    t.select(&["Musik"]).await;
    press(&t, "Auswählen").await;
    check("Ordner gewählt", uris(&answer) == [uri("Musik")], uris(&answer));

    let (answer, t) = ask(&root, "SaveFile", &[("current_name", "Neu.txt".to_variant())]).await;
    let t = t.unwrap();
    check("Name ohne Endung markiert", focused_text(&t).and_then(|f| f.selection_bounds()) == Some((0, 3)), ());
    t.pointer.text("alt");
    wait(300).await;
    picture(&t.w.widget, "auswahl-speichern");
    t.pointer.key(&["Return"]);
    wait(700).await;
    check("Speichern", code(&answer) == Some(0) && uris(&answer) == [uri("alt.txt")], uris(&answer));

    let (answer, t) = ask(&root, "SaveFile", &[("current_file", bytes(root.join("Brief.pdf").to_str().unwrap()))]).await;
    let t = t.unwrap();
    press(&t, "Speichern").await;
    check("Überschreiben fragt", t.heading().contains("ersetzen") && code(&answer).is_none(), t.heading());
    picture(&t.w.widget, "auswahl-ersetzen");
    t.press("Ersetzen").await;
    check("danach gespeichert", uris(&answer) == [uri("Brief.pdf")], uris(&answer));
    check("Datei selbst bleibt unberührt", fs::metadata(root.join("Brief.pdf")).unwrap().len() > 0, ());

    let (answer, t) = ask(&root, "SaveFile", &[("current_name", "../heraus.txt".to_variant())]).await;
    let t = t.unwrap();
    check("Name mit Pfad wird abgelehnt", !enabled(&t, "Speichern"), ());
    t.pointer.key(&["Escape"]);
    wait(600).await;
    check("Escape bricht ab", code(&answer) == Some(1) && app().windows().is_empty(), code(&answer));

    let files = vec![[b"a.txt".as_slice(), &[0]].concat(), [b"Brief.pdf".as_slice(), &[0]].concat()].to_variant();
    let (answer, t) = ask(&root, "SaveFiles", &[("files", files)]).await;
    press(&t.unwrap(), "Speichern").await;
    check("mehrere Dateien ablegen", uris(&answer) == [uri("a.txt"), uri("Brief (2).pdf")], uris(&answer));

    let (answer, t) = ask(&root, "OpenFile", &[]).await;
    t.unwrap().w.widget.close();
    wait(600).await;
    check("Fenster schließen bricht ab", code(&answer) == Some(1), code(&answer));
}

async fn wait(ms: u64) {
    glib::timeout_future(Duration::from_millis(ms)).await;
}

fn check(label: &str, ok: bool, found: impl std::fmt::Debug) {
    if ok { println!("OK   {label}") } else { println!("FAIL {label}: {found:?}") }
}

/// Maus und Tastatur über Mutter
struct Pointer {
    bus: gio::DBusConnection,
    path: String,
    at: Cell<(f64, f64)>,
}

const REMOTE: &str = "org.gnome.Mutter.RemoteDesktop";
const RIGHT: i32 = 273;
const SECONDARY: i32 = 273;
const MIDDLE: i32 = 274;

fn key_code(name: &str) -> u32 {
    const NAMED: [(&str, u32); 14] = [("Escape", 1), ("BackSpace", 14), ("Tab", 15), ("Return", 28), ("Ctrl", 29),
        ("Shift", 42), ("Alt", 56), ("space", 57), ("F2", 60), ("Up", 103), ("Left", 105), ("Right", 106),
        ("Down", 108), ("Delete", 111)];
    NAMED.iter().find(|(n, _)| *n == name).map(|(_, code)| *code).unwrap_or_else(|| {
        // wo ein Buchstabe liegt, hängt von der Belegung ab; GDK zählt um 8 höher als der Kernel
        let key = gdk::Key::from_name(name).unwrap_or_else(|| panic!("Taste {name}"));
        gdk::Display::default().unwrap().map_keyval(key).unwrap()[0].keycode() - 8
    })
}

impl Pointer {
    fn new() -> Self {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
        let path = bus.call_sync(Some(REMOTE), "/org/gnome/Mutter/RemoteDesktop", REMOTE, "CreateSession", None, None,
            gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE).unwrap().child_value(0).str().unwrap().to_string();
        let this = Self { bus, path, at: Cell::default() };
        this.call("Start", None);
        this.call("NotifyPointerMotionRelative", Some((-5000.0, -5000.0).to_variant()));
        this.key(&["Shift"]);
        this
    }

    fn call(&self, method: &str, values: Option<glib::Variant>) {
        self.bus.call_sync(Some(REMOTE), &self.path, &format!("{REMOTE}.Session"), method, values.as_ref(), None,
            gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE).unwrap();
    }

    fn go(&self, (x, y): (f64, f64)) {
        let (old_x, old_y) = self.at.replace((x, y));
        self.call("NotifyPointerMotionRelative", Some((x - old_x, y - old_y).to_variant()));
    }

    fn button(&self, button: i32, down: bool) {
        self.call("NotifyPointerButton", Some((button, down).to_variant()));
    }

    fn click_with(&self, button: i32) {
        self.button(button, true);
        self.button(button, false);
    }

    fn click(&self) {
        self.click_with(272);
    }

    async fn drag_to(&self, to: (f64, f64)) {
        self.button(272, true);
        wait(100).await;
        self.glide(to).await;
    }

    async fn glide(&self, (x, y): (f64, f64)) {
        let (x0, y0) = self.at.get();
        for k in 1..=10 {
            let part = k as f64 / 10.0;
            self.go((x0 + (x - x0) * part, y0 + (y - y0) * part));
            wait(35).await;
        }
        wait(300).await;
    }

    fn drop(&self) {
        self.button(272, false);
    }

    fn hold(&self, name: &str, down: bool) {
        self.call("NotifyKeyboardKeycode", Some((key_code(name), down).to_variant()));
    }

    fn key(&self, names: &[&str]) {
        names.iter().for_each(|n| self.hold(n, true));
        names.iter().rev().for_each(|n| self.hold(n, false));
    }

    fn text(&self, text: &str) {
        for c in text.chars() {
            let key = c.to_lowercase().to_string();
            if c.is_uppercase() { self.key(&["Shift", &key]) } else { self.key(&[&key]) }
        }
    }
}

fn center(widget: &impl IsA<gtk::Widget>) -> (f64, f64) {
    let point = widget.compute_bounds(&widget.root().unwrap()).unwrap().center();
    (point.x() as f64, point.y() as f64)
}

/// Alle sichtbaren Widgets unter `widget`, für die `wanted` gilt.
fn find_all(widget: &gtk::Widget, wanted: &dyn Fn(&gtk::Widget) -> bool) -> Vec<gtk::Widget> {
    let mut found = vec![];
    let mut child = widget.first_child();
    while let Some(current) = child {
        if current.is_mapped() {
            if wanted(&current) {
                found.push(current.clone());
            }
            found.extend(find_all(&current, wanted));
        }
        child = current.next_sibling();
    }
    found
}

fn picture(widget: &impl IsA<gtk::Widget>, name: &str) {
    let (width, height) = (widget.width() as f64, widget.height() as f64);
    let node = (0..100).find_map(|_| {
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(widget)).snapshot(&snapshot, width, height);
        snapshot.to_node().or_else(|| {
            // Es wird gerade neu gezeichnet, so lange hat GTK kein Bild
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(10));
            None
        })
    });
    let Some(node) = node else { return println!("FAIL kein Bild {name}") };
    let area = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = widget.native().unwrap().renderer().unwrap().render_texture(&node, Some(&area));
    let folder = std::env::var("FUNDUS_BILDER").unwrap();
    texture.save_to_png(format!("{folder}/{name}.png")).unwrap();
}

async fn until(wanted: &dyn Fn() -> bool) {
    for _ in 0..100 {
        if wanted() { break }
        wait(100).await;
    }
}

fn length(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

fn news() -> String {
    app().updates.news().map(|(title, text)| format!("{title}: {text}")).unwrap_or_default()
}

fn listing(path: &Path) -> Vec<String> {
    let mut names: Vec<_> =
        fs::read_dir(path).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

fn light(on: bool) {
    let scheme = if on { adw::ColorScheme::ForceLight } else { adw::ColorScheme::ForceDark };
    adw::StyleManager::default().set_color_scheme(scheme);
}

struct Test {
    root: PathBuf,
    w: Rc<Window>,
    b: Rc<Browser>,
    pointer: Pointer,
}

impl Test {
    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn file(&self, name: &str) -> gio::File {
        gio::File::for_path(self.path(name))
    }

    fn has(&self, name: &str) -> bool {
        self.path(name).symlink_metadata().is_ok()
    }

    fn inside(&self, name: &str) -> Vec<String> {
        listing(&self.path(name))
    }

    fn all(&self) -> Vec<String> {
        self.b.names()
    }

    fn selected(&self) -> Vec<String> {
        self.b.selected().iter().map(|i| i.display_name().into()).collect()
    }

    async fn select(&self, names: &[&str]) {
        self.b.select_files(&names.iter().map(|n| self.file(n)).collect::<Vec<_>>());
        wait(400).await;
    }

    fn here(&self) -> String {
        crate::ops::name_of(&self.b.here())
    }

    async fn go(&self, file: &gio::File) {
        self.w.go(file);
        wait(900).await;
    }

    async fn at_file(&self, name: &str) {
        let point = self.b.center_of(name).unwrap_or_else(|| panic!("{name} nicht zu sehen"));
        self.pointer.go(point);
        wait(150).await;
    }

    async fn act(&self, action: &str) {
        WidgetExt::activate_action(&self.w.widget, &format!("win.{action}"), None).unwrap();
        wait(800).await;
    }

    async fn act_with(&self, action: &str, value: &str) {
        WidgetExt::activate_action(&self.w.widget, &format!("win.{action}"), Some(&value.to_variant())).unwrap();
        wait(700).await;
    }

    fn dialog(&self) -> Option<adw::Dialog> {
        self.w.widget.visible_dialog()
    }

    fn heading(&self) -> String {
        self.dialog().and_downcast::<adw::AlertDialog>().and_then(|d| d.heading()).unwrap_or_default().into()
    }

    async fn close_dialog(&self) {
        if let Some(dialog) = self.dialog() {
            dialog.force_close();
        }
        wait(400).await;
    }

    /// Klickt den Knopf mit dieser Aufschrift im offenen Dialog.
    async fn press(&self, label: &str) {
        let Some(dialog) = self.dialog() else { return println!("FAIL kein Dialog für „{label}“") };
        let is_it = |w: &gtk::Widget| w.downcast_ref::<gtk::Button>().is_some_and(|b| b.label().as_deref() == Some(label));
        match find_all(dialog.upcast_ref(), &is_it).first() {
            Some(button) => button.downcast_ref::<gtk::Button>().unwrap().emit_clicked(),
            None => println!("FAIL kein Knopf „{label}“"),
        }
        wait(900).await;
    }

    fn with_class(&self, class: &str) -> Vec<gtk::Widget> {
        find_all(self.w.widget.upcast_ref(), &|w| w.has_css_class(class))
    }

    /// Sichtbares Widget, dessen Hinweistext mit `text` beginnt.
    fn tipped(&self, text: &str) -> gtk::Widget {
        let starts = |w: &gtk::Widget| w.tooltip_text().is_some_and(|t| t.starts_with(text));
        find_all(self.w.widget.upcast_ref(), &starts).first().unwrap_or_else(|| panic!("„{text}“ fehlt")).clone()
    }

    fn popover(&self) -> Option<gtk::Widget> {
        find_all(self.b.widget.upcast_ref(), &|w| w.is::<gtk::PopoverMenu>()).pop()
    }

    async fn job(&self, work: Work) {
        app().run_job(&self.w, "Test", work, true, |_, _| ());
        wait(900).await;
    }

    async fn click_on(&self, widget: &gtk::Widget) {
        self.pointer.go(center(widget));
        self.pointer.click();
        wait(900).await;
    }

    async fn maximize(&self) {
        self.w.widget.maximize();
        wait(1000).await;
    }

    /// Staffelt die Änderungszeiten von „eben“ bis vor Jahren.
    fn spread_times(&self) {
        for (k, name) in self.inside("").iter().enumerate() {
            let age = Duration::from_secs_f64(3600.0 * 1.9f64.powi(k as i32));
            if !self.path(name).is_symlink() {
                fs::File::open(self.path(name)).unwrap().set_modified(SystemTime::now() - age).unwrap();
            }
        }
    }

    async fn fill(&self, name: &str) -> Duration {
        fs::create_dir(self.path(name)).unwrap();
        for k in 0..20_000 {
            fs::File::create(self.path(name).join(format!("{k}.txt"))).unwrap();
        }
        let start = Instant::now();
        self.w.go(&self.file(name));
        while self.b.selection.n_items() < 20_000 || self.b.sorted.pending() > 0 {
            wait(10).await;
        }
        start.elapsed()
    }

    // ---- Abläufe

    async fn mouse(&self) {
        let (p, empty) = (&self.pointer, (1370.0, 700.0));
        self.maximize().await;
        self.at_file("Foto 1.jpg").await;
        p.click();
        wait(600).await;
        check("Klick wählt", self.selected() == ["Foto 1.jpg"], self.selected());
        self.at_file("Foto 3.jpg").await;
        p.hold("Ctrl", true);
        wait(100).await;
        p.click();
        wait(100).await;
        p.hold("Ctrl", false);
        wait(700).await;
        check("Strg+Klick ergänzt", self.selected() == ["Foto 1.jpg", "Foto 3.jpg"], self.selected());
        picture(&self.w.widget, "auswahl");
        p.drag_to(self.b.center_of("Urlaub").unwrap()).await;
        picture(&self.w.widget, "ziehen");
        check("Ziel hervorgehoben", self.with_class("drop-here").len() == 1, ());
        p.drop();
        wait(1200).await;
        let there = self.inside("Urlaub");
        let moved = there.contains(&"Foto 1.jpg".into()) && there.contains(&"Foto 3.jpg".into());
        check("Ziehen verschiebt", moved && !self.has("Foto 1.jpg"), there);
        self.at_file("Urlaub").await;
        p.click();
        p.click();
        wait(1000).await;
        check("Doppelklick öffnet", self.here() == "Urlaub", self.here());
        p.key(&["Alt", "Left"]);
        wait(900).await;
        check("Alt+Links zurück, Ordner markiert", self.selected() == ["Urlaub"], (self.here(), self.selected()));
        p.go(empty);
        p.drag_to(self.b.center_of("Ton.ogg").unwrap()).await;
        picture(&self.w.widget, "gummiband");
        p.drop();
        wait(300).await;
        check("Gummiband", self.selected().contains(&"Ton.ogg".into()), self.selected());
        p.go(empty);
        p.click();
        wait(800).await;
        check("Klick ins Leere hebt auf", self.selected().is_empty(), self.selected());
        self.at_file("Brief.pdf").await;
        p.click_with(RIGHT);
        wait(700).await;
        check("Rechtsklick", self.selected() == ["Brief.pdf"] && self.popover().is_some(), self.selected());
        if let Some(popover) = self.popover() {
            picture(&popover, "menue");
        }
        p.key(&["Escape"]);
        wait(500).await;
        p.go(empty);
        p.click_with(RIGHT);
        wait(700).await;
        check("Hintergrundmenü", self.selected().is_empty() && self.popover().is_some(), self.selected());
        p.key(&["Escape"]);
        wait(500).await;
        self.at_file("Notiz mit einem ziemlich langen Dateinamen, der umbricht.txt").await;
        p.click();
        wait(800).await;
        self.click_on(&self.tipped("In den Papierkorb (Entf)")).await;
        check("Aktionsleiste löscht", !self.inside("").iter().any(|n| n.starts_with("Notiz")), self.inside(""));
        picture(&self.w.widget, "meldung");
        self.at_file("Projekte").await;
        p.click_with(MIDDLE);
        wait(900).await;
        check("Mittelklick öffnet Tab", self.w.tabs.n_pages() == 2, self.w.tabs.n_pages());
        picture(&self.w.widget, "tabs");
        self.act("close-tab").await;
        check("Tab zu", self.w.tabs.n_pages() == 1, self.w.tabs.n_pages());

        // der erste Tab ist jetzt womöglich zu, deshalb neu nachsehen
        let b = self.w.browser().unwrap();
        self.w.go(&self.file("Urlaub"));
        wait(900).await;
        let crumbs = self.with_class("crumb");
        self.click_on(&crumbs[crumbs.len() - 2]).await;
        check("Reiter navigiert", b.here().equal(&self.file("")), b.here().uri());
        self.act_with("view", "list").await;
        let header = find_all(b.widget.upcast_ref(), &|w| w.css_name() == "button" && w.parent().is_some_and(|p| p.css_name() == "header"));
        self.click_on(&header[1]).await;
        check("Spaltenkopf sortiert", pref(|p| p.sort == "size"), pref(|p| p.sort.clone()));
        picture(&self.w.widget, "liste-sortiert");
        self.click_on(&self.tipped("Übersicht\n")).await;
        check("Schiene öffnet Übersicht", b.page() == "start", b.page());
        let wanted = self.path("Projekte").display().to_string();
        let card = find_all(b.widget.upcast_ref(), &|w| {
            w.has_css_class("card-button") && w.tooltip_text().is_some_and(|t| t == wanted)
        });
        self.click_on(&card[0]).await;
        check("Kachel öffnet", b.here().equal(&self.file("Projekte")), b.here().uri());
    }

    async fn keys(&self) {
        let p = &self.pointer;
        self.maximize().await;
        self.select(&["Foto 2.jpg"]).await;
        p.key(&["Ctrl", "c"]);
        wait(300).await;
        p.key(&["Ctrl", "v"]);
        wait(1000).await;
        check("Kopieren/Einfügen am selben Ort", self.has("Foto 2 (Kopie).jpg"), self.inside(""));
        check("Kopie markiert", self.selected() == ["Foto 2 (Kopie).jpg"], self.selected());
        p.key(&["Ctrl", "z"]);
        wait(1000).await;
        check("Rückgängig", !self.has("Foto 2 (Kopie).jpg"), self.inside(""));
        p.key(&["Ctrl", "Shift", "z"]);
        wait(1000).await;
        check("Wiederholen", self.has("Foto 2 (Kopie).jpg"), self.inside(""));
        self.select(&["Foto 2.jpg"]).await;
        p.key(&["F2"]);
        wait(800).await;
        picture(&self.w.widget, "umbenennen");
        p.text("Neu");
        wait(200).await;
        p.key(&["Return"]);
        wait(1000).await;
        check("F2 ersetzt nur den Stamm", self.has("Neu.jpg"), self.inside(""));
        check("Umbenanntes markiert", self.selected() == ["Neu.jpg"], self.selected());
        p.key(&["Ctrl", "x"]);
        wait(400).await;
        check("Ausschneiden verblasst", self.b.opacity_of("Neu.jpg").is_some_and(|o| o < 0.9), ());
        self.go(&self.file("Musik")).await;
        p.key(&["Ctrl", "v"]);
        wait(1000).await;
        check("Ausschneiden/Einfügen", self.inside("Musik") == ["Neu.jpg"] && !self.has("Neu.jpg"), self.inside("Musik"));
        check("Zwischenablage danach leer", app().cut_uris.borrow().is_empty(), ());
        p.key(&["Delete"]);
        wait(1000).await;
        check("Entf in Papierkorb", self.inside("Musik").is_empty(), self.inside("Musik"));
        picture(&self.w.widget, "leer");
        p.key(&["Ctrl", "z"]);
        wait(1200).await;
        check("Papierkorb rückgängig", self.inside("Musik") == ["Neu.jpg"], self.inside("Musik"));
        p.key(&["BackSpace"]);
        wait(800).await;
        check("Rücktaste: hoch", self.b.here().equal(&self.file("")), self.here());
        for key in ["n", "o", "t"] {
            p.key(&[key]);
            wait(40).await;
        }
        wait(1200).await;
        check("Tippen sucht", self.all().len() == 1 && self.b.entry.text() == "not", (self.b.entry.text(), self.all()));
        picture(&self.w.widget, "suche");
        p.key(&["Escape"]);
        wait(600).await;
        check("Esc beendet Suche", self.all().len() > 8, self.all());
        p.key(&["Ctrl", "l"]);
        wait(400).await;
        let entry = &self.w.pathbar.entry;
        p.key(&["Escape"]);
        wait(400).await;
        check("Esc schließt das Pfadfeld", !entry.is_mapped(), ());
        self.go(&gio::File::for_path("/usr")).await; // kurzer Pfad, daneben ist Platz
        let bar = self.w.pathbar.widget.compute_bounds(&self.w.widget).unwrap();
        p.go(((bar.x() + bar.width() - 6.0) as f64, center(&self.w.pathbar.widget).1));
        p.click();
        wait(400).await;
        check("Klick neben den Pfad öffnet das Feld", entry.is_mapped() && entry.text().starts_with('/'), entry.text());
        p.key(&["Escape"]);
        wait(400).await;
        self.go(&self.file("")).await;
        self.click_on(&self.tipped("Pfad ändern")).await;
        check("Klick auf den offenen Ordner öffnet das Feld", entry.is_mapped(), ());
        entry.set_text(&self.path("Proj").to_string_lossy());
        entry.set_position(-1);
        p.key(&["Tab"]);
        wait(200).await;
        check("Tab ergänzt", entry.text() == format!("{}/", self.path("Projekte").display()), entry.text());
        picture(&self.w.widget, "pfadfeld");
        p.key(&["Return"]);
        wait(800).await;
        check("Pfad öffnet", self.here() == "Projekte", self.here());
        p.key(&["Alt", "Up"]);
        wait(800).await;
        p.key(&["Ctrl", "Shift", "n"]);
        wait(800).await;
        p.text("Projekte");
        wait(300).await;
        picture(&self.w.widget, "name-vergeben");
        p.text("X");
        p.key(&["Return"]);
        wait(900).await;
        check("Neuer Ordner", self.path("ProjekteX").is_dir(), self.inside(""));
        check("neuer Ordner markiert", self.selected() == ["ProjekteX"], self.selected());
        for name in ["Foto 1.jpg", "programm.py", "Brief.pdf", "Clip.webm"] {
            self.select(&[name]).await;
            p.key(&["space"]);
            wait(if name == "Clip.webm" { 3500 } else { 1300 }).await;
            picture(&self.w.widget, &format!("vorschau-{name}"));
            check(&format!("Vorschau {name}"), self.dialog().is_some(), ());
            if name == "Foto 1.jpg" {
                p.key(&["Right"]);
                wait(800).await;
                check("Vorschau blättert", self.selected() == ["Foto 2 (Kopie).jpg"], self.selected());
            }
            p.key(&["space"]);
            wait(700).await;
            check("Leertaste schließt", self.dialog().is_none(), ());
        }
        p.key(&["Ctrl", "h"]);
        wait(500).await;
        check("Strg+H", self.all().contains(&".versteckt".into()), self.all());
        p.key(&["Ctrl", "h"]);
        p.key(&["Ctrl", "t"]);
        wait(600).await;
        check("Strg+T", self.w.tabs.n_pages() == 2, self.w.tabs.n_pages());
    }

    async fn dialogs(&self) {
        self.maximize().await;
        self.select(&["Foto 1.jpg"]).await;
        for name in ["properties", "open-with", "compress", "preferences", "shortcuts", "about", "empty-trash"] {
            self.act(name).await;
            wait(500).await; // Einblendung
            check(name, self.dialog().is_some(), ());
            picture(&self.w.widget, &format!("dialog-{name}"));
            self.close_dialog().await;
        }
        self.act("compress").await;
        self.press("Erstellen").await;
        check("Archiv erstellen", self.has("Foto 1.zip") && self.selected() == ["Foto 1.zip"], self.selected());
        self.select(&["Foto 1.jpg", "Foto 2.jpg", "Foto 3.jpg"]).await;
        self.act("rename").await;
        picture(&self.w.widget, "dialog-stapel");
        self.press("Umbenennen").await;
        check("Stapelumbenennung", self.has("Foto 2 2.jpg"), self.inside(""));
        fs::create_dir_all(self.path("Urlaub/Projekte")).unwrap();
        fs::write(self.path("Urlaub/Projekte/x"), "anders").unwrap();
        fs::write(self.path("Urlaub/Brief.pdf"), "alt").unwrap();
        self.w.transfer(vec![self.file("Brief.pdf"), self.file("Projekte")], self.file("Urlaub"), false);
        wait(900).await;
        picture(&self.w.widget, "dialog-konflikt");
        self.press("Beide behalten").await;
        picture(&self.w.widget, "dialog-ordnerkonflikt");
        self.press("Zusammenführen").await;
        self.press("Überspringen").await;
        let there = self.inside("Urlaub");
        let kept = fs::read_to_string(self.path("Urlaub/Projekte/x")).unwrap();
        check("Konflikte", there.contains(&"Brief (2).pdf".into()) && kept == "anders", (there, kept));
        check("Vorgang fertig", app().jobs.borrow().is_empty(), ());
        self.w.transfer(vec![self.file("Projekte")], self.file("Projekte"), true);
        wait(900).await;
        check("Fehlerdialog", self.heading().contains("nicht alles"), self.heading());
        picture(&self.w.widget, "dialog-fehler");
        self.close_dialog().await;
        self.select(&["Archiv.zip"]).await;
        self.act("extract").await;
        wait(300).await;
        check("Entpacken", self.selected().len() == 1 && self.selected() != ["Archiv.zip"], self.selected());
        self.act("link").await;
        check("Verknüpfen", self.path(&self.selected()[0]).is_symlink(), self.selected());
        self.select(&["Projekte"]).await;
        self.act_with("color", "orange").await;
        let color = crate::art::folder_color(&self.file("Projekte"));
        check("Ordnerfarbe gespeichert", color.as_deref() == Some("orange"), color);
        self.select(&["Foto 10.jpg"]).await;
        self.act("trash").await;
        self.go(&trash()).await;
        wait(500).await;
        check("Papierkorb zeigt Datei", self.all() == ["Foto 10.jpg"], self.all());
        self.act("select-all").await;
        picture(&self.w.widget, "papierkorb");
        self.act("restore").await;
        wait(400).await;
        check("Wiederherstellen", self.has("Foto 10.jpg") && self.all().is_empty(), self.all());
        self.go(&gio::File::for_uri("recent:///")).await;
        check("Verlauf öffnet", self.b.folder.error.borrow().is_none(), self.b.folder.error.borrow().clone());
        self.go(&gio::File::for_path("/root")).await;
        picture(&self.w.widget, "kein-zugriff");
        check("gesperrter Ordner", self.b.page() == "status", self.b.page());
        self.go(&self.file("gibtsnicht")).await;
        picture(&self.w.widget, "fehlt");
        self.go(&self.file("Musik")).await;
        fs::remove_dir(self.path("Musik")).unwrap();
        wait(900).await;
        check("gelöschter Ordner wird verlassen", self.b.here().equal(&self.file("")), self.here());
        app().run_job(&self.w, "Kopieren: Testlauf", Work::new(|j| {
            j.progress.total.store(100_000_000, Relaxed);
            j.progress.done.store(42_000_000, Relaxed);
            std::thread::sleep(Duration::from_secs(2));
            Ok(())
        }), true, |_, _| ());
        wait(1000).await;
        check("Karte des Vorgangs", self.with_class("job-card").len() == 1, ());
        picture(&self.w.widget, "vorgang");
        self.w.widget.close();
        wait(600).await;
        check("Schließen fragt nach", self.heading() == "Vorgänge abbrechen?", self.heading());
        self.close_dialog().await;
    }

    async fn unique(&self) {
        let today = today();
        self.spread_times();
        wait(800).await;
        self.select(&["Projekte"]).await;
        self.act_with("color", "orange").await;
        self.select(&["Urlaub"]).await;
        self.act("note").await;
        wait(400).await;
        picture(&self.w.widget, "notiz-dialog");
        self.pointer.text("Fotos");
        wait(300).await;
        self.press("Ankleben").await;
        let note = |name: &str| app().marks.borrow().get(Some(&self.path(name))).and_then(|e| e.note.clone());
        check("Notiz gespeichert", note("Urlaub").as_deref() == Some("Fotos"), note("Urlaub"));
        app().change_marks(|m| {
            m.set_note(&[self.path("Urlaub")], "Fotos für Oma aussortieren")?;
            m.set_note(&[self.path("Foto 1.jpg")], "beste Version!")?;
            m.set_day(&[self.path("programm.py")], Key::Due, Some(&today))?;
            m.set_day(&[self.path("Foto 10.jpg")], Key::Expire, Some(&plus(&today, 3)))
        });
        self.select(&["Brief.pdf"]).await;
        self.act_with("due", "7").await;
        self.select(&["Clip.webm"]).await;
        self.act_with("expire", "1").await;
        self.act_with("expire", "pick").await;
        picture(&self.w.widget, "datum-dialog");
        self.press("Festlegen").await;
        self.b.selection.unselect_all();
        wait(600).await;
        light(false);
        wait(400).await;
        picture(&self.w.widget, "raster-dunkel");
        light(true);
        wait(400).await;
        picture(&self.w.widget, "raster-hell");
        let badge = self.with_class("due-count");
        check("Zähler in der Schiene", badge.len() == 1 && badge[0].downcast_ref::<gtk::Label>().unwrap().text() == "1", ());
        self.b.toggle_search();
        self.b.entry.set_text("oma");
        wait(1000).await;
        check("Suche findet Notiz", self.all() == ["Urlaub"], self.all());
        self.b.toggle_search();
        wait(500).await;
        let from = self.file("Urlaub");
        self.job(Work::new(move |j| j.rename(&[(from.clone(), "Reise".into())]))).await;
        check("Notiz wandert mit", note("Reise").is_some() && note("Urlaub").is_none(), ());
        app().undo(&self.w);
        wait(900).await;
        check("und zurück", note("Urlaub").is_some(), ());
        self.w.go(&start_page());
        wait(3500).await;
        picture(&self.w.widget, "uebersicht-hell");
        light(false);
        wait(500).await;
        picture(&self.w.widget, "uebersicht-dunkel");
        self.go(&self.file("")).await;
        app().change_marks(|m| m.set_day(&[self.path("Clip.webm")], Key::Expire, Some(&today)));
        app().sweep();
        wait(1000).await;
        check("Abgelaufenes im Papierkorb", !self.has("Clip.webm") && self.has("Foto 10.jpg"), self.inside(""));
        app().undo(&self.w);
        wait(1000).await;
        check("Rückgängig holt es zurück", self.has("Clip.webm"), self.inside(""));
        app().sweep();
        wait(700).await;
        check("bleibt danach", self.has("Clip.webm"), self.inside(""));
    }

    async fn model(&self) {
        for _ in 0..5 {
            Job::default().run(&{
                let (file, dest) = (self.file("Foto 1.jpg"), self.file(""));
                Work::new(move |j| j.transfer(std::slice::from_ref(&file), &dest, false))
            });
        }
        wait(800).await;
        let wanted: Vec<_> = self.inside("").into_iter().filter(|n| !n.starts_with('.')).collect();
        let mut shown = self.all();
        shown.sort();
        check("neue Kopien erscheinen", shown == wanted, (shown, wanted));
        self.select(&["Foto 1.jpg"]).await;
        fs::write(self.path("Urlaub/Foto 1.jpg"), "x".repeat(77)).unwrap();
        let (file, dest) = (self.file("Urlaub/Foto 1.jpg"), self.file(""));
        Job { ask: Some(Box::new(|_| (Answer::Replace, true))), ..Default::default() }
            .run(&Work::new(move |j| j.transfer(std::slice::from_ref(&file), &dest, false)));
        wait(700).await;
        let size = self.b.selected().first().map(info_size);
        check("ersetzte Datei aktualisiert", size == Some(77), size);
        check("Auswahl überlebt Änderung", self.selected() == ["Foto 1.jpg"], self.selected());
        fs::rename(self.path("Ton.ogg"), self.path("Klang.ogg")).unwrap();
        fs::remove_file(self.path("Clip.webm")).unwrap();
        std::os::unix::fs::symlink("/nix", self.path("kaputt")).unwrap();
        wait(600).await;
        let all = self.all();
        let shown = |name: &str| all.contains(&name.to_string());
        let right = shown("Klang.ogg") && shown("kaputt") && !shown("Ton.ogg") && !shown("Clip.webm");
        check("Änderungen von außen", right, &all);
        let time = self.fill("viel").await;
        println!("     20.000 Dateien geladen und sortiert in {time:.2?}");
        check("natürliche Sortierung", self.all()[10] == "10.txt", &self.all()[..12]);
        let start = Instant::now();
        self.b.selection.select_all();
        wait(1).await;
        println!("     alles ausgewählt in {:.2?}", start.elapsed());
    }

    async fn rest(&self) {
        self.b.toggle_search();
        self.b.entry.set_text("GnomeAutoar");
        wait(800).await;
        check("Name findet nichts", self.all().is_empty(), self.all());
        let content = self.tipped("Auch den Inhalt").downcast::<gtk::ToggleButton>().unwrap();
        content.set_active(true);
        wait(800).await;
        check("Inhaltssuche", self.all() == ["programm.py"], self.all());
        content.set_active(false);
        self.b.entry.set_text("");
        self.tipped("Nach Dateityp").downcast::<gtk::DropDown>().unwrap().set_selected(3);
        wait(900).await;
        check("Filter Bilder rekursiv", self.all().len() == 7, self.all());
        picture(&self.w.widget, "filter");
        self.b.toggle_search();
        wait(600).await;
        check("Filter zurück", self.all().len() == 15, self.all());

        let other = PathBuf::from(format!("/dev/shm/fundus-{}", glib::uuid_string_random()));
        fs::create_dir(&other).unwrap();
        fs::write(other.join("a.txt"), "a").unwrap();
        self.go(&gio::File::for_path(&other)).await;
        self.act("select-all").await;
        self.act("duplicate").await;
        self.act("undo").await;
        check("Rückgängig ohne Papierkorb fragt", self.heading().contains("endgültig"), self.heading());
        picture(&self.w.widget, "ohne-papierkorb");
        self.press("Löschen").await;
        check("danach weg, Original da", listing(&other) == ["a.txt"], listing(&other));
        self.act("select-all").await;
        self.act("cut").await;
        self.go(&self.file("Musik")).await;
        self.act("paste").await;
        let moved = self.inside("Musik") == ["a.txt"] && listing(&other).is_empty();
        check("Verschieben über Laufwerke", moved, listing(&other));
        fs::remove_dir_all(&other).unwrap();

        let photo = gdk::Texture::from_filename(self.path("Foto 1.jpg")).unwrap().save_to_png_bytes();
        let clipboard = self.w.widget.clipboard();
        clipboard.set_content(Some(&gdk::ContentProvider::for_bytes("image/png", &photo))).unwrap();
        self.act("paste").await;
        wait(300).await;
        check("Bild einfügen", self.selected() == ["Eingefügtes Bild.png"], (self.inside("Musik"), self.selected()));
        self.act_with("new-document", "").await;
        self.press("Erstellen").await;
        check("Neue Datei", self.has("Musik/Neue Datei.txt"), self.inside("Musik"));
        self.act("column-mode").await;
        self.act("column-owner").await;
        self.act_with("view", "list").await;
        picture(&self.w.widget, "spalten");
        self.act_with("view", "grid").await;
        self.maximize().await;
        self.go(&self.file("")).await;
        self.at_file("Brief.pdf").await;
        self.pointer.drag_to(center(&self.tipped("Rechnungen\n"))).await;
        self.pointer.drop();
        wait(1000).await;
        check("Ablegen in der Schiene", self.inside("Rechnungen") == ["Brief.pdf"], self.inside("Rechnungen"));
        self.go(&self.file("Urlaub")).await;
        let places = || find_all(self.w.sidebar.widget.upcast_ref(), &|w| w.tooltip_text().is_some_and(|t| t.starts_with("Urlaub"))).len();
        self.act("bookmark").await;
        check("Gelöst", places() == 0, places());
        self.act("bookmark").await;
        check("Angeheftet", places() == 1, places());

        app().new_window(&[start_page()]);
        wait(1000).await;
        check("zweites Fenster", app().windows().len() == 2, app().windows().len());
        let second = app().windows()[1].clone();
        let act = |name: &str| WidgetExt::activate_action(&second.widget, name, None).unwrap();
        second.add_tab(&self.file("Urlaub"), true);
        wait(600).await;
        act("win.close-tab");
        wait(500).await;
        act("win.reopen-tab");
        wait(600).await;
        check("Tab wieder geöffnet", second.tabs.n_pages() == 2, second.tabs.n_pages());
        act("win.close-tab");
        wait(500).await;
        act("win.close-tab");
        wait(800).await;
        check("letzter Tab schließt Fenster", app().windows().len() == 1, app().windows().len());
        let alive = Rc::strong_count(&second);
        check("geschlossenes Fenster ist aufgeräumt", alive == 1 && app().browsers().len() == 1, alive);
        self.go(&start_page()).await;
        self.b.toggle_search();
        self.b.entry.set_text("umbricht");
        wait(1500).await;
        picture(&self.w.widget, "suche-uebersicht");
        check("Suche von der Übersicht", self.b.searching.get(), ());
    }

    /// Ruft Fundus über D-Bus auf, wie es andere Apps für „Im Ordner anzeigen“ tun; liefert das neue Fenster.
    async fn call(&self, method: &str, names: &[&str]) -> Option<Rc<Window>> {
        let before = app().windows().len();
        let uris: Vec<String> = names.iter().map(|n| self.file(n).uri().into()).collect();
        let bus = gio::bus_get_future(gio::BusType::Session).await.unwrap();
        let result = bus.call_future(
            Some(crate::service::NAME), "/org/freedesktop/FileManager1", crate::service::NAME,
            method, Some(&(uris, "").to_variant()), None, gio::DBusCallFlags::NONE, 5000).await;
        wait(1200).await;
        check(&format!("{method} antwortet"), result.is_ok(), result);
        app().windows().get(before).cloned()
    }

    async fn service(&self) {
        let selected = |w: &Window| -> Vec<String> {
            w.browser().unwrap().selected().iter().map(|i| i.display_name().into()).collect()
        };
        let here = |w: &Window| w.browser().unwrap().here();

        let window = self.call("ShowItems", &["Brief.pdf", "Urlaub"]).await;
        let found = window.as_deref().map(|w| (here(w).path().unwrap(), w.tabs.n_pages(), selected(w)));
        let right = found.as_ref().is_some_and(|(path, tabs, names)| *path == self.root && *tabs == 1
            && names.len() == 2 && names.contains(&"Brief.pdf".into()) && names.contains(&"Urlaub".into()));
        check("Im Ordner anzeigen markiert Datei und Ordner", right, found);
        if let Some(window) = &window {
            picture(&window.widget, "dienst-markiert");
        }

        let window = self.call("ShowFolders", &["Urlaub", "Musik"]).await;
        let found = window.as_deref().map(|w| (here(w).path().unwrap(), w.tabs.n_pages()));
        check("Ordner anzeigen öffnet Tabs", found == Some((self.path("Urlaub"), 2)), found);

        let window = self.call("ShowItemProperties", &["Brief.pdf"]).await;
        let title = window.and_then(|w| w.widget.visible_dialog()).map(|d| d.title());
        check("Eigenschaften anzeigen", title.as_deref() == Some("Eigenschaften"), title);

        let window = self.call("ShowItems", &[]).await;
        check("ohne Dateien kein Fenster", window.is_none(), ());
    }

    /// Archive aus anderen Apps, Skripte und Steam.
    async fn apps(&self) {
        let selected = |w: &Window| -> Vec<String> {
            w.browser().unwrap().selected().iter().map(|i| i.display_name().into()).collect()
        };
        app().open(&[self.file("Archiv.zip")]);
        wait(2500).await;
        let window = app().windows().get(1).cloned();
        let found = window.as_deref().map(|w| (w.browser().unwrap().here().path().unwrap(), selected(w)));
        let right = found.as_ref().is_some_and(|(path, names)| *path == self.root && names.len() == 1
            && names[0] != "Archiv.zip" && self.path(&names[0]).is_dir());
        check("Archiv von außen wird entpackt", right, found);
        app().open(&[self.file("Urlaub"), self.file("Musik")]);
        wait(1200).await;
        let tabs = app().windows().last().unwrap().tabs.n_pages();
        check("Ordner von außen bleiben Ordner", app().windows().len() == 3 && tabs == 2, tabs);
        app().windows()[1..].iter().for_each(|w| w.widget.close());
        wait(600).await;

        // Fundus als Standard für ZIP, nur in dieser Testumgebung
        let apps = glib::user_data_dir().join("applications");
        fs::create_dir_all(&apps).unwrap();
        fs::write(apps.join("de.aislop.Fundus.desktop"),
            "[Desktop Entry]\nType=Application\nName=Fundus\nExec=true %U\nMimeType=application/zip;\n").unwrap();
        fs::write(glib::user_config_dir().join("mimeapps.list"),
            "[Default Applications]\napplication/zip=de.aislop.Fundus.desktop\n").unwrap();
        wait(1500).await;
        let before = self.all().len();
        self.select(&["Archiv.zip"]).await;
        self.act("open").await;
        wait(800).await;
        let one_more = self.all().len() == before + 1 && app().windows().len() == 1;
        check("Archiv in Fundus wird gleich hier entpackt", one_more, self.all());

        let labels = |menu: &gio::Menu| {
            fn walk(menu: &gio::MenuModel, out: &mut Vec<String>) {
                for i in 0..menu.n_items() {
                    out.extend(menu.item_attribute_value(i, "label", None).and_then(|l| l.get::<String>()));
                    for link in ["section", "submenu"] {
                        if let Some(inner) = menu.item_link(i, link) {
                            walk(&inner, out);
                        }
                    }
                }
            }
            let mut out = vec![];
            walk(menu.upcast_ref(), &mut out);
            out
        };
        check("ohne Skripte kein Menü", !labels(&self.w.background_menu()).contains(&"Skripte".into()), ());
        let scripts = glib::user_data_dir().join("nautilus/scripts");
        fs::create_dir_all(&scripts).unwrap();
        let script = |name: &str, mode: u32| {
            use std::os::unix::fs::PermissionsExt;
            let path = scripts.join(name);
            let out = scripts.join("ergebnis");
            fs::write(&path, format!("#!/bin/sh\nprintf '%s|' \"$PWD\" \"$NAUTILUS_SCRIPT_CURRENT_URI\" \
                \"$NAUTILUS_SCRIPT_SELECTED_FILE_PATHS\" \"$NAUTILUS_SCRIPT_SELECTED_URIS\" \"$@\" > '{}'\n",
                out.display())).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        };
        script("An Claude_1", 0o755);
        script("nicht ausführbar", 0o644);
        self.select(&["Foto 1.jpg"]).await;
        let shown = labels(&self.w.selection_menu(&self.b.selected()));
        let right = shown.contains(&"Skripte".into()) && shown.contains(&"An Claude__1".into())
            && !shown.contains(&"nicht ausführbar".into());
        check("Skripte im Rechtsklick", right, shown);
        self.act_with("script", "An Claude_1").await;
        let (root, photo) = (self.root.display(), self.file("Foto 1.jpg").uri());
        let real = self.root.canonicalize().unwrap(); // /home ist auf Silverblue ein Verweis
        let wanted = format!("{}|{}|{root}/Foto 1.jpg\n|{photo}\n|Foto 1.jpg|", real.display(), self.b.here().uri());
        let result = fs::read_to_string(scripts.join("ergebnis")).unwrap_or_default();
        check("Skript bekommt die Auswahl", result == wanted, (result, wanted));

        fs::copy("/usr/bin/true", self.path("spiel")).unwrap();
        wait(500).await;
        self.select(&["spiel"]).await;
        let steam = |t: &Self| labels(&t.w.selection_menu(&t.b.selected())).contains(&"Zu Steam hinzufügen".into());
        let expected = glib::find_program_in_path("steamos-add-to-steam").is_some();
        check("Steam bei Programmen", steam(self) == expected, expected);
        self.select(&["Foto 1.jpg"]).await;
        check("Steam nicht bei Bildern", !steam(self), ());
    }

    /// Braucht einen Wegwerf-Server mit Benutzer und Passwort „test“ und einer Datei notiz.txt:
    /// FUNDUS_NETZ=smb://test@127.0.0.1:1445/frei ./pruefen.sh netz
    async fn network(&self) {
        let share = gio::File::for_uri(&std::env::var("FUNDUS_NETZ").expect("FUNDUS_NETZ fehlt"));
        let toplevels = || gtk::Window::list_toplevels().into_iter().filter(|w| w.is_visible()).collect::<Vec<_>>();
        let login = async |password: &str, image: &str| {
            wait(2500).await;
            let windows = toplevels();
            let asked = windows.iter().find(|w| **w != *self.w.widget.upcast_ref::<gtk::Widget>()).cloned();
            check(&format!("Anmeldung fragt ({image})"), asked.is_some(), windows.len());
            if let Some(asked) = asked {
                picture(&asked, image);
            }
            self.pointer.key(&["Tab"]); // vom Feld „Domäne“ zum Passwort
            self.pointer.text(password);
            self.pointer.key(&["Return"]);
        };
        self.w.go(&share);
        login("falsch", "netz-anmeldung").await;
        login("test", "netz-anmeldung-2").await;
        wait(2500).await;
        check("Freigabe offen", self.all().contains(&"notiz.txt".into()), self.all());
        if !self.b.here().equal(&share) {
            return;
        }
        picture(&self.w.widget, "netz-freigabe");
        check("Schreiben erlaubt", self.b.writable(), ());
        self.b.select_files(&[share.child("notiz.txt")]);
        wait(500).await;
        self.act("duplicate").await;
        wait(500).await;
        check("Duplizieren", self.all().contains(&"notiz (Kopie).txt".into()), self.all());
        self.act("trash").await;
        check("ohne Papierkorb wird gefragt", self.heading().contains("endgültig"), self.heading());
        self.press("Löschen").await;
        wait(900).await;
        check("gelöscht", !self.all().contains(&"notiz (Kopie).txt".into()), self.all());
        self.go(&share.child("Bilder")).await;
        self.w.transfer(vec![self.file("Foto 1.jpg")], share.child("Bilder"), false);
        wait(1500).await;
        check("Hochladen", self.all() == ["Foto 1.jpg"], self.all());
        picture(&self.w.widget, "netz-ordner");
        self.w.ask_delete(vec![share.child("Bilder/Foto 1.jpg")], "");
        wait(500).await;
        self.press("Löschen").await;
        wait(900).await;
        check("wieder leer", self.all().is_empty(), self.all());
    }

    async fn rail(&self) {
        self.maximize().await;
        wait(800).await;
        picture(&self.w.pathbar.widget, "pfad");
        let titles = || self.with_class("rail-title").iter()
            .map(|w| w.downcast_ref::<gtk::Label>().unwrap().text().to_string()).collect::<Vec<_>>();
        let fits = || {
            let scroller = self.tipped("Übersicht\n").ancestor(gtk::ScrolledWindow::static_type());
            let space = scroller.and_downcast::<gtk::ScrolledWindow>().unwrap().vadjustment();
            check("Schiene passt ohne Scrollen", space.upper() <= space.page_size(), (space.upper(), space.page_size()));
        };
        let icons = || (center(&self.tipped("Übersicht\n")), center(&self.tipped("Zuletzt\n")));
        app().bookmarks.add(&gio::File::for_uri("smb://server.invalid/ablage"));
        wait(700).await;
        check("Fächer: feste Orte nebeneinander", icons().0.1 == icons().1.1, icons());
        let bars = find_all(self.w.sidebar.widget.upcast_ref(), &|w| w.is::<gtk::LevelBar>() && w.is_mapped()).len();
        check("Fächer: Füllstand", bars > 0, bars);
        fits();
        picture(&self.w.widget, "schiene-faecher");
        light(true);
        wait(600).await;
        picture(&self.w.widget, "schiene-faecher-hell");
        self.act("drawers").await;
        wait(600).await;
        check("Liste: feste Orte untereinander", icons().0.1 < icons().1.1, icons());
        fits();
        picture(&self.w.widget, "schiene-liste-hell");
        light(false);
        wait(600).await;
        picture(&self.w.widget, "schiene-liste");
        let title = self.with_class("rail-title").into_iter().find(|w| w.downcast_ref::<gtk::Label>().unwrap().text() == "Server");
        let (title, server) = (title.map(|t| center(&t).1), center(&self.tipped("ablage\n")).1);
        check("Server steht unter „Server“", title.is_some_and(|t| t < server), (title, server));
        app().bookmarks.load().iter().for_each(|(uri, _)| app().bookmarks.remove(uri));
        wait(700).await;
        check("ohne Angeheftetes kein Reiter", !titles().contains(&"Angeheftet".into()), titles());
        self.act("drawers").await;
        app().bookmarks.add(&self.file("Rechnungen"));
        wait(700).await;
        check("Angeheftet hat einen Reiter", titles().first().is_some_and(|t| t == "Angeheftet"), titles());
        picture(&self.w.widget, "schiene-angeheftet");
        self.click_on(&self.tipped("Übersicht\n")).await;
        self.w.widget.unmaximize();
        wait(800).await;
        self.w.widget.set_default_size(1000, 460);
        wait(1000).await;
        picture(&self.w.widget, "schiene-niedrig");
        for (address, kept) in [("smb://name:geheim@server.invalid/x", false), ("smb://name@server.invalid/neu", true)] {
            self.act("connect-server").await;
            let dialog = self.dialog().unwrap();
            let field = find_all(dialog.upcast_ref(), &|w| w.is::<gtk::Text>()).pop().and_downcast::<gtk::Text>();
            field.unwrap().set_text(address);
            wait(400).await;
            self.press("Verbinden").await;
            wait(900).await;
            let saved: Vec<_> = app().bookmarks.load().into_iter().map(|(uri, _)| uri).filter(|u| u.starts_with("smb")).collect();
            check(if kept { "Server wird gemerkt" } else { "Passwort wird nicht gespeichert" },
                saved.len() == kept as usize && self.heading().is_empty(), (saved, self.heading()));
        }
    }

    /// Stellt eine neue Version ins eigene Netz: dasselbe Programm und ein Byte mehr, oder eines, das nicht startet.
    fn publish(&self, version: &str, works: bool) {
        let home = glib::home_dir();
        let script = r#"set -e; rm -rf neu; mkdir -p neu/fundus; cp -r "$2"/data "$2"/install.sh neu/fundus
            if $1; then cp .local/bin/fundus neu/fundus; printf x >> neu/fundus/fundus
            else printf '#!/bin/sh\necho "$0: symbol lookup error: $0: undefined symbol: gtk_zu_alt"\nexit 127\n' > neu/fundus/fundus
                chmod +x neu/fundus/fundus; fi
            tar -C neu -cf - fundus | gzip -1 > netz/neu.tar.gz"#;
        let made = std::process::Command::new("bash").args(["-c", script, "-", &works.to_string()])
            .arg(std::env::current_dir().unwrap()).current_dir(&home).status().unwrap();
        assert!(made.success());
        let data = fs::read(home.join("netz/neu.tar.gz")).unwrap();
        let sum = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &data).unwrap();
        let address = std::env::var("FUNDUS_UPDATE_URL").unwrap().replace(".json", ".tar.gz");
        let answer = format!(r#"{{"tag_name": "v{version}", "assets": [{{"name": "fundus-{}.tar.gz", "size": {},
            "digest": "sha256:{sum}", "browser_download_url": "{address}"}}]}}"#, std::env::consts::ARCH, data.len());
        fs::write(home.join("netz/neu.json"), answer).unwrap();
    }

    async fn ask_again(&self) {
        app().updates.state.borrow_mut().checked = 0;
        app().updates.check();
        wait(400).await;
    }

    /// Hinweise auf neue Versionen, und was beim Einspielen schiefgehen kann.
    async fn update(&self) {
        let home = glib::home_dir();
        let (program, old) = (home.join(".local/bin/fundus"), home.join(".local/bin/.fundus-vorher"));
        let archive = home.join("netz/neu.tar.gz");
        let before = length(&program);
        check("ohne Antwort kein Hinweis", news().is_empty(), news());
        self.maximize().await;
        self.publish("99.0.0", false);
        self.ask_again().await;
        check("Hinweis auf die neue Version", news() == "Fundus 99.0.0 ist da: Jetzt aktualisieren", news());
        picture(&self.w.widget, "update-hinweis");
        light(true);
        self.act("sidebar").await;
        picture(&self.w.widget, "update-ohne-seitenleiste");
        self.act("sidebar").await;
        picture(&self.w.widget, "update-hinweis-hell");
        light(false);
        let fails = async |label: &str, reason: &str| {
            self.act("update").await;
            until(&|| self.dialog().is_some()).await;
            let text = self.dialog().and_downcast::<adw::AlertDialog>().map(|d| d.body().to_string()).unwrap_or_default();
            check(label, text.contains(reason) && text.contains("läuft unverändert weiter"), text);
            check("  das alte Programm bleibt", length(&program) == before && !old.exists() && !news().is_empty(), news());
        };
        fails("System zu alt", "gtk_zu_alt").await;
        picture(&self.w.widget, "update-fehler");
        self.close_dialog().await;
        fs::write(&archive, "halb").unwrap();
        fails("Download kaputt", "beschädigt").await;
        self.close_dialog().await;
        fs::remove_file(&archive).unwrap();
        fails("Download fehlt", "404").await;
        self.close_dialog().await;

        self.click_on(&self.tipped("Ausblenden")).await;
        check("Hinweis lässt sich ausblenden", news().is_empty(), news());
        self.ask_again().await;
        check("und bleibt es bei derselben Version", news().is_empty(), news());
        self.act("preferences").await;
        picture(&self.w.widget, "update-einstellungen");
        self.close_dialog().await;
        set_pref(|p| p.updates = false);
        app().updates.check();
        check("abgeschaltet gibt es auch kein Angebot", app().updates.offer().is_none(), app().updates.offer());
        set_pref(|p| p.updates = true);
        fs::write(home.join("netz/neu.json"), "{}").unwrap();
        self.ask_again().await;
        check("Antwort ohne Version", app().updates.offer().is_none(), app().updates.offer());

        self.publish("99.1.0", true);
        self.ask_again().await;
        check("nächste Version weist wieder hin", news() == "Fundus 99.1.0 ist da: Jetzt aktualisieren", news());
        let _ = WidgetExt::activate_action(&self.w.widget, "win.update", None);
        app().jobs.borrow().iter().for_each(|job| job.progress.cancellable.cancel());
        until(&|| app().jobs.borrow().is_empty()).await;
        wait(300).await;
        check("Abbrechen lässt alles, wie es ist", length(&program) == before && self.dialog().is_none()
            && !news().is_empty(), news());

        app().run_job(&self.w, "Kopieren: viel", Work::new(|job| {
            while !job.progress.cancellable.is_cancelled() { std::thread::sleep(Duration::from_millis(20)) }
            std::thread::sleep(Duration::from_secs(3));
            Ok(())
        }), false, |_, _| ());
        self.act("update").await;
        until(&|| news().starts_with("Startet gleich neu")).await;
        self.w.widget.close();
        wait(800).await;
        self.press("Abbrechen und schließen").await;
        check("Schließen sagt den Neustart ab", news() == "Fundus ist aktualisiert: Jetzt neu starten", news());
    }

    /// Von einer Version zur nächsten, zurück und von Hand. Nach jedem Neustart läuft dieser Test im neuen Programm
    /// weiter; was es vorfinden soll, steht in Dateien.
    async fn restart(&self) {
        let home = glib::home_dir();
        let (program, old) = (home.join(".local/bin/fundus"), home.join(".local/bin/.fundus-vorher"));
        let [stage, seen, first] = ["etappe", "gesehen", "erstes"].map(|name| home.join(name));
        let running = length(Path::new("/proc/self/exe"));
        let tabs = || {
            let mut windows: Vec<_> = app().windows().iter().map(|w| format!("{:?} {} {}", w.browser().unwrap().title(),
                w.browsers().iter().map(|b| b.here().uri()).collect::<Vec<_>>().join(" "), w.widget.is_maximized())).collect();
            windows.sort();
            format!("{} {windows:#?}", std::process::id())
        };
        let was = |path: &Path| fs::read_to_string(path).unwrap_or_default();
        let new = || (running, length(&old)) == (was(&first).parse::<u64>().unwrap() + 1, was(&first).parse().unwrap());
        let front = || app().windows().iter().find(|w| w.widget.is_active()).map(|w| w.browser().unwrap().title());
        // ohne Tastatur hat kein Fenster den Fokus, und die unsichtbare Sitzung bekommt sie erst mit dem Zeiger
        let in_front = async || {
            until(&|| front().is_some() && app().windows().len() == 2).await;
            wait(500).await;
            front().as_deref() == Some("Übersicht")
        };
        match was(&stage).as_str() {
            "" => {
                fs::write(&first, running.to_string()).unwrap();
                self.publish("99.0.0", true);
                app().change_marks(|marks| marks.set_note(&[self.path("Brief.pdf")], "bleibt"));
                self.act_with("view", "list").await;
                self.w.add_tab(&self.file("Projekte"), false);
                self.w.add_tab(&self.file("Urlaub"), true);
                let window = app().show(vec![(start_page(), vec![]), (self.file("Musik"), vec![])], "");
                window.widget.maximize();
                self.ask_again().await;
                check("Übersicht ist vorn", in_front().await, front());
                let done = self.path("Kopie fertig");
                app().run_job(&self.w, "Kopieren: viel", Work::new(move |_| {
                    std::thread::sleep(Duration::from_secs(6));
                    fs::write(&done, "").unwrap();
                    Ok(())
                }), false, |_, _| ());
                fs::write(&seen, tabs()).unwrap();
                fs::write(&stage, "neu").unwrap();
                let hint = |w: &gtk::Widget| w.tooltip_text().is_some_and(|t| t.starts_with("Fundus öffnet sich"));
                self.click_on(&find_all(window.widget.upcast_ref(), &hint)[0]).await;
                until(&|| news().starts_with("Startet gleich neu")).await;
                check("wartet auf das Kopieren", app().jobs.borrow().len() == 1 && length(&program) == running + 1, news());
                picture(&window.widget, "update-wartet");
            }
            "neu" => {
                check("das neue Programm läuft, das alte liegt bereit", new(), (running, length(&old)));
                check("das Kopieren wurde fertig", home.with_file_name("w").join("Kopie fertig").exists(), ());
                check("derselbe Prozess, dieselben Tabs", tabs() == was(&seen), (was(&seen), tabs()));
                check("dasselbe Fenster ist vorn", in_front().await, front());
                check("Einstellungen und Notizen bleiben", pref(|p| p.view == "list")
                    && app().marks.borrow().data.len() == 1, ());
                self.act("preferences").await;
                picture(&self.w.widget, "update-zurueck");
                fs::write(&stage, "zurück").unwrap();
                self.press("Zurückwechseln").await;
            }
            "zurück" => {
                check("das alte Programm läuft wieder", running.to_string() == was(&first) && length(&old) == running + 1,
                    (running, length(&old)));
                check("wieder dieselben Tabs", tabs() == was(&seen), tabs());
                check("wieder dasselbe Fenster vorn", in_front().await, front());
                let install = home.join("neu/fundus/install.sh");
                let made = gio::spawn_blocking(move || std::process::Command::new(install).output().unwrap()).await.unwrap();
                check("install.sh neben laufendem Fundus", made.status.success(), made);
                until(&|| news() == "Fundus ist aktualisiert: Jetzt neu starten").await;
                check("bietet den Neustart an", news() == "Fundus ist aktualisiert: Jetzt neu starten", news());
                picture(&self.w.widget, "update-neustart");
                fs::write(&stage, "von Hand").unwrap();
                self.act("update").await;
            }
            _ => {
                check("das eingespielte Programm läuft", new() && tabs() == was(&seen), (running, length(&old), tabs()));
                let made = std::process::Command::new(home.join("neu/fundus/install.sh")).arg("--entfernen").output();
                let made = made.unwrap();
                check("--entfernen räumt alles weg", made.status.success() && !program.exists() && !old.exists(), made);
                return;
            }
        }
        std::future::pending::<()>().await; // gleich kommt der Neustart
    }

    async fn narrow(&self) {
        self.w.widget.set_default_size(420, 720);
        wait(900).await;
        check("schmales Fenster", self.w.outer.is_collapsed(), self.w.widget.width());
        self.select(&["Urlaub"]).await;
        wait(400).await;
        picture(&self.w.widget, "schmal");
        self.act("sidebar").await;
        picture(&self.w.widget, "schmal-schiene");
        self.tipped("Übersicht\n").downcast::<gtk::Button>().unwrap().emit_clicked();
        wait(1200).await;
        picture(&self.w.widget, "schmal-uebersicht");
        check("Schiene schließt sich", !self.w.outer.shows_sidebar(), ());
        self.act("empty-trash").await;
        picture(&self.w.widget, "schmal-dialog");
        check("Dialog im schmalen Fenster", self.dialog().is_some(), ());
    }

    async fn tabs(&self) {
        let p = &self.pointer;
        let view = &self.w.tabs;
        let names = || (0..view.n_pages()).map(|i| view.nth_page(i).title().to_string()).collect::<Vec<_>>();
        let tab = |i: usize| self.with_class("folder-tab")[i].clone();
        self.maximize().await;
        check("ein Tab, ein Reiter ohne ×", self.with_class("folder-tab").len() == 1
            && self.with_class("tab-close").is_empty(), ());
        for name in ["Projekte", "Urlaub"] {
            self.at_file(name).await;
            p.click_with(MIDDLE);
            wait(900).await;
        }
        // neue Tabs liegen direkt hinter dem offenen
        check("Mittelklick legt Reiter an", names()[1..] == ["Projekte", "Urlaub"], names());
        check("Reiter in derselben Reihenfolge", self.with_class("folder-tab").len() == 3
            && center(&tab(0)).0 < center(&tab(1)).0 && center(&tab(1)).0 < center(&tab(2)).0, ());
        check("Reiter liegen ganz oben", center(&tab(1)).1 < 45.0, center(&tab(1)));
        picture(&self.w.widget, "reiter");
        self.click_on(&tab(1)).await;
        check("Klick wechselt", self.w.browser().unwrap().here().equal(&self.file("Projekte")), names());
        self.click_on(&tab(1)).await;
        check("Reiter bleibt gedrückt", tab(1).has_css_class("current"), ());
        picture(&self.w.widget, "reiter-mitte");

        p.go(center(&tab(2)));
        p.click_with(SECONDARY);
        wait(700).await;
        let popover = find_all(self.w.widget.upcast_ref(), &|w| w.is::<gtk::PopoverMenu>() && w.is_mapped()).pop();
        check("Rechtsklick zeigt Menü", popover.is_some(), ());
        let entry = find_all(popover.unwrap().upcast_ref(), &|w| {
            w.downcast_ref::<gtk::Label>().is_some_and(|l| l.label() == "Tab schließen")
        });
        self.click_on(&entry[0]).await;
        check("Menü schließt den angeklickten Tab", names()[1..] == ["Projekte"], names());

        p.go(center(&tab(1)));
        p.drag_to((center(&tab(0)).0 - 20.0, center(&tab(0)).1)).await;
        p.drop();
        wait(900).await;
        check("Ziehen sortiert um", names()[0] == "Projekte" && view.n_pages() == 2, names());

        // Datei über einen Reiter halten öffnet ihn
        self.click_on(&tab(1)).await;
        self.at_file("Foto 1.jpg").await;
        p.drag_to(center(&tab(0))).await;
        wait(900).await;
        check("Datei darüber halten wechselt", tab(0).has_css_class("current"), ());
        let (width, height) = (self.w.widget.width() as f64, self.w.widget.height() as f64);
        p.glide((width / 2.0, height * 0.7)).await;
        p.drop();
        wait(1200).await;
        check("Datei im anderen Tab abgelegt", self.inside("Projekte").contains(&"Foto 1.jpg".into()), self.inside("Projekte"));

        // herausgezogen wird ein eigenes Fenster daraus, das leere schließt sich danach
        p.go(center(&tab(0)));
        p.drag_to((width / 2.0, height * 0.7)).await;
        p.drop();
        wait(1500).await;
        check("Herausziehen öffnet Fenster", app().windows().len() == 2 && view.n_pages() == 1, (app().windows().len(), names()));
        if let Some(second) = app().windows().get(1).cloned() {
            check("Tab ist mitgekommen", second.browser().is_some_and(|b| b.here().equal(&self.file("Projekte"))), ());
            second.widget.close();
            wait(700).await;
        }

        for name in ["Musik", "Rechnungen", "Urlaub", "Musik", "Rechnungen", "Urlaub", "Musik", "Rechnungen", "Urlaub", "Musik", "Projekte"] {
            self.w.add_tab(&self.file(name), true);
            wait(120).await;
        }
        wait(700).await;
        picture(&self.w.widget, "reiter-viele");
        let visible = || {
            let current = self.with_class("folder-tab").into_iter().find(|w| w.has_css_class("current")).unwrap();
            let x = center(&current).0;
            check("offener Reiter ist sichtbar", x > 92.0 && x < self.w.widget.width() as f64 - 100.0, x);
        };
        visible();
        self.w.widget.unmaximize();
        self.w.widget.set_default_size(500, 700);
        wait(1200).await;
        visible();
        picture(&self.w.widget, "reiter-schmal");
        self.act("close-other-tabs").await;
        wait(500).await;
        check("andere schließen", view.n_pages() == 1, names());
    }

    async fn time(&self) {
        self.spread_times();
        self.maximize().await;
        self.act("timeline").await;
        let line = &self.b.timeline;
        let area = line.canvas.compute_bounds(&self.w.widget).unwrap();
        let at = |part: f32| ((area.x() + area.width() * part) as f64, area.y() as f64 + 20.0);
        self.pointer.go(at(0.35));
        self.pointer.drag_to(at(0.67)).await;
        self.pointer.drop();
        wait(700).await;
        picture(&self.w.widget, "zeitstrahl");
        check("Zeitstrahl filtert", (1..15).contains(&self.all().len()), self.all().len());
        let old = line.range.get();
        self.pointer.key(&["Left"]);
        wait(400).await;
        check("Pfeil verschiebt", line.range.get().unwrap().0 < old.unwrap().0, line.range.get());
        self.pointer.key(&["Escape"]);
        wait(500).await;
        check("Esc zeigt alles", self.all().len() == 15 && line.range.get().is_none(), self.all().len());
        line.set_range(0.1, 0.4);
        wait(400).await;
        self.go(&self.file("Urlaub")).await;
        check("neuer Ordner ohne Filter", self.all().len() == 3 && line.range.get().is_none(), self.all());
        println!("     20.000 Dateien mit Zeitstrahl in {:.2?}", self.fill("viel").await);
    }
}
