//! Ein Tab: Ordnerinhalt als Raster oder Liste mit Suche, Auswahl, Ziehen und Ablegen.

use crate::app::{App, app};
use crate::folder::{Event, Folder};
use crate::ops::{Sendable, children};
use crate::start::Start;
use crate::thumbs::{Thumb, in_pool};
use crate::timeline::Timeline;
use crate::util::*;
use crate::window::Window;
use futures_util::StreamExt;
use gio::{FileQueryInfoFlags as Flags, IOErrorEnum};
use gtk::{gdk, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const DATES: [(&str, i64); 5] =
    [("Jederzeit", 0), ("Heute", 1), ("Letzte 7 Tage", 7), ("Letzte 30 Tage", 30), ("Letztes Jahr", 365)];
const MAX_RESULTS: usize = 10_000;
const CONTENT_LIMIT: u64 = 5_000_000;

/// Tasten, die nur in der Dateiansicht gelten und Textfeldern nichts wegnehmen dürfen.
pub const VIEW_KEYS: [(&str, &str); 24] = [
    ("<Control>c", "copy"), ("<Control>x", "cut"), ("<Control>v", "paste"), ("<Control>a", "select-all"),
    ("<Control><Shift>i", "invert"), ("Delete", "trash"), ("<Shift>Delete", "delete"), ("F2", "rename"),
    ("Return", "open"), ("KP_Enter", "open"), ("<Control>Return", "open-tab"), ("<Shift>Return", "open-window"),
    ("space", "preview"), ("<Control>i", "properties"), ("<Alt>Return", "properties"), ("<Control>m", "link"),
    ("<Control><Shift>c", "copy-path"), ("<Control>e", "note"), ("<Control>z", "undo"),
    ("<Control><Shift>z", "redo"), ("BackSpace", "up"), ("Menu", "menu"), ("<Shift>F10", "menu"),
    ("<Alt>Down", "open"),
];

/// Wählbare Spalten der Liste.
pub const COLUMNS: [(&str, &str); 5] =
    [("size", "Größe"), ("type", "Typ"), ("mtime", "Geändert"), ("owner", "Eigentümer"), ("mode", "Rechte")];

fn column_text(key: &str, info: &gio::FileInfo) -> String {
    match key {
        "size" if is_dir(info) => String::new(),
        "size" => fmt_size(info_size(info)),
        "type" => type_label(info),
        "mtime" => fmt_date(mtime(info)),
        "owner" => info.attribute_string("owner::user").unwrap_or_default().into(),
        "mode" => fmt_mode(info.attribute_uint32("unix::mode")),
        _ => {
            let original = info.attribute_file_path("trash::orig-path").map(gio::File::for_path);
            fmt_folder(original.unwrap_or_else(|| real_file(info)).parent())
        }
    }
}

/// „drwxr-xr-x“ wie bei ls
fn fmt_mode(mode: u32) -> String {
    if mode == 0 {
        return String::new();
    }
    let kind = match mode >> 12 { 4 => 'd', 10 => 'l', 6 => 'b', 2 => 'c', 1 => 'p', 12 => 's', _ => '-' };
    let special = |bit: u32, exec: u32, letter: char| match (mode & bit != 0, mode & exec != 0) {
        (true, true) => letter,
        (true, false) => letter.to_ascii_uppercase(),
        (false, true) => 'x',
        _ => '-',
    };
    let flag = |bit: u32, letter: char| if mode & bit != 0 { letter } else { '-' };
    [kind, flag(0o400, 'r'), flag(0o200, 'w'), special(0o4000, 0o100, 's'), flag(0o40, 'r'), flag(0o20, 'w'),
        special(0o2000, 0o10, 's'), flag(4, 'r'), flag(2, 'w'), special(0o1000, 1, 't')].into_iter().collect()
}

enum Kind {
    Icon { grid: bool, thumb: Thumb, caption: gtk::Label },
    Text(&'static str),
}

/// Eine Zelle der Ansicht. GTK verwendet sie für wechselnde Dateien wieder.
struct CellView {
    widget: gtk::Box,
    item: glib::WeakRef<gtk::ListItem>,
    label: gtk::Label,
    kind: Kind,
}

impl CellView {
    fn new(key: &'static str, item: &gtk::ListItem) -> Rc<Self> {
        let (grid, icon) = (key == "grid", key == "grid" || key == "name");
        let label = gtk::Label::builder().xalign(0.0).build();
        let caption = gtk::Label::builder().xalign(0.0).ellipsize(pango::EllipsizeMode::End)
            .css_classes(["caption", "dim-label", "numeric"]).build();
        let widget = gtk::Box::default();
        let kind = if icon {
            let thumb = if grid {
                Thumb::tile(48, glib::clone!(#[weak] caption, move |n| caption.set_text(&fmt_count(n))))
            } else {
                Thumb::new(48)
            };
            widget.append(&thumb.canvas);
            Kind::Icon { grid, thumb, caption: caption.clone() }
        } else {
            Kind::Text(key)
        };
        widget.append(&label);
        if grid {
            widget.set_orientation(gtk::Orientation::Vertical);
            widget.add_css_class("icon-cell");
            widget.set_halign(gtk::Align::Center);
            widget.set_valign(gtk::Align::Start);
            label.set_wrap(true);
            label.set_wrap_mode(pango::WrapMode::WordChar);
            label.set_lines(2);
            label.set_ellipsize(pango::EllipsizeMode::End);
            label.set_max_width_chars(1);
            label.set_margin_top(8);
            widget.append(&caption);
        } else {
            label.set_hexpand(true);
            if icon {
                widget.set_spacing(10);
                widget.add_css_class("name-cell");
                label.set_ellipsize(pango::EllipsizeMode::Middle);
            } else {
                label.set_css_classes(&["dim-label", "numeric"]);
                label.set_ellipsize(pango::EllipsizeMode::End);
            }
        }
        Rc::new(Self { widget, item: item.downgrade(), label, kind })
    }

    fn info(&self) -> Option<gio::FileInfo> {
        self.item.upgrade()?.item().and_downcast()
    }

    fn thumb(&self) -> Option<&Thumb> {
        if let Kind::Icon { thumb, .. } = &self.kind { Some(thumb) } else { None }
    }

    fn resize(&self) {
        if let Kind::Icon { grid, thumb, .. } = &self.kind {
            thumb.set_size(pref(|p| if *grid { GRID_SIZES[p.grid_zoom] } else { LIST_SIZES[p.list_zoom] }));
        }
    }

    fn bind(self: &Rc<Self>) {
        let (Some(item), Some(info)) = (self.item.upgrade(), self.info()) else { return };
        match &self.kind {
            Kind::Icon { grid, thumb, caption } => {
                let name = info.display_name();
                item.set_accessible_label(&name);
                self.resize();
                self.label.set_text(&name);
                self.widget.set_tooltip_text((name.chars().count() > 18).then_some(&name));
                if *grid {
                    caption.set_text(&if is_dir(&info) { "Ordner".into() } else { fmt_size(info_size(&info)) });
                }
                thumb.set_info(&info);
                self.refresh_cut();
            }
            Kind::Text(key) => {
                self.label.set_text(&column_text(key, &info));
                if *key == "size" && is_dir(&info) && info_file(&info).is_native() {
                    self.count(info);
                }
            }
        }
    }

    /// Zeigt in der Spalte „Größe“ bei Ordnern die Anzahl der Einträge.
    fn count(self: &Rc<Self>, info: gio::FileInfo) {
        let Some(path) = real_file(&info).path() else { return };
        let hidden = pref(|p| p.show_hidden);
        in_pool(move || {
            let names = std::fs::read_dir(path).ok()?.flatten().map(|e| e.file_name());
            Some(names.filter(|n| hidden || !n.as_encoded_bytes().starts_with(b".")).count())
        }, glib::clone!(#[weak(rename_to = this)] self, move |count: Option<usize>| {
            if let Some(count) = count.filter(|_| this.info() == Some(info)) {
                this.label.set_text(&fmt_count(count));
            }
        }));
    }

    fn refresh_cut(&self) {
        if let (Kind::Icon { .. }, Some(info)) = (&self.kind, self.info()) {
            let cut = app().cut_uris.borrow().contains(&info_file(&info).uri());
            self.widget.set_opacity(if cut { 0.45 } else { 1.0 });
        }
    }
}

pub struct Browser {
    pub widget: adw::Bin,
    pub location: RefCell<gio::File>,
    pub location_info: RefCell<Option<gio::FileInfo>>,
    pub loaded: Cell<bool>,
    pub back: RefCell<Vec<gio::File>>,
    pub forward: RefCell<Vec<gio::File>>,
    cells: RefCell<HashMap<gtk::Widget, Rc<CellView>>>,
    pending_select: RefCell<HashSet<glib::GString>>,
    pending_focus: Cell<bool>,
    /// Zählt Navigationen, damit verspätete Antworten verfallen
    token: Cell<u64>,
    error: RefCell<Option<glib::Error>>,
    search_cancel: RefCell<gio::Cancellable>,
    pub searching: Cell<bool>,
    search_running: Cell<bool>,
    selection_queued: Cell<bool>,
    timeline_queued: Cell<bool>,
    applying_sort: Cell<bool>,

    pub folder: Rc<Folder>,
    filter: gtk::CustomFilter,
    /// Dateitypen, nach denen eine andere App fragt; Ordner bleiben sichtbar
    only: Rc<RefCell<Option<gtk::FileFilter>>>,
    pub timeline: Rc<Timeline>,
    pub filtered: gtk::FilterListModel,
    pub sorted: gtk::SortListModel,
    pub selection: gtk::MultiSelection,
    grid: gtk::GridView,
    list: gtk::ColumnView,
    columns: Vec<(&'static str, gtk::ColumnViewColumn)>,
    factories: Vec<(&'static str, gtk::SignalListItemFactory)>,
    name_sorter: gtk::StringSorter,
    folder_sorter: gtk::NumericSorter,

    pub entry: gtk::SearchEntry,
    kind: gtk::DropDown,
    date: gtk::DropDown,
    in_content: gtk::ToggleButton,
    pub search_bar: gtk::SearchBar,
    pub stack: gtk::Stack,
    status: adw::StatusPage,
    status_button: gtk::Button,
    status_action: RefCell<Option<Rc<dyn Fn(&Rc<Browser>)>>>,
    start: Rc<Start>,
    banner: adw::Banner,
    summary: gtk::Label,
    normal_buttons: Vec<gtk::Button>,
    trash_buttons: Vec<gtk::Button>,
    more: gtk::MenuButton,
    action_bar: gtk::Revealer,
    popover: gtk::PopoverMenu,
    highlighted: RefCell<Option<gtk::Box>>,
    drag_info: RefCell<Option<gio::FileInfo>>,
}

fn not_hidden(info: &gio::FileInfo) -> bool {
    pref(|p| p.show_hidden) || !(info.boolean("standard::is-hidden") || info.boolean("standard::is-backup"))
}

const NO_PARAMETERS: [gtk::Expression; 0] = [];

fn text_sorter(text: impl Fn(&gio::FileInfo) -> String + Send + Sync + 'static) -> gtk::StringSorter {
    let closure = glib::closure!(move |info: gio::FileInfo| text(&info));
    let sorter = gtk::StringSorter::new(Some(gtk::ClosureExpression::new::<String>(NO_PARAMETERS, closure)));
    sorter.set_collation(gtk::Collation::Filename);
    sorter
}

fn number_sorter(number: impl Fn(&gio::FileInfo) -> i64 + Send + Sync + 'static) -> gtk::NumericSorter {
    let closure = glib::closure!(move |info: gio::FileInfo| number(&info));
    gtk::NumericSorter::new(Some(gtk::ClosureExpression::new::<i64>(NO_PARAMETERS, closure)))
}

fn scrolled(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder().child(child).build()
}

impl Browser {
    pub fn new() -> Rc<Self> {
        let folder = Folder::new();
        let timeline = Timeline::new();
        let only = Rc::<RefCell<Option<gtk::FileFilter>>>::default();
        let filter = gtk::CustomFilter::new(glib::clone!(#[weak] timeline, #[strong] only, #[upgrade_or] true, move |item| {
            let info = item.downcast_ref::<gio::FileInfo>().unwrap();
            only.borrow().as_ref().is_none_or(|only| is_dir(info) || only.match_(info)) && not_hidden(info) && (timeline.range.get().is_none() || timeline.contains(mtime(info) as f64))
        }));
        let filtered = gtk::FilterListModel::new(Some(folder.store.clone()), Some(filter.clone()));
        let sorted = gtk::SortListModel::builder().model(&filtered).incremental(true).build();
        let selection = gtk::MultiSelection::new(Some(sorted.clone()));

        let mut factories = vec![("grid", gtk::SignalListItemFactory::new())];
        let label = [gtk::accessible::Property::Label("Dateien")];
        let grid = gtk::GridView::builder().factory(&factories[0].1).max_columns(30).enable_rubberband(true)
            .css_classes(["files"]).build();
        grid.update_property(&label);
        let list = gtk::ColumnView::builder().enable_rubberband(true).css_classes(["files"]).reorderable(false).build();
        list.update_property(&label);

        let name_sorter = text_sorter(|info| info.display_name().into());
        let folder_sorter = number_sorter(|info| !is_dir(info) as i64);
        let menu = gio::Menu::new();
        for (key, label) in COLUMNS {
            menu.append(Some(label), Some(&format!("win.column-{key}")));
        }
        let mut columns = vec![];
        for (key, title) in [("name", "Name"), ("place", "Ort")].into_iter().chain(COLUMNS) {
            let factory = gtk::SignalListItemFactory::new();
            let sorter: Option<gtk::Sorter> = match key {
                "name" => Some(name_sorter.clone().upcast()),
                "size" => Some(number_sorter(|i| if is_dir(i) { 0 } else { info_size(i) as i64 }).upcast()),
                "type" => Some(text_sorter(type_label).upcast()),
                "mtime" => Some(number_sorter(mtime).upcast()),
                _ => None,
            };
            let width = match key { "size" | "mode" => 120, "type" => 190, "mtime" => 150, "owner" => 110,
                "place" => 220, _ => -1 };
            let column = gtk::ColumnViewColumn::builder().title(title).factory(&factory).resizable(true)
                .expand(key == "name").fixed_width(width).header_menu(&menu).build();
            column.set_sorter(sorter.as_ref());
            list.append_column(&column);
            factories.push((key, factory));
            columns.push((key, column));
        }

        let entry = gtk::SearchEntry::builder().hexpand(true).search_delay(200).build();
        let kinds: Vec<_> = std::iter::once("Alle Typen").chain(KINDS.map(|(name, _)| name)).collect();
        let kind = gtk::DropDown::from_strings(&kinds);
        kind.set_tooltip_text(Some("Nach Dateityp filtern"));
        let date = gtk::DropDown::from_strings(&DATES.map(|(name, _)| name));
        date.set_tooltip_text(Some("Nach Änderungsdatum filtern"));
        let in_content = gtk::ToggleButton::builder().icon_name("text-x-generic-symbolic")
            .tooltip_text("Auch den Inhalt von Textdateien durchsuchen").build();
        let search_box = gtk::Box::builder().spacing(6).build();
        search_box.append(&entry);
        search_box.append(&kind);
        search_box.append(&date);
        search_box.append(&in_content);
        let clamp = adw::Clamp::builder().child(&search_box).maximum_size(760).hexpand(true).build();
        let search_bar = gtk::SearchBar::builder().child(&clamp).build();
        search_bar.connect_entry(&entry);

        let status = adw::StatusPage::new();
        let status_button = gtk::Button::builder().halign(gtk::Align::Center).css_classes(["pill"]).build();
        status.set_child(Some(&status_button));
        let start = Start::new();
        let spinner = adw::Spinner::builder().halign(gtk::Align::Center).valign(gtk::Align::Center)
            .width_request(48).height_request(48).build();
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&scrolled(&grid), Some("grid"));
        stack.add_named(&scrolled(&list), Some("list"));
        stack.add_named(&status, Some("status"));
        stack.add_named(&start.widget, Some("start"));
        stack.add_named(&spinner, Some("loading"));

        // Schwebende Leiste mit den häufigsten Aktionen für die Auswahl
        let bar = gtk::Box::builder().css_classes(["action-bar"]).spacing(3).build();
        let summary = gtk::Label::builder().css_classes(["numeric"]).ellipsize(pango::EllipsizeMode::Middle)
            .max_width_chars(34).margin_start(9).margin_end(9).build();
        bar.append(&summary);
        let button = |icon: &str, name: &str, tip: &str| {
            let button = gtk::Button::builder().icon_name(icon).tooltip_text(tip).action_name(format!("win.{name}"))
                .focus_on_click(false).css_classes(["flat", "circular"]).build();
            bar.append(&button);
            button
        };
        let normal_buttons = vec![
            button("view-reveal-symbolic", "preview", "Vorschau (Leertaste)"),
            button("edit-copy-symbolic", "copy", "Kopieren (Strg+C)"),
            button("edit-cut-symbolic", "cut", "Ausschneiden (Strg+X)"),
            button("document-edit-symbolic", "rename", "Umbenennen (F2)"),
            button("user-trash-symbolic", "trash", "In den Papierkorb (Entf)"),
        ];
        let trash_buttons = vec![
            button("edit-undo-symbolic", "restore", "Wiederherstellen"),
            button("edit-delete-symbolic", "delete", "Endgültig löschen"),
        ];
        let more = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text("Weitere Aktionen")
            .direction(gtk::ArrowType::Up).css_classes(["flat", "circular"]).build();
        bar.append(&more);
        let action_bar = gtk::Revealer::builder().child(&bar).transition_type(gtk::RevealerTransitionType::SlideUp)
            .halign(gtk::Align::Center).valign(gtk::Align::End).visible(false).build();
        action_bar.connect_child_revealed_notify(|r| r.set_visible(r.reveals_child() || r.is_child_revealed()));

        let overlay = gtk::Overlay::builder().child(&stack).build();
        overlay.add_overlay(&action_bar);
        let banner = adw::Banner::builder().title("Der Papierkorb belegt weiterhin Speicherplatz.")
            .button_label("Papierkorb leeren …").action_name("win.empty-trash").build();
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
        content.append(&search_bar);
        content.append(&banner);
        content.append(&timeline.widget);
        content.append(&overlay);
        let popover = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_parent(&stack);

        let this = Rc::new(Self {
            widget: adw::Bin::builder().child(&content).css_classes(["view"]).build(),
            location: RefCell::new(start_page()), location_info: RefCell::default(), loaded: Cell::default(),
            back: RefCell::default(), forward: RefCell::default(), cells: RefCell::default(),
            pending_select: RefCell::default(), pending_focus: Cell::default(), token: Cell::default(),
            error: RefCell::default(), search_cancel: RefCell::default(), searching: Cell::default(),
            search_running: Cell::default(), selection_queued: Cell::default(), timeline_queued: Cell::default(),
            applying_sort: Cell::default(), folder, filter, only, timeline, filtered, sorted, selection, grid, list, columns,
            factories, name_sorter, folder_sorter, entry, kind, date, in_content, search_bar, stack, status,
            status_button, status_action: RefCell::default(), start, banner, summary, normal_buttons, trash_buttons,
            more, action_bar, popover, highlighted: RefCell::default(), drag_info: RefCell::default(),
        });
        this.start.set_browser(&this);
        this.connect();
        this.connect_input();
        this.apply_prefs();
        this
    }

    pub fn window(&self) -> Option<Rc<Window>> {
        app().window_of(&self.widget)
    }

    fn activate(&self, action: &str) {
        let _ = self.widget.activate_action(&format!("win.{action}"), None);
    }

    pub fn at(&self, scheme: &str) -> bool {
        self.location.borrow().has_uri_scheme(scheme)
    }

    pub fn here(&self) -> gio::File {
        self.location.borrow().clone()
    }

    // ---- Verdrahtung

    fn connect(self: &Rc<Self>) {
        self.folder.connect(glib::clone!(#[weak(rename_to = this)] self, move |event| match event {
            Event::State => this.update_state(),
            Event::Gone(unmounted) => this.on_gone(unmounted),
            Event::Replaced(uris) => {
                // Erneuerte Einträge verlieren ihre Auswahl; hier wird sie vorgemerkt
                let selected: HashSet<_> = this.selected().iter().map(|i| info_file(i).uri()).collect();
                this.pending_select.borrow_mut().extend(uris.into_iter().filter(|u| selected.contains(u)));
            }
        }));
        self.timeline.connect_range(glib::clone!(#[weak(rename_to = this)] self, move || {
            this.filter.changed(gtk::FilterChange::Different);
        }));
        // Auswahl erst im Leerlauf ändern: GTK stürzt ab, wenn das während items-changed passiert
        self.selection.connect_items_changed(glib::clone!(#[weak(rename_to = this)] self, move |_, _, _, _| {
            this.update_state();
            this.queue_selection();
        }));
        self.selection.connect_selection_changed(glib::clone!(
            #[weak(rename_to = this)] self, move |_, _, _| this.queue_selection()));

        for (key, factory) in &self.factories {
            let key = *key;
            let cell_of = |item: &glib::Object| -> Option<(gtk::ListItem, gtk::Widget)> {
                let item = item.downcast_ref::<gtk::ListItem>()?;
                Some((item.clone(), item.child()?))
            };
            factory.connect_setup(glib::clone!(#[weak(rename_to = this)] self, move |_, item| {
                let item = item.downcast_ref::<gtk::ListItem>().unwrap();
                let cell = CellView::new(key, item);
                item.set_child(Some(&cell.widget));
                this.cells.borrow_mut().insert(cell.widget.clone().upcast(), cell);
            }));
            factory.connect_bind(glib::clone!(#[weak(rename_to = this)] self, move |_, item| {
                let cell = cell_of(item).and_then(|(_, child)| this.cells.borrow().get(&child).cloned());
                if let Some(cell) = cell {
                    cell.bind();
                }
            }));
            factory.connect_unbind(glib::clone!(#[weak(rename_to = this)] self, move |_, item| {
                let cell = cell_of(item).and_then(|(_, child)| this.cells.borrow().get(&child).cloned());
                if let Some(thumb) = cell.as_ref().and_then(|c| c.thumb()) {
                    thumb.clear();
                }
            }));
            factory.connect_teardown(glib::clone!(#[weak(rename_to = this)] self, move |_, item| {
                if let Some((item, child)) = cell_of(item) {
                    this.cells.borrow_mut().remove(&child);
                    item.set_child(None::<&gtk::Widget>);
                }
            }));
        }
        if let Some(sorter) = self.list.sorter() {
            sorter.connect_changed(glib::clone!(
                #[weak(rename_to = this)] self, move |sorter, _| this.on_sorter_changed(sorter)));
        }

        self.search_bar.connect_search_mode_enabled_notify(glib::clone!(
            #[weak(rename_to = this)] self, move |_| this.on_search_mode()));
        self.entry.connect_search_changed(glib::clone!(#[weak(rename_to = this)] self, move |_| this.start_search()));
        self.entry.connect_activate(glib::clone!(#[weak(rename_to = this)] self, move |_| this.focus_view()));
        self.entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = this)] self, move |_| this.search_bar.set_search_mode(false)));
        for dropdown in [&self.kind, &self.date] {
            dropdown.connect_selected_notify(glib::clone!(
                #[weak(rename_to = this)] self, move |_| this.start_search()));
        }
        self.in_content.connect_toggled(glib::clone!(#[weak(rename_to = this)] self, move |_| this.start_search()));
        self.status_button.connect_clicked(glib::clone!(#[weak(rename_to = this)] self, move |_| {
            let action = this.status_action.borrow().clone();
            if let Some(action) = action {
                action(&this);
            }
        }));
        self.more.set_create_popup_func(glib::clone!(#[weak(rename_to = this)] self, move |button| {
            if let Some(window) = this.window() {
                button.set_menu_model(Some(&window.selection_menu(&this.selected())));
            }
        }));
    }

    fn connect_input(self: &Rc<Self>) {
        const CAPTURE: gtk::PropagationPhase = gtk::PropagationPhase::Capture;
        let keys = gtk::ShortcutController::new();
        keys.set_propagation_phase(CAPTURE);
        for (trigger, name) in VIEW_KEYS {
            let action = gtk::CallbackAction::new(glib::clone!(
                #[weak(rename_to = this)] self, #[upgrade_or] glib::Propagation::Proceed,
                move |_, _| this.on_shortcut(name)));
            keys.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(trigger), Some(action)));
        }
        self.stack.add_controller(keys);
        self.search_bar.set_key_capture_widget(Some(&self.stack));

        let click = gtk::GestureClick::builder().button(0).propagation_phase(CAPTURE).build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = this)] self, move |gesture, _, x, y| this.on_pressed(gesture, x, y)));
        self.stack.add_controller(click);
        let long_press = gtk::GestureLongPress::builder().touch_only(true).propagation_phase(CAPTURE).build();
        long_press.connect_pressed(glib::clone!(
            #[weak(rename_to = this)] self, move |_, x, y| this.show_menu(Some((x, y)))));
        self.stack.add_controller(long_press);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        scroll.set_propagation_phase(CAPTURE);
        scroll.connect_scroll(glib::clone!(
            #[weak(rename_to = this)] self, #[upgrade_or] glib::Propagation::Proceed, move |scroll, _, dy| {
                if !scroll.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) || dy == 0.0 {
                    return glib::Propagation::Proceed;
                }
                this.activate(if dy < 0.0 { "zoom-in" } else { "zoom-out" });
                glib::Propagation::Stop
            }));
        self.stack.add_controller(scroll);

        let actions = gdk::DragAction::COPY | gdk::DragAction::MOVE | gdk::DragAction::LINK;
        let source = gtk::DragSource::builder().actions(actions).propagation_phase(CAPTURE).build();
        source.connect_prepare(glib::clone!(
            #[weak(rename_to = this)] self, #[upgrade_or] None, move |source, x, y| this.on_drag_prepare(source, x, y)));
        source.connect_drag_begin(glib::clone!(#[weak(rename_to = this)] self, move |_, drag| this.on_drag_begin(drag)));
        source.connect_drag_end(glib::clone!(#[weak(rename_to = this)] self, move |_, _, _| {
            app().drag_files.take();
            this.highlight(None);
        }));
        self.stack.add_controller(source);

        let target = gtk::DropTarget::new(gdk::FileList::static_type(), actions);
        target.set_preload(true);
        target.connect_motion(glib::clone!(
            #[weak(rename_to = this)] self, #[upgrade_or] gdk::DragAction::empty(), move |target, x, y| {
                let (folder, cell) = this.drop_folder(x, y);
                let action = app().drop_action(target, folder.as_ref());
                this.highlight(cell.filter(|_| !action.is_empty()));
                action
            }));
        target.connect_leave(glib::clone!(#[weak(rename_to = this)] self, move |_| this.highlight(None)));
        target.connect_drop(glib::clone!(
            #[weak(rename_to = this)] self, #[upgrade_or] false, move |target, value, x, y| {
                let (folder, _) = this.drop_folder(x, y);
                this.highlight(None);
                match (this.window(), folder) {
                    (Some(window), Some(folder)) => app().drop_files(&window, target, value, &folder),
                    _ => false,
                }
            }));
        self.stack.add_controller(target);

        self.grid.connect_activate(glib::clone!(#[weak(rename_to = this)] self, move |_, i| this.on_activate(i)));
        self.list.connect_activate(glib::clone!(#[weak(rename_to = this)] self, move |_, i| this.on_activate(i)));
    }

    // ---- Einstellungen anwenden

    /// Übernimmt Ansicht, Zoom, Sortierung und Filter aus den Einstellungen.
    pub fn apply_prefs(self: &Rc<Self>) {
        let (is_grid, single, timeline) = pref(|p| (p.is_grid(), p.single_click, p.timeline));
        if is_grid {
            self.list.set_model(gtk::SelectionModel::NONE);
            if self.grid.model().is_none() {
                self.grid.set_model(Some(&self.selection));
            }
        } else {
            self.grid.set_model(gtk::SelectionModel::NONE);
            if self.list.model().is_none() {
                self.list.set_model(Some(&self.selection));
            }
        }
        self.grid.set_single_click_activate(single);
        self.list.set_single_click_activate(single);
        for cell in self.cells() {
            cell.resize();
        }
        if !timeline {
            self.timeline.clear();
        }
        self.queue_timeline();
        self.filter.changed(gtk::FilterChange::Different);
        self.apply_columns();
        self.apply_sort();
        self.update_state();
    }

    fn cells(&self) -> Vec<Rc<CellView>> {
        self.cells.borrow().values().cloned().collect()
    }

    fn column(&self, key: &str) -> &gtk::ColumnViewColumn {
        self.columns.iter().find(|(k, _)| *k == key).map_or(&self.columns[0].1, |(_, column)| column)
    }

    fn apply_columns(&self) {
        for (key, _) in COLUMNS {
            self.column(key).set_visible(pref(|p| p.has_column(key)));
        }
        let (in_trash, in_recent) = (self.at("trash"), self.at("recent"));
        self.column("mtime").set_title(Some(
            if in_trash { "Gelöscht" } else if in_recent { "Benutzt" } else { "Geändert" }));
        self.column("place").set_title(Some(if in_trash { "Ursprungsort" } else { "Ort" }));
        self.column("place").set_visible(self.searching.get() || in_trash || in_recent);
    }

    /// Papierkorb und Verlauf zeigen immer das Neueste zuerst.
    fn by_time(&self) -> bool {
        self.at("trash") || self.at("recent")
    }

    fn apply_sort(&self) {
        let (key, descending, folders_first) = pref(|p| (p.sort.clone(), p.descending, p.folders_first));
        let (key, descending) = if self.by_time() { ("mtime", true) } else { (key.as_str(), descending) };
        self.applying_sort.set(true);
        let order = if descending { gtk::SortType::Descending } else { gtk::SortType::Ascending };
        self.list.sort_by_column(Some(self.column(key)), order);
        let sorter = gtk::MultiSorter::new();
        if folders_first {
            sorter.append(self.folder_sorter.clone());
        }
        sorter.append(self.list.sorter().unwrap());
        sorter.append(self.name_sorter.clone());
        self.sorted.set_sorter(Some(&sorter));
        self.applying_sort.set(false);
    }

    fn on_sorter_changed(self: &Rc<Self>, sorter: &gtk::Sorter) {
        let Some(sorter) = sorter.downcast_ref::<gtk::ColumnViewSorter>() else { return };
        let Some(column) = sorter.primary_sort_column() else { return };
        if self.applying_sort.get() || self.by_time() {
            return;
        }
        let Some((key, _)) = self.columns.iter().find(|(_, c)| *c == column) else { return };
        let descending = sorter.primary_sort_order() == gtk::SortType::Descending;
        if pref(|p| p.sort != *key || p.descending != descending) {
            set_pref(|p| (p.sort, p.descending) = (key.to_string(), descending));
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to = this)] self, move || app().prefs_changed(Some(&this), false)));
        }
    }

    fn queue_timeline(self: &Rc<Self>) {
        if pref(|p| p.timeline) && !self.timeline_queued.replace(true) {
            glib::timeout_add_local_once(Duration::from_millis(150), glib::clone!(
                #[weak(rename_to = this)] self, move || {
                    this.timeline_queued.set(false);
                    let model = this.filtered.model().unwrap();
                    let infos: Vec<gio::FileInfo> =
                        model.iter::<gio::FileInfo>().flatten().filter(not_hidden).collect();
                    this.timeline.load(infos.iter());
                }));
        }
    }

    // ---- Navigation

    pub fn go(self: &Rc<Self>, file: &gio::File) {
        self.navigate(file, true, vec![]);
    }

    /// Öffnet einen Ordner und markiert `select`. Zeigt `file` auf eine Datei, wird sie in ihrem Ordner markiert.
    pub fn navigate(self: &Rc<Self>, file: &gio::File, record: bool, select: Vec<gio::File>) {
        let token = self.token.get() + 1;
        self.token.set(token);
        if file.has_uri_scheme("fundus") {
            return self.show_location(&start_page(), None, None, record, vec![]);
        }
        let (file, wanted) = (file.clone(), file.clone());
        background(move || query(&file), glib::clone!(#[weak(rename_to = this)] self, move |result: Result<gio::FileInfo, glib::Error>| {
            if token != this.token.get() || this.window().is_none() {
                return;
            }
            match result {
                Err(e) if e.matches(IOErrorEnum::NotMounted) => this.mount(&wanted, record),
                Err(e) => this.show_location(&wanted, None, Some(e), record, select),
                Ok(info) => {
                    let target = info.attribute_string("standard::target-uri");
                    if let Some(parent) = wanted.parent().filter(|_| !is_dir(&info)) {
                        this.navigate(&parent, record, vec![wanted]);
                    } else if let Some(target) = target.filter(|_| !wanted.has_uri_scheme("trash")) {
                        this.navigate(&gio::File::for_uri(&target), record, select);
                    } else {
                        this.show_location(&wanted, Some(info), None, record, select);
                    }
                }
            }
        }));
    }

    fn mount(self: &Rc<Self>, file: &gio::File, record: bool) {
        let Some(window) = self.window() else { return };
        let operation = gtk::MountOperation::new(Some(&window.widget));
        let target = file.clone();
        file.mount_enclosing_volume(
            gio::MountMountFlags::NONE, Some(&operation), gio::Cancellable::NONE,
            glib::clone!(#[weak(rename_to = this)] self, move |result| match result {
                Err(e) if !e.matches(IOErrorEnum::AlreadyMounted) => window.report(&e),
                _ => this.navigate(&target, record, vec![]),
            }));
    }

    fn show_location(
        self: &Rc<Self>, file: &gio::File, info: Option<gio::FileInfo>, error: Option<glib::Error>, record: bool,
        mut select: Vec<gio::File>,
    ) {
        let Some(window) = self.window() else { return };
        let previous = self.here();
        if record && self.loaded.get() && !previous.equal(file) {
            self.back.borrow_mut().push(previous.clone());
            self.forward.borrow_mut().clear();
        }
        if select.is_empty() && previous.has_prefix(file) {
            // beim Hochgehen den Ordner markieren, aus dem man kommt
            let mut child = previous;
            while let Some(parent) = child.parent().filter(|p| !p.equal(file)) {
                child = parent;
            }
            select.push(child);
        }
        let at_start = file.has_uri_scheme("fundus");
        let failed = error.is_some();
        self.location.replace(file.clone());
        self.location_info.replace(info);
        self.error.replace(error);
        self.loaded.set(true);
        if at_start {
            self.start.refresh();
        }
        self.search_bar.set_search_mode(false);
        self.entry.set_placeholder_text(Some(&if at_start {
            "Im persönlichen Ordner suchen".into()
        } else {
            format!("In „{}“ suchen", self.title())
        }));
        self.selection.unselect_all();
        self.pending_select.borrow_mut().clear();
        self.timeline.clear();
        self.folder.set_file(Some(file).filter(|_| !failed && !at_start));
        self.apply_columns();
        self.apply_sort();
        if !select.is_empty() {
            self.select_files(&select);
        }
        self.update_state();
        window.on_location_changed(self);
        if !window.chooser.as_ref().is_some_and(|c| c.take_focus()) {
            self.focus_view();
        }
    }

    pub fn title(&self) -> String {
        location_name(&self.location.borrow())
    }

    /// Ordner gelöscht oder ausgehängt: zum nächsten Ordner, den es noch gibt.
    fn on_gone(self: &Rc<Self>, unmounted: bool) {
        let mut target = self.here();
        while let Some(parent) = target.parent().filter(|_| !target.query_exists(gio::Cancellable::NONE)) {
            target = parent;
        }
        self.navigate(&if unmounted { home() } else { target }, false, vec![]);
    }

    pub fn go_back(self: &Rc<Self>) {
        let target = self.back.borrow_mut().pop();
        if let Some(target) = target {
            self.forward.borrow_mut().push(self.here());
            self.navigate(&target, false, vec![]);
        }
    }

    pub fn go_forward(self: &Rc<Self>) {
        let target = self.forward.borrow_mut().pop();
        if let Some(target) = target {
            self.back.borrow_mut().push(self.here());
            self.navigate(&target, false, vec![]);
        }
    }

    pub fn set_only(&self, only: Option<gtk::FileFilter>) {
        self.only.replace(only);
        self.filter.changed(gtk::FilterChange::Different);
    }

    pub fn refresh(&self) {
        self.folder.refresh();
    }

    pub fn reload(self: &Rc<Self>) {
        self.navigate(&self.here(), false, self.selected().iter().map(info_file).collect());
    }

    /// Beendet alles, was im Hintergrund auf diesen Tab zeigt.
    pub fn close(&self) {
        self.token.set(self.token.get() + 1);
        self.search_cancel.borrow().cancel();
        self.folder.set_file(None);
        self.popover.unparent();
    }

    pub fn writable(&self) -> bool {
        special(&self.location.borrow()).is_none()
            && self.location_info.borrow().as_ref().is_some_and(|i| allows(i, "access::can-write"))
    }

    // ---- Auswahl

    fn item(&self, position: u32) -> Option<gio::FileInfo> {
        self.selection.item(position).and_downcast()
    }

    pub fn selected(&self) -> Vec<gio::FileInfo> {
        let bits = self.selection.selection();
        (0..bits.size()).filter_map(|i| self.item(bits.nth(i as u32))).collect()
    }

    /// Markiert Dateien, sobald sie im Modell auftauchen (auch später durch die Überwachung).
    pub fn select_files(self: &Rc<Self>, files: &[gio::File]) {
        self.pending_select.replace(files.iter().map(|f| f.uri()).collect());
        self.pending_focus.set(true);
        self.resolve_pending();
    }

    fn resolve_pending(self: &Rc<Self>) {
        if self.pending_select.borrow().is_empty() {
            return;
        }
        for i in 0..self.selection.n_items() {
            let uri = info_file(&self.item(i).unwrap()).uri();
            if !self.pending_select.borrow_mut().remove(&uri) {
                continue;
            }
            let first = self.pending_focus.replace(false);
            self.selection.select_item(i, first);
            if first {
                glib::idle_add_local_once(glib::clone!(#[weak(rename_to = this)] self, move || {
                    let found = (0..this.selection.n_items())
                        .find(|i| this.item(*i).is_some_and(|info| info_file(&info).uri() == uri));
                    if let Some(position) = found {
                        this.scroll_to(position, gtk::ListScrollFlags::FOCUS);
                    }
                }));
            }
            if self.pending_select.borrow().is_empty() {
                return;
            }
        }
    }

    fn scroll_to(&self, position: u32, flags: gtk::ListScrollFlags) {
        if pref(|p| p.is_grid()) {
            self.grid.scroll_to(position, flags, None);
        } else {
            self.list.scroll_to(position, None, flags, None);
        }
    }

    /// Für die Vorschau: wählt den Nachbarn und liefert dessen Info.
    pub fn move_selection(&self, delta: i64) -> Option<gio::FileInfo> {
        let (bits, count) = (self.selection.selection(), self.selection.n_items() as i64);
        if count == 0 {
            return None;
        }
        let current = if bits.is_empty() { 0 } else { bits.minimum() as i64 };
        let position = (current + delta).clamp(0, count - 1) as u32;
        self.selection.select_item(position, true);
        self.scroll_to(position, gtk::ListScrollFlags::NONE);
        self.item(position)
    }

    fn queue_selection(self: &Rc<Self>) {
        if !self.selection_queued.replace(true) {
            glib::idle_add_local_once(glib::clone!(#[weak(rename_to = this)] self, move || this.on_selection()));
        }
    }

    fn on_selection(self: &Rc<Self>) {
        self.selection_queued.set(false);
        self.resolve_pending();
        let infos = self.selected();
        self.action_bar.set_reveal_child(!infos.is_empty());
        if let Some(first) = infos.first() {
            self.action_bar.set_visible(true);
            let in_trash = self.at("trash");
            self.normal_buttons.iter().for_each(|b| b.set_visible(!in_trash));
            self.trash_buttons.iter().for_each(|b| b.set_visible(in_trash));
            let mut text = match infos.len() {
                1 => first.display_name().to_string(),
                n => format!("{n} ausgewählt"),
            };
            let files: Vec<_> = infos.iter().filter(|i| !is_dir(i)).collect();
            if !files.is_empty() {
                text += &format!("  ·  {}", fmt_size(files.iter().map(|i| info_size(i)).sum()));
            }
            self.summary.set_text(&text);
        }
        if let Some(window) = self.window() {
            window.on_selection_changed(self);
        }
    }

    pub fn page(&self) -> String {
        self.stack.visible_child_name().unwrap_or_default().into()
    }

    pub fn focus_view(&self) {
        if self.page() == "start" {
            self.start.widget.child_focus(gtk::DirectionType::TabForward);
        } else if pref(|p| p.is_grid()) {
            self.grid.grab_focus();
        } else {
            self.list.grab_focus();
        }
    }

    pub fn on_marks(self: &Rc<Self>) {
        self.redraw();
        if self.at("fundus") {
            self.start.refresh();
        }
        if let Some(window) = self.window() {
            window.on_selection_changed(self);
        }
    }

    pub fn redraw(&self) {
        self.cells().iter().filter_map(|c| c.thumb()).for_each(|t| t.canvas.queue_draw());
    }

    pub fn refresh_cut(&self) {
        self.cells().iter().for_each(|c| c.refresh_cut());
    }

    // ---- Zustand

    fn update_state(self: &Rc<Self>) {
        let searching = self.searching.get();
        let error = self.error.borrow().clone().or_else(|| self.folder.error.borrow().clone());
        let in_trash = self.at("trash") && self.location.borrow().parent().is_none();
        self.banner.set_revealed(in_trash && self.folder.store.n_items() > 0);
        self.queue_timeline();
        let at_start = self.at("fundus") && !searching;
        let (timeline, is_grid) = pref(|p| (p.timeline, p.is_grid()));
        self.timeline.widget.set_reveal_child(timeline && !at_start);
        let busy = if searching { self.search_running.get() } else { self.folder.loading.get() };
        let empty = self.selection.n_items() == 0 && (searching || self.location_info.borrow().is_some());
        let page = if at_start {
            "start"
        } else if let Some(error) = error.filter(|_| !searching) {
            self.show_error(&error);
            "status"
        } else if empty && busy {
            "loading"
        } else if empty {
            self.show_empty(in_trash);
            "status"
        } else if is_grid {
            "grid"
        } else {
            "list"
        };
        self.stack.set_visible_child_name(page);
        if let Some(window) = self.window() {
            window.update_summary(self);
        }
    }

    fn set_status(&self, icon: &str, title: &str, text: Option<&str>, button: Option<(&str, fn(&Rc<Self>))>) {
        self.status.set_icon_name(Some(icon));
        self.status.set_title(title);
        self.status.set_description(text.map(escape).as_deref());
        self.status_button.set_visible(button.is_some());
        if let Some((label, action)) = button {
            self.status_button.set_label(label);
            self.status_action.replace(Some(Rc::new(action)));
        }
    }

    fn show_empty(&self, in_trash: bool) {
        let inside = self.folder.store.n_items() as usize;
        if self.searching.get() {
            let hint = "Versuche einen anderen Suchbegriff oder Filter.";
            self.set_status("edit-find-symbolic", "Nichts gefunden", Some(hint), None);
        } else if in_trash {
            self.set_status("user-trash-symbolic", "Der Papierkorb ist leer", None, None);
        } else if self.at("recent") {
            self.set_status("document-open-recent-symbolic", "Nichts zuletzt benutzt", None, None);
        } else if self.timeline.range.get().is_some() {
            self.set_status("document-open-recent-symbolic", "Nichts in diesem Zeitraum", None, None);
        } else if inside > 0 && self.only.borrow().is_some() {
            self.set_status("folder-symbolic", "Nichts Passendes", Some("Andere Dateitypen sind ausgeblendet."), None);
        } else if inside > 0 {
            let count = count_of(inside, "verstecktes Element", "versteckte Elemente");
            self.set_status("view-conceal-symbolic", "Nur versteckte Dateien", Some(&count),
                Some(("Versteckte Dateien anzeigen", |b| b.activate("show-hidden"))));
        } else {
            self.set_status("folder-symbolic", "Dieser Ordner ist leer", None, None);
        }
    }

    fn show_error(&self, error: &glib::Error) {
        if error.matches(IOErrorEnum::PermissionDenied) && self.location.borrow().is_native() {
            self.set_status("dialog-password-symbolic", "Kein Zugriff",
                Some("Dir fehlen die Rechte, diesen Ordner zu öffnen."), Some(("Als Administrator öffnen", |b| {
                    let uri = b.here().uri();
                    b.go(&gio::File::for_uri(&uri.replacen("file://", "admin://", 1)));
                })));
        } else if error.matches(IOErrorEnum::NotFound) {
            self.set_status("folder-symbolic", "Ordner nicht gefunden", Some(error.message()),
                Some(("Zum persönlichen Ordner", |b| b.go(&home()))));
        } else {
            self.set_status("dialog-error-symbolic", "Ordner lässt sich nicht öffnen", Some(error.message()),
                Some(("Erneut versuchen", Self::reload)));
        }
    }

    // ---- Suche

    pub fn toggle_search(&self) {
        self.search_bar.set_search_mode(!self.search_bar.is_search_mode());
    }

    fn on_search_mode(self: &Rc<Self>) {
        if self.search_bar.is_search_mode() {
            self.entry.grab_focus();
        } else {
            self.kind.set_selected(0);
            self.date.set_selected(0);
            self.in_content.set_active(false);
            self.start_search();
            self.focus_view();
        }
        if let Some(window) = self.window() {
            window.update_actions();
        }
    }

    fn start_search(self: &Rc<Self>) {
        self.search_cancel.borrow().cancel();
        let text = if self.search_bar.is_search_mode() { self.entry.text().trim().to_lowercase() } else { "".into() };
        let kind = (self.kind.selected() as usize).checked_sub(1);
        let days = DATES[self.date.selected() as usize].1;
        let wanted = !text.is_empty() || kind.is_some() || days > 0;
        let was_searching = self.searching.replace(wanted);
        if !wanted {
            self.search_running.set(false);
            if was_searching {
                self.filtered.set_model(Some(&self.folder.store));
                self.apply_columns();
                self.update_state();
            }
            return;
        }
        let cancellable = gio::Cancellable::new();
        self.search_cancel.replace(cancellable.clone());
        let store = gio::ListStore::new::<gio::FileInfo>();
        self.search_running.set(true);
        self.filtered.set_model(Some(&store));
        self.apply_columns();
        self.update_state();
        let notes = app().marks.borrow().data.iter()
            .filter_map(|(path, entry)| Some((PathBuf::from(path), entry.note.as_ref()?.to_lowercase()))).collect();
        let search = Search {
            location: if self.at("fundus") { home() } else { self.here() },
            words: text.split_whitespace().map(String::from).collect(),
            kind,
            since: if days > 0 { glib::real_time() / 1_000_000 - days * 86400 } else { 0 },
            in_content: self.in_content.is_active() && !text.is_empty(),
            hidden: pref(|p| p.show_hidden),
            notes,
            cancellable: cancellable.clone(),
        };
        let (send, mut receive) = futures_channel::mpsc::unbounded::<Sendable<Vec<gio::FileInfo>>>();
        let work = Sendable(move || {
            let (mut batch, mut last, mut found) = (vec![], Instant::now(), 0);
            search.run(|info| {
                batch.push(info);
                found += 1;
                if last.elapsed() > Duration::from_millis(150) {
                    let _ = send.unbounded_send(Sendable(std::mem::take(&mut batch)));
                    last = Instant::now();
                }
                found < MAX_RESULTS
            });
            let _ = send.unbounded_send(Sendable(batch));
        });
        drop(gio::spawn_blocking(move || work.take()()));
        glib::spawn_future_local(glib::clone!(#[weak(rename_to = this)] self, async move {
            while let Some(batch) = receive.next().await {
                if cancellable.is_cancelled() {
                    return;
                }
                store.extend_from_slice(&batch.take());
                this.update_state();
            }
            if !cancellable.is_cancelled() {
                this.search_running.set(false);
                this.update_state();
            }
        }));
    }

    // ---- Maus und Tastatur

    fn cell_at(&self, x: f64, y: f64) -> Option<Rc<CellView>> {
        let mut widget = self.stack.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(current) = widget.filter(|w| *w != self.stack) {
            let cells = self.cells.borrow();
            // auch ein Klick in den Innenabstand der Tabellenzelle zählt
            let child = current.first_child().filter(|_| !pref(|p| p.is_grid()));
            if let Some(cell) = cells.get(&current).or_else(|| cells.get(&child?)) {
                return Some(cell.clone());
            }
            widget = current.parent();
        }
        None
    }

    fn on_shortcut(self: &Rc<Self>, name: &str) -> glib::Propagation {
        let focus = self.window().and_then(|w| gtk::prelude::GtkWindowExt::focus(&w.widget));
        if matches!(name, "open" | "preview") && focus.is_some_and(|f| f.css_name() == "button") {
            return glib::Propagation::Proceed; // Spaltenköpfe und Knöpfe behalten ihre Tasten
        }
        if name == "menu" { self.show_menu(None) } else { self.activate(name) }
        glib::Propagation::Stop
    }

    fn on_pressed(self: &Rc<Self>, gesture: &gtk::GestureClick, x: f64, y: f64) {
        let cell = self.cell_at(x, y);
        let info = cell.as_ref().and_then(|c| c.info());
        match gesture.current_button() {
            gdk::BUTTON_SECONDARY => {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                self.show_menu(Some((x, y)));
            }
            gdk::BUTTON_MIDDLE => {
                if let (Some(info), Some(window)) = (info.filter(is_dir), self.window()) {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    window.add_tab(&real_file(&info), false);
                }
            }
            8 => self.go_back(),
            9 => self.go_forward(),
            gdk::BUTTON_PRIMARY if cell.is_none() => {
                let keep = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
                if !gesture.current_event_state().intersects(keep) && matches!(self.page().as_str(), "grid" | "list") {
                    self.selection.unselect_all();
                }
            }
            _ => {}
        }
    }

    fn select_cell(&self, cell: &CellView) {
        if let Some(item) = cell.item.upgrade().filter(|item| !item.is_selected()) {
            self.selection.select_item(item.position(), true);
        }
    }

    /// Kontextmenü an der Mausposition oder (per Tastatur) an der Auswahl.
    fn show_menu(self: &Rc<Self>, at: Option<(f64, f64)>) {
        let Some(window) = self.window() else { return };
        let (x, y) = at.unwrap_or_else(|| {
            let chosen = self.cells().into_iter()
                .find(|c| c.thumb().is_some() && c.item.upgrade().is_some_and(|i| i.is_selected() && i.item().is_some()));
            let center = chosen.and_then(|c| c.widget.compute_bounds(&self.stack)).map(|b| b.center());
            center.map_or((24.0, 24.0), |p| (p.x() as f64, p.y() as f64))
        });
        if at.is_some() {
            match self.cell_at(x, y) {
                Some(cell) => self.select_cell(&cell),
                None => {
                    self.selection.unselect_all();
                }
            }
        }
        let infos = self.selected();
        if infos.is_empty() && self.page() == "start" {
            return;
        }
        window.update_actions();
        let menu = if infos.is_empty() { window.background_menu() } else { window.selection_menu(&infos) };
        self.popover.set_menu_model(Some(&menu));
        self.popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        self.popover.popup();
    }

    fn on_activate(&self, position: u32) {
        if let (Some(window), Some(info)) = (self.window(), self.item(position)) {
            window.open_infos(&[info]);
        }
    }

    // ---- Ziehen und Ablegen

    fn on_drag_prepare(&self, source: &gtk::DragSource, x: f64, y: f64) -> Option<gdk::ContentProvider> {
        let cell = self.cell_at(x, y)?;
        source.set_state(gtk::EventSequenceState::Claimed); // sonst zieht GTK zugleich ein Gummiband auf
        self.select_cell(&cell);
        self.drag_info.replace(cell.info());
        let files: Vec<_> = self.selected().iter().map(real_file).collect();
        let provider = gdk::ContentProvider::for_value(&gdk::FileList::from_array(&files).to_value());
        app().drag_files.replace(Some(files));
        Some(provider)
    }

    fn on_drag_begin(&self, drag: &gdk::Drag) {
        let Some(info) = self.drag_info.take() else { return };
        let thumb = Thumb::new(64);
        thumb.set_info(&info);
        let overlay = gtk::Overlay::builder().child(&thumb.canvas).css_classes(["drag-icon"]).build();
        let count = app().drag_files.borrow().as_ref().map_or(0, Vec::len);
        if count > 1 {
            overlay.add_overlay(&gtk::Label::builder().label(count.to_string()).css_classes(["drag-count", "numeric"])
                .halign(gtk::Align::End).valign(gtk::Align::Start).build());
        }
        gtk::DragIcon::for_drag(drag).set_child(Some(&overlay));
    }

    fn drop_folder(&self, x: f64, y: f64) -> (Option<gio::File>, Option<gtk::Box>) {
        if let Some(cell) = self.cell_at(x, y)
            && let Some(info) = cell.info().filter(is_dir)
        {
            return (Some(real_file(&info)), Some(cell.widget.clone()));
        }
        ((self.writable() || self.at("trash")).then(|| self.here()), None)
    }

    fn highlight(&self, cell: Option<gtk::Box>) {
        let old = self.highlighted.replace(cell.clone());
        if old != cell {
            if let Some(old) = old {
                old.remove_css_class("drop-here");
            }
            if let Some(cell) = cell {
                cell.add_css_class("drop-here");
            }
        }
    }
}

