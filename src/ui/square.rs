//! A container that keeps its child square at whatever width it is given, so covers in a grid can
//! grow and shrink with the window.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;

const MIN_SIZE: i32 = 96;
/// Preferred width. A grid fits as many columns of this size as it can, then stretches them.
const NATURAL_SIZE: i32 = 172;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Square;

    #[glib::object_subclass]
    impl ObjectSubclass for Square {
        const NAME: &'static str = "CloudPulseSquare";
        type Type = super::Square;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Square {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Square {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Vertical if for_size >= 0 => (for_size, for_size, -1, -1),
                _ => (MIN_SIZE, NATURAL_SIZE, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                // GTK requires a measure before every allocation
                let _ = child.measure(gtk::Orientation::Horizontal, -1);
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    pub struct Square(ObjectSubclass<imp::Square>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Square {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let square: Self = glib::Object::new();
        child.set_parent(&square);
        square
    }
}
