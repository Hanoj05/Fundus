//! Hauptfenster: Reiter, Werkzeuge, Tabs und alle Aktionen.

use crate::app::app;
use crate::art::{COLORS, rect};
use crate::browser::{Browser, COLUMNS, VIEW_KEYS, allows};
use crate::canvas::Canvas;
use crate::chooser::Chooser;
use crate::details::Details;
use crate::dialogs::*;
use crate::marks::{Day, Key, full_date, plus, today};
use crate::ops::{Job, Work, name_of, split_name};
use crate::pathbar::PathBar;
use crate::tabstrip::TabStrip;
use crate::preview::show_preview;
use crate::sidebar::{self, Jobs, Sidebar};
use crate::util::*;
use adw::prelude::*;
use gtk::{glib, pango};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

pub const APP_KEYS: &[(&str, &[&str])] = &[
    ("new-tab", &["<Control>t"]), ("new-window", &["<Control>n"]), ("close-tab", &["<Control>w"]),
    ("search", &["<Control>f"]), ("edit-path", &["<Control>l"]), ("back", &["<Alt>Left"]),
    ("forward", &["<Alt>Right"]), ("up", &["<Alt>Up"]), ("home", &["<Alt>Home"]),
    ("reload", &["F5", "<Control>r"]), ("new-folder", &["<Control><Shift>n"]), ("bookmark", &["<Control>d"]),
    ("show-hidden", &["<Control>h"]), ("view::grid", &["<Control>1"]), ("view::list", &["<Control>2"]),
    ("zoom-in", &["<Control>plus", "<Control>equal"]), ("zoom-out", &["<Control>minus"]),
    ("zoom-reset", &["<Control>0"]), ("sidebar", &["F9"]), ("details", &["F4"]), ("terminal", &["<Control>period"]),
    ("preferences", &["<Control>comma"]), ("shortcuts", &["<Control>question"]),
    ("reopen-tab", &["<Control><Shift>t"]), ("timeline", &["<Control>j"]),
];

const SHORTCUT_HELP: &[(&str, &[(&str, &str)])] = &[
    ("Navigation", &[
        ("Zurück", "back"), ("Vor", "forward"), ("Übergeordneter Ordner", "up"), ("Persönlicher Ordner", "home"),
        ("Pfad eingeben", "edit-path"), ("Neu laden", "reload")]),
    ("Fenster und Tabs", &[
        ("Neuer Tab", "new-tab"), ("Tab schließen", "close-tab"), ("Geschlossenen Tab öffnen", "reopen-tab"),
        ("Neues Fenster", "new-window")]),
    ("Dateien", &[
        ("Öffnen", "open"), ("In neuem Tab öffnen", "open-tab"), ("In neuem Fenster öffnen", "open-window"),
        ("Vorschau", "preview"), ("Neuer Ordner", "new-folder"), ("Umbenennen", "rename"),
        ("Verknüpfung erstellen", "link"), ("In den Papierkorb", "trash"), ("Endgültig löschen", "delete"),
        ("Eigenschaften", "properties"), ("Haftnotiz", "note")]),
    ("Bearbeiten", &[
        ("Kopieren", "copy"), ("Ausschneiden", "cut"), ("Einfügen", "paste"), ("Pfad kopieren", "copy-path"),
        ("Alles auswählen", "select-all"), ("Auswahl umkehren", "invert"), ("Rückgängig", "undo"),
        ("Wiederholen", "redo")]),
    ("Ansicht", &[
        ("Suchen", "search"), ("Raster", "view::grid"), ("Liste", "view::list"), ("Größer", "zoom-in"),
        ("Kleiner", "zoom-out"), ("Normale Größe", "zoom-reset"), ("Versteckte Dateien", "show-hidden"),
        ("Seitenleiste", "sidebar"), ("Details", "details"), ("Zeitstrahl", "timeline"),
        ("Ordner anheften oder lösen", "bookmark"), ("Terminal hier öffnen", "terminal")]),
];

const DAYS: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];
const MONTHS: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September",
    "Oktober", "November", "Dezember"];
const SORTS: [(&str, &str); 4] = [("name", "Name"), ("size", "Größe"), ("type", "Typ"), ("mtime", "Änderungsdatum")];

type Act = fn(&Rc<Window>, &Rc<Browser>);

