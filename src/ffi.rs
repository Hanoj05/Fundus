//! Direkte Anbindung an libgnome-desktop (Vorschaubilder) und libgnome-autoar (Archive),
//! weil es dafür keine aktuellen Rust-Pakete gibt.

use gtk::glib::{self, ffi as g, gobject_ffi::GObject, translate::*};
use gtk::{gdk_pixbuf::Pixbuf, gio, prelude::*};
use std::ffi::{c_char, c_int, c_void};

#[link(name = "gnome-desktop-4")]
unsafe extern "C" {
    fn gnome_desktop_thumbnail_factory_new(size: c_int) -> *mut GObject;
    fn gnome_desktop_thumbnail_factory_lookup(f: *mut GObject, uri: *const c_char, mtime: i64) -> *mut c_char;
    fn gnome_desktop_thumbnail_factory_can_thumbnail(
        f: *mut GObject, uri: *const c_char, mime: *const c_char, mtime: i64) -> g::gboolean;
    fn gnome_desktop_thumbnail_factory_generate_thumbnail(
        f: *mut GObject, uri: *const c_char, mime: *const c_char, cancellable: *mut c_void,
        error: *mut *mut g::GError) -> *mut gtk::gdk_pixbuf::ffi::GdkPixbuf;
    fn gnome_desktop_thumbnail_factory_save_thumbnail(
        f: *mut GObject, pixbuf: *mut gtk::gdk_pixbuf::ffi::GdkPixbuf, uri: *const c_char, mtime: i64,
        cancellable: *mut c_void, error: *mut *mut g::GError) -> g::gboolean;
    fn gnome_desktop_thumbnail_factory_create_failed_thumbnail(
        f: *mut GObject, uri: *const c_char, mtime: i64, cancellable: *mut c_void,
        error: *mut *mut g::GError) -> g::gboolean;
}

#[link(name = "gtk-4")]
unsafe extern "C" {
    fn gdk_wayland_toplevel_set_transient_for_exported(toplevel: *mut GObject, handle: *const c_char) -> g::gboolean;
}

/// Hängt ein Fenster an das einer anderen App, deren Kennung das Portal liefert.
pub fn set_foreign_parent(surface: &gtk::gdk::Surface, handle: &str) {
    if surface.type_().name() == "GdkWaylandToplevel" {
        let toplevel: *mut gtk::gdk::ffi::GdkSurface = surface.to_glib_none().0;
        unsafe { gdk_wayland_toplevel_set_transient_for_exported(toplevel.cast(), handle.to_glib_none().0); }
    }
}

/// Die Fabrik von GNOME; laut deren Doku von mehreren Threads zugleich benutzbar.
#[derive(Clone)]
pub struct ThumbnailFactory(glib::Object);
unsafe impl Send for ThumbnailFactory {}
unsafe impl Sync for ThumbnailFactory {}

impl ThumbnailFactory {
    /// `xlarge`: 512 Pixel statt 256.
    pub fn new(xlarge: bool) -> Self {
        unsafe { Self(from_glib_full(gnome_desktop_thumbnail_factory_new(if xlarge { 2 } else { 1 }))) }
    }

    fn ptr(&self) -> *mut GObject {
        self.0.as_ptr()
    }

    pub fn lookup(&self, uri: &str, mtime: i64) -> Option<String> {
        unsafe { from_glib_full(gnome_desktop_thumbnail_factory_lookup(self.ptr(), uri.to_glib_none().0, mtime)) }
    }

    pub fn can_thumbnail(&self, uri: &str, mime: &str, mtime: i64) -> bool {
        unsafe {
            from_glib(gnome_desktop_thumbnail_factory_can_thumbnail(
                self.ptr(), uri.to_glib_none().0, mime.to_glib_none().0, mtime))
        }
    }

