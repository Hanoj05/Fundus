//! Kleine Helfer: Dateiinfos lesen, Text formatieren, Hintergrundarbeit, Einstellungen.

use crate::marks::write_atomic;
use crate::ops::{Sendable, name_of};
use gio::FileQueryInfoFlags;
use gtk::{gdk, glib, prelude::*};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "de.aislop.Fundus";
pub const ATTRIBUTES: &str = "standard::*,time::modified,time::created,time::access,unix::mode,owner::user,\
    owner::group,access::*,trash::*,recent::*,metadata::fundus-farbe";
/// Läuft dieser Prozess nur für die Fenster zum Öffnen und Speichern in anderen Apps?
pub fn is_chooser() -> bool {
    std::env::args().nth(1).as_deref() == Some("--auswahl")
}

/// Probestart einer anderen Version: `fundus --probe` baut ein Fenster, ohne es zu zeigen, und endet.
/// install.sh und laufende ältere Versionen verlassen sich darauf, dass das so bleibt.
pub fn is_probe() -> bool {
    std::env::args().nth(1).as_deref() == Some("--probe")
}

/// Leerer Ersatz für Einstellungen und Notizen, damit ein Probestart die eigenen nicht anfasst.
pub fn probe_folder() -> PathBuf {
    glib::user_runtime_dir().join(format!("fundus-probe-{}", std::process::id()))
}

pub const COLOR_KEY: &str = "metadata::fundus-farbe";

pub fn home() -> gio::File {
    gio::File::for_path(glib::home_dir())
}

pub fn start_page() -> gio::File {
    gio::File::for_uri("fundus:///")
}

pub fn trash() -> gio::File {
    gio::File::for_uri("trash:///")
}

/// Name und Symbol der virtuellen Orte.
pub fn special(file: &gio::File) -> Option<(&'static str, &'static str)> {
    Some(match file.uri_scheme()?.as_str() {
        "fundus" => ("Übersicht", "view-grid-symbolic"),
        "trash" => ("Papierkorb", "user-trash-symbolic"),
        "recent" => ("Zuletzt benutzt", "document-open-recent-symbolic"),
        "network" => ("Netzwerk", "network-workgroup-symbolic"),
        _ => return None,
    })
}

use glib::UserDirectory as Dir;
pub const XDG: [(Dir, &str, &str); 6] = [
    (Dir::Desktop, "Schreibtisch", "user-desktop-symbolic"),
    (Dir::Documents, "Dokumente", "folder-documents-symbolic"),
    (Dir::Downloads, "Downloads", "folder-download-symbolic"),
    (Dir::Pictures, "Bilder", "folder-pictures-symbolic"),
    (Dir::Music, "Musik", "folder-music-symbolic"),
    (Dir::Videos, "Videos", "folder-videos-symbolic"),
];

/// Pfad eines XDG-Ordners, außer er zeigt (abgeschaltet) aufs Home-Verzeichnis.
pub fn xdg_path(dir: Dir) -> Option<PathBuf> {
    glib::user_special_dir(dir).filter(|p| *p != glib::home_dir())
}

/// Persönlicher Ordner und XDG-Ordner stehen immer in der Seitenleiste.
pub fn always_shown(file: &gio::File) -> bool {
    file.equal(&home()) || file.path().is_some_and(|path| XDG.iter().any(|(dir, ..)| xdg_path(*dir).as_ref() == Some(&path)))
}

/// Ordner, an denen laut /etc/fstab Laufwerke hängen.
pub fn fstab_dirs(text: &str) -> Vec<PathBuf> {
    text.lines().filter(|l| !l.trim_start().starts_with('#')).filter_map(|l| l.split_whitespace().nth(1))
        .filter(|dir| dir.starts_with('/')).map(|dir| dir.replace("\\040", " ").into()).collect()
}

