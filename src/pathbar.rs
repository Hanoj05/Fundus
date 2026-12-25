//! Pfad des offenen Ordners, jeder Teil ein Knopf. Ein Klick auf den offenen Ordner oder daneben
//! macht daraus ein Eingabefeld, ebenso Strg+L.

use crate::app::app;
use crate::util::*;
use crate::window::Window;
use gtk::{gdk, glib, pango, prelude::*};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Ordnerkette ab Home, Laufwerk oder Wurzel bis `file`.
fn ancestors(file: &gio::File) -> Vec<gio::File> {
    let mut chain = vec![file.clone()];
    let mut file = file.clone();
    while !file.has_uri_scheme("fundus") && !file.equal(&home()) && mount_at(&file).is_none()
        && let Some(parent) = file.parent()
    {
        chain.insert(0, parent.clone());
        file = parent;
    }
    chain
}

fn root_icon(file: &gio::File) -> &'static str {
    if file.equal(&home()) {
        "user-home-symbolic"
    } else if let Some((_, icon)) = special(file) {
        icon
    } else if file.is_native() {
        "drive-harddisk-symbolic"
    } else {
        "folder-remote-symbolic"
    }
}

fn expand_home(text: &str) -> PathBuf {
    match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => glib::home_dir().join(rest.trim_start_matches('/')),
        _ => text.into(),
    }
}

/// Ergänzt einen lokalen Pfad wie die Shell bis zum gemeinsamen Anfang.
fn complete(text: &str) -> String {
    let Some(slash) = text.rfind('/') else { return text.into() };
    let (folder, prefix) = text.split_at(slash + 1);
    let Ok(entries) = std::fs::read_dir(expand_home(folder)) else { return text.into() };
    let names: Vec<String> = entries.flatten().filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(prefix) && (!prefix.is_empty() || !n.starts_with('.'))).collect();
    let Some(first) = names.first() else { return text.into() };
    let common = names.iter().fold(first.as_str(), |common, name| {
        let same = common.char_indices().zip(name.chars()).find(|((_, a), b)| a != b).map(|((i, _), _)| i);
        &common[..same.unwrap_or(common.len().min(name.len()))]
    });
    format!("{folder}{common}{}", if names.len() == 1 { "/" } else { "" })
}

fn crumb(label: &str, icon: Option<&str>, current: bool) -> gtk::Button {
    let content = gtk::Box::builder().spacing(6).build();
    if let Some(icon) = icon {
        content.append(&gtk::Image::from_icon_name(icon));
    }
    content.append(&gtk::Label::builder().label(label).ellipsize(pango::EllipsizeMode::Middle).max_width_chars(30)
        .build());
    let button = gtk::Button::builder().child(&content).css_classes(["crumb"]).build();
    if current {
        button.add_css_class("current");
    }
    button
}

pub struct PathBar {
    pub widget: gtk::Stack,
    location: RefCell<gio::File>,
    crumbs: gtk::Box,
    scroller: gtk::ScrolledWindow,
    pub entry: gtk::Entry,
    popover: gtk::PopoverMenu,
}

