//! Vorschaubilder: lädt im Hintergrund, `Thumb` zeichnet Datei oder Ordner.

use crate::app::app;
use crate::art::{self, rect};
use crate::canvas::Canvas;
use crate::ffi::ThumbnailFactory;
use crate::marks::{Key, day_label, days_between, today};
use crate::ops::split_name;
use crate::util::{COLOR_KEY, content_type, info_size, is_dir, pref, real_file};
use gtk::{gdk, gdk_pixbuf, glib, gsk, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::rc::Rc;
use std::sync::OnceLock;
use std::thread::LocalKey;

const MAX_BYTES: u64 = 100_000_000; // größere Dateien (außer Videos) bekommen kein Vorschaubild
const PEEK_BYTES: u64 = 30_000_000;
const CACHE_SIZE: usize = 800;
const RATIO: f32 = 1.3; // Breite zu Höhe der Kacheln

/// Anzahl der Einträge und bis zu drei Bilder daraus.
type Inside = (usize, Vec<gdk::Texture>);

/// Zwischenspeicher mit Alter; ist er voll, fliegt das älteste Viertel hinaus.
struct Cache<V> {
    clock: u64,
    entries: HashMap<String, (u64, V)>,
}

impl<V> Default for Cache<V> {
    fn default() -> Self {
        Self { clock: 0, entries: HashMap::new() }
    }
}

impl<V: Clone> Cache<V> {
    fn get(&mut self, key: &str) -> Option<V> {
        self.clock += 1;
        let (used, value) = self.entries.get_mut(key)?;
        *used = self.clock;
        Some(value.clone())
    }

    fn store(&mut self, key: String, value: V) {
        self.clock += 1;
        self.entries.insert(key, (self.clock, value));
        if self.entries.len() > CACHE_SIZE {
            let mut ages: Vec<_> = self.entries.values().map(|(used, _)| *used).collect();
            ages.sort_unstable();
            let limit = ages[CACHE_SIZE / 4];
            self.entries.retain(|_, (used, _)| *used > limit);
        }
    }
}

type Shared<V> = LocalKey<RefCell<Cache<V>>>;

thread_local! {
    static POOL: glib::ThreadPool = glib::ThreadPool::shared(Some(4)).expect("Threads");
    static TEXTURES: RefCell<Cache<gdk::Texture>> = RefCell::default();
    static INSIDES: RefCell<Cache<Inside>> = RefCell::default();
}

/// Führt work() in einem von vier Hintergrund-Threads aus, done(ergebnis) danach im Hauptthread.
pub fn in_pool<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    let Ok(result) = POOL.with(|pool| pool.push_future(work)) else { return };
    glib::spawn_future_local(async move {
        if let Ok(value) = result.await {
            done(value);
        }
    });
}

/// Liefert work() aus dem Speicher oder dem Hintergrund an done(); None gilt als „nichts da“.
fn fetch<V: Clone + Send + 'static>(
    cache: &'static Shared<V>, key: String, work: impl FnOnce(&gio::Cancellable) -> Option<V> + Send + 'static,
    done: impl FnOnce(V) + 'static,
) -> Option<gio::Cancellable> {
    if let Some(value) = cache.with_borrow_mut(|c| c.get(&key)) {
        done(value);
        return None;
    }
    let cancellable = gio::Cancellable::new();
    let handle = cancellable.clone();
    in_pool(
        clone_work(cancellable.clone(), work),
        move |value| {
            let Some(value) = value else { return };
            cache.with_borrow_mut(|c| c.store(key, value.clone()));
            if !cancellable.is_cancelled() {
                done(value);
            }
        });
    Some(handle)
}

fn clone_work<V>(
    cancellable: gio::Cancellable, work: impl FnOnce(&gio::Cancellable) -> Option<V> + Send + 'static,
) -> impl FnOnce() -> Option<V> + Send + 'static {
    move || if cancellable.is_cancelled() { None } else { work(&cancellable) }
}

