//! Merkzettel: Notiz, Wiedervorlage und Haltbarkeit je lokalem Pfad, gespeichert als JSON.
//!
//! shortcut: Verschiebt ein anderes Programm die Datei, bleibt der Eintrag am alten Pfad zurück.
//! Bei Bedarf zusätzlich über die Inode suchen.

use gtk::glib;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{fs, io};

pub type Day = glib::Date;

pub fn today() -> Day {
    let (y, m, d) = glib::DateTime::now_local().unwrap().ymd();
    day(y, m, d).unwrap()
}

pub fn day(year: i32, month: i32, day: i32) -> Option<Day> {
    let month: glib::DateMonth = unsafe { glib::translate::from_glib(month) };
    Day::from_dmy(day.try_into().ok()?, month, year.try_into().ok()?).ok()
}

pub fn plus(day: &Day, days: i32) -> Day {
    Day::from_julian((day.julian() as i32 + days) as u32).unwrap()
}

pub fn days_between(from: &Day, to: &Day) -> i32 {
    to.julian() as i32 - from.julian() as i32
}

/// „24.12.2026“
pub fn full_date(day: &Day) -> String {
    format!("{:02}.{:02}.{}", day.day(), month(day), day.year())
}

fn month(day: &Day) -> i32 {
    use glib::translate::IntoGlib;
    day.month().into_glib()
}

fn parse(text: &str) -> Option<Day> {
    let mut parts = text.splitn(3, '-').map(|p| p.parse().ok());
    day(parts.next()??, parts.next()??, parts.next()??)
}

