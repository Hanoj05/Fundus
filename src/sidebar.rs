//! Schiene am linken Rand: Orte, Lesezeichen (gemeinsam mit GNOME Dateien), Geräte, Netzwerk.
//! Dazu die Karten laufender Vorgänge.

use crate::app::{Running, app};
use crate::art::{self, rect};
use crate::canvas::Canvas;
use crate::dialogs::{Question, ask_text, not_empty};
use crate::marks::write_atomic;
use crate::util::*;
use crate::window::Window;
use adw::prelude::*;
use gtk::{gdk, glib, graphene, pango};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;

/// ~/.config/gtk-3.0/bookmarks, eine Zeile je Eintrag: URI [Name].
pub struct Bookmarks {
    path: PathBuf,
    monitor: Option<gio::FileMonitor>,
}

impl Bookmarks {
    pub fn new() -> Self {
        let path = glib::user_config_dir().join("gtk-3.0/bookmarks");
        let monitor = gio::File::for_path(&path)
            .monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE).ok();
        Self { path, monitor }
    }

    pub fn connect_changed(&self, changed: impl Fn() + 'static) {
        if let Some(monitor) = &self.monitor {
            monitor.connect_changed(move |_, _, _, _| changed());
        }
    }

    pub fn load(&self) -> Vec<(String, String)> {
        let text = std::fs::read(&self.path).unwrap_or_default();
        String::from_utf8_lossy(&text).lines().filter(|l| !l.is_empty()).map(|line| {
            let (uri, name) = line.split_once(' ').unwrap_or((line, ""));
            (uri.to_string(), name.to_string())
        }).collect()
    }

    fn save(&self, entries: &[(String, String)]) {
        let text: String =
            entries.iter().map(|(uri, name)| format!("{uri} {name}").trim_end().to_string() + "\n").collect();
        // Liegt die Datei als Symlink in einem Dotfiles-Ordner, bleibt der Link erhalten
        let path = self.path.canonicalize().unwrap_or_else(|_| self.path.clone());
        if let (Err(e), Some(window)) = (write_atomic(&path, &text), app().parent_for(0)) {
            window.toast(&e.to_string(), false);
        }
    }

    pub fn contains(&self, file: &gio::File) -> bool {
        self.load().iter().any(|(uri, _)| *uri == file.uri())
    }

    pub fn add(&self, file: &gio::File) {
        let mut entries = self.load();
        entries.push((file.uri().into(), String::new()));
        self.save(&entries);
    }

    pub fn remove(&self, uri: &str) {
        let mut entries = self.load();
        entries.retain(|(u, _)| u != uri);
        self.save(&entries);
    }

    fn rename(&self, uri: &str, name: &str) {
        let mut entries = self.load();
        entries.iter_mut().filter(|(u, _)| u == uri).for_each(|(_, n)| *n = name.to_string());
        self.save(&entries);
    }
}

/// Kleiner Ordner in seiner Farbe oder, für alles andere, eine Kachel mit Symbol.
fn rail_icon(icon: &str, folder: Option<gdk::RGBA>) -> Canvas {
    let (canvas, icon) = (Canvas::new(46, 36), icon.to_string());
    canvas.set_halign(gtk::Align::Center);
    canvas.set_draw(move |canvas, snapshot| {
        if let Some(color) = folder {
            let glyph = (icon != "folder-symbolic").then_some(icon.as_str());
            let folder = art::Folder { color, textures: &[], filled: false, glyph };
            return art::draw_folder(canvas, snapshot, rect(1.0, 1.0, 44.0, 34.0), &folder);
        }
        let icon = if icon == "user-trash-symbolic" && app().trash_full.get() {
            "user-trash-full-symbolic"
        } else {
            &icon
        };
        let color = canvas.color();
        art::fill_rounded(snapshot, rect(5.0, 0.0, 36.0, 36.0), 11.0, &color.with_alpha(0.12));
        art::draw_glyph(canvas, snapshot, icon, 18.0, 14.0, 9.0, &color);
    });
    canvas
}

