//! Zeitstrahl: Wann wurde in diesem Ordner gearbeitet? Aufziehen filtert auf den Zeitraum.

use crate::art::{self, rect};
use crate::canvas::Canvas;
use crate::util::{fmt_count, fmt_date, mtime};
use gtk::{gdk, glib, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const BARS: usize = 72;
const MARKS: [(&str, f64); 7] = [
    ("jetzt", 0.0), ("Stunde", 1.0), ("Tag", 24.0), ("Woche", 168.0), ("Monat", 730.0), ("Jahr", 8766.0),
    ("10 Jahre", 87660.0),
];

/// Achse nach logarithmischem Alter: rechts (1) jetzt, links (0) das Älteste.
#[derive(Clone, Copy)]
struct Axis {
    now: f64,
    span: f64,
}

impl Axis {
    fn new(now: f64, oldest: f64) -> Self {
        Self { now, span: (((now - oldest) / 3600.0).max(24.0) * 1.02).ln_1p() }
    }

    fn position(&self, stamp: f64) -> f64 {
        (1.0 - ((self.now - stamp).max(0.0) / 3600.0).ln_1p() / self.span).max(0.0)
    }

    fn stamp_at(&self, position: f64) -> f64 {
        self.now - ((1.0 - position) * self.span).exp_m1() * 3600.0
    }
}

pub struct Timeline {
    pub widget: gtk::Revealer,
    pub canvas: Canvas,
    label: gtk::Label,
    reset: gtk::Button,
    axis: Cell<Axis>,
    stamps: RefCell<Vec<f64>>,
    bars: RefCell<[u32; BARS]>,
    /// Von und bis als Anteil 0…1
    pub range: Cell<Option<(f64, f64)>>,
    on_range: RefCell<Option<Box<dyn Fn()>>>,
}

fn now() -> f64 {
    glib::real_time() as f64 / 1e6
}

impl Timeline {
    pub fn new() -> Rc<Self> {
        let canvas = Canvas::new(120, 58);
        canvas.set_hexpand(true);
        canvas.set_focusable(true);
        canvas.add_css_class("timeline");
        canvas.set_cursor_from_name(Some("col-resize"));
        canvas.update_property(&[gtk::accessible::Property::Label(
            "Zeitstrahl. Pfeiltasten verschieben den Zeitraum.")]);
        let label = gtk::Label::builder().xalign(0.0).hexpand(true).css_classes(["caption", "numeric"]).build();
        let reset = gtk::Button::builder().label("Alles zeigen").css_classes(["flat", "caption"]).visible(false).build();
        let top = gtk::Box::default();
        top.append(&label);
        top.append(&reset);
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["timeline-bar"]).build();
        content.append(&top);
        content.append(&canvas);
        let widget = gtk::Revealer::builder().child(&content)
            .transition_type(gtk::RevealerTransitionType::SlideDown).build();
        let this = Rc::new(Self {
            widget, canvas, label, reset, axis: Cell::new(Axis::new(now(), now())), stamps: RefCell::default(),
            bars: RefCell::new([0; BARS]), range: Cell::default(), on_range: RefCell::default(),
        });
        this.connect();
        this
    }

    pub fn connect_range(&self, changed: impl Fn() + 'static) {
        self.on_range.replace(Some(Box::new(changed)));
    }

    fn connect(self: &Rc<Self>) {
        self.canvas.set_draw(glib::clone!(#[weak(rename_to = this)] self, move |c, snapshot| this.draw(c, snapshot)));
        self.reset.connect_clicked(glib::clone!(#[weak(rename_to = this)] self, move |_| this.set_range(0.0, 0.0)));
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin(glib::clone!(#[weak(rename_to = this)] self, move |_, x, _| {
            this.canvas.grab_focus();
            let start = x / this.canvas.width() as f64;
            this.set_range(start, start);
        }));
        drag.connect_drag_update(glib::clone!(#[weak(rename_to = this)] self, move |gesture, dx, _| {
            let (start, _) = gesture.start_point().unwrap_or_default();
            let width = this.canvas.width() as f64;
            this.set_range(start / width, (start + dx) / width);
        }));
        self.canvas.add_controller(drag);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)] self, #[upgrade_or] glib::Propagation::Proceed,
            move |_, key, _, _| this.on_key(key)));
        self.canvas.add_controller(keys);
    }

    pub fn load<'a>(&self, infos: impl Iterator<Item = &'a gio::FileInfo>) {
        let stamps: Vec<_> = infos.map(mtime).filter(|s| *s > 0).map(|s| s as f64).collect();
        let axis = Axis::new(now(), stamps.iter().copied().fold(f64::INFINITY, f64::min).min(now()));
        let mut bars = [0; BARS];
        for stamp in &stamps {
            bars[((axis.position(*stamp) * BARS as f64) as usize).min(BARS - 1)] += 1;
        }
        self.axis.set(axis);
        self.stamps.replace(stamps);
        self.bars.replace(bars);
        self.refresh();
    }

    pub fn contains(&self, stamp: f64) -> bool {
        self.range.get().is_none_or(|(start, end)| (start..=end).contains(&self.axis.get().position(stamp)))
    }

    pub fn set_range(&self, a: f64, b: f64) {
        let (start, end) = (a.min(b).max(0.0), a.max(b).min(1.0));
        self.range.set((end - start > 0.008).then_some((start, end)));
        self.refresh();
        if let Some(on_range) = &*self.on_range.borrow() {
            on_range();
        }
    }

    pub fn clear(&self) {
        self.range.set(None);
        self.refresh();
    }

    fn refresh(&self) {
        let text = match self.range.get() {
            None => "Zeitraum aufziehen".into(),
            Some((start, end)) => {
                let count = self.stamps.borrow().iter().filter(|s| self.contains(**s)).count();
                let [first, last] = [start, end].map(|p| fmt_date(self.axis.get().stamp_at(p) as i64));
                let span = if first == last { first } else { format!("{first} bis {last}") };
                format!("{}  ·  {span}", fmt_count(count))
            }
        };
        self.label.set_text(&text);
        self.reset.set_visible(self.range.get().is_some());
        self.canvas.queue_draw();
    }

    fn on_key(&self, key: gdk::Key) -> glib::Propagation {
        let step = 2.0 / BARS as f64;
        match (key, self.range.get()) {
            (gdk::Key::Escape, Some(_)) => self.set_range(0.0, 0.0),
            (gdk::Key::Left | gdk::Key::Right, None) => self.set_range(1.0 - step * 4.0, 1.0),
            (gdk::Key::Left | gdk::Key::Right, Some((start, end))) => {
                let shift = if key == gdk::Key::Left { -step } else { step };
                if start + shift >= 0.0 && end + shift <= 1.0001 {
                    self.set_range(start + shift, end + shift);
                }
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn draw(&self, canvas: &Canvas, snapshot: &gtk::Snapshot) {
        let (width, base) = (canvas.width() as f32, canvas.height() as f32 - 17.0);
        let (text, accent, bars) = (canvas.color(), art::accent(), self.bars.borrow());
        let (top, slot) = (*bars.iter().max().unwrap().max(&1) as f32, width / BARS as f32);
        let range = self.range.get();
        if let Some((start, end)) = range {
            let band = rect(start as f32 * width, 0.0, (end - start) as f32 * width, base);
            art::fill_rounded(snapshot, band, 6.0, &accent.with_alpha(0.22));
        }
        for (i, count) in bars.iter().enumerate() {
            let tall = if *count == 0 { 2.0 } else { 5.0 + (base - 9.0) * (*count as f32 / top).sqrt() };
            let middle = (i as f64 + 0.5) / BARS as f64;
            let color = match range {
                Some((start, end)) if (start..=end).contains(&middle) => accent,
                None if *count > 0 => text.with_alpha(0.42),
                _ => text.with_alpha(0.18),
            };
            let bar = rect(i as f32 * slot + 1.0, base - tall, slot - 2.0, tall);
            art::fill_rounded(snapshot, bar, (tall / 2.0).min(2.5), &color);
        }
        let mut last = width + 8.0;
        for (label, hours) in MARKS {
            let x = (1.0 - hours.ln_1p() / self.axis.get().span) as f32 * width;
            let layout = art::text_layout(canvas, label, 11.0, pango::Weight::Normal);
            let wide = layout.pixel_size().0 as f32;
            let left = (x - wide / 2.0).min(width - wide);
            if left >= 0.0 && left + wide <= last - 8.0 {
                art::draw_layout(snapshot, &layout, left, base + 2.0, &text.with_alpha(0.6));
                last = left;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Axis;

    #[test]
    fn axis_is_reversible_and_ordered() {
        let axis = Axis::new(1e9, 1e9 - 40.0 * 86400.0);
        let day = 1e9 - 86400.0;
        assert!((axis.stamp_at(axis.position(day)) - day).abs() < 1.0);
        assert_eq!(axis.position(1e9 + 5.0), 1.0);
        let week = axis.position(1e9 - 7.0 * 86400.0);
        assert!(0.0 < week && week < axis.position(day) && axis.position(day) < 1.0);
    }
}