/// Dateiarten für Suche und Bilder: (Name, Anfänge der MIME-Typen); „Ordner“ ist ein Sonderfall.
pub const KINDS: [(&str, &[&str]); 6] = [
    ("Ordner", &["inode/directory"]),
    ("Dokumente", &["text/", "application/pdf", "application/msword", "application/rtf", "application/epub",
        "application/vnd.oasis.opendocument", "application/vnd.openxmlformats", "application/vnd.ms-"]),
    ("Bilder", &["image/"]),
    ("Musik", &["audio/"]),
    ("Videos", &["video/"]),
    ("Archive", &["application/zip", "application/x-7z", "application/x-tar", "application/x-compressed-tar",
        "application/x-xz-compressed-tar", "application/x-bzip", "application/gzip", "application/vnd.rar",
        "application/x-zstd-compressed-tar", "application/zstd", "application/x-xz"]),
];

pub fn starts_with_any(text: &str, starts: &[&str]) -> bool {
    starts.iter().any(|s| text.starts_with(s))
}

// ---- Einstellungen

#[derive(Serialize, Deserialize, Clone)]
pub struct Prefs {
    pub view: String,
    pub grid_zoom: usize,
    pub list_zoom: usize,
    pub sort: String,
    pub descending: bool,
    pub folders_first: bool,
    pub show_hidden: bool,
    pub single_click: bool,
    pub thumbnails: bool,
    pub sidebar: bool,
    pub details: bool,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
    pub columns: Vec<String>,
    pub timeline: bool,
    /// Seitenleiste in Fächern statt als einfache Liste
    pub drawers: bool,
    /// Einmal am Tag nach einer neuen Version sehen
    pub updates: bool,
}

pub const GRID_SIZES: [i32; 6] = [56, 76, 104, 140, 190, 260];
pub const LIST_SIZES: [i32; 5] = [16, 24, 32, 48, 64];

impl Default for Prefs {
    fn default() -> Self {
        Self {
            view: "grid".into(), grid_zoom: 2, list_zoom: 1, sort: "name".into(), descending: false,
            folders_first: true, show_hidden: false, single_click: false, thumbnails: true, sidebar: true,
            details: false, width: 1180, height: 760, maximized: false,
            columns: ["size", "type", "mtime"].map(String::from).into(), timeline: false,
            drawers: true, updates: true,
        }
    }
}

impl Prefs {
    fn path() -> PathBuf {
        glib::user_config_dir().join("fundus/einstellungen.json")
    }

    /// Unbekannte oder falsch getypte Werte werden einzeln übergangen.
    fn from_text(text: &str) -> Self {
        let mut all = serde_json::to_value(Self::default()).unwrap();
        let saved: serde_json::Map<_, _> = serde_json::from_str(text).unwrap_or_default();
        for (key, value) in saved {
            let Some(slot) = all.get_mut(&key) else { continue };
            let old = std::mem::replace(slot, value);
            if serde_json::from_value::<Self>(all.clone()).is_err() {
                all[&key] = old;
            }
        }
        let mut prefs: Self = serde_json::from_value(all).unwrap();
        prefs.grid_zoom = prefs.grid_zoom.min(GRID_SIZES.len() - 1);
        prefs.list_zoom = prefs.list_zoom.min(LIST_SIZES.len() - 1);
        prefs
    }

    pub fn is_grid(&self) -> bool {
        self.view != "list"
    }

    pub fn has_column(&self, key: &str) -> bool {
        self.columns.iter().any(|c| c == key)
    }
}

thread_local! {
    static PREFS: RefCell<Prefs> =
        RefCell::new(Prefs::from_text(&std::fs::read_to_string(Prefs::path()).unwrap_or_default()));
    /// Referenz halten, sonst verschwindet der Monitor.
    static VOLUMES: gio::VolumeMonitor = gio::VolumeMonitor::get();
}

/// Liest aus den Einstellungen. Nur im Hauptthread.
pub fn pref<T>(read: impl FnOnce(&Prefs) -> T) -> T {
    PREFS.with_borrow(read)
}

pub fn set_pref(write: impl FnOnce(&mut Prefs)) {
    PREFS.with_borrow_mut(write)
}