#[derive(Default)]
struct Target {
    file: Option<gio::File>,
    mount: Option<gio::Mount>,
    volume: Option<gio::Volume>,
    bookmark: bool,
    folder: bool,
}

struct Place {
    button: gtk::Button,
    title: String,
    target: Target,
    icon: Canvas,
    overlay: gtk::Overlay,
}

impl Place {
    fn new(title: &str, icon: &str, target: Target) -> Rc<Self> {
        let color = target.file.as_ref().filter(|_| target.folder).map(|file| {
            art::color_of(&art::folder_color(file).unwrap_or_else(|| art::role_color(icon).into()))
        });
        let icon = rail_icon(icon, color);
        let overlay = gtk::Overlay::builder().child(&icon).build();
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).build();
        content.append(&overlay);
        content.append(&gtk::Label::builder().label(title).ellipsize(pango::EllipsizeMode::End).max_width_chars(1)
            .hexpand(true).build());
        let tip = target.file.as_ref().map_or(title.into(), |f| format!("{title}\n{}", f.parse_name()));
        let button = gtk::Button::builder().child(&content).css_classes(["flat", "place"]).tooltip_text(tip).build();
        Rc::new(Self { button, title: title.into(), target, icon, overlay })
    }

    fn at(title: &str, icon: &str, file: gio::File) -> Rc<Self> {
        Self::new(title, icon, Target { file: Some(file), ..Default::default() })
    }
}

fn symbolic(icon: gio::Icon) -> String {
    let names = icon.downcast::<gio::ThemedIcon>().map(|i| i.names()).unwrap_or_default();
    names.iter().find(|n| n.ends_with("-symbolic")).map_or("drive-harddisk-symbolic".into(), |n| n.to_string())
}

pub struct Sidebar {
    pub widget: adw::Bin,
    rail: gtk::Box,
    places: RefCell<Vec<Rc<Place>>>,
    badge: gtk::Label,
    popover: gtk::PopoverMenu,
    /// Eintrag, dessen Kontextmenü offen ist
    chosen: RefCell<Option<Rc<Place>>>,
}

