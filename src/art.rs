//! Eigene Ordner- und Dateibilder, direkt mit GSK gezeichnet.

use crate::util::{COLOR_KEY, XDG, xdg_path};
use gtk::{gdk, glib, graphene, gsk, pango, prelude::*};
use gdk::RGBA;
use graphene::{Point, Rect};

/// Schlüssel (in den Metadaten), Name im Menü, Farbe
pub const COLORS: [(&str, &str, u32); 10] = [
    ("", "Standard", 0xd2a763), ("red", "Rot", 0xc8455a), ("orange", "Orange", 0xc9692a),
    ("yellow", "Gelb", 0xb58a16), ("green", "Grün", 0x3a8f57), ("teal", "Türkis", 0x23867c),
    ("blue", "Blau", 0x3672c4), ("violet", "Violett", 0x7a52bd), ("pink", "Rosa", 0xbd4f86),
    ("gray", "Grau", 0x6c6c74),
];
const ACCENT: u32 = 0x1f8577; // wie --accent-bg-color in style.css

pub const fn hex(rgb: u32, alpha: f32) -> RGBA {
    const fn part(rgb: u32, shift: u32) -> f32 {
        ((rgb >> shift) & 255) as f32 / 255.0
    }
    RGBA::new(part(rgb, 16), part(rgb, 8), part(rgb, 0), alpha)
}

pub const BLACK: RGBA = RGBA::BLACK;
pub const WHITE: RGBA = RGBA::WHITE;
const PAPER: RGBA = hex(0xfbfbfa, 1.0);
const LINE: RGBA = hex(0xd3d3d8, 1.0);
const SHADOW: RGBA = hex(0, 0.30);
pub const EDGE: RGBA = hex(0x888888, 0.28);

pub fn mix(a: &RGBA, b: &RGBA, amount: f32) -> RGBA {
    let part = |a: f32, b: f32| a * (1.0 - amount) + b * amount;
    RGBA::new(part(a.red(), b.red()), part(a.green(), b.green()), part(a.blue(), b.blue()), 1.0)
}

/// Ist die Farbe so hell, dass darauf dunkle Schrift gehört?
pub fn is_light(color: &RGBA) -> bool {
    0.299 * color.red() + 0.587 * color.green() + 0.114 * color.blue() > 0.5
}

fn ink(color: &RGBA) -> RGBA {
    if is_light(color) { hex(0x33240d, 1.0) } else { WHITE }
}

pub fn color_of(key: &str) -> RGBA {
    COLORS.iter().find(|(k, ..)| *k == key).map_or(hex(COLORS[0].2, 1.0), |(.., c)| hex(*c, 1.0))
}

pub fn accent() -> RGBA {
    hex(ACCENT, 1.0)
}

/// Ordner mit fester Rolle bekommen von sich aus eine Farbe.
pub fn role_color(icon: &str) -> &'static str {
    match icon {
        "folder-download-symbolic" => "blue",
        "folder-pictures-symbolic" => "green",
        "folder-music-symbolic" => "pink",
        "folder-videos-symbolic" => "red",
        "folder-documents-symbolic" => "orange",
        _ => "",
    }
}

pub fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::new(x, y, width, height)
}

pub fn rounded(area: Rect, radius: f32) -> gsk::RoundedRect {
    gsk::RoundedRect::from_rect(area, radius)
}

/// Gefülltes Rechteck mit runden Ecken.
pub fn fill_rounded(snapshot: &gtk::Snapshot, area: Rect, radius: f32, color: &RGBA) {
    snapshot.push_rounded_clip(&rounded(area, radius));
    snapshot.append_color(color, &area);
    snapshot.pop();
}

/// Füllt `area` randlos; `anchor` bestimmt, welcher Teil hoher Bilder sichtbar bleibt.
pub fn draw_cover(
    snapshot: &gtk::Snapshot, texture: &gdk::Texture, area: Rect, radius: f32, anchor: f32,
) -> gsk::RoundedRect {
    let (width, height) = (area.width(), area.height());
    let (own_width, own_height) = (texture.width() as f32, texture.height() as f32);
    let scale = (width / own_width).max(height / own_height);
    let (full_width, full_height) = (own_width * scale, own_height * scale);
    let clip = rounded(area, radius);
    snapshot.push_rounded_clip(&clip);
    snapshot.append_scaled_texture(texture, gsk::ScalingFilter::Trilinear, &rect(
        area.x() + (width - full_width) / 2.0, area.y() + (height - full_height) * anchor, full_width, full_height));
    snapshot.pop();
    clip
}