pub fn save_prefs() {
    if is_chooser() {
        return; // sonst überschriebe die Auswahl, was das eigentliche Fundus inzwischen gespeichert hat
    }
    let text = pref(|p| serde_json::to_string_pretty(p).unwrap());
    if let Err(e) = write_atomic(&Prefs::path(), &text) {
        eprintln!("Einstellungen nicht gespeichert: {e}");
    }
}

pub fn volumes() -> gio::VolumeMonitor {
    VOLUMES.with(Clone::clone)
}

// ---- Dateiinfos

pub fn set_info_file(info: &gio::FileInfo, file: &gio::File) {
    info.set_attribute_object("standard::file", file);
}

pub fn info_file(info: &gio::FileInfo) -> gio::File {
    info.attribute_object("standard::file").and_downcast().expect("Info ohne Datei")
}

/// Ziel hinter virtuellen Einträgen (recent:///, network:///); im Papierkorb der Eintrag selbst.
pub fn real_file(info: &gio::FileInfo) -> gio::File {
    let file = info_file(info);
    match info.attribute_string("standard::target-uri") {
        Some(target) if !file.has_uri_scheme("trash") => gio::File::for_uri(&target),
        _ => file,
    }
}

pub fn is_dir(info: &gio::FileInfo) -> bool {
    use gio::FileType::*;
    matches!(info.file_type(), Directory | Mountable | Shortcut)
        || info.attribute_string("standard::content-type").is_some_and(|t| t == "inode/directory")
}

pub fn content_type(info: &gio::FileInfo) -> String {
    info.attribute_string("standard::content-type")
        .or_else(|| info.attribute_string("standard::fast-content-type"))
        .map_or("application/octet-stream".into(), Into::into)
}

pub fn type_label(info: &gio::FileInfo) -> String {
    if is_dir(info) { "Ordner".into() } else { gio::content_type_get_description(&content_type(info)).into() }
}

pub fn matches_kind(info: &gio::FileInfo, kind: usize) -> bool {
    if kind == 0 { is_dir(info) } else { starts_with_any(&content_type(info), KINDS[kind].1) }
}

pub fn is_archive(info: &gio::FileInfo) -> bool {
    !is_dir(info) && crate::ffi::is_archive_type(&content_type(info))
}

/// Zeitstempel für Sortierung und Anzeige: Löschzeit im Papierkorb, sonst Änderung.
pub fn mtime(info: &gio::FileInfo) -> i64 {
    if let Some(date) = info.attribute_string("trash::deletion-date") {
        return glib::DateTime::from_iso8601(&date, Some(&glib::TimeZone::local())).map_or(0, |d| d.to_unix());
    }
    if info.has_attribute("recent::modified") {
        return info.attribute_int64("recent::modified");
    }
    info.attribute_uint64("time::modified") as i64
}

pub fn query(file: &gio::File) -> Result<gio::FileInfo, glib::Error> {
    let info = file.query_info(ATTRIBUTES, FileQueryInfoFlags::NONE, gio::Cancellable::NONE)?;
    set_info_file(&info, file);
    Ok(info)
}

/// Größe und freier Platz des Laufwerks.
pub fn space(file: &gio::File) -> Option<(u64, u64)> {
    let info = file.query_filesystem_info("filesystem::size,filesystem::free", gio::Cancellable::NONE).ok()?;
    let size = info.attribute_uint64("filesystem::size");
    (size > 0).then(|| (size, info.attribute_uint64("filesystem::free")))
}

pub fn mount_at(file: &gio::File) -> Option<gio::Mount> {
    volumes().mounts().into_iter().find(|m| m.root().equal(file) && !m.is_shadowed())
}

pub fn location_name(file: &gio::File) -> String {
    let root = file.parent().is_none();
    if let Some((name, _)) = special(file).filter(|_| root) {
        name.into()
    } else if file.equal(&home()) {
        "Persönlicher Ordner".into()
    } else if let Some(mount) = mount_at(file) {
        mount.name().into()
    } else if root {
        if file.is_native() {
            return "Dateisystem".into();
        }
        // Freigaben und Server kurz: „ablage“ statt „smb://server/ablage/“
        let address = file.parse_name();
        address.trim_end_matches('/').rsplit('/').next().unwrap_or(&address).into()
    } else {
        name_of(file)
    }
}