/// Einfache Aktionen; sie bekommen Fenster und offenen Tab.
const ACTIONS: &[(&str, Act)] = &[
    ("new-window", |_, b| app().new_window(&[b.here()])),
    ("new-tab", |w, b| w.add_tab(&b.here(), true)),
    ("close-tab", |w, _| w.with_menu_page(|w, page| w.tabs.close_page(page))),
    ("close-other-tabs", |w, _| w.with_menu_page(|w, page| w.tabs.close_other_pages(page))),
    ("duplicate-tab", |w, _| w.with_menu_page(|w, page| if let Some(browser) = app().browser_of(&page.child()) {
        w.add_tab(&browser.here(), true);
    })),
    ("reopen-tab", |w, _| {
        let file = w.closed_tabs.borrow_mut().pop();
        if let Some(file) = file {
            w.add_tab(&file, true);
        }
    }),
    ("back", |_, b| b.go_back()),
    ("forward", |_, b| b.go_forward()),
    ("up", |_, b| if let Some(parent) = b.here().parent() { b.go(&parent) }),
    ("home", |_, b| b.go(&home())),
    ("reload", |_, b| b.reload()),
    ("edit-path", |w, _| w.pathbar.edit()),
    ("search", |_, b| b.toggle_search()),
    ("open", |w, b| w.open_infos(&b.selected())),
    ("open-with", |w, b| show_open_with(w, b.selected())),
    ("open-tab", |w, b| b.selected().iter().filter(|i| is_dir(i)).for_each(|i| w.add_tab(&real_file(i), false))),
    ("open-window", |_, b| b.selected().iter().filter(|i| is_dir(i)).for_each(|i| app().new_window(&[real_file(i)]))),
    ("reveal", |_, b| if let Some((file, parent)) = first_file(b).and_then(|f| Some((f.clone(), f.parent()?))) {
        b.navigate(&parent, true, vec![file]);
    }),
    ("preview", |w, b| if let Some(info) = b.selected().first() { show_preview(w, b, info) }),
    ("terminal", |w, b| if let Some(Err(e)) = terminal_path(b).map(|p| open_terminal(&p)) { w.toast(&e, false) }),
    ("copy", |w, b| w.copy(b, false)),
    ("cut", |w, b| w.copy(b, true)),
    ("copy-path", |w, b| {
        let paths: Vec<_> = files(b).iter().map(path_or_uri).collect();
        w.widget.clipboard().set_text(&paths.join("\n"));
        w.toast("Pfad kopiert", false);
    }),
    ("paste", |w, b| app().paste(w, b.here())),
    ("paste-into", |w, b| if let Some(folder) = first_file(b) { app().paste(w, folder) }),
    ("move-to", |w, b| {
        let files = files(b);
        w.choose_folder(b, "Verschieben", move |w, dest| w.transfer(files, dest, true));
    }),
    ("copy-to", |w, b| {
        let files = files(b);
        w.choose_folder(b, "Kopieren", move |w, dest| w.transfer(files, dest, false));
    }),
    ("duplicate", |w, b| w.transfer(files(b), b.here(), false)),
    ("link", |w, b| {
        let (files, dest) = (files(b), b.here());
        w.created_job("Verknüpfung erstellen", Work::new(move |j| j.link(&files, &dest)));
    }),
    ("rename", |w, b| w.rename(b)),
    ("new-folder", |w, b| w.new_folder(b, vec![])),
    ("folder-with-selection", |w, b| w.new_folder(b, files(b))),
    ("compress", |w, b| w.compress(b)),
    ("note", |w, b| w.note(b)),
    ("add-to-steam", |w, b| if let Some(path) = paths(b).first() {
        let command = ["steamos-add-to-steam".as_ref(), "-ui".as_ref(), path.as_os_str()];
        if let Err(e) = launcher().spawn(&command) { w.report(&e) }
    }),
    ("extract", |w, b| w.extract(files(b), b.here())),
    ("extract-to", |w, b| {
        let files = files(b);
        w.choose_folder(b, "Entpacken", move |w, dest| w.extract(files, dest));
    }),
    ("trash", |w, b| w.trash(files(b))),
    ("delete", |w, b| {
        let infos = b.selected();
        w.ask_delete(infos.iter().map(if b.at("trash") { info_file } else { real_file }).collect(), "");
    }),
    ("restore", |w, b| {
        let items: Vec<_> = b.selected().iter().map(info_file).collect();
        app().run_job(w, "Wiederherstellen", Work::new(move |j| j.restore(&items)), true, |w, job| {
            w.toast(&format!("{} wiederhergestellt", fmt_count(job.created.len())), false);
        });
    }),
    ("empty-trash", |w, _| {
        let window = w.clone();
        confirm(w, "Papierkorb leeren?", "Alle Elemente darin werden endgültig gelöscht.", "Leeren", move || {
            app().run_job(&window, "Papierkorb leeren", Work::new(Job::empty_trash), true, |_, _| ());
        });
    }),
    ("select-all", |_, b| {
        b.selection.select_all();
    }),
    ("invert", |_, b| {
        let everything = gtk::Bitset::new_range(0, b.selection.n_items());
        let wanted = everything.copy();
        wanted.subtract(&b.selection.selection());
        b.selection.set_selection(&wanted, &everything);
    }),
    ("undo", |w, _| app().undo(w)),
    ("redo", |w, _| app().redo(w)),
    ("properties", |w, b| {
        let mut infos = b.selected();
        if infos.is_empty() {
            infos.extend(b.location_info.borrow().clone());
        }
        if !infos.is_empty() {
            show_properties(w, &infos);
        }
    }),
    ("bookmark", |w, b| w.bookmark(b)),
    ("connect-server", |w, _| w.connect_server()),
    ("zoom-in", |_, _| zoom(1)),
    ("zoom-out", |_, _| zoom(-1)),
    ("zoom-reset", |_, _| zoom(0)),
    ("sidebar", |w, _| w.outer.set_show_sidebar(!w.outer.shows_sidebar())),
    ("details", |w, _| w.inner.set_show_sidebar(!w.inner.shows_sidebar())),
    ("preferences", |w, _| show_preferences(w)),
    ("update", |w, _| app().updates.go(w)),
    ("dismiss-update", |_, _| app().updates.dismiss()),
    ("previous-version", |w, _| app().updates.go_back(w)),
    ("shortcuts", |w, _| show_shortcuts(w)),
    ("about", |w, _| {
        adw::AboutDialog::builder().application_name("Fundus").application_icon(APP_ID)
            .version(env!("CARGO_PKG_VERSION")).license_type(gtk::License::Gpl30Only)
            .developer_name("ai slop · gemacht von Claude, einer KI")
            .comments("Ein schöner, vollständiger Dateiexplorer für Linux.\n\nFundus ist von einer KI gemacht: Claude von \
                Anthropic hat den Code, die Tests und die Texte geschrieben. Fundus verschiebt und löscht Dateien, \
                deshalb ist eine Sicherung von allem Wichtigen ratsam.")
            .build().present(Some(&w.widget));
    }),
];

/// Aktionen mit Zustand, der in den Einstellungen steht; dazu kommen „column-…“ je Spalte.
const PIN: &str = "An die Seitenleiste anheften";
pub const UNPIN: &str = "Von der Seitenleiste lösen";

const STATES: [&str; 7] = ["drawers", "show-hidden", "folders-first", "descending", "timeline", "view", "sort"];

fn read_state(name: &str) -> glib::Variant {
    pref(|p| match name {
        "drawers" => p.drawers.to_variant(),
        "show-hidden" => p.show_hidden.to_variant(),
        "folders-first" => p.folders_first.to_variant(),
        "descending" => p.descending.to_variant(),
        "timeline" => p.timeline.to_variant(),
        "view" => p.view.to_variant(),
        "sort" => p.sort.to_variant(),
        _ => p.has_column(name.trim_start_matches("column-")).to_variant(),
    })
}

/// Setzt den Wert aus `choice` oder schaltet um.
fn change_state(name: &str, choice: Option<String>) {
    set_pref(|p| match (name, choice) {
        ("drawers", _) => p.drawers ^= true,
        ("show-hidden", _) => p.show_hidden ^= true,
        ("folders-first", _) => p.folders_first ^= true,
        ("descending", _) => p.descending ^= true,
        ("timeline", _) => p.timeline ^= true,
        ("view", Some(view)) => p.view = view,
        ("sort", Some(sort)) => p.sort = sort,
        _ => {
            let key = name.trim_start_matches("column-");
            let shown = |k: &&str| p.has_column(k) != (*k == key);
            p.columns = COLUMNS.iter().map(|(k, _)| *k).filter(shown).map(String::from).collect();
        }
    });
    app().prefs_changed(None, false);
}

fn files(browser: &Browser) -> Vec<gio::File> {
    browser.selected().iter().map(real_file).collect()
}

fn first_file(browser: &Browser) -> Option<gio::File> {
    browser.selected().first().map(real_file)
}

/// Der einzige ausgewählte Ordner, sonst der offene.
fn chosen_folder(browser: &Browser) -> gio::File {
    match &browser.selected()[..] {
        [info] if is_dir(info) => real_file(info),
        _ => browser.here(),
    }
}

fn terminal_path(browser: &Browser) -> Option<PathBuf> {
    chosen_folder(browser).path().filter(|_| !browser.at("trash"))
}

fn zoom(step: i32) {
    let changed = pref(|p| {
        let (value, sizes, normal) =
            if p.is_grid() { (p.grid_zoom, GRID_SIZES.len(), 2) } else { (p.list_zoom, LIST_SIZES.len(), 1) };
        let new = if step == 0 { normal } else { (value as i32 + step).clamp(0, sizes as i32 - 1) as usize };
        (new != value).then_some(new)
    });
    if let Some(value) = changed {
        set_pref(|p| *if p.is_grid() { &mut p.grid_zoom } else { &mut p.list_zoom } = value);
        app().prefs_changed(None, false);
    }
}

// ---- Menüs

pub enum Entry {
    Action(String, String),
    Menu(&'static str, gio::Menu),
}

pub fn item(label: &str, action: &str) -> Option<Entry> {
    Some(Entry::Action(label.into(), action.into()))
}

fn item_if(condition: bool, label: &str, action: &str) -> Option<Entry> {
    item(label, action).filter(|_| condition)
}

fn key_for(name: &str) -> Option<&'static str> {
    APP_KEYS.iter().find(|(n, _)| *n == name).map(|(_, keys)| keys[0])
        .or_else(|| VIEW_KEYS.iter().find(|(_, n)| *n == name).map(|(key, _)| *key))
}

