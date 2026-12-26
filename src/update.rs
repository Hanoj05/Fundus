//! Neue Versionen: Fundus sieht einmal am Tag bei GitHub nach. Geholt, eingespielt und neu gestartet wird erst auf
//! Klick, danach sind dieselben Tabs wieder offen.

use crate::app::app;
use crate::dialogs::show_errors;
use crate::marks::write_atomic;
use crate::ops::{Progress, Stop, Work};
use crate::util::*;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib::{self, ControlFlow};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use std::{fs, io};

const LATEST: &str = "https://api.github.com/repos/Hanoj05/Fundus/releases/latest";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const DAY: i64 = 24 * 60 * 60;

/// Hierhin spielt install.sh Fundus ein.
fn program() -> PathBuf {
    glib::home_dir().join(".local/bin/fundus")
}

/// Hier hebt install.sh die Version davor auf.
fn previous() -> PathBuf {
    program().with_file_name(".fundus-vorher")
}

/// Läuft gerade genau das Programm, das eingespielt ist?
fn is_current() -> bool {
    let id = |path: &Path| path.metadata().map(|m| (m.dev(), m.ino())).ok();
    let running = id(Path::new("/proc/self/exe"));
    running.is_some() && running == id(&program())
}

/// Eine Version, die auf GitHub liegt.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Release {
    version: String,
    url: String,
    sha256: String,
    size: u64,
}

impl Release {
    /// Aus der Antwort von GitHub; None, wenn nichts dabei ist, was auf diesen Rechner passt und sich prüfen lässt.
    fn from_json(text: &str) -> Option<Self> {
        let answer: serde_json::Value = serde_json::from_str(text).ok()?;
        let version = answer["tag_name"].as_str()?.strip_prefix('v').filter(|v| numbers(v).is_some())?;
        let name = format!("fundus-{}.tar.gz", std::env::consts::ARCH);
        let file = answer["assets"].as_array()?.iter().find(|file| file["name"] == name.as_str())?;
        Some(Self {
            version: version.into(),
            url: file["browser_download_url"].as_str()?.into(),
            sha256: file["digest"].as_str()?.strip_prefix("sha256:")?.into(),
            size: file["size"].as_u64()?,
        })
    }
}

/// „2.10.0“ als Zahlen, sonst läge es vor „2.9.0“.
fn numbers(version: &str) -> Option<[u32; 3]> {
    version.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<_>>>()?.try_into().ok()
}

/// Ein Fenster, wie es nach dem Neustart wiederkommt.
#[derive(Serialize, Deserialize)]
struct Session {
    tabs: Vec<String>,
    open: i32,
    width: i32,
    height: i32,
    maximized: bool,
}

impl Session {
    fn open(self) -> Rc<Window> {
        set_pref(|p| (p.width, p.height, p.maximized) = (self.width, self.height, self.maximized));
        let window = app().show(self.tabs.iter().map(|uri| (gio::File::for_uri(uri), vec![])).collect(), "");
        if (0..window.tabs.n_pages()).contains(&self.open) {
            window.tabs.set_selected_page(&window.tabs.nth_page(self.open));
        }
        window
    }
}

/// Was einen Neustart überdauert.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct State {
    /// Wann GitHub zuletzt geantwortet hat
    pub checked: i64,
    found: Option<Release>,
    /// Version, auf die niemand mehr hinweist
    dismissed: String,
    windows: Vec<Session>,
}

impl State {
    fn path() -> PathBuf {
        glib::user_state_dir().join("fundus-update.json")
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    /// Eine Version wird geholt oder ausprobiert
    Working,
    /// Eingespielt ist inzwischen ein anderes Programm als das, das läuft
    Replaced,
    /// Neustart, sobald nichts mehr läuft
    Waiting,
    Leaving,
}

#[derive(Default)]
pub struct Updates {
    /// Nur das eingespielte Programm kümmert sich um neue Versionen, nicht eines aus dem Bauordner oder einem Paket
    pub active: Cell<bool>,
    pub state: RefCell<State>,
    phase: Cell<Phase>,
    asking: Cell<bool>,
    monitor: RefCell<Option<gio::FileMonitor>>,
}

impl Updates {
    pub fn start(&self) {
        if !is_current() {
            return;
        }
        self.active.set(true);
        let saved = fs::read_to_string(State::path()).ok().and_then(|text| serde_json::from_str(&text).ok());
        self.state.replace(saved.unwrap_or_default());
        let file = gio::File::for_path(program());
        if let Ok(monitor) = file.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
            monitor.connect_changed(|_, _, _, _| app().updates.look());
            self.monitor.replace(Some(monitor));
        }
    }