pub fn texture_of(pixbuf: &gdk_pixbuf::Pixbuf) -> gdk::Texture {
    let format = if pixbuf.has_alpha() { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
    let (width, height, stride) = (pixbuf.width(), pixbuf.height(), pixbuf.rowstride() as usize);
    gdk::MemoryTexture::new(width, height, format, &pixbuf.read_pixel_bytes(), stride).upcast()
}

/// Blockierend: Vorschaubild aus dem GNOME-Speicher oder neu erzeugt.
fn texture(uri: &str, mime: &str, stamp: i64, big: bool, cancellable: &gio::Cancellable) -> Option<gdk::Texture> {
    static FACTORIES: OnceLock<[ThumbnailFactory; 2]> = OnceLock::new();
    let factory = &FACTORIES.get_or_init(|| [false, true].map(ThumbnailFactory::new))[big as usize];
    if let Some(path) = factory.lookup(uri, stamp) {
        return gdk::Texture::from_filename(path).ok();
    }
    if !factory.can_thumbnail(uri, mime, stamp) {
        return None;
    }
    let Some(pixbuf) = factory.generate(uri, mime, cancellable) else {
        if !cancellable.is_cancelled() {
            factory.save_failed(uri, stamp);
        }
        return None;
    };
    factory.save(&pixbuf, uri, stamp);
    Some(texture_of(&pixbuf))
}

fn request(info: &gio::FileInfo, pixels: f32, done: impl FnOnce(gdk::Texture) + 'static) -> Option<gio::Cancellable> {
    let target = info.attribute_string("standard::target-uri"); // auch im Papierkorb
    let file = target.map_or_else(|| real_file(info), |uri| gio::File::for_uri(&uri));
    let mime = content_type(info);
    if !pref(|p| p.thumbnails) || !file.is_native() || info_size(info) > MAX_BYTES && !mime.starts_with("video/") {
        return None;
    }
    let (uri, stamp, big) = (file.uri(), info.attribute_uint64("time::modified") as i64, pixels > 256.0);
    fetch(&TEXTURES, format!("{big} {stamp} {uri}"), move |c| texture(&uri, &mime, stamp, big, c), done)
}

/// Schaut in einen lokalen Ordner hinein.
fn peek(info: &gio::FileInfo, done: impl FnOnce(Inside) + 'static) -> Option<gio::Cancellable> {
    let file = real_file(info);
    let path = file.path().filter(|_| file.is_native())?;
    let (hidden, pictures) = pref(|p| (p.show_hidden, p.thumbnails));
    let stamp = info.attribute_uint64("time::modified");
    fetch(&INSIDES, format!("{hidden} {pictures} {stamp} {}", path.display()), move |cancellable| {
        let entries: Vec<_> = std::fs::read_dir(path).ok()?.flatten()
            .filter(|e| hidden || !e.file_name().as_encoded_bytes().starts_with(b".")).collect();
        let mut textures = vec![];
        for entry in entries.iter().take(if pictures { 400 } else { 0 }) {
            if textures.len() == 3 || cancellable.is_cancelled() {
                break;
            }
            let (mime, _) = gio::content_type_guess(Some(entry.file_name()), None::<&[u8]>);
            let Some(meta) = mime.starts_with("image/").then(|| std::fs::metadata(entry.path()).ok()).flatten() else {
                continue;
            };
            if meta.is_file() && meta.len() < PEEK_BYTES {
                let uri = gio::File::for_path(entry.path()).uri();
                textures.extend(texture(&uri, &mime, meta.mtime(), false, cancellable));
            }
        }
        Some((entries.len(), textures))
    }, done)
}

/// Symbol für Ordner mit fester Rolle wie Downloads oder Musik.
fn folder_glyph(info: &gio::FileInfo) -> Option<String> {
    let icon = info.symbolic_icon().and_downcast::<gio::ThemedIcon>()?;
    let name = icon.names().first()?.trim_end_matches("-symbolic").to_string();
    ["folder-", "user-", "drive-", "network-"].iter().any(|s| name.starts_with(s)).then(|| format!("{name}-symbolic"))
}

struct State {
    canvas: glib::WeakRef<Canvas>,
    size: Cell<i32>,
    tile: bool,
    on_count: Option<Box<dyn Fn(usize)>>,
    info: RefCell<Option<gio::FileInfo>>,
    texture: RefCell<Option<gdk::Texture>>,
    inside: RefCell<Option<Inside>>,
    pending: RefCell<Option<gio::Cancellable>>,
}

/// Bild einer Datei. `tile`: breite, randlos gefüllte Kachel; sonst quadratisch und unbeschnitten.
#[derive(Clone)]
pub struct Thumb {
    pub canvas: Canvas,
    state: Rc<State>,
}

impl Thumb {
    pub fn new(size: i32) -> Self {
        Self::build(size, false, None)
    }

    /// `on_count` erfährt bei Ordnern die Anzahl der Einträge.
    pub fn tile(size: i32, on_count: impl Fn(usize) + 'static) -> Self {
        Self::build(size, true, Some(Box::new(on_count)))
    }

    fn build(size: i32, tile: bool, on_count: Option<Box<dyn Fn(usize)>>) -> Self {
        let canvas = Canvas::new(0, 0);
        canvas.set_halign(gtk::Align::Center);
        canvas.set_valign(gtk::Align::Center);
        canvas.set_accessible_role(gtk::AccessibleRole::Presentation);
        canvas.set_overflow(if tile { gtk::Overflow::Hidden } else { gtk::Overflow::Visible });
        let state = Rc::new(State {
            canvas: canvas.downgrade(), size: Cell::new(size), tile, on_count, info: RefCell::default(),
            texture: RefCell::default(), inside: RefCell::default(), pending: RefCell::default(),
        });
        let (width, height) = state.dimensions();
        canvas.set_size(width as i32, width as i32, height as i32);
        // die Leinwand hält den Zustand, der Zustand die Leinwand nur schwach
        let drawn = state.clone();
        canvas.set_draw(move |canvas, snapshot| drawn.draw(canvas, snapshot));
        Self { canvas, state }
    }

    pub fn set_size(&self, size: i32) {
        if self.state.size.replace(size) != size {
            let (width, height) = self.state.dimensions();
            self.canvas.set_size(width as i32, width as i32, height as i32);
            let info = self.state.info.borrow().clone();
            if let Some(info) = info {
                self.set_info(&info);
            }
        }
    }

    pub fn set_info(&self, info: &gio::FileInfo) {
        self.clear();
        let state = &self.state;
        state.info.replace(Some(info.clone()));
        let pending = if is_dir(info) {
            if state.size.get() < 40 && state.on_count.is_none() {
                None
            } else {
                peek(info, glib::clone!(#[weak] state, move |inside| {
                    if let Some(on_count) = &state.on_count {
                        on_count(inside.0);
                    }
                    state.inside.replace(Some(inside));
                    state.redraw();
                }))
            }
        } else {
            let pixels = state.dimensions().0 * self.canvas.scale_factor() as f32;
            request(info, pixels, glib::clone!(#[weak] state, move |texture| {
                state.texture.replace(Some(texture));
                state.redraw();
            }))
        };
        state.pending.replace(pending);
        state.redraw();
    }

    pub fn clear(&self) {
        if let Some(pending) = self.state.pending.take() {
            pending.cancel();
        }
        self.state.info.take();
        self.state.texture.take();
        self.state.inside.take();
    }
}

