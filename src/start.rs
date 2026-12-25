//! Startseite „Übersicht“: Fälliges, Ordner, zuletzt benutzte Dateien, Speicherplatz.

use crate::app::app;
use crate::browser::Browser;
use crate::marks::{Day, Key, day_label, today};
use crate::ops::name_of;
use crate::thumbs::Thumb;
use crate::util::*;
use gtk::{glib, pango, prelude::*};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

const RECENT_COUNT: usize = 10;
const CARD_SIZE: i32 = 104;

pub struct Start {
    pub widget: gtk::ScrolledWindow,
    due: gtk::FlowBox,
    folders: gtk::FlowBox,
    expiring: gtk::FlowBox,
    recent: gtk::FlowBox,
    drives: gtk::FlowBox,
    browser: RefCell<Weak<Browser>>,
}

struct Content {
    due: Vec<(gio::FileInfo, Day)>,
    folders: Vec<(gio::FileInfo, String)>,
    expiring: Vec<(gio::FileInfo, Day)>,
    recent: Vec<gio::FileInfo>,
    drives: Vec<(gio::File, String, u64, u64)>,
}

/// Kachel mit Bild, Name und einer Zeile Eckdaten; liefert auch die Namenszeile.
fn card(info: &gio::FileInfo, title: &str, caption: &str, action: impl Fn() + 'static) -> (gtk::Button, gtk::Label) {
    let caption = gtk::Label::builder().label(caption).xalign(0.0).ellipsize(pango::EllipsizeMode::End)
        .css_classes(["caption", "dim-label", "numeric"]).build();
    let thumb = Thumb::tile(CARD_SIZE, glib::clone!(#[weak] caption, move |n| caption.set_text(&fmt_count(n))));
    thumb.set_info(info);
    let name = gtk::Label::builder().label(title).xalign(0.0).ellipsize(pango::EllipsizeMode::Middle)
        .max_width_chars(1).hexpand(true).margin_top(8).css_classes(["card-title"]).build();
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    content.append(&thumb.canvas);
    content.append(&name);
    content.append(&caption);
    let button = gtk::Button::builder().child(&content).css_classes(["flat", "card-button"])
        .valign(gtk::Align::Start).tooltip_text(real_file(info).parse_name()).build();
    button.connect_clicked(move |_| action());
    (button, name)
}

fn fill(flow: &gtk::FlowBox, widgets: impl IntoIterator<Item = gtk::Widget>) {
    flow.remove_all();
    for widget in widgets {
        flow.append(&widget);
        widget.parent().unwrap().set_focusable(false); // die Kachel selbst nimmt den Fokus
    }
    flow.parent().unwrap().set_visible(flow.first_child().is_some());
}

impl Start {
    pub fn new() -> Rc<Self> {
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["overview"]).build();
        let section = |title: &str| {
            let area = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(9).margin_bottom(27)
                .visible(false).build();
            area.append(&gtk::Label::builder().label(title).xalign(0.0).css_classes(["title-3"]).margin_start(9).build());
            let flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true)
                .max_children_per_line(12).column_spacing(3).row_spacing(3).build();
            area.append(&flow);
            content.append(&area);
            flow
        };
        let (due, folders, expiring) = (section("Wiedervorlage"), section("Ordner"), section("Läuft bald ab"));
        let (recent, drives) = (section("Zuletzt benutzt"), section("Speicher"));
        let clamp = adw::Clamp::builder().child(&content).maximum_size(1240).tightening_threshold(900).build();
        let widget = gtk::ScrolledWindow::builder().child(&clamp).hscrollbar_policy(gtk::PolicyType::Never).build();
        Rc::new(Self { widget, due, folders, expiring, recent, drives, browser: RefCell::default() })
    }

    pub fn set_browser(&self, browser: &Rc<Browser>) {
        self.browser.replace(Rc::downgrade(browser));
    }

    pub fn refresh(self: &Rc<Self>) {
        let (bookmarks, today) = (app().bookmarks.load(), today());
        let (due, expiring) = {
            let app = app();
            let marks = app.marks.borrow();
            (marks.upcoming(Key::Due, 7, &today), marks.upcoming(Key::Expire, 3, &today))
        };
        // Laufwerksliste nur im Hauptthread lesen
        let mut roots = vec![(home(), "Persönlicher Ordner".to_string())];
        roots.extend(volumes().mounts().iter().filter(|m| !m.is_shadowed()).map(|m| (m.root(), m.name().into())));
        background(move || load(bookmarks, due, expiring, roots), glib::clone!(
            #[weak(rename_to = this)] self, move |content| this.show(content)));
    }

    fn show(self: &Rc<Self>, content: Content) {
        let go = |file: gio::File| {
            let browser = self.browser.borrow().clone();
            move || if let Some(browser) = browser.upgrade() { browser.go(&file) }
        };
        fill(&self.due, content.due.iter().map(|(info, day)| self.reminder(info, day, Key::Due, "Erledigt")));
        fill(&self.expiring,
            content.expiring.iter().map(|(info, day)| self.reminder(info, day, Key::Expire, "Doch behalten")));
        fill(&self.folders, content.folders.iter().map(|(info, title)| {
            let file = real_file(info);
            let (card, _) = card(info, title, "Ordner", go(file.clone()));
            app().add_drop_target(&card, &file);
            card.upcast()
        }));
        fill(&self.recent, content.recent.iter().map(|info| {
            card(info, &info.display_name(), &fmt_date(mtime(info)), self.open(info)).0.upcast()
        }));
        fill(&self.drives, content.drives.iter().map(|(file, name, size, free)| {
            let area = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).width_request(230).build();
            area.append(&gtk::Label::builder().label(name).xalign(0.0).ellipsize(pango::EllipsizeMode::End)
                .css_classes(["heading"]).build());
            area.append(&space_bar(*size, *free));
            area.append(&gtk::Label::builder().label(format!("{} frei von {}", fmt_size(*free), fmt_size(*size)))
                .xalign(0.0).css_classes(["caption", "dim-label", "numeric"]).build());
            let button = gtk::Button::builder().child(&area).css_classes(["flat", "drive"])
                .valign(gtk::Align::Start).build();
            let go = go(file.clone());
            button.connect_clicked(move |_| go());
            button.upcast()
        }));
    }

    fn open(&self, info: &gio::FileInfo) -> impl Fn() + use<> {
        let (browser, info) = (self.browser.borrow().clone(), info.clone());
        move || if let Some(window) = browser.upgrade().and_then(|b| b.window()) {
            window.open_infos(std::slice::from_ref(&info));
        }
    }

    /// Kachel mit Knopf, der den Termin entfernt.
    fn reminder(&self, info: &gio::FileInfo, day: &Day, key: Key, label: &str) -> gtk::Widget {
        let path = real_file(info).path().unwrap();
        let (card, name) = card(info, &info.display_name(), &day_label(day, &today()), self.open(info));
        name.set_margin_end(36); // Platz für den Knopf
        let button = gtk::Button::builder().icon_name("object-select-symbolic").tooltip_text(label)
            .halign(gtk::Align::End).valign(gtk::Align::End).margin_end(9).margin_bottom(9)
            .css_classes(["circular", "done"]).build();
        button.connect_clicked(move |_| {
            app().change_marks(|marks| marks.set_day(std::slice::from_ref(&path), key, None));
        });
        let overlay = gtk::Overlay::builder().child(&card).build();
        overlay.add_overlay(&button);
        overlay.upcast()
    }
}

/// Füllstand eines Laufwerks.
pub fn space_bar(size: u64, free: u64) -> gtk::LevelBar {
    gtk::LevelBar::builder().value(1.0 - free as f64 / size as f64).css_classes(["space"]).build()
}

fn load(
    bookmarks: Vec<(String, String)>, due: Vec<(PathBuf, Day)>, expiring: Vec<(PathBuf, Day)>,
    roots: Vec<(gio::File, String)>,
) -> Content {
    let own = XDG.iter().filter_map(|(dir, title, _)| Some((gio::File::for_path(xdg_path(*dir)?), title.to_string())));
    let marked = bookmarks.iter().filter(|(uri, _)| uri.starts_with("file://"))
        .map(|(uri, name)| (gio::File::for_uri(uri), name.clone()));
    let mut seen = HashSet::new();
    let folders = own.chain(marked).filter_map(|(file, title)| {
        if !file.path()?.is_dir() || !seen.insert(file.uri()) {
            return None;
        }
        Some((query(&file).ok()?, if title.is_empty() { name_of(&file) } else { title }))
    }).collect();

    let root = gio::File::for_uri("recent:///");
    // Fehler heißt: Verlauf abgeschaltet
    let mut recent: Vec<_> = root.enumerate_children(ATTRIBUTES, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE)
        .into_iter().flatten().flatten()
        .inspect(|info| set_info_file(info, &root.child(info.name()))).collect();
    recent.sort_by_key(|info| std::cmp::Reverse(mtime(info)));
    recent.truncate(RECENT_COUNT);

    let mut seen = HashSet::new();
    let drives = roots.into_iter().filter_map(|(file, name)| {
        let (size, free) = space(&file)?;
        seen.insert((size, free)).then_some((file, name, size, free))
    }).collect();

    let with_info = |entries: Vec<(PathBuf, Day)>| {
        entries.into_iter().filter_map(|(path, day)| Some((query(&gio::File::for_path(path)).ok()?, day))).collect()
    };
    Content { due: with_info(due), folders, expiring: with_info(expiring), recent, drives }
}
