//! Dragging the rows of a list into another order.
//!
//! A plain drag gesture instead of system drag-and-drop: it also works inside popovers, which some
//! compositors close when a system drag starts.

use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const ROW_CLASS: &str = "reorderable";
/// Movement needed before a press counts as a drag and no longer as a click.
const DRAG_THRESHOLD: f64 = 8.0;
/// The list scrolls while the pointer is this close to its edge.
const SCROLL_EDGE: f64 = 44.0;
const MAX_SCROLL_STEP: f64 = 14.0;

struct Drag {
    from: usize,
    /// Rows above the insertion point.
    slot: usize,
    /// Pointer position in the scrolled window (or in the list, when it doesn't scroll).
    pointer: (f64, f64),
    tick: Option<gtk::TickCallbackId>,
}

/// Where the row at `from` ends up when dropped into the gap below `slot` rows.
fn destination(from: usize, slot: usize) -> usize {
    if slot > from { slot - 1 } else { slot }
}

/// How far to scroll this frame for a pointer at `y` in a view of this height.
fn scroll_step(y: f64, height: f64) -> f64 {
    let depth = if y < SCROLL_EDGE {
        y - SCROLL_EDGE
    } else if y > height - SCROLL_EDGE {
        y - (height - SCROLL_EDGE)
    } else {
        return 0.0;
    };
    (depth / SCROLL_EDGE).clamp(-1.0, 1.0) * MAX_SCROLL_STEP
}

fn rows(list: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut rows = Vec::new();
    let mut child = list.first_child();
    while let Some(row) = child {
        child = row.next_sibling();
        if row.has_css_class(ROW_CLASS) {
            rows.push(row);
        }
    }
    rows
}

fn clear_marks(list: &gtk::Widget) {
    for row in rows(list) {
        for class in ["dragging", "drop-before", "drop-after"] {
            row.remove_css_class(class);
        }
    }
}

/// The scrolled window around `list`, or `list` itself.
fn viewport_of(list: &gtk::Widget) -> gtk::Widget {
    list.ancestor(gtk::ScrolledWindow::static_type())
        .unwrap_or_else(|| list.clone())
}

/// Marks the gap under the pointer and returns how many rows are above it.
fn mark_slot(list: &gtk::Widget, pointer: (f64, f64)) -> Option<usize> {
    let point = gtk::graphene::Point::new(pointer.0 as f32, pointer.1 as f32);
    let y = viewport_of(list).compute_point(list, &point)?.y();
    let rows = rows(list);
    let middle = |row: &gtk::Widget| {
        row.compute_bounds(list)
            .map_or(f32::MAX, |bounds| bounds.y() + bounds.height() / 2.0)
    };
    let slot = rows.partition_point(|row| middle(row) < y);
    for (index, row) in rows.iter().enumerate() {
        let is_last = index + 1 == rows.len();
        for (class, on) in [
            ("drop-before", index == slot),
            ("drop-after", is_last && slot == rows.len()),
        ] {
            if on {
                row.add_css_class(class);
            } else {
                row.remove_css_class(class);
            }
        }
    }
    Some(slot)
}

/// Lets `row`, the `index`th draggable row of its parent, be dragged to another place. `on_move`
/// gets the old and the new index and is expected to rebuild the list.
pub fn attach(row: &gtk::Box, index: usize, on_move: Rc<dyn Fn(usize, usize)>) {
    row.add_css_class(ROW_CLASS);
    let active: Rc<RefCell<Option<Drag>>> = Rc::default();
    let start = Rc::new(Cell::new((0.0, 0.0)));
    let gesture = gtk::GestureDrag::new();

    let started = Rc::clone(&start);
    gesture.connect_drag_begin(move |gesture, x, y| {
        // On a touchscreen this movement scrolls
        let touch = gesture
            .current_event_device()
            .is_some_and(|device| device.source() == gdk4::InputSource::Touchscreen);
        if touch {
            gesture.set_state(gtk::EventSequenceState::Denied);
        }
        started.set((x, y));
    });

    let drag = Rc::clone(&active);
    gesture.connect_drag_update(move |gesture, dx, dy| {
        let Some(row) = gesture.widget() else { return };
        let Some(list) = row.parent() else { return };
        if drag.borrow().is_none() {
            if dx.hypot(dy) < DRAG_THRESHOLD {
                return;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            row.add_css_class("dragging");
            *drag.borrow_mut() = Some(Drag {
                from: index,
                slot: index,
                pointer: (0.0, 0.0),
                tick: Some(autoscroll(&list, &drag)),
            });
        }
        let (x, y) = start.get();
        let here = gtk::graphene::Point::new((x + dx) as f32, (y + dy) as f32);
        let Some(pointer) = row.compute_point(&viewport_of(&list), &here) else {
            return;
        };
        let pointer = (f64::from(pointer.x()), f64::from(pointer.y()));
        let slot = mark_slot(&list, pointer);
        if let Some(ref mut drag) = *drag.borrow_mut() {
            drag.pointer = pointer;
            drag.slot = slot.unwrap_or(drag.slot);
        }
    });

    let finish = move |gesture: &gtk::GestureDrag, dropped: bool| {
        let Some(mut drag) = active.borrow_mut().take() else {
            return;
        };
        if let Some(tick) = drag.tick.take() {
            tick.remove();
        }
        if let Some(list) = gesture.widget().and_then(|row| row.parent()) {
            clear_marks(&list);
        }
        let to = destination(drag.from, drag.slot);
        if dropped && to != drag.from {
            // The list is rebuilt, which must not happen while its row still handles the event
            let on_move = Rc::clone(&on_move);
            glib::idle_add_local_once(move || on_move(drag.from, to));
        }
    };
    let finish = Rc::new(finish);
    let end = Rc::clone(&finish);
    gesture.connect_drag_end(move |gesture, _, _| end(gesture, true));
    gesture.connect_cancel(move |gesture, _| finish(gesture, false));
    row.add_controller(gesture);
}

/// Scrolls the list while the pointer rests near its top or bottom.
fn autoscroll(list: &gtk::Widget, drag: &Rc<RefCell<Option<Drag>>>) -> gtk::TickCallbackId {
    let drag = Rc::downgrade(drag);
    list.add_tick_callback(move |list, _| {
        let Some(drag) = drag.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let Some(pointer) = drag.borrow().as_ref().map(|drag| drag.pointer) else {
            return glib::ControlFlow::Continue;
        };
        if let Ok(scroller) = viewport_of(list).downcast::<gtk::ScrolledWindow>() {
            let step = scroll_step(pointer.1, f64::from(scroller.height()));
            if step != 0.0 && pointer != (0.0, 0.0) {
                let position = scroller.vadjustment();
                position.set_value(position.value() + step);
                if let Some(slot) = mark_slot(list, pointer)
                    && let Some(ref mut drag) = *drag.borrow_mut()
                {
                    drag.slot = slot;
                }
            }
        }
        glib::ControlFlow::Continue
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_land_in_the_gap_they_are_dropped_in() {
        // Dropping next to itself changes nothing
        assert_eq!(destination(2, 2), 2);
        assert_eq!(destination(2, 3), 2);
        assert_eq!(destination(2, 0), 0);
        assert_eq!(destination(2, 5), 4);
    }

    #[test]
    fn scrolls_only_near_the_edges() {
        assert_eq!(scroll_step(200.0, 400.0), 0.0);
        assert!(scroll_step(5.0, 400.0) < 0.0);
        assert!(scroll_step(395.0, 400.0) > 0.0);
        assert_eq!(scroll_step(900.0, 400.0), MAX_SCROLL_STEP);
    }
}