/// Pfad für Menschen und Skripte, sonst die Adresse.
pub fn path_or_uri(file: &gio::File) -> String {
    file.path().map_or_else(|| file.uri().into(), |p| p.to_string_lossy().into_owned())
}

// ---- Text

pub fn fmt_size(size: u64) -> String {
    glib::format_size(size).replace('.', ",")
}

pub fn info_size(info: &gio::FileInfo) -> u64 {
    if info.has_attribute("standard::size") { info.size().max(0) as u64 } else { 0 }
}

pub fn fmt_count(n: usize) -> String {
    count_of(n, "Element", "Elemente")
}

pub fn count_of(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// „„Name““ für eine Datei, sonst „3 Elemente“.
pub fn fmt_files(files: &[gio::File]) -> String {
    if let [file] = files { format!("„{}“", name_of(file)) } else { fmt_count(files.len()) }
}

pub fn fmt_date(unix: i64) -> String {
    let (Ok(date), Ok(now)) = (glib::DateTime::from_unix_local(unix), glib::DateTime::now_local()) else {
        return "–".into();
    };
    let julian = |d: &glib::DateTime| {
        let (y, m, d) = d.ymd();
        crate::marks::day(y, m, d).map_or(0, |d| d.julian())
    };
    let format = match julian(&now).wrapping_sub(julian(&date)) {
        _ if unix == 0 => return "–".into(),
        0 => "Heute, %H:%M",
        1 => "Gestern, %H:%M",
        _ => "%d.%m.%Y",
    };
    date.format(format).unwrap_or_default().into()
}

pub fn fmt_date_full(unix: i64) -> String {
    glib::DateTime::from_unix_local(unix).and_then(|d| d.format("%d.%m.%Y, %H:%M:%S")).unwrap_or_default().into()
}

/// Kurzer lesbarer Pfad eines Ordners, mit ~ für das Home-Verzeichnis.
pub fn fmt_folder(file: Option<gio::File>) -> String {
    let Some(file) = file else { return String::new() };
    if file.equal(&home()) {
        "~".into()
    } else if let Some(relative) = home().relative_path(&file) {
        format!("~/{}", relative.display())
    } else {
        file.parse_name().into()
    }
}

pub fn escape(text: &str) -> glib::GString {
    glib::markup_escape_text(text)
}

pub fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    if on { widget.add_css_class(class) } else { widget.remove_css_class(class) }
}

// ---- Ausführen

/// Führt work() in einem Arbeits-Thread aus, danach done(ergebnis) im Hauptthread.
/// work darf nichts von der Oberfläche mitnehmen, siehe `Sendable`.
pub fn background<T: 'static>(work: impl FnOnce() -> T + 'static, done: impl FnOnce(T) + 'static) {
    let work = Sendable(work);
    glib::spawn_future_local(async move {
        if let Ok(result) = gio::spawn_blocking(move || Sendable(work.take()())).await {
            done(result.take());
        }
    });
}

pub fn launch_context() -> gdk::AppLaunchContext {
    let context = gdk::Display::default().unwrap().app_launch_context();
    context.unsetenv("LANGUAGE"); // unsere erzwungene Sprache nicht vererben
    if let Ok(original) = std::env::var("FUNDUS_LANGUAGE") {
        context.setenv("LANGUAGE", original);
    }
    context.unsetenv("FUNDUS_LANGUAGE");
    if is_chooser() {
        context.unsetenv("ADW_DISABLE_PORTAL");
        context.unsetenv("GDK_DEBUG");
    }
    context
}

/// Startet Programme mit der Umgebung, die der Benutzer eingestellt hat.
pub fn launcher() -> gio::SubprocessLauncher {
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
    launcher.set_environ(&launch_context().environment());
    launcher
}

fn script_folder() -> PathBuf {
    glib::user_data_dir().join("nautilus/scripts")
}