/// Recht laut Dateiinfo; unbekannt gilt als erlaubt.
pub fn allows(info: &gio::FileInfo, attribute: &str) -> bool {
    !info.has_attribute(attribute) || info.boolean(attribute)
}

struct Search {
    location: gio::File,
    words: Vec<String>,
    kind: Option<usize>,
    since: i64,
    in_content: bool,
    hidden: bool,
    notes: HashMap<PathBuf, String>,
    cancellable: gio::Cancellable,
}

impl Search {
    /// Durchsucht ebenenweise, nahe Treffer zuerst; Symlinks werden nicht verfolgt. Endet, sobald found false liefert.
    fn run(&self, mut found: impl FnMut(gio::FileInfo) -> bool) {
        const NOFOLLOW: Flags = Flags::NOFOLLOW_SYMLINKS;
        let attributes = "standard::name,standard::display-name,standard::type,standard::is-hidden";
        let flat = self.location.has_uri_scheme("recent");
        let mut queue = VecDeque::from([self.location.clone()]);
        while let Some(folder) = queue.pop_front() {
            for entry in children(&folder, attributes, Some(&self.cancellable)).unwrap_or_default() {
                if self.cancellable.is_cancelled() {
                    return;
                }
                if entry.boolean("standard::is-hidden") && !self.hidden {
                    continue;
                }
                let file = folder.child(entry.name());
                if entry.file_type() == gio::FileType::Directory && !flat {
                    queue.push_back(file.clone());
                }
                let mut name = entry.display_name().to_lowercase();
                if let Some(note) = file.path().and_then(|p| self.notes.get(&p)) {
                    name = format!("{name} {note}");
                }
                let named = self.matches(&name);
                if !named && !self.in_content {
                    continue;
                }
                let info = file.query_info(ATTRIBUTES, Flags::NONE, Some(&self.cancellable))
                    .or_else(|_| file.query_info(ATTRIBUTES, NOFOLLOW, Some(&self.cancellable))); // kaputter Symlink
                let Ok(info) = info else { continue };
                set_info_file(&info, &file);
                let fits = self.kind.is_none_or(|k| matches_kind(&info, k)) && mtime(&info) >= self.since;
                if fits && (named || self.contains_text(&file, &info)) && !found(info) {
                    return;
                }
            }
        }
    }

