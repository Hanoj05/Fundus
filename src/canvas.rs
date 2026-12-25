//! Leinwand: Ein Widget fester Größe, das eine Funktion zeichnet. Grundlage aller selbst gezeichneten Teile.

use gtk::{glib, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};

type Draw = Box<dyn Fn(&Canvas, &gtk::Snapshot)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Canvas {
        /// Breite, Wunschbreite, Höhe
        pub size: Cell<(i32, i32, i32)>,
        pub draw: RefCell<Option<Draw>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "FundusCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Canvas {}

    impl WidgetImpl for Canvas {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let (min, natural, height) = self.size.get();
            if orientation == gtk::Orientation::Horizontal { (min, natural, -1, -1) } else { (height, height, -1, -1) }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if let Some(draw) = &*self.draw.borrow() {
                draw(&self.obj(), snapshot);
            }
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Self {
        let canvas: Self = glib::Object::new();
        canvas.set_size(width, width, height);
        canvas
    }

    pub fn set_size(&self, min: i32, natural: i32, height: i32) {
        self.imp().size.set((min, natural, height));
        self.queue_resize();
    }

    pub fn set_draw(&self, draw: impl Fn(&Self, &gtk::Snapshot) + 'static) {
        self.imp().draw.replace(Some(Box::new(draw)));
        self.queue_draw();
    }
}
