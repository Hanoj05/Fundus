//! Anwendung: Vorgänge mit Rückgängig, Zwischenablage, Ablegen und Fensterverwaltung.

use crate::browser::Browser;
use crate::dialogs::{ask_in_main, show_conflict, show_errors};
use crate::marks::{Key, Marks, today};
use crate::ops::{Answer, Job, Progress, Sendable, Work, file_type, name_of};
use crate::sidebar::Bookmarks;
use crate::update::Updates;
use crate::util::*;
use crate::window::{APP_KEYS, Window};
use gtk::{gdk, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

const GNOME_FILES: &str = "x-special/gnome-copied-files";
type Action = gdk::DragAction;

pub struct Running {
    pub title: String,
    pub progress: Arc<Progress>,
    pub started: Instant,
}

pub struct App {
    pub gtk: adw::Application,
    pub windows: RefCell<Vec<Rc<Window>>>,
    pub browsers: RefCell<Vec<Rc<Browser>>>,
    pub jobs: RefCell<Vec<Rc<Running>>>,
    /// (Titel, macht rückgängig, macht noch einmal)
    pub undo_stack: RefCell<Vec<(String, Work, Work)>>,
    pub redo_stack: RefCell<Vec<(String, Work)>>,
    pub cut_uris: RefCell<HashSet<glib::GString>>,
    pub drag_files: RefCell<Option<Vec<gio::File>>>,
    pub bookmarks: Bookmarks,
    pub marks: RefCell<Marks>,
    pub updates: Updates,
    pub trash_full: Cell<bool>,
    trash_monitor: Option<gio::FileMonitor>,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = RefCell::default();
}

/// Die laufende Anwendung. Nur im Hauptthread.
pub fn app() -> Rc<App> {
    APP.with_borrow(|app| app.clone().expect("Anwendung läuft"))
}

pub fn run() -> glib::ExitCode {
    if is_chooser() {
        // eigener Prozess: Ein Absturz oder Update des einen stört den anderen nicht
        let gtk = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE)
            .inactivity_timeout(10_000).build();
        gtk.connect_startup(App::start);
        gtk.connect_activate(|gtk| {
            drop(gtk.hold()); // ab jetzt zählt die Frist bis zum Beenden
            #[cfg(feature = "pruefung")]
            {
                std::mem::forget(gtk.hold());
                crate::pruefung::start();
            }
        });
        let code = gtk.run_with_args::<&str>(&[]);
        APP.take();
        return code;
    }
    if is_probe() {
        let gtk = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::NON_UNIQUE).build();
        gtk.connect_startup(App::start);
        gtk.connect_activate(|gtk| {
            let window = Window::new();
            window.add_tab(&start_page(), true);
            WidgetExt::realize(&window.widget);
            glib::timeout_add_local_once(Duration::from_millis(500), glib::clone!(#[strong] gtk, move || gtk.quit()));
        });
        let code = gtk.run_with_args::<&str>(&[]);
        APP.take();
        let _ = std::fs::remove_dir_all(probe_folder());
        return code;
    }
    let gtk = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    gtk.connect_startup(App::start);
    gtk.connect_activate(|_| {
        if !app().updates.reopen() {
            app().new_window(&[start_page()]);
        }
        #[cfg(feature = "pruefung")]
        crate::pruefung::start();
    });
    gtk.connect_open(|_, files, _| {
        app().open(files);
        #[cfg(feature = "pruefung")]
        crate::pruefung::start();
    });
    let code = gtk.run();
    if APP.take().is_some_and(|app| app.updates.is_leaving()) {
        crate::update::become_installed();
    }
    code
}

impl App {
    fn start(gtk: &adw::Application) {
        let display = gdk::Display::default().unwrap();
        // Breeze von KDE kennt einige unserer Symbole nicht oder nur in bunt
        let settings = gtk::Settings::for_display(&display);
        if settings.gtk_icon_theme_name().is_some_and(|name| name.starts_with("breeze")) {
            settings.set_gtk_icon_theme_name(Some("Adwaita"));
        }
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        gtk::Window::set_default_icon_name(APP_ID);
        for (name, keys) in APP_KEYS {
            gtk.set_accels_for_action(&format!("win.{name}"), keys);
        }
        let trash_monitor = trash().monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE).ok();
        APP.set(Some(Rc::new(Self {
            gtk: gtk.clone(), windows: RefCell::default(), browsers: RefCell::default(), jobs: RefCell::default(),
            undo_stack: RefCell::default(), redo_stack: RefCell::default(), cut_uris: RefCell::default(),
            drag_files: RefCell::default(), bookmarks: Bookmarks::new(),
            marks: RefCell::new(Marks::load(glib::user_data_dir().join("fundus-merkzettel.json"))),
            updates: Updates::default(), trash_full: Cell::default(), trash_monitor,
        })));

        let rebuild = || app().windows().iter().for_each(|w| w.sidebar.rebuild());
        app().bookmarks.connect_changed(rebuild);
        let monitor = volumes();
        monitor.connect_mount_added(move |_, _| rebuild());
        monitor.connect_mount_removed(move |_, _| rebuild());
        monitor.connect_mount_changed(move |_, _| rebuild());
        monitor.connect_volume_added(move |_, _| rebuild());
        monitor.connect_volume_removed(move |_, _| rebuild());
        monitor.connect_volume_changed(move |_, _| rebuild());
        if let Some(monitor) = &app().trash_monitor {
            monitor.connect_changed(|_, _, _, _| app().update_trash());
        }
        app().update_trash();
        display.clipboard().connect_changed(|clipboard| {
            if !app().cut_uris.borrow().is_empty() && !clipboard.is_local() {
                app().set_cut(vec![]);
            }
        });
        adw::StyleManager::default().connect_dark_notify(|_| app().windows().iter().for_each(|w| w.on_dark()));
        if is_chooser() {
            let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE);
            if let Err(e) = bus.and_then(|bus| crate::chooser::start(&bus)) {
                eprintln!("Öffnen und Speichern für andere Apps ist nicht verfügbar: {e}");
            }
            return; // um Abgelaufenes und neue Versionen kümmert sich das eigentliche Fundus
        }
        if is_probe() {
            return;
        }
        app().updates.start();
        if let Some(Err(e)) = gtk.dbus_connection().map(|bus| crate::service::start(&bus)) {
            eprintln!("„Im Ordner anzeigen“ ist nicht verfügbar: {e}");
        }
        glib::timeout_add_seconds_local_once(3, || {
            app().sweep();
            app().updates.check();
        });
        glib::timeout_add_seconds_local(1800, || {
            app().sweep();
            app().updates.check();
            glib::ControlFlow::Continue
        });
    }

    /// Öffnet, was andere Apps übergeben: Ordner als Tabs, Archive werden neben sich entpackt.
    pub fn open(&self, files: &[gio::File]) {
        let (archives, others): (Vec<_>, Vec<_>) = files.iter().cloned().partition(|file| {
            let (mime, _) = gio::content_type_guess(Some(name_of(file)), None::<&[u8]>);
            crate::ffi::is_archive_type(&mime) && matches!(file_type(file), Ok(Some(gio::FileType::Regular)))
        });
        if !others.is_empty() {
            self.new_window(&others);
        }
        if !archives.is_empty() {
            self.show_marked(&archives, "").extract_here(archives);
        }
    }

    pub fn new_window(&self, files: &[gio::File]) {
        self.show(files.iter().map(|f| (f.clone(), vec![])).collect(), "");
    }

    /// Neues Fenster mit einem Tab je Ordner der Dateien, darin sind sie markiert.
    pub fn show_marked(&self, files: &[gio::File], token: &str) -> Rc<Window> {
        let mut tabs: Vec<(gio::File, Vec<gio::File>)> = vec![];
        for file in files {
            let folder = file.parent().unwrap_or_else(|| file.clone());
            match tabs.iter_mut().find(|(f, _)| f.equal(&folder)) {
                Some((_, marked)) => marked.push(file.clone()),
                None => tabs.push((folder, vec![file.clone()])),
            }
        }
        self.show(tabs, token)
    }

    /// Neues Fenster mit einem Tab je Ordner, darin markierte Dateien. `token` erlaubt dem Fenster, nach vorn zu kommen.
    pub fn show(&self, tabs: Vec<(gio::File, Vec<gio::File>)>, token: &str) -> Rc<Window> {
        let window = Window::new();
        for (folder, marked) in tabs {
            window.add_marked_tab(&folder, false, marked);
        }
        if !token.is_empty() {
            window.widget.set_startup_id(token);
        }
        window.widget.present();
        window
    }

    pub fn windows(&self) -> Vec<Rc<Window>> {
        self.windows.borrow().clone()
    }

    pub fn browsers(&self) -> Vec<Rc<Browser>> {
        self.browsers.borrow().clone()
    }

    pub fn window_of(&self, widget: &impl IsA<gtk::Widget>) -> Option<Rc<Window>> {
        let root = widget.root()?;
        self.windows.borrow().iter().find(|w| *w.widget.upcast_ref::<gtk::Widget>() == root).cloned()
    }

    /// Das Fenster mit dieser Nummer, ersatzweise das aktive oder irgendeines.
    pub fn parent_for(&self, id: u32) -> Option<Rc<Window>> {
        let windows = self.windows.borrow();
        windows.iter().find(|w| w.widget.id() == id).or_else(|| windows.iter().find(|w| w.widget.is_active()))
            .or(windows.first()).cloned()
    }

    /// Überträgt geänderte Einstellungen auf alle Fenster, außer auf den Tab, von dem sie kommen.
    pub fn prefs_changed(&self, source: Option<&Rc<Browser>>, reload: bool) {
        for window in self.windows() {
            window.sync_prefs();
        }
        for browser in self.browsers() {
            if !source.is_some_and(|s| Rc::ptr_eq(s, &browser)) {
                browser.apply_prefs();
            }
            if reload {
                browser.reload();
            }
        }
        save_prefs();
    }

    fn update_trash(&self) {
        background(|| {
            let none = gio::FileQueryInfoFlags::NONE;
            let info = trash().query_info("trash::item-count", none, gio::Cancellable::NONE);
            info.is_ok_and(|info| info.attribute_uint32("trash::item-count") > 0)
        }, |full| {
            app().trash_full.set(full);
            app().windows().iter().for_each(|w| w.sidebar.redraw());
        });
    }

    // ---- Merkzettel

    /// Ändert Merkzettel und zeigt das überall; false, wenn es nicht geklappt hat.
    pub fn change_marks(&self, change: impl FnOnce(&mut Marks) -> io::Result<()>) -> bool {
        let result = {
            let mut marks = self.marks.borrow_mut();
            marks.reload();
            change(&mut marks)
        };
        if let (Err(e), Some(window)) = (&result, self.parent_for(0)) {
            window.toast(&e.to_string(), false);
        }
        for window in self.windows() {
            window.sidebar.update_due();
        }
        for browser in self.browsers() {
            browser.on_marks();
        }
        result.is_ok()
    }

    /// Bringt abgelaufene Dateien in den Papierkorb (nie endgültig weg), solange Fundus läuft.
    pub fn sweep(&self) {
        let Some(window) = self.parent_for(0) else { return };
        // auch ohne Treffer auffrischen: Ein neuer Tag kann begonnen haben
        let mut expired = vec![];
        self.change_marks(|marks| {
            expired = marks.take_expired(&today());
            Ok(())
        });
        if expired.is_empty() {
            return;
        }
        let files: Vec<_> = expired.iter().map(gio::File::for_path).collect();
        self.run_job(&window, "Haltbarkeit abgelaufen", Work::new(move |j| j.trash(&files)), true, |window, job| {
            if !job.trashed.is_empty() {
                window.toast(&format!("Abgelaufen, jetzt im Papierkorb: {}", job.trashed.len()), true);
            }
        });
    }

    pub fn due_count(&self) -> usize {
        self.marks.borrow().upcoming(Key::Due, 0, &today()).len()
    }

    // ---- Vorgänge

    /// Startet einen Vorgang im Hintergrund; `then` läuft danach im Hauptthread.
    pub fn run_job(
        &self, window: &Rc<Window>, title: &str, work: Work, record: bool,
        then: impl FnOnce(&Rc<Window>, &Job) + 'static,
    ) {
        let (id, title) = (window.widget.id(), title.to_string());
        let progress = Arc::<Progress>::default();
        let stop = progress.cancellable.clone();
        let job = Job {
            progress: progress.clone(),
            ask: Some(Box::new(move |conflict| {
                ask_in_main(&stop, move |answer| if let Some(window) = app().parent_for(id) {
                    show_conflict(&window, &conflict, answer);
                }).unwrap_or((Answer::Cancel, false))
            })),
            ..Default::default()
        };
        let running = Rc::new(Running { title: title.clone(), progress, started: Instant::now() });
        self.jobs.borrow_mut().push(running.clone());
        if self.jobs.borrow().len() == 1 {
            glib::timeout_add_local(Duration::from_millis(150), || app().tick());
        }
        let task = Sendable((job, work.clone()));
        // eigener Thread: Vorgänge dauern lange und dürfen den gemeinsamen Vorrat an Threads nicht blockieren
        let (send, receive) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let (job, work) = task.take();
            let _ = send.send(Sendable(job.run(&work)));
        });
        glib::spawn_future_local(async move {
            let job = receive.await.map(Sendable::take);
            app().finish_job(id, &running, job, work, record, then);
        });
    }

    fn finish_job(
        &self, id: u32, running: &Rc<Running>, job: Result<Job, impl std::fmt::Debug>, work: Work, record: bool,
        then: impl FnOnce(&Rc<Window>, &Job),
    ) {
        self.jobs.borrow_mut().retain(|j| !Rc::ptr_eq(j, running));
        self.tick();
        self.browsers().iter().for_each(|b| b.refresh());
        let title = &running.title;
        let job = job.unwrap_or_else(|_| Job {
            errors: vec![(String::new(), "Der Vorgang ist abgestürzt.".into())],
            ..Default::default()
        });
        let paths: Vec<_> = job.moved.iter().chain(&job.renamed)
            .filter_map(|(old, new)| Some((old.path()?, new.path()?))).collect();
        if !paths.is_empty() {
            self.change_marks(|marks| marks.moved(&paths).map(|_| ()));
        }
        if let Some(undo) = job.undo_work().filter(|_| record) {
            self.undo_stack.borrow_mut().push((title.clone(), undo, work));
            self.redo_stack.borrow_mut().clear();
        }
        let Some(window) = self.parent_for(id) else { return };
        window.update_actions();
        if !job.errors.is_empty() {
            show_errors(&window, title, &job.errors);
        } else if running.started.elapsed() > Duration::from_secs(10) && !window.widget.is_active() {
            let note = gio::Notification::new(if job.cancelled { "Abgebrochen" } else { "Fertig" });
            note.set_body(Some(title));
            self.gtk.send_notification(None, &note);
        }
        if !job.untrashable.is_empty() {
            window.ask_delete(job.untrashable.clone(), "Hier gibt es keinen Papierkorb. ");
        }
        then(&window, &job);
    }

    fn tick(&self) -> glib::ControlFlow {
        let jobs = self.jobs.borrow().clone();
        let visible: Vec<_> =
            jobs.iter().filter(|j| j.started.elapsed() > Duration::from_millis(400)).cloned().collect();
        self.windows().iter().for_each(|w| w.jobs.update(&visible));
        if jobs.is_empty() { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
    }

    pub fn cancel_and_quit(&self) {
        self.updates.cancel_restart();
        self.jobs.borrow().iter().for_each(|j| j.progress.cancellable.cancel());
        glib::timeout_add_local(Duration::from_millis(50), || {
            if !app().jobs.borrow().is_empty() {
                return glib::ControlFlow::Continue;
            }
            app().windows().iter().for_each(|w| w.widget.close());
            glib::ControlFlow::Break
        });
    }

    pub fn undo(&self, window: &Rc<Window>) {
        let Some((title, undo, work)) = self.undo_stack.borrow_mut().pop() else { return };
        self.run_job(window, &format!("Rückgängig: {title}"), undo, false, move |window, job| {
            if job.errors.is_empty() && !job.cancelled {
                window.toast(&format!("Rückgängig: {title}"), false);
                app().redo_stack.borrow_mut().push((title, work));
            }
            window.update_actions();
        });
    }

    pub fn redo(&self, window: &Rc<Window>) {
        let Some((title, work)) = self.redo_stack.borrow_mut().pop() else { return };
        self.run_job(window, &title.clone(), work.clone(), false, move |window, job| {
            if let Some(undo) = job.undo_work() {
                app().undo_stack.borrow_mut().push((title, undo, work));
            }
            window.update_actions();
        });
    }

    // ---- Zwischenablage, kompatibel mit GNOME Dateien

    pub fn set_clipboard(&self, files: &[gio::File], cut: bool) {
        let uris: Vec<_> = files.iter().map(|f| f.uri()).collect();
        let data = format!("{}\n{}", if cut { "cut" } else { "copy" }, uris.join("\n"));
        let paths: Vec<_> = files.iter().map(path_or_uri).collect();
        let content = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_bytes(GNOME_FILES, &glib::Bytes::from_owned(data)),
            gdk::ContentProvider::for_value(&gdk::FileList::from_array(files).to_value()),
            gdk::ContentProvider::for_value(&paths.join("\n").to_value()),
        ]);
        let _ = clipboard().set_content(Some(&content));
        self.set_cut(if cut { uris } else { vec![] });
    }

    fn set_cut(&self, uris: Vec<glib::GString>) {
        self.cut_uris.replace(uris.into_iter().collect());
        self.browsers().iter().for_each(|b| b.refresh_cut());
    }

    pub fn paste(&self, window: &Rc<Window>, dest: gio::File) {
        let window = window.clone();
        glib::spawn_future_local(async move {
            if let Err(e) = Self::paste_into(&window, dest).await {
                window.report(&e);
            }
        });
    }

    async fn paste_into(window: &Rc<Window>, dest: gio::File) -> Result<(), glib::Error> {
        const NORMAL: glib::Priority = glib::Priority::DEFAULT;
        let clipboard = clipboard();
        let formats = clipboard.formats();
        if formats.contain_mime_type(GNOME_FILES) {
            let (stream, _) = clipboard.read_future(&[GNOME_FILES], NORMAL).await?;
            let mut data = vec![];
            loop {
                let part = stream.read_bytes_future(1 << 16, NORMAL).await?;
                if part.is_empty() {
                    break;
                }
                data.extend_from_slice(&part);
            }
            let text = String::from_utf8_lossy(&data);
            let mut lines = text.trim_matches(['\0', '\n']).lines();
            let cut = lines.next() == Some("cut");
            let files: Vec<_> = lines.filter(|l| !l.is_empty()).map(gio::File::for_uri).collect();
            if !files.is_empty() {
                window.transfer(files, dest, cut);
                if cut {
                    let _ = clipboard.set_content(None::<&gdk::ContentProvider>);
                    app().set_cut(vec![]);
                }
            }
        } else if formats.contains_type(gdk::FileList::static_type()) || formats.contain_mime_type("text/uri-list") {
            let value = clipboard.read_value_future(gdk::FileList::static_type(), NORMAL).await?;
            let files = value.get::<gdk::FileList>().map(|l| l.files()).unwrap_or_default();
            if !files.is_empty() {
                window.transfer(files, dest, false);
            }
        } else if formats.contains_type(gdk::Texture::static_type()) || formats.contain_mime_type("image/png") {
            if let Some(texture) = clipboard.read_texture_future().await? {
                let data = texture.save_to_png_bytes();
                window.created_job("Bild einfügen", Work::new(move |j| {
                    j.write_file(&dest, "Eingefügtes Bild.png", &data)
                }));
            }
        } else {
            window.toast("Die Zwischenablage enthält keine Dateien", false);
        }
        Ok(())
    }

    // ---- Ziehen und Ablegen

    /// Was beim Loslassen über `dest` geschähe; GTK schränkt mit Strg/Umschalt die erlaubten Aktionen vorher ein.
    pub fn drop_action(&self, target: &gtk::DropTarget, dest: Option<&gio::File>) -> Action {
        let Some(actions) = target.current_drop().map(|d| d.actions()) else { return Action::empty() };
        let dragged = self.drag_files.borrow().clone();
        let files = dragged.unwrap_or_else(|| target.value_as::<gdk::FileList>().map_or(vec![], |l| l.files()));
        dest.map_or(Action::empty(), |dest| choose_action(actions, &files, dest))
    }

    pub fn drop_files(
        &self, window: &Rc<Window>, target: &gtk::DropTarget, value: &glib::Value, dest: &gio::File,
    ) -> bool {
        let action = self.drop_action(target, Some(dest));
        let files = value.get::<gdk::FileList>().map(|l| l.files()).unwrap_or_default();
        if action.is_empty() || files.is_empty() {
            return false;
        }
        let dest = dest.clone();
        if dest.has_uri_scheme("trash") {
            window.trash(files);
        } else if action == Action::LINK {
            self.run_job(window, "Verknüpfung erstellen", Work::new(move |j| j.link(&files, &dest)), true, |_, _| ());
        } else {
            window.transfer(files, dest, action == Action::MOVE);
        }
        true
    }

    pub fn add_drop_target(&self, widget: &impl IsA<gtk::Widget>, dest: &gio::File) {
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), Action::COPY | Action::MOVE);
        target.set_preload(true);
        let folder = dest.clone();
        target.connect_motion(move |target, _, _| app().drop_action(target, Some(&folder)));
        let folder = dest.clone();
        target.connect_drop(move |target, value, _, _| {
            let window = target.widget().and_then(|w| app().window_of(&w));
            window.is_some_and(|window| app().drop_files(&window, target, value, &folder))
        });
        widget.add_controller(target);
    }
}