/// Menü aus Abschnitten von Aktionen des Fensters.
pub fn menu(sections: Vec<Vec<Option<Entry>>>) -> gio::Menu {
    let menu = gio::Menu::new();
    for entries in sections {
        let section = gio::Menu::new();
        for entry in entries.into_iter().flatten() {
            match entry {
                Entry::Menu(label, submenu) => section.append_submenu(Some(label), &submenu),
                Entry::Action(label, action) => {
                    let item = gio::MenuItem::new(Some(&label), Some(&format!("win.{action}")));
                    // Kürzel der Dateiansicht kennt GTK nicht von selbst
                    if let Some((key, _)) = VIEW_KEYS.iter().find(|(_, name)| *name == action) {
                        item.set_attribute_value("accel", Some(&key.to_variant()));
                    }
                    section.append_item(&item);
                }
            }
        }
        if section.n_items() > 0 {
            menu.append_section(None, &section);
        }
    }
    menu
}

fn main_menu() -> gio::Menu {
    menu(vec![
        vec![item("Neues Fenster", "new-window"), item("Neuer Tab", "new-tab")],
        vec![item("Rückgängig", "undo"), item("Wiederholen", "redo")],
        vec![item("Seitenleiste mit Fächern", "drawers")],
        vec![item("Einstellungen", "preferences"), item("Tastenkürzel", "shortcuts"), item("Info zu Fundus", "about")],
    ])
}

fn view_menu() -> gio::Menu {
    let columns = menu(vec![COLUMNS.iter().map(|(key, label)| item(label, &format!("column-{key}"))).collect()]);
    let sorting = menu(vec![
        SORTS.iter().map(|(key, label)| item(label, &format!("sort::{key}"))).collect(),
        vec![item("Umgekehrte Reihenfolge", "descending"), item("Ordner zuerst", "folders-first")],
    ]);
    menu(vec![
        vec![item("Raster", "view::grid"), item("Liste", "view::list")],
        vec![Some(Entry::Menu("Sortieren nach", sorting)), Some(Entry::Menu("Spalten der Liste", columns))],
        vec![item("Größer", "zoom-in"), item("Kleiner", "zoom-out"), item("Normale Größe", "zoom-reset")],
        vec![item("Zeitstrahl", "timeline"), item("Versteckte Dateien anzeigen", "show-hidden")],
    ])
}

fn new_entries() -> Vec<Option<Entry>> {
    let mut templates: Vec<(String, String)> = xdg_path(glib::UserDirectory::Templates)
        .and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path().into_os_string().into_string().ok()?)))
        .filter(|(name, _)| !name.starts_with('.')).collect();
    templates.sort_by_key(|(name, _)| name.to_lowercase());
    let mut documents = vec![item("Leere Datei …", "new-document::")];
    documents.extend(templates.iter().map(|(name, path)| {
        let action = gio::Action::print_detailed_name("new-document", Some(&path.to_variant()));
        item(&split_name(name, false).0.replace('_', "__"), &action)
    }));
    vec![item("Neuer Ordner …", "new-folder"), Some(Entry::Menu("Neues Dokument", menu(vec![documents])))]
}

/// Dieselben Skripte wie im Rechtsklick von GNOME Dateien.
fn script_menu() -> Option<Entry> {
    let entries: Vec<_> = scripts().iter().map(|name| {
        item(&name.replace('_', "__"), &gio::Action::print_detailed_name("script", Some(&name.to_variant())))
    }).collect();
    (!entries.is_empty()).then(|| Entry::Menu("Skripte", menu(vec![entries])))
}

/// Dateien, die steamos-add-to-steam annimmt.
fn for_steam(info: &gio::FileInfo) -> bool {
    let suitable = match content_type(info).as_str() {
        "application/x-desktop" | "application/x-ms-dos-executable" | "application/x-msdownload"
            | "application/vnd.microsoft.portable-executable" => true,
        "application/x-executable" | "application/vnd.appimage" => allows(info, "access::can-execute"),
        _ => false,
    };
    suitable && glib::find_program_in_path("steamos-add-to-steam").is_some()
}

/// Untermenü für Wiedervorlage oder Haltbarkeit.
fn day_menu(action: &str, days: &[(&str, i32)], never: &str) -> gio::Menu {
    let mut entries: Vec<_> = days.iter().map(|(label, n)| item(label, &format!("{action}::{n}"))).collect();
    entries.push(item("Datum wählen …", &format!("{action}::pick")));
    menu(vec![entries, vec![item(never, &format!("{action}::none"))]])
}

/// Aus denselben Teilen wie die Einstellungen, weil es adw::ShortcutsDialog in Debian 13 noch nicht gibt.
#[allow(deprecated)] // auch der Nachfolger von ShortcutLabel fehlt dort
fn show_shortcuts(parent: &Window) {
    let page = adw::PreferencesPage::new();
    for (title, items) in SHORTCUT_HELP {
        let group = adw::PreferencesGroup::builder().title(*title).build();
        for (label, name) in *items {
            let row = adw::ActionRow::builder().title(*label).build();
            row.add_suffix(&gtk::ShortcutLabel::builder().accelerator(key_for(name).unwrap_or_default())
                .valign(gtk::Align::Center).build());
            group.add(&row);
        }
        page.add(&group);
    }
    let dialog = adw::PreferencesDialog::builder().title("Tastenkürzel").search_enabled(true).build();
    dialog.add(&page);
    dialog.present(Some(&parent.widget));
}

// ---- Fenster

/// Werkzeug im Blatt: Symbol mit Beschriftung.
fn tool_content(icon: &str, text: &str) -> (gtk::Box, gtk::Label) {
    let label = gtk::Label::new(Some(text));
    let content = gtk::Box::builder().spacing(7).build();
    content.append(&gtk::Image::from_icon_name(icon));
    content.append(&label);
    (content, label)
}

pub struct Window {
    pub widget: adw::ApplicationWindow,
    pub tabs: adw::TabView,
    pub pathbar: Rc<PathBar>,
    strip: Rc<TabStrip>,
    pub sidebar: Rc<Sidebar>,
    pub jobs: Jobs,
    pub details: Rc<Details>,
    pub inner: adw::OverlaySplitView,
    pub outer: adw::OverlaySplitView,
    pub toasts: adw::ToastOverlay,
    band: Canvas,
    pub summary: gtk::Label,
    sort: gtk::MenuButton,
    sidebar_button: gtk::ToggleButton,
    closed_tabs: RefCell<Vec<gio::File>>,
    /// Tab, dessen Kontextmenü offen ist
    pub menu_page: RefCell<Option<adw::TabPage>>,
    /// Nur in Fenstern, in denen eine andere App nach Dateien fragt
    pub chooser: Option<Rc<Chooser>>,
    
}

impl Window {
    pub fn new() -> Rc<Self> {
        Self::with(None)
    }

    pub fn with(chooser: Option<Rc<Chooser>>) -> Rc<Self> {
        let (mut width, mut height, mut maximized, show_sidebar, mut show_details) =
            pref(|p| (p.width, p.height, p.maximized, p.sidebar, p.details));
        if chooser.is_some() {
            (width, height, maximized, show_details) = (1000, 680, false, false);
        }
        let widget = adw::ApplicationWindow::builder().application(&app().gtk).title("Fundus").default_width(width)
            .default_height(height).width_request(360).height_request(300).css_classes(["fundus"]).build();
        let tabs = adw::TabView::new();

        let pathbar = PathBar::new();
        let strip = TabStrip::new(&tabs);
        let top = gtk::Box::builder().css_classes(["strip"]).build();
        top.append(&strip.widget);
        top.append(&gtk::WindowControls::builder().side(gtk::PackType::End).valign(gtk::Align::Center).build());
        // Vorderkante des offenen Ordners in der Farbe seines Reiters
        let band = Canvas::new(0, 6);
        band.set_draw(glib::clone!(#[weak] strip, move |band, snapshot| {
            snapshot.append_color(&strip.color.get(), &rect(0.0, 0.0, band.width() as f32, band.height() as f32));
        }));