fn path(text: String) -> gsk::Path {
    gsk::Path::parse(&text).expect("fester Pfad")
}

fn folder_paths(w: f32, h: f32) -> (gsk::Path, gsk::Path) {
    let (r, tab, step) = (h * 0.09, w * 0.42, h * 0.12);
    let back = path(format!(
        "M 0 {r} Q 0 0 {r} 0 L {} 0 C {tab} 0 {} {step} {} {step} L {} {step} Q {w} {step} {w} {} L {w} {} \
         Q {w} {h} {} {h} L {r} {h} Q 0 {h} 0 {} Z",
        tab - step, tab - step * 0.4, tab + step * 0.6, w - r, step + r, h - r, w - r, h - r));
    let front = gsk::PathBuilder::new();
    front.add_rounded_rect(&rounded(rect(0.0, h * 0.36, w, h * 0.64), r));
    (back, front.to_path())
}

pub fn draw_glyph(
    widget: &impl IsA<gtk::Widget>, snapshot: &gtk::Snapshot, name: &str, size: f32, x: f32, y: f32, color: &RGBA,
) {
    let theme = gtk::IconTheme::for_display(&widget.display());
    let icon = theme.lookup_by_gicon(
        &gio::ThemedIcon::new(name), size.round() as i32, widget.scale_factor(), gtk::TextDirection::Ltr,
        gtk::IconLookupFlags::FORCE_SYMBOLIC);
    snapshot.save();
    snapshot.translate(&Point::new(x, y));
    icon.snapshot_symbolic(snapshot, size as f64, size as f64, &[*color]);
    snapshot.restore();
}

pub struct Folder<'a> {
    pub color: RGBA,
    pub textures: &'a [gdk::Texture],
    pub filled: bool,
    pub glyph: Option<&'a str>,
}

/// Ordner, aus dem der Inhalt herausschaut: Bilder, sonst leere Blätter; nichts, wenn er leer ist.
pub fn draw_folder(widget: &impl IsA<gtk::Widget>, snapshot: &gtk::Snapshot, area: Rect, folder: &Folder) {
    let (width, height, color) = (area.width(), area.height(), &folder.color);
    snapshot.save();
    snapshot.translate(&Point::new(area.x(), area.y()));
    let (back, front) = folder_paths(width, height);
    snapshot.append_fill(&back, gsk::FillRule::Winding, &mix(color, &BLACK, 0.34));
    if height >= 40.0 && (folder.filled || !folder.textures.is_empty()) {
        let count = if folder.textures.is_empty() { 2 } else { folder.textures.len().min(3) };
        let (card_width, card_height) = (width * 0.36, height * 0.52);
        let gap = (width * 0.86 - card_width) / (count.max(2) - 1) as f32;
        for i in 0..count {
            let left = if count > 1 { width * 0.07 + gap * i as f32 } else { (width - card_width) / 2.0 };
            snapshot.save();
            let top = height * if i % 2 == 1 { 0.20 } else { 0.17 };
            snapshot.translate(&Point::new(left + card_width / 2.0, top));
            snapshot.rotate(if count > 1 { [-5.0, 3.0, 6.0][i] } else { -3.0 });
            let card = rect(-card_width / 2.0, 0.0, card_width, card_height);
            snapshot.append_outset_shadow(&rounded(card, 3.0), &SHADOW, 0.0, 1.0, 0.0, 3.0);
            snapshot.append_color(&PAPER, &card);
            if let Some(texture) = folder.textures.get(i) {
                let inside = rect(-card_width / 2.0 + 2.0, 2.0, card_width - 4.0, card_height - 4.0);
                draw_cover(snapshot, texture, inside, 2.0, 0.3);
            }
            snapshot.restore();
        }
    }
    let top = height * 0.36;
    snapshot.push_fill(&front, gsk::FillRule::Winding);
    let stops = [gsk::ColorStop::new(0.0, mix(color, &WHITE, 0.16)), gsk::ColorStop::new(1.0, *color)];
    snapshot.append_linear_gradient(
        &rect(0.0, top, width, height - top), &Point::new(0.0, top), &Point::new(0.0, height), &stops);
    snapshot.append_color(&hex(0xffffff, 0.28), &rect(0.0, top, width, 1.0));
    snapshot.pop();
    if let Some(glyph) = folder.glyph {
        let size = height * if height >= 40.0 { 0.24 } else { 0.4 };
        let margin = if height >= 40.0 { height * 0.11 } else { (width - size) / 2.0 };
        draw_glyph(widget, snapshot, glyph, size, margin, height * 0.89 - size, &ink(color));
    }
    snapshot.restore();
}

