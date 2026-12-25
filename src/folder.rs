//! Ordnerinhalt als Listenmodell, das sich selbst aktuell hält.
//!
//! Ersetzt gtk::DirectoryList: Die bleibt in GTK 4.24 für immer stehen, sobald eine Datei angelegt und sofort
//! umbenannt wird, und genau das tun Browser, Editoren und unser eigenes Kopieren.

use crate::ops::Sendable;
use crate::util::{ATTRIBUTES, background, info_file, info_size, is_dir, mtime, set_info_file};
use futures_util::StreamExt;
use gio::{FileMonitorEvent as Change, FileQueryInfoFlags as Flags, IOErrorEnum};
use gtk::{glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub enum Event {
    /// Laden beendet oder Fehler
    State,
    /// Ordner ist weg; true: Laufwerk ausgehängt
    Gone(bool),
    /// Die Infos dieser Adressen werden gleich erneuert
    Replaced(Vec<glib::GString>),
}

pub struct Folder {
    pub store: gio::ListStore,
    pub error: RefCell<Option<glib::Error>>,
    pub loading: Cell<bool>,
    file: RefCell<Option<gio::File>>,
    monitor: RefCell<Option<gio::FileMonitor>>,
    cancellable: RefCell<gio::Cancellable>,
    infos: RefCell<HashMap<PathBuf, gio::FileInfo>>,
    dirty: RefCell<HashSet<PathBuf>>,
    timer: RefCell<Option<glib::SourceId>>,
    listener: RefCell<Option<Box<dyn Fn(Event)>>>,
}

impl Folder {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            store: gio::ListStore::new::<gio::FileInfo>(), error: RefCell::default(), loading: Cell::default(),
            file: RefCell::default(), monitor: RefCell::default(), cancellable: RefCell::default(),
            infos: RefCell::default(), dirty: RefCell::default(), timer: RefCell::default(),
            listener: RefCell::default(),
        })
    }

    pub fn connect(&self, listener: impl Fn(Event) + 'static) {
        self.listener.replace(Some(Box::new(listener)));
    }

    fn tell(&self, event: Event) {
        if let Some(listener) = &*self.listener.borrow() {
            listener(event);
        }
    }

    pub fn set_file(self: &Rc<Self>, file: Option<&gio::File>) {
        let cancellable = gio::Cancellable::new();
        self.cancellable.replace(cancellable.clone()).cancel();
        if let Some(monitor) = self.monitor.take() {
            monitor.cancel();
        }
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        self.file.replace(file.cloned());
        self.error.take();
        self.loading.set(file.is_some());
        self.dirty.borrow_mut().clear();
        self.infos.borrow_mut().clear();
        self.store.remove_all();
        let Some(file) = file.cloned() else { return };
        // vor dem Einlesen, damit keine Änderung dazwischen verloren geht;
        // manche Netzlaufwerke können das nicht, siehe refresh()
        if let Ok(monitor) = file.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) {
            monitor.connect_changed(glib::clone!(#[weak(rename_to = this)] self, move |_, file, other, change| {
                this.on_change(file, other, change);
            }));
            self.monitor.replace(Some(monitor));
        }

        let (send, mut receive) = futures_channel::mpsc::unbounded::<Sendable<Vec<gio::FileInfo>>>();
        let stop = cancellable.clone();
        let load = move || -> Result<(), glib::Error> {
            let (mut batch, mut last) = (vec![], Instant::now());
            for info in file.enumerate_children(ATTRIBUTES, Flags::NONE, Some(&stop))? {
                let info = info?;
                set_info_file(&info, &file.child(info.name()));
                batch.push(info);
                if last.elapsed() > Duration::from_millis(150) {
                    let _ = send.unbounded_send(Sendable(std::mem::take(&mut batch)));
                    last = Instant::now();
                }
            }
            let _ = send.unbounded_send(Sendable(batch));
            Ok(())
        };
        let load = Sendable(load);
        glib::spawn_future_local(glib::clone!(#[weak(rename_to = this)] self, async move {
            let result = gio::spawn_blocking(move || load.take()());
            while let Some(batch) = receive.next().await {
                if cancellable.is_cancelled() {
                    return;
                }
                let batch = batch.take();
                this.infos.borrow_mut().extend(batch.iter().map(|info| (info.name(), info.clone())));
                this.store.extend_from_slice(&batch);
            }
            let result = result.await;
            if !cancellable.is_cancelled() {
                this.loading.set(false);
                this.error.replace(result.ok().and_then(Result::err));
                this.tell(Event::State);
            }
        }));
    }

    /// Gleicht den Inhalt nach eigenen Vorgängen ab, wo Änderungen nicht von selbst gemeldet werden (etwa Samba).
    pub fn refresh(self: &Rc<Self>) {
        let Some(folder) = self.file.borrow().clone().filter(|f| !f.is_native()) else { return };
        if self.loading.get() {
            glib::timeout_add_local_once(Duration::from_millis(120), glib::clone!(
                #[weak(rename_to = this)] self, move || this.refresh()));
            return;
        }
        let before: HashSet<PathBuf> = self.infos.borrow().keys().cloned().collect();
        let cancellable = self.cancellable.borrow().clone();
        let stop = cancellable.clone();
        background(move || -> Result<Vec<_>, glib::Error> {
            folder.enumerate_children(ATTRIBUTES, Flags::NONE, Some(&stop))?.map(|info| {
                let info = info?;
                set_info_file(&info, &folder.child(info.name()));
                Ok((info.name(), info))
            }).collect()
        }, glib::clone!(#[weak(rename_to = this)] self, move |listed: Result<Vec<(PathBuf, gio::FileInfo)>, _>| {
            let Some(listed) = listed.ok().filter(|_| !cancellable.is_cancelled()) else { return };
            let names: HashSet<_> = listed.iter().map(|(name, _)| name.clone()).collect();
            let state = |info: &gio::FileInfo| (is_dir(info), info_size(info), mtime(info));
            let mut found: Vec<_> = before.difference(&names).map(|name| (name.clone(), None)).collect();
            found.extend(listed.into_iter()
                .filter(|(name, info)| this.infos.borrow().get(name).is_none_or(|old| state(old) != state(info)))
                .map(|(name, info)| (name, Some(info))));
            if !found.is_empty() {
                this.apply(found);
            }
        }));
    }

    fn on_change(self: &Rc<Self>, file: &gio::File, other: Option<&gio::File>, change: Change) {
        if self.file.borrow().as_ref().is_some_and(|f| f.equal(file)) {
            if matches!(change, Change::Deleted | Change::MovedOut | Change::Unmounted) {
                self.tell(Event::Gone(change == Change::Unmounted));
            }
            return;
        }
        // Während des Schreibens kommt Changed ständig; lokal folgt am Ende ChangesDoneHint
        if change == Change::Changed && file.is_native() {
            return;
        }
        self.dirty.borrow_mut().extend([Some(file), other].into_iter().flatten().filter_map(|f| f.basename()));
        if self.timer.borrow().is_none() {
            let timer = glib::timeout_add_local(Duration::from_millis(120), glib::clone!(
                #[weak(rename_to = this)] self, #[upgrade_or] glib::ControlFlow::Break, move || this.flush()));
            self.timer.replace(Some(timer));
        }
    }

    fn flush(self: &Rc<Self>) -> glib::ControlFlow {
        if self.loading.get() {
            return glib::ControlFlow::Continue;
        }
        self.timer.take();
        let names = self.dirty.take();
        let Some(folder) = self.file.borrow().clone() else { return glib::ControlFlow::Break };
        let cancellable = self.cancellable.borrow().clone();
        let stop = cancellable.clone();
        background(move || {
            names.into_iter().map(|name| {
                let file = folder.child(&name);
                let info = file.query_info(ATTRIBUTES, Flags::NONE, Some(&stop)).or_else(|e| {
                    if !e.matches(IOErrorEnum::NotFound) {
                        return Err(e);
                    }
                    // kaputter Symlink oder wirklich weg
                    file.query_info(ATTRIBUTES, Flags::NOFOLLOW_SYMLINKS, Some(&stop))
                });
                (name, info.ok().inspect(|info| set_info_file(info, &file)))
            }).collect::<Vec<_>>()
        }, glib::clone!(#[weak(rename_to = this)] self, move |found| {
            if !cancellable.is_cancelled() {
                this.apply(found);
            }
        }));
        glib::ControlFlow::Break
    }

    fn apply(&self, found: Vec<(PathBuf, Option<gio::FileInfo>)>) {
        let known = |name: &PathBuf| self.infos.borrow().contains_key(name);
        self.tell(Event::Replaced(
            found.iter().filter(|(name, _)| known(name)).flat_map(|(_, i)| i).map(|i| info_file(i).uri()).collect()));
        let mut fresh = vec![];
        for (name, info) in found {
            let old = match &info {
                Some(info) => self.infos.borrow_mut().insert(name, info.clone()),
                None => self.infos.borrow_mut().remove(&name),
            };
            match old.and_then(|old| self.store.find(&old)) {
                Some(position) => self.store.splice(position, 1, info.as_slice()),
                None => fresh.extend(info),
            }
        }
        self.store.extend_from_slice(&fresh);
    }
}
