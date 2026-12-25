//! Offene Tabs als Ordnerreiter in der Farbe ihres Ordners.

use crate::app::app;
use crate::art;
use crate::canvas::Canvas;
use crate::util::*;
use crate::window::{Window, item, menu};
use gtk::{gdk, glib, gsk, pango, prelude::*};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

struct Tab {
    page: adw::TabPage,
    widget: gtk::Overlay,
    button: gtk::ToggleButton,
    label: gtk::Label,
    close: gtk::Button,
    shape: Canvas,
    color: Rc<Cell<gdk::RGBA>>,
}

pub struct TabStrip {
    pub widget: gtk::ScrolledWindow,
    /// Farbe des offenen Ordners
    pub color: Cell<gdk::RGBA>,
    view: adw::TabView,
    row: gtk::Box,
    tabs: RefCell<Vec<Tab>>,
    popover: gtk::PopoverMenu,
}

fn pages(view: &adw::TabView) -> Vec<adw::TabPage> {
    (0..view.n_pages()).map(|i| view.nth_page(i)).collect()
}

impl TabStrip {
    pub fn new(view: &adw::TabView) -> Rc<Self> {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let widget = gtk::ScrolledWindow::builder().child(&row).vscrollbar_policy(gtk::PolicyType::Never)
            .hscrollbar_policy(gtk::PolicyType::External).hexpand(true).valign(gtk::Align::End).build();
        let popover = gtk::PopoverMenu::from_model(Some(&menu(vec![
            vec![item("Tab duplizieren", "duplicate-tab")],
            vec![item("Andere Tabs schließen", "close-other-tabs"), item("Tab schließen", "close-tab")],
        ])));
        popover.set_parent(&widget);
        let this = Rc::new(Self {
            widget, color: Cell::new(art::color_of("")), view: view.clone(), row, tabs: RefCell::default(), popover,
        });
        view.connect_selected_page_notify(glib::clone!(#[weak] this, move |_| this.sync()));
        view.connect_page_attached(glib::clone!(#[weak] this, move |_, _, _| this.sync()));
        view.connect_page_detached(glib::clone!(#[weak] this, move |_, _, _| this.sync()));
        view.connect_page_reordered(glib::clone!(#[weak] this, move |_, _, _| this.sync()));
        this.widget.hadjustment().connect_changed(glib::clone!(#[weak] this, move |_| this.reveal()));
        // beim Schließen des Menüs läuft die gewählte Aktion erst noch
        this.popover.connect_closed(glib::clone!(#[weak] this, move |_| {
            glib::idle_add_local_once(glib::clone!(#[weak] this, move || if let Some(window) = this.window() {
                window.menu_page.take();
            }));
        }));
        let drop = gtk::DropTarget::new(adw::TabPage::static_type(), gdk::DragAction::MOVE);
        drop.connect_drop(glib::clone!(#[weak] this, #[upgrade_or] false, move |_, value, x, _| {
            value.get().is_ok_and(|page| this.take(&page, x))
        }));
        this.widget.add_controller(drop);
        this
    }

    fn window(&self) -> Option<Rc<Window>> {
        app().window_of(&self.widget)
    }

    pub fn close(&self) {
        self.popover.unparent();
    }

    /// Gleicht die Reiter mit den offenen Tabs ab.
    pub fn sync(self: &Rc<Self>) {
        let pages = pages(&self.view);
        let selected = self.view.selected_page();
        let mut tabs = self.tabs.borrow_mut();
        tabs.retain(|tab| pages.contains(&tab.page) || {
            self.row.remove(&tab.widget);
            false
        });
        for page in &pages {
            if !tabs.iter().any(|tab| tab.page == *page) {
                let tab = self.new_tab(page);
                self.row.append(&tab.widget);
                tabs.push(tab);
            }
        }
        tabs.sort_by_key(|tab| self.view.page_position(&tab.page));
        let mut before: Option<&gtk::Overlay> = None;
        for tab in tabs.iter() {
            self.row.reorder_child_after(&tab.widget, before);
            before = Some(&tab.widget);
            let current = selected.as_ref() == Some(&tab.page);
            let own = app().browser_of(&tab.page.child()).map_or(art::color_of(""), |b| art::location_color(&b.here()));
            let color = if current { own } else { art::mix(&own, &art::BLACK, 0.45) };
            if current {
                self.color.set(own);
            }
            tab.color.set(color);
            tab.shape.queue_draw();
            tab.label.set_text(&tab.page.title());
            tab.button.set_tooltip_markup(tab.page.tooltip().as_deref());
            tab.button.set_active(current);
            tab.close.set_visible(pages.len() > 1);
            set_class(&tab.widget, "current", current);
            set_class(&tab.widget, "closable", pages.len() > 1);
            set_class(&tab.widget, "dark-ink", art::is_light(&color));
        }
        drop(tabs);
        self.reveal();
    }

    /// Rollt den offenen Reiter ins Bild.
    fn reveal(self: &Rc<Self>) {
        // erst nach dem Anordnen steht fest, wo der Reiter liegt
        glib::idle_add_local_once(glib::clone!(#[weak(rename_to = this)] self, move || {
            let tabs = this.tabs.borrow();
            let current = tabs.iter().find(|tab| this.view.selected_page().as_ref() == Some(&tab.page));
            if let (Some(tab), Some(viewport)) = (current, this.widget.child().and_downcast::<gtk::Viewport>()) {
                viewport.scroll_to(&tab.widget, None);
            }
        }));
    }

    fn new_tab(self: &Rc<Self>, page: &adw::TabPage) -> Tab {
        let color = Rc::new(Cell::new(art::color_of("")));
        let label = gtk::Label::builder().ellipsize(pango::EllipsizeMode::End).width_chars(9).max_width_chars(26)
            .build();
        let shape = Canvas::new(0, 0);
        let content = gtk::Overlay::builder().child(&shape).build();
        content.add_overlay(&label);
        content.set_measure_overlay(&label, true);
        let button = gtk::ToggleButton::builder().child(&content).build();
        let close = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text("Tab schließen (Strg+W)")
            .css_classes(["flat", "circular", "tab-close"]).halign(gtk::Align::End).valign(gtk::Align::Center).build();
        let widget = gtk::Overlay::builder().child(&button).css_classes(["folder-tab"]).build();
        widget.add_overlay(&close);

        shape.set_draw(glib::clone!(#[weak] button, #[strong] color, move |shape, snapshot| {
            let path = art::tab_path(shape.width() as f32, shape.height() as f32);
            let hover = button.state_flags().contains(gtk::StateFlags::PRELIGHT);
            let fill = if hover { art::mix(&color.get(), &art::WHITE, 0.14) } else { color.get() };
            snapshot.append_fill(&path, gsk::FillRule::Winding, &fill);
            snapshot.append_stroke(&path, &gsk::Stroke::new(1.0), &art::WHITE.with_alpha(0.16));
        }));
        button.connect_state_flags_changed(glib::clone!(#[weak] shape, move |_, _| shape.queue_draw()));
        button.connect_clicked(glib::clone!(#[weak(rename_to = this)] self, #[weak] page, move |button| {
            this.view.set_selected_page(&page);
            button.set_active(true); // ein Klick auf den offenen Tab schaltet ihn nicht aus
        }));
        close.connect_clicked(glib::clone!(
            #[weak(rename_to = this)] self, #[weak] page, move |_| this.view.close_page(&page)));

        let clicks = gtk::GestureClick::builder().button(0).build();
        clicks.connect_pressed(glib::clone!(#[weak(rename_to = this)] self, #[weak] page, move |click, _, x, y| {
            let Some(widget) = click.widget() else { return };
            match click.current_button() {
                gdk::BUTTON_MIDDLE => this.view.close_page(&page),
                gdk::BUTTON_SECONDARY => this.show_menu(&page, &widget, x, y),
                _ => return,
            }
            click.set_state(gtk::EventSequenceState::Claimed);
        }));
        widget.add_controller(clicks);

        // Dateien über einen Reiter halten öffnet ihn, dann lässt sich darin ablegen
        let hover = gtk::DropControllerMotion::new();
        hover.connect_enter(glib::clone!(#[weak(rename_to = this)] self, #[weak] page, move |hover, _, _| {
            if !hover.drop().is_some_and(|d| d.formats().contains_type(gdk::FileList::static_type())) {
                return;
            }
            glib::timeout_add_local_once(Duration::from_millis(600), glib::clone!(
                #[weak] this, #[weak] page, #[weak] hover, move || if hover.contains_pointer() {
                    this.view.set_selected_page(&page);
                }));
        }));
        widget.add_controller(hover);

        let drag = gtk::DragSource::builder().actions(gdk::DragAction::MOVE)
            .propagation_phase(gtk::PropagationPhase::Capture).build();
        // Schon das Drücken öffnet den Tab und gehört ihm allein, sonst verschiebt das Ziehen mal den Tab, mal das Fenster
        drag.connect_begin(glib::clone!(#[weak(rename_to = this)] self, #[weak] page, move |drag, _| {
            drag.set_state(gtk::EventSequenceState::Claimed);
            this.view.set_selected_page(&page);
        }));
        drag.connect_prepare(glib::clone!(#[weak] page, #[weak] widget, #[upgrade_or] None, move |drag, x, y| {
            drag.set_icon(Some(&gtk::WidgetPaintable::new(Some(&widget)).current_image()), x as i32, y as i32);
            Some(gdk::ContentProvider::for_value(&page.to_value()))
        }));
        drag.connect_drag_cancel(glib::clone!(
            #[weak(rename_to = this)] self, #[weak] page, #[upgrade_or] false, move |_, _, reason| {
                if reason == gdk::DragCancelReason::UserCancelled || this.view.n_pages() < 2 {
                    return false;
                }
                let window = Window::new();
                this.view.transfer_page(&page, &window.tabs, 0);
                window.widget.present();
                true
            }));
        button.add_controller(drag);
        Tab { page: page.clone(), widget, button, label, close, shape, color }
    }

    fn show_menu(&self, page: &adw::TabPage, tab: &gtk::Widget, x: f64, y: f64) {
        let point = tab.compute_point(&self.widget, &gtk::graphene::Point::new(x as f32, y as f32));
        let (Some(window), Some(point)) = (self.window(), point) else { return };
        window.menu_page.replace(Some(page.clone()));
        self.popover.set_pointing_to(Some(&gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, 1)));
        self.popover.popup();
    }

    /// Nimmt einen gezogenen Tab an der Stelle `x` auf, auch aus einem anderen Fenster.
    fn take(&self, page: &adw::TabPage, x: f64) -> bool {
        let before = |tab: &&Tab| {
            tab.page != *page && tab.widget.compute_bounds(&self.widget).is_some_and(|b| (b.center().x() as f64) < x)
        };
        let place = self.tabs.borrow().iter().filter(before).count() as i32;
        if pages(&self.view).contains(page) {
            self.view.reorder_page(page, place);
        } else {
            let source = app().windows.borrow().iter().map(|w| w.tabs.clone()).find(|v| pages(v).contains(page));
            let Some(source) = source else { return false };
            source.transfer_page(page, &self.view, place);
        }
        self.view.set_selected_page(page);
        true
    }
}