    /// Ändert den gemerkten Stand; false, wenn er sich nicht speichern lässt.
    fn change(&self, change: impl FnOnce(&mut State)) -> bool {
        change(&mut self.state.borrow_mut());
        let text = serde_json::to_string_pretty(&*self.state.borrow()).unwrap();
        write_atomic(&State::path(), &text).inspect_err(|e| eprintln!("Stand nicht gespeichert: {e}")).is_ok()
    }

    fn set_phase(&self, phase: Phase) {
        self.phase.set(phase);
        app().windows().iter().for_each(|w| w.update_news());
    }

    /// Neuere Version, auch wenn ihr Hinweis ausgeblendet ist.
    fn newer(&self) -> Option<Release> {
        let found = self.state.borrow().found.clone();
        found.filter(|r| self.active.get() && pref(|p| p.updates) && numbers(&r.version) > numbers(VERSION))
    }

    pub fn offer(&self) -> Option<String> {
        self.newer().map(|release| release.version)
    }

    pub fn has_previous(&self) -> bool {
        self.active.get() && previous().exists()
    }

    /// Hinweis für die Seitenleiste: was los ist und was ein Klick tut.
    pub fn news(&self) -> Option<(String, &'static str)> {
        match self.phase.get() {
            Phase::Idle => self.offer().filter(|version| *version != self.state.borrow().dismissed)
                .map(|version| (format!("Fundus {version} ist da"), "Jetzt aktualisieren")),
            Phase::Replaced => Some(("Fundus ist aktualisiert".into(), "Jetzt neu starten")),
            Phase::Waiting => Some(("Startet gleich neu".into(), "Sobald alles andere fertig ist")),
            Phase::Working | Phase::Leaving => None,
        }
    }

    /// Sieht nach, wenn das einen Tag her ist. Ohne Netz klappt es bei einem der nächsten Male.
    pub fn check(&self) {
        self.set_phase(self.phase.get());
        let now = glib::real_time() / 1_000_000;
        let fresh = (0..DAY).contains(&(now - self.state.borrow().checked));
        if !self.active.get() || !pref(|p| p.updates) || fresh || self.asking.replace(true) {
            return;
        }
        // die Tests fragen einen eigenen Server
        let address = std::env::var("FUNDUS_UPDATE_URL").unwrap_or_else(|_| LATEST.into());
        background(move || get(&address, &Progress::default()), move |answer| {
            let updates = &app().updates;
            updates.asking.set(false);
            match answer {
                Ok(text) => {
                    let found = Release::from_json(&String::from_utf8_lossy(&text));
                    updates.change(|state| (state.checked, state.found) = (now, found));
                    updates.set_phase(updates.phase.get());
                }
                Err(e) => eprintln!("Suche nach einer neuen Version: {e}"),
            }
        });
    }

    /// Hat jemand das Programm ausgetauscht, etwa ./install.sh?
    fn look(&self) {
        if self.phase.get() == Phase::Idle && program().exists() && !is_current() {
            self.set_phase(Phase::Replaced);
        }
    }

    /// Klick auf den Hinweis.
    pub fn go(&self, window: &Rc<Window>) {
        match (self.phase.get(), self.newer()) {
            (Phase::Replaced, _) => self.restart(),
            (Phase::Idle, Some(release)) => {
                self.set_phase(Phase::Working);
                let title = format!("Fundus {} einspielen", release.version);
                let folder = glib::user_cache_dir().join("fundus-update");
                let work = Work::new(move |job| install(&release, &folder, &job.progress).map_err(|stop| match stop {
                    Stop::Failed(e) => fail(&format!("{}\n\nFundus {VERSION} läuft unverändert weiter.", e.message())),
                    Stop::Cancelled => Stop::Cancelled,
                }));
                app().run_job(window, &title, work, false, |_, job| {
                    let updates = &app().updates;
                    updates.set_phase(Phase::Idle);
                    updates.look();
                    if updates.phase.get() == Phase::Replaced && !job.progress.cancellable.is_cancelled() {
                        updates.restart();
                    }
                });
            }
            _ => {}
        }
    }

