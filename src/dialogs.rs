//! Dialoge: Namen, Konflikte, Stapelumbenennung, Archiv, Öffnen mit, Eigenschaften, Einstellungen.

use crate::app::app;
use crate::details::fact;
use crate::marks::{Day, plus, today};
use crate::ops::{Answer, Conflict, Sendable, file_type, name_of, template_names, tree_size};
use crate::start::space_bar;
use crate::thumbs::Thumb;
use crate::util::*;
use crate::window::Window;
use adw::prelude::*;
use gtk::{glib, pango};
use std::cell::RefCell;
use std::collections::HashSet;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

const NONE: Option<&gio::Cancellable> = None;
use adw::ResponseAppearance::{Destructive, Suggested};

/// Rückfrage mit „Abbrechen“ und einem bestätigenden Knopf.
fn question(heading: &str, body: &str, label: &str, appearance: adw::ResponseAppearance) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::builder().heading(heading).body(body).close_response("cancel").build();
    dialog.add_responses(&[("cancel", "Abbrechen"), ("ok", label)]);
    dialog.set_response_appearance("ok", appearance);
    dialog.set_default_response(Some(if appearance == Destructive { "cancel" } else { "ok" }));
    dialog
}

pub fn confirm(parent: &Window, heading: &str, body: &str, label: &str, action: impl FnOnce() + 'static) {
    question(heading, body, label, Destructive).choose(Some(&parent.widget), NONE, move |response| {
        if response == "ok" {
            action();
        }
    });
}

/// Warum `name` in `folder` nicht geht; leerer Text heißt „noch nichts eingegeben“, None „passt“.
pub fn name_problem(folder: &gio::File, name: &str, current: Option<&str>) -> Option<String> {
    let problem = match name {
        _ if name.trim().is_empty() => "",
        "." | ".." => "Dieser Name ist vom System reserviert.",
        _ if name.contains('/') => "Der Name darf keinen Schrägstrich enthalten.",
        _ if name.len() > 255 => "Der Name ist zu lang.",
        _ if Some(name) == current => return None,
        _ => match file_type(&folder.child(name)) {
            Ok(None) => return None,
            Ok(Some(_)) => "Diesen Namen gibt es hier schon.",
            Err(e) => return Some(e.message().into()),
        },
    };
    Some(problem.into())
}

pub fn not_empty(text: &str) -> Option<String> {
    text.trim().is_empty().then(String::new)
}

#[derive(Default)]
pub struct Question<'a> {
    pub heading: &'a str,
    pub body: &'a str,
    pub value: &'a str,
    pub label: &'a str,
    pub password: bool,
    /// So viele Zeichen sind anfangs markiert, sonst alles
    pub select: Option<i32>,
}

/// Fragt nach einem Text; `done` bekommt None nach Abbrechen.
pub fn ask_text(
    parent: &Window, q: Question, problem: impl Fn(&str) -> Option<String> + 'static,
    done: impl FnOnce(Option<String>) + 'static,
) {
    let dialog = question(q.heading, q.body, q.label, Suggested);
    let entry: gtk::Editable = if q.password {
        gtk::PasswordEntry::builder().show_peek_icon(true).activates_default(true).build().upcast()
    } else {
        gtk::Entry::builder().text(q.value).activates_default(true).build().upcast()
    };
    entry.update_property(&[gtk::accessible::Property::Label(q.heading)]);
    let hint = gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["caption", "error"]).visible(false).build();
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    content.append(&entry);
    content.append(&hint);
    dialog.set_extra_child(Some(&content));

    let check = glib::clone!(#[weak] dialog, #[weak] hint, move |entry: &gtk::Editable| {
        let message = problem(&entry.text());
        dialog.set_response_enabled("ok", message.is_none());
        let message = message.unwrap_or_default();
        hint.set_text(&message);
        hint.set_visible(!message.is_empty());
    });
    check(&entry);
    entry.connect_changed(check);
    dialog.set_focus(Some(&entry));
    if let (Some(select), Some(text)) = (q.select, entry.delegate()) {
        // Der Dialog markiert beim Fokussieren alles; danach nur den Namen ohne Endung
        let handler = Rc::new(RefCell::new(None));
        let slot = handler.clone();
        let id = text.connect_has_focus_notify(move |text| {
            let (text, slot) = (text.clone(), slot.clone());
            glib::idle_add_local_once(move || if let Some(id) = slot.take() {
                text.disconnect(id);
                text.select_region(0, select);
            });
        });
        handler.replace(Some(id));
    }
    dialog.choose(Some(&parent.widget), NONE, move |response| {
        done((response == "ok").then(|| entry.text().into()));
    });
}