    fn matches(&self, text: &str) -> bool {
        self.words.iter().all(|w| text.contains(w.as_str()))
    }

    fn contains_text(&self, file: &gio::File, info: &gio::FileInfo) -> bool {
        info_size(info) <= CONTENT_LIMIT
            && gio::content_type_is_a(&content_type(info), "text/plain")
            && file.path().and_then(|p| std::fs::read(p).ok())
                .is_some_and(|data| self.matches(&String::from_utf8_lossy(&data).to_lowercase()))
    }
}

impl App {
    pub fn browser_of(&self, widget: &gtk::Widget) -> Option<Rc<Browser>> {
        self.browsers.borrow().iter().find(|b| b.widget == *widget).cloned()
    }
}

#[cfg(feature = "pruefung")]
impl Browser {
    /// Mitte des Bildes einer sichtbaren Datei in Fensterkoordinaten.
    pub fn center_of(&self, name: &str) -> Option<(f64, f64)> {
        let cell = self.cells().into_iter()
            .find(|c| c.thumb().is_some() && c.info().is_some_and(|i| i.display_name() == name))?;
        let point = cell.thumb()?.canvas.compute_bounds(&self.widget.root()?)?.center();
        Some((point.x() as f64, point.y() as f64))
    }

    pub fn opacity_of(&self, name: &str) -> Option<f64> {
        self.cells().into_iter().find(|c| c.thumb().is_some() && c.info().is_some_and(|i| i.display_name() == name))
            .map(|c| c.widget.opacity())
    }