impl Sidebar {
    pub fn new(main_menu: &gio::Menu) -> Rc<Self> {
        let rail = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["rail"]).build();
        let popover = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        let menu = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(main_menu).primary(true)
            .tooltip_text("Hauptmenü").direction(gtk::ArrowType::Right).halign(gtk::Align::Center)
            .css_classes(["flat", "circular"]).margin_top(6).margin_bottom(10).build();
        let scroller = gtk::ScrolledWindow::builder().child(&rail).hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External).build();
        let view = adw::ToolbarView::builder().content(&scroller).build();
        let controls = gtk::WindowControls::builder().side(gtk::PackType::Start).height_request(8).build();
        view.add_top_bar(&gtk::WindowHandle::builder().child(&controls).build());
        view.add_bottom_bar(&menu);
        let widget = adw::Bin::builder().child(&view).build();
        popover.set_parent(&widget);
        let badge = gtk::Label::builder().css_classes(["due-count", "numeric"]).halign(gtk::Align::End)
            .valign(gtk::Align::Start).tooltip_text("Heute zur Wiedervorlage").visible(false).build();

        let this = Rc::new(Self {
            widget, rail, places: RefCell::default(), badge, popover, chosen: RefCell::default(),
        });
        let actions = gio::SimpleActionGroup::new();
        for name in ["open", "open-tab", "open-window", "rename", "remove", "unmount", "properties"] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(#[weak] this, move |_, _| this.on_action(name)));
            actions.add_action(&action);
        }
        this.widget.insert_action_group("place", Some(&actions));
        this.rebuild();
        this
    }

    fn window(&self) -> Option<Rc<Window>> {
        app().window_of(&self.widget)
    }

    pub fn close(&self) {
        self.popover.unparent();
    }

    pub fn redraw(&self) {
        self.places.borrow().iter().for_each(|p| p.icon.queue_draw());
    }

    // ---- Inhalt

    pub fn rebuild(self: &Rc<Self>) {
        self.places.borrow_mut().clear();
        while let Some(child) = self.rail.first_child() {
            self.rail.remove(&child);
        }
        let overview = Place::at("Übersicht", "view-grid-symbolic", start_page());
        if self.badge.parent().is_some() {
            self.badge.unparent();
        }
        overview.overlay.add_overlay(&self.badge);
        self.add_section(vec![
            overview,
            Place::at("Zuletzt", "document-open-recent-symbolic", gio::File::for_uri("recent:///")),
            Place::at("Persönlich", "user-home-symbolic", home()),
            Place::at("Papierkorb", "user-trash-symbolic", trash()),
        ]);

        let folder = |file: gio::File, bookmark| Target { file: Some(file), bookmark, folder: true, ..Default::default() };
        let mut known: HashSet<_> = self.places.borrow().iter().flat_map(|p| &p.target.file).map(|f| f.uri()).collect();
        let mut folders = vec![];
        for (dir, title, icon) in XDG {
            let Some(path) = xdg_path(dir).filter(|p| p.is_dir()) else { continue };
            let file = gio::File::for_path(path);
            known.insert(file.uri());
            folders.push(Place::new(title, icon, folder(file, false)));
        }
        for (uri, name) in app().bookmarks.load() {
            if known.contains(uri.as_str()) {
                continue;
            }
            let file = gio::File::for_uri(&uri);
            let icon = if file.is_native() { "folder-symbolic" } else { "folder-remote-symbolic" };
            let title = if name.is_empty() { location_name(&file) } else { name };
            folders.push(Place::new(&title, icon, folder(file, true)));
        }
        self.add_section(folders);

        let mut devices = vec![Place::at("System", "drive-harddisk-system-symbolic", gio::File::for_path("/"))];
        for mount in volumes().mounts().into_iter().filter(|m| !m.is_shadowed()) {
            let target = Target { file: Some(mount.root()), mount: Some(mount.clone()), ..Default::default() };
            let place = Place::new(&mount.name(), &symbolic(mount.symbolic_icon()), target);
            if mount.can_eject() || mount.can_unmount() {
                let button = gtk::Button::builder().icon_name("media-eject-symbolic").tooltip_text("Auswerfen")
                    .valign(gtk::Align::End).halign(gtk::Align::End).css_classes(["circular", "eject"]).build();
                button.connect_clicked(glib::clone!(#[weak(rename_to = this)] self, move |_| this.unmount(&mount)));
                place.overlay.add_overlay(&button);
            }
            devices.push(place);
        }
        for volume in volumes().volumes().into_iter().filter(|v| v.get_mount().is_none() && v.can_mount()) {
            let icon = symbolic(volume.symbolic_icon());
            devices.push(Place::new(&volume.name(), &icon, Target { volume: Some(volume.clone()), ..Default::default() }));
        }
        self.add_section(devices);
        self.add_section(vec![
            Place::at("Netzwerk", "network-workgroup-symbolic", gio::File::for_uri("network:///")),
            Place::new("Verbinden", "network-server-symbolic", Target::default()),
        ]);
        self.update_due();
        self.sync();
    }

    fn add_section(self: &Rc<Self>, places: Vec<Rc<Place>>) {
        if self.rail.first_child().is_some() && !places.is_empty() {
            self.rail.append(&gtk::Separator::builder().css_classes(["rail-line"]).build());
        }
        for place in places {
            place.button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)] self, #[weak] place, move |_| this.open(&place)));
            let click = gtk::GestureClick::builder().button(0).build();
            click.connect_pressed(glib::clone!(
                #[weak(rename_to = this)] self, #[weak] place,
                move |gesture, _, x, y| this.on_pressed(gesture, x, y, &place)));
            place.button.add_controller(click);
            if let Some(file) = &place.target.file {
                app().add_drop_target(&place.button, file);
            }
            self.rail.append(&place.button);
            self.places.borrow_mut().push(place);
        }
    }

    pub fn update_due(&self) {
        let count = app().due_count();
        self.badge.set_text(&count.to_string());
        self.badge.set_visible(count > 0);
    }

    /// Hebt den Eintrag hervor, der zum offenen Ordner gehört.
    pub fn sync(&self) {
        let here = self.window().and_then(|w| w.browser()).map(|b| b.here());
        for place in self.places.borrow().iter() {
            let current = matches!((&here, &place.target.file), (Some(here), Some(file)) if file.equal(here));
            set_class(&place.button, "here", current);
        }
    }

    // ---- Bedienung

    fn open(&self, place: &Place) {
        let Some(window) = self.window() else { return };
        if let Some(volume) = &place.target.volume {
            let done = glib::clone!(#[strong] volume, #[weak] window, move |result| match result {
                Err(e) => window.report(&e),
                Ok(()) => if let Some(mount) = volume.get_mount() { window.go(&mount.root()) },
            });
            let operation = gtk::MountOperation::new(Some(&window.widget));
            volume.mount(gio::MountMountFlags::NONE, Some(&operation), gio::Cancellable::NONE, done);
        } else if let Some(file) = &place.target.file {
            window.go(file);
            window.close_overlay_sidebar();
        } else {
            window.connect_server();
        }
    }

    fn unmount(&self, mount: &gio::Mount) {
        let Some(window) = self.window() else { return };
        let (name, root) = (mount.name(), mount.root());
        // Offene Tabs vorher vom Laufwerk nehmen, sonst gilt es als „in Benutzung“
        for browser in app().browsers() {
            if browser.here().equal(&root) || browser.here().has_prefix(&root) {
                browser.navigate(&home(), false, vec![]);
            }
        }
        let operation = gtk::MountOperation::new(Some(&window.widget));
        let done = move |result: Result<(), glib::Error>| match result {
            Ok(()) => window.toast(&format!("„{name}“ kann jetzt entfernt werden"), false),
            Err(e) => window.report(&e),
        };
        let (flags, stop) = (gio::MountUnmountFlags::NONE, gio::Cancellable::NONE);
        if mount.can_eject() {
            mount.eject_with_operation(flags, Some(&operation), stop, done);
        } else {
            mount.unmount_with_operation(flags, Some(&operation), stop, done);
        }
    }

    fn on_pressed(&self, gesture: &gtk::GestureClick, x: f64, y: f64, place: &Rc<Place>) {
        let known = place.target.file.is_some() || place.target.volume.is_some();
        match (gesture.current_button(), &place.target.file) {
            (gdk::BUTTON_MIDDLE, Some(file)) => {
                if let Some(window) = self.window() {
                    window.add_tab(file, false);
                }
            }
            (gdk::BUTTON_SECONDARY, _) if known => {
                self.chosen.replace(Some(place.clone()));
                self.popover.set_menu_model(Some(&place_menu(place)));
                let point = place.button.compute_point(&self.widget, &graphene::Point::new(x as f32, y as f32))
                    .unwrap_or_default();
                let area = gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1);
                self.popover.set_pointing_to(Some(&area));
                self.popover.popup();
            }
            _ => {}
        }
    }

    fn on_action(&self, name: &str) {
        let (Some(window), Some(place)) = (self.window(), self.chosen.borrow().clone()) else { return };
        if let ("unmount", Some(mount)) = (name, &place.target.mount) {
            return self.unmount(mount);
        }
        let Some(file) = place.target.file.clone().filter(|_| name != "open") else { return self.open(&place) };
        match name {
            "open-tab" => window.add_tab(&file, true),
            "open-window" => app().new_window(&[file]),
            "remove" => app().bookmarks.remove(&file.uri()),
            "rename" => {
                let question = Question {
                    heading: "Lesezeichen umbenennen", value: &place.title, label: "Umbenennen", ..Default::default()
                };
                ask_text(&window, question, not_empty,
                    move |text| if let Some(text) = text { app().bookmarks.rename(&file.uri(), &text) });
            }
            _ => window.show_properties_of(&file),
        }
    }
}