        // Beschriftete Werkzeuge im Blatt statt einer Kopfleiste
        let tools = gtk::Box::builder().css_classes(["tools"]).spacing(6).build();
        let place = gtk::Box::builder().spacing(6).build();
        let buttons = gtk::Box::builder().spacing(6).halign(gtk::Align::End).build();
        let sidebar_button = gtk::ToggleButton::builder().icon_name("sidebar-show-symbolic")
            .tooltip_text("Seitenleiste (F9)").css_classes(["tool"]).visible(false).build();
        let back = gtk::Button::builder().icon_name("go-previous-symbolic").action_name("win.back")
            .tooltip_text("Zurück").css_classes(["tool"]).build();
        let forward = gtk::Button::builder().icon_name("go-next-symbolic").action_name("win.forward")
            .tooltip_text("Vor").css_classes(["tool"]).build();
        let summary = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End)
            .css_classes(["summary", "numeric"]).build();
        let (find, find_label) = tool_content("edit-find-symbolic", "Suchen");
        let find = gtk::Button::builder().child(&find).tooltip_text("Suchen (Strg+F)").action_name("win.search")
            .css_classes(["tool"]).build();
        let (new, new_label) = tool_content("list-add-symbolic", "Neu");
        let new = gtk::MenuButton::builder().child(&new).tooltip_text("Ordner oder Dokument anlegen")
            .css_classes(["tool"]).build();
        new.set_create_popup_func(|button| button.set_menu_model(Some(&menu(vec![new_entries()]))));
        let time = gtk::ToggleButton::builder().icon_name("document-open-recent-symbolic").tooltip_text("Zeitstrahl (Strg+J)")
            .action_name("win.timeline").css_classes(["tool"]).build();
        let views = gtk::Box::builder().css_classes(["views"]).build();
        for (icon, name, tip) in
            [("view-grid-symbolic", "grid", "Raster (Strg+1)"), ("view-list-symbolic", "list", "Liste (Strg+2)")]
        {
            views.append(&gtk::ToggleButton::builder().icon_name(icon).tooltip_text(tip).action_name("win.view")
                .action_target(&name.to_variant()).css_classes(["tool"]).build());
        }
        let sort = gtk::MenuButton::builder().icon_name("view-sort-ascending-symbolic")
            .menu_model(&view_menu()).css_classes(["tool"]).build();
        let details_button = gtk::ToggleButton::builder().icon_name("sidebar-show-right-symbolic")
            .tooltip_text("Details (F4)").css_classes(["tool"]).build();
        place.append(&sidebar_button);
        place.append(&back);
        place.append(&forward);
        place.append(&pathbar.widget);
        place.append(&summary);
        tools.append(&place);
        tools.append(&buttons);
        buttons.append(&find);
        buttons.append(&new);
        buttons.append(&time);
        buttons.append(&views);
        buttons.append(&sort);
        buttons.append(&details_button);

        let jobs = Jobs::new();
        let overlay = gtk::Overlay::builder().child(&tabs).build();
        overlay.add_overlay(&jobs.widget);
        let sheet = adw::ToolbarView::builder().content(&overlay).css_classes(["sheet"])
            .overflow(gtk::Overflow::Hidden).build();
        sheet.add_top_bar(&band);
        sheet.add_top_bar(&tools);
        if let Some(chooser) = &chooser {
            sheet.add_bottom_bar(&chooser.widget);
        }
        let details = Details::new();
        let inner = adw::OverlaySplitView::builder().content(&sheet).sidebar(&details.widget)
            .sidebar_position(gtk::PackType::End).min_sidebar_width(250.0).max_sidebar_width(320.0)
            .sidebar_width_fraction(0.28).show_sidebar(show_details).build();
        let main = adw::ToolbarView::builder().content(&inner).build();
        main.add_top_bar(&gtk::WindowHandle::builder().child(&top).build());
        let sidebar = Sidebar::new(&main_menu());
        let outer = adw::OverlaySplitView::builder().css_classes(["frame-dark"]).content(&main)
            .sidebar(&sidebar.widget).min_sidebar_width(sidebar::WIDTH).max_sidebar_width(sidebar::WIDTH)
            .show_sidebar(show_sidebar).build();
        outer.bind_property("show-sidebar", &sidebar_button, "active").sync_create().bidirectional().build();
        inner.bind_property("show-sidebar", &details_button, "active").sync_create().bidirectional().build();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&outer));
        widget.set_content(Some(&toasts));

        // Nicht mehr Stufen: Beim Wechsel, etwa durch Maximieren, verliert die Dateiansicht den Tastaturfokus
        for width in [980, 740] {
            let condition = adw::BreakpointCondition::parse(&format!("max-width: {width}sp")).expect("feste Bedingung");
            let point = adw::Breakpoint::new(condition);
            point.add_setter(&inner, "collapsed", Some(&true.to_value()));
            for label in [&find_label, &new_label] {
                point.add_setter(label, "visible", Some(&false.to_value()));
            }
            if width == 740 {
                point.add_setter(&outer, "collapsed", Some(&true.to_value()));
                point.add_setter(&summary, "visible", Some(&false.to_value()));
                point.add_setter(&forward, "visible", Some(&false.to_value()));
                // Pfad und Knöpfe untereinander
                point.add_setter(&tools, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
            }
            widget.add_breakpoint(point);
        }
        if maximized {
            widget.maximize();
        }

        let this = Rc::new(Self {
            widget, tabs, pathbar, strip, sidebar, jobs, details, inner, outer, toasts, band, summary, sort,
            sidebar_button, closed_tabs: RefCell::default(), menu_page: RefCell::default(), chooser,
        });
        app().windows.borrow_mut().push(this.clone());
        this.create_actions();
        this.connect();
        if let Some(chooser) = &this.chooser {
            chooser.connect(&this);
        }
        this.on_dark();
        this.on_sidebar_toggled();
        this.sync_prefs();
        this.update_news();
        this
    }

    fn connect(self: &Rc<Self>) {
        self.tabs.connect_selected_page_notify(glib::clone!(#[weak(rename_to = this)] self, move |_| {
            if let Some(browser) = this.browser() {
                this.on_location_changed(&browser);
                this.on_selection_changed(&browser);
            }
        }));
        self.tabs.connect_close_page(glib::clone!(
            #[weak(rename_to = this)] self, #[upgrade_or] glib::Propagation::Proceed,
            move |_, page| this.on_close_page(page)));
        // Wurde der letzte Tab in ein anderes Fenster gezogen, ist dieses hier leer
        self.tabs.connect_page_detached(glib::clone!(#[weak(rename_to = this)] self, move |_, _, _| {
            glib::idle_add_local_once(glib::clone!(#[weak] this, move || if this.tabs.n_pages() == 0 {
                this.widget.close();
            }));
        }));
        self.inner.connect_show_sidebar_notify(glib::clone!(#[weak(rename_to = this)] self, move |inner| {
            if !inner.is_collapsed() {
                set_pref(|p| p.details = inner.shows_sidebar());
            }
            glib::idle_add_local_once(glib::clone!(#[weak] this, move || if let Some(browser) = this.browser() {
                this.details.update(&browser);
            }));
        }));
        self.outer.connect_show_sidebar_notify(glib::clone!(
            #[weak(rename_to = this)] self, move |_| this.on_sidebar_toggled()));
        self.outer.connect_collapsed_notify(glib::clone!(
            #[weak(rename_to = this)] self, move |_| this.on_sidebar_toggled()));
        self.widget.connect_close_request(glib::clone!(
            #[weak(rename_to = this)] self, #[upgrade_or] glib::Propagation::Proceed, move |_| this.on_close()));
    }

    fn create_actions(self: &Rc<Self>) {
        for (name, act) in ACTIONS {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(#[weak(rename_to = this)] self, move |_, _| {
                if let Some(browser) = this.browser() {
                    act(&this, &browser);
                }
            }));
            self.widget.add_action(&action);
        }
        let with_text: [(&str, fn(&Rc<Self>, &Rc<Browser>, &str)); 5] = [
            ("script", |w, b, name| if let Err(e) = run_script(name, &b.here(), &files(b)) { w.report(&e) }),
            ("new-document", Self::new_document),
            ("color", Self::set_color),
            ("due", |w, b, choice| w.set_day(b, Key::Due, choice)),
            ("expire", |w, b, choice| w.set_day(b, Key::Expire, choice)),
        ];
        for (name, act) in with_text {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            action.connect_activate(glib::clone!(#[weak(rename_to = this)] self, move |_, choice| {
                if let (Some(browser), Some(choice)) = (this.browser(), choice.and_then(|c| c.str())) {
                    act(&this, &browser, choice);
                }
            }));
            self.widget.add_action(&action);
        }
        for name in STATES.into_iter().map(String::from).chain(COLUMNS.map(|(key, _)| format!("column-{key}"))) {
            let state = read_state(&name);
            let kind = state.is::<String>().then_some(glib::VariantTy::STRING);
            let action = gio::SimpleAction::new_stateful(&name, kind, &state);
            action.connect_activate(move |_, choice| change_state(&name, choice.and_then(|c| c.get())));
            self.widget.add_action(&action);
        }
    }

    // ---- Zustand

    pub fn on_dark(&self) {
        set_class(&self.widget, "dark", adw::StyleManager::default().is_dark());
    }

    pub fn sync_prefs(&self) {
        for name in STATES.into_iter().map(String::from).chain(COLUMNS.map(|(key, _)| format!("column-{key}"))) {
            if let Some(action) = self.widget.lookup_action(&name).and_downcast::<gio::SimpleAction>() {
                action.set_state(&read_state(&name));
            }
        }
        let sort = pref(|p| SORTS.iter().find(|(key, _)| *key == p.sort).unwrap_or(&SORTS[0]).1);
        self.sort.set_tooltip_text(Some(&format!("Ansicht und Sortierung: {sort}")));
        self.sidebar.apply_prefs();
    }

    /// Schaltet Aktionen passend zu Auswahl, Ordner und Verlauf frei.
    pub fn update_actions(&self) {
        let Some(b) = self.browser() else { return };
        let infos = b.selected();
        let (some, one, in_trash) = (!infos.is_empty(), infos.len() == 1, b.at("trash"));
        let here = b.writable() && !in_trash;
        let may = |attribute: &str| some && infos.iter().all(|i| allows(i, attribute));
        let mark = some && !in_trash;
        let states = [
            ("back", !b.back.borrow().is_empty()), ("forward", !b.forward.borrow().is_empty()),
            ("up", b.here().parent().is_some()), ("open", some), ("open-with", some), ("open-tab", some),
            ("open-window", some), ("preview", some), ("reveal", one), ("copy", some), ("copy-path", some),
            ("cut", may("access::can-delete")), ("paste", here), ("paste-into", one),
            ("move-to", may("access::can-delete")), ("copy-to", some), ("duplicate", some && here),
            ("link", some && here), ("rename", may("access::can-rename") && !in_trash), ("new-folder", here),
            ("new-document", here), ("folder-with-selection", some && here), ("note", mark), ("due", mark),
            ("expire", mark), ("compress", some && here), ("extract", some && here), ("extract-to", some),
            ("trash", mark), ("delete", may("access::can-delete")), ("restore", some && in_trash),
            ("undo", !app().undo_stack.borrow().is_empty()), ("redo", !app().redo_stack.borrow().is_empty()),
            ("terminal", terminal_path(&b).is_some()),
        ];
        for (name, enabled) in states {
            let action = self.widget.lookup_action(name).and_downcast::<gio::SimpleAction>();
            action.expect("Aktion ist angemeldet").set_enabled(enabled);
        }
    }

    pub fn update_summary(&self, browser: &Rc<Browser>) {
        if !self.is_open(browser) {
            return;
        }
        let count = browser.selection.n_items() as usize;
        self.summary.set_text(&if browser.searching.get() {
            count_of(count, "Treffer", "Treffer")
        } else if browser.at("fundus") {
            let day = today();
            let (_, month, _) = glib::DateTime::now_local().unwrap().ymd();
            // Tag 1 des julianischen Zählers war ein Montag
            format!("{}, {}. {}", DAYS[(day.julian() as usize - 1) % 7], day.day(), MONTHS[month as usize - 1])
        } else {
            fmt_count(count)
        });
    }

    // ---- Tabs

    pub fn browser(&self) -> Option<Rc<Browser>> {
        app().browser_of(&self.tabs.selected_page()?.child())
    }

    pub fn browsers(&self) -> Vec<Rc<Browser>> {
        (0..self.tabs.n_pages()).filter_map(|i| app().browser_of(&self.tabs.nth_page(i).child())).collect()
    }

    fn is_open(&self, browser: &Rc<Browser>) -> bool {
        self.browser().is_some_and(|open| Rc::ptr_eq(&open, browser))
    }

    pub fn add_tab(&self, file: &gio::File, select: bool) {
        self.add_marked_tab(file, select, vec![]);
    }

    pub fn add_marked_tab(&self, file: &gio::File, select: bool, marked: Vec<gio::File>) {
        let browser = Browser::new();
        app().browsers.borrow_mut().push(browser.clone());
        if let Some(chooser) = &self.chooser {
            browser.set_only(chooser.only());
        }
        let parent = self.tabs.selected_page();
        let page = match &parent {
            Some(parent) => self.tabs.add_page(&browser.widget, Some(parent)),
            None => self.tabs.append(&browser.widget),
        };
        page.set_title("Lädt …");
        if select || parent.is_none() {
            self.tabs.set_selected_page(&page);
        }
        browser.navigate(file, true, marked);
    }

    fn with_menu_page(&self, act: impl FnOnce(&Self, &adw::TabPage)) {
        let page = self.menu_page.borrow().clone().or_else(|| self.tabs.selected_page());
        if let Some(page) = page {
            act(self, &page);
        }
    }

    fn on_close_page(&self, page: &adw::TabPage) -> glib::Propagation {
        // der letzte Tab schließt das Fenster, samt Rückfrage bei laufenden Vorgängen
        let last = self.tabs.n_pages() == 1;
        if let Some(browser) = app().browser_of(&page.child()).filter(|_| !last) {
            self.closed_tabs.borrow_mut().push(browser.here());
            forget(&browser);
        }
        self.tabs.close_page_finish(page, !last);
        if last {
            self.widget.close();
        }
        glib::Propagation::Stop
    }

    pub fn on_location_changed(&self, browser: &Rc<Browser>) {
        let page = self.tabs.page(&browser.widget);
        let (title, location) = (browser.title(), browser.here());
        page.set_title(&title);
        page.set_tooltip(&escape(&location.parse_name()));
        self.strip.sync();
        if self.is_open(browser) {
            self.widget.set_title(Some(&title));
            self.pathbar.set_location(&location);
            self.band.queue_draw();
            self.update_summary(browser);
            self.sidebar.sync();
            self.on_selection_changed(browser);
        }
    }

    pub fn on_selection_changed(&self, browser: &Rc<Browser>) {
        if self.is_open(browser) {
            self.details.update(browser);
            self.update_actions();
            if let Some(chooser) = &self.chooser {
                chooser.update(browser);
            }
        }
    }

    fn on_sidebar_toggled(&self) {
        let (shown, collapsed) = (self.outer.shows_sidebar(), self.outer.is_collapsed());
        if !collapsed {
            set_pref(|p| p.sidebar = shown);
        }
        self.sidebar_button.set_visible(collapsed || !shown);
    }

    /// Hinweis auf eine neue Version. Ist die Seitenleiste zu, verrät ihn ein Punkt an ihrem Knopf.
    pub fn update_news(&self) {
        let news = app().updates.news();
        set_class(&self.sidebar_button, "news-dot", news.is_some());
        self.sidebar.show_news(news);
    }

    pub fn close_overlay_sidebar(&self) {
        if self.outer.is_collapsed() {
            self.outer.set_show_sidebar(false);
        }
    }

    fn on_close(self: &Rc<Self>) -> glib::Propagation {
        if !app().jobs.borrow().is_empty() && app().windows.borrow().len() == 1 {
            let text = "Es laufen noch Dateivorgänge. Bereits Kopiertes bleibt erhalten.";
            confirm(self, "Vorgänge abbrechen?", text, "Abbrechen und schließen", || app().cancel_and_quit());
            return glib::Propagation::Stop;
        }
        let maximized = self.widget.is_maximized();
        let (width, height) = self.widget.default_size();
        set_pref(|p| {
            p.maximized = maximized;
            if !maximized {
                (p.width, p.height) = (width, height);
            }
        });
        save_prefs();
        if let Some(chooser) = &self.chooser {
            chooser.cancel();
        }
        self.browsers().iter().for_each(forget);
        self.sidebar.close();
        self.pathbar.close();
        self.strip.close();
        app().windows.borrow_mut().retain(|w| !Rc::ptr_eq(w, self));
        glib::Propagation::Proceed
    }

    // ---- Menüs

    pub fn background_menu(&self) -> gio::Menu {
        let Some(browser) = self.browser() else { return gio::Menu::new() };
        if browser.at("trash") {
            return menu(vec![vec![item("Papierkorb leeren …", "empty-trash")], vec![item("Alles auswählen", "select-all")]]);
        }
        let marked = app().bookmarks.contains(&browser.here());
        menu(vec![
            if browser.writable() { new_entries() } else { vec![] },
            vec![item("Einfügen", "paste"), item("Alles auswählen", "select-all")],
            vec![script_menu()],
            vec![
                item("Terminal hier öffnen", "terminal"),
                item_if(!always_shown(&browser.here()), if marked { UNPIN } else { PIN }, "bookmark"),
                item("Pfad eingeben", "edit-path"),
                item("Neu laden", "reload"),
            ],
            vec![item("Eigenschaften", "properties")],
        ])
    }

    pub fn selection_menu(&self, infos: &[gio::FileInfo]) -> gio::Menu {
        let Some(browser) = self.browser() else { return gio::Menu::new() };
        if browser.at("trash") {
            return menu(vec![
                vec![item("Wiederherstellen", "restore"), item("Endgültig löschen …", "delete")],
                vec![item("Eigenschaften", "properties")],
            ]);
        }
        let one = infos.len() == 1;
        let (folders, no_folders) = (infos.iter().all(is_dir), !infos.iter().any(is_dir));
        let archives = infos.iter().all(is_archive);
        let (native, paths) =
            (infos.iter().all(|i| real_file(i).is_native()), infos.iter().all(|i| real_file(i).path().is_some()));
        let elsewhere = browser.searching.get() || browser.at("recent");
        let new_bookmark = one && folders && !always_shown(&real_file(&infos[0]))
            && !app().bookmarks.contains(&real_file(&infos[0]));
        let colors = menu(vec![COLORS.iter().map(|(key, label, _)| item(label, &format!("color::{key}"))).collect()]);
        let due = day_menu("due", &[("Morgen", 1), ("In einer Woche", 7), ("In einem Monat", 30)], "Keine");
        let expire = day_menu("expire", &[("1 Tag", 1), ("1 Woche", 7), ("30 Tage", 30)], "Unbegrenzt");
        menu(vec![
            vec![
                item("Öffnen", "open"),
                item_if(no_folders, "Öffnen mit …", "open-with"),
                item_if(folders, "In neuem Tab öffnen", "open-tab"),
                item_if(folders, "In neuem Fenster öffnen", "open-window"),
                item_if(one && folders, "Terminal hier öffnen", "terminal"),
                item_if(one, "Vorschau", "preview"),
                item_if(one && elsewhere, "Im Ordner anzeigen", "reveal"),
            ],
            vec![
                item("Ausschneiden", "cut"),
                item("Kopieren", "copy"),
                item_if(one && folders, "In Ordner einfügen", "paste-into"),
                item("Pfad kopieren", "copy-path"),
            ],
            vec![
                item("Verschieben nach …", "move-to"),
                item("Kopieren nach …", "copy-to"),
                item("Duplizieren", "duplicate"),
                item("Verknüpfung erstellen", "link"),
                item("Neuer Ordner mit Auswahl …", "folder-with-selection"),
            ],
            vec![
                item("Umbenennen …", "rename"),
                Some(Entry::Menu("Farbe", colors)).filter(|_| folders && native),
            ],
            vec![
                item_if(paths, "Haftnotiz …", "note"),
                Some(Entry::Menu("Wiedervorlage", due)).filter(|_| paths),
                Some(Entry::Menu("Haltbarkeit", expire)).filter(|_| paths && no_folders),
            ],
            vec![
                item_if(archives, "Hier entpacken", "extract"),
                item_if(archives, "Entpacken nach …", "extract-to"),
                item("Komprimieren …", "compress"),
            ],
            vec![item_if(one && native && for_steam(&infos[0]), "Zu Steam hinzufügen", "add-to-steam"), script_menu()],
            vec![item_if(new_bookmark, PIN, "bookmark"), item("In den Papierkorb", "trash")],
            vec![item("Eigenschaften", "properties")],
        ])
    }

    // ---- Öffnen

    pub fn go(&self, file: &gio::File) {
        if let Some(browser) = self.browser() {
            browser.go(file);
        }
    }

    pub fn open_infos(self: &Rc<Self>, infos: &[gio::FileInfo]) {
        let Some(browser) = self.browser() else { return };
        let (folders, files): (Vec<_>, Vec<_>) = infos.iter().partition(|i| is_dir(i));
        if let ([folder], true) = (&folders[..], files.is_empty()) {
            return browser.go(&real_file(folder));
        }
        if let Some(chooser) = &self.chooser {
            return chooser.accept(self);
        }
        folders.iter().for_each(|info| self.add_tab(&real_file(info), false));
        if !files.is_empty() && browser.at("trash") {
            return self.toast("Stelle die Datei zuerst wieder her, um sie zu öffnen", false);
        }
        // je App ein Aufruf mit allen ihren Dateien
        let mut groups: Vec<(Option<gio::AppInfo>, Vec<gio::FileInfo>)> = vec![];
        for info in files {
            if info.file_type() == gio::FileType::SymbolicLink {
                self.toast("Das Ziel dieser Verknüpfung gibt es nicht mehr", false);
                continue;
            }
            let app = gio::AppInfo::default_for_type(&content_type(info), false);
            let id = |app: &Option<gio::AppInfo>| app.as_ref().and_then(|a| a.id());
            match groups.iter_mut().find(|(other, _)| id(other) == id(&app)) {
                Some((_, members)) => members.push(info.clone()),
                None => groups.push((app, vec![info.clone()])),
            }
        }
        for (app, members) in groups {
            match app {
                // sonst ginge für jedes Archiv ein neues Fenster auf
                Some(app) if app.id().is_some_and(|id| id == format!("{APP_ID}.desktop")) =>
                    self.extract_here(members.iter().map(real_file).collect()),
                Some(app) => self.launch(&app, &members),
                None => show_open_with(self, members),
            }
        }
    }

    pub fn launch(self: &Rc<Self>, app: &gio::AppInfo, infos: &[gio::FileInfo]) {
        let uris: Vec<_> = infos.iter().map(|i| real_file(i).uri()).collect();
        let uris: Vec<_> = uris.iter().map(|u| u.as_str()).collect();
        app.launch_uris_async(&uris, Some(&launch_context()), gio::Cancellable::NONE, glib::clone!(
            #[weak(rename_to = this)] self, move |result| if let Err(e) = result { this.report(&e) }));
    }

    pub fn connect_server(self: &Rc<Self>) {
        let question = Question {
            heading: "Server hinzufügen", label: "Verbinden", body: "Zum Beispiel smb://server/freigabe, \
                sftp://name@server/ordner, davs://server/pfad, ftp://server. Der Server bleibt danach in der Seitenleiste.", ..Default::default()
        };
        let problem = |text: &str| {
            let complete = text.trim().split_once("://").is_some_and(|(scheme, rest)| !scheme.is_empty() && !rest.is_empty());
            (!complete).then(String::new)
        };
        let done = glib::clone!(#[weak(rename_to = this)] self, move |text: Option<String>| {
            if let Some(text) = text {
                let file = gio::File::for_uri(text.trim());
                // eine Adresse mit Passwort darin nicht in die offen lesbare Lesezeichen-Datei schreiben
                let login = text.split("://").nth(1).and_then(|rest| rest.split('/').next()?.rsplit_once('@'));
                let secret = login.is_some_and(|(user, _)| user.contains(':'));
                if !file.is_native() && special(&file).is_none() && !secret && !app().bookmarks.contains(&file) {
                    app().bookmarks.add(&file);
                }
                this.go(&file);
            }
        });
        ask_text(self, question, problem, done);
    }

    fn choose_folder(
        self: &Rc<Self>, browser: &Browser, label: &str, done: impl FnOnce(&Rc<Self>, gio::File) + 'static,
    ) {
        let dialog = gtk::FileDialog::builder().title(format!("{label} nach")).accept_label(label).build();
        if browser.here().is_native() {
            dialog.set_initial_folder(Some(&browser.here()));
        }
        dialog.select_folder(Some(&self.widget), gio::Cancellable::NONE, glib::clone!(
            #[weak(rename_to = this)] self, move |folder| if let Ok(folder) = folder { done(&this, folder) }));
    }

    // ---- Dateiaktionen

    pub fn transfer(self: &Rc<Self>, files: Vec<gio::File>, dest: gio::File, moving: bool) {
        let Some(browser) = self.browser() else { return };
        let title = format!("{}: {}", if moving { "Verschieben" } else { "Kopieren" }, fmt_files(&files));
        let folder = dest.clone();
        let work = Work::new(move |j| j.transfer(&files, &dest, moving));
        app().run_job(self, &title, work, true, move |_, job| {
            let moved = job.moved.iter().map(|(_, new)| new);
            select_made(&browser, &folder, if moving { moved.collect() } else { job.created.iter().collect() });
        });
    }

    /// Vorgang im offenen Ordner, dessen Ergebnis danach markiert ist.
    pub fn created_job(self: &Rc<Self>, title: &str, work: Work) {
        if let Some(browser) = self.browser() {
            self.created_job_in(browser.here(), title, work);
        }
    }

    fn created_job_in(self: &Rc<Self>, folder: gio::File, title: &str, work: Work) {
        let Some(browser) = self.browser() else { return };
        app().run_job(self, title, work, true, move |_, job| {
            select_made(&browser, &folder, job.created.iter().collect());
        });
    }

    fn copy(&self, browser: &Browser, cut: bool) {
        let files = files(browser);
        app().set_clipboard(&files, cut);
        self.toast(&format!("{} {}", fmt_count(files.len()), if cut { "ausgeschnitten" } else { "kopiert" }), false);
    }

    /// Fragt nach dem Namen und legt den Ordner an, auf Wunsch gleich mit Inhalt.
    fn new_folder(self: &Rc<Self>, browser: &Browser, inside: Vec<gio::File>) {
        let parent = browser.here();
        let title = if inside.is_empty() { "Neuer Ordner" } else { "Neuer Ordner mit Auswahl" };
        let question = Question { heading: title, label: "Erstellen", ..Default::default() };
        let folder = parent.clone();
        let done = glib::clone!(#[weak(rename_to = this)] self, move |name: Option<String>| {
            let Some(name) = name else { return };
            this.created_job(title, Work::new(move |j| {
                let folder = j.make_folder(&parent, &name)?;
                j.transfer(&inside, &folder, true)
            }));
        });
        ask_text(self, question, move |name| name_problem(&folder, name, None), done);
    }

    fn new_document(self: &Rc<Self>, browser: &Rc<Browser>, template: &str) {
        let (parent, source) = (browser.here(), (!template.is_empty()).then(|| gio::File::for_path(template)));
        let name = source.as_ref().map_or("Neue Datei.txt".into(), name_of);
        let question = Question {
            heading: "Neues Dokument", value: &name, label: "Erstellen", select: Some(stem_length(&name, false)),
            ..Default::default()
        };
        let folder = parent.clone();
        let done = glib::clone!(#[weak(rename_to = this)] self, move |name: Option<String>| {
            let Some(name) = name else { return };
            this.created_job("Neues Dokument", Work::new(move |j| j.make_file(&parent, &name, source.as_ref())));
        });
        ask_text(self, question, move |name| name_problem(&folder, name, None), done);
    }

    fn rename(self: &Rc<Self>, browser: &Rc<Browser>) {
        let infos = browser.selected();
        let browser = browser.clone();
        let start = glib::clone!(#[weak(rename_to = this)] self, move |pairs: Vec<(gio::File, String)>| {
            let browser = browser.clone();
            app().run_job(&this, "Umbenennen", Work::new(move |j| j.rename(&pairs)), true, move |_, job| {
                browser.select_files(&job.renamed.iter().map(|(_, new)| new.clone()).collect::<Vec<_>>());
            });
        });
        let [info] = &infos[..] else { return show_batch_rename(self, &infos, start) };
        let file = real_file(info);
        let (Some(folder), name) = (file.parent(), name_of(&file)) else { return };
        let question = Question {
            heading: if is_dir(info) { "Ordner umbenennen" } else { "Datei umbenennen" }, value: &name,
            label: "Umbenennen", select: Some(stem_length(&name, is_dir(info))), ..Default::default()
        };
        let current = name.clone();
        ask_text(self, question, move |text| name_problem(&folder, text, Some(&current)), move |text| {
            if let Some(text) = text {
                start(vec![(file, text)]);
            }
        });
    }

    fn note(&self, browser: &Browser) {
        let paths = paths(browser);
        let title = if paths.len() == 1 { "Haftnotiz".into() } else { format!("Haftnotiz für {}", fmt_count(paths.len())) };
        let old = app().marks.borrow().get(paths.first().map(|p| p.as_path())).and_then(|e| e.note.clone());
        ask_note(self, &title, &old.unwrap_or_default(), move |text| {
            app().change_marks(|marks| marks.set_note(&paths, text));
        });
    }

    fn set_day(self: &Rc<Self>, browser: &Browser, key: Key, choice: &str) {
        let paths = paths(browser);
        let apply = glib::clone!(#[weak(rename_to = this)] self, move |day: Option<Day>| {
            let done = app().change_marks(|marks| marks.set_day(&paths, key, day.as_ref()));
            if let Some(day) = day.filter(|_| done) {
                let day = full_date(&day);
                this.toast(&if key == Key::Due {
                    format!("Liegt am {day} auf der Übersicht")
                } else {
                    format!("Wandert am {day} in den Papierkorb")
                }, false);
            }
        });
        match (choice, choice.parse()) {
            (_, Ok(days)) => apply(Some(plus(&today(), days))),
            ("none", _) => apply(None),
            _ if key == Key::Due => ask_day(self, "Wiedervorlage",
                "Wann soll das wieder auf der Übersicht liegen?", move |day| apply(Some(day))),
            _ => ask_day(self, "Haltbarkeit",
                "Ab diesem Tag kommt die Datei in den Papierkorb.", move |day| apply(Some(day))),
        }
    }

    fn set_color(self: &Rc<Self>, browser: &Rc<Browser>, color: &str) {
        for info in browser.selected() {
            let set = real_file(&info)
                .set_attribute_string(COLOR_KEY, color, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE);
            match set {
                Ok(()) => info.set_attribute_string(COLOR_KEY, color),
                Err(e) => self.toast(e.message(), false),
            }
        }
        app().browsers().iter().for_each(|b| b.redraw());
        app().windows().iter().for_each(|w| w.sidebar.rebuild());
    }

    fn compress(self: &Rc<Self>, browser: &Browser) {
        let (infos, parent) = (browser.selected(), browser.here());
        let files: Vec<_> = infos.iter().map(real_file).collect();
        let name = match &files[..] {
            [file] => split_name(&name_of(file), is_dir(&infos[0])).0.to_string(),
            _ => "Archiv".into(),
        };
        show_compress(self, parent.clone(), &name, glib::clone!(
            #[weak(rename_to = this)] self, move |name, ext, password| {
                let (files, parent, stem) = (files.clone(), parent.clone(), name.to_string());
                this.created_job(&format!("Archiv: {name}{ext}"), Work::new(move |j| {
                    j.compress(&files, &parent, &stem, ext, password.as_deref())
                }));
            }));
    }

    /// Entpackt jedes Archiv in den Ordner, in dem es liegt.
    pub fn extract_here(self: &Rc<Self>, files: Vec<gio::File>) {
        for file in files {
            if let Some(folder) = file.parent() {
                self.extract(vec![file], folder);
            }
        }
    }

    fn extract(self: &Rc<Self>, files: Vec<gio::File>, dest: gio::File) {
        let id = self.widget.id();
        for file in files {
            let (name, dest) = (name_of(&file), dest.clone());
            self.created_job_in(dest.clone(), &format!("Entpacken: {name}"), Work::new(move |j| {
                let (name, stop) = (name.clone(), j.progress.cancellable.clone());
                j.extract(&file, &dest, move || {
                    let body = format!("„{name}“ ist verschlüsselt.");
                    ask_in_main(&stop, move |answer| if let Some(window) = app().parent_for(id) {
                        let question = Question {
                            heading: "Passwort erforderlich", body: &body, label: "Entpacken", password: true,
                            ..Default::default()
                        };
                        ask_text(&window, question, not_empty, answer);
                    }).flatten()
                })
            }));
        }
    }

    pub fn trash(self: &Rc<Self>, files: Vec<gio::File>) {
        app().run_job(self, "In den Papierkorb", Work::new(move |j| j.trash(&files)), true, |window, job| {
            if !job.trashed.is_empty() {
                window.toast(&format!("{} im Papierkorb", fmt_files(&job.trashed)), true);
            }
        });
    }

    pub fn ask_delete(self: &Rc<Self>, files: Vec<gio::File>, reason: &str) {
        let (name, window) = (fmt_files(&files), self.clone());
        let body = format!("{reason}Das lässt sich nicht rückgängig machen.");
        confirm(self, &format!("{name} endgültig löschen?"), &body, "Löschen", move || {
            app().run_job(&window, &format!("Löschen: {name}"), Work::new(move |j| j.delete(&files)), true, |_, _| ());
        });
    }

    fn bookmark(&self, browser: &Browser) {
        let file = chosen_folder(browser);
        if special(&file).is_some() {
            return;
        }
        if always_shown(&file) {
            return self.toast(&format!("„{}“ steht schon in der Seitenleiste", location_name(&file)), false);
        }
        if app().bookmarks.contains(&file) {
            app().bookmarks.remove(&file.uri());
            self.toast("Von der Seitenleiste gelöst", false);
        } else {
            app().bookmarks.add(&file);
            self.toast("An die Seitenleiste angeheftet", false);
        }
    }

    pub fn show_properties_of(self: &Rc<Self>, file: &gio::File) {
        let file = file.clone();
        background(move || query(&file), glib::clone!(#[weak(rename_to = this)] self, move |info| match info {
            Ok(info) => show_properties(&this, &[info]),
            Err(e) => this.report(&e),
        }));
    }

    /// Meldung am unteren Rand, auf Wunsch mit „Rückgängig“.
    pub fn toast(&self, text: &str, undo: bool) {
        let toast = adw::Toast::builder().title(escape(text)).timeout(if undo { 6 } else { 3 }).build();
        if undo {
            toast.set_button_label(Some("Rückgängig"));
            toast.set_action_name(Some("win.undo"));
        }
        self.toasts.add_toast(toast);
    }

    /// Zeigt einen Fehler, außer GIO hat ihn schon selbst gezeigt.
    pub fn report(&self, error: &glib::Error) {
        if !error.matches(gio::IOErrorEnum::FailedHandled) {
            self.toast(error.message(), false);
        }
    }
}

