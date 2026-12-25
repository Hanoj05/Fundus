//! Dateioperationen ohne Oberfläche. Alles hier läuft blockierend in einem Arbeits-Thread.

use crate::ffi;
use gtk::gio::{self, FileCopyFlags, FileCreateFlags, FileQueryInfoFlags, FileType, IOErrorEnum};
use gtk::{glib, prelude::*};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

const NOFOLLOW: FileQueryInfoFlags = FileQueryInfoFlags::NOFOLLOW_SYMLINKS;

/// Warum ein Vorgang endet, bevor er fertig ist.
#[derive(Debug)]
pub enum Stop {
    Cancelled,
    Failed(glib::Error),
}

impl From<glib::Error> for Stop {
    fn from(e: glib::Error) -> Self {
        if e.matches(IOErrorEnum::Cancelled) { Stop::Cancelled } else { Stop::Failed(e) }
    }
}

type Res<T = ()> = Result<T, Stop>;

pub fn name_of(file: &gio::File) -> String {
    file.basename().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| file.uri().into())
}

/// Typ ohne Symlinks zu folgen, None wenn nichts existiert.
pub fn file_type(file: &gio::File) -> Result<Option<FileType>, glib::Error> {
    match file.query_info("standard::type", NOFOLLOW, gio::Cancellable::NONE) {
        Ok(info) => Ok(Some(info.file_type())),
        Err(e) if e.matches(IOErrorEnum::NotFound) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Trennt Name und Endung; „.tar.gz“ bleibt zusammen, „.bashrc“ hat keine Endung.
pub fn split_name(name: &str, is_dir: bool) -> (&str, &str) {
    let start = name.len() - name.trim_start_matches('.').len();
    let Some(dot) = name.rfind('.').filter(|dot| !is_dir && *dot > start) else { return (name, "") };
    let dot = if name[..dot].ends_with(".tar") && dot > 4 { dot - 4 } else { dot };
    name.split_at(dot)
}

/// Freier Name neben `file`: „a (2).txt“ oder mit suffix „a (Kopie).txt“.
pub fn unique(file: &gio::File, suffix: &str, is_dir: bool) -> Result<gio::File, glib::Error> {
    let (parent, name) = (file.parent().unwrap(), name_of(file));
    let (stem, ext) = split_name(&name, is_dir);
    let (mut file, mut n) = (file.clone(), 1);
    while file_type(&file)?.is_some() {
        let label = match (suffix, n) {
            ("", _) => (n + 1).to_string(),
            (_, 1) => suffix.to_string(),
            _ => format!("{suffix} {n}"),
        };
        file = parent.child(format!("{stem} ({label}){ext}"));
        n += 1;
    }
    Ok(file)
}

pub fn children(
    folder: &gio::File, attributes: &str, cancellable: Option<&gio::Cancellable>,
) -> Result<Vec<gio::FileInfo>, glib::Error> {
    folder.enumerate_children(attributes, NOFOLLOW, cancellable)?.collect()
}

/// (Bytes, Anzahl) aller enthaltenen Dateien; Unlesbares wird übersprungen, None nach Abbruch.
pub fn tree_size(files: &[gio::File], cancellable: &gio::Cancellable) -> Option<(u64, u32)> {
    let (mut size, mut count) = (0, 0);
    let mut stack = files.to_vec();
    while let Some(file) = stack.pop() {
        if cancellable.is_cancelled() {
            return None;
        }
        let Ok(info) = file.query_info("standard::type,standard::size", NOFOLLOW, Some(cancellable)) else { continue };
        count += 1;
        if info.file_type() == FileType::Directory {
            let inside = children(&file, "standard::name", Some(cancellable)).unwrap_or_default();
            stack.extend(inside.iter().map(|c| file.child(c.name())));
        } else {
            size += info.size() as u64;
        }
    }
    Some((size, count))
}

fn same_file(a: &gio::File, b: &gio::File) -> bool {
    let ident = |f: &gio::File| {
        let info = f.query_info("id::file,id::filesystem", NOFOLLOW, gio::Cancellable::NONE).ok()?;
        Some((info.attribute_string("id::file")?, info.attribute_string("id::filesystem")))
    };
    a.equal(b) || ident(a).is_some_and(|i| Some(i) == ident(b))
}

/// Wie realpath: löst auf, was es gibt, und hängt den Rest an.
fn real_path(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real_path(parent).join(name),
        _ => path.to_path_buf(),
    })
}