fn place_menu(place: &Place) -> gio::Menu {
    let target = &place.target;
    let section = |entries: &[(bool, &str, &str)]| {
        let section = gio::Menu::new();
        entries.iter().filter(|e| e.0).for_each(|(_, label, action)| section.append(Some(label), Some(action)));
        section
    };
    let file = target.file.as_ref();
    let menu = gio::Menu::new();
    menu.append_section(None, &section(&[
        (true, "Öffnen", "place.open"),
        (file.is_some(), "In neuem Tab öffnen", "place.open-tab"),
        (file.is_some(), "In neuem Fenster öffnen", "place.open-window"),
    ]));
    menu.append_section(None, &section(&[
        (target.bookmark, "Umbenennen …", "place.rename"),
        (target.bookmark, "Lesezeichen entfernen", "place.remove"),
        (file.is_some_and(|f| f.has_uri_scheme("trash")), "Papierkorb leeren …", "win.empty-trash"),
        (target.mount.is_some(), "Auswerfen", "place.unmount"),
    ]));
    menu.append_section(None, &section(&[
        (file.is_some_and(|f| special(f).is_none()), "Eigenschaften", "place.properties"),
    ]));
    menu
}

// ---- Laufende Vorgänge

struct Card {
    job: Rc<Running>,
    widget: gtk::Box,
    bar: gtk::ProgressBar,
    label: gtk::Label,
}