    pub fn names(&self) -> Vec<String> {
        (0..self.selection.n_items()).filter_map(|i| self.item(i)).map(|i| i.display_name().into()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_look_like_ls() {
        assert_eq!(fmt_mode(0o040755), "drwxr-xr-x");
        assert_eq!(fmt_mode(0o104754), "-rwsr-xr--");
        assert_eq!(fmt_mode(0o041776), "drwxrwxrwT");
        assert_eq!(fmt_mode(0), "");
    }

    #[test]
    fn search_finds_names_content_and_notes() {
        let dir = std::env::temp_dir().join(format!("fundus-suche-{}", glib::uuid_string_random()));
        std::fs::create_dir_all(dir.join("tief")).unwrap();
        std::fs::write(dir.join("Brief.txt"), "Liebe OMA").unwrap();
        std::fs::write(dir.join("tief/Oma Übung.txt"), "x").unwrap();
        std::fs::write(dir.join("c"), "x").unwrap();
        std::fs::write(dir.join(".oma"), "x").unwrap();
        let run = |words: &[&str], in_content| {
            let mut names = vec![];
            Search {
                location: gio::File::for_path(&dir), words: words.iter().map(|w| w.to_string()).collect(), kind: None,
                since: 0, in_content, hidden: false, notes: HashMap::from([(dir.join("c"), "für oma".into())]),
                cancellable: gio::Cancellable::new(),
            }.run(|info| { names.push(info.display_name().to_string()); true });
            names.sort();
            names
        };
        assert_eq!(run(&["oma"], false), ["Oma Übung.txt", "c"]);
        assert_eq!(run(&["übung", "oma"], false), ["Oma Übung.txt"]);
        assert_eq!(run(&["oma"], true), ["Brief.txt", "Oma Übung.txt", "c"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