impl PathBar {
    pub fn new() -> Rc<Self> {
        let crumbs = gtk::Box::builder().build();
        let scroller = gtk::ScrolledWindow::builder().child(&crumbs).vscrollbar_policy(gtk::PolicyType::Never)
            .hscrollbar_policy(gtk::PolicyType::External).build();
        // Krümel behalten ihre Wunschbreite und scrollen, statt zu „…“ zu schrumpfen
        let viewport = scroller.child().and_downcast::<gtk::Viewport>().unwrap();
        viewport.set_hscroll_policy(gtk::ScrollablePolicy::Natural);
        // große Wunschbreite, damit das Feld die Zeile ausfüllt
        let entry = gtk::Entry::builder().max_width_chars(200).input_purpose(gtk::InputPurpose::Url)
            .placeholder_text("Pfad oder Adresse eingeben").build();
        let widget = gtk::Stack::builder().hexpand(true).valign(gtk::Align::Center).css_classes(["pathbar"])
            .transition_type(gtk::StackTransitionType::Crossfade).transition_duration(120).build();
        widget.add_child(&scroller);
        widget.add_child(&entry);
        let popover = gtk::PopoverMenu::from_model(None::<&gio::MenuModel>);
        popover.set_parent(&widget);
        scroller.hadjustment().connect_changed(|adjustment| {
            glib::idle_add_local_once(glib::clone!(
                #[weak] adjustment, move || adjustment.set_value(adjustment.upper())));
        });

        let this = Rc::new(Self {
            widget, location: RefCell::new(start_page()), crumbs, scroller, entry,
            popover,
        });
        let click = gtk::GestureClick::new();
        click.connect_released(glib::clone!(#[weak] this, move |_, _, x, y| {
            let on_button = this.scroller.pick(x, y, gtk::PickFlags::DEFAULT)
                .is_some_and(|w| w.is::<gtk::Button>() || w.ancestor(gtk::Button::static_type()).is_some());
            if !on_button {
                this.edit();
            }
        }));
        this.scroller.add_controller(click);
        this.scroller.set_cursor_from_name(Some("text"));
        this.entry.connect_activate(glib::clone!(#[weak] this, move |_| this.on_activate()));
        let keys = gtk::EventControllerKey::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        keys.connect_key_pressed(glib::clone!(
            #[weak] this, #[upgrade_or] glib::Propagation::Proceed, move |_, key, _, _| this.on_key(key)));
        this.entry.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(#[weak] this, move |_| this.widget.set_visible_child(&this.scroller)));
        this.entry.add_controller(focus);
        this
    }

    fn window(&self) -> Option<Rc<Window>> {
        app().window_of(&self.widget)
    }

    pub fn close(&self) {
        self.popover.unparent();
    }

    pub fn set_location(self: &Rc<Self>, file: &gio::File) {
        self.location.replace(file.clone());
        self.widget.set_visible_child(&self.scroller);
        while let Some(child) = self.crumbs.first_child() {
            self.crumbs.remove(&child);
        }
        let chain = ancestors(file);
        for (i, step) in chain.iter().enumerate() {
            let behind = chain.len() - 1 - i;
            if i > 0 {
                self.crumbs.append(&gtk::Image::builder().icon_name("go-next-symbolic").css_classes(["crumb-line"]).build());
            }
            let tab = crumb(&location_name(step), (i == 0).then(|| root_icon(step)), behind == 0);
            if behind == 0 {
                tab.set_tooltip_text(Some("Pfad ändern (Strg+L)"));
                tab.connect_clicked(glib::clone!(#[weak(rename_to = this)] self, move |_| this.edit()));
            } else {
                tab.connect_clicked(glib::clone!(#[weak(rename_to = this)] self, #[strong] step, move |_| {
                    if let Some(window) = this.window() {
                        window.go(&step);
                    }
                }));
                let middle = gtk::GestureClick::builder().button(gdk::BUTTON_MIDDLE).build();
                middle.connect_released(glib::clone!(
                    #[weak(rename_to = this)] self, #[strong] step, move |_, _, _, _| {
                        if let Some(window) = this.window() {
                            window.add_tab(&step, true);
                        }
                    }));
                tab.add_controller(middle);
                app().add_drop_target(&tab, step);
            }
            tab.set_cursor_from_name(Some("default"));
            self.crumbs.append(&tab);
        }
        let options = gtk::Button::builder().icon_name("pan-down-symbolic").tooltip_text("Ordneroptionen")
            .css_classes(["crumb-menu"]).build();
        options.set_cursor_from_name(Some("default"));
        options.connect_clicked(glib::clone!(#[weak(rename_to = this)] self, move |button| this.show_menu(button)));
        self.crumbs.append(&options);
    }

    fn show_menu(&self, tab: &gtk::Button) {
        let (Some(window), Some(area)) = (self.window(), tab.compute_bounds(&self.widget)) else { return };
        self.popover.set_menu_model(Some(&window.background_menu()));
        self.popover.set_pointing_to(Some(&gdk::Rectangle::new(
            area.x() as i32, area.y() as i32, area.width() as i32, area.height() as i32)));
        self.popover.popup();
    }

    pub fn edit(&self) {
        let file = self.location.borrow();
        let mut text = path_or_uri(&file);
        if file.has_uri_scheme("fundus") {
            text = "~/".into();
        } else if file.path().is_some() && !text.ends_with('/') {
            text.push('/');
        }
        self.entry.set_text(&text);
        self.widget.set_visible_child(&self.entry);
        self.entry.grab_focus();
    }

    fn on_key(&self, key: gdk::Key) -> glib::Propagation {
        match key {
            gdk::Key::Escape => {
                if let Some(browser) = self.window().and_then(|w| w.browser()) {
                    browser.focus_view();
                }
            }
            gdk::Key::Tab => {
                self.entry.set_text(&complete(&self.entry.text()));
                self.entry.set_position(-1);
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn on_activate(&self) {
        let (Some(window), text) = (self.window(), self.entry.text()) else { return };
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let file = if text.contains("://") {
            gio::File::for_uri(text)
        } else {
            let base = self.location.borrow().path();
            gio::File::for_path(base.as_deref().unwrap_or(Path::new("/")).join(expand_home(text)))
        };
        if let Some(browser) = window.browser() {
            browser.focus_view();
        }
        window.go(&file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_like_a_shell() {
        let dir = std::env::temp_dir().join(format!("fundus-pfad-{}", glib::uuid_string_random()));
        for name in ["Größe a", "Größe b", "Musik", ".geheim"] {
            std::fs::create_dir_all(dir.join(name)).unwrap();
        }
        std::fs::write(dir.join("Muster.txt"), "").unwrap();
        let root = dir.to_str().unwrap();
        for (typed, wanted) in [("/Gr", "/Größe "), ("/M", "/Musik/"), ("/x", "/x"), ("/.g", "/.geheim/"), ("/", "/")] {
            assert_eq!(complete(&format!("{root}{typed}")), format!("{root}{wanted}"));
        }
        assert_eq!(complete("ohne"), "ohne");
        assert_eq!(expand_home("~/x"), glib::home_dir().join("x"));
        assert_eq!(expand_home("~name"), PathBuf::from("~name"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn chain_starts_at_home() {
        let chain = ancestors(&home().child("a").child("b"));
        assert_eq!(chain.len(), 3);
        assert!(chain[0].equal(&home()));
    }
}