    pub fn generate(&self, uri: &str, mime: &str, cancellable: &gio::Cancellable) -> Option<Pixbuf> {
        unsafe {
            let mut error = std::ptr::null_mut();
            let pixbuf = gnome_desktop_thumbnail_factory_generate_thumbnail(
                self.ptr(), uri.to_glib_none().0, mime.to_glib_none().0, cancellable.as_ptr() as *mut c_void, &mut error);
            g::g_clear_error(&mut error);
            from_glib_full(pixbuf)
        }
    }

    pub fn save(&self, pixbuf: &Pixbuf, uri: &str, mtime: i64) {
        unsafe {
            gnome_desktop_thumbnail_factory_save_thumbnail(
                self.ptr(), pixbuf.to_glib_none().0, uri.to_glib_none().0, mtime, std::ptr::null_mut(),
                std::ptr::null_mut());
        }
    }

    pub fn save_failed(&self, uri: &str, mtime: i64) {
        unsafe {
            gnome_desktop_thumbnail_factory_create_failed_thumbnail(
                self.ptr(), uri.to_glib_none().0, mtime, std::ptr::null_mut(), std::ptr::null_mut());
        }
    }
}

#[link(name = "gnome-autoar-0")]
unsafe extern "C" {
    fn autoar_compressor_new(
        sources: *mut g::GList, output: *mut gio::ffi::GFile, format: c_int, filter: c_int,
        create_top_level_directory: g::gboolean) -> *mut GObject;
    fn autoar_compressor_set_output_is_dest(a: *mut GObject, value: g::gboolean);
    fn autoar_compressor_set_passphrase(a: *mut GObject, value: *const c_char);
    fn autoar_compressor_start(a: *mut GObject, cancellable: *mut gio::ffi::GCancellable);
    fn autoar_extractor_new(source: *mut gio::ffi::GFile, output: *mut gio::ffi::GFile) -> *mut GObject;
    fn autoar_extractor_get_total_size(a: *mut GObject) -> u64;
    fn autoar_extractor_start(a: *mut GObject, cancellable: *mut gio::ffi::GCancellable);
    fn autoar_check_mime_type_supported(mime: *const c_char) -> g::gboolean;
}

/// (Format, Filter) wie in autoar-format-filter.h
pub fn archive_format(ext: &str) -> (i32, i32) {
    match ext {
        ".tar.xz" => (2, 5),
        ".tar.gz" => (2, 3),
        ".7z" => (4, 1),
        _ => (1, 1),
    }
}

pub fn is_archive_type(mime: &str) -> bool {
    unsafe { from_glib(autoar_check_mime_type_supported(mime.to_glib_none().0)) }
}

pub fn compressor(files: &[gio::File], output: &gio::File, ext: &str, password: Option<&str>) -> glib::Object {
    let (format, filter) = archive_format(ext);
    unsafe {
        let arc = autoar_compressor_new(files.to_glib_none().0, output.to_glib_none().0, format, filter, g::GFALSE);
        autoar_compressor_set_output_is_dest(arc, g::GTRUE);
        if let Some(password) = password {
            autoar_compressor_set_passphrase(arc, password.to_glib_none().0);
        }
        from_glib_full(arc)
    }
}

pub fn compress(arc: &glib::Object, cancellable: &gio::Cancellable) {
    unsafe { autoar_compressor_start(arc.as_ptr(), cancellable.to_glib_none().0) }
}

pub fn extractor(archive: &gio::File, dest: &gio::File) -> glib::Object {
    unsafe { from_glib_full(autoar_extractor_new(archive.to_glib_none().0, dest.to_glib_none().0)) }
}

pub fn total_size(arc: &glib::Object) -> u64 {
    unsafe { autoar_extractor_get_total_size(arc.as_ptr()) }
}

pub fn extract(arc: &glib::Object, cancellable: &gio::Cancellable) {
    unsafe { autoar_extractor_start(arc.as_ptr(), cancellable.to_glib_none().0) }
}