impl State {
    fn redraw(&self) {
        if let Some(canvas) = self.canvas.upgrade() {
            canvas.queue_draw();
        }
    }

    fn dimensions(&self) -> (f32, f32) {
        let height = self.size.get() as f32;
        (if self.tile { (height * RATIO).round() } else { height }, height)
    }

    fn draw(&self, canvas: &Canvas, snapshot: &gtk::Snapshot) {
        let Some(info) = &*self.info.borrow() else { return };
        let (width, height) = self.dimensions();
        if let Some(texture) = &*self.texture.borrow() {
            self.draw_texture(snapshot, texture, width, height, content_type(info).starts_with("video/"));
        } else if is_dir(info) {
            let folder_height = height * if self.tile { 0.9 } else { 0.8 };
            let folder_width = (folder_height * 1.28).min(width - 2.0);
            let glyph = folder_glyph(info);
            let own = info.attribute_string(COLOR_KEY).filter(|c| !c.is_empty());
            let color = own.as_deref().unwrap_or_else(|| art::role_color(glyph.as_deref().unwrap_or("")));
            let inside = self.inside.borrow();
            let (count, textures) = inside.as_ref().map_or((0, &[][..]), |(n, t)| (*n, &t[..]));
            let area = rect((width - folder_width) / 2.0, (height - folder_height) / 2.0, folder_width, folder_height);
            art::draw_folder(canvas, snapshot, area, &art::Folder {
                color: art::color_of(color), textures, filled: count > 0, glyph: glyph.as_deref(),
            });
        } else {
            let sheet = height * if height >= 40.0 { 0.9 } else { 0.94 };
            let name = info.name();
            let extension = split_name(&name.to_string_lossy(), false).1.rsplit('.').next().unwrap_or("").to_uppercase();
            let extension = if extension.chars().count() <= 6 { extension.as_str() } else { "" };
            let area = rect((width - sheet * 0.76) / 2.0, (height - sheet) / 2.0 - 1.0, sheet * 0.76, sheet);
            art::draw_sheet(canvas, snapshot, area, &content_type(info), extension);
        }
        draw_emblems(canvas, snapshot, info, width, height);
        draw_marks(canvas, snapshot, info, width, height);
    }