fn clipboard() -> gdk::Clipboard {
    gdk::Display::default().unwrap().clipboard()
}

/// Verschieben auf demselben Laufwerk, sonst kopieren.
fn choose_action(actions: Action, files: &[gio::File], dest: &gio::File) -> Action {
    if files.iter().any(|f| f.equal(dest) || dest.has_prefix(f)) {
        return Action::empty();
    }
    if dest.has_uri_scheme("trash") {
        let inside = files.iter().any(|f| f.has_uri_scheme("trash"));
        return if inside { Action::empty() } else { actions & Action::MOVE };
    }
    if special(dest).is_some() {
        return Action::empty();
    }
    let at_home = !files.is_empty() && files.iter().all(|f| f.parent().is_some_and(|p| p.equal(dest)));
    let moving = !files.is_empty() && files.iter().all(|f| same_drive(f, dest));
    let wanted = if moving { Action::MOVE } else { Action::COPY };
    if at_home && moving && actions.contains(Action::MOVE) {
        return Action::empty();
    }
    [wanted, Action::COPY, Action::MOVE, Action::LINK].into_iter().find(|a| actions.contains(*a))
        .unwrap_or(Action::empty())
}

fn same_drive(a: &gio::File, b: &gio::File) -> bool {
    if a.has_uri_scheme("trash") {
        return true;
    }
    let (Some(a), Some(b)) = (a.path().filter(|_| a.is_native()), b.path().filter(|_| b.is_native())) else {
        return false;
    };
    match (std::fs::symlink_metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_picks_the_expected_action() {
        let all = Action::COPY | Action::MOVE | Action::LINK;
        let dir = std::env::temp_dir().join(format!("fundus-zug-{}", glib::uuid_string_random()));
        std::fs::create_dir_all(dir.join("ziel")).unwrap();
        std::fs::write(dir.join("a"), "a").unwrap();
        let [root, file, dest] = ["", "a", "ziel"].map(|n| gio::File::for_path(dir.join(n)));
        let pick = |actions, dest: &gio::File| choose_action(actions, std::slice::from_ref(&file), dest);
        assert_eq!(pick(all, &dest), Action::MOVE);
        assert_eq!(pick(Action::COPY, &dest), Action::COPY);
        assert_eq!(pick(Action::LINK, &dest), Action::LINK);
        assert_eq!(pick(all, &root), Action::empty()); // liegt schon dort
        assert_eq!(pick(Action::COPY, &root), Action::COPY);
        assert_eq!(pick(all, &trash()), Action::MOVE);
        assert_eq!(pick(all, &start_page()), Action::empty());
        assert_eq!(pick(all, &gio::File::for_uri("sftp://x/y")), Action::COPY);
        assert_eq!(choose_action(all, std::slice::from_ref(&root), &dest), Action::empty()); // in sich selbst
        std::fs::remove_dir_all(dir).unwrap();
    }
}