    pub fn dismiss(&self) {
        match self.phase.get() {
            Phase::Idle => if let Some(version) = self.offer() {
                self.change(|state| state.dismissed = version);
            },
            Phase::Replaced | Phase::Waiting => self.phase.set(Phase::Idle),
            Phase::Working | Phase::Leaving => {}
        }
        self.set_phase(self.phase.get());
    }

    /// Wechselt zur Version davor. Die jetzige bleibt dafür liegen, und niemand weist mehr auf sie hin.
    pub fn go_back(&self, window: &Rc<Window>) {
        if !matches!(self.phase.get(), Phase::Idle | Phase::Replaced) {
            return;
        }
        self.set_phase(Phase::Working);
        let window = window.clone();
        background(|| {
            run(Command::new("timeout").arg("30").arg(previous()).arg("--probe"))?;
            swap(&program(), &previous())
        }, move |result| {
            let updates = &app().updates;
            updates.set_phase(Phase::Idle);
            match result {
                Ok(()) => {
                    updates.change(|state| state.dismissed = VERSION.into());
                    updates.restart();
                }
                Err(e) => show_errors(&window, "Vorherige Version", &[(String::new(), e.to_string())]),
            }
        });
    }

    // ---- Neustart

    fn restart(&self) {
        self.set_phase(Phase::Waiting);
        glib::timeout_add_local(Duration::from_millis(100), || app().updates.try_restart());
    }

    /// Wer alles schließt, will danach kein neues Fenster.
    pub fn cancel_restart(&self) {
        if self.phase.get() == Phase::Waiting {
            self.set_phase(Phase::Replaced);
        }
    }

    /// Geht erst, wenn kein Vorgang mehr läuft und kein Dialog offen ist.
    fn try_restart(&self) -> ControlFlow {
        let (app, windows) = (app(), app().windows());
        if self.phase.get() != Phase::Waiting {
            return ControlFlow::Break; // inzwischen abgesagt
        }
        if !app.jobs.borrow().is_empty() || windows.iter().any(|w| w.widget.visible_dialog().is_some()) {
            return ControlFlow::Continue;
        }
        if !self.change(|state| state.windows = sessions()) {
            self.set_phase(Phase::Replaced); // sonst wären die Tabs weg
            return ControlFlow::Break;
        }
        self.phase.set(Phase::Leaving);
        windows.iter().for_each(|w| w.widget.close());
        app.gtk.quit();
        ControlFlow::Break
    }

    pub fn is_leaving(&self) -> bool {
        self.phase.get() == Phase::Leaving
    }

    /// Öffnet die Fenster von vor dem Neustart; false, wenn es keine gibt.
    pub fn reopen(&self) -> bool {
        let mut windows = std::mem::take(&mut self.state.borrow_mut().windows);
        let Some(front) = windows.pop() else { return false };
        self.change(|_| ());
        let show = || front.open().toast(&format!("Fundus {VERSION} läuft jetzt"), false);
        if windows.is_empty() {
            show();
        } else {
            windows.into_iter().for_each(|window| drop(window.open()));
            // Vorn liegt, was zuletzt erscheint; gleichzeitig geöffnet wäre das Zufall
            glib::timeout_add_local_once(Duration::from_millis(300), show);
        }
        true
    }
}

/// Die offenen Fenster, das vordere zuletzt.
fn sessions() -> Vec<Session> {
    let mut windows = app().windows();
    windows.sort_by_key(|w| w.widget.is_active());
    windows.iter().map(|w| {
        let (width, height) = w.widget.default_size();
        Session {
            tabs: w.browsers().iter().map(|b| b.here().uri().into()).collect(),
            open: w.tabs.selected_page().map_or(0, |page| w.tabs.page_position(&page)),
            width, height, maximized: w.widget.is_maximized(),
        }
    }).collect()
}