/// Haftnotiz schreiben; leerer Text heißt abreißen.
pub fn ask_note(parent: &Window, title: &str, text: &str, done: impl FnOnce(&str) + 'static) {
    let dialog = adw::AlertDialog::builder().heading(title).close_response("cancel").build();
    dialog.add_response("cancel", "Abbrechen");
    if !text.is_empty() {
        dialog.add_response("remove", "Abreißen");
        dialog.set_response_appearance("remove", Destructive);
    }
    dialog.add_response("ok", "Ankleben");
    dialog.set_response_appearance("ok", Suggested);
    let view = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).left_margin(14).right_margin(14)
        .top_margin(16).bottom_margin(14).css_classes(["note"]).accepts_tab(false).build();
    view.buffer().set_text(text);
    let paper = gtk::ScrolledWindow::builder().child(&view).width_request(280).height_request(170)
        .halign(gtk::Align::Center).css_classes(["note-paper"]).build();
    dialog.set_extra_child(Some(&paper));
    dialog.set_focus(Some(&view));
    dialog.choose(Some(&parent.widget), NONE, move |response| {
        let buffer = view.buffer();
        match response.as_str() {
            "ok" => done(buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim()),
            "remove" => done(""),
            _ => {}
        }
    });
}

pub fn ask_day(parent: &Window, heading: &str, body: &str, done: impl FnOnce(Day) + 'static) {
    fn chosen(calendar: &gtk::Calendar) -> Day {
        let (year, month, day) = calendar.date().ymd();
        crate::marks::day(year, month, day).unwrap()
    }
    let dialog = question(heading, body, "Festlegen", Suggested);
    let calendar = gtk::Calendar::builder().halign(gtk::Align::Center).build();
    if let Ok(tomorrow) = glib::DateTime::now_local().and_then(|d| d.add_days(1)) {
        calendar.select_day(&tomorrow);
    }
    for property in ["day", "month", "year"] {
        calendar.connect_notify_local(Some(property), glib::clone!(#[weak] dialog, move |calendar, _| {
            dialog.set_response_enabled("ok", chosen(calendar) >= plus(&today(), 1));
        }));
    }
    dialog.set_extra_child(Some(&calendar));
    dialog.choose(Some(&parent.widget), NONE, move |response| if response == "ok" {
        done(chosen(&calendar));
    });
}

/// Aus einem Arbeits-Thread: öffnet show(antwort) im Hauptthread und wartet auf antwort(x).
/// None, wenn der Dialog ohne Antwort verschwindet oder der Vorgang abgebrochen wird.
pub fn ask_in_main<T: Send + 'static>(
    stop: &gio::Cancellable, show: impl FnOnce(Box<dyn FnOnce(T)>) + 'static,
) -> Option<T> {
    let (send, receive) = channel();
    let show = Sendable(show);
    glib::idle_add_once(move || show.take()(Box::new(move |value| {
        let _ = send.send(value);
    })));
    loop {
        match receive.recv_timeout(Duration::from_millis(100)) {
            Err(RecvTimeoutError::Timeout) if !stop.is_cancelled() => {}
            answer => return answer.ok(),
        }
    }
}