/// Art einer Datei für ihr Bild: Farbe und Symbol; ohne Symbol steht Text auf dem Blatt.
pub fn sheet_style(mime: &str) -> (&'static str, Option<&'static str>) {
    use crate::util::{KINDS, starts_with_any};
    const CODE: &[&str] = &["text/x-", "text/css", "text/html", "text/javascript", "application/json",
        "application/xml", "application/x-shellscript", "application/javascript", "application/toml",
        "application/yaml"];
    if starts_with_any(mime, CODE) {
        return ("teal", None);
    }
    match (1..KINDS.len()).find(|i| starts_with_any(mime, KINDS[*i].1)) {
        Some(1) => ("blue", None),
        Some(2) => ("green", Some("image-x-generic-symbolic")),
        Some(3) => ("pink", Some("audio-x-generic-symbolic")),
        Some(4) => ("red", Some("video-x-generic-symbolic")),
        Some(5) => ("orange", Some("package-x-generic-symbolic")),
        _ => ("gray", None),
    }
}

/// Blatt mit farbigem Fuß, auf dem die Dateiendung steht.
pub fn draw_sheet(widget: &impl IsA<gtk::Widget>, snapshot: &gtk::Snapshot, area: Rect, mime: &str, extension: &str) {
    let (x, y, width, height) = (area.x(), area.y(), area.width(), area.height());
    let (color, glyph) = sheet_style(mime);
    let color = color_of(color);
    let clip = rounded(area, (height * 0.07).max(2.0));
    snapshot.append_outset_shadow(&clip, &SHADOW, 0.0, 1.0, 0.0, 3.0);
    snapshot.push_rounded_clip(&clip);
    snapshot.append_color(&PAPER, &area);
    let large = height >= 40.0;
    let foot = height * if large { 0.30 } else { 0.36 };
    snapshot.append_color(&color, &rect(x, y + height - foot, width, foot));
    let body = height - foot;
    if let Some(glyph) = glyph.filter(|_| large) {
        let size = body * 0.5;
        draw_glyph(widget, snapshot, glyph, size, x + (width - size) / 2.0, y + (body - size) / 2.0, &color);
    } else if large {
        let thick = (height * 0.028).max(1.5);
        for (i, length) in [0.45, 0.66, 0.58, 0.66].into_iter().enumerate() {
            let line = rect(x + width * 0.17, y + body * (0.20 + i as f32 * 0.18), width * length, thick);
            fill_rounded(snapshot, line, thick / 2.0, &if i == 0 { mix(&color, &WHITE, 0.35) } else { LINE });
        }
    }
    if large && !extension.is_empty() {
        let layout = text_layout(widget, extension, foot * 0.52, pango::Weight::Bold);
        let (text_width, text_height) = layout.pixel_size();
        let scale = (width * 0.86 / text_width.max(1) as f32).min(1.0);
        snapshot.save();
        snapshot.translate(&Point::new(
            x + (width - text_width as f32 * scale) / 2.0, y + height - foot / 2.0 - text_height as f32 * scale / 2.0));
        snapshot.scale(scale, scale);
        snapshot.append_layout(&layout, &WHITE);
        snapshot.restore();
    }
    snapshot.pop();
}

pub fn text_layout(widget: &impl IsA<gtk::Widget>, text: &str, size: f32, weight: pango::Weight) -> pango::Layout {
    let layout = widget.create_pango_layout(Some(text));
    let mut font = pango::FontDescription::from_string("Sans");
    font.set_weight(weight);
    font.set_absolute_size((size * pango::SCALE as f32) as f64);
    layout.set_font_description(Some(&font));
    layout
}

