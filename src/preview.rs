//! Schnellvorschau (Leertaste): Bilder, Text, PDF, Audio, Video; sonst Bild und Eckdaten.

use crate::browser::{Browser, allows};
use crate::thumbs::{Thumb, texture_of};
use crate::util::*;
use crate::window::Window;
use adw::prelude::*;
use gtk::{gdk, gdk_pixbuf, glib, pango};
use sourceview5::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const TEXT_LIMIT: usize = 300_000;
const IMAGE_LIMIT: i32 = 2400;

fn load_image(path: &std::path::Path) -> Result<gdk::Texture, glib::Error> {
    let pixbuf = gdk_pixbuf::Pixbuf::from_file(path)?;
    let pixbuf = pixbuf.apply_embedded_orientation().unwrap_or(pixbuf);
    let largest = pixbuf.width().max(pixbuf.height());
    if largest <= IMAGE_LIMIT {
        return Ok(texture_of(&pixbuf));
    }
    let shrink = |side: i32| (side as i64 * IMAGE_LIMIT as i64 / largest as i64).max(1) as i32;
    let small =
        pixbuf.scale_simple(shrink(pixbuf.width()), shrink(pixbuf.height()), gdk_pixbuf::InterpType::Bilinear);
    Ok(texture_of(&small.unwrap_or(pixbuf)))
}

/// Anfang einer Textdatei; None bei Binärdaten oder Lesefehler.
fn load_text(file: &gio::File) -> Option<String> {
    let stream = file.read(gio::Cancellable::NONE).ok()?;
    let mut data = vec![0; TEXT_LIMIT];
    let (count, _) = stream.read_all(&mut data, gio::Cancellable::NONE).ok()?;
    data.truncate(count);
    if data.contains(&0) {
        return None;
    }
    let end = if count == TEXT_LIMIT { "\n\n… gekürzt" } else { "" };
    Some(String::from_utf8_lossy(&data).into_owned() + end)
}

fn pdf_view(file: &gio::File) -> Option<gtk::Widget> {
    let document = poppler::Document::from_gfile(file, None, gio::Cancellable::NONE).ok()?;
    let (pages, index) = (document.n_pages(), Rc::new(Cell::new(0)));
    if pages < 1 {
        return None;
    }
    let area = gtk::DrawingArea::builder().vexpand(true).margin_top(12).margin_start(12).margin_end(12).build();
    area.set_draw_func(glib::clone!(#[strong] index, move |_, cr, width, height| {
        let Some(page) = document.page(index.get()) else { return };
        let ((width, height), (page_width, page_height)) = ((width as f64, height as f64), page.size());
        let scale = (width / page_width).min(height / page_height);
        cr.translate((width - page_width * scale) / 2.0, (height - page_height * scale) / 2.0);
        cr.scale(scale, scale);
        cr.rectangle(0.0, 0.0, page_width, page_height);
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.fill();
        page.render(cr);
    }));
    let label = gtk::Label::builder().css_classes(["numeric", "dim-label"]).label(format!("Seite 1 von {pages}")).build();
    let button = |icon: &str, tip: &str, step: i32| {
        let button = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["flat", "circular"]).build();
        button.connect_clicked(glib::clone!(#[weak] area, #[weak] label, #[strong] index, move |_| {
            index.set((index.get() + step).clamp(0, pages - 1));
            label.set_text(&format!("Seite {} von {pages}", index.get() + 1));
            area.queue_draw();
        }));
        button
    };
    let bar = gtk::Box::builder().halign(gtk::Align::Center).spacing(12).margin_top(6).margin_bottom(6).build();
    bar.append(&button("go-previous-symbolic", "Vorherige Seite", -1));
    bar.append(&label);
    bar.append(&button("go-next-symbolic", "Nächste Seite", 1));
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    content.append(&area);
    content.append(&bar);
    Some(content.upcast())
}

fn facts_view(info: &gio::FileInfo) -> gtk::Widget {
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).valign(gtk::Align::Center)
        .vexpand(true).build();
    let thumb = Thumb::new(192);
    thumb.set_info(info);
    content.append(&thumb.canvas);
    content.append(&gtk::Label::builder().label(info.display_name()).css_classes(["title-2"]).wrap(true).margin_top(12)
        .wrap_mode(pango::WrapMode::WordChar).justify(gtk::Justification::Center).max_width_chars(40).build());
    let mut parts = vec![type_label(info)];
    if !is_dir(info) {
        parts.push(fmt_size(info_size(info)));
    }
    parts.push(fmt_date(info.attribute_uint64("time::modified") as i64));
    content.append(&gtk::Label::builder().label(parts.join(" · ")).css_classes(["dim-label"]).wrap(true).build());
    content.upcast()
}

fn text_view(file: &gio::File, text: &str) -> gtk::Widget {
    let buffer = sourceview5::Buffer::new(None);
    buffer.set_text(text);
    let language = sourceview5::LanguageManager::default().guess_language(file.basename(), None);
    buffer.set_language(language.as_ref());
    let scheme = if adw::StyleManager::default().is_dark() { "Adwaita-dark" } else { "Adwaita" };
    buffer.set_style_scheme(sourceview5::StyleSchemeManager::default().scheme(scheme).as_ref());
    let view = sourceview5::View::builder().buffer(&buffer).editable(false).cursor_visible(false).monospace(true)
        .left_margin(12).right_margin(12).top_margin(12).bottom_margin(12).wrap_mode(gtk::WrapMode::WordChar)
        .show_line_numbers(language.is_some()).build();
    gtk::ScrolledWindow::builder().child(&view).build().upcast()
}