pub fn show_conflict(parent: &Window, conflict: &Conflict, answer: Box<dyn FnOnce((Answer, bool))>) {
    let Conflict { src, dst, merge, replaceable } = conflict;
    let name = name_of(dst);
    let (heading, body) = if *merge {
        (format!("Ordner „{name}“ zusammenführen?"),
            "Am Ziel gibt es schon einen Ordner mit diesem Namen. Beim Zusammenführen wird bei jeder doppelten \
             Datei nachgefragt.")
    } else if *replaceable {
        (format!("„{name}“ ersetzen?"), "Am Ziel gibt es schon eine Datei mit diesem Namen.")
    } else {
        (format!("„{name}“ gibt es schon"), "Datei und Ordner können sich nicht gegenseitig ersetzen.")
    };
    let dialog = adw::AlertDialog::builder().heading(heading).body(body).close_response("cancel")
        .default_response("skip").prefer_wide_layout(true).build();
    let group = adw::PreferencesGroup::new();
    for (title, file) in [("Vorhanden", dst), ("Neu", src)] {
        let Ok(info) = query(file) else { continue };
        let mut facts = fmt_date_full(info.attribute_uint64("time::modified") as i64);
        if !is_dir(&info) {
            facts = format!("{}  ·  {facts}", fmt_size(info_size(&info)));
        }
        let place = fmt_folder(file.parent());
        let row = adw::ActionRow::builder().title(title).subtitle(format!("{}\n{facts}", escape(&place))).build();
        let thumb = Thumb::new(48);
        thumb.set_info(&info);
        row.add_prefix(&thumb.canvas);
        group.add(&row);
    }
    let for_all = gtk::CheckButton::with_label("Für alle weiteren Konflikte dieser Art");
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    content.append(&group);
    content.append(&for_all);
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[("cancel", "Abbrechen"), ("skip", "Überspringen"), ("rename", "Beide behalten")]);
    if *replaceable {
        dialog.add_response("replace", if *merge { "Zusammenführen" } else { "Ersetzen" });
        dialog.set_response_appearance("replace", if *merge { Suggested } else { Destructive });
    }
    dialog.choose(Some(&parent.widget), NONE, move |response| {
        let choice = match response.as_str() {
            "skip" => Answer::Skip,
            "rename" => Answer::Rename,
            "replace" => Answer::Replace,
            _ => Answer::Cancel,
        };
        answer((choice, for_all.is_active()));
    });
}

pub fn show_errors(parent: &Window, title: &str, errors: &[(String, String)]) {
    let mut lines: Vec<_> = errors.iter().take(8).map(|(name, message)| {
        if name.is_empty() { message.clone() } else { format!("{name}: {message}") }
    }).collect();
    if errors.len() > 8 {
        lines.push(format!("… und {} weitere", errors.len() - 8));
    }
    let dialog = adw::AlertDialog::new(Some(&format!("{title}: nicht alles hat geklappt")), Some(&lines.join("\n")));
    dialog.add_response("ok", "Schließen");
    dialog.present(Some(&parent.widget));
}

/// Dialog mit Abbrechen links und Bestätigen rechts in der Kopfleiste.
fn form(title: &str, label: &str, width: i32, height: i32) -> (adw::Dialog, adw::ToolbarView, gtk::Button) {
    let dialog = adw::Dialog::builder().title(title).content_width(width).content_height(height).build();
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    let cancel = gtk::Button::with_label("Abbrechen");
    cancel.connect_clicked(glib::clone!(#[weak] dialog, move |_| {
        dialog.close();
    }));
    let ok = gtk::Button::builder().label(label).css_classes(["suggested-action"]).build();
    header.pack_start(&cancel);
    header.pack_end(&ok);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    dialog.set_child(Some(&view));
    dialog.set_default_widget(Some(&ok));
    (dialog, view, ok)
}