pub fn draw_layout(snapshot: &gtk::Snapshot, layout: &pango::Layout, x: f32, y: f32, color: &RGBA) {
    snapshot.save();
    snapshot.translate(&Point::new(x, y));
    snapshot.append_layout(layout, color);
    snapshot.restore();
}

/// Gelber Haftzettel oben rechts, leicht schief, mit dem Anfang der Notiz.
pub fn draw_note(widget: &impl IsA<gtk::Widget>, snapshot: &gtk::Snapshot, right: f32, size: f32, text: &str) {
    snapshot.save();
    snapshot.translate(&Point::new(right - size / 2.0, size * 0.53));
    snapshot.rotate(4.0);
    let half = -size / 2.0;
    let area = rect(half, half, size, size);
    snapshot.append_outset_shadow(&rounded(area, 1.0), &SHADOW, 0.0, 2.0, 0.0, 4.0);
    snapshot.append_color(&hex(0xffd84d, 1.0), &area);
    snapshot.append_color(&hex(0xefc22f, 1.0), &rect(half, half, size, size * 0.15));
    if size >= 34.0 {
        let font = (size * 0.17).max(8.0);
        let layout = text_layout(widget, text, font, pango::Weight::Medium);
        layout.set_width((size * 0.86) as i32 * pango::SCALE);
        layout.set_height(-((size * 0.76 / (font * 1.45)) as i32).max(1));
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        draw_layout(snapshot, &layout, -size * 0.42, -size * 0.31, &hex(0x3b2f00, 1.0));
    }
    snapshot.restore();
}

/// Kleine Marke mit Symbol und Text; liefert die belegte Breite.
pub fn draw_chip(
    widget: &impl IsA<gtk::Widget>, snapshot: &gtk::Snapshot, x: f32, glyph: &str, text: &str, color: &RGBA,
) -> f32 {
    let (top, height) = (4.0, 18.0);
    let layout = text_layout(widget, text, 11.0, pango::Weight::Bold);
    let width = layout.pixel_size().0 as f32 + 27.0;
    let area = rect(x, top, width, height);
    snapshot.append_outset_shadow(&rounded(area, height / 2.0), &SHADOW, 0.0, 1.0, 0.0, 2.0);
    fill_rounded(snapshot, area, height / 2.0, color);
    draw_glyph(widget, snapshot, glyph, 11.0, x + 6.0, top + 3.5, &WHITE);
    draw_layout(snapshot, &layout, x + 20.0, top + 1.5, &WHITE);
    width + 4.0
}

/// Runde dunkle Scheibe.
pub fn draw_disc(snapshot: &gtk::Snapshot, x: f32, y: f32, radius: f32, alpha: f32) {
    let disc = gsk::PathBuilder::new();
    disc.add_circle(&Point::new(x, y), radius);
    snapshot.append_fill(&disc.to_path(), gsk::FillRule::Winding, &hex(0, alpha));
}

/// Reiter eines Hängeordners: links gerundet, rechts geschwungen auslaufend.
pub fn tab_path(w: f32, h: f32) -> gsk::Path {
    let (r, slope) = (9.0, 20.0);
    path(format!(
        "M 0 {h} L 0 {r} Q 0 0 {r} 0 L {} 0 C {} 0 {} {h} {w} {h} Z", w - slope - 6.0, w - slope + 5.0,
        w - slope + 5.0))
}

/// Selbst vergebene Farbe eines lokalen Ordners.
pub fn folder_color(file: &gio::File) -> Option<glib::GString> {
    if !file.is_native() {
        return None;
    }
    let info = file.query_info(COLOR_KEY, gio::FileQueryInfoFlags::NONE, gio::Cancellable::NONE).ok()?;
    info.attribute_string(COLOR_KEY).filter(|c| !c.is_empty())
}

/// Farbe des Reiters: eigene Farbe, sonst die der Rolle (Downloads blau, Bilder grün …).
pub fn location_color(file: &gio::File) -> RGBA {
    if file.has_uri_scheme("fundus") {
        return accent();
    }
    if let Some(key) = folder_color(file) {
        return color_of(&key);
    }
    let path = file.path();
    let role = XDG.iter().find(|(dir, ..)| path.is_some() && xdg_path(*dir) == path);
    color_of(role.map_or("", |(_, _, icon)| role_color(icon)))
}
