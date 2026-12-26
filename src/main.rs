//! Fundus: Dateiexplorer für Linux.

mod app;
mod art;
mod browser;
mod canvas;
mod chooser;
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
mod update;
mod util;
mod window;

fn main() -> gtk::glib::ExitCode {
    // Deutsche Texte auch in GTKs eigenen Dialogen; muss vor dem ersten Thread und vor GTK passieren
    unsafe {
        if let Some(original) = std::env::var_os("LANGUAGE") {
            std::env::set_var("FUNDUS_LANGUAGE", original);
        }
        std::env::set_var("LANGUAGE", "de");
        if util::is_chooser() {
            // Das Portal wartet beim Start auf uns; fragten GTK und Adwaita es dabei nach Einstellungen, stünden beide still
            std::env::set_var("ADW_DISABLE_PORTAL", "1");
            std::env::set_var("GDK_DEBUG", "no-portals");
        }
        if util::is_probe() {
            for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"] {
                std::env::set_var(name, util::probe_folder());
            }
        }
    }
    app::run()
}