/// Wird an Ort und Stelle zum eingespielten Programm und kehrt nur zurück, wenn das nicht geht. Ein zweiter Prozess
/// ginge mit unter, wenn der erste als Dienst gestartet wurde.
pub fn become_installed() {
    // Hält dieser Prozess den Namen noch, meint das neue Programm, Fundus liefe schon, und beendet sich
    if let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        let _ = bus.close_sync(gio::Cancellable::NONE);
    }
    let mut command = Command::new(program());
    match std::env::var_os("FUNDUS_LANGUAGE") {
        Some(original) => command.env("LANGUAGE", original),
        None => command.env_remove("LANGUAGE"),
    };
    eprintln!("Neustart: {}", command.env_remove("FUNDUS_LANGUAGE").exec());
}

// ---- Holen und einspielen

fn fail(text: &str) -> Stop {
    Stop::Failed(glib::Error::new(gio::IOErrorEnum::Failed, text))
}

/// Holt eine Adresse mit einer eigenen, knappen Anfrage: Über gvfs ginge jedes Mal die eingestellte Sprache mit.
/// HTTP/1.0, weil die Antwort dann in einem Stück kommt und mit der Verbindung endet.
fn get(url: &str, progress: &Progress) -> Result<Vec<u8>, glib::Error> {
    let error = |text: &str| glib::Error::new(gio::IOErrorEnum::Failed, text);
    let (mut url, stop) = (url.to_string(), Some(&progress.cancellable));
    for _ in 0..5 {
        let uri = glib::Uri::parse(&url, glib::UriFlags::ENCODED)?;
        let secure = uri.scheme() == "https";
        let client = gio::SocketClient::new();
        client.set_tls(secure);
        client.set_timeout(30);
        let stream = client.connect_to_uri(&url, if secure { 443 } else { 80 }, stop)?;
        let target = uri.query().map_or(uri.path().into(), |query| format!("{}?{query}", uri.path()));
        let host = uri.host().unwrap_or_default();
        let request = format!("GET {target} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: Fundus\r\n\r\n");
        let (_, unsent) = stream.output_stream().write_all(request.as_bytes(), stop)?;
        unsent.map_or(Ok(()), Err)?;
        let mut data = vec![];
        loop {
            match stream.input_stream().read_bytes(1 << 16, stop) {
                Ok(part) if part.is_empty() => break,
                Ok(part) => data.extend_from_slice(&part),
                // manche Server legen einfach auf; ob alles da ist, zeigt danach der Inhalt
                Err(e) if e.matches(gio::TlsError::Eof) => break,
                Err(e) => return Err(e),
            }
            progress.done.store(data.len() as u64, Relaxed);
        }
        let end = data.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| error("Keine Antwort vom Server."))?;
        let head = String::from_utf8_lossy(&data[..end]);
        let code = head.split(' ').nth(1).unwrap_or_default();
        if code == "200" {
            return Ok(data.split_off(end + 4));
        }
        let location = head.lines().filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("location")).map(|(_, value)| value.trim());
        let Some(location) = location.filter(|_| code.starts_with('3')) else {
            return Err(error(&format!("Der Server antwortet mit {code}.")));
        };
        url = glib::Uri::resolve_relative(Some(&url), location, glib::UriFlags::ENCODED)?.into();
    }
    Err(error("Der Server verweist immer weiter."))
}

/// Holt und prüft das Archiv. Alles Weitere tut das install.sh darin: ausprobieren, tauschen, die alte Version aufheben.
fn install(release: &Release, folder: &Path, progress: &Progress) -> Result<(), Stop> {
    progress.total.store(release.size, Relaxed);
    let archive = get(&release.url, progress)?;
    let sum = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &archive);
    if sum.is_none_or(|sum| sum != release.sha256) {
        return Err(fail("Der Download ist beschädigt."));
    }
    progress.total.store(0, Relaxed);
    *progress.detail.lock().unwrap() = "Wird ausprobiert …".into();
    let _ = fs::remove_dir_all(folder);
    let result = (|| {
        fs::create_dir_all(folder)?;
        fs::write(folder.join("neu.tar.gz"), &archive)?;
        run(Command::new("tar").args(["-xzf", "neu.tar.gz"]).current_dir(folder))?;
        run(&mut Command::new(folder.join("fundus/install.sh")))
    })();
    let _ = fs::remove_dir_all(folder);
    result.map_err(|e| fail(&format!("Die neue Version lässt sich hier nicht einspielen.\n\n{e}")))
}