/// Bleibt offen, während die Pfeiltasten die Auswahl im Browser weiterbewegen.
struct Preview {
    dialog: adw::Dialog,
    browser: Rc<Browser>,
    title: adw::WindowTitle,
    content: adw::Bin,
    info: RefCell<Option<gio::FileInfo>>,
    video: RefCell<Option<gtk::Video>>,
}

pub fn show_preview(parent: &Window, browser: &Rc<Browser>, info: &gio::FileInfo) {
    let title = adw::WindowTitle::new("", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let content = adw::Bin::new();
    let view = adw::ToolbarView::builder().content(&content).build();
    view.add_top_bar(&header);
    let dialog = adw::Dialog::builder().content_width(900).content_height(660).child(&view).build();
    let this = Rc::new(Preview {
        dialog, browser: browser.clone(), title, content, info: RefCell::default(), video: RefCell::default(),
    });
    for (icon, tip, step) in [("go-previous-symbolic", "Vorherige Datei", -1), ("go-next-symbolic", "Nächste Datei", 1)] {
        let button = gtk::Button::builder().icon_name(icon).tooltip_text(tip).build();
        button.connect_clicked(glib::clone!(#[weak] this, move |_| this.step(step)));
        header.pack_start(&button);
    }
    let open = gtk::Button::builder().label("Öffnen").css_classes(["suggested-action"]).build();
    open.connect_clicked(glib::clone!(#[weak] this, move |_| this.open()));
    header.pack_end(&open);
    let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
    keys.connect_key_pressed(glib::clone!(
        #[weak] this, #[upgrade_or] glib::Propagation::Proceed, move |_, key, _, state| this.on_key(key, state)));
    this.dialog.add_controller(keys);
    // Hält die Vorschau am Leben, bis sie geschlossen wird
    let owner = RefCell::new(Some(this.clone()));
    this.dialog.connect_closed(move |_| if let Some(this) = owner.take() { this.stop() });
    this.show(info);
    this.dialog.present(Some(&parent.widget));
}

impl Preview {
    fn on_key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        if state.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
            return glib::Propagation::Proceed;
        }
        match key {
            gdk::Key::space => {
                self.dialog.close();
            }
            gdk::Key::Left | gdk::Key::Up => self.step(-1),
            gdk::Key::Right | gdk::Key::Down => self.step(1),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn step(self: &Rc<Self>, delta: i64) {
        if let Some(info) = self.browser.move_selection(delta) {
            self.show(&info);
        }
    }

    fn open(&self) {
        self.dialog.close();
        if let (Some(window), Some(info)) = (self.browser.window(), self.info.borrow().clone()) {
            window.open_infos(&[info]);
        }
    }

    fn stop(&self) {
        if let Some(video) = self.video.take() {
            if let Some(stream) = video.media_stream() {
                stream.pause();
            }
            video.set_file(None::<&gio::File>);
        }
    }

    fn show(self: &Rc<Self>, info: &gio::FileInfo) {
        self.stop();
        self.info.replace(Some(info.clone()));
        let (file, mime, size) = (real_file(info), content_type(info), info_size(info));
        self.title.set_title(&info.display_name());
        let kind = type_label(info);
        self.title.set_subtitle(&if is_dir(info) { kind } else { format!("{kind}, {}", fmt_size(size)) });
        let path = file.path();
        if is_dir(info) || !allows(info, "access::can-read") {
            self.content.set_child(Some(&facts_view(info)));
        } else if let Some(path) = path.filter(|_| mime.starts_with("image/")) {
            self.load(move || load_image(&path), |texture| {
                let picture = gtk::Picture::builder().paintable(&texture.ok()?)
                    .content_fit(gtk::ContentFit::ScaleDown).margin_start(12).margin_end(12).margin_bottom(12).build();
                Some(picture.upcast())
            });
        } else if starts_with_any(&mime, &["video/", "audio/"]) {
            let video = gtk::Video::builder().autoplay(true).file(&file).build();
            self.content.set_child(Some(&video));
            self.video.replace(Some(video));
        } else if mime == "application/pdf" {
            self.content.set_child(Some(&pdf_view(&file).unwrap_or_else(|| facts_view(info))));
        } else if gio::content_type_is_a(&mime, "text/plain") || size == 0 {
            let source = file.clone();
            self.load(move || load_text(&source), move |text| Some(text_view(&file, &text?)));
        } else {
            self.content.set_child(Some(&facts_view(info)));
        }
    }

    /// Lädt im Hintergrund; ohne brauchbares Ergebnis erscheinen die Eckdaten.
    fn load<T: 'static>(
        self: &Rc<Self>, work: impl FnOnce() -> T + 'static, build: impl FnOnce(T) -> Option<gtk::Widget> + 'static,
    ) {
        let spinner = adw::Spinner::builder().halign(gtk::Align::Center).valign(gtk::Align::Center).width_request(48)
            .height_request(48).build();
        self.content.set_child(Some(&spinner));
        let info = self.info.borrow().clone();
        background(work, glib::clone!(#[weak(rename_to = this)] self, move |result| {
            if let Some(info) = info.filter(|info| this.info.borrow().as_ref() == Some(info)) {
                this.content.set_child(Some(&build(result).unwrap_or_else(|| facts_view(&info))));
            }
        }));
    }
}
