//! Rechte Seitenleiste mit Vorschaubild und Eckdaten zur Auswahl oder zum offenen Ordner.

use crate::app::app;
use crate::browser::Browser;
use crate::marks::{Key, day_label, full_date, today};
use crate::thumbs::Thumb;
use crate::util::*;
use adw::prelude::*;
use gtk::{gdk_pixbuf, glib, pango};
use std::cell::RefCell;
use std::rc::Rc;

pub struct Details {
    pub widget: adw::Bin,
    content: gtk::Box,
    thumb: Thumb,
    title: gtk::Label,
    subtitle: gtk::Label,
    facts: adw::Bin,
    shown: RefCell<Option<gio::FileInfo>>,
}

type Rows = Vec<(&'static str, String)>;

/// Zeile „Titel, darunter Wert“, deren Wert sich markieren lässt.
pub fn fact(title: &str, value: &str) -> adw::ActionRow {
    adw::ActionRow::builder().title(title).subtitle(escape(value)).subtitle_selectable(true)
        .css_classes(["property"]).build()
}

impl Details {
    pub fn new() -> Rc<Self> {
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(24)
            .margin_bottom(18).margin_start(18).margin_end(18).build();
        let thumb = Thumb::new(208);
        let title = gtk::Label::builder().css_classes(["title-3"]).wrap(true).wrap_mode(pango::WrapMode::WordChar)
            .justify(gtk::Justification::Center).margin_top(12).build();
        let subtitle = gtk::Label::builder().css_classes(["dim-label", "numeric"]).wrap(true)
            .justify(gtk::Justification::Center).build();
        let facts = adw::Bin::builder().margin_top(18).build();
        content.append(&thumb.canvas);
        content.append(&title);
        content.append(&subtitle);
        content.append(&facts);
        let scroller = gtk::ScrolledWindow::builder().child(&content).hscrollbar_policy(gtk::PolicyType::Never).build();
        let widget = adw::Bin::builder().child(&scroller).build();
        Rc::new(Self { widget, content, thumb, title, subtitle, facts, shown: RefCell::default() })
    }

    pub fn update(self: &Rc<Self>, browser: &Browser) {
        let selected = browser.selected();
        let own = selected.is_empty();
        let infos = if own { browser.location_info.borrow().iter().cloned().collect() } else { selected };
        self.content.set_visible(!infos.is_empty());
        if infos.is_empty() || !self.widget.is_mapped() {
            return;
        }
        let info = &infos[0];
        self.shown.replace(Some(info.clone()));
        self.thumb.set_info(info);
        let mut rows: Rows = vec![];
        if infos.len() > 1 {
            self.title.set_text(&format!("{} Elemente ausgewählt", infos.len()));
            let folders = infos.iter().filter(|i| is_dir(i)).count();
            let files = infos.len() - folders;
            let parts = [(folders, count_of(folders, "Ordner", "Ordner")), (files, count_of(files, "Datei", "Dateien"))];
            let parts: Vec<_> = parts.into_iter().filter(|(n, _)| *n > 0).map(|(_, text)| text).collect();
            self.subtitle.set_text(&parts.join(", "));
            let size = infos.iter().filter(|i| !is_dir(i)).map(info_size).sum();
            rows.push(("Größe der Dateien", fmt_size(size)));
        } else {
            self.title.set_text(&if own { browser.title() } else { info.display_name().into() });
            self.subtitle.set_text(&if own {
                fmt_count(browser.filtered.n_items() as usize)
            } else if is_dir(info) {
                "Ordner".into()
            } else {
                format!("{}  ·  {}", type_label(info), fmt_size(info_size(info)))
            });
            let file = real_file(info);
            if let Some(entry) = app().marks.borrow().get(file.path().as_deref()) {
                rows.extend(entry.note.clone().map(|note| ("Notiz", note)));
                for (label, key) in [("Wiedervorlage", Key::Due), ("Haltbar bis", Key::Expire)] {
                    rows.extend(entry.day(key)
                        .map(|day| (label, format!("{} ({})", full_date(&day), day_label(&day, &today())))));
                }
            }
            if let Some(parent) = file.parent() {
                rows.push(("Ort", fmt_folder(Some(parent))));
            }
            for (label, key) in [("Geändert", "time::modified"), ("Erstellt", "time::created")] {
                let stamp = info.attribute_uint64(key);
                if stamp > 0 {
                    rows.push((label, fmt_date(stamp as i64)));
                }
            }
        }
        self.show(&rows);
        if let [info] = &infos[..] {
            self.add_dimensions(info.clone(), rows);
        }
    }

    fn show(&self, rows: &Rows) {
        let group = adw::PreferencesGroup::new();
        rows.iter().for_each(|(title, value)| group.add(&fact(title, value)));
        self.facts.set_child(Some(&group));
    }

    fn add_dimensions(self: &Rc<Self>, info: gio::FileInfo, mut rows: Rows) {
        let Some(path) = real_file(&info).path().filter(|_| content_type(&info).starts_with("image/")) else { return };
        background(move || gdk_pixbuf::Pixbuf::file_info(path), glib::clone!(
            #[weak(rename_to = this)] self, move |found: Option<(gdk_pixbuf::PixbufFormat, i32, i32)>| {
                if let Some((_, width, height)) = found.filter(|_| this.shown.borrow().as_ref() == Some(&info)) {
                    rows.insert(0, ("Abmessungen", format!("{width} × {height} Pixel")));
                    this.show(&rows);
                }
            }));
    }
}
