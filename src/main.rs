//! Fundus: Dateiexplorer für GNOME.

mod app;
mod art;
mod browser;
mod canvas;
mod details;
mod dialogs;
mod ffi;
mod folder;
mod marks;
mod ops;
mod pathbar;
mod preview;
#[cfg(feature = "pruefung")]
mod pruefung;
mod service;
mod sidebar;
mod start;
mod tabstrip;
mod thumbs;
mod timeline;
mod util;
mod window;

fn main() -> gtk::glib::ExitCode {
    // Deutsche Texte auch in GTKs eigenen Dialogen; muss vor dem ersten Thread und vor GTK passieren
    unsafe {
        if let Some(original) = std::env::var_os("LANGUAGE") {
            std::env::set_var("FUNDUS_LANGUAGE", original);
        }
        std::env::set_var("LANGUAGE", "de");
    }
    app::run()
}