fn forget(browser: &Rc<Browser>) {
    browser.close();
    app().browsers.borrow_mut().retain(|b| !Rc::ptr_eq(b, browser));
}

fn paths(browser: &Browser) -> Vec<PathBuf> {
    files(browser).iter().filter_map(|f| f.path()).collect()
}

/// Zeichen im Namen ohne Endung.
fn stem_length(name: &str, is_dir: bool) -> i32 {
    split_name(name, is_dir).0.chars().count() as i32
}

/// Markiert Neues, wenn sein Ordner noch offen ist.
fn select_made(browser: &Rc<Browser>, folder: &gio::File, made: Vec<&gio::File>) {
    let made: Vec<_> = made.into_iter().filter(|f| f.parent().is_some_and(|p| p.equal(folder))).cloned().collect();
    if !browser.loaded.get() {
        browser.navigate(folder, true, made); // neues Fenster, dessen Ordner noch lädt
    } else if browser.here().equal(folder) {
        browser.select_files(&made);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_and_help_entry_names_an_action() {
        let known = |name: &str| {
            let name = name.split("::").next().unwrap();
            name == "menu" || STATES.contains(&name) || ACTIONS.iter().any(|(n, _)| *n == name)
        };
        let help = SHORTCUT_HELP.iter().flat_map(|(_, items)| items.iter().map(|(_, name)| *name));
        help.clone().for_each(|name| assert!(key_for(name).is_some(), "{name}"));
        let keys = APP_KEYS.iter().map(|(name, _)| *name).chain(VIEW_KEYS.iter().map(|(_, name)| *name));
        keys.chain(help).for_each(|name| assert!(known(name), "{name}"));
    }
}