/// Namen der ausführbaren Skripte von GNOME Dateien.
// shortcut: Unterordner fehlen, einbauen sobald jemand Skripte in Ordnern sortiert
pub fn scripts() -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(script_folder()).into_iter().flatten().flatten()
        .filter(|entry| entry.path().metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
        .filter_map(|entry| entry.file_name().into_string().ok()).filter(|name| !name.starts_with('.')).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Übergibt die Auswahl so, wie es GNOME Dateien tut.
pub fn run_script(name: &str, here: &gio::File, files: &[gio::File]) -> Result<(), glib::Error> {
    let lines = |texts: Vec<String>| texts.iter().map(|t| format!("{t}\n")).collect::<String>();
    let paths: Vec<_> = files.iter().filter_map(|f| f.path()).collect();
    let folder = here.path().unwrap_or_else(glib::home_dir);
    let launcher = launcher();
    launcher.set_cwd(&folder);
    launcher.setenv("NAUTILUS_SCRIPT_CURRENT_URI", here.uri(), true);
    launcher.setenv("NAUTILUS_SCRIPT_SELECTED_URIS", lines(files.iter().map(|f| f.uri().into()).collect()), true);
    launcher.setenv("NAUTILUS_SCRIPT_SELECTED_FILE_PATHS",
        lines(paths.iter().map(|p| p.to_string_lossy().into_owned()).collect()), true);
    let mut command = vec![script_folder().join(name).into_os_string()];
    command.extend(paths.iter().map(|p| p.strip_prefix(&folder).unwrap_or(p).as_os_str().to_owned()));
    launcher.spawn(&command.iter().map(|part| part.as_os_str()).collect::<Vec<_>>())?;
    Ok(())
}

pub fn open_terminal(path: &Path) -> Result<(), String> {
    let terminals = [("ptyxis", "--new-window -d"), ("kgx", "--working-directory"),
        ("gnome-terminal", "--working-directory"), ("konsole", "--workdir"), ("xdg-terminal-exec", ""),
        ("xfce4-terminal", "--working-directory"), ("mate-terminal", "--working-directory"),
        ("qterminal", "--workdir"), ("cosmic-term", ""), ("ghostty", ""), ("kitty", ""), ("alacritty", ""),
        ("foot", ""), ("x-terminal-emulator", ""), ("xterm", "")];
    let (name, option) = terminals.into_iter().find(|(name, _)| glib::find_program_in_path(name).is_some())
        .ok_or("Kein Terminal gefunden.")?;
    let path = glib::shell_quote(path);
    let path = path.to_string_lossy();
    let command = if option.is_empty() { format!("env -C {path} {name}") } else { format!("{name} {option} {path}") };
    // create_from_commandline deutet % als Feldcode
    gio::AppInfo::create_from_commandline(command.replace('%', "%%"), Some(name), gio::AppInfoCreateFlags::NONE)
        .and_then(|app| app.launch(&[], Some(&launch_context())))
        .map_err(|e| e.message().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drives_from_fstab() {
        let text = "# Kommentar\n\nUUID=1 / btrfs ro 0 0\nUUID=2 /mnt/games ext4 defaults 0 2\n\
            UUID=3 none swap sw 0 0\nUUID=4\t/mnt/Alte\\040Platte ntfs x 0 0\n";
        assert_eq!(fstab_dirs(text), ["/", "/mnt/games", "/mnt/Alte Platte"].map(PathBuf::from));
    }

    #[test]
    fn broken_prefs_fall_back_one_by_one() {
        let prefs = Prefs::from_text(r#"{"view": "list", "grid_zoom": 99, "width": "breit", "neu": 1}"#);
        assert_eq!((prefs.view.as_str(), prefs.grid_zoom, prefs.width), ("list", 5, 1180));
        assert!(Prefs::from_text("{kaputt").folders_first);
    }

    #[test]
    fn folders_are_short() {
        assert_eq!(fmt_folder(Some(home())), "~");
        assert_eq!(fmt_folder(Some(home().child("x y"))), "~/x y");
        assert_eq!(fmt_folder(Some(gio::File::for_path("/usr"))), "/usr");
    }
}