impl Card {
    fn new(job: &Rc<Running>) -> Self {
        let top = gtk::Box::builder().spacing(6).build();
        top.append(&gtk::Label::builder().label(&job.title).xalign(0.0).hexpand(true)
            .ellipsize(pango::EllipsizeMode::End).css_classes(["heading"]).build());
        let cancel = gtk::Button::builder().icon_name("process-stop-symbolic").tooltip_text("Abbrechen")
            .css_classes(["flat", "circular"]).build();
        let progress = job.progress.clone();
        cancel.connect_clicked(move |_| progress.cancellable.cancel());
        top.append(&cancel);
        let bar = gtk::ProgressBar::new();
        let label = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::Middle)
            .css_classes(["caption", "dim-label", "numeric"]).build();
        let widget = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["job-card"])
            .build();
        widget.append(&top);
        widget.append(&bar);
        widget.append(&label);
        Self { job: job.clone(), widget, bar, label }
    }

    fn update(&self) {
        let progress = &self.job.progress;
        let total = progress.total.load(Relaxed);
        let done = progress.done.load(Relaxed).min(total);
        if total > 0 {
            self.bar.set_fraction(done as f64 / total as f64);
            self.label.set_text(&format!("{} von {}", fmt_size(done), fmt_size(total)));
        } else {
            self.bar.pulse();
            self.label.set_text(&progress.detail.lock().unwrap());
        }
    }
}

/// Schwebende Karten laufender Vorgänge.
pub struct Jobs {
    pub widget: gtk::Revealer,
    list: gtk::Box,
    cards: RefCell<Vec<Card>>,
}

impl Jobs {
    pub fn new() -> Self {
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["jobs"]).build();
        let widget = gtk::Revealer::builder().child(&list).transition_type(gtk::RevealerTransitionType::SlideUp)
            .visible(false).halign(gtk::Align::End).valign(gtk::Align::End).build();
        Self { widget, list, cards: RefCell::default() }
    }

    pub fn update(&self, jobs: &[Rc<Running>]) {
        let mut cards = self.cards.borrow_mut();
        cards.retain(|card| {
            let keep = jobs.iter().any(|j| Rc::ptr_eq(j, &card.job));
            if !keep {
                self.list.remove(&card.widget);
            }
            keep
        });
        for job in jobs {
            if !cards.iter().any(|card| Rc::ptr_eq(&card.job, job)) {
                let card = Card::new(job);
                self.list.append(&card.widget);
                cards.push(card);
            }
        }
        cards.iter().for_each(Card::update);
        self.widget.set_visible(!cards.is_empty());
        self.widget.set_reveal_child(!cards.is_empty());
    }
}
