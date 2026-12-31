//! Gives a timeline room to get longer under the pointer.
//!
//! The row inside rests in the middle, short enough that the timeline in it can grow by
//! `GROWN_SCALE`. What stands beside the timeline moves outwards with it.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk4 as gtk;

use crate::ui::waveform_widget::{GROWN_SCALE, WaveformWidget};

mod imp {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    pub struct GrowSlot {
        pub grown: Cell<f64>,
        pub timeline: RefCell<Option<gtk::Widget>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GrowSlot {
        const NAME: &'static str = "CloudPulseGrowSlot";
        type Type = super::GrowSlot;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for GrowSlot {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for GrowSlot {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            self.obj()
                .first_child()
                .map_or((0, 0, -1, -1), |row| row.measure(orientation, for_size))
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some(row) = self.obj().first_child() else {
                return;
            };
            let row_min = row.measure(gtk::Orientation::Horizontal, -1).0;
            let timeline_min = self.timeline.borrow().as_ref().map_or(0, |timeline| {
                timeline.measure(gtk::Orientation::Horizontal, -1).0
            });
            let inset = super::inset(width, row_min, timeline_min, self.grown.get());
            let area = gtk::Allocation::new(inset, 0, width - 2 * inset, height);
            row.size_allocate(&area, -1);
        }
    }
}

glib::wrapper! {
    pub struct GrowSlot(ObjectSubclass<imp::GrowSlot>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GrowSlot {
    /// `row` holds the timeline and whatever stands beside it.
    pub fn new(row: &impl IsA<gtk::Widget>, waveform: &WaveformWidget) -> Self {
        let slot: Self = glib::Object::new();
        row.set_parent(&slot);
        slot.imp()
            .timeline
            .replace(Some(waveform.widget().clone().upcast()));
        slot.set_hexpand(true);
        slot.set_valign(gtk::Align::Center);
        let weak = slot.downgrade();
        waveform.connect_grown(move |grown| {
            if let Some(slot) = weak.upgrade() {
                slot.imp().grown.set(grown);
                slot.queue_allocate();
            }
        });
        slot
    }
}

/// Free space on each side of the row. Only the timeline scales, not what is beside it.
fn inset(width: i32, row_min: i32, timeline_min: i32, grown: f64) -> i32 {
    let longest = f64::from(width - (row_min - timeline_min));
    let scale = 1.0 + (GROWN_SCALE - 1.0) * grown;
    let spare = longest * (1.0 - scale / GROWN_SCALE);
    let most = (width - row_min).max(0) / 2;
    ((spare / 2.0).round() as i32).clamp(0, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timeline_grows_by_the_full_scale() {
        // 100 px of time labels beside a timeline that may shrink to 100 px
        let timeline = |grown| f64::from(600 - 2 * inset(600, 200, 100, grown) - 100);
        assert_eq!(timeline(1.0), 500.0);
        assert_eq!(timeline(1.0) / timeline(0.0), GROWN_SCALE);
        // In a narrow window it gives up growing before it gets too small
        assert_eq!(inset(200, 200, 100, 0.0), 0);
        assert_eq!(inset(190, 200, 100, 0.0), 0);
    }
}