/// Kurzform für die Marke auf dem Bild: „heute“, „3 Tage“, „28.12.“.
pub fn day_label(day: &Day, today: &Day) -> String {
    match days_between(today, day) {
        ..0 => "fällig".into(),
        0 => "heute".into(),
        1 => "morgen".into(),
        left @ 2..7 => format!("{left} Tage"),
        _ => format!("{:02}.{:02}.", day.day(), month(day)),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    Due,
    Expire,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Entry {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expire: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inode: Option<u64>,
}

impl Entry {
    pub fn day(&self, key: Key) -> Option<Day> {
        parse(if key == Key::Due { self.due.as_ref()? } else { self.expire.as_ref()? })
    }
}

pub struct Marks {
    path: PathBuf,
    pub data: BTreeMap<String, Entry>,
}

impl Marks {
    pub fn load(path: PathBuf) -> Self {
        let read = fs::read_to_string(&path).and_then(|t| Ok(serde_json::from_str(&t)?));
        let data = read.unwrap_or_else(|e| {
            if e.kind() != ErrorKind::NotFound {
                // beschädigte Datei aufheben statt beim nächsten Speichern zu überschreiben
                let _ = fs::rename(&path, path.with_extension("defekt"));
            }
            BTreeMap::new()
        });
        Self { path, data }
    }

    /// Vor jeder Änderung: Fundus und seine Auswahlfenster schreiben in dieselbe Datei.
    pub fn reload(&mut self) {
        *self = Self::load(std::mem::take(&mut self.path));
    }

    fn save(&self) -> io::Result<()> {
        write_atomic(&self.path, &serde_json::to_string_pretty(&self.data)?)
    }

    pub fn get(&self, path: Option<&Path>) -> Option<&Entry> {
        self.data.get(path?.to_str()?)
    }

    fn change(&mut self, paths: &[PathBuf], edit: impl Fn(&mut Entry, &str) -> io::Result<()>) -> io::Result<()> {
        // shortcut: Pfade, die kein gültiges UTF-8 sind, bekommen keine Merkzettel; JSON kennt sie nicht
        for path in paths.iter().filter_map(|p| p.to_str()) {
            let entry = self.data.entry(path.to_string()).or_default();
            let result = edit(entry, path);
            if *entry == Entry::default() {
                self.data.remove(path);
            }
            result?;
        }
        self.save()
    }

    pub fn set_note(&mut self, paths: &[PathBuf], note: &str) -> io::Result<()> {
        self.change(paths, |entry, _| {
            entry.note = (!note.is_empty()).then(|| note.to_string());
            Ok(())
        })
    }

    pub fn set_day(&mut self, paths: &[PathBuf], key: Key, day: Option<&Day>) -> io::Result<()> {
        self.change(paths, |entry, path| {
            let text = day.map(|d| format!("{:04}-{:02}-{:02}", d.year(), month(d), d.day()));
            if key == Key::Due {
                entry.due = text;
            } else {
                (entry.expire, entry.inode) = (None, None);
                if text.is_some() {
                    entry.inode = Some(fs::symlink_metadata(path)?.ino());
                    entry.expire = text;
                }
            }
            Ok(())
        })
    }

    /// Zieht Einträge mit, wenn Dateien oder ganze Ordner umziehen; true, wenn sich etwas geändert hat.
    pub fn moved(&mut self, pairs: &[(PathBuf, PathBuf)]) -> io::Result<bool> {
        let mut changed = false;
        let mut result = BTreeMap::new();
        for (path, mut entry) in std::mem::take(&mut self.data) {
            let new = pairs.iter().find_map(|(old, new)| {
                let rest = Path::new(&path).strip_prefix(old).ok()?;
                let target = if rest.as_os_str().is_empty() { new.clone() } else { new.join(rest) };
                target.into_os_string().into_string().ok()
            });
            if let Some(new) = &new {
                changed = true;
                // auf anderem Laufwerk eine neue Inode
                if let (Some(inode), Ok(meta)) = (&mut entry.inode, fs::symlink_metadata(new)) {
                    *inode = meta.ino();
                }
            }
            result.insert(new.unwrap_or(path), entry);
        }
        self.data = result;
        if changed {
            self.save()?;
        }
        Ok(changed)
    }

    /// (Pfad, Tag) mit `key` bis in `days` Tagen, frühestes zuerst; fehlende Dateien ausgelassen.
    pub fn upcoming(&self, key: Key, days: i32, today: &Day) -> Vec<(PathBuf, Day)> {
        let mut found: Vec<_> = self.data.iter()
            .filter_map(|(path, entry)| Some((PathBuf::from(path), entry.day(key)?)))
            .filter(|(path, day)| days_between(today, day) <= days && fs::symlink_metadata(path).is_ok())
            .collect();
        found.sort_by_key(|(path, day)| (day.julian(), path.clone()));
        found
    }

    /// Abgelaufene Dateien; ihre Einträge verschwinden.
    /// Liegt am Pfad inzwischen eine andere Datei, wird sie verschont.
    pub fn take_expired(&mut self, today: &Day) -> Vec<PathBuf> {
        let due = self.upcoming(Key::Expire, 0, today);
        let mut result = vec![];
        for (path, _) in &due {
            let Some(key) = path.to_str() else { continue };
            let entry = self.data.get_mut(key).unwrap();
            let same = fs::symlink_metadata(path).is_ok_and(|m| Some(m.ino()) == entry.inode);
            if same && !path.is_dir() {
                result.push(path.clone());
            }
            (entry.expire, entry.inode) = (None, None);
            if *entry == Entry::default() {
                self.data.remove(key);
            }
        }
        // Ließe sich das nicht speichern, käme die Datei nach einem Neustart wieder dran: dann lieber gar nicht
        if !due.is_empty() && self.save().is_err() {
            result.clear();
        }
        result
    }
}

/// Schreibt über eine Zwischendatei, damit nie eine halbe Datei zurückbleibt.
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension("fundus-tmp");
    fs::write(&temp, text)?;
    fs::rename(temp, path)
}

#[cfg(test)]
mod tests {
    //! Vor allem: Haltbarkeit darf nie die falsche Datei treffen.
    use super::*;

    struct Setup {
        dir: PathBuf,
        marks: Marks,
        file: PathBuf,
    }

    impl Drop for Setup {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.dir).unwrap();
        }
    }

    fn setup() -> (Setup, Day) {
        let dir = std::env::temp_dir().join(format!("fundus-merk-{}", glib::uuid_string_random()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("a.txt");
        fs::write(&file, "a").unwrap();
        (Setup { marks: Marks::load(dir.join("merk.json")), dir, file }, day(2026, 12, 24).unwrap())
    }

    #[test]
    fn expires_on_day_and_only_once() {
        let (mut s, today) = setup();
        s.marks.set_day(&[s.file.clone()], Key::Expire, Some(&today)).unwrap();
        assert!(s.marks.take_expired(&plus(&today, -1)).is_empty());
        let reload = || Marks::load(s.dir.join("merk.json"));
        assert_eq!(reload().take_expired(&today), [s.file.clone()]);
        assert!(reload().take_expired(&today).is_empty());
    }

    #[test]
    fn other_file_at_same_path_is_spared() {
        let (mut s, today) = setup();
        s.marks.set_day(&[s.file.clone()], Key::Expire, Some(&today)).unwrap();
        fs::write(s.dir.join("neu"), "wichtig").unwrap();
        fs::rename(s.dir.join("neu"), &s.file).unwrap();
        assert!(s.marks.take_expired(&today).is_empty());
        assert!(s.marks.data.is_empty());
    }

    #[test]
    fn removed_expiry_and_kept_note() {
        let (mut s, today) = setup();
        let paths = [s.file.clone()];
        s.marks.set_note(&paths, "hallo").unwrap();
        s.marks.set_day(&paths, Key::Expire, Some(&today)).unwrap();
        s.marks.set_day(&paths, Key::Expire, None).unwrap();
        assert!(s.marks.take_expired(&today).is_empty());
        let note = Entry { note: Some("hallo".into()), ..Default::default() };
        assert_eq!(s.marks.data.values().collect::<Vec<_>>(), [&note]);
    }

    #[test]
    fn follows_moves_and_swaps() {
        let (mut s, today) = setup();
        let (old, new) = (s.dir.join("alt"), s.dir.join("neu"));
        fs::create_dir(&old).unwrap();
        fs::write(old.join("x"), "x").unwrap();
        s.marks.set_day(&[old.join("x")], Key::Expire, Some(&today)).unwrap();
        s.marks.set_note(&[s.file.clone()], "A").unwrap();
        fs::rename(&old, &new).unwrap();
        assert!(s.marks.moved(&[(old.clone(), new.clone()), (s.file.clone(), old.clone())]).unwrap());
        assert_eq!(s.marks.get(Some(&old)).unwrap().note.as_deref(), Some("A"));
        assert_eq!(s.marks.take_expired(&today), [new.join("x")]);
    }

    #[test]
    fn broken_store_is_kept() {
        let (s, _) = setup();
        fs::write(s.dir.join("merk.json"), "{kaputt").unwrap();
        assert!(Marks::load(s.dir.join("merk.json")).data.is_empty());
        assert!(s.dir.join("merk.defekt").exists());
    }

    #[test]
    fn reads_python_version_and_labels() {
        let (s, today) = setup();
        fs::write(s.dir.join("merk.json"), r#"{"/x": {"note": "ü", "expire": "2026-12-25", "inode": 5}}"#).unwrap();
        let marks = Marks::load(s.dir.join("merk.json"));
        assert_eq!(marks.get(Some(Path::new("/x"))).unwrap().day(Key::Expire), Some(plus(&today, 1)));
        let labels: Vec<_> = [-1, 0, 1, 3, 9].iter().map(|n| day_label(&plus(&today, *n), &today)).collect();
        assert_eq!(labels, ["fällig", "heute", "morgen", "3 Tage", "02.01."]);
    }

    #[test]
    fn two_processes_keep_each_others_notes() {
        let (mut s, _) = setup();
        let mut other = Marks::load(s.dir.join("merk.json"));
        s.marks.set_note(&["/eins".into()], "1").unwrap();
        other.reload();
        other.set_note(&["/zwei".into()], "2").unwrap();
        s.marks.reload();
        assert_eq!(s.marks.data.keys().collect::<Vec<_>>(), ["/eins", "/zwei"]);
    }
}