    fn draw_texture(&self, snapshot: &gtk::Snapshot, texture: &gdk::Texture, width: f32, height: f32, video: bool) {
        let (own_width, own_height) = (texture.width() as f32, texture.height() as f32);
        let area = rect(0.0, 0.0, width, height);
        let clip = if self.tile && own_width >= width * 0.6 && own_height >= height * 0.6 {
            art::draw_cover(snapshot, texture, area, 10.0, if own_width >= own_height { 0.5 } else { 0.12 })
        } else {
            if self.tile {
                art::fill_rounded(snapshot, area, 10.0, &art::hex(0x888888, 0.14));
            }
            let scale = (width / own_width).min(height / own_height).min(1.0);
            let (fit_width, fit_height) = ((own_width * scale).round().max(1.0), (own_height * scale).round().max(1.0));
            let x = ((width - fit_width) / 2.0).floor();
            let fit = rect(x, ((height - fit_height) / 2.0).floor(), fit_width, fit_height);
            let radius = if height >= 96.0 { 8.0 } else if height >= 40.0 { 4.0 } else { 3.0 };
            art::draw_cover(snapshot, texture, fit, radius, 0.5)
        };
        snapshot.append_border(&clip, &[1.0; 4], &[art::EDGE; 4]);
        if height >= 48.0 && video {
            let (x, y, radius) = (width / 2.0, height / 2.0, (height / 7.0).max(10.0));
            art::draw_disc(snapshot, x, y, radius, 0.6);
            let arrow = gsk::PathBuilder::new();
            arrow.move_to(x - radius * 0.32, y - radius * 0.48);
            arrow.line_to(x + radius * 0.52, y);
            arrow.line_to(x - radius * 0.32, y + radius * 0.48);
            arrow.close();
            snapshot.append_fill(&arrow.to_path(), gsk::FillRule::Winding, &art::WHITE);
        }
    }
}

fn draw_emblems(canvas: &Canvas, snapshot: &gtk::Snapshot, info: &gio::FileInfo, width: f32, height: f32) {
    let size = (height / 5.0).floor().max(10.0);
    let link = info.has_attribute("standard::is-symlink") && info.is_symlink();
    let locked = info.has_attribute("access::can-read") && !info.boolean("access::can-read");
    let glyphs = [(link, "adw-external-link-symbolic"), (locked, "changes-prevent-symbolic")];
    for (i, (_, glyph)) in glyphs.iter().filter(|(on, _)| *on).enumerate() {
        let (x, y) = (width - (size + 2.0) * (i + 1) as f32, height - size - 2.0);
        art::draw_disc(snapshot, x + size / 2.0, y + size / 2.0, size / 2.0, 0.7);
        art::draw_glyph(canvas, snapshot, glyph, size * 0.6, x + size * 0.2, y + size * 0.2, &art::WHITE);
    }
}

fn draw_marks(canvas: &Canvas, snapshot: &gtk::Snapshot, info: &gio::FileInfo, width: f32, height: f32) {
    let app = app();
    let marks = app.marks.borrow();
    let Some(entry) = marks.get(real_file(info).path().as_deref()) else { return };
    if let Some(note) = &entry.note {
        art::draw_note(canvas, snapshot, width - 1.0, (height * 0.5).max(9.0), note);
    }
    if height < 70.0 {
        return; // in der Liste stehen die Tage in den Details
    }
    let (mut x, today) = (4.0, today());
    for (key, glyph, near) in [(Key::Due, "alarm-symbolic", 0), (Key::Expire, "user-trash-symbolic", 1)] {
        if let Some(day) = entry.day(key) {
            let color = art::hex(if days_between(&today, &day) <= near { 0xc2412d } else { 0x2b3034 }, 1.0);
            x += art::draw_chip(canvas, snapshot, x, glyph, &day_label(&day, &today), &color);
        }
    }
}