/// Wartet auf ein Programm. Scheitert es, steht im Fehler, was es zu sagen hatte.
fn run(command: &mut Command) -> io::Result<()> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    let text = [output.stdout, output.stderr].concat();
    Err(io::Error::other(String::from_utf8_lossy(&text).trim()))
}

/// Tauscht zwei Programme; `program` ist dabei in jedem Moment vollständig.
fn swap(program: &Path, previous: &Path) -> io::Result<()> {
    let spare = program.with_file_name("fundus.neu");
    fs::rename(previous, &spare)?;
    fs::hard_link(program, previous).and_then(|()| fs::rename(&spare, program)).inspect_err(|_| {
        let _ = fs::rename(&spare, previous);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("fundus-update-{}", glib::uuid_string_random()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    /// Kleiner Server, der jeden Pfad mit der passenden Antwort bedient und sich die Anfragen merkt.
    fn server(answers: Vec<(&'static str, Vec<u8>)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::<Mutex<Vec<String>>>::default();
        let log = seen.clone();
        std::thread::spawn(move || for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(&stream).lines().map(|l| l.unwrap()).take_while(|l| !l.is_empty());
            let request: Vec<_> = lines.collect();
            let path = request[0].split(' ').nth(1).unwrap().to_string();
            log.lock().unwrap().push(request.join("\n"));
            let answer = answers.iter().find(|(p, _)| *p == path).map(|(_, answer)| &answer[..]);
            stream.write_all(answer.unwrap_or(b"HTTP/1.1 404 Not Found\r\n\r\nweg")).unwrap();
        });
        (address, seen)
    }

    fn ok(body: &[u8]) -> Vec<u8> {
        [b"HTTP/1.1 200 OK\r\nServer: x\r\n\r\n", body].concat()
    }

    fn answer(tag: &str, name: &str, digest: &str) -> String {
        format!(r#"{{"tag_name": "{tag}", "body": "Neu", "assets": [
            {{"name": "anderes.txt", "size": 1, "digest": "sha256:0", "browser_download_url": "https://x/anderes"}},
            {{"name": "{name}", "size": 7, "digest": {digest}, "browser_download_url": "https://x/y"}}]}}"#)
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(numbers("2.10.3"), Some([2, 10, 3]));
        assert!(numbers("2.10.0") > numbers("2.9.9"));
        for bad in ["", "2.1", "2.1.0.1", "2.1.0-beta", "neu"] {
            assert_eq!(numbers(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_takes_what_fits_and_can_be_checked() {
        let mine = format!("fundus-{}.tar.gz", std::env::consts::ARCH);
        let release = Release { version: "2.1.0".into(), url: "https://x/y".into(), sha256: "ab".into(), size: 7 };
        assert_eq!(Release::from_json(&answer("v2.1.0", &mine, r#""sha256:ab""#)), Some(release));
        for (tag, name, digest) in [
            ("v2.1.0", "fundus-toaster.tar.gz", r#""sha256:ab""#), // anderer Prozessor
            ("v2.1.0", &mine, "null"), ("v2.1.0", &mine, r#""md5:ab""#), // nicht prüfbar
            ("nightly", &mine, r#""sha256:ab""#), ("v2.x", &mine, r#""sha256:ab""#),
        ] {
            assert_eq!(Release::from_json(&answer(tag, name, digest)), None, "{tag} {name} {digest}");
        }
        assert_eq!(Release::from_json("<html>Anmeldung im Hotel</html>"), None);
    }

    #[test]
    fn request_says_nothing_about_the_user() {
        let (address, seen) = server(vec![("/neu?a=b%20c", ok(b"hallo\r\n\r\nwelt"))]);
        assert_eq!(get(&format!("{address}/neu?a=b%20c"), &Progress::default()).unwrap(), b"hallo\r\n\r\nwelt");
        let host = address.trim_start_matches("http://").split(':').next().unwrap();
        assert_eq!(*seen.lock().unwrap(), [format!("GET /neu?a=b%20c HTTP/1.0\nHost: {host}\nUser-Agent: Fundus")]);
    }

    #[test]
    fn follows_redirects_and_reports_errors() {
        let (target, _) = server(vec![("/da", ok(b"da"))]);
        let moved = format!("HTTP/1.1 302 Found\r\nlocation: {target}/da\r\n\r\n");
        let (address, _) = server(vec![("/weiter", moved.into_bytes()),
            ("/kreis", b"HTTP/1.1 302 Found\r\nLocation: /kreis\r\n\r\n".into()), ("/quatsch", b"???".into())]);
        let get = |path: &str| get(&format!("{address}{path}"), &Progress::default());
        assert_eq!(get("/weiter").unwrap(), b"da");
        assert!(get("/fehlt").unwrap_err().message().contains("404"));
        assert!(get("/kreis").is_err());
        assert!(get("/quatsch").is_err());
    }

    #[test]
    fn cancelled_download_ends_at_once() {
        let (address, _) = server(vec![("/", ok(b"x"))]);
        let progress = Progress::default();
        progress.cancellable.cancel();
        assert!(get(&address, &progress).unwrap_err().matches(gio::IOErrorEnum::Cancelled));
    }

    /// Ein Archiv, dessen install.sh nur `script` tut.
    fn archive(script: &str) -> Vec<u8> {
        let folder = Folder::new();
        fs::create_dir(folder.0.join("fundus")).unwrap();
        fs::write(folder.0.join("install.sh"), format!("#!/bin/sh\n{script}\n")).unwrap();
        let make = "mv install.sh fundus && chmod +x fundus/install.sh && tar -czf neu.tar.gz fundus";
        assert!(Command::new("sh").args(["-c", make]).current_dir(&folder.0).status().unwrap().success());
        fs::read(folder.0.join("neu.tar.gz")).unwrap()
    }

    /// Spielt ein Archiv ein und sagt, ob sein Skript lief und was gemeldet wurde.
    fn try_install(script: &str, sha256: Option<&str>) -> (bool, Result<(), String>) {
        let (folder, done) = (Folder::new(), Folder::new());
        let data = archive(&format!("touch '{}/lief'\n{script}", done.0.display()));
        let sum = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &data).unwrap();
        let size = data.len() as u64;
        let (address, _) = server(vec![("/neu", ok(&data))]);
        let release = Release { version: "9.0.0".into(), url: format!("{address}/neu"), size,
            sha256: sha256.unwrap_or(&sum).into() };
        let result = install(&release, &folder.0.join("arbeit"), &Progress::default());
        assert!(!folder.0.join("arbeit").exists(), "Arbeitsordner bleibt liegen");
        (done.0.join("lief").exists(), result.map_err(|stop| match stop {
            Stop::Failed(e) => e.message().into(),
            Stop::Cancelled => "abgebrochen".into(),
        }))
    }

    #[test]
    fn good_archive_installs_itself() {
        assert_eq!(try_install("exit 0", None), (true, Ok(())));
    }

    #[test]
    fn broken_download_is_never_run() {
        let (ran, result) = try_install("exit 0", Some("00"));
        assert!(!ran && result.unwrap_err().contains("beschädigt"));
    }

    #[test]
    fn failed_install_passes_on_the_reason() {
        let (ran, result) = try_install("echo zu alt; exit 1", None);
        assert!(ran && result.unwrap_err().contains("zu alt"));
    }

    #[test]
    fn going_back_can_be_undone() {
        let folder = Folder::new();
        let (program, previous) = (folder.0.join("fundus"), folder.0.join(".fundus-vorher"));
        fs::write(&program, "neu").unwrap();
        fs::write(&previous, "alt").unwrap();
        let read = || [&program, &previous].map(|p| fs::read_to_string(p).unwrap());
        swap(&program, &previous).unwrap();
        assert_eq!(read(), ["alt", "neu"]);
        swap(&program, &previous).unwrap();
        assert_eq!(read(), ["neu", "alt"]);
        fs::remove_file(&previous).unwrap();
        assert!(swap(&program, &previous).is_err());
        assert_eq!(fs::read_to_string(&program).unwrap(), "neu"); // ohne alte Version bleibt alles, wie es ist
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }
}