pub fn show_compress(
    parent: &Window, folder: gio::File, name: &str, done: impl Fn(&str, &'static str, Option<String>) + 'static,
) {
    const FORMATS: [(&str, &str); 5] = [
        (".zip", "ZIP, passt überall"), (".zip", "ZIP mit Passwort"), (".tar.xz", "TAR.XZ, kleiner, für Linux"),
        (".tar.gz", "TAR.GZ, schnell, für Linux"), (".7z", "7Z, am kleinsten"),
    ];
    let (dialog, view, ok) = form("Archiv erstellen", "Erstellen", 480, -1);
    let name = adw::EntryRow::builder().title("Name").text(name).activates_default(true).build();
    let format = adw::ComboRow::builder().title("Format")
        .model(&gtk::StringList::new(&FORMATS.map(|(_, label)| label))).build();
    let password = adw::PasswordEntryRow::builder().title("Passwort").activates_default(true).build();
    let group = adw::PreferencesGroup::new();
    group.add(&name);
    group.add(&format);
    group.add(&password);
    let page = adw::PreferencesPage::new();
    page.add(&group);
    view.set_content(Some(&page));

    let check = glib::clone!(#[weak] name, #[weak] format, #[weak] password, #[weak] ok, move || {
        let ext = FORMATS[format.selected() as usize].0;
        let encrypted = format.selected() == 1;
        password.set_visible(encrypted);
        let text = name.text();
        let problem = if text.is_empty() { Some(String::new()) } else {
            name_problem(&folder, &format!("{text}{ext}"), None)
        };
        ok.set_sensitive(problem.is_none() && (!encrypted || !password.text().is_empty()));
        name.set_title(&problem.filter(|p| !p.is_empty()).unwrap_or(format!("Name (Endung {ext})")));
    });
    check();
    name.connect_changed(glib::clone!(#[strong] check, move |_| check()));
    password.connect_changed(glib::clone!(#[strong] check, move |_| check()));
    format.connect_selected_notify(move |_| check());
    ok.connect_clicked(glib::clone!(#[weak] dialog, #[weak] name, #[weak] format, #[weak] password, move |_| {
        let choice = format.selected() as usize;
        dialog.close();
        done(&name.text(), FORMATS[choice].0, (choice == 1).then(|| password.text().into()));
    }));
    dialog.present(Some(&parent.widget));
}

pub fn show_batch_rename(
    parent: &Window, infos: &[gio::FileInfo], done: impl Fn(Vec<(gio::File, String)>) + 'static,
) {
    const SHOWN: usize = 200;
    let (dialog, view, ok) = form(&format!("{} Dateien umbenennen", infos.len()), "Umbenennen", 560, 620);
    let files: Vec<_> = infos.iter().map(real_file).collect();
    let names: Vec<_> = infos.iter().zip(&files).map(|(info, file)| (name_of(file), is_dir(info))).collect();
    let mode = adw::ComboRow::builder().title("Methode")
        .model(&gtk::StringList::new(&["Vorlage", "Suchen und ersetzen"])).build();
    let entry = |title: &str, text: &str| {
        adw::EntryRow::builder().title(title).text(text).activates_default(true).build()
    };
    let template = entry("Vorlage", "[Name] [Nummer]");
    let start = adw::SpinRow::with_range(0.0, 100_000.0, 1.0);
    start.set_title("Nummerierung ab");
    start.set_value(1.0);
    let (search, replacement) = (entry("Suchen nach", ""), entry("Ersetzen durch", ""));
    let group = adw::PreferencesGroup::builder()
        .description("Platzhalter der Vorlage: [Name], [Nummer], [Datum]. Die Dateiendung bleibt erhalten.").build();
    group.add(&mode);
    group.add(&template);
    group.add(&start);
    group.add(&search);
    group.add(&replacement);
    let result = adw::PreferencesGroup::builder().title("Ergebnis").build();
    let rows: Vec<_> = infos.iter().take(SHOWN).map(|info| {
        let row = adw::ActionRow::builder().subtitle(escape(&info.display_name())).title_lines(1).build();
        result.add(&row);
        row.downgrade()
    }).collect();
    if infos.len() > SHOWN {
        result.set_description(Some(&format!("Die Liste zeigt die ersten {SHOWN} Dateien.")));
    }
    let page = adw::PreferencesPage::new();
    page.add(&group);
    page.add(&result);
    view.set_content(Some(&page));

    let pairs = Rc::new(RefCell::new(vec![]));
    let check = glib::clone!(
        #[weak] mode, #[weak] template, #[weak] start, #[weak] search, #[weak] replacement, #[weak] ok,
        #[strong] pairs, move || {
            let by_template = mode.selected() == 0;
            template.set_visible(by_template);
            start.set_visible(by_template);
            search.set_visible(!by_template);
            replacement.set_visible(!by_template);
            let wanted = if by_template {
                template_names(&names, &template.text(), start.value() as usize)
            } else {
                replace_names(&names, &search.text(), &replacement.text())
            };
            let bad = bad_names(&files, &wanted);
            for ((row, name), bad) in rows.iter().zip(&wanted).zip(&bad) {
                if let Some(row) = row.upgrade() {
                    row.set_title(&if name.is_empty() { "(leer)".into() } else { escape(name) });
                    set_class(&row, "error", *bad);
                }
            }
            let changed: Vec<_> = files.iter().cloned().zip(wanted).filter(|(f, n)| name_of(f) != *n).collect();
            ok.set_sensitive(!changed.is_empty() && !bad.contains(&true));
            pairs.replace(changed);
        });
    check();
    mode.connect_selected_notify(glib::clone!(#[strong] check, move |_| check()));
    start.connect_value_notify(glib::clone!(#[strong] check, move |_| check()));
    for row in [&template, &search, &replacement] {
        row.connect_changed(glib::clone!(#[strong] check, move |_| check()));
    }
    ok.connect_clicked(glib::clone!(#[weak] dialog, move |_| {
        dialog.close();
        done(pairs.take());
    }));
    dialog.present(Some(&parent.widget));
}

fn replace_names(names: &[(String, bool)], search: &str, replacement: &str) -> Vec<String> {
    let replace = |name: &String| if search.is_empty() { name.clone() } else { name.replace(search, replacement) };
    names.iter().map(|(name, _)| replace(name)).collect()
}

/// Welche neuen Namen nicht gehen: ungültig, doppelt oder von einer Datei belegt, die selbst nicht umbenannt wird.
fn bad_names(files: &[gio::File], wanted: &[String]) -> Vec<bool> {
    let moving: HashSet<_> = files.iter().zip(wanted).filter(|(f, n)| name_of(f) != **n).map(|(f, _)| f.uri()).collect();
    let mut seen = HashSet::new();
    files.iter().zip(wanted).map(|(file, name)| {
        if name.is_empty() || name.contains('/') {
            return true;
        }
        let folder = file.parent().unwrap();
        let target = folder.child(name).uri();
        let taken = !moving.contains(&target) && name_problem(&folder, name, Some(&name_of(file))).is_some();
        !seen.insert(target) || taken
    }).collect()
}

pub fn show_open_with(parent: &Rc<Window>, infos: Vec<gio::FileInfo>) {
    let (dialog, view, ok) = form("Öffnen mit", "Öffnen", 440, 600);
    let mime = content_type(&infos[0]);
    let default = gio::AppInfo::default_for_type(&mime, false);
    let recommended = gio::AppInfo::recommended_for_type(&mime);
    let mut others: Vec<_> = gio::AppInfo::all().into_iter().filter(|a| a.should_show()).collect();
    others.sort_by_key(|a| a.name().to_lowercase());
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).valign(gtk::Align::Start).build();
    let mut apps: Vec<gio::AppInfo> = vec![];
    for app in default.iter().chain(&recommended).chain(&others) {
        if apps.iter().any(|a| a.id() == app.id()) {
            continue;
        }
        let row = adw::ActionRow::builder().title(escape(&app.name())).build();
        if default.as_ref().is_some_and(|d| d.equal(app)) {
            row.set_subtitle("Standard");
        } else if recommended.iter().any(|r| r.equal(app)) {
            row.set_subtitle("Empfohlen");
        }
        let icon = app.icon().unwrap_or_else(|| gio::ThemedIcon::new("application-x-executable").upcast());
        row.add_prefix(&gtk::Image::builder().gicon(&icon).pixel_size(32).build());
        list.append(&row);
        apps.push(app.clone());
    }
    let search = gtk::SearchEntry::builder().placeholder_text("Apps suchen").build();
    let names: Vec<_> = apps.iter().map(|a| a.name().to_lowercase()).collect();
    list.set_filter_func(glib::clone!(#[weak] search, #[upgrade_or] true, move |row| {
        names[row.index() as usize].contains(&search.text().to_lowercase())
    }));
    list.select_row(list.row_at_index(0).as_ref());
    let count = apps.len() as i32;
    search.connect_search_changed(glib::clone!(#[weak] list, move |_| {
        list.invalidate_filter();
        let first = (0..count).filter_map(|i| list.row_at_index(i)).find(|row| row.is_child_visible());
        list.select_row(first.as_ref());
    }));
    search.connect_activate(glib::clone!(#[weak] ok, move |_| ok.emit_clicked()));
    list.connect_row_selected(glib::clone!(#[weak] ok, move |_, row| ok.set_sensitive(row.is_some())));
    let double = gtk::GestureClick::new();
    double.connect_pressed(glib::clone!(#[weak] ok, move |_, count, _, _| if count == 2 { ok.emit_clicked() }));
    list.add_controller(double);

    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(12)
        .margin_end(12).margin_top(6).margin_bottom(12).build();
    content.append(&search);
    content.append(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).css_classes(["rounded-scroll"]).build());
    let always = adw::SwitchRow::builder().title("Immer verwenden")
        .subtitle(escape(&format!("Für alle Dateien vom Typ „{}“", type_label(&infos[0])))).build();
    let frame = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    frame.append(&always);
    content.append(&frame);
    view.set_content(Some(&content));
    ok.connect_clicked(glib::clone!(#[weak] dialog, #[weak] list, #[weak] always, #[weak] parent, move |_| {
        let Some(row) = list.selected_row() else { return };
        let app = &apps[row.index() as usize];
        if always.is_active() && let Err(e) = app.set_as_default_for_type(&mime) {
            parent.toast(e.message(), false);
        }
        dialog.close();
        parent.launch(app, &infos);
    }));
    dialog.present(Some(&parent.widget));
}

// ---- Eigenschaften

pub fn show_properties(parent: &Window, infos: &[gio::FileInfo]) {
    let dialog = adw::Dialog::builder().title("Eigenschaften").content_width(440).content_height(640).build();
    let cancellable = gio::Cancellable::new();
    dialog.connect_closed(glib::clone!(#[strong] cancellable, move |_| cancellable.cancel()));
    let files: Vec<_> = infos.iter().map(real_file).collect();
    let (info, file, single) = (&infos[0], &files[0], infos.len() == 1);

    let page = adw::PreferencesPage::new();
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
    let thumb = Thumb::new(128);
    thumb.set_info(info);
    content.append(&thumb.canvas);
    let title = if single { info.display_name().into() } else { fmt_count(infos.len()) };
    content.append(&gtk::Label::builder().label(title).css_classes(["title-2"]).wrap(true)
        .wrap_mode(pango::WrapMode::WordChar).justify(gtk::Justification::Center).selectable(true).can_focus(false)
        .margin_top(6).build());
    let size = gtk::Label::builder().css_classes(["dim-label", "numeric"]).build();
    content.append(&size);
    let top = adw::PreferencesGroup::new();
    top.add(&content);
    page.add(&top);
    if single && !is_dir(info) {
        size.set_text(&format!("{}  ·  {}", type_label(info), fmt_size(info_size(info))));
    } else {
        size.set_text("Größe wird berechnet …");
        let (files, stop) = (files.clone(), cancellable.clone());
        background(move || tree_size(&files, &stop), move |result| if let Some((bytes, count)) = result {
            size.set_text(&format!("{}  ·  {}", fmt_size(bytes), fmt_count(count as usize)));
        });
    }

    if single {
        let facts = adw::PreferencesGroup::new();
        facts.add(&fact("Ort", &fmt_folder(file.parent())));
        if info.is_symlink() {
            let target = info.symlink_target().unwrap_or_default();
            facts.add(&fact("Verknüpfung mit", &target.to_string_lossy()));
        }
        if let Some(original) = info.attribute_file_path("trash::orig-path") {
            facts.add(&fact("Ursprungsort", &original.to_string_lossy()));
        }
        facts.add(&fact("Typ", &content_type(info)));
        let stamps = [("Geändert", "time::modified"), ("Zuletzt geöffnet", "time::access"), ("Erstellt", "time::created")];
        for (label, key) in stamps {
            let stamp = info.attribute_uint64(key);
            if stamp > 0 {
                facts.add(&fact(label, &fmt_date_full(stamp as i64)));
            }
        }
        page.add(&facts);
        if is_dir(info) {
            add_space(&page, file);
        } else if let Some(path) = file.path() {
            add_checksum(&page, path, cancellable);
        }
        if let Some(path) = file.path().filter(|_| file.is_native() && info.has_attribute("unix::mode")) {
            add_permissions(&page, info, path);
        }
    }
    let view = adw::ToolbarView::builder().content(&page).build();
    view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    dialog.set_child(Some(&view));
    dialog.present(Some(&parent.widget));
}

fn add_space(page: &adw::PreferencesPage, file: &gio::File) {
    let Some((size, free)) = space(file) else { return };
    let kind = file.query_filesystem_info("filesystem::type", NONE).ok()
        .and_then(|info| info.attribute_string("filesystem::type")).unwrap_or_default();
    let row = adw::ActionRow::builder().title("Freier Speicher")
        .subtitle(format!("{} von {}  ·  {kind}", fmt_size(free), fmt_size(size))).build();
    let bar = space_bar(size, free);
    bar.set_width_request(110);
    bar.set_valign(gtk::Align::Center);
    row.add_suffix(&bar);
    let group = adw::PreferencesGroup::new();
    group.add(&row);
    page.add(&group);
}

fn add_checksum(page: &adw::PreferencesPage, path: PathBuf, cancellable: gio::Cancellable) {
    let row = fact("SHA-256-Prüfsumme", "");
    let button = gtk::Button::builder().label("Berechnen").valign(gtk::Align::Center).build();
    row.add_suffix(&button);
    let group = adw::PreferencesGroup::new();
    group.add(&row);
    page.add(&group);
    button.connect_clicked(glib::clone!(#[weak] row, move |button| {
        button.set_child(Some(&adw::Spinner::new()));
        button.set_sensitive(false);
        let (path, cancellable, button) = (path.clone(), cancellable.clone(), button.clone());
        background(move || digest(&path, &cancellable), move |result| {
            row.set_subtitle(&escape(&result.unwrap_or_else(|e| e.to_string())));
            button.set_visible(false);
        });
    }));
}

fn digest(path: &Path, cancellable: &gio::Cancellable) -> std::io::Result<String> {
    let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).expect("GLib kennt SHA-256");
    let (mut file, mut buffer) = (std::fs::File::open(path)?, vec![0; 1 << 20]);
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 || cancellable.is_cancelled() {
            return Ok(sum.string().unwrap_or_default());
        }
        sum.update(&buffer[..count]);
    }
}

fn add_permissions(page: &adw::PreferencesPage, info: &gio::FileInfo, path: PathBuf) {
    const FILE_LEVELS: [(&str, u32); 3] = [("Kein Zugriff", 0), ("Nur lesen", 4), ("Lesen und schreiben", 6)];
    const DIR_LEVELS: [(&str, u32); 3] = [("Kein Zugriff", 0), ("Nur ansehen", 5), ("Ansehen und ändern", 7)];
    let folder = is_dir(info);
    let levels = if folder { DIR_LEVELS } else { FILE_LEVELS };
    let Ok(status) = std::fs::metadata(&path) else { return };
    let editable = std::fs::metadata("/proc/self").is_ok_and(|own| own.uid() == status.uid());
    let group = adw::PreferencesGroup::builder().title("Zugriffsrechte").build();
    if !editable {
        group.set_description(Some("Nur wer die Datei besitzt, kann die Rechte ändern."));
    }
    let change = move |row: &adw::ActionRow, compute: &dyn Fn(u32) -> u32| {
        let result = std::fs::metadata(&path).and_then(|status| {
            let mode = compute(status.mode() & 0o7777);
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
        });
        if let Err(e) = result {
            row.set_subtitle(&escape(&e.to_string()));
        }
    };
    let owner = |key| info.attribute_string(key).unwrap_or_default();
    let who = [("Besitzer", owner("owner::user"), 6), ("Gruppe", owner("owner::group"), 3),
        ("Alle anderen", glib::GString::new(), 0)];
    for (label, owner, shift) in who {
        let bits = status.mode() >> shift & 7;
        let level = if bits & 4 == 0 { 0 } else if bits & 2 == 0 { 1 } else { 2 };
        let row = adw::ComboRow::builder().title(label).subtitle(escape(&owner)).sensitive(editable)
            .model(&gtk::StringList::new(&levels.map(|(name, _)| name))).selected(level).build();
        let change = change.clone();
        row.connect_selected_notify(move |row| {
            let level = levels[row.selected() as usize].1;
            let clear = if folder { 7 } else { 6 }; // bei Dateien bleibt „ausführbar“ unangetastet
            change(row.upcast_ref(), &|mode| mode & !(clear << shift) | level << shift);
        });
        group.add(&row);
    }
    if !folder {
        let row = adw::SwitchRow::builder().title("Als Programm ausführbar").sensitive(editable)
            .active(status.mode() & 0o100 != 0).build();
        row.connect_active_notify(move |row| {
            let on = row.is_active();
            // ausführen darf, wer auch lesen darf
            change(row.upcast_ref(), &|mode| if on { mode | (mode & 0o444) >> 2 } else { mode & !0o111 });
        });
        group.add(&row);
    }
    page.add(&group);
}

// ---- Einstellungen

pub fn show_preferences(parent: &Window) {
    type Row = (&'static str, &'static str, fn(&mut Prefs) -> &mut bool);
    let rows: [(&str, &[Row]); 2] = [
        ("Öffnen", &[("Mit einfachem Klick öffnen", "Sonst öffnet ein Doppelklick", |p| &mut p.single_click)]),
        ("Ansicht", &[
            ("Ordner vor Dateien", "", |p| &mut p.folders_first),
            ("Versteckte Dateien anzeigen", "Namen, die mit einem Punkt beginnen", |p| &mut p.show_hidden),
            ("Vorschaubilder anzeigen", "Für lokale Dateien; Bilder und Dokumente bis 100 MB", |p| &mut p.thumbnails),
            ("Seitenleiste mit Fächern", "Mit Reitern und Füllstand der Laufwerke, sonst eine einfache Liste",
                |p| &mut p.drawers),
        ]),
    ];
    let page = adw::PreferencesPage::new();
    let add_group = |title: &str, rows: &[Row]| {
        let group = adw::PreferencesGroup::builder().title(title).build();
        for (label, subtitle, field) in rows {
            let active = pref(|p| *field(&mut p.clone()));
            let row = adw::SwitchRow::builder().title(*label).subtitle(*subtitle).active(active).build();
            let field = *field;
            row.connect_active_notify(move |row| {
                let before = pref(|p| p.thumbnails);
                set_pref(|p| *field(p) = row.is_active());
                app().prefs_changed(None, before != pref(|p| p.thumbnails));
                app().updates.check();
            });
            group.add(&row);
        }
        page.add(&group);
        group
    };
    for (title, rows) in rows {
        add_group(title, rows);
    }
    let dialog = adw::PreferencesDialog::new();
    if app().updates.active.get() {
        let group = add_group("Fundus aktualisieren", &[("Nach neuen Versionen sehen",
            "Einmal am Tag bei GitHub. Eingespielt wird nur, was du anklickst", |p| &mut p.updates)]);
        let offer = app().updates.offer().map(|v| (format!("Fundus {v} ist da"), "", "Aktualisieren", "win.update"));
        let back = app().updates.has_previous().then(|| ("Vorherige Version".into(),
            "Falls mit der jetzigen etwas nicht stimmt", "Zurückwechseln", "win.previous-version"));
        for (title, subtitle, label, action) in offer.into_iter().chain(back) {
            let button = gtk::Button::builder().label(label).valign(gtk::Align::Center).build();
            button.connect_clicked(glib::clone!(#[weak] dialog, #[weak(rename_to = window)] parent.widget, move |_| {
                dialog.close(); // solange er offen ist, startet Fundus nicht neu
                let _ = WidgetExt::activate_action(&window, action, None);
            }));
            let row = adw::ActionRow::builder().title(title).subtitle(subtitle).build();
            row.add_suffix(&button);
            group.add(&row);
        }
    }
    dialog.add(&page);
    dialog.present(Some(&parent.widget));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_names_spot_clashes() {
        let dir = std::env::temp_dir().join(format!("fundus-namen-{}", glib::uuid_string_random()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["a", "b", "c"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let files = ["a", "b"].map(|n| gio::File::for_path(dir.join(n)));
        let bad = |x: &str, y: &str| bad_names(&files, &[x.into(), y.into()]);
        assert_eq!(bad("b", "a"), [false, false]); // Tausch
        assert_eq!(bad("c", "d"), [true, false]); // c gibt es schon und bleibt
        assert_eq!(bad("d", "d"), [false, true]);
        assert_eq!(bad("a", "a"), [false, true]);
        assert_eq!(bad("", "x/y"), [true, true]);
        assert_eq!(name_problem(&files[0].parent().unwrap(), "c", Some("c")), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn digest_matches_known_value() {
        let file = std::env::temp_dir().join(format!("fundus-summe-{}", glib::uuid_string_random()));
        std::fs::write(&file, "abc").unwrap();
        let sum = digest(&file, &gio::Cancellable::new()).unwrap();
        assert_eq!(sum, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        std::fs::remove_file(file).unwrap();
    }
}