/// Liegt `file` in `folder` (oder ist es selbst)? Löst lokale Symlinks im Pfad auf.
fn is_inside(file: &gio::File, folder: &gio::File) -> bool {
    match (file.path(), folder.path()) {
        (Some(a), Some(b)) => real_path(&a).starts_with(real_path(&b)),
        _ => file.equal(folder) || file.has_prefix(folder),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    Skip,
    Rename,
    Replace,
    Cancel,
}

pub struct Conflict {
    pub src: gio::File,
    pub dst: gio::File,
    /// Zwei Ordner: „Ersetzen“ heißt dann zusammenführen.
    pub merge: bool,
    pub replaceable: bool,
}

/// Fortschritt, den die Oberfläche nebenher liest.
#[derive(Default)]
pub struct Progress {
    pub cancellable: gio::Cancellable,
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub detail: Mutex<String>,
}

impl Progress {
    fn say(&self, text: &str) {
        *self.detail.lock().unwrap() = text.to_string();
    }
}

/// Macht einen Wert transportierbar. GIO-Objekte wie File und FileInfo zählen Referenzen threadsicher, die
/// Rust-Anbindung sagt das nur nicht zu. Darf deshalb NIE Widgets, Rc oder RefCell enthalten.
pub struct Sendable<T>(pub T);
unsafe impl<T> Send for Sendable<T> {}
unsafe impl<T> Sync for Sendable<T> {}
impl<T> Sendable<T> {
    pub fn take(self) -> T {
        self.0
    }
}

/// Was ein Vorgang tut; wiederholbar für „Wiederholen“.
#[derive(Clone)]
pub struct Work(Arc<Sendable<Box<dyn Fn(&mut Job) -> Res>>>);

impl Work {
    pub fn new(work: impl Fn(&mut Job) -> Res + 'static) -> Self {
        Self(Arc::new(Sendable(Box::new(work))))
    }
}

pub type Ask = Box<dyn Fn(Conflict) -> (Answer, bool)>;
pub type Pair = (gio::File, gio::File);

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    New,
    Merge,
    Replace,
}

/// Ein Vorgang. Was tatsächlich passiert ist, steht in created/moved/trashed/renamed; daraus folgt undo_work().
#[derive(Default)]
pub struct Job {
    pub progress: Arc<Progress>,
    pub ask: Option<Ask>,
    pub cancelled: bool,
    pub errors: Vec<(String, String)>,
    pub created: Vec<gio::File>,
    pub moved: Vec<Pair>,
    pub trashed: Vec<gio::File>,
    pub renamed: Vec<Pair>,
    pub untrashable: Vec<gio::File>,
    /// Antworten „für alle weiteren“, je Art des Konflikts
    pub policy: HashMap<(bool, bool), Answer>,
}

impl Job {
    pub fn run(mut self, work: &Work) -> Self {
        match (work.0.0)(&mut self) {
            Ok(()) => {}
            Err(Stop::Cancelled) => self.cancelled = true,
            Err(Stop::Failed(e)) => self.errors.push((String::new(), e.message().into())),
        }
        self
    }

    pub fn undo_work(&self) -> Option<Work> {
        let (created, moved, trashed) = (self.created.clone(), self.moved.clone(), self.trashed.clone());
        let renamed: Vec<_> = self.renamed.iter().map(|(old, new)| (new.clone(), name_of(old))).collect();
        if created.is_empty() && moved.is_empty() && trashed.is_empty() && renamed.is_empty() {
            return None;
        }
        Some(Work::new(move |job| {
            job.rename(&renamed)?;
            job.move_back(&moved)?;
            job.trash(&created)?;
            job.restore_paths(&trashed)
        }))
    }

    // ---- Hilfen

    fn cancellable(&self) -> gio::Cancellable {
        self.progress.cancellable.clone()
    }

    fn check(&self) -> Res {
        if self.progress.cancellable.is_cancelled() { Err(Stop::Cancelled) } else { Ok(()) }
    }

    /// Merkt sich den Fehler und macht weiter; ein volles Laufwerk oder ein Abbruch beendet den Vorgang.
    fn fail(&mut self, file: &gio::File, err: Stop) -> Res {
        let Stop::Failed(e) = err else { return Err(err) };
        self.errors.push((name_of(file), e.message().into()));
        if e.matches(IOErrorEnum::NoSpace) { Err(Stop::Cancelled) } else { Ok(()) }
    }

    fn add_done(&self, size: i64) {
        self.progress.done.fetch_add(size.max(0) as u64, Relaxed);
    }

    fn measure(&self, files: &[gio::File]) -> Res {
        self.progress.say("Wird vorbereitet …");
        let (size, _) = tree_size(files, &self.progress.cancellable).ok_or(Stop::Cancelled)?;
        self.progress.total.store(size, Relaxed);
        Ok(())
    }

    // ---- Kopieren und Verschieben

    pub fn transfer(&mut self, files: &[gio::File], dest: &gio::File, moving: bool) -> Res {
        let filesystem = |f: &gio::File| {
            f.query_info("id::filesystem", FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok()?
                .attribute_string("id::filesystem")
        };
        let dest_fs = filesystem(dest);
        if !moving || files.iter().any(|f| filesystem(f) != dest_fs) {
            self.measure(files)?;
        }
        for file in files {
            self.check()?;
            let result = (|| {
                let info = file.query_info("standard::name,standard::copy-name", NOFOLLOW, gio::Cancellable::NONE)?;
                let dst = match info.attribute_as_string("standard::copy-name") {
                    Some(name) => dest.child(name.as_str()),
                    None => dest.child(file.basename().unwrap_or_default()),
                };
                let mut pairs = vec![];
                let result = self.transfer_one(file, dst, moving, true, &mut pairs);
                self.moved.append(&mut pairs);
                result
            })();
            if let Err(e) = result {
                self.fail(file, e)?;
            }
        }
        Ok(())
    }

    /// Liefert true nur, wenn src vollständig am Ziel angekommen ist.
    fn transfer_one(
        &mut self, src: &gio::File, mut dst: gio::File, moving: bool, record: bool, pairs: &mut Vec<Pair>,
    ) -> Res<bool> {
        self.check()?;
        self.progress.say(&name_of(src));
        let cancellable = self.cancellable();
        let info = src.query_info("standard::type,standard::size", NOFOLLOW, Some(&cancellable))?;
        let is_dir = info.file_type() == FileType::Directory;
        let mut mode = Mode::New;

        if is_dir && dst.parent().is_some_and(|p| is_inside(&p, src)) {
            self.errors.push((name_of(src), "Ein Ordner kann nicht in sich selbst abgelegt werden.".into()));
            return Ok(false);
        }

        if let Some(existing) = file_type(&dst)? {
            if same_file(src, &dst) {
                if moving {
                    return Ok(false);
                }
                dst = unique(&dst, "Kopie", is_dir)?;
            } else {
                let there = existing == FileType::Directory;
                let merge = is_dir && there;
                match self.conflict(src, &dst, merge, merge || !(is_dir || there))? {
                    Answer::Skip => {
                        self.add_done(info.size());
                        return Ok(false);
                    }
                    Answer::Rename => dst = unique(&dst, "", is_dir)?,
                    _ => mode = if merge { Mode::Merge } else { Mode::Replace },
                }
            }
        }

        if moving && mode != Mode::Merge {
            let mut flags = FileCopyFlags::NOFOLLOW_SYMLINKS | FileCopyFlags::NO_FALLBACK_FOR_MOVE;
            if mode == Mode::Replace {
                flags |= FileCopyFlags::OVERWRITE;
            }
            match src.move_(&dst, flags, Some(&cancellable), None) {
                Ok(()) => {
                    self.add_done(info.size());
                    pairs.push((src.clone(), dst));
                    return Ok(true);
                }
                // anderes Dateisystem: kopieren, dann Quelle löschen
                Err(e) if e.matches(IOErrorEnum::NotSupported) || e.matches(IOErrorEnum::WouldRecurse) => {}
                Err(e) => {
                    self.fail(src, e.into())?;
                    return Ok(false);
                }
            }
        }

        if !is_dir {
            let start = self.progress.done.load(Relaxed);
            if let Err(e) = self.copy_file(src, &dst, mode == Mode::Replace) {
                self.fail(src, e.into())?;
                return Ok(false);
            }
            self.progress.done.store(start + info.size().max(0) as u64, Relaxed);
            if moving {
                if let Err(e) = src.delete(Some(&cancellable)) {
                    self.fail(src, e.into())?;
                    return Ok(false);
                }
                pairs.push((src.clone(), dst));
            } else if record && mode == Mode::New {
                self.created.push(dst);
            }
            return Ok(true);
        }

        if mode == Mode::New {
            if let Err(e) = dst.make_directory(Some(&cancellable)) {
                self.fail(src, e.into())?;
                return Ok(false);
            }
            if record && !moving {
                self.created.push(dst.clone());
            }
        }
        let inside = match children(src, "standard::name", Some(&cancellable)) {
            Ok(inside) => inside,
            Err(e) => {
                self.fail(src, e.into())?;
                return Ok(false);
            }
        };

        let (mut complete, mut moved) = (true, vec![]);
        for child in inside {
            let from = src.child(child.name());
            let merging = record && mode == Mode::Merge;
            let result = match self.transfer_one(&from, dst.child(child.name()), moving, merging, &mut moved) {
                Err(e) => self.fail(&from, e).map(|()| false),
                ok => ok,
            };
            match result {
                Ok(ok) => complete &= ok,
                Err(e) => {
                    pairs.append(&mut moved);
                    return Err(e);
                }
            }
        }
        if mode == Mode::New {
            // scheitert z. B. auf FAT ohne Unix-Rechte
            let _ = src.copy_attributes(&dst, FileCopyFlags::NOFOLLOW_SYMLINKS, gio::Cancellable::NONE);
        }
        if moving && complete {
            // löscht nur leere Ordner
            if let Err(e) = src.delete(Some(&cancellable)) {
                pairs.append(&mut moved);
                self.fail(src, e.into())?;
                return Ok(false);
            }
        }
        if moving && complete && mode == Mode::New {
            pairs.push((src.clone(), dst));
        } else {
            pairs.append(&mut moved);
        }
        Ok(complete)
    }

    fn conflict(&mut self, src: &gio::File, dst: &gio::File, merge: bool, replaceable: bool) -> Res<Answer> {
        let answer = match self.policy.get(&(merge, replaceable)) {
            Some(answer) => *answer,
            None => {
                let (answer, for_all) = match &self.ask {
                    Some(ask) => ask(Conflict { src: src.clone(), dst: dst.clone(), merge, replaceable }),
                    None => (Answer::Skip, true),
                };
                if for_all {
                    self.policy.insert((merge, replaceable), answer);
                }
                answer
            }
        };
        match answer {
            Answer::Cancel => Err(Stop::Cancelled),
            Answer::Replace if !replaceable => Ok(Answer::Skip),
            _ => Ok(answer),
        }
    }

    /// Kopiert über eine Zwischendatei: Ein Abbruch hinterlässt nie eine halbe oder zerstörte Zieldatei.
    fn copy_file(&self, src: &gio::File, dst: &gio::File, replace: bool) -> Result<(), glib::Error> {
        let start = self.progress.done.load(Relaxed);
        let mut report = |current: i64, _total: i64| self.progress.done.store(start + current as u64, Relaxed);
        let cancellable = &self.progress.cancellable;
        let flags = FileCopyFlags::NOFOLLOW_SYMLINKS;
        let over = if replace { flags | FileCopyFlags::OVERWRITE } else { flags };
        if !dst.is_native() {
            // shortcut: Netzlaufwerke ohne Zwischendatei, weil z. B. MTP kein Umbenennen beim Verschieben kann
            return src.copy(dst, over, Some(cancellable), Some(&mut report)).inspect_err(|e| {
                if !replace && !e.matches(IOErrorEnum::Exists) {
                    let _ = dst.delete(gio::Cancellable::NONE);
                }
            });
        }
        let part = dst.parent().unwrap().child(temp_name());
        src.copy(&part, flags, Some(cancellable), Some(&mut report))
            .and_then(|()| part.move_(dst, over | FileCopyFlags::NO_FALLBACK_FOR_MOVE, gio::Cancellable::NONE, None))
            .inspect_err(|_| {
                let _ = part.delete(gio::Cancellable::NONE);
            })
    }

    pub fn move_back(&mut self, pairs: &[Pair]) -> Res {
        for (src, dst) in pairs.iter().rev() {
            self.check()?;
            if let Err(e) = ensure_parent(src).map_err(Stop::from).and_then(|()| {
                let mut moved = vec![];
                let result = self.transfer_one(dst, src.clone(), true, true, &mut moved);
                self.moved.append(&mut moved);
                result
            }) {
                self.fail(dst, e)?;
            }
        }
        Ok(())
    }

    // ---- Anlegen

    pub fn make_folder(&mut self, parent: &gio::File, name: &str) -> Res<gio::File> {
        let folder = parent.child(name);
        folder.make_directory(Some(&self.progress.cancellable))?;
        self.created.push(folder.clone());
        Ok(folder)
    }

    pub fn make_file(&mut self, parent: &gio::File, name: &str, template: Option<&gio::File>) -> Res {
        let file = parent.child(name);
        match template {
            Some(template) => self.copy_file(template, &file, false)?,
            None => {
                file.create(FileCreateFlags::NONE, Some(&self.progress.cancellable))?.close(gio::Cancellable::NONE)?
            }
        }
        self.created.push(file);
        Ok(())
    }

    pub fn write_file(&mut self, parent: &gio::File, name: &str, data: &[u8]) -> Res {
        let file = unique(&parent.child(name), "", false)?;
        let stream = file.create(FileCreateFlags::NONE, Some(&self.progress.cancellable))?;
        self.created.push(file);
        let (_, error) = stream.write_all(data, Some(&self.progress.cancellable))?;
        error.map_or(Ok(()), Err)?;
        Ok(stream.close(gio::Cancellable::NONE)?)
    }

    pub fn link(&mut self, files: &[gio::File], dest: &gio::File) -> Res {
        for file in files {
            self.check()?;
            let result = unique(&dest.child(format!("Verknüpfung mit {}", name_of(file))), "", false).and_then(|link| {
                let target = file.path().unwrap_or_else(|| file.uri().as_str().into());
                link.make_symbolic_link(target, Some(&self.progress.cancellable)).map(|()| link)
            });
            match result {
                Ok(link) => self.created.push(link),
                Err(e) => self.fail(file, e.into())?,
            }
        }
        Ok(())
    }

    /// Benennt (Datei, neuer Name) um, ganz oder gar nicht; Tausch a↔b ist erlaubt.
    pub fn rename(&mut self, pairs: &[(gio::File, String)]) -> Res {
        let pairs: Vec<_> = pairs.iter().filter(|(f, n)| name_of(f) != *n).collect();
        let sources: HashSet<_> = pairs.iter().map(|(f, _)| f.uri()).collect();
        let targets: HashSet<_> = pairs.iter().map(|(f, n)| f.parent().unwrap().child(n).uri()).collect();
        if targets.len() < pairs.len() {
            let text = "Mehrere Dateien bekämen denselben Namen.";
            return Err(Stop::Failed(glib::Error::new(IOErrorEnum::InvalidArgument, text)));
        }
        let swap = !sources.is_disjoint(&targets);
        let mut steps: Vec<(gio::File, String)> = vec![]; // (jetzige Datei, Name davor)
        let mut go = || -> Res<Vec<Pair>> {
            let mut current = vec![];
            for (file, name) in &pairs {
                self.check()?;
                let mut step = file.clone();
                if swap {
                    step = file.set_display_name(&temp_name(), gio::Cancellable::NONE)?;
                    steps.push((step.clone(), name_of(file)));
                }
                current.push((file, step, name));
            }
            let mut result = vec![];
            for (file, step, name) in current {
                let new = step.set_display_name(name, gio::Cancellable::NONE)?;
                steps.push((new.clone(), name_of(&step)));
                result.push((file.clone(), new));
            }
            Ok(result)
        };
        match go() {
            Ok(mut result) => {
                self.renamed.append(&mut result);
                Ok(())
            }
            Err(e) => {
                for (file, old) in steps.iter().rev() {
                    file.set_display_name(old, gio::Cancellable::NONE)?;
                }
                Err(e)
            }
        }
    }

    // ---- Löschen und Wiederherstellen

    pub fn trash(&mut self, files: &[gio::File]) -> Res {
        for file in files {
            self.check()?;
            self.progress.say(&name_of(file));
            match file.trash(Some(&self.progress.cancellable)) {
                Ok(()) => self.trashed.push(file.clone()),
                Err(e) if e.matches(IOErrorEnum::NotSupported) => self.untrashable.push(file.clone()),
                Err(e) => self.fail(file, e.into())?,
            }
        }
        Ok(())
    }

    pub fn delete(&mut self, files: &[gio::File]) -> Res {
        for file in files {
            if let Err(e) = self.delete_one(file, &self.cancellable()) {
                self.fail(file, e)?;
            }
        }
        Ok(())
    }

    fn delete_one(&self, file: &gio::File, cancellable: &gio::Cancellable) -> Res {
        self.progress.say(&name_of(file));
        match file.delete(Some(cancellable)) {
            Err(e) if e.matches(IOErrorEnum::NotEmpty) => {
                for child in children(file, "standard::name", Some(cancellable))? {
                    self.delete_one(&file.child(child.name()), cancellable)?;
                }
                Ok(file.delete(Some(cancellable))?)
            }
            result => Ok(result?),
        }
    }

    pub fn empty_trash(&mut self) -> Res {
        let root = gio::File::for_uri("trash:///");
        let items: Vec<_> = children(&root, "standard::name", None)?.iter().map(|c| root.child(c.name())).collect();
        self.delete(&items)
    }

    /// Stellt trash:///-Einträge am Ursprungsort wieder her.
    pub fn restore(&mut self, items: &[gio::File]) -> Res {
        for item in items {
            self.check()?;
            let result = (|| {
                let info = item.query_info("trash::orig-path", NOFOLLOW, gio::Cancellable::NONE)?;
                let Some(path) = info.attribute_file_path("trash::orig-path") else {
                    let text = "Der Ursprungsort ist nicht bekannt.";
                    return Err(Stop::Failed(glib::Error::new(IOErrorEnum::NotFound, text)));
                };
                let original = gio::File::for_path(path);
                ensure_parent(&original)?;
                let mut pairs = vec![];
                let result = self.transfer_one(item, original, true, true, &mut pairs);
                // Rückgängig heißt hier: wieder in den Papierkorb
                self.created.extend(pairs.into_iter().map(|(_, dst)| dst));
                result
            })();
            if let Err(e) = result {
                self.fail(item, e)?;
            }
        }
        Ok(())
    }

    fn restore_paths(&mut self, files: &[gio::File]) -> Res {
        if files.is_empty() {
            return Ok(());
        }
        let root = gio::File::for_uri("trash:///");
        let mut newest: HashMap<PathBuf, (String, gio::File)> = HashMap::new();
        for info in children(&root, "standard::name,trash::orig-path,trash::deletion-date", None)? {
            let Some(path) = info.attribute_file_path("trash::orig-path") else { continue };
            let date = info.attribute_string("trash::deletion-date").unwrap_or_default().to_string();
            if newest.get(&path).is_none_or(|(known, _)| date >= *known) {
                newest.insert(path, (date, root.child(info.name())));
            }
        }
        let mut found = vec![];
        for file in files {
            match file.path().and_then(|p| newest.remove(&p)) {
                Some((_, item)) => found.push(item),
                None => self.errors.push((name_of(file), "Nicht mehr im Papierkorb.".into())),
            }
        }
        self.restore(&found)
    }

    // ---- Archive

    pub fn compress(
        &mut self, files: &[gio::File], dest: &gio::File, name: &str, ext: &str, password: Option<&str>,
    ) -> Res {
        let output = unique(&dest.child(format!("{name}{ext}")), "", false)?;
        self.measure(files)?;
        let arc = ffi::compressor(files, &output, ext, password);
        // `output` hat einen freien Namen, gehört also uns
        self.run_archive(&arc, ffi::compress, &Rc::new(RefCell::new(Some(output))))
    }

    pub fn extract(
        &mut self, archive: &gio::File, dest: &gio::File, ask_password: impl Fn() -> Option<String> + 'static,
    ) -> Res {
        let arc = ffi::extractor(archive, dest);
        let output = Rc::new(RefCell::new(None));
        let made = output.clone();
        arc.connect_local("decide-destination", false, move |args| {
            let target: gio::File = args[1].get().unwrap();
            let free = unique(&target, "", true).unwrap_or(target);
            *made.borrow_mut() = Some(free.clone());
            Some(free.to_value())
        });
        let progress = self.progress.clone();
        arc.connect_local("request-passphrase", false, move |_| {
            progress.say("Passwort erforderlich");
            let answer = ask_password();
            if answer.is_none() {
                progress.cancellable.cancel();
            }
            Some(answer.to_value())
        });
        let progress = self.progress.clone();
        arc.connect_local("scanned", false, move |args| {
            progress.total.store(ffi::total_size(&args[0].get().unwrap()), Relaxed);
            None
        });
        self.run_archive(&arc, ffi::extract, &output)
    }

    fn run_archive(
        &mut self, arc: &glib::Object, start: fn(&glib::Object, &gio::Cancellable),
        output: &Rc<RefCell<Option<gio::File>>>,
    ) -> Res {
        let error = Rc::new(RefCell::new(None));
        let slot = error.clone();
        arc.connect_local("error", false, move |args| {
            *slot.borrow_mut() = args[1].get::<glib::Error>().ok();
            None
        });
        let progress = self.progress.clone();
        arc.connect_local("progress", false, move |args| {
            progress.done.store(args[1].get().unwrap(), Relaxed);
            None
        });
        start(arc, &self.progress.cancellable);
        let (error, output) = (error.take(), output.take());
        let cancelled = self.progress.cancellable.is_cancelled();
        if error.is_none() && !cancelled {
            self.created.extend(output);
            return Ok(());
        }
        if let Some(partial) = output.filter(|f| file_type(f).ok().flatten().is_some()) {
            self.delete_one(&partial, &gio::Cancellable::new())?;
        }
        match error {
            Some(e) if !cancelled => Err(e.into()),
            _ => Err(Stop::Cancelled),
        }
    }
}

fn temp_name() -> String {
    format!(".fundus-{}.part", glib::uuid_string_random())
}

fn ensure_parent(file: &gio::File) -> Result<(), glib::Error> {
    match file.parent().unwrap().make_directory_with_parents(gio::Cancellable::NONE) {
        Err(e) if !e.matches(IOErrorEnum::Exists) => Err(e),
        _ => Ok(()),
    }
}

/// Neue Namen aus einer Vorlage mit [Name], [Nummer], [Datum]; die Endung bleibt.
pub fn template_names(files: &[(String, bool)], template: &str, start: usize) -> Vec<String> {
    let width = (start + files.len() - 1).to_string().len();
    let date = glib::DateTime::now_local().and_then(|d| d.format("%Y-%m-%d")).unwrap_or_default();
    files.iter().enumerate().map(|(i, (name, is_dir))| {
        let (stem, ext) = split_name(name, *is_dir);
        let number = format!("{:0width$}", start + i);
        template.replace("[Nummer]", &number).replace("[Datum]", &date).replace("[Name]", stem) + ext
    }).collect()
}

#[cfg(test)]
#[path = "ops_test.rs"]
mod tests;
